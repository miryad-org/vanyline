//! `vnl-specdd-lsp` — serveur LSP stdio de navigation SpecDD/DSD.
//!
//! Construit dans la toolchain `node` comme `vnl-hadolint-lsp` (cf.
//! `dsd/sandbox/specdd.md` FR-7/FR-8 et `./specdd_lsp.sdd`). Le framing
//! `Content-Length` et le cycle de vie (boucle stdin, `exit`, EOF ⟹ `0`) sont
//! ceux de `vnl-hadolint-lsp` (`vanyline_sandbox::lsp::{FrameReader,
//! encode_message}`). La racine du serveur est le **répertoire courant** au
//! démarrage.
//!
//! Tâche « navigation » : répondre à `initialize`, `shutdown`,
//! `textDocument/documentSymbol`, `workspace/symbol`, `textDocument/definition`,
//! `textDocument/references`, `textDocument/hover` ; toute autre requête reçoit
//! `-32601`. Les symboles d'une spec sont la spec, ses sections, ses Scenarios et
//! ses tâches ; ceux d'un document DSD sont ses identifiants (`FR-n`, …). La
//! définition résout un chemin cité ou une référence `dsd/…#FR-n` ; les
//! références rendent ce qui cite le fichier sous le curseur ; le survol donne la
//! première ligne utile de la cible. **Aucun chemin hors de la racine n'est lu ni
//! rendu.**
//!
//! Tâche « diagnostics depuis la CLI » : `specdd lint --format json <fichier>`
//! est lancé (argv littéraux, jamais de shell) à l'ouverture (`didOpen`) et à
//! l'enregistrement (`didSave`) du document, et sa sortie est convertie en
//! notifications `textDocument/publishDiagnostics`. CLI absente, spawn en échec
//! ou sortie non-JSON : contribution vide (`[]`), aucune erreur — le serveur ne
//! meurt jamais à cause de la CLI. Le lint est borné à 30 s : au-delà le
//! process est tué, la contribution est vide et le serveur continue de répondre.
//!
//! La lecture des `.sdd` et des documents DSD vient de la crate feuille
//! `vanyline-specdd` (`sdd::parse`, `dsd::parse`) — source unique partagée avec la
//! sandbox ; ce binaire ne valide rien, il lit et navigue.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Mutex as AsyncMutex;

use vanyline_sandbox::lsp::{FrameReader, encode_message};
use vanyline_specdd::{dsd, sdd};

/// Limite de lecture d'un fichier : 2 Mio (même borne que `vanyline-specdd`).
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// Répertoires ignorés lors du parcours de l'espace de travail (artefacts de
/// build, dépôts git, dépendances) — jamais des specs.
const SKIP_DIRS: [&str; 3] = [".git", "node_modules", "target"];

/// État du serveur : racine (répertoire courant), buffers des documents ouverts,
/// stdout sous verrou asynchrone (une trame = un `write_all`, jamais entremêlée).
struct State {
    /// Racine du dépôt = répertoire courant au démarrage (canonnisé).
    root: PathBuf,
    /// Documents ouverts : uri → texte courant (buffer éditeur).
    docs: Mutex<HashMap<String, String>>,
    /// stdout sérialisé : l'atomicité de trame est assurée par ce verrou.
    stdout: AsyncMutex<tokio::io::Stdout>,
}

impl State {
    fn new() -> Self {
        let root = std::env::current_dir().map_or_else(
            |_| PathBuf::from("."),
            |dir| dir.canonicalize().unwrap_or(dir),
        );
        Self {
            root,
            docs: Mutex::new(HashMap::new()),
            stdout: AsyncMutex::new(tokio::io::stdout()),
        }
    }

    /// Accès aux buffers : une lock empoisonnée (un panic dans une section qui
    /// n'insère/retire que des entrées) garde la map intacte — on récupère
    /// l'intérieur plutôt que de propager (motif de la lib).
    fn docs(&self) -> std::sync::MutexGuard<'_, HashMap<String, String>> {
        self.docs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    async fn respond(&self, id: &Value, result: Value) {
        let msg = json!({"jsonrpc": "2.0", "id": id, "result": result});
        self.write_frame(&msg).await;
    }

    async fn respond_error(&self, id: &Value, code: i64, message: &str) {
        let msg = json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {"code": code, "message": message},
        });
        self.write_frame(&msg).await;
    }

    /// Une trame = un `write_all` encodé sous verrou stdout + flush.
    async fn write_frame(&self, msg: &Value) {
        let frame = encode_message(msg.to_string().as_bytes());
        let mut stdout = self.stdout.lock().await;
        if stdout.write_all(&frame).await.is_ok() {
            let _ = stdout.flush().await;
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let state = Arc::new(State::new());
    let mut stdin = tokio::io::stdin();
    let mut reader = FrameReader::new();
    let mut chunk = [0_u8; 8192];
    loop {
        match stdin.read(&mut chunk).await {
            // EOF ou erreur de lecture : fin de session (motif hadolint).
            Ok(0) | Err(_) => break,
            Ok(n) => {
                reader.push(&chunk[..n]);
                while let Some(frame) = reader.next_frame() {
                    if handle_frame(&state, &frame).await {
                        return ExitCode::SUCCESS;
                    }
                }
            }
        }
    }
    ExitCode::SUCCESS
}

/// Traite une trame décodée. `true` = la boucle principale doit rendre la main
/// (notification `exit`).
// tooling.sdd D3b — specdd_lsp.sdd Must : handle_frame est le dispatcheur unique
// des requêtes + notifications du contrat navigation ; le découper sortirait du
// contrat.
#[allow(clippy::too_many_lines)]
async fn handle_frame(state: &State, frame: &[u8]) -> bool {
    let Ok(msg) = serde_json::from_slice::<Value>(frame) else {
        return false; // trame non-JSON : ignorée (le flux n'est pas corrompu).
    };
    let Some(method) = msg.get("method").and_then(Value::as_str) else {
        return false; // réponse d'un tiers / trame sans méthode : rien à faire.
    };
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    let is_request = msg.get("id").is_some_and(|id| !id.is_null());

    if is_request {
        let id = msg.get("id").cloned().unwrap_or(Value::Null);
        match method {
            "initialize" => state.respond(&id, initialize_result()).await,
            "shutdown" => state.respond(&id, Value::Null).await,
            "textDocument/documentSymbol" => {
                state.respond(&id, document_symbol(state, &params)).await;
            }
            "workspace/symbol" => state.respond(&id, workspace_symbol(state, &params)).await,
            "textDocument/definition" => state.respond(&id, definition(state, &params)).await,
            "textDocument/references" => state.respond(&id, references(state, &params)).await,
            "textDocument/hover" => state.respond(&id, hover(state, &params)).await,
            // Toute autre requête : -32601 (réflexe défensif du contrat).
            _ => state.respond_error(&id, -32601, "Method not found").await,
        }
        return false;
    }

    match method {
        "exit" => true,
        "textDocument/didOpen" => {
            did_open(state, &params).await;
            false
        }
        "textDocument/didSave" => {
            did_save(state, &params).await;
            false
        }
        "textDocument/didChange" => {
            did_change(state, &params);
            false
        }
        "textDocument/didClose" => {
            did_close(state, &params);
            false
        }
        // `initialized`, `$/…` et toute autre notification : ignorées.
        _ => false,
    }
}

/// Résultat de `initialize` : capacités de navigation + identité du serveur.
/// `textDocumentSync.save` est annoncé : les diagnostics sont republiés à
/// chaque enregistrement (tâche « diagnostics depuis la CLI »).
fn initialize_result() -> Value {
    json!({
        "capabilities": {
            "textDocumentSync": {
                "openClose": true,
                "change": 2,
                "save": {"includeText": false}
            },
            "documentSymbolProvider": true,
            "workspaceSymbolProvider": true,
            "definitionProvider": true,
            "referencesProvider": true,
            "hoverProvider": true
        },
        "serverInfo": {
            "name": "vnl-specdd-lsp",
            "version": env!("CARGO_PKG_VERSION"),
        },
    })
}

// ── Doc-sync (cycle de vie de `vnl-hadolint-lsp`) ────────────────────────────

async fn did_open(state: &State, params: &Value) {
    let Some(uri) = text_document_uri(params) else {
        return;
    };
    let text = params
        .get("textDocument")
        .and_then(|td| td.get("text"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    state.docs().insert(uri.to_string(), text.to_string());
    lint_and_publish(state, uri).await;
}

/// `textDocument/didSave` : le fichier sur disque vient d'être écrit par
/// l'éditeur — relint de la CLI et republication. Le buffer n'est pas modifié
/// (`save.includeText` est faux : aucun texte à appliquer).
async fn did_save(state: &State, params: &Value) {
    let Some(uri) = text_document_uri(params) else {
        return;
    };
    lint_and_publish(state, uri).await;
}

fn did_close(state: &State, params: &Value) {
    let Some(uri) = text_document_uri(params) else {
        return;
    };
    let mut docs = state.docs();
    docs.remove(uri);
}

fn did_change(state: &State, params: &Value) {
    let Some(uri) = text_document_uri(params) else {
        return;
    };
    let empty: Vec<Value> = Vec::new();
    let changes = params
        .get("contentChanges")
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    let mut docs = state.docs();
    // URI jamais ouvert : notification orpheline, ignorée (motif hadolint).
    let Some(text) = docs.get_mut(uri) else {
        return;
    };
    apply_content_changes(text, changes);
}

fn text_document_uri(params: &Value) -> Option<&str> {
    params
        .get("textDocument")
        .and_then(|td| td.get("uri"))
        .and_then(Value::as_str)
}

/// Applique les `contentChanges` LSP dans `text`, dans l'ordre (logique de
/// `vnl-hadolint-lsp` : sans `range` = remplacement total ; avec `range` = édit
/// incrémental borné, positions en unités UTF-16 clamppées, jamais de panique).
fn apply_content_changes(text: &mut String, changes: &[Value]) {
    for change in changes {
        let Some(new_text) = change.get("text").and_then(Value::as_str) else {
            continue;
        };
        let range = match change.get("range") {
            Some(range) if !range.is_null() => range,
            _ => {
                *text = new_text.to_string();
                continue;
            }
        };
        let Some(start) = range_position(range.get("start")) else {
            continue;
        };
        let Some(end) = range_position(range.get("end")) else {
            continue;
        };
        let (start, end) = (
            utf16_offset(text, start.0, start.1),
            utf16_offset(text, end.0, end.1),
        );
        let (start, end) = if start <= end {
            (start, end)
        } else {
            (end, start)
        };
        text.replace_range(start..end, new_text);
    }
}

/// `(line, character)` d'un `Position` LSP (0-based, colonnes en unités UTF-16) ;
/// `None` si la structure est malformée.
fn range_position(value: Option<&Value>) -> Option<(i64, i64)> {
    let pos = value?.as_object()?;
    let line = pos.get("line")?.as_i64()?;
    let character = pos.get("character")?.as_i64()?;
    Some((line, character))
}

/// Offset OCTET dans `text` de la position LSP `(line, character)` : lignes et
/// colonnes clamppées aux bornes, `character` en unités UTF-16.
fn utf16_offset(text: &str, line: i64, character: i64) -> usize {
    let mut starts = vec![0_usize];
    for (idx, ch) in text.char_indices() {
        if ch == '\n' {
            starts.push(idx.saturating_add(1));
        }
    }
    let line_idx = usize::try_from(line)
        .unwrap_or(0)
        .min(starts.len().saturating_sub(1));
    let line_str = &text[starts[line_idx]..];
    let line_len = line_str.find('\n').unwrap_or(line_str.len());
    let target = usize::try_from(character).unwrap_or(0);
    let mut units = 0_usize;
    let mut bytes = 0_usize;
    for ch in line_str[..line_len].chars() {
        if units.saturating_add(ch.len_utf16()) > target {
            break;
        }
        units = units.saturating_add(ch.len_utf16());
        bytes = bytes.saturating_add(ch.len_utf8());
    }
    starts[line_idx].saturating_add(bytes)
}

// ── Diagnostics : `specdd lint --format json` ────────────────────────────────

/// Lance la CLI sur le fichier du document et publie les diagnostics convertis
/// (`textDocument/publishDiagnostics`). Dégradation silencieuse — le serveur ne
/// meurt JAMAIS à cause de la CLI : chemin hors racine, CLI absente, spawn en
/// échec, code de sortie non nul (normal : `ok: false` ⟹ exit 1) ou sortie
/// non-JSON ⟹ contribution vide `[]`, publiée quand même — jamais de silence
/// après un déclencheur, jamais d'erreur remontée au client.
async fn lint_and_publish(state: &State, uri: &str) {
    let diagnostics = lint_document(state, uri).await.unwrap_or_default();
    let msg = json!({
        "jsonrpc": "2.0",
        "method": "textDocument/publishDiagnostics",
        "params": {"uri": uri, "diagnostics": diagnostics},
    });
    state.write_frame(&msg).await;
}

/// Bornes de `specdd lint` (spec : `./specdd_lsp.sdd`, Must : « borné à 30 s :
/// au-delà il est tué, aucun diagnostic, et le serveur continue de répondre »).
const LINT_TIMEOUT: Duration = Duration::from_secs(30);

/// `specdd lint --format json <fichier>` — argv littéraux (résolution par
/// `PATH`, jamais de shell, aucune valeur LSP interpolée), cwd = racine — puis
/// conversion de sa sortie. `None` = rien à linté (cible hors racine) ou CLI
/// injoignable / sortie inexploitable : la contribution vide.
async fn lint_document(state: &State, uri: &str) -> Option<Vec<Value>> {
    lint_document_with(state, uri, LINT_TIMEOUT, "specdd").await
}

/// [`lint_document`] avec délai et binaire injectés — le binaire de production
/// est `specdd` (résolu par `PATH`) et le délai [`LINT_TIMEOUT`] ; l'injection
/// sert aux tests unitaires (faux CLI à chemin absolu, délai court). Au-delà
/// du délai le process est TUE (`kill_on_drop`) et la contribution est vide :
/// aucun diagnostic, le serveur continue de répondre (spec
/// `./specdd_lsp.sdd`, Must).
async fn lint_document_with(
    state: &State,
    uri: &str,
    timeout: Duration,
    bin: &str,
) -> Option<Vec<Value>> {
    let path = lint_target(state, uri)?;
    // `stdout`/`stderr` en PIPES explicites : `wait_with_output` lit les pipes
    // existants — un spawn hérité rendrait une sortie vide (motif du
    // `Command::output()` d'avant, qui les posait lui-même).
    let child = tokio::process::Command::new(bin)
        .arg("lint")
        .arg("--format")
        .arg("json")
        .arg(&path)
        .current_dir(&state.root)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let output = tokio::time::timeout(timeout, child.wait_with_output())
        .await
        .ok()?
        .ok()?;
    let stdout: Value = serde_json::from_slice(&output.stdout).ok()?;
    let text = state.docs().get(uri).cloned();
    Some(convert_diagnostics(&stdout, text.as_deref()))
}

/// Fichier à linté : la cible de l'URI **dans la racine** (canonicalisée) —
/// aucun chemin hors de la racine n'est lu par la CLI. `None` si l'URI ne
/// résout pas dans la racine.
fn lint_target(state: &State, uri: &str) -> Option<PathBuf> {
    let path = uri_to_path(uri)?;
    let normalized = normalize(&path);
    if !normalized.starts_with(&state.root) {
        return None;
    }
    let canonical = normalized.canonicalize().unwrap_or(normalized);
    if !canonical.starts_with(&state.root) {
        return None;
    }
    Some(canonical)
}

/// Diagnostics LSP de la sortie `specdd lint --format json` : chaque entrée de
/// `directories[*].specs[*].diagnostics` est convertie. La CLI ciblée sur un
/// fichier ne rend que ses diagnostics — pas de filtrage par chemin.
fn convert_diagnostics(output: &Value, text: Option<&str>) -> Vec<Value> {
    let mut out = Vec::new();
    let Some(directories) = output.get("directories").and_then(Value::as_array) else {
        return out;
    };
    for directory in directories {
        let Some(specs) = directory.get("specs").and_then(Value::as_array) else {
            continue;
        };
        for spec in specs {
            let Some(diagnostics) = spec.get("diagnostics").and_then(Value::as_array) else {
                continue;
            };
            for diagnostic in diagnostics {
                out.push(diagnostic_value(diagnostic, text));
            }
        }
    }
    out
}

/// Diagnostic LSP d'une entrée de la CLI : `lineNumber` 1-based ⟹ range
/// 0-based (ligne clampée au document du buffer, fin de range = fin de ligne en
/// unités UTF-16 ; `lineNumber` absent ⟹ ligne 1), sévérités `error`⟹1,
/// `warning`⟹2, tout le reste⟹3 ; `code` verbatim s'il est une chaîne ;
/// `source` = `"specdd"` ; `message` absent ⟹ chaîne vide.
fn diagnostic_value(diagnostic: &Value, text: Option<&str>) -> Value {
    let message = diagnostic
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let line = diagnostic
        .get("lineNumber")
        .and_then(Value::as_i64)
        .unwrap_or(1);
    let line0 = usize::try_from(line.saturating_sub(1)).unwrap_or(0);
    let (line0, end_character) = match text {
        Some(text) => {
            let line0 = line0.min(text.lines().count().saturating_sub(1));
            (line0, line_utf16_len(text, line0))
        }
        None => (line0, 0),
    };
    let severity = match diagnostic.get("severity").and_then(Value::as_str) {
        Some("error") => 1,
        Some("warning") => 2,
        _ => 3,
    };
    let mut value = json!({
        "range": {
            "start": {"line": line0, "character": 0},
            "end": {"line": line0, "character": end_character},
        },
        "severity": severity,
        "source": "specdd",
        "message": message,
    });
    if let Some(code) = diagnostic.get("code").and_then(Value::as_str) {
        value["code"] = json!(code);
    }
    value
}

/// Longueur en unités UTF-16 de la ligne `line0` (0-based) ; 0 si hors
/// document.
fn line_utf16_len(text: &str, line0: usize) -> usize {
    text.lines()
        .nth(line0)
        .map_or(0, |line| line.encode_utf16().count())
}

// ── Symboles ─────────────────────────────────────────────────────────────────

fn document_symbol(state: &State, params: &Value) -> Value {
    let Some(uri) = text_document_uri(params) else {
        return json!([]);
    };
    let Some(text) = doc_text(state, uri) else {
        return json!([]);
    };
    let is_sdd = uri_to_path(uri)
        .as_deref()
        .and_then(is_sdd_path)
        .unwrap_or(false);
    json!(symbolize(&text, is_sdd))
}

fn workspace_symbol(state: &State, params: &Value) -> Value {
    let query = params
        .get("query")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_lowercase();
    let mut results = Vec::new();
    for file in scan_workspace(&state.root) {
        let is_sdd = is_sdd_path(&file.path).unwrap_or(false);
        for symbol in symbolize(&file.text, is_sdd) {
            let matches = symbol["name"]
                .as_str()
                .unwrap_or_default()
                .to_lowercase()
                .contains(&query);
            if matches {
                results.push(json!({
                    "name": symbol["name"],
                    "kind": symbol["kind"],
                    "location": {
                        "uri": path_to_uri(&file.path),
                        "range": symbol["range"],
                    },
                }));
            }
        }
    }
    json!(results)
}

/// Symboles d'un document : une spec (`.sdd`) rend la spec, ses sections, ses
/// Scenarios et ses tâches ; un document DSD rend ses identifiants.
fn symbolize(text: &str, is_sdd: bool) -> Vec<Value> {
    if is_sdd {
        symbolize_sdd(text)
    } else {
        symbolize_dsd(text)
    }
}

fn symbolize_sdd(text: &str) -> Vec<Value> {
    let doc = sdd::parse(text);
    let mut symbols = Vec::new();
    let line_count = text.lines().count();
    let title = doc.title.clone().unwrap_or_default();
    symbols.push(symbol_value(&title, 1, 0, line_count.saturating_sub(1)));
    for section in &doc.sections {
        let line0 = section.line.saturating_sub(1);
        symbols.push(symbol_value(&section.name, 2, line0, line0));
    }
    for scenario in &doc.scenarios {
        let line0 = scenario.line.saturating_sub(1);
        symbols.push(symbol_value(&scenario.name, 12, line0, line0));
    }
    for task in &doc.tasks {
        let line0 = task.line.saturating_sub(1);
        symbols.push(symbol_value(&task.text, 8, line0, line0));
    }
    symbols
}

fn symbolize_dsd(text: &str) -> Vec<Value> {
    let doc = dsd::parse(text);
    doc.ids
        .iter()
        .map(|id| {
            let line0 = id.line.saturating_sub(1);
            symbol_value(&id.id, 14, line0, line0)
        })
        .collect()
}

fn symbol_value(name: &str, kind: i64, start_line: usize, end_line: usize) -> Value {
    json!({
        "name": name,
        "kind": kind,
        "range": {
            "start": {"line": start_line, "character": 0},
            "end": {"line": end_line, "character": 0},
        },
        "selectionRange": {
            "start": {"line": start_line, "character": 0},
            "end": {"line": start_line, "character": 0},
        },
    })
}

// ── Navigation : définition, références, survol ──────────────────────────────

fn definition(state: &State, params: &Value) -> Value {
    let Some(resolved) = resolve_cursor(state, params) else {
        return json!([]);
    };
    let Some(target_text) = read_limited(&resolved.target) else {
        return json!([]);
    };
    let (line0, content) = target_line(&target_text, &resolved.target, resolved.anchor.as_deref());
    json!([{
        "uri": path_to_uri(&resolved.target),
        "range": {
            "start": {"line": line0, "character": 0},
            "end": {"line": line0, "character": content.encode_utf16().count()},
        },
    }])
}

fn references(state: &State, params: &Value) -> Value {
    let Some(resolved) = resolve_cursor(state, params) else {
        return json!([]);
    };
    let include_declaration = params
        .get("context")
        .and_then(|context| context.get("includeDeclaration"))
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let source_uri = path_to_uri(&resolved.source);

    let mut locations = Vec::new();
    for file in scan_workspace(&state.root) {
        let file_uri = path_to_uri(&file.path);
        if !include_declaration && file_uri == source_uri {
            continue;
        }
        for (index, line_text) in file.text.split('\n').enumerate() {
            let cites = tokens_in(line_text).iter().any(|token| {
                let (path_part, _) = split_anchor(token);
                resolve_target(&state.root, Some(&file.path), path_part)
                    .is_some_and(|target| target == resolved.target)
            });
            if cites {
                locations.push(json!({
                    "uri": file_uri,
                    "range": {
                        "start": {"line": index, "character": 0},
                        "end": {"line": index, "character": 0},
                    },
                }));
            }
        }
    }
    json!(locations)
}

fn hover(state: &State, params: &Value) -> Value {
    let Some(resolved) = resolve_cursor(state, params) else {
        return json!(Value::Null);
    };
    let Some(target_text) = read_limited(&resolved.target) else {
        return json!(Value::Null);
    };
    let (line0, content) = target_line(&target_text, &resolved.target, resolved.anchor.as_deref());
    let value = format!(
        "`{token}` — ligne {line}\n\n```specdd\n{content}\n```",
        token = resolved.token,
        line = line0.saturating_add(1),
    );
    json!({"contents": {"kind": "markdown", "value": value}})
}

/// Cible résolue sous le curseur.
struct Resolved {
    /// Jeton tel que cité sous le curseur.
    token: String,
    /// Fichier cible (canonicalisé, garanti dans la racine).
    target: PathBuf,
    /// Source du document courant (pour comparer les URIs en références).
    source: PathBuf,
    /// Ancre `#FR-n` éventuelle.
    anchor: Option<String>,
}

/// Lit le jeton sous le curseur et résout sa cible (fichier dans la racine +
/// ancre). `None` si le jeton n'est pas un chemin ou si la cible est hors racine.
fn resolve_cursor(state: &State, params: &Value) -> Option<Resolved> {
    let uri = text_document_uri(params)?;
    let (line, character) = position(params)?;
    let text = doc_text(state, uri)?;
    let token = token_at(&text, line, character)?;
    let (path_part, anchor) = split_anchor(&token);
    let source = uri_to_path(uri)?;
    let target = resolve_target(&state.root, Some(&source), path_part)?;
    let anchor = anchor.map(str::to_string);
    Some(Resolved {
        token,
        target,
        source,
        anchor,
    })
}

fn position(params: &Value) -> Option<(i64, i64)> {
    let pos = params.get("position")?;
    let line = pos.get("line")?.as_i64()?;
    let character = pos.get("character")?.as_i64()?;
    Some((line, character))
}

/// Jeton maximal (caractères de jeton) contenant la position `(line, character)`,
/// `character` compté en unités UTF-16. `None` si le curseur ne touche aucun
/// jeton.
fn token_at(text: &str, line: i64, character: i64) -> Option<String> {
    let lines: Vec<&str> = text.split('\n').collect();
    let line_idx = usize::try_from(line)
        .unwrap_or(0)
        .min(lines.len().saturating_sub(1));
    let line_text = lines[line_idx];
    let bytes = line_text.as_bytes();
    let target = usize::try_from(character).unwrap_or(0);
    let mut units = 0_usize;
    let mut cursor = 0_usize;
    for ch in line_text.chars() {
        if units >= target {
            break;
        }
        units = units.saturating_add(ch.len_utf16());
        cursor = cursor.saturating_add(ch.len_utf8());
    }
    let cursor = cursor.min(bytes.len());
    let mut start = cursor;
    while start > 0 && is_token_byte(bytes[start.saturating_sub(1)]) {
        start = start.saturating_sub(1);
    }
    let mut end = cursor;
    while end < bytes.len() && is_token_byte(bytes[end]) {
        end = end.saturating_add(1);
    }
    if start == end {
        return None;
    }
    Some(line_text[start..end].to_string())
}

/// Sépare un jeton en (chemin, ancre) à la première `#` ; l'ancre est `None` si
/// vide ou absente.
fn split_anchor(token: &str) -> (&str, Option<&str>) {
    match token.split_once('#') {
        Some((path, anchor)) if !anchor.is_empty() => (path, Some(anchor)),
        _ => (token, None),
    }
}

/// Un jeton désigne un chemin s'il contient `/`, ou commence par `.` ou `/`
/// (formes citées par `SpecDD` : `dsd/…`, `./…`, `../…`, `/absolu`).
fn is_path_like(token: &str) -> bool {
    token.contains('/') || token.starts_with('.') || token.starts_with('/')
}

/// Résout la partie chemin d'un jeton en un fichier **dans la racine** :
/// `/absolu` et les chemins relatifs sont jointes à la racine ou au répertoire
/// du document, normalisés (`.`/`..`), puis garantis dans la racine (lexicalement
/// puis par canonisation s'il existe). `None` si le jeton n'est pas un chemin ou
/// si la cible sort de la racine — aucun chemin hors racine n'est rendu.
fn resolve_target(root: &Path, source: Option<&Path>, path_part: &str) -> Option<PathBuf> {
    if path_part.is_empty() || !is_path_like(path_part) {
        return None;
    }
    let candidate = if let Some(stripped) = path_part.strip_prefix('/') {
        root.join(stripped)
    } else {
        let base = source.and_then(Path::parent).unwrap_or(root);
        base.join(path_part)
    };
    let normalized = normalize(&candidate);
    if !normalized.starts_with(root) {
        return None;
    }
    let canonical = normalized
        .canonicalize()
        .unwrap_or_else(|_| normalized.clone());
    if !canonical.starts_with(root) {
        return None;
    }
    Some(canonical)
}

/// Normalisation lexicale d'un chemin : résout les composants `.` et `..`.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => out.push(prefix.as_os_str()),
            Component::RootDir => out.push(Component::RootDir.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(segment) => out.push(segment),
        }
    }
    out
}

/// Ligne cible d'un fichier pour une ancre éventuelle : l'identifiant DSD
/// (`FR-n`), la tâche `#n` ou la section nommée d'une spec ; sinon la première
/// ligne utile. Rend `(ligne 0-based, contenu)`.
fn target_line(text: &str, path: &Path, anchor: Option<&str>) -> (usize, String) {
    let Some(anchor) = anchor else {
        return first_useful_line(text);
    };
    if is_sdd_path(path).unwrap_or(false) {
        let doc = sdd::parse(text);
        let wanted = format!("#{anchor}");
        let line0 = doc
            .tasks
            .iter()
            .find(|task| task.id.as_deref() == Some(wanted.as_str()))
            .map(|task| task.line.saturating_sub(1))
            .or_else(|| {
                doc.sections
                    .iter()
                    .find(|section| section.name == anchor)
                    .map(|section| section.line.saturating_sub(1))
            });
        if let Some(line0) = line0 {
            return (line0, line_content(text, line0));
        }
    } else {
        let doc = dsd::parse(text);
        if let Some(id) = doc.ids.iter().find(|id| id.id == anchor) {
            let line0 = id.line.saturating_sub(1);
            return (line0, line_content(text, line0));
        }
    }
    first_useful_line(text)
}

/// Première ligne non vide (après trim) : `(index 0-based, contenu)`.
fn first_useful_line(text: &str) -> (usize, String) {
    for (index, line) in text.lines().enumerate() {
        if !line.trim().is_empty() {
            return (index, line.to_string());
        }
    }
    (0, String::new())
}

fn line_content(text: &str, line0: usize) -> String {
    text.lines().nth(line0).unwrap_or_default().to_string()
}

// ── Espace de travail : parcours et lecture ──────────────────────────────────

/// Fichier du dépôt relevé par [`scan_workspace`].
struct ScannedFile {
    path: PathBuf,
    text: String,
}

/// Liste les `.sdd` et les documents DSD (`dsd/**/*.md`) sous `root`, lus (≤
/// [`MAX_FILE_BYTES`]). Les liens symboliques sortant de la racine et les
/// répertoires [`SKIP_DIRS`] sont ignorés — aucun chemin hors racine n'est lu.
fn scan_workspace(root: &Path) -> Vec<ScannedFile> {
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort_by(|left, right| left.path.cmp(&right.path));
    out
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<ScannedFile>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if SKIP_DIRS.contains(&name.as_str()) {
            continue;
        }
        // `DirEntry::file_type` ne suit PAS les liens symboliques : le
        // parcours n'en suit aucun (spec `./specdd_lsp.sdd`, Must) — une
        // boucle `loop -> .` ne multiplie pas les symboles et un fichier
        // n'est lu qu'une fois (les fichiers réellement liés sont atteints
        // par leur chemin réel). Les répertoires RÉELS sont descendus
        // (Scenario « les specs des sous-dossiers sont vues ») ; les liens
        // vers des répertoires, eux, ne sont jamais suivis.
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            walk(root, &entry.path(), out);
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        let path = entry.path();
        let canonical = path.canonicalize().unwrap_or_else(|_| path.clone());
        if !canonical.starts_with(root) {
            continue;
        }
        if let Some(text) = read_spec_file(&canonical) {
            out.push(ScannedFile {
                path: canonical,
                text,
            });
        }
    }
}

/// Lit un fichier s'il est une spec (`.sdd`) ou un document DSD (`dsd/**/*.md`).
fn read_spec_file(path: &Path) -> Option<String> {
    let extension = path.extension()?.to_str()?;
    let is_sdd = is_sdd_path(path).unwrap_or(false);
    let is_dsd = extension.eq_ignore_ascii_case("md") && under_dsd(path);
    if !is_sdd && !is_dsd {
        return None;
    }
    read_limited(path)
}

fn is_sdd_path(path: &Path) -> Option<bool> {
    path.extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.eq_ignore_ascii_case("sdd"))
}

/// Le chemin traverse un répertoire `dsd/`.
fn under_dsd(path: &Path) -> bool {
    path.components()
        .any(|component| component.as_os_str() == "dsd")
}

/// Lit un fichier borné à [`MAX_FILE_BYTES`], en UTF-8.
fn read_limited(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > MAX_FILE_BYTES {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// Texte d'un document : buffer éditeur s'il est ouvert, sinon lecture disque —
/// uniquement si le fichier est dans la racine (aucun chemin hors racine n'est
/// lu).
fn doc_text(state: &State, uri: &str) -> Option<String> {
    if let Some(text) = state.docs().get(uri) {
        return Some(text.clone());
    }
    let path = uri_to_path(uri)?;
    let canonical = path.canonicalize().ok()?;
    if !canonical.starts_with(&state.root) {
        return None;
    }
    read_limited(&canonical)
}

/// Chemin d'un URI `file://` (décodage percent minimal).
fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let mut bytes: Vec<u8> = Vec::with_capacity(rest.len());
    let mut chars = rest.chars();
    while let Some(ch) = chars.next() {
        if ch == '%' {
            let high = chars.next()?;
            let low = chars.next()?;
            let hex = [high, low];
            let hex = String::from_iter(hex);
            bytes.push(u8::from_str_radix(&hex, 16).ok()?);
        } else {
            let mut buf = [0_u8; 4];
            bytes.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
        }
    }
    Some(PathBuf::from(String::from_utf8_lossy(&bytes).into_owned()))
}

/// URI `file://` d'un chemin (format symétrique de [`uri_to_path`]).
fn path_to_uri(path: &Path) -> String {
    format!("file://{}", path.display())
}

/// Un octet de jeton : alphanumérique ASCII ou `.` `/` `_` `-` `#` (mêmes
/// caractères que le tokenizer de `vanyline-specdd`).
fn is_token_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'/' | b'_' | b'-' | b'#')
}

/// Un caractère de jeton (variante `char` de [`is_token_byte`]).
fn is_token_char(ch: char) -> bool {
    matches!(
        ch,
        'a'..='z' | 'A'..='Z' | '0'..='9' | '.' | '/' | '_' | '-' | '#'
    )
}

/// Jetons d'une ligne (runs maximaux de caractères de jeton).
fn tokens_in(line: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    for ch in line.chars() {
        if is_token_char(ch) {
            current.push(ch);
        } else if !current.is_empty() {
            tokens.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::assert_is_empty
    )]

    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// État de test sur une racine temporaire donnée (`State::new` prend le
    /// cwd ; les tests unitaires injectent leur racine).
    fn state_on(root: &Path) -> State {
        State {
            root: root.to_path_buf(),
            docs: Mutex::new(HashMap::new()),
            stdout: AsyncMutex::new(tokio::io::stdout()),
        }
    }

    /// Sortie JSON valide d'une CLI simulée : une erreur ligne 1.
    const FAKE_LINT_JSON: &str = r#"{"directories":[{"specs":[{"diagnostics":[{"lineNumber":1,"message":"Section inconnue","severity":"error"}]}]}]}"#;

    /// Faux `specdd` : journalise son PID dans `<root>/pid`, dort
    /// `<secs>` secondes puis rend [`FAKE_LINT_JSON`].
    fn write_slow_fake_cli(root: &Path, secs: u32) -> PathBuf {
        let script = root.join("faux-specdd");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\necho $$ > \"{}/pid\"\nsleep {secs}\nprintf '%s' '{FAKE_LINT_JSON}'\n",
                root.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        script
    }

    /// Faux `specdd` rapide : rend [`FAKE_LINT_JSON`] sans dormir.
    fn write_fast_fake_cli(root: &Path) -> PathBuf {
        let script = root.join("faux-specdd-rapide");
        std::fs::write(
            &script,
            format!("#!/bin/sh\nprintf '%s' '{FAKE_LINT_JSON}'\n"),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        script
    }

    /// Le process `pid` est-il vivant ? `/proc/{pid}/stat` absent (process
    /// parti) ou état `Z` (zombie — tué, pas encore reacqué) ⟹ mort.
    fn process_vivant(pid: &str) -> bool {
        match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            Ok(stat) => stat
                .rsplit_once(')')
                .is_some_and(|(_, rest)| !rest.starts_with('Z')),
            Err(_) => false,
        }
    }

    /// Must : `specdd lint` est borné — au-delà du délai il est TUÉ, aucun
    /// diagnostic (`None` ⟹ contribution vide publiée). Faux CLI qui dort
    /// 30 s, délai injecté de 200 ms.
    #[tokio::test]
    async fn lint_tue_apres_le_delai_aucun_diagnostic() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let cli = write_slow_fake_cli(&root, 3);
        std::fs::write(root.join("x.sdd"), "Spec: X\n").unwrap();
        let state = state_on(&root);
        let uri = format!("file://{}", root.join("x.sdd").display());

        let rendu = lint_document_with(
            &state,
            &uri,
            Duration::from_millis(200),
            cli.to_str().unwrap(),
        )
        .await;
        assert!(
            rendu.is_none(),
            "au-delà du délai, aucun diagnostic : {rendu:?}"
        );

        // Le process est tué : PID mort (parti ou zombie) sous 2 s.
        let pid = std::fs::read_to_string(root.join("pid")).expect("PID journalisé");
        let pid = pid.trim().to_string();
        let mut mort = false;
        for _ in 0..20 {
            if !process_vivant(&pid) {
                mort = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(mort, "le process de la CLI est tué (pid {pid})");
    }

    /// Test de non-régression (passe d'emblée, c'est son rôle) : une CLI qui
    /// répond AVANT le délai rend ses diagnostics — la borne ne casse pas le
    /// chemin nominal.
    #[tokio::test]
    async fn lint_rend_les_diagnostics_avant_le_delai() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let cli = write_fast_fake_cli(&root);
        std::fs::write(root.join("x.sdd"), "Spec: X\n").unwrap();
        let state = state_on(&root);
        let uri = format!("file://{}", root.join("x.sdd").display());

        let rendu =
            lint_document_with(&state, &uri, Duration::from_secs(5), cli.to_str().unwrap()).await;
        let diagnostics = rendu.expect("la CLI répond avant le délai : diagnostics rendus");
        assert_eq!(
            diagnostics.len(),
            1,
            "un diagnostic converti : {diagnostics:?}"
        );
        assert_eq!(diagnostics[0]["message"], json!("Section inconnue"));
        assert_eq!(diagnostics[0]["source"], json!("specdd"));
    }
}
