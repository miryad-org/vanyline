//! État de santé du code du pod sandbox, TOUJOURS disponible (spec :
//! `./health.sdd`).
//!
//! Ce fichier porte le cycle de vie de l'état — démarrage (premier calcul dès
//! que le worktree existe), déclencheurs (`notify_modified`), délai de calme
//! (debounce `health_cooldown_secs`), empreinte du worktree (HEAD + `git diff
//! HEAD` + non suivis), sondage périodique (`health_poll_secs`), un-seul-calcul
//! (jamais deux calculs concurrents, jamais d'annulation), refresh forcé et
//! base sticky — initialisée depuis `config.health_base_ref` (branche par
//! défaut du Project fournie par le controller, task sandbox.sdd) quand elle
//! est non vide, puis écrasée par `POST /code-health/refresh {"base": …}` —
//! et ses deux routes HTTP (`GET /code-health`,
//! `POST /code-health/refresh`), montées par `./lib.rs` sur le routeur protégé
//! par le jeton de l'Owner.
//!
//! Aucune logique de vérification ici : presets, parsing, code neuf et sorties
//! bornées viennent de `vanyline_health::runner` (les presets des langages
//! détectés sont ceux du crate ; `check_timeout`/`tail_bytes`/`max_parallel`
//! sont les valeurs usuelles contractées par `./health.sdd` `Handles`).
//!
//! Outil MCP `code_health` : déclaration et dispatch dans `./tools_impl.rs`
//! (branchés par `./mcp.rs`, lecture pure du snapshot — jamais de refresh).
//! Le câblage de `notify_modified` est fait dans les dispatchs d'écriture
//! `./tools_impl.rs`, les ops d'écriture `./ws/fs.rs` et les handlers git
//! (`checkout`, `merge`, `merge/abort`, succès seulement). Les diagnostics
//! LSP sont collectés AVANT les commandes et transmis au runner comme
//! `preliminary_issues` (lot H3a) : le collecteur est une fermeture
//! `PreliminarySource` injectée — `with_lsp` branche la collecte réelle
//! `lsp_preliminary_source` (surface `LspManager::all_cached_diagnostics`
//! de `./lsp.rs`), tandis que `new` et `with_timing` gardent un collecteur
//! vide `empty_preliminary` (les constructeurs existants des `AppState`
//! de test gardent leur sens).
//!
//! À la fin de chaque calcul, la famille `vanyline_sandbox_health_*` est
//! émise (tâche 0.2.0, `dsd/workspaces/observability.md#FR-5`) : nombre de
//! calculs par statut, durée, diagnostics du dernier rapport par gravité et
//! couverture par langage — aucun chemin ni message en label.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::Hasher as _;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::process::Command as TokioCommand;
use tokio::sync::{Mutex as AsyncMutex, mpsc};
use vanyline_health::checks::Check;
use vanyline_health::report::{CheckStatus, CoverageTotals, HealthReport, Issue, Severity};
use vanyline_health::runner::{
    DEFAULT_OUTPUT_CAP_BYTES, DEFAULT_TAIL_BYTES, RunOptions, run_checks,
};

use crate::AppState;
use crate::LspManager;
use crate::config::Config;
use crate::maint::languages_from_paths;
use crate::venv::venv_overlay;

/// Délai maximal d'une commande de vérification pendant un calcul de la
/// sandbox (outillage de compilation complet : 10 min, valeur figée — la
/// dérive de toolchain se voit par la vérification `errored`, pas par un
/// calcul infini qui affamerait le cycle).
const CHECK_TIMEOUT: Duration = Duration::from_secs(600);

/// Plafond de vérifications simultanées d'un calcul (défaut usuel du runner).
const MAX_PARALLEL: usize = 2;

/// Niveau de priorité des commandes (`nice -n 10`, décision 2026-10-04).
const NICENESS: i32 = 10;

/// Taille maximale d'un fichier non suivi dont le contenu est condensé dans
/// l'empreinte (`health.sdd`, Must « Empreinte et fichiers non suivis »).
const UNTRACKED_CONTENT_LIMIT: u64 = 1024 * 1024;

/// Source des vérifications pour une sélection de langages. La production
/// passe `vanyline_health::checks::checks_for_languages` ; les tests
/// d'intégration injectent des presets factices (`/bin/echo`) sans toolchain.
pub type CheckSource = Arc<dyn Fn(&[String]) -> Vec<Check> + Send + Sync>;

/// Collecteur des diagnostics LSP déjà connus du pod, convertis en
/// [`Issue`] préliminaires (spec : `./health.sdd`, `Handles` — « les
/// diagnostics déjà connus des serveurs LSP du pod sont collectés AVANT les
/// commandes et transmis comme `preliminary_issues` », lot H3a). Fermure
/// synchrone sans `await` (jamais de verrou tenue à travers un point de
/// suspension), injectée comme [`CheckSource`] pour rester testable sans
/// serveur LSP réel. La production branche
/// [`lsp_preliminary_source`] (constructeur [`CodeHealth::with_lsp`]) ;
/// les tests et les constructeurs historiques gardent
/// [`empty_preliminary`] (comportement « cache vide » inchangé).
pub type PreliminarySource = Arc<dyn Fn() -> Vec<Issue> + Send + Sync>;

/// Phase de la machine d'état (spec : `./health.sdd`, `@HealthState`.phase).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    /// Un calcul est en cours ; `report` est le dernier terminé, `None` pendant
    /// le tout premier.
    Computing,
    /// Aucune modification depuis le dernier calcul terminé.
    Fresh,
    /// Modifications survenues depuis ; nouveau calcul planifié ou en cours.
    Stale,
}

/// État observable de la santé du code, rendu par `GET /code-health`
/// (spec : `./health.sdd`, `@HealthState`). Le `@HealthReport` est rendu tel que
/// produit par le crate, sans réinterprétation.
#[derive(Debug, Clone, Serialize)]
pub struct HealthState {
    /// Phase courante.
    pub phase: Phase,
    /// Dernier rapport terminé, `None` pendant le tout premier calcul.
    pub report: Option<HealthReport>,
    /// Millisecondes unix de la publication du dernier rapport.
    pub computed_at: Option<u64>,
    /// Millisecondes unix du passage à `stale` (aucune horodatage répété tant
    /// que l'état reste stale).
    pub stale_since: Option<u64>,
    /// Base sticky des recalculs (vue « code neuf »), `None` si inconnue.
    pub base: Option<String>,
    /// Résumé dérivé de `report` au moment du snapshot, `None` exactement quand
    /// `report` est `None` (spec : `@HealthSummary`).
    pub summary: Option<HealthSummary>,
}

/// Résumé du rapport (spec : `./health.sdd`, `@HealthSummary`) : dérivé de
/// `report` au `snapshot()`, jamais calculé par un consommateur.
#[derive(Debug, Clone, Serialize)]
pub struct HealthSummary {
    /// Statut global (`report.status()`).
    pub status: CheckStatus,
    /// Couverture totale en pourcentage ; `None` quand `coverage` est absente.
    pub coverage_percent: Option<f64>,
    /// Couverture par fichier, triée par pourcentage croissant puis par chemin.
    pub files: Vec<HealthFileSummary>,
}

/// Couverture d'un fichier dans le résumé (élément de [`HealthSummary::files`]).
#[derive(Debug, Clone, Serialize)]
pub struct HealthFileSummary {
    /// Chemin relatif à la racine du dépôt.
    pub path: String,
    /// Pourcentage de lignes couvertes (`100.0` si rien à couvrir).
    pub percent: f64,
}

/// Dérive le résumé d'un rapport (spec : `./health.sdd`, `@HealthSummary`).
/// Pourcentages via [`CoverageTotals::percent`] (formule unique du crate) ;
/// `files` triés par pourcentage croissant puis par chemin.
fn summarize(report: &HealthReport) -> HealthSummary {
    let (coverage_percent, files) = match &report.coverage {
        None => (None, Vec::new()),
        Some(coverage) => {
            let mut files: Vec<HealthFileSummary> = coverage
                .files
                .iter()
                .map(|file| HealthFileSummary {
                    path: file.path.clone(),
                    percent: CoverageTotals {
                        lines_found: file.lines_found,
                        lines_hit: file.lines_hit,
                    }
                    .percent(),
                })
                .collect();
            files.sort_by(|a, b| {
                a.percent
                    .total_cmp(&b.percent)
                    .then_with(|| a.path.cmp(&b.path))
            });
            (Some(coverage.totals().percent()), files)
        }
    };
    HealthSummary {
        status: report.status(),
        coverage_percent,
        files,
    }
}

/// Erreurs du handle `@CodeHealth` (spec : `./health.sdd`, `@HealthError`).
#[derive(Debug, thiserror::Error)]
pub enum HealthError {
    /// Référence git de base invalide — refusée par la garde syntaxique (vide,
    /// drapeau, espace, NUL, retour ligne : jamais interpolée dans un shell) ou
    /// par `git rev-parse --verify`. Identifiant unique `VNL-SBX-CH-001`.
    #[error("VNL-SBX-CH-001: invalid git base ref: {value}")]
    InvalidRef {
        /// Valeur refusée.
        value: String,
    },
    /// `git rev-parse` non lançable : la base n'a pas pu être vérifiée.
    /// Identifiant unique `VNL-SBX-CH-002`.
    #[error("VNL-SBX-CH-002: cannot validate base ref: {reason}")]
    RefCheckUnavailable {
        /// Motif (erreur de spawn du binaire git).
        reason: String,
    },
}

/// Déclencheurs internes de la tâche de fond.
#[derive(Debug, Clone)]
enum Event {
    /// Modification notifiée (délai de calme puis calcul si l'empreinte bouge).
    Modified,
    /// Refresh forcé : recalcul immédiat, empreinte ignorée.
    Refresh,
}

/// Ce qui réveille la boucle au repos : un événement ou le tick de sondage.
enum Trigger {
    Event(Event),
    Poll,
}

/// Instantané brut du worktree utilisé pour comparer les signatures avant et
/// après un calcul. Les noms sont des `PathBuf` : `git ls-files -z` ne les cite
/// pas et ne les rogne pas.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Fingerprint {
    head: String,
    diff: String,
    untracked: Vec<UntrackedFingerprint>,
}

/// Signature d'un fichier non suivi, associée à son nom exact.
#[derive(Debug, Clone, PartialEq, Eq)]
struct UntrackedFingerprint {
    name: PathBuf,
    signature: String,
}

impl Fingerprint {
    /// Rend l'empreinte comparable. Pour les sorties du calcul, seul le nom est
    /// présent ; les autres fichiers conservent leur signature de contenu.
    fn render(&self, outputs: &BTreeSet<PathBuf>) -> String {
        let names = self
            .untracked
            .iter()
            .map(|entry| entry.name.to_string_lossy())
            .collect::<Vec<_>>()
            .join("\n");
        let contents = self
            .untracked
            .iter()
            .map(|entry| {
                let name = entry.name.to_string_lossy();
                if outputs.contains(&entry.name) {
                    format!("{name}\x1fname")
                } else {
                    format!("{name}\x1f{}", entry.signature)
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        format!(
            "head\x1f{}\x1fdiff\x1f{}\x1funtracked\x1f{names}\x1funtracked_content\x1f{contents}",
            self.head, self.diff
        )
    }
}

/// Champs de l'état mutable (lock std, jamais tenue à travers un `await`).
#[derive(Debug)]
struct Fields {
    phase: Phase,
    report: Option<HealthReport>,
    computed_at: Option<u64>,
    stale_since: Option<u64>,
    /// Base sticky des recalculs, amorcée par `config.health_base_ref`
    /// (branche par défaut du Project fournie par le controller) si non vide.
    base: Option<String>,
    /// Sélection de langages fournie à `/refresh` (`None` = détection).
    languages_override: Option<Vec<String>>,
    /// Référence masquée du dernier calcul TERMINÉ : `HEAD` et le diff suivi
    /// du DÉBUT, les non-suivis de la FIN ; les sorties n'y portent que leur nom.
    last_fingerprint: Option<String>,
    /// Fichiers non suivis identifiés comme sorties du dernier calcul. Leur
    /// contenu est ignoré dans `fingerprint()` jusqu'au calcul suivant.
    output_files: BTreeSet<PathBuf>,
    /// Un calcul est en cours.
    computing: bool,
    /// Une modification est survenue pendant le calcul en cours (le résultat
    /// sera publié puis un nouveau cycle suivra ; jamais d'annulation).
    dirty: bool,
    /// Au moins un cycle de calcul a été tenté (le premier calcul du démarrage
    /// n'a pas à repasser par le délai de calme).
    attempted: bool,
    /// Langages dont la série `vanyline_sandbox_health_coverage_ratio` a été
    /// émise par le dernier calcul PUBLIÉ (Scenario `couverture_disparue`) :
    /// une série publiée ne se retire pas du recorder — un langage qui n'est
    /// plus mesuré passe à `NaN` (lu comme une absence de mesure), jamais
    /// l'ancien ratio.
    coverage_languages: std::collections::BTreeSet<&'static str>,
}

/// Cœur partagé de `Arc<CodeHealth>` : poignées immuables + état mutable +
/// channel des déclencheurs.
struct Inner {
    config: Arc<Config>,
    source: CheckSource,
    /// Collecteur des diagnostics LSP préliminaires (spec : `Handles`, lot
    /// H3a) — appelé AVANT `run_checks` à chaque calcul.
    preliminary: PreliminarySource,
    /// Délai de calme (`health_cooldown_secs`) — `ZERO` = recalcul immédiat.
    cooldown: Duration,
    /// Période de sondage (`health_poll_secs`) — `ZERO` = sondage désactivé.
    poll: Duration,
    tx: mpsc::UnboundedSender<Event>,
    rx: AsyncMutex<mpsc::UnboundedReceiver<Event>>,
    fields: std::sync::Mutex<Fields>,
    /// Compteur des répertoires d'out (`<tmp>/vanyline-health/<n>`).
    out_seq: AtomicU64,
    /// La tâche de fond n'est lancée qu'une fois par `CodeHealth` (plusieurs
    /// `build_app` sur le même état partagé, décision SOLDÉ health.sdd).
    spawned: AtomicBool,
}

/// État partagé de la santé du code du pod (spec : `./health.sdd`, `@CodeHealth`).
/// `Clone` = poignée bon marché sur le MÊME état (derrière `Arc`), jamais une
/// seconde machine d'état.
#[derive(Clone)]
pub struct CodeHealth {
    inner: Arc<Inner>,
}

impl CodeHealth {
    /// Poignée de production historique : source = presets réels du crate,
    /// délais pris dans `config` (`health_cooldown_secs`, `health_poll_secs`),
    /// et collecteur de diagnostics LSP VIDE — n'ayant pas d'`LspManager`, ce
    /// constructeur ne peut pas brancher la collecte réelle ; le constructeur
    /// de production qui la branche est [`CodeHealth::with_lsp`] (utilisé par
    /// `./main.rs`).
    #[must_use]
    pub fn new(config: Arc<Config>) -> Arc<Self> {
        let cooldown = Duration::from_secs(config.health_cooldown_secs);
        let poll = Duration::from_secs(config.health_poll_secs);
        Self::with_timing(
            config,
            Arc::new(vanyline_health::checks::checks_for_languages),
            cooldown,
            poll,
            empty_preliminary(),
        )
    }

    /// Poignée de production complète (lot H3a) : comme [`CodeHealth::new`]
    /// (presets réels, délais de `config`) PLUS la collecte réelle des
    /// diagnostics LSP du pod ([`lsp_preliminary_source`] sur `lsp`), versés
    /// au runner comme `preliminary_issues` avant le lancement des commandes
    /// (spec : `./health.sdd`, `Handles`).
    #[must_use]
    pub fn with_lsp(config: Arc<Config>, lsp: Arc<LspManager>) -> Arc<Self> {
        let cooldown = Duration::from_secs(config.health_cooldown_secs);
        let poll = Duration::from_secs(config.health_poll_secs);
        let preliminary = lsp_preliminary_source(Arc::clone(&config), lsp);
        Self::with_timing(
            config,
            Arc::new(vanyline_health::checks::checks_for_languages),
            cooldown,
            poll,
            preliminary,
        )
    }

    /// Constructeur explicite : horloges, source de vérifications et
    /// collecteur préliminaire injectés (les tests d'intégration y branchent
    /// des presets factices et des délais réduits — l'horloge simulée de
    /// tokio est incompatible avec les faux subprocesses du runner, cf.
    /// `../tests/health.rs` ; le collecteur réel se branche via
    /// [`lsp_preliminary_source`]).
    #[must_use]
    pub fn with_timing(
        config: Arc<Config>,
        source: CheckSource,
        cooldown: Duration,
        poll: Duration,
        preliminary: PreliminarySource,
    ) -> Arc<Self> {
        let (tx, rx) = mpsc::unbounded_channel();
        // Base initiale de la vue « code neuf » (spec `Handles`, task
        // sandbox.sdd) : la branche par défaut du Project fournie par le
        // controller (`config.health_base_ref`) agit comme une base sticky
        // posée avant le premier calcul ; vide = absente (même règle de
        // vacuité que le controller). Elle n'est PAS validée ici : une base
        // qui ne résout pas n'est pas fatale (le runner rend le check
        // `new-code` `errored`, Scenario `echec_du_diff` de runner.sdd).
        let initial_base = config
            .health_base_ref
            .as_deref()
            .filter(|base| !base.is_empty())
            .map(str::to_string);
        Arc::new(Self {
            inner: Arc::new(Inner {
                config,
                source,
                preliminary,
                cooldown,
                poll,
                tx,
                rx: AsyncMutex::new(rx),
                fields: std::sync::Mutex::new(Fields {
                    // L'état naît « computing » : la sandbox prépare
                    // l'information au démarrage (spec `Purpose`).
                    phase: Phase::Computing,
                    report: None,
                    computed_at: None,
                    stale_since: None,
                    base: initial_base,
                    languages_override: None,
                    last_fingerprint: None,
                    output_files: BTreeSet::new(),
                    computing: false,
                    dirty: false,
                    attempted: false,
                    coverage_languages: std::collections::BTreeSet::new(),
                }),
                out_seq: AtomicU64::new(0),
                spawned: AtomicBool::new(false),
            }),
        })
    }

    /// Notifie une modification du worktree (spec : `Handles`, déclencheurs) :
    /// la phase passe à `stale` (horodatée une seule fois), le minuteur du délai
    /// de calme est (re)armé par l'émission. Appelable hors async (sync).
    pub fn notify_modified(&self) {
        {
            let mut f = self.fields();
            if f.computing {
                // Pas d'annulation : le calcul en cours ira au bout, le
                // résultat sera marqué « modifié pendant » et un cycle suivra.
                f.dirty = true;
            }
            if f.phase != Phase::Stale {
                f.phase = Phase::Stale;
                f.stale_since = Some(now_millis());
            }
        }
        if self.inner.tx.send(Event::Modified).is_err() {
            tracing::warn!(
                "VNL-SBX-CH-004: health background task gone, modification not scheduled"
            );
        }
    }

    /// Snapshot instantané de l'état, sans jamais attendre la fin d'un calcul
    /// (spec : `Must`).
    #[must_use]
    pub fn snapshot(&self) -> HealthState {
        let f = self.fields();
        HealthState {
            phase: f.phase,
            report: f.report.clone(),
            computed_at: f.computed_at,
            stale_since: f.stale_since,
            base: f.base.clone(),
            summary: f.report.as_ref().map(summarize),
        }
    }

    /// Recalcul forcé (spec : `@CodeHealth::refresh`). `base` est un double
    /// `Option` (décidé 2026-10-14) : `None` (champ absent) laisse la base
    /// sticky inchangée ; `Some(None)` (`"base": null`) l'EFFACE (jamais
    /// refusé) ; `Some(Some(candidate))` est VALIDÉE (garde syntaxique puis
    /// `git rev-parse --verify`, jamais interpolée dans un shell) AVANT d'être
    /// posée comme sticky. `languages` remplace la détection pour les
    /// recalculs suivants. L'événement est planifié derrière un calcul
    /// éventuellement en cours (jamais deux à la fois).
    ///
    /// # Errors
    ///
    /// [`HealthError::InvalidRef`] si `base` est invalide (rien n'est modifié
    /// dans ce cas) ; [`HealthError::RefCheckUnavailable`] si `git` n'est pas
    /// lançable pour la vérifier.
    pub async fn refresh(
        &self,
        // health.sdd `Exposes` (décidé 2026-10-14) : le double `Option` EST le
        // contrat — absent = inchangé, `Some(None)` = effacement, `Some(Some)` = pose.
        #[allow(clippy::option_option)] base: Option<Option<String>>,
        languages: Option<Vec<String>>,
    ) -> Result<(), HealthError> {
        if let Some(Some(candidate)) = &base {
            self.validate_base(candidate).await?;
        }
        {
            let mut f = self.fields();
            if let Some(base) = base {
                f.base = base;
            }
            if languages.is_some() {
                f.languages_override = languages;
            }
        }
        if self.inner.tx.send(Event::Refresh).is_err() {
            tracing::warn!("VNL-SBX-CH-004: health background task gone, refresh not scheduled");
        }
        Ok(())
    }

    /// Lance la tâche de fond (premier calcul dès que le worktree existe, puis
    /// boucle événements + sondage). Idempotent : seul le premier appel spawn ;
    /// sans runtime tokio, ne spawn rien et le signale (les `build_app` de test
    /// hors runtime ne crashent pas).
    pub fn spawn_background(&self) {
        if self.inner.spawned.swap(true, Ordering::SeqCst) {
            return;
        }
        if tokio::runtime::Handle::try_current().is_err() {
            self.inner.spawned.store(false, Ordering::SeqCst);
            tracing::warn!("VNL-SBX-CH-005: no tokio runtime, health background task not started");
            return;
        }
        let me = self.clone();
        tokio::spawn(async move {
            me.run_background().await;
        });
    }

    // ── interne ──────────────────────────────────────────────────────────────

    /// Lock des champs : mutex empoisonné = sections qui ne font qu'affecter
    /// des champs → intérieur récupéré, jamais de propagation (règle du crate).
    fn fields(&self) -> std::sync::MutexGuard<'_, Fields> {
        self.inner
            .fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Racine d'exécution = `config.sandbox_root` (le worktree).
    fn root(&self) -> &Path {
        &self.inner.config.sandbox_root
    }

    /// Boucle de fond : premier calcul si le worktree existe déjà, puis
    /// alternance attente (événements + tick de sondage) / cycle.
    async fn run_background(self) {
        let mut interval = if self.inner.poll.is_zero() {
            None
        } else {
            let mut iv = tokio::time::interval(self.inner.poll);
            iv.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            // Le premier tick d'un `interval` est immédiat : on le consomme
            // pour que le sondage ne se déclenche qu'après une période pleine.
            iv.tick().await;
            Some(iv)
        };

        // Premier calcul du démarrage, sans attendre ni bloqueur : si le
        // worktree n'existe pas encore (PVC en cours de montage), le sondage
        // (ou le premier événement) reprendra la main plus tard.
        if self.worktree_exists().await {
            self.cycle(Trigger::Event(Event::Refresh)).await;
        }

        loop {
            let trigger = {
                let mut rx = self.inner.rx.lock().await;
                tokio::select! {
                    event = rx.recv() => match event {
                        Some(event) => Trigger::Event(event),
                        None => return, // sender déposé : l'objet est mort
                    },
                    () = async {
                        match interval.as_mut() {
                            Some(iv) => {
                                iv.tick().await;
                            }
                            None => std::future::pending::<()>().await,
                        }
                    } => Trigger::Poll,
                }
            };
            self.cycle(trigger).await;
        }
    }

    /// Un cycle complet : délai de calme (sauf refresh), empreinte (sauf
    /// refresh), calcul. Jamais réentrant : seul appelant = la tâche de fond.
    async fn cycle(&self, trigger: Trigger) {
        let mut forced = matches!(trigger, Trigger::Event(Event::Refresh));

        if matches!(trigger, Trigger::Poll) {
            // Sondage : comparaison de la référence masquée avec celle du
            // dernier calcul terminé.
            let snapshot = self.fingerprint_snapshot().await;
            let same = self.fingerprint_guard(snapshot.as_ref());
            if same {
                return;
            }
            if !self.worktree_exists().await {
                return;
            }
            self.mark_stale();
        }

        // Délai de calme : chaque notification (re)armé ; un refresh en attente
        // force la sortie immédiate. `recv` est annulable sans perte de message
        // (contrat du canal tokio) : la re-création du `timeout` à chaque
        // itération EST le re-armement du minuteur.
        if !forced && !self.inner.cooldown.is_zero() {
            loop {
                let outcome = {
                    let mut rx = self.inner.rx.lock().await;
                    tokio::time::timeout(self.inner.cooldown, rx.recv()).await
                };
                let calm_over = match outcome {
                    // Notification : le minuteur est re-armé pour un tour.
                    Ok(Some(Event::Modified)) => false,
                    Ok(Some(Event::Refresh)) => {
                        forced = true;
                        true
                    }
                    // Timeout écoulé sans nouvelle notification : délai de
                    // calme atteint. `Ok(None)` = sender déposé, fin du cycle.
                    Err(_) | Ok(None) => true,
                };
                if calm_over {
                    break;
                }
            }
        }

        // Garde d'empreinte (ignorée par le refresh forcé).
        let snapshot = self.fingerprint_snapshot().await;
        let unchanged = snapshot.is_some() && self.fingerprint_guard(snapshot.as_ref());
        if !forced && unchanged {
            self.mark_fresh();
            return;
        }

        self.compute(snapshot).await;
    }

    /// Le calcul lui-même : état `computing`, exécution du runner, publication
    /// du rapport porteur de l'empreinte vue. Jamais annulé, jamais concurrent.
    async fn compute(&self, snapshot: Option<Fingerprint>) {
        let (base, languages_override) = {
            let mut f = self.fields();
            f.computing = true;
            f.attempted = true;
            f.dirty = false;
            if f.phase != Phase::Stale {
                f.phase = Phase::Computing;
            }
            (f.base.clone(), f.languages_override.clone())
        };

        let languages = match languages_override {
            Some(languages) => languages,
            None => self.detect_languages().await,
        };
        let checks = (self.inner.source)(&languages);
        let unchecked_languages = vanyline_health::checks::unchecked_languages(&languages);
        // Diagnostics LSP préliminaires : collectés AVANT le lancement des
        // commandes (spec `Handles`, lot H3a). Appel synchrone : aucun verrou
        // des caches LSP n'est tenu à travers un `await` vers le runner.
        let preliminary_issues = (self.inner.preliminary)();
        let out_dir = std::env::temp_dir().join("vanyline-health").join(
            self.inner
                .out_seq
                .fetch_add(1, Ordering::Relaxed)
                .to_string(),
        );
        let options = RunOptions {
            root: self.inner.config.sandbox_root.clone(),
            out_dir,
            base,
            env: check_env(&self.inner.config.sandbox_root),
            check_timeout: CHECK_TIMEOUT,
            tail_bytes: DEFAULT_TAIL_BYTES,
            unchecked_languages,
            max_parallel: MAX_PARALLEL,
            // Diagnostics LSP : collecte AVANT les commandes (spec `Handles`,
            // lot H3a) — le collecteur injecté (`lsp_preliminary_source` en
            // production, `empty_preliminary` ou factice en test) est appelé
            // ici, jamais le runner ne le déclenche lui-même.
            preliminary_issues,
            niceness: Some(NICENESS),
            output_cap_bytes: DEFAULT_OUTPUT_CAP_BYTES,
        };

        let started = Instant::now();
        match run_checks(&options, &checks).await {
            Ok(report) => {
                let elapsed = started.elapsed();
                // Métriques de fin de calcul (tâche 0.2.0) — émises avant la
                // publication de l'état : les macros `metrics` sont des no-ops
                // silencieux sans recorder, l'émission ne peut pas échouer
                // (même motif que `controller/src/metrics.rs`). Les langages
                // déjà publiés sont lus AVANT (Scenario `couverture_disparue` :
                // un langage non mesuré par ce calcul passe à `NaN`).
                let published = {
                    let f = self.fields();
                    publish_success_metrics(&report, elapsed, &f.coverage_languages)
                };
                // Les signatures de fin sont capturées après le runner. Si une
                // notification est arrivée pendant cette capture, `dirty` est lu
                // sous le verrou et les sorties ne sont pas masquées.
                let end_snapshot = self.fingerprint_snapshot().await;
                let mut f = self.fields();
                let publication = fingerprint_publication(snapshot.as_ref(), end_snapshot, f.dirty);
                f.coverage_languages = published;
                f.report = Some(report);
                f.computed_at = Some(now_millis());
                f.computing = false;
                f.output_files = publication.output_files;
                f.last_fingerprint = publication.fingerprint;
                f.phase = if publication.fresh {
                    Phase::Fresh
                } else {
                    Phase::Stale
                };
                if f.phase == Phase::Fresh {
                    f.stale_since = None;
                } else if f.stale_since.is_none() {
                    f.stale_since = Some(now_millis());
                }
            }
            Err(error) => {
                let elapsed = started.elapsed();
                // InvalidRef est inaccessible ici (base validée au refresh) ;
                // ReportIo = rare. Échec : rien n'est publié et l'empreinte du
                // dernier calcul TERMINÉ n'est pas posée — le cycle suivant
                // sur la même empreinte retente (jamais de calcul « consommé »
                // par un échec). Fraîcheur honnête (Must : un rapport périmé
                // n'est jamais présenté comme fresh) : le rapport en place ne
                // peut être dit `fresh` que s'il porte exactement l'empreinte
                // vue par ce calcul et que rien n'a bougé depuis (`dirty`).
                tracing::warn!("VNL-SBX-CH-006: health computation failed: {error}");
                // Un calcul échoué compte (statut `errored`) et dure ; aucun
                // diagnostic ni couverture n'est émis — les jauges existantes
                // continuent de porter le dernier rapport RÉUSSI.
                publish_failure_metrics(elapsed);
                let mut f = self.fields();
                f.computing = false;
                let rapport_courant = snapshot.as_ref().is_some_and(|snapshot| {
                    let rendered = snapshot.render(&f.output_files);
                    f.report.is_some() && f.last_fingerprint.as_deref() == Some(rendered.as_str())
                });
                if rapport_courant && !f.dirty {
                    f.phase = Phase::Fresh;
                    f.stale_since = None;
                } else if f.phase != Phase::Stale {
                    f.phase = Phase::Stale;
                    f.stale_since = Some(now_millis());
                }
            }
        }
    }

    /// La phase repasse à `fresh` (empreinte identique : rien n'a bougé).
    fn mark_fresh(&self) {
        let mut f = self.fields();
        if f.computing {
            return;
        }
        f.phase = Phase::Fresh;
        f.stale_since = None;
    }

    /// L'état passe (ou reste) `stale`, horodaté une seule fois.
    fn mark_stale(&self) {
        let mut f = self.fields();
        if f.phase != Phase::Stale {
            f.phase = Phase::Stale;
            f.stale_since = Some(now_millis());
        }
    }

    /// Le worktree existe (le pod l'a monté/créé) : `<sandbox_root>/.git`
    /// présent. C'est le signal « prêt pour le premier calcul ».
    async fn worktree_exists(&self) -> bool {
        tokio::fs::try_exists(self.root().join(".git"))
            .await
            .unwrap_or(false)
    }

    /// Instantané brut du worktree : `HEAD` et `git diff HEAD` quand un commit
    /// existe, sinon le diff de l'index et celui du travail (dépôt sans commit),
    /// puis les fichiers non suivis avec leurs signatures. Les noms viennent de
    /// `ls-files -z` ; toutes les lectures du système de fichiers sont confiées
    /// à `spawn_blocking` (spec : `Must` « Empreinte, robustesse »).
    async fn fingerprint_snapshot(&self) -> Option<Fingerprint> {
        let (head, has_head) = match self.git_bytes(&["rev-parse", "HEAD"]).await {
            Ok(bytes) => (String::from_utf8_lossy(&bytes).into_owned(), true),
            Err(GitRun::Failed(_)) => {
                // Un échec de HEAD peut signifier un dépôt sans commit. Ne
                // construire une empreinte que si git confirme un dépôt ;
                // hors dépôt, l'absence d'empreinte reste le comportement prévu.
                self.git_bytes(&["rev-parse", "--git-dir"]).await.ok()?;
                (String::new(), false)
            }
            Err(GitRun::Spawn(_)) => return None,
        };
        let diff = if has_head {
            String::from_utf8_lossy(
                &self
                    .git_bytes(&["-c", "core.quotepath=off", "diff", "HEAD"])
                    .await
                    .ok()?,
            )
            .into_owned()
        } else {
            let cached = self
                .git_bytes(&["-c", "core.quotepath=off", "diff", "--cached"])
                .await
                .ok()?;
            let unstaged = self
                .git_bytes(&["-c", "core.quotepath=off", "diff"])
                .await
                .ok()?;
            format!(
                "cached\x1f{}\x1funstaged\x1f{}",
                String::from_utf8_lossy(&cached),
                String::from_utf8_lossy(&unstaged)
            )
        };
        let untracked_bytes = self
            .git_bytes(&[
                "-c",
                "core.quotepath=off",
                "ls-files",
                "--others",
                "--exclude-standard",
                "-z",
            ])
            .await
            .ok()?;
        let names = untracked_bytes
            .split(|byte| *byte == 0)
            .filter(|name| !name.is_empty())
            .map(|name| PathBuf::from(String::from_utf8_lossy(name).into_owned()))
            .collect::<Vec<_>>();
        let root = self.root().to_path_buf();
        let untracked = tokio::task::spawn_blocking(move || {
            names
                .into_iter()
                .map(|name| {
                    let signature = untracked_fingerprint(&root, &name);
                    UntrackedFingerprint { name, signature }
                })
                .collect::<Vec<_>>()
        })
        .await
        .ok()?;
        Some(Fingerprint {
            head,
            diff,
            untracked,
        })
    }

    /// Compare la SEULE référence masquée à l'état du dernier calcul terminé.
    /// Les sorties ne portent que leur nom ; aucune égalité brute n'est faite.
    /// Sans instantané, une réussite sans empreinte est stable pour un sondage ;
    /// le cycle d'une notification impose `snapshot.is_some()` pour recalculer.
    fn fingerprint_guard(&self, snapshot: Option<&Fingerprint>) -> bool {
        let f = self.fields();
        if f.dirty {
            return false;
        }
        let Some(snapshot) = snapshot else {
            return f.report.is_some() && f.last_fingerprint.is_none() && f.attempted;
        };
        let rendered = snapshot.render(&f.output_files);
        f.last_fingerprint.as_deref() == Some(rendered.as_str())
    }

    /// Empreinte canonicalisée du worktree, utilisée par les tests. `None` si
    /// le dépôt ne peut pas être lu.
    #[cfg(test)]
    async fn fingerprint(&self) -> Option<String> {
        let snapshot = self.fingerprint_snapshot().await?;
        let outputs = self.fields().output_files.clone();
        Some(snapshot.render(&outputs))
    }

    /// Langages du worktree : `git ls-files` (suivis + non suivis hors ignores)
    /// puis mapping pur partagé avec `vanyline-maint detect`
    /// ([`languages_from_paths`], décision 2026-10-04).
    async fn detect_languages(&self) -> Vec<String> {
        let paths = match self
            .git(&["ls-files", "--cached", "--others", "--exclude-standard"])
            .await
        {
            Ok(stdout) => stdout
                .lines()
                .filter(|line| !line.is_empty())
                .map(str::to_string)
                .collect::<Vec<String>>(),
            Err(error) => {
                tracing::warn!("VNL-SBX-CH-007: language detection skipped: {error:?}");
                Vec::new()
            }
        };
        languages_from_paths(&paths)
    }

    /// Valide une `base` avant tout usage (spec : `base_invalide_refusee`) :
    /// garde syntaxique sévère (vide, `-` initial, espace, NUL, retour ligne —
    /// la même que le runner, qui protège du drapeau injecté) puis existence
    /// réelle par `git rev-parse --verify` en argv (jamais interpolée dans un
    /// shell, jamais de commande du client).
    async fn validate_base(&self, base: &str) -> Result<(), HealthError> {
        if base.is_empty()
            || base.starts_with('-')
            || base.contains(' ')
            || base.contains('\0')
            || base.contains('\n')
        {
            return Err(HealthError::InvalidRef {
                value: base.to_string(),
            });
        }
        match self.git(&["rev-parse", "--verify", base]).await {
            Ok(_) => Ok(()),
            Err(GitRun::Spawn(reason)) => Err(HealthError::RefCheckUnavailable { reason }),
            Err(GitRun::Failed(stderr)) => {
                tracing::debug!("VNL-SBX-CH-001: git rejected base ref {base}: {stderr}");
                Err(HealthError::InvalidRef {
                    value: base.to_string(),
                })
            }
        }
    }

    /// Lance un git en argv dans la racine et conserve les octets de stdout.
    /// La variante texte conserve l'ancien rognage pour les autres appelants ;
    /// l'empreinte utilise cette variante brute pour `ls-files -z`.
    async fn git_bytes(&self, args: &[&str]) -> Result<Vec<u8>, GitRun> {
        let output = TokioCommand::new("git")
            .args(args)
            .current_dir(self.root())
            .output()
            .await
            .map_err(|source| GitRun::Spawn(source.to_string()))?;
        if !output.status.success() {
            return Err(GitRun::Failed(
                String::from_utf8_lossy(&output.stderr).trim().to_string(),
            ));
        }
        Ok(output.stdout)
    }

    /// Variante texte de [`CodeHealth::git_bytes`], avec le rognage historique.
    async fn git(&self, args: &[&str]) -> Result<String, GitRun> {
        let stdout = self.git_bytes(args).await?;
        Ok(String::from_utf8_lossy(&stdout).trim().to_string())
    }
}

/// Échec d'un git interne (distingue « binaire non lançable » de « exit ≠ 0 »).
#[derive(Debug)]
enum GitRun {
    Spawn(String),
    Failed(String),
}

/// Condensé des octets d'un petit fichier non suivi. `DefaultHasher` ne sert
/// qu'à comparer des empreintes en mémoire dans ce processus, pas à stocker ou
/// à authentifier une valeur (`health.sdd`, Must « Empreinte et fichiers non
/// suivis »).
fn content_digest(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    hasher.write(bytes);
    hasher.finish()
}

/// Repli metadata pour un fichier non suivi non condensé : taille et date de
/// modification, sans suivre de lien symbolique.
fn metadata_fingerprint(metadata: &std::fs::Metadata) -> String {
    let mtime = metadata
        .modified()
        .ok()
        .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |elapsed| elapsed.as_nanos());
    format!("metadata:{}:{mtime}", metadata.len())
}

/// Métadonnées les plus récentes après une lecture bornée interrompue par une
/// croissance, avec repli sur celles du début si le chemin a disparu.
fn current_metadata_fingerprint(path: &Path, fallback: &std::fs::Metadata) -> String {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata_fingerprint(&metadata),
        Err(_) => metadata_fingerprint(fallback),
    }
}

/// Lit au plus 1 Mio + 1 octet. `None` signifie que le fichier a grossi au-delà
/// de la borne (ou a changé de taille pendant la lecture) : l'appelant utilise
/// alors les métadonnées au lieu de condenser un préfixe.
fn read_untracked_content(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    let file = std::fs::File::open(path)?;
    let limit = usize::try_from(UNTRACKED_CONTENT_LIMIT).unwrap_or(usize::MAX);
    let mut bytes = Vec::new();
    file.take(UNTRACKED_CONTENT_LIMIT.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Ok(None);
    }
    let metadata = std::fs::symlink_metadata(path)?;
    let read_len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    if metadata.len() != read_len {
        return Ok(None);
    }
    Ok(Some(bytes))
}

/// Empreinte d'un chemin non suivi. Les fichiers réguliers d'au plus 1 Mio
/// sont lus et condensés ; les autres, les liens et les lectures impossibles
/// utilisent leurs métadonnées, jamais la cible d'un lien (`health.sdd`, Must
/// « Empreinte et fichiers non suivis »).
fn untracked_fingerprint(root: &Path, relative: impl AsRef<Path>) -> String {
    let path = root.join(relative);
    match std::fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_file() && metadata.len() <= UNTRACKED_CONTENT_LIMIT => {
            match read_untracked_content(&path) {
                Ok(Some(bytes)) => format!("content:{}", content_digest(&bytes)),
                Ok(None) => current_metadata_fingerprint(&path, &metadata),
                Err(_) => metadata_fingerprint(&metadata),
            }
        }
        Ok(metadata) => metadata_fingerprint(&metadata),
        Err(_) => "unreadable".to_string(),
    }
}

/// Fichiers non suivis dont la signature a changé pendant un
/// calcul. Une création est également une sortie ; une suppression disparaît
/// naturellement de l'instantané final.
fn changed_untracked(before: Option<&Fingerprint>, after: &Fingerprint) -> BTreeSet<PathBuf> {
    let Some(before) = before else {
        return BTreeSet::new();
    };
    let signatures = before
        .untracked
        .iter()
        .map(|entry| (entry.name.clone(), entry.signature.clone()))
        .collect::<BTreeMap<_, _>>();
    after
        .untracked
        .iter()
        .filter(|entry| signatures.get(&entry.name) != Some(&entry.signature))
        .map(|entry| entry.name.clone())
        .collect()
}

/// Résultat de la publication d'une empreinte après un calcul.
struct FingerprintPublication {
    output_files: BTreeSet<PathBuf>,
    fingerprint: Option<String>,
    fresh: bool,
}

/// Construit la référence de publication : `HEAD` et le diff suivi du DÉBUT,
/// non-suivis de la FIN. Sans notification pendant le calcul, les signatures
/// qui ont changé sont des sorties et ne portent que leur nom ; avec une
/// notification, aucune sortie n'est masquée. Sans empreinte possible au
/// départ (pas de dépôt), un calcul réussi reste frais ; une empreinte de fin
/// absente après un début valide reste stale, comme tout
/// changement de `HEAD` ou de diff suivi pendant le calcul.
fn fingerprint_publication(
    snapshot: Option<&Fingerprint>,
    end: Option<Fingerprint>,
    dirty: bool,
) -> FingerprintPublication {
    let (Some(start), Some(end)) = (snapshot, end) else {
        return FingerprintPublication {
            output_files: BTreeSet::new(),
            fingerprint: None,
            fresh: snapshot.is_none() && !dirty,
        };
    };
    let tracked_unchanged =
        start.head.as_str() == end.head.as_str() && start.diff.as_str() == end.diff.as_str();
    let output_files = if dirty {
        BTreeSet::new()
    } else {
        changed_untracked(Some(start), &end)
    };
    let reference = Fingerprint {
        head: start.head.clone(),
        diff: start.diff.clone(),
        untracked: end.untracked,
    };
    let fingerprint = reference.render(&output_files);
    FingerprintPublication {
        output_files,
        fingerprint: Some(fingerprint),
        fresh: !dirty && tracked_unchanged,
    }
}

// ── Métriques de fin de calcul (tâche 0.2.0, `dsd/workspaces/
// observability.md#FR-5`) ─────────────────────────────────────────────────────

/// Émet les métriques Prometheus d'un calcul TERMINÉ avec rapport (spec :
/// `./health.sdd`, tâche 0.2.0) : compteur de calculs par statut, durée,
/// diagnostics du dernier rapport par gravité et couverture par langage.
/// Aucun chemin ni message en label (FR-7 — « aucune identité d'utilisateur,
/// aucun contenu de session, aucun chemin de fichier ni message de
/// diagnostic ») ; les macros `metrics` sont des no-ops silencieux sans
/// recorder, l'émission ne peut pas échouer.
///
/// `previously_published` porte les langages dont la série de couverture a
/// déjà été émise : un langage qui n'est plus mesuré passe à `NaN` — une
/// série publiée ne se retire pas du recorder, `NaN` y est lu comme une
/// absence de mesure, l'ancien ratio n'est jamais conservé (Scenario
/// `couverture_disparue`). Le rendu est l'ensemble des langages couverts par
/// CE rapport, à stocker pour le calcul suivant.
fn publish_success_metrics(
    report: &HealthReport,
    elapsed: Duration,
    previously_published: &std::collections::BTreeSet<&'static str>,
) -> std::collections::BTreeSet<&'static str> {
    metrics::counter!(
        "vanyline_sandbox_health_runs_total",
        "status" => status_label(&report.status())
    )
    .increment(1);
    metrics::gauge!("vanyline_sandbox_health_duration_seconds").set(elapsed.as_secs_f64());
    metrics::gauge!("vanyline_sandbox_health_issues", "severity" => "error")
        .set(f64::from(count_issues(report, &Severity::Error)));
    metrics::gauge!("vanyline_sandbox_health_issues", "severity" => "warning")
        .set(f64::from(count_issues(report, &Severity::Warning)));
    let ratios = coverage_ratio_by_language(report);
    let published: std::collections::BTreeSet<&'static str> =
        ratios.iter().map(|(language, _)| *language).collect();
    for (language, ratio) in ratios {
        metrics::gauge!("vanyline_sandbox_health_coverage_ratio", "language" => language)
            .set(ratio);
    }
    // Langages publiés autrefois et non mesurés par ce rapport : la série
    // existe déjà dans le recorder, elle passe à `NaN` (jamais l'ancien
    // ratio) — Scenario `couverture_disparue`.
    for language in previously_published.difference(&published) {
        metrics::gauge!("vanyline_sandbox_health_coverage_ratio", "language" => *language)
            .set(f64::NAN);
    }
    published
}

/// Émet les métriques d'un calcul ÉCHOUÉ (spec : `./health.sdd`, tâche
/// 0.2.0) : le compteur porte le statut `errored` (le runner n'a pas produit
/// de rapport) et la durée est publiée ; aucun diagnostic ni couverture n'est
/// émis — les jauges en place continuent de porter le DERNIER RAPPORT réussi
/// (« dernier résultat », FR-5).
fn publish_failure_metrics(elapsed: Duration) {
    metrics::counter!("vanyline_sandbox_health_runs_total", "status" => "errored").increment(1);
    metrics::gauge!("vanyline_sandbox_health_duration_seconds").set(elapsed.as_secs_f64());
}

/// Libellé Prometheus d'un statut de rapport — `snake_case`, comme la
/// sérialisation de [`CheckStatus`]. [`HealthReport::status`] ne rend jamais
/// `Skipped` ; la branche existe pour l'exhaustivité du match.
fn status_label(status: &CheckStatus) -> &'static str {
    match status {
        CheckStatus::Passed => "passed",
        CheckStatus::Failed => "failed",
        CheckStatus::Errored => "errored",
        CheckStatus::Skipped => "skipped",
    }
}

/// Nombre d'issues du rapport d'une gravité donnée.
fn count_issues(report: &HealthReport, severity: &Severity) -> u32 {
    u32::try_from(
        report
            .issues
            .iter()
            .filter(|issue| &issue.severity == severity)
            .count(),
    )
    .unwrap_or(u32::MAX)
}

/// Langage d'un chemin de couverture, d'après son extension — les MÊMES noms
/// que la détection des langages ([`languages_from_paths`], `./maint.sdd`).
/// `None` si aucune extension connue : le fichier ne contribue à aucune
/// série (« langage sans mesure », tâche 0.2.0).
fn coverage_language(path: &str) -> Option<&'static str> {
    let extension = path.rsplit_once('.').map_or("", |(_, extension)| extension);
    match extension {
        "rs" => Some("rust"),
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" => Some("js-ts"),
        "vue" => Some("vue"),
        "py" => Some("python"),
        _ => None,
    }
}

/// Couverture du rapport par langage (spec : `./health.sdd`, tâche 0.2.0) :
/// chaque fichier instrumenté contribue à la somme de son langage ; le ratio
/// d'un langage est le pourcentage de ses lignes instrumentées (formule
/// UNIQUE du crate, [`CoverageTotals::percent`]) ramené à `[0, 1]`. Un
/// langage sans fichier instrumenté n'apparaît PAS — série absente, jamais 0
/// (« pas de mesure » ≠ « 0 % », même règle que [`HealthReport::coverage`]).
fn coverage_ratio_by_language(report: &HealthReport) -> Vec<(&'static str, f64)> {
    let mut sums: BTreeMap<&'static str, CoverageTotals> = BTreeMap::new();
    if let Some(coverage) = &report.coverage {
        for file in &coverage.files {
            if let Some(language) = coverage_language(&file.path) {
                let slot = sums.entry(language).or_insert(CoverageTotals {
                    lines_found: 0,
                    lines_hit: 0,
                });
                slot.lines_found = slot.lines_found.saturating_add(file.lines_found);
                slot.lines_hit = slot.lines_hit.saturating_add(file.lines_hit);
            }
        }
    }
    sums.into_iter()
        .map(|(language, totals)| (language, totals.percent() / 100.0))
        .collect()
}

/// Collecteur vide : aucun diagnostic préliminaire (comportement historique
/// de [`CodeHealth::new`] et des `with_timing` de test sans collecte LSP —
/// `preliminary_issues` rendu vide, donc aucun résultat `lsp` au rapport).
#[must_use]
pub fn empty_preliminary() -> PreliminarySource {
    let none: fn() -> Vec<Issue> = Vec::new;
    Arc::new(none)
}

/// Collecteur réel des diagnostics LSP du pod (spec : `./health.sdd`,
/// `Handles`, lot H3a) : snapshot [`LspManager::all_cached_diagnostics`]
/// (dernier `publishDiagnostics` par URI, `./lsp.rs`), converti en [`Issue`]
/// par [`lsp_issue`] — URI hors `sandbox_root` ou non-`file://` ignorées.
/// Fermure synchrone : le lock des caches est pris et rendu sans aucun
/// `await` (`./lsp.sdd`).
#[must_use]
pub fn lsp_preliminary_source(config: Arc<Config>, lsp: Arc<LspManager>) -> PreliminarySource {
    Arc::new(move || {
        let root = config.sandbox_root.as_path(); // emprunt valable jusqu'au
        // `collect` : l'emprunt est Copié dans chaque fermeture intérieure.
        lsp.all_cached_diagnostics()
            .into_iter()
            .flat_map(|(uri, diagnostics)| {
                diagnostics
                    .into_iter()
                    .filter_map(move |diagnostic| lsp_issue(root, &uri, &diagnostic))
            })
            .collect()
    })
}

/// Convertit un diagnostic LSP publié sur `uri` en [`Issue`] préliminaire
/// (spec : `./health.sdd` `Handles`, lot H3a ; `health/src/report.sdd`
/// @Issue). Forme consommée : le diagnostic `PublishDiagnostics` du LSP
/// (`range.start.line`/`character` 0-based, `severity` 1..4, `code` chaîne
/// ou nombre, `message`). Mapping @Issue : `check_id` `lsp` (le résultat du
/// runner), `path` RELATIF à la racine, `line`/`column` 1-based (règle du
/// crate health), `severity` : 1 ⇒ `error`, toute autre valeur (2/3/4,
/// absente) ⇒ `warning` (@Severity n'a que deux niveaux). Ignoré, sans
/// erreur : URI non-`file://` ou hors racine (aucun chemin relatif
/// possible — `report.sdd` `Must not` « chemin absolu »), `message` ou
/// `range.start` absents, position non numérique.
///
/// Règle URI→chemin RÉUTILISÉE de `display_path_for_uri` (`./tools_impl.rs`) :
/// chemin relatif = URI amputée de son préfixe `file://{sandbox_root}/`
/// (`sandbox_root` rendu sans slash final) ; tout ce qui ne porte pas ce
/// préfixe est hors contrat de rendu — ici ignoré (le rendu brut de
/// `tools_impl` n'a pas de sens dans un @Issue).
fn lsp_issue(root: &Path, uri: &str, diagnostic: &Value) -> Option<Issue> {
    let path = uri.strip_prefix(&format!("file://{}/", root.display()))?;
    if path.is_empty() {
        return None; // l'URI de la racine elle-même : aucun fichier derrière.
    }
    let message = diagnostic.get("message").and_then(Value::as_str)?;
    let start = diagnostic.get("range")?.get("start")?;
    let line = u32::try_from(start.get("line")?.as_u64()?)
        .ok()?
        .saturating_add(1);
    let column = u32::try_from(start.get("character")?.as_u64()?)
        .ok()?
        .saturating_add(1);
    let severity = if diagnostic.get("severity").and_then(Value::as_u64) == Some(1) {
        Severity::Error
    } else {
        Severity::Warning
    };
    let code = diagnostic.get("code").and_then(|code| {
        code.as_str()
            .map(str::to_string)
            .or_else(|| code.as_i64().map(|n| n.to_string()))
    });
    Some(Issue {
        check_id: "lsp".to_string(),
        path: path.to_string(),
        line,
        column,
        severity,
        code,
        message: message.to_string(),
    })
}

// ── Handlers HTTP (routes protégées du routeur de ./lib.rs) ──────────────────

/// Corps optionnel de `POST /code-health/refresh` :
/// `{ "base": <ref git>?, "languages": [<nom>]? }`.
///
/// `base` est un double `Option` (décidé 2026-10-14, health.sdd `Exposes`) :
/// champ ABSENT (`None`) = base sticky inchangée ; `"base": null`
/// (`Some(None)`) = EFFACE la base sticky (jamais refusé) ; `"base": <ref>`
/// (`Some(Some(ref))`) = la ref devient la base sticky des recalculs suivants.
/// `serde_json` effondre un `null` explicite sur le `None` externe d'un
/// `Option<Option<…>>` standard (vérifié expérimentalement) : le champ porte
/// donc [`sticky_base`], qui ne court que lorsque le champ est PRÉSENT.
#[derive(Debug, Deserialize)]
struct RefreshBody {
    // health.sdd `Exposes` (décidé 2026-10-14) : le double `Option` EST le
    // contrat (absent = inchangé, null = effacement, `<ref>` = pose).
    #[allow(clippy::option_option)]
    #[serde(default, deserialize_with = "sticky_base")]
    base: Option<Option<String>>,
    languages: Option<Vec<String>>,
}

/// Désérialisation `base` du double `Option` : seulement appelée quand le
/// champ est présent (`#[serde(default)]` couvre l'absence → `None`).
/// `null` → `Some(None)` (effacement) ; chaîne → `Some(Some(ref))` (pose) ;
/// tout autre type JSON → erreur de corps (`VNL-SBX-CH-003`, 400).
#[allow(clippy::option_option)] // health.sdd `Exposes` (décidé 2026-10-14) : type de contrat.
fn sticky_base<'de, D>(deserializer: D) -> std::result::Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::Error as _;
    match serde_json::Value::deserialize(deserializer)? {
        Value::Null => Ok(Some(None)),
        Value::String(value) => Ok(Some(Some(value))),
        other => Err(D::Error::custom(format!(
            "`base` must be a git ref string or null, got {other}"
        ))),
    }
}

/// `GET /code-health` — 200 + `@HealthState`, TOUJOURS (jamais 404, y compris
/// pendant le tout premier calcul : `phase: "computing"`, `report: null`).
pub async fn handle_get(State(state): State<AppState>) -> axum::Json<HealthState> {
    axum::Json(state.health.snapshot())
}

/// `POST /code-health/refresh` — 202 (recalcul immédiat, replanifié derrière un
/// éventuel calcul en cours) ; 400 si `base` invalide (`@HealthError::InvalidRef`,
/// base sticky inchangée) ; 500 si `git` n'est pas lançable pour la vérifier
/// (`@HealthError::RefCheckUnavailable`, cause serveur — ratifié 2026-10-14 :
/// 400 reste réservé aux entrées client invalides).
pub async fn handle_refresh(State(state): State<AppState>, body: axum::body::Bytes) -> Response {
    let parsed: RefreshBody = if body.is_empty() {
        RefreshBody {
            base: None,
            languages: None,
        }
    } else {
        match serde_json::from_slice(&body) {
            Ok(parsed) => parsed,
            Err(error) => {
                return (
                    StatusCode::BAD_REQUEST,
                    axum::Json(serde_json::json!({
                        "error": format!("VNL-SBX-CH-003: invalid JSON body: {error}")
                    })),
                )
                    .into_response();
            }
        }
    };
    match state.health.refresh(parsed.base, parsed.languages).await {
        Ok(()) => StatusCode::ACCEPTED.into_response(),
        // 400 = entrées client invalides ; 500 = cause serveur (git non
        // lançable, VNL-SBX-CH-002) — ratifié 2026-10-14 (health.sdd `Raises`).
        Err(error @ HealthError::InvalidRef { .. }) => (
            StatusCode::BAD_REQUEST,
            axum::Json(serde_json::json!({ "error": error.to_string() })),
        )
            .into_response(),
        Err(error @ HealthError::RefCheckUnavailable { .. }) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            axum::Json(serde_json::json!({ "error": error.to_string() })),
        )
            .into_response(),
    }
}

/// Millisecondes unix (horodatages d'état seulement — les minuteurs du cycle
/// vivent dans `tokio::time`, horloge réelle).
fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Environnement additif des vérifications : venv du projet, puis caches des outils hors du
/// dépôt (`health.sdd`, Scenario `caches_hors_du_depot`).
fn check_env(sandbox_root: &std::path::Path) -> Vec<(String, String)> {
    let base = std::env::temp_dir().join("vanyline-health").join("cache");
    let mut env = venv_overlay(sandbox_root);
    env.extend(tool_cache_overlay(&base, |name| {
        std::env::var_os(name).is_some()
    }));
    env
}

/// `RUFF_CACHE_DIR` et `ANSIBLE_HOME` sous `base`, sauf s'ils sont déjà posés ; `ANSIBLE_HOME`
/// cède aussi devant tout autre chemin Ansible posé par l'environnement.
fn tool_cache_overlay(
    base: &std::path::Path,
    is_set: impl Fn(&str) -> bool,
) -> Vec<(String, String)> {
    const ANSIBLE_PATHS: [&str; 4] = [
        "ANSIBLE_HOME",
        "ANSIBLE_LIBRARY",
        "ANSIBLE_ROLES_PATH",
        "ANSIBLE_COLLECTIONS_PATH",
    ];
    let mut env = Vec::new();
    if !is_set("RUFF_CACHE_DIR") {
        env.push((
            "RUFF_CACHE_DIR".to_owned(),
            base.join("ruff").to_string_lossy().into_owned(),
        ));
    }
    if !ANSIBLE_PATHS.iter().any(|name| is_set(name)) {
        env.push((
            "ANSIBLE_HOME".to_owned(),
            base.join("ansible").to_string_lossy().into_owned(),
        ));
    }
    env
}

#[cfg(test)]
mod tool_cache_tests {
    use super::tool_cache_overlay;
    use std::path::Path;

    /// Scenario `caches_hors_du_depot`.
    #[test]
    fn caches_hors_du_depot() {
        let base = Path::new("/tmp/base");
        assert_eq!(
            tool_cache_overlay(base, |_| false),
            vec![
                ("RUFF_CACHE_DIR".to_string(), "/tmp/base/ruff".to_string()),
                ("ANSIBLE_HOME".to_string(), "/tmp/base/ansible".to_string()),
            ]
        );
        assert_eq!(
            tool_cache_overlay(base, |name| name == "ANSIBLE_ROLES_PATH"),
            vec![("RUFF_CACHE_DIR".to_string(), "/tmp/base/ruff".to_string())]
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vanyline_health::report::{CheckKind, CheckResult, CoverageReport, FileCoverage};

    fn root() -> std::path::PathBuf {
        std::path::PathBuf::from("/workspace")
    }

    fn git_pour_empreinte(root: &Path, args: &[&str]) {
        let output = std::process::Command::new("git")
            .args(args)
            .current_dir(root)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .output()
            .expect("git disponible");
        assert!(
            output.status.success(),
            "git {args:?} a échoué : {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn depot_pour_empreinte() -> (tempfile::TempDir, Arc<CodeHealth>) {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        git_pour_empreinte(root, &["init", "-q", "-b", "main"]);
        std::fs::write(root.join("tracked.txt"), "tracked\n").unwrap();
        git_pour_empreinte(root, &["add", "tracked.txt"]);
        git_pour_empreinte(
            root,
            &[
                "-c",
                "user.name=test",
                "-c",
                "user.email=test@test",
                "commit",
                "-q",
                "-m",
                "initial",
            ],
        );
        let config = Arc::new(crate::auth::test_support::test_config(root));
        let health = CodeHealth::with_timing(
            config,
            Arc::new(|_: &[String]| Vec::new()),
            Duration::ZERO,
            Duration::ZERO,
            empty_preliminary(),
        );
        (tmp, health)
    }

    fn writer_check() -> Check {
        Check {
            id: "writer".to_string(),
            kind: CheckKind::Tests,
            argv: vec![
                "/bin/sh".to_string(),
                "-c".to_string(),
                "printf 'x\\n' >> sortie.txt".to_string(),
            ],
            cwd: String::new(),
            output: vanyline_health::checks::OutputKind::None,
            expand: None,
            serial_group: Some("writer".to_string()),
            after: None,
            skip_if_exists: None,
        }
    }

    fn slow_check(lock: &Path) -> Check {
        Check {
            id: "slow".to_string(),
            kind: CheckKind::Tests,
            argv: vec![
                "/bin/sh".to_string(),
                "-c".to_string(),
                format!("while [ -e '{}' ]; do sleep 0.05; done", lock.display()),
            ],
            cwd: String::new(),
            output: vanyline_health::checks::OutputKind::None,
            expand: None,
            serial_group: Some("slow".to_string()),
            after: None,
            skip_if_exists: None,
        }
    }

    /// Le volet LSP du Scenario `diagnostics_lsp_transmis_au_calcul` (côté
    /// conversion, lot H3a) : un diagnostic `PublishDiagnostics` sur une URI
    /// `file://` sous la racine rend une [`Issue`] — `check_id` `lsp`, chemin
    /// RELATIF à la racine, position 1-based (LSP est 0-based, `report.sdd`
    /// est 1-based), severité LSP 1 ⇒ `error`, code conservé en chaîne.
    #[test]
    fn lsp_issue_maps_relative_path_1based_and_error() {
        let diag = serde_json::json!({
            "range": {
                "start": { "line": 2, "character": 4 },
                "end": { "line": 2, "character": 9 }
            },
            "severity": 1,
            "code": "E0308",
            "message": "mismatched types"
        });
        let issue = lsp_issue(&root(), "file:///workspace/src/a.rs", &diag).expect("issue rendue");
        assert_eq!(issue.check_id, "lsp");
        assert_eq!(issue.path, "src/a.rs");
        assert_eq!(issue.line, 3, "ligne LSP 2 ⇒ 1-based 3");
        assert_eq!(issue.column, 5, "character LSP 4 ⇒ 1-based 5");
        assert_eq!(issue.severity, Severity::Error);
        assert_eq!(issue.code.as_deref(), Some("E0308"));
        assert_eq!(issue.message, "mismatched types");
    }

    /// Severités LSP 2 (Warning), 3 (Information), 4 (Hint) et absente ⇒
    /// `warning` (@Severity n'a que deux niveaux ; jamais d'erreur inventée) ;
    /// code numérique rendu en chaîne.
    #[test]
    fn lsp_issue_maps_other_severities_to_warning_and_numeric_code() {
        for severity in [2u64, 3, 4] {
            let diag = serde_json::json!({
                "range": { "start": { "line": 0, "character": 0 },
                           "end": { "line": 0, "character": 1 } },
                "severity": severity,
                "code": 42,
                "message": "soft"
            });
            let issue = lsp_issue(&root(), "file:///workspace/a.rs", &diag).expect("issue rendue");
            assert_eq!(issue.severity, Severity::Warning, "severity LSP {severity}");
            assert_eq!(issue.code.as_deref(), Some("42"));
            assert_eq!(issue.line, 1);
            assert_eq!(issue.column, 1);
        }
        let no_sev = serde_json::json!({
            "range": { "start": { "line": 0, "character": 0 },
                       "end": { "line": 0, "character": 1 } },
            "message": "no severity"
        });
        let issue = lsp_issue(&root(), "file:///workspace/a.rs", &no_sev).expect("issue rendue");
        assert_eq!(issue.severity, Severity::Warning);
        assert_eq!(issue.code, None);
    }

    /// Diagnostic hors contrat de rendu : sans `message` exploitable ⇒ ignoré
    /// (pas d'issue vide au rapport).
    #[test]
    fn lsp_issue_without_message_is_ignored() {
        let diag = serde_json::json!({
            "range": { "start": { "line": 0, "character": 0 },
                       "end": { "line": 0, "character": 1 } },
            "severity": 1
        });
        assert!(lsp_issue(&root(), "file:///workspace/a.rs", &diag).is_none());
    }

    /// URI non-`file://` ou hors `sandbox_root` ⇒ ignorées, sans erreur (spec :
    /// « diagnostics sans URI file:// ou hors root : ignorés » — ils ne
    /// peuvent être rendus en chemin relatif au dépôt, `report.sdd` `Must`).
    #[test]
    fn lsp_issue_ignores_non_file_and_outside_root() {
        let diag = serde_json::json!({
            "range": { "start": { "line": 0, "character": 0 },
                       "end": { "line": 0, "character": 1 } },
            "severity": 1,
            "message": "x"
        });
        assert!(lsp_issue(&root(), "untitled:untitled-1", &diag).is_none());
        assert!(lsp_issue(&root(), "file:///elsewhere/lib.rs", &diag).is_none());
        // URI de la racine elle-même (aucun fichier derrière) : ignorée.
        assert!(lsp_issue(&root(), "file:///workspace/", &diag).is_none());
    }

    /// Cache vide ⇒ vec vide (comportement historique préservé) : le
    /// collecteur réel sur un manager sans aucune session ne verse rien et ne
    /// produit aucune erreur.
    #[test]
    fn lsp_preliminary_source_empty_manager_rend_empty() {
        let config = Arc::new(crate::auth::test_support::test_config(Path::new(
            "/workspace",
        )));
        let source = lsp_preliminary_source(config, Arc::new(LspManager::default()));
        assert!(source().is_empty(), "manager sans session ⇒ rien à verser");
    }

    /// `CodeHealth` de test (délais nuls, aucune vérification) dont l'état de
    /// calcul terminé est posé directement : `snapshot()` dérive le résumé.
    fn health_avec_rapport(report: Option<HealthReport>) -> Arc<CodeHealth> {
        let config = Arc::new(crate::auth::test_support::test_config(Path::new(
            "/workspace",
        )));
        let health = CodeHealth::with_timing(
            config,
            Arc::new(|_: &[String]| -> Vec<Check> { Vec::new() }),
            Duration::ZERO,
            Duration::ZERO,
            empty_preliminary(),
        );
        health.fields().report = report;
        health
    }

    fn verification(id: &str, status: CheckStatus) -> CheckResult {
        CheckResult {
            id: id.to_string(),
            kind: CheckKind::Lint,
            status,
            exit_code: None,
            duration_ms: 1,
            output_tail: String::new(),
        }
    }

    fn fichier(path: &str, lines_found: u32, lines_hit: u32) -> FileCoverage {
        FileCoverage {
            path: path.to_string(),
            lines_found,
            lines_hit,
            uncovered: Vec::new(),
        }
    }

    fn rapport(checks: Vec<CheckResult>, coverage: Option<CoverageReport>) -> HealthReport {
        HealthReport {
            revision: None,
            checks,
            coverage,
            issues: Vec::new(),
            new_code: None,
            unchecked_languages: Vec::new(),
        }
    }

    /// Vrai si le nombre JSON vaut `attendu` à 1e-9 près.
    fn proche(valeur: &serde_json::Value, attendu: f64) -> bool {
        valeur.as_f64().is_some_and(|v| (v - attendu).abs() < 1e-9)
    }

    /// Scenario `resume_derive_du_rapport` (spec : `./health.sdd`) : statut
    /// `failed`, couverture totale 50 %, fichier à 20 % listé avant celui à 80 %.
    #[test]
    fn resume_derive_du_rapport() {
        let report = rapport(
            vec![
                verification("clippy", CheckStatus::Failed),
                verification("fmt", CheckStatus::Passed),
            ],
            Some(CoverageReport {
                files: vec![fichier("src/b.rs", 10, 8), fichier("src/a.rs", 10, 2)],
            }),
        );
        let health = health_avec_rapport(Some(report));
        let json = serde_json::to_value(health.snapshot()).expect("HealthState sérialisable");

        assert_eq!(json["summary"]["status"], "failed");
        assert!(proche(&json["summary"]["coverage_percent"], 50.0));
        assert_eq!(json["summary"]["files"][0]["path"], "src/a.rs");
        assert!(proche(&json["summary"]["files"][0]["percent"], 20.0));
        assert_eq!(json["summary"]["files"][1]["path"], "src/b.rs");
        assert!(proche(&json["summary"]["files"][1]["percent"], 80.0));
    }

    /// Scenario `resume_sans_mesure_de_couverture` : `coverage` absente ⇒
    /// `coverage_percent` null (pas « 0 % »), `files` vide, statut = celui de
    /// `report.status()`.
    #[test]
    fn resume_sans_mesure_de_couverture() {
        let report = rapport(vec![verification("clippy", CheckStatus::Errored)], None);
        let health = health_avec_rapport(Some(report));
        let json = serde_json::to_value(health.snapshot()).expect("HealthState sérialisable");

        assert!(json["summary"]["coverage_percent"].is_null());
        assert!(
            json["summary"]["files"]
                .as_array()
                .is_some_and(Vec::is_empty)
        );
        // Statut attendu littéral (une vérification `errored` ⇒ résumé `errored`), indépendant
        // de `report.status()` qui est le code testé.
        assert_eq!(json["summary"]["status"], "errored");
    }

    /// Égalité de pourcentage départagée par le chemin (tri stable), et fichier sans ligne
    /// instrumentée (`lines_found == 0`) à 100.0 — rien à couvrir n'est pas un défaut.
    #[test]
    fn resume_pourcentages_egalite_par_chemin_et_rien_a_couvrir() {
        let report = rapport(
            Vec::new(),
            Some(CoverageReport {
                files: vec![
                    fichier("src/z.rs", 4, 2),
                    fichier("src/nul.rs", 0, 0),
                    fichier("src/a.rs", 2, 1),
                ],
            }),
        );
        let health = health_avec_rapport(Some(report));
        let json = serde_json::to_value(health.snapshot()).expect("HealthState sérialisable");

        // a.rs (50 %) avant z.rs (50 %) : égalité ⇒ ordre par chemin ; nul.rs (100 %) en dernier.
        assert_eq!(json["summary"]["files"][0]["path"], "src/a.rs");
        assert!(proche(&json["summary"]["files"][0]["percent"], 50.0));
        assert_eq!(json["summary"]["files"][1]["path"], "src/z.rs");
        assert!(proche(&json["summary"]["files"][1]["percent"], 50.0));
        assert_eq!(json["summary"]["files"][2]["path"], "src/nul.rs");
        assert!(proche(&json["summary"]["files"][2]["percent"], 100.0));
        // Total : 3 lignes hit sur 6 instrumentées (4+0+2) ⇒ 50 %.
        assert!(proche(&json["summary"]["coverage_percent"], 50.0));
    }

    /// Scenario `resume_nul_pendant_le_premier_calcul` : `report` null ⇒
    /// `summary` null.
    #[test]
    fn resume_nul_pendant_le_premier_calcul() {
        let health = health_avec_rapport(None);
        let json = serde_json::to_value(health.snapshot()).expect("HealthState sérialisable");

        assert!(json["report"].is_null());
        assert!(json["summary"].is_null());
    }

    /// Scenario `un fichier non suivi modifié change l'empreinte`.
    #[tokio::test]
    async fn un_fichier_non_suivi_modifie_change_l_empreinte() {
        let (_tmp, health) = depot_pour_empreinte();
        let path = health.root().join("é.txt");
        std::fs::write(&path, "AAAAA").unwrap();
        let avant = health.fingerprint().await.expect("empreinte initiale");

        std::fs::write(&path, "BBBBB").unwrap();
        let apres = health.fingerprint().await.expect("empreinte modifiée");

        assert_ne!(
            avant, apres,
            "le contenu d'un fichier non suivi doit changer l'empreinte"
        );
    }

    /// Scenario `une réécriture identique d'un fichier non suivi ne change rien`.
    /// Le changement intermédiaire est un témoin : sans lui, l'assertion finale
    /// passerait aussi avec l'ancienne empreinte qui ne voit que la liste.
    #[tokio::test]
    async fn une_reecriture_identique_d_un_fichier_non_suivi_ne_change_rien() {
        let (_tmp, health) = depot_pour_empreinte();
        let path = health.root().join("meme.txt");
        std::fs::write(&path, "meme").unwrap();
        let avant = health.fingerprint().await.expect("empreinte initiale");

        std::fs::write(&path, "autre").unwrap();
        let different = health.fingerprint().await.expect("empreinte de témoin");
        assert_ne!(
            avant, different,
            "témoin : un contenu différent doit changer l'empreinte"
        );

        tokio::time::sleep(Duration::from_millis(50)).await;
        std::fs::write(&path, "meme").unwrap();
        let reecrit = health.fingerprint().await.expect("empreinte réécrite");
        assert_eq!(
            avant, reecrit,
            "des octets identiques avec une date plus récente gardent l'empreinte"
        );
    }

    /// Scenario `noms difficiles et borne de lecture` : les noms sont lus sans
    /// citation ni rognage, le gros fichier change l'empreinte et la cible du
    /// lien symbolique n'est pas lue.
    #[tokio::test]
    async fn noms_difficiles_et_borne_de_lecture() {
        let (_tmp, health) = depot_pour_empreinte();
        let root = health.root().to_path_buf();
        let difficults = ["quote\".txt", "back\\slash.txt", " leading.txt"];
        for (index, name) in difficults.iter().enumerate() {
            std::fs::write(root.join(name), format!("avant-{index}")).unwrap();
        }
        let big_len = usize::try_from(UNTRACKED_CONTENT_LIMIT + 1).unwrap();
        let big = root.join("gros.txt");
        std::fs::write(&big, vec![b'x'; big_len]).unwrap();

        let outside = tempfile::tempdir().unwrap();
        let target = outside.path().join("cible.txt");
        std::fs::write(&target, "cible avant").unwrap();
        std::os::unix::fs::symlink(&target, root.join("lien.txt")).unwrap();

        let avant = health.fingerprint().await.expect("empreinte initiale");
        let mut apres_noms = avant;
        for (index, name) in difficults.iter().enumerate() {
            std::fs::write(root.join(name), format!("apres-{index}")).unwrap();
            let apres_nom = health
                .fingerprint()
                .await
                .expect("empreinte après chaque nom difficile");
            assert_ne!(
                apres_noms, apres_nom,
                "le nom difficile {name:?} doit être vu après sa seule modification"
            );
            apres_noms = apres_nom;
        }

        std::fs::write(&big, vec![b'y'; big_len]).unwrap();
        let apres_gros = health
            .fingerprint()
            .await
            .expect("empreinte après gros fichier");
        assert_ne!(
            apres_noms, apres_gros,
            "le fichier de plus de 1 Mio doit contribuer à l'empreinte"
        );

        std::fs::write(&target, "cible après").unwrap();
        let apres_cible = health.fingerprint().await.expect("empreinte après cible");
        assert_eq!(
            apres_gros, apres_cible,
            "la cible d'un lien symbolique ne doit pas être suivie"
        );
    }

    /// Scenario `un fichier réécrit par les vérifications ne boucle pas` : le
    /// fichier de sortie est réécrit à chaque calcul, puis modifié par
    /// l'utilisateur après le calcul.
    #[tokio::test]
    async fn un_fichier_reecrit_par_les_verifications_ne_boucle_pas() {
        let (_tmp, depot) = depot_pour_empreinte();
        let root = depot.root().to_path_buf();
        let counter = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let source_counter = Arc::clone(&counter);
        let source: CheckSource = Arc::new(move |_: &[String]| {
            source_counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            vec![writer_check()]
        });
        let config = Arc::new(crate::auth::test_support::test_config(&root));
        let health = CodeHealth::with_timing(
            config,
            source,
            Duration::ZERO,
            Duration::from_millis(50),
            empty_preliminary(),
        );
        health.spawn_background();
        tokio::time::timeout(Duration::from_secs(5), async {
            while health.snapshot().report.is_none() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("premier calcul publié");

        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(
            counter.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "les réécritures du calcul ne doivent pas relancer de calcul"
        );

        std::fs::write(root.join("sortie.txt"), "modification utilisateur\n").unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(
            counter.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "seul le nom de la sortie compte : son contenu ne relance rien"
        );

        std::fs::write(root.join("autre.txt"), "autre fichier\n").unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while counter.load(std::sync::atomic::Ordering::SeqCst) < 2 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("un AUTRE fichier non suivi doit relancer un calcul");
        tokio::time::timeout(Duration::from_secs(5), async {
            while health.snapshot().phase != Phase::Fresh {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("second calcul publié");
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(
            counter.load(std::sync::atomic::Ordering::SeqCst),
            2,
            "le second calcul ne doit pas boucle sur sa propre sortie"
        );
    }

    /// Scenario `une sortie ne compte plus que par son nom` : après un calcul,
    /// modifier le contenu de la sortie est invisible, mais changer un autre
    /// fichier non suivi reste visible.
    #[tokio::test]
    async fn une_sortie_ne_compte_plus_que_par_son_nom() {
        let (_tmp, depot) = depot_pour_empreinte();
        let root = depot.root().to_path_buf();
        let config = Arc::new(crate::auth::test_support::test_config(&root));
        let source: CheckSource = Arc::new(|_: &[String]| vec![writer_check()]);
        let health = CodeHealth::with_timing(
            config,
            source,
            Duration::ZERO,
            Duration::ZERO,
            empty_preliminary(),
        );
        let initial = health
            .fingerprint_snapshot()
            .await
            .expect("empreinte initiale");
        health.compute(Some(initial)).await;
        assert!(health.snapshot().report.is_some());

        std::fs::write(root.join("sortie.txt"), "utilisateur\n").unwrap();
        let sortie = health
            .fingerprint_snapshot()
            .await
            .expect("empreinte après modification de la sortie");
        assert!(
            health.fingerprint_guard(Some(&sortie)),
            "le contenu d'une sortie reconnue ne change pas la référence"
        );

        std::fs::write(root.join("autre.txt"), "autre\n").unwrap();
        let autre = health
            .fingerprint_snapshot()
            .await
            .expect("empreinte après autre fichier");
        assert!(
            !health.fingerprint_guard(Some(&autre)),
            "un autre fichier non suivi change la référence"
        );
    }

    /// Scenario `une édition d'un fichier suivi pendant un calcul relance` :
    /// la référence conserve le diff suivi du DÉBUT, donc le sondage doit
    /// déclencher un second calcul même sans notification.
    #[tokio::test]
    async fn edition_d_un_fichier_suivi_pendant_un_calcul_relace() {
        let (_tmp, depot) = depot_pour_empreinte();
        let root = depot.root().to_path_buf();
        let control = tempfile::tempdir().unwrap();
        let lock = control.path().join("hold.lock");
        std::fs::write(&lock, "x").unwrap();
        let counter = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let source_counter = Arc::clone(&counter);
        let lock_for_source = lock.clone();
        let source: CheckSource = Arc::new(move |_: &[String]| {
            source_counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            vec![slow_check(&lock_for_source)]
        });
        let config = Arc::new(crate::auth::test_support::test_config(&root));
        let health = CodeHealth::with_timing(
            config,
            source,
            Duration::ZERO,
            Duration::ZERO,
            empty_preliminary(),
        );
        let initial = health
            .fingerprint_snapshot()
            .await
            .expect("empreinte initiale");
        let compute_health = Arc::clone(&health);
        let computation = tokio::spawn(async move {
            compute_health.compute(Some(initial)).await;
        });
        tokio::time::timeout(Duration::from_secs(5), async {
            while counter.load(std::sync::atomic::Ordering::SeqCst) == 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("calcul initial démarré");

        std::fs::write(root.join("tracked.txt"), "modifié hors outils\n").unwrap();
        std::fs::remove_file(&lock).unwrap();
        computation.await.expect("calcul initial terminé");
        assert_eq!(
            health.snapshot().phase,
            Phase::Stale,
            "une édition suivie pendant le calcul rend le rapport périmé"
        );

        let current = health
            .fingerprint_snapshot()
            .await
            .expect("empreinte après édition suivie");
        assert!(
            !health.fingerprint_guard(Some(&current)),
            "le diff suivi du début doit rester différent après l'édition"
        );
        health.cycle(Trigger::Poll).await;
        assert_eq!(
            counter.load(std::sync::atomic::Ordering::SeqCst),
            2,
            "le sondage doit relancer un calcul"
        );
    }

    /// Must `Référence après un calcul` : une empreinte de fin absente après
    /// un début valide ne doit pas présenter le rapport comme frais.
    #[test]
    fn empreinte_fin_absente_ne_est_pas_frais() {
        let start = Fingerprint {
            head: "head".to_string(),
            diff: "diff".to_string(),
            untracked: Vec::new(),
        };
        let publication = fingerprint_publication(Some(&start), None, false);
        assert!(!publication.fresh);
    }

    /// Must `Référence après un calcul` : même avec une notification pendant
    /// le calcul, les suivis viennent du début et les non-suivis de la fin.
    #[test]
    fn reference_apres_calcul_garde_suivis_du_debut_meme_avec_notification() {
        let entry = |name: &str, signature: &str| UntrackedFingerprint {
            name: PathBuf::from(name),
            signature: signature.to_string(),
        };
        let start = Fingerprint {
            head: "head-start".to_string(),
            diff: "diff-start".to_string(),
            untracked: vec![entry("sortie.txt", "avant")],
        };
        let end = Fingerprint {
            head: "head-end".to_string(),
            diff: "diff-end".to_string(),
            untracked: vec![entry("sortie.txt", "apres"), entry("autre.txt", "stable")],
        };
        let expected = Fingerprint {
            head: start.head.clone(),
            diff: start.diff.clone(),
            untracked: end.untracked.clone(),
        }
        .render(&BTreeSet::new());

        let publication = fingerprint_publication(Some(&start), Some(end), true);

        assert!(!publication.fresh);
        assert!(publication.output_files.is_empty());
        assert_eq!(publication.fingerprint.as_deref(), Some(expected.as_str()));
    }

    /// Scenario `un dépôt sans commit voit les éditions au terminal` : l'empreinte
    /// existe sans HEAD, les éditions suivies et les ajouts non suivis relancent
    /// chacun un calcul, et l'absence de changement ne relance rien.
    #[tokio::test]
    async fn un_depot_sans_commit_voit_les_editions_au_terminal() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        git_pour_empreinte(root, &["init", "-q", "-b", "main"]);
        std::fs::write(root.join("tracked.txt"), "avant\n").unwrap();
        git_pour_empreinte(root, &["add", "tracked.txt"]);
        let config = Arc::new(crate::auth::test_support::test_config(root));
        let counter = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let source_counter = Arc::clone(&counter);
        let source: CheckSource = Arc::new(move |_: &[String]| {
            source_counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Vec::new()
        });
        let health = CodeHealth::with_timing(
            config,
            source,
            Duration::ZERO,
            Duration::from_millis(50),
            empty_preliminary(),
        );
        let initial = health.fingerprint_snapshot().await;
        assert!(
            initial.is_some(),
            "un dépôt sans commit doit avoir une empreinte"
        );
        health.spawn_background();
        tokio::time::timeout(Duration::from_secs(5), async {
            while counter.load(std::sync::atomic::Ordering::SeqCst) == 0
                || health.snapshot().report.is_none()
                || health.snapshot().phase != Phase::Fresh
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("premier calcul sans commit publié");
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(
            counter.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "sans changement, le sondage ne relance pas de calcul"
        );
        assert_eq!(health.snapshot().phase, Phase::Fresh);

        std::fs::write(root.join("tracked.txt"), "apres\n").unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while counter.load(std::sync::atomic::Ordering::SeqCst) < 2
                || health.snapshot().phase != Phase::Fresh
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("l'édition suivie sans commit doit relancer un calcul");

        std::fs::write(root.join("nouveau.txt"), "nouveau\n").unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while counter.load(std::sync::atomic::Ordering::SeqCst) < 3
                || health.snapshot().phase != Phase::Fresh
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("l'ajout non suivi sans commit doit relancer un calcul");
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(
            counter.load(std::sync::atomic::Ordering::SeqCst),
            3,
            "après les deux éditions, sans nouveau changement aucun calcul"
        );
        assert_eq!(health.snapshot().phase, Phase::Fresh);
    }
}
