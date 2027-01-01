//! Le module d'hôte `domain` (`./domain_module.sdd`) : la façon dont un agent crée et pilote
//! les projets et les sandboxes de l'utilisateur (`dsd/app/sessions.md#DEC-15`). Il agit par les
//! MÊMES fonctions de service que les routes REST (`../api/projects.rs`, `../api/sandboxes.rs`)
//! sous l'identité de l'appelant (`HostCall::subject`) : aucune seconde logique d'autorisation
//! ni de nommage. La suppression d'une sandbox est exposée (`delete_sandbox`, 0.1.1) mais
//! REFUSÉE si du travail serait perdu (`VNL-APP-DOM-005`) ; la suppression d'un projet reste
//! un geste de l'utilisateur (`Must not`).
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
use crate::api::projects::{
    CreateProjectBody, create_project_for, list_projects_for, update_project_for,
};
use crate::api::sandboxes::{
    create_sandbox_for, delete_sandbox_for, list_sandboxes_for, read_sandbox_git_for,
    set_sandbox_suspended_for, set_sandbox_vscode_for,
};
use crate::error::AppError;

/// Nom du module d'hôte (`./domain_module.sdd` `Exposes`).
pub(crate) const DOMAIN_MODULE: &str = "domain";

/// Le module d'hôte `domain` : les huit fonctions du contrat, sous l'identité de l'appelant,
/// construites sur un `AppState` cloné. `list_projects` et `list_sandboxes` — les seules
/// fonctions dont aucune clé n'est obligatoire — sont publiées aux DEUX arités (0 et 1,
/// 0.2.0 `Must` « Sans argument »). `delete_sandbox` refuse toute suppression où du
/// travail serait perdu (`VNL-APP-DOM-005`, `Must not`).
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
            // 0.2.0 `Must` « Sans argument » : rhai résout les fonctions par arité,
            // `list_projects()` et `list_projects(#{})` sont donc DEUX fonctions du
            // même nom — les deux arités sont enregistrées, mêmes corps de service.
            fonction_arite("list_projects", 0, {
                let (state, sujet) = (state.clone(), sujet.clone());
                move |_args: &mut [Dynamic]| {
                    let (state, sujet) = (state.clone(), sujet.clone());
                    pont(async move { lister_projets(state, sujet).await })
                }
            }),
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
            fonction("update_project", {
                let (state, sujet) = (state.clone(), sujet.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0])?;
                    let (nom, depot) = arguments_update_projet(&map)?;
                    let (state, sujet) = (state.clone(), sujet.clone());
                    pont(async move { changer_depot(state, sujet, nom, depot).await })
                }
            }),
            // 0.2.0 `Must` « Sans argument » : `list_sandboxes()` vaut
            // `list_sandboxes(#{})` — `project` est optionnelle, la fonction est
            // publiée aux deux arités.
            fonction_arite("list_sandboxes", 0, {
                let (state, sujet) = (state.clone(), sujet.clone());
                move |_args: &mut [Dynamic]| {
                    let (state, sujet) = (state.clone(), sujet.clone());
                    pont(async move { lister_sandboxes(state, sujet, None).await })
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
            fonction("delete_sandbox", {
                let (state, sujet) = (state.clone(), sujet.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0])?;
                    let nom = arguments_supprimer_sandbox(&map)?;
                    let (state, sujet) = (state.clone(), sujet.clone());
                    pont_host(async move { supprimer_sandbox(state, sujet, nom).await })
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
// `pub(super)` : réutilisées à l'identique par `./project_module.sdd` (le module
// `project_sandboxes` agit par les MÊMES fonctions — aucune seconde logique).
pub(super) fn fonction(
    nom: &'static str,
    corps: impl Fn(&mut [Dynamic]) -> Result<Dynamic, HostCallError> + Send + Sync + 'static,
) -> HostFunction {
    fonction_arite(nom, 1, corps)
}

/// Enregistre le corps d'une fonction d'hôte sous son nom à l'arité `arite` : rhai
/// résout les fonctions par arité, deux arités du même nom coexistent — c'est ce
/// qui publie `list_projects()` ET `list_projects(#{})` (0.2.0 `Must` « Sans
/// argument »). Un appel d'une arité différente est une fonction inconnue pour
/// rhai (contrat [`HostFunction`]).
fn fonction_arite(
    nom: &'static str,
    arite: usize,
    corps: impl Fn(&mut [Dynamic]) -> Result<Dynamic, HostCallError> + Send + Sync + 'static,
) -> HostFunction {
    HostFunction {
        name: nom,
        params: arite,
        call: Arc::new(corps),
    }
}

/// `VNL-APP-DOM-001` : argument manquant, inconnu ou mal typé — le message NOMME le champ
/// fautif, ce qu'un modèle peut corriger.
fn argument_inconnu(detail: &str) -> HostCallError {
    HostCallError::new(format!("VNL-APP-DOM-001: {detail}"))
}

/// `VNL-APP-DOM-002` : projet ou sandbox introuvable OU interdit, sans distinction.
pub(super) fn introuvable() -> HostCallError {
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

/// La phase rendue quand le status ne la porte pas (Sandbox sans phase, Project
/// sans status — 0.2.0).
const PHASE_INCONNUE: &str = "Unknown";

/// La phase d'un Project dont le clone bare initial est en place
/// (`status.cloned`) — la dérivée que montre l'interface (`ws/sandbox_state.rs`).
const PHASE_CLONEE: &str = "Cloned";

/// La phase d'un Project dont le status est présent mais le clone bare initial
/// pas encore en place (`status.cloned` faux).
const PHASE_CLONAGE: &str = "Cloning";

/// La phase de la sandbox suspendue (nommage du controller, `crds/src/lib.rs` :
/// `Provisioning | Running | Failed | Suspended`) — pas de Pod ; `restart_required`
/// vaut `false` en cette phase (`./domain_module.sdd` `Must`).
const PHASE_SUSPENDUE: &str = "Suspended";

/// La phase d'une sandbox dont le Pod tourne — la seule phase au worktree
/// vérifiable (`delete_sandbox`, `./domain_module.sdd` 0.1.1 : suspendue ou pas
/// prête = état invérifiable).
const PHASE_RUNNING: &str = "Running";

/// Valeur de `branch` dans `GET /git/status` quand HEAD est détaché (sandbox
/// `GitStatus`) — état invérifiable, jamais de suppression par défaut.
const BRANCH_DETACHEE: &str = "(detached)";

/// La condition K8s du status d'un Project dont le changement d'URL du dépôt
/// a échoué définitivement (controller `RepoUrlApplied` `False`/`SetUrlFailed`,
/// `../api/projects.sdd` 0.2.0).
const CONDITION_REPO_URL: &str = "RepoUrlApplied";

/// Valeur de la clé `repo_url_error` rendue par `list_projects` quand la
/// condition `RepoUrlApplied` est `False` (0.2.0 `Must`) : message fixe,
/// aucune sortie du Job ni URL du dépôt n'y figure.
const REPO_URL_ERREUR: &str = "la nouvelle adresse n'a pas pu être appliquée";

/// L'argument unique d'un appel : une map.
pub(super) fn argument(valeur: &Dynamic) -> Result<Map, HostCallError> {
    valeur
        .clone()
        .try_cast::<Map>()
        .ok_or_else(|| argument_inconnu("expected a map argument"))
}

/// Verrou de clés : toute clé hors de `attendues` est un champ inconnu — le message nomme
/// le champ fautif ; les clés obligatoires sont vérifiées par les extracteurs appelés ensuite.
pub(super) fn verrouiller_cles(map: &Map, attendues: &[&str]) -> Result<(), HostCallError> {
    for cle in map.keys() {
        let nom = cle.to_string();
        if !attendues.contains(&nom.as_str()) {
            return Err(argument_inconnu(&format!("unknown field: {nom}")));
        }
    }
    Ok(())
}

/// Clé texte obligatoire.
pub(super) fn texte(map: &Map, cle: &str) -> Result<String, HostCallError> {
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
pub(super) fn option_booleen(map: &Map, cle: &str) -> Result<bool, HostCallError> {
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

/// Arguments de `update_project(#{ name, repo_url })` (0.2.0) : les deux clés
/// sont obligatoires et textuelles ; un champ manquant, inconnu ou mal typé
/// nomme le champ fautif (`VNL-APP-DOM-001`).
fn arguments_update_projet(map: &Map) -> Result<(String, String), HostCallError> {
    verrouiller_cles(map, &["name", "repo_url"])?;
    Ok((texte(map, "name")?, texte(map, "repo_url")?))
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
pub(super) fn arguments_set_suspended(map: &Map) -> Result<(String, bool), HostCallError> {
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

/// Arguments de `delete_sandbox(#{ name })` : la seule clé est `name`
/// (texte obligatoire) ; tout autre champ est refusé par `VNL-APP-DOM-001`
/// nommant le champ fautif.
pub(super) fn arguments_supprimer_sandbox(map: &Map) -> Result<String, HostCallError> {
    verrouiller_cles(map, &["name"])?;
    texte(map, "name")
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
pub(super) fn traduire(erreur: &AppError) -> HostCallError {
    match erreur {
        // Introuvable ou interdit : sans distinction.
        AppError::Forbidden | AppError::K8sNotFound(_) => introuvable(),
        // Branche vide ou blanche, URL de dépôt vide/blanche/`-` : nom invalide,
        // cause lisible (422).
        AppError::SandboxBranchEmpty | AppError::ProjectRepoUrlInvalid => {
            invalide(&erreur.to_string())
        }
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

/// Projection d'un Project vers sa map de sortie : `#{ name, repo_url, phase, last_fetch }`
/// et RIEN d'autre (`Must` : aucun jeton, aucun secret) — plus la clé `repo_url_error`
/// UNIQUEMENT quand la condition `RepoUrlApplied` est `False` (0.2.0 `Must`). `phase`
/// vaut `Cloned` (`status.cloned`), `Cloning` (status présent, pas cloné) ou `Unknown`
/// (sans status) ; `last_fetch` est la date RFC 3339 de `status.lastFetch`, ou `()`.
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
    map.insert("phase".into(), Dynamic::from(phase_projet(projet)));
    map.insert("last_fetch".into(), dernier_fetch(projet));
    if condition_repo_url_echouee(projet) {
        map.insert("repo_url_error".into(), Dynamic::from(REPO_URL_ERREUR));
    }
    map
}

/// `true` quand le status du Project porte la condition `RepoUrlApplied` à
/// `False` — le changement d'URL du dépôt a échoué définitivement (controller,
/// `SetUrlFailed`).
fn condition_repo_url_echouee(projet: &Project) -> bool {
    projet.status.as_ref().is_some_and(|status| {
        status
            .conditions
            .iter()
            .any(|condition| condition.type_ == CONDITION_REPO_URL && condition.status == "False")
    })
}

/// La phase d'un Project (0.2.0, `Must`) : `Cloned` si `status.cloned`, `Cloning` si le
/// status est présent sans être cloné, `Unknown` sans status — la dérivée que montre
/// l'interface (`ws/sandbox_state.rs`).
fn phase_projet(projet: &Project) -> &'static str {
    match projet.status.as_ref() {
        Some(status) if status.cloned => PHASE_CLONEE,
        Some(_) => PHASE_CLONAGE,
        None => PHASE_INCONNUE,
    }
}

/// Le dernier fetch réussi d'un Project en date RFC 3339 (`status.lastFetch`), ou `()`
/// quand le status ne le porte pas.
fn dernier_fetch(projet: &Project) -> Dynamic {
    match projet
        .status
        .as_ref()
        .and_then(|status| status.last_fetch.as_ref())
    {
        Some(time) => Dynamic::from(time.0.to_string()),
        None => Dynamic::from(()),
    }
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

/// Même pont pour la suppression (`delete_sandbox`) : le flux asynchrone rend
/// DÉJÀ un [`HostCallError`] (les refus `VNL-APP-DOM-005` sont des erreurs de
/// module, pas des erreurs de service — [`traduire`] ne s'y applique pas) ;
/// seule une panne du pont devient `VNL-APP-DOM-004`.
pub(super) fn pont_host<T>(
    requete: impl std::future::Future<Output = Result<T, HostCallError>>,
) -> Result<T, HostCallError> {
    vynil_core::rt::block_on(requete).map_err(|panne| {
        tracing::warn!(error = %panne, "domain host module: bridge failure");
        HostCallError::new("VNL-APP-DOM-004: cluster unavailable")
    })?
}

/// Scenario `créer un projet puis une sandbox` — `list_projects(#{})` : les projets de
/// l'appelant, `#{ name, repo_url, phase, last_fetch }` par projet.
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

/// `update_project(#{ name, repo_url })` (0.2.0) : change l'URL du dépôt via la
/// fonction de service `update_project_for` (`../api/projects.rs`) — la MÊME que
/// la route REST `PATCH /api/projects/{name}` et `/mcp/domain` ; mêmes refus
/// (`VNL-APP-DOM-002` projet d'un autre, `VNL-APP-DOM-003` URL vide/blanche/`-`
/// traduite depuis `VNL-APP-PRJ-001`). `#{ name, repo_url }` en sortie (la
/// `repo_url` rendue est celle demandée).
async fn changer_depot(
    state: AppState,
    sujet: String,
    nom: String,
    depot: String,
) -> Result<Dynamic, AppError> {
    let rendu = depot.clone();
    update_project_for(&state, &sujet, None, &nom, &depot).await?;
    let mut map = Map::new();
    map.insert("name".into(), Dynamic::from(nom));
    map.insert("repo_url".into(), Dynamic::from(rendu));
    Ok(Dynamic::from(map))
}

/// `list_sandboxes(#{ project? })` : les sandboxes de l'appelant (restreintes au projet
/// demandé), `#{ name, project, branch, phase, vscode }` par sandbox.
pub(super) async fn lister_sandboxes(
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
pub(super) async fn creer_sandbox(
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
pub(super) async fn suspendre(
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

/// Réponse de `delete_sandbox` : `#{ name, deleted: true }`.
fn reponse_suppression(nom: &str) -> Dynamic {
    let mut map = Map::new();
    map.insert("name".into(), Dynamic::from(nom.to_owned()));
    map.insert("deleted".into(), Dynamic::from(true));
    Dynamic::from(map)
}

/// `delete_sandbox(#{ name })` (0.1.1) : supprime la sandbox de l'appelant
/// SEULEMENT s'il n'y a rien à perdre. Avant toute suppression, lit
/// `GET /git/status`, `GET /git/branches` et `GET /git/unpushed` par le relais de
/// l'app (jeton de l'Owner) et laisse la décision pure ([`decision_suppression`])
/// trancher : les états refusés (`VNL-APP-DOM-005`) — suspendue/pas prête, HEAD
/// détaché, statut sans `untracked_all: true` (image < 0.1.1), fusion en cours,
/// relais en erreur, réponse illisible, fichiers à une entrée, commits non
/// poussés. Une sandbox absente de la liste vérifiée rend `VNL-APP-DOM-002` sans
/// qu'aucune suppression ne soit tentée. La suppression elle-même passe par
/// [`delete_sandbox_for`] — la MÊME fonction que la route REST. Rend
/// `#{ name, deleted: true }`.
///
/// Limites connues (spec) : une écriture entre la vérification et la
/// suppression n'est pas vue ; les fichiers ignorés par git sont supprimés
/// avec le worktree.
pub(super) async fn supprimer_sandbox(
    state: AppState,
    sujet: String,
    nom: String,
) -> Result<Dynamic, HostCallError> {
    // Sandbox et phase : le même service que la liste. Absente de la liste
    // vérifiée (introuvable ou interdite) : AUCUNE suppression n'est tentée sans
    // vérification — `VNL-APP-DOM-002`, sans distinction (Scenario « sandbox
    // absente de la liste »).
    let avant = list_sandboxes_for(&state, &sujet, None, None)
        .await
        .map_err(|erreur| traduire(&erreur))?;
    let Some(sandbox) = avant
        .iter()
        .find(|candidate| candidate.metadata.name.as_deref() == Some(nom.as_str()))
    else {
        return Err(introuvable());
    };
    // Phase avant lecture : seule une sandbox en marche a un worktree
    // vérifiable (suspendue : pas de Pod ; sinon : pas prête) — refus sans lire.
    let phase_avant = phase(sandbox);
    if phase_avant != PHASE_RUNNING {
        return Err(refus_phase(&phase_avant));
    }
    // Lectures git par le relais (jeton de l'Owner) : résultat par extrémité.
    let relais = read_sandbox_git_for(&state, &sujet, None, &nom)
        .await
        .map_err(|erreur| traduire(&erreur))?;
    let statut = relais
        .statut
        .map_err(|_| "relais git en erreur")
        .and_then(|valeur| lire_statut(&valeur));
    let non_pousses = relais
        .non_pousses
        .map_err(|_| "relais git en erreur")
        .and_then(|valeur| lire_non_pousses(&valeur));
    let merging = relais
        .branches
        .map_err(|_| "relais git en erreur")
        .and_then(|valeur| lire_merging(&valeur));
    decision_suppression(&phase_avant, statut, merging, non_pousses)?;
    delete_sandbox_for(&state, &sujet, None, &nom)
        .await
        .map_err(|erreur| traduire(&erreur))?;
    Ok(reponse_suppression(&nom))
}

// ---------------------------------------------------------------------------
// `delete_sandbox` (0.1.1) — état lu, décision pure
// ---------------------------------------------------------------------------

/// Nombre de chemins de fichiers nommés dans un message `VNL-APP-DOM-005` : le
/// message reste lisible par un modèle ; le compte total est toujours dit.
const PLAFOND_CHEMINS: usize = 5;

/// État de `GET /git/status` utilisé par la décision de suppression : la
/// branche, les chemins des fichiers à une entrée (modifiée, indexée, non
/// suivie, en conflit — toute entrée du statut est du travail à perdre) et
/// l'assurance que TOUS les non suivis sont listés (`untracked_all`).
struct EtatGitLu {
    /// Valeur de `branch` (`"(detached)"` quand HEAD est détaché).
    branch: String,
    /// Chemins des fichiers à une entrée, dans l'ordre de la sortie git.
    chemins: Vec<String>,
    /// `true` quand le statut de la sandbox garantit que tous les fichiers non
    /// suivis sont listés (image ≥ 0.1.1 : `run_status` force
    /// `--untracked-files=all` et porte `untracked_all: true`). `false` sur une
    /// image antérieure, qui peut masquer des non suivis (`status.showUntrackedFiles`) :
    /// état invérifiable, la décision refuse (« redémarrer la sandbox »,
    /// `./domain_module.sdd` 0.1.1).
    untracked_all: bool,
}

/// État de `GET /git/unpushed` utilisé par la décision de suppression.
struct NonPoussesLu {
    /// Nombre de commits non poussés.
    commits: usize,
}

/// Parse le corps de `GET /git/status` pour la décision : `branch`, les chemins
/// des entrées (`files[].path`) et `untracked_all`. Toute autre forme (champ
/// obligatoire manquant, champ mal typé) est une « réponse illisible » — jamais
/// de suppression par défaut. `untracked_all` absent ou non booléen vaut `false`
/// (image antérieure à 0.1.1) : ce n'est PAS une réponse illisible, c'est un
/// état que la décision refuse (« redémarrer la sandbox », Scenario
/// « fichiers non suivis masqués »).
fn lire_statut(valeur: &serde_json::Value) -> Result<EtatGitLu, &'static str> {
    let branch = valeur
        .get("branch")
        .and_then(serde_json::Value::as_str)
        .ok_or("réponse illisible")?;
    let fichiers = valeur
        .get("files")
        .and_then(serde_json::Value::as_array)
        .ok_or("réponse illisible")?;
    let mut chemins = Vec::with_capacity(fichiers.len());
    for entree in fichiers {
        let chemin = entree
            .get("path")
            .and_then(serde_json::Value::as_str)
            .ok_or("réponse illisible")?;
        chemins.push(chemin.to_owned());
    }
    // Absent (image < 0.1.1) ou non booléen → `false` : la décision refusera.
    let untracked_all = valeur
        .get("untracked_all")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    Ok(EtatGitLu {
        branch: (*branch).to_owned(),
        chemins,
        untracked_all,
    })
}

/// Parse le corps de `GET /git/unpushed` pour la décision : le nombre de
/// commits (`commits`). Toute autre forme est une « réponse illisible ».
fn lire_non_pousses(valeur: &serde_json::Value) -> Result<NonPoussesLu, &'static str> {
    let commits = valeur
        .get("commits")
        .and_then(serde_json::Value::as_array)
        .ok_or("réponse illisible")?;
    Ok(NonPoussesLu {
        commits: commits.len(),
    })
}

/// Parse le corps de `GET /git/branches` pour la décision : le booléen
/// `merging` (fusion en cours, `MERGE_HEAD` présent). Toute autre forme (champ
/// manquant ou mal typé) est une « réponse illisible » — jamais de suppression
/// par défaut.
fn lire_merging(valeur: &serde_json::Value) -> Result<bool, &'static str> {
    valeur
        .get("merging")
        .and_then(serde_json::Value::as_bool)
        .ok_or("réponse illisible")
}

/// `VNL-APP-DOM-005` : suppression REFUSÉE — rien n'est supprimé. `detail`
/// dit ce qui serait perdu (combien de fichiers et de commits, avec les
/// premiers chemins) ou pourquoi l'état est invérifiable (cause et quoi faire).
fn refus(detail: &str) -> HostCallError {
    HostCallError::new(format!("VNL-APP-DOM-005: {detail}"))
}

/// Refus pour une sandbox qui n'est pas en marche : suspendue → la reprendre
/// (`set_suspended` à `false`) ; sinon → pas prête, état git invérifiable.
fn refus_phase(phase: &str) -> HostCallError {
    if phase == PHASE_SUSPENDUE {
        refus(
            "suppression refusée : la sandbox est suspendue, son état git n'est pas vérifiable — reprends-la (set_suspended à false) puis réessaie ; rien n'est supprimé",
        )
    } else {
        refus(&format!(
            "suppression refusée : la sandbox n'est pas prête (phase {phase}), son état git n'est pas vérifiable ; rien n'est supprimé"
        ))
    }
}

/// Premiers chemins de fichiers d'un refus, avec le compte total quand la
/// liste dépasse [`PLAFOND_CHEMINS`].
fn premiers_chemins(chemins: &[String]) -> String {
    let mut details: Vec<String> = chemins.iter().take(PLAFOND_CHEMINS).cloned().collect();
    if chemins.len() > PLAFOND_CHEMINS {
        details.push(format!("… ({} au total)", chemins.len()));
    }
    details.join(", ")
}

/// Décision PURE avant suppression (Scenarios « travail qui serait perdu »,
/// « état invérifiable », « fusion en cours » et « fichiers non suivis masqués »,
/// testée sans cluster) : `Ok(())` seulement si la sandbox est en marche, le
/// worktree ne porte AUCUNE entrée, le statut garantit que TOUS les non suivis
/// sont listés (`untracked_all`), aucune fusion n'est en cours (`merging`) et
/// aucun commit n'est non poussé. Sinon `VNL-APP-DOM-005` — rien n'est supprimé,
/// jamais par défaut. `statut`/`merging`/`non_pousses` sont `Err(cause)` quand la
/// lecture ou le parse a échoué.
fn decision_suppression(
    phase: &str,
    statut: Result<EtatGitLu, &'static str>,
    merging: Result<bool, &'static str>,
    non_pousses: Result<NonPoussesLu, &'static str>,
) -> Result<(), HostCallError> {
    if phase != PHASE_RUNNING {
        return Err(refus_phase(phase));
    }
    let statut = statut.map_err(|cause| {
        refus(&format!(
            "suppression refusée : état invérifiable ({cause}) ; rien n'est supprimé"
        ))
    })?;
    if statut.branch == BRANCH_DETACHEE {
        return Err(refus(
            "suppression refusée : état invérifiable (HEAD détaché) ; rien n'est supprimé",
        ));
    }
    // `untracked_all` absent ou faux : image sandbox antérieure à 0.1.1 — le
    // statut peut masquer des fichiers non suivis (`status.showUntrackedFiles`).
    // État invérifiable : on refuse et on renvoie vers un redémarrage (Scenario
    // « fichiers non suivis masqués par la configuration git »).
    if !statut.untracked_all {
        return Err(refus(
            "suppression refusée : état invérifiable (le statut ne porte pas untracked_all: true — l'image sandbox est antérieure à 0.1.1 et peut masquer des fichiers non suivis) ; redémarre la sandbox puis réessaie ; rien n'est supprimé",
        ));
    }
    // Fusion en cours (`GET /git/branches`, champ `merging`) : MERGE_HEAD présent,
    // la fusion est un état à préserver — refus (Scenario « fusion en cours »).
    let merging = merging.map_err(|cause| {
        refus(&format!(
            "suppression refusée : état invérifiable ({cause}) ; rien n'est supprimé"
        ))
    })?;
    if merging {
        return Err(refus(
            "suppression refusée : une fusion est en cours dans la sandbox ; termine ou annule cette fusion puis réessaie ; rien n'est supprimé",
        ));
    }
    let non_pousses = non_pousses.map_err(|cause| {
        refus(&format!(
            "suppression refusée : état invérifiable ({cause}) ; rien n'est supprimé"
        ))
    })?;
    let mut pertes = Vec::new();
    if !statut.chemins.is_empty() {
        pertes.push(format!(
            "{} fichier(s) avec du travail à perdre : {}",
            statut.chemins.len(),
            premiers_chemins(&statut.chemins)
        ));
    }
    if non_pousses.commits > 0 {
        pertes.push(format!("{} commit(s) non poussé(s)", non_pousses.commits));
    }
    if !pertes.is_empty() {
        return Err(refus(&format!(
            "suppression refusée : {} ; rien n'est supprimé",
            pertes.join(" ; ")
        )));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Tests — Scenarios testables hors cluster (`./domain_module.sdd` Tasks)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::real_db;
    use vanyline_crds::{ProjectSpec, ProjectStatus, SandboxStatus};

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

    /// Scenario « aucune suppression de projet » — la seule fonction de
    /// suppression du module est `delete_sandbox` (huit fonctions du contrat,
    /// `update_project` ajoutée en 0.2.0) ; aucune fonction ne supprime un
    /// projet (geste de l'utilisateur, `Must not`). Les noms sont dédupliqués :
    /// `list_projects` et `list_sandboxes` (seules fonctions sans clé
    /// obligatoire, 0.2.0 `Must` « Sans argument ») sont publiées en DEUX
    /// arités (0 et 1), d'où un nom en double dans la liste brute.
    #[test]
    fn aucune_suppression_de_projet() {
        let module = DomainModule::new(etat_test());
        let noms: Vec<&str> = module
            .functions(&HostCall::new("sub-ana"))
            .iter()
            .map(|fonction| fonction.name)
            .collect();
        let mut tries = noms.clone();
        tries.sort_unstable();
        tries.dedup();
        assert_eq!(
            tries,
            [
                "create_project",
                "create_sandbox",
                "delete_sandbox",
                "list_projects",
                "list_sandboxes",
                "set_suspended",
                "set_vscode",
                "update_project",
            ],
            "exactement les huit fonctions du contrat, obtenus : {noms:?}"
        );
        for nom in &noms {
            let basse = nom.to_lowercase();
            let suppression = basse.contains("delete")
                || basse.contains("remove")
                || basse.contains("destroy")
                || basse.contains("suppress")
                || basse.contains("purge");
            if suppression {
                assert_eq!(
                    *nom, "delete_sandbox",
                    "la seule fonction de suppression est delete_sandbox (aucune suppression de projet) : {nom}"
                );
            }
        }
    }

    /// Scenario « travail qui serait perdu » — la décision est une fonction
    /// PURE, testée sans cluster : fichier non suivi, modification indexée,
    /// commit non poussé → `VNL-APP-DOM-005` dit ce qui serait perdu (compte
    /// et premiers chemins) et rien n'est supprimé.
    #[test]
    fn travail_qui_serait_perdu_est_refuse() {
        // Fichier non suivi.
        let message = decision_suppression(
            PHASE_RUNNING,
            Ok(statut_avec(&["notes.txt"])),
            Ok(false),
            Ok(non_pousses(0)),
        )
        .expect_err("un fichier non suivi est du travail à perdre")
        .message()
        .to_string();
        assert!(
            message.contains("VNL-APP-DOM-005"),
            "code DOM-005 : {message}"
        );
        assert!(
            message.contains("notes.txt"),
            "le premier chemin est nommé : {message}"
        );
        assert!(
            message.contains("rien n'est supprimé"),
            "rien n'est supprimé : {message}"
        );

        // Modification indexée (toute entrée du statut est à perdre).
        let indexee = EtatGitLu {
            branch: "main".to_string(),
            chemins: vec!["src/lib.rs".to_string()],
            untracked_all: true,
        };
        let message =
            decision_suppression(PHASE_RUNNING, Ok(indexee), Ok(false), Ok(non_pousses(0)))
                .expect_err("une modification indexée est du travail à perdre")
                .message()
                .to_string();
        assert!(
            message.contains("VNL-APP-DOM-005"),
            "code DOM-005 : {message}"
        );
        assert!(
            message.contains("src/lib.rs"),
            "le chemin est nommé : {message}"
        );

        // Commit non poussé.
        let message = decision_suppression(
            PHASE_RUNNING,
            Ok(statut_propre()),
            Ok(false),
            Ok(non_pousses(2)),
        )
        .expect_err("un commit non poussé est du travail à perdre")
        .message()
        .to_string();
        assert!(
            message.contains("VNL-APP-DOM-005"),
            "code DOM-005 : {message}"
        );
        assert!(
            message.contains('2'),
            "le compte de commits est dit : {message}"
        );
    }

    /// Scenario « état invérifiable » — suspendue, pas prête, HEAD détaché,
    /// relais en erreur, réponse illisible : `VNL-APP-DOM-005` avec la cause
    /// (« reprendre la sandbox » quand elle est suspendue), rien n'est
    /// supprimé — jamais de suppression par défaut.
    #[test]
    fn etat_inverifiable_est_refuse() {
        // Sandbox suspendue → reprendre la sandbox.
        let message = decision_suppression(
            PHASE_SUSPENDUE,
            Ok(statut_propre()),
            Ok(false),
            Ok(non_pousses(0)),
        )
        .expect_err("suspendue : état invérifiable")
        .message()
        .to_string();
        assert!(
            message.contains("VNL-APP-DOM-005"),
            "code DOM-005 : {message}"
        );
        assert!(
            message.contains("reprend"),
            "« reprendre la sandbox » : {message}"
        );

        // Pas prête (Provisioning).
        let message = decision_suppression(
            "Provisioning",
            Ok(statut_propre()),
            Ok(false),
            Ok(non_pousses(0)),
        )
        .expect_err("pas prête : état invérifiable")
        .message()
        .to_string();
        assert!(
            message.contains("VNL-APP-DOM-005"),
            "code DOM-005 : {message}"
        );

        // HEAD détaché.
        let detache = EtatGitLu {
            branch: BRANCH_DETACHEE.to_string(),
            chemins: Vec::new(),
            untracked_all: true,
        };
        let message =
            decision_suppression(PHASE_RUNNING, Ok(detache), Ok(false), Ok(non_pousses(0)))
                .expect_err("HEAD détaché : état invérifiable")
                .message()
                .to_string();
        assert!(
            message.contains("VNL-APP-DOM-005"),
            "code DOM-005 : {message}"
        );
        assert!(message.contains("détaché"), "la cause est dite : {message}");

        // Relais en erreur.
        let message = decision_suppression(
            PHASE_RUNNING,
            Err("relais git en erreur"),
            Ok(false),
            Ok(non_pousses(0)),
        )
        .expect_err("relais en erreur : état invérifiable")
        .message()
        .to_string();
        assert!(
            message.contains("VNL-APP-DOM-005"),
            "code DOM-005 : {message}"
        );
        assert!(message.contains("relais"), "la cause est dite : {message}");

        // Réponse illisible.
        let message = decision_suppression(
            PHASE_RUNNING,
            Ok(statut_propre()),
            Ok(false),
            Err("réponse illisible"),
        )
        .expect_err("réponse illisible : état invérifiable")
        .message()
        .to_string();
        assert!(
            message.contains("VNL-APP-DOM-005"),
            "code DOM-005 : {message}"
        );
        assert!(
            message.contains("illisible"),
            "la cause est dite : {message}"
        );
    }

    /// Scenario « supprimer une sandbox sans rien à perdre » — le volet pur de
    /// la décision : en marche, worktree propre, rien à pousser → `Ok`. (La
    /// suppression elle-même est un Scenario d'intégration cluster.)
    #[test]
    fn rien_a_perdre_autorise_la_suppression() {
        assert!(
            decision_suppression(
                PHASE_RUNNING,
                Ok(statut_propre()),
                Ok(false),
                Ok(non_pousses(0))
            )
            .is_ok(),
            "clean et rien à pousser : la décision autorise"
        );
    }

    /// Scenario « fusion en cours » (0.1.1) : un statut sans aucune entrée mais
    /// `merging` vrai (`GET /git/branches`) → `VNL-APP-DOM-005`, rien n'est
    /// supprimé. Une fusion en cours (`MERGE_HEAD`) est un état à préserver.
    #[test]
    fn fusion_en_cours_est_refuse() {
        let message = decision_suppression(
            PHASE_RUNNING,
            Ok(statut_propre()),
            Ok(true),
            Ok(non_pousses(0)),
        )
        .expect_err("une fusion en cours est un état à préserver")
        .message()
        .to_string();
        assert!(
            message.contains("VNL-APP-DOM-005"),
            "code DOM-005 : {message}"
        );
        assert!(
            message.contains("fusion"),
            "la cause (fusion en cours) est dite : {message}"
        );
        assert!(
            message.contains("rien n'est supprimé"),
            "rien n'est supprimé : {message}"
        );
    }

    /// Scenario « fichiers non suivis masqués par la configuration git » (0.1.1) :
    /// une sandbox dont le statut ne porte PAS `untracked_all: true` (image
    /// d'avant 0.1.1 — `status.showUntrackedFiles=no` peut masquer des non suivis)
    /// est refusée : état invérifiable, « redémarrer la sandbox », rien n'est
    /// supprimé.
    #[test]
    fn untracked_all_absent_est_refuse() {
        let masque = EtatGitLu {
            branch: "main".to_string(),
            chemins: Vec::new(),
            untracked_all: false,
        };
        let message =
            decision_suppression(PHASE_RUNNING, Ok(masque), Ok(false), Ok(non_pousses(0)))
                .expect_err("statut sans untracked_all: true : état invérifiable")
                .message()
                .to_string();
        assert!(
            message.contains("VNL-APP-DOM-005"),
            "code DOM-005 : {message}"
        );
        assert!(
            message.contains("redémarre"),
            "« redémarrer la sandbox » est dit : {message}"
        );
        assert!(
            message.contains("rien n'est supprimé"),
            "rien n'est supprimé : {message}"
        );
    }

    /// Parse des réponses git de la sandbox pour la décision : corps conformes
    /// → état lu ; toute autre forme → « réponse illisible » (jamais de
    /// suppression par défaut).
    #[test]
    fn lecture_des_reponses_git() {
        // `GET /git/status` conforme.
        let brut = serde_json::json!({
            "branch": "main",
            "files": [
                { "path": "src/lib.rs", "state": "modified", "staged": true },
                { "path": "notes.txt", "state": "untracked", "staged": false },
            ],
            "clean": false,
            "untracked_all": true,
        });
        let lu = lire_statut(&brut).expect("corps conforme");
        assert_eq!(lu.branch, "main");
        assert_eq!(
            lu.chemins,
            vec!["src/lib.rs".to_string(), "notes.txt".to_string()]
        );
        assert!(lu.untracked_all, "untracked_all porté par le statut");

        // `GET /git/status` sans `untracked_all` (image < 0.1.1) → `false`, PAS
        // « illisible » : c'est la décision qui refusera (« redémarrer la
        // sandbox », Scenario « fichiers non suivis masqués »).
        let lu = lire_statut(&serde_json::json!({
            "branch": "main",
            "files": [],
            "clean": true,
        }))
        .expect("corps lisible");
        assert!(
            !lu.untracked_all,
            "untracked_all absent → false (image antérieure à 0.1.1)"
        );

        // `GET /git/status` sans `branch` → illisible.
        assert!(
            lire_statut(&serde_json::json!({ "files": [] })).is_err(),
            "sans branch, réponse illisible"
        );

        // Entrée sans `path` → illisible.
        assert!(
            lire_statut(&serde_json::json!({
                "branch": "main",
                "files": [{ "state": "modified" }],
            }))
            .is_err(),
            "entrée sans path, réponse illisible"
        );

        // `GET /git/unpushed` conforme.
        let brut = serde_json::json!({
            "branch": "main",
            "upstream": "origin/main",
            "commits": [
                { "sha": "abc1234", "title": "wip", "author": "ana", "date": "2026-12-25T00:00:00Z" },
                { "sha": "def5678", "title": "fix", "author": "ana", "date": "2026-12-25T00:01:00Z" },
            ],
            "truncated": false,
        });
        assert_eq!(lire_non_pousses(&brut).expect("corps conforme").commits, 2);

        // `GET /git/unpushed` sans `commits` → illisible.
        assert!(
            lire_non_pousses(&serde_json::json!({ "branch": "main" })).is_err(),
            "sans commits, réponse illisible"
        );

        // `GET /git/branches` conforme avec `merging: true` → fusion en cours.
        assert!(
            lire_merging(&serde_json::json!({ "merging": true })).expect("corps conforme"),
            "merging: true porté par la réponse"
        );

        // `GET /git/branches` conforme avec `merging: false` → pas de fusion.
        assert!(
            !lire_merging(&serde_json::json!({ "merging": false })).expect("corps conforme"),
            "merging: false porté par la réponse"
        );

        // `GET /git/branches` sans `merging` → illisible.
        assert!(
            lire_merging(&serde_json::json!({ "current": "main" })).is_err(),
            "sans merging, réponse illisible"
        );

        // `GET /git/branches` avec `merging` mal typé → illisible.
        assert!(
            lire_merging(&serde_json::json!({ "merging": "oui" })).is_err(),
            "merging mal typé, réponse illisible"
        );
    }

    /// `Raises` — `delete_sandbox(#{ name })` : `name` manquant ou mal typé,
    /// champ inconnu → `VNL-APP-DOM-001` nommant le champ fautif ; arguments
    /// valides → le nom.
    #[test]
    fn arguments_delete_sandbox() {
        // `name` manquant.
        let map = Map::new();
        let message = arguments_supprimer_sandbox(&map)
            .expect_err("name manquant")
            .message()
            .to_string();
        assert!(
            message.contains("VNL-APP-DOM-001"),
            "code DOM-001 : {message}"
        );
        assert!(message.contains("name"), "champ nommé : {message}");

        // `name` mal typé (entier).
        let mut map = Map::new();
        map.insert("name".into(), Dynamic::from(1));
        let message = arguments_supprimer_sandbox(&map)
            .expect_err("name non texte")
            .message()
            .to_string();
        assert!(
            message.contains("VNL-APP-DOM-001"),
            "code DOM-001 : {message}"
        );
        assert!(message.contains("name"), "champ nommé : {message}");

        // Champ inconnu.
        let mut map = Map::new();
        map.insert("name".into(), Dynamic::from("dev"));
        map.insert("couleur".into(), Dynamic::from("rouge"));
        let message = arguments_supprimer_sandbox(&map)
            .expect_err("champ inconnu")
            .message()
            .to_string();
        assert!(
            message.contains("VNL-APP-DOM-001"),
            "code DOM-001 : {message}"
        );
        assert!(message.contains("couleur"), "champ nommé : {message}");

        // Arguments valides : le nom ressort.
        let mut map = Map::new();
        map.insert("name".into(), Dynamic::from("dev"));
        assert_eq!(
            arguments_supprimer_sandbox(&map).expect("arguments valides"),
            "dev"
        );
    }

    /// `EtatGitLu` pour la décision : branche `main`, chemins d'entrées donnés,
    /// `untracked_all: true` (les non suivis sont exhaustivement listés).
    fn statut_avec(chemins: &[&str]) -> EtatGitLu {
        EtatGitLu {
            branch: "main".to_string(),
            chemins: chemins.iter().map(|chemin| (*chemin).to_string()).collect(),
            untracked_all: true,
        }
    }

    /// Statut propre (aucune entrée) sur la branche `main`, `untracked_all: true`.
    fn statut_propre() -> EtatGitLu {
        EtatGitLu {
            branch: "main".to_string(),
            chemins: Vec::new(),
            untracked_all: true,
        }
    }

    /// Nombre de commits non poussés pour la décision.
    fn non_pousses(commits: usize) -> NonPoussesLu {
        NonPoussesLu { commits }
    }

    /// `Raises` — `update_project(#{ name, repo_url })` (0.2.0) : `repo_url`
    /// manquant ou mal typé, champ inconnu → `VNL-APP-DOM-001` nommant le
    /// champ fautif ; arguments valides → `(name, repo_url)`.
    #[test]
    fn argument_de_update_projet() {
        // `repo_url` manquant.
        let mut map = Map::new();
        map.insert("name".into(), Dynamic::from("vynil"));
        let message = arguments_update_projet(&map)
            .expect_err("repo_url manquant")
            .message()
            .to_string();
        assert!(
            message.contains("VNL-APP-DOM-001"),
            "code DOM-001 : {message}"
        );
        assert!(message.contains("repo_url"), "champ nommé : {message}");

        // `name` manquant.
        let mut map = Map::new();
        map.insert("repo_url".into(), Dynamic::from("u"));
        let message = arguments_update_projet(&map)
            .expect_err("name manquant")
            .message()
            .to_string();
        assert!(
            message.contains("VNL-APP-DOM-001"),
            "code DOM-001 : {message}"
        );
        assert!(message.contains("name"), "champ nommé : {message}");

        // `repo_url` mal typé (entier).
        let mut map = Map::new();
        map.insert("name".into(), Dynamic::from("vynil"));
        map.insert("repo_url".into(), Dynamic::from(1));
        let message = arguments_update_projet(&map)
            .expect_err("repo_url non texte")
            .message()
            .to_string();
        assert!(
            message.contains("VNL-APP-DOM-001"),
            "code DOM-001 : {message}"
        );
        assert!(message.contains("repo_url"), "champ nommé : {message}");

        // Champ inconnu.
        let mut map = Map::new();
        map.insert("name".into(), Dynamic::from("vynil"));
        map.insert("repo_url".into(), Dynamic::from("u"));
        map.insert("couleur".into(), Dynamic::from("rouge"));
        let message = arguments_update_projet(&map)
            .expect_err("champ inconnu")
            .message()
            .to_string();
        assert!(
            message.contains("VNL-APP-DOM-001"),
            "code DOM-001 : {message}"
        );
        assert!(message.contains("couleur"), "champ nommé : {message}");

        // Arguments valides : le nom et l'URL ressortent.
        let mut map = Map::new();
        map.insert("name".into(), Dynamic::from("vynil"));
        map.insert(
            "repo_url".into(),
            Dynamic::from("git@example.invalid:b.git"),
        );
        let (nom, depot) = arguments_update_projet(&map).expect("arguments valides");
        assert_eq!(nom, "vynil");
        assert_eq!(depot, "git@example.invalid:b.git");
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
    /// lisible (conflit 409, branche vide `SandboxBranchEmpty`, URL de dépôt vide/
    /// blanche/`-` `ProjectRepoUrlInvalid`).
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

        // URL du dépôt refusée (0.2.0) : même traduction, cause lisible.
        let message = traduire(&AppError::ProjectRepoUrlInvalid)
            .message()
            .to_string();
        assert!(
            message.contains("VNL-APP-DOM-003"),
            "code DOM-003 : {message}"
        );
        assert!(
            message.contains("repo URL"),
            "cause lisible (URL du dépôt) : {message}"
        );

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

    /// Projections — un Project se projette en `#{ name, repo_url, phase, last_fetch }` et RIEN
    /// d'autre ; sans status, `phase` vaut `Unknown` et `last_fetch` vaut `()` (0.2.0).
    #[test]
    fn projection_projet_seule_les_champs_listes() {
        let projet = projet_sans_status("vynil");
        let map = projet_vers_map(&projet);
        assert_eq!(map.len(), 4, "exactement quatre champs : {map:?}");
        assert_eq!(champ(&map, "name"), Some("vynil".to_string()));
        assert_eq!(
            champ(&map, "repo_url"),
            Some("git@github.com:vynil-org/vynil.git".to_string())
        );
        assert_eq!(
            champ(&map, "phase"),
            Some("Unknown".to_string()),
            "sans status, la phase est Unknown"
        );
        assert!(unite(&map, "last_fetch"), "sans status : `()`");
    }

    /// Scenario « l'état d'un projet est celui que montre l'interface » (0.2.0) — la
    /// projection d'un Project rend `phase` et `last_fetch` comme l'interface :
    /// `Cloned` avec la date RFC 3339 du dernier fetch, `Cloning` (status présent,
    /// pas cloné) avec `()`, `Unknown` (sans status) avec `()`.
    #[test]
    fn etat_d_un_projet_est_celui_que_montre_interface() {
        // Projet cloné avec une date de fetch → `Cloned` + la date RFC 3339.
        let clone = serde_json::from_str::<ProjectStatus>(
            r#"{"cloned":true,"lastFetch":"2026-12-25T10:00:00Z"}"#,
        )
        .expect("status conforme");
        let mut projet = projet_sans_status("vynil");
        projet.status = Some(clone);
        let map = projet_vers_map(&projet);
        assert_eq!(map.len(), 4, "quatre champs : {map:?}");
        assert_eq!(champ(&map, "phase"), Some("Cloned".to_string()));
        assert_eq!(
            champ(&map, "last_fetch"),
            Some("2026-12-25T10:00:00Z".to_string()),
            "la date RFC 3339 du dernier fetch"
        );

        // Projet en cours de clonage (status présent, pas cloné) → `Cloning` + `()`.
        let mut projet = projet_sans_status("vynil");
        projet.status = Some(ProjectStatus::default());
        let map = projet_vers_map(&projet);
        assert_eq!(
            champ(&map, "phase"),
            Some("Cloning".to_string()),
            "status présent, pas cloné"
        );
        assert!(unite(&map, "last_fetch"), "pas de fetch : `()`");

        // Projet sans status → `Unknown` + `()`.
        let projet = projet_sans_status("vynil");
        let map = projet_vers_map(&projet);
        assert_eq!(
            champ(&map, "phase"),
            Some("Unknown".to_string()),
            "sans status"
        );
        assert!(unite(&map, "last_fetch"), "sans status : `()`");
    }

    /// Must 0.2.0 (`./domain_module.sdd`) : `list_projects` rend en plus, pour
    /// un projet dont la condition `RepoUrlApplied` est `False`, la clé
    /// `repo_url_error` (« la nouvelle adresse n'a pas pu être appliquée ») ;
    /// condition `True`, condition absente ou status absent : la clé ne
    /// paraît pas (la projection reste `#{ name, repo_url, phase, last_fetch }`).
    #[test]
    fn repo_url_error_rendu_quand_condition_fausse() {
        // Condition `RepoUrlApplied` `False` (changement d'URL échoué —
        // controller, raison `SetUrlFailed`).
        let statut: ProjectStatus = serde_json::from_str(
            r#"{"cloned":true,"conditions":[{"type":"RepoUrlApplied","status":"False","reason":"SetUrlFailed","message":"le changement d'URL du dépôt a échoué","lastTransitionTime":"2026-12-31T00:00:00Z"}]}"#,
        )
        .expect("status conforme");
        let mut projet = projet_sans_status("vynil");
        projet.status = Some(statut);
        let map = projet_vers_map(&projet);
        assert_eq!(
            map.len(),
            5,
            "quatre champs plus `repo_url_error` : {map:?}"
        );
        assert_eq!(
            champ(&map, "repo_url_error"),
            Some("la nouvelle adresse n'a pas pu être appliquée".to_string()),
            "le message est rendu : {map:?}"
        );

        // Condition `True` (changement appliqué) : pas de clé.
        let statut: ProjectStatus = serde_json::from_str(
            r#"{"cloned":true,"conditions":[{"type":"RepoUrlApplied","status":"True","reason":"SetUrlSucceeded","message":"","lastTransitionTime":"2026-12-31T00:00:00Z"}]}"#,
        )
        .expect("status conforme");
        let mut projet = projet_sans_status("vynil");
        projet.status = Some(statut);
        let map = projet_vers_map(&projet);
        assert_eq!(map.len(), 4, "condition `True` : {map:?}");
        assert_eq!(champ(&map, "repo_url_error"), None, "pas de clé");

        // Status sans la condition (pas de Job seturl) : pas de clé.
        let mut projet = projet_sans_status("vynil");
        projet.status = Some(ProjectStatus::default());
        let map = projet_vers_map(&projet);
        assert_eq!(map.len(), 4, "status sans condition : {map:?}");
        assert_eq!(champ(&map, "repo_url_error"), None, "pas de clé");

        // Sans status : pas de clé (la projection existante reste vraie).
        let projet = projet_sans_status("vynil");
        let map = projet_vers_map(&projet);
        assert_eq!(map.len(), 4, "sans status : {map:?}");
        assert_eq!(champ(&map, "repo_url_error"), None, "pas de clé");
    }

    /// Scenario « lister sans argument » (0.2.0, `Must` « Sans argument ») :
    /// `list_projects()` vaut `list_projects(#{})` — le module enregistre la
    /// fonction aux DEUX arités (0 et 1) et les deux appels rendent le MÊME
    /// résultat : ici la liste vide, l'appelant n'ayant pas d'Owner (la branche
    /// `None` court-circuite avant tout appel cluster ; aucune écriture).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn lister_sans_argument() {
        let db = real_db().await;
        let module = DomainModule::new(etat_test_avec_db(db));
        let fonctions = module.functions(&HostCall::new("sub-ana"));
        assert_eq!(
            arites_de(&fonctions, "list_projects"),
            vec![0, 1],
            "`list_projects` est publiée aux arités 0 et 1"
        );
        let rendu0 = (corps_de(&fonctions, "list_projects", 0).call)(&mut Vec::new())
            .expect("l'appel sans argument réussit");
        let mut avec_map = vec![Dynamic::from(Map::new())];
        let rendu1 = (corps_de(&fonctions, "list_projects", 1).call)(&mut avec_map)
            .expect("l'appel avec la map vide réussit");
        assert!(
            liste_vide(&rendu0),
            "`list_projects()` rend la liste vide : {rendu0:?}"
        );
        assert!(
            liste_vide(&rendu1),
            "`list_projects(#{{}})` rend la même liste vide : {rendu1:?}"
        );
    }

    /// `Must` 0.2.0 (« toute fonction du module dont aucune clé n'est
    /// obligatoire s'appelle aussi sans map ») — même règle pour
    /// `list_sandboxes` (`project` est optionnelle) : arités 0 et 1, même
    /// résultat (liste vide sans Owner).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn lister_sandboxes_sans_argument() {
        let db = real_db().await;
        let module = DomainModule::new(etat_test_avec_db(db));
        let fonctions = module.functions(&HostCall::new("sub-ana"));
        assert_eq!(
            arites_de(&fonctions, "list_sandboxes"),
            vec![0, 1],
            "`list_sandboxes` est publiée aux arités 0 et 1"
        );
        let rendu0 = (corps_de(&fonctions, "list_sandboxes", 0).call)(&mut Vec::new())
            .expect("l'appel sans argument réussit");
        let mut avec_map = vec![Dynamic::from(Map::new())];
        let rendu1 = (corps_de(&fonctions, "list_sandboxes", 1).call)(&mut avec_map)
            .expect("l'appel avec la map vide réussit");
        assert!(
            liste_vide(&rendu0),
            "`list_sandboxes()` rend la liste vide : {rendu0:?}"
        );
        assert!(
            liste_vide(&rendu1),
            "`list_sandboxes(#{{}})` rend la même liste vide : {rendu1:?}"
        );
    }

    /// Les arités publiées d'une fonction du module, triées.
    fn arites_de(fonctions: &[HostFunction], nom: &str) -> Vec<usize> {
        let mut arites: Vec<usize> = fonctions
            .iter()
            .filter(|fonction| fonction.name == nom)
            .map(|fonction| fonction.params)
            .collect();
        arites.sort_unstable();
        arites
    }

    /// Le corps de la fonction `nom` publiée à l'arité `params`.
    fn corps_de<'a>(fonctions: &'a [HostFunction], nom: &str, params: usize) -> &'a HostFunction {
        fonctions
            .iter()
            .find(|fonction| fonction.name == nom && fonction.params == params)
            .unwrap_or_else(|| panic!("`{nom}` d'arité {params} est publiée"))
    }

    /// Vrai quand le rendu est une liste (rhai) vide.
    fn liste_vide(valeur: &Dynamic) -> bool {
        valeur
            .clone()
            .try_cast::<rhai::Array>()
            .is_some_and(|liste| liste.is_empty())
    }

    /// `AppState` de test avec une base RÉELLE (sqlite en mémoire migrée,
    /// `db::test_support::real_db`) — pour les appels de service des fonctions
    /// d'hôte (résolution du compte, liste vide sans Owner, aucun appel
    /// cluster).
    fn etat_test_avec_db(db: sea_orm::DatabaseConnection) -> AppState {
        AppState {
            config: config_test(),
            cookie_key: cookie::Key::from(&[0u8; 64]),
            k8s: Arc::new(tokio::sync::Mutex::new(None)),
            auth: crate::auth::test_support::test_auth_state_with_db(db),
            shared_sandbox_state: crate::ws::sandbox_state::SharedState::new(),
            workflow: None,
            feeds: None,
            widgets: crate::widgets::runtime::WidgetRuntime::pour_tests(),
        }
    }

    /// Un Project sans status (le status d'un Project est un `Option`).
    fn projet_sans_status(nom: &str) -> Project {
        Project::new(
            nom,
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
        )
    }

    /// `true` quand le champ porte l'unité rhai (`()`).
    fn unite(map: &Map, cle: &str) -> bool {
        map.get(cle).is_some_and(Dynamic::is::<()>)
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
            metrics_listen: "0.0.0.0:9090".to_string(),
            prometheus_url: None,
            prometheus_tenant: None,
            prometheus_token: None,
            prometheus_username: None,
            prometheus_password: None,
        }
    }
}
