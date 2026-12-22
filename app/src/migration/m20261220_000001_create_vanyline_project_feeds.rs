use sea_orm_migration::prelude::*;

/// Sources de veille d'un projet (`vanyline_project_feeds`) : une ligne par
/// (Owner, projet, URL) — la table ne porte que la DÉCLARATION, l'abonnement et les
/// entrées étant à la crate de miryad-core. Contrat :
/// `m20261220_000001_create_vanyline_project_feeds.sdd` (regroupé avec l'entité dans
/// `../../feeds/entity.sdd`).
#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(ProjectFeed::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(ProjectFeed::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    // Aucune clé étrangère (`Must` de `../../feeds/entity.sdd`) : ni vers
                    // `miryad_users`, ni vers les tables de la crate — la dérive est corrigée
                    // par le réconciliateur (`../../feeds/sources.sdd`), et `project_name`
                    // est un nom, pas une référence.
                    .col(ColumnDef::new(ProjectFeed::OwnerId).integer().not_null())
                    .col(ColumnDef::new(ProjectFeed::ProjectName).string().not_null())
                    // Bornes portées par la validation avant écriture (`valider`,
                    // `../../feeds/entity.rs`) ; `varchar` en dur pour PostgreSQL.
                    .col(ColumnDef::new(ProjectFeed::Url).string_len(2048).not_null())
                    .col(ColumnDef::new(ProjectFeed::Label).string_len(80).not_null())
                    .col(ColumnDef::new(ProjectFeed::Kind).string().not_null())
                    .col(ColumnDef::new(ProjectFeed::FeedId).integer().not_null())
                    .col(
                        ColumnDef::new(ProjectFeed::CreatedAt)
                            .timestamp_with_time_zone()
                            .not_null()
                            .default(Expr::current_timestamp()),
                    )
                    // Une source par (Owner, projet, URL) — contrainte de table : seul
                    // `.unique()` est valide chaîné ici, cf. la régression Phase 3 commentée
                    // dans ./mod.rs.
                    .index(
                        Index::create()
                            .unique()
                            .col(ProjectFeed::OwnerId)
                            .col(ProjectFeed::ProjectName)
                            .col(ProjectFeed::Url),
                    )
                    .to_owned(),
            )
            .await?;

        // Fenêtre de liste « les sources d'un Owner pour un flux » : instruction séparée
        // (règle régression Phase 3, cf. ./mod.rs — un index non-UNIQUE chaîné dans
        // `Table::create()` est un fragment orphelin invalide).
        manager
            .create_index(
                Index::create()
                    .name("idx_vanyline_project_feeds_owner_feed")
                    .table(ProjectFeed::Table)
                    .col(ProjectFeed::OwnerId)
                    .col(ProjectFeed::FeedId)
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(ProjectFeed::Table).to_owned())
            .await
    }
}

#[derive(DeriveIden)]
enum ProjectFeed {
    #[sea_orm(iden = "vanyline_project_feeds")]
    Table,
    Id,
    OwnerId,
    ProjectName,
    Url,
    Label,
    Kind,
    FeedId,
    CreatedAt,
}
