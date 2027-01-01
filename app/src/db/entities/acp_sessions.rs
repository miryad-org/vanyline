use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

/// Rattachement d'une session externe à sa déclaration ACP
/// (`vanyline_acp_sessions`). Contrat : `../../api/acp_agents.sdd`.
// Consommateur de production à venir : `../../acp/relay.sdd` — `../../api/acp_agents.sdd` `Exposes`.
#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DeriveEntityModel)]
#[sea_orm(table_name = "vanyline_acp_sessions")]
pub struct Model {
    /// Identifiant de la session lymaille, clé primaire.
    #[sea_orm(primary_key, auto_increment = false)]
    pub session_id: String,
    /// Sujet OIDC de l'utilisateur propriétaire de la session.
    pub subject: String,
    /// Identifiant de la déclaration ACP de l'utilisateur.
    pub agent_id: i32,
    /// Nom ou identifiants de la sandbox concernée.
    pub sandbox: String,
    /// Identifiant du contexte de session.
    pub context: String,
}

/// Aucune relation `SeaORM` : les filtres explicites portent le cloisonnement par
/// `subject`, et la clé `session_id` est unique dans la table.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
// Consommateur de production à venir : `../../acp/relay.sdd` — `../../api/acp_agents.sdd` `Exposes`.
#[allow(dead_code)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
