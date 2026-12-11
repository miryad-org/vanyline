//! La chaîne `screen` des tableaux de vanyline — contrat : `./screen.sdd`. La crate ne connaît
//! d'un écran qu'une chaîne opaque construite par l'hôte ; ce fichier est la seule définition de
//! sa forme chez vanyline. Données pures : ne lit jamais la base.

use std::fmt;

/// L'écran d'un tableau de bord : l'accueil, un projet ou la vue d'ensemble d'une sandbox.
/// L'entier est l'identifiant de ligne du PROJET (`vanyline_projects.id`), y compris pour
/// [`Screen::Sandbox`] : la vue d'ensemble de sandbox se personnalise par projet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    /// L'écran d'accueil — chaîne `"home"`.
    Home,
    /// L'écran d'un projet — chaîne `"project/<id>"`.
    Project(i32),
    /// La vue d'ensemble d'une sandbox — chaîne `"sandbox/<id du projet>"`.
    Sandbox(i32),
}

impl fmt::Display for Screen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Home => f.write_str("home"),
            Self::Project(id) => write!(f, "project/{id}"),
            Self::Sandbox(id) => write!(f, "sandbox/{id}"),
        }
    }
}

impl Screen {
    /// L'inverse exact de [`Screen::display`] au sens de [`fmt::Display`] : `"home"`,
    /// `"project/<id>"`, `"sandbox/<id>"`, identifiant décimal seul, sans zéro de tête, sans
    /// signe, strictement positif.
    ///
    /// `None` pour toute autre chaîne (segment en trop, casse différente, identifiant nul,
    /// négatif ou non numérique).
    #[must_use]
    pub fn parse(value: &str) -> Option<Screen> {
        if value == "home" {
            return Some(Screen::Home);
        }
        let (forme, identifiant) = value.split_once('/')?;
        let variante = match forme {
            "project" => Self::Project,
            "sandbox" => Self::Sandbox,
            _ => return None,
        };
        // Identifiant décimal seul : pas de signe, pas de zéro de tête, pas de zéro.
        if identifiant.is_empty()
            || !identifiant.bytes().all(|octet| octet.is_ascii_digit())
            || identifiant.starts_with('0')
        {
            return None;
        }
        Some(variante(identifiant.parse().ok()?))
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// Scenario: `aller-retour` — chaque écran écrit puis relu rend la même valeur.
    #[test]
    fn aller_retour() {
        for ecran in [Screen::Home, Screen::Project(7), Screen::Sandbox(7)] {
            let chaine = ecran.to_string();
            assert_eq!(
                Screen::parse(&chaine),
                Some(ecran),
                "{chaine} doit se relire en {ecran:?}"
            );
        }
        assert_eq!(Screen::Home.to_string(), "home");
        assert_eq!(Screen::Project(7).to_string(), "project/7");
        assert_eq!(Screen::Sandbox(7).to_string(), "sandbox/7");
    }

    /// Scenario: `formes refusées` — `parse` rend `None` pour chacune.
    #[test]
    fn formes_refusees() {
        for chain in [
            "",
            "Home",
            "project",
            "project/",
            "project/007",
            "project/-1",
            "project/0",
            "project/1/x",
            "sandbox/abc",
        ] {
            assert_eq!(Screen::parse(chain), None, "{chain:?} doit être refusée");
        }
    }
}
