//! Binaire `vanyline-controller` : point d'entrée unique de l'opérateur —
//! arbre de modules du crate, parsing de la configuration de démarrage
//! (@Cli, 19 drapeaux), client kube unique, port de métriques Prometheus
//! (@metrics, amendement 0.2.0) et lancement parallèle des quatre
//! reconcileurs (Owner, Project, Sandbox, Application) (spec : `./main.sdd` ;
//! les contrats de reconcile vivent dans les modules respectifs).

#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::assert_is_empty
    )
)]

mod application;
mod error;
mod metrics;
mod namespace;
mod owner;
mod project;
mod sandbox;

use clap::Parser;
use futures::StreamExt;
use std::sync::Arc;

#[derive(Parser)]
#[command(name = "vanyline-controller")]
struct Cli {
    /// Print CRD manifests and exit
    #[arg(long)]
    crds: bool,

    /// Tag de l'image sandbox (ghcr.io/miryad-org/vanyline-sandbox) utilisée pour
    /// les pods sandbox et les Jobs de maintenance des projets, quand
    /// `Sandbox.spec.image` est absent. Défaut : version du controller — les
    /// composants sont versionnés et publiés ensemble.
    #[arg(long, env = "SANDBOX_IMAGE_TAG", default_value = env!("CARGO_PKG_VERSION"))]
    sandbox_image_tag: String,

    #[arg(
        long,
        env = "SANDBOX_IMAGE_REPO",
        default_value = "ghcr.io/miryad-org/vanyline-sandbox"
    )]
    sandbox_image_repo: String,

    /// Image toolchain par défaut pour le langage "rust" — `rust:slim-trixie` +
    /// rust-analyzer baké au build (`toolchains/rust/Dockerfile`, publiée avec le
    /// même tag que app/sandbox/controller), utilisée quand `Sandbox.spec.toolchains`
    /// est vide et que la détection a trouvé `rust`. Surchargée par l'env
    /// `TOOLCHAIN_IMAGE_RUST`.
    #[arg(
        long,
        env = "TOOLCHAIN_IMAGE_RUST",
        default_value = concat!("ghcr.io/miryad-org/vanyline-toolchains-rust:v", env!("CARGO_PKG_VERSION"))
    )]
    toolchain_image_rust: String,

    /// Idem pour "js-ts" — `node:trixie-slim` + typescript-language-server
    /// (`toolchains/node/Dockerfile`).
    #[arg(
        long,
        env = "TOOLCHAIN_IMAGE_NODE",
        default_value = concat!("ghcr.io/miryad-org/vanyline-toolchains-node:v", env!("CARGO_PKG_VERSION"))
    )]
    toolchain_image_node: String,

    /// Image toolchain par défaut pour le langage "dockerfile" — image à
    /// runtime node (`node:trixie-slim`) + dockerfile-language-server-nodejs +
    /// hadolint + vnl-hadolint-lsp bakés (`toolchains/docker/Dockerfile`,
    /// publiée avec le même tag que app/sandbox/controller), utilisée quand
    /// `Sandbox.spec.toolchains` est vide et que la détection a trouvé
    /// `dockerfile`. Surchargée par l'env `TOOLCHAIN_IMAGE_DOCKER`.
    #[arg(
        long,
        env = "TOOLCHAIN_IMAGE_DOCKER",
        default_value = concat!("ghcr.io/miryad-org/vanyline-toolchains-docker:v", env!("CARGO_PKG_VERSION"))
    )]
    toolchain_image_docker: String,

    /// Image toolchain par défaut pour le langage "python" —
    /// `python:3.13-slim-trixie` + node/pyright + ruff + vnl-ruff-lsp bakés
    /// (`toolchains/python/Dockerfile`, feature python-support, publiée avec le
    /// même tag que app/sandbox/controller), utilisée quand
    /// `Sandbox.spec.toolchains` est vide et que la détection a trouvé `python`.
    /// Surchargée par l'env `TOOLCHAIN_IMAGE_PYTHON`.
    #[arg(
        long,
        env = "TOOLCHAIN_IMAGE_PYTHON",
        default_value = concat!("ghcr.io/miryad-org/vanyline-toolchains-python:v", env!("CARGO_PKG_VERSION"))
    )]
    toolchain_image_python: String,

    /// Image LSP par défaut pour "rust". Par défaut la même image que
    /// `TOOLCHAIN_IMAGE_RUST` (rust-analyzer y est déjà baké, cf.
    /// `toolchains/rust/Dockerfile`) — un flag séparé reste utile pour surcharger
    /// juste le LSP sans toucher la toolchain. Utilisée par `resolve_toolchain_lsp`
    /// quand `toolchain.lsp` est absent.
    #[arg(
        long,
        env = "LSP_IMAGE_RUST",
        default_value = concat!("ghcr.io/miryad-org/vanyline-toolchains-rust:v", env!("CARGO_PKG_VERSION"))
    )]
    lsp_image_rust: String,

    /// Idem pour "js-ts" — même défaut que `TOOLCHAIN_IMAGE_NODE`.
    #[arg(
        long,
        env = "LSP_IMAGE_NODE",
        default_value = concat!("ghcr.io/miryad-org/vanyline-toolchains-node:v", env!("CARGO_PKG_VERSION"))
    )]
    lsp_image_node: String,

    /// Image LSP par défaut pour "dockerfile". Par défaut la même image que
    /// `TOOLCHAIN_IMAGE_DOCKER` (docker-langserver + hadolint +
    /// vnl-hadolint-lsp y sont bakés, cf. tâche image docker-lsp) — un flag
    /// séparé reste utile pour surcharger juste le LSP sans toucher la
    /// toolchain. Utilisée par `resolve_toolchain_lsp` (et le composite
    /// hadolint de `build_sandbox_pod`) quand `toolchain.lsp` est absent.
    #[arg(
        long,
        env = "LSP_IMAGE_DOCKER",
        default_value = concat!("ghcr.io/miryad-org/vanyline-toolchains-docker:v", env!("CARGO_PKG_VERSION"))
    )]
    lsp_image_docker: String,

    /// Image LSP par défaut pour "python". Par défaut la même image que
    /// `TOOLCHAIN_IMAGE_PYTHON` (pyright + ruff + vnl-ruff-lsp y sont bakés) — un flag
    /// séparé reste utile pour surcharger juste le LSP sans toucher la toolchain.
    /// Utilisée par `resolve_toolchain_lsp` (et le composite pyright de
    /// `build_sandbox_pod`) quand `toolchain.lsp` est absent.
    #[arg(
        long,
        env = "LSP_IMAGE_PYTHON",
        default_value = concat!("ghcr.io/miryad-org/vanyline-toolchains-python:v", env!("CARGO_PKG_VERSION"))
    )]
    lsp_image_python: String,

    /// Image vscode (code-server, `toolchains/vscode/Dockerfile`) montée sur
    /// `/toolchains/vscode` dans les pods des sandboxes à `spec.vscode: true`
    /// (`/dsd/sandbox/vscode.md#FR-2`, contrat ./sandbox.sdd). Surchargée par
    /// l'env `VSCODE_IMAGE`.
    #[arg(
        long,
        env = "VSCODE_IMAGE",
        default_value = concat!("ghcr.io/miryad-org/vanyline-toolchains-vscode:v", env!("CARGO_PKG_VERSION"))
    )]
    vscode_image: String,

    /// Tag de l'image app (ghcr.io/miryad-org/vanyline-app) utilisée pour le
    /// Deployment `app`, quand `Application.spec.image` est absent.
    #[arg(long, env = "APP_IMAGE_TAG", default_value = env!("CARGO_PKG_VERSION"))]
    app_image_tag: String,

    #[arg(
        long,
        env = "APP_IMAGE_REPO",
        default_value = "ghcr.io/miryad-org/vanyline-app"
    )]
    app_image_repo: String,

    /// Image du moteur de workflow Restate déployée comme sous-ressource d'une
    /// Application qui porte `spec.restate`, quand `spec.restate.image` est
    /// absent (flag hors `main.sdd`, implémenté au patron des autres flags —
    /// cf. tâche S6c de `application.sdd`). Surchargée par l'env
    /// `RESTATE_IMAGE`. Tag épinglé à la version validée sur le cluster de
    /// test (décidé 2026-10-14 : jamais `:latest`).
    #[arg(
        long,
        env = "RESTATE_IMAGE",
        default_value = "docker.restate.dev/restatedev/restate:1.7.13"
    )]
    restate_image: String,

    /// Issuer des jetons de `ServiceAccount` posé en `VNL_TOKEN_ISSUER` sur les
    /// pods sandbox (surcharge explicite). Absent ⇒ déduit une fois au démarrage
    /// par la découverte de l'apiserver (`/.well-known/openid-configuration`,
    /// champ `issuer`). Contrat : `sandbox.sdd` « `token_issuer` ».
    #[arg(long, env = "SA_ISSUER")]
    sa_issuer: Option<String>,

    /// Liste de namespaces (séparés par des virgules) autorisés à joindre le
    /// port d'exploitation `/health` des sandboxes. Absente, vide ou sans nom ⇒
    /// aucune restriction (toute source interne au cluster). Contrat :
    /// `sandbox.sdd` « Port d'exploitation ».
    #[arg(long, env = "VNL_OPS_ALLOWED_NAMESPACES")]
    ops_allowed_namespaces: Option<String>,

    /// Adresse d'écoute du port de métriques Prometheus (`GET /metrics`,
    /// format d'exposition 0.0.4, sans authentification — `metrics.sdd`).
    /// Surchargée par l'env `VNL_METRICS_LISTEN`.
    #[arg(long, env = "VNL_METRICS_LISTEN", default_value = "0.0.0.0:9090")]
    metrics_listen: String,

    /// Active la supervision Prometheus du cluster : le controller crée les
    /// objets de collecte (`ServiceMonitor` pour les namespaces d'Owner,
    /// `PodMonitor` pour les Applications — `namespace.sdd`,
    /// `application.sdd`) quand les CRDs `monitoring.coreos.com` sont
    /// présentes. Désactivé par défaut : sans le drapeau, le controller
    /// fonctionne comme avant. Surchargé par l'env `VNL_MONITORING`.
    #[arg(long, env = "VNL_MONITORING", default_value_t = false)]
    monitoring: bool,
}

/// Découvre l'issuer des jetons de `ServiceAccount` via la découverte OIDC de
/// l'apiserver (`GET /.well-known/openid-configuration`, champ `issuer`). Une
/// seule tentative, au démarrage. `Err(raison)` si la requête échoue, si le
/// document n'est pas du JSON ou ne porte pas de `issuer` non vide.
async fn discover_token_issuer(client: &kube::Client) -> Result<String, String> {
    let req = http::Request::get("/.well-known/openid-configuration")
        .body(Vec::new())
        .map_err(|e| format!("requête de découverte invalide : {e}"))?;
    let body = client
        .request_text(req)
        .await
        .map_err(|e| format!("requête de découverte en échec : {e}"))?;
    let doc: serde_json::Value =
        serde_json::from_str(&body).map_err(|e| format!("document OIDC invalide : {e}"))?;
    doc.get("issuer")
        .and_then(serde_json::Value::as_str)
        .filter(|issuer| !issuer.is_empty())
        .map(str::to_string)
        .ok_or_else(|| "champ `issuer` absent du document OIDC".to_string())
}

/// Issuer retenu au démarrage : la surcharge `--sa-issuer` (non vide) prime
/// sans consulter la découverte ; sinon le résultat de la découverte. `None`
/// si ni l'un ni l'autre (journalisé : les Sandbox ne se réconcilieront pas).
fn resolve_issuer(flag: Option<String>, discovered: Result<String, String>) -> Option<String> {
    if let Some(issuer) = flag.map(|f| f.trim().to_string()).filter(|f| !f.is_empty()) {
        return Some(issuer);
    }
    match discovered {
        Ok(issuer) => Some(issuer),
        Err(reason) => {
            tracing::error!(
                %reason,
                "issuer des jetons de ServiceAccount inconnu : les Sandbox ne se réconcilieront pas (passer --sa-issuer)"
            );
            None
        }
    }
}

/// Parse la liste `VNL_OPS_ALLOWED_NAMESPACES` (séparée par des virgules).
/// Entrées vides ou blanches ignorées ; valeur vide ou ne contenant que
/// virgules/espaces ⇒ liste vide ⇒ aucune restriction (sandbox.sdd).
fn parse_namespaces(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .collect()
}

/// Enveloppe un reconcileur pour horodater chaque réconciliation et la
/// compter (`metrics.sdd`, amendement 0.2.0 de `main.sdd`) : `kind`
/// identifie le reconcileur, l'issue suit le `Result` du reconcileur. Les
/// macros `metrics` sont des no-ops sans recorder — une métrique ne fait
/// jamais échouer ni ralentir une réconciliation (`metrics.sdd` Must not).
async fn observed_reconcile<F, Fut, T, C>(
    kind: &'static str,
    obj: Arc<T>,
    ctx: Arc<C>,
    reconcile: F,
) -> Result<kube::runtime::controller::Action, crate::error::ControllerError>
where
    F: Fn(Arc<T>, Arc<C>) -> Fut,
    Fut: std::future::Future<
            Output = Result<kube::runtime::controller::Action, crate::error::ControllerError>,
        >,
{
    let started = std::time::Instant::now();
    let result = reconcile(obj, ctx).await;
    let outcome = if result.is_ok() {
        metrics::Outcome::Success
    } else {
        metrics::Outcome::Error
    };
    metrics::observe_reconcile(kind, outcome, started.elapsed());
    result
}

#[tokio::main]
// main.sdd Structure : un seul @main à l'ordre strict, étendu par
// l'amendement 0.2.0 (métriques) — le câblage tient dans ce fichier.
#[allow(clippy::too_many_lines)]
async fn main() {
    let cli = Cli::parse();

    // tooling.sdd D4 — main.sdd §Purpose (1) : le mode `--crds` imprime les
    // manifests CRD sur stdout, canal contracté (source de
    // deploy/controller/crds.yaml) ; unique écriture stdout hors logs.
    #[allow(clippy::print_stdout)]
    if cli.crds {
        print!("{}", vanyline_crds::crd_manifests());
        return;
    }

    let _ = tracing_subscriber::fmt::try_init();
    tracing::info!(
        "controller starting (owner + project + sandbox + application reconcilers active)"
    );

    // Amendement 0.2.0 (main.sdd) / metrics.sdd : recorder installé après
    // tracing ; l'échec arrête le controller au démarrage (VNL-CTL-020).
    let metrics_handle = metrics::init_metrics().unwrap_or_else(|e| {
        tracing::error!(error = %e, "failed to install the Prometheus metrics recorder");
        std::process::exit(1);
    });
    // Adresse invalide = port d'écoute impossible à ouvrir (metrics.sdd
    // `Raises`, VNL-CTL-021) : le controller s'arrête au démarrage.
    let metrics_listen: std::net::SocketAddr = cli.metrics_listen.parse().unwrap_or_else(|e| {
        tracing::error!(
            error = %crate::error::ControllerError::MetricsListen {
                listen: cli.metrics_listen.clone(),
                reason: format!("invalid address: {e}"),
            },
            "failed to serve the metrics endpoint"
        );
        std::process::exit(1);
    });

    let client = kube::Client::try_default().await.unwrap_or_else(|e| {
        tracing::error!(
            "failed to build kube client from in-cluster or kubeconfig context: {}",
            e
        );
        std::process::exit(1);
    });

    let sandbox_image = format!("{}:{}", cli.sandbox_image_repo, cli.sandbox_image_tag);
    let app_image = format!("{}:{}", cli.app_image_repo, cli.app_image_tag);

    let owner_ctx = Arc::new(owner::Context {
        client: client.clone(),
        monitoring: cli.monitoring,
        sandbox_image: sandbox_image.clone(),
    });
    let project_ctx = Arc::new(project::Context {
        client: client.clone(),
        sandbox_image: sandbox_image.clone(),
    });

    let owner_run = owner::build_controller(client.clone())
        .run(
            |obj, ctx| observed_reconcile("owner", obj, ctx, owner::reconcile),
            owner::error_policy,
            owner_ctx,
        )
        .for_each(|res| async move {
            if let Err(e) = res {
                tracing::warn!(error = %e, "owner reconcile loop error");
            }
        });

    let project_run = project::build_controller(client.clone())
        .run(
            |obj, ctx| observed_reconcile("project", obj, ctx, project::reconcile),
            project::error_policy,
            project_ctx,
        )
        .for_each(|res| async move {
            if let Err(e) = res {
                tracing::warn!(error = %e, "project reconcile loop error");
            }
        });

    let app_ctx = Arc::new(application::Context {
        client: client.clone(),
        default_image: app_image,
        restate_image: cli.restate_image.clone(),
        monitoring: cli.monitoring,
    });

    let application_run = application::build_controller(client.clone())
        .run(
            |obj, ctx| observed_reconcile("application", obj, ctx, application::reconcile),
            application::error_policy,
            app_ctx,
        )
        .for_each(|res| async move {
            if let Err(e) = res {
                tracing::warn!(error = %e, "application reconcile loop error");
            }
        });

    // Découverte OIDC seulement si la surcharge --sa-issuer est absente (une fois).
    let sa_issuer_flag = cli.sa_issuer.clone().filter(|f| !f.trim().is_empty());
    let discovered = if sa_issuer_flag.is_none() {
        discover_token_issuer(&client).await
    } else {
        Err(String::new())
    };
    let token_issuer = resolve_issuer(sa_issuer_flag, discovered);

    let sandbox_ctx = Arc::new(sandbox::Context {
        client: client.clone(),
        token_issuer,
        ops_allowed_namespaces: parse_namespaces(
            cli.ops_allowed_namespaces.as_deref().unwrap_or(""),
        ),
        default_image: sandbox_image.clone(),
        toolchain_image_rust: cli.toolchain_image_rust.clone(),
        toolchain_image_node: cli.toolchain_image_node.clone(),
        toolchain_image_docker: cli.toolchain_image_docker.clone(),
        toolchain_image_python: cli.toolchain_image_python.clone(),
        lsp_image_rust: cli.lsp_image_rust.clone(),
        lsp_image_node: cli.lsp_image_node.clone(),
        lsp_image_docker: cli.lsp_image_docker.clone(),
        lsp_image_python: cli.lsp_image_python.clone(),
        vscode_image: cli.vscode_image.clone(),
    });

    let sandbox_run = sandbox::build_controller(client)
        .run(
            |obj, ctx| observed_reconcile("sandbox", obj, ctx, sandbox::reconcile),
            sandbox::error_policy,
            sandbox_ctx,
        )
        .for_each(|res| async move {
            if let Err(e) = res {
                tracing::warn!(error = %e, "sandbox reconcile loop error");
            }
        });

    // Le serveur de métriques tourne avec les quatre reconcileurs ; s'il ne
    // peut pas ouvrir le port, le controller s'arrête au démarrage
    // (metrics.sdd `Raises`, VNL-CTL-021).
    tokio::select! {
        served = metrics::serve_metrics(metrics_listen, metrics_handle) => {
            if let Err(e) = served {
                tracing::error!(error = %e, "failed to serve the metrics endpoint");
                std::process::exit(1);
            }
        }
        () = async {
            tokio::join!(owner_run, project_run, sandbox_run, application_run);
        } => {
            tracing::warn!("reconciler loops ended");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Scenario-equivalent (main.sdd `Accepts`/`Exposes` — tests unitaires des
    // fonctions pures ; la découverte réseau reste hors tests, cluster requis).
    #[test]
    fn parse_namespaces_liste_et_vide() {
        assert_eq!(parse_namespaces(""), Vec::<String>::new());
        assert_eq!(parse_namespaces(" , ,"), Vec::<String>::new());
        assert_eq!(
            parse_namespaces("monitoring, kydah-core,"),
            vec!["monitoring".to_string(), "kydah-core".to_string()]
        );
    }

    #[test]
    fn resolve_issuer_surcharge_prime_sur_decouverte() {
        assert_eq!(
            resolve_issuer(
                Some("https://surcharge".to_string()),
                Err("apiserver muet".to_string())
            ),
            Some("https://surcharge".to_string())
        );
    }

    #[test]
    fn resolve_issuer_decouverte_sans_flag() {
        assert_eq!(
            resolve_issuer(None, Ok("https://k8s.example".to_string())),
            Some("https://k8s.example".to_string())
        );
    }

    #[test]
    fn resolve_issuer_flag_vide_utilise_decouverte() {
        assert_eq!(
            resolve_issuer(
                Some("   ".to_string()),
                Ok("https://k8s.example".to_string())
            ),
            Some("https://k8s.example".to_string())
        );
    }

    #[test]
    fn resolve_issuer_sans_flag_ni_decouverte_none() {
        assert_eq!(resolve_issuer(None, Err("pas de issuer".to_string())), None);
    }

    // Scenario: cli_defauts_compiles_sans_env
    // Given : environnement où les seize variables d'env du controller sont
    // absentes — précondition tenue dans les environnements de test du projet
    // (isolation stricte de l'env : tâche harnais ouverte de main.sdd,
    // `temp_env` vs `unsafe` non tranchée — cf. rapport).
    #[test]
    fn cli_defauts_compiles_sans_env() {
        let cli = Cli::try_parse_from(["vanyline-controller"]).expect("parse minimal");
        assert!(!cli.crds, "crds est un booléen d'action, absent => false");
        assert_eq!(cli.sandbox_image_tag, env!("CARGO_PKG_VERSION"));
        assert_eq!(
            cli.sandbox_image_repo,
            "ghcr.io/miryad-org/vanyline-sandbox"
        );
        assert_eq!(cli.app_image_tag, env!("CARGO_PKG_VERSION"));
        assert_eq!(cli.app_image_repo, "ghcr.io/miryad-org/vanyline-app");
        assert_eq!(
            cli.restate_image, "docker.restate.dev/restatedev/restate:1.7.13",
            "tag épinglé, jamais :latest"
        );
        assert_eq!(
            cli.vscode_image,
            concat!(
                "ghcr.io/miryad-org/vanyline-toolchains-vscode:v",
                env!("CARGO_PKG_VERSION")
            )
        );
        assert_eq!(
            cli.toolchain_image_rust,
            concat!(
                "ghcr.io/miryad-org/vanyline-toolchains-rust:v",
                env!("CARGO_PKG_VERSION")
            )
        );
        assert_eq!(
            cli.toolchain_image_node,
            concat!(
                "ghcr.io/miryad-org/vanyline-toolchains-node:v",
                env!("CARGO_PKG_VERSION")
            )
        );
        assert_eq!(
            cli.toolchain_image_docker,
            concat!(
                "ghcr.io/miryad-org/vanyline-toolchains-docker:v",
                env!("CARGO_PKG_VERSION")
            )
        );
        assert_eq!(
            cli.toolchain_image_python,
            concat!(
                "ghcr.io/miryad-org/vanyline-toolchains-python:v",
                env!("CARGO_PKG_VERSION")
            )
        );
        // Les quatre LSP valent par défaut leurs homonymes toolchain.
        assert_eq!(cli.lsp_image_rust, cli.toolchain_image_rust);
        assert_eq!(cli.lsp_image_node, cli.toolchain_image_node);
        assert_eq!(cli.lsp_image_docker, cli.toolchain_image_docker);
        assert_eq!(cli.lsp_image_python, cli.toolchain_image_python);
        assert!(cli.sa_issuer.is_none(), "--sa-issuer sans défaut");
        assert!(
            cli.ops_allowed_namespaces.is_none(),
            "--ops-allowed-namespaces sans défaut"
        );
    }

    // Scenario: drapeaux_de_supervision
    // Given aucune variable d'env, puis `VNL_MONITORING=true` et
    // `--metrics-listen 127.0.0.1:9999`.
    // Justification de l'`#[allow]` : manipulation d'env du Scenario sous
    // `cfg(test)` — harnais de tests non tranché de main.sdd `Tasks`
    // (`temp_env` non retenu, pas de dev-dependency ajoutée).
    #[allow(unsafe_code)]
    #[test]
    fn drapeaux_de_supervision() {
        // Aucune variable d'env : défauts compilés.
        let cli = Cli::try_parse_from(["vanyline-controller"]).expect("parse minimal");
        assert!(!cli.monitoring, "--monitoring : défaut false");
        assert_eq!(cli.metrics_listen, "0.0.0.0:9090");

        // `VNL_MONITORING=true` (env) + `--metrics-listen 127.0.0.1:9999`
        // (flag) : le flag surcharge le défaut, l'env surcharge le défaut
        // de monitoring.
        unsafe {
            std::env::set_var("VNL_MONITORING", "true");
        }
        let cli =
            Cli::try_parse_from(["vanyline-controller", "--metrics-listen", "127.0.0.1:9999"])
                .expect("parse avec env + flag");
        assert!(cli.monitoring, "VNL_MONITORING=true surcharge le défaut");
        assert_eq!(cli.metrics_listen, "127.0.0.1:9999");
        unsafe {
            std::env::remove_var("VNL_MONITORING");
        }
    }
}
