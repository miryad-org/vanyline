//! Relecture avant MR : les trois routes qui comparent tout ce que la
//! sandbox change par rapport à la branche par défaut (spec
//! `./git_compare.sdd`, `dsd/app/review.md#P-1`).
//!
//! `GET /git/compare` (base résolue + liste des fichiers changés depuis le
//! point de divergence), `GET /git/compare/diff?path=&old_path=` (patch d'un
//! fichier) et `POST /git/compare/refresh` (`git fetch` de la base). «
//! Changé » couvre les commits, les modifications non commitées et les
//! fichiers non suivis (`DEC-1`) ; la comparaison part du `merge-base`
//! (`FR-2`), jamais des commits arrivés sur la base depuis.
//!
//! Argv structuré, jamais de shell, `--` avant tout chemin ; confinement des
//! chemins via [`crate::tools_impl::confine_path`] comme
//! [`crate::git`] ; erreurs dans l'enveloppe [`crate::git::GitError`]
//! (`VNL-SBX-015` évasion, `VNL-SBX-017` base introuvable, `VNL-SBX-018`
//! fetch en échec). Chaque commande git s'exécute dans une tâche
//! [`tokio::task::spawn_blocking`] (même convention que `./git.rs`) — seule
//! exception contractée : le `fetch` du refresh, qui porte un timeout de 60 s
//! et passe donc par [`tokio::process`] (interruption = kill du processus).

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, Read};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::{
    Json,
    extract::{Query, State},
};
use serde::{Deserialize, Serialize};

use crate::AppState;
use crate::git::{GitError, ref_exists, resolve_default_branch, run_git};

/// Plafond de la liste de `GET /git/compare` : 2000 fichiers, puis
/// `truncated: true` (`git_compare.sdd`, `Handles`).
const COMPARE_MAX_FILES: usize = 2000;

/// Plafond du patch de `GET /git/compare/diff` : au-delà de 512 Kio,
/// `too_large: true` et `patch` absent — jamais un patch tronqué
/// (`git_compare.sdd`, `Handles`).
const MAX_PATCH_BYTES: usize = 512 * 1024;

/// Fenêtre de détection binaire : un octet nul dans les 8 premiers Kio
/// déclare le fichier binaire (`git_compare.sdd`, `Handles`).
const BINARY_PROBE_BYTES: usize = 8 * 1024;

/// Timeout du `git fetch --prune origin` du refresh : interrompu après 60 s
/// (`VNL-SBX-018`, `git_compare.sdd`, `Handles`).
const FETCH_TIMEOUT: Duration = Duration::from_secs(60);

// ── Types JSON ────────────────────────────────────────────────────────────────

/// Base de la comparaison (`git_compare.sdd`, `Exposes` — `@CompareBase`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CompareBase {
    /// Nom de la branche par défaut résolue (même résolution que
    /// [`crate::git`], repli `"main"` inclus).
    pub branch: String,
    /// Point de divergence : SHA 40 hex de `git merge-base <base> HEAD`.
    pub merge_base: String,
    /// Date la plus récente des deux `FETCH_HEAD` (dépôt commun et worktree),
    /// en RFC3339 UTC avec millisecondes ; `None` si aucun n'existe.
    pub refreshed_at: Option<String>,
}

/// État d'un fichier dans la liste de comparaison (`git_compare.sdd`,
/// `Exposes` — les cinq états contractés).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangedState {
    /// `A`.
    Added,
    /// `M` (et `T` typechange, traité comme modifié — précédent
    /// [`crate::git::FileState`]).
    Modified,
    /// `D`.
    Deleted,
    /// `R` (et `C` copie, traitée comme renommée — précédent
    /// [`crate::git::FileState`]).
    Renamed,
    /// Non suivi (`git ls-files --others --exclude-standard`).
    Untracked,
}

/// Un fichier changé par rapport à la base (`git_compare.sdd`, `Exposes` —
/// `@ChangedFile`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChangedFile {
    /// Chemin relatif à la racine du worktree.
    pub path: String,
    /// Chemin d'origine pour un renommage ; `None` sinon.
    pub old_path: Option<String>,
    /// État mappé depuis `--name-status` (ou `untracked` pour les non suivis).
    pub state: ChangedState,
    /// Lignes ajoutées (`None` pour un binaire, un non suivi illisible ou une
    /// entrée sans numstat).
    pub additions: Option<u32>,
    /// Lignes supprimées (`None` pour un binaire ou une entrée sans numstat ;
    /// `0` pour un non suivi).
    pub deletions: Option<u32>,
    /// `true` si le fichier est binaire (numstat `-\t-` ou octet nul dans les
    /// 8 premiers Kio pour un non suivi).
    pub binary: bool,
}

/// Réponse de `GET /git/compare` (`git_compare.sdd`, `Exposes` —
/// `@CompareResponse`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CompareResponse {
    /// Base résolue après le dernier `fetch` connu.
    pub base: CompareBase,
    /// Fichiers changés, triés par chemin, plafonnés à
    /// [`COMPARE_MAX_FILES`].
    pub files: Vec<ChangedFile>,
    /// `true` si la liste a été tronquée au plafond.
    pub truncated: bool,
}

/// Query de `GET /git/compare/diff` (`git_compare.sdd`, `Accepts`).
#[derive(Debug, Deserialize)]
pub struct CompareDiffParams {
    /// Chemin requis (manquant → rejet automatique axum, comme
    /// [`crate::git::DiffParams`]) ; confiné à la racine du worktree.
    pub path: String,
    /// Chemin d'origine pour un renommage ; confiné lui aussi.
    #[serde(default)]
    pub old_path: Option<String>,
}

/// Réponse de `GET /git/compare/diff` (`git_compare.sdd`, `Exposes` —
/// `@CompareDiff`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CompareDiff {
    /// Chemin utilisateur BRUT (celui reçu dans la query, comme
    /// [`crate::git::DiffResponse`]).
    pub path: String,
    /// Patch unifié (`None` si binaire ou trop gros — jamais tronqué).
    pub patch: Option<String>,
    /// `true` si le fichier est binaire.
    pub binary: bool,
    /// `true` si le patch dépasse [`MAX_PATCH_BYTES`].
    pub too_large: bool,
}

// ── Résolution de la base ─────────────────────────────────────────────────────

/// Base résolue pour la comparaison : branche par défaut, référence effective
/// et point de divergence.
struct ResolvedBase {
    /// Nom de la branche par défaut résolue.
    branch: String,
    /// Référence de base : `origin/<défaut>` si `refs/remotes/origin/<défaut>`
    /// existe, sinon la branche locale `<défaut>`.
    base_ref: String,
    /// SHA 40 hex de `git merge-base <base_ref> HEAD`.
    merge_base: String,
}

/// Résout la base de la comparaison (`git_compare.sdd`, `Handles`) : branche
/// par défaut comme dans `./git.sdd`, référence `origin/<défaut>` sinon la
/// branche locale, point de divergence `git merge-base <référence> HEAD`.
///
/// # Errors
///
/// [`GitError::NoBase`] (VNL-SBX-017, `500`) si aucune base n'existe (ni
/// `origin/<défaut>` ni `<défaut>`) ou s'il n'y a pas d'ancêtre commun ;
/// [`GitError::CommandFailed`] (VNL-SBX-004) si git n'est pas lançable.
fn resolve_base(root: &str) -> Result<ResolvedBase, GitError> {
    let branch = resolve_default_branch(root);
    let origin_ref = format!("refs/remotes/origin/{branch}");
    let base_ref = if ref_exists(root, &origin_ref)? {
        format!("origin/{branch}")
    } else if ref_exists(root, &format!("refs/heads/{branch}"))? {
        branch.clone()
    } else {
        return Err(GitError::NoBase {
            detail: format!("neither 'origin/{branch}' nor local '{branch}' exists"),
        });
    };
    let merge_base = merge_base(root, &base_ref)?.ok_or_else(|| GitError::NoBase {
        detail: format!("no common ancestor between '{base_ref}' and HEAD"),
    })?;
    Ok(ResolvedBase {
        branch,
        base_ref,
        merge_base,
    })
}

/// `git merge-base <base_ref> HEAD` — `None` s'il n'y a pas d'ancêtre commun
/// (exit 1), [`GitError::NoBase`] sur toute autre défaillance de la
/// résolution de base (sortie inattendue, git en échec : VNL-SBX-017 — les
/// deux causes contractées par `git_compare.sdd`, `Raises`).
///
/// # Errors
///
/// [`GitError::NoBase`] (VNL-SBX-017, `500`) ; [`GitError::CommandFailed`]
/// (VNL-SBX-004, `500`) si git n'est pas lançable.
fn merge_base(root: &str, base_ref: &str) -> Result<Option<String>, GitError> {
    let (code, stdout, stderr) = run_git_code(&["-C", root, "merge-base", base_ref, "HEAD"])?;
    match code {
        Some(0) => {
            let sha = stdout.trim();
            if sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()) {
                Ok(Some(sha.to_string()))
            } else {
                Err(GitError::NoBase {
                    detail: format!("merge-base output is not a 40-hex SHA: {sha:?}"),
                })
            }
        }
        // exit 1 : pas d'ancêtre commun entre les deux refs.
        Some(1) => Ok(None),
        _ => Err(GitError::NoBase {
            detail: format!("git merge-base failed: {stderr}"),
        }),
    }
}

/// Exécute `git` et rend (code de sortie, stdout, stderr) — échec de spawn →
/// [`GitError::CommandFailed`] (VNL-SBX-004). Doublon assumé de
/// [`crate::git::run_git`] : ce helper a besoin du code de sortie (`merge-base`
/// distingue l'absence d'ancêtre commun des autres échecs), que `run_git`
/// n'expose pas.
fn run_git_code(args: &[&str]) -> Result<(Option<i32>, String, String), GitError> {
    let output = Command::new("git")
        .args(args)
        .output()
        .map_err(|e| GitError::CommandFailed {
            args: args.iter().map(std::string::ToString::to_string).collect(),
            status: e.to_string(),
            stderr: String::new(),
        })?;
    Ok((
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    ))
}

/// Date (RFC3339 UTC, millisecondes) la plus récente des deux fichiers
/// `FETCH_HEAD` — celui du dépôt commun et celui du worktree
/// (`git_compare.sdd`, `Handles`) ; `None` si aucun n'existe ou si les
/// répertoires git ne se résolvent pas. Ne rend jamais d'erreur : l'absence
/// de date est un état normal (aucun fetch connu).
fn refreshed_at(root: &str) -> Option<String> {
    let mut best: Option<SystemTime> = None;
    for flag in ["--git-dir", "--git-common-dir"] {
        let Ok(out) = run_git(&["-C", root, "rev-parse", flag]) else {
            continue;
        };
        let dir = Path::new(out.trim());
        // Chemin relatif (cas usuel `.git` rendu par `-C`) résolu contre la
        // racine du worktree — pas contre le cwd du processus serveur (cf. le
        // `[?]` de git.sdd sur resolve_default_branch).
        let dir = if dir.is_absolute() {
            dir.to_path_buf()
        } else {
            Path::new(root).join(dir)
        };
        // let-chain (édition 2024) : les deux `if let` imbriqués du premier
        // jet rendent un seul niveau — le harnais refuse les `if` collapsibles.
        if let Ok(meta) = fs::metadata(dir.join("FETCH_HEAD"))
            && let Ok(mtime) = meta.modified()
            && best.is_none_or(|best| mtime > best)
        {
            best = Some(mtime);
        }
    }
    best.map(format_rfc3339_millis)
}

// ── Liste des fichiers changés ────────────────────────────────────────────────

/// Liste complète (`git_compare.sdd`, `Handles`) : suivis par
/// `git diff -M --name-status -z <merge_base>` et `--numstat -z` (le working
/// tree contre le point de divergence — commits, index et modifications
/// ensemble), non suivis par `git ls-files --others --exclude-standard -z`.
/// Triée par chemin, plafonnée à [`COMPARE_MAX_FILES`].
///
/// # Errors
///
/// [`GitError::CommandFailed`] (VNL-SBX-004, `500`) si git échoue,
/// [`GitError::ParseFailed`] (VNL-SBX-005, `500`) sur sortie inattendue.
fn changed_files(root: &Path, merge_base: &str) -> Result<(Vec<ChangedFile>, bool), GitError> {
    let root_str = root.to_string_lossy().into_owned();
    let name_status = run_git(&[
        "-C",
        &root_str,
        "diff",
        "-M",
        "--name-status",
        "-z",
        merge_base,
    ])?;
    let numstat = run_git(&["-C", &root_str, "diff", "-M", "--numstat", "-z", merge_base])?;
    let untracked = run_git(&[
        "-C",
        &root_str,
        "ls-files",
        "--others",
        "--exclude-standard",
        "-z",
    ])?;
    merge_changed_files(&name_status, &numstat, &untracked, root)
}

/// Fusionne les trois sorties `-z` en la liste triée et tronquée : une entrée
/// par fichier suivi (statu + comptages numstat joints par chemin) plus une
/// entrée par fichier non suivi (lignes comptées en lisant le fichier).
/// Fonction quasi pure (seule lecture disque : les non suivis) — testable
/// directement.
///
/// # Errors
///
/// [`GitError::ParseFailed`] (VNL-SBX-005, `500`) sur sortie git inattendue.
fn merge_changed_files(
    name_status_z: &str,
    numstat_z: &str,
    untracked_z: &str,
    root: &Path,
) -> Result<(Vec<ChangedFile>, bool), GitError> {
    let counts = parse_numstat_z(numstat_z)?;
    let mut files: Vec<ChangedFile> = Vec::new();
    for entry in parse_name_status_z(name_status_z)? {
        let (additions, deletions, binary) = counts
            .get(&entry.path)
            .copied()
            .unwrap_or((None, None, false));
        files.push(ChangedFile {
            path: entry.path,
            old_path: entry.old_path,
            state: entry.state,
            additions,
            deletions,
            binary,
        });
    }
    for path in untracked_z
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(String::from)
    {
        // Lignes ajoutées comptées en lisant le fichier ENTIER en flux (la
        // fenêtre de 8 Kio ne borne que la détection binaire) ; un octet nul
        // dans les 8 premiers Kio le déclare binaire (additions/deletions
        // absents).
        let (additions, deletions, binary) = match read_binary_probe(&root.join(&path)) {
            Some(bytes) if has_nul_prefix(&bytes) => (None, None, true),
            Some(_) => {
                let lines = fs::File::open(root.join(&path))
                    .ok()
                    .and_then(|file| count_lines(std::io::BufReader::new(file)));
                (lines, Some(0), false)
            }
            // Illisible : comptages impossibles, jamais une erreur (la liste
            // reste truthful sur l'existence du fichier).
            None => (None, None, false),
        };
        files.push(ChangedFile {
            path,
            old_path: None,
            state: ChangedState::Untracked,
            additions,
            deletions,
            binary,
        });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let truncated = files.len() > COMPARE_MAX_FILES;
    if truncated {
        files.truncate(COMPARE_MAX_FILES);
    }
    Ok((files, truncated))
}

/// Une entrée de `git diff -M --name-status -z` : état mappé, chemin, ancien
/// chemin (renommage/copie).
#[derive(Debug)]
struct NameStatusEntry {
    /// État mappé depuis le caractère de statut.
    state: ChangedState,
    /// Chemin (cible pour un renommage).
    path: String,
    /// Chemin d'origine pour un renommage/copie.
    old_path: Option<String>,
}

/// Parse la sortie de `git diff -M --name-status -z <base>` : entrées
/// NUL-terminées `statut\0chemin\0`, et `statut\0ancien\0nouveau\0` pour un
/// renommage/copie (score optionnel après la lettre — ordre observé et
/// recoupé avec le format non-`-z` `R<score>\t<ancien>\t<nouveau>`).
/// `T` (typechange) → [`ChangedState::Modified`], `C` (copie) →
/// [`ChangedState::Renamed`] (précédents [`crate::git::FileState`]) ; tout
/// autre caractère → [`GitError::ParseFailed`] (défensif : git ne rend que
/// A/C/D/M/R/T pour `git diff <commit>`).
///
/// # Errors
///
/// [`GitError::ParseFailed`] (VNL-SBX-005, `500`) sur statut inconnu ou
/// champ manquant.
fn parse_name_status_z(out: &str) -> Result<Vec<NameStatusEntry>, GitError> {
    let fields: Vec<&str> = out.split('\0').collect();
    let mut entries = Vec::new();
    let mut it = fields.iter().peekable();
    while let Some(token) = it.next() {
        if token.is_empty() {
            continue;
        }
        let status = token.chars().next().unwrap_or(' ');
        let old_path = if status == 'R' || status == 'C' {
            Some(
                it.next()
                    .copied()
                    .ok_or_else(|| GitError::ParseFailed {
                        line_no: entries.len().saturating_add(1),
                        line: token.to_string(),
                    })?
                    .to_string(),
            )
        } else {
            None
        };
        let path = it
            .next()
            .copied()
            .ok_or_else(|| GitError::ParseFailed {
                line_no: entries.len().saturating_add(1),
                line: token.to_string(),
            })?
            .to_string();
        let state = match status {
            'A' => ChangedState::Added,
            'M' | 'T' => ChangedState::Modified,
            'D' => ChangedState::Deleted,
            'R' | 'C' => ChangedState::Renamed,
            _ => {
                return Err(GitError::ParseFailed {
                    line_no: entries.len().saturating_add(1),
                    line: token.to_string(),
                });
            }
        };
        entries.push(NameStatusEntry {
            state,
            path,
            old_path,
        });
    }
    Ok(entries)
}

/// Comptages numstat d'un fichier : (ajouts, retraits, binaire).
type NumstatCounts = (Option<u32>, Option<u32>, bool);

/// Parse la sortie de `git diff -M --numstat -z <base>` :
/// `ajouts\tretraits\tchemin\0`, binaire `-\t-\tchemin\0`, et renommage
/// `ajouts\tretraits\t\0ancien\0nouveau\0` (clé : le chemin NOUVEAU, pour
/// la jointure avec `--name-status`). `splitn(3, '\t')` garde le reste
/// (tabs dans les chemins) dans la dernière part.
///
/// # Errors
///
/// [`GitError::ParseFailed`] (VNL-SBX-005, `500`) sur comptage non numérique.
fn parse_numstat_z(out: &str) -> Result<HashMap<String, NumstatCounts>, GitError> {
    let fields: Vec<&str> = out.split('\0').collect();
    let mut map: HashMap<String, NumstatCounts> = HashMap::new();
    let mut it = fields.iter();
    while let Some(field) = it.next() {
        if field.is_empty() {
            continue;
        }
        let mut parts = field.splitn(3, '\t');
        let add = parts.next().unwrap_or("-");
        let del = parts.next().unwrap_or("-");
        let path_part = parts.next().unwrap_or("");
        let counts = parse_counts(add, del)?;
        if path_part.is_empty() {
            // Renommage/copie : ancien chemin puis nouveau chemin, chacun en
            // champ NUL séparé. La clé est le chemin nouveau. Champ manquant
            // (sortie tronquée, inattendue) : entrée ignorée — git pilote
            // cette sortie. let-chain (édition 2024) : l'ancien chemin est
            // consommé puis jeté, seul le nouveau compte.
            if let Some(_old) = it.next()
                && let Some(new) = it.next()
                && !new.is_empty()
            {
                map.insert((*new).to_string(), counts);
            }
        } else {
            map.insert(path_part.to_string(), counts);
        }
    }
    Ok(map)
}

/// Comptages d'une entrée numstat : `-\t-` (binaire) → (None, None, true) ;
/// sinon deux entiers.
///
/// # Errors
///
/// [`GitError::ParseFailed`] (VNL-SBX-005, `500`) sur comptage non numérique.
fn parse_counts(add: &str, del: &str) -> Result<NumstatCounts, GitError> {
    if add == "-" || del == "-" {
        return Ok((None, None, true));
    }
    let additions = add.parse::<u32>().map_err(|_| GitError::ParseFailed {
        line_no: 0,
        line: add.to_string(),
    })?;
    let deletions = del.parse::<u32>().map_err(|_| GitError::ParseFailed {
        line_no: 0,
        line: del.to_string(),
    })?;
    Ok((Some(additions), Some(deletions), false))
}

// ── Détection binaire et comptage de lignes ───────────────────────────────────

/// Lit au plus les [`BINARY_PROBE_BYTES`] premiers octets de `path` — la
/// fenêtre de détection binaire (`git_compare.sdd`, `Handles`). `None` si le
/// fichier est absent ou illisible.
fn read_binary_probe(path: &Path) -> Option<Vec<u8>> {
    let file = fs::File::open(path).ok()?;
    let limit = u64::try_from(BINARY_PROBE_BYTES).unwrap_or(u64::MAX);
    let mut buf = Vec::new();
    file.take(limit).read_to_end(&mut buf).ok()?;
    Some(buf)
}

/// `true` si un octet nul apparaît dans `bytes` (fenêtre déjà bornée par
/// [`read_binary_probe`]).
fn has_nul_prefix(bytes: &[u8]) -> bool {
    bytes.contains(&0)
}

/// Nombre de lignes d'un flux : chaque `\n` compte, et une dernière ligne
/// sans `\n` final compte aussi (`wc -l` + ligne partielle). Lecture par
/// blocs — le fichier n'est jamais chargé entièrement en mémoire, et la
/// fenêtre de 8 Kio de la détection binaire ne borne jamais le comptage
/// (`git_compare.sdd`, Scenario `fichier neuf de plus de 8 Kio`). `None` si
/// le flux devient illisible en cours de lecture.
fn count_lines<R: BufRead>(mut reader: R) -> Option<u32> {
    let mut lines: u32 = 0;
    // Un flux vide compte 0 ligne ; toute autre dernière ligne est partielle.
    let mut last_byte_newline = true;
    let mut chunk = [0u8; BINARY_PROBE_BYTES];
    loop {
        let read = match reader.read(&mut chunk) {
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        };
        if read == 0 {
            break;
        }
        for &b in &chunk[..read] {
            if b == b'\n' {
                lines = lines.saturating_add(1);
            }
        }
        last_byte_newline = chunk[read.saturating_sub(1)] == b'\n';
    }
    if !last_byte_newline {
        lines = lines.saturating_add(1);
    }
    Some(lines)
}

// ── Patch d'un fichier ────────────────────────────────────────────────────────

/// Rend le patch final (`git_compare.sdd`, `Handles`) : binaire (marqueur git
/// « Binary files … differ ») → `patch` absent ; au-delà de
/// [`MAX_PATCH_BYTES`] → `too_large: true`, `patch` absent — jamais un patch
/// tronqué.
fn finish_patch(user_path: &str, stdout: String) -> CompareDiff {
    let binary = stdout
        .lines()
        .any(|l| l.starts_with("Binary files ") && l.ends_with(" differ"));
    if binary {
        return CompareDiff {
            path: user_path.to_string(),
            patch: None,
            binary: true,
            too_large: false,
        };
    }
    if stdout.len() > MAX_PATCH_BYTES {
        return CompareDiff {
            path: user_path.to_string(),
            patch: None,
            binary: false,
            too_large: true,
        };
    }
    CompareDiff {
        path: user_path.to_string(),
        patch: Some(stdout),
        binary: false,
        too_large: false,
    }
}

/// Patch d'un fichier non suivi : binaire (octet nul dans les 8 premiers Kio)
/// → pas de patch ; sinon `git diff --no-index -- /dev/null <chemin>` (code
/// de sortie 1 = différence, pas une erreur), puis plafond
/// [`MAX_PATCH_BYTES`].
///
/// # Errors
///
/// [`GitError::DiffFailed`] (VNL-SBX-007, `500`) sur tout autre code de
/// sortie de `git diff --no-index` ; [`GitError::CommandFailed`]
/// (VNL-SBX-004, `500`) si git n'est pas lançable.
fn diff_untracked(root: &Path, rel: &str, user_path: &str) -> Result<CompareDiff, GitError> {
    let abs = root.join(rel);
    if read_binary_probe(&abs).is_some_and(|bytes| has_nul_prefix(&bytes)) {
        return Ok(CompareDiff {
            path: user_path.to_string(),
            patch: None,
            binary: true,
            too_large: false,
        });
    }
    let root_str = root.to_string_lossy().into_owned();
    let (code, stdout, stderr) = run_git_code(&[
        "-C",
        &root_str,
        "diff",
        "--no-index",
        "--",
        "/dev/null",
        rel,
    ])?;
    // Exit 0 = identiques (fichier vide), 1 = différence (cas nominal d'un
    // fichier neuf) ; tout autre code est une vraie erreur.
    match code {
        Some(0 | 1) => Ok(finish_patch(user_path, stdout)),
        _ => Err(GitError::DiffFailed {
            path: user_path.to_string(),
            status: code.map_or_else(|| "signal".to_string(), |c| c.to_string()),
            stderr,
        }),
    }
}

/// Confinement d'un chemin utilisateur à la racine du worktree (mêmes règles
/// que `/git/diff`, [`crate::tools_impl::confine_path`] via
/// [`crate::git`]) ; évasion → [`GitError::InvalidPath`] portant le chemin
/// UTILISATEUR d'origine.
fn confine_relative(root: &Path, user_path: &str) -> Result<String, GitError> {
    let confined =
        crate::tools_impl::confine_path(root, user_path).map_err(|_| GitError::InvalidPath {
            path: user_path.to_string(),
        })?;
    confined
        .strip_prefix(root)
        .map(|rel| rel.to_string_lossy().into_owned())
        .map_err(|_| GitError::InvalidPath {
            path: confined.to_string_lossy().into_owned(),
        })
}

/// Patch d'un fichier suivi par rapport au point de divergence
/// (`git_compare.sdd`, `Handles`) : `git diff -M <merge_base> -- [<old_path>]
/// <path>`, binaire par marqueur git, plafond [`MAX_PATCH_BYTES`].
///
/// # Errors
///
/// [`GitError::NoBase`] (VNL-SBX-017, `500`) si la base ne se résout pas,
/// [`GitError::InvalidPath`] (VNL-SBX-015, `500`) sur évasion de confinement,
/// [`GitError::DiffFailed`] (VNL-SBX-007, `500`) sur exit ≠ 0 de `git diff`,
/// [`GitError::CommandFailed`] (VNL-SBX-004, `500`) si git n'est pas lançable.
fn diff_tracked(
    root: &Path,
    rel: &str,
    old_rel: Option<&str>,
    user_path: &str,
) -> Result<CompareDiff, GitError> {
    let root_str = root.to_string_lossy().into_owned();
    let base = resolve_base(&root_str)?;
    let mut args: Vec<String> = vec![
        "-C".to_string(),
        root_str.clone(),
        "diff".to_string(),
        "-M".to_string(),
        base.merge_base.clone(),
        "--".to_string(),
    ];
    if let Some(old) = old_rel {
        args.push(old.to_string());
    }
    args.push(rel.to_string());
    let refs: Vec<&str> = args.iter().map(std::string::String::as_str).collect();
    let stdout = match run_git(&refs) {
        Ok(s) => s,
        Err(GitError::CommandFailed { status, stderr, .. }) => {
            return Err(GitError::DiffFailed {
                path: user_path.to_string(),
                status,
                stderr,
            });
        }
        Err(e) => return Err(e),
    };
    Ok(finish_patch(user_path, stdout))
}

// ── Refresh ───────────────────────────────────────────────────────────────────

/// `git fetch --prune origin` sous le timeout de [`FETCH_TIMEOUT`]
/// (`git_compare.sdd`, `Handles`) : authentification comme le `push` de
/// `./git.rs` (clé SSH de l'Owner provisionnée, env hérité du serveur, aucun
/// `GIT_*` posé) ; à l'échéance le processus est interrompu
/// ([`tokio::process::Command::kill_on_drop`]) et l'échec porte
/// [`GitError::FetchFailed`] (VNL-SBX-018) avec le stderr git ou le message
/// d'interruption. Les branches locales ne sont jamais déplacées par un
/// fetch.
///
/// # Errors
///
/// [`GitError::FetchFailed`] (VNL-SBX-018, `500`) si le fetch échoue ou est
/// interrompu après 60 s.
async fn run_fetch(root: &Path) -> Result<(), GitError> {
    let root_str = root.to_string_lossy().into_owned();
    let outcome = tokio::process::Command::new("git")
        .args(["-C", &root_str, "fetch", "--prune", "origin"])
        .kill_on_drop(true)
        .output();
    let output = match tokio::time::timeout(FETCH_TIMEOUT, outcome).await {
        Ok(Ok(out)) => out,
        Ok(Err(e)) => {
            return Err(GitError::FetchFailed {
                stderr: format!("could not execute git: {e}"),
            });
        }
        Err(_) => {
            return Err(GitError::FetchFailed {
                stderr: format!("fetch interrupted after {}s", FETCH_TIMEOUT.as_secs()),
            });
        }
    };
    if !output.status.success() {
        return Err(GitError::FetchFailed {
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        });
    }
    Ok(())
}

// ── Base courante (réponse du refresh) ────────────────────────────────────────

/// Base courante : résolution + `refreshed_at` (appelé après fetch pour le
/// refresh, et en tête de liste pour `GET /git/compare`).
///
/// # Errors
///
/// [`GitError::NoBase`] (VNL-SBX-017, `500`) si aucune base n'existe ou pas
/// d'ancêtre commun ; [`GitError::CommandFailed`] (VNL-SBX-004, `500`) si git
/// n'est pas lançable.
fn compare_base(root: &Path) -> Result<CompareBase, GitError> {
    let root_str = root.to_string_lossy().into_owned();
    let base = resolve_base(&root_str)?;
    tracing::debug!(
        branch = %base.branch,
        base_ref = %base.base_ref,
        merge_base = %base.merge_base,
        "base de comparaison résolue"
    );
    Ok(CompareBase {
        branch: base.branch,
        merge_base: base.merge_base,
        refreshed_at: refreshed_at(&root_str),
    })
}

// ── Handlers ──────────────────────────────────────────────────────────────────

/// `GET /git/compare` — base résolue et liste des fichiers changés depuis le
/// point de divergence (commits, modifications non commitées et non suivis
/// compris — `DEC-1`).
///
/// # Errors
///
/// [`GitError::NoBase`] (VNL-SBX-017, `500`) si aucune base n'existe ou pas
/// d'ancêtre commun ; [`GitError::CommandFailed`] (VNL-SBX-004, `500`) et
/// [`GitError::ParseFailed`] (VNL-SBX-005, `500`) pour les commandes git.
///
/// # Panics
///
/// Si la tâche `spawn_blocking` panique elle-même (`.expect` sur le
/// `JoinHandle`, harnais tooling.sdd) — pas de panic interne connue.
#[allow(clippy::expect_used)] // JoinError signifie un panic interne, pas une erreur git normale
pub async fn handle_compare(
    State(state): State<AppState>,
) -> Result<Json<CompareResponse>, GitError> {
    let root = state.config.sandbox_root.clone();
    let result = tokio::task::spawn_blocking(move || {
        let base = compare_base(&root)?;
        let (files, truncated) = changed_files(&root, &base.merge_base)?;
        Ok::<_, GitError>(CompareResponse {
            base,
            files,
            truncated,
        })
    })
    .await
    .expect("handle_compare blocking task panicked");
    result.map(Json)
}

/// `GET /git/compare/diff?path=&old_path=` — patch d'un fichier par rapport
/// au point de divergence ; non suivi via `git diff --no-index` ; binaire ou
/// au-delà de 512 Kio annoncé, jamais tronqué (`FR-4`).
///
/// # Errors
///
/// [`GitError::InvalidPath`] (VNL-SBX-015, `500`) sur évasion de confinement
/// (`path` ou `old_path`) ; [`GitError::NoBase`] (VNL-SBX-017, `500`) si la
/// base ne se résout pas ; [`GitError::DiffFailed`] (VNL-SBX-007, `500`) sur
/// exit ≠ 0 de `git diff`.
///
/// # Panics
///
/// Si la tâche `spawn_blocking` panique elle-même (`.expect` sur le
/// `JoinHandle`, harnais tooling.sdd) — pas de panic interne connue.
#[allow(clippy::expect_used)] // JoinError signifie un panic interne, pas une erreur git normale
pub async fn handle_compare_diff(
    State(state): State<AppState>,
    Query(params): Query<CompareDiffParams>,
) -> Result<Json<CompareDiff>, GitError> {
    let root = state.config.sandbox_root.clone();
    // Confinement des DEUX chemins avant tout argv (VNL-SBX-015 portant le
    // chemin utilisateur d'origine, comme /git/diff).
    let rel = confine_relative(&root, &params.path)?;
    let old_rel = match &params.old_path {
        Some(op) => Some(confine_relative(&root, op)?),
        None => None,
    };
    let user_path = params.path;
    let result = tokio::task::spawn_blocking(move || {
        // Non suivi ? `git ls-files --others` le liste s'il est non suivi
        // (hors .gitignore) — sinon il est suivi (ou absent du worktree).
        let root_str = root.to_string_lossy().into_owned();
        let untracked = run_git(&[
            "-C",
            &root_str,
            "ls-files",
            "--others",
            "--exclude-standard",
            "--",
            &rel,
        ])?;
        if !untracked.trim().is_empty() {
            return diff_untracked(&root, &rel, &user_path);
        }
        diff_tracked(&root, &rel, old_rel.as_deref(), &user_path)
    })
    .await
    .expect("handle_compare_diff blocking task panicked");
    result.map(Json)
}

/// `POST /git/compare/refresh` — `git fetch --prune origin` de la base
/// (timeout 60 s), puis la base après fetch (`FR-3`, `DEC-2`). Les branches
/// locales ne sont jamais déplacées.
///
/// # Errors
///
/// [`GitError::FetchFailed`] (VNL-SBX-018, `500`) si le fetch échoue ou est
/// interrompu ; [`GitError::NoBase`] (VNL-SBX-017, `500`) si la base ne se
/// résout pas après fetch.
///
/// # Panics
///
/// Si la tâche `spawn_blocking` panique elle-même (`.expect` sur le
/// `JoinHandle`, harnais tooling.sdd) — pas de panic interne connue.
#[allow(clippy::expect_used)] // JoinError signifie un panic interne, pas une erreur git normale
pub async fn handle_compare_refresh(
    State(state): State<AppState>,
) -> Result<Json<CompareBase>, GitError> {
    let root = state.config.sandbox_root.clone();
    run_fetch(&root).await?;
    let result = tokio::task::spawn_blocking(move || compare_base(&root))
        .await
        .expect("handle_compare_refresh blocking task panicked");
    result.map(Json)
}

// ── Date RFC3339 (sans dépendance : le graphe du crate n'en fournit aucune
// et git_compare.sdd ne contracte aucune bibliothèque de date) ────────────────

/// Formate un `SystemTime` en RFC3339 UTC avec millisecondes
/// (`YYYY-MM-DDTHH:MM:SS.mmmZ`). Les instants antérieurs à l'epoch (jamais
/// observés sur un mtime de fichier) sont bornés à l'epoch.
fn format_rfc3339_millis(t: SystemTime) -> String {
    let millis: i64 = match t.duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_millis()).unwrap_or(i64::MAX),
        Err(_) => 0,
    };
    let secs = millis.div_euclid(1000);
    let ms = u32::try_from(millis.rem_euclid(1000)).unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = tod / 3600;
    let minute = (tod / 60) % 60;
    let second = tod % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{ms:03}Z")
}

/// Convertit un nombre de jours depuis l'epoch (1970-01-01) en
/// (année, mois, jour) — algorithme de Howard Hinnant « `civil_from_days` »
/// (domaine public), calendrier grégorien, jours négatifs compris. Opérations
/// saturantes : le harnais interdit `+`/`-` bruts (tooling.sdd) et les bornes
/// i64 sont inatteignables pour un mtime.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days.saturating_add(719_468);
    let era = if z >= 0 { z } else { z.saturating_sub(146_096) } / 146_097;
    let doe = z.saturating_sub(era.saturating_mul(146_097));
    let yoe = (doe
        .saturating_sub(doe / 1460)
        .saturating_add(doe / 36_524)
        .saturating_sub(doe / 146_096))
        / 365;
    let year = yoe.saturating_add(era.saturating_mul(400));
    let doy = doe.saturating_sub(
        yoe.saturating_mul(365)
            .saturating_add(yoe / 4)
            .saturating_sub(yoe / 100),
    );
    let mp = doy.saturating_mul(5).saturating_add(2) / 153;
    let day = doy
        .saturating_sub(mp.saturating_mul(153).saturating_add(2) / 5)
        .saturating_add(1);
    let month = if mp < 10 {
        mp.saturating_add(3)
    } else {
        mp.saturating_sub(9)
    };
    let year = if month <= 2 {
        year.saturating_add(1)
    } else {
        year
    };
    let (day, month) = (
        u32::try_from(day).unwrap_or(0),
        u32::try_from(month).unwrap_or(0),
    );
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::{
        ChangedState, MAX_PATCH_BYTES, civil_from_days, count_lines, finish_patch,
        format_rfc3339_millis, has_nul_prefix, merge_changed_files, parse_name_status_z,
        parse_numstat_z,
    };
    use crate::git::GitError;
    use std::fmt::Write;
    use std::time::{Duration, UNIX_EPOCH};

    // ── parse_name_status_z ──────────────────────────────────────────────────

    #[test]
    fn parse_name_status_z_statuts_simiples() {
        let out = "M\u{0}keep.txt\u{0}A\u{0}blob.bin\u{0}D\u{0}old.txt\u{0}";
        let entries = parse_name_status_z(out).unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].state, ChangedState::Modified);
        assert_eq!(entries[0].path, "keep.txt");
        assert_eq!(entries[0].old_path, None);
        assert_eq!(entries[1].state, ChangedState::Added);
        assert_eq!(entries[2].state, ChangedState::Deleted);
    }

    #[test]
    fn parse_name_status_z_renommage_avec_score() {
        // Ordre observé (`-z`) : statut\0ancien\0nouveau\0 — recoupé avec le
        // format non `-z` `R<score>\t<ancien>\t<nouveau>`.
        let out = "R086\u{0}doc.txt\u{0}renamed.txt\u{0}";
        let entries = parse_name_status_z(out).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].state, ChangedState::Renamed);
        assert_eq!(entries[0].path, "renamed.txt");
        assert_eq!(entries[0].old_path.as_deref(), Some("doc.txt"));
    }

    #[test]
    fn parse_name_status_z_typechange_et_copie() {
        // `-z` : statut\0ANCIEN\0NOUVEAU — `orig.txt` copiée en `copy.txt`.
        let out = "T\u{0}link.txt\u{0}C100\u{0}orig.txt\u{0}copy.txt\u{0}";
        let entries = parse_name_status_z(out).unwrap();
        assert_eq!(entries[0].state, ChangedState::Modified);
        assert_eq!(entries[1].state, ChangedState::Renamed);
        assert_eq!(entries[1].path, "copy.txt");
        assert_eq!(entries[1].old_path.as_deref(), Some("orig.txt"));
    }

    #[test]
    fn parse_name_status_z_statut_inconnu_rejette() {
        let out = "X\u{0}mystere.txt\u{0}";
        let err = parse_name_status_z(out).unwrap_err();
        assert!(
            matches!(err, GitError::ParseFailed { .. }),
            "ParseFailed attendu : {err:?}"
        );
    }

    #[test]
    fn parse_name_status_z_sortie_vide() {
        assert!(parse_name_status_z("").unwrap().is_empty());
    }

    // ── parse_numstat_z ──────────────────────────────────────────────────────

    #[test]
    fn parse_numstat_z_comptages_binaires_et_renommage() {
        let out = "-\t-\tblob.bin\u{0}1\t3\tkeep.txt\u{0}2\t0\t\0old.txt\0new.txt\u{0}";
        let map = parse_numstat_z(out).unwrap();
        assert_eq!(map["blob.bin"], (None, None, true));
        assert_eq!(map["keep.txt"], (Some(1), Some(3), false));
        // La clé du renommage est le chemin NOUVEAU.
        assert_eq!(map["new.txt"], (Some(2), Some(0), false));
        assert!(!map.contains_key("old.txt"));
    }

    #[test]
    fn parse_numstat_z_chemin_avec_tab() {
        let out = "1\t0\twe\tird.txt\u{0}";
        let map = parse_numstat_z(out).unwrap();
        assert_eq!(map["we\tird.txt"], (Some(1), Some(0), false));
    }

    #[test]
    fn parse_numstat_z_comptage_non_numerique_rejette() {
        let out = "abc\t0\tf.txt\u{0}";
        assert!(matches!(
            parse_numstat_z(out),
            Err(GitError::ParseFailed { .. })
        ));
    }

    // ── merge_changed_files ──────────────────────────────────────────────────

    #[test]
    fn merge_changed_files_joint_statut_et_comptages() {
        let tmp = tempfile::tempdir().unwrap();
        let name_status = "M\u{0}a.txt\u{0}R086\u{0}old.txt\u{0}new.txt\u{0}";
        let numstat = "2\t1\ta.txt\u{0}1\t0\t\0old.txt\0new.txt\u{0}";
        let (files, truncated) = merge_changed_files(name_status, numstat, "", tmp.path()).unwrap();
        assert!(!truncated);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].path, "a.txt");
        assert_eq!(files[0].state, ChangedState::Modified);
        assert_eq!(files[0].additions, Some(2));
        assert_eq!(files[0].deletions, Some(1));
        assert_eq!(files[1].path, "new.txt");
        assert_eq!(files[1].state, ChangedState::Renamed);
        assert_eq!(files[1].old_path.as_deref(), Some("old.txt"));
        assert_eq!(files[1].additions, Some(1));
    }

    #[test]
    fn merge_changed_files_non_suivis_comptes_et_tries() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("z.txt"), "l1\nl2\n").unwrap();
        std::fs::write(tmp.path().join("a.txt"), "l1\n").unwrap();
        let (files, _) = merge_changed_files("", "", "z.txt\u{0}a.txt\u{0}", tmp.path()).unwrap();
        // Triés par chemin, lignes comptées en lisant le fichier.
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].path, "a.txt");
        assert_eq!(files[0].state, ChangedState::Untracked);
        assert_eq!(files[0].additions, Some(1));
        assert_eq!(files[0].deletions, Some(0));
        assert!(!files[0].binary);
        assert_eq!(files[1].path, "z.txt");
        assert_eq!(files[1].additions, Some(2));
    }

    #[test]
    fn merge_changed_files_non_suivi_binaire() {
        let tmp = tempfile::tempdir().unwrap();
        let mut bytes = b"texte".to_vec();
        bytes.push(0);
        std::fs::write(tmp.path().join("bin.dat"), &bytes).unwrap();
        let (files, _) = merge_changed_files("", "", "bin.dat\u{0}", tmp.path()).unwrap();
        assert!(files[0].binary);
        assert_eq!(files[0].additions, None);
        assert_eq!(files[0].deletions, None);
    }

    #[test]
    fn merge_changed_files_plafonne_et_tronque() {
        // 2001 chemins non suivis fictifs (absents du disque : comptages
        // absents) → 2000 listés, truncated.
        let tmp = tempfile::tempdir().unwrap();
        let mut untracked = String::new();
        for i in 0..2001_u32 {
            // Séparateur `-z` : NUL en fin de champ (pas `\n`).
            write!(untracked, "f{i:05}\u{0}").expect("write sur un String");
        }
        let (files, truncated) = merge_changed_files("", "", &untracked, tmp.path()).unwrap();
        assert!(truncated);
        assert_eq!(files.len(), 2000);
        // Triés par chemin.
        assert!(files.windows(2).all(|w| w[0].path <= w[1].path));
        // Exactement 2000 : pas de troncature.
        let mut untracked_2000 = String::new();
        for i in 0..2000_u32 {
            write!(untracked_2000, "f{i:05}\u{0}").expect("write sur un String");
        }
        let (files, truncated) = merge_changed_files("", "", &untracked_2000, tmp.path()).unwrap();
        assert!(!truncated);
        assert_eq!(files.len(), 2000);
    }

    // ── Détection binaire / lignes ───────────────────────────────────────────

    #[test]
    fn has_nul_prefix_detecte_le_octet_nul() {
        assert!(has_nul_prefix(&[0, 1, 2]));
        assert!(has_nul_prefix(&[1, 0, 2]));
        assert!(!has_nul_prefix(&[1, 2, 3]));
        assert!(!has_nul_prefix(&[]));
    }

    #[test]
    fn count_lines_compte_lignes_et_ligne_partielle() {
        use std::io::Cursor;
        let count = |bytes: &[u8]| count_lines(Cursor::new(bytes));
        assert_eq!(count(b""), Some(0));
        assert_eq!(count(b"a"), Some(1));
        assert_eq!(count(b"a\n"), Some(1));
        assert_eq!(count(b"a\nb"), Some(2));
        assert_eq!(count(b"a\nb\n"), Some(2));
    }

    // ── finish_patch ─────────────────────────────────────────────────────────

    #[test]
    fn finish_patch_marqueur_binaire_sans_patch() {
        let out = "diff --git a/b b/b\nBinary files a/b and b/b differ\n";
        let d = finish_patch("b", out.to_string());
        assert!(d.binary);
        assert_eq!(d.patch, None);
        assert!(!d.too_large);
    }

    #[test]
    fn finish_patch_trop_gros_sans_patch() {
        let big = "x".repeat(MAX_PATCH_BYTES.saturating_add(1));
        let d = finish_patch("f", big);
        assert!(d.too_large);
        assert_eq!(d.patch, None);
        assert!(!d.binary);
    }

    #[test]
    fn finish_patch_nominal_rend_le_patch() {
        let out = "--- a/f\n+++ b/f\n@@ -1 +1 @@\n-a\n+b\n";
        let d = finish_patch("f", out.to_string());
        assert_eq!(d.patch.as_deref(), Some(out));
        assert!(!d.binary);
        assert!(!d.too_large);
    }

    // ── Date RFC3339 ─────────────────────────────────────────────────────────

    #[test]
    fn format_rfc3339_dates_connues() {
        let cases: [(u64, &str); 5] = [
            (0, "1970-01-01T00:00:00.000Z"),
            (951_782_400, "2000-02-29T00:00:00.000Z"), // jour bissextile
            (946_684_799, "1999-12-31T23:59:59.000Z"),
            (1_704_067_200, "2024-01-01T00:00:00.000Z"),
            (1_735_689_600, "2025-01-01T00:00:00.000Z"),
        ];
        for (secs, expected) in cases {
            let t = UNIX_EPOCH + Duration::from_secs(secs);
            assert_eq!(format_rfc3339_millis(t), expected, "pour {secs}s");
        }
    }

    #[test]
    fn format_rfc3339_millisecondes() {
        let t = UNIX_EPOCH + Duration::from_millis(123);
        assert_eq!(format_rfc3339_millis(t), "1970-01-01T00:00:00.123Z");
    }

    #[test]
    fn civil_from_days_jours_connus() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        // 2000-02-29 : 11016 jours depuis l'epoch (951782400 / 86400) ;
        // 11017 est le 2000-03-01.
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
        assert_eq!(civil_from_days(11_017), (2000, 3, 1));
    }
}
