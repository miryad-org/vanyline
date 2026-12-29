//! Migration — format des artefacts (`./m20261229_000001_add_artifacts_format.sdd`) :
//! ajoute `format` à `vanyline_artifacts` sans toucher aux artefacts existants
//! (`/vanyline.sdd` : mise à jour sans perte).
use sea_orm_migration::prelude::*;

/// Colonne `format` de `vanyline_artifacts` : texte non nul, défaut `html` — les lignes
/// existantes valent donc `html` (`Must`).
#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(Artifact::Table)
                    .add_column(
                        ColumnDef::new(Artifact::Format)
                            .text()
                            .not_null()
                            .default(Expr::value("html")),
                    )
                    .to_owned(),
            )
            .await
    }

    /// `Must` : `down` retire la colonne — les artefacts existants (et leurs contenus) sont
    /// intacts.
    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(Artifact::Table)
                    .drop_column(Artifact::Format)
                    .to_owned(),
            )
            .await
    }
}

#[derive(DeriveIden)]
enum Artifact {
    #[sea_orm(iden = "vanyline_artifacts")]
    Table,
    Format,
}

// Tests d'abord (Scenario `artefacts existants` + `Must` de
// `./m20261229_000001_add_artifacts_format.sdd`) — l'implémentation suit.

#[cfg(test)]
mod tests {
    use sea_orm::{ConnectionTrait, Database, Statement, Value};
    use sea_orm_migration::{MigrationTrait, MigratorTrait, SchemaManager};

    use super::Migration;

    /// Exécute une instruction SQL brute avec paramètres `?`.
    async fn exec(db: &impl ConnectionTrait, sql: &str, values: Vec<Value>) {
        let stmt = Statement::from_sql_and_values(db.get_database_backend(), sql, values);
        db.execute_raw(stmt).await.expect("raw SQL executes");
    }

    /// Valeur texte d'une requête scalaire.
    async fn texte(db: &impl ConnectionTrait, sql: &str, values: Vec<Value>) -> String {
        let stmt = Statement::from_sql_and_values(db.get_database_backend(), sql, values);
        db.query_one_raw(stmt)
            .await
            .expect("scalar query runs")
            .expect("scalar query returns a row")
            .try_get_by_index::<String>(0)
            .expect("text decodes")
    }

    /// Valeur entière d'une requête scalaire.
    async fn entier(db: &impl ConnectionTrait, sql: &str, values: Vec<Value>) -> i64 {
        let stmt = Statement::from_sql_and_values(db.get_database_backend(), sql, values);
        db.query_one_raw(stmt)
            .await
            .expect("scalar query runs")
            .expect("scalar query returns a row")
            .try_get_by_index::<i64>(0)
            .expect("integer decodes")
    }

    /// `(notnull, dflt_value)` d'une colonne via `pragma_table_info` — `None` si la colonne
    /// n'existe pas.
    async fn colonne(
        db: &impl ConnectionTrait,
        table: &str,
        nom: &str,
    ) -> Option<(i64, Option<String>)> {
        let stmt = Statement::from_sql_and_values(
            db.get_database_backend(),
            format!(
                "SELECT \"notnull\", dflt_value FROM pragma_table_info('{table}') \
                 WHERE name = '{nom}'"
            ),
            vec![],
        );
        db.query_one_raw(stmt)
            .await
            .expect("pragma runs")
            .map(|row| {
                (
                    row.try_get_by_index::<i64>(0).expect("notnull decodes"),
                    row.try_get_by_index_nullable::<Option<String>>(1)
                        .expect("default decodes"),
                )
            })
    }

    /// Scenario: `artefacts existants` — une base avec un artefact créé AVANT la migration :
    /// quand elle s'applique, l'artefact vaut `format = html`, contenu inchangé. `Must` :
    /// colonne texte non nulle, défaut `html` ; `down` retire la colonne.
    #[tokio::test]
    async fn artefacts_existants() {
        let db = Database::connect("sqlite::memory:")
            .await
            .expect("in-memory sqlite connects");
        miryad_core::migration::Migrator::up(&db, None)
            .await
            .expect("miryad-core migrations apply first");
        // Chaîne d'avant cette migration : les seize premiers pas (elle est la dix-septième,
        // dernière position — `./mod.rs`).
        crate::migration::Migrator::up(&db, Some(16))
            .await
            .expect("app migrations apply cleanly up to the previous version");

        // Un artefact créé avant la migration (SQL brut — la colonne `format` n'existe pas
        // encore) : utilisateur, projet, artefact.
        let alice = miryad_core::users::resolve_user(&db, "alice", None)
            .await
            .expect("user resolves")
            .id;
        exec(
            &db,
            "INSERT INTO vanyline_projects (owner_id, name) VALUES (?, 'web')",
            vec![alice.into()],
        )
        .await;
        let projet = entier(
            &db,
            "SELECT id FROM vanyline_projects WHERE owner_id = ? AND name = 'web'",
            vec![alice.into()],
        )
        .await;
        exec(
            &db,
            "INSERT INTO vanyline_artifacts (owner_id, project_id, \"group\", title, html) \
             VALUES (?, ?, 'plan', 'Maquette', '<p>coucou</p>')",
            vec![alice.into(), projet.into()],
        )
        .await;
        let artefact = entier(
            &db,
            "SELECT id FROM vanyline_artifacts WHERE owner_id = ? AND title = 'Maquette'",
            vec![alice.into()],
        )
        .await;
        assert!(artefact > 0, "l'artefact pré-migration est posé");

        // Elle s'applique : le dernier pas de la chaîne.
        crate::migration::Migrator::up(&db, None)
            .await
            .expect("the migration applies on a database with existing artifacts");

        // Then : `format = html`, contenu inchangé.
        let format = texte(
            &db,
            "SELECT format FROM vanyline_artifacts WHERE id = ?",
            vec![artefact.into()],
        )
        .await;
        assert_eq!(
            format, "html",
            "un artefact existant vaut html après la migration"
        );
        let html = texte(
            &db,
            "SELECT html FROM vanyline_artifacts WHERE id = ?",
            vec![artefact.into()],
        )
        .await;
        assert_eq!(html, "<p>coucou</p>", "contenu inchangé");
        let titre = texte(
            &db,
            "SELECT title FROM vanyline_artifacts WHERE id = ?",
            vec![artefact.into()],
        )
        .await;
        assert_eq!(titre, "Maquette", "contenu inchangé");

        // `Must` : colonne texte non nulle, défaut `html`.
        let (notnull, dflt) = colonne(&db, "vanyline_artifacts", "format")
            .await
            .expect("la colonne format existe après up");
        assert_eq!(notnull, 1, "format est NOT NULL");
        assert_eq!(
            dflt.as_deref(),
            Some("'html'"),
            "le défaut de la colonne est 'html'"
        );

        // `Must` : `down` retire la colonne — les données existantes sont intactes.
        Migration
            .down(&SchemaManager::new(&db))
            .await
            .expect("down succeeds");
        assert!(
            colonne(&db, "vanyline_artifacts", "format").await.is_none(),
            "down must retire la colonne format"
        );
        let html_apres = texte(
            &db,
            "SELECT html FROM vanyline_artifacts WHERE id = ?",
            vec![artefact.into()],
        )
        .await;
        assert_eq!(
            html_apres, "<p>coucou</p>",
            "down laisse les artefacts existants intacts"
        );
    }
}
