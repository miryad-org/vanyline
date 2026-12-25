//! Parseur pur d'un journal SARIF 2.1.0 vers [`Issue`] : premier usage
//! `ansible-lint --format sarif` (`dsd/sandbox/ansible.md#FR-6`). Les règles viennent
//! de la configuration du projet ; ce module ne fait que normaliser leur sortie.

use serde::Deserialize;
use std::path::Path;

use crate::error::HealthError;
use crate::report::Issue;
use crate::report::Severity;

/// Journal SARIF 2.1.0 : un objet portant `runs[]`.
#[derive(Debug, Deserialize)]
struct SarifLog {
    runs: Vec<SarifRun>,
}

/// Un run SARIF : un outil et ses résultats.
#[derive(Debug, Deserialize)]
struct SarifRun {
    #[serde(default)]
    results: Vec<SarifResult>,
}

/// Résultat SARIF : un défaut localisé (ou non).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SarifResult {
    level: Option<String>,
    #[serde(default)]
    message: SarifMessage,
    #[serde(default)]
    locations: Vec<SarifLocation>,
    rule_id: Option<String>,
}

/// Message d'un résultat (`message.text`).
#[derive(Debug, Default, Deserialize)]
struct SarifMessage {
    #[serde(default)]
    text: String,
}

/// Localisation d'un résultat (`locations[]`).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SarifLocation {
    physical_location: Option<SarifPhysicalLocation>,
}

/// Localisation physique : artefact + région.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SarifPhysicalLocation {
    artifact_location: Option<SarifArtifactLocation>,
    region: Option<SarifRegion>,
}

/// Artefact localisé (`artifactLocation.uri`).
#[derive(Debug, Deserialize)]
struct SarifArtifactLocation {
    uri: String,
}

/// Région d'un artefact ; `startColumn` facultative (défaut 1).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SarifRegion {
    start_line: Option<u32>,
    start_column: Option<u32>,
}

/// Parseur pur d'un journal SARIF 2.1.0 vers une liste triée et dédoublonnée d'[`Issue`] :
/// l'analyse statique Ansible (`ansible-lint --format sarif`). Une Issue par résultat
/// localisé : `path` = l'`uri` (relative au `cwd` de la vérification, ou `file://` absolu)
/// relativisée à `root`, séparateur `/` ; `line` = `startLine` ; `column` = `startColumn`,
/// 1 si absente ; `code` = `ruleId` ; sévérité `warning` pour le niveau `warning` ou
/// `note`, `error` sinon (niveau absent compris) ; `message` = `message.text`. Un résultat
/// sans localisation ou hors de `root` est ignoré. Aucun résultat, ou `runs` vide : liste
/// vide.
///
/// * `stdout` — journal SARIF (objet JSON portant `runs[]`).
/// * `root` — racine du dépôt (relativisation).
/// * `check_id` — identifiant de la vérification émettrice.
///
/// Distingue « aucun défaut » de « sortie illisible » : une sortie vide est illisible, un
/// journal SARIF sans résultat ne l'est pas. Pure : ne lit pas le système de fichiers.
///
/// # Errors
///
/// Retourne [`HealthError::InvalidCheck`] si la sortie est vide ou n'est pas un objet JSON
/// portant un tableau `runs` — c'est la vérification qui est « inexploitable » (le runner
/// la marque `errored`), jamais un vert.
pub fn parse_sarif(stdout: &str, root: &Path, check_id: &str) -> Result<Vec<Issue>, HealthError> {
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return Err(HealthError::InvalidCheck {
            id: check_id.to_string(),
            reason: "sortie vide : journal SARIF absent".to_string(),
        });
    }
    let log: SarifLog = serde_json::from_str(trimmed).map_err(|e| HealthError::InvalidCheck {
        id: check_id.to_string(),
        reason: e.to_string(),
    })?;
    let mut issues = Vec::new();
    for run in &log.runs {
        for result in &run.results {
            if let Some(issue) = issue_of(result, root, check_id) {
                issues.push(issue);
            }
        }
    }
    sort_dedup(&mut issues);
    Ok(issues)
}

/// Issue d'un résultat localisé ; `None` si le résultat n'a ni artefact, ni région, ni
/// `startLine`, ou si son `uri` est hors de `root`.
fn issue_of(result: &SarifResult, root: &Path, check_id: &str) -> Option<Issue> {
    let location = result.locations.first()?;
    let physical = location.physical_location.as_ref()?;
    let artifact = physical.artifact_location.as_ref()?;
    let region = physical.region.as_ref()?;
    let line = region.start_line?;
    let path = relativize(&artifact.uri, root)?;
    let severity = match result.level.as_deref() {
        Some("warning" | "note") => Severity::Warning,
        _ => Severity::Error,
    };
    Some(Issue {
        check_id: check_id.to_string(),
        path,
        line,
        column: region.start_column.unwrap_or(1),
        severity,
        code: result.rule_id.clone(),
        message: result.message.text.clone(),
    })
}

/// Rend une `uri` SARIF relative à `root` (séparateur `/`, `./` retiré). Gère le chemin
/// relatif au `cwd` de la vérification et l'`uri` absolue `file://`. Une uri hors de
/// `root` donne `None` (résultat ignoré).
fn relativize(uri: &str, root: &Path) -> Option<String> {
    if uri.is_empty() {
        return None;
    }
    let path_part = uri.strip_prefix("file://").unwrap_or(uri);
    let joined = if path_part.starts_with('/') {
        Path::new(path_part)
            .strip_prefix(root)
            .ok()?
            .to_str()?
            .to_string()
    } else {
        path_part.to_string()
    };
    let mut parts: Vec<&str> = Vec::new();
    for component in joined.split('/') {
        match component {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        return None;
    }
    Some(parts.join("/"))
}

/// Tri total par `(path, line, column, code)` puis dédoublonnage sur
/// `(path, line, column, code, message)`, comme `ruff_json`.
fn sort_dedup(issues: &mut Vec<Issue>) {
    issues.sort_by(|a, b| {
        (&a.path, a.line, a.column, a.code.as_deref()).cmp(&(
            &b.path,
            b.line,
            b.column,
            b.code.as_deref(),
        ))
    });
    issues.dedup_by(|a, b| {
        a.path == b.path
            && a.line == b.line
            && a.column == b.column
            && a.code == b.code
            && a.message == b.message
    });
}

#[cfg(test)]
mod tests {
    use super::parse_sarif;
    use crate::error::HealthError;
    use crate::report::Severity;
    use std::path::Path;

    fn parse(stdout: &str) -> Result<Vec<crate::report::Issue>, HealthError> {
        parse_sarif(stdout, Path::new("/repo"), "ansible-lint")
    }

    /// Journal SARIF 2.1.0 minimal portant `results` (forme relevée sur `ansible-lint` 26.11.1).
    fn sarif(results: &serde_json::Value) -> String {
        format!(
            r#"{{"version":"2.1.0","runs":[{{"tool":{{"driver":{{"name":"ansible-lint"}}}},"results":{results}}}]}}"#
        )
    }

    /// Scenario `defaut_simple` — un résultat `fqcn[action-core]`, niveau `error`, uri
    /// relative, ligne 3, root `/repo`.
    #[test]
    fn defaut_simple() {
        let stdout = r#"{"$schema":"https://schemastore.azurewebsites.net/schemas/json/sarif-2.1.0-rtm.5.json","version":"2.1.0","runs":[{"tool":{"driver":{"name":"ansible-lint","version":"26.11.1","rules":[{"id":"fqcn[action-core]","defaultConfiguration":{"level":"warning"}}]}},"columnKind":"utf16CodeUnits","results":[{"ruleId":"fqcn[action-core]","level":"error","message":{"text":"Use FQCN to reference action modules"},"locations":[{"physicalLocation":{"artifactLocation":{"uri":"roles/web/tasks/main.yml","uriBaseId":"SRCROOT"},"region":{"startLine":3}}}]}],"originalUriBaseIds":{"SRCROOT":{"uri":"file:///repo/"}}}]}"#;
        let issues = parse(stdout).expect("journal SARIF valide");
        assert_eq!(issues.len(), 1);
        let issue = &issues[0];
        assert_eq!(issue.check_id, "ansible-lint");
        assert_eq!(issue.path, "roles/web/tasks/main.yml");
        assert_eq!(issue.line, 3);
        assert_eq!(issue.column, 1, "startColumn absente ⇒ colonne 1");
        assert_eq!(issue.code.as_deref(), Some("fqcn[action-core]"));
        assert_eq!(issue.severity, Severity::Error);
        assert_eq!(
            issue.message, "Use FQCN to reference action modules",
            "message = message.text"
        );
    }

    /// Scenario `aucun_defaut` — un journal SARIF sans résultat n'est PAS illisible :
    /// liste vide (contrairement à la sortie vide).
    #[test]
    fn aucun_defaut() {
        let issues = parse(r#"{"version":"2.1.0","runs":[{"results":[]}]}"#)
            .expect("journal sans résultat exploitable");
        assert_eq!(issues, Vec::new());
    }

    /// Scenario `sortie_vide_ou_illisible` — la chaîne vide et un texte non JSON rendent
    /// `InvalidCheck` : « sortie illisible », jamais un vert.
    #[test]
    fn sortie_vide_ou_illisible() {
        for sortie in ["", "ERROR! couldn't resolve module"] {
            let err = parse(sortie).expect_err("sortie vide ou illisible");
            match err {
                HealthError::InvalidCheck { id, .. } => assert_eq!(id, "ansible-lint"),
                other => panic!("attendu InvalidCheck, obtenu {other:?}"),
            }
        }
    }

    /// Scenario `resultat_hors_racine_ou_sans_position` — un résultat dont l'uri est hors
    /// de `root` (`file:///tmp/x.yml` avec root `/repo`) et un résultat sans
    /// `locations` sont ignorés.
    #[test]
    fn resultat_hors_racine_ou_sans_position() {
        let stdout = sarif(&serde_json::json!([
            {
                "ruleId": "external",
                "level": "error",
                "message": { "text": "hors racine" },
                "locations": [{
                    "physicalLocation": {
                        "artifactLocation": { "uri": "file:///tmp/x.yml" },
                        "region": { "startLine": 1 }
                    }
                }]
            },
            {
                "ruleId": "sans-position",
                "level": "warning",
                "message": { "text": "sans localisation" },
                "locations": []
            }
        ]));
        let issues = parse(&stdout).expect("journal SARIF valide");
        assert_eq!(issues, Vec::new());
    }

    /// Clause Returns (additionnel) — sévérités : `warning`/`note` → warning, niveau
    /// absent → error ; colonne : `startColumn` repris, 1 si absente.
    #[test]
    fn severites_et_colonnes() {
        let stdout = sarif(&serde_json::json!([
            {
                "ruleId": "a",
                "level": "warning",
                "message": { "text": "w" },
                "locations": [{
                    "physicalLocation": {
                        "artifactLocation": { "uri": "a.yml" },
                        "region": { "startLine": 1, "startColumn": 7 }
                    }
                }]
            },
            {
                "ruleId": "b",
                "level": "note",
                "message": { "text": "n" },
                "locations": [{
                    "physicalLocation": {
                        "artifactLocation": { "uri": "b.yml" },
                        "region": { "startLine": 2 }
                    }
                }]
            },
            {
                "ruleId": "c",
                "message": { "text": "e" },
                "locations": [{
                    "physicalLocation": {
                        "artifactLocation": { "uri": "c.yml" },
                        "region": { "startLine": 3 }
                    }
                }]
            }
        ]));
        let issues = parse(&stdout).expect("journal SARIF valide");
        assert_eq!(issues.len(), 3, "trié par path : a.yml, b.yml, c.yml");
        assert_eq!(issues[0].path, "a.yml");
        assert_eq!(issues[0].severity, Severity::Warning);
        assert_eq!(issues[0].column, 7, "startColumn repris");
        assert_eq!(issues[1].path, "b.yml");
        assert_eq!(issues[1].severity, Severity::Warning, "note ⇒ warning");
        assert_eq!(issues[1].column, 1);
        assert_eq!(issues[2].path, "c.yml");
        assert_eq!(issues[2].severity, Severity::Error, "niveau absent ⇒ error");
    }
}
