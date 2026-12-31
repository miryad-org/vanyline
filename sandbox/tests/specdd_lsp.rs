//! Tests d'intégration bout-en-bouche du binaire `vnl-specdd-lsp` (motif
//! `tests/hadolint_lsp.rs`) : le serveur est spawné via
//! `CARGO_BIN_EXE_vnl-specdd-lsp` avec le répertoire de test comme cwd — la racine
//! du serveur est le répertoire courant (spec `src/bin/specdd_lsp.sdd`, Must :
//! « racine = répertoire courant »). Framing `Content-Length` via
//! `vanyline_sandbox::lsp::FrameReader` (pub, motif des tests de `lsp.rs`).
//!
//! Couverture : le Scenario « aller à l'exigence » de la spec (définition sur
//! `dsd/x.md#FR-2`), les Must de la tâche « navigation » : méthodes répondues
//! (`initialize`, `shutdown`, `textDocument/documentSymbol`,
//! `workspace/symbol`, `textDocument/definition`, `textDocument/references`,
//! `textDocument/hover`), `-32601` pour toute autre requête, symboles (spec,
//! sections, Scenarios, tâches, identifiants DSD), références inverses, survol,
//! et « aucun chemin hors de la racine n'est lu ni rendu ». Plus la tâche
//! « diagnostics depuis la CLI » : `specdd lint --format json` à l'ouverture et
//! à l'enregistrement (Scenario « diagnostics de la CLI »), argv sans shell et
//! CLI absente sans erreur — un FAUX `specdd` (script shell) est posé EN TÊTE
//! du `PATH` du fils (motif `tests/hadolint_lsp.rs`) : un specdd réellement
//! installé sur la machine de test n'est JAMAIS utilisé.
#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::assert_is_empty
    )
)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdin, ChildStdout};

use vanyline_sandbox::lsp::FrameReader;

/// Spec d'exemple citant une exigence DSD et portant sections, tâches et
/// scénario — la racine du dépôt de test. Les références de chemins ne sont
/// PAS suivies d'un point final : `.` est un caractère de jeton (tokenizer de
/// `vanyline-specdd`), un point collé au chemin serait capturé dans le jeton.
const SPEC: &str = "\
Spec: Racine

Purpose:
  Voir dsd/x.md#FR-2 et ./dsd/y.md

Tasks:
  [ ] #3 tâche alpha

Scenario: aller à l'exigence
  Given une spec
";

/// Document DSD d'exemple : trois exigences numérotées. FR-2 est la ligne 6
/// (1-based) du fichier.
const DSD_X: &str = "\
# Solution Design: X

## Exigences

- **FR-1 - MUST:** première.
- **FR-2 - MUST:** deuxième.
- **FR-3 - SHOULD:** troisième.
";

/// Un autre document DSD, cible d'une référence de chemin simple.
const DSD_Y: &str = "\
# Solution Design: Y

## Exigences

- **FR-1 - MUST:** seule.
";

/// Une spec qui cite `dsd/x.md#FR-2` — source de références inverses.
const AUTRE_SPEC: &str = "\
Spec: Autre

Purpose:
  Cf. dsd/x.md#FR-2 pour le détail.
";

/// Dépôt de test : `repo/` dans un répertoire temporaire unique, spurgé à la
/// fin de vie ; « hors racine » = directement dans le répertoire englobant.
struct Depot {
    dir: TempDir,
    root: PathBuf,
}

impl Depot {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let root = dir.path().join("repo");
        Self { dir, root }
    }

    /// Racine du dépôt de test (cwd du serveur = racine).
    fn root(&self) -> &Path {
        &self.root
    }

    /// Répertoire englobant (hors racine du dépôt) : cibles « hors racine ».
    fn hors(&self) -> &Path {
        self.dir.path()
    }

    fn write(&self, relative: &str, content: &str) {
        let path = self.root().join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    /// Écrit le dépôt d'exemple complet (spec racine, deux DSD, une autre spec).
    fn exemple(&self) {
        self.write("racine.sdd", SPEC);
        self.write("dsd/x.md", DSD_X);
        self.write("dsd/y.md", DSD_Y);
        self.write("autre.sdd", AUTRE_SPEC);
    }

    /// URI `file://` d'un chemin relatif à la racine du dépôt.
    fn uri(&self, relative: &str) -> String {
        format!("file://{}", self.root().join(relative).display())
    }
}

/// Le process serveur + ses pipes ; les trames stdout sont décodées avec le
/// `FrameReader` de la lib (motif des tests de `lsp.rs`).
struct Harness {
    child: Child,
    stdin: ChildStdin,
    stdout: ChildStdout,
    reader: FrameReader,
}

impl Harness {
    /// Spawn du binaire avec `cwd` comme répertoire courant (= racine du
    /// serveur, spec : « racine = répertoire courant ») et un `PATH` vide —
    /// aucun `specdd` système n'est jamais atteint (motif
    /// `tests/hadolint_lsp.rs`) : la lint dégrade en contribution vide.
    fn spawn(cwd: &Path) -> Harness {
        Harness::spawn_with(cwd, "")
    }

    /// Spawn avec `path` comme `PATH` EXACT du process serveur (hérité par le
    /// faux `specdd` qu'il spawn : faux binaire en tête, ou vide).
    fn spawn_with(cwd: &Path, path: &str) -> Harness {
        std::fs::create_dir_all(cwd).unwrap();
        let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_vnl-specdd-lsp"));
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .env("PATH", path)
            .env(FAKE_ARGS_ENV, cwd.join(".specdd-argv.log"))
            .current_dir(cwd);
        let mut child = cmd.spawn().unwrap();
        Harness {
            stdin: child.stdin.take().unwrap(),
            stdout: child.stdout.take().unwrap(),
            child,
            reader: FrameReader::new(),
        }
    }

    async fn send(&mut self, msg: &Value) {
        let frame = vanyline_sandbox::lsp::encode_message(&serde_json::to_vec(msg).unwrap());
        self.stdin.write_all(&frame).await.unwrap();
        self.stdin.flush().await.unwrap();
    }

    async fn request(&mut self, id: i64, method: &str, params: Value) {
        self.send(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))
            .await;
    }

    async fn notify(&mut self, method: &str, params: Value) {
        self.send(&json!({"jsonrpc":"2.0","method":method,"params":params}))
            .await;
    }

    async fn initialize(&mut self) {
        self.request(
            1,
            "initialize",
            json!({"rootUri": null, "capabilities": {}}),
        )
        .await;
    }

    async fn did_open(&mut self, uri: &str, text: &str) {
        self.notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": uri, "languageId": "specdd", "version": 1, "text": text}}),
        )
        .await;
    }

    async fn did_save(&mut self, uri: &str) {
        self.notify(
            "textDocument/didSave",
            json!({"textDocument": {"uri": uri}}),
        )
        .await;
    }

    /// Prochaine notification `textDocument/publishDiagnostics` : son `params`
    /// (les réponses aux requêtes et autres trames sont consommées et
    /// ignorées) ; `None` = timeout.
    // tooling.sdd D3c — deadline d'un test (délais de quelques secondes sur
    // Instant monotone) : tout dépassement de `now + timeout` est hors plage
    // réaliste.
    #[allow(clippy::arithmetic_side_effects)]
    async fn next_publish(&mut self, timeout: Duration) -> Option<Value> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return None;
            }
            let frame = self.next_frame(remaining).await?;
            if frame["method"].as_str() == Some("textDocument/publishDiagnostics") {
                return Some(frame["params"].clone());
            }
        }
    }

    async fn expect_publish(&mut self, timeout: Duration) -> Value {
        self.next_publish(timeout)
            .await
            .expect("publication de diagnostics attendue")
    }

    /// Trame JSON suivante sur stdout, bornée par `timeout` (`None` = timeout ou
    /// EOF).
    // tooling.sdd D3c — deadline d'un test (délais de quelques secondes sur
    // Instant monotone) : tout dépassement de `now + timeout` est hors plage
    // réaliste.
    #[allow(clippy::arithmetic_side_effects)]
    async fn next_frame(&mut self, timeout: Duration) -> Option<Value> {
        let deadline = tokio::time::Instant::now() + timeout;
        let mut chunk = [0_u8; 8192];
        loop {
            while let Some(frame) = self.reader.next_frame() {
                if let Ok(msg) = serde_json::from_slice::<Value>(&frame) {
                    return Some(msg);
                }
            }
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return None;
            }
            match tokio::time::timeout(remaining, self.stdout.read(&mut chunk)).await {
                Ok(Ok(0) | Err(_)) | Err(_) => return None,
                Ok(Ok(n)) => self.reader.push(&chunk[..n]),
            }
        }
    }

    /// Réponse à la requête `id` : lit les trames jusqu'à la bonne (les
    /// notifications entre-temps sont ignorées).
    async fn response(&mut self, id: i64, timeout: Duration) -> Value {
        loop {
            let msg = self
                .next_frame(timeout)
                .await
                .expect("une trame de réponse");
            let id_ok = msg.get("id").and_then(Value::as_i64) == Some(id);
            let has_result = msg.get("result").is_some() || msg.get("error").is_some();
            if id_ok && has_result {
                return msg;
            }
        }
    }
}

/// `Location` sous forme `(uri, ligne 0-based)` pour des assertions lisibles.
fn location_of(value: &Value) -> (String, i64) {
    (
        value["uri"].as_str().unwrap_or_default().to_string(),
        value["range"]["start"]["line"].as_i64().unwrap_or(-1),
    )
}

// ── Cycle de vie (framing et cycle de vie de `vnl-hadolint-lsp`) ─────────────

/// Must : `initialize` répond avec capacités et `serverInfo`, `shutdown` répond
/// `null`, la notification `exit` termine le process en `0`.
#[tokio::test]
async fn initialize_shutdown_exit() {
    let depot = Depot::new();
    depot.exemple();
    let mut server = Harness::spawn(depot.root());
    server.initialize().await;
    let init = server.response(1, Duration::from_secs(5)).await;
    assert_eq!(init["id"], json!(1));
    assert!(
        init.get("error").is_none(),
        "initialize sans erreur : {init}"
    );
    let capabilities = &init["result"]["capabilities"];
    assert_eq!(capabilities["documentSymbolProvider"], json!(true));
    assert_eq!(capabilities["definitionProvider"], json!(true));
    assert_eq!(capabilities["referencesProvider"], json!(true));
    assert_eq!(capabilities["hoverProvider"], json!(true));
    assert_eq!(
        init["result"]["serverInfo"]["name"],
        json!("vnl-specdd-lsp"),
        "serverInfo : {init}"
    );
    assert!(
        !init["result"]["serverInfo"]["version"]
            .as_str()
            .unwrap_or_default()
            .is_empty(),
        "version non vide (CARGO_PKG_VERSION) : {init}"
    );

    server.request(2, "shutdown", json!(null)).await;
    let shutdown = server.response(2, Duration::from_secs(5)).await;
    assert_eq!(shutdown["id"], json!(2));
    assert!(shutdown.get("error").is_none(), "shutdown sans erreur");
    assert_eq!(shutdown["result"], Value::Null, "result null");

    server.notify("exit", json!(null)).await;
    drop(server.stdin);
    let status = tokio::time::timeout(Duration::from_secs(5), server.child.wait())
        .await
        .expect("le process termine")
        .unwrap();
    assert!(status.success(), "exit ⟹ code 0 : {status}");
}

/// Must (cycle de vie de `vnl-hadolint-lsp`) : la fermeture du stdin (EOF, sans
/// `shutdown` ni `exit`) termine le process en `0`.
#[tokio::test]
async fn eof_stdin_termine_sans_exit_en_zero() {
    let depot = Depot::new();
    depot.exemple();
    let mut server = Harness::spawn(depot.root());
    server.initialize().await;
    let _ = server.response(1, Duration::from_secs(5)).await;
    drop(server.stdin);
    let status = tokio::time::timeout(Duration::from_secs(5), server.child.wait())
        .await
        .expect("le process termine après EOF")
        .unwrap();
    assert!(status.success(), "code 0 après EOF");
}

/// Must : toute autre requête reçoit `-32601` et le serveur reste vivant.
#[tokio::test]
async fn autre_requete_est_32601() {
    let depot = Depot::new();
    depot.exemple();
    let mut server = Harness::spawn(depot.root());
    server.initialize().await;
    let _ = server.response(1, Duration::from_secs(5)).await;

    server
        .request(
            7,
            "textDocument/completion",
            json!({"textDocument": {"uri": depot.uri("racine.sdd")}}),
        )
        .await;
    let rejected = server.response(7, Duration::from_secs(5)).await;
    assert_eq!(rejected["id"], json!(7));
    assert_eq!(
        rejected["error"]["code"],
        json!(-32601),
        "error -32601 : {rejected}"
    );

    server.request(8, "initialize", json!({})).await;
    let alive = server.response(8, Duration::from_secs(5)).await;
    assert!(
        alive.get("error").is_none(),
        "le serveur est vivant : {alive}"
    );
}

// ── Symboles ─────────────────────────────────────────────────────────────────

/// Must : `textDocument/documentSymbol` sur une spec rend ses sections, ses
/// Scenarios et ses tâches (et la spec elle-même).
#[tokio::test]
async fn document_symbol_d_une_spec() {
    let depot = Depot::new();
    depot.exemple();
    let mut server = Harness::spawn(depot.root());
    server.initialize().await;
    let _ = server.response(1, Duration::from_secs(5)).await;

    server
        .request(
            2,
            "textDocument/documentSymbol",
            json!({"textDocument": {"uri": depot.uri("racine.sdd")}}),
        )
        .await;
    let reply = server.response(2, Duration::from_secs(5)).await;
    let symbols = reply["result"]
        .as_array()
        .expect("liste de symboles")
        .clone();
    let names: Vec<&str> = symbols.iter().filter_map(|s| s["name"].as_str()).collect();
    for attendu in [
        "Racine",
        "Purpose",
        "Tasks",
        "aller à l'exigence",
        "tâche alpha",
    ] {
        assert!(
            names.contains(&attendu),
            "le symbole {attendu:?} est rendu, parmi {names:?} : {reply}"
        );
    }
    // « [ ] #3 tâche alpha » est la ligne 7 du fichier (1-based) ⟹ ligne 6 en
    // 0-based.
    let tache = symbols
        .iter()
        .find(|s| s["name"].as_str() == Some("tâche alpha"))
        .expect("la tâche est un symbole");
    assert_eq!(
        tache["range"]["start"]["line"],
        json!(6),
        "ligne 0-based de la tâche : {tache}"
    );
}

/// Must : `textDocument/documentSymbol` sur un document DSD rend ses
/// identifiants.
#[tokio::test]
async fn document_symbol_d_un_dsd() {
    let depot = Depot::new();
    depot.exemple();
    let mut server = Harness::spawn(depot.root());
    server.initialize().await;
    let _ = server.response(1, Duration::from_secs(5)).await;

    server
        .request(
            2,
            "textDocument/documentSymbol",
            json!({"textDocument": {"uri": depot.uri("dsd/x.md")}}),
        )
        .await;
    let reply = server.response(2, Duration::from_secs(5)).await;
    let symbols = reply["result"]
        .as_array()
        .expect("liste de symboles")
        .clone();
    let names: Vec<&str> = symbols.iter().filter_map(|s| s["name"].as_str()).collect();
    for attendu in ["FR-1", "FR-2", "FR-3"] {
        assert!(
            names.contains(&attendu),
            "l'identifiant {attendu:?} est un symbole, parmi {names:?} : {reply}"
        );
    }
    // FR-2 est la ligne 6 du document (1-based) ⟹ ligne 5 en 0-based.
    let fr2 = symbols
        .iter()
        .find(|s| s["name"].as_str() == Some("FR-2"))
        .expect("FR-2 est un symbole");
    assert_eq!(
        fr2["range"]["start"]["line"],
        json!(5),
        "ligne 0-based de FR-2 : {fr2}"
    );
}

/// Must : `workspace/symbol` trouve les symboles de l'espace de travail par
/// sous-chaîne.
#[tokio::test]
async fn workspace_symbol_trouve_par_sous_chaine() {
    let depot = Depot::new();
    depot.exemple();
    let mut server = Harness::spawn(depot.root());
    server.initialize().await;
    let _ = server.response(1, Duration::from_secs(5)).await;

    server
        .request(2, "workspace/symbol", json!({"query": "alpha"}))
        .await;
    let reply = server.response(2, Duration::from_secs(5)).await;
    let symbols = reply["result"]
        .as_array()
        .expect("liste de symboles")
        .clone();
    assert_eq!(symbols.len(), 1, "une seule tâche « alpha » : {reply}");
    assert_eq!(symbols[0]["name"], json!("tâche alpha"));
    assert!(
        symbols[0]["location"]["uri"]
            .as_str()
            .unwrap_or_default()
            .ends_with("racine.sdd"),
        "la localisation pointe la spec : {symbols:?}"
    );
}

/// Scenario « une boucle de liens ne multiplie pas les symboles » : un
/// workspace d'une seule spec à une tâche ouverte et les liens `loop -> .`
/// et `loop2 -> .` — `workspace/symbol` rend la tâche une seule fois (le
/// parcours ne suit pas les liens symboliques vers des répertoires : un
/// fichier n'est lu qu'une fois).
#[tokio::test]
async fn boucle_de_liens_ne_multiplie_pas_les_symboles() {
    let depot = Depot::new();
    depot.write("racine.sdd", "Spec: Racine\n\nTasks:\n  [ ] tâche unique\n");
    std::os::unix::fs::symlink(".", depot.root().join("loop")).unwrap();
    std::os::unix::fs::symlink(".", depot.root().join("loop2")).unwrap();
    let mut server = Harness::spawn(depot.root());
    server.initialize().await;
    let _ = server.response(1, Duration::from_secs(5)).await;

    server
        .request(2, "workspace/symbol", json!({"query": "tâche unique"}))
        .await;
    let reply = server.response(2, Duration::from_secs(10)).await;
    let symbols = reply["result"]
        .as_array()
        .expect("liste de symboles")
        .clone();
    assert_eq!(
        symbols.len(),
        1,
        "la tâche apparaît une seule fois malgré les boucles de liens : {reply}"
    );
    assert_eq!(symbols[0]["name"], json!("tâche unique"));
}

/// Scenario « les specs des sous-dossiers sont vues » : des specs `a.sdd`,
/// `sub/b.sdd` et `sub/deep/c.sdd`, chacune avec une tâche, et le lien
/// `sub/loop -> ..` — `workspace/symbol` rend les trois tâches, chacune une
/// seule fois (le parcours descend dans les répertoires réels sans suivre les
/// liens symboliques vers des répertoires).
#[tokio::test]
async fn specs_des_sous_dossiers_sont_vues() {
    let depot = Depot::new();
    depot.write("a.sdd", "Spec: A\n\nTasks:\n  [ ] tâche a\n");
    depot.write("sub/b.sdd", "Spec: B\n\nTasks:\n  [ ] tâche b\n");
    depot.write("sub/deep/c.sdd", "Spec: C\n\nTasks:\n  [ ] tâche c\n");
    std::os::unix::fs::symlink("..", depot.root().join("sub/loop")).unwrap();
    let mut server = Harness::spawn(depot.root());
    server.initialize().await;
    let _ = server.response(1, Duration::from_secs(5)).await;

    server
        .request(2, "workspace/symbol", json!({"query": "tâche"}))
        .await;
    let reply = server.response(2, Duration::from_secs(10)).await;
    let symbols = reply["result"]
        .as_array()
        .expect("liste de symboles")
        .clone();
    let names: Vec<&str> = symbols.iter().filter_map(|s| s["name"].as_str()).collect();
    for attendu in ["tâche a", "tâche b", "tâche c"] {
        let occurrences = names.iter().filter(|nom| **nom == attendu).count();
        assert_eq!(
            occurrences, 1,
            "la tâche {attendu:?} apparaît une seule fois parmi {names:?} : {reply}"
        );
    }
}

// ── Aller à l'exigence (Scenario de la spec) ─────────────────────────────────

/// Scenario « aller à l'exigence » : une spec citant `dsd/x.md#FR-2`, la
/// définition demandée sur la référence atteint la ligne de FR-2 dans le
/// document (FR-2 est la ligne 6 du DSD, 1-based ⟹ ligne 5 en 0-based).
#[tokio::test]
async fn aller_a_l_exigence() {
    let depot = Depot::new();
    depot.exemple();
    let mut server = Harness::spawn(depot.root());
    server.initialize().await;
    let _ = server.response(1, Duration::from_secs(5)).await;

    // « dsd/x.md#FR-2 » est cité ligne 4 de racine.sdd (1-based) ⟹ ligne 3 en
    // 0-based ; le curseur y est posé sur la référence (character 8 = début du
    // jeton).
    server
        .request(
            2,
            "textDocument/definition",
            json!({
                "textDocument": {"uri": depot.uri("racine.sdd")},
                "position": {"line": 3, "character": 8}
            }),
        )
        .await;
    let reply = server.response(2, Duration::from_secs(5)).await;
    let result = reply["result"]
        .as_array()
        .expect("liste de localisations")
        .clone();
    assert_eq!(result.len(), 1, "une seule définition : {reply}");
    let (uri, line) = location_of(&result[0]);
    assert!(
        uri.ends_with("dsd/x.md"),
        "la définition cible dsd/x.md : {uri}"
    );
    assert_eq!(line, 5, "la ligne de FR-2 dans le document (0-based)");
}

/// Must : la définition sur un chemin cité simple (`./dsd/y.md`) atteint la
/// première ligne utile du document cible.
#[tokio::test]
async fn definition_sur_un_chemin_cite() {
    let depot = Depot::new();
    depot.exemple();
    let mut server = Harness::spawn(depot.root());
    server.initialize().await;
    let _ = server.response(1, Duration::from_secs(5)).await;

    // « ./dsd/y.md » est cité ligne 4 de racine.sdd (1-based) ⟹ ligne 3 en
    // 0-based ; le curseur y est posé sur le jeton (character 28 = milieu du
    // jeton « ./dsd/y.md », qui commence en character 24).
    server
        .request(
            2,
            "textDocument/definition",
            json!({
                "textDocument": {"uri": depot.uri("racine.sdd")},
                "position": {"line": 3, "character": 28}
            }),
        )
        .await;
    let reply = server.response(2, Duration::from_secs(5)).await;
    let result = reply["result"]
        .as_array()
        .expect("liste de localisations")
        .clone();
    assert_eq!(result.len(), 1, "une seule définition : {reply}");
    let (uri, line) = location_of(&result[0]);
    assert!(
        uri.ends_with("dsd/y.md"),
        "la définition cible dsd/y.md : {uri}"
    );
    // Première ligne utile de dsd/y.md : le titre (ligne 1, 1-based ⟹ 0 en
    // 0-based).
    assert_eq!(line, 0, "première ligne utile du document cible");
}

/// Must : aucun chemin hors de la racine n'est lu ni rendu — une référence
/// sortant du répertoire courant ne donne aucune définition (le fichier existe
/// hors racine : s'il était lu, la définition serait rendue).
#[tokio::test]
async fn definition_hors_de_la_racine_rendue_nulle() {
    let depot = Depot::new();
    depot.exemple();
    // Un fichier hors racine, citable mais jamais lu.
    std::fs::write(depot.hors().join("hors-racine.sdd"), "Spec: Hors\n").unwrap();
    // La source est écrite DANS la racine (lisible du buffer et du disque) :
    // le test porte sur la cible hors racine, pas sur une source absente.
    let source = "Spec: Source\n\nPurpose:\n  ../hors-racine.sdd\n";
    depot.write("source.sdd", source);
    let mut server = Harness::spawn(depot.root());
    server.initialize().await;
    let _ = server.response(1, Duration::from_secs(5)).await;

    // Document ouvert via une URI absolue : le contenu vient du buffer
    // (didOpen), la référence sortante ne doit rien rendre.
    let doc = depot.uri("source.sdd");
    server.did_open(&doc, source).await;
    server
        .request(
            2,
            "textDocument/definition",
            json!({
                "textDocument": {"uri": doc},
                "position": {"line": 3, "character": 4}
            }),
        )
        .await;
    let reply = server.response(2, Duration::from_secs(5)).await;
    assert!(
        reply["result"].is_null() || reply["result"].as_array().unwrap().is_empty(),
        "aucune définition hors racine : {reply}"
    );
}

// ── Références inverses ──────────────────────────────────────────────────────

/// Must : `textDocument/references` sur une référence rend ce qui cite le
/// fichier ou l'identifiant sous le curseur — ici `autre.sdd` cite
/// `dsd/x.md#FR-2`.
#[tokio::test]
async fn references_ce_qui_cite_le_fichier_ou_l_identifiant() {
    let depot = Depot::new();
    depot.exemple();
    let mut server = Harness::spawn(depot.root());
    server.initialize().await;
    let _ = server.response(1, Duration::from_secs(5)).await;

    // Curseur sur « dsd/x.md#FR-2 », ligne 4 de racine.sdd (1-based) ⟹ ligne 3
    // en 0-based.
    server
        .request(
            2,
            "textDocument/references",
            json!({
                "textDocument": {"uri": depot.uri("racine.sdd")},
                "position": {"line": 3, "character": 8},
                "context": {"includeDeclaration": true}
            }),
        )
        .await;
    let reply = server.response(2, Duration::from_secs(5)).await;
    let result = reply["result"]
        .as_array()
        .expect("liste de localisations")
        .clone();
    let cites: Vec<(String, i64)> = result.iter().map(location_of).collect();
    assert!(
        cites.iter().any(|(uri, _)| uri.ends_with("autre.sdd")),
        "autre.sdd cite dsd/x.md#FR-2 : {cites:?}"
    );
    // La citation de la spec elle-même (ligne 4, 1-based ⟹ 3 en 0-based) est
    // aussi une référence (includeDeclaration).
    assert!(
        cites
            .iter()
            .any(|(uri, line)| uri.ends_with("racine.sdd") && *line == 3),
        "la citation de départ est rendue : {cites:?}"
    );
    assert!(
        !cites.iter().any(|(uri, _)| uri.ends_with("dsd/y.md")),
        "dsd/y.md n'est pas cité : {cites:?}"
    );
}

// ── Survol ───────────────────────────────────────────────────────────────────

/// Must : `textDocument/hover` sur une référence survole la première ligne
/// utile de la cible — ici la ligne de FR-2 dans dsd/x.md.
#[tokio::test]
async fn hover_sur_une_reference_survole_la_cible() {
    let depot = Depot::new();
    depot.exemple();
    let mut server = Harness::spawn(depot.root());
    server.initialize().await;
    let _ = server.response(1, Duration::from_secs(5)).await;

    // Curseur sur « dsd/x.md#FR-2 », ligne 4 de racine.sdd (1-based) ⟹ ligne 3
    // en 0-based.
    server
        .request(
            2,
            "textDocument/hover",
            json!({
                "textDocument": {"uri": depot.uri("racine.sdd")},
                "position": {"line": 3, "character": 8}
            }),
        )
        .await;
    let reply = server.response(2, Duration::from_secs(5)).await;
    let value = reply["result"]["contents"]["value"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(
        value.contains("FR-2"),
        "le survol porte la cible FR-2 : {reply}"
    );
    assert!(
        value.contains("deuxième"),
        "le survol porte la ligne utile de la cible : {reply}"
    );
}

// ── Diagnostics depuis la CLI (tâche « diagnostics depuis la CLI ») ──────────

/// Chemin du fichier où le faux `specdd` journalise ses argv (posé dans
/// l'environnement du process serveur, hérité par le script).
const FAKE_ARGS_ENV: &str = "VNL_FAKE_SPECDD_ARGS";

/// Corps du faux `specdd` : journalise ses argv puis rend la forme JSON réelle
/// de `specdd lint --format json` — une unique erreur ligne 3 (1-based), code
/// de sortie 1 comme la CLI vraie quand `ok: false` (le serveur doit lire la
/// stdout malgré le code non nul). Le PATH du test ne contient QUE ce
/// répertoire : seuls les builtins du shell (`printf`) sont disponibles —
/// aucun appel externe (`cat` inclus) dans le script.
fn fake_specdd_script() -> String {
    format!(
        r#"#!/bin/sh
printf '%s\n' "$@" > "$VNL_FAKE_SPECDD_ARGS"
printf '%s\n' '{FAKE_DIAGNOSTIC_OUTPUT}'
exit 1
"#
    )
}

/// Sortie JSON du faux `specdd` (aucune apostrophe : quoting du `printf`).
/// Forme réelle de `specdd lint --format json` : une erreur ligne 3 (1-based).
const FAKE_DIAGNOSTIC_OUTPUT: &str = r#"{"directories":[{"path":"/","specs":[{"diagnostics":[{"code":"syntax","lineNumber":3,"message":"Section Inconnue non reconnue","path":"racine.sdd","severity":"error"}],"name":"racine.sdd","path":"racine.sdd"}]}],"errorCount":1,"filesChecked":1,"ok":false,"warningCount":0}"#;

/// Écrit le faux `specdd` exécutable (755) dans `root/specdd-bin`.
fn write_fake_specdd(root: &Path) {
    let dir = root.join("specdd-bin");
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("specdd");
    std::fs::write(&script, fake_specdd_script()).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// PATH réduit au seul répertoire du faux `specdd` : un specdd système n'est
/// jamais atteint (motif `path_fake_only` de `tests/hadolint_lsp.rs`).
fn path_fake_only(root: &Path) -> String {
    root.join("specdd-bin").to_string_lossy().into_owned()
}

/// Scenario « diagnostics de la CLI » : une CLI simulée rend une erreur ligne
/// 3 ; à l'ouverture ET à l'enregistrement du document, un diagnostic ligne 3
/// (2 en 0-based) avec son message est publié.
#[tokio::test]
async fn diagnostics_de_la_cli() {
    let depot = Depot::new();
    depot.exemple();
    write_fake_specdd(depot.hors());
    let mut server = Harness::spawn_with(depot.root(), &path_fake_only(depot.hors()));
    server.initialize().await;
    let _ = server.response(1, Duration::from_secs(5)).await;

    // Ouverture : lint immédiat, publication des diagnostics convertis.
    let doc = depot.uri("racine.sdd");
    server.did_open(&doc, SPEC).await;
    let opened = server.expect_publish(Duration::from_secs(5)).await;
    assert_eq!(opened["uri"], json!(doc), "URI du document linté");
    let diagnostics = opened["diagnostics"]
        .as_array()
        .expect("liste de diagnostics");
    assert_eq!(
        diagnostics.len(),
        1,
        "un seul diagnostic de la CLI simulée : {opened}"
    );
    assert_eq!(
        diagnostics[0]["range"]["start"]["line"],
        json!(2),
        "ligne 3 (1-based) ⟹ ligne 2 en 0-based : {diagnostics:?}"
    );
    assert_eq!(
        diagnostics[0]["message"],
        json!("Section Inconnue non reconnue"),
        "le message de la CLI est repris : {diagnostics:?}"
    );
    assert_eq!(diagnostics[0]["source"], json!("specdd"));
    assert_eq!(diagnostics[0]["severity"], json!(1), "error ⟹ 1");
    assert_eq!(diagnostics[0]["code"], json!("syntax"), "code verbatim");

    // Enregistrement : nouveau lint, nouvelle publication.
    server.did_save(&doc).await;
    let saved = server.expect_publish(Duration::from_secs(5)).await;
    assert_eq!(saved["uri"], json!(doc), "URI du document linté");
    assert_eq!(
        saved["diagnostics"][0]["range"]["start"]["line"],
        json!(2),
        "l'enregistrement republie le diagnostic ligne 3 : {saved}"
    );
}

/// Must : argv sans shell — le faux `specdd` voit exactement les argv
/// littéraux `lint --format json <chemin du fichier>` : aucun `sh -c`, aucune
/// interpolation d'une valeur LSP dans une commande shell.
#[tokio::test]
async fn argv_sans_shell() {
    let depot = Depot::new();
    depot.exemple();
    write_fake_specdd(depot.hors());
    let mut server = Harness::spawn_with(depot.root(), &path_fake_only(depot.hors()));
    server.initialize().await;
    let _ = server.response(1, Duration::from_secs(5)).await;

    server.did_open(&depot.uri("racine.sdd"), SPEC).await;
    let _ = server.expect_publish(Duration::from_secs(5)).await;

    let args_log = depot.root().join(".specdd-argv.log");
    let logged = std::fs::read_to_string(&args_log).expect("le faux specdd a journalisé ses argv");
    let attendu = format!(
        "lint\n--format\njson\n{}\n",
        depot
            .root()
            .join("racine.sdd")
            .canonicalize()
            .unwrap()
            .display()
    );
    assert_eq!(
        logged, attendu,
        "argv littéraux exacts, jamais de shell ni d'interpolation : {logged:?}"
    );
}

/// Must : CLI absente — aucun diagnostic (contribution vide `[]`), aucune
/// erreur : le serveur survit et répond encore à une requête.
#[tokio::test]
async fn cli_absente_sans_erreur() {
    let depot = Depot::new();
    depot.exemple();
    // PATH vide (spawn par défaut) : `specdd` introuvable.
    let mut server = Harness::spawn(depot.root());
    server.initialize().await;
    let _ = server.response(1, Duration::from_secs(5)).await;

    server.did_open(&depot.uri("racine.sdd"), SPEC).await;
    let published = server.expect_publish(Duration::from_secs(5)).await;
    assert_eq!(
        published["diagnostics"],
        json!([]),
        "CLI absente ⟹ aucun diagnostic : {published}"
    );

    server.request(2, "initialize", json!({})).await;
    let alive = server.response(2, Duration::from_secs(5)).await;
    assert!(
        alive.get("error").is_none(),
        "le serveur a survécu, sans erreur : {alive}"
    );
}
