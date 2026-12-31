//! Prompt du terminal (`sandbox/profile.d/prompt.sdd`) : le script est chargé dans un bash
//! sans fichiers de démarrage, puis le prompt est calculé et affiché (`${PS1@P}`).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;
use std::process::Command;

const STOCK: &str = r"\u@\h:\w\$ ";

/// Rend `(PS1 après calcul, prompt affiché)`.
fn prompt(dir: &Path, ps1: &str, env: &[(&str, &str)]) -> (String, String) {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/profile.d/prompt.sh");
    let program =
        r#"source "$1"; PS1=$2; __vnl_prompt; __vnl_prompt; printf '%s\0%s' "$PS1" "${PS1@P}""#;
    let mut command = Command::new("bash");
    command
        .args(["--norc", "--noprofile", "-c", program, "bash", script, ps1])
        .current_dir(dir)
        .env("TERM", "xterm-256color")
        .env_remove("VANYLINE_PROMPT")
        .env("GIT_CEILING_DIRECTORIES", dir.parent().unwrap());
    for (key, value) in env {
        command.env(key, value);
    }
    let out = command.output().expect("bash");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    let (raw, shown) = text.split_once('\0').unwrap();
    (raw.to_string(), shown.to_string())
}

fn repo(branch: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for args in [
        vec!["init", "-q"],
        vec!["symbolic-ref", "HEAD", &format!("refs/heads/{branch}")],
    ] {
        assert!(
            Command::new("git")
                .args(args)
                .current_dir(dir.path())
                .status()
                .unwrap()
                .success()
        );
    }
    dir
}

#[test]
fn dans_un_depot_puis_hors_depot() {
    let dir = repo("main");
    let (raw, shown) = prompt(dir.path(), STOCK, &[]);
    assert!(shown.contains("main"), "{shown:?}");
    assert!(!raw.contains(r"\u"), "nom d'utilisateur : {raw:?}");
    assert!(raw.contains(r"\h") && raw.contains(r"\w"), "{raw:?}");
    assert_eq!(raw.matches('\u{e0b0}').count(), 3);

    let outside = tempfile::tempdir().unwrap();
    let (raw, shown) = prompt(outside.path(), STOCK, &[]);
    assert!(!shown.contains("main"), "{shown:?}");
    assert_eq!(
        raw.matches('\u{e0b0}').count(),
        2,
        "pas de segment vide : {raw:?}"
    );
}

#[test]
fn sans_couleur_pas_de_sequence() {
    let outside = tempfile::tempdir().unwrap();
    let (raw, shown) = prompt(outside.path(), STOCK, &[("TERM", "dumb")]);
    assert_eq!(raw, r"\h:\w\$ ");
    assert!(!shown.contains('\u{1b}'));
}

#[test]
fn prompt_personnalise_conserve() {
    let dir = repo("main");
    assert_eq!(prompt(dir.path(), "moi> ", &[]).0, "moi> ");
    assert_eq!(
        prompt(dir.path(), STOCK, &[("VANYLINE_PROMPT", "0")]).0,
        STOCK
    );
}

#[test]
fn nom_de_branche_hostile() {
    let dir = repo("x$(touch${IFS}pwned)");
    let (_, shown) = prompt(dir.path(), STOCK, &[]);
    assert!(shown.contains("x$(touch${IFS}pwned)"), "{shown:?}");
    assert!(!dir.path().join("pwned").exists());
}

/// Scenario « script lisible dans l'image » : sans ce `mkdir`, `COPY --chmod=0644` crée le
/// dossier en `0644`, que l'utilisateur de la sandbox ne peut pas traverser.
#[test]
fn le_dossier_du_script_est_cree_avant_la_copie() {
    let dockerfile = include_str!("../Dockerfile");
    let dossier = dockerfile
        .find("mkdir -p -m 0755 /etc/vanyline\n")
        .expect("mkdir de /etc/vanyline");
    let copie = dockerfile
        .find("sandbox/profile.d/prompt.sh /etc/vanyline/")
        .expect("copie du script");
    assert!(dossier < copie);
}
