//! Lanceur de runs des liaisons de données — contrat : `launcher.sdd`.
//!
//! La couture par laquelle miryad-core lance les runs des liaisons `workflow_triggers` : le tir
//! passe par `@launch_workflow`, donc par les MÊMES contrôles qu'un lancement manuel
//! (propriété du projet, lien avec l'Owner, portée), le contexte de run et l'index
//! `workflow_runs`. Aucun utilisateur n'est présent : le run agit sous l'identité du
//! PROPRIÉTAIRE de la liaison.
//!
//! Adaptation de test signalée au rapport : miryad-core 0.7.0 rend `LaunchRequest` et
//! `LaunchTrigger` `#[non_exhaustive]` SANS constructeur public (« construit par la crate
//! seulement ») — l'hôte ne peut donc pas en construire un hors de sa crate. Le cœur du tir
//! [`VanylineLauncher::lancer`] prend les éléments décomposés (séam testable, jurisprudence
//! `start_with`/`launch_inner`) et l'adaptateur [`RunLauncher::launch`] reste la mapping mince
//! de la requête ; les Scenarios sont verrouillés via le cœur.

use std::sync::Arc;

use async_trait::async_trait;
use miryad_core::auth::AuthUser;
use miryad_core::triggers::entity::ActiveModel as LiaisonActif;
use miryad_core::triggers::entity::Column as LiaisonColonne;
use miryad_core::triggers::entity::Entity as Liaison;
use miryad_core::triggers::entity::Model as LiaisonModele;
use miryad_core::triggers::{
    LaunchError, LaunchOutcome, LaunchRequest, LaunchTrigger, RunLauncher,
};
use miryad_core::users::user::Column as UserColonne;
use miryad_core::users::user::Entity as UserEntity;
use miryad_core::workflow::RunHandle;
use miryad_core::workflow::definition::Column as DefinitionColonne;
use miryad_core::workflow::definition::Entity as Definition;
use sea_orm::ActiveModelTrait;
use sea_orm::ActiveValue::Set;
use sea_orm::ColumnTrait;
use sea_orm::DatabaseConnection;
use sea_orm::EntityTrait;
use sea_orm::QueryFilter;
use sea_orm::QueryOrder;

use crate::AppState;
use crate::api::workflows::SandboxLookup;
use crate::api::workflows::launch_inner;
use crate::db::entities::project_workflows::Column as RattachementColonne;
use crate::db::entities::project_workflows::Entity as Rattachement;
use crate::error::AppError;

/// Code d'erreur propre au lanceur (`launcher.sdd` `Handles` — « l'identifiant d'erreur
/// (VNL-APP-…) sans secret ni `vars` ») : liaison, définition, rattachement, utilisateur ou
/// base indisponibles. Les refus de `@launch_workflow` portent, eux, l'identifiant de
/// l'origine (`VNL-WFA-…`), tel quel.
const CODE: &str = "VNL-APP-LCH-001";

/// Ce qui tire le run — discriminant seul (`launcher.sdd` `Handles` (3)) : la crate porte
/// l'événement et le créneau, le lanceur n'en retient que la nature, qui decide de
/// `triggered_by`. `LaunchTrigger` de miryad-core est `#[non_exhaustive]` et non
/// constructible hors de sa crate : le cœur prend ce discriminant (séam testable), l'adaptateur
/// [`RunLauncher::launch`] le dérive de la requête.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Declencheur {
    /// Liaison `schedule` : `triggered_by = "schedule"`.
    Planification,
    /// Liaison `event` : `triggered_by = "event"`.
    Evenement,
}

/// Ce que `@resoudre` tire de la ligne de liaison : le projet du rattachement, l'identifiant
/// du rattachement (attendu par `@launch_workflow`) et la sandbox éventuelle.
struct Resolu {
    projet: String,
    rattachement: i32,
    sandbox: Option<String>,
}

/// `@VanylineLauncher` — `RunLauncher` tenant l'`AppState` (`launcher.sdd` `Exposes`).
pub struct VanylineLauncher {
    state: AppState,
    /// Séam sandbox : `None` en production — `@launch_workflow` résout par le cluster ;
    /// injecté par les tests (jurisprudence `start_with`/`launch_inner`, hors cluster
    /// [`crate::k8s::VnlK8sClient`] n'est pas constructible).
    lookup: Option<Arc<dyn SandboxLookup>>,
}

impl VanylineLauncher {
    /// Constructeur de production : séam sandbox résolu par le cluster.
    #[must_use]
    pub fn new(state: AppState) -> Self {
        Self {
            state,
            lookup: None,
        }
    }

    /// Constructeur de test : séam sandbox injecté.
    #[cfg(test)]
    pub(crate) fn new_avec_seam(state: AppState, lookup: Arc<dyn SandboxLookup>) -> Self {
        Self {
            state,
            lookup: Some(lookup),
        }
    }

    /// Cœur du tir (`launcher.sdd` `Handles`) — séam piloté par les tests : la requête de
    /// miryad-core n'est pas constructible hors de sa crate, mais chaque champ consommé ici
    /// (`binding_id`, `owner_subject`, la nature du déclencheur, `run_key`) est exactement ce
    /// que [`RunLauncher::launch`] en retire.
    ///
    /// # Errors
    ///
    /// [`LaunchError::Permanent`] si la liaison, la définition, le rattachement ou
    /// l'utilisateur propriétaire n'existent plus, ou si `@launch_workflow` refuse un droit ;
    /// [`LaunchError::Retryable`] si la base ou le moteur est indisponible.
    pub(crate) async fn lancer(
        &self,
        binding_id: i64,
        owner_subject: &str,
        declencheur: Declencheur,
        run_key: &str,
    ) -> Result<LaunchOutcome, LaunchError> {
        match self
            .tirer(binding_id, owner_subject, declencheur, run_key)
            .await
        {
            Ok(issue) => Ok(issue),
            Err(erreur) => {
                // La trace `warn` ne porte que l'identifiant de la liaison et le code ; le
                // texte de l'erreur n'est jamais journalisé au-dessus de `debug` (ici jamais).
                let texte = erreur.to_string();
                tracing::warn!(
                    binding = binding_id,
                    code = marqueur(&texte),
                    "lancement de liaison refusé"
                );
                Err(erreur)
            }
        }
    }

    /// Séquence contractuelle (`launcher.sdd` `Handles`), sans la trace de refus.
    async fn tirer(
        &self,
        binding_id: i64,
        owner_subject: &str,
        declencheur: Declencheur,
        run_key: &str,
    ) -> Result<LaunchOutcome, LaunchError> {
        let db = &self.state.auth.db;
        // (0) la ligne de liaison — la sandbox ne vient QUE de sa colonne `vars` (Must) :
        // jamais des `vars` de la requête, qui peuvent porter des données d'événement.
        let Ok(identifiant) = i32::try_from(binding_id) else {
            return Err(LaunchError::permanent(format!(
                "{CODE}: identifiant de liaison hors plage"
            )));
        };
        let liaison = Liaison::find()
            .filter(LiaisonColonne::Id.eq(identifiant))
            .one(db)
            .await
            .map_err(|_| base_indisponible())?;
        let Some(liaison) = liaison else {
            return Err(liaison_absente());
        };
        // (1) l'utilisateur propriétaire, chargé SANS get-or-create : `resolve_user` de
        // miryad-core CRÉE la ligne à la volée — le Scenario « utilisateur supprimé » ne
        // pourrait pas advenir derrière lui.
        let utilisateur = UserEntity::find()
            .filter(UserColonne::Subject.eq(owner_subject))
            .one(db)
            .await
            .map_err(|_| base_indisponible())?;
        let Some(utilisateur) = utilisateur else {
            // Comme l'ancienne planification d'un utilisateur supprimé (`schedule.sdd`) :
            // la liaison est désactivée, pas effacée.
            desactiver(db, liaison.id).await;
            return Err(utilisateur_absent());
        };
        // (2) @resoudre — définition nommée par la liaison, même propriétaire ; rattachement ;
        // sandbox depuis `vars` de la liaison.
        let resolu = resoudre(db, &liaison).await?;
        // (3) @launch_workflow avec l'identité du PROPRIÉTAIRE — jamais un jeton ni une
        // session réutilisés (`id_token` vide, les droits sont revérifiés à CHAQUE tir) — et
        // la clé TELLE QUELLE : l'exactement-un-run repose sur elle, jamais régénérée.
        let identite = AuthUser {
            subject: utilisateur.subject,
            email: utilisateur.email,
            id_token: String::new(),
        };
        let declenche = match declencheur {
            Declencheur::Planification => "schedule",
            Declencheur::Evenement => "event",
        };
        let lancement = launch_inner(
            &self.state,
            &identite,
            &resolu.projet,
            resolu.rattachement,
            resolu.sandbox,
            declenche,
            Some(run_key.to_string()),
            self.lookup.clone(),
        )
        .await
        .map_err(classer)?;
        // (4) l'issue : la clé rendue est la clé donnée ; `already_accepted` vrai quand le run
        // existait déjà sous cette clé (aucun second run, aucune seconde ligne `workflow_runs`
        // — garanti par `@launch_workflow`).
        Ok(LaunchOutcome::new(
            RunHandle {
                run_key: run_key.to_string(),
                invocation_id: lancement.invocation_id,
            },
            lancement.already_accepted,
        ))
    }
}

#[async_trait]
impl RunLauncher for VanylineLauncher {
    /// Adaptateur mince : dérive la nature du déclencheur de la requête et délègue au cœur
    /// [`VanylineLauncher::lancer`]. `LaunchTrigger` est `#[non_exhaustive]` : `matches!` sur
    /// la variante événement ; toute autre variante (aujourd'hui seule `Slot`) est un
    /// créneau.
    async fn launch(&self, request: LaunchRequest<'_>) -> Result<LaunchOutcome, LaunchError> {
        let declencheur = if matches!(request.trigger, LaunchTrigger::Event(_)) {
            Declencheur::Evenement
        } else {
            Declencheur::Planification
        };
        self.lancer(
            request.binding_id,
            request.owner_subject,
            declencheur,
            request.run_key,
        )
        .await
    }
}

/// `@resoudre` (`launcher.sdd` `Exposes`) — lit la ligne de liaison puis en tire le
/// rattachement du workflow du propriétaire (définition nommée par `workflow_name`, même
/// propriétaire), le projet et la sandbox éventuelle (`vars.sandbox`, chaîne). Erreur
/// PERMANENTE si la définition ou le rattachement n'existent plus (la liaison est déjà lue
/// par l'appelant).
///
/// Une définition peut porter plusieurs rattachements (portées `project` et `sandbox`) : le
/// premier par ordre croissant d'identifiant est pris — la cohérence portée/sandbox est
/// revalidée par `@launch_workflow` à chaque tir (Must : jamais une décision mise en cache).
///
/// # Errors
///
/// [`LaunchError::Permanent`] si la définition ou le rattachement a disparu ;
/// [`LaunchError::Retryable`] si la base est indisponible.
async fn resoudre(db: &DatabaseConnection, liaison: &LiaisonModele) -> Result<Resolu, LaunchError> {
    let definition = Definition::find()
        .filter(DefinitionColonne::Name.eq(&liaison.workflow_name))
        .filter(DefinitionColonne::OwnerId.eq(liaison.owner_id))
        .one(db)
        .await
        .map_err(|_| base_indisponible())?;
    let Some(definition) = definition else {
        return Err(definition_absente());
    };
    let rattachements = Rattachement::find()
        .filter(RattachementColonne::OwnerId.eq(liaison.owner_id))
        .filter(RattachementColonne::DefinitionId.eq(definition.id))
        .order_by_asc(RattachementColonne::Id)
        .all(db)
        .await
        .map_err(|_| base_indisponible())?;
    let Some(rattachement) = rattachements.first() else {
        return Err(rattachement_absent());
    };
    // La sandbox ne vient que de `vars` de la LIAISON (Must) — une chaîne seulement ; tout
    // autre type de valeur vaut « pas de sandbox ».
    let sandbox = liaison
        .vars
        .get("sandbox")
        .and_then(serde_json::Value::as_str)
        .map(str::to_string);
    Ok(Resolu {
        projet: rattachement.project_name.clone(),
        rattachement: rattachement.id,
        sandbox,
    })
}

/// Classement des échecs de `@launch_workflow` (`launcher.sdd` `Handles`) : base ou moteur
/// indisponible ⇒ RETENTABLE ; tout refus de droit, projet/sandbox/rattachement disparu ou
/// workflow invalide ⇒ PERMANENT. Le texte porté est l'identifiant d'erreur de l'origine
/// (`VNL-…`), sans secret ni `vars`, ou le code propre du lanceur.
fn classer(erreur: AppError) -> LaunchError {
    match erreur {
        AppError::WorkflowEngineNotConfigured | AppError::WorkflowEngineUnavailable(_) => {
            moteur_indisponible()
        }
        AppError::InternalError(texte) if texte.contains("VNL-DB-006") => base_indisponible(),
        autre => LaunchError::permanent(autre.to_string()),
    }
}

/// Désactive la liaison d'un utilisateur supprimé (`launcher.sdd` `Handles` (1), comme
/// l'ancienne planification `schedule.sdd`) — best-effort : un échec de mise à jour est
/// journalisé en debug, l'erreur rendue reste PERMANENTE « utilisateur absent ».
async fn desactiver(db: &DatabaseConnection, identifiant: i32) {
    let mut actif = LiaisonActif {
        id: Set(identifiant),
        ..Default::default()
    };
    actif.enabled = Set(false);
    if let Err(erreur) = actif.update(db).await {
        tracing::debug!(%erreur, "liaison non désactivée après suppression du propriétaire");
    }
}

/// La liaison ne désigne plus aucune ligne (`launcher.sdd` `Handles` — erreur permanente).
fn liaison_absente() -> LaunchError {
    LaunchError::permanent(format!("{CODE}: liaison de données absente"))
}

/// La définition nommée par la liaison n'existe plus chez le propriétaire.
fn definition_absente() -> LaunchError {
    LaunchError::permanent(format!("{CODE}: définition du workflow absente"))
}

/// Aucun rattachement du propriétaire ne désigne la définition de la liaison.
fn rattachement_absent() -> LaunchError {
    LaunchError::permanent(format!("{CODE}: rattachement du workflow absent"))
}

/// Le propriétaire de la liaison n'existe plus — la liaison est désactivée par l'appelant.
fn utilisateur_absent() -> LaunchError {
    LaunchError::permanent(format!("{CODE}: utilisateur propriétaire absent"))
}

/// La base est momentanément indisponible — RETENTABLE (`launcher.sdd` `Handles`).
fn base_indisponible() -> LaunchError {
    LaunchError::retryable(format!("{CODE}: base de données indisponible"))
}

/// Le moteur de workflow est absent ou son ingress est injoignable — RETENTABLE.
fn moteur_indisponible() -> LaunchError {
    LaunchError::retryable(format!("{CODE}: moteur de workflow indisponible"))
}

/// Le code d'erreur — premier segment avant `:` (`VNL-WFA-002: …` → `VNL-WFA-002`) : la
/// trace `warn` ne porte que l'identifiant de la liaison et le code (`launcher.sdd`
/// `Handles`), jamais le texte complet.
fn marqueur(texte: &str) -> &str {
    texte.split(':').next().unwrap_or(texte)
}

// ---------------------------------------------------------------------------
// Tests — dérivés des Scenarios de `./launcher.sdd`
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::workflows::SandboxCrState;
    use crate::config::Config;
    use crate::db::entities::owner_links::ActiveModel as LienActif;
    use crate::db::entities::owner_links::Column as LienColonne;
    use crate::db::entities::owner_links::Entity as Lien;
    use crate::db::entities::workflow_runs::Entity as RunIndex;
    use crate::db::test_support::real_db;
    use crate::workflow::WorkflowRuntime;
    use crate::workflow::runtime::WorkflowConfigApp;
    use crate::workflow::runtime::start_with;
    use chrono::Utc;
    use miryad_core::workflow::StepRegistry;
    use sea_orm::ActiveValue::NotSet;
    use sea_orm::ConnectionTrait;
    use sea_orm::Statement;
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::time::Duration;

    // ── Harnais ─────────────────────────────────────────────────────────────

    /// Faux Restate minimal (motif des faux serveurs du crate) : `POST /deployments` pour
    /// l'enregistrement du moteur et `POST /DagInterpreter/{clé}/run/send` CAPTURÉ — chemin
    /// (la clé d'ingress) et corps (`RunInput` : identité du déclencheur, nom nu du workflow).
    /// Contrat Restate mesuré (1.8.1) : un chemin = une clé ; le premier send d'un chemin est
    /// `Accepted`, les suivants `PreviouslyAccepted` (amendement #145).
    #[derive(Clone)]
    struct FauxRestate {
        declenchements: Arc<Mutex<Vec<String>>>,
        corps: Arc<Mutex<Vec<serde_json::Value>>>,
        vuees: Arc<Mutex<HashMap<String, usize>>>,
    }

    async fn spawn_faux_restate() -> (String, FauxRestate) {
        let faux = FauxRestate {
            declenchements: Arc::new(Mutex::new(Vec::new())),
            corps: Arc::new(Mutex::new(Vec::new())),
            vuees: Arc::new(Mutex::new(HashMap::new())),
        };
        let (declenchements, corps, vuees) = (
            faux.declenchements.clone(),
            faux.corps.clone(),
            faux.vuees.clone(),
        );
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
                axum::routing::post(move |uri: axum::extract::OriginalUri, body: String| {
                    let (declenchements, corps, vuees) =
                        (declenchements.clone(), corps.clone(), vuees.clone());
                    async move {
                        let chemin = uri.path().to_string();
                        declenchements.lock().unwrap().push(chemin.clone());
                        let valeur: serde_json::Value =
                            serde_json::from_str(&body).unwrap_or(serde_json::Value::String(body));
                        corps.lock().unwrap().push(valeur);
                        let mut vuees = vuees.lock().unwrap();
                        let vus = vuees.entry(chemin).or_insert(0);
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
        (format!("http://{addr}"), faux)
    }

    /// Moteur de test sur le faux Restate (séam `start_with`, endpoint sur port éphémère).
    async fn moteur_de_test(base: &str) -> WorkflowRuntime {
        start_with(
            WorkflowConfigApp {
                admin_url: base.to_string(),
                ingress_url: base.to_string(),
                deployment_url: "http://vanyline.test:9410".to_string(),
                listen: "127.0.0.1:0".to_string(),
            },
            StepRegistry::new(),
            Duration::from_mins(45),
            Duration::from_millis(20),
            Duration::from_millis(50),
        )
        .await
        .expect("moteur de test démarré")
    }

    /// Port lié puis relâché : personne n'écoute dessus — l'ingress « mort » du Scenario
    /// `moteur_injoignable` (motif `port_libre` de `runtime.rs`).
    fn port_mort() -> u16 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        port
    }

    fn config_test() -> Config {
        Config {
            oidc_issuer_url: "https://issuer.example.com".to_string(),
            oidc_client_id: "client-id".to_string(),
            oidc_client_secret: "client-secret".to_string(),
            oidc_redirect_url: "https://app.example.com/callback".to_string(),
            oidc_scopes: vec![],
            oidc_ca_cert: None,
            oidc_connect_timeout: Duration::from_secs(5),
            oidc_timeout: Duration::from_secs(15),
            cookie_secret: "0".repeat(64),
            database_url: "sqlite::memory:".to_string(),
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
            widget_max_duration: Duration::from_secs(300),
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

    fn etat(db: DatabaseConnection) -> AppState {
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

    /// Utilisateur miryad résolu (get-or-create du contrat miryad-core) + lien vers son
    /// Owner K8s (sans lui, `owner_context` ne rend rien et `@launch_workflow` refuse).
    async fn seed_proprietaire(db: &DatabaseConnection, sujet: &str) -> i32 {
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
        utilisateur.id
    }

    /// Définition rhai (kind autorisé aux deux portées) + rattachement projet `demo` ;
    /// rend l'identifiant du rattachement (`vanyline_project_workflows.id`).
    async fn seed_rattachement(
        db: &DatabaseConnection,
        owner_id: i32,
        sujet: &str,
        scope: &str,
    ) -> i32 {
        let nom = format!("{sujet}/demo/ci");
        db.execute_raw(Statement::from_sql_and_values(
            db.get_database_backend(),
            "INSERT INTO miryad_workflow_definitions (name, steps, owner_id, created_at) \
             VALUES (?, '[{\"id\":\"script\",\"depends_on\":[],\"kind\":\"rhai\",\"config\":{\"script\":\"1\"}}]', ?, CURRENT_TIMESTAMP)",
            [nom.clone().into(), owner_id.into()],
        ))
        .await
        .expect("définition insérée");
        let definition: i32 = db
            .query_one_raw(Statement::from_sql_and_values(
                db.get_database_backend(),
                "SELECT id FROM miryad_workflow_definitions WHERE name = ?",
                [nom.into()],
            ))
            .await
            .expect("définition selectable")
            .expect("définition existe")
            .try_get_by_index(0)
            .expect("id décodé");
        db.execute_raw(Statement::from_sql_and_values(
            db.get_database_backend(),
            "INSERT INTO vanyline_project_workflows (owner_id, project_name, definition_id, scope) \
             VALUES (?, 'demo', ?, ?)",
            [owner_id.into(), definition.into(), scope.into()],
        ))
        .await
        .expect("rattachement inséré");
        db.query_one_raw(Statement::from_sql_and_values(
            db.get_database_backend(),
            "SELECT id FROM vanyline_project_workflows WHERE definition_id = ?",
            [definition.into()],
        ))
        .await
        .expect("rattachement selectable")
        .expect("rattachement existe")
        .try_get_by_index(0)
        .expect("id décodé")
    }

    /// Liaison de données `miryad_workflow_triggers` posée ; rend l'identifiant (`i64`,
    /// forme du champ `binding_id` de la requête de miryad-core).
    #[allow(clippy::too_many_arguments)]
    async fn seed_liaison(
        db: &DatabaseConnection,
        owner_id: i32,
        name: &str,
        source_kind: &str,
        workflow_name: &str,
        vars: serde_json::Value,
        enabled: bool,
    ) -> i64 {
        let inseree = Liaison::insert(LiaisonActif {
            id: NotSet,
            owner_id: Set(owner_id),
            name: Set(name.to_string()),
            enabled: Set(enabled),
            source_kind: Set(source_kind.to_string()),
            interval_secs: Set((source_kind == "schedule").then_some(3600)),
            event_kind: Set((source_kind == "event").then(|| "depot.pousse".to_string())),
            scope_prefix: Set(None),
            workflow_name: Set(workflow_name.to_string()),
            vars: Set(vars),
            created_at: Set(Utc::now()),
            updated_at: Set(Utc::now()),
        })
        .exec(db)
        .await
        .expect("liaison insérée");
        i64::from(inseree.last_insert_id)
    }

    /// Séam sandbox factice : CR du projet `demo`, phase `Running` — le lancement d'une
    /// portée sandbox passe sans cluster (convention anti-mock `lib/src/k8s.sdd`).
    struct FauxSandbox;

    #[async_trait]
    impl SandboxLookup for FauxSandbox {
        async fn inspect(
            &self,
            _owner: &str,
            _sandbox: &str,
        ) -> Result<Option<SandboxCrState>, AppError> {
            Ok(Some(SandboxCrState {
                project: "demo".to_string(),
                phase: Some("Running".to_string()),
            }))
        }

        async fn delete_run_jobs(
            &self,
            _owner: &str,
            _user: &str,
            _run: &crate::db::entities::workflow_runs::Model,
        ) -> Result<(), AppError> {
            Ok(())
        }
    }

    /// Le tir est un refus : rend l'erreur (`LaunchOutcome` n'est pas `Debug`, le harnais
    /// interdit donc `expect_err` sur ce résultat).
    macro_rules! refus {
        ($futur:expr, $message:literal) => {
            match $futur.await {
                Ok(issue) => panic!("{} (issue : {})", $message, issue.already_accepted),
                Err(erreur) => erreur,
            }
        };
    }

    // ── Scenario: tir d'une planification ───────────────────────────────────
    // Liaison `schedule` active d'un propriétaire d'un workflow de projet ; tir créneau avec
    // la clé `trg-s7-42` : run sous l'identité du propriétaire, `triggered_by = "schedule"`,
    // l'ingress a reçu la clé donnée (jamais régénérée).
    #[tokio::test]
    async fn tir_d_une_planification() {
        let db = real_db().await;
        let alice = seed_proprietaire(&db, "alice").await;
        seed_rattachement(&db, alice, "alice", "project").await;
        let liaison = seed_liaison(
            &db,
            alice,
            "wf-plan",
            "schedule",
            "alice/demo/ci",
            serde_json::json!({}),
            true,
        )
        .await;

        let (base, faux) = spawn_faux_restate().await;
        let mut state = etat(db.clone());
        state.workflow = Some(moteur_de_test(&base).await);
        let lanceur = VanylineLauncher::new(state);

        let issue = lanceur
            .lancer(liaison, "alice", Declencheur::Planification, "trg-s7-42")
            .await
            .expect("le tir d'une planification active réussit");

        assert!(
            !issue.already_accepted,
            "un premier tir sous cette clé n'est pas un rejouage"
        );
        assert_eq!(
            issue.handle.run_key, "trg-s7-42",
            "la clé de l'issue est la clé donnée, telle quelle"
        );
        let runs = RunIndex::find().all(&db).await.expect("runs lisibles");
        assert_eq!(runs.len(), 1, "exactement un run est indexé");
        assert_eq!(runs[0].triggered_by, "schedule", "ligne d'index tracée");
        assert_eq!(
            runs[0].owner_id, alice,
            "run sous l'identité du propriétaire"
        );
        assert_eq!(runs[0].project_name, "demo", "projet du rattachement");

        let chemins = faux.declenchements.lock().unwrap();
        assert!(
            chemins
                .iter()
                .any(|chemin| chemin.contains("/DagInterpreter/trg-s7-42/run/send")),
            "l'ingress a reçu la clé `trg-s7-42` : {chemins:?}"
        );
        let corps = faux.corps.lock().unwrap();
        assert_eq!(
            corps[0]["trigger"], "alice",
            "le run est lancé sous l'identité du propriétaire (trigger)"
        );
        assert_eq!(
            corps[0]["workflow"], "ci",
            "le nom NU de la définition est transmis"
        );
    }

    // ── Scenario: tir d'un événement ────────────────────────────────────────
    // Liaison `event` active ; tir événement : `triggered_by = "event"` et la clé donnée.
    // Le cœur du tir ne reçoit NI les `vars` de la requête NI le contenu de l'événement
    // (structural, Must de `launcher.sdd`) : la liaison porte des `vars` vides et le run ne
    // peut donc prendre aucune sandbox — même si la charge utile de l'événement en portait
    // un champ `sandbox` (« intrus » dans le brouillon du Scenario).
    #[tokio::test]
    async fn tir_d_un_evenement() {
        let db = real_db().await;
        let alice = seed_proprietaire(&db, "alice").await;
        seed_rattachement(&db, alice, "alice", "project").await;
        let liaison = seed_liaison(
            &db,
            alice,
            "wf-event",
            "event",
            "alice/demo/ci",
            serde_json::json!({}),
            true,
        )
        .await;

        let (base, faux) = spawn_faux_restate().await;
        let mut state = etat(db.clone());
        state.workflow = Some(moteur_de_test(&base).await);
        let lanceur = VanylineLauncher::new(state);

        lanceur
            .lancer(liaison, "alice", Declencheur::Evenement, "trg-e7-1")
            .await
            .expect("le tir d'un événement actif réussit");

        let runs = RunIndex::find().all(&db).await.expect("runs lisibles");
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].triggered_by, "event", "ligne d'index tracée");
        assert_eq!(
            runs[0].sandbox_name, None,
            "la sandbox ne vient pas d'un champ d'événement (Must)"
        );
        let chemins = faux.declenchements.lock().unwrap();
        assert!(
            chemins
                .iter()
                .any(|chemin| chemin.contains("/DagInterpreter/trg-e7-1/run/send")),
            "l'ingress a reçu la clé donnée : {chemins:?}"
        );
    }

    // ── Scenario: même clé rejouée ──────────────────────────────────────────
    // Un tir déjà accepté sous la clé `trg-s7-42` : le rappel rend `already_accepted` vrai
    // et aucune seconde ligne `workflow_runs` n'est créée.
    #[tokio::test]
    async fn meme_cle_rejouee() {
        let db = real_db().await;
        let alice = seed_proprietaire(&db, "alice").await;
        seed_rattachement(&db, alice, "alice", "project").await;
        let liaison = seed_liaison(
            &db,
            alice,
            "wf-rejeu",
            "schedule",
            "alice/demo/ci",
            serde_json::json!({}),
            true,
        )
        .await;

        let (base, _faux) = spawn_faux_restate().await;
        let mut state = etat(db.clone());
        state.workflow = Some(moteur_de_test(&base).await);
        let lanceur = VanylineLauncher::new(state);

        let premier = lanceur
            .lancer(liaison, "alice", Declencheur::Planification, "trg-s7-42")
            .await
            .expect("premier tir");
        assert!(!premier.already_accepted, "premier tir sous la clé");
        let rejoue = lanceur
            .lancer(liaison, "alice", Declencheur::Planification, "trg-s7-42")
            .await
            .expect("rejeu de la même clé");
        assert!(
            rejoue.already_accepted,
            "l'issue du rejeu porte `already_accepted` vrai"
        );
        let runs = RunIndex::find().all(&db).await.expect("runs lisibles");
        assert_eq!(
            runs.len(),
            1,
            "aucune seconde ligne `workflow_runs` n'est créée"
        );
    }

    // ── Scenario: sandbox de la liaison ─────────────────────────────────────
    // Liaison dont `vars` vaut `{"sandbox": "web"}` sur un workflow de portée sandbox :
    // `@launch_workflow` reçoit la sandbox `web`. Sans `vars.sandbox` sur une portée
    // sandbox, l'erreur est PERMANENTE.
    #[tokio::test]
    async fn sandbox_de_la_liaison() {
        // Volet 1 : `vars.sandbox` présent — le run porte la sandbox `web`.
        let db = real_db().await;
        let alice = seed_proprietaire(&db, "alice").await;
        seed_rattachement(&db, alice, "alice", "sandbox").await;
        let liaison = seed_liaison(
            &db,
            alice,
            "wf-web",
            "schedule",
            "alice/demo/ci",
            serde_json::json!({"sandbox": "web"}),
            true,
        )
        .await;
        let (base, _faux) = spawn_faux_restate().await;
        let mut state = etat(db.clone());
        state.workflow = Some(moteur_de_test(&base).await);
        let lanceur = VanylineLauncher::new_avec_seam(state, Arc::new(FauxSandbox));

        lanceur
            .lancer(liaison, "alice", Declencheur::Planification, "trg-web-1")
            .await
            .expect("le tir avec `vars.sandbox` réussit");
        let runs = RunIndex::find().all(&db).await.expect("runs lisibles");
        assert_eq!(
            runs[0].sandbox_name.as_deref(),
            Some("web"),
            "@launch_workflow reçoit la sandbox `web` de `vars.sandbox`"
        );

        // Volet 2 : portée sandbox SANS `vars.sandbox` — erreur PERMANENTE, aucun run.
        let db2 = real_db().await;
        let alice2 = seed_proprietaire(&db2, "alice").await;
        seed_rattachement(&db2, alice2, "alice", "sandbox").await;
        let liaison2 = seed_liaison(
            &db2,
            alice2,
            "wf-sans-sandbox",
            "schedule",
            "alice/demo/ci",
            serde_json::json!({}),
            true,
        )
        .await;
        let mut state2 = etat(db2.clone());
        state2.workflow = Some(moteur_de_test(&base).await);
        let lanceur2 = VanylineLauncher::new(state2);
        let erreur = refus!(
            lanceur2.lancer(liaison2, "alice", Declencheur::Planification, "trg-sans-2"),
            "sans `vars.sandbox` sur une portée sandbox, le tir est refusé"
        );
        assert!(
            matches!(erreur, LaunchError::Permanent(_)),
            "le refus est PERMANENT : {erreur}"
        );
        let runs2 = RunIndex::find().all(&db2).await.expect("runs lisibles");
        assert!(runs2.is_empty(), "aucun run lancé");
    }

    // ── Scenario: droits retirés ────────────────────────────────────────────
    // Propriétaire dont le lien avec l'Owner du projet a été retiré : le refus de
    // `@launch_workflow` est PERMANENT, aucun run lancé (droits revérifiés à CHAQUE tir).
    #[tokio::test]
    async fn droits_retires() {
        let db = real_db().await;
        let alice = seed_proprietaire(&db, "alice").await;
        seed_rattachement(&db, alice, "alice", "project").await;
        let liaison = seed_liaison(
            &db,
            alice,
            "wf-droits",
            "schedule",
            "alice/demo/ci",
            serde_json::json!({}),
            true,
        )
        .await;
        Lien::delete_many()
            .filter(LienColonne::UserId.eq(alice))
            .exec(&db)
            .await
            .expect("lien Owner supprimé");

        let (base, _faux) = spawn_faux_restate().await;
        let mut state = etat(db.clone());
        state.workflow = Some(moteur_de_test(&base).await);
        let lanceur = VanylineLauncher::new(state);

        let erreur = refus!(
            lanceur.lancer(liaison, "alice", Declencheur::Planification, "trg-droits-3"),
            "sans lien Owner, le tir est refusé"
        );
        assert!(
            matches!(erreur, LaunchError::Permanent(_)),
            "le refus de @launch_workflow est PERMANENT : {erreur}"
        );
        assert!(
            erreur.to_string().starts_with("VNL-WFA-002"),
            "le refus porte l'identifiant d'erreur : {erreur}"
        );
        let runs = RunIndex::find().all(&db).await.expect("runs lisibles");
        assert!(runs.is_empty(), "aucun run lancé");
    }

    // ── Scenario: utilisateur supprimé ──────────────────────────────────────
    // Liaison dont le propriétaire n'existe plus : erreur PERMANENTE et la liaison passe
    // `enabled = false` (comme l'ancienne planification d'un utilisateur supprimé).
    #[tokio::test]
    async fn utilisateur_supprime() {
        let db = real_db().await;
        // Aucun rattachement ne peut être semé pour un utilisateur absent : la FK de
        // `vanyline_project_workflows.owner_id` l'interdit — et il n'est pas besoin de lui :
        // le lanceur contrôle l'existence du propriétaire AVANT toute résolution. La liaison,
        // elle, survit : `owner_id` de `miryad_workflow_triggers` n'est PAS une clé
        // étrangère (contrat miryad-core) — `owner_subject` ne désigne plus aucune ligne
        // `miryad_users`.
        let liaison = seed_liaison(
            &db,
            999_999,
            "wf-orpheline",
            "schedule",
            "alice/demo/ci",
            serde_json::json!({}),
            true,
        )
        .await;

        let (base, _faux) = spawn_faux_restate().await;
        let mut state = etat(db.clone());
        state.workflow = Some(moteur_de_test(&base).await);
        let lanceur = VanylineLauncher::new(state);

        let erreur = refus!(
            lanceur.lancer(
                liaison,
                "fantome",
                Declencheur::Planification,
                "trg-orpheline-4"
            ),
            "propriétaire absent ⇒ erreur"
        );
        assert!(
            matches!(erreur, LaunchError::Permanent(_)),
            "l'absence du propriétaire est PERMANENTE : {erreur}"
        );
        let liaison_lue = Liaison::find()
            .filter(LiaisonColonne::Name.eq("wf-orpheline"))
            .one(&db)
            .await
            .expect("liaison relisible")
            .expect("liaison existe");
        assert!(
            !liaison_lue.enabled,
            "utilisateur supprimé ⇒ la liaison passe `enabled = false`"
        );
        let runs = RunIndex::find().all(&db).await.expect("runs lisibles");
        assert!(runs.is_empty(), "aucun run lancé");
    }

    // ── Scenario: moteur injoignable ────────────────────────────────────────
    // Ingress Restate injoignable : erreur RETENTABLE, aucune ligne `workflow_runs` orpheline.
    #[tokio::test]
    async fn moteur_injoignable() {
        let db = real_db().await;
        let alice = seed_proprietaire(&db, "alice").await;
        seed_rattachement(&db, alice, "alice", "project").await;
        let liaison = seed_liaison(
            &db,
            alice,
            "wf-mort",
            "schedule",
            "alice/demo/ci",
            serde_json::json!({}),
            true,
        )
        .await;

        let (base, _faux) = spawn_faux_restate().await;
        let mort = port_mort();
        let mut state = etat(db.clone());
        state.workflow = Some(
            start_with(
                WorkflowConfigApp {
                    admin_url: base.clone(),
                    ingress_url: format!("http://127.0.0.1:{mort}"),
                    deployment_url: "http://vanyline.test:9410".to_string(),
                    listen: "127.0.0.1:0".to_string(),
                },
                StepRegistry::new(),
                Duration::from_mins(45),
                Duration::from_millis(20),
                Duration::from_millis(50),
            )
            .await
            .expect("moteur démarré sur un ingress mort"),
        );
        let lanceur = VanylineLauncher::new(state);

        let erreur = refus!(
            lanceur.lancer(liaison, "alice", Declencheur::Planification, "trg-mort-5"),
            "l'ingress injoignable doit être classé RETENTABLE"
        );
        assert!(
            matches!(erreur, LaunchError::Retryable(_)),
            "base ou moteur indisponible ⇒ RETENTABLE : {erreur}"
        );
        let runs = RunIndex::find().all(&db).await.expect("runs lisibles");
        assert!(runs.is_empty(), "aucune ligne `workflow_runs` orpheline");
    }

    // ── Scenario: définition disparue ───────────────────────────────────────
    // Liaison dont `workflow_name` ne désigne plus aucun rattachement du propriétaire :
    // erreur PERMANENTE sans panique.
    #[tokio::test]
    async fn definition_disparue() {
        let db = real_db().await;
        let alice = seed_proprietaire(&db, "alice").await;
        let liaison = seed_liaison(
            &db,
            alice,
            "wf-sans-definition",
            "schedule",
            "alice/demo/supprimee",
            serde_json::json!({}),
            true,
        )
        .await;

        let (base, _faux) = spawn_faux_restate().await;
        let mut state = etat(db.clone());
        state.workflow = Some(moteur_de_test(&base).await);
        let lanceur = VanylineLauncher::new(state);

        let erreur = refus!(
            lanceur.lancer(
                liaison,
                "alice",
                Declencheur::Planification,
                "trg-sans-def-6"
            ),
            "la définition disparue est un refus permanent"
        );
        assert!(
            matches!(erreur, LaunchError::Permanent(_)),
            "liaison, définition ou rattachement disparu ⇒ PERMANENT : {erreur}"
        );
        let runs = RunIndex::find().all(&db).await.expect("runs lisibles");
        assert!(runs.is_empty(), "aucun run lancé");
    }

    // ── Exposes : objet-sûreté (verrou structurel, sans comportement) ───────
    // `@VanylineLauncher` est un `RunLauncher` objet-sûr, tenu par `Arc<dyn RunLauncher>` —
    // la coercition ci-dessous ne compile que si le contrat est tenu.
    #[test]
    fn lanceur_est_objet_sur() {
        fn coercion(lanceur: VanylineLauncher) -> Arc<dyn RunLauncher> {
            Arc::new(lanceur)
        }
        // Motif des témoins de miryad-core (`triggers/mod.sdd`) : `black_box` consomme la
        // valeur sans effet — la coercion ne compile que si le contrat est tenu.
        std::hint::black_box(coercion);
    }
}
