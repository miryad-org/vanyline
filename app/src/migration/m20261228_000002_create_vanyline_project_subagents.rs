use sea_orm_migration::prelude::*;

/// Sous-agents disponibles d'un projet (`vanyline_project_subagents`,
/// `../db/entities/project_subagents.sdd`, `dsd/app/sessions.md#FR-28`) : au plus une ligne
/// par (`owner_id`, `project`). Contrat :
/// `./m20261228_000002_create_vanyline_project_subagents.sdd`. Ajout seul : aucune table
/// existante n'est modifiée (`Must`).
#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(ProjectSubagents::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(ProjectSubagents::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    // Pas de clé étrangère (`Must` : aucune autre table touchée) : le
                    // cloisonnement passe par `AccessPolicy::OwnerOnly` du moteur d'accès, pas
                    // par la base (même motif que `m20261210_000001` et `m20261227_000001`).
                    .col(
                        ColumnDef::new(ProjectSubagents::OwnerId)
                            .integer()
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(ProjectSubagents::Project)
                            .string()
                            .not_null(),
                    )
                    // `JSONB` en dur (même motif que `m20261005_000004` pour les colonnes
                    // JSON) : rendu `JSONB` sur PostgreSQL, accepté tel quel par SQLite
                    // (typage dynamique) — la forme de la liste est contrôlée par le hook de
                    // l'entité (`../../db/entities/project_subagents.sdd`).
                    .col(
                        ColumnDef::new(ProjectSubagents::Agents)
                            .custom("JSONB")
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(ProjectSubagents::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null()
                            .default(Expr::current_timestamp()),
                    )
                    // Au plus une ligne par (`owner_id`, `project`) (`Must` — contrainte de
                    // table : seul `.unique()` est valide chaîné ici, cf. la régression
                    // Phase 3 commentée dans ./mod.rs).
                    .index(
                        Index::create()
                            .name("uq_vanyline_project_subagents_owner_project")
                            .unique()
                            .col(ProjectSubagents::OwnerId)
                            .col(ProjectSubagents::Project),
                    )
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(ProjectSubagents::Table).to_owned())
            .await
    }
}

#[derive(DeriveIden)]
enum ProjectSubagents {
    #[sea_orm(iden = "vanyline_project_subagents")]
    Table,
    Id,
    OwnerId,
    Project,
    Agents,
    CreatedAt,
}
