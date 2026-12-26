//! Agrégation du module dashboards — contrat : `./mod.sdd`. Montée 0.5.0 : le backend de
//! tableaux de bord est celui de miryad-core (`miryad_core::dashboards`) ; ce fichier ne porte
//! que le branchement de l'hôte : la configuration posée une fois au démarrage
//! ([`configurer`]), la suppression des écrans d'un projet ([`supprimer_tableaux_du_projet`])
//! et la traduction des échecs de la crate ([`echec_crate`]). Sans état : aucune fonction ne
//! capture de connection, de config ou de registre mutable (`DEC-1`).

pub mod defaults;
pub mod registry;
pub mod resolve;
pub mod screen;

use std::sync::Arc;

use crate::error::AppError;

// ---------------------------------------------------------------------------
// Branchement miryad-core 0.5 (`./mod.sdd`, montée 2026-12-10)
// ---------------------------------------------------------------------------

/// Pose la configuration du backend de tableaux de bord de miryad-core : registre de
/// [`registry`], défauts de [`defaults`], bornes par défaut de la crate. `prometheus_configure`
/// est le fait « une URL Prometheus est configurée » (config de l'app) reçu À LA CONSTRUCTION
/// des défauts (`./defaults.sdd`, Scenario `usage_seulement_avec_prometheus`) : le widget
/// `usage` n'entre dans les tableaux par défaut que s'il est vrai. À appeler UNE fois au
/// démarrage, avant le montage des routes et du MCP (`./mod.sdd` `Must`) — une écriture avant
/// configuration est refusée par la crate (`MRD-DASHBOARDS-012`).
///
/// # Errors
///
/// Registre refusé ou seconde pose : `AppError::InternalError` citant le code
/// `MRD-DASHBOARDS-*` de la crate. L'appelant de production (`../main.sdd`) en fait un échec
/// fatal au démarrage.
pub fn configurer(prometheus_configure: bool) -> Result<(), AppError> {
    let registre = registry::registre()?;
    let configuration = miryad_core::dashboards::DashboardsConfig::new(
        registre,
        Arc::new(defaults::DefaultDashboards::new(prometheus_configure)),
    );
    miryad_core::dashboards::configure(configuration).map_err(|erreur| echec_crate(erreur.into()))
}

/// Supprime les tableaux de bord des écrans d'un projet — `project/<id>` et `sandbox/<id>`
/// (`./screen.sdd`), tous propriétaires — et rend le nombre de lignes supprimées. À appeler par
/// tout code supprimant une ligne de `vanyline_projects` (`./mod.sdd` `Must`) : la table de la
/// crate n'a aucune clé étrangère vers l'application.
///
/// # Errors
///
/// Écran refusé par la crate ou panne de base (`../error.rs`).
// Aucun code de production ne supprime ces lignes à ce jour (`./mod.sdd` `Must`) : la fonction
// exposée attend son appelant (réconciliation, `../../../vanyline.sdd` Tasks).
#[allow(dead_code)]
pub async fn supprimer_tableaux_du_projet(
    db: &sea_orm::DatabaseConnection,
    project_id: i32,
) -> Result<u64, AppError> {
    let ecran_projet = screen::Screen::Project(project_id).to_string();
    let ecran_sandbox = screen::Screen::Sandbox(project_id).to_string();
    let supprimes = miryad_core::dashboards::delete_by_screen(db, &ecran_projet)
        .await
        .map_err(echec_crate)?;
    let supprimes_ecran_sandbox = miryad_core::dashboards::delete_by_screen(db, &ecran_sandbox)
        .await
        .map_err(echec_crate)?;
    // Somme de deux comptes de lignes : le débordement d'`u64` est hors d'atteinte ; pas
    // d'opérateur `+` nu (harnais `arithmetic_side_effects`, deny).
    let supprimes = supprimes.saturating_add(supprimes_ecran_sandbox);
    Ok(supprimes)
}

/// Traduction d'un échec du backend de la crate en [`AppError`] : un rejet typé cite son code
/// `MRD-DASHBOARDS-*`, une panne de base devient `InternalError` `VNL-DB-006`.
pub(crate) fn echec_crate(erreur: miryad_core::dashboards::DashboardsFailure) -> AppError {
    match erreur {
        miryad_core::dashboards::DashboardsFailure::Invalid(err) => {
            AppError::InternalError(format!("{}: {}", err.code(), err.message()))
        }
        miryad_core::dashboards::DashboardsFailure::Db(err) => err.into(),
    }
}

/// Pose la configuration de la crate en tolérant les secondes et ultérieures (`AlreadyConfigured`,
/// `MRD-DASHBOARDS-013`) : la cellule ne se pose qu'une fois par processus, les tests qui ont
/// besoin d'une configuration posée passent par ici. Réservé aux tests (`./mod.sdd` `Tasks` :
/// le Scenario qui pose la configuration s'isole dans un processus dédié).
#[cfg(test)]
pub(crate) fn configuration_garantie() {
    if let Err(AppError::InternalError(message)) = configurer(true) {
        assert!(
            message.contains("MRD-DASHBOARDS-013"),
            "seule une seconde pose est tolérée, obtenu : {message}"
        );
    }
}

// ---------------------------------------------------------------------------
// Tests — montée 0.5.0 (`./mod.sdd`, Scenario de la branche miryad-core)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod montage_tests {
    use super::*;
    use crate::db::test_support::real_db;
    use miryad_core::dashboards::DashboardDefaults as _;
    use miryad_core::dashboards::model::{DashboardBody, Layout, Widget};
    use sea_orm::{ActiveValue::NotSet, ConnectionTrait, EntityTrait, Set, Statement};

    /// Scenario: `la configuration accepte les types de vanyline` — première pose `Ok`, seconde
    /// une erreur. La cellule de la crate ne se pose qu'une fois par PROCESSUS : le test se
    /// relance lui-même dans un processus dédié (`./mod.sdd` `Tasks`), sinon sa première pose
    /// dépendrait de l'ordre d'exécution des autres tests du binaire.
    #[test]
    fn la_configuration_accepte_les_types_de_vanyline() {
        const MARQUEUR: &str = "VNL_DASHBOARDS_CONFIGURE_TEST";
        if std::env::var_os(MARQUEUR).is_some() {
            // Processus dédié : la cellule est neuve.
            configurer(true).expect("la première pose passe");
            assert!(
                configurer(true).is_err(),
                "une seconde pose est une erreur (MRD-DASHBOARDS-013)"
            );
            return;
        }
        let binaire = std::env::current_exe().expect("le binaire de test se nomme");
        let statut = std::process::Command::new(binaire)
            .args([
                "dashboards::montage_tests::la_configuration_accepte_les_types_de_vanyline",
                "--exact",
            ])
            .env(MARQUEUR, "1")
            .status()
            .expect("le processus dédié se lance");
        assert!(
            statut.success(),
            "le Scenario passe dans le processus dédié (code {statut})"
        );
    }

    /// Scenario: `les défauts livrés passent la validation de la crate` — chacun des trois
    /// défauts, validé sur un écran de sa forme.
    #[test]
    fn les_defauts_livres_passent_la_validation_de_la_crate() {
        configuration_garantie();
        let defauts = defaults::DefaultDashboards::new(true);
        for ecran in ["home", "project/3", "sandbox/3"] {
            let def = defauts
                .default_for(ecran)
                .unwrap_or_else(|| panic!("{ecran} doit avoir un défaut"));
            let screen = screen::Screen::parse(ecran)
                .unwrap_or_else(|| panic!("{ecran} est un écran de vanyline"));
            assert_eq!(screen.to_string(), ecran);
            miryad_core::dashboards::validate_definition(&def, ecran).unwrap_or_else(|err| {
                panic!("le défaut {ecran} passe la validation : {}", err.code())
            });
        }
    }

    /// Ligne de `miryad_dashboards` posée en direct (le hook n'est pas exercé ici : la forme de
    /// la définition est libre, seul l'écran et le propriétaire comptent).
    async fn semer_ligne(db: &sea_orm::DatabaseConnection, owner: i32, ecran: &str) {
        let corps = DashboardBody {
            layout: Layout { columns: 12 },
            widgets: Vec::<Widget>::new(),
        };
        let maintenant = chrono::Utc::now();
        miryad_core::dashboards::entity::Entity::insert(
            miryad_core::dashboards::entity::ActiveModel {
                id: NotSet,
                owner_id: Set(owner),
                screen: Set(ecran.to_string()),
                kind: Set("custom".to_string()),
                title: Set("Tableau".to_string()),
                body: Set(corps),
                created_at: Set(maintenant),
                updated_at: Set(maintenant),
            },
        )
        .exec(db)
        .await
        .expect("la ligne s'insère");
    }

    /// Nombre de lignes restantes d'un écran.
    async fn lignes(db: &sea_orm::DatabaseConnection, ecran: &str) -> i64 {
        let stmt = Statement::from_sql_and_values(
            db.get_database_backend(),
            "SELECT COUNT(*) FROM miryad_dashboards WHERE screen = ?",
            [ecran.into()],
        );
        db.query_one_raw(stmt)
            .await
            .expect("la table se requête")
            .expect("COUNT répond")
            .try_get_by_index::<i64>(0)
            .expect("le compteur se lit")
    }

    /// Scenario: `la suppression d'un projet retire ses écrans et eux seuls` — deux utilisateurs,
    /// quatre écrans ; la suppression du projet 1 emporte `project/1` et `sandbox/1` pour tous.
    #[tokio::test]
    async fn la_suppression_d_un_projet_retire_ses_ecrans_et_eux_seuls() {
        let db = real_db().await;
        for owner in [1, 2] {
            for ecran in ["project/1", "sandbox/1", "project/2", "home"] {
                semer_ligne(&db, owner, ecran).await;
            }
        }

        let supprimes = supprimer_tableaux_du_projet(&db, 1)
            .await
            .expect("la suppression passe");
        assert_eq!(supprimes, 4, "deux écrans pour deux utilisateurs");

        assert_eq!(lignes(&db, "project/1").await, 0);
        assert_eq!(lignes(&db, "sandbox/1").await, 0);
        assert_eq!(lignes(&db, "project/2").await, 2, "l'autre projet reste");
        assert_eq!(lignes(&db, "home").await, 2, "l'accueil reste");
    }

    /// Scenario de `./mod.sdd` (`Must`) : l'export ts-rs des types publiés de la crate écrit
    /// `packages/protocol/src/generated/dashboards/` ; le job CI `tsrs` vérifie la fraîcheur.
    #[cfg(feature = "ts-rs")]
    #[test]
    fn export_dashboard_types_ts() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../packages/protocol/src/generated/dashboards");
        let ecrits = miryad_core::dashboards::export_typescript(&dir)
            .expect("l'export de miryad-core s'écrit");
        assert!(!ecrits.is_empty());
        for attendu in [
            "Layout.ts",
            "Widget.ts",
            "DashboardBody.ts",
            "DashboardDef.ts",
            "Kind.ts",
            "Origin.ts",
            "DashboardView.ts",
            "Resolved.ts",
            "WidgetOutput.ts",
            // `WidgetRun` sous la feature `lymaille` (activée dans `../Cargo.toml`).
            "WidgetRun.ts",
        ] {
            assert!(
                dir.join(attendu).exists(),
                "{attendu} doit être écrit dans {}",
                dir.display()
            );
        }
    }
}
