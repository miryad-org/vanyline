//! Noms des groupes pour les formulaires d'administration — contrat `./groups.sdd` :
//! `GET /api/groups` monté par `./mod.rs` ; le droit d'administrateur est vérifié AVANT
//! toute lecture (403 sinon, même chemin que `./probes.sdd`), sans session 401. Seuls
//! les NOMS sont rendus (ni identifiants, ni membres), triés ; rien n'est créé, modifié
//! ni supprimé, aucun nom absent de la base n'est ajouté.

use axum::{Json, extract::State};
use sea_orm::EntityTrait as _;
use serde::Serialize;

use crate::AppState;
use crate::error::AppError;

/// Réponse de `GET /api/groups` (contrat `./groups.sdd`) : uniquement des noms, triés —
/// ni identifiants, ni membres.
#[derive(Serialize)]
pub struct GroupsResponse {
    /// Noms des groupes connus de la table `miryad_groups`, triés.
    pub groups: Vec<String>,
}

/// Droit d'administrateur — PREMIER geste du handler, avant toute lecture (`Must` de
/// `./groups.sdd`, même chemin que `./probes.sdd`) : un non-administrateur obtient 403.
async fn exiger_admin(
    state: &AppState,
    user: &miryad_core::auth::AuthUser,
) -> Result<(), AppError> {
    let compte =
        miryad_core::users::resolve_user(&state.auth.db, &user.subject, user.email.as_deref())
            .await?;
    if !miryad_core::users::is_admin(&state.auth.db, compte.id).await? {
        return Err(AppError::Forbidden);
    }
    Ok(())
}

/// `GET /api/groups` — noms des groupes connus, triés (contrat `./groups.sdd`) : qu'un
/// administrateur les CHOISISSE (groupes autorisés d'un serveur MCP) au lieu de les
/// deviner. Lecture seule : aucun groupe créé, modifié ou supprimé, aucun nom absent de
/// la base n'est ajouté (`all` est ajouté par le formulaire).
pub async fn handler_list_groups(
    user: miryad_core::auth::AuthUser,
    State(state): State<AppState>,
) -> Result<Json<GroupsResponse>, AppError> {
    exiger_admin(&state, &user).await?;
    let lignes = miryad_core::users::group::Group::find()
        .all(&state.auth.db)
        .await?;
    let mut noms: Vec<String> = lignes.into_iter().map(|ligne| ligne.name).collect();
    noms.sort();
    Ok(Json(GroupsResponse { groups: noms }))
}

#[cfg(test)]
mod tests {
    // Tests des Scenarios de `./groups.sdd` (et du `Must` « sans session 401 ») : base
    // sqlite mémoire migrée (le groupe `admin` y est seedé par la migration
    // `m20260822_000003` de miryad-core), montage reproduisant `../main.rs`. Chaque test
    // porte en commentaire doc le Scenario (ou le point de Must) dont il dérive.
    // Précedent : les tests de `./probes.rs`.

    use axum::Router;
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use tower::ServiceExt;

    use miryad_core::users::group::ensure_group;
    use miryad_core::users::{ADMIN_GROUP_NAME, resolve_user, sync_group_memberships};

    use crate::AppState;
    use crate::auth::test_support::test_auth_state_with_db;
    use crate::db::test_support::real_db;

    /// `AppState` sur la base sqlite mémoire migrée (même forme que les tests de
    /// `./probes.rs`).
    async fn test_state() -> AppState {
        let db = real_db().await;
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
            auth: test_auth_state_with_db(db),
            shared_sandbox_state: crate::ws::sandbox_state::SharedState::new(),
            workflow: None,
            feeds: None,
            widgets: crate::widgets::runtime::WidgetRuntime::pour_tests(),
        }
    }

    /// Cookie de session du sujet `sub` (administrateur si demandé) — même chemin que les
    /// tests de `./probes.rs` : utilisateur résolu, appartenance au groupe, cookie scellé.
    async fn session_cookie(state: &AppState, sujet: &str, admin: bool) -> String {
        let utilisateur = resolve_user(&state.auth.db, sujet, None)
            .await
            .expect("utilisateur résolu");
        if admin {
            sync_group_memberships(
                &state.auth.db,
                utilisateur.id,
                &[ADMIN_GROUP_NAME.to_string()],
            )
            .await
            .expect("groupe admin synchronisé");
        }
        let identite = miryad_core::auth::OidcIdentity {
            id_token: "e30.eyJleHAiOjQxMDI0NDQ4MDB9.signature".to_string(),
            subject: sujet.to_string(),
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

    /// Montage reproduisant `../main.rs` : `nest("/api", api_router())` avec l'état.
    fn monter(state: AppState) -> Router {
        Router::new()
            .nest("/api", crate::api::api_router())
            .with_state(state)
    }

    /// GET sur `/api/groups` avec le cookie donné (cookie absent si `None`) ; statut et
    /// corps bruts.
    async fn demander(app: &Router, cookie: Option<&str>) -> (StatusCode, String) {
        let mut requete = Request::builder().method("GET").uri("/api/groups");
        if let Some(cookie) = cookie {
            requete = requete.header(header::COOKIE, cookie);
        }
        let reponse = app
            .clone()
            .oneshot(requete.body(Body::empty()).expect("requête valide"))
            .await
            .expect("le routeur répond");
        let statut = reponse.status();
        let corps = axum::body::to_bytes(reponse.into_body(), usize::MAX)
            .await
            .expect("corps lisible");
        (statut, String::from_utf8_lossy(&corps).into_owned())
    }

    /// Scenario: `lister les groupes` — avec les groupes `me` et `admin` (seedé par
    /// migration) et un appelant administrateur, `GET /api/groups` rend 200 avec
    /// `{"groups":["admin","me"]}` : noms triés, aucun identifiant ni membre.
    #[tokio::test]
    async fn lister_les_groupes() {
        let state = test_state().await;
        ensure_group(&state.auth.db, "me")
            .await
            .expect("groupe me semé");
        let cookie = session_cookie(&state, "sub-admin", true).await;
        let app = monter(state);

        let (statut, corps) = demander(&app, Some(&cookie)).await;
        assert_eq!(statut, StatusCode::OK, "corps : {corps}");
        let valeur: serde_json::Value = serde_json::from_str(&corps).expect("corps JSON");
        assert_eq!(
            valeur["groups"],
            serde_json::json!(["admin", "me"]),
            "noms des groupes triés, rien d'autre"
        );
    }

    /// Scenario: `non administrateur` — un appelant ordinaire obtient 403 et AUCUN nom de
    /// groupe dans la réponse (le droit est vérifié avant toute lecture).
    #[tokio::test]
    async fn non_administrateur() {
        let state = test_state().await;
        ensure_group(&state.auth.db, "me")
            .await
            .expect("groupe me semé");
        let cookie = session_cookie(&state, "sub-ordinaire", false).await;
        let app = monter(state);

        let (statut, corps) = demander(&app, Some(&cookie)).await;
        assert_eq!(statut, StatusCode::FORBIDDEN, "corps : {corps}");
        assert!(
            corps.contains("VNL-AUTH-004"),
            "403 avec son marqueur : {corps}"
        );
        assert!(
            !corps.contains("admin") && !corps.contains("me"),
            "aucun nom de groupe ne fuit : {corps}"
        );
    }

    /// `Must` de `./groups.sdd` : « sans session 401 » — aucune session, aucune lecture,
    /// 401.
    #[tokio::test]
    async fn sans_session() {
        let state = test_state().await;
        let app = monter(state);

        let (statut, _corps) = demander(&app, None).await;
        assert_eq!(statut, StatusCode::UNAUTHORIZED);
    }
}
