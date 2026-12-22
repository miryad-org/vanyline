//! Migration destructive (`dsd/app/workflows.md#DEC-5`, 2026-12-22) : reprend les lignes de
//! `vanyline_workflow_schedules` dans `miryad_workflow_triggers` (liaison `schedule` de
//! miryad-core), puis supprime l'ancienne table. Contrat :
//! `./m20261222_000001_migrate_schedules_to_triggers.sdd`.
use sea_orm::sea_query::{Expr, ExprTrait, Func, Order, Query, TableName, TableRef};
use sea_orm::{ConnectionTrait, DatabaseBackend, DbErr, Statement, StatementBuilder, Value};
use sea_orm_migration::prelude::*;

/// Ancienne table des planifications, supprimée en fin de `up` (`Must`).
#[derive(DeriveIden)]
enum Schedule {
    #[sea_orm(iden = "vanyline_workflow_schedules")]
    Table,
}

/// Secondes par heure — `interval_secs` d'une ligne `every_hours` vaut `every_hours × 3600`
/// (`Must`).
const SECONDS_PER_HOUR: i64 = 3_600;

/// Secondes par journée — l'heure fixe d'une ligne `daily_at` n'est plus exprimable dans une
/// liaison : elle devient un intervalle de 86400 s (`Must`, `dsd/app/workflows.md#DEC-5`).
const SECONDS_PER_DAY: i64 = 86_400;

/// Reprise des planifications vers les liaisons de données de miryad-core, puis suppression
/// de `vanyline_workflow_schedules`.
#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    /// Transaction forcée (`Must`) : la reprise des lignes et la suppression de la table
    /// sont atomiques sur tous les backends — sans ce hook, SQLite (contrairement à
    /// Postgres) n'entoure pas la migration de transaction et un échec en cours de route
    /// laisserait des liaisons posées sans la table source détruite.
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }

    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // Table source déjà supprimée (rejeu de la migration : son `down` est un no-op qui
        // ne restaure pas la table — Scenario « migration réversible » de
        // `../../feeds/entity.sdd`) : rien à reprendre, rien à supprimer — la migration
        // réussit sans toucher à la base. Le nom est celui de l'iden `Schedule::Table`
        // (`has_table` prend une chaîne, pas un `Iden`).
        if !manager.has_table("vanyline_workflow_schedules").await? {
            return Ok(());
        }
        let db = manager.get_connection();
        let backend = db.get_database_backend();
        // Une ligne par planification, avec le nom complet de la définition du rattachement
        // (`vanyline_project_workflows.definition_id` → `miryad_workflow_definitions.name`).
        // Les `LEFT JOIN` laissent `NULL` sur une ligne dont le rattachement ou la définition
        // n'existe plus : elle est ignorée et journalisée (`Must`).
        for row in db.query_all_raw(requete_reprise(backend)).await? {
            let schedule_id: i32 = row.try_get_by_index(0)?;
            let owner_id: i32 = row.try_get_by_index(1)?;
            let project_workflow_id: i32 = row.try_get_by_index(2)?;
            let sandbox_name: Option<String> = row.try_get_by_index_nullable(3)?;
            let every_hours: Option<i32> = row.try_get_by_index_nullable(4)?;
            let daily_at: Option<String> = row.try_get_by_index_nullable(5)?;
            let enabled: bool = row.try_get_by_index(6)?;
            let workflow_name: Option<String> = row.try_get_by_index_nullable(7)?;

            // Ligne orpheline : le rattachement ou la définition n'existe plus. Ignorée,
            // journalisée avec l'identifiant de la ligne seul (`Must`).
            let Some(workflow_name) = workflow_name else {
                tracing::warn!(
                    schedule_id,
                    "planification orpheline ignorée (rattachement ou définition introuvable)"
                );
                continue;
            };

            // Nom de la liaison : `wf-<project_workflow_id>`, unique par propriétaire
            // (contrainte `uq_miryad_workflow_triggers_owner_name` de miryad-core).
            let name = format!("wf-{project_workflow_id}");
            // Idempotence (rejeu après un échec partiel) : une ligne dont le nom entrerait
            // en collision avec une liaison existante du même propriétaire est ignorée,
            // journalisée comme une orpheline (`Must`).
            let dejaprise: i64 = {
                let count = requete_dejatprise(backend, owner_id, &name);
                match db.query_one_raw(count).await? {
                    Some(row) => row.try_get_by_index::<i64>(0)?,
                    None => 0,
                }
            };
            if dejaprise > 0 {
                tracing::warn!(
                    schedule_id,
                    "planification ignorée (une liaison porte déjà ce nom)"
                );
                continue;
            }

            // `interval_secs` : `every_hours × 3600`, ou 86400 pour une ligne `daily_at`
            // (`Must`). `checked_mul` : le harnais interdit les effets arithmétiques non
            // maîtrisés — le dépassement est impossible avec le contrat de l'entité
            // (`every_hours` entre 1 et 168) mais reste traité défensivement.
            let interval_secs = if let Some(hours) = every_hours {
                if let Some(secs) = i64::from(hours).checked_mul(SECONDS_PER_HOUR) {
                    secs
                } else {
                    tracing::warn!(
                        schedule_id,
                        "planification ignorée (rythme horaire hors bornes)"
                    );
                    continue;
                }
            } else if daily_at.is_some() {
                SECONDS_PER_DAY
            } else {
                // Ni `every_hours` ni `daily_at` : hors contrat de l'entité
                // (`../db/entities/workflow_schedules.sdd`), aucun rythme exprimable.
                // Ignorée et journalisée — `Must not` : perdre une planification active
                // sans la tracer.
                tracing::warn!(
                    schedule_id,
                    "planification ignorée (ni rythme horaire ni heure fixe)"
                );
                continue;
            };

            // `vars` : la sandbox portée par la planification voyage dans `vars`
            // (`dsd/app/workflows.md#DEC-5`) ; `{}` quand aucune n'est posée.
            let vars = match sandbox_name {
                Some(sandbox) => serde_json::json!({ "sandbox": sandbox }),
                None => serde_json::json!({}),
            };

            // `source_kind = 'schedule'`, même `owner_id`, `enabled` repris, horodatages à
            // l'instant de la migration (`Must`).
            let insert = requete_liaison(
                backend,
                owner_id,
                &name,
                enabled,
                interval_secs,
                &workflow_name,
                &vars,
            )?;
            db.execute_raw(insert).await?;
        }

        // Suppression de l'ancienne table (`Must`) — dans la même transaction que la reprise
        // ci-dessus (`use_transaction`). `last_run_id`, `last_error`, `last_due_ms` et
        // `revision` sont perdus avec elle : la crate porte l'état de remise.
        manager
            .drop_table(Table::drop().table(Schedule::Table).to_owned())
            .await
    }

    /// No-op qui réussit (`Must`, Scenario « retour arrière sans effet », décision du
    /// développeur 2026-12-22) : les données de planification sont perdues avec la table
    /// supprimée par `up` (`dsd/app/workflows.md#DEC-5`) — la table d'origine n'est pas
    /// recréée, aucune liaison n'est supprimée. Un `warn` trace la perte ; le retour
    /// arrière des migrations précédentes (feeds, …) n'est PAS bloqué : un
    /// `Migrator::down` de plusieurs pas traverse ce `down`.
    async fn down(&self, _manager: &SchemaManager) -> Result<(), DbErr> {
        tracing::warn!("données de planification non restaurées");
        Ok(())
    }
}

/// Rend un builder sea-query en `Statement` pour le backend donné : placeholders et
/// dialecte sont ceux du backend (`Must` PORTABLE — aucun placeholder littéral dans la
/// migration).
fn statement(backend: DatabaseBackend, query: &impl StatementBuilder) -> Statement {
    StatementBuilder::build(query, &backend)
}

/// Lecture de reprise (`Must`) : une ligne par planification, avec le nom complet de la
/// définition du rattachement. Les `LEFT JOIN` laissent `NULL` sur une ligne dont le
/// rattachement ou la définition n'existe plus (orpheline, ignorée par `up`).
/// Portabilité (`Must` PORTABLE) : la requête est rendue pour le backend de la connexion.
fn requete_reprise(backend: DatabaseBackend) -> Statement {
    let mut query = Query::select();
    query
        .expr(Expr::col(("s", "id")))
        .expr(Expr::col(("s", "owner_id")))
        .expr(Expr::col(("s", "project_workflow_id")))
        .expr(Expr::col(("s", "sandbox_name")))
        .expr(Expr::col(("s", "every_hours")))
        .expr(Expr::col(("s", "daily_at")))
        .expr(Expr::col(("s", "enabled")))
        .expr(Expr::col(("d", "name")))
        .from(TableRef::Table(TableName::from("vanyline_workflow_schedules"), None).alias("s"))
        .left_join(
            TableRef::Table(TableName::from("vanyline_project_workflows"), None).alias("w"),
            Expr::col(("w", "id")).eq(Expr::col(("s", "project_workflow_id"))),
        )
        .left_join(
            TableRef::Table(TableName::from("miryad_workflow_definitions"), None).alias("d"),
            Expr::col(("d", "id")).eq(Expr::col(("w", "definition_id"))),
        )
        .order_by(("s", "id"), Order::Asc);
    statement(backend, &query)
}

/// Comptage des liaisons du même propriétaire portant déjà le nom (`Must` — idempotence
/// si la migration est rejouée après un échec partiel). Le comptage porte sur la colonne
/// `id` (clé primaire, jamais NULL) — équivalent à `COUNT(*)` pour ce contrôle.
fn requete_dejatprise(backend: DatabaseBackend, owner_id: i32, name: &str) -> Statement {
    let mut query = Query::select();
    query
        .expr(Func::count(Expr::col(("miryad_workflow_triggers", "id"))))
        .from("miryad_workflow_triggers")
        .and_where(Expr::column("owner_id").eq(Value::Int(Some(owner_id))))
        .and_where(Expr::column("name").eq(Value::String(Some(name.to_owned()))));
    statement(backend, &query)
}

/// Insertion d'une liaison migrée (`Must` : `source_kind = 'schedule'`, même `owner_id`,
/// `enabled` repris, horodatages à l'instant de la migration).
fn requete_liaison(
    backend: DatabaseBackend,
    owner_id: i32,
    name: &str,
    enabled: bool,
    interval_secs: i64,
    workflow_name: &str,
    vars: &serde_json::Value,
) -> Result<Statement, DbErr> {
    let mut insert = Query::insert();
    insert.into_table("miryad_workflow_triggers");
    insert.columns([
        "owner_id",
        "name",
        "enabled",
        "source_kind",
        "interval_secs",
        "workflow_name",
        "vars",
        "created_at",
        "updated_at",
    ]);
    insert
        .values([
            Expr::value(Value::Int(Some(owner_id))),
            Expr::value(Value::String(Some(name.to_owned()))),
            Expr::value(Value::Bool(Some(enabled))),
            Expr::value(Value::String(Some("schedule".to_owned()))),
            Expr::value(Value::BigInt(Some(interval_secs))),
            Expr::value(Value::String(Some(workflow_name.to_owned()))),
            Expr::value(Value::Json(Some(Box::new(vars.clone())))),
            Expr::current_timestamp(),
            Expr::current_timestamp(),
        ])
        .map_err(|err| {
            DbErr::Custom(format!(
                "colonnes et valeurs de la liaison en nombre incohérent : {err}"
            ))
        })?;
    Ok(statement(backend, &insert))
}

/// Tests des écarts E3/E4 du retour de validation (lot 49) : le Scenario « table source
/// absente » et la portabilité des requêtes (`Must` PORTABLE SQLite et PostgreSQL). Ils
/// vivent ici — dans le fichier que la spec possède — et non dans `mod.rs`, hors de son
/// périmètre.
#[cfg(test)]
mod tests {
    use sea_orm::sea_query::{Expr, ExprTrait, Query};
    use sea_orm::{ConnectionTrait, Database, DatabaseBackend, Statement};
    use sea_orm_migration::{MigrationTrait, MigratorTrait, SchemaManager};

    use super::{Migration, requete_dejatprise, requete_liaison, requete_reprise, statement};

    /// Base neuve : migrations miryad-core uniquement — `miryad_workflow_triggers` y est
    /// posée, `vanyline_workflow_schedules` (la table source de la migration) n'existe
    /// pas. C'est l'état qu'une base neuve trouve, comme un rejeu après un `down` qui ne
    /// restaure rien.
    async fn base_neuve() -> sea_orm::DatabaseConnection {
        let db = Database::connect("sqlite::memory:")
            .await
            .expect("la sqlite en mémoire se connecte");
        miryad_core::migration::Migrator::up(&db, None)
            .await
            .expect("les migrations miryad-core s'appliquent");
        db
    }

    /// Nombre total de liaisons de `miryad_workflow_triggers`.
    async fn nb_liaisons(db: &impl ConnectionTrait) -> i64 {
        let stmt = Statement::from_sql_and_values(
            db.get_database_backend(),
            "SELECT COUNT(*) FROM miryad_workflow_triggers",
            [],
        );
        db.query_one_raw(stmt)
            .await
            .expect("le comptage s'exécute")
            .expect("le comptage rend une ligne")
            .try_get_by_index::<i64>(0)
            .expect("le comptage se décode")
    }

    /// Placeholder de la position 1-based `rang` pour le backend : `?` pour SQLite,
    /// `$rang` pour PostgreSQL — le placeholder vient du `DatabaseBackend` de la
    /// connexion, jamais écrit en dur (`Must` PORTABLE, étendu aux sondes de test par le
    /// lot 51 ; les sondes catalogue `sqlite_master` / `information_schema` sont propres à
    /// un backend, seul leur placeholder est rendu portable).
    fn placeholder(backend: DatabaseBackend, rang: usize) -> String {
        match backend {
            DatabaseBackend::Postgres => format!("${rang}"),
            _ => "?".to_string(),
        }
    }

    /// Requête de la sonde `sqlite_master` : la table `table` existe-t-elle ?
    fn sonde_table_existe_requete(backend: DatabaseBackend, table: &str) -> Statement {
        Statement::from_sql_and_values(
            backend,
            format!(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = {}",
                placeholder(backend, 1)
            ),
            [table.into()],
        )
    }

    /// La table source existe-t-elle (`sqlite_master`) ?
    async fn table_source_existe(db: &impl ConnectionTrait) -> bool {
        let stmt =
            sonde_table_existe_requete(db.get_database_backend(), "vanyline_workflow_schedules");
        db.query_one_raw(stmt)
            .await
            .expect("sqlite_master est interrogeable")
            .expect("sqlite_master rend une ligne")
            .try_get_by_index::<i64>(0)
            .expect("le comptage se décode")
            > 0
    }

    /// Scenario: `table source absente` — `up` réussit quand la table source n'existe
    /// pas : aucune liaison n'est créée ni modifiée.
    #[tokio::test]
    async fn table_source_absente() {
        let db = base_neuve().await;
        assert!(
            !table_source_existe(&db).await,
            "précondition : la table source n'existe pas sur une base neuve"
        );
        Migration
            .up(&SchemaManager::new(&db))
            .await
            .expect("up réussit quand la table source n'existe pas");
        assert_eq!(
            nb_liaisons(&db).await,
            0,
            "aucune liaison n'est créée ni modifiée"
        );
        assert!(
            !table_source_existe(&db).await,
            "la migration ne crée pas la table source"
        );
    }

    /// `Must` PORTABLE : les trois requêtes de la migration, construites pour les DEUX
    /// backends — aucune ne porte `?` pour Postgres ni `$n` pour SQLite.
    #[test]
    fn requetes_portables_sqlite_et_postgres() {
        for backend in [DatabaseBackend::Sqlite, DatabaseBackend::Postgres] {
            let requetes: [(&str, Statement); 3] = [
                ("reprise", requete_reprise(backend)),
                ("dejapprise", requete_dejatprise(backend, 1, "wf-1")),
                (
                    "liaison",
                    requete_liaison(
                        backend,
                        1,
                        "wf-1",
                        true,
                        21_600,
                        "alice/demo/ci",
                        &serde_json::json!({}),
                    )
                    .expect("la requête de liaison se construit"),
                ),
            ];
            for (nom, requete) in requetes {
                match backend {
                    DatabaseBackend::Postgres => assert!(
                        !requete.sql.contains('?'),
                        "la requête {nom} ne porte aucun placeholder `?` pour Postgres : {}",
                        requete.sql
                    ),
                    DatabaseBackend::Sqlite => assert!(
                        !requete.sql.contains('$'),
                        "la requête {nom} ne porte aucun placeholder `$n` pour SQLite : {}",
                        requete.sql
                    ),
                    // Backend hors périmètre du test (`DatabaseBackend` non exhaustif).
                    _ => {}
                }
            }
            // Contrôles positifs : les requêtes à paramètres portent bien des
            // placeholders — une requête vidée de ses paramètres passerait les
            // assertions négatives par vacuité.
            let comptage = requete_dejatprise(backend, 1, "wf-1");
            let liaison = requete_liaison(
                backend,
                1,
                "wf-1",
                true,
                21_600,
                "alice/demo/ci",
                &serde_json::json!({}),
            )
            .expect("la requête de liaison se construit");
            match backend {
                DatabaseBackend::Postgres => assert!(
                    comptage.sql.contains("$1") && liaison.sql.contains("$1"),
                    "les placeholders Postgres sont présents : {} / {}",
                    comptage.sql,
                    liaison.sql
                ),
                DatabaseBackend::Sqlite => assert!(
                    comptage.sql.contains('?') && liaison.sql.contains('?'),
                    "les placeholders SQLite sont présents : {} / {}",
                    comptage.sql,
                    liaison.sql
                ),
                // Backend hors périmètre du test (`DatabaseBackend` non exhaustif).
                _ => {}
            }
        }
    }

    /// `Must` PORTABLE étendu aux seeds de test (lot 51, tâche
    /// `.tasks/alpha21/lot51-seeds-portables.md`) : toutes les requêtes des seeds,
    /// construites pour les DEUX backends — aucune ne porte `?` pour Postgres ni `$n`
    /// pour SQLite, avec contrôles positifs (une requête vidée de ses paramètres
    /// passerait les assertions négatives par vacuité).
    #[test]
    fn seeds_portables_sqlite_et_postgres() {
        for backend in [DatabaseBackend::Sqlite, DatabaseBackend::Postgres] {
            let (insertion_def, selection_def) = seed_definition_requetes(backend, "alice/demo/ci");
            let (insertion_att, selection_att) =
                seed_rattachement_requetes(backend, 1, "demo", 2, "project");
            let insertion_plan =
                seed_planification_requete(backend, 1, 2, Some("web"), Some(6), None, true);
            let insertion_plan_nul =
                seed_planification_requete(backend, 1, 2, None, None, Some("03:00"), false);
            let sonde_sqlite = sonde_table_existe_requete(backend, "vanyline_workflow_schedules");
            let sonde_pg = sonde_table_existe_pg_requete(backend, "vanyline_workflow_schedules");
            let requetes: [(&str, Statement); 8] = [
                ("seed définition insert", insertion_def),
                ("seed définition select", selection_def),
                ("seed rattachement insert", insertion_att),
                ("seed rattachement select", selection_att),
                ("seed planification insert", insertion_plan),
                ("seed planification insert (nullables)", insertion_plan_nul),
                ("sonde de table (sqlite_master)", sonde_sqlite),
                ("sonde de table (information_schema)", sonde_pg),
            ];
            for (nom, requete) in &requetes {
                match backend {
                    DatabaseBackend::Postgres => assert!(
                        !requete.sql.contains('?'),
                        "la requête {nom} ne porte aucun placeholder `?` pour Postgres : {}",
                        requete.sql
                    ),
                    DatabaseBackend::Sqlite => assert!(
                        !requete.sql.contains('$'),
                        "la requête {nom} ne porte aucun placeholder `$n` pour SQLite : {}",
                        requete.sql
                    ),
                    // Backend hors périmètre du test (`DatabaseBackend` non exhaustif).
                    _ => {}
                }
            }
            // Contrôles positifs : les requêtes à paramètres portent bien des
            // placeholders du backend.
            for (nom, requete) in &requetes {
                match backend {
                    DatabaseBackend::Postgres => assert!(
                        requete.sql.contains("$1"),
                        "le placeholder Postgres est présent dans {nom} : {}",
                        requete.sql
                    ),
                    DatabaseBackend::Sqlite => assert!(
                        requete.sql.contains('?'),
                        "le placeholder SQLite est présent dans {nom} : {}",
                        requete.sql
                    ),
                    // Backend hors périmètre du test (`DatabaseBackend` non exhaustif).
                    _ => {}
                }
            }
        }
    }

    /// Non-régression (lot 51) : les seeds — réécrits en builders sea-query pour la
    /// portabilité — alimentent réellement la migration sur SQLite. Le Scenario
    /// « migration sur PostgreSQL réel » ne peut pas être joué localement ; ce test fige la
    /// même chaîne (seeds → `up` → liaison) sur le backend SQLite. Il passe d'emblée, avant
    /// comme après la réécriture portable : c'est son rôle — rattraper toute régression des
    /// données seedées, invisible au test de portabilité qui ne lit que le SQL rendu.
    #[tokio::test]
    async fn seeds_alimentent_la_migration_sur_sqlite() {
        let db = super::super::real_db_avant_migration_donnees().await;
        let alice = miryad_core::users::resolve_user(&db, "alice", None)
            .await
            .expect("compte alice créé")
            .id;
        let definition = seed_definition(&db, "alice/demo/ci").await;
        let rattachement = seed_rattachement(&db, alice, "demo", definition, "project").await;
        seed_planification(&db, alice, rattachement, Some("web"), Some(6), None, true).await;

        Migration
            .up(&SchemaManager::new(&db))
            .await
            .expect("up réussit sur la chaîne SQLite d'avant la migration de données");

        // L'unique liaison : 6 × 3600 s, nom complet de la définition, sandbox dans `vars`.
        let stmt = Statement::from_sql_and_values(
            db.get_database_backend(),
            "SELECT name, interval_secs, workflow_name, vars, enabled, owner_id, source_kind \
             FROM miryad_workflow_triggers ORDER BY id",
            [],
        );
        let rows = db
            .query_all_raw(stmt)
            .await
            .expect("les liaisons sont lisibles");
        assert_eq!(rows.len(), 1, "une seule liaison migrée");
        let ligne = &rows[0];
        assert_eq!(
            ligne.try_get_by_index::<String>(0).expect("nom décodé"),
            format!("wf-{rattachement}")
        );
        assert_eq!(
            ligne.try_get_by_index::<i64>(1).expect("intervalle décodé"),
            21_600,
            "6 × 3600"
        );
        assert_eq!(
            ligne
                .try_get_by_index::<String>(2)
                .expect("nom de workflow décodé"),
            "alice/demo/ci"
        );
        // `vars` est du TEXTE sur SQLite : décodé en chaîne puis analysé (convention du
        // helper `liaison` de `../mod.rs`).
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(
                &ligne.try_get_by_index::<String>(3).expect("vars décodés")
            )
            .expect("vars est un JSON valide"),
            serde_json::json!({ "sandbox": "web" }),
            "sandbox portée dans vars"
        );
        assert!(
            ligne.try_get_by_index::<bool>(4).expect("enabled décodé"),
            "la planification était active"
        );
        assert_eq!(
            ligne
                .try_get_by_index::<i32>(5)
                .expect("propriétaire décodé"),
            alice
        );
        assert_eq!(
            ligne
                .try_get_by_index::<String>(6)
                .expect("type de source décodé"),
            "schedule"
        );
        assert!(
            !table_source_existe(&db).await,
            "la table source est supprimée par up"
        );
    }

    // ── Scenario: `migration sur PostgreSQL réel` ─────────────────────────────
    // Test `#[ignore]` activé par `MIRYAD_TEST_PG_URL`, même patron que
    // `app/src/notifications.rs` (base jetable par schéma, l'URL — qui porte un mot de
    // passe — ne figure dans aucun message d'échec). Il n'est PAS lancé par la batterie
    // courante : exécuté par le primary sur le Postgres du cluster, via
    // `MIRYAD_TEST_PG_URL=postgres://… cargo test -p vanyline-app --bin vanyline-app
    // -- --ignored migration_sur_postgres_reel --exact`. Pas de fils dédié (contrairement
    // au scénario de `notifications.rs`) : aucune cellule globale par processus n'est
    // touchée ici — la migration ne pose qu'une chaîne sur un schéma jetable.

    /// Variable portant l'URL PostgreSQL de test (jamais affichée — elle porte un mot de passe).
    const PG_URL_VAR: &str = "MIRYAD_TEST_PG_URL";

    /// URL PostgreSQL de test, si posée et non vide.
    fn pg_url() -> Option<String> {
        std::env::var(PG_URL_VAR).ok().filter(|v| !v.is_empty())
    }

    /// Les messages d'échec ne contiennent jamais l'URL (elle porte un mot de passe).
    fn scrub_url(texte: &str, url: &str) -> String {
        texte.replace(url, "<url>")
    }

    /// Schéma PostgreSQL neuf et connexion sur ce schéma (convention
    /// `app/src/notifications.rs` / `tests/events_dispatch.rs` de la crate : isolement par
    /// schéma).
    async fn schema_pg_neuf(url: &str) -> sea_orm::DatabaseConnection {
        let amorcage = sea_orm::Database::connect(url)
            .await
            .expect("connexion PostgreSQL impossible");
        let maintenant = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duree| duree.as_nanos());
        let schema = format!("t_vnl_mig_{:x}_{maintenant:x}", std::process::id());
        amorcage
            .execute_unprepared(&format!("CREATE SCHEMA \"{schema}\""))
            .await
            .expect("création du schéma de test impossible");
        amorcage.close().await.expect("fermeture de l'amorçage");
        let mut options = sea_orm::ConnectOptions::new(url.to_string());
        options.set_schema_search_path(schema);
        sea_orm::Database::connect(options)
            .await
            .expect("pool sur le schéma de test impossible")
    }

    /// Chaîne miryad-core + app appliquée sur un schéma PostgreSQL jetable `url`, jusqu'à
    /// `m20261220_000001` (dix pas — `vanyline_workflow_schedules` existe encore, la
    /// migration de données `m20261222_000001` reste à appliquer). Échecs propagés avec
    /// l'URL masquée.
    async fn chaine_jusqu_avant_donnees(url: &str) -> sea_orm::DatabaseConnection {
        use sea_orm_migration::MigratorTrait as _;
        let db = schema_pg_neuf(url).await;
        miryad_core::migration::Migrator::up(&db, None)
            .await
            .unwrap_or_else(|err| {
                panic!(
                    "migrations miryad-core sur le schéma de test : {}",
                    scrub_url(&err.to_string(), url)
                )
            });
        crate::migration::Migrator::up(&db, Some(10))
            .await
            .unwrap_or_else(|err| {
                panic!(
                    "migrations app jusqu'à m20261220_000001 sur le schéma de test : {}",
                    scrub_url(&err.to_string(), url)
                )
            });
        db
    }

    /// Les deux requêtes du seed de définition (INSERT puis SELECT de son identifiant),
    /// construites pour la connexion `backend` en builders sea-query — les placeholders
    /// viennent du backend (`Must` PORTABLE, étendu aux seeds par le lot 51).
    fn seed_definition_requetes(backend: DatabaseBackend, name: &str) -> (Statement, Statement) {
        let mut insertion = Query::insert();
        insertion.into_table("miryad_workflow_definitions");
        insertion.columns(["name", "steps", "owner_id", "created_at"]);
        insertion
            .values([
                Expr::value(sea_orm::Value::String(Some(name.to_owned()))),
                Expr::value(sea_orm::Value::Json(Some(Box::new(serde_json::json!({}))))),
                Expr::value(sea_orm::Value::Int(None)),
                Expr::current_timestamp(),
            ])
            .expect("colonnes et valeurs de la définition en nombre cohérent");
        let mut selection = Query::select();
        selection
            .expr(Expr::col("id"))
            .from("miryad_workflow_definitions")
            .and_where(Expr::col("name").eq(sea_orm::Value::String(Some(name.to_owned()))));
        (
            statement(backend, &insertion),
            statement(backend, &selection),
        )
    }

    /// Seed : une définition `miryad_workflow_definitions` et son identifiant (même forme
    /// que le seed du module `workflow_migrations` de `./mod.rs`).
    async fn seed_definition(db: &impl sea_orm::ConnectionTrait, name: &str) -> i32 {
        let (insertion, selection) = seed_definition_requetes(db.get_database_backend(), name);
        db.execute_raw(insertion)
            .await
            .expect("la définition s'insère");
        db.query_one_raw(selection)
            .await
            .expect("la définition est sélectionnable")
            .expect("la définition existe")
            .try_get_by_index::<i32>(0)
            .expect("l'identifiant se décode")
    }

    /// Les deux requêtes du seed de rattachement (INSERT puis SELECT de son identifiant),
    /// construites pour la connexion `backend` en builders sea-query — les placeholders
    /// viennent du backend (`Must` PORTABLE, étendu aux seeds par le lot 51).
    fn seed_rattachement_requetes(
        backend: DatabaseBackend,
        owner: i32,
        project_name: &str,
        definition_id: i32,
        scope: &str,
    ) -> (Statement, Statement) {
        let mut insertion = Query::insert();
        insertion.into_table("vanyline_project_workflows");
        insertion.columns(["owner_id", "project_name", "definition_id", "scope"]);
        insertion
            .values([
                Expr::value(sea_orm::Value::Int(Some(owner))),
                Expr::value(sea_orm::Value::String(Some(project_name.to_owned()))),
                Expr::value(sea_orm::Value::Int(Some(definition_id))),
                Expr::value(sea_orm::Value::String(Some(scope.to_owned()))),
            ])
            .expect("colonnes et valeurs du rattachement en nombre cohérent");
        let mut selection = Query::select();
        selection
            .expr(Expr::col("id"))
            .from("vanyline_project_workflows")
            .and_where(Expr::col("owner_id").eq(sea_orm::Value::Int(Some(owner))))
            .and_where(
                Expr::col("project_name").eq(sea_orm::Value::String(Some(project_name.to_owned()))),
            )
            .and_where(Expr::col("definition_id").eq(sea_orm::Value::Int(Some(definition_id))));
        (
            statement(backend, &insertion),
            statement(backend, &selection),
        )
    }

    /// Seed : un rattachement `vanyline_project_workflows` et son identifiant.
    async fn seed_rattachement(
        db: &impl sea_orm::ConnectionTrait,
        owner: i32,
        project_name: &str,
        definition_id: i32,
        scope: &str,
    ) -> i32 {
        let (insertion, selection) = seed_rattachement_requetes(
            db.get_database_backend(),
            owner,
            project_name,
            definition_id,
            scope,
        );
        db.execute_raw(insertion)
            .await
            .expect("le rattachement s'insère");
        db.query_one_raw(selection)
            .await
            .expect("le rattachement est sélectionnable")
            .expect("le rattachement existe")
            .try_get_by_index::<i32>(0)
            .expect("l'identifiant se décode")
    }

    /// La requête du seed de planification, construite pour la connexion `backend` en
    /// builder sea-query — les placeholders viennent du backend (`Must` PORTABLE, étendu
    /// aux seeds par le lot 51). `revision` est posé à 1 (colonne non nulle).
    fn seed_planification_requete(
        backend: DatabaseBackend,
        owner: i32,
        project_workflow_id: i32,
        sandbox_name: Option<&str>,
        every_hours: Option<i32>,
        daily_at: Option<&str>,
        enabled: bool,
    ) -> Statement {
        let mut insertion = Query::insert();
        insertion.into_table("vanyline_workflow_schedules");
        insertion.columns([
            "owner_id",
            "project_workflow_id",
            "sandbox_name",
            "every_hours",
            "daily_at",
            "enabled",
            "revision",
        ]);
        insertion
            .values([
                Expr::value(sea_orm::Value::Int(Some(owner))),
                Expr::value(sea_orm::Value::Int(Some(project_workflow_id))),
                Expr::value(sea_orm::Value::String(sandbox_name.map(str::to_string))),
                Expr::value(sea_orm::Value::Int(every_hours)),
                Expr::value(sea_orm::Value::String(daily_at.map(str::to_string))),
                Expr::value(sea_orm::Value::Bool(Some(enabled))),
                Expr::value(sea_orm::Value::Int(Some(1))),
            ])
            .expect("colonnes et valeurs de la planification en nombre cohérent");
        statement(backend, &insertion)
    }

    /// Seed : une planification `vanyline_workflow_schedules` (les colonnes non nulles
    /// `enabled` et `revision` sont posées ; le reste suit le contrat de l'entité).
    async fn seed_planification(
        db: &impl sea_orm::ConnectionTrait,
        owner: i32,
        project_workflow_id: i32,
        sandbox_name: Option<&str>,
        every_hours: Option<i32>,
        daily_at: Option<&str>,
        enabled: bool,
    ) {
        let stmt = seed_planification_requete(
            db.get_database_backend(),
            owner,
            project_workflow_id,
            sandbox_name,
            every_hours,
            daily_at,
            enabled,
        );
        db.execute_raw(stmt)
            .await
            .expect("la planification s'insère");
    }

    /// Liaisons de `miryad_workflow_triggers`, dans l'ordre d'insertion :
    /// `(nom, intervalle, nom de workflow, vars, activée, propriétaire, type de source)`.
    async fn liaisons(
        db: &impl sea_orm::ConnectionTrait,
    ) -> Vec<(String, i64, String, serde_json::Value, bool, i32, String)> {
        let stmt = sea_orm::Statement::from_string(
            db.get_database_backend(),
            "SELECT name, interval_secs, workflow_name, vars, enabled, owner_id, source_kind \
             FROM miryad_workflow_triggers ORDER BY id"
                .to_string(),
        );
        db.query_all_raw(stmt)
            .await
            .expect("les liaisons sont lisibles")
            .iter()
            .map(|ligne| {
                (
                    ligne.try_get_by_index::<String>(0).expect("nom décodé"),
                    ligne.try_get_by_index::<i64>(1).expect("intervalle décodé"),
                    ligne
                        .try_get_by_index::<String>(2)
                        .expect("nom de workflow décodé"),
                    ligne
                        .try_get_by_index::<serde_json::Value>(3)
                        .expect("vars décodés"),
                    ligne.try_get_by_index::<bool>(4).expect("enabled décodé"),
                    ligne
                        .try_get_by_index::<i32>(5)
                        .expect("propriétaire décodé"),
                    ligne
                        .try_get_by_index::<String>(6)
                        .expect("type de source décodé"),
                )
            })
            .collect()
    }

    /// Requête de la sonde `information_schema` : la table `table` existe-t-elle dans le
    /// schéma courant ? Le placeholder vient du backend (`Must` PORTABLE — sans lui, cette
    /// sonde cassait sur PostgreSQL réel, même cause que les seeds du lot 51).
    fn sonde_table_existe_pg_requete(backend: DatabaseBackend, table: &str) -> Statement {
        Statement::from_sql_and_values(
            backend,
            format!(
                "SELECT COUNT(*) FROM information_schema.tables \
                 WHERE table_schema = current_schema() AND table_name = {}",
                placeholder(backend, 1)
            ),
            [table.into()],
        )
    }

    /// La table source `vanyline_workflow_schedules` existe-t-elle dans le schéma courant
    /// (`information_schema`) ?
    async fn table_source_existe_pg(db: &impl sea_orm::ConnectionTrait) -> bool {
        let stmt =
            sonde_table_existe_pg_requete(db.get_database_backend(), "vanyline_workflow_schedules");
        db.query_one_raw(stmt)
            .await
            .expect("information_schema est interrogeable")
            .expect("information_schema rend une ligne")
            .try_get_by_index::<i64>(0)
            .expect("le comptage se décode")
            > 0
    }

    /// Scenario: `migration sur PostgreSQL réel` — base jetable, migrateurs de miryad-core
    /// puis de l'app jusqu'à `m20261220_000001`, trois planifications (`every_hours`,
    /// `daily_at`, une avec sandbox) sur leurs rattachements et définitions ;
    /// `m20261222_000001` appliquée : trois liaisons dans `miryad_workflow_triggers` avec
    /// les intervalles et `vars` attendus, la table source n'existe plus, et la chaîne
    /// complète rejouée à vide sur une seconde base réussit.
    #[tokio::test]
    #[ignore = "exige PostgreSQL réel (MIRYAD_TEST_PG_URL) : la migration destructive est \
                vérifiée sur le backend de production ; \
                banc : MIRYAD_TEST_PG_URL=postgres://… cargo test -p vanyline-app \
                --bin vanyline-app -- --ignored \
                migration::m20261222_000001_migrate_schedules_to_triggers::tests::\
                migration_sur_postgres_reel --exact"]
    // lot 50 (spec `./m20261222_000001_migrate_schedules_to_triggers.sdd`, Scenario
    // « migration sur PostgreSQL réel ») : le saut tracé sous `--ignored` sans PostgreSQL
    // suit la convention `app/src/notifications.rs` de l'application.
    #[allow(clippy::print_stderr)]
    async fn migration_sur_postgres_reel() {
        let Some(url) = pg_url() else {
            eprintln!(
                "scénario « migration sur PostgreSQL réel » sauté : {PG_URL_VAR} absente — \
                 PostgreSQL réel requis (backend de production de la migration)"
            );
            return;
        };

        // Première base : chaîne jusqu'avant la migration de données.
        let db = chaine_jusqu_avant_donnees(&url).await;

        // Un utilisateur, trois définitions, trois rattachements, trois planifications.
        let alice = miryad_core::users::resolve_user(&db, "alice", None)
            .await
            .expect("compte alice créé")
            .id;
        let def_ci = seed_definition(&db, "alice/demo/ci").await;
        let def_quotidien = seed_definition(&db, "alice/demo/quotidien").await;
        let def_sandbox = seed_definition(&db, "alice/demo/sandboxie").await;
        let att_ci = seed_rattachement(&db, alice, "demo", def_ci, "project").await;
        let att_quotidien = seed_rattachement(&db, alice, "demo", def_quotidien, "project").await;
        let att_sandbox = seed_rattachement(&db, alice, "demo", def_sandbox, "sandbox").await;

        // Toutes les heures (6 h), quotidienne (03:00), avec sandbox.
        seed_planification(&db, alice, att_ci, None, Some(6), None, true).await;
        seed_planification(&db, alice, att_quotidien, None, None, Some("03:00"), true).await;
        seed_planification(&db, alice, att_sandbox, Some("web"), Some(12), None, true).await;

        // La migration de données est la seule restante de la chaîne.
        crate::migration::Migrator::up(&db, None)
            .await
            .unwrap_or_else(|err| {
                panic!(
                    "m20261222_000001 sur PostgreSQL : {}",
                    scrub_url(&err.to_string(), &url)
                )
            });

        // Trois liaisons avec les intervalles et `vars` attendus.
        let lignes = liaisons(&db).await;
        assert_eq!(
            lignes.len(),
            3,
            "trois liaisons migrées, aucune de plus : {lignes:?}"
        );
        assert_eq!(
            lignes[0],
            (
                format!("wf-{att_ci}"),
                21_600,
                "alice/demo/ci".to_string(),
                serde_json::json!({}),
                true,
                alice,
                "schedule".to_string()
            ),
            "toutes les 6 heures : 21600 s, vars vides"
        );
        assert_eq!(
            lignes[1],
            (
                format!("wf-{att_quotidien}"),
                86_400,
                "alice/demo/quotidien".to_string(),
                serde_json::json!({}),
                true,
                alice,
                "schedule".to_string()
            ),
            "quotidienne devenue intervalle : 86400 s"
        );
        assert_eq!(
            lignes[2],
            (
                format!("wf-{att_sandbox}"),
                43_200,
                "alice/demo/sandboxie".to_string(),
                serde_json::json!({ "sandbox": "web" }),
                true,
                alice,
                "schedule".to_string()
            ),
            "sandbox portée dans vars"
        );

        // La table source n'existe plus.
        assert!(
            !table_source_existe_pg(&db).await,
            "vanyline_workflow_schedules doit avoir été supprimée par up"
        );
        db.close().await.expect("fermeture du pool de test");

        // Seconde base vide : la chaîne complète (onze pas) rejouée de bout en bout
        // réussit — la migration de données y trouve sa table source vide.
        let db2 = chaine_jusqu_avant_donnees(&url).await;
        crate::migration::Migrator::up(&db2, None)
            .await
            .unwrap_or_else(|err| {
                panic!(
                    "chaîne complète rejouée à vide : {}",
                    scrub_url(&err.to_string(), &url)
                )
            });
        assert_eq!(
            liaisons(&db2).await.len(),
            0,
            "base vide : aucune liaison n'est créée"
        );
        assert!(
            !table_source_existe_pg(&db2).await,
            "base vide : la table source est tout de même supprimée par up"
        );
        db2.close().await.expect("fermeture du pool de test");
    }
}
