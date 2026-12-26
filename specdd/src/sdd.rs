//! Analyse structurelle d'un fichier `.sdd` (`SpecDD` 1.6) : ce dont la liste et le LSP ont
//! besoin, rien de plus (cf. `./sdd.sdd`).

/// Document `.sdd` analysé ; les lignes sont comptées à partir de 1.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Document {
    /// Valeur de la ligne `Spec:` du document, s'il y en a une.
    pub title: Option<String>,
    /// Sections de premier niveau (`Nom:` en colonne 0, sans valeur en ligne), dans l'ordre.
    pub sections: Vec<Section>,
    /// Tâches lues dans les sections `Tasks`, dans l'ordre du fichier.
    pub tasks: Vec<Task>,
    /// En-têtes `Scenario:` du document, dans l'ordre du fichier.
    pub scenarios: Vec<Scenario>,
    /// Chemins cités dans le document (`./x`, `/x`, `dsd/…#FR-n`), avec leur ligne.
    pub references: Vec<Reference>,
}

/// Section de premier niveau d'un document, déclarée par `Nom:` en colonne 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    /// Nom de la section, sans les deux-points.
    pub name: String,
    /// Ligne de l'en-tête, à partir de 1.
    pub line: usize,
}

/// Tâche d'une section `Tasks`, après exactement deux espaces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    /// Marqueur parmi `[ ]`, `[x]`, `[X]`, `[-]`, `[!]`, `[?]`.
    pub marker: String,
    /// Identifiant `#n` présent au début du texte, s'il y en a un.
    pub id: Option<String>,
    /// Texte entier de la tâche, continuations indentées comprises, jointes par un espace.
    pub text: String,
    /// Ligne du marqueur, à partir de 1.
    pub line: usize,
}

/// Scénario d'un document, déclaré par `Scenario: <nom>` en colonne 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scenario {
    /// Nom du scénario, après `Scenario:`.
    pub name: String,
    /// Ligne de l'en-tête, à partir de 1.
    pub line: usize,
}

/// Chemin cité dans un document (`./x`, `/x` ou `dsd/…`, ancre `#FR-n` comprise).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    /// Texte du chemin, tel que cité.
    pub path: String,
    /// Ligne de la citation, à partir de 1.
    pub line: usize,
}

/// Marqueurs de tâche reconnus par la norme `SpecDD` 1.6.
const MARKERS: [&str; 6] = ["[ ]", "[x]", "[X]", "[-]", "[!]", "[?]"];

/// Analyse un contenu `.sdd` : titre, sections, tâches, scénarios et chemins cités.
///
/// Les lignes sont comptées à partir de 1. Les tâches ne sont lues que dans les sections
/// `Tasks`, après exactement deux espaces ; les lignes plus indentées qui suivent
/// continuent le texte de la tâche. Tout autre contenu est ignoré sans erreur.
#[must_use]
pub fn parse(text: &str) -> Document {
    let mut doc = Document::default();
    let mut in_tasks = false;
    let mut open_task: Option<usize> = None;
    for (raw, number) in text.lines().zip(1_usize..) {
        let content = raw.trim_end();
        if content.is_empty() {
            continue;
        }
        push_references(content, number, &mut doc.references);
        let indent = content
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .count();
        if indent == 0 {
            if let Some(name) = content.strip_prefix("Scenario:") {
                doc.scenarios.push(Scenario {
                    name: name.trim().to_string(),
                    line: number,
                });
            } else if let Some(title) = content.strip_prefix("Spec:") {
                if doc.title.is_none() {
                    doc.title = Some(title.trim().to_string());
                }
            } else if let Some(section) = section_name(content) {
                doc.sections.push(Section {
                    name: section.to_string(),
                    line: number,
                });
            }
            in_tasks = content == "Tasks:";
            open_task = None;
        } else if in_tasks && indent == 2 {
            match parse_task(content, number) {
                Some(task) => {
                    open_task = Some(doc.tasks.len());
                    doc.tasks.push(task);
                }
                None => open_task = None,
            }
        } else if in_tasks
            && indent > 2
            && let Some(index) = open_task
        {
            let continuation = content.trim();
            if !continuation.is_empty() {
                let task = &mut doc.tasks[index];
                if !task.text.is_empty() {
                    task.text.push(' ');
                }
                task.text.push_str(continuation);
            }
        }
    }
    doc
}

/// Renvoie le nom d'une section de premier niveau (`Nom:` en colonne 0, sans valeur en
/// ligne), s'il y en a un.
fn section_name(content: &str) -> Option<&str> {
    let (name, value) = content.split_once(':')?;
    if !value.is_empty() {
        return None;
    }
    let mut chars = name.chars();
    let first = chars.next()?;
    if !first.is_ascii_alphabetic() || !chars.all(|c| c.is_ascii_alphabetic() || c == ' ') {
        return None;
    }
    Some(name)
}

/// Analyse une ligne de tâche : indentée d'exactement deux espaces, puis un marqueur,
/// un espace, puis le texte (identifiant `#n` éventuel).
fn parse_task(content: &str, number: usize) -> Option<Task> {
    let rest = content.strip_prefix("  ")?;
    let (marker, after_marker) = MARKERS
        .iter()
        .find_map(|marker| rest.strip_prefix(marker).map(|tail| (*marker, tail)))?;
    let body = after_marker.strip_prefix(' ')?;
    let (id, text) = split_id(body.trim());
    Some(Task {
        marker: (*marker).to_string(),
        id,
        text: text.to_string(),
        line: number,
    })
}

/// Sépare le texte d'une tâche en un identifiant `#n` éventuel et le texte restant.
fn split_id(text: &str) -> (Option<String>, &str) {
    if let Some(after_hash) = text.strip_prefix('#') {
        let digit_count = after_hash.chars().take_while(char::is_ascii_digit).count();
        if digit_count > 0 {
            let (digits, rest) = after_hash.split_at(digit_count);
            return (Some(format!("#{digits}")), rest.trim_start());
        }
    }
    (None, text)
}

/// Ajoute à `references` les chemins cités (`./x`, `/x`, `dsd/…`, ancre comprise) d'une
/// ligne, à la ligne `number`.
fn push_references(content: &str, number: usize, references: &mut Vec<Reference>) {
    let mut token = String::new();
    for ch in content.chars().chain(std::iter::once(' ')) {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '/' | '_' | '-' | '#') {
            token.push(ch);
        } else if !token.is_empty() {
            if is_reference(&token) {
                references.push(Reference {
                    path: token.clone(),
                    line: number,
                });
            }
            token.clear();
        }
    }
}

/// Un jeton est une référence s'il commence par `./`, `dsd/` ou `/`, suivi d'un caractère
/// de nom.
fn is_reference(token: &str) -> bool {
    let body = token
        .strip_prefix("./")
        .or_else(|| token.strip_prefix("dsd/"))
        .or_else(|| token.strip_prefix('/'));
    body.is_some_and(|rest| {
        rest.chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

#[cfg(test)]
mod tests {
    use super::{Scenario, parse};
    use std::path::Path;

    /// Scenario « tâches et continuations » : une section `Tasks` avec chaque marqueur,
    /// un `#3`, une tâche sur trois lignes, puis un `Scenario` citant `[ ]` ; chaque tâche
    /// a son marqueur, son identifiant, son texte entier et sa ligne ; rien n'est pris hors
    /// de `Tasks`.
    const TACHES_ET_CONTINUATIONS: &str = "\
Spec: Tâches et continuations

Purpose:
  Exemple.

Tasks:
  [ ] ouverte
  [x] faite
  [X] FAITE majeure
  [-] écartée
  [!] bloquée
  [?] question
  [ ] #3 numérotée
  [ ] sur plusieurs lignes,
    la suite indentée,
    et encore une.

Must:
  Rien de spécial.

Scenario: scénario citant un marqueur
  Given un texte citant [ ] et [?]
  Then ce ne sont pas des tâches
";

    #[test]
    fn scenario_taches_et_continuations() {
        let doc = parse(TACHES_ET_CONTINUATIONS);

        let markers: Vec<&str> = doc.tasks.iter().map(|t| t.marker.as_str()).collect();
        assert_eq!(
            markers,
            ["[ ]", "[x]", "[X]", "[-]", "[!]", "[?]", "[ ]", "[ ]"],
            "un marqueur par tâche, dans l'ordre du fichier"
        );

        let ids: Vec<Option<&str>> = doc.tasks.iter().map(|t| t.id.as_deref()).collect();
        assert_eq!(
            ids,
            [None, None, None, None, None, None, Some("#3"), None],
            "l'identifiant #n n'est présent que quand il figure dans la tâche"
        );

        let texts: Vec<&str> = doc.tasks.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "ouverte",
                "faite",
                "FAITE majeure",
                "écartée",
                "bloquée",
                "question",
                "numérotée",
                "sur plusieurs lignes, la suite indentée, et encore une.",
            ],
            "texte entier, continuations indentées jointes au texte ; le `[ ]` et le `[?]` \
             cités dans le Scenario ne sont pas des tâches"
        );

        let lines: Vec<usize> = doc.tasks.iter().map(|t| t.line).collect();
        assert_eq!(lines, [7, 8, 9, 10, 11, 12, 13, 14], "lignes à partir de 1");

        assert_eq!(
            doc.scenarios,
            [Scenario {
                name: "scénario citant un marqueur".to_string(),
                line: 21,
            }],
            "le scénario est détecté avec son nom et sa ligne"
        );
    }

    /// Attentes de la CLI pour une tâche : ligne, identifiant, marqueur et texte.
    #[derive(Debug)]
    struct Attente {
        ligne: usize,
        id: Option<String>,
        marqueur: String,
        texte: String,
    }

    /// Scenario « accord avec la CLI » : les tâches analysées sur les specs d'exemple de
    /// `specdd/tests/fixtures/` ont, contre la sortie versionnée de
    /// `specdd inspect --section Tasks --format json-extended` (`inspect.json`,
    /// `specdd@1.2.0`), les mêmes marqueurs, textes, identifiants et lignes.
    #[test]
    fn scenario_acord_avec_la_cli() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let inspect: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(fixtures.join("inspect.json")).unwrap())
                .unwrap();

        // Attentes de la CLI : par spec, les tâches qu'elle contient.
        let mut attendu: Vec<(String, Vec<Attente>)> = Vec::new();
        for spec in inspect["specs"].as_array().unwrap() {
            let path = spec["path"].as_str().unwrap().to_string();
            let mut taches = Vec::new();
            for section in spec["sections"]["Tasks"].as_array().unwrap() {
                for entree in section["entries"].as_array().unwrap() {
                    taches.push(Attente {
                        ligne: usize::try_from(entree["lineNumber"].as_u64().unwrap()).unwrap(),
                        id: entree["task"]["id"].as_str().map(str::to_string),
                        marqueur: entree["task"]["marker"].as_str().unwrap().to_string(),
                        texte: entree["task"]["text"].as_str().unwrap().to_string(),
                    });
                }
            }
            attendu.push((path, taches));
        }
        assert!(
            !attendu.is_empty(),
            "inspect.json doit contenir des specs avec des tâches"
        );

        // Les deux côtés portent sur les mêmes specs d'exemple.
        let mut fichiers: Vec<String> = std::fs::read_dir(&fixtures)
            .unwrap()
            .map(|entree| entree.unwrap().path())
            .filter(|chemin| {
                chemin
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("sdd"))
            })
            .map(|chemin| chemin.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        fichiers.sort();
        let mut attendus: Vec<&str> = attendu.iter().map(|(p, _)| p.as_str()).collect();
        attendus.sort_unstable();
        assert_eq!(fichiers, attendus, "mêmes specs d'exemple des deux côtés");

        for (path, attendu_taches) in &attendu {
            let texte = std::fs::read_to_string(fixtures.join(path)).unwrap();
            let doc = parse(&texte);
            assert_eq!(
                doc.tasks.len(),
                attendu_taches.len(),
                "{path} : même nombre de tâches que dans la sortie de la CLI"
            );
            for (tache, attente) in doc.tasks.iter().zip(attendu_taches) {
                assert_eq!(
                    tache.line, attente.ligne,
                    "{path} : ligne de la tâche {}",
                    attente.marqueur
                );
                assert_eq!(
                    tache.id.as_deref(),
                    attente.id.as_deref(),
                    "{path} : identifiant de la tâche {}",
                    attente.marqueur
                );
                assert_eq!(tache.marker, attente.marqueur, "{path} : marqueur");
                assert_eq!(tache.text, attente.texte, "{path} : texte");
            }
        }
    }
}
