//! Le module d'hôte `workflows` (`./workflows_module.sdd`) : la façon dont un agent lit,
//! écrit, lance et annule les workflows d'un projet de l'utilisateur et lit leurs runs. Il
//! agit par les MÊMES fonctions de service que les routes REST (`../api/workflows.rs`) sous
//! l'identité de l'appelant (`HostCall::subject`, `AuthUser` synthétisé comme le fait
//! `../mcp_domain.rs`) : aucune seconde logique d'autorisation, de validation de portée ou
//! de kinds. Suppression volontairement absente (geste de l'utilisateur, `Must not`) ; la
//! portée d'un workflow existant ne se change pas.
//!
//! Les fonctions sont synchrones (contrat [`HostFunction`]) : les appels de service passent
//! par `vynil_core::rt::block_on`, même pont que l'enrobage d'autorité de miryad-core.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use miryad_core::auth::AuthUser;
use miryad_core::lymaille::host_module::{
    HostAccess, HostCall, HostCallError, HostFunction, HostModule,
};
use miryad_core::workflow::StepDefinition;
use rhai::{Dynamic, Map};
use serde::Serialize;

use crate::AppState;
use crate::api::workflows::{
    self, CreateWorkflowBody, RunDetail, RunListItem, SandboxLookup, UpdateWorkflowBody,
    WorkflowDetail, WorkflowListItem,
};
use crate::error::AppError;

/// Nom du module d'hôte (`./workflows_module.sdd` `Exposes`).
pub(crate) const WORKFLOWS_MODULE: &str = "workflows";

/// Borne du champ `steps` d'un workflow et d'un run (`Must` : « tronqués à 8 KiB avec un
/// marqueur »).
const STEPS_MAX_BYTES: usize = 8 * 1024;

/// Marqueur ajouté quand `steps` est tronqué.
const TRONQUON_MARKER: &str = "… [tronqué à 8 KiB]";

/// Plafond des lignes de `list_runs` — comme la route (`RUNS_MAX_LIMIT` de
/// `../api/workflows.rs`, clampé silencieusement).
const RUNS_PLAFOND: u32 = 50;

/// Fenêtre par défaut des listes de runs — comme la route (`RUNS_MAX_SINCE_DAYS`).
const RUNS_FENETRE_JOURS: i64 = 14;

/// Message fixe d'un échec sans code dédié du contrat (erreur interne ou de base) : la
/// cause est consignée en journal, jamais rendue au script (`Must` : « jamais de trace
/// interne »).
const SERVICE_INDISPONIBLE: &str = "workflows host module: operation failed";

/// Le module d'hôte `workflows` : les huit fonctions du contrat, sous l'identité de
/// l'appelant, construites sur un `AppState` cloné. Aucune fonction de suppression
/// (`Must not`).
pub(crate) struct WorkflowsModule {
    state: AppState,
}

impl WorkflowsModule {
    /// Construit sur l'état de l'app — cloné dans chaque fonction au montage.
    #[must_use]
    pub(crate) fn new(state: AppState) -> Self {
        Self { state }
    }
}

impl HostModule for WorkflowsModule {
    fn name(&self) -> &'static str {
        WORKFLOWS_MODULE
    }

    fn access(&self) -> HostAccess {
        HostAccess::Authenticated
    }

    fn functions(&self, call: &HostCall) -> Vec<HostFunction> {
        let state = self.state.clone();
        let sujet = call.subject().to_string();
        vec![
            fonction("list_workflows", {
                let (state, sujet) = (state.clone(), sujet.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0])?;
                    let projet = arguments_list_workflows(&map)?;
                    let (state, sujet) = (state.clone(), sujet.clone());
                    pont(async move { lister(state, sujet, projet).await })
                }
            }),
            fonction("get_workflow", {
                let (state, sujet) = (state.clone(), sujet.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0])?;
                    let (projet, id) = arguments_cible_workflow(&map)?;
                    let (state, sujet) = (state.clone(), sujet.clone());
                    pont(async move { lire(state, sujet, projet, id).await })
                }
            }),
            fonction("create_workflow", {
                let (state, sujet) = (state.clone(), sujet.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0])?;
                    let (projet, corps) = arguments_creer_workflow(&map)?;
                    let (state, sujet) = (state.clone(), sujet.clone());
                    pont(async move { creer(state, sujet, projet, corps).await })
                }
            }),
            fonction("update_workflow", {
                let (state, sujet) = (state.clone(), sujet.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0])?;
                    let (projet, id, corps) = arguments_modifier_workflow(&map)?;
                    let (state, sujet) = (state.clone(), sujet.clone());
                    pont(async move { modifier(state, sujet, projet, id, corps).await })
                }
            }),
            fonction("launch_workflow", {
                let (state, sujet) = (state.clone(), sujet.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0])?;
                    let (projet, id, sandbox) = arguments_lancer(&map)?;
                    let (state, sujet) = (state.clone(), sujet.clone());
                    // Production : séam cluster résolu par `launch_inner` ; les tests
                    // branchent un séam injecté via le worker directement.
                    pont(async move { lancer(state, sujet, projet, id, sandbox, None).await })
                }
            }),
            fonction("list_runs", {
                let (state, sujet) = (state.clone(), sujet.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0])?;
                    let filtres = arguments_list_runs(&map)?;
                    let (state, sujet) = (state.clone(), sujet.clone());
                    pont(async move {
                        lister_runs(
                            state,
                            sujet,
                            filtres.project,
                            filtres.sandbox,
                            filtres.limite,
                        )
                        .await
                    })
                }
            }),
            fonction("get_run", {
                let (state, sujet) = (state.clone(), sujet.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0])?;
                    let run = arguments_run(&map)?;
                    let (state, sujet) = (state.clone(), sujet.clone());
                    pont(async move { lire_run(state, sujet, run).await })
                }
            }),
            fonction("cancel_run", {
                let (state, sujet) = (state.clone(), sujet.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0])?;
                    let run = arguments_run(&map)?;
                    let (state, sujet) = (state.clone(), sujet.clone());
                    pont(async move { annuler(state, sujet, run).await })
                }
            }),
        ]
    }
}

/// Enregistre le corps d'une fonction d'hôte sous son nom et son arité contractuelle (un
/// argument map — `./workflows_module.sdd` `Exposes`).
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

/// `VNL-APP-WFM-001` : argument manquant, inconnu ou mal typé — le message NOMME le champ
/// fautif, JAMAIS sa valeur (`Raises`).
fn argument_inconnu(detail: &str) -> HostCallError {
    HostCallError::new(format!("VNL-APP-WFM-001: {detail}"))
}

/// `VNL-APP-WFM-002` : projet, workflow, sandbox ou run introuvable OU d'un autre
/// utilisateur, sans distinction (`Raises`, `Must`).
fn introuvable() -> HostCallError {
    HostCallError::new("VNL-APP-WFM-002: not found")
}

/// `VNL-APP-WFM-003` : définition refusée — la cause de l'erreur d'origine suit, lisible
/// (`Raises`).
fn refuse_definition(cause: &str) -> HostCallError {
    HostCallError::new(format!("VNL-APP-WFM-003: {cause}"))
}

/// `VNL-APP-WFM-004` : lancement refusé — la cause suit, lisible (`Raises`).
fn refuse_lancement(cause: &str) -> HostCallError {
    HostCallError::new(format!("VNL-APP-WFM-004: {cause}"))
}

/// `VNL-APP-WFM-005` : moteur de workflows non configuré ou indisponible — message fixe,
/// la cause est consignée en journal (`Raises`, `Must` : « jamais de trace interne »).
fn moteur_indisponible() -> HostCallError {
    HostCallError::new("VNL-APP-WFM-005: workflow engine not configured or unavailable")
}

/// L'argument unique d'un appel : une map.
fn argument(valeur: &Dynamic) -> Result<Map, HostCallError> {
    valeur
        .clone()
        .try_cast::<Map>()
        .ok_or_else(|| argument_inconnu("expected a map argument"))
}

/// Verrou de clés : toute clé hors de `attendues` est un champ inconnu — le message nomme
/// le champ fautif ; les clés obligatoires sont vérifiées par les extracteurs appelés
/// ensuite.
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

/// Clé texte optionnelle (`description`, `sandbox`, `project`).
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

/// Clé entière obligatoire (`id`), dans la plage de `i32` (clé primaire de la
/// définition).
fn entier(map: &Map, cle: &str) -> Result<i32, HostCallError> {
    let brut = map
        .get(cle)
        .cloned()
        .and_then(Dynamic::try_cast::<i64>)
        .ok_or_else(|| argument_inconnu(&format!("missing or non-integer field: {cle}")))?;
    i32::try_from(brut).map_err(|_| argument_inconnu(&format!("field {cle} is out of range")))
}

/// Clé entière optionnelle (`limit`), dans la plage de `u32`.
fn option_entier(map: &Map, cle: &str) -> Result<Option<u32>, HostCallError> {
    let Some(valeur) = map.get(cle) else {
        return Ok(None);
    };
    let brut = valeur
        .clone()
        .try_cast::<i64>()
        .ok_or_else(|| argument_inconnu(&format!("field {cle} must be an integer")))?;
    u32::try_from(brut)
        .map(Some)
        .map_err(|_| argument_inconnu(&format!("field {cle} is out of range")))
}

/// Clé « steps » obligatoire : tableau d'étapes du DAG (`StepDefinition` de miryad-core),
/// converti par aller-retour JSON. Un échec de format est un `VNL-APP-WFM-001` qui nomme
/// le champ, SANS le texte serde brut (`Raises`, `Must`).
fn etapes(map: &Map, cle: &str) -> Result<Vec<StepDefinition>, HostCallError> {
    let valeur = map
        .get(cle)
        .cloned()
        .ok_or_else(|| argument_inconnu(&format!("missing field: {cle}")))?;
    let json = crate::workflow::steps::rhai::dynamic_to_json(&valeur);
    serde_json::from_value(json)
        .map_err(|_| argument_inconnu(&format!("field {cle} must be an array of step definitions")))
}

/// Clé « steps » optionnelle (`update_workflow`).
fn option_etapes(map: &Map, cle: &str) -> Result<Option<Vec<StepDefinition>>, HostCallError> {
    let Some(valeur) = map.get(cle) else {
        return Ok(None);
    };
    let json = crate::workflow::steps::rhai::dynamic_to_json(valeur);
    serde_json::from_value(json)
        .map(Some)
        .map_err(|_| argument_inconnu(&format!("field {cle} must be an array of step definitions")))
}

/// Arguments de `list_workflows(#{ project })`.
fn arguments_list_workflows(map: &Map) -> Result<String, HostCallError> {
    verrouiller_cles(map, &["project"])?;
    texte(map, "project")
}

/// Arguments de `get_workflow(#{ project, id })`.
fn arguments_cible_workflow(map: &Map) -> Result<(String, i32), HostCallError> {
    verrouiller_cles(map, &["project", "id"])?;
    Ok((texte(map, "project")?, entier(map, "id")?))
}

/// Arguments de `create_workflow(#{ project, name, scope, steps, description? })` : le
/// corps de la route (`CreateWorkflowBody`). La clé `scope` est UN champ de création — la
/// portée d'un workflow existant ne se change pas (`Must not`), d'où un extracteur dédié
/// à la mise à jour qui ne la accepte pas.
fn arguments_creer_workflow(map: &Map) -> Result<(String, CreateWorkflowBody), HostCallError> {
    verrouiller_cles(map, &["project", "name", "scope", "steps", "description"])?;
    Ok((
        texte(map, "project")?,
        CreateWorkflowBody {
            name: texte(map, "name")?,
            scope: texte(map, "scope")?,
            description: option_texte(map, "description")?,
            steps: etapes(map, "steps")?,
        },
    ))
}

/// Arguments de `update_workflow(#{ project, id, steps?, description? })` : le corps de la
/// route (`UpdateWorkflowBody`), `scope` toujours `None` — la clé `scope` est un champ
/// inconnu ici (`VNL-APP-WFM-001`, `Must not` : changer la portée).
fn arguments_modifier_workflow(
    map: &Map,
) -> Result<(String, i32, UpdateWorkflowBody), HostCallError> {
    verrouiller_cles(map, &["project", "id", "steps", "description"])?;
    Ok((
        texte(map, "project")?,
        entier(map, "id")?,
        UpdateWorkflowBody {
            description: option_texte(map, "description")?,
            steps: option_etapes(map, "steps")?,
            scope: None,
        },
    ))
}

/// Arguments de `launch_workflow(#{ project, id, sandbox? })`.
fn arguments_lancer(map: &Map) -> Result<(String, i32, Option<String>), HostCallError> {
    verrouiller_cles(map, &["project", "id", "sandbox"])?;
    Ok((
        texte(map, "project")?,
        entier(map, "id")?,
        option_texte(map, "sandbox")?,
    ))
}

/// Arguments de `list_runs(#{ project?, sandbox?, limit? })` : les deux portées de liste
/// optionnelles et la limite bornée.
#[derive(Debug)]
struct FiltresRuns {
    project: Option<String>,
    sandbox: Option<String>,
    limite: Option<u32>,
}

/// Arguments de `list_runs(#{ project?, sandbox?, limit? })`.
fn arguments_list_runs(map: &Map) -> Result<FiltresRuns, HostCallError> {
    verrouiller_cles(map, &["project", "sandbox", "limit"])?;
    Ok(FiltresRuns {
        project: option_texte(map, "project")?,
        sandbox: option_texte(map, "sandbox")?,
        limite: option_entier(map, "limit")?,
    })
}

/// Arguments de `get_run(#{ run_id })` et `cancel_run(#{ run_id })`.
fn arguments_run(map: &Map) -> Result<String, HostCallError> {
    verrouiller_cles(map, &["run_id"])?;
    texte(map, "run_id")
}

/// `@AuthUser` de passage pour les fonctions de service et les handlers de
/// `../api/workflows.rs`, synthétisé depuis le sujet de l'appel — même motif que
/// `auth_user` de `../mcp_domain.rs` : les services ne lisent que `subject` (usé par
/// `resolve_user` et `validate_dag`), le champ `id_token` n'est lu par aucun. Limite
/// connue (cf. `./domain_module.sdd`) : `HostCall` ne porte ni email ni
/// `preferred_username`.
fn utilisateur(sujet: &str) -> AuthUser {
    AuthUser {
        subject: sujet.to_string(),
        email: None,
        id_token: String::new(),
    }
}

/// Traduit une erreur de service en erreur rendue au script (`Raises`) : introuvable ou
/// d'un autre utilisateur → `VNL-APP-WFM-002` SANS distinction ; définition refusée →
/// `VNL-APP-WFM-003` avec la cause d'origine lisible ; lancement refusé →
/// `VNL-APP-WFM-004` ; moteur → `VNL-APP-WFM-005` au message fixe ; toute autre erreur
/// (base, interne) → message fixe, la cause étant consignée en journal (JAMAIS une trace
/// interne ni de texte serde brut — `Must`).
fn traduire(erreur: &AppError) -> HostCallError {
    match erreur {
        // Introuvable OU interdit, sans distinction (projet via l'Owner, workflow, run,
        // sandbox référencée).
        AppError::Forbidden
        | AppError::K8sNotFound(_)
        | AppError::WorkflowNotFound
        | AppError::WorkflowRunNotFound
        | AppError::WorkflowSandboxNotFound => introuvable(),
        // Définition refusée : la cause de l'erreur d'origine suit, lisible.
        AppError::WorkflowDagInvalid(cause) | AppError::WorkflowKindForbidden(cause) => {
            refuse_definition(cause)
        }
        AppError::WorkflowUnknownScope(portee) => {
            refuse_definition(&format!("unknown scope: {portee}"))
        }
        AppError::WorkflowNameTaken(nom) => {
            refuse_definition(&format!("workflow name already taken: {nom}"))
        }
        AppError::WorkflowScopeNotEditable => {
            refuse_definition("scope is not editable; create a new workflow instead")
        }
        // Lancement refusé : sandbox absente, hors projet, non démarrée, ou fournie pour
        // une portée projet.
        AppError::WorkflowSandboxRequired => {
            refuse_lancement("a sandbox-scoped workflow requires a sandbox argument")
        }
        AppError::WorkflowSandboxNotAllowed => {
            refuse_lancement("sandbox is not allowed for a project-scoped workflow")
        }
        AppError::WorkflowSandboxForeignProject(nom) => {
            refuse_lancement(&format!("sandbox {nom} does not belong to the project"))
        }
        AppError::WorkflowSandboxNotRunning(detail) => refuse_lancement(&format!(
            "the sandbox must be started (phase Running): {detail}"
        )),
        // Moteur non configuré ou indisponible : message fixe, cause en journal.
        AppError::WorkflowEngineNotConfigured | AppError::WorkflowEngineUnavailable(_) => {
            tracing::warn!(
                error = %erreur,
                "workflows host module: engine failure"
            );
            moteur_indisponible()
        }
        // Toute autre erreur (base, interne, réseau) : message fixe, cause en journal.
        autres => {
            tracing::warn!(
                error = %autres,
                "workflows host module: operation failed"
            );
            HostCallError::new(SERVICE_INDISPONIBLE)
        }
    }
}

/// Fait tourner un appel de service depuis le corps synchrone d'une fonction d'hôte (même
/// pont que l'enrobage de miryad-core). Une panne du pont est un échec fixe consigné en
/// journal ; une erreur de service est traduite par [`traduire`].
fn pont<T>(
    requete: impl std::future::Future<Output = Result<T, AppError>>,
) -> Result<T, HostCallError> {
    vynil_core::rt::block_on(requete)
        .map_err(|panne| {
            tracing::warn!(error = %panne, "workflows host module: bridge failure");
            HostCallError::new(SERVICE_INDISPONIBLE)
        })?
        .map_err(|erreur| traduire(&erreur))
}

/// Option rendue au script : `Some(texte)` en chaîne, `None` en unité Rhai.
fn option_vers_dynamic(valeur: Option<String>) -> Dynamic {
    match valeur {
        Some(texte) => Dynamic::from(texte),
        None => Dynamic::from(()),
    }
}

/// `steps` (d'un workflow comme d'un run) rendu au script : tableau Rhai sous 8 KiB, sinon
/// chaîne tronquée À 8 KiB avec un marqueur (`Must` : « tronqués à 8 KiB avec un marqueur »).
/// Une sortie non sérialisable est un échec fermé (unité, cause en journal).
fn etapes_vers_dynamic<T: Serialize>(etapes: &[T]) -> Dynamic {
    let Ok(valeur) = serde_json::to_value(etapes) else {
        tracing::warn!("workflows host module: steps non sérialisables");
        return Dynamic::from(());
    };
    let Ok(texte) = serde_json::to_string(&valeur) else {
        tracing::warn!("workflows host module: steps non sérialisables");
        return Dynamic::from(());
    };
    if texte.len() <= STEPS_MAX_BYTES {
        return crate::workflow::steps::rhai::json_to_dynamic(&valeur);
    }
    Dynamic::from(tronquer(&texte))
}

/// Tranche un texte à [`STEPS_MAX_BYTES`] octets (limite de caractère UTF-8) suivi du
/// marqueur.
fn tronquer(texte: &str) -> String {
    let mut borne = STEPS_MAX_BYTES.saturating_sub(TRONQUON_MARKER.len());
    while !texte.is_char_boundary(borne) {
        borne = borne.saturating_sub(1);
    }
    format!("{}{TRONQUON_MARKER}", &texte[..borne])
}

/// Élément de liste : `#{ id, name, scope, description, kinds, steps_count }` et RIEN
/// d'autre (`Must` : aucun jeton, aucun secret).
fn item_vers_dynamic(item: &WorkflowListItem) -> Dynamic {
    let kinds: Vec<Dynamic> = item
        .kinds
        .iter()
        .map(|kind| Dynamic::from(kind.clone()))
        .collect();
    let mut map = Map::new();
    map.insert("id".into(), Dynamic::from(i64::from(item.id)));
    map.insert("name".into(), Dynamic::from(item.name.clone()));
    map.insert("scope".into(), Dynamic::from(item.scope.clone()));
    map.insert(
        "description".into(),
        option_vers_dynamic(item.description.clone()),
    );
    map.insert("kinds".into(), Dynamic::from_array(kinds));
    map.insert(
        "steps_count".into(),
        Dynamic::from(i64::try_from(item.steps_count).unwrap_or_default()),
    );
    Dynamic::from(map)
}

/// Détail d'un workflow : `#{ id, name, scope, description, steps }` et RIEN d'autre.
fn detail_vers_dynamic(detail: &WorkflowDetail) -> Dynamic {
    let mut map = Map::new();
    map.insert("id".into(), Dynamic::from(i64::from(detail.id)));
    map.insert("name".into(), Dynamic::from(detail.name.clone()));
    map.insert("scope".into(), Dynamic::from(detail.scope.clone()));
    map.insert(
        "description".into(),
        option_vers_dynamic(detail.description.clone()),
    );
    map.insert("steps".into(), etapes_vers_dynamic(&detail.steps));
    Dynamic::from(map)
}

/// Résumé d'un workflow après création ou modification : `#{ id, name, scope }` et RIEN
/// d'autre (`Exposes`).
fn resume_vers_dynamic(detail: &WorkflowDetail) -> Dynamic {
    let mut map = Map::new();
    map.insert("id".into(), Dynamic::from(i64::from(detail.id)));
    map.insert("name".into(), Dynamic::from(detail.name.clone()));
    map.insert("scope".into(), Dynamic::from(detail.scope.clone()));
    Dynamic::from(map)
}

/// Élément des listes de runs : `#{ run_id, workflow, scope, sandbox, triggered_by,
/// started_at, state }` et RIEN d'autre — l'état est le champ aplati de la vue de statut
/// (`Exposes`).
fn run_vers_dynamic(item: &RunListItem) -> Dynamic {
    let mut map = Map::new();
    map.insert("run_id".into(), Dynamic::from(item.run_id.clone()));
    map.insert("workflow".into(), Dynamic::from(item.workflow.clone()));
    map.insert("scope".into(), Dynamic::from(item.scope.clone()));
    map.insert("sandbox".into(), option_vers_dynamic(item.sandbox.clone()));
    map.insert(
        "triggered_by".into(),
        Dynamic::from(item.triggered_by.clone()),
    );
    map.insert(
        "started_at".into(),
        Dynamic::from(item.started_at.to_rfc3339()),
    );
    map.insert("state".into(), Dynamic::from(item.status.state.clone()));
    Dynamic::from(map)
}

/// Détail d'un run : `#{ run_id, workflow, scope, sandbox, triggered_by, started_at,
/// state, steps }` et RIEN d'autre (`Exposes`).
fn run_detail_vers_dynamic(detail: &RunDetail) -> Dynamic {
    let mut map = Map::new();
    map.insert("run_id".into(), Dynamic::from(detail.run_id.clone()));
    map.insert("workflow".into(), Dynamic::from(detail.workflow.clone()));
    map.insert("scope".into(), Dynamic::from(detail.scope.clone()));
    map.insert(
        "sandbox".into(),
        option_vers_dynamic(detail.sandbox.clone()),
    );
    map.insert(
        "triggered_by".into(),
        Dynamic::from(detail.triggered_by.clone()),
    );
    map.insert(
        "started_at".into(),
        Dynamic::from(detail.started_at.to_rfc3339()),
    );
    map.insert("state".into(), Dynamic::from(detail.status.state.clone()));
    map.insert("steps".into(), etapes_vers_dynamic(&detail.status.steps));
    Dynamic::from(map)
}

// ---------------------------------------------------------------------------
// Workers — les appels de service, sous l'identité de l'appelant
// ---------------------------------------------------------------------------

/// `list_workflows(#{ project })` : mêmes fonctions de service que la route,
/// `#{ id, name, scope, description, kinds, steps_count }` par workflow.
async fn lister(state: AppState, sujet: String, project: String) -> Result<Dynamic, AppError> {
    let Json(items) =
        workflows::list_workflows(State(state), utilisateur(&sujet), Path(project)).await?;
    let lignes: Vec<Dynamic> = items.iter().map(item_vers_dynamic).collect();
    Ok(Dynamic::from_array(lignes))
}

/// `get_workflow(#{ project, id })` : `#{ id, name, scope, description, steps }`.
async fn lire(
    state: AppState,
    sujet: String,
    project: String,
    id: i32,
) -> Result<Dynamic, AppError> {
    let Json(detail) =
        workflows::get_workflow(State(state), utilisateur(&sujet), Path((project, id))).await?;
    Ok(detail_vers_dynamic(&detail))
}

/// `create_workflow(#{ project, name, scope, steps, description? })` :
/// `#{ id, name, scope }`.
async fn creer(
    state: AppState,
    sujet: String,
    project: String,
    corps: CreateWorkflowBody,
) -> Result<Dynamic, AppError> {
    let (_statut, Json(detail)) = workflows::create_workflow(
        State(state),
        utilisateur(&sujet),
        Path(project),
        Json(corps),
    )
    .await?;
    Ok(resume_vers_dynamic(&detail))
}

/// `update_workflow(#{ project, id, steps?, description? })` : `#{ id, name, scope }`.
async fn modifier(
    state: AppState,
    sujet: String,
    project: String,
    id: i32,
    corps: UpdateWorkflowBody,
) -> Result<Dynamic, AppError> {
    let Json(detail) = workflows::update_workflow(
        State(state),
        utilisateur(&sujet),
        Path((project, id)),
        Json(corps),
    )
    .await?;
    Ok(resume_vers_dynamic(&detail))
}

/// `launch_workflow(#{ project, id, sandbox? })` avec `triggered_by = "agent"` (`Must`) :
/// `#{ run_id }` — l'`invocation_id` n'est PAS rendu (`Must` : « Ne rien exposer d'autre
/// que les champs listés »). Séam sandbox en paramètre : la production passe `None`
/// (résolution cluster), les tests branchent un séam injecté.
async fn lancer(
    state: AppState,
    sujet: String,
    project: String,
    id: i32,
    sandbox: Option<String>,
    lookup: Option<Arc<dyn SandboxLookup>>,
) -> Result<Dynamic, AppError> {
    let lancement = workflows::launch_inner(
        &state,
        &utilisateur(&sujet),
        &project,
        id,
        sandbox,
        "agent",
        None,
        lookup,
    )
    .await?;
    let mut map = Map::new();
    map.insert("run_id".into(), Dynamic::from(lancement.run_id));
    Ok(Dynamic::from(map))
}

/// `list_runs(#{ project?, sandbox?, limit? })` : lignes bornées à [`RUNS_PLAFOND`]
/// (clampé comme la route), fenêtre [`RUNS_FENETRE_JOURS`] jours, du plus récent au plus
/// ancien. Aucun Owner lié ⇒ liste vide, comme la route.
async fn lister_runs(
    state: AppState,
    sujet: String,
    project: Option<String>,
    sandbox: Option<String>,
    limite: Option<u32>,
) -> Result<Dynamic, AppError> {
    // Garde moteur en PREMIER (comme la route `list_project_runs`) : une app sans moteur
    // rend `VNL-APP-WFM-005` sans rien lire ni lancer.
    let _runtime = workflows::engine(&state)?;
    let Some((user_id, _owner)) = workflows::owner_context(&state, &utilisateur(&sujet)).await?
    else {
        return Ok(Dynamic::from_array(Vec::new()));
    };
    let limite = limite.unwrap_or(RUNS_PLAFOND).clamp(1, RUNS_PLAFOND);
    let items = workflows::list_runs(
        &state,
        user_id,
        project.as_deref(),
        sandbox.as_deref(),
        limite,
        RUNS_FENETRE_JOURS,
    )
    .await?;
    let lignes: Vec<Dynamic> = items.iter().map(run_vers_dynamic).collect();
    Ok(Dynamic::from_array(lignes))
}

/// `get_run(#{ run_id })` : `#{ run_id, workflow, scope, sandbox, triggered_by,
/// started_at, state, steps }`.
async fn lire_run(state: AppState, sujet: String, run_id: String) -> Result<Dynamic, AppError> {
    let Json(detail) = workflows::get_run(State(state), utilisateur(&sujet), Path(run_id)).await?;
    Ok(run_detail_vers_dynamic(&detail))
}

/// `cancel_run(#{ run_id })` : `#{ run_id, cancelled }`.
async fn annuler(state: AppState, sujet: String, run_id: String) -> Result<Dynamic, AppError> {
    let _accepte = workflows::cancel_run_inner(&state, &utilisateur(&sujet), &run_id, None).await?;
    let mut map = Map::new();
    map.insert("run_id".into(), Dynamic::from(run_id));
    map.insert("cancelled".into(), Dynamic::from(true));
    Ok(Dynamic::from(map))
}

// ---------------------------------------------------------------------------
// Tests — un par Scenario de `./workflows_module.sdd` (+ bornes du `Must`)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::workflows::SandboxCrState;
    use crate::db::entities::owner_links;
    use crate::db::entities::project_workflows::Entity as ProjectWorkflow;
    use crate::db::entities::workflow_runs::{
        self, Entity as WorkflowRun, Model as WorkflowRunModel,
    };
    use crate::db::test_support::real_db;
    use crate::workflow::WorkflowRuntime;
    use async_trait::async_trait;
    use miryad_core::workflow::WorkflowDefinition;
    use sea_orm::{ActiveModelTrait, ActiveValue::NotSet, ActiveValue::Set, EntityTrait};
    use std::sync::atomic::{AtomicUsize, Ordering};

    // ── harnais (mêmes conventions que les tests de `../api/workflows.rs`) ──

    fn test_config() -> crate::config::Config {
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

    fn test_state_with_db(db: sea_orm::DatabaseConnection) -> AppState {
        AppState {
            config: test_config(),
            cookie_key: cookie::Key::from(&[0u8; 64]),
            k8s: Arc::new(tokio::sync::Mutex::new(None)),
            auth: crate::auth::test_support::test_auth_state_with_db(db),
            shared_sandbox_state: crate::ws::sandbox_state::SharedState::new(),
            workflow: None,
            feeds: None,
            widgets: crate::widgets::runtime::WidgetRuntime::pour_tests(),
        }
    }

    fn db_of(state: &AppState) -> &sea_orm::DatabaseConnection {
        &state.auth.db
    }

    /// Faux Restate minimal pour les tests de runs (motif `spawn_fake_engine` de
    /// `../api/workflows.rs`, sans journal partagé) : `POST /deployments` (enregistrement
    /// du moteur), `POST /DagInterpreter/{key}/run/send` (ingress, `invocationId` dans la
    /// réponse), `POST /query` (statuts — lignes vides), `PATCH /invocations/{id}/cancel`.
    async fn spawn_fake_engine(inv_rows: &str, journal_rows: &str) -> String {
        let inv_rows = Arc::new(inv_rows.to_string());
        let journal_rows = Arc::new(journal_rows.to_string());
        let counter = Arc::new(AtomicUsize::new(0));
        let app = axum::Router::new()
            .route(
                "/deployments",
                axum::routing::post(|| async {
                    (
                        axum::http::StatusCode::OK,
                        r#"{"deploymentId":"dp_fake"}"#.to_string(),
                    )
                }),
            )
            .route(
                "/DagInterpreter/{key}/run/send",
                axum::routing::post(move || {
                    let counter = counter.clone();
                    async move {
                        let id = counter.fetch_add(1, Ordering::SeqCst);
                        (
                            axum::http::StatusCode::ACCEPTED,
                            [(axum::http::header::CONTENT_TYPE, "application/json")],
                            format!(r#"{{"invocationId":"inv_{id}","status":"Accepted"}}"#),
                        )
                    }
                }),
            )
            .route(
                "/query",
                axum::routing::post(move |body: String| {
                    let (inv_rows, journal_rows) = (inv_rows.clone(), journal_rows.clone());
                    async move {
                        let table = if body.contains("sys_journal") {
                            journal_rows.as_str()
                        } else {
                            inv_rows.as_str()
                        };
                        (
                            axum::http::StatusCode::OK,
                            [(axum::http::header::CONTENT_TYPE, "application/json")],
                            table.to_string(),
                        )
                    }
                }),
            )
            .route(
                "/invocations/{id}/cancel",
                axum::routing::patch(|| async { axum::http::StatusCode::ACCEPTED }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("port lié");
        let addr = listener.local_addr().expect("adresse du listener");
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        format!("http://{addr}")
    }

    /// Handle moteur branché sur le faux Restate (jurisprudence `start_with` de
    /// `../api/workflows.rs`).
    async fn spawn_engine_on(base: &str) -> WorkflowRuntime {
        let cfg = crate::workflow::WorkflowConfigApp {
            admin_url: base.to_string(),
            ingress_url: base.to_string(),
            deployment_url: "http://vanyline.test:9410".to_string(),
            listen: "127.0.0.1:0".to_string(),
        };
        crate::workflow::runtime::start_with(
            cfg,
            miryad_core::workflow::StepRegistry::new(),
            std::time::Duration::from_mins(45),
            std::time::Duration::from_millis(20),
            std::time::Duration::from_millis(50),
        )
        .await
        .expect("moteur de test démarré sur le faux Restate")
    }

    const NO_ROWS: &str = r#"{"rows":[]}"#;

    /// Base réelle + alice/bob résolus et liés à leur Owner K8s + moteur configuré.
    async fn semeuse() -> (AppState, i32, i32) {
        let (state, alice, bob) = semeuse_sans_moteur().await;
        let mut state = state;
        let base = spawn_fake_engine(NO_ROWS, NO_ROWS).await;
        state.workflow = Some(spawn_engine_on(&base).await);
        (state, alice, bob)
    }

    /// Base réelle + alice/bob liés à leur Owner K8s, SANS moteur (`Scenario: moteur non
    /// configuré`).
    async fn semeuse_sans_moteur() -> (AppState, i32, i32) {
        let db = real_db().await;
        let alice = miryad_core::users::resolve_user(&db, "alice", Some("alice@example.com"))
            .await
            .expect("alice résolue");
        let bob = miryad_core::users::resolve_user(&db, "bob", Some("bob@example.com"))
            .await
            .expect("bob résolu");
        for (uid, name) in [(alice.id, "alice"), (bob.id, "bob")] {
            owner_links::ActiveModel {
                id: NotSet,
                user_id: Set(uid),
                k8s_owner_name: Set(Some(name.to_string())),
            }
            .insert(&db)
            .await
            .expect("lien d'owner semé");
        }
        (test_state_with_db(db), alice.id, bob.id)
    }

    /// Ligne d'index d'un run seedée (motif `seed_run` de `../api/workflows.rs`).
    async fn seed_run(
        state: &AppState,
        owner_id: i32,
        project: &str,
        sandbox: Option<&str>,
        run_id: &str,
        invocation: &str,
        started_at: chrono::DateTime<chrono::Utc>,
    ) {
        WorkflowRun::insert(workflow_runs::ActiveModel {
            id: NotSet,
            owner_id: Set(owner_id),
            project_name: Set(project.to_string()),
            sandbox_name: Set(sandbox.map(str::to_string)),
            definition_id: Set(None),
            definition_name: Set(format!("alice/{project}/ci")),
            run_id: Set(run_id.to_string()),
            run_key: Set(format!("key-{run_id}")),
            invocation_id: Set(invocation.to_string()),
            scope: Set(if sandbox.is_some() {
                "sandbox"
            } else {
                "project"
            }
            .to_string()),
            triggered_by: Set("ui".to_string()),
            started_at: Set(started_at),
        })
        .exec(db_of(state))
        .await
        .expect("ligne d'index seedée");
    }

    async fn run_row_count(state: &AppState) -> usize {
        WorkflowRun::find()
            .all(db_of(state))
            .await
            .expect("db")
            .len()
    }

    async fn definition_count(state: &AppState) -> usize {
        WorkflowDefinition::find()
            .all(db_of(state))
            .await
            .expect("db")
            .len()
    }

    async fn attach_count(state: &AppState) -> usize {
        ProjectWorkflow::find()
            .all(db_of(state))
            .await
            .expect("db")
            .len()
    }

    /// Step de test (`subagent`, toujours autorisé).
    fn sous_agent(id: &str) -> StepDefinition {
        serde_json::from_value(serde_json::json!({
            "id": id,
            "depends_on": [],
            "kind": "subagent",
            "config": {},
        }))
        .expect("step de test")
    }

    /// Step de test (`shell`, autorisé en portée sandbox seulement).
    fn shell(id: &str) -> StepDefinition {
        serde_json::from_value(serde_json::json!({
            "id": id,
            "depends_on": [],
            "kind": "shell",
            "config": {"cmd": "make"},
        }))
        .expect("step de test")
    }

    /// Séam `SandboxLookup` injecté (motif `FakeSandboxLookup` de `../api/workflows.rs`,
    /// sans le volet jobs — hors contrat du module).
    struct FausseSandbox {
        cr: Option<SandboxCrState>,
    }

    #[async_trait]
    impl SandboxLookup for FausseSandbox {
        async fn inspect(
            &self,
            _owner: &str,
            _sandbox: &str,
        ) -> Result<Option<SandboxCrState>, AppError> {
            Ok(self.cr.clone())
        }

        async fn delete_run_jobs(
            &self,
            _owner: &str,
            _user: &str,
            _run: &WorkflowRunModel,
        ) -> Result<(), AppError> {
            Ok(())
        }
    }

    /// Valeur texte d'un champ de la map rendue au script.
    fn champ_str(map: &Map, cle: &str) -> Option<String> {
        map.get(cle).cloned().and_then(Dynamic::try_cast::<String>)
    }

    /// Valeur entière d'un champ de la map rendue au script.
    fn champ_i64(valeur: &Dynamic, cle: &str) -> Option<i64> {
        valeur
            .clone()
            .try_cast::<Map>()
            .and_then(|map| map.get(cle).cloned())
            .and_then(Dynamic::try_cast::<i64>)
    }

    /// Un appel de worker emmagasiné pour vérification séquentielle (test
    /// « moteur non configuré »).
    type Cas = std::pin::Pin<Box<dyn std::future::Future<Output = Result<Dynamic, AppError>>>>;

    /// Scenario « aucune suppression » — la liste des fonctions du module ne contient
    /// AUCUNE fonction de suppression ni de changement de portée, et exactement les huit
    /// du contrat.
    #[test]
    fn aucune_fonction_de_suppression() {
        let module = WorkflowsModule::new(etat_test());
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
                "cancel_run",
                "create_workflow",
                "get_run",
                "get_workflow",
                "launch_workflow",
                "list_runs",
                "list_workflows",
                "update_workflow",
            ],
            "exactement les huit fonctions du contrat, obtenus : {noms:?}"
        );
        for nom in &noms {
            let basse = nom.to_lowercase();
            assert!(
                !basse.contains("delete")
                    && !basse.contains("remove")
                    && !basse.contains("destroy")
                    && !basse.contains("suppress")
                    && !basse.contains("purge")
                    && !basse.contains("rescope")
                    && !basse.contains("scope_change"),
                "aucune fonction de suppression ni de changement de portée : {nom}"
            );
        }
    }

    /// `AppState` de test pour la construction du module (aucun appel réseau ni base dans
    /// ce test : seule la liste des fonctions est lue).
    fn etat_test() -> AppState {
        AppState {
            config: test_config(),
            cookie_key: cookie::Key::from(&[0u8; 64]),
            k8s: Arc::new(tokio::sync::Mutex::new(None)),
            auth: crate::auth::test_support::test_auth_state(),
            shared_sandbox_state: crate::ws::sandbox_state::SharedState::new(),
            workflow: None,
            feeds: None,
            widgets: crate::widgets::runtime::WidgetRuntime::pour_tests(),
        }
    }

    /// Scenario « argument inconnu » — `launch_workflow(#{project, id, couleur})` :
    /// `VNL-APP-WFM-001` NOMME le champ `couleur`, jamais sa valeur.
    #[test]
    fn argument_inconnu_nomme_le_champ() {
        let mut map = Map::new();
        map.insert("project".into(), Dynamic::from("p"));
        map.insert("id".into(), Dynamic::from(1));
        map.insert("couleur".into(), Dynamic::from("rouge"));
        let Err(err) = arguments_lancer(&map) else {
            panic!("un champ inconnu est refusé");
        };
        let message = err.message();
        assert!(
            message.contains("VNL-APP-WFM-001"),
            "code WFM-001 : {message}"
        );
        assert!(
            message.contains("couleur"),
            "le champ fautif est nommé : {message}"
        );
        assert!(
            !message.contains("rouge"),
            "la valeur du champ n'est JAMAIS rendue : {message}"
        );
    }

    /// `Raises` — arguments manquants ou mal typés sur chaque fonction : `VNL-APP-WFM-001`
    /// nomme le champ fautif.
    #[test]
    fn arguments_manquants_ou_mal_types() {
        // `project` manquant à list_workflows.
        let map = Map::new();
        let message = arguments_list_workflows(&map)
            .expect_err("project manquant")
            .message()
            .to_string();
        assert!(
            message.contains("VNL-APP-WFM-001"),
            "code WFM-001 : {message}"
        );
        assert!(message.contains("project"), "champ nommé : {message}");

        // `id` manquant à get_workflow.
        let mut map = Map::new();
        map.insert("project".into(), Dynamic::from("p"));
        let message = arguments_cible_workflow(&map)
            .expect_err("id manquant")
            .message()
            .to_string();
        assert!(
            message.contains("VNL-APP-WFM-001"),
            "code WFM-001 : {message}"
        );
        assert!(message.contains("id"), "champ nommé : {message}");

        // `steps` absent à create_workflow.
        let mut map = Map::new();
        map.insert("project".into(), Dynamic::from("p"));
        map.insert("name".into(), Dynamic::from("ci"));
        map.insert("scope".into(), Dynamic::from("project"));
        let Err(err) = arguments_creer_workflow(&map) else {
            panic!("steps manquant doit être refusé");
        };
        let message = err.message().to_string();
        assert!(
            message.contains("VNL-APP-WFM-001"),
            "code WFM-001 : {message}"
        );
        assert!(message.contains("steps"), "champ nommé : {message}");

        // `scope` (clé de portée) inconnu à update_workflow — la portée ne se change pas.
        let mut map = Map::new();
        map.insert("project".into(), Dynamic::from("p"));
        map.insert("id".into(), Dynamic::from(1));
        map.insert("scope".into(), Dynamic::from("sandbox"));
        let Err(err) = arguments_modifier_workflow(&map) else {
            panic!("scope refusé à update doit être refusé");
        };
        let message = err.message().to_string();
        assert!(
            message.contains("VNL-APP-WFM-001"),
            "code WFM-001 : {message}"
        );
        assert!(message.contains("scope"), "champ nommé : {message}");

        // `limit` mal typé (chaîne) à list_runs.
        let mut map = Map::new();
        map.insert("limit".into(), Dynamic::from("beaucoup"));
        let message = arguments_list_runs(&map)
            .expect_err("limit non entière")
            .message()
            .to_string();
        assert!(
            message.contains("VNL-APP-WFM-001"),
            "code WFM-001 : {message}"
        );
        assert!(message.contains("limit"), "champ nommé : {message}");

        // `run_id` manquant à get_run.
        let map = Map::new();
        let message = arguments_run(&map)
            .expect_err("run_id manquant")
            .message()
            .to_string();
        assert!(
            message.contains("VNL-APP-WFM-001"),
            "code WFM-001 : {message}"
        );
        assert!(message.contains("run_id"), "champ nommé : {message}");
    }

    /// Scenario « lancement tracé comme agent » — un workflow de portée projet de
    /// l'utilisateur, lancé via le module : un run est lancé, sa ligne d'index porte
    /// `triggered_by = "agent"` et `list_runs` le rend.
    #[tokio::test]
    async fn lancement_traced_comme_agent() {
        let (state, _alice, _bob) = semeuse().await;
        let cree = creer(
            state.clone(),
            "alice".to_string(),
            "demo".to_string(),
            CreateWorkflowBody {
                name: "ci".to_string(),
                scope: "project".to_string(),
                description: None,
                steps: vec![sous_agent("a")],
            },
        )
        .await
        .expect("workflow de portée projet créé");
        let id = champ_i64(&cree, "id").expect("id du workflow créé");

        let lance = lancer(
            state.clone(),
            "alice".to_string(),
            "demo".to_string(),
            i32::try_from(id).expect("id dans la plage"),
            None,
            None,
        )
        .await
        .expect("lancement d'un workflow de portée projet");
        let run_id =
            champ_str(&lance.try_cast::<Map>().expect("map"), "run_id").expect("run_id rendu");

        // La ligne d'index porte `triggered_by = "agent"`.
        let lignes = WorkflowRun::find().all(db_of(&state)).await.expect("db");
        assert_eq!(lignes.len(), 1, "un seul run indexé");
        assert_eq!(lignes[0].triggered_by, "agent");
        assert_eq!(lignes[0].run_id, run_id);

        // Et `list_runs` le rend.
        let liste = lister_runs(
            state.clone(),
            "alice".to_string(),
            Some("demo".to_string()),
            None,
            None,
        )
        .await
        .expect("liste des runs");
        let lignes: Vec<Dynamic> = liste.try_cast().expect("tableau de runs");
        assert_eq!(lignes.len(), 1, "le run lancé est rendu");
        let ligne = lignes[0].clone().try_cast::<Map>().expect("map de run");
        assert_eq!(
            champ_str(&ligne, "run_id").as_deref(),
            Some(run_id.as_str())
        );
        assert_eq!(
            champ_str(&ligne, "triggered_by").as_deref(),
            Some("agent"),
            "le run est tracé comme agent"
        );
    }

    /// Scenario « workflow d'autrui » — un workflow d'un autre utilisateur : `get_workflow`,
    /// `update_workflow` et `launch_workflow` le visant rendent `VNL-APP-WFM-002`, rien
    /// n'est modifié ni lancé.
    #[tokio::test]
    async fn workflow_d_autrui_introuvable_sans_distinction() {
        let (state, _alice, _bob) = semeuse().await;
        let cree = creer(
            state.clone(),
            "bob".to_string(),
            "demo".to_string(),
            CreateWorkflowBody {
                name: "ci".to_string(),
                scope: "project".to_string(),
                description: None,
                steps: vec![sous_agent("a")],
            },
        )
        .await
        .expect("bob crée son workflow");
        let id = i32::try_from(champ_i64(&cree, "id").expect("id")).expect("id dans la plage");

        let lu = lire(state.clone(), "alice".to_string(), "demo".to_string(), id)
            .await
            .expect_err("alice ne lit pas le workflow de bob");
        assert!(matches!(lu, AppError::WorkflowNotFound));
        assert!(
            traduire(&lu).message().contains("VNL-APP-WFM-002"),
            "code WFM-002 sans distinction : {}",
            traduire(&lu).message()
        );

        let modifie = modifier(
            state.clone(),
            "alice".to_string(),
            "demo".to_string(),
            id,
            UpdateWorkflowBody {
                description: Some("piloté".to_string()),
                steps: None,
                scope: None,
            },
        )
        .await
        .expect_err("alice ne modifie pas le workflow de bob");
        assert!(matches!(modifie, AppError::WorkflowNotFound));
        assert!(traduire(&modifie).message().contains("VNL-APP-WFM-002"));

        let lance = lancer(
            state.clone(),
            "alice".to_string(),
            "demo".to_string(),
            id,
            None,
            None,
        )
        .await
        .expect_err("alice ne lance pas le workflow de bob");
        assert!(matches!(lance, AppError::WorkflowNotFound));
        assert!(traduire(&lance).message().contains("VNL-APP-WFM-002"));

        // Rien n'est modifié ni lancé.
        assert_eq!(definition_count(&state).await, 1);
        assert_eq!(attach_count(&state).await, 1);
        assert_eq!(run_row_count(&state).await, 0);
    }

    /// Scenario « kind interdit pour la portée » — un `create_workflow` de portée
    /// `project` dont un step est `shell` : `VNL-APP-WFM-003` nomme le kind et la portée,
    /// rien n'est créé.
    #[tokio::test]
    async fn kind_interdit_pour_la_portee() {
        let (state, _alice, _bob) = semeuse().await;
        let err = creer(
            state.clone(),
            "alice".to_string(),
            "demo".to_string(),
            CreateWorkflowBody {
                name: "ci".to_string(),
                scope: "project".to_string(),
                description: None,
                steps: vec![shell("build")],
            },
        )
        .await
        .expect_err("shell est interdit en portée projet");
        assert!(matches!(err, AppError::WorkflowKindForbidden(_)));
        let message = traduire(&err).message().to_string();
        assert!(
            message.contains("VNL-APP-WFM-003"),
            "code WFM-003 : {message}"
        );
        assert!(message.contains("shell"), "le kind est nommé : {message}");
        assert!(
            message.contains("projet") || message.contains("project"),
            "la portée est nommée : {message}"
        );
        assert_eq!(definition_count(&state).await, 0, "rien n'est créé");
        assert_eq!(attach_count(&state).await, 0);
    }

    /// Scenario « sandbox non démarrée » — un workflow de portée sandbox et une sandbox
    /// qui n'est pas `Running` : `VNL-APP-WFM-004` dit que la sandbox doit être démarrée,
    /// aucun run n'est indexé.
    #[tokio::test]
    async fn sandbox_non_demarree() {
        let (state, _alice, _bob) = semeuse().await;
        let cree = creer(
            state.clone(),
            "alice".to_string(),
            "demo".to_string(),
            CreateWorkflowBody {
                name: "ci".to_string(),
                scope: "sandbox".to_string(),
                description: None,
                steps: vec![shell("build")],
            },
        )
        .await
        .expect("workflow de portée sandbox créé (shell autorisé)");
        let id = i32::try_from(champ_i64(&cree, "id").expect("id")).expect("id dans la plage");

        let fausse: Arc<dyn SandboxLookup> = Arc::new(FausseSandbox {
            cr: Some(SandboxCrState {
                project: "demo".to_string(),
                phase: Some("Provisioning".to_string()),
            }),
        });
        let err = lancer(
            state.clone(),
            "alice".to_string(),
            "demo".to_string(),
            id,
            Some("dev".to_string()),
            Some(fausse),
        )
        .await
        .expect_err("une sandbox non démarrée refuse le lancement");
        assert!(matches!(err, AppError::WorkflowSandboxNotRunning(_)));
        let message = traduire(&err).message().to_string();
        assert!(
            message.contains("VNL-APP-WFM-004"),
            "code WFM-004 : {message}"
        );
        assert!(
            message.contains("started"),
            "dit que la sandbox doit être démarrée : {message}"
        );
        assert_eq!(run_row_count(&state).await, 0, "aucun run n'est indexé");
    }

    /// Scenario « moteur non configuré » — une application sans moteur de workflows :
    /// toute fonction du module appelée rend `VNL-APP-WFM-005`, rien n'est exécuté.
    #[tokio::test]
    async fn moteur_non_configure() {
        let (state, _alice, _bob) = semeuse_sans_moteur().await;
        let cas: Vec<Cas> = vec![
            Box::pin(lister(
                state.clone(),
                "alice".to_string(),
                "demo".to_string(),
            )),
            Box::pin(creer(
                state.clone(),
                "alice".to_string(),
                "demo".to_string(),
                CreateWorkflowBody {
                    name: "ci".to_string(),
                    scope: "project".to_string(),
                    description: None,
                    steps: vec![sous_agent("a")],
                },
            )),
            Box::pin(lire(
                state.clone(),
                "alice".to_string(),
                "demo".to_string(),
                1,
            )),
            Box::pin(modifier(
                state.clone(),
                "alice".to_string(),
                "demo".to_string(),
                1,
                UpdateWorkflowBody {
                    description: None,
                    steps: None,
                    scope: None,
                },
            )),
            Box::pin(lancer(
                state.clone(),
                "alice".to_string(),
                "demo".to_string(),
                1,
                None,
                None,
            )),
            Box::pin(lister_runs(
                state.clone(),
                "alice".to_string(),
                None,
                None,
                None,
            )),
            Box::pin(lire_run(
                state.clone(),
                "alice".to_string(),
                "run-1".to_string(),
            )),
            Box::pin(annuler(
                state.clone(),
                "alice".to_string(),
                "run-1".to_string(),
            )),
        ];
        for cas in cas {
            let err = cas
                .await
                .expect_err("sans moteur, chaque fonction est refusée");
            assert!(
                matches!(err, AppError::WorkflowEngineNotConfigured),
                "le refus est la garde moteur : {err:?}"
            );
            let message = traduire(&err).message().to_string();
            assert!(
                message.contains("VNL-APP-WFM-005"),
                "code WFM-005 : {message}"
            );
        }
        assert_eq!(run_row_count(&state).await, 0, "rien n'est exécuté");
    }

    /// Scenario « liste bornée » — 80 runs, `list_runs(#{limit: 500})` : 50 lignes au
    /// plus, du plus récent au plus ancien.
    #[tokio::test]
    async fn liste_bornee_cinquante_lignes() {
        let (state, alice, _bob) = semeuse().await;
        for rang in 1..=80_i64 {
            seed_run(
                &state,
                alice,
                "demo",
                None,
                &format!("run-{rang}"),
                // Format d'identifiant d'invocation attendu par la lecture de statut
                // (`inv_` suivi d'alphanumériques — MRD-WORKFLOW-007).
                &format!("inv_{rang}"),
                chrono::Utc::now() - chrono::TimeDelta::try_minutes(rang).expect("minutes"),
            )
            .await;
        }
        let liste = lister_runs(
            state.clone(),
            "alice".to_string(),
            Some("demo".to_string()),
            None,
            Some(500),
        )
        .await
        .expect("liste des runs");
        let lignes: Vec<Dynamic> = liste.try_cast().expect("tableau de runs");
        assert!(
            lignes.len() <= 50,
            "au plus 50 lignes, obtenues : {}",
            lignes.len()
        );
        assert_eq!(
            lignes.len(),
            50,
            "`limit` hors bornes est clampé silencieusement, comme la route"
        );
        let premiere = lignes[0].clone().try_cast::<Map>().expect("map de run");
        assert_eq!(
            champ_str(&premiere, "run_id").as_deref(),
            Some("run-1"),
            "du plus récent au plus ancien"
        );
    }

    /// `Must` — `steps` d'un workflow et d'un run tronqués à 8 KiB avec un marqueur ; sous
    /// la borne, un tableau Rhai structuré. Les projections ne rendent QUE les champs
    /// listés.
    #[test]
    fn steps_tronques_a_huit_ko_avec_marqueur() {
        // Sous la borne : tableau Rhai.
        let petit = etapes_vers_dynamic(&[sous_agent("a")]);
        assert!(
            petit.clone().try_cast::<Vec<Dynamic>>().is_some(),
            "sous 8 KiB, steps est un tableau Rhai structuré"
        );

        // Au-delà : chaîne tronquée À 8 KiB, marqueur compris.
        let gros: StepDefinition = serde_json::from_value(serde_json::json!({
            "id": "b",
            "depends_on": [],
            "kind": "subagent",
            "config": {"blob": "x".repeat(16 * 1024)},
        }))
        .expect("step de test");
        let tronque = etapes_vers_dynamic(&[gros]);
        let texte = tronque
            .clone()
            .try_cast::<String>()
            .expect("au-delà de 8 KiB, steps est une chaîne tronquée");
        assert!(
            texte.len() <= STEPS_MAX_BYTES,
            "tronqué à 8 KiB : {} octets",
            texte.len()
        );
        assert!(texte.contains("tronqué"), "avec un marqueur : {texte}");
    }

    /// `Must` — les projections ne rendent QUE les champs listés (`Exposes`).
    #[test]
    fn projections_seule_les_champs_lustes() {
        let detail = WorkflowDetail {
            id: 1,
            name: "ci".to_string(),
            scope: "project".to_string(),
            description: None,
            steps: vec![sous_agent("a")],
        };
        let map = detail_vers_dynamic(&detail).try_cast::<Map>().expect("map");
        assert_eq!(map.len(), 5, "exactement cinq champs : {map:?}");
        for cle in ["id", "name", "scope", "description", "steps"] {
            assert!(map.contains_key(cle), "champ {cle} rendu");
        }

        let resume = resume_vers_dynamic(&detail).try_cast::<Map>().expect("map");
        assert_eq!(resume.len(), 3, "exactement trois champs : {resume:?}");

        let item = WorkflowListItem {
            id: 1,
            name: "ci".to_string(),
            scope: "project".to_string(),
            description: None,
            kinds: vec!["subagent".to_string()],
            steps_count: 1,
        };
        let map = item_vers_dynamic(&item).try_cast::<Map>().expect("map");
        assert_eq!(map.len(), 6, "exactement six champs : {map:?}");
        for cle in ["id", "name", "scope", "description", "kinds", "steps_count"] {
            assert!(map.contains_key(cle), "champ {cle} rendu");
        }

        let run = RunListItem {
            run_id: "run-1".to_string(),
            workflow: "alice/demo/ci".to_string(),
            scope: "project".to_string(),
            sandbox: None,
            triggered_by: "agent".to_string(),
            started_at: chrono::Utc::now(),
            status: crate::api::workflows::RunStatusView {
                state: "Pending".to_string(),
                started_at: None,
                ended_at: None,
                error: None,
            },
        };
        let map = run_vers_dynamic(&run).try_cast::<Map>().expect("map");
        assert_eq!(map.len(), 7, "exactement sept champs : {map:?}");
        for cle in [
            "run_id",
            "workflow",
            "scope",
            "sandbox",
            "triggered_by",
            "started_at",
            "state",
        ] {
            assert!(map.contains_key(cle), "champ {cle} rendu");
        }
    }
}
