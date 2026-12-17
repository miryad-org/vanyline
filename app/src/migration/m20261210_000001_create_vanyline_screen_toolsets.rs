use sea_orm_migration::prelude::*;

/// Préférence « toolsets par écran » d'un utilisateur (`vanyline_screen_toolsets`) : au plus
/// une ligne par (`owner_id`, `screen`). Contrat :
/// `m20261210_000001_create_vanyline_screen_toolsets.sdd`.
#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(ScreenToolset::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(ScreenToolset::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    // Pas de FK vers `miryad_users` (`Must not` de la spec) : la cloisonnement
                    // passe par `AccessPolicy::OwnerOnly` du moteur d'accès, pas par la base.
                    .col(ColumnDef::new(ScreenToolset::OwnerId).integer().not_null())
                    .col(ColumnDef::new(ScreenToolset::Screen).string().not_null())
                    // `JSONB` en dur (même motif que `m20261005_000004` pour les colonnes
                    // JSON) : rendu `JSONB` sur PostgreSQL, accepté tel quel par SQLite
                    // (typage dynamique) — la forme du tableau est contrôlée par le hook de
                    // l'entité (`../../db/entities/screen_toolsets.sdd`).
                    .col(
                        ColumnDef::new(ScreenToolset::Toolsets)
                            .custom("JSONB")
                            .not_null(),
                    )
                    // Une ligne par écran (`Must` — contrainte de table : seul `.unique()` est
                    // valide chaîné ici, cf. la régression Phase 3 commentée dans ./mod.rs).
                    .index(
                        Index::create()
                            .unique()
                            .col(ScreenToolset::OwnerId)
                            .col(ScreenToolset::Screen),
                    )
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(ScreenToolset::Table).to_owned())
            .await
    }
}

#[derive(DeriveIden)]
enum ScreenToolset {
    #[sea_orm(iden = "vanyline_screen_toolsets")]
    Table,
    Id,
    OwnerId,
    Screen,
    Toolsets,
}
