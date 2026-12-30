//! Notifications — activation des features `events` et `notifications` de miryad-core :
//! configuration unique du journal d'événements, purge de rétention, routeur et outils MCP.
//! Contrat : `./notifications.sdd`. Ce fichier est le seul endroit qui connaît ces câblages.
//!
//! En v1, seul le type `workflow.run.finished` est NOTIFIABLE (`dsd/app/notifications.md#DEC-1`) ;
//! le consommateur de notification est celui de la crate (`NotificationsConsumer`). S'y joint
//! un second consommateur, [`crate::metrics::RunMetricsConsumer`] (`../metrics.sdd`), qui
//! compte le même type sans notifier — la cellule `events` ne se pose qu'une fois par
//! processus, les deux consommateurs y voyagent ensemble. Le type
//! `feeds.entry.created` voyage dans la même configuration — déclaré par `./feeds/mod.sdd`
//! SANS consommateur de notification (`dsd/app/feeds.md#DEC-4`). Aucune table ni route de
//! notification n'est portée par l'app (`Must not`) : tout vient de la crate.

use std::sync::Arc;

use crate::error::AppError;
use miryad_core::events::EventKinds;
use miryad_core::events::EventsConfig;
use miryad_core::events::configure;
use miryad_core::notifications::NotificationsConsumer;
use miryad_core::notifications::NotificationsJob;
use miryad_core::notifications::NotificationsLimits;

/// Pose UNE fois la configuration du journal d'événements (`./notifications.sdd` `Exposes`) :
/// types déclarés `workflow.run.finished` (avec sa règle d'audience — `with_run_events`, qui
/// retient aussi la connexion pour l'émetteur de fin de run) ET `feeds.entry.created` (déclaré
/// par `./feeds/mod.sdd`, SANS consommateur de notification — `dsd/app/feeds.md#DEC-4` ; la
/// cellule `events` ne se pose qu'une fois par processus, les deux types y voyagent ensemble) ;
/// consommateurs `NotificationsConsumer` (de la crate) ET `crate::metrics::RunMetricsConsumer`
/// (`../metrics.sdd` — compte les fins de run, ne notifie pas : le comportement des
/// notifications est laissé tel quel, `Must not` de `../metrics.sdd`). À appeler UNE fois au
/// démarrage, APRÈS les migrations (les tables `miryad_events*` existent) et AVANT le montage
/// des routes et du MCP — une seconde configuration est refusée par la crate (`MRD-EVENTS-006`)
/// et propagée.
///
/// # Errors
///
/// `VNL-APP-NTF-001` — configuration des événements refusée (message de la crate, sans
/// donnée) : l'app ne démarre pas.
pub fn configurer_notifications(db: sea_orm::DatabaseConnection) -> Result<(), AppError> {
    let mut kinds = EventKinds::default();
    crate::feeds::declarer_evenement_nouvelle_entree(&mut kinds)?;
    let configuration = EventsConfig::new(kinds)
        .with_consumer(Arc::new(NotificationsConsumer::new()))
        .and_then(|config| {
            config.with_consumer(Arc::new(crate::metrics::RunMetricsConsumer::new()))
        })
        .and_then(|config| config.with_run_events(db))
        .map_err(|erreur| erreur_configuration(&erreur))?;
    configure(configuration).map_err(|erreur| erreur_configuration(&erreur))
}

/// Traduit un rejet du journal en [`AppError`] : l'identifiant `VNL-APP-NTF-001` du contrat,
/// suivi du message de la crate (code `MRD-EVENTS-*` + message fixe, jamais une charge utile).
fn erreur_configuration(erreur: &miryad_core::events::EventsError) -> AppError {
    AppError::InternalError(format!("VNL-APP-NTF-001: {erreur}"))
}

/// Démarre le job de purge de rétention des notifications (`./notifications.sdd` `Exposes`) :
/// [`NotificationsJob`] de la crate attaché à `db` avec `NotificationsLimits::default()`
/// (30 jours pour les lues, 90 pour les non lues). Le job est RENDU à l'appelant (décision
/// 2026-12-20 — plus de handle détaché) : c'est le moteur de workflow (`../workflow/runtime.rs`)
/// qui l'enregistre dans les `PeriodicJobs` de l'endpoint Restate (avec
/// `EventsDispatcher::new(db)`) et arme `start_notifications` et `start_dispatcher` après le
/// démarrage de l'endpoint (best-effort, journalisé).
///
/// # Errors
///
/// `VNL-APP-NTF-002` — purge impossible à démarrer : l'app ne démarre pas.
pub fn demarrer_purge(db: sea_orm::DatabaseConnection) -> Result<NotificationsJob, AppError> {
    NotificationsJob::new(db, NotificationsLimits::default())
        .map_err(|erreur| AppError::InternalError(format!("VNL-APP-NTF-002: {erreur}")))
}

/// Le routeur des notifications de la crate (`./notifications.sdd` `Exposes`), monté sous
/// `/api/v1/notifications` (liste, `items`, `count`, `read-group`, `read-all`, `kinds`,
/// `mutes`, `{id}/read`) : les chemins sont portés par la crate, l'identité par l'état de
/// l'app. Un utilisateur ne lit que ses notifications — aucune route d'administration
/// (`Must` de `./notifications.sdd`). Le type rendu (`axum::Router`) est déjà `#[must_use]`.
pub fn notifications_router<S>() -> axum::Router<S>
where
    S: Clone + Send + Sync + 'static,
    miryad_core::auth::MiryadAuthState: axum::extract::FromRef<S>,
{
    miryad_core::notifications::notifications_router()
}

/// Enregistre les outils MCP des notifications de la crate dans le registre de configuration
/// (`./notifications.sdd` `Exposes`) : mêmes opérations que le REST, avec l'identité de
/// l'appelant — lire et marquer lues, sans créer (`dsd/app/notifications.md#FR-7`).
pub(crate) fn enregistrer_outils_mcp(
    registry: &mut miryad_core::mcp::McpToolRegistry,
) -> &mut miryad_core::mcp::McpToolRegistry {
    miryad_core::notifications::register_notification_tools(registry)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::configurer_notifications;
    use super::demarrer_purge;
    use crate::db::test_support::real_db;

    /// Scenario: `configuration unique` (`./notifications.sdd`) — première pose réussie,
    /// seconde refusée (`VNL-APP-NTF-001`), type `workflow.run.finished` déclaré. La cellule
    /// `events` de la crate se pose une fois par PROCESSUS : le test se relance lui-même dans
    /// un processus dédié (précédent `dashboards/mod.rs`), sinon sa première pose dépendrait
    /// de l'ordre d'exécution des autres tests du binaire.
    #[test]
    fn configuration_unique() {
        const MARQUEUR: &str = "VNL_NOTIFICATIONS_CONFIGURATION_UNIQUE";
        if std::env::var_os(MARQUEUR).is_some() {
            // Processus dédié : la cellule est neuve, la base est migrée.
            let runtime = tokio::runtime::Runtime::new().expect("runtime de test créé");
            let db = runtime.block_on(real_db());
            configurer_notifications(db.clone()).expect("la première pose réussit");
            let refus = configurer_notifications(db).expect_err("la seconde pose est refusée");
            assert!(
                refus.to_string().contains("VNL-APP-NTF-001"),
                "la seconde pose rend VNL-APP-NTF-001, obtenu : {refus}"
            );
            let types =
                miryad_core::notifications::list_kinds().expect("catalogue des types lisible");
            assert!(
                types
                    .iter()
                    .any(|kind| kind.name == miryad_core::events::RUN_FINISHED_KIND),
                "workflow.run.finished doit être déclaré, obtenu : {:?}",
                types.iter().map(|kind| &kind.name).collect::<Vec<_>>()
            );
            return;
        }
        let binaire = std::env::current_exe().expect("le binaire de test se nomme");
        let statut = std::process::Command::new(binaire)
            .args(["notifications::tests::configuration_unique", "--exact"])
            .env(MARQUEUR, "1")
            .status()
            .expect("le processus dédié se lance");
        assert!(
            statut.success(),
            "le Scenario passe dans le processus dédié (code {statut})"
        );
    }

    /// Scenario: `purge démarrée` (`./notifications.sdd`) — un handle est rendu, aucune
    /// erreur ; les bornes sont celles de `NotificationsLimits::default()` (DSD
    /// `dsd/app/notifications.md#P-1` : 30 jours pour les lues, 90 pour les non lues).
    #[tokio::test]
    async fn purge_demarree() {
        let db = real_db().await;
        let _job = demarrer_purge(db).expect("la purge démarre sans erreur");
        // Les champs du job sont privés : les bornes effectives sont celles passées à sa
        // construction — contractuellement `NotificationsLimits::default()`, dont on fige ici
        // les valeurs du DSD.
        let bornes = miryad_core::notifications::NotificationsLimits::default();
        assert_eq!(
            bornes.read_retention_secs, 2_592_000,
            "30 jours pour les lues"
        );
        assert_eq!(
            bornes.unread_retention_secs, 7_776_000,
            "90 jours pour les non lues"
        );
    }

    /// Scenario: `routes montées` (`./notifications.sdd`) — sur le routeur de production,
    /// `GET /api/v1/notifications/count` répond 401 sans cookie puis 200 avec le cookie d'un
    /// utilisateur, compteurs à zéro.
    #[tokio::test]
    async fn routes_montees() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use tower::ServiceExt;

        let db = real_db().await;
        let montage =
            crate::embedding::monter(db.clone(), &crate::secrets::AppSecretResolver).await;
        let app = crate::build_router(etat(db.clone()), "./static", montage)
            .expect("le routeur de production s'assemble");

        // Sans cookie : 401 — la route est montée, l'identité est exigée (jamais 404).
        let sans = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/notifications/count")
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur répond");
        assert_eq!(
            sans.status(),
            StatusCode::UNAUTHORIZED,
            "GET /api/v1/notifications/count sans cookie doit répondre 401"
        );

        // Avec le cookie d'un utilisateur : 200, compteurs à zéro.
        let cookie = cookie_session(&db, "alice").await;
        let avec = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/notifications/count")
                    .header("Cookie", cookie.as_str())
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur répond");
        assert_eq!(
            avec.status(),
            StatusCode::OK,
            "le compteur répond avec un cookie"
        );
        let corps: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(avec.into_body(), usize::MAX)
                .await
                .expect("corps lu"),
        )
        .expect("JSON valide");
        assert_eq!(
            corps["unread"],
            serde_json::json!(0),
            "compteur de non lues : {corps}"
        );
        assert_eq!(
            corps["unread_groups"],
            serde_json::json!(0),
            "compteur de groupes : {corps}"
        );
    }

    /// `AppState` de test sur la base fournie — même forme que `main.rs` (`state_sur`) ; les
    /// helpers privés du module de test de `main.rs` ne sont pas accessibles d'un module frère.
    fn etat(db: sea_orm::DatabaseConnection) -> crate::AppState {
        crate::AppState {
            config: crate::config::Config {
                oidc_issuer_url: "https://issuer.example.com".to_string(),
                oidc_client_id: "client-id".to_string(),
                oidc_client_secret: "client-secret".to_string(),
                oidc_redirect_url: "https://app.example.com/callback".to_string(),
                oidc_scopes: vec![],
                oidc_ca_cert: None,
                oidc_connect_timeout: std::time::Duration::from_secs(5),
                oidc_timeout: std::time::Duration::from_secs(15),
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
                widget_max_duration: std::time::Duration::from_secs(300),
                widget_max_operations: 0,
                widget_max_result_bytes: 1_048_576,
                metrics_listen: "0.0.0.0:9090".to_string(),
                prometheus_url: None,
                prometheus_tenant: None,
                prometheus_token: None,
                prometheus_username: None,
                prometheus_password: None,
            },
            cookie_key: cookie::Key::from(&[0u8; 64]),
            k8s: Arc::new(tokio::sync::Mutex::new(None)),
            auth: crate::auth::test_support::test_auth_state_with_db(db),
            shared_sandbox_state: crate::ws::sandbox_state::SharedState::new(),
            workflow: None,
            feeds: None,
            widgets: crate::widgets::runtime::WidgetRuntime::pour_tests(),
        }
    }

    /// Crée l'utilisateur `subject` puis rend son cookie de session (même clé que `etat`).
    async fn cookie_session(db: &sea_orm::DatabaseConnection, subject: &str) -> String {
        miryad_core::users::resolve_user(db, subject, None)
            .await
            .expect("compte créé");
        let identite = miryad_core::auth::OidcIdentity {
            id_token: "e30.eyJleHAiOjQxMDI0NDQ4MDB9.signature".to_string(),
            subject: subject.to_string(),
            email: None,
            preferred_username: None,
        };
        miryad_core::auth::cookie::build_set_cookie(
            &identite,
            &cookie::Key::from(&[0u8; 64]),
            false,
        )
        .split(';')
        .next()
        .expect("cookie avec paire nom=valeur")
        .to_string()
    }

    // ── Scenario: `notification de fin de run` (`./notifications.sdd`) ─────────
    // Run lancé par un utilisateur et terminé en échec : le dispatcher remet
    // l'événement `workflow.run.finished` et une notification non lue existe pour le
    // seul utilisateur concerné. `#[ignore]` — PostgreSQL réel requis (convention de la
    // crate, `tests/events_dispatch.rs`) : `FOR UPDATE SKIP LOCKED` et l'évaluation
    // réelle du filtre d'audience n'existent que sur PostgreSQL. La cellule
    // d'événements se pose UNE fois par PROCESSUS : le corps tourne dans un fils dédié
    // (precedent `configuration_unique` ci-dessus et scénario « deux répliques » de la
    // crate). Le test est compilé même sans PostgreSQL exécuté (saut tracé).

    /// Variable portant l'URL PostgreSQL de test (jamais affichée — elle porte un mot de passe).
    const PG_URL_VAR: &str = "MIRYAD_TEST_PG_URL";

    /// Marqueur du fils dédié au Scenario (relance du binaire de test).
    const MARQUEUR_FILS: &str = "VNL_NOTIFICATIONS_FIN_DE_RUN";

    /// URL PostgreSQL de test, si posée et non vide.
    fn pg_url() -> Option<String> {
        std::env::var(PG_URL_VAR).ok().filter(|v| !v.is_empty())
    }

    /// Les messages d'échec ne contiennent jamais l'URL (elle porte un mot de passe).
    fn scrub_url(texte: &str, url: &str) -> String {
        texte.replace(url, "<url>")
    }

    #[tokio::test]
    #[ignore = "exige PostgreSQL réel (MIRYAD_TEST_PG_URL) : FOR UPDATE SKIP LOCKED et \
                évaluation réelle du filtre d'audience n'existent que sur PostgreSQL ; \
                banc : MIRYAD_TEST_PG_URL=postgres://… cargo test -p vanyline-app \
                --bin vanyline-app -- --ignored"]
    // lot 25 (`notifications.sdd` Scenario `notification de fin de run`) : le saut tracé
    // sous `--ignored` sans PostgreSQL suit la convention tests/events_dispatch.rs de la crate.
    #[allow(clippy::print_stderr)]
    async fn notification_de_fin_de_run() {
        if std::env::var_os(MARQUEUR_FILS).is_some() {
            // Fils dédié : la cellule d'événements est neuve, le corps s'exécute entier.
            corps_notification_de_fin_de_run().await;
            return;
        }
        // Parent : sans PostgreSQL, saut tracé (le test est déjà `#[ignore]` — ce corps
        // ne tourne que sous `--ignored`).
        if pg_url().is_none() {
            eprintln!(
                "scénario « notification de fin de run » sauté : {PG_URL_VAR} absente — \
                 PostgreSQL réel requis (FOR UPDATE SKIP LOCKED, audience réelle)"
            );
            return;
        }
        let binaire = std::env::current_exe().expect("le binaire de test se nomme");
        let statut = std::process::Command::new(binaire)
            .args([
                "notifications::tests::notification_de_fin_de_run",
                "--exact",
                "--ignored",
            ])
            .env(MARQUEUR_FILS, "1")
            .status()
            .expect("le processus dédié se lance");
        assert!(
            statut.success(),
            "le Scenario passe dans le processus dédié (code {statut})"
        );
    }

    /// Corps du Scenario, dans le fils dédié : schéma PostgreSQL neuf migré (paire
    // miryad-core + app, comme `main.rs` au démarrage), deux comptes (`alice`, `bob`),
    /// configuration des événements posée UNE fois, événement `workflow.run.finished`
    /// d'un run en échec déclenché par `alice` — le dispatcher le remet et une
    /// notification non lue existe pour `alice` seule.
    async fn corps_notification_de_fin_de_run() {
        use sea_orm::ConnectionTrait as _;
        use sea_orm::Statement;
        use sea_orm_migration::MigratorTrait as _;

        let url = pg_url().expect("le fils du Scenario exige MIRYAD_TEST_PG_URL");
        let db = schema_pg_neuf(&url).await;
        miryad_core::migration::Migrator::up(&db, None)
            .await
            .unwrap_or_else(|e| {
                panic!(
                    "migrations miryad-core sur le schéma de test : {}",
                    scrub_url(&e.to_string(), &url)
                )
            });
        crate::migration::Migrator::up(&db, None)
            .await
            .unwrap_or_else(|e| {
                panic!(
                    "migrations app sur le schéma de test : {}",
                    scrub_url(&e.to_string(), &url)
                )
            });

        // Les deux comptes : `alice` déclenche le run, `bob` ne doit rien recevoir.
        let alice = miryad_core::users::resolve_user(&db, "alice", None)
            .await
            .expect("compte alice créé")
            .id;
        let bob = miryad_core::users::resolve_user(&db, "bob", None)
            .await
            .expect("compte bob créé")
            .id;

        // Configuration posée UNE fois dans ce fils : type `workflow.run.finished`
        // (audience : le `subject` du `trigger`), consommateur `NotificationsConsumer`.
        super::configurer_notifications(db.clone())
            .expect("la configuration des événements réussit dans le fils dédié");

        // L'événement du run en échec — même forme que l'émetteur de la crate
        // (`events/run_finished.rs`) : portée `workflow/{nom}/failed`, charge utile
        // `{run_key, workflow, outcome, trigger}`, clé `run-finished:{run_key}`.
        db.execute_unprepared(
            "INSERT INTO miryad_events (kind, scope, payload, created_at, dedup_key) \
             VALUES ('workflow.run.finished', 'workflow/demo/failed', \
             '{\"run_key\":\"k-fin-de-run\",\"workflow\":\"demo\",\"outcome\":\"failed\",\"trigger\":\"alice\"}'::json, \
             now(), 'run-finished:k-fin-de-run')",
        )
        .await
        .expect("l'événement de fin de run s'insère");

        // Le dispatcher remet l'événement AUX DEUX consommateurs de la configuration
        // (`notifications` et `metrics` — `../metrics.sdd` `Scenario consommateur_enregistre`) :
        // `DispatchReport.delivered` compte un appel de `handle` par (événement × consommateur),
        // soit deux remises pour un seul événement. Ce n'est PAS un doublon de notification :
        // `RunMetricsConsumer` ne fait qu'incrémenter un compteur (`Must not` de
        // `../metrics.sdd` : il ne modifie pas le comportement des notifications) — l'unicité de
        // la notification est vérifiée ci-dessous sur `miryad_notifications`.
        let rapport = miryad_core::events::dispatch_once(&db)
            .await
            .expect("la remise réussit sur PostgreSQL");
        assert_eq!(
            rapport.delivered, 2,
            "un événement remis aux deux consommateurs (notifications + metrics) : {rapport:?}"
        );
        assert_eq!(rapport.failed, 0, "aucun échec de remise : {rapport:?}");

        // Une notification non lue pour `alice`, aucune pour personne d'autre.
        let lignes = db
            .query_all_raw(Statement::from_string(
                db.get_database_backend(),
                "SELECT user_id, kind, read_at FROM miryad_notifications".to_string(),
            ))
            .await
            .expect("les notifications sont lisibles");
        assert_eq!(
            lignes.len(),
            1,
            "exactement une notification, pour aucun autre utilisateur : {lignes:?}"
        );
        let ligne = lignes.first().expect("la notification d'alice");
        assert_eq!(
            ligne.try_get::<i32>("", "user_id").expect("user_id entier"),
            alice,
            "la notification est celle du seul utilisateur concerné (bob : rien)"
        );
        assert_eq!(
            ligne.try_get::<String>("", "kind").expect("kind chaîne"),
            miryad_core::events::RUN_FINISHED_KIND,
            "le type est celui du run terminé"
        );
        assert!(
            ligne
                .try_get::<Option<chrono::DateTime<chrono::Utc>>>("", "read_at")
                .expect("read_at lisible")
                .is_none(),
            "la notification est non lue"
        );
        // `bob` — le second compte — ne reçoit aucune notification (l'audience ne retient
        // que le `trigger` ; vérifié explicitement en plus du comptage total ci-dessus).
        let lignes_bob = db
            .query_all_raw(Statement::from_string(
                db.get_database_backend(),
                format!("SELECT user_id FROM miryad_notifications WHERE user_id = {bob}"),
            ))
            .await
            .expect("le comptage de bob est lisible");
        assert!(lignes_bob.is_empty(), "bob ne reçoit aucune notification");
        db.close().await.expect("fermeture du pool de test");
    }

    /// Schéma PostgreSQL neuf et connexion sur ce schéma (convention
    /// `tests/events_dispatch.rs` de la crate : isolement par schéma, l'URL — qui
    /// porte un mot de passe — ne figure dans aucun message).
    async fn schema_pg_neuf(url: &str) -> sea_orm::DatabaseConnection {
        use sea_orm::ConnectionTrait as _;
        let amorcage = sea_orm::Database::connect(url).await.unwrap_or_else(|err| {
            panic!(
                "connexion PostgreSQL impossible : {}",
                scrub_url(&err.to_string(), url)
            )
        });
        let maintenant = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duree| duree.as_nanos());
        let schema = format!("t_vnl_{:x}_{maintenant:x}", std::process::id());
        amorcage
            .execute_unprepared(&format!("CREATE SCHEMA \"{schema}\""))
            .await
            .unwrap_or_else(|err| {
                panic!(
                    "création du schéma de test impossible : {}",
                    scrub_url(&err.to_string(), url)
                )
            });
        amorcage.close().await.expect("fermeture de l'amorçage");
        let mut options = sea_orm::ConnectOptions::new(url.to_string());
        options.set_schema_search_path(schema);
        sea_orm::Database::connect(options)
            .await
            .unwrap_or_else(|err| {
                panic!(
                    "pool sur le schéma de test impossible : {}",
                    scrub_url(&err.to_string(), url)
                )
            })
    }
}
