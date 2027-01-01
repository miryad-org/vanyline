//! Logique de l'utilitaire `vanyline-maint` : maintenance des workspaces git
//! des Projects (clone bare, fetch, purge). Invoqué par les Jobs du controller
//! avec des arguments en argv — jamais via un shell.

use std::path::Path;
use std::process::Command;

/// Répertoire (relatif à la racine du workspace) du clone bare.
/// Doit rester identique à `controller/src/project.rs::bare_repo_path`.
pub const BARE_REPO_DIR: &str = "repo.git";

/// Répertoire (relatif) des worktrees. Utilisé par `checkout`/`remove`
/// (tâche suivante) et par `purge` (cette tâche).
pub const WORKTREES_DIR: &str = "worktrees";

/// Répertoire (relatif) racine des caches.
pub const CACHE_DIR: &str = "cache";

/// Nom du répertoire de cache pour un identifiant donné.
/// Doit rester identique à `controller/src/project.rs::cache_dir_name`.
#[must_use]
pub fn cache_dir_name(cache: &str) -> String {
    match cache {
        "pnpm" => "pnpm-store".to_string(),
        other => other.to_string(),
    }
}

/// Chemin (relatif) du répertoire de cache : `cache/<cache_dir_name>`.
/// Doit rester identique à `controller/src/project.rs::cache_path`.
#[must_use]
pub fn cache_path(cache: &str) -> String {
    format!("cache/{}", cache_dir_name(cache))
}

/// Erreur de l'utilitaire de maintenance — chaque variante porte son
/// identifiant `VNL-MAINT-NNN` (contrat `Raises` de `maint.sdd`).
#[derive(Debug, thiserror::Error)]
pub enum MaintError {
    /// `VNL-MAINT-001` — nom de branche invalide : refus local (vide, `-`
    /// initial, caractère de contrôle) ou refus de `git check-ref-format`.
    #[error("VNL-MAINT-001: invalid branch name '{name}': {reason}")]
    InvalidBranch {
        /// Nom rejeté.
        name: String,
        /// Raison du refus (motif local, stderr `trim()` de `check-ref-format`
        /// ou message d'échec de spawn).
        reason: String,
    },

    /// `VNL-MAINT-002` — URL/chemin de repo invalide (vide, `-` initial ou
    /// caractère de contrôle) ; levée par le CLI `bin/maint.rs`, jamais par
    /// `run_init` lui-même.
    #[error("VNL-MAINT-002: invalid repo url '{url}': {reason}")]
    InvalidRepo {
        /// URL/chemin rejeté.
        url: String,
        /// Raison du refus local.
        reason: String,
    },

    /// `VNL-MAINT-003` — nom de sandbox impropre à entrer dans
    /// `worktrees/<name>` (vide, `-` initial, `.`/`..`, hors `A-Za-z0-9._-`).
    #[error("VNL-MAINT-003: invalid sandbox name '{name}': {reason}")]
    InvalidSandboxName {
        /// Nom rejeté.
        name: String,
        /// Raison du refus local.
        reason: String,
    },

    /// `VNL-MAINT-004` — commande git exécutée sortant avec un statut non nul,
    /// ou échec de spawn (`git` absent/non exécutable, `stderr` vide).
    #[error("VNL-MAINT-004: git {args:?} failed with {status}: {stderr}")]
    GitFailed {
        /// argv complet de l'appel.
        args: Vec<String>,
        /// Display de l'`ExitStatus` (`"exit status: N"`), ou de l'`std::io::Error`
        /// en cas d'échec de spawn.
        status: String,
        /// stderr lossy BRUT (non `trim()`) — vide en échec de spawn.
        stderr: String,
    },

    /// `VNL-MAINT-005` — erreur d'E/S sur un chemin (mkdir des caches dans
    /// `run_init`, `remove_dir_all` dans `run_purge`).
    #[error("VNL-MAINT-005: io error on {path}: {source}")]
    Io {
        /// Chemin en cause (forme lossy).
        path: String,
        /// Erreur d'E/S d'origine.
        #[source]
        source: std::io::Error,
    },

    /// `VNL-MAINT-006` — échec du patch `Project.status` (infer de config,
    /// construction du client ou `patch_status`), seulement en mode
    /// `run_detect_and_patch` avec `project` `Some`.
    #[error("VNL-MAINT-006: k8s patch status project '{project}' failed: {message}")]
    K8sPatch {
        /// Nom du Project visé par le patch.
        project: String,
        /// Message d'erreur (préfixes `"config: "` / `"client: "` ou erreur
        /// kube verbatim — cf. `maint.sdd` `Raises`).
        message: String,
    },
}

/// Valide un nom de branche via `git check-ref-format --branch <name>`
/// (subprocess en argv). Rejette AVANT l'appel git : chaîne vide, chaîne
/// commençant par `-`, chaîne contenant un caractère de contrôle (dont `\n`).
/// Utilisée par `checkout` dans la tâche suivante ; livrée et testée ici.
///
/// # Errors
///
/// Rend [`MaintError::InvalidBranch`] (`VNL-MAINT-001`) : refus local (nom vide,
/// `-` initial, caractère de contrôle), refus de `git check-ref-format` (stderr
/// `trim()` dans `reason`) ou échec de spawn du `git` (varianté `InvalidBranch`,
/// pas `GitFailed` — choix de classification contracté par `maint.sdd` `Raises`).
pub fn validate_branch(name: &str) -> Result<(), MaintError> {
    if name.is_empty() {
        return Err(MaintError::InvalidBranch {
            name: name.to_string(),
            reason: "branch name is empty".into(),
        });
    }
    if name.starts_with('-') {
        return Err(MaintError::InvalidBranch {
            name: name.to_string(),
            reason: "branch name starts with '-'".into(),
        });
    }
    if name.chars().any(char::is_control) {
        return Err(MaintError::InvalidBranch {
            name: name.to_string(),
            reason: "branch name contains control characters".into(),
        });
    }
    let output = Command::new("git")
        .args(["check-ref-format", "--branch", name])
        .output()
        .map_err(|e| MaintError::InvalidBranch {
            name: name.to_string(),
            reason: format!("git check-ref-format failed: {e}"),
        })?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        Err(MaintError::InvalidBranch {
            name: name.to_string(),
            reason: stderr.trim().to_string(),
        })
    }
}

/// Remplace les identifiants d'une URL par `***@` dans tout texte destiné à
/// un message d'erreur (spec `./maint.sdd`, Must : aucune erreur de
/// `vanyline-maint` ne porte les identifiants d'une URL). Pour `http`/`https`,
/// toute la partie avant `@` est masquée, avec ou sans `:` (un jeton seul est
/// un secret), jusqu'au DERNIER `@` de l'autorité (un mot de passe peut
/// contenir `@`) ; les autres schémas gardent leur utilisateur
/// (`ssh://git@hôte`) et ne masquent que `utilisateur:secret@`. L'autorité
/// s'arrête au premier `/`, blanc ou guillemet ; chaque URL d'un texte est traitée séparément.
#[must_use]
pub(crate) fn masquer_identifiants(texte: &str) -> String {
    const SCHEME: &str = "://";
    let mut resultat = String::with_capacity(texte.len());
    let mut reste = texte;
    while let Some(pos) = reste.find(SCHEME) {
        let (avant, apres) = reste.split_at(pos);
        let Some(apres_scheme) = apres.get(SCHEME.len()..) else {
            break;
        };
        // Début du schéma : run de caractères de schéma se terminant avant `://`.
        let debut_scheme = avant
            .char_indices()
            .rev()
            .take_while(|(_, c)| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
            .last()
            .map_or(0, |(i, _)| i);
        let scheme = &avant[debut_scheme..];
        // Autorité : de la fin de `://` au premier `/` (les identifiants
        // s'arrêtent avant le chemin).
        // L'autorité ne contient ni blanc ni guillemet : elle n'avale pas l'URL
        // suivante d'un texte.
        let fin_autorite = apres_scheme
            .find(|c: char| c == '/' || c == '"' || c == '\'' || c.is_whitespace())
            .unwrap_or(apres_scheme.len());
        let autorite = &apres_scheme[..fin_autorite];
        resultat.push_str(avant);
        resultat.push_str(SCHEME);
        match autorite.rfind('@') {
            Some(pos_arobase) => {
                let identifiants = &autorite[..pos_arobase];
                // http/https : toute la partie avant `@` est un secret ;
                // autres schémas : seulement `utilisateur:secret`.
                let masque = scheme.eq_ignore_ascii_case("http")
                    || scheme.eq_ignore_ascii_case("https")
                    || identifiants.contains(':');
                if masque {
                    resultat.push_str("***");
                } else {
                    resultat.push_str(identifiants);
                }
                // La tranche restante commence par l'`@` de l'autorité.
                resultat.push_str(&autorite[pos_arobase..]);
            }
            None => resultat.push_str(autorite),
        }
        reste = &apres_scheme[fin_autorite..];
    }
    resultat.push_str(reste);
    resultat
}

/// Valide une URL/chemin de repo git plausible. Règles : non vide, ne commence
/// pas par `-`, aucun caractère de contrôle. (Pas de parsing d'URL complet —
/// git accepte des URLs, des chemins et des formes scp-like ; on ferme juste
/// l'injection d'argument et les entrées malformées.)
///
/// # Errors
///
/// Rend [`MaintError::InvalidRepo`] (`VNL-MAINT-002`) : URL vide, `-` initial ou
/// caractère de contrôle. L'URL portée par l'erreur est masquée
/// ([`masquer_identifiants`], spec `./maint.sdd`, Must).
pub fn validate_repo(url: &str) -> Result<(), MaintError> {
    let url_masquee = masquer_identifiants(url);
    if url.is_empty() {
        return Err(MaintError::InvalidRepo {
            url: url_masquee,
            reason: "repo url is empty".into(),
        });
    }
    if url.starts_with('-') {
        return Err(MaintError::InvalidRepo {
            url: url_masquee,
            reason: "repo url starts with '-'".into(),
        });
    }
    if url.chars().any(char::is_control) {
        return Err(MaintError::InvalidRepo {
            url: url_masquee,
            reason: "repo url contains control characters".into(),
        });
    }
    Ok(())
}

/// Valide un nom de sandbox comme composant de chemin sûr : non vide,
/// uniquement `[A-Za-z0-9._-]`, différent de `.` et `..`, ne commence pas
/// par `-`. (Le nom entre dans `worktrees/<name>` — ferme le path traversal.)
/// Utilisée par `checkout`/`remove` dans la tâche suivante ; livrée et testée ici.
///
/// # Errors
///
/// Rend [`MaintError::InvalidSandboxName`] (`VNL-MAINT-003`) : nom vide, `-`
/// initial, `.`/`..` (path traversal) ou caractère hors `A-Za-z0-9._-`.
pub fn validate_sandbox_name(name: &str) -> Result<(), MaintError> {
    if name.is_empty() {
        return Err(MaintError::InvalidSandboxName {
            name: name.to_string(),
            reason: "sandbox name is empty".into(),
        });
    }
    if name.starts_with('-') {
        return Err(MaintError::InvalidSandboxName {
            name: name.to_string(),
            reason: "sandbox name starts with '-'".into(),
        });
    }
    if name == "." || name == ".." {
        return Err(MaintError::InvalidSandboxName {
            name: name.to_string(),
            reason: format!("sandbox name is '{name}', which is a path traversal"),
        });
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
    {
        return Err(MaintError::InvalidSandboxName {
            name: name.to_string(),
            reason: "sandbox name contains invalid characters (only A-Za-z0-9._-)".into(),
        });
    }
    Ok(())
}

/// `init` : crée `<workspace>/cache/<dir>` pour chaque cache (mkdir -p,
/// toujours, même si le clone existe déjà), puis clone bare le repo vers
/// `<workspace>/repo.git` si ce répertoire n'existe pas déjà.
/// Invocation git : `git clone --bare -- <repo> <workspace>/repo.git`
/// (noter le `--` avant les arguments positionnels).
///
/// Pose ensuite la refspec de fetch (idempotent, appliqué que le clone
/// vienne d'être fait ou préexistait déjà).
///
/// # Errors
///
/// - [`MaintError::Io`] (`VNL-MAINT-005`) : `create_dir_all` en échec sur un
///   cache ;
/// - [`MaintError::GitFailed`] (`VNL-MAINT-004`) : `git clone --bare` ou la pose
///   de refspec en échec (sortie non nulle ou échec de spawn).
///
/// # Panics
///
/// Si `workspace.join("repo.git")` n'est pas UTF-8 (`to_str().unwrap()` toléré
/// « toujours UTF-8 dans ce déploiement », cf. `maint.sdd` `Raises`).
#[allow(clippy::unwrap_used)] // chemin construit en interne a partir d un nom deja valide (MaintError valide les entrees en amont), toujours UTF-8 dans ce deploiement
pub fn run_init(workspace: &Path, repo: &str, caches: &[String]) -> Result<(), MaintError> {
    // Create all cache directories (always, even if clone already exists).
    for cache in caches {
        let dir = workspace.join(cache_path(cache));
        std::fs::create_dir_all(&dir).map_err(|e| MaintError::Io {
            path: dir.to_string_lossy().to_string(),
            source: e,
        })?;
    }

    // Clone bare only if repo.git doesn't already exist.
    let bare_path = workspace.join(BARE_REPO_DIR);
    if !bare_path.exists() {
        let output = Command::new("git")
            .args(["clone", "--bare", "--", repo, bare_path.to_str().unwrap()])
            .output()
            .map_err(|e| MaintError::GitFailed {
                args: vec![
                    "clone".into(),
                    "--bare".into(),
                    "--".into(),
                    masquer_identifiants(repo),
                    bare_path.to_string_lossy().to_string(),
                ],
                status: e.to_string(),
                stderr: String::new(),
            })?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).to_string();
            return Err(MaintError::GitFailed {
                args: vec![
                    "clone".into(),
                    "--bare".into(),
                    "--".into(),
                    masquer_identifiants(repo),
                    bare_path.to_string_lossy().to_string(),
                ],
                status: output.status.to_string(),
                stderr: masquer_identifiants(&stderr),
            });
        }
    }

    // Idempotent : appliqué que le clone vienne d'être fait ou préexistait déjà.
    set_fetch_refspec(&bare_path)
}

/// `fetch` : `git --git-dir=<workspace>/repo.git fetch --prune`.
///
/// 0.2.0 (changement d'URL du dépôt, `maint.sdd` Must) : `repo` est une URL
/// facultative. Présente, elle est validée comme celle d'`init`
/// ([`validate_repo`]) puis posée sur le dépôt nu
/// (`git --git-dir <workspace>/repo.git remote set-url origin -- <url>`)
/// avant le fetch ; absente, rien ne change.
///
/// # Errors
///
/// - [`MaintError::InvalidRepo`] (`VNL-MAINT-002`) : `repo` présent mais
///   URL vide, `-` initial ou à caractère de contrôle ;
/// - [`MaintError::GitFailed`] (`VNL-MAINT-004`) : `remote set-url` ou
///   `git fetch --prune` en échec (sortie non nulle — bare absent compris —
///   ou échec de spawn).
///
/// # Panics
///
/// Si `workspace.join("repo.git")` n'est pas UTF-8 (même tolérance que
/// `run_init`, cf. `maint.sdd` `Raises`).
#[allow(clippy::unwrap_used)] // chemin construit en interne a partir d un nom deja valide (MaintError valide les entrees en amont), toujours UTF-8 dans ce deploiement
pub fn run_fetch(workspace: &Path, repo: Option<&str>) -> Result<(), MaintError> {
    let git_dir = workspace.join(BARE_REPO_DIR);

    // Réalignement du remote avant fetch, si une URL est fournie (0.2.0).
    if let Some(url) = repo {
        validate_repo(url)?;
        let set_url_args: Vec<String> = [
            "--git-dir",
            git_dir.to_str().unwrap(),
            "remote",
            "set-url",
            "origin",
            "--",
            url,
        ]
        .iter()
        .map(std::string::ToString::to_string)
        .collect();
        let output = Command::new("git")
            .args(&set_url_args)
            .output()
            .map_err(|e| MaintError::GitFailed {
                args: set_url_args
                    .iter()
                    .map(|arg| masquer_identifiants(arg))
                    .collect(),
                status: e.to_string(),
                stderr: String::new(),
            })?;
        if !output.status.success() {
            return Err(MaintError::GitFailed {
                args: set_url_args
                    .iter()
                    .map(|arg| masquer_identifiants(arg))
                    .collect(),
                status: output.status.to_string(),
                stderr: masquer_identifiants(&String::from_utf8_lossy(&output.stderr)),
            });
        }
    }

    let output = Command::new("git")
        .args(["--git-dir", git_dir.to_str().unwrap(), "fetch", "--prune"])
        .output()
        .map_err(|e| MaintError::GitFailed {
            args: vec![
                "--git-dir".into(),
                git_dir.to_string_lossy().to_string(),
                "fetch".into(),
                "--prune".into(),
            ],
            status: e.to_string(),
            stderr: String::new(),
        })?;

    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        Err(MaintError::GitFailed {
            args: vec![
                "--git-dir".into(),
                git_dir.to_string_lossy().to_string(),
                "fetch".into(),
                "--prune".into(),
            ],
            status: output.status.to_string(),
            stderr: masquer_identifiants(&stderr),
        })
    }
}

/// Chemin (relatif au workspace) du worktree d'une sandbox donnée.
/// Doit rester identique à `controller/src/project.rs::worktree_path`.
#[must_use]
pub fn worktree_path(sandbox_name: &str) -> String {
    format!("worktrees/{sandbox_name}")
}

/// `checkout` : crée le worktree `worktrees/<sandbox>` pour `branch` s'il
/// n'existe pas déjà (idempotent). Valide `sandbox` (`validate_sandbox_name`),
/// `branch` (`validate_branch`) et, si fourni et non vide, `default_branch`
/// (`validate_branch`) AVANT toute action. `default_branch: None` ou `Some("")`
/// => résolution via symbolic-ref, repli "main" (voir Contexte).
///
/// # Errors
///
/// - [`MaintError::InvalidSandboxName`] (`VNL-MAINT-003`) puis
///   [`MaintError::InvalidBranch`] (`VNL-MAINT-001`) : validations préalables ;
/// - [`MaintError::GitFailed`] (`VNL-MAINT-004`) : `show-ref` ou `worktree add`
///   en échec (l'échec de résolution symbolic-ref n'est PAS une erreur — repli
///   "main").
pub fn run_checkout(
    workspace: &Path,
    sandbox: &str,
    branch: &str,
    default_branch: Option<&str>,
) -> Result<(), MaintError> {
    validate_sandbox_name(sandbox)?;
    validate_branch(branch)?;
    if let Some(db) = default_branch
        && !db.is_empty()
    {
        validate_branch(db)?;
    }

    let wt = worktree_path(sandbox);
    if workspace.join(&wt).exists() {
        // Already checked out — idempotent.
        return Ok(());
    }

    // Resolve the default branch.
    let default = if let Some(db) = default_branch {
        if db.is_empty() {
            // Resolve via symbolic-ref, fall back to "main".
            resolve_default_branch(workspace).unwrap_or_else(|_| "main".into())
        } else {
            db.to_string()
        }
    } else {
        // Resolve via symbolic-ref, fall back to "main".
        resolve_default_branch(workspace).unwrap_or_else(|_| "main".into())
    };

    let bare_git_dir = BARE_REPO_DIR;

    // Check if the branch exists in the bare repo.
    let show_ref = Command::new("git")
        .args([
            "--git-dir",
            bare_git_dir,
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ])
        .current_dir(workspace)
        .output()
        .map_err(|e| MaintError::GitFailed {
            args: vec![
                "--git-dir".into(),
                bare_git_dir.into(),
                "show-ref".into(),
                "--verify".into(),
                "--quiet".into(),
                format!("refs/heads/{branch}"),
            ],
            status: e.to_string(),
            stderr: String::new(),
        })?;

    let git_worktree_add = |args: &[&str]| -> Result<(), MaintError> {
        let output = Command::new("git")
            .args(args)
            .current_dir(workspace)
            .output()
            .map_err(|e| MaintError::GitFailed {
                args: args.iter().copied().map(String::from).collect(),
                status: e.to_string(),
                stderr: String::new(),
            })?;
        if output.status.success() {
            Ok(())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).to_string();
            Err(MaintError::GitFailed {
                args: args.iter().copied().map(String::from).collect(),
                status: output.status.to_string(),
                stderr,
            })
        }
    };

    if show_ref.status.success() {
        // Branch exists in bare repo.
        git_worktree_add(&["--git-dir", bare_git_dir, "worktree", "add", &wt, branch])?;
    } else {
        // Branch doesn't exist — create it from the default.
        git_worktree_add(&[
            "--git-dir",
            bare_git_dir,
            "worktree",
            "add",
            "-b",
            branch,
            &wt,
            &default,
        ])?;
    }

    Ok(())
}

/// Resolve the current branch via `symbolic-ref --short HEAD`.
/// Returns "main" on failure (same fallback as the controller scripts).
fn resolve_default_branch(workspace: &Path) -> Result<String, MaintError> {
    let output = Command::new("git")
        .args([
            "--git-dir",
            BARE_REPO_DIR,
            "symbolic-ref",
            "--short",
            "HEAD",
        ])
        .current_dir(workspace)
        .output()
        .map_err(|e| MaintError::GitFailed {
            args: vec![
                "--git-dir".into(),
                BARE_REPO_DIR.into(),
                "symbolic-ref".into(),
                "--short".into(),
                "HEAD".into(),
            ],
            status: e.to_string(),
            stderr: String::new(),
        })?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        Err(MaintError::GitFailed {
            args: vec![
                "--git-dir".into(),
                BARE_REPO_DIR.into(),
                "symbolic-ref".into(),
                "--short".into(),
                "HEAD".into(),
            ],
            status: output.status.to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).to_string(),
        })
    }
}

/// `remove` : retire le worktree `worktrees/<sandbox>` (worktree remove
/// --force, repli rm -rf) puis `worktree prune`. Valide `sandbox` d'abord.
///
/// # Errors
///
/// - [`MaintError::InvalidSandboxName`] (`VNL-MAINT-003`) : sandbox invalide ;
/// - [`MaintError::GitFailed`] (`VNL-MAINT-004`) : `worktree prune` en échec
///   (sortie non nulle ou spawn). La sortie non nulle de `worktree remove`
///   n'EST PAS une erreur ici — branche de logique (repli `rm -rf`).
pub fn run_remove(workspace: &Path, sandbox: &str) -> Result<(), MaintError> {
    validate_sandbox_name(sandbox)?;

    let wt = worktree_path(sandbox);
    let bare_git_dir = BARE_REPO_DIR;

    // First attempt: git worktree remove --force.
    // A non-zero exit is NOT an error — it's a logic branch (incoherent state).
    let remove_result = Command::new("git")
        .args([
            "--git-dir",
            bare_git_dir,
            "worktree",
            "remove",
            "--force",
            &wt,
        ])
        .current_dir(workspace)
        .output(); // Result<Output, io::Error> — we handle both variants below.

    // Fallback: rm -rf the worktree directory.
    // A non-zero exit is NOT an error — it's a logic branch (incoherent state).
    // A spawn error also triggers the fallback.
    if !matches!(remove_result, Ok(output) if output.status.success()) {
        let _ = std::fs::remove_dir_all(workspace.join(&wt));
    }

    // `worktree prune` must succeed — its failure is an error.
    let prune_output = Command::new("git")
        .args(["--git-dir", bare_git_dir, "worktree", "prune"])
        .current_dir(workspace)
        .output()
        .map_err(|e| MaintError::GitFailed {
            args: vec![
                "--git-dir".into(),
                bare_git_dir.into(),
                "worktree".into(),
                "prune".into(),
            ],
            status: e.to_string(),
            stderr: String::new(),
        })?;

    if prune_output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&prune_output.stderr).to_string();
        Err(MaintError::GitFailed {
            args: vec![
                "--git-dir".into(),
                bare_git_dir.into(),
                "worktree".into(),
                "prune".into(),
            ],
            status: prune_output.status.to_string(),
            stderr,
        })
    }
}

/// Nom de fichier marquant la présence de Rust — racine ou sous-chemin
/// (membre de workspace Cargo).
const RUST_MARKER: &str = "Cargo.toml";

/// Noms de fichiers marquant la présence de JS/TS — racine uniquement.
const JS_TS_MARKERS: [&str; 2] = ["package.json", "tsconfig.json"];

/// Extension marquant la présence de Vue — n'importe quel fichier `*.vue`
/// dans l'arbre HEAD (tout niveau de profondeur). Comparaison sensible à la
/// casse (comme les autres marqueurs) : `.VUE` n'est pas détecté.
const VUE_MARKER_EXT: &str = ".vue";

/// Extensions marquant la présence de Python — n'importe quel niveau de
/// profondeur dans l'arbre HEAD. `setup.py` est couvert par `.py`.
/// Comparaison sensible à la casse comme les autres marqueurs.
const PYTHON_MARKER_EXTS: [&str; 2] = [".py", ".pyi"];

/// Noms de fichiers (basename, n'importe quel niveau) marquant la présence de
/// Python même sans aucun `*.py` (projet packaging-only). `setup.py` n'y est
/// pas : `.py` le couvre déjà.
const PYTHON_FILE_MARKERS: [&str; 2] = ["pyproject.toml", "setup.cfg"];

/// Extension marquant la présence de specs `SpecDD` — n'importe quel fichier
/// `*.sdd` dans l'arbre HEAD (tout niveau de profondeur). Comparaison
/// sensible à la casse comme les autres marqueurs (hors `dockerfile`) :
/// `.SDD` n'est pas détecté (`dsd/app/planning.md#P-3`, `./maint.sdd` Tasks
/// « Planification »).
const SPECDD_MARKER_EXT: &str = ".sdd";

/// Noms de BASE (n'importe quelle profondeur) marquant la présence d'Ansible —
/// `ansible.cfg` ou `galaxy.yml` (`dsd/sandbox/ansible.md#FR-1`). Le second
/// marqueur, structurel, est un fichier sous `roles/<rôle>/tasks/` à toute
/// profondeur (segments `roles`, `<rôle>`, `tasks` consécutifs, suivi du
/// fichier). Comparaison sensible à la casse comme les autres marqueurs
/// (hors `dockerfile`) : `ANSIBLE.CFG` n'est pas détecté.
const ANSIBLE_FILE_MARKERS: [&str; 2] = ["ansible.cfg", "galaxy.yml"];

/// Vrai si le nom de BASE de `path` (dernier segment après le dernier `/`) est
/// un nom Docker/Compose-style : `Dockerfile`, `Containerfile`,
/// `Dockerfile.*`, `Containerfile.*`, `*.dockerfile` — insensible à la casse.
/// Chemins relatifs POSIX (`git ls-tree`) comme chemins absolus ; chaîne vide
/// ⟹ false. MIROIR EXACT de `dockerfileName()` du frontend
/// (`frontend/src/components/panels/dockerfileName.ts`, feature
/// editor-syntax-highlighting) — les deux évoluent ensemble (risque n° 7 du
/// design docker-lsp : cohérence détection / mapping sandbox / éditeur).
#[must_use]
pub fn is_dockerfile_path(path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    // Dernier segment après le dernier '/' (pas de segment ⟹ whole string),
    // mis en minuscules, puis les trois règles du helper frontend.
    let base = match path.rfind('/') {
        Some(idx) => &path[idx.saturating_add(1)..],
        None => path,
    };
    let base = base.to_lowercase();
    if base == "dockerfile" || base == "containerfile" {
        return true;
    }
    if base.starts_with("dockerfile.") || base.starts_with("containerfile.") {
        return true;
    }
    base.ends_with(".dockerfile")
}

/// Liste les chemins de fichiers de l'arbre HEAD du clone bare
/// `workspace/repo.git` (`git --git-dir <bare> ls-tree -r --name-only HEAD`).
/// Chaque chemin est relatif à la racine du dépôt, séparateur `/` (format git,
/// indépendant de l'OS). Erreur `MaintError::GitFailed` si la commande échoue
/// (ex: `repo.git` absent — `detect` appelé avant `init`).
#[allow(clippy::unwrap_used)] // chemin construit en interne a partir d un nom deja valide (MaintError valide les entrees en amont), toujours UTF-8 dans ce deploiement
fn list_head_tree(workspace: &Path) -> Result<Vec<String>, MaintError> {
    let bare_path = workspace.join(BARE_REPO_DIR);
    let output = Command::new("git")
        .args([
            "--git-dir",
            bare_path.to_str().unwrap(),
            "ls-tree",
            "-r",
            "--name-only",
            "HEAD",
        ])
        .output()
        .map_err(|e| MaintError::GitFailed {
            args: vec![
                "--git-dir".into(),
                bare_path.to_string_lossy().to_string(),
                "ls-tree".into(),
                "-r".into(),
                "--name-only".into(),
                "HEAD".into(),
            ],
            status: e.to_string(),
            stderr: String::new(),
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        return Err(MaintError::GitFailed {
            args: vec![
                "--git-dir".into(),
                bare_path.to_string_lossy().to_string(),
                "ls-tree".into(),
                "-r".into(),
                "--name-only".into(),
                "HEAD".into(),
            ],
            status: output.status.to_string(),
            stderr,
        });
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(stdout
        .lines()
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect())
}

/// Ordre de sortie figé, filtré par la détection. `dockerfile` n'est plus
/// « réservé » : son marqueur est posé par la feature `docker-lsp`
/// (cf. `is_dockerfile_path`) — il reste en avant-dernière position, juste
/// après `python` (marqueur posé par la feature `python-support`). `specdd`
/// (marqueur `*.sdd`, `dsd/app/planning.md#P-3`) suit, puis `ansible`
/// (marqueurs `ansible.cfg`/`galaxy.yml`/`roles/<rôle>/tasks/`,
/// `dsd/sandbox/ansible.md#FR-1`) ferme l'ordre, en dernière position —
/// cohérent avec l'ordre de `checks_for_languages`
/// (health/src/checks.sdd).
const LANGUAGE_ORDER: [&str; 7] = [
    "rust",
    "js-ts",
    "vue",
    "python",
    "dockerfile",
    "specdd",
    "ansible",
];

/// Détecte les langages utilisés à partir des marqueurs de fichiers de
/// l'arbre HEAD. Résultat dans l'ordre fixe
/// `["rust", "js-ts", "vue", "python", "dockerfile", "specdd", "ansible"]`
/// (filtré).
///
/// Wrapper git : liste l'arbre HEAD ([`list_head_tree`]) puis délègue à la
/// fonction pure [`languages_from_paths`] (décision 2026-10-04, `./health.sdd`
/// Tasks — le sandbox santé du code consomme LA MÊME mapping, pas un second
/// détecteur).
///
/// # Errors
///
/// Rend [`MaintError::GitFailed`] (`VNL-MAINT-004`) si `git ls-tree` échoue
/// (ex: `repo.git` absent — `detect` appelé avant `init`).
pub fn detect_languages(workspace: &Path) -> Result<Vec<String>, MaintError> {
    let paths = list_head_tree(workspace)?;
    Ok(languages_from_paths(&paths))
}

/// Fonction pure « chemins → langages » : mapping des marqueurs de fichiers
/// (chemins relatifs POSIX, format `git ls-tree` / `git ls-files`) vers les
/// langages, dans l'ordre fixe
/// `["rust", "js-ts", "vue", "python", "dockerfile", "specdd", "ansible"]`
/// (filtré).
/// Aucun git, aucun I/O — partagée par [`detect_languages`]
/// (`vanyline-maint detect`, arbre HEAD du bare) et par la santé du code
/// (`./health.rs`, fichiers du worktree).
#[must_use]
pub fn languages_from_paths(paths: &[String]) -> Vec<String> {
    let has_rust = paths
        .iter()
        .any(|p| p == RUST_MARKER || p.ends_with(&format!("/{RUST_MARKER}")));
    let has_js_ts = paths.iter().any(|p| JS_TS_MARKERS.contains(&p.as_str()));
    let has_vue = paths.iter().any(|p| p.ends_with(VUE_MARKER_EXT));
    let has_python = paths.iter().any(|p| {
        PYTHON_MARKER_EXTS.iter().any(|ext| p.ends_with(ext)) || {
            let base = p.rsplit('/').next().unwrap_or(p.as_str());
            PYTHON_FILE_MARKERS.contains(&base)
        }
    });
    let has_dockerfile = paths.iter().any(|p| is_dockerfile_path(p));
    let has_specdd = paths.iter().any(|p| p.ends_with(SPECDD_MARKER_EXT));
    let has_ansible = paths.iter().any(|p| {
        let base = p.rsplit('/').next().unwrap_or(p.as_str());
        ANSIBLE_FILE_MARKERS.contains(&base) || {
            // `roles/<rôle>/tasks/` en segments consécutifs, à toute profondeur,
            // suivi du fichier lui-même (au moins un segment après `tasks`).
            let segments: Vec<&str> = p.split('/').collect();
            segments
                .windows(4)
                .any(|w| w[0] == "roles" && w[2] == "tasks")
        }
    });

    let mut languages = Vec::new();
    for lang in LANGUAGE_ORDER {
        let present = match lang {
            "rust" => has_rust,
            "js-ts" => has_js_ts,
            "vue" => has_vue,
            "python" => has_python,
            "dockerfile" => has_dockerfile,
            "specdd" => has_specdd,
            "ansible" => has_ansible,
            _ => false,
        };
        if present {
            languages.push(lang.to_string());
        }
    }
    languages
}

/// `detect` : sérialise `detect_languages` en JSON `{"languages": [...]}`.
///
/// # Errors
///
/// Comme [`detect_languages`] : [`MaintError::GitFailed`] (`VNL-MAINT-004`) si
/// le listing de l'arbre HEAD échoue.
pub fn run_detect(workspace: &Path) -> Result<String, MaintError> {
    let languages = detect_languages(workspace)?;
    Ok(serde_json::json!({ "languages": languages }).to_string())
}

/// `detect` + patch optionnel du status K8s. `project = None` : comportement
/// identique à `run_detect` (pas d'appel réseau — mode local/test, ex: `vanyline
/// sandbox` en CLI hors cluster). `project = Some(name)` : patche en plus
/// `Project.status.{languages,detectedAt}` du Project `name`, dans le
/// namespace résolu par `kube::Config::infer()` (in-cluster — le pod du Job
/// tourne avec un `ServiceAccount`, cf. tâche 04 pour le RBAC).
///
/// # Errors
///
/// - comme [`detect_languages`] : [`MaintError::GitFailed`] (`VNL-MAINT-004`) ;
/// - [`MaintError::K8sPatch`] (`VNL-MAINT-006`) : `project` `Some` et échec de
///   `Config::infer` (préfixe `"config: "`), de `Client::try_from` (préfixe
///   `"client: "`) ou de `patch_status` (message kube verbatim).
pub async fn run_detect_and_patch(
    workspace: &Path,
    project: Option<&str>,
) -> Result<String, MaintError> {
    let languages = detect_languages(workspace)?;
    let json = serde_json::json!({ "languages": languages }).to_string();

    if let Some(project_name) = project {
        patch_project_languages(project_name, &languages).await?;
    }

    Ok(json)
}

/// Merge patch ciblé `status.{languages,detectedAt}` — voir "Point
/// d'attention critique" dans le fichier de tâche : ne jamais construire ce
/// patch via `ProjectStatus { .. }`.
async fn patch_project_languages(
    project_name: &str,
    languages: &[String],
) -> Result<(), MaintError> {
    let config = kube::Config::infer()
        .await
        .map_err(|e| MaintError::K8sPatch {
            project: project_name.to_string(),
            message: format!("config: {e}"),
        })?;
    let ns = config.default_namespace.clone();
    // rustls peut voir les features aws_lc_rs ET ring activées selon les
    // dépendances (axum-server/reqwest activent aws_lc_rs, kube active ring) :
    // l'auto-détection du provider échoue alors. Installe explicitement le
    // provider ring avant de construire le client TLS — idempotent (un Err ici
    // signifie qu'un provider est déjà installé, acceptable).
    let _ = rustls::crypto::ring::default_provider().install_default();
    let client = kube::Client::try_from(config).map_err(|e| MaintError::K8sPatch {
        project: project_name.to_string(),
        message: format!("client: {e}"),
    })?;

    let api: kube::Api<vanyline_crds::Project> = kube::Api::namespaced(client, &ns);
    let now =
        k8s_openapi::apimachinery::pkg::apis::meta::v1::Time(k8s_openapi::jiff::Timestamp::now());
    let patch = serde_json::json!({
        "status": {
            "languages": languages,
            "detectedAt": now,
        }
    });
    api.patch_status(
        project_name,
        &kube::api::PatchParams::default(),
        &kube::api::Patch::Merge(&patch),
    )
    .await
    .map_err(|e| MaintError::K8sPatch {
        project: project_name.to_string(),
        message: e.to_string(),
    })?;
    Ok(())
}

/// `purge` : supprime récursivement `repo.git`, `worktrees` et `cache` sous
/// `workspace`. `std::fs::remove_dir_all` ; un `NotFound` est ignoré (succès).
///
/// # Errors
///
/// Rend [`MaintError::Io`] (`VNL-MAINT-005`) : `remove_dir_all` en échec avec
/// une erreur autre que `NotFound`.
pub fn run_purge(workspace: &Path) -> Result<(), MaintError> {
    for dir in [BARE_REPO_DIR, WORKTREES_DIR, CACHE_DIR] {
        let path = workspace.join(dir);
        match std::fs::remove_dir_all(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(MaintError::Io {
                    path: path.to_string_lossy().to_string(),
                    source: e,
                });
            }
        }
    }
    Ok(())
}

/// Refspec de fetch posée sur le clone bare — `git clone --bare` n'en
/// configure aucune par défaut. Cible `refs/remotes/origin/*`, pas
/// `refs/heads/*` : ne doit jamais écraser les branches locales créées par
/// `checkout` (worktree add -b).
const FETCH_REFSPEC: &str = "+refs/heads/*:refs/remotes/origin/*";

/// Pose (ou réécrit, idempotent via `--replace-all`) la refspec de fetch
/// sur le clone bare `bare_path`.
#[allow(clippy::unwrap_used)] // chemin construit en interne a partir d un nom deja valide (MaintError valide les entrees en amont), toujours UTF-8 dans ce deploiement
fn set_fetch_refspec(bare_path: &Path) -> Result<(), MaintError> {
    let bare_str = bare_path.to_str().unwrap();
    let args = [
        "--git-dir",
        bare_str,
        "config",
        "--replace-all",
        "remote.origin.fetch",
        FETCH_REFSPEC,
    ];
    let output = Command::new("git")
        .args(args)
        .output()
        .map_err(|e| MaintError::GitFailed {
            args: args.iter().map(std::string::ToString::to_string).collect(),
            status: e.to_string(),
            stderr: String::new(),
        })?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        Err(MaintError::GitFailed {
            args: args.iter().map(std::string::ToString::to_string).collect(),
            status: output.status.to_string(),
            stderr,
        })
    }
}

/// Initialise un home à partir de `/etc/skel`, sans écraser les fichiers
/// existants, puis garantit une paire ed25519 dans `home/.ssh`.
///
/// Le home est contrôlé par l'utilisateur et traité comme hostile
/// (`maint.sdd`, tâche 0.2.0) :
///
/// - la paire n'est générée (`ssh-keygen -t ed25519 -N "" -C <comment> -f`)
///   que si NI `id_ed25519` NI `id_ed25519.pub` n'existent sous quelque
///   forme que ce soit (lien pendant compris — `symlink_metadata`, jamais
///   `exists()` qui suit les liens) ;
/// - la clé publique est publiée depuis `id_ed25519.pub` uniquement si c'est
///   un fichier régulier (pas un lien, pas une FIFO) d'au plus 16 Kio, une
///   seule ligne commençant par `ssh-`, `ecdsa-` ou `sk-` ; sinon elle est
///   dérivée de la clé privée (`ssh-keygen -y -P ""`) seulement si celle-ci
///   désigne un fichier régulier, sinon `None` ;
/// - une clé privée en fichier régulier est remise en 0600 AVANT toute
///   dérivation (`ssh-keygen` refuse les clés « too open ») ;
/// - les droits 0700 de `.ssh` ne sont posés que si c'est un vrai répertoire.
///
/// La clé privée n'apparaît jamais dans le résultat ni dans un journal : une
/// clé protégée ou illisible produit `None`.
///
/// # Errors
///
/// Rend [`MaintError::Io`] (`VNL-MAINT-005`) pour une erreur de copie, de
/// création du répertoire `.ssh` ou d'exécution de `ssh-keygen` lors de la
/// création d'une nouvelle paire.
pub fn run_home_init(home: &Path, comment: &str) -> Result<Option<String>, MaintError> {
    run_home_init_with_skel(home, Path::new("/etc/skel"), comment)
}

fn maint_io_error(path: &Path, source: std::io::Error) -> MaintError {
    MaintError::Io {
        path: path.to_string_lossy().into_owned(),
        source,
    }
}

fn copy_skel_entry(source: &Path, destination: &Path) -> Result<(), MaintError> {
    let source_metadata = std::fs::metadata(source).map_err(|e| maint_io_error(source, e))?;
    if source_metadata.is_dir() {
        match std::fs::symlink_metadata(destination) {
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                std::fs::create_dir(destination).map_err(|e| maint_io_error(destination, e))?;
            }
            Err(e) => return Err(maint_io_error(destination, e)),
        }
        let entries = std::fs::read_dir(source).map_err(|e| maint_io_error(source, e))?;
        for entry in entries {
            let entry = entry.map_err(|e| maint_io_error(source, e))?;
            copy_skel_entry(&entry.path(), &destination.join(entry.file_name()))?;
        }
        return Ok(());
    }

    match std::fs::symlink_metadata(destination) {
        Ok(_) => return Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(maint_io_error(destination, e)),
    }
    let mut input = std::fs::File::open(source).map_err(|e| maint_io_error(source, e))?;
    let mut output = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)
        .map_err(|e| maint_io_error(destination, e))?;
    std::io::copy(&mut input, &mut output).map_err(|e| maint_io_error(destination, e))?;
    Ok(())
}

fn copy_skel(skel: &Path, home: &Path) -> Result<(), MaintError> {
    let entries = std::fs::read_dir(skel).map_err(|e| maint_io_error(skel, e))?;
    for entry in entries {
        let entry = entry.map_err(|e| maint_io_error(skel, e))?;
        copy_skel_entry(&entry.path(), &home.join(entry.file_name()))?;
    }
    Ok(())
}

fn generate_ssh_key(private_path: &Path, comment: &str) -> Result<(), MaintError> {
    let private_path_string = private_path.to_string_lossy().into_owned();
    let output = Command::new("ssh-keygen")
        .args([
            "-t",
            "ed25519",
            "-N",
            "",
            "-C",
            comment,
            "-f",
            &private_path_string,
        ])
        .output()
        .map_err(|e| maint_io_error(private_path, e))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    Err(maint_io_error(
        private_path,
        std::io::Error::other(format!(
            "ssh-keygen failed with {}: {}",
            output.status,
            stderr.trim()
        )),
    ))
}

/// Taille maximale (octets) d'un `id_ed25519.pub` susceptible d'être publié
/// (contrat `maint.sdd`, tâche 0.2.0 : « au plus 16 Kio »).
const MAX_PUBLISHED_PUBLIC_KEY_BYTES: u64 = 16 * 1024;

fn read_public_key(public_path: &Path) -> Option<String> {
    // Home hostile (maint.sdd, tâche 0.2.0) : `.pub` n'est lu QUE s'il est un
    // fichier régulier — un lien ne doit pas fuiter sa cible, une FIFO ne doit
    // jamais être ouverte (un `open` sans counterpart bloque), un contenu
    // dépassant 16 Kio ou une clé privée déguisée en `.pub` ne sont pas
    // publiés.
    if !is_regular_file(public_path) {
        return None;
    }
    let Ok(metadata) = std::fs::metadata(public_path) else {
        return None;
    };
    if metadata.len() > MAX_PUBLISHED_PUBLIC_KEY_BYTES {
        return None;
    }
    let Ok(contents) = std::fs::read_to_string(public_path) else {
        return None;
    };
    let key = contents.trim();
    // Une seule ligne, avec un préfixe de clé publique SSH.
    if key.is_empty() || key.contains('\n') {
        return None;
    }
    let is_public = key.starts_with("ssh-") || key.starts_with("ecdsa-") || key.starts_with("sk-");
    is_public.then(|| key.to_string())
}

fn derive_public_key(private_path: &Path) -> Option<String> {
    // Home hostile (maint.sdd, tâche 0.2.0) : la dérivation n'a lieu que si la
    // clé privée désigne un fichier régulier — un lien pendant ne doit pas
    // faire écrire sa cible par ssh-keygen, une FIFO ne doit pas bloquer.
    if !is_regular_file(private_path) {
        return None;
    }
    let private_path_string = private_path.to_string_lossy().into_owned();
    let output = Command::new("ssh-keygen")
        .args(["-y", "-f", &private_path_string, "-P", ""])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let public_key = String::from_utf8_lossy(&output.stdout).trim().to_string();
    // Le résultat ne contient rien d'autre qu'une ligne de clé publique.
    if public_key.is_empty() || public_key.contains('\n') {
        return None;
    }
    Some(public_key)
}

/// Vrai si le chemin désigne un fichier régulier — jamais un lien (même
/// pendant), jamais une FIFO, jamais un répertoire : `symlink_metadata` ne
/// suit pas les liens.
fn is_regular_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file())
}

/// Vrai si le chemin existe sous quelque forme que ce soit — lien pendant
/// compris (`symlink_metadata` ne suit pas les liens, contrairement à
/// `Path::exists`).
fn path_exists_any_form(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// Remet une clé privée en fichier régulier en 0600 (contrat `maint.sdd`,
/// tâche 0.2.0 — « clé privée élargie au groupe »). Les chemins non réguliers
/// (liens, FIFO) ne sont pas touchés. Une erreur de chmod n'est pas une
/// erreur de l'utilitaire : le contrat `Raises` ne la liste pas et le module
/// ne loggue rien ; la dérivation suivante échouera d'elle-même (`ssh-keygen`
/// refuse les clés « too open ») et rendra `None`.
#[cfg(unix)]
fn reset_private_key_permissions(private_path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if is_regular_file(private_path) {
        let _ = std::fs::set_permissions(private_path, std::fs::Permissions::from_mode(0o600));
    }
}

fn run_home_init_with_skel(
    home: &Path,
    skel: &Path,
    comment: &str,
) -> Result<Option<String>, MaintError> {
    std::fs::create_dir_all(home).map_err(|e| maint_io_error(home, e))?;
    copy_skel(skel, home)?;

    let ssh_dir = home.join(".ssh");
    std::fs::create_dir_all(&ssh_dir).map_err(|e| maint_io_error(&ssh_dir, e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Les droits ne sont posés que si `.ssh` est un VRAI répertoire : un
        // lien (même vers un répertoire) ne doit pas voir les droits de sa
        // cible modifiés — home hostile (maint.sdd, tâche 0.2.0).
        let is_real_dir =
            std::fs::symlink_metadata(&ssh_dir).is_ok_and(|metadata| metadata.is_dir());
        if is_real_dir {
            std::fs::set_permissions(&ssh_dir, std::fs::Permissions::from_mode(0o700))
                .map_err(|e| maint_io_error(&ssh_dir, e))?;
        }
    }

    let private_path = ssh_dir.join("id_ed25519");
    let public_path = ssh_dir.join("id_ed25519.pub");
    // La paire n'est générée que si NI l'une NI l'autre n'existe sous quelque
    // forme que ce soit (lien pendant compris) : `ssh-keygen -f` suivrait un
    // lien et écrirait sa cible, et un `.pub` seul (hostile ou légitime) ne
    // doit jamais déclencher de génération — home hostile (maint.sdd, tâche
    // 0.2.0).
    if !path_exists_any_form(&private_path) && !path_exists_any_form(&public_path) {
        generate_ssh_key(&private_path, comment)?;
    }
    // Remise en 0600 AVANT la dérivation : `ssh-keygen -y` refuse les clés
    // « too open » (0660 d'un home élargi au groupe — scénario contractuel).
    #[cfg(unix)]
    reset_private_key_permissions(&private_path);

    Ok(read_public_key(&public_path).or_else(|| derive_public_key(&private_path)))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    // 1. layout_constants — anti-dérive avec le controller.
    #[test]
    fn layout_constants() {
        assert_eq!(BARE_REPO_DIR, "repo.git");
        assert_eq!(WORKTREES_DIR, "worktrees");
        assert_eq!(CACHE_DIR, "cache");
    }

    // 2. cache_dir_name_mapping.
    #[test]
    fn cache_dir_name_mapping() {
        assert_eq!(cache_dir_name("cargo"), "cargo");
        assert_eq!(cache_dir_name("pnpm"), "pnpm-store");
        assert_eq!(cache_dir_name("custom"), "custom");
    }

    // 3. cache_path_uses_mapping.
    #[test]
    fn cache_path_uses_mapping() {
        assert_eq!(cache_path("pnpm"), "cache/pnpm-store");
        assert_eq!(cache_path("cargo"), "cache/cargo");
    }

    // ===== validate_branch =====

    #[test]
    fn validate_branch_ok() {
        validate_branch("main").unwrap();
        validate_branch("feat/x").unwrap();
        validate_branch("user/topic-1.2").unwrap();
    }

    #[test]
    fn validate_branch_rejects_empty() {
        let err = validate_branch("").unwrap_err();
        assert!(matches!(err, MaintError::InvalidBranch { .. }));
    }

    #[test]
    fn validate_branch_rejects_leading_dash() {
        let err = validate_branch("-oops").unwrap_err();
        assert!(matches!(err, MaintError::InvalidBranch { .. }));
    }

    #[test]
    fn validate_branch_rejects_control_chars() {
        let err = validate_branch("a\nb").unwrap_err();
        assert!(matches!(err, MaintError::InvalidBranch { .. }));
    }

    #[test]
    fn validate_branch_rejects_git_invalid() {
        validate_branch("a..b").expect_err("git rejects double-dot");
        validate_branch("a b").expect_err("git rejects space");
        validate_branch("end/").expect_err("git rejects trailing slash");
    }

    // ===== validate_repo =====

    #[test]
    fn validate_repo_ok() {
        validate_repo("https://github.com/o/r.git").unwrap();
        validate_repo("git@github.com:o/r.git").unwrap();
        validate_repo("/srv/git/repo.git").unwrap();
    }

    #[test]
    fn validate_repo_rejects() {
        let err = validate_repo("").unwrap_err();
        assert!(matches!(err, MaintError::InvalidRepo { .. }));

        let err = validate_repo("-flag").unwrap_err();
        assert!(matches!(err, MaintError::InvalidRepo { .. }));

        let err = validate_repo("a\nb").unwrap_err();
        assert!(matches!(err, MaintError::InvalidRepo { .. }));
    }

    // ===== masquer_identifiants =====

    // `maint.sdd` Must : la partie `utilisateur:secret@` d'une URL est
    // remplacée par `***@` dans tout message d'erreur.
    #[test]
    fn masquer_identifiants_remplace_user_secret() {
        assert_eq!(
            masquer_identifiants("https://user:FAKEPASS@host.invalid/x.git"),
            "https://***@host.invalid/x.git"
        );
        // Pour http/https, la partie avant `@` est masquée MÊME SANS `:`
        // (un jeton seul est un secret — spec `./maint.sdd`, Must).
        assert_eq!(
            masquer_identifiants("https://user@host.invalid/x.git"),
            "https://***@host.invalid/x.git"
        );
        // `hôte:port` (pas de `@`) : inchangé.
        assert_eq!(
            masquer_identifiants("https://host.invalid:8080/x.git"),
            "https://host.invalid:8080/x.git"
        );
        // Le secret s'arrête au premier `/` : un `@` après un `/` n'est pas
        // des credentials.
        assert_eq!(
            masquer_identifiants("https://host.invalid/a:b@c.git"),
            "https://host.invalid/a:b@c.git"
        );
        // Plusieurs URLs dans un même texte (sortie git recopiée) : toutes
        // masquées.
        assert_eq!(
            masquer_identifiants(
                "voir https://u:FAKEPASS@a.invalid/x.git puis https://u:S2@b.invalid/y.git"
            ),
            "voir https://***@a.invalid/x.git puis https://***@b.invalid/y.git"
        );
    }

    // Scenario `maint.sdd` « un jeton seul et un mot de passe à arobase sont
    // masqués » : pour `http`/`https`, TOUTE la partie avant `@` est masquée,
    // avec ou sans `:` (un jeton seul est un secret), jusqu'au DERNIER `@` de
    // l'autorité (un mot de passe peut contenir `@`) ; les autres schémas
    // gardent leur utilisateur et ne masquent que `utilisateur:secret@`.
    #[test]
    fn un_jeton_seul_et_un_mot_de_passe_a_arobase_sont_masques() {
        let colle = masquer_identifiants("https://host.invalid https://ghp_SECOND@b.invalid/x");
        assert_eq!(colle, "https://host.invalid https://***@b.invalid/x");
        let texte = "https://host/a https://ghp_FAKETOKEN@host/x.git \
                      https://u:FAKE@PASS@host/y ssh://git@host/z";
        let masque = masquer_identifiants(texte);
        for secret in ["FAKETOKEN", "FAKE", "PASS"] {
            assert!(
                !masque.contains(secret),
                "le secret {secret} fuit dans la sortie masquée : {masque}"
            );
        }
        assert!(
            masque.contains("ssh://git@host/z"),
            "les autres schémas gardent leur utilisateur : {masque}"
        );
        assert!(
            masque.contains("https://host/a"),
            "une URL sans identifiant est inchangée : {masque}"
        );
    }

    // Le `Display` de l'erreur `InvalidRepo` (URL refusée) ne porte pas les
    // identifiants : ils sont remplacés par `***@`.
    #[test]
    fn validate_repo_masque_les_identifiants_dans_erreur() {
        // URL refusée (préfixe `-`) mais portant un secret : le `Display` ne
        // doit pas fuiter le secret et doit rendre `***@`.
        let err = validate_repo("-https://user:FAKEPASS@host.invalid/x.git").unwrap_err();
        let rendu = err.to_string();
        assert!(
            !rendu.contains("FAKEPASS"),
            "l'erreur ne doit pas fuiter le secret : {rendu}"
        );
        assert!(
            rendu.contains("***@"),
            "les identifiants sont remplacés par `***@` : {rendu}"
        );
    }

    // ===== validate_sandbox_name =====

    #[test]
    fn validate_sandbox_name_ok() {
        validate_sandbox_name("demo-branch").unwrap();
        validate_sandbox_name("sb1").unwrap();
        validate_sandbox_name("a.b_c").unwrap();
    }

    #[test]
    fn validate_sandbox_name_rejects() {
        validate_sandbox_name("").expect_err("empty");
        validate_sandbox_name("a/b").expect_err("slash");
        validate_sandbox_name("..").expect_err("parent");
        validate_sandbox_name(".").expect_err("self");
        validate_sandbox_name("-x").expect_err("leading dash");
        validate_sandbox_name("a b").expect_err("space");
    }

    // ===== worktree_path =====

    #[test]
    fn worktree_path_value() {
        assert_eq!(worktree_path("sb1"), "worktrees/sb1");
    }

    // ===== run_checkout validation =====

    #[test]
    fn checkout_rejects_invalid_sandbox() {
        let result = run_checkout(Path::new("/tmp"), "a/b", "main", None);
        assert!(matches!(result, Err(MaintError::InvalidSandboxName { .. })));
    }

    #[test]
    fn checkout_rejects_invalid_branch() {
        let result = run_checkout(Path::new("/tmp"), "sb1", "a..b", None);
        assert!(matches!(result, Err(MaintError::InvalidBranch { .. })));
    }

    // ===== run_remove validation =====

    #[test]
    fn remove_rejects_invalid_sandbox() {
        let result = run_remove(Path::new("/tmp"), "..");
        assert!(matches!(result, Err(MaintError::InvalidSandboxName { .. })));
    }

    // ===== is_dockerfile_path =====

    // Table de vérité du helper — miroir du helper frontend dockerfileName().
    #[test]
    fn is_dockerfile_path_truth_table() {
        assert!(is_dockerfile_path("Dockerfile"));
        assert!(is_dockerfile_path("deploy/Dockerfile"));
        assert!(is_dockerfile_path("Dockerfile.dev"));
        assert!(is_dockerfile_path("Containerfile"));
        assert!(is_dockerfile_path("Containerfile.base"));
        assert!(is_dockerfile_path("build/app.dockerfile"));
        assert!(is_dockerfile_path("dockerfile"));

        assert!(!is_dockerfile_path(""));
        assert!(!is_dockerfile_path("docker-compose.yml"));
        // Piège : la règle suffixe est `.dockerfile` AVEC le point.
        assert!(!is_dockerfile_path("mydockerfile"));
        assert!(!is_dockerfile_path("notes.dockerfile.txt"));
    }

    // ===== languages_from_paths =====

    // Pureté « chemins → langages » (décision 2026-10-04, health.sdd Tasks) : le
    // mapping est la fonction pure consommée par health.rs, `detect_languages`
    // n'est plus que le wrapper git + pur.
    #[test]
    fn languages_from_paths_pure() {
        let paths: Vec<String> = [
            "Cargo.toml",
            "src/App.vue",
            "pkg/x.py",
            "Dockerfile",
            "package.json",
            "random.txt",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            languages_from_paths(&paths),
            vec!["rust", "js-ts", "vue", "python", "dockerfile"],
            "ordre fixe quel que soit l'ordre d'entrée"
        );

        assert!(
            languages_from_paths(&[String::from("README.md")]).is_empty(),
            "aucun marqueur, aucun langage"
        );

        let rev: Vec<String> = ["Dockerfile", "pyproject.toml", "Cargo.toml"]
            .map(String::from)
            .to_vec();
        assert_eq!(
            languages_from_paths(&rev),
            vec!["rust", "python", "dockerfile"],
            "ordre de sortie figé, pas l'ordre d'entrée"
        );
    }

    // ===== languages_from_paths_specdd =====

    // Marqueur `specdd` (dsd/app/planning.md#P-3, sandbox/src/maint.sdd Tasks
    // « Planification ») : tout `*.sdd` de l'arbre HEAD, toute profondeur,
    // sensible à la casse comme les autres marqueurs. Ordre figé : `specdd`
    // ferme la liste, après `dockerfile` (cohérent avec l'ordre de
    // `checks_for_languages`, health/src/checks.sdd).
    #[test]
    fn languages_from_paths_specdd() {
        assert_eq!(
            languages_from_paths(&[String::from("plan.sdd")]),
            vec!["specdd"],
            "un fichier `.sdd` seul suffit"
        );
        assert_eq!(
            languages_from_paths(&[String::from("dsd/app/planning.sdd")]),
            vec!["specdd"],
            "toute profondeur de l'arbre"
        );
        assert!(
            languages_from_paths(&[String::from("PLAN.SDD")]).is_empty(),
            "comparaison sensible à la casse comme les autres marqueurs"
        );
        let paths: Vec<String> = ["x.sdd", "Dockerfile", "Cargo.toml"]
            .map(String::from)
            .to_vec();
        assert_eq!(
            languages_from_paths(&paths),
            vec!["rust", "dockerfile", "specdd"],
            "ordre figé : specdd après dockerfile, quel que soit l'ordre d'entrée"
        );
    }

    // ===== detect_ajoute_ansible =====

    // Marqueur `ansible` (dsd/sandbox/ansible.md#FR-1, ./maint.sdd `Returns`) :
    // basename `ansible.cfg` ou `galaxy.yml` à toute profondeur, ou fichier sous
    // `roles/<rôle>/tasks/` à toute profondeur ; sensible à la casse ; un YAML
    // quelconque ne détecte rien. `ansible` ferme LANGUAGE_ORDER, en dernière
    // position. Test via la fonction pure `languages_from_paths` — le wrapper git
    // `detect_languages` délègue exactement ici (le périmètre sandbox/src/ de la
    // tâche 0.2.0 exclut les tests d'intégration git de ../../tests/maint.rs).
    #[test]
    fn detect_ajoute_ansible() {
        // Scénario : `roles/web/tasks/main.yml` → ansible.
        assert_eq!(
            languages_from_paths(&[String::from("roles/web/tasks/main.yml")]),
            vec!["ansible"],
            "un fichier sous roles/<rôle>/tasks/ suffit"
        );
        // Scénario : `deploy/ansible.cfg` → ansible.
        assert_eq!(
            languages_from_paths(&[String::from("deploy/ansible.cfg")]),
            vec!["ansible"],
            "le basename ansible.cfg à toute profondeur suffit"
        );
        // Scénario : YAML quelconque + roles/ sans tasks/ → rien.
        assert!(
            languages_from_paths(&[
                String::from("ci/build.yml"),
                String::from("roles/README.md"),
            ])
            .is_empty(),
            "un YAML quelconque ne détecte rien ; roles/ seul ne suffit pas"
        );
        // `galaxy.yml` : basename marqueur, toute profondeur.
        assert_eq!(
            languages_from_paths(&[String::from("collections/requirements/galaxy.yml")]),
            vec!["ansible"],
            "galaxy.yml est un marqueur à toute profondeur"
        );
        // `ansible` en DERNIÈRE position de l'ordre fixe, même en présence
        // d'autres langages (verrou « en dernière position » du scénario).
        assert_eq!(
            languages_from_paths(&[
                String::from("Dockerfile"),
                String::from("plan.sdd"),
                String::from("roles/web/tasks/main.yml"),
            ]),
            vec!["dockerfile", "specdd", "ansible"],
            "ansible ferme l'ordre fixe, après dockerfile et specdd"
        );
        // Sensible à la casse comme les autres marqueurs (hors dockerfile).
        assert!(
            languages_from_paths(&[
                String::from("ANSIBLE.CFG"),
                String::from("Roles/Web/Tasks/main.yml"),
            ])
            .is_empty(),
            "comparaison sensible à la casse comme les autres marqueurs"
        );
    }

    // Scenario: home neuf puis home déjà habité
    #[test]
    fn home_neuf_puis_home_deja_habite() {
        let tmp = tempfile::TempDir::new().unwrap();
        let skel = tmp.path().join("skel");
        let home = tmp.path().join("home");
        std::fs::create_dir_all(skel.join("nested")).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(skel.join(".bashrc"), "skel\n").unwrap();
        std::fs::write(skel.join("nested/config"), "skel\n").unwrap();

        let first = run_home_init_with_skel(&home, &skel, "test@example").unwrap();
        let public_path = home.join(".ssh/id_ed25519.pub");
        let generated_public = std::fs::read_to_string(&public_path).unwrap();
        assert_eq!(first.as_deref(), Some(generated_public.trim()));
        assert_eq!(
            std::fs::read_to_string(home.join(".bashrc")).unwrap(),
            "skel\n"
        );
        assert_eq!(
            std::fs::read_to_string(home.join("nested/config")).unwrap(),
            "skel\n"
        );
        assert!(home.join(".ssh/id_ed25519").is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(home.join(".ssh"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o700
            );
        }

        // L'utilisateur a modifié son home : la seconde passe ne touche à rien.
        std::fs::write(home.join(".bashrc"), "user\n").unwrap();
        std::fs::write(home.join(".ssh/id_ed25519"), "user private\n").unwrap();
        std::fs::write(&public_path, "ssh-ed25519 USER\n").unwrap();
        let second = run_home_init_with_skel(&home, &skel, "test@example").unwrap();
        assert_eq!(second.as_deref(), Some("ssh-ed25519 USER"));
        assert_eq!(
            std::fs::read_to_string(home.join(".bashrc")).unwrap(),
            "user\n"
        );
        assert_eq!(
            std::fs::read_to_string(home.join(".ssh/id_ed25519")).unwrap(),
            "user private\n"
        );
        assert_eq!(
            std::fs::read_to_string(public_path).unwrap(),
            "ssh-ed25519 USER\n"
        );
    }

    // ===== run_home_init — home hostile (Scenario « un home hostile ne fait
    // ni écraser ni fuiter », un test par cas) et droits de la clé privée
    // (Scenario « clé privée élargie au groupe ») =====

    // Exécute `run_home_init_with_skel` dans un thread sous délai : un appel
    // bloqué (FIFO lue ou écrite sans counterpart) fait ÉCHOUER le test par
    // délai plutôt que de le suspendre indéfiniment.
    fn run_home_init_avec_timeout(
        home: &Path,
        skel: &Path,
        comment: &str,
        timeout: std::time::Duration,
    ) -> Option<Result<Option<String>, MaintError>> {
        let home = home.to_path_buf();
        let skel = skel.to_path_buf();
        let comment = comment.to_string();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(run_home_init_with_skel(&home, &skel, &comment));
        });
        rx.recv_timeout(timeout).ok()
    }

    fn make_fifo(path: &Path) {
        let status = std::process::Command::new("mkfifo")
            .arg(path)
            .status()
            .expect("mkfifo disponible sur l'image sandbox");
        assert!(status.success(), "mkfifo a réussi");
    }

    fn setup_skel_home(tmp: &tempfile::TempDir) -> (std::path::PathBuf, std::path::PathBuf) {
        let skel = tmp.path().join("skel");
        let home = tmp.path().join("home");
        std::fs::create_dir(&skel).unwrap();
        std::fs::create_dir_all(home.join(".ssh")).unwrap();
        (skel, home)
    }

    // Cas 1 : un `.pub` seul (fichier régulier valide) — aucune paire n'est
    // générée, le `.pub` existant n'est ni modifié ni écrasé, sa clé est rendue.
    #[test]
    fn home_hostile_pub_seul() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (skel, home) = setup_skel_home(&tmp);
        let pub_path = home.join(".ssh/id_ed25519.pub");
        std::fs::write(&pub_path, "ssh-ed25519 AAAAUSER user@host\n").unwrap();

        let result = run_home_init_with_skel(&home, &skel, "c").unwrap();

        assert_eq!(
            result.as_deref(),
            Some("ssh-ed25519 AAAAUSER user@host"),
            "le .pub seul est publié"
        );
        assert!(
            home.join(".ssh/id_ed25519").symlink_metadata().is_err(),
            "aucune clé privée n'est générée quand le .pub existe"
        );
        assert_eq!(
            std::fs::read_to_string(&pub_path).unwrap(),
            "ssh-ed25519 AAAAUSER user@host\n",
            "le .pub existant n'est pas modifié"
        );
    }

    // Cas 2 : `id_ed25519.pub` lien vers un autre fichier — ni le lien ni sa
    // cible ne sont lus ni écrits, aucune paire générée, résultat None.
    #[test]
    fn home_hostile_pub_symlink() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (skel, home) = setup_skel_home(&tmp);
        let cible = tmp.path().join("cible.txt");
        std::fs::write(&cible, "contenu de la cible\n").unwrap();
        std::os::unix::fs::symlink(&cible, home.join(".ssh/id_ed25519.pub")).unwrap();

        let result = run_home_init_with_skel(&home, &skel, "c").unwrap();

        assert_eq!(result, None, "un .pub lien n'est jamais publié");
        assert_eq!(
            std::fs::read_to_string(&cible).unwrap(),
            "contenu de la cible\n",
            "la cible du lien n'est ni créée ni modifiée"
        );
        assert!(
            home.join(".ssh/id_ed25519").symlink_metadata().is_err(),
            "aucune clé privée n'est générée"
        );
        let md = home.join(".ssh/id_ed25519.pub").symlink_metadata().unwrap();
        assert!(md.file_type().is_symlink(), "le lien reste un lien");
    }

    // Cas 3 : `id_ed25519` lien pendant — la cible ne doit jamais être créée
    // (ssh-keygen -f suivrait le lien), aucune paire générée, résultat None.
    #[test]
    fn home_hostile_privee_pendant() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (skel, home) = setup_skel_home(&tmp);
        let cible = tmp.path().join("cible-privee");
        std::os::unix::fs::symlink(&cible, home.join(".ssh/id_ed25519")).unwrap();

        let result = run_home_init_with_skel(&home, &skel, "c").unwrap();

        assert_eq!(result, None, "rien à publier ni à dériver");
        assert!(
            cible.symlink_metadata().is_err(),
            "la cible du lien pendant n'est jamais créée"
        );
        let md = home.join(".ssh/id_ed25519").symlink_metadata().unwrap();
        assert!(md.file_type().is_symlink(), "le lien reste un lien");
    }

    // Cas 4 : un `.pub` contenant une clé privée — le contenu privé ne fuite
    // jamais dans le résultat ; la clé publique est dérivée de la privée et le
    // `.pub` hostile n'est ni effacé ni réécrit.
    #[test]
    fn home_hostile_pub_contient_privee() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (skel, home) = setup_skel_home(&tmp);
        // Première passe : génère la paire de référence.
        run_home_init_with_skel(&home, &skel, "c").unwrap();
        let pub_path = home.join(".ssh/id_ed25519.pub");
        let priv_path = home.join(".ssh/id_ed25519");
        let reference_pub = std::fs::read_to_string(&pub_path)
            .unwrap()
            .trim()
            .to_string();
        let privee = std::fs::read_to_string(&priv_path).unwrap();

        // L'« utilisateur » dépose la clé privée dans le .pub.
        std::fs::write(&pub_path, &privee).unwrap();

        let result = run_home_init_with_skel(&home, &skel, "c").unwrap();

        assert_eq!(
            result.as_deref(),
            Some(reference_pub.as_str()),
            "la clé publique rendue est celle dérivée de la clé privée"
        );
        assert!(
            !result.as_deref().unwrap().contains("PRIVATE KEY"),
            "aucun matériel privé dans le résultat"
        );
        assert_eq!(
            std::fs::read_to_string(&pub_path).unwrap(),
            privee,
            "le .pub hostile n'est ni effacé ni réécrit"
        );
    }

    // Cas 5 : une FIFO à la place du `.pub` — aucun appel ne bloque (le test
    // échoue par délai, pas par suspension), la FIFO n'est ni lue ni remplacée,
    // aucune clé privée générée.
    #[test]
    fn home_hostile_fifo_ne_bloque_pas() {
        use std::os::unix::fs::FileTypeExt;
        let tmp = tempfile::TempDir::new().unwrap();
        let (skel, home) = setup_skel_home(&tmp);
        let fifo = home.join(".ssh/id_ed25519.pub");
        make_fifo(&fifo);

        let received =
            run_home_init_avec_timeout(&home, &skel, "c", std::time::Duration::from_secs(10));
        let result = received.expect("run_home_init bloque sur la FIFO — délai dépassé");

        assert!(result.is_ok(), "la FIFO ne doit pas produire d'erreur");
        assert_eq!(result.unwrap(), None, "rien à publier ni à dériver");
        assert!(
            home.join(".ssh/id_ed25519").symlink_metadata().is_err(),
            "aucune clé privée n'est générée"
        );
        let md = fifo.symlink_metadata().unwrap();
        assert!(
            md.file_type().is_fifo(),
            "la FIFO n'est ni lue ni remplacée"
        );
    }

    // Scenario « clé privée élargie au groupe » : clé privée en fichier
    // régulier 0660, sans `.pub` → remise en 0600 et clé publique dérivée
    // rendue.
    #[test]
    fn home_cle_privee_elargie_au_groupe() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::TempDir::new().unwrap();
        let (skel, home) = setup_skel_home(&tmp);
        // Première passe : génère la paire de référence.
        run_home_init_with_skel(&home, &skel, "c").unwrap();
        let pub_path = home.join(".ssh/id_ed25519.pub");
        let priv_path = home.join(".ssh/id_ed25519");
        let reference_pub = std::fs::read_to_string(&pub_path)
            .unwrap()
            .trim()
            .to_string();
        std::fs::remove_file(&pub_path).unwrap();
        std::fs::set_permissions(&priv_path, std::fs::Permissions::from_mode(0o660)).unwrap();

        let result = run_home_init_with_skel(&home, &skel, "c").unwrap();

        assert_eq!(
            result.as_deref(),
            Some(reference_pub.as_str()),
            "la clé publique est dérivée de la clé privée"
        );
        assert_eq!(
            std::fs::metadata(&priv_path).unwrap().permissions().mode() & 0o777,
            0o600,
            "la clé privée en fichier régulier est remise en 0600"
        );
    }
}
