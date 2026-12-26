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
        // Deux colonnes (Scenario `défaut projet en deux colonnes`, 2026-12-24) : la
        // colonne de travail `x=0, w=8` (sandboxes, workflows, runs) et la colonne de
        // contexte `x=8, w=4` (memory, feed, dashboards, artifacts) ; `usage` puis `chat`
        // pleine largeur sous les deux (Scenario `usage_dans_les_defauts`). Hauteurs
        // conservées, aucun chevauchement.
        construire_crate(json!({
            "title": "Projet",
            "layout": { "columns": 12 },
            "widgets": [
                { "id": "w-sandboxes",  "type": "sandboxes",  "config": {}, "x": 0, "y": 0,  "w": 8,  "h": 8 },
                { "id": "w-workflows",  "type": "workflows",  "config": {}, "x": 0, "y": 8,  "w": 8,  "h": 8 },
                { "id": "w-runs",       "type": "runs",       "config": {}, "x": 0, "y": 16, "w": 8,  "h": 6 },
                { "id": "w-memory",     "type": "memory",     "config": {}, "x": 8, "y": 0,  "w": 4,  "h": 5 },
                { "id": "w-feed",       "type": "feed",       "config": {}, "x": 8, "y": 6,  "w": 4,  "h": 6 },
                { "id": "w-dashboards", "type": "dashboards", "config": {}, "x": 8, "y": 12, "w": 4,  "h": 6 },
                { "id": "w-artifacts",  "type": "artifacts",  "config": {}, "x": 8, "y": 18, "w": 4,  "h": 8 },
                { "id": "w-usage",      "type": "usage",      "config": {}, "x": 0, "y": 26, "w": 12, "h": 6 },
                { "id": "w-chat",       "type": "chat",       "config": {}, "x": 0, "y": 32, "w": 12, "h": 10 }
            ]
        }))
    })
}

fn defaut_sandbox() -> &'static miryad_core::dashboards::DashboardDef {
    static DEF: OnceLock<miryad_core::dashboards::DashboardDef> = OnceLock::new();
    DEF.get_or_init(|| {
        // Santé du code en pleine largeur (Scenario `défaut sandbox, santé du code en
        // pleine largeur`, 2026-12-24) : `code-health` `w=12, h=10`, puis `workflows`,
        // `runs`, `usage` (Scenario `usage_dans_les_defauts`) et `chat` en pleine largeur
        // empilés sous lui ; hauteurs conservées, aucun chevauchement.
        construire_crate(json!({
            "title": "Sandbox",
            "layout": { "columns": 12 },
            "widgets": [
                { "id": "w-code-health", "type": "code-health", "config": {}, "x": 0, "y": 0,  "w": 12, "h": 10 },
                { "id": "w-workflows",   "type": "workflows",   "config": {}, "x": 0, "y": 10, "w": 12, "h": 8 },
                { "id": "w-runs",        "type": "runs",        "config": {}, "x": 0, "y": 18, "w": 12, "h": 6 },
                { "id": "w-usage",       "type": "usage",       "config": {}, "x": 0, "y": 24, "w": 12, "h": 6 },
                { "id": "w-chat",        "type": "chat",        "config": {}, "x": 0, "y": 30, "w": 12, "h": 10 }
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
        // Ordre du tableau Structure — pour l'écran projet, le Scenario
        // `défaut projet en deux colonnes` (2026-12-24) remplace la ligne du tableau.
        let attendu: [(&str, &[&str]); 3] = [
            ("home", &["projects", "sandboxes", "runs", "chat"]),
            (
                "project/4",
                &[
                    "sandboxes",
                    "workflows",
                    "runs",
                    "memory",
                    "feed",
                    "dashboards",
                    "artifacts",
                    "usage",
                    "chat",
                ],
            ),
            (
                "sandbox/4",
                &["code-health", "workflows", "runs", "usage", "chat"],
            ),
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

    /// Scenario: `défaut projet en deux colonnes` (`./defaults.sdd`, 2026-12-24) — la
    /// colonne de travail `x=0, w=8` porte `sandboxes`, `workflows`, `runs` (dans cet
    /// ordre de `y`) et la colonne de contexte `x=8, w=4` porte `memory`, `feed`,
    /// `dashboards`, `artifacts` ; `chat` reste pleine largeur sous les deux ; l'ordre
    /// de la liste est celui-ci. Ce Scenario remplace, pour l'écran projet, la ligne du
    /// tableau Structure et les placements décrits plus haut ; les hauteurs actuelles
    /// sont conservées (aucun chevauchement).
    #[test]
    fn defaut_projet_en_deux_colonnes() {
        let def = DefaultDashboards
            .default_for("project/1")
            .unwrap_or_else(|| panic!("project/1 doit avoir un défaut"));
        let noms: Vec<&str> = def.widgets.iter().map(|w| w.widget_type.as_str()).collect();
        assert_eq!(
            noms,
            [
                "sandboxes",
                "workflows",
                "runs",
                "memory",
                "feed",
                "dashboards",
                "artifacts",
                "usage",
                "chat",
            ],
            "ordre de la liste du défaut projet"
        );
        // (id, x, y, w, h) — colonne de travail x=0 w=8, colonne de contexte x=8 w=4,
        // puis `usage` pleine largeur et `chat` pleine largeur sous les deux.
        let positions: [(&str, u16, u16, u16, u16); 9] = [
            ("w-sandboxes", 0, 0, 8, 8),
            ("w-workflows", 0, 8, 8, 8),
            ("w-runs", 0, 16, 8, 6),
            ("w-memory", 8, 0, 4, 5),
            ("w-feed", 8, 6, 4, 6),
            ("w-dashboards", 8, 12, 4, 6),
            ("w-artifacts", 8, 18, 4, 8),
            ("w-usage", 0, 26, 12, 6),
            ("w-chat", 0, 32, 12, 10),
        ];
        for (id, x, y, w, h) in positions {
            let widget = def
                .widgets
                .iter()
                .find(|wit| wit.id == id)
                .unwrap_or_else(|| panic!("le défaut projet porte {id}"));
            assert_eq!(
                (widget.x, widget.y, widget.w, widget.h),
                (x, y, w, h),
                "position de {id}"
            );
        }
    }

    /// Scenario: `défaut sandbox, santé du code en pleine largeur` (`./defaults.sdd`,
    /// 2026-12-24) — `code-health` est en `x=0, y=0, w=12, h=10`, `workflows` en `w=12`
    /// sous lui, puis `runs` et `chat` en pleine largeur. Ce Scenario remplace, pour
    /// l'écran sandbox, les placements décrits plus haut ; les hauteurs que le Scenario ne
    /// fixe pas sont conservées (aucun chevauchement). « Un dashboard personnalisé par un
    /// utilisateur n'est pas touché » relève de `./resolve.sdd`, hors de ce fichier.
    #[test]
    fn defaut_sandbox_sante_du_code_en_pleine_largeur() {
        let def = DefaultDashboards
            .default_for("sandbox/1")
            .unwrap_or_else(|| panic!("sandbox/1 doit avoir un défaut"));
        let noms: Vec<&str> = def.widgets.iter().map(|w| w.widget_type.as_str()).collect();
        assert_eq!(
            noms,
            ["code-health", "workflows", "runs", "usage", "chat"],
            "ordre de la liste du défaut sandbox (tableau Structure)"
        );
        // (id, x, y, w, h) — tout en pleine largeur (`w=12`, `x=0`), empilé de haut en
        // bas : `code-health` h=10 fixé par le Scenario, hauteurs des autres conservées.
        let positions: [(&str, u16, u16, u16, u16); 5] = [
            ("w-code-health", 0, 0, 12, 10),
            ("w-workflows", 0, 10, 12, 8),
            ("w-runs", 0, 18, 12, 6),
            ("w-usage", 0, 24, 12, 6),
            ("w-chat", 0, 30, 12, 10),
        ];
        for (id, x, y, w, h) in positions {
            let widget = def
                .widgets
                .iter()
                .find(|wit| wit.id == id)
                .unwrap_or_else(|| panic!("le défaut sandbox porte {id}"));
            assert_eq!(
                (widget.x, widget.y, widget.w, widget.h),
                (x, y, w, h),
                "position de {id}"
            );
        }
    }

    /// Scenario: `usage_dans_les_defauts` (`./defaults.sdd`,
    /// `dsd/workspaces/observability.md#FR-15`) — les défauts `project/1` et `sandbox/1`
    /// portent chacun `w-usage`, en pleine largeur (`x=0`, `w=12`), juste avant `chat`,
    /// sans chevauchement avec un autre widget du même défaut.
    #[test]
    fn usage_dans_les_defauts() {
        let defauts = DefaultDashboards;
        for ecran in ["project/1", "sandbox/1"] {
            let def = defauts
                .default_for(ecran)
                .unwrap_or_else(|| panic!("{ecran} doit avoir un défaut"));
            let noms: Vec<&str> = def.widgets.iter().map(|w| w.id.as_str()).collect();
            let offset_usage = noms
                .iter()
                .position(|id| *id == "w-usage")
                .unwrap_or_else(|| panic!("{ecran} porte w-usage"));
            assert_eq!(
                noms.get(offset_usage + 1),
                Some(&"w-chat"),
                "{ecran} : w-usage est juste avant w-chat"
            );
            let usage = def
                .widgets
                .iter()
                .find(|w| w.id == "w-usage")
                .unwrap_or_else(|| panic!("{ecran} porte w-usage"));
            assert_eq!(
                (usage.x, usage.w),
                (0, 12),
                "{ecran} : w-usage est en pleine largeur"
            );
            for autre in def.widgets.iter().filter(|w| w.id != "w-usage") {
                let disjoint = u32::from(usage.x) + u32::from(usage.w) <= u32::from(autre.x)
                    || u32::from(autre.x) + u32::from(autre.w) <= u32::from(usage.x)
                    || u32::from(usage.y) + u32::from(usage.h) <= u32::from(autre.y)
                    || u32::from(autre.y) + u32::from(autre.h) <= u32::from(usage.y);
                assert!(disjoint, "{ecran} : w-usage chevauche {}", autre.id);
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
