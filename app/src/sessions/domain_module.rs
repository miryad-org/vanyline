//! Le module d'hôte `domain` (`./domain_module.sdd`) : la façon dont un agent crée et pilote
//! les projets et les sandboxes de l'utilisateur (`dsd/app/sessions.md#DEC-15`). Il agit par les
//! MÊMES fonctions de service que les routes REST (`../api/projects.rs`, `../api/sandboxes.rs`)
//! sous l'identité de l'appelant (`HostCall::subject`) : aucune seconde logique d'autorisation
//! ni de nommage. Suppression volontairement absente (geste de l'utilisateur, `Must not`).
//!
//! Les fonctions sont synchrones (contrat [`HostFunction`]) : les appels de service passent par
//! `vynil_core::rt::block_on`, même pont que l'enrobage d'autorité de miryad-core.

use std::sync::Arc;

use miryad_core::lymaille::host_module::{
    HostAccess, HostCall, HostCallError, HostFunction, HostModule,
};
use rhai::{Dynamic, Map};
use vanyline_crds::{Project, Sandbox, SandboxSpec};

use crate::AppState;
use crate::api::projects::{CreateProjectBody, create_project_for, list_projects_for};
use crate::api::sandboxes::{
    create_sandbox_for, list_sandboxes_for, set_sandbox_suspended_for, set_sandbox_vscode_for,
};
use crate::error::AppError;

/// Nom du module d'hôte (`./domain_module.sdd` `Exposes`).
pub(crate) const DOMAIN_MODULE: &str = "domain";

/// Le module d'hôte `domain` : les six fonctions du contrat, sous l'identité de l'appelant,
/// construites sur un `AppState` cloné. Aucune fonction de suppression (`Must not`).
pub(crate) struct DomainModule {
    state: AppState,
}

impl DomainModule {
    /// Construit sur l'état de l'app — cloné dans chaque fonction au montage.
    #[must_use]
    pub(crate) fn new(state: AppState) -> Self {
        Self { state }
    }
}

impl HostModule for DomainModule {
    fn name(&self) -> &'static str {
        DOMAIN_MODULE
    }

    fn access(&self) -> HostAccess {
        HostAccess::Authenticated
    }

    fn functions(&self, call: &HostCall) -> Vec<HostFunction> {
        let state = self.state.clone();
        let sujet = call.subject().to_string();
        vec![
            fonction("list_projects", {
                let (state, sujet) = (state.clone(), sujet.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0])?;
                    arguments_list_projects(&map)?;
                    let (state, sujet) = (state.clone(), sujet.clone());
                    pont(async move { lister_projets(state, sujet).await })
                }
            }),
            fonction("create_project", {
                let (state, sujet) = (state.clone(), sujet.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0])?;
                    let corps = arguments_creer_projet(&map)?;
                    let (state, sujet) = (state.clone(), sujet.clone());
                    pont(async move { creer_projet(state, sujet, corps).await })
                }
            }),
            fonction("list_sandboxes", {
                let (state, sujet) = (state.clone(), sujet.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0])?;
                    let projet = arguments_list_sandboxes(&map)?;
                    let (state, sujet) = (state.clone(), sujet.clone());
                    pont(async move { lister_sandboxes(state, sujet, projet).await })
                }
            }),
            fonction("create_sandbox", {
                let (state, sujet) = (state.clone(), sujet.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0])?;
                    let (nom, spec) = arguments_creer_sandbox(&map)?;
                    let (state, sujet) = (state.clone(), sujet.clone());
                    pont(async move { creer_sandbox(state, sujet, nom, spec).await })
                }
            }),
            fonction("set_suspended", {
                let (state, sujet) = (state.clone(), sujet.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0])?;
                    let (nom, suspendu) = arguments_set_suspended(&map)?;
                    let (state, sujet) = (state.clone(), sujet.clone());
                    pont(async move { suspendre(state, sujet, nom, suspendu).await })
                }
            }),
            fonction("set_vscode", {
                let (state, sujet) = (state.clone(), sujet.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0])?;
                    let (nom, enabled) = arguments_set_vscode(&map)?;
                    let (state, sujet) = (state.clone(), sujet.clone());
                    pont(async move { activer_vscode(state, sujet, nom, enabled).await })
                }
            }),
        ]
    }
}

/// Enregistre le corps d'une fonction d'hôte sous son nom et son arité contractuelle (un
/// argument map — `./domain_module.sdd` `Exposes`).
fn fonction(
    nom: &'static str,
    corps: impl Fn(&mut [Dynamic]) -> Result<Dynamic, HostCallError> + Send + Sync + 'static,
) -> HostFunction {
    HostFunction {
        name: nom,
        params: 1,
        call: Arc::new(corps),
    }
}

/// `VNL-APP-DOM-001` : argument manquant, inconnu ou mal typé — le message NOMME le champ
/// fautif, ce qu'un modèle peut corriger.
fn argument_inconnu(detail: &str) -> HostCallError {
    HostCallError::new(format!("VNL-APP-DOM-001: {detail}"))
}

/// `VNL-APP-DOM-002` : projet ou sandbox introuvable OU interdit, sans distinction.
fn introuvable() -> HostCallError {
    HostCallError::new("VNL-APP-DOM-002: not found")
}

/// `VNL-APP-DOM-003` : nom invalide ou déjà pris — la cause d'origine suit, lisible.
fn invalide(cause: &str) -> HostCallError {
    HostCallError::new(format!("VNL-APP-DOM-003: {cause}"))
}

/// `VNL-APP-DOM-004` : cluster indisponible — message fixe, JAMAIS de trace interne ni de
/// secret (`Must`).
fn cluster_indisponible() -> HostCallError {
    HostCallError::new("VNL-APP-DOM-004: cluster unavailable")
}

/// La phase rendue quand le status ne la porte pas (ou que le type n'en a pas : le status
/// d'un Project n'a pas de `phase`).
const PHASE_INCONNUE: &str = "Unknown";

/// La phase de la sandbox suspendue (nommage du controller, `crds/src/lib.rs` :
/// `Provisioning | Running | Failed | Suspended`) — pas de Pod ; `restart_required`
/// vaut `false` en cette phase (`./domain_module.sdd` `Must`).
const PHASE_SUSPENDUE: &str = "Suspended";

/// L'argument unique d'un appel : une map.
fn argument(valeur: &Dynamic) -> Result<Map, HostCallError> {
    valeur
        .clone()
        .try_cast::<Map>()
        .ok_or_else(|| argument_inconnu("expected a map argument"))
}

/// Verrou de clés : toute clé hors de `attendues` est un champ inconnu — le message nomme
/// le champ fautif ; les clés obligatoires sont vérifiées par les extracteurs appelés ensuite.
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

/// Clé texte optionnelle (`default_branch`, `project`).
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

/// Clé booléenne obligatoire (`suspended`).
fn booleen(map: &Map, cle: &str) -> Result<bool, HostCallError> {
    map.get(cle)
        .cloned()
        .and_then(Dynamic::try_cast::<bool>)
        .ok_or_else(|| argument_inconnu(&format!("missing or non-boolean field: {cle}")))
}

/// Clé booléenne optionnelle (`vscode` de `create_sandbox`) : absente → `false` ;
/// présente mais non booléenne → `VNL-APP-DOM-001` nommant le champ.
fn option_booleen(map: &Map, cle: &str) -> Result<bool, HostCallError> {
    match map.get(cle) {
        None => Ok(false),
        Some(valeur) => valeur
            .clone()
            .try_cast::<bool>()
            .ok_or_else(|| argument_inconnu(&format!("field {cle} must be a boolean"))),
    }
}

/// Arguments de `list_projects(#{})` : aucune clé n'est attendue.
fn arguments_list_projects(map: &Map) -> Result<(), HostCallError> {
    verrouiller_cles(map, &[])
}

/// Arguments de `create_project(#{ name, repo_url, default_branch? })` : le corps de la
/// route, les autres champs à leur défaut (`CreateProjectBody` porte tous les autres en
/// `Option`/vec vide).
fn arguments_creer_projet(map: &Map) -> Result<CreateProjectBody, HostCallError> {
    verrouiller_cles(map, &["name", "repo_url", "default_branch"])?;
    Ok(CreateProjectBody {
        name: texte(map, "name")?,
        repo_url: texte(map, "repo_url")?,
        default_branch: option_texte(map, "default_branch")?,
        storage_size: None,
        storage_class: None,
        storage_access_mode: None,
        git_secret: None,
        caches: None,
        fetch_interval: None,
        egress: Vec::new(),
    })
}

/// Arguments de `list_sandboxes(#{ project? })` : le projet optionnel restreint la liste.
fn arguments_list_sandboxes(map: &Map) -> Result<Option<String>, HostCallError> {
    verrouiller_cles(map, &["project"])?;
    option_texte(map, "project")
}

/// Arguments de `create_sandbox(#{ name, project, branch, vscode? })` : le `SandboxSpec` de la
/// route, les autres champs à leur défaut (comme le fait le flatten de `CreateSandboxBody`
/// avec les défauts serde du CRD) ; `vscode` optionnel, défaut `false`.
fn arguments_creer_sandbox(map: &Map) -> Result<(String, SandboxSpec), HostCallError> {
    verrouiller_cles(map, &["name", "project", "branch", "vscode"])?;
    Ok((
        texte(map, "name")?,
        SandboxSpec {
            project: texte(map, "project")?,
            branch: texte(map, "branch")?,
            toolchains: Vec::new(),
            image: None,
            resources: None,
            egress: Vec::new(),
            suspended: false,
            vscode: option_booleen(map, "vscode")?,
        },
    ))
}

/// Arguments de `set_suspended(#{ name, suspended })`.
fn arguments_set_suspended(map: &Map) -> Result<(String, bool), HostCallError> {
    verrouiller_cles(map, &["name", "suspended"])?;
    Ok((texte(map, "name")?, booleen(map, "suspended")?))
}

/// Arguments de `set_vscode(#{ name, enabled })` : les deux clés sont obligatoires,
/// `enabled` est un booléen — un champ manquant, inconnu ou mal typé nomme le champ
/// fautif (`VNL-APP-DOM-001`).
fn arguments_set_vscode(map: &Map) -> Result<(String, bool), HostCallError> {
    verrouiller_cles(map, &["name", "enabled"])?;
    Ok((texte(map, "name")?, booleen(map, "enabled")?))
}

/// Vrai quand l'erreur de l'apiserver portée par un `K8sApiError` est un rejet de nom :
/// conflit 409 (`AlreadyExists`, nom déjà pris) ou validation 422 (nom invalide). Le
/// payload est le `Display` de l'erreur kube, qui porte le statut et le motif.
fn rejet_de_nom(detail: &str) -> bool {
    detail.contains("AlreadyExists") || detail.contains("code: 409") || detail.contains("code: 422")
}

/// Traduit une erreur de service en erreur rendue au script (`Raises`) : « pas le vôtre »
/// ou introuvable → `VNL-APP-DOM-002` SANS distinction ; nom invalide ou déjà pris →
/// `VNL-APP-DOM-003` avec la cause d'origine lisible ; toute autre erreur K8s/réseau →
/// `VNL-APP-DOM-004` au message fixe, la cause étant consignée en journal (JAMAIS une
/// `repo_url` : elle peut porter des identifiants — `Must not`).
fn traduire(erreur: &AppError) -> HostCallError {
    match erreur {
        // Introuvable ou interdit : sans distinction.
        AppError::Forbidden | AppError::K8sNotFound(_) => introuvable(),
        // Branche vide ou blanche : nom invalide, cause lisible (422).
        AppError::SandboxBranchEmpty => invalide(&erreur.to_string()),
        // Conflit 409 (nom déjà pris) ou validation 422 (nom invalide) de l'apiserver :
        // `VNL-APP-DOM-003` suivi de la cause d'origine.
        AppError::K8sApiError(detail) if rejet_de_nom(detail) => invalide(detail),
        // Toute autre erreur K8s/réseau : cluster indisponible, message fixe.
        autres => {
            tracing::warn!(error = %autres, "domain host module: operation failed");
            cluster_indisponible()
        }
    }
}

/// Projection d'un Project vers sa map de sortie : `#{ name, repo_url, phase }` et RIEN
/// d'autre (`Must` : aucun jeton, aucun secret). Le status d'un Project ne porte pas de
/// `phase` (cf. `ProjectStatus`) : elle vaut toujours `Unknown`.
fn projet_vers_map(projet: &Project) -> Map {
    let mut map = Map::new();
    map.insert(
        "name".into(),
        Dynamic::from(projet.metadata.name.clone().unwrap_or_default()),
    );
    map.insert(
        "repo_url".into(),
        Dynamic::from(projet.spec.repo_url.clone()),
    );
    map.insert("phase".into(), Dynamic::from(PHASE_INCONNUE));
    map
}

/// La phase du status d'une Sandbox, ou `Unknown` quand le status ne la porte pas.
fn phase(sandbox: &Sandbox) -> String {
    sandbox
        .status
        .as_ref()
        .and_then(|status| status.phase.clone())
        .unwrap_or_else(|| PHASE_INCONNUE.to_string())
}

/// Projection d'une Sandbox vers sa map de sortie : `#{ name, project, branch, phase, vscode }`
/// et RIEN d'autre (`Must` : aucun jeton, aucun secret) ; la phase vient du status s'il la
/// porte, sinon `Unknown` ; `vscode` vient de la spec.
fn sandbox_vers_map(sandbox: &Sandbox) -> Map {
    let mut map = Map::new();
    map.insert(
        "name".into(),
        Dynamic::from(sandbox.metadata.name.clone().unwrap_or_default()),
    );
    map.insert(
        "project".into(),
        Dynamic::from(sandbox.spec.project.clone()),
    );
    map.insert("branch".into(), Dynamic::from(sandbox.spec.branch.clone()));
    map.insert("phase".into(), Dynamic::from(phase(sandbox)));
    map.insert("vscode".into(), Dynamic::from(sandbox.spec.vscode));
    map
}

/// Fait tourner un appel de service depuis le corps synchrone d'une fonction d'hôte
/// (même pont que l'enrobage de miryad-core). Une panne du pont est un `VNL-APP-DOM-004` ;
/// une erreur de service est traduite par [`traduire`].
fn pont<T>(
    requete: impl std::future::Future<Output = Result<T, AppError>>,
) -> Result<T, HostCallError> {
    vynil_core::rt::block_on(requete)
        .map_err(|panne| {
            tracing::warn!(error = %panne, "domain host module: bridge failure");
            HostCallError::new("VNL-APP-DOM-004: cluster unavailable")
        })?
        .map_err(|erreur| traduire(&erreur))
}

/// Scenario `créer un projet puis une sandbox` — `list_projects(#{})` : les projets de
/// l'appelant, `#{ name, repo_url, phase }` par projet.
async fn lister_projets(state: AppState, sujet: String) -> Result<Dynamic, AppError> {
    let projets = list_projects_for(&state, &sujet, None).await?;
    let lignes: Vec<Dynamic> = projets
        .iter()
        .map(|projet| Dynamic::from(projet_vers_map(projet)))
        .collect();
    Ok(Dynamic::from_array(lignes))
}

/// `create_project(#{ name, repo_url, default_branch? })` : mêmes fonctions de service que la
/// route, `#{ name, repo_url }` en sortie (la `repo_url` rendue est celle demandée).
async fn creer_projet(
    state: AppState,
    sujet: String,
    corps: CreateProjectBody,
) -> Result<Dynamic, AppError> {
    let nom = corps.name.clone();
    let depot = corps.repo_url.clone();
    create_project_for(&state, &sujet, None, None, corps).await?;
    let mut map = Map::new();
    map.insert("name".into(), Dynamic::from(nom));
    map.insert("repo_url".into(), Dynamic::from(depot));
    Ok(Dynamic::from(map))
}

/// `list_sandboxes(#{ project? })` : les sandboxes de l'appelant (restreintes au projet
/// demandé), `#{ name, project, branch, phase, vscode }` par sandbox.
async fn lister_sandboxes(
    state: AppState,
    sujet: String,
    projet: Option<String>,
) -> Result<Dynamic, AppError> {
    let sandboxes = list_sandboxes_for(&state, &sujet, None, projet.as_deref()).await?;
    let lignes: Vec<Dynamic> = sandboxes
        .iter()
        .map(|sandbox| Dynamic::from(sandbox_vers_map(sandbox)))
        .collect();
    Ok(Dynamic::from_array(lignes))
}

/// `create_sandbox(#{ name, project, branch, vscode? })` : mêmes fonctions de service que la
/// route, `#{ name, project, branch, vscode }` en sortie.
async fn creer_sandbox(
    state: AppState,
    sujet: String,
    nom: String,
    spec: SandboxSpec,
) -> Result<Dynamic, AppError> {
    let projet = spec.project.clone();
    let branche = spec.branch.clone();
    let vscode = spec.vscode;
    create_sandbox_for(&state, &sujet, None, &nom, spec).await?;
    let mut map = Map::new();
    map.insert("name".into(), Dynamic::from(nom));
    map.insert("project".into(), Dynamic::from(projet));
    map.insert("branch".into(), Dynamic::from(branche));
    map.insert("vscode".into(), Dynamic::from(vscode));
    Ok(Dynamic::from(map))
}

/// `set_suspended(#{ name, suspended })` : `spec.suspended` suit, `#{ name, suspended }` en
/// sortie.
async fn suspendre(
    state: AppState,
    sujet: String,
    nom: String,
    suspendu: bool,
) -> Result<Dynamic, AppError> {
    set_sandbox_suspended_for(&state, &sujet, None, &nom, suspendu).await?;
    let mut map = Map::new();
    map.insert("name".into(), Dynamic::from(nom));
    map.insert("suspended".into(), Dynamic::from(suspendu));
    Ok(Dynamic::from(map))
}

/// `set_vscode(#{ name, enabled })` : écrit `spec.vscode` via la fonction de service
/// `set_sandbox_vscode_for` (`../api/sandboxes.rs`) SANS redémarrer le Pod — immuable,
/// `vscode` est dans l'empreinte de dérive du controller. `restart_required` vaut `true`
/// quand la valeur change ET que la phase avant patch (lue via `list_sandboxes_for` avant
/// le patch, qui n'écrit que `spec`) n'est pas `Suspended` : le Pod en marche porte l'ancienne
/// option, seul suspendre → reprendre le recrée. `#{ name, vscode, restart_required }`.
async fn activer_vscode(
    state: AppState,
    sujet: String,
    nom: String,
    enabled: bool,
) -> Result<Dynamic, AppError> {
    // État avant patch : l'ancienne valeur (plus lisible qu'après) et la phase. La
    // sandbox absente de la liste : le patch lui-même rendra `VNL-APP-DOM-002`
    // (introuvable ou interdit, sans distinction).
    let avant = list_sandboxes_for(&state, &sujet, None, None)
        .await?
        .into_iter()
        .find(|sandbox| sandbox.metadata.name.as_deref() == Some(nom.as_str()));
    set_sandbox_vscode_for(&state, &sujet, None, &nom, enabled).await?;
    let restart_required = avant
        .as_ref()
        .is_some_and(|sandbox| sandbox.spec.vscode != enabled && phase(sandbox) != PHASE_SUSPENDUE);
    let mut map = Map::new();
    map.insert("name".into(), Dynamic::from(nom));
    map.insert("vscode".into(), Dynamic::from(enabled));
    map.insert("restart_required".into(), Dynamic::from(restart_required));
    Ok(Dynamic::from(map))
}

// ---------------------------------------------------------------------------
// Tests — Scenarios testables hors cluster (`./domain_module.sdd` Tasks)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use vanyline_crds::{ProjectSpec, SandboxStatus};

    /// Scenario « argument inconnu » — `create_project(#{name, repo_url, couleur})` :
    /// `VNL-APP-DOM-001` NOMME le champ fautif (`couleur`).
    #[test]
    fn argument_inconnu_nomme_le_champ() {
        let mut map = Map::new();
        map.insert("name".into(), Dynamic::from("x"));
        map.insert("repo_url".into(), Dynamic::from("u"));
        map.insert("couleur".into(), Dynamic::from("rouge"));
        let err = arguments_creer_projet(&map)
            .err()
            .expect("un champ inconnu est refusé");
        let message = err.message();
        assert!(
            message.contains("VNL-APP-DOM-001"),
            "code DOM-001 : {message}"
        );
        assert!(
            message.contains("couleur"),
            "le champ fautif est nommé : {message}"
        );
    }

    /// `Raises` — arguments manquants ou mal typés sur chaque fonction : `VNL-APP-DOM-001`
    /// nomme le champ fautif.
    #[test]
    fn arguments_manquants_ou_mal_types() {
        // `repo_url` manquant à create_project.
        let mut map = Map::new();
        map.insert("name".into(), Dynamic::from("x"));
        let message = arguments_creer_projet(&map)
            .err()
            .expect("repo_url manquant")
            .message()
            .to_string();
        assert!(
            message.contains("VNL-APP-DOM-001"),
            "code DOM-001 : {message}"
        );
        assert!(message.contains("repo_url"), "champ nommé : {message}");

        // `branch` manquant à create_sandbox.
        let mut map = Map::new();
        map.insert("name".into(), Dynamic::from("s"));
        map.insert("project".into(), Dynamic::from("p"));
        let message = arguments_creer_sandbox(&map)
            .expect_err("branch manquant")
            .message()
            .to_string();
        assert!(
            message.contains("VNL-APP-DOM-001"),
            "code DOM-001 : {message}"
        );
        assert!(message.contains("branch"), "champ nommé : {message}");

        // `suspended` mal typé (chaîne) à set_suspended.
        let mut map = Map::new();
        map.insert("name".into(), Dynamic::from("s"));
        map.insert("suspended".into(), Dynamic::from("oui"));
        let message = arguments_set_suspended(&map)
            .expect_err("suspended non booléen")
            .message()
            .to_string();
        assert!(
            message.contains("VNL-APP-DOM-001"),
            "code DOM-001 : {message}"
        );
        assert!(message.contains("suspended"), "champ nommé : {message}");

        // `project` mal typé (entier) à list_sandboxes.
        let mut map = Map::new();
        map.insert("project".into(), Dynamic::from(1));
        let message = arguments_list_sandboxes(&map)
            .expect_err("project non texte")
            .message()
            .to_string();
        assert!(
            message.contains("VNL-APP-DOM-001"),
            "code DOM-001 : {message}"
        );
        assert!(message.contains("project"), "champ nommé : {message}");
    }

    /// Scenario « aucune suppression » — la liste des fonctions du module ne contient
    /// AUCUNE fonction de suppression, et exactement les six du contrat (`set_vscode`
    /// ajoutée en alpha.21).
    #[test]
    fn aucune_fonction_de_suppression() {
        let module = DomainModule::new(etat_test());
        let noms: Vec<&str> = module
            .functions(&HostCall::new("sub-ana"))
            .iter()
            .map(|fonction| fonction.name)
            .collect();
        let mut tries = noms.clone();
        tries.sort_unstable();
        assert_eq!(
            tries,
            [
                "create_project",
                "create_sandbox",
                "list_projects",
                "list_sandboxes",
                "set_suspended",
                "set_vscode",
            ],
            "exactement les six fonctions du contrat, obtenus : {noms:?}"
        );
        for nom in &noms {
            let basse = nom.to_lowercase();
            assert!(
                !basse.contains("delete")
                    && !basse.contains("remove")
                    && !basse.contains("destroy")
                    && !basse.contains("suppress")
                    && !basse.contains("purge"),
                "aucune fonction de suppression : {nom}"
            );
        }
    }

    /// `Raises` — `VNL-APP-DOM-002` : introuvable OU interdit, sans distinction.
    #[test]
    fn traduire_introuvable_ou_interdit_sans_distinction() {
        for erreur in [
            AppError::Forbidden,
            AppError::K8sNotFound("projects « autre »".into()),
        ] {
            let message = traduire(&erreur).message().to_string();
            assert!(
                message.contains("VNL-APP-DOM-002"),
                "pas de distinction : {message}"
            );
        }
    }

    /// `Raises` — `VNL-APP-DOM-003` : nom invalide ou déjà pris, avec la cause d'origine
    /// lisible (conflit 409, branche vide `SandboxBranchEmpty`).
    #[test]
    fn traduire_nom_invalide_ou_pris_porte_la_cause() {
        let message = traduire(&AppError::SandboxBranchEmpty)
            .message()
            .to_string();
        assert!(
            message.contains("VNL-APP-DOM-003"),
            "code DOM-003 : {message}"
        );
        assert!(message.contains("branch"), "cause lisible : {message}");

        // Conflit 409 de l'apiserver (nom déjà pris) : la cause d'origine suit.
        let conflit = AppError::K8sApiError(
            "VNL-K8S-002: Kubernetes API error: ApiError: Status { code: 409, reason: \"AlreadyExists\" }"
                .into(),
        );
        let message = traduire(&conflit).message().to_string();
        assert!(
            message.contains("VNL-APP-DOM-003"),
            "conflit 409 -> DOM-003 : {message}"
        );
        assert!(
            message.contains("AlreadyExists"),
            "cause d'origine lisible : {message}"
        );
    }

    /// `Raises` — `VNL-APP-DOM-004` : cluster indisponible (toute autre erreur K8s/réseau),
    /// JAMAIS de trace interne ni de secret dans le message rendu.
    #[test]
    fn traduire_cluster_indisponible_sans_trace_interne() {
        for erreur in [
            AppError::K8sConfigError("detail-secret-du-cluster".into()),
            AppError::K8sApiError("connexion refusée vers l'apiserver".into()),
            AppError::InternalError("detail-interne".into()),
            AppError::RequestError(reqwest_factice()),
        ] {
            let message = traduire(&erreur).message().to_string();
            assert!(
                message.contains("VNL-APP-DOM-004"),
                "cluster indisponible : {message}"
            );
            assert!(
                !message.contains("detail-secret-du-cluster")
                    && !message.contains("detail-interne"),
                "aucune trace interne : {message}"
            );
        }
    }

    /// Projections — un Project se projette en `#{ name, repo_url, phase }` et RIEN d'autre
    /// (le status d'un Project ne porte pas de phase : `Unknown`).
    #[test]
    fn projection_projet_seule_les_champs_listes() {
        let projet = Project::new(
            "vynil",
            ProjectSpec {
                owner: "ana".to_string(),
                repo_url: "git@github.com:vynil-org/vynil.git".to_string(),
                default_branch: None,
                storage_size: None,
                storage_class: None,
                storage_access_mode: None,
                git_secret: None,
                caches: None,
                fetch_interval: None,
                egress: Vec::new(),
            },
        );
        let map = projet_vers_map(&projet);
        assert_eq!(map.len(), 3, "exactement trois champs : {map:?}");
        assert_eq!(champ(&map, "name"), Some("vynil".to_string()));
        assert_eq!(
            champ(&map, "repo_url"),
            Some("git@github.com:vynil-org/vynil.git".to_string())
        );
        assert_eq!(
            champ(&map, "phase"),
            Some("Unknown".to_string()),
            "le status d'un Project ne porte pas de phase"
        );
    }

    /// Projections — une Sandbox se projette en `#{ name, project, branch, phase, vscode }` ; la
    /// phase vient du status s'il la porte, sinon `Unknown` ; `vscode` vient de la spec.
    #[test]
    fn projection_sandbox_phase_du_status_ou_unknown() {
        let spec = SandboxSpec {
            project: "vynil".to_string(),
            branch: "main".to_string(),
            toolchains: Vec::new(),
            image: None,
            resources: None,
            egress: Vec::new(),
            suspended: false,
            vscode: false,
        };
        let mut sandbox = Sandbox::new("dev", spec.clone());
        let map = sandbox_vers_map(&sandbox);
        assert_eq!(map.len(), 5, "exactement cinq champs : {map:?}");
        assert_eq!(champ(&map, "name"), Some("dev".to_string()));
        assert_eq!(champ(&map, "project"), Some("vynil".to_string()));
        assert_eq!(champ(&map, "branch"), Some("main".to_string()));
        assert_eq!(
            champ(&map, "phase"),
            Some("Unknown".to_string()),
            "sans status, la phase est Unknown"
        );
        assert_eq!(
            booleen_champ(&map, "vscode"),
            Some(false),
            "`vscode` vient de la spec"
        );

        sandbox.status = Some(SandboxStatus {
            phase: Some("Running".to_string()),
            ..SandboxStatus::default()
        });
        let map = sandbox_vers_map(&sandbox);
        assert_eq!(
            champ(&map, "phase"),
            Some("Running".to_string()),
            "la phase vient du status quand il la porte"
        );

        let spec_vscode = SandboxSpec {
            vscode: true,
            ..spec
        };
        let sandbox = Sandbox::new("dev", spec_vscode);
        let map = sandbox_vers_map(&sandbox);
        assert_eq!(
            booleen_champ(&map, "vscode"),
            Some(true),
            "une sandbox créée avec `vscode: true` le rend"
        );
    }

    /// Scenario « créer avec VS Code » — `create_sandbox(#{ name, project, branch, vscode? })` :
    /// `vscode` absent → défaut `false` ; `vscode: true` → lu ; `vscode: "oui"` →
    /// `VNL-APP-DOM-001` nommant le champ.
    #[test]
    fn arguments_creer_sandbox_lit_vscode_optionnel() {
        // Sans `vscode` : le défaut est false.
        let mut map = Map::new();
        map.insert("name".into(), Dynamic::from("s"));
        map.insert("project".into(), Dynamic::from("p"));
        map.insert("branch".into(), Dynamic::from("main"));
        let (_, spec) = arguments_creer_sandbox(&map).expect("arguments valides");
        assert!(!spec.vscode, "`vscode` absent vaut false");

        // `vscode: true` : lu dans la spec.
        let mut map = Map::new();
        map.insert("name".into(), Dynamic::from("s"));
        map.insert("project".into(), Dynamic::from("p"));
        map.insert("branch".into(), Dynamic::from("main"));
        map.insert("vscode".into(), Dynamic::from(true));
        let (_, spec) = arguments_creer_sandbox(&map).expect("arguments valides");
        assert!(spec.vscode, "`vscode: true` est lu");

        // `vscode: "oui"` : mal typé — le message NOMME le champ fautif.
        let mut map = Map::new();
        map.insert("name".into(), Dynamic::from("s"));
        map.insert("project".into(), Dynamic::from("p"));
        map.insert("branch".into(), Dynamic::from("main"));
        map.insert("vscode".into(), Dynamic::from("oui"));
        let message = arguments_creer_sandbox(&map)
            .expect_err("vscode non booléen")
            .message()
            .to_string();
        assert!(
            message.contains("VNL-APP-DOM-001"),
            "code DOM-001 : {message}"
        );
        assert!(message.contains("vscode"), "champ nommé : {message}");
    }

    /// Scenario « argument de `set_vscode` » — `set_vscode(#{ name, enabled })` :
    /// `enabled` manquant ou mal typé, ou champ inconnu → `VNL-APP-DOM-001` nommant
    /// le champ fautif ; arguments valides → `(name, enabled)`.
    #[test]
    fn argument_de_set_vscode() {
        // `enabled` manquant.
        let mut map = Map::new();
        map.insert("name".into(), Dynamic::from("dev"));
        let message = arguments_set_vscode(&map)
            .expect_err("enabled manquant")
            .message()
            .to_string();
        assert!(
            message.contains("VNL-APP-DOM-001"),
            "code DOM-001 : {message}"
        );
        assert!(message.contains("enabled"), "champ nommé : {message}");

        // `enabled` mal typé (chaîne).
        let mut map = Map::new();
        map.insert("name".into(), Dynamic::from("dev"));
        map.insert("enabled".into(), Dynamic::from("oui"));
        let message = arguments_set_vscode(&map)
            .expect_err("enabled non booléen")
            .message()
            .to_string();
        assert!(
            message.contains("VNL-APP-DOM-001"),
            "code DOM-001 : {message}"
        );
        assert!(message.contains("enabled"), "champ nommé : {message}");

        // Champ inconnu à côté d'un `enabled` valide.
        let mut map = Map::new();
        map.insert("name".into(), Dynamic::from("dev"));
        map.insert("enabled".into(), Dynamic::from(true));
        map.insert("couleur".into(), Dynamic::from(1));
        let message = arguments_set_vscode(&map)
            .expect_err("champ inconnu")
            .message()
            .to_string();
        assert!(
            message.contains("VNL-APP-DOM-001"),
            "code DOM-001 : {message}"
        );
        assert!(message.contains("couleur"), "champ nommé : {message}");

        // Arguments valides : le nom et le booléen ressortent.
        let mut map = Map::new();
        map.insert("name".into(), Dynamic::from("dev"));
        map.insert("enabled".into(), Dynamic::from(true));
        let (nom, enabled) = arguments_set_vscode(&map).expect("arguments valides");
        assert_eq!(nom, "dev");
        assert!(enabled);
    }

    /// Valeur texte d'un champ de la map rendue au script.
    fn champ(map: &Map, cle: &str) -> Option<String> {
        map.get(cle).cloned().and_then(Dynamic::try_cast::<String>)
    }

    /// Valeur booléenne d'un champ de la map rendue au script.
    fn booleen_champ(map: &Map, cle: &str) -> Option<bool> {
        map.get(cle).cloned().and_then(Dynamic::try_cast::<bool>)
    }

    /// Erreur reqwest factice (builder invalide, aucune I/O) pour la traduction 004.
    fn reqwest_factice() -> reqwest::Error {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        runtime
            .block_on(reqwest::Client::new().get("::pas une url").send())
            .expect_err("URL invalide")
    }

    /// `AppState` de test pour la construction du module (aucun appel réseau dans ces
    /// tests : seules les listes de fonctions et les fonctions pures sont exercées).
    fn etat_test() -> AppState {
        AppState {
            config: config_test(),
            cookie_key: cookie::Key::from(&[0u8; 64]),
            k8s: Arc::new(tokio::sync::Mutex::new(None)),
            auth: crate::auth::test_support::test_auth_state(),
            shared_sandbox_state: crate::ws::sandbox_state::SharedState::new(),
            workflow: None,
            feeds: None,
            widgets: crate::widgets::runtime::WidgetRuntime::pour_tests(),
        }
    }

    /// Configuration de test (mêmes valeurs que les tests de `../api/sandboxes.rs`).
    fn config_test() -> crate::config::Config {
        crate::config::Config {
            oidc_issuer_url: "https://issuer.example.com".to_string(),
            oidc_client_id: "client-id".to_string(),
            oidc_client_secret: "client-secret".to_string(),
            oidc_redirect_url: "https://app.example.com/callback".to_string(),
            oidc_scopes: vec![],
            oidc_ca_cert: None,
            oidc_connect_timeout: std::time::Duration::from_secs(5),
            oidc_timeout: std::time::Duration::from_secs(15),
            cookie_secret: "0".repeat(64),
            database_url: "postgres://localhost/test".to_string(),
            listen_addr: "0.0.0.0:8080".to_string(),
            static_dir: "./static".to_string(),
            k8s_namespace: None,
            application_name: None,
            default_home_storage_class: None,
            default_home_access_mode: None,
            default_project_storage_class: None,
            default_project_access_mode: None,
            restate_admin_url: None,
            restate_ingress_url: None,
            workflow_listen: "0.0.0.0:9080".to_string(),
            workflow_deployment_url: None,
            subagent_max_secs: 2700,
            widget_max_duration: std::time::Duration::from_secs(300),
            widget_max_operations: 0,
            widget_max_result_bytes: 1_048_576,
        }
    }
}
