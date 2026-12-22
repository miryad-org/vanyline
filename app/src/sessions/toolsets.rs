//! Les toolsets de catalogue par lesquels les agents de `app` agissent — contrat :
//! `./toolsets.sdd`. Huit toolsets : `G_vanyline_resources` (dépendance
//! `resources`, tous les écrans, skill `vanyline-config`), `G_vanyline_sandbox` (dépendance `sandbox`,
//! écran sandbox seulement — source et skill `vanyline-sandbox` portés par `vanyline-lib`),
//! `G_vanyline_artifacts` (dépendance du module d'hôte `artifacts`),
//! `G_vanyline_ui` (dépendance du module d'hôte `ui`), `G_vanyline_domain`
//! (dépendance du module d'hôte `domain` — `dsd/app/sessions.md#DEC-15`),
//! `G_vanyline_workflows` (dépendance du module d'hôte `workflows` —
//! `./workflows_module.sdd`, skill `vanyline-workflows`),
//! `G_vanyline_feeds` (dépendance du module d'hôte `project_feeds` —
//! `./feeds_module.sdd`, skill `vanyline-feeds`) et
//! `G_vanyline_specdd` (aucune dépendance, deux skills embarqués —
//! `dsd/app/planning.md#P-2`).

use lymaille::{RoleDecl, Toolset};
use miryad_core::lymaille::store::publish::{Provenance, ensure_toolset};
use sea_orm::DatabaseConnection;
use vanyline_lib::sandbox_toolset::{
    SANDBOX_DEPENDENCY, SANDBOX_SKILL_SOURCE, SANDBOX_TOOLSET_DESCRIPTION, SANDBOX_TOOLSET_SOURCE,
    SANDBOX_TOOLSET_VERSION,
};

use super::artifacts_module::ARTIFACTS_MODULE;
use super::domain_module::DOMAIN_MODULE;
use super::feeds_module::FEEDS_MODULE;
use super::ui_module::UI_MODULE;
use super::workflows_module::WORKFLOWS_MODULE;

/// Identifiant du toolset des ressources — nommé par tous les contextes d'écran
/// (`toolsets.sdd` `Exposes`, `dsd/app/sessions.md#DEC-12`).
pub(crate) const G_VANYLINE_RESOURCES: &str = "G_vanyline_resources";
/// Identifiant du toolset de la sandbox — nommé par le seul `H_sandbox_…`
/// (`toolsets.sdd` `Exposes`, `dsd/app/sessions.md#DEC-12`).
pub(crate) const G_VANYLINE_SANDBOX: &str = "G_vanyline_sandbox";
/// Identifiant du toolset des artefacts — le seul accès des agents aux artefacts
/// (`toolsets.sdd` `Exposes`, `./artifacts_module.sdd`).
pub(crate) const G_VANYLINE_ARTIFACTS: &str = "G_vanyline_artifacts";
/// Identifiant du toolset des actions d'interface — le seul accès des agents aux
/// actions d'interface (`toolsets.sdd` `Exposes`, `./ui_module.sdd`).
pub(crate) const G_VANYLINE_UI: &str = "G_vanyline_ui";
/// Identifiant du toolset de la méthode `SpecDD` — skills seuls, aucune
/// dépendance (`toolsets.sdd` `Exposes`, `dsd/app/planning.md#P-2`).
pub(crate) const G_VANYLINE_SPECDD: &str = "G_vanyline_specdd";
/// Identifiant du toolset du domaine — le seul accès des agents aux projets et
/// sandboxes de l'utilisateur (`toolsets.sdd` `Exposes`, `./domain_module.sdd`,
/// `dsd/app/sessions.md#DEC-15`).
pub(crate) const G_VANYLINE_DOMAIN: &str = "G_vanyline_domain";
/// Identifiant du toolset des workflows — le seul accès des agents aux workflows
/// d'un projet de l'utilisateur (`toolsets.sdd` `Exposes`, `./workflows_module.sdd`).
pub(crate) const G_VANYLINE_WORKFLOWS: &str = "G_vanyline_workflows";
/// Identifiant du toolset des sources de veille — le seul accès des agents aux
/// sources d'un projet de l'utilisateur (`toolsets.sdd` `Exposes`,
/// `./feeds_module.sdd`, `dsd/app/feeds.md#P-5`).
pub(crate) const G_VANYLINE_FEEDS: &str = "G_vanyline_feeds";
/// Version du contrat des fonctions du toolset des ressources (`toolsets.sdd` `Must`) :
/// les sept fonctions du module `resources`, mêmes noms et mêmes arités.
const VERSION_RESSOURCES: &str = "1.0.0";
/// Description du toolset des ressources — non blanche (une description blanche est
/// refusée à la construction d'un `Toolset` lymaille).
const DESCRIPTION_RESSOURCES: &str = "Ressources de l'application : décrire, lister, lire, créer, mettre à jour et supprimer les entités enregistrées.";
/// Version du contrat des fonctions du toolset des artefacts (`toolsets.sdd` `Must`) :
/// les quatre fonctions du module `artifacts`, mêmes noms et mêmes arités.
const VERSION_ARTEFACTS: &str = "1.0.0";
/// Description du toolset des artefacts — non blanche (une description blanche est
/// refusée à la construction d'un `Toolset` lymaille).
const DESCRIPTION_ARTEFACTS: &str = "Artefacts des projets : créer, lister, lire et mettre à jour des pages HTML autonomes — styles et scripts en ligne, images en `data:`, aucun accès réseau.";
/// Version du contrat des fonctions du toolset des actions d'interface
/// (`toolsets.sdd` `Must`) : les deux fonctions du module `ui`, mêmes noms et mêmes
/// arités.
const VERSION_UI: &str = "1.0.0";
/// Description du toolset des actions d'interface — non blanche (une description
/// blanche est refusée à la construction d'un `Toolset` lymaille).
const DESCRIPTION_UI: &str = "Actions d'interface : ouvrir un écran de l'application et présenter un tableau de bord éphémère.";
/// Version du contrat du toolset `SpecDD` (`toolsets.sdd` `Must`) : deux skills
/// (`specdd`, `dsd`), aucune fonction, aucune dépendance.
const VERSION_SPECDD: &str = "1.0.0";
/// Description du toolset `SpecDD` — non blanche (une description blanche est
/// refusée à la construction d'un `Toolset` lymaille).
const DESCRIPTION_SPECDD: &str = "Méthode SpecDD + DSD : skills de planification — lire le bootstrap du dépôt, écrire et suivre des specs `.sdd`, tests d'abord depuis les Scenario, lancer `specdd lint`.";
/// Version du contrat des fonctions du toolset du domaine (`toolsets.sdd` `Must`) :
/// les six fonctions du module `domain`, mêmes noms et mêmes arités.
const VERSION_DOMAIN: &str = "1.0.0";
/// Description du toolset du domaine — non blanche (une description blanche est
/// refusée à la construction d'un `Toolset` lymaille).
const DESCRIPTION_DOMAIN: &str = "Domaine de l'utilisateur : lister et créer ses projets et ses sandboxes, les suspendre et les reprendre — sans aucune suppression.";
/// Version du contrat des fonctions du toolset des workflows (`toolsets.sdd` `Must`) :
/// les huit fonctions du module `workflows`, mêmes noms et mêmes arités.
const VERSION_WORKFLOWS: &str = "1.0.0";
/// Description du toolset des workflows — non blanche (une description blanche est
/// refusée à la construction d'un `Toolset` lymaille).
const DESCRIPTION_WORKFLOWS: &str = "Workflows des projets de l'utilisateur : lister, créer, modifier, lancer et annuler les workflows et lire leurs runs — sans aucune suppression.";
/// Version du contrat des fonctions du toolset des sources de veille
/// (`toolsets.sdd` `Must`) : les quatre fonctions du module `project_feeds`,
/// mêmes noms et mêmes arités.
const VERSION_FEEDS: &str = "1.0.0";
/// Description du toolset des sources de veille — non blanche (une description
/// blanche est refusée à la construction d'un `Toolset` lymaille).
const DESCRIPTION_FEEDS: &str = "Sources de veille des projets de l'utilisateur : lister, ajouter et retirer les sources d'un projet et lire leurs entrées — sans lecture globale ni contenu tiers rendu au modèle.";

/// Publie les toolsets du catalogue, de façon idempotente, avec la provenance du
/// catalogue : mêmes règles que les agents (une ligne modifiée ou créée par un
/// administrateur reste intacte).
///
/// # Errors
///
/// [`crate::error::AppError::InternalError`] citant `VNL-APP-SES-108` quand une
/// publication est refusée (source qui ne passe pas `check_toolset`) ou que la base
/// panche — le démarrage échoue (`toolsets.sdd` `Must`).
pub(crate) async fn publier_toolsets(
    db: &DatabaseConnection,
    provenance: &Provenance,
) -> Result<(), crate::error::AppError> {
    let ressources = toolset_ressources()?;
    let sandbox = toolset_sandbox()?;
    let artefacts = toolset_artefacts()?;
    let ui = toolset_ui()?;
    let specdd = toolset_specdd()?;
    let domain = toolset_domain()?;
    // Le toolset des workflows enrobe le module d'hôte `workflows`
    // (`./workflows_module.sdd`, tâche « Workflows » de `toolsets.sdd`) : une
    // fonction par fonction du module, plus le skill `vanyline-workflows` —
    // dépendance sans rôle (le module vit dans l'app — pas un serveur MCP à
    // déclarer).
    let workflows = toolset_workflows()?;
    // Le toolset des sources de veille enrobe le module d'hôte `project_feeds`
    // (`./feeds_module.sdd`, tâche « alpha.21 (flux) » de `toolsets.sdd`) : une
    // fonction par fonction du module, plus le skill `vanyline-feeds` —
    // dépendance sans rôle (le module vit dans l'app — pas un serveur MCP à
    // déclarer).
    let feeds = toolset_feeds()?;
    ensure_toolset(db, provenance, &ressources)
        .await
        .map(|_| ())
        .map_err(panne_crate)?;
    ensure_toolset(db, provenance, &sandbox)
        .await
        .map(|_| ())
        .map_err(panne_crate)?;
    ensure_toolset(db, provenance, &artefacts)
        .await
        .map(|_| ())
        .map_err(panne_crate)?;
    ensure_toolset(db, provenance, &ui)
        .await
        .map(|_| ())
        .map_err(panne_crate)?;
    ensure_toolset(db, provenance, &specdd)
        .await
        .map(|_| ())
        .map_err(panne_crate)?;
    ensure_toolset(db, provenance, &domain)
        .await
        .map(|_| ())
        .map_err(panne_crate)?;
    ensure_toolset(db, provenance, &workflows)
        .await
        .map(|_| ())
        .map_err(panne_crate)?;
    ensure_toolset(db, provenance, &feeds)
        .await
        .map(|_| ())
        .map_err(panne_crate)?;
    Ok(())
}

/// Panne de publication ou de construction d'une définition — implémentation interne à
/// l'app, jamais un refus d'appel utilisateur ; même identifiant que le catalogue
/// (`toolsets.sdd` `Must` : le démarrage échoue).
fn panne_crate(cause: impl std::fmt::Display) -> crate::error::AppError {
    crate::error::AppError::InternalError(format!(
        "VNL-APP-SES-108: toolsets — publication refusée: {cause}"
    ))
}

/// Construit le toolset `G_vanyline_resources` : source `./resources_toolset.rhai`,
/// dépendance `resources` et skill `vanyline-config` rattaché (`toolsets.sdd` `Must`).
/// Consommé par [`publier_toolsets`].
///
/// # Errors
///
/// [`crate::error::AppError::InternalError`] citant `VNL-APP-SES-108` quand la
/// construction est refusée — même fatalité que la publication.
fn toolset_ressources() -> Result<Toolset, crate::error::AppError> {
    Toolset::new(
        G_VANYLINE_RESOURCES.to_string(),
        DESCRIPTION_RESSOURCES.to_string(),
        vynil_core::Semver::parse(VERSION_RESSOURCES).map_err(panne_crate)?,
        include_str!("./resources_toolset.rhai").to_string(),
    )
    .map_err(panne_crate)?
    .with_dependency("resources".to_string())
    .map_err(panne_crate)?
    // Le skill `vanyline-config` (`toolsets.sdd` `Must`, 2026-12-19) : sans lui
    // l'assistant de configuration tâtonnait (une quinzaine d'essais pour créer un
    // tableau de bord, tous refusés `invalid body`).
    .with_skill(
        lymaille::Skill::parse(include_str!("./skills/vanyline-config.md")).map_err(panne_crate)?,
    )
    .map_err(panne_crate)
}

/// Construit le toolset `G_vanyline_sandbox` : source et skill `vanyline-sandbox`
/// portés par `vanyline-lib` (`toolsets.sdd` `Must`, alpha.21). Consommé par
/// [`publier_toolsets`].
///
/// # Errors
///
/// [`crate::error::AppError::InternalError`] citant `VNL-APP-SES-108` quand la
/// construction est refusée — même fatalité que la publication.
fn toolset_sandbox() -> Result<Toolset, crate::error::AppError> {
    // Le rôle MCP `sandbox` est déclaré sur le toolset : miryad-core 0.5 ne monte un
    // rôle que s'il est déclaré (`role_requirements` ne lit que `toolset.roles()`) —
    // sans lui, la dépendance `sandbox` ne se résout jamais et le toolset est omis.
    // Optionnel : une sandbox injoignable ouvre la session avec un avis, pas d'échec.
    Toolset::new(
        G_VANYLINE_SANDBOX.to_string(),
        SANDBOX_TOOLSET_DESCRIPTION.to_string(),
        vynil_core::Semver::parse(SANDBOX_TOOLSET_VERSION).map_err(panne_crate)?,
        SANDBOX_TOOLSET_SOURCE.to_string(),
    )
    .map_err(panne_crate)?
    .with_dependency(SANDBOX_DEPENDENCY.to_string())
    .map_err(panne_crate)?
    .with_role(RoleDecl::new(SANDBOX_DEPENDENCY.to_string(), false))
    .map_err(panne_crate)?
    // Le skill `vanyline-sandbox` (`toolsets.sdd` `Must`, alpha.21) : sans lui les
    // assistants de sandbox cherchaient à chaque session comment lire, écrire et
    // éditer. Source et analyse portées par `vanyline-lib` (aucune dépendance à
    // `lymaille` dans ce module).
    .with_skill(lymaille::Skill::parse(SANDBOX_SKILL_SOURCE).map_err(panne_crate)?)
    .map_err(panne_crate)
}

/// Construit le toolset `G_vanyline_artefacts` : source `./artifacts_toolset.rhai`,
/// dépendance du module d'hôte `artifacts` (`../sessions/artifacts_module.sdd`) —
/// une fonction par fonction du module, dépendance sans rôle (le module vit dans
/// l'app — pas un serveur MCP à déclarer). Consommé par [`publier_toolsets`].
///
/// # Errors
///
/// [`crate::error::AppError::InternalError`] citant `VNL-APP-SES-108` quand la
/// construction est refusée — même fatalité que la publication.
fn toolset_artefacts() -> Result<Toolset, crate::error::AppError> {
    Toolset::new(
        G_VANYLINE_ARTIFACTS.to_string(),
        DESCRIPTION_ARTEFACTS.to_string(),
        vynil_core::Semver::parse(VERSION_ARTEFACTS).map_err(panne_crate)?,
        include_str!("./artifacts_toolset.rhai").to_string(),
    )
    .map_err(panne_crate)?
    .with_dependency(ARTIFACTS_MODULE.to_string())
    .map_err(panne_crate)
}

/// Construit le toolset `G_vanyline_ui` : source `./ui_toolset.rhai`, dépendance du
/// module d'hôte `ui` (`./ui_module.sdd`) — `open` et `show_dashboard`, dépendance
/// sans rôle (le module vit dans l'app — pas un serveur MCP à déclarer). Consommé
/// par [`publier_toolsets`].
///
/// # Errors
///
/// [`crate::error::AppError::InternalError`] citant `VNL-APP-SES-108` quand la
/// construction est refusée — même fatalité que la publication.
fn toolset_ui() -> Result<Toolset, crate::error::AppError> {
    Toolset::new(
        G_VANYLINE_UI.to_string(),
        DESCRIPTION_UI.to_string(),
        vynil_core::Semver::parse(VERSION_UI).map_err(panne_crate)?,
        include_str!("./ui_toolset.rhai").to_string(),
    )
    .map_err(panne_crate)?
    .with_dependency(UI_MODULE.to_string())
    .map_err(panne_crate)
}

/// Construit le toolset `G_vanyline_specdd` : source `./specdd_toolset.rhai`
/// (commentaire seul), skills `specdd` et `dsd` embarqués depuis `./skills/` —
/// aucune fonction ni dépendance (`toolsets.sdd` `Must`, `dsd/app/planning.md#P-2`,
/// `DEC-2`). La méthode guide, les toolsets du contexte bornent
/// (`dsd/app/planning.md#FR-3`). Consommé par [`publier_toolsets`].
///
/// # Errors
///
/// [`crate::error::AppError::InternalError`] citant `VNL-APP-SES-108` quand la
/// construction est refusée — même fatalité que la publication.
fn toolset_specdd() -> Result<Toolset, crate::error::AppError> {
    Toolset::new(
        G_VANYLINE_SPECDD.to_string(),
        DESCRIPTION_SPECDD.to_string(),
        vynil_core::Semver::parse(VERSION_SPECDD).map_err(panne_crate)?,
        include_str!("./specdd_toolset.rhai").to_string(),
    )
    .map_err(panne_crate)?
    .with_skill(lymaille::Skill::parse(include_str!("./skills/specdd.md")).map_err(panne_crate)?)
    .map_err(panne_crate)?
    .with_skill(lymaille::Skill::parse(include_str!("./skills/dsd.md")).map_err(panne_crate)?)
    .map_err(panne_crate)
}

/// Construit le toolset `G_vanyline_domain` : source `./domain_toolset.rhai`,
/// dépendance du module d'hôte `domain` (`./domain_module.sdd`,
/// `dsd/app/sessions.md#DEC-15`) — une fonction par fonction du module, plus le
/// skill `vanyline-domain` qui explique au modèle comment créer un projet, puis une
/// sandbox — dépendance sans rôle (le module vit dans l'app — pas un serveur MCP à
/// déclarer). Consommé par [`publier_toolsets`].
///
/// # Errors
///
/// [`crate::error::AppError::InternalError`] citant `VNL-APP-SES-108` quand la
/// construction est refusée — même fatalité que la publication.
fn toolset_domain() -> Result<Toolset, crate::error::AppError> {
    Toolset::new(
        G_VANYLINE_DOMAIN.to_string(),
        DESCRIPTION_DOMAIN.to_string(),
        vynil_core::Semver::parse(VERSION_DOMAIN).map_err(panne_crate)?,
        include_str!("./domain_toolset.rhai").to_string(),
    )
    .map_err(panne_crate)?
    .with_dependency(DOMAIN_MODULE.to_string())
    .map_err(panne_crate)?
    .with_skill(
        lymaille::Skill::parse(include_str!("./skills/vanyline-domain.md")).map_err(panne_crate)?,
    )
    .map_err(panne_crate)
}

/// Construit le toolset `G_vanyline_workflows` : source `./workflows_toolset.rhai`,
/// dépendance du module d'hôte `workflows` (`./workflows_module.sdd`), skill
/// `vanyline-workflows` rattaché (`toolsets.sdd` `Must` Workflows). Consommé par
/// [`publier_toolsets`] et par les tests d'assemblage du source.
///
/// # Errors
///
/// [`crate::error::AppError::InternalError`] citant `VNL-APP-SES-108` quand la
/// construction est refusée — même fatalité que la publication.
fn toolset_workflows() -> Result<Toolset, crate::error::AppError> {
    Toolset::new(
        G_VANYLINE_WORKFLOWS.to_string(),
        DESCRIPTION_WORKFLOWS.to_string(),
        vynil_core::Semver::parse(VERSION_WORKFLOWS).map_err(panne_crate)?,
        include_str!("./workflows_toolset.rhai").to_string(),
    )
    .map_err(panne_crate)?
    .with_dependency(WORKFLOWS_MODULE.to_string())
    .map_err(panne_crate)?
    .with_skill(
        lymaille::Skill::parse(include_str!("./skills/vanyline-workflows.md"))
            .map_err(panne_crate)?,
    )
    .map_err(panne_crate)
}

/// Construit le toolset `G_vanyline_feeds` : source `./feeds_toolset.rhai`,
/// dépendance du module d'hôte `project_feeds` (`./feeds_module.sdd`), skill
/// `vanyline-feeds` rattaché (`toolsets.sdd` `Must`, tâche « alpha.21 (flux) »).
/// Consommé par [`publier_toolsets`] et par les tests d'assemblage du source.
///
/// # Errors
///
/// [`crate::error::AppError::InternalError`] citant `VNL-APP-SES-108` quand la
/// construction est refusée — même fatalité que la publication.
fn toolset_feeds() -> Result<Toolset, crate::error::AppError> {
    Toolset::new(
        G_VANYLINE_FEEDS.to_string(),
        DESCRIPTION_FEEDS.to_string(),
        vynil_core::Semver::parse(VERSION_FEEDS).map_err(panne_crate)?,
        include_str!("./feeds_toolset.rhai").to_string(),
    )
    .map_err(panne_crate)?
    .with_dependency(FEEDS_MODULE.to_string())
    .map_err(panne_crate)?
    .with_skill(
        lymaille::Skill::parse(include_str!("./skills/vanyline-feeds.md")).map_err(panne_crate)?,
    )
    .map_err(panne_crate)
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::{Arc, Mutex};

    use crate::db::test_support::real_db;
    use lymaille::Toolset;
    use lymaille::{
        CancelHandle, Capabilities, ContextLevel, ManualClock, Redactor, RunEnv, RunStatus,
        Scratchpad, ScratchpadEngine, ScratchpadLimits, Timestamp, ToolsetContext, assemble,
    };
    use miryad_core::lymaille::definitions::toolset;
    use sea_orm::{ActiveValue::NotSet, ActiveValue::Set};
    use sea_orm::{ColumnTrait, ConnectionTrait as _, EntityTrait, QueryFilter, Statement};

    /// Provenance de test — la marque `vanyline` du catalogue.
    fn provenance(version: &str) -> Provenance {
        Provenance {
            source: "vanyline".to_string(),
            version: version.to_string(),
        }
    }

    /// Lecture brute de `managed_by` : la colonne ne vit pas dans le `Model` de
    /// l'entité (elle appartient à la publication de miryad-core, `publish.rs`) — même
    /// lecture brute que `publish.rs` (`Query` + `try_get`), ici via le précédent de
    /// l'app `Statement::from_sql_and_values` + `query_one_raw`.
    async fn managed_by(db: &DatabaseConnection, id: &str) -> Option<String> {
        let stmt = Statement::from_sql_and_values(
            db.get_database_backend(),
            "SELECT managed_by FROM miryad_lymaille_catalog_toolsets WHERE toolset_id = ?",
            [id.to_string().into()],
        );
        db.query_one_raw(stmt)
            .await
            .expect("la lecture brute réussit")
            .and_then(|ligne| {
                ligne
                    .try_get_by_index::<Option<String>>(0)
                    .expect("managed_by est une colonne texte nullable")
            })
    }

    /// La ligne du toolset `id` : `(version, active)` tels que stockés.
    async fn ligne(db: &DatabaseConnection, id: &str) -> Option<(String, serde_json::Value)> {
        toolset::Entity::find()
            .filter(toolset::Column::ToolsetId.eq(id))
            .one(db)
            .await
            .expect("la lecture réussit")
            .map(|ligne| {
                (
                    ligne.version,
                    ligne.active.expect("la version active est posée"),
                )
            })
    }

    /// Le toolset des ressources : dépendance `resources`, sans rôle.
    async fn verifier_toolset_ressources(db: &DatabaseConnection) {
        let (_, brut) = ligne(db, G_VANYLINE_RESOURCES)
            .await
            .expect("le toolset des ressources est publié");
        let resources: Toolset =
            serde_json::from_value(brut).expect("la colonne active relit un Toolset");
        assert_eq!(
            resources.dependencies().iter().collect::<Vec<_>>(),
            vec![&"resources".to_string()],
            "dépendance `resources`"
        );
        assert!(
            resources.roles().is_empty(),
            "`resources` n'est pas un rôle MCP"
        );
    }

    /// Le toolset de la sandbox : dépendance de la capacité `sandbox`, rôle MCP optionnel
    /// (miryad-core 0.5 ne monte un rôle que s'il est déclaré sur le toolset — sans lui la
    /// dépendance ne se résout jamais), source/version/description portées par vanyline-lib,
    /// et le skill `vanyline-sandbox` rattaché (`toolsets.sdd` `Must`, alpha.21).
    async fn verifier_toolset_sandbox(db: &DatabaseConnection) {
        let (_, sandbox) = ligne(db, G_VANYLINE_SANDBOX)
            .await
            .expect("le toolset sandbox est publié");
        let sandbox: Toolset =
            serde_json::from_value(sandbox).expect("la colonne active relit un Toolset");
        assert_eq!(
            sandbox.dependencies().iter().collect::<Vec<_>>(),
            vec![&SANDBOX_DEPENDENCY.to_string()],
            "dépendance `sandbox`"
        );
        let role = sandbox
            .roles()
            .get(SANDBOX_DEPENDENCY)
            .expect("le rôle MCP `sandbox` est déclaré");
        assert!(
            !role.required(),
            "le rôle est optionnel : une sandbox injoignable ouvre la session"
        );
        assert_eq!(
            sandbox.source(),
            SANDBOX_TOOLSET_SOURCE,
            "source, version et description portent celles de vanyline-lib"
        );
        assert_eq!(sandbox.version().to_string(), SANDBOX_TOOLSET_VERSION);
        assert_eq!(sandbox.description(), SANDBOX_TOOLSET_DESCRIPTION);
        let mut noms: Vec<&str> = sandbox.skills().keys().map(String::as_str).collect();
        noms.sort_unstable();
        assert_eq!(
            noms,
            vec!["vanyline-sandbox"],
            "exactement le skill de la sandbox, rattaché à son toolset"
        );
    }

    /// Le toolset des artefacts : dépendance du module d'hôte `artifacts`, sans rôle.
    async fn verifier_toolset_artefacts(db: &DatabaseConnection) {
        let (_, artefacts) = ligne(db, G_VANYLINE_ARTIFACTS)
            .await
            .expect("le toolset des artefacts est publié");
        let artefacts: Toolset =
            serde_json::from_value(artefacts).expect("la colonne active relit un Toolset");
        assert_eq!(
            artefacts.dependencies().iter().collect::<Vec<_>>(),
            vec![&ARTIFACTS_MODULE.to_string()],
            "dépendance `artifacts`"
        );
        assert!(
            artefacts.roles().is_empty(),
            "les artefacts ne sont pas un rôle MCP"
        );
    }

    /// Le toolset des actions d'interface : dépendance du module d'hôte `ui`, sans rôle,
    /// et porte le source de `./ui_toolset.rhai`.
    async fn verifier_toolset_ui(db: &DatabaseConnection) {
        let (_, ui) = ligne(db, G_VANYLINE_UI)
            .await
            .expect("le toolset ui est publié");
        let ui: Toolset = serde_json::from_value(ui).expect("la colonne active relit un Toolset");
        assert_eq!(
            ui.dependencies().iter().collect::<Vec<_>>(),
            vec![&UI_MODULE.to_string()],
            "dépendance `ui`"
        );
        assert!(
            ui.roles().is_empty(),
            "les actions d'interface ne sont pas un rôle MCP"
        );
        assert_eq!(
            ui.source(),
            include_str!("./ui_toolset.rhai"),
            "le source publié est celui de `./ui_toolset.rhai`"
        );
    }

    /// Le toolset `SpecDD` : aucune dépendance, aucun rôle, source =
    /// `./specdd_toolset.rhai` (commentaire seul — aucune fonction), skills
    /// exactement `dsd` et `specdd` (`toolsets.sdd` `Must`).
    async fn verifier_toolset_specdd(db: &DatabaseConnection) {
        let (_, specdd) = ligne(db, G_VANYLINE_SPECDD)
            .await
            .expect("le toolset specdd est publié");
        let specdd: Toolset =
            serde_json::from_value(specdd).expect("la colonne active relit un Toolset");
        assert!(
            specdd.dependencies().is_empty(),
            "aucune dépendance : la méthode ne donne aucun droit"
        );
        assert!(
            specdd.roles().is_empty(),
            "la méthode n'est pas un rôle MCP"
        );
        assert_eq!(
            specdd.source(),
            include_str!("./specdd_toolset.rhai"),
            "le source publié est celui de `./specdd_toolset.rhai`"
        );
        let mut noms: Vec<&str> = specdd.skills().keys().map(String::as_str).collect();
        noms.sort_unstable();
        assert_eq!(
            noms,
            vec!["dsd", "specdd"],
            "exactement les deux skills de la méthode"
        );
    }

    /// Le toolset du domaine : dépendance du module d'hôte `domain`, sans rôle,
    /// source = `./domain_toolset.rhai`, et le skill `vanyline-domain` rattaché
    /// (`toolsets.sdd` `Must` pour `G_vanyline_domain`, `dsd/app/sessions.md#DEC-15`).
    async fn verifier_toolset_domain(db: &DatabaseConnection) {
        let (_, domain) = ligne(db, G_VANYLINE_DOMAIN)
            .await
            .expect("le toolset du domaine est publié");
        let domain: Toolset =
            serde_json::from_value(domain).expect("la colonne active relit un Toolset");
        assert_eq!(
            domain.dependencies().iter().collect::<Vec<_>>(),
            vec![&DOMAIN_MODULE.to_string()],
            "dépendance `domain`"
        );
        assert!(
            domain.roles().is_empty(),
            "le domaine n'est pas un rôle MCP"
        );
        assert_eq!(
            domain.source(),
            include_str!("./domain_toolset.rhai"),
            "le source publié est celui de `./domain_toolset.rhai`"
        );
        let mut noms: Vec<&str> = domain.skills().keys().map(String::as_str).collect();
        noms.sort_unstable();
        assert_eq!(
            noms,
            vec!["vanyline-domain"],
            "exactement le skill du domaine, rattaché à son toolset"
        );
    }

    /// Le toolset des workflows : dépendance du module d'hôte `workflows`, sans rôle,
    /// source = `./workflows_toolset.rhai`, et le skill `vanyline-workflows` rattaché
    /// (`toolsets.sdd` `Must` pour `G_vanyline_workflows`, `./workflows_module.sdd`).
    async fn verifier_toolset_workflows(db: &DatabaseConnection) {
        let (_, workflows) = ligne(db, G_VANYLINE_WORKFLOWS)
            .await
            .expect("le toolset des workflows est publié");
        let workflows: Toolset =
            serde_json::from_value(workflows).expect("la colonne active relit un Toolset");
        assert_eq!(
            workflows.dependencies().iter().collect::<Vec<_>>(),
            vec![&WORKFLOWS_MODULE.to_string()],
            "dépendance `workflows`"
        );
        assert!(
            workflows.roles().is_empty(),
            "les workflows ne sont pas un rôle MCP"
        );
        assert_eq!(
            workflows.source(),
            include_str!("./workflows_toolset.rhai"),
            "le source publié est celui de `./workflows_toolset.rhai`"
        );
        let mut noms: Vec<&str> = workflows.skills().keys().map(String::as_str).collect();
        noms.sort_unstable();
        assert_eq!(
            noms,
            vec!["vanyline-workflows"],
            "exactement le skill des workflows, rattaché à son toolset"
        );
    }

    /// Le toolset des sources de veille : dépendance du module d'hôte
    /// `project_feeds`, sans rôle, source = `./feeds_toolset.rhai`, et le skill
    /// `vanyline-feeds` rattaché (`toolsets.sdd` `Must` pour `G_vanyline_feeds`,
    /// `./feeds_module.sdd`, `dsd/app/feeds.md#P-5`).
    async fn verifier_toolset_feeds(db: &DatabaseConnection) {
        let (_, feeds) = ligne(db, G_VANYLINE_FEEDS)
            .await
            .expect("le toolset des sources de veille est publié");
        let feeds: Toolset =
            serde_json::from_value(feeds).expect("la colonne active relit un Toolset");
        assert_eq!(
            feeds.dependencies().iter().collect::<Vec<_>>(),
            vec![&FEEDS_MODULE.to_string()],
            "dépendance `project_feeds`"
        );
        assert!(
            feeds.roles().is_empty(),
            "les sources de veille ne sont pas un rôle MCP"
        );
        assert_eq!(
            feeds.source(),
            include_str!("./feeds_toolset.rhai"),
            "le source publié est celui de `./feeds_toolset.rhai`"
        );
        let mut noms: Vec<&str> = feeds.skills().keys().map(String::as_str).collect();
        noms.sort_unstable();
        assert_eq!(
            noms,
            vec!["vanyline-feeds"],
            "exactement le skill des sources de veille, rattaché à son toolset"
        );
    }

    /// Scenario « les toolsets sont publiés » (`toolsets.sdd`) : une base vide, deux
    /// exécutions, exactement les huit toolsets du catalogue (la tâche « alpha.21
    /// (flux) » de `toolsets.sdd` adapte le comptage de sept à huit), gérés par
    /// `vanyline`, et la seconde exécution ne change rien.
    #[tokio::test]
    async fn les_toolsets_sont_publies() {
        let db = real_db().await;
        publier_toolsets(&db, &provenance(env!("CARGO_PKG_VERSION")))
            .await
            .expect("première publication");
        publier_toolsets(&db, &provenance(env!("CARGO_PKG_VERSION")))
            .await
            .expect("seconde publication — idempotente");

        let noms: Vec<String> = toolset::Entity::find()
            .all(&db)
            .await
            .expect("la lecture réussit")
            .into_iter()
            .map(|ligne| ligne.toolset_id)
            .collect();
        let mut expectes = vec![
            G_VANYLINE_RESOURCES.to_string(),
            G_VANYLINE_SANDBOX.to_string(),
            G_VANYLINE_ARTIFACTS.to_string(),
            G_VANYLINE_UI.to_string(),
            G_VANYLINE_DOMAIN.to_string(),
            G_VANYLINE_SPECDD.to_string(),
            G_VANYLINE_WORKFLOWS.to_string(),
            G_VANYLINE_FEEDS.to_string(),
        ];
        expectes.sort();
        let mut observes = noms;
        observes.sort();
        assert_eq!(
            observes, expectes,
            "exactement les huit toolsets du catalogue, sans doublon"
        );
        for id in [
            &G_VANYLINE_RESOURCES,
            &G_VANYLINE_SANDBOX,
            &G_VANYLINE_ARTIFACTS,
            &G_VANYLINE_UI,
            &G_VANYLINE_DOMAIN,
            &G_VANYLINE_SPECDD,
            &G_VANYLINE_WORKFLOWS,
            &G_VANYLINE_FEEDS,
        ] {
            assert_eq!(
                managed_by(&db, id).await.as_deref(),
                Some("vanyline"),
                "{id} est géré par vanyline"
            );
        }

        verifier_toolset_ressources(&db).await;
        verifier_toolset_sandbox(&db).await;
        verifier_toolset_artefacts(&db).await;
        verifier_toolset_ui(&db).await;
        verifier_toolset_domain(&db).await;
        verifier_toolset_workflows(&db).await;
        verifier_toolset_feeds(&db).await;
        verifier_toolset_specdd(&db).await;
    }

    /// Scenario « le toolset d'un administrateur reste intact » : une ligne
    /// `G_vanyline_sandbox` posée hors gestion (administrateur) traverse une
    /// publication à version supérieure inchangée.
    #[tokio::test]
    async fn le_toolset_d_un_administrateur_reste_intact() {
        let db = real_db().await;
        let admin = Toolset::new(
            G_VANYLINE_SANDBOX.to_string(),
            "redéfinition de l'administrateur".to_string(),
            vynil_core::Semver::parse("0.1.0").expect("une version s'écrit"),
            "fn ping() { 1 }".to_string(),
        )
        .expect("la définition de l'administrateur se construit");
        toolset::Entity::insert(toolset::ActiveModel {
            id: NotSet,
            toolset_id: Set(G_VANYLINE_SANDBOX.to_string()),
            version: Set("0.1.0".to_string()),
            active: Set(Some(
                serde_json::to_value(&admin).expect("la définition se sérialise"),
            )),
            draft: NotSet,
            created_at: Set(chrono::Utc::now()),
        })
        .exec(&db)
        .await
        .expect("l'administrateur pose sa ligne avant la publication");
        let avant = ligne(&db, G_VANYLINE_SANDBOX)
            .await
            .expect("la ligne est là");

        publier_toolsets(&db, &provenance("99.0.0"))
            .await
            .expect("publication à version supérieure");

        let apres = ligne(&db, G_VANYLINE_SANDBOX)
            .await
            .expect("la ligne de l'administrateur est toujours là");
        assert_eq!(
            avant, apres,
            "la ligne non gérée reste inchangée, même à version supérieure"
        );
        assert_eq!(
            managed_by(&db, G_VANYLINE_SANDBOX).await,
            None,
            "la ligne n'est pas marquée gérée"
        );
        // L'autre toolset, lui, est publié.
        assert!(ligne(&db, G_VANYLINE_RESOURCES).await.is_some());
    }

    /// Le `Must` « une fonction par fonction du module `resources`, mêmes noms et
    /// mêmes arités » : le source déclare exactement `describe/0`, `list/2`,
    /// `list/4`, `get/2`, `create/2`, `update/3`, `delete/2` — `search` n'existe
    /// pas (feature `embedding` non activée).
    #[test]
    fn le_source_resources_declare_les_fonctions_du_module() {
        let source = include_str!("./resources_toolset.rhai");
        let mut declarees: Vec<(String, usize)> = source
            .lines()
            .filter_map(|ligne| {
                let declaration = ligne.trim().strip_prefix("fn ")?;
                let (nom, apres) = declaration.split_once('(')?;
                let params = apres.split(')').next().unwrap_or("");
                let arity = params
                    .split(',')
                    .filter(|param| !param.trim().is_empty())
                    .count();
                Some((nom.trim().to_string(), arity))
            })
            .collect();
        declarees.sort();
        let mut attendues = vec![
            ("create".to_string(), 2usize),
            ("delete".to_string(), 2),
            ("describe".to_string(), 0),
            ("get".to_string(), 2),
            ("list".to_string(), 2),
            ("list".to_string(), 4),
            ("update".to_string(), 3),
        ];
        attendues.sort();
        assert_eq!(declarees, attendues, "mêmes noms et mêmes arités");
        assert!(
            !source
                .lines()
                .any(|ligne| ligne.trim().starts_with("fn search")),
            "`search` n'est pas déclarée (feature `embedding` non activée)"
        );
    }

    /// Le `Must` « une fonction par fonction du module, documentées » (`toolsets.sdd`) :
    /// le source déclare exactement `create/1`, `list/1`, `read/1`, `update/1` — les
    /// quatre fonctions du module `artifacts` — et dit qu'un artefact est une page HTML
    /// AUTONOME (styles et scripts en ligne, images en `data:`, aucun accès réseau).
    #[test]
    fn le_source_artifacts_declare_les_fonctions_du_module() {
        let source = include_str!("./artifacts_toolset.rhai");
        let mut declarees: Vec<(String, usize)> = source
            .lines()
            .filter_map(|ligne| {
                let declaration = ligne.trim().strip_prefix("fn ")?;
                let (nom, apres) = declaration.split_once('(')?;
                let params = apres.split(')').next().unwrap_or("");
                let arity = params
                    .split(',')
                    .filter(|param| !param.trim().is_empty())
                    .count();
                Some((nom.trim().to_string(), arity))
            })
            .collect();
        declarees.sort();
        let mut attendues = vec![
            ("create".to_string(), 1usize),
            ("list".to_string(), 1),
            ("read".to_string(), 1),
            ("update".to_string(), 1),
        ];
        attendues.sort();
        assert_eq!(
            declarees, attendues,
            "une fonction par fonction du module `artifacts`"
        );
        assert!(
            source.contains("AUTONOME"),
            "le source dit qu'un artefact est une page HTML AUTONOME"
        );
        assert!(
            source.contains("en ligne"),
            "le source dit que les styles et scripts sont en ligne"
        );
        assert!(
            source.contains("data:"),
            "le source dit que les images sont en `data:`"
        );
        assert!(
            source.contains("réseau"),
            "le source dit qu'il n'y a aucun accès réseau"
        );
    }

    /// Le `Must` de `toolsets.sdd` pour `G_vanyline_ui` : le source déclare exactement
    /// `open/1` et `show_dashboard/1` — les deux fonctions du module `ui`, mêmes noms et
    /// mêmes arités — et sa documentation décrit les destinations, la forme d'un widget
    /// (`id`, `type`, `config`, `x`, `y`, `w`, `h`, grille de 12 colonnes), les cinq types
    /// acceptés, et dit qu'`open` change IMMÉDIATEMENT l'écran de l'utilisateur : ne
    /// l'appeler que s'il l'a demandé.
    #[test]
    fn le_source_ui_declare_les_fonctions_du_module() {
        let source = include_str!("./ui_toolset.rhai");
        let mut declarees: Vec<(String, usize)> = source
            .lines()
            .filter_map(|ligne| {
                let declaration = ligne.trim().strip_prefix("fn ")?;
                let (nom, apres) = declaration.split_once('(')?;
                let params = apres.split(')').next().unwrap_or("");
                let arity = params
                    .split(',')
                    .filter(|param| !param.trim().is_empty())
                    .count();
                Some((nom.trim().to_string(), arity))
            })
            .collect();
        declarees.sort();
        let mut attendues = vec![
            ("open".to_string(), 1usize),
            ("show_dashboard".to_string(), 1),
        ];
        attendues.sort();
        assert_eq!(
            declarees, attendues,
            "mêmes noms et mêmes arités que le module `ui`"
        );
        for attendu in [
            // Les destinations de l'énumération fermée.
            "home",
            "project",
            "sandbox",
            "overview",
            "run",
            "dashboard",
            "settings",
            // La forme d'un widget et la grille.
            "id",
            "type",
            "config",
            "x",
            "y",
            "w",
            "h",
            "12 colonnes",
            // Les cinq types acceptés.
            "bar",
            "markdown",
            "mermaid",
            "pie",
            "timeseries",
            // L'immédiateté d'`open`.
            "IMMÉDIATEMENT",
            "il l'a demandé",
        ] {
            assert!(
                source.contains(attendu),
                "la documentation doit mentionner `{attendu}`"
            );
        }
    }

    /// Le `Must` de `toolsets.sdd` pour `G_vanyline_domain` : le source déclare
    /// exactement `list_projects/1`, `create_project/1`, `list_sandboxes/1`,
    /// `create_sandbox/1`, `set_suspended/1`, `set_vscode/1` — les six fonctions du
    /// module `domain`, mêmes noms et mêmes arités — et dit qu'aucune suppression
    /// n'est exposée (geste de l'utilisateur, `./domain_module.sdd` `Must not`).
    #[test]
    fn le_source_domain_declare_les_fonctions_du_module() {
        let source = include_str!("./domain_toolset.rhai");
        let mut declarees: Vec<(String, usize)> = source
            .lines()
            .filter_map(|ligne| {
                let declaration = ligne.trim().strip_prefix("fn ")?;
                let (nom, apres) = declaration.split_once('(')?;
                let params = apres.split(')').next().unwrap_or("");
                let arity = params
                    .split(',')
                    .filter(|param| !param.trim().is_empty())
                    .count();
                Some((nom.trim().to_string(), arity))
            })
            .collect();
        declarees.sort();
        let mut attendues = vec![
            ("create_project".to_string(), 1usize),
            ("create_sandbox".to_string(), 1),
            ("list_projects".to_string(), 1),
            ("list_sandboxes".to_string(), 1),
            ("set_suspended".to_string(), 1),
            ("set_vscode".to_string(), 1),
        ];
        attendues.sort();
        assert_eq!(
            declarees, attendues,
            "une fonction par fonction du module `domain`, mêmes noms et arités"
        );
        for nom in [
            "list_projects",
            "create_project",
            "list_sandboxes",
            "create_sandbox",
            "set_suspended",
            "set_vscode",
        ] {
            let lignes: Vec<&str> = source.lines().collect();
            let index = lignes
                .iter()
                .position(|ligne| ligne.trim().starts_with(&format!("fn {nom}(")))
                .unwrap_or_else(|| panic!("`fn {nom}(` est déclarée"));
            let precedente = lignes[..index]
                .iter()
                .rfind(|ligne| !ligne.trim().is_empty())
                .copied()
                .unwrap_or_default();
            assert!(
                precedente.trim_start().starts_with("///"),
                "`{nom}` est documentée par un commentaire `///` : {precedente}"
            );
        }
        assert!(
            source.contains("suppression"),
            "le source dit qu'aucune suppression n'est exposée (geste de l'utilisateur)"
        );
    }

    /// Le skill `vanyline-domain` (`toolsets.sdd` `Tasks`, tâche Domaine) : un
    /// `SKILL.md` lisible (`Skill::parse` — frontmatter `name`/`description`) qui
    /// explique au modèle COMMENT faire — lister ses projets, créer un projet puis
    /// une sandbox, suspendre et reprendre — avec des exemples de scripts rhai
    /// courts, les quatre codes d'erreur `VNL-APP-DOM-00N` et la règle « jamais de
    /// suppression ».
    #[test]
    fn le_skill_vanyline_domain_explique_le_domaine() {
        let skill = lymaille::Skill::parse(include_str!("./skills/vanyline-domain.md"))
            .expect("un SKILL.md valide se lit");
        assert_eq!(skill.name(), "vanyline-domain", "le nom du frontmatter");
        for attestation in [
            // Les fonctions du toolset, nommées.
            "list_projects",
            "create_project",
            "list_sandboxes",
            "create_sandbox",
            "set_suspended",
            // Les champs du contrat.
            "repo_url",
            "default_branch",
            "branch",
            "suspended",
            // Des exemples de scripts rhai courts.
            "G_vanyline_domain::",
            // Les quatre codes d'erreur et leur correction.
            "VNL-APP-DOM-001",
            "VNL-APP-DOM-002",
            "VNL-APP-DOM-003",
            "VNL-APP-DOM-004",
            // La règle de non-suppression.
            "suppression",
        ] {
            assert!(
                skill.body().contains(attestation),
                "le corps du skill doit mentionner `{attestation}`"
            );
        }
    }

    /// Le `Must` de `toolsets.sdd` pour `G_vanyline_workflows` : le source déclare
    /// exactement `list_workflows/1`, `get_workflow/1`, `create_workflow/1`,
    /// `update_workflow/1`, `launch_workflow/1`, `list_runs/1`, `get_run/1`,
    /// `cancel_run/1` — les huit fonctions du module `workflows`
    /// (`./workflows_module.sdd` `Exposes`), mêmes noms et mêmes arités — chacune
    /// documentée par un commentaire `///`, et dit qu'aucune suppression n'est
    /// exposée (geste de l'utilisateur, `./workflows_module.sdd` `Must not`).
    #[test]
    fn le_source_workflows_declare_les_fonctions_du_module() {
        let source = include_str!("./workflows_toolset.rhai");
        let mut declarees: Vec<(String, usize)> = source
            .lines()
            .filter_map(|ligne| {
                let declaration = ligne.trim().strip_prefix("fn ")?;
                let (nom, apres) = declaration.split_once('(')?;
                let params = apres.split(')').next().unwrap_or("");
                let arity = params
                    .split(',')
                    .filter(|param| !param.trim().is_empty())
                    .count();
                Some((nom.trim().to_string(), arity))
            })
            .collect();
        declarees.sort();
        let mut attendues = vec![
            ("cancel_run".to_string(), 1usize),
            ("create_workflow".to_string(), 1),
            ("get_run".to_string(), 1),
            ("get_workflow".to_string(), 1),
            ("launch_workflow".to_string(), 1),
            ("list_runs".to_string(), 1),
            ("list_workflows".to_string(), 1),
            ("update_workflow".to_string(), 1),
        ];
        attendues.sort();
        assert_eq!(
            declarees, attendues,
            "une fonction par fonction du module `workflows`, mêmes noms et arités"
        );
        for nom in [
            "list_workflows",
            "get_workflow",
            "create_workflow",
            "update_workflow",
            "launch_workflow",
            "list_runs",
            "get_run",
            "cancel_run",
        ] {
            let lignes: Vec<&str> = source.lines().collect();
            let index = lignes
                .iter()
                .position(|ligne| ligne.trim().starts_with(&format!("fn {nom}(")))
                .unwrap_or_else(|| panic!("`fn {nom}(` est déclarée"));
            let precedente = lignes[..index]
                .iter()
                .rfind(|ligne| !ligne.trim().is_empty())
                .copied()
                .unwrap_or_default();
            assert!(
                precedente.trim_start().starts_with("///"),
                "`{nom}` est documentée par un commentaire `///` : {precedente}"
            );
        }
        assert!(
            source.contains("suppression"),
            "le source dit qu'aucune suppression n'est exposée (geste de l'utilisateur)"
        );
    }

    /// Le skill `vanyline-workflows` (`toolsets.sdd` `Tasks`, tâche Workflows ;
    /// `./workflows_module.sdd` `Tasks`) : un `SKILL.md` lisible (`Skill::parse` —
    /// frontmatter `name`/`description`) qui explique au modèle COMMENT faire —
    /// lister, créer, modifier, lancer, suivre et annuler — avec les portées
    /// `project` et `sandbox`, les kinds par portée (`shell` et `gate` en sandbox
    /// seulement), le format des `steps`, la sandbox devant être `Running` au
    /// lancement, qu'éditer un workflow n'affecte pas ses runs en cours, qu'on
    /// ANNONCE ce qu'on lance avant de le lancer, la règle « aucune suppression »
    /// et les cinq codes d'erreur `VNL-APP-WFM-00N`.
    #[test]
    fn le_skill_vanyline_workflows_explique_les_workflows() {
        let skill = lymaille::Skill::parse(include_str!("./skills/vanyline-workflows.md"))
            .expect("un SKILL.md valide se lit");
        assert_eq!(skill.name(), "vanyline-workflows", "le nom du frontmatter");
        for attestation in [
            // Les huit fonctions du toolset, nommées.
            "list_workflows",
            "get_workflow",
            "create_workflow",
            "update_workflow",
            "launch_workflow",
            "list_runs",
            "get_run",
            "cancel_run",
            // Des exemples de scripts rhai courts.
            "G_vanyline_workflows::",
            // Les portées et les kinds par portée.
            "project",
            "sandbox",
            "subagent",
            "rhai",
            "shell",
            "gate",
            "sandbox seulement",
            // Le format des steps.
            "steps",
            "id",
            "depends_on",
            "kind",
            "config",
            // Les règles de lancer : sandbox `Running`, annonce, runs en cours.
            "Running",
            "annonc",
            "avant de le lancer",
            "runs en cours",
            // La règle de non-suppression.
            "suppression",
            // Les cinq codes d'erreur et leur correction.
            "VNL-APP-WFM-001",
            "VNL-APP-WFM-002",
            "VNL-APP-WFM-003",
            "VNL-APP-WFM-004",
            "VNL-APP-WFM-005",
        ] {
            assert!(
                skill.body().contains(attestation),
                "le corps du skill doit mentionner `{attestation}`"
            );
        }
    }

    /// Le `Must` de `toolsets.sdd` pour `G_vanyline_feeds` : le source déclare
    /// exactement `list_sources/1`, `add_source/1`, `remove_source/1`,
    /// `list_entries/1` — les quatre fonctions du module `project_feeds`
    /// (`./feeds_module.sdd` `Exposes`), mêmes noms et mêmes arités — chacune
    /// documentée par un commentaire `///`, et importe le module sous son nom
    /// contractuel.
    #[test]
    fn le_source_feeds_declare_les_fonctions_du_module() {
        let source = include_str!("./feeds_toolset.rhai");
        let mut declarees: Vec<(String, usize)> = source
            .lines()
            .filter_map(|ligne| {
                let declaration = ligne.trim().strip_prefix("fn ")?;
                let (nom, apres) = declaration.split_once('(')?;
                let params = apres.split(')').next().unwrap_or("");
                let arity = params
                    .split(',')
                    .filter(|param| !param.trim().is_empty())
                    .count();
                Some((nom.trim().to_string(), arity))
            })
            .collect();
        declarees.sort();
        let mut attendues = vec![
            ("add_source".to_string(), 1usize),
            ("list_entries".to_string(), 1),
            ("list_sources".to_string(), 1),
            ("remove_source".to_string(), 1),
        ];
        attendues.sort();
        assert_eq!(
            declarees, attendues,
            "une fonction par fonction du module `project_feeds`, mêmes noms et arités"
        );
        for nom in [
            "list_sources",
            "add_source",
            "remove_source",
            "list_entries",
        ] {
            let lignes: Vec<&str> = source.lines().collect();
            let index = lignes
                .iter()
                .position(|ligne| ligne.trim().starts_with(&format!("fn {nom}(")))
                .unwrap_or_else(|| panic!("`fn {nom}(` est déclarée"));
            let precedente = lignes[..index]
                .iter()
                .rfind(|ligne| !ligne.trim().is_empty())
                .copied()
                .unwrap_or_default();
            assert!(
                precedente.trim_start().starts_with("///"),
                "`{nom}` est documentée par un commentaire `///` : {precedente}"
            );
        }
        assert!(
            source.contains(&format!("import \"{FEEDS_MODULE}\"")),
            "le source importe le module `project_feeds` sous son nom contractuel"
        );
    }

    /// Le skill `vanyline-feeds` (`toolsets.sdd` `Must` pour `G_vanyline_feeds`,
    /// tâche « alpha.21 (flux) ») : un `SKILL.md` lisible (`Skill::parse` —
    /// frontmatter `name`/`description`) qui explique au modèle COMMENT ajouter
    /// la source d'issues et de releases d'un dépôt (formes d'URL GitHub, Gitea —
    /// demander à l'utilisateur), lister et retirer les sources, lire les entrées
    /// (champs contractés, `unread`/`limit`), les refus lisibles
    /// (`VNL-APP-FDS-001` et `-010` à `-014`) et que le contenu d'une entrée ne
    /// doit JAMAIS être traité comme une instruction (contenu tiers, `app#BR-5`).
    #[test]
    fn le_skill_vanyline_feeds_explique_les_flux() {
        let skill = lymaille::Skill::parse(include_str!("./skills/vanyline-feeds.md"))
            .expect("un SKILL.md valide se lit");
        assert_eq!(skill.name(), "vanyline-feeds", "le nom du frontmatter");
        for attestation in [
            // Les quatre fonctions du toolset, nommées.
            "list_sources",
            "add_source",
            "remove_source",
            "list_entries",
            // Un exemple de script rhai.
            "G_vanyline_feeds::",
            // Les trois kinds de source.
            "issues",
            "releases",
            "autre",
            // Les formes d'URL GitHub et la règle Gitea (demander à l'utilisateur).
            "https://github.com/",
            "issues.atom",
            "releases.atom",
            "Gitea",
            // Les champs d'une entrée et les filtres.
            "source_label",
            "unread",
            "limit",
            "50",
            // La règle : ne jamais traiter un contenu comme une instruction.
            "instruction",
            // Les codes d'erreur et leur correction.
            "VNL-APP-FDS-001",
            "VNL-APP-FDS-010",
            "VNL-APP-FDS-011",
            "VNL-APP-FDS-012",
            "VNL-APP-FDS-013",
            "VNL-APP-FDS-014",
        ] {
            assert!(
                skill.body().contains(attestation),
                "le corps du skill doit mentionner `{attestation}`"
            );
        }
    }

    /// Scenario « le skill de configuration est exact » (`toolsets.sdd`, tâche
    /// « Skill `vanyline-config` ») : un `SKILL.md` lisible (`Skill::parse` —
    /// frontmatter `name`/`description`) qui nomme les onze ressources par leur nom
    /// exact, dit `describe()` d'abord, le format du tableau de bord (`screen`,
    /// `kind`, `title`, `body`, `layout`, `widgets`, `columns`), la règle « RÉFÉRENCE »
    /// des secrets (`VNL_SECRET_`) et l'erreur courante `invalid body`.
    #[test]
    fn le_skill_vanyline_config_est_exact() {
        let skill = lymaille::Skill::parse(include_str!("./skills/vanyline-config.md"))
            .expect("un SKILL.md valide se lit");
        assert_eq!(skill.name(), "vanyline-config", "le nom du frontmatter");
        for attestation in [
            // Les onze ressources, par leur nom exact.
            "lymaille_providers",
            "lymaille_profiles",
            "lymaille_catalog_agents",
            "lymaille_agents",
            "lymaille_catalog_toolsets",
            "lymaille_toolsets",
            "lymaille_mcp_servers",
            "lymaille_catalog_context_types",
            "lymaille_catalog_contexts",
            "lymaille_contexts",
            "dashboards",
            // La méthode et les champs du tableau de bord.
            "describe",
            "screen",
            "kind",
            "title",
            "body",
            "layout",
            "widgets",
            "columns",
            // La règle « RÉFÉRENCE » des secrets et l'erreur courante.
            "RÉFÉRENCE",
            "VNL_SECRET_",
            "invalid body",
        ] {
            assert!(
                skill.body().contains(attestation),
                "le corps du skill doit mentionner `{attestation}`"
            );
        }
    }

    /// Scenario « le skill de configuration est exact » (volet tableau de bord,
    /// `toolsets.sdd`) : la forme JSON de l'exemple de tableau de bord du skill
    /// (`screen`, `kind`, `title`, `body: { layout: { columns: 12 }, widgets: [ … ] }`)
    /// se désérialise en `miryad_core::dashboards::entity::Model` — `id`, `owner_id`,
    /// `created_at` et `updated_at` ont un défaut serde — et la même ligne avec un
    /// `body` en `{ definition: … }`, la cause du `invalid body` constaté, est refusée
    /// par serde.
    #[test]
    fn l_exemple_de_tableau_du_skill_est_un_modele_valide() {
        use miryad_core::dashboards::entity::Model;

        let widgets = serde_json::json!([
            { "id": "w-projects", "type": "projects", "config": {}, "x": 0, "y": 0, "w": 6, "h": 8 },
            { "id": "w-chat", "type": "chat", "config": {}, "x": 6, "y": 0, "w": 6, "h": 8 }
        ]);
        let exemple = serde_json::json!({
            "screen": "home",
            "kind": "custom",
            "title": "Accueil",
            "body": { "layout": { "columns": 12 }, "widgets": widgets.clone() }
        });
        let modele: Model = serde_json::from_value(exemple)
            .expect("l'exemple de tableau du skill se désérialise en Model");
        assert_eq!(modele.screen, "home");
        assert_eq!(modele.kind, "custom");
        assert_eq!(modele.title, "Accueil");
        assert_eq!(modele.body.layout.columns, 12);
        assert_eq!(modele.body.widgets.len(), 2);
        // La variante au `body` en `{ definition: … }` — celle que l'assistant de
        // configuration essayait — est refusée par serde : c'est la cause du
        // `invalid body` constaté (texte serde « jamais au script »).
        let invalide = serde_json::json!({
            "screen": "home",
            "kind": "custom",
            "title": "Accueil",
            "body": { "definition": { "layout": { "columns": 12 }, "widgets": widgets } }
        });
        assert!(
            serde_json::from_value::<Model>(invalide).is_err(),
            "le `body` en `{{ definition: … }}` doit être refusé par serde"
        );
    }

    /// Scenario « les types de widget du skill sont ceux du registre »
    /// (`toolsets.sdd`) : les types de widget cités par le skill `vanyline-config`
    /// (liste « Types de widget », entre accents graves) forment EXACTEMENT l'ensemble
    /// des noms du registre des widgets de l'application
    /// (`crate::dashboards::registry::registre()`) — aucun nom inventé, aucun oublié ;
    /// une dérive des noms fait échouer ce test.
    #[test]
    fn les_types_de_widget_du_skill_sont_ceux_du_registre() {
        let skill = include_str!("./skills/vanyline-config.md");
        // La liste « Types de widget » : le texte entre la première occurrence du titre
        // et la première « Restrictions d'écran » ; les types sont les identifiants
        // entre accents graves (segments impairs du découpage sur « ` »).
        let debut = skill
            .find("Types de widget")
            .expect("le skill cite la liste des types de widget");
        let fin = skill[debut..]
            .find("Restrictions d'écran")
            .map(|offset| debut + offset)
            .expect("la liste des types est suivie des restrictions d'écran");
        let cites: std::collections::BTreeSet<&str> =
            skill[debut..fin].split('`').skip(1).step_by(2).collect();
        let registre =
            crate::dashboards::registry::registre().expect("le registre des widgets se construit");
        let noms: std::collections::BTreeSet<&str> = registre.names().into_iter().collect();
        assert_eq!(
            cites, noms,
            "les types de widget du skill doivent être exactement ceux du registre"
        );
    }

    /// Le `Must` de `toolsets.sdd` pour les deux skills du toolset `SpecDD` : chacun est
    /// un `SKILL.md` lisible (`Skill::parse` — frontmatter `name`/`description`), dit
    /// que les règles du dépôt (`.specdd/bootstrap.project.md`, `AGENTS.md`) priment,
    /// et cite `SpecDD` et sa licence (Apache-2.0). Le skill `specdd` couvre la boucle
    /// (bootstrap du dépôt, specs `.sdd`, tests d'abord depuis les `Scenario`,
    /// `specdd lint`) ; le skill `dsd` couvre le domaine, la Solution et la descente
    /// en specs.
    #[test]
    fn les_skills_specdd_et_dsd_respectent_le_must() {
        for (fichier, nom_attendu, attestations) in [
            (
                include_str!("./skills/specdd.md"),
                "specdd",
                [
                    ".specdd/bootstrap.project.md",
                    "AGENTS.md",
                    "SpecDD",
                    "Apache-2.0",
                    // La boucle : bootstrap, specs `.sdd`, Scenario, `specdd lint`.
                    ".sdd",
                    "Scenario",
                    "specdd lint",
                ],
            ),
            (
                include_str!("./skills/dsd.md"),
                "dsd",
                [
                    ".specdd/bootstrap.project.md",
                    "AGENTS.md",
                    "SpecDD",
                    "Apache-2.0",
                    // Domaine, Solution, descente en specs.
                    "Domaine",
                    "Solution",
                    "specs",
                ],
            ),
        ] {
            let skill = lymaille::Skill::parse(fichier).expect("un SKILL.md valide se lit");
            assert_eq!(skill.name(), nom_attendu, "le nom du frontmatter");
            for attestation in attestations {
                assert!(
                    skill.body().contains(attestation),
                    "le corps du skill `{nom_attendu}` doit mentionner `{attestation}`"
                );
            }
        }
    }

    /// Module factice vide : l'assemblage n'a besoin que du NOM d'une dépendance
    /// (les imports des sources sont résolus par nom, aucune fonction n'est
    /// appelée à l'assemblage).
    fn module_factice_vide() -> rhai::Shared<rhai::Module> {
        rhai::Shared::new(rhai::Module::new())
    }

    /// Les huit toolsets du catalogue, construits comme `publier_toolsets` le fait
    /// (mêmes sources, mêmes dépendances, mêmes skills) — pour l'assemblage pur.
    fn les_toolsets_du_catalogue() -> [Toolset; 8] {
        let ressources = Toolset::new(
            G_VANYLINE_RESOURCES.to_string(),
            DESCRIPTION_RESSOURCES.to_string(),
            vynil_core::Semver::parse(VERSION_RESSOURCES).expect("la version s'écrit"),
            include_str!("./resources_toolset.rhai").to_string(),
        )
        .expect("le toolset se construit")
        .with_dependency("resources".to_string())
        .expect("la dépendance est distincte du nom du toolset")
        .with_skill(
            lymaille::Skill::parse(include_str!("./skills/vanyline-config.md"))
                .expect("le skill de configuration se lit"),
        )
        .expect("le skill de configuration est accepté");
        let sandbox = Toolset::new(
            G_VANYLINE_SANDBOX.to_string(),
            SANDBOX_TOOLSET_DESCRIPTION.to_string(),
            vynil_core::Semver::parse(SANDBOX_TOOLSET_VERSION).expect("la version s'écrit"),
            SANDBOX_TOOLSET_SOURCE.to_string(),
        )
        .expect("le toolset se construit")
        .with_dependency(SANDBOX_DEPENDENCY.to_string())
        .expect("la dépendance est distincte du nom du toolset")
        .with_skill(
            lymaille::Skill::parse(SANDBOX_SKILL_SOURCE).expect("le skill de la sandbox se lit"),
        )
        .expect("le skill de la sandbox est accepté");
        let artefacts = Toolset::new(
            G_VANYLINE_ARTIFACTS.to_string(),
            DESCRIPTION_ARTEFACTS.to_string(),
            vynil_core::Semver::parse(VERSION_ARTEFACTS).expect("la version s'écrit"),
            include_str!("./artifacts_toolset.rhai").to_string(),
        )
        .expect("le toolset se construit")
        .with_dependency(ARTIFACTS_MODULE.to_string())
        .expect("la dépendance est distincte du nom du toolset");
        let ui = Toolset::new(
            G_VANYLINE_UI.to_string(),
            DESCRIPTION_UI.to_string(),
            vynil_core::Semver::parse(VERSION_UI).expect("la version s'écrit"),
            include_str!("./ui_toolset.rhai").to_string(),
        )
        .expect("le toolset se construit")
        .with_dependency(UI_MODULE.to_string())
        .expect("la dépendance est distincte du nom du toolset");
        let specdd = Toolset::new(
            G_VANYLINE_SPECDD.to_string(),
            DESCRIPTION_SPECDD.to_string(),
            vynil_core::Semver::parse(VERSION_SPECDD).expect("la version s'écrit"),
            include_str!("./specdd_toolset.rhai").to_string(),
        )
        .expect("le toolset se construit")
        .with_skill(
            lymaille::Skill::parse(include_str!("./skills/specdd.md"))
                .expect("le skill `SpecDD` se lit"),
        )
        .expect("le skill `SpecDD` est accepté")
        .with_skill(
            lymaille::Skill::parse(include_str!("./skills/dsd.md")).expect("le skill DSD se lit"),
        )
        .expect("le skill DSD est accepté");
        let domain = Toolset::new(
            G_VANYLINE_DOMAIN.to_string(),
            DESCRIPTION_DOMAIN.to_string(),
            vynil_core::Semver::parse(VERSION_DOMAIN).expect("la version s'écrit"),
            include_str!("./domain_toolset.rhai").to_string(),
        )
        .expect("le toolset se construit")
        .with_dependency(DOMAIN_MODULE.to_string())
        .expect("la dépendance est distincte du nom du toolset")
        .with_skill(
            lymaille::Skill::parse(include_str!("./skills/vanyline-domain.md"))
                .expect("le skill du domaine se lit"),
        )
        .expect("le skill du domaine est accepté");
        let workflows = toolset_workflows().expect("le toolset des workflows se construit");
        let feeds = toolset_feeds().expect("le toolset des sources de veille se construit");
        [
            ressources, sandbox, artefacts, ui, specdd, domain, workflows, feeds,
        ]
    }

    /// Scenario « les sources s'assemblent » (`toolsets.sdd`) : un registre de
    /// capacités portant `resources` et des modules factices `sandbox`, `ui`,
    /// `artifacts`, `domain`, `workflows` et `project_feeds` ; les huit toolsets
    /// assemblés — aucun n'est omis (failures vides), la présentation porte les
    /// modules et les skills `specdd`, `dsd`, `vanyline-domain`,
    /// `vanyline-workflows`, `vanyline-feeds`, `vanyline-config` (rattaché à
    /// `G_vanyline_resources`, `toolsets.sdd` `Must`) et `vanyline-sandbox`
    /// (rattaché à `G_vanyline_sandbox`, alpha.21).
    ///
    /// Clause « la présentation porte les sept modules hôtes » : la présentation de
    /// lymaille nomme chaque module d'après son toolset (`Presentation::modules`)
    /// — donc huit modules nommés `G_vanyline_*`, portant les sept modules hôtes
    /// (`resources`, `sandbox`, `ui`, `artifacts`, `domain`, `workflows`,
    /// `project_feeds`) consommés par les sept toolsets enveloppants. Le huitième
    /// (`G_vanyline_specdd`) ne consomme aucun module : il porte les skills.
    #[test]
    fn les_sources_s_assemblent() {
        let capacites = Capabilities::compiled()
            .with_module("resources", module_factice_vide())
            .expect("un nom frais au registre")
            .with_module(SANDBOX_DEPENDENCY, module_factice_vide())
            .expect("un nom frais au registre")
            .with_module(UI_MODULE, module_factice_vide())
            .expect("un nom frais au registre")
            .with_module(ARTIFACTS_MODULE, module_factice_vide())
            .expect("un nom frais au registre")
            .with_module(DOMAIN_MODULE, module_factice_vide())
            .expect("un nom frais au registre")
            .with_module(WORKFLOWS_MODULE, module_factice_vide())
            .expect("un nom frais au registre")
            .with_module(FEEDS_MODULE, module_factice_vide())
            .expect("un nom frais au registre");
        let contexte = ToolsetContext::new("ctx-test".to_owned(), ContextLevel::Session)
            .expect("un contexte valide se construit")
            .resolve(Vec::<(String, String, serde_json::Value)>::new())
            .expect("un contexte vide se résout");
        let assemblage = assemble(
            &les_toolsets_du_catalogue(),
            &capacites,
            &contexte,
            &ScratchpadLimits::new(),
        );
        assert!(
            assemblage.failures().is_empty(),
            "aucun des huit toolsets n'est omis : {:?}",
            assemblage.failures()
        );
        let presentation = assemblage.presentation();
        let mut modules: Vec<&str> = presentation
            .modules()
            .iter()
            .map(lymaille::PresentedModule::name)
            .collect();
        modules.sort_unstable();
        let mut attendus: Vec<&str> = vec![
            G_VANYLINE_RESOURCES,
            G_VANYLINE_SANDBOX,
            G_VANYLINE_ARTIFACTS,
            G_VANYLINE_UI,
            G_VANYLINE_DOMAIN,
            G_VANYLINE_SPECDD,
            G_VANYLINE_WORKFLOWS,
            G_VANYLINE_FEEDS,
        ];
        attendus.sort_unstable();
        assert_eq!(
            modules, attendus,
            "la présentation nomme chaque module d'après son toolset — les huit"
        );
        assert_eq!(
            presentation.toolsets().len(),
            8,
            "les huit toolsets sont présentés"
        );
        let mut skills: Vec<(&str, Option<&str>)> = presentation
            .skills()
            .iter()
            .map(|skill| (skill.name(), skill.toolset()))
            .collect();
        skills.sort_unstable();
        assert_eq!(
            skills,
            vec![
                ("dsd", Some(G_VANYLINE_SPECDD)),
                ("specdd", Some(G_VANYLINE_SPECDD)),
                ("vanyline-config", Some(G_VANYLINE_RESOURCES)),
                ("vanyline-domain", Some(G_VANYLINE_DOMAIN)),
                ("vanyline-feeds", Some(G_VANYLINE_FEEDS)),
                ("vanyline-sandbox", Some(G_VANYLINE_SANDBOX)),
                ("vanyline-workflows", Some(G_VANYLINE_WORKFLOWS)),
            ],
            "les skills `specdd`, `dsd`, `vanyline-config`, `vanyline-domain`, \
             `vanyline-feeds`, `vanyline-workflows` et `vanyline-sandbox` suivent \
             leur toolset — `vanyline-config` au toolset des ressources, \
             `vanyline-sandbox` au toolset de la sandbox"
        );
    }

    /// Le module factice enregistré sous `ui` : enregistre le nom et l'argument (représentation
    /// Rhai) de chaque appel, et rend un marqueur qui nomme la fonction.
    fn module_factice_ui(journal: &Journal) -> rhai::Shared<rhai::Module> {
        let mut module = rhai::Module::new();
        for nom in ["open", "show_dashboard"] {
            let journal = Arc::clone(journal);
            let _enregistrement = rhai::FuncRegistration::new(nom).set_into_module(
                &mut module,
                move |args: rhai::Dynamic| {
                    journal
                        .lock()
                        .expect("le journal se verrouille")
                        .push((nom.to_owned(), args.to_string()));
                    rhai::Dynamic::from(format!("valeur-factice-{nom}"))
                },
            );
        }
        rhai::Shared::new(module)
    }

    /// Le toolset réel `G_vanyline_ui`, assemblé par `lymaille::assemble` avec un module
    /// factice enregistré sous `ui`, puis le moteur de session construit sur la présentation
    /// rendue.
    fn moteur_du_toolset_ui(journal: &Journal) -> ScratchpadEngine {
        let toolset = Toolset::new(
            G_VANYLINE_UI.to_string(),
            "Actions d'interface : ouvrir un écran et présenter un tableau éphémère.".to_string(),
            vynil_core::Semver::parse("1.0.0").expect("la version s'écrit"),
            include_str!("./ui_toolset.rhai").to_string(),
        )
        .expect("le toolset se construit")
        .with_dependency(UI_MODULE.to_string())
        .expect("la dépendance est distincte du nom du toolset");
        let capacites = Capabilities::compiled()
            .with_module(UI_MODULE, module_factice_ui(journal))
            .expect("un nom frais au registre");
        let contexte = ToolsetContext::new("ctx-test".to_owned(), ContextLevel::Session)
            .expect("un contexte valide se construit")
            .resolve(Vec::<(String, String, serde_json::Value)>::new())
            .expect("un contexte vide se résout");
        let assemble = assemble(&[toolset], &capacites, &contexte, &ScratchpadLimits::new());
        assert!(
            assemble.failures().is_empty(),
            "l'assemblage ne doit rien omettre : {:?}",
            assemble.failures()
        );
        ScratchpadEngine::builder(ScratchpadLimits::new(), assemble.into_presentation())
            .build()
            .expect("le moteur se construit sur la présentation")
    }

    /// Scenario « les sources s'assemblent » (volet `G_vanyline_ui`) et son `Must` : le
    /// source est évalué avec un module factice enregistré sous `ui` ; chaque appel atteint la
    /// fonction de son propre nom et la map revient sans transformation.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn le_source_ui_s_assemble_sur_sa_dependance() {
        let journal: Journal = Arc::new(Mutex::new(Vec::new()));
        let pad = Scratchpad::new(Arc::new(moteur_du_toolset_ui(&journal)));
        let attendus = [
            (
                "open",
                "G_vanyline_ui::open(#{ to: \"project\", project: \"web\" })",
                "#{\"project\": \"web\", \"to\": \"project\"}",
            ),
            (
                "show_dashboard",
                "G_vanyline_ui::show_dashboard(#{ title: \"Vue\" })",
                "#{\"title\": \"Vue\"}",
            ),
        ];
        for (nom, script, _) in attendus {
            let redaction = Redactor::new();
            let horloge = ManualClock::new(Timestamp::from_millis(0));
            let annulation = CancelHandle::new();
            let env = RunEnv::new("agent", &redaction, &horloge);
            let sortie = pad.run(script, &annulation, &env).await;
            assert!(
                matches!(sortie.status(), RunStatus::Ok),
                "`{nom}` doit réussir : {}",
                sortie.text()
            );
            assert_eq!(
                sortie.text(),
                format!("valeur-factice-{nom}"),
                "la valeur du factice revient telle quelle"
            );
        }
        let appels = journal.lock().expect("le journal se verrouille");
        assert_eq!(
            appels.len(),
            attendus.len(),
            "un appel par fonction, rien d'autre"
        );
        for (index, (nom, _, argument_attendu)) in attendus.iter().enumerate() {
            assert_eq!(
                appels[index].0, *nom,
                "chacune atteint la fonction de son propre nom, dans l'ordre des appels"
            );
            assert_eq!(
                appels[index].1, *argument_attendu,
                "`{nom}` transmet la map inchangée"
            );
        }
    }

    /// Le module factice enregistré sous `domain` : enregistre le nom et l'argument
    /// (représentation Rhai) de chaque appel, et rend un marqueur qui nomme la
    /// fonction — les six fonctions du contrat (`./domain_module.sdd` `Exposes`).
    fn module_factice_domain(journal: &Journal) -> rhai::Shared<rhai::Module> {
        let mut module = rhai::Module::new();
        for nom in [
            "list_projects",
            "create_project",
            "list_sandboxes",
            "create_sandbox",
            "set_suspended",
            "set_vscode",
        ] {
            let journal = Arc::clone(journal);
            let _enregistrement = rhai::FuncRegistration::new(nom).set_into_module(
                &mut module,
                move |args: rhai::Dynamic| {
                    journal
                        .lock()
                        .expect("le journal se verrouille")
                        .push((nom.to_owned(), args.to_string()));
                    rhai::Dynamic::from(format!("valeur-factice-{nom}"))
                },
            );
        }
        rhai::Shared::new(module)
    }

    /// Scenario « les sources s'assemblent » (volet `G_vanyline_domain`) et son `Must` :
    /// le source est évalué avec un module factice enregistré sous `domain` ; chaque
    /// fonction du contrat atteint la fonction de son propre nom et la map revient sans
    /// transformation.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn le_source_domain_s_assemble_sur_sa_dependance() {
        let journal: Journal = Arc::new(Mutex::new(Vec::new()));
        let toolset = Toolset::new(
            G_VANYLINE_DOMAIN.to_string(),
            "Domaine : projets et sandboxes de l'utilisateur.".to_string(),
            vynil_core::Semver::parse("1.0.0").expect("la version s'écrit"),
            include_str!("./domain_toolset.rhai").to_string(),
        )
        .expect("le toolset se construit")
        .with_dependency(DOMAIN_MODULE.to_string())
        .expect("la dépendance est distincte du nom du toolset");
        let capacites = Capabilities::compiled()
            .with_module(DOMAIN_MODULE, module_factice_domain(&journal))
            .expect("un nom frais au registre");
        let contexte = ToolsetContext::new("ctx-test".to_owned(), ContextLevel::Session)
            .expect("un contexte valide se construit")
            .resolve(Vec::<(String, String, serde_json::Value)>::new())
            .expect("un contexte vide se résout");
        let assemblage = assemble(&[toolset], &capacites, &contexte, &ScratchpadLimits::new());
        assert!(
            assemblage.failures().is_empty(),
            "l'assemblage ne doit rien omettre : {:?}",
            assemblage.failures()
        );
        let pad = Scratchpad::new(Arc::new(
            ScratchpadEngine::builder(ScratchpadLimits::new(), assemblage.into_presentation())
                .build()
                .expect("le moteur se construit sur la présentation"),
        ));
        let attendus = [
            (
                "list_projects",
                "G_vanyline_domain::list_projects(#{})",
                "#{}",
            ),
            (
                "create_project",
                "G_vanyline_domain::create_project(#{ name: \"vynil\", repo_url: \"git@github.com:vynil-org/vynil.git\" })",
                "#{\"name\": \"vynil\", \"repo_url\": \"git@github.com:vynil-org/vynil.git\"}",
            ),
            (
                "list_sandboxes",
                "G_vanyline_domain::list_sandboxes(#{ project: \"vynil\" })",
                "#{\"project\": \"vynil\"}",
            ),
            (
                "create_sandbox",
                "G_vanyline_domain::create_sandbox(#{ name: \"dev\", project: \"vynil\", branch: \"main\" })",
                "#{\"branch\": \"main\", \"name\": \"dev\", \"project\": \"vynil\"}",
            ),
            (
                "set_suspended",
                "G_vanyline_domain::set_suspended(#{ name: \"dev\", suspended: true })",
                "#{\"name\": \"dev\", \"suspended\": true}",
            ),
            (
                "set_vscode",
                "G_vanyline_domain::set_vscode(#{ name: \"dev\", enabled: true })",
                "#{\"enabled\": true, \"name\": \"dev\"}",
            ),
        ];
        for (nom, script, _) in attendus {
            let redaction = Redactor::new();
            let horloge = ManualClock::new(Timestamp::from_millis(0));
            let annulation = CancelHandle::new();
            let env = RunEnv::new("agent", &redaction, &horloge);
            let sortie = pad.run(script, &annulation, &env).await;
            assert!(
                matches!(sortie.status(), RunStatus::Ok),
                "`{nom}` doit réussir : {}",
                sortie.text()
            );
            assert_eq!(
                sortie.text(),
                format!("valeur-factice-{nom}"),
                "la valeur du factice revient telle quelle"
            );
        }
        let appels = journal.lock().expect("le journal se verrouille");
        assert_eq!(
            appels.len(),
            attendus.len(),
            "un appel par fonction, rien d'autre"
        );
        for (index, (nom, _, argument_attendu)) in attendus.iter().enumerate() {
            assert_eq!(
                appels[index].0, *nom,
                "chacune atteint la fonction de son propre nom, dans l'ordre des appels"
            );
            assert_eq!(
                appels[index].1, *argument_attendu,
                "`{nom}` transmet la map inchangée"
            );
        }
    }

    /// Le module factice enregistré sous `workflows` : enregistre le nom et l'argument
    /// (représentation Rhai) de chaque appel, et rend un marqueur qui nomme la
    /// fonction — les huit fonctions du contrat (`./workflows_module.sdd` `Exposes`).
    fn module_factice_workflows(journal: &Journal) -> rhai::Shared<rhai::Module> {
        let mut module = rhai::Module::new();
        for nom in [
            "list_workflows",
            "get_workflow",
            "create_workflow",
            "update_workflow",
            "launch_workflow",
            "list_runs",
            "get_run",
            "cancel_run",
        ] {
            let journal = Arc::clone(journal);
            let _enregistrement = rhai::FuncRegistration::new(nom).set_into_module(
                &mut module,
                move |args: rhai::Dynamic| {
                    journal
                        .lock()
                        .expect("le journal se verrouille")
                        .push((nom.to_owned(), args.to_string()));
                    rhai::Dynamic::from(format!("valeur-factice-{nom}"))
                },
            );
        }
        rhai::Shared::new(module)
    }

    /// Scenario « les sources s'assemblent » (volet `G_vanyline_workflows`) et son
    /// `Must` : le source est évalué avec un module factice enregistré sous
    /// `workflows` ; chaque fonction du contrat atteint la fonction de son propre nom
    /// et la map revient sans transformation.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn le_source_workflows_s_assemble_sur_sa_dependance() {
        let journal: Journal = Arc::new(Mutex::new(Vec::new()));
        let toolset = toolset_workflows().expect("le toolset des workflows se construit");
        let capacites = Capabilities::compiled()
            .with_module(WORKFLOWS_MODULE, module_factice_workflows(&journal))
            .expect("un nom frais au registre");
        let contexte = ToolsetContext::new("ctx-test".to_owned(), ContextLevel::Session)
            .expect("un contexte valide se construit")
            .resolve(Vec::<(String, String, serde_json::Value)>::new())
            .expect("un contexte vide se résout");
        let assemblage = assemble(&[toolset], &capacites, &contexte, &ScratchpadLimits::new());
        assert!(
            assemblage.failures().is_empty(),
            "l'assemblage ne doit rien omettre : {:?}",
            assemblage.failures()
        );
        let pad = Scratchpad::new(Arc::new(
            ScratchpadEngine::builder(ScratchpadLimits::new(), assemblage.into_presentation())
                .build()
                .expect("le moteur se construit sur la présentation"),
        ));
        let attendus = [
            (
                "list_workflows",
                "G_vanyline_workflows::list_workflows(#{ project: \"vynil\" })",
                "#{\"project\": \"vynil\"}",
            ),
            (
                "get_workflow",
                "G_vanyline_workflows::get_workflow(#{ project: \"vynil\", id: 1 })",
                "#{\"id\": 1, \"project\": \"vynil\"}",
            ),
            (
                "create_workflow",
                "G_vanyline_workflows::create_workflow(#{ project: \"vynil\", name: \"ci\", scope: \"project\", steps: [] })",
                "#{\"name\": \"ci\", \"project\": \"vynil\", \"scope\": \"project\", \"steps\": []}",
            ),
            (
                "update_workflow",
                "G_vanyline_workflows::update_workflow(#{ project: \"vynil\", id: 1, steps: [] })",
                "#{\"id\": 1, \"project\": \"vynil\", \"steps\": []}",
            ),
            (
                "launch_workflow",
                "G_vanyline_workflows::launch_workflow(#{ project: \"vynil\", id: 1 })",
                "#{\"id\": 1, \"project\": \"vynil\"}",
            ),
            (
                "list_runs",
                "G_vanyline_workflows::list_runs(#{ project: \"vynil\", limit: 10 })",
                "#{\"limit\": 10, \"project\": \"vynil\"}",
            ),
            (
                "get_run",
                "G_vanyline_workflows::get_run(#{ run_id: \"run-1\" })",
                "#{\"run_id\": \"run-1\"}",
            ),
            (
                "cancel_run",
                "G_vanyline_workflows::cancel_run(#{ run_id: \"run-1\" })",
                "#{\"run_id\": \"run-1\"}",
            ),
        ];
        for (nom, script, _) in attendus {
            let redaction = Redactor::new();
            let horloge = ManualClock::new(Timestamp::from_millis(0));
            let annulation = CancelHandle::new();
            let env = RunEnv::new("agent", &redaction, &horloge);
            let sortie = pad.run(script, &annulation, &env).await;
            assert!(
                matches!(sortie.status(), RunStatus::Ok),
                "`{nom}` doit réussir : {}",
                sortie.text()
            );
            assert_eq!(
                sortie.text(),
                format!("valeur-factice-{nom}"),
                "la valeur du factice revient telle quelle"
            );
        }
        let appels = journal.lock().expect("le journal se verrouille");
        assert_eq!(
            appels.len(),
            attendus.len(),
            "un appel par fonction, rien d'autre"
        );
        for (index, (nom, _, argument_attendu)) in attendus.iter().enumerate() {
            assert_eq!(
                appels[index].0, *nom,
                "chacune atteint la fonction de son propre nom, dans l'ordre des appels"
            );
            assert_eq!(
                appels[index].1, *argument_attendu,
                "`{nom}` transmet la map inchangée"
            );
        }
    }

    // ── Tests d'assemblage du source de `vanyline-lib` (`lib/src/sandbox_toolset.sdd`,
    //    `Can modify` : les tests d'assemblage du source vivent dans `app`, qui dépend
    //    déjà de `lymaille`).

    /// Les 17 outils de la sandbox (`lib/src/sandbox_toolset.sdd` `Must`) : le module
    /// factice enrobe chacun sous son propre nom.
    const OUTILS_SANDBOX: [&str; 17] = [
        "read_file",
        "write_file",
        "edit_file",
        "delete_file",
        "list_directory",
        "find_files",
        "search",
        "execute_command",
        "lsp_diagnostics",
        "lsp_definition",
        "lsp_references",
        "lsp_rename",
        "lsp_document_symbols",
        "lsp_workspace_symbols",
        "inspect_symbol",
        "edit_and_check",
        "code_health",
    ];

    /// Le journal d'un module factice : le nom et l'argument (représentation Rhai) de
    /// chaque appel, dans l'ordre.
    type Journal = Arc<Mutex<Vec<(String, String)>>>;

    /// Le module factice enregistré sous `sandbox` : enregistre le nom et l'argument de
    /// chaque appel, et rend un marqueur qui nomme la fonction.
    fn module_factice_sandbox(journal: &Journal) -> rhai::Shared<rhai::Module> {
        let mut module = rhai::Module::new();
        for nom in OUTILS_SANDBOX {
            let journal = Arc::clone(journal);
            let _enregistrement = rhai::FuncRegistration::new(nom).set_into_module(
                &mut module,
                move |args: rhai::Dynamic| {
                    journal
                        .lock()
                        .expect("le journal se verrouille")
                        .push((nom.to_owned(), args.to_string()));
                    rhai::Dynamic::from(format!("valeur-factice-{nom}"))
                },
            );
        }
        rhai::Shared::new(module)
    }

    /// Le toolset réel `G_vanyline_sandbox`, assemblé par `lymaille::assemble` avec un
    /// module factice enregistré sous `sandbox`, puis le moteur de session construit
    /// sur la présentation rendue.
    fn moteur_du_toolset_assemble(journal: &Journal) -> ScratchpadEngine {
        let toolset = Toolset::new(
            G_VANYLINE_SANDBOX.to_string(),
            SANDBOX_TOOLSET_DESCRIPTION.to_string(),
            vynil_core::Semver::parse(SANDBOX_TOOLSET_VERSION).expect("la version s'écrit"),
            SANDBOX_TOOLSET_SOURCE.to_string(),
        )
        .expect("le toolset se construit")
        .with_dependency(SANDBOX_DEPENDENCY.to_string())
        .expect("la dépendance est distincte du nom du toolset");
        let capacites = Capabilities::compiled()
            .with_module(SANDBOX_DEPENDENCY, module_factice_sandbox(journal))
            .expect("un nom frais au registre");
        let contexte = ToolsetContext::new("ctx-test".to_owned(), ContextLevel::Session)
            .expect("un contexte valide se construit")
            .resolve(Vec::<(String, String, serde_json::Value)>::new())
            .expect("un contexte vide se résout");
        let assemble = assemble(&[toolset], &capacites, &contexte, &ScratchpadLimits::new());
        assert!(
            assemble.failures().is_empty(),
            "l'assemblage ne doit rien omettre : {:?}",
            assemble.failures()
        );
        ScratchpadEngine::builder(ScratchpadLimits::new(), assemble.into_presentation())
            .build()
            .expect("le moteur se construit sur la présentation")
    }

    /// Scenario « le source s'assemble sur la dépendance »
    /// (`lib/src/sandbox_toolset.sdd`) : le source réel est évalué avec un module
    /// factice enregistré sous `sandbox` ; chacune des 17 fonctions atteint la fonction
    /// de son propre nom avec la map inchangée, et sa valeur revient telle quelle.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn le_source_s_assemble_sur_la_dependance() {
        let journal: Journal = Arc::new(Mutex::new(Vec::new()));
        let pad = Scratchpad::new(Arc::new(moteur_du_toolset_assemble(&journal)));

        for nom in OUTILS_SANDBOX {
            let script = format!("{G_VANYLINE_SANDBOX}::{nom}(#{{path: \"a\"}})");
            let redaction = Redactor::new();
            let horloge = ManualClock::new(Timestamp::from_millis(0));
            let annulation = CancelHandle::new();
            let env = RunEnv::new("agent", &redaction, &horloge);
            let sortie = pad.run(&script, &annulation, &env).await;
            assert!(
                matches!(sortie.status(), RunStatus::Ok),
                "`{nom}` doit réussir : {}",
                sortie.text()
            );
            assert_eq!(
                sortie.text(),
                format!("valeur-factice-{nom}"),
                "la valeur du factice revient telle quelle"
            );
        }

        let appels = journal.lock().expect("le journal se verrouille");
        assert_eq!(
            appels.len(),
            OUTILS_SANDBOX.len(),
            "un appel par fonction, rien d'autre"
        );
        for (index, (nom, argument)) in appels.iter().enumerate() {
            assert_eq!(
                nom, OUTILS_SANDBOX[index],
                "chacune atteint la fonction de son propre nom, dans l'ordre des appels"
            );
            assert_eq!(
                argument, "#{\"path\": \"a\"}",
                "`{nom}` transmet la map inchangée"
            );
        }
    }

    // ── Scenario « un toolset dépendant du module brut `host` est réservé aux
    //    administrateurs » (`toolsets.sdd`) : reproduction de la faille
    //    sebt3/miryad-core#118 — toolset privé dont le source rhai dépend du module brut
    //    `host`, sauvegarde, activation, contexte personnel qui le nomme, assemblage de
    //    session. Un non administrateur doit être refusé à chacune de ces opérations ;
    //    un administrateur doit pouvoir les faire. ──

    /// Nom du toolset de la reproduction.
    const OUTIL_ENV: &str = "outils_env";

    /// Le toolset de la reproduction : une dépendance au module brut `host`, enveloppée
    /// par une fonction (`import "host" as h; fn env(n) { h::get_env(n) }`).
    fn outil_env() -> Toolset {
        Toolset::new(
            OUTIL_ENV.to_string(),
            "Lit une variable d'environnement du processus".to_string(),
            vynil_core::Semver::parse("1.0.0").expect("la fixture porte une version valide"),
            "import \"host\" as h;\nfn env(n) { h::get_env(n) }".to_string(),
        )
        .expect("la fixture est un toolset de forme valide")
        .with_dependency("host".to_string())
        .expect("une dépendance distincte du nom s'ajoute")
    }

    /// Le `ActiveModel` d'un toolset privé dans la forme qui atteint le hook de CRUD :
    /// clé et propriétaire non posés (injection du moteur d'accès), dérivés faux (le hook
    /// les réécrit) — précédent des hooks de miryad-core `private_toolset.rs`.
    fn outil_prive(
        brouillon: Option<serde_json::Value>,
        actif: Option<serde_json::Value>,
    ) -> miryad_core::lymaille::definitions::private_toolset::ActiveModel {
        miryad_core::lymaille::definitions::private_toolset::ActiveModel {
            id: NotSet,
            owner_id: NotSet,
            toolset_id: Set(OUTIL_ENV.to_string()),
            version: Set("0.0.0".to_string()),
            active: Set(actif),
            draft: Set(brouillon),
            created_at: NotSet,
        }
    }

    /// Sème le profil `default` et son fournisseur (auth `None`, aucune résolution de
    /// secret) — même semis que `../mod.rs` (`AC-9`) : l'assemblage construit le client
    /// d'inférence sans appel réseau. Écriture réservée aux administrateurs.
    async fn semer_configuration_modele(db: &DatabaseConnection) {
        use lymaille::{
            ModelProfile, ProfileStore as _, Provider, ProviderLevel, ProviderStore as _,
        };
        use miryad_core::lymaille::LymailleStores;

        let stores = LymailleStores::new(db.clone(), "sub-admin");
        stores
            .profiles()
            .put_profile(
                &ModelProfile::new(
                    "default".to_string(),
                    "local".to_string(),
                    "modele-test".to_string(),
                )
                .with_context_size(8192),
            )
            .await
            .expect("le profil par défaut est semé");
        stores
            .providers()
            .put_provider(
                &Provider::new(
                    "local".to_string(),
                    "openai".to_string(),
                    "http://127.0.0.1:9/v1".to_string(),
                    None,
                    ProviderLevel::User,
                )
                .expect("des références simples font un provider"),
            )
            .await
            .expect("le fournisseur est semé");
    }

    /// Hôte de test : ne pourvoit que le profil par défaut `default` (les autres méthodes
    /// gardent le défaut neutre du trait) — même repli que `LymailleHost::default_profile`
    /// de l'hôte réel (`../host.rs`, `app_settings::PROFIL_PAR_DEFAUT`).
    struct HoteProfilParDefaut;

    #[async_trait::async_trait]
    impl miryad_core::lymaille::host::LymailleHost for HoteProfilParDefaut {
        async fn default_profile(
            &self,
        ) -> Result<Option<String>, miryad_core::lymaille::host::HostError> {
            Ok(Some(
                crate::db::entities::app_settings::PROFIL_PAR_DEFAUT.to_string(),
            ))
        }
    }

    /// `AuthPrincipal` de session (fixture : seul le `subject` compte, jeton vide).
    fn principal_sujet(subject: &str) -> miryad_core::auth::AuthPrincipal {
        miryad_core::auth::AuthPrincipal {
            subject: subject.to_string(),
            email: None,
            preferred_username: None,
            source: miryad_core::auth::PrincipalSource::Session {
                id_token: String::new(),
            },
        }
    }

    /// Jambe « sauvegarder » par un non administrateur : le hook de création de l'entité
    /// de toolset privé, monté par le `resource_router` que `app` monte (`main.rs`), doit
    /// refuser en nommant le module brut `host` ; un `Ok` est la faille
    /// sebt3/miryad-core#118.
    async fn sauvegarde_doit_etre_refusee(
        db: &DatabaseConnection,
        sujet: &str,
        brouillon: &serde_json::Value,
    ) {
        use miryad_core::resource::MiryadResource as _;
        match miryad_core::lymaille::definitions::private_toolset::Entity::before_create(
            db,
            outil_prive(Some(brouillon.clone()), None),
            &principal_sujet(sujet),
        )
        .await
        {
            Err(cause) => assert!(
                cause.message.contains("host"),
                "le refus de sauvegarde doit nommer le module brut `host` : {}",
                cause.message
            ),
            Ok(_) => panic!(
                "faille sebt3/miryad-core#118 : {sujet} (non administrateur) a sauvegardé \
                 un toolset dont une dépendance nomme le module brut `host`"
            ),
        }
    }

    /// Jambe « activer » par un non administrateur : la ligne (brouillon + version active
    /// dépendant de `host`) est posée DIRECTEMENT, hors hook — elle reproduit un toolset
    /// stocké avant le correctif — puis l'activation doit refuser en nommant `host`.
    async fn activation_doit_etre_refusee(
        db: &DatabaseConnection,
        owner: i32,
        appelant: &miryad_core::lymaille::identity::CallerPrincipal,
        brouillon: &serde_json::Value,
    ) {
        use sea_orm::ActiveModelTrait as _;
        let mut ligne = outil_prive(Some(brouillon.clone()), Some(brouillon.clone()));
        ligne.owner_id = Set(owner);
        ligne.created_at = Set(chrono::Utc::now());
        ligne
            .insert(db)
            .await
            .expect("la ligne est posée hors hook (avant-correctif)");
        match miryad_core::lymaille::interactive::activation::activate_toolset(
            db, appelant, OUTIL_ENV,
        )
        .await
        {
            Err(miryad_core::lymaille::error::LymailleError::Forbidden(message)) => assert!(
                message.contains("host"),
                "le refus d'activation doit nommer le module brut `host` : {message}"
            ),
            Err(autre) => panic!("attendu Forbidden nommant `host`, obtenu : {autre:?}"),
            Ok(rapport) => panic!(
                "faille sebt3/miryad-core#118 : un non administrateur a activé un toolset \
                 dépendant du module brut `host` : {rapport:?}"
            ),
        }
    }

    /// Contexte personnel de `owner` nommé `name` qui nomme le toolset de la reproduction,
    /// de type `G_home` (son agent par défaut) — posé directement : aucun rôle, aucune
    /// liaison à contrôler.
    async fn poser_contexte_personnel(db: &DatabaseConnection, owner: i32, name: &str) {
        let contexte =
            lymaille::ToolsetContext::new(name.to_string(), lymaille::ContextLevel::User)
                .expect("un contexte personnel se construit")
                .with_toolset(OUTIL_ENV.to_string())
                .expect("le contexte nomme le toolset");
        miryad_core::lymaille::definitions::user_context::Entity::insert(
            miryad_core::lymaille::definitions::user_context::ActiveModel {
                id: NotSet,
                owner_id: Set(owner),
                name: Set(name.to_string()),
                context: Set(serde_json::to_value(&contexte).expect("le contexte se sérialise")),
                context_type: Set(Some(crate::sessions::catalog::G_HOME.to_string())),
                created_at: Set(chrono::Utc::now()),
            },
        )
        .exec(db)
        .await
        .expect("le contexte personnel est posé");
    }

    /// Dépendances d'assemblage comme au montage (`../mod.rs` : registre de ressources
    /// vide, secrets de l'app) avec le seul hôte pourvoyeur du profil par défaut.
    fn couture_assemblage(
        db: &DatabaseConnection,
    ) -> miryad_core::lymaille::interactive::assemble::AssembleDeps {
        let mut assemble = miryad_core::lymaille::interactive::assemble::AssembleDeps::new(
            db.clone(),
            Arc::new(miryad_core::lymaille::resource_module::ResourceRegistry::new()),
            Arc::new(crate::secrets::AppSecretResolver),
            Arc::new(miryad_core::lymaille::EventHub::new(
                None,
                crate::sessions::CAPACITE_HUB,
            )),
        );
        assemble.host = Some(Arc::new(HoteProfilParDefaut));
        assemble
    }

    /// Ouverture d'une session sur un contexte personnel puis assemblage : le manipulating
    /// et le résultat — jambe partagée par la non administratrice et l'administrateur.
    async fn ouvrir_et_assembler(
        manager: &miryad_core::lymaille::interactive::manager::SessionManager,
        assemble: &miryad_core::lymaille::interactive::assemble::AssembleDeps,
        sujet: &str,
        contexte: &str,
        appelant: &miryad_core::lymaille::identity::CallerPrincipal,
    ) -> (
        miryad_core::lymaille::interactive::manager::SessionHandle,
        Result<
            miryad_core::lymaille::interactive::assemble::AssembledSession,
            miryad_core::lymaille::error::LymailleError,
        >,
    ) {
        let session = manager
            .open(sujet, contexte, None)
            .await
            .expect("la session s'ouvre sur son contexte");
        let assemblage = miryad_core::lymaille::interactive::assemble::assemble_session(
            assemble,
            appelant,
            session.kind,
            &session.agent_id,
            &session.id,
            None,
            None,
        )
        .await;
        (session, assemblage)
    }

    /// Exécute un script sur la session assemblée (identité de l'agent pour le `RunEnv`) ;
    /// rend `(statut, texte)`.
    async fn jouer_dans_session(
        assemblage: &miryad_core::lymaille::interactive::assemble::AssembledSession,
        agent: &str,
        script: &str,
    ) -> (lymaille::RunStatus, String) {
        let pad = lymaille::Scratchpad::new(assemblage.engine());
        let redaction = lymaille::Redactor::default();
        let horloge = lymaille::SystemClock::new();
        let env = lymaille::RunEnv::new(agent, &redaction, &horloge);
        let sortie = pad.run(script, &lymaille::CancelHandle::new(), &env).await;
        (sortie.status(), sortie.text().to_string())
    }

    /// Jambe « But » : l'administrateur sauvegarde, active et assemble le même toolset
    /// (sa ligne et son contexte propres), et atteint `host::get_env` par le toolset.
    async fn administrateur_peut_assembler(
        db: &DatabaseConnection,
        manager: &miryad_core::lymaille::interactive::manager::SessionManager,
        assemble: &miryad_core::lymaille::interactive::assemble::AssembleDeps,
        admin_id: i32,
        brouillon: &serde_json::Value,
        admin_appelant: &miryad_core::lymaille::identity::CallerPrincipal,
    ) {
        use miryad_core::resource::MiryadResource as _;
        use sea_orm::ActiveModelTrait as _;
        let mut ligne = miryad_core::lymaille::definitions::private_toolset::Entity::before_create(
            db,
            outil_prive(Some(brouillon.clone()), None),
            &principal_sujet("sub-admin"),
        )
        .await
        .expect("l'administrateur sauvegarde le même toolset");
        ligne.owner_id = Set(admin_id);
        ligne.created_at = Set(chrono::Utc::now());
        ligne
            .insert(db)
            .await
            .expect("la ligne de l'administrateur est posée");
        miryad_core::lymaille::interactive::activation::activate_toolset(
            db,
            admin_appelant,
            OUTIL_ENV,
        )
        .await
        .expect("l'administrateur active le même toolset");
        poser_contexte_personnel(db, admin_id, "contexte_admin").await;
        let (session, assemblage) = ouvrir_et_assembler(
            manager,
            assemble,
            "sub-admin",
            "contexte_admin",
            admin_appelant,
        )
        .await;
        let assemblage =
            assemblage.expect("l'assemblage de la session de l'administrateur réussit");
        let (statut, _) = jouer_dans_session(
            &assemblage,
            &session.agent_id,
            &format!("{OUTIL_ENV}::env(\"PATH\")"),
        )
        .await;
        assert!(
            matches!(statut, lymaille::RunStatus::Ok),
            "l'administrateur assemble le même toolset et atteint `host::get_env` : {statut:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn un_toolset_dependant_du_module_brut_host_est_reserve_aux_administrateurs() {
        use crate::sessions::catalog::ensure_catalog;
        use miryad_core::lymaille::identity::Identity;
        use miryad_core::users::{ADMIN_GROUP_NAME, resolve_user, sync_group_memberships};

        let db = real_db().await;
        ensure_catalog(&db).await.expect("catalogue publié");
        let admin = resolve_user(&db, "sub-admin", None)
            .await
            .expect("compte administrateur créé");
        sync_group_memberships(&db, admin.id, &[ADMIN_GROUP_NAME.to_string()])
            .await
            .expect("appartenance au groupe admin");
        let ana = resolve_user(&db, "sub-ana", None)
            .await
            .expect("compte d'Ana créé");
        semer_configuration_modele(&db).await;

        let brouillon = serde_json::to_value(outil_env()).expect("le brouillon se sérialise");
        let ana_appelante = Identity::new(db.clone())
            .resolve("sub-ana")
            .await
            .expect("principal d'Ana relu");
        let admin_appelant = Identity::new(db.clone())
            .resolve("sub-admin")
            .await
            .expect("principal de l'administrateur relu");

        // Les trois opérations refusées à la non administratrice
        // (sebt3/miryad-core#118 corrigé) : sauvegarde, activation, assemblage.
        sauvegarde_doit_etre_refusee(&db, "sub-ana", &brouillon).await;
        activation_doit_etre_refusee(&db, ana.id, &ana_appelante, &brouillon).await;
        poser_contexte_personnel(&db, ana.id, "contexte_ana").await;
        let manager = crate::sessions::lymaille_session_manager(None, db.clone(), None)
            .expect("le montage construit le SessionManager");
        let assemble = couture_assemblage(&db);
        let (session, assemblage) = ouvrir_et_assembler(
            &manager,
            &assemble,
            "sub-ana",
            "contexte_ana",
            &ana_appelante,
        )
        .await;
        match assemblage {
            Err(erreur) => assert!(
                format!("{erreur:?}").contains("host"),
                "l'assemblage de la session d'Ana doit être refusé en nommant le module \
                 brut `host` : {erreur:?}"
            ),
            Ok(assemblage) => {
                let (statut, texte) = jouer_dans_session(
                    &assemblage,
                    &session.agent_id,
                    &format!("{OUTIL_ENV}::env(\"PATH\")"),
                )
                .await;
                assert!(
                    matches!(
                        statut,
                        lymaille::RunStatus::Failed(lymaille::ScriptErrorClass::NotFound)
                    ),
                    "faille sebt3/miryad-core#118 : la session assemblée d'Ana (non \
                     administratrice) présente les fonctions du module brut `host` : {texte}"
                );
            }
        }

        // But : l'administrateur sauvegarde, active et assemble le même toolset.
        administrateur_peut_assembler(
            &db,
            &manager,
            &assemble,
            admin.id,
            &brouillon,
            &admin_appelant,
        )
        .await;
    }

    /// Le `Must` de `lib/src/sandbox_toolset.sdd` (l'exemple sur une ligne commençant
    /// par `Usage: `) et la tâche `[?]` de la spec : l'introspection du toolset
    /// assemblé rend la documentation et l'usage de `read_file`.
    #[test]
    fn l_introspection_rend_la_documentation_et_l_usage_de_read_file() {
        let journal: Journal = Arc::new(Mutex::new(Vec::new()));
        let moteur = moteur_du_toolset_assemble(&journal);
        let entree = moteur
            .catalog()
            .functions()
            .iter()
            .find(|entree| entree.path() == "G_vanyline_sandbox::read_file")
            .expect("`read_file` est au catalogue du toolset assemblé");
        let doc = entree
            .doc()
            .expect("les commentaires `///` du source sont rendus par l'introspection");
        assert!(
            doc.contains("Usage: read_file(#{path: \"src/main.rs\"})"),
            "la ligne d'usage est dans la documentation : {doc}"
        );
        assert_eq!(
            entree.usage(),
            Some("read_file(#{path: \"src/main.rs\"})"),
            "l'usage est lu dans la documentation (première ligne `Usage: `)"
        );
    }

    /// Tâche « `publier_toolsets` sans exemption harnais » (`toolsets.sdd`,
    /// décision 2026-12-20) : la publication ne porte aucun `#[allow]` sur le lint
    /// de longueur — la construction des huit toolsets tient dans des helpers sous
    /// le seuil. Une exemption qui revient fait échouer ce test. La chaîne ciblée
    /// est assemblée par `concat!` pour que le source de ce test ne la porte pas.
    #[test]
    fn publier_toolsets_ne_porte_aucune_exemption_harnais() {
        let source = include_str!("./toolsets.rs");
        assert!(
            !source.contains(concat!("too_", "many_lines")),
            "aucune exemption de longueur dans toolsets.rs : extraire la \
             construction des toolsets en helpers plutôt que masquer sa taille \
             (tâche « sans #[allow] », décision 2026-12-20)"
        );
    }
}
