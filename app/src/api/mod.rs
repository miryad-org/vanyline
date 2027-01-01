pub mod acp_agents;
pub mod agent_choices;
pub mod artifacts;
pub mod feeds;
pub mod groups;
pub mod me;
pub mod owners;
pub mod probes;
pub mod projects;
pub mod sandboxes;
pub mod usage;
pub mod workflows;

use axum::{
    Router,
    routing::{any, delete, get, post, put},
};

use crate::AppState;

#[allow(clippy::too_many_lines)] // api/mod.sdd : table de routage contractuelle en une fonction
pub fn api_router() -> Router<AppState> {
    Router::new()
        .route("/me", get(me::handler_me))
        // Clé SSH de l'utilisateur (api/me.sdd tâche 0.2.0) : GET lecture pure,
        // POST garantit l'Owner puis rend la même forme.
        .route(
            "/me/ssh-key",
            get(me::handler_me_ssh_key).post(me::handler_me_ssh_key_post),
        )
        // Projects (OIDC)
        .route(
            "/projects",
            get(projects::list_projects).post(projects::create_project),
        )
        .route(
            "/projects/{name}",
            get(projects::get_project)
                .patch(projects::update_project)
                .delete(projects::delete_project),
        )
        // Espace projet et home depuis Prometheus (api/usage.sdd — `@project_usage`).
        .route("/projects/{project}/usage", get(usage::project_usage))
        // Artefacts d'un projet (api/artifacts.sdd — lecture seule, montée Q2).
        .route(
            "/projects/{project}/artifacts",
            get(artifacts::list_artifacts),
        )
        // Sources de veille d'un projet (api/feeds.sdd — `dsd/app/feeds.md#P-4`). Le
        // segment littéral `entries` est déclaré AVANT `/feeds/{id}` (même patron que
        // `/runs/by-key/{run_key}` déclaré avant `/runs/{run_id}`).
        .route(
            "/projects/{project}/feeds",
            get(feeds::list_feeds).post(feeds::create_feed),
        )
        .route(
            "/projects/{project}/feeds/entries",
            get(feeds::list_feed_entries),
        )
        .route(
            "/projects/{project}/feeds/entries/{entry}/state",
            put(feeds::put_entry_state),
        )
        .route("/projects/{project}/feeds/{id}", delete(feeds::delete_feed))
        // Workflows (OIDC) — mêmes chemins non versionnés sous `/api` que projects/sandboxes
        // (api/workflows.sdd ; montée ratifiée W4 2026-10-10).
        .route(
            "/projects/{project}/workflows",
            get(workflows::list_workflows).post(workflows::create_workflow),
        )
        .route(
            "/projects/{project}/workflows/{id}",
            get(workflows::get_workflow)
                .put(workflows::update_workflow)
                .delete(workflows::delete_workflow),
        )
        // Runs de workflows (api/workflows.sdd, lot W4b — montées seules).
        .route(
            "/projects/{project}/workflows/{id}/runs",
            post(workflows::create_run),
        )
        .route(
            "/projects/{project}/runs",
            get(workflows::list_project_runs),
        )
        // Référence de run par clé (api/workflows.sdd, alpha.21 —
        // `dsd/app/notifications.md#P-4`) : segment littéral déclaré AVANT `/runs/{run_id}`.
        .route("/runs/by-key/{run_key}", get(workflows::get_run_by_key))
        .route("/runs/{run_id}", get(workflows::get_run))
        .route("/runs/{run_id}/cancel", post(workflows::cancel_run))
        // Sandboxes (OIDC)
        .route(
            "/sandboxes",
            get(sandboxes::list_sandboxes).post(sandboxes::create_sandbox),
        )
        .route(
            "/sandboxes/{name}",
            get(sandboxes::get_sandbox).delete(sandboxes::delete_sandbox),
        )
        .route(
            "/sandboxes/{name}/suspend",
            post(sandboxes::set_sandbox_suspended),
        )
        .route("/sandboxes/{name}/ws-ticket", post(sandboxes::ws_ticket))
        .route("/sandboxes/{name}/git/{*path}", any(sandboxes::git_proxy))
        .route("/sandboxes/{name}/code-health", get(sandboxes::code_health))
        .route(
            "/sandboxes/{name}/code-health/refresh",
            post(sandboxes::code_health_refresh),
        )
        // Éléments ouverts SpecDD/DSD du worktree de la sandbox (api/sandboxes.sdd,
        // tâche 0.2.0) : relais de `GET /specdd`, même patron que `/code-health`.
        .route("/sandboxes/{name}/specdd", get(sandboxes::specdd))
        // Consommation d'une sandbox depuis Prometheus (api/usage.sdd —
        // `@sandbox_usage`).
        .route("/sandboxes/{name}/usage", get(usage::sandbox_usage))
        .route(
            "/sandboxes/{sandbox}/runs",
            get(workflows::list_sandbox_runs),
        )
        // Sondes de vérification de configuration (./probes.sdd) — chemins complets
        // sous `/api/v1` comme les ressources lymaille mergées dans ../main.rs.
        .route(
            "/v1/probes/providers/{id}/models",
            post(probes::handler_provider_models),
        )
        .route(
            "/v1/probes/mcp-servers/{id}/tools",
            post(probes::handler_mcp_tools),
        )
        // Déclarations d'agents ACP externes (api/acp_agents.sdd).
        .route(
            "/acp-agents",
            get(acp_agents::list).post(acp_agents::create),
        )
        .route(
            "/acp-agents/{id}",
            put(acp_agents::update).delete(acp_agents::delete),
        )
        // Choix d'agents par emplacement et par projet (api/agent_choices.sdd —
        // `dsd/app/sessions.md#FR-17`, `FR-18`).
        .route(
            "/agent-choices",
            get(agent_choices::list).put(agent_choices::put),
        )
        .route(
            "/agent-choices/effective",
            get(agent_choices::get_effective),
        )
        // Noms des groupes pour les formulaires d'administration (api/groups.sdd —
        // réservé à l'administrateur, 403 sinon).
        .route("/groups", get(groups::handler_list_groups))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    /// `AppState` sans I/O : les Scenarios n'exercent que la table de routage, l'extracteur
    /// `AuthUser` refusant avant tout accès DB (précédent : `test_state` de
    /// `./projects.rs`, ici avec `test_auth_state` mocké de `../auth/mod.rs`).
    fn test_state() -> AppState {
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
            k8s: std::sync::Arc::new(tokio::sync::Mutex::new(None)),
            auth: crate::auth::test_support::test_auth_state(),
            shared_sandbox_state: crate::ws::sandbox_state::SharedState::new(),
            workflow: None,
            feeds: None,
            widgets: crate::widgets::runtime::WidgetRuntime::pour_tests(),
        }
    }

    /// Montage `nest("/api", …)` reproduisant `../main.rs`, puis une requête non authentifiée
    /// dont on ne retient que le statut.
    async fn ask(method: &str, uri: &str) -> StatusCode {
        let app = Router::new()
            .nest("/api", api_router())
            .with_state(test_state());
        app.oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .body(Body::empty())
                .expect("requête valide"),
        )
        .await
        .expect("le routeur répond")
        .status()
    }

    /// Scenario: `les routes du chat maison ne sont plus montées` — aucune route du chat
    /// maison retiré en C2 du chantier lymaille ne subsiste sur CE router.
    #[tokio::test]
    async fn routes_chat_maison_plus_montees() {
        for (method, uri) in [
            ("GET", "/api/conversations"),
            ("POST", "/api/conversations"),
            ("GET", "/api/conversations/7"),
            ("DELETE", "/api/conversations/7"),
            ("GET", "/api/local-tools"),
        ] {
            assert_eq!(
                ask(method, uri).await,
                StatusCode::NOT_FOUND,
                "{method} {uri} : aucune route du chat maison ne doit être montée"
            );
        }
    }

    /// Scenario: `api_router expose la route d'identité me` — route branchée (le refus
    /// d'authentification en aval est le contrat de `./me.rs`, pas de CE fichier).
    #[tokio::test]
    async fn api_router_expose_la_route_didentite_me() {
        assert_ne!(
            ask("GET", "/api/me").await,
            StatusCode::NOT_FOUND,
            "GET /api/me doit être monté"
        );
    }

    /// Scenario: `les routes custom de la config LLM maison ne sont plus montées` — retrait C3
    /// du chantier lymaille : `./llm_providers.rs`, `./mcp_servers.rs` et `api_v1_router` sont
    /// retirés, CE router ne sert plus ces chemins (ils vivaient sous le `nest` `/api/v1` de
    /// `../main.rs`, plus les chemins relatifs de CE router).
    #[tokio::test]
    async fn routes_config_llm_maison_plus_montees() {
        for (method, uri) in [
            ("POST", "/api/llm-providers/7/test"),
            ("PUT", "/api/llm-providers/7/default"),
            ("POST", "/api/mcp-servers/7/test"),
        ] {
            assert_eq!(
                ask(method, uri).await,
                StatusCode::NOT_FOUND,
                "{method} {uri} : aucune route de la config LLM maison retirée en C3 ne doit être montée"
            );
        }
    }

    /// Chemins de sondes (./probes.sdd) montés sous `/api/v1` : route branchée ; le refus
    /// d'authentification en aval est le contrat de `./probes.rs`, pas de CE fichier.
    #[tokio::test]
    async fn api_router_expose_les_chemins_probes() {
        for uri in [
            "/api/v1/probes/providers/1/models",
            "/api/v1/probes/mcp-servers/1/tools",
        ] {
            assert_ne!(
                ask("POST", uri).await,
                StatusCode::NOT_FOUND,
                "POST {uri} doit être monté"
            );
        }
    }

    /// Chemin de la référence de run par clé (`GET /runs/by-key/{run_key}`,
    /// ./workflows.sdd alpha.21 — `dsd/app/notifications.md#P-4`) monté sur le router,
    /// segment littéral `by-key` déclaré AVANT `/runs/{run_id}` ; la résolution (et le 404
    /// indistinct) en aval sont le contrat de `./workflows.rs`, pas de CE fichier.
    #[tokio::test]
    async fn api_router_expose_le_chemin_runs_par_cle() {
        assert_ne!(
            ask("GET", "/api/runs/by-key/cle-1").await,
            StatusCode::NOT_FOUND,
            "GET /api/runs/by-key/{{run_key}} doit être monté"
        );
    }

    /// Retrait de la planification (lot 46 — `dsd/app/workflows.md#DEC-5`, Tasks RETRAIT de
    /// `./schedules.sdd`) : les trois routes `…/schedule` de l'ancienne API sont retirées,
    /// remplacées par la ressource `workflow_triggers` de miryad-core (montée par
    /// `../main.rs`). Aucune de ces routes ne subsiste sur CE router.
    #[tokio::test]
    async fn routes_planification_retirees_repondent_404() {
        for (method, uri) in [
            ("GET", "/api/projects/demo/workflows/7/schedule"),
            ("PUT", "/api/projects/demo/workflows/7/schedule"),
            ("DELETE", "/api/projects/demo/workflows/7/schedule"),
        ] {
            assert_eq!(
                ask(method, uri).await,
                StatusCode::NOT_FOUND,
                "{method} {uri} : la route de planification retirée ne doit plus être montée"
            );
        }
    }

    /// Chemins des sources de veille d'un projet (./feeds.sdd — `dsd/app/feeds.md#P-4`)
    /// montés sur le router : les quatre enregistrements branchés (collection GET/POST,
    /// retrait DELETE, entrées GET, état PUT) ; la résolution de l'Owner et la sémantique
    /// des service en aval sont le contrat de `./feeds.rs`, pas de CE fichier. Le segment
    /// littéral `entries` cohabite avec `/feeds/{id}` (même patron que
    /// `/runs/by-key/{run_key}` déclaré avant `/runs/{run_id}`).
    #[tokio::test]
    async fn api_router_expose_les_chemins_feeds() {
        for (methode, uri) in [
            ("GET", "/api/projects/demo/feeds"),
            ("POST", "/api/projects/demo/feeds"),
            ("GET", "/api/projects/demo/feeds/entries"),
            ("PUT", "/api/projects/demo/feeds/entries/9/state"),
            ("DELETE", "/api/projects/demo/feeds/9"),
        ] {
            assert_ne!(
                ask(methode, uri).await,
                StatusCode::NOT_FOUND,
                "{methode} {uri} doit être monté"
            );
        }
    }

    /// Chemins d'usage (./usage.sdd — `@sandbox_usage`, `@project_usage`) montés sur le
    /// router : le refus d'authentification ou de portée en aval est le contrat de
    /// `./usage.rs`, pas de CE fichier.
    #[tokio::test]
    async fn api_router_expose_les_chemins_usage() {
        for uri in [
            "/api/sandboxes/demo/usage",
            "/api/sandboxes/demo/usage?range=24h",
            "/api/projects/demo/usage",
        ] {
            assert_ne!(
                ask("GET", uri).await,
                StatusCode::NOT_FOUND,
                "GET {uri} doit être monté"
            );
        }
    }

    /// Chemins de la clé SSH de l'utilisateur (me.sdd tâche 0.2.0) montés à côté de
    /// `/me` : le refus d'authentification en aval est le contrat de `./me.rs`, pas de
    /// CE fichier.
    #[tokio::test]
    async fn api_router_expose_les_chemins_me_ssh_key() {
        for (methode, uri) in [("GET", "/api/me/ssh-key"), ("POST", "/api/me/ssh-key")] {
            assert_ne!(
                ask(methode, uri).await,
                StatusCode::NOT_FOUND,
                "{methode} {uri} doit être monté"
            );
        }
    }

    /// Route `GET /groups` (./groups.sdd — 31ᵉ enregistrement de la table de
    /// ./mod.sdd) montée sur le router : le refus d'authentification ou de droit en aval
    /// est le contrat de `./groups.rs`, pas de CE fichier.
    #[tokio::test]
    async fn api_router_expose_le_chemin_groups() {
        assert_ne!(
            ask("GET", "/api/groups").await,
            StatusCode::NOT_FOUND,
            "GET /api/groups doit être monté"
        );
    }

    /// Chemins des choix d'agents (`./agent_choices.sdd` — `dsd/app/sessions.md#FR-17`,
    /// `FR-18`) montés sur le router : le refus d'authentification ou la résolution en aval
    /// sont le contrat de `./agent_choices.rs`, pas de CE fichier.
    #[tokio::test]
    async fn api_router_expose_les_chemins_agent_choices() {
        for (methode, uri) in [
            ("GET", "/api/agent-choices"),
            ("PUT", "/api/agent-choices"),
            ("GET", "/api/agent-choices/effective?context=H_project_demo"),
        ] {
            assert_ne!(
                ask(methode, uri).await,
                StatusCode::NOT_FOUND,
                "{methode} {uri} doit être monté"
            );
        }
    }

    /// Chemin `PATCH /api/projects/{name}` (`./projects.sdd`, tâche 0.2.0) monté sur le
    /// router : l'extracteur d'authentification refuse AVANT tout (401) — la méthode
    /// doit être enregistrée, sinon le `MethodRouter` répond 405. La résolution et
    /// les refus 403/404/422 en aval sont le contrat de `./projects.rs`, pas de CE
    /// fichier.
    #[tokio::test]
    async fn api_router_expose_le_patch_projects() {
        assert_eq!(
            ask("PATCH", "/api/projects/p1").await,
            StatusCode::UNAUTHORIZED,
            "PATCH /api/projects/{{name}} doit être monté : l'authentification refuse avant tout"
        );
    }

    /// État de test sur une vraie base SQLite, avec le même montage que la production.
    fn etat_avec_db(db: sea_orm::DatabaseConnection) -> AppState {
        let mut state = test_state();
        state.auth = crate::auth::test_support::test_auth_state_with_db(db);
        state
    }

    /// Cookie de session d'un sujet de test, signé avec la clé de `test_state`.
    async fn cookie_session(db: &sea_orm::DatabaseConnection, subject: &str) -> String {
        miryad_core::users::resolve_user(db, subject, None)
            .await
            .expect("le sujet de test se résout");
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
        .expect("cookie avec paire nom=valeur")
        .to_string()
    }

    /// Requête HTTP de test avec cookie et corps JSON facultatifs.
    async fn appel_api(
        app: &axum::Router,
        method: axum::http::Method,
        uri: &str,
        cookie: Option<&str>,
        corps: Option<serde_json::Value>,
    ) -> axum::response::Response {
        let mut builder = Request::builder().method(method).uri(uri);
        if let Some(cookie) = cookie {
            builder = builder.header("Cookie", cookie);
        }
        let body = match corps {
            Some(corps) => {
                builder = builder.header("Content-Type", "application/json");
                Body::from(corps.to_string())
            }
            None => Body::empty(),
        };
        app.clone()
            .oneshot(builder.body(body).expect("requête valide"))
            .await
            .expect("le routeur répond")
    }

    /// Corps JSON d'une réponse de test.
    async fn corps_json(response: axum::response::Response) -> serde_json::Value {
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("corps lisible");
        serde_json::from_slice(&bytes).expect("corps JSON")
    }

    /// Routeur ACP de test monté sur une base migrée.
    fn routeur_acp(db: &sea_orm::DatabaseConnection) -> axum::Router {
        axum::Router::new()
            .nest("/api", api_router())
            .with_state(etat_avec_db(db.clone()))
    }

    /// Corps de déclaration valide de test.
    fn declaration_valide(nom: &str) -> serde_json::Value {
        serde_json::json!({
            "name": nom,
            "command": "claude-agent-acp",
            "args": [],
            "env": {},
            "nativeTools": true
        })
    }

    /// Scenario: `déclarer et relire` (`./acp_agents.sdd`) — le sujet crée puis relit sa
    /// déclaration ; l'autre sujet ne la voit pas et ne peut pas la supprimer.
    #[tokio::test]
    async fn declarer_et_relire() {
        let db = crate::db::test_support::real_db().await;
        let app = routeur_acp(&db);
        let sujet_a = cookie_session(&db, "sujet-a").await;
        let sujet_b = cookie_session(&db, "sujet-b").await;

        let response = appel_api(
            &app,
            axum::http::Method::POST,
            "/api/acp-agents",
            Some(&sujet_a),
            Some(declaration_valide("claude")),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let creee = corps_json(response).await;
        let id = i32::try_from(
            creee["id"]
                .as_i64()
                .expect("la déclaration rend un identifiant entier"),
        )
        .expect("l'identifiant tient en i32");

        let response = appel_api(
            &app,
            axum::http::Method::GET,
            "/api/acp-agents",
            Some(&sujet_a),
            None,
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            corps_json(response).await,
            serde_json::json!([creee.clone()])
        );

        let response = appel_api(
            &app,
            axum::http::Method::GET,
            "/api/acp-agents",
            Some(&sujet_b),
            None,
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(corps_json(response).await, serde_json::json!([]));

        let response = appel_api(
            &app,
            axum::http::Method::DELETE,
            &format!("/api/acp-agents/{id}"),
            Some(&sujet_b),
            None,
        )
        .await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);

        let response = appel_api(
            &app,
            axum::http::Method::GET,
            "/api/acp-agents",
            Some(&sujet_a),
            None,
        )
        .await;
        assert_eq!(corps_json(response).await, serde_json::json!([creee]));
    }

    /// Scenario: `déclaration invalide` (`./acp_agents.sdd`) — commande vide, nom de
    /// variable invalide puis variable sensible : 422 nommant le champ, aucune écriture.
    #[tokio::test]
    async fn declaration_invalide() {
        let db = crate::db::test_support::real_db().await;
        let app = routeur_acp(&db);
        let cookie = cookie_session(&db, "sujet-a").await;
        let cas = [
            (
                serde_json::json!({
                    "name": "commande-vide",
                    "command": "",
                    "args": [],
                    "env": {},
                    "nativeTools": true
                }),
                "command",
            ),
            (
                serde_json::json!({
                    "name": "variable-invalide",
                    "command": "claude-agent-acp",
                    "args": [],
                    "env": {"A-B": "valeur"},
                    "nativeTools": true
                }),
                "env",
            ),
            (
                serde_json::json!({
                    "name": "variable-sensible",
                    "command": "claude-agent-acp",
                    "args": [],
                    "env": {"ANTHROPIC_API_KEY": "ne-pas-stocker"},
                    "nativeTools": true
                }),
                "env",
            ),
        ];
        for (corps, champ) in cas {
            let response = appel_api(
                &app,
                axum::http::Method::POST,
                "/api/acp-agents",
                Some(&cookie),
                Some(corps),
            )
            .await;
            assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
            let erreur = corps_json(response).await;
            let message = erreur["error"].as_str().expect("erreur textuelle");
            assert!(
                message.contains("VNL-APP-ACP-010"),
                "marqueur absent : {message}"
            );
            assert!(message.contains(champ), "champ {champ} absent : {message}");
        }

        let response = appel_api(
            &app,
            axum::http::Method::GET,
            "/api/acp-agents",
            Some(&cookie),
            None,
        )
        .await;
        assert_eq!(corps_json(response).await, serde_json::json!([]));
    }

    /// Scenario: `nom en double` (`./acp_agents.sdd`) — le doublon du même sujet est un
    /// 409, mais le même nom est autorisé pour un autre sujet.
    #[tokio::test]
    async fn nom_en_double() {
        let db = crate::db::test_support::real_db().await;
        let app = routeur_acp(&db);
        let sujet_a = cookie_session(&db, "sujet-a").await;
        let sujet_b = cookie_session(&db, "sujet-b").await;

        let response = appel_api(
            &app,
            axum::http::Method::POST,
            "/api/acp-agents",
            Some(&sujet_a),
            Some(declaration_valide("claude")),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CREATED);

        let response = appel_api(
            &app,
            axum::http::Method::POST,
            "/api/acp-agents",
            Some(&sujet_a),
            Some(declaration_valide("claude")),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let erreur = corps_json(response).await;
        assert!(
            erreur["error"]
                .as_str()
                .expect("erreur textuelle")
                .contains("VNL-APP-ACP-012")
        );

        let response = appel_api(
            &app,
            axum::http::Method::POST,
            "/api/acp-agents",
            Some(&sujet_b),
            Some(declaration_valide("claude")),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CREATED);
    }

    /// `Raises` : chaque route ACP exige une session ; sans cookie, 401.
    #[tokio::test]
    async fn sans_cookie_401() {
        let db = crate::db::test_support::real_db().await;
        let app = routeur_acp(&db);
        for (method, uri) in [
            (axum::http::Method::GET, "/api/acp-agents"),
            (axum::http::Method::POST, "/api/acp-agents"),
            (axum::http::Method::PUT, "/api/acp-agents/1"),
            (axum::http::Method::DELETE, "/api/acp-agents/1"),
        ] {
            let response = appel_api(&app, method.clone(), uri, None, None).await;
            assert_eq!(
                response.status(),
                StatusCode::UNAUTHORIZED,
                "{method} {uri} sans cookie"
            );
        }
    }

    /// `Exposes` / `Must` : `PUT` modifie la déclaration de l'appelant, rend l'objet
    /// mis à jour, et un identifiant d'autrui reste un 404 sans modification.
    #[tokio::test]
    async fn mise_a_jour_et_isolation() {
        let db = crate::db::test_support::real_db().await;
        let app = routeur_acp(&db);
        let sujet_a = cookie_session(&db, "sujet-a").await;
        let sujet_b = cookie_session(&db, "sujet-b").await;
        let response = appel_api(
            &app,
            axum::http::Method::POST,
            "/api/acp-agents",
            Some(&sujet_a),
            Some(declaration_valide("claude")),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let creee = corps_json(response).await;
        let id = i32::try_from(creee["id"].as_i64().expect("identifiant entier"))
            .expect("identifiant i32");

        let mise_a_jour = serde_json::json!({
            "name": "claude-modifie",
            "command": "claude-agent-acp",
            "args": ["--verbose"],
            "env": {"LANG": "fr_FR.UTF-8"},
            "nativeTools": false
        });
        let response = appel_api(
            &app,
            axum::http::Method::PUT,
            &format!("/api/acp-agents/{id}"),
            Some(&sujet_a),
            Some(mise_a_jour.clone()),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let modifiee = corps_json(response).await;
        assert_eq!(modifiee["name"], mise_a_jour["name"]);
        assert_eq!(modifiee["args"], mise_a_jour["args"]);
        assert_eq!(modifiee["env"], mise_a_jour["env"]);
        assert_eq!(modifiee["nativeTools"], serde_json::json!(false));

        let response = appel_api(
            &app,
            axum::http::Method::PUT,
            &format!("/api/acp-agents/{id}"),
            Some(&sujet_b),
            Some(mise_a_jour),
        )
        .await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);

        let response = appel_api(
            &app,
            axum::http::Method::GET,
            "/api/acp-agents",
            Some(&sujet_a),
            None,
        )
        .await;
        assert_eq!(corps_json(response).await, serde_json::json!([modifiee]));
    }
}
