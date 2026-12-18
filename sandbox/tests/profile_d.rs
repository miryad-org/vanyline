//! FR-20 / AC-19 de `dsd/sandbox/runtime.md` : `/etc/profile.d/vanyline.sh`
//! (source : `sandbox/profile.d/vanyline.sh`) aligne le `PATH` des shells de
//! connexion sur `VNL_TOOLCHAIN_PATH` quand elle est définie et non vide ; sinon
//! le `PATH` reste intact. Le test exécute le VRAI script en `sh` POSIX — pas
//! `bash -lc` (cas D) : le `/etc/profile` de l'hôte varie.

#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::assert_is_empty
    )
)]

use std::process::Command;

/// Chemin absolu du script `profile.d` du dépôt (copie du fichier installé dans
/// `/etc/profile.d/vanyline.sh` par le Dockerfile).
const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/profile.d/vanyline.sh");

/// Le `PATH` du shell après `. <script>` : le script est sourcé en `sh` POSIX
/// avec un environnement vidé, seul `PATH=/usr/bin:/bin` est posé, puis `PATH`
/// est affiché tel quel.
fn path_apres_source(vnl_toolchain_path: Option<&str>) -> String {
    let mut commande = Command::new("sh");
    commande
        .arg("-c")
        .arg(format!(". {SCRIPT}; printf %s \"$PATH\""))
        .env_clear()
        .env("PATH", "/usr/bin:/bin");
    if let Some(valeur) = vnl_toolchain_path {
        commande.env("VNL_TOOLCHAIN_PATH", valeur);
    }
    let sortie = commande
        .output()
        .unwrap_or_else(|erreur| panic!("`sh` doit exister sur la machine de test : {erreur}"));
    assert!(
        sortie.status.success(),
        "le script doit se sourcer sans erreur : {}",
        String::from_utf8_lossy(&sortie.stderr)
    );
    String::from_utf8(sortie.stdout).expect("stdout du script : UTF-8")
}

/// Cas A : `VNL_TOOLCHAIN_PATH` définie et non vide — le `PATH` vaut exactement
/// sa valeur.
#[test]
fn cas_a_variable_posée_le_path_prend_sa_valeur() {
    let attendue = "/toolchains/rust/usr/bin:/usr/bin:/bin";
    let obtenu = path_apres_source(Some(attendue));
    assert_eq!(
        obtenu, attendue,
        "avec VNL_TOOLCHAIN_PATH posée, PATH doit être exactement sa valeur"
    );
}

/// Cas B : variable absente — le `PATH` reste inchangé.
#[test]
fn cas_b_variable_absente_le_path_est_inchange() {
    let obtenu = path_apres_source(None);
    assert_eq!(
        obtenu, "/usr/bin:/bin",
        "sans VNL_TOOLCHAIN_PATH, PATH doit rester intact"
    );
}

/// Cas C : variable vide — le `PATH` reste inchangé.
#[test]
fn cas_c_variable_vide_le_path_est_inchange() {
    let obtenu = path_apres_source(Some(""));
    assert_eq!(
        obtenu, "/usr/bin:/bin",
        "VNL_TOOLCHAIN_PATH vide ne doit pas toucher au PATH"
    );
}
