use sea_orm_migration::prelude::*;

/// Groupes de projets personnels de l'utilisateur (`vanyline_project_groups`,
/// `../db/entities/project_groups.sdd`) : au plus une ligne par (`owner_id`, `name`).
/// Contrat : `./m20261229_000002_create_vanyline_project_groups.sdd`. Additive : aucune
/// autre table n'est modifiée (`Must`).
#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(ProjectGroups::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(ProjectGroups::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    // Pas de clé étrangère (`Must` : aucune autre table touchée) : le
                    // cloisonnement passe par `AccessPolicy::OwnerOnly` du moteur d'accès,
                    // pas par la base (même motif que `m20261210_000001` et
                    // `m20261228_000002`).
                    .col(ColumnDef::new(ProjectGroups::OwnerId).integer().not_null())
                    .col(ColumnDef::new(ProjectGroups::Name).string().not_null())
                    // `JSONB` en dur (même motif que `m20261005_000004` pour les colonnes
                    // JSON) : rendu `JSONB` sur PostgreSQL, accepté tel quel par SQLite
                    // (typage dynamique) — la forme de la liste est contrôlée par le hook de
                    // l'entité (`../../db/entities/project_groups.sdd`).
                    .col(
                        ColumnDef::new(ProjectGroups::Projects)
                            .custom("JSONB")
                            .not_null(),
                    )
                    .col(
                        ColumnDef::new(ProjectGroups::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null()
                            .default(Expr::current_timestamp()),
                    )
                    // Au plus une ligne par (`owner_id`, `name`) (`Must` — contrainte de
                    // table : seul `.unique()` est valide chaîné ici, cf. la régression
                    // Phase 3 commentée dans ./mod.rs).
                    .index(
                        Index::create()
                            .name("uq_vanyline_project_groups_owner_name")
                            .unique()
                            .col(ProjectGroups::OwnerId)
                            .col(ProjectGroups::Name),
                    )
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(ProjectGroups::Table).to_owned())
            .await
    }
}

#[derive(DeriveIden)]
enum ProjectGroups {
    #[sea_orm(iden = "vanyline_project_groups")]
    Table,
    Id,
    OwnerId,
    Name,
    Projects,
    CreatedAt,
}
