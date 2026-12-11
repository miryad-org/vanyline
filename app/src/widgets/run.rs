//! Route d'exécution d'un widget scripté — contrat : `./run.sdd` (`dsd/app/widgets.md` `FR-2`,
//! `FR-10`, `DEC-6`). Le script vient de la définition stockée de l'appelant, jamais de la
//! requête ; le contexte vient de l'écran ; l'exécution, la validation de la sortie et le cache
//! appartiennent au `WidgetService` de miryad-core (`./runtime.sdd`).

use axum::Json;
use axum::extract::State;
use miryad_core::auth::AuthUser;
use miryad_core::dashboards::DashboardsError;
use miryad_core::dashboards::DashboardsFailure;
use miryad_core::dashboards::scripted::WidgetViewer;
use miryad_core::users::resolve_user;
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};

use super::model::{RunError, RunRequest, RunResponse};
use crate::AppState;
use crate::dashboards::screen::Screen;
use crate::db::entities::{owner_links, projects, sandboxes};
use crate::error::AppError;
use crate::sessions::catalog::G_HOME;
use crate::sessions::{h_project_id, h_sandbox_id};
use crate::widgets::runtime::WidgetRuntime;

/// Type de widget que le service de la crate exécute (`./run.sdd`, `FR-1`) : tout autre type
/// est un widget d'un autre service, introuvable sans distinction.
const TYPE_SCRIPTE: &str = "scripted";

/// `POST /api/widgets/run` (`./run.sdd`) : extrait l'appelant authentifié et l'état, délègue à
/// [`executer`]. Le client ne fournit jamais de script (`DEC-6`) : tout autre champ, `script`
/// compris, est ignoré.
pub async fn handler_run(
    user: AuthUser,
    State(state): State<AppState>,
    Json(requete): Json<RunRequest>,
) -> Result<Json<RunResponse>, AppError> {
    executer(
        &state.auth.db,
        &state.widgets,
        &user.subject,
        user.email.as_deref(),
        requete,
    )
    .await
    .map(Json)
}

/// Exécution d'un widget scripté pour l'appelant de sujet `subject` (`./run.sdd`). Le script est
/// relu dans la définition stockée de l'appelant ; `requete.sandbox` ne sert qu'à l'écran
/// sandbox. Le contexte est résolu sous l'identité de l'appelant AVANT l'appel à la crate, et le
/// [`WidgetViewer`] vient de la session authentifiée (`Must`).
///
/// # Errors
///
/// [`AppError::WidgetNotFound`] (404) : tableau absent ou d'autrui, widget absent ou non scripté.
/// [`AppError::WidgetContextUnsupported`] (422) : écran illisible, projet disparu ou d'autrui,
/// écran `sandbox` sans `sandbox` dans la requête, sandbox qui n'est pas de ce projet, appelant
/// sans Owner lié. Les échecs de script et les sorties hors contrat sont des
/// `RunResponse::Failed` de statut 200, porteurs des codes `MRD-DASHBOARDS-*` de la crate ;
/// une panne de base est `VNL-DB-006`.
pub(crate) async fn executer(
    db: &DatabaseConnection,
    runtime: &WidgetRuntime,
    subject: &str,
    email: Option<&str>,
    requete: RunRequest,
) -> Result<RunResponse, AppError> {
    let appelant = resolve_user(db, subject, email).await?;
    // (1) La ligne, bornée à l'appelant : absente ou d'un autre propriétaire, introuvable sans
    // distinction.
    let ligne = miryad_core::dashboards::entity::Entity::find_by_id(requete.dashboard)
        .filter(miryad_core::dashboards::entity::Column::OwnerId.eq(appelant.id))
        .one(db)
        .await?
        .ok_or(AppError::WidgetNotFound)?;
    // (2) L'écran, lu sur la ligne : illisible, le contexte est impossible.
    let ecran = Screen::parse(&ligne.screen).ok_or(AppError::WidgetContextUnsupported)?;
    // (3) Le widget, de type `scripted` uniquement — absent ou d'un autre type, introuvable.
    ligne
        .body
        .widgets
        .iter()
        .find(|widget| widget.id == requete.widget)
        .filter(|widget| widget.widget_type == TYPE_SCRIPTE)
        .ok_or(AppError::WidgetNotFound)?;
    // (4) Le contexte de script (`Handles` de `./run.sdd`) : `G_home` ; `H_project_<nom>` ;
    // `H_sandbox_<owner>_<sandbox>`, la sandbox vérifiée comme sandbox de ce projet.
    let contexte = contexte_de(db, appelant.id, ecran, requete.sandbox.as_deref()).await?;
    // (5) L'exécution, la validation de la sortie et le cache appartiennent à la crate : un
    // service par requête porte le contexte calculé ici (`./runtime.sdd`).
    let viewer = WidgetViewer {
        owner_id: appelant.id,
        subject: subject.to_string(),
    };
    match runtime
        .service_for(contexte)
        .execute(
            db,
            &viewer,
            requete.dashboard,
            &requete.widget,
            requete.refresh,
        )
        .await
    {
        Ok(run) => Ok(RunResponse::Ready {
            output: run.output,
            computed_at: run.computed_at,
            duration_ms: run.duration_ms,
            cached: run.cached,
        }),
        Err(DashboardsFailure::Invalid(erreur)) => {
            // Le tableau ou le widget a disparu entre la lecture et l'exécution : même 404,
            // sans distinction.
            if matches!(erreur, DashboardsError::WidgetNotFound) {
                return Err(AppError::WidgetNotFound);
            }
            // Les codes `007`, `017`..`022`, `024` sont repris TELS QUELS — jamais mis en cache
            // (invariant de la crate). `Cancelled` (`023`) n'est jamais rendue (invariant de la
            // crate : l'abandon annule l'exécution, il ne la rend pas).
            Ok(RunResponse::Failed {
                error: RunError {
                    code: erreur.code().to_string(),
                    message: erreur.message(),
                },
            })
        }
        Err(DashboardsFailure::Db(erreur)) => Err(erreur.into()),
    }
}

/// Contexte d'exécution de l'écran (`./run.sdd`, `Handles`) : `G_home` ; `H_project_<nom>` du
/// projet de l'écran, relu pour l'appelant ; `H_sandbox_<owner>_<sandbox>`, l'Owner K8s lié à
/// l'appelant et la sandbox nommée vérifiée comme sandbox de CE projet. Tout ce qui ne se nomme
/// pas est `422` (`WidgetContextUnsupported`).
///
/// # Errors
///
/// [`AppError::WidgetContextUnsupported`] (422) ou panne de base (`../error.rs`).
async fn contexte_de(
    db: &DatabaseConnection,
    owner: i32,
    ecran: Screen,
    sandbox: Option<&str>,
) -> Result<String, AppError> {
    match ecran {
        Screen::Home => Ok(G_HOME.to_string()),
        Screen::Project(id) => {
            let projet = projects::Entity::find()
                .filter(projects::Column::Id.eq(id))
                .filter(projects::Column::OwnerId.eq(owner))
                .one(db)
                .await?
                .ok_or(AppError::WidgetContextUnsupported)?;
            Ok(h_project_id(&projet.name))
        }
        Screen::Sandbox(id) => {
            let nom = sandbox
                .filter(|nom| !nom.is_empty())
                .ok_or(AppError::WidgetContextUnsupported)?;
            let lien = owner_links::Entity::find()
                .filter(owner_links::Column::UserId.eq(owner))
                .one(db)
                .await?;
            let proprietaire = lien
                .and_then(|lien| lien.k8s_owner_name)
                .ok_or(AppError::WidgetContextUnsupported)?;
            // La sandbox nommée doit être une sandbox DE CE projet — clé = nom K8s (`cr_name`),
            // unique par propriétaire.
            sandboxes::Entity::find()
                .filter(sandboxes::Column::OwnerId.eq(owner))
                .filter(sandboxes::Column::CrName.eq(nom))
                .filter(sandboxes::Column::ProjectId.eq(id))
                .one(db)
                .await?
                .ok_or(AppError::WidgetContextUnsupported)?;
            Ok(h_sandbox_id(&proprietaire, nom))
        }
    }
}

// ---------------------------------------------------------------------------
// Tests — montée 0.5.0 (`./run.sdd`, Scenario sur le service de la crate)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::real_db;
    use async_trait::async_trait;
    use miryad_core::dashboards::scripted::MemoryWidgetCache;
    use miryad_core::dashboards::scripted::ScriptExecutor;
    use sea_orm::{ActiveValue::NotSet, Set};
    use serde_json::Value as JsonValue;
    use serde_json::json;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex, PoisonError};

    /// Un appel reçu par l'exécuteur factice.
    #[derive(Clone, Debug, PartialEq)]
    struct Appel {
        contexte: String,
        sujet: String,
        source: String,
    }

    /// Exécuteur factice (`./run.sdd`, « exécuteur factice ») : enregistre chaque appel et rend
    /// les sorties de sa file, puis un `bar` valide.
    struct ExecuteurFactice {
        appels: Mutex<Vec<Appel>>,
        reponses: Mutex<VecDeque<JsonValue>>,
    }

    impl ExecuteurFactice {
        fn nouveau() -> Arc<Self> {
            Arc::new(Self {
                appels: Mutex::new(Vec::new()),
                reponses: Mutex::new(VecDeque::new()),
            })
        }

        fn avec_sorties(sorties: Vec<JsonValue>) -> Arc<Self> {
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

    fn sortie_bar() -> JsonValue {
        json!({"type": "bar", "config": {"data": [{"label": "ok", "value": 0.93}]}})
    }

    #[async_trait]
    impl ScriptExecutor for ExecuteurFactice {
        async fn execute(
            &self,
            context: &str,
            subject: &str,
            source: &str,
            _cancel: &vynil_core::cancel::CancelToken,
        ) -> Result<JsonValue, DashboardsError> {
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

    async fn semer_projet(db: &DatabaseConnection, owner: i32, nom: &str) -> i32 {
        projects::Entity::insert(projects::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            name: Set(nom.to_string()),
            missing_since: NotSet,
            created_at: NotSet,
        })
        .exec(db)
        .await
        .expect("le projet s'insère")
        .last_insert_id
    }

    async fn semer_lien(db: &DatabaseConnection, user_id: i32, owner: &str) {
        owner_links::Entity::insert(owner_links::ActiveModel {
            id: NotSet,
            user_id: Set(user_id),
            k8s_owner_name: Set(Some(owner.to_string())),
        })
        .exec(db)
        .await
        .expect("le lien d'owner s'insère");
    }

    async fn semer_sandbox(db: &DatabaseConnection, owner: i32, project: i32, cr_name: &str) {
        sandboxes::Entity::insert(sandboxes::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            project_id: Set(project),
            name: Set(format!("n-{cr_name}")),
            cr_name: Set(cr_name.to_string()),
            missing_since: NotSet,
            created_at: NotSet,
        })
        .exec(db)
        .await
        .expect("la sandbox s'insère");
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

    /// Ligne de `miryad_dashboards` semée directement (le hook de création est couvert
    /// ailleurs).
    async fn semer_tableau(
        db: &DatabaseConnection,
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

    /// Requête telle que le client l'envoie, avec un champ `script` que la route doit ignorer.
    fn requete(tableau: i32, widget: &str) -> RunRequest {
        serde_json::from_value(json!({"dashboard": tableau, "widget": widget}))
            .expect("requête minimale")
    }

    /// Scenario: `exécution puis cache` — `ready` à chaque fois, `cached` faux, vrai, faux ;
    /// l'exécuteur est appelé deux fois.
    #[tokio::test]
    async fn execution_puis_cache() {
        crate::dashboards::configuration_garantie();
        let db = real_db().await;
        let ana = resolve_user(&db, "ana", None).await.expect("compte");
        let tableau = semer_tableau(&db, ana.id, "home", corps_scripte("40 + 2")).await;
        let exec = ExecuteurFactice::nouveau();
        let runtime = runtime_avec(&exec);

        let premiere = executer(&db, &runtime, "ana", None, requete(tableau, "tests"))
            .await
            .expect("route");
        let seconde = executer(&db, &runtime, "ana", None, requete(tableau, "tests"))
            .await
            .expect("route");
        let rafraichie: RunRequest = serde_json::from_value(json!({
            "dashboard": tableau, "widget": "tests", "refresh": true
        }))
        .expect("requête avec refresh");
        let troisieme = executer(&db, &runtime, "ana", None, rafraichie)
            .await
            .expect("route");

        let (
            RunResponse::Ready {
                output: sortie_1,
                cached: cache_1,
                ..
            },
            RunResponse::Ready {
                output: sortie_2,
                cached: cache_2,
                ..
            },
            RunResponse::Ready {
                output: sortie_3,
                cached: cache_3,
                ..
            },
        ) = (premiere, seconde, troisieme)
        else {
            panic!("trois réponses prêtes attendues");
        };
        assert_eq!(sortie_1.widget_type, "bar");
        assert_eq!(sortie_1.config, sortie_2.config);
        assert_eq!(sortie_3.config, sortie_2.config);
        assert!(!cache_1, "premier appel calculé");
        assert!(cache_2, "second appel servi depuis le cache");
        assert!(!cache_3, "refresh relance le calcul");
        assert_eq!(exec.appels().len(), 2, "l'exécuteur est appelé deux fois");
    }

    /// Scenario: `les écrans projet et sandbox ont leur contexte` — `H_project_web` puis
    /// `H_sandbox_<owner lié>_dev`.
    #[tokio::test]
    async fn les_ecrans_projet_et_sandbox_ont_leur_contexte() {
        crate::dashboards::configuration_garantie();
        let db = real_db().await;
        let ana = resolve_user(&db, "ana", None).await.expect("compte");
        semer_lien(&db, ana.id, "ana-owner").await;
        let projet = semer_projet(&db, ana.id, "web").await;
        semer_sandbox(&db, ana.id, projet, "dev").await;
        let tableau_projet = semer_tableau(
            &db,
            ana.id,
            &format!("project/{projet}"),
            corps_scripte("1"),
        )
        .await;
        let tableau_sandbox = semer_tableau(
            &db,
            ana.id,
            &format!("sandbox/{projet}"),
            corps_scripte("1"),
        )
        .await;
        let exec = ExecuteurFactice::nouveau();
        let runtime = runtime_avec(&exec);

        executer(&db, &runtime, "ana", None, requete(tableau_projet, "tests"))
            .await
            .expect("route projet");
        let mut sandbox = requete(tableau_sandbox, "tests");
        sandbox.sandbox = Some("dev".to_string());
        executer(&db, &runtime, "ana", None, sandbox)
            .await
            .expect("route sandbox");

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
    /// widget absent, un widget non scripté : 404 `VNL-APP-WDG-001` à chaque fois, rien n'est
    /// exécuté.
    #[tokio::test]
    async fn le_tableau_d_autrui_est_introuvable() {
        crate::dashboards::configuration_garantie();
        let db = real_db().await;
        let ben = resolve_user(&db, "ben", None).await.expect("compte de ben");
        let ana = resolve_user(&db, "ana", None).await.expect("compte d'ana");
        let tableau_de_ben = semer_tableau(&db, ben.id, "home", corps_scripte("1")).await;
        let tableau_d_ana = semer_tableau(&db, ana.id, "home", corps_scripte("1")).await;
        let exec = ExecuteurFactice::nouveau();
        let runtime = runtime_avec(&exec);

        let autrui = executer(&db, &runtime, "ana", None, requete(tableau_de_ben, "tests")).await;
        let absent = executer(&db, &runtime, "ana", None, requete(tableau_d_ana, "absent")).await;
        let non_scripte =
            executer(&db, &runtime, "ana", None, requete(tableau_d_ana, "note")).await;

        for resultat in [autrui, absent, non_scripte] {
            assert!(
                matches!(resultat, Err(AppError::WidgetNotFound)),
                "404 VNL-APP-WDG-001 attendu"
            );
        }
        assert!(exec.appels().is_empty(), "rien n'est exécuté");
    }

    /// Scenario: `un contexte impossible est refusé` — écran sandbox sans `sandbox`, sandbox
    /// d'un autre projet, écran de projet appartenant à autrui, appelant sans Owner lié : 422
    /// `VNL-APP-WDG-002`, l'exécuteur n'est jamais appelé.
    #[tokio::test]
    async fn un_contexte_impossible_est_refuse() {
        crate::dashboards::configuration_garantie();
        let db = real_db().await;
        let ana = resolve_user(&db, "ana", None).await.expect("compte");
        let ben = resolve_user(&db, "ben", None).await.expect("compte de ben");
        semer_lien(&db, ana.id, "ana-owner").await;
        let projet_a = semer_projet(&db, ana.id, "a").await;
        let projet_b = semer_projet(&db, ana.id, "b").await;
        let projet_de_ben = semer_projet(&db, ben.id, "prive").await;
        // La sandbox `dev` est une sandbox de `a` : elle n'est pas de `b`. Ben a la sienne dans
        // `prive` — seul son Owner lié manque.
        semer_sandbox(&db, ana.id, projet_a, "dev").await;
        semer_sandbox(&db, ben.id, projet_de_ben, "dev").await;

        let tableau_sans_sandbox = semer_tableau(
            &db,
            ana.id,
            &format!("sandbox/{projet_a}"),
            corps_scripte("1"),
        )
        .await;
        let tableau_sandbox_autre_projet = semer_tableau(
            &db,
            ana.id,
            &format!("sandbox/{projet_b}"),
            corps_scripte("1"),
        )
        .await;
        let tableau_projet_autrui = semer_tableau(
            &db,
            ana.id,
            &format!("project/{projet_de_ben}"),
            corps_scripte("1"),
        )
        .await;
        let tableau_sans_lien = semer_tableau(
            &db,
            ben.id,
            &format!("sandbox/{projet_de_ben}"),
            corps_scripte("1"),
        )
        .await;
        let exec = ExecuteurFactice::nouveau();
        let runtime = runtime_avec(&exec);

        // (1) écran sandbox sans `sandbox` dans la requête.
        let a = executer(
            &db,
            &runtime,
            "ana",
            None,
            requete(tableau_sans_sandbox, "tests"),
        )
        .await;
        // (2) la sandbox nommée n'est pas de ce projet.
        let mut b_req = requete(tableau_sandbox_autre_projet, "tests");
        b_req.sandbox = Some("dev".to_string());
        let b = executer(&db, &runtime, "ana", None, b_req).await;
        // (3) le projet de l'écran appartient à un autre compte.
        let c = executer(
            &db,
            &runtime,
            "ana",
            None,
            requete(tableau_projet_autrui, "tests"),
        )
        .await;
        // (4) appelant sans Owner lié.
        let mut d_req = requete(tableau_sans_lien, "tests");
        d_req.sandbox = Some("dev".to_string());
        let d = executer(&db, &runtime, "ben", None, d_req).await;

        for resultat in [a, b, c, d] {
            assert!(
                matches!(resultat, Err(AppError::WidgetContextUnsupported)),
                "422 VNL-APP-WDG-002 attendu"
            );
        }
        assert!(exec.appels().is_empty(), "l'exécuteur n'est jamais appelé");
    }

    /// Scenario: `une sortie hors contrat est un échec, sans cache` — un exécuteur qui rend
    /// `{type: "markdown", config: {}}` : `failed` avec un code `MRD-DASHBOARDS-021`, l'exécuteur
    /// est appelé deux fois (rien n'est mis en cache).
    #[tokio::test]
    async fn une_sortie_hors_contrat_est_un_echec_sans_cache() {
        crate::dashboards::configuration_garantie();
        let db = real_db().await;
        let ana = resolve_user(&db, "ana", None).await.expect("compte");
        let tableau = semer_tableau(&db, ana.id, "home", corps_scripte("1")).await;
        let markdown = json!({"type": "markdown", "config": {}});
        let exec = ExecuteurFactice::avec_sorties(vec![markdown.clone(), markdown]);
        let runtime = runtime_avec(&exec);

        let mut codes = Vec::new();
        for _ in 0..2 {
            let reponse = executer(&db, &runtime, "ana", None, requete(tableau, "tests"))
                .await
                .expect("route");
            let RunResponse::Failed { error } = reponse else {
                panic!("un échec attendu");
            };
            codes.push(error.code);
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

    /// Non-régression (`Must not` de `./run.sdd`) : le script de la requête est ignoré, c'est
    /// celui de la définition qui est exécuté. Fige l'existant — passe d'emblée, c'est son rôle.
    #[tokio::test]
    async fn le_script_de_la_requete_est_ignore() {
        crate::dashboards::configuration_garantie();
        let db = real_db().await;
        let ana = resolve_user(&db, "ana", None).await.expect("compte");
        let tableau = semer_tableau(&db, ana.id, "home", corps_scripte("tableau-script")).await;
        let exec = ExecuteurFactice::nouveau();
        let runtime = runtime_avec(&exec);
        let avec_script: RunRequest = serde_json::from_value(json!({
            "dashboard": tableau, "widget": "tests", "script": "loop {}"
        }))
        .expect("requête");

        executer(&db, &runtime, "ana", None, avec_script)
            .await
            .expect("route");

        let appels = exec.appels();
        assert_eq!(appels.len(), 1);
        assert_eq!(
            appels[0].source, "tableau-script",
            "script de la définition"
        );
    }
}
