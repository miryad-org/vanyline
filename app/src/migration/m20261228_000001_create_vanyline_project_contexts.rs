use sea_orm_migration::prelude::*;

/// Contexte attribué à l'un des projets de l'utilisateur (`vanyline_project_contexts`,
/// `../db/entities/project_contexts.sdd`, `dsd/app/sessions.md#FR-25`) : au plus une ligne
/// par (`owner_id`, `project`, `slot`). Contrat :
/// `./m20261228_000001_create_vanyline_project_contexts.sdd`. Ajout seul : aucune table
/// existante n'est modifiée (`Must`).
#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(ProjectContexts::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(ProjectContexts::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    // Pas de clé étrangère (`Must` : aucune autre table touchée) : le
                    // cloisonnement passe par `AccessPolicy::OwnerOnly` du moteur d'accès, pas
                    // par la base (même motif que `m20261228_000002`).
                    .col(
                        ColumnDef::new(ProjectContexts::OwnerId)
                            .integer()
                            .not_null(),
                    )
                    .col(ColumnDef::new(ProjectContexts::Project).string().not_null())
                    .col(ColumnDef::new(ProjectContexts::Slot).string().not_null())
                    .col(ColumnDef::new(ProjectContexts::Context).string().not_null())
                    .col(
                        ColumnDef::new(ProjectContexts::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null()
                            .default(Expr::current_timestamp()),
                    )
                    // Au plus une ligne par (`owner_id`, `project`, `slot`) (`Must` —
                    // contrainte de table : seul `.unique()` est valide chaîné ici, cf. la
                    // régression Phase 3 commentée dans ./mod.rs).
                    .index(
                        Index::create()
                            .name("uq_vanyline_project_contexts_owner_project_slot")
                            .unique()
                            .col(ProjectContexts::OwnerId)
                            .col(ProjectContexts::Project)
                            .col(ProjectContexts::Slot),
                    )
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(ProjectContexts::Table).to_owned())
            .await
    }
}

#[derive(DeriveIden)]
enum ProjectContexts {
    #[sea_orm(iden = "vanyline_project_contexts")]
    Table,
    Id,
    OwnerId,
    Project,
    Slot,
    Context,
    CreatedAt,
}
