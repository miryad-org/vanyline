use sea_orm_migration::prelude::*;

/// Contexte attribué à l'un des projets de l'utilisateur (`vanyline_project_contexts`,
/// `../db/entities/project_contexts.sdd`, `dsd/app/sessions.md#FR-25`) : au plus une ligne
/// par (`owner_id`, `project`, `slot`). Contrat :
/// `./m20261228_000001_create_vanyline_project_contexts.sdd`. Ajout seul : aucune table
/// existante n'est modifiée (`Must`).
///
/// Squelette TDD : `up`/`down` sont des stubs à ce stade — le DDL contracté arrive avec
/// l'implémentation (tests `project_contexts_migration` de ./mod.rs, dérivés du `Must` et
/// du Scenario « montée et descente » de la spec).
#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, _manager: &SchemaManager) -> Result<(), DbErr> {
        Ok(())
    }

    async fn down(&self, _manager: &SchemaManager) -> Result<(), DbErr> {
        Ok(())
    }
}