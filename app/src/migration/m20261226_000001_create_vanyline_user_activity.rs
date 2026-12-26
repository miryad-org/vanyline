use sea_orm_migration::prelude::*;

/// Dernière activité de chaque utilisateur (`vanyline_user_activity`,
/// `../db/entities/user_activity.sdd`) : `subject` (texte, clé primaire) et
/// `last_seen_at` (horodatage avec fuseau, non nul). Migration additive : aucune table
/// existante touchée (`Must not`).
#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(UserActivity::Table)
                    .if_not_exists()
                    // Aucune clé étrangère (`../db/entities/user_activity.sdd`) : `subject`
                    // est le sujet OIDC (texte, comme `miryad_users.subject`), pas un
                    // identifiant — table additive à côté de la chaîne d'identité.
                    .col(ColumnDef::new(UserActivity::Subject).string().not_null())
                    .col(
                        ColumnDef::new(UserActivity::LastSeenAt)
                            .timestamp_with_time_zone()
                            .not_null(),
                    )
                    // Clé primaire texte (`Exposes`) — pas de colonne `id`, même motif que
                    // `m20261224_000001_create_vanyline_user_secrets`.
                    .primary_key(Index::create().col(UserActivity::Subject))
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(UserActivity::Table).to_owned())
            .await
    }
}

#[derive(DeriveIden)]
enum UserActivity {
    #[sea_orm(iden = "vanyline_user_activity")]
    Table,
    Subject,
    LastSeenAt,
}
