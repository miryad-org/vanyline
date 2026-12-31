//! Éléments ouverts SpecDD/DSD du worktree de la sandbox (spec : `./specdd.sdd`).
//!
//! Lecture seule : ce que [`vanyline_specdd::collect`] relève dans les `.sdd` et
//! les documents `dsd/**/*.md` du worktree, servis par la route `GET /specdd`
//! (routeur protégé par le jeton de l'Owner, [`crate::build_app`]) et par
//! l'outil MCP `specdd`. Le résultat est mis en cache par empreinte du worktree
//! (même empreinte que la santé du code : `HEAD` + `git diff HEAD` + non suivis) ;
//! les fichiers lus sont ceux de `git ls-files --cached --others
//! --exclude-standard` (argv, jamais de shell), limités aux `.sdd` et à
//! `dsd/**/*.md`.

#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::assert_is_empty
    )
)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use serde::Deserialize;
use serde_json::Value;
use tokio::process::Command as TokioCommand;
use vanyline_specdd::{Collection, Item, Kind, collect, governing_specs};
use vanyline_tools::output::READ_MAX_BYTES;

use crate::AppState;
use crate::tools_impl::{err_result, ok_result};

/// Limite par défaut d'éléments rendus par l'outil `specdd` (spec :
/// `./specdd.sdd`, `Exposes` : « `limit` 50 par défaut »).
const SPECDD_DEFAULT_LIMIT: usize = 50;

/// Plafond d'éléments rendus par l'outil `specdd` (spec : `./specdd.sdd`,
/// `Exposes` : « 200 au plus »).
const SPECDD_MAX_LIMIT: usize = 200;

/// Erreurs du module (spec : `./specdd.sdd`).
#[derive(Debug, thiserror::Error)]
pub enum SpecddError {
    /// `git` non lançable : la liste des fichiers du worktree n'a pas pu être
    /// obtenue. Identifiant unique `VNL-SBX-SD-001`.
    #[error("VNL-SBX-SD-001: git unavailable: {reason}")]
    GitUnavailable {
        /// Motif (erreur de spawn du binaire git).
        reason: String,
    },
}

/// Cache des éléments ouverts du worktree, par empreinte (spec : `./specdd.sdd`,
/// `Must`). Une entrée `(empreinte, fichiers, collection)` : tant que l'empreinte
/// du worktree ne bouge pas, la collection est servie sans relire ni recalculer ;
/// dès qu'elle change (HEAD, `git diff HEAD` ou non suivis), la collection est
/// recalculée et remplacée.
#[derive(Default)]
pub struct SpecddCache {
    entry: Mutex<Option<(String, Vec<PathBuf>, Collection)>>,
    hits: AtomicU64,
    misses: AtomicU64,
}

impl SpecddCache {
    /// Cache vide.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// La collection du worktree `root`, servie du cache tant que l'empreinte ne
    /// bouge pas.
    ///
    /// # Errors
    ///
    /// [`SpecddError::GitUnavailable`] si `git` n'est pas lançable.
    pub async fn get(&self, root: &Path) -> Result<Collection, SpecddError> {
        Ok(self.get_entry(root).await?.0)
    }

    /// Comme [`SpecddCache::get`], mais rend aussi la liste relative des fichiers
    /// du worktree (`git ls-files --cached --others --exclude-standard`) — elle
    /// sert à `governing_specs` (outil `specdd`, spec : `./specdd.sdd`).
    async fn get_entry(&self, root: &Path) -> Result<(Collection, Vec<PathBuf>), SpecddError> {
        let fingerprint = fingerprint(root).await?;
        {
            let entry = self
                .entry
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some((cached, files, collection)) = entry.as_ref()
                && *cached == fingerprint
            {
                self.hits.fetch_add(1, Ordering::SeqCst);
                return Ok((collection.clone(), files.clone()));
            }
        }
        let files = list_files(root).await?;
        let absolute: Vec<PathBuf> = files.iter().map(|file| root.join(file)).collect();
        let collection = collect(root, &absolute);
        *self
            .entry
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some((fingerprint, files.clone(), collection.clone()));
        self.misses.fetch_add(1, Ordering::SeqCst);
        Ok((collection, files))
    }

    /// Compteurs (tests du cache par empreinte seulement).
    #[cfg(test)]
    pub fn counts(&self) -> (u64, u64) {
        (
            self.hits.load(Ordering::SeqCst),
            self.misses.load(Ordering::SeqCst),
        )
    }
}

/// Cache process-wide de production (la sandbox n'a qu'un worktree par pod).
fn production() -> &'static SpecddCache {
    static PRODUCTION: OnceLock<SpecddCache> = OnceLock::new();
    PRODUCTION.get_or_init(SpecddCache::new)
}

/// Lance `git` en argv dans `root` (jamais de shell, même motif que la santé du
/// code — [`crate::health`]) ; sortie stdout en texte. Un échec de la commande
/// elle-même (hors dépôt, zéro commit) rend une chaîne vide ; seul un `git` non
/// lançable est une [`SpecddError::GitUnavailable`].
///
/// # Errors
///
/// [`SpecddError::GitUnavailable`] si le binaire `git` n'est pas lançable.
async fn git(root: &Path, args: &[&str]) -> Result<String, SpecddError> {
    let output = TokioCommand::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .await
        .map_err(|source| SpecddError::GitUnavailable {
            reason: source.to_string(),
        })?;
    if !output.status.success() {
        return Ok(String::new());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Empreinte du worktree : `HEAD` + contenu du `git diff HEAD` + liste des
/// fichiers non suivis **et contenu (taille + date de modification) des
/// fichiers lus non suivis** — la même base qu'au calcul de la santé du code
/// ([`crate::health`], spec `./health.sdd`) complétée des non suivis lus
/// (spec : `./specdd.sdd`, `Must` : cocher une tâche dans une spec neuve non
/// commitée change la réponse).
///
/// # Errors
///
/// [`SpecddError::GitUnavailable`] si `git` n'est pas lançable.
async fn fingerprint(root: &Path) -> Result<String, SpecddError> {
    use std::fmt::Write as _;
    let head = git(root, &["rev-parse", "HEAD"]).await?;
    let diff = git(root, &["-c", "core.quotepath=off", "diff", "HEAD"]).await?;
    // `core.quotepath=off` aussi sur `ls-files --others` : sans cela git cite
    // les noms non ASCII entre guillemets échappés (`"\303\251.sdd"`), la
    // ligne ne ressemble plus au chemin lu, le fichier lu non suivi sort de
    // l'empreinte et le cache servirait la collection périmée (spec :
    // `./specdd.sdd`, Scenario « une spec non commitée au nom accentué est
    // relue »).
    let untracked = git(
        root,
        &[
            "-c",
            "core.quotepath=off",
            "ls-files",
            "--others",
            "--exclude-standard",
        ],
    )
    .await?;
    // Contenu des fichiers lus NON suivis par git : taille + date de
    // modification (au moins). Cocher une tâche dans une spec neuve non
    // commitée ne change ni HEAD, ni `git diff HEAD`, ni la liste des non
    // suivis — sans cela le cache servirait la collection périmée
    // (spec : `./specdd.sdd`, `Must`).
    let mut touched = String::new();
    for line in untracked.lines().filter(|line| !line.is_empty()) {
        if !is_read_file(line) {
            continue;
        }
        match std::fs::metadata(root.join(line)) {
            Ok(meta) => {
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|modified| modified.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |elapsed| elapsed.as_nanos());
                let _ = writeln!(touched, "{line}\x1f{}\x1f{mtime}", meta.len());
            }
            Err(_) => {
                let _ = writeln!(touched, "{line}\x1f-\x1f-");
            }
        }
    }
    Ok(format!(
        "head\x1f{head}\x1fdiff\x1f{diff}\x1funtracked\x1f{untracked}\x1ftouched\x1f{touched}"
    ))
}

/// Le fichier relatif `chemin` (tel que rendu par `git ls-files`) est-il lu
/// par la collecte : un `.sdd` ou un document DSD sous `dsd/` — même règle
/// que le `classify` de `vanyline-specdd` (insensible à la casse).
fn is_read_file(chemin: &str) -> bool {
    let path = Path::new(chemin);
    let Some(extension) = path.extension().and_then(|extension| extension.to_str()) else {
        return false;
    };
    if extension.eq_ignore_ascii_case("sdd") {
        return true;
    }
    extension.eq_ignore_ascii_case("md") && path.starts_with("dsd")
}

/// Fichiers du worktree : `git ls-files --cached --others --exclude-standard`
/// (suivis + non suivis hors ignores), chemins relatifs à `root`, en argv —
/// aucun shell, un nom avec espace passe tel quel (spec : `./specdd.sdd`,
/// `Must`).
///
/// # Errors
///
/// [`SpecddError::GitUnavailable`] si `git` n'est pas lançable.
async fn list_files(root: &Path) -> Result<Vec<PathBuf>, SpecddError> {
    let stdout = git(
        root,
        &[
            "-c",
            "core.quotepath=off",
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
        ],
    )
    .await?;
    Ok(stdout
        .lines()
        .filter(|line| !line.is_empty())
        .map(PathBuf::from)
        .collect())
}

/// `GET /specdd` — 200 + `{ "items": […], "unreadable": […] }` (spec :
/// `./specdd.sdd`, `Exposes`) ; 500 si `git` n'est pas lançable
/// (`VNL-SBX-SD-001`).
pub async fn handle_get(State(state): State<AppState>) -> axum::response::Response {
    match production().get(&state.config.sandbox_root).await {
        Ok(collection) => (
            StatusCode::OK,
            axum::Json(serde_json::json!({
                "items": collection.items,
                "unreadable": collection.unreadable,
            })),
        )
            .into_response(),
        Err(error) => {
            tracing::error!("VNL-SBX-SD-001: {error}");
            (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()).into_response()
        }
    }
}

/// Arguments de l'outil `specdd` (tous optionnels) :
/// `{ "kinds"?: string[], "path"?: string, "query"?: string, "limit"?: integer,
/// "governing"?: boolean }` (spec : `./specdd.sdd`, `Exposes`).
#[derive(Debug, Default, Deserialize)]
struct SpecddArgs {
    /// Genres à conserver (noms sérialisés de [`Kind`] : `task_open`,
    /// `task_blocked`, `task_question`, `open_issue`).
    #[serde(default)]
    kinds: Option<Vec<String>>,
    /// Préfixe de chemin des éléments ; exigé avec `governing`.
    #[serde(default)]
    path: Option<String>,
    /// Sous-chaîne insensible à la casse, cherchée dans le texte et le titre.
    #[serde(default)]
    query: Option<String>,
    /// Nombre maximum d'éléments rendus ; absent = [`SPECDD_DEFAULT_LIMIT`],
    /// plafond [`SPECDD_MAX_LIMIT`].
    #[serde(default)]
    limit: Option<usize>,
    /// Liste les specs gouvernant `path` au lieu des éléments ouverts.
    #[serde(default)]
    governing: Option<bool>,
}

/// Libellé sérialisé d'un [`Kind`] (aligné sur le `serde` `snake_case` du type).
fn kind_label(kind: Kind) -> &'static str {
    match kind {
        Kind::TaskOpen => "task_open",
        Kind::TaskBlocked => "task_blocked",
        Kind::TaskQuestion => "task_question",
        Kind::OpenIssue => "open_issue",
    }
}

/// [`Kind`] d'après son libellé sérialisé ; `None` sur un libellé inconnu.
fn parse_kind(label: &str) -> Option<Kind> {
    match label {
        "task_open" => Some(Kind::TaskOpen),
        "task_blocked" => Some(Kind::TaskBlocked),
        "task_question" => Some(Kind::TaskQuestion),
        "open_issue" => Some(Kind::OpenIssue),
        _ => None,
    }
}

/// Déclaration `tools/list` de l'outil MCP `specdd` (spec : `./specdd.sdd`,
/// `Exposes`).
#[must_use]
pub fn specdd_tool() -> serde_json::Value {
    serde_json::json!({
        "name": "specdd",
        "description": "Read-only: open SpecDD/DSD elements of the worktree (open tasks [ ]/[!]/[?] of .sdd files, Open Issues of dsd/**/*.md documents), cached per worktree fingerprint. Default: at most 50 elements (ceiling 200), counts per kind first, then the elements. With \"governing\": true, lists the specs governing \"path\", root to nearest, instead of elements.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "kinds": {"type": "array", "items": {"type": "string", "enum": ["task_open", "task_blocked", "task_question", "open_issue"]}, "description": "Keep only these kinds of elements."},
                "path": {"type": "string", "description": "Prefix filter on element paths; required with \"governing\"."},
                "query": {"type": "string", "description": "Case-insensitive substring filter on element text and title."},
                "limit": {"type": "integer", "description": "Max rendered elements (default 50, ceiling 200); the cut is announced."},
                "governing": {"type": "boolean", "description": "List the specs governing \"path\" instead of open elements."}
            }
        }
    })
}

/// Dispatch `tools/call` de l'outil `specdd` ; `None` si le nom est étranger.
///
/// # Errors
///
/// Rend une erreur d'outil (`isError`) sur des arguments invalides ou un `git`
/// non lançable ; jamais de panic.
pub async fn dispatch_specdd(state: &AppState, name: &str, arguments: Value) -> Option<Value> {
    if name != "specdd" {
        return None;
    }
    // `arguments` absent (Null) = tous les défauts, pas une erreur.
    let arguments = if arguments.is_null() {
        Value::Object(serde_json::Map::new())
    } else {
        arguments
    };
    let args: SpecddArgs = match serde_json::from_value(arguments) {
        Ok(args) => args,
        Err(e) => return Some(err_result(format!("invalid arguments for {name}: {e}"))),
    };
    let (collection, files) = match production().get_entry(&state.config.sandbox_root).await {
        Ok(fetched) => fetched,
        Err(e) => return Some(err_result(format!("invalid git state for {name}: {e}"))),
    };

    if args.governing == Some(true) {
        let Some(path) = args.path.as_deref() else {
            return Some(err_result(format!(
                "invalid arguments for {name}: \"governing\" exige \"path\""
            )));
        };
        let specs = governing_specs(&files, Path::new(path));
        let mut lines = vec![format!(
            "Specs gouvernant {path} (de la racine au plus proche) :"
        )];
        if specs.is_empty() {
            lines.push("  (aucune)".to_string());
        }
        for spec in &specs {
            lines.push(format!("  {}", spec.display()));
        }
        return Some(ok_result(bound_bytes(&lines.join("\n"), READ_MAX_BYTES)));
    }

    let kinds: Option<Vec<Kind>> = match args.kinds {
        None => None,
        Some(labels) => {
            let mut parsed = Vec::with_capacity(labels.len());
            for label in &labels {
                match parse_kind(label) {
                    Some(kind) => parsed.push(kind),
                    None => {
                        return Some(err_result(format!(
                            "invalid arguments for {name}: kind inconnu \"{label}\""
                        )));
                    }
                }
            }
            Some(parsed)
        }
    };
    let query = args.query.as_deref().map(str::to_lowercase);
    let matched: Vec<&Item> = collection
        .items
        .iter()
        .filter(|item| {
            if let Some(kinds) = &kinds
                && !kinds.contains(&item.kind)
            {
                return false;
            }
            if let Some(prefix) = &args.path
                && !item.path.starts_with(prefix.as_str())
            {
                return false;
            }
            if let Some(query) = &query {
                let haystack = format!("{} {}", item.title, item.text).to_lowercase();
                if !haystack.contains(query) {
                    return false;
                }
            }
            true
        })
        .collect();
    let limit = args
        .limit
        .unwrap_or(SPECDD_DEFAULT_LIMIT)
        .min(SPECDD_MAX_LIMIT);
    Some(ok_result(bound_bytes(
        &render_items(&matched, limit),
        READ_MAX_BYTES,
    )))
}

/// Borne `text` à `max_bytes` en frontière de caractère (dernier `\n`
/// cherché d'abord, jamais de ligne partielle quand il y en a une) sans
/// proposer aucun paramètre que l'outil n'a pas (spec : `./specdd.sdd`,
/// `Must` — la coupe contractée est celle des ÉLÉMENTS, annoncée par
/// [`render_items`] via `limit` ; cette borne d'octets est la soupape de
/// sécurité de la réponse, pas une coupe par lignes d'en-tête).
fn bound_bytes(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_string();
    }
    let mut end = max_bytes;
    while !text.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    let cut = text[..end].rfind('\n').unwrap_or(end);
    format!(
        "{}\n[tronqué — sortie bornée à {max_bytes} octets]",
        &text[..cut]
    )
}

/// Rendu texte des éléments correspondants (spec : `./specdd.sdd`, `Exposes` :
/// « compte par genre, puis les éléments », coupe annoncée).
fn render_items(matched: &[&Item], limit: usize) -> String {
    if matched.is_empty() {
        return "Aucun élément ouvert SpecDD/DSD dans le worktree.".to_string();
    }
    let total = matched.len();
    let rendered = total.min(limit);
    let mut lines = vec!["Éléments ouverts SpecDD/DSD du worktree (lecture seule).".to_string()];
    let counts: Vec<String> = [
        Kind::TaskOpen,
        Kind::TaskBlocked,
        Kind::TaskQuestion,
        Kind::OpenIssue,
    ]
    .into_iter()
    .filter_map(|kind| {
        let count = matched.iter().filter(|item| item.kind == kind).count();
        (count > 0).then(|| format!("{} {}", kind_label(kind), count))
    })
    .collect();
    lines.push(format!("Par genre : {}", counts.join(", ")));
    if rendered < total {
        lines.push(format!(
            "{rendered} sur {total} — {} éléments supplémentaires (limite {limit}, plafond {SPECDD_MAX_LIMIT}).",
            total.saturating_sub(rendered)
        ));
    } else {
        lines.push(format!("{rendered} sur {total}."));
    }
    for item in matched.iter().take(rendered) {
        lines.push(format!(
            "  {} · {}:{} · {}",
            kind_label(item.kind),
            item.path,
            item.line,
            item.text.replace('\n', " ")
        ));
    }
    lines.join("\n")
}

// ── Tests (un par Scenario de `./specdd.sdd`, plus les Must) ─────────────────

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::auth::test_support;
    use axum::body::Body;
    use axum::http::Request;
    use std::sync::Arc;
    use tower::ServiceExt;

    /// Dépôt git de test : racine temporaire, branche `main`, commits explicites.
    struct DepotGit {
        dir: tempfile::TempDir,
    }

    impl DepotGit {
        /// Dépôt fraîchement initialisé (`git init -b main`), sans commit.
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            git(dir.path(), &["init", "-b", "main"]);
            Self { dir }
        }

        /// Racine du dépôt (= `sandbox_root` du serveur de test).
        fn root(&self) -> &Path {
            self.dir.path()
        }

        /// Écrit un fichier relatif à la racine (répertoires créés).
        fn write(&self, relative: &str, content: &str) {
            let path = self.root().join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }

        /// `git add .` + commit (identité de test par `-c`, jamais de config
        /// globale).
        fn commit_all(&self) {
            git(self.root(), &["add", "."]);
            let output = std::process::Command::new("git")
                .args([
                    "-c",
                    "user.email=test@test",
                    "-c",
                    "user.name=test",
                    "commit",
                    "-m",
                    "initial",
                ])
                .current_dir(self.root())
                .output()
                .unwrap();
            assert!(output.status.success(), "git commit a échoué");
        }
    }

    /// Lance git en argv (jamais de shell), échec = panic de test explicite.
    fn git(root: &Path, args: &[&str]) {
        let status = std::process::Command::new("git")
            .args(args)
            .current_dir(root)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?} a échoué");
    }

    /// `AppState` de test sur la racine `root` (même forme que ceux des tests
    /// `./mcp.rs`).
    fn make_state(root: &Path) -> AppState {
        let config = Arc::new(test_support::test_config(root));
        let auth = Arc::new(test_support::auth_state(config.clone()));
        let (fs_events, fs_flush) = crate::fs_push_channels();
        AppState {
            vscode: Arc::new(crate::vscode::VsCode::new(&config)),
            health: crate::health::CodeHealth::new(config.clone()),
            jobs: Arc::new(crate::jobs::Jobs::new(Arc::clone(&config))),
            config,
            auth,
            tickets: crate::ws::ticket::TicketStore::new(),
            lsp: Arc::new(crate::lsp::LspManager::default()),
            fs_events,
            fs_flush,
        }
    }

    /// Jeton d'Owner de test (feature `test` de `./auth.sdd`).
    fn token() -> String {
        test_support::mint_owner_token(
            test_support::TEST_OWNER,
            test_support::TEST_AUDIENCE,
            test_support::TEST_ISSUER,
            600,
        )
    }

    /// `GET /specdd` sur le serveur de test : statut + corps JSON (`Null` si
    /// corps vide, ex. 401).
    async fn get_specdd(root: &Path, bearer: Option<&str>) -> (StatusCode, Value) {
        let app = crate::build_app(make_state(root));
        let mut builder = Request::builder().method("GET").uri("/specdd");
        if let Some(bearer) = bearer {
            builder = builder.header("authorization", format!("Bearer {bearer}"));
        }
        let resp = app
            .oneshot(builder.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let json = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        (status, json)
    }

    /// Appel direct de l'outil MCP `specdd` ; rend le texte de sortie.
    async fn call_specdd(state: &AppState, arguments: Value) -> Value {
        let result = dispatch_specdd(state, "specdd", arguments).await;
        let result = result.expect("l'outil specdd est dispatché par ce module");
        assert!(
            result.get("error").is_none(),
            "pas d'erreur d'enveloppe : {result}"
        );
        result
    }

    /// Texte du premier bloc de contenu d'un résultat d'outil.
    fn text_of(result: &Value) -> String {
        result["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }

    /// Spec minimale avec une tâche `[ ]` ouverte.
    fn spec_avec_tache(tache: &str) -> String {
        format!("Spec: Racine\n\nTasks:\n  {tache}\n")
    }

    // Scenario: liste puis modification — un worktree avec une tâche ouverte ;
    // `GET /specdd` la liste, la tâche est cochée, la relecture ne la trouve
    // plus (cache par empreinte : l'empreinte du worktree a bougé).
    #[tokio::test]
    async fn scenario_route_liste_puis_modification() {
        let depot = DepotGit::new();
        depot.write("racine.sdd", &spec_avec_tache("[ ] tâche ouverte"));
        depot.commit_all();

        let jeton = token();
        let (status, corps) = get_specdd(depot.root(), Some(&jeton)).await;
        assert_eq!(status, StatusCode::OK, "corps : {corps}");
        let items = corps["items"].as_array().expect("liste d'items");
        assert_eq!(items.len(), 1, "la tâche ouverte est listée : {corps}");
        assert_eq!(items[0]["kind"], "task_open");
        assert_eq!(items[0]["path"], "racine.sdd");
        assert_eq!(items[0]["line"], 4);
        assert_eq!(items[0]["text"], "tâche ouverte");
        assert!(corps["unreadable"].as_array().unwrap().is_empty());

        // La tâche est cochée (modification non commitée : l'empreinte du
        // worktree change — `git diff HEAD` n'est plus vide).
        depot.write("racine.sdd", &spec_avec_tache("[x] tâche ouverte"));
        let (status, corps) = get_specdd(depot.root(), Some(&jeton)).await;
        assert_eq!(status, StatusCode::OK, "corps : {corps}");
        assert_eq!(
            corps["items"].as_array().unwrap().len(),
            0,
            "la tâche cochée n'est plus un élément ouvert : {corps}"
        );
    }

    // Scenario: liste puis modification — sans jeton, 401 (route protégée par
    // le jeton de l'Owner, comme `/code-health`).
    #[tokio::test]
    async fn scenario_route_sans_jeton_rend_401() {
        let depot = DepotGit::new();
        depot.write("racine.sdd", &spec_avec_tache("[ ] tâche ouverte"));
        depot.commit_all();

        let (status, _) = get_specdd(depot.root(), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    // Scenario: outil borné — 120 éléments ; l'outil appelé sans argument rend
    // 50 éléments et annonce la coupe ; avec `kinds` et `path`, les seuls
    // correspondants.
    #[tokio::test]
    async fn scenario_outil_borne() {
        let depot = DepotGit::new();
        // 12 fichiers × 10 tâches ouvertes = 120 éléments, tous `task_open`,
        // sous `a/`.
        for fichier in 1..=12 {
            let mut contenu = format!("Spec: X{fichier:02}\n\nTasks:\n");
            for tache in 1..=10 {
                use std::fmt::Write as _;
                writeln!(contenu, "  [ ] tâche {fichier:02}-{tache}").unwrap();
            }
            depot.write(&format!("a/x{fichier:02}.sdd"), &contenu);
        }
        depot.commit_all();

        let state = make_state(depot.root());

        // Sans argument : 50 éléments (défaut) et la coupe annoncée.
        let rendu = text_of(&call_specdd(&state, Value::Null).await);
        assert!(
            rendu.contains("50 sur 120"),
            "50 éléments sur 120 annoncés : {rendu}"
        );
        assert!(
            rendu.contains("70 éléments supplémentaires"),
            "la coupe est annoncée : {rendu}"
        );
        let rendus = rendu
            .lines()
            .filter(|ligne| ligne.starts_with("  task_open · "))
            .count();
        assert_eq!(rendus, 50, "exactement 50 éléments rendus : {rendu}");

        // Avec `kinds` et `path` : les seuls correspondants.
        let arguments = serde_json::json!({ "kinds": ["task_open"], "path": "a/x01" });
        let rendu = text_of(&call_specdd(&state, arguments).await);
        assert!(rendu.contains("a/x01.sdd"), "les correspondants : {rendu}");
        assert!(
            !rendu.contains("a/x02.sdd"),
            "seuls les fichiers sous le préfixe `path` : {rendu}"
        );
        assert!(rendu.contains("10 sur 10"), "10 éléments : {rendu}");
    }

    // Scenario: une spec non commitée est relue — une spec neuve NON suivie
    // (ni HEAD, ni `git diff HEAD`, ni la liste des non suivis) est listée par
    // `GET /specdd` et par l'outil MCP ; y cocher une tâche (taille inchangée :
    // `[ ]` ⟹ `[x]`) doit invalider le cache — l'empreinte couvre le contenu
    // (taille + date de modification) des fichiers lus non suivis.
    #[tokio::test]
    async fn scenario_spec_non_commitee_est_relue() {
        let depot = DepotGit::new();
        depot.write("racine.sdd", &spec_avec_tache("[ ] tâche ouverte"));
        depot.commit_all();
        // Spec neuve non suivie : HEAD et `git diff HEAD` ne la voient pas.
        depot.write("neu.sdd", &spec_avec_tache("[ ] tâche neuve"));

        let jeton = token();
        let (status, corps) = get_specdd(depot.root(), Some(&jeton)).await;
        assert_eq!(status, StatusCode::OK, "corps : {corps}");
        let items = corps["items"].as_array().expect("liste d'items");
        assert!(
            items.iter().any(|item| item["path"] == "neu.sdd"),
            "la spec non commitée est listée : {corps}"
        );

        // L'outil MCP la voit aussi (même cache process-wide).
        let state = make_state(depot.root());
        let rendu = text_of(&call_specdd(&state, Value::Null).await);
        assert!(rendu.contains("neu.sdd"), "l'outil la liste : {rendu}");

        // La tâche y est cochée (fichier non suivi, taille inchangée).
        depot.write("neu.sdd", &spec_avec_tache("[x] tâche neuve"));
        let (status, corps) = get_specdd(depot.root(), Some(&jeton)).await;
        assert_eq!(status, StatusCode::OK, "corps : {corps}");
        let items = corps["items"].as_array().expect("liste d'items");
        assert!(
            !items.iter().any(|item| item["path"] == "neu.sdd"),
            "la tâche cochée d'une spec non commitée n'est plus rendue : {corps}"
        );
        let rendu = text_of(&call_specdd(&state, Value::Null).await);
        assert!(
            !rendu.contains("neu.sdd"),
            "l'outil ne la rend plus : {rendu}"
        );
    }

    // Scenario: une spec non commitée au nom accentué est relue — même contrat
    // que `scenario_spec_non_commitee_est_relue` pour un nom NON ASCII :
    // `git ls-files --others` cite les noms non ASCII entre guillemets
    // échappés (`core.quotepath`), l'empreinte doit les voir tels quels
    // (`core.quotepath=off`) pour invalider le cache à la coche d'une tâche.
    #[tokio::test]
    async fn scenario_spec_non_commitee_nom_accentue_est_relue() {
        let depot = DepotGit::new();
        depot.write("racine.sdd", &spec_avec_tache("[ ] tâche ouverte"));
        depot.commit_all();
        // Spec neuve non suivie au nom accentué : HEAD et `git diff HEAD` ne
        // la voient pas.
        depot.write("é.sdd", &spec_avec_tache("[ ] tâche neuve"));

        let jeton = token();
        let (status, corps) = get_specdd(depot.root(), Some(&jeton)).await;
        assert_eq!(status, StatusCode::OK, "corps : {corps}");
        let items = corps["items"].as_array().expect("liste d'items");
        assert!(
            items.iter().any(|item| item["path"] == "é.sdd"),
            "la spec non commitée au nom accentué est listée : {corps}"
        );

        // La tâche y est cochée (fichier non suivi, taille inchangée).
        depot.write("é.sdd", &spec_avec_tache("[x] tâche neuve"));
        let (status, corps) = get_specdd(depot.root(), Some(&jeton)).await;
        assert_eq!(status, StatusCode::OK, "corps : {corps}");
        let items = corps["items"].as_array().expect("liste d'items");
        assert!(
            !items.iter().any(|item| item["path"] == "é.sdd"),
            "la tâche cochée d'une spec non commitée au nom accentué n'est plus rendue : {corps}"
        );
    }

    // Scenario: la limite compte les éléments — 250 tâches ouvertes,
    // `limit: 200` ⟹ 200 éléments rendus et la coupe annoncée « 200 sur 250 » :
    // la coupe porte sur les éléments, pas sur les lignes d'en-tête, et
    // l'annonce ne propose aucun paramètre que l'outil n'a pas (pas d'`offset`).
    #[tokio::test]
    async fn scenario_la_limite_compte_les_elements() {
        let depot = DepotGit::new();
        // 25 fichiers × 10 tâches ouvertes = 250 éléments, tous `task_open`.
        for fichier in 1..=25 {
            let mut contenu = format!("Spec: X{fichier:02}\n\nTasks:\n");
            for tache in 1..=10 {
                use std::fmt::Write as _;
                writeln!(contenu, "  [ ] tâche {fichier:02}-{tache}").unwrap();
            }
            depot.write(&format!("a/x{fichier:02}.sdd"), &contenu);
        }
        depot.commit_all();

        let state = make_state(depot.root());
        let rendu = text_of(&call_specdd(&state, serde_json::json!({ "limit": 200 })).await);
        assert!(
            rendu.contains("200 sur 250"),
            "la coupe est annoncée « 200 sur 250 » : {rendu}"
        );
        let rendus = rendu
            .lines()
            .filter(|ligne| ligne.starts_with("  task_open · "))
            .count();
        assert_eq!(rendus, 200, "exactement 200 éléments rendus : {rendu}");
        assert!(
            !rendu.contains("offset"),
            "l'annonce de coupe ne propose aucun paramètre absent de l'outil : {rendu}"
        );
    }

    // Must: dépôt sans `.sdd` ni `dsd/` — listes vides, pas une erreur.
    #[tokio::test]
    async fn must_depot_sans_spec_listes_vides() {
        let depot = DepotGit::new();
        depot.write("README.md", "# Readme\n");
        depot.commit_all();

        let (status, corps) = get_specdd(depot.root(), Some(&token())).await;
        assert_eq!(status, StatusCode::OK, "corps : {corps}");
        assert_eq!(corps["items"], serde_json::json!([]));
        assert_eq!(corps["unreadable"], serde_json::json!([]));
    }

    // Must: les fichiers lus sont ceux de `git ls-files --cached --others
    // --exclude-standard` (argv, aucun shell) — un non suivi hors ignore est
    // lu, un ignoré ne l'est pas, un nom avec espace passe (aucun shell).
    #[tokio::test]
    async fn must_fichiers_depuis_ls_files_sans_shell() {
        let depot = DepotGit::new();
        depot.write(".gitignore", "ignore.sdd\n");
        depot.write("x.sdd", &spec_avec_tache("[ ] suivie"));
        depot.commit_all();
        // Non suivie mais hors ignore : lue.
        depot.write("libre.sdd", &spec_avec_tache("[ ] libre"));
        // Ignorée : jamais lue.
        depot.write("ignore.sdd", &spec_avec_tache("[ ] ignorée"));
        // Nom avec espace (aucun shell dans la chaîne de lecture).
        depot.write("avec espace.sdd", &spec_avec_tache("[ ] espace"));

        let (status, corps) = get_specdd(depot.root(), Some(&token())).await;
        assert_eq!(status, StatusCode::OK, "corps : {corps}");
        let items = corps["items"].as_array().unwrap();
        let chemins: Vec<&str> = items
            .iter()
            .map(|item| item["path"].as_str().unwrap())
            .collect();
        assert!(chemins.contains(&"x.sdd"), "suivie : {chemins:?}");
        assert!(
            chemins.contains(&"libre.sdd"),
            "non suivie hors ignore : {chemins:?}"
        );
        assert!(
            chemins.contains(&"avec espace.sdd"),
            "nom avec espace (argv, pas de shell) : {chemins:?}"
        );
        assert!(
            !chemins.contains(&"ignore.sdd"),
            "fichier ignoré jamais lu : {chemins:?}"
        );
    }

    // Must: résultat en cache par empreinte du worktree — deux lectures sans
    // modification : une seule collecte ; après modification (empreinte khác),
    // nouvelle collecte et contenu à jour.
    #[tokio::test]
    async fn must_cache_par_empreinte() {
        let depot = DepotGit::new();
        depot.write("racine.sdd", &spec_avec_tache("[ ] tâche ouverte"));
        depot.commit_all();

        let cache = SpecddCache::new();
        let premiere = cache.get(depot.root()).await.unwrap();
        assert_eq!(premiere.items.len(), 1);
        assert_eq!(cache.counts(), (0, 1), "première lecture : un miss");

        let seconde = cache.get(depot.root()).await.unwrap();
        assert_eq!(seconde, premiere, "même collection servie");
        assert_eq!(
            cache.counts(),
            (1, 1),
            "seconde lecture : un hit, pas de relecture"
        );

        // Modification non commitée : l'empreinte change, la collection suit.
        depot.write("racine.sdd", &spec_avec_tache("[x] tâche ouverte"));
        let troisieme = cache.get(depot.root()).await.unwrap();
        assert!(troisieme.items.is_empty(), "contenu à jour : {troisieme:?}");
        assert_eq!(cache.counts(), (1, 2), "empreinte changée : nouveau miss");
    }

    // Exposes: avec `governing`, les specs gouvernant le fichier — de la racine
    // au plus proche ; sans `path`, erreur d'outil (pas de panic).
    #[tokio::test]
    async fn outil_governing_liste_les_specs_du_fichier() {
        let depot = DepotGit::new();
        depot.write("x.sdd", "Spec: Racine\n");
        depot.write("a/a.sdd", "Spec: Sous-répertoire\n");
        depot.write("a/src/b.sdd", "Spec: B\n");
        depot.commit_all();

        let state = make_state(depot.root());
        let arguments = serde_json::json!({ "governing": true, "path": "a/src/b.rs" });
        let rendu = text_of(&call_specdd(&state, arguments).await);
        let positions = ["x.sdd", "a/a.sdd", "a/src/b.sdd"].map(|spec| {
            rendu
                .find(spec)
                .unwrap_or_else(|| panic!("spec {spec} absente du rendu : {rendu}"))
        });
        let mut ordonnes = positions;
        ordonnes.sort_unstable();
        assert_eq!(ordonnes, positions, "de la racine au plus proche : {rendu}");

        // `governing` sans `path` : erreur d'outil annoncée, jamais de panic.
        let arguments = serde_json::json!({ "governing": true });
        let result = dispatch_specdd(&state, "specdd", arguments)
            .await
            .expect("l'outil specdd est dispatché");
        assert_eq!(result["isError"], true, "governing exige path : {result}");
    }
}
