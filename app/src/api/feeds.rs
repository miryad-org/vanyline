//! Routes REST des sources de veille d'un projet — contrat : `./feeds.sdd`
//! (`dsd/app/feeds.md#P-4`). Sous le routeur `/api` : gestion de la liste et lecture des
//! entrées. Chaque route résout l'Owner comme les routes de projet et appelle les fonctions
//! de service de `../feeds/sources.sdd` : aucune logique d'autorisation propre.
//!
//! Le routage est monté par `./mod.rs`. Les routes de la crate (`/api/v1/feeds`,
//! abonnements de l'utilisateur) existent en plus et sont étrangères à ce contrat.

use axum::Json;
use axum::extract::Path;
use axum::extract::Query;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::response::Response;
use serde::Deserialize;
use serde_json::json;

use miryad_core::auth::AuthUser;

use crate::AppState;
use crate::error::AppError;
use crate::feeds::sources;
use crate::feeds::sources::Abonnement;
use crate::feeds::sources::AbonnementCrate;
use crate::feeds::sources::Entree;
use crate::feeds::sources::NouvelleSource;
use crate::feeds::sources::Source;

/// « Valeur hors bornes » (`./feeds.sdd` `Raises` — 400) : marqueur porté par l'`AppError`
/// du service (`../feeds/sources.sdd`, motif établi par `../feeds/entity.rs` — pas de
/// variante dédiée tant que `../error.sdd` n'est pas amendée), traduit par [`ErreurFeeds`].
const CODE_VALEUR_HORS_BORNES: &str = "VNL-APP-FDS-010";
/// « Projet introuvable ou d'autrui (indistinct) » (`./feeds.sdd` `Raises` — 404).
const CODE_PROJET_INTROUVABLE: &str = "VNL-APP-FDS-011";
/// « Abonnement refusé par la crate — cause lisible, jamais l'URL complète »
/// (`./feeds.sdd` `Raises` — 422).
const CODE_ABONNEMENT_REFUSE: &str = "VNL-APP-FDS-012";
/// « Source déjà déclarée pour ce projet » (`./feeds.sdd` `Raises` — 409).
const CODE_SOURCE_DEJA_DECLAREE: &str = "VNL-APP-FDS-013";
/// « Flux éteints (crate non montée) » (`./feeds.sdd` `Raises` — 503).
const CODE_FLUX_INDISPONIBLE: &str = "VNL-APP-FDS-014";
/// Borne haute de `limit` (`./feeds.sdd` `Exposes` : ≤ 100 — une valeur hors bornes est un
/// 400 `VNL-APP-FDS-010`).
const LIMITE_ENTREES_MAX: u64 = 100;

/// Corps `POST /projects/{project}/feeds` (`Exposes`) : `{ url, label, kind }`. Les corps
/// inconnus sont refusés (`Must` : `deny_unknown_fields`).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CorpsNouvelleSource {
    /// URL du flux.
    pub url: String,
    /// Libellé court.
    pub label: String,
    /// Type libre (`issues`, `releases`, `autre`).
    pub kind: String,
}

impl CorpsNouvelleSource {
    /// La [`NouvelleSource`] à donner au service (`../feeds/sources.sdd`).
    fn nouvelle(&self) -> NouvelleSource {
        NouvelleSource {
            url: self.url.clone(),
            label: self.label.clone(),
            kind: self.kind.clone(),
        }
    }
}

/// Corps `PUT /projects/{project}/feeds/entries/{entry}/state` (`Exposes`) :
/// `{ read }`. Les corps inconnus sont refusés (`Must` : `deny_unknown_fields`).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CorpsEtat {
    /// État lu demandé.
    pub read: bool,
}

/// Paramètres `GET /projects/{project}/feeds/entries` (`Exposes`) : `unread` (booléen,
/// défaut faux) et `limit` (≤ 100, défaut 30 — borne haute vérifiée par la route,
/// `VNL-APP-FDS-010`).
#[derive(Debug, Deserialize)]
pub struct EntreesQuery {
    /// Ne rendre que les entrées non lues.
    #[serde(default)]
    pub unread: bool,
    /// Nombre maximal d'entrées.
    #[serde(default = "limite_defaut")]
    pub limit: u64,
}

/// Valeur par défaut de `limit` (`Exposes` : 30).
fn limite_defaut() -> u64 {
    30
}

/// Erreur rendue par les routes feeds (`Raises` de `./feeds.sdd`) : traduit l'`AppError`
/// du service (`InternalError` portant un marqueur `VNL-APP-FDS-*` — motif déjà établi par
/// `../feeds/entity.rs` : « pas de variante dédiée tant que `../error.sdd` n'est pas
/// amendée ») dans le statut de la table `Raises`, le message portant le marqueur suivi de
/// la cause lisible ; toute autre erreur est rendue par `AppError` elle-même.
#[derive(Debug)]
pub enum ErreurFeeds {
    /// Marqueur `VNL-APP-FDS-*` traduit : statut de la table `Raises` et message = le
    /// payload du service (marqueur + cause), jamais l'URL complète.
    Flux {
        /// Statut HTTP de la table `Raises`.
        statut: StatusCode,
        /// Message rendu (`{"error": message}`, même forme que `../error.rs`).
        message: String,
    },
    /// Toute autre `AppError` : son rendu propre (`../error.rs` — p. ex. `VNL-DB-006` → 500).
    App(AppError),
}

impl ErreurFeeds {
    /// Traduit une [`AppError`] de service : une `InternalError` portant un marqueur
    /// `VNL-APP-FDS-*` devient [`ErreurFeeds::Flux`] avec le statut de la table `Raises`
    /// de `./feeds.sdd` ; toute autre erreur garde son rendu propre.
    fn traduire(erreur: AppError) -> Self {
        let AppError::InternalError(payload) = &erreur else {
            return Self::App(erreur);
        };
        match statut_flux(payload) {
            Some(statut) => Self::Flux {
                statut,
                message: payload.clone(),
            },
            None => Self::App(erreur),
        }
    }
}

impl IntoResponse for ErreurFeeds {
    fn into_response(self) -> Response {
        match self {
            Self::Flux { statut, message } => {
                (statut, Json(json!({ "error": message }))).into_response()
            }
            Self::App(erreur) => erreur.into_response(),
        }
    }
}

/// Statut de la table `Raises` de `./feeds.sdd` pour un marqueur de flux, `None` pour tout
/// autre payload (rendu par [`AppError`] lui-même).
fn statut_flux(payload: &str) -> Option<StatusCode> {
    match marqueur(payload) {
        CODE_VALEUR_HORS_BORNES => Some(StatusCode::BAD_REQUEST),
        CODE_PROJET_INTROUVABLE => Some(StatusCode::NOT_FOUND),
        CODE_ABONNEMENT_REFUSE => Some(StatusCode::UNPROCESSABLE_ENTITY),
        CODE_SOURCE_DEJA_DECLAREE => Some(StatusCode::CONFLICT),
        CODE_FLUX_INDISPONIBLE => Some(StatusCode::SERVICE_UNAVAILABLE),
        _ => None,
    }
}

/// Marqueur d'un payload de service — sa tête jusqu'au premier `:` (les payloads sont
/// construits en `"{CODE}: {cause}"`, `../feeds/sources.sdd`).
fn marqueur(payload: &str) -> &str {
    payload.split_once(':').map_or(payload, |(tete, _)| tete)
}

/// Seam de production de POST/DELETE : `subscribe`/`unsubscribe` de la crate sur le service
/// de l'état (`../feeds/sources.sdd`) — `VNL-APP-FDS-014` (503) quand le moteur de flux
/// n'est pas monté (`Raises` de `./feeds.sdd`).
fn abonnement(state: &AppState) -> Result<AbonnementCrate, ErreurFeeds> {
    AbonnementCrate::nouveau(state).map_err(ErreurFeeds::traduire)
}

/// `GET /projects/{project}/feeds` — les sources du projet de l'appelant
/// (`[{ id, url, label, kind, created_at }]`, par date de création). Ne lit pas la crate :
/// les flux éteints ne l'empêchent pas.
///
/// # Errors
///
/// [`ErreurFeeds`] — 404 `VNL-APP-FDS-011` projet introuvable ou d'autrui (indistinct) ;
/// pannes de base (`../error.rs`).
pub async fn list_feeds(
    State(state): State<AppState>,
    user: AuthUser,
    Path(project): Path<String>,
) -> Result<Json<Vec<Source>>, ErreurFeeds> {
    sources::lister_sources(&state, &user.subject, &project)
        .await
        .map_err(ErreurFeeds::traduire)
        .map(Json)
}

/// `POST /projects/{project}/feeds` — déclare une source : corps `{ url, label, kind }`
/// (corps inconnus refusés), abonnement de l'Owner au flux (garde réseau et plafond par la
/// crate), 201 avec la source rendue (`{ id, url, label, kind, created_at }` — jamais le
/// `feed_id` de la crate, `Must not`).
///
/// # Errors
///
/// [`ErreurFeeds`] — 400 `VNL-APP-FDS-010` valeur hors bornes ; 404 `VNL-APP-FDS-011`
/// projet introuvable ou d'autrui ; 409 `VNL-APP-FDS-013` source déjà déclarée ;
/// 422 `VNL-APP-FDS-012` abonnement refusé par la crate (cause lisible dans `message`,
/// jamais l'URL complète) ; 503 `VNL-APP-FDS-014` flux éteints (moteur absent).
pub async fn create_feed(
    State(state): State<AppState>,
    user: AuthUser,
    Path(project): Path<String>,
    Json(corps): Json<CorpsNouvelleSource>,
) -> Result<(StatusCode, Json<Source>), ErreurFeeds> {
    creer(
        &state,
        &user.subject,
        &project,
        &corps.nouvelle(),
        &abonnement(&state)?,
    )
    .await
}

/// `DELETE /projects/{project}/feeds/{id}` — retire une source ; 204.
///
/// # Errors
///
/// [`ErreurFeeds`] — 404 `VNL-APP-FDS-011` projet introuvable ou d'autrui, OU source hors
/// du projet (indistinct) ; 422 `VNL-APP-FDS-012` désabonnement refusé par la crate ;
/// 503 `VNL-APP-FDS-014` flux éteints (moteur absent).
pub async fn delete_feed(
    State(state): State<AppState>,
    user: AuthUser,
    Path((project, id)): Path<(String, i32)>,
) -> Result<StatusCode, ErreurFeeds> {
    retirer(&state, &user.subject, &project, id, &abonnement(&state)?).await
}

/// `GET /projects/{project}/feeds/entries` — les entrées des sources DU PROJET seulement
/// (`[{ id, source_id, source_label, title, link, published_at, summary, content, read }]`),
/// de la plus récente à la plus ancienne ; `title` et `summary` rendus TELS QUELS (texte —
/// la route n'assainit rien, `Must` ; le front les affiche en texte, `FR-5`) ; `content` :
/// le HTML déjà assaini à l'ingestion par miryad-core, `null` s'il n'y en a pas, borné à
/// 64 Kio coupé sur une frontière de caractère (`Scenario`).
///
/// # Errors
///
/// [`ErreurFeeds`] — 400 `VNL-APP-FDS-010` `limit` hors bornes (> 100) ; 404
/// `VNL-APP-FDS-011` projet introuvable ou d'autrui ; 503 `VNL-APP-FDS-014` flux éteints.
pub async fn list_feed_entries(
    State(state): State<AppState>,
    user: AuthUser,
    Path(project): Path<String>,
    Query(query): Query<EntreesQuery>,
) -> Result<Json<Vec<Entree>>, ErreurFeeds> {
    // Borne `Exposes` : valeur hors bornes → 400 (`Raises`, `VNL-APP-FDS-010`), message
    // fixe sans la valeur de la requête.
    if query.limit > LIMITE_ENTREES_MAX {
        return Err(ErreurFeeds::Flux {
            statut: StatusCode::BAD_REQUEST,
            message: format!(
                "{CODE_VALEUR_HORS_BORNES}: limit must be at most {LIMITE_ENTREES_MAX}"
            ),
        });
    }
    sources::lister_entrees(&state, &user.subject, &project, query.unread, query.limit)
        .await
        .map_err(ErreurFeeds::traduire)
        .map(Json)
}

/// `PUT /projects/{project}/feeds/entries/{entry}/state` — pose l'état lu de l'appelant
/// sur une entrée d'une source de ce projet ; 204.
///
/// # Errors
///
/// [`ErreurFeeds`] — 404 `VNL-APP-FDS-011` projet introuvable ou d'autrui, OU entrée hors
/// du projet (indistinct) ; 503 `VNL-APP-FDS-014` flux éteints (moteur absent).
pub async fn put_entry_state(
    State(state): State<AppState>,
    user: AuthUser,
    Path((project, entree)): Path<(String, i64)>,
    Json(corps): Json<CorpsEtat>,
) -> Result<StatusCode, ErreurFeeds> {
    sources::definir_etat_entree(&state, &user.subject, &project, entree, corps.read)
        .await
        .map_err(ErreurFeeds::traduire)
        .map(|()| StatusCode::NO_CONTENT)
}

/// Cœur de `create_feed` avec la seam d'abonnement en paramètre — convention de
/// `../feeds/sources.sdd` (seam injectable pour tester sans réseau) ; le handler câble la
/// seam de production ([`abonnement`]).
///
/// # Errors
///
/// [`ErreurFeeds`] — la table `Raises` de [`create_feed`].
pub(crate) async fn creer<A: Abonnement + ?Sized>(
    state: &AppState,
    subject: &str,
    project: &str,
    nouvelle: &NouvelleSource,
    abonnement: &A,
) -> Result<(StatusCode, Json<Source>), ErreurFeeds> {
    sources::ajouter_source(state, subject, project, nouvelle, abonnement)
        .await
        .map_err(ErreurFeeds::traduire)
        .map(|source| (StatusCode::CREATED, Json(source)))
}

/// Cœur de `delete_feed` avec la seam d'abonnement en paramètre (même convention).
///
/// # Errors
///
/// [`ErreurFeeds`] — la table `Raises` de [`delete_feed`].
pub(crate) async fn retirer<A: Abonnement + ?Sized>(
    state: &AppState,
    subject: &str,
    project: &str,
    id: i32,
    abonnement: &A,
) -> Result<StatusCode, ErreurFeeds> {
    sources::retirer_source(state, subject, project, id, abonnement)
        .await
        .map_err(ErreurFeeds::traduire)
        .map(|()| StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::CorpsEtat;
    use super::CorpsNouvelleSource;
    use super::EntreesQuery;
    use super::ErreurFeeds;
    use super::create_feed;
    use super::creer;
    use super::delete_feed;
    use super::list_feed_entries;
    use super::list_feeds;
    use super::put_entry_state;
    use super::retirer;
    use crate::db::test_support::real_db;
    use crate::feeds::sources::Abonnement;
    use crate::feeds::sources::NouvelleSource;
    use axum::Json;
    use axum::extract::Path;
    use axum::extract::Query;
    use axum::extract::State;
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    use miryad_core::auth::AuthUser;
    use miryad_core::feeds::FeedsFailure;
    use miryad_core::feeds::FeedsLimits;
    use miryad_core::feeds::FeedsNetPolicy;
    use miryad_core::feeds::FeedsService;
    use sea_orm::ActiveValue::NotSet;
    use sea_orm::ActiveValue::Set;
    use sea_orm::ColumnTrait;
    use sea_orm::EntityTrait;
    use sea_orm::PaginatorTrait;
    use sea_orm::QueryFilter;

    /// Marqueur « valeur hors bornes » (`./feeds.sdd` `Raises`).
    const MARQUEUR_010: &str = "VNL-APP-FDS-010";
    /// Marqueur « projet introuvable ou d'autrui » (`./feeds.sdd` `Raises`).
    const MARQUEUR_011: &str = "VNL-APP-FDS-011";
    /// Marqueur « abonnement refusé par la crate » (`./feeds.sdd` `Raises`).
    const MARQUEUR_012: &str = "VNL-APP-FDS-012";
    /// Marqueur « source déjà déclarée » (`./feeds.sdd` `Raises`).
    const MARQUEUR_013: &str = "VNL-APP-FDS-013";
    /// Marqueur « flux éteints » (`./feeds.sdd` `Raises`).
    const MARQUEUR_014: &str = "VNL-APP-FDS-014";
    /// Borne du `content` rendu (`./feeds.sdd` Scenario « le contenu d'une entrée est
    /// rendu » : borné à 64 Kio).
    const CONTENU_MAX_RENDU: usize = 64 * 1024;

    /// `AppState` de test sur la base fournie, avec ou sans service de flux (`feeds` présent
    /// = moteur monté ; même forme que les tests de `../feeds/sources.rs`).
    fn etat(db: sea_orm::DatabaseConnection, feeds: Option<FeedsService>) -> crate::AppState {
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
            k8s: std::sync::Arc::new(tokio::sync::Mutex::new(None)),
            auth: crate::auth::test_support::test_auth_state_with_db(db),
            shared_sandbox_state: crate::ws::sandbox_state::SharedState::new(),
            workflow: None,
            feeds,
            widgets: crate::widgets::runtime::WidgetRuntime::pour_tests(),
        }
    }

    /// [`FeedsService`] de test sur la base fournie (politique et bornes par défaut de la
    /// crate — même constructeur que les tests de `../feeds/sources.rs`).
    fn service_de(db: &sea_orm::DatabaseConnection) -> FeedsService {
        FeedsService::new(
            db.clone(),
            FeedsNetPolicy::default(),
            FeedsLimits::default(),
        )
        .expect("le service se construit sur les bornes par défaut")
    }

    /// L'appelant `subject` tel que l'extracteur `AuthUser` le fournit.
    fn appelant(subject: &str) -> AuthUser {
        AuthUser {
            subject: subject.to_string(),
            email: Some(format!("{subject}@example.com")),
            id_token: format!("id-token-{subject}"),
        }
    }

    /// Crée (ou retrouve) l'utilisateur `sujet` et rend son identifiant.
    async fn utilisateur(db: &sea_orm::DatabaseConnection, sujet: &str) -> i32 {
        miryad_core::users::resolve_user(db, sujet, None)
            .await
            .expect("le compte se résout")
            .id
    }

    /// Pose la ligne de projet `vanyline_projects` (owner `owner`, nom `name`).
    async fn projet(db: &sea_orm::DatabaseConnection, owner: i32, name: &str) {
        crate::db::entities::projects::Entity::insert(crate::db::entities::projects::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            name: Set(name.to_string()),
            missing_since: NotSet,
            created_at: NotSet,
        })
        .exec(db)
        .await
        .expect("le projet se pose");
    }

    /// Pose une ligne de DÉCLARATION `vanyline_project_feeds` (fixture — hors route, le
    /// cycle complet étant testé par `cycle_d_une_source`) et rend son identifiant.
    async fn source_declaree(
        db: &sea_orm::DatabaseConnection,
        owner: i32,
        projet: &str,
        url: &str,
        label: &str,
        kind: &str,
        feed_id: i32,
    ) -> i32 {
        crate::feeds::entity::Entity::insert(crate::feeds::entity::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            project_name: Set(projet.to_string()),
            url: Set(url.to_string()),
            label: Set(label.to_string()),
            kind: Set(kind.to_string()),
            feed_id: Set(feed_id),
            created_at: NotSet,
        })
        .exec(db)
        .await
        .expect("la source déclarée se pose")
        .last_insert_id
    }

    /// Pose un flux dans la table de la crate (fixture : l'abonnement est la règle d'accès
    /// de la crate — `list_entries`/`get_entry` n'atteignent qu'un flux suivi).
    async fn flux_crate(db: &sea_orm::DatabaseConnection, url: &str) -> i32 {
        let maintenant = chrono::Utc::now();
        miryad_core::feeds::entity::feed::Entity::insert(
            miryad_core::feeds::entity::feed::ActiveModel {
                id: NotSet,
                url_hash: Set(url.to_string()),
                url: Set(url.to_string()),
                title: Set(None),
                etag: Set(None),
                last_modified: Set(None),
                last_fetched_at: Set(None),
                last_success_at: Set(None),
                next_fetch_at: Set(maintenant),
                created_at: Set(maintenant),
                failure_count: Set(0),
            },
        )
        .exec(db)
        .await
        .expect("le flux de la fixture s'écrit")
        .last_insert_id
    }

    /// Pose l'abonnement de `user_id` au flux `feed_id` dans la table de la crate.
    async fn abonnement_crate(db: &sea_orm::DatabaseConnection, user_id: i32, feed_id: i32) {
        miryad_core::feeds::entity::subscription::Entity::insert(
            miryad_core::feeds::entity::subscription::ActiveModel {
                id: NotSet,
                user_id: Set(user_id),
                feed_id: Set(feed_id),
                created_at: Set(chrono::Utc::now()),
            },
        )
        .exec(db)
        .await
        .expect("l'abonnement de la fixture s'écrit");
    }

    /// Pose une entrée dans le flux `feed_id` de la crate (semaille de test — la production
    /// n'y écrit que par les fonctions publiques de la crate). `resume` et `contenu`
    /// simulent le dépôt de l'ingestion : `contenu` est le HTML « déjà assaini à
    /// l'ingestion par miryad-core » (`./feeds.sdd` Scenario).
    async fn entree_crate(
        db: &sea_orm::DatabaseConnection,
        feed_id: i32,
        identite: &str,
        titre: &str,
        resume: Option<&str>,
        contenu: Option<&str>,
    ) -> i64 {
        miryad_core::feeds::entity::entry::Entity::insert(
            miryad_core::feeds::entity::entry::ActiveModel {
                id: NotSet,
                feed_id: Set(feed_id),
                identity: Set(identite.to_string()),
                title: Set(Some(titre.to_string())),
                link: Set(Some("https://example.org/a#1".to_string())),
                summary: Set(resume.map(str::to_string)),
                content: Set(contenu.map(str::to_string)),
                author: Set(None),
                published_at: Set(None),
                updated_at: Set(None),
                fetched_at: Set(chrono::Utc::now()),
            },
        )
        .exec(db)
        .await
        .expect("l'entrée de la fixture s'écrit")
        .last_insert_id
    }

    /// Corps rendu d'une `ErreurFeeds` (même motif que les tests de `api/artifacts.rs`).
    async fn render(err: ErreurFeeds) -> (StatusCode, serde_json::Value) {
        let (parts, body) = err.into_response().into_parts();
        let bytes = axum::body::to_bytes(body, usize::MAX)
            .await
            .expect("corps lisible");
        (
            parts.status,
            serde_json::from_slice(&bytes).expect("corps JSON"),
        )
    }

    /// Le champ `error` d'un corps d'erreur rendu.
    fn erreur_message(corps: &serde_json::Value) -> String {
        corps
            .get("error")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_string()
    }

    /// Rend l'erreur d'un appel de route qui DOIT répondre une erreur (`Ok` est un échec
    /// du test — les appels de comparaison d'erreurs partagent ce rendu).
    async fn rendu<T>(resultat: Result<T, ErreurFeeds>) -> (StatusCode, serde_json::Value) {
        match resultat {
            Ok(_) => panic!("la route doit répondre une erreur"),
            Err(erreur) => render(erreur).await,
        }
    }

    /// Même 404 et même corps, portant le marqueur `VNL-APP-FDS-011`, pour « projet
    /// d'autrui » et « projet inexistant » (`Raises` de `./feeds.sdd` : sans distinction,
    /// aucune fuite d'existence).
    fn assert_indistincte(
        (statut_autrui, corps_autrui): (StatusCode, serde_json::Value),
        (statut_inconnu, corps_inconnu): (StatusCode, serde_json::Value),
    ) {
        assert_eq!(
            statut_autrui,
            StatusCode::NOT_FOUND,
            "le projet d'un autre utilisateur rend 404"
        );
        assert_eq!(
            statut_inconnu,
            StatusCode::NOT_FOUND,
            "le projet inexistant rend 404"
        );
        assert_eq!(
            corps_autrui, corps_inconnu,
            "même réponse pour « inexistant » et « à un autre »"
        );
        assert!(
            erreur_message(&corps_autrui).contains(MARQUEUR_011),
            "VNL-APP-FDS-011 attendu : {}",
            erreur_message(&corps_autrui)
        );
    }

    /// Faux [`Abonnement`] SANS réseau et sans tables de la crate : les Scenarios de CE
    /// fichier verrouillent le contrat des routes (statuts, listes rendues), pas
    /// l'abonnement — déjà verrouillé par les tests de `../feeds/sources.rs`
    /// (convention seam : `../feeds/sources.sdd`).
    struct FauxAbonnement;

    // La seam est un trait à méthodes async (`../feeds/sources.sdd`) : le faux répond
    // immédiatement, sans I/O — exemption citant la spec (harnais `tooling.sdd`).
    #[allow(clippy::unused_async_trait_impl)]
    impl Abonnement for FauxAbonnement {
        async fn souscrire(&self, _user_id: i32, _url: &str) -> Result<i32, FeedsFailure> {
            Ok(7)
        }

        async fn desabonner(&self, _user_id: i32, _feed_id: i32) -> Result<(), FeedsFailure> {
            Ok(())
        }
    }

    /// Scenario: `cycle d'une source` (`./feeds.sdd`) — un projet de l'utilisateur ; POST
    /// puis GET puis DELETE sur `/projects/p/feeds` : 201, la liste contient la source,
    /// 204, la liste est vide.
    #[tokio::test]
    async fn cycle_d_une_source() {
        let db = real_db().await;
        let alice = utilisateur(&db, "alice").await;
        projet(&db, alice, "p").await;
        let state = etat(db.clone(), None);

        // POST — 201, la source rendue (seam factice : sans réseau).
        let nouvelle = NouvelleSource {
            url: "https://example.org/releases.atom".to_string(),
            label: "releases".to_string(),
            kind: "releases".to_string(),
        };
        let (statut, Json(source)) = creer(&state, "alice", "p", &nouvelle, &FauxAbonnement)
            .await
            .expect("la source s'ajoute");
        assert_eq!(statut, StatusCode::CREATED, "201 à la création");
        assert_eq!(source.url, nouvelle.url);
        assert_eq!(source.label, nouvelle.label);
        assert_eq!(source.kind, nouvelle.kind);

        // `Exposes` — exactement id/url/label/kind/created_at ; jamais le `feed_id` de la
        // crate ni un identifiant d'abonnement (`Must not`).
        let brut = serde_json::to_value(&source).expect("la source se sérialise");
        let objet = brut.as_object().expect("c'est un objet JSON");
        assert_eq!(objet.len(), 5, "seulement les cinq champs rendus");
        for cle in ["id", "url", "label", "kind", "created_at"] {
            assert!(objet.contains_key(cle), "la clé {cle} doit être rendue");
        }
        assert!(
            objet.get("feed_id").is_none(),
            "le feed_id de la crate n'est jamais exposé"
        );

        // GET — la liste contient la source.
        let Json(liste) = list_feeds(
            State(state.clone()),
            appelant("alice"),
            Path("p".to_string()),
        )
        .await
        .expect("la liste se rend");
        assert_eq!(liste.len(), 1, "la source figure dans la liste");
        assert_eq!(liste[0].id, source.id);

        // DELETE — 204.
        let statut = retirer(&state, "alice", "p", source.id, &FauxAbonnement)
            .await
            .expect("la source se retire");
        assert_eq!(statut, StatusCode::NO_CONTENT, "204 au retrait");

        // La liste est vide.
        let Json(liste) = list_feeds(
            State(state.clone()),
            appelant("alice"),
            Path("p".to_string()),
        )
        .await
        .expect("la liste se rend");
        assert!(liste.is_empty(), "la liste est vide après le retrait");
    }

    /// Scenario: `adresse refusée` (`./feeds.sdd`) — le corps
    /// `{"url":"http://10.0.0.1/a","label":"x","kind":"autre"}` ; POST : 422, message
    /// lisible, GET rend une liste vide. L'adresse littérale privée est refusée par la
    /// garde réseau de la crate AVANT toute requête (même banc que
    /// `../feeds/sources.rs::adresse_non_publique`) : le handler complet est exercé ici.
    #[tokio::test]
    async fn adresse_refusee() {
        let db = real_db().await;
        let alice = utilisateur(&db, "alice").await;
        projet(&db, alice, "p").await;
        let state = etat(db.clone(), Some(service_de(&db)));

        // Le corps du Scenario, désérialisé comme la route le désérialise.
        let corps: CorpsNouvelleSource =
            serde_json::from_str(r#"{"url":"http://10.0.0.1/a","label":"x","kind":"autre"}"#)
                .expect("le corps du Scenario se désérialise");

        let erreur = create_feed(
            State(state.clone()),
            appelant("alice"),
            Path("p".to_string()),
            Json(corps),
        )
        .await
        .expect_err("l'adresse privée est refusée par la garde réseau de la crate");
        let (statut, corps_json) = render(erreur).await;
        assert_eq!(
            statut,
            StatusCode::UNPROCESSABLE_ENTITY,
            "422 sur un abonnement refusé par la crate"
        );
        let message = erreur_message(&corps_json);
        assert!(
            message.contains(MARQUEUR_012),
            "VNL-APP-FDS-012 attendu : {message}"
        );
        assert!(
            message.contains("MRD-FEEDS"),
            "la cause lisible de la crate suit le code : {message}"
        );
        assert!(
            !message.contains("10.0.0.1"),
            "jamais l'URL complète dans un refus de garde réseau : {message}"
        );

        // GET rend une liste vide — rien n'est écrit.
        let Json(liste) = list_feeds(
            State(state.clone()),
            appelant("alice"),
            Path("p".to_string()),
        )
        .await
        .expect("la liste se rend");
        assert!(liste.is_empty(), "la liste reste vide");
    }

    /// Scenario: `autrui` (`./feeds.sdd`) — un projet d'un autre utilisateur ; chaque route
    /// le vise : 404 partout, la MÊME réponse que pour un projet inexistant.
    #[tokio::test]
    async fn autrui() {
        let db = real_db().await;
        let bob = utilisateur(&db, "bob").await;
        utilisateur(&db, "alice").await;
        projet(&db, bob, "prive").await;
        let state = etat(db.clone(), Some(service_de(&db)));

        // Chaque route : « projet d'autrui » et « projet inexistant » sont indistingables
        // — 404, même corps, marqueur `VNL-APP-FDS-011` (`Raises` de `./feeds.sdd`).
        let b = list_feeds(
            State(state.clone()),
            appelant("alice"),
            Path("prive".to_string()),
        )
        .await;
        let i = list_feeds(
            State(state.clone()),
            appelant("alice"),
            Path("inconnu".to_string()),
        )
        .await;
        assert_indistincte(rendu(b).await, rendu(i).await);
        let nouvelle = || CorpsNouvelleSource {
            url: "https://example.org/a.atom".to_string(),
            label: "flux".to_string(),
            kind: "autre".to_string(),
        };
        let b = create_feed(
            State(state.clone()),
            appelant("alice"),
            Path("prive".to_string()),
            Json(nouvelle()),
        )
        .await;
        let i = create_feed(
            State(state.clone()),
            appelant("alice"),
            Path("inconnu".to_string()),
            Json(nouvelle()),
        )
        .await;
        assert_indistincte(rendu(b).await, rendu(i).await);
        let b = delete_feed(
            State(state.clone()),
            appelant("alice"),
            Path(("prive".to_string(), 1)),
        )
        .await;
        let i = delete_feed(
            State(state.clone()),
            appelant("alice"),
            Path(("inconnu".to_string(), 1)),
        )
        .await;
        assert_indistincte(rendu(b).await, rendu(i).await);
        let entrees = || EntreesQuery {
            unread: false,
            limit: 30,
        };
        let b = list_feed_entries(
            State(state.clone()),
            appelant("alice"),
            Path("prive".to_string()),
            Query(entrees()),
        )
        .await;
        let i = list_feed_entries(
            State(state.clone()),
            appelant("alice"),
            Path("inconnu".to_string()),
            Query(entrees()),
        )
        .await;
        assert_indistincte(rendu(b).await, rendu(i).await);
        let b = put_entry_state(
            State(state.clone()),
            appelant("alice"),
            Path(("prive".to_string(), 1)),
            Json(CorpsEtat { read: true }),
        )
        .await;
        let i = put_entry_state(
            State(state.clone()),
            appelant("alice"),
            Path(("inconnu".to_string(), 1)),
            Json(CorpsEtat { read: true }),
        )
        .await;
        assert_indistincte(rendu(b).await, rendu(i).await);
        // Rien n'a été écrit sur le projet d'autrui.
        let ecrites = crate::feeds::entity::Entity::find()
            .filter(crate::feeds::entity::Column::ProjectName.eq("prive"))
            .count(&db)
            .await
            .expect("le compte s'exécute");
        assert_eq!(ecrites, 0, "rien n'est écrit sur le projet d'autrui");
    }

    /// Scenario: `marquer lu` (`./feeds.sdd`) — une entrée non lue ; PUT `…/state`
    /// `{"read":true}` puis GET `entries?unread=true` : 204 puis l'entrée n'y figure plus.
    #[tokio::test]
    async fn marquer_lu() {
        let db = real_db().await;
        let alice = utilisateur(&db, "alice").await;
        projet(&db, alice, "p").await;
        let state = etat(db.clone(), Some(service_de(&db)));

        // Une source du projet, son flux et son entrée de la crate (fixtures : l'abonnement
        // est la règle d'accès de la crate).
        let flux = flux_crate(&db, "https://example.org/a.atom").await;
        abonnement_crate(&db, alice, flux).await;
        let source = source_declaree(
            &db,
            alice,
            "p",
            "https://example.org/a.atom",
            "flux A",
            "autre",
            flux,
        )
        .await;
        let id_entree = entree_crate(
            &db,
            flux,
            "e1",
            "<b>Entrée</b> & texte",
            Some("<p>Résumé<br/>brut</p>"),
            None,
        )
        .await;

        // PUT state — 204.
        let statut = put_entry_state(
            State(state.clone()),
            appelant("alice"),
            Path(("p".to_string(), id_entree)),
            Json(CorpsEtat { read: true }),
        )
        .await
        .expect("l'état se pose");
        assert_eq!(statut, StatusCode::NO_CONTENT, "204");

        // GET entries?unread=true — l'entrée n'y figure plus.
        let Json(entrees) = list_feed_entries(
            State(state.clone()),
            appelant("alice"),
            Path("p".to_string()),
            Query(EntreesQuery {
                unread: true,
                limit: 30,
            }),
        )
        .await
        .expect("la liste des non lues se rend");
        assert!(
            entrees.is_empty(),
            "l'entrée lue ne figure plus dans les non lues : {entrees:?}"
        );

        // Et l'entrée reste lisible, marquée lue — titre et résumé rendus TELS QUELS
        // (`Must` : la route n'assainit rien, le front affiche en texte — `FR-5`).
        let Json(entrees) = list_feed_entries(
            State(state.clone()),
            appelant("alice"),
            Path("p".to_string()),
            Query(EntreesQuery {
                unread: false,
                limit: 30,
            }),
        )
        .await
        .expect("la liste se rend");
        assert_eq!(entrees.len(), 1, "l'entrée est toujours listée");
        let entree = &entrees[0];
        assert_eq!(entree.id, id_entree);
        assert_eq!(entree.source_id, source);
        assert_eq!(entree.source_label, "flux A");
        assert_eq!(entree.title.as_deref(), Some("<b>Entrée</b> & texte"));
        assert_eq!(
            entree.summary.as_deref(),
            Some("<p>Résumé<br/>brut</p>"),
            "le résumé est rendu tel quel"
        );
        assert!(entree.read, "l'entrée est marquée lue");

        // `Exposes` — exactement les neuf champs rendus ; jamais le `feed_id` de la crate
        // (`Must not`).
        let brut = serde_json::to_value(entree).expect("l'entrée se sérialise");
        let objet = brut.as_object().expect("c'est un objet JSON");
        assert_eq!(objet.len(), 9, "seulement les neuf champs rendus");
        for cle in [
            "id",
            "source_id",
            "source_label",
            "title",
            "link",
            "published_at",
            "summary",
            "content",
            "read",
        ] {
            assert!(objet.contains_key(cle), "la clé {cle} doit être rendue");
        }
        assert!(
            objet.get("feed_id").is_none(),
            "le feed_id de la crate n'est jamais exposé"
        );
    }

    /// Scenario: `le contenu d'une entrée est rendu` (`./feeds.sdd`) — une entrée de flux
    /// avec un contenu HTML et aucun résumé ; les entrées du projet sont listées : chaque
    /// entrée porte aussi `content` : le HTML déjà assaini à l'ingestion par miryad-core,
    /// `null` s'il n'y en a pas ; borné à 64 Kio, coupé sur une frontière de caractère.
    /// Les assertions portent sur le JSON rendu par la route (le contrat `Exposes`).
    #[tokio::test]
    async fn contenu_d_une_entree_est_rendu() {
        let db = real_db().await;
        let alice = utilisateur(&db, "alice").await;
        projet(&db, alice, "p").await;
        let state = etat(db.clone(), Some(service_de(&db)));

        let flux = flux_crate(&db, "https://example.org/c.atom").await;
        abonnement_crate(&db, alice, flux).await;
        source_declaree(
            &db,
            alice,
            "p",
            "https://example.org/c.atom",
            "flux C",
            "autre",
            flux,
        )
        .await;

        // Le HTML « déjà assaini à l'ingestion » : la fixture simule le travail de
        // miryad-core — la route n'assainit rien (`Must` de `./feeds.sdd`).
        let html = "<p>corps <b>assaini</b> &amp; texte</p>";
        // Entrée avec contenu HTML et AUCUN résumé (le `Given` du Scenario).
        let id_avec_contenu = entree_crate(&db, flux, "c1", "Entrée", None, Some(html)).await;
        // Entrée sans contenu : `null`.
        let id_sans_contenu = entree_crate(&db, flux, "c2", "Autre entrée", None, None).await;
        // Contenu au-delà de 64 Kio : 65 535 octets ASCII puis « é » (2 octets) — la coupe
        // à 65 536 octets tomberait en pleine frontière de caractère et doit reculer.
        let long = format!(
            "{}é{}",
            "a".repeat(CONTENU_MAX_RENDU - 1),
            "b".repeat(1_000)
        );
        let id_long = entree_crate(&db, flux, "c3", "Longue", None, Some(&long)).await;

        let Json(entrees) = list_feed_entries(
            State(state.clone()),
            appelant("alice"),
            Path("p".to_string()),
            Query(EntreesQuery {
                unread: false,
                limit: 30,
            }),
        )
        .await
        .expect("la liste se rend");
        assert_eq!(entrees.len(), 3, "les trois entrées sont listées");

        // Le rendu tel que la route le sérialise.
        let rendu = serde_json::to_value(&entrees).expect("la liste se sérialise");
        let lignes = rendu.as_array().expect("c'est une liste JSON");
        let ligne = |id: i64| {
            lignes
                .iter()
                .find(|ligne| ligne.get("id").and_then(serde_json::Value::as_i64) == Some(id))
                .unwrap_or_else(|| panic!("l'entrée {id} est listée"))
        };

        // Le contenu est rendu TEL QUEL : le HTML déjà assaini à l'ingestion (la route
        // n'assainit rien — `Must`).
        assert_eq!(
            ligne(id_avec_contenu)
                .get("content")
                .and_then(serde_json::Value::as_str),
            Some(html),
            "le HTML assaini à l'ingestion est rendu tel quel"
        );
        // Pas de contenu : `null`.
        assert!(
            ligne(id_sans_contenu).get("content") == Some(&serde_json::Value::Null),
            "content est `null` s'il n'y en a pas"
        );
        // Borné à 64 Kio, coupé sur une frontière de caractère.
        let contenu = ligne(id_long)
            .get("content")
            .and_then(serde_json::Value::as_str)
            .expect("content est rendu");
        assert!(
            contenu.len() <= CONTENU_MAX_RENDU,
            "borné à 64 Kio : {} octets",
            contenu.len()
        );
        assert!(
            contenu.is_char_boundary(contenu.len()),
            "coupé sur une frontière de caractère"
        );
        assert_eq!(
            contenu,
            "a".repeat(CONTENU_MAX_RENDU - 1),
            "la coupe recule à la frontière de caractère précédant le multioctet"
        );

        // `Exposes` — chaque entrée porte `content` ; jamais le `feed_id` de la crate
        // (`Must not`).
        for ligne in lignes {
            let objet = ligne.as_object().expect("c'est un objet JSON");
            assert_eq!(objet.len(), 9, "seulement les neuf champs rendus");
            assert!(objet.contains_key("content"), "content doit être rendu");
            assert!(
                objet.get("feed_id").is_none(),
                "le feed_id de la crate n'est jamais exposé"
            );
        }
    }

    /// `Raises` : 503 (`VNL-APP-FDS-014`) flux éteints (moteur absent) — les routes qui
    /// lisent la crate ; la liste des sources, elle, ne lit pas la crate (200).
    #[tokio::test]
    async fn flux_etteints() {
        let db = real_db().await;
        let alice = utilisateur(&db, "alice").await;
        projet(&db, alice, "p").await;
        // Aucun service de flux : le moteur est absent.
        let state = etat(db.clone(), None);

        // La liste des sources ne lit pas la crate : 200, liste vide.
        let Json(liste) = list_feeds(
            State(state.clone()),
            appelant("alice"),
            Path("p".to_string()),
        )
        .await
        .expect("la liste des sources se rend");
        assert!(liste.is_empty());

        // POST : la seam de production n'existe pas — 503.
        let err = create_feed(
            State(state.clone()),
            appelant("alice"),
            Path("p".to_string()),
            Json(CorpsNouvelleSource {
                url: "https://example.org/a.atom".to_string(),
                label: "flux".to_string(),
                kind: "autre".to_string(),
            }),
        )
        .await
        .expect_err("l'ajout est refusé : moteur absent");
        let (statut, corps) = render(err).await;
        assert_eq!(
            statut,
            StatusCode::SERVICE_UNAVAILABLE,
            "503 sur flux éteints"
        );
        assert!(
            erreur_message(&corps).contains(MARQUEUR_014),
            "VNL-APP-FDS-014 attendu"
        );

        // DELETE : idem.
        let err = delete_feed(
            State(state.clone()),
            appelant("alice"),
            Path(("p".to_string(), 1)),
        )
        .await
        .expect_err("le retrait est refusé : moteur absent");
        assert_eq!(
            render(err).await.0,
            StatusCode::SERVICE_UNAVAILABLE,
            "503 sur flux éteints"
        );

        // Entrées et état : la crate n'est pas montée — 503.
        let err = list_feed_entries(
            State(state.clone()),
            appelant("alice"),
            Path("p".to_string()),
            Query(EntreesQuery {
                unread: false,
                limit: 30,
            }),
        )
        .await
        .expect_err("les entrées sont refusées : moteur absent");
        let (statut, corps) = render(err).await;
        assert_eq!(statut, StatusCode::SERVICE_UNAVAILABLE);
        assert!(
            erreur_message(&corps).contains(MARQUEUR_014),
            "VNL-APP-FDS-014 attendu"
        );

        let err = put_entry_state(
            State(state.clone()),
            appelant("alice"),
            Path(("p".to_string(), 1)),
            Json(CorpsEtat { read: true }),
        )
        .await
        .expect_err("l'état est refusé : moteur absent");
        assert_eq!(
            render(err).await.0,
            StatusCode::SERVICE_UNAVAILABLE,
            "503 sur flux éteints"
        );
    }

    /// `Raises` : 400 (`VNL-APP-FDS-010`) valeur hors bornes — `limit` au-dessus de 100 ;
    /// la borne 100 est acceptée et 0 rend une liste vide (comportement documenté du
    /// service de `../feeds/sources.rs`). Message fixe, sans la valeur de la requête.
    #[tokio::test]
    async fn limite_hors_bornes() {
        let db = real_db().await;
        let alice = utilisateur(&db, "alice").await;
        projet(&db, alice, "p").await;
        let state = etat(db.clone(), Some(service_de(&db)));

        // 100 : dans les bornes, liste vide (aucune source).
        let Json(entrees) = list_feed_entries(
            State(state.clone()),
            appelant("alice"),
            Path("p".to_string()),
            Query(EntreesQuery {
                unread: false,
                limit: 100,
            }),
        )
        .await
        .expect("100 est dans les bornes");
        assert!(entrees.is_empty());

        // 0 : rendu par le service (liste vide).
        let Json(entrees) = list_feed_entries(
            State(state.clone()),
            appelant("alice"),
            Path("p".to_string()),
            Query(EntreesQuery {
                unread: false,
                limit: 0,
            }),
        )
        .await
        .expect("0 est rendu par le service");
        assert!(entrees.is_empty());

        // 101 : hors bornes — 400 VNL-APP-FDS-010.
        let err = list_feed_entries(
            State(state.clone()),
            appelant("alice"),
            Path("p".to_string()),
            Query(EntreesQuery {
                unread: false,
                limit: 101,
            }),
        )
        .await
        .expect_err("101 est hors bornes");
        let (statut, corps) = render(err).await;
        assert_eq!(statut, StatusCode::BAD_REQUEST, "400 hors bornes");
        let message = erreur_message(&corps);
        assert!(message.contains(MARQUEUR_010), "{message}");
        assert!(
            !message.contains("101"),
            "message fixe, sans la valeur de la requête : {message}"
        );
    }

    /// `Raises` : 409 (`VNL-APP-FDS-013`) source déjà déclarée — la même URL une seconde
    /// fois ; le message est fixe et ne porte jamais l'URL.
    #[tokio::test]
    async fn source_deja_declaree_rend_409() {
        let db = real_db().await;
        let alice = utilisateur(&db, "alice").await;
        projet(&db, alice, "p").await;
        let state = etat(db.clone(), None);
        let nouvelle = NouvelleSource {
            url: "https://example.org/a.atom".to_string(),
            label: "flux".to_string(),
            kind: "autre".to_string(),
        };

        let (statut, _) = creer(&state, "alice", "p", &nouvelle, &FauxAbonnement)
            .await
            .expect("la première déclaration réussit");
        assert_eq!(statut, StatusCode::CREATED, "201 à la première déclaration");
        let err = creer(&state, "alice", "p", &nouvelle, &FauxAbonnement)
            .await
            .expect_err("la même URL est déjà déclarée");
        let (statut, corps) = render(err).await;
        assert_eq!(statut, StatusCode::CONFLICT, "409 sur source déjà déclarée");
        let message = erreur_message(&corps);
        assert!(message.contains(MARQUEUR_013), "{message}");
        assert!(
            !message.contains("example.org"),
            "jamais l'URL dans le message de refus : {message}"
        );
    }

    /// `Must` : les corps inconnus sont refusés (`deny_unknown_fields`) — corps POST et
    /// corps PUT d'état ; le corps contracté se désérialise.
    #[test]
    fn corps_inconnus_refuses() {
        assert!(
            serde_json::from_str::<CorpsNouvelleSource>(
                r#"{"url":"https://e.org/a","label":"x","kind":"autre","feed_id":1}"#
            )
            .is_err(),
            "un champ inconnu du corps POST est refusé"
        );
        assert!(
            serde_json::from_str::<CorpsNouvelleSource>(
                r#"{"url":"https://e.org/a","label":"x","kind":"autre"}"#
            )
            .is_ok(),
            "le corps contracté se désérialise"
        );
        assert!(
            serde_json::from_str::<CorpsNouvelleSource>(r#"{"label":"x","kind":"autre"}"#).is_err(),
            "url est obligatoire"
        );
        assert!(
            serde_json::from_str::<CorpsEtat>(r#"{"read":true,"lu":true}"#).is_err(),
            "un champ inconnu du corps PUT d'état est refusé"
        );
        assert!(
            serde_json::from_str::<CorpsEtat>(r#"{"read":true}"#).is_ok(),
            "le corps d'état contracté se désérialise"
        );
    }

    /// `Exposes` : paramètres par défaut — `unread` défaut faux, `limit` défaut 30.
    #[test]
    fn parametres_par_defaut() {
        let query: EntreesQuery = serde_json::from_str("{}").expect("requête vide");
        assert!(!query.unread, "unread défaut faux");
        assert_eq!(query.limit, 30, "limit défaut 30");
        let query: EntreesQuery =
            serde_json::from_str(r#"{"unread":true,"limit":5}"#).expect("paramètres posés");
        assert!(query.unread);
        assert_eq!(query.limit, 5);
    }
}
