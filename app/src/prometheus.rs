//! Client de l'API de requête Prometheus (Mimir compris) : requêtes instantanées et sur
//! une plage — contrat `./prometheus.sdd` (`dsd/workspaces/observability.md#FR-13`,
//! `FR-18`).
//!
//! Premier appelant en production : les routes d'usage (`./api/usage.sdd`).

use std::collections::BTreeMap;
use std::time::Duration;

use base64::Engine as _;
use percent_encoding::utf8_percent_encode;

use crate::config::Config;

/// Chemins de l'API de requête, ajoutés à l'URL de base — `prometheus.sdd` §Accepts.
const CHEMIN_QUERY: &str = "/api/v1/query";
const CHEMIN_QUERY_RANGE: &str = "/api/v1/query_range";

/// Délai par requête — `prometheus.sdd` §Handles.
const DELAI_REQUETE: Duration = Duration::from_secs(5);

/// Plafond de taille de réponse, en octets (4 Mio) — `prometheus.sdd` §Handles.
const MAX_REPONSE_OCTETS: usize = 4 * 1024 * 1024;

/// Erreurs du client Prometheus — `prometheus.sdd` §Raises. Aucun message ne porte l'URL,
/// le tenant, un secret ni le corps de la réponse.
#[derive(Debug, thiserror::Error)]
pub enum PromError {
    /// `VNL-APP-PRM-001` : endpoint injoignable ou délai dépassé (5 s par requête).
    #[error("VNL-APP-PRM-001: prometheus endpoint unreachable or timed out")]
    Injoignable,
    /// `VNL-APP-PRM-002` : statut HTTP non 2xx ou `status: error` de l'API.
    #[error("VNL-APP-PRM-002: prometheus query refused")]
    Refusee,
    /// `VNL-APP-PRM-003` : réponse illisible, trop grosse (> 4 Mio) ou mal formée.
    #[error("VNL-APP-PRM-003: prometheus response unreadable or oversized")]
    Illisible,
}

/// Valeur instantanée d'une série — `prometheus.sdd` §Returns : une valeur NaN ou
/// infinie est un trou (`None`).
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    /// Labels de la série (dont `__name__` quand l'API les renvoie).
    pub labels: BTreeMap<String, String>,
    /// Valeur de la série ; `None` = trou (NaN ou infini).
    pub value: Option<f64>,
}

/// Point d'une série sur une plage.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    /// Timestamp en secondes epoch.
    pub t: i64,
    /// Valeur ; `None` = trou (NaN ou infini).
    pub v: Option<f64>,
}

/// Série d'une requête sur une plage — `prometheus.sdd` §Returns.
#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    /// Labels de la série.
    pub labels: BTreeMap<String, String>,
    /// Points de la série, dans l'ordre de l'API.
    pub points: Vec<Point>,
}

/// Sélecteur `PromQL` — seul moyen de composer un sélecteur (`prometheus.sdd` §Exposes).
/// Les valeurs de label sont échappées au rendu (`Must`) : `\`, `"` et retour ligne.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selector {
    metric: String,
    /// Filtres `(label, opérateur + valeur déjà échappée entre guillemets)`.
    filtres: Vec<(String, String)>,
}

impl Selector {
    /// Nouveau sélecteur sur la métrique `metric`.
    pub fn new(metric: &str) -> Self {
        Self {
            metric: metric.to_string(),
            filtres: Vec::new(),
        }
    }

    /// Filtre d'égalité `label="valeur"` (valeur échappée — §Must).
    pub fn eq(mut self, label: &str, value: &str) -> Self {
        self.filtres
            .push((label.to_string(), format!("=\"{}\"", echapper(value))));
        self
    }

    /// Filtre d'exclusion `label!="valeur"` (valeur échappée — §Must).
    pub fn ne(mut self, label: &str, value: &str) -> Self {
        self.filtres
            .push((label.to_string(), format!("!=\"{}\"", echapper(value))));
        self
    }
}

/// Échappement d'une valeur de label dans un sélecteur rendu — `prometheus.sdd` §Must :
/// `\`, `"` et retour ligne sont neutralisés pour que la valeur reste à l'intérieur de
/// ses guillemets.
fn echapper(valeur: &str) -> String {
    let mut resultat = String::with_capacity(valeur.len());
    for caractere in valeur.chars() {
        match caractere {
            '\\' => resultat.push_str("\\\\"),
            '"' => resultat.push_str("\\\""),
            '\n' => resultat.push_str("\\n"),
            autre => resultat.push(autre),
        }
    }
    resultat
}

impl std::fmt::Display for Selector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.metric)?;
        if self.filtres.is_empty() {
            return Ok(());
        }
        write!(f, "{{")?;
        for (index, (label, filtre)) in self.filtres.iter().enumerate() {
            if index > 0 {
                write!(f, ",")?;
            }
            write!(f, "{label}{filtre}")?;
        }
        write!(f, "}}")
    }
}

/// Client de l'API de requête Prometheus/Mimir — `prometheus.sdd`.
pub struct PrometheusClient {
    http: reqwest::Client,
    base: String,
}

impl PrometheusClient {
    /// Client depuis la config — `None` sans URL (`prometheus.sdd` §Exposes). L'URL de
    /// base peut porter un chemin (Mimir : `…/prometheus`) ; les chemins d'API sont ajoutés.
    /// Authentification : bearer si un jeton est configuré, sinon basic si utilisateur et
    /// mot de passe, sinon aucune (§Handles) ; le tenant est posé en `X-Scope-OrgID`.
    /// Aucune redirection n'est suivie et aucun en-tête d'authentification n'est journalisé
    /// (§Must not). Un en-tête invalide (tenant ou jeton) rend `None`, avec un
    /// avertissement qui ne montre ni la valeur ni l'URL (Scenario
    /// `entete_invalide_journalise`).
    pub fn from_config(config: &Config) -> Option<Self> {
        let base = config
            .prometheus_url
            .as_deref()
            .map(str::trim)
            .filter(|url| !url.is_empty())?
            .trim_end_matches('/')
            .to_string();

        let jeton = texte_optionnel(config.prometheus_token.as_deref());
        let utilisateur = texte_optionnel(config.prometheus_username.as_deref());
        let mot_de_passe = texte_optionnel(config.prometheus_password.as_deref());

        let mut entetes = reqwest::header::HeaderMap::new();
        if let Some(jeton) = jeton {
            let valeur = entete_ou_avertissement(&format!("Bearer {jeton}"), "jeton")?;
            entetes.insert(reqwest::header::AUTHORIZATION, valeur);
        } else if let (Some(utilisateur), Some(mot_de_passe)) = (utilisateur, mot_de_passe) {
            // Basic précalculé : `basic_auth` de reqwest vit sur la requête, pas sur le
            // client ; l'en-tête joint les autres en-têtes par défaut (§Handles : sans
            // jeton, basic si utilisateur et mot de passe).
            let code = base64::engine::general_purpose::STANDARD
                .encode(format!("{utilisateur}:{mot_de_passe}"));
            let valeur = entete_ou_avertissement(&format!("Basic {code}"), "identification")?;
            entetes.insert(reqwest::header::AUTHORIZATION, valeur);
        }
        if let Some(tenant) = texte_optionnel(config.prometheus_tenant.as_deref()) {
            let valeur = entete_ou_avertissement(tenant, "tenant")?;
            entetes.insert(
                reqwest::header::HeaderName::from_static("x-scope-orgid"),
                valeur,
            );
        }

        let mut builder = reqwest::Client::builder()
            .timeout(DELAI_REQUETE)
            .redirect(reqwest::redirect::Policy::none());
        if !entetes.is_empty() {
            builder = builder.default_headers(entetes);
        }

        let http = builder.build().ok()?;
        Some(Self { http, base })
    }

    /// Requête instantanée (`/api/v1/query`) : un échantillon par série résolue ; NaN et
    /// infini sont des trous — `prometheus.sdd` §Returns.
    pub async fn instant(&self, expr: &str) -> Result<Vec<Sample>, PromError> {
        let json = self
            .poster(CHEMIN_QUERY, &[("query", expr.to_string())])
            .await?;
        let resultat = json
            .pointer("/data/result")
            .and_then(serde_json::Value::as_array)
            .ok_or(PromError::Illisible)?;
        resultat
            .iter()
            .map(|entree| -> Result<Sample, PromError> {
                let labels = labels_serie(entree)?;
                let valeur = valeur_instantee(entree)?;
                Ok(Sample {
                    labels,
                    value: valeur,
                })
            })
            .collect()
    }

    /// Requête sur une plage (`/api/v1/query_range`) : `start`/`end` en secondes epoch,
    /// `step` en secondes (rendu `«step»s`) ; une série par résultat, points dans l'ordre
    /// de l'API — `prometheus.sdd` §Accepts/§Returns.
    pub async fn range(
        &self,
        expr: &str,
        start: i64,
        end: i64,
        step: i64,
    ) -> Result<Vec<Series>, PromError> {
        let json = self
            .poster(
                CHEMIN_QUERY_RANGE,
                &[
                    ("query", expr.to_string()),
                    ("start", start.to_string()),
                    ("end", end.to_string()),
                    ("step", format!("{step}s")),
                ],
            )
            .await?;
        let resultat = json
            .pointer("/data/result")
            .and_then(serde_json::Value::as_array)
            .ok_or(PromError::Illisible)?;
        resultat
            .iter()
            .map(|entree| -> Result<Series, PromError> {
                let labels = labels_serie(entree)?;
                let points = points_serie(entree)?;
                Ok(Series { labels, points })
            })
            .collect()
    }

    /// POST de formulaire vers `chemin` (ajouté à l'URL de base), puis contrôle du
    /// statut, de la taille bornée (4 Mio) et du `status` de l'API — `prometheus.sdd`
    /// §Accepts/§Raises/§Handles.
    async fn poster(
        &self,
        chemin: &str,
        champs: &[(&str, String)],
    ) -> Result<serde_json::Value, PromError> {
        let corps = champs
            .iter()
            .map(|(cle, valeur)| {
                format!("{}={}", encoder_formulaire(cle), encoder_formulaire(valeur))
            })
            .collect::<Vec<_>>()
            .join("&");

        let url = format!("{}{chemin}", self.base);
        let reponse = self
            .http
            .post(&url)
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .body(corps)
            .send()
            .await
            .map_err(|_| PromError::Injoignable)?;

        if !reponse.status().is_success() {
            return Err(PromError::Refusee);
        }

        let octets = lire_borne(reponse).await?;
        let json: serde_json::Value =
            serde_json::from_slice(&octets).map_err(|_| PromError::Illisible)?;

        match json.get("status").and_then(serde_json::Value::as_str) {
            Some("success") => Ok(json),
            Some(_) => Err(PromError::Refusee),
            None => Err(PromError::Illisible),
        }
    }
}

/// Valeur d'optionnelle « trimée, vide = absente » — même contrat que les cinq
/// `VNL_PROMETHEUS_*` (`config.sdd`, Scenario `configuration_prometheus`).
fn texte_optionnel(valeur: Option<&str>) -> Option<&str> {
    valeur.map(str::trim).filter(|texte| !texte.is_empty())
}

/// Valeur d'en-tête issue de la config : une valeur qui ne peut pas être un en-tête
/// HTTP ⇒ un avertissement — qui ne montre ni la valeur ni l'URL — et `None`
/// (`prometheus.sdd` §Handles, Scenario `entete_invalide_journalise` ; §Must not :
/// aucun en-tête d'authentification n'est journalisé).
fn entete_ou_avertissement(valeur: &str, champ: &str) -> Option<reqwest::header::HeaderValue> {
    if let Ok(entete) = reqwest::header::HeaderValue::from_str(valeur) {
        return Some(entete);
    }
    tracing::warn!(
        "valeur de configuration Prometheus invalide ({champ}) : en-tête impossible, client désactivé"
    );
    None
}

/// Encodage d'un champ de formulaire : tout sauf les lettres et chiffres ASCII passe
/// en pourcentages (jeu `NON_ALPHANUMERIC` de `percent-encoding`, plus strict que les
/// non réservés RFC 3986 — tout à fait valide en `application/x-www-form-urlencoded`,
/// le serveur décode les pourcentages) — `prometheus.sdd` §Accepts.
fn encoder_formulaire(valeur: &str) -> String {
    utf8_percent_encode(valeur, percent_encoding::NON_ALPHANUMERIC).to_string()
}

/// Corps de réponse borné à 4 Mio — `prometheus.sdd` §Handles : au-delà, `PRM-003` ;
/// coupure de connexion en cours de corps ⇒ `PRM-001`.
async fn lire_borne(mut reponse: reqwest::Response) -> Result<Vec<u8>, PromError> {
    let mut octets = Vec::new();
    while let Some(morceau) = reponse.chunk().await.map_err(|_| PromError::Injoignable)? {
        octets.extend_from_slice(&morceau);
        if octets.len() > MAX_REPONSE_OCTETS {
            return Err(PromError::Illisible);
        }
    }
    Ok(octets)
}

/// Labels d'une série de résultat (`metric` de l'API) : objet absent ⇒ labels vides ;
/// un label non textuel ou un objet mal formé ⇒ `PRM-003` (les labels Prometheus sont
/// toujours des chaînes).
fn labels_serie(entree: &serde_json::Value) -> Result<BTreeMap<String, String>, PromError> {
    match entree.get("metric") {
        None => Ok(BTreeMap::new()),
        Some(serde_json::Value::Object(objets)) => objets
            .iter()
            .map(|(cle, valeur)| {
                valeur
                    .as_str()
                    .map(|texte| (cle.clone(), texte.to_string()))
                    .ok_or(PromError::Illisible)
            })
            .collect(),
        Some(_) => Err(PromError::Illisible),
    }
}

/// Valeur d'un résultat instantané : paire `[timestamp, valeur]` de l'API ; paire
/// absente ou mal formée ⇒ `PRM-003`, NaN/infini ⇒ trou — `prometheus.sdd` §Returns.
fn valeur_instantee(entree: &serde_json::Value) -> Result<Option<f64>, PromError> {
    let paires = entree
        .get("value")
        .and_then(serde_json::Value::as_array)
        .ok_or(PromError::Illisible)?;
    let brute = paires.get(1).ok_or(PromError::Illisible)?;
    Ok(valeur_prometheus(brute))
}

/// Points d'une série de plage : chaque élément est la paire `[timestamp, valeur]` de
/// l'API ; élément mal formé ⇒ `PRM-003`, NaN/infini ⇒ trou — `prometheus.sdd` §Returns.
fn points_serie(entree: &serde_json::Value) -> Result<Vec<Point>, PromError> {
    let bruts = entree
        .get("values")
        .and_then(serde_json::Value::as_array)
        .ok_or(PromError::Illisible)?;
    bruts
        .iter()
        .map(|brut| -> Result<Point, PromError> {
            let paires = brut.as_array().ok_or(PromError::Illisible)?;
            let t = instant_prometheus(paires.first().ok_or(PromError::Illisible)?)
                .ok_or(PromError::Illisible)?;
            let v = valeur_prometheus(paires.get(1).ok_or(PromError::Illisible)?);
            Ok(Point { t, v })
        })
        .collect()
}

/// Valeur d'un point Prometheus : texte `"3.14"` etc. de l'API ; NaN et infinis sont
/// des trous — `prometheus.sdd` §Returns.
fn valeur_prometheus(brute: &serde_json::Value) -> Option<f64> {
    let valeur: f64 = brute.as_str()?.parse().ok()?;
    valeur.is_finite().then_some(valeur)
}

/// Timestamp Prometheus (secondes epoch) : nombre ou chaîne de l'API ; la partie
/// fractionnaire est tronquée (Scenario `horodatages_decimaux` de `prometheus.sdd`),
/// illisible ou hors plage de `i64` ⇒ `None` (l'appelant rend `PRM-003`).
fn instant_prometheus(brute: &serde_json::Value) -> Option<i64> {
    let texte = match brute {
        serde_json::Value::Number(nombre) => nombre.to_string(),
        serde_json::Value::String(texte) => texte.clone(),
        _ => return None,
    };
    let entier = texte
        .split_once('.')
        .map_or(texte.as_str(), |(partie, _)| partie);
    entier.parse::<i64>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::extract::State;
    use axum::http::{HeaderMap, Method, StatusCode, Uri};
    use axum::response::IntoResponse;
    use axum::routing::post;
    use std::sync::{Arc, Mutex, PoisonError};

    /// Réponse configurée du serveur simulé.
    #[derive(Clone)]
    enum ReponseSimulee {
        /// Corps brut avec ce statut.
        Corps { statut: StatusCode, corps: String },
        /// Corps de 5 Mio : dépasse la borne de 4 Mio (`prometheus.sdd` §Handles).
        Geant,
        /// 302 vers une cible : la redirection ne doit jamais être suivie (`Must not`).
        Redirection,
        /// Ne répond jamais : le délai de 5 s doit expirer (`VNL-APP-PRM-001`).
        Attente,
    }

    /// Une requête reçue : méthode, chemin, en-têtes (noms en minuscules), corps.
    type RequeteRecue = (String, String, BTreeMap<String, String>, String);

    #[derive(Clone)]
    struct EtatServeur {
        reponse: ReponseSimulee,
        requetes: Arc<Mutex<Vec<RequeteRecue>>>,
    }

    async fn servir(
        State(etat): State<EtatServeur>,
        methode: Method,
        headers: HeaderMap,
        uri: Uri,
        corps: String,
    ) -> axum::response::Response {
        let entetes = headers
            .iter()
            .map(|(nom, valeur)| {
                (
                    nom.as_str().to_string(),
                    valeur.to_str().unwrap_or("<illisible>").to_string(),
                )
            })
            .collect();
        etat.requetes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((
                methode.as_str().to_string(),
                uri.path().to_string(),
                entetes,
                corps,
            ));
        match etat.reponse {
            ReponseSimulee::Corps { statut, corps } => (statut, corps).into_response(),
            ReponseSimulee::Geant => (StatusCode::OK, vec![b'x'; 5 * 1024 * 1024]).into_response(),
            ReponseSimulee::Redirection => (
                StatusCode::FOUND,
                [(axum::http::header::LOCATION, "/api/v1/query")],
            )
                .into_response(),
            ReponseSimulee::Attente => {
                tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
                StatusCode::OK.into_response()
            }
        }
    }

    /// Serveur Prometheus simulé : capture les requêtes et répond selon le mode.
    struct ServeurSimule {
        url: String,
        requetes: Arc<Mutex<Vec<RequeteRecue>>>,
    }

    impl ServeurSimule {
        fn requetes(&self) -> Vec<RequeteRecue> {
            self.requetes
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }
    }

    async fn demarrer(reponse: ReponseSimulee) -> ServeurSimule {
        let requetes: Arc<Mutex<Vec<RequeteRecue>>> = Arc::new(Mutex::new(Vec::new()));
        let app = Router::new()
            .route("/{*path}", post(servir))
            .with_state(EtatServeur {
                reponse,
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
        ServeurSimule {
            url: format!("http://{adresse}"),
            requetes,
        }
    }

    /// Port fermé sans le libérer : une adresse sûrement injoignable (motif
    /// `port_ferme` de `api/probes.rs`).
    async fn port_ferme() -> std::net::SocketAddr {
        let ecouteur = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("un port local se lie");
        let adresse = ecouteur
            .local_addr()
            .expect("un listener lié a une adresse");
        drop(ecouteur);
        adresse
    }

    /// Réponse vector vide (succès sans série) — gabarit de base des scénarios.
    const VECTOR_VIDE: &str = r#"{"status":"success","data":{"resultType":"vector","result":[]}}"#;

    /// `Config` complète avec les champs Prometheus paramétrables — littéral complet au
    /// motif des autres modules (`api/probes.rs` et consorts).
    fn config_avec_prometheus(
        url: Option<&str>,
        tenant: Option<&str>,
        jeton: Option<&str>,
        utilisateur: Option<&str>,
        mot_de_passe: Option<&str>,
    ) -> Config {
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
            k8s_namespace: None,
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
            prometheus_url: url.map(str::to_string),
            prometheus_tenant: tenant.map(str::to_string),
            prometheus_token: jeton.map(str::to_string),
            prometheus_username: utilisateur.map(str::to_string),
            prometheus_password: mot_de_passe.map(str::to_string),
        }
    }

    /// Scenario: `tenant_et_bearer` — tenant et jeton posés : la requête part en POST de
    /// formulaire vers `/api/v1/query` et porte `X-Scope-OrgID` et
    /// `Authorization: Bearer`.
    #[tokio::test]
    async fn tenant_et_bearer() {
        let serveur = demarrer(ReponseSimulee::Corps {
            statut: StatusCode::OK,
            corps: VECTOR_VIDE.to_string(),
        })
        .await;
        let client = PrometheusClient::from_config(&config_avec_prometheus(
            Some(&serveur.url),
            Some("acme"),
            Some("jeton-42"),
            None,
            None,
        ))
        .expect("une URL posée rend un client");

        client.instant("up").await.expect("la requête aboutit");

        let requetes = serveur.requetes();
        assert_eq!(requetes.len(), 1, "une seule requête envoyée");
        let (methode, chemin, entetes, corps) = &requetes[0];
        assert_eq!(methode, "POST", "les requêtes sont en POST (§Accepts)");
        assert_eq!(chemin, "/api/v1/query", "chemin d'API ajouté à la base");
        assert_eq!(
            entetes.get("x-scope-orgid").map(String::as_str),
            Some("acme"),
            "tenant en en-tête (§Handles)"
        );
        assert_eq!(
            entetes.get("authorization").map(String::as_str),
            Some("Bearer jeton-42"),
            "jeton en bearer (§Handles)"
        );
        assert_eq!(
            entetes.get("content-type").map(String::as_str),
            Some("application/x-www-form-urlencoded"),
            "POST de formulaire (§Accepts)"
        );
        assert_eq!(corps, "query=up", "corps urlencodé");
    }

    /// Scenario: `valeur_hostile_echappee` — la valeur `a"} or up{x="` reste à
    /// l'intérieur de ses guillemets : `\`, `"` et retour ligne sont échappés (`Must`).
    #[test]
    fn valeur_hostile_echappee() {
        let selecteur = Selector::new("up").eq("job", "a\"} or up{x=\"");
        assert_eq!(
            selecteur.to_string(),
            "up{job=\"a\\\"} or up{x=\\\"\"}",
            "la valeur hostile reste dans ses guillemets"
        );

        // Backslash et retour ligne aussi échappés (§Must).
        assert_eq!(
            Selector::new("m").eq("l", "a\\b").to_string(),
            "m{l=\"a\\\\b\"}"
        );
        assert_eq!(
            Selector::new("m").eq("l", "a\nb").to_string(),
            "m{l=\"a\\nb\"}"
        );

        // `ne` échappe pareillement ; plusieurs filtres joints par des virgules.
        assert_eq!(
            Selector::new("m")
                .ne("l", "a\"b")
                .eq("autre", "v")
                .to_string(),
            "m{l!=\"a\\\"b\",autre=\"v\"}"
        );
    }

    /// Scenario: `erreur_sans_fuite` — un serveur qui répond 500 avec un corps :
    /// `VNL-APP-PRM-002`, sans URL ni corps dans le message.
    #[tokio::test]
    async fn erreur_sans_fuite() {
        let corps_secret = "CORPS-INTERNE-A-NE-JAMAIS-FUIR";
        let serveur = demarrer(ReponseSimulee::Corps {
            statut: StatusCode::INTERNAL_SERVER_ERROR,
            corps: format!(r#"{{"status":"error","error":"{corps_secret}"}}"#),
        })
        .await;
        let client = PrometheusClient::from_config(&config_avec_prometheus(
            Some(&serveur.url),
            Some("tenant-confidentiel"),
            None,
            None,
            None,
        ))
        .expect("une URL posée rend un client");

        let erreur = client
            .range("up", 0, 60, 15)
            .await
            .expect_err("une 500 est une erreur");

        assert!(
            matches!(erreur, PromError::Refusee),
            "statut non 2xx ⇒ PRM-002 : {erreur:?}"
        );
        let message = erreur.to_string();
        assert!(
            message.contains("VNL-APP-PRM-002"),
            "marqueur attendu : {message}"
        );
        assert!(
            !message.contains(&serveur.url),
            "l'URL du serveur fuit dans le message : {message}"
        );
        assert!(
            !message.contains("127.0.0.1"),
            "l'hôte du serveur fuit dans le message : {message}"
        );
        assert!(
            !message.contains(corps_secret),
            "le corps de la réponse fuit dans le message : {message}"
        );
        assert!(
            !message.contains("tenant-confidentiel"),
            "le tenant fuit dans le message : {message}"
        );
    }

    /// `prometheus.sdd` §Exposes : `from_config` rend `None` sans URL (absente ou vide).
    #[test]
    fn from_config_sans_url_rend_none() {
        assert!(
            PrometheusClient::from_config(&config_avec_prometheus(None, None, None, None, None))
                .is_none()
        );
        assert!(
            PrometheusClient::from_config(&config_avec_prometheus(
                Some(""),
                None,
                None,
                None,
                None
            ))
            .is_none()
        );
    }

    /// Writer de capture pour le journal du test (même patron que
    /// `provisioning::tests::CaptureJournal`).
    #[derive(Clone)]
    struct CaptureJournal(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for CaptureJournal {
        fn write(&mut self, octets: &[u8]) -> std::io::Result<usize> {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .extend_from_slice(octets);
            Ok(octets.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl tracing_subscriber::fmt::MakeWriter<'_> for CaptureJournal {
        type Writer = CaptureJournal;

        fn make_writer(&self) -> Self::Writer {
            CaptureJournal(std::sync::Arc::clone(&self.0))
        }
    }

    /// Scenario: `entete_invalide_journalise` — un tenant ou un jeton qui ne peut pas
    /// être un en-tête HTTP (retour de ligne) : `None`, avec un avertissement qui ne
    /// montre ni la valeur ni l'URL.
    #[test]
    fn entete_invalide_journalise() {
        use tracing_subscriber::prelude::__tracing_subscriber_SubscriberExt as _;

        let url = "http://prom.example.test/prometheus";
        let journal = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let subscriber = tracing_subscriber::registry().with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(CaptureJournal(std::sync::Arc::clone(&journal))),
        );
        let rendu = tracing::subscriber::with_default(subscriber, || {
            let tenant_invalide =
                config_avec_prometheus(Some(url), Some("SECRE-T\ninjecte"), None, None, None);
            let jeton_invalide =
                config_avec_prometheus(Some(url), None, Some("TKN-T\ninjecte"), None, None);
            (
                PrometheusClient::from_config(&tenant_invalide),
                PrometheusClient::from_config(&jeton_invalide),
            )
        });

        assert!(rendu.0.is_none(), "tenant invalide ⇒ None");
        assert!(rendu.1.is_none(), "jeton invalide ⇒ None");

        let texte = String::from_utf8(
            journal
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone(),
        )
        .expect("journal en UTF-8");
        assert!(
            !texte.trim().is_empty(),
            "un avertissement est journalisé pour l'en-tête invalide"
        );
        assert!(
            !texte.contains("SECRE-T"),
            "la valeur du tenant ne fuit pas : {texte}"
        );
        assert!(
            !texte.contains("TKN-T"),
            "la valeur du jeton ne fuit pas : {texte}"
        );
        assert!(
            !texte.contains("prom.example.test"),
            "l'URL ne fuit pas : {texte}"
        );
    }

    /// `prometheus.sdd` §Handles : sans jeton, utilisateur + mot de passe ⇒
    /// authentification basic.
    #[tokio::test]
    async fn authentification_basic_sans_jeton() {
        let serveur = demarrer(ReponseSimulee::Corps {
            statut: StatusCode::OK,
            corps: VECTOR_VIDE.to_string(),
        })
        .await;
        let client = PrometheusClient::from_config(&config_avec_prometheus(
            Some(&serveur.url),
            None,
            None,
            Some("operateur"),
            Some("secret"),
        ))
        .expect("une URL posée rend un client");

        client.instant("up").await.expect("la requête aboutit");

        let attendu = format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode("operateur:secret")
        );
        let entetes = &serveur.requetes()[0].2;
        assert_eq!(
            entetes.get("authorization").map(String::as_str),
            Some(attendu.as_str())
        );
    }

    /// `prometheus.sdd` §Handles : le jeton a priorité sur le basic quand il est posé.
    #[tokio::test]
    async fn le_jeton_emporte_sur_le_basic() {
        let serveur = demarrer(ReponseSimulee::Corps {
            statut: StatusCode::OK,
            corps: VECTOR_VIDE.to_string(),
        })
        .await;
        let client = PrometheusClient::from_config(&config_avec_prometheus(
            Some(&serveur.url),
            None,
            Some("jeton-42"),
            Some("operateur"),
            Some("secret"),
        ))
        .expect("une URL posée rend un client");

        client.instant("up").await.expect("la requête aboutit");

        let entetes = &serveur.requetes()[0].2;
        assert_eq!(
            entetes.get("authorization").map(String::as_str),
            Some("Bearer jeton-42")
        );
    }

    /// `prometheus.sdd` §Accepts : URL de base avec chemin (Mimir `…/prometheus`) —
    /// les chemins d'API s'y ajoutent.
    #[tokio::test]
    async fn base_avec_chemin_mimir() {
        let serveur = demarrer(ReponseSimulee::Corps {
            statut: StatusCode::OK,
            corps: VECTOR_VIDE.to_string(),
        })
        .await;
        let client = PrometheusClient::from_config(&config_avec_prometheus(
            Some(&format!("{}/prometheus", serveur.url)),
            None,
            None,
            None,
            None,
        ))
        .expect("une URL posée rend un client");

        client.instant("up").await.expect("la requête aboutit");

        assert_eq!(
            serveur.requetes()[0].1,
            "/prometheus/api/v1/query",
            "chemins d'API ajoutés à l'URL de base"
        );
    }

    /// `prometheus.sdd` §Returns : un instantané vector porte labels et valeur ; NaN et
    /// infini sont des trous (`None`).
    #[tokio::test]
    async fn instant_rend_labels_et_trous() {
        let corps = concat!(
            r#"{"status":"success","data":{"resultType":"vector","result":["#,
            r#"{"metric":{"__name__":"up","job":"api"},"value":[1609746000,"2.75"]},"#,
            r#"{"metric":{"job":"vide"},"value":[1609746060,"NaN"]},"#,
            r#"{"metric":{"job":"trop-haut"},"value":[1609746120,"+Inf"]}"#,
            "]}}"
        );
        let serveur = demarrer(ReponseSimulee::Corps {
            statut: StatusCode::OK,
            corps: corps.to_string(),
        })
        .await;
        let client = PrometheusClient::from_config(&config_avec_prometheus(
            Some(&serveur.url),
            None,
            None,
            None,
            None,
        ))
        .expect("une URL posée rend un client");

        let samples = client.instant("up").await.expect("la requête aboutit");

        assert_eq!(samples.len(), 3);
        assert_eq!(samples[0].value, Some(2.75));
        assert_eq!(
            samples[0].labels.get("__name__").map(String::as_str),
            Some("up")
        );
        assert_eq!(
            samples[0].labels.get("job").map(String::as_str),
            Some("api")
        );
        assert_eq!(samples[1].value, None, "NaN est un trou");
        assert_eq!(samples[2].value, None, "l'infini est un trou");
    }

    /// `prometheus.sdd` §Accepts/§Returns : une plage — chemins, champs de formulaire
    /// (`start`/`end`/`step`) et points (trou NaN compris).
    #[tokio::test]
    async fn range_porte_champs_et_points() {
        let corps = concat!(
            r#"{"status":"success","data":{"resultType":"matrix","result":["#,
            r#"{"metric":{"job":"api"},"values":[[1609746000,"1"],[1609746015,"NaN"],[1609746030,"2.5"]]}"#,
            "]}}"
        );
        let serveur = demarrer(ReponseSimulee::Corps {
            statut: StatusCode::OK,
            corps: corps.to_string(),
        })
        .await;
        let client = PrometheusClient::from_config(&config_avec_prometheus(
            Some(&serveur.url),
            None,
            None,
            None,
            None,
        ))
        .expect("une URL posée rend un client");

        let series = client
            .range("up", 1_609_746_000, 1_609_746_030, 15)
            .await
            .expect("la requête aboutit");

        assert_eq!(series.len(), 1);
        assert_eq!(series[0].labels.get("job").map(String::as_str), Some("api"));
        assert_eq!(
            series[0].points,
            vec![
                Point {
                    t: 1_609_746_000,
                    v: Some(1.0)
                },
                Point {
                    t: 1_609_746_015,
                    v: None
                },
                Point {
                    t: 1_609_746_030,
                    v: Some(2.5)
                },
            ]
        );

        let (_, chemin, _, corps_requete) = &serveur.requetes()[0];
        assert_eq!(chemin, "/api/v1/query_range");
        assert_eq!(
            corps_requete, "query=up&start=1609746000&end=1609746030&step=15s",
            "champs de formulaire de la plage"
        );
    }

    /// Scenario: `horodatages_decimaux` — une réponse de plage dont les horodatages
    /// valent `1435781451.781` (nombre ET chaîne de l'API) : les points portent les
    /// secondes entières, partie fractionnaire tronquée, sans erreur.
    #[tokio::test]
    async fn horodatages_decimaux() {
        let corps = concat!(
            r#"{"status":"success","data":{"resultType":"matrix","result":["#,
            r#"{"metric":{"job":"api"},"values":[[1435781451.781,"1"],[1435781452.125,"2.5"],"#,
            r#"["1435781453.9","3"]]}"#,
            "]}}"
        );
        let serveur = demarrer(ReponseSimulee::Corps {
            statut: StatusCode::OK,
            corps: corps.to_string(),
        })
        .await;
        let client = PrometheusClient::from_config(&config_avec_prometheus(
            Some(&serveur.url),
            None,
            None,
            None,
            None,
        ))
        .expect("une URL posée rend un client");

        let series = client
            .range("up", 1_435_781_451, 1_435_781_454, 1)
            .await
            .expect("des horodatages à partie décimale ne sont pas une erreur");

        assert_eq!(series.len(), 1);
        let secondes: Vec<i64> = series[0].points.iter().map(|point| point.t).collect();
        assert_eq!(
            secondes,
            vec![1_435_781_451, 1_435_781_452, 1_435_781_453],
            "la partie fractionnaire est tronquée, secondes entières"
        );
        assert_eq!(series[0].points[2].v, Some(3.0), "valeurs inchangées");
    }

    /// `prometheus.sdd` §Raises : `status: error` sur HTTP 200 ⇒ `VNL-APP-PRM-002`.
    #[tokio::test]
    async fn status_error_de_l_api_est_un_refus() {
        let serveur = demarrer(ReponseSimulee::Corps {
            statut: StatusCode::OK,
            corps: r#"{"status":"error","errorType":"bad_data","error":"parse error"}"#.to_string(),
        })
        .await;
        let client = PrometheusClient::from_config(&config_avec_prometheus(
            Some(&serveur.url),
            None,
            None,
            None,
            None,
        ))
        .expect("une URL posée rend un client");

        let erreur = client
            .instant("up")
            .await
            .expect_err("status error ⇒ erreur");

        assert!(matches!(erreur, PromError::Refusee));
        assert!(erreur.to_string().contains("VNL-APP-PRM-002"));
    }

    /// `prometheus.sdd` §Raises : corps illisible ⇒ `VNL-APP-PRM-003`.
    #[tokio::test]
    async fn corps_illisible_est_illisible() {
        let serveur = demarrer(ReponseSimulee::Corps {
            statut: StatusCode::OK,
            corps: "pas-du-json".to_string(),
        })
        .await;
        let client = PrometheusClient::from_config(&config_avec_prometheus(
            Some(&serveur.url),
            None,
            None,
            None,
            None,
        ))
        .expect("une URL posée rend un client");

        let erreur = client
            .instant("up")
            .await
            .expect_err("corps illisible ⇒ erreur");

        assert!(matches!(erreur, PromError::Illisible));
        assert!(erreur.to_string().contains("VNL-APP-PRM-003"));
    }

    /// `prometheus.sdd` §Handles : réponse au-delà de 4 Mio ⇒ `VNL-APP-PRM-003`.
    #[tokio::test]
    async fn reponse_geante_depasse_la_borne() {
        let serveur = demarrer(ReponseSimulee::Geant).await;
        let client = PrometheusClient::from_config(&config_avec_prometheus(
            Some(&serveur.url),
            None,
            None,
            None,
            None,
        ))
        .expect("une URL posée rend un client");

        let erreur = client.instant("up").await.expect_err("5 Mio ⇒ erreur");

        assert!(matches!(erreur, PromError::Illisible));
        assert!(erreur.to_string().contains("VNL-APP-PRM-003"));
    }

    /// `prometheus.sdd` §Must not : une redirection n'est jamais suivie — la 3xx rend
    /// `VNL-APP-PRM-002` et une seule requête est reçue.
    #[tokio::test]
    async fn redirection_jamais_suivie() {
        let serveur = demarrer(ReponseSimulee::Redirection).await;
        let client = PrometheusClient::from_config(&config_avec_prometheus(
            Some(&serveur.url),
            None,
            None,
            None,
            None,
        ))
        .expect("une URL posée rend un client");

        let erreur = client.instant("up").await.expect_err("3xx ⇒ erreur");

        assert!(matches!(erreur, PromError::Refusee));
        assert_eq!(
            serveur.requetes().len(),
            1,
            "la redirection n'a pas été suivie"
        );
    }

    /// `prometheus.sdd` §Raises : cible fermée ⇒ `VNL-APP-PRM-001`.
    #[tokio::test]
    async fn cible_fermee_est_injoignable() {
        let adresse = port_ferme().await;
        let client = PrometheusClient::from_config(&config_avec_prometheus(
            Some(&format!("http://{adresse}")),
            None,
            None,
            None,
            None,
        ))
        .expect("une URL posée rend un client");

        let erreur = client.instant("up").await.expect_err("port fermé ⇒ erreur");

        assert!(matches!(erreur, PromError::Injoignable));
        assert!(erreur.to_string().contains("VNL-APP-PRM-001"));
    }

    /// `prometheus.sdd` §Handles : délai de 5 s par requête — serveur muet ⇒
    /// `VNL-APP-PRM-001`. Horloge réelle, au motif de `cible_injoignable_ou_lente`
    /// (`api/probes.rs`) : le test attend le délai complet (~5 s).
    #[tokio::test]
    async fn delai_depasse_est_injoignable() {
        let serveur = demarrer(ReponseSimulee::Attente).await;
        let client = PrometheusClient::from_config(&config_avec_prometheus(
            Some(&serveur.url),
            None,
            None,
            None,
            None,
        ))
        .expect("une URL posée rend un client");

        let erreur = client
            .instant("up")
            .await
            .expect_err("serveur muet ⇒ délai dépassé");

        assert!(matches!(erreur, PromError::Injoignable));
        assert!(erreur.to_string().contains("VNL-APP-PRM-001"));
    }
}
