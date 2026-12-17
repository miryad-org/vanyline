//! Tâche récurrente branchée sur l'horloge durable de miryad-core (`PeriodicJob`, préfixe
//! `vnl-wf`) qui lance les workflows planifiés (`dsd/app/workflows.md#FR-6`, `FR-7`) — contrat :
//! `./schedule.sdd`. Aucun utilisateur n'est présent : le run agit sous l'identité du
//! PROPRIÉTAIRE du workflow, droits revérifiés à chaque échéance (`Must`), jamais à partir d'une
//! décision mise en cache.

use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use miryad_core::auth::AuthUser;
use miryad_core::users::user::Entity as UserEntity;
use miryad_core::workflow::periodic::JobUnavailable;
use miryad_core::workflow::{PeriodicJob, WorkflowError, start_periodic};
use sea_orm::{ActiveModelTrait, ActiveValue::Set, ColumnTrait, EntityTrait, QueryFilter};

use crate::api::workflows::launch_workflow;
use crate::db::entities::project_workflows::Entity as ProjectWorkflow;
use crate::db::entities::workflow_schedules::{
    ActiveModel as ScheduleActiveModel, Column as ScheduleColumn, Entity as WorkflowSchedule,
    Model as ScheduleModel,
};
use crate::workflow::status::RestateAdmin;
use crate::{AppState, error::AppError};

/// Préfixe de clé servi par [`ScheduleJob`] (`schedule.sdd`, `Exposes`) — grammaire
/// `[a-z0-9-]` de miryad-core, sans `:`.
pub const PREFIXE: &str = "vnl-wf";

/// `@cle(schedule)` — `"vnl-wf:<id>:<revision>"` : la révision borne les chaînes périmées
/// (`schedule.sdd`, `Handles` — une modification arme une nouvelle clé).
#[must_use]
pub fn cle(schedule: &ScheduleModel) -> String {
    format!("{PREFIXE}:{}:{}", schedule.id, schedule.revision)
}

/// Décompose une clé `"vnl-wf:<id>:<revision>"` ; `None` si mal formée ou d'un autre préfixe.
pub(crate) fn parse_cle(cle: &str) -> Option<(i32, i32)> {
    let mut parties = cle.split(':');
    if parties.next()? != PREFIXE {
        return None;
    }
    let id = parties.next()?.parse().ok()?;
    let revision = parties.next()?.parse().ok()?;
    if parties.next().is_some() {
        return None;
    }
    Some((id, revision))
}

/// `@prochaine_echeance(schedule, maintenant)` — fonction pure : `every_hours` → maintenant plus
/// N heures ; `daily_at` → la prochaine occurrence de `HH:MM` UTC strictement après
/// maintenant. `None` si la ligne est d'une forme invalide (ni l'un ni l'autre, les deux,
/// valeurs hors plage) — l'horloge arrête alors la chaîne.
#[must_use]
pub fn prochaine_echeance(
    schedule: &ScheduleModel,
    maintenant: DateTime<Utc>,
) -> Option<DateTime<Utc>> {
    match (schedule.every_hours, schedule.daily_at.as_deref()) {
        (Some(hours), None) => {
            if !(1..=168).contains(&hours) {
                return None;
            }
            let pas = chrono::Duration::try_hours(i64::from(hours))?;
            maintenant.checked_add_signed(pas)
        }
        (None, Some(daily_at)) => {
            let (heure, minute) = parse_daily_at(daily_at)?;
            let du_jour = maintenant
                .date_naive()
                .and_hms_opt(heure, minute, 0)?
                .and_utc();
            if du_jour > maintenant {
                Some(du_jour)
            } else {
                // Strictement après maintenant : à l'heure pile, c'est demain.
                du_jour.checked_add_signed(chrono::Duration::days(1))
            }
        }
        _ => None,
    }
}

/// Parse strict `HH:MM` (deux chiffres, heure ≤ 23, minute ≤ 59) ; `None` sinon.
/// `pub(crate)` : consommé par `../../api/schedules.sdd` (validation du corps `PUT`,
/// marqueur `VNL-APP-SCH-002`) — même grammaire, jamais dupliquée.
pub(crate) fn parse_daily_at(daily_at: &str) -> Option<(u32, u32)> {
    let octets = daily_at.as_bytes();
    if octets.len() != 5 || octets[2] != b':' {
        return None;
    }
    let deux_chiffres = |tranche: &[u8]| -> Option<u32> {
        if tranche.len() != 2 || !tranche.iter().all(u8::is_ascii_digit) {
            return None;
        }
        std::str::from_utf8(tranche).ok()?.parse().ok()
    };
    let heure = deux_chiffres(&octets[0..2])?;
    let minute = deux_chiffres(&octets[3..5])?;
    if heure > 23 || minute > 59 {
        return None;
    }
    Some((heure, minute))
}

/// La ligne de planification `id`, ou `None` si absente ; erreur de base propagée.
async fn charger(state: &AppState, id: i32) -> Result<Option<ScheduleModel>, sea_orm::DbErr> {
    WorkflowSchedule::find_by_id(id).one(&state.auth.db).await
}

/// Relecture du `tick` avec ses conditions d'arrêt (`schedule.sdd`, `Handles`) : `None` si le
/// tick est ignoré — clé mal formée, ligne absente, désactivée, révision périmée ou échéance
/// déjà servie (`last_due_ms`).
async fn relecture_tick(
    state: &AppState,
    key: &str,
    due_ms: i64,
) -> Result<Option<ScheduleModel>, JobUnavailable> {
    let Some((id, revision)) = parse_cle(key) else {
        tracing::warn!(key = %key, "vnl-wf: clé mal formée, tick ignoré");
        return Ok(None);
    };
    let Some(ligne) = charger(state, id).await.map_err(|e| indisponible(&e))? else {
        tracing::warn!(key = %key, id, "vnl-wf: ligne absente, tick ignoré");
        return Ok(None);
    };
    if !ligne.enabled || ligne.revision != revision {
        tracing::warn!(
            key = %key, id,
            "vnl-wf: ligne désactivée ou révision périmée, tick ignoré"
        );
        return Ok(None);
    }
    if ligne.last_due_ms == Some(due_ms) {
        tracing::debug!(key = %key, id, due_ms, "vnl-wf: échéance déjà servie");
        return Ok(None);
    }
    Ok(Some(ligne))
}

/// Base indisponible : `JobUnavailable` (l'horloge relit plus tard, la chaîne n'est pas
/// rompue) — la panne est journalisée, jamais propagée en panic.
fn indisponible(erreur: &sea_orm::DbErr) -> JobUnavailable {
    tracing::warn!("vnl-wf: base indisponible: {erreur}");
    JobUnavailable
}

/// `@armer(state, schedule)` — démarre la chaîne de cette clé (`start_periodic`, idempotent).
///
/// # Errors
///
/// [`AppError::WorkflowEngineNotConfigured`] si le moteur n'est pas configuré ;
/// [`AppError::WorkflowEngineUnavailable`] si Restate est injoignable ou refuse ;
/// [`AppError::InternalError`] si la clé ou la config est invalide (bug, jamais l'état d'une
/// ligne).
pub async fn armer(state: &AppState, schedule: &ScheduleModel) -> Result<(), AppError> {
    let runtime = state
        .workflow
        .as_ref()
        .ok_or(AppError::WorkflowEngineNotConfigured)?;
    start_periodic(&runtime.restate_config(), runtime.http(), &cle(schedule))
        .await
        .map_err(|e| match e {
            WorkflowError::InvalidConfig(cause) => {
                AppError::InternalError(format!("configuration d'armement invalide: {cause}"))
            }
            autre => AppError::WorkflowEngineUnavailable(autre.to_string()),
        })
}

/// `@armer_toutes(state)` — au démarrage, arme chaque planification active (best-effort : un
/// échec est journalisé, les autres pourchassés — la montée de la base réarmera au redémarrage
/// suivant, `../../api/schedules.sdd` `Must`).
pub async fn armer_toutes(state: &AppState) {
    let actives = match WorkflowSchedule::find()
        .filter(ScheduleColumn::Enabled.eq(true))
        .all(&state.auth.db)
        .await
    {
        Ok(lignes) => lignes,
        Err(erreur) => {
            tracing::warn!("vnl-wf: lecture des planifications actives impossible: {erreur}");
            return;
        }
    };
    for ligne in actives {
        if let Err(erreur) = armer(state, &ligne).await {
            tracing::warn!(
                id = ligne.id,
                "vnl-wf: armement de la planification refusé: {erreur}"
            );
        }
    }
}

/// `@ScheduleJob` — la [`PeriodicJob`] de préfixe `vnl-wf` : porte l'`AppState` pour relire la
/// ligne à chaque échéance et lancer sous l'identité du propriétaire.
pub struct ScheduleJob {
    /// État de l'app (base + moteur) — cloné au câblage (`runtime.rs`).
    pub state: AppState,
}

#[async_trait]
impl PeriodicJob for ScheduleJob {
    fn prefix(&self) -> &'static str {
        PREFIXE
    }

    /// Délai jusqu'à la prochaine échéance ; `None` (la chaîne s'arrête) si la ligne est
    /// absente, désactivée, d'une révision périmée ou d'une forme invalide ;
    /// `JobUnavailable` si la base est momentanément inconnue (`schedule.sdd`, `Handles`).
    async fn interval(&self, key: &str) -> Result<Option<Duration>, JobUnavailable> {
        let Some((id, revision)) = parse_cle(key) else {
            tracing::warn!(key = %key, "vnl-wf: clé mal formée, la chaîne s'arrête");
            return Ok(None);
        };
        let Some(ligne) = charger(&self.state, id)
            .await
            .map_err(|e| indisponible(&e))?
        else {
            tracing::warn!(key = %key, id, "vnl-wf: ligne absente, la chaîne s'arrête");
            return Ok(None);
        };
        if !ligne.enabled {
            tracing::warn!(key = %key, id, "vnl-wf: planification désactivée, la chaîne s'arrête");
            return Ok(None);
        }
        if ligne.revision != revision {
            tracing::warn!(
                key = %key, id, revision_ligne = ligne.revision,
                "vnl-wf: révision périmée, la chaîne s'arrête"
            );
            return Ok(None);
        }
        let Some(echeance) = prochaine_echeance(&ligne, Utc::now()) else {
            tracing::warn!(key = %key, id, "vnl-wf: forme de ligne invalide, la chaîne s'arrête");
            return Ok(None);
        };
        if let Ok(delai) = echeance.signed_duration_since(Utc::now()).to_std() {
            Ok(Some(delai))
        } else {
            // Inatteignable (`prochaine_echeance` est strictement dans le futur) :
            // arrêt défensif plutôt qu'un `send_after` négatif.
            tracing::warn!(key = %key, id, "vnl-wf: échéance passée, la chaîne s'arrête");
            Ok(None)
        }
    }

    /// Le travail de l'échéance `due_ms` : relit la ligne (mêmes conditions d'arrêt), note
    /// `last_due_ms` AVANT de lancer (au plus une fois par échéance, quitte à en manquer une
    /// sur une panne — `Must not` « rattraper en rafale »), puis lance sous l'identité du
    /// PROPRIÉTAIRE (`schedule.sdd`, `Handles`). Un refus ou un échec de lancement est visible
    /// dans `last_error` (identifiant + message, sans secret) ; la planification reste active.
    /// Utilisateur supprimé : la planification est désactivée, pas effacée.
    async fn tick(&self, key: &str, due_ms: i64) -> Result<(), JobUnavailable> {
        let db = &self.state.auth.db;
        let Some(ligne) = relecture_tick(&self.state, key, due_ms).await? else {
            return Ok(());
        };
        let id = ligne.id;
        // (1) noter l'échéance AVANT le lancement — si la note échoue, le tick est rejoué
        // (`JobUnavailable`) ; si le lancement échoue après, pas de double exécution.
        ScheduleActiveModel {
            id: Set(id),
            last_due_ms: Set(Some(due_ms)),
            ..Default::default()
        }
        .update(db)
        .await
        .map_err(|e| indisponible(&e))?;

        // (2) l'identité du propriétaire — jamais un jeton ni une session réutilisés
        // (`Must not`) : `id_token` vide, les droits sont revérifiés par `launch_workflow`.
        let Some(utilisateur) = UserEntity::find_by_id(ligne.owner_id)
            .one(db)
            .await
            .map_err(|e| indisponible(&e))?
        else {
            tracing::warn!(
                key = %key, id, owner_id = ligne.owner_id,
                "vnl-wf: utilisateur supprimé, planification désactivée"
            );
            ScheduleActiveModel {
                id: Set(id),
                enabled: Set(false),
                ..Default::default()
            }
            .update(db)
            .await
            .map_err(|e| indisponible(&e))?;
            return Ok(());
        };

        // (3) le projet du rattachement — `launch_workflow` prend le nom du projet et
        // l'identifiant du rattachement.
        let Some(rattachement) = ProjectWorkflow::find_by_id(ligne.project_workflow_id)
            .one(db)
            .await
            .map_err(|e| indisponible(&e))?
        else {
            tracing::warn!(key = %key, id, "vnl-wf: rattachement absent, tick ignoré");
            return Ok(());
        };

        let identite = AuthUser {
            subject: utilisateur.subject,
            email: utilisateur.email,
            id_token: String::new(),
        };
        match launch_workflow(
            &self.state,
            &identite,
            &rattachement.project_name,
            ligne.project_workflow_id,
            ligne.sandbox_name.clone(),
            "schedule",
        )
        .await
        {
            Ok(lancement) => {
                // Succès : `last_run_id` posé, `last_error` vidé. Un échec de tracé est
                // journalisé sans rejouer (au plus une fois par échéance déjà garanti).
                let trace = ScheduleActiveModel {
                    id: Set(id),
                    last_run_id: Set(Some(lancement.run_id)),
                    last_error: Set(None),
                    ..Default::default()
                }
                .update(db)
                .await;
                if let Err(erreur) = trace {
                    tracing::warn!(key = %key, id, "vnl-wf: échec de tracé de last_run_id: {erreur}");
                }
            }
            Err(erreur) => {
                // Refus ou échec : visible dans la ligne, la planification reste active.
                tracing::warn!(key = %key, id, "vnl-wf: lancement refusé ou échoué: {erreur}");
                let trace = ScheduleActiveModel {
                    id: Set(id),
                    last_error: Set(Some(erreur.to_string())),
                    ..Default::default()
                }
                .update(db)
                .await;
                if let Err(e) = trace {
                    tracing::warn!(key = %key, id, "vnl-wf: échec de tracé de last_error: {e}");
                }
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Tests — dérivés des Scenarios de `./schedule.sdd` (+ le `[?]` de la clé à deux `:`)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {

    use super::*;
    use crate::config::Config;
    use crate::db::entities::owner_links::{
        ActiveModel as OwnerLinkActiveModel, Column as OwnerLinkColumn, Entity as OwnerLink,
    };
    use crate::db::entities::workflow_runs::Entity as WorkflowRun;
    use crate::db::entities::workflow_schedules::ActiveModel as ScheduleActiveModel;
    use crate::db::test_support::real_db;
    use crate::workflow::WorkflowRuntime;
    use crate::workflow::runtime::{WorkflowConfigApp, brancher_planification, start_with};
    use chrono::TimeZone;
    use miryad_core::workflow::{StepRegistry, WorkflowConfig, WorkflowError};
    use sea_orm::{ConnectionTrait, DatabaseConnection, Statement};
    use std::sync::{Arc, Mutex};

    // ── Harnais ─────────────────────────────────────────────────────────────

    /// Faux Restate minimal (motif des faux serveurs du crate) : `POST /deployments` pour
    /// l'enregistrement du moteur, `POST /Periodic/{clé}/start/send` CAPTURÉ (armement),
    /// `POST /DagInterpreter/{clé}/run/send` pour le déclenchement d'un run.
    #[derive(Clone)]
    struct FauxRestate {
        armements: Arc<Mutex<Vec<String>>>,
        declenchements: Arc<Mutex<Vec<String>>>,
    }

    async fn spawn_faux_restate() -> (String, FauxRestate) {
        let armements = Arc::new(Mutex::new(Vec::new()));
        let declenchements = Arc::new(Mutex::new(Vec::new()));
        let (a, d) = (armements.clone(), declenchements.clone());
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
                    let armements = a.clone();
                    async move {
                        armements.lock().unwrap().push(uri.path().to_string());
                        (axum::http::StatusCode::OK, "{}".to_string())
                    }
                }),
            )
            .route(
                "/DagInterpreter/{key}/run/send",
                axum::routing::post(move |uri: axum::extract::OriginalUri| {
                    let declenchements = d.clone();
                    async move {
                        declenchements.lock().unwrap().push(uri.path().to_string());
                        (
                            axum::http::StatusCode::ACCEPTED,
                            r#"{"invocationId":"inv_fake_1","status":"Accepted"}"#.to_string(),
                        )
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (
            format!("http://{addr}"),
            FauxRestate {
                armements,
                declenchements,
            },
        )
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

    /// Utilisateur miryad résolu (get-or-create du contrat miryad-core).
    async fn seed_utilisateur(db: &DatabaseConnection, sujet: &str) -> i32 {
        miryad_core::users::resolve_user(db, sujet, Some(&format!("{sujet}@example.com")))
            .await
            .expect("utilisateur résolu")
            .id
    }

    /// Lien utilisateur ↔ Owner K8s (sans lui, `owner_context` ne rend rien).
    async fn seed_lien_proprietaire(db: &DatabaseConnection, user_id: i32, nom: &str) {
        OwnerLink::insert(OwnerLinkActiveModel {
            id: sea_orm::ActiveValue::NotSet,
            user_id: Set(user_id),
            k8s_owner_name: Set(Some(nom.to_string())),
        })
        .exec(db)
        .await
        .expect("lien propriétaire inséré");
    }

    /// Définition rhai (kind autorisé en portée projet — `allowed_kinds`) + rattachement
    /// `vanyline_project_workflows` portée projet ; rend l'identifiant du rattachement.
    async fn seed_rattachement(db: &DatabaseConnection, owner_id: i32, sujet: &str) -> i32 {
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
             VALUES (?, 'demo', ?, 'project')",
            [owner_id.into(), definition.into()],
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

    /// Ligne `vanyline_workflow_schedules` posée ; rend le modèle relu.
    async fn seed_planification(
        db: &DatabaseConnection,
        owner_id: i32,
        workflow: i32,
        every_hours: Option<i32>,
        daily_at: Option<&str>,
        enabled: bool,
        revision: i32,
    ) -> ScheduleModel {
        let actif = ScheduleActiveModel {
            id: sea_orm::ActiveValue::NotSet,
            owner_id: Set(owner_id),
            project_workflow_id: Set(workflow),
            sandbox_name: Set(None),
            every_hours: Set(every_hours),
            daily_at: Set(daily_at.map(str::to_string)),
            enabled: Set(enabled),
            revision: Set(revision),
            last_due_ms: Set(None),
            last_run_id: Set(None),
            last_error: Set(None),
        };
        let insere = WorkflowSchedule::insert(actif)
            .exec(db)
            .await
            .expect("ligne insérée");
        WorkflowSchedule::find_by_id(insere.last_insert_id)
            .one(db)
            .await
            .expect("ligne relisible")
            .expect("ligne relue")
    }

    /// Modèle en mémoire pour les tests purs de `@prochaine_echeance`.
    fn ligne(modele: Option<i32>, quotidienne: Option<&str>) -> ScheduleModel {
        ScheduleModel {
            id: 1,
            owner_id: 1,
            project_workflow_id: 1,
            sandbox_name: None,
            every_hours: modele,
            daily_at: quotidienne.map(str::to_string),
            enabled: true,
            revision: 1,
            last_due_ms: None,
            last_run_id: None,
            last_error: None,
        }
    }

    // ── Scenario: échéance quotidienne (+ branche every_hours, forme invalide) ──

    #[test]
    fn echeance_quotidienne() {
        let quotidienne = ligne(None, Some("03:00"));
        let a_02h = Utc.with_ymd_and_hms(2026, 12, 17, 2, 0, 0).unwrap();
        assert_eq!(
            prochaine_echeance(&quotidienne, a_02h),
            Some(Utc.with_ymd_and_hms(2026, 12, 17, 3, 0, 0).unwrap()),
            "à 02:00, l'échéance du jour est aujourd'hui 03:00"
        );
        let a_03h = Utc.with_ymd_and_hms(2026, 12, 17, 3, 0, 0).unwrap();
        assert_eq!(
            prochaine_echeance(&quotidienne, a_03h),
            Some(Utc.with_ymd_and_hms(2026, 12, 18, 3, 0, 0).unwrap()),
            "à 03:00 exactement (strictement après), c'est demain 03:00"
        );

        let toutes_les_six_heures = ligne(Some(6), None);
        assert_eq!(
            prochaine_echeance(&toutes_les_six_heures, a_02h),
            Some(Utc.with_ymd_and_hms(2026, 12, 17, 8, 0, 0).unwrap()),
            "every_hours 6 → maintenant plus six heures"
        );

        // Formes invalides : ni l'un ni l'autre, les deux, valeurs hors plage.
        assert!(prochaine_echeance(&ligne(None, None), a_02h).is_none());
        assert!(prochaine_echeance(&ligne(Some(6), Some("03:00")), a_02h).is_none());
        assert!(prochaine_echeance(&ligne(Some(0), None), a_02h).is_none());
        assert!(prochaine_echeance(&ligne(Some(169), None), a_02h).is_none());
        assert!(prochaine_echeance(&ligne(None, Some("25:00")), a_02h).is_none());
        assert!(prochaine_echeance(&ligne(None, Some("3:00")), a_02h).is_none());
    }

    // ── Scenario: lancement sous le propriétaire ────────────────────────────

    #[tokio::test]
    async fn lancement_sous_le_proprietaire() {
        let db = real_db().await;
        let alice = seed_utilisateur(&db, "alice").await;
        seed_lien_proprietaire(&db, alice, "alice").await;
        let workflow = seed_rattachement(&db, alice, "alice").await;
        let planifiee = seed_planification(&db, alice, workflow, Some(6), None, true, 1).await;

        let (base, faux) = spawn_faux_restate().await;
        let mut state = etat(db.clone());
        state.workflow = Some(moteur_de_test(&base).await);
        let job = ScheduleJob {
            state: state.clone(),
        };

        let due = 1_765_933_200_000i64;
        job.tick(&cle(&planifiee), due)
            .await
            .expect("le tick réussit");

        let runs = WorkflowRun::find().all(&db).await.expect("runs lisibles");
        assert_eq!(runs.len(), 1, "exactement un run est créé pour Ana");
        assert_eq!(
            runs[0].owner_id, alice,
            "le run est sous l'identité du propriétaire"
        );
        assert_eq!(runs[0].triggered_by, "schedule");
        assert!(
            !faux.declenchements.lock().unwrap().is_empty(),
            "le déclenchement est bien passé par l'ingress du moteur"
        );
        let lue = WorkflowSchedule::find_by_id(planifiee.id)
            .one(&db)
            .await
            .expect("ligne relisible")
            .expect("ligne relue");
        assert_eq!(
            lue.last_run_id.as_deref(),
            Some(runs[0].run_id.as_str()),
            "last_run_id posé après succès"
        );
        assert!(lue.last_error.is_none(), "last_error vidé après succès");
        assert_eq!(lue.last_due_ms, Some(due), "l'échéance est notée");
    }

    // ── Scenario: échéance rejouée ──────────────────────────────────────────

    #[tokio::test]
    async fn echeance_rejouee() {
        let db = real_db().await;
        let alice = seed_utilisateur(&db, "alice").await;
        seed_lien_proprietaire(&db, alice, "alice").await;
        let workflow = seed_rattachement(&db, alice, "alice").await;
        let planifiee = seed_planification(&db, alice, workflow, Some(6), None, true, 1).await;

        let (base, _faux) = spawn_faux_restate().await;
        let mut state = etat(db.clone());
        state.workflow = Some(moteur_de_test(&base).await);
        let job = ScheduleJob {
            state: state.clone(),
        };

        let due = 1_765_933_200_000i64;
        job.tick(&cle(&planifiee), due).await.expect("premier tick");
        job.tick(&cle(&planifiee), due)
            .await
            .expect("rejeu du même tick");

        let runs = WorkflowRun::find().all(&db).await.expect("runs lisibles");
        assert_eq!(
            runs.len(),
            1,
            "un tick déjà exécuté pour cette échéance ne crée pas de second run"
        );
    }

    // ── Scenario: lien perdu ────────────────────────────────────────────────

    #[tokio::test]
    async fn lien_perdu() {
        let db = real_db().await;
        let alice = seed_utilisateur(&db, "alice").await;
        seed_lien_proprietaire(&db, alice, "alice").await;
        let workflow = seed_rattachement(&db, alice, "alice").await;
        let planifiee = seed_planification(&db, alice, workflow, Some(6), None, true, 1).await;

        let (base, _faux) = spawn_faux_restate().await;
        let mut state = etat(db.clone());
        state.workflow = Some(moteur_de_test(&base).await);

        // Ana n'est plus liée à l'Owner du projet.
        OwnerLink::delete_many()
            .filter(OwnerLinkColumn::UserId.eq(alice))
            .exec(&db)
            .await
            .expect("lien supprimé");

        let job = ScheduleJob {
            state: state.clone(),
        };
        job.tick(&cle(&planifiee), 1_765_933_200_000)
            .await
            .expect("le tick rend Ok (refus journalisé, pas JobUnavailable)");

        let runs = WorkflowRun::find().all(&db).await.expect("runs lisibles");
        assert!(runs.is_empty(), "aucun run sans lien Owner");
        let lue = WorkflowSchedule::find_by_id(planifiee.id)
            .one(&db)
            .await
            .expect("ligne relisible")
            .expect("ligne relue");
        assert!(
            lue.last_error.is_some(),
            "le refus est visible dans la ligne (last_error renseigné)"
        );
        assert!(lue.enabled, "la planification reste active");
    }

    // ── Scenario: planification modifiée ────────────────────────────────────

    #[tokio::test]
    async fn planification_modifiee() {
        let db = real_db().await;
        let alice = seed_utilisateur(&db, "alice").await;
        seed_lien_proprietaire(&db, alice, "alice").await;
        let workflow = seed_rattachement(&db, alice, "alice").await;
        let planifiee = seed_planification(&db, alice, workflow, Some(6), None, true, 1).await;

        let (base, _faux) = spawn_faux_restate().await;
        let mut state = etat(db.clone());
        state.workflow = Some(moteur_de_test(&base).await);
        let job = ScheduleJob {
            state: state.clone(),
        };

        let ancienne_cle = cle(&planifiee);
        assert!(
            job.interval(&ancienne_cle)
                .await
                .expect("interval")
                .is_some(),
            "la clé de révision 1 est armée tant que la ligne porte la révision 1"
        );

        // La ligne passe en révision 2 (chaque écriture par l'API incrémente).
        WorkflowSchedule::update_many()
            .col_expr(ScheduleColumn::Revision, sea_orm::sea_query::Expr::value(2))
            .filter(ScheduleColumn::Id.eq(planifiee.id))
            .exec(&db)
            .await
            .expect("révision incrémente");

        assert!(
            job.interval(&ancienne_cle)
                .await
                .expect("interval")
                .is_none(),
            "l'ancienne clé doit arrêter la chaîne (révision différente)"
        );
        let nouvelle_cle = format!("vnl-wf:{}:2", planifiee.id);
        assert!(
            job.interval(&nouvelle_cle)
                .await
                .expect("interval")
                .is_some(),
            "la nouvelle clé arme la chaîne"
        );
    }

    // ── Handles : arrêt de la chaîne (ligne absente / désactivée) ───────────

    #[tokio::test]
    async fn interval_arret_ligne_absente_ou_desactivee() {
        let db = real_db().await;
        let alice = seed_utilisateur(&db, "alice").await;
        seed_lien_proprietaire(&db, alice, "alice").await;
        let workflow = seed_rattachement(&db, alice, "alice").await;
        let desactivee = seed_planification(&db, alice, workflow, Some(6), None, false, 1).await;

        let (base, _faux) = spawn_faux_restate().await;
        let mut state = etat(db.clone());
        state.workflow = Some(moteur_de_test(&base).await);
        let job = ScheduleJob {
            state: state.clone(),
        };

        assert!(
            job.interval(&cle(&desactivee))
                .await
                .expect("interval")
                .is_none(),
            "une ligne désactivée arrête la chaîne"
        );
        assert!(
            job.interval("vnl-wf:999999:1")
                .await
                .expect("interval")
                .is_none(),
            "une ligne absente arrête la chaîne"
        );
        assert!(
            job.interval("mal-formee")
                .await
                .expect("interval")
                .is_none(),
            "une clé mal formée arrête la chaîne"
        );
    }

    // ── Handles : utilisateur supprimé ⇒ planification désactivée ───────────

    #[tokio::test]
    async fn utilisateur_supprime_desactive_la_planification() {
        let db = real_db().await;
        let alice = seed_utilisateur(&db, "alice").await;
        seed_lien_proprietaire(&db, alice, "alice").await;
        let workflow = seed_rattachement(&db, alice, "alice").await;
        // `owner_id` n'a PAS de FK (contrat de la migration) : une ligne peut survivre à la
        // suppression de son utilisateur — c'est le chemin « utilisateur supprimé » du
        // `Handles`, atteint par injection d'un propriétaire inexistant.
        let orpheline = seed_planification(&db, 999_999, workflow, Some(6), None, true, 1).await;

        let (base, _faux) = spawn_faux_restate().await;
        let mut state = etat(db.clone());
        state.workflow = Some(moteur_de_test(&base).await);
        let job = ScheduleJob {
            state: state.clone(),
        };

        job.tick(&cle(&orpheline), 1_765_933_200_000)
            .await
            .expect("le tick rend Ok");
        let runs = WorkflowRun::find().all(&db).await.expect("runs lisibles");
        assert!(runs.is_empty(), "aucun run sans utilisateur propriétaire");
        let lue = WorkflowSchedule::find_by_id(orpheline.id)
            .one(&db)
            .await
            .expect("ligne relisible")
            .expect("ligne relue");
        assert!(
            !lue.enabled,
            "utilisateur supprimé ⇒ la planification est désactivée, pas effacée"
        );
    }

    // ── `[?]` de la spec : la clé à deux `:` passe-t-elle `start_periodic` ? ──

    #[tokio::test]
    async fn cle_deux_deux_points_acceptee_par_start_periodic() {
        let (base, faux) = spawn_faux_restate().await;
        let config = WorkflowConfig {
            admin_url: base.clone(),
            ingress_url: base,
            deployment_url: "http://vanyline.test:9410".to_string(),
        };
        // Comportement OBSERVÉ (le `[?]` ne tranche rien — rapport au spec-dd) : la grammaire
        // `valider_cle` de miryad-core 0.6.0 est `[A-Za-z0-9:_-]` avec au moins un `:` — deux
        // `:` passent, la requête part et l'ingress la reçoit.
        let rendu = start_periodic(&config, &reqwest::Client::new(), "vnl-wf:7:3").await;
        assert!(
            rendu.is_ok(),
            "la clé à deux `:` doit passer la grammaire de miryad-core: {rendu:?}"
        );
        assert!(
            !matches!(rendu, Err(WorkflowError::InvalidConfig(_))),
            "pas un refus de grammaire"
        );
        assert_eq!(
            faux.armements.lock().unwrap().as_slice(),
            ["/Periodic/vnl-wf:7:3/start/send".to_string()],
            "la requête d'armement porte la clé entière"
        );
    }

    // ── @armer + @armer_toutes ──────────────────────────────────────────────

    #[tokio::test]
    async fn armer_posse_la_chaine_de_la_cle() {
        let db = real_db().await;
        let alice = seed_utilisateur(&db, "alice").await;
        let workflow = seed_rattachement(&db, alice, "alice").await;
        let planifiee = seed_planification(&db, alice, workflow, Some(6), None, true, 1).await;

        let (base, faux) = spawn_faux_restate().await;
        let mut state = etat(db);
        state.workflow = Some(moteur_de_test(&base).await);

        armer(&state, &planifiee)
            .await
            .expect("l'armement réussit (clé à deux `:` acceptée)");
        assert_eq!(
            faux.armements.lock().unwrap().as_slice(),
            [format!("/Periodic/{}/start/send", cle(&planifiee))],
            "start_periodic reçoit la clé `vnl-wf:<id>:<revision>`"
        );
    }

    #[tokio::test]
    async fn armer_toutes_arme_chaque_planification_active() {
        let db = real_db().await;
        let alice = seed_utilisateur(&db, "alice").await;
        let bob = seed_utilisateur(&db, "bob").await;
        seed_lien_proprietaire(&db, alice, "alice").await;
        seed_lien_proprietaire(&db, bob, "bob").await;
        let workflow_a = seed_rattachement(&db, alice, "alice").await;
        let workflow_b = seed_rattachement(&db, bob, "bob").await;
        let une = seed_planification(&db, alice, workflow_a, Some(6), None, true, 1).await;
        let deux = seed_planification(&db, bob, workflow_b, Some(6), None, true, 2).await;
        // Une troisième planification : même projet, autre rattachement.
        let workflow_c = seed_rattachement(&db, alice, "alice-c").await;
        let desactivee = seed_planification(&db, alice, workflow_c, Some(6), None, false, 1).await;

        let (base, faux) = spawn_faux_restate().await;
        let mut state = etat(db);
        state.workflow = Some(moteur_de_test(&base).await);

        armer_toutes(&state).await;

        let poses = faux.armements.lock().unwrap();
        assert_eq!(
            poses.len(),
            2,
            "seules les planifications actives sont armées"
        );
        assert!(
            poses.contains(&format!("/Periodic/{}/start/send", cle(&une))),
            "la planification active 1 est armée"
        );
        assert!(
            poses.contains(&format!("/Periodic/{}/start/send", cle(&deux))),
            "la planification active 2 est armée"
        );
        assert!(
            !poses.contains(&format!("/Periodic/{}/start/send", cle(&desactivee))),
            "la planification désactivée n'est pas armée"
        );
    }

    /// Tampon d'écriture partagé : capture la sortie du subscriber de test (motif
    /// `runtime.rs` — verrou du « journalisé » du cas moteur absent).
    #[derive(Clone, Default)]
    struct Tampon(Arc<Mutex<Vec<u8>>>);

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

    // ── Câblage production (`start_runtime` via le séam `brancher_planification` ;
    //    bloquant validation 2026-12-17) ──────────────────────────────────────
    // Séquence ÉQUIVALENTE à `main.rs` : au démarrage, `state.workflow` est `None`
    // (`main.rs` ne le positonne qu'après le retour de `start_runtime`) ; la fonction
    // de démarrage doit réussir l'armement, et le tick d'une échéance due doit lancer
    // un run — jamais un `last_error` faute de moteur.
    #[tokio::test]
    async fn cablage_production_arme_et_ticke_depuis_un_etat_sans_moteur() {
        let db = real_db().await;
        let alice = seed_utilisateur(&db, "alice").await;
        seed_lien_proprietaire(&db, alice, "alice").await;
        let workflow = seed_rattachement(&db, alice, "alice").await;
        let planifiee = seed_planification(&db, alice, workflow, Some(6), None, true, 1).await;

        let (base, faux) = spawn_faux_restate().await;
        let state = etat(db.clone());
        assert!(
            state.workflow.is_none(),
            "au démarrage, `state.workflow` est None (main.rs positionne après le retour)"
        );
        let config = WorkflowConfigApp {
            admin_url: base.clone(),
            ingress_url: base.clone(),
            deployment_url: "http://vanyline.test:9410".to_string(),
            listen: "127.0.0.1:0".to_string(),
        };

        // Le passage « planification » de `start_runtime` — le câblage réel de production.
        let (_runtime, tache) = brancher_planification(
            &state,
            &config,
            StepRegistry::new(),
            Duration::from_mins(45),
        )
        .await
        .expect("le câblage de la planification réussit");

        // (1) L'armement réussit : le faux Restate a reçu le démarrage de la chaîne.
        //     (clone sous garde temporaire : le `MutexGuard` ne traverse aucun await)
        let armements = faux.armements.lock().unwrap().clone();
        assert!(
            armements.contains(&format!("/Periodic/{}/start/send", cle(&planifiee))),
            "l'armement doit réussir depuis l'état sans moteur (défaut de câblage \
             production : zéro armement armé) : {armements:?}"
        );

        // (2) Une échéance due lance un run sous l'identité du propriétaire.
        tache
            .tick(&cle(&planifiee), 1_765_933_200_000)
            .await
            .expect("le tick réussit");
        let runs = WorkflowRun::find().all(&db).await.expect("runs lisibles");
        assert_eq!(
            runs.len(),
            1,
            "le tick d'une échéance due crée un run depuis l'état câblé"
        );
        assert_eq!(
            runs[0].owner_id, alice,
            "le run est sous l'identité du propriétaire"
        );
        assert_eq!(runs[0].triggered_by, "schedule");
        assert!(
            !faux.declenchements.lock().unwrap().is_empty(),
            "le lancement passe par l'ingress du moteur"
        );
    }

    // ── Handles : armement avec moteur ABSENT (`armer_toutes`, best-effort) ───
    // `schedule.sdd` Exposes : « @armer_toutes(state) — au démarrage, arme chaque
    // planification active ». Avec `workflow: None` (moteur absent), chaque armement
    // est refusé — journalisé (warn), aucune panic, zéro armement ; la ligne reste
    // armable au redémarrage suivant. Verrou du cas moteur absent.
    #[tokio::test]
    async fn armer_toutes_sans_moteur_journalise_sans_panique() {
        let db = real_db().await;
        let alice = seed_utilisateur(&db, "alice").await;
        let workflow = seed_rattachement(&db, alice, "alice").await;
        seed_planification(&db, alice, workflow, Some(6), None, true, 1).await;

        let (_base, faux) = spawn_faux_restate().await;
        let state = etat(db);
        assert!(state.workflow.is_none());

        // Capture du journal pour verrouiller le « journalisé » du Handles.
        let tampon = Tampon::default();
        let sortie = tampon.clone();
        let abonne = tracing_subscriber::fmt()
            .with_writer(move || sortie.clone())
            .with_ansi(false)
            .with_max_level(tracing::Level::WARN)
            .finish();
        let _garde = tracing::subscriber::set_default(abonne);

        // Aucune panic : l'appel rend (best-effort, les échecs sont journalisés).
        armer_toutes(&state).await;

        assert!(
            faux.armements.lock().unwrap().is_empty(),
            "zéro armement sans moteur"
        );
        let logs = String::from_utf8(tampon.0.lock().expect("tampon").clone()).expect("logs UTF-8");
        assert!(
            logs.contains("armement de la planification refusé") && logs.contains("VNL-WFA-006"),
            "chaque armement refusé est journalisé (warn) : {logs}"
        );
    }
}
