//! Source du toolset de la sandbox — contrat : `./sandbox_toolset.sdd`.
//!
//! Texte seul, aucune dépendance à `lymaille` : chaque hôte (`app`, CLI)
//! construit son `Toolset` sous son propre nom autour de ces constantes.

/// Nom de la capacité (le rôle MCP) que le toolset déclare en dépendance.
pub const SANDBOX_DEPENDENCY: &str = "sandbox";
/// Semver du contrat des fonctions exposées (`./sandbox_toolset.sdd`
/// `Exposes`) : `"1.2.0"` (ajout de `specdd`, tâche 0.2.0 ; `1.1.0` : ajout de
/// `view_image`).
pub const SANDBOX_TOOLSET_VERSION: &str = "1.2.0";
/// Description du toolset — non blanche (une description blanche est refusée
/// à la construction d'un `Toolset` lymaille).
pub const SANDBOX_TOOLSET_DESCRIPTION: &str =
    "Agit sur la sandbox de l'utilisateur : fichiers, commandes, symboles LSP et santé du code.";
/// Source Rhai du toolset : une fonction `fn` par outil du `tools/list` de la
/// sandbox, chacune documentée — `include_str!` de `./sandbox_toolset.rhai`.
pub const SANDBOX_TOOLSET_SOURCE: &str = include_str!("./sandbox_toolset.rhai");
/// Source du skill `sandbox` : texte brut avec son en-tête `---`, que
/// l'hôte passe à `lymaille::Skill::parse` — `include_str!` de
/// `./sandbox_skill.md`. Ce module n'a aucune dépendance à `lymaille`.
pub const SANDBOX_SKILL_SOURCE: &str = include_str!("./sandbox_skill.md");
