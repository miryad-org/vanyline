use axum::{Json, extract::State};
use serde::Serialize;

use miryad_core::auth::{AuthPrincipal, AuthUser};
use miryad_core::users::resolve_user;

use crate::{AppState, api::owners, error::AppError};

#[derive(Serialize)]
pub struct MeResponse {
    pub email: String,
    pub k8s_owner_name: Option<String>,
}

/// Réponse de `GET`/`POST /api/me/ssh-key` (me.sdd tâche 0.2.0) : la clé
/// publique SSH de l'Owner de l'appelant, lue en `status.ssh_public_key` de sa
/// CR Owner. `null` quand l'appelant n'a pas d'Owner ou que son home n'est pas
/// encore initialisé (la clé peut être enregistrée sur la forge AVANT de cloner
/// un dépôt privé).
#[derive(Serialize)]
pub struct SshKeyResponse {
    /// Clé publique SSH — sérialisée sous la clé JSON `publicKey` (camelCase,
    /// contrat de la tâche 0.2.0) ; `null` explicite hors clé disponible.
    #[serde(rename = "publicKey")]
    pub public_key: Option<String>,
}

pub async fn handler_me(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<MeResponse>, AppError> {
    let db = &state.auth.db;
    let principal_user = resolve_user(db, &user.subject, user.email.as_deref())
        .await
        .map_err(AppError::from)?;
    let k8s_owner_name = owners::resolve_owner_name(&state, principal_user.id).await?;
    Ok(Json(MeResponse {
        email: principal_user.email.unwrap_or_default(),
        k8s_owner_name,
    }))
}

/// Lit `status.ssh_public_key` de la CR Owner `owner_name` — la clé de
/// l'Owner de l'appelant, JAMAIS celle d'un autre (le nom vient du lien
/// résolu de l'appelant, pas d'un paramètre client).
async fn read_ssh_key(state: &AppState, owner_name: &str) -> Result<SshKeyResponse, AppError> {
    let client = crate::k8s::client(state).await?;
    let owner = client.get_owner(owner_name).await?;
    Ok(SshKeyResponse {
        public_key: owner.status.and_then(|status| status.ssh_public_key),
    })
}

/// `GET /api/me/ssh-key` — lecture pure : ne provisionne JAMAIS (aucun
/// `ensure_owner`, aucun appel Kubernetes quand l'appelant n'a pas d'Owner —
/// la clé est alors `null`, état normal pendant l'initialisation du home).
/// Un lien désignant un Owner absent du cluster (404 de l'apiserver) rend
/// également `null` (me.sdd Scenario « lien Owner périmé ») ; toute autre
/// panne Kubernetes reste une erreur.
pub async fn handler_me_ssh_key(
    State(state): State<AppState>,
    user: AuthPrincipal,
) -> Result<Json<SshKeyResponse>, AppError> {
    let principal_user = resolve_user(&state.auth.db, &user.subject, user.email.as_deref())
        .await
        .map_err(AppError::from)?;
    let Some(owner_name) = owners::resolve_owner_name(&state, principal_user.id).await? else {
        return Ok(Json(SshKeyResponse { public_key: None }));
    };
    match read_ssh_key(&state, &owner_name).await {
        Ok(reponse) => Ok(Json(reponse)),
        Err(AppError::K8sNotFound(_)) => Ok(Json(SshKeyResponse { public_key: None })),
        Err(e) => Err(e),
    }
}

/// `POST /api/me/ssh-key` — garantit l'Owner de l'appelant (même chemin que la
/// création d'un projet : `owners::ensure_owner`) puis rend la même forme que
/// le `GET` : la clé peut ainsi être enregistrée sur la forge AVANT de cloner
/// un dépôt privé.
pub async fn handler_me_ssh_key_post(
    State(state): State<AppState>,
    user: AuthPrincipal,
) -> Result<Json<SshKeyResponse>, AppError> {
    let principal_user = resolve_user(&state.auth.db, &user.subject, user.email.as_deref())
        .await
        .map_err(AppError::from)?;
    let owner_name = owners::ensure_owner(&state, principal_user.id, &user).await?;
    Ok(Json(read_ssh_key(&state, &owner_name).await?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Router,
        body::Body,
        http::{Method, Request, StatusCode},
        routing::get,
    };
    use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
    use serde_json::json;
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex, PoisonError};
    use tower::ServiceExt;

    fn test_key() -> cookie::Key {
        cookie::Key::from(&[0u8; 64])
    }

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

    fn make_app(cookie_key: cookie::Key) -> Router {
        let state = AppState {
            config: test_config(),
            cookie_key,
            k8s: Arc::new(tokio::sync::Mutex::new(None)),
            auth: crate::auth::test_support::test_auth_state(),
            shared_sandbox_state: crate::ws::sandbox_state::SharedState::new(),
            workflow: None,
            feeds: None,
            widgets: crate::widgets::runtime::WidgetRuntime::pour_tests(),
        };

        Router::new()
            .route("/me", get(handler_me))
            .route(
                "/me/ssh-key",
                get(handler_me_ssh_key).post(handler_me_ssh_key_post),
            )
            .with_state(state)
    }

    /// `AppState` des routes `/me/ssh-key` : base donnée (réelle ou mock) et
    /// client K8s optionnel injecté dans le cache `k8s` (motif `api/usage.rs`).
    fn ssh_key_state(
        db: sea_orm::DatabaseConnection,
        k8s: Option<vanyline_lib::k8s::VnlK8sClient>,
    ) -> AppState {
        AppState {
            config: test_config(),
            cookie_key: test_key(),
            k8s: Arc::new(tokio::sync::Mutex::new(k8s)),
            auth: crate::auth::test_support::test_auth_state_with_db(db),
            shared_sandbox_state: crate::ws::sandbox_state::SharedState::new(),
            workflow: None,
            feeds: None,
            widgets: crate::widgets::runtime::WidgetRuntime::pour_tests(),
        }
    }

    fn ssh_key_router(state: AppState) -> Router {
        Router::new()
            .route(
                "/me/ssh-key",
                get(handler_me_ssh_key).post(handler_me_ssh_key_post),
            )
            .with_state(state)
    }

    #[tokio::test]
    async fn handler_me_without_cookie_returns_401() {
        let app = make_app(test_key());
        let req = Request::builder().uri("/me").body(Body::empty()).unwrap();
        let resp = app.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    #[test]
    fn me_response_serializes() {
        let with_none = MeResponse {
            email: "test@example.com".to_string(),
            k8s_owner_name: None,
        };
        let json = serde_json::to_value(&with_none).unwrap();
        assert_eq!(json["email"], "test@example.com");
        assert_eq!(json["k8s_owner_name"], json!(null));

        let with_some = MeResponse {
            email: "test@example.com".to_string(),
            k8s_owner_name: Some("owner-abc".to_string()),
        };
        let json = serde_json::to_value(&with_some).unwrap();
        assert_eq!(json["email"], "test@example.com");
        assert_eq!(json["k8s_owner_name"], "owner-abc");
    }

    /// Les deux méthodes de `/api/me/ssh-key` exigent l'identité (me.sdd
    /// `Must` « Exiger l'identité par l'extracteur ») : refus avant le corps du
    /// handler, aucune base ni Kubernetes touché.
    #[tokio::test]
    async fn ssh_key_sans_session_rend_401() {
        let app = ssh_key_router(ssh_key_state(
            crate::auth::test_support::test_auth_state().db,
            None,
        ));
        for methode in [Method::GET, Method::POST] {
            let label = methode.to_string();
            let req = Request::builder()
                .method(methode)
                .uri("/me/ssh-key")
                .body(Body::empty())
                .unwrap();
            let resp = app.clone().oneshot(req).await.unwrap();
            assert_eq!(
                resp.status(),
                StatusCode::UNAUTHORIZED,
                "{label} /me/ssh-key sans identité"
            );
        }
    }

    // ── Apiserver simulé avec état (Scenario « clé publique de l'utilisateur ») ──

    /// Namespace d'application du client K8s simulé (motif `api/usage.rs`).
    const APP_NS: &str = "vnl-app";
    /// Préfixe des API groupées vanyline.
    const APIS: &str = "/apis/vanyline.solidite.fr/v1alpha1/namespaces";

    /// Clés distinctes des deux Owners du Scenario — « jamais celle d'un autre ».
    const CLE_ALICE: &str = "ssh-ed25519 AAAAalice alice@vanyline";
    const CLE_BOB: &str = "ssh-ed25519 AAAAbob bob@vanyline";

    /// Apiserver simulé AVEC ÉTAT (motif `api/usage.rs` — `kube::Client::new`
    /// sur `tower::service_fn`) : les CR Owner sont stockées par nom et
    /// MUTABLES entre les phases du Scenario (« home initialisé »), chaque
    /// requête est enregistrée (`METHODE chemin`). POST sur la collection
    /// Owners stocke le CR reçu ; GET sur un Owner nommé le sert (404 sinon).
    struct ApiserverSimule {
        owners: Arc<Mutex<BTreeMap<String, serde_json::Value>>>,
        requetes: Arc<Mutex<Vec<String>>>,
    }

    impl ApiserverSimule {
        fn demarrer() -> (Self, kube::Client) {
            let srv = Self {
                owners: Arc::new(Mutex::new(BTreeMap::new())),
                requetes: Arc::new(Mutex::new(Vec::new())),
            };
            let service = tower::service_fn({
                let owners = Arc::clone(&srv.owners);
                let requetes = Arc::clone(&srv.requetes);
                move |req: http::Request<kube::client::Body>| {
                    let owners = Arc::clone(&owners);
                    let requetes = Arc::clone(&requetes);
                    async move {
                        let (parts, body) = req.into_parts();
                        let methode = parts.method;
                        let chemin = parts.uri.path().to_string();
                        requetes
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .push(format!("{methode} {chemin}"));
                        let reponse = servir(&owners, methode, &chemin, body).await;
                        Ok::<_, std::convert::Infallible>(reponse)
                    }
                }
            });
            (srv, kube::Client::new(service, APP_NS))
        }

        /// « Home initialisé » : le contrôle a posé `status.sshPublicKey` sur
        /// la CR de l'Owner.
        fn set_ssh_key(&self, owner: &str, cle: &str) {
            let mut owners = self.owners.lock().unwrap_or_else(PoisonError::into_inner);
            let cr = owners
                .get_mut(owner)
                .unwrap_or_else(|| panic!("Owner {owner} créé par le POST préalable"));
            cr["status"] = json!({ "sshPublicKey": cle });
        }

        fn requetes(&self) -> Vec<String> {
            self.requetes
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }

        fn owner(&self, nom: &str) -> Option<serde_json::Value> {
            self.owners
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(nom)
                .cloned()
        }
    }

    async fn servir(
        owners: &Mutex<BTreeMap<String, serde_json::Value>>,
        methode: Method,
        chemin: &str,
        body: kube::client::Body,
    ) -> http::Response<kube::client::Body> {
        if methode == Method::POST && chemin == format!("{APIS}/{APP_NS}/owners") {
            let bytes = body.collect_bytes().await.expect("body créable");
            let cr: serde_json::Value = serde_json::from_slice(&bytes).expect("CR Owner JSON");
            let nom = cr["metadata"]["name"]
                .as_str()
                .expect("nom de l'Owner présent")
                .to_string();
            owners
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(nom, cr.clone());
            return reponse_200(&cr);
        }
        if methode == Method::GET
            && let Some(nom) = chemin.strip_prefix(&format!("{APIS}/{APP_NS}/owners/"))
        {
            let garde = owners.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(cr) = garde.get(nom) {
                return reponse_200(cr);
            }
        }
        reponse_404(chemin)
    }

    fn reponse_200(corps: &serde_json::Value) -> http::Response<kube::client::Body> {
        let bytes = serde_json::to_vec(corps).expect("JSON sérialisable");
        http::Response::new(kube::client::Body::from(bytes))
    }

    fn reponse_404(ressource: &str) -> http::Response<kube::client::Body> {
        let corps = json!({
            "kind": "Status",
            "apiVersion": "v1",
            "status": "Failure",
            "message": format!("{ressource} not found"),
            "reason": "NotFound",
            "code": 404,
        });
        let bytes = serde_json::to_vec(&corps).expect("JSON sérialisable");
        http::Response::builder()
            .status(404)
            .body(kube::client::Body::from(bytes))
            .expect("réponse valide")
    }

    async fn corps_json(resp: axum::response::Response) -> serde_json::Value {
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .expect("corps lisible");
        serde_json::from_slice(&bytes).expect("corps JSON")
    }

    async fn requete_ssh_key(
        app: Router,
        methode: Method,
        token: &str,
    ) -> axum::response::Response {
        app.oneshot(
            Request::builder()
                .method(methode)
                .uri("/me/ssh-key")
                .header("Authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
    }

    /// Scenario: « clé publique de l'utilisateur » (me.sdd tâche 0.2.0) —
    /// `null` sans Owner (GET ne provisionne RIEN), `null` après `POST`
    /// (Owner garanti, home pas encore initialisé), puis SA clé publique une
    /// fois le home initialisé — jamais celle d'un autre.
    /// Scenario: « lien Owner périmé » (me.sdd) — le lien de l'appelante désigne
    /// un Owner absent du cluster (404 de l'apiserver) : `GET /api/me/ssh-key`
    /// rend `200 { "publicKey": null }`, un lien périmé est un état normal du
    /// GET, pas une erreur.
    #[tokio::test]
    async fn lien_owner_perime_rend_public_key_null() {
        use sea_orm::ActiveModelTrait;
        use sea_orm::ActiveValue::{NotSet, Set};

        let db = crate::db::test_support::real_db().await;
        let alice = miryad_core::users::resolve_user(&db, "alice", Some("alice@example.com"))
            .await
            .expect("alice est résolue");
        let jeton_alice = miryad_core::auth::issue_token(
            &db,
            "alice",
            "test",
            None,
            crate::auth::test_support::TEST_TOKEN_PEPPER,
        )
        .await
        .expect("jeton alice émis")
        .token;

        // Lien vers un Owner que l'apiserver ne connaît pas (supprimé côté cluster).
        crate::db::entities::owner_links::ActiveModel {
            id: NotSet,
            user_id: Set(alice.id),
            k8s_owner_name: Set(Some("fantome".to_string())),
        }
        .insert(&db)
        .await
        .expect("lien Owner périmé semé");

        // Apiserver vidé : `GET …/owners/fantome` répond 404 (NotFound).
        let (_serveur, client) = ApiserverSimule::demarrer();
        let k8s = vanyline_lib::k8s::VnlK8sClient::from_client(client, APP_NS.to_string());
        let app = ssh_key_router(ssh_key_state(db, Some(k8s)));

        let resp = requete_ssh_key(app, Method::GET, &jeton_alice).await;
        assert_eq!(
            resp.status(),
            StatusCode::OK,
            "un lien Owner périmé n'est pas une erreur"
        );
        assert_eq!(corps_json(resp).await, json!({ "publicKey": null }));
    }

    #[tokio::test]
    async fn cle_publique_de_utilisateur() {
        let db = crate::db::test_support::real_db().await;
        let alice = miryad_core::users::resolve_user(&db, "alice", Some("alice@example.com"))
            .await
            .expect("alice est résolue");
        let jeton_alice = miryad_core::auth::issue_token(
            &db,
            "alice",
            "test",
            None,
            crate::auth::test_support::TEST_TOKEN_PEPPER,
        )
        .await
        .expect("jeton alice émis")
        .token;
        let jeton_bob = miryad_core::auth::issue_token(
            &db,
            "bob",
            "test",
            None,
            crate::auth::test_support::TEST_TOKEN_PEPPER,
        )
        .await
        .expect("jeton bob émis")
        .token;

        let (serveur, client) = ApiserverSimule::demarrer();
        let k8s = vanyline_lib::k8s::VnlK8sClient::from_client(client, APP_NS.to_string());
        let app = ssh_key_router(ssh_key_state(db.clone(), Some(k8s)));

        // Phase 1 — utilisateur SANS Owner : GET rend `null`, ne provisionne
        // rien (aucune ligne de lien, ZÉRO requête Kubernetes).
        let resp = requete_ssh_key(app.clone(), Method::GET, &jeton_alice).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(corps_json(resp).await, json!({ "publicKey": null }));
        let lien = crate::db::entities::owner_links::Entity::find()
            .filter(crate::db::entities::owner_links::Column::UserId.eq(alice.id))
            .one(&db)
            .await
            .expect("lecture du lien");
        assert!(lien.is_none(), "GET ne crée aucun lien Owner");
        assert!(
            serveur.requetes().is_empty(),
            "GET sans Owner ne touche jamais Kubernetes : {:?}",
            serveur.requetes()
        );

        // Phase 2 — POST : garantit l'Owner (même chemin que la création d'un
        // projet : sonde GET 404 puis création), rend la même forme — la clé
        // reste `null` tant que le home n'est pas initialisé.
        let resp = requete_ssh_key(app.clone(), Method::POST, &jeton_alice).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(corps_json(resp).await, json!({ "publicKey": null }));
        let lien = crate::db::entities::owner_links::Entity::find()
            .filter(crate::db::entities::owner_links::Column::UserId.eq(alice.id))
            .one(&db)
            .await
            .expect("lecture du lien")
            .expect("POST pose le lien Owner");
        assert_eq!(lien.k8s_owner_name.as_deref(), Some("alice"));
        let requetes = serveur.requetes();
        assert!(
            requetes.contains(&format!("GET {APIS}/{APP_NS}/owners/alice")),
            "sonde d'existence de l'Owner : {requetes:?}"
        );
        assert!(
            requetes.contains(&format!("POST {APIS}/{APP_NS}/owners")),
            "création de l'Owner : {requetes:?}"
        );
        let cr = serveur.owner("alice").expect("CR Owner stockée");
        assert!(
            cr.get("status").is_none(),
            "la CR créée n'a pas de statut : la clé reste null — {cr}"
        );

        // Phase 3 — home initialisé : le contrôle a posé la clé au statut, le
        // GET la rend.
        serveur.set_ssh_key("alice", CLE_ALICE);
        let resp = requete_ssh_key(app.clone(), Method::GET, &jeton_alice).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            corps_json(resp).await,
            json!({ "publicKey": CLE_ALICE }),
            "la clé publique de l'appelante"
        );

        // « Jamais celle d'un autre » : bob a son propre Owner et sa propre clé.
        let resp = requete_ssh_key(app.clone(), Method::POST, &jeton_bob).await;
        assert_eq!(resp.status(), StatusCode::OK);
        serveur.set_ssh_key("bob", CLE_BOB);
        let resp = requete_ssh_key(app.clone(), Method::GET, &jeton_bob).await;
        assert_eq!(
            corps_json(resp).await,
            json!({ "publicKey": CLE_BOB }),
            "bob reçoit SA clé"
        );
        let resp = requete_ssh_key(app, Method::GET, &jeton_alice).await;
        assert_eq!(
            corps_json(resp).await,
            json!({ "publicKey": CLE_ALICE }),
            "alice ne reçoit JAMAIS la clé de bob"
        );
    }
}
