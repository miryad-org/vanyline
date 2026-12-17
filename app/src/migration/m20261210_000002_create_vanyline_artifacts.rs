use sea_orm_migration::prelude::*;

/// Pages de planification d'un projet (`vanyline_artifacts`) : contenu HTML autonome écrit
/// par un LLM, rangé dans un groupe nommé. Contrat :
/// `m20261210_000002_create_vanyline_artifacts.sdd`.
#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(Artifact::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(Artifact::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    .col(ColumnDef::new(Artifact::OwnerId).integer().not_null())
                    .col(ColumnDef::new(Artifact::ProjectId).integer().not_null())
                    .col(ColumnDef::new(Artifact::Group).string_len(200).not_null())
                    .col(ColumnDef::new(Artifact::Title).string_len(200).not_null())
                    .col(ColumnDef::new(Artifact::Html).text().not_null())
                    .col(
                        ColumnDef::new(Artifact::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null()
                            .default(Expr::current_timestamp()),
                    )
                    .col(
                        ColumnDef::new(Artifact::UpdatedAt)
                            .timestamp_with_time_zone()
                            .not_null()
                            .default(Expr::current_timestamp()),
                    )
                    // La suppression d'un projet emporte ses artefacts.
                    .foreign_key(
                        ForeignKey::create()
                            .from(Artifact::Table, Artifact::ProjectId)
                            .to(Project::Table, Project::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        // Fenêtre de liste par projet (`owner_id, project_id`) : instruction séparée
        // (règle régression Phase 3, cf. ./mod.rs — un index non-UNIQUE chaîné dans
        // `Table::create()` est un fragment orphelin invalide).
        manager
            .create_index(
                Index::create()
                    .name("idx_vanyline_artifacts_owner_project")
                    .table(Artifact::Table)
                    .col(Artifact::OwnerId)
                    .col(Artifact::ProjectId)
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(Artifact::Table).to_owned())
            .await
    }
}

#[derive(DeriveIden)]
enum Artifact {
    #[sea_orm(iden = "vanyline_artifacts")]
    Table,
    Id,
    OwnerId,
    ProjectId,
    #[sea_orm(iden = "group")]
    Group,
    Title,
    Html,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum Project {
    #[sea_orm(iden = "vanyline_projects")]
    Table,
    Id,
}
