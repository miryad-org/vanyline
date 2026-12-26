//! Consommation d'une sandbox et espace d'un projet, construits par `app` depuis
//! Prometheus — contrat `./usage.sdd`.
//!
//! Deux routes : `GET /api/sandboxes/{name}/usage?range=1h|24h|7d` (CPU et mémoire du
//! pod de la sandbox) et `GET /api/projects/{name}/usage` (volumes projet et home).
//! Chaque sélecteur est composé avec [`Selector`], namespaces et noms tirés des CR,
//! jamais de la requête HTTP (§Must) ; le client ne fournit que la plage, restreinte à
//! `1h|24h|7d` (§Must not).

use axum::{
    Json,
    extract::{Path, Query, State},
};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;

use miryad_core::auth::AuthUser;
use miryad_core::users::resolve_user;
use vanyline_crds::{OwnerStatus, owner_namespace_name};

use crate::AppState;
use crate::api::{owners, sandboxes};
use crate::config::Config;
use crate::error::AppError;
use crate::k8s;
use crate::prometheus::{PromError, PrometheusClient, Sample, Selector, Series};

/// Durée (secondes) et pas (secondes) par plage — `usage.sdd` §Handles : « Pas : 30 s,
/// 5 min, 1 h selon la plage », dans l'ordre de `1h|24h|7d`.
const PLAGES: [(&str, i64, i64); 3] = [
    ("1h", 3_600, 30),
    ("24h", 86_400, 300),
    ("7d", SECONDES_7J, PAS_7J),
];

/// Durée de la plage `7d` et du rebours « dernière valeur sur 7 jours » (secondes).
const SECONDES_7J: i64 = 604_800;

/// Pas de la plage `7d` et du rebours (secondes) — `usage.sdd` §Handles.
const PAS_7J: i64 = 3_600;

/// Capacité par défaut du workspace projet quand la CR ne demande rien — défaut du
/// controller (`DEFAULT_WORKSPACE_SIZE`, `controller/src/project.rs`).
const DEFAUT_PROJET: &str = "10Gi";

/// Capacité par défaut du home quand l'Owner ne demande rien — défaut du controller
/// (`DEFAULT_HOME_SIZE`, `controller/src/owner.rs`).
const DEFAUT_HOME: &str = "1Gi";

/// Source des valeurs kubelet — `usage.sdd` §Returns (`source: "kubelet"`).
const KUBELET: &str = "kubelet";

/// Source des métriques publiées par la sandbox — `usage.sdd` §Returns
/// (`source: "sandbox"`).
const SANDBOX: &str = "sandbox";

/// Paramètres de requête de `GET /api/sandboxes/{name}/usage` — `range` restreint à
/// `1h|24h|7d` (défaut `1h`) ; rien d'autre n'est accepté (`usage.sdd` §Must not).
#[derive(Debug, Deserialize)]
pub struct FiltresPlage {
    /// Plage demandée (`1h`, `24h` ou `7d`).
    pub range: Option<String>,
}

/// Volume d'un projet ou d'un home — `usage.sdd` §Returns. `used_bytes: null` quand
/// aucune série (jamais 0) ; `source` distingue les métriques du kubelet de celles de
/// la sandbox.
#[derive(Debug, Clone, PartialEq)]
struct Volume {
    /// Octets utilisés (`null` : aucune série).
    used_bytes: Option<f64>,
    /// Capacité demandée en octets (`null` : quantité illisible ou absente).
    capacity_bytes: Option<f64>,
    /// Source des valeurs : `"kubelet"`, `"sandbox"` ou `null`.
    source: Option<&'static str>,
    /// Date de mesure (rfc3339) du rebours 7 jours, `null` sinon — `usage.sdd` §Handles.
    measured_at: Option<String>,
    /// Vrai si une sandbox du projet n'a pas de série — `usage.sdd` §Handles.
    partial: bool,
}

/// Entrées de volumes, extraites des CR par les handlers (`usage.sdd` §Must : namespaces
/// et noms tirés des CR, jamais de la requête HTTP).
struct VolumesEntrees {
    /// Namespace de l'Owner (CR).
    namespace: String,
    /// PVC workspace du projet (`ProjectStatus.pvc_name`).
    pvc_projet: Option<String>,
    /// Capacité du projet en octets (demande de la CR, sinon défaut du controller).
    capacite_projet: Option<u64>,
    /// PVC home de l'Owner (`OwnerStatus.pvc_name`).
    pvc_home: Option<String>,
    /// Capacité du home en octets.
    capacite_home: Option<u64>,
    /// Pods des sandboxes du projet (`sandbox-<nom>`, nommage du controller).
    pods: Vec<String>,
}

/// Durée (secondes) et pas (secondes) d'une plage — `usage.sdd` §Handles. Plage
/// inconnue (y compris vide après `trim`) : `VNL-APP-USG-001` (§Raises). Défaut `1h`.
fn plage(range: Option<&str>) -> Result<(i64, i64), AppError> {
    let demandee = range
        .map(str::trim)
        .filter(|texte| !texte.is_empty())
        .unwrap_or("1h");
    for (nom, duree, pas) in PLAGES {
        if nom == demandee {
            return Ok((duree, pas));
        }
    }
    Err(AppError::UsageRangeInvalid)
}

/// `PromQL` CPU : somme de `rate(container_cpu_usage_seconds_total[5m])` des conteneurs
/// du pod, agrégats du pod exclus (`container!=""`, `container!="POD"`) — `usage.sdd`
/// §Handles.
fn expr_cpu(namespace: &str, pod: &str) -> String {
    let selecteur = Selector::new("container_cpu_usage_seconds_total")
        .eq("namespace", namespace)
        .eq("pod", pod)
        .ne("container", "")
        .ne("container", "POD");
    format!("sum(rate({selecteur}[5m]))")
}

/// `PromQL` mémoire : somme de `container_memory_working_set_bytes` des conteneurs du
/// pod, agrégats du pod exclus — `usage.sdd` §Handles.
fn expr_memoire(namespace: &str, pod: &str) -> String {
    let selecteur = Selector::new("container_memory_working_set_bytes")
        .eq("namespace", namespace)
        .eq("pod", pod)
        .ne("container", "")
        .ne("container", "POD");
    format!("sum({selecteur})")
}

/// `PromQL` des statistiques kubelet d'un PVC (`stats` : `used` ou `capacity`) —
/// `usage.sdd` §Handles (noms du PVC lus dans le statut des CR).
fn expr_kubelet(namespace: &str, pvc: &str, stats: &str) -> String {
    Selector::new(&format!("kubelet_volume_stats_{stats}_bytes"))
        .eq("namespace", namespace)
        .eq("persistentvolumeclaim", pvc)
        .to_string()
}

/// `PromQL` de l'espace utilisé selon le kubelet pour un PVC — `usage.sdd` §Handles.
fn expr_kubelet_used(namespace: &str, pvc: &str) -> String {
    expr_kubelet(namespace, pvc, "used")
}

/// `PromQL` de la capacité selon le kubelet pour un PVC — `usage.sdd` §Handles.
fn expr_kubelet_capacity(namespace: &str, pvc: &str) -> String {
    expr_kubelet(namespace, pvc, "capacity")
}

/// `PromQL` des métriques de volume d'une sandbox, zone `area`, tout le namespace
/// (home : maximum entre sandboxes) — `usage.sdd` §Handles.
fn expr_zone(namespace: &str, area: &str) -> String {
    Selector::new("vanyline_sandbox_volume_used_bytes")
        .eq("namespace", namespace)
        .eq("area", area)
        .to_string()
}

/// `PromQL` des métriques de volume d'une sandbox, toutes zones confondues — requête
/// par pod (attribution du `worktree` à la sandbox ; noms des CR, §Must).
fn expr_pod(namespace: &str, pod: &str) -> String {
    Selector::new("vanyline_sandbox_volume_used_bytes")
        .eq("namespace", namespace)
        .eq("pod", pod)
        .to_string()
}

/// `PromQL` de toutes les zones de volume du namespace (rebours 7 jours).
fn expr_zones_namespace(namespace: &str) -> String {
    Selector::new("vanyline_sandbox_volume_used_bytes")
        .eq("namespace", namespace)
        .to_string()
}

/// `PromQL` des horodatages de mesure du namespace (rebours 7 jours, `measured_at`).
fn expr_horodatage_namespace(namespace: &str) -> String {
    Selector::new("vanyline_sandbox_volume_measured_timestamp_seconds")
        .eq("namespace", namespace)
        .to_string()
}

/// Maximum des valeurs non trous d'une requête instantanée (NaN/infini : trous).
fn valeur_max(samples: &[Sample]) -> Option<f64> {
    let mut maximum: Option<f64> = None;
    for sample in samples {
        if let Some(valeur) = sample.value {
            maximum = Some(maximum.map_or(valeur, |max: f64| max.max(valeur)));
        }
    }
    maximum
}

/// Carte zone → valeur (maximum) des séries d'un pod — regroupe le résultat d'une
/// requête instantanée par label `area`.
fn zones_de(samples: &[Sample]) -> BTreeMap<String, f64> {
    let mut zones: BTreeMap<String, f64> = BTreeMap::new();
    for sample in samples {
        if let (Some(area), Some(valeur)) = (sample.labels.get("area"), sample.value) {
            zones
                .entry(area.clone())
                .and_modify(|accumulee| *accumulee = accumulee.max(valeur))
                .or_insert(valeur);
        }
    }
    zones
}

/// Somme d'une zone entre les pods (`None` si aucune sandbox ne la publie).
fn somme_zone(par_pod: &[BTreeMap<String, f64>], area: &str) -> Option<f64> {
    let valeurs: Vec<f64> = par_pod
        .iter()
        .filter_map(|zones| zones.get(area).copied())
        .collect();
    (!valeurs.is_empty()).then(|| valeurs.iter().sum())
}

/// Maximum d'une zone entre les pods (`None` si aucune sandbox ne la publie).
fn maximum_zone(par_pod: &[BTreeMap<String, f64>], area: &str) -> Option<f64> {
    par_pod
        .iter()
        .filter_map(|zones| zones.get(area).copied())
        .fold(None, |acc, valeur| {
            Some(acc.map_or(valeur, |max: f64| max.max(valeur)))
        })
}

/// Volume projet courant : somme des `worktree` + maximum `repository` + maximum
/// `cache` — `usage.sdd` §Handles. Une zone absente ne contribue pas (jamais 0) ;
/// `None` si aucune sandbox ne publie rien.
fn projet_courant(par_pod: &[BTreeMap<String, f64>]) -> Option<f64> {
    let morceaux: Vec<f64> = [
        somme_zone(par_pod, "worktree"),
        maximum_zone(par_pod, "repository"),
        maximum_zone(par_pod, "cache"),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!morceaux.is_empty()).then(|| morceaux.iter().sum())
}

/// Dernière valeur d'une série (timestamp maximal), trous exclus.
fn derniere_valeur(serie: &Series) -> Option<(i64, f64)> {
    serie
        .points
        .iter()
        .filter_map(|point| point.v.map(|valeur| (point.t, valeur)))
        .reduce(
            |gauche, droite| {
                if droite.0 >= gauche.0 { droite } else { gauche }
            },
        )
}

/// Volume projet sur une plage (rebours 7 jours) : dernière valeur par série,
/// `worktree` sommés, `repository` et `cache` maximisés — `usage.sdd` §Handles.
fn projet_sur_plage(series: &[Series]) -> Option<f64> {
    let mut par_pod: BTreeMap<&str, BTreeMap<&str, f64>> = BTreeMap::new();
    for serie in series {
        let (Some(pod), Some(area), Some((_, valeur))) = (
            serie.labels.get("pod"),
            serie.labels.get("area"),
            derniere_valeur(serie),
        ) else {
            continue;
        };
        par_pod.entry(pod).or_default().insert(area, valeur);
    }
    let cartes: Vec<BTreeMap<String, f64>> = par_pod
        .into_values()
        .map(|zones| {
            zones
                .into_iter()
                .map(|(area, valeur)| (area.to_string(), valeur))
                .collect()
        })
        .collect();
    projet_courant(&cartes)
}

/// Volume home sur une plage (rebours 7 jours) : dernière valeur des séries
/// `area="home"` — `usage.sdd` §Handles.
fn home_sur_plage(series: &[Series]) -> Option<f64> {
    let dernieres: Vec<f64> = series
        .iter()
        .filter(|serie| serie.labels.get("area").is_some_and(|area| area == "home"))
        .filter_map(derniere_valeur)
        .map(|(_, valeur)| valeur)
        .collect();
    dernieres.into_iter().reduce(f64::max)
}

/// `measured_at` du rebours : dernier horodatage de la métrique de mesure, en rfc3339
/// — `usage.sdd` §Handles.
fn mesure_7j(series_horodatages: &[Series]) -> Option<String> {
    let instants: Vec<i64> = series_horodatages
        .iter()
        .filter_map(derniere_valeur)
        .map(|(instant, _)| instant)
        .collect();
    instants.into_iter().max().map(rfc3339)
}

/// Points d'une série agrégée (`sum` : une seule série), trous exclus — `usage.sdd`
/// §Returns (`[[t, cores]]`, `[[t, bytes]]`).
fn points_de(series: &[Series]) -> Vec<(i64, f64)> {
    series.first().map_or_else(Vec::new, |serie| {
        serie
            .points
            .iter()
            .filter_map(|point| point.v.map(|valeur| (point.t, valeur)))
            .collect()
    })
}

/// RFC 3339 (UTC) de secondes epoch — `usage.sdd` §Returns (`measured_at`).
fn rfc3339(secondes: i64) -> String {
    chrono::DateTime::from_timestamp(secondes, 0)
        .map(|date| date.to_rfc3339())
        .unwrap_or_default()
}

/// Quantité Kubernetes en octets (`"10Gi"` → 10 × 2³⁰) — `usage.sdd` §Handles
/// (capacité demandée dans la CR). Suffixes binaires (`Ki`…`Ei`, ×1024ⁿ) et décimaux
/// (`k`…`E`, ×1000ⁿ) ; illisible ⇒ `None` (capacité `null`, jamais devinée).
fn octets_de_quantite(texte: &str) -> Option<u64> {
    let texte = texte.trim();
    let coupe = texte
        .find(|caractere: char| !caractere.is_ascii_digit())
        .unwrap_or(texte.len());
    let (mantisse, suffixe) = texte.split_at(coupe);
    let nombre: u64 = mantisse.parse().ok()?;
    let multiplicateur: u64 = match suffixe {
        "" => 1,
        "k" | "K" => 1_000,
        "M" => 1_000_000,
        "G" => 1_000_000_000,
        "T" => 1_000_000_000_000,
        "P" => 1_000_000_000_000_000,
        "E" => 1_000_000_000_000_000_000,
        "Ki" => 1_024,
        "Mi" => 1_048_576,
        "Gi" => 1_073_741_824,
        "Ti" => 1_099_511_627_776,
        "Pi" => 1_125_899_906_842_624,
        "Ei" => 1_152_921_504_606_846_976,
        _ => return None,
    };
    nombre.checked_mul(multiplicateur)
}

/// Conversion `u64` → `f64` pour le JSON : octets comptés, perte de précision au-delà
/// de 2⁵³ théorique (même patron assumé que `app/src/metrics.rs`).
#[allow(clippy::cast_precision_loss)] // usage.sdd : octets en nombres JSON.
fn en_f64(nombre: u64) -> f64 {
    nombre as f64
}

/// Capacité en octets : taille demandée dans la CR, sinon défaut du controller —
/// `usage.sdd` §Handles. Une quantité posée mais illisible vaut `null` (le défaut ne
/// la remplace pas).
fn capacite(demande: Option<&str>, defaut: &str) -> Option<u64> {
    octets_de_quantite(demande.unwrap_or(defaut))
}

/// Namespace de l'Owner — du CR (`OwnerStatus.namespace`, §Must), sinon calculé depuis
/// le namespace d'application (`owner_namespace_name`). Non résoluble ⇒ `VNL-INT-001`.
fn namespace_owner(
    config: &Config,
    status: Option<&OwnerStatus>,
    owner: &str,
) -> Result<String, AppError> {
    if let Some(namespace) = status.and_then(|statut| statut.namespace.as_deref()) {
        return Ok(namespace.to_string());
    }
    let application = config.k8s_namespace.as_deref().ok_or_else(|| {
        AppError::InternalError(
            "namespace de l'Owner non résoluble : ni statut de CR ni namespace d'application configuré"
                .to_string(),
        )
    })?;
    owner_namespace_name(application, owner).map_err(AppError::K8sApiError)
}

/// Panne Prometheus ⇒ `VNL-APP-USG-002` (502), panne complète consignée (`PromError`
/// ne porte ni URL ni corps).
fn panne_prom(erreur: &PromError) -> AppError {
    tracing::warn!("Prometheus en panne pour les routes d'usage: {erreur}");
    AppError::UsagePrometheusUnavailable
}

/// Secondes epoch courantes.
fn maintenant() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|duree| i64::try_from(duree.as_secs()).ok())
        .unwrap_or(0)
}

/// Valeurs kubelet d'un PVC (requête instantanée) : `(utilisé, capacité)` si la série
/// `used` est présente, `None` sinon — l'appelant replie sur les métriques sandbox.
/// La capacité vient de la série kubelet si elle existe, sinon `None` (l'appelant
/// retombe sur la demande de la CR) — `usage.sdd` §Handles.
async fn kubelet(
    prom: &PrometheusClient,
    namespace: &str,
    pvc: Option<&str>,
) -> Result<Option<(f64, Option<f64>)>, AppError> {
    let Some(pvc) = pvc else {
        return Ok(None); // Pas de PVC au statut de la CR : aucune requête kubelet.
    };
    let used = prom
        .instant(&expr_kubelet_used(namespace, pvc))
        .await
        .map_err(|erreur| panne_prom(&erreur))?;
    let Some(utilise) = valeur_max(&used) else {
        return Ok(None); // Pas de série courante : repli sandbox.
    };
    let capacity = prom
        .instant(&expr_kubelet_capacity(namespace, pvc))
        .await
        .map_err(|erreur| panne_prom(&erreur))?;
    Ok(Some((utilise, valeur_max(&capacity))))
}

/// Rebour « dernière valeur sur 7 jours » : requêtes de plage namespace-wide des
/// zones d'usage et des horodatages de mesure — `usage.sdd` §Handles.
async fn rebours_7j(
    prom: &PrometheusClient,
    namespace: &str,
    maintenant: i64,
) -> Result<(Vec<Series>, Vec<Series>), AppError> {
    let debut = maintenant.saturating_sub(SECONDES_7J);
    let used = prom
        .range(&expr_zones_namespace(namespace), debut, maintenant, PAS_7J)
        .await
        .map_err(|erreur| panne_prom(&erreur))?;
    let horodatages = prom
        .range(
            &expr_horodatage_namespace(namespace),
            debut,
            maintenant,
            PAS_7J,
        )
        .await
        .map_err(|erreur| panne_prom(&erreur))?;
    Ok((used, horodatages))
}

/// CPU et mémoire d'une sandbox depuis Prometheus (deux requêtes de plage, points
/// sans trous) — `usage.sdd` §Returns.
async fn contenus_sandbox(
    prom: &PrometheusClient,
    namespace: &str,
    pod: &str,
    maintenant: i64,
    duree: i64,
    pas: i64,
) -> Result<(Vec<(i64, f64)>, Vec<(i64, f64)>), AppError> {
    let debut = maintenant.saturating_sub(duree);
    let cpu = prom
        .range(&expr_cpu(namespace, pod), debut, maintenant, pas)
        .await
        .map_err(|erreur| panne_prom(&erreur))?;
    let memoire = prom
        .range(&expr_memoire(namespace, pod), debut, maintenant, pas)
        .await
        .map_err(|erreur| panne_prom(&erreur))?;
    Ok((points_de(&cpu), points_de(&memoire)))
}

/// Volumes projet et home depuis Prometheus — `usage.sdd` §Handles : kubelet d'abord
/// (noms de PVC lus dans le statut des CR), sinon métriques sandbox ; aucune sandbox
/// active ⇒ dernière valeur sur 7 jours avec `measured_at` ; rien ⇒ `used_bytes: null`,
/// jamais 0.
async fn volumes(
    prom: &PrometheusClient,
    entrees: &VolumesEntrees,
    maintenant: i64,
) -> Result<(Volume, Volume), AppError> {
    // 1. Kubelet (source prioritaire) : séries `used`/`capacity` des PVC du statut.
    let mut projet = match kubelet(prom, &entrees.namespace, entrees.pvc_projet.as_deref()).await? {
        Some((utilise, capacity)) => Volume {
            used_bytes: Some(utilise),
            capacity_bytes: capacity,
            source: Some(KUBELET),
            measured_at: None,
            partial: false,
        },
        None => Volume {
            used_bytes: None,
            capacity_bytes: None,
            source: None,
            measured_at: None,
            partial: false,
        },
    };
    let mut home = match kubelet(prom, &entrees.namespace, entrees.pvc_home.as_deref()).await? {
        Some((utilise, capacity)) => Volume {
            used_bytes: Some(utilise),
            capacity_bytes: capacity,
            source: Some(KUBELET),
            measured_at: None,
            partial: false,
        },
        None => Volume {
            used_bytes: None,
            capacity_bytes: None,
            source: None,
            measured_at: None,
            partial: false,
        },
    };

    // 2. Repli sandbox : une requête par pod du projet (attribution des zones côté
    // app), une requête `area="home"` pour le home (maximum, jamais une somme).
    let mut sans_serie = false;
    if projet.used_bytes.is_none() {
        let mut par_pod: Vec<BTreeMap<String, f64>> = Vec::new();
        for pod in &entrees.pods {
            let samples = prom
                .instant(&expr_pod(&entrees.namespace, pod))
                .await
                .map_err(|erreur| panne_prom(&erreur))?;
            sans_serie = sans_serie || samples.is_empty();
            par_pod.push(zones_de(&samples));
        }
        projet = Volume {
            used_bytes: projet_courant(&par_pod),
            capacity_bytes: entrees.capacite_projet.map(en_f64),
            source: Some(SANDBOX),
            measured_at: None,
            partial: sans_serie,
        };
    }
    if home.used_bytes.is_none() {
        let samples = prom
            .instant(&expr_zone(&entrees.namespace, "home"))
            .await
            .map_err(|erreur| panne_prom(&erreur))?;
        home = Volume {
            used_bytes: valeur_max(&samples),
            capacity_bytes: entrees.capacite_home.map(en_f64),
            source: Some(SANDBOX),
            measured_at: None,
            partial: false,
        };
    }

    // 3. Rebours « dernière valeur sur 7 jours » pour tout volume replié sans série
    // courante ; `measured_at` uniquement sur ce chemin.
    if projet.used_bytes.is_none() || home.used_bytes.is_none() {
        let (used, horodatages) = rebours_7j(prom, &entrees.namespace, maintenant).await?;
        let mesuree = mesure_7j(&horodatages);
        if projet.used_bytes.is_none()
            && let Some(utilise) = projet_sur_plage(&used)
        {
            projet = Volume {
                used_bytes: Some(utilise),
                capacity_bytes: projet.capacity_bytes,
                source: Some(SANDBOX),
                measured_at: mesuree.clone(),
                partial: projet.partial,
            };
        }
        if home.used_bytes.is_none()
            && let Some(utilise) = home_sur_plage(&used)
        {
            home = Volume {
                used_bytes: Some(utilise),
                capacity_bytes: home.capacity_bytes,
                source: Some(SANDBOX),
                measured_at: mesuree,
                partial: false,
            };
        }
    }
    Ok((projet, home))
}

/// JSON d'un volume — `usage.sdd` §Returns.
fn volume_vers_json(volume: &Volume) -> serde_json::Value {
    json!({
        "used_bytes": volume.used_bytes,
        "capacity_bytes": volume.capacity_bytes,
        "source": volume.source,
        "measured_at": volume.measured_at,
        "partial": volume.partial,
    })
}

/// JSON d'une série de points (`[[t, valeur]]`) — `usage.sdd` §Returns.
fn points_vers_json(points: &[(i64, f64)]) -> Vec<serde_json::Value> {
    points
        .iter()
        .map(|(instant, valeur)| json!([instant, valeur]))
        .collect()
}

/// `GET /api/sandboxes/{name}/usage?range=1h|24h|7d` — CPU et mémoire d'une sandbox
/// (`usage.sdd` §Exposes). Sans Prometheus configuré : `200 {"enabled": false}`.
///
/// # Errors
/// `VNL-APP-USG-001` (plage inconnue), erreurs de portée (403/404 — même chaîne que
/// `./sandboxes.sdd`), client K8s indisponible, `VNL-APP-USG-002` (panne Prometheus).
pub async fn sandbox_usage(
    State(state): State<AppState>,
    user: AuthUser,
    Path(name): Path<String>,
    Query(filtres): Query<FiltresPlage>,
) -> Result<Json<serde_json::Value>, AppError> {
    // Prometheus non configuré : route désactivée, sans contrôle d'accès ni requête
    // (`usage.sdd` §Returns : « Sans Prometheus configuré : 200 {"enabled": false} »).
    let Some(prom) = PrometheusClient::from_config(&state.config) else {
        return Ok(Json(json!({ "enabled": false })));
    };
    // La plage du client est d'abord validée : erreur du client avant tout scoping
    // ou requête (`usage.sdd` §Raises).
    let (duree, pas) = plage(filtres.range.as_deref())?;
    // Chaîne de scoping complète AVANT toute requête à Prometheus (`usage.sdd`
    // §Handles) : hors de portée, même réponse qu'une entité inexistante.
    let (owner, client) =
        sandboxes::scope_owned_sandbox(&state, &user.subject, user.email.as_deref(), &name).await?;
    let owner_cr = client.get_owner(&owner).await?;
    let namespace = namespace_owner(&state.config, owner_cr.status.as_ref(), &owner)?;
    // Pod du controller : `sandbox-<nom>` (`controller/src/sandbox.rs`, `pod_name`).
    let pod = format!("sandbox-{name}");
    let (cpu, memoire) =
        contenus_sandbox(&prom, &namespace, &pod, maintenant(), duree, pas).await?;
    Ok(Json(json!({
        "enabled": true,
        "cpu": points_vers_json(&cpu),
        "memory": points_vers_json(&memoire),
    })))
}

/// `GET /api/projects/{name}/usage` — volumes projet et home (`usage.sdd` §Exposes).
/// Sans Prometheus configuré : `200 {"enabled": false}`.
///
/// # Errors
/// Erreurs de portée (403/404 — même chaîne que `./projects.sdd`), client K8s
/// indisponible, `VNL-APP-USG-002` (panne Prometheus).
pub async fn project_usage(
    State(state): State<AppState>,
    user: AuthUser,
    Path(name): Path<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    let Some(prom) = PrometheusClient::from_config(&state.config) else {
        return Ok(Json(json!({ "enabled": false })));
    };
    // Même chaîne utilisateur → Owner → projet que `./projects.sdd` §get_project.
    let principal_user = resolve_user(&state.auth.db, &user.subject, user.email.as_deref())
        .await
        .map_err(AppError::from)?;
    let Some(owner) = owners::resolve_owner_name(&state, principal_user.id).await? else {
        return Err(AppError::Forbidden);
    };
    let client = k8s::client(&state).await?;
    let cr_projet = client.get_project(&owner, &name).await?;
    if cr_projet.spec.owner != owner {
        return Err(AppError::Forbidden);
    }
    let owner_cr = client.get_owner(&owner).await?;
    let namespace = namespace_owner(&state.config, owner_cr.status.as_ref(), &owner)?;
    // Pods des sandboxes du projet : noms de CR uniquement (§Must), jamais la
    // requête HTTP ; nommage `sandbox-<nom>` du controller.
    let pods: Vec<String> = client
        .list_sandboxes(&owner)
        .await?
        .iter()
        .filter(|sandbox| sandbox.spec.project == name)
        .filter_map(|sandbox| {
            sandbox
                .metadata
                .name
                .as_deref()
                .map(|nom| format!("sandbox-{nom}"))
        })
        .collect();
    let entrees = VolumesEntrees {
        namespace,
        pvc_projet: cr_projet
            .status
            .as_ref()
            .and_then(|statut| statut.pvc_name.clone()),
        capacite_projet: capacite(cr_projet.spec.storage_size.as_deref(), DEFAUT_PROJET),
        pvc_home: owner_cr
            .status
            .as_ref()
            .and_then(|statut| statut.pvc_name.clone()),
        capacite_home: capacite(owner_cr.spec.home_size.as_deref(), DEFAUT_HOME),
        pods,
    };
    let (projet, home) = volumes(&prom, &entrees, maintenant()).await?;
    Ok(Json(json!({
        "enabled": true,
        "project": volume_vers_json(&projet),
        "home": volume_vers_json(&home),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{StatusCode, Uri};
    use axum::response::IntoResponse;
    use axum::routing::post;
    use axum::{Json, Router};
    use percent_encoding::percent_decode_str;
    use std::sync::{Arc, Mutex, PoisonError};

    use crate::prometheus::Point;

    // ── Harnais : Prometheus simulé ──

    /// Réponse vector vide (succès sans série) — défaut des requêtes non routées.
    const VECTOR_VIDE: &str = r#"{"status":"success","data":{"resultType":"vector","result":[]}}"#;

    #[derive(Clone)]
    struct EtatPrometheus {
        reponses: BTreeMap<String, String>,
        requetes: Arc<Mutex<Vec<(String, String)>>>,
    }

    /// Prometheus simulé : répond par requête EXACTEMENT identique (défaut : vector
    /// vide), capture `(chemin, requête décodée)`.
    struct PrometheusSimule {
        url: String,
        requetes: Arc<Mutex<Vec<(String, String)>>>,
    }

    impl PrometheusSimule {
        fn requetes(&self) -> Vec<(String, String)> {
            self.requetes
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }
    }

    async fn servir_prometheus(
        State(etat): State<EtatPrometheus>,
        uri: Uri,
        corps: String,
    ) -> axum::response::Response {
        let requete = decode_champ(&corps, "query").unwrap_or_default();
        etat.requetes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((uri.path().to_string(), requete.clone()));
        let reponse = etat
            .reponses
            .get(&requete)
            .cloned()
            .unwrap_or_else(|| VECTOR_VIDE.to_string());
        (StatusCode::OK, reponse).into_response()
    }

    async fn demarrer_prometheus(reponses: Vec<(String, String)>) -> PrometheusSimule {
        let requetes: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let app = Router::new()
            .route("/{*path}", post(servir_prometheus))
            .with_state(EtatPrometheus {
                reponses: reponses.into_iter().collect(),
                requetes: Arc::clone(&requetes),
            });
        let ecouteur = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("un port local se lie");
        let adresse = ecouteur
            .local_addr()
            .expect("un listener lié a une adresse");
        tokio::spawn(async move {
            axum::serve(ecouteur, app)
                .await
                .expect("le serveur simulé répond");
        });
        PrometheusSimule {
            url: format!("http://{adresse}"),
            requetes,
        }
    }

    /// Serveur répondant 500 à toute requête : la panne Prometheus des handlers.
    async fn demarrer_prometheus_500() -> String {
        let app = Router::new().route(
            "/{*path}",
            post(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "{}") }),
        );
        let ecouteur = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("un port local se lie");
        let adresse = ecouteur
            .local_addr()
            .expect("un listener lié a une adresse");
        tokio::spawn(async move {
            axum::serve(ecouteur, app)
                .await
                .expect("le serveur simulé répond");
        });
        format!("http://{adresse}")
    }

    /// Champ d'un corps de formulaire urlencodé, décodé (le client encode tout sauf
    /// les caractères alphanumériques).
    fn decode_champ(corps: &str, cle: &str) -> Option<String> {
        for paire in corps.split('&') {
            if let Some((nom, valeur)) = paire.split_once('=')
                && nom == cle
            {
                return Some(percent_decode_str(valeur).decode_utf8_lossy().into_owned());
            }
        }
        None
    }

    /// Corps d'une requête instantanée : une série par `(labels bruts, t, valeur)`.
    fn vector(entries: &[(&str, i64, &str)]) -> String {
        let resultats: Vec<String> = entries
            .iter()
            .map(|(labels, t, valeur)| {
                format!(r#"{{"metric":{{{labels}}},"value":[{t},"{valeur}"]}}"#)
            })
            .collect();
        format!(
            r#"{{"status":"success","data":{{"resultType":"vector","result":[{}]}}}}"#,
            resultats.join(",")
        )
    }

    /// Corps d'une requête de plage : une série par `(labels bruts, points)`.
    fn matrix(entries: &[(&str, &[(i64, &str)])]) -> String {
        let resultats: Vec<String> = entries
            .iter()
            .map(|(labels, points)| {
                let valeurs: Vec<String> = points
                    .iter()
                    .map(|(t, valeur)| format!("[{t},\"{valeur}\"]"))
                    .collect();
                format!(
                    r#"{{"metric":{{{labels}}},"values":[{}]}}"#,
                    valeurs.join(",")
                )
            })
            .collect();
        format!(
            r#"{{"status":"success","data":{{"resultType":"matrix","result":[{}]}}}}"#,
            resultats.join(",")
        )
    }

    /// `Config` complète avec les deux champs paramétrables par les tests
    /// (littéral complet au motif des autres modules — `./sandboxes.rs`).
    fn config_test(prometheus_url: Option<&str>, k8s_namespace: Option<&str>) -> Config {
        Config {
            oidc_issuer_url: "https://issuer.example.com".to_string(),
            oidc_client_id: "client-id".to_string(),
            oidc_client_secret: "client-secret".to_string(),
            oidc_redirect_url: "https://app.example.com/callback".to_string(),
            oidc_scopes: vec![],
            oidc_ca_cert: None,
            oidc_connect_timeout: std::time::Duration::from_secs(5),
            oidc_timeout: std::time::Duration::from_secs(15),
            cookie_secret: "0".repeat(64),
            database_url: "postgres://localhost/test".to_string(),
            listen_addr: "0.0.0.0:8080".to_string(),
            static_dir: "./static".to_string(),
            k8s_namespace: k8s_namespace.map(str::to_string),
            application_name: None,
            default_home_storage_class: None,
            default_home_access_mode: None,
            default_project_storage_class: None,
            default_project_access_mode: None,
            restate_admin_url: None,
            restate_ingress_url: None,
            workflow_listen: "0.0.0.0:9080".to_string(),
            workflow_deployment_url: None,
            subagent_max_secs: 2700,
            widget_max_duration: std::time::Duration::from_secs(300),
            widget_max_operations: 0,
            widget_max_result_bytes: 1_048_576,
            metrics_listen: "0.0.0.0:9090".to_string(),
            prometheus_url: prometheus_url.map(str::to_string),
            prometheus_tenant: None,
            prometheus_token: None,
            prometheus_username: None,
            prometheus_password: None,
        }
    }

    /// État de test branché sur une vraie base (migrations appliquées) — mêmes
    /// conventions que `./sandboxes.rs`.
    fn test_state(db: sea_orm::DatabaseConnection, prometheus_url: Option<&str>) -> AppState {
        AppState {
            config: config_test(prometheus_url, None),
            cookie_key: cookie::Key::from(&[0u8; 64]),
            k8s: Arc::new(tokio::sync::Mutex::new(None)),
            auth: crate::auth::test_support::test_auth_state_with_db(db),
            shared_sandbox_state: crate::ws::sandbox_state::SharedState::new(),
            workflow: None,
            feeds: None,
            widgets: crate::widgets::runtime::WidgetRuntime::pour_tests(),
        }
    }

    fn test_user() -> AuthUser {
        AuthUser {
            subject: "alice".to_string(),
            email: Some("alice@example.com".to_string()),
            id_token: "id-token-utilisateur".to_string(),
        }
    }

    fn entrees_test(pods: &[&str]) -> VolumesEntrees {
        VolumesEntrees {
            namespace: "vnl-alice".to_string(),
            pvc_projet: Some("workspace-p1".to_string()),
            capacite_projet: Some(10_737_418_240),
            pvc_home: Some("home-alice".to_string()),
            capacite_home: Some(1_073_741_824),
            pods: pods.iter().map(ToString::to_string).collect(),
        }
    }

    fn labels_paires(paires: &[(&str, &str)]) -> BTreeMap<String, String> {
        paires
            .iter()
            .map(|(cle, valeur)| (cle.to_string(), valeur.to_string()))
            .collect()
    }

    fn serie(labels: &[(&str, &str)], points: &[(i64, Option<f64>)]) -> Series {
        Series {
            labels: labels_paires(labels),
            points: points.iter().map(|(t, v)| Point { t: *t, v: *v }).collect(),
        }
    }

    fn zones_from(paires: &[(&str, f64)]) -> BTreeMap<String, f64> {
        paires
            .iter()
            .map(|(area, valeur)| (area.to_string(), *valeur))
            .collect()
    }

    // ── Plage et expressions ──

    /// `usage.sdd` §Handles : pas 30 s / 5 min / 1 h selon la plage ; §Raises : plage
    /// inconnue ⇒ `VNL-APP-USG-001` ; défaut `1h`.
    #[test]
    fn plage_restreinte_aux_trois_plages() {
        assert_eq!(plage(None).expect("défaut"), (3_600, 30));
        assert_eq!(plage(Some("1h")).expect("1h"), (3_600, 30));
        assert_eq!(plage(Some(" 24h ")).expect("trim"), (86_400, 300));
        assert_eq!(plage(Some("7d")).expect("7d"), (604_800, 3_600));
        assert_eq!(plage(Some("")).expect("vide = défaut"), (3_600, 30));
        assert!(matches!(
            plage(Some("3h")),
            Err(AppError::UsageRangeInvalid)
        ));
        assert!(matches!(
            plage(Some("1H")),
            Err(AppError::UsageRangeInvalid)
        ));
        assert!(matches!(
            plage(Some("1h30m")),
            Err(AppError::UsageRangeInvalid)
        ));
    }

    /// `usage.sdd` §Handles : CPU et mémoire du pod, agrégats du pod exclus
    /// (`container!=""`, `container!="POD"`), namespaces et noms posés en labels.
    #[test]
    fn expressions_cpu_et_memoire_excluent_les_agregats_du_pod() {
        assert_eq!(
            expr_cpu("vnl-alice", "sandbox-sb-a"),
            "sum(rate(container_cpu_usage_seconds_total{namespace=\"vnl-alice\",pod=\"sandbox-sb-a\",container!=\"\",container!=\"POD\"}[5m]))"
        );
        assert_eq!(
            expr_memoire("vnl-alice", "sandbox-sb-a"),
            "sum(container_memory_working_set_bytes{namespace=\"vnl-alice\",pod=\"sandbox-sb-a\",container!=\"\",container!=\"POD\"})"
        );
    }

    /// `usage.sdd` §Handles : kubelet du PVC (noms lus dans le statut des CR) et
    /// métriques sandbox par zone / par pod / namespace.
    #[test]
    fn expressions_volume_kubelet_et_sandbox() {
        assert_eq!(
            expr_kubelet_used("vnl-alice", "workspace-p1"),
            "kubelet_volume_stats_used_bytes{namespace=\"vnl-alice\",persistentvolumeclaim=\"workspace-p1\"}"
        );
        assert_eq!(
            expr_kubelet_capacity("vnl-alice", "workspace-p1"),
            "kubelet_volume_stats_capacity_bytes{namespace=\"vnl-alice\",persistentvolumeclaim=\"workspace-p1\"}"
        );
        assert_eq!(
            expr_zone("vnl-alice", "home"),
            "vanyline_sandbox_volume_used_bytes{namespace=\"vnl-alice\",area=\"home\"}"
        );
        assert_eq!(
            expr_pod("vnl-alice", "sandbox-sb-a"),
            "vanyline_sandbox_volume_used_bytes{namespace=\"vnl-alice\",pod=\"sandbox-sb-a\"}"
        );
        assert_eq!(
            expr_zones_namespace("vnl-alice"),
            "vanyline_sandbox_volume_used_bytes{namespace=\"vnl-alice\"}"
        );
        assert_eq!(
            expr_horodatage_namespace("vnl-alice"),
            "vanyline_sandbox_volume_measured_timestamp_seconds{namespace=\"vnl-alice\"}"
        );
    }

    // ── Quantités, dates, agrégats purs ──

    /// `usage.sdd` §Handles : capacité = taille demandée dans la CR ; quantité
    /// illisible ⇒ `null` (jamais devinée).
    #[test]
    fn quantites_kubernetes_en_octets() {
        assert_eq!(octets_de_quantite("10Gi"), Some(10_737_418_240));
        assert_eq!(octets_de_quantite("1Gi"), Some(1_073_741_824));
        assert_eq!(octets_de_quantite("500Mi"), Some(524_288_000));
        assert_eq!(octets_de_quantite("2Ti"), Some(2_199_023_255_552));
        assert_eq!(octets_de_quantite("1Ei"), Some(1_152_921_504_606_846_976));
        assert_eq!(octets_de_quantite("100"), Some(100));
        assert_eq!(octets_de_quantite("1k"), Some(1_000));
        assert_eq!(octets_de_quantite("1M"), Some(1_000_000));
        assert_eq!(octets_de_quantite("3G"), Some(3_000_000_000));
        assert_eq!(octets_de_quantite("abc"), None);
        assert_eq!(octets_de_quantite(""), None);
        assert_eq!(octets_de_quantite("10Xi"), None);
        assert_eq!(octets_de_quantite("1.5Gi"), None);
    }

    /// `usage.sdd` §Handles : la CR d'abord, le défaut du controller (`10Gi`/`1Gi`)
    /// quand elle ne demande rien ; une quantité posée mais illisible vaut `null`.
    #[test]
    fn capacite_prend_la_cr_puis_le_defaut() {
        assert_eq!(capacite(Some("8Gi"), "10Gi"), Some(8_589_934_592));
        assert_eq!(capacite(None, "10Gi"), Some(10_737_418_240));
        assert_eq!(capacite(Some("illisible"), "1Gi"), None);
    }

    /// `usage.sdd` §Returns : `measured_at` en rfc3339.
    #[test]
    fn rfc3339_depuis_des_secondes_epoch() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00+00:00");
        assert_eq!(rfc3339(1_600_000_000), "2020-09-13T12:26:40+00:00");
    }

    /// `usage.sdd` §Must : namespace du CR d'abord, sinon calculé depuis le namespace
    /// d'application ; non résoluble ⇒ erreur interne.
    #[test]
    fn namespace_owner_tire_du_status_du_cr() {
        let config = config_test(None, None);
        let status = OwnerStatus {
            namespace: Some("vnl-alice".to_string()),
            ..OwnerStatus::default()
        };
        assert_eq!(
            namespace_owner(&config, Some(&status), "alice").expect("résolu du CR"),
            "vnl-alice"
        );
    }

    #[test]
    fn namespace_owner_calcule_sans_status() {
        let config = config_test(None, Some("vnl-app"));
        assert_eq!(
            namespace_owner(&config, None, "alice").expect("calculé"),
            "vnl-app-alice"
        );
    }

    #[test]
    fn namespace_owner_non_resolvable_est_une_erreur_interne() {
        let config = config_test(None, None);
        let err = namespace_owner(&config, None, "alice").expect_err("ni status ni namespace");
        assert!(matches!(err, AppError::InternalError(_)), "{err:?}");
    }

    /// Agrégats : maximum sur les séries instantanées, regroupement par zone, somme
    /// des `worktree` + maximums — `usage.sdd` §Handles.
    #[test]
    fn valeur_max_ignore_les_trous() {
        let samples = vec![
            Sample {
                labels: BTreeMap::new(),
                value: Some(2.0),
            },
            Sample {
                labels: BTreeMap::new(),
                value: None,
            },
            Sample {
                labels: BTreeMap::new(),
                value: Some(5.0),
            },
        ];
        assert_eq!(valeur_max(&samples), Some(5.0));
        assert_eq!(valeur_max(&[]), None);
    }

    #[test]
    fn zones_de_groupe_par_area_au_maximum() {
        let samples = vec![
            Sample {
                labels: labels_paires(&[("area", "worktree")]),
                value: Some(1.0),
            },
            Sample {
                labels: labels_paires(&[("area", "worktree")]),
                value: Some(3.0),
            },
            Sample {
                labels: labels_paires(&[("area", "cache")]),
                value: Some(2.0),
            },
            Sample {
                labels: BTreeMap::new(),
                value: Some(9.0),
            },
        ];
        let zones = zones_de(&samples);
        assert_eq!(zones.get("worktree"), Some(&3.0), "maximum par zone");
        assert_eq!(zones.get("cache"), Some(&2.0));
        assert_eq!(zones.len(), 2, "une série sans zone est ignorée");
    }

    #[test]
    fn projet_courant_somme_worktrees_et_maximums() {
        let par_pod = vec![
            zones_from(&[("worktree", 1.0), ("repository", 5.0)]),
            zones_from(&[("worktree", 2.0), ("cache", 3.0)]),
        ];
        assert_eq!(
            projet_courant(&par_pod),
            Some(11.0),
            "1+2 worktree, 5 repository, 3 cache"
        );
        assert_eq!(projet_courant(&[]), None, "aucune sandbox");
        assert_eq!(
            projet_courant(&[BTreeMap::new()]),
            None,
            "sandbox sans aucune série"
        );
    }

    #[test]
    fn derniere_valeur_prend_le_dernier_point_non_trou() {
        let avec_trou = serie(&[], &[(10, Some(1.0)), (20, None), (30, Some(3.0))]);
        assert_eq!(derniere_valeur(&avec_trou), Some((30, 3.0)));
        let tout_trou = serie(&[], &[(1, None)]);
        assert_eq!(derniere_valeur(&tout_trou), None);
    }

    /// `usage.sdd` §Handles : rebours 7 jours — dernière valeur par série (trou exclu),
    /// `worktree` sommés, `repository`/`cache` maximisés, `measured_at` rfc3339.
    #[test]
    fn agregats_sur_plage_7j() {
        let used = vec![
            serie(&[("area", "home")], &[(10, Some(7.0)), (20, None)]),
            serie(
                &[("area", "worktree"), ("pod", "sandbox-sb-a")],
                &[(10, Some(1.0))],
            ),
            serie(
                &[("area", "repository"), ("pod", "sandbox-sb-a")],
                &[(10, Some(5.0))],
            ),
            serie(
                &[("area", "cache"), ("pod", "sandbox-sb-a")],
                &[(10, Some(3.0))],
            ),
        ];
        assert_eq!(home_sur_plage(&used), Some(7.0), "dernière valeur non trou");
        assert_eq!(projet_sur_plage(&used), Some(9.0), "1 + 5 + 3");
        let horodatages = vec![serie(
            &[("area", "home")],
            &[(1_600_000_000, Some(1_600_000_000.0))],
        )];
        assert_eq!(
            mesure_7j(&horodatages).as_deref(),
            Some("2020-09-13T12:26:40+00:00")
        );
        assert_eq!(home_sur_plage(&[]), None);
        assert_eq!(projet_sur_plage(&[]), None);
        assert_eq!(mesure_7j(&[]), None);
    }

    #[test]
    fn points_de_prend_la_premiere_serie_sans_trous() {
        let series = vec![serie(&[], &[(1, Some(1.5)), (2, None), (3, Some(3.5))])];
        assert_eq!(points_de(&series), vec![(1, 1.5), (3, 3.5)]);
        assert_eq!(points_de(&[]), Vec::<(i64, f64)>::new());
    }

    // ── Prometheus simulé : CPU/mémoire et volumes ──

    /// Les requêtes CPU et mémoire envoyées sont exactement les expressions composées
    /// des CR (namespace, pod, exclusions) ; les trous NaN sont exclus des points.
    #[tokio::test]
    async fn contenus_cpu_et_memoire_depuis_prometheus() {
        let cpu_attendu = "sum(rate(container_cpu_usage_seconds_total{namespace=\"vnl-alice\",pod=\"sandbox-sb-a\",container!=\"\",container!=\"POD\"}[5m]))";
        let memoire_attendu = "sum(container_memory_working_set_bytes{namespace=\"vnl-alice\",pod=\"sandbox-sb-a\",container!=\"\",container!=\"POD\"})";
        let labels = r#""namespace":"vnl-alice","pod":"sandbox-sb-a""#;
        let serveur = demarrer_prometheus(vec![
            (
                cpu_attendu.to_string(),
                matrix(&[(labels, &[(1_000, "0.5"), (1_030, "NaN")])]),
            ),
            (
                memoire_attendu.to_string(),
                matrix(&[(labels, &[(1_000, "1024"), (1_030, "2048")])]),
            ),
        ])
        .await;
        let client = PrometheusClient::from_config(&config_test(Some(&serveur.url), None))
            .expect("une URL posée rend un client");

        let (cpu, memoire) =
            contenus_sandbox(&client, "vnl-alice", "sandbox-sb-a", 1_060, 3_600, 30)
                .await
                .expect("les requêtes aboutissent");

        assert_eq!(cpu, vec![(1_000, 0.5)], "le trou NaN est exclu");
        assert_eq!(memoire, vec![(1_000, 1024.0), (1_030, 2048.0)]);
        let requetes = serveur.requetes();
        assert_eq!(requetes.len(), 2, "une requête de plage par métrique");
        assert!(
            requetes
                .iter()
                .all(|(chemin, _)| chemin == "/api/v1/query_range"),
            "deux requêtes de plage : {requetes:?}"
        );
        assert_eq!(
            requetes[0].1, cpu_attendu,
            "expression CPU envoyée telle quelle"
        );
        assert_eq!(
            requetes[1].1, memoire_attendu,
            "expression mémoire envoyée telle quelle"
        );
    }

    /// Scenario: `kubelet_prioritaire` — les deux sources présentes : valeurs du
    /// kubelet, `source: "kubelet"`, aucune requête sandbox.
    #[tokio::test]
    async fn kubelet_prioritaire() {
        let ns = "vnl-alice";
        let pvc_projet = r#""persistentvolumeclaim":"workspace-p1""#;
        let pvc_home = r#""persistentvolumeclaim":"home-alice""#;
        let serveur = demarrer_prometheus(vec![
            (
                expr_kubelet_used(ns, "workspace-p1"),
                vector(&[(pvc_projet, 1_600_000_000, "5368709120")]),
            ),
            (
                expr_kubelet_capacity(ns, "workspace-p1"),
                vector(&[(pvc_projet, 1_600_000_000, "10737418240")]),
            ),
            (
                expr_kubelet_used(ns, "home-alice"),
                vector(&[(pvc_home, 1_600_000_000, "3221225472")]),
            ),
            (
                expr_kubelet_capacity(ns, "home-alice"),
                vector(&[(pvc_home, 1_600_000_000, "1073741824")]),
            ),
        ])
        .await;
        let client = PrometheusClient::from_config(&config_test(Some(&serveur.url), None))
            .expect("une URL posée rend un client");

        let (projet, home) = volumes(&client, &entrees_test(&["sandbox-sb-a"]), 1_600_000_000)
            .await
            .expect("les requêtes aboutissent");

        assert_eq!(projet.source, Some("kubelet"));
        assert_eq!(projet.used_bytes, Some(5_368_709_120.0));
        assert_eq!(projet.capacity_bytes, Some(10_737_418_240.0));
        assert!(!projet.partial);
        assert_eq!(
            projet.measured_at, None,
            "pas de rebours : pas de measured_at"
        );
        assert_eq!(home.source, Some("kubelet"));
        assert_eq!(home.used_bytes, Some(3_221_225_472.0));
        assert_eq!(home.capacity_bytes, Some(1_073_741_824.0));
        assert!(
            serveur
                .requetes()
                .iter()
                .all(|(_, requete)| requete.contains("kubelet_volume_stats")),
            "kubelet prioritaire : aucune requête sandbox"
        );
    }

    /// Scenario: `repli_sur_la_sandbox` — pas de série kubelet, deux sandboxes dont
    /// une sans série : somme attendue, `source: "sandbox"`, `partial: true`, capacité
    /// égale à la demande du PVC.
    #[tokio::test]
    async fn repli_sur_la_sandbox() {
        let ns = "vnl-alice";
        let serveur = demarrer_prometheus(vec![
            (expr_kubelet_used(ns, "workspace-p1"), vector(&[])),
            (expr_kubelet_used(ns, "home-alice"), vector(&[])),
            (
                expr_pod(ns, "sandbox-sb-a"),
                vector(&[
                    (r#""area":"worktree""#, 1_600_000_000, "1073741824"),
                    (r#""area":"repository""#, 1_600_000_000, "2147483648"),
                    (r#""area":"cache""#, 1_600_000_000, "536870912"),
                ]),
            ),
            (expr_pod(ns, "sandbox-sb-b"), vector(&[])),
            (
                expr_zone(ns, "home"),
                vector(&[(r#""area":"home""#, 1_600_000_000, "3221225472")]),
            ),
        ])
        .await;
        let client = PrometheusClient::from_config(&config_test(Some(&serveur.url), None))
            .expect("une URL posée rend un client");

        let (projet, home) = volumes(
            &client,
            &entrees_test(&["sandbox-sb-a", "sandbox-sb-b"]),
            1_600_000_000,
        )
        .await
        .expect("les requêtes aboutissent");

        // somme des worktree (1 Gi — sb-b sans série) + max repository (2 Gi) + max cache (512 Mio)
        assert_eq!(projet.used_bytes, Some(3_758_096_384.0));
        assert_eq!(projet.source, Some("sandbox"));
        assert!(projet.partial, "sandbox-sb-b n'a pas de série");
        assert_eq!(
            projet.capacity_bytes,
            Some(10_737_418_240.0),
            "capacité = demande du PVC de la CR"
        );
        assert_eq!(
            projet.measured_at, None,
            "valeur courante : pas de measured_at"
        );
        assert_eq!(home.used_bytes, Some(3_221_225_472.0));
        assert_eq!(home.source, Some("sandbox"));
        assert_eq!(home.capacity_bytes, Some(1_073_741_824.0));
        assert!(
            !home.partial,
            "le home est un maximum, pas une somme par sandbox"
        );

        let requetes = serveur.requetes();
        assert!(
            requetes
                .iter()
                .any(|(_, q)| q == &expr_pod(ns, "sandbox-sb-b")),
            "une requête par pod des CR : {requetes:?}"
        );
        assert!(
            requetes
                .iter()
                .all(|(_, q)| q.contains("namespace=\"vnl-alice\"")),
            "toutes les requêtes portent le namespace du CR"
        );
    }

    /// `usage.sdd` §Handles : aucune sandbox active — dernière valeur sur 7 jours avec
    /// `measured_at` tiré de `vanyline_sandbox_volume_measured_timestamp_seconds`.
    #[tokio::test]
    async fn aucune_sandbox_active_derniere_valeur_sur_7_jours() {
        let ns = "vnl-alice";
        let maintenant = 1_600_604_800;
        let serveur = demarrer_prometheus(vec![
            (expr_kubelet_used(ns, "workspace-p1"), vector(&[])),
            (expr_kubelet_used(ns, "home-alice"), vector(&[])),
            (expr_pod(ns, "sandbox-sb-a"), vector(&[])),
            (expr_zone(ns, "home"), vector(&[])),
            (
                expr_zones_namespace(ns),
                matrix(&[
                    (
                        r#""area":"home""#,
                        &[(1_599_999_000, "7516192768"), (1_600_000_000, "NaN")],
                    ),
                    (
                        r#""area":"worktree","pod":"sandbox-sb-a""#,
                        &[(1_599_999_000, "1073741824")],
                    ),
                    (
                        r#""area":"repository","pod":"sandbox-sb-a""#,
                        &[(1_599_999_000, "2147483648")],
                    ),
                    (
                        r#""area":"cache","pod":"sandbox-sb-a""#,
                        &[(1_599_999_000, "536870912")],
                    ),
                ]),
            ),
            (
                expr_horodatage_namespace(ns),
                matrix(&[(r#""area":"home""#, &[(1_600_000_000, "1600000000")])]),
            ),
        ])
        .await;
        let client = PrometheusClient::from_config(&config_test(Some(&serveur.url), None))
            .expect("une URL posée rend un client");

        let (projet, home) = volumes(&client, &entrees_test(&["sandbox-sb-a"]), maintenant)
            .await
            .expect("les requêtes aboutissent");

        assert_eq!(
            home.used_bytes,
            Some(7_516_192_768.0),
            "dernière valeur sur 7 jours, trou exclu"
        );
        assert_eq!(home.source, Some("sandbox"));
        assert_eq!(
            home.measured_at.as_deref(),
            Some("2020-09-13T12:26:40+00:00"),
            "measured_at tiré de la métrique d'horodatage"
        );
        assert_eq!(projet.used_bytes, Some(3_758_096_384.0));
        assert!(projet.partial, "sandbox sans série courante");
        assert_eq!(
            projet.measured_at.as_deref(),
            Some("2020-09-13T12:26:40+00:00")
        );

        let requetes = serveur.requetes();
        assert!(
            requetes.iter().any(
                |(chemin, q)| chemin == "/api/v1/query_range" && q == &expr_zones_namespace(ns)
            ),
            "rebours : requête de plage des zones : {requetes:?}"
        );
        assert!(
            requetes
                .iter()
                .any(|(chemin, q)| chemin == "/api/v1/query_range"
                    && q == &expr_horodatage_namespace(ns)),
            "rebours : requête de plage des horodatages"
        );
    }

    /// `usage.sdd` §Handles : aucune série — `used_bytes: null`, JAMAIS 0.
    #[tokio::test]
    async fn aucune_serie_used_bytes_null_jamais_zero() {
        let ns = "vnl-alice";
        let serveur = demarrer_prometheus(vec![]).await;
        let client = PrometheusClient::from_config(&config_test(Some(&serveur.url), None))
            .expect("une URL posée rend un client");
        let entrees = VolumesEntrees {
            namespace: ns.to_string(),
            pvc_projet: None,
            capacite_projet: None,
            pvc_home: None,
            capacite_home: None,
            pods: vec![],
        };

        let (projet, home) = volumes(&client, &entrees, 1_600_000_000)
            .await
            .expect("les requêtes aboutissent");

        assert_eq!(projet.used_bytes, None, "jamais 0");
        assert_eq!(projet.capacity_bytes, None);
        assert_eq!(projet.source, Some("sandbox"));
        assert!(!projet.partial, "aucune sandbox : rien à reprocher");
        assert_eq!(projet.measured_at, None);
        assert_eq!(home.used_bytes, None);
        assert_eq!(home.capacity_bytes, None);
    }

    /// `usage.sdd` §Raises : panne Prometheus ⇒ `VNL-APP-USG-002`.
    #[tokio::test]
    async fn panne_prometheus_rend_usg_002() {
        let url = demarrer_prometheus_500().await;
        let client = PrometheusClient::from_config(&config_test(Some(&url), None))
            .expect("une URL posée rend un client");

        let err = contenus_sandbox(&client, "vnl-alice", "sandbox-sb-a", 1_000, 3_600, 30)
            .await
            .expect_err("500 ⇒ erreur");
        assert!(
            matches!(err, AppError::UsagePrometheusUnavailable),
            "{err:?}"
        );

        let err = volumes(&client, &entrees_test(&["sandbox-sb-a"]), 1_000)
            .await
            .expect_err("500 ⇒ erreur");
        assert!(
            matches!(err, AppError::UsagePrometheusUnavailable),
            "{err:?}"
        );
    }

    // ── Handlers ──

    /// Scenario: `desactive` — aucune URL Prometheus : `200 {"enabled": false}` sur
    /// les deux routes.
    #[tokio::test]
    async fn desactive_sans_prometheus_configuré() {
        let db = crate::db::test_support::real_db().await;
        let state = test_state(db, None);

        let Ok(Json(reponse)) = sandbox_usage(
            State(state.clone()),
            test_user(),
            Path("s1".to_string()),
            Query(FiltresPlage { range: None }),
        )
        .await
        else {
            panic!("sans Prometheus : 200 {{\"enabled\": false}}");
        };
        assert_eq!(reponse, serde_json::json!({ "enabled": false }));

        let Ok(Json(reponse)) =
            project_usage(State(state), test_user(), Path("p1".to_string())).await
        else {
            panic!("sans Prometheus : 200 {{\"enabled\": false}}");
        };
        assert_eq!(reponse, serde_json::json!({ "enabled": false }));
    }

    /// Scenario: `sandbox_d_un_autre` (partie hors cluster) — base réelle SANS lien
    /// Owner pour « alice » : la chaîne de scoping refuse AVANT toute requête à
    /// Prometheus. Le 404 strict d'une sandbox d'un autre Owner (sandbox existante
    /// dans le namespace d'un autre Owner) exige un cluster — consigné hors périmètre
    /// unitaire, comme les relais de `./sandboxes.rs`.
    #[tokio::test]
    async fn sandbox_d_un_autre_aucune_requete_prometheus() {
        let db = crate::db::test_support::real_db().await;
        let serveur = demarrer_prometheus(vec![]).await;
        let state = test_state(db, Some(&serveur.url));

        let err = sandbox_usage(
            State(state.clone()),
            test_user(),
            Path("s1".to_string()),
            Query(FiltresPlage { range: None }),
        )
        .await
        .expect_err("hors de portée");
        assert!(matches!(err, AppError::Forbidden), "{err:?}");

        let err = project_usage(State(state), test_user(), Path("p1".to_string()))
            .await
            .expect_err("hors de portée");
        assert!(matches!(err, AppError::Forbidden), "{err:?}");

        assert!(
            serveur.requetes().is_empty(),
            "aucune requête à Prometheus hors de portée"
        );
    }

    /// `usage.sdd` §Raises : `range` inconnu ⇒ `VNL-APP-USG-001`, avant toute chaîne
    /// de scoping.
    #[tokio::test]
    async fn range_inconnu_rend_usg_001() {
        let db = crate::db::test_support::real_db().await;
        let state = test_state(db, Some("http://127.0.0.1:1"));

        let err = sandbox_usage(
            State(state),
            test_user(),
            Path("s1".to_string()),
            Query(FiltresPlage {
                range: Some("3h".to_string()),
            }),
        )
        .await
        .expect_err("range inconnu");
        assert!(matches!(err, AppError::UsageRangeInvalid), "{err:?}");
    }
}
