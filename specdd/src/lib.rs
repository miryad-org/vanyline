#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::assert_is_empty
    )
)]

//! Crate feuille `vanyline-specdd` : lire les specs `.sdd` et les documents DSD d'un dépôt
//! (cf. `./lib.sdd`). Source unique pour la sandbox (liste, outil des agents) et le serveur
//! LSP. Aucune dépendance à vanyline : le crate est extractible. La CLI `specdd` reste
//! l'autorité sur les règles de la norme ; ce crate lit, il ne valide pas.
//!
//! Modules : [`sdd`] — analyse structurelle d'un fichier `.sdd` ; [`dsd`] — Open Issues
//! et identifiants d'éléments d'un document DSD ; [`error`] — échec de lecture d'un
//! fichier pendant la collecte.

pub mod dsd;
pub mod error;
pub mod sdd;

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use crate::error::Error;

/// Genre d'un élément ouvert listé par [`collect`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Tâche `[ ]` d'une section `Tasks`.
    TaskOpen,
    /// Tâche `[!]` d'une section `Tasks`.
    TaskBlocked,
    /// Tâche `[?]` d'une section `Tasks`.
    TaskQuestion,
    /// Entrée d'une section d'Open Issues d'un document DSD.
    OpenIssue,
}

/// Élément ouvert relevé dans un dépôt par [`collect`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Item {
    /// Genre de l'élément.
    pub kind: Kind,
    /// Chemin du fichier, relatif à la racine.
    pub path: String,
    /// Ligne de l'élément, à partir de 1.
    pub line: usize,
    /// Composant du fichier : premier segment du chemin relatif, `dsd/<domaine>` pour un
    /// document situé dans le répertoire d'un domaine DSD, `""` à la racine.
    pub component: String,
    /// Titre de la spec ou du document.
    pub title: String,
    /// Texte entier de l'élément, continuations comprises.
    pub text: String,
    /// Identifiant `#n` (tâche) ou `OI-n` (Open Issue), s'il y en a un.
    pub id: Option<String>,
}

/// Résultat de [`collect`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Collection {
    /// Élément relevés, triés par chemin puis ligne.
    pub items: Vec<Item>,
    /// Fichiers dont la lecture a échoué (erreur d'entrée/sortie, contenu non UTF-8,
    /// plus de 2 Mio), tels que fournis par l'appelant.
    pub unreadable: Vec<PathBuf>,
}

/// Limite de lecture d'un fichier : 2 Mio.
const MAX_FILE_BYTES: u64 = 2_097_152;

/// Fichier analysé par [`collect`], d'après son chemin relatif à la racine.
enum FileKind {
    /// Spec `.sdd`.
    Spec,
    /// Document DSD sous `dsd/`.
    Dsd,
}

/// Liste les éléments ouverts (`[ ]`, `[!]`, `[?]` des sections `Tasks`, entrées des
/// sections d'Open Issues des documents `dsd/`) des `files`, chemins suivis ou non
/// ignorés fournis par l'appelant (le crate n'exécute pas git).
///
/// Les liens symboliques sortant de la racine sont ignorés ; la lecture d'un fichier est
/// bornée à 2 Mio, au-delà le fichier est signalé dans [`Collection::unreadable`] sans
/// interrompre les autres. Le résultat est trié par chemin puis ligne.
#[must_use]
pub fn collect(root: &Path, files: &[PathBuf]) -> Collection {
    let root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let mut items = Vec::new();
    let mut unreadable = Vec::new();
    for file in files {
        let Ok(canonical) = fs::canonicalize(file) else {
            unreadable.push(file.clone());
            continue;
        };
        // Lien symbolique sortant de la racine (ou fichier hors racine) : ignoré.
        let Ok(relative) = canonical.strip_prefix(&root) else {
            continue;
        };
        let Some(kind) = classify(relative) else {
            continue;
        };
        let Ok(text) = read(file, &canonical) else {
            unreadable.push(file.clone());
            continue;
        };
        let path = relative.to_string_lossy().into_owned();
        let component = component(relative);
        match kind {
            FileKind::Spec => {
                let document = sdd::parse(&text);
                let title = document.title.unwrap_or_default();
                for task in &document.tasks {
                    let kind = match task.marker.as_str() {
                        "[ ]" => Kind::TaskOpen,
                        "[!]" => Kind::TaskBlocked,
                        "[?]" => Kind::TaskQuestion,
                        _ => continue,
                    };
                    items.push(Item {
                        kind,
                        path: path.clone(),
                        line: task.line,
                        component: component.clone(),
                        title: title.clone(),
                        text: task.text.clone(),
                        id: task.id.clone(),
                    });
                }
            }
            FileKind::Dsd => {
                let document = dsd::parse(&text);
                let title = document.title.unwrap_or_default();
                for issue in &document.open_issues {
                    items.push(Item {
                        kind: Kind::OpenIssue,
                        path: path.clone(),
                        line: issue.line,
                        component: component.clone(),
                        title: title.clone(),
                        text: issue.text.clone(),
                        id: issue.id.clone(),
                    });
                }
            }
        }
    }
    items.sort_by(|left, right| (&left.path, left.line).cmp(&(&right.path, right.line)));
    Collection { items, unreadable }
}

/// Classifie un fichier relatif à la racine ; les fichiers qui ne sont ni des `.sdd` ni
/// des documents DSD sous `dsd/` ne sont pas analysés.
fn classify(relative: &Path) -> Option<FileKind> {
    let extension = relative.extension()?.to_str()?;
    if extension.eq_ignore_ascii_case("sdd") {
        Some(FileKind::Spec)
    } else if extension.eq_ignore_ascii_case("md") && relative.starts_with("dsd") {
        Some(FileKind::Dsd)
    } else {
        None
    }
}

/// Lit un fichier sous la limite de 2 Mio ; en cas d'échec, [`Error`] portant le chemin
/// tel que fourni.
fn read(file: &Path, canonical: &Path) -> Result<String, Error> {
    let metadata = fs::metadata(canonical).map_err(|source| Error::Unreadable {
        path: file.to_path_buf(),
        source,
    })?;
    if metadata.len() > MAX_FILE_BYTES {
        return Err(Error::TooLarge {
            path: file.to_path_buf(),
            limit_bytes: MAX_FILE_BYTES,
        });
    }
    fs::read_to_string(canonical).map_err(|source| Error::Unreadable {
        path: file.to_path_buf(),
        source,
    })
}

/// Composant d'un fichier : premier segment du chemin relatif à la racine, `dsd/<domaine>`
/// pour un document situé dans le répertoire d'un domaine DSD, `""` à la racine.
fn component(relative: &Path) -> String {
    let segments: Vec<&str> = relative
        .components()
        .filter_map(|segment| segment.as_os_str().to_str())
        .collect();
    let directories = segments.len().saturating_sub(1);
    if directories == 0 {
        return String::new();
    }
    if segments[0] == "dsd" && directories >= 2 {
        return format!("dsd/{}", segments[1]);
    }
    segments[0].to_string()
}

/// Les `.sdd` qui gouvernent `target`, de la racine au plus proche : à la racine, les
/// `.sdd` sans fichier voisin de même nom de base (specs du projet, `tooling.sdd`) ;
/// puis la spec de chaque répertoire ancêtre portant son nom ; puis la spec de même nom
/// de base que le fichier.
///
/// Les chemins de `files` et `target` sont comparés tels que fournis (typiquement relatifs
/// à la racine du dépôt) ; un fichier « à la racine » est un chemin sans segment de
/// répertoire.
#[must_use]
pub fn governing_specs(files: &[PathBuf], target: &Path) -> Vec<PathBuf> {
    let mut governing: Vec<PathBuf> = Vec::new();
    let mut push = |path: PathBuf| {
        if !governing.contains(&path) {
            governing.push(path);
        }
    };

    // 1. Racine : les `.sdd` sans fichier voisin de même nom de base (specs du projet).
    for file in files.iter().filter(|file| is_sdd(file)) {
        let name = normalized(file);
        if name.contains('/') {
            continue;
        }
        let has_neighbor = files.iter().any(|other| {
            let other_name = normalized(other);
            other_name != name && !other_name.contains('/') && other.file_stem() == file.file_stem()
        });
        if !has_neighbor {
            push(file.clone());
        }
    }

    // 2. Répertoires ancêtres : la spec portant le nom du répertoire, de la racine au
    // plus proche.
    let mut directories: Vec<String> = Vec::new();
    let mut current = target.parent().unwrap_or(Path::new(""));
    while !current.as_os_str().is_empty() {
        directories.push(normalized(current));
        current = current.parent().unwrap_or(Path::new(""));
    }
    directories.reverse();
    for directory in &directories {
        let last = directory.rsplit('/').next().unwrap_or(directory);
        let spec = format!("{directory}/{last}.sdd");
        if contains_spec(files, Path::new(&spec)) {
            push(PathBuf::from(spec));
        }
    }

    // 3. La spec du fichier lui-même : même nom de base que `target`.
    if let (Some(parent), Some(stem)) = (target.parent(), target.file_stem()) {
        let spec = parent.join(format!("{}.sdd", stem.to_string_lossy()));
        if contains_spec(files, &spec) {
            push(spec);
        }
    }
    governing
}

/// Un fichier est une spec s'il porte l'extension `.sdd`.
fn is_sdd(path: &Path) -> bool {
    path.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|extension| extension.eq_ignore_ascii_case("sdd"))
}

/// `files` contient la spec de ce chemin.
fn contains_spec(files: &[PathBuf], spec: &Path) -> bool {
    let spec = normalized(spec);
    files
        .iter()
        .any(|file| is_sdd(file) && normalized(file) == spec)
}

/// Chemin normalisé : composants joints par `/`, pour comparer des chemins.
fn normalized(path: &Path) -> String {
    path.components()
        .map(|segment| segment.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<String>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::{Collection, Item, Kind, collect, governing_specs};
    use std::path::{Path, PathBuf};

    /// Dépôt d'exemple temporaire : un répertoire racine `repo/` dans un répertoire
    /// unique, supprimé à la fin de vie (les fichiers « externes » vivent à côté).
    struct DepotTemporaire {
        /// Répertoire englobant, supprimé à la fin.
        racine: PathBuf,
        /// Racine du dépôt d'exemple.
        root: PathBuf,
    }

    impl DepotTemporaire {
        /// Crée le dépôt dans un répertoire temporaire unique.
        fn new() -> Self {
            let unique = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let racine = std::env::temp_dir().join(format!(
                "vanyline-specdd-test-{}-{unique}",
                std::process::id()
            ));
            let root = racine.join("repo");
            std::fs::create_dir_all(&root).unwrap();
            Self { racine, root }
        }

        /// Écrit un fichier relatif à la racine du dépôt, en créant les répertoires.
        fn write(&self, relative: &str, content: &str) {
            let path = self.root.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }

        /// Écrit un fichier hors de la racine du dépôt.
        fn write_externe(&self, name: &str, content: &str) {
            std::fs::write(self.racine.join(name), content).unwrap();
        }

        /// Place un lien symbolique `name` dans la racine, vers `cible`.
        fn lien(&self, name: &str, cible: &Path) {
            std::os::unix::fs::symlink(cible, self.root.join(name)).unwrap();
        }
    }

    impl Drop for DepotTemporaire {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.racine);
        }
    }

    /// Scenario « un dépôt d'exemple » : des `.sdd` portant chaque marqueur, un
    /// document `dsd/` avec « Open Issues », un fichier illisible ; exactement les
    /// éléments attendus, triés, et le fichier illisible signalé sans interrompre les
    /// autres (les `[x]`, `[X]`, `[-]` ne sont pas des éléments ouverts).
    #[test]
    fn scenario_un_depot_exemple() {
        let depot = DepotTemporaire::new();
        depot.write(
            "racine.sdd",
            "\
Spec: Racine

Tasks:
  [ ] tâche ouverte
  [x] tâche faite
  [X] tâche faite majeure
  [-] tâche écartée
  [!] tâche bloquée
  [?] tâche question
  [ ] #3 tâche numérotée
",
        );
        depot.write(
            "sub/a.sdd",
            "Spec: Sous-répertoire\n\nTasks:\n  [ ] tâche du sous-répertoire\n",
        );
        depot.write(
            "dsd/mon-domaine/solution.md",
            "# Solution Design: Solution\n\n## Open Issues\n\n- **OI-1:** première issue.\n",
        );
        depot.write("README.md", "# Readme\n");
        depot.write("gros.sdd", &"x".repeat(2 * 1024 * 1024 + 1));
        depot.write_externe("externe.sdd", "Spec: Externe\n\nTasks:\n  [ ] externe\n");
        depot.lien("lien.sdd", &depot.racine.join("externe.sdd"));

        let files = [
            "dsd/mon-domaine/solution.md",
            "gros.sdd",
            "README.md",
            "lien.sdd",
            "sub/a.sdd",
            "racine.sdd",
        ]
        .iter()
        .map(|relative| depot.root.join(relative))
        .collect::<Vec<PathBuf>>();

        let attendu = elements_attendus();

        let collection = collect(&depot.root, &files);
        assert_eq!(
            collection.items, attendu,
            "exactement les éléments ouverts attendus, triés par chemin puis ligne"
        );
        assert_eq!(
            collection.unreadable,
            [depot.root.join("gros.sdd")],
            "le fichier illisible (plus de 2 Mio) est signalé, sans interrompre les \
             autres ; le lien symbolique sortant et le README sont ignorés"
        );
    }

    /// Les éléments attendus du dépôt d'exemple : l'Open Issue du document DSD, les
    /// tâches `[ ]`, `[!]`, `[?]` de la racine (les `[x]`, `[X]`, `[-]` ne sont pas
    /// ouvertes) et celle du sous-répertoire, triés par chemin puis ligne.
    fn elements_attendus() -> Vec<Item> {
        vec![
            Item {
                kind: Kind::OpenIssue,
                path: "dsd/mon-domaine/solution.md".to_string(),
                line: 5,
                component: "dsd/mon-domaine".to_string(),
                title: "Solution Design: Solution".to_string(),
                text: "première issue.".to_string(),
                id: Some("OI-1".to_string()),
            },
            Item {
                kind: Kind::TaskOpen,
                path: "racine.sdd".to_string(),
                line: 4,
                component: String::new(),
                title: "Racine".to_string(),
                text: "tâche ouverte".to_string(),
                id: None,
            },
            Item {
                kind: Kind::TaskBlocked,
                path: "racine.sdd".to_string(),
                line: 8,
                component: String::new(),
                title: "Racine".to_string(),
                text: "tâche bloquée".to_string(),
                id: None,
            },
            Item {
                kind: Kind::TaskQuestion,
                path: "racine.sdd".to_string(),
                line: 9,
                component: String::new(),
                title: "Racine".to_string(),
                text: "tâche question".to_string(),
                id: None,
            },
            Item {
                kind: Kind::TaskOpen,
                path: "racine.sdd".to_string(),
                line: 10,
                component: String::new(),
                title: "Racine".to_string(),
                text: "tâche numérotée".to_string(),
                id: Some("#3".to_string()),
            },
            Item {
                kind: Kind::TaskOpen,
                path: "sub/a.sdd".to_string(),
                line: 4,
                component: "sub".to_string(),
                title: "Sous-répertoire".to_string(),
                text: "tâche du sous-répertoire".to_string(),
                id: None,
            },
        ]
    }

    /// Scenario « specs gouvernant un fichier » : given `x.sdd` à la racine,
    /// `a/a.sdd`, `a/src/b.sdd`, `a/src/c.sdd`, when `governing_specs` est appelé pour
    /// `a/src/b.rs`, then la racine, `a/a.sdd`, `a/src/b.sdd`, dans cet ordre.
    #[test]
    fn scenario_specs_gouvernant_un_fichier() {
        let files = ["x.sdd", "a/a.sdd", "a/src/b.sdd", "a/src/c.sdd"].map(PathBuf::from);
        let gouvernantes = governing_specs(&files, Path::new("a/src/b.rs"));
        assert_eq!(
            gouvernantes,
            ["x.sdd", "a/a.sdd", "a/src/b.sdd"].map(PathBuf::from),
            "de la racine au plus proche, dans cet ordre ; `c.sdd` ne gouverne pas \
             `b.rs`"
        );
    }

    /// Contrat de `lib.sdd` : `Kind` est sérialisé `snake_case`.
    #[test]
    fn kind_serialise_en_snake_case() {
        let attendu = [
            (Kind::TaskOpen, "\"task_open\""),
            (Kind::TaskBlocked, "\"task_blocked\""),
            (Kind::TaskQuestion, "\"task_question\""),
            (Kind::OpenIssue, "\"open_issue\""),
        ];
        for (kind, attendu) in attendu {
            assert_eq!(serde_json::to_string(&kind).unwrap(), attendu);
        }
    }

    /// Must de `lib.sdd` : ne jamais paniquer sur une entrée quelconque — fichier
    /// inexistant, répertoire, contenu non UTF-8, fichier trop gros, racine inexistante —
    /// et ignorer les liens symboliques sortant de la racine.
    #[test]
    fn must_ne_panique_pas_sur_une_entree_quelconque() {
        let depot = DepotTemporaire::new();
        std::fs::create_dir_all(depot.root.join("dossier.sdd")).unwrap();
        std::fs::write(depot.root.join("octets.sdd"), [0xff_u8, 0xfe]).unwrap();
        depot.write("gros.sdd", &"x".repeat(2 * 1024 * 1024 + 1));
        let files = [
            depot.root.join("inexistant.sdd"),
            depot.root.join("dossier.sdd"),
            depot.root.join("octets.sdd"),
            depot.root.join("gros.sdd"),
        ];

        let collection: Collection = collect(&depot.root, &files);
        assert!(
            collection.items.is_empty(),
            "aucun élément relevé : rien de lisible"
        );
        assert_eq!(
            collection.unreadable, files,
            "chaque entrée illisible est signalée, sans panique"
        );

        let vide = collect(&depot.root, &[]);
        assert!(vide.items.is_empty() && vide.unreadable.is_empty());

        let sans_racine = collect(Path::new("/racine-inexistante-specdd-test"), &files);
        assert!(
            sans_racine.items.is_empty(),
            "racine inexistante : pas de panique"
        );
    }
}
