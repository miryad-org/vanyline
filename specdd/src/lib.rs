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
//! Modules : [`sdd`] — analyse structurelle d'un fichier `.sdd`.

pub mod sdd;
