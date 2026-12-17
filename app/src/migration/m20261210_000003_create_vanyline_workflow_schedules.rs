use sea_orm_migration::prelude::*;

/// Table des planifications de workflows (`vanyline_workflow_schedules`) : au plus une
/// planification par workflow rattaché à un projet (`dsd/app/workflows.md#FR-6`). Contrat :
/// `m20261210_000003_create_vanyline_workflow_schedules.sdd`.
#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(Schedule::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(Schedule::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    // Pas de FK vers `miryad_users` (contrat de la spec) : la suppression d'un
                    // utilisateur désactive sa planification (`../../workflow/schedule.sdd`,
                    // `Handles`), elle ne l'efface pas.
                    .col(ColumnDef::new(Schedule::OwnerId).integer().not_null())
                    .col(
                        ColumnDef::new(Schedule::ProjectWorkflowId)
                            .integer()
                            .not_null(),
                    )
                    .col(ColumnDef::new(Schedule::SandboxName).string())
                    .col(ColumnDef::new(Schedule::EveryHours).integer())
                    .col(ColumnDef::new(Schedule::DailyAt).string())
                    .col(ColumnDef::new(Schedule::Enabled).boolean().not_null())
                    .col(ColumnDef::new(Schedule::Revision).integer().not_null())
                    .col(ColumnDef::new(Schedule::LastDueMs).big_integer())
                    .col(ColumnDef::new(Schedule::LastRunId).string())
                    .col(ColumnDef::new(Schedule::LastError).text())
                    // La suppression d'un workflow emporte sa planification.
                    .foreign_key(
                        ForeignKey::create()
                            .from(Schedule::Table, Schedule::ProjectWorkflowId)
                            .to(ProjectWorkflow::Table, ProjectWorkflow::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    // Au plus une planification par workflow (contrainte de table — seul
                    // `.unique()` est valide chaîné ici, cf. la régression Phase 3 commentée
                    // dans ./mod.rs).
                    .index(Index::create().unique().col(Schedule::ProjectWorkflowId))
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(Schedule::Table).to_owned())
            .await
    }
}

#[derive(DeriveIden)]
enum Schedule {
    #[sea_orm(iden = "vanyline_workflow_schedules")]
    Table,
    Id,
    OwnerId,
    ProjectWorkflowId,
    SandboxName,
    EveryHours,
    DailyAt,
    Enabled,
    Revision,
    LastDueMs,
    LastRunId,
    LastError,
}

#[derive(DeriveIden)]
enum ProjectWorkflow {
    #[sea_orm(iden = "vanyline_project_workflows")]
    Table,
    Id,
}
