use sea_orm_migration::prelude::*;

/// Choix d'agents de l'utilisateur (`vanyline_agent_choices`,
/// `../db/entities/agent_choices.sdd`) : une ligne par (`subject`, `project`, `slot`) —
/// `project` vide étant le défaut de l'utilisateur. Contrat :
/// `./m20261227_000001_create_vanyline_agent_choices.sdd`. Ajout seul : aucune table
/// existante n'est modifiée (`Must`).
#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(AgentChoices::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(AgentChoices::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    // Pas de clé étrangère : `subject` est le sujet OIDC (texte, comme
                    // `miryad_users.subject`), pas un identifiant — table additive à côté de
                    // la chaîne d'identité (même motif que `m20261226_000001`).
                    .col(ColumnDef::new(AgentChoices::Subject).string().not_null())
                    // Nom du projet ; chaîne vide : défaut de l'utilisateur
                    // (`../db/entities/agent_choices.sdd` `Exposes`).
                    .col(ColumnDef::new(AgentChoices::Project).string().not_null())
                    .col(ColumnDef::new(AgentChoices::Slot).string().not_null())
                    .col(ColumnDef::new(AgentChoices::Agent).string().not_null())
                    // Une seule ligne par (`subject`, `project`, `slot`) (`Must`) —
                    // contrainte de table : seul `.unique()` est valide chaîné ici, cf. la
                    // régression Phase 3 commentée dans ./mod.rs.
                    .index(
                        Index::create()
                            .name("uniq_agent_choices_subject_project_slot")
                            .col(AgentChoices::Subject)
                            .col(AgentChoices::Project)
                            .col(AgentChoices::Slot)
                            .unique(),
                    )
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(AgentChoices::Table).to_owned())
            .await
    }
}

#[derive(DeriveIden)]
enum AgentChoices {
    #[sea_orm(iden = "vanyline_agent_choices")]
    Table,
    Id,
    Subject,
    Project,
    Slot,
    Agent,
}
