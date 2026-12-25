use sea_orm_migration::prelude::*;

/// Jetons personnels des utilisateurs pour les fournisseurs d'inférence authentifiés
/// (`vanyline_user_secrets`) : une ligne par (`subject`, `reference`) — la valeur de
/// l'utilisateur, chiffrée au repos. Contrat : `../../user_secrets.sdd` (`Exposes` :
/// colonnes `subject`, `reference`, `ciphertext`, `nonce`, `updated_at`, unique
/// (`subject`, `reference`)). Migration additive : aucune donnée existante touchée.
#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(UserSecret::Table)
                    .if_not_exists()
                    // Aucune clé étrangère (`./user_secrets.sdd`) : `subject` est le sujet
                    // OIDC du propriétaire (texte, comme `miryad_users.subject`), pas un
                    // identifiant — la table est additive et vit à côté de la chaîne
                    // d'identité de miryad-core.
                    .col(ColumnDef::new(UserSecret::Subject).string().not_null())
                    .col(ColumnDef::new(UserSecret::Reference).string().not_null())
                    // Chiffré AES-256-GCM (tag collé) : au plus 4096 + 16 octets, borne
                    // portée par la validation avant écriture (`../../user_secrets.rs`).
                    .col(ColumnDef::new(UserSecret::Ciphertext).binary().not_null())
                    // Nonce aléatoire de l'écriture (12 octets, contrat AES-GCM).
                    .col(ColumnDef::new(UserSecret::Nonce).binary().not_null())
                    .col(
                        ColumnDef::new(UserSecret::UpdatedAt)
                            .timestamp_with_time_zone()
                            .not_null()
                            .default(Expr::current_timestamp()),
                    )
                    // Clé primaire composite (`subject`, `reference`) — l'unicité
                    // contractée par `Exposes`, sans colonne `id`.
                    .primary_key(
                        Index::create()
                            .col(UserSecret::Subject)
                            .col(UserSecret::Reference),
                    )
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(UserSecret::Table).to_owned())
            .await
    }
}

#[derive(DeriveIden)]
enum UserSecret {
    #[sea_orm(iden = "vanyline_user_secrets")]
    Table,
    Subject,
    Reference,
    Ciphertext,
    Nonce,
    UpdatedAt,
}
