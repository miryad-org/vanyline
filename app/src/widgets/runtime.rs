//! Exécution d'un script par le `ScriptRunner` de miryad-core — contrat : `./runtime.sdd`
//! (`dsd/app/widgets.md` `FR-3`, `FR-5`, `CON-3`, `DEC-2`). Le widget scripté est le
//! `WidgetService` de miryad-core : ce fichier construit une fois au démarrage ce que ce service
//! demande à l'hôte — l'exécuteur et ses plafonds, le cache, et la politique de durée de vie.
//! Ni cache, ni annulation, ni validation de sortie, ni traduction d'erreurs ne sont réimplémentés
//! ici (`Must not` de `./runtime.sdd`).

use std::sync::Arc;

use chrono::Utc;
use miryad_core::dashboards::scripted::Clock;
use miryad_core::dashboards::scripted::MemoryWidgetCache;
use miryad_core::dashboards::scripted::ScreenContext;
use miryad_core::dashboards::scripted::ScriptExecutor;
use miryad_core::dashboards::scripted::WidgetCache;
use miryad_core::dashboards::scripted::WidgetService;
use miryad_core::dashboards::scripted::WidgetServiceOptions;
use miryad_core::lymaille::SharedHost;
use miryad_core::lymaille::host_module::HostModules;
use miryad_core::lymaille::resource_module::ResourceRegistry;
use miryad_core::lymaille::script_runner::{ScriptDeps, ScriptLimits, ScriptRunner};

/// Contexte de script d'un appel (`./runtime.sdd`) : la crate demande l'écran du tableau, la
/// réponse est celle d'un appel — un service par requête porte le contexte calculé par
/// `../dashboards/host.sdd`, quel que soit l'écran.
struct ContexteFixe(Option<String>);

impl ScreenContext for ContexteFixe {
    fn context_for(&self, _screen: &str) -> Option<String> {
        self.0.clone()
    }
}

/// Exécuteur de repli : tout script rend une panne interne (`MRD-DASHBOARDS-024`). Séam des
/// littéraux `AppState` des tests qui ne touchent pas aux widgets.
#[cfg(test)]
struct ExecuteurNul;

#[cfg(test)]
#[async_trait::async_trait]
impl ScriptExecutor for ExecuteurNul {
    async fn execute(
        &self,
        _context: &str,
        _subject: &str,
        _source: &str,
        _cancel: &vynil_core::cancel::CancelToken,
    ) -> Result<serde_json::Value, miryad_core::dashboards::DashboardsError> {
        Err(miryad_core::dashboards::DashboardsError::Internal)
    }
}

/// Ce que l'application fournit au widget scripté de la crate (`./runtime.sdd`) : handle
/// `Clone` construit au démarrage, portant l'exécuteur et le cache partagés par toutes les
/// requêtes, et la politique de durée de vie.
#[derive(Clone)]
pub struct WidgetRuntime {
    executor: Arc<dyn ScriptExecutor>,
    cache: Arc<dyn WidgetCache>,
    clock: Clock,
}

impl WidgetRuntime {
    /// Runtime de production : exécuteur de crate sur un `ScriptRunner` (registre de
    /// ressources vide, aucun module d'hôte, `AppSecretResolver` de `../secrets.sdd`, l'hôte
    /// fourni) avec les `ScriptLimits` de la configuration, et un `MemoryWidgetCache` à
    /// l'horloge système.
    #[must_use]
    pub fn new(
        db: sea_orm::DatabaseConnection,
        host: Option<SharedHost>,
        config: &crate::config::Config,
    ) -> Self {
        let mut deps = ScriptDeps::new(
            db,
            Arc::new(ResourceRegistry::new()),
            Arc::new(HostModules::new()),
            Arc::new(crate::secrets::AppSecretResolver),
        );
        deps.host = host;
        let runner = ScriptRunner::new(deps);
        let limits = ScriptLimits {
            max_duration: config.widget_max_duration,
            max_operations: config.widget_max_operations,
            max_result_bytes: config.widget_max_result_bytes,
        };
        let clock: Clock = Arc::new(Utc::now);
        Self {
            executor: Arc::new(miryad_core::dashboards::scripted::CrateExecutor::new(
                Arc::new(runner),
                limits,
            )),
            cache: Arc::new(MemoryWidgetCache::new(Arc::clone(&clock))),
            clock,
        }
    }

    /// Runtime sur un exécuteur et un cache fournis (couture des tests de `./runtime.sdd` et
    /// `../dashboards/host.sdd`).
    #[must_use]
    pub fn with_executor(executor: Arc<dyn ScriptExecutor>, cache: Arc<dyn WidgetCache>) -> Self {
        let clock: Clock = Arc::new(Utc::now);
        Self {
            executor,
            cache,
            clock,
        }
    }

    /// Un service dont le `ScreenContext` rend `context` quel que soit l'écran ;
    /// `default_ttl_secs` = 3600 (`./runtime.sdd` `Exposes`). Un service par requête : le
    /// contexte d'un écran sandbox dépend de la sandbox ouverte, que la chaîne `screen` ne dit
    /// pas ; exécuteur et cache restent communs.
    #[must_use]
    pub fn service_for(&self, context: String) -> WidgetService {
        WidgetService::new(
            Arc::clone(&self.executor),
            Arc::clone(&self.cache),
            Arc::new(ContexteFixe(Some(context))),
            WidgetServiceOptions {
                default_ttl_secs: 3600,
            },
            Arc::clone(&self.clock),
        )
    }

    /// Runtime de test sans exécution réelle : tout script rend une panne. Séam des littéraux
    /// `AppState` des tests qui ne touchent pas aux widgets.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn pour_tests() -> Self {
        let clock: Clock = Arc::new(Utc::now);
        Self {
            executor: Arc::new(ExecuteurNul),
            cache: Arc::new(MemoryWidgetCache::new(Arc::clone(&clock))),
            clock,
        }
    }
}

// ---------------------------------------------------------------------------
// Tests — montée 0.5.0 (`./runtime.sdd`, Scenario sur le service de la crate)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod runtime_tests {
    use super::*;
    use crate::dashboards::configuration_garantie;
    use crate::db::test_support::real_db;
    use chrono::DateTime;
    use miryad_core::dashboards::DashboardsError;
    use miryad_core::dashboards::scripted::WidgetViewer;
    use serde_json::json;
    use std::sync::Mutex;

    /// Exécuteur factice qui capture le contexte et le sujet de chaque appel et rend une sortie
    /// `bar` valide.
    struct Captreur {
        appels: Mutex<Vec<(String, String)>>,
    }

    impl Captreur {
        fn nouveau() -> Arc<Self> {
            Arc::new(Self {
                appels: Mutex::new(Vec::new()),
            })
        }

        fn contextes(&self) -> Vec<String> {
            self.appels
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter()
                .map(|(contexte, _)| contexte.clone())
                .collect()
        }
    }

    #[async_trait::async_trait]
    impl ScriptExecutor for Captreur {
        async fn execute(
            &self,
            context: &str,
            subject: &str,
            _source: &str,
            _cancel: &vynil_core::cancel::CancelToken,
        ) -> Result<serde_json::Value, DashboardsError> {
            self.appels
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push((context.to_string(), subject.to_string()));
            Ok(json!({"type": "bar", "config": {"data": [{"label": "ok", "value": 1}]}}))
        }
    }

    /// Ligne de `miryad_dashboards` portant un widget `scripted` (`w-s`) de script donné, posée
    /// en direct.
    async fn semer_tableau_scripte(db: &sea_orm::DatabaseConnection, script: &str) -> i32 {
        use miryad_core::dashboards::entity;
        use miryad_core::dashboards::model::{DashboardBody, Layout, Widget};
        use sea_orm::{ActiveValue::NotSet, EntityTrait, Set};
        let corps = DashboardBody {
            layout: Layout { columns: 12 },
            widgets: vec![Widget {
                id: "w-s".to_string(),
                widget_type: "scripted".to_string(),
                config: json!({"script": script}),
                x: 0,
                y: 0,
                w: 6,
                h: 4,
            }],
        };
        let maintenant: DateTime<Utc> = Utc::now();
        entity::Entity::insert(entity::ActiveModel {
            id: NotSet,
            owner_id: Set(1),
            screen: Set("home".to_string()),
            kind: Set("custom".to_string()),
            title: Set("Tableau".to_string()),
            body: Set(corps),
            created_at: Set(maintenant),
            updated_at: Set(maintenant),
        })
        .exec(db)
        .await
        .expect("la ligne s'insère")
        .last_insert_id
    }

    /// Runtime de test sur un exécuteur capturant.
    fn runtime_avec(captreur: &Arc<Captreur>) -> WidgetRuntime {
        WidgetRuntime::with_executor(
            captreur.clone(),
            Arc::new(MemoryWidgetCache::new(Arc::new(Utc::now))),
        )
    }

    /// Scenario: `le contexte demandé est celui de l'exécution` — deux services, chacun son
    /// contexte, l'exécuteur appelé deux fois avec chacun le sien.
    #[tokio::test]
    async fn le_contexte_demande_est_celui_de_l_execution() {
        configuration_garantie();
        let db = real_db().await;
        let tableau = semer_tableau_scripte(&db, "1").await;
        let captreur = Captreur::nouveau();
        let runtime = runtime_avec(&captreur);
        let viewer = WidgetViewer {
            owner_id: 1,
            subject: "ana".to_string(),
        };

        runtime
            .service_for("H_sandbox_ana_dev".to_string())
            .execute(&db, &viewer, tableau, "w-s", false)
            .await
            .expect("première exécution");
        runtime
            .service_for("H_sandbox_ana_web".to_string())
            .execute(&db, &viewer, tableau, "w-s", false)
            .await
            .expect("seconde exécution");

        assert_eq!(
            captreur.contextes(),
            vec![
                "H_sandbox_ana_dev".to_string(),
                "H_sandbox_ana_web".to_string()
            ],
            "chaque service exécute dans son contexte"
        );
    }

    /// Scenario: `le cache est commun aux requêtes` — même contexte, deux services successifs,
    /// l'exécuteur n'est appelé qu'une fois.
    #[tokio::test]
    async fn le_cache_est_communic_aux_requetes() {
        configuration_garantie();
        let db = real_db().await;
        let tableau = semer_tableau_scripte(&db, "1").await;
        let captreur = Captreur::nouveau();
        let runtime = runtime_avec(&captreur);
        let viewer = WidgetViewer {
            owner_id: 1,
            subject: "ana".to_string(),
        };

        let premiere = runtime
            .service_for("G_home".to_string())
            .execute(&db, &viewer, tableau, "w-s", false)
            .await
            .expect("première exécution");
        let seconde = runtime
            .service_for("G_home".to_string())
            .execute(&db, &viewer, tableau, "w-s", false)
            .await
            .expect("seconde exécution");

        assert_eq!(
            captreur
                .appels
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .len(),
            1,
            "l'exécuteur n'est appelé qu'une fois"
        );
        assert!(!premiere.cached, "premier appel calculé");
        assert!(seconde.cached, "second appel servi depuis le cache");
    }

    // -----------------------------------------------------------------------
    // Scenario « le vrai exécuteur … » — @WidgetRuntime::new : vrai `ScriptRunner`,
    // base migrée réelle (`real_db`), aucun exécuteur factice.
    // -----------------------------------------------------------------------

    /// Contexte catalogue (`G_…`) sous lequel le vrai exécuteur tourne, et son type : la base
    /// minimale pour que `ScriptRunner::run_cancellable` atteigne le script.
    const CONTEXTE_TEST: &str = "G_widgets";
    const TYPE_CONTEXTE_TEST: &str = "G_t_widgets";

    /// Script rendant une sortie `bar` valide (type scriptable du registre de la crate).
    const SCRIPT_BAR: &str =
        r#"#{"type": "bar", "config": #{"data": [#{"label": "ok", "value": 1}]}}"#;

    /// Script qui boucle sans fin : c'est le plafond d'opérations qui doit le couper.
    const SCRIPT_BOUCLE: &str = "loop {}";

    /// Configuration de test : plafond d'opérations donné (0 = illimité), durée courte — seul
    /// le plafond d'opérations doit couper — et valeurs inertes pour le reste.
    fn config_test(max_operations: u64) -> crate::config::Config {
        crate::config::Config {
            oidc_issuer_url: String::new(),
            oidc_client_id: String::new(),
            oidc_client_secret: String::new(),
            oidc_redirect_url: String::new(),
            oidc_scopes: Vec::new(),
            oidc_ca_cert: None,
            oidc_connect_timeout: std::time::Duration::from_secs(5),
            oidc_timeout: std::time::Duration::from_secs(15),
            cookie_secret: String::new(),
            database_url: String::new(),
            listen_addr: String::new(),
            static_dir: String::new(),
            k8s_namespace: None,
            application_name: None,
            default_home_storage_class: None,
            default_home_access_mode: None,
            default_project_storage_class: None,
            default_project_access_mode: None,
            restate_admin_url: None,
            restate_ingress_url: None,
            workflow_listen: String::new(),
            workflow_deployment_url: None,
            subagent_max_secs: 2700,
            widget_max_duration: std::time::Duration::from_secs(1),
            widget_max_operations: max_operations,
            widget_max_result_bytes: 1_048_576,
            metrics_listen: "0.0.0.0:9090".to_string(),
            prometheus_url: None,
            prometheus_tenant: None,
            prometheus_token: None,
            prometheus_username: None,
            prometheus_password: None,
        }
    }

    /// La base minimale du vrai exécuteur : un compte local pour `ana` (`miryad_users`), un
    /// type de contexte du catalogue à version active et droits vides, et le contexte catalogue
    /// `G_widgets` qui le référence — les lignes que `ScriptRunner` relit avant le script.
    async fn semer_compte_et_contexte(db: &sea_orm::DatabaseConnection) {
        use lymaille::{ContextLevel, ContextType, ToolsetContext};
        use miryad_core::lymaille::definitions::{catalog_context, context_type};
        use miryad_core::users::resolve_user;
        use sea_orm::{ActiveValue::NotSet, EntityTrait, Set};

        resolve_user(db, "ana", None)
            .await
            .expect("le compte local d'ana est créé");

        let type_actif = ContextType::new(
            TYPE_CONTEXTE_TEST.to_string(),
            vynil_core::Semver::parse("1.0.0").expect("la version de fixture se parse"),
            json!({}),
        )
        .expect("le type de contexte de fixture se construit");
        context_type::Entity::insert(context_type::ActiveModel {
            id: NotSet,
            name: Set(TYPE_CONTEXTE_TEST.to_string()),
            version: Set("1.0.0".to_string()),
            allowed_agents: Set(json!([])),
            script_grants: Set(json!({"toolsets": [], "modules": []})),
            active: Set(Some(
                serde_json::to_value(&type_actif).expect("la version active se sérialise"),
            )),
            draft: Set(None),
            created_at: Set(Utc::now()),
            managed_by: Set(None),
            managed_version: Set(None),
            managed_digest: Set(None),
        })
        .exec(db)
        .await
        .expect("la ligne de type de contexte s'insère");

        let contexte = ToolsetContext::new(CONTEXTE_TEST.to_string(), ContextLevel::Shared)
            .expect("le contexte de fixture se construit");
        catalog_context::Entity::insert(catalog_context::ActiveModel {
            id: NotSet,
            name: Set(CONTEXTE_TEST.to_string()),
            context: Set(serde_json::to_value(&contexte).expect("le contexte se sérialise")),
            context_type: Set(Some(TYPE_CONTEXTE_TEST.to_string())),
            created_at: Set(Utc::now()),
            managed_by: Set(None),
            managed_version: Set(None),
            managed_digest: Set(None),
        })
        .exec(db)
        .await
        .expect("la ligne de contexte s'insère");
    }

    /// Le code de l'échec de la crate — une panne de base n'est pas le refus testé.
    fn code_echec(echec: miryad_core::dashboards::DashboardsFailure) -> &'static str {
        match echec {
            miryad_core::dashboards::DashboardsFailure::Invalid(erreur) => erreur.code(),
            miryad_core::dashboards::DashboardsFailure::Db(err) => {
                panic!("une panne de base n'est pas le refus attendu : {err}")
            }
        }
    }

    /// Scenario: `le vrai exécuteur refuse un sujet inconnu` — `WidgetRuntime::new` sur une base
    /// migrée, sans hôte : le service refuse un sujet qui n'a aucun compte ; pour un sujet
    /// connu, le même script rend sa sortie.
    #[tokio::test]
    async fn le_vrai_executeur_refuse_un_sujet_inconnu() {
        configuration_garantie();
        let db = real_db().await;
        semer_compte_et_contexte(&db).await;
        let tableau = semer_tableau_scripte(&db, SCRIPT_BAR).await;
        let runtime = WidgetRuntime::new(db.clone(), None, &config_test(0));

        // Sujet sans compte : aucune ligne `miryad_users`, l'exécuteur le refuse.
        let sans_compte = WidgetViewer {
            owner_id: 1,
            subject: "zoe".to_string(),
        };
        let echec = runtime
            .service_for(CONTEXTE_TEST.to_string())
            .execute(&db, &sans_compte, tableau, "w-s", false)
            .await
            .expect_err("un sujet sans compte est refusé");
        assert_eq!(
            code_echec(echec),
            "MRD-DASHBOARDS-022",
            "le refus est le Forbidden de la crate"
        );

        // Sujet connu : le même script rend sa sortie.
        let avec_compte = WidgetViewer {
            owner_id: 1,
            subject: "ana".to_string(),
        };
        let rendu = runtime
            .service_for(CONTEXTE_TEST.to_string())
            .execute(&db, &avec_compte, tableau, "w-s", false)
            .await
            .expect("le sujet connu obtient la sortie du script");
        assert_eq!(rendu.output.widget_type, "bar");
        assert_eq!(
            rendu.output.config,
            json!({"data": [{"label": "ok", "value": 1}]})
        );
        assert!(!rendu.cached, "premier appel calculé");
    }

    /// Scenario: `le vrai exécuteur applique les plafonds` — `WidgetRuntime::new` avec une
    /// configuration dont le plafond d'opérations est très bas : un script qui boucle longtemps,
    /// exécuté pour un sujet connu, échoue sur ce plafond.
    #[tokio::test]
    async fn le_vrai_executeur_applique_les_plafonds() {
        configuration_garantie();
        let db = real_db().await;
        semer_compte_et_contexte(&db).await;
        let tableau = semer_tableau_scripte(&db, SCRIPT_BOUCLE).await;
        let runtime = WidgetRuntime::new(db.clone(), None, &config_test(10));
        let avec_compte = WidgetViewer {
            owner_id: 1,
            subject: "ana".to_string(),
        };

        let echec = runtime
            .service_for(CONTEXTE_TEST.to_string())
            .execute(&db, &avec_compte, tableau, "w-s", false)
            .await
            .expect_err("un script qui boucle longtemps dépasse le plafond très bas");
        assert_eq!(
            code_echec(echec),
            "MRD-DASHBOARDS-019",
            "l'échec est le plafond d'opérations"
        );
    }
}
