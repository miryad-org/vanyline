//! Terminal WebSocket endpoint: `GET /ws/terminal`.
//!
//! Authentication is performed by a middleware layer (`ws_auth_middleware`)
//! in [`crate::ws::ticket`], which runs before the `WebSocketUpgrade`
//! extractor.
//!
//! Protocol :
//! - frame WS **binaire** entrante → octets écrits sur le stdin du PTY (master writer) ;
//! - octets lus du PTY (master reader) → frame WS **binaire** sortante ;
//! - frame WS **texte** entrante = JSON de contrôle ;
//!   `{"type":"resize","cols":N,"rows":M}` → resize du PTY ; tout autre JSON ignoré ;
//! - shell terminé (EOF/EIO du master, ou mort constatée par `try_wait` toutes
//!   les 500 ms — un job détaché peut retenir le PTY ouvert) → sortie restante
//!   puis trame Close `1000` raison `exit` ; toute autre fin ferme sans message
//!   applicatif ;
//! - Close/erreur/fin de stream → fermer la session et tuer le groupe de processus.

use crate::AppState;
use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket};
use axum::extract::{State, WebSocketUpgrade};
use axum::response::IntoResponse;
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use std::io::{Read, Write};

const PTY_BUF_SIZE: usize = 16 * 1024;

/// Un item du canal lecteur → boucle de relais : sortie du PTY, ou signal
/// d'arrêt de la lectrice (EOF/EIO — le shell, leader de session, est mort et
/// la fermeture annoncée `exit` est due au client ; terminal.sdd 0.2.0).
enum PtyEvent {
    /// Octets lus du PTY, à relayer tels quels au client.
    Data(Vec<u8>),
    /// Lectrice arrêtée sur EOF ou erreur de lecture : le master est mort.
    Eof,
}

/// Handler de `GET /ws/terminal`. Le middleware
/// [`crate::ws::ticket::ws_auth_middleware`] a déjà validé et consommé le ticket.
/// Ouvre un PTY, spawn un shell dans `sandbox_root`, puis sert la session bidirectionnelle.
pub async fn handle_ws_terminal(
    State(state): State<AppState>,
    upgrade: WebSocketUpgrade,
) -> impl IntoResponse {
    upgrade.on_upgrade(|ws| terminal_session(ws, state))
}

async fn terminal_session(mut ws: WebSocket, state: AppState) {
    let cwd = state.config.sandbox_root.clone();
    let size = PtySize {
        rows: 24,
        cols: 80,
        pixel_width: 0,
        pixel_height: 0,
    };

    let (master, mut child) = match spawn_shell(&cwd, size) {
        Ok(pair) => pair,
        Err(e) => {
            tracing::error!("PTY spawn error: {e}");
            return;
        }
    };

    // Reader: read from PTY master in spawn_blocking, send chunks to async channel.
    let (tx, mut rx) = tokio::sync::mpsc::channel::<PtyEvent>(PTY_BUF_SIZE);
    let mut reader = match master.try_clone_reader() {
        Ok(r) => r,
        Err(e) => {
            tracing::error!("PTY reader error: {e}");
            return;
        }
    };
    let _reader_handle = tokio::task::spawn_blocking(move || {
        let mut buf = vec![0u8; PTY_BUF_SIZE];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break, // EOF
                Ok(n) if tx.blocking_send(PtyEvent::Data(buf[..n].to_vec())).is_err() => break,
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::yield_now();
                }
                Err(_) => break,
            }
        }
        // EOF ou erreur de lecture : le master est mort, donc le shell (leader
        // de session) aussi — la fermeture annoncée `exit` est due. Un job
        // détaché peut retenir le slave ouvert (pas d'EOF) : ce cas est couvert
        // par la sonde `try_wait` de la boucle de relais, pas ici.
        let _ = tx.blocking_send(PtyEvent::Eof);
    });

    let mut writer = match master.take_writer() {
        Ok(w) => w,
        Err(e) => {
            tracing::error!("PTY writer error: {e}");
            return;
        }
    };

    // We no longer need to access master after taking writer, except for resize.
    // The _reader_handle drops the cloned reader when terminal_session ends.

    // Keep the master available for resize via a reference — but we can't borrow
    // mutably while writer mutably borrows. Instead, collect resize commands
    // and apply them lazily. For simplicity, just keep the master around.
    // Actually the writer was taken from master, master is still accessible.
    // Let's just move the writer borrow to the select loop and keep master
    // available for resize too—we'll need to restructure slightly.

    // Sonde de fin du shell toutes les 500 ms (terminal.sdd 0.2.0) : un job
    // d'arrière-plan (`cmd &`) peut retenir le PTY ouvert — pas d'EOF à
    // attendre, il faut constater la mort du shell elle-même.
    let mut exit_probe = tokio::time::interval(std::time::Duration::from_millis(500));
    let mut shell_exited = false;

    loop {
        // Re-cloning reader is not possible (already consumed). The reader handle
        // was moved into the spawn_blocking task. The writer handle is borrowed
        // mutably here (for write_all), which means we can't access master.resize
        // simultaneously.

        // To allow resize, we restructure: only access master for resize when
        // we receive a text frame (not in the binary write path).
        // Since writer is a separate fd clone, resize works on the master directly.

        tokio::select! {
            // Pas de `biased` : un flux PTY continu (ex. commande verbeuse)
            // rendrait `rx.recv()` quasi-toujours prêt en premier, ce qui
            // affamerait indéfiniment `ws.recv()` — donc le clavier de
            // l'utilisateur (Ctrl-C compris) tant que la sortie ne se tarit
            // pas. Le tirage pseudo-aléatoire par défaut évite ce cas.
            received = rx.recv() => {
                match received {
                    Some(PtyEvent::Data(data)) => {
                        if ws.send(Message::Binary(data.into())).await.is_err() {
                            break;
                        }
                    }
                    // Lectrice arrêtée : EOF/EIO du master, le shell est mort.
                    Some(PtyEvent::Eof) => {
                        shell_exited = true;
                        break;
                    }
                    // Filet : le canal ne se ferme qu'avec la tâche lectrice,
                    // qui dépose toujours `PtyEvent::Eof` avant de rendre la main.
                    None => break,
                }
            }

            frame = ws.recv() => {
                match frame {
                    Some(Ok(Message::Binary(data))) => {
                        if let Err(e) = writer.write_all(&data) {
                            tracing::warn!("PTY write error: {e}");
                            break;
                        }
                        if let Err(e) = writer.flush() {
                            tracing::warn!("PTY flush error: {e}");
                        }
                    }
                    Some(Ok(Message::Text(text))) => {
                        if let Some(obj) = parse_text_frame(&text)
                            && let Err(e) = master.resize(obj) {
                                tracing::warn!("PTY resize error: {e}");
                            }
                    }
                    Some(Ok(Message::Close(_)) | Err(_)) | None => {
                        break;
                    }
                    // axum répond automatiquement aux Ping par un Pong ; ces
                    // frames n'appellent aucune action ici. Les traiter comme
                    // une fermeture (comme avant ce correctif) coupait le
                    // terminal au premier keepalive envoyé par un proxy/client.
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                }
            }

            // Mort du shell constatée directement (cas « job détaché retenant
            // le PTY ouvert ») : sortie restante puis fermeture annoncée.
            _ = exit_probe.tick() => {
                if let Ok(Some(_)) = child.try_wait() {
                    shell_exited = true;
                    break;
                }
            }

            else => break,
        }
    }

    if shell_exited {
        announce_shell_exit(&mut ws, &mut rx).await;
    }

    kill_process_group(&mut child);
}

/// Envoie la sortie restante puis la trame Close `1000` raison `exit`
/// (terminal.sdd 0.2.0) — seule fin qui porte cette raison : toute autre fin
/// (Close client, erreur WS, fin de stream, écriture PTY en erreur) ferme sans
/// message applicatif.
async fn announce_shell_exit(ws: &mut WebSocket, rx: &mut tokio::sync::mpsc::Receiver<PtyEvent>) {
    // Sortie restante : chemin EOF, tout est déjà parti (canal FIFO, `Eof` en
    // dernier) ; chemin sonde `try_wait`, des chunks peuvent encore être en file.
    while let Ok(PtyEvent::Data(data)) = rx.try_recv() {
        if ws.send(Message::Binary(data.into())).await.is_err() {
            break;
        }
    }
    // Best-effort comme `kill_process_group` : le client peut avoir disparu,
    // et la session se termine de toute façon.
    let _ = ws
        .send(Message::Close(Some(CloseFrame {
            code: 1000,
            reason: Utf8Bytes::from_static("exit"),
        })))
        .await;
}

/// Parses a text frame as JSON. Returns `Some(PtySize)` for resize frames,
/// `None` for all other cases (including non-JSON and unknown control types).
// tooling.sdd D3c — terminal.sdd Must (lignes cols/rows) : « les cols/rows u64 passent
// par un cast as u16 TRONQUANT » nommément contracté (65616 → 80) — try_from changerait
// le contrat (None au lieu du repli tronqué).
#[allow(clippy::cast_possible_truncation)]
fn parse_text_frame(text: &Utf8Bytes) -> Option<PtySize> {
    let map: serde_json::Value = serde_json::from_str(text).ok()?;
    let obj = map.as_object()?;
    if obj.get("type")?.as_str()? != "resize" {
        return None;
    }
    let cols = obj.get("cols")?.as_u64()? as u16;
    let rows = obj.get("rows")?.as_u64()? as u16;
    Some(PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    })
}

/// Opens a PTY and spawns `$SHELL` (or `/bin/bash`) in `cwd`.
///
/// Environnement hérité, avec overlay `.venv/` depuis `cwd` (cf. `venv.rs`).
/// Retourne le master (contrôle/lecture/écriture)
/// et l'enfant (le shell, leader de session — son `process_id()` == pgid).
///
/// Erreurs : ouverture PTY, spawn du shell → `anyhow::Result`.
///
/// # Errors
///
/// Toute erreur d'ouverture du PTY (`openpty`) ou de spawn du shell
/// (`slave.spawn_command`), propagée depuis `portable-pty`.
pub fn spawn_shell(
    cwd: &std::path::Path,
    size: PtySize,
) -> anyhow::Result<(
    Box<dyn portable_pty::MasterPty + Send>,
    Box<dyn portable_pty::Child + Send + Sync>,
)> {
    let pty_system = native_pty_system();
    let pair = pty_system.openpty(size)?;

    let shell = std::env::var("SHELL")
        .ok()
        .unwrap_or_else(|| "/bin/bash".to_string());

    let mut cmd = CommandBuilder::new(shell);
    cmd.set_controlling_tty(true);
    cmd.cwd(cwd);

    // Le client est xterm.js : on l'annonce, quel que soit l'environnement du serveur
    // (un pod n'a en général pas de `TERM`, et les applications se dégradent en « dumb »).
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");

    // Overlay `.venv/` (feature python-support) : recalculé à chaque spawn —
    // terminal ouvert après un `python -m venv .venv` déjà activé. cwd vaut
    // sandbox_root au seul site d'appel réel (config process, pas une entrée
    // utilisateur). N'affecte QUE ce shell : le LSP est un process séparé.
    for (k, v) in crate::venv::venv_overlay(cwd) {
        cmd.env(k, v);
    }

    let child = pair.slave.spawn_command(cmd)?;
    Ok((pair.master, child))
}

/// Tue le shell et ses jobs **foreground** — pas ses jobs explicitement
/// détachés (`cmd &`, `nohup`, `disown`), qui survivent par design. Pas
/// qu'une tolérance de la sémantique Unix : nécessaire pour la feature
/// "service de dev en arrière-plan" déjà prévue à court terme (`npm run dev
/// &` ou équivalent, exposé ensuite via un Service/Ingress créés par le
/// controller) — tuer les jobs backgroundés à la fermeture du terminal
/// casserait ce cas d'usage.
///
/// Deux mécanismes combinés, pas un seul :
/// - `kill(-pid, SIGKILL)` sur le pgid du shell tue le shell lui-même (leader
///   de session, `setsid` fait pgid == pid).
/// - la mort du leader de session déclenche un hangup **noyau** du terminal
///   contrôlant, qui envoie SIGHUP au groupe de processus **actuellement
///   foreground** de ce terminal — sous contrôle de job (shell interactif
///   attaché à un pty), CHAQUE commande externe reçoit son propre pgid,
///   foreground ou backgroundée ; c'est ce hangup, pas le `kill(-pid)`
///   lui-même, qui tue un job foreground en cours. Un job backgroundé n'est
///   jamais le groupe foreground du terminal, donc n'est jamais atteint par
///   ce hangup — vérifié empiriquement (`/proc/<pid>/stat`, champ pgrp)
///   avant d'écrire ce commentaire, pas une supposition.
///
/// Best-effort : une erreur (déjà mort) n'est pas remontée.
pub fn kill_process_group(child: &mut Box<dyn portable_pty::Child + Send + Sync>) {
    let pid = child.process_id();
    if let Some(pid) = pid {
        // tooling.sdd D3c — kill(2) sur pgid négatif (terminal.sdd §kill_process_group,
        // exemption SAFETY déjà portée) : négation d'un pid < INT_MAX (pid_max du pod),
        // le wrap/neg-overflow sont hors plage réaliste ; la correction exige des
        // branches d'erreur non contractées pour un cas impossible.
        #[allow(clippy::arithmetic_side_effects, clippy::cast_possible_wrap)]
        #[allow(unsafe_code)]
        // SAFETY: kill(2) sur pgid negatif — operation Unix standard, voir commentaire
        unsafe {
            // Safety: we only call libc::kill with a negative process group ID,
            // which is a standard Unix operation. The child process may already be
            // dead — that's handled by ignoring the return value.
            libc::kill(-(pid as libc::pid_t), libc::SIGKILL);
        }
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::auth::test_support;
    use crate::ws::ticket::TicketClaims;
    use crate::{AppState, build_app};
    use axum::body::Body;
    use axum::http::{Method, Request, StatusCode};
    use std::io::Write;
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tower::ServiceExt;

    fn make_state(test_name: &str) -> AppState {
        use crate::ws::ticket::TicketStore;

        let tmpdir =
            std::env::temp_dir().join(format!("vanyline-sandbox-terminal-test/{test_name}"));
        let sandbox_root = tmpdir.join("sandbox");

        std::fs::create_dir_all(&sandbox_root).unwrap();

        let config = Arc::new(test_support::test_config(&sandbox_root));
        let auth = test_support::auth_state(config.clone());

        let (fs_events, fs_flush) = crate::fs_push_channels();
        AppState {
            vscode: std::sync::Arc::new(crate::vscode::VsCode::new(&config)),
            health: crate::health::CodeHealth::new(config.clone()),
            jobs: Arc::new(crate::jobs::Jobs::new(Arc::clone(&config))),
            config,
            auth: Arc::new(auth),
            tickets: TicketStore::new(),
            lsp: std::sync::Arc::new(crate::lsp::LspManager::default()),
            fs_events,
            fs_flush,
        }
    }

    // Test 1: spawn_shell_writes_and_reads
    #[test]
    fn spawn_shell_writes_and_reads() {
        let state = make_state("pty_hello");

        // Spawn a fresh shell to ensure we start at a clean prompt.
        let (master, _child) = spawn_shell(&state.config.sandbox_root, PtySize::default())
            .expect("spawn_shell should succeed again");

        let mut reader = master.try_clone_reader().expect("should have a reader");
        let mut writer = master.take_writer().expect("should have a writer");

        writeln!(writer, "echo pty_hello\r").unwrap();

        // Read with timeout
        let start = std::time::Instant::now();
        let mut output = String::new();
        while start.elapsed().as_secs() < 10 {
            let mut buf: [u8; 4096] = [0; 4096];
            match reader.read(&mut buf) {
                Ok(0) => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    continue;
                }
                Ok(n) => {
                    output.push_str(&String::from_utf8_lossy(&buf[..n]));
                }
                Err(_) => break,
            }
            if output.contains("pty_hello") {
                break;
            }
            if start.elapsed().as_secs() >= 10 {
                break;
            }
        }

        assert!(
            output.contains("pty_hello"),
            "pty_hello not found in output: {}",
            output.lines().take(20).collect::<Vec<_>>().join("\n")
        );
    }

    /// Bloque jusqu'au premier octet reçu du PTY (le prompt initial de bash),
    /// ou jusqu'au timeout. Remplace un `sleep` fixe par une synchronisation
    /// réelle : le temps de démarrage de `bash` (fork/exec, rc file éventuel)
    /// varie avec la charge de la machine, un délai figé ne fait que déplacer
    /// le seuil de flakiness plutôt que l'éliminer. Volontairement PAS un
    /// `echo <marqueur>` suivi d'une attente du marqueur : le pty réécho les
    /// octets tapés indépendamment de leur exécution par bash (écho canonique
    /// du driver tty), donc un marqueur choisi par l'appelant se retrouverait
    /// dans sa propre frappe et le test ne synchroniserait sur rien de réel
    /// (piège constaté en pratique — la première version de ce helper faisait
    /// exactement ça). Attendre le tout premier octet, avant d'avoir rien
    /// tapé, n'a pas cette ambiguïté : bash n'écrit son prompt qu'une fois
    /// son initialisation terminée et son `read()` sur stdin effectivement
    /// bloquant.
    fn wait_for_shell_ready(reader: &mut (impl Read + ?Sized), timeout: std::time::Duration) {
        let start = std::time::Instant::now();
        let mut buf = [0u8; 4096];
        while start.elapsed() < timeout {
            match reader.read(&mut buf) {
                Ok(0) => std::thread::sleep(std::time::Duration::from_millis(20)),
                Ok(_) => return,
                Err(_) => break,
            }
        }
        panic!("timed out waiting for the shell's initial prompt");
    }

    // Test 2a: kill_process_group_kills_foreground_child — la garantie réelle.
    // Un job FOREGROUND (pas de `&`) meurt à la fermeture : la mort du leader
    // de session (le shell) déclenche un hangup noyau du terminal contrôlant,
    // qui SIGHUP le groupe de processus actuellement foreground.
    #[test]
    fn kill_process_group_kills_foreground_child() {
        let state = make_state("kill_fg_child");
        let marker = state.config.sandbox_root.join("_should_not_exist");

        let (master, mut child) = spawn_shell(&state.config.sandbox_root, PtySize::default())
            .expect("spawn_shell should succeed");

        let mut reader = master.try_clone_reader().expect("should have a reader");
        let mut writer = master.take_writer().expect("should have a writer");

        // Attendre le prompt initial élimine la variance de démarrage de bash
        // avant d'envoyer la vraie commande.
        wait_for_shell_ready(&mut reader, std::time::Duration::from_secs(10));

        // Job foreground : pas de `&`, le shell attend dessus.
        write!(writer, "sleep 2 && touch _should_not_exist\r\n").unwrap();

        // bash est déjà chaud (sondé ci-dessus) : le fork du job lui-même est
        // rapide et stable, une marge modeste suffit ici.
        std::thread::sleep(std::time::Duration::from_millis(300));

        kill_process_group(&mut child);

        // Drop les handles PTY pour accéder au marker depuis le process de test.
        drop(reader);
        drop(writer);
        drop(master);
        drop(child);

        // Laisser le temps au sleep+touch de se terminer (ou d'être tué).
        std::thread::sleep(std::time::Duration::from_secs(3));

        assert!(
            !marker.exists(),
            "marker file should not exist — foreground child killed via session-leader hangup"
        );
    }

    // Test 2b: detached_background_job_survives_by_design — comportement
    // Unix voulu, pas un manque. Un job explicitement backgroundé (`&`) a son
    // propre groupe de processus et n'est jamais le foreground du terminal :
    // ni le kill(-pgid) du shell, ni le hangup noyau qui suit sa mort ne
    // l'atteignent. C'est exactement ce qui permet à `nohup`/`disown` de
    // fonctionner ailleurs — un choix utilisateur qu'on n'a pas à juger ici.
    #[test]
    fn detached_background_job_survives_by_design() {
        let state = make_state("bg_survives");
        let marker = state.config.sandbox_root.join("_should_exist");

        let (master, mut child) = spawn_shell(&state.config.sandbox_root, PtySize::default())
            .expect("spawn_shell should succeed");

        let mut reader = master.try_clone_reader().expect("should have a reader");
        let mut writer = master.take_writer().expect("should have a writer");

        // Même synchronisation que le test jumeau ci-dessus.
        wait_for_shell_ready(&mut reader, std::time::Duration::from_secs(10));

        write!(writer, "(sleep 2 && touch _should_exist) &\r\n").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));

        kill_process_group(&mut child);

        drop(reader);
        drop(writer);
        drop(master);
        drop(child);

        std::thread::sleep(std::time::Duration::from_secs(3));

        assert!(
            marker.exists(),
            "backgrounded job should survive session close — deliberate Unix semantics, not a bug"
        );
        let _ = std::fs::remove_file(&marker);
    }

    // Test 3: resize_updates_pty_size
    #[test]
    fn resize_updates_pty_size() {
        let tmpdir = std::env::temp_dir().join("vanyline-sandbox-terminal-test/resize_pty_size");
        let sandbox_root = tmpdir.join("sandbox");
        std::fs::create_dir_all(&sandbox_root).unwrap();

        let config = Arc::new(test_support::test_config(&sandbox_root));
        let auth = test_support::auth_state(config.clone());

        let (fs_events, fs_flush) = crate::fs_push_channels();
        let state = AppState {
            vscode: std::sync::Arc::new(crate::vscode::VsCode::new(&config)),
            health: crate::health::CodeHealth::new(config.clone()),
            jobs: Arc::new(crate::jobs::Jobs::new(Arc::clone(&config))),
            config,
            auth: Arc::new(auth),
            tickets: crate::ws::ticket::TicketStore::new(),
            lsp: std::sync::Arc::new(crate::lsp::LspManager::default()),
            fs_events,
            fs_flush,
        };

        let (master, _child) = spawn_shell(&state.config.sandbox_root, PtySize::default())
            .expect("spawn_shell should succeed");

        // Resize to 40 rows × 100 cols.
        master
            .resize(PtySize {
                rows: 40,
                cols: 100,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("resize should succeed");

        let size = master.get_size().expect("get_size should succeed");
        assert_eq!(size.rows, 40, "rows should be 40");
        assert_eq!(size.cols, 100, "cols should be 100");
    }

    // Test 4: terminal_ticket_required — missing → 401, unknown → 401
    #[tokio::test]
    async fn terminal_ticket_required() {
        let state = make_state("ticket_terminal");
        let app = build_app(state);

        // No ticket → 401
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/ws/terminal")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "missing ticket → 401"
        );

        // Unknown ticket → 401
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri("/ws/terminal?ticket=unknown")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "unknown ticket → 401"
        );
    }

    // Test 5: spawn_shell_active_le_venv_du_cwd (feature python-support) —
    // overlay `.venv/` posé par spawn_shell depuis cwd (= sandbox_root). Le
    // marqueur distincteur : la frappe contient le NOM du script
    // (`vnl-term-marker`), jamais sa sortie `term-venv-ok` — celle-ci ne
    // peut provenir QUE de l'exécution rendue possible par l'overlay.
    #[test]
    fn spawn_shell_active_le_venv_du_cwd() {
        use std::os::unix::fs::PermissionsExt;

        let state = make_state("pty_venv");
        let root = &state.config.sandbox_root;
        let venv_bin = root.join(".venv").join("bin");
        std::fs::create_dir_all(&venv_bin).unwrap();
        std::fs::write(root.join(".venv").join("pyvenv.cfg"), "home = /usr/bin\n").unwrap();
        let script = venv_bin.join("vnl-term-marker");
        std::fs::write(&script, "#!/bin/sh\necho term-venv-ok\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();

        // Le `.venv` est créé AVANT le spawn : l'overlay doit être posé.
        let (master, _child) =
            spawn_shell(root, PtySize::default()).expect("spawn_shell should succeed");

        let mut reader = master.try_clone_reader().expect("should have a reader");
        let mut writer = master.take_writer().expect("should have a writer");

        wait_for_shell_ready(&mut reader, std::time::Duration::from_secs(10));

        // Résolution par `$VIRTUAL_ENV/bin/…` plutôt que par le PATH préfixé :
        // le nom nu exigerait que le PATH posé au spawn survive aux fichiers
        // d'init du shell — vrai sur l'image sandbox et les runners CI
        // (bashrc standard), faux sur la machine de dev dont le ~/.bashrc
        // source /etc/profile (qui RÉASSIGNE PATH sans $PATH). VIRTUAL_ENV,
        // elle, n'est touchée par aucun rc et ne peut venir que de l'overlay
        // : sans lui la frappe devient `/bin/vnl-term-marker` → échec. Le
        // aspect PATH-en-tête est couvert hermétiquement par `sh -c` ailleurs
        // (execute_envs_path_tete_de_LISTE + http tools_call_execute_command_
        // active_le_venv_du_workspace).
        write!(writer, "\"$VIRTUAL_ENV/bin/vnl-term-marker\"\r\n").unwrap();
        // Sécurité de terminaison (comme le test historique `echo`+lecture) :
        // si le marqueur n'apparaît jamais, `exit` provoque EOF/EIO sur le
        // master et la boucle se termine sur un échec d'assertion — pas un
        // blocage. Le marqueur, lui, doit arriver AVANT (bash exécute les
        // lignes dans l'ordre).
        write!(writer, "exit\r\n").unwrap();

        let start = std::time::Instant::now();
        let mut output = String::new();
        while start.elapsed().as_secs() < 10 {
            let mut buf: [u8; 4096] = [0; 4096];
            match reader.read(&mut buf) {
                Ok(0) => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    continue;
                }
                Ok(n) => {
                    output.push_str(&String::from_utf8_lossy(&buf[..n]));
                }
                Err(_) => break,
            }
            if output.contains("term-venv-ok") {
                break;
            }
        }

        assert!(
            output.contains("term-venv-ok"),
            "term-venv-ok not found in output: {}",
            output.lines().take(40).collect::<Vec<_>>().join("\n")
        );
    }

    // Test 6: spawn_shell_sans_venv_pas_de_VIRTUAL_ENV (feature
    // python-support) — pas de marqueur ⟹ pas d'overlay. Le `[]` lu ne peut
    // PAS provenir de la frappe : le texte tapé contient `$VIRTUAL_ENV`
    // (avec le `$`), jamais `[]` accolés.
    // Scenario: spawn_shell_annonce_un_terminal_couleur
    #[test]
    fn spawn_shell_annonce_un_terminal_couleur() {
        let state = make_state("pty_term");
        let (master, _child) = spawn_shell(&state.config.sandbox_root, PtySize::default())
            .expect("spawn_shell should succeed");

        let mut reader = master.try_clone_reader().expect("should have a reader");
        let mut writer = master.take_writer().expect("should have a writer");
        wait_for_shell_ready(&mut reader, std::time::Duration::from_secs(10));

        write!(writer, "echo \"[$TERM|$COLORTERM]\"\r\n").unwrap();
        write!(writer, "exit\r\n").unwrap();

        let attendu = "[xterm-256color|truecolor]";
        let start = std::time::Instant::now();
        let mut output = String::new();
        while start.elapsed().as_secs() < 10 && !output.contains(attendu) {
            let mut buf: [u8; 4096] = [0; 4096];
            match reader.read(&mut buf) {
                Ok(0) => std::thread::sleep(std::time::Duration::from_millis(50)),
                Ok(n) => output.push_str(&String::from_utf8_lossy(&buf[..n])),
                Err(_) => break,
            }
        }
        assert!(output.contains(attendu), "sortie : {output}");
    }

    // Nom de test imposé verbatim par la tâche 05 (`VIRTUAL_ENV` = nom de la
    // variable d'env) — d'où l'allow ciblé plutôt qu'un renommage.
    #[allow(non_snake_case)]
    #[test]
    fn spawn_shell_sans_venv_pas_de_VIRTUAL_ENV() {
        let state = make_state("pty_novenv");
        assert!(
            !state
                .config
                .sandbox_root
                .join(".venv")
                .join("pyvenv.cfg")
                .exists(),
            "préalable : pas de .venv dans ce sandbox_root"
        );

        let (master, _child) = spawn_shell(&state.config.sandbox_root, PtySize::default())
            .expect("spawn_shell should succeed");

        let mut reader = master.try_clone_reader().expect("should have a reader");
        let mut writer = master.take_writer().expect("should have a writer");

        wait_for_shell_ready(&mut reader, std::time::Duration::from_secs(10));

        write!(writer, "echo \"[$VIRTUAL_ENV]\"\r\n").unwrap();
        // Même sécurité de terminaison que le test jumeau ci-dessus.
        write!(writer, "exit\r\n").unwrap();

        let start = std::time::Instant::now();
        let mut output = String::new();
        while start.elapsed().as_secs() < 10 {
            let mut buf: [u8; 4096] = [0; 4096];
            match reader.read(&mut buf) {
                Ok(0) => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    continue;
                }
                Ok(n) => {
                    output.push_str(&String::from_utf8_lossy(&buf[..n]));
                }
                Err(_) => break,
            }
            if output.contains("[]") {
                break;
            }
        }

        assert!(
            output.contains("[]"),
            "empty VIRTUAL_ENV not found in output: {}",
            output.lines().take(40).collect::<Vec<_>>().join("\n")
        );
    }

    // ── Harnais de session WebSocket (terminal.sdd 0.2.0) ─────────────────────
    //
    // Le `Tasks` de la spec nomme `tokio-tungstenite` sur `TcpListener`, mais
    // aucune dépendance client WebSocket n'existe dans le crate et la tâche
    // 0.2.0 ne touche pas `Cargo.toml` : un client RFC 6455 minimal sur
    // `TcpStream` (handshake HTTP + codec de frames — entrantes masquées,
    // sortantes non masquées) est monté à la place, branché sur l'app réelle
    // (`build_app` + `axum::serve`, comme `main.rs`) sur un port éphémère,
    // avec un ticket émis directement par le `TicketStore`. Migration possible
    // vers `tokio-tungstenite` quand le harnais de la spec sera posé,
    // assertions inchangées.

    /// `Sec-WebSocket-Key` de l'exemple RFC 6455 §1.3 : 16 octets en base64,
    /// acceptés par le handshake du serveur tungstenite. Valeur figée — la clé
    /// ne sert qu'au handshake, sa réutilisation entre sessions n'est pas un
    /// problème.
    const WS_KEY: &str = "dGhlIHNhbXBsZSBub25jZQ==";

    /// Frame reçue du serveur (non masquées, RFC 6455 §5.1).
    enum Frame {
        /// Opcode `0x1`.
        Text(String),
        /// Opcode `0x2`.
        Binary(Vec<u8>),
        /// Opcode `0x8` : `(code, raison)` quand la payload les porte.
        Close(Option<(u16, String)>),
        /// Tout autre opcode (Ping/Pong/continuation…) : ignoré par le harnais.
        Other,
    }

    /// Monte l'app réelle (`build_app` + `axum::serve`, comme `main.rs`) sur un
    /// port éphémère et rend son adresse.
    async fn spawn_server(state: AppState) -> std::net::SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, build_app(state)).await.unwrap();
        });
        addr
    }

    /// Ouvre une session WS réelle sur `GET /ws/terminal?ticket=…` : handshake
    /// HTTP puis socket brute, prête pour les frames.
    async fn ws_connect(addr: std::net::SocketAddr, ticket: &str) -> TcpStream {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        let request = format!(
            "GET /ws/terminal?ticket={ticket} HTTP/1.1\r\n\
             Host: {addr}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: {WS_KEY}\r\n\
             Sec-WebSocket-Version: 13\r\n\
             \r\n"
        );
        stream.write_all(request.as_bytes()).await.unwrap();

        // Lecture des en-têtes jusqu'à la ligne vide de fin.
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        tokio::time::timeout(Duration::from_secs(5), async {
            while !head.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).await.unwrap();
                head.push(byte[0]);
            }
        })
        .await
        .expect("handshake timed out");
        let head = String::from_utf8_lossy(&head).into_owned();
        assert!(
            head.starts_with("HTTP/1.1 101"),
            "expected a 101 upgrade, got: {head}"
        );
        stream
    }

    /// Lit une frame du serveur. `None` sur EOF net.
    async fn read_frame(stream: &mut TcpStream) -> Option<Frame> {
        let mut hdr = [0u8; 2];
        match stream.read_exact(&mut hdr).await {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return None,
            Err(e) => panic!("WS read error: {e}"),
        }
        let opcode = hdr[0] & 0x0f;
        let mut len = u64::from(hdr[1] & 0x7f);
        match hdr[1] & 0x7f {
            126 => {
                let mut ext = [0u8; 2];
                stream.read_exact(&mut ext).await.unwrap();
                len = u64::from(u16::from_be_bytes(ext));
            }
            127 => {
                let mut ext = [0u8; 8];
                stream.read_exact(&mut ext).await.unwrap();
                len = u64::from_be_bytes(ext);
            }
            _ => {}
        }
        // Frames serveur non masquées (RFC 6455 §5.1) ; si un masque apparaissait
        // quand même, le retirer plutôt qu'échouer opaquement.
        let mask = if hdr[1] & 0x80 != 0 {
            let mut m = [0u8; 4];
            stream.read_exact(&mut m).await.unwrap();
            Some(m)
        } else {
            None
        };
        let mut payload = vec![0u8; usize::try_from(len).expect("frame length fits in usize")];
        stream.read_exact(&mut payload).await.unwrap();
        if let Some(m) = mask {
            for (i, b) in payload.iter_mut().enumerate() {
                *b ^= m[i & 3];
            }
        }
        Some(match opcode {
            0x1 => Frame::Text(String::from_utf8_lossy(&payload).into_owned()),
            0x2 => Frame::Binary(payload),
            0x8 => {
                if payload.len() >= 2 {
                    let code = u16::from_be_bytes([payload[0], payload[1]]);
                    let reason = String::from_utf8_lossy(&payload[2..]).into_owned();
                    Frame::Close(Some((code, reason)))
                } else {
                    Frame::Close(None)
                }
            }
            _ => Frame::Other,
        })
    }

    /// Lit la frame suivante avec un délai — une session qui accroche fait
    /// échouer le test au lieu de bloquer `cargo test` indéfiniment.
    async fn next_frame(stream: &mut TcpStream, after: Duration) -> Option<Frame> {
        tokio::time::timeout(after, read_frame(stream))
            .await
            .expect("timed out waiting for a WS frame")
    }

    /// Envoie une frame client masquée (obligatoire, RFC 6455 §5.1). Payloads
    /// du harnais toujours sous 126 octets (pas de longueur étendue).
    async fn send_frame(stream: &mut TcpStream, opcode: u8, payload: &[u8]) {
        assert!(
            payload.len() < 126,
            "harness: payloads under 126 bytes (got {})",
            payload.len()
        );
        let mask = [0x37u8, 0xfa, 0x21, 0x3d];
        let mut frame = Vec::with_capacity(payload.len().saturating_add(6));
        frame.push(0x80 | opcode);
        frame.push(0x80 | u8::try_from(payload.len()).expect("length < 126"));
        frame.extend_from_slice(&mask);
        for (i, b) in payload.iter().enumerate() {
            frame.push(b ^ mask[i & 3]);
        }
        stream.write_all(&frame).await.unwrap();
        stream.flush().await.unwrap();
    }

    /// Tape une ligne dans le terminal : frame **binaire** entrante = octets du
    /// stdin du PTY (le texte serait un JSON de contrôle, jamais du clavier).
    async fn type_line(stream: &mut TcpStream, line: &str) {
        send_frame(stream, 0x2, line.as_bytes()).await;
    }

    /// Attend la première frame de sortie (prompt initial de bash) —
    /// synchronisation réelle, même principe que `wait_for_shell_ready` : jamais
    /// de sommeil figé.
    async fn wait_for_prompt(stream: &mut TcpStream) {
        loop {
            match next_frame(stream, Duration::from_secs(10)).await {
                Some(Frame::Binary(b)) if !b.is_empty() => return,
                Some(Frame::Text(t)) if !t.is_empty() => return,
                Some(_) => {}
                None => panic!("EOF before the shell prompt"),
            }
        }
    }

    /// Ouvre une session WS réelle sur un `sandbox_root` temporaire frais et
    /// synchronise sur le prompt initial du shell.
    async fn open_session(test_name: &str) -> TcpStream {
        let state = make_state(test_name);
        let ticket = state.tickets.issue(TicketClaims {
            subject: test_support::TEST_OWNER.to_string(),
        });
        let addr = spawn_server(state).await;
        let mut ws = ws_connect(addr, &ticket).await;
        // `wait_for_prompt` a consommé la frame du prompt ; la socket rendue
        // est prête pour la frappe du test.
        wait_for_prompt(&mut ws).await;
        ws
    }

    // Scenario: exit ferme la session en le disant — volet 1 : `exit` simple.
    // Sur Linux la lecture du master rend EIO (EOF sur d'autres plateformes) :
    // la lectrice s'arrête, la boucle break, et la fin doit être annoncée.
    #[tokio::test]
    async fn exit_simple_ferme_la_session_en_le_disant() {
        let mut ws = open_session("exit_simple").await;
        type_line(&mut ws, "exit\r").await;

        // Tout ce qui arrive après `exit` : la sortie d'abord (l'écho canonique
        // du tty inclus), puis la fermeture annoncée.
        let mut output = String::new();
        let mut close: Option<(u16, String)> = None;
        loop {
            match next_frame(&mut ws, Duration::from_secs(10)).await {
                Some(Frame::Binary(b)) => output.push_str(&String::from_utf8_lossy(&b)),
                Some(Frame::Text(t)) => output.push_str(&t),
                Some(Frame::Close(c)) => {
                    close = c;
                    break;
                }
                Some(Frame::Other) => {}
                None => break,
            }
        }

        assert!(
            !output.is_empty(),
            "the client must receive output before the Close"
        );
        let (code, reason) = close.expect("the server must send a Close frame announcing the exit");
        assert_eq!(code, 1000, "Close code must be 1000 (normal), got {code}");
        assert_eq!(
            reason, "exit",
            "Close reason must be `exit`, got `{reason}`"
        );
    }

    // Scenario: exit ferme la session en le disant — volet 2 : `sleep 30 & exit`.
    // Le job d'arrière-plan retient le slave du PTY ouvert : pas d'EOF possible,
    // seule la sonde `try_wait` (toutes les 500 ms) peut constater la fin du
    // shell.
    #[tokio::test]
    async fn exit_avec_job_arriere_plan_ferme_la_session_en_le_disant() {
        let mut ws = open_session("exit_bg_job").await;
        type_line(&mut ws, "sleep 30 & exit\r").await;

        let mut output = String::new();
        let mut close: Option<(u16, String)> = None;
        loop {
            match next_frame(&mut ws, Duration::from_secs(10)).await {
                Some(Frame::Binary(b)) => output.push_str(&String::from_utf8_lossy(&b)),
                Some(Frame::Text(t)) => output.push_str(&t),
                Some(Frame::Close(c)) => {
                    close = c;
                    break;
                }
                Some(Frame::Other) => {}
                None => break,
            }
        }

        assert!(
            !output.is_empty(),
            "the client must receive output before the Close"
        );
        let (code, reason) = close.expect(
            "the server must send a Close frame announcing the exit even with a \
             background job holding the PTY open (try_wait probe)",
        );
        assert_eq!(code, 1000, "Close code must be 1000 (normal), got {code}");
        assert_eq!(
            reason, "exit",
            "Close reason must be `exit`, got `{reason}`"
        );
    }

    // Scenario: exit ferme la session en le disant — volet 3 : chemin sonde
    // `try_wait` (job détaché retenant le PTY ouvert, pas d'EOF possible), la
    // DERNIÈRE sortie écrite par le shell avant sa mort ne doit pas être perdue :
    // le client doit la recevoir avant la trame Close. Le volume est volontairement
    // très gros (~300 Mio, au-delà de la capacité du canal lecteur → relais en
    // NOMBRE de messages : 16384 × 16 Ki) pour qu'une partie de la queue soit
    // encore en route (tampon tty du noyau / chunk lu mais pas encore remis au
    // canal) au moment où la sonde constate la mort du shell — c'est la fenêtre
    // du correctif.
    //
    // Marqueur anti-auto-référence (piège documenté plus haut dans ce fichier) :
    // le marqueur de fin est construit par substitution de commande — la frappe
    // rééchoée par le tty contient `VNL-FIN-$(echo DE-SORTIE)` (littéral), jamais
    // la chaîne contiguë `VNL-FIN-DE-SORTIE` : sa présence en sortie ne peut donc
    // venir QUE de l'exécution de la dernière commande du shell.
    #[tokio::test]
    async fn derniere_sortie_sur_chemin_try_wait_n_est_pas_perdue() {
        // Le marqueur de fin est en queue de flux : on ne conserve qu'une fenêtre
        // glissante (plus grande que le marqueur, pour le cas d'un marqueur coupé en
        // deux frames) plutôt que 300 Mio en mémoire.
        const MARKER: &[u8] = b"VNL-FIN-DE-SORTIE";

        let mut ws = open_session("last_output_try_wait").await;

        type_line(
            &mut ws,
            "sleep 30 & head -c 300000000 /dev/zero; echo VNL-FIN-$(echo DE-SORTIE); exit\r",
        )
        .await;

        let mut tail: Vec<u8> = Vec::new();
        let mut seen = false;
        let mut close: Option<(u16, String)> = None;
        loop {
            match next_frame(&mut ws, Duration::from_secs(120)).await {
                Some(Frame::Binary(b)) => {
                    tail.extend_from_slice(&b);
                    if tail.len() > 8192 {
                        let cut = tail.len() - 8192;
                        tail.drain(..cut);
                    }
                    if tail.windows(MARKER.len()).any(|w| w == MARKER) {
                        seen = true;
                    }
                }
                Some(Frame::Text(t)) => {
                    if t.as_bytes().windows(MARKER.len()).any(|w| w == MARKER) {
                        seen = true;
                    }
                }
                Some(Frame::Close(c)) => {
                    close = c;
                    break;
                }
                Some(Frame::Other) => {}
                None => break,
            }
        }

        assert!(
            seen,
            "the last output written by the shell before exit must reach the \
             client before the Close (try_wait probe path)"
        );
        let (code, reason) = close.expect("the server must send a Close frame announcing the exit");
        assert_eq!(code, 1000, "Close code must be 1000 (normal), got {code}");
        assert_eq!(
            reason, "exit",
            "Close reason must be `exit`, got `{reason}`"
        );
    }

    // Non-régression : « toute autre fin (erreur, coupure) n'envoie pas cette
    // raison » — un Close du client termine la session par le même teardown que
    // toute fin de boucle (`kill_process_group`), mais ne doit PAS produire de
    // Close raison `exit` : cette raison est réservée à la fin du shell
    // lui-même. Test de non-régression qui fige un comportement déjà vrai (la
    // raison `exit` n'existait nulle part) — il passe d'emblée, c'est son rôle.
    #[tokio::test]
    async fn close_du_client_ne_recoit_pas_la_raison_exit() {
        let mut ws = open_session("client_close").await;

        // Frame Close du client (masquée, code 1000, raison `bye`).
        let mut payload = 1000u16.to_be_bytes().to_vec();
        payload.extend_from_slice(b"bye");
        send_frame(&mut ws, 0x8, &payload).await;

        // Lit tout ce que le serveur envoie encore, jusqu'à EOF ou silence :
        // aucune Close raison `exit` ne doit apparaître.
        let mut saw_exit_close = false;
        loop {
            match tokio::time::timeout(Duration::from_secs(2), read_frame(&mut ws)).await {
                Ok(Some(Frame::Close(Some((_, reason))))) if reason == "exit" => {
                    saw_exit_close = true;
                    break;
                }
                Ok(Some(_)) => {}
                Ok(None) | Err(_) => break,
            }
        }
        assert!(
            !saw_exit_close,
            "a client Close must not produce a Close 1000 with reason `exit`"
        );
    }
}
