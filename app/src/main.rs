//! Binaire `vanyline-app` : SÉQUENCE de démarrage ordonnée (config → DB →
//! migrations → OIDC → routeur) et assemblage du routeur racine — contrat :
//! `main.sdd`.
#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::assert_is_empty
    )
)]

mod acp;
mod api;
mod auth;
mod config;
mod dashboards;
mod db;
mod embedding;
mod error;
mod feeds;
mod identity;
mod k8s;
mod mcp_domain;
mod metrics;
mod migration;
mod notifications;
mod prometheus;
mod provisioning;
mod secrets;
mod sessions;
mod user_secrets;
mod widgets;
mod workflow;
mod ws;

use std::net::SocketAddr;
use std::sync::Arc;

use axum::{Router, extract::FromRef, routing::get};
use config::Config;
use error::AppError;
use miryad_core::auth::{MiryadAuthState, OidcClient};
use miryad_core::rest::openapi::{resource_openapi, swagger_ui_router};
use miryad_core::rest::resource_router;
use sea_orm_migration::MigratorTrait;
use tower_http::services::{ServeDir, ServeFile};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};
use vanyline_lib::k8s::VnlK8sClient;

/// État global partagé par tout le routeur (visibilité limitée au crate :
/// binaire, aucun consommateur externe) — champ à champ : `main.sdd`.
#[derive(Clone)]
pub struct AppState {
    /// Configuration lue depuis l'environnement (`config.sdd`).
    pub config: Config,
    /// Clé de scellement des cookies, dérivée de `COOKIE_SECRET` (64 premiers
    /// octets) ; seul consommateur en production : le clone injecté dans
    /// `MiryadAuthState` au démarrage.
    pub cookie_key: cookie::Key,
    /// Client K8s lazy : initialisé `None`, découverte à la première requête,
    /// jamais au démarrage (`k8s.sdd`).
    pub k8s: Arc<tokio::sync::Mutex<Option<VnlK8sClient>>>,
    /// État miryad-core construit au démarrage ; c'est LE porteur de la
    /// connexion DB (`db` y est mové, pas de champ `db` distinct).
    pub auth: MiryadAuthState,
    /// Hub de push des phases de sandbox (`ws/sandbox_state.sdd`).
    pub shared_sandbox_state: ws::sandbox_state::SharedState,
    /// Exécution des widgets scriptés (`widgets/runtime.sdd`) : le `WidgetService` de la crate
    /// (exécuteur et cache partagés), construit au démarrage sur l'hôte lymaille partagé
    /// (`main.sdd` étape 10ter).
    pub widgets: widgets::runtime::WidgetRuntime,
    /// Handle du moteur de workflow (`workflow/runtime.sdd`) — `None` quand l'app n'est
    /// pas configurée pour un moteur (aucune `VNL_RESTATE_*`) : aucun port d'endpoint
    /// ouvert, les routes de workflow répondent `503` (W4, `api/workflows.sdd`).
    pub workflow: Option<workflow::WorkflowRuntime>,
    /// Service des flux de veille (`feeds/mod.sdd`, lot 18) — `None` quand aucun moteur de
    /// workflow n'est configuré : l'interrogation est éteinte et les routes d'abonnement
    /// ne sont pas montées (`VNL-APP-FDS-002`, le démarrage ne dépend jamais de Restate).
    pub feeds: Option<miryad_core::feeds::FeedsService>,
}

impl FromRef<AppState> for MiryadAuthState {
    fn from_ref(state: &AppState) -> Self {
        state.auth.clone()
    }
}

/// Filtre `RUST_LOG` appliqué en l'absence de la variable d'environnement
/// (`main.sdd`) : `warn` global — les avertissements et erreurs des
/// bibliothèques (`miryad-core`, `lymaille`) sont journalisés — plus le crate
/// applicatif en `debug`. Aucune directive `tower_http` : aucune couche
/// `TraceLayer` n'est posée (`main.sdd`).
fn filtre_par_defaut() -> tracing_subscriber::EnvFilter {
    tracing_subscriber::EnvFilter::new("warn,vanyline_app=debug")
}

// tooling.sdd D5 — main.sdd §Séquence de démarrage : l'ordre contractuel des étapes
// (rustls → tracing → config → cookie → DB → migrations → OIDC → routeur → bind/serve)
// est LE contrat de cette fonction ; toute extraction en sous-fonctions fragmenterait
// la séquence vérifiable telle quelle.
#[allow(clippy::too_many_lines)] // main.sdd : séquence de démarrage ordonnée contractée en une fonction
#[tokio::main]
async fn main() {
    // reqwest (rustls-tls) et kube (rustls-tls) tirent chacun un backend crypto
    // rustls différent (ring / aws-lc-rs) — les deux finissent compilés dans le
    // même binaire (unification des features Cargo). Sans provider explicite,
    // rustls panique au premier client TLS construit sans provider déjà
    // installé (observé en pratique sur le client K8s, jamais sur le client
    // OIDC/reqwest qui résout son provider en interne sans passer par le
    // helper global ambigu).
    rustls::crypto::ring::default_provider()
        .install_default()
        .ok();

    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| filtre_par_defaut()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    let config = Config::from_env().unwrap_or_else(|e| {
        tracing::error!("{}", e);
        std::process::exit(1);
    });

    let listen_addr: SocketAddr = config.listen_addr.parse().unwrap_or_else(|_| {
        tracing::error!("VNL-CFG-008: invalid LISTEN_ADDR: {}", config.listen_addr);
        std::process::exit(1);
    });

    let cookie_key = {
        use base64::Engine;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&config.cookie_secret)
            .unwrap_or_else(|_| config.cookie_secret.as_bytes().to_vec());
        if bytes.len() < 64 {
            tracing::error!("VNL-CFG-005: COOKIE_SECRET must be at least 64 bytes");
            std::process::exit(1);
        }
        cookie::Key::from(&bytes[..64])
    };

    let db = sea_orm::Database::connect(&config.database_url)
        .await
        .unwrap_or_else(|e| {
            tracing::error!("VNL-DB-003: cannot connect to database (sea-orm): {e}");
            std::process::exit(1);
        });

    miryad_core::migration::Migrator::up(&db, None)
        .await
        .unwrap_or_else(|e| {
            tracing::error!("VNL-DB-004: miryad-core migrations failed: {e}");
            std::process::exit(1);
        });

    migration::Migrator::up(&db, None)
        .await
        .unwrap_or_else(|e| {
            tracing::error!("VNL-DB-005: app migrations failed: {e}");
            std::process::exit(1);
        });

    // Jeton de provisionnement (`provisioning.sdd`, tâche 0.1.1) : appelé
    // APRÈS les migrations (les tables `miryad_users`/`miryad_api_tokens`
    // doivent exister) et AVANT de servir. Variable posée : compte
    // `system:provisioning` (groupe `admin`) + jeton `provisioning` garantis,
    // tout autre jeton du sujet retiré (rotation) ; variable absente/vide ou
    // jeton trop court (`VNL-APP-PROV-001` journalisé) : aucun compte,
    // anciens jetons retirés, l'app démarre. Échec de base : refus fermé,
    // l'app ne démarre pas (comme une migration), identifiant
    // `VNL-APP-PROV-002`. Le poivre est celui des jetons de l'app
    // (`COOKIE_SECRET`, même valeur que `token_pepper` de l'état d'auth).
    provisioning::provision_from_env(&db, &config.cookie_secret)
        .await
        .unwrap_or_else(|e| {
            tracing::error!(
                "VNL-APP-PROV-002: provisioning du compte system:provisioning impossible: {e}"
            );
            std::process::exit(1);
        });

    // B9 sessions lymaille (`sessions/mod.sdd`, `main.sdd` amendé) : le catalogue est publié
    // AVANT le bind (idempotent, `sessions/catalog.sdd`) ; panne = refus fermé, l'app ne
    // démarre pas — identifiant `VNL-APP-SES-109`, suite des identifiants du montage.
    sessions::catalog::ensure_catalog(&db)
        .await
        .unwrap_or_else(|e| {
            tracing::error!("VNL-APP-SES-109: catalogue lymaille non publié: {e}");
            std::process::exit(1);
        });

    // Jetons personnels des fournisseurs d'inférence (`user_secrets.sdd`, tâche 0.1.1) :
    // magasin configuré UNE fois APRÈS les migrations (la table `vanyline_user_secrets`
    // doit exister) et AVANT de servir — clé AES-256 dérivée de `COOKIE_SECRET` par HKDF
    // avec un libellé dédié ; une rotation du secret rend les valeurs existantes
    // indéchiffrables, elles comptent alors comme absentes (repli environnement). Panne :
    // refus fermé, l'app ne démarre pas — identifiant `VNL-APP-USEC-005`.
    user_secrets::configurer(db.clone(), &config.cookie_secret).unwrap_or_else(|e| {
        tracing::error!("VNL-APP-USEC-005: magasin des jetons personnels non configuré: {e}");
        std::process::exit(1);
    });

    // Modèle d'embedding (`embedding.sdd`) : service d'embedding de miryad-core monté APRÈS
    // les migrations et AVANT de servir. Infaillible (`Must`) : sans `pgvector`, le reste de
    // l'application tourne sans lui et la raison se voit dans l'état `GET` des routes
    // d'administration. Le montage voyage ensuite jusqu'au routeur (`build_router`) et —
    // `Must` « Recherche » — son service est passé aux dépendances d'assemblage des
    // sessions (`lymaille_router`, qui le portent jusqu'au module d'hôte `project_feeds`
    // et sa fonction `search`) et au sous-agent de workflow (`start_runtime`).
    let montage = embedding::monter(db.clone(), &crate::secrets::AppSecretResolver).await;
    // Tâche de fond de réconciliation (`embedding.sdd`, `Must` « Réconciliation ») : à
    // intervalle fixe, elle vectorise l'existant sans intervention — pas de step de workflow,
    // la recherche ne dépend pas de Restate. Sans service (pas de `pgvector`), rien n'est
    // lancé.
    embedding::lancer_reconciliation(&montage, embedding::INTERVALLE_RECONCILIATION);

    let miryad_oidc_client = OidcClient::new(&config.oidc_config())
        .await
        .unwrap_or_else(|e| {
            tracing::error!("VNL-AUTH-004: cannot build miryad-core OIDC client: {e}");
            std::process::exit(1);
        });

    let auth_state = MiryadAuthState {
        oidc_client: std::sync::Arc::new(miryad_oidc_client),
        cookie_key: cookie_key.clone(),
        post_login_redirect: "/#/".to_string(),
        post_logout_redirect: "/#/".to_string(),
        db,
        // L'app n'est exposée que derrière l'Ingress HTTPS de l'Application : cookies scellés
        // `Secure` en dur. Arbitrage Sébastien 2026-10-05, cf. `main.sdd` étape 10.
        secure_cookies: true,
        // Poivre HMAC des empreintes de tokens API : dérivé du secret existant `COOKIE_SECRET`
        // (longueur ≥ 64 contrôlée plus haut), aucune nouvelle variable d'env. Effet accepté :
        // une rotation de `COOKIE_SECRET` réémet les tokens API (décision Sébastien 2026-10-05).
        token_pepper: config.cookie_secret.clone(),
    };

    let static_dir = config.static_dir.clone();
    let k8s: Arc<tokio::sync::Mutex<Option<vanyline_lib::k8s::VnlK8sClient>>> =
        Arc::new(tokio::sync::Mutex::new(None));
    // L'hôte lymaille est construit avant l'état (il ne le lit pas) et partagé avec le
    // `WidgetRuntime`, comme avec les sessions (`main.sdd` étape 10ter).
    let hote: miryad_core::lymaille::SharedHost = sessions::lymaille_shared_host_des(
        auth_state.db.clone(),
        Arc::clone(&k8s),
        config.k8s_namespace.clone(),
    );
    let widgets = widgets::runtime::WidgetRuntime::new(auth_state.db.clone(), Some(hote), &config);
    let mut state = AppState {
        config,
        cookie_key,
        k8s,
        auth: auth_state,
        shared_sandbox_state: ws::sandbox_state::SharedState::new(),
        widgets,
        workflow: None,
        feeds: None,
    };

    // Journal d'événements et notifications de fin de run (`notifications.sdd`, lot 14,
    // recâblé lot 25) : configuration posée UNE fois APRÈS les migrations (les tables
    // `miryad_events*` et `miryad_notifications*` existent) et AVANT le moteur de workflow
    // (le moteur émet `workflow.run.finished` — une émission avant configuration est
    // refusée par la crate) comme avant le montage des routes et du MCP. Panne = refus
    // fermé, l'app ne démarre pas : l'identifiant `VNL-APP-NTF-001` est porté par l'erreur
    // elle-même. La purge de rétention n'est PLUS détachée ici (décision 2026-12-20) :
    // `start_runtime` enregistre le `NotificationsJob` dans les `PeriodicJobs` de
    // l'endpoint Restate et arme les chaînes de dispatch et de purge.
    notifications::configurer_notifications(state.auth.db.clone()).unwrap_or_else(|e| {
        tracing::error!("{}", e);
        std::process::exit(1);
    });

    // Configuration du moteur lue UNE fois (`workflow/runtime.sdd`, FAIL-FAST revu
    // 2026-10-14) — `Ok(None)` silencieux seulement si AUCUNE variable `VNL_RESTATE_*` n'est
    // posée (moteur éteint voulu, aucun port ouvert, aucune requête Restate) ; `Err` (config
    // partielle ou deployment non dérivable) ⇒ fail-fast exit(1).
    let wf_config = match workflow::WorkflowConfigApp::from_config(&state.config) {
        Ok(valeur) => valeur,
        Err(e) => {
            tracing::error!("VNL-WF-001: moteur de workflow incapable de démarrer: {e}");
            std::process::exit(1);
        }
    };

    // Flux de veille (`feeds/mod.sdd`, lot 18) : APRÈS les migrations et APRÈS
    // `@configurer_notifications` (les événements d'abord — `feeds.entry.created` est déclaré
    // par sa configuration), AVANT le montage des routes et du MCP. Moteur absent :
    // `Ok(None)` — flux éteints, `VNL-APP-FDS-002` journalisé une fois par
    // `configurer_feeds`, routes d'abonnement non montées ; le démarrage ne dépend jamais de
    // Restate. Panne de configuration : `VNL-APP-FDS-001`, l'app ne démarre pas.
    match feeds::configurer_feeds(
        state.auth.db.clone(),
        wf_config
            .as_ref()
            .map(workflow::WorkflowConfigApp::miryad_config),
        reqwest::Client::new(),
    ) {
        Ok(service) => state.feeds = service,
        Err(e) => {
            tracing::error!("{}", e);
            std::process::exit(1);
        }
    }

    match wf_config {
        None => {}
        Some(wf_config) => {
            state.workflow = Some(
                workflow::runtime::start_runtime(&state, &wf_config, montage.service.clone())
                    .await
                    .unwrap_or_else(|e| {
                        tracing::error!(
                            "VNL-WF-001: moteur de workflow incapable de démarrer: {e}"
                        );
                        std::process::exit(1);
                    }),
            );
            // Purge quotidienne des runs (une seule tâche, moteur configuré seulement) ;
            // le handle est détaché : la tâche vit avec le processus.
            let _purge_runs = workflow::runtime::demarrer_purge_quotidienne(state.auth.db.clone());
        }
    }

    // Métriques (`metrics.sdd`, scénario `metriques_hors_du_port_utilisateur` de `main.sdd`) :
    // recorder global et port DISTINCT du port utilisateur, hors du routeur principal. Une
    // panne d'installation ou d'ouverture est une fatalité de démarrage (`Raises`,
    // `VNL-APP-MET-001` / `VNL-APP-MET-002`) : l'app ne démarre pas. Le serveur est
    // détaché : il vit avec le processus, comme le routeur principal.
    let metrics_handle = metrics::init_metrics().unwrap_or_else(|e| {
        tracing::error!("{}", e);
        std::process::exit(1);
    });
    let metrics_listen: SocketAddr = state.config.metrics_listen.parse().unwrap_or_else(|e| {
        tracing::error!(
            "VNL-APP-MET-002: invalid metrics listen {}: {}",
            state.config.metrics_listen,
            e
        );
        std::process::exit(1);
    });
    let metrics_runtime: Option<Arc<dyn crate::workflow::status::RestateAdmin>> = state
        .workflow
        .clone()
        .map(|runtime| Arc::new(runtime) as Arc<dyn crate::workflow::status::RestateAdmin>);
    let metrics_db = state.auth.db.clone();
    tokio::spawn(async move {
        if let Err(e) =
            metrics::serve_metrics(metrics_listen, metrics_handle, metrics_db, metrics_runtime)
                .await
        {
            tracing::error!("{}", e);
            std::process::exit(1);
        }
    });

    // Backend de tableaux de bord de miryad-core (`dashboards/mod.sdd`, montée 2026-12-10) :
    // registre, défauts et bornes posés UNE fois AVANT le montage des routes et du MCP — une
    // écriture avant configuration est refusée par la crate (`MRD-DASHBOARDS-012`). Panne =
    // refus fermé, l'app ne démarre pas : identifiant `VNL-APP-DSH-013`, suite des
    // identifiants du montage. Le fait « Prometheus configuré » conditionne le widget `usage`
    // des défauts (`dashboards/defaults.sdd`, `usage_seulement_avec_prometheus`).
    dashboards::configurer(state.config.prometheus_url.is_some()).unwrap_or_else(|e| {
        tracing::error!("VNL-APP-DSH-013: backend de tableaux de bord non configuré: {e}");
        std::process::exit(1);
    });

    // Réconciliateur d'identité (`identity.sdd`, étape 10quater) — tâche de fond :
    // passage immédiat puis toutes les 60 s. Aucune fatalité : un passage en erreur est
    // journalisé et réessayé au tour suivant, l'app sert sans attendre le premier passage.
    // Lancé APRÈS les migrations (les tables d'identité doivent exister) et avant
    // l'assemblage du router racine.
    let _identity_reconciler = identity::spawn_identity_reconciler(&state);

    // Réconciliateur des sources de flux (`feeds/sources.sdd`, lot 19) — tâche de fond,
    // même patron : passage immédiat puis toutes les 10 minutes ; un passage en erreur est
    // journalisé et réessayé au tour suivant. Lancé APRÈS le réconciliateur d'identité,
    // aucune fatalité : flux éteints (moteur absent), les passages sont écartés.
    let _feeds_reconciler = feeds::sources::spawn_reconcileur(&state);

    let app = build_router(state, &static_dir, montage).unwrap_or_else(|e| {
        tracing::error!("VNL-APP-SES-109: assemblage du routeur refusé: {e}");
        std::process::exit(1);
    });

    let listener = tokio::net::TcpListener::bind(listen_addr)
        .await
        .unwrap_or_else(|e| {
            tracing::error!("VNL-NET-001: failed to bind {}: {}", listen_addr, e);
            std::process::exit(1);
        });
    tracing::info!("listening on {}", listen_addr);
    axum::serve(listener, app).await.unwrap_or_else(|e| {
        tracing::error!("VNL-NET-002: server error: {}", e);
        std::process::exit(1);
    });
}

/// Assemblage COMPLET du routeur racine (`main.sdd`, Scenario
/// `routeur_de_production_assemble_sans_panique`) : extrait de `main` pour être testé tel
/// qu'en production. Un conflit de chemins entre sous-routeurs fait paniquer axum au montage.
/// Le seul `Err` possible ici est le refus de montage des sessions lymaille — sans hôte,
/// aucune route de conversation n'est servie (`sessions/mod.sdd`, `VNL-APP-SES-109`) ; l'état
/// de l'app fournit toujours son hôte (`sessions::lymaille_shared_host`), le chemin `None`
/// est l'oracle du refus, verrouillé par le test `montage_refuse_sans_hote`.
fn build_router(
    state: AppState,
    static_dir: &str,
    montage: Arc<embedding::Montage>,
) -> Result<Router, AppError> {
    let hote: miryad_core::lymaille::SharedHost = sessions::lymaille_shared_host(&state);
    // L'état est fourni aux dépendances d'assemblage : le module d'hôte `domain`
    // (`./domain_module.sdd`) ne se monte que sur ce chemin de production. Le service
    // d'embedding du montage voyage jusqu'aux dépendances d'assemblage (`Must`
    // « Recherche » de `embedding.sdd`) ; `None` sans `pgvector` — comportement inchangé.
    let lymaille = sessions::lymaille_router(
        Some(hote),
        state.auth.db.clone(),
        Some(state.clone()),
        montage.service.clone(),
    )?;
    // Flux de veille (`feeds/mod.sdd`, lot 18) : les routes d'abonnement de la crate sous
    // `/api/v1/feeds`, montées SEULEMENT si le service est posé (moteur configuré au
    // démarrage) — sinon aucune route de flux (`VNL-APP-FDS-002` : flux éteints, démarrage
    // intact). Chemins complets portés par la crate, mergés à la racine comme `me_router`.
    let feeds: Router<AppState> = state
        .feeds
        .clone()
        .map_or_else(Router::new, feeds::feeds_router);
    // Routes de tableaux de miryad-core (`../dashboards/host.sdd`) : chemins COMPLETS
    // `/api/v1/dashboards/resolve` et `/api/v1/dashboards/widgets/run` montés À LA RACINE,
    // comme les routes lymaille ci-dessus — les segments littéraux priment sur le nest `/api`
    // (jurisprudence matchit, `main.sdd`). Le crochet vérifie que les projets et sandboxes
    // nommés appartiennent à l'appelant ; le service de widgets est celui de l'app
    // (`state.widgets`) — sa propre résolution d'écran n'est jamais consultée : le crochet rend
    // toujours un contexte (`WidgetService::execute_in`).
    let hote_tableaux: Arc<dyn miryad_core::dashboards::DashboardRouteHost> = Arc::new(
        dashboards::host::VnlDashboardHost::new(state.auth.db.clone()),
    );
    Ok(Router::new()
        .route("/health", get(health))
        .merge(miryad_core::auth::auth_router())
        .merge(resources_router())
        .merge(miryad_core::rest::me::me_router::<AppState>())
        // Notifications de miryad-core (`notifications.sdd`, lot 14) — chemins complets
        // `/api/v1/notifications/…` portés par la crate, mergés à la racine comme `me_router`.
        .merge(notifications::notifications_router())
        .merge(feeds)
        .merge(swagger_ui_router::<AppState>(openapi_spec()))
        .merge(mcp_config_router())
        .merge(mcp_domain::mcp_domain_router())
        // Routes de conversation miryad-core (chemins COMPLETS `/api/v1/lymaille/…`, préfixe
        // figé par la crate) mergées À LA RACINE et déclarées AVANT le `nest` `/api/v1` :
        // les segments littéraux priment sur le wildcard du nest (jurisprudence matchit,
        // `main.sdd`, `sessions/mod.sdd`) — hors de ce préfixe, AUCUNE route de conversation.
        .merge(lymaille)
        // Modèle d'embedding (`embedding.sdd`) : chemins COMPLETS
        // `/api/v1/admin/embedding` montés À LA RACINE, comme les routes lymaille ci-dessus —
        // les segments littéraux priment sur le nest `/api` (jurisprudence matchit,
        // `main.sdd`). Le montage (extension + service) voyage dans les extensions de la
        // requête ; l'état du routeur reste `AppState`.
        .merge(embedding::router(montage))
        // Tableaux de miryad-core (`../dashboards/host.sdd`) : résolution et exécution d'un
        // widget scripté, montées À LA RACINE comme les routes ci-dessus.
        .merge(miryad_core::dashboards::dashboard_routes::<AppState>(
            Arc::clone(&hote_tableaux),
        ))
        .merge(
            miryad_core::dashboards::dashboard_widget_routes::<AppState>(
                hote_tableaux,
                state.widgets.service_for(String::new()),
            ),
        )
        .nest("/api", api::api_router())
        .route(
            "/api/ws/sandbox-state",
            get(ws::sandbox_state::ws_sandbox_state_handler),
        )
        // Jetons personnels des fournisseurs (`user_secrets.sdd`, tâche 0.1.1) : chemins
        // complets `/api/me/secrets…` montés À LA RACINE, comme la route ws ci-dessus —
        // les segments littéraux priment sur le nest `/api` (jurisprudence matchit,
        // `main.sdd`).
        .merge(user_secrets::router())
        // Estampille d'activité (`main.sdd`, scénario `metriques_hors_du_port_utilisateur`) :
        // sur TOUTES les routes du routeur utilisateur, une requête authentifiée avance sa
        // ligne `vanyline_user_activity` ; une requête non authentifiée passe telle quelle
        // (la route décide de son 401).
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            touch_activite,
        ))
        .with_state(state)
        // Fichiers statiques de la SPA (`main.sdd`, Scenario
        // « l'interface n'est pas servie d'un cache périmé ») : la couche
        // `spa_cache_control` ne porte QUE sur ce service de fallback — les routes
        // `/api` sont matchées avant et ne sont jamais concernées. Sous `/assets/`, un
        // fichier absent est un 404 : jamais de repli sur `index.html` (un chunk disparu
        // après une mise à jour ne doit pas mettre du HTML en cache sous l'URL d'un
        // script) — d'où le service imbriqué, MATCHÉ avant le fallback.
        .fallback_service(
            Router::new()
                .nest_service("/assets", ServeDir::new(format!("{static_dir}/assets")))
                .fallback_service(
                    ServeDir::new(static_dir)
                        .fallback(ServeFile::new(format!("{static_dir}/index.html"))),
                )
                .layer(axum::middleware::from_fn(spa_cache_control)),
        ))
}

/// Directives `Cache-Control` des fichiers statiques (`main.sdd`, Scenario
/// « l'interface n'est pas servie d'un cache périmé ») : `index.html` — et toute route de
/// la SPA qui y tombe — est revalidé à chaque chargement (`no-cache`) ; les fichiers sous
/// `/assets/`, nommés par empreinte, sont immuables un an (`public,
/// max-age=31536000, immutable`). La couche ne porte QUE sur le service de fallback de la
/// SPA : `/api` n'est jamais concerné. Une réponse NON servie (404 d'un chunk absent, par
/// exemple) ne porte AUCUNE directive : du HTML ou une erreur ne doit jamais être marqué
/// immuable sous l'URL d'un script. Un 304 `NOT_MODIFIED` (revalidation conditionnelle
/// `If-Modified-Since`) RÉPÈTE la directive qui aurait accompagné le 200 (RFC 9110
/// §15.4.5) : un 304 muet ferait oublier au navigateur ses directives de cache.
async fn spa_cache_control(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let directive = if request.uri().path().starts_with("/assets/") {
        axum::http::header::HeaderValue::from_static("public, max-age=31536000, immutable")
    } else {
        axum::http::header::HeaderValue::from_static("no-cache")
    };
    let mut response = next.run(request).await;
    let statut = response.status();
    if statut.is_success() || statut == axum::http::StatusCode::NOT_MODIFIED {
        response
            .headers_mut()
            .insert(axum::http::header::CACHE_CONTROL, directive);
    }
    response
}

/// Estampille d'activité (`main.sdd`, scénarios `metriques_hors_du_port_utilisateur` et
/// `activite_par_jeton`, `../db/entities/user_activity.sdd`) : pour chaque requête
/// AUTHENTIFIÉE, avance la ligne `vanyline_user_activity` du sujet — au plus une écriture
/// par utilisateur et par heure (`Must` de l'entité). Une écriture en échec est journalisée
/// et ne fait JAMAIS échouer la requête (`Scenario`). L'extraction de l'identité est DUALE
/// (`AuthPrincipal` de miryad-core, comme les routes qui l'acceptent) : cookie de session
/// OU jeton API (`Authorization: Bearer`) ; sans identité, la requête passe sans estampille.
async fn touch_activite(
    axum::extract::State(state): axum::extract::State<AppState>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::extract::FromRequestParts;
    // `http::Request` n'expose pas ses parties en mutable : on les sépare, on extrait
    // l'identité, puis on recompose la requête telle quelle pour `next`.
    let (mut parts, body) = request.into_parts();
    if let Ok(principal) =
        miryad_core::auth::AuthPrincipal::from_request_parts(&mut parts, &state).await
    {
        let db = state.auth.db.clone();
        if let Err(erreur) =
            db::entities::user_activity::touch(&db, &principal.subject, chrono::Utc::now()).await
        {
            // Jamais la requête à cause de la métrique d'activité (`Scenario`).
            tracing::debug!(error = %erreur, "user activity not recorded");
        }
    }
    next.run(axum::extract::Request::from_parts(parts, body))
        .await
}

/// Les ressources CRUD `resource_router` de miryad-core, montées en chemins complets
/// `/api/v1/{resource}` (`main.sdd`, Exposes : ordre de merge — les onze définitions
/// lymaille de miryad-core (`lymaille_context_types` depuis miryad-core 0.11.0) puis
/// `app-settings`, `dashboards`, `artifacts`, `screen-toolsets`, `project-contexts`,
/// `project-subagents` et `workflow_triggers`, depuis le retrait C3 des six entités de
/// config maison).
fn resources_router() -> Router<AppState> {
    use miryad_core::lymaille::definitions;
    Router::new()
        .merge(resource_router::<definitions::agent::Entity, AppState>())
        .merge(resource_router::<definitions::toolset::Entity, AppState>())
        .merge(resource_router::<definitions::profile::Entity, AppState>())
        .merge(resource_router::<definitions::provider::Entity, AppState>())
        .merge(resource_router::<
            definitions::private_agent::Entity,
            AppState,
        >())
        .merge(resource_router::<
            definitions::private_toolset::Entity,
            AppState,
        >())
        .merge(resource_router::<definitions::context_type::Entity, AppState>())
        .merge(resource_router::<
            definitions::catalog_context::Entity,
            AppState,
        >())
        .merge(resource_router::<definitions::user_context::Entity, AppState>())
        // Type de contexte privé (miryad-core 0.11.0, tâche `main.sdd`) — monté « comme
        // `screen-toolsets` » : REST, OpenAPI et registre MCP de configuration.
        .merge(resource_router::<
            definitions::private_context_type::Entity,
            AppState,
        >())
        .merge(resource_router::<definitions::mcp_server::Entity, AppState>())
        .merge(resource_router::<
            db::entities::app_settings::Entity,
            AppState,
        >())
        .merge(resource_router::<
            miryad_core::dashboards::entity::Entity,
            AppState,
        >())
        .merge(resource_router::<db::entities::artifacts::Entity, AppState>())
        // Toolsets personnels par écran (`../db/entities/screen_toolsets.sdd`) — monté « comme
        // `app-settings` » : REST, OpenAPI et registre MCP de configuration ; jamais dans le
        // registre de ressources des sessions (`Must not` de la spec).
        .merge(resource_router::<
            db::entities::screen_toolsets::Entity,
            AppState,
        >())
        // Contexte attribué à l'un des projets de l'utilisateur
        // (`../db/entities/project_contexts.sdd`) et sous-agents disponibles d'un projet
        // (`../db/entities/project_subagents.sdd`) — montés « comme `screen-toolsets` » :
        // REST, OpenAPI et registre MCP de configuration (`main.sdd`, Tasks).
        .merge(resource_router::<
            db::entities::project_contexts::Entity,
            AppState,
        >())
        .merge(resource_router::<
            db::entities::project_subagents::Entity,
            AppState,
        >())
        // Groupes de projets personnels de l'utilisateur
        // (`../db/entities/project_groups.sdd`) — monté « comme `project-subagents` » et
        // OUVERT aux agents : registre de ressources des sessions (`sessions/mod.rs`) et
        // registre MCP de configuration (`mcp_config_router`) — `project_groups.sdd`
        // `Exposes`, tâche 0.2.0.
        .merge(resource_router::<
            db::entities::project_groups::Entity,
            AppState,
        >())
        // Déclencheurs de workflow (miryad-core 0.7.0 / #145, `dsd/app/workflows.md#DEC-5`) :
        // ressource `workflow_triggers` de la crate (liaisons `schedule`/`event` vers une
        // définition du même propriétaire, `AccessPolicy::OwnerOnly` des deux côtés).
        .merge(resource_router::<
            miryad_core::triggers::entity::Entity,
            AppState,
        >())
}

/// `POST /mcp` : CRUD de la configuration (les DIX-HUIT entités de configuration) par le
/// serveur MCP générique de miryad-core, avec l'identité de l'appelant (`main.sdd`) : les
/// onze définitions lymaille (`lymaille_context_types` depuis miryad-core 0.11.0),
/// `app-settings`, `dashboards`, `screen-toolsets`
/// (`../db/entities/screen_toolsets.sdd`, monté « comme `app-settings` »),
/// `project-contexts` / `project-subagents`
/// (`../db/entities/project_contexts.sdd`, `../db/entities/project_subagents.sdd`),
/// `project-groups` (`../db/entities/project_groups.sdd`, tâche 0.2.0) et
/// `workflow_triggers` (miryad-core 0.7.0 / #145) ; `artifacts`
/// jamais ici — REST + `OpenAPI` seuls.
pub(crate) fn mcp_config_router() -> Router<AppState> {
    use miryad_core::lymaille::definitions;
    use miryad_core::mcp::{McpToolRegistry, OutputFormat, mcp_router};
    let mut registry = McpToolRegistry::new(OutputFormat::Json);
    registry
        .register::<definitions::agent::Entity>()
        .register::<definitions::toolset::Entity>()
        .register::<definitions::profile::Entity>()
        .register::<definitions::provider::Entity>()
        .register::<definitions::private_agent::Entity>()
        .register::<definitions::private_toolset::Entity>()
        .register::<definitions::context_type::Entity>()
        .register::<definitions::catalog_context::Entity>()
        .register::<definitions::user_context::Entity>()
        // Type de contexte privé (miryad-core 0.11.0, tâche `main.sdd`) — dixième entité
        // de configuration du registre.
        .register::<definitions::private_context_type::Entity>()
        .register::<definitions::mcp_server::Entity>()
        .register::<db::entities::app_settings::Entity>()
        .register::<miryad_core::dashboards::entity::Entity>()
        .register::<db::entities::screen_toolsets::Entity>()
        // Contexte attribué à un projet et sous-agents disponibles d'un projet
        // (`../db/entities/project_contexts.sdd`, `../db/entities/project_subagents.sdd`) :
        // quinzième et seizième entités de configuration du registre.
        .register::<db::entities::project_contexts::Entity>()
        .register::<db::entities::project_subagents::Entity>()
        // Déclencheurs de workflow (miryad-core 0.7.0 / #145, `dsd/app/workflows.md#DEC-5`) :
        // dix-septième entité de configuration du registre.
        .register::<miryad_core::triggers::entity::Entity>()
        // Groupes de projets personnels de l'utilisateur
        // (`../db/entities/project_groups.sdd`, tâche 0.2.0 — l'agent d'accueil range les
        // projets) : dix-huitième entité de configuration du registre.
        .register::<db::entities::project_groups::Entity>();
    // Outils MCP des notifications (`notifications.sdd`, lot 14) — mêmes opérations que le
    // REST de la crate, avec l'identité de l'appelant ; aucune création (`FR-7`).
    notifications::enregistrer_outils_mcp(&mut registry);
    mcp_router(registry)
}

async fn health() -> &'static str {
    "ok"
}

/// Document `OpenAPI` combiné — fusion par `OpenApi::merge` de DIX-SEPT fragments
/// `resource_openapi` dans l'ordre d'Exposes (onze lymaille, puis `app-settings`,
/// `dashboards`, `artifacts`, `screen-toolsets`, `project-contexts` et `project-subagents`),
/// `info` renseigné une seule fois sur le document final (les fragments n'en portent pas).
/// Sert `GET /api/swagger-ui` (feature Cargo `swagger-ui` de miryad-core) et
/// `/api/openapi.json`.
fn openapi_spec() -> utoipa::openapi::OpenApi {
    use miryad_core::lymaille::definitions as d;

    let mut spec = resource_openapi::<d::agent::Entity>();
    spec.merge(resource_openapi::<d::toolset::Entity>());
    spec.merge(resource_openapi::<d::profile::Entity>());
    spec.merge(resource_openapi::<d::provider::Entity>());
    spec.merge(resource_openapi::<d::private_agent::Entity>());
    spec.merge(resource_openapi::<d::private_toolset::Entity>());
    spec.merge(resource_openapi::<d::context_type::Entity>());
    spec.merge(resource_openapi::<d::catalog_context::Entity>());
    spec.merge(resource_openapi::<d::user_context::Entity>());
    spec.merge(resource_openapi::<d::private_context_type::Entity>());
    spec.merge(resource_openapi::<d::mcp_server::Entity>());
    spec.merge(resource_openapi::<db::entities::app_settings::Entity>());
    spec.merge(resource_openapi::<miryad_core::dashboards::entity::Entity>());
    spec.merge(resource_openapi::<db::entities::artifacts::Entity>());
    spec.merge(resource_openapi::<db::entities::screen_toolsets::Entity>());
    spec.merge(resource_openapi::<db::entities::project_contexts::Entity>());
    spec.merge(resource_openapi::<db::entities::project_subagents::Entity>());
    spec.info = utoipa::openapi::Info::new("vanyline", env!("CARGO_PKG_VERSION"));
    spec
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writer de capture pour le journal du test (patron `feeds/mod.rs`).
    #[derive(Clone)]
    struct CaptureJournal(Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for CaptureJournal {
        fn write(&mut self, octets: &[u8]) -> std::io::Result<usize> {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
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

    /// Scenario: `les avertissements des bibliothèques sortent` (`main.sdd`) —
    /// Given aucune variable `RUST_LOG`, When le filtre par défaut est construit,
    /// Then un `warn` de `miryad_core` passe, un `info` de `miryad_core` est écarté,
    /// un `debug` de `vanyline_app` passe.
    #[test]
    fn filtre_par_defaut_laisse_sortir_les_avertissements_des_bibliotheques() {
        use tracing_subscriber::prelude::__tracing_subscriber_SubscriberExt as _;

        let journal: Arc<std::sync::Mutex<Vec<u8>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
        let subscriber = tracing_subscriber::registry()
            .with(filtre_par_defaut())
            .with(
                tracing_subscriber::fmt::layer()
                    .with_ansi(false)
                    .with_writer(CaptureJournal(Arc::clone(&journal))),
            );
        tracing::subscriber::with_default(subscriber, || {
            tracing::warn!(target: "miryad_core", "avertissement-bibliotheque");
            tracing::info!(target: "miryad_core", "information-bibliotheque");
            tracing::debug!(target: "vanyline_app", "debug-applicatif");
        });
        let texte = String::from_utf8(
            journal
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone(),
        )
        .expect("journal en UTF-8");
        assert!(
            texte.contains("avertissement-bibliotheque"),
            "un warn de miryad_core doit passer le filtre par défaut : {texte}"
        );
        assert!(
            !texte.contains("information-bibliotheque"),
            "un info de miryad_core doit être écarté par le filtre par défaut : {texte}"
        );
        assert!(
            texte.contains("debug-applicatif"),
            "un debug de vanyline_app doit passer le filtre par défaut : {texte}"
        );
    }

    /// Scenario: `openapi_spec fusionne quatorze ressources avec un seul schéma de sécurité`
    /// (`main.sdd`, nom historique « douze » — treize ressources depuis la passe artefacts,
    /// quatorze depuis la passe toolsets personnels : `screen-toolsets` rejoint l'union,
    /// montage `../db/entities/screen_toolsets.sdd`). Redimensionné « quatorze »→« seize » le
    /// 2026-12-28 (`project-contexts` et `project-subagents` rejoignent l'union —
    /// `../db/entities/project_contexts.sdd`, `../db/entities/project_subagents.sdd`), puis
    /// « seize »→« dix-sept » pour `lymaille_context_types` (miryad-core 0.11.0,
    /// `main.sdd` Tasks — `main.sdd` doit être alignée par spec-dd).
    #[test]
    fn openapi_spec_exposes_all_seventeen_resources_without_duplicate_security_scheme() {
        let spec = openapi_spec();

        assert_chemins_dix_sept_ressources_exposes(&spec);
        assert_chemins_retires_c3_absents(&spec);

        assert_eq!(spec.info.title, "vanyline");
        assert_eq!(spec.info.version, env!("CARGO_PKG_VERSION"));

        assert_schemas_union_des_dix_sept_fragments(&spec);
        assert_scheme_securite_deduplique_unique(&spec);
    }

    /// Aide du test ci-dessus — les dix-sept ressources de l'union exposent leurs chemins
    /// collection ET item (`main.sdd`, Exposes : ordre de merge).
    fn assert_chemins_dix_sept_ressources_exposes(spec: &utoipa::openapi::OpenApi) {
        for resource in [
            "lymaille_catalog_agents",
            "lymaille_catalog_toolsets",
            "lymaille_profiles",
            "lymaille_providers",
            "lymaille_agents",
            "lymaille_toolsets",
            "lymaille_catalog_context_types",
            "lymaille_catalog_contexts",
            "lymaille_contexts",
            "lymaille_context_types",
            "lymaille_mcp_servers",
            "app-settings",
            "dashboards",
            "artifacts",
            "screen-toolsets",
            "project-contexts",
            "project-subagents",
        ] {
            assert!(
                spec.paths
                    .get_path_item(format!("/api/v1/{resource}"))
                    .is_some(),
                "missing collection path for {resource}"
            );
            assert!(
                spec.paths
                    .get_path_item(format!("/api/v1/{resource}/{{id}}"))
                    .is_some(),
                "missing item path for {resource}"
            );
        }
    }

    /// Aide du test ci-dessus — Retrait C3 du chantier lymaille : aucun chemin nu de la
    /// config maison ne subsiste.
    fn assert_chemins_retires_c3_absents(spec: &utoipa::openapi::OpenApi) {
        for withdrawn in [
            "llm-providers",
            "mcp-servers",
            "model-profiles",
            "toolsets",
            "skills",
            "agents",
        ] {
            assert!(
                spec.paths
                    .get_path_item(format!("/api/v1/{withdrawn}"))
                    .is_none(),
                "le chemin {withdrawn} retiré en C3 ne doit plus apparaître"
            );
            assert!(
                spec.paths
                    .get_path_item(format!("/api/v1/{withdrawn}/{{id}}"))
                    .is_none(),
                "le chemin item {withdrawn}/{{id}} retiré en C3 ne doit plus apparaître"
            );
        }
    }

    /// Aide du test ci-dessus — And du Scenario : les `schemas` du document sont l'union
    /// des fragments `resource_openapi` des dix-sept entités (lymaille comme app).
    fn assert_schemas_union_des_dix_sept_fragments(spec: &utoipa::openapi::OpenApi) {
        let mut expected_schemas: Vec<String> = Vec::new();
        macro_rules! collect {
            ($($entity:ty),+ $(,)?) => {$(
                expected_schemas.extend(
                    resource_openapi::<$entity>()
                        .components
                        .iter()
                        .flat_map(|components| components.schemas.keys().cloned()),
                );
            )+};
        }
        {
            use miryad_core::lymaille::definitions as d;
            collect!(
                d::agent::Entity,
                d::toolset::Entity,
                d::profile::Entity,
                d::provider::Entity,
                d::private_agent::Entity,
                d::private_toolset::Entity,
                d::context_type::Entity,
                d::catalog_context::Entity,
                d::user_context::Entity,
                d::private_context_type::Entity,
                d::mcp_server::Entity,
                db::entities::app_settings::Entity,
                miryad_core::dashboards::entity::Entity,
                db::entities::artifacts::Entity,
                db::entities::screen_toolsets::Entity,
                db::entities::project_contexts::Entity,
                db::entities::project_subagents::Entity,
            );
        }
        let mut doc_schemas: Vec<String> = spec
            .components
            .iter()
            .flat_map(|components| components.schemas.keys().cloned())
            .collect();
        doc_schemas.sort_unstable();
        expected_schemas.sort_unstable();
        expected_schemas.dedup();
        assert_eq!(doc_schemas, expected_schemas);
        // miryad-core 0.5.0 : les `Model` des ressources ne se télescopent plus sous un nom
        // unique — chaque schéma porte son nom propre (AgentModel, ToolsetModel, …), déjà
        // couverts par l'union ci-dessus. (main.sdd, montée 0.5.0.)
    }

    /// Aide du test ci-dessus — `OpenApi::merge` dédoublonne `security_schemes`/`security`
    /// par nom/égalité : les dix-sept fragments déclarent le même schéma Bearer, il ne doit
    /// apparaître qu'une fois.
    fn assert_scheme_securite_deduplique_unique(spec: &utoipa::openapi::OpenApi) {
        let components = spec.components.as_ref().expect("components present");
        assert_eq!(
            components.security_schemes.len(),
            1,
            "expected a single deduplicated security scheme, got {:?}",
            components.security_schemes.keys().collect::<Vec<_>>()
        );
        assert_eq!(
            spec.security
                .as_ref()
                .expect("global security present")
                .len(),
            1
        );
    }

    /// Scenario: `invisible d'autrui` (`../db/entities/artifacts.sdd`) — Bob liste ou lit
    /// l'artefact d'Ana sur le montage REST `resources_router` : sa liste est vide (rien de
    /// l'artefact d'Ana) et la lecture par identifiant est un 404 — `AccessPolicy::OwnerOnly`
    /// du `resource_router` de miryad-core.
    #[tokio::test]
    async fn artifacts_invisibles_d_autrui_sur_le_montage_rest() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use sea_orm::{ActiveValue::NotSet, EntityTrait, Set};
        use tower::ServiceExt;

        let db = crate::db::test_support::real_db().await;
        let ana = miryad_core::users::resolve_user(&db, "sub-ana", None)
            .await
            .expect("compte d'Ana créé");
        let projet = crate::db::entities::projects::Entity::insert(
            crate::db::entities::projects::ActiveModel {
                id: NotSet,
                owner_id: Set(ana.id),
                name: Set("web".to_string()),
                missing_since: NotSet,
                created_at: NotSet,
            },
        )
        .exec(&db)
        .await
        .expect("projet d'Ana posé")
        .last_insert_id;
        let maintenant = chrono::Utc::now();
        crate::db::entities::artifacts::Entity::insert(
            crate::db::entities::artifacts::ActiveModel {
                id: NotSet,
                owner_id: Set(ana.id),
                project_id: Set(projet),
                group: Set("plan".to_string()),
                title: Set("Maquette".to_string()),
                format: Set("html".to_string()),
                html: Set("<p>x</p>".to_string()),
                created_at: Set(maintenant),
                updated_at: Set(maintenant),
            },
        )
        .exec(&db)
        .await
        .expect("artefact d'Ana posé");
        miryad_core::users::resolve_user(&db, "sub-bob", None)
            .await
            .expect("compte de Bob créé");

        // `AppState` complet sur la base semée — même forme que `test_state`, mais sur LE
        // `db` des fixtures (le montage `resources_router` est typé `Router<AppState>`).
        let state = state_sur(db.clone());
        let token = miryad_core::auth::issue_token(
            &state.auth.db,
            "sub-bob",
            "test",
            None,
            crate::auth::test_support::TEST_TOKEN_PEPPER,
        )
        .await
        .expect("jeton de Bob émis")
        .token;
        let app = resources_router().with_state(state);

        // Bob liste : l'artefact d'Ana lui est invisible — page vide.
        let liste = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/artifacts")
                    .header("Authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur ne échoue pas");
        assert_eq!(liste.status(), StatusCode::OK, "la liste de Bob répond");
        let corps: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(liste.into_body(), 1_048_576)
                .await
                .expect("corps lu"),
        )
        .expect("JSON valide");
        assert_eq!(
            corps["items"].as_array().map(Vec::len),
            Some(0),
            "la liste de Bob est vide : {corps}"
        );
        assert_eq!(corps["total_items"], serde_json::json!(0));

        // Bob lit l'artefact d'Ana par son identifiant : 404, sans distinction.
        let artefact = crate::db::entities::artifacts::Entity::find()
            .one(&db)
            .await
            .expect("relecture réussit")
            .expect("l'artefact d'Ana existe");
        let lecture = app
            .oneshot(
                Request::builder()
                    .uri(format!("/api/v1/artifacts/{}", artefact.id))
                    .header("Authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur ne échoue pas");
        assert_eq!(lecture.status(), StatusCode::NOT_FOUND);
    }

    /// Contrat (`../db/entities/artifacts.sdd`) : `format` vaut `html` quand il n'est pas
    /// fourni — l'API REST existante (`POST /api/v1/artifacts` sans la clé `format`) crée un
    /// artefact `format = html`, contenu stocké tel quel.
    #[tokio::test]
    async fn format_de_faut_html_sur_le_montage_rest() {
        use axum::body::Body;
        use axum::http::Request;
        use sea_orm::{ActiveValue::NotSet, EntityTrait, Set};
        use tower::ServiceExt;

        let db = crate::db::test_support::real_db().await;
        let ana = miryad_core::users::resolve_user(&db, "sub-ana", None)
            .await
            .expect("compte d'Ana créé");
        let projet = crate::db::entities::projects::Entity::insert(
            crate::db::entities::projects::ActiveModel {
                id: NotSet,
                owner_id: Set(ana.id),
                name: Set("web".to_string()),
                missing_since: NotSet,
                created_at: NotSet,
            },
        )
        .exec(&db)
        .await
        .expect("projet d'Ana posé")
        .last_insert_id;

        let state = state_sur(db.clone());
        let token = miryad_core::auth::issue_token(
            &state.auth.db,
            "sub-ana",
            "test",
            None,
            crate::auth::test_support::TEST_TOKEN_PEPPER,
        )
        .await
        .expect("jeton d'Ana émis")
        .token;
        let app = resources_router().with_state(state);

        // POST sans la clé `format` — payload d'un client qui ne la connaît pas. Les
        // horodatages font partie du contrat `Json<Model>` existant (champs sans
        // `#[serde(default)]`) ; le hook les re-pose de toute façon.
        let corps = serde_json::json!({
            "project_id": projet,
            "group": "plan",
            "title": "Maquette",
            "html": "<p>x</p>",
            "created_at": "2026-12-29T00:00:00Z",
            "updated_at": "2026-12-29T00:00:00Z",
        })
        .to_string();
        let creation = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/artifacts")
                    .header("Authorization", format!("Bearer {token}"))
                    .header("Content-Type", "application/json")
                    .body(Body::from(corps))
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur ne échoue pas");
        assert!(
            creation.status().is_success(),
            "la création sans format réussit, got {}",
            creation.status()
        );
        let rendu: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(creation.into_body(), 1_048_576)
                .await
                .expect("corps lu"),
        )
        .expect("JSON valide");
        assert_eq!(
            rendu["format"],
            serde_json::json!("html"),
            "l'artefact créé est html : {rendu}"
        );

        // La ligne : `format = html`, contenu stocké tel quel.
        let id = rendu["id"].as_i64().expect("id rendu");
        let ligne = crate::db::entities::artifacts::Entity::find_by_id(
            i32::try_from(id).expect("l'identifiant tient dans un i32"),
        )
        .one(&db)
        .await
        .expect("relecture réussit")
        .expect("l'artefact existe");
        assert_eq!(ligne.format, "html", "format persisté");
        assert_eq!(ligne.html, "<p>x</p>", "contenu stocké tel quel");
    }

    /// Fixture (`../db/entities/artifacts.sdd`) — pose un artefact directement (hors hook)
    /// et rend son identifiant.
    async fn poser_artefact(
        db: &sea_orm::DatabaseConnection,
        owner: i32,
        projet: i32,
        titre: &str,
        format: &str,
        contenu: &str,
    ) -> i32 {
        use sea_orm::{ActiveValue::NotSet, EntityTrait, Set};
        let maintenant = chrono::Utc::now();
        crate::db::entities::artifacts::Entity::insert(
            crate::db::entities::artifacts::ActiveModel {
                id: NotSet,
                owner_id: Set(owner),
                project_id: Set(projet),
                group: Set("plan".to_string()),
                title: Set(titre.to_string()),
                format: Set(format.to_string()),
                html: Set(contenu.to_string()),
                created_at: Set(maintenant),
                updated_at: Set(maintenant),
            },
        )
        .exec(db)
        .await
        .expect("artefact posé")
        .last_insert_id
    }

    /// Corps d'un PUT d'artefact sans la clé `format` (contrat d'avant alpha.6) : le `Model`
    /// complet hors `id`/`owner_id`/`format` (`#[serde(default)]` sur ces trois champs).
    fn corps_put_sans_format(projet: i32, titre: &str, contenu: &str) -> serde_json::Value {
        serde_json::json!({
            "project_id": projet,
            "group": "plan",
            "title": titre,
            "html": contenu,
            "created_at": "2026-12-29T00:00:00Z",
            "updated_at": "2026-12-29T00:00:00Z",
        })
    }

    /// PUT sur le montage REST (`/api/v1/artifacts/{id}`) ; rend la réponse.
    async fn put_artefact(
        app: axum::Router<()>,
        id: i32,
        token: &str,
        corps: serde_json::Value,
    ) -> axum::response::Response {
        use axum::body::Body;
        use axum::http::Request;
        use tower::ServiceExt;
        app.oneshot(
            Request::builder()
                .method("PUT")
                .uri(format!("/api/v1/artifacts/{id}"))
                .header("Authorization", format!("Bearer {token}"))
                .header("Content-Type", "application/json")
                .body(Body::from(corps.to_string()))
                .expect("requête valide"),
        )
        .await
        .expect("le routeur ne échoue pas")
    }

    /// PUT attendu réussi, puis relecture de la ligne : elle garde son format et porte le
    /// titre porté (`../db/entities/artifacts.sdd`, Scenario « mise à jour REST sans format »).
    async fn put_sans_format_puis_relever(
        db: &sea_orm::DatabaseConnection,
        app: axum::Router<()>,
        id: i32,
        token: &str,
        corps: serde_json::Value,
        format_attendu: &str,
        titre_attendu: &str,
    ) {
        use sea_orm::EntityTrait;
        let reponse = put_artefact(app, id, token, corps).await;
        assert!(
            reponse.status().is_success(),
            "PUT réussi, got {}",
            reponse.status()
        );
        let ligne = crate::db::entities::artifacts::Entity::find_by_id(id)
            .one(db)
            .await
            .expect("relecture réussit")
            .expect("ligne existe");
        assert_eq!(ligne.format, format_attendu, "la ligne garde son format");
        assert_eq!(ligne.title, titre_attendu, "le PUT s'applique");
    }

    /// Scenario: `mise à jour REST sans format` (`../db/entities/artifacts.sdd`) — un PUT
    /// sur le montage REST sans la clé `format` (contrat d'avant alpha.6), puis avec
    /// `format: ""`, laisse chaque ligne (`svg` puis `html`) avec son format : la chaîne
    /// vide du `#[serde(default)]` n'est jamais écrite. Le contenu reste revalidé selon
    /// le format conservé.
    #[tokio::test]
    async fn maj_rest_sans_format_sur_le_montage_rest() {
        use axum::http::StatusCode;
        use sea_orm::{ActiveValue::NotSet, EntityTrait, Set};

        let db = crate::db::test_support::real_db().await;
        let ana = miryad_core::users::resolve_user(&db, "sub-ana", None)
            .await
            .expect("compte d'Ana créé");
        let projet = crate::db::entities::projects::Entity::insert(
            crate::db::entities::projects::ActiveModel {
                id: NotSet,
                owner_id: Set(ana.id),
                name: Set("web".to_string()),
                missing_since: NotSet,
                created_at: NotSet,
            },
        )
        .exec(&db)
        .await
        .expect("projet d'Ana posé")
        .last_insert_id;
        let id_svg = poser_artefact(&db, ana.id, projet, "Dessin", "svg", "<svg></svg>").await;
        let id_html = poser_artefact(&db, ana.id, projet, "Page", "html", "<p>x</p>").await;

        let state = state_sur(db.clone());
        let token = miryad_core::auth::issue_token(
            &state.auth.db,
            "sub-ana",
            "test",
            None,
            crate::auth::test_support::TEST_TOKEN_PEPPER,
        )
        .await
        .expect("jeton d'Ana émis")
        .token;
        let app = resources_router().with_state(state);

        // Ligne `svg` — PUT sans la clé `format` : la ligne garde `svg`, le PUT s'applique.
        put_sans_format_puis_relever(
            &db,
            app.clone(),
            id_svg,
            &token,
            corps_put_sans_format(projet, "Dessin v2", "<svg></svg>"),
            "svg",
            "Dessin v2",
        )
        .await;

        // Puis avec `format: ""` — la ligne garde toujours `svg`.
        let mut avec_vide = corps_put_sans_format(projet, "Dessin v3", "<svg></svg>");
        avec_vide["format"] = serde_json::json!("");
        put_sans_format_puis_relever(
            &db,
            app.clone(),
            id_svg,
            &token,
            avec_vide,
            "svg",
            "Dessin v3",
        )
        .await;

        // Le contenu reste revalidé selon le format conservé : un contenu `<p>` porté sur
        // la ligne `svg` (sans la clé `format`) est refusé `VNL-ART-006`.
        let reponse = put_artefact(
            app.clone(),
            id_svg,
            &token,
            corps_put_sans_format(projet, "Dessin v4", "<p>x</p>"),
        )
        .await;
        assert_eq!(
            reponse.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "contenu non-svg sur la ligne svg refusé"
        );
        let rendu: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(reponse.into_body(), 65_536)
                .await
                .expect("corps lu"),
        )
        .expect("JSON valide");
        assert_eq!(
            rendu["code"],
            serde_json::json!("VNL-ART-006"),
            "le refus porte VNL-ART-006 : {rendu}"
        );

        // Ligne `html` — PUT sans la clé `format`, puis avec `format: ""` : la ligne
        // garde `html`.
        put_sans_format_puis_relever(
            &db,
            app.clone(),
            id_html,
            &token,
            corps_put_sans_format(projet, "Page v2", "<p>y</p>"),
            "html",
            "Page v2",
        )
        .await;
        let mut avec_vide = corps_put_sans_format(projet, "Page v3", "<p>y</p>");
        avec_vide["format"] = serde_json::json!("");
        put_sans_format_puis_relever(
            &db,
            app.clone(),
            id_html,
            &token,
            avec_vide,
            "html",
            "Page v3",
        )
        .await;
    }

    /// Scenario: `sa préférence seulement` (`../db/entities/screen_toolsets.sdd`) — Bob ne
    /// voit pas la préférence d'Ana sur le montage REST `resources_router` : liste vide,
    /// lecture et mise à jour par identifiant refusées (404, sans distinction) —
    /// `AccessPolicy::OwnerOnly` en lecture ET en écriture du `resource_router` de
    /// miryad-core (« un administrateur n'écrit pas les outils d'un autre », `Must`).
    #[tokio::test]
    async fn screen_toolsets_invisibles_d_autrui_sur_le_montage_rest() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use sea_orm::{ActiveValue::NotSet, EntityTrait, Set};
        use tower::ServiceExt;

        let db = crate::db::test_support::real_db().await;
        let ana = miryad_core::users::resolve_user(&db, "sub-ana", None)
            .await
            .expect("compte d'Ana créé");
        crate::db::entities::screen_toolsets::Entity::insert(
            crate::db::entities::screen_toolsets::ActiveModel {
                id: NotSet,
                owner_id: Set(ana.id),
                screen: Set("sandbox".to_string()),
                toolsets: Set(serde_json::json!(["mes_outils"])),
            },
        )
        .exec(&db)
        .await
        .expect("préférence d'Ana posée");
        miryad_core::users::resolve_user(&db, "sub-bob", None)
            .await
            .expect("compte de Bob créé");

        let state = state_sur(db.clone());
        let token = miryad_core::auth::issue_token(
            &state.auth.db,
            "sub-bob",
            "test",
            None,
            crate::auth::test_support::TEST_TOKEN_PEPPER,
        )
        .await
        .expect("jeton de Bob émis")
        .token;
        let app = resources_router().with_state(state);

        // Bob liste : la préférence d'Ana lui est invisible — page vide.
        let liste = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/screen-toolsets")
                    .header("Authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur ne échoue pas");
        assert_eq!(liste.status(), StatusCode::OK, "la liste de Bob répond");
        let corps: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(liste.into_body(), 1_048_576)
                .await
                .expect("corps lu"),
        )
        .expect("JSON valide");
        assert_eq!(
            corps["items"].as_array().map(Vec::len),
            Some(0),
            "la liste de Bob est vide : {corps}"
        );

        // Bob lit puis modifie la préférence d'Ana par son identifiant : 404, sans
        // distinction — l'écriture chez autrui est refusée.
        let preference = crate::db::entities::screen_toolsets::Entity::find()
            .one(&db)
            .await
            .expect("relecture réussit")
            .expect("la préférence d'Ana existe");
        for methode in ["GET", "PUT"] {
            let requete = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(methode)
                        .uri(format!("/api/v1/screen-toolsets/{}", preference.id))
                        .header("Authorization", format!("Bearer {token}"))
                        .header("Content-Type", "application/json")
                        .body(Body::from(
                            serde_json::json!({"screen": "sandbox", "toolsets": ["tout-pour-moi"]})
                                .to_string(),
                        ))
                        .expect("requête valide"),
                )
                .await
                .expect("le routeur ne échoue pas");
            assert_eq!(
                requete.status(),
                StatusCode::NOT_FOUND,
                "{methode} sur la préférence d'Ana doit répondre 404"
            );
        }
    }

    /// Scenario dérivé du `Exposes` (`../db/entities/project_contexts.sdd` — « Lecture et
    /// écriture `OwnerOnly` ») : Bob liste ou lit le contexte d'Ana sur le montage REST
    /// `resources_router` : sa liste est vide (rien du contexte d'Ana) et la lecture / la mise
    /// à jour par identifiant sont refusées (404, sans distinction) — `AccessPolicy::OwnerOnly`
    /// du `resource_router` de miryad-core, même patron que
    /// `screen_toolsets_invisibles_d_autrui_sur_le_montage_rest`. Lignes insérées directement
    /// (les hooks de l'entité ne courent que par le `resource_router` / le MCP).
    #[tokio::test]
    async fn project_contexts_invisibles_d_autrui_sur_le_montage_rest() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use sea_orm::{ActiveValue::NotSet, EntityTrait, Set};
        use tower::ServiceExt;

        let db = crate::db::test_support::real_db().await;
        let ana = miryad_core::users::resolve_user(&db, "sub-ana", None)
            .await
            .expect("compte d'Ana créé");
        crate::db::entities::project_contexts::Entity::insert(
            crate::db::entities::project_contexts::ActiveModel {
                id: NotSet,
                owner_id: Set(ana.id),
                project: Set("p".to_string()),
                slot: Set("project".to_string()),
                context: Set("forge".to_string()),
                created_at: NotSet,
            },
        )
        .exec(&db)
        .await
        .expect("contexte d'Ana posé");
        miryad_core::users::resolve_user(&db, "sub-bob", None)
            .await
            .expect("compte de Bob créé");

        let state = state_sur(db.clone());
        let token = miryad_core::auth::issue_token(
            &state.auth.db,
            "sub-bob",
            "test",
            None,
            crate::auth::test_support::TEST_TOKEN_PEPPER,
        )
        .await
        .expect("jeton de Bob émis")
        .token;
        let app = resources_router().with_state(state);

        // Bob liste : le contexte d'Ana lui est invisible — page vide.
        let liste = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/project-contexts")
                    .header("Authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur ne échoue pas");
        assert_eq!(liste.status(), StatusCode::OK, "la liste de Bob répond");
        let corps: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(liste.into_body(), 1_048_576)
                .await
                .expect("corps lu"),
        )
        .expect("JSON valide");
        assert_eq!(
            corps["items"].as_array().map(Vec::len),
            Some(0),
            "la liste de Bob est vide : {corps}"
        );

        // Bob lit puis modifie le contexte d'Ana par son identifiant : 404, sans
        // distinction — l'écriture chez autrui est refusée.
        let contexte = crate::db::entities::project_contexts::Entity::find()
            .one(&db)
            .await
            .expect("relecture réussit")
            .expect("le contexte d'Ana existe");
        for methode in ["GET", "PUT"] {
            let requete = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(methode)
                        .uri(format!("/api/v1/project-contexts/{}", contexte.id))
                        .header("Authorization", format!("Bearer {token}"))
                        .header("Content-Type", "application/json")
                        .body(Body::from(
                            serde_json::json!({
                                "project": "p",
                                "slot": "sandbox",
                                "context": "tout-pour-moi"
                            })
                            .to_string(),
                        ))
                        .expect("requête valide"),
                )
                .await
                .expect("le routeur ne échoue pas");
            assert_eq!(
                requete.status(),
                StatusCode::NOT_FOUND,
                "{methode} sur le contexte d'Ana doit répondre 404"
            );
        }
    }

    /// Scenario dérivé du `Exposes` (`../db/entities/project_subagents.sdd` — « Lecture et
    /// écriture `OwnerOnly` ») : Bob liste ou lit la liste de sous-agents d'Ana sur le montage
    /// REST `resources_router` : sa liste est vide (rien de la liste d'Ana) et la lecture / la
    /// mise à jour par identifiant sont refusées (404, sans distinction) — `AccessPolicy::OwnerOnly`
    /// du `resource_router` de miryad-core, même patron que
    /// `screen_toolsets_invisibles_d_autrui_sur_le_montage_rest`. Ligne insérée directement
    /// (les hooks de l'entité ne courent que par le `resource_router` / le MCP).
    #[tokio::test]
    async fn project_subagents_invisibles_d_autrui_sur_le_montage_rest() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use sea_orm::{ActiveValue::NotSet, EntityTrait, Set};
        use tower::ServiceExt;

        let db = crate::db::test_support::real_db().await;
        let ana = miryad_core::users::resolve_user(&db, "sub-ana", None)
            .await
            .expect("compte d'Ana créé");
        crate::db::entities::project_subagents::Entity::insert(
            crate::db::entities::project_subagents::ActiveModel {
                id: NotSet,
                owner_id: Set(ana.id),
                project: Set("p".to_string()),
                agents: Set(serde_json::json!(["forge"])),
                created_at: NotSet,
            },
        )
        .exec(&db)
        .await
        .expect("liste d'Ana posée");
        miryad_core::users::resolve_user(&db, "sub-bob", None)
            .await
            .expect("compte de Bob créé");

        let state = state_sur(db.clone());
        let token = miryad_core::auth::issue_token(
            &state.auth.db,
            "sub-bob",
            "test",
            None,
            crate::auth::test_support::TEST_TOKEN_PEPPER,
        )
        .await
        .expect("jeton de Bob émis")
        .token;
        let app = resources_router().with_state(state);

        // Bob liste : la liste d'Ana lui est invisible — page vide.
        let liste = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/project-subagents")
                    .header("Authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur ne échoue pas");
        assert_eq!(liste.status(), StatusCode::OK, "la liste de Bob répond");
        let corps: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(liste.into_body(), 1_048_576)
                .await
                .expect("corps lu"),
        )
        .expect("JSON valide");
        assert_eq!(
            corps["items"].as_array().map(Vec::len),
            Some(0),
            "la liste de Bob est vide : {corps}"
        );

        // Bob lit puis modifie la liste d'Ana par son identifiant : 404, sans distinction —
        // l'écriture chez autrui est refusée.
        let liste_ana = crate::db::entities::project_subagents::Entity::find()
            .one(&db)
            .await
            .expect("relecture réussit")
            .expect("la liste d'Ana existe");
        for methode in ["GET", "PUT"] {
            let requete = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(methode)
                        .uri(format!("/api/v1/project-subagents/{}", liste_ana.id))
                        .header("Authorization", format!("Bearer {token}"))
                        .header("Content-Type", "application/json")
                        .body(Body::from(
                            serde_json::json!({
                                "project": "p",
                                "agents": ["tout-pour-moi"]
                            })
                            .to_string(),
                        ))
                        .expect("requête valide"),
                )
                .await
                .expect("le routeur ne échoue pas");
            assert_eq!(
                requete.status(),
                StatusCode::NOT_FOUND,
                "{methode} sur la liste d'Ana doit répondre 404"
            );
        }
    }

    /// Scenario dérivé du `Exposes` (`../db/entities/project_groups.sdd` — « Lecture et
    /// écriture `OwnerOnly` ») et de son Scenario « invisible d'autrui » : Bob liste ou lit
    /// le groupe d'Ana sur le montage REST `resources_router` : sa liste est vide (rien du
    /// groupe d'Ana) et la lecture / la mise à jour par identifiant sont refusées (404, sans
    /// distinction) — `AccessPolicy::OwnerOnly` du `resource_router` de miryad-core, même
    /// patron que `project_subagents_invisibles_d_autrui_sur_le_montage_rest`. Ligne insérée
    /// directement (les hooks de l'entité ne courent que par le `resource_router` / le MCP).
    #[tokio::test]
    async fn project_groups_invisibles_d_autrui_sur_le_montage_rest() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use sea_orm::{ActiveValue::NotSet, EntityTrait, Set};
        use tower::ServiceExt;

        let db = crate::db::test_support::real_db().await;
        let ana = miryad_core::users::resolve_user(&db, "sub-ana", None)
            .await
            .expect("compte d'Ana créé");
        let id_groupe = crate::db::entities::project_groups::Entity::insert(
            crate::db::entities::project_groups::ActiveModel {
                id: NotSet,
                owner_id: Set(ana.id),
                name: Set("maison".to_string()),
                projects: Set(serde_json::json!(["web"])),
                created_at: NotSet,
            },
        )
        .exec(&db)
        .await
        .expect("groupe d'Ana posé")
        .last_insert_id;
        miryad_core::users::resolve_user(&db, "sub-bob", None)
            .await
            .expect("compte de Bob créé");

        let state = state_sur(db.clone());
        let token = miryad_core::auth::issue_token(
            &state.auth.db,
            "sub-bob",
            "test",
            None,
            crate::auth::test_support::TEST_TOKEN_PEPPER,
        )
        .await
        .expect("jeton de Bob émis")
        .token;
        let app = resources_router().with_state(state);

        // Bob liste : le groupe d'Ana lui est invisible — page vide.
        let liste = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/project-groups")
                    .header("Authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur ne échoue pas");
        assert_eq!(liste.status(), StatusCode::OK, "la liste de Bob répond");
        let corps: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(liste.into_body(), 1_048_576)
                .await
                .expect("corps lu"),
        )
        .expect("JSON valide");
        assert_eq!(
            corps["items"].as_array().map(Vec::len),
            Some(0),
            "la liste de Bob est vide : {corps}"
        );

        // Bob lit puis modifie le groupe d'Ana par son identifiant : 404, sans distinction —
        // l'écriture chez autrui est refusée.
        for methode in ["GET", "PUT"] {
            let requete = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(methode)
                        .uri(format!("/api/v1/project-groups/{id_groupe}"))
                        .header("Authorization", format!("Bearer {token}"))
                        .header("Content-Type", "application/json")
                        .body(Body::from(
                            serde_json::json!({
                                "name": "maison",
                                "projects": ["tout-pour-moi"]
                            })
                            .to_string(),
                        ))
                        .expect("requête valide"),
                )
                .await
                .expect("le routeur ne échoue pas");
            assert_eq!(
                requete.status(),
                StatusCode::NOT_FOUND,
                "{methode} sur le groupe d'Ana doit répondre 404"
            );
        }
    }

    /// Tâche `main.sdd` (« Ressources `project-contexts` … et `lymaille_context_types`
    /// (miryad-core 0.11.0) … comme `screen-toolsets` ») : la ressource `lymaille_context_types`
    /// (types de contexte privés, `AccessPolicy::OwnerOnly` en lecture ET en écriture,
    /// `owner_column` = `OwnerId`) est cloisonnée par propriétaire sur le montage REST
    /// `resources_router` — la liste de Bob est vide (rien du type d'Ana), la lecture et la mise
    /// à jour par identifiant de la ligne d'Ana sont refusées (404, sans distinction) — même
    /// patron que `screen_toolsets_invisibles_d_autrui_sur_le_montage_rest`. Ligne insérée
    /// directement (les hooks de l'entité ne courent que par le `resource_router` / le MCP).
    #[tokio::test]
    async fn lymaille_context_types_invisibles_d_autrui_sur_le_montage_rest() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use sea_orm::{ActiveValue::NotSet, EntityTrait, Set};
        use tower::ServiceExt;

        let db = crate::db::test_support::real_db().await;
        let ana = miryad_core::users::resolve_user(&db, "sub-ana", None)
            .await
            .expect("compte d'Ana créé");
        miryad_core::lymaille::definitions::private_context_type::Entity::insert(
            miryad_core::lymaille::definitions::private_context_type::ActiveModel {
                id: NotSet,
                owner_id: Set(ana.id),
                name: Set("mon-type".to_string()),
                version: Set("1.0.0".to_string()),
                allowed_agents: Set(serde_json::json!([])),
                active: NotSet,
                draft: NotSet,
                created_at: Set(chrono::Utc::now()),
            },
        )
        .exec(&db)
        .await
        .expect("type privé d'Ana posé");
        miryad_core::users::resolve_user(&db, "sub-bob", None)
            .await
            .expect("compte de Bob créé");

        let state = state_sur(db.clone());
        let token = miryad_core::auth::issue_token(
            &state.auth.db,
            "sub-bob",
            "test",
            None,
            crate::auth::test_support::TEST_TOKEN_PEPPER,
        )
        .await
        .expect("jeton de Bob émis")
        .token;
        let app = resources_router().with_state(state);

        // Bob liste : le type privé d'Ana lui est invisible — page vide.
        let liste = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/lymaille_context_types")
                    .header("Authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur ne échoue pas");
        assert_eq!(
            liste.status(),
            StatusCode::OK,
            "la liste de Bob répond — la ressource lymaille_context_types doit être montée"
        );
        let corps: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(liste.into_body(), 1_048_576)
                .await
                .expect("corps lu"),
        )
        .expect("JSON valide");
        assert_eq!(
            corps["items"].as_array().map(Vec::len),
            Some(0),
            "la liste de Bob est vide : {corps}"
        );

        // Bob lit puis modifie le type privé d'Ana par son identifiant : 404, sans
        // distinction — l'écriture chez autrui est refusée.
        let type_privé = miryad_core::lymaille::definitions::private_context_type::Entity::find()
            .one(&db)
            .await
            .expect("relecture réussit")
            .expect("le type privé d'Ana existe");
        for methode in ["GET", "PUT"] {
            let requete = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(methode)
                        .uri(format!("/api/v1/lymaille_context_types/{}", type_privé.id))
                        .header("Authorization", format!("Bearer {token}"))
                        .header("Content-Type", "application/json")
                        .body(Body::from(
                            serde_json::json!({
                                "name": "mon-type",
                                "version": "2.0.0",
                                "allowed_agents": ["tout-pour-moi"]
                            })
                            .to_string(),
                        ))
                        .expect("requête valide"),
                )
                .await
                .expect("le routeur ne échoue pas");
            assert_eq!(
                requete.status(),
                StatusCode::NOT_FOUND,
                "{methode} sur le type privé d'Ana doit répondre 404"
            );
        }
    }

    /// Scenario: `workflow_triggers monté et authentifié` (`main.sdd`, miryad-core 0.7.0 /
    /// #145, `dsd/app/workflows.md#DEC-5`) — la ressource `workflow_triggers` est montée par
    /// `resources_router` : 401 sans cookie ; avec le cookie d'un utilisateur ordinaire, 200 et
    /// la liste ne contient que SES liaisons (`AccessPolicy::OwnerOnly`, jamais celles d'autrui) ;
    /// le registre MCP expose les outils CRUD de `workflow_triggers`. Le fragment `OpenAPI` de la
    /// ressource est BLOQUÉ en amont : le `Model` de `miryad_core::triggers::entity` ne dérive
    /// pas `ToSchema` en 0.7.0 (borne exigée par `resource_openapi`) — l'assertion d'`openapi_spec`
    /// sera ajoutée quand miryad-core le dérive.
    #[tokio::test]
    async fn workflow_triggers_monte_et_authentifier() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use tower::ServiceExt;

        let db = crate::db::test_support::real_db().await;
        fixture_liaisons_triggers(&db).await;
        let state = state_sur(db);
        let app = resources_router().with_state(state.clone());

        // 401 sans cookie.
        let anonyme = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/workflow_triggers")
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur ne échoue pas");
        assert_eq!(
            anonyme.status(),
            StatusCode::UNAUTHORIZED,
            "GET /api/v1/workflow_triggers sans cookie ⇒ 401"
        );

        // 200 avec le cookie d'Ana : la liste ne contient que sa liaison.
        let cookie_ana = session_cookie(&state, "sub-ana", false).await;
        let liste = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/workflow_triggers")
                    .header("Cookie", cookie_ana.as_str())
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur ne échoue pas");
        assert_eq!(liste.status(), StatusCode::OK, "la liste d'Ana répond");
        let corps: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(liste.into_body(), 1_048_576)
                .await
                .expect("corps lu"),
        )
        .expect("JSON valide");
        let items = corps["items"].as_array().expect("items est un tableau");
        assert_eq!(
            items.len(),
            1,
            "la liste d'Ana ne contient que sa liaison : {corps}"
        );
        assert_eq!(items[0]["name"], serde_json::json!("liaison-ana"));

        // Jamais celles d'autrui : Bob ne voit pas la liaison d'Ana (`OwnerOnly`).
        let cookie_bob = session_cookie(&state, "sub-bob", false).await;
        let liste_bob = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/workflow_triggers")
                    .header("Cookie", cookie_bob.as_str())
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur ne échoue pas");
        assert_eq!(liste_bob.status(), StatusCode::OK);
        let corps_bob: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(liste_bob.into_body(), 1_048_576)
                .await
                .expect("corps lu"),
        )
        .expect("JSON valide");
        assert_eq!(
            corps_bob["items"].as_array().map(Vec::len),
            Some(0),
            "la liste de Bob est vide : {corps_bob}"
        );

        // Le MCP expose les outils CRUD de `workflow_triggers`.
        let noms = noms_outils_mcp(crate::mcp_config_router().with_state(state), &cookie_ana).await;
        for suffix in ["list", "get", "create", "update", "delete"] {
            assert!(
                noms.contains(&format!("workflow_triggers_{suffix}")),
                "l'outil workflow_triggers_{suffix} doit être exposé par le registre : {noms:?}"
            );
        }
    }

    /// Fixture du Scenario `workflow_triggers monté et authentifié` : Ana possède une liaison
    /// de données, Bob existe — lignes insérées directement (les hooks de la crate ne courent
    /// que par le `resource_router` / le MCP, même patron que `artifacts_invisibles_d_autrui`).
    async fn fixture_liaisons_triggers(db: &sea_orm::DatabaseConnection) {
        use sea_orm::{ActiveValue::NotSet, EntityTrait, Set};
        let ana = miryad_core::users::resolve_user(db, "sub-ana", None)
            .await
            .expect("compte d'Ana créé");
        miryad_core::triggers::entity::Entity::insert(miryad_core::triggers::entity::ActiveModel {
            id: NotSet,
            owner_id: Set(ana.id),
            name: Set("liaison-ana".to_string()),
            enabled: Set(true),
            source_kind: Set("schedule".to_string()),
            interval_secs: Set(Some(3600)),
            event_kind: Set(None),
            scope_prefix: Set(None),
            workflow_name: Set("quelque-part".to_string()),
            vars: Set(serde_json::json!({})),
            created_at: Set(chrono::Utc::now()),
            updated_at: Set(chrono::Utc::now()),
        })
        .exec(db)
        .await
        .expect("liaison d'Ana posée");
        miryad_core::users::resolve_user(db, "sub-bob", None)
            .await
            .expect("compte de Bob créé");
    }

    /// `tools/list` authentifié sur un serveur MCP monté (`POST /mcp`) : noms des outils exposés.
    async fn noms_outils_mcp(app: Router<()>, cookie: &str) -> Vec<String> {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use tower::ServiceExt;
        let res = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/mcp")
                    .header("content-type", "application/json")
                    .header("Cookie", cookie)
                    .body(Body::from(
                        r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
                    ))
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur ne échoue pas");
        assert_eq!(res.status(), StatusCode::OK, "POST /mcp avec session");
        let json: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(res.into_body(), usize::MAX)
                .await
                .expect("corps lisible"),
        )
        .expect("JSON valide");
        json["result"]["tools"]
            .as_array()
            .expect("result.tools est un tableau")
            .iter()
            .filter_map(|outil| outil["name"].as_str().map(String::from))
            .collect()
    }

    /// Scenario: le registre MCP de configuration expose les DIX-HUIT entités de
    /// configuration — `POST /mcp` (serveur générique miryad-core, `main.sdd` Exposes) :
    /// 401 sans session (jamais 404) ; avec une session, `tools/list` rend 200 avec les
    /// cinq outils `project-groups` (`../db/entities/project_groups.sdd`, tâche 0.2.0 —
    /// l'agent range les projets), les cinq outils `workflow_triggers` (miryad-core 0.7.0 /
    /// #145, `dsd/app/workflows.md#DEC-5`) et les cinq outils `screen-toolsets`
    /// (`../db/entities/screen_toolsets.sdd`, monté « comme `app-settings` » — jamais dans
    /// le registre de ressources des sessions). Redimensionné « quatorze »→« seize » le
    /// 2026-12-28 (`project-contexts` et `project-subagents` rejoignent le registre —
    /// `../db/entities/project_contexts.sdd`, `../db/entities/project_subagents.sdd`), puis
    /// « seize »→« dix-sept » pour `lymaille_context_types` (miryad-core 0.11.0), puis
    /// « dix-sept »→« dix-huit » pour `project-groups` (retour d'alpha.7, 2026-12-31).
    #[tokio::test]
    async fn mcp_config_registre_expose_dix_huit_entites_de_configuration() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use tower::ServiceExt;

        let state = test_state().await;
        let cookie = session_cookie(&state, "alice", false).await;
        let app = crate::mcp_config_router().with_state(state);
        let list = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;

        let anonyme = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/mcp")
                    .header("content-type", "application/json")
                    .body(Body::from(list))
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur ne échoue pas");
        assert_eq!(
            anonyme.status(),
            StatusCode::UNAUTHORIZED,
            "POST /mcp sans session doit répondre 401 (jamais 404)"
        );

        let res = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/mcp")
                    .header("content-type", "application/json")
                    .header("Cookie", cookie.as_str())
                    .body(Body::from(list))
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur ne échoue pas");
        assert_eq!(res.status(), StatusCode::OK, "POST /mcp avec session");
        let body = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .expect("corps lisible");
        let json: serde_json::Value = serde_json::from_slice(&body).expect("JSON valide");
        let outils = json["result"]["tools"]
            .as_array()
            .expect("result.tools est un tableau");
        let noms: Vec<String> = outils
            .iter()
            .filter_map(|outil| outil["name"].as_str().map(String::from))
            .collect();

        // Dix-huit entités × cinq outils (`{resource}_list/_get/_create/_update/_delete`) :
        // les dix définitions lymaille, `app-settings`, `dashboards`, `screen-toolsets`,
        // `workflow_triggers` (miryad-core 0.7.0 / #145), `project-contexts`,
        // `project-subagents`, `project-groups` (`../db/entities/project_groups.sdd`) et
        // `lymaille_context_types` (miryad-core 0.11.0) — `artifacts` n'est jamais au
        // registre (REST + OpenAPI seuls).
        // S'y ajoutent les dix outils des notifications de miryad-core (`notifications.sdd`,
        // lot 14 : `register_notification_tools` — inbox, marquage, préférences/coupures).
        assert_eq!(
            noms.len(),
            100,
            "dix-huit entités × cinq outils + dix outils de notifications attendus : {noms:?}"
        );
        for suffix in ["list", "get", "create", "update", "delete"] {
            assert!(
                noms.contains(&format!("screen-toolsets_{suffix}")),
                "l'outil screen-toolsets_{suffix} doit être exposé par le registre : {noms:?}"
            );
            assert!(
                noms.contains(&format!("workflow_triggers_{suffix}")),
                "l'outil workflow_triggers_{suffix} doit être exposé par le registre : {noms:?}"
            );
            assert!(
                noms.contains(&format!("project-contexts_{suffix}")),
                "l'outil project-contexts_{suffix} doit être exposé par le registre : {noms:?}"
            );
            assert!(
                noms.contains(&format!("project-subagents_{suffix}")),
                "l'outil project-subagents_{suffix} doit être exposé par le registre : {noms:?}"
            );
            assert!(
                noms.contains(&format!("project-groups_{suffix}")),
                "l'outil project-groups_{suffix} doit être exposé par le registre : {noms:?}"
            );
            assert!(
                noms.contains(&format!("lymaille_context_types_{suffix}")),
                "l'outil lymaille_context_types_{suffix} doit être exposé par le registre : {noms:?}"
            );
        }
        assert!(
            noms.contains(&"notifications_list".to_string()),
            "les outils de notifications doivent être exposés par le registre : {noms:?}"
        );
    }

    /// `AppState` de test sur la base fournie (même forme que `api/projects.rs`).
    fn state_sur(db: sea_orm::DatabaseConnection) -> AppState {
        AppState {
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
            shared_sandbox_state: ws::sandbox_state::SharedState::new(),
            workflow: None,
            feeds: None,
            widgets: crate::widgets::runtime::WidgetRuntime::pour_tests(),
        }
    }

    /// `AppState` de test sur la base sqlite mémoire (même forme que `api/projects.rs`).
    async fn test_state() -> AppState {
        let db = crate::db::test_support::real_db().await;
        state_sur(db)
    }

    /// Montage d'embedding de test (`embedding.sdd`) : construit sur la base de l'état —
    /// sqlite, donc sans extension ni service ; les routes d'administration répondent alors
    /// `extension: false` / `VNL-EMB-004`, jamais 404.
    async fn montage_de(state: &AppState) -> Arc<embedding::Montage> {
        embedding::monter(state.auth.db.clone(), &crate::secrets::AppSecretResolver).await
    }

    /// Crée l'utilisateur `subject` (et l'ajoute au groupe `admin` si demandé) puis rend
    /// son cookie de session (même clé que `test_state`).
    async fn session_cookie(state: &AppState, subject: &str, admin: bool) -> String {
        use miryad_core::users::{resolve_user, sync_group_memberships};
        let user = resolve_user(&state.auth.db, subject, None)
            .await
            .expect("user resolves");
        if admin {
            sync_group_memberships(&state.auth.db, user.id, &["admin".to_string()])
                .await
                .expect("admin group synced");
        }
        let identity = miryad_core::auth::OidcIdentity {
            id_token: "e30.eyJleHAiOjQxMDI0NDQ4MDB9.signature".to_string(),
            subject: subject.to_string(),
            email: None,
            preferred_username: None,
        };
        miryad_core::auth::cookie::build_set_cookie(
            &identity,
            &cookie::Key::from(&[0u8; 64]),
            false,
        )
        .split(';')
        .next()
        .expect("cookie has a name=value pair")
        .to_string()
    }

    /// Scenario: `app_settings_monte_ecriture_admin_seule` — `/api/v1/app-settings` est monté
    /// par `resources_router` : un utilisateur ordinaire authentifié lit (200) et ne peut pas
    /// écrire (403) ; un administrateur écrit.
    #[tokio::test]
    async fn app_settings_monte_ecriture_admin_seule() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use tower::ServiceExt;

        let state = test_state().await;
        let user_cookie = session_cookie(&state, "alice", false).await;
        let admin_cookie = session_cookie(&state, "admin-user", true).await;
        let body = serde_json::json!({
            "key": "default_profile",
            "value": {"profile": "qwen"}
        })
        .to_string();
        let app = resources_router().with_state(state);

        let read = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/app-settings")
                    .header("Cookie", user_cookie.as_str())
                    .body(Body::empty())
                    .expect("valid request"),
            )
            .await
            .expect("router does not fail");
        assert_eq!(
            read.status(),
            StatusCode::OK,
            "lecture ouverte aux authentifiés"
        );

        let user_write = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/app-settings")
                    .header("Cookie", user_cookie.as_str())
                    .header("Content-Type", "application/json")
                    .body(Body::from(body.clone()))
                    .expect("valid request"),
            )
            .await
            .expect("router does not fail");
        assert_eq!(
            user_write.status(),
            StatusCode::FORBIDDEN,
            "écriture réservée aux administrateurs"
        );

        let admin_write = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/app-settings")
                    .header("Cookie", admin_cookie.as_str())
                    .header("Content-Type", "application/json")
                    .body(Body::from(body))
                    .expect("valid request"),
            )
            .await
            .expect("router does not fail");
        assert!(
            admin_write.status().is_success(),
            "un administrateur peut écrire, got {}",
            admin_write.status()
        );
    }

    /// Scenario: `routeur_de_production_assemble_sans_panique` — le routeur racine complet
    /// (`build_router`) s'assemble sans conflit de chemins et sert les routes critiques
    /// (jamais 404 ; 401 sans authentification).
    #[tokio::test]
    async fn routeur_de_production_assemble_sans_panique() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use tower::ServiceExt;

        let state = test_state().await;
        let montage = montage_de(&state).await;
        let app = build_router(state, "./static", montage).expect("le routeur complet s'assemble");

        for (method, uri) in [
            ("GET", "/api/v1/me"),
            ("GET", "/api/v1/app-settings"),
            ("GET", "/api/v1/notifications/count"),
            ("POST", "/mcp"),
            ("POST", "/mcp/domain"),
            ("GET", "/api/me/secrets"),
            ("GET", "/api/v1/dashboards/resolve"),
            ("POST", "/api/v1/dashboards/widgets/run"),
        ] {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(method)
                        .uri(uri)
                        .body(Body::empty())
                        .expect("valid request"),
                )
                .await
                .expect("router does not fail");
            assert_ne!(
                resp.status(),
                StatusCode::NOT_FOUND,
                "{method} {uri} doit être monté"
            );
            assert_eq!(
                resp.status(),
                StatusCode::UNAUTHORIZED,
                "{method} {uri} sans authentification"
            );
        }
    }

    /// Scenario: `me_v1_monte_et_rend_les_groupes` — `GET /api/v1/me` (miryad-core `me_router`)
    /// rend les groupes de l'appelant : `admin` pour un administrateur, pas pour un utilisateur
    /// ordinaire ; sans session, 401.
    #[tokio::test]
    async fn me_v1_monte_et_rend_les_groupes() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use tower::ServiceExt;

        let state = test_state().await;
        let user_cookie = session_cookie(&state, "alice", false).await;
        let admin_cookie = session_cookie(&state, "admin-user", true).await;
        let montage = montage_de(&state).await;
        let app = build_router(state, "./static", montage).expect("le routeur complet s'assemble");

        for (cookie, expect_admin) in [(user_cookie.as_str(), false), (admin_cookie.as_str(), true)]
        {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri("/api/v1/me")
                        .header("Cookie", cookie)
                        .body(Body::empty())
                        .expect("valid request"),
                )
                .await
                .expect("router does not fail");
            assert_eq!(resp.status(), StatusCode::OK, "GET /api/v1/me authentifié");
            let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
                .await
                .expect("body readable");
            let json: serde_json::Value = serde_json::from_slice(&bytes).expect("corps JSON");
            let groups = json["groups"].as_array().expect("groups est un tableau");
            assert_eq!(
                groups.iter().any(|g| g == "admin"),
                expect_admin,
                "groupe admin attendu={expect_admin}, groupes={groups:?}"
            );
        }

        let anonyme = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/me")
                    .body(Body::empty())
                    .expect("valid request"),
            )
            .await
            .expect("router does not fail");
        assert_eq!(
            anonyme.status(),
            StatusCode::UNAUTHORIZED,
            "sans session ⇒ 401"
        );
    }

    /// Lot 34 (`dsd/app/memory.md#P-1`, miryad-core 0.7.0 / #146) : les mémoires se lisent
    /// par la REST de la crate sous `/api/v1/lymaille/memories` — les routes `/api/memory`
    /// de l'app sont retirées. Une requête authentifiée sur le niveau utilisateur répond
    /// 200 ; sans cookie, 401 (jamais 404 — la route est montée par le routeur de
    /// production).
    #[tokio::test]
    async fn lymaille_memories_montees_et_authentifiees() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use tower::ServiceExt;

        let state = test_state().await;
        let cookie = session_cookie(&state, "alice", false).await;
        let montage = montage_de(&state).await;
        let app = build_router(state, "./static", montage).expect("le routeur complet s'assemble");

        let anonyme = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/lymaille/memories?level=user")
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur répond");
        assert_eq!(
            anonyme.status(),
            StatusCode::UNAUTHORIZED,
            "GET /api/v1/lymaille/memories sans cookie ⇒ 401"
        );

        let liste = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/lymaille/memories?level=user")
                    .header("Cookie", cookie.as_str())
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur répond");
        assert_eq!(
            liste.status(),
            StatusCode::OK,
            "authentifiée, GET /api/v1/lymaille/memories?level=user répond 200"
        );
    }

    /// Scenario: `routes sous lymaille et pas ailleurs` (`sessions/mod.sdd`) — le routeur
    /// complet sert les routes de conversation SOUS `/api/v1/lymaille` (401 sans
    /// authentification, jamais 404 ; la liste répond 200 une fois authentifiée) et aucune
    /// route de conversation n'existe hors de ce préfixe — ces mêmes chemins ailleurs ne
    /// rendent jamais le 401 d'une route de conversation authentifiée.
    #[tokio::test]
    async fn routes_sous_lymaille_et_pas_ailleurs() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use tower::ServiceExt;

        let state = test_state().await;
        let cookie = session_cookie(&state, "alice", false).await;
        let montage = montage_de(&state).await;
        let app = build_router(state, "./static", montage).expect("le routeur complet s'assemble");

        for (methode, uri) in [
            ("GET", "/api/v1/lymaille/conversations"),
            ("POST", "/api/v1/lymaille/conversations"),
        ] {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(methode)
                        .uri(uri)
                        .body(Body::empty())
                        .expect("requête valide"),
                )
                .await
                .expect("le routeur répond");
            assert_eq!(
                resp.status(),
                StatusCode::UNAUTHORIZED,
                "{methode} {uri} : monté sous le préfixe, 401 attendu sans authentification"
            );
        }

        let liste = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/lymaille/conversations")
                    .header("Cookie", cookie.as_str())
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur répond");
        assert_eq!(
            liste.status(),
            StatusCode::OK,
            "authentifiée, GET /api/v1/lymaille/conversations répond"
        );

        // Segments propres au `conversations_router` de miryad-core (`history`, `events`,
        // `toolsets/…/draft`) : hors du préfixe, ils ne peuvent être servis que par lui.
        // (`/api/conversations/1/history` : la route de l'ancien chat maison a été retirée
        // en C2 du chantier lymaille — elle répond désormais 404, jamais 401.)
        for (methode, uri) in [
            ("GET", "/api/v1/conversations"),
            ("GET", "/api/conversations/1/history"),
            ("GET", "/conversations/1/events"),
            ("DELETE", "/toolsets/monojet/draft"),
        ] {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(methode)
                        .uri(uri)
                        .body(Body::empty())
                        .expect("requête valide"),
                )
                .await
                .expect("le routeur répond");
            assert_ne!(
                resp.status(),
                StatusCode::UNAUTHORIZED,
                "{methode} {uri} : aucune route de conversation lymaille ne doit être servie hors de /api/v1/lymaille"
            );
        }
    }

    /// Scenario: `metriques_hors_du_port_utilisateur` (`main.sdd`, montage `metrics.sdd`) —
    /// `/metrics` n'est PAS monté sur le port utilisateur (aucune série `vanyline_app_*`
    /// dans le corps) ; une requête authentifiée sur `/api` met à jour
    /// `vanyline_user_activity` (`../db/entities/user_activity.sdd`) et une écriture en
    /// échec ne fait pas échouer la requête. Le rendu sur `@Config::metrics_listen` est
    /// verrouillé par les Scenario de `metrics.rs` (serveur réel, port distinct).
    #[tokio::test]
    async fn metriques_hors_du_port_utilisateur() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
        use tower::ServiceExt;

        let state = test_state().await;
        let montage = montage_de(&state).await;
        let app = build_router(state.clone(), "./static", montage)
            .expect("le routeur complet s'assemble");

        // Port utilisateur : /metrics n'est pas monté — le corps ne rend aucune série.
        let metrics = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/metrics")
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur répond");
        let corps = axum::body::to_bytes(metrics.into_body(), usize::MAX)
            .await
            .expect("corps lisible");
        let texte = String::from_utf8_lossy(&corps);
        assert!(
            !texte.contains("vanyline_app_"),
            "le port utilisateur ne doit rendre aucune métrique : {texte}"
        );

        // Requête authentifiée sur /api : la ligne `vanyline_user_activity` est posée.
        let cookie = session_cookie(&state, "alice", false).await;
        let repond = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/me")
                    .header("Cookie", cookie.as_str())
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur répond");
        assert_eq!(
            repond.status(),
            StatusCode::OK,
            "la requête authentifiée sur /api répond"
        );
        let activite = crate::db::entities::user_activity::Entity::find()
            .filter(crate::db::entities::user_activity::Column::Subject.eq("alice"))
            .one(&state.auth.db)
            .await
            .expect("la table d'activité est lisible")
            .expect("la requête authentifiée a laissé une ligne d'activité");
        assert!(
            chrono::Utc::now()
                .signed_duration_since(activite.last_seen_at)
                .num_seconds()
                < 60,
            "activité estampillée à l'instant"
        );

        // Écriture en échec (table supprimée) : la requête ne échoue pas — le middleware
        // journalise la panne sans jamais la propager.
        sea_orm::ConnectionTrait::execute_unprepared(
            &state.auth.db,
            "DROP TABLE vanyline_user_activity",
        )
        .await
        .expect("la table est supprimée");
        let repond = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/me")
                    .header("Cookie", cookie.as_str())
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur répond");
        assert_eq!(
            repond.status(),
            StatusCode::OK,
            "une écriture d'activité en échec ne doit pas faire échouer la requête"
        );
    }

    /// Scenario: `activite_par_jeton` (`main.sdd`) — une requête `/api` authentifiée par
    /// jeton API (`Authorization: Bearer`), SANS cookie : la ligne `vanyline_user_activity`
    /// du sujet est posée. Le middleware `touch_activite` reconnaît le jeton API comme les
    /// routes qui acceptent `AuthPrincipal` de miryad-core (dual-auth), pas seulement le
    /// cookie de session (`AuthUser`).
    #[tokio::test]
    async fn activite_par_jeton() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
        use tower::ServiceExt;

        let state = test_state().await;
        let sujet = "sub-jeton";
        miryad_core::users::resolve_user(&state.auth.db, sujet, None)
            .await
            .expect("compte du sujet créé");
        let jeton = miryad_core::auth::issue_token(
            &state.auth.db,
            sujet,
            "test",
            None,
            crate::auth::test_support::TEST_TOKEN_PEPPER,
        )
        .await
        .expect("jeton API émis")
        .token;
        let montage = montage_de(&state).await;
        let app = build_router(state.clone(), "./static", montage)
            .expect("le routeur complet s'assemble");

        // Requête SANS cookie, authentifiée par le jeton API : servie.
        let repond = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/me")
                    .header("Authorization", format!("Bearer {jeton}"))
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur répond");
        assert_eq!(
            repond.status(),
            StatusCode::OK,
            "la requête au jeton API est servie"
        );

        // Le middleware a estampillé la ligne d'activité du sujet.
        let activite = crate::db::entities::user_activity::Entity::find()
            .filter(crate::db::entities::user_activity::Column::Subject.eq(sujet))
            .one(&state.auth.db)
            .await
            .expect("la table d'activité est lisible")
            .expect("la requête au jeton API a laissé une ligne d'activité");
        assert!(
            chrono::Utc::now()
                .signed_duration_since(activite.last_seen_at)
                .num_seconds()
                < 60,
            "activité estampillée à l'instant"
        );
    }

    /// Scenario: `l'interface n'est pas servie d'un cache périmé` (`main.sdd`) — Given un
    /// navigateur qui a déjà chargé une version antérieure, When il demande `/` ou une route
    /// de la SPA, Then `index.html` est rendu avec `Cache-Control: no-cache` (revalidation à
    /// chaque chargement) ; les fichiers sous `/assets/`, nommés par empreinte, portent
    /// `public, max-age=31536000, immutable` ; `/api` n'est pas concerné.
    #[tokio::test]
    async fn interface_pas_servie_d_un_cache_perime() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use tower::ServiceExt;

        // Répertoire statique de test : `index.html` + un asset nommé par empreinte.
        let dir =
            std::env::temp_dir().join(format!("vanyline-cache-control-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("assets")).expect("arborescence de test créée");
        std::fs::write(dir.join("index.html"), "<html>index</html>").expect("index.html écrit");
        std::fs::write(dir.join("assets/app-abc123.js"), "console.log(1)")
            .expect("asset nommé par empreinte écrit");
        let static_dir = dir.to_str().expect("chemin UTF-8").to_string();

        let state = test_state().await;
        let montage = montage_de(&state).await;
        let app = build_router(state, &static_dir, montage).expect("le routeur complet s'assemble");

        // `/` : index.html revalidé à chaque chargement.
        let racine = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/")
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur répond");
        assert_eq!(racine.status(), StatusCode::OK, "`/` sert l'index");
        assert_eq!(
            racine
                .headers()
                .get(axum::http::header::CACHE_CONTROL)
                .and_then(|valeur| valeur.to_str().ok()),
            Some("no-cache"),
            "`/` doit être revalidé à chaque chargement"
        );

        // Route de la SPA (inconnue des routes API) : même revalidation.
        let spa = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/projets/mon-projet")
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur répond");
        assert_eq!(
            spa.status(),
            StatusCode::OK,
            "une route de SPA tombe sur l'index"
        );
        assert_eq!(
            spa.headers()
                .get(axum::http::header::CACHE_CONTROL)
                .and_then(|valeur| valeur.to_str().ok()),
            Some("no-cache"),
            "une route de SPA doit être revalidée à chaque chargement"
        );

        // Asset nommé par empreinte : immuable un an.
        let asset = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/assets/app-abc123.js")
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur répond");
        assert_eq!(asset.status(), StatusCode::OK, "l'asset est servi");
        assert_eq!(
            asset
                .headers()
                .get(axum::http::header::CACHE_CONTROL)
                .and_then(|valeur| valeur.to_str().ok()),
            Some("public, max-age=31536000, immutable"),
            "un asset nommé par empreinte est immuable un an"
        );

        // `/api` n'est pas concerné : aucune directive de cache sur sa réponse.
        let api = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/app-settings")
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur répond");
        assert_eq!(
            api.status(),
            StatusCode::UNAUTHORIZED,
            "l'API répond 401 sans authentification"
        );
        assert!(
            api.headers()
                .get(axum::http::header::CACHE_CONTROL)
                .is_none(),
            "/api n'est pas concerné par les directives de la SPA"
        );

        std::fs::remove_dir_all(&dir).expect("répertoire de test nettoyé");
    }

    /// Scenario: `l'interface n'est pas servie d'un cache périmé` (`main.sdd`), seconde
    /// clause — And « un fichier absent sous `/assets/` rend 404, sans repli sur `index.html`
    /// et sans `immutable` » : un chunk disparu après une mise à jour ne doit pas mettre du
    /// HTML en cache sous l'URL d'un script.
    #[tokio::test]
    async fn asset_absent_sous_assets_rend_404_sans_repli_sur_le_shell_spa() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use tower::ServiceExt;

        // Répertoire statique de test : `index.html` marqueur, `assets/` sans le chunk
        // demandé (cas d'un chunk disparu après une mise à jour du frontend).
        let dir = std::env::temp_dir().join(format!(
            "vanyline-cache-control-absent-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(dir.join("assets")).expect("arborescence de test créée");
        std::fs::write(dir.join("index.html"), "<html>index</html>").expect("index.html écrit");
        let static_dir = dir.to_str().expect("chemin UTF-8").to_string();

        let state = test_state().await;
        let montage = montage_de(&state).await;
        let app = build_router(state, &static_dir, montage).expect("le routeur complet s'assemble");

        let absent = app
            .oneshot(
                Request::builder()
                    .uri("/assets/app-abc123.js")
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur répond");

        assert_eq!(
            absent.status(),
            StatusCode::NOT_FOUND,
            "un chunk absent sous /assets/ est un 404"
        );
        let cache_control = absent
            .headers()
            .get(axum::http::header::CACHE_CONTROL)
            .and_then(|valeur| valeur.to_str().ok())
            .map(str::to_string);
        let corps = axum::body::to_bytes(absent.into_body(), 64 * 1024)
            .await
            .expect("le corps est lisible");
        assert!(
            !corps.starts_with(b"<html>index</html>"),
            "aucun repli sur index.html sous /assets/"
        );
        assert_ne!(
            cache_control.as_deref(),
            Some("public, max-age=31536000, immutable"),
            "un chunk absent ne doit pas être marqué immuable"
        );

        std::fs::remove_dir_all(&dir).expect("répertoire de test nettoyé");
    }

    /// RFC 9110 §15.4.5 (`main.sdd`, Scenario « l'interface n'est pas servie d'un cache
    /// périmé ») — une revalidation conditionnelle (`If-Modified-Since`) qui donne
    /// 304 `NOT_MODIFIED` DOIT répéter la directive `Cache-Control` qui aurait accompagné le
    /// 200 : le navigateur conserve ses directives de cache jusqu'à la prochaine
    /// revalidation, et un 304 muet les ferait oublier.
    #[tokio::test]
    async fn la_revalidation_conditionnelle_repete_cache_control_sur_304() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use tower::ServiceExt;

        // Répertoire statique de test : `index.html` + un asset nommé par empreinte.
        let dir =
            std::env::temp_dir().join(format!("vanyline-cache-control-304-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("assets")).expect("arborescence de test créée");
        std::fs::write(dir.join("index.html"), "<html>index</html>").expect("index.html écrit");
        std::fs::write(dir.join("assets/app-abc123.js"), "console.log(1)")
            .expect("asset nommé par empreinte écrit");
        let static_dir = dir.to_str().expect("chemin UTF-8").to_string();

        let state = test_state().await;
        let montage = montage_de(&state).await;
        let app = build_router(state, &static_dir, montage).expect("le routeur complet s'assemble");

        // Date postérieure aux fichiers : la revalidation rend 304 NOT_MODIFIED.
        let revalidation = "Mon, 01 Jan 2035 00:00:00 GMT";

        // Route de la SPA : le 304 répète `Cache-Control: no-cache`.
        let racine = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/")
                    .header("If-Modified-Since", revalidation)
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur répond");
        assert_eq!(
            racine.status(),
            StatusCode::NOT_MODIFIED,
            "un If-Modified-Since satisfait rend 304"
        );
        assert_eq!(
            racine
                .headers()
                .get(axum::http::header::CACHE_CONTROL)
                .and_then(|valeur| valeur.to_str().ok()),
            Some("no-cache"),
            "le 304 répète Cache-Control (RFC 9110 §15.4.5)"
        );

        // Asset nommé par empreinte : le 304 répète sa directive d'immutabilité.
        let asset = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/assets/app-abc123.js")
                    .header("If-Modified-Since", revalidation)
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur répond");
        assert_eq!(
            asset.status(),
            StatusCode::NOT_MODIFIED,
            "un If-Modified-Since satisfait rend 304 sur l'asset"
        );
        assert_eq!(
            asset
                .headers()
                .get(axum::http::header::CACHE_CONTROL)
                .and_then(|valeur| valeur.to_str().ok()),
            Some("public, max-age=31536000, immutable"),
            "le 304 de l'asset répète sa directive Cache-Control"
        );

        std::fs::remove_dir_all(&dir).expect("répertoire de test nettoyé");
    }
}
