//! Résolution du tableau effectif d'un écran (`FR-2`, `DEC-5`) — contrat : `./resolve.sdd`.
//! La SEULE route HTTP propre à la Solution : lecture seule, jamais d'écriture ; la
//! résolution ne 404 JAMAIS (le défaut est toujours là, `AC-2`). Montée 0.5.0 : la résolution
//! est celle de `miryad_core::dashboards::resolve` — l'app traduit les noms que connaît le
//! navigateur en la chaîne `screen` de la crate, et la propriété du projet ou de la sandbox
//! nommés est vérifiée AVANT l'appel (`Must` de `./resolve.sdd`).

use axum::{
    Json,
    extract::{Query, State},
};
use miryad_core::auth::AuthUser;
use serde::Deserialize;

use super::screen::Screen;
use crate::AppState;
use crate::error::AppError;

/// Paramètres de `GET /api/dashboards/resolve` : `scope` requis (absent → 400 par la
/// désérialisation axum, hors contrat de marqueur ici) ; `project`/`sandbox` ignorés hors de
/// leur écran. Les écrans sont désignés par NOM (`./resolve.sdd`, `Accepts`).
#[derive(Debug, Deserialize)]
pub struct ResolveQuery {
    /// Écran résolu : `"home"`, `"project"` ou `"sandbox"` (sinon `VNL-APP-DSH-010`).
    pub scope: String,
    /// Nom du projet (écran projet ; ignoré ailleurs).
    #[serde(default)]
    pub project: Option<String>,
    /// Nom K8s de la sandbox (écran sandbox ; ignoré ailleurs).
    #[serde(default)]
    pub sandbox: Option<String>,
}

/// `GET /api/dashboards/resolve` (`./resolve.sdd`) : personnalisation `custom` de l'APPELANT
/// sur cet écran, sinon le défaut livré. Ne résout jamais sur un `owner_id` de requête,
/// n'écrit jamais, ne 404 jamais. La réponse est le [`miryad_core::dashboards::Resolved`] de
/// la crate : `screen` remplace `scope`, `project` et `sandbox`.
pub async fn handler_resolve(
    user: AuthUser,
    Query(query): Query<ResolveQuery>,
    state: State<AppState>,
) -> Result<Json<miryad_core::dashboards::Resolved>, AppError> {
    // Identité de l'APPELANT (jamais un owner_id de requête) — motif de
    // `../../api/workflows.rs`.
    let appelant =
        miryad_core::users::resolve_user(&state.auth.db, &user.subject, user.email.as_deref())
            .await?;
    // Traduction des noms d'écran en la chaîne `screen` de la crate — propriété du projet ou
    // de la sandbox vérifiée AVANT l'appel (`Must` de `./resolve.sdd`).
    let ecran = ecran_de(&state.auth.db, appelant.id, query).await?;
    // Résolution de la crate : la ligne `custom` de l'appelant sur cet écran, sinon le défaut
    // livré. Une ligne stockée devenue invalide se VOIT — 500 citant le code `MRD-DASHBOARDS-*`,
    // jamais un repli silencieux sur le défaut (`Raises` de `./resolve.sdd`).
    let resolu = miryad_core::dashboards::resolve(&state.auth.db, appelant.id, &ecran)
        .await
        .map_err(super::echec_crate)?;
    Ok(Json(resolu))
}

/// Écran demandé, traduit en la chaîne `screen` de la crate sous l'identité de l'appelant
/// (`Handles` de `./resolve.sdd`). `VNL-APP-DSH-010` pour un scope inconnu, un paramètre
/// absent ou vide, ou un projet / une sandbox qui ne sont pas ceux de l'appelant.
///
/// # Errors
///
/// [`AppError::DashboardScreenInvalid`] (400) ou panne de base (`../error.rs`).
async fn ecran_de(
    db: &sea_orm::DatabaseConnection,
    owner: i32,
    query: ResolveQuery,
) -> Result<String, AppError> {
    match query.scope.as_str() {
        "home" => Ok(Screen::Home.to_string()),
        "project" => {
            let nom = non_vide(query.project).ok_or_else(ecran_impossible)?;
            let id = projet_de(db, owner, &nom).await?;
            Ok(Screen::Project(id).to_string())
        }
        "sandbox" => {
            let nom = non_vide(query.sandbox).ok_or_else(ecran_impossible)?;
            // La vue de sandbox est celle de son PROJET : la clé d'écran est le projet de la
            // sandbox (`./resolve.sdd`, `Accepts`).
            let (id, _) = projet_de_sandbox(db, owner, &nom).await?;
            Ok(Screen::Sandbox(id).to_string())
        }
        _ => Err(ecran_impossible()),
    }
}

/// Identifiant du projet `nom` de l'appelant ; `VNL-APP-DSH-010` s'il n'existe pas pour lui.
async fn projet_de(
    db: &sea_orm::DatabaseConnection,
    owner: i32,
    nom: &str,
) -> Result<i32, AppError> {
    use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

    use crate::db::entities::projects::{Column, Entity};

    Entity::find()
        .filter(Column::OwnerId.eq(owner))
        .filter(Column::Name.eq(nom))
        .one(db)
        .await?
        .map(|projet| projet.id)
        .ok_or_else(ecran_impossible)
}

/// Projet (identifiant et nom) de la sandbox `nom` de l'appelant (`./resolve.sdd` : la vue de
/// sandbox est celle de son projet, déduit d'elle). `VNL-APP-DSH-010` si la sandbox n'existe
/// pas pour lui.
async fn projet_de_sandbox(
    db: &sea_orm::DatabaseConnection,
    owner: i32,
    nom: &str,
) -> Result<(i32, String), AppError> {
    use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

    use crate::db::entities::{
        projects,
        sandboxes::{Column, Entity},
    };

    // Clé = nom K8s de la CR (`cr_name`), unique par propriétaire : jamais ambigu.
    let sandbox = Entity::find()
        .filter(Column::OwnerId.eq(owner))
        .filter(Column::CrName.eq(nom))
        .one(db)
        .await?
        .ok_or_else(ecran_impossible)?;
    let projet = projects::Entity::find_by_id(sandbox.project_id)
        .one(db)
        .await?
        .ok_or_else(ecran_impossible)?;
    Ok((projet.id, projet.name))
}

/// Écran impossible et scope inconnu : `VNL-APP-DSH-010` (400, `DashboardScreenInvalid`), message
/// fixe sans valeur de la requête.
fn ecran_impossible() -> AppError {
    AppError::DashboardScreenInvalid
}

/// Le paramètre d'écran, `Some` seulement s'il est présent et non vide.
fn non_vide(value: Option<String>) -> Option<String> {
    value.filter(|v| !v.is_empty())
}

// ---------------------------------------------------------------------------
// Tests — montée 0.5.0 (`./resolve.sdd`, Scenario sur la résolution de la crate)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use axum::routing::get;
    use miryad_core::dashboards::DashboardDefaults as _;
    use miryad_core::users::resolve_user;
    use sea_orm::{ActiveValue::NotSet, ConnectionTrait, EntityTrait, Set, Statement};
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use crate::db::test_support::real_db;

    /// `AppState` de test (même forme que `test_state` de `../../main.rs`) sur base réelle.
    fn state_with(db: sea_orm::DatabaseConnection) -> AppState {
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
            auth: crate::auth::test_support::test_auth_state_with_db(db),
            shared_sandbox_state: crate::ws::sandbox_state::SharedState::new(),
            workflow: None,
            feeds: None,
            widgets: crate::widgets::runtime::WidgetRuntime::pour_tests(),
        }
    }

    /// Crée l'utilisateur `subject` (via `resolve_user`, source de l'identité) et rend son
    /// cookie de session (même clé que `test_auth_state_with_db`).
    async fn session_cookie(state: &AppState, subject: &str) -> String {
        resolve_user(&state.auth.db, subject, None)
            .await
            .expect("l'utilisateur se résout");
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
        .expect("le cookie porte un couple nom=valeur")
        .to_string()
    }

    /// Le routeur de test : la route de résolution et le CRUD générique de la ressource
    /// `dashboards` de la crate (montée identique à `../../main.sdd`).
    fn router(state: AppState) -> Router {
        Router::new()
            .route("/api/dashboards/resolve", get(handler_resolve))
            .merge(miryad_core::rest::resource_router::<
                miryad_core::dashboards::entity::Entity,
                AppState,
            >())
            .with_state(state)
    }

    /// Résolution authentifiée : rend le couple (statut, corps JSON).
    async fn resolve(app: &Router, cookie: &str, query: &str) -> (StatusCode, serde_json::Value) {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/dashboards/resolve?{query}"))
                    .header("Cookie", cookie)
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur répond");
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .expect("le corps se lit");
        let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
        (status, json)
    }

    /// Projet `name` de `owner` créé pour le test (identifiant de la clé d'écran).
    async fn projet_de_test(db: &sea_orm::DatabaseConnection, owner: i32, name: &str) -> i32 {
        crate::db::entities::projects::Entity::insert(crate::db::entities::projects::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            name: Set(name.to_string()),
            missing_since: NotSet,
            created_at: NotSet,
        })
        .exec(db)
        .await
        .expect("le projet s'insère")
        .last_insert_id
    }

    /// Sandbox `name` de `project` pour `owner` (fixture) : `cr_name` = `name`, nom affiché
    /// préfixé `n-` (jamais une clé).
    async fn sandbox_de_test(
        db: &sea_orm::DatabaseConnection,
        owner: i32,
        project: i32,
        name: &str,
    ) -> i32 {
        crate::db::entities::sandboxes::Entity::insert(
            crate::db::entities::sandboxes::ActiveModel {
                id: NotSet,
                owner_id: Set(owner),
                project_id: Set(project),
                name: Set(format!("n-{name}")),
                cr_name: Set(name.to_string()),
                missing_since: NotSet,
                created_at: NotSet,
            },
        )
        .exec(db)
        .await
        .expect("la sandbox s'insère")
        .last_insert_id
    }

    /// `AuthPrincipal` pour les hooks — la couche ressource n'est pas empruntée ici, le
    /// propriétaire est posé colonne par colonne.
    fn principal(subject: &str) -> miryad_core::auth::AuthPrincipal {
        miryad_core::auth::AuthPrincipal {
            subject: subject.to_string(),
            email: None,
            preferred_username: None,
            source: miryad_core::auth::PrincipalSource::ApiToken { token_id: 1 },
        }
    }

    /// Un `body` valide de deux widgets (`markdown` exige `text` — schéma du type générique ;
    /// `chat` config objet vide).
    fn corps_valide() -> miryad_core::dashboards::DashboardBody {
        use miryad_core::dashboards::{DashboardBody, Layout, Widget};
        DashboardBody {
            layout: Layout { columns: 12 },
            widgets: vec![
                Widget {
                    id: "w-note".to_string(),
                    widget_type: "markdown".to_string(),
                    config: json!({ "text": "perso" }),
                    x: 0,
                    y: 0,
                    w: 6,
                    h: 4,
                },
                Widget {
                    id: "w-chat".to_string(),
                    widget_type: "chat".to_string(),
                    config: json!({}),
                    x: 6,
                    y: 0,
                    w: 6,
                    h: 4,
                },
            ],
        }
    }

    /// Insère une ligne `custom` de `subject` sur `ecran`, EN EXERCANT LE HOOK de l'entité
    /// (le chemin de création contracté, pas un contournement). Le hook valide contre le
    /// registre configuré : la configuration de la crate doit être posée au préalable.
    async fn insert_custom_hook(
        db: &sea_orm::DatabaseConnection,
        subject: &str,
        ecran: &str,
    ) -> i32 {
        use miryad_core::dashboards::entity::{ActiveModel, Entity};
        use miryad_core::resource::MiryadResource;
        crate::dashboards::configuration_garantie();
        let owner = resolve_user(db, subject, None).await.expect("user").id;
        let active = ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            screen: Set(ecran.to_string()),
            kind: Set("custom".to_string()),
            title: Set("Mon tableau".to_string()),
            body: Set(corps_valide()),
            created_at: NotSet,
            updated_at: NotSet,
        };
        let active = Entity::before_create(db, active, &principal(subject))
            .await
            .expect("le hook accepte la définition valide");
        Entity::insert(active)
            .exec(db)
            .await
            .expect("la ligne s'insère")
            .last_insert_id
    }

    /// Pose une ligne EN DIRECT sur `miryad_dashboards` (hook non exercé : la forme de la
    /// définition est libre, seul l'écran et le propriétaire comptent) — sert à poser la ligne
    /// d'autrui SUR l'écran de l'appelant.
    async fn semer_ligne(db: &sea_orm::DatabaseConnection, owner: i32, ecran: &str) {
        use miryad_core::dashboards::entity::{ActiveModel, Entity};
        let maintenant = chrono::Utc::now();
        Entity::insert(ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            screen: Set(ecran.to_string()),
            kind: Set("custom".to_string()),
            title: Set("Tableau".to_string()),
            body: Set(corps_valide()),
            created_at: Set(maintenant),
            updated_at: Set(maintenant),
        })
        .exec(db)
        .await
        .expect("la ligne s'insère");
    }

    /// Scenario: `sans personnalisation, le défaut` — 200, `origin: "default"`, `dashboard.id`
    /// nul, `screen` = `project/<id>`, widgets du défaut livré.
    #[tokio::test]
    async fn sans_personnalisation_le_defaut_est_rendu() {
        crate::dashboards::configuration_garantie();
        let state = state_with(real_db().await);
        let cookie = session_cookie(&state, "alice").await;
        let alice = resolve_user(&state.auth.db, "alice", None)
            .await
            .expect("alice")
            .id;
        let p1 = projet_de_test(&state.auth.db, alice, "p1").await;
        let app = router(state);

        let (status, json) = resolve(&app, &cookie, "scope=project&project=p1").await;
        assert_eq!(status, StatusCode::OK, "{json}");
        assert_eq!(json["origin"], json!("default"));
        assert_eq!(json["dashboard"]["id"], Value::Null);
        let ecran = format!("project/{p1}");
        assert_eq!(
            json["dashboard"]["screen"],
            json!(ecran),
            "`screen` remplace `scope`/`project`/`sandbox`"
        );
        let defaut = crate::dashboards::defaults::DefaultDashboards::new(true)
            .default_for(&ecran)
            .expect("défaut projet");
        let rendus: Vec<String> = json["dashboard"]["widgets"]
            .as_array()
            .expect("widgets")
            .iter()
            .map(|w| w["type"].as_str().expect("type").to_string())
            .collect();
        assert_eq!(
            rendus,
            defaut
                .widgets
                .iter()
                .map(|w| w.widget_type.clone())
                .collect::<Vec<_>>(),
            "les widgets du défaut livré, dans son ordre"
        );
    }

    /// Scenario: `la personnalisation de l'appelant prime` — `origin: "custom"`, l'identifiant
    /// de la ligne et ses widgets SEULS (aucun widget du défaut ajouté).
    #[tokio::test]
    async fn la_personnalisation_de_l_appelant_prime() {
        crate::dashboards::configuration_garantie();
        let state = state_with(real_db().await);
        let cookie = session_cookie(&state, "alice").await;
        let alice = resolve_user(&state.auth.db, "alice", None)
            .await
            .expect("alice")
            .id;
        let p1 = projet_de_test(&state.auth.db, alice, "p1").await;
        let ecran = format!("project/{p1}");
        let id = insert_custom_hook(&state.auth.db, "alice", &ecran).await;
        let app = router(state);

        let (status, json) = resolve(&app, &cookie, "scope=project&project=p1").await;
        assert_eq!(status, StatusCode::OK, "{json}");
        assert_eq!(json["origin"], json!("custom"));
        assert_eq!(json["dashboard"]["id"], json!(id));
        assert_eq!(json["dashboard"]["screen"], json!(ecran));
        let rendus: Vec<String> = json["dashboard"]["widgets"]
            .as_array()
            .expect("widgets")
            .iter()
            .map(|w| w["id"].as_str().expect("id").to_string())
            .collect();
        assert_eq!(
            rendus,
            ["w-note", "w-chat"],
            "les widgets de la ligne seuls"
        );
    }

    /// Scenario: `la vue de sandbox est celle du projet` — la personnalisation écrite sur
    /// `sandbox/<id du projet>` s'applique aux DEUX sandboxes du projet ; `screen` vaut
    /// `sandbox/<id>`.
    #[tokio::test]
    async fn la_vue_de_sandbox_est_celle_du_projet() {
        crate::dashboards::configuration_garantie();
        let state = state_with(real_db().await);
        let cookie = session_cookie(&state, "alice").await;
        let alice = resolve_user(&state.auth.db, "alice", None)
            .await
            .expect("alice")
            .id;
        let p1 = projet_de_test(&state.auth.db, alice, "p1").await;
        sandbox_de_test(&state.auth.db, alice, p1, "s1").await;
        sandbox_de_test(&state.auth.db, alice, p1, "s2").await;
        let ecran = format!("sandbox/{p1}");
        insert_custom_hook(&state.auth.db, "alice", &ecran).await;
        let app = router(state);

        for sandbox in ["s1", "s2"] {
            let (status, json) =
                resolve(&app, &cookie, &format!("scope=sandbox&sandbox={sandbox}")).await;
            assert_eq!(status, StatusCode::OK, "{sandbox} : {json}");
            assert_eq!(
                json["origin"],
                json!("custom"),
                "la personnalisation du projet depuis {sandbox}"
            );
            assert_eq!(json["dashboard"]["screen"], json!(ecran));
            let rendus: Vec<String> = json["dashboard"]["widgets"]
                .as_array()
                .expect("widgets")
                .iter()
                .map(|w| w["id"].as_str().expect("id").to_string())
                .collect();
            assert_eq!(
                rendus,
                ["w-note", "w-chat"],
                "même personnalisation pour {sandbox}"
            );
        }
    }

    /// Scenario: `la personnalisation d'autrui est invisible` — la ligne d'un autre utilisateur
    /// POSÉE SUR LE MÊME ÉCRAN de l'appelant ne filtre pas : `origin: "default"`.
    #[tokio::test]
    async fn la_personnalisation_d_autrui_est_invisible() {
        crate::dashboards::configuration_garantie();
        let state = state_with(real_db().await);
        let cookie = session_cookie(&state, "alice").await;
        let alice = resolve_user(&state.auth.db, "alice", None)
            .await
            .expect("alice")
            .id;
        let p1 = projet_de_test(&state.auth.db, alice, "p1").await;
        let ben = resolve_user(&state.auth.db, "ben", None)
            .await
            .expect("ben")
            .id;
        // La ligne de ben porte l'écran D'ALICE : seul le filtre propriétaire la rend invisible.
        semer_ligne(&state.auth.db, ben, &format!("project/{p1}")).await;
        let app = router(state);

        let (status, json) = resolve(&app, &cookie, "scope=project&project=p1").await;
        assert_eq!(status, StatusCode::OK, "{json}");
        assert_eq!(
            json["origin"],
            json!("default"),
            "la ligne d'autrui est invisible (filtre owner, AC-6 inverse)"
        );
    }

    /// Scenario: `écran impossible` — scope inconnu, paramètre absent ou vide, projet ou sandbox
    /// d'autrui : 400 `VNL-APP-DSH-010` à chaque fois, sans révéler qu'une ressource d'autrui
    /// existe (jamais le défaut en repli).
    #[tokio::test]
    async fn ecran_impossible() {
        crate::dashboards::configuration_garantie();
        let state = state_with(real_db().await);
        let cookie = session_cookie(&state, "alice").await;
        let alice = resolve_user(&state.auth.db, "alice", None)
            .await
            .expect("alice")
            .id;
        projet_de_test(&state.auth.db, alice, "p1").await;
        let ben = resolve_user(&state.auth.db, "ben", None)
            .await
            .expect("ben")
            .id;
        let pb = projet_de_test(&state.auth.db, ben, "pb").await;
        sandbox_de_test(&state.auth.db, ben, pb, "sb-ben").await;
        let app = router(state);

        for query in [
            "scope=project",
            "scope=project&project=",
            "scope=project&project=pb",
            "scope=sandbox&sandbox=sb-ben",
            "scope=global",
        ] {
            let (status, json) = resolve(&app, &cookie, query).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{query} : {json}");
            assert!(
                json["error"]
                    .as_str()
                    .is_some_and(|e| e.contains("VNL-APP-DSH-010")),
                "le marqueur 010 doit être rendu pour {query}, obtenu {json}"
            );
        }
    }

    /// Le nom d'une sandbox est son nom K8s (`cr_name`), jamais le nom affiché (`Accepts`).
    #[tokio::test]
    async fn la_sandbox_se_resout_par_son_nom_k8s() {
        crate::dashboards::configuration_garantie();
        let state = state_with(real_db().await);
        let cookie = session_cookie(&state, "alice").await;
        let alice = resolve_user(&state.auth.db, "alice", None)
            .await
            .expect("alice")
            .id;
        let p1 = projet_de_test(&state.auth.db, alice, "p1").await;
        sandbox_de_test(&state.auth.db, alice, p1, "p1-main").await;
        let app = router(state);
        let (status, json) = resolve(&app, &cookie, "scope=sandbox&sandbox=p1-main").await;
        assert_eq!(status, StatusCode::OK, "{json}");
        assert_eq!(json["dashboard"]["screen"], json!(format!("sandbox/{p1}")));
        let (status, json) = resolve(&app, &cookie, "scope=sandbox&sandbox=n-p1-main").await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "le nom affiché n'est pas une clé : {json}"
        );
    }

    /// `Must` de `./resolve.sdd` (voie générique) : supprimer la personnalisation par
    /// `DELETE /api/v1/dashboards/{id}` (`resource_router` de la crate, bout en bout) fait
    /// revenir la résolution au défaut — `AC-3`.
    #[tokio::test]
    async fn rendre_les_defauts_revient_au_defaut() {
        crate::dashboards::configuration_garantie();
        let state = state_with(real_db().await);
        let cookie = session_cookie(&state, "alice").await;
        let alice = resolve_user(&state.auth.db, "alice", None)
            .await
            .expect("alice")
            .id;
        let p1 = projet_de_test(&state.auth.db, alice, "p1").await;
        let id = insert_custom_hook(&state.auth.db, "alice", &format!("project/{p1}")).await;
        let app = router(state);

        let (status, json) = resolve(&app, &cookie, "scope=project&project=p1").await;
        assert_eq!(status, StatusCode::OK, "{json}");
        assert_eq!(json["origin"], json!("custom"), "avant : personnalisée");

        let supprime = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("DELETE")
                    .uri(format!("/api/v1/dashboards/{id}"))
                    .header("Cookie", &cookie)
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur répond");
        assert!(
            supprime.status().is_success(),
            "la suppression générique réussit : {}",
            supprime.status()
        );

        let (status, json) = resolve(&app, &cookie, "scope=project&project=p1").await;
        assert_eq!(status, StatusCode::OK, "{json}");
        assert_eq!(json["origin"], json!("default"), "AC-3 bout en bout");
    }

    /// `Raises` de `./resolve.sdd` : une ligne stockée devenue invalide se VOIT — 500 citant le
    /// code `MRD-DASHBOARDS-001`, marqueur journalisé en error, JAMAIS un repli silencieux sur
    /// le défaut. Insertion en contournant le hook (SQL brut de test), 25 widgets. Test
    /// synchrone à runtime injecté pour pouvoir capturer les traces (`with_default` synchrone,
    /// motif de l'ancien `./resolve.rs`).
    #[test]
    fn une_ligne_stockee_corrompue_est_visible() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime de test");
        let (journaux, (status, json)) = capture_logs(|| {
            runtime.block_on(async {
                use miryad_core::dashboards::{DashboardBody, Layout, Widget};
                let db = real_db().await;
                crate::dashboards::configuration_garantie();
                let user = resolve_user(&db, "alice", None).await.expect("user");
                let projet = projet_de_test(&db, user.id, "p1").await;
                let widgets: Vec<Widget> = (0..25)
                    .map(|i| Widget {
                        id: format!("w-{i}"),
                        widget_type: "chat".to_string(),
                        config: json!({}),
                        x: 0,
                        y: 0,
                        w: 1,
                        h: 1,
                    })
                    .collect();
                let corps = DashboardBody {
                    layout: Layout { columns: 12 },
                    widgets,
                };
                let stmt = Statement::from_sql_and_values(
                    db.get_database_backend(),
                    "INSERT INTO miryad_dashboards (owner_id, screen, kind, title, body, created_at, updated_at) \
                     VALUES (?, ?, 'custom', 'Corrompu', ?, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)",
                    vec![
                        user.id.into(),
                        format!("project/{projet}").into(),
                        serde_json::to_string(&corps).expect("le corps se sérialise").into(),
                    ],
                );
                db.execute_raw(stmt).await.expect("l'insertion brute passe");

                let state = state_with(db);
                let cookie = session_cookie(&state, "alice").await;
                let app = router(state);
                resolve(&app, &cookie, "scope=project&project=p1").await
            })
        });
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(
            json["error"]
                .as_str()
                .is_some_and(|e| e.contains("MRD-DASHBOARDS-001")),
            "la corruption rend le marqueur de la crate, jamais un repli default : {json}"
        );
        assert!(
            json.get("origin").is_none(),
            "jamais un repli default silencieux : {json}"
        );
        assert!(
            journaux.iter().any(|l| l.contains("MRD-DASHBOARDS-001")),
            "le marqueur doit être journalisé en error : {journaux:?}"
        );
    }

    /// Support : capture des messages `tracing` émis pendant une fermeture (motif de
    /// `../sessions/events.rs`) — les identifiants journalisés sont un contrat de `Handles`.
    fn capture_logs<T>(f: impl FnOnce() -> T) -> (Vec<String>, T) {
        use std::io::Write;
        use std::sync::{Arc, Mutex};

        #[derive(Clone, Default)]
        struct Buf(Arc<Mutex<Vec<u8>>>);
        struct BufWriter(Buf);
        impl Write for BufWriter {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0
                    .0
                    .lock()
                    .expect("tampon de capture jamais corrompu")
                    .extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        impl tracing_subscriber::fmt::MakeWriter<'_> for Buf {
            type Writer = BufWriter;
            fn make_writer(&self) -> Self::Writer {
                BufWriter(self.clone())
            }
        }

        let buf = Buf::default();
        let subscriber = tracing_subscriber::fmt::Subscriber::builder()
            .with_writer(buf.clone())
            .with_ansi(false)
            .with_max_level(tracing::Level::ERROR)
            .finish();
        let sortie = tracing::subscriber::with_default(subscriber, f);
        let octets = {
            let mut garde = buf.0.lock().expect("tampon de capture jamais corrompu");
            std::mem::take(&mut *garde)
        };
        (
            String::from_utf8_lossy(&octets)
                .lines()
                .map(str::to_owned)
                .collect(),
            sortie,
        )
    }
}
