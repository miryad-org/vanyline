//! Tableaux par défaut livrés avec l'application (`FR-2`, `DEC-2`) — contrat :
//! `./defaults.sdd`. Versions CODÉES de l'app, jamais en base : la base ne porte que
//! personnalisations et tableaux complémentaires. Consommateur unique : `./resolve.sdd`.

use serde_json::json;
use std::sync::OnceLock;

// ---------------------------------------------------------------------------
// Branchement miryad-core 0.5 (`./defaults.sdd`, montée 2026-12-10)
// ---------------------------------------------------------------------------

/// Source des tableaux par défaut pour le backend de miryad-core (`./defaults.sdd` `Must`) :
/// `default_for(screen)` lit l'écran par [`super::screen::Screen`] et rend le défaut de sa
/// forme, un [`miryad_core::dashboards::DashboardDef`] de la crate ; `None` pour une chaîne
/// illisible.
pub struct DefaultDashboards;

impl miryad_core::dashboards::DashboardDefaults for DefaultDashboards {
    fn default_for(&self, screen: &str) -> Option<miryad_core::dashboards::DashboardDef> {
        match super::screen::Screen::parse(screen)? {
            super::screen::Screen::Home => Some(defaut_home().clone()),
            super::screen::Screen::Project(_) => Some(defaut_projet().clone()),
            super::screen::Screen::Sandbox(_) => Some(defaut_sandbox().clone()),
        }
    }
}

/// Construction contrôlée d'un défaut de la crate à partir de sa forme JSON : une construction
/// invalide (erreur de programmation, jamais une donnée utilisateur) est JOURNALISÉE et retombe
/// sur une définition vide — la détection de l'invalidité est faite par TEST, jamais par un
/// `expect` en production.
fn construire_crate(value: serde_json::Value) -> miryad_core::dashboards::DashboardDef {
    serde_json::from_value(value).unwrap_or_else(|erreur| {
        tracing::error!("VNL-APP-DSH-008: définition par défaut invalide: {erreur}");
        miryad_core::dashboards::DashboardDef {
            title: String::new(),
            layout: miryad_core::dashboards::Layout {
                columns: miryad_core::dashboards::DASHBOARD_GRID_COLUMNS,
            },
            widgets: Vec::new(),
        }
    })
}

/// Défaut accueil — une seule construction paresseuse (`OnceLock`), tableau Structure de
/// `./defaults.sdd` (composition reprise de l'écran actuel, `AC-7`).
fn defaut_home() -> &'static miryad_core::dashboards::DashboardDef {
    static DEF: OnceLock<miryad_core::dashboards::DashboardDef> = OnceLock::new();
    DEF.get_or_init(|| {
        construire_crate(json!({
            "title": "Accueil",
            "layout": { "columns": 12 },
            "widgets": [
                { "id": "w-projects",  "type": "projects",  "config": {}, "x": 0, "y": 0, "w": 6,  "h": 8 },
                { "id": "w-sandboxes", "type": "sandboxes", "config": {}, "x": 6, "y": 0, "w": 6,  "h": 8 },
                { "id": "w-runs",      "type": "runs",      "config": {}, "x": 0, "y": 8, "w": 12, "h": 6 },
                { "id": "w-chat",      "type": "chat",      "config": {}, "x": 0, "y": 14, "w": 12, "h": 10 }
            ]
        }))
    })
}

fn defaut_projet() -> &'static miryad_core::dashboards::DashboardDef {
    static DEF: OnceLock<miryad_core::dashboards::DashboardDef> = OnceLock::new();
    DEF.get_or_init(|| {
        construire_crate(json!({
            "title": "Projet",
            "layout": { "columns": 12 },
            "widgets": [
                { "id": "w-sandboxes",  "type": "sandboxes",  "config": {}, "x": 0, "y": 0, "w": 6,  "h": 8 },
                { "id": "w-workflows",  "type": "workflows",  "config": {}, "x": 6, "y": 0, "w": 6,  "h": 8 },
                { "id": "w-runs",       "type": "runs",       "config": {}, "x": 0, "y": 8, "w": 6,  "h": 6 },
                { "id": "w-dashboards", "type": "dashboards", "config": {}, "x": 6, "y": 8, "w": 6,  "h": 6 },
                { "id": "w-artifacts",  "type": "artifacts",  "config": {}, "x": 0, "y": 14, "w": 12, "h": 8 },
                { "id": "w-feed",       "type": "feed",       "config": {}, "x": 0, "y": 22, "w": 12, "h": 6 },
                { "id": "w-memory",     "type": "memory",     "config": {}, "x": 0, "y": 28, "w": 12, "h": 5 },
                { "id": "w-chat",       "type": "chat",       "config": {}, "x": 0, "y": 33, "w": 12, "h": 10 }
            ]
        }))
    })
}

fn defaut_sandbox() -> &'static miryad_core::dashboards::DashboardDef {
    static DEF: OnceLock<miryad_core::dashboards::DashboardDef> = OnceLock::new();
    DEF.get_or_init(|| {
        construire_crate(json!({
            "title": "Sandbox",
            "layout": { "columns": 12 },
            "widgets": [
                { "id": "w-code-health", "type": "code-health", "config": {}, "x": 0, "y": 0, "w": 6,  "h": 8 },
                { "id": "w-workflows",   "type": "workflows",   "config": {}, "x": 6, "y": 0, "w": 6,  "h": 8 },
                { "id": "w-runs",        "type": "runs",        "config": {}, "x": 0, "y": 8, "w": 12, "h": 6 },
                { "id": "w-chat",        "type": "chat",        "config": {}, "x": 0, "y": 14, "w": 12, "h": 10 }
            ]
        }))
    })
}

// ---------------------------------------------------------------------------
// Tests — montée 0.5.0 (`./defaults.sdd`, Scenario sur le trait de la crate)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod trait_tests {
    use super::*;
    use miryad_core::dashboards::DashboardDefaults as _;

    /// Scenario: `les trois écrans ont un défaut` — chaque forme d'écran rend un défaut, la
    /// grille est 12 colonnes, les widgets du tableau Structure (noms et ordre), le comptage de
    /// widgets de chaque écran, et une chaîne illisible rend `None`.
    #[test]
    fn les_trois_ecrans_ont_un_defaut() {
        let defauts = DefaultDashboards;
        let attendu: [(&str, &[&str]); 3] = [
            ("home", &["projects", "sandboxes", "runs", "chat"]),
            (
                "project/4",
                &[
                    "sandboxes",
                    "workflows",
                    "runs",
                    "dashboards",
                    "artifacts",
                    "feed",
                    "memory",
                    "chat",
                ],
            ),
            ("sandbox/4", &["code-health", "workflows", "runs", "chat"]),
        ];
        for (ecran, widgets) in attendu {
            let def = defauts
                .default_for(ecran)
                .unwrap_or_else(|| panic!("{ecran} doit avoir un défaut"));
            assert_eq!(def.layout.columns, 12, "{ecran} doit livrer la grille 12");
            let noms: Vec<&str> = def.widgets.iter().map(|w| w.widget_type.as_str()).collect();
            assert_eq!(
                noms,
                widgets.to_vec(),
                "widgets de {ecran} (noms et ordre du tableau Structure)"
            );
            assert_eq!(
                def.widgets.len(),
                widgets.len(),
                "comptage de widgets de {ecran}"
            );
        }
        // `feed` (alpha.21, `./defaults.sdd` Tasks) : pleine largeur (`w=12`, `h=6`), sous
        // `artifacts` du défaut projet.
        let projet = defauts
            .default_for("project/4")
            .unwrap_or_else(|| panic!("project/4 doit avoir un défaut"));
        let artifacts = projet
            .widgets
            .iter()
            .find(|w| w.widget_type == "artifacts")
            .unwrap_or_else(|| panic!("le défaut projet porte artifacts"));
        let feed = projet
            .widgets
            .iter()
            .find(|w| w.widget_type == "feed")
            .unwrap_or_else(|| panic!("le défaut projet porte feed"));
        assert_eq!(feed.id, "w-feed", "l'identifiant du widget feed");
        assert_eq!((feed.x, feed.w, feed.h), (0, 12, 6), "feed pleine largeur");
        assert_eq!(
            artifacts.y + artifacts.h,
            feed.y,
            "feed est posé sous artifacts"
        );
        // `memory` (alpha.21, `./defaults.sdd` Tasks, `dsd/app/memory.md#P-2`) : pleine
        // largeur (`w=12`, `h=5`), sous `feed` du défaut projet.
        let memory = projet
            .widgets
            .iter()
            .find(|w| w.widget_type == "memory")
            .unwrap_or_else(|| panic!("le défaut projet porte memory"));
        assert_eq!(memory.id, "w-memory", "l'identifiant du widget memory");
        assert_eq!(
            (memory.x, memory.w, memory.h),
            (0, 12, 5),
            "memory pleine largeur"
        );
        assert_eq!(feed.y + feed.h, memory.y, "memory est posé sous feed");
        for illisible in ["", "Home", "project", "project/007", "sandbox/abc"] {
            assert_eq!(
                defauts.default_for(illisible),
                None,
                "{illisible:?} n'est pas un écran de vanyline"
            );
        }
    }

    /// Scenario: `les trois écrans ont un défaut` (branche `Must` des ids stables) — chaque
    /// widget de chaque défaut a pour `id` `w-<type>` : un utilisateur qui personnalise depuis
    /// le défaut repart de ces ids en dur.
    #[test]
    fn chaque_widget_d_un_defaut_a_pour_id_w_type() {
        let defauts = DefaultDashboards;
        for ecran in ["home", "project/3", "sandbox/3"] {
            let def = defauts
                .default_for(ecran)
                .unwrap_or_else(|| panic!("{ecran} doit avoir un défaut"));
            for widget in &def.widgets {
                assert_eq!(
                    widget.id,
                    format!("w-{}", widget.widget_type),
                    "l'identifiant du widget {} du défaut {ecran}",
                    widget.widget_type
                );
            }
        }
    }

    /// Scenario: `chaque défaut respecte les bornes d'écriture` — les mêmes garde-fous que le
    /// hook : la validation de la crate (bornes, ids uniques, types enregistrés dans le
    /// registre de `./registry.sdd` — un type inconnu y est un `MRD-DASHBOARDS-008`), sur un
    /// écran de la forme du défaut ; et, contrôle que la crate ne contracte pas
    /// (`validate.rs` : « aucun contrôle de chevauchement n'est contractuel ici »), l'absence
    /// de chevauchement entre les widgets d'un même défaut.
    #[test]
    fn chaque_defaut_respecte_les_bornes_ecriture() {
        crate::dashboards::configuration_garantie();
        let defauts = DefaultDashboards;
        for ecran in ["home", "project/3", "sandbox/3"] {
            let def = defauts
                .default_for(ecran)
                .unwrap_or_else(|| panic!("{ecran} doit avoir un défaut"));
            miryad_core::dashboards::validate_definition(&def, ecran).unwrap_or_else(|err| {
                panic!(
                    "le défaut {ecran} doit passer les bornes de la crate : {}",
                    err.code()
                )
            });
            for (i, a) in def.widgets.iter().enumerate() {
                for b in def.widgets.iter().skip(i + 1) {
                    let disjoint = u32::from(a.x) + u32::from(a.w) <= u32::from(b.x)
                        || u32::from(b.x) + u32::from(b.w) <= u32::from(a.x)
                        || u32::from(a.y) + u32::from(a.h) <= u32::from(b.y)
                        || u32::from(b.y) + u32::from(b.h) <= u32::from(a.y);
                    assert!(disjoint, "{ecran} : {} chevauche {}", a.id, b.id);
                }
            }
        }
    }
}
