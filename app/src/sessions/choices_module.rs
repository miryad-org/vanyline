//! Le module d'hôte `agent_choices` (`./choices_module.sdd`) : sur demande de
//! l'utilisateur, un agent règle quel agent ouvre ses conversations d'accueil, de
//! projet et de sandbox, par défaut ou pour un projet. Il écrit par les MÊMES
//! fonctions que `../api/agent_choices.rs` (`listar`/`inscrire`) : aucun second
//! contrôle, aucun accès direct à la table (`Must not`).
//!
//! Les fonctions sont synchrones (contrat [`HostFunction`]) : les appels de
//! service passent par `vynil_core::rt::block_on` (même pont que
//! [`crate::sessions::domain_module`]).

use miryad_core::lymaille::host_module::{
    HostAccess, HostCall, HostCallError, HostFunction, HostModule,
};
use rhai::{Dynamic, Map};

use crate::AppState;
use crate::api::agent_choices::{self, CorpsChoix};
use crate::error::AppError;
use crate::sessions::domain_module::{fonction, pont_host};

/// Nom du module d'hôte (`./choices_module.sdd` `Exposes`).
pub(crate) const AGENT_CHOICES_MODULE: &str = "agent_choices";

/// Le module d'hôte `agent_choices` : les deux fonctions du contrat, sous l'identité
/// de l'appelant (`HostAccess::Authenticated`), construites sur un `AppState`
/// cloné. Aucun argument ne nomme un utilisateur (`Must`) : le sujet est celui de
/// l'appel.
pub(crate) struct AgentChoicesModule {
    state: AppState,
}

impl AgentChoicesModule {
    /// Construit sur l'état de l'app — cloné dans chaque fonction au montage.
    #[must_use]
    pub(crate) fn new(state: AppState) -> Self {
        Self { state }
    }
}

impl HostModule for AgentChoicesModule {
    fn name(&self) -> &'static str {
        AGENT_CHOICES_MODULE
    }

    fn access(&self) -> HostAccess {
        HostAccess::Authenticated
    }

    fn functions(&self, call: &HostCall) -> Vec<HostFunction> {
        let state = self.state.clone();
        let sujet = call.subject().to_string();
        vec![
            fonction("list_agent_choices", {
                let (state, sujet) = (state.clone(), sujet.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0])?;
                    verrouiller_cles(&map, &[])?;
                    let (state, sujet) = (state.clone(), sujet.clone());
                    pont_host(async move { lister_choices(state, sujet).await })
                }
            }),
            fonction("set_agent_choice", {
                let (state, sujet) = (state.clone(), sujet.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0])?;
                    let corps = arguments_regler(&map)?;
                    let (state, sujet) = (state.clone(), sujet.clone());
                    pont_host(async move { regler_choix(state, sujet, corps).await })
                }
            }),
        ]
    }
}

/// `VNL-APP-AGM-001` : argument absent, mal typé ou inconnu — le message NOMME le champ
/// fautif, ce qu'un modèle peut corriger. Helper LOCAL : ceux de `./domain_module.rs`
/// portent `VNL-APP-DOM-001`, le code d'un autre module (`Raises`).
fn argument_inconnu(detail: &str) -> HostCallError {
    HostCallError::new(format!("VNL-APP-AGM-001: {detail}"))
}

/// L'argument unique d'un appel : une map.
fn argument(valeur: &Dynamic) -> Result<Map, HostCallError> {
    valeur
        .clone()
        .try_cast::<Map>()
        .ok_or_else(|| argument_inconnu("expected a map argument"))
}

/// Verrou de clés : toute clé hors de `attendues` est un champ inconnu — le message nomme
/// le champ fautif.
fn verrouiller_cles(map: &Map, attendues: &[&str]) -> Result<(), HostCallError> {
    for cle in map.keys() {
        let nom = cle.to_string();
        if !attendues.contains(&nom.as_str()) {
            return Err(argument_inconnu(&format!("unknown field: {nom}")));
        }
    }
    Ok(())
}

/// Clé texte obligatoire.
fn texte(map: &Map, cle: &str) -> Result<String, HostCallError> {
    map.get(cle)
        .cloned()
        .and_then(Dynamic::try_cast::<String>)
        .ok_or_else(|| argument_inconnu(&format!("missing or non-string field: {cle}")))
}

/// Clé texte optionnelle (`project`) : absente → `None` ; présente mais non texte →
/// `VNL-APP-AGM-001`.
fn option_texte(map: &Map, cle: &str) -> Result<Option<String>, HostCallError> {
    let Some(valeur) = map.get(cle) else {
        return Ok(None);
    };
    valeur
        .clone()
        .try_cast::<String>()
        .map(Some)
        .ok_or_else(|| argument_inconnu(&format!("field {cle} must be a string")))
}

/// La clé `agent` (`Must` : son absence n'est jamais un retrait) : absente →
/// `VNL-APP-AGM-001` ; `()` → retrait (`None`) ; texte → pose (`Some`) ; tout autre
/// type est refusé.
fn agent(map: &Map) -> Result<Option<String>, HostCallError> {
    let Some(valeur) = map.get("agent") else {
        return Err(argument_inconnu("missing or non-string field: agent"));
    };
    if valeur.is_unit() {
        return Ok(None);
    }
    valeur
        .clone()
        .try_cast::<String>()
        .map(Some)
        .ok_or_else(|| argument_inconnu("field agent must be a string or ()"))
}

/// Arguments de `set_agent_choice(#{ slot, agent, project? })` : verrou de clés,
/// extraction, puis refus de l'emplacement `config` en écriture (pose OU retrait —
/// décision du développeur principal : un mauvais choix priverait de l'assistant qui
/// sert à le réparer) — avant tout appel à [`agent_choices::inscrire`] (`Must not` :
/// aucun contrôle contourné). La lecture reste permise : [`lister_choices`] porte
/// `config`.
fn arguments_regler(map: &Map) -> Result<CorpsChoix, HostCallError> {
    verrouiller_cles(map, &["slot", "agent", "project"])?;
    let slot = texte(map, "slot")?;
    let agent = agent(map)?;
    let projet = option_texte(map, "project")?;
    if slot == "config" {
        return Err(HostCallError::new(
            "VNL-APP-AGM-001: l'emplacement config se règle seulement à l'écran",
        ));
    }
    Ok(CorpsChoix {
        slot,
        project: projet,
        agent,
    })
}

/// Traduit l'`AppError` de [`agent_choices::inscrire`]/[`agent_choices::listar`] en
/// erreur de module : une
/// `InternalError` porte déjà son marqueur contractuel (`VNL-APP-AGC-*`, `VNL-DB-006`)
/// — le payload EST le message que rend la route, il est rendu tel quel (`Must not` :
/// pas d'erreur de base brute) ; toute autre variante est journalisée et rendue au
/// message fixe, sans contenu brut.
fn traduire(erreur: AppError) -> HostCallError {
    match erreur {
        AppError::InternalError(payload) => HostCallError::new(payload),
        autres => {
            tracing::warn!(error = %autres, "agent_choices host module: operation failed");
            HostCallError::new("agent choices: operation failed")
        }
    }
}

/// `list_agent_choices(#{})` : les choix de l'appelant — le cœur
/// [`agent_choices::listar`] de la route
/// `GET /agent-choices` (`../api/agent_choices.sdd`), projeté en map rhai (`Exposes`).
async fn lister_choices(state: AppState, sujet: String) -> Result<Dynamic, HostCallError> {
    let vue = agent_choices::listar(&state.auth.db, &sujet)
        .await
        .map_err(traduire)?;
    Ok(Dynamic::from(vue_vers_map(&vue)))
}

/// `set_agent_choice(#{ slot, agent, project? })` : pose ou retrait par
/// [`agent_choices::inscrire`], le
/// cœur de `PUT /agent-choices` — mêmes validations (`VNL-APP-AGC-010/011/012`), puis
/// `#{ slot, project, agent }` en sortie (`project` à `()` sans projet, `agent` à `()`
/// après un retrait — `Exposes`).
async fn regler_choix(
    state: AppState,
    sujet: String,
    corps: CorpsChoix,
) -> Result<Dynamic, HostCallError> {
    let slot = corps.slot.clone();
    let projet = corps.project.clone();
    let agent = corps.agent.clone();
    agent_choices::inscrire(&state.auth.db, &sujet, &corps)
        .await
        .map_err(traduire)?;
    let mut map = Map::new();
    map.insert("slot".into(), Dynamic::from(slot));
    map.insert("project".into(), nom_ou_unit(projet.as_deref()));
    map.insert("agent".into(), nom_ou_unit(agent.as_deref()));
    Ok(Dynamic::from(map))
}

/// Projection d'une [`agent_choices::Vue`] vers sa map de sortie :
/// `#{ defaults: #{ config, home, project, sandbox }, projects: #{ <p>: #{ project,
/// sandbox } } }` — valeurs nom d'agent ou `()` (`Exposes`), mêmes clés que le JSON de
/// `GET /agent-choices`.
fn vue_vers_map(vue: &agent_choices::Vue) -> Map {
    let mut defaults = Map::new();
    defaults.insert("config".into(), nom_ou_unit(vue.defaults.config.as_deref()));
    defaults.insert("home".into(), nom_ou_unit(vue.defaults.home.as_deref()));
    defaults.insert(
        "project".into(),
        nom_ou_unit(vue.defaults.project.as_deref()),
    );
    defaults.insert(
        "sandbox".into(),
        nom_ou_unit(vue.defaults.sandbox.as_deref()),
    );
    let mut projects = Map::new();
    for (nom, choix) in &vue.projects {
        let mut carte = Map::new();
        carte.insert("project".into(), nom_ou_unit(choix.project.as_deref()));
        carte.insert("sandbox".into(), nom_ou_unit(choix.sandbox.as_deref()));
        projects.insert(nom.clone().into(), Dynamic::from(carte));
    }
    let mut map = Map::new();
    map.insert("defaults".into(), Dynamic::from(defaults));
    map.insert("projects".into(), Dynamic::from(projects));
    map
}

/// Un nom d'agent, ou `()` quand le choix est absent (`Exposes` : « nom ou `()` »).
fn nom_ou_unit(agent: Option<&str>) -> Dynamic {
    match agent {
        Some(agent) => Dynamic::from(agent.to_string()),
        None => Dynamic::from(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::agent_choices;
    use crate::db::{entities, test_support::real_db};
    use crate::sessions::tests::etat_de_test;
    use lymaille::AgentKind;
    use miryad_core::lymaille::host_module::{HostModules, HostSelect, mount_host_modules};
    use rhai::{Engine, EvalAltResult, Map, Scope};
    use sea_orm::ActiveModelTrait;
    use sea_orm::ActiveValue::{NotSet, Set};
    use sea_orm::DatabaseConnection;
    use sea_orm::EntityTrait;
    use std::sync::Arc;

    /// Marqueur « emplacement `config` en écriture ou argument » (`Raises`).
    const MARQUEUR_AGM_001: &str = "VNL-APP-AGM-001";
    /// Marqueur « projet ou contexte introuvable ou d'autrui » (`./agent_choices.sdd`
    /// `Raises`).
    const MARQUEUR_AGC_011: &str = "VNL-APP-AGC-011";
    /// Marqueur « agent inutilisable » (`./agent_choices.sdd` `Raises`).
    const MARQUEUR_AGC_012: &str = "VNL-APP-AGC-012";

    /// Crée (ou retrouve) l'utilisateur `sujet` et rend son identifiant — fixture de
    /// `../api/agent_choices.rs` (copiée : les fixtures de test d'un module ne sortent
    /// pas de son `mod tests`).
    async fn utilisateur(db: &DatabaseConnection, sujet: &str) -> i32 {
        miryad_core::users::resolve_user(db, sujet, None)
            .await
            .expect("le compte se résout")
            .id
    }

    /// La nature en texte de la table (`snake_case` — la forme sérialisée de
    /// `AgentKind`).
    fn nature_texte(nature: AgentKind) -> String {
        serde_json::to_value(nature)
            .expect("la nature se sérialise")
            .as_str()
            .expect("la nature est un texte")
            .to_string()
    }

    /// Pose un agent privé de `owner` (`miryad_lymaille_agents`) — cloisonné par
    /// propriétaire côté store (`get_agent` filtre par `owner_id`).
    async fn agent_prive(db: &DatabaseConnection, owner: i32, id: &str, nature: AgentKind) {
        use miryad_core::lymaille::definitions::private_agent;
        let definition =
            lymaille::AgentDefinition::new(id.to_string(), nature, format!("Agent privé {id}."));
        private_agent::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            agent_id: Set(id.to_string()),
            kind: Set(nature_texte(nature)),
            profile: Set(String::new()),
            definition: Set(serde_json::to_value(definition).expect("la définition se sérialise")),
            created_at: Set(chrono::Utc::now()),
        }
        .insert(db)
        .await
        .expect("l'agent privé se pose");
    }

    /// Pose un projet (`vanyline_projects`) et rend son identifiant.
    async fn projet(db: &DatabaseConnection, owner: i32, name: &str) -> i32 {
        entities::projects::Entity::insert(entities::projects::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            name: Set(name.to_string()),
            missing_since: NotSet,
            created_at: NotSet,
        })
        .exec(db)
        .await
        .expect("le projet se pose")
        .last_insert_id
    }

    /// Le module monté sur un moteur Rhai pour l'appelant — le montage même que
    /// miryad-core (`mount_host_modules`, `HostSelect::All`), enrobage d'autorité
    /// compris (motif `./project_module.rs`).
    fn moteur(db: DatabaseConnection, etat: AppState, sujet: &str) -> Engine {
        let appel = HostCall::new(sujet);
        let mut registre = HostModules::new();
        registre
            .register(Arc::new(AgentChoicesModule::new(etat)))
            .expect("le module d'hôte s'enregistre");
        let mut moteur = Engine::new();
        for (nom, module) in mount_host_modules(&registre, db, &appel, HostSelect::All) {
            moteur.register_static_module(nom, Arc::new(module));
        }
        moteur
    }

    /// Texte de l'erreur d'un script qui doit échouer — forme de l'enrobage
    /// miryad-core : le message porté par `ErrorRuntime`, ou le `Display` de
    /// l'erreur de Rhai elle-même.
    fn erreur_script(outcome: Result<Dynamic, Box<EvalAltResult>>) -> String {
        match outcome {
            Ok(valeur) => panic!("le script doit échouer, il a rendu {valeur:?}"),
            Err(erreur) => match *erreur {
                EvalAltResult::ErrorRuntime(valeur, _) => {
                    valeur.into_string().unwrap_or_else(ToString::to_string)
                }
                autre => autre.to_string(),
            },
        }
    }

    /// Le texte d'une clé de la map rendue, `None` si la clé est absente ou vaut `()`.
    fn cle_texte(carte: &Map, cle: &str) -> Option<String> {
        carte
            .get(cle)
            .cloned()
            .and_then(Dynamic::try_cast::<String>)
    }

    /// La clé est-elle présente dans la map avec la valeur `()` ?
    fn cle_vide(carte: &Map, cle: &str) -> bool {
        carte.get(cle).is_some_and(Dynamic::is_unit)
    }

    /// Verrou `Exposes` (`./choices_module.sdd`) : le nom du module, la politique
    /// d'accès et les deux fonctions à un argument map. (Le nom de la constante et la
    /// politique passent d'emblée : ils FIGENT le contrat `Exposes`, c'est leur rôle
    /// de test de non-régression ; les deux fonctions échouent tant que `functions`
    /// est vide.)
    #[tokio::test]
    async fn le_module_expose_ses_deux_fonctions() {
        assert_eq!(AGENT_CHOICES_MODULE, "agent_choices");
        let db = real_db().await;
        let module = AgentChoicesModule::new(etat_de_test(db));
        assert_eq!(module.name(), "agent_choices");
        assert_eq!(module.access(), HostAccess::Authenticated);

        let mut noms: Vec<(&str, usize)> = module
            .functions(&HostCall::new("sub-ana"))
            .iter()
            .map(|fonction| (fonction.name, fonction.params))
            .collect();
        noms.sort_unstable();
        assert_eq!(
            noms,
            [("list_agent_choices", 1), ("set_agent_choice", 1),],
            "exactement les deux fonctions du contrat, à un argument map"
        );
    }

    /// Scenario « régler puis retirer » (`./choices_module.sdd`) : un utilisateur et
    /// un agent privé utilisable à l'accueil ; `set_agent_choice(#{ slot: "home",
    /// agent: "a" })` puis avec `agent: ()` — le choix est celui que
    /// `GET /agent-choices` rend (le cœur `listar` de la route, même base), puis il
    /// n'y en a plus.
    #[tokio::test(flavor = "multi_thread")]
    async fn regler_puis_retirer() {
        let db = real_db().await;
        let alice = utilisateur(&db, "sub-alice").await;
        agent_prive(&db, alice, "a", AgentKind::Work).await;
        let moteur = moteur(db.clone(), etat_de_test(db.clone()), "sub-alice");

        // Réglage du choix d'accueil.
        let rendu = moteur
            .eval_with_scope::<Dynamic>(
                &mut Scope::new(),
                "agent_choices::set_agent_choice(#{ slot: \"home\", agent: \"a\" })",
            )
            .expect("le choix se règle");
        let carte = rendu.try_cast::<Map>().expect("le réglage rend une map");
        assert_eq!(cle_texte(&carte, "slot").as_deref(), Some("home"));
        assert_eq!(cle_texte(&carte, "agent").as_deref(), Some("a"));
        assert!(
            cle_vide(&carte, "project"),
            "sans projet, la clé `project` vaut () : {carte:?}"
        );

        // Le choix est celui que `GET /agent-choices` rend : le cœur `listar` de la
        // route (même fonction que le module) est d'accord.
        let vue = agent_choices::listar(&db, "sub-alice")
            .await
            .expect("la lecture réussit");
        assert_eq!(
            vue.defaults.home.as_deref(),
            Some("a"),
            "le choix figure dans la vue rendue par la route"
        );

        // Retrait : `agent: ()`.
        let rendu = moteur
            .eval_with_scope::<Dynamic>(
                &mut Scope::new(),
                "agent_choices::set_agent_choice(#{ slot: \"home\", agent: () })",
            )
            .expect("le retrait réussit");
        let carte = rendu.try_cast::<Map>().expect("le retrait rend une map");
        assert_eq!(cle_texte(&carte, "slot").as_deref(), Some("home"));
        assert!(cle_vide(&carte, "agent"), "le choix retiré vaut ()");

        // Il n'y en a plus : la vue de la route ne le porte plus.
        let vue = agent_choices::listar(&db, "sub-alice")
            .await
            .expect("la lecture réussit");
        assert_eq!(vue.defaults.home, None, "le choix est retiré");
    }

    /// Scenario « configuration refusée » (`./choices_module.sdd`) : n'importe quel
    /// agent ; écrire l'emplacement `config` est refusé (`VNL-APP-AGM-001`), rien
    /// n'est écrit — pose ET retrait (toute écriture au slot `config`, décision du
    /// développeur principal) ; la lecture reste permise.
    #[tokio::test(flavor = "multi_thread")]
    async fn configuration_refusee() {
        let db = real_db().await;
        let alice = utilisateur(&db, "sub-alice").await;
        agent_prive(&db, alice, "conf", AgentKind::Config).await;
        let moteur = moteur(db.clone(), etat_de_test(db.clone()), "sub-alice");

        // Pose refusée.
        let message = erreur_script(moteur.eval_with_scope::<Dynamic>(
            &mut Scope::new(),
            "agent_choices::set_agent_choice(#{ slot: \"config\", agent: \"conf\" })",
        ));
        assert!(
            message.contains(MARQUEUR_AGM_001),
            "code AGM-001 : {message}"
        );

        // Retrait également refusé : toute écriture au slot `config`.
        let message = erreur_script(moteur.eval_with_scope::<Dynamic>(
            &mut Scope::new(),
            "agent_choices::set_agent_choice(#{ slot: \"config\", agent: () })",
        ));
        assert!(
            message.contains(MARQUEUR_AGM_001),
            "code AGM-001 au retrait : {message}"
        );

        // Rien n'est écrit : la lecture reste permise et ne porte aucun choix.
        let rendu = moteur
            .eval_with_scope::<Dynamic>(&mut Scope::new(), "agent_choices::list_agent_choices(#{})")
            .expect("la lecture reste permise");
        let carte = rendu.try_cast::<Map>().expect("la lecture rend une map");
        let defauts = carte
            .get("defaults")
            .cloned()
            .and_then(Dynamic::try_cast::<Map>)
            .expect("la carte porte `defaults`");
        assert!(
            cle_vide(&defauts, "config"),
            "config n'est pas écrit : {defauts:?}"
        );
        let vue = agent_choices::listar(&db, "sub-alice")
            .await
            .expect("la lecture réussit");
        assert_eq!(vue.defaults.config, None, "rien n'est écrit en base");
    }

    /// Scenario « les refus de l'API valent ici » (`./choices_module.sdd`) : un agent
    /// inutilisable (`VNL-APP-AGC-012`), puis un projet d'autrui
    /// (`VNL-APP-AGC-011`) — rien n'est écrit dans les deux cas.
    #[tokio::test(flavor = "multi_thread")]
    async fn les_refus_de_api_valent_ici() {
        let db = real_db().await;
        let alice = utilisateur(&db, "sub-alice").await;
        let bob = utilisateur(&db, "sub-bob").await;
        // Alice : un agent privé de nature Work — utilisable.
        agent_prive(&db, alice, "a", AgentKind::Work).await;
        // Bob possède le projet `projet-de-bob`.
        projet(&db, bob, "projet-de-bob").await;
        let moteur = moteur(db.clone(), etat_de_test(db.clone()), "sub-alice");

        // Agent inutilisable : un agent de nature Config pour l'emplacement `home`
        // (Work) — `VNL-APP-AGC-012`.
        agent_prive(&db, alice, "conf", AgentKind::Config).await;
        let message = erreur_script(moteur.eval_with_scope::<Dynamic>(
            &mut Scope::new(),
            "agent_choices::set_agent_choice(#{ slot: \"home\", agent: \"conf\" })",
        ));
        assert!(
            message.contains(MARQUEUR_AGC_012),
            "code AGC-012 : {message}"
        );

        // Projet d'autrui : `VNL-APP-AGC-011`, sans distinction.
        let message = erreur_script(moteur.eval_with_scope::<Dynamic>(
            &mut Scope::new(),
            "agent_choices::set_agent_choice(#{ slot: \"project\", project: \"projet-de-bob\", agent: \"a\" })",
        ));
        assert!(
            message.contains(MARQUEUR_AGC_011),
            "code AGC-011 : {message}"
        );

        // Rien n'est écrit : aucun choix, aucun projet.
        let vue = agent_choices::listar(&db, "sub-alice")
            .await
            .expect("la lecture réussit");
        assert_eq!(vue.defaults.home, None, "home non écrit");
        assert!(
            vue.projects.is_empty(),
            "aucun choix de projet écrit : {:?}",
            vue.projects
        );
    }

    /// Scenario « argument manquant » (`./choices_module.sdd`) :
    /// `set_agent_choice(#{ slot: "home" })` — la clé `agent` absente n'est JAMAIS
    /// un retrait (`Must`) : `VNL-APP-AGM-001`, le choix existant reste.
    #[tokio::test(flavor = "multi_thread")]
    async fn argument_manquant() {
        let db = real_db().await;
        let alice = utilisateur(&db, "sub-alice").await;
        agent_prive(&db, alice, "a", AgentKind::Work).await;
        let moteur = moteur(db.clone(), etat_de_test(db.clone()), "sub-alice");

        // Le choix existant, posé d'abord.
        let _ = moteur
            .eval_with_scope::<Dynamic>(
                &mut Scope::new(),
                "agent_choices::set_agent_choice(#{ slot: \"home\", agent: \"a\" })",
            )
            .expect("le choix se règle");

        // La clé `agent` absente : refus, jamais un retrait.
        let message = erreur_script(moteur.eval_with_scope::<Dynamic>(
            &mut Scope::new(),
            "agent_choices::set_agent_choice(#{ slot: \"home\" })",
        ));
        assert!(
            message.contains(MARQUEUR_AGM_001),
            "code AGM-001 : {message}"
        );

        // Le choix existant reste.
        let vue = agent_choices::listar(&db, "sub-alice")
            .await
            .expect("la lecture réussit");
        assert_eq!(
            vue.defaults.home.as_deref(),
            Some("a"),
            "le choix existant reste"
        );
    }
}
