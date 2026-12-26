use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

/// Choix d'agents d'un utilisateur (`vanyline_agent_choices`) : l'agent choisi pour chaque
/// emplacement (`config`, `home`, `project`, `sandbox`), globalement ou pour un projet donné.
/// Contrat : `./agent_choices.sdd`. `Must not` : jamais exposée par le CRUD générique de
/// miryad-core ni par MCP — seules les routes de `../api/agent_choices.rs` l'écrivent.
/// Schéma : `../../migration/m20261227_000001_create_vanyline_agent_choices.sdd`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DeriveEntityModel)]
#[sea_orm(table_name = "vanyline_agent_choices")]
pub struct Model {
    /// Clé primaire, auto-incrémentée.
    #[sea_orm(primary_key)]
    pub id: i32,
    /// Sujet OIDC de l'utilisateur (texte, comme `miryad_users.subject`).
    pub subject: String,
    /// Nom du projet du choix ; chaîne vide : défaut de l'utilisateur
    /// (`../api/agent_choices.sdd` `Exposes`).
    pub project: String,
    /// Emplacement visé : `config`, `home`, `project` ou `sandbox`.
    pub slot: String,
    /// Nom de l'agent choisi.
    pub agent: String,
}

/// Aucune relation `SeaORM` déclarée : les accès sont des filtres explicites. L'unicité
/// (`subject`, `project`, `slot`) est portée par l'index unique de la migration, pas par une
/// relation.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
