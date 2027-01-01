use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use sea_orm::sea_query::OnConflict;
use sea_orm::{ActiveValue::NotSet, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde::Deserialize;
use std::time::Duration;

use vanyline_crds::{EgressRule, Owner, Project, ProjectSpec};
use vanyline_lib::k8s::VnlK8sClient;

use miryad_core::auth::{AuthPrincipal, AuthUser};
use miryad_core::users::resolve_user;

use crate::db::entities::projects;
use crate::feeds::sources::Abonnement;
use crate::{AppState, api::owners, error::AppError, k8s};

/// Body de `POST /api/projects`. Reprend les champs de `ProjectSpec` SAUF `owner`,
/// qui est dérivé de l'utilisateur authentifié (décision développeur : owner dérivé).
/// `#[serde(rename_all = "camelCase")]` aligne le JSON sur les conventions CRD.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateProjectBody {
    pub name: String,
    pub repo_url: String,
    #[serde(default)]
    pub default_branch: Option<String>,
    #[serde(default)]
    pub storage_size: Option<String>,
    #[serde(default)]
    pub storage_class: Option<String>,
    #[serde(default)]
    pub storage_access_mode: Option<String>,
    #[serde(default)]
    pub git_secret: Option<String>,
    #[serde(default)]
    pub caches: Option<Vec<String>>,
    #[serde(default)]
    pub fetch_interval: Option<String>,
    #[serde(default)]
    pub egress: Vec<EgressRule>,
}

/// Body de `PATCH /api/projects/{name}` (`./projects.sdd`, tâche 0.2.0) : le
/// corps ne porte QUE `repoUrl` — toute autre clé est refusée par serde
/// (`deny_unknown_fields` : rejet d'extraction axum 422, pas l'enveloppe
/// `{"error"}`), comme `repoUrl` manquant ou mal typé.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateProjectBody {
    pub repo_url: String,
}

/// Résultat de l'écriture immédiate de l'identité d'un projet (bloc « Identité » de
/// `./projects.sdd`, 2026-12-18) : l'`id` de la ligne `vanyline_projects` et le fait que
/// CET appel l'ait réellement insérée (sinon la ligne préexistait et doit être réutilisée,
/// jamais retirée si la CR échoue).
pub(crate) struct ProjectIdentity {
    /// `vanyline_projects.id` de la ligne d'identité.
    pub id: i32,
    /// `true` si cet appel a réellement inséré la ligne (`false` : elle préexistait).
    pub inserted: bool,
}

/// Écriture immédiate de l'identité d'un projet (`./projects.sdd` bloc « Identité ») :
/// insertion idempotente de la ligne `vanyline_projects (owner_id, name)` (`ON CONFLICT DO
/// NOTHING` sur l'unicité `(owner_id, name)`) — la ligne existante est réutilisée, jamais
/// réécrite.
///
/// # Errors
/// Panne de base (`VNL-DB-006`) ; ligne introuvable après une insertion concurrente
/// (`VNL-DB-006`).
pub(crate) async fn ensure_project_identity(
    db: &sea_orm::DatabaseConnection,
    owner_id: i32,
    name: &str,
) -> Result<ProjectIdentity, AppError> {
    if let Some(row) = projects::Entity::find()
        .filter(projects::Column::OwnerId.eq(owner_id))
        .filter(projects::Column::Name.eq(name))
        .one(db)
        .await?
    {
        return Ok(ProjectIdentity {
            id: row.id,
            inserted: false,
        });
    }
    // Conflit absorbé : sous concurrence, une réplique concurrente a posé la ligne —
    // `ON CONFLICT DO NOTHING` rend 0 ligne (`DbErr::RecordNotInserted`), idempotence
    // maintenue (même patron que `crate::identity::ensure_link`).
    if let Err(e) = projects::Entity::insert(projects::ActiveModel {
        id: NotSet,
        owner_id: Set(owner_id),
        name: Set(name.to_owned()),
        missing_since: NotSet,
        created_at: NotSet,
    })
    .on_conflict(
        OnConflict::columns([projects::Column::OwnerId, projects::Column::Name])
            .do_nothing()
            .to_owned(),
    )
    .exec(db)
    .await
        && !matches!(e, sea_orm::DbErr::RecordNotInserted)
    {
        return Err(AppError::from(e));
    }
    // Relecture : sous concurrence, l'`ON CONFLICT DO NOTHING` peut avoir laissé la ligne
    // d'un autre — `last_insert_id` n'est pas fiable dans ce cas.
    let row = projects::Entity::find()
        .filter(projects::Column::OwnerId.eq(owner_id))
        .filter(projects::Column::Name.eq(name))
        .one(db)
        .await?
        .ok_or_else(|| {
            AppError::InternalError("VNL-DB-006: ligne projet introuvable après insertion".into())
        })?;
    Ok(ProjectIdentity {
        id: row.id,
        inserted: true,
    })
}

/// Retrait de la ligne d'identité d'un projet (`./projects.sdd` bloc « Identité ») :
/// suppression par `(owner_id, name)`, idempotente (une ligne absente n'est pas une erreur).
///
/// # Errors
/// Panne de base (`VNL-DB-006`).
pub(crate) async fn remove_project_identity(
    db: &sea_orm::DatabaseConnection,
    owner_id: i32,
    name: &str,
) -> Result<(), AppError> {
    projects::Entity::delete_many()
        .filter(projects::Column::OwnerId.eq(owner_id))
        .filter(projects::Column::Name.eq(name))
        .exec(db)
        .await?;
    Ok(())
}

/// Retire les sources de flux du projet supprimé (`./projects.sdd`, Scenario
/// `suppression_retire_les_sources_de_flux`, décision 2026-12-20) : pose la seam de
/// production ([`crate::feeds::sources::AbonnementCrate`]) depuis l'état puis délègue à
/// [`retirer_sources_flux_avec`]. Flux non monté (`state.feeds` absent —
/// `VNL-APP-FDS-014` côté seam) : journalisé, la suppression n'est jamais bloquée.
pub(crate) async fn retirer_sources_flux(state: &AppState, owner_id: i32, name: &str) {
    let Ok(abonnement) = crate::feeds::sources::AbonnementCrate::nouveau(state) else {
        tracing::warn!(
            "VNL-APP-FDS-014 : flux non monté — sources de flux du projet « {name} » non retirées"
        );
        return;
    };
    retirer_sources_flux_avec(state, owner_id, name, &abonnement).await;
}

/// Cœur testable de [`retirer_sources_flux`] : délègue à
/// [`crate::feeds::sources::retirer_sources_du_projet`] avec la seam injectée (lignes
/// `project_feeds` du projet supprimées, abonnements des flux que plus aucune autre ligne
/// de l'Owner ne référence retirés — `../feeds/sources.sdd`). Tout échec est journalisé en
/// warn — l'erreur portée ne contient jamais l'URL d'une source (messages fixes de la
/// crate et `VNL-APP-FDS-012`) — et absorbé : la suppression du projet n'est jamais
/// bloquée (le handler répond `204` quand même).
pub(crate) async fn retirer_sources_flux_avec<A: Abonnement + ?Sized>(
    state: &AppState,
    owner_id: i32,
    name: &str,
    abonnement: &A,
) {
    if let Err(erreur) =
        crate::feeds::sources::retirer_sources_du_projet(state, owner_id, name, abonnement).await
    {
        tracing::warn!(
            error = %erreur,
            "échec du retrait des sources de flux du projet « {name} » — suppression non bloquée"
        );
    }
}

/// Liste les projets visibles par l'utilisateur : résolution du compte
/// (`resolve_user`), de l'Owner (`resolve_owner_name`), puis liste K8s filtrée
/// côté app sur l'égalité stricte `p.spec.owner == owner`. Aucun Owner →
/// liste vide (jamais 403), sans aucun appel K8s.
///
/// # Errors
/// Panne de base (`VNL-DB-006`), client K8s indisponible (`VNL-K8S-001` → 502)
/// ou erreur de l'API Kubernetes.
pub(crate) async fn list_projects_for(
    state: &AppState,
    subject: &str,
    email: Option<&str>,
) -> Result<Vec<Project>, AppError> {
    let principal_user = resolve_user(&state.auth.db, subject, email)
        .await
        .map_err(AppError::from)?;
    let Some(owner) = owners::resolve_owner_name(state, principal_user.id).await? else {
        return Ok(Vec::new()); // aucun Owner -> liste vide
    };
    let client = k8s::client(state).await?;
    let projects = client.list_projects(&owner).await?;
    Ok(projects
        .into_iter()
        .filter(|p| p.spec.owner == owner)
        .collect())
}

pub async fn list_projects(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<Vec<Project>>, AppError> {
    Ok(Json(
        list_projects_for(&state, &user.subject, user.email.as_deref()).await?,
    ))
}

pub async fn get_project(
    State(state): State<AppState>,
    user: AuthUser,
    Path(name): Path<String>,
) -> Result<Json<Project>, AppError> {
    let principal_user = resolve_user(&state.auth.db, &user.subject, user.email.as_deref())
        .await
        .map_err(AppError::from)?;
    let Some(owner) = owners::resolve_owner_name(&state, principal_user.id).await? else {
        return Err(AppError::Forbidden);
    };
    let client = k8s::client(&state).await?;
    let project = client.get_project(&owner, &name).await?;
    if project.spec.owner != owner {
        return Err(AppError::Forbidden);
    }
    Ok(Json(project))
}

/// Crée le projet de l'utilisateur : résolution du compte (`resolve_user`),
/// Owner garanti via [`owners::ensure_owner_for`] (provisioning paresseux —
/// décision développeur « owner dérivé »), construction du `ProjectSpec` (champs
/// du corps déplacés tels quels, seul `owner` dérivé), écriture immédiate de
/// l'identité AVANT la CR (retrait conditionnel si la CR échoue et que CET appel
/// a inséré la ligne), attente que l'Owner soit prêt, puis création K8s.
///
/// `preferred_username` est porté pour le nommage de l'Owner (owners.sdd `Must`,
/// décision Sébastien 2026-10-07 : `preferred_username` non vide après `trim()`,
/// sinon `subject` ; l'email n'entre jamais dans le calcul) — le retirer
/// changerait le nom des Owners créés par la route REST.
///
/// # Errors
/// Panne de base (`VNL-DB-006`), client K8s indisponible (`VNL-K8S-001` → 502),
/// erreur de l'API Kubernetes (création du Project), ou échec de l'écriture/du
/// retrait de la ligne d'identité.
pub(crate) async fn create_project_for(
    state: &AppState,
    subject: &str,
    email: Option<&str>,
    preferred_username: Option<&str>,
    body: CreateProjectBody,
) -> Result<Project, AppError> {
    let principal_user = resolve_user(&state.auth.db, subject, email)
        .await
        .map_err(AppError::from)?;
    let owner =
        owners::ensure_owner_for(state, principal_user.id, subject, email, preferred_username)
            .await?;
    let spec = ProjectSpec {
        owner: owner.clone(),
        repo_url: body.repo_url,
        default_branch: body.default_branch,
        storage_size: body.storage_size,
        storage_class: body.storage_class,
        storage_access_mode: body.storage_access_mode,
        git_secret: body.git_secret,
        caches: body.caches,
        fetch_interval: body.fetch_interval,
        egress: body.egress,
    };
    // Écriture immédiate de l'identité (bloc « Identité », 2026-12-18) : la ligne est
    // posée AVANT la CR, de façon idempotente ; elle ne sera retirée si la création de
    // la CR échoue QUE si cet appel l'a réellement insérée.
    let identity = ensure_project_identity(&state.auth.db, principal_user.id, &body.name).await?;
    let client = k8s::client(state).await?;
    wait_owner_ready(&client, &owner).await;
    match client.create_project(&owner, &body.name, spec).await {
        Ok(project) => Ok(project),
        Err(e) => {
            if identity.inserted {
                remove_project_identity(&state.auth.db, principal_user.id, &body.name).await?;
            }
            Err(e.into())
        }
    }
}

pub async fn create_project(
    State(state): State<AppState>,
    user: AuthPrincipal,
    Json(body): Json<CreateProjectBody>,
) -> Result<(StatusCode, Json<Project>), AppError> {
    let project = create_project_for(
        &state,
        &user.subject,
        user.email.as_deref(),
        user.preferred_username.as_deref(),
        body,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(project)))
}

pub async fn delete_project(
    State(state): State<AppState>,
    user: AuthUser,
    Path(name): Path<String>,
) -> Result<StatusCode, AppError> {
    let principal_user = resolve_user(&state.auth.db, &user.subject, user.email.as_deref())
        .await
        .map_err(AppError::from)?;
    let Some(owner) = owners::resolve_owner_name(&state, principal_user.id).await? else {
        return Err(AppError::Forbidden);
    };
    let client = k8s::client(&state).await?;
    let project = client.get_project(&owner, &name).await?;
    if project.spec.owner != owner {
        return Err(AppError::Forbidden);
    }
    client.delete_project(&owner, &name).await?;
    // Écriture immédiate de l'identité (bloc « Identité », 2026-12-18) : la CR est
    // supprimée, PUIS la ligne (idempotente : une ligne absente n'est pas une erreur).
    remove_project_identity(&state.auth.db, principal_user.id, &name).await?;
    // Retrait des sources de flux (Scenario `suppression_retire_les_sources_de_flux`,
    // décision 2026-12-20) : après la CR et la ligne d'identité ; un échec de
    // désabonnement est journalisé (sans URL complète) et ne bloque pas la suppression.
    retirer_sources_flux(&state, principal_user.id, &name).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Vrai quand l'URL du dépôt peut être posée (`./projects.sdd`, tâche 0.2.0) :
/// non vide, non blanche, sans caractère de contrôle, ne commençant pas par
/// `-` (injection d'option git) et pas de forme scp sans deux-points (0.2.0
/// « Adresse mal formée » : sans `://`, avec `@`, sans `:` — ex.
/// `git@org/depot.git`) — sinon `AppError::ProjectRepoUrlInvalid`
/// (`VNL-APP-PRJ-001`, 422, le message montre la forme attendue
/// `git@hôte:org/depot.git`). PURE : aucun I/O, aucun appel d'écriture.
#[must_use]
pub(crate) fn depot_valide(repo_url: &str) -> bool {
    // Forme scp incomplète : pas de `://`, porte un `@`, aucun `:` —
    // la forme attendue est `git@hôte:org/depot.git`.
    let scp_incomplet =
        repo_url.contains('@') && !repo_url.contains(':') && !repo_url.contains("://");
    !repo_url.trim().is_empty()
        && !repo_url.starts_with('-')
        && !repo_url.chars().any(char::is_control)
        && !scp_incomplet
}

/// Change l'URL du dépôt d'un projet de l'utilisateur (`./projects.sdd`,
/// tâche 0.2.0) : validation PURE de l'URL d'abord (`VNL-APP-PRJ-001`, 422,
/// SANS aucun appel d'écriture), puis résolution du compte, Owner résolu
/// (pas de provisioning — réservé à la création), lecture + contrôle
/// d'appartenance (mêmes refus que la suppression), puis merge patch K8s de
/// `spec.repoUrl` (`VnlK8sClient::set_project_repo_url`). La route REST
/// `PATCH /api/projects/{name}`, le module d'hôte `domain` (`update_project`,
/// `../sessions/domain_module.sdd`) et `/mcp/domain` l'appellent — la MÊME
/// fonction (`../sessions/domain_module.sdd`, `./mcp_domain.sdd`).
///
/// # Errors
/// `AppError::ProjectRepoUrlInvalid` (URL vide, blanche, commençant par `-` ou
/// en forme scp sans deux-points), `AppError::Forbidden` (aucun Owner, ou projet
/// d'un autre Owner), panne de base (`VNL-DB-006`), client K8s indisponible
/// (`VNL-K8S-001` → 502), projet absent (`VNL-K8S-003` → 404) ou erreur de
/// l'API Kubernetes.
pub(crate) async fn update_project_for(
    state: &AppState,
    subject: &str,
    email: Option<&str>,
    name: &str,
    repo_url: &str,
) -> Result<Project, AppError> {
    if !depot_valide(repo_url) {
        return Err(AppError::ProjectRepoUrlInvalid);
    }
    let principal_user = resolve_user(&state.auth.db, subject, email)
        .await
        .map_err(AppError::from)?;
    let Some(owner) = owners::resolve_owner_name(state, principal_user.id).await? else {
        return Err(AppError::Forbidden);
    };
    let client = k8s::client(state).await?;
    let project = client.get_project(&owner, name).await?;
    if project.spec.owner != owner {
        return Err(AppError::Forbidden);
    }
    let updated = client.set_project_repo_url(&owner, name, repo_url).await?;
    Ok(updated)
}

pub async fn update_project(
    State(state): State<AppState>,
    user: AuthUser,
    Path(name): Path<String>,
    Json(body): Json<UpdateProjectBody>,
) -> Result<Json<Project>, AppError> {
    let project = update_project_for(
        &state,
        &user.subject,
        user.email.as_deref(),
        &name,
        &body.repo_url,
    )
    .await?;
    Ok(Json(project))
}

/// Délai maximal d'attente que l'Owner soit prêt (namespace + `Ready=True`) avant la
/// création du Project (projects.sdd, 2026-10-19 : 403 du premier Project sur un Owner neuf).
const OWNER_READY_TIMEOUT_SECS: u64 = 30;
/// Période de scrutation de l'Owner pendant l'attente.
const OWNER_READY_POLL_MILLIS: u64 = 500;

/// Vrai quand l'Owner a son `status.namespace` posé ET une condition `Ready` à `True`.
#[must_use]
pub fn owner_is_ready(owner: &Owner) -> bool {
    owner.status.as_ref().is_some_and(|status| {
        status.namespace.is_some()
            && status
                .conditions
                .iter()
                .any(|c| c.type_ == "Ready" && c.status == "True")
    })
}

/// Scrute `read` toutes les `interval` jusqu'à ce que l'Owner lu soit prêt, bornée à `budget`.
/// Une erreur de lecture vaut « pas prêt ». À l'échéance, rend la main sans erreur (la création
/// du Project est alors tentée quand même).
async fn wait_owner_ready_with<F, Fut, E>(mut read: F, budget: Duration, interval: Duration)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<Owner, E>>,
{
    let waited = tokio::time::timeout(budget, async {
        loop {
            if matches!(read().await, Ok(ref owner) if owner_is_ready(owner)) {
                return;
            }
            tokio::time::sleep(interval).await;
        }
    })
    .await;
    if waited.is_err() {
        tracing::warn!("owner pas prêt après {budget:?} : création du project tentée quand même");
    }
}

/// Attend l'Owner `owner` via le client K8s (cf. [`wait_owner_ready_with`]).
async fn wait_owner_ready(client: &VnlK8sClient, owner: &str) {
    wait_owner_ready_with(
        || client.get_owner(owner),
        Duration::from_secs(OWNER_READY_TIMEOUT_SECS),
        Duration::from_millis(OWNER_READY_POLL_MILLIS),
    )
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::real_db;
    use axum::{
        Router,
        body::Body,
        http::{Request, StatusCode, header},
        routing::get,
    };
    use tower::ServiceExt;

    fn test_key() -> cookie::Key {
        cookie::Key::from(&[0u8; 64])
    }

    fn make_app(cookie_key: cookie::Key) -> Router {
        let config = crate::config::Config {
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
        };

        let state = AppState {
            config,
            cookie_key,
            k8s: std::sync::Arc::new(tokio::sync::Mutex::new(None)),
            auth: crate::auth::test_support::test_auth_state(),
            shared_sandbox_state: crate::ws::sandbox_state::SharedState::new(),
            workflow: None,
            feeds: None,
            widgets: crate::widgets::runtime::WidgetRuntime::pour_tests(),
        };

        Router::new()
            .route("/projects", get(list_projects).post(create_project))
            .route(
                "/projects/{name}",
                get(get_project)
                    .patch(update_project)
                    .delete(delete_project),
            )
            .with_state(state)
    }

    #[tokio::test]
    async fn list_projects_without_cookie_returns_401() {
        let app = make_app(test_key());
        let req = Request::builder()
            .uri("/projects")
            .body(Body::empty())
            .unwrap();
        let resp = app.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn get_project_without_cookie_returns_401() {
        let app = make_app(test_key());
        let req = Request::builder()
            .uri("/projects/my-project")
            .body(Body::empty())
            .unwrap();
        let resp = app.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    // Scenario: créer et supprimer sans cookie retournent 401 (projects.sdd, gelé).
    // POST /projects avec corps JSON valide + DELETE /projects/p sans cookie :
    // refus 401 avant le corps des handlers — rien écrit ni demandé au cluster
    // (l'@AppState est hors-ligne : cache k8s `None`, aucun cluster joignable).
    #[tokio::test]
    async fn creer_et_supprimer_sans_cookie_retournent_401() {
        let app = make_app(test_key());
        let post_req = Request::builder()
            .method("POST")
            .uri("/projects")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"name":"p","repoUrl":"u"}"#))
            .unwrap();
        let resp = app.clone().oneshot(post_req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

        let del_req = Request::builder()
            .method("DELETE")
            .uri("/projects/p")
            .body(Body::empty())
            .unwrap();
        let resp = app.oneshot(del_req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    // Scenario: `changer l'URL de son projet` (clause refus sans cookie — le
    // PATCH monte le handler, l'extracteur @AuthUser refuse AVANT le corps :
    // rien écrit ni demandé au cluster, l'@AppState est hors-ligne).
    #[tokio::test]
    async fn patch_projet_sans_cookie_retourne_401() {
        let app = make_app(test_key());
        let req = Request::builder()
            .method("PATCH")
            .uri("/projects/p1")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"repoUrl":"git@example.invalid:b.git"}"#))
            .unwrap();
        let resp = app.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    // Scenario: `changer l'URL de son projet` (clause 422 hors cluster — le
    // PATCH réel, le 200 et le 403 sur le projet d'un autre relèvent de
    // l'intégration cluster, convention anti-mock kube de `../k8s.sdd`).
    // Une URL vide, faite de blancs ou commençant par `-` est refusée
    // (`VNL-APP-PRJ-001`, 422) SANS appel d'écriture : la validation est PURE.
    #[test]
    fn depot_valide_refuse_vide_blanc_ou_option() {
        for refusee in ["", "   ", "\t\n", "-x", "--upload-pack=touch /tmp/x"] {
            assert!(!depot_valide(refusee), "URL refusée attendue : {refusee:?}");
        }
        for acceptee in [
            "git@example.invalid:b.git",
            "https://github.com/org/repo.git",
            "/srv/depots/local.git",
        ] {
            assert!(
                depot_valide(acceptee),
                "URL acceptée attendue : {acceptee:?}"
            );
        }
    }

    // Must 0.2.0 (`./projects.sdd`, URL du dépôt) : une URL « portant un
    // caractère de contrôle » est refusée (422 `VNL-APP-PRJ-001`) comme une
    // URL vide, blanche ou commençant par `-` — les contrôles NON blanchibles
    // (cloche, SOH, NUL) sont le cas ici : `"   "` et `"\\t\\n"` sont déjà
    // refusés en tant que blancs.
    #[test]
    fn depot_valide_refuse_caracteres_de_controle() {
        for refusee in [
            "https://ex.invalid/\u{7}",
            "https://ex.invalid/a\u{1}b.git",
            "\u{0}https://ex.invalid/x.git",
            "https://ex.invalid/\u{b}\u{8}",
        ] {
            assert!(!depot_valide(refusee), "URL refusée attendue : {refusee:?}");
        }
        // Les caractères non contrôle (accents, espace interne, ponctuation)
        // ne sont pas concernés.
        for acceptee in [
            "https://ex.invalid/café.git",
            "https://ex.invalid/a b.git",
            "https://ex.invalid/x-y_z.git",
        ] {
            assert!(
                depot_valide(acceptee),
                "URL acceptée attendue : {acceptee:?}"
            );
        }
    }

    // Scenario: `forme scp sans deux-points` (projects.sdd, 0.2.0 « Adresse mal
    // formée ») : une adresse sans `://` qui contient `@` et aucun `:` (forme
    // scp incomplète, ex. `git@miryad-org/vanyline.git`) est refusée ; la
    // forme scp complète (deux-points) et toute adresse avec `://` passent.
    #[test]
    fn forme_scp_sans_deux_points_est_refusee() {
        assert!(
            !depot_valide("git@miryad-org/vanyline.git"),
            "forme scp sans deux-points refusée"
        );
        assert!(
            depot_valide("git@github.com:miryad-org/vanyline.git"),
            "forme scp complète (deux-points) acceptée"
        );
        assert!(
            depot_valide("ssh://git@github.com/o/r.git"),
            "adresse avec `://` acceptée"
        );
    }

    // Scenario: `forme scp sans deux-points` (volet service) : le refus porte
    // AVANT tout I/O — avec une base réelle sans lien Owner, une URL valide
    // aboutirait au refus `Forbidden` de la résolution Owner ; l'URL de forme
    // scp incomplète rend `ProjectRepoUrlInvalid` (`VNL-APP-PRJ-001`, 422) :
    // la validation pure précède toute lecture et toute écriture.
    #[tokio::test]
    async fn update_project_for_refuse_la_forme_scp_avant_tout_io() {
        let state = etat_sans_lien(real_db().await);
        let err = update_project_for(&state, "sub-scp", None, "p1", "git@miryad-org/vanyline.git")
            .await
            .expect_err("forme scp sans deux-points refusée");
        assert!(
            matches!(err, AppError::ProjectRepoUrlInvalid),
            "refus attendu ProjectRepoUrlInvalid (422), obtenu {err:?}"
        );
    }

    // Must 0.2.0 (`./projects.sdd`) : le corps de `PATCH /projects/{name}` ne
    // porte QUE `repoUrl` — toute clé inconnue est refusée par serde (rejet
    // d'extraction axum 422, pas l'enveloppe `{"error"}`), comme `repoUrl`
    // manquant ou mal typé.
    #[test]
    fn update_project_body_ne_porte_que_repo_url() {
        assert!(
            serde_json::from_str::<UpdateProjectBody>(r#"{"repoUrl":"git@example.invalid:b.git"}"#)
                .is_ok(),
            "corps minimal valide"
        );
        assert!(
            serde_json::from_str::<UpdateProjectBody>(r#"{"repoUrl":"u","owner":"x"}"#).is_err(),
            "clé inconnue refusée"
        );
        assert!(
            serde_json::from_str::<UpdateProjectBody>(r#"{"name":"p"}"#).is_err(),
            "repoUrl manquant refusé"
        );
        assert!(
            serde_json::from_str::<UpdateProjectBody>(r#"{"repoUrl":1}"#).is_err(),
            "repoUrl mal typé refusé"
        );
    }

    // Scenario: `changer l'URL de son projet` (clause 403 hors cluster — « pour
    // le projet de Bob 403 » : ici l'utilisateur n'a AUCUN lien Owner, le
    // refus porte avant tout appel kube, comme la suppression). Le projet de
    // Bob existant et le 404 sont des Scenarios d'intégration cluster.
    #[tokio::test]
    async fn changer_l_url_sans_lien_owner_retourne_403() {
        let state = etat_sans_lien(real_db().await);
        let err = update_project_for(
            &state,
            "sub-sans-lien",
            None,
            "p1",
            "git@example.invalid:b.git",
        )
        .await
        .expect_err("aucun lien Owner ⇒ 403");
        assert!(
            matches!(err, AppError::Forbidden),
            "refus attendu Forbidden, obtenu {err:?}"
        );
    }

    /// `AppState` hors-ligne avec une base réelle SANS aucun lien Owner
    /// (même forme que `suppression_flux_tests::etat` — helper privé, recréé
    /// ici) : `resolve_user` résout le compte, `resolve_owner_name` rend
    /// `None` → le service refuse avant tout appel kube.
    fn etat_sans_lien(db: sea_orm::DatabaseConnection) -> AppState {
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
}

#[cfg(test)]
mod owner_ready_tests {
    use super::*;
    use serde_json::json;
    use std::cell::Cell;
    use vanyline_crds::{OwnerSpec, OwnerStatus};

    /// Owner de test : `namespace` et `conditions` posés dans le status (`None` => status absent
    /// quand `namespace` est `None` ET `conditions` est `Value::Null`).
    fn owner_with(namespace: Option<&str>, conditions: serde_json::Value) -> Owner {
        let mut owner = Owner::new(
            "alice",
            OwnerSpec {
                home_size: None,
                home_storage_class: None,
                home_access_mode: None,
                project_defaults: None,
                application_ref: None,
                egress: Vec::new(),
            },
        );
        owner.status = Some(OwnerStatus {
            namespace: namespace.map(str::to_string),
            conditions: serde_json::from_value(conditions).expect("conditions valides"),
            ..OwnerStatus::default()
        });
        owner
    }

    fn ready_cond(status: &str) -> serde_json::Value {
        json!([{
            "type": "Ready",
            "status": status,
            "lastTransitionTime": "2026-10-19T00:00:00Z",
            "message": "",
            "reason": "Reconciled"
        }])
    }

    fn owner_ready() -> Owner {
        owner_with(Some("app-alice"), ready_cond("True"))
    }

    fn owner_not_ready() -> Owner {
        owner_with(None, json!([]))
    }

    // Scenario: owner_pret_demande_namespace_et_condition_ready
    #[test]
    fn owner_is_ready_vrai_avec_namespace_et_ready_true() {
        assert!(owner_is_ready(&owner_ready()));
    }

    #[test]
    fn owner_is_ready_faux_sans_namespace() {
        assert!(!owner_is_ready(&owner_with(None, ready_cond("True"))));
    }

    #[test]
    fn owner_is_ready_faux_sans_condition_ready() {
        let autre = json!([{
            "type": "Other", "status": "True", "lastTransitionTime": "2026-10-19T00:00:00Z",
            "message": "", "reason": ""
        }]);
        assert!(!owner_is_ready(&owner_with(Some("app-alice"), autre)));
    }

    #[test]
    fn owner_is_ready_faux_si_ready_false() {
        assert!(!owner_is_ready(&owner_with(
            Some("app-alice"),
            ready_cond("False")
        )));
    }

    #[test]
    fn owner_is_ready_faux_sans_status() {
        let mut owner = owner_ready();
        owner.status = None;
        assert!(!owner_is_ready(&owner));
    }

    // Scenario: attente_de_l_owner_avant_la_creation_du_project
    #[tokio::test(start_paused = true)]
    async fn wait_owner_ready_une_seule_lecture_si_deja_pret() {
        let calls = Cell::new(0u32);
        wait_owner_ready_with(
            || {
                calls.set(calls.get() + 1);
                let owner = owner_ready();
                async move { Ok::<Owner, String>(owner) }
            },
            Duration::from_secs(OWNER_READY_TIMEOUT_SECS),
            Duration::from_millis(500),
        )
        .await;
        assert_eq!(calls.get(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn wait_owner_ready_rend_la_main_a_la_troisieme_lecture() {
        let calls = Cell::new(0u32);
        wait_owner_ready_with(
            || {
                calls.set(calls.get() + 1);
                let owner = if calls.get() >= 3 {
                    owner_ready()
                } else {
                    owner_not_ready()
                };
                async move { Ok::<Owner, String>(owner) }
            },
            Duration::from_secs(OWNER_READY_TIMEOUT_SECS),
            Duration::from_millis(500),
        )
        .await;
        assert_eq!(calls.get(), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn wait_owner_ready_erreur_de_lecture_vaut_non_pret() {
        let calls = Cell::new(0u32);
        wait_owner_ready_with(
            || {
                calls.set(calls.get() + 1);
                let res = if calls.get() >= 2 {
                    Ok(owner_ready())
                } else {
                    Err("404 Not Found".to_string())
                };
                async move { res }
            },
            Duration::from_secs(OWNER_READY_TIMEOUT_SECS),
            Duration::from_millis(500),
        )
        .await;
        assert_eq!(calls.get(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn wait_owner_ready_jamais_pret_rend_la_main_apres_la_borne() {
        let calls = Cell::new(0u32);
        let start = tokio::time::Instant::now();
        wait_owner_ready_with(
            || {
                calls.set(calls.get() + 1);
                let owner = owner_not_ready();
                async move { Ok::<Owner, String>(owner) }
            },
            Duration::from_secs(OWNER_READY_TIMEOUT_SECS),
            Duration::from_millis(500),
        )
        .await;
        assert!(
            start.elapsed() >= Duration::from_secs(OWNER_READY_TIMEOUT_SECS),
            "la borne doit être atteinte avant de rendre la main"
        );
        assert!(calls.get() > 1, "scrutation répétée : {}", calls.get());
    }
}

#[cfg(test)]
mod identity_tests {
    use super::*;
    use crate::db::entities::projects;
    use crate::db::test_support::real_db;
    use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

    async fn user_id(db: &sea_orm::DatabaseConnection, subject: &str) -> i32 {
        miryad_core::users::resolve_user(db, subject, None)
            .await
            .expect("user resolves")
            .id
    }

    async fn project_rows(db: &sea_orm::DatabaseConnection, owner: i32, name: &str) -> usize {
        projects::Entity::find()
            .filter(projects::Column::OwnerId.eq(owner))
            .filter(projects::Column::Name.eq(name))
            .all(db)
            .await
            .expect("query succeeds")
            .len()
    }

    // Scenario: creation_ecrit_la_ligne_d_identite (projects.sdd, bloc « Identité »).
    // La création pose la ligne (owner_id, name) AVANT la CR ; un second appel identique
    // la réutilise sans la dupliquer. Le câblage cluster (CR réussie → 201) est un
    // Scenario d'intégration (Tasks : « le câblage cluster des routes est couvert par la
    // validation et le déploiement »).
    #[tokio::test]
    async fn creation_ecrit_la_ligne_d_identite() {
        let db = real_db().await;
        let uid = user_id(&db, "sub-p1").await;

        let first = ensure_project_identity(&db, uid, "p1")
            .await
            .expect("identity write succeeds");
        assert!(first.inserted, "la première création insère la ligne");

        let second = ensure_project_identity(&db, uid, "p1")
            .await
            .expect("second identical write succeeds");
        assert!(
            !second.inserted,
            "un second appel identique réutilise la ligne sans la dupliquer"
        );
        assert_eq!(second.id, first.id, "la même ligne est réutilisée");
        assert_eq!(
            project_rows(&db, uid, "p1").await,
            1,
            "exactement une ligne (owner_id, p1)"
        );

        let row = projects::Entity::find_by_id(first.id)
            .one(&db)
            .await
            .expect("query succeeds")
            .expect("row exists");
        assert_eq!(row.owner_id, uid);
        assert_eq!(row.name, "p1");
    }

    // Scenario: echec_de_la_cr_retire_la_ligne (projects.sdd, bloc « Identité »).
    // Retrait CONDITIONNEL : la ligne n'est retirée après un échec de CR que si la
    // création a réellement inséré (`inserted`) ; une ligne préexistante survit.
    #[tokio::test]
    async fn echec_de_la_cr_retire_la_ligne() {
        let db = real_db().await;
        let uid = user_id(&db, "sub-p2").await;

        // Aucune ligne préexistante : la création insère → l'échec de la CR retire.
        let first = ensure_project_identity(&db, uid, "p2")
            .await
            .expect("insertion succeeds");
        assert!(first.inserted);
        remove_project_identity(&db, uid, "p2")
            .await
            .expect("retrait après échec de la CR");
        assert_eq!(
            project_rows(&db, uid, "p2").await,
            0,
            "aucune ligne p2 ne subsiste"
        );

        // Ligne déjà posée (création précédente) : le second appel ne l'insère pas →
        // l'échec de la CR ne retire PAS la ligne.
        ensure_project_identity(&db, uid, "p2")
            .await
            .expect("re-seed succeeds");
        let reused = ensure_project_identity(&db, uid, "p2")
            .await
            .expect("reuse succeeds");
        assert!(!reused.inserted, "la ligne préexistante est réutilisée");
        // (câblage du handler : `if identity.inserted { remove }` — ici `inserted` est
        // faux, donc aucun retrait.)
        assert_eq!(
            project_rows(&db, uid, "p2").await,
            1,
            "la ligne préexistante survit à l'échec de la CR"
        );
    }

    // Scenario: suppression_retire_la_ligne (projects.sdd, bloc « Identité »).
    // Suppression de la CR PUIS de la ligne ; le retrait de la ligne est idempotent.
    #[tokio::test]
    async fn suppression_retire_la_ligne() {
        let db = real_db().await;
        let uid = user_id(&db, "sub-p3").await;
        ensure_project_identity(&db, uid, "p3")
            .await
            .expect("seed via la création");

        remove_project_identity(&db, uid, "p3")
            .await
            .expect("retrait après suppression de la CR");
        assert_eq!(
            project_rows(&db, uid, "p3").await,
            0,
            "la ligne est supprimée après la CR"
        );

        // Un second retrait (ligne déjà absente) ne plante pas : idempotent.
        remove_project_identity(&db, uid, "p3")
            .await
            .expect("second retrait idempotent");
    }
}

#[cfg(test)]
mod suppression_flux_tests {
    use super::retirer_sources_flux;
    use super::retirer_sources_flux_avec;
    use crate::db::test_support::real_db;
    use crate::feeds::sources::Abonnement;
    use miryad_core::feeds::FeedsError;
    use miryad_core::feeds::FeedsFailure;
    use sea_orm::ColumnTrait;
    use sea_orm::ConnectionTrait;
    use sea_orm::EntityTrait;
    use sea_orm::ExprTrait;
    use sea_orm::PaginatorTrait;
    use sea_orm::QueryFilter;
    use sea_orm::Statement;
    use std::io::Write;
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::sync::PoisonError;

    /// Nombre de lignes d'une table (`COUNT(*)`, requête brute — patron
    /// `feeds::sources::tests`, helper privé recréé ici).
    async fn compte(db: &sea_orm::DatabaseConnection, table: &str) -> i64 {
        let stmt = Statement::from_sql_and_values(
            db.get_database_backend(),
            format!("SELECT COUNT(*) FROM {table}"),
            [],
        );
        db.query_one_raw(stmt)
            .await
            .expect("la requête de compte s'exécute")
            .expect("le compte répond une ligne")
            .try_get_by_index::<i64>(0)
            .expect("le compte se décode")
    }

    /// Nombre de lignes de déclaration (`vanyline_project_feeds`) de (`owner`, `projet`).
    async fn sources_pour(db: &sea_orm::DatabaseConnection, owner: i32, projet: &str) -> u64 {
        crate::feeds::entity::Entity::find()
            .filter(crate::feeds::entity::Column::OwnerId.eq(owner))
            .filter(crate::feeds::entity::Column::ProjectName.eq(projet))
            .count(db)
            .await
            .expect("le comptage des sources s'exécute")
    }

    /// Nombre d'abonnements de la crate (`miryad_feeds_subscriptions`) de (`owner`, `feed_id`).
    async fn abonnements_pour(db: &sea_orm::DatabaseConnection, owner: i32, feed_id: i32) -> u64 {
        miryad_core::feeds::entity::subscription::Entity::find()
            .filter(miryad_core::feeds::entity::subscription::Column::UserId.eq(owner))
            .filter(miryad_core::feeds::entity::subscription::Column::FeedId.eq(feed_id))
            .count(db)
            .await
            .expect("le comptage des abonnements s'exécute")
    }

    /// Pose la ligne de déclaration (`vanyline_project_feeds`) — seed direct : la
    /// production écrit par `ajouter_source`, hors périmètre de ce Scenario.
    async fn ligne_source(
        db: &sea_orm::DatabaseConnection,
        owner: i32,
        projet: &str,
        url: &str,
        feed_id: i32,
    ) {
        crate::feeds::entity::Entity::insert(crate::feeds::entity::ActiveModel {
            id: sea_orm::ActiveValue::NotSet,
            owner_id: sea_orm::ActiveValue::Set(owner),
            project_name: sea_orm::ActiveValue::Set(projet.to_string()),
            url: sea_orm::ActiveValue::Set(url.to_string()),
            label: sea_orm::ActiveValue::Set("flux".to_string()),
            kind: sea_orm::ActiveValue::Set("autre".to_string()),
            feed_id: sea_orm::ActiveValue::Set(feed_id),
            created_at: sea_orm::ActiveValue::NotSet,
        })
        .exec(db)
        .await
        .expect("la ligne de source se pose");
    }

    /// Pose l'abonnement de la crate (`miryad_feeds_subscriptions`) — seed direct.
    async fn abonnement(db: &sea_orm::DatabaseConnection, owner: i32, feed_id: i32) {
        miryad_core::feeds::entity::subscription::Entity::insert(
            miryad_core::feeds::entity::subscription::ActiveModel {
                id: sea_orm::ActiveValue::NotSet,
                user_id: sea_orm::ActiveValue::Set(owner),
                feed_id: sea_orm::ActiveValue::Set(feed_id),
                created_at: sea_orm::ActiveValue::Set(chrono::Utc::now()),
            },
        )
        .exec(db)
        .await
        .expect("l'abonnement se pose");
    }

    /// Résout (ou crée) l'utilisateur `sujet` et rend son id.
    async fn utilisateur(db: &sea_orm::DatabaseConnection, sujet: &str) -> i32 {
        miryad_core::users::resolve_user(db, sujet, None)
            .await
            .expect("le compte se résout")
            .id
    }

    /// `AppState` de test (même forme que `feeds::sources::tests::etat` — helper privé,
    /// recréé ici) : service de flux ABSENT — le nettoyage générique n'en dépend pas, la
    /// seam est injectée.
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
            widgets: crate::widgets::runtime::WidgetRuntime::pour_tests(),
            feeds: None,
        }
    }

    /// Faux [`Abonnement`] SANS réseau (patron `feeds::sources::tests::FauxAbonnement` —
    /// privé, recréé ici) : `desabonner` retire la vraie ligne d'abonnement de la crate et
    /// journalise les appels ; `echouer` force un refus (clause « journalisé et non
    /// bloquant »). `souscrire` n'est jamais appelé par le nettoyage.
    struct FauxAbonnement {
        db: sea_orm::DatabaseConnection,
        appels: Mutex<Vec<i32>>,
        echouer: bool,
    }

    impl FauxAbonnement {
        fn nouveau(db: sea_orm::DatabaseConnection, echouer: bool) -> Self {
            Self {
                db,
                appels: Mutex::new(Vec::new()),
                echouer,
            }
        }
    }

    impl Abonnement for FauxAbonnement {
        async fn souscrire(&self, _user_id: i32, _url: &str) -> Result<i32, FeedsFailure> {
            // Jamais appelé par le nettoyage : refus net si un appel survient (l'`await`
            // maintient la signature `async` du trait — clippy `unused_async_trait_impl`).
            tokio::time::sleep(std::time::Duration::ZERO).await;
            Err(FeedsFailure::Invalid(FeedsError::NotConfigured))
        }

        async fn desabonner(&self, user_id: i32, feed_id: i32) -> Result<(), FeedsFailure> {
            self.appels
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(feed_id);
            if self.echouer {
                return Err(FeedsFailure::Invalid(FeedsError::FeedUnavailable));
            }
            let retire = miryad_core::feeds::entity::subscription::Entity::delete_many()
                .filter(
                    miryad_core::feeds::entity::subscription::Column::UserId
                        .eq(user_id)
                        .and(miryad_core::feeds::entity::subscription::Column::FeedId.eq(feed_id)),
                )
                .exec(&self.db)
                .await
                .expect("le désabonnement du faux s'exécute");
            if retire.rows_affected == 0 {
                return Err(FeedsError::NotFound.into());
            }
            Ok(())
        }
    }

    /// Scenario: `suppression_retire_les_sources_de_flux` (`projects.sdd`, décision
    /// 2026-12-20) — projet `p4` portant deux sources de flux, dont une partagée avec un
    /// autre projet `p5` de l'Owner ; le retrait des sources (après la CR et la ligne
    /// d'identité) supprime les lignes `project_feeds` de `p4`, retire l'abonnement de la
    /// source non partagée et CONSERVE celui de la source partagée. Le câblage cluster du
    /// handler (get + delete kube + 204) est un Scenario d'intégration — mêmes précédents
    /// que le bloc « Identité » : le nettoyage hors cluster est testé ici via la seam
    /// injectée.
    #[tokio::test]
    async fn suppression_retire_les_sources_de_flux() {
        let db = real_db().await;
        let owner = utilisateur(&db, "sub-p4").await;
        super::ensure_project_identity(&db, owner, "p4")
            .await
            .expect("l'identité de p4 se pose");
        super::ensure_project_identity(&db, owner, "p5")
            .await
            .expect("l'identité de p5 se pose");
        ligne_source(&db, owner, "p4", "https://example.org/partage.atom", 11).await;
        ligne_source(&db, owner, "p4", "https://example.org/p4-seul.atom", 22).await;
        ligne_source(&db, owner, "p5", "https://example.org/partage.atom", 11).await;
        abonnement(&db, owner, 11).await;
        abonnement(&db, owner, 22).await;
        let state = etat(db.clone());
        let faux = FauxAbonnement::nouveau(db.clone(), false);

        retirer_sources_flux_avec(&state, owner, "p4", &faux).await;

        assert_eq!(
            sources_pour(&db, owner, "p4").await,
            0,
            "les lignes project_feeds de p4 sont supprimées"
        );
        assert_eq!(
            sources_pour(&db, owner, "p5").await,
            1,
            "la source de p5 est intacte"
        );
        assert_eq!(
            abonnements_pour(&db, owner, 22).await,
            0,
            "l'abonnement de la source non partagée est retiré"
        );
        assert_eq!(
            abonnements_pour(&db, owner, 11).await,
            1,
            "l'abonnement de la source partagée est conservé"
        );
        assert_eq!(
            *faux.appels.lock().unwrap_or_else(PoisonError::into_inner),
            vec![22],
            "seul le flux orphelin est désabonné"
        );
        assert_eq!(
            compte(&db, "vanyline_projects").await,
            2,
            "les lignes d'identité des deux projets sont intactes (hors périmètre du retrait)"
        );
    }

    /// Scenario: `suppression_retire_les_sources_de_flux` (clause finale) — un échec de
    /// désabonnement est journalisé (SANS l'URL complète) et ne bloque pas la suppression.
    /// Test synchrone à runtime injecté pour capturer les traces (`with_default`
    /// synchrone, motif de `../../dashboards/host.rs`).
    #[test]
    fn echec_de_desabonnement_journalise_sans_url_et_non_bloquant() {
        const URL_SOURCE: &str = "https://example.org/a.atom?jeton=jeton-secret-42";
        const JETON: &str = "jeton-secret-42";
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime de test");
        let (journaux, ()) = capture_logs(|| {
            runtime.block_on(async {
                let db = real_db().await;
                let owner = utilisateur(&db, "sub-p6").await;
                super::ensure_project_identity(&db, owner, "p6")
                    .await
                    .expect("l'identité de p6 se pose");
                ligne_source(&db, owner, "p6", URL_SOURCE, 33).await;
                abonnement(&db, owner, 33).await;
                let state = etat(db.clone());
                let faux = FauxAbonnement::nouveau(db.clone(), true);

                // Ne bloque pas : rend (), aucune erreur propagée (le handler continue
                // vers son 204).
                retirer_sources_flux_avec(&state, owner, "p6", &faux).await;

                assert_eq!(
                    sources_pour(&db, owner, "p6").await,
                    0,
                    "la ligne de source est retirée"
                );
                assert_eq!(
                    abonnements_pour(&db, owner, 33).await,
                    1,
                    "l'abonnement subsiste : le désabonnement a échoué"
                );
            });
        });
        let texte = journaux.join("\n");
        assert!(
            journaux
                .iter()
                .any(|ligne| ligne.contains("retrait des sources de flux")),
            "l'échec de désabonnement est journalisé : {texte}"
        );
        assert!(
            !texte.contains(JETON) && !texte.contains(URL_SOURCE),
            "jamais l'URL complète dans le journal : {texte}"
        );
    }

    /// Même clause « ne bloque pas la suppression », côté seam de production : flux non
    /// monté (`state.feeds` absent — `VNL-APP-FDS-014`), [`retirer_sources_flux`] rend (),
    /// journalise et ne touche à aucune ligne.
    #[tokio::test]
    async fn flux_non_monte_ne_bloque_pas_la_suppression() {
        let db = real_db().await;
        let owner = utilisateur(&db, "sub-p7").await;
        super::ensure_project_identity(&db, owner, "p7")
            .await
            .expect("l'identité de p7 se pose");
        ligne_source(&db, owner, "p7", "https://example.org/x.atom", 44).await;
        let state = etat(db.clone());

        retirer_sources_flux(&state, owner, "p7").await;

        assert_eq!(
            sources_pour(&db, owner, "p7").await,
            1,
            "aucune source n'est retirée sans seam de production"
        );
        assert_eq!(
            abonnements_pour(&db, owner, 44).await,
            0,
            "aucun abonnement n'a été posé ni retiré (seed sans abonnement ici)"
        );
    }

    /// Support : capture des messages `tracing` émis pendant une fermeture (motif de
    /// `../../dashboards/host.rs` et `../sessions/events.rs`).
    fn capture_logs<T>(f: impl FnOnce() -> T) -> (Vec<String>, T) {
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
            .with_max_level(tracing::Level::WARN)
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
