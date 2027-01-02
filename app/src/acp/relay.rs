//! Relais des sessions d'agents externes ACP — contrat : `./relay.sdd`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::convert::Infallible;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::{FromRequestParts, Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header::AUTHORIZATION};
use axum::middleware::Next;
use axum::response::IntoResponse;
use axum::response::sse::{Event as SseEvent, Sse};
use futures::{SinkExt as _, Stream, StreamExt as _};
use lymaille::{CancelHandle, SessionId, SessionKind};
use miryad_core::auth::{AuthPrincipal, PrincipalSource};
use miryad_core::lymaille::LymailleError;
use miryad_core::lymaille::interactive::external::ExternalEntry;
use miryad_core::lymaille::interactive::manager::SessionManager;
use miryad_core::lymaille::interactive::{SessionEvent, SessionEventKind, SessionOutcome};
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use zeroize::Zeroizing;

use crate::AppState;
use crate::api::acp_agents::{self, Declaration};
use crate::db::entities::acp_sessions;

/// État partagé de la couche de relais.
#[derive(Clone)]
pub(crate) struct RelayState {
    /// Gestionnaire de sessions amont.
    manager: SessionManager,
    /// État de l'application.
    app: AppState,
    /// Accès aux sandboxes.
    access: Arc<dyn SandboxAccess>,
    /// Processus, tours et événements des sessions externes.
    runtime: Arc<RelayRuntime>,
}

impl RelayState {
    /// Construit l'état de production.
    #[must_use]
    pub(crate) fn new(manager: SessionManager, app: AppState) -> Self {
        Self {
            manager,
            app,
            access: Arc::new(K8sSandboxAccess),
            runtime: Arc::new(RelayRuntime::new()),
        }
    }

    /// Construit l'état avec un accès injecté, réservé aux tests.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn with_access(
        manager: SessionManager,
        app: AppState,
        access: Arc<dyn SandboxAccess>,
    ) -> Self {
        Self {
            manager,
            app,
            access,
            runtime: Arc::new(RelayRuntime::new()),
        }
    }
}

/// Connexion à une sandbox ACP.
pub(crate) struct SandboxConnection {
    /// URL WebSocket de la route `/acp`.
    pub url: String,
    /// Jeton du `ServiceAccount` de l'Owner.
    pub token: Zeroizing<String>,
}

/// Erreur de relais rendue en HTTP.
#[derive(Debug)]
pub(crate) struct RelayError {
    /// Statut HTTP.
    pub status: StatusCode,
    /// Message public.
    pub message: String,
    /// Erreur applicative d'origine, rendue sans réécriture.
    app: Option<crate::error::AppError>,
}

impl RelayError {
    /// Construit une erreur HTTP.
    #[must_use]
    pub(crate) fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
            app: None,
        }
    }

    /// Conserve une erreur applicative et son rendu d'origine.
    #[must_use]
    pub(crate) fn app(error: crate::error::AppError) -> Self {
        let status = match &error {
            crate::error::AppError::Forbidden => StatusCode::FORBIDDEN,
            crate::error::AppError::K8sNotFound(_)
            | crate::error::AppError::WorkflowNotFound
            | crate::error::AppError::WorkflowSandboxNotFound
            | crate::error::AppError::WorkflowRunNotFound => StatusCode::NOT_FOUND,
            crate::error::AppError::SandboxBranchEmpty
            | crate::error::AppError::ProjectRepoUrlInvalid => StatusCode::UNPROCESSABLE_ENTITY,
            crate::error::AppError::SandboxNotExposed
            | crate::error::AppError::WorkflowNameTaken(_)
            | crate::error::AppError::WorkflowSandboxForeignProject(_)
            | crate::error::AppError::WorkflowSandboxNotRunning(_)
            | crate::error::AppError::WorkflowSandboxRequired => StatusCode::CONFLICT,
            crate::error::AppError::McpError(_)
            | crate::error::AppError::RequestError(_)
            | crate::error::AppError::K8sConfigError(_)
            | crate::error::AppError::SandboxRelayUnavailable => StatusCode::BAD_GATEWAY,
            crate::error::AppError::GitPathInvalid => StatusCode::BAD_REQUEST,
            crate::error::AppError::WorkflowEngineNotConfigured
            | crate::error::AppError::WorkflowEngineUnavailable(_) => {
                StatusCode::SERVICE_UNAVAILABLE
            }
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Self {
            status,
            message: error.to_string(),
            app: Some(error),
        }
    }

    /// Traduit une erreur de miryad-core sans exposer son détail interne.
    fn lymaille(error: LymailleError) -> Self {
        match error {
            LymailleError::UnknownSubject | LymailleError::Forbidden(_) => {
                Self::new(StatusCode::FORBIDDEN, "forbidden")
            }
            LymailleError::NotFound(_) => Self::new(StatusCode::NOT_FOUND, "session not found"),
            LymailleError::Conflict(message) => Self::new(StatusCode::CONFLICT, message),
            LymailleError::InvalidDefinition(detail) => {
                Self::new(StatusCode::UNPROCESSABLE_ENTITY, detail)
            }
            other => Self::new(StatusCode::INTERNAL_SERVER_ERROR, other.to_string()),
        }
    }
}

impl From<crate::error::AppError> for RelayError {
    fn from(error: crate::error::AppError) -> Self {
        Self::app(error)
    }
}

impl IntoResponse for RelayError {
    fn into_response(self) -> axum::response::Response {
        if let Some(error) = self.app {
            return error.into_response();
        }
        (
            self.status,
            Json(serde_json::json!({"error": self.message})),
        )
            .into_response()
    }
}

/// Port d'accès aux sandboxes, injectable pour les tests.
#[async_trait::async_trait]
pub(crate) trait SandboxAccess: Send + Sync {
    /// Autorise l'accès à une sandbox avant l'ouverture.
    async fn authorize(
        &self,
        app: &AppState,
        principal: &AuthPrincipal,
        owner: &str,
        sandbox: &str,
    ) -> Result<(), RelayError>;

    /// Ouvre la connexion ACP et retourne son URL et son jeton.
    async fn connect(
        &self,
        app: &AppState,
        principal: &AuthPrincipal,
        owner: &str,
        sandbox: &str,
        declaration: &Declaration,
    ) -> Result<SandboxConnection, RelayError>;
}

/// Accès Kubernetes de production.
pub(crate) struct K8sSandboxAccess;

#[async_trait::async_trait]
impl SandboxAccess for K8sSandboxAccess {
    async fn authorize(
        &self,
        app: &AppState,
        principal: &AuthPrincipal,
        owner: &str,
        sandbox: &str,
    ) -> Result<(), RelayError> {
        let (actual, _client) = crate::api::sandboxes::scope_owned_sandbox(
            app,
            &principal.subject,
            principal.email.as_deref(),
            sandbox,
        )
        .await
        .map_err(RelayError::app)?;
        if actual != owner {
            return Err(not_found());
        }
        Ok(())
    }

    async fn connect(
        &self,
        app: &AppState,
        principal: &AuthPrincipal,
        owner: &str,
        sandbox: &str,
        _declaration: &Declaration,
    ) -> Result<SandboxConnection, RelayError> {
        let (actual, client) = crate::api::sandboxes::scope_owned_sandbox(
            app,
            &principal.subject,
            principal.email.as_deref(),
            sandbox,
        )
        .await
        .map_err(RelayError::app)?;
        if actual != owner {
            return Err(not_found());
        }
        let mcp = client
            .sandbox_mcp_url(owner, sandbox)
            .await
            .map_err(crate::error::AppError::from)
            .map_err(RelayError::app)?;
        let token = client
            .owner_token(owner)
            .await
            .map_err(crate::error::AppError::from)
            .map_err(RelayError::app)?;
        let url = acp_websocket_url(&mcp)?;
        Ok(SandboxConnection {
            url,
            token: Zeroizing::new(token.token),
        })
    }
}

fn not_found() -> RelayError {
    RelayError::new(StatusCode::NOT_FOUND, "session not found")
}

fn invalid_json() -> RelayError {
    RelayError::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid JSON body")
}

/// Convertit l'URL MCP interne en URL WebSocket `/acp`, sans jamais rendre l'URL au client.
fn acp_websocket_url(mcp: &str) -> Result<String, RelayError> {
    let mut url = url::Url::parse(mcp)
        .map_err(|_| RelayError::new(StatusCode::BAD_GATEWAY, "sandbox ACP URL unavailable"))?;
    let scheme = match url.scheme() {
        "http" => "ws",
        "https" => "wss",
        _ => {
            return Err(RelayError::new(
                StatusCode::BAD_GATEWAY,
                "sandbox ACP URL unavailable",
            ));
        }
    };
    url.set_scheme(scheme)
        .map_err(|()| RelayError::new(StatusCode::BAD_GATEWAY, "sandbox ACP URL unavailable"))?;
    url.set_path("/acp");
    url.set_query(None);
    url.set_fragment(None);
    Ok(url.to_string())
}

const MAX_PROCESSES_PER_USER: usize = 4;
const IDLE_CLOSE: Duration = Duration::from_mins(30);
const KEEPALIVE: Duration = Duration::from_secs(15);
const EVENT_CAPACITY: usize = 256;
const MAX_CREATE_BODY: usize = 64 * 1024;
const MAX_MESSAGE_BODY: usize = 32 * 1024 * 1024;
const MAX_TEXT_BYTES: usize = 32 * 1024;

/// Échec ACP traduit en événement de tour, sans détail interne.
#[derive(Debug, Clone)]
struct AcpFailure {
    /// Identifiant public `VNL-APP-ACP-*`.
    code: &'static str,
    /// Détail borné et expurgé, le cas échéant.
    detail: Option<String>,
}

impl AcpFailure {
    fn new(code: &'static str) -> Self {
        Self { code, detail: None }
    }

    fn with_detail(code: &'static str, detail: String) -> Self {
        Self {
            code,
            detail: Some(detail),
        }
    }

    fn command_not_found() -> Self {
        Self::new("VNL-APP-ACP-002")
    }

    fn process_dead(stderr: &str) -> Self {
        Self::with_detail("VNL-APP-ACP-003", safe_stderr(stderr))
    }

    fn authentication() -> Self {
        Self::new("VNL-APP-ACP-004")
    }

    fn too_many_processes() -> Self {
        Self::new("VNL-APP-ACP-005")
    }

    fn from_sandbox(code: &str, stderr: Option<&str>) -> Self {
        match code {
            "VNL-SBX-ACP-002" => Self::command_not_found(),
            "VNL-SBX-ACP-004" | "-32000" => Self::authentication(),
            _ => Self::process_dead(stderr.unwrap_or_default()),
        }
    }

    fn from_acp(code: &str) -> Self {
        match code {
            "VNL-APP-ACP-002" => Self::command_not_found(),
            "VNL-APP-ACP-004" | "-32000" => Self::authentication(),
            _ => Self::process_dead(""),
        }
    }

    fn message(&self) -> String {
        let orientation = "use the sandbox terminal";
        let base = match self.code {
            "VNL-APP-ACP-002" => format!("VNL-APP-ACP-002: command not found; {orientation}"),
            "VNL-APP-ACP-003" => {
                format!("VNL-APP-ACP-003: external agent process ended; {orientation}")
            }
            "VNL-APP-ACP-004" => {
                format!("VNL-APP-ACP-004: authentication required; {orientation}")
            }
            "VNL-APP-ACP-005" => "VNL-APP-ACP-005: too many external agent processes".to_string(),
            _ => format!("{}: external agent failure; {orientation}", self.code),
        };
        match &self.detail {
            Some(detail) if !detail.is_empty() => format!("{base}\n{detail}"),
            _ => base,
        }
    }
}

/// Retire les lignes susceptibles de porter un secret d'une fin d'erreur standard.
/// relay.sdd : ce qui est gardé est la DERNIÈRE partie (1024 caractères au plus).
fn safe_stderr(stderr: &str) -> String {
    let mut kept = Vec::new();
    for line in stderr.lines() {
        let lower = line.to_lowercase();
        if ["token", "secret", "password", "api_key", "authorization"]
            .iter()
            .any(|needle| lower.contains(needle))
        {
            continue;
        }
        kept.push(line);
    }
    let joined = kept.join("\n");
    let skip = joined.chars().count().saturating_sub(1_024);
    joined.chars().skip(skip).collect()
}

/// File d'événements d'une session externe.
struct EventSlot {
    /// Diffusion aux abonnés courants.
    sender: broadcast::Sender<SessionEvent>,
    /// Dernier tour, rejoué à un abonné tardif.
    current: Vec<SessionEvent>,
}

impl EventSlot {
    fn new() -> Self {
        let (sender, _) = broadcast::channel(EVENT_CAPACITY);
        Self {
            sender,
            current: Vec::new(),
        }
    }
}

/// Tour actif, conservé pour annulation et fin sans pilote.
#[derive(Clone)]
struct ActiveTurn {
    number: u64,
    text: String,
    cancel_flag: Arc<AtomicBool>,
}

/// Processus ACP d'une session.
struct ProcessEntry {
    /// Sujet propriétaire, pour le quota par utilisateur.
    subject: String,
    /// Commandes envoyées au pilote.
    sender: mpsc::UnboundedSender<DriverCommand>,
    /// Pilote WebSocket/ACP.
    driver: JoinHandle<()>,
    /// Nettoyeur d'inactivité.
    cleanup: JoinHandle<()>,
    /// Dernier usage, en millisecondes.
    last_used: Arc<AtomicU64>,
}

/// Une invite en attente ou en cours dans le pilote.
#[derive(Clone)]
struct Prompt {
    turn: u64,
    text: String,
    token: Option<Zeroizing<String>>,
    cancel: CancelHandle,
    cancel_flag: Arc<AtomicBool>,
}

/// Commandes du pilote d'une connexion.
enum DriverCommand {
    /// Nouveau prompt.
    Prompt(Prompt),
    /// Annulation du tour courant.
    Cancel,
    /// Fermeture de la connexion.
    Close,
}

/// État mutable du relais.
struct RuntimeInner {
    /// Processus par identifiant de session.
    processes: HashMap<String, ProcessEntry>,
    /// Tours actifs par identifiant de session.
    active: HashMap<String, ActiveTurn>,
    /// Files d'événements par identifiant de session.
    events: HashMap<String, EventSlot>,
    /// Dernier rang de tour attribué.
    turns: HashMap<String, u64>,
}

/// Runtime partagé par la couche et les pilotes.
struct RelayRuntime {
    /// Tables sincrones, verrouillées seulement pour de courtes sections.
    inner: Mutex<RuntimeInner>,
    /// Sérialise le début et la fin des tours.
    turn_lock: tokio::sync::Mutex<()>,
    /// Sérialise les lancements de processus.
    start_lock: tokio::sync::Mutex<()>,
}

impl RelayRuntime {
    fn new() -> Self {
        Self {
            inner: Mutex::new(RuntimeInner {
                processes: HashMap::new(),
                active: HashMap::new(),
                events: HashMap::new(),
                turns: HashMap::new(),
            }),
            turn_lock: tokio::sync::Mutex::new(()),
            start_lock: tokio::sync::Mutex::new(()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, RuntimeInner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn emit(inner: &mut RuntimeInner, id: &str, kind: SessionEventKind) {
        let slot = inner
            .events
            .entry(id.to_string())
            .or_insert_with(EventSlot::new);
        let event = SessionEvent {
            session: id.to_string(),
            at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            kind,
        };
        slot.current.push(event.clone());
        let _ = slot.sender.send(event);
    }

    fn begin_turn(&self, id: &SessionId, text: &str) -> ActiveTurn {
        let mut inner = self.lock();
        let key = id.as_str();
        let turn = inner.turns.get(key).copied().unwrap_or(0).saturating_add(1);
        inner.turns.insert(key.to_string(), turn);
        let active = ActiveTurn {
            number: turn,
            text: text.to_string(),
            cancel_flag: Arc::new(AtomicBool::new(false)),
        };
        inner.active.insert(key.to_string(), active.clone());
        if let Some(slot) = inner.events.get_mut(key) {
            slot.current.clear();
        }
        Self::emit(&mut inner, key, SessionEventKind::TurnStarted { turn });
        Self::emit(
            &mut inner,
            key,
            SessionEventKind::UserMessage {
                turn,
                text: text.to_string(),
            },
        );
        active
    }

    fn publish(&self, id: &SessionId, kind: SessionEventKind) {
        Self::emit(&mut self.lock(), id.as_str(), kind);
    }

    fn active_turn(&self, id: &SessionId) -> Option<ActiveTurn> {
        self.lock().active.get(id.as_str()).cloned()
    }

    fn active_matches(&self, id: &SessionId, turn: u64) -> bool {
        self.lock()
            .active
            .get(id.as_str())
            .is_some_and(|active| active.number == turn)
    }

    fn request_cancel(&self, id: &SessionId) -> Option<ActiveTurn> {
        let inner = self.lock();
        let active = inner.active.get(id.as_str()).cloned()?;
        active.cancel_flag.store(true, Ordering::SeqCst);
        Some(active)
    }

    fn clear_active(&self, id: &SessionId, turn: u64) {
        let mut inner = self.lock();
        if inner
            .active
            .get(id.as_str())
            .is_some_and(|active| active.number == turn)
        {
            inner.active.remove(id.as_str());
        }
    }

    fn subscribe(
        &self,
        id: &SessionId,
    ) -> (VecDeque<SessionEvent>, broadcast::Receiver<SessionEvent>) {
        let mut inner = self.lock();
        // relay.sdd : le rejeu ne vaut que pendant un tour actif ; hors d'un tour,
        // l'abonné attend le suivant.
        let turn_active = inner.active.contains_key(id.as_str());
        let slot = inner
            .events
            .entry(id.as_str().to_string())
            .or_insert_with(EventSlot::new);
        let receiver = slot.sender.subscribe();
        let replay = if turn_active {
            slot.current.iter().cloned().collect()
        } else {
            VecDeque::new()
        };
        (replay, receiver)
    }

    fn sender(&self, id: &SessionId) -> Option<mpsc::UnboundedSender<DriverCommand>> {
        self.lock()
            .processes
            .get(id.as_str())
            .filter(|entry| !entry.driver.is_finished())
            .map(|entry| entry.sender.clone())
    }

    fn prune_finished(&self) {
        let mut inner = self.lock();
        let finished: Vec<String> = inner
            .processes
            .iter()
            .filter(|(_, entry)| entry.driver.is_finished())
            .map(|(id, _)| id.clone())
            .collect();
        for id in finished {
            if let Some(entry) = inner.processes.remove(&id) {
                entry.driver.abort();
                entry.cleanup.abort();
            }
        }
    }

    fn live_count(&self, subject: &str) -> usize {
        self.lock()
            .processes
            .values()
            .filter(|entry| !entry.driver.is_finished())
            .filter(|entry| entry.subject == subject)
            .count()
    }

    fn insert_process(&self, id: &SessionId, entry: ProcessEntry) {
        self.lock().processes.insert(id.as_str().to_string(), entry);
    }

    fn touch(&self, id: &SessionId) {
        if let Some(entry) = self.lock().processes.get(id.as_str()) {
            entry.last_used.store(now_ms(), Ordering::SeqCst);
        }
    }

    fn remove_process(&self, id: &SessionId) {
        if let Some(entry) = self.lock().processes.remove(id.as_str()) {
            entry.driver.abort();
            entry.cleanup.abort();
        }
    }

    fn close_session(&self, id: &SessionId) {
        self.remove_process(id);
        let mut inner = self.lock();
        inner.active.remove(id.as_str());
        inner.events.remove(id.as_str());
    }
}

impl Drop for RelayRuntime {
    fn drop(&mut self) {
        let mut inner = self.lock();
        for (_, entry) in inner.processes.drain() {
            entry.driver.abort();
            entry.cleanup.abort();
        }
        inner.active.clear();
        inner.events.clear();
    }
}

fn now_ms() -> u64 {
    u64::try_from(chrono::Utc::now().timestamp_millis()).unwrap_or(0)
}

/// Pose la couche d'interception sur le routeur de conversations.
pub(crate) fn layer(router: Router<AppState>, state: RelayState) -> Router<AppState> {
    router.layer(axum::middleware::from_fn_with_state(
        state,
        relay_middleware,
    ))
}

#[derive(Debug)]
enum RelayRoute {
    Create,
    Message(String),
    Events(String),
    Cancel(String),
    Delete(String),
}

fn id_suffix<'a>(path: &'a str, suffix: &str) -> Option<&'a str> {
    let rest = path.strip_prefix("/api/v1/lymaille/conversations/")?;
    let id = rest.strip_suffix(suffix)?;
    (!id.is_empty() && !id.contains('/')).then_some(id)
}

fn classify(method: &Method, path: &str) -> Option<RelayRoute> {
    if method == Method::POST && path == "/api/v1/lymaille/conversations" {
        return Some(RelayRoute::Create);
    }
    if method == Method::POST
        && let Some(id) = id_suffix(path, "/messages")
    {
        return Some(RelayRoute::Message(id.to_string()));
    }
    if method == Method::GET
        && let Some(id) = id_suffix(path, "/events")
    {
        return Some(RelayRoute::Events(id.to_string()));
    }
    if method == Method::POST
        && let Some(id) = id_suffix(path, "/cancel")
    {
        return Some(RelayRoute::Cancel(id.to_string()));
    }
    if method == Method::DELETE
        && let Some(id) = path.strip_prefix("/api/v1/lymaille/conversations/")
        && !id.is_empty()
        && !id.contains('/')
    {
        return Some(RelayRoute::Delete(id.to_string()));
    }
    None
}

async fn session_link(
    state: &RelayState,
    principal: &AuthPrincipal,
    id: &SessionId,
) -> Result<Option<acp_sessions::Model>, RelayError> {
    acp_agents::session_of(&state.app.auth.db, &principal.subject, id.as_str())
        .await
        .map_err(RelayError::app)
}

async fn relay_middleware(
    State(state): State<RelayState>,
    request: Request,
    next: Next,
) -> axum::response::Response {
    let Some(route) = classify(request.method(), request.uri().path()) else {
        return next.run(request).await;
    };
    let (mut parts, body) = request.into_parts();
    let principal = match AuthPrincipal::from_request_parts(&mut parts, &state.app).await {
        Ok(principal) => principal,
        Err(error) => return error.into_response(),
    };
    match route {
        RelayRoute::Create => {
            let Ok(bytes) = to_bytes(body, MAX_CREATE_BODY).await else {
                return invalid_json().into_response();
            };
            let value: serde_json::Value = match serde_json::from_slice(&bytes) {
                Ok(value) => value,
                Err(_) => {
                    return next
                        .run(Request::from_parts(parts, Body::from(bytes)))
                        .await;
                }
            };
            let external = value
                .get("agent")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|agent| agent.starts_with("acp:"));
            if !external {
                return next
                    .run(Request::from_parts(parts, Body::from(bytes)))
                    .await;
            }
            create_external(&state, &principal, &value).await
        }
        RelayRoute::Message(id) => {
            let Some(session) = SessionId::new(id) else {
                return next.run(Request::from_parts(parts, body)).await;
            };
            let link = match session_link(&state, &principal, &session).await {
                Ok(Some(link)) => link,
                Ok(None) => return next.run(Request::from_parts(parts, body)).await,
                Err(error) => return error.into_response(),
            };
            message_external(&state, &principal, link, body).await
        }
        RelayRoute::Events(id) => {
            let Some(session) = SessionId::new(id) else {
                return next.run(Request::from_parts(parts, body)).await;
            };
            let link = match session_link(&state, &principal, &session).await {
                Ok(Some(link)) => link,
                Ok(None) => return next.run(Request::from_parts(parts, body)).await,
                Err(error) => return error.into_response(),
            };
            let _ = link;
            events_external(&state, &principal, &session).await
        }
        RelayRoute::Cancel(id) => {
            let Some(session) = SessionId::new(id) else {
                return next.run(Request::from_parts(parts, body)).await;
            };
            let link = match session_link(&state, &principal, &session).await {
                Ok(Some(link)) => link,
                Ok(None) => return next.run(Request::from_parts(parts, body)).await,
                Err(error) => return error.into_response(),
            };
            cancel_external(&state, &principal, link, &session).await
        }
        RelayRoute::Delete(id) => {
            let Some(session) = SessionId::new(id) else {
                return next.run(Request::from_parts(parts, body)).await;
            };
            let link = match session_link(&state, &principal, &session).await {
                Ok(Some(link)) => link,
                Ok(None) => return next.run(Request::from_parts(parts, body)).await,
                Err(error) => return error.into_response(),
            };
            let _ = link;
            if let Some(sender) = state.runtime.sender(&session) {
                let _ = sender.send(DriverCommand::Close);
            }
            state.runtime.close_session(&session);
            next.run(Request::from_parts(parts, body)).await
        }
    }
}

fn declaration_from_model(
    model: crate::db::entities::acp_agents::Model,
) -> Result<Declaration, RelayError> {
    let crate::db::entities::acp_agents::Model {
        id,
        subject: _,
        name,
        command,
        args,
        env,
        native_tools,
    } = model;
    let args = serde_json::from_value(args).map_err(|_| {
        RelayError::new(StatusCode::INTERNAL_SERVER_ERROR, "invalid ACP declaration")
    })?;
    let env = serde_json::from_value(env).map_err(|_| {
        RelayError::new(StatusCode::INTERNAL_SERVER_ERROR, "invalid ACP declaration")
    })?;
    Ok(Declaration {
        id,
        name,
        command,
        args,
        env,
        native_tools,
    })
}

async fn declaration_for(
    state: &RelayState,
    subject: &str,
    id: i32,
) -> Result<Declaration, RelayError> {
    let model = acp_agents::find(&state.app.auth.db, subject, id)
        .await
        .map_err(RelayError::app)?
        .ok_or_else(|| {
            RelayError::new(
                StatusCode::NOT_FOUND,
                "VNL-APP-ACP-011: declaration not found",
            )
        })?;
    declaration_from_model(model)
}

async fn create_external(
    state: &RelayState,
    principal: &AuthPrincipal,
    value: &serde_json::Value,
) -> axum::response::Response {
    let result = async {
        let agent = value
            .get("agent")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(invalid_json)?;
        let declaration_id = agent
            .strip_prefix("acp:")
            .and_then(|id| id.parse::<i32>().ok())
            .ok_or_else(not_found)?;
        let context = value
            .get("context")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(invalid_json)?;
        let declaration = declaration_for(state, &principal.subject, declaration_id).await?;
        let (owner, sandbox) = crate::sessions::parse_sandbox_id(context).ok_or_else(not_found)?;
        state
            .access
            .authorize(&state.app, principal, &owner, &sandbox)
            .await?;
        let effective =
            crate::api::agent_choices::effective(&state.app.auth.db, &principal.subject, context)
                .await
                .map_err(RelayError::app)?;
        let id = state
            .manager
            .open_external(&principal.subject, context, &effective.agent)
            .await
            .map_err(RelayError::lymaille)?;
        acp_agents::remember_session(
            &state.app.auth.db,
            &principal.subject,
            id.as_str(),
            declaration.id,
            &sandbox,
            context,
        )
        .await
        .map_err(RelayError::app)?;
        Ok::<_, RelayError>((id, declaration, context.to_string()))
    }
    .await;
    match result {
        Ok((id, declaration, context)) => (
            StatusCode::CREATED,
            Json(serde_json::json!({
                "id": id.as_str(),
                "kind": SessionKind::Work,
                "agent_id": format!("acp:{}", declaration.id),
                "context": context,
            })),
        )
            .into_response(),
        Err(error) => error.into_response(),
    }
}

struct ExternalContext {
    id: SessionId,
    subject: String,
    declaration: Declaration,
    owner: String,
    sandbox: String,
}

async fn external_context(
    state: &RelayState,
    link: &acp_sessions::Model,
) -> Result<ExternalContext, RelayError> {
    let id = SessionId::new(link.session_id.clone()).ok_or_else(not_found)?;
    let declaration = declaration_for(state, &link.subject, link.agent_id).await?;
    let (owner, sandbox) =
        crate::sessions::parse_sandbox_id(&link.context).ok_or_else(not_found)?;
    if sandbox != link.sandbox {
        return Err(not_found());
    }
    Ok(ExternalContext {
        id,
        subject: link.subject.clone(),
        declaration,
        owner,
        sandbox,
    })
}

fn forward_token(source: &PrincipalSource) -> Option<Zeroizing<String>> {
    match source {
        PrincipalSource::Bearer { jwt } => Some(Zeroizing::new(jwt.clone())),
        PrincipalSource::Session { .. }
        | PrincipalSource::ApiToken { .. }
        | PrincipalSource::Agent => None,
    }
}

async fn message_external(
    state: &RelayState,
    principal: &AuthPrincipal,
    link: acp_sessions::Model,
    body: Body,
) -> axum::response::Response {
    let external = match external_context(state, &link).await {
        Ok(external) => external,
        Err(error) => return error.into_response(),
    };
    let Ok(bytes) = to_bytes(body, MAX_MESSAGE_BODY).await else {
        return invalid_json().into_response();
    };
    let value: serde_json::Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(_) => return invalid_json().into_response(),
    };
    let Some(text) = value.get("text").and_then(serde_json::Value::as_str) else {
        return invalid_json().into_response();
    };
    if text.is_empty() || text.len() > MAX_TEXT_BYTES {
        return RelayError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "message text must be non-empty and at most 32 KiB",
        )
        .into_response();
    }
    let turn_guard = state.runtime.turn_lock.lock().await;
    if state.runtime.active_turn(&external.id).is_some() {
        return RelayError::new(StatusCode::CONFLICT, "turn active").into_response();
    }
    if let Err(error) = state
        .manager
        .external_record(
            &principal.subject,
            &external.id,
            &[ExternalEntry::User {
                content: text.to_string(),
            }],
        )
        .await
    {
        return RelayError::lymaille(error).into_response();
    }
    let active = state.runtime.begin_turn(&external.id, text);
    state.runtime.touch(&external.id);
    let prompt = Prompt {
        turn: active.number,
        text: text.to_string(),
        token: forward_token(&principal.source),
        cancel: CancelHandle::new(),
        cancel_flag: Arc::clone(&active.cancel_flag),
    };
    let context = driver_context(state, &external);
    if let Err(error) = ensure_process(state, principal, &external, prompt.clone()).await {
        let failure = if error.message.contains("VNL-APP-ACP-005") {
            AcpFailure::too_many_processes()
        } else if error.status == StatusCode::UNAUTHORIZED || error.status == StatusCode::FORBIDDEN
        {
            AcpFailure::authentication()
        } else {
            AcpFailure::process_dead("")
        };
        drop(turn_guard);
        finalize_turn(
            &context,
            Turn::new(prompt),
            SessionOutcome::Failed,
            Some(failure.message()),
        )
        .await;
        return StatusCode::ACCEPTED.into_response();
    }
    StatusCode::ACCEPTED.into_response()
}

async fn events_external(
    state: &RelayState,
    principal: &AuthPrincipal,
    id: &SessionId,
) -> axum::response::Response {
    // Le filtrage par `session_of` a déjà été fait dans la couche ; ce second contrôle
    // ne fait que relire le principal pour les chemins appelés directement par les tests.
    if state
        .manager
        .subscribe(&principal.subject, id)
        .await
        .is_err()
    {
        return not_found().into_response();
    }
    let (replay, receiver) = state.runtime.subscribe(id);
    Sse::new(event_stream(replay, receiver)).into_response()
}

async fn cancel_external(
    state: &RelayState,
    _principal: &AuthPrincipal,
    link: acp_sessions::Model,
    id: &SessionId,
) -> axum::response::Response {
    let external = match external_context(state, &link).await {
        Ok(external) => external,
        Err(error) => return error.into_response(),
    };
    let guard = state.runtime.turn_lock.lock().await;
    let Some(active) = state.runtime.request_cancel(id) else {
        return Json(serde_json::json!({"cancelled": false})).into_response();
    };
    let sent = state
        .runtime
        .sender(id)
        .is_some_and(|sender| sender.send(DriverCommand::Cancel).is_ok());
    if !sent {
        drop(guard);
        let context = driver_context(state, &external);
        // Sans pilote, aucun texte de réponse n'est disponible : on clôt quand même le tour.
        let prompt = Prompt {
            turn: active.number,
            text: active.text,
            token: None,
            cancel: CancelHandle::new(),
            cancel_flag: active.cancel_flag,
        };
        finalize_turn(&context, Turn::new(prompt), SessionOutcome::Cancelled, None).await;
    }
    Json(serde_json::json!({"cancelled": true})).into_response()
}

fn encode_event(event: &SessionEvent) -> SseEvent {
    let value = serde_json::to_value(event).unwrap_or_else(|_| serde_json::json!({}));
    let name = value
        .get("kind")
        .and_then(|kind| kind.get("type"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("error");
    SseEvent::default()
        .event(name)
        .json_data(value)
        .unwrap_or_else(|_| {
            SseEvent::default()
                .event("error")
                .data("{\"error\":\"serialization\"}")
        })
}

fn event_stream(
    replay: VecDeque<SessionEvent>,
    receiver: broadcast::Receiver<SessionEvent>,
) -> impl Stream<Item = Result<SseEvent, Infallible>> {
    futures::stream::unfold(
        (replay, receiver, false),
        |(mut replay, mut receiver, _keepalive)| async move {
            if let Some(event) = replay.pop_front() {
                return Some((Ok(encode_event(&event)), (replay, receiver, false)));
            }
            match tokio::time::timeout(KEEPALIVE, receiver.recv()).await {
                Ok(Ok(event)) => Some((Ok(encode_event(&event)), (replay, receiver, false))),
                Ok(Err(broadcast::error::RecvError::Lagged(_))) => Some((
                    Ok(SseEvent::default()
                        .event("lagged")
                        .json_data(serde_json::json!({"missed": 1}))
                        .unwrap_or_default()),
                    (replay, receiver, false),
                )),
                Ok(Err(broadcast::error::RecvError::Closed)) => None,
                Err(_) => Some((
                    Ok(SseEvent::default().comment("keepalive")),
                    (replay, receiver, true),
                )),
            }
        },
    )
}

struct DriverContext {
    manager: SessionManager,
    runtime: Weak<RelayRuntime>,
    subject: String,
    id: SessionId,
    declaration: Declaration,
}

fn driver_context(state: &RelayState, external: &ExternalContext) -> DriverContext {
    DriverContext {
        manager: state.manager.clone(),
        runtime: Arc::downgrade(&state.runtime),
        subject: external.subject.clone(),
        id: external.id.clone(),
        declaration: external.declaration.clone(),
    }
}

struct Turn {
    prompt: Prompt,
    /// Identifiant de la requête `session/prompt` envoyée, une fois partielle.
    request_id: Option<String>,
    response: String,
    seen_calls: HashSet<String>,
    pad_summaries: Vec<PadSummary>,
}

impl Turn {
    fn new(prompt: Prompt) -> Self {
        Self {
            prompt,
            request_id: None,
            response: String::new(),
            seen_calls: HashSet::new(),
            pad_summaries: Vec::new(),
        }
    }
}

#[derive(Clone)]
struct PadSummary {
    script: String,
    result: String,
    is_error: bool,
}

async fn finalize_turn(
    context: &DriverContext,
    mut turn: Turn,
    mut outcome: SessionOutcome,
    mut code: Option<String>,
) {
    let Some(runtime) = context.runtime.upgrade() else {
        return;
    };
    let _guard = runtime.turn_lock.lock().await;
    if !runtime.active_matches(&context.id, turn.prompt.turn) {
        return;
    }
    if turn.prompt.cancel_flag.load(Ordering::SeqCst) {
        outcome = SessionOutcome::Cancelled;
        code = None;
    }
    for summary in turn.pad_summaries.drain(..) {
        publish_script(&runtime, context, turn.prompt.turn, &summary);
    }
    let entries = [ExternalEntry::Assistant {
        content: turn.response.clone(),
    }];
    if context
        .manager
        .external_record(&context.subject, &context.id, &entries)
        .await
        .is_err()
    {
        tracing::warn!("external relay: assistant transcription refused");
    }
    runtime.publish(
        &context.id,
        SessionEventKind::TurnEnded {
            turn: turn.prompt.turn,
            outcome,
            response: turn.response,
            code,
        },
    );
    runtime.clear_active(&context.id, turn.prompt.turn);
    runtime.touch(&context.id);
}

fn publish_script(
    runtime: &RelayRuntime,
    context: &DriverContext,
    turn: u64,
    summary: &PadSummary,
) {
    let _ = turn;
    runtime.publish(
        &context.id,
        SessionEventKind::Script {
            agent: context.declaration.name.clone(),
            script: summary.script.clone(),
            script_truncated: false,
            duration_ms: 0,
            result: summary.result.clone(),
            truncated: false,
            error: summary.is_error.then(|| summary.result.clone()),
            inspection: false,
        },
    );
}

async fn ensure_process(
    state: &RelayState,
    principal: &AuthPrincipal,
    external: &ExternalContext,
    first: Prompt,
) -> Result<(), RelayError> {
    let _start_guard = state.runtime.start_lock.lock().await;
    state.runtime.prune_finished();
    if let Some(sender) = state.runtime.sender(&external.id) {
        sender
            .send(DriverCommand::Prompt(first))
            .map_err(|_| RelayError::new(StatusCode::BAD_GATEWAY, "ACP process unavailable"))?;
        state.runtime.touch(&external.id);
        return Ok(());
    }
    if state.runtime.live_count(&principal.subject) >= MAX_PROCESSES_PER_USER {
        return Err(RelayError::new(
            StatusCode::CONFLICT,
            AcpFailure::too_many_processes().message(),
        ));
    }
    state
        .access
        .authorize(&state.app, principal, &external.owner, &external.sandbox)
        .await?;
    let connection = state
        .access
        .connect(
            &state.app,
            principal,
            &external.owner,
            &external.sandbox,
            &external.declaration,
        )
        .await?;
    let (sender, receiver) = mpsc::unbounded_channel();
    let context = driver_context(state, external);
    let driver = tokio::spawn(run_driver(
        context,
        connection,
        receiver,
        DriverCommand::Prompt(first),
    ));
    let last_used = Arc::new(AtomicU64::new(now_ms()));
    let cleanup = spawn_cleanup(
        Arc::downgrade(&state.runtime),
        external.id.clone(),
        Arc::clone(&last_used),
    );
    state.runtime.insert_process(
        &external.id,
        ProcessEntry {
            subject: principal.subject.clone(),
            sender,
            driver,
            cleanup,
            last_used,
        },
    );
    Ok(())
}

fn spawn_cleanup(
    runtime: Weak<RelayRuntime>,
    id: SessionId,
    last_used: Arc<AtomicU64>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let idle_limit = u64::try_from(IDLE_CLOSE.as_millis()).unwrap_or(u64::MAX);
        let mut delay = IDLE_CLOSE;
        loop {
            tokio::time::sleep(delay).await;
            let Some(runtime) = runtime.upgrade() else {
                return;
            };
            let remaining = {
                let mut inner = runtime.lock();
                let key = id.as_str();
                if !inner.processes.contains_key(key) {
                    return;
                }
                if inner.active.contains_key(key) {
                    delay = IDLE_CLOSE;
                    continue;
                }
                let elapsed = now_ms().saturating_sub(last_used.load(Ordering::SeqCst));
                if elapsed >= idle_limit {
                    if let Some(entry) = inner.processes.remove(key) {
                        entry.driver.abort();
                    }
                    return;
                }
                idle_limit.saturating_sub(elapsed)
            };
            delay = Duration::from_millis(remaining);
        }
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Spawn,
    Initialize,
    SessionNew,
    Ready,
}

struct McpCommand {
    command: String,
    args: Vec<String>,
}

struct PadCall {
    task: JoinHandle<()>,
    line: String,
}

struct PadResult {
    line: String,
    script: String,
    turn: Option<u64>,
    result: Result<(String, bool), ()>,
}

struct DriverState {
    context: DriverContext,
    client: super::protocol::AcpClient,
    outgoing: mpsc::UnboundedSender<serde_json::Value>,
    current: Option<Turn>,
    pending: Option<Prompt>,
    stage: Stage,
    /// Répertoire de travail annoncé par le message `started` de la sandbox.
    cwd: String,
    /// Identifiants de `session/prompt` annulés, dont la réponse tardive est ignorée.
    stale_prompt_ids: HashSet<String>,
    mcp_command: Option<McpCommand>,
    initialize_id: Option<String>,
    pad_definition: Option<serde_json::Value>,
    pad_call: Option<PadCall>,
    pad_results: mpsc::UnboundedReceiver<PadResult>,
    pad_result_sender: mpsc::UnboundedSender<PadResult>,
}

impl DriverState {
    fn new(context: DriverContext, outgoing: mpsc::UnboundedSender<serde_json::Value>) -> Self {
        let (pad_result_sender, pad_results) = mpsc::unbounded_channel();
        let native_tools = context.declaration.native_tools;
        Self {
            context,
            client: super::protocol::AcpClient::new(native_tools),
            outgoing,
            current: None,
            pending: None,
            stage: Stage::Spawn,
            cwd: String::new(),
            stale_prompt_ids: HashSet::new(),
            mcp_command: None,
            initialize_id: None,
            pad_definition: None,
            pad_call: None,
            pad_results,
            pad_result_sender,
        }
    }

    fn send_acp(&self, line: &str) {
        let _ = self
            .outgoing
            .send(serde_json::json!({"type":"acp","line":line}));
    }

    fn send_mcp(&self, line: &str) {
        let _ = self
            .outgoing
            .send(serde_json::json!({"type":"mcp","line":line}));
    }

    fn send_mcp_error(&self, line: &str) {
        let id = serde_json::from_str::<serde_json::Value>(line)
            .ok()
            .and_then(|value| value.get("id").cloned())
            .unwrap_or(serde_json::Value::Null);
        let response = serde_json::json!({
            "jsonrpc":"2.0",
            "id":id,
            "error":{"code":-32603,"message":"pad unavailable"}
        })
        .to_string();
        self.send_mcp(&response);
    }

    fn start_prompt(&mut self, prompt: Prompt) {
        if self.current.is_some() {
            self.pending = Some(prompt);
            return;
        }
        let Some(session_id) = self.client.session_id().map(str::to_owned) else {
            self.pending = Some(prompt);
            return;
        };
        let line = self.client.prompt(&session_id, &prompt.text);
        let request_id = serde_json::from_str::<serde_json::Value>(&line)
            .ok()
            .and_then(|value| value.get("id").map(ToString::to_string));
        let mut turn = Turn::new(prompt);
        turn.request_id = request_id;
        self.current = Some(turn);
        self.send_acp(&line);
    }

    fn flush_pending(&mut self) {
        if self.stage == Stage::Ready
            && self.current.is_none()
            && let Some(prompt) = self.pending.take()
        {
            self.start_prompt(prompt);
        }
    }

    async fn fail(&mut self, failure: AcpFailure) {
        if let Some(call) = self.pad_call.take() {
            call.task.abort();
        }
        let code = Some(failure.message());
        if let Some(turn) = self.current.take() {
            finalize_turn(&self.context, turn, SessionOutcome::Failed, code).await;
        } else if let Some(prompt) = self.pending.take() {
            finalize_turn(
                &self.context,
                Turn::new(prompt),
                SessionOutcome::Failed,
                code,
            )
            .await;
        }
    }

    async fn cancel_active(&mut self) {
        if let Some(turn) = self.current.as_mut() {
            turn.prompt.cancel_flag.store(true, Ordering::SeqCst);
            turn.prompt.cancel.cancel();
        }
        if let Some(prompt) = self.pending.as_mut() {
            prompt.cancel_flag.store(true, Ordering::SeqCst);
            prompt.cancel.cancel();
        }
        if let Some(session_id) = self.client.session_id().map(str::to_owned) {
            self.send_acp(&super::protocol::AcpClient::cancel(&session_id));
        }
        if let Some(call) = self.pad_call.take() {
            call.task.abort();
        }
        if let Some(turn) = self.current.take() {
            // relay.sdd : la réponse tardive à un `session/prompt` annulé est
            // reconnue par son identifiant et ignorée.
            if let Some(request_id) = turn.request_id.clone() {
                self.stale_prompt_ids.insert(request_id);
            }
            finalize_turn(&self.context, turn, SessionOutcome::Cancelled, None).await;
        } else if let Some(prompt) = self.pending.take() {
            finalize_turn(
                &self.context,
                Turn::new(prompt),
                SessionOutcome::Cancelled,
                None,
            )
            .await;
        }
    }

    async fn handle_command(&mut self, command: DriverCommand) -> bool {
        match command {
            DriverCommand::Prompt(prompt) => {
                if self.stage == Stage::Ready && self.current.is_none() {
                    self.start_prompt(prompt);
                } else {
                    self.pending = Some(prompt);
                }
            }
            DriverCommand::Cancel => self.cancel_active().await,
            DriverCommand::Close => {
                self.cancel_active().await;
                return false;
            }
        }
        true
    }

    async fn handle_tool_call(
        &mut self,
        call_id: String,
        name: String,
        arguments: serde_json::Value,
        result: String,
        is_error: bool,
    ) {
        let Some(turn) = self.current.as_mut() else {
            return;
        };
        if !turn.seen_calls.insert(call_id.clone()) {
            return;
        }
        let mut script = if name.ends_with("rhai_pad") {
            if turn.pad_summaries.is_empty() {
                Some(PadSummary {
                    script: arguments
                        .get("script")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    result: result.clone(),
                    is_error,
                })
            } else {
                Some(turn.pad_summaries.remove(0))
            }
        } else {
            None
        };
        let entry = ExternalEntry::ToolCall {
            call_id: call_id.clone(),
            name: name.clone(),
            arguments,
            result: result.clone(),
            is_error,
        };
        if self
            .context
            .manager
            .external_record(&self.context.subject, &self.context.id, &[entry])
            .await
            .is_err()
        {
            tracing::warn!("external relay: tool transcription refused");
        }
        if let Some(runtime) = self.context.runtime.upgrade() {
            runtime.publish(
                &self.context.id,
                SessionEventKind::ToolCallSummary {
                    turn: turn.prompt.turn,
                    tool: name,
                    call_id,
                    has_result: true,
                },
            );
            if let Some(summary) = script.take() {
                publish_script(&runtime, &self.context, turn.prompt.turn, &summary);
            }
        }
    }

    async fn handle_effects(&mut self, effects: Vec<super::protocol::AcpEffect>) -> bool {
        use super::protocol::AcpEffect;
        for effect in effects {
            match effect {
                AcpEffect::Send(line) => self.send_acp(&line),
                AcpEffect::Text(text) => {
                    if let (Some(turn), Some(runtime)) =
                        (self.current.as_mut(), self.context.runtime.upgrade())
                    {
                        turn.response.push_str(&text);
                        runtime.publish(
                            &self.context.id,
                            SessionEventKind::TextDelta {
                                turn: turn.prompt.turn,
                                text,
                            },
                        );
                    }
                }
                AcpEffect::ToolCall {
                    call_id,
                    name,
                    arguments,
                    result,
                    is_error,
                } => {
                    self.handle_tool_call(call_id, name, arguments, result, is_error)
                        .await;
                }
                AcpEffect::TurnEnded { cancelled, error } => {
                    let failed = error.is_some();
                    let outcome = if cancelled
                        || self
                            .current
                            .as_ref()
                            .is_some_and(|turn| turn.prompt.cancel_flag.load(Ordering::SeqCst))
                    {
                        SessionOutcome::Cancelled
                    } else if failed {
                        SessionOutcome::Failed
                    } else {
                        SessionOutcome::Valid
                    };
                    let code = if outcome == SessionOutcome::Failed {
                        let error = error.unwrap_or_default();
                        // relay.sdd : une erreur -32000 à `session/prompt` est une erreur
                        // d'authentification (VNL-APP-ACP-004), pas un processus mort.
                        let failure = if error == "-32000" || error == "VNL-APP-ACP-004" {
                            AcpFailure::authentication()
                        } else {
                            AcpFailure::process_dead(&error)
                        };
                        Some(failure.message())
                    } else {
                        None
                    };
                    if let Some(turn) = self.current.take() {
                        finalize_turn(&self.context, turn, outcome, code).await;
                    }
                }
                AcpEffect::RunPad { .. } => {}
                AcpEffect::Error(code) => {
                    self.fail(AcpFailure::from_acp(&code)).await;
                    return false;
                }
            }
        }
        true
    }

    async fn handle_acp_line(&mut self, line: String) -> bool {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&line) else {
            self.fail(AcpFailure::process_dead("")).await;
            return false;
        };
        // relay.sdd : la réponse tardive à un `session/prompt` annulé est reconnue
        // par son identifiant et ignorée ; elle ne clôt jamais le tour suivant.
        let stale_id = (value.get("result").is_some() || value.get("error").is_some())
            .then(|| value.get("id").map(ToString::to_string))
            .flatten()
            .filter(|id| self.stale_prompt_ids.contains(id));
        if let Some(stale_id) = stale_id {
            self.stale_prompt_ids.remove(&stale_id);
            return true;
        }
        let initialize_response = self.stage == Stage::Initialize
            && value.get("id").map(ToString::to_string) == self.initialize_id;
        let effects = self.client.handle_line(&line);
        if !self.handle_effects(effects).await {
            return false;
        }
        if initialize_response && self.stage == Stage::Initialize {
            let Some(mcp) = self.mcp_command.take() else {
                self.fail(AcpFailure::process_dead("")).await;
                return false;
            };
            // relay.sdd : `session/new` reçoit pour répertoire le `cwd` de `started`.
            let request = self.client.session_new(&self.cwd, &mcp.command, &mcp.args);
            self.initialize_id = None;
            self.stage = Stage::SessionNew;
            self.send_acp(&request);
        }
        if self.stage == Stage::SessionNew && self.client.session_id().is_some() {
            self.stage = Stage::Ready;
            self.flush_pending();
        }
        true
    }

    fn start_pad(&mut self, line: String, script: &str) {
        if self.pad_call.is_some() {
            self.send_mcp_error(&line);
            return;
        }
        let turn = self.current.as_ref().map(|turn| turn.prompt.turn);
        let token = self
            .current
            .as_ref()
            .and_then(|turn| turn.prompt.token.clone());
        let cancel = self
            .current
            .as_ref()
            .map(|turn| turn.prompt.cancel.clone())
            .unwrap_or_default();
        let manager = self.context.manager.clone();
        let subject = self.context.subject.clone();
        let id = self.context.id.clone();
        let result_sender = self.pad_result_sender.clone();
        let task_line = line.clone();
        let task_script = script.to_string();
        let task = tokio::spawn(async move {
            let result = manager
                .external_run_pad(&subject, &id, token, &task_script, &cancel)
                .await
                .map_err(|_| ());
            let _ = result_sender.send(PadResult {
                line: task_line,
                script: task_script.clone(),
                turn,
                result,
            });
        });
        self.pad_call = Some(PadCall { task, line });
    }

    async fn handle_mcp_line(&mut self, line: String) {
        let method = serde_json::from_str::<serde_json::Value>(&line)
            .ok()
            .and_then(|value| {
                value
                    .get("method")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
            });
        if method.as_deref() == Some("tools/list") && self.pad_definition.is_none() {
            if let Ok(pad) = self
                .context
                .manager
                .external_pad(&self.context.subject, &self.context.id)
                .await
            {
                self.pad_definition = Some(pad);
            } else {
                self.send_mcp_error(&line);
                return;
            }
        }
        let pad = self
            .pad_definition
            .clone()
            .unwrap_or(serde_json::Value::Null);
        let effects = super::protocol::mcp_answer(&line, &pad, None);
        for effect in effects {
            match effect {
                super::protocol::AcpEffect::Send(response) => self.send_mcp(&response),
                super::protocol::AcpEffect::RunPad { script } => {
                    self.start_pad(line.clone(), &script);
                }
                super::protocol::AcpEffect::Error(_) => self.send_mcp_error(&line),
                _ => {}
            }
        }
    }

    fn complete_pad(&mut self, result: PadResult) {
        let Some(call) = self.pad_call.take() else {
            return;
        };
        if call.line != result.line {
            return;
        }
        let (text, is_error) = match result.result {
            Ok((text, is_error)) => (text, is_error),
            Err(()) => ("pad refused".to_string(), true),
        };
        if let Some(turn) = self.current.as_mut()
            && self.context.runtime.upgrade().is_some()
            && result.turn == Some(turn.prompt.turn)
        {
            turn.pad_summaries.push(PadSummary {
                script: result.script,
                result: text.clone(),
                is_error,
            });
        }
        let execution = if is_error { Err(text) } else { Ok(text) };
        let pad = self
            .pad_definition
            .clone()
            .unwrap_or(serde_json::Value::Null);
        let effects = super::protocol::mcp_answer(&result.line, &pad, Some(execution));
        for effect in effects {
            match effect {
                super::protocol::AcpEffect::Send(response) => self.send_mcp(&response),
                super::protocol::AcpEffect::Error(_) => self.send_mcp_error(&result.line),
                _ => {}
            }
        }
    }

    async fn handle_server(&mut self, value: serde_json::Value) -> bool {
        match value.get("type").and_then(serde_json::Value::as_str) {
            Some("started") => {
                // relay.sdd : le répertoire de `session/new` vient de `started.cwd`.
                self.cwd = value
                    .pointer("/cwd")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let command = value
                    .pointer("/mcp/command")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned);
                let args: Vec<String> = value
                    .pointer("/mcp/args")
                    .and_then(serde_json::Value::as_array)
                    .map(|args| {
                        args.iter()
                            .filter_map(serde_json::Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                let Some(command) = command else {
                    self.fail(AcpFailure::process_dead("")).await;
                    return false;
                };
                self.mcp_command = Some(McpCommand { command, args });
                let request = self.client.initialize();
                self.initialize_id = serde_json::from_str::<serde_json::Value>(&request)
                    .ok()
                    .and_then(|value| value.get("id").map(ToString::to_string));
                self.stage = Stage::Initialize;
                self.send_acp(&request);
                true
            }
            Some("acp") => {
                let Some(line) = value.get("line").and_then(serde_json::Value::as_str) else {
                    self.fail(AcpFailure::process_dead("")).await;
                    return false;
                };
                self.handle_acp_line(line.to_string()).await
            }
            Some("mcp") => {
                let Some(line) = value.get("line").and_then(serde_json::Value::as_str) else {
                    self.fail(AcpFailure::process_dead("")).await;
                    return false;
                };
                self.handle_mcp_line(line.to_string()).await;
                true
            }
            Some("error") => {
                let code = value
                    .get("code")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default();
                self.fail(AcpFailure::from_sandbox(code, None)).await;
                false
            }
            Some("exit") => {
                let stderr = value
                    .get("stderr")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                self.fail(AcpFailure::process_dead(&stderr)).await;
                false
            }
            _ => true,
        }
    }

    async fn run<I>(
        &mut self,
        mut incoming: I,
        commands: &mut mpsc::UnboundedReceiver<DriverCommand>,
    ) where
        I: Stream<Item = Result<WsMessage, tokio_tungstenite::tungstenite::Error>> + Unpin,
    {
        loop {
            tokio::select! {
                biased;
                command = commands.recv() => {
                    match command {
                        Some(command) => {
                            if !self.handle_command(command).await {
                                return;
                            }
                        }
                        None => return,
                    }
                }
                result = self.pad_results.recv() => {
                    match result {
                        Some(result) => self.complete_pad(result),
                        None => return,
                    }
                }
                message = incoming.next() => {
                    let Some(Ok(message)) = message else {
                        self.fail(AcpFailure::process_dead("")).await;
                        return;
                    };
                    match message {
                        WsMessage::Text(text) => {
                            let Ok(value) = serde_json::from_str::<serde_json::Value>(text.as_str()) else {
                                self.fail(AcpFailure::process_dead("")).await;
                                return;
                            };
                            if !self.handle_server(value).await {
                                return;
                            }
                        }
                        WsMessage::Close(_) => {
                            self.fail(AcpFailure::process_dead("")).await;
                            return;
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

fn connection_failure(error: tokio_tungstenite::tungstenite::Error) -> AcpFailure {
    match error {
        tokio_tungstenite::tungstenite::Error::Http(response)
            if response.status() == StatusCode::UNAUTHORIZED
                || response.status() == StatusCode::FORBIDDEN =>
        {
            AcpFailure::authentication()
        }
        _ => AcpFailure::process_dead(""),
    }
}

async fn run_driver(
    context: DriverContext,
    connection: SandboxConnection,
    mut commands: mpsc::UnboundedReceiver<DriverCommand>,
    first: DriverCommand,
) {
    let first = match first {
        DriverCommand::Prompt(prompt) => Some(prompt),
        DriverCommand::Cancel | DriverCommand::Close => None,
    };
    let mut request = match connection.url.as_str().into_client_request() {
        Ok(request) => request,
        Err(error) => {
            if let Some(prompt) = first {
                finalize_turn(
                    &context,
                    Turn::new(prompt),
                    SessionOutcome::Failed,
                    Some(connection_failure(error).message()),
                )
                .await;
            }
            return;
        }
    };
    let Ok(authorization) = HeaderValue::from_str(&format!("Bearer {}", connection.token.as_str()))
    else {
        if let Some(prompt) = first {
            finalize_turn(
                &context,
                Turn::new(prompt),
                SessionOutcome::Failed,
                Some(AcpFailure::process_dead("").message()),
            )
            .await;
        }
        return;
    };
    request.headers_mut().insert(AUTHORIZATION, authorization);
    let (socket, _) = match tokio_tungstenite::connect_async(request).await {
        Ok(connection) => connection,
        Err(error) => {
            if let Some(prompt) = first {
                finalize_turn(
                    &context,
                    Turn::new(prompt),
                    SessionOutcome::Failed,
                    Some(connection_failure(error).message()),
                )
                .await;
            }
            return;
        }
    };
    let (mut sink, incoming) = socket.split();
    let (outgoing, mut outbound) = mpsc::unbounded_channel::<serde_json::Value>();
    let writer = tokio::spawn(async move {
        while let Some(value) = outbound.recv().await {
            if sink
                .send(WsMessage::Text(value.to_string().into()))
                .await
                .is_err()
            {
                break;
            }
        }
    });
    let spawn = serde_json::json!({
        "type":"spawn",
        "command":context.declaration.command.clone(),
        "args":context.declaration.args.clone(),
        "env":context.declaration.env.clone(),
    });
    if outgoing.send(spawn).is_err() {
        writer.abort();
        return;
    }
    let mut state = DriverState::new(context, outgoing);
    state.pending = first;
    state.run(incoming, &mut commands).await;
    writer.abort();
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use async_trait::async_trait;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use axum::response::Response;
    use lymaille::{ModelProfile, ProfileStore as _, Provider, ProviderLevel, ProviderStore as _};
    use miryad_core::auth::AuthPrincipal;
    use miryad_core::lymaille::LymailleStores;
    use miryad_core::lymaille::conversations_router;
    use miryad_core::lymaille::host::{HostError, LymailleHost};
    use miryad_core::lymaille::identity::CallerPrincipal;
    use miryad_core::users::{ADMIN_GROUP_NAME, resolve_user, sync_group_memberships};
    use sea_orm::{ActiveModelTrait as _, ActiveValue::NotSet, EntityTrait as _, Set};
    use tokio::net::TcpListener;
    use tokio_tungstenite::tungstenite::Message;
    use tower::ServiceExt as _;

    use super::*;
    use crate::db::entities::{acp_agents, owner_links, projects, sandboxes};
    use crate::sessions::catalog::{G_HOME, ensure_catalog};
    use crate::sessions::lymaille_session_manager;

    const CONTEXT: &str = "H_sandbox_ana_web";
    const APP_NS: &str = "vnl-app";
    const FAKE_CWD: &str = "/home/x/workspace";

    struct FakeHost;

    #[async_trait]
    impl LymailleHost for FakeHost {
        async fn resolve_context(
            &self,
            id: &str,
            _caller: &CallerPrincipal,
        ) -> Result<Option<lymaille::ToolsetContext>, HostError> {
            let context = fake_context(id);
            Ok(Some(context))
        }

        async fn default_profile(&self) -> Result<Option<String>, HostError> {
            Ok(Some("test-profile".to_string()))
        }
    }

    fn fake_context(id: &str) -> lymaille::ToolsetContext {
        lymaille::ToolsetContext::new(id.to_string(), lymaille::ContextLevel::Shared)
            .and_then(|context| context.with_role("sandbox".to_string(), id.to_string()))
            .and_then(|context| context.with_toolset("G_resources".to_string()))
            .expect("contexte de test valide")
    }

    struct FakeAccess {
        url: String,
        auth_error: bool,
    }

    #[async_trait]
    impl SandboxAccess for FakeAccess {
        async fn authorize(
            &self,
            _app: &AppState,
            _principal: &AuthPrincipal,
            _owner: &str,
            _sandbox: &str,
        ) -> Result<(), RelayError> {
            Ok(())
        }

        async fn connect(
            &self,
            _app: &AppState,
            _principal: &AuthPrincipal,
            _owner: &str,
            _sandbox: &str,
            _declaration: &Declaration,
        ) -> Result<SandboxConnection, RelayError> {
            if self.auth_error {
                return Err(RelayError::new(
                    StatusCode::UNAUTHORIZED,
                    "authentication refused",
                ));
            }
            Ok(SandboxConnection {
                url: self.url.clone(),
                token: Zeroizing::new("owner-test-token".to_string()),
            })
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Mode {
        Normal,
        Pad,
        Slow,
        NotFound,
        Silent,
        Auth,
        PromptAuth,
        LateCancel,
        DeadStderr,
    }

    struct FakeSandbox {
        url: String,
        first_fragment: Arc<AtomicBool>,
        prompt_seen: Arc<AtomicBool>,
        session_new_cwd: Arc<Mutex<Option<String>>>,
        _task: tokio::task::JoinHandle<()>,
    }

    impl FakeSandbox {
        async fn start(mode: Mode) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("listener local");
            let address = listener.local_addr().expect("adresse locale");
            let first_fragment = Arc::new(AtomicBool::new(false));
            let prompt_seen = Arc::new(AtomicBool::new(false));
            let session_new_cwd = Arc::new(Mutex::new(None));
            let first = Arc::clone(&first_fragment);
            let prompt = Arc::clone(&prompt_seen);
            let cwd = Arc::clone(&session_new_cwd);
            let task = tokio::spawn(async move {
                loop {
                    let Ok((stream, _)) = listener.accept().await else {
                        break;
                    };
                    let first = Arc::clone(&first);
                    let prompt = Arc::clone(&prompt);
                    let cwd = Arc::clone(&cwd);
                    tokio::spawn(async move {
                        serve(mode, stream, first, prompt, cwd).await;
                    });
                }
            });
            Self {
                url: format!("ws://{address}/acp"),
                first_fragment,
                prompt_seen,
                session_new_cwd,
                _task: task,
            }
        }
    }

    #[allow(clippy::too_many_lines)] // relay.sdd : la fausse sandbox unique sert tous les Scenarios.
    async fn serve(
        mode: Mode,
        stream: tokio::net::TcpStream,
        first_fragment: Arc<AtomicBool>,
        prompt_seen: Arc<AtomicBool>,
        session_new_cwd: Arc<Mutex<Option<String>>>,
    ) {
        let mut socket = tokio_tungstenite::accept_async(stream)
            .await
            .expect("poignée de main WebSocket");
        let spawn = receive(&mut socket).await;
        assert_eq!(spawn["type"], "spawn");
        if mode == Mode::NotFound {
            send(
                &mut socket,
                serde_json::json!({"type":"error","code":"VNL-SBX-ACP-002","message":"command not found"}),
            )
            .await;
            let _ = socket.close(None).await;
            return;
        }
        send(
            &mut socket,
            serde_json::json!({"type":"started","cwd":FAKE_CWD,"mcp":{"command":"vanyline-maint","args":["mcp-bridge","/tmp/fake-acp.sock"]}}),
        )
        .await;
        let mut pad_waiting = false;
        let mut prompt_count = 0_u32;
        let mut first_prompt: Option<serde_json::Value> = None;
        loop {
            let message = receive(&mut socket).await;
            match message["type"].as_str() {
                Some("acp") => {
                    let line: serde_json::Value =
                        serde_json::from_str(message["line"].as_str().expect("ligne ACP"))
                            .expect("JSON-RPC ACP");
                    match line["method"].as_str() {
                        Some("initialize") => {
                            send_acp(
                                &mut socket,
                                serde_json::json!({"jsonrpc":"2.0","id":line["id"],"result":{}}),
                            )
                            .await;
                        }
                        Some("session/new") => {
                            *session_new_cwd.lock().expect("capture lisible") =
                                line["params"]["cwd"].as_str().map(str::to_string);
                            send_acp(
                                &mut socket,
                                serde_json::json!({"jsonrpc":"2.0","id":line["id"],"result":{"sessionId":"acp-session"}}),
                            )
                            .await;
                        }
                        Some("session/prompt") => {
                            prompt_seen.store(true, Ordering::SeqCst);
                            match mode {
                                Mode::Normal => {
                                    send_fragment(&mut socket, "Bonjour ").await;
                                    send_tool_call(&mut socket).await;
                                    send_end(&mut socket, &line).await;
                                }
                                Mode::Pad => {
                                    pad_waiting = true;
                                    send(
                                        &mut socket,
                                        serde_json::json!({"type":"mcp","line":serde_json::json!({"jsonrpc":"2.0","id":99,"method":"tools/call","params":{"name":"rhai_pad","arguments":{"script":"1 + 1"}}}).to_string()}),
                                    )
                                    .await;
                                }
                                Mode::Slow => {
                                    send_fragment(&mut socket, "premier").await;
                                    first_fragment.store(true, Ordering::SeqCst);
                                    tokio::time::sleep(Duration::from_millis(400)).await;
                                    send_fragment(&mut socket, " second").await;
                                    send_end(&mut socket, &line).await;
                                }
                                Mode::PromptAuth => {
                                    send_acp(
                                        &mut socket,
                                        serde_json::json!({"jsonrpc":"2.0","id":line["id"],"error":{"code":-32000,"message":"authentication required"}}),
                                    )
                                    .await;
                                }
                                Mode::LateCancel => {
                                    prompt_count = prompt_count.saturating_add(1);
                                    if prompt_count == 1 {
                                        first_prompt = Some(line.clone());
                                        prompt_seen.store(true, Ordering::SeqCst);
                                    } else if let Some(first) = first_prompt.take() {
                                        // annulation tardive : l'agent répond `cancelled`
                                        // au premier prompt, après l'envoi du message suivant.
                                        send_acp(
                                            &mut socket,
                                            serde_json::json!({"jsonrpc":"2.0","id":first["id"],"result":{"stopReason":"cancelled"}}),
                                        )
                                        .await;
                                        send_fragment(&mut socket, "deuxième").await;
                                        send_end(&mut socket, &line).await;
                                    }
                                }
                                Mode::DeadStderr => {
                                    let stderr = format!("{}TAIL-MARKER", "a".repeat(2_000));
                                    send(
                                        &mut socket,
                                        serde_json::json!({"type":"exit","code":3,"stderr":stderr}),
                                    )
                                    .await;
                                    let _ = socket.close(None).await;
                                    return;
                                }
                                Mode::Silent | Mode::NotFound | Mode::Auth => {}
                            }
                        }
                        _ => {}
                    }
                }
                Some("mcp") if pad_waiting => {
                    pad_waiting = false;
                    send_tool_call(&mut socket).await;
                    let prompt =
                        serde_json::json!({"jsonrpc":"2.0","id":3,"method":"session/prompt"});
                    send_end(&mut socket, &prompt).await;
                }
                _ => {}
            }
        }
    }

    async fn receive(
        socket: &mut tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>,
    ) -> serde_json::Value {
        loop {
            let message = socket.next().await.expect("message WebSocket");
            let message = message.expect("WebSocket lisible");
            if let Message::Text(text) = message {
                return serde_json::from_str(text.as_str()).expect("message JSON");
            }
        }
    }

    async fn send(
        socket: &mut tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>,
        value: serde_json::Value,
    ) {
        socket
            .send(Message::Text(value.to_string().into()))
            .await
            .expect("envoi WebSocket");
    }

    async fn send_acp(
        socket: &mut tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>,
        line: serde_json::Value,
    ) {
        send(
            socket,
            serde_json::json!({"type":"acp","line":line.to_string()}),
        )
        .await;
    }

    async fn send_fragment(
        socket: &mut tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>,
        text: &str,
    ) {
        send(
            socket,
            serde_json::json!({"type":"acp","line":serde_json::json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"acp-session","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}}}}).to_string()}),
        )
        .await;
    }

    async fn send_tool_call(
        socket: &mut tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>,
    ) {
        send(
            socket,
            serde_json::json!({"type":"acp","line":serde_json::json!({"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"tool_call","toolCallId":"call-1","name":"mcp__vanyline__rhai_pad","rawInput":{"script":"1 + 1"}}}}).to_string()}),
        )
        .await;
        send(
            socket,
            serde_json::json!({"type":"acp","line":serde_json::json!({"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"tool_call_update","toolCallId":"call-1","status":"completed","content":[{"type":"content","content":{"type":"text","text":"2"}}]}}}).to_string()}),
        )
        .await;
    }

    async fn send_end(
        socket: &mut tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>,
        prompt: &serde_json::Value,
    ) {
        send_acp(
            socket,
            serde_json::json!({"jsonrpc":"2.0","id":prompt["id"],"result":{"stopReason":"end_turn"}}),
        )
        .await;
    }

    struct Fixture {
        app: Router,
        cookie_ana: String,
        cookie_bob: String,
        agent: String,
        sandbox: FakeSandbox,
    }

    #[allow(clippy::too_many_lines)] // relay.sdd : la fixture unique construit les Scenarios.
    async fn fixture(mode: Mode) -> Fixture {
        let db = crate::db::test_support::real_db().await;
        ensure_catalog(&db).await.expect("catalogue publié");
        let root = resolve_user(&db, "root", None).await.expect("root résolu");
        sync_group_memberships(&db, root.id, &[ADMIN_GROUP_NAME.to_string()])
            .await
            .expect("root administrateur");
        let stores = LymailleStores::new(db.clone(), "root".to_string());
        stores
            .profiles()
            .put_profile(
                &ModelProfile::new(
                    "test-profile".to_string(),
                    "test-provider".to_string(),
                    "test-profile".to_string(),
                )
                .with_context_size(262_144),
            )
            .await
            .expect("profil de test");
        stores
            .providers()
            .put_provider(
                &Provider::new(
                    "test-provider".to_string(),
                    "test".to_string(),
                    "http://127.0.0.1:1/v1".to_string(),
                    None,
                    ProviderLevel::User,
                )
                .expect("provider de test"),
            )
            .await
            .expect("provider de test publié");
        let ana = miryad_core::users::resolve_user(&db, "sub-ana", None)
            .await
            .expect("Ana résolue");
        let bob = miryad_core::users::resolve_user(&db, "sub-bob", None)
            .await
            .expect("Bob résolu");
        owner_links::ActiveModel {
            id: NotSet,
            user_id: Set(ana.id),
            k8s_owner_name: Set(Some("ana".to_string())),
        }
        .insert(&db)
        .await
        .expect("lien Owner");
        let project = projects::Entity::insert(projects::ActiveModel {
            id: NotSet,
            owner_id: Set(ana.id),
            name: Set("web".to_string()),
            missing_since: NotSet,
            created_at: NotSet,
        })
        .exec(&db)
        .await
        .expect("projet");
        sandboxes::Entity::insert(sandboxes::ActiveModel {
            id: NotSet,
            owner_id: Set(ana.id),
            project_id: Set(project.last_insert_id),
            name: Set("web".to_string()),
            cr_name: Set("web".to_string()),
            missing_since: NotSet,
            created_at: NotSet,
        })
        .exec(&db)
        .await
        .expect("sandbox");
        let declaration = acp_agents::Entity::insert(acp_agents::ActiveModel {
            id: NotSet,
            subject: Set("sub-ana".to_string()),
            name: Set("claude".to_string()),
            command: Set("fake-agent".to_string()),
            args: Set(serde_json::json!([])),
            env: Set(serde_json::json!({})),
            native_tools: Set(true),
        })
        .exec(&db)
        .await
        .expect("déclaration ACP");
        let sandbox = FakeSandbox::start(mode).await;
        let state = test_state(db.clone());
        let host: miryad_core::lymaille::SharedHost = Arc::new(FakeHost);
        let manager = lymaille_session_manager(Some(host), db, Some(state.clone()), None)
            .expect("SessionManager de test");
        let access = Arc::new(FakeAccess {
            url: sandbox.url.clone(),
            auth_error: mode == Mode::Auth,
        });
        let relay = RelayState::with_access(manager.clone(), state.clone(), access);
        let app = layer(conversations_router(manager), relay).with_state(state.clone());
        let cookie_ana = cookie(&state, "sub-ana").await;
        let cookie_bob = cookie(&state, "sub-bob").await;
        let _ = bob;
        Fixture {
            app,
            cookie_ana,
            cookie_bob,
            agent: format!("acp:{}", declaration.last_insert_id),
            sandbox,
        }
    }

    fn test_state(db: sea_orm::DatabaseConnection) -> AppState {
        AppState {
            config: crate::config::Config {
                oidc_issuer_url: "https://issuer.example.com".to_string(),
                oidc_client_id: "client-id".to_string(),
                oidc_client_secret: "client-secret".to_string(),
                oidc_redirect_url: "https://app.example.com/callback".to_string(),
                oidc_scopes: vec![],
                oidc_ca_cert: None,
                oidc_connect_timeout: Duration::from_secs(5),
                oidc_timeout: Duration::from_secs(15),
                cookie_secret: "0".repeat(64),
                database_url: "sqlite::memory:".to_string(),
                listen_addr: "0.0.0.0:8080".to_string(),
                static_dir: "./static".to_string(),
                k8s_namespace: Some(APP_NS.to_string()),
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
                widget_max_duration: Duration::from_secs(300),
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
            feeds: None,
            widgets: crate::widgets::runtime::WidgetRuntime::pour_tests(),
        }
    }

    async fn cookie(state: &AppState, subject: &str) -> String {
        miryad_core::users::resolve_user(&state.auth.db, subject, None)
            .await
            .expect("sujet résolu");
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
        .expect("cookie")
        .to_string()
    }

    async fn call(
        app: &Router,
        method: &str,
        uri: &str,
        cookie: &str,
        body: Option<serde_json::Value>,
    ) -> Response {
        let mut builder = Request::builder()
            .method(method)
            .uri(uri)
            .header("Cookie", cookie);
        let body = if let Some(body) = body {
            builder = builder.header("Content-Type", "application/json");
            Body::from(body.to_string())
        } else {
            Body::empty()
        };
        app.clone()
            .oneshot(builder.body(body).expect("requête valide"))
            .await
            .expect("routeur répond")
    }

    async fn open(fixture: &Fixture, agent: &str, context: &str, cookie: &str) -> Response {
        call(
            &fixture.app,
            "POST",
            "/api/v1/lymaille/conversations",
            cookie,
            Some(serde_json::json!({"context":context,"agent":agent})),
        )
        .await
    }

    async fn message(fixture: &Fixture, id: &str, cookie: &str) -> Response {
        let response = call(
            &fixture.app,
            "POST",
            &format!("/api/v1/lymaille/conversations/{id}/messages"),
            cookie,
            Some(serde_json::json!({"text":"Bonjour"})),
        )
        .await;
        if response.status() != StatusCode::ACCEPTED {
            let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .expect("corps d'erreur lisible");
            panic!("message refused: {}", String::from_utf8_lossy(&bytes));
        }
        response
    }

    async fn events(fixture: &Fixture, id: &str, cookie: &str) -> Response {
        call(
            &fixture.app,
            "GET",
            &format!("/api/v1/lymaille/conversations/{id}/events"),
            cookie,
            None,
        )
        .await
    }

    async fn json(response: Response) -> serde_json::Value {
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("corps lisible");
        serde_json::from_slice(&bytes).expect("JSON")
    }

    async fn sse_until_end(response: Response) -> String {
        let mut stream = response.into_body().into_data_stream();
        let mut text = String::new();
        for _ in 0..100 {
            let next = match tokio::time::timeout(Duration::from_secs(5), stream.next()).await {
                Ok(Some(Ok(next))) => next,
                Ok(Some(Err(error))) => panic!("flux SSE en erreur: {error}"),
                Ok(None) => panic!("flux SSE terminé après: {text}"),
                Err(error) => panic!("SSE timeout après {error}: {text}"),
            };
            text.push_str(&String::from_utf8_lossy(&next));
            if text.contains("event: turn_ended") {
                return text;
            }
        }
        panic!("turn_ended absent du flux")
    }

    async fn open_external(fixture: &Fixture) -> String {
        let response = open(fixture, &fixture.agent, CONTEXT, &fixture.cookie_ana).await;
        assert_eq!(response.status(), StatusCode::CREATED, "ouverture externe");
        let body = json(response).await;
        assert_eq!(body["agent_id"], fixture.agent);
        body["id"].as_str().expect("id de session").to_string()
    }

    /// Scenario: un tour de bout en bout
    #[tokio::test]
    async fn un_tour_de_bout_en_bout() {
        let fixture = fixture(Mode::Normal).await;
        let id = open_external(&fixture).await;
        let response = message(&fixture, &id, &fixture.cookie_ana).await;
        assert_eq!(response.status(), StatusCode::ACCEPTED);
        let stream = sse_until_end(events(&fixture, &id, &fixture.cookie_ana).await).await;
        let turn_started = stream.find("event: turn_started").expect("turn_started");
        let user = stream.find("event: user_message").expect("user_message");
        let delta = stream.find("event: text_delta").expect("text_delta");
        let tool = stream
            .find("event: tool_call_summary")
            .expect("tool_call_summary");
        let ended = stream.find("event: turn_ended").expect("turn_ended");
        assert!(turn_started < user && user < delta && delta < tool && tool < ended);
        let history = call(
            &fixture.app,
            "GET",
            &format!("/api/v1/lymaille/conversations/{id}/history"),
            &fixture.cookie_ana,
            None,
        )
        .await;
        let history = json(history).await;
        let events = history["events"].as_array().expect("historique");
        assert!(
            events
                .iter()
                .any(|event| event["kind"]["type"] == "user_message")
        );
        assert!(
            events
                .iter()
                .any(|event| event["kind"]["type"] == "tool_call_summary")
        );
        assert!(
            events
                .iter()
                .any(|event| event["kind"]["type"] == "turn_ended")
        );
    }

    /// Scenario: le pad par le pont
    #[tokio::test]
    async fn le_pad_par_le_pont() {
        let fixture = fixture(Mode::Pad).await;
        let id = open_external(&fixture).await;
        assert_eq!(
            message(&fixture, &id, &fixture.cookie_ana).await.status(),
            StatusCode::ACCEPTED
        );
        let stream = sse_until_end(events(&fixture, &id, &fixture.cookie_ana).await).await;
        assert!(
            stream.contains("event: script"),
            "événement script absent: {stream}"
        );
        assert!(stream.contains("event: tool_call_summary"));
    }

    /// Scenario: abonnement tardif
    #[tokio::test]
    async fn abonnement_tardif() {
        let fixture = fixture(Mode::Slow).await;
        let id = open_external(&fixture).await;
        assert_eq!(
            message(&fixture, &id, &fixture.cookie_ana).await.status(),
            StatusCode::ACCEPTED
        );
        for _ in 0..100 {
            if fixture.sandbox.first_fragment.load(Ordering::SeqCst) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(fixture.sandbox.first_fragment.load(Ordering::SeqCst));
        let stream = sse_until_end(events(&fixture, &id, &fixture.cookie_ana).await).await;
        let first = stream.find("premier").expect("premier fragment");
        let second = stream.find(" second").expect("second fragment");
        assert!(first < second);
    }

    /// Scenario: commande introuvable
    #[tokio::test]
    async fn commande_introuvable() {
        let fixture = fixture(Mode::NotFound).await;
        let id = open_external(&fixture).await;
        assert_eq!(
            message(&fixture, &id, &fixture.cookie_ana).await.status(),
            StatusCode::ACCEPTED
        );
        let stream = sse_until_end(events(&fixture, &id, &fixture.cookie_ana).await).await;
        assert!(stream.contains("VNL-APP-ACP-002"), "code absent: {stream}");
        assert!(
            stream.contains("terminal"),
            "orientation terminal absente: {stream}"
        );
        assert!(
            stream.contains("\"outcome\":\"failed\""),
            "tour non en échec: {stream}"
        );
    }

    /// Scenario: annulation
    #[tokio::test]
    async fn annulation() {
        let fixture = fixture(Mode::Silent).await;
        let id = open_external(&fixture).await;
        assert_eq!(
            message(&fixture, &id, &fixture.cookie_ana).await.status(),
            StatusCode::ACCEPTED
        );
        for _ in 0..100 {
            if fixture.sandbox.prompt_seen.load(Ordering::SeqCst) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(fixture.sandbox.prompt_seen.load(Ordering::SeqCst));
        let response = call(
            &fixture.app,
            "POST",
            &format!("/api/v1/lymaille/conversations/{id}/cancel"),
            &fixture.cookie_ana,
            None,
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(json(response).await["cancelled"], true);
        let stream = sse_until_end(events(&fixture, &id, &fixture.cookie_ana).await).await;
        assert!(
            stream.contains("\"outcome\":\"cancelled\""),
            "annulation absente: {stream}"
        );
    }

    #[tokio::test]
    async fn authentification_refusee() {
        let fixture = fixture(Mode::Auth).await;
        let id = open_external(&fixture).await;
        // L'abonné s'inscrit avant l'envoi : le refus de lancement clot le tour
        // pendant la requête de message, hors de tout rejeu (relay.sdd).
        let flux = events(&fixture, &id, &fixture.cookie_ana).await;
        assert_eq!(
            message(&fixture, &id, &fixture.cookie_ana).await.status(),
            StatusCode::ACCEPTED
        );
        let stream = sse_until_end(flux).await;
        assert!(
            stream.contains("VNL-APP-ACP-004"),
            "code d'authentification absent: {stream}"
        );
        assert!(stream.contains("terminal"));
    }

    /// Scenario: deux tours de suite
    #[tokio::test]
    async fn deux_tours_de_suite() {
        let fixture = fixture(Mode::Normal).await;
        let id = open_external(&fixture).await;
        assert_eq!(
            message(&fixture, &id, &fixture.cookie_ana).await.status(),
            StatusCode::ACCEPTED
        );
        let premier = sse_until_end(events(&fixture, &id, &fixture.cookie_ana).await).await;
        assert!(
            premier.contains("event: turn_ended"),
            "premier tour incomplet"
        );
        // L'abonné s'inscrit hors d'un tour, puis le second message part :
        // il ne doit recevoir que les événements du second tour.
        let flux = events(&fixture, &id, &fixture.cookie_ana).await;
        assert_eq!(
            message(&fixture, &id, &fixture.cookie_ana).await.status(),
            StatusCode::ACCEPTED
        );
        let stream = sse_until_end(flux).await;
        assert!(
            stream.contains("\"turn\":2"),
            "second tour absent: {stream}"
        );
        assert!(
            !stream.contains("\"turn\":1"),
            "rejeu du tour terminé hors d'un tour actif: {stream}"
        );
    }

    /// Scenario: authentification refusée au message
    #[tokio::test]
    async fn authentification_refusee_au_message() {
        let fixture = fixture(Mode::PromptAuth).await;
        let id = open_external(&fixture).await;
        assert_eq!(
            message(&fixture, &id, &fixture.cookie_ana).await.status(),
            StatusCode::ACCEPTED
        );
        let stream = sse_until_end(events(&fixture, &id, &fixture.cookie_ana).await).await;
        assert!(
            stream.contains("VNL-APP-ACP-004"),
            "code d'authentification absent: {stream}"
        );
        assert!(
            !stream.contains("VNL-APP-ACP-003"),
            "erreur -32000 rendue en processus mort: {stream}"
        );
        assert!(stream.contains("terminal"));
    }

    /// Scenario: le répertoire vient de la sandbox
    #[tokio::test]
    async fn le_repertoire_vient_de_la_sandbox() {
        let fixture = fixture(Mode::Normal).await;
        let id = open_external(&fixture).await;
        assert_eq!(
            message(&fixture, &id, &fixture.cookie_ana).await.status(),
            StatusCode::ACCEPTED
        );
        let mut captured = None;
        for _ in 0..100 {
            captured = fixture
                .sandbox
                .session_new_cwd
                .lock()
                .expect("capture lisible")
                .clone();
            if captured.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(
            captured.as_deref(),
            Some(FAKE_CWD),
            "`session/new` ne porte pas le `cwd` de `started`"
        );
    }

    /// Scenario: annulation tardive
    #[tokio::test]
    async fn annulation_tardive() {
        let fixture = fixture(Mode::LateCancel).await;
        let id = open_external(&fixture).await;
        assert_eq!(
            message(&fixture, &id, &fixture.cookie_ana).await.status(),
            StatusCode::ACCEPTED
        );
        for _ in 0..100 {
            if fixture.sandbox.prompt_seen.load(Ordering::SeqCst) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(fixture.sandbox.prompt_seen.load(Ordering::SeqCst));
        let cancel = || async {
            json(
                call(
                    &fixture.app,
                    "POST",
                    &format!("/api/v1/lymaille/conversations/{id}/cancel"),
                    &fixture.cookie_ana,
                    None,
                )
                .await,
            )
            .await
        };
        assert_eq!(cancel().await["cancelled"], true);
        // Le pilote clot le tour annulé ; on attend qu'il ait libéré le tour.
        for _ in 0..100 {
            if cancel().await["cancelled"] == false {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let flux = events(&fixture, &id, &fixture.cookie_ana).await;
        assert_eq!(
            message(&fixture, &id, &fixture.cookie_ana).await.status(),
            StatusCode::ACCEPTED
        );
        let stream = sse_until_end(flux).await;
        assert!(
            stream.contains("\"turn\":2"),
            "second tour absent: {stream}"
        );
        assert!(
            stream.contains("\"outcome\":\"valid\""),
            "second tour non clos validement: {stream}"
        );
        assert!(
            !stream.contains("\"outcome\":\"cancelled\""),
            "la réponse annulée tardive clot le second tour: {stream}"
        );
    }

    /// Scenario: la fin de l'erreur
    #[tokio::test]
    async fn la_fin_de_erreur() {
        let fixture = fixture(Mode::DeadStderr).await;
        let id = open_external(&fixture).await;
        // L'abonné s'inscrit avant l'envoi : le processus meurt pendant le tour.
        let flux = events(&fixture, &id, &fixture.cookie_ana).await;
        assert_eq!(
            message(&fixture, &id, &fixture.cookie_ana).await.status(),
            StatusCode::ACCEPTED
        );
        let stream = sse_until_end(flux).await;
        assert!(
            stream.contains("VNL-APP-ACP-003"),
            "échec de processus mort absent: {stream}"
        );
        assert!(
            stream.contains("TAIL-MARKER"),
            "la fin de l'erreur standard est absente: {stream}"
        );
        assert!(
            !stream.contains(&"a".repeat(1_500)),
            "c'est le début, et non la fin, de l'erreur standard qui est gardé: {stream}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn processus_ferme_apres_inactivite() {
        let runtime = Arc::new(RelayRuntime::new());
        let id = SessionId::new("idle-test").expect("identifiant de test");
        let last_used = Arc::new(std::sync::atomic::AtomicU64::new(now_ms()));
        let (sender, _receiver) = mpsc::unbounded_channel();
        let driver = tokio::spawn(async {});
        let cleanup = spawn_cleanup(Arc::downgrade(&runtime), id.clone(), Arc::clone(&last_used));
        runtime.insert_process(
            &id,
            ProcessEntry {
                subject: "ana".to_string(),
                sender,
                driver,
                cleanup,
                last_used: Arc::clone(&last_used),
            },
        );

        tokio::task::yield_now().await;
        tokio::time::advance(IDLE_CLOSE).await;
        assert!(runtime.lock().processes.contains_key(id.as_str()));

        let idle_limit = u64::try_from(IDLE_CLOSE.as_millis()).unwrap_or(u64::MAX);
        last_used.store(
            now_ms().saturating_sub(idle_limit.saturating_add(1)),
            Ordering::SeqCst,
        );
        tokio::time::advance(IDLE_CLOSE).await;
        tokio::task::yield_now().await;
        assert!(!runtime.lock().processes.contains_key(id.as_str()));
    }

    /// Scenario: autrui et sessions ordinaires
    #[tokio::test]
    async fn autrui_et_sessions_ordinaires() {
        let fixture = fixture(Mode::Normal).await;
        let id = open_external(&fixture).await;
        let response = events(&fixture, &id, &fixture.cookie_bob).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        let response = open(&fixture, G_HOME, G_HOME, &fixture.cookie_ana).await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let body = json(response).await;
        assert_eq!(body["agent_id"], G_HOME);
        assert_ne!(body["agent_id"], fixture.agent);
    }
}
