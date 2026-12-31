//! Registre des types de widgets (`FR-4`, `DEC-1`) — contrat : `./registry.sdd`.
//! Montée 0.5.0 : le registre est celui de miryad-core (`miryad_core::dashboards::WidgetRegistry`)
//! — les six types génériques de la crate (`bar`, `markdown`, `mermaid`, `pie`, `scripted`,
//! `timeseries`) et les douze types de domaine de vanyline. Ce fichier ne fait que le composer :
//! nom, schéma JSON déclaratif de `config` (les clés inconnues sont tolérées), contrôle de
//! contexte par forme d'écran (`./screen.sdd`). Les besoins et la source de données de l'ancien
//! registre sont devenus le contrôle de contexte ; la validation de la `config` est celle de la
//! crate.

use serde_json::{Value, json};

use crate::error::AppError;

// ---------------------------------------------------------------------------
// Branchement miryad-core 0.5 (`./registry.sdd`, montée 2026-12-10)
// ---------------------------------------------------------------------------

/// Le registre du backend de miryad-core portant les six types génériques de la crate
/// (`bar`, `markdown`, `mermaid`, `pie`, `scripted`, `timeseries` — bornes par défaut) et les
/// types de domaine de vanyline (`./registry.sdd`, table Structure) : nom, schéma de `config`,
/// contrôle de contexte. Les besoins deviennent le contrôle de contexte ; la source de données
/// est l'affaire du frontend.
///
/// # Errors
///
/// Enregistrement refusé par la crate (`MRD-DASHBOARDS-011`) : nom réservé ou schéma non
/// compilable — une erreur de programmation, jamais une donnée utilisateur.
#[must_use = "le registre construit doit être posé ou transmis"]
pub fn registre() -> Result<miryad_core::dashboards::WidgetRegistry, AppError> {
    use miryad_core::dashboards::ContextCheck;
    use miryad_core::dashboards::WidgetTypeDef;

    let mut registry = miryad_core::dashboards::WidgetRegistry::with_generic_types(
        miryad_core::dashboards::TimeseriesLimits::default(),
    );
    // Tout écran que `Screen::parse` reconnaît admis ; un écran illisible est refusé.
    let tous: ContextCheck = std::sync::Arc::new(|screen: &str, _config: &Value| {
        if super::screen::Screen::parse(screen).is_some() {
            Ok(())
        } else {
            Err("écran non reconnu")
        }
    });
    // Écrans admis par forme : `project/…` et `sandbox/…`.
    let projet_ou_sandbox: ContextCheck = std::sync::Arc::new(|screen: &str, _config: &Value| {
        match super::screen::Screen::parse(screen) {
            Some(super::screen::Screen::Project(_) | super::screen::Screen::Sandbox(_)) => Ok(()),
            _ => Err("écran non admis pour ce type"),
        }
    });
    // Écran admis : `sandbox/…` seul.
    let sandbox: ContextCheck = std::sync::Arc::new(|screen: &str, _config: &Value| {
        match super::screen::Screen::parse(screen) {
            Some(super::screen::Screen::Sandbox(_)) => Ok(()),
            _ => Err("écran non admis pour ce type"),
        }
    });
    // Écran admis : `project/…` seul.
    let projet: ContextCheck = std::sync::Arc::new(|screen: &str, _config: &Value| {
        match super::screen::Screen::parse(screen) {
            Some(super::screen::Screen::Project(_)) => Ok(()),
            _ => Err("écran non admis pour ce type"),
        }
    });

    let objet = || json!({"type": "object"});
    let definitions: [WidgetTypeDef; 12] = [
        WidgetTypeDef::new("artifacts", objet()).with_context_check(std::sync::Arc::clone(&projet)),
        WidgetTypeDef::new("chat", objet()).with_context_check(std::sync::Arc::clone(&tous)),
        WidgetTypeDef::new("code-health", objet())
            .with_context_check(std::sync::Arc::clone(&sandbox)),
        WidgetTypeDef::new("dashboards", objet())
            .with_context_check(std::sync::Arc::clone(&projet_ou_sandbox)),
        // `feed` (alpha.21, `dsd/app/feeds.md#FR-3`) : écran projet seul.
        WidgetTypeDef::new("feed", objet()).with_context_check(std::sync::Arc::clone(&projet)),
        // `memory` (alpha.21, `dsd/app/memory.md#FR-1`) : écran projet seul.
        WidgetTypeDef::new("memory", objet()).with_context_check(projet),
        WidgetTypeDef::new("projects", objet()).with_context_check(std::sync::Arc::clone(&tous)),
        WidgetTypeDef::new(
            "runs",
            json!({
                "type": "object",
                "properties": {
                    "days": { "type": "integer", "minimum": 1 },
                    "max": { "type": "integer", "minimum": 1 }
                }
            }),
        )
        .with_context_check(std::sync::Arc::clone(&tous)),
        WidgetTypeDef::new("sandboxes", objet()).with_context_check(std::sync::Arc::clone(&tous)),
        // `specdd` (0.2.0) : admis comme `code-health` sur une sandbox seulement —
        // les éléments ouverts SpecDD/DSD d'une sandbox (`SpecddWidget.sdd`).
        WidgetTypeDef::new("specdd", objet()).with_context_check(std::sync::Arc::clone(&sandbox)),
        // `usage` (observabilité, `dsd/workspaces/observability.md#FR-15`) : écran projet
        // ou sandbox ; `home` n'a ni projet ni sandbox à consommer.
        WidgetTypeDef::new("usage", objet())
            .with_context_check(std::sync::Arc::clone(&projet_ou_sandbox)),
        WidgetTypeDef::new("workflows", objet()).with_context_check(projet_ou_sandbox),
    ];
    for definition in definitions {
        registry.register(definition).map_err(|erreur| {
            AppError::InternalError(format!("{}: {}", erreur.code(), erreur.message()))
        })?;
    }
    Ok(registry)
}

// ---------------------------------------------------------------------------
// Tests — montée 0.5.0 (`./registry.sdd`, Scenario sur le registre de la crate)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod registre_tests {
    use super::*;
    use serde_json::json;

    /// Les six génériques de la crate et les douze types de domaine de vanyline
    /// (`specdd` ajouté en 0.2.0, admis comme `code-health` sur `sandbox/…` seul ;
    /// `usage` ajouté pour l'observabilité, `dsd/workspaces/observability.md#FR-15`),
    /// et eux seuls.
    const TYPES_ATTENDUS: [&str; 18] = [
        "artifacts",
        "bar",
        "chat",
        "code-health",
        "dashboards",
        "feed",
        "markdown",
        "memory",
        "mermaid",
        "pie",
        "projects",
        "runs",
        "sandboxes",
        "scripted",
        "specdd",
        "timeseries",
        "usage",
        "workflows",
    ];

    /// Scenario: `quatorze types sont connus` (comptage adapté : dix-huit types après
    /// l'ajout de `specdd`, 0.2.0 — admis comme `code-health` sur une sandbox
    /// seulement) — les six génériques et les douze de la table, et eux seuls.
    #[test]
    fn dix_sept_types_sont_connus() {
        let registry = registre().expect("le registre se construit");
        let mut noms = registry.names();
        noms.sort_unstable();
        assert_eq!(
            noms,
            TYPES_ATTENDUS.to_vec(),
            "les six génériques et les douze types de domaine, et eux seuls"
        );
    }

    /// Tâche 0.2.0 : `specdd` est admis comme `code-health` sur une sandbox
    /// seulement (`./registry.sdd`, table Structure) ; schéma `{"type":"object"}`
    /// (clés inconnues tolérées), non scriptable.
    #[test]
    fn type_specdd() {
        let registry = registre().expect("le registre se construit");
        let config = json!({});
        let specdd = registry.get("specdd").expect("specdd");
        assert!(
            specdd.validate_in_context("sandbox/1", &config).is_ok(),
            "specdd sur sandbox/1"
        );
        assert!(
            specdd.validate_in_context("home", &config).is_err(),
            "specdd sur home"
        );
        assert!(
            specdd.validate_in_context("project/1", &config).is_err(),
            "specdd sur project/1"
        );
        assert!(
            specdd.validate_in_context("n-importe", &config).is_err(),
            "un écran que Screen::parse ne reconnaît pas est refusé pour specdd"
        );
        assert!(
            specdd.validate_config(&json!({"futur": 1})).is_ok(),
            "schéma {{\"type\":\"object\"}} : clés inconnues tolérées"
        );
        assert!(
            !specdd.is_scriptable(),
            "aucun type de domaine n'est scriptable"
        );
    }

    /// Scenario: `type_usage` (`./registry.sdd`) — `usage` est admis sur `project/1` et
    /// sur `sandbox/1`, refusé sur `home` ; son schéma est `{"type":"object"}` (les clés
    /// inconnues sont tolérées) et le type n'est pas scriptable.
    #[test]
    fn type_usage() {
        let registry = registre().expect("le registre se construit");
        let config = json!({});
        let usage = registry.get("usage").expect("usage");
        assert!(
            usage.validate_in_context("project/1", &config).is_ok(),
            "usage sur project/1"
        );
        assert!(
            usage.validate_in_context("sandbox/1", &config).is_ok(),
            "usage sur sandbox/1"
        );
        assert!(
            usage.validate_in_context("home", &config).is_err(),
            "usage sur home"
        );
        assert!(
            usage.validate_in_context("n-importe", &config).is_err(),
            "un écran que Screen::parse ne reconnaît pas est refusé pour usage"
        );
        assert!(
            usage.validate_config(&json!({"futur": 1})).is_ok(),
            "schéma {{\"type\":\"object\"}} : clés inconnues tolérées"
        );
        assert!(
            !usage.is_scriptable(),
            "aucun type de domaine n'est scriptable"
        );
    }

    /// Scenario: `artifacts_reserve_aux_projets` — `artifacts` est accepté sur `project/1`,
    /// refusé sur `home` et sur `sandbox/1`.
    #[test]
    fn artifacts_reserve_aux_projets() {
        let registry = registre().expect("le registre se construit");
        let config = json!({});
        let artifacts = registry.get("artifacts").expect("artifacts");
        assert!(
            artifacts.validate_in_context("project/1", &config).is_ok(),
            "artifacts sur project/1"
        );
        assert!(
            artifacts.validate_in_context("home", &config).is_err(),
            "artifacts sur home"
        );
        assert!(
            artifacts.validate_in_context("sandbox/1", &config).is_err(),
            "artifacts sur sandbox/1"
        );
    }

    /// Scenario: `aucun type de domaine n'est scriptable` — l'indicateur ne est vrai que pour
    /// `bar`, `pie` et `timeseries`, sur les dix-sept types du registre.
    #[test]
    fn aucun_type_de_domaine_n_est_scriptable() {
        let registry = registre().expect("le registre se construit");
        for nom in TYPES_ATTENDUS {
            let type_enregistre = registry
                .get(nom)
                .unwrap_or_else(|| panic!("{nom} doit être enregistré"));
            assert_eq!(
                type_enregistre.is_scriptable(),
                matches!(nom, "bar" | "pie" | "timeseries"),
                "scriptable de {nom}"
            );
        }
    }

    /// Scenario: `un type de domaine reste sur ses écrans` — `code-health` n'est admis que sur
    /// `sandbox/1`, `workflows` sur `project/1` et `sandbox/1`, `runs` partout ; un écran que
    /// [`super::super::screen::Screen`] ne reconnaît pas est refusé partout.
    #[test]
    fn un_type_de_domaine_reste_sur_ses_ecrans() {
        let registry = registre().expect("le registre se construit");
        let config = json!({});
        let code_health = registry.get("code-health").expect("code-health");
        assert!(
            code_health.validate_in_context("home", &config).is_err(),
            "code-health sur home"
        );
        assert!(
            code_health
                .validate_in_context("project/1", &config)
                .is_err(),
            "code-health sur project/1"
        );
        assert!(
            code_health
                .validate_in_context("sandbox/1", &config)
                .is_ok(),
            "code-health sur sandbox/1"
        );

        let workflows = registry.get("workflows").expect("workflows");
        assert!(
            workflows.validate_in_context("home", &config).is_err(),
            "workflows sur home"
        );
        assert!(
            workflows.validate_in_context("project/1", &config).is_ok(),
            "workflows sur project/1"
        );
        assert!(
            workflows.validate_in_context("sandbox/1", &config).is_ok(),
            "workflows sur sandbox/1"
        );

        let runs = registry.get("runs").expect("runs");
        for ecran in ["home", "project/1", "sandbox/1"] {
            assert!(
                runs.validate_in_context(ecran, &config).is_ok(),
                "runs sur {ecran}"
            );
        }

        // `feed` (table Structure de `./registry.sdd`) : admis sur `project/…` seul.
        let feed = registry.get("feed").expect("feed");
        assert!(
            feed.validate_in_context("project/1", &config).is_ok(),
            "feed sur project/1"
        );
        assert!(
            feed.validate_in_context("home", &config).is_err(),
            "feed sur home"
        );
        assert!(
            feed.validate_in_context("sandbox/1", &config).is_err(),
            "feed sur sandbox/1"
        );

        // `memory` (alpha.21, table Structure de `./registry.sdd`, `dsd/app/memory.md#FR-1`) :
        // admis sur `project/…` seul.
        let memory = registry.get("memory").expect("memory");
        assert!(
            memory.validate_in_context("project/1", &config).is_ok(),
            "memory sur project/1"
        );
        assert!(
            memory.validate_in_context("home", &config).is_err(),
            "memory sur home"
        );
        assert!(
            memory.validate_in_context("sandbox/1", &config).is_err(),
            "memory sur sandbox/1"
        );

        for type_de_domaine in ["chat", "feed", "memory", "projects", "runs", "sandboxes"] {
            let invalide = registry
                .get(type_de_domaine)
                .unwrap_or_else(|| panic!("{type_de_domaine}"));
            assert!(
                invalide.validate_in_context("n-importe", &config).is_err(),
                "un écran que Screen::parse ne reconnaît pas est refusé pour {type_de_domaine}"
            );
        }
    }

    /// Scenario: `une clé inconnue est tolérée` — un widget `projects` de config
    /// `{"futur": 1}` se valide (pas de `additionalProperties: false`).
    #[test]
    fn une_cle_inconnue_est_toleree() {
        let registry = registre().expect("le registre se construit");
        let projects = registry.get("projects").expect("projects");
        assert!(projects.validate_config(&json!({"futur": 1})).is_ok());
    }
}
