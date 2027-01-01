mod m20260825_000010_create_vanyline_owner_links;
mod m20261005_000001_create_vanyline_project_workflows;
mod m20261005_000002_create_vanyline_workflow_runs;
mod m20261005_000004_create_vanyline_app_settings;
mod m20261023_000001_create_vanyline_projects;
mod m20261023_000002_create_vanyline_sandboxes;
mod m20261210_000001_create_vanyline_screen_toolsets;
mod m20261210_000002_create_vanyline_artifacts;
mod m20261210_000003_create_vanyline_workflow_schedules;
mod m20261220_000001_create_vanyline_project_feeds;
mod m20261222_000001_migrate_schedules_to_triggers;
mod m20261224_000001_create_vanyline_user_secrets;
mod m20261226_000001_create_vanyline_user_activity;
mod m20261227_000001_create_vanyline_agent_choices;
mod m20261228_000001_create_vanyline_project_contexts;
mod m20261228_000002_create_vanyline_project_subagents;
mod m20261229_000001_add_artifacts_format;
mod m20261229_000002_create_vanyline_project_groups;
mod m20270101_000001_create_vanyline_acp;

use sea_orm::sea_query::{Alias, DynIden, IntoIden};
use sea_orm_migration::{MigrationTrait, MigratorTrait};

pub struct Migrator;

impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m20260825_000010_create_vanyline_owner_links::Migration),
            Box::new(m20261005_000001_create_vanyline_project_workflows::Migration),
            Box::new(m20261005_000002_create_vanyline_workflow_runs::Migration),
            Box::new(m20261005_000004_create_vanyline_app_settings::Migration),
            Box::new(m20261023_000001_create_vanyline_projects::Migration),
            Box::new(m20261023_000002_create_vanyline_sandboxes::Migration),
            // Ordre des timestamps : `m20261210_000001` précède `m20261210_000002` (bases
            // propres — le vec porte l'ordre d'application, cf. ./mod.sdd).
            Box::new(m20261210_000001_create_vanyline_screen_toolsets::Migration),
            Box::new(m20261210_000002_create_vanyline_artifacts::Migration),
            Box::new(m20261210_000003_create_vanyline_workflow_schedules::Migration),
            Box::new(m20261220_000001_create_vanyline_project_feeds::Migration),
            // La migration de données lit `miryad_workflow_triggers`,
            // posée par les migrations de miryad-core (appliquées avant toute la chaîne app),
            // et supprime `vanyline_workflow_schedules` (`dsd/app/workflows.md#DEC-5`,
            // destructive — son `down` est un no-op qui réussit avec un `warn`, les données
            // de planification étant perdues).
            Box::new(m20261222_000001_migrate_schedules_to_triggers::Migration),
            // Jetons personnels des utilisateurs (`../user_secrets.sdd`, tâche 0.1.1) :
            // dernière position — table additive, aucune donnée existante touchée (`Must`).
            Box::new(m20261224_000001_create_vanyline_user_secrets::Migration),
            // Dernière activité des utilisateurs (`../db/entities/user_activity.sdd`,
            // observabilité FR-3) : dernière position — table additive, aucune table
            // existante touchée (`Must not`).
            Box::new(m20261226_000001_create_vanyline_user_activity::Migration),
            // Choix d'agents par emplacement et par projet
            // (`../db/entities/agent_choices.sdd`, `../api/agent_choices.sdd`) : dernière
            // position — table additive, aucune table existante touchée (`Must`).
            Box::new(m20261227_000001_create_vanyline_agent_choices::Migration),
            // Contexte attribué à l'un des projets de l'utilisateur
            // (`../db/entities/project_contexts.sdd`) : insérée AVANT `m20261228_000002` —
            // ordre des timestamps (`000001` précède `000002` le même jour, cf. le motif
            // `m20261210_*`) ; table additive, aucune table existante touchée (`Must`).
            Box::new(m20261228_000001_create_vanyline_project_contexts::Migration),
            // Sous-agents disponibles par projet
            // (`../db/entities/project_subagents.sdd`, `dsd/app/sessions.md#FR-28`) : dernière
            // position — table additive, aucune table existante touchée (`Must`).
            Box::new(m20261228_000002_create_vanyline_project_subagents::Migration),
            // Format des artefacts (`./m20261229_000001_add_artifacts_format.sdd`, tâche 0.2.0
            // de `../db/entities/artifacts.sdd`) : dernière position — colonne additive à
            // défaut `html`, aucune ligne existante réécrite (`Must`, `/vanyline.sdd` : mise à
            // jour sans perte).
            Box::new(m20261229_000001_add_artifacts_format::Migration),
            // Groupes de projets personnels de l'utilisateur
            // (`../db/entities/project_groups.sdd`) : dernière position — table additive,
            // aucune autre table touchée (`Must`).
            Box::new(m20261229_000002_create_vanyline_project_groups::Migration),
            // Déclarations et sessions des agents ACP externes
            // (`../api/acp_agents.sdd`) : dernière position, migration additive.
            Box::new(m20270101_000001_create_vanyline_acp::Migration),
        ]
    }

    fn migration_table_name() -> DynIden {
        Alias::new("seaql_migrations_app").into_iden()
    }
}

/// Chaîne miryad-core + app appliquée **toute sauf la migration de données**
/// `m20261222_000001_migrate_schedules_to_triggers` (dernière position du vec) : dix pas,
/// jusqu'à `m20261220_000001_create_vanyline_project_feeds`. La table
/// `vanyline_workflow_schedules` y existe donc encore — les tests d'enregistrement des `down`
/// et ceux qui manipulent les planifications doivent voir la chaîne d'avant la migration de
/// données (dont l'`up` supprime la table ; son `down` est un no-op qui ne la restaure pas).
/// Le nombre de pas suit la chaîne : il devra être réévalué à tout ajout après la migration
/// de données.
#[cfg(test)]
async fn real_db_avant_migration_donnees() -> sea_orm::DatabaseConnection {
    use sea_orm::Database;
    use sea_orm_migration::MigratorTrait;

    let db = Database::connect("sqlite::memory:")
        .await
        .expect("in-memory sqlite connects");
    miryad_core::migration::Migrator::up(&db, None)
        .await
        .expect("miryad-core migrations apply cleanly");
    crate::migration::Migrator::up(&db, Some(10))
        .await
        .expect("app migrations apply cleanly (hors migration de données)");
    db
}

/// Régression Phase 3 (miryad-core-integration) : plusieurs migrations chaînaient un index
/// non-UNIQUE en `.index(...)` directement sur `Table::create()` — sea-query génère alors un
/// fragment `(...)` orphelin dans le `CREATE TABLE`, syntaxiquement invalide (confirmé contre
/// Postgres ET SQLite, pas une limite sqlite-only). Seul un `.unique()` produit une contrainte de
/// table valide (`UNIQUE (...)`) ; un index simple doit passer par `manager.create_index(...)`,
/// une instruction séparée. Ce test applique la paire complète de migrations (miryad-core + app)
/// contre une base réelle (sqlite en mémoire) — le seul moyen de détecter ce type d'erreur SQL,
/// invisible aux tests unitaires qui ne touchent jamais une vraie connexion.
#[cfg(test)]
mod migrations_apply_cleanly {

    #[tokio::test]
    async fn full_migration_set_applies_against_a_real_schema() {
        use sea_orm::EntityTrait;

        let db = crate::db::test_support::real_db().await;
        // `real_db()` applique déjà les deux migrateurs ; un échec y aurait paniqué avant
        // d'atteindre cette ligne. Une requête réelle contre une table créée confirme un schéma
        // effectivement utilisable, pas seulement "la migration n'a pas paniqué".
        // (C3 du chantier lymaille : `app_settings` remplace `skills`, parti avec sa table.)
        let count = crate::db::entities::app_settings::Entity::find()
            .all(&db)
            .await
            .expect("querying a freshly migrated table succeeds");
        assert!(count.is_empty());
    }

    /// Scenario: `les neuf migrations s'appliquent dans l'ordre exact enregistré`
    /// (`./mod.sdd`, Must amendé 2026-12-11 : la table des tableaux de bord passe dans
    /// `miryad_core::dashboards`, sa migration `m20261113_000001` quitte donc la chaîne app
    /// — elle est posée par le `Migrator` de miryad-core sous la feature `dashboards`, dans
    /// `seaql_migrations_miryad_core`). Redimensionné « six »→« sept » le 2026-12-17
    /// (`m20261210_000002_create_vanyline_artifacts` ajoutée en fin de chaîne, tâche
    /// « Artefacts » de `./m20261210_000002_create_vanyline_artifacts.sdd` — la spec
    /// `./mod.sdd` doit être alignée par spec-dd). Redimensionné « sept »→« huit » le
    /// 2026-12-17 (`m20261210_000003_create_vanyline_workflow_schedules` ajoutée en fin de
    /// chaîne, passe « planification » — `./mod.sdd` doit être alignée par spec-dd).
    /// Redimensionné « huit »→« neuf » le 2026-12-17 (`m20261210_000001_create_vanyline_screen
    /// _toolsets` insérée AVANT `m20261210_000002` — ordre des timestamps, bases propres ;
    /// `./mod.sdd` doit être alignée par spec-dd). L'ordre est lu par `rowid` : la table de
    /// suivi est une table SQLite à clé `version` TEXT, le `rowid` implicite suit l'ordre
    /// d'insertion = ordre d'application. Redimensionné « neuf »→« dix » le 2026-12-20
    /// (`m20261220_000001_create_vanyline_project_feeds` ajoutée en fin de chaîne, passe
    /// feeds — `./mod.sdd` doit être alignée par spec-dd). Redimensionné « dix »→« onze » le
    /// 2026-12-22 (`m20261222_000001_migrate_schedules_to_triggers` inscrite en dernière
    /// position, migration destructive des planifications — `dsd/app/workflows.md#DEC-5`,
    /// tâche « Liaisons de données » de `./mod.sdd`). Redimensionné « onze »→« douze » le
    /// 2026-12-24 (`m20261224_000001_create_vanyline_user_secrets` inscrite en dernière
    /// position, jetons personnels des utilisateurs — `../user_secrets.sdd`, tâche 0.1.1 ;
    /// `./mod.sdd` doit être alignée par spec-dd). Redimensionné « douze »→« treize » le
    /// 2026-12-26 (`m20261226_000001_create_vanyline_user_activity` inscrite en dernière
    /// position, dernière activité des utilisateurs —
    /// `../db/entities/user_activity.sdd`, FR-3 ; `./mod.sdd` doit être alignée par
    /// spec-dd). Redimensionné « treize »→« quatorze » le 2026-12-27
    /// (`m20261227_000001_create_vanyline_agent_choices` inscrite en dernière position,
    /// choix d'agents par emplacement — `./m20261227_000001_create_vanyline_agent_choices
    /// .sdd` ; `./mod.sdd` doit être alignée par spec-dd). Redimensionné « quatorze »→«
    /// quinze » le 2026-12-28 (`m20261228_000002_create_vanyline_project_subagents` inscrite
    /// en dernière position, sous-agents disponibles par projet —
    /// `../db/entities/project_subagents.sdd`, `dsd/app/sessions.md#FR-28` ; `./mod.sdd` doit
    /// être alignée par spec-dd). Redimensionné « quinze »→« seize » le 2026-12-28
    /// (`m20261228_000001_create_vanyline_project_contexts` insérée AVANT
    /// `m20261228_000002` — ordre des timestamps, contexte attribué à un projet —
    /// `../db/entities/project_contexts.sdd` ; `./mod.sdd` doit être alignée par spec-dd).
    /// Redimensionné « seize »→« dix-sept » le 2026-12-29
    /// (`m20261229_000001_add_artifacts_format` inscrite en dernière position, format des
    /// artefacts — `./m20261229_000001_add_artifacts_format.sdd`, tâche 0.2.0 de
    /// `../db/entities/artifacts.sdd` ; `./mod.sdd` doit être alignée par spec-dd).
    /// Redimensionné « dix-sept »→« dix-huit » le 2026-12-29
    /// (`m20261229_000002_create_vanyline_project_groups` inscrite en dernière position,
    /// groupes de projets personnels — `../db/entities/project_groups.sdd`, tâche 0.2.0 ;
    /// `./mod.sdd` doit être alignée par spec-dd).
    #[tokio::test]
    async fn les_migrations_sappliquent_dans_lordre_exact_enregistre() {
        use sea_orm::{ConnectionTrait, Statement};
        use sea_orm_migration::MigratorTrait;

        let db = sea_orm::Database::connect("sqlite::memory:")
            .await
            .expect("in-memory sqlite connects");
        miryad_core::migration::Migrator::up(&db, None)
            .await
            .expect("miryad-core migrations apply first");
        crate::migration::Migrator::up(&db, None)
            .await
            .expect("app migrations apply cleanly");

        let stmt = Statement::from_string(
            db.get_database_backend(),
            "SELECT version FROM seaql_migrations_app ORDER BY rowid",
        );
        let rows = db
            .query_all_raw(stmt)
            .await
            .expect("tracking table is queryable");
        let versions: Vec<String> = rows
            .iter()
            .map(|row| row.try_get_by_index::<String>(0).expect("version decodes"))
            .collect();
        assert_eq!(
            versions,
            [
                "m20260825_000010_create_vanyline_owner_links",
                "m20261005_000001_create_vanyline_project_workflows",
                "m20261005_000002_create_vanyline_workflow_runs",
                "m20261005_000004_create_vanyline_app_settings",
                "m20261023_000001_create_vanyline_projects",
                "m20261023_000002_create_vanyline_sandboxes",
                "m20261210_000001_create_vanyline_screen_toolsets",
                "m20261210_000002_create_vanyline_artifacts",
                "m20261210_000003_create_vanyline_workflow_schedules",
                "m20261220_000001_create_vanyline_project_feeds",
                "m20261222_000001_migrate_schedules_to_triggers",
                "m20261224_000001_create_vanyline_user_secrets",
                "m20261226_000001_create_vanyline_user_activity",
                "m20261227_000001_create_vanyline_agent_choices",
                "m20261228_000001_create_vanyline_project_contexts",
                "m20261228_000002_create_vanyline_project_subagents",
                "m20261229_000001_add_artifacts_format",
                "m20261229_000002_create_vanyline_project_groups",
                "m20270101_000001_create_vanyline_acp",
            ],
            "la table de suivi doit porter exactement dix-neuf lignes dans l'ordre de `Must`"
        );
        for withdrawn in [
            "m20260825_000001_create_vanyline_skills",
            "m20260825_000002_create_vanyline_toolsets",
            "m20260825_000003_create_vanyline_llm_providers",
            "m20260825_000004_create_vanyline_mcp_servers",
            "m20260825_000005_create_vanyline_model_profiles",
            "m20260825_000006_create_vanyline_agents",
            "m20260825_000007_create_vanyline_chat_contexts",
            "m20260825_000008_create_vanyline_conversations",
            "m20260825_000009_create_vanyline_messages",
            "m20261005_000003_alter_vanyline_agents_system",
            "m20261113_000001_create_vanyline_dashboards",
        ] {
            assert!(
                !versions.iter().any(|v| v == withdrawn),
                "aucune ligne ne doit subsister pour la migration retirée {withdrawn}"
            );
        }

        // Les neuf tables du chat maison (C2) et de la config LLM (C3) ne doivent plus jamais
        // être créées.
        for table in [
            "vanyline_skills",
            "vanyline_toolsets",
            "vanyline_llm_providers",
            "vanyline_mcp_servers",
            "vanyline_model_profiles",
            "vanyline_agents",
            "vanyline_chat_contexts",
            "vanyline_conversations",
            "vanyline_messages",
        ] {
            let stmt = Statement::from_sql_and_values(
                db.get_database_backend(),
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?",
                [table.into()],
            );
            let present = db
                .query_one_raw(stmt)
                .await
                .expect("sqlite_master is queryable")
                .expect("COUNT returns a row")
                .try_get_by_index::<i64>(0)
                .expect("count decodes");
            assert_eq!(present, 0, "la table {table} ne doit pas exister");
        }
    }

    /// Scenario: `un step partiel n'applique que le préfixe` (`./mod.sdd`) — `up` avec
    /// step `Some(3)` : les trois premières migrations de `Must` sont appliquées et
    /// enregistrées, les suivantes absentes.
    #[tokio::test]
    async fn un_step_partiel_n_applique_que_le_prefixe() {
        use sea_orm::{ConnectionTrait, Statement};
        use sea_orm_migration::MigratorTrait;

        let db = sea_orm::Database::connect("sqlite::memory:")
            .await
            .expect("in-memory sqlite connects");
        miryad_core::migration::Migrator::up(&db, None)
            .await
            .expect("miryad-core migrations apply first");
        crate::migration::Migrator::up(&db, Some(3))
            .await
            .expect("three-step up succeeds");

        let stmt = Statement::from_string(
            db.get_database_backend(),
            "SELECT version FROM seaql_migrations_app ORDER BY rowid",
        );
        let rows = db
            .query_all_raw(stmt)
            .await
            .expect("tracking table is queryable");
        let versions: Vec<String> = rows
            .iter()
            .map(|row| row.try_get_by_index::<String>(0).expect("version decodes"))
            .collect();
        assert_eq!(
            versions,
            [
                "m20260825_000010_create_vanyline_owner_links",
                "m20261005_000001_create_vanyline_project_workflows",
                "m20261005_000002_create_vanyline_workflow_runs",
            ],
            "le préfixe de trois migrations est seul appliqué"
        );
        for absent in [
            "m20261005_000004_create_vanyline_app_settings",
            "m20261023_000001_create_vanyline_projects",
            "m20261023_000002_create_vanyline_sandboxes",
            "m20261210_000001_create_vanyline_screen_toolsets",
            "m20261210_000002_create_vanyline_artifacts",
            "m20261210_000003_create_vanyline_workflow_schedules",
            "m20261220_000001_create_vanyline_project_feeds",
            "m20261222_000001_migrate_schedules_to_triggers",
        ] {
            assert!(
                !versions.iter().any(|v| v == absent),
                "{absent} ne doit pas figurer après un step partiel"
            );
        }
    }
}

/// Tests des deux migrations workflow `m20261005_000001` / `m20261005_000002`, dérivés des
/// Scenario de leurs specs (`ddl_applique_sur_une_vraie_base`, `unicite_du_rattachement`,
/// `unicite`, `down_supprime_la_table`, et les Scenario de FK), dans le harnais `real_db()`
/// (chaîne complète miryad-core + app sur sqlite en mémoire).
///
/// Note harness : sqlx-sqlite ≥ 0.9 pose `PRAGMA foreign_keys = ON` par défaut à la
/// connexion (cf. `sqlx-sqlite::ConnectOptions::default`, pragmas initiaux) — les cascades et
/// `SET NULL` contractés sont donc RÉELLEMENT appliqués par `real_db()`, contrairement à la
/// dette `[!]` documentée sous l'ancien harnais
/// (`m20260825_000001_create_vanyline_skills.sdd`, `m20260825_000010_create_vanyline_owner_links.sdd`).
/// Les Scenario de FK sont dérivés en tests sur cette base ; l'insertion avec FK pendante est
/// refusée (vérifié), les seeds du fichier posent donc de vraies lignes `miryad_users` /
/// `miryad_workflow_definitions`.
#[cfg(test)]
mod workflow_migrations {

    use sea_orm::{ConnectionTrait, QueryResult, Statement};
    use sea_orm_migration::MigratorTrait;

    use crate::db::test_support::real_db;

    /// Valeur d'une colonne texte d'un `QueryResult` (nullable : `None` sur SQL NULL).
    fn cell_text(res: &QueryResult, column: usize) -> Option<String> {
        res.try_get_by_index_nullable::<Option<String>>(column)
            .expect("text column decodes")
    }

    /// SQL de création d'une table (`sqlite_master`) — `None` si la table n'existe pas.
    async fn table_sql(db: &impl ConnectionTrait, table: &str) -> Option<String> {
        let backend = db.get_database_backend();
        let stmt = Statement::from_sql_and_values(
            backend,
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = ?",
            [table.into()],
        );
        let res = db
            .query_one_raw(stmt)
            .await
            .expect("sqlite_master is queryable");
        res.and_then(|res| cell_text(&res, 0))
    }

    /// Noms des index d'une table (`PRAGMA index_list`).
    async fn index_names(db: &impl ConnectionTrait, table: &str) -> Vec<String> {
        let backend = db.get_database_backend();
        let stmt =
            Statement::from_sql_and_values(backend, format!("PRAGMA index_list({table})"), []);
        db.query_all_raw(stmt)
            .await
            .expect("index_list is queryable")
            .iter()
            // Colonne 0 = `seq`, colonne 1 = `name`.
            .filter_map(|res| cell_text(res, 1))
            .collect()
    }

    /// Seed : une définition `miryad_workflow_definitions` (la table de miryad-core, posée
    /// par la feature `workflow`) — colonnes contractées, `steps` = DAG vide, sans
    /// propriétaire (la colonne n'est pas une FK).
    async fn seed_definition(db: &impl ConnectionTrait, name: &str) {
        let backend = db.get_database_backend();
        let stmt = Statement::from_sql_and_values(
            backend,
            "INSERT INTO miryad_workflow_definitions (name, steps, owner_id, created_at) \
             VALUES (?, '{}', NULL, CURRENT_TIMESTAMP)",
            [name.into()],
        );
        db.execute_raw(stmt).await.expect("definition seeds");
    }

    /// Seed : un utilisateur via le chemin officiel miryad-core.
    async fn seed_user(db: &impl ConnectionTrait, subject: &str) -> i32 {
        miryad_core::users::resolve_user(db, subject, None)
            .await
            .expect("user resolves")
            .id
    }

    /// Identifiant d'une définition posée par `seed_definition` (insert brut, id auto).
    async fn definition_id(db: &impl ConnectionTrait, name: &str) -> i32 {
        let stmt = Statement::from_sql_and_values(
            db.get_database_backend(),
            "SELECT id FROM miryad_workflow_definitions WHERE name = ?",
            [name.into()],
        );
        let res = db
            .query_one_raw(stmt)
            .await
            .expect("definition is selectable")
            .expect("definition exists");
        res.try_get_by_index::<i32>(0).expect("id decodes")
    }

    /// Suppression brute d'une définition — déclenche l'action d'FK contractée (cascade ou
    /// `SET NULL`) sur les tables de l'app.
    async fn delete_definition(db: &impl ConnectionTrait, id: i32) {
        let stmt = Statement::from_sql_and_values(
            db.get_database_backend(),
            "DELETE FROM miryad_workflow_definitions WHERE id = ?",
            [id.into()],
        );
        db.execute_raw(stmt).await.expect("definition deletes");
    }

    /// Scenario: `ddl_applique_sur_une_vraie_base` (`m20261005_000001`) — la table existe avec
    /// ses colonnes contractées, l'unicité `(owner_id, project_name, definition_id)` et
    /// l'index `idx_vanyline_project_workflows_owner_project`.
    #[tokio::test]
    async fn ddl_project_workflows_appliquee() {
        let db = real_db().await;
        // Comparaison insensible aux guillemets d'identifiants (rendu SQLite `"col"`).
        let sql = table_sql(&db, "vanyline_project_workflows")
            .await
            .expect("table exists after the full migration chain")
            .replace('"', "");
        for column in [
            "id",
            "owner_id",
            "project_name",
            "definition_id",
            "scope",
            "description",
        ] {
            assert!(
                sql.contains(column),
                "column {column} missing from DDL: {sql}"
            );
        }
        assert!(
            sql.contains("UNIQUE (owner_id, project_name, definition_id)"),
            "composite UNIQUE missing from DDL: {sql}"
        );
        assert!(
            sql.contains("FOREIGN KEY (owner_id) REFERENCES miryad_users (id) ON DELETE CASCADE"),
            "cascade FK to miryad_users missing from DDL: {sql}"
        );
        assert!(
            sql.contains(
                "FOREIGN KEY (definition_id) REFERENCES miryad_workflow_definitions (id) ON DELETE CASCADE"
            ),
            "cascade FK to miryad_workflow_definitions missing from DDL: {sql}"
        );
        let indexes = index_names(&db, "vanyline_project_workflows").await;
        assert!(
            indexes
                .iter()
                .any(|name| name == "idx_vanyline_project_workflows_owner_project"),
            "named index missing, got: {indexes:?}"
        );
    }

    /// Scenario: `unicite_du_rattachement` — le second rattachement identique est refusé, un
    /// rattachement qui change l'un des trois composants de la clé passe.
    #[tokio::test]
    async fn unicite_du_rattachement() {
        use crate::db::entities::project_workflows::{ActiveModel, Entity};
        use sea_orm::{ActiveValue::NotSet, EntityTrait, Set};

        let db = real_db().await;
        let owner = seed_user(&db, "alice").await;
        seed_definition(&db, "dep-1").await;
        seed_definition(&db, "dep-2").await;
        let attach = |definition_id: i32, scope: &str| ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            project_name: Set("mon-projet".to_string()),
            definition_id: Set(definition_id),
            scope: Set(scope.to_string()),
            description: Set(None),
        };
        Entity::insert(attach(1, "project"))
            .exec(&db)
            .await
            .expect("first attachment inserts");

        let dup = Entity::insert(attach(1, "sandbox")).exec(&db).await;
        assert!(
            dup.is_err(),
            "same (owner_id, project_name, definition_id) must violate UNIQUE"
        );

        Entity::insert(attach(2, "project"))
            .exec(&db)
            .await
            .expect("a different definition is a different attachment");
    }

    /// Scenario: `cascade_a_la_suppression_de_la_definition` — supprimer la définition
    /// supprime ses rattachements (`ON DELETE CASCADE` réellement appliqué par la base).
    #[tokio::test]
    async fn cascade_a_la_suppression_de_la_definition() {
        use crate::db::entities::project_workflows::{Entity, Model};
        use sea_orm::EntityTrait;

        let db = real_db().await;
        let owner = seed_user(&db, "alice").await;
        seed_definition(&db, "dep-1").await;
        let definition_id = definition_id(&db, "dep-1").await;
        let attach = crate::db::entities::project_workflows::ActiveModel {
            id: sea_orm::ActiveValue::NotSet,
            owner_id: sea_orm::Set(owner),
            project_name: sea_orm::Set("mon-projet".to_string()),
            definition_id: sea_orm::Set(definition_id),
            scope: sea_orm::Set("project".to_string()),
            description: sea_orm::Set(None),
        };
        Entity::insert(attach)
            .exec(&db)
            .await
            .expect("attach inserts");

        delete_definition(&db, definition_id).await;

        let left = Entity::find().all(&db).await.expect("query succeeds");
        assert_eq!(left, [] as [Model; 0], "cascade must drop the attachment");
    }

    /// Scenario: `ddl_applique_sur_une_vraie_base` (`m20261005_000002`) — colonnes contractées,
    /// unicités `run_id` / `invocation_id`, deux index nommés.
    #[tokio::test]
    async fn ddl_workflow_runs_appliquee() {
        let db = real_db().await;
        let sql = table_sql(&db, "vanyline_workflow_runs")
            .await
            .expect("table exists after the full migration chain")
            .replace('"', "");
        for column in [
            "id",
            "owner_id",
            "project_name",
            "sandbox_name",
            "definition_id",
            "definition_name",
            "run_id",
            "run_key",
            "invocation_id",
            "scope",
            "triggered_by",
            "started_at",
        ] {
            assert!(sql.contains(column), "column {column} missing: {sql}");
        }
        assert!(
            sql.contains("run_id") && sql.contains("UNIQUE"),
            "UNIQUE run_id missing from DDL: {sql}"
        );
        assert!(
            sql.contains("invocation_id") && sql.contains("UNIQUE"),
            "UNIQUE invocation_id missing from DDL: {sql}"
        );
        assert!(
            sql.contains(
                "FOREIGN KEY (definition_id) REFERENCES miryad_workflow_definitions (id) ON DELETE SET NULL"
            ),
            "SET NULL FK to miryad_workflow_definitions missing from DDL: {sql}"
        );
        let indexes = index_names(&db, "vanyline_workflow_runs").await;
        for name in [
            "idx_vanyline_workflow_runs_project",
            "idx_vanyline_workflow_runs_sandbox",
        ] {
            assert!(
                indexes.iter().any(|n| n == name),
                "named index {name} missing, got: {indexes:?}"
            );
        }
    }

    /// Scenario: `unicite` (`m20261005_000002`, côté base) — insertion dupliquée refusée sur
    /// `run_id` puis sur `invocation_id`. (Le test homonyme de l'entité
    /// `workflow_runs::tests::unicite` couvre le même contrat côté `SeaORM`.)
    #[tokio::test]
    async fn unicite_des_identifiants_de_run() {
        use crate::db::entities::workflow_runs::{ActiveModel, Entity};
        use sea_orm::{ActiveValue::NotSet, EntityTrait, Set};

        let db = real_db().await;
        let owner = seed_user(&db, "alice").await;
        let row = |run_id: &str, invocation_id: &str| ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            project_name: Set("p".to_string()),
            sandbox_name: Set(None),
            definition_id: Set(None),
            definition_name: Set("d".to_string()),
            run_id: Set(run_id.to_string()),
            run_key: Set("k".to_string()),
            invocation_id: Set(invocation_id.to_string()),
            scope: Set("project".to_string()),
            triggered_by: Set("ui".to_string()),
            started_at: Set(chrono::Utc::now()),
        };
        Entity::insert(row("r1", "i1"))
            .exec(&db)
            .await
            .expect("first run inserts");

        let dup_run = Entity::insert(row("r1", "i2")).exec(&db).await;
        assert!(dup_run.is_err(), "duplicate run_id must violate UNIQUE");

        let dup_inv = Entity::insert(row("r2", "i1")).exec(&db).await;
        assert!(
            dup_inv.is_err(),
            "duplicate invocation_id must violate UNIQUE"
        );
    }

    /// Scenario: `definition_supprimee_garde_le_run` — supprimer la définition passe
    /// `definition_id` à NULL (`ON DELETE SET NULL`) sans toucher au run ni à son
    /// `definition_name`.
    #[tokio::test]
    async fn definition_supprimee_garde_le_run() {
        use crate::db::entities::workflow_runs::{Entity, Model};
        use sea_orm::{ActiveValue::NotSet, EntityTrait, Set};

        let db = real_db().await;
        let owner = seed_user(&db, "alice").await;
        seed_definition(&db, "dep-1").await;
        let definition_id = definition_id(&db, "dep-1").await;
        Entity::insert(crate::db::entities::workflow_runs::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            project_name: Set("p".to_string()),
            sandbox_name: Set(None),
            definition_id: Set(Some(definition_id)),
            definition_name: Set("instantane-du-nom".to_string()),
            run_id: Set("r1".to_string()),
            run_key: Set("k1".to_string()),
            invocation_id: Set("i1".to_string()),
            scope: Set("project".to_string()),
            triggered_by: Set("ui".to_string()),
            started_at: Set(chrono::Utc::now()),
        })
        .exec(&db)
        .await
        .expect("run inserts");

        delete_definition(&db, definition_id).await;

        let runs = Entity::find().all(&db).await.expect("query succeeds");
        assert_eq!(runs.len(), 1, "the run must survive its definition");
        assert_eq!(runs[0].definition_id, None, "SET NULL must clear the link");
        assert_eq!(
            runs[0].definition_name, "instantane-du-nom",
            "the name snapshot must survive"
        );
        let _: &Model = &runs[0];
    }

    /// Scenario: `utilisateur_supprime_supprime_ses_runs` — supprimer l'utilisateur emporte
    /// ses runs (`ON DELETE CASCADE` sur `owner_id`).
    #[tokio::test]
    async fn utilisateur_supprime_supprime_ses_runs() {
        use crate::db::entities::workflow_runs::{Entity, Model};
        use sea_orm::{ActiveValue::NotSet, ConnectionTrait as _, EntityTrait, Set, Statement};

        let db = real_db().await;
        let owner = seed_user(&db, "alice").await;
        Entity::insert(crate::db::entities::workflow_runs::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            project_name: Set("p".to_string()),
            sandbox_name: Set(None),
            definition_id: Set(None),
            definition_name: Set("d".to_string()),
            run_id: Set("r1".to_string()),
            run_key: Set("k1".to_string()),
            invocation_id: Set("i1".to_string()),
            scope: Set("project".to_string()),
            triggered_by: Set("ui".to_string()),
            started_at: Set(chrono::Utc::now()),
        })
        .exec(&db)
        .await
        .expect("run inserts");

        let stmt = Statement::from_sql_and_values(
            db.get_database_backend(),
            "DELETE FROM miryad_users WHERE id = ?",
            [owner.into()],
        );
        db.execute_raw(stmt).await.expect("user deletes");

        let left = Entity::find().all(&db).await.expect("query succeeds");
        assert_eq!(left, [] as [Model; 0], "cascade must drop the run");
    }

    /// Scenario: `down_supprime_la_table` (les deux specs) — appel de `down` annulant la fin
    /// de chaîne : depuis la chaîne à DIX migrations (`m20261220_000001_create_vanyline_project
    /// _feeds` ajoutée en fin de chaîne le 2026-12-20, passe feeds ; `m20261210_000001_create
    /// _vanyline_screen_toolsets` insérée avant `m20261210_000002` le 2026-12-17), huit pas
    /// (feeds, planification, artefacts, toolsets personnels, les deux d'identité
    /// `m20261023_*`, `000004` `app_settings`, puis `000002`) annulent
    /// `vanyline_workflow_runs` (disparaît, `vanyline_project_workflows` reste) ; un pas de
    /// plus annule la première. Harnais `real_db_avant_migration_donnees` (2026-12-22) : la
    /// migration de données `m20261222_000001` (onzième) est exclue — son `up` supprime
    /// `vanyline_workflow_schedules` et son `down` est un no-op qui ne la restaure pas ; ces
    /// tests portent le schéma d'avant.
    #[tokio::test]
    async fn down_supprime_les_tables() {
        let db = super::real_db_avant_migration_donnees().await;
        assert!(table_sql(&db, "vanyline_workflow_runs").await.is_some());

        crate::migration::Migrator::down(&db, Some(8)).await.expect(
            "eight-step down succeeds (feeds, schedules, artefacts, screen toolsets, sandboxes, projects, app_settings, 000002)",
        );
        assert!(
            table_sql(&db, "vanyline_workflow_runs").await.is_none(),
            "vanyline_workflow_runs must be dropped by its down()"
        );
        assert!(
            table_sql(&db, "vanyline_project_workflows").await.is_some(),
            "the previous migration must remain applied"
        );

        crate::migration::Migrator::down(&db, Some(1))
            .await
            .expect("one more down succeeds");
        assert!(
            table_sql(&db, "vanyline_project_workflows").await.is_none(),
            "vanyline_project_workflows must be dropped by its down()"
        );
    }
}

/// Tests des migrations `m20261005_000004_create_vanyline_app_settings`, dérivés des Scenario
/// de ses specs, dans le harnais `real_db()` (chaîne complète miryad-core + app sur sqlite en
/// mémoire). Tout passe par SQL brut (`Statement`) : ces tests verrouillent le DDL POSÉ PAR LA
/// MIGRATION, indépendamment des entités `SeaORM` qui n'existent pas encore à ce stade.
/// La migration `m20261005_000003_alter_vanyline_agents_system` et ses Scenario
/// (`agents_existants_intacts`, `unicite_de_la_cle_systeme`, `plusieurs_agents_ordinaires`,
/// `down_restaure_le_schema`) sont retirés en C3 du chantier lymaille avec la table des agents.
#[cfg(test)]
mod system_migrations {

    use sea_orm::{ConnectionTrait, QueryResult, Statement};
    use sea_orm_migration::MigratorTrait;

    use crate::db::test_support::real_db;

    /// Valeur d'une colonne texte d'un `QueryResult` (nullable : `None` sur SQL NULL).
    fn cell_text(res: &QueryResult, column: usize) -> Option<String> {
        res.try_get_by_index_nullable::<Option<String>>(column)
            .expect("text column decodes")
    }

    /// SQL de création d'une table (`sqlite_master`) — `None` si la table n'existe pas.
    async fn table_sql(db: &impl ConnectionTrait, table: &str) -> Option<String> {
        let stmt = Statement::from_sql_and_values(
            db.get_database_backend(),
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = ?",
            [table.into()],
        );
        db.query_one_raw(stmt)
            .await
            .expect("sqlite_master is queryable")
            .and_then(|res| cell_text(&res, 0))
    }

    /// Scenario: `ddl_applique_sur_une_vraie_base` (`m20261005_000004`) — la table
    /// `vanyline_app_settings` existe avec ses trois colonnes contractées et l'unicité de `key`.
    #[tokio::test]
    async fn ddl_app_settings_appliquee() {
        let db = real_db().await;
        let sql = table_sql(&db, "vanyline_app_settings")
            .await
            .expect("table exists after the full migration chain")
            .replace('"', "");
        for column in ["id", "key", "value"] {
            assert!(
                sql.contains(column),
                "column {column} missing from DDL: {sql}"
            );
        }
        assert!(
            sql.contains("key varchar NOT NULL UNIQUE"),
            "UNIQUE on key missing from DDL: {sql}"
        );
        assert!(
            sql.contains("value JSONB NOT NULL"),
            "NOT NULL JSON value missing from DDL: {sql}"
        );
    }

    /// Scenario: `cle_unique` (`m20261005_000004`) — une seconde ligne de même clé est refusée.
    #[tokio::test]
    async fn cle_unique() {
        let db = real_db().await;
        let insert = |key: &str| {
            Statement::from_sql_and_values(
                db.get_database_backend(),
                "INSERT INTO vanyline_app_settings (key, value) VALUES (?, '{}')",
                [key.into()],
            )
        };
        db.execute_raw(insert("default_model"))
            .await
            .expect("first key inserts");
        let dup = db.execute_raw(insert("default_model")).await;
        assert!(dup.is_err(), "duplicate key must violate UNIQUE");
    }

    /// Scenario: `down_supprime_la_table` (`m20261005_000004`) — sept pas de `down` (la
    /// migration feeds `m20261220_000001`, la planification `m20261210_000003`, la
    /// migration artefacts `m20261210_000002`, la migration toolsets personnels
    /// `m20261210_000001` et les deux migrations d'identité `m20261023_*` sont annulées
    /// d'abord, puis `000004`) DROP la table, la chaîne workflow reste posée. Harnais
    /// `real_db_avant_migration_donnees` (2026-12-22) : la migration de données
    /// `m20261222_000001` (`down` no-op) est exclue d'un `down` de chaîne.
    #[tokio::test]
    async fn down_supprime_app_settings() {
        let db = super::real_db_avant_migration_donnees().await;
        assert!(table_sql(&db, "vanyline_app_settings").await.is_some());

        crate::migration::Migrator::down(&db, Some(7)).await.expect(
            "seven-step down succeeds (feeds, schedules, artefacts, screen toolsets, sandboxes, projects, then 000004)",
        );
        assert!(
            table_sql(&db, "vanyline_app_settings").await.is_none(),
            "vanyline_app_settings must be dropped by its down()"
        );
        assert!(
            table_sql(&db, "vanyline_workflow_runs").await.is_some(),
            "the previous migration must remain applied"
        );
    }
}

/// Tests des migrations d'identité `m20261023_000001` (`vanyline_projects`) et
/// `m20261023_000002` (`vanyline_sandboxes`), dérivés de leurs specs (`./m20261023_*.sdd`) et
/// exécutés dans le harnais `real_db()` (sqlite en mémoire, FK réellement actives). Les
/// insertions sont en SQL brut : ces tests visent le DDL seul, indépendamment des entités.
/// Chaque assertion négative est précédée d'un témoin positif (sinon « table absente » ferait
/// passer le test).
#[cfg(test)]
mod identity_migrations {

    use sea_orm::{ConnectionTrait, DbErr, Statement, Value};
    use sea_orm_migration::{MigrationTrait, SchemaManager};

    use crate::db::test_support::real_db;

    /// Exécute une instruction SQL brute avec paramètres `?`.
    async fn exec(db: &impl ConnectionTrait, sql: &str, values: Vec<Value>) -> Result<u64, DbErr> {
        let stmt = Statement::from_sql_and_values(db.get_database_backend(), sql, values);
        db.execute_raw(stmt).await.map(|res| res.rows_affected())
    }

    /// Valeur entière d'une requête scalaire (`COUNT(*)`, `IS NULL`…).
    async fn scalar(db: &impl ConnectionTrait, sql: &str, values: Vec<Value>) -> i64 {
        let stmt = Statement::from_sql_and_values(db.get_database_backend(), sql, values);
        db.query_one_raw(stmt)
            .await
            .expect("scalar query runs")
            .expect("scalar query returns a row")
            .try_get_by_index::<i64>(0)
            .expect("scalar decodes as integer")
    }

    /// Identifiant d'un utilisateur, via le chemin officiel miryad-core.
    async fn user(db: &impl ConnectionTrait, subject: &str) -> i32 {
        miryad_core::users::resolve_user(db, subject, None)
            .await
            .expect("user resolves")
            .id
    }

    /// Colonnes de `PRAGMA table_info(<table>)` : `(nom, notnull, pk)` dans l'ordre `cid`.
    /// Vide si la table n'existe pas.
    async fn table_columns(db: &impl ConnectionTrait, table: &str) -> Vec<(String, i32, i32)> {
        let stmt = Statement::from_string(
            db.get_database_backend(),
            format!("PRAGMA table_info({table})"),
        );
        db.query_all_raw(stmt)
            .await
            .expect("table_info is queryable")
            .iter()
            .map(|row| {
                (
                    row.try_get_by_index::<String>(1).expect("name decodes"),
                    row.try_get_by_index::<i32>(3).expect("notnull decodes"),
                    row.try_get_by_index::<i32>(5).expect("pk decodes"),
                )
            })
            .collect()
    }

    fn col(name: &str, notnull: i32, pk: i32) -> (String, i32, i32) {
        (name.to_string(), notnull, pk)
    }

    async fn insert_project(
        db: &impl ConnectionTrait,
        owner: i32,
        name: &str,
    ) -> Result<u64, DbErr> {
        exec(
            db,
            "INSERT INTO vanyline_projects (owner_id, name) VALUES (?, ?)",
            vec![owner.into(), name.into()],
        )
        .await
    }

    async fn project_id(db: &impl ConnectionTrait, owner: i32, name: &str) -> i32 {
        scalar(
            db,
            "SELECT id FROM vanyline_projects WHERE owner_id = ? AND name = ?",
            vec![owner.into(), name.into()],
        )
        .await
        .try_into()
        .expect("project id fits in i32")
    }

    async fn insert_sandbox(
        db: &impl ConnectionTrait,
        owner: i32,
        project: i32,
        name: &str,
        cr_name: &str,
    ) -> Result<u64, DbErr> {
        exec(
            db,
            "INSERT INTO vanyline_sandboxes (owner_id, project_id, name, cr_name) \
             VALUES (?, ?, ?, ?)",
            vec![owner.into(), project.into(), name.into(), cr_name.into()],
        )
        .await
    }

    // ----- vanyline_projects (m20261023_000001) ---------------------------------------------

    /// Scenario: `ddl_applique_sur_une_vraie_base` (projects).
    #[tokio::test]
    async fn projects_ddl_applique_sur_une_vraie_base() {
        let db = real_db().await;
        assert_eq!(
            table_columns(&db, "vanyline_projects").await,
            vec![
                col("id", 1, 1),
                col("owner_id", 1, 0),
                col("name", 1, 0),
                col("missing_since", 0, 0),
                col("created_at", 1, 0),
            ]
        );
    }

    /// Scenario: `unicite_owner_et_nom` (projects).
    #[tokio::test]
    async fn projects_unicite_owner_et_nom() {
        let db = real_db().await;
        let alice = user(&db, "alice").await;
        let bob = user(&db, "bob").await;
        insert_project(&db, alice, "demo")
            .await
            .expect("first project inserts");

        let dup = insert_project(&db, alice, "demo").await;
        let err = dup.expect_err("same (owner_id, name) must be rejected");
        assert!(
            err.to_string().contains("UNIQUE"),
            "rejection must be the UNIQUE constraint, got: {err}"
        );
        insert_project(&db, bob, "demo")
            .await
            .expect("uniqueness is per owner, not global");
    }

    /// Scenario: `missing_since_nul_par_defaut_et_created_at_renseigne` (projects).
    #[tokio::test]
    async fn projects_missing_since_nul_par_defaut_et_created_at_renseigne() {
        let db = real_db().await;
        let alice = user(&db, "alice").await;
        insert_project(&db, alice, "demo")
            .await
            .expect("insert with defaults");
        let owner_demo: Vec<Value> = vec![alice.into(), "demo".into()];
        assert_eq!(
            scalar(
                &db,
                "SELECT missing_since IS NULL FROM vanyline_projects WHERE owner_id = ? AND name = ?",
                owner_demo.clone(),
            )
            .await,
            1,
            "missing_since must default to NULL"
        );
        assert_eq!(
            scalar(
                &db,
                "SELECT created_at IS NOT NULL FROM vanyline_projects WHERE owner_id = ? AND name = ?",
                owner_demo,
            )
            .await,
            1,
            "created_at must be filled by the database default"
        );
    }

    /// Scenario: `supprimer_l_utilisateur_emporte_ses_projets` (projects).
    #[tokio::test]
    async fn projects_supprimer_l_utilisateur_emporte_ses_projets() {
        let db = real_db().await;
        let alice = user(&db, "alice").await;
        insert_project(&db, alice, "demo")
            .await
            .expect("project inserts");
        let count = "SELECT COUNT(*) FROM vanyline_projects WHERE owner_id = ?";
        assert_eq!(scalar(&db, count, vec![alice.into()]).await, 1, "control");

        exec(
            &db,
            "DELETE FROM miryad_users WHERE id = ?",
            vec![alice.into()],
        )
        .await
        .expect("user deletes");
        assert_eq!(
            scalar(&db, count, vec![alice.into()]).await,
            0,
            "cascade must remove the project"
        );
    }

    /// Scenario: `owner_inconnu_rejete` (projects).
    #[tokio::test]
    async fn projects_owner_inconnu_rejete() {
        let db = real_db().await;
        let alice = user(&db, "alice").await;
        insert_project(&db, alice, "control")
            .await
            .expect("control: a known owner inserts");
        assert_eq!(
            scalar(
                &db,
                "SELECT COUNT(*) FROM miryad_users WHERE id = 99",
                vec![]
            )
            .await,
            0,
            "precondition: no user 99"
        );

        let err = insert_project(&db, 99, "x")
            .await
            .expect_err("unknown owner must be rejected by the FK");
        assert!(
            err.to_string().contains("FOREIGN KEY"),
            "rejection must be the FK constraint, got: {err}"
        );
    }

    /// Scenario: `down_supprime_la_table` (projects) — appel direct du `down` de la migration.
    #[tokio::test]
    async fn projects_down_supprime_la_table() {
        use super::m20261023_000001_create_vanyline_projects::Migration;

        let db = real_db().await;
        assert!(
            !table_columns(&db, "vanyline_projects").await.is_empty(),
            "precondition: the table exists after up"
        );

        Migration
            .down(&SchemaManager::new(&db))
            .await
            .expect("down succeeds");
        assert!(
            table_columns(&db, "vanyline_projects").await.is_empty(),
            "down must drop vanyline_projects"
        );
    }

    // ----- vanyline_sandboxes (m20261023_000002) --------------------------------------------

    /// Scenario: `ddl_applique_sur_une_vraie_base` (sandboxes).
    #[tokio::test]
    async fn sandboxes_ddl_applique_sur_une_vraie_base() {
        let db = real_db().await;
        assert_eq!(
            table_columns(&db, "vanyline_sandboxes").await,
            vec![
                col("id", 1, 1),
                col("owner_id", 1, 0),
                col("project_id", 1, 0),
                col("name", 1, 0),
                col("cr_name", 1, 0),
                col("missing_since", 0, 0),
                col("created_at", 1, 0),
            ]
        );
    }

    /// Scenario: `meme_nom_dans_deux_projets` (sandboxes) — cas qui échouait avant le 2026-10-23.
    #[tokio::test]
    async fn sandboxes_meme_nom_dans_deux_projets() {
        let db = real_db().await;
        let alice = user(&db, "alice").await;
        insert_project(&db, alice, "a").await.expect("project a");
        insert_project(&db, alice, "b").await.expect("project b");
        let a = project_id(&db, alice, "a").await;
        let b = project_id(&db, alice, "b").await;

        insert_sandbox(&db, alice, a, "main", "a-main")
            .await
            .expect("main in a");
        insert_sandbox(&db, alice, b, "main", "b-main")
            .await
            .expect("main in b: same display name, other project");
    }

    /// Scenario: `nom_unique_dans_un_projet` (sandboxes).
    #[tokio::test]
    async fn sandboxes_nom_unique_dans_un_projet() {
        let db = real_db().await;
        let alice = user(&db, "alice").await;
        insert_project(&db, alice, "a").await.expect("project a");
        let a = project_id(&db, alice, "a").await;
        insert_sandbox(&db, alice, a, "main", "a-main")
            .await
            .expect("first sandbox inserts");

        let err = insert_sandbox(&db, alice, a, "main", "a-main2")
            .await
            .expect_err("same (project_id, name) must be rejected");
        assert!(
            err.to_string().contains("UNIQUE"),
            "rejection must be the UNIQUE constraint, got: {err}"
        );
        insert_sandbox(&db, alice, a, "other", "a-other")
            .await
            .expect("control: another name in the same project inserts");
    }

    /// Scenario: `cr_name_unique_par_proprietaire` (sandboxes).
    #[tokio::test]
    async fn sandboxes_cr_name_unique_par_proprietaire() {
        let db = real_db().await;
        let alice = user(&db, "alice").await;
        let bob = user(&db, "bob").await;
        insert_project(&db, alice, "a").await.expect("project a");
        insert_project(&db, alice, "a-b")
            .await
            .expect("project a-b");
        let a = project_id(&db, alice, "a").await;
        let a_b = project_id(&db, alice, "a-b").await;
        insert_sandbox(&db, alice, a, "b-c", "a-b-c")
            .await
            .expect("first sandbox inserts");

        let err = insert_sandbox(&db, alice, a_b, "c", "a-b-c")
            .await
            .expect_err("same (owner_id, cr_name) must be rejected");
        assert!(
            err.to_string().contains("UNIQUE"),
            "rejection must be the UNIQUE constraint, got: {err}"
        );

        insert_project(&db, bob, "a").await.expect("bob project a");
        let bob_a = project_id(&db, bob, "a").await;
        insert_sandbox(&db, bob, bob_a, "b-c", "a-b-c")
            .await
            .expect("cr_name uniqueness is per owner");
    }

    /// Scenario: `supprimer_le_projet_emporte_ses_sandboxes` (sandboxes).
    #[tokio::test]
    async fn sandboxes_supprimer_le_projet_emporte_ses_sandboxes() {
        let db = real_db().await;
        let alice = user(&db, "alice").await;
        insert_project(&db, alice, "a").await.expect("project a");
        let a = project_id(&db, alice, "a").await;
        insert_sandbox(&db, alice, a, "main", "a-main")
            .await
            .expect("sandbox inserts");
        let count = "SELECT COUNT(*) FROM vanyline_sandboxes WHERE project_id = ?";
        assert_eq!(scalar(&db, count, vec![a.into()]).await, 1, "control");

        exec(
            &db,
            "DELETE FROM vanyline_projects WHERE id = ?",
            vec![a.into()],
        )
        .await
        .expect("project deletes");
        assert_eq!(
            scalar(&db, count, vec![a.into()]).await,
            0,
            "cascade must remove the sandbox"
        );
    }

    /// Scenario: `supprimer_l_utilisateur_emporte_tout` (sandboxes).
    #[tokio::test]
    async fn sandboxes_supprimer_l_utilisateur_emporte_tout() {
        let db = real_db().await;
        let alice = user(&db, "alice").await;
        insert_project(&db, alice, "a").await.expect("project a");
        let a = project_id(&db, alice, "a").await;
        insert_sandbox(&db, alice, a, "main", "a-main")
            .await
            .expect("sandbox inserts");
        let projects = "SELECT COUNT(*) FROM vanyline_projects WHERE owner_id = ?";
        let sandboxes = "SELECT COUNT(*) FROM vanyline_sandboxes WHERE owner_id = ?";
        assert_eq!(
            scalar(&db, projects, vec![alice.into()]).await,
            1,
            "control"
        );
        assert_eq!(
            scalar(&db, sandboxes, vec![alice.into()]).await,
            1,
            "control"
        );

        exec(
            &db,
            "DELETE FROM miryad_users WHERE id = ?",
            vec![alice.into()],
        )
        .await
        .expect("user deletes");
        assert_eq!(scalar(&db, projects, vec![alice.into()]).await, 0);
        assert_eq!(scalar(&db, sandboxes, vec![alice.into()]).await, 0);
    }

    /// Scenario: `projet_inconnu_rejete` (sandboxes).
    #[tokio::test]
    async fn sandboxes_projet_inconnu_rejete() {
        let db = real_db().await;
        let alice = user(&db, "alice").await;
        insert_project(&db, alice, "a").await.expect("project a");
        let a = project_id(&db, alice, "a").await;
        assert_eq!(
            scalar(
                &db,
                "SELECT COUNT(*) FROM vanyline_projects WHERE id = 99",
                vec![],
            )
            .await,
            0,
            "precondition: no project 99"
        );
        insert_sandbox(&db, alice, a, "control", "a-control")
            .await
            .expect("control: a known project inserts");

        let err = insert_sandbox(&db, alice, 99, "main", "x-main")
            .await
            .expect_err("unknown project must be rejected by the FK");
        assert!(
            err.to_string().contains("FOREIGN KEY"),
            "rejection must be the FK constraint, got: {err}"
        );
    }

    /// Scenario: `down_supprime_la_table` (sandboxes) — appel direct du `down` de la migration.
    #[tokio::test]
    async fn sandboxes_down_supprime_la_table() {
        use super::m20261023_000002_create_vanyline_sandboxes::Migration;

        let db = real_db().await;
        assert!(
            !table_columns(&db, "vanyline_sandboxes").await.is_empty(),
            "precondition: the table exists after up"
        );

        Migration
            .down(&SchemaManager::new(&db))
            .await
            .expect("down succeeds");
        assert!(
            table_columns(&db, "vanyline_sandboxes").await.is_empty(),
            "down must drop vanyline_sandboxes"
        );
    }
}

/// Tests de la migration `m20261210_000002_create_vanyline_artifacts`
/// (`./m20261210_000002_create_vanyline_artifacts.sdd`), dérivés de son Scenario
/// (`aller-retour`) et du `Must` (colonnes, FK en cascade, index), dans le harnais `real_db()`
/// (chaîne complète miryad-core + app sur sqlite en mémoire, FK réellement actives).
/// Insertions en SQL brut : ces tests visent le DDL seul, indépendamment de l'entité.
/// Chaque assertion négative est précédée d'un témoin positif (sinon « table absente » ferait
/// passer le test).
#[cfg(test)]
mod artefacts_migration {

    use sea_orm::{ConnectionTrait, DbErr, Statement, Value};
    use sea_orm_migration::{MigrationTrait, SchemaManager};

    use crate::db::test_support::real_db;

    /// Exécute une instruction SQL brute avec paramètres `?`.
    async fn exec(db: &impl ConnectionTrait, sql: &str, values: Vec<Value>) -> Result<u64, DbErr> {
        let stmt = Statement::from_sql_and_values(db.get_database_backend(), sql, values);
        db.execute_raw(stmt).await.map(|res| res.rows_affected())
    }

    /// Valeur entière d'une requête scalaire (`COUNT(*)`).
    async fn scalar(db: &impl ConnectionTrait, sql: &str, values: Vec<Value>) -> i64 {
        let stmt = Statement::from_sql_and_values(db.get_database_backend(), sql, values);
        db.query_one_raw(stmt)
            .await
            .expect("scalar query runs")
            .expect("scalar query returns a row")
            .try_get_by_index::<i64>(0)
            .expect("scalar decodes as integer")
    }

    /// Identifiant d'un utilisateur, via le chemin officiel miryad-core.
    async fn user(db: &impl ConnectionTrait, subject: &str) -> i32 {
        miryad_core::users::resolve_user(db, subject, None)
            .await
            .expect("user resolves")
            .id
    }

    /// Colonnes de `PRAGMA table_info(<table>)` : `(nom, notnull, pk)` dans l'ordre `cid`.
    /// Vide si la table n'existe pas.
    async fn table_columns(db: &impl ConnectionTrait, table: &str) -> Vec<(String, i32, i32)> {
        let stmt = Statement::from_string(
            db.get_database_backend(),
            format!("PRAGMA table_info({table})"),
        );
        db.query_all_raw(stmt)
            .await
            .expect("table_info is queryable")
            .iter()
            .map(|row| {
                (
                    row.try_get_by_index::<String>(1).expect("name decodes"),
                    row.try_get_by_index::<i32>(3).expect("notnull decodes"),
                    row.try_get_by_index::<i32>(5).expect("pk decodes"),
                )
            })
            .collect()
    }

    /// SQL de création d'une table (`sqlite_master`) — `None` si la table n'existe pas.
    async fn table_sql(db: &impl ConnectionTrait, table: &str) -> Option<String> {
        let stmt = Statement::from_sql_and_values(
            db.get_database_backend(),
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = ?",
            [table.into()],
        );
        db.query_one_raw(stmt)
            .await
            .expect("sqlite_master is queryable")
            .and_then(|row| {
                row.try_get_by_index_nullable::<Option<String>>(0)
                    .expect("sql decodes")
            })
    }

    /// Noms des index d'une table (`PRAGMA index_list`).
    async fn index_names(db: &impl ConnectionTrait, table: &str) -> Vec<String> {
        let stmt = Statement::from_sql_and_values(
            db.get_database_backend(),
            format!("PRAGMA index_list({table})"),
            [],
        );
        db.query_all_raw(stmt)
            .await
            .expect("index_list is queryable")
            .iter()
            .filter_map(|row| {
                row.try_get_by_index_nullable::<Option<String>>(1)
                    .expect("name decodes")
            })
            .collect()
    }

    /// Pose un projet et rend son identifiant.
    async fn projet(db: &impl ConnectionTrait, owner: i32, name: &str) -> i32 {
        exec(
            db,
            "INSERT INTO vanyline_projects (owner_id, name) VALUES (?, ?)",
            vec![owner.into(), name.into()],
        )
        .await
        .expect("project inserts");
        scalar(
            db,
            "SELECT id FROM vanyline_projects WHERE owner_id = ? AND name = ?",
            vec![owner.into(), name.into()],
        )
        .await
        .try_into()
        .expect("project id fits in i32")
    }

    /// Pose un artefact brut (les horodatages viennent des défauts de la table) et rend son
    /// identifiant.
    async fn artefact(db: &impl ConnectionTrait, owner: i32, project: i32) -> i32 {
        exec(
            db,
            "INSERT INTO vanyline_artifacts (owner_id, project_id, \"group\", title, html) \
             VALUES (?, ?, 'plan', 'Maquette', '<p>coucou</p>')",
            vec![owner.into(), project.into()],
        )
        .await
        .expect("artifact inserts");
        scalar(
            db,
            "SELECT id FROM vanyline_artifacts WHERE project_id = ? ORDER BY id DESC LIMIT 1",
            vec![project.into()],
        )
        .await
        .try_into()
        .expect("artifact id fits in i32")
    }

    /// `Must` — `up` pose `vanyline_artifacts` : les huit colonnes contractées non nulles
    /// (`id` clé primaire), la FK `project_id` → `vanyline_projects.id` en cascade et l'index
    /// (`owner_id`, `project_id`). La ninth colonne `format` (non nulle, défaut `html`) est
    /// ajoutée par `m20261229_000001_add_artifacts_format` (`./m20261229_000001_add_artifacts_format.sdd`) —
    /// dernière position du `PRAGMA table_info` (colonne ajoutée par `ALTER TABLE`).
    #[tokio::test]
    async fn artefacts_ddl_applique_sur_une_vraie_base() {
        let db = real_db().await;
        assert_eq!(
            table_columns(&db, "vanyline_artifacts").await,
            vec![
                ("id".to_string(), 1, 1),
                ("owner_id".to_string(), 1, 0),
                ("project_id".to_string(), 1, 0),
                ("group".to_string(), 1, 0),
                ("title".to_string(), 1, 0),
                ("html".to_string(), 1, 0),
                ("created_at".to_string(), 1, 0),
                ("updated_at".to_string(), 1, 0),
                ("format".to_string(), 1, 0),
            ]
        );
        let sql = table_sql(&db, "vanyline_artifacts")
            .await
            .expect("table exists after the full migration chain")
            .replace('"', "");
        assert!(
            sql.contains(
                "FOREIGN KEY (project_id) REFERENCES vanyline_projects (id) ON DELETE CASCADE"
            ),
            "cascade FK to vanyline_projects missing from DDL: {sql}"
        );
        let indexes = index_names(&db, "vanyline_artifacts").await;
        assert!(
            indexes
                .iter()
                .any(|name| name == "idx_vanyline_artifacts_owner_project"),
            "named index missing, got: {indexes:?}"
        );
    }

    /// Scenario: `aller-retour` — après `up`, la suppression du projet emporte l'artefact
    /// (cascade FK réellement appliquée par la base), puis le `down` de la migration retire
    /// la table.
    #[tokio::test]
    async fn artefacts_aler_retour() {
        use super::m20261210_000002_create_vanyline_artifacts::Migration;

        let db = real_db().await;
        let alice = user(&db, "alice").await;
        let project = projet(&db, alice, "web").await;
        let artifact = artefact(&db, alice, project).await;
        let count = "SELECT COUNT(*) FROM vanyline_artifacts WHERE owner_id = ?";
        assert_eq!(scalar(&db, count, vec![alice.into()]).await, 1, "control");
        assert!(artifact > 0, "l'artefact posé a un identifiant");

        exec(
            &db,
            "DELETE FROM vanyline_projects WHERE id = ?",
            vec![project.into()],
        )
        .await
        .expect("project deletes");
        assert_eq!(
            scalar(&db, count, vec![alice.into()]).await,
            0,
            "la cascade doit emporter l'artefact avec le projet"
        );

        Migration
            .down(&SchemaManager::new(&db))
            .await
            .expect("down succeeds");
        assert!(
            table_columns(&db, "vanyline_artifacts").await.is_empty(),
            "down must drop vanyline_artifacts"
        );
    }
}

/// Tests de la migration `m20261210_000003_create_vanyline_workflow_schedules`
/// (`./m20261210_000003_create_vanyline_workflow_schedules.sdd`), dérivés du `Must`
/// (colonnes, index UNIQUE sur `project_workflow_id`, FK en cascade vers
/// `vanyline_project_workflows`) et du Scenario (`aller-retour`), dans le harnais
/// `real_db_avant_migration_donnees` (chaîne miryad-core + app d'avant la migration de
/// données du 2026-12-22, sqlite en mémoire, FK réellement actives) : la table
/// `vanyline_workflow_schedules` est supprimée par `m20261222_000001`, ces tests portent
/// donc le schéma d'avant. Insertions en SQL brut : ces tests visent le DDL seul,
/// indépendamment de l'entité. Chaque assertion négative est précédée d'un témoin positif
/// (sinon « table absente » ferait passer le test).
#[cfg(test)]
mod schedules_migration {

    use sea_orm::{ConnectionTrait, DbErr, Statement, Value};
    use sea_orm_migration::{MigrationTrait, SchemaManager};

    /// Exécute une instruction SQL brute avec paramètres `?`.
    async fn exec(db: &impl ConnectionTrait, sql: &str, values: Vec<Value>) -> Result<u64, DbErr> {
        let stmt = Statement::from_sql_and_values(db.get_database_backend(), sql, values);
        db.execute_raw(stmt).await.map(|res| res.rows_affected())
    }

    /// Valeur entière d'une requête scalaire (`COUNT(*)`).
    async fn scalar(db: &impl ConnectionTrait, sql: &str, values: Vec<Value>) -> i64 {
        let stmt = Statement::from_sql_and_values(db.get_database_backend(), sql, values);
        db.query_one_raw(stmt)
            .await
            .expect("scalar query runs")
            .expect("scalar query returns a row")
            .try_get_by_index::<i64>(0)
            .expect("scalar decodes as integer")
    }

    /// Identifiant d'un utilisateur, via le chemin officiel miryad-core.
    async fn user(db: &impl ConnectionTrait, subject: &str) -> i32 {
        miryad_core::users::resolve_user(db, subject, None)
            .await
            .expect("user resolves")
            .id
    }

    /// Colonnes de `PRAGMA table_info(<table>)` : `(nom, notnull, pk)` dans l'ordre `cid`.
    /// Vide si la table n'existe pas.
    async fn table_columns(db: &impl ConnectionTrait, table: &str) -> Vec<(String, i32, i32)> {
        let stmt = Statement::from_string(
            db.get_database_backend(),
            format!("PRAGMA table_info({table})"),
        );
        db.query_all_raw(stmt)
            .await
            .expect("table_info is queryable")
            .iter()
            .map(|row| {
                (
                    row.try_get_by_index::<String>(1).expect("name decodes"),
                    row.try_get_by_index::<i32>(3).expect("notnull decodes"),
                    row.try_get_by_index::<i32>(5).expect("pk decodes"),
                )
            })
            .collect()
    }

    /// SQL de création d'une table (`sqlite_master`) — `None` si la table n'existe pas.
    async fn table_sql(db: &impl ConnectionTrait, table: &str) -> Option<String> {
        let stmt = Statement::from_sql_and_values(
            db.get_database_backend(),
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = ?",
            [table.into()],
        );
        db.query_one_raw(stmt)
            .await
            .expect("sqlite_master is queryable")
            .and_then(|row| {
                row.try_get_by_index_nullable::<Option<String>>(0)
                    .expect("sql decodes")
            })
    }

    /// Pose une définition miryad-core + un rattachement `vanyline_project_workflows` et rend
    /// l'identifiant du rattachement (les FK de la table des planifications exigent une vraie
    /// ligne).
    async fn workflow(db: &impl ConnectionTrait, owner: i32) -> i32 {
        exec(
            db,
            "INSERT INTO miryad_workflow_definitions (name, steps, owner_id, created_at) \
             VALUES (?, '{}', ?, CURRENT_TIMESTAMP)",
            vec!["planifie".into(), owner.into()],
        )
        .await
        .expect("definition seeds");
        let definition = scalar(
            db,
            "SELECT id FROM miryad_workflow_definitions WHERE name = ?",
            vec!["planifie".into()],
        )
        .await;
        exec(
            db,
            "INSERT INTO vanyline_project_workflows (owner_id, project_name, definition_id, scope) \
             VALUES (?, 'web', ?, 'project')",
            vec![owner.into(), definition.into()],
        )
        .await
        .expect("attachment seeds");
        scalar(
            db,
            "SELECT id FROM vanyline_project_workflows WHERE project_name = ?",
            vec!["web".into()],
        )
        .await
        .try_into()
        .expect("attachment id fits in i32")
    }

    /// Pose une planification brute pour un rattachement et rend son identifiant.
    async fn planification(db: &impl ConnectionTrait, owner: i32, workflow: i32) -> i32 {
        exec(
            db,
            "INSERT INTO vanyline_workflow_schedules \
             (owner_id, project_workflow_id, enabled, revision) VALUES (?, ?, 1, 1)",
            vec![owner.into(), workflow.into()],
        )
        .await
        .expect("schedule inserts");
        scalar(
            db,
            "SELECT id FROM vanyline_workflow_schedules WHERE project_workflow_id = ?",
            vec![workflow.into()],
        )
        .await
        .try_into()
        .expect("schedule id fits in i32")
    }

    /// `Must` — `up` pose `vanyline_workflow_schedules` : les onze colonnes contractées
    /// (`id` clé primaire auto-incrémentée ; `owner_id`, `project_workflow_id`, `enabled`,
    /// `revision` non nuls ; les autres nullables), la FK `project_workflow_id` →
    /// `vanyline_project_workflows.id` en cascade et l'index UNIQUE sur
    /// `project_workflow_id`.
    #[tokio::test]
    async fn schedules_ddl_applique_sur_une_vraie_base() {
        let db = super::real_db_avant_migration_donnees().await;
        assert_eq!(
            table_columns(&db, "vanyline_workflow_schedules").await,
            vec![
                ("id".to_string(), 1, 1),
                ("owner_id".to_string(), 1, 0),
                ("project_workflow_id".to_string(), 1, 0),
                ("sandbox_name".to_string(), 0, 0),
                ("every_hours".to_string(), 0, 0),
                ("daily_at".to_string(), 0, 0),
                ("enabled".to_string(), 1, 0),
                ("revision".to_string(), 1, 0),
                ("last_due_ms".to_string(), 0, 0),
                ("last_run_id".to_string(), 0, 0),
                ("last_error".to_string(), 0, 0),
            ]
        );
        let sql = table_sql(&db, "vanyline_workflow_schedules")
            .await
            .expect("table exists after the full migration chain")
            .replace('"', "");
        assert!(
            sql.contains("UNIQUE (project_workflow_id)"),
            "UNIQUE on project_workflow_id missing from DDL: {sql}"
        );
        assert!(
            sql.contains(
                "FOREIGN KEY (project_workflow_id) REFERENCES vanyline_project_workflows (id) ON DELETE CASCADE"
            ),
            "cascade FK to vanyline_project_workflows missing from DDL: {sql}"
        );
    }

    /// Scenario: `aller-retour` — après `up`, la suppression du workflow planifié emporte sa
    /// planification (cascade FK réellement appliquée par la base), puis le `down` de la
    /// migration retire la table.
    #[tokio::test]
    async fn schedules_aler_retour() {
        use super::m20261210_000003_create_vanyline_workflow_schedules::Migration;

        let db = super::real_db_avant_migration_donnees().await;
        let alice = user(&db, "alice").await;
        let workflow = workflow(&db, alice).await;
        let planification = planification(&db, alice, workflow).await;
        let count = "SELECT COUNT(*) FROM vanyline_workflow_schedules WHERE owner_id = ?";
        assert_eq!(scalar(&db, count, vec![alice.into()]).await, 1, "control");
        assert!(planification > 0, "la planification posée a un identifiant");

        exec(
            &db,
            "DELETE FROM vanyline_project_workflows WHERE id = ?",
            vec![workflow.into()],
        )
        .await
        .expect("workflow deletes");
        assert_eq!(
            scalar(&db, count, vec![alice.into()]).await,
            0,
            "la cascade doit emporter la planification avec le workflow"
        );

        Migration
            .down(&SchemaManager::new(&db))
            .await
            .expect("down succeeds");
        assert!(
            table_columns(&db, "vanyline_workflow_schedules")
                .await
                .is_empty(),
            "down must drop vanyline_workflow_schedules"
        );
    }
}

/// Tests de la migration `m20261210_000001_create_vanyline_screen_toolsets`
/// (`./m20261210_000001_create_vanyline_screen_toolsets.sdd`), dérivés de son Scenario
/// (`aller-retour`) et du `Must` (colonnes, index unique `(owner_id, screen)`, aucune FK vers
/// les tables de miryad-core), dans le harnais `real_db()` (chaîne complète miryad-core + app
/// sur sqlite en mémoire). Insertions en SQL brut : ces tests visent le DDL seul,
/// indépendamment de l'entité. Chaque assertion négative est précédée d'un témoin positif.
#[cfg(test)]
mod screen_toolsets_migration {

    use sea_orm::{ConnectionTrait, DbErr, Statement, Value};
    use sea_orm_migration::MigratorTrait;

    use crate::db::test_support::real_db;

    /// Exécute une instruction SQL brute avec paramètres `?`.
    async fn exec(db: &impl ConnectionTrait, sql: &str, values: Vec<Value>) -> Result<u64, DbErr> {
        let stmt = Statement::from_sql_and_values(db.get_database_backend(), sql, values);
        db.execute_raw(stmt).await.map(|res| res.rows_affected())
    }

    /// Valeur entière d'une requête scalaire (`COUNT(*)`).
    async fn scalar(db: &impl ConnectionTrait, sql: &str, values: Vec<Value>) -> i64 {
        let stmt = Statement::from_sql_and_values(db.get_database_backend(), sql, values);
        db.query_one_raw(stmt)
            .await
            .expect("scalar query runs")
            .expect("scalar query returns a row")
            .try_get_by_index::<i64>(0)
            .expect("scalar decodes as integer")
    }

    /// Identifiant d'un utilisateur, via le chemin officiel miryad-core.
    async fn user(db: &impl ConnectionTrait, subject: &str) -> i32 {
        miryad_core::users::resolve_user(db, subject, None)
            .await
            .expect("user resolves")
            .id
    }

    /// Colonnes de `PRAGMA table_info(<table>)` : `(nom, notnull, pk)` dans l'ordre `cid`.
    /// Vide si la table n'existe pas.
    async fn table_columns(db: &impl ConnectionTrait, table: &str) -> Vec<(String, i32, i32)> {
        let stmt = Statement::from_string(
            db.get_database_backend(),
            format!("PRAGMA table_info({table})"),
        );
        db.query_all_raw(stmt)
            .await
            .expect("table_info is queryable")
            .iter()
            .map(|row| {
                (
                    row.try_get_by_index::<String>(1).expect("name decodes"),
                    row.try_get_by_index::<i32>(3).expect("notnull decodes"),
                    row.try_get_by_index::<i32>(5).expect("pk decodes"),
                )
            })
            .collect()
    }

    /// `Must` : la table existe avec ses quatre colonnes contractées et l'index unique
    /// `(owner_id, screen)`, posé sans clé étrangère vers les tables de miryad-core.
    #[tokio::test]
    async fn ddl_applique_sur_une_vraie_base() {
        let db = real_db().await;
        let colonnes = table_columns(&db, "vanyline_screen_toolsets").await;
        assert!(
            colonnes
                .iter()
                .any(|(nom, notnull, pk)| nom == "id" && *notnull == 1 && *pk == 1),
            "id entier auto-incrémenté clé primaire attendu, got: {colonnes:?}"
        );
        for colonne in ["owner_id", "screen"] {
            assert!(
                colonnes
                    .iter()
                    .any(|(nom, notnull, _)| nom == colonne && *notnull == 1),
                "colonne {colonne} non nulle attendue, got: {colonnes:?}"
            );
        }
        assert!(
            colonnes
                .iter()
                .any(|(nom, notnull, _)| nom == "toolsets" && *notnull == 1),
            "colonne toolsets non nulle attendue, got: {colonnes:?}"
        );
        // Index unique (owner_id, screen) — `PRAGMA index_list` + `index_info`.
        let stmt = Statement::from_string(
            db.get_database_backend(),
            "SELECT name, \"unique\" FROM pragma_index_list('vanyline_screen_toolsets')"
                .to_string(),
        );
        let index = db
            .query_all_raw(stmt)
            .await
            .expect("index_list is queryable");
        assert!(
            !index.is_empty(),
            "au moins un index sur vanyline_screen_toolsets, got aucune ligne"
        );
        let unicite = index
            .iter()
            .any(|res| res.try_get_by_index::<i64>(1).expect("unique decodes") != 0);
        assert!(unicite, "un index UNIQUE est attendu");
        // Aucune FK vers les tables de miryad-core (`Must not`).
        let fks = scalar(
            &db,
            "SELECT COUNT(*) FROM pragma_foreign_key_list('vanyline_screen_toolsets')",
            vec![],
        )
        .await;
        assert_eq!(fks, 0, "aucune clé étrangère ne doit être posée");
    }

    /// Scenario: `aller-retour` — deux insertions de même (`owner_id`, `screen`) : la
    /// seconde échoue (index unique) ; après `down`, la table n'existe plus. Harnais
    /// `real_db_avant_migration_donnees` (2026-12-22) : la migration de données
    /// `m20261222_000001` (onzième, `down` no-op) est exclue — un `down` de chaîne
    /// complet la rencontrerait en premier sans effet.
    #[tokio::test]
    async fn aller_retour() {
        let db = super::real_db_avant_migration_donnees().await;
        let alice = user(&db, "alice").await;
        let insert = |owner: i32| {
            exec(
                &db,
                "INSERT INTO vanyline_screen_toolsets (owner_id, screen, toolsets) \
                 VALUES (?, 'sandbox', '[\"a\"]')",
                vec![owner.into()],
            )
        };
        insert(alice)
            .await
            .expect("première insertion du couple (owner_id, screen)");
        let refus = insert(alice).await.expect_err(
            "la seconde insertion du même (owner_id, screen) doit être refusée par l'index unique",
        );
        assert!(
            refus.to_string().contains("UNIQUE"),
            "le refus doit venir de l'index unique, got: {refus}"
        );

        // `down` de la chaîne app (dix pas) : la table doit disparaître.
        crate::migration::Migrator::down(&db, Some(10))
            .await
            .expect("dix pas de down sur la chaîne app");
        let presente = scalar(
            &db,
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' \
             AND name = 'vanyline_screen_toolsets'",
            vec![],
        )
        .await;
        assert_eq!(presente, 0, "la table doit disparaître après down");
    }
}

/// Tests de la migration destructive `m20261222_000001_migrate_schedules_to_triggers`
/// (`./m20261222_000001_migrate_schedules_to_triggers.sdd`), dérivés de ses six Scenarios,
/// dans le harnais `real_db_avant_migration_donnees` (chaîne d'avant la migration de données :
/// `vanyline_workflow_schedules` existe encore, `miryad_workflow_triggers` est posée par
/// miryad-core). Insertions en SQL brut : la migration elle-même lit et écrit en SQL brut.
#[cfg(test)]
mod schedules_to_triggers_migration {

    use sea_orm::{ConnectionTrait, DbErr, Statement, Value};
    use sea_orm_migration::{MigrationTrait, SchemaManager};

    use super::real_db_avant_migration_donnees;

    // La migration sous test.
    use super::m20261222_000001_migrate_schedules_to_triggers::Migration;

    /// Exécute une instruction SQL brute avec paramètres `?`.
    async fn exec(db: &impl ConnectionTrait, sql: &str, values: Vec<Value>) -> Result<u64, DbErr> {
        let stmt = Statement::from_sql_and_values(db.get_database_backend(), sql, values);
        db.execute_raw(stmt).await.map(|res| res.rows_affected())
    }

    /// Identifiant d'un utilisateur, via le chemin officiel miryad-core.
    async fn user(db: &impl ConnectionTrait, subject: &str) -> i32 {
        miryad_core::users::resolve_user(db, subject, None)
            .await
            .expect("user resolves")
            .id
    }

    /// Pose une définition miryad-core et rend son identifiant.
    async fn definition(db: &impl ConnectionTrait, owner: i32, name: &str) -> i64 {
        exec(
            db,
            "INSERT INTO miryad_workflow_definitions (name, steps, owner_id, created_at) \
             VALUES (?, '{}', ?, CURRENT_TIMESTAMP)",
            vec![name.into(), owner.into()],
        )
        .await
        .expect("definition seeds");
        let stmt = Statement::from_sql_and_values(
            db.get_database_backend(),
            "SELECT id FROM miryad_workflow_definitions WHERE name = ?",
            vec![name.into()],
        );
        db.query_one_raw(stmt)
            .await
            .expect("definition lookup runs")
            .expect("definition was seeded")
            .try_get_by_index::<i64>(0)
            .expect("definition id decodes")
    }

    /// Pose un rattachement `vanyline_project_workflows` vers une définition et rend son
    /// identifiant.
    async fn rattachement(
        db: &impl ConnectionTrait,
        owner: i32,
        definition: i64,
        project: &str,
    ) -> i64 {
        exec(
            db,
            "INSERT INTO vanyline_project_workflows (owner_id, project_name, definition_id, scope) \
             VALUES (?, ?, ?, 'project')",
            vec![owner.into(), project.into(), definition.into()],
        )
        .await
        .expect("attachment seeds");
        let stmt = Statement::from_sql_and_values(
            db.get_database_backend(),
            "SELECT id FROM vanyline_project_workflows WHERE owner_id = ? AND project_name = ?",
            vec![owner.into(), project.into()],
        );
        db.query_one_raw(stmt)
            .await
            .expect("attachment lookup runs")
            .expect("attachment was seeded")
            .try_get_by_index::<i64>(0)
            .expect("attachment id decodes")
    }

    /// Pose une planification brute (colonnes portées par la migration) et rend son
    /// identifiant.
    async fn planification(
        db: &impl ConnectionTrait,
        owner: i32,
        workflow: i64,
        every_hours: Option<i64>,
        daily_at: Option<&str>,
        sandbox_name: Option<&str>,
        enabled: bool,
    ) -> i64 {
        exec(
            db,
            "INSERT INTO vanyline_workflow_schedules \
             (owner_id, project_workflow_id, sandbox_name, every_hours, daily_at, enabled, revision) \
             VALUES (?, ?, ?, ?, ?, ?, 1)",
            vec![
                owner.into(),
                workflow.into(),
                sandbox_name.map_or(Value::String(None), |value| {
                    Value::String(Some(value.to_owned()))
                }),
                every_hours.map_or(Value::BigInt(None), |value| {
                    Value::BigInt(Some(value))
                }),
                daily_at.map_or(Value::String(None), |value| {
                    Value::String(Some(value.to_owned()))
                }),
                Value::Bool(Some(enabled)),
            ],
        )
        .await
        .expect("schedule inserts");
        let stmt = Statement::from_sql_and_values(
            db.get_database_backend(),
            "SELECT id FROM vanyline_workflow_schedules WHERE project_workflow_id = ?",
            vec![workflow.into()],
        );
        db.query_one_raw(stmt)
            .await
            .expect("schedule lookup runs")
            .expect("schedule was seeded")
            .try_get_by_index::<i64>(0)
            .expect("schedule id decodes")
    }

    /// Pose une ligne orpheline : `project_workflow_id` pointe vers un rattachement inexistant
    /// (la définition a disparu). Les clés étrangères sont coupées le temps de l'insertion,
    /// sinon la base refus la ligne — c'est précisément l'état qu'une migration héritée peut
    /// trouver.
    async fn planification_orpheline(db: &impl ConnectionTrait, owner: i32) {
        db.execute_raw(Statement::from_string(
            db.get_database_backend(),
            "PRAGMA foreign_keys = OFF",
        ))
        .await
        .expect("foreign keys disable");
        exec(
            db,
            "INSERT INTO vanyline_workflow_schedules \
             (owner_id, project_workflow_id, enabled, revision) VALUES (?, 999999, 1, 1)",
            vec![owner.into()],
        )
        .await
        .expect("orphan schedule inserts");
        db.execute_raw(Statement::from_string(
            db.get_database_backend(),
            "PRAGMA foreign_keys = ON",
        ))
        .await
        .expect("foreign keys re-enable");
    }

    /// Une liaison migrée, relue en SQL brut.
    struct Liaison {
        enabled: bool,
        source_kind: String,
        interval_secs: Option<i64>,
        workflow_name: String,
        vars: serde_json::Value,
    }

    /// Rend l'unique liaison de `owner` — panique s'il y en a zéro ou plusieurs.
    async fn liaison(db: &impl ConnectionTrait, owner: i32) -> Liaison {
        let stmt = Statement::from_sql_and_values(
            db.get_database_backend(),
            "SELECT enabled, source_kind, interval_secs, workflow_name, vars \
             FROM miryad_workflow_triggers WHERE owner_id = ? ORDER BY id",
            vec![owner.into()],
        );
        let rows = db
            .query_all_raw(stmt)
            .await
            .expect("triggers are queryable");
        assert_eq!(rows.len(), 1, "exactly one migrated liaison for the owner");
        let row = &rows[0];
        Liaison {
            enabled: row.try_get_by_index::<bool>(0).expect("enabled decodes"),
            source_kind: row
                .try_get_by_index::<String>(1)
                .expect("source_kind decodes"),
            interval_secs: row
                .try_get_by_index_nullable::<Option<i64>>(2)
                .expect("interval_secs decodes"),
            workflow_name: row
                .try_get_by_index::<String>(3)
                .expect("workflow_name decodes"),
            vars: serde_json::from_str(
                &row.try_get_by_index::<String>(4)
                    .expect("vars decodes as text on sqlite"),
            )
            .expect("vars is valid JSON"),
        }
    }

    /// Nombre de liaisons de `owner` dans `miryad_workflow_triggers`.
    async fn nb_liaisons(db: &impl ConnectionTrait, owner: i32) -> i64 {
        let stmt = Statement::from_sql_and_values(
            db.get_database_backend(),
            "SELECT COUNT(*) FROM miryad_workflow_triggers WHERE owner_id = ?",
            vec![owner.into()],
        );
        db.query_one_raw(stmt)
            .await
            .expect("count runs")
            .expect("count returns a row")
            .try_get_by_index::<i64>(0)
            .expect("count decodes")
    }

    /// La table existe-t-elle (`sqlite_master`) ?
    async fn table_existe(db: &impl ConnectionTrait, table: &str) -> bool {
        let stmt = Statement::from_sql_and_values(
            db.get_database_backend(),
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?",
            vec![table.into()],
        );
        db.query_one_raw(stmt)
            .await
            .expect("sqlite_master is queryable")
            .expect("sqlite_master returns a row")
            .try_get_by_index::<i64>(0)
            .expect("count decodes")
            > 0
    }

    /// Scenario: `planification toutes les N heures` — ligne `every_hours = 6`, active, sans
    /// sandbox, sur un rattachement de définition `alice/demo/ci`.
    #[tokio::test]
    async fn planification_toutes_les_n_heures() {
        let db = real_db_avant_migration_donnees().await;
        let alice = user(&db, "alice").await;
        let definition = definition(&db, alice, "alice/demo/ci").await;
        let rattachement = rattachement(&db, alice, definition, "web").await;
        planification(&db, alice, rattachement, Some(6), None, None, true).await;

        Migration
            .up(&SchemaManager::new(&db))
            .await
            .expect("up succeeds");

        let liaison = liaison(&db, alice).await;
        assert_eq!(liaison.interval_secs, Some(21_600), "6 × 3600");
        assert_eq!(liaison.workflow_name, "alice/demo/ci");
        assert_eq!(liaison.vars, serde_json::json!({}), "pas de sandbox posée");
        assert!(liaison.enabled, "la planification était active");
        assert_eq!(liaison.source_kind, "schedule");
        assert!(
            !table_existe(&db, "vanyline_workflow_schedules").await,
            "l'ancienne table doit être supprimée"
        );
    }

    /// Scenario: `planification quotidienne devenue intervalle` — ligne `daily_at = "03:00"`,
    /// l'heure fixe n'est plus exprimable : intervalle de 86400 s.
    #[tokio::test]
    async fn planification_quotidienne_devenue_intervalle() {
        let db = real_db_avant_migration_donnees().await;
        let alice = user(&db, "alice").await;
        let definition = definition(&db, alice, "alice/demo/quotidien").await;
        let rattachement = rattachement(&db, alice, definition, "web").await;
        planification(&db, alice, rattachement, None, Some("03:00"), None, true).await;

        Migration
            .up(&SchemaManager::new(&db))
            .await
            .expect("up succeeds");

        let liaison = liaison(&db, alice).await;
        assert_eq!(liaison.interval_secs, Some(86_400), "daily_at → 86400 s");
    }

    /// Scenario: `sandbox conservée` — ligne de portée sandbox avec `sandbox_name = "web"` :
    /// la liaison porte `vars = {"sandbox": "web"}`.
    #[tokio::test]
    async fn sandbox_conservee() {
        let db = real_db_avant_migration_donnees().await;
        let alice = user(&db, "alice").await;
        let definition = definition(&db, alice, "alice/demo/sandbox").await;
        let rattachement = rattachement(&db, alice, definition, "web").await;
        planification(&db, alice, rattachement, Some(1), None, Some("web"), true).await;

        Migration
            .up(&SchemaManager::new(&db))
            .await
            .expect("up succeeds");

        let liaison = liaison(&db, alice).await;
        assert_eq!(liaison.vars, serde_json::json!({"sandbox": "web"}));
    }

    /// Scenario: `ligne orpheline` — une ligne dont la définition a disparu est ignorée, les
    /// autres sont migrées, la migration réussit.
    #[tokio::test]
    async fn ligne_orpheline() {
        let db = real_db_avant_migration_donnees().await;
        let alice = user(&db, "alice").await;
        let definition = definition(&db, alice, "alice/demo/orpheline").await;
        let rattachement = rattachement(&db, alice, definition, "web").await;
        planification(&db, alice, rattachement, Some(2), None, None, true).await;
        planification_orpheline(&db, alice).await;

        Migration
            .up(&SchemaManager::new(&db))
            .await
            .expect("up succeeds despite the orphan row");

        assert_eq!(
            nb_liaisons(&db, alice).await,
            1,
            "seule la ligne valide est migrée"
        );
        assert!(
            !table_existe(&db, "vanyline_workflow_schedules").await,
            "l'ancienne table doit être supprimée"
        );
    }

    /// Scenario: `désactivée reste désactivée` — ligne `enabled = false` : la liaison est
    /// `enabled = false`.
    #[tokio::test]
    async fn desactivee_restee_desactivee() {
        let db = real_db_avant_migration_donnees().await;
        let alice = user(&db, "alice").await;
        let definition = definition(&db, alice, "alice/demo/pausee").await;
        let rattachement = rattachement(&db, alice, definition, "web").await;
        planification(&db, alice, rattachement, Some(4), None, None, false).await;

        Migration
            .up(&SchemaManager::new(&db))
            .await
            .expect("up succeeds");

        let liaison = liaison(&db, alice).await;
        assert!(!liaison.enabled, "la planification était désactivée");
    }

    /// Writer de capture pour le journal du test (même patron que
    /// `feeds::tests::CaptureJournal`) — le `warn` du `down` no-op est vérifié sur la sortie.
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

    /// Scenario: `retour arrière sans effet` — migration appliquée, `down` réussit sans
    /// toucher à la base : ni la table `vanyline_workflow_schedules` n'est recréée, ni la
    /// liaison migrée n'est supprimée ; un `warn` (« données de planification non
    /// restaurées ») est émis. Le `down` ne bloque PAS le retour arrière des migrations
    /// précédentes (`Must`) : un `Migrator::down` de plusieurs pas le traverse — ce pas
    /// est roulé par `feeds::entity::tests::migration_reversible` (`down(Some(2))`).
    #[test]
    fn retour_arriere_sans_effet() {
        use tracing_subscriber::prelude::__tracing_subscriber_SubscriberExt as _;

        // Runtime dédié, test synchrone : l'appel du `down` est entouré du subscriber de
        // capture par `with_default` (closure synchrone) ; un `block_on` imbriqué dans un
        // `#[tokio::test]` serait refusé par tokio.
        let runtime = tokio::runtime::Runtime::new().expect("runtime de test créé");
        let (db, alice) = runtime.block_on(async {
            let db = real_db_avant_migration_donnees().await;
            let alice = user(&db, "alice").await;
            let definition = definition(&db, alice, "alice/demo/sans-retour").await;
            let rattachement = rattachement(&db, alice, definition, "web").await;
            planification(&db, alice, rattachement, Some(3), None, None, true).await;
            Migration
                .up(&SchemaManager::new(&db))
                .await
                .expect("up succeeds");
            (db, alice)
        });

        let journal = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let subscriber = tracing_subscriber::registry().with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(CaptureJournal(std::sync::Arc::clone(&journal))),
        );
        let rendu = tracing::subscriber::with_default(subscriber, || {
            runtime.block_on(Migration.down(&SchemaManager::new(&db)))
        });
        rendu.expect("le retour arrière réussit — le no-op ne rend pas d'erreur");

        let texte = String::from_utf8(
            journal
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone(),
        )
        .expect("journal en UTF-8");
        assert!(
            texte.contains("données de planification non restaurées"),
            "le no-op journalise un warn, journal : {texte}"
        );

        runtime.block_on(async {
            // Base inchangée : la liaison migrée est toujours là, l'ancienne table
            // toujours absente (supprimée par `up`, jamais recréée par `down`).
            assert_eq!(nb_liaisons(&db, alice).await, 1);
            assert!(
                !table_existe(&db, "vanyline_workflow_schedules").await,
                "down ne doit pas recréer l'ancienne table"
            );
        });
    }
}

/// Tests de la migration `m20261224_000001_create_vanyline_user_secrets`
/// (`../user_secrets.sdd`, tâche 0.1.1), dérivés de son `Exposes` (colonnes `subject`,
/// `reference`, `ciphertext`, `nonce`, `updated_at`, unique (`subject`, `reference`))
/// et de son `down`, dans le harnais `real_db()` (chaîne complète miryad-core + app sur
/// sqlite en mémoire). Insertions en SQL brut : ces tests visent le DDL seul,
/// indépendamment de l'entité.
#[cfg(test)]
mod user_secret_migrations {

    use sea_orm::{ConnectionTrait, DbErr, Statement, Value};
    use sea_orm_migration::{MigrationTrait, SchemaManager};

    use crate::db::test_support::real_db;

    /// Exécute une instruction SQL brute avec paramètres `?`.
    async fn exec(db: &impl ConnectionTrait, sql: &str, values: Vec<Value>) -> Result<u64, DbErr> {
        let stmt = Statement::from_sql_and_values(db.get_database_backend(), sql, values);
        db.execute_raw(stmt).await.map(|res| res.rows_affected())
    }

    /// Colonnes de `PRAGMA table_info(<table>)` : `(nom, notnull, pk)` dans l'ordre `cid`.
    /// Vide si la table n'existe pas.
    async fn table_columns(db: &impl ConnectionTrait, table: &str) -> Vec<(String, i32, i32)> {
        let stmt = Statement::from_string(
            db.get_database_backend(),
            format!("PRAGMA table_info({table})"),
        );
        db.query_all_raw(stmt)
            .await
            .expect("table_info is queryable")
            .iter()
            .map(|row| {
                (
                    row.try_get_by_index::<String>(1).expect("name decodes"),
                    row.try_get_by_index::<i32>(3).expect("notnull decodes"),
                    row.try_get_by_index::<i32>(5).expect("pk decodes"),
                )
            })
            .collect()
    }

    /// `Exposes` — `up` pose `vanyline_user_secrets` : les cinq colonnes contractées non
    /// nulles, clé primaire composite (`subject`, `reference`) — pas de colonne `id`.
    #[tokio::test]
    async fn ddl_user_secrets_appliquee() {
        let db = real_db().await;
        assert_eq!(
            table_columns(&db, "vanyline_user_secrets").await,
            vec![
                ("subject".to_string(), 1, 1),
                ("reference".to_string(), 1, 2),
                ("ciphertext".to_string(), 1, 0),
                ("nonce".to_string(), 1, 0),
                ("updated_at".to_string(), 1, 0),
            ]
        );
    }

    /// `Exposes` — unique (`subject`, `reference`) : une seconde ligne identique est
    /// refusée, une autre référence ou un autre sujet passe.
    #[tokio::test]
    async fn unicite_subject_reference() {
        let db = real_db().await;
        let insert = |subject: &str, reference: &str| {
            exec(
                &db,
                "INSERT INTO vanyline_user_secrets \
                 (subject, reference, ciphertext, nonce, updated_at) \
                 VALUES (?, ?, x'01020304', x'05060708090a0b0c0d0e0f10', CURRENT_TIMESTAMP)",
                vec![subject.into(), reference.into()],
            )
        };
        insert("alice", "VNL_SECRET_PROXY")
            .await
            .expect("première ligne posée");
        let doublon = insert("alice", "VNL_SECRET_PROXY")
            .await
            .expect_err("le même (subject, reference) doit être refusé");
        assert!(
            doublon.to_string().contains("UNIQUE"),
            "le refus doit venir de la contrainte unique, got: {doublon}"
        );
        insert("alice", "VNL_SECRET_AUTRE")
            .await
            .expect("une autre référence passe");
        insert("bob", "VNL_SECRET_PROXY")
            .await
            .expect("un autre sujet passe");
    }

    /// `down` supprime la table (appel direct de la migration — même patron que
    /// `projects_down_supprime_la_table`).
    #[tokio::test]
    async fn down_supprime_la_table() {
        use super::m20261224_000001_create_vanyline_user_secrets::Migration;

        let db = real_db().await;
        assert!(
            !table_columns(&db, "vanyline_user_secrets").await.is_empty(),
            "precondition: the table exists after up"
        );

        Migration
            .down(&SchemaManager::new(&db))
            .await
            .expect("down succeeds");
        assert!(
            table_columns(&db, "vanyline_user_secrets").await.is_empty(),
            "down must drop vanyline_user_secrets"
        );
    }
}

/// Tests de la migration `m20261226_000001_create_vanyline_user_activity`
/// (`../db/entities/user_activity.sdd`), dérivés de son `Scenario`
/// `migration_aller_retour` : une base à la version précédente avec des données, `up`
/// puis `down` — la table apparaît puis disparaît, les autres données sont intactes.
/// Harnais : sqlite en mémoire (comme le reste de la chaîne), seeds en SQL brut pour
/// l'indépendance vis-à-vis des entités.
#[cfg(test)]
mod user_activity_migration {

    use sea_orm::{
        ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, Statement, Value,
    };
    use sea_orm_migration::{MigrationTrait, MigratorTrait, SchemaManager};

    /// Exécute une instruction SQL brute avec paramètres `?`.
    async fn exec(db: &impl ConnectionTrait, sql: &str, values: Vec<Value>) -> Result<u64, DbErr> {
        let stmt = Statement::from_sql_and_values(db.get_database_backend(), sql, values);
        db.execute_raw(stmt).await.map(|res| res.rows_affected())
    }

    /// Colonnes de `PRAGMA table_info(<table>)` : `(nom, notnull, pk)` dans l'ordre `cid`.
    /// Vide si la table n'existe pas.
    async fn table_columns(db: &impl ConnectionTrait, table: &str) -> Vec<(String, i32, i32)> {
        let stmt = Statement::from_string(
            db.get_database_backend(),
            format!("PRAGMA table_info({table})"),
        );
        db.query_all_raw(stmt)
            .await
            .expect("table_info is queryable")
            .iter()
            .map(|row| {
                (
                    row.try_get_by_index::<String>(1).expect("name decodes"),
                    row.try_get_by_index::<i32>(3).expect("notnull decodes"),
                    row.try_get_by_index::<i32>(5).expect("pk decodes"),
                )
            })
            .collect()
    }

    /// Nombre de lignes d'une table, par SQL brut.
    async fn nb_lignes(db: &impl ConnectionTrait, table: &str) -> i64 {
        let stmt = Statement::from_string(
            db.get_database_backend(),
            format!("SELECT COUNT(*) FROM {table}"),
        );
        db.query_one_raw(stmt)
            .await
            .expect("count is queryable")
            .expect("COUNT renvoie une ligne")
            .try_get_by_index::<i64>(0)
            .expect("count décode en entier")
    }

    /// Scenario: `migration_aller_retour`.
    #[tokio::test]
    async fn migration_aller_retour() {
        let db = sea_orm::Database::connect("sqlite::memory:")
            .await
            .expect("in-memory sqlite connects");
        miryad_core::migration::Migrator::up(&db, None)
            .await
            .expect("miryad-core migrations apply first");
        // Version précédente : les douze premiers pas de la chaîne app — la migration
        // testée est la treizième (dernière position du vec).
        crate::migration::Migrator::up(&db, Some(12))
            .await
            .expect("app migrations apply cleanly up to the previous version");

        // Des données à la version précédente : un utilisateur miryad-core et un réglage
        // de l'app — des tables posées avant la migration testée.
        miryad_core::users::resolve_user(&db, "alice", None)
            .await
            .expect("user seeds");
        exec(
            &db,
            "INSERT INTO vanyline_app_settings (key, value) VALUES (?, ?)",
            vec![
                "default_profile".into(),
                serde_json::json!({"profile": "default"}).to_string().into(),
            ],
        )
        .await
        .expect("app setting seeds");

        // `up` : la migration s'applique, la table apparaît avec les colonnes contractées
        // (`Must`) — `subject` texte clé primaire non nul, `last_seen_at` non nul.
        crate::migration::Migrator::up(&db, None)
            .await
            .expect("up applies the migration");
        assert_eq!(
            table_columns(&db, "vanyline_user_activity").await,
            vec![
                ("subject".to_string(), 1, 1),
                ("last_seen_at".to_string(), 1, 0),
            ],
            "up must pose vanyline_user_activity as contracted (subject PK not null, last_seen_at not null)"
        );

        // `down` : la table disparaît, seule (`Must` : supprimer cette seule table).
        super::m20261226_000001_create_vanyline_user_activity::Migration
            .down(&SchemaManager::new(&db))
            .await
            .expect("down succeeds");
        assert!(
            table_columns(&db, "vanyline_user_activity")
                .await
                .is_empty(),
            "down must drop vanyline_user_activity"
        );

        // Les autres données sont intactes : l'utilisateur et le réglage, sémentés avant
        // la migration, survivent au retour arrière.
        let alice = miryad_core::users::user::Entity::find()
            .filter(miryad_core::users::user::Column::Subject.eq("alice"))
            .one(&db)
            .await
            .expect("users table queryable")
            .expect("alice must survive the down");
        assert_eq!(alice.subject, "alice");
        assert_eq!(
            nb_lignes(&db, "vanyline_app_settings").await,
            1,
            "l'app setting must survive the down"
        );
    }
}

/// Tests de la migration `m20261227_000001_create_vanyline_agent_choices`
/// (`./m20261227_000001_create_vanyline_agent_choices.sdd`), dérivés de son `Scenario`
/// `aller-retour` et du `Must` (cinq colonnes non nulles, `id` auto-incrémenté clé primaire,
/// index unique (`subject`, `project`, `slot`)). Harnais : sqlite en mémoire (même motif que
/// `user_activity_migration`). Seeds en SQL brut : indépendance vis-à-vis de l'entité.
#[cfg(test)]
mod agent_choices_migration {

    use sea_orm::{ConnectionTrait, DbErr, Statement, Value};
    use sea_orm_migration::{MigrationTrait, MigratorTrait, SchemaManager};

    /// La migration sous test.
    use super::m20261227_000001_create_vanyline_agent_choices::Migration;

    /// Exécute une instruction SQL brute avec paramètres `?`.
    async fn exec(db: &impl ConnectionTrait, sql: &str, values: Vec<Value>) -> Result<u64, DbErr> {
        let stmt = Statement::from_sql_and_values(db.get_database_backend(), sql, values);
        db.execute_raw(stmt).await.map(|res| res.rows_affected())
    }

    /// Colonnes de `PRAGMA table_info(<table>)` : `(nom, notnull, pk)` dans l'ordre `cid`.
    /// Vide si la table n'existe pas.
    async fn table_columns(db: &impl ConnectionTrait, table: &str) -> Vec<(String, i32, i32)> {
        let stmt = Statement::from_string(
            db.get_database_backend(),
            format!("PRAGMA table_info({table})"),
        );
        db.query_all_raw(stmt)
            .await
            .expect("table_info is queryable")
            .iter()
            .map(|row| {
                (
                    row.try_get_by_index::<String>(1).expect("name decodes"),
                    row.try_get_by_index::<i32>(3).expect("notnull decodes"),
                    row.try_get_by_index::<i32>(5).expect("pk decodes"),
                )
            })
            .collect()
    }

    /// SQL source d'une table (`sqlite_master`), `None` si absente.
    async fn table_sql(db: &impl ConnectionTrait, table: &str) -> Option<String> {
        let stmt = Statement::from_sql_and_values(
            db.get_database_backend(),
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = ?",
            vec![table.into()],
        );
        db.query_one_raw(stmt)
            .await
            .expect("sqlite_master is queryable")
            .map(|row| row.try_get_by_index::<String>(0).expect("sql decodes"))
    }

    /// Noms des index UNIQUE d'une table (`PRAGMA index_list`).
    async fn index_uniques(db: &impl ConnectionTrait, table: &str) -> Vec<String> {
        let stmt = Statement::from_string(
            db.get_database_backend(),
            format!("SELECT name FROM pragma_index_list('{table}') WHERE \"unique\" = 1"),
        );
        db.query_all_raw(stmt)
            .await
            .expect("index_list is queryable")
            .iter()
            .map(|row| row.try_get_by_index::<String>(0).expect("name decodes"))
            .collect()
    }

    /// Colonnes d'un index (`PRAGMA index_info`), dans l'ordre de l'index.
    async fn colonnes_index(db: &impl ConnectionTrait, index: &str) -> Vec<String> {
        let stmt = Statement::from_string(
            db.get_database_backend(),
            format!("PRAGMA index_info('{index}')"),
        );
        db.query_all_raw(stmt)
            .await
            .expect("index_info is queryable")
            .iter()
            .map(|row| row.try_get_by_index::<String>(2).expect("name decodes"))
            .collect()
    }

    /// `Must` — la table existe avec `id` entier auto-incrémenté clé primaire, les quatre
    /// colonnes texte non nulles et l'index unique (`subject`, `project`, `slot`). Dérivé du
    /// `Must` (pas de `Scenario` dédié à la forme du DDL).
    #[tokio::test]
    async fn ddl_applique_sur_une_vraie_base() {
        let db = crate::db::test_support::real_db().await;
        let colonnes = table_columns(&db, "vanyline_agent_choices").await;
        assert!(
            colonnes
                .iter()
                .any(|(nom, notnull, pk)| nom == "id" && *notnull == 1 && *pk == 1),
            "id entier auto-incrémenté clé primaire attendu, got: {colonnes:?}"
        );
        for colonne in ["subject", "project", "slot", "agent"] {
            assert!(
                colonnes
                    .iter()
                    .any(|(nom, notnull, _)| nom == colonne && *notnull == 1),
                "colonne {colonne} non nulle attendue, got: {colonnes:?}"
            );
        }
        let sql = table_sql(&db, "vanyline_agent_choices")
            .await
            .expect("la table est posée par la chaîne complète");
        assert!(
            sql.contains("AUTOINCREMENT"),
            "id doit être AUTOINCREMENT, got: {sql}"
        );
        let uniques = index_uniques(&db, "vanyline_agent_choices").await;
        assert_eq!(
            uniques.len(),
            1,
            "un seul index UNIQUE attendu, got: {uniques:?}"
        );
        let mut colonnes_index = colonnes_index(&db, &uniques[0]).await;
        colonnes_index.sort();
        assert_eq!(
            colonnes_index,
            vec![
                "project".to_string(),
                "slot".to_string(),
                "subject".to_string()
            ],
            "l'index unique porte (subject, project, slot)"
        );
    }

    /// Scenario: `aller-retour` — une base au niveau précédent (treize premiers pas, la
    /// migration testée étant la quatorzième), `up` puis `down` : la table existe avec son
    /// index unique (un doublon (`subject`, `project`, `slot`) est refusé), puis n'existe
    /// plus.
    #[tokio::test]
    async fn aller_retour() {
        let db = sea_orm::Database::connect("sqlite::memory:")
            .await
            .expect("in-memory sqlite connects");
        miryad_core::migration::Migrator::up(&db, None)
            .await
            .expect("miryad-core migrations apply first");
        // Version précédente : les treize premiers pas de la chaîne app.
        crate::migration::Migrator::up(&db, Some(13))
            .await
            .expect("app migrations apply cleanly up to the previous version");

        // `up` : la table apparaît (la migration seule, hors chaîne complète).
        Migration
            .up(&SchemaManager::new(&db))
            .await
            .expect("up applique la migration");
        assert!(
            table_columns(&db, "vanyline_agent_choices").await.len() == 5,
            "cinq colonnes attendues après up, got: {:?}",
            table_columns(&db, "vanyline_agent_choices").await
        );

        // L'index unique refuse un doublon (`Must` — une seule ligne par
        // (subject, project, slot)) : deux lignes distinctes passent, le doublon est refusé.
        exec(
            &db,
            "INSERT INTO vanyline_agent_choices (subject, project, slot, agent) \
             VALUES ('alice', '', 'home', 'a')",
            vec![],
        )
        .await
        .expect("première ligne (défaut home)");
        exec(
            &db,
            "INSERT INTO vanyline_agent_choices (subject, project, slot, agent) \
             VALUES ('alice', 'p', 'sandbox', 'c')",
            vec![],
        )
        .await
        .expect("ligne projet distincte");
        let refus = exec(
            &db,
            "INSERT INTO vanyline_agent_choices (subject, project, slot, agent) \
             VALUES ('alice', '', 'home', 'b')",
            vec![],
        )
        .await
        .expect_err("le doublon (subject, project, slot) doit être refusé par l'index unique");
        assert!(
            refus.to_string().contains("UNIQUE"),
            "le refus doit venir de l'index unique, got: {refus}"
        );

        // `down` : la table disparaît.
        Migration
            .down(&SchemaManager::new(&db))
            .await
            .expect("down retire la table");
        assert!(
            table_sql(&db, "vanyline_agent_choices").await.is_none(),
            "la table doit disparaître après down"
        );
    }
}

/// Tests de la migration `m20261228_000001_create_vanyline_project_contexts`
/// (`./m20261228_000001_create_vanyline_project_contexts.sdd`), dérivés de son `Must`
/// (table et unicité (`owner_id`, `project`, `slot`) créées par `up`, retirées par `down`,
/// aucune autre table touchée) et de son Scenario « montée et descente ». Harnais : sqlite en
/// mémoire (même motif que `project_subagents_migration`). Seeds en SQL brut : indépendance
/// vis-à-vis de l'entité.
#[cfg(test)]
mod project_contexts_migration {

    use sea_orm::{ConnectionTrait, DbErr, Statement, Value};
    use sea_orm_migration::{MigrationTrait, MigratorTrait, SchemaManager};

    /// La migration sous test.
    use super::m20261228_000001_create_vanyline_project_contexts::Migration;

    /// Exécute une instruction SQL brute avec paramètres `?`.
    async fn exec(db: &impl ConnectionTrait, sql: &str, values: Vec<Value>) -> Result<u64, DbErr> {
        let stmt = Statement::from_sql_and_values(db.get_database_backend(), sql, values);
        db.execute_raw(stmt).await.map(|res| res.rows_affected())
    }

    /// Valeur entière d'une requête scalaire (`COUNT(*)`).
    async fn scalar(db: &impl ConnectionTrait, sql: &str, values: Vec<Value>) -> i64 {
        let stmt = Statement::from_sql_and_values(db.get_database_backend(), sql, values);
        db.query_one_raw(stmt)
            .await
            .expect("scalar query runs")
            .expect("scalar query returns a row")
            .try_get_by_index::<i64>(0)
            .expect("scalar decodes as integer")
    }

    /// Colonnes de `PRAGMA table_info(<table>)` : `(nom, notnull, pk)` dans l'ordre `cid`.
    /// Vide si la table n'existe pas.
    async fn table_columns(db: &impl ConnectionTrait, table: &str) -> Vec<(String, i32, i32)> {
        let stmt = Statement::from_string(
            db.get_database_backend(),
            format!("PRAGMA table_info({table})"),
        );
        db.query_all_raw(stmt)
            .await
            .expect("table_info is queryable")
            .iter()
            .map(|row| {
                (
                    row.try_get_by_index::<String>(1).expect("name decodes"),
                    row.try_get_by_index::<i32>(3).expect("notnull decodes"),
                    row.try_get_by_index::<i32>(5).expect("pk decodes"),
                )
            })
            .collect()
    }

    /// SQL source d'une table (`sqlite_master`), `None` si absente.
    async fn table_sql(db: &impl ConnectionTrait, table: &str) -> Option<String> {
        let stmt = Statement::from_sql_and_values(
            db.get_database_backend(),
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = ?",
            vec![table.into()],
        );
        db.query_one_raw(stmt)
            .await
            .expect("sqlite_master is queryable")
            .map(|row| row.try_get_by_index::<String>(0).expect("sql decodes"))
    }

    /// Noms des index UNIQUE d'une table (`PRAGMA index_list`).
    async fn index_uniques(db: &impl ConnectionTrait, table: &str) -> Vec<String> {
        let stmt = Statement::from_string(
            db.get_database_backend(),
            format!("SELECT name FROM pragma_index_list('{table}') WHERE \"unique\" = 1"),
        );
        db.query_all_raw(stmt)
            .await
            .expect("index_list is queryable")
            .iter()
            .map(|row| row.try_get_by_index::<String>(0).expect("name decodes"))
            .collect()
    }

    /// Colonnes d'un index (`PRAGMA index_info`), dans l'ordre de l'index.
    async fn colonnes_index(db: &impl ConnectionTrait, index: &str) -> Vec<String> {
        let stmt = Statement::from_string(
            db.get_database_backend(),
            format!("PRAGMA index_info('{index}')"),
        );
        db.query_all_raw(stmt)
            .await
            .expect("index_info is queryable")
            .iter()
            .map(|row| row.try_get_by_index::<String>(2).expect("name decodes"))
            .collect()
    }

    /// `Must` — `up` pose `vanyline_project_contexts` : les six colonnes contractées
    /// (`id` clé primaire auto-incrémentée ; `owner_id`, `project`, `slot`, `context`,
    /// `created_at` non nuls), l'index unique (`owner_id`, `project`, `slot`) et aucune clé
    /// étrangère (aucune autre table touchée).
    #[tokio::test]
    async fn ddl_applique_sur_une_vraie_base() {
        let db = crate::db::test_support::real_db().await;
        assert_eq!(
            table_columns(&db, "vanyline_project_contexts").await,
            vec![
                ("id".to_string(), 1, 1),
                ("owner_id".to_string(), 1, 0),
                ("project".to_string(), 1, 0),
                ("slot".to_string(), 1, 0),
                ("context".to_string(), 1, 0),
                ("created_at".to_string(), 1, 0),
            ],
            "up doit poser vanyline_project_contexts tel que contracté"
        );
        let sql = table_sql(&db, "vanyline_project_contexts")
            .await
            .expect("la table est posée par la chaîne complète");
        assert!(
            sql.contains("AUTOINCREMENT"),
            "id doit être AUTOINCREMENT, got: {sql}"
        );
        let uniques = index_uniques(&db, "vanyline_project_contexts").await;
        assert_eq!(
            uniques.len(),
            1,
            "un seul index UNIQUE attendu, got: {uniques:?}"
        );
        let mut colonnes_index = colonnes_index(&db, &uniques[0]).await;
        colonnes_index.sort();
        assert_eq!(
            colonnes_index,
            vec![
                "owner_id".to_string(),
                "project".to_string(),
                "slot".to_string()
            ],
            "l'index unique porte (owner_id, project, slot)"
        );
        // Aucune clé étrangère (`Must` : aucune autre table touchée).
        let fks = scalar(
            &db,
            "SELECT COUNT(*) FROM pragma_foreign_key_list('vanyline_project_contexts')",
            vec![],
        )
        .await;
        assert_eq!(fks, 0, "aucune clé étrangère ne doit être posée");
    }

    /// Scenario: « montée et descente » — une base au niveau précédent (quatorze premiers
    /// pas, la migration testée étant la quinze), `up` puis `down` : la table existe avec son
    /// index unique (un doublon (`owner_id`, `project`, `slot`) est refusé), puis n'existe
    /// plus ; le reste est inchangé.
    #[tokio::test]
    async fn aller_retour() {
        let db = sea_orm::Database::connect("sqlite::memory:")
            .await
            .expect("in-memory sqlite connects");
        miryad_core::migration::Migrator::up(&db, None)
            .await
            .expect("miryad-core migrations apply first");
        // Version précédente : les quatorze premiers pas de la chaîne app.
        crate::migration::Migrator::up(&db, Some(14))
            .await
            .expect("app migrations apply cleanly up to the previous version");

        // Des données à la version précédente : un utilisateur miryad-core.
        miryad_core::users::resolve_user(&db, "alice", None)
            .await
            .expect("user seeds");

        // `up` : la table apparaît (la migration seule, hors chaîne complète).
        Migration
            .up(&SchemaManager::new(&db))
            .await
            .expect("up applique la migration");
        assert_eq!(
            table_columns(&db, "vanyline_project_contexts").await.len(),
            6,
            "six colonnes attendues après up"
        );

        // L'index unique refuse un doublon (`Must` — au plus une ligne par
        // (owner_id, project, slot)) : les clés voisines passent, le doublon est refusé.
        exec(
            &db,
            "INSERT INTO vanyline_project_contexts (owner_id, project, slot, context) \
             VALUES (1, 'p', 'project', 'forge')",
            vec![],
        )
        .await
        .expect("première ligne (owner 1, projet p, slot project)");
        exec(
            &db,
            "INSERT INTO vanyline_project_contexts (owner_id, project, slot, context) \
             VALUES (1, 'p', 'sandbox', 'forge')",
            vec![],
        )
        .await
        .expect("autre slot pour le même couple");
        exec(
            &db,
            "INSERT INTO vanyline_project_contexts (owner_id, project, slot, context) \
             VALUES (1, 'q', 'project', 'forge')",
            vec![],
        )
        .await
        .expect("autre projet pour le même slot");
        exec(
            &db,
            "INSERT INTO vanyline_project_contexts (owner_id, project, slot, context) \
             VALUES (2, 'p', 'project', 'forge')",
            vec![],
        )
        .await
        .expect("l'unicité est par propriétaire");
        let refus = exec(
            &db,
            "INSERT INTO vanyline_project_contexts (owner_id, project, slot, context) \
             VALUES (1, 'p', 'project', 'autre')",
            vec![],
        )
        .await
        .expect_err("le doublon (owner_id, project, slot) doit être refusé par l'index unique");
        assert!(
            refus.to_string().contains("UNIQUE"),
            "le refus doit venir de l'index unique, got: {refus}"
        );

        // `down` : la table disparaît, seule.
        Migration
            .down(&SchemaManager::new(&db))
            .await
            .expect("down retire la table");
        assert!(
            table_sql(&db, "vanyline_project_contexts").await.is_none(),
            "la table doit disparaître après down"
        );

        // Le reste est inchangé : l'utilisateur semé avant la migration survit.
        let alice = scalar(
            &db,
            "SELECT COUNT(*) FROM miryad_users WHERE subject = 'alice'",
            vec![],
        )
        .await;
        assert_eq!(alice, 1, "alice doit survivre au down");
    }
}

/// Tests de la migration `m20261228_000002_create_vanyline_project_subagents`
/// (`./m20261228_000002_create_vanyline_project_subagents.sdd`), dérivés de son `Must`
/// (colonnes contractées, index unique (`owner_id`, `project`), aucune autre table touchée)
/// et de son Scenario (`aller-retour`). Harnais : sqlite en mémoire (même motif que
/// `agent_choices_migration`). Seeds en SQL brut : indépendance vis-à-vis de l'entité.
#[cfg(test)]
mod project_subagents_migration {

    use sea_orm::{ConnectionTrait, DbErr, Statement, Value};
    use sea_orm_migration::{MigrationTrait, MigratorTrait, SchemaManager};

    /// La migration sous test.
    use super::m20261228_000002_create_vanyline_project_subagents::Migration;

    /// Exécute une instruction SQL brute avec paramètres `?`.
    async fn exec(db: &impl ConnectionTrait, sql: &str, values: Vec<Value>) -> Result<u64, DbErr> {
        let stmt = Statement::from_sql_and_values(db.get_database_backend(), sql, values);
        db.execute_raw(stmt).await.map(|res| res.rows_affected())
    }

    /// Valeur entière d'une requête scalaire (`COUNT(*)`).
    async fn scalar(db: &impl ConnectionTrait, sql: &str, values: Vec<Value>) -> i64 {
        let stmt = Statement::from_sql_and_values(db.get_database_backend(), sql, values);
        db.query_one_raw(stmt)
            .await
            .expect("scalar query runs")
            .expect("scalar query returns a row")
            .try_get_by_index::<i64>(0)
            .expect("scalar decodes as integer")
    }

    /// Colonnes de `PRAGMA table_info(<table>)` : `(nom, notnull, pk)` dans l'ordre `cid`.
    /// Vide si la table n'existe pas.
    async fn table_columns(db: &impl ConnectionTrait, table: &str) -> Vec<(String, i32, i32)> {
        let stmt = Statement::from_string(
            db.get_database_backend(),
            format!("PRAGMA table_info({table})"),
        );
        db.query_all_raw(stmt)
            .await
            .expect("table_info is queryable")
            .iter()
            .map(|row| {
                (
                    row.try_get_by_index::<String>(1).expect("name decodes"),
                    row.try_get_by_index::<i32>(3).expect("notnull decodes"),
                    row.try_get_by_index::<i32>(5).expect("pk decodes"),
                )
            })
            .collect()
    }

    /// SQL source d'une table (`sqlite_master`), `None` si absente.
    async fn table_sql(db: &impl ConnectionTrait, table: &str) -> Option<String> {
        let stmt = Statement::from_sql_and_values(
            db.get_database_backend(),
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = ?",
            vec![table.into()],
        );
        db.query_one_raw(stmt)
            .await
            .expect("sqlite_master is queryable")
            .map(|row| row.try_get_by_index::<String>(0).expect("sql decodes"))
    }

    /// Noms des index UNIQUE d'une table (`PRAGMA index_list`).
    async fn index_uniques(db: &impl ConnectionTrait, table: &str) -> Vec<String> {
        let stmt = Statement::from_string(
            db.get_database_backend(),
            format!("SELECT name FROM pragma_index_list('{table}') WHERE \"unique\" = 1"),
        );
        db.query_all_raw(stmt)
            .await
            .expect("index_list is queryable")
            .iter()
            .map(|row| row.try_get_by_index::<String>(0).expect("name decodes"))
            .collect()
    }

    /// Colonnes d'un index (`PRAGMA index_info`), dans l'ordre de l'index.
    async fn colonnes_index(db: &impl ConnectionTrait, index: &str) -> Vec<String> {
        let stmt = Statement::from_string(
            db.get_database_backend(),
            format!("PRAGMA index_info('{index}')"),
        );
        db.query_all_raw(stmt)
            .await
            .expect("index_info is queryable")
            .iter()
            .map(|row| row.try_get_by_index::<String>(2).expect("name decodes"))
            .collect()
    }

    /// `Must` — `up` pose `vanyline_project_subagents` : les cinq colonnes contractées
    /// (`id` clé primaire auto-incrémentée ; `owner_id`, `project`, `agents`, `created_at`
    /// non nuls), l'index unique (`owner_id`, `project`) et aucune clé étrangère (aucune
    /// autre table touchée).
    #[tokio::test]
    async fn ddl_applique_sur_une_vraie_base() {
        let db = crate::db::test_support::real_db().await;
        assert_eq!(
            table_columns(&db, "vanyline_project_subagents").await,
            vec![
                ("id".to_string(), 1, 1),
                ("owner_id".to_string(), 1, 0),
                ("project".to_string(), 1, 0),
                ("agents".to_string(), 1, 0),
                ("created_at".to_string(), 1, 0),
            ],
            "up doit poser vanyline_project_subagents tel que contracté"
        );
        let sql = table_sql(&db, "vanyline_project_subagents")
            .await
            .expect("la table est posée par la chaîne complète");
        assert!(
            sql.contains("AUTOINCREMENT"),
            "id doit être AUTOINCREMENT, got: {sql}"
        );
        let uniques = index_uniques(&db, "vanyline_project_subagents").await;
        assert_eq!(
            uniques.len(),
            1,
            "un seul index UNIQUE attendu, got: {uniques:?}"
        );
        let mut colonnes_index = colonnes_index(&db, &uniques[0]).await;
        colonnes_index.sort();
        assert_eq!(
            colonnes_index,
            vec!["owner_id".to_string(), "project".to_string()],
            "l'index unique porte (owner_id, project)"
        );
        // Aucune clé étrangère (`Must` : aucune autre table touchée).
        let fks = scalar(
            &db,
            "SELECT COUNT(*) FROM pragma_foreign_key_list('vanyline_project_subagents')",
            vec![],
        )
        .await;
        assert_eq!(fks, 0, "aucune clé étrangère ne doit être posée");
    }

    /// Scenario: `aller-retour` — une base au niveau précédent (quinze premiers pas, la
    /// migration testée étant la seize), `up` puis `down` : la table existe avec son
    /// index unique (un doublon (`owner_id`, `project`) est refusé), puis n'existe plus ;
    /// les données semées avant la migration sont intactes.
    #[tokio::test]
    async fn aller_retour() {
        let db = sea_orm::Database::connect("sqlite::memory:")
            .await
            .expect("in-memory sqlite connects");
        miryad_core::migration::Migrator::up(&db, None)
            .await
            .expect("miryad-core migrations apply first");
        // Version précédente : les quinze premiers pas de la chaîne app.
        crate::migration::Migrator::up(&db, Some(15))
            .await
            .expect("app migrations apply cleanly up to the previous version");

        // Des données à la version précédente : un utilisateur miryad-core.
        miryad_core::users::resolve_user(&db, "alice", None)
            .await
            .expect("user seeds");

        // `up` : la table apparaît (la migration seule, hors chaîne complète).
        Migration
            .up(&SchemaManager::new(&db))
            .await
            .expect("up applique la migration");
        assert_eq!(
            table_columns(&db, "vanyline_project_subagents").await.len(),
            5,
            "cinq colonnes attendues après up"
        );

        // L'index unique refuse un doublon (`Must` — au plus une ligne par
        // (owner_id, project)) : deux lignes distinctes passent, le doublon est refusé.
        exec(
            &db,
            "INSERT INTO vanyline_project_subagents (owner_id, project, agents) \
             VALUES (1, 'p', '[]')",
            vec![],
        )
        .await
        .expect("première ligne (owner 1, projet p)");
        exec(
            &db,
            "INSERT INTO vanyline_project_subagents (owner_id, project, agents) \
             VALUES (1, 'q', '[]')",
            vec![],
        )
        .await
        .expect("autre projet pour le même propriétaire");
        let refus = exec(
            &db,
            "INSERT INTO vanyline_project_subagents (owner_id, project, agents) \
             VALUES (1, 'p', '[]')",
            vec![],
        )
        .await
        .expect_err("le doublon (owner_id, project) doit être refusé par l'index unique");
        assert!(
            refus.to_string().contains("UNIQUE"),
            "le refus doit venir de l'index unique, got: {refus}"
        );

        // `down` : la table disparaît, seule.
        Migration
            .down(&SchemaManager::new(&db))
            .await
            .expect("down retire la table");
        assert!(
            table_sql(&db, "vanyline_project_subagents").await.is_none(),
            "la table doit disparaître après down"
        );

        // Le reste est inchangé : l'utilisateur semé avant la migration survit.
        let alice = scalar(
            &db,
            "SELECT COUNT(*) FROM miryad_users WHERE subject = 'alice'",
            vec![],
        )
        .await;
        assert_eq!(alice, 1, "alice doit survivre au down");
    }
}

/// Tests de la migration `m20261229_000002_create_vanyline_project_groups`
/// (`../db/entities/project_groups.sdd`), dérivés de son `Must` (table `vanyline_project_groups`
/// et son unicité (`owner_id`, `name`) créées par `up`, retirées par `down`, aucune autre
/// table touchée) et de son Scenario « montée et descente ». Harnais : sqlite en mémoire
/// (même motif que `project_subagents_migration`). Seeds en SQL brut : indépendance
/// vis-à-vis de l'entité.
#[cfg(test)]
mod project_groups_migration {

    use sea_orm::{ConnectionTrait, DbErr, Statement, Value};
    use sea_orm_migration::{MigrationTrait, MigratorTrait, SchemaManager};

    /// La migration sous test.
    use super::m20261229_000002_create_vanyline_project_groups::Migration;

    /// Exécute une instruction SQL brute avec paramètres `?`.
    async fn exec(db: &impl ConnectionTrait, sql: &str, values: Vec<Value>) -> Result<u64, DbErr> {
        let stmt = Statement::from_sql_and_values(db.get_database_backend(), sql, values);
        db.execute_raw(stmt).await.map(|res| res.rows_affected())
    }

    /// Valeur entière d'une requête scalaire (`COUNT(*)`).
    async fn scalar(db: &impl ConnectionTrait, sql: &str, values: Vec<Value>) -> i64 {
        let stmt = Statement::from_sql_and_values(db.get_database_backend(), sql, values);
        db.query_one_raw(stmt)
            .await
            .expect("scalar query runs")
            .expect("scalar query returns a row")
            .try_get_by_index::<i64>(0)
            .expect("scalar decodes as integer")
    }

    /// Colonnes de `PRAGMA table_info(<table>)` : `(nom, notnull, pk)` dans l'ordre `cid`.
    /// Vide si la table n'existe pas.
    async fn table_columns(db: &impl ConnectionTrait, table: &str) -> Vec<(String, i32, i32)> {
        let stmt = Statement::from_string(
            db.get_database_backend(),
            format!("PRAGMA table_info({table})"),
        );
        db.query_all_raw(stmt)
            .await
            .expect("table_info is queryable")
            .iter()
            .map(|row| {
                (
                    row.try_get_by_index::<String>(1).expect("name decodes"),
                    row.try_get_by_index::<i32>(3).expect("notnull decodes"),
                    row.try_get_by_index::<i32>(5).expect("pk decodes"),
                )
            })
            .collect()
    }

    /// SQL source d'une table (`sqlite_master`), `None` si absente.
    async fn table_sql(db: &impl ConnectionTrait, table: &str) -> Option<String> {
        let stmt = Statement::from_sql_and_values(
            db.get_database_backend(),
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = ?",
            vec![table.into()],
        );
        db.query_one_raw(stmt)
            .await
            .expect("sqlite_master is queryable")
            .map(|row| row.try_get_by_index::<String>(0).expect("sql decodes"))
    }

    /// Noms des index UNIQUE d'une table (`PRAGMA index_list`).
    async fn index_uniques(db: &impl ConnectionTrait, table: &str) -> Vec<String> {
        let stmt = Statement::from_string(
            db.get_database_backend(),
            format!("SELECT name FROM pragma_index_list('{table}') WHERE \"unique\" = 1"),
        );
        db.query_all_raw(stmt)
            .await
            .expect("index_list is queryable")
            .iter()
            .map(|row| row.try_get_by_index::<String>(0).expect("name decodes"))
            .collect()
    }

    /// Colonnes d'un index (`PRAGMA index_info`), dans l'ordre de l'index.
    async fn colonnes_index(db: &impl ConnectionTrait, index: &str) -> Vec<String> {
        let stmt = Statement::from_string(
            db.get_database_backend(),
            format!("PRAGMA index_info('{index}')"),
        );
        db.query_all_raw(stmt)
            .await
            .expect("index_info is queryable")
            .iter()
            .map(|row| row.try_get_by_index::<String>(2).expect("name decodes"))
            .collect()
    }

    /// `Must` — `up` pose `vanyline_project_groups` : les cinq colonnes contractées
    /// (`id` clé primaire auto-incrémentée ; `owner_id`, `name`, `projects`, `created_at`
    /// non nulles), l'index unique (`owner_id`, `name`) et aucune clé étrangère (aucune
    /// autre table touchée).
    #[tokio::test]
    async fn ddl_applique_sur_une_vraie_base() {
        let db = crate::db::test_support::real_db().await;
        assert_eq!(
            table_columns(&db, "vanyline_project_groups").await,
            vec![
                ("id".to_string(), 1, 1),
                ("owner_id".to_string(), 1, 0),
                ("name".to_string(), 1, 0),
                ("projects".to_string(), 1, 0),
                ("created_at".to_string(), 1, 0),
            ],
            "up doit poser vanyline_project_groups tel que contracté"
        );
        let sql = table_sql(&db, "vanyline_project_groups")
            .await
            .expect("la table est posée par la chaîne complète");
        assert!(
            sql.contains("AUTOINCREMENT"),
            "id doit être AUTOINCREMENT, got: {sql}"
        );
        let uniques = index_uniques(&db, "vanyline_project_groups").await;
        assert_eq!(
            uniques.len(),
            1,
            "un seul index UNIQUE attendu, got: {uniques:?}"
        );
        let mut colonnes_index = colonnes_index(&db, &uniques[0]).await;
        colonnes_index.sort();
        assert_eq!(
            colonnes_index,
            vec!["name".to_string(), "owner_id".to_string()],
            "l'index unique porte (owner_id, name)"
        );
        // Aucune clé étrangère (`Must` : aucune autre table touchée).
        let fks = scalar(
            &db,
            "SELECT COUNT(*) FROM pragma_foreign_key_list('vanyline_project_groups')",
            vec![],
        )
        .await;
        assert_eq!(fks, 0, "aucune clé étrangère ne doit être posée");
    }

    /// Scenario: « montée et descente » — une base au niveau précédent (dix-sept premiers
    /// pas, la migration testée étant la dix-huit), `up` puis `down` : la table existe avec
    /// son index unique (un doublon (`owner_id`, `name`) est refusé), puis n'existe plus ;
    /// le reste est inchangé.
    #[tokio::test]
    async fn aller_retour() {
        let db = sea_orm::Database::connect("sqlite::memory:")
            .await
            .expect("in-memory sqlite connects");
        miryad_core::migration::Migrator::up(&db, None)
            .await
            .expect("miryad-core migrations apply first");
        // Version précédente : les dix-sept premiers pas de la chaîne app.
        crate::migration::Migrator::up(&db, Some(17))
            .await
            .expect("app migrations apply cleanly up to the previous version");

        // Des données à la version précédente : un utilisateur miryad-core.
        miryad_core::users::resolve_user(&db, "alice", None)
            .await
            .expect("user seeds");

        // `up` : la table apparaît (la migration seule, hors chaîne complète).
        Migration
            .up(&SchemaManager::new(&db))
            .await
            .expect("up applique la migration");
        assert_eq!(
            table_columns(&db, "vanyline_project_groups").await.len(),
            5,
            "cinq colonnes attendues après up"
        );

        // L'index unique refuse un doublon (`Must` — au plus une ligne par
        // (owner_id, name)) : deux lignes distinctes passent, le doublon est refusé.
        exec(
            &db,
            "INSERT INTO vanyline_project_groups (owner_id, name, projects) \
             VALUES (1, 'maison', '[]')",
            vec![],
        )
        .await
        .expect("première ligne (owner 1, « maison »)");
        exec(
            &db,
            "INSERT INTO vanyline_project_groups (owner_id, name, projects) \
             VALUES (1, 'travail', '[]')",
            vec![],
        )
        .await
        .expect("autre nom pour le même propriétaire");
        exec(
            &db,
            "INSERT INTO vanyline_project_groups (owner_id, name, projects) \
             VALUES (2, 'maison', '[]')",
            vec![],
        )
        .await
        .expect("l'unicité est par propriétaire");
        let refus = exec(
            &db,
            "INSERT INTO vanyline_project_groups (owner_id, name, projects) \
             VALUES (1, 'maison', '[]')",
            vec![],
        )
        .await
        .expect_err("le doublon (owner_id, name) doit être refusé par l'index unique");
        assert!(
            refus.to_string().contains("UNIQUE"),
            "le refus doit venir de l'index unique, got: {refus}"
        );

        // `down` : la table disparaît, seule.
        Migration
            .down(&SchemaManager::new(&db))
            .await
            .expect("down retire la table");
        assert!(
            table_sql(&db, "vanyline_project_groups").await.is_none(),
            "la table doit disparaître après down"
        );

        // Le reste est inchangé : l'utilisateur semé avant la migration survit.
        let alice = scalar(
            &db,
            "SELECT COUNT(*) FROM miryad_users WHERE subject = 'alice'",
            vec![],
        )
        .await;
        assert_eq!(alice, 1, "alice doit survivre au down");
    }
}

/// Tests de la migration ACP (`../api/acp_agents.sdd`) sur une vraie base SQLite.
#[cfg(test)]
mod acp_migration_tests {
    use sea_orm_migration::{MigratorTrait, SchemaManager};

    /// Les deux tables ACP sont posées par la chaîne complète et leur `down` les retire.
    #[tokio::test]
    async fn acp_tables_sont_creees_puis_retirees_par_down() {
        let db = crate::db::test_support::real_db().await;
        let manager = SchemaManager::new(&db);
        assert!(
            manager
                .has_table("vanyline_acp_agents")
                .await
                .expect("existence de vanyline_acp_agents vérifiable"),
            "la migration ACP doit créer vanyline_acp_agents"
        );
        assert!(
            manager
                .has_table("vanyline_acp_sessions")
                .await
                .expect("existence de vanyline_acp_sessions vérifiable"),
            "la migration ACP doit créer vanyline_acp_sessions"
        );

        crate::migration::Migrator::down(&db, Some(1))
            .await
            .expect("down de la migration ACP");
        assert!(
            !manager
                .has_table("vanyline_acp_sessions")
                .await
                .expect("existence de vanyline_acp_sessions vérifiable"),
            "down doit retirer vanyline_acp_sessions"
        );
        assert!(
            !manager
                .has_table("vanyline_acp_agents")
                .await
                .expect("existence de vanyline_acp_agents vérifiable"),
            "down doit retirer vanyline_acp_agents"
        );
    }
}

/// Schéma et unicité de la migration ACP, vérifiés en SQL brut.
#[cfg(test)]
mod acp_schema_tests {
    use sea_orm::{ConnectionTrait, Statement};
    use sea_orm_migration::SchemaManager;

    async fn colonnes(db: &impl ConnectionTrait, table: &str) -> Vec<String> {
        let statement = Statement::from_string(
            db.get_database_backend(),
            format!("PRAGMA table_info({table})"),
        );
        db.query_all_raw(statement)
            .await
            .expect("table_info lisible")
            .iter()
            .map(|row| row.try_get_by_index::<String>(1).expect("nom de colonne"))
            .collect()
    }

    async fn id_agent(db: &impl ConnectionTrait, subject: &str) -> i32 {
        let statement = Statement::from_sql_and_values(
            db.get_database_backend(),
            "SELECT id FROM vanyline_acp_agents WHERE subject = ? AND name = 'claude'",
            [subject.into()],
        );
        db.query_one_raw(statement)
            .await
            .expect("id lisible")
            .expect("déclaration présente")
            .try_get_by_index::<i32>(0)
            .expect("id entier")
    }

    /// `Must` : les colonnes contractées, l'unicité `(subject, name)` et la clé
    /// `session_id` sont posées par la migration.
    #[tokio::test]
    async fn schema_acp_complet_et_unicite_par_sujet() {
        let db = crate::db::test_support::real_db().await;
        assert!(
            SchemaManager::new(&db)
                .has_table("vanyline_acp_agents")
                .await
                .expect("table agents")
        );
        assert_eq!(
            colonnes(&db, "vanyline_acp_agents").await,
            vec![
                "id",
                "subject",
                "name",
                "command",
                "args",
                "env",
                "native_tools"
            ]
        );
        assert_eq!(
            colonnes(&db, "vanyline_acp_sessions").await,
            vec!["session_id", "subject", "agent_id", "sandbox", "context"]
        );

        let insertion = |subject: &str| {
            Statement::from_sql_and_values(
                db.get_database_backend(),
                "INSERT INTO vanyline_acp_agents \
                 (subject, name, command, args, env, native_tools) \
                 VALUES (?, 'claude', 'claude-agent-acp', '[]', '{}', 1)",
                [subject.into()],
            )
        };
        db.execute_raw(insertion("sujet-a"))
            .await
            .expect("première déclaration");
        let doublon = db.execute_raw(insertion("sujet-a")).await;
        assert!(
            doublon
                .expect_err("le doublon doit être refusé")
                .to_string()
                .contains("UNIQUE"),
            "l'unicité doit être portée par la base"
        );
        db.execute_raw(insertion("sujet-b"))
            .await
            .expect("le même nom est permis pour un autre sujet");

        let agent_id = id_agent(&db, "sujet-a").await;
        let session = Statement::from_sql_and_values(
            db.get_database_backend(),
            "INSERT INTO vanyline_acp_sessions \
             (session_id, subject, agent_id, sandbox, context) VALUES (?, ?, ?, ?, ?)",
            vec![
                "session-1".into(),
                "sujet-a".into(),
                agent_id.into(),
                "sandbox-1".into(),
                "context-1".into(),
            ],
        );
        db.execute_raw(session)
            .await
            .expect("session externe retenue");
        let doublon_session = Statement::from_sql_and_values(
            db.get_database_backend(),
            "INSERT INTO vanyline_acp_sessions \
             (session_id, subject, agent_id, sandbox, context) VALUES (?, ?, ?, ?, ?)",
            vec![
                "session-1".into(),
                "sujet-a".into(),
                agent_id.into(),
                "autre".into(),
                "autre".into(),
            ],
        );
        assert!(
            db.execute_raw(doublon_session)
                .await
                .expect_err("la clé session_id doit être unique")
                .to_string()
                .contains("UNIQUE")
        );
    }
}
