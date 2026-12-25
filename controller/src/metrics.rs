//! Métriques du controller (spec : `./metrics.sdd`) — compteur et durée des
//! réconciliations (`vanyline_controller_reconcile_total`,
//! `vanyline_controller_reconcile_duration_seconds`) et port d'exploitation
//! qui les sert (`GET /metrics`, format d'exposition 0.0.4, sans
//! authentification, sur ce seul port).

use crate::error::ControllerError;
use metrics_exporter_prometheus::{PrometheusBuilder, PrometheusHandle};
use std::net::SocketAddr;
use std::time::Duration;

/// Types de ressources réconciliées (`metrics.sdd` Returns — label `kind`).
const KINDS: [&str; 4] = ["owner", "project", "sandbox", "application"];

/// Issues possibles d'une réconciliation (`metrics.sdd` Returns — label
/// `outcome`).
const OUTCOMES: [&str; 2] = ["success", "error"];

/// Installe le recorder global de métriques et crée les huit séries du
/// compteur à zéro (`metrics.sdd` Must) : un type jamais réconcilié se lit
/// `0`. L'échec d'installation remonte `VNL-CTL-020` — le controller
/// s'arrête au démarrage (`Raises`).
pub fn init_metrics() -> Result<PrometheusHandle, ControllerError> {
    let handle = PrometheusBuilder::new().install_recorder().map_err(|e| {
        ControllerError::MetricsRecorder {
            reason: e.to_string(),
        }
    })?;
    for kind in KINDS {
        for outcome in OUTCOMES {
            // L'appel du macro enregistre la série auprès du recorder — la
            // création à zéro n'exige aucun incrément.
            let _ = metrics::counter!(
                "vanyline_controller_reconcile_total",
                "kind" => kind,
                "outcome" => outcome
            );
        }
    }
    Ok(handle)
}

/// Issue d'une réconciliation observée (`metrics.sdd` Exposes).
#[derive(Clone, Copy)]
pub enum Outcome {
    /// Réconciliation terminée sans erreur.
    Success,
    /// Réconciliation terminée par erreur.
    Error,
}

/// Compte une réconciliation et sa durée (`metrics.sdd` Exposes) : le label
/// `kind` porte le type du reconcileur, `outcome` l'issue, jamais un nom
/// d'objet, de namespace ou d'utilisateur ni un message d'erreur (`Must
/// not`). Les macros `metrics` sont des no-ops silencieux sans recorder :
/// une métrique ne fait jamais échouer ni ralentir une réconciliation.
pub fn observe_reconcile(kind: &'static str, outcome: Outcome, elapsed: Duration) {
    let outcome = match outcome {
        Outcome::Success => "success",
        Outcome::Error => "error",
    };
    metrics::counter!("vanyline_controller_reconcile_total", "kind" => kind, "outcome" => outcome)
        .increment(1);
    metrics::histogram!(
        "vanyline_controller_reconcile_duration_seconds",
        "kind" => kind,
        "outcome" => outcome
    )
    .record(elapsed.as_secs_f64());
}

/// Sert `GET /metrics` sur `listen` — et rien d'autre (`metrics.sdd`
/// Exposes, Scenario `seule_route_metrics`) : format d'exposition 0.0.4,
/// sans authentification, sur ce seul port. L'ouverture du port d'écoute
/// échoue en `VNL-CTL-021` — le controller s'arrête au démarrage
/// (`Raises`) ; ensuite le serveur tourne jusqu'à la fin du process, les
/// erreurs de connexion étant journalisées sans l'arrêter.
pub async fn serve_metrics(
    listen: SocketAddr,
    handle: PrometheusHandle,
) -> Result<(), ControllerError> {
    let listener = tokio::net::TcpListener::bind(listen).await.map_err(|e| {
        ControllerError::MetricsListen {
            listen: listen.to_string(),
            reason: e.to_string(),
        }
    })?;
    tracing::info!(%listen, "metrics endpoint listening");
    loop {
        let (stream, _peer) = match listener.accept().await {
            Ok(pair) => pair,
            Err(e) => {
                tracing::warn!(error = %e, "metrics connection accept error");
                continue;
            }
        };
        let connection_handle = handle.clone();
        tokio::spawn(async move {
            if let Err(e) = handle_connection(stream, connection_handle).await {
                tracing::warn!(error = %e, "metrics connection error");
            }
        });
    }
}

/// Lit une requête HTTP et répond : `GET /metrics` → `200` avec le
/// snapshot rendu au format d'exposition 0.0.4, toute autre route → `404`
/// (`metrics.sdd` — la seule route servie). La connexion est fermée après
/// réponse (`Connection: close`).
async fn handle_connection(
    mut stream: tokio::net::TcpStream,
    handle: PrometheusHandle,
) -> Result<(), std::io::Error> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    let mut reader = tokio::io::BufReader::new(&mut stream);
    let mut request_line = String::new();
    reader.read_line(&mut request_line).await?;
    // En-têtes jetés jusqu'à la ligne vide (ou fin de requête), bornés.
    let mut header = String::new();
    for _ in 0..64 {
        header.clear();
        if reader.read_line(&mut header).await? == 0 {
            break;
        }
        if header.trim().is_empty() {
            break;
        }
    }
    let mut parts = request_line.split(' ');
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");
    let (status, body) = if method == "GET" && path == "/metrics" {
        ("200 OK", handle.render())
    } else {
        ("404 Not Found", String::new())
    };
    let length = body.len();
    let response = format!(
        "HTTP/1.1 {status}\r\ncontent-type: text/plain; version=0.0.4; charset=utf-8\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{body}"
    );
    stream.write_all(response.as_bytes()).await?;
    stream.shutdown().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::OnceLock;

    /// Recorder global installé une seule fois par process de test —
    /// l'installation est unique par process (`metrics.sdd`).
    static HANDLE: OnceLock<PrometheusHandle> = OnceLock::new();

    fn handle() -> PrometheusHandle {
        HANDLE
            .get_or_init(|| init_metrics().expect("recorder installé"))
            .clone()
    }

    // Scenario: reconciliations_comptees_par_issue
    #[test]
    fn reconciliations_comptees_par_issue() {
        let handle = handle();
        observe_reconcile("sandbox", Outcome::Success, Duration::from_millis(5));
        observe_reconcile("sandbox", Outcome::Error, Duration::from_millis(7));
        observe_reconcile("sandbox", Outcome::Error, Duration::from_millis(9));
        let rendered = handle.render();
        assert!(
            rendered.contains(
                "vanyline_controller_reconcile_total{kind=\"sandbox\",outcome=\"success\"} 1"
            ),
            "rendu attendu : {rendered}"
        );
        assert!(
            rendered.contains(
                "vanyline_controller_reconcile_total{kind=\"sandbox\",outcome=\"error\"} 2"
            ),
            "rendu attendu : {rendered}"
        );
        // Must : les huit séries du compteur sont créées à zéro au démarrage —
        // un type jamais réconcilié se lit 0.
        assert!(
            rendered.contains(
                "vanyline_controller_reconcile_total{kind=\"owner\",outcome=\"success\"} 0"
            ),
            "rendu attendu : {rendered}"
        );
        // Returns : l'histogramme de durée suit le compteur, mêmes labels.
        assert!(
            rendered.contains(
                "vanyline_controller_reconcile_duration_seconds_count{kind=\"sandbox\",outcome=\"success\"} 1"
            ),
            "rendu attendu : {rendered}"
        );
    }

    // Scenario: seule_route_metrics
    #[tokio::test]
    async fn seule_route_metrics() {
        let handle = handle();
        // Port libre : bind d'une sonde, relève de l'adresse, puis relâchement.
        let probe = std::net::TcpListener::bind("127.0.0.1:0").expect("port libre");
        let listen = probe.local_addr().expect("adresse du port libre");
        drop(probe);

        let server = tokio::spawn(serve_metrics(listen, handle));
        assert_eq!(status(listen, "/metrics").await, 200, "GET /metrics");
        assert_eq!(status(listen, "/health").await, 404, "GET /health");
        server.abort();
    }

    /// Code de statut de la réponse à `GET {path}` sur `addr` — reconnexion
    /// toutes les 20 ms (50 tentatives) tant que le serveur n'écoute pas
    /// encore.
    async fn status(addr: SocketAddr, path: &str) -> u16 {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut stream = None;
        for _ in 0..50 {
            match tokio::net::TcpStream::connect(addr).await {
                Ok(connected) => {
                    stream = Some(connected);
                    break;
                }
                Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
            }
        }
        let mut stream =
            stream.expect("le serveur metrics écoute sur le port — seul /metrics est servi");
        let request = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
        stream
            .write_all(request.as_bytes())
            .await
            .expect("écriture de la requête");
        let mut raw = Vec::new();
        stream
            .read_to_end(&mut raw)
            .await
            .expect("lecture de la réponse");
        let head = String::from_utf8_lossy(&raw);
        head.split(' ')
            .nth(1)
            .and_then(|token| token.parse::<u16>().ok())
            .expect("ligne de statut HTTP parsable")
    }
}
