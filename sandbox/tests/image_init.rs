//! Test de garde du Scenario `image_sous_init` de `sandbox/src/main.sdd`
//! (Must « PID 1 », décision 2026-12-19) : l'image de la sandbox lance le
//! serveur sous un init minimal (`tini`, paquet Debian, en PID 1) et le serveur
//! lui-même n'appelle jamais `waitpid(-1)` (il volerait les statuts que tokio
//! attend). Ces tests lisent `sandbox/Dockerfile` en texte — aucun pod requis.

#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::assert_is_empty
    )
)]

use std::fs;

/// Chemin absolu du Dockerfile de l'image sandbox (source du test de garde).
const DOCKERFILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/Dockerfile");

/// L'`ENTRYPOINT` contracté, verbatim (main.sdd, Must « PID 1 ») : tini en
/// PID 1, `--` de séparation, puis le binaire — sans aucun argument passé au
/// serveur.
const ENTRYPOINT_ATTENDU: &str =
    r#"ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/vanyline-sandbox"]"#;

/// Contenu intégral du Dockerfile.
fn contenu_dockerfile() -> String {
    fs::read_to_string(DOCKERFILE)
        .unwrap_or_else(|erreur| panic!("lecture de {DOCKERFILE} impossible : {erreur}"))
}

/// Contenu à partir de la dernière ligne `FROM` : l'étage final de l'image
/// (`debian:trixie-slim`).
fn stage_final(contenu: &str) -> String {
    let lignes: Vec<&str> = contenu.lines().collect();
    let dernier_from = lignes
        .iter()
        .rposition(|ligne| ligne.trim_start().starts_with("FROM"))
        .expect("le Dockerfile doit déclarer au moins un `FROM`");
    lignes[dernier_from..].join("\n")
}

/// Instructions du Dockerfile avec les fins de ligne `\` (continuations)
/// rejoinées en une seule chaîne par instruction.
fn instructions_reconstruites(stage: &str) -> Vec<String> {
    let mut resultats: Vec<String> = Vec::new();
    let mut courant = String::new();
    for ligne in stage.lines() {
        let ligne = ligne.trim();
        if ligne.is_empty() {
            continue;
        }
        if let Some(suite) = ligne.strip_suffix('\\') {
            courant.push_str(suite.trim());
            courant.push(' ');
        } else {
            courant.push_str(ligne);
            resultats.push(std::mem::take(&mut courant));
        }
    }
    resultats
}

/// Paquets du `apt-get install` de l'étage donné : tokens de chaque instruction
/// `apt-get install` (continuations rejoignies), drapeaux (`-…`) exclus et
/// tout ce qui suit un `&&` exclu (ex. `rm -rf /var/lib/apt/lists/*`).
fn paquets_apt_get_install(stage: &str) -> Vec<String> {
    let mut paquets = Vec::new();
    for instruction in instructions_reconstruites(stage) {
        let Some((_, apres)) = instruction.split_once("apt-get install") else {
            continue;
        };
        for token in apres.split_whitespace() {
            if token == "&&" {
                break;
            }
            if token.starts_with('-') {
                continue;
            }
            paquets.push(token.to_owned());
        }
    }
    paquets
}

/// Le Dockerfile déclare exactement UNE ligne `ENTRYPOINT` (hors commentaires)
/// — un second `ENTRYPOINT` masquerait le contrat tini.
#[test]
fn une_seule_ligne_entrypoint() {
    let contenu = contenu_dockerfile();
    let lignes_entrypoint: Vec<&str> = contenu
        .lines()
        .map(str::trim)
        .filter(|ligne| !ligne.starts_with('#'))
        .filter(|ligne| ligne.starts_with("ENTRYPOINT"))
        .collect();
    assert_eq!(
        lignes_entrypoint.len(),
        1,
        "le Dockerfile doit déclarer exactement une ligne ENTRYPOINT : {lignes_entrypoint:?}"
    );
}

/// Scenario `image_sous_init` : l'`ENTRYPOINT` est exactement
/// `["/usr/bin/tini", "--", "/usr/local/bin/vanyline-sandbox"]` — tini en
/// PID 1, et aucun argument passé au serveur.
#[test]
fn image_sous_init() {
    let contenu = contenu_dockerfile();
    let ligne = contenu
        .lines()
        .map(str::trim)
        .find(|candidate| candidate.starts_with("ENTRYPOINT"));
    assert_eq!(
        ligne,
        Some(ENTRYPOINT_ATTENDU),
        "ENTRYPOINT attendu exactement : {ENTRYPOINT_ATTENDU}"
    );
}

/// Scenario `image_sous_init` : l'image installe le paquet `tini` dans le bloc
/// `apt-get install` de l'étage final (celui qui installe gcc, git, curl…).
#[test]
fn stage_final_installe_le_paquet_tini() {
    let contenu = contenu_dockerfile();
    let paquets = paquets_apt_get_install(&stage_final(&contenu));
    assert!(
        paquets.iter().any(|paquet| paquet == "tini"),
        "l'étage final doit installer le paquet `tini` ; paquets trouvés : {paquets:?}"
    );
}
