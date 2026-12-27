//! Runtime — endpoint Restate embarqué — contrat : `runtime.sdd`.
//!
//! Séquence de `start_with` (contractuelle, dans cet ordre) : valider la config (`aucun port
//! n'est ouvert avant un verdict valide`), poser la `WorkflowPolicy` `OwnerOnly` AVANT le
//! moindre trafic, lier `DagInterpreter` + `StepDispatcher` (registre des kinds) à l'`Endpoint`,
//! démarrer le serveur HTTP/2 en tâche de fond sur le port interne, puis enregistrer le
//! déploiement — un refus est loggé et réessayé en arrière-plan (backoff plafonné à 30 s),
//! jamais bloquant pour le démarrage de l'app. Les `config`/`inputs` d'un step ne sont jamais
//! journalisés ici : ce fichier ne les lit pas.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use miryad_core::lymaille::SharedHost;
use miryad_core::lymaille::resource_module::ResourceRegistry;
use miryad_core::resource::AccessPolicy;
use miryad_core::resource::MiryadResource;
use miryad_core::workflow::DagInterpreter;
use miryad_core::workflow::DagSteps;
use miryad_core::workflow::KeyedRun;
use miryad_core::workflow::Periodic;
use miryad_core::workflow::PeriodicJob;
use miryad_core::workflow::PeriodicJobs;
use miryad_core::workflow::RunHandle;
use miryad_core::workflow::StepDispatcher;
use miryad_core::workflow::StepRegistry;
use miryad_core::workflow::SubagentDeps;
use miryad_core::workflow::SubagentStep;
use miryad_core::workflow::WorkflowConfig;
use miryad_core::workflow::WorkflowDefinition;
use miryad_core::workflow::WorkflowError;
use miryad_core::workflow::WorkflowPolicy;
use miryad_core::workflow::configure_policy;
use miryad_core::workflow::dispatcher::recommended_options_for;
use miryad_core::workflow::register_deployment;
use miryad_core::workflow::trigger_run_keyed_with_context;
use miryad_core::workflow::trigger_run_named_with_context;
use restate_sdk::endpoint::Endpoint;
use restate_sdk::http_server::HttpServer;
use restate_sdk::service::IntoServiceDefinition as _;
use tokio::net::TcpListener;
use vanyline_lib::k8s::VnlK8sClient;

use crate::AppState;
use crate::config::Config;
use crate::error::AppError;
use crate::workflow::status::RestateAdmin;
use crate::workflow::steps::StepEnv;
use crate::workflow::steps::build_registry;

/// Timeouts d'exécution `inactivity_timeout`/`abort_timeout` relevés à 25 h au NIVEAU SERVICE
/// du `StepDispatcher` (`runtime.sdd` `Handles`) : couvrent un step shell de 24 h
/// (`steps/shell.sdd`). Le handler `execute_long` (kind `subagent`, amendement DEC-29) reçoit
/// lui les bornes de `recommended_options_for(subagent_ceiling)` — plafond explicite de
/// `Config::subagent_max_secs`. La politique de retry bornée de miryad-core (pause au 5e
/// essai) reste à son défaut — jamais de retry permanent.
const ETAPE_LONGUE: Duration = Duration::from_hours(25);

/// Premier délai de réessai d'enregistrement en production (doublement, plafond
/// `REGISTER_RETRY_CAP`).
const REGISTER_RETRY_INIT: Duration = Duration::from_secs(1);

/// Plafond du backoff d'enregistrement (`runtime.sdd` : « backoff plafonné à 30 s »).
const REGISTER_RETRY_CAP: Duration = Duration::from_secs(30);

/// Configuration du moteur de workflow, lue depuis le `Config` de l'app (jamais de l'environnement
/// ici — `config.sdd` a la lecture unique) — contrat : `runtime.sdd`, `WorkflowConfigApp`.
#[derive(Clone, Debug)]
pub struct WorkflowConfigApp {
    /// Admin API Restate (`VNL_RESTATE_ADMIN_URL`) : enregistrement, statut des runs.
    pub admin_url: String,
    /// Ingress Restate (`VNL_RESTATE_INGRESS_URL`) : déclenchement des runs.
    pub ingress_url: String,
    /// URL sous laquelle Restate joint cet endpoint (`VNL_WORKFLOW_DEPLOYMENT_URL` ; à défaut,
    /// dérivée du nom de l'Application).
    pub deployment_url: String,
    /// Adresse d'écoute de l'endpoint (`VNL_WORKFLOW_LISTEN`, défaut `0.0.0.0:9080`).
    pub listen: String,
}

/// Présence contractuelle d'une optionnalité : absente OU vide ⇒ non posée. (Contrairement à
/// `config.rs`, qui conserve `Some("")`, le consommateur moteur tranche ici : « absentes ⇒
/// moteur non configuré » de `runtime.sdd`, et une URL vide ne peut pas être jointe.)
fn non_vide(valeur: Option<&String>) -> Option<&str> {
    valeur.map(String::as_str).filter(|v| !v.is_empty())
}

impl WorkflowConfigApp {
    /// Lit le moteur dans le `Config` — FAIL-FAST (décidé 2026-10-14, remplace warn +
    /// moteur éteint de W3) : `Ok(None)` SILENCIEUX seulement si AUCUNE des variables
    /// moteur (`VNL_RESTATE_ADMIN_URL`, `VNL_RESTATE_INGRESS_URL`,
    /// `VNL_WORKFLOW_DEPLOYMENT_URL`) n'est posée (déploiement sans workflows, voulu éteint).
    /// Config partielle (variable posée mais URL absente/vide) ou deployment URL non
    /// dérivable (`VNL_WORKFLOW_DEPLOYMENT_URL` absente/vide et nom d'Application ou
    /// namespace absents/vide, port de `VNL_WORKFLOW_LISTEN` invalide) ⇒ `Err` d'erreur de
    /// configuration miryad-core (`InvalidConfig`, marqueur `MRD-WORKFLOW-007` imbriqué,
    /// même famille que `VNL-WF-002`) — rendu `VNL-WF-001` + `exit(1)` par `main.rs`.
    pub fn from_config(config: &Config) -> Result<Option<Self>, WorkflowError> {
        let admin = config.restate_admin_url.as_ref();
        let ingress = config.restate_ingress_url.as_ref();
        let deployment = config.workflow_deployment_url.as_ref();
        if admin.is_none() && ingress.is_none() && deployment.is_none() {
            // Aucune variable posée : moteur éteint voulu, silencieux (`runtime.sdd`
            // Scenario `aucune_variable_silence_voulu`).
            return Ok(None);
        }
        let declared = || {
            format!(
                " VNL_RESTATE_ADMIN_URL posée = {}, VNL_RESTATE_INGRESS_URL posée = {}, VNL_WORKFLOW_DEPLOYMENT_URL posée = {}",
                admin.is_some(),
                ingress.is_some(),
                deployment.is_some(),
            )
        };
        let invalid = |cause: String| WorkflowError::InvalidConfig(cause);
        let admin_url = non_vide(admin).ok_or_else(|| {
            invalid(format!(
                "VNL_RESTATE_ADMIN_URL absente ou vide alors que le moteur de workflow est déclaré;{}",
                declared()
            ))
        })?;
        let ingress_url = non_vide(ingress).ok_or_else(|| {
            invalid(format!(
                "VNL_RESTATE_INGRESS_URL absente ou vide alors que le moteur de workflow est déclaré;{}",
                declared()
            ))
        })?;
        let deployment_url = match non_vide(deployment) {
            Some(url) => url.to_string(),
            None => Self::derive_deployment_url(config).ok_or_else(|| {
                invalid(
                    "VNL_WORKFLOW_DEPLOYMENT_URL absente ou vide et défaut non dérivable \
                     (nom d'Application ou namespace absents/vide, ou port de \
                     VNL_WORKFLOW_LISTEN non parseable)"
                        .to_string(),
                )
            })?,
        };
        Ok(Some(Self {
            admin_url: admin_url.to_string(),
            ingress_url: ingress_url.to_string(),
            deployment_url,
            listen: config.workflow_listen.clone(),
        }))
    }

    /// Défaut de la deployment URL, forme du déploiement existant
    /// (`deploy/web/configmap.yaml`) : `http://{application_name}.{namespace}.svc:{port}`, le
    /// port étant celui de `VNL_WORKFLOW_LISTEN` — le Service de l'app expose le port
    /// d'endpoint au Restate de l'Application. Non dérivable sans l'un de ces trois éléments.
    fn derive_deployment_url(config: &Config) -> Option<String> {
        let app = non_vide(config.application_name.as_ref())?;
        let namespace = non_vide(config.k8s_namespace.as_ref())?;
        let port = config
            .workflow_listen
            .rsplit_once(':')
            .map(|(_, port)| port)
            .filter(|port| port.parse::<u16>().is_ok())?;
        Some(format!("http://{app}.{namespace}.svc:{port}"))
    }

    /// La config miryad-core correspondante (deux clones sans validation — `validate` est
    /// appelée par les fonctions de `miryad_core::workflow::client`).
    #[must_use]
    pub(crate) fn miryad_config(&self) -> WorkflowConfig {
        WorkflowConfig {
            admin_url: self.admin_url.clone(),
            ingress_url: self.ingress_url.clone(),
            deployment_url: self.deployment_url.clone(),
        }
    }
}

/// Handle `Clone` du moteur dans `AppState` (`workflow: Option<WorkflowRuntime>`) — contrat :
/// `runtime.sdd`, `WorkflowRuntime`.
#[derive(Clone)]
pub struct WorkflowRuntime {
    app: WorkflowConfigApp,
    http: reqwest::Client,
}

impl WorkflowRuntime {
    /// Déclenche un run du DAG donné — délègue à
    /// `miryad_core::workflow::client::trigger_run_named_with_context` (POST ingress, jamais
    /// bloquant sur la complétion ; les `inputs` du DAG sont déjà matérialisés par
    /// `run_context`). `vars` : objet vide au déclenchement de l'app (`runtime.sdd`).
    /// Identité du déclencheur (alpha.21, `runtime.sdd` `Exposes`) : `subject` est le sujet de
    /// l'UTILISATEUR qui lance (route REST, MCP de domaine, agent) ou celui du propriétaire du
    /// workflow pour une planification — porté par `trigger`, il est l'audience de
    /// `workflow.run.finished` (un sujet inconnu n'a aucune audience) ; `workflow` est le nom
    /// de la définition, NU — dernier segment de `definition.name` après `/`
    /// (`alice/demo/ci` → `ci`) : `trigger_run_named` rejette tout nom contenant `/`
    /// (décision 2026-12-20), les appelants calculent donc le nom nu. Projet du run
    /// (miryad-core 0.7.0, #148) : `project` est posé dans le `context` du run
    /// (`{"project": …}`) — la charge utile de `workflow.run.finished` porte alors
    /// `context.project` (jamais tracé par l'app).
    ///
    /// # Errors
    ///
    /// Les erreurs de `trigger_run_named_with_context`
    /// (`miryad_core::workflow::WorkflowError`) : ingress injoignable (`MRD-WORKFLOW-001`),
    /// refus hors `2xx` (`MRD-WORKFLOW-002`), réponse indécodable (`MRD-WORKFLOW-003`), config
    /// invalide ou nom hors grammaire (`MRD-WORKFLOW-007`).
    pub async fn trigger(
        &self,
        dag: &DagSteps,
        subject: &str,
        workflow: &str,
        project: &str,
    ) -> Result<RunHandle, WorkflowError> {
        trigger_run_named_with_context(
            &self.app.miryad_config(),
            &self.http,
            dag,
            &serde_json::Map::new(),
            Some(subject),
            workflow,
            Some(serde_json::json!({"project": project})),
        )
        .await
    }

    /// Déclenche un run sous une `run_key` **fournie** (`runtime.sdd` Tasks, miryad-core
    /// 0.7.0, #145) — délègue à `miryad_core::workflow::client::trigger_run_keyed_with_context` :
    /// la clé donnée voyage telle quelle dans le chemin de la requête (jamais régénérée —
    /// l'exactement-un-run de la liaison repose sur elle), `subject` est le sujet de
    /// l'UTILISATEUR propriétaire de la liaison (aucun utilisateur n'est présent à un tir),
    /// `workflow` est le nom NU de la définition, `vars` sont les `vars` de la liaison (jamais
    /// journalisées ici) et `project` est posé dans le `context` `{"project": …}`. sert
    /// `@VanylineLauncher` (`./launcher.sdd`) ; `trigger` (au-dessus) conserve sa clé aléatoire.
    /// Le signal de rejouage `KeyedRun::already_accepted` est vrai quand l'ingress a répondu
    /// `PreviouslyAccepted` (même `invocationId`, un seul run exécuté).
    ///
    /// # Errors
    ///
    /// Les erreurs de `trigger_run_keyed_with_context`
    /// (`miryad_core::workflow::WorkflowError`) : clé hors grammaire `[A-Za-z0-9_-]` sur
    /// 1 à 128 octets (`MRD-WORKFLOW-007`, refusée avant toute requête), config invalide
    /// (`MRD-WORKFLOW-007`), ingress injoignable (`MRD-WORKFLOW-001`), refus hors `2xx`
    /// (`MRD-WORKFLOW-002`), réponse indécodable (`MRD-WORKFLOW-003`).
    pub async fn trigger_keyed(
        &self,
        dag: &DagSteps,
        subject: &str,
        workflow: &str,
        project: &str,
        vars: &serde_json::Map<String, serde_json::Value>,
        run_key: &str,
    ) -> Result<KeyedRun, WorkflowError> {
        trigger_run_keyed_with_context(
            &self.app.miryad_config(),
            &self.http,
            dag,
            vars,
            Some(subject),
            run_key,
            Some(workflow),
            Some(serde_json::json!({"project": project})),
        )
        .await
    }

    /// URL d'admin Restate — `runtime.sdd` `Exposes`.
    #[must_use]
    pub fn admin_url(&self) -> &str {
        &self.app.admin_url
    }

    /// Client HTTP partagé du moteur — `runtime.sdd` `Exposes`.
    #[must_use]
    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    /// URL d'ingress Restate (déclenchement des runs) — `runtime.sdd` `Exposes`.
    #[allow(dead_code)] // W4 consommateurs (`api/workflows.sdd`) — tooling.sdd
    #[must_use]
    pub fn ingress_url(&self) -> &str {
        &self.app.ingress_url
    }
}

/// L'interface de `status.rs` (lecture de statut, annulation) : la config Restate de l'app.
impl RestateAdmin for WorkflowRuntime {
    fn restate_config(&self) -> WorkflowConfig {
        self.app.miryad_config()
    }
}

/// Démarre le moteur depuis l'état de l'app : construit le `StepEnv` (`db`, `http`, `config`
/// depuis l'`AppState` ; client K8s propre au moteur — la découverte lazy de l'`AppState` garde
/// son contrat « première requête, jamais au démarrage », `k8s.sdd`), le registre des kinds de
/// vanyline, et y enregistre le step `subagent` de miryad-core avec le plafond d'application
/// explicite `Config::subagent_max_secs` (amendement DEC-29, `runtime.sdd` — jamais le défaut
/// implicite de la crate ; le kind `agent` de vanyline reste en place, son retrait est une
/// tâche ultérieure) et — `Must` « Recherche » de `../embedding.sdd` — le service
/// d'embedding monté par `../embedding.rs` (la mémoire et l'outil `skill` du run se cherchent
/// par le sens ; `None` = comportement inchangé) — et, flux activés (`AppState::feeds` posé),
/// le step `feeds_poll` de la crate (`../../feeds/mod.sdd` `Exposes` @`enregistrer_interrogation`
/// — sans lui aucune entrée n'est jamais tirée). Délègue ensuite la passe « planification »
/// (enregistrement de la tâche récurrente + armement) au séam [`brancher_planification`], qui
/// démarre l'endpoint.
///
/// # Errors
///
/// Config invalide (`MRD-WORKFLOW-007` remonté), découverte K8s impossible, plafond subagent
/// refusé au montage (`VNL-APP-SES-109`), adresse d'endpoint non parseable ou bind refusé —
/// jamais un échec d'enregistrement (réessayé en arrière-plan).
pub async fn start_runtime(
    state: &AppState,
    config: &WorkflowConfigApp,
    embedding: Option<miryad_core::embedding::EmbeddingService>,
) -> Result<WorkflowRuntime, AppError> {
    let k8s = VnlK8sClient::discover(state.config.k8s_namespace.clone())
        .await
        .map_err(|e| {
            AppError::InternalError(format!(
                "VNL-WF-006: découverte K8s du moteur de workflow: {e}"
            ))
        })?;
    let env = StepEnv {
        db: state.auth.db.clone(),
        k8s,
        http: reqwest::Client::new(),
        config: Arc::new(state.config.clone()),
    };
    let mut registry = build_registry(env);
    let hote: SharedHost = crate::sessions::lymaille_shared_host(state);
    registry
        .register(sous_agent_step(
            state.auth.db.clone(),
            Some(hote),
            state.config.subagent_max_secs,
            embedding,
        )?)
        .map_err(|e| {
            AppError::InternalError(format!(
                "VNL-APP-SES-109: enregistrement du kind subagent au registre: {e}"
            ))
        })?;
    // `../../feeds/mod.sdd` @enregistrer_interrogation : le step `feeds_poll` de la
    // crate est monté au registre quand le service de flux est posé (flux activés) —
    // sans lui aucune entrée n'est jamais tirée.
    enregistrer_step_interrogation(&mut registry, state.feeds.clone())?;
    // Passe « planification » : déléguée au séam `brancher_planification` — le câblage de
    // l'horloge s'y teste au point le plus bas qui reproduit le câblage réel (`start_runtime`
    // n'est pas appelable : `VnlK8sClient::discover`).
    let runtime = brancher_planification(
        state,
        config,
        registry,
        Duration::from_secs(state.config.subagent_max_secs),
    )
    .await?;
    Ok(runtime)
}

/// Passe « planification » de `start_runtime` — séam `pub(crate)` (jurisprudence
/// `start_with`/`assemble_registry`) : le câblage de l'horloge s'exerce ici, au
/// point le plus bas qui reproduit le câblage réel de `main.rs`.
///
/// Lot 46 (`dsd/app/workflows.md#DEC-5`) : la planification durable de workflows est
/// RETIRÉE du câblage — elle est remplacée par les déclencheurs `triggers` de miryad-core
/// et le `VanylineLauncher` (`./launcher.sdd`). Les tirs de liaisons passent par ces
/// déclencheurs ; aucune tâche récurrente de planification n'est enregistrée ici.
///
/// Lot 48 (écarts E1/E2 du lot 45, `runtime.sdd` Tasks « corrigé 2026-12-22 ») : c'est
/// ICI que la `TriggersConfig` est construite ET posée UNE fois par processus
/// (`miryad_core::triggers::configure`) — plus dans `feeds::configurer_feeds` (DEC-5) :
/// lanceur tenant l'état AVEC moteur, liaison interne d'interrogation seulement quand les
/// flux sont posés, `TriggersJob` et armement INCONDITIONNELS (les liaisons de données
/// existent sans flux).
///
/// Contrat de câblage (bloquant validation 2026-12-17) : `main.rs` ne positonne
/// `state.workflow` qu'APRÈS le retour de `start_runtime` — donc le handle du moteur est
/// construit ici et posé dans un clone de l'état AVANT d'enregistrer la tâche récurrente ;
/// sinon les deux verraient `workflow: None`. Le handle est stateless (config + client
/// partagé).
pub(crate) async fn brancher_planification(
    state: &AppState,
    config: &WorkflowConfigApp,
    registry: StepRegistry,
    subagent_ceiling: Duration,
) -> Result<WorkflowRuntime, AppError> {
    // (1) Le handle du moteur est construit ici et posé dans un clone de l'état avant
    //     tout câblage (contrat ci-dessus).
    let moteur = WorkflowRuntime {
        app: config.clone(),
        http: reqwest::Client::new(),
    };
    let etat_avec_moteur = {
        let mut clone = state.clone();
        clone.workflow = Some(moteur.clone());
        clone
    };
    // (2) La `TriggersConfig` est construite ET posée UNE fois par processus, QUEL QUE
    //     SOIT l'état des flux (`runtime.sdd` Tasks « corrigé 2026-12-22 », écarts E1/E2) :
    //     le lanceur tient l'état COMPLET avec moteur (`launcher.sdd` — jamais un état
    //     antérieur au démarrage du moteur), la liaison interne d'interrogation
    //     (`feeds-poll`) n'est ajoutée que quand les flux sont posés
    //     (`../../feeds/mod.sdd` `Exposes` @`liaison_interrogation`). Une seconde pose est
    //     refusée par la cellule `OnceLock` de la crate (`MRD-TRIGGERS-005`) : erreur
    //     d'assemblage, le démarrage du moteur échoue.
    let mut declencheurs =
        miryad_core::triggers::TriggersConfig::new(config.miryad_config(), moteur.http().clone())
            .with_launcher(Arc::new(crate::workflow::launcher::VanylineLauncher::new(
                etat_avec_moteur.clone(),
            )));
    if etat_avec_moteur.feeds.is_some() {
        declencheurs = declencheurs
            .with_internal(crate::feeds::liaison_interrogation()?)
            .map_err(|erreur| {
                AppError::InternalError(format!(
                    "ajout de la liaison interne d'interrogation à la configuration des \
                     déclencheurs impossible: {erreur}"
                ))
            })?;
    }
    miryad_core::triggers::configure(declencheurs).map_err(|erreur| {
        AppError::InternalError(format!(
            "pose de la configuration des déclencheurs des liaisons de données impossible: \
             {erreur}"
        ))
    })?;
    // (3) Les tâches récurrentes du moteur (dispatcher d'événements, purge des
    //     notifications — `../../notifications.sdd` `Exposes` @demarrer_purge, décision
    //     2026-12-20 — et la tâche des déclencheurs `TriggersJob`, QUEL QUE SOIT l'état des
    //     flux : les liaisons de données existent sans flux, écart E2) sont enregistrées
    //     sous leurs préfixes, puis les horloges sont armées APRÈS le démarrage de
    //     l'endpoint (best-effort : un échec d'armement est journalisé, la chaîne est
    //     réarmée au redémarrage suivant).
    let mut jobs = PeriodicJobs::default();
    enregistrer_taches_horloge(&mut jobs, &etat_avec_moteur)?;
    let runtime = start_avec_horloge(
        config.clone(),
        registry,
        subagent_ceiling,
        REGISTER_RETRY_INIT,
        REGISTER_RETRY_CAP,
        jobs,
    )
    .await?;
    armer_dispatcher_purge(config, &runtime).await;
    // Les déclencheurs sont armés TOUJOURS après le démarrage de l'endpoint
    // (best-effort) — plus de condition sur les flux (écart E2).
    armer_declencheurs(config, &runtime).await;
    Ok(runtime)
}

/// Enregistre dans `jobs` les tâches récurrentes du moteur (séam `pub(crate)`,
/// jurisprudence `start_with` — consommé par [`brancher_planification`] et testé sans
/// cluster) : le dispatcher d'événements (`EventsDispatcher` de miryad-core, préfixe
/// `events`), la purge de rétention des notifications (`NotificationsJob` rendu par
/// [`crate::notifications::demarrer_purge`], préfixe `notifications` — décision 2026-12-20,
/// `../../notifications.sdd` `Exposes` @`demarrer_purge` : le job est RENDU à l'appelant,
/// plus de handle détaché) et la tâche des déclencheurs (`TriggersJob` de miryad-core,
/// préfixe `triggers`, `runtime.sdd` Tasks « corrigé 2026-12-22 » : enregistrée DÈS QUE LE
/// MOTEUR EST CONFIGURÉ — garanti par l'appelant `brancher_planification` — plus de
/// condition sur `etat.feeds` : les liaisons de données existent sans flux, écart E2).
/// Les préfixes sont distincts : un doublon serait refusé par le registre miryad-core
/// (`MRD-WORKFLOW-007`). L'ancienne planification durable (`ScheduleJob`, préfixe `vnl-wf`)
/// est RETIRÉE (lot 46, `dsd/app/workflows.md#DEC-5`) : son préfixe reste LIBRE.
pub(crate) fn enregistrer_taches_horloge(
    jobs: &mut PeriodicJobs,
    etat: &AppState,
) -> Result<(), AppError> {
    let dispatcheur: Arc<dyn PeriodicJob> = Arc::new(miryad_core::events::EventsDispatcher::new(
        etat.auth.db.clone(),
    ));
    jobs.register(dispatcheur).map_err(|e| {
        AppError::InternalError(format!(
            "enregistrement du dispatcher d'événements impossible: {e}"
        ))
    })?;
    let purge: Arc<dyn PeriodicJob> =
        Arc::new(crate::notifications::demarrer_purge(etat.auth.db.clone())?);
    jobs.register(purge).map_err(|e| {
        AppError::InternalError(format!(
            "enregistrement de la purge des notifications impossible: {e}"
        ))
    })?;
    let declencheurs: Arc<dyn PeriodicJob> = Arc::new(miryad_core::triggers::TriggersJob::new(
        etat.auth.db.clone(),
    ));
    jobs.register(declencheurs).map_err(|e| {
        AppError::InternalError(format!(
            "enregistrement de la tâche des déclencheurs impossible: {e}"
        ))
    })?;
    Ok(())
}

/// Arme les chaînes de dispatch d'événements et de purge des notifications auprès de
/// Restate (`../../notifications.sdd` `Exposes` @`demarrer_purge`). À appeler APRÈS le
/// démarrage de l'endpoint. Best-effort : chaque refus est journalisé (`tracing::warn!`,
/// erreur miryad-core — jamais la charge utile d'un événement) et n'empêche pas le
/// démarrage de l'app ; les chaînes sont réarmées au redémarrage suivant.
pub(crate) async fn armer_dispatcher_purge(config: &WorkflowConfigApp, runtime: &WorkflowRuntime) {
    let miryad = config.miryad_config();
    if let Err(erreur) = miryad_core::events::start_dispatcher(&miryad, runtime.http()).await {
        tracing::warn!(
            "armement du dispatcher d'événements refusé: {erreur} — la remise des événements \
             sera réarmée au redémarrage suivant"
        );
    }
    if let Err(erreur) =
        miryad_core::notifications::start_notifications(&miryad, runtime.http()).await
    {
        tracing::warn!(
            "armement de la purge des notifications refusé: {erreur} — la purge sera réarmée \
             au redémarrage suivant"
        );
    }
}

/// Arme la chaîne des déclencheurs de liaisons de données auprès de Restate
/// (`runtime.sdd` Tasks « corrigé 2026-12-22 » : ex-`armer_interrogation` — ARMÉE
/// TOUJOURS après le démarrage de l'endpoint, quel que soit l'état des flux : les
/// liaisons de données existent sans flux). Best-effort : le refus est journalisé
/// (`tracing::warn!`, erreur miryad-core — jamais la charge utile) et n'empêche pas le
/// démarrage de l'app ; la chaîne est réarmée au redémarrage suivant, comme
/// `armer_dispatcher_purge`.
pub(crate) async fn armer_declencheurs(config: &WorkflowConfigApp, runtime: &WorkflowRuntime) {
    let miryad = config.miryad_config();
    if let Err(erreur) = miryad_core::triggers::start_triggers(&miryad, runtime.http()).await {
        tracing::warn!(
            "armement des déclencheurs refusé: {erreur} — les déclencheurs seront \
             réarmés au redémarrage suivant"
        );
    }
}

/// Enregistre le step `feeds_poll` de la crate au registre des kinds quand le service de
/// flux est posé (`../../feeds/mod.sdd` `Exposes` @`enregistrer_interrogation`) : sans lui
/// aucune entrée n'est jamais tirée — l'interrogation périodique passe par le DAG de la
/// liaison interne `feeds-poll`, dont le step est de ce kind. Séam `pub(crate)`
/// (jurisprudence `start_with`/`sous_agent_step`) : `start_runtime` le branche sur
/// `AppState::feeds` ; flux éteints (service absent) ⇒ AUCUN step, le kind reste libre.
///
/// # Errors
///
/// [`AppError::InternalError`] quand le registre refuse le kind (collision — bug
/// d'assemblage) : le démarrage du moteur échoue.
pub(crate) fn enregistrer_step_interrogation(
    registry: &mut StepRegistry,
    feeds: Option<miryad_core::feeds::FeedsService>,
) -> Result<(), AppError> {
    let Some(service) = feeds else {
        return Ok(());
    };
    match registry.register(miryad_core::feeds::FeedsPollStep::new(service)) {
        Ok(_) => Ok(()),
        Err(erreur) => Err(AppError::InternalError(format!(
            "enregistrement du step feeds_poll au registre impossible: {erreur}"
        ))),
    }
}

/// Les dépendances `SubagentDeps` du sous-agent de workflow : secrets par le résolveur de
/// l'app (`AppSecretResolver`, `../secrets.sdd`), registre de ressources vide (les modules
/// d'hôte ne sont pas montés dans cette tranche), hôte lymaille fourni (`sessions/mod.sdd`
/// `FR-1` — les rôles MCP des contextes `H_` d'un run sous-agent sont tranchés par sa
/// décision, sous le principal du déclencheur) et — `Must` « Recherche » de
/// `../embedding.sdd` — le service d'embedding monté par `../embedding.rs` : la mémoire et
/// l'outil `skill` du run se cherchent par le sens ; `None` (pas de `pgvector`) laisse le
/// comportement inchangé. Séam `pub(crate)` (jurisprudence
/// `start_with`/`sous_agent_step`) : le Scenario « les agents cherchent par le sens » de
/// `../embedding.sdd` l'inspecte sans exécuter de run.
pub(crate) fn sous_agent_deps(
    db: sea_orm::DatabaseConnection,
    host: Option<SharedHost>,
    embedding: Option<miryad_core::embedding::EmbeddingService>,
) -> SubagentDeps {
    SubagentDeps {
        db,
        secrets: Arc::new(crate::secrets::AppSecretResolver),
        registry: Arc::new(ResourceRegistry::new()),
        host,
        // Aucun client amont (`prometheus`, `loki`, `feeds`) : `Default` ne charge rien
        // (miryad-core 0.5.0, `src/lymaille/upstream.sdd` — runtime.sdd, montée 0.5.0).
        upstream: Arc::default(),
        embedding,
    }
}

/// Assemble le step `subagent` de miryad-core (kind `"subagent"`) avec un plafond d'application
/// EXPLICITE (`runtime.sdd` amendé 2026-11-12 — DEC-29 ; `dsd/app/sessions.md#FR-11`, `AC-8`) :
/// `with_max_secs_ceiling(ceiling)`, jamais le défaut implicite de la crate. Deps de production
/// : [`sous_agent_deps`] — secrets par le résolveur de l'app, registre vide, hôte lymaille fourni
/// et service d'embedding (`Must` « Recherche » de `../embedding.sdd` ; `None` = comportement
/// inchangé). Séam `pub(crate)`
/// (jurisprudence `start_with`/`assemble_registry`) : le plafond est observable par la
/// validation de `run` du step, sans cluster ; `start_runtime` le branche sur
/// `Config::subagent_max_secs`.
///
/// # Errors
///
/// [`AppError::InternalError`] citant `VNL-APP-SES-109` quand `ceiling` est hors de
/// `1..=LONG_CEILING_MAX_SECS` (le montage refuse, jamais de repli implicite).
pub(crate) fn sous_agent_step(
    db: sea_orm::DatabaseConnection,
    host: Option<SharedHost>,
    ceiling: u64,
    embedding: Option<miryad_core::embedding::EmbeddingService>,
) -> Result<SubagentStep, AppError> {
    SubagentStep::new(sous_agent_deps(db, host, embedding))
        .with_max_secs_ceiling(ceiling)
        .map_err(|e| {
            AppError::InternalError(format!(
                "VNL-APP-SES-109: plafond subagent refusé au montage: {e}"
            ))
        })
}

/// Cœur de la séquence contractuelle de `runtime.sdd` — séam `pub(crate)` (jurisprudence
/// `assemble_registry`/`open_with`) : hors cluster, `VnlK8sClient` n'est pas constructible
/// (convention anti-mock `lib/src/k8s.sdd`) et aucun test n'attend 30 s de backoff réels ; le
/// registre et le backoff viennent donc en paramètres. Les Scenario de `runtime.sdd` s'écrivent
/// contre cette fonction ; `start_runtime` n'ajoute que la construction du registre.
///
/// Délégué à [`start_avec_horloge`] avec un registre de tâches vide : la séquence est
/// inchangée (les huit appelants existants ne lient aucune [`PeriodicJob`]) ; le câblage de
/// l'horloge (passe « planification ») passe par [`start_avec_horloge`], consommé par
/// `start_runtime`.
// Consommé par les tests du crate (séam `start_with` de `runtime.sdd` : huit sites de test,
// `api/workflows.rs`, `mcp_domain.rs`) ; `start_runtime` passe par `start_avec_horloge`.
#[allow(dead_code)]
pub(crate) async fn start_with(
    cfg: WorkflowConfigApp,
    registry: StepRegistry,
    subagent_ceiling: Duration,
    retry_initial: Duration,
    retry_cap: Duration,
) -> Result<WorkflowRuntime, AppError> {
    start_avec_horloge(
        cfg,
        registry,
        subagent_ceiling,
        retry_initial,
        retry_cap,
        PeriodicJobs::default(),
    )
    .await
}

/// Même séquence que [`start_with`], plus la liaison du service `Periodic` de miryad-core à
/// l'endpoint avec le registre de tâches `jobs` (passe « planification »). Un registre vide
/// lie un `Periodic` sans tâche : toute clé y est orpheline et la chaîne s'arrête
/// (comportement miryad-core, journalisé).
pub(crate) async fn start_avec_horloge(
    cfg: WorkflowConfigApp,
    registry: StepRegistry,
    subagent_ceiling: Duration,
    retry_initial: Duration,
    retry_cap: Duration,
    jobs: PeriodicJobs,
) -> Result<WorkflowRuntime, AppError> {
    // 1 — valider AVANT tout (Must : une config invalide n'ouvre aucun port).
    let miryad = cfg.miryad_config();
    miryad.validate().map_err(|e| {
        AppError::InternalError(format!(
            "VNL-WF-002: configuration du moteur de workflow invalide: {e}"
        ))
    })?;
    // 2 — la politique `OwnerOnly` est posée ici, avant la moindre écoute (Must).
    poser_politique_proprietaire()?;
    // 3 — lier les services de miryad-core à l'endpoint. `StepDispatcher` reçoit le
    // registre des kinds et les options du plafond explicite : `recommended_options_for`
    // (amendement DEC-29) cale les bornes du handler `execute_long` sur `subagent_ceiling` —
    // LA MÊME valeur que `sous_agent_step` — et le service-Level 25 h couvre les kinds longs
    // de vanyline (shell) ; `DagInterpreter` reste aux options par défaut (`runtime.sdd`
    // `Handles` ne nomme que le dispatcher).
    let options = recommended_options_for(subagent_ceiling)
        .inactivity_timeout(ETAPE_LONGUE)
        .abort_timeout(ETAPE_LONGUE);
    let endpoint = Endpoint::builder()
        .bind(DagInterpreter)
        .bind(
            StepDispatcher::new(registry)
                .into_service_definition()
                .options(options),
        )
        .bind(Periodic::new(jobs))
        .build();
    // 4 — port interne seulement (jamais celui de l'API) : l'adresse vient de
    // `VNL_WORKFLOW_LISTEN`, le serveur tourne en tâche de fond jusqu'à l'arrêt du processus.
    let addr: SocketAddr = cfg.listen.parse().map_err(|e| {
        AppError::InternalError(format!(
            "VNL-WF-003: VNL_WORKFLOW_LISTEN « {} » non parseable: {e}",
            cfg.listen
        ))
    })?;
    let listener = TcpListener::bind(addr).await.map_err(|e| {
        AppError::InternalError(format!(
            "VNL-WF-004: bind de l'endpoint Restate sur {addr}: {e}"
        ))
    })?;
    tracing::info!("endpoint Restate du moteur de workflow à l'écoute sur {addr} (port interne)");
    tokio::spawn(
        HttpServer::new(endpoint).serve_with_cancel(listener, std::future::pending::<()>()),
    );
    let runtime = WorkflowRuntime {
        app: cfg,
        http: reqwest::Client::new(),
    };
    // 5 — enregistrement du déploiement (`force: true`, via `register_deployment`) ; un refus
    // est loggé et réessayé en arrière-plan, le démarrage de l'app aboutit quand même (Must).
    if let Err(e) = register_deployment(&miryad, &runtime.http).await {
        tracing::error!(
            "enregistrement du déploiement workflow refusé: {e} — réessai en arrière-plan (backoff, plafond {} s)",
            retry_cap.as_secs()
        );
        tokio::spawn(retry_enregistrement(
            runtime.app.clone(),
            runtime.http.clone(),
            retry_initial,
            retry_cap,
        ));
    } else {
        tracing::info!("déploiement workflow enregistré auprès de Restate (force: true)");
    }
    Ok(runtime)
}

/// Pose la `WorkflowPolicy` `OwnerOnly` en lecture et en écriture — chaque utilisateur ne voit que
/// ses définitions (le contrôle fin portée projet/sandbox vit dans les entités `db`).
///
/// La cellule de configuration de miryad-core est une `OnceLock` process-globale : dans ce
/// binaire, `runtime.rs` est le seul poseur, donc une collision signifie re-démarrage du
/// moteur ou Scenario parallèle — la première politique posée est la nôtre, le re-call est un
/// no-op vérifié. Une politique effectivement différente est une erreur de démarrage.
fn poser_politique_proprietaire() -> Result<(), AppError> {
    let politique = WorkflowPolicy {
        read: AccessPolicy::OwnerOnly,
        write: AccessPolicy::OwnerOnly,
    };
    match configure_policy(politique) {
        Ok(()) => Ok(()),
        Err(WorkflowError::PolicyAlreadySet) => {
            if <WorkflowDefinition as MiryadResource>::read_policy() == AccessPolicy::OwnerOnly
                && <WorkflowDefinition as MiryadResource>::write_policy() == AccessPolicy::OwnerOnly
            {
                tracing::debug!("politique workflow déjà OwnerOnly — re-call sans effet");
                Ok(())
            } else {
                Err(AppError::InternalError(
                    "VNL-WF-005: une politique d'accès workflow autre que OwnerOnly est déjà posée"
                        .to_string(),
                ))
            }
        }
        Err(e) => Err(AppError::InternalError(format!(
            "VNL-WF-005: pose de la politique workflow impossible: {e}"
        ))),
    }
}

/// Réessai d'enregistrement en arrière-plan : délais croissants (doublement) plafonnés à
/// `retry_cap` (`runtime.sdd` : 30 s en production), jusqu'au succès. Le message journalise
/// l'erreur miryad-core (code `MRD-WORKFLOW-*` inclus) — jamais la config des steps.
async fn retry_enregistrement(
    cfg: WorkflowConfigApp,
    http: reqwest::Client,
    initial: Duration,
    cap: Duration,
) {
    let miryad = cfg.miryad_config();
    let mut delai = initial;
    let mut tentatives: u64 = 0;
    loop {
        tokio::time::sleep(delai).await;
        tentatives = tentatives.saturating_add(1);
        match register_deployment(&miryad, &http).await {
            Ok(()) => {
                tracing::info!(
                    tentatives,
                    "déploiement workflow enregistré après {tentatives} réessai(s) en arrière-plan"
                );
                return;
            }
            Err(e) => {
                tracing::warn!(tentatives, "réessai d'enregistrement refusé: {e}");
                delai = delai.saturating_mul(2).min(cap);
            }
        }
    }
}
/// Fenêtre de rétention des runs terminés/échoués (`main.sdd`, purge quotidienne).
pub(crate) const RETENTION_RUNS_JOURS: i64 = 30;

/// Période de la purge des runs : une fois par jour.
pub(crate) const PERIODE_PURGE_RUNS: Duration = Duration::from_hours(24);

/// Démarre la purge quotidienne des runs (`workflow_runs::purge_older_than`) : une seule tâche
/// de fond, appelée par `main` uniquement quand le moteur est configuré. Le premier passage
/// a lieu IMMÉDIATEMENT au démarrage, puis un par période (décision 2026-10-18).
pub(crate) fn demarrer_purge_quotidienne(
    db: sea_orm::DatabaseConnection,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(boucle_purge(
        || async {
            tokio::time::sleep(PERIODE_PURGE_RUNS).await;
            true
        },
        move || {
            let db = db.clone();
            async move {
                crate::db::entities::workflow_runs::purge_older_than(&db, RETENTION_RUNS_JOURS)
                    .await
            }
        },
    ))
}

/// Boucle de purge (`main.sdd`, Scenario `purge_au_demarrage_puis_quotidienne`) : une purge
/// IMMÉDIATE, puis `attendre` rend `true` pour continuer, `false` pour arrêter ; une purge en
/// erreur est journalisée (`tracing::warn!`, `VNL-WF-007`) sans arrêter la tâche, un succès
/// l'est en `tracing::info!` (`VNL-WF-008`). Le pas de temps est injecté
/// (`attendre`) pour rester testable sans `sleep` réel.
pub(crate) async fn boucle_purge<Attente, AttenteFut, Purge, PurgeFut>(
    mut attendre: Attente,
    mut purger: Purge,
) where
    Attente: FnMut() -> AttenteFut,
    AttenteFut: std::future::Future<Output = bool>,
    Purge: FnMut() -> PurgeFut,
    PurgeFut: std::future::Future<Output = Result<u64, sea_orm::DbErr>>,
{
    loop {
        match purger().await {
            Ok(supprimes) => {
                tracing::info!(
                    "VNL-WF-008: purge quotidienne des runs terminée, {supprimes} run(s) supprimé(s)"
                );
            }
            Err(e) => {
                tracing::warn!("VNL-WF-007: purge quotidienne des runs échouée: {e}");
            }
        }
        if !attendre().await {
            break;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use miryad_core::resource::AccessPolicy;
    use miryad_core::resource::MiryadResource;
    use miryad_core::workflow::DagSteps;
    use miryad_core::workflow::MiryadWorkflowStep;
    use miryad_core::workflow::StepDefinition;
    use miryad_core::workflow::StepError;
    use miryad_core::workflow::WorkflowDefinition;
    use sea_orm::EntityTrait;
    use serde_json::Value;
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Duration;

    // ── Faux Restate (admin + ingress) — motif des faux serveurs du crate (port 0 + axum
    // en tâche, cf. `status.rs`) : `POST /deployments` capture le corps et refuse les
    // `refuse_first` premières tentatives (503) ; `POST /DagInterpreter/{clé}/run/send`
    // capture l'URI ET le corps (`RunInput` sérialisé — identité du déclencheur, alpha.21)
    // et rend le `202` observé de l'ingress.
    #[derive(Clone)]
    struct FakeRestate {
        refusals: Arc<AtomicUsize>,
        regs: Arc<Mutex<Vec<String>>>,
        accepted: Arc<AtomicBool>,
        sends: Arc<Mutex<Vec<String>>>,
        corps: Arc<Mutex<Vec<serde_json::Value>>>,
        /// Sends par chemin d'ingress (contrat Restate : un chemin = une clé ; le premier
        /// send d'un chemin est `Accepted`, les suivants `PreviouslyAccepted` — amendement
        /// #145, `trigger_keyed`).
        vuees: Arc<Mutex<HashMap<String, usize>>>,
    }

    async fn spawn_fake_restate(refuse_first: usize) -> (String, FakeRestate) {
        let fake = FakeRestate {
            refusals: Arc::new(AtomicUsize::new(refuse_first)),
            regs: Arc::new(Mutex::new(Vec::new())),
            accepted: Arc::new(AtomicBool::new(false)),
            sends: Arc::new(Mutex::new(Vec::new())),
            corps: Arc::new(Mutex::new(Vec::new())),
            vuees: Arc::new(Mutex::new(HashMap::new())),
        };
        let (regs, refusals, accepted, sends, corps, vuees) = (
            fake.regs.clone(),
            fake.refusals.clone(),
            fake.accepted.clone(),
            fake.sends.clone(),
            fake.corps.clone(),
            fake.vuees.clone(),
        );
        let app = axum::Router::new()
            .route(
                "/deployments",
                axum::routing::post(move |body: String| {
                    let (regs, refusals, accepted) =
                        (regs.clone(), refusals.clone(), accepted.clone());
                    async move {
                        regs.lock().unwrap().push(body);
                        let left = refusals
                            .try_update(Ordering::SeqCst, Ordering::SeqCst, |v| {
                                Some(v.saturating_sub(1))
                            })
                            .unwrap();
                        if left > 0 {
                            return (
                                axum::http::StatusCode::SERVICE_UNAVAILABLE,
                                r#"{"message":"restate not ready"}"#.to_string(),
                            );
                        }
                        accepted.store(true, Ordering::SeqCst);
                        (
                            axum::http::StatusCode::OK,
                            r#"{"deploymentId":"dp_fake"}"#.to_string(),
                        )
                    }
                }),
            )
            .route(
                "/DagInterpreter/{key}/run/send",
                axum::routing::post(move |uri: axum::extract::OriginalUri, body: String| {
                    let (sends, corps, vuees) = (sends.clone(), corps.clone(), vuees.clone());
                    async move {
                        let chemin = uri.path().to_string();
                        sends.lock().unwrap().push(chemin.clone());
                        let valeur: serde_json::Value =
                            serde_json::from_str(&body).unwrap_or(serde_json::Value::String(body));
                        corps.lock().unwrap().push(valeur);
                        // Contrat Restate (mesuré 1.8.1) : un chemin = une clé ; un send
                        // rejoué sur un chemin déjà émis répond `PreviouslyAccepted`.
                        let mut vuees = vuees.lock().unwrap();
                        let vus = vuees.entry(chemin.clone()).or_insert(0);
                        *vus = vus.saturating_add(1);
                        let statut = if *vus == 1 {
                            "Accepted"
                        } else {
                            "PreviouslyAccepted"
                        };
                        (
                            axum::http::StatusCode::ACCEPTED,
                            format!(r#"{{"invocationId":"inv_fake_1","status":"{statut}"}}"#),
                        )
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (format!("http://{addr}"), fake)
    }

    /// Port libre : lié puis relâché (motif `status.rs`/miryad-core) — ni écouteurs avant
    /// le démarrage, ni faux positif ensuite.
    fn port_libre() -> u16 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        port
    }

    /// Connexion TCP réelle : `true` si quelqu'un écoute sur le port.
    fn port_ouvert(port: u16) -> bool {
        std::net::TcpStream::connect_timeout(
            &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
            Duration::from_millis(500),
        )
        .is_ok()
    }

    /// Config de démarrage pointant admin et ingress sur le faux Restate, endpoint sur
    /// `127.0.0.1:{port}`.
    fn cfg_demarrage(base: &str, port: u16) -> WorkflowConfigApp {
        WorkflowConfigApp {
            admin_url: base.to_string(),
            ingress_url: base.to_string(),
            deployment_url: "http://vanyline.media-station.svc:9410".to_string(),
            listen: format!("127.0.0.1:{port}"),
        }
    }

    /// Backoff de test : millisecondes, aucun test n'attend les 30 s de production.
    const BACKOFF_TEST: (Duration, Duration) =
        (Duration::from_millis(20), Duration::from_millis(50));

    /// Plafond sous-agent de test : la valeur par défaut de production
    /// (`Config::subagent_max_secs`, `config.sdd`), jamais laissée implicite.
    const CEILING_TEST: Duration = Duration::from_mins(45);

    /// Sonde de registre : un kind factice — `build_registry` exige un `StepEnv` avec un
    /// `VnlK8sClient` non constructible hors cluster (convention anti-mock `lib/src/k8s.sdd`,
    /// même jurisprudence que `assemble_registry` de `steps/mod.rs`).
    struct Sonde(&'static str);
    #[async_trait]
    impl MiryadWorkflowStep for Sonde {
        fn kind(&self) -> &'static str {
            self.0
        }
        async fn run(
            &self,
            _run: &miryad_core::workflow::RunInfo,
            _config: Value,
            _inputs: HashMap<String, Value>,
        ) -> Result<Value, StepError> {
            Ok(Value::Null)
        }
    }

    fn registre_sonde() -> StepRegistry {
        let mut reg = StepRegistry::new();
        reg.register(Sonde("sonde")).unwrap();
        reg
    }

    /// `Config` complet pour les Scenario `from_config` (mêmes conventions que
    /// `full_config` de `config.rs`), moteur éteint par défaut.
    fn config_base() -> Config {
        Config {
            oidc_issuer_url: "https://issuer.example.com".to_string(),
            oidc_client_id: "client-id".to_string(),
            oidc_client_secret: "client-secret".to_string(),
            oidc_redirect_url: "https://app.example.com/auth/callback".to_string(),
            oidc_scopes: vec!["openid".to_string()],
            oidc_ca_cert: None,
            oidc_connect_timeout: Duration::from_secs(5),
            oidc_timeout: Duration::from_secs(15),
            cookie_secret: "0".repeat(64),
            database_url: "postgres://localhost/test".to_string(),
            listen_addr: "0.0.0.0:8080".to_string(),
            static_dir: "./static".to_string(),
            k8s_namespace: Some("media-station".to_string()),
            application_name: Some("vanyline".to_string()),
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

    fn config_moteur() -> Config {
        let mut c = config_base();
        c.restate_admin_url = Some("http://restate-admin:9070".to_string());
        c.restate_ingress_url = Some("http://restate-ingress:8080".to_string());
        c
    }

    // ── Scenario: demarrage_complet ───────────────────────────────────────────
    // Config valide + faux Restate : l'endpoint écoute sur `VNL_WORKFLOW_LISTEN`
    // (connexion TCP réelle), la politique est posée, le déploiement est enregistré avec
    // `force: true` (première tentative attendue au retour de `start_with`).
    #[tokio::test]
    async fn demarrage_complet() {
        let (base, fake) = spawn_fake_restate(0).await;
        let port = port_libre();
        let runtime = start_with(
            cfg_demarrage(&base, port),
            registre_sonde(),
            CEILING_TEST,
            BACKOFF_TEST.0,
            BACKOFF_TEST.1,
        )
        .await
        .expect("une config valide doit démarrer le moteur");

        assert!(
            port_ouvert(port),
            "l'endpoint doit écouter sur l'adresse demandée 127.0.0.1:{port}"
        );
        let regs = fake.regs.lock().unwrap();
        assert_eq!(
            regs.len(),
            1,
            "la première tentative d'enregistrement est attendue au démarrage"
        );
        assert!(
            regs[0].contains(r#""force":true"#)
                && regs[0].contains("http://vanyline.media-station.svc:9410"),
            "le POST /deployments porte l'uri et force:true : {}",
            regs[0]
        );
        drop(regs);
        assert_eq!(
            <WorkflowDefinition as MiryadResource>::read_policy(),
            AccessPolicy::OwnerOnly,
            "la politique de lecture est posée avant le moindre trafic"
        );
        assert_eq!(
            <WorkflowDefinition as MiryadResource>::write_policy(),
            AccessPolicy::OwnerOnly,
            "la politique d'écriture est posée avant le moindre trafic"
        );
        assert_eq!(
            runtime.admin_url(),
            base,
            "l'URL d'admin est exposée (status.sdd)"
        );
        assert_eq!(runtime.ingress_url(), base, "l'URL d'ingress est exposée");
    }

    // ── Câblage « planification » (`runtime.sdd` Tasks, passe 2026-12-17) ─────
    // `start_avec_horloge` lie le service `Periodic` de miryad-core au registre de tâches :
    // le moteur démarre (endpoint écoute, déploiement enregistré) — test de FUMÉE du séam
    // neuf (pas un Scenario de spec). Le registre vide lie un `Periodic` sans
    // tâche (toute clé y est orpheline — comportement miryad-core journalisé).
    #[tokio::test]
    async fn demarrage_avec_horloge_lie_periodic() {
        let (base, fake) = spawn_fake_restate(0).await;
        let port = port_libre();
        let runtime = start_avec_horloge(
            cfg_demarrage(&base, port),
            registre_sonde(),
            CEILING_TEST,
            BACKOFF_TEST.0,
            BACKOFF_TEST.1,
            PeriodicJobs::default(),
        )
        .await
        .expect("l'endpoint avec horloge démarre");

        assert!(
            port_ouvert(port),
            "l'endpoint doit écouter sur l'adresse demandée 127.0.0.1:{port}"
        );
        assert_eq!(fake.regs.lock().unwrap().len(), 1);
        assert_eq!(runtime.admin_url(), base);
    }

    // ── Scenario: config_invalide ─────────────────────────────────────────────
    // `VNL_RESTATE_ADMIN_URL` non absolue : erreur de configuration, AUCUN port ouvert
    // (prouvé par l'absence d'écoute sur le port d'endpoint demandé).
    #[tokio::test]
    async fn config_invalide() {
        let port = port_libre();
        let cfg = WorkflowConfigApp {
            admin_url: "pas-une-url".to_string(),
            ingress_url: "http://restate-ingress:8080".to_string(),
            deployment_url: "http://vanyline.media-station.svc:9410".to_string(),
            listen: format!("127.0.0.1:{port}"),
        };
        let res = start_with(
            cfg,
            registre_sonde(),
            CEILING_TEST,
            BACKOFF_TEST.0,
            BACKOFF_TEST.1,
        )
        .await;
        let Err(err) = res else {
            panic!("une config invalide ne doit jamais démarrer le moteur");
        };
        let rendu = err.to_string();
        assert!(
            rendu.contains("MRD-WORKFLOW-007") && rendu.contains("admin_url"),
            "l'erreur nomme le champ fautif et son code : {rendu}"
        );
        assert!(
            !port_ouvert(port),
            "aucun port ouvert sur l'adresse demandée {port}"
        );
    }

    // ── Scenario: enregistrement_reessaye ─────────────────────────────────────
    // Un Restate qui refuse l'enregistrement puis l'accepte : l'app est démarrée
    // (start rend Ok, l'endpoint écoute), l'enregistrement est réessayé en arrière-plan
    // jusqu'au succès (backoff injecté, pas de 30 s réels).
    #[tokio::test]
    async fn enregistrement_reessaye() {
        let (base, fake) = spawn_fake_restate(2).await;
        let port = port_libre();
        let _runtime = tokio::time::timeout(
            Duration::from_secs(5),
            start_with(
                cfg_demarrage(&base, port),
                registre_sonde(),
                CEILING_TEST,
                BACKOFF_TEST.0,
                BACKOFF_TEST.1,
            ),
        )
        .await
        .expect("le démarrage n'attend pas le succès de l'enregistrement")
        .expect("un refus d'enregistrement ne fait pas échouer le démarrage");

        assert!(
            port_ouvert(port),
            "l'app est démarrée : l'endpoint écoute malgré le refus"
        );
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if fake.accepted.load(Ordering::SeqCst) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("l'enregistrement est réessayé en arrière-plan jusqu'au succès");
        let regs = fake.regs.lock().unwrap();
        assert_eq!(
            regs.len(),
            3,
            "deux tentatives refusées puis la troisième acceptée"
        );
        assert!(
            regs.iter().all(|corps| corps.contains(r#""force":true"#)),
            "chaque tentative réenregistre avec force:true : {regs:?}"
        );
    }

    // ── Scenario: politique_proprietaire_seul ─────────────────────────────────
    // Tranche au niveau politique (le contrôle fin des deux utilisateurs exige la base
    /// `miryad_workflow_definitions` derrière `rest::core` — verrouillé par les tests
    // miryad-core `tests/workflow_policy.rs`, signalé au rapport) : après démarrage, la
    // politique effective de la ressource est `OwnerOnly` en lecture et en écriture et
    // l'owner_column est déclarée — c'est ce couple qui rend une définition invisible au
    // second utilisateur (liste et lecture).
    #[tokio::test]
    async fn politique_proprietaire_seul() {
        let (base, _fake) = spawn_fake_restate(0).await;
        let port = port_libre();
        start_with(
            cfg_demarrage(&base, port),
            registre_sonde(),
            CEILING_TEST,
            BACKOFF_TEST.0,
            BACKOFF_TEST.1,
        )
        .await
        .expect("démarrage avec la politique posée");
        assert_eq!(
            <WorkflowDefinition as MiryadResource>::read_policy(),
            AccessPolicy::OwnerOnly
        );
        assert_eq!(
            <WorkflowDefinition as MiryadResource>::write_policy(),
            AccessPolicy::OwnerOnly
        );
        assert!(
            <WorkflowDefinition as MiryadResource>::owner_column().is_some(),
            "OwnerOnly sans owner_column est une déclaration invalide (miryad-core resource.rs)"
        );
    }

    // ── Scenario: moteur_non_configure (mod.sdd, volet W3) ───────────────────
    // REVU 2026-10-14 (FAIL-FAST) : l'extinction silencieuse `Ok(None)` ne couvre plus
    // que l'absence totale de variables ; les cas partiel/vide sont des `Err` portés par
    // `config_partielle_fail_fast`. `main.rs` n'appelle alors jamais `start_runtime`,
    // aucun port d'endpoint Restate n'est ouvert.
    #[test]
    fn moteur_non_configure() {
        assert!(
            matches!(WorkflowConfigApp::from_config(&config_base()), Ok(None)),
            "aucune variable moteur ⇒ Ok(None) silencieux"
        );
    }

    // ── Scenario: aucune_variable_silence_voulu ───────────────────────────────
    // Décidé 2026-10-14 : AUCUNE variable `VNL_RESTATE_*` posée ⇒ `Ok(None)` SILENCIEUX —
    // déploiement sans moteur de workflow, voulu tel quel (plus de warn).
    #[test]
    fn aucune_variable_silence_voulu() {
        assert!(
            matches!(WorkflowConfigApp::from_config(&config_base()), Ok(None)),
            "aucune variable posée ⇒ Ok(None)"
        );
    }

    // ── Scenario: config_partielle_fail_fast ─────────────────────────────────
    // Décidé 2026-10-14 (FAIL-FAST remplace warn+moteur éteint de W3) : une ou deux des
    // URL posées (ou posées vides) ⇒ `Err` (rendu `VNL-WF-001` + exit(1) par `main.rs`),
    // jamais un `Ok(None)` silencieux. L'erreur porte le code miryad-core `MRD-WORKFLOW-007`
    // (variante `InvalidConfig`, même famille que `VNL-WF-002`).
    #[test]
    fn config_partielle_fail_fast() {
        let mut admin_seule = config_base();
        admin_seule.restate_admin_url = Some("http://restate-admin:9070".to_string());
        let err = WorkflowConfigApp::from_config(&admin_seule)
            .expect_err("admin seule ⇒ fail-fast, jamais Ok(None)");
        assert!(
            err.to_string().contains("MRD-WORKFLOW-007"),
            "la cause MRD-WORKFLOW-007 est imbriquée : {err}"
        );

        let mut ingress_seule = config_base();
        ingress_seule.restate_ingress_url = Some("http://restate-ingress:8080".to_string());
        assert!(
            WorkflowConfigApp::from_config(&ingress_seule).is_err(),
            "ingress seule ⇒ fail-fast"
        );

        let mut vide = config_base();
        vide.restate_admin_url = Some(String::new());
        vide.restate_ingress_url = Some("http://restate-ingress:8080".to_string());
        assert!(
            WorkflowConfigApp::from_config(&vide).is_err(),
            "URL posée vide avec les autres posées ⇒ fail-fast (jamais de silence)"
        );
    }

    // ── Scenario: deployment_non_derable_fail_fast ───────────────────────────
    // URL posées mais nom d'Application (ou namespace) absent/vide ⇒ deployment URL non
    // dérivable : fail-fast aussi (2026-10-14, plus de warn + moteur éteint).
    #[test]
    fn deployment_non_derable_fail_fast() {
        let mut nom_vide = config_moteur();
        nom_vide.application_name = Some(String::new());
        let err = WorkflowConfigApp::from_config(&nom_vide)
            .expect_err("nom d'application vide ⇒ deployment non dérivable ⇒ Err");
        assert!(
            err.to_string().contains("MRD-WORKFLOW-007"),
            "la cause MRD-WORKFLOW-007 est imbriquée : {err}"
        );

        let mut sans_namespace = config_moteur();
        sans_namespace.k8s_namespace = None;
        assert!(
            WorkflowConfigApp::from_config(&sans_namespace).is_err(),
            "namespace absent ⇒ deployment non dérivable ⇒ Err"
        );
    }

    // Appoint `Exposes` : la deployment URL défaut est dérivée du nom de l'Application
    // (forme du déploiement existant, deploy/web/configmap.yaml :
    // `http://{app}.{ns}.svc:{port}`), l'explicite prime, l'in dérivable est un fail-fast
    // (revu 2026-10-14 : plus de None).
    #[test]
    fn deploiement_derivee_du_nom_application() {
        let cfg = WorkflowConfigApp::from_config(&config_moteur())
            .expect("config valide")
            .expect("moteur configuré");
        assert_eq!(
            cfg.deployment_url, "http://vanyline.media-station.svc:9080",
            "dérivée : http://{{application_name}}.{{namespace}}.svc:{{port de VNL_WORKFLOW_LISTEN}}"
        );
        assert_eq!(cfg.listen, "0.0.0.0:9080");
        assert_eq!(cfg.admin_url, "http://restate-admin:9070");
        assert_eq!(cfg.ingress_url, "http://restate-ingress:8080");

        let mut explicite = config_moteur();
        explicite.workflow_deployment_url = Some("http://app.interne:9410".to_string());
        assert_eq!(
            WorkflowConfigApp::from_config(&explicite)
                .expect("config valide")
                .expect("moteur configuré")
                .deployment_url,
            "http://app.interne:9410",
            "VNL_WORKFLOW_DEPLOYMENT_URL posée prime le défaut"
        );

        let mut sans_nom = config_moteur();
        sans_nom.application_name = None;
        assert!(
            WorkflowConfigApp::from_config(&sans_nom).is_err(),
            "sans nom d'Application, défaut impossible à dériver ⇒ fail-fast (2026-10-14)"
        );
    }

    // Appoint `Exposes` : `trigger(dag, subject, workflow, project)` délègue à
    // `trigger_run_named_with_context` — POST /DagInterpreter/{run_key}/run/send sur
    // l'ingress, `invocationId` lu dans le corps ; le corps capturé porte `trigger` = le
    // sujet, `workflow` = le nom nu de la définition (le nom nu est calculé par les
    // appelants — cf. `api/workflows.rs`) ET `context` = `{"project": …}` (tâche #148,
    // miryad-core 0.7.0 : la charge utile de `workflow.run.finished` porte `context.project`).
    #[tokio::test]
    async fn trigger_delegue_trigger_run() {
        let (base, fake) = spawn_fake_restate(0).await;
        let port = port_libre();
        let runtime = start_with(
            cfg_demarrage(&base, port),
            registre_sonde(),
            CEILING_TEST,
            BACKOFF_TEST.0,
            BACKOFF_TEST.1,
        )
        .await
        .expect("moteur démarré");
        let dag = DagSteps(vec![StepDefinition {
            id: "a".to_string(),
            depends_on: vec![],
            kind: "sonde".to_string(),
            config: serde_json::json!({}),
            when: None,
            run_if_skipped: false,
            exports: std::collections::BTreeMap::new(),
            on_failure: miryad_core::workflow::OnFailure::Fail,
        }]);

        let anse = runtime
            .trigger(&dag, "alice", "ci", "demo")
            .await
            .expect("le 202 rend un RunHandle");
        assert_eq!(
            anse.invocation_id, "inv_fake_1",
            "invocationId lu dans le corps"
        );
        let sends = fake.sends.lock().unwrap();
        assert_eq!(
            sends.as_slice(),
            [format!("/DagInterpreter/{}/run/send", anse.run_key)],
            "la cible est l'ingress, suffixe /send, clé de run dans l'URI"
        );
        drop(sends);
        let corps = fake.corps.lock().unwrap();
        assert_eq!(corps.len(), 1, "un seul POST capturé");
        assert_eq!(
            corps[0]["trigger"],
            serde_json::json!("alice"),
            "le corps porte `trigger` = le sujet de l'utilisateur qui lance"
        );
        assert_eq!(
            corps[0]["workflow"],
            serde_json::json!("ci"),
            "le corps porte `workflow` = le nom nu de la définition"
        );
        assert_eq!(
            corps[0]["vars"],
            serde_json::json!({}),
            "vars objet vide au déclenchement de l'app"
        );
        assert_eq!(
            corps[0]["context"],
            serde_json::json!({"project": "demo"}),
            "le corps porte `context` = {{\"project\": …}} (tâche #148 : la charge utile de \
             workflow.run.finished porte context.project)"
        );
    }

    // ── Tâche #145 (`runtime.sdd` Tasks, miryad-core 0.7.0) : `trigger_keyed` ──
    // La `run_key` DONNÉE voyage dans le chemin de la requête (jamais régénérée), le
    // `subject` est porté par `trigger` et le projet par le `context` dans le corps, les
    // `vars` de la liaison sont transmises telles quelles, et un send rejoué sur la même
    // clé (faux ingress : `PreviouslyAccepted`) rend `already_accepted` vrai. `trigger`
    // (au-dessus) conserve sa clé aléatoire.
    #[tokio::test]
    async fn trigger_keyed_cle_donnee_chemin_corps_et_rejouage() {
        let (base, fake) = spawn_fake_restate(0).await;
        let port = port_libre();
        let runtime = start_with(
            cfg_demarrage(&base, port),
            registre_sonde(),
            CEILING_TEST,
            BACKOFF_TEST.0,
            BACKOFF_TEST.1,
        )
        .await
        .expect("moteur démarré");
        let dag = DagSteps(vec![StepDefinition {
            id: "a".to_string(),
            depends_on: vec![],
            kind: "sonde".to_string(),
            config: serde_json::json!({}),
            when: None,
            run_if_skipped: false,
            exports: std::collections::BTreeMap::new(),
            on_failure: miryad_core::workflow::OnFailure::Fail,
        }]);
        let vars: serde_json::Map<String, serde_json::Value> =
            serde_json::json!({"sandbox": "web"})
                .as_object()
                .expect("objet JSON")
                .clone();
        let cle = "trg-s7-42";

        // Premier tir : clé donnée, run nouveau.
        let run = runtime
            .trigger_keyed(&dag, "alice", "ci", "demo", &vars, cle)
            .await
            .expect("le 202 rend un KeyedRun");
        assert!(
            !run.already_accepted,
            "un premier tir sous cette clé n'est pas un rejouage : {run:?}"
        );
        assert_eq!(
            run.handle.run_key, cle,
            "la clé rendue est la clé DONNÉE, jamais régénérée"
        );
        assert_eq!(run.handle.invocation_id, "inv_fake_1");

        // Rejouage de la même clé : le faux ingress répond `PreviouslyAccepted`.
        let rejoue = runtime
            .trigger_keyed(&dag, "alice", "ci", "demo", &vars, cle)
            .await
            .expect("le rejouage sous la même clé répond aussi 202");
        assert!(
            rejoue.already_accepted,
            "PreviouslyAccepted rend already_accepted vrai : {rejoue:?}"
        );

        // Le chemin de la requête porte la clé donnée — deux fois la même.
        let sends = fake.sends.lock().unwrap();
        assert_eq!(
            sends.as_slice(),
            vec![format!("/DagInterpreter/{cle}/run/send"); 2].as_slice(),
            "le chemin porte la clé donnée (jamais régénérée) sur chaque tir"
        );
        drop(sends);
        let corps = fake.corps.lock().unwrap();
        assert_eq!(corps.len(), 2, "deux POST capturés");
        for (indice, capture) in corps.iter().enumerate() {
            assert_eq!(
                capture["trigger"],
                serde_json::json!("alice"),
                "le corps porte `trigger` = le sujet (POST {indice})"
            );
            assert_eq!(
                capture["workflow"],
                serde_json::json!("ci"),
                "le corps porte `workflow` = le nom nu (POST {indice})"
            );
            assert_eq!(
                capture["vars"],
                serde_json::json!({"sandbox": "web"}),
                "le corps porte les `vars` de la liaison telles quelles (POST {indice})"
            );
            assert_eq!(
                capture["context"],
                serde_json::json!({"project": "demo"}),
                "le corps porte `context` = {{\"project\": …}} (POST {indice})"
            );
        }
    }

    // ── Scenario: plafond_sous_agent (runtime.sdd amendé 2026-11-12 — DEC-29 ;
    // `dsd/app/sessions.md#FR-11`, `AC-8`) ──────────────────────────────────────
    // Le step `subagent` est monté au registre avec un plafond d'application EXPLICITE
    // valant `Config::subagent_max_secs` (défaut 2700), jamais le défaut implicite de
    // miryad-core : un `max_secs` au-dessus du plafond est refusé dès la validation de la
    // config (étape 1 du step, avant tout accès) ; un sous-agent de 40 min (`AC-8`) n'est
    // jamais coupé par le plafond. `start_runtime` branche ce séam sur la config.
    #[tokio::test]
    async fn plafond_sous_agent_explicite() {
        let db = crate::db::test_support::real_db().await;
        let step = sous_agent_step(db, None, 2700, None).expect("un plafond de 2700 s est accepté");
        let run = miryad_core::workflow::RunInfo {
            run_key: "vanyline:plafond".to_string(),
            step_id: "sous-agent".to_string(),
            depth: 0,
            vars: serde_json::json!({}),
            trigger: None,
        };
        let err = step
            .run(
                &run,
                serde_json::json!({"agent": "G_test", "task": "t", "max_secs": 2701}),
                HashMap::new(),
            )
            .await
            .expect_err("un max_secs au-dessus du plafond doit être refusé");
        assert!(
            err.message.contains("max_secs hors de 1..=2700"),
            "le plafond appliqué doit être celui configuré, jamais le défaut implicite : {}",
            err.message
        );
        // `AC-8` : 40 min (2400 s) passent la validation — l'échec vient APRÈS le plafond
        // (aucune identité de déclenchement sur ce run de sonde), preuve qu'aucune coupe
        // n'a eu lieu sur la durée demandée.
        let err = step
            .run(
                &run,
                serde_json::json!({"agent": "G_test", "task": "t", "max_secs": 2400}),
                HashMap::new(),
            )
            .await
            .expect_err("le run de sonde échoue faute d'identité de déclenchement");
        assert!(
            !err.message.contains("max_secs"),
            "un step de 40 min ne doit pas être coupé par le plafond : {}",
            err.message
        );
    }

    /// Un plafond hors de la plage acceptée (`VNL_SUBAGENT_MAX_SECS=0` par exemple) est un
    /// refus AU MONTAGE citant `VNL-APP-SES-109`, jamais un repli implicite sur le défaut
    /// de miryad-core (`config.sdd` : le parse n'est pas fatal, c'est le montage qui tranche).
    #[tokio::test]
    async fn plafond_sous_agent_hors_plage_refuse_au_montage() {
        let db = crate::db::test_support::real_db().await;
        let Err(err) = sous_agent_step(db, None, 0, None) else {
            panic!("un plafond de 0 s doit être refusé au montage");
        };
        assert!(
            err.to_string().contains("VNL-APP-SES-109"),
            "l'identifiant de montage doit être porté : {err}"
        );
    }

    /// Tampon d'écriture partagé : capture la sortie du subscriber de test.
    #[derive(Clone, Default)]
    struct Tampon(Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Tampon {
        fn write(&mut self, octets: &[u8]) -> std::io::Result<usize> {
            self.0
                .lock()
                .expect("tampon non empoisonné")
                .extend_from_slice(octets);
            Ok(octets.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// Scenario: `purge_au_demarrage_puis_quotidienne` (`main.sdd`) — la première purge
    /// précède TOUTE attente (passage immédiat au démarrage), puis une purge par attente
    /// acquittée ; un échec est journalisé `VNL-WF-007` sans arrêter la tâche, un succès
    /// `VNL-WF-008` avec le nombre de lignes supprimées ; la tâche s'arrête quand l'attente
    /// rend `false`. Aucune attente réelle (pas de `sleep`).
    #[tokio::test]
    async fn purge_au_demarrage_puis_quotidienne() {
        let tampon = Tampon::default();
        let sortie = tampon.clone();
        let abonne = tracing_subscriber::fmt()
            .with_writer(move || sortie.clone())
            .with_ansi(false)
            .with_max_level(tracing::Level::INFO)
            .finish();
        let _garde = tracing::subscriber::set_default(abonne);

        let journal = Arc::new(std::sync::Mutex::new(Vec::<&'static str>::new()));
        let attentes = Arc::new(AtomicUsize::new(0));
        let purges = Arc::new(AtomicUsize::new(0));
        let (j_attente, a) = (journal.clone(), attentes.clone());
        let (j_purge, p) = (journal.clone(), purges.clone());
        boucle_purge(
            move || {
                let (j, a) = (j_attente.clone(), a.clone());
                async move {
                    j.lock().expect("journal").push("attente");
                    a.fetch_add(1, Ordering::SeqCst) < 1
                }
            },
            move || {
                let (j, n) = (j_purge.clone(), p.fetch_add(1, Ordering::SeqCst));
                async move {
                    j.lock().expect("journal").push("purge");
                    if n == 0 {
                        Err(sea_orm::DbErr::Custom("base indisponible".to_string()))
                    } else {
                        Ok(3)
                    }
                }
            },
        )
        .await;

        assert_eq!(
            journal.lock().expect("journal").as_slice(),
            ["purge", "attente", "purge", "attente"],
            "purge immédiate au démarrage, puis une purge par attente acquittée"
        );
        assert_eq!(
            purges.load(Ordering::SeqCst),
            2,
            "l'erreur de la première purge n'arrête pas la tâche"
        );
        let logs = String::from_utf8(tampon.0.lock().expect("tampon").clone()).expect("logs UTF-8");
        assert!(
            logs.contains("VNL-WF-007"),
            "échec journalisé avec VNL-WF-007 : {logs}"
        );
        assert!(
            logs.contains("VNL-WF-008") && logs.contains("3 run(s) supprimé(s)"),
            "succès journalisé avec VNL-WF-008 et le nombre de lignes : {logs}"
        );
    }

    // ── Lot 46 (`dsd/app/workflows.md#DEC-5`, 2026-12-22) ──
    // La planification durable de workflows est RETIRÉE du câblage : les tirs de
    // liaisons passent par les déclencheurs de miryad-core (`triggers`) et le
    // `VanylineLauncher` (`./launcher.sdd`). `events` et `notifications` restent pris
    // (preuve en boîte noire par le registre miryad-core : un préfixe déjà pris refuse une
    // seconde tâche, `MRD-WORKFLOW-007` « prefix already registered »).

    /// `AppState` sans moteur : les tâches périodiques le portent — la base est dans
    /// `state.auth.db`.
    fn etat_sans_moteur(db: sea_orm::DatabaseConnection) -> AppState {
        AppState {
            config: config_base(),
            cookie_key: cookie::Key::from(&[0u8; 64]),
            k8s: Arc::new(tokio::sync::Mutex::new(None)),
            auth: crate::auth::test_support::test_auth_state_with_db(db),
            shared_sandbox_state: crate::ws::sandbox_state::SharedState::new(),
            workflow: None,
            feeds: None,
            widgets: crate::widgets::runtime::WidgetRuntime::pour_tests(),
        }
    }

    /// Tâche factice au préfixe « vnl-wf » — témoin de la planification durable
    /// RETIRÉE (lot 46, `dsd/app/workflows.md#DEC-5`) : si `enregistrer_taches_horloge`
    /// enregistrait encore une `ScheduleJob` sous ce préfixe, cette inscription serait
    /// refusée par le registre miryad-core ; son succès prouve que le préfixe est LIBRE.
    struct TacheVnlWf;
    #[async_trait]
    impl miryad_core::workflow::PeriodicJob for TacheVnlWf {
        fn prefix(&self) -> &'static str {
            "vnl-wf"
        }
        async fn interval(
            &self,
            _key: &str,
        ) -> Result<Option<Duration>, miryad_core::workflow::periodic::JobUnavailable> {
            Ok(None)
        }
        async fn tick(
            &self,
            _key: &str,
            _due_ms: i64,
        ) -> Result<(), miryad_core::workflow::periodic::JobUnavailable> {
            Ok(())
        }
    }

    // Préfixes de l'horloge : les TROIS tâches du moteur s'enregistrent — dispatcher
    // d'événements (`events`), purge des notifications (`notifications`) et déclencheurs
    // (`triggers`) — sous des préfixes distincts, et le préfixe « vnl-wf » de l'ancienne
    // planification durable (retirée, lot 46 — `dsd/app/workflows.md#DEC-5`) est LIBRE.
    // Y compris flux éteints (`feeds: None`) : les liaisons de données existent sans
    // flux (écart E2 du lot 45 — la tâche n'est plus conditionnée aux flux).
    #[tokio::test]
    async fn taches_horloge_events_notifications_triggers_pris() {
        let db = crate::db::test_support::real_db().await;
        let etat = etat_sans_moteur(db.clone()); // feeds: None
        let mut jobs = PeriodicJobs::default();
        enregistrer_taches_horloge(&mut jobs, &etat).expect(
            "les trois tâches s'enregistrent : préfixes distincts \
             (events, notifications, triggers)",
        );

        // Les trois préfixes sont pris : une seconde tâche du même préfixe est refusée par
        // le registre miryad-core.
        let refus: miryad_core::workflow::WorkflowError = jobs
            .register(Arc::new(miryad_core::events::EventsDispatcher::new(
                db.clone(),
            )))
            .expect_err("le préfixe « events » doit déjà être pris par le dispatcher");
        assert!(
            refus.to_string().contains("already registered"),
            "refus de préfixe en double attendu : {refus}"
        );
        let purge =
            crate::notifications::demarrer_purge(db.clone()).expect("le job de purge se construit");
        let refus = jobs
            .register(Arc::new(purge))
            .expect_err("le préfixe « notifications » doit déjà être pris par la purge");
        assert!(
            refus.to_string().contains("already registered"),
            "refus de préfixe en double attendu : {refus}"
        );
        let refus = jobs
            .register(Arc::new(miryad_core::triggers::TriggersJob::new(
                db.clone(),
            )))
            .expect_err("le préfixe « triggers » doit déjà être pris par TriggersJob");
        assert!(
            refus.to_string().contains("already registered"),
            "refus de préfixe en double attendu : {refus}"
        );

        // « vnl-wf » LIBRE : aucune planification durable n'est enregistrée (lot 46).
        jobs.register(Arc::new(TacheVnlWf))
            .expect("le préfixe « vnl-wf » doit être libre — planification retirée");
    }

    // Échec d'armement journalisé, non fatal (lot 25) : le faux Restate de ce module ne
    // sert PAS `/Periodic/{clé}/start/send` — chaque armement est refusé
    // (`MRD-WORKFLOW-002`, 404 hors 2xx) ; le refus est journalisé (chaîne réarmée au
    // redémarrage suivant). Appelé au séam : le câblage complet (`brancher_planification`,
    // armements TOUJOURS tentés, y compris flux éteints) est prouvé par
    // `lanceur_posé_tient_etat_avec_moteur` — la cellule `triggers` de miryad-core étant
    // process-globale, ce test-ci ne pose rien.
    #[tokio::test]
    async fn armement_dispatcher_purge_refuse_journalise_sans_panique() {
        let (base, _fake) = spawn_fake_restate(0).await;
        let port = port_libre();
        let config = cfg_demarrage(&base, port);
        let runtime = start_with(
            config.clone(),
            registre_sonde(),
            CEILING_TEST,
            BACKOFF_TEST.0,
            BACKOFF_TEST.1,
        )
        .await
        .expect("moteur démarré");

        let tampon = Tampon::default();
        let sortie = tampon.clone();
        let abonne = tracing_subscriber::fmt()
            .with_writer(move || sortie.clone())
            .with_ansi(false)
            .with_max_level(tracing::Level::WARN)
            .finish();
        let _garde = tracing::subscriber::set_default(abonne);

        // Aucune panic : un refus d'armement ne bloque pas le démarrage de l'app.
        armer_dispatcher_purge(&config, &runtime).await;

        let logs = String::from_utf8(tampon.0.lock().expect("tampon").clone()).expect("logs UTF-8");
        assert!(
            logs.contains("armement du dispatcher d'événements refusé"),
            "le refus du dispatcher est journalisé : {logs}"
        );
        assert!(
            logs.contains("armement de la purge des notifications refusé"),
            "le refus de la purge des notifications est journalisé : {logs}"
        );
        assert!(
            !logs.contains("run_key") && !logs.contains("trigger"),
            "aucune charge utile d'événement dans les journaux d'armement : {logs}"
        );
    }

    // ── Lot 27 (`feeds/mod.sdd` Exposes @enregistrer_interrogation, Scenario
    // « interrogation armée », décision 2026-12-20) ──
    // L'interrogation périodique réellement armée (sans elle aucune entrée n'est jamais
    // tirée) : le step `feeds_poll` de la crate au `StepRegistry` du moteur, le job
    // `TriggersJob` aux `PeriodicJobs` sous le préfixe « triggers » — distinct de
    // `events` et `notifications` — et l'armement `start_triggers` après le démarrage de
    // l'endpoint, best-effort journalisé.

    /// `AppState` avec les flux activés (même forme que `etat_sans_moteur`, service de
    /// flux construit sur la même base) — le précondition du Scenario « interrogation
    /// armée » (Given « les flux activés »).
    fn etat_avec_flux(db: sea_orm::DatabaseConnection) -> AppState {
        let service = miryad_core::feeds::FeedsService::new(
            db.clone(),
            miryad_core::feeds::FeedsNetPolicy::default(),
            miryad_core::feeds::FeedsLimits::default(),
        )
        .expect("le service de flux se construit");
        let mut etat = etat_sans_moteur(db);
        etat.feeds = Some(service);
        etat
    }

    // Scenario: `interrogation armée` — moteur configuré et flux activés : le
    // `StepRegistry` contient le kind `feeds_poll` (la sonde sur ce kind est refusée) et
    // `PeriodicJobs` contient `TriggersJob` sous un préfixe distinct de `events` et
    // `notifications` (preuve en boîte noire par le registre miryad-core : une seconde
    // tâche « triggers » est refusée ; l'enregistrement des trois réussit d'emblée —
    // deux tâches à même préfixe se seraient refusées, donc les trois préfixes sont
    // distincts).
    #[tokio::test]
    async fn interrogation_armee_step_et_taches_enregistres() {
        let db = crate::db::test_support::real_db().await;
        let etat = etat_avec_flux(db.clone());

        // Le kind `feeds_poll` est au registre : la sonde sur ce kind est refusée.
        let mut registre = StepRegistry::new();
        registre
            .register(Sonde("sonde"))
            .expect("la sonde de contrôle s'enregistre");
        enregistrer_step_interrogation(&mut registre, etat.feeds.clone())
            .expect("le step feeds_poll s'enregistre quand les flux sont activés");
        let refus = registre
            .register(Sonde("feeds_poll"))
            .err()
            .expect("le kind feeds_poll doit déjà être pris par le step");
        assert!(
            matches!(
                &refus,
                miryad_core::workflow::WorkflowError::DuplicateStepKind(k) if k == "feeds_poll"
            ),
            "refus de kind en double attendu : {refus:?}"
        );

        // `TriggersJob` est aux `PeriodicJobs` : une seconde tâche « triggers » est
        // refusée (préfixe déjà pris), en plus des deux préfixes du lot 25.
        let mut jobs = PeriodicJobs::default();
        enregistrer_taches_horloge(&mut jobs, &etat).expect(
            "les trois tâches s'enregistrent : préfixes distincts \
             (events, notifications, triggers)",
        );
        let refus: miryad_core::workflow::WorkflowError = jobs
            .register(Arc::new(miryad_core::triggers::TriggersJob::new(db)))
            .expect_err("le préfixe « triggers » doit déjà être pris par TriggersJob");
        assert!(
            refus.to_string().contains("already registered"),
            "refus de préfixe en double attendu : {refus}"
        );
    }

    // Témoin de la décision de câblage (lot 27, corrigé écart E2 du lot 45) : flux éteints
    // (service absent) ⇒ aucune chaîne d'INTERROGATION — le kind `feeds_poll` est ABSENT du
    // registre (la sonde s'enregistre) — mais la tâche des déclencheurs est TOUJOURS
    // enregistrée : les liaisons de données existent sans flux (le préfixe « triggers »
    // n'est plus conditionné aux flux).
    #[tokio::test]
    async fn interrogation_absente_step_libre_declencheurs_toujours_pris() {
        let db = crate::db::test_support::real_db().await;
        let etat = etat_sans_moteur(db.clone());
        let mut registre = StepRegistry::new();
        enregistrer_step_interrogation(&mut registre, etat.feeds.clone())
            .expect("aucun service : aucun step, pas d'erreur");
        registre
            .register(Sonde("feeds_poll"))
            .expect("le kind feeds_poll doit être absent quand les flux sont éteints");
        let mut jobs = PeriodicJobs::default();
        enregistrer_taches_horloge(&mut jobs, &etat)
            .expect("les trois tâches s'enregistrent même flux éteints");
        jobs.register(Arc::new(miryad_core::triggers::TriggersJob::new(db)))
            .expect_err("le préfixe « triggers » doit être pris même flux éteints");
    }

    // Échec d'armement journalisé, non fatal : le faux Restate de ce module ne sert PAS
    // `/Periodic/{clé}/start/send` — `start_triggers` est refusé (`MRD-WORKFLOW-002`, 404
    // hors 2xx) ; le refus est journalisé (chaîne réarmée au redémarrage suivant, même
    // patron que `armer_dispatcher_purge`). Appelé au séam : l'armement TOUJOURS tenté par
    // `brancher_planification` (y compris flux éteints) est prouvé par
    // `lanceur_posé_tient_etat_avec_moteur` — la cellule `triggers` de miryad-core étant
    // process-globale, ce test-ci ne pose rien.
    #[tokio::test]
    async fn armement_declencheurs_refuse_journalise_sans_panique() {
        let (base, _fake) = spawn_fake_restate(0).await;
        let port = port_libre();
        let config = cfg_demarrage(&base, port);
        let runtime = start_with(
            config.clone(),
            registre_sonde(),
            CEILING_TEST,
            BACKOFF_TEST.0,
            BACKOFF_TEST.1,
        )
        .await
        .expect("moteur démarré");

        let tampon = Tampon::default();
        let sortie = tampon.clone();
        let abonne = tracing_subscriber::fmt()
            .with_writer(move || sortie.clone())
            .with_ansi(false)
            .with_max_level(tracing::Level::WARN)
            .finish();
        let _garde = tracing::subscriber::set_default(abonne);

        // Aucune panic : un refus d'armement ne bloque pas le démarrage de l'app.
        armer_declencheurs(&config, &runtime).await;

        let logs = String::from_utf8(tampon.0.lock().expect("tampon").clone()).expect("logs UTF-8");
        assert!(
            logs.contains("armement des déclencheurs refusé"),
            "le refus de l'armement des déclencheurs est journalisé : {logs}"
        );
        assert!(
            !logs.contains("run_key") && !logs.contains("trigger"),
            "aucune charge utile dans les journaux d'armement : {logs}"
        );
    }

    // ── Lot 48 (écarts E1/E2 du lot 45, `runtime.sdd` Tasks « corrigé 2026-12-22 ») ──
    // La `TriggersConfig` est construite ET posée par `brancher_planification` UNE fois par
    // processus (`miryad_core::triggers::configure`), QUEL QUE SOIT l'état des flux :
    // lanceur tenant l'état AVEC moteur, liaison interne `feeds-poll` seulement quand les
    // flux sont posés. La cellule de la crate est une `OnceLock` process-globale : chaque
    // variante du Scenario s'exerce dans un processus dédié (précédents
    // `feeds::tests::configuration_unique` et `notifications::tests::configuration_unique`).

    /// Corps du Scenario dans un processus dédié (cellule `triggers` neuve) : la pose
    /// réussit avec ET SANS flux, une seconde pose est refusée (`MRD-TRIGGERS-005`).
    async fn pose_declencheurs_dans_processus_dedie(flux: bool) {
        let db = crate::db::test_support::real_db().await;
        let state = if flux {
            etat_avec_flux(db.clone())
        } else {
            etat_sans_moteur(db.clone())
        };
        let (base, _faux) = spawn_fake_restate(0).await;
        let port = port_libre();
        let config = cfg_demarrage(&base, port);

        let _runtime = brancher_planification(&state, &config, registre_sonde(), CEILING_TEST)
            .await
            .expect("la pose réussit avec et sans flux");

        // Seconde pose dans le processus : refusée par la cellule `OnceLock` de la crate.
        let Err(refus) =
            brancher_planification(&state, &config, registre_sonde(), CEILING_TEST).await
        else {
            panic!("une seconde pose de la TriggersConfig ne doit pas réussir");
        };
        assert!(
            refus.to_string().contains("MRD-TRIGGERS-005"),
            "la seconde pose est refusée avec MRD-TRIGGERS-005, obtenu : {refus}"
        );
    }

    // Scenario: (b) `la pose de la config réussit avec et sans flux, une seconde pose est
    // refusée` — deux processus dédiés (avec flux / sans flux), même test relancé.
    #[test]
    fn pose_declencheurs_une_fois_seconde_refusee() {
        const MARQUEUR: &str = "VNL_RT_POSE_DECLENCHEURS_FLUX";
        if std::env::var_os(MARQUEUR).is_some() {
            // Processus dédié : la cellule `triggers` est neuve.
            let flux = std::env::var(MARQUEUR).is_ok_and(|v| v == "1");
            let runtime = tokio::runtime::Runtime::new().expect("runtime de test créé");
            runtime.block_on(pose_declencheurs_dans_processus_dedie(flux));
            return;
        }
        for flux in ["0", "1"] {
            let binaire = std::env::current_exe().expect("le binaire de test se nomme");
            let statut = std::process::Command::new(binaire)
                .args([
                    "workflow::runtime::tests::pose_declencheurs_une_fois_seconde_refusee",
                    "--exact",
                ])
                .env(MARQUEUR, flux)
                .status()
                .expect("le processus dédié se lance");
            assert!(
                statut.success(),
                "flux={flux} : le Scenario passe dans le processus dédié (code {statut})"
            );
        }
    }

    // Scenario: (c) `main.rs` n'appelle plus la pose des déclencheurs de miryad-core
    // hors du chemin de `brancher_planification` — cette pose a quitté le démarrage
    // direct (écart E1 : c'était `configurer_feeds`, DEC-5). Aiguille assemblée par
    // morceaux : ce témoin vit hors du fichier inspecté, mais pas dans lui.
    #[test]
    fn configure_declencheurs_pas_dans_main() {
        const MAIN: &str = include_str!("../main.rs");
        let aiguille = ["triggers", "configure"].join("::");
        assert!(
            !MAIN.contains(&aiguille),
            "main.rs ne doit plus appeler la pose des déclencheurs : elle appartient à \
             brancher_planification (runtime.sdd)"
        );
    }

    /// Sème les assises d'un tir de liaison schedule : utilisateur + lien Owner,
    /// définition rhai du propriétaire, rattachement projet `demo`, liaison `schedule`
    /// active (3600 s). Rend (identifiant utilisateur, identifiant de liaison). Helpers
    /// privés de `./launcher.rs` — recopiés au minimum ici.
    async fn semer_liaison_schedule(db: &sea_orm::DatabaseConnection, sujet: &str) -> (i32, i64) {
        use crate::db::entities::owner_links::ActiveModel as LienActif;
        use crate::db::entities::owner_links::Entity as Lien;
        use miryad_core::triggers::entity::ActiveModel as LiaisonActif;
        use miryad_core::triggers::entity::Entity as Liaison;
        use sea_orm::ActiveValue::NotSet;
        use sea_orm::ActiveValue::Set;
        use sea_orm::ConnectionTrait;
        use sea_orm::EntityTrait;
        use sea_orm::Statement;

        let utilisateur =
            miryad_core::users::resolve_user(db, sujet, Some(&format!("{sujet}@example.com")))
                .await
                .expect("utilisateur résolu");
        Lien::insert(LienActif {
            id: NotSet,
            user_id: Set(utilisateur.id),
            k8s_owner_name: Set(Some(sujet.to_string())),
        })
        .exec(db)
        .await
        .expect("lien propriétaire inséré");

        let nom = format!("{sujet}/demo/ci");
        db.execute_raw(Statement::from_sql_and_values(
            db.get_database_backend(),
            "INSERT INTO miryad_workflow_definitions (name, steps, owner_id, created_at) \
             VALUES (?, '[{\"id\":\"script\",\"depends_on\":[],\"kind\":\"rhai\",\"config\":{\"script\":\"1\"}}]', ?, CURRENT_TIMESTAMP)",
            [nom.clone().into(), utilisateur.id.into()],
        ))
        .await
        .expect("définition insérée");
        let definition: i32 = db
            .query_one_raw(Statement::from_sql_and_values(
                db.get_database_backend(),
                "SELECT id FROM miryad_workflow_definitions WHERE name = ?",
                [nom.clone().into()],
            ))
            .await
            .expect("définition selectable")
            .expect("définition existe")
            .try_get_by_index(0)
            .expect("id décodé");
        db.execute_raw(Statement::from_sql_and_values(
            db.get_database_backend(),
            "INSERT INTO vanyline_project_workflows (owner_id, project_name, definition_id, scope) \
             VALUES (?, 'demo', ?, 'project')",
            [utilisateur.id.into(), definition.into()],
        ))
        .await
        .expect("rattachement inséré");

        let inseree = Liaison::insert(LiaisonActif {
            id: NotSet,
            owner_id: Set(utilisateur.id),
            name: Set("wf-lanceur-48".to_string()),
            enabled: Set(true),
            source_kind: Set("schedule".to_string()),
            interval_secs: Set(Some(3600)),
            event_kind: Set(None),
            scope_prefix: Set(None),
            workflow_name: Set(nom),
            vars: Set(serde_json::json!({})),
            created_at: Set(chrono::Utc::now()),
            updated_at: Set(chrono::Utc::now()),
        })
        .exec(db)
        .await
        .expect("liaison insérée");
        (utilisateur.id, i64::from(inseree.last_insert_id))
    }

    // Scenario: (d) `le lanceur posé tient l'état AVEC moteur (un tir lance bien un run
    // sur un faux ingress)` — `brancher_planification` pose la `TriggersConfig` avec le
    // lanceur tenant `etat_avec_moteur` ; le tick de la liaison schedule (via
    // `TriggersJob`, qui lit la cellule posée) passe PAR le lanceur : le run atterrit sur
    // le faux ingress et l'index `workflow_runs` porte `triggered_by = "schedule"`. Flux
    // ÉTEINTS ici : le lanceur est posé et armé QUEL QUE SOIT l'état des flux (E2) — les
    // armements refusés (le faux Restate ne sert pas `/Periodic/…`) sont journalisés, le
    // démarrage aboutit. Processus unique : ce test est le seul appelé de
    // `brancher_planification` dans le processus parent (les variantes (b) ont les leurs).
    #[tokio::test]
    async fn lanceur_posé_tient_etat_avec_moteur() {
        let db = crate::db::test_support::real_db().await;
        let (proprietaire, liaison) = semer_liaison_schedule(&db, "alice").await;
        let (base, faux) = spawn_fake_restate(0).await;
        let port = port_libre();
        let state = etat_sans_moteur(db.clone()); // flux éteints
        let config = cfg_demarrage(&base, port);

        let tampon = Tampon::default();
        let sortie = tampon.clone();
        let abonne = tracing_subscriber::fmt()
            .with_writer(move || sortie.clone())
            .with_ansi(false)
            .with_max_level(tracing::Level::WARN)
            .finish();
        let _garde = tracing::subscriber::set_default(abonne);

        let _runtime = brancher_planification(&state, &config, registre_sonde(), CEILING_TEST)
            .await
            .expect("le démarrage aboutit : les armements refusés sont best-effort journalisés");
        let logs = String::from_utf8(tampon.0.lock().expect("tampon").clone()).expect("logs UTF-8");
        assert!(
            logs.contains("armement des déclencheurs refusé"),
            "les déclencheurs sont armés TOUJOURS (flux éteints ici), refus journalisé : {logs}"
        );

        // Le tick de la liaison passe par le lanceur POSÉ sur la cellule `triggers`
        // (`PeriodicJob` est déjà en scope via `super::*`).
        let tache = miryad_core::triggers::TriggersJob::new(db.clone());
        tache
            .tick(
                &format!("triggers:{liaison}"),
                chrono::Utc::now().timestamp_millis(),
            )
            .await
            .expect("un tick JobUnavailable échouerait ici (liaison injoignable)");

        // Assertions sous portée brève : aucun garde de mutex traversé par un await.
        {
            let declenchements = faux.sends.lock().expect("verrou");
            assert_eq!(
                declenchements.len(),
                1,
                "exactement un run tiré par le lanceur posé : {declenchements:?}"
            );
            assert!(
                declenchements[0].starts_with("/DagInterpreter/")
                    && declenchements[0].ends_with("/run/send"),
                "le run est parti vers l'ingress du faux Restate : {}",
                declenchements[0]
            );
        }
        {
            let corps = faux.corps.lock().expect("verrou");
            assert_eq!(
                corps[0]["trigger"],
                serde_json::json!("alice"),
                "le run est lancé sous l'identité du propriétaire de la liaison"
            );
        }

        let runs = crate::db::entities::workflow_runs::Entity::find()
            .all(&db)
            .await
            .expect("runs lisibles");
        assert_eq!(runs.len(), 1, "exactement un run est indexé");
        assert_eq!(runs[0].triggered_by, "schedule", "ligne d'index tracée");
        assert_eq!(
            runs[0].owner_id, proprietaire,
            "sous l'identité du propriétaire"
        );
        assert_eq!(runs[0].project_name, "demo", "projet du rattachement");
    }
}
