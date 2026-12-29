//! Route de lecture des artefacts d'un projet, désigné par son NOM — contrat :
//! `./artifacts.sdd`.
//!
//! `GET /projects/{project}/artifacts` rend `[{ id, group, title, format, updated_at }]`, du plus
//! récent au plus ancien, 200 lignes au plus (borne `VNL-ART-004`) ; JAMAIS le champ `html`,
//! jamais `project_id`/`owner_id`. La résolution Owner/projet est celle des routes de
//! workflows (`owner_context`), le 404 est identique pour « projet inexistant » et « projet
//! d'un autre utilisateur ».

use axum::{
    Json,
    extract::{Path, State},
};
use serde::Serialize;

use miryad_core::auth::AuthUser;

use sea_orm::{ColumnTrait, EntityTrait, Order, QueryFilter, QueryOrder, QuerySelect};

use crate::db::entities::artifacts::{
    Column as ArtifactColumn, Entity as Artifact, MAX_ARTIFACTS_PAR_PROJET,
};
use crate::db::entities::projects::{Column as ProjectColumn, Entity as Project};
use crate::{AppState, api::workflows::owner_context, error::AppError};

/// Élément de la liste `GET /projects/{project}/artifacts` (`Exposes` : `id`, `group`,
/// `title`, `format`, `updated_at` — ni `html`, ni `project_id`/`owner_id` (`Must not`)).
///
/// Modèle PARTIEL (`DerivePartialModel`) : le SELECT est restreint à ces colonnes seules,
/// `html` (jusqu'à 1 Mio par ligne) n'est jamais chargé (`Handles` de `./artifacts.sdd`).
#[derive(Debug, Serialize, sea_orm::DerivePartialModel)]
#[sea_orm(entity = "crate::db::entities::artifacts::Entity")]
pub struct ArtifactListItem {
    pub id: i32,
    pub group: String,
    pub title: String,
    /// Format du contenu : `html` (défaut) ou `svg` (`Exposes`, tâche 0.2.0 `format`
    /// de `../sessions/artifacts_module.sdd`).
    pub format: String,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

/// `GET /projects/{project}/artifacts` — artefacts du projet `project` de l'appelant, du
/// plus récent (`updated_at`) au plus ancien, au plus [`MAX_ARTIFACTS_PAR_PROJET`] lignes
/// (borne `VNL-ART-004`). Sélectionne UNIQUEMENT les colonnes rendues (`html`, jusqu'à
/// 1 Mio par ligne, n'est pas chargé — `Handles` de `./artifacts.sdd`).
///
/// 404 identique pour « projet inexistant » et « projet d'un autre utilisateur » : le
/// variant [`AppError::WorkflowNotFound`] est celui que réutilisent les routes de
/// familles projet pour « pas là / pas à vous » (précédent des routes de workflows de projet),
/// message fixe donc réponse identique par construction — à ratifier par une variante
/// dédiée quand `./error.sdd` sera amendée.
pub async fn list_artifacts(
    State(state): State<AppState>,
    user: AuthUser,
    Path(project): Path<String>,
) -> Result<Json<Vec<ArtifactListItem>>, AppError> {
    let Some((user_id, _owner)) = owner_context(&state, &user).await? else {
        return Err(AppError::WorkflowNotFound);
    };
    let db = &state.auth.db;
    let cible = Project::find()
        .filter(ProjectColumn::OwnerId.eq(user_id))
        .filter(ProjectColumn::Name.eq(&project))
        .one(db)
        .await?
        .ok_or(AppError::WorkflowNotFound)?;
    let lignes = Artifact::find()
        .filter(ArtifactColumn::OwnerId.eq(user_id))
        .filter(ArtifactColumn::ProjectId.eq(cible.id))
        .order_by(ArtifactColumn::UpdatedAt, Order::Desc)
        .limit(MAX_ARTIFACTS_PAR_PROJET)
        .into_partial_model::<ArtifactListItem>()
        .all(db)
        .await?;
    Ok(Json(lignes))
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::entities::owner_links;
    use crate::db::entities::{artifacts as artefact_ent, projects as projet_ent};
    use crate::db::test_support::real_db;
    use axum::response::IntoResponse;
    use sea_orm::ActiveModelTrait;
    use sea_orm::{ActiveValue::NotSet, ActiveValue::Set};

    // ── harnais (mêmes conventions que api/workflows.rs) ──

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

    fn test_state_with_db(db: sea_orm::DatabaseConnection) -> AppState {
        AppState {
            config: test_config(),
            cookie_key: cookie::Key::from(&[0u8; 64]),
            k8s: std::sync::Arc::new(tokio::sync::Mutex::new(None)),
            auth: crate::auth::test_support::test_auth_state_with_db(db),
            shared_sandbox_state: crate::ws::sandbox_state::SharedState::new(),
            workflow: None,
            feeds: None,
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

    /// Base réelle + utilisateurs `alice`/`bob` résolus et liés à leur Owner K8s (même
    /// scoping que les tests de `api/workflows.rs` : `owner_context` résout l'utilisateur
    /// miryad puis le lien Owner).
    async fn seeded_state() -> (AppState, i32, i32) {
        let db = real_db().await;
        let alice = miryad_core::users::resolve_user(&db, "alice", Some("alice@example.com"))
            .await
            .expect("alice resolves");
        let bob = miryad_core::users::resolve_user(&db, "bob", Some("bob@example.com"))
            .await
            .expect("bob resolves");
        for (uid, name) in [(alice.id, "alice"), (bob.id, "bob")] {
            owner_links::ActiveModel {
                id: NotSet,
                user_id: Set(uid),
                k8s_owner_name: Set(Some(name.to_string())),
            }
            .insert(&db)
            .await
            .expect("owner link seeded");
        }
        (test_state_with_db(db), alice.id, bob.id)
    }

    /// Pose un projet (`vanyline_projects`, SQL direct — indépendamment du hook) et rend
    /// son identifiant.
    async fn projet(db: &sea_orm::DatabaseConnection, owner: i32, name: &str) -> i32 {
        projet_ent::Entity::insert(projet_ent::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            name: Set(name.to_string()),
            missing_since: NotSet,
            created_at: NotSet,
        })
        .exec(db)
        .await
        .expect("project inserts")
        .last_insert_id
    }

    /// Pose un artefact DIRECTEMENT (hors hook — fixture) avec un horodatage explicite,
    /// pour verrouiller l'ordre `updated_at` décroissant de façon déterministe.
    async fn artefact(
        db: &sea_orm::DatabaseConnection,
        owner: i32,
        projet: i32,
        groupe: &str,
        titre: &str,
        format: &str,
        quand: chrono::DateTime<chrono::Utc>,
    ) {
        artefact_ent::Entity::insert(artefact_ent::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            project_id: Set(projet),
            group: Set(groupe.to_string()),
            title: Set(titre.to_string()),
            format: Set(format.to_string()),
            html: Set("<p>contenu</p>".to_string()),
            created_at: Set(quand),
            updated_at: Set(quand),
        })
        .exec(db)
        .await
        .expect("artifact inserts");
    }

    fn instant(seconde: i64) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::from_timestamp(seconde, 0).expect("instant valide")
    }

    /// Corps rendu d'une `AppError` (même motif que les tests de `api/workflows.rs`).
    async fn render(err: AppError) -> (axum::http::StatusCode, Vec<u8>) {
        let (parts, body) = err.into_response().into_parts();
        let bytes = axum::body::to_bytes(body, usize::MAX)
            .await
            .expect("corps lisible")
            .to_vec();
        (parts.status, bytes)
    }

    /// Fixture des deux premier Scenarios : projets `a` (deux artefacts, groupes
    /// `maquettes` et `plans`) et `b` (un artefact) d'`alice`. « Plans v2 » porte le
    /// format `svg` — la liste rend le format de chaque ligne (`Exposes`).
    async fn fixtures_deux_projets(state: &AppState, alice: i32) {
        let db = &state.auth.db;
        let a = projet(db, alice, "a").await;
        let b = projet(db, alice, "b").await;
        artefact(
            db,
            alice,
            a,
            "maquettes",
            "Maquettes v1",
            "html",
            instant(1_700_000_000),
        )
        .await;
        artefact(
            db,
            alice,
            a,
            "plans",
            "Plans v2",
            "svg",
            instant(1_700_000_600),
        )
        .await;
        artefact(
            db,
            alice,
            b,
            "notes",
            "Notes v1",
            "html",
            instant(1_700_000_000),
        )
        .await;
    }

    /// Scenario: `liste_du_projet` — deux projets de l'utilisateur, `a` avec deux
    /// artefacts (groupes `maquettes` et `plans`) et `b` avec un artefact ;
    /// `GET /projects/a/artifacts` ⇒ deux éléments, du plus récent au plus ancien, avec
    /// `id`, `group`, `title`, `updated_at` et sans `html`.
    #[tokio::test]
    async fn liste_du_projet() {
        let (state, alice, _bob) = seeded_state().await;
        fixtures_deux_projets(&state, alice).await;

        let Json(items) =
            list_artifacts(State(state.clone()), user("alice"), Path("a".to_string()))
                .await
                .expect("GET /projects/a/artifacts doit répondre 200");

        assert_eq!(items.len(), 2, "les deux artefacts du projet a");
        assert_eq!(
            items[0].group, "plans",
            "le plus récent (updated_at) d'abord"
        );
        assert_eq!(items[0].title, "Plans v2");
        assert_eq!(items[0].updated_at, instant(1_700_000_600));
        assert_eq!(items[1].group, "maquettes");
        assert_eq!(items[1].title, "Maquettes v1");
        assert_eq!(items[1].updated_at, instant(1_700_000_000));

        // `Exposes` : la liste rend aussi `format` (`html` ou `svg`) — la fixture porte
        // un artefact de chaque format.
        let brut = serde_json::to_value(&items[0]).expect("l'élément se sérialise");
        assert_eq!(
            brut.get("format").and_then(serde_json::Value::as_str),
            Some("svg"),
            "le format de chaque ligne est rendu"
        );
        let brut = serde_json::to_value(&items[1]).expect("l'élément se sérialise");
        assert_eq!(
            brut.get("format").and_then(serde_json::Value::as_str),
            Some("html"),
            "le format de chaque ligne est rendu"
        );

        // `Exposes` : exactement id/group/title/format/updated_at — jamais html, jamais
        // project_id/owner_id (`Must not`).
        for item in &items {
            let brut = serde_json::to_value(item).expect("l'élément se sérialise");
            let objet = brut.as_object().expect("c'est un objet JSON");
            for cle in ["id", "group", "title", "format", "updated_at"] {
                assert!(objet.contains_key(cle), "la clé {cle} doit être rendue");
            }
            assert!(
                objet.get("html").is_none(),
                "html ne doit jamais être rendu"
            );
            assert!(
                objet.get("project_id").is_none(),
                "project_id ne doit pas être exposé"
            );
            assert!(
                objet.get("owner_id").is_none(),
                "owner_id ne doit pas être exposé"
            );
            assert_eq!(objet.len(), 5, "seulement les cinq colonnes rendues");
        }
    }

    /// Scenario: `artefacts_d_un_autre_projet_absents` — les mêmes projets ;
    /// `GET /projects/b/artifacts` ⇒ un seul élément, ceux de `a` n'apparaissent pas.
    #[tokio::test]
    async fn artefacts_d_un_autre_projet_absents() {
        let (state, alice, _bob) = seeded_state().await;
        fixtures_deux_projets(&state, alice).await;

        let Json(items) =
            list_artifacts(State(state.clone()), user("alice"), Path("b".to_string()))
                .await
                .expect("GET /projects/b/artifacts doit répondre 200");

        assert_eq!(items.len(), 1, "seul l'artefact de b");
        assert_eq!(items[0].group, "notes");
        assert_eq!(items[0].title, "Notes v1");
        assert!(
            !items
                .iter()
                .any(|i| i.group == "plans" || i.group == "maquettes"),
            "les artefacts de a n'apparaissent pas dans la liste de b"
        );
    }

    /// Scenario: `projet_d_un_autre_utilisateur` — un projet et ses artefacts appartenant
    /// à un autre utilisateur ; l'appelant obtient 404, la MÊME réponse que pour un
    /// projet inexistant (aucune distinction, aucune fuite d'existence).
    #[tokio::test]
    async fn projet_d_un_autre_utilisateur() {
        let (state, _alice, bob) = seeded_state().await;
        let db = &state.auth.db;
        let prive = projet(db, bob, "prive").await;
        artefact(
            db,
            bob,
            prive,
            "secret",
            "Coordonnées",
            "html",
            instant(1_700_000_000),
        )
        .await;

        let err_autrui = list_artifacts(
            State(state.clone()),
            user("alice"),
            Path("prive".to_string()),
        )
        .await
        .expect_err("le projet de bob doit rendre 404 pour alice");
        let err_inconnu = list_artifacts(
            State(state.clone()),
            user("alice"),
            Path("inconnu".to_string()),
        )
        .await
        .expect_err("un projet inexistant doit rendre 404");

        let (status_autrui, body_autrui) = render(err_autrui).await;
        let (status_inconnu, body_inconnu) = render(err_inconnu).await;

        assert_eq!(
            status_autrui,
            axum::http::StatusCode::NOT_FOUND,
            "le projet d'un autre utilisateur rend 404"
        );
        assert_eq!(
            status_inconnu,
            axum::http::StatusCode::NOT_FOUND,
            "le projet inexistant rend 404"
        );
        assert_eq!(
            body_autrui, body_inconnu,
            "même réponse pour « inexistant » et « à un autre »"
        );
    }
}
