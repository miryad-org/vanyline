use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

/// Planification périodique d'un workflow rattaché à un projet
/// (`vanyline_workflow_schedules`, `dsd/app/workflows.md#FR-6`) : au plus UNE ligne par
/// workflow (index UNIQUE de la migration `m20261210_000003`). Lue par l'horloge
/// (`../../workflow/schedule.sdd`), écrite par les routes (`../../api/schedules.sdd`) — pas
/// une ressource CRUD générique : la spec `Must not` interdit `MiryadResource`, et écrire
/// doit aussi armer l'horloge.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, DeriveEntityModel)]
#[sea_orm(table_name = "vanyline_workflow_schedules")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    /// Propriétaire du workflow (identifiant miryad de `miryad_users`) — jamais écrit depuis
    /// un corps de requête (`../../api/schedules.sdd` `Must not`). Pas de FK : la
    /// suppression d'un utilisateur désactive la planification
    /// (`../../workflow/schedule.sdd` `Handles`).
    pub owner_id: i32,
    /// Rattachement planifié (`vanyline_project_workflows.id`), unique.
    pub project_workflow_id: i32,
    /// Sandbox de référence au lancement (portée sandbox uniquement).
    pub sandbox_name: Option<String>,
    /// Intervalle en heures (1 à 168) — exactement un de `every_hours` et `daily_at` est
    /// posé (validé par `../../api/schedules.sdd`, `VNL-APP-SCH-002`).
    pub every_hours: Option<i32>,
    /// Heure quotidienne `HH:MM` UTC — l'autre branche de l'alternative ci-dessus.
    pub daily_at: Option<String>,
    pub enabled: bool,
    /// Génération de la planification : chaque écriture par l'API l'incrémente ; la clé de
    /// chaîne `vnl-wf:<id>:<revision>` borne les chaînes périmées
    /// (`../../workflow/schedule.sdd` `Handles`).
    pub revision: i32,
    /// Échéance déjà servie (millisecondes UTC) — verrou contre la double exécution d'un
    /// même tick (`../../workflow/schedule.sdd` `Handles`).
    pub last_due_ms: Option<i64>,
    /// Identifiant de run du dernier lancement planifié réussi.
    pub last_run_id: Option<String>,
    /// Dernier refus ou échec (identifiant + message, sans secret) — visible dans la ligne.
    pub last_error: Option<String>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
// Relations non déclarées (contracté) ; consommateurs : ../../api/schedules.sdd,
// ../../workflow/schedule.sdd.
#[allow(dead_code)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {

    use super::*;
    use crate::db::test_support::real_db;
    use sea_orm::{ActiveValue::NotSet, ActiveValue::Set, ConnectionTrait, EntityTrait, Statement};

    /// Seed minimal : utilisateur miryad, définition et rattachement
    /// `vanyline_project_workflows` (les FK de la table des planifications exigent une
    /// vraie ligne) ; rend l'identifiant du rattachement.
    async fn seed_workflow(db: &sea_orm::DatabaseConnection, subject: &str) -> i32 {
        let owner = miryad_core::users::resolve_user(db, subject, None)
            .await
            .expect("user resolves")
            .id;
        let stmt = Statement::from_sql_and_values(
            db.get_database_backend(),
            "INSERT INTO miryad_workflow_definitions (name, steps, owner_id, created_at) \
             VALUES (?, '{}', ?, CURRENT_TIMESTAMP)",
            [format!("{subject}/web/ci").into(), owner.into()],
        );
        db.execute_raw(stmt).await.expect("definition seeds");
        let definition: i32 = db
            .query_one_raw(Statement::from_sql_and_values(
                db.get_database_backend(),
                "SELECT id FROM miryad_workflow_definitions WHERE name = ?",
                [format!("{subject}/web/ci").into()],
            ))
            .await
            .expect("definition selectable")
            .expect("definition exists")
            .try_get_by_index(0)
            .expect("id decodes");
        db.execute_raw(Statement::from_sql_and_values(
            db.get_database_backend(),
            "INSERT INTO vanyline_project_workflows (owner_id, project_name, definition_id, scope) \
             VALUES (?, 'web', ?, 'project')",
            [owner.into(), definition.into()],
        ))
        .await
        .expect("attachment seeds");
        db.query_one_raw(Statement::from_sql_and_values(
            db.get_database_backend(),
            "SELECT id FROM vanyline_project_workflows WHERE definition_id = ?",
            [definition.into()],
        ))
        .await
        .expect("attachment selectable")
        .expect("attachment exists")
        .try_get_by_index(0)
        .expect("id decodes")
    }

    /// Ligne complète pour un rattachement (toutes les colonnes posées).
    fn row(project_workflow_id: i32) -> ActiveModel {
        ActiveModel {
            id: NotSet,
            owner_id: Set(1),
            project_workflow_id: Set(project_workflow_id),
            sandbox_name: Set(None),
            every_hours: Set(Some(6)),
            daily_at: Set(None),
            enabled: Set(true),
            revision: Set(1),
            last_due_ms: Set(None),
            last_run_id: Set(None),
            last_error: Set(None),
        }
    }

    /// Scenario: `une_planification_par_workflow` — une seconde ligne pour le même workflow
    /// est refusée par la base (index UNIQUE), un workflow différent passe (témoin positif :
    /// sinon « table absente » ferait passer le test).
    #[tokio::test]
    async fn une_planification_par_workflow() {
        let db = real_db().await;
        let premier = seed_workflow(&db, "alice").await;
        let second = seed_workflow(&db, "bob").await;
        assert_ne!(premier, second, "les deux rattachements sont distincts");

        Entity::insert(row(premier))
            .exec(&db)
            .await
            .expect("first schedule inserts");

        let dup = Entity::insert(row(premier)).exec(&db).await;
        assert!(
            dup.is_err(),
            "same project_workflow_id must violate the UNIQUE index"
        );

        Entity::insert(row(second))
            .exec(&db)
            .await
            .expect("a different workflow is a different schedule");
        assert_eq!(
            Entity::find().all(&db).await.expect("query succeeds").len(),
            2
        );
    }

    /// Verrou du mapping `@Model` : les onze colonnes de la spec font l'aller-retour par
    /// `SeaORM` avec leurs types (i32 / Option / bool), table comprise.
    #[tokio::test]
    async fn mapping_complet_des_onze_champs() {
        let db = real_db().await;
        let workflow = seed_workflow(&db, "alice").await;
        let complete = ActiveModel {
            id: NotSet,
            owner_id: Set(7),
            project_workflow_id: Set(workflow),
            sandbox_name: Set(Some("main".to_string())),
            every_hours: Set(None),
            daily_at: Set(Some("03:00".to_string())),
            enabled: Set(false),
            revision: Set(4),
            last_due_ms: Set(Some(1_765_933_200_000)),
            last_run_id: Set(Some("run-uuid".to_string())),
            last_error: Set(Some("VNL-WFA-002: workflow not found".to_string())),
        };
        let insere = Entity::insert(complete)
            .exec(&db)
            .await
            .expect("full row inserts");
        let id = insere.last_insert_id;

        let lu = Entity::find_by_id(id)
            .one(&db)
            .await
            .expect("query succeeds")
            .expect("row reads back");
        assert_eq!(
            lu,
            Model {
                id,
                owner_id: 7,
                project_workflow_id: workflow,
                sandbox_name: Some("main".to_string()),
                every_hours: None,
                daily_at: Some("03:00".to_string()),
                enabled: false,
                revision: 4,
                last_due_ms: Some(1_765_933_200_000),
                last_run_id: Some("run-uuid".to_string()),
                last_error: Some("VNL-WFA-002: workflow not found".to_string()),
            }
        );
    }
}
