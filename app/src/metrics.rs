//! Métriques d'`app` et port d'exploitation qui les sert (spec : `./metrics.sdd`) —
//! `init_metrics` installe le recorder global, `CountingTurnLock` compte les tours actifs,
//! `RunMetricsConsumer` compte les fins de run, `serve_metrics` sert `GET /metrics` sur un
//! port distinct du port utilisateur, hors du routeur principal.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use metrics_exporter_prometheus::{PrometheusBuilder, PrometheusHandle};
use sea_orm::DatabaseConnection;

use crate::db::entities::user_activity;
use crate::error::AppError;
use crate::workflow::status::{RestateAdmin, RunState, fetch_statuses};

/// Durée du cache des jauges calculées (`metrics.sdd` `Handles`) : 30 s — au-delà, chaque
/// source est retentée ; en deçà, sa dernière valeur réussie est re-posée sans requête.
const CACHE_DUREE: Duration = Duration::from_secs(30);

/// Installe le recorder global de métriques et rend le handle d'exposition
/// (`metrics.sdd` `Exposes`). L'installation est unique par processus : une seconde
/// tentative est refusée — `VNL-APP-MET-001`, l'app ne démarre pas (`Raises`).
pub fn init_metrics() -> Result<PrometheusHandle, AppError> {
    let handle = PrometheusBuilder::new()
        .install_recorder()
        .map_err(|e| AppError::MetricsRecorder(e.to_string()))?;
    // `metrics.sdd` `Handles` : `llm_turns_active` vaut `0` dès le démarrage — la série est
    // créée à l'installation du recorder, pas au premier tour.
    poser_jauges_de_demarrage();
    Ok(handle)
}

/// Pose les jauges à leur valeur de démarrage (`metrics.sdd` `Handles`) : `llm_turns_active`
/// vaut `0` dès le démarrage, avant tout tour.
fn poser_jauges_de_demarrage() {
    metrics::gauge!("vanyline_app_llm_turns_active").set(0);
}

/// Décorateur du verrou de tour (`metrics.sdd` `Exposes`) : compte les permis obtenus dans
/// la jauge `vanyline_app_llm_turns_active` (incrément à l'obtention, décrémentation à la
/// destruction du permis rendu, y compris sur annulation ou erreur) et laisse passer tel
/// quel le résultat du verrou décoré (`Handles`, `Must not` : aucun changement de
/// comportement du verrou).
pub struct CountingTurnLock {
    inner: Arc<dyn lymaille::TurnLock>,
}

impl CountingTurnLock {
    /// Décorateur du verrou `inner` (`metrics.sdd` `Exposes`).
    #[must_use]
    pub fn new(inner: Arc<dyn lymaille::TurnLock>) -> Self {
        Self { inner }
    }
}

impl lymaille::TurnLock for CountingTurnLock {
    fn try_begin(
        &self,
        session: lymaille::SessionId,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = lymaille::SessionResult<lymaille::TurnPermit>> + Send>,
    > {
        // Le verrou décoré est cloné dans la future `'static` (le trait n'emprunte pas `self`).
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            // Le résultat du verrou décoré passe tel quel (`Handles` : « il laisse passer tel
            // quel le résultat du verrou décoré ») — refus et panne compris, sans comptage.
            let permit = inner.try_begin(session).await?;
            // Incrément à l'OBTENTION d'un permis (`Handles`) ; la décrémentation est portée
            // par le permis rendu ci-dessous : son `Drop` exécute la closure, y compris sur
            // annulation ou erreur.
            metrics::gauge!("vanyline_app_llm_turns_active").increment(1);
            let session = permit.session().clone();
            let lost = permit.lost();
            Ok(lymaille::TurnPermit::new(
                session,
                move || {
                    metrics::gauge!("vanyline_app_llm_turns_active").decrement(1);
                    // La destruction du permis décoré déclenche le release ORIGINAL du permis
                    // décoré, une seule fois (`TurnPermit::drop`) : le comportement du verrou
                    // décoré est laissé tel quel (`Must not`).
                    drop(permit);
                },
                lost,
            ))
        })
    }
}

/// Consommateur d'événements des fins de run (`metrics.sdd` `Exposes`) : compte le
/// compteur `vanyline_app_workflow_runs_finished_total{outcome}` pour chaque
/// `workflow.run.finished` et solde la ligne (`Delivery::Done`). Aucun label d'identité
/// (`Must not`) : seul l'`outcome` contracté (`succeeded` | `failed`) est porté ; un
/// événement d'un autre type déclaré dans la même configuration solde sans compter.
/// Les événements ANTÉRIEURS au démarrage (`Scenario anciens_evenements_ignores` — rejeu
/// après redémarrage) sont soldés sans incrémenter le compteur.
pub struct RunMetricsConsumer {
    /// Instant du démarrage du processus (construction du consommateur, au démarrage de
    /// l'app) : les événements de fin de run dont `created_at` est antérieur sont des rejeux
    /// (`Scenario anciens_evenements_ignores`) — soldés sans compter.
    demarre_le: chrono::DateTime<chrono::Utc>,
}

impl RunMetricsConsumer {
    /// Consommateur neuf (`metrics.sdd` `Exposes`) — horodaté à l'instant de sa construction.
    #[must_use]
    pub fn new() -> Self {
        Self {
            demarre_le: chrono::Utc::now(),
        }
    }
}

impl Default for RunMetricsConsumer {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl miryad_core::events::EventConsumer for RunMetricsConsumer {
    fn name(&self) -> &'static str {
        "metrics"
    }

    async fn handle(
        &self,
        _db: &DatabaseConnection,
        event: &miryad_core::events::Event,
    ) -> Result<miryad_core::events::Delivery, String> {
        if event.created_at < self.demarre_le {
            // `Scenario anciens_evenements_ignores` : événement antérieur au démarrage du
            // processus, remis au nouveau consommateur (rejeu) — soldé SANS incrémenter le
            // compteur, pour qu'un rejeu au redémarrage ne gonfle pas les compteurs.
            tracing::debug!("événement antérieur au démarrage, soldé sans compter (rejeu)");
            return Ok(miryad_core::events::Delivery::Done);
        }
        if event.kind == miryad_core::events::RUN_FINISHED_KIND {
            // `outcome` du contrat (`events/run_finished.sdd`) : `succeeded` | `failed`.
            // Toute autre forme solde sans compter — la métrique ne porte que le contrat.
            let outcome = event
                .payload
                .get("outcome")
                .and_then(serde_json::Value::as_str);
            match outcome {
                // Les valeurs de labels sont `'static` (`metrics` : `Into<SharedString>` =
                // `Into<Cow<'static, str>>`) : le contrat n'a que ces deux formes.
                Some("succeeded") => {
                    metrics::counter!("vanyline_app_workflow_runs_finished_total", "outcome" => "succeeded")
                        .increment(1);
                }
                Some("failed") => {
                    metrics::counter!("vanyline_app_workflow_runs_finished_total", "outcome" => "failed")
                        .increment(1);
                }
                _ => tracing::debug!(
                    "fin de run hors contrat d'`outcome`, compteur non incrémenté (jamais la charge utile)"
                ),
            }
        }
        Ok(miryad_core::events::Delivery::Done)
    }
}

/// Dernières valeurs réussies des jauges calculées et instant du dernier essai par source
/// (`metrics.sdd` `Handles` — cache de 30 s) : une source en échec journalise et omet ses
/// séries sans empêcher les autres.
#[derive(Default)]
struct Cache {
    /// `(known, active)` — dernière passe réussie de [`compter_utilisateurs`].
    users: Option<(u64, u64)>,
    /// Instant du dernier essai [`compter_utilisateurs`].
    users_essai: Option<Instant>,
    /// `(status, count)` — dernière passe réussie de [`compter_runs`].
    runs: Option<Vec<(&'static str, u64)>>,
    /// Instant du dernier essai [`compter_runs`].
    runs_essai: Option<Instant>,
}

/// Sert `GET /metrics` sur `listen` — et rien d'autre (`metrics.sdd` `Exposes`, `Must` :
/// port distinct du port utilisateur, hors du routeur principal). Les jauges issues de la
/// base et de Restate sont calculées à la demande avec un cache de 30 s ; une source en
/// échec omet ses séries et journalise sans bloquer les autres (`Handles`). L'ouverture du
/// port échoue en `VNL-APP-MET-002` — l'app ne démarre pas (`Raises`) ; ensuite le serveur
/// tourne jusqu'à la fin du process, les erreurs de connexion étant journalisées sans
/// l'arrêter.
pub async fn serve_metrics(
    listen: SocketAddr,
    handle: PrometheusHandle,
    db: DatabaseConnection,
    runtime: Option<Arc<dyn RestateAdmin>>,
) -> Result<(), AppError> {
    let listener = tokio::net::TcpListener::bind(listen)
        .await
        .map_err(|e| AppError::MetricsListen(format!("{listen}: {e}")))?;
    tracing::info!(%listen, "metrics endpoint listening");
    let cache = Arc::new(tokio::sync::Mutex::new(Cache::default()));
    loop {
        let (stream, _peer) = match listener.accept().await {
            Ok(pair) => pair,
            Err(e) => {
                tracing::warn!(error = %e, "metrics connection accept error");
                continue;
            }
        };
        let connection_handle = handle.clone();
        let connection_db = db.clone();
        let connection_runtime = runtime.clone();
        let connection_cache = Arc::clone(&cache);
        tokio::spawn(async move {
            if let Err(e) = handle_connection(
                stream,
                connection_handle,
                connection_db,
                connection_runtime,
                connection_cache,
            )
            .await
            {
                tracing::warn!(error = %e, "metrics connection error");
            }
        });
    }
}

/// Durée du silence toléré sur une connexion (`metrics.sdd` `Scenario
/// port_lu_avant_de_calculer`, `entetes_bornes`) : une connexion qui n'envoie rien — ou
/// qui interrompt sa requête — est fermée après 5 s.
const DUREE_SILENCE: Duration = Duration::from_secs(5);

/// Nombre maximal d'octets lus pour une ligne de requête (`metrics.sdd` `Scenario
/// entetes_bornes`) : 8 Kio lus sans ligne complète ⇒ la connexion est fermée — même borne
/// que `controller/src/metrics.rs` (`lecture_de_requete_bornee`).
const MAX_REQUEST_LINE_BYTES: usize = 8192;

/// Prochaine ligne complète depuis `pending` (repleiné depuis `reader` au besoin). `None` :
/// EOF ou 8 Kio lus sans ligne complète (`metrics.sdd` `Scenario entetes_bornes`).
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

/// Phase de lecture d'une requête : ligne de requête puis en-têtes jetés jusqu'à la ligne
/// vide (ou fin de requête). `None` : EOF ou 8 Kio lus sans ligne complète (`metrics.sdd`
/// `Scenario entetes_bornes`).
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

/// Lit une requête HTTP et répond : `GET /metrics` → `200` avec le snapshot rendu au format
/// d'exposition 0.0.4, APRÈS rafraîchissement des jauges calculées ; toute autre route →
/// `404` SANS rafraîchissement (`Scenario port_lu_avant_de_calculer` : aucune requête à la
/// base ni à Restate hors de `/metrics`). La requête est lue AVANT tout calcul, sous délai
/// ET sous borne de taille (`Scenario entetes_bornes`) : 5 s écoulées, 8 Kio lus sans
/// ligne complète, ou EOF ⇒ la connexion est fermée sans réponse. La connexion est fermée
/// après réponse (`Connection: close`).
async fn handle_connection(
    mut stream: tokio::net::TcpStream,
    handle: PrometheusHandle,
    db: DatabaseConnection,
    runtime: Option<Arc<dyn RestateAdmin>>,
    cache: Arc<tokio::sync::Mutex<Cache>>,
) -> Result<(), std::io::Error> {
    use tokio::io::AsyncWriteExt;
    let mut reader = tokio::io::BufReader::new(&mut stream);
    // La requête entière (ligne + en-têtes) est lue SOUS délai et sous borne de taille
    // (`Scenario entetes_bornes`, `port_lu_avant_de_calculer`) : une connexion muette ou
    // qui déborde 8 Kio sans ligne complète est fermée après 5 s au plus, sans aucune
    // requête aux sources.
    let request_line = match tokio::time::timeout(DUREE_SILENCE, read_request(&mut reader)).await {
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
        // Les jauges ne sont calculées QUE pour la route servie (`Scenario
        // port_lu_avant_de_calculer`) : aucune autre requête ne touche la base ni Restate.
        rafraichir(&db, runtime.as_deref(), &cache).await;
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

/// Rafraîchit les jauges calculées au plus une fois par [`CACHE_DUREE`] (`Handles`) : chaque
/// source est tentée INDÉPENDAMENT — un échec journalise, omet ses séries et n'empêche pas
/// l'autre ; une valeur réussie en cache est re-posée sans requête.
async fn rafraichir(
    db: &DatabaseConnection,
    runtime: Option<&dyn RestateAdmin>,
    cache: &tokio::sync::Mutex<Cache>,
) {
    let maintenant = Instant::now();
    let (users, users_essai, runs, runs_essai) = {
        let cache = cache.lock().await;
        (
            cache.users,
            cache.users_essai,
            cache.runs.clone(),
            cache.runs_essai,
        )
    };

    // Utilisateurs (`vanyline_app_users{state}`) : connus, puis actifs depuis 24 h.
    let users_frais =
        users_essai.is_some_and(|essai| maintenant.duration_since(essai) < CACHE_DUREE);
    if !users_frais {
        match compter_utilisateurs(db).await {
            Ok(compte) => {
                poser_users(&compte);
                cache.lock().await.users = Some(compte);
            }
            Err(e) => tracing::warn!(error = %e, "user metrics unavailable"),
        }
        cache.lock().await.users_essai = Some(maintenant);
    } else if let Some(compte) = users {
        poser_users(&compte);
    }

    // Runs (`vanyline_app_workflow_runs{status}`) : lancements de 24 h, statut lu dans
    // Restate. Moteur absent (`None`) : aucune requête, aucune série.
    let runs_frais = runs_essai.is_some_and(|essai| maintenant.duration_since(essai) < CACHE_DUREE);
    if !runs_frais {
        match compter_runs(db, runtime).await {
            Ok(Some(compte)) => {
                poser_runs(&compte);
                cache.lock().await.runs = Some(compte);
            }
            // Moteur absent : aucune série posée, rien à mettre en cache.
            Ok(None) => {}
            Err(e) => tracing::warn!(error = %e, "workflow runs metrics unavailable"),
        }
        cache.lock().await.runs_essai = Some(maintenant);
    } else if let Some(compte) = runs {
        poser_runs(&compte);
    }
}

/// Conversion d'un compte en valeur de jauge : `metrics.sdd` `Returns` — la jauge Prometheus
/// est un f64, les comptes sont de petits entiers ; la perte de précision au-delà de 2^53 est
/// théorique (même patron assumé que `sandbox/src/usage.rs`).
#[allow(clippy::cast_precision_loss)]
fn en_f64(nombre: u64) -> f64 {
    nombre as f64
}

/// Pose les jauges d'utilisateurs (`Returns`) — valeurs comptées, jamais une identité
/// (`Must not`).
fn poser_users(compte: &(u64, u64)) {
    metrics::gauge!("vanyline_app_users", "state" => "known").set(en_f64(compte.0));
    metrics::gauge!("vanyline_app_users", "state" => "active").set(en_f64(compte.1));
}

/// Les huit statuts que porte la jauge des runs (`metrics.sdd` `Handles`) : un statut sans
/// run se lit `0` — la série n'est pas absente une fois la jauge calculée.
const ETATS_RUN: [RunState; 8] = [
    RunState::Pending,
    RunState::Running,
    RunState::Suspended,
    RunState::BackingOff,
    RunState::Succeeded,
    RunState::Failed,
    RunState::Cancelled,
    RunState::Unknown,
];

/// Pose les jauges de runs par statut (`Returns`, `Handles` : les HUIT statuts, à `0` quand
/// aucun run ne l'a) — le label porte le statut contracté (`'static` : exigence des labels de
/// `metrics`), jamais un nom de workflow, de projet ou de sandbox (`Must not`).
fn poser_runs(compte: &[(&'static str, u64)]) {
    for etat in ETATS_RUN {
        let status = etat_label(etat);
        let nombre = compte
            .iter()
            .find(|(pose, _)| *pose == status)
            .map_or(0, |(_, nombre)| *nombre);
        metrics::gauge!("vanyline_app_workflow_runs", "status" => status).set(en_f64(nombre));
    }
}

/// Utilisateurs connus (`miryad_users`) et actifs depuis 24 h (`vanyline_user_activity`,
/// `Handles` — vues depuis moins de 24 h).
async fn compter_utilisateurs(db: &DatabaseConnection) -> Result<(u64, u64), AppError> {
    use sea_orm::{ConnectionTrait, Statement};
    let stmt = Statement::from_sql_and_values(
        db.get_database_backend(),
        "SELECT COUNT(*) FROM miryad_users".to_string(),
        [],
    );
    let ligne = db.query_one_raw(stmt).await?;
    let connus = match ligne {
        Some(ligne) => ligne.try_get_by_index::<i64>(0)?,
        None => 0,
    };
    let connus = u64::try_from(connus.max(0)).unwrap_or_default();
    let actifs = user_activity::active_since(
        db,
        il_y_a_24h().ok_or_else(|| {
            AppError::InternalError("VNL-DB-006: 24-hour activity window".to_string())
        })?,
    )
    .await?;
    Ok((connus, actifs))
}

/// Runs lancés par l'app depuis 24 h (`vanyline_workflow_runs`), comptés par statut lu dans
/// Restate (`workflow/status.sdd`). Moteur absent (`None`) : aucune requête, `None` — aucune
/// série posée, la jauge des runs n'a de sens qu'en présence d'un moteur.
async fn compter_runs(
    db: &DatabaseConnection,
    runtime: Option<&dyn RestateAdmin>,
) -> Result<Option<Vec<(&'static str, u64)>>, AppError> {
    use crate::db::entities::workflow_runs;
    use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
    let Some(runtime) = runtime else {
        return Ok(None);
    };
    let seuil = il_y_a_24h()
        .ok_or_else(|| AppError::InternalError("VNL-DB-006: 24-hour run window".to_string()))?;
    let lignes = workflow_runs::Entity::find()
        .filter(workflow_runs::Column::StartedAt.gte(seuil))
        .all(db)
        .await?;
    let identifiants: Vec<String> = lignes
        .iter()
        .map(|ligne| ligne.invocation_id.clone())
        .collect();
    if identifiants.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let statuts = fetch_statuses(runtime, &identifiants)
        .await
        .map_err(|e| AppError::WorkflowEngineUnavailable(e.to_string()))?;
    let mut labels: Vec<&'static str> = statuts
        .values()
        .map(|statut| etat_label(statut.state))
        .collect();
    labels.sort_unstable();
    let mut comptes: Vec<(&'static str, u64)> = Vec::new();
    for label in labels {
        match comptes.last_mut() {
            Some((dernier, compte)) if *dernier == label => *compte = compte.saturating_add(1),
            _ => comptes.push((label, 1)),
        }
    }
    Ok(Some(comptes))
}

/// Label de métrique d'un état de run — enum contracté (`workflow/status.sdd`), jamais une
/// identité (`Must not`).
fn etat_label(etat: RunState) -> &'static str {
    match etat {
        RunState::Pending => "pending",
        RunState::Running => "running",
        RunState::Suspended => "suspended",
        RunState::BackingOff => "backing_off",
        RunState::Succeeded => "succeeded",
        RunState::Failed => "failed",
        RunState::Cancelled => "cancelled",
        RunState::Unknown => "unknown",
    }
}

/// Instant « 24 h avant maintenant » (`Handles` — fenêtres des jauges) ; `None` seulement
/// si l'horloge ne sait pas exprimer le décalage (jamais en pratique, propagé comme erreur).
fn il_y_a_24h() -> Option<chrono::DateTime<chrono::Utc>> {
    let delta = chrono::TimeDelta::try_hours(24)?;
    chrono::Utc::now().checked_sub_signed(delta)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::entities::user_activity;
    use crate::db::test_support::real_db;
    use chrono::{TimeDelta, Utc};
    use lymaille::{SessionId, TurnGate, TurnLock};
    use miryad_core::events::{Event, EventConsumer, RUN_FINISHED_KIND};
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Recorder global installé UNE seule fois par process de test — l'installation est
    /// unique par processus (`metrics.sdd`, `Raises`).
    static HANDLE: OnceLock<PrometheusHandle> = OnceLock::new();

    /// Handle du process de test : installe le recorder au premier usage.
    fn handle_de_test() -> PrometheusHandle {
        HANDLE
            .get_or_init(|| init_metrics().expect("recorder installé"))
            .clone()
    }

    /// Les jauges sont un état GLOBAL : les Scenario qui affirment des valeurs exactes sur
    /// les mêmes séries (utilisateurs, runs) sont sérialisés sur ce verrou.
    static VERROU_RENDU: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    /// Port libre : bind d'une sonde, relève de l'adresse, relâchement (patron
    /// `controller/src/metrics.rs`).
    fn port_libre() -> std::net::SocketAddr {
        let sonde = std::net::TcpListener::bind("127.0.0.1:0").expect("port libre");
        let addr = sonde.local_addr().expect("adresse du port libre");
        drop(sonde);
        addr
    }

    /// Connexion à `addr` — reconnexion toutes les 20 ms (50 tentatives) tant que le serveur
    /// n'écoute pas encore (même patron que `get`).
    async fn connexion(addr: std::net::SocketAddr) -> tokio::net::TcpStream {
        for _ in 0..50 {
            if let Ok(stream) = tokio::net::TcpStream::connect(addr).await {
                return stream;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("le serveur metrics écoute sur {addr}");
    }

    /// `GET {path}` sur `addr` → (code de statut, corps) : reconnexion toutes les 20 ms
    /// (50 tentatives) tant que le serveur n'écoute pas encore.
    async fn get(addr: std::net::SocketAddr, path: &str) -> (u16, String) {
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
        let requete = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
        stream
            .write_all(requete.as_bytes())
            .await
            .expect("écriture de la requête");
        let mut brut = Vec::new();
        stream
            .read_to_end(&mut brut)
            .await
            .expect("lecture de la réponse");
        let texte = String::from_utf8_lossy(&brut).to_string();
        let statut = texte
            .split(' ')
            .nth(1)
            .and_then(|token| token.parse::<u16>().ok())
            .expect("ligne de statut HTTP parsable");
        let corps = texte
            .split_once("\r\n\r\n")
            .map_or("", |(_, corps)| corps)
            .to_string();
        (statut, corps)
    }

    /// Pose une ligne d'activité (via [`user_activity::touch`], l'entrée exposée).
    async fn vue(db: &DatabaseConnection, sujet: &str, vu: chrono::DateTime<Utc>) {
        user_activity::touch(db, sujet, vu)
            .await
            .expect("ligne d'activité posée");
    }

    /// Run lancé par l'app (`vanyline_workflow_runs`, même forme que la fixture de
    /// `db/entities/workflow_runs.rs`) — `started_at` : maintenant (dans les 24 h).
    #[allow(clippy::too_many_arguments)]
    async fn run_lance(
        db: &DatabaseConnection,
        proprietaire: i32,
        run_id: &str,
        invocation: &str,
        projet: &str,
        workflow: &str,
    ) {
        use sea_orm::{ActiveValue::NotSet, EntityTrait, Set};
        crate::db::entities::workflow_runs::Entity::insert(
            crate::db::entities::workflow_runs::ActiveModel {
                id: NotSet,
                owner_id: Set(proprietaire),
                project_name: Set(projet.to_string()),
                sandbox_name: Set(None),
                definition_id: Set(None),
                definition_name: Set(workflow.to_string()),
                run_id: Set(run_id.to_string()),
                run_key: Set(format!("key-{run_id}")),
                invocation_id: Set(invocation.to_string()),
                scope: Set("project".to_string()),
                triggered_by: Set("ui".to_string()),
                started_at: Set(Utc::now()),
            },
        )
        .exec(db)
        .await
        .expect("ligne de run posée");
    }

    /// Event de type donné, charge utile donnée (même forme que l'émetteur de la crate).
    fn evenement(kind: &str, payload: serde_json::Value) -> Event {
        Event {
            id: 1,
            kind: kind.to_string(),
            scope: "workflow/demo/failed".to_string(),
            payload,
            created_at: Utc::now(),
            dedup_key: None,
        }
    }

    /// Scenario: `tours_actifs_comptes_et_rendus` — le décorateur compte deux permis pris
    /// puis rend la jauge à zéro à leur destruction. Recorder NEUF et local à ce fil (même
    /// pattern que `statut_retombe_a_zero`) : la jauge est un état GLOBAL du recorder —
    /// un autre test du même process qui prend un permis pendant ce test fausserait la
    /// valeur lue.
    #[tokio::test]
    async fn tours_actifs_comptes_et_rendus() {
        let recorder = PrometheusBuilder::new().build_recorder();
        let rendu = recorder.handle();
        let _local = metrics::set_default_local_recorder(&recorder);
        let verrou = CountingTurnLock::new(Arc::new(TurnGate::new()));
        let session_un = SessionId::new("session-une").expect("identifiant de session");
        let session_deux = SessionId::new("session-deux").expect("identifiant de session");

        let permis_un = verrou.try_begin(session_un).await.expect("premier permis");
        let permis_deux = verrou.try_begin(session_deux).await.expect("second permis");
        assert!(
            rendu.render().contains("vanyline_app_llm_turns_active 2"),
            "deux tours actifs attendus, rendu : {}",
            rendu.render()
        );

        drop(permis_un);
        drop(permis_deux);
        assert!(
            rendu.render().contains("vanyline_app_llm_turns_active 0"),
            "aucun tour actif attendu après destruction, rendu : {}",
            rendu.render()
        );
    }

    /// Scenario: `actifs_sur_vingt_quatre_heures` — trois utilisateurs connus dont deux vus
    /// depuis 1 h et 30 h : `known` vaut 3 et `active` vaut 1 (fenêtre : 24 dernières heures).
    #[tokio::test]
    async fn actifs_sur_vingt_quatre_heures() {
        let _serialize = VERROU_RENDU.lock().await;
        let db = real_db().await;
        for sujet in ["alice", "bob", "carole"] {
            miryad_core::users::resolve_user(&db, sujet, None)
                .await
                .expect("utilisateur connu créé");
        }
        let maintenant = Utc::now();
        let il_y_a_une_heure = maintenant
            .checked_sub_signed(TimeDelta::try_hours(1).expect("une heure"))
            .expect("instant valide");
        let il_y_a_trente_heures = maintenant
            .checked_sub_signed(TimeDelta::try_hours(30).expect("trente heures"))
            .expect("instant valide");
        vue(&db, "alice", il_y_a_une_heure).await; // active (< 24 h)
        vue(&db, "bob", il_y_a_trente_heures).await; // inactive (30 h > 24 h)
        // carole : jamais vue — connue, pas active.

        let addr = port_libre();
        let serveur = tokio::spawn(serve_metrics(addr, handle_de_test(), db.clone(), None));
        let (statut, corps) = get(addr, "/metrics").await;
        assert_eq!(statut, 200, "GET /metrics répond");
        assert!(
            corps.contains("vanyline_app_users{state=\"known\"} 3"),
            "known = 3 attendu, corps : {corps}"
        );
        assert!(
            corps.contains("vanyline_app_users{state=\"active\"} 1"),
            "active = 1 attendu, corps : {corps}"
        );
        serveur.abort();
    }

    /// Double d'admin Restate qui ne mène nulle part (connexion refusée) : la série des
    /// runs doit être omise, les autres servies (`Handles`).
    struct RestateInjoignable;

    impl RestateAdmin for RestateInjoignable {
        fn restate_config(&self) -> miryad_core::workflow::WorkflowConfig {
            miryad_core::workflow::WorkflowConfig {
                admin_url: "http://127.0.0.1:1".to_string(),
                ingress_url: "http://127.0.0.1:1".to_string(),
                deployment_url: "http://127.0.0.1:1".to_string(),
            }
        }
    }

    /// Scenario: `restate_injoignable` — un Restate injoignable : `200`, les séries
    /// d'utilisateurs présentes, `vanyline_app_workflow_runs` absente.
    #[tokio::test]
    async fn restate_injoignable() {
        let _serialize = VERROU_RENDU.lock().await;
        let db = real_db().await;
        let utilisateur = miryad_core::users::resolve_user(&db, "alice", None)
            .await
            .expect("utilisateur connu créé");
        run_lance(
            &db,
            utilisateur.id,
            "run-un",
            "inv_un",
            "mon-projet",
            "définition",
        )
        .await;

        let addr = port_libre();
        let runtime = Arc::new(RestateInjoignable) as Arc<dyn RestateAdmin>;
        let serveur = tokio::spawn(serve_metrics(
            addr,
            handle_de_test(),
            db.clone(),
            Some(runtime),
        ));
        let (statut, corps) = get(addr, "/metrics").await;
        assert_eq!(statut, 200, "une source en échec n'empêche pas les autres");
        assert!(
            corps.contains("vanyline_app_users{state=\"known\"} 1"),
            "séries d'utilisateurs présentes : {corps}"
        );
        assert!(
            corps.contains("vanyline_app_users{state=\"active\"}"),
            "série active présente : {corps}"
        );
        assert!(
            !corps.contains("vanyline_app_workflow_runs{"),
            "série des runs omise (la jauge `{{status}}` est visée ; le compteur global \
             `vanyline_app_workflow_runs_finished_total` d'un autre test du même process \
             peut coexister) : {corps}"
        );
        serveur.abort();
    }

    /// Scenario: `aucune_identite_en_label` — des utilisateurs, des runs : aucun subject,
    /// e-mail ni nom d'entité n'apparaît dans le corps (`Must not` : jamais d'identité, de
    /// nom de projet, de sandbox ou de workflow en label).
    #[tokio::test]
    async fn aucune_identite_en_label() {
        let _serialize = VERROU_RENDU.lock().await;
        let db = real_db().await;
        let utilisateur =
            miryad_core::users::resolve_user(&db, "sub-alice", Some("alice@example.com"))
                .await
                .expect("utilisateur avec e-mail créé");
        vue(&db, "sub-alice", Utc::now()).await;
        run_lance(
            &db,
            utilisateur.id,
            "run-id-confidentiel",
            "inv-confidentiel",
            "projet-confidentiel",
            "workflow-confidentiel",
        )
        .await;

        let addr = port_libre();
        let serveur = tokio::spawn(serve_metrics(addr, handle_de_test(), db.clone(), None));
        let (statut, corps) = get(addr, "/metrics").await;
        assert_eq!(statut, 200, "GET /metrics répond");
        for interdit in [
            "sub-alice",
            "alice@example.com",
            "projet-confidentiel",
            "workflow-confidentiel",
            "run-id-confidentiel",
            "inv-confidentiel",
            "key-run-id-confidentiel",
        ] {
            assert!(
                !corps.contains(interdit),
                "{interdit} ne doit apparaître nulle part dans le corps : {corps}"
            );
        }
        serveur.abort();
    }

    /// `Exposes` — [`RunMetricsConsumer`] compte les fins de run par `outcome` et solde la
    /// ligne (`Done`) ; un événement d'un autre type n'est pas compté. Pas de `Scenario`
    /// dédié : contrat dérivé de `Exposes` et du `[?]` des `Tasks` (un rejeu compte double,
    /// accepté pour une métrique).
    #[tokio::test]
    async fn consommateur_compte_les_fins_de_run() {
        let _serialize = VERROU_RENDU.lock().await;
        let rendu = handle_de_test();
        let db = real_db().await;
        let consommateur = RunMetricsConsumer::new();
        assert_eq!(consommateur.name(), "metrics");

        let succes = evenement(
            RUN_FINISHED_KIND,
            serde_json::json!({"run_key": "k", "workflow": "demo", "outcome": "succeeded", "trigger": "alice"}),
        );
        consommateur
            .handle(&db, &succes)
            .await
            .expect("ligne soldée");
        assert!(
            rendu
                .render()
                .contains("vanyline_app_workflow_runs_finished_total{outcome=\"succeeded\"} 1"),
            "succès compté, rendu : {}",
            rendu.render()
        );

        let echec = evenement(
            RUN_FINISHED_KIND,
            serde_json::json!({"run_key": "k2", "workflow": "demo", "outcome": "failed", "trigger": "alice"}),
        );
        consommateur
            .handle(&db, &echec)
            .await
            .expect("ligne soldée");
        assert!(
            rendu
                .render()
                .contains("vanyline_app_workflow_runs_finished_total{outcome=\"failed\"} 1"),
            "échec compté, rendu : {}",
            rendu.render()
        );

        let autre_type = evenement("feeds.entry.created", serde_json::json!({}));
        consommateur
            .handle(&db, &autre_type)
            .await
            .expect("ligne soldée");
        assert!(
            rendu
                .render()
                .contains("vanyline_app_workflow_runs_finished_total{outcome=\"succeeded\"} 1"),
            "un événement d'un autre type n'est pas compté, rendu : {}",
            rendu.render()
        );
    }

    /// Scenario: `anciens_evenements_ignores` — des événements de fin de run ANTÉRIEURS au
    /// démarrage du consommateur, remis au nouveau consommateur (rejeu après redémarrage) :
    /// ils sont soldés (`Delivery::Done`) SANS incrémenter le compteur ; un événement courant
    /// est compté. Recorder local à ce fil : le compteur est un état GLOBAL du recorder.
    #[tokio::test]
    async fn anciens_evenements_ignores() {
        let recorder = PrometheusBuilder::new().build_recorder();
        let rendu = recorder.handle();
        let _local = metrics::set_default_local_recorder(&recorder);
        let db = real_db().await;
        let consommateur = RunMetricsConsumer::new();

        // Événement antérieur au démarrage du consommateur (remis au redémarrage).
        let ancien = Event {
            id: 1,
            kind: RUN_FINISHED_KIND.to_string(),
            scope: "workflow/demo/succeeded".to_string(),
            payload: serde_json::json!({
                "run_key": "k-ancien",
                "workflow": "demo",
                "outcome": "succeeded",
                "trigger": "alice",
            }),
            created_at: Utc::now()
                .checked_sub_signed(TimeDelta::try_hours(1).expect("une heure"))
                .expect("instant valide"),
            dedup_key: None,
        };
        let solde = consommateur
            .handle(&db, &ancien)
            .await
            .expect("l'événement ancien est soldé");
        assert_eq!(
            solde,
            miryad_core::events::Delivery::Done,
            "l'événement ancien est soldé"
        );
        assert!(
            !rendu
                .render()
                .contains("vanyline_app_workflow_runs_finished_total"),
            "l'événement ancien n'incrémente pas le compteur, rendu : {}",
            rendu.render()
        );

        // Événement courant (postérieur au démarrage du consommateur) : compté.
        let courant = evenement(
            RUN_FINISHED_KIND,
            serde_json::json!({"run_key": "k-courant", "workflow": "demo", "outcome": "succeeded", "trigger": "alice"}),
        );
        consommateur
            .handle(&db, &courant)
            .await
            .expect("l'événement courant est soldé");
        assert!(
            rendu
                .render()
                .contains("vanyline_app_workflow_runs_finished_total{outcome=\"succeeded\"} 1"),
            "l'événement courant est compté, rendu : {}",
            rendu.render()
        );
    }

    /// Scenario: `les_tours_montes_sont_comptes` — le verrou de tour MONTÉ par le
    /// `SessionManager` de l'app (`sessions/mod.rs`, `deps_du_session_manager`) : un permis
    /// pris à travers lui fait monter la jauge, sa destruction la fait redescendre.
    /// Recorder local à ce fil : la jauge est un état GLOBAL du recorder.
    #[tokio::test]
    async fn les_tours_montes_sont_comptes() {
        let recorder = PrometheusBuilder::new().build_recorder();
        let rendu = recorder.handle();
        let _local = metrics::set_default_local_recorder(&recorder);
        let db = real_db().await;
        let deps = crate::sessions::deps_du_session_manager(None, db, None, None)
            .expect("les dépendances du SessionManager se montent");
        let verrou = deps
            .turn_lock
            .expect("le montage porte un verrou de tour compté");
        let session = SessionId::new("session-montee").expect("identifiant de session");

        let permis = verrou
            .try_begin(session)
            .await
            .expect("permis pris à travers le verrou monté");
        assert!(
            rendu.render().contains("vanyline_app_llm_turns_active 1"),
            "la jauge monte à l'obtention du permis, rendu : {}",
            rendu.render()
        );
        drop(permis);
        assert!(
            rendu.render().contains("vanyline_app_llm_turns_active 0"),
            "la jauge redescend à la destruction du permis, rendu : {}",
            rendu.render()
        );
    }

    /// Scenario: `consommateur_enregistre` — la configuration d'événements de l'app
    /// (`notifications::configurer_notifications`) construite : ses consommateurs comptent
    /// `metrics` EN PLUS de celui des notifications. Les consommateurs d'une
    /// `EventsConfig` ne sont pas inspectables depuis l'app (accesseur `pub(crate)` de la
    /// crate) : le Scenario est vérifié par REMISE — le test se relance lui-même dans un
    /// processus dédié (la cellule d'événements se pose UNE fois par processus, même pattern
    /// que `notifications::tests::configuration_unique`).
    #[test]
    fn consommateur_enregistre() {
        const MARQUEUR: &str = "VNL_METRICS_CONSOMMATEUR_ENREGISTRE";
        if std::env::var_os(MARQUEUR).is_some() {
            // Processus dédié : cellules neuves, corps entier.
            let runtime = tokio::runtime::Runtime::new().expect("runtime de test créé");
            runtime.block_on(corps_consommateur_enregistre());
            return;
        }
        let binaire = std::env::current_exe().expect("le binaire de test se nomme");
        let statut = std::process::Command::new(binaire)
            .args(["metrics::tests::consommateur_enregistre", "--exact"])
            .env(MARQUEUR, "1")
            .status()
            .expect("le processus dédié se lance");
        assert!(
            statut.success(),
            "le Scenario passe dans le processus dédié (code {statut})"
        );
    }

    /// Corps du Scenario `consommateur_enregistre` dans le processus dédié : configuration
    /// posée UNE fois, un événement `workflow.run.finished` remis par `dispatch_once` — le
    /// compteur `metrics` incrémenté ET une ligne de remise pour le consommateur
    /// `notifications` (les deux consommateurs sont enregistrés).
    ///
    /// Contrainte sqlite : la pool est à connexion UNIQUE (imposée par sea-orm sans option)
    /// et la transaction de remise la retient tout son cycle — le handle du consommateur de
    /// notifications (qui lit la DB) expire donc à l'`acquire_timeout` COURT de la base de
    /// test plutôt qu'après 30 s par défaut. L'assertion sur ce consommateur porte sur la
    /// PRÉSENCE de sa ligne de remise (le dispatcher n'en écrit que pour un consommateur
    /// configuré), jamais sur son état : sur sqlite elle est `pending` (handle en échec),
    /// sur PostgreSQL elle serait `delivered`.
    async fn corps_consommateur_enregistre() {
        use miryad_core::events::entity::{
            ActiveModel as EvenementActif, Entity as EvenementEntite,
        };
        use sea_orm::{ActiveValue, ConnectionTrait, EntityTrait, Statement};
        let db = db_dispatch().await;
        let alice = miryad_core::users::resolve_user(&db, "alice", None)
            .await
            .expect("compte d'alice créé");
        let rendu = init_metrics().expect("recorder installé");
        crate::notifications::configurer_notifications(db.clone())
            .expect("la configuration d'événements se pose");

        // Événement du run terminé — même forme que l'émetteur de la crate.
        EvenementEntite::insert(EvenementActif {
            id: ActiveValue::NotSet,
            kind: ActiveValue::Set(RUN_FINISHED_KIND.to_string()),
            scope: ActiveValue::Set("workflow/demo/succeeded".to_string()),
            payload: ActiveValue::Set(serde_json::json!({
                "run_key": "k-consommateur",
                "workflow": "demo",
                "outcome": "succeeded",
                "trigger": "alice",
            })),
            created_at: ActiveValue::Set(Utc::now()),
            dedup_key: ActiveValue::Set(Some("run-finished:k-consommateur".to_string())),
        })
        .exec(&db)
        .await
        .expect("l'événement s'insère");

        let rapport = miryad_core::events::dispatch_once(&db)
            .await
            .expect("la remise réussit");
        assert!(rapport.delivered >= 1, "au moins une remise : {rapport:?}");

        // Le consommateur `metrics` est enregistré : il a compté la remise.
        assert!(
            rendu
                .render()
                .contains("vanyline_app_workflow_runs_finished_total{outcome=\"succeeded\"} 1"),
            "le consommateur metrics est enregistré et compte : {}",
            rendu.render()
        );

        // Le consommateur des notifications est TOUJOURS enregistré : sa ligne de remise
        // existe dans `miryad_event_deliveries` — le dispatcher n'écrit une ligne que pour
        // un consommateur de la configuration (état quelconque, cf. doc ci-dessus).
        let lignes = db
            .query_all_raw(Statement::from_string(
                db.get_database_backend(),
                "SELECT consumer FROM miryad_event_deliveries".to_string(),
            ))
            .await
            .expect("les lignes de remise sont lisibles");
        let consommateurs: Vec<String> = lignes
            .iter()
            .map(|ligne| {
                ligne
                    .try_get::<String>("", "consumer")
                    .expect("consumer chaîne")
            })
            .collect();
        assert!(
            consommateurs.contains(&"notifications".to_string()),
            "le consommateur des notifications est enregistré : {consommateurs:?}"
        );
        // `alice` est l'audience de l'événement (`trigger`) : son compte résolu documente
        // le Scenario ; les assertions ci-dessus ne dépendent pas d'une notification posée.
        let _ = alice;
    }

    /// Base sqlite du Scenario `consommateur_enregistre` : mêmes migrations que `real_db`,
    /// pool à `acquire_timeout` COURT (500 ms) — la transaction de remise retient la
    /// connexion unique de la pool, le handle du consommateur de notifications expire vite
    /// (cf. doc de [`corps_consommateur_enregistre`]).
    async fn db_dispatch() -> DatabaseConnection {
        use sea_orm_migration::MigratorTrait;
        let mut options = sea_orm::ConnectOptions::new("sqlite::memory:");
        options.acquire_timeout(std::time::Duration::from_millis(500));
        let db = sea_orm::Database::connect(options)
            .await
            .expect("sqlite en mémoire se connecte");
        miryad_core::migration::Migrator::up(&db, None)
            .await
            .expect("migrations miryad-core appliquées");
        crate::migration::Migrator::up(&db, None)
            .await
            .expect("migrations app appliquées");
        db
    }

    /// Faux admin Restate qui COMPTE les requêtes reçues (`port_lu_avant_de_calculer`) :
    /// chaque `POST /query` rend des lignes vides et incrémente le compteur partagé.
    async fn spawn_restate_compteur(compteur: Arc<AtomicUsize>) -> String {
        let app = axum::Router::new().route(
            "/query",
            axum::routing::post(move || {
                let compteur = Arc::clone(&compteur);
                async move {
                    compteur.fetch_add(1, Ordering::SeqCst);
                    (
                        axum::http::StatusCode::OK,
                        [(axum::http::header::CONTENT_TYPE, "application/json")],
                        r#"{"rows":[]}"#,
                    )
                }
            }),
        );
        let ecoute = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("port du faux Restate");
        let addr = ecoute.local_addr().expect("adresse du faux Restate");
        tokio::spawn(async move {
            let _ = axum::serve(ecoute, app).await;
        });
        format!("http://{addr}")
    }

    /// Scenario: `port_lu_avant_de_calculer` — une requête sur une AUTRE route que
    /// `/metrics`, ou une connexion muette : AUCUNE requête à la base ni à Restate (les
    /// jauges calculées ne sont pas posées — aucune série au recorder — et le faux Restate
    /// ne reçoit rien) ; la connexion muette est fermée après 5 s.
    #[tokio::test]
    async fn port_lu_avant_de_calculer() {
        use tokio::io::AsyncReadExt;
        let recorder = PrometheusBuilder::new().build_recorder();
        let rendu = recorder.handle();
        let _local = metrics::set_default_local_recorder(&recorder);

        let db = real_db().await;
        let utilisateur = miryad_core::users::resolve_user(&db, "alice", None)
            .await
            .expect("utilisateur connu créé");
        // Un run lancé par l'app : si les jauges sont calculées, Restate est interogé.
        run_lance(
            &db,
            utilisateur.id,
            "run-port",
            "inv_port",
            "projet-port",
            "workflow-port",
        )
        .await;

        let compteur = Arc::new(AtomicUsize::new(0));
        let base = spawn_restate_compteur(Arc::clone(&compteur)).await;
        let runtime = Arc::new(RestateFactice { base }) as Arc<dyn RestateAdmin>;
        let addr = port_libre();
        let serveur = tokio::spawn(serve_metrics(
            addr,
            rendu.clone(),
            db.clone(),
            Some(runtime),
        ));

        // Connexion au port (reconnexion : le serveur écoute peut-être encore — même patron
        // que `get`).
        let mut muette = None;
        for _ in 0..50 {
            match tokio::net::TcpStream::connect(addr).await {
                Ok(connectee) => {
                    muette = Some(connectee);
                    break;
                }
                Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
            }
        }
        let mut muette = muette.expect("le serveur metrics écoute sur le port");
        // Connexion MUETTE : rien n'est envoyé — fermée après 5 s, sans requête aux sources.
        let depart = Instant::now();
        let mut brut = Vec::new();
        let fin = tokio::time::timeout(Duration::from_secs(8), muette.read_to_end(&mut brut))
            .await
            .expect("la connexion muette est fermée par le port (5 s), jamais laissée en attente");
        assert!(fin.is_ok(), "la connexion muette se ferme sans données");
        assert!(
            depart.elapsed() >= Duration::from_secs(5),
            "la connexion muette est fermée après 5 s, écoulé : {:?}",
            depart.elapsed()
        );
        assert_eq!(
            compteur.load(Ordering::SeqCst),
            0,
            "connexion muette : aucune requête à Restate"
        );
        assert!(
            !rendu.render().contains("vanyline_app_users"),
            "connexion muette : aucune jauge calculée, rendu : {}",
            rendu.render()
        );

        // Autre route que /metrics : 404, sans requête à la base ni à Restate.
        let (statut, _corps) = get(addr, "/autre").await;
        assert_eq!(statut, 404, "une autre route que /metrics répond 404");
        assert_eq!(
            compteur.load(Ordering::SeqCst),
            0,
            "autre route : aucune requête à Restate"
        );
        assert!(
            !rendu.render().contains("vanyline_app_users"),
            "autre route : aucune requête à la base (jauges non posées), rendu : {}",
            rendu.render()
        );

        // Contrôle positif : GET /metrics calcule bien (base + Restate interogés).
        let (statut, corps) = get(addr, "/metrics").await;
        assert_eq!(statut, 200, "GET /metrics répond");
        assert!(
            corps.contains("vanyline_app_users{state=\"known\"} 1"),
            "GET /metrics calcule les jauges : {corps}"
        );
        assert!(
            compteur.load(Ordering::SeqCst) > 0,
            "GET /metrics interoge Restate"
        );
        serveur.abort();
    }

    /// Scenario: `entetes_bornes` — un client qui envoie `GET /metrics HTTP/1.1` puis se
    /// tait, ou plus de 8 Kio de requête sans ligne complète : la connexion est fermée après
    /// 5 s au plus, ou dès les 8 Kio lus (même borne que `lecture_de_requete_bornee` de
    /// `controller/src/metrics.sdd`), sans réponse émise.
    #[tokio::test]
    async fn entetes_bornes() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let rendu = handle_de_test();
        let db = real_db().await;
        let addr = port_libre();
        let serveur = tokio::spawn(serve_metrics(addr, rendu.clone(), db.clone(), None));

        // Client qui envoie la ligne de requête puis se tait : les en-têtes ne viendront
        // jamais — fermée après 5 s au plus, sans réponse.
        let mut muet = connexion(addr).await;
        muet.write_all(b"GET /metrics HTTP/1.1\r\n")
            .await
            .expect("écriture de la ligne de requête");
        let mut brut = Vec::new();
        let fin = tokio::time::timeout(Duration::from_secs(8), muet.read_to_end(&mut brut))
            .await
            .expect("la connexion muette est fermée par le port (5 s), jamais laissée en attente");
        assert!(fin.is_ok(), "la connexion se ferme sans données");
        assert!(brut.is_empty(), "aucune réponse émise : {brut:?}");

        // Plus de 8 Kio de requête sans ligne complète : fermée dès les 8 Kio lus, sans
        // réponse — la borne de taille, pas le délai de 5 s.
        let mut lourd = connexion(addr).await;
        lourd
            .write_all(&vec![b'x'; 9216])
            .await
            .expect("écriture de 8 Kio de bruit");
        let mut brut = Vec::new();
        let fin = tokio::time::timeout(Duration::from_secs(3), lourd.read_to_end(&mut brut))
            .await
            .expect("la connexion est fermée dès les 8 Kio lus sans ligne complète");
        assert!(fin.is_ok(), "la connexion se ferme sans données");
        assert!(brut.is_empty(), "aucune réponse émise : {brut:?}");
        serveur.abort();
    }

    /// `Raises` — `VNL-APP-MET-001` : le recorder est unique par processus, une seconde
    /// installation est refusée et porte le marqueur. Pas de `Scenario` dédié : dérivé de
    /// `Raises`.
    #[test]
    fn recorder_unique_par_processus() {
        let _rendu = handle_de_test();
        let erreur = init_metrics().expect_err("seconde installation refusée");
        assert!(
            erreur.to_string().contains("VNL-APP-MET-001"),
            "marqueur porté par l'erreur : {erreur}"
        );
    }

    /// Faux admin Restate : `POST /query` rend `{"rows":[…]}` lues dans `lignes` À CHAQUE
    /// requête — le statut d'un run change donc entre deux calculs
    /// (`statut_retombe_a_zero`). Même forme que le faux admin de `./workflow/status.rs`.
    #[derive(Clone)]
    struct RestateFactice {
        base: String,
    }

    impl RestateAdmin for RestateFactice {
        fn restate_config(&self) -> miryad_core::workflow::WorkflowConfig {
            miryad_core::workflow::WorkflowConfig {
                admin_url: self.base.clone(),
                ingress_url: self.base.clone(),
                deployment_url: String::new(),
            }
        }
    }

    /// Ligne `sys_invocation` aux colonnes que lit miryad-core (`running`, ou `completed`
    /// sans échec = `succeeded`).
    fn ligne_invocation(id: &str, status: &str) -> String {
        format!(
            r#"{{"rows":[{{"id":"{id}","status":"{status}","target_service_name":"DagInterpreter","target_handler_name":"run","target_service_key":"k","created_at":"2026-10-10T12:00:00Z","completed_at":null,"retry_count":0,"completion_failure":null}}]}}"#
        )
    }

    /// Faux admin Restate sur un port libre : chaque `POST /query` rend les lignes
    /// courantes de `lignes`.
    async fn spawn_restate_factice(lignes: Arc<std::sync::Mutex<String>>) -> String {
        let app = axum::Router::new().route(
            "/query",
            axum::routing::post(move || {
                let lignes = Arc::clone(&lignes);
                async move {
                    let corps = lignes.lock().expect("verrou des lignes").clone();
                    (
                        axum::http::StatusCode::OK,
                        [(axum::http::header::CONTENT_TYPE, "application/json")],
                        corps,
                    )
                }
            }),
        );
        let ecoute = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("port du faux Restate");
        let addr = ecoute.local_addr().expect("adresse du faux Restate");
        tokio::spawn(async move {
            let _ = axum::serve(ecoute, app).await;
        });
        format!("http://{addr}")
    }

    /// Scenario: `statut_retombe_a_zero` — un run `running` lors d'un premier calcul, puis
    /// `succeeded` lors du suivant : la jauge des runs porte les huit statuts, `running`
    /// retombe à `0` et `succeeded` vaut `1`. Recorder NEUF, local à ce fil : les séries
    /// posées ici ne polluent PAS le recorder global du processus — `restate_injoignable`
    /// exige l'absence de la série des runs quand la source échoue.
    #[tokio::test]
    async fn statut_retombe_a_zero() {
        let recorder = PrometheusBuilder::new().build_recorder();
        let rendu = recorder.handle();
        let _local = metrics::set_default_local_recorder(&recorder);

        let db = real_db().await;
        let utilisateur = miryad_core::users::resolve_user(&db, "alice", None)
            .await
            .expect("utilisateur connu créé");
        run_lance(
            &db,
            utilisateur.id,
            "run-un",
            "inv_un",
            "mon-projet",
            "définition",
        )
        .await;

        let lignes = Arc::new(std::sync::Mutex::new(ligne_invocation("inv_un", "running")));
        let base = spawn_restate_factice(Arc::clone(&lignes)).await;
        let runtime = RestateFactice { base };
        let cache = tokio::sync::Mutex::new(Cache::default());

        // Premier calcul : le run est `running`.
        rafraichir(&db, Some(&runtime), &cache).await;
        assert!(
            rendu
                .render()
                .contains("vanyline_app_workflow_runs{status=\"running\"} 1"),
            "premier calcul, rendu : {}",
            rendu.render()
        );

        // Second calcul : le run a terminé avec succès. Le cache de 30 s est forcé d'expirer
        // — le Scenario recalcule.
        *lignes.lock().expect("verrou des lignes") = ligne_invocation("inv_un", "completed");
        cache.lock().await.runs_essai = None;
        rafraichir(&db, Some(&runtime), &cache).await;
        let corps = rendu.render();
        assert!(
            corps.contains("vanyline_app_workflow_runs{status=\"running\"} 0"),
            "`running` retombe à 0, rendu : {corps}"
        );
        assert!(
            corps.contains("vanyline_app_workflow_runs{status=\"succeeded\"} 1"),
            "`succeeded` vaut 1, rendu : {corps}"
        );
    }

    /// `metrics.sdd` `Handles` — `llm_turns_active` vaut `0` dès le démarrage : la série est
    /// créée à l'installation du recorder, avant tout tour. Recorder NEUF et local à ce fil :
    /// rien n'a encore été compté, la série doit exister à `0`.
    #[test]
    fn jauge_des_tours_a_zero_au_demarrage() {
        let recorder = PrometheusBuilder::new().build_recorder();
        let rendu = recorder.handle();
        metrics::with_local_recorder(&recorder, poser_jauges_de_demarrage);
        assert!(
            rendu.render().contains("vanyline_app_llm_turns_active 0"),
            "la série existe à 0 dès le démarrage, rendu : {}",
            rendu.render()
        );
    }
}
