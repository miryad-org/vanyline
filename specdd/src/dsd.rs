//! Extraction des documents DSD (`dsd/…`) : Open Issues et identifiants d'éléments
//! (`FR-n`, `AC-n`, `OI-n`, `DEC-n`) (cf. `./dsd.sdd`).

/// Document DSD analysé ; les lignes sont comptées à partir de 1.
// Le nom du type vient du contrat `dsd.sdd` (`DsdDocument`).
#[allow(clippy::module_name_repetitions)]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DsdDocument {
    /// Titre du document : premier titre de niveau 1 (`# …`), s'il y en a un.
    pub title: Option<String>,
    /// Entrées des sections d'Open Issues (« Open Issues » ou « Questions ouvertes »),
    /// dans l'ordre du document.
    pub open_issues: Vec<OpenIssue>,
    /// Identifiants d'éléments (`FR-n`, `AC-n`, `OI-n`, `DEC-n`), chaque occurrence avec
    /// sa ligne, dans l'ordre du document.
    pub ids: Vec<Id>,
}

/// Entrée d'une section d'Open Issues.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenIssue {
    /// Identifiant en tête de l'entrée (`OI-1`, …), s'il y en a un.
    pub id: Option<String>,
    /// Texte entier de l'entrée, lignes de continuation comprises, jointes par un espace.
    pub text: String,
    /// Ligne de la première ligne de l'entrée, à partir de 1.
    pub line: usize,
}

/// Identifiant d'élément cité dans un document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Id {
    /// Identifiant tel qu'écrit, par exemple `FR-3`.
    pub id: String,
    /// Ligne de l'occurrence, à partir de 1.
    pub line: usize,
}

/// Identifiants d'éléments extraits des documents DSD.
const ID_PREFIXES: [&str; 4] = ["FR", "AC", "OI", "DEC"];

/// Analyse un document DSD : titre, Open Issues et identifiants d'éléments.
///
/// Les lignes sont comptées à partir de 1. Une section d'Open Issues est un titre de
/// niveau 2 « Open Issues » ou « Questions ouvertes » ; chaque puce, puce numérotée ou
/// sous-titre de premier niveau y est une entrée, lignes de continuation comprises.
/// Un bloc de code clôturé n'ouvre ni section ni entrée.
#[must_use]
pub fn parse(text: &str) -> DsdDocument {
    let mut doc = DsdDocument::default();
    let mut in_code = false;
    let mut in_section = false;
    let mut current: Option<usize> = None;
    for (raw, number) in text.lines().zip(1_usize..) {
        let line = raw.trim_end();
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            in_code = !in_code;
            current = None;
            continue;
        }
        if in_code {
            continue;
        }
        push_ids(line, number, &mut doc.ids);
        match heading_level(line) {
            Some(1) => {
                if doc.title.is_none() {
                    doc.title = Some(heading_text(line));
                }
                in_section = false;
                current = None;
            }
            Some(2) => {
                in_section = is_open_issues_title(&heading_text(line));
                current = None;
            }
            Some(3) if in_section => {
                current = Some(doc.open_issues.len());
                doc.open_issues.push(OpenIssue {
                    id: None,
                    text: heading_text(line),
                    line: number,
                });
            }
            Some(_) if in_section => append_continuation(&mut doc.open_issues, current, trimmed),
            _ => {
                if !in_section {
                    continue;
                }
                if let Some(rest) = list_item_text(trimmed) {
                    let (id, text) = split_entry_id(rest);
                    current = Some(doc.open_issues.len());
                    doc.open_issues.push(OpenIssue {
                        id,
                        text,
                        line: number,
                    });
                } else if !trimmed.is_empty() {
                    append_continuation(&mut doc.open_issues, current, trimmed);
                }
            }
        }
    }
    doc
}

/// Niveau d'un titre Markdown (`#` à `######`, suivi d'un espace ou de rien), s'il y en a
/// un.
fn heading_level(line: &str) -> Option<usize> {
    let hashes = line.chars().take_while(|&c| c == '#').count();
    if hashes == 0 {
        return None;
    }
    let rest = &line[hashes..];
    if rest.is_empty() || rest.starts_with(' ') {
        Some(hashes)
    } else {
        None
    }
}

/// Texte d'un titre, sans les `#` ni les espaces de bordure.
fn heading_text(line: &str) -> String {
    line.trim_start_matches('#').trim().to_string()
}

/// Un titre de niveau 2 ouvre la section d'Open Issues s'il porte l'un des deux noms.
fn is_open_issues_title(title: &str) -> bool {
    matches!(title, "Open Issues" | "Questions ouvertes")
}

/// Texte d'une puce (`-`, `*`, `+`) ou d'une puce numérotée (`1.`, `1)`), s'il y en a un.
fn list_item_text(line: &str) -> Option<&str> {
    let mut chars = line.chars();
    let marker = chars.next()?;
    let rest = if matches!(marker, '-' | '*' | '+') {
        &line[1..]
    } else {
        let digits = line.chars().take_while(char::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        let (_, after_digits) = line.split_at(digits);
        after_digits
            .strip_prefix('.')
            .or_else(|| after_digits.strip_prefix(')'))?
    };
    if rest.is_empty() || rest.starts_with(' ') {
        Some(rest.trim_start())
    } else {
        None
    }
}

/// Sépare l'identifiant d'une entrée — `**OI-1:**`, `**OI-1**` ou `OI-1:` — de son
/// texte ; l'entrée est rendue telle quelle si aucun identifiant ne la tête.
fn split_entry_id(text: &str) -> (Option<String>, String) {
    let bold = text.starts_with("**");
    let body = text.strip_prefix("**").unwrap_or(text);
    for prefix in ID_PREFIXES {
        let Some(after) = body.strip_prefix(prefix) else {
            continue;
        };
        let Some(after_dash) = after.strip_prefix('-') else {
            continue;
        };
        let digit_count = after_dash.chars().take_while(char::is_ascii_digit).count();
        if digit_count == 0 {
            continue;
        }
        let (digits, rest) = after_dash.split_at(digit_count);
        let tail = if bold {
            rest.strip_prefix(":**").or_else(|| rest.strip_prefix("**"))
        } else {
            rest.strip_prefix(':')
        };
        let text = match tail {
            Some(tail) => tail.trim_start().to_string(),
            None => text.to_string(),
        };
        return (tail.map(|_| format!("{prefix}-{digits}")), text);
    }
    (None, text.to_string())
}

/// Ajoute une ligne de continuation au texte de l'entrée courante, jointe par un espace.
fn append_continuation(open_issues: &mut [OpenIssue], current: Option<usize>, line: &str) {
    let Some(issue) = current.and_then(|index| open_issues.get_mut(index)) else {
        return;
    };
    if !issue.text.is_empty() {
        issue.text.push(' ');
    }
    issue.text.push_str(line);
}

/// Ajoute à `ids` les identifiants d'éléments (`FR-n`, `AC-n`, `OI-n`, `DEC-n`) cités
/// dans une ligne, à la ligne `number`.
fn push_ids(line: &str, number: usize, ids: &mut Vec<Id>) {
    for prefix in ID_PREFIXES {
        for (index, _) in line.match_indices(prefix) {
            let before = line[..index].chars().next_back();
            if before.is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_')) {
                continue;
            }
            let Some(after) = index
                .checked_add(prefix.len())
                .and_then(|end| line.get(end..))
                .and_then(|tail| tail.strip_prefix('-'))
            else {
                continue;
            };
            let digit_count = after.chars().take_while(char::is_ascii_digit).count();
            if digit_count == 0 {
                continue;
            }
            let (digits, rest) = after.split_at(digit_count);
            if rest
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric())
            {
                continue;
            }
            ids.push(Id {
                id: format!("{prefix}-{digits}"),
                line: number,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Id, OpenIssue, parse};

    /// Scenario « deux titres et un faux ami » : un document avec « ## Questions
    /// ouvertes », des puces `**OI-1:**` sur plusieurs lignes, un bloc de code
    /// contenant « ## Open Issues » ; seules les entrées de la vraie section sont
    /// rendues, avec identifiant, texte et ligne ; un bloc de code ne fournit ni
    /// entrée ni identifiant.
    const DEUX_TITRES_ET_UN_FAUX_AMI: &str = "\
# Solution Design: Exemple

## Purpose

Texte citant FR-1.

## Questions ouvertes

- **OI-1:** première question,
  sur plusieurs lignes.
- **OI-2:** deuxième question, résolue quand même.
1. Troisième entrée numérotée.
### Un sous-titre de premier niveau

```text
## Open Issues

- **OI-99:** piège dans un bloc de code.
```

## References

- dsd/exemple.md
";

    #[test]
    fn scenario_deux_titres_et_un_faux_ami() {
        let doc = parse(DEUX_TITRES_ET_UN_FAUX_AMI);

        assert_eq!(
            doc.title.as_deref(),
            Some("Solution Design: Exemple"),
            "titre = premier titre de niveau 1"
        );

        let attendu = [
            OpenIssue {
                id: Some("OI-1".to_string()),
                text: "première question, sur plusieurs lignes.".to_string(),
                line: 9,
            },
            OpenIssue {
                id: Some("OI-2".to_string()),
                text: "deuxième question, résolue quand même.".to_string(),
                line: 11,
            },
            OpenIssue {
                id: None,
                text: "Troisième entrée numérotée.".to_string(),
                line: 12,
            },
            OpenIssue {
                id: None,
                text: "Un sous-titre de premier niveau".to_string(),
                line: 13,
            },
        ];
        assert_eq!(
            doc.open_issues, attendu,
            "entrées de la vraie section seulement, toute entrée est rendue \
             (même résolue), continuations jointes, sous-titre de premier niveau pris"
        );

        let ids: Vec<Id> = ["FR-1", "OI-1", "OI-2"]
            .iter()
            .zip([5, 9, 11])
            .map(|(id, line)| Id {
                id: (*id).to_string(),
                line,
            })
            .collect();
        assert_eq!(
            doc.ids, ids,
            "identifiants hors bloc de code, avec leur ligne ; le `OI-99` du bloc \
             de code n'est pas un identifiant du document"
        );

        // Le faux ami « ## Open Issues » du bloc de code n'a rien ouvert.
        assert!(
            !doc.open_issues
                .iter()
                .any(|entree| entree.text.contains("OI-99")),
            "le bloc de code clôturé n'ouvre ni section ni entrée"
        );
    }
}
