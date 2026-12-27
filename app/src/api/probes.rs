//! Essais de connexion d'un fournisseur et d'un serveur MCP — contrat `./probes.sdd` :
//! deux routes d'ADMINISTRATION montées par `./mod.rs` sous `/api/v1/probes`. Le droit
//! d'administrateur est vérifié AVANT toute lecture de la définition et tout appel
//! réseau ; les secrets sont résolus par l'hôte lymaille de l'app (`AppSecretResolver`,
//! `../secrets.sdd`, même chemin que les sessions) ; rien n'est persisté ; aucune valeur
//! de secret, aucune URL de cible et aucun corps de la cible ne sort dans une réponse ni
//! un journal.

use std::sync::Arc;

use axum::{Json, extract::Path};
use miryad_core::lymaille::SecretResolver as _;
use sea_orm::EntityTrait as _;
use serde::Serialize;
use zeroize::Zeroizing;

use crate::AppState;
use crate::error::AppError;

/// Délai maximal d'un essai (contrat `./probes.sdd` : « Délai de 10 s par essai ») —
/// l'échéance CONTRACTUELLE : les délais internes (connecteur MCP) sont des garde-fous
/// plus longs pour que cette échéance soit toujours celle qui tranche.
const PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Borne de taille de réponse d'un essai (contrat : « borné en taille de réponse
/// (256 Kio) ») ; au-delà, la cible rend une erreur 502 sans être lue en entier.
const PROBE_MAX_BYTES: usize = 256 * 1024;

/// Garde-fou interne du connecteur MCP : plus long que [`PROBE_TIMEOUT`] pour que le
/// délai contractuel soit toujours l'échéance qui déclenche le 504 (un serveur muet
/// rend 504, jamais une erreur interne du connecteur déguisée en 502).
const MCP_GARDE_FOU: std::time::Duration = std::time::Duration::from_secs(60);

/// Bornes de la réponse MCP (`./probes.sdd` `Handles`, Scenario `serveur MCP bavard`) :
/// au plus 200 outils, noms coupés à 200 caractères et descriptions à 2000 — sur une
/// frontière de CARACTÈRE (jamais d'octet), le délai de 10 s bornant la lecture.
const MCP_MAX_OUTILS: usize = 200;
const MCP_MAX_NOM_CARACTERES: usize = 200;
const MCP_MAX_DESCRIPTION_CARACTERES: usize = 2000;

/// Borne des octets d'une réponse lue par la sonde. Depuis lymaille 0.7.2
/// (sebt3/lymaille#41 livré), le connecteur borne chaque réponse (1 Mio par défaut) :
/// la valeur par défaut couperait en 502 les serveurs bavards que la sonde doit borner
/// elle-même à 200 outils / 2000 caractères (`./probes.sdd` Scenario `serveur MCP
/// bavard`). 16 Mio : au-dessus de tout listing plausible, le plafond reste borné et
/// un dépassement rend le 502 contractuel.
const MCP_SONDE_OCTETS_MAX: usize = 16 * 1024 * 1024;

/// Coupe `texte` à `max` caractères (frontière de caractère : les caractères multioctets
/// restent intacts).
fn couper_caracteres(texte: &str, max: usize) -> String {
    texte.chars().take(max).collect()
}

/// Réponse de `POST /api/v1/probes/providers/{id}/models` (forme attendue par
/// `frontend/src/api/resourceClient.ts`).
#[derive(Serialize)]
pub struct ModelsResponse {
    /// Noms des modèles annoncés par la cible (vide si elle n'en annonce aucun).
    pub models: Vec<String>,
}

/// Un outil MCP tel que rendu par l'essai (nom et description — jamais le schéma).
#[derive(Serialize)]
pub struct ToolInfo {
    /// Nom que le serveur MCP donne à l'outil.
    pub name: String,
    /// Description que le serveur MCP donne à l'outil.
    pub description: String,
}

/// Réponse de `POST /api/v1/probes/mcp-servers/{id}/tools`.
#[derive(Serialize)]
pub struct ToolsResponse {
    /// Outils annoncés par la cible (vide si elle n'en annonce aucun).
    pub tools: Vec<ToolInfo>,
}

/// Authentification de la sonde MCP : le secret a déjà été résolu par l'hôte AVANT tout
/// appel réseau (`Must` de `./probes.sdd` et Scenario `secret non résolu`) ; `None` en
/// mode `none` — aucun en-tête n'est posé.
struct SondeMcpAuth(Option<Zeroizing<String>>);

impl lymaille::McpAuth for SondeMcpAuth {
    fn headers(
        &self,
    ) -> impl std::future::Future<Output = Result<lymaille::McpHeaders, lymaille::McpError>> + Send
    {
        // Rendu synchrone (la résolution a eu lieu avant la connexion) — même forme que
        // `SeaMcpAuth` de miryad-core : `ready`, pas de `.await` intérieur.
        std::future::ready(Ok(match &self.0 {
            Some(secret) => lymaille::McpHeaders::new().with_bearer(secret),
            None => lymaille::McpHeaders::new(),
        }))
    }
}

/// Droit d'administrateur — PREMIER geste du handler, avant toute lecture de définition
/// et tout appel réseau (`Must` de `./probes.sdd`) : un non-administrateur obtient 403
/// même sur un identifiant inexistant (jamais 404, pas d'oracle d'existence).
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

/// `POST /api/v1/probes/providers/{id}/models` — modèles annoncés par un fournisseur
/// compatible `OpenAI` (contrat `./probes.sdd`).
pub async fn handler_provider_models(
    user: miryad_core::auth::AuthUser,
    axum::extract::State(state): axum::extract::State<AppState>,
    Path(id): Path<i32>,
) -> Result<Json<ModelsResponse>, AppError> {
    exiger_admin(&state, &user).await?;
    let models =
        match tokio::time::timeout(PROBE_TIMEOUT, sonder_fournisseur(&state, id, &user.subject))
            .await
        {
            Ok(resultat) => resultat?,
            Err(_ecoule) => {
                // Phrase fixe : ni URL de la cible, ni corps, ni secret dans le journal.
                tracing::warn!("sonde fournisseur : délai de dix secondes dépassé");
                return Err(AppError::ProbeTimedOut);
            }
        };
    Ok(Json(ModelsResponse { models }))
}

/// `POST /api/v1/probes/mcp-servers/{id}/tools` — outils annoncés par un serveur MCP
/// (contrat `./probes.sdd`).
pub async fn handler_mcp_tools(
    user: miryad_core::auth::AuthUser,
    axum::extract::State(state): axum::extract::State<AppState>,
    Path(id): Path<i32>,
) -> Result<Json<ToolsResponse>, AppError> {
    exiger_admin(&state, &user).await?;
    let tools = match tokio::time::timeout(PROBE_TIMEOUT, sonder_mcp(&state, id)).await {
        Ok(resultat) => resultat?,
        Err(_ecoule) => {
            tracing::warn!("sonde MCP : délai de dix secondes dépassé");
            return Err(AppError::ProbeTimedOut);
        }
    };
    Ok(Json(tools))
}

/// Corps de la sonde fournisseur : définition, type, secret résolu AVANT le réseau
/// (`resolve_for` avec le sujet de l'APPELANT — `./user_secrets.sdd` Scenario `essayer un
/// fournisseur à jeton personnel` : un jeton personnel posé par l'appelant, y compris une
/// référence `VNL_SECRET_BYOT_` sans repli environnement, est employé), puis
/// `GET {address}/models` sans suivre les redirections et borné en taille.
async fn sonder_fournisseur(
    state: &AppState,
    id: i32,
    sujet: &str,
) -> Result<Vec<String>, AppError> {
    use miryad_core::lymaille::definitions::provider;

    let ligne = provider::Entity::find_by_id(id)
        .one(&state.auth.db)
        .await?
        .ok_or(AppError::ProbeResourceNotFound)?;
    // Seul le type compatible OpenAI est pris en charge au départ (`[?]` de la spec,
    // consigné au rapport) : tout autre type rend le 422 explicite, sans requête.
    if ligne.kind != "openai" {
        tracing::warn!("sonde fournisseur : type non pris en charge par l'essai");
        return Err(AppError::ProbeKindUnsupported(
            "provider type not supported by the probe".to_string(),
        ));
    }
    // La colonne JSON est la source de vérité ; la cause serde est abandonnée (ses
    // textes pourraient citer une valeur — `Must not` de `./error.sdd`).
    let moteur: lymaille::Provider =
        serde_json::from_value(ligne.provider.clone()).map_err(|_cause| {
            tracing::warn!("sonde fournisseur : définition illisible");
            AppError::InternalError("probe provider definition unreadable".to_string())
        })?;
    // Le secret est résolu par l'hôte AVANT tout appel réseau (Scenario `secret non
    // résolu` : cible injoignable + secret absent ⇒ le 422, jamais le 502). Le jeton
    // personnel de l'APPELANT prime (`resolve_for`, `./user_secrets.sdd` Scenario
    // `essayer un fournisseur à jeton personnel`) ; une référence `VNL_SECRET_BYOT_`
    // sans jeton posé rend le 422, jamais la variable d'environnement.
    let secret = match moteur.auth() {
        Some(nom) => Some(
            crate::secrets::AppSecretResolver
                .resolve_for(nom, sujet)
                .await
                .map_err(|_cause| {
                    // Le NOM du secret est nommé, jamais sa valeur.
                    tracing::warn!("sonde fournisseur : référence de secret non résolue");
                    AppError::ProbeSecretUnresolved(nom.to_string())
                })?,
        ),
        None => None,
    };
    let client = reqwest::Client::builder()
        // Aucune redirection n'est suivie (`Must not`) : une 3xx rend le 502 et le
        // second hôte ne reçoit rien.
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_cause| {
            tracing::warn!("sonde fournisseur : client HTTP indisponible");
            AppError::InternalError("probe HTTP client unavailable".to_string())
        })?;
    let url = format!("{}/models", moteur.address().trim_end_matches('/'));
    let mut requete = client.get(url);
    if let Some(secret) = &secret {
        requete = requete.bearer_auth(&**secret);
    }
    let mut reponse = requete.send().await.map_err(|_cause| {
        // L'erreur reqwest porte l'URL de la cible : cause abandonnée, phrase fixe.
        tracing::warn!("sonde fournisseur : cible injoignable");
        AppError::ProbeTargetUnreachable
    })?;
    if !reponse.status().is_success() {
        tracing::warn!("sonde fournisseur : réponse de la cible invalide");
        return Err(AppError::ProbeTargetUnreachable);
    }
    // Lecture bornée : au-delà de 256 Kio, on cesse de lire et on rend le 502 — le
    // corps de la cible n'est jamais accumulé au-delà de la borne.
    let mut corps = Vec::new();
    while let Some(morceau) = reponse.chunk().await.map_err(|_cause| {
        tracing::warn!("sonde fournisseur : lecture de la réponse interrompue");
        AppError::ProbeTargetUnreachable
    })? {
        if corps.len().saturating_add(morceau.len()) > PROBE_MAX_BYTES {
            tracing::warn!("sonde fournisseur : réponse de la cible trop grande");
            return Err(AppError::ProbeTargetUnreachable);
        }
        corps.extend_from_slice(&morceau);
    }
    // `{"data":[{"id":…}]}` donne les noms ; toute autre forme est une réponse
    // invalide (502 du même seau que la cible injoignable).
    let valeur: serde_json::Value = serde_json::from_slice(&corps).map_err(|_cause| {
        tracing::warn!("sonde fournisseur : réponse de la cible illisible");
        AppError::ProbeTargetUnreachable
    })?;
    let Some(data) = valeur.get("data").and_then(serde_json::Value::as_array) else {
        tracing::warn!("sonde fournisseur : réponse de la cible sans champ data");
        return Err(AppError::ProbeTargetUnreachable);
    };
    let mut models = Vec::new();
    for entree in data {
        if let Some(modele) = entree.get("id").and_then(serde_json::Value::as_str) {
            models.push(modele.to_string());
        }
    }
    Ok(models)
}

/// Corps de la sonde MCP : définition, mode d'authentification tranché, secret résolu
/// AVANT tout appel réseau, puis `list_tools` du connecteur HTTP streamable de lymaille.
async fn sonder_mcp(state: &AppState, id: i32) -> Result<ToolsResponse, AppError> {
    use lymaille::McpLister as _;
    use miryad_core::lymaille::definitions::mcp_server;

    let ligne = mcp_server::Entity::find_by_id(id)
        .one(&state.auth.db)
        .await?
        .ok_or(AppError::ProbeResourceNotFound)?;
    // Mode `forward` (jeton de l'utilisateur) : `forward_token` vaut `None` aujourd'hui
    // (`Handles` de `./probes.sdd`) — sans jeton, le 422 explicite, sans connexion.
    if ligne.auth_mode == "forward" {
        tracing::warn!("sonde MCP : mode forward sans jeton disponible");
        return Err(AppError::ProbeKindUnsupported(
            "MCP server in forward mode requires a user token".to_string(),
        ));
    }
    // Secret `static` résolu par l'hôte AVANT tout appel réseau (Scenario `secret non
    // résolu` : aucune connexion côté MCP quand la référence est absente).
    let secret = match ligne.auth_mode.as_str() {
        "static" => {
            let reference = ligne.auth_ref.as_deref().ok_or_else(|| {
                // Branche de garde : les hooks interdisent un `static` sans référence.
                tracing::warn!("sonde MCP : référence de secret absente de la définition");
                AppError::InternalError("MCP server auth reference missing".to_string())
            })?;
            Some(
                crate::secrets::AppSecretResolver
                    .resolve(reference)
                    .map_err(|_cause| {
                        tracing::warn!("sonde MCP : référence de secret non résolue");
                        AppError::ProbeSecretUnresolved(reference.to_string())
                    })?,
            )
        }
        _ => None,
    };
    // Provider TLS installé avant la première connexion (idempotent).
    miryad_core::lymaille::install_crypto_provider();
    let config = lymaille::McpClientConfig::new(&ligne.url)
        .with_request_timeout(MCP_GARDE_FOU)
        .with_connect_timeout(MCP_GARDE_FOU)
        .with_max_response_bytes(MCP_SONDE_OCTETS_MAX);
    let connecteur = lymaille::RmcpConnector::new(config, Arc::new(SondeMcpAuth(secret)));
    let outils = connecteur.list_tools().await.map_err(|_cause| {
        // Le texte de `McpError` ne porte ni URL ni secret (contrat lymaille), mais la
        // cause est abandonnée ici aussi : phrase fixe au marqueur 502.
        tracing::warn!("sonde MCP : cible injoignable ou réponse invalide");
        AppError::ProbeTargetUnreachable
    })?;
    let tools = outils
        .iter()
        .take(MCP_MAX_OUTILS)
        .map(|outil| ToolInfo {
            name: couper_caracteres(outil.name(), MCP_MAX_NOM_CARACTERES),
            description: couper_caracteres(outil.description(), MCP_MAX_DESCRIPTION_CARACTERES),
        })
        .collect();
    Ok(ToolsResponse { tools })
}

#[cfg(test)]
mod tests {
    // Tests des Scenarios de `./probes.sdd` : cibles simulées par un serveur local
    // (jurisprudence du faux serveur MCP de `../sessions/mod.rs` et des tests de
    // `lymaille/modules/mcp_client.rs`). Chaque test porte en commentaire doc le
    // Scenario (ou le point de Must / Must not) dont il dérive.

    use super::*;
    use axum::Router;
    use axum::body::Body;
    use axum::extract::State as AxumState;
    use axum::http::{HeaderMap, Request, StatusCode, header};
    use axum::response::IntoResponse as _;
    use axum::routing::get;
    use std::collections::BTreeMap;
    use std::net::SocketAddr;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, PoisonError};
    use tower::ServiceExt;

    use sea_orm::{
        ActiveValue::{NotSet, Set},
        DatabaseConnection,
    };

    use miryad_core::lymaille::definitions::{mcp_server, provider};
    use miryad_core::users::{ADMIN_GROUP_NAME, resolve_user, sync_group_memberships};

    use crate::auth::test_support::test_auth_state_with_db;
    use crate::db::test_support::real_db;

    /// `AppState` sur la base sqlite mémoire migrée (même forme que `main.rs` tests).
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
            k8s: Arc::new(tokio::sync::Mutex::new(None)),
            auth: test_auth_state_with_db(db),
            shared_sandbox_state: crate::ws::sandbox_state::SharedState::new(),
            workflow: None,
            feeds: None,
            widgets: crate::widgets::runtime::WidgetRuntime::pour_tests(),
        }
    }

    /// Cookie de session du sujet `sub` (administrateur si demandé) — même chemin que
    /// `main.rs` tests : utilisateur résolu, appartenance au groupe, cookie scellé.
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

    /// Sème un fournisseur (ligne `miryad_lymaille_providers`, colonne `provider` = la
    /// source de vérité) et rend son identifiant de ligne.
    async fn semer_fournisseur(
        db: &DatabaseConnection,
        nom: &str,
        kind: &str,
        adresse: &str,
        auth: Option<&str>,
    ) -> i32 {
        let moteur = lymaille::Provider::new(
            nom.to_string(),
            kind.to_string(),
            adresse.to_string(),
            auth.map(str::to_string),
            lymaille::ProviderLevel::User,
        )
        .expect("des références simples font un fournisseur");
        let actif = provider::ActiveModel {
            id: NotSet,
            name: Set(nom.to_string()),
            kind: Set(kind.to_string()),
            level: Set("user".to_string()),
            provider: Set(serde_json::to_value(&moteur).expect("fournisseur sérialisable")),
            created_at: Set(chrono::Utc::now()),
        };
        let ligne = provider::Entity::insert(actif)
            .exec(db)
            .await
            .expect("fournisseur semé");
        ligne.last_insert_id
    }

    /// Sème un serveur MCP (ligne `miryad_lymaille_mcp_servers`) et rend son identifiant.
    async fn semer_serveur_mcp(
        db: &DatabaseConnection,
        nom: &str,
        url: &str,
        auth_mode: &str,
        auth_ref: Option<&str>,
    ) -> i32 {
        let actif = mcp_server::ActiveModel {
            id: NotSet,
            name: Set(nom.to_string()),
            url: Set(url.to_string()),
            request_timeout_secs: Set(30),
            connect_timeout_secs: Set(10),
            auth_mode: Set(auth_mode.to_string()),
            auth_ref: Set(auth_ref.map(str::to_string)),
            allowed_groups: Set(serde_json::json!(["all"])),
            created_at: Set(chrono::Utc::now()),
        };
        let ligne = mcp_server::Entity::insert(actif)
            .exec(db)
            .await
            .expect("serveur MCP semé");
        ligne.last_insert_id
    }

    /// Montage reproduisant `main.rs` : `nest("/api", api_router())` avec l'état.
    fn monter(state: AppState) -> Router {
        Router::new()
            .nest("/api", crate::api::api_router())
            .with_state(state)
    }

    /// POST sur la route de sonde avec le cookie donné ; statut et corps bruts.
    async fn sonder(app: &Router, cookie: &str, uri: &str) -> (StatusCode, String) {
        let reponse = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(uri)
                    .header(header::COOKIE, cookie)
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur répond");
        let statut = reponse.status();
        let corps = axum::body::to_bytes(reponse.into_body(), usize::MAX)
            .await
            .expect("corps lisible");
        (statut, String::from_utf8_lossy(&corps).into_owned())
    }

    // ── Faux fournisseur OpenAI (axum local) ──────────────────────────────────────

    /// Comportement du faux fournisseur.
    #[derive(Clone)]
    enum ModeFournisseur {
        /// `GET …/models` répond `{"data":[{"id":…}]}` avec deux modèles.
        Modeles,
        /// Répond 302 vers `cible` (la sonde ne doit PAS la suivre).
        Redirection { cible: String },
        /// Répond 200 avec un corps de 300 Kio (au-delà de la borne de 256 Kio).
        Geant,
        /// Accepte la connexion puis ne répond jamais.
        Attente,
    }

    #[derive(Clone)]
    struct EtatFournisseur {
        mode: ModeFournisseur,
        /// En-tête `authorization` de chaque requête reçue (`None` si absent).
        vues: Arc<Mutex<Vec<Option<String>>>>,
    }

    struct FournisseurSimule {
        /// Adresse de base (comme la colonne `address` d'un fournisseur).
        adresse: String,
        vues: Arc<Mutex<Vec<Option<String>>>>,
    }

    impl FournisseurSimule {
        fn requetes(&self) -> Vec<Option<String>> {
            self.vues
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }
    }

    async fn servir_fournisseur(
        AxumState(etat): AxumState<EtatFournisseur>,
        headers: HeaderMap,
    ) -> axum::response::Response {
        let autorisation = headers
            .get(header::AUTHORIZATION)
            .and_then(|valeur| valeur.to_str().ok())
            .map(str::to_string);
        etat.vues
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(autorisation);
        match etat.mode {
            ModeFournisseur::Modeles => Json(serde_json::json!({
                "data": [{"id": "modele-a"}, {"id": "modele-b"}],
            }))
            .into_response(),
            ModeFournisseur::Redirection { cible } => {
                (StatusCode::FOUND, [(header::LOCATION, cible.as_str())]).into_response()
            }
            ModeFournisseur::Geant => (StatusCode::OK, vec![b'x'; 300 * 1024]).into_response(),
            ModeFournisseur::Attente => {
                tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
                StatusCode::OK.into_response()
            }
        }
    }

    async fn demarrer_fournisseur(mode: ModeFournisseur) -> FournisseurSimule {
        let vues: Arc<Mutex<Vec<Option<String>>>> = Arc::new(Mutex::new(Vec::new()));
        let app = Router::new()
            .route("/{*path}", get(servir_fournisseur))
            .with_state(EtatFournisseur {
                mode,
                vues: Arc::clone(&vues),
            });
        let ecouteur = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("un port local se lie");
        let adresse = ecouteur
            .local_addr()
            .expect("un listener lié a une adresse");
        tokio::spawn(async move {
            axum::serve(ecouteur, app)
                .await
                .expect("le serveur simulated répond");
        });
        FournisseurSimule {
            adresse: format!("http://{adresse}/v1"),
            vues,
        }
    }

    /// Port fermé sans le libérer : une adresse sûrement injoignable.
    async fn port_ferme() -> SocketAddr {
        let ecouteur = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("un port local se lie");
        let adresse = ecouteur
            .local_addr()
            .expect("un listener lié a une adresse");
        drop(ecouteur);
        adresse
    }

    // ── Faux serveur MCP (HTTP streamable minimal, jurisprudence `lymaille`) ──────

    #[derive(Clone, Copy)]
    enum ModeMcp {
        /// Répond `initialize` et `tools/list` (deux outils), 202 aux notifications.
        Normal,
        /// Annonce 300 outils aux descriptions de 10 000 caractères (débordant chaque
        /// borne : 200 outils, noms à 200 caractères, descriptions à 2000).
        Bavard,
        /// Lit la requête puis ne répond jamais.
        Attente,
    }

    /// Alias du journal de vues MCP : `(méthode JSON-RPC, en-têtes en minuscules)` de
    /// chaque requête reçue — le type complet déclencherait `type_complexity`.
    type VuesMcp = Arc<Mutex<Vec<(String, BTreeMap<String, String>)>>>;

    struct ServeurMcpSimule {
        url: String,
        /// `(méthode JSON-RPC, en-têtes en minuscules)` de chaque requête reçue.
        vues: VuesMcp,
        connexions: Arc<AtomicUsize>,
    }

    impl ServeurMcpSimule {
        fn requetes(&self) -> Vec<(String, BTreeMap<String, String>)> {
            self.vues
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }

        fn connexions(&self) -> usize {
            self.connexions.load(Ordering::SeqCst)
        }
    }

    async fn demarrer_serveur_mcp(mode: ModeMcp) -> ServeurMcpSimule {
        miryad_core::lymaille::install_crypto_provider();
        let vues: VuesMcp = Arc::new(Mutex::new(Vec::new()));
        let connexions = Arc::new(AtomicUsize::new(0));
        let ecouteur = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("un port local se lie");
        let adresse = ecouteur
            .local_addr()
            .expect("un listener lié a une adresse");
        let notees = Arc::clone(&vues);
        let compte = Arc::clone(&connexions);
        tokio::spawn(async move {
            while let Ok((connexion, _pair)) = ecouteur.accept().await {
                let _previous = compte.fetch_add(1, Ordering::SeqCst);
                let notees = Arc::clone(&notees);
                tokio::spawn(async move {
                    servir_connexion_mcp(connexion, mode, notees).await;
                });
            }
        });
        ServeurMcpSimule {
            url: format!("http://{adresse}/mcp"),
            vues,
            connexions,
        }
    }

    /// Une connexion MCP : lit UNE requête HTTP, la note, répond et ferme.
    async fn servir_connexion_mcp(
        mut connexion: tokio::net::TcpStream,
        mode: ModeMcp,
        notees: VuesMcp,
    ) {
        use tokio::io::AsyncWriteExt as _;
        let Some((_methodes, entetes, corps)) = lire_requete_http(&mut connexion).await else {
            return;
        };
        let message: serde_json::Value =
            serde_json::from_slice(&corps).unwrap_or(serde_json::Value::Null);
        let methode = message
            .get("method")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string();
        notees
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((methode.clone(), entetes));
        if matches!(mode, ModeMcp::Attente) {
            // Ne répond jamais : la sonde expire sur son délai.
            std::future::pending::<()>().await;
            return;
        }
        let Some(identifiant) = message.get("id").cloned() else {
            // Notification : 202 sans corps.
            let _ = connexion
                .write_all(b"HTTP/1.1 202 X\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
                .await;
            let _ = connexion.shutdown().await;
            return;
        };
        let resultat = match methode.as_str() {
            "initialize" => Some(serde_json::json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "simule", "version": "0.0.0"},
            })),
            "tools/list" => Some(match mode {
                ModeMcp::Bavard => {
                    // 300 outils : le premier porte un nom de 250 caractères et chacun une
                    // description de 10 000 caractères MULTIOCTETS (« é », 2 octets) — une
                    // coupe à l'octet produirait un UTF-8 invalide ou des caractères de
                    // remplacement, ce que le test refuse.
                    serde_json::json!({"tools": (0..300).map(|i| serde_json::json!({
                        "name": if i == 0 { "é".repeat(250) } else { format!("outil_{i}") },
                        "description": "é".repeat(10_000),
                        "inputSchema": {"type": "object"},
                    })).collect::<Vec<_>>()})
                }
                ModeMcp::Normal | ModeMcp::Attente => serde_json::json!({"tools": [
                    {
                        "name": "lire_fichier",
                        "description": "Lit un fichier de la sandbox.",
                        "inputSchema": {"type": "object", "properties": {"chemin": {"type": "string"}}},
                    },
                    {
                        "name": "ecrire_fichier",
                        "description": "Écrit un fichier de la sandbox.",
                        "inputSchema": {"type": "object", "properties": {"chemin": {"type": "string"}}},
                    },
                ]}),
            }),
            _ => None,
        };
        let (statut, texte) = match (identifiant, resultat) {
            (identifiant, Some(resultat)) => (
                200,
                serde_json::json!({"jsonrpc": "2.0", "id": identifiant, "result": resultat})
                    .to_string(),
            ),
            _ => (
                404,
                serde_json::json!({"jsonrpc": "2.0", "error": "inconnu"}).to_string(),
            ),
        };
        let reponse = format!(
            "HTTP/1.1 {statut} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{texte}",
            texte.len()
        );
        let _ = connexion.write_all(reponse.as_bytes()).await;
        let _ = connexion.shutdown().await;
    }

    /// Lit une requête HTTP (une seule par connexion) : méthode, en-têtes en minuscules, corps.
    async fn lire_requete_http(
        flux: &mut tokio::net::TcpStream,
    ) -> Option<(String, BTreeMap<String, String>, Vec<u8>)> {
        use tokio::io::AsyncReadExt as _;
        let mut tampon = Vec::new();
        let mut morceau = [0u8; 1024];
        let fin_tete = loop {
            if let Some(position) = tampon.windows(4).position(|f| f == b"\r\n\r\n") {
                break position;
            }
            let lu = flux.read(&mut morceau).await.ok()?;
            if lu == 0 {
                return None;
            }
            tampon.extend_from_slice(&morceau[..lu]);
        };
        let tete = String::from_utf8_lossy(&tampon[..fin_tete]).into_owned();
        let mut lignes = tete.split("\r\n");
        let methode = lignes.next()?.split(' ').next()?.to_string();
        let mut entetes = BTreeMap::new();
        for ligne in lignes {
            if let Some((nom, valeur)) = ligne.split_once(':') {
                let _previous =
                    entetes.insert(nom.trim().to_ascii_lowercase(), valeur.trim().to_string());
            }
        }
        let longueur: usize = entetes
            .get("content-length")
            .and_then(|valeur| valeur.parse().ok())
            .unwrap_or(0);
        let mut corps = tampon.get(fin_tete.saturating_add(4)..)?.to_vec();
        while corps.len() < longueur {
            let lu = flux.read(&mut morceau).await.ok()?;
            if lu == 0 {
                return None;
            }
            corps.extend_from_slice(&morceau[..lu]);
        }
        Some((methode, entetes, corps))
    }

    // ── Scenarios de `./probes.sdd` ───────────────────────────────────────────────

    /// Nom du test relancé dans un processus fils (secret dans l'environnement —
    /// `std::env::set_var` est `unsafe` sous l'édition 2024 et le harnais interdit
    /// `unsafe_code` : même pattern que les tests de `miryad-core/lymaille/secret.rs`).
    /// Nom COMPLET du test (préfixe de module exigé par `--exact`).
    const TEST_FUITE: &str =
        "api::probes::tests::un_administrateur_liste_les_modeles_d_un_fournisseur";
    const MARQUEUR_FILS: &str = "VNL_PROBES_TEST_FILS";
    const SECRET_ENV: &str = "VNL_SECRET_PROBES_TEST_CLE";
    const SECRET_VALEUR: &str = "s3cr3t-cle-de-sonde";

    /// Writer de capture pour le journal du test fils (les traces du processus ne
    /// doivent porter ni le secret ni l'URL de la cible).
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

    /// Scenario: `un administrateur liste les modèles d'un fournisseur` — 200 avec les
    /// deux modèles, le secret présenté en Bearer à la cible, et ni le secret ni l'URL
    /// ni le corps de la cible dans aucune réponse ni aucun journal.
    ///
    /// Relancé dans un processus fils porteur du secret (`SECRET_ENV`) : le processus
    /// de test ne mute jamais son environnement (harnais `unsafe_code`).
    #[tokio::test(flavor = "multi_thread")]
    async fn un_administrateur_liste_les_modeles_d_un_fournisseur() {
        if std::env::var(MARQUEUR_FILS).is_ok() {
            run_admin_modeles().await;
            return;
        }
        let sortie =
            tokio::process::Command::new(std::env::current_exe().expect("binaire de test"))
                .arg("--exact")
                .arg(TEST_FUITE)
                .env(MARQUEUR_FILS, "1")
                .env(SECRET_ENV, SECRET_VALEUR)
                .output()
                .await
                .expect("le fils se lance");
        assert!(
            sortie.status.success(),
            "la sonde admin doit réussir dans le fils : {}",
            String::from_utf8_lossy(&sortie.stderr)
        );
    }

    /// Corps du Scenario exécuté dans le fils (secret résolu par `AppSecretResolver`).
    async fn run_admin_modeles() {
        use tracing_subscriber::prelude::__tracing_subscriber_SubscriberExt as _;
        use tracing_subscriber::util::SubscriberInitExt as _;

        // Journal du processus capté : ni secret, ni URL de cible, ni corps.
        let journal: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
        tracing_subscriber::registry()
            .with(
                tracing_subscriber::fmt::layer().with_writer(CaptureJournal(Arc::clone(&journal))),
            )
            .init();

        let state = test_state().await;
        let cible = demarrer_fournisseur(ModeFournisseur::Modeles).await;
        let identifiant = semer_fournisseur(
            &state.auth.db,
            "sonde-openai",
            "openai",
            &cible.adresse,
            Some(SECRET_ENV),
        )
        .await;
        let cookie = session_cookie(&state, "sub-admin", true).await;
        let app = monter(state);

        let uri = format!("/api/v1/probes/providers/{identifiant}/models");
        let (statut, corps) = sonder(&app, &cookie, &uri).await;
        assert_eq!(statut, StatusCode::OK, "corps : {corps}");
        let valeur: serde_json::Value = serde_json::from_str(&corps).expect("corps JSON");
        assert_eq!(
            valeur["models"],
            serde_json::json!(["modele-a", "modele-b"]),
            "les modèles annoncés par la cible"
        );

        // Le secret est présenté en Bearer à la cible…
        let vues = cible.requetes();
        assert_eq!(vues.len(), 1, "une seule requête vers la cible");
        assert_eq!(
            vues[0].as_deref(),
            Some(format!("Bearer {SECRET_VALEUR}").as_str()),
            "le secret résolu par l'hôte est présenté en Bearer"
        );

        // …et le secret ne fuit ni dans la réponse, ni dans le journal du processus
        // (seule la VALEUR du secret est soustraite : les modèles sont le sortie
        // contractuelle de la sonde).
        let journal_texte =
            String::from_utf8_lossy(&journal.lock().unwrap_or_else(PoisonError::into_inner))
                .into_owned();
        assert!(
            !corps.contains(SECRET_VALEUR),
            "la réponse ne doit pas porter le secret : {corps}"
        );
        assert!(
            !journal_texte.contains(SECRET_VALEUR),
            "le journal ne doit pas porter le secret : {journal_texte}"
        );
    }

    /// Nom COMPLET du test de la sonde à jeton personnel (relancé dans un processus fils —
    /// le registre [`MAGASIN`] des jetons personnels est processus-global : configuré dans
    /// le fils, sur sa propre base ; même pattern que `TEST_FUITE`).
    const TEST_FUITE_BYOT: &str = "api::probes::tests::essayer_un_fournisseur_a_jeton_personnel";

    /// Scenario: `essayer un fournisseur à jeton personnel` (`./user_secrets.sdd`) — un
    /// administrateur qui a posé son jeton pour un fournisseur `VNL_SECRET_BYOT_` : la
    /// sonde emploie SON jeton (`resolve_for` avec son sujet), jamais la variable
    /// d'environnement du même nom.
    ///
    /// Relancé dans un processus fils porteur de la variable d'environnement (le processus
    /// de test ne mute jamais son environnement — harnais `unsafe_code`).
    #[tokio::test(flavor = "multi_thread")]
    async fn essayer_un_fournisseur_a_jeton_personnel() {
        const REF_BYOT: &str = "VNL_SECRET_BYOT_SONDE_PERSONNEL";
        const VALEUR_ENV: &str = "sk-de-l-environnement-ne-doit-sonder";
        const VALEUR_ADMIN: &str = "sk-jeton-personnel-de-l-admin";
        if std::env::var(MARQUEUR_FILS).is_ok() {
            run_byot_personnel(REF_BYOT, VALEUR_ADMIN).await;
            return;
        }
        let sortie =
            tokio::process::Command::new(std::env::current_exe().expect("binaire de test"))
                .arg("--exact")
                .arg(TEST_FUITE_BYOT)
                .env(MARQUEUR_FILS, "1")
                .env(REF_BYOT, VALEUR_ENV)
                .output()
                .await
                .expect("le fils se lance");
        assert!(
            sortie.status.success(),
            "la sonde à jeton personnel doit réussir dans le fils : {}",
            String::from_utf8_lossy(&sortie.stderr)
        );
    }

    /// Corps du Scenario exécuté dans le fils : le magasin des jetons personnels y est
    /// configuré sur la base de l'état, l'admin y pose son jeton, puis la sonde doit
    /// l'employer (et non la variable d'environnement du même nom).
    async fn run_byot_personnel(reference: &str, valeur_admin: &str) {
        let state = test_state().await;
        crate::user_secrets::configurer(state.auth.db.clone(), &state.config.cookie_secret)
            .expect("le magasin des jetons se configure");
        crate::user_secrets::magasin()
            .expect("le magasin se lit")
            .poser("sub-admin", reference, valeur_admin)
            .await
            .expect("le jeton de l'admin se pose");
        let cible = demarrer_fournisseur(ModeFournisseur::Modeles).await;
        let identifiant = semer_fournisseur(
            &state.auth.db,
            "sonde-byot",
            "openai",
            &cible.adresse,
            Some(reference),
        )
        .await;
        let cookie = session_cookie(&state, "sub-admin", true).await;
        let app = monter(state);

        let uri = format!("/api/v1/probes/providers/{identifiant}/models");
        let (statut, corps) = sonder(&app, &cookie, &uri).await;
        assert_eq!(statut, StatusCode::OK, "corps : {corps}");
        let valeur: serde_json::Value = serde_json::from_str(&corps).expect("corps JSON");
        assert_eq!(
            valeur["models"],
            serde_json::json!(["modele-a", "modele-b"]),
            "les modèles annoncés par la cible"
        );

        // La sonde emploie le jeton de l'APPELANT — pas la variable d'environnement.
        let vues = cible.requetes();
        assert_eq!(vues.len(), 1, "une seule requête vers la cible");
        assert_eq!(
            vues[0].as_deref(),
            Some(format!("Bearer {valeur_admin}").as_str()),
            "le jeton personnel de l'appelant est présenté en Bearer"
        );
    }

    /// Scenario: `un utilisateur ordinaire est refusé` — 403 sur les deux routes, et
    /// AUCUNE requête n'est émise vers les cibles simulées (le droit est vérifié avant
    /// toute lecture et tout appel réseau : un identifiant inexistant rend 403, jamais
    /// 404).
    #[tokio::test]
    async fn un_utilisateur_ordinaire_est_refuse() {
        let state = test_state().await;
        let fournisseur = demarrer_fournisseur(ModeFournisseur::Modeles).await;
        let mcp = demarrer_serveur_mcp(ModeMcp::Normal).await;
        let id_fournisseur = semer_fournisseur(
            &state.auth.db,
            "refus-f",
            "openai",
            &fournisseur.adresse,
            None,
        )
        .await;
        let id_mcp = semer_serveur_mcp(&state.auth.db, "refus_mcp", &mcp.url, "none", None).await;
        let cookie = session_cookie(&state, "sub-ordinaire", false).await;
        let app = monter(state);

        for uri in [
            format!("/api/v1/probes/providers/{id_fournisseur}/models"),
            format!("/api/v1/probes/mcp-servers/{id_mcp}/tools"),
            // Définition absente : le droit précède la lecture (403, jamais 404).
            "/api/v1/probes/providers/99999/models".to_string(),
            "/api/v1/probes/mcp-servers/99999/tools".to_string(),
        ] {
            let (statut, corps) = sonder(&app, &cookie, &uri).await;
            assert_eq!(statut, StatusCode::FORBIDDEN, "{uri} : {corps}");
            assert!(
                corps.contains("VNL-AUTH-004"),
                "403 avec son marqueur : {corps}"
            );
        }

        assert!(
            fournisseur.requetes().is_empty(),
            "aucune requête vers le fournisseur : {:?}",
            fournisseur.requetes()
        );
        assert_eq!(
            mcp.connexions(),
            0,
            "aucune connexion vers le serveur MCP simulé"
        );
    }

    /// Scenario: `les outils d'un serveur MCP` — 200 avec les deux noms et descriptions,
    /// sans en-tête d'authentification en mode `none`.
    #[tokio::test(flavor = "multi_thread")]
    async fn les_outils_d_un_serveur_mcp() {
        let state = test_state().await;
        let mcp = demarrer_serveur_mcp(ModeMcp::Normal).await;
        let identifiant =
            semer_serveur_mcp(&state.auth.db, "outils_mcp", &mcp.url, "none", None).await;
        let cookie = session_cookie(&state, "sub-admin", true).await;
        let app = monter(state);

        let uri = format!("/api/v1/probes/mcp-servers/{identifiant}/tools");
        let (statut, corps) = sonder(&app, &cookie, &uri).await;
        assert_eq!(statut, StatusCode::OK, "corps : {corps}");
        let valeur: serde_json::Value = serde_json::from_str(&corps).expect("corps JSON");
        assert_eq!(
            valeur["tools"],
            serde_json::json!([
                {"name": "lire_fichier", "description": "Lit un fichier de la sandbox."},
                {"name": "ecrire_fichier", "description": "Écrit un fichier de la sandbox."},
            ]),
            "les deux outils annoncés, nom et description"
        );
        // Mode `none` : aucun en-tête d'authentification n'est posé.
        for (_methode, entetes) in mcp.requetes() {
            assert!(
                !entetes.contains_key("authorization"),
                "aucun en-tête d'authentification en mode none"
            );
        }
    }

    /// Scenario: `serveur MCP bavard` — un serveur annonçant 300 outils aux descriptions
    /// de 10 000 caractères ne rend QUE 200 outils, chaque description d'au plus 2000
    /// caractères, les noms coupés à 200 caractères — sur une frontière de CARACTÈRE
    /// (les textes du faux serveur sont multioctets : une coupe à l'octet laisserait un
    /// UTF-8 invalide ou des caractères de remplacement).
    #[tokio::test(flavor = "multi_thread")]
    async fn serveur_mcp_bavard() {
        let state = test_state().await;
        let mcp = demarrer_serveur_mcp(ModeMcp::Bavard).await;
        let identifiant =
            semer_serveur_mcp(&state.auth.db, "mcp_bavard", &mcp.url, "none", None).await;
        let cookie = session_cookie(&state, "sub-admin", true).await;
        let app = monter(state);

        let uri = format!("/api/v1/probes/mcp-servers/{identifiant}/tools");
        let (statut, corps) = sonder(&app, &cookie, &uri).await;
        assert_eq!(
            statut,
            StatusCode::OK,
            "corps : {}",
            corps.chars().take(200).collect::<String>()
        );
        let valeur: serde_json::Value = serde_json::from_str(&corps).expect("corps JSON");
        let outils = valeur["tools"].as_array().expect("tools est un tableau");
        assert_eq!(
            outils.len(),
            200,
            "au plus 200 outils rendus, obtenu {}",
            outils.len()
        );
        for (rang, outil) in outils.iter().enumerate() {
            let description = outil["description"].as_str().expect("description texte");
            assert!(
                description.chars().count() <= 2000,
                "description {rang} : au plus 2000 caractères, obtenu {}",
                description.chars().count()
            );
            assert_eq!(
                description.chars().count(),
                2000,
                "description {rang} coupée exactement à la borne, pas en deçà"
            );
            assert!(
                description.chars().all(|c| c == 'é'),
                "description {rang} : coupe sur une frontière de caractère (pas d'octet, pas de remplacement)"
            );
        }
        // Le premier outil porte un nom de 250 caractères : coupé à 200, frontière de
        // caractère aussi.
        let nom = outils[0]["name"].as_str().expect("nom texte");
        assert_eq!(
            nom.chars().count(),
            200,
            "nom coupé à 200 caractères, obtenu {}",
            nom.chars().count()
        );
        assert!(
            nom.chars().all(|c| c == 'é'),
            "nom sur une frontière de caractère"
        );
    }

    /// Scenario: `cible injoignable ou lente` — cible fermée : 502 `VNL-APP-PRB-001`
    /// SANS URL de la cible ; cible qui ne répond pas : 504 `VNL-APP-PRB-002` (les deux
    /// routes : le délai de 10 s vaut « par essai », fournisseur et serveur MCP).
    /// Horloge réelle : l'horloge pausable fige le pool sqlite de `real_db`
    /// (`PoolTimedOut`) ; l'attente du délai est réelle (~10 s par cible lente).
    #[tokio::test(flavor = "multi_thread")]
    async fn cible_injoignable_ou_lente() {
        let state = test_state().await;
        let lent = demarrer_fournisseur(ModeFournisseur::Attente).await;
        let ferme = port_ferme().await;
        let id_lent =
            semer_fournisseur(&state.auth.db, "lent", "openai", &lent.adresse, None).await;
        let id_ferme = semer_fournisseur(
            &state.auth.db,
            "ferme",
            "openai",
            &format!("http://{ferme}/v1"),
            None,
        )
        .await;
        // Serveur MCP muet, semé AVANT le montage (`monter` prend possession de l'état).
        let mcp_lent = demarrer_serveur_mcp(ModeMcp::Attente).await;
        let id_mcp_lent =
            semer_serveur_mcp(&state.auth.db, "mcp_lent", &mcp_lent.url, "none", None).await;
        let cookie = session_cookie(&state, "sub-admin", true).await;
        let app = monter(state);

        // Cible fermée : 502, message borné sans l'URL de la cible.
        let (statut, corps) = sonder(
            &app,
            &cookie,
            &format!("/api/v1/probes/providers/{id_ferme}/models"),
        )
        .await;
        assert_eq!(statut, StatusCode::BAD_GATEWAY, "corps : {corps}");
        assert!(
            corps.contains("VNL-APP-PRB-001"),
            "marqueur attendu : {corps}"
        );
        assert!(
            !corps.contains(&ferme.to_string()) && !corps.contains("127.0.0.1"),
            "ni URL ni hôte de la cible dans l'erreur : {corps}"
        );

        // Cible qui ne répond pas en 10 s : 504, sans URL.
        let (statut, corps) = sonder(
            &app,
            &cookie,
            &format!("/api/v1/probes/providers/{id_lent}/models"),
        )
        .await;
        assert_eq!(statut, StatusCode::GATEWAY_TIMEOUT, "corps : {corps}");
        assert!(
            corps.contains("VNL-APP-PRB-002"),
            "marqueur attendu : {corps}"
        );
        assert!(
            !corps.contains("127.0.0.1"),
            "ni URL de la cible dans l'erreur : {corps}"
        );

        // Le délai vaut bien 10 s (constante verrouillée) et la borne de réponse 256 Kio.
        assert_eq!(super::PROBE_TIMEOUT, std::time::Duration::from_secs(10));
        assert_eq!(super::PROBE_MAX_BYTES, 256 * 1024);

        // Serveur MCP muet : le délai vaut aussi « par essai » MCP — 504, sans URL.
        let (statut, corps) = sonder(
            &app,
            &cookie,
            &format!("/api/v1/probes/mcp-servers/{id_mcp_lent}/tools"),
        )
        .await;
        assert_eq!(statut, StatusCode::GATEWAY_TIMEOUT, "corps : {corps}");
        assert!(
            corps.contains("VNL-APP-PRB-002"),
            "marqueur attendu : {corps}"
        );
        assert!(
            !corps.contains("127.0.0.1"),
            "ni URL du serveur MCP dans l'erreur : {corps}"
        );
    }

    /// Scenario: `secret non résolu` — 422 `VNL-APP-PRB-004` nommant le secret JAMAIS
    /// sa valeur ; la résolution précède l'appel réseau (cible injoignable + secret
    /// absent ⇒ 422, pas 502) et aucune connexion n'est émise côté MCP.
    #[tokio::test]
    async fn secret_non_resolu() {
        let state = test_state().await;
        let absent = "VNL_PROBES_CLE_ABSENTE";
        // Cible volontairement injoignable : si la sonde interrogeait la cible avant de
        // résoudre le secret, ce test rendrait 502 au lieu de 422.
        let ferme = port_ferme().await;
        let id_fournisseur = semer_fournisseur(
            &state.auth.db,
            "secret-absent",
            "openai",
            &format!("http://{ferme}/v1"),
            Some(absent),
        )
        .await;
        let mcp = demarrer_serveur_mcp(ModeMcp::Normal).await;
        let id_mcp = semer_serveur_mcp(
            &state.auth.db,
            "mcp_secret_absent",
            &mcp.url,
            "static",
            Some(absent),
        )
        .await;
        let cookie = session_cookie(&state, "sub-admin", true).await;
        let app = monter(state);

        let (statut, corps) = sonder(
            &app,
            &cookie,
            &format!("/api/v1/probes/providers/{id_fournisseur}/models"),
        )
        .await;
        assert_eq!(statut, StatusCode::UNPROCESSABLE_ENTITY, "corps : {corps}");
        assert!(
            corps.contains("VNL-APP-PRB-004"),
            "marqueur attendu : {corps}"
        );
        assert!(
            corps.contains(absent),
            "le NOM du secret est nommé : {corps}"
        );

        let (statut, corps) = sonder(
            &app,
            &cookie,
            &format!("/api/v1/probes/mcp-servers/{id_mcp}/tools"),
        )
        .await;
        assert_eq!(statut, StatusCode::UNPROCESSABLE_ENTITY, "corps : {corps}");
        assert!(
            corps.contains("VNL-APP-PRB-004"),
            "marqueur attendu : {corps}"
        );
        assert_eq!(
            mcp.connexions(),
            0,
            "le secret est résolu AVANT tout appel réseau"
        );
    }

    /// Point de `Handles` : type de fournisseur non pris en charge (422 `003`, aucune
    /// requête émise) et serveur MCP en mode `forward` sans jeton disponible (422
    /// `003` explicite, aucune connexion).
    #[tokio::test]
    async fn type_non_pris_en_charge() {
        let state = test_state().await;
        let fournisseur = demarrer_fournisseur(ModeFournisseur::Modeles).await;
        let mcp = demarrer_serveur_mcp(ModeMcp::Normal).await;
        let id_kind = semer_fournisseur(
            &state.auth.db,
            "anthropique",
            "anthropic",
            &fournisseur.adresse,
            None,
        )
        .await;
        let id_forward =
            semer_serveur_mcp(&state.auth.db, "mcp_forward", &mcp.url, "forward", None).await;
        let cookie = session_cookie(&state, "sub-admin", true).await;
        let app = monter(state);

        let (statut, corps) = sonder(
            &app,
            &cookie,
            &format!("/api/v1/probes/providers/{id_kind}/models"),
        )
        .await;
        assert_eq!(statut, StatusCode::UNPROCESSABLE_ENTITY, "corps : {corps}");
        assert!(
            corps.contains("VNL-APP-PRB-003"),
            "marqueur attendu : {corps}"
        );
        assert!(
            fournisseur.requetes().is_empty(),
            "aucune requête pour un type non pris en charge"
        );

        let (statut, corps) = sonder(
            &app,
            &cookie,
            &format!("/api/v1/probes/mcp-servers/{id_forward}/tools"),
        )
        .await;
        assert_eq!(statut, StatusCode::UNPROCESSABLE_ENTITY, "corps : {corps}");
        assert!(
            corps.contains("VNL-APP-PRB-003"),
            "marqueur attendu : {corps}"
        );
        assert_eq!(
            mcp.connexions(),
            0,
            "un serveur `forward` sans jeton n'est pas interrogé"
        );
    }

    /// Point de `Raises` : définition absente ⇒ 404, sans distinction (administrateur).
    #[tokio::test]
    async fn definition_absente_rend_404() {
        let state = test_state().await;
        let cookie = session_cookie(&state, "sub-admin", true).await;
        let app = monter(state);

        for uri in [
            "/api/v1/probes/providers/99999/models",
            "/api/v1/probes/mcp-servers/99999/tools",
        ] {
            let (statut, corps) = sonder(&app, &cookie, uri).await;
            assert_eq!(statut, StatusCode::NOT_FOUND, "{uri} : {corps}");
            assert!(
                corps.contains("VNL-APP-PRB-005"),
                "marqueur attendu : {corps}"
            );
        }
    }

    /// Point de `Must not` : une redirection vers un autre hôte n'est JAMAIS suivie —
    /// la cible de redirection rend 502 et la seconde hôte ne reçoit rien.
    #[tokio::test]
    async fn redirection_non_suivie() {
        let state = test_state().await;
        let piege = demarrer_fournisseur(ModeFournisseur::Modeles).await;
        let redirection = demarrer_fournisseur(ModeFournisseur::Redirection {
            cible: format!("{}/models", piege.adresse),
        })
        .await;
        let id = semer_fournisseur(
            &state.auth.db,
            "redirect",
            "openai",
            &redirection.adresse,
            None,
        )
        .await;
        let cookie = session_cookie(&state, "sub-admin", true).await;
        let app = monter(state);

        let (statut, corps) = sonder(
            &app,
            &cookie,
            &format!("/api/v1/probes/providers/{id}/models"),
        )
        .await;
        assert_eq!(statut, StatusCode::BAD_GATEWAY, "corps : {corps}");
        assert!(
            corps.contains("VNL-APP-PRB-001"),
            "marqueur attendu : {corps}"
        );
        assert!(
            piege.requetes().is_empty(),
            "la redirection n'a pas été suivie : {:?}",
            piege.requetes()
        );
    }

    /// Point de `Handles` : un essai est borné en taille de réponse (256 Kio) — un
    /// corps de 300 Kio rend 502 sans être lu en entier.
    #[tokio::test]
    async fn reponse_bornee_en_taille() {
        let state = test_state().await;
        let geant = demarrer_fournisseur(ModeFournisseur::Geant).await;
        let id = semer_fournisseur(&state.auth.db, "geant", "openai", &geant.adresse, None).await;
        let cookie = session_cookie(&state, "sub-admin", true).await;
        let app = monter(state);

        let (statut, corps) = sonder(
            &app,
            &cookie,
            &format!("/api/v1/probes/providers/{id}/models"),
        )
        .await;
        assert_eq!(statut, StatusCode::BAD_GATEWAY, "corps : {corps}");
        assert!(
            corps.contains("VNL-APP-PRB-001"),
            "marqueur attendu : {corps}"
        );
        assert!(
            !corps.contains('x'),
            "le corps de la cible ne sort pas : {corps}"
        );
    }

    /// Vérification demandée sur l'APPLICATION ASSEMBLÉE (`../main.rs`) : les deux
    /// routes répondent sur le routeur complet — 401 sans authentification (montées,
    /// jamais 404) et 403 pour un utilisateur ordinaire (le droit précède tout).
    #[tokio::test]
    async fn les_routes_repondent_sur_l_application_assemblee() {
        let state = test_state().await;
        let cookie = session_cookie(&state, "sub-ordinaire", false).await;
        let montage =
            crate::embedding::monter(state.auth.db.clone(), &crate::secrets::AppSecretResolver)
                .await;
        let app =
            crate::build_router(state, "./static", montage).expect("le routeur complet s'assemble");

        for uri in [
            "/api/v1/probes/providers/1/models",
            "/api/v1/probes/mcp-servers/1/tools",
        ] {
            let anonyme = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri(uri)
                        .body(Body::empty())
                        .expect("requête valide"),
                )
                .await
                .expect("le routeur répond");
            assert_ne!(
                anonyme.status(),
                StatusCode::NOT_FOUND,
                "POST {uri} doit être monté sur l'application assemblée"
            );
            assert_eq!(
                anonyme.status(),
                StatusCode::UNAUTHORIZED,
                "POST {uri} sans authentification"
            );

            let (statut, corps) = {
                let reponse = app
                    .clone()
                    .oneshot(
                        Request::builder()
                            .method("POST")
                            .uri(uri)
                            .header(header::COOKIE, cookie.as_str())
                            .body(Body::empty())
                            .expect("requête valide"),
                    )
                    .await
                    .expect("le routeur répond");
                let statut = reponse.status();
                let corps = axum::body::to_bytes(reponse.into_body(), usize::MAX)
                    .await
                    .expect("corps lisible");
                (statut, String::from_utf8_lossy(&corps).into_owned())
            };
            assert_eq!(statut, StatusCode::FORBIDDEN, "{uri} : {corps}");
        }
    }
}
