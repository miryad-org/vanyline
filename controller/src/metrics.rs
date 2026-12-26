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

/// Seaux de l'histogramme de durée (`metrics.sdd`, Scenario
/// `la_duree_est_un_histogramme`) — fixés à l'installation du recorder :
/// sans eux, l'exporter rend un résumé à labels `quantile` au lieu d'un
/// histogramme à `le`.
const DURATION_BUCKETS: [f64; 9] = [0.01, 0.05, 0.1, 0.5, 1.0, 5.0, 10.0, 30.0, 60.0];

/// Durée maximale d'attente d'une requête complète (`metrics.sdd`, Scenario
/// `lecture_de_requete_bornee`) : au-delà, la connexion est fermée.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

/// Nombre maximal d'octets lus pour une ligne de requête (`metrics.sdd`,
/// Scenario `lecture_de_requete_bornee`) : 8 Kio lus sans ligne complète ⇒
/// la connexion est fermée.
const MAX_REQUEST_LINE_BYTES: usize = 8192;

/// Installe le recorder global de métriques et crée les huit séries du
/// compteur à zéro (`metrics.sdd` Must) : un type jamais réconcilié se lit
/// `0`. Les seaux de l'histogramme de durée sont fixés ici
/// ([`DURATION_BUCKETS`], Scenario `la_duree_est_un_histogramme`).
/// L'échec d'installation remonte `VNL-CTL-020` — le controller
/// s'arrête au démarrage (`Raises`).
pub fn init_metrics() -> Result<PrometheusHandle, ControllerError> {
    let handle = PrometheusBuilder::new()
        .set_buckets(&DURATION_BUCKETS)
        .and_then(PrometheusBuilder::install_recorder)
        .map_err(|e| ControllerError::MetricsRecorder {
            reason: e.to_string(),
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

/// Prochaine ligne complète depuis `pending` (repleiné depuis `reader` au
/// besoin). `None` : EOF ou 8 Kio lus sans ligne complète (`metrics.sdd`,
/// Scenario `lecture_de_requete_bornee`).
async fn next_line(
    pending: &mut Vec<u8>,
    reader: &mut tokio::io::BufReader<&mut tokio::net::TcpStream>,
) -> Result<Option<String>, std::io::Error> {
    use tokio::io::AsyncReadExt;
    let mut chunk = [0u8; 512];
    loop {
        if let Some(pos) = pending.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = pending.drain(..=pos).collect();
            return Ok(Some(String::from_utf8_lossy(&line).into_owned()));
        }
        if pending.len() >= MAX_REQUEST_LINE_BYTES {
            return Ok(None);
        }
        let read = reader.read(&mut chunk).await?;
        if read == 0 {
            return Ok(None);
        }
        pending.extend_from_slice(&chunk[..read]);
    }
}

/// Phase de lecture d'une requête : ligne de requête puis en-têtes jetés
/// jusqu'à la ligne vide (ou fin de requête). `None` : EOF ou 8 Kio lus sans
/// ligne complète (`metrics.sdd`, Scenario `lecture_de_requete_bornee`).
async fn read_request(
    reader: &mut tokio::io::BufReader<&mut tokio::net::TcpStream>,
) -> Result<Option<String>, std::io::Error> {
    let mut pending: Vec<u8> = Vec::new();
    let Some(request_line) = next_line(&mut pending, reader).await? else {
        return Ok(None);
    };
    let mut header = String::new();
    for _ in 0..64 {
        header.clear();
        match next_line(&mut pending, reader).await? {
            Some(line) => {
                header = line;
                if header.trim().is_empty() {
                    break;
                }
            }
            None => break,
        }
    }
    Ok(Some(request_line))
}

/// Lit une requête HTTP et répond : `GET /metrics` → `200` avec le
/// snapshot rendu au format d'exposition 0.0.4, toute autre route → `404`
/// (`metrics.sdd` — la seule route servie). La connexion est fermée après
/// réponse (`Connection: close`). La lecture est bornée (Scenario
/// `lecture_de_requete_bornee`) : 5 s ou 8 Kio sans ligne complète ⇒ la
/// connexion est fermée sans réponse.
async fn handle_connection(
    mut stream: tokio::net::TcpStream,
    handle: PrometheusHandle,
) -> Result<(), std::io::Error> {
    use tokio::io::AsyncWriteExt;
    let mut reader = tokio::io::BufReader::new(&mut stream);
    let request_line = match tokio::time::timeout(REQUEST_TIMEOUT, read_request(&mut reader)).await
    {
        Ok(Ok(Some(line))) => line,
        // EOF, 8 Kio lus sans ligne complète, ou 5 s écoulées : on ferme.
        Ok(Ok(None)) | Err(_) => {
            stream.shutdown().await?;
            return Ok(());
        }
        Ok(Err(e)) => return Err(e),
    };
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

    /// Connexion à `addr` — reconnexion toutes les 20 ms (50 tentatives)
    /// tant que le serveur n'écoute pas encore.
    async fn connect(addr: SocketAddr) -> tokio::net::TcpStream {
        for _ in 0..50 {
            if let Ok(stream) = tokio::net::TcpStream::connect(addr).await {
                return stream;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("le serveur metrics écoute sur {addr}");
    }

    // Scenario: la_duree_est_un_histogramme
    #[test]
    fn la_duree_est_un_histogramme() {
        let handle = handle();
        observe_reconcile("project", Outcome::Success, Duration::from_millis(250));
        let rendered = handle.render();
        // Aucun label `quantile` : la durée est un histogramme, pas un résumé.
        assert!(
            !rendered.contains("quantile"),
            "aucun label quantile attendu (histogramme, pas résumé) : {rendered}"
        );
        // Séries `_bucket` avec leurs `le` — seaux fixés à l'installation du
        // recorder : 0.01, 0.05, 0.1, 0.5, 1, 5, 10, 30, 60 (+ `+Inf`).
        let mut les: Vec<f64> = rendered
            .lines()
            .filter(|line| {
                line.starts_with("vanyline_controller_reconcile_duration_seconds_bucket")
            })
            .filter_map(|line| {
                line.split("le=\"")
                    .nth(1)?
                    .split('"')
                    .next()?
                    .parse::<f64>()
                    .ok()
            })
            .collect();
        les.sort_by(f64::total_cmp);
        les.dedup();
        let expected: Vec<f64> = vec![
            0.01,
            0.05,
            0.1,
            0.5,
            1.0,
            5.0,
            10.0,
            30.0,
            60.0,
            f64::INFINITY,
        ];
        assert_eq!(les, expected, "seaux de l'histogramme : {rendered}");
    }

    // Scenario: lecture_de_requete_bornee
    #[tokio::test]
    async fn lecture_de_requete_bornee() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let handle = handle();
        // Port libre : bind d'une sonde, relève de l'adresse, puis relâchement.
        let probe = std::net::TcpListener::bind("127.0.0.1:0").expect("port libre");
        let listen = probe.local_addr().expect("adresse du port libre");
        drop(probe);

        let server = tokio::spawn(serve_metrics(listen, handle));

        // 8 Kio lus sans ligne complète ⇒ la connexion est fermée, sans
        // réponse émise.
        let mut stream = connect(listen).await;
        stream
            .write_all(&vec![b'x'; 9216])
            .await
            .expect("écriture de 8 Kio de bruit");
        let mut sink = Vec::new();
        let closed =
            tokio::time::timeout(Duration::from_secs(3), stream.read_to_end(&mut sink)).await;
        assert!(
            closed.is_ok(),
            "connexion fermée après 8 Kio lus sans ligne complète"
        );
        assert!(sink.is_empty(), "aucune réponse émise : {sink:?}");

        // 5 s passent sans ligne complète ⇒ la connexion est fermée.
        let mut stream = connect(listen).await;
        let mut sink = Vec::new();
        let closed =
            tokio::time::timeout(Duration::from_secs(8), stream.read_to_end(&mut sink)).await;
        assert!(
            closed.is_ok(),
            "connexion fermée après 5 s sans ligne complète"
        );
        server.abort();
    }
}
