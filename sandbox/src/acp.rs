//! Relais ACP/MCP de la sandbox (spec : `./acp.sdd`).
//!
//! La sandbox ne parse ni ACP ni MCP : elle transporte des lignes JSON entre
//! `app`, le processus agent et le pont MCP local.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use axum::extract::ws::{Message, WebSocket};
use axum::extract::{State, WebSocketUpgrade};
use axum::response::IntoResponse;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};

use crate::AppState;
use crate::config::Config;

const MAX_LINE_BYTES: usize = 8_388_608;
const STDERR_TAIL_BYTES: usize = 4_096;
const MAX_PROCESSES: usize = 4;

/// Message envoyé par `app` sur la connexion WebSocket `/acp`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ClientMessage {
    /// Demande de lancement du processus agent.
    Spawn {
        /// Programme à lancer, sans shell.
        command: String,
        /// Arguments passés tels quels en argv.
        #[serde(default)]
        args: Vec<String>,
        /// Variables d'environnement ajoutées par-dessus l'environnement du pod.
        #[serde(default)]
        env: HashMap<String, String>,
    },
    /// Ligne ACP à écrire sur l'entrée standard du processus agent.
    Acp {
        /// Message JSON-RPC sur une ligne.
        line: String,
    },
    /// Ligne MCP à écrire sur la connexion courante du pont.
    Mcp {
        /// Message JSON-RPC sur une ligne.
        line: String,
    },
}

/// Commande MCP returned dans le message `started`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpCommand {
    /// Chemin du binaire `vanyline-maint`.
    pub command: String,
    /// Arguments du pont, dont le chemin de la socket Unix.
    pub args: Vec<String>,
}

/// Message envoyé par la sandbox sur la connexion WebSocket `/acp`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ServerMessage {
    /// Processus lancé ; donne la commande MCP à utiliser par l'agent.
    Started {
        /// Commande et socket du pont MCP.
        mcp: McpCommand,
    },
    /// Ligne lue sur la sortie standard du processus agent.
    Acp {
        /// Ligne relayée sans modification.
        line: String,
    },
    /// Ligne lue sur une connexion du pont MCP.
    Mcp {
        /// Ligne relayée sans modification.
        line: String,
    },
    /// Mort du processus agent.
    Exit {
        /// Code de sortie, ou `null` si le processus est mort par signal.
        code: Option<i32>,
        /// Fin de la sortie d'erreur standard, 4 Kio au plus.
        stderr: String,
    },
    /// Erreur de la connexion ou du lancement.
    Error {
        /// Identifiant `VNL-SBX-ACP-NNN`.
        code: String,
        /// Message orienté vers la cause.
        message: String,
    },
}

/// Erreur ACP avec son identifiant contractuel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpError {
    code: &'static str,
    message: String,
}

impl AcpError {
    fn invalid(message: impl Into<String>) -> Self {
        Self {
            code: "VNL-SBX-ACP-001",
            message: message.into(),
        }
    }

    fn not_found(command: &str) -> Self {
        Self {
            code: "VNL-SBX-ACP-002",
            message: format!("command not found or not executable: {command}"),
        }
    }

    fn launch(message: impl Into<String>) -> Self {
        Self {
            code: "VNL-SBX-ACP-003",
            message: message.into(),
        }
    }

    /// Identifiant stable de l'erreur.
    #[must_use]
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// Message sans le préfixe d'identifiant.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    fn into_server_message(self) -> ServerMessage {
        ServerMessage::Error {
            code: self.code.to_string(),
            message: self.message,
        }
    }
}

impl std::fmt::Display for AcpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for AcpError {}

struct SocketDir {
    path: PathBuf,
}

impl SocketDir {
    fn create() -> io::Result<Self> {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        for _ in 0..32 {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("vanyline-acp-{}-{id}", std::process::id()));
            let mut builder = std::fs::DirBuilder::new();
            builder.mode(0o700);
            match builder.create(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "cannot allocate a private ACP socket directory",
        ))
    }

    fn socket(&self) -> PathBuf {
        self.path.join("mcp.sock")
    }
}

impl Drop for SocketDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn process_counts() -> &'static Mutex<HashMap<PathBuf, usize>> {
    static COUNTS: OnceLock<Mutex<HashMap<PathBuf, usize>>> = OnceLock::new();
    COUNTS.get_or_init(|| Mutex::new(HashMap::new()))
}

struct ProcessPermit {
    root: PathBuf,
}

impl ProcessPermit {
    fn acquire(root: &Path) -> Result<Self, AcpError> {
        let mut counts = process_counts()
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let count = counts.get(root).copied().unwrap_or(0);
        if count >= MAX_PROCESSES {
            return Err(AcpError::launch("too many ACP processes in this sandbox"));
        }
        counts.insert(root.to_path_buf(), count.saturating_add(1));
        Ok(Self {
            root: root.to_path_buf(),
        })
    }
}

impl Drop for ProcessPermit {
    fn drop(&mut self) {
        let mut counts = process_counts()
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let remove = if let Some(count) = counts.get_mut(&self.root) {
            *count = count.saturating_sub(1);
            *count == 0
        } else {
            false
        };
        if remove {
            counts.remove(&self.root);
        }
    }
}

struct ProcessGuard {
    pgid: i32,
    _permit: ProcessPermit,
}

impl ProcessGuard {
    fn new(pgid: i32, permit: ProcessPermit) -> Self {
        Self {
            pgid,
            _permit: permit,
        }
    }
}

#[allow(unsafe_code)] // acp.sdd Must : la fermeture du WebSocket tue tout le groupe.
fn signal_group(pgid: i32) {
    // SAFETY : kill(2) sur -pgid, groupe créé par process_group(0), aucun pointeur.
    unsafe {
        libc::kill(pgid.wrapping_neg(), libc::SIGKILL);
    }
}

impl Drop for ProcessGuard {
    fn drop(&mut self) {
        signal_group(self.pgid);
    }
}

struct Agent {
    child: Option<Child>,
    stdin: ChildStdin,
    stdout: ChildStdout,
    stderr: ChildStderr,
    listener: UnixListener,
    socket_dir: SocketDir,
    guard: ProcessGuard,
}

impl Agent {
    fn started_message(&self) -> ServerMessage {
        ServerMessage::Started {
            mcp: McpCommand {
                command: maint_path().to_string_lossy().into_owned(),
                args: vec![
                    "mcp-bridge".to_string(),
                    self.socket_dir.socket().to_string_lossy().into_owned(),
                ],
            },
        }
    }
}

fn maint_path() -> PathBuf {
    if let Some(path) = option_env!("CARGO_BIN_EXE_vanyline-maint") {
        return PathBuf::from(path);
    }
    let Ok(exe) = std::env::current_exe() else {
        return PathBuf::from("vanyline-maint");
    };
    let Some(parent) = exe.parent() else {
        return PathBuf::from("vanyline-maint");
    };
    let sibling = parent.join("vanyline-maint");
    if sibling.is_file() {
        return sibling;
    }
    if let Some(grandparent) = parent.parent() {
        let candidate = grandparent.join("vanyline-maint");
        if candidate.is_file() {
            return candidate;
        }
    }
    sibling
}

fn prefixed_path(existing: Option<OsString>, home: Option<OsString>) -> Result<OsString, AcpError> {
    let mut paths = Vec::new();
    if let Some(home) = home.filter(|home| !home.is_empty()) {
        let home = PathBuf::from(home);
        paths.push(home.join(".local/bin"));
        paths.push(home.join(".npm-global/bin"));
        paths.push(home.join(".cargo/bin"));
    }
    if let Some(existing) = existing {
        paths.extend(std::env::split_paths(&existing).filter(|path| !path.as_os_str().is_empty()));
    }
    std::env::join_paths(paths).map_err(|error| AcpError::launch(format!("invalid PATH: {error}")))
}

fn is_executable(path: &Path) -> bool {
    std::fs::metadata(path)
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

fn resolve_program(command: &str, path: &std::ffi::OsStr, root: &Path) -> PathBuf {
    if command.contains(std::path::MAIN_SEPARATOR) {
        let program = PathBuf::from(command);
        return if program.is_absolute() {
            program
        } else {
            root.join(program)
        };
    }
    for directory in std::env::split_paths(path) {
        if directory.as_os_str().is_empty() {
            continue;
        }
        let base = if directory.is_absolute() {
            directory
        } else {
            root.join(directory)
        };
        let candidate = base.join(command);
        if is_executable(&candidate) {
            return candidate;
        }
    }
    PathBuf::from(command)
}

fn spawn_agent(config: &Config, message: &ClientMessage) -> Result<Agent, AcpError> {
    let ClientMessage::Spawn { command, args, env } = message else {
        return Err(AcpError::invalid("first message must be spawn"));
    };
    if command.is_empty() {
        return Err(AcpError::invalid("command must not be empty"));
    }
    if !config.sandbox_root.is_dir() {
        return Err(AcpError::launch("sandbox_root is not a directory"));
    }

    let permit = ProcessPermit::acquire(&config.sandbox_root)?;
    let socket_dir = SocketDir::create().map_err(|error| {
        AcpError::launch(format!("cannot create ACP socket directory: {error}"))
    })?;
    let listener = UnixListener::bind(socket_dir.socket())
        .map_err(|error| AcpError::launch(format!("cannot bind ACP socket: {error}")))?;

    let home = env
        .get("HOME")
        .map(OsString::from)
        .or_else(|| std::env::var_os("HOME"));
    let existing_path = env
        .get("PATH")
        .map(OsString::from)
        .or_else(|| std::env::var_os("PATH"));
    let path = prefixed_path(existing_path, home)?;
    let program = resolve_program(command, &path, &config.sandbox_root);

    let mut command_line = Command::new(program);
    command_line
        .args(args)
        .current_dir(&config.sandbox_root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .process_group(0);
    for (key, value) in env {
        command_line.env(key, value);
    }
    command_line.env("PATH", path);

    let mut child = command_line.spawn().map_err(|error| {
        if matches!(
            error.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
        ) {
            AcpError::not_found(command)
        } else {
            AcpError::launch(format!("could not launch {command}: {error}"))
        }
    })?;
    let pgid = child
        .id()
        .and_then(|pid| i32::try_from(pid).ok())
        .ok_or_else(|| AcpError::launch("agent process has no usable process group"))?;
    let stdin = child.stdin.take();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (Some(stdin), Some(stdout), Some(stderr)) = (stdin, stdout, stderr) else {
        return Err(AcpError::launch("agent standard pipes are unavailable"));
    };
    let guard = ProcessGuard::new(pgid, permit);
    Ok(Agent {
        child: Some(child),
        stdin,
        stdout,
        stderr,
        listener,
        socket_dir,
        guard,
    })
}

async fn read_line_bounded<R>(reader: &mut R, line: &mut Vec<u8>) -> io::Result<Option<Vec<u8>>>
where
    R: AsyncRead + Unpin,
{
    line.clear();
    let mut chunk = [0u8; 8_192];
    loop {
        let read = reader.read(&mut chunk).await?;
        if read == 0 {
            return if line.is_empty() {
                Ok(None)
            } else {
                Ok(Some(std::mem::take(line)))
            };
        }
        for &byte in &chunk[..read] {
            if byte == b'\n' {
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                return Ok(Some(std::mem::take(line)));
            }
            if line.len() >= MAX_LINE_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "ACP line exceeds 8 MiB",
                ));
            }
            line.push(byte);
        }
    }
}

async fn write_line<W>(writer: &mut W, line: &[u8]) -> io::Result<()>
where
    W: AsyncWrite + Unpin,
{
    writer.write_all(line).await?;
    writer.write_all(b"\n").await?;
    writer.flush().await
}

fn append_stderr_tail(tail: &mut Vec<u8>, bytes: &[u8]) {
    tail.extend_from_slice(bytes);
    let excess = tail.len().saturating_sub(STDERR_TAIL_BYTES);
    tail.drain(..excess);
}

async fn bridge_input<R, W>(mut input: R, mut socket: W) -> io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut line = Vec::new();
    loop {
        match read_line_bounded(&mut input, &mut line).await? {
            Some(line) => write_line(&mut socket, &line).await?,
            None => return Ok(()),
        }
    }
}

async fn bridge_output<R, W>(mut socket: R, mut output: W) -> io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut line = Vec::new();
    loop {
        match read_line_bounded(&mut socket, &mut line).await? {
            Some(line) => write_line(&mut output, &line).await?,
            None => return Ok(()),
        }
    }
}

/// Relie l'entrée et la sortie standard d'un pont MCP à une socket Unix.
///
/// # Errors
///
/// Rend une erreur d'E/S si la connexion ou le relais de lignes échoue.
pub async fn run_mcp_bridge<R, W>(socket: &Path, input: R, output: W) -> io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let stream = UnixStream::connect(socket).await?;
    let (socket_reader, socket_writer) = stream.into_split();
    tokio::select! {
        result = bridge_input(input, socket_writer) => result,
        result = bridge_output(socket_reader, output) => result,
    }
}

struct WaitTask(tokio::task::JoinHandle<io::Result<std::process::ExitStatus>>);

impl Drop for WaitTask {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn send_message(ws: &mut WebSocket, message: &ServerMessage) -> bool {
    let Ok(text) = serde_json::to_string(message) else {
        return false;
    };
    ws.send(Message::Text(text.into())).await.is_ok()
}

async fn send_error(ws: &mut WebSocket, error: AcpError) {
    let _ = send_message(ws, &error.into_server_message()).await;
    let _ = ws.send(Message::Close(None)).await;
}

fn parse_client_message(text: &str) -> Result<ClientMessage, AcpError> {
    if text.len() > MAX_LINE_BYTES {
        return Err(AcpError::invalid("message exceeds 8 MiB"));
    }
    serde_json::from_str(text).map_err(|_| AcpError::invalid("invalid JSON message"))
}

fn check_relay_line(line: &str) -> Result<(), AcpError> {
    if line.contains('\n') || line.contains('\r') {
        return Err(AcpError::invalid("relay line must contain one line"));
    }
    if line.len() > MAX_LINE_BYTES {
        return Err(AcpError::invalid("relay line exceeds 8 MiB"));
    }
    Ok(())
}

/// Handler de `GET /acp`, monté sous `require_auth` dans `./lib.rs`.
pub async fn handle(State(state): State<AppState>, upgrade: WebSocketUpgrade) -> impl IntoResponse {
    upgrade.on_upgrade(move |ws| session(state, ws))
}

#[allow(clippy::too_many_lines)] // acp.sdd Accepts/Returns : la boucle de relais doit rester atomique.
async fn session(state: AppState, mut ws: WebSocket) {
    let first = match ws.recv().await {
        Some(Ok(Message::Text(text))) => text,
        Some(Ok(_)) => {
            send_error(&mut ws, AcpError::invalid("first message must be spawn")).await;
            return;
        }
        Some(Err(_)) | None => return,
    };
    let message = match parse_client_message(first.as_str()) {
        Ok(message) => message,
        Err(error) => {
            send_error(&mut ws, error).await;
            return;
        }
    };
    if !matches!(message, ClientMessage::Spawn { .. }) {
        send_error(&mut ws, AcpError::invalid("first message must be spawn")).await;
        return;
    }

    let mut agent = match spawn_agent(&state.config, &message) {
        Ok(agent) => agent,
        Err(error) => {
            send_error(&mut ws, error).await;
            return;
        }
    };
    if !send_message(&mut ws, &agent.started_message()).await {
        return;
    }
    let Some(mut child) = agent.child.take() else {
        send_error(&mut ws, AcpError::launch("agent process is unavailable")).await;
        return;
    };
    let mut wait_task = WaitTask(tokio::spawn(async move { child.wait().await }));
    let mut wait_received = false;
    let mut exit_status = None;
    let mut stdout_eof = false;
    let mut stderr_eof = false;
    let mut stdout_line = Vec::new();
    let mut stderr_chunk = [0u8; 8_192];
    let mut stderr_tail = Vec::new();
    let mut mcp_reader: Option<BufReader<tokio::net::unix::OwnedReadHalf>> = None;
    let mut mcp_writer: Option<tokio::net::unix::OwnedWriteHalf> = None;
    let mut mcp_line = Vec::new();

    loop {
        if wait_received && stdout_eof && stderr_eof {
            let message = ServerMessage::Exit {
                code: exit_status
                    .as_ref()
                    .and_then(std::process::ExitStatus::code),
                stderr: String::from_utf8_lossy(&stderr_tail).into_owned(),
            };
            let _ = send_message(&mut ws, &message).await;
            let _ = ws.send(Message::Close(None)).await;
            return;
        }

        tokio::select! {
            incoming = ws.recv() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        let message = match parse_client_message(text.as_str()) {
                            Ok(message) => message,
                            Err(error) => {
                                send_error(&mut ws, error).await;
                                return;
                            }
                        };
                        match message {
                            ClientMessage::Acp { line } => {
                                if let Err(error) = check_relay_line(&line) {
                                    send_error(&mut ws, error).await;
                                    return;
                                }
                                if write_line(&mut agent.stdin, line.as_bytes()).await.is_err() {
                                    send_error(&mut ws, AcpError::launch("cannot write to agent stdin")).await;
                                    return;
                                }
                            }
                            ClientMessage::Mcp { line } => {
                                if let Err(error) = check_relay_line(&line) {
                                    send_error(&mut ws, error).await;
                                    return;
                                }
                                let Some(writer) = mcp_writer.as_mut() else {
                                    send_error(&mut ws, AcpError::launch("no current MCP connection")).await;
                                    return;
                                };
                                if write_line(writer, line.as_bytes()).await.is_err() {
                                    send_error(&mut ws, AcpError::launch("cannot write to MCP connection")).await;
                                    return;
                                }
                            }
                            ClientMessage::Spawn { .. } => {
                                send_error(&mut ws, AcpError::invalid("spawn is only allowed first")).await;
                                return;
                            }
                        }
                    }
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                    Some(Ok(Message::Binary(_))) => {
                        send_error(&mut ws, AcpError::invalid("binary messages are not accepted")).await;
                        return;
                    }
                    Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                }
            }
            line = read_line_bounded(&mut agent.stdout, &mut stdout_line), if !stdout_eof => {
                match line {
                    Ok(Some(bytes)) => {
                        let Ok(line) = String::from_utf8(bytes) else {
                            send_error(&mut ws, AcpError::invalid("agent output is not UTF-8")).await;
                            return;
                        };
                        if !send_message(&mut ws, &ServerMessage::Acp { line }).await {
                            return;
                        }
                    }
                    Ok(None) => stdout_eof = true,
                    Err(_) => {
                        send_error(&mut ws, AcpError::invalid("agent output line is too long")).await;
                        return;
                    }
                }
            }
            read = agent.stderr.read(&mut stderr_chunk), if !stderr_eof => {
                match read {
                    Ok(0) => stderr_eof = true,
                    Ok(read) => append_stderr_tail(&mut stderr_tail, &stderr_chunk[..read]),
                    Err(_) => {
                        send_error(&mut ws, AcpError::launch("cannot read agent stderr")).await;
                        return;
                    }
                }
            }
            accepted = agent.listener.accept() => {
                if let Ok((stream, _)) = accepted {
                    let (reader, writer) = stream.into_split();
                    mcp_writer = Some(writer);
                    mcp_reader = Some(BufReader::new(reader));
                    mcp_line.clear();
                } else {
                    send_error(&mut ws, AcpError::launch("cannot accept MCP connection")).await;
                    return;
                }
            }
            line = async {
                match mcp_reader.as_mut() {
                    Some(reader) => read_line_bounded(reader, &mut mcp_line).await,
                    None => std::future::pending().await,
                }
            } => {
                match line {
                    Ok(Some(bytes)) => {
                        let Ok(line) = String::from_utf8(bytes) else {
                            send_error(&mut ws, AcpError::invalid("MCP output is not UTF-8")).await;
                            return;
                        };
                        if !send_message(&mut ws, &ServerMessage::Mcp { line }).await {
                            return;
                        }
                    }
                    Ok(None) => {
                        mcp_reader = None;
                        mcp_writer = None;
                    }
                    Err(_) => {
                        send_error(&mut ws, AcpError::invalid("MCP line is too long")).await;
                        return;
                    }
                }
            }
            result = &mut wait_task.0, if !wait_received => {
                wait_received = true;
                match result {
                    Ok(Ok(status)) => exit_status = Some(status),
                    Ok(Err(_)) | Err(_) => exit_status = None,
                }
                signal_group(agent.guard.pgid);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::test_support;
    use crate::{LspManager, build_app, fs_push_channels};
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::io::AsyncReadExt;
    use tokio::io::AsyncWriteExt;
    use tower::ServiceExt;

    fn config(root: &Path) -> Config {
        test_support::test_config(root)
    }

    fn spawn_message(command: &str, args: &[&str], env: HashMap<String, String>) -> ClientMessage {
        ClientMessage::Spawn {
            command: command.to_string(),
            args: args.iter().map(|arg| (*arg).to_string()).collect(),
            env,
        }
    }

    async fn next_line<R>(reader: &mut R) -> Vec<u8>
    where
        R: AsyncRead + Unpin,
    {
        let mut line = Vec::new();
        tokio::time::timeout(Duration::from_secs(5), read_line_bounded(reader, &mut line))
            .await
            .expect("line timeout")
            .expect("line read")
            .expect("line present")
    }

    fn state(root: &Path) -> AppState {
        let config = Arc::new(config(root));
        let auth = Arc::new(test_support::auth_state(Arc::clone(&config)));
        let (fs_events, fs_flush) = fs_push_channels();
        AppState {
            vscode: Arc::new(crate::vscode::VsCode::new(&config)),
            health: crate::health::CodeHealth::new(Arc::clone(&config)),
            jobs: Arc::new(crate::jobs::Jobs::new(Arc::clone(&config))),
            config,
            auth,
            tickets: crate::ws::ticket::TicketStore::new(),
            lsp: Arc::new(LspManager::default()),
            fs_events,
            fs_flush,
        }
    }

    // Scenario: relais d'un processus
    #[tokio::test]
    async fn relais_d_un_processus() {
        let tmp = tempfile::tempdir().unwrap();
        let config = config(tmp.path());
        let message = spawn_message("cat", &[], HashMap::new());
        let parsed: ClientMessage =
            serde_json::from_str(r#"{"type":"spawn","command":"cat","args":[],"env":{}}"#).unwrap();
        assert_eq!(parsed, message);
        let mut agent = spawn_agent(&config, &message).unwrap();
        assert!(matches!(
            agent.started_message(),
            ServerMessage::Started { .. }
        ));

        agent.stdin.write_all(b"hello\n").await.unwrap();
        agent.stdin.flush().await.unwrap();
        assert_eq!(next_line(&mut agent.stdout).await, b"hello");
    }

    // Scenario: commande introuvable
    #[tokio::test]
    async fn commande_introuvable() {
        let tmp = tempfile::tempdir().unwrap();
        let config = config(tmp.path());
        let message = spawn_message("agent-absent", &[], HashMap::new());
        let Err(error) = spawn_agent(&config, &message) else {
            panic!("agent-absent must not start");
        };
        assert_eq!(error.code(), "VNL-SBX-ACP-002");
        assert!(error.message().contains("agent-absent"));
    }

    // Scenario: programme du home
    #[tokio::test]
    async fn programme_du_home() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("workspace");
        let home = tmp.path().join("home");
        let bin = home.join(".local/bin");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        let program = bin.join("agent-home");
        std::fs::write(&program, "#!/bin/sh\nprintf '%s\\n' \"$PWD\"\n").unwrap();
        let mut permissions = std::fs::metadata(&program).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&program, permissions).unwrap();

        let config = config(&root);
        let mut env = HashMap::new();
        env.insert("HOME".to_string(), home.to_string_lossy().into_owned());
        let message = spawn_message("agent-home", &[], env);
        let mut agent = spawn_agent(&config, &message).unwrap();
        let line = next_line(&mut agent.stdout).await;
        assert_eq!(
            String::from_utf8(line).unwrap().trim(),
            root.to_string_lossy()
        );
    }

    // Scenario: aucun shell
    #[tokio::test]
    async fn aucun_shell() {
        let tmp = tempfile::tempdir().unwrap();
        let config = config(tmp.path());
        let message = spawn_message("echo", &["$(id)", ";"], HashMap::new());
        let mut agent = spawn_agent(&config, &message).unwrap();
        let line = next_line(&mut agent.stdout).await;
        assert_eq!(String::from_utf8(line).unwrap().trim(), "$(id) ;");
    }

    // Scenario: le pont MCP
    #[tokio::test]
    async fn le_pont_mcp() {
        let tmp = tempfile::tempdir().unwrap();
        let socket = tmp.path().join("mcp.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let (mut input, input_reader) = tokio::io::duplex(1024);
        let (mut output, output_writer) = tokio::io::duplex(1024);
        let bridge_socket = socket.clone();
        let bridge = tokio::spawn(async move {
            Box::pin(run_mcp_bridge(&bridge_socket, input_reader, output_writer)).await
        });
        let (mut connection, _) = listener.accept().await.unwrap();

        input.write_all(b"from-agent\n").await.unwrap();
        input.flush().await.unwrap();
        assert_eq!(next_line(&mut connection).await, b"from-agent");

        connection.write_all(b"from-app\n").await.unwrap();
        connection.flush().await.unwrap();
        assert_eq!(next_line(&mut output).await, b"from-app");

        drop(input);
        drop(connection);
        drop(output);
        let _ = bridge.await;
    }

    // Scenario: la fin du processus
    #[tokio::test]
    async fn la_fin_du_processus() {
        let tmp = tempfile::tempdir().unwrap();
        let config = config(tmp.path());
        let message = spawn_message(
            "sh",
            &["-c", "printf 'boom\\n' >&2; exit 3"],
            HashMap::new(),
        );
        let mut agent = spawn_agent(&config, &message).unwrap();
        let status = agent.child.as_mut().unwrap().wait().await.unwrap();
        assert_eq!(status.code(), Some(3));
        let mut stderr = Vec::new();
        agent.stderr.read_to_end(&mut stderr).await.unwrap();
        assert_eq!(String::from_utf8_lossy(&stderr), "boom\n");
    }

    // Scenario: fermer la connexion tue le groupe
    #[tokio::test]
    async fn fermer_la_connexion_tue_le_groupe() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("workspace");
        std::fs::create_dir_all(&root).unwrap();
        let config = config(&root);
        let leader_file = tmp.path().join("leader.pid");
        let child_file = tmp.path().join("child.pid");
        let script = format!(
            "sleep 300 & echo $! > '{}'; echo $$ > '{}'; wait",
            child_file.display(),
            leader_file.display()
        );
        let message = spawn_message("sh", &["-c", &script, "sh"], HashMap::new());
        let mut agent = spawn_agent(&config, &message).unwrap();
        let socket_dir = agent.socket_dir.path.clone();
        let mut child = agent.child.take().unwrap();
        let waiter = tokio::spawn(async move { child.wait().await });

        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !leader_file.exists() || !child_file.exists() {
            assert!(std::time::Instant::now() < deadline, "pid files timeout");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let leader: u32 = std::fs::read_to_string(&leader_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let child: u32 = std::fs::read_to_string(&child_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert!(Path::new(&format!("/proc/{leader}")).exists());
        assert!(Path::new(&format!("/proc/{child}")).exists());

        drop(agent);
        let _ = waiter.await;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while Path::new(&format!("/proc/{leader}")).exists()
            || Path::new(&format!("/proc/{child}")).exists()
        {
            assert!(
                std::time::Instant::now() < deadline,
                "process group survived"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(!socket_dir.exists());
    }

    // Scenario: sans jeton
    #[tokio::test]
    async fn sans_jeton() {
        let tmp = tempfile::tempdir().unwrap();
        let response = build_app(state(tmp.path()))
            .oneshot(Request::builder().uri("/acp").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
}
