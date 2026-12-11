//! Types de la requête et de la réponse d'exécution d'un widget scripté — contrat :
//! `./model.sdd` (`dsd/app/widgets.md` `FR-7`, `FR-10`, `DEC-6`). Données pures
//! uniquement : aucune exécution, aucune validation, aucun accès base (`Must` de `./model.sdd`).
//! La sortie d'un widget est le type de la crate (`miryad_core::dashboards::WidgetOutput`) ; ce
//! fichier ne porte que l'enveloppe HTTP.

use serde::{Deserialize, Serialize};

/// Requête d'exécution d'un widget (`FR-2`, `DEC-6`) — le script n'y figure jamais : il est
/// relu dans la définition du tableau. Un champ inconnu est ignoré.
#[derive(Debug, Clone, Deserialize)]
pub struct RunRequest {
    /// Identifiant de ligne du tableau (celui que la résolution rend en `id`).
    pub dashboard: i32,
    /// Identifiant du widget dans ce tableau.
    pub widget: String,
    /// Relance malgré un résultat encore valide (`FR-6`, « actualiser »).
    #[serde(default)]
    pub refresh: bool,
    /// Nom K8s de la sandbox affichée — exigé pour un tableau d'écran `sandbox`.
    #[serde(default)]
    pub sandbox: Option<String>,
}

/// Erreur structurée d'un widget (`FR-7`) — code et message REPRIS de la crate, qui les rend
/// sans source de script, jeton ni URL.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts-rs", derive(ts_rs::TS))]
pub struct RunError {
    /// Identifiant `MRD-DASHBOARDS-NNN` de la crate.
    pub code: String,
    /// Message borné et sans contenu interne.
    pub message: String,
}

/// Réponse d'exécution : `status` vaut `"ready"` ou `"failed"` (`FR-10`).
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
#[cfg_attr(feature = "ts-rs", derive(ts_rs::TS))]
pub enum RunResponse {
    /// Résultat prêt : sortie validée de la crate (`WidgetOutput`), fraîcheur et durée du
    /// dernier calcul.
    Ready {
        output: miryad_core::dashboards::WidgetOutput,
        /// Instant du calcul, RFC 3339.
        computed_at: String,
        duration_ms: u64,
        cached: bool,
    },
    /// Échec de script (`FR-7`) : codes `MRD-DASHBOARDS-*` de la crate, jamais mis en cache.
    Failed { error: RunError },
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Scenario: `la réponse prête` — une sortie `bar` de la crate : `status` vaut `ready`,
    /// `output.type` vaut `bar`, et la fraîcheur du calcul est portée.
    #[test]
    fn la_reponse_prete_porte_la_sortie_et_sa_fraicheur() {
        let reponse = RunResponse::Ready {
            output: miryad_core::dashboards::WidgetOutput {
                widget_type: "bar".to_string(),
                config: json!({"data": [{"label": "ok", "value": 0.93}]}),
            },
            computed_at: "2026-11-17T10:00:00Z".to_string(),
            duration_ms: 120,
            cached: false,
        };

        let v = serde_json::to_value(&reponse).expect("la réponse est sérialisable");

        assert_eq!(v["status"], json!("ready"));
        assert_eq!(v["output"]["type"], json!("bar"));
        assert_eq!(
            v["output"]["config"],
            json!({"data": [{"label": "ok", "value": 0.93}]})
        );
        assert_eq!(v["computed_at"], json!("2026-11-17T10:00:00Z"));
        assert_eq!(v["duration_ms"], json!(120));
        assert_eq!(v["cached"], json!(false));
        assert!(
            v["output"].get("widget_type").is_none(),
            "la clé du type de widget est `type`, jamais `widget_type`"
        );
    }

    /// Scenario: `la réponse en échec` — un code de la crate (`MRD-DASHBOARDS-018`, plafond de
    /// durée) est repris TEL QUEL : `status` vaut `failed`, `error.code` vaut ce code.
    #[test]
    fn la_reponse_en_echec_porte_un_code_et_un_message() {
        let reponse = RunResponse::Failed {
            error: RunError {
                code: "MRD-DASHBOARDS-018".to_string(),
                message: "le script a dépassé sa limite de durée".to_string(),
            },
        };

        let v = serde_json::to_value(&reponse).expect("la réponse est sérialisable");

        assert_eq!(v["status"], json!("failed"));
        assert_eq!(v["error"]["code"], json!("MRD-DASHBOARDS-018"));
        assert_eq!(
            v["error"]["message"],
            json!("le script a dépassé sa limite de durée")
        );
    }

    /// `FR-2`, `DEC-6` : le script n'est jamais un champ de la requête. Un champ inconnu,
    /// dont `script`, est ignoré ; `refresh` et `sandbox` ont leurs défauts. (Non-régression :
    /// fige l'existant, passe d'emblée — c'est son rôle.)
    #[test]
    fn la_requete_ignore_un_script_fourni_par_le_client() {
        let requete: RunRequest = serde_json::from_value(json!({
            "dashboard": 7,
            "widget": "tests",
            "script": "loop {}"
        }))
        .expect("la requête minimale se désérialise");

        assert_eq!(requete.dashboard, 7);
        assert_eq!(requete.widget, "tests");
        assert!(!requete.refresh);
        assert_eq!(requete.sandbox, None);
    }

    /// `Exposes` de `./model.sdd` : export ts-rs des formes publiées (feature `ts-rs`).
    /// Régénère `packages/protocol/src/generated/widget-domain.ts` : le fichier déclare
    /// `RunResponse` et `RunError` et importe `WidgetOutput` depuis `./dashboards/` — le
    /// sélecteur émis par ts-rs (frère `"./WidgetOutput"`) est réécrit vers le répertoire
    /// d'export de la crate, où l'export ts-rs des types de miryad-core les écrit. L'import
    /// frère de `RunError` (déclaré dans CE fichier) est retiré : deux types d'un même fichier
    /// ne s'importent pas.
    #[cfg(feature = "ts-rs")]
    #[test]
    fn export_widget_types_ts() {
        use ts_rs::{Config, TS};
        let cfg = Config::from_env();
        // Réécriture des sélecteurs d'import ; aucune autre ligne ne change.
        let reecrire = |decl: String| -> String {
            let mut kept = decl
                .lines()
                .filter(|line| !line.contains("from \"./RunError\""))
                .map(|line| line.replace("\"./WidgetOutput\"", "\"./dashboards/WidgetOutput\""))
                .collect::<Vec<_>>()
                .join("\n");
            kept.push('\n');
            kept
        };
        let error =
            reecrire(<RunError as TS>::export_to_string(&cfg).expect("RunError exportable"));
        let response =
            reecrire(<RunResponse as TS>::export_to_string(&cfg).expect("RunResponse exportable"));
        let out = format!(
            "// Generated by vanyline-app (ts-rs) from app/src/widgets/model.rs.\n\
             // DO NOT EDIT — regenerate: cargo test -p vanyline-app --features ts-rs\n\n\
             {error}\n{response}\n"
        );
        let target = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../packages/protocol/src/generated/widget-domain.ts"
        );
        std::fs::write(target, out).expect("l'export s'écrit");

        let content = std::fs::read_to_string(target).expect("le fichier généré est relisible");
        for name in ["RunResponse", "RunError"] {
            assert!(
                content.contains(&format!("export type {name} ")),
                "{name} doit être déclaré en export type : {content}"
            );
        }
        assert!(
            content.contains("import type { WidgetOutput } from \"./dashboards/WidgetOutput\";"),
            "WidgetOutput doit être importé depuis ./dashboards/ : {content}"
        );
        assert!(
            !content.contains("export type WidgetOutput "),
            "WidgetOutput est celui de la crate, jamais redéclaré ici : {content}"
        );
        assert!(
            !content.contains("from \"./RunError\""),
            "RunError est déclaré dans ce fichier, jamais importé d'un frère : {content}"
        );
        assert!(
            !content.contains("widget_type"),
            "la clé du type de widget est `type`, jamais `widget_type` : {content}"
        );
    }
}
