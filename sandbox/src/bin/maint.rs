//! `vanyline-maint` — utilitaire de maintenance des workspaces (Jobs controller).

use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::process::ExitCode;

use vanyline_sandbox::maint;

#[derive(Parser)]
#[command(name = "vanyline-maint", version)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Crée les répertoires de cache et clone bare le repo (idempotent).
    Init {
        #[arg(long)]
        repo: String,
        #[arg(long)]
        workspace: PathBuf,
        /// Répétable : --cache cargo --cache pnpm
        #[arg(long = "cache")]
        caches: Vec<String>,
    },
    /// `git fetch --prune` sur le clone bare.
    Fetch {
        #[arg(long)]
        workspace: PathBuf,
        /// URL du dépôt : si présente, réaligne `remote.origin.url` avant le fetch.
        #[arg(long)]
        repo: Option<String>,
    },
    /// Supprime repo.git, worktrees et cache du workspace.
    Purge {
        #[arg(long)]
        workspace: PathBuf,
    },
    /// Crée le worktree de la branche pour une sandbox (idempotent).
    Checkout {
        #[arg(long)]
        workspace: PathBuf,
        #[arg(long)]
        sandbox: String,
        #[arg(long)]
        branch: String,
        #[arg(long)]
        default_branch: Option<String>,
    },
    /// Retire le worktree d'une sandbox (worktree remove + prune).
    Remove {
        #[arg(long)]
        workspace: PathBuf,
        #[arg(long)]
        sandbox: String,
    },
    /// Détection des langages du workspace ; patche Project.status si
    /// `--project` est fourni (sinon, imprime le JSON sans toucher au cluster).
    Detect {
        #[arg(long)]
        workspace: PathBuf,
        #[arg(long)]
        project: Option<String>,
    },
    /// Initialise le home et écrit la clé publique dans le fichier de résultat.
    HomeInit {
        #[arg(long)]
        home: PathBuf,
        #[arg(long)]
        comment: Option<String>,
        #[arg(long, default_value = "/dev/termination-log")]
        result_file: PathBuf,
    },
    /// Relie stdio à une socket Unix pour le pont MCP ACP.
    McpBridge {
        /// Socket Unix du relais ACP.
        socket: PathBuf,
    },
}

// tooling.sdd D3c — maint.sdd Must : discipline stdout/stderr du CLI — stdout réservée à
// la ligne JSON de `detect` (seule sortie autorisée), erreur préfixée `vanyline-maint:
// {e}` sur stderr + code 1 ; canal CLI contracté des Jobs du controller, jamais tracing
// (aucun subscriber ici — le binaire rend en argv/stdout/stderr PAR CONTRAT).
#[allow(clippy::print_stdout, clippy::print_stderr)]
#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Cmd::Init {
            repo,
            workspace,
            caches,
        } => maint::validate_repo(&repo).and_then(|()| maint::run_init(&workspace, &repo, &caches)),
        Cmd::Fetch { workspace, repo } => maint::run_fetch(&workspace, repo.as_deref()),
        Cmd::Purge { workspace } => maint::run_purge(&workspace),
        Cmd::Checkout {
            workspace,
            sandbox,
            branch,
            default_branch,
        } => maint::run_checkout(&workspace, &sandbox, &branch, default_branch.as_deref()),
        Cmd::Remove { workspace, sandbox } => maint::run_remove(&workspace, &sandbox),
        Cmd::Detect { workspace, project } => {
            match maint::run_detect_and_patch(&workspace, project.as_deref()).await {
                Ok(json) => {
                    println!("{json}");
                    Ok(())
                }
                Err(e) => Err(e),
            }
        }
        Cmd::HomeInit {
            home,
            comment,
            result_file,
        } => maint::run_home_init(&home, comment.as_deref().unwrap_or("")).and_then(|public_key| {
            let contents = public_key.map_or_else(String::new, |key| format!("{key}\n"));
            std::fs::write(&result_file, contents).map_err(|source| maint::MaintError::Io {
                path: result_file.to_string_lossy().into_owned(),
                source,
            })
        }),
        Cmd::McpBridge { socket } => Box::pin(vanyline_sandbox::acp::run_mcp_bridge(
            &socket,
            tokio::io::stdin(),
            tokio::io::stdout(),
        ))
        .await
        .map_err(|source| maint::MaintError::Io {
            path: socket.to_string_lossy().into_owned(),
            source,
        }),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("vanyline-maint: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Cli;
    use clap::Parser;

    // Scenario: le pont MCP
    #[test]
    fn le_pont_mcp() {
        assert!(Cli::try_parse_from(["vanyline-maint", "mcp-bridge", "/tmp/mcp.sock"]).is_ok());
    }
}
