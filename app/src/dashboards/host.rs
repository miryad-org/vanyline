//! Crochet de vanyline pour les routes de tableaux de miryad-core — contrat : `./host.sdd`.
//! Les routes sont celles de la crate (`GET /api/v1/dashboards/resolve`,
//! `POST /api/v1/dashboards/widgets/run`) ; ce fichier ne fournit que les deux crochets de
//! [`DashboardRouteHost`] : la traduction des paramètres de la requête en `screen`
//! ([`VnlDashboardHost::screen`]) et le contexte de script d'un widget
//! ([`VnlDashboardHost::widget_context`]). L'identité ne vient QUE du principal et de
//! `resolve_user` ; aucun nom d'utilisateur ni aucun contexte n'entre par la requête
//! (`Must not` de `./host.sdd`). Lecture seule : le crochet n'écrit jamais en base.

use std::collections::BTreeMap;

use miryad_core::auth::AuthPrincipal;
use miryad_core::dashboards::DashboardRouteHost;
use miryad_core::dashboards::RouteRefusal;
use sea_orm::DatabaseConnection;

use super::screen::Screen;

/// Crochet de vanyline : traduit les paramètres de la requête en `screen` et en contexte de
/// script, en vérifiant que les projets et les sandboxes nommés appartiennent à l'appelant
/// (`Must` de `./host.sdd`). Toute requête hors contrat — scope inconnu, paramètre absent ou
/// vide, ressource d'un autre — est un [`RouteRefusal`] rendu par la route en `400`
/// (`MRD-DASHBOARDS-030`) ou en `422` (`MRD-DASHBOARDS-031`), sans révéler l'existence de la
/// ressource. Une panne de base dans le crochet se voit comme un refus : le trait n'a aucun
/// canal pour un `500` (les appels base de la route, eux, le rendent).
pub struct VnlDashboardHost {
    db: DatabaseConnection,
}

impl VnlDashboardHost {
    /// Crochet sur la connexion de l'application — lecture seule (`Must not` de `./host.sdd`).
    #[must_use]
    pub fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

#[async_trait::async_trait]
impl DashboardRouteHost for VnlDashboardHost {
    /// `Must` de `./host.sdd` : `scope=home` → `home` ; `scope=project&project=<nom>` →
    /// `project/<id>` ; `scope=sandbox&sandbox=<nom K8s>` → `sandbox/<id du projet de la
    /// sandbox>`, le tout vérifié comme appartenant à l'appelant. Scope inconnu, paramètre absent
    /// ou vide, ressource d'un autre : refus — sans révéler l'existence de la ressource.
    async fn screen(
        &self,
        _principal: &AuthPrincipal,
        user_id: i32,
        params: &BTreeMap<String, String>,
    ) -> Result<String, RouteRefusal> {
        use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

        use crate::db::entities::{projects, sandboxes};

        let scope = params
            .get("scope")
            .map(String::as_str)
            .ok_or(RouteRefusal)?;
        match scope {
            "home" => Ok(Screen::Home.to_string()),
            "project" => {
                let nom = non_vide(params.get("project")).ok_or(RouteRefusal)?;
                // Clé = nom du projet, borné au propriétaire : jamais ambigu.
                let projet = projects::Entity::find()
                    .filter(projects::Column::OwnerId.eq(user_id))
                    .filter(projects::Column::Name.eq(nom))
                    .one(&self.db)
                    .await
                    .map_err(|_| RouteRefusal)?
                    .ok_or(RouteRefusal)?;
                Ok(Screen::Project(projet.id).to_string())
            }
            "sandbox" => {
                let nom = non_vide(params.get("sandbox")).ok_or(RouteRefusal)?;
                // La vue de sandbox est celle de son PROJET : la clé d'écran est le projet de la
                // sandbox. Clé = nom K8s de la CR (`cr_name`), unique par propriétaire.
                let sandbox = sandboxes::Entity::find()
                    .filter(sandboxes::Column::OwnerId.eq(user_id))
                    .filter(sandboxes::Column::CrName.eq(nom))
                    .one(&self.db)
                    .await
                    .map_err(|_| RouteRefusal)?
                    .ok_or(RouteRefusal)?;
                let projet = projects::Entity::find_by_id(sandbox.project_id)
                    .one(&self.db)
                    .await
                    .map_err(|_| RouteRefusal)?
                    .ok_or(RouteRefusal)?;
                Ok(Screen::Sandbox(projet.id).to_string())
            }
            _ => Err(RouteRefusal),
        }
    }

    /// `Must` de `./host.sdd` : `home` → `G_home` ; `project/<id>` → `H_project_<nom>` du projet
    /// de l'écran, relu pour l'appelant ; `sandbox/<id>` → `H_sandbox_<owner>_<sandbox>`,
    /// l'Owner K8s lié à l'appelant et la sandbox nommée vérifiée comme sandbox DE CE projet.
    /// Écran illisible, projet disparu ou d'autrui, sandbox qui n'est pas de ce projet, appelant
    /// sans Owner lié : refus.
    async fn widget_context(
        &self,
        _principal: &AuthPrincipal,
        user_id: i32,
        screen: &str,
        params: &BTreeMap<String, String>,
    ) -> Result<Option<String>, RouteRefusal> {
        use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

        use crate::db::entities::{owner_links, projects, sandboxes};
        use crate::sessions::catalog::G_HOME;
        use crate::sessions::{h_project_id, h_sandbox_id};

        let ecran = Screen::parse(screen).ok_or(RouteRefusal)?;
        let contexte = match ecran {
            Screen::Home => G_HOME.to_string(),
            Screen::Project(id) => {
                let projet = projects::Entity::find()
                    .filter(projects::Column::Id.eq(id))
                    .filter(projects::Column::OwnerId.eq(user_id))
                    .one(&self.db)
                    .await
                    .map_err(|_| RouteRefusal)?
                    .ok_or(RouteRefusal)?;
                h_project_id(&projet.name)
            }
            Screen::Sandbox(id) => {
                let nom = non_vide(params.get("sandbox")).ok_or(RouteRefusal)?;
                let lien = owner_links::Entity::find()
                    .filter(owner_links::Column::UserId.eq(user_id))
                    .one(&self.db)
                    .await
                    .map_err(|_| RouteRefusal)?;
                let proprietaire = lien
                    .and_then(|lien| lien.k8s_owner_name)
                    .ok_or(RouteRefusal)?;
                // La sandbox nommée doit être une sandbox DE CE projet — clé = nom K8s
                // (`cr_name`), unique par propriétaire.
                sandboxes::Entity::find()
                    .filter(sandboxes::Column::OwnerId.eq(user_id))
                    .filter(sandboxes::Column::CrName.eq(nom))
                    .filter(sandboxes::Column::ProjectId.eq(id))
                    .one(&self.db)
                    .await
                    .map_err(|_| RouteRefusal)?
                    .ok_or(RouteRefusal)?;
                h_sandbox_id(&proprietaire, nom)
            }
        };
        Ok(Some(contexte))
    }
}

/// Le paramètre d'écran, `Some` seulement s'il est présent et non vide.
fn non_vide(value: Option<&String>) -> Option<&str> {
    value.map(String::as_str).filter(|v| !v.is_empty())
}

// ---------------------------------------------------------------------------
// Tests — tâche 0.2.0 (`./host.sdd`) : les Scenario de `./resolve.sdd` et `../widgets/run.sdd`
// (specs retirées avec leur code) rejoués contre les routes montées de la crate, plus les deux
// Scenario neufs de `./host.sdd`.
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use miryad_core::dashboards::DashboardDefaults as _;
    use miryad_core::dashboards::scripted::MemoryWidgetCache;
    use miryad_core::dashboards::scripted::ScriptExecutor;
    use miryad_core::users::resolve_user;
    use sea_orm::{ActiveValue::NotSet, ConnectionTrait, EntityTrait, Set, Statement};
    use serde_json::{Value, json};
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex, PoisonError};
    use tower::ServiceExt;

    use crate::AppState;
    use crate::db::test_support::real_db;
    use crate::widgets::runtime::WidgetRuntime;

    /// `AppState` de test (même forme que `test_state` de `../../main.rs`) sur base réelle.
    fn state_with(db: sea_orm::DatabaseConnection) -> AppState {
        AppState {
            config: crate::config::Config {
                oidc_issuer_url: "https://issuer.example.com".to_string(),
                oidc_client_id: "client-id".to_string(),
                oidc_client_secret: "client-secret".to_string(),
                oidc_redirect_url: "https://app.example.com/callback".to_string(),
                oidc_scopes: vec![],
                oidc_ca_cert: None,
                oidc_connect_timeout: std::time::Duration::from_secs(5),
                oidc_timeout: std::time::Duration::from_secs(15),
                cookie_secret: "0".repeat(64),
                database_url: "sqlite::memory:".to_string(),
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
                prometheus_url: None,
                prometheus_tenant: None,
                prometheus_token: None,
                prometheus_username: None,
                prometheus_password: None,
            },
            cookie_key: cookie::Key::from(&[0u8; 64]),
            k8s: std::sync::Arc::new(tokio::sync::Mutex::new(None)),
            auth: crate::auth::test_support::test_auth_state_with_db(db),
            shared_sandbox_state: crate::ws::sandbox_state::SharedState::new(),
            workflow: None,
            feeds: None,
            widgets: WidgetRuntime::pour_tests(),
        }
    }

    /// Crée l'utilisateur `subject` (via `resolve_user`, source de l'identité) et rend son
    /// cookie de session (même clé que `test_auth_state_with_db`).
    async fn session_cookie(state: &AppState, subject: &str) -> String {
        resolve_user(&state.auth.db, subject, None)
            .await
            .expect("l'utilisateur se résout");
        let identity = miryad_core::auth::OidcIdentity {
            id_token: "e30.eyJleHAiOjQxMDI0NDQ4MDB9.signature".to_string(),
            subject: subject.to_string(),
            email: None,
            preferred_username: None,
        };
        miryad_core::auth::cookie::build_set_cookie(
            &identity,
            &cookie::Key::from(&[0u8; 64]),
            false,
        )
        .split(';')
        .next()
        .expect("le cookie porte un couple nom=valeur")
        .to_string()
    }

    /// Le routeur de test : les deux routeurs de la crate montés comme `../../main.rs`
    /// (`./host.sdd`, `Must`) plus le CRUD générique de la ressource `dashboards`.
    fn router(state: AppState, runtime: &WidgetRuntime) -> Router {
        let hote: Arc<dyn DashboardRouteHost> =
            Arc::new(VnlDashboardHost::new(state.auth.db.clone()));
        Router::new()
            .merge(miryad_core::dashboards::dashboard_routes::<AppState>(
                Arc::clone(&hote),
            ))
            .merge(
                miryad_core::dashboards::dashboard_widget_routes::<AppState>(
                    hote,
                    // Le contexte vient toujours du crochet (`widget_context` rend `Some`) : la
                    // résolution d'écran du service n'est jamais consultée (`execute_in`).
                    runtime.service_for(String::new()),
                ),
            )
            .merge(miryad_core::rest::resource_router::<
                miryad_core::dashboards::entity::Entity,
                AppState,
            >())
            .with_state(state)
    }

    /// Résolution authentifiée : statut et corps BRUT (le corps est du JSON en succès, du
    /// texte porteur du code en refus — le rendu est celui de la crate).
    async fn resoudre(app: &Router, cookie: &str, query: &str) -> (StatusCode, String) {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/v1/dashboards/resolve?{query}"))
                    .header("Cookie", cookie)
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur répond");
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .expect("le corps se lit");
        (status, String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Exécution authentifiée d'un widget scripté : statut et corps BRUT.
    async fn executer_route(app: &Router, cookie: &str, corps: Value) -> (StatusCode, String) {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/dashboards/widgets/run")
                    .header("Cookie", cookie)
                    .header("Content-Type", "application/json")
                    .body(Body::from(corps.to_string()))
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur répond");
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .expect("le corps se lit");
        (status, String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Corps JSON d'une requête d'exécution : tableau, widget, puis champs additionnels
    /// (`refresh`, `sandbox`, un `script` que la route doit ignorer).
    fn requete(tableau: i32, widget: &str, champs: Value) -> Value {
        let mut objet = match json!({"dashboard": tableau, "widget": widget}) {
            Value::Object(o) => o,
            _ => serde_json::Map::new(),
        };
        if let Value::Object(additionnels) = champs {
            objet.extend(additionnels);
        }
        Value::Object(objet)
    }

    /// Projet `name` de `owner` créé pour le test (identifiant de la clé d'écran).
    async fn projet_de_test(db: &sea_orm::DatabaseConnection, owner: i32, name: &str) -> i32 {
        crate::db::entities::projects::Entity::insert(crate::db::entities::projects::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            name: Set(name.to_string()),
            missing_since: NotSet,
            created_at: NotSet,
        })
        .exec(db)
        .await
        .expect("le projet s'insère")
        .last_insert_id
    }

    /// Sandbox `name` de `project` pour `owner` (fixture) : `cr_name` = `name`, nom affiché
    /// préfixé `n-` (jamais une clé).
    async fn sandbox_de_test(
        db: &sea_orm::DatabaseConnection,
        owner: i32,
        project: i32,
        name: &str,
    ) -> i32 {
        crate::db::entities::sandboxes::Entity::insert(
            crate::db::entities::sandboxes::ActiveModel {
                id: NotSet,
                owner_id: Set(owner),
                project_id: Set(project),
                name: Set(format!("n-{name}")),
                cr_name: Set(name.to_string()),
                missing_since: NotSet,
                created_at: NotSet,
            },
        )
        .exec(db)
        .await
        .expect("la sandbox s'insère")
        .last_insert_id
    }

    /// Lien d'Owner K8s de `user_id` vers `owner` (`Must` du contexte sandbox).
    async fn semer_lien(db: &sea_orm::DatabaseConnection, user_id: i32, owner: &str) {
        crate::db::entities::owner_links::Entity::insert(
            crate::db::entities::owner_links::ActiveModel {
                id: NotSet,
                user_id: Set(user_id),
                k8s_owner_name: Set(Some(owner.to_string())),
            },
        )
        .exec(db)
        .await
        .expect("le lien d'owner s'insère");
    }

    /// `AuthPrincipal` pour les crochets appelés directement — la couche ressource n'est pas
    /// empruntée ici, le propriétaire est posé colonne par colonne.
    fn principal(subject: &str) -> miryad_core::auth::AuthPrincipal {
        miryad_core::auth::AuthPrincipal {
            subject: subject.to_string(),
            email: None,
            preferred_username: None,
            source: miryad_core::auth::PrincipalSource::ApiToken { token_id: 1 },
        }
    }

    /// Paramètres de requête sous la forme du trait (`BTreeMap`).
    fn params(paires: &[(&str, &str)]) -> BTreeMap<String, String> {
        paires
            .iter()
            .map(|(cle, valeur)| (cle.to_string(), valeur.to_string()))
            .collect()
    }

    /// Un `body` valide de deux widgets (`markdown` exige `text` — schéma du type générique ;
    /// `chat` config objet vide).
    fn corps_valide() -> miryad_core::dashboards::DashboardBody {
        use miryad_core::dashboards::{DashboardBody, Layout, Widget};
        DashboardBody {
            layout: Layout { columns: 12 },
            widgets: vec![
                Widget {
                    id: "w-note".to_string(),
                    widget_type: "markdown".to_string(),
                    config: json!({ "text": "perso" }),
                    x: 0,
                    y: 0,
                    w: 6,
                    h: 4,
                },
                Widget {
                    id: "w-chat".to_string(),
                    widget_type: "chat".to_string(),
                    config: json!({}),
                    x: 6,
                    y: 0,
                    w: 6,
                    h: 4,
                },
            ],
        }
    }

    /// Insère une ligne `custom` de `subject` sur `ecran`, EN EXERCANT LE HOOK de l'entité
    /// (le chemin de création contracté, pas un contournement). Le hook valide contre le
    /// registre configuré : la configuration de la crate doit être posée au préalable.
    async fn insert_custom_hook(
        db: &sea_orm::DatabaseConnection,
        subject: &str,
        ecran: &str,
    ) -> i32 {
        use miryad_core::dashboards::entity::{ActiveModel, Entity};
        use miryad_core::resource::MiryadResource;
        crate::dashboards::configuration_garantie();
        let owner = resolve_user(db, subject, None).await.expect("user").id;
        let active = ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            screen: Set(ecran.to_string()),
            kind: Set("custom".to_string()),
            title: Set("Mon tableau".to_string()),
            body: Set(corps_valide()),
            created_at: NotSet,
            updated_at: NotSet,
        };
        let active = Entity::before_create(db, active, &principal(subject))
            .await
            .expect("le hook accepte la définition valide");
        Entity::insert(active)
            .exec(db)
            .await
            .expect("la ligne s'insère")
            .last_insert_id
    }

    /// Pose une ligne EN DIRECT sur `miryad_dashboards` (hook non exercé : la forme de la
    /// définition est libre, seul l'écran et le propriétaire comptent) — sert à poser la ligne
    /// d'autrui SUR l'écran de l'appelant ou un tableau scripté.
    async fn semer_ligne(
        db: &sea_orm::DatabaseConnection,
        owner: i32,
        ecran: &str,
        corps: miryad_core::dashboards::DashboardBody,
    ) -> i32 {
        use miryad_core::dashboards::entity::{ActiveModel, Entity};
        let maintenant = chrono::Utc::now();
        Entity::insert(ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            screen: Set(ecran.to_string()),
            kind: Set("custom".to_string()),
            title: Set("Tableau".to_string()),
            body: Set(corps),
            created_at: Set(maintenant),
            updated_at: Set(maintenant),
        })
        .exec(db)
        .await
        .expect("le tableau s'insère")
        .last_insert_id
    }

    /// Corps d'un tableau : un widget `scripted` (`tests`) et un widget `markdown` (`note`).
    fn corps_scripte(script: &str) -> miryad_core::dashboards::DashboardBody {
        use miryad_core::dashboards::{DashboardBody, Layout, Widget};
        DashboardBody {
            layout: Layout { columns: 12 },
            widgets: vec![
                Widget {
                    id: "tests".to_string(),
                    widget_type: "scripted".to_string(),
                    config: json!({ "script": script }),
                    x: 0,
                    y: 0,
                    w: 6,
                    h: 4,
                },
                Widget {
                    id: "note".to_string(),
                    widget_type: "markdown".to_string(),
                    config: json!({ "text": "perso" }),
                    x: 6,
                    y: 0,
                    w: 6,
                    h: 4,
                },
            ],
        }
    }

    /// Un appel reçu par l'exécuteur factice.
    #[derive(Clone, Debug, PartialEq)]
    struct Appel {
        contexte: String,
        sujet: String,
        source: String,
    }

    /// Exécuteur factice : enregistre chaque appel et rend les sorties de sa file, puis un
    /// `bar` valide.
    struct ExecuteurFactice {
        appels: Mutex<Vec<Appel>>,
        reponses: Mutex<VecDeque<Value>>,
    }

    impl ExecuteurFactice {
        fn nouveau() -> Arc<Self> {
            Arc::new(Self {
                appels: Mutex::new(Vec::new()),
                reponses: Mutex::new(VecDeque::new()),
            })
        }

        fn avec_sorties(sorties: Vec<Value>) -> Arc<Self> {
            let exec = Self::nouveau();
            *exec.reponses.lock().unwrap_or_else(PoisonError::into_inner) = sorties.into();
            exec
        }

        fn appels(&self) -> Vec<Appel> {
            self.appels
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }
    }

    fn sortie_bar() -> Value {
        json!({"type": "bar", "config": {"data": [{"label": "ok", "value": 0.93}]}})
    }

    #[async_trait::async_trait]
    impl ScriptExecutor for ExecuteurFactice {
        async fn execute(
            &self,
            context: &str,
            subject: &str,
            source: &str,
            _cancel: &vynil_core::cancel::CancelToken,
        ) -> Result<Value, miryad_core::dashboards::DashboardsError> {
            self.appels
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(Appel {
                    contexte: context.to_string(),
                    sujet: subject.to_string(),
                    source: source.to_string(),
                });
            let suivante = self
                .reponses
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .pop_front();
            Ok(suivante.unwrap_or_else(sortie_bar))
        }
    }

    /// Runtime de test sur un exécuteur factice (cache mémoire à l'horloge système).
    fn runtime_avec(exec: &Arc<ExecuteurFactice>) -> WidgetRuntime {
        WidgetRuntime::with_executor(
            exec.clone(),
            Arc::new(MemoryWidgetCache::new(Arc::new(chrono::Utc::now))),
        )
    }

    /// Support : capture des messages `tracing` émis pendant une fermeture (motif de
    /// `../sessions/events.rs`) — les identifiants journalisés sont un contrat.
    fn capture_logs<T>(f: impl FnOnce() -> T) -> (Vec<String>, T) {
        use std::io::Write;

        #[derive(Clone, Default)]
        struct Buf(Arc<Mutex<Vec<u8>>>);
        struct BufWriter(Buf);
        impl Write for BufWriter {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0
                    .0
                    .lock()
                    .expect("tampon de capture jamais corrompu")
                    .extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        impl tracing_subscriber::fmt::MakeWriter<'_> for Buf {
            type Writer = BufWriter;
            fn make_writer(&self) -> Self::Writer {
                BufWriter(self.clone())
            }
        }

        let buf = Buf::default();
        let subscriber = tracing_subscriber::fmt::Subscriber::builder()
            .with_writer(buf.clone())
            .with_ansi(false)
            .with_max_level(tracing::Level::ERROR)
            .finish();
        let sortie = tracing::subscriber::with_default(subscriber, f);
        let octets = {
            let mut garde = buf.0.lock().expect("tampon de capture jamais corrompu");
            std::mem::take(&mut *garde)
        };
        (
            String::from_utf8_lossy(&octets)
                .lines()
                .map(str::to_owned)
                .collect(),
            sortie,
        )
    }

    // -----------------------------------------------------------------------
    // Crochets appelés directement (`Must` de `./host.sdd`)
    // -----------------------------------------------------------------------

    /// `Must` de `./host.sdd` (`screen`) : `scope=home` → `home` ; `scope=project` →
    /// `project/<id>` ; `scope=sandbox` → `sandbox/<id du projet de la sandbox>` ; le tout
    /// vérifié comme appartenant à l'appelant. Scope inconnu, paramètre absent ou vide,
    /// ressource d'autrui : refus.
    #[tokio::test]
    async fn screen_traduit_les_ecrans_de_l_appelant_seuls() {
        let db = real_db().await;
        let alice = resolve_user(&db, "alice", None).await.expect("alice").id;
        let ben = resolve_user(&db, "ben", None).await.expect("ben").id;
        let p1 = projet_de_test(&db, alice, "p1").await;
        sandbox_de_test(&db, alice, p1, "s1").await;
        let pb = projet_de_test(&db, ben, "pb").await;
        sandbox_de_test(&db, ben, pb, "sb-ben").await;
        let hote = VnlDashboardHost::new(db);
        let appelant = principal("alice");

        assert_eq!(
            hote.screen(&appelant, alice, &params(&[("scope", "home")]))
                .await
                .expect("scope=home est accepté"),
            "home"
        );
        assert_eq!(
            hote.screen(
                &appelant,
                alice,
                &params(&[("scope", "project"), ("project", "p1")])
            )
            .await
            .expect("le projet de l'appelant est accepté"),
            format!("project/{p1}")
        );
        assert_eq!(
            hote.screen(
                &appelant,
                alice,
                &params(&[("scope", "sandbox"), ("sandbox", "s1")])
            )
            .await
            .expect("la sandbox de l'appelant est acceptée"),
            format!("sandbox/{p1}"),
            "la vue de sandbox est celle de son projet"
        );

        for refuses in [
            vec![("scope", "project"), ("project", "pb")],
            vec![("scope", "sandbox"), ("sandbox", "sb-ben")],
            vec![("scope", "global")],
            vec![],
            vec![("scope", "project")],
            vec![("scope", "project"), ("project", "")],
            vec![("scope", "sandbox"), ("sandbox", "")],
        ] {
            assert!(
                hote.screen(&appelant, alice, &params(&refuses))
                    .await
                    .is_err(),
                "{refuses:?} doit être refusé"
            );
        }
    }

    /// `Must` de `./host.sdd` (`widget_context`) : `home` → `G_home` ; `project/<id>` →
    /// `H_project_<nom>` ; `sandbox/<id>` → `H_sandbox_<owner>_<sandbox>` avec `<owner>` lié à
    /// l'appelant et `<sandbox>` vérifiée comme sandbox de ce projet. Impossible ⇒ refus.
    #[tokio::test]
    async fn widget_context_traduit_les_ecrans_de_l_appelant_seuls() {
        let db = real_db().await;
        let alice = resolve_user(&db, "alice", None).await.expect("alice").id;
        let ben = resolve_user(&db, "ben", None).await.expect("ben").id;
        semer_lien(&db, alice, "ana-owner").await;
        let web = projet_de_test(&db, alice, "web").await;
        sandbox_de_test(&db, alice, web, "dev").await;
        let autre = projet_de_test(&db, alice, "autre").await;
        let prives = projet_de_test(&db, ben, "prive").await;
        // Ben a bien une sandbox `dev`, dans SON projet — sans lien d'Owner, son contexte
        // sandbox est impossible pour lui comme pour alice.
        sandbox_de_test(&db, ben, prives, "dev").await;
        let hote = VnlDashboardHost::new(db);
        let appelant = principal("alice");
        let vide = params(&[]);

        assert_eq!(
            hote.widget_context(&appelant, alice, "home", &vide)
                .await
                .expect("home a un contexte"),
            Some("G_home".to_string())
        );
        assert_eq!(
            hote.widget_context(&appelant, alice, &format!("project/{web}"), &vide)
                .await
                .expect("le projet de l'appelant a un contexte"),
            Some("H_project_web".to_string())
        );
        assert_eq!(
            hote.widget_context(
                &appelant,
                alice,
                &format!("sandbox/{web}"),
                &params(&[("sandbox", "dev")])
            )
            .await
            .expect("la sandbox de ce projet a un contexte"),
            Some("H_sandbox_ana-owner_dev".to_string())
        );

        // (1) écran sandbox sans paramètre `sandbox`.
        assert!(
            hote.widget_context(&appelant, alice, &format!("sandbox/{web}"), &vide)
                .await
                .is_err(),
            "écran sandbox sans `sandbox` : refus"
        );
        // (2) la sandbox nommée n'est pas de CE projet.
        assert!(
            hote.widget_context(
                &appelant,
                alice,
                &format!("sandbox/{autre}"),
                &params(&[("sandbox", "dev")])
            )
            .await
            .is_err(),
            "sandbox d'un autre projet : refus"
        );
        // (3) le projet de l'écran appartient à un autre compte.
        assert!(
            hote.widget_context(&appelant, alice, &format!("project/{prives}"), &vide)
                .await
                .is_err(),
            "projet d'autrui : refus"
        );
        // (4) appelant sans Owner lié.
        assert!(
            hote.widget_context(
                &principal("ben"),
                ben,
                &format!("sandbox/{prives}"),
                &params(&[("sandbox", "dev")])
            )
            .await
            .is_err(),
            "appelant sans Owner lié : refus"
        );
        // (5) écran illisible.
        assert!(
            hote.widget_context(&appelant, alice, "nimportequoi", &vide)
                .await
                .is_err(),
            "écran illisible : refus"
        );
    }

    // -----------------------------------------------------------------------
    // Résolution — Scenario `les écrans de l'appelant seulement` de `./host.sdd` et
    // Scenario de l'ancien `./resolve.sdd`, contre `GET /api/v1/dashboards/resolve`.
    // -----------------------------------------------------------------------

    /// Scenario: `sans personnalisation, le défaut` — 200, `origin: "default"`, `dashboard.id`
    /// nul, `screen` = `project/<id>`, widgets du défaut livré.
    #[tokio::test]
    async fn sans_personnalisation_le_defaut_est_rendu() {
        crate::dashboards::configuration_garantie();
        let state = state_with(real_db().await);
        let cookie = session_cookie(&state, "alice").await;
        let alice = resolve_user(&state.auth.db, "alice", None)
            .await
            .expect("alice")
            .id;
        let p1 = projet_de_test(&state.auth.db, alice, "p1").await;
        let app = router(state, &WidgetRuntime::pour_tests());

        let (status, corps) = resoudre(&app, &cookie, "scope=project&project=p1").await;
        assert_eq!(status, StatusCode::OK, "{corps}");
        let json: Value = serde_json::from_str(&corps).expect("corps JSON");
        assert_eq!(json["origin"], json!("default"));
        assert_eq!(json["dashboard"]["id"], Value::Null);
        let ecran = format!("project/{p1}");
        assert_eq!(
            json["dashboard"]["screen"],
            json!(ecran),
            "`screen` remplace `scope`/`project`/`sandbox`"
        );
        let defaut = crate::dashboards::defaults::DefaultDashboards::new(true)
            .default_for(&ecran)
            .expect("défaut projet");
        let rendus: Vec<String> = json["dashboard"]["widgets"]
            .as_array()
            .expect("widgets")
            .iter()
            .map(|w| w["type"].as_str().expect("type").to_string())
            .collect();
        assert_eq!(
            rendus,
            defaut
                .widgets
                .iter()
                .map(|w| w.widget_type.clone())
                .collect::<Vec<_>>(),
            "les widgets du défaut livré, dans son ordre"
        );
    }

    /// Scenario: `la personnalisation de l'appelant prime` — `origin: "custom"`, l'identifiant
    /// de la ligne et ses widgets SEULS (aucun widget du défaut ajouté).
    #[tokio::test]
    async fn la_personnalisation_de_l_appelant_prime() {
        crate::dashboards::configuration_garantie();
        let state = state_with(real_db().await);
        let cookie = session_cookie(&state, "alice").await;
        let alice = resolve_user(&state.auth.db, "alice", None)
            .await
            .expect("alice")
            .id;
        let p1 = projet_de_test(&state.auth.db, alice, "p1").await;
        let ecran = format!("project/{p1}");
        let id = insert_custom_hook(&state.auth.db, "alice", &ecran).await;
        let app = router(state, &WidgetRuntime::pour_tests());

        let (status, corps) = resoudre(&app, &cookie, "scope=project&project=p1").await;
        assert_eq!(status, StatusCode::OK, "{corps}");
        let json: Value = serde_json::from_str(&corps).expect("corps JSON");
        assert_eq!(json["origin"], json!("custom"));
        assert_eq!(json["dashboard"]["id"], json!(id));
        assert_eq!(json["dashboard"]["screen"], json!(ecran));
        let rendus: Vec<String> = json["dashboard"]["widgets"]
            .as_array()
            .expect("widgets")
            .iter()
            .map(|w| w["id"].as_str().expect("id").to_string())
            .collect();
        assert_eq!(
            rendus,
            ["w-note", "w-chat"],
            "les widgets de la ligne seuls"
        );
    }

    /// Scenario: `la vue de sandbox est celle du projet` — la personnalisation écrite sur
    /// `sandbox/<id du projet>` s'applique aux DEUX sandboxes du projet ; `screen` vaut
    /// `sandbox/<id>`.
    #[tokio::test]
    async fn la_vue_de_sandbox_est_celle_du_projet() {
        crate::dashboards::configuration_garantie();
        let state = state_with(real_db().await);
        let cookie = session_cookie(&state, "alice").await;
        let alice = resolve_user(&state.auth.db, "alice", None)
            .await
            .expect("alice")
            .id;
        let p1 = projet_de_test(&state.auth.db, alice, "p1").await;
        sandbox_de_test(&state.auth.db, alice, p1, "s1").await;
        sandbox_de_test(&state.auth.db, alice, p1, "s2").await;
        let ecran = format!("sandbox/{p1}");
        insert_custom_hook(&state.auth.db, "alice", &ecran).await;
        let app = router(state, &WidgetRuntime::pour_tests());

        for sandbox in ["s1", "s2"] {
            let (status, corps) =
                resoudre(&app, &cookie, &format!("scope=sandbox&sandbox={sandbox}")).await;
            assert_eq!(status, StatusCode::OK, "{sandbox} : {corps}");
            let json: Value = serde_json::from_str(&corps).expect("corps JSON");
            assert_eq!(
                json["origin"],
                json!("custom"),
                "la personnalisation du projet depuis {sandbox}"
            );
            assert_eq!(json["dashboard"]["screen"], json!(ecran));
            let rendus: Vec<String> = json["dashboard"]["widgets"]
                .as_array()
                .expect("widgets")
                .iter()
                .map(|w| w["id"].as_str().expect("id").to_string())
                .collect();
            assert_eq!(
                rendus,
                ["w-note", "w-chat"],
                "même personnalisation pour {sandbox}"
            );
        }
    }

    /// Scenario: `la personnalisation d'autrui est invisible` — la ligne d'un autre utilisateur
    /// POSÉE SUR LE MÊME ÉCRAN de l'appelant ne filtre pas : `origin: "default"`.
    #[tokio::test]
    async fn la_personnalisation_d_autrui_est_invisible() {
        crate::dashboards::configuration_garantie();
        let state = state_with(real_db().await);
        let cookie = session_cookie(&state, "alice").await;
        let alice = resolve_user(&state.auth.db, "alice", None)
            .await
            .expect("alice")
            .id;
        let p1 = projet_de_test(&state.auth.db, alice, "p1").await;
        let ben = resolve_user(&state.auth.db, "ben", None)
            .await
            .expect("ben")
            .id;
        // La ligne de ben porte l'écran D'ALICE : seul le filtre propriétaire la rend invisible.
        semer_ligne(
            &state.auth.db,
            ben,
            &format!("project/{p1}"),
            corps_valide(),
        )
        .await;
        let app = router(state, &WidgetRuntime::pour_tests());

        let (status, corps) = resoudre(&app, &cookie, "scope=project&project=p1").await;
        assert_eq!(status, StatusCode::OK, "{corps}");
        let json: Value = serde_json::from_str(&corps).expect("corps JSON");
        assert_eq!(
            json["origin"],
            json!("default"),
            "la ligne d'autrui est invisible (filtre owner)"
        );
    }

    /// Scenario: `écran impossible` — scope inconnu, paramètre absent ou vide, projet ou sandbox
    /// d'autrui : 400 portant `MRD-DASHBOARDS-030` à chaque fois, sans révéler qu'une ressource
    /// d'autrui existe (jamais le défaut en repli).
    #[tokio::test]
    async fn ecran_impossible() {
        crate::dashboards::configuration_garantie();
        let state = state_with(real_db().await);
        let cookie = session_cookie(&state, "alice").await;
        let alice = resolve_user(&state.auth.db, "alice", None)
            .await
            .expect("alice")
            .id;
        projet_de_test(&state.auth.db, alice, "p1").await;
        let ben = resolve_user(&state.auth.db, "ben", None)
            .await
            .expect("ben")
            .id;
        let pb = projet_de_test(&state.auth.db, ben, "pb").await;
        sandbox_de_test(&state.auth.db, ben, pb, "sb-ben").await;
        let app = router(state, &WidgetRuntime::pour_tests());

        for query in [
            "",
            "scope=",
            "scope=project",
            "scope=project&project=",
            "scope=project&project=pb",
            "scope=sandbox",
            "scope=sandbox&sandbox=",
            "scope=sandbox&sandbox=sb-ben",
            "scope=global",
        ] {
            let (status, corps) = resoudre(&app, &cookie, query).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{query} : {corps}");
            assert!(
                corps.contains("MRD-DASHBOARDS-030"),
                "le code 030 doit être rendu pour {query}, obtenu {corps}"
            );
            assert!(
                !corps.contains("pb") && !corps.contains("sb-ben"),
                "la ressource d'autrui ne se voit pas dans le refus : {corps}"
            );
        }
    }

    /// Le nom d'une sandbox est son nom K8s (`cr_name`), jamais le nom affiché.
    #[tokio::test]
    async fn la_sandbox_se_resout_par_son_nom_k8s() {
        crate::dashboards::configuration_garantie();
        let state = state_with(real_db().await);
        let cookie = session_cookie(&state, "alice").await;
        let alice = resolve_user(&state.auth.db, "alice", None)
            .await
            .expect("alice")
            .id;
        let p1 = projet_de_test(&state.auth.db, alice, "p1").await;
        sandbox_de_test(&state.auth.db, alice, p1, "p1-main").await;
        let app = router(state, &WidgetRuntime::pour_tests());

        let (status, corps) = resoudre(&app, &cookie, "scope=sandbox&sandbox=p1-main").await;
        assert_eq!(status, StatusCode::OK, "{corps}");
        let json: Value = serde_json::from_str(&corps).expect("corps JSON");
        assert_eq!(json["dashboard"]["screen"], json!(format!("sandbox/{p1}")));
        let (status, corps) = resoudre(&app, &cookie, "scope=sandbox&sandbox=n-p1-main").await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "le nom affiché n'est pas une clé : {corps}"
        );
    }

    /// Supprimer la personnalisation par `DELETE /api/v1/dashboards/{id}` (CRUD générique de la
    /// ressource `dashboards` de la crate) fait revenir la résolution au défaut.
    #[tokio::test]
    async fn rendre_les_defauts_revient_au_defaut() {
        crate::dashboards::configuration_garantie();
        let state = state_with(real_db().await);
        let cookie = session_cookie(&state, "alice").await;
        let alice = resolve_user(&state.auth.db, "alice", None)
            .await
            .expect("alice")
            .id;
        let p1 = projet_de_test(&state.auth.db, alice, "p1").await;
        let id = insert_custom_hook(&state.auth.db, "alice", &format!("project/{p1}")).await;
        let app = router(state, &WidgetRuntime::pour_tests());

        let (status, corps) = resoudre(&app, &cookie, "scope=project&project=p1").await;
        assert_eq!(status, StatusCode::OK, "{corps}");
        let json: Value = serde_json::from_str(&corps).expect("corps JSON");
        assert_eq!(json["origin"], json!("custom"), "avant : personnalisée");

        let supprime = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("DELETE")
                    .uri(format!("/api/v1/dashboards/{id}"))
                    .header("Cookie", &cookie)
                    .body(Body::empty())
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur répond");
        assert!(
            supprime.status().is_success(),
            "la suppression générique réussit : {}",
            supprime.status()
        );

        let (status, corps) = resoudre(&app, &cookie, "scope=project&project=p1").await;
        assert_eq!(status, StatusCode::OK, "{corps}");
        let json: Value = serde_json::from_str(&corps).expect("corps JSON");
        assert_eq!(json["origin"], json!("default"), "après : le défaut");
    }

    /// Une ligne stockée devenue invalide se VOIT — 500, marqueur `MRD-DASHBOARDS-001`
    /// JOURNALISÉ en error, jamais sur le fil et jamais un repli silencieux sur le défaut.
    /// Insertion en contournant le hook (SQL brut de test), 25 widgets. Test synchrone à
    /// runtime injecté pour pouvoir capturer les traces.
    #[test]
    fn une_ligne_stockee_corrompue_est_visible() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime de test");
        let (journaux, (status, corps)) = capture_logs(|| {
            runtime.block_on(async {
                use miryad_core::dashboards::{DashboardBody, Layout, Widget};
                let db = real_db().await;
                crate::dashboards::configuration_garantie();
                let user = resolve_user(&db, "alice", None).await.expect("user");
                let projet = projet_de_test(&db, user.id, "p1").await;
                let widgets: Vec<Widget> = (0..25)
                    .map(|i| Widget {
                        id: format!("w-{i}"),
                        widget_type: "chat".to_string(),
                        config: json!({}),
                        x: 0,
                        y: 0,
                        w: 1,
                        h: 1,
                    })
                    .collect();
                let corps_corrompu = DashboardBody {
                    layout: Layout { columns: 12 },
                    widgets,
                };
                let stmt = Statement::from_sql_and_values(
                    db.get_database_backend(),
                    "INSERT INTO miryad_dashboards (owner_id, screen, kind, title, body, created_at, updated_at) \
                     VALUES (?, ?, 'custom', 'Corrompu', ?, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)",
                    vec![
                        user.id.into(),
                        format!("project/{projet}").into(),
                        serde_json::to_string(&corps_corrompu)
                            .expect("le corps se sérialise")
                            .into(),
                    ],
                );
                db.execute_raw(stmt).await.expect("l'insertion brute passe");

                let state = state_with(db);
                let cookie = session_cookie(&state, "alice").await;
                let app = router(state, &WidgetRuntime::pour_tests());
                resoudre(&app, &cookie, "scope=project&project=p1").await
            })
        });
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(
            !corps.contains("MRD-DASHBOARDS-001"),
            "le 500 de la crate est générique, le détail ne voyage pas : {corps}"
        );
        assert!(
            !corps.contains("default"),
            "jamais un repli default silencieux : {corps}"
        );
        assert!(
            journaux.iter().any(|l| l.contains("MRD-DASHBOARDS-001")),
            "le marqueur doit être journalisé en error : {journaux:?}"
        );
    }

    /// Scenario `les écrans de l'appelant seulement` de `./host.sdd` : un projet et une sandbox
    /// de l'appelant, puis ceux d'un autre — mêmes résultats qu'avant pour les siens ; 400 ou
    /// 422 pour ceux d'autrui, sans révéler leur existence.
    #[tokio::test]
    async fn les_ecrans_de_l_appelant_seuls() {
        crate::dashboards::configuration_garantie();
        let db = real_db().await;
        let state = state_with(db.clone());
        let cookie_alice = session_cookie(&state, "alice").await;
        let alice = resolve_user(&db, "alice", None).await.expect("alice").id;
        let ben = resolve_user(&db, "ben", None).await.expect("ben").id;
        let p1 = projet_de_test(&db, alice, "p1").await;
        sandbox_de_test(&db, alice, p1, "s1").await;
        let pb = projet_de_test(&db, ben, "pb").await;
        sandbox_de_test(&db, ben, pb, "sb-ben").await;
        // Un tableau scripté de chacun, sur l'écran de son projet.
        let tableau_alice = semer_ligne(
            &db,
            alice,
            &format!("project/{p1}"),
            corps_scripte("40 + 2"),
        )
        .await;
        let tableau_ben = semer_ligne(&db, ben, &format!("project/{pb}"), corps_scripte("1")).await;
        let exec = ExecuteurFactice::nouveau();
        let app = router(state, &runtime_avec(&exec));

        // Les siens : mêmes résultats qu'avant — résolution puis exécution.
        let (status, corps) = resoudre(&app, &cookie_alice, "scope=project&project=p1").await;
        assert_eq!(status, StatusCode::OK, "{corps}");
        let json: Value = serde_json::from_str(&corps).expect("corps JSON");
        assert_eq!(json["dashboard"]["screen"], json!(format!("project/{p1}")));
        let (status, corps) = resoudre(&app, &cookie_alice, "scope=sandbox&sandbox=s1").await;
        assert_eq!(status, StatusCode::OK, "{corps}");
        let json: Value = serde_json::from_str(&corps).expect("corps JSON");
        assert_eq!(json["dashboard"]["screen"], json!(format!("sandbox/{p1}")));
        let (status, corps) = executer_route(
            &app,
            &cookie_alice,
            requete(tableau_alice, "tests", json!({})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{corps}");
        let json: Value = serde_json::from_str(&corps).expect("corps JSON");
        assert_eq!(
            json["status"],
            json!("ready"),
            "le widget de l'appelant s'exécute"
        );

        // Ceux d'autrui : 400 à la résolution, 404 à l'exécution — sans révéler leur existence.
        for query in ["scope=project&project=pb", "scope=sandbox&sandbox=sb-ben"] {
            let (status, corps) = resoudre(&app, &cookie_alice, query).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{query} : {corps}");
            assert!(corps.contains("MRD-DASHBOARDS-030"), "{query} : {corps}");
            assert!(
                !corps.contains("pb") && !corps.contains("sb-ben"),
                "la ressource d'autrui ne se voit pas : {corps}"
            );
        }
        let (status, corps) = executer_route(
            &app,
            &cookie_alice,
            requete(tableau_ben, "tests", json!({})),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::NOT_FOUND,
            "le tableau d'autrui est introuvable, sans distinction : {corps}"
        );
        assert!(
            !corps.contains("pb"),
            "le projet d'autrui ne se voit pas : {corps}"
        );
        assert_eq!(
            exec.appels().len(),
            1,
            "seul le widget de l'appelant a été exécuté"
        );
    }

    // -----------------------------------------------------------------------
    // Exécution — Scenario `contexte de la vue de sandbox` de `./host.sdd` et
    // Scenario de l'ancien `./widgets/run.sdd`, contre
    // `POST /api/v1/dashboards/widgets/run`.
    // -----------------------------------------------------------------------

    /// Scenario: `exécution puis cache` — `ready` à chaque fois, `cached` faux, vrai, faux ;
    /// l'exécuteur est appelé deux fois.
    #[tokio::test]
    async fn execution_puis_cache() {
        crate::dashboards::configuration_garantie();
        let db = real_db().await;
        let state = state_with(db.clone());
        let cookie = session_cookie(&state, "ana").await;
        let ana = resolve_user(&db, "ana", None).await.expect("compte");
        let tableau = semer_ligne(&db, ana.id, "home", corps_scripte("40 + 2")).await;
        let exec = ExecuteurFactice::nouveau();
        let app = router(state, &runtime_avec(&exec));

        let premiere = executer_route(&app, &cookie, requete(tableau, "tests", json!({}))).await;
        let seconde = executer_route(&app, &cookie, requete(tableau, "tests", json!({}))).await;
        let troisieme = executer_route(
            &app,
            &cookie,
            requete(tableau, "tests", json!({"refresh": true})),
        )
        .await;

        for (expected, (status, corps)) in [(false, premiere), (true, seconde), (false, troisieme)]
        {
            assert_eq!(status, StatusCode::OK, "{corps}");
            let json: Value = serde_json::from_str(&corps).expect("corps JSON");
            assert_eq!(json["status"], json!("ready"), "{corps}");
            assert_eq!(json["output"]["type"], json!("bar"), "{corps}");
            assert_eq!(
                json["cached"],
                json!(expected),
                "cached attendu {expected} : {corps}"
            );
        }
        assert_eq!(
            exec.appels().len(),
            2,
            "l'exécuteur est appelé deux fois (refresh relance le calcul)"
        );
    }

    /// Scenario `contexte de la vue de sandbox` de `./host.sdd` : un widget d'un tableau
    /// `sandbox/<id de web>` exécuté avec `sandbox: "dev"` tourne dans le contexte
    /// `H_sandbox_<owner lié>_dev`.
    #[tokio::test]
    async fn contexte_de_la_vue_de_sandbox() {
        crate::dashboards::configuration_garantie();
        let db = real_db().await;
        let state = state_with(db.clone());
        let cookie = session_cookie(&state, "ana").await;
        let ana = resolve_user(&db, "ana", None).await.expect("compte");
        semer_lien(&db, ana.id, "ana-owner").await;
        let web = projet_de_test(&db, ana.id, "web").await;
        sandbox_de_test(&db, ana.id, web, "dev").await;
        let tableau = semer_ligne(&db, ana.id, &format!("sandbox/{web}"), corps_scripte("1")).await;
        let exec = ExecuteurFactice::nouveau();
        let app = router(state, &runtime_avec(&exec));

        let (status, corps) = executer_route(
            &app,
            &cookie,
            requete(tableau, "tests", json!({"sandbox": "dev"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{corps}");
        let json: Value = serde_json::from_str(&corps).expect("corps JSON");
        assert_eq!(json["status"], json!("ready"), "{corps}");
        let contextes: Vec<String> = exec.appels().into_iter().map(|a| a.contexte).collect();
        assert_eq!(
            contextes,
            vec!["H_sandbox_ana-owner_dev".to_string()],
            "le contexte est celui de la vue de sandbox"
        );
    }

    /// Scenario: `les écrans projet et sandbox ont leur contexte` — `H_project_web` puis
    /// `H_sandbox_<owner lié>_dev`.
    #[tokio::test]
    async fn les_ecrans_projet_et_sandbox_ont_leur_contexte() {
        crate::dashboards::configuration_garantie();
        let db = real_db().await;
        let state = state_with(db.clone());
        let cookie = session_cookie(&state, "ana").await;
        let ana = resolve_user(&db, "ana", None).await.expect("compte");
        semer_lien(&db, ana.id, "ana-owner").await;
        let projet = projet_de_test(&db, ana.id, "web").await;
        sandbox_de_test(&db, ana.id, projet, "dev").await;
        let tableau_projet = semer_ligne(
            &db,
            ana.id,
            &format!("project/{projet}"),
            corps_scripte("1"),
        )
        .await;
        let tableau_sandbox = semer_ligne(
            &db,
            ana.id,
            &format!("sandbox/{projet}"),
            corps_scripte("1"),
        )
        .await;
        let exec = ExecuteurFactice::nouveau();
        let app = router(state, &runtime_avec(&exec));

        executer_route(&app, &cookie, requete(tableau_projet, "tests", json!({}))).await;
        executer_route(
            &app,
            &cookie,
            requete(tableau_sandbox, "tests", json!({"sandbox": "dev"})),
        )
        .await;

        let contextes: Vec<String> = exec.appels().into_iter().map(|a| a.contexte).collect();
        assert_eq!(
            contextes,
            vec![
                "H_project_web".to_string(),
                "H_sandbox_ana-owner_dev".to_string()
            ]
        );
    }

    /// Scenario: `le tableau d'autrui est introuvable` — le tableau d'un autre utilisateur, un
    /// widget absent, un widget non scripté : 404 à chaque fois, sans distinction, rien n'est
    /// exécuté.
    #[tokio::test]
    async fn le_tableau_d_autrui_est_introuvable() {
        crate::dashboards::configuration_garantie();
        let db = real_db().await;
        let state = state_with(db.clone());
        let cookie = session_cookie(&state, "ana").await;
        let ben = resolve_user(&db, "ben", None).await.expect("compte de ben");
        let ana = resolve_user(&db, "ana", None).await.expect("compte d'ana");
        let tableau_de_ben = semer_ligne(&db, ben.id, "home", corps_scripte("1")).await;
        let tableau_d_ana = semer_ligne(&db, ana.id, "home", corps_scripte("1")).await;
        let exec = ExecuteurFactice::nouveau();
        let app = router(state, &runtime_avec(&exec));

        let mut corps_rendus = Vec::new();
        for requete in [
            requete(tableau_de_ben, "tests", json!({})),
            requete(tableau_d_ana, "absent", json!({})),
            requete(tableau_d_ana, "note", json!({})),
        ] {
            let (status, corps) = executer_route(&app, &cookie, requete).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{corps}");
            corps_rendus.push(corps);
        }
        assert!(
            corps_rendus.windows(2).all(|paire| paire[0] == paire[1]),
            "aucune distinction entre absent, d'autrui et non scripté : {corps_rendus:?}"
        );
        assert!(exec.appels().is_empty(), "rien n'est exécuté");
    }

    /// Scenario: `un contexte impossible est refusé` — écran sandbox sans `sandbox`, sandbox
    /// d'un autre projet, écran de projet appartenant à autrui, appelant sans Owner lié : 422
    /// portant `MRD-DASHBOARDS-031`, l'exécuteur n'est jamais appelé.
    #[tokio::test]
    async fn un_contexte_impossible_est_refuse() {
        crate::dashboards::configuration_garantie();
        let db = real_db().await;
        let state = state_with(db.clone());
        let cookie_ana = session_cookie(&state, "ana").await;
        let cookie_ben = session_cookie(&state, "ben").await;
        let ana = resolve_user(&db, "ana", None).await.expect("compte");
        let ben = resolve_user(&db, "ben", None).await.expect("compte de ben");
        semer_lien(&db, ana.id, "ana-owner").await;
        let projet_a = projet_de_test(&db, ana.id, "a").await;
        let projet_b = projet_de_test(&db, ana.id, "b").await;
        let projet_de_ben = projet_de_test(&db, ben.id, "prive").await;
        // La sandbox `dev` est une sandbox de `a` : elle n'est pas de `b`. Ben a la sienne dans
        // `prive` — seul son Owner lié manque.
        sandbox_de_test(&db, ana.id, projet_a, "dev").await;
        sandbox_de_test(&db, ben.id, projet_de_ben, "dev").await;

        let tableau_sans_sandbox = semer_ligne(
            &db,
            ana.id,
            &format!("sandbox/{projet_a}"),
            corps_scripte("1"),
        )
        .await;
        let tableau_sandbox_autre_projet = semer_ligne(
            &db,
            ana.id,
            &format!("sandbox/{projet_b}"),
            corps_scripte("1"),
        )
        .await;
        let tableau_projet_autrui = semer_ligne(
            &db,
            ana.id,
            &format!("project/{projet_de_ben}"),
            corps_scripte("1"),
        )
        .await;
        let tableau_sans_lien = semer_ligne(
            &db,
            ben.id,
            &format!("sandbox/{projet_de_ben}"),
            corps_scripte("1"),
        )
        .await;
        let exec = ExecuteurFactice::nouveau();
        let app = router(state, &runtime_avec(&exec));

        // (1) écran sandbox sans `sandbox` dans la requête.
        let (status, corps) = executer_route(
            &app,
            &cookie_ana,
            requete(tableau_sans_sandbox, "tests", json!({})),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{corps}");
        assert!(corps.contains("MRD-DASHBOARDS-031"), "{corps}");
        // (2) la sandbox nommée n'est pas de ce projet.
        let (status, corps) = executer_route(
            &app,
            &cookie_ana,
            requete(
                tableau_sandbox_autre_projet,
                "tests",
                json!({"sandbox": "dev"}),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{corps}");
        assert!(corps.contains("MRD-DASHBOARDS-031"), "{corps}");
        // (3) le projet de l'écran appartient à un autre compte.
        let (status, corps) = executer_route(
            &app,
            &cookie_ana,
            requete(tableau_projet_autrui, "tests", json!({})),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{corps}");
        assert!(corps.contains("MRD-DASHBOARDS-031"), "{corps}");
        // (4) appelant sans Owner lié.
        let (status, corps) = executer_route(
            &app,
            &cookie_ben,
            requete(tableau_sans_lien, "tests", json!({"sandbox": "dev"})),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{corps}");
        assert!(corps.contains("MRD-DASHBOARDS-031"), "{corps}");
        assert!(exec.appels().is_empty(), "l'exécuteur n'est jamais appelé");
    }

    /// Scenario: `une sortie hors contrat est un échec, sans cache` — un exécuteur qui rend
    /// `{type: "markdown", config: {}}` : `failed` avec un code `MRD-DASHBOARDS-021`, l'exécuteur
    /// est appelé deux fois (rien n'est mis en cache).
    #[tokio::test]
    async fn une_sortie_hors_contrat_est_un_echec_sans_cache() {
        crate::dashboards::configuration_garantie();
        let db = real_db().await;
        let state = state_with(db.clone());
        let cookie = session_cookie(&state, "ana").await;
        let ana = resolve_user(&db, "ana", None).await.expect("compte");
        let tableau = semer_ligne(&db, ana.id, "home", corps_scripte("1")).await;
        let markdown = json!({"type": "markdown", "config": {}});
        let exec = ExecuteurFactice::avec_sorties(vec![markdown.clone(), markdown]);
        let app = router(state, &runtime_avec(&exec));

        let mut codes = Vec::new();
        for _ in 0..2 {
            let (status, corps) =
                executer_route(&app, &cookie, requete(tableau, "tests", json!({}))).await;
            assert_eq!(status, StatusCode::OK, "{corps}");
            let json: Value = serde_json::from_str(&corps).expect("corps JSON");
            assert_eq!(json["status"], json!("failed"), "{corps}");
            codes.push(
                json["error"]["code"]
                    .as_str()
                    .expect("code de la crate")
                    .to_string(),
            );
        }

        assert_eq!(
            codes,
            vec![
                "MRD-DASHBOARDS-021".to_string(),
                "MRD-DASHBOARDS-021".to_string()
            ],
            "la sortie hors contrat est un échec porté par la crate"
        );
        assert_eq!(
            exec.appels().len(),
            2,
            "l'exécuteur est rappelé : rien n'est mis en cache"
        );
    }

    /// Non-régression : le script de la requête est ignoré, c'est celui de la définition qui est
    /// exécuté (`Must not` de l'ancien `./widgets/run.sdd`, repris par `./host.sdd`). Fige
    /// l'existant — passe d'emblée, c'est son rôle.
    #[tokio::test]
    async fn le_script_de_la_requete_est_ignore() {
        crate::dashboards::configuration_garantie();
        let db = real_db().await;
        let state = state_with(db.clone());
        let cookie = session_cookie(&state, "ana").await;
        let ana = resolve_user(&db, "ana", None).await.expect("compte");
        let tableau = semer_ligne(&db, ana.id, "home", corps_scripte("tableau-script")).await;
        let exec = ExecuteurFactice::nouveau();
        let app = router(state, &runtime_avec(&exec));

        let (status, corps) = executer_route(
            &app,
            &cookie,
            requete(tableau, "tests", json!({"script": "loop {}"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{corps}");

        let appels = exec.appels();
        assert_eq!(appels.len(), 1);
        assert_eq!(
            appels[0].source, "tableau-script",
            "script de la définition"
        );
    }
}
