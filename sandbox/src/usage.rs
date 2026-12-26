//! Mesure périodique de l'espace occupé par les zones du pod, exportée en
//! métriques Prometheus (spec : `./usage.sdd`). Repli de `app` quand le
//! kubelet ne fournit pas `kubelet_volume_stats` : octets alloués par zone
//! (`home`, `worktree`, `repository`, `cache`), mesurés en tâche de fond,
//! hors du runtime des requêtes (`spawn_blocking`). Aucune capacité n'est
//! publiée (la sandbox ne la connaît pas sur tous les stockages).

use std::collections::HashSet;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Point de montage du dépôt git nu du Project dans le pod
/// (`/workspace/repo.git`, /controller/src/sandbox.sdd).
const REPOSITORY_ROOT: &str = "/workspace/repo.git";

/// Racine des caches du Project dans le pod (`/project-cache`,
/// /controller/src/sandbox.sdd).
const CACHE_ROOT: &str = "/project-cache";

/// Zone à mesurer : un nom de label, une racine, des sous-arbres exclus par
/// chemin (spec : `./usage.sdd`, `@Area`).
#[derive(Debug, Clone)]
pub struct Area {
    /// Nom porté par le label `area` des métriques — jamais un chemin ni un
    /// nom de fichier (`Must not`).
    pub name: &'static str,
    /// Racine de la mesure.
    pub root: PathBuf,
    /// Sous-arbres exclus par CHEMIN : sur `local-path`, home et workspace
    /// sont sur le même périphérique, la frontière de système de fichiers ne
    /// les sépare pas (`Must`).
    pub excluded: Vec<PathBuf>,
}

/// Les zones du pod à mesurer (pur, spec `./usage.sdd`, `Returns`) : `home`
/// (home de l'Owner, excluant le point de montage du workspace), `worktree`
/// (`sandbox_root`), `repository` (`/workspace/repo.git`), `cache`
/// (`/project-cache`) — montages alignés sur /controller/src/sandbox.sdd.
#[must_use]
pub fn pod_areas(home: &Path, sandbox_root: &Path) -> Vec<Area> {
    vec![
        Area {
            name: "home",
            root: home.to_path_buf(),
            excluded: vec![sandbox_root.to_path_buf()],
        },
        Area {
            name: "worktree",
            root: sandbox_root.to_path_buf(),
            excluded: Vec::new(),
        },
        Area {
            name: "repository",
            root: PathBuf::from(REPOSITORY_ROOT),
            excluded: Vec::new(),
        },
        Area {
            name: "cache",
            root: PathBuf::from(CACHE_ROOT),
            excluded: Vec::new(),
        },
    ]
}

/// Exclusion par chemin : `path` est un sous-arbre de `excluded` (composants
/// de chemin, pas préfixe de chaîne — `/home/a/workspace2` n'est pas exclu
/// par `/home/a/workspace`).
fn is_excluded(path: &Path, excluded: &[PathBuf]) -> bool {
    excluded.iter().any(|ex| path == ex || path.starts_with(ex))
}

/// Octets alloués sous `area.root` : blocs alloués (`st_blocks` × 512), un
/// fichier à liens multiples compté une seule fois (dédoublonnage par
/// `(dev, ino)`), aucun lien symbolique suivi (`Handles`). Une entrée
/// illisible ou disparue pendant le parcours est ignorée ; une racine
/// absente (ou non-répertoire) rend 0 — la tâche de fond s'en sert pour ne
/// PAS publier la zone, jamais `0` (`Handles`).
#[must_use]
pub fn disk_usage(area: &Area) -> u64 {
    let Ok(root_meta) = std::fs::symlink_metadata(&area.root) else {
        return 0;
    };
    if !root_meta.is_dir() {
        return 0;
    }
    let mut seen: HashSet<(u64, u64)> = HashSet::new();
    let mut total: u64 = 0;
    let mut stack = vec![area.root.clone()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            // `symlink_metadata` : jamais de suivi de lien symbolique
            // (`Handles`) — un lien est ignoré, sa cible hors racine ne l'est
            // pas par ailleurs.
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            let file_type = meta.file_type();
            if file_type.is_symlink() {
                continue;
            }
            if is_excluded(&path, &area.excluded) {
                continue;
            }
            if file_type.is_dir() {
                stack.push(path);
            } else if file_type.is_file() {
                // Fichier à liens multiples compté une seule fois :
                // dédoublonnage par (périphérique, inode).
                if !seen.insert((meta.dev(), meta.ino())) {
                    continue;
                }
                total = total.saturating_add(meta.blocks().saturating_mul(512));
            }
        }
    }
    total
}

/// Publie les jauges d'une zone mesurée (spec `./usage.sdd`, `Returns`) :
/// octets et horodatage de mesure, label UNIQUEMENT `area` — aucun chemin ni
/// nom de fichier en label (`Must not`). Aucune capacité.
fn publish(area: &'static str, bytes: u64) {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64());
    // usage.sdd `Returns` : la jauge Prometheus est un f64 — la perte de
    // précision au-delà de 2^53 octets est théorique (pas de volume de cet
    // ordre dans une sandbox), le cast assumé.
    #[allow(clippy::cast_precision_loss)]
    let value = bytes as f64;
    metrics::gauge!("vanyline_sandbox_volume_used_bytes", "area" => area).set(value);
    metrics::gauge!("vanyline_sandbox_volume_measured_timestamp_seconds", "area" => area)
        .set(timestamp);
}

/// Mesure UNE zone hors du runtime des requêtes (`spawn_blocking`,
/// `Handles`) puis la publie. Racine absente (ou non-répertoire) OU
/// existante mais non listable : rien n'est publié — la zone n'est jamais
/// publiée en `0` (`Handles`, Scenarios `racine_absente` et
/// `racine_illisible`).
async fn measure_and_publish(area: &Area) {
    let name = area.name;
    let area = area.clone();
    let measured = tokio::task::spawn_blocking(move || {
        let meta = std::fs::symlink_metadata(&area.root).ok()?;
        if !meta.is_dir() {
            return None;
        }
        // Racine illisible à la liste (Scénario `racine_illisible`) : pas
        // de série publiée — jamais `0`. Les entrées illisibles SOUS la
        // racine, elles, sont ignorées une par une (`disk_usage`).
        std::fs::read_dir(&area.root).ok()?;
        Some(disk_usage(&area))
    })
    .await;
    match measured {
        Ok(Some(bytes)) => publish(name, bytes),
        // Racine absente ou illisible : pas de série publiée (jamais 0).
        Ok(None) => {}
        Err(e) => tracing::warn!("usage measurement for area `{name}` failed: {e}"),
    }
}

/// Lance la tâche détachée de mesure : première mesure dès le démarrage,
/// puis toutes les `interval`, une zone après l'autre, hors du runtime des
/// requêtes (`spawn_blocking`) — deux mesures ne se chevauchent jamais
/// (`Must`, `Handles`). `interval` nul : aucune tâche (`0` désactive,
/// config.sdd) ; pas de runtime tokio courant : avertissement, aucune tâche.
pub fn spawn_usage_task(areas: Vec<Area>, interval: Duration) {
    if interval.is_zero() {
        return;
    }
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        tracing::warn!("no tokio runtime: usage measurement task not started");
        return;
    };
    handle.spawn(async move {
        loop {
            // Une zone après l'autre, chaque mesure attendue : aucune
            // superposition possible (usage.sdd, `Must`).
            for area in &areas {
                measure_and_publish(area).await;
            }
            tokio::time::sleep(interval).await;
        }
    });
}

/// Installe le recorder Prometheus global, une fois par process de test
/// (`OnceLock` partagé : évite la course d'installation documentée dans
/// `telemetry.sdd` — un second installateur concurrent échouerait).
#[cfg(test)]
pub(crate) fn init_recorder_once() {
    static INIT: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    INIT.get_or_init(|| {
        crate::telemetry::init_prometheus().expect("recorder Prometheus de test");
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// Rend le texte Prometheus courant (`None` jamais : le recorder est posé).
    fn render() -> String {
        super::init_recorder_once();
        crate::telemetry::render_metrics().expect("recorder installé")
    }

    // Contract `Exposes` de usage.sdd : quatre zones nommées, racines alignées
    // sur les montages du pod (/controller/src/sandbox.sdd), et la zone `home`
    // exclut le point de montage du workspace.
    #[test]
    fn pod_areas_zones_et_exclusions() {
        let home = Path::new("/home/vanyline");
        let root = Path::new("/home/vanyline/workspace");
        let areas = pod_areas(home, root);
        assert_eq!(
            areas.iter().map(|a| a.name).collect::<Vec<_>>(),
            vec!["home", "worktree", "repository", "cache"]
        );
        assert_eq!(areas[0].root, home);
        assert_eq!(
            areas[0].excluded,
            vec![PathBuf::from("/home/vanyline/workspace")]
        );
        assert_eq!(areas[1].root, root);
        assert!(areas[1].excluded.is_empty());
        assert_eq!(areas[2].root, Path::new("/workspace/repo.git"));
        assert_eq!(areas[3].root, Path::new("/project-cache"));
    }

    // Scenario: exclusion_du_montage_workspace
    #[test]
    fn exclusion_du_montage_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let workspace = home.join("workspace");
        std::fs::create_dir(&workspace).unwrap();
        std::fs::write(home.join("note.txt"), vec![7u8; 4096]).unwrap();
        std::fs::write(workspace.join("gros.bin"), vec![3u8; 1024 * 1024]).unwrap();

        let areas = pod_areas(home, &workspace);
        let home_area = areas.iter().find(|a| a.name == "home").unwrap();
        let used = disk_usage(home_area);

        assert!(used > 0, "le fichier du home n'est pas compté");
        assert!(
            used < 512 * 1024,
            "le sous-arbre workspace (1 Mi) est compté dans home : {used}"
        );
    }

    // Scenario: liens_non_suivis_et_multiples
    #[test]
    fn liens_non_suivis_et_multiples() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir(&root).unwrap();
        // Fichier gros hors de la racine : la cible du lien symbolique.
        let outside = dir.path().join("outside.bin");
        std::fs::write(&outside, vec![9u8; 2 * 1024 * 1024]).unwrap();
        // Fichier de 100 Ko + un lien dur vers lui + un lien symbolique vers
        // l'extérieur.
        let big = root.join("big.bin");
        std::fs::write(&big, vec![1u8; 100 * 1024]).unwrap();
        std::fs::hard_link(&big, root.join("big-hard.bin")).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("big-sym.bin")).unwrap();

        let area = Area {
            name: "t",
            root: root.clone(),
            excluded: Vec::new(),
        };
        let used = disk_usage(&area);

        // Le fichier de 100 Ko est compté (au moins son contenu).
        assert!(used >= 100 * 1024, "fichier non compté : {used}");
        // Le lien dur compte une seule fois et le lien symbolique n'est pas
        // suivi : même allocation qu'un répertoire contenant une seule copie
        // du même contenu.
        let ctrl = dir.path().join("ctrl");
        std::fs::create_dir(&ctrl).unwrap();
        std::fs::write(ctrl.join("big.bin"), vec![1u8; 100 * 1024]).unwrap();
        let ctrl_area = Area {
            name: "c",
            root: ctrl,
            excluded: Vec::new(),
        };
        assert_eq!(
            used,
            disk_usage(&ctrl_area),
            "lien dur compté deux fois ou lien symbolique suivi"
        );
    }

    // Scenario: racine_absente
    #[tokio::test]
    async fn racine_absente() {
        init_recorder_once();
        let dir = tempfile::tempdir().unwrap();
        let present = dir.path().join("present");
        std::fs::create_dir(&present).unwrap();
        std::fs::write(present.join("f.bin"), vec![0u8; 4096]).unwrap();
        let missing = dir.path().join("missing");

        let areas = vec![
            Area {
                name: "presente-test",
                root: present,
                excluded: Vec::new(),
            },
            Area {
                name: "absente-test",
                root: missing,
                excluded: Vec::new(),
            },
        ];
        spawn_usage_task(areas, Duration::from_millis(50));

        // Contrôle positif : la zone présente est bien publiée (sinon
        // l'absence ci-dessous serait vacuouse).
        for _ in 0..60 {
            if render().contains("presente-test") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let body = render();
        assert!(
            body.contains("presente-test"),
            "zone présente jamais publiée :\n{body}"
        );
        assert!(
            body.contains("vanyline_sandbox_volume_used_bytes"),
            "jauge d'octets absente :\n{body}"
        );
        // Racine absente : aucune série publiée pour cette zone (jamais 0).
        assert!(
            !body.contains("absente-test"),
            "zone à racine absente publiée :\n{body}"
        );
    }

    // Scenario: racine_illisible (spec `./usage.sdd`) : la racine existe
    // mais ne peut pas être listée ⇒ aucune série publiée pour la zone —
    // même règle que la racine absente (jamais `0`).
    //
    // `#[ignore]` pour le même motif que
    // `venv::tests::repertoire_venv_inaccessible_traite_comme_absent` : le
    // processus de développement porte CapEff complet (DAC contourné), un
    // répertoire mode 000 reste listable — le prémisses du scénario est
    // improductible ici (cf. `.claude/memory/haiku-questions/sandbox.md`,
    // « pas de faux vert »). À lancer en non-root sans CAP_DAC_OVERRIDE :
    // `cargo test -p vanyline-sandbox --lib -- --ignored racine_illisible`.
    #[tokio::test]
    #[ignore = "exige un processus soumis au DAC (pas CAP_DAC_OVERRIDE ni CAP_DAC_READ_SEARCH) ; cf. venv.rs et .claude/memory/haiku-questions/sandbox.md"]
    async fn racine_illisible() {
        use std::os::unix::fs::PermissionsExt;

        init_recorder_once();
        let dir = tempfile::tempdir().unwrap();
        let present = dir.path().join("present");
        std::fs::create_dir(&present).unwrap();
        std::fs::write(present.join("f.bin"), vec![0u8; 4096]).unwrap();
        let illisible = dir.path().join("illisible");
        std::fs::create_dir(&illisible).unwrap();
        std::fs::write(illisible.join("f.bin"), vec![0u8; 4096]).unwrap();
        std::fs::set_permissions(&illisible, std::fs::Permissions::from_mode(0o000)).unwrap();
        // Prémisses du scénario : le chmod 000 rend bien la racine non
        // listable. Un processus à capacités complètes (CAP_DAC_OVERRIDE ou
        // CAP_DAC_READ_SEARCH) contourne le DAC : prémisses improductibles.
        assert!(
            std::fs::read_dir(&illisible).is_err(),
            "racine toujours listable malgré chmod 000 (processus soumis au DAC absent ?)"
        );

        let areas = vec![
            Area {
                name: "present-zone-test",
                root: present,
                excluded: Vec::new(),
            },
            Area {
                name: "illisible-zone-test",
                root: illisible.clone(),
                excluded: Vec::new(),
            },
        ];
        spawn_usage_task(areas, Duration::from_millis(50));

        // Contrôle positif : la zone listable est bien publiée (sinon
        // l'absence ci-dessous serait vacuouse).
        for _ in 0..60 {
            if render().contains("present-zone-test") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        // Marge de plusieurs cycles : si la zone illisible était publiée,
        // ce serait déjà le cas.
        tokio::time::sleep(Duration::from_millis(200)).await;
        let body = render();
        assert!(
            body.contains("present-zone-test"),
            "zone listable jamais publiée :\n{body}"
        );
        // Racine illisible : aucune série publiée pour cette zone (jamais 0).
        assert!(
            !body.contains("illisible-zone-test"),
            "zone à racine illisible publiée :\n{body}"
        );
        // Permissions restaurées pour que tempfile puisse nettoyer.
        std::fs::set_permissions(&illisible, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}
