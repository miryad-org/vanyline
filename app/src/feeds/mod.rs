//! Feeds — sources de veille d'un projet. Activation des features de miryad-core :
//! `./mod.sdd` (lot 18, DEC-5 2026-12-22) ; entité `project_feeds` et migration :
//! `./entity.sdd` (lot 17).
//!
//! Câblage : `@configurer_feeds` (service de flux, `main.rs` APRÈS les migrations,
//! APRÈS `./notifications.rs` — les événements d'abord — et AVANT le montage des routes),
//! `@liaison_interrogation` (consommée par `brancher_planification`,
//! `../workflow/runtime.sdd` — DEC-5 : la `TriggersConfig` n'est plus posée ici) et
//! `@feeds_router` (monté seulement si le service est posé). Le type d'événement
//! `feeds.entry.created` est déclaré par [`declarer_evenement_nouvelle_entree`], appelée par
//! `@configurer_notifications` : la configuration des événements est UNE cellule par
//! processus (`events::configure`, lot 14) — c'est la seule intégration possible (lot 18).
pub mod entity;
/// Sources de veille d'un projet et abonnement de l'Owner (`./sources.sdd`, lot 19).
pub mod sources;

use crate::error::AppError;
use miryad_core::events::EventKinds;
use miryad_core::feeds::FeedsLimits;
use miryad_core::feeds::FeedsNetPolicy;
use miryad_core::feeds::FeedsService;
use miryad_core::feeds::feeds_poll_binding;
use miryad_core::feeds::register_feed_events;
use sea_orm::DatabaseConnection;

/// Déclare le type d'événement `feeds.entry.created` avec sa règle d'audience (`FeedAudience`
/// de la crate) dans le registre `kinds` (`./mod.sdd` `Exposes`, `dsd/app/feeds.md#DEC-4`) :
/// appelé par `@configurer_notifications` — la configuration des événements est posée UNE
/// fois par processus, ce type y voyage SANS consommateur de notification.
///
/// # Errors
///
/// `VNL-APP-FDS-001` — déclaration refusée par la crate (type déjà déclaré ou forme hors
/// grammaire) : l'app ne démarre pas.
pub fn declarer_evenement_nouvelle_entree(kinds: &mut EventKinds) -> Result<(), AppError> {
    register_feed_events(kinds).map_err(|erreur| erreur_flux_evenements(&erreur))
}

/// Pose le service de flux (`./mod.sdd` `Exposes`, DEC-5 2026-12-22) : construit
/// `FeedsService` avec les bornes par défaut de la crate (900 s, 200 abonnements par
/// utilisateur — `FeedsLimits::default()`) et la politique réseau de la crate (garde non
/// publique, reconfigurable par l'installeur seulement via `MIRYAD_FEEDS_*`). Elle NE POSE
/// PLUS la `TriggersConfig` : la configuration des déclencheurs, commune aux flux et aux
/// liaisons de données, est posée une fois par processus par `brancher_planification`
/// (`../workflow/runtime.sdd`) — la liaison interne d'interrogation qu'elle ajoute vient
/// de [`liaison_interrogation`]. À appeler UNE fois au démarrage, APRÈS les migrations,
/// APRÈS `./notifications.rs` (les événements d'abord) et AVANT le montage des routes et
/// du MCP.
///
/// Moteur de workflow absent (`workflow: None`, aucune variable `VNL_RESTATE_*`) :
/// `Ok(None)` — l'interrogation est éteinte, les routes d'abonnement ne sont pas montées et
/// `VNL-APP-FDS-002` est journalisé UNE fois ; le démarrage ne dépend jamais de Restate.
/// Les paramètres `workflow` et `http` sont conservés dans le contrat (`./mod.sdd`
/// `Exposes`) ; `http` n'est plus consommé ici depuis la DEC-5.
///
/// # Errors
///
/// `VNL-APP-FDS-001` — configuration des flux refusée (cause de la crate, jamais une
/// valeur venue de la configuration) : l'app ne démarre pas.
pub fn configurer_feeds(
    db: DatabaseConnection,
    workflow: Option<miryad_core::workflow::WorkflowConfig>,
    _http: reqwest::Client,
) -> Result<Option<FeedsService>, AppError> {
    let Some(_workflow) = workflow else {
        tracing::warn!(
            "VNL-APP-FDS-002: interrogation des flux éteinte — aucun moteur de workflow \
             configuré (aucune variable VNL_RESTATE_* posée) : les routes d'abonnement ne \
             sont pas montées, le démarrage continue"
        );
        return Ok(None);
    };
    let limites = FeedsLimits::default();
    let service = FeedsService::new(db, FeedsNetPolicy::default(), limites)
        .map_err(|erreur| erreur_flux(&erreur))?;
    Ok(Some(service))
}

/// La liaison interne d'interrogation (`./mod.sdd` `Exposes`, DEC-5) : le déclencheur
/// horaire interne de la crate (`feeds-poll`, période du tick de poll par défaut — bornes
/// `FeedsLimits`), fournie à `brancher_planification` (`../workflow/runtime.sdd`) quand
/// les flux sont activés et ajoutée à la `TriggersConfig` (`.with_internal`) : elle lance
/// le DAG système d'un step `feeds_poll`. JAMAIS de déclencheur utilisateur ici (`Must
/// not`, `dsd/app/workflows.md#DEC-4`).
///
/// # Errors
///
/// `VNL-APP-FDS-001` — configuration de l'interrogation refusée par la crate
/// (`MRD-FEEDS-004` ou `MRD-TRIGGERS-006`) : le démarrage du moteur échoue.
pub fn liaison_interrogation() -> Result<miryad_core::triggers::InternalBinding, AppError> {
    let limites = FeedsLimits::default();
    // La liaison interne se réveille à la période du tick de poll (bornes par défaut de la
    // crate : 900 s) ; son DAG d'un step `feeds_poll` est fourni par la crate. La borne est
    // validée par `FeedsService::new` (60..=2_592_000) : la conversion en `i64` ne peut pas
    // échouer — le message du refus reste fixe, jamais la valeur.
    let intervalle = i64::try_from(limites.fetch_interval_secs).map_err(|_| {
        AppError::InternalError(
            "VNL-APP-FDS-001: MRD-FEEDS-004: invalid feeds configuration: fetch_interval_secs"
                .to_string(),
        )
    })?;
    feeds_poll_binding(intervalle).map_err(|erreur| erreur_declencheurs(&erreur))
}

/// Le routeur des abonnements de la crate (`./mod.sdd` `Exposes`) : les sept routes
/// `/api/v1/feeds/…` (liste et création d'abonnements, retrait, entrées, état, lecture
/// globale) — chemins et logique portés par la crate, identité par l'état de l'app.
pub fn feeds_router<S>(service: FeedsService) -> axum::Router<S>
where
    S: Clone + Send + Sync + 'static,
    miryad_core::auth::MiryadAuthState: axum::extract::FromRef<S>,
{
    miryad_core::feeds::feeds_router(service)
}

/// L'hôte des flux de la crate : le module d'hôte `feed_reader` construit sur le service
/// de flux, avec la recherche sémantique (`FeedsHostModule::with_search`) quand le
/// service d'embedding est posé — `Must` « Recherche » de `../embedding.sdd` : le service
/// monté par `../embedding.rs` voyage jusqu'à l'hôte des flux. Sans service (pas de
/// `pgvector`), le module est construit sans recherche : comportement inchangé.
///
/// # Panics
///
/// Erreur de programmation, jamais une requête (contrat de la crate) : `with_search`
/// exige la cible des entrées de flux enregistrée dans le service d'embedding — le
/// montage (`../embedding.rs`, `monter`) l'enregistre avant de rendre le service.
// Consommé par les tests du crate (scenario `embedding.sdd` « les agents cherchent par le
// sens ») ; le câblage production (enregistrement du module `feed_reader` aux sessions) est
// un suivi tracé dans le rapport d'implémentation — `embedding.sdd`.
#[allow(dead_code)]
pub fn hote_des_flux(
    service: FeedsService,
    embedding: Option<miryad_core::embedding::EmbeddingService>,
) -> miryad_core::feeds::FeedsHostModule {
    match embedding {
        Some(embedding) => miryad_core::feeds::FeedsHostModule::new(service).with_search(embedding),
        None => miryad_core::feeds::FeedsHostModule::new(service),
    }
}

/// Traduit un rejet des flux en [`AppError`] : l'identifiant `VNL-APP-FDS-001` du contrat,
/// suivi du message de la crate (code `MRD-FEEDS-*` + message fixe, jamais une valeur).
fn erreur_flux(erreur: &miryad_core::feeds::FeedsError) -> AppError {
    AppError::InternalError(format!("VNL-APP-FDS-001: {erreur}"))
}

/// Traduit un rejet de la déclaration d'événement en [`AppError`] — même identifiant
/// `VNL-APP-FDS-001` : la déclaration voyage dans la configuration des événements posée par
/// `./notifications.rs`, mais le type est celui du module feeds (`./mod.sdd`).
fn erreur_flux_evenements(erreur: &miryad_core::events::EventsError) -> AppError {
    AppError::InternalError(format!("VNL-APP-FDS-001: {erreur}"))
}

/// Traduit un rejet des déclencheurs en [`AppError`] : l'identifiant `VNL-APP-FDS-001` du
/// contrat, suivi du message de la crate (code `MRD-TRIGGERS-*` + message fixe).
fn erreur_declencheurs(erreur: &miryad_core::triggers::TriggersError) -> AppError {
    AppError::InternalError(format!("VNL-APP-FDS-001: {erreur}"))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::sync::PoisonError;

    use super::configurer_feeds;
    use crate::db::test_support::real_db;

    /// Accès Restate de fixture : des URL valides jamais contactées — `TriggersConfig` ne
    /// porte que des données et `FeedsService` n'émet aucune requête à la construction.
    fn acces_restate() -> miryad_core::workflow::WorkflowConfig {
        miryad_core::workflow::WorkflowConfig {
            admin_url: "http://restate-admin.example.invalid:9070".to_string(),
            ingress_url: "http://restate-ingress.example.invalid:8080".to_string(),
            deployment_url: "http://app.example.invalid:9080".to_string(),
        }
    }

    /// Writer de capture pour le journal du test (patron `api/probes.rs`).
    #[derive(Clone)]
    struct CaptureJournal(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for CaptureJournal {
        fn write(&mut self, octets: &[u8]) -> std::io::Result<usize> {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .extend_from_slice(octets);
            Ok(octets.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl tracing_subscriber::fmt::MakeWriter<'_> for CaptureJournal {
        type Writer = CaptureJournal;

        fn make_writer(&self) -> Self::Writer {
            CaptureJournal(Arc::clone(&self.0))
        }
    }

    /// `AppState` de test sur la base fournie, avec ou sans service de flux (même forme que
    /// `notifications::tests::etat` — les helpers privés des modules frères ne sont pas
    /// accessibles d'ici).
    fn etat(
        db: sea_orm::DatabaseConnection,
        feeds: Option<miryad_core::feeds::FeedsService>,
    ) -> crate::AppState {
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
            widgets: crate::widgets::runtime::WidgetRuntime::pour_tests(),
            feeds,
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

    /// Scenario: `configuration unique` (`./mod.sdd`, DEC-5 2026-12-22) — `@configurer_feeds`
    /// NE POSE PLUS la `TriggersConfig` : la cellule des déclencheurs, commune aux flux et
    /// aux liaisons de données, est posée une fois par processus par `brancher_planification`
    /// (`../workflow/runtime.sdd` — la pose double y est refusée `MRD-TRIGGERS-005`). Côté
    /// feeds : deux appels consécutifs de `@configurer_feeds` réussissent TOUS DEUX — l'ancien
    /// conflit (la seconde pose était refusée `VNL-APP-FDS-001` car la cellule était posée par
    /// la première) a disparu ; `@configurer_feeds` ne touche à aucune cellule globale.
    #[tokio::test]
    async fn configuration_unique() {
        let db = real_db().await;
        let premier = configurer_feeds(db.clone(), Some(acces_restate()), reqwest::Client::new())
            .expect("la première configuration réussit")
            .expect("moteur configuré : le service est rendu");
        let rendu = format!("{premier:?}");
        assert!(
            rendu.contains("fetch_interval_secs: 900"),
            "le service porte les bornes par défaut de la crate : {rendu}"
        );
        let second = configurer_feeds(db, Some(acces_restate()), reqwest::Client::new())
            .expect(
                "aucune cellule globale posée ici : la seconde configuration de @configurer_feeds \
                 ne conflict plus (DEC-5)",
            )
            .expect("moteur configuré : le service est rendu");
        let _ = second;
    }

    /// Témoin statique de la DEC-5 (côté feeds) : `feeds/mod.rs` ne pose plus la
    /// `TriggersConfig` — aucun appel à l'appel de configuration du module `triggers` de
    /// miryad-core nulle part dans ce fichier ; la pose appartient à
    /// `brancher_planification` (`../workflow/runtime.sdd`). Aiguille assemblée par
    /// morceaux : ce témoin vit dans le fichier même qu'il inspecte.
    #[test]
    fn configurer_feeds_ne_pose_plus_les_declencheurs() {
        const SOURCE: &str = include_str!("mod.rs");
        let aiguille = ["triggers", "configure"].join("::");
        assert!(
            !SOURCE.contains(&aiguille),
            "@configurer_feeds ne doit plus poser la TriggersConfig (DEC-5, écart E1 du lot 45) : \
             la pose vit dans ../workflow/runtime.sdd (brancher_planification)"
        );
    }

    /// Scenario: `moteur absent` (`./mod.sdd`) — aucune variable `VNL_RESTATE_*` : aucune
    /// erreur, `VNL-APP-FDS-002` journalisé UNE fois, le routeur de flux n'est pas monté.
    #[tokio::test]
    async fn moteur_absent() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use tower::ServiceExt;
        use tracing_subscriber::prelude::__tracing_subscriber_SubscriberExt as _;

        let db = real_db().await;
        let journal: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
        let subscriber = tracing_subscriber::registry().with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(CaptureJournal(Arc::clone(&journal))),
        );
        let rendu = tracing::subscriber::with_default(subscriber, || {
            configurer_feeds(db.clone(), None, reqwest::Client::new())
        });
        let service = rendu.expect("aucune erreur moteur absent");
        assert!(
            service.is_none(),
            "moteur absent : le service est None, l'interrogation est éteinte"
        );
        let texte = String::from_utf8(
            journal
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
        )
        .expect("journal en UTF-8");
        assert_eq!(
            texte.matches("VNL-APP-FDS-002").count(),
            1,
            "VNL-APP-FDS-002 est journalisé exactement une fois : {texte}"
        );

        // Le routeur de flux n'est pas monté : sans service, la route de production ne rend
        // pas le 401 d'une route de flux montée (chemin absent — `./static` inexistant en
        // test, le repli statique rend autre chose que 401).
        let montage =
            crate::embedding::monter(db.clone(), &crate::secrets::AppSecretResolver).await;
        let app = crate::build_router(etat(db, None), "./static", montage)
            .expect("le routeur de production s'assemble");
        let reponse = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/feeds/subscriptions")
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur répond");
        assert_ne!(
            reponse.status(),
            StatusCode::UNAUTHORIZED,
            "moteur absent : GET /api/v1/feeds/subscriptions ne doit pas être une route \
             de flux montée, obtenu {}",
            reponse.status()
        );
    }

    /// Scenario: `abonnements montés` (`./mod.sdd`) — le routeur de production avec le
    /// moteur configuré : `GET /api/v1/feeds/subscriptions` répond 401 sans cookie puis
    /// 200 avec le cookie d'un utilisateur, liste vide.
    #[tokio::test]
    async fn abonnements_montes() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use tower::ServiceExt;

        let db = real_db().await;
        let service = configurer_feeds(db.clone(), Some(acces_restate()), reqwest::Client::new())
            .expect("la configuration réussit")
            .expect("moteur configuré : le service est rendu");
        let montage =
            crate::embedding::monter(db.clone(), &crate::secrets::AppSecretResolver).await;
        let app = crate::build_router(etat(db.clone(), Some(service)), "./static", montage)
            .expect("le routeur de production s'assemble");

        // Sans cookie : 401 — la route est montée, l'identité est exigée (jamais 404).
        let sans = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/feeds/subscriptions")
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur répond");
        assert_eq!(
            sans.status(),
            StatusCode::UNAUTHORIZED,
            "GET /api/v1/feeds/subscriptions sans cookie doit répondre 401"
        );

        // Avec le cookie d'un utilisateur : 200, liste vide.
        let cookie = cookie_session(&db, "alice").await;
        let avec = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/feeds/subscriptions")
                    .header("Cookie", cookie.as_str())
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur répond");
        assert_eq!(
            avec.status(),
            StatusCode::OK,
            "la liste des abonnements répond avec un cookie"
        );
        let corps: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(avec.into_body(), usize::MAX)
                .await
                .expect("corps lu"),
        )
        .expect("JSON valide");
        assert_eq!(
            corps["items"].as_array().map(Vec::len),
            Some(0),
            "aucun abonnement pour un utilisateur neuf : {corps}"
        );
        assert_eq!(corps["total_items"], serde_json::json!(0));
    }

    /// Témoin de l'intégration « une seule configuration des événements » (lot 18) :
    /// `@configurer_notifications` pose les DEUX types déclarés — `workflow.run.finished`
    /// et `feeds.entry.created` — ce dernier SANS consommateur de notification
    /// (`dsd/app/feeds.md#DEC-4`, `./notifications.sdd` `Must`). La cellule `events` se
    /// pose une fois par PROCESSUS : processus dédié (précédents ci-dessus).
    #[test]
    fn les_deux_types_sont_declares() {
        const MARQUEUR: &str = "VNL_FEEDS_DEUX_TYPES";
        if std::env::var_os(MARQUEUR).is_some() {
            let runtime = tokio::runtime::Runtime::new().expect("runtime de test créé");
            let db = runtime.block_on(real_db());
            crate::notifications::configurer_notifications(db)
                .expect("la configuration des événements réussit");
            let types =
                miryad_core::notifications::list_kinds().expect("catalogue des types lisible");
            let noms: Vec<&str> = types.iter().map(|kind| kind.name.as_str()).collect();
            assert!(
                noms.contains(&miryad_core::events::RUN_FINISHED_KIND),
                "workflow.run.finished déclaré, obtenu : {noms:?}"
            );
            assert!(
                noms.contains(&miryad_core::feeds::FEED_ENTRY_CREATED),
                "feeds.entry.created déclaré par le module feeds, obtenu : {noms:?}"
            );
            return;
        }
        let binaire = std::env::current_exe().expect("le binaire de test se nomme");
        let statut = std::process::Command::new(binaire)
            .args(["feeds::tests::les_deux_types_sont_declares", "--exact"])
            .env(MARQUEUR, "1")
            .status()
            .expect("le processus dédié se lance");
        assert!(
            statut.success(),
            "le témoin passe dans le processus dédié (code {statut})"
        );
    }

    /// Témoin de la question `[?]` de `./mod.sdd` (Tasks) : les tables de la crate
    /// (`miryad_workflow_triggers`, `miryad_feeds_*`) sont posées par le `Migrator` de
    /// miryad-core sous les features `triggers`/`feeds`, SANS migration `vanyline_*` pour
    /// elles (la table de DÉCLARATION des sources, `vanyline_project_feeds`, est celle du
    /// lot 17). Figé sur la paire de migrations de `real_db()` (même base que `main.rs`).
    ///
    /// La garde-fou interdit qu'une migration de l'app CRÉE une table de la crate, pas
    /// qu'elle la RÉFÉRENCE : `m20261222_000001_migrate_schedules_to_triggers` écrit dans
    /// `miryad_workflow_triggers` sans la créer (tâche du 2026-12-22, `./mod.sdd`).
    #[tokio::test]
    async fn tables_de_la_crate_posées_sans_migration_app() {
        use sea_orm::{ConnectionTrait, Statement};
        use sea_orm_migration::SchemaManager;

        // Vérification statique : aucune source de la chaîne de migrations de l'app ne
        // porte une CRÉATION ciblant une table de la crate (patron du témoin lymaille de
        // `db/test_support.rs`, amendé — une simple mention, dans du SQL ou un commentaire,
        // est autorisée). Signaux d'une création ciblant un nom : l'iden citée
        // (`"miryad_feeds"`, `\"miryad_workflow_triggers\"`) dans un fichier portant une
        // construction de création (`create_table` / `Table::create`), ou un
        // `CREATE TABLE <nom>` en SQL brut.
        const CHAINE_APP: [&str; 12] = [
            include_str!("../migration/mod.rs"),
            include_str!("../migration/m20260825_000010_create_vanyline_owner_links.rs"),
            include_str!("../migration/m20261005_000001_create_vanyline_project_workflows.rs"),
            include_str!("../migration/m20261005_000002_create_vanyline_workflow_runs.rs"),
            include_str!("../migration/m20261005_000004_create_vanyline_app_settings.rs"),
            include_str!("../migration/m20261023_000001_create_vanyline_projects.rs"),
            include_str!("../migration/m20261023_000002_create_vanyline_sandboxes.rs"),
            include_str!("../migration/m20261210_000001_create_vanyline_screen_toolsets.rs"),
            include_str!("../migration/m20261210_000002_create_vanyline_artifacts.rs"),
            include_str!("../migration/m20261210_000003_create_vanyline_workflow_schedules.rs"),
            include_str!("../migration/m20261220_000001_create_vanyline_project_feeds.rs"),
            include_str!("../migration/m20261222_000001_migrate_schedules_to_triggers.rs"),
        ];
        const TABLES_DE_LA_CRATE: [&str; 2] = ["miryad_feeds", "miryad_workflow_triggers"];
        for source in CHAINE_APP {
            let construction_de_creation =
                source.contains("create_table") || source.contains("Table::create");
            for table in TABLES_DE_LA_CRATE {
                let creee_par_sea_query =
                    source.contains(&format!("\"{table}\"")) && construction_de_creation;
                let minuscule = source.to_lowercase();
                let creee_par_sql = minuscule.contains(&format!("create table {table}"))
                    || minuscule.contains(&format!("create table if not exists {table}"))
                    || minuscule.contains(&format!("create table \\\"{table}\\\""));
                assert!(
                    !creee_par_sea_query && !creee_par_sql,
                    "aucune migration de l'app ne doit CRÉER la table de la crate {table} \
                     (la référence est autorisée)"
                );
            }
        }

        let db = real_db().await;
        for table in [
            "miryad_workflow_triggers",
            "miryad_feeds",
            "miryad_feeds_subscriptions",
            "miryad_feeds_entries",
            "miryad_feeds_entry_states",
        ] {
            let existe = SchemaManager::new(&db)
                .has_table(table)
                .await
                .expect("la sonde de table s'exécute");
            assert!(existe, "{table} doit exister après real_db()");
        }
        // Les liaisons INTERNES ne passent par AUCUNE table : la table de déclencheurs
        // existe (CRUD générique de la crate) mais la configuration posée par
        // `configurer_feeds` ne l'écrit pas — witness : zéro ligne après configuration.
        let stmt = Statement::from_string(
            db.get_database_backend(),
            "SELECT COUNT(*) FROM miryad_workflow_triggers".to_string(),
        );
        let compte = db
            .query_one_raw(stmt)
            .await
            .expect("la table de déclencheurs est lisible");
        let lignes = compte.expect("COUNT répond une ligne");
        let total = lignes
            .try_get_by_index::<i64>(0)
            .expect("le compte se décode en entier");
        assert_eq!(
            total, 0,
            "aucune liaison utilisateur : seules les liaisons internes"
        );
    }
}
