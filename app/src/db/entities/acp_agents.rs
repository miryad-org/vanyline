use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

/// Déclaration d'un agent ACP externe appartenant à un utilisateur
/// (`vanyline_acp_agents`). Contrat : `../../api/acp_agents.sdd`.
///
/// Les colonnes `args` et `env` sont des valeurs JSON ; leurs formes sont validées à
/// l'écriture par les routes de `../../api/acp_agents.rs`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DeriveEntityModel)]
#[sea_orm(table_name = "vanyline_acp_agents")]
pub struct Model {
    /// Clé primaire auto-incrémentée de la déclaration.
    #[sea_orm(primary_key)]
    pub id: i32,
    /// Sujet OIDC de l'utilisateur propriétaire.
    pub subject: String,
    /// Nom de la déclaration, unique pour ce sujet.
    pub name: String,
    /// Commande exécutée dans la sandbox, sans shell.
    pub command: String,
    /// Arguments JSON de la commande.
    pub args: serde_json::Value,
    /// Variables d'environnement JSON non secrètes.
    pub env: serde_json::Value,
    /// Indicateur de conservation des outils natifs de l'agent.
    pub native_tools: bool,
}

/// Aucune relation `SeaORM` : les accès sont des filtres explicites et l'unicité
/// `(subject, name)` est portée par l'index unique de la migration.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
