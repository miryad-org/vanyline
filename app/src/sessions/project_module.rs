//! Le module d'hôte `project_sandboxes` (`./project_module.sdd`) : l'agent d'un PROJET
//! liste, crée, suspend, reprend et supprime les sandboxes de ce projet, et celles-là
//! seules (`dsd/app/sessions.md#FR-21`). Le projet n'est jamais un argument : il est lu,
//! à CHAQUE appel, dans la session de l'appelant (`HostCall::session` — état de session
//! du magasin de miryad-core, sujet de l'appel, contexte `H_project_<nom>`). Il agit par
//! les MÊMES fonctions de service que `./domain_module.sdd` : aucune seconde logique
//! d'autorisation, de nommage ni de suppression.
//!
//! Les fonctions sont synchrones (contrat [`HostFunction`]) : les appels de service
//! passent par `vynil_core::rt::block_on` (même pont que [`crate::sessions::domain_module`]).

use lymaille::SessionId;
use lymaille::SessionStore as _;
use miryad_core::lymaille::LymailleStores;
use miryad_core::lymaille::host_module::{
    HostAccess, HostCall, HostCallError, HostFunction, HostModule,
};
use rhai::{Dynamic, Map};
use sea_orm::DatabaseConnection;
use vanyline_crds::{Sandbox, SandboxSpec};

use crate::AppState;
use crate::api::sandboxes::list_sandboxes_for;
use crate::sessions::domain_module::{
    argument, arguments_set_suspended, arguments_supprimer_sandbox, creer_sandbox, fonction,
    introuvable, lister_sandboxes, option_booleen, pont_host, supprimer_sandbox, suspendre, texte,
    traduire, verrouiller_cles,
};
use crate::sessions::host::parse_project_id;

/// Nom du module d'hôte (`./project_module.sdd` `Exposes`).
pub(crate) const PROJECT_SANDBOXES_MODULE: &str = "project_sandboxes";

/// Le module d'hôte `project_sandboxes` : les quatre fonctions du contrat, sous l'identité
/// de l'appelant, construites sur un `AppState` cloné. Le projet de chaque appel est lu
/// dans la session de l'appelant (`Must`) ; un champ `project` est un champ inconnu
/// (`VNL-APP-DOM-001`). `delete_sandbox` garde tous les refus de `./domain_module.sdd`
/// (`Must`).
pub(crate) struct ProjectSandboxesModule {
    state: AppState,
}

impl ProjectSandboxesModule {
    /// Construit sur l'état de l'app — cloné dans chaque fonction au montage.
    #[must_use]
    pub(crate) fn new(state: AppState) -> Self {
        Self { state }
    }
}

impl HostModule for ProjectSandboxesModule {
    fn name(&self) -> &'static str {
        PROJECT_SANDBOXES_MODULE
    }

    fn access(&self) -> HostAccess {
        HostAccess::Authenticated
    }

    fn functions(&self, call: &HostCall) -> Vec<HostFunction> {
        let state = self.state.clone();
        let sujet = call.subject().to_string();
        // La session de l'appelant : son identifiant est capturé ici, son état (donc le
        // projet) est relu à CHAQUE appel (`Must`) — jamais l'argument d'une fonction.
        let session = call.session().map(|session| session.id().to_string());
        vec![
            fonction("list_sandboxes", {
                let (state, sujet, session) = (state.clone(), sujet.clone(), session.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0])?;
                    let (state, sujet, session, db) =
                        parties(state.clone(), sujet.clone(), session.clone());
                    pont_host(lister(state, db, sujet, session, map))
                }
            }),
            fonction("create_sandbox", {
                let (state, sujet, session) = (state.clone(), sujet.clone(), session.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0])?;
                    let (nom, branche, vscode) = arguments_creer(&map)?;
                    let (state, sujet, session, db) =
                        parties(state.clone(), sujet.clone(), session.clone());
                    pont_host(creer(state, db, sujet, session, nom, branche, vscode))
                }
            }),
            fonction("set_suspended", {
                let (state, sujet, session) = (state.clone(), sujet.clone(), session.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0])?;
                    let (nom, suspendu) = arguments_set_suspended(&map)?;
                    let (state, sujet, session, db) =
                        parties(state.clone(), sujet.clone(), session.clone());
                    pont_host(suspendre_du_projet(
                        state, db, sujet, session, nom, suspendu,
                    ))
                }
            }),
            fonction("delete_sandbox", {
                let (state, sujet, session) = (state.clone(), sujet.clone(), session.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0])?;
                    let nom = arguments_supprimer_sandbox(&map)?;
                    let (state, sujet, session, db) =
                        parties(state.clone(), sujet.clone(), session.clone());
                    pont_host(supprimer_du_projet(state, db, sujet, session, nom))
                }
            }),
        ]
    }
}

/// Les parties partagées par chaque fonction : l'état cloné, le sujet, la session de
/// l'appelant et la connexion (le magasin de sessions en a besoin pour relire l'état).
fn parties(
    state: AppState,
    sujet: String,
    session: Option<String>,
) -> (AppState, String, Option<String>, DatabaseConnection) {
    let db = state.auth.db.clone();
    (state, sujet, session, db)
}

/// `VNL-APP-PSB-001` (`Raises`) : l'appel ne vient pas d'une conversation de projet —
/// aucune session, session illisible ou contexte d'un autre genre. Le message dit
/// pourquoi ; rien n'est lu dans le cluster.
fn pas_une_conversation_de_projet(detail: &str) -> HostCallError {
    HostCallError::new(format!("VNL-APP-PSB-001: {detail}"))
}

/// Le projet de l'appel, lu à CHAQUE appel depuis la session de l'appelant (`Must`) :
/// l'état de session du magasin de miryad-core, clé par `(subject, session_id)` — une
/// session d'un autre sujet est absente (`Scenario` « le projet vient du contexte ») —
/// puis son contexte (`SessionState::toolset_context`) analysé en `H_project_<nom>`
/// (`parse_project_id`, `./host.sdd`). `VNL-APP-PSB-001` quand il n'y a pas de session,
/// la session est absente ou illisible, ou son contexte n'est pas un projet.
async fn projet_de_la_session(
    db: &DatabaseConnection,
    sujet: &str,
    session: Option<&str>,
) -> Result<String, HostCallError> {
    let Some(id) = session else {
        return Err(pas_une_conversation_de_projet(
            "l'appel ne porte aucune session",
        ));
    };
    let id =
        SessionId::new(id).ok_or_else(|| pas_une_conversation_de_projet("session illisible"))?;
    let stores = LymailleStores::new(db.clone(), sujet.to_string());
    let etat = stores.sessions().load(&id).await.map_err(|cause| {
        tracing::warn!(error = %cause, "project sandboxes module: session illisible");
        pas_une_conversation_de_projet("session illisible")
    })?;
    let Some(etat) = etat else {
        return Err(pas_une_conversation_de_projet(
            "la session de l'appel est absente pour ce sujet",
        ));
    };
    parse_project_id(etat.toolset_context()).ok_or_else(|| {
        pas_une_conversation_de_projet("la session n'est pas une conversation de projet")
    })
}

/// Filtrage PUR (`Scenario` « seules les sandboxes du projet », testé sans cluster —
/// `Tasks` 0.2.0) : les sandboxes de `projet` SEULES. Une sandbox d'un autre projet ou
/// d'un autre Owner est introuvable (`Must`), comme une sandbox absente. N'écrit rien.
fn sandboxes_du_projet<'a>(sandboxes: &'a [Sandbox], projet: &str) -> Vec<&'a Sandbox> {
    sandboxes
        .iter()
        .filter(|sandbox| sandbox.spec.project == projet)
        .collect()
}

/// Arguments de `list_sandboxes(#{})` : aucune clé n'est attendue — en particulier un
/// champ `project` est un champ inconnu (`Must` : aucun argument ne nomme un projet),
/// nommé par `VNL-APP-DOM-001`.
fn arguments_lister(map: &Map) -> Result<(), HostCallError> {
    verrouiller_cles(map, &[])
}

/// Arguments de `create_sandbox(#{ name, branch, vscode? })` à la portée projet : le
/// champ `project` n'existe PAS — le projet vient de la session (`Must`) ; il est un
/// champ inconnu nommé par `VNL-APP-DOM-001` (`Scenario` « les arguments »). `vscode`
/// est optionnel, défaut `false`.
fn arguments_creer(map: &Map) -> Result<(String, String, bool), HostCallError> {
    verrouiller_cles(map, &["name", "branch", "vscode"])?;
    Ok((
        texte(map, "name")?,
        texte(map, "branch")?,
        option_booleen(map, "vscode")?,
    ))
}

/// `list_sandboxes(#{})` : les sandboxes du projet de l'appel, `#{ name, project,
/// branch, phase, vscode }` par sandbox — la MÊME fonction que `./domain_module.sdd`
/// (`lister_sandboxes`, restreinte au projet).
async fn lister(
    state: AppState,
    db: DatabaseConnection,
    sujet: String,
    session: Option<String>,
    map: Map,
) -> Result<Dynamic, HostCallError> {
    arguments_lister(&map)?;
    let projet = projet_de_la_session(&db, &sujet, session.as_deref()).await?;
    lister_sandboxes(state, sujet, Some(projet))
        .await
        .map_err(|erreur| traduire(&erreur))
}

/// `create_sandbox(#{ name, branch, vscode? })` : le `SandboxSpec` du projet de
/// l'appel, les autres champs à leur défaut (comme le fait la route de `./domain_module.sdd`),
/// `#{ name, project, branch, vscode }` en sortie — la MÊME fonction (`creer_sandbox`).
async fn creer(
    state: AppState,
    db: DatabaseConnection,
    sujet: String,
    session: Option<String>,
    nom: String,
    branche: String,
    vscode: bool,
) -> Result<Dynamic, HostCallError> {
    let projet = projet_de_la_session(&db, &sujet, session.as_deref()).await?;
    let spec = SandboxSpec {
        project: projet,
        branch: branche,
        toolchains: Vec::new(),
        image: None,
        resources: None,
        egress: Vec::new(),
        suspended: false,
        vscode,
    };
    creer_sandbox(state, sujet, nom, spec)
        .await
        .map_err(|erreur| traduire(&erreur))
}

/// `set_suspended(#{ name, suspended })` à la portée projet : une sandbox d'un autre
/// projet (ou d'un autre Owner) est introuvable (`VNL-APP-DOM-002`, [`verifier_du_projet`]),
/// comme une sandbox absente ; sinon la MÊME fonction que `./domain_module.sdd`
/// (`suspendre`).
async fn suspendre_du_projet(
    state: AppState,
    db: DatabaseConnection,
    sujet: String,
    session: Option<String>,
    nom: String,
    suspendu: bool,
) -> Result<Dynamic, HostCallError> {
    let projet = projet_de_la_session(&db, &sujet, session.as_deref()).await?;
    verifier_du_projet(&state, &sujet, &projet, &nom).await?;
    suspendre(state, sujet, nom, suspendu)
        .await
        .map_err(|erreur| traduire(&erreur))
}

/// `delete_sandbox(#{ name })` à la portée projet : mêmes vérifications que
/// `set_suspended`, puis la MÊME fonction que `./domain_module.sdd` (`supprimer_sandbox`)
/// — tous ses refus sont gardés (travail qui serait perdu, état invérifiable, `Must`).
/// Aucun moyen de forcer une suppression (`Must not`).
async fn supprimer_du_projet(
    state: AppState,
    db: DatabaseConnection,
    sujet: String,
    session: Option<String>,
    nom: String,
) -> Result<Dynamic, HostCallError> {
    let projet = projet_de_la_session(&db, &sujet, session.as_deref()).await?;
    verifier_du_projet(&state, &sujet, &projet, &nom).await?;
    supprimer_sandbox(state, sujet, nom).await
}

/// Une sandbox d'un autre projet ou d'un autre Owner est introuvable pour
/// `set_suspended` et `delete_sandbox` (`Must`), comme une sandbox absente : la liste
/// est lue pour l'appelant (fonction de service de la route), filtrée purement
/// ([`sandboxes_du_projet`]) et le nom y est cherché. Lecture seule — rien n'est écrit.
async fn verifier_du_projet(
    state: &AppState,
    sujet: &str,
    projet: &str,
    nom: &str,
) -> Result<(), HostCallError> {
    let sandboxes = list_sandboxes_for(state, sujet, None, None)
        .await
        .map_err(|erreur| traduire(&erreur))?;
    let present = sandboxes_du_projet(&sandboxes, projet)
        .iter()
        .any(|sandbox| sandbox.metadata.name.as_deref() == Some(nom));
    present.then_some(()).ok_or_else(introuvable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::real_db;
    use crate::sessions::host::{h_project_id, h_sandbox_id};
    use crate::sessions::tests::{etat_de_test, poser_etat_session};

    /// Scenario « sans conversation de projet, rien ne se fait » : un appel sans session,
    /// une session dont le contexte est `G_home`, puis `H_sandbox_ana_web`, puis une
    /// session absente → `VNL-APP-PSB-001` pour chaque fonction. La lecture du projet ne
    /// prend AUCUNE dépendance de cluster (seul le magasin de sessions de miryad-core) :
    /// « sans appel au cluster » est structurel — `projet_de_la_session` ne reçoit que la
    /// connexion et le sujet.
    #[tokio::test]
    async fn sans_conversation_de_projet_rien_ne_se_fait() {
        let db = real_db().await;

        // Aucun argument ne nomme un projet : le champ `project` est un champ inconnu
        // (`VNL-APP-DOM-001` nommant le champ) — `list_sandboxes(#{})` n'attend aucune clé.
        let mut map = Map::new();
        map.insert("project".into(), Dynamic::from("p"));
        let message = arguments_lister(&map)
            .expect_err("un champ `project` est un champ inconnu")
            .message()
            .to_string();
        assert!(
            message.contains("VNL-APP-DOM-001"),
            "code DOM-001 : {message}"
        );
        assert!(message.contains("project"), "champ nommé : {message}");

        // Appel sans session.
        let erreur = projet_de_la_session(&db, "sub-ana", None)
            .await
            .expect_err("un appel sans session n'est pas une conversation de projet");
        assert!(
            erreur.message().contains("VNL-APP-PSB-001"),
            "code PSB-001 : {}",
            erreur.message()
        );

        // Session dont le contexte est `G_home`.
        let accueil = SessionId::new("session-accueil").expect("identifiant de session");
        poser_etat_session(&db, &accueil, "G_home").await;
        let erreur = projet_de_la_session(&db, "sub-ana", Some(accueil.as_str()))
            .await
            .expect_err("un contexte `G_home` n'est pas un projet");
        assert!(
            erreur.message().contains("VNL-APP-PSB-001"),
            "code PSB-001 : {}",
            erreur.message()
        );

        // Session dont le contexte est `H_sandbox_ana_web`.
        let sandbox = SessionId::new("session-sandbox").expect("identifiant de session");
        poser_etat_session(&db, &sandbox, &h_sandbox_id("ana", "web")).await;
        let erreur = projet_de_la_session(&db, "sub-ana", Some(sandbox.as_str()))
            .await
            .expect_err("un contexte de sandbox n'est pas un projet");
        assert!(
            erreur.message().contains("VNL-APP-PSB-001"),
            "code PSB-001 : {}",
            erreur.message()
        );

        // Session absente du magasin de l'appelant.
        let erreur = projet_de_la_session(&db, "sub-ana", Some("session-inexistante"))
            .await
            .expect_err("une session absente n'est pas une conversation de projet");
        assert!(
            erreur.message().contains("VNL-APP-PSB-001"),
            "code PSB-001 : {}",
            erreur.message()
        );
    }

    /// Scenario « le projet vient du contexte » : une session de l'appelant sur
    /// `H_project_p` donne le projet `p` ; la même session demandée par un autre sujet est
    /// absente (`VNL-APP-PSB-001` — le magasin est clé par `(subject, session_id)`).
    #[tokio::test]
    async fn le_projet_vient_du_contexte() {
        let db = real_db().await;
        let session = SessionId::new("session-projet").expect("identifiant de session");
        poser_etat_session(&db, &session, &h_project_id("p")).await;

        assert_eq!(
            projet_de_la_session(&db, "sub-ana", Some(session.as_str()))
                .await
                .expect("la session de l'appelant porte le projet"),
            "p",
            "le projet lu est `p`"
        );

        // La même session demandée par un autre sujet : absente pour ce sujet.
        let erreur = projet_de_la_session(&db, "sub-bob", Some(session.as_str()))
            .await
            .expect_err("une session d'un autre sujet est absente");
        assert!(
            erreur.message().contains("VNL-APP-PSB-001"),
            "code PSB-001 : {}",
            erreur.message()
        );
    }

    /// Scenario « seules les sandboxes du projet » (volet PUR, `Tasks` : les Scenario qui
    /// exigent un cluster se testent sur les fonctions pures de filtrage) : deux sandboxes
    /// de `p` et une de `q` — la liste de `p` ne rend que les deux de `p` ; la sandbox de
    /// `q` est introuvable (`VNL-APP-DOM-002`, sans distinction) pour `set_suspended` et
    /// `delete_sandbox`, comme une sandbox absente. Le filtrage pur n'écrit rien.
    #[test]
    fn seules_les_sandboxes_du_projet() {
        let toutes = [
            sandbox("web", "p"),
            sandbox("docs", "p"),
            sandbox("autre", "q"),
        ];

        let du_p = sandboxes_du_projet(&toutes, "p");
        let noms: Vec<&str> = du_p
            .iter()
            .filter_map(|s| s.metadata.name.as_deref())
            .collect();
        assert_eq!(
            noms,
            ["web", "docs"],
            "les deux sandboxes de `p`, et rien d'autre"
        );

        // La sandbox de `q` : introuvable dans la liste du projet, comme une sandbox absente.
        assert!(
            du_p.iter()
                .all(|s| s.metadata.name.as_deref() != Some("autre")),
            "la sandbox de `q` est absente de la liste de `p`"
        );
        let message = introuvable().message().to_string();
        assert!(
            message.contains("VNL-APP-DOM-002"),
            "rendu `VNL-APP-DOM-002`, sans distinction : {message}"
        );
    }

    /// Scenario « les arguments » : `create_sandbox(#{ name, branch })` est accepté
    /// (`vscode` à `false`) ; le même avec `project` est refusé — `VNL-APP-DOM-001`
    /// NOMME le champ fautif.
    #[test]
    fn les_arguments_de_create_sandbox() {
        // Accepté, `vscode` à `false`.
        let mut map = Map::new();
        map.insert("name".into(), Dynamic::from("s"));
        map.insert("branch".into(), Dynamic::from("main"));
        let (nom, branche, vscode) = arguments_creer(&map).expect("arguments acceptés");
        assert_eq!(nom, "s");
        assert_eq!(branche, "main");
        assert!(!vscode, "`vscode` absent vaut false");

        // Le même avec `project` : champ inconnu, le message nomme le champ.
        map.insert("project".into(), Dynamic::from("p"));
        let message = arguments_creer(&map)
            .expect_err("`project` est un champ inconnu")
            .message()
            .to_string();
        assert!(
            message.contains("VNL-APP-DOM-001"),
            "code DOM-001 : {message}"
        );
        assert!(message.contains("project"), "champ nommé : {message}");
    }

    /// Verrou `Exposes` (`./project_module.sdd`) : le nom du module, la politique d'accès
    /// et les quatre fonctions à un argument map. (Le nom de la constante et la politique
    /// passent d'emblée : ils FIGENT le contrat `Exposes`, c'est leur rôle de test de
    /// non-régression ; les quatre fonctions échouent tant que `functions` est vide.)
    #[tokio::test]
    async fn le_module_expose_ses_quatre_fonctions() {
        assert_eq!(PROJECT_SANDBOXES_MODULE, "project_sandboxes");
        let db = real_db().await;
        let module = ProjectSandboxesModule::new(etat_de_test(db));
        assert_eq!(module.name(), "project_sandboxes");
        assert_eq!(module.access(), HostAccess::Authenticated);

        let mut noms: Vec<(&str, usize)> = module
            .functions(&HostCall::new("sub-ana"))
            .iter()
            .map(|fonction| (fonction.name, fonction.params))
            .collect();
        noms.sort_unstable();
        assert_eq!(
            noms,
            [
                ("create_sandbox", 1),
                ("delete_sandbox", 1),
                ("list_sandboxes", 1),
                ("set_suspended", 1),
            ],
            "exactement les quatre fonctions du contrat, à un argument map"
        );
    }

    /// Une Sandbox de `projet` pour le volet pur du Scenario « seules les sandboxes du
    /// projet ».
    fn sandbox(nom: &str, projet: &str) -> Sandbox {
        Sandbox::new(
            nom,
            SandboxSpec {
                project: projet.to_string(),
                branch: "main".to_string(),
                toolchains: Vec::new(),
                image: None,
                resources: None,
                egress: Vec::new(),
                suspended: false,
                vscode: false,
            },
        )
    }
}
