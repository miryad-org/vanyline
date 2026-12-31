//! Erreurs du crate : échec de lecture d'un fichier pendant la collecte (`collect`).

use std::fmt;
use std::path::PathBuf;

/// Échec de lecture d'un fichier par [`crate::collect`].
#[derive(Debug)]
pub enum Error {
    /// Le fichier n'a pas pu être lu : erreur d'entrée/sortie ou contenu non UTF-8.
    Unreadable {
        /// Chemin du fichier, tel que fourni par l'appelant.
        path: PathBuf,
        /// Cause d'origine.
        source: std::io::Error,
    },
    /// Le fichier dépasse la limite de lecture (2 Mio).
    TooLarge {
        /// Chemin du fichier, tel que fourni par l'appelant.
        path: PathBuf,
        /// Limite dépassée, en octets.
        limit_bytes: u64,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable { path, .. } => {
                write!(formatter, "fichier illisible : {}", path.display())
            }
            Self::TooLarge { path, limit_bytes } => {
                write!(
                    formatter,
                    "fichier trop gros (limite de {limit_bytes} octets) : {}",
                    path.display()
                )
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Unreadable { source, .. } => Some(source),
            Self::TooLarge { .. } => None,
        }
    }
}
