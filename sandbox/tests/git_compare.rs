//! Tests d'intégration des trois routes de la relecture avant MR
//! (`sandbox/src/git_compare.sdd`) : `GET /git/compare`,
//! `GET /git/compare/diff` et `POST /git/compare/refresh`, sur des dépôts
//! git temporaires (arène : dépôt `seed` → clone bare `remote.git` →
//! worktree `wt` racine du serveur + second clone `other` pour pousser
//! « dans le dos » de `wt`). Un test par Scenario de la spec, taggé par son
//! titre.
#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::assert_is_empty
    )
)]

use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;
use vanyline_sandbox::auth::test_support;
use vanyline_sandbox::{AppState, build_app};

// ── Helpers ───────────────────────────────────────────────────────────────────

/// Jeton d'Owner de test signé par la clé de test — le seul mode d'accès
/// (aucun contournement : cf. auth.sdd).
fn bearer() -> String {
    format!(
        "Bearer {}",
        test_support::mint_owner_token(
            test_support::TEST_OWNER,
            test_support::TEST_AUDIENCE,
            test_support::TEST_ISSUER,
            3600,
        )
    )
}

/// `AppState` pointant `root` comme `sandbox_root`, avec le jeton d'Owner de
/// test (mêmes étapes que `tests/http.rs`).
fn app_for(root: &Path) -> axum::Router {
    let config = Arc::new(test_support::test_config(root));
    let auth = Arc::new(test_support::auth_state(config.clone()));
    let (fs_events, fs_flush) = vanyline_sandbox::fs_push_channels();
    let state = AppState {
        vscode: std::sync::Arc::new(vanyline_sandbox::vscode::VsCode::new(&config)),
        health: vanyline_sandbox::health::CodeHealth::new(config.clone()),
        jobs: std::sync::Arc::new(vanyline_sandbox::jobs::Jobs::new(std::sync::Arc::clone(
            &config,
        ))),
        config,
        auth,
        tickets: vanyline_sandbox::ws::ticket::TicketStore::new(),
        lsp: std::sync::Arc::new(vanyline_sandbox::lsp::LspManager::default()),
        fs_events,
        fs_flush,
    };
    build_app(state)
}

fn run_git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(dir)
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?} failed in {}", dir.display());
}

fn git_stdout(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?} failed in {}: {}",
        dir.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

async fn body_json(body: Body) -> serde_json::Value {
    let bytes = body.collect().await.unwrap().to_bytes();
    // Corps vide (fallback 404 d'axum, routes non montées) → Null : l'assert
    // de statut du test échoue alors avec un message lisible.
    if bytes.is_empty() {
        return serde_json::Value::Null;
    }
    serde_json::from_slice(&bytes).unwrap()
}

/// `GET <uri>` avec le jeton d'Owner de test ; rend (statut, corps JSON).
async fn get_json(app: &axum::Router, uri: &str) -> (StatusCode, serde_json::Value) {
    let req = Request::builder()
        .method(Method::GET)
        .uri(uri)
        .header("authorization", bearer())
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let json = body_json(resp.into_body()).await;
    (status, json)
}

/// `POST <uri>` avec le jeton d'Owner de test ; rend (statut, corps JSON).
async fn post_json(app: &axum::Router, uri: &str) -> (StatusCode, serde_json::Value) {
    let req = Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header("authorization", bearer())
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let json = body_json(resp.into_body()).await;
    (status, json)
}

/// Topologie git : `seed` (commit initial `init` sur `main`, avec les
/// fichiers de `seed_files`) → `remote.git` (clone bare) → `wt` (clone de
/// `remote`, racine du serveur) + `other` (second clone, pour pousser sur
/// `remote` sans que `wt` le sache).
struct Topology {
    /// Arène temporaire (doit vivre aussi longtemps que les worktrees).
    _tmp: tempfile::TempDir,
    /// Dépôt d'origine — son HEAD est le commit de base de la comparaison.
    seed: PathBuf,
    /// Worktree servi par le serveur (`sandbox_root` des tests).
    wt: PathBuf,
    /// Second clone — pousse « dans le dos » de `wt`.
    other: PathBuf,
}

fn make_topology(seed_files: &[(&str, &str)]) -> Topology {
    let tmp = tempfile::tempdir().unwrap();
    let seed = tmp.path().join("seed");
    fs::create_dir_all(&seed).unwrap();
    run_git(&seed, &["init", "-q", "-b", "main"]);
    run_git(&seed, &["config", "user.email", "t@t"]);
    run_git(&seed, &["config", "user.name", "t"]);
    fs::write(seed.join("base.txt"), "base\n").unwrap();
    for (name, content) in seed_files {
        fs::write(seed.join(name), content).unwrap();
    }
    run_git(&seed, &["add", "-A"]);
    run_git(&seed, &["commit", "-qm", "init"]);

    let remote = tmp.path().join("remote.git");
    run_git(
        tmp.path(),
        &[
            "clone",
            "-q",
            "--bare",
            seed.to_str().unwrap(),
            remote.to_str().unwrap(),
        ],
    );

    let wt = tmp.path().join("wt");
    run_git(
        tmp.path(),
        &[
            "clone",
            "-q",
            remote.to_str().unwrap(),
            wt.to_str().unwrap(),
        ],
    );
    run_git(&wt, &["config", "user.email", "t@t"]);
    run_git(&wt, &["config", "user.name", "t"]);

    let other = tmp.path().join("other");
    run_git(
        tmp.path(),
        &[
            "clone",
            "-q",
            remote.to_str().unwrap(),
            other.to_str().unwrap(),
        ],
    );
    run_git(&other, &["config", "user.email", "t@t"]);
    run_git(&other, &["config", "user.name", "t"]);

    Topology {
        _tmp: tmp,
        seed,
        wt,
        other,
    }
}

// ── Scenarios de `git_compare.sdd` ────────────────────────────────────────────

/// Scenario `commits, travail en cours et fichier neuf` : une branche avec
/// un commit, une modification non commitée et un fichier non suivi — les
/// trois fichiers sont listés, le dernier à l'état `untracked`.
#[tokio::test]
async fn commits_travail_en_cours_et_fichier_neuf() {
    let topo = make_topology(&[("a.txt", "one\ntwo\nthree\n"), ("c.txt", "x\n")]);
    let wt = topo.wt.clone();
    run_git(&wt, &["checkout", "-q", "-b", "feature"]);
    // Commit sur la branche : modification de `a.txt` (deux→TWO, +four).
    fs::write(wt.join("a.txt"), "one\nTWO\nthree\nfour\n").unwrap();
    run_git(&wt, &["add", "a.txt"]);
    run_git(&wt, &["commit", "-qm", "branch commit"]);
    // Modification non commitée : `c.txt` (+y).
    fs::write(wt.join("c.txt"), "x\ny\n").unwrap();
    // Fichier non suivi : `new.txt` (3 lignes).
    fs::write(wt.join("new.txt"), "u1\nu2\nu3\n").unwrap();

    let seed_sha = git_stdout(&topo.seed, &["rev-parse", "HEAD"]);
    let app = app_for(&wt);
    let (status, json) = get_json(&app, "/git/compare").await;
    assert_eq!(status, StatusCode::OK, "{json}");

    assert_eq!(json["base"]["branch"], "main");
    assert_eq!(json["base"]["merge_base"], seed_sha);
    assert_eq!(
        json["base"]["merge_base"].as_str().unwrap().len(),
        40,
        "merge_base doit être un SHA 40 hex : {json}"
    );
    // Clone local (hardlinks) : pas de FETCH_HEAD → refreshed_at absent.
    assert!(json["base"]["refreshed_at"].is_null(), "{json}");
    assert_eq!(json["truncated"], false);

    let files = json["files"].as_array().unwrap();
    assert_eq!(files.len(), 3, "{json}");
    // Triée par chemin.
    let paths: Vec<&str> = files.iter().map(|f| f["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["a.txt", "c.txt", "new.txt"]);

    // Commit de la branche : modifié, +2/−1 (numstat).
    assert_eq!(files[0]["state"], "modified");
    assert_eq!(files[0]["additions"], 2);
    assert_eq!(files[0]["deletions"], 1);
    assert_eq!(files[0]["binary"], false);
    assert!(files[0]["old_path"].is_null());

    // Modification non commitée : modifié, +1/−0.
    assert_eq!(files[1]["state"], "modified");
    assert_eq!(files[1]["additions"], 1);
    assert_eq!(files[1]["deletions"], 0);

    // Le dernier : non suivi, lignes comptées en lisant le fichier.
    assert_eq!(files[2]["state"], "untracked");
    assert_eq!(files[2]["additions"], 3);
    assert_eq!(files[2]["deletions"], 0);
    assert_eq!(files[2]["binary"], false);
    assert!(files[2]["old_path"].is_null());
}

/// Scenario `la base avancée ne compte pas` : un commit arrivé sur
/// `origin/main` après le point de divergence — son fichier n'est pas listé.
#[tokio::test]
async fn la_base_avancee_ne_compte_pas() {
    let topo = make_topology(&[]);
    let wt = topo.wt.clone();
    run_git(&wt, &["checkout", "-q", "-b", "feature"]);
    fs::write(wt.join("a.txt"), "A\n").unwrap();
    run_git(&wt, &["add", "a.txt"]);
    run_git(&wt, &["commit", "-qm", "branch change"]);
    // Commit arrivé sur `origin/main` APRÈS le point de divergence.
    run_git(&wt, &["checkout", "-q", "main"]);
    fs::write(wt.join("b.txt"), "B\n").unwrap();
    run_git(&wt, &["add", "b.txt"]);
    run_git(&wt, &["commit", "-qm", "upstream change"]);
    run_git(&wt, &["push", "-q", "origin", "main"]);
    run_git(&wt, &["checkout", "-q", "feature"]);

    let seed_sha = git_stdout(&topo.seed, &["rev-parse", "HEAD"]);
    let app = app_for(&wt);
    let (status, json) = get_json(&app, "/git/compare").await;
    assert_eq!(status, StatusCode::OK, "{json}");
    // Le point de divergence est le commit initial, pas la base avancée.
    assert_eq!(json["base"]["merge_base"], seed_sha);

    let files = json["files"].as_array().unwrap();
    assert_eq!(files.len(), 1, "{json}");
    assert_eq!(files[0]["path"], "a.txt");
    assert_eq!(files[0]["state"], "added");
    assert!(
        !json.to_string().contains("b.txt"),
        "le fichier arrivé sur origin/main ne doit pas être listé : {json}"
    );
}

/// Scenario `fichier neuf de plus de 8 Kio` : un fichier non suivi de 500
/// lignes (plus de 8 Kio, sans octet nul) — `additions` vaut 500 : seule la
/// détection binaire est bornée à 8 Kio, jamais le comptage des lignes.
#[tokio::test]
async fn fichier_neuf_de_plus_de_8_kio() {
    let topo = make_topology(&[]);
    // 500 lignes de 26 octets ≈ 13 Kio : bien au-delà de la fenêtre de
    // détection binaire (8 Kio), sans octet nul.
    let mut content = String::new();
    for i in 0..500u32 {
        let _ = writeln!(content, "line {i:04} abcdefghijklmnop");
    }
    assert!(
        content.len() > 8 * 1024,
        "le fichier doit dépasser 8 Kio : {}",
        content.len()
    );
    fs::write(topo.wt.join("big.txt"), &content).unwrap();

    let app = app_for(&topo.wt);
    let (status, json) = get_json(&app, "/git/compare").await;
    assert_eq!(status, StatusCode::OK, "{json}");

    let files = json["files"].as_array().unwrap();
    assert_eq!(files.len(), 1, "{json}");
    assert_eq!(files[0]["path"], "big.txt");
    assert_eq!(files[0]["state"], "untracked");
    assert_eq!(files[0]["additions"], 500, "{json}");
    assert_eq!(files[0]["deletions"], 0, "{json}");
    assert_eq!(files[0]["binary"], false, "{json}");
}

/// Scenario `renommage` : un fichier renommé et modifié — un seul fichier
/// `renamed` dans la liste, et un patch (avec `old_path`) qui montre la
/// modification.
#[tokio::test]
async fn renommage() {
    let mut doc = String::new();
    for i in 1..=10 {
        writeln!(doc, "line {i}").expect("write sur un String ne peut pas échouer");
    }
    let topo = make_topology(&[("doc.txt", &doc)]);
    let wt = topo.wt.clone();
    run_git(&wt, &["checkout", "-q", "-b", "feature"]);
    run_git(&wt, &["mv", "doc.txt", "renamed.txt"]);
    fs::write(wt.join("renamed.txt"), format!("{doc}added line\n")).unwrap();
    run_git(&wt, &["add", "-A"]);
    run_git(&wt, &["commit", "-qm", "rename and modify"]);

    let app = app_for(&wt);
    let (status, json) = get_json(&app, "/git/compare").await;
    assert_eq!(status, StatusCode::OK, "{json}");
    let files = json["files"].as_array().unwrap();
    // Un SEUL fichier `renamed` (pas D doc.txt + A renamed.txt).
    assert_eq!(files.len(), 1, "{json}");
    assert_eq!(files[0]["path"], "renamed.txt");
    assert_eq!(files[0]["old_path"], "doc.txt");
    assert_eq!(files[0]["state"], "renamed");
    assert_eq!(files[0]["additions"], 1);
    assert_eq!(files[0]["deletions"], 0);
    assert_eq!(files[0]["binary"], false);

    // Le diff avec `old_path` montre la modification.
    let (status, diff) =
        get_json(&app, "/git/compare/diff?path=renamed.txt&old_path=doc.txt").await;
    assert_eq!(status, StatusCode::OK, "{diff}");
    assert_eq!(diff["path"], "renamed.txt");
    assert_eq!(diff["binary"], false);
    assert_eq!(diff["too_large"], false);
    let patch = diff["patch"].as_str().expect("patch attendu");
    assert!(
        patch.contains("rename to renamed.txt"),
        "le patch doit porter le renommage : {patch}"
    );
    assert!(
        patch.contains("+added line"),
        "le patch doit montrer la modification : {patch}"
    );
}

/// Scenario `binaire et trop gros` : un fichier binaire et un patch de plus
/// de 512 Kio — `binary: true` puis `too_large: true`, sans patch.
#[tokio::test]
async fn binaire_et_trop_gros() {
    let topo = make_topology(&[("blob.bin", "\x00\x01\x02binary\x00data\n")]);
    let wt = topo.wt.clone();
    run_git(&wt, &["checkout", "-q", "-b", "feature"]);
    // Fichier binaire MODIFIÉ (commité) : git rend « Binary files … differ ».
    let mut modified_blob = b"\x00\x01\x02binary\x00data\n".to_vec();
    modified_blob.extend_from_slice(&[0xff, 0xfe]);
    fs::write(wt.join("blob.bin"), &modified_blob).unwrap();
    run_git(&wt, &["add", "blob.bin"]);
    run_git(&wt, &["commit", "-qm", "touch binary"]);
    // Patch de plus de 512 Kio : 50 000 lignes ajoutées (~600 Kio).
    let mut big = String::new();
    for i in 0..50_000 {
        writeln!(big, "line {i}").expect("write sur un String ne peut pas échouer");
    }
    fs::write(wt.join("big.txt"), &big).unwrap();
    run_git(&wt, &["add", "big.txt"]);
    run_git(&wt, &["commit", "-qm", "big file"]);

    let app = app_for(&wt);

    // Liste : le binaire est déclaré via le numstat `-\t-`.
    let (status, json) = get_json(&app, "/git/compare").await;
    assert_eq!(status, StatusCode::OK, "{json}");
    let files = json["files"].as_array().unwrap();
    let blob = files
        .iter()
        .find(|f| f["path"] == "blob.bin")
        .expect("blob.bin dans la liste");
    assert_eq!(blob["state"], "modified");
    assert_eq!(blob["binary"], true);
    assert!(blob["additions"].is_null());
    assert!(blob["deletions"].is_null());

    // Diff du binaire : pas de patch, `binary: true`.
    let (status, diff) = get_json(&app, "/git/compare/diff?path=blob.bin").await;
    assert_eq!(status, StatusCode::OK, "{diff}");
    assert_eq!(diff["binary"], true);
    assert!(diff["patch"].is_null());
    assert_eq!(diff["too_large"], false);

    // Diff trop gros : pas de patch, `too_large: true` — jamais tronqué.
    let (status, diff) = get_json(&app, "/git/compare/diff?path=big.txt").await;
    assert_eq!(status, StatusCode::OK, "{diff}");
    assert_eq!(diff["too_large"], true);
    assert!(diff["patch"].is_null());
    assert_eq!(diff["binary"], false);
}

/// `git_compare.sdd` `Handles` (pas un Scenario) : « pour un non suivi,
/// `git diff --no-index -- /dev/null <chemin>` » — le patch d'un fichier non
/// suivi est rendu sans erreur (exit 1 de git = différence) ; un non suivi
/// binaire est déclaré `binary: true` sans patch.
#[tokio::test]
async fn diff_fichier_non_suivi_via_no_index() {
    let topo = make_topology(&[]);
    let wt = topo.wt.clone();
    fs::write(wt.join("neuf.txt"), "n1\nn2\nn3\n").unwrap();
    let mut bin = b"contenu".to_vec();
    bin.push(0);
    fs::write(wt.join("neuf.bin"), &bin).unwrap();

    let app = app_for(&wt);

    // Non suivi texte : patch complet (lignes ajoutées), pas binaire, pas trop gros.
    let (status, diff) = get_json(&app, "/git/compare/diff?path=neuf.txt").await;
    assert_eq!(status, StatusCode::OK, "{diff}");
    assert_eq!(diff["path"], "neuf.txt");
    assert_eq!(diff["binary"], false);
    assert_eq!(diff["too_large"], false);
    let patch = diff["patch"].as_str().expect("patch attendu");
    assert!(patch.contains("+n1"), "patch --no-index attendu : {patch}");
    assert!(patch.contains("+n3"), "patch --no-index attendu : {patch}");

    // Non suivi binaire : octet nul dans les 8 premiers Kio → pas de patch.
    let (status, diff) = get_json(&app, "/git/compare/diff?path=neuf.bin").await;
    assert_eq!(status, StatusCode::OK, "{diff}");
    assert_eq!(diff["binary"], true);
    assert!(diff["patch"].is_null());
}

/// Scenario `chemin évadé` : `path=../../etc/passwd` — 500 `VNL-SBX-015`
/// portant le chemin utilisateur d'origine (idem pour `old_path`).
#[tokio::test]
async fn chemin_evade() {
    let topo = make_topology(&[]);
    let app = app_for(&topo.wt);

    let (status, json) = get_json(&app, "/git/compare/diff?path=../../etc/passwd").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{json}");
    assert_eq!(
        json["error"],
        "VNL-SBX-015: path escapes sandbox root: ../../etc/passwd"
    );

    // `old_path` est tout aussi confiné que `path`.
    let (status, json) = get_json(&app, "/git/compare/diff?path=f.txt&old_path=../evil.txt").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{json}");
    assert_eq!(
        json["error"],
        "VNL-SBX-015: path escapes sandbox root: ../evil.txt"
    );
}

/// Scenario `rafraîchir` : un commit poussé sur le dépôt distant après le
/// clone — `POST /git/compare/refresh` fait avancer `refreshed_at` et la
/// branche locale n'a pas bougé.
#[tokio::test]
async fn rafraichir() {
    let topo = make_topology(&[]);
    let wt = topo.wt.clone();
    let app = app_for(&wt);

    let local_main_before = git_stdout(&wt, &["rev-parse", "main"]);
    let (status, before) = get_json(&app, "/git/compare").await;
    assert_eq!(status, StatusCode::OK, "{before}");
    let merge_base_before = before["base"]["merge_base"]
        .as_str()
        .expect("merge_base")
        .to_string();
    // Clone local (hardlinks) : pas de FETCH_HEAD avant le premier fetch.
    assert!(before["base"]["refreshed_at"].is_null(), "{before}");

    // Commit poussé sur le dépôt distant après le clone (dans le dos de wt).
    run_git(&topo.other, &["checkout", "-q", "main"]);
    fs::write(topo.other.join("pushed.txt"), "from other\n").unwrap();
    run_git(&topo.other, &["add", "pushed.txt"]);
    run_git(&topo.other, &["commit", "-qm", "pushed upstream"]);
    run_git(&topo.other, &["push", "-q", "origin", "main"]);
    let remote_main = git_stdout(&topo.other, &["rev-parse", "main"]);

    // Rafraîchissement : fetch de la base.
    let (status, after) = post_json(&app, "/git/compare/refresh").await;
    assert_eq!(status, StatusCode::OK, "{after}");
    assert_eq!(after["branch"], "main");
    // `refreshed_at` avance : absent avant, présent (RFC3339 UTC) après.
    let refreshed = after["refreshed_at"]
        .as_str()
        .expect("refreshed_at après fetch");
    assert!(
        refreshed.ends_with('Z'),
        "RFC3339 UTC attendu : {refreshed}"
    );
    // merge_base inchangé : la branche locale n'est pas déplacée par le fetch.
    assert_eq!(after["merge_base"], merge_base_before);

    // La branche locale n'a pas bougé ; `origin/main` a rattrapé le distant.
    assert_eq!(git_stdout(&wt, &["rev-parse", "main"]), local_main_before);
    assert_eq!(git_stdout(&wt, &["rev-parse", "origin/main"]), remote_main);
}

/// Scenario `sans base` : un dépôt sans branche par défaut ni distante ni
/// locale — 500 `VNL-SBX-017`.
#[tokio::test]
async fn sans_base() {
    let tmp = tempfile::tempdir().unwrap();
    // `main` naissant (aucun commit), aucun remote : ni `origin/main` ni
    // `main` local n'existent.
    run_git(tmp.path(), &["init", "-q", "-b", "main"]);

    let app = app_for(tmp.path());
    let (status, json) = get_json(&app, "/git/compare").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{json}");
    assert!(
        json["error"].as_str().unwrap().contains("VNL-SBX-017"),
        "VNL-SBX-017 attendu : {json}"
    );

    // Le diff partage la résolution de base.
    let (status, json) = get_json(&app, "/git/compare/diff?path=x").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{json}");
    assert!(
        json["error"].as_str().unwrap().contains("VNL-SBX-017"),
        "VNL-SBX-017 attendu : {json}"
    );
}

/// `git_compare.sdd` `Must` : « Monter les trois routes derrière la même
/// authentification que `/git/*` » — 401 sans jeton, comme les routes git
/// existantes (lib.sdd `routes_git_sans_auth_retourne_401`).
#[tokio::test]
async fn compare_routes_sans_auth_retourne_401() {
    let tmp = tempfile::tempdir().unwrap();
    let app = app_for(tmp.path());
    let requests = [
        (Method::GET, "/git/compare"),
        (Method::GET, "/git/compare/diff?path=a.txt"),
        (Method::POST, "/git/compare/refresh"),
    ];
    for (method, uri) in requests {
        let req = Request::builder()
            .method(method.clone())
            .uri(uri)
            .body(Body::empty())
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "{method} {uri}");
    }
}
