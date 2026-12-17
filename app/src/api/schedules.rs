//! Schedules API — lire, poser et retirer la planification d'un workflow de projet
//! (`dsd/app/workflows.md#FR-6`) — contrat : `./schedules.sdd`. handlers montés par
//! `./mod.rs` sous `/projects/{project}/workflows/{id}/schedule`. Le propriétaire de la
//! planification est le propriétaire du workflow (`Must`) ; `PUT` incrémente `revision`, vide
//! `last_error`, écrit puis arme la chaîne — un échec d'armement rend une erreur et laisse la
//! ligne (le démarrage la réarmera).

use axum::Json;
use axum::extract::Path;
use axum::extract::State;
use axum::http::StatusCode;
use chrono::DateTime;
use chrono::Utc;
use serde::Deserialize;
use serde::Serialize;

use crate::AppState;
use crate::api::owners;
use crate::db::entities::project_workflows::{
    Column as ProjectWorkflowColumn, Entity as ProjectWorkflow, Model as ProjectWorkflowModel,
};
use crate::db::entities::projects::Column as ProjectColumn;
use crate::db::entities::projects::Entity as Project;
use crate::db::entities::sandboxes::{Column as SandboxColumn, Entity as Sandbox};
use crate::db::entities::workflow_schedules::{
    ActiveModel as ScheduleActiveModel, Column as ScheduleColumn, Entity as WorkflowSchedule,
    Model as ScheduleModel,
};
use crate::error::AppError;
use crate::workflow::WorkflowRuntime;
use crate::workflow::schedule::armer;
use crate::workflow::schedule::parse_daily_at;
use crate::workflow::schedule::prochaine_echeance;
use miryad_core::auth::AuthUser;
use miryad_core::users::resolve_user;
use sea_orm::ActiveModelTrait;
use sea_orm::ActiveValue::NotSet;
use sea_orm::ActiveValue::Set;
use sea_orm::ColumnTrait;
use sea_orm::EntityTrait;
use sea_orm::QueryFilter;

/// Corps `PUT` (`Exposes`) — `{ every_hours?, daily_at?, sandbox?, enabled }`. Ni
/// `owner_id` ni champ `last_*` : `Must not` — la structure ne les porte pas, serde ignore
/// les champs inconnus du corps (testé : le propriétaire reste celui du workflow).
#[derive(Debug, Deserialize)]
pub struct ScheduleRequest {
    /// Intervalle en heures (1 à 168) — exactement une des deux formes est posée.
    pub every_hours: Option<i32>,
    /// Heure quotidienne `HH:MM` UTC — l'autre branche de l'alternative.
    pub daily_at: Option<String>,
    /// Sandbox de référence (portée sandbox uniquement).
    pub sandbox: Option<String>,
    /// Activation / désactivation de la planification.
    pub enabled: bool,
}

/// Rendu `GET`/`PUT` (`Exposes`) — `@ScheduleView`.
#[derive(Debug, Serialize)]
pub struct ScheduleView {
    /// Intervalle en heures posé, ou absent.
    pub every_hours: Option<i32>,
    /// Heure quotidienne `HH:MM` UTC posée, ou absente.
    pub daily_at: Option<String>,
    /// Sandbox de référence, ou absente.
    pub sandbox: Option<String>,
    /// Planification active ou non.
    pub enabled: bool,
    /// Identifiant de run du dernier lancement planifié réussi.
    pub last_run_id: Option<String>,
    /// Dernier refus ou échec (identifiant + message, sans secret).
    pub last_error: Option<String>,
    /// Prochaine échéance (UTC), ou absente si désactivée ou de forme invalide.
    pub next_at: Option<DateTime<Utc>>,
}

/// Garde moteur commune aux trois routes (convention de la famille `./workflows.rs` :
/// premier appel de chaque handler, AVANT toute lecture de base — `PUT` arme la chaîne).
fn engine(state: &AppState) -> Result<&WorkflowRuntime, AppError> {
    state
        .workflow
        .as_ref()
        .ok_or(AppError::WorkflowEngineNotConfigured)
}

/// Identifiant miryad de l'appelant, ou 404 si aucun Owner n'est lié (même scoping que
/// `./workflows.sdd` : résolution miryad-core puis `vanyline_owner_links`).
async fn owner_id(state: &AppState, user: &AuthUser) -> Result<i32, AppError> {
    let principal = resolve_user(&state.auth.db, &user.subject, user.email.as_deref()).await?;
    if owners::resolve_owner_name(state, principal.id)
        .await?
        .is_none()
    {
        return Err(AppError::WorkflowNotFound);
    }
    Ok(principal.id)
}

/// Le rattachement `id` du projet `project`, POSÉDÉ par `user_id` ; absent, hors projet ou
/// d'autrui ⇒ 404 identique, aucune fuite d'existence (comme `./workflows.sdd`).
async fn load_attach(
    state: &AppState,
    user_id: i32,
    project: &str,
    id: i32,
) -> Result<ProjectWorkflowModel, AppError> {
    ProjectWorkflow::find()
        .filter(ProjectWorkflowColumn::Id.eq(id))
        .filter(ProjectWorkflowColumn::OwnerId.eq(user_id))
        .filter(ProjectWorkflowColumn::ProjectName.eq(project))
        .one(&state.auth.db)
        .await?
        .ok_or(AppError::WorkflowNotFound)
}

/// La sandbox `name` appartient-elle au projet `project` POSÉDÉ par `user_id` (contrôle en
/// base, seule porte sans cluster — le contrôle cluster complet reste celui du lancement) ?
/// Les noms de projets et de sandboxes ne sont pas uniques entre Owners : le projet est
/// d'abord résolu par `name` + `owner_id`, puis la sandbox cherchée par `name` +
/// `project_id` + `owner_id` (Scenario « sandbox homonyme d'un autre utilisateur »).
async fn sandbox_du_projet(
    state: &AppState,
    user_id: i32,
    project: &str,
    sandbox: &str,
) -> Result<bool, AppError> {
    let db = &state.auth.db;
    let Some(prj) = Project::find()
        .filter(ProjectColumn::Name.eq(project))
        .filter(ProjectColumn::OwnerId.eq(user_id))
        .one(db)
        .await?
    else {
        return Ok(false);
    };
    let Some(sbx) = Sandbox::find()
        .filter(SandboxColumn::Name.eq(sandbox))
        .filter(SandboxColumn::ProjectId.eq(prj.id))
        .filter(SandboxColumn::OwnerId.eq(user_id))
        .one(db)
        .await?
    else {
        return Ok(false);
    };
    Ok(sbx.project_id == prj.id)
}

/// Écrit la ligne du rattachement : propriétaire = propriétaire du workflow (`Must`),
/// `last_error` vidé, `revision` incrémentée si la ligne existait (1 sinon). Rend la ligne
/// réécrite.
async fn ecrire(
    state: &AppState,
    attach: &ProjectWorkflowModel,
    every_hours: Option<i32>,
    daily_at: Option<String>,
    sandbox: Option<String>,
    enabled: bool,
) -> Result<ScheduleModel, AppError> {
    let db = &state.auth.db;
    let existante = WorkflowSchedule::find()
        .filter(ScheduleColumn::ProjectWorkflowId.eq(attach.id))
        .one(db)
        .await?;
    let ligne = if let Some(premiere) = existante {
        let revision = premiere.revision.checked_add(1).ok_or_else(|| {
            AppError::InternalError(format!(
                "VNL-INT-001: révision de planification débordée: {}",
                premiere.revision
            ))
        })?;
        ScheduleActiveModel {
            id: Set(premiere.id),
            owner_id: Set(attach.owner_id),
            every_hours: Set(every_hours),
            daily_at: Set(daily_at),
            sandbox_name: Set(sandbox),
            enabled: Set(enabled),
            revision: Set(revision),
            last_error: Set(None),
            ..Default::default()
        }
        .update(db)
        .await?;
        WorkflowSchedule::find_by_id(premiere.id)
            .one(db)
            .await?
            .ok_or(AppError::ScheduleNotFound)?
    } else {
        let inseree = WorkflowSchedule::insert(ScheduleActiveModel {
            id: NotSet,
            owner_id: Set(attach.owner_id),
            project_workflow_id: Set(attach.id),
            every_hours: Set(every_hours),
            daily_at: Set(daily_at),
            sandbox_name: Set(sandbox),
            enabled: Set(enabled),
            revision: Set(1),
            ..Default::default()
        })
        .exec(db)
        .await?;
        WorkflowSchedule::find_by_id(inseree.last_insert_id)
            .one(db)
            .await?
            .ok_or(AppError::ScheduleNotFound)?
    };
    Ok(ligne)
}

/// Rendu `@ScheduleView` d'une ligne : `next_at` calculé uniquement si active.
fn vue(ligne: &ScheduleModel) -> ScheduleView {
    let next_at = if ligne.enabled {
        prochaine_echeance(ligne, Utc::now())
    } else {
        None
    };
    ScheduleView {
        every_hours: ligne.every_hours,
        daily_at: ligne.daily_at.clone(),
        sandbox: ligne.sandbox_name.clone(),
        enabled: ligne.enabled,
        last_run_id: ligne.last_run_id.clone(),
        last_error: ligne.last_error.clone(),
        next_at,
    }
}

/// `GET /projects/{project}/workflows/{id}/schedule` — 200 `@ScheduleView` ou 404
/// `VNL-APP-SCH-001` (aucune planification).
pub async fn get_schedule(
    State(state): State<AppState>,
    user: AuthUser,
    Path((project, id)): Path<(String, i32)>,
) -> Result<Json<ScheduleView>, AppError> {
    engine(&state)?;
    let user_id = owner_id(&state, &user).await?;
    let attach = load_attach(&state, user_id, &project, id).await?;
    let ligne = WorkflowSchedule::find()
        .filter(ScheduleColumn::ProjectWorkflowId.eq(attach.id))
        .one(&state.auth.db)
        .await?
        .ok_or(AppError::ScheduleNotFound)?;
    Ok(Json(vue(&ligne)))
}

/// `PUT /projects/{project}/workflows/{id}/schedule` — corps `@ScheduleRequest` ; écrit puis
/// arme ; un échec d'armement rend une erreur et laisse la ligne (`Must`).
pub async fn put_schedule(
    State(state): State<AppState>,
    user: AuthUser,
    Path((project, id)): Path<(String, i32)>,
    Json(body): Json<ScheduleRequest>,
) -> Result<Json<ScheduleView>, AppError> {
    engine(&state)?;
    let user_id = owner_id(&state, &user).await?;
    let attach = load_attach(&state, user_id, &project, id).await?;
    // (1) forme — exactement un de `every_hours` et `daily_at`, valeurs valides
    // (`Raises` : `VNL-APP-SCH-002`, 422).
    match (body.every_hours, body.daily_at.as_deref()) {
        (Some(hours), None) if (1..=168).contains(&hours) => {}
        (None, Some(daily_at)) if parse_daily_at(daily_at).is_some() => {}
        _ => return Err(AppError::ScheduleFormInvalid),
    }
    // (2) portée — sandbox du projet (portée sandbox) ou rien (portée projet)
    // (`Raises` : `VNL-APP-SCH-003`, 422). Contrôle en base : le contrôle cluster
    // complet reste celui du lancement (`../workflow/schedule.sdd`).
    let sandbox = match attach.scope.as_str() {
        "project" => {
            if body.sandbox.is_some() {
                return Err(AppError::ScheduleSandboxMismatch);
            }
            None
        }
        "sandbox" => {
            let name = body
                .sandbox
                .as_deref()
                .ok_or(AppError::ScheduleSandboxMismatch)?;
            if !sandbox_du_projet(&state, user_id, &project, name).await? {
                return Err(AppError::ScheduleSandboxMismatch);
            }
            Some(name.to_string())
        }
        other => return Err(AppError::WorkflowUnknownScope(other.to_string())),
    };
    // (3) écriture de la ligne (propriétaire = propriétaire du workflow, `Must`), puis
    // armement de la chaîne — un échec d'armement rend une erreur et laisse la ligne.
    let ligne = ecrire(
        &state,
        &attach,
        body.every_hours,
        body.daily_at,
        sandbox,
        body.enabled,
    )
    .await?;
    armer(&state, &ligne).await?;
    Ok(Json(vue(&ligne)))
}

/// `DELETE /projects/{project}/workflows/{id}/schedule` — 204 ; idempotent (aucune ligne à
/// retirer ⇒ 204, le 404 de la spec ne porte que sur le workflow et le projet d'autrui). La
/// chaîne armée s'arrête d'elle-même : sa clé ne trouve plus de ligne
/// (`../workflow/schedule.sdd`, `Handles`).
pub async fn delete_schedule(
    State(state): State<AppState>,
    user: AuthUser,
    Path((project, id)): Path<(String, i32)>,
) -> Result<StatusCode, AppError> {
    engine(&state)?;
    let user_id = owner_id(&state, &user).await?;
    let attach = load_attach(&state, user_id, &project, id).await?;
    WorkflowSchedule::delete_many()
        .filter(ScheduleColumn::ProjectWorkflowId.eq(attach.id))
        .exec(&state.auth.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Tests — dérivés des Scenarios de `./schedules.sdd`
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {

    use super::*;
    use crate::config::Config;
    use crate::db::entities::owner_links::{
        ActiveModel as OwnerLinkActiveModel, Entity as OwnerLink,
    };
    use crate::db::entities::projects::ActiveModel as ProjectActiveModel;
    use crate::db::entities::projects::Column as ProjectColumn;
    use crate::db::entities::sandboxes::ActiveModel as SandboxActiveModel;
    use crate::db::entities::workflow_schedules::Model as ScheduleModeleLu;
    use crate::db::test_support::real_db;
    use crate::workflow::runtime::{WorkflowConfigApp, start_with};
    use axum::response::IntoResponse;
    use sea_orm::{ConnectionTrait, DatabaseConnection, Statement};
    use std::sync::Arc;
    use std::time::Duration;

    // ── Harnais ─────────────────────────────────────────────────────────────

    /// Faux Restate minimal (motif des faux serveurs du crate) : `POST /deployments` pour
    /// l'enregistrement du moteur, `POST /Periodic/{clé}/start/send` CAPTURÉ (armement du
    /// `PUT`).
    #[derive(Clone)]
    struct FauxRestate {
        armements: Arc<std::sync::Mutex<Vec<String>>>,
    }

    async fn spawn_faux_restate() -> (String, FauxRestate) {
        let armements = Arc::new(std::sync::Mutex::new(Vec::new()));
        let captures = armements.clone();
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
                "/Periodic/{key}/start/send",
                axum::routing::post(move |uri: axum::extract::OriginalUri| {
                    let armements = captures.clone();
                    async move {
                        armements.lock().unwrap().push(uri.path().to_string());
                        (axum::http::StatusCode::OK, "{}".to_string())
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (format!("http://{addr}"), FauxRestate { armements })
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
            miryad_core::workflow::StepRegistry::new(),
            Duration::from_mins(45),
            Duration::from_millis(20),
            Duration::from_millis(50),
        )
        .await
        .expect("moteur de test démarré")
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
            widgets: crate::widgets::runtime::WidgetRuntime::pour_tests(),
        }
    }

    fn user(subject: &str) -> AuthUser {
        AuthUser {
            subject: subject.to_string(),
            email: Some(format!("{subject}@example.com")),
            id_token: format!("id-token-{subject}"),
        }
    }

    async fn seed_utilisateur(db: &DatabaseConnection, sujet: &str) -> i32 {
        miryad_core::users::resolve_user(db, sujet, Some(&format!("{sujet}@example.com")))
            .await
            .expect("utilisateur résolu")
            .id
    }

    async fn seed_lien_proprietaire(db: &DatabaseConnection, user_id: i32, nom: &str) {
        OwnerLink::insert(OwnerLinkActiveModel {
            id: NotSet,
            user_id: Set(user_id),
            k8s_owner_name: Set(Some(nom.to_string())),
        })
        .exec(db)
        .await
        .expect("lien propriétaire inséré");
    }

    /// Définition rhai + rattachement `vanyline_project_workflows` à la portée donnée ; rend
    /// l'identifiant du rattachement.
    async fn seed_rattachement(
        db: &DatabaseConnection,
        owner_id: i32,
        sujet: &str,
        portee: &str,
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
            [owner_id.into(), definition.into(), portee.into()],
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

    /// Projet + sandbox en base (le contrôle d'appartenance du `PUT` est en base).
    async fn seed_projet_sandbox(
        db: &DatabaseConnection,
        owner_id: i32,
        projet: &str,
        sandbox: &str,
    ) {
        Project::insert(ProjectActiveModel {
            id: NotSet,
            owner_id: Set(owner_id),
            name: Set(projet.to_string()),
            missing_since: NotSet,
            created_at: NotSet,
        })
        .exec(db)
        .await
        .expect("projet inséré");
        let projet_id: i32 = Project::find()
            .filter(ProjectColumn::Name.eq(projet))
            .one(db)
            .await
            .expect("projet selectable")
            .expect("projet existe")
            .id;
        Sandbox::insert(SandboxActiveModel {
            id: NotSet,
            owner_id: Set(owner_id),
            project_id: Set(projet_id),
            name: Set(sandbox.to_string()),
            cr_name: Set(format!("{projet}-{sandbox}")),
            missing_since: NotSet,
            created_at: NotSet,
        })
        .exec(db)
        .await
        .expect("sandbox insérée");
    }

    /// État de test : alice et bob liés à leur Owner, moteur branché sur le faux Restate.
    async fn etat_semence() -> (AppState, i32, i32) {
        let db = real_db().await;
        let alice = seed_utilisateur(&db, "alice").await;
        let bob = seed_utilisateur(&db, "bob").await;
        seed_lien_proprietaire(&db, alice, "alice").await;
        seed_lien_proprietaire(&db, bob, "bob").await;
        let (base, _faux) = spawn_faux_restate().await;
        let mut state = etat(db);
        state.workflow = Some(moteur_de_test(&base).await);
        (state, alice, bob)
    }

    async fn get(
        state: &AppState,
        who: &str,
        project: &str,
        id: i32,
    ) -> Result<ScheduleView, AppError> {
        get_schedule(
            State(state.clone()),
            user(who),
            Path((project.to_string(), id)),
        )
        .await
        .map(|Json(v)| v)
    }

    async fn put(
        state: &AppState,
        who: &str,
        project: &str,
        id: i32,
        body: serde_json::Value,
    ) -> Result<ScheduleView, AppError> {
        let requete: ScheduleRequest =
            serde_json::from_value(body).expect("corps de fixture désérialisable");
        put_schedule(
            State(state.clone()),
            user(who),
            Path((project.to_string(), id)),
            Json(requete),
        )
        .await
        .map(|Json(v)| v)
    }

    async fn remove(
        state: &AppState,
        who: &str,
        project: &str,
        id: i32,
    ) -> Result<StatusCode, AppError> {
        delete_schedule(
            State(state.clone()),
            user(who),
            Path((project.to_string(), id)),
        )
        .await
    }

    /// Rendu d'une erreur : statut + corps (marqueur vérifiable).
    async fn render(err: AppError) -> (StatusCode, String) {
        let (parts, body) = err.into_response().into_parts();
        let bytes = axum::body::to_bytes(body, usize::MAX)
            .await
            .expect("corps lisible");
        (parts.status, String::from_utf8_lossy(&bytes).into_owned())
    }

    async fn ligne_de(state: &AppState, workflow: i32) -> Option<ScheduleModeleLu> {
        WorkflowSchedule::find()
            .filter(ScheduleColumn::ProjectWorkflowId.eq(workflow))
            .one(&state.auth.db)
            .await
            .expect("ligne selectable")
    }

    // ── Scenario: poser puis relire ─────────────────────────────────────────

    #[tokio::test]
    async fn poser_puis_relire() {
        let (state, alice, _bob) = etat_semence().await;
        let workflow = seed_rattachement(&state.auth.db, alice, "alice", "project").await;

        let pose = put(
            &state,
            "alice",
            "demo",
            workflow,
            serde_json::json!({"daily_at": "03:00", "enabled": true}),
        )
        .await
        .expect("le PUT d'une forme valide pose la planification");
        assert!(pose.next_at.is_some(), "la prochaine échéance est rendue");
        assert_eq!(pose.daily_at.as_deref(), Some("03:00"));
        assert!(pose.enabled);

        let lu = get(&state, "alice", "demo", workflow)
            .await
            .expect("le GET relit la planification");
        assert_eq!(
            lu.daily_at, pose.daily_at,
            "GET relit la même planification"
        );
        assert_eq!(lu.every_hours, pose.every_hours);
        assert_eq!(lu.sandbox, pose.sandbox);
        assert_eq!(lu.enabled, pose.enabled);
        assert_eq!(lu.last_run_id, pose.last_run_id);
        assert_eq!(lu.last_error, pose.last_error);
        assert!(lu.next_at.is_some(), "GET rend la prochaine échéance");

        let ligne = ligne_de(&state, workflow)
            .await
            .expect("ligne posée en base");
        assert_eq!(
            ligne.owner_id, alice,
            "le propriétaire est celui du workflow"
        );
        assert_eq!(ligne.revision, 1, "première écriture : révision 1");
        assert!(ligne.last_error.is_none());

        // Une seconde écriture incrémente la révision et vide `last_error`.
        WorkflowSchedule::update_many()
            .filter(ScheduleColumn::ProjectWorkflowId.eq(workflow))
            .col_expr(
                ScheduleColumn::LastError,
                sea_orm::sea_query::Expr::value(Some("VNL-WFA-002: workflow not found")),
            )
            .exec(&state.auth.db)
            .await
            .expect("erreur programmée");
        let repose = put(
            &state,
            "alice",
            "demo",
            workflow,
            serde_json::json!({"every_hours": 6, "enabled": false}),
        )
        .await
        .expect("le PUT d'une autre forme valide repositionne");
        assert_eq!(repose.every_hours, Some(6));
        assert!(!repose.enabled);
        assert!(
            repose.next_at.is_none(),
            "désactivée : pas de prochaine échéance"
        );
        let ligne = ligne_de(&state, workflow).await.expect("ligne reposée");
        assert_eq!(ligne.revision, 2, "chaque écriture incrémente la révision");
        assert!(ligne.last_error.is_none(), "last_error vidé par l'écriture");
    }

    // ── Scenario: formes refusées ───────────────────────────────────────────

    #[tokio::test]
    async fn formes_refusees() {
        let (state, alice, _bob) = etat_semence().await;
        let workflow = seed_rattachement(&state.auth.db, alice, "alice", "project").await;

        for corps in [
            serde_json::json!({"every_hours": 6, "daily_at": "03:00", "enabled": true}),
            serde_json::json!({"enabled": true}),
            serde_json::json!({"every_hours": 0, "enabled": true}),
            serde_json::json!({"every_hours": 169, "enabled": true}),
            serde_json::json!({"daily_at": "25:00", "enabled": true}),
            serde_json::json!({"daily_at": "3:00", "enabled": true}),
        ] {
            let err = put(&state, "alice", "demo", workflow, corps.clone())
                .await
                .expect_err("forme refusée");
            let (statut, rendu) = render(err).await;
            assert_eq!(statut, StatusCode::UNPROCESSABLE_ENTITY, "corps {corps}");
            assert!(
                rendu.contains("VNL-APP-SCH-002"),
                "corps {corps} : marqueur attendu dans {rendu}"
            );
        }
        assert!(
            ligne_de(&state, workflow).await.is_none(),
            "aucune forme refusée n'écrit de ligne"
        );
    }

    // ── Scenario: portée sandbox ────────────────────────────────────────────

    #[tokio::test]
    async fn portee_sandbox() {
        let (state, alice, _bob) = etat_semence().await;
        let workflow = seed_rattachement(&state.auth.db, alice, "alice", "sandbox").await;
        seed_projet_sandbox(&state.auth.db, alice, "demo", "main").await;
        seed_projet_sandbox(&state.auth.db, alice, "autre", "externe").await;

        // Portée sandbox sans `sandbox` ⇒ 422 SCH-003.
        let err = put(
            &state,
            "alice",
            "demo",
            workflow,
            serde_json::json!({"every_hours": 6, "enabled": true}),
        )
        .await
        .expect_err("sandbox obligatoire en portée sandbox");
        let (statut, rendu) = render(err).await;
        assert_eq!(statut, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(rendu.contains("VNL-APP-SCH-003"), "rendu {rendu}");

        // Sandbox d'un AUTRE projet ⇒ 422 SCH-003.
        let err = put(
            &state,
            "alice",
            "demo",
            workflow,
            serde_json::json!({"every_hours": 6, "sandbox": "externe", "enabled": true}),
        )
        .await
        .expect_err("sandbox d'un autre projet refusée");
        let (statut, rendu) = render(err).await;
        assert_eq!(statut, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(rendu.contains("VNL-APP-SCH-003"), "rendu {rendu}");

        // Sandbox du projet ⇒ 200.
        let pose = put(
            &state,
            "alice",
            "demo",
            workflow,
            serde_json::json!({"every_hours": 6, "sandbox": "main", "enabled": true}),
        )
        .await
        .expect("sandbox du projet acceptée");
        assert_eq!(pose.sandbox.as_deref(), Some("main"));

        // Portée projet avec `sandbox` au corps ⇒ 422 SCH-003.
        let projet = seed_rattachement(&state.auth.db, alice, "alice-projet", "project").await;
        let err = put(
            &state,
            "alice",
            "demo",
            projet,
            serde_json::json!({"every_hours": 6, "sandbox": "main", "enabled": true}),
        )
        .await
        .expect_err("sandbox refusée sur une portée projet");
        let (statut, rendu) = render(err).await;
        assert_eq!(statut, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(rendu.contains("VNL-APP-SCH-003"), "rendu {rendu}");
    }

    // ── Scenario: sandbox homonyme d'un autre utilisateur ───────────────────────

    #[tokio::test]
    async fn sandbox_homonyme_d_un_autre_utilisateur() {
        let (state, alice, bob) = etat_semence().await;
        // Bob a une sandbox `web` dans son propre projet `demo` (semé en premier :
        // `seed_projet_sandbox` résout le projet par nom seul).
        seed_projet_sandbox(&state.auth.db, bob, "demo", "web").await;
        // Ana a un projet `demo` homonyme, SANS sandbox `web`.
        Project::insert(ProjectActiveModel {
            id: NotSet,
            owner_id: Set(alice),
            name: Set("demo".to_string()),
            missing_since: NotSet,
            created_at: NotSet,
        })
        .exec(&state.auth.db)
        .await
        .expect("projet d'Ana inséré");
        let workflow = seed_rattachement(&state.auth.db, alice, "alice", "sandbox").await;

        // Ana pose un workflow de portée sandbox avec `sandbox: "web"` : la sandbox
        // homonyme de Bob ne doit pas être ramenée (contrôle restreint à l'appelant et
        // au projet : `owner_id` + `project_id`).
        let err = put(
            &state,
            "alice",
            "demo",
            workflow,
            serde_json::json!({"every_hours": 6, "sandbox": "web", "enabled": true}),
        )
        .await
        .expect_err("la sandbox homonyme de Bob ne doit pas être acceptée pour Ana");
        let (statut, rendu) = render(err).await;
        assert_eq!(statut, StatusCode::UNPROCESSABLE_ENTITY, "rendu {rendu}");
        assert!(rendu.contains("VNL-APP-SCH-003"), "rendu {rendu}");
        assert!(
            ligne_de(&state, workflow).await.is_none(),
            "aucune ligne écrite pour une sandbox refusée"
        );
    }

    // ── Scenario: le workflow d'autrui ──────────────────────────────────────

    #[tokio::test]
    async fn le_workflow_d_autrui() {
        let (state, _alice, bob) = etat_semence().await;
        let workflow = seed_rattachement(&state.auth.db, bob, "bob", "project").await;

        let err = get(&state, "alice", "demo", workflow)
            .await
            .expect_err("GET sur le workflow d'autrui");
        assert_eq!(render(err).await.0, StatusCode::NOT_FOUND);

        let err = put(
            &state,
            "alice",
            "demo",
            workflow,
            serde_json::json!({"every_hours": 6, "enabled": true}),
        )
        .await
        .expect_err("PUT sur le workflow d'autrui");
        assert_eq!(render(err).await.0, StatusCode::NOT_FOUND);

        let err = remove(&state, "alice", "demo", workflow)
            .await
            .expect_err("DELETE sur le workflow d'autrui");
        assert_eq!(render(err).await.0, StatusCode::NOT_FOUND);

        assert!(
            ligne_de(&state, workflow).await.is_none(),
            "aucune planification posée sur le workflow d'autrui"
        );
    }

    // ── Garde moteur (convention de la famille `./workflows.sdd`) ───────────

    #[tokio::test]
    async fn garde_moteur_sans_engine() {
        let db = real_db().await;
        let alice = seed_utilisateur(&db, "alice").await;
        seed_lien_proprietaire(&db, alice, "alice").await;
        let workflow = seed_rattachement(&db, alice, "alice", "project").await;
        let state = etat(db);
        assert!(state.workflow.is_none(), "moteur non configuré");

        let err = get(&state, "alice", "demo", workflow)
            .await
            .expect_err("GET sans moteur");
        assert_eq!(render(err).await.0, StatusCode::SERVICE_UNAVAILABLE);

        let err = put(
            &state,
            "alice",
            "demo",
            workflow,
            serde_json::json!({"every_hours": 6, "enabled": true}),
        )
        .await
        .expect_err("PUT sans moteur");
        assert_eq!(render(err).await.0, StatusCode::SERVICE_UNAVAILABLE);

        let err = remove(&state, "alice", "demo", workflow)
            .await
            .expect_err("DELETE sans moteur");
        assert_eq!(render(err).await.0, StatusCode::SERVICE_UNAVAILABLE);
    }

    // ── Must not : ni `owner_id`, ni champ `last_*` accepté ─────────────────

    #[tokio::test]
    async fn le_corps_n_ecrit_ni_proprietaire_ni_champs_last() {
        let (state, alice, _bob) = etat_semence().await;
        let workflow = seed_rattachement(&state.auth.db, alice, "alice", "project").await;

        let pose = put(
            &state,
            "alice",
            "demo",
            workflow,
            serde_json::json!({
                "every_hours": 6,
                "enabled": true,
                "owner_id": 999_999,
                "last_run_id": "usurpe",
                "last_error": "usurpee",
                "last_due_ms": 1,
            }),
        )
        .await
        .expect("champs inconnus ignorés par serde");
        assert_eq!(pose.last_run_id, None, "last_run_id non écrasable");
        assert_eq!(pose.last_error, None, "last_error non écrasable");
        let ligne = ligne_de(&state, workflow).await.expect("ligne posée");
        assert_eq!(
            ligne.owner_id, alice,
            "le propriétaire reste celui du workflow, jamais celui du corps"
        );
        assert_eq!(ligne.last_run_id, None);
        assert_eq!(ligne.last_error, None);
        assert_eq!(ligne.last_due_ms, None);
    }

    // ── Must : échec d'armement ⇒ erreur rendue, ligne conservée ────────────

    #[tokio::test]
    async fn armement_echoue_laisse_la_ligne() {
        let db = real_db().await;
        let alice = seed_utilisateur(&db, "alice").await;
        seed_lien_proprietaire(&db, alice, "alice").await;
        let workflow = seed_rattachement(&db, alice, "alice", "project").await;

        // Port lié puis relâché : rien n'écoute — l'ingress du moteur est injoignable.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let injoignable = format!("http://127.0.0.1:{port}");
        let mut state = etat(db.clone());
        state.workflow = Some(
            start_with(
                WorkflowConfigApp {
                    admin_url: injoignable.clone(),
                    ingress_url: injoignable,
                    deployment_url: "http://vanyline.test:9410".to_string(),
                    listen: "127.0.0.1:0".to_string(),
                },
                miryad_core::workflow::StepRegistry::new(),
                Duration::from_mins(45),
                Duration::from_millis(20),
                Duration::from_millis(50),
            )
            .await
            .expect("moteur démarré (l'enregistrement échoue en arrière-plan)"),
        );

        let err = put(
            &state,
            "alice",
            "demo",
            workflow,
            serde_json::json!({"every_hours": 6, "enabled": true}),
        )
        .await
        .expect_err("l'armement échoue : Restate injoignable");
        let (statut, rendu) = render(err).await;
        assert_eq!(statut, StatusCode::SERVICE_UNAVAILABLE, "rendu {rendu}");

        let ligne = ligne_de(&state, workflow)
            .await
            .expect("la ligne est conservée malgré l'échec d'armement");
        assert_eq!(ligne.revision, 1);
        assert!(ligne.enabled);
    }

    // ── DELETE : retire la ligne, idempotent ────────────────────────────────

    #[tokio::test]
    async fn delete_retire_la_planification() {
        let (state, alice, _bob) = etat_semence().await;
        let workflow = seed_rattachement(&state.auth.db, alice, "alice", "project").await;
        put(
            &state,
            "alice",
            "demo",
            workflow,
            serde_json::json!({"every_hours": 6, "enabled": true}),
        )
        .await
        .expect("planification posée");

        assert_eq!(
            remove(&state, "alice", "demo", workflow)
                .await
                .expect("DELETE d'une planification posée"),
            StatusCode::NO_CONTENT
        );
        assert!(ligne_de(&state, workflow).await.is_none(), "ligne retirée");

        // Idempotent : retirer une fois de plus rend 204 (le 404 de la spec ne porte que
        // sur le workflow et le projet d'autrui).
        assert_eq!(
            remove(&state, "alice", "demo", workflow)
                .await
                .expect("DELETE idempotent"),
            StatusCode::NO_CONTENT
        );
    }

    // ── GET sans planification ⇒ 404 SCH-001 ────────────────────────────────

    #[tokio::test]
    async fn get_sans_planification_rend_404() {
        let (state, alice, _bob) = etat_semence().await;
        let workflow = seed_rattachement(&state.auth.db, alice, "alice", "project").await;
        let err = get(&state, "alice", "demo", workflow)
            .await
            .expect_err("aucune planification");
        let (statut, rendu) = render(err).await;
        assert_eq!(statut, StatusCode::NOT_FOUND);
        assert!(rendu.contains("VNL-APP-SCH-001"), "rendu {rendu}");
    }

    // ── L'armement du PUT porte la clé de la ligne écrite ───────────────────

    #[tokio::test]
    async fn le_put_arme_la_chaine_de_la_ligne_ecrite() {
        let db = real_db().await;
        let alice = seed_utilisateur(&db, "alice").await;
        seed_lien_proprietaire(&db, alice, "alice").await;
        let workflow = seed_rattachement(&db, alice, "alice", "project").await;
        let (base, faux) = spawn_faux_restate().await;
        let mut state = etat(db);
        state.workflow = Some(moteur_de_test(&base).await);

        put(
            &state,
            "alice",
            "demo",
            workflow,
            serde_json::json!({"daily_at": "03:00", "enabled": true}),
        )
        .await
        .expect("planification posée");

        let ligne = ligne_de(&state, workflow).await.expect("ligne posée");
        let armements = faux.armements.lock().unwrap();
        assert_eq!(
            armements.as_slice(),
            [format!("/Periodic/vnl-wf:{}:1/start/send", ligne.id)],
            "l'armement porte la clé `vnl-wf:<id>:<revision>` de la ligne écrite"
        );
    }
}
