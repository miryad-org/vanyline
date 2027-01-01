use sea_orm_migration::prelude::*;

/// Tables des déclarations et des sessions ACP (`vanyline_acp_agents` et
/// `vanyline_acp_sessions`). Contrat : `../api/acp_agents.sdd`. Migration additive :
/// aucune table existante n'est modifiée.
#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(AcpAgents::Table)
                    .if_not_exists()
                    .col(
                        ColumnDef::new(AcpAgents::Id)
                            .integer()
                            .not_null()
                            .auto_increment()
                            .primary_key(),
                    )
                    .col(ColumnDef::new(AcpAgents::Subject).string().not_null())
                    .col(ColumnDef::new(AcpAgents::Name).string().not_null())
                    .col(ColumnDef::new(AcpAgents::Command).string().not_null())
                    .col(ColumnDef::new(AcpAgents::Args).custom("JSONB").not_null())
                    .col(ColumnDef::new(AcpAgents::Env).custom("JSONB").not_null())
                    .col(ColumnDef::new(AcpAgents::NativeTools).boolean().not_null())
                    .index(
                        Index::create()
                            .name("uq_vanyline_acp_agents_subject_name")
                            .unique()
                            .col(AcpAgents::Subject)
                            .col(AcpAgents::Name),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .create_table(
                Table::create()
                    .table(AcpSessions::Table)
                    .if_not_exists()
                    .col(ColumnDef::new(AcpSessions::SessionId).string().not_null())
                    .col(ColumnDef::new(AcpSessions::Subject).string().not_null())
                    .col(ColumnDef::new(AcpSessions::AgentId).integer().not_null())
                    .col(ColumnDef::new(AcpSessions::Sandbox).string().not_null())
                    .col(ColumnDef::new(AcpSessions::Context).string().not_null())
                    .primary_key(Index::create().col(AcpSessions::SessionId))
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // Les sessions sont retirées avant leurs déclarations, sans toucher aux
        // autres tables de la chaîne.
        manager
            .drop_table(Table::drop().table(AcpSessions::Table).to_owned())
            .await?;
        manager
            .drop_table(Table::drop().table(AcpAgents::Table).to_owned())
            .await
    }
}

#[derive(DeriveIden)]
enum AcpAgents {
    #[sea_orm(iden = "vanyline_acp_agents")]
    Table,
    Id,
    Subject,
    Name,
    Command,
    Args,
    Env,
    NativeTools,
}

#[derive(DeriveIden)]
enum AcpSessions {
    #[sea_orm(iden = "vanyline_acp_sessions")]
    Table,
    SessionId,
    Subject,
    AgentId,
    Sandbox,
    Context,
}
