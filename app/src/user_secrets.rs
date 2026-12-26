//! Jetons personnels des utilisateurs pour les fournisseurs d'inférence authentifiés —
//! contrat `./user_secrets.sdd` : table, magasin chiffré, `resolve_for` et les routes
//! HTTP `GET`/`PUT`/`DELETE /api/me/secrets` (tâche 0.1.1).
//!
//! Chaque utilisateur fournit SON jeton pour un fournisseur : la valeur de l'utilisateur,
//! quand elle existe, prend le pas sur la variable d'environnement de l'administrateur,
//! qui reste le repli. Au repos : AES-256-GCM, clé dérivée du secret de cookie
//! (`COOKIE_SECRET`) par HKDF avec un libellé dédié, nonce aléatoire par écriture,
//! `subject` et `reference` liés en données associées. Une valeur n'est jamais rendue,
//! journalisée ni mise dans une erreur — la valeur résolue vit dans un `Zeroizing`.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use axum::{Json, Router};
use serde::Serialize;
use serde_json::json;
use std::sync::{Arc, OnceLock};

use ring::rand::SecureRandom;
use sea_orm::{
    ActiveValue::Set, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, TransactionTrait,
};
use zeroize::Zeroizing;

use crate::{AppState, secrets::SECRET_PREFIX};
use miryad_core::auth::AuthUser;

/// Borne de la valeur (`./user_secrets.sdd` `Must` : non vide, 4096 octets au plus).
pub(crate) const VALEUR_MAX_OCTETS: usize = 4096;

/// Préfixe des références au jeton personnel OBLIGATOIRE : jamais résolues par
/// l'environnement (`./user_secrets.sdd`, décision du 2026-12-25 — la variable d'un même
/// nom, si elle existe, est ignorée ; sans jeton posé, la référence reste non résolue).
pub(crate) const SECRET_BYOT_PREFIX: &str = "VNL_SECRET_BYOT_";

/// Erreur du magasin — aucune erreur ne porte la valeur (`./user_secrets.sdd` `Must not`).
#[derive(Debug, thiserror::Error)]
pub(crate) enum Erreur {
    /// Référence sans le préfixe `VNL_SECRET_` (ou à queue vide).
    #[error("VNL-APP-USEC-001: reference must carry the VNL_SECRET_ prefix")]
    ReferenceRefusee,
    /// Référence au préfixe `VNL_SECRET_` qu'aucun fournisseur visible ne nomme.
    #[error("VNL-APP-USEC-006: reference is not named by any visible provider")]
    ReferenceNonNommee,
    /// Valeur vide ou au-delà de [`VALEUR_MAX_OCTETS`] octets.
    #[error("VNL-APP-USEC-002: value must be non-empty and at most 4096 bytes")]
    ValeurRefusee,
    /// Valeur indéchiffrable (secret de cookie changé) ou échec de chiffrement.
    #[error("VNL-APP-USEC-003: value could not be encrypted or decrypted")]
    Chiffrement,
    /// Panne de la base de données sous-jacente.
    #[error(transparent)]
    Base(#[from] sea_orm::DbErr),
    /// Magasin déjà configuré — une seule configuration au démarrage (`main.rs`).
    #[error("VNL-APP-USEC-005: user token store already configured")]
    DejaConfigure,
}

/// Ligne de `vanyline_user_secrets` — clé primaire composite (`subject`, `reference`),
/// pas de colonne `id` (`./user_secrets.sdd` `Exposes`).
pub(crate) mod entite {
    use sea_orm::entity::prelude::*;

    /// Une ligne : la valeur de `subject` pour `reference`, chiffrée au repos.
    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "vanyline_user_secrets")]
    pub struct Model {
        /// Sujet OIDC du propriétaire — vient de la session, jamais de la requête.
        #[sea_orm(primary_key)]
        pub subject: String,
        /// Référence du fournisseur (`VNL_SECRET_…`).
        #[sea_orm(primary_key)]
        pub reference: String,
        /// Valeur chiffrée (AES-256-GCM), tag collé — jamais le clair.
        pub ciphertext: Vec<u8>,
        /// Nonce aléatoire (12 octets) de l'écriture.
        pub nonce: Vec<u8>,
        /// Date de la dernière écriture, posée côté serveur.
        pub updated_at: DateTimeWithTimeZone,
    }

    /// Aucune relation déclarée : les accès sont des filtres explicites.
    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// Magasin chiffré des jetons personnels — configuré UNE fois au démarrage par `main.rs`
/// (registre processus [`MAGASIN`]).
#[derive(Debug)]
pub(crate) struct UserSecrets {
    db: DatabaseConnection,
    /// Clé AES-256 dérivée du secret de cookie par HKDF — zéroisée à la chute.
    cle: Zeroizing<[u8; 32]>,
}

impl UserSecrets {
    /// Construit le magasin : clé AES-256 dérivée de `cookie_secret` par HKDF avec un
    /// libellé dédié (`./user_secrets.sdd` `Must`).
    ///
    /// # Errors
    ///
    /// [`Erreur::Chiffrement`] si la dérivation de clé échoue.
    pub(crate) fn nouveau(db: DatabaseConnection, cookie_secret: &str) -> Result<Self, Erreur> {
        Ok(Self {
            db,
            cle: Zeroizing::new(deduire_cle(cookie_secret)?),
        })
    }

    /// Pose ou remplace la valeur de `subject` pour `reference` — la référence porte le
    /// préfixe `VNL_SECRET_`, la valeur est non vide et fait au plus
    /// [`VALEUR_MAX_OCTETS`] octets (`./user_secrets.sdd` `Must`). Le contrôle « nommée
    /// par un fournisseur visible » est fait par les routes (partie 2).
    ///
    /// # Errors
    ///
    /// [`Erreur::ReferenceRefusee`] si la référence ne porte pas le préfixe ;
    /// [`Erreur::ValeurRefusee`] si la valeur est vide ou trop grande ;
    /// [`Erreur::Chiffrement`] si le chiffrement échoue ; [`Erreur::Base`] si la base
    /// panne.
    pub(crate) async fn poser(
        &self,
        subject: &str,
        reference: &str,
        valeur: &str,
    ) -> Result<(), Erreur> {
        valider(reference, valeur)?;
        let nonce = generer_nonce()?;
        let chiffré = chiffrer(
            &self.cle,
            &aad(subject, reference),
            &nonce,
            valeur.as_bytes(),
        )?;
        let transaction = self.db.begin().await?;
        // Remplacement : la ligne (`subject`, `reference`) est unique — la pose
        // précédente tombe avant la nouvelle (transaction : pas de fenêtre visible).
        entite::Entity::delete_many()
            .filter(entite::Column::Subject.eq(subject))
            .filter(entite::Column::Reference.eq(reference))
            .exec(&transaction)
            .await?;
        entite::Entity::insert(entite::ActiveModel {
            subject: Set(subject.to_string()),
            reference: Set(reference.to_string()),
            ciphertext: Set(chiffré),
            nonce: Set(nonce.to_vec()),
            updated_at: Set(chrono::DateTime::from(chrono::Utc::now())),
        })
        .exec(&transaction)
        .await?;
        transaction.commit().await?;
        Ok(())
    }

    /// Lit la valeur de `subject` pour `reference` — `None` si absente ou indéchiffrable
    /// (`VNL-APP-USEC-003` journalisé sans la valeur : elle compte comme absente,
    /// `./user_secrets.sdd` `Must`).
    ///
    /// # Errors
    ///
    /// [`Erreur::Base`] si la base panne.
    pub(crate) async fn lire(
        &self,
        subject: &str,
        reference: &str,
    ) -> Result<Option<Zeroizing<String>>, Erreur> {
        let ligne = entite::Entity::find()
            .filter(entite::Column::Subject.eq(subject))
            .filter(entite::Column::Reference.eq(reference))
            .one(&self.db)
            .await?;
        let Some(ligne) = ligne else {
            return Ok(None);
        };
        let dechiffrée = ligne
            .nonce
            .as_slice()
            .try_into()
            .map_err(|_| Erreur::Chiffrement)
            .and_then(|nonce: [u8; 12]| {
                dechiffrer(
                    &self.cle,
                    &aad(subject, reference),
                    &nonce,
                    &ligne.ciphertext,
                )
            });
        let Some(valeur) = dechiffrée.ok() else {
            // Indéchiffrable (secret de cookie changé) : compte comme absente,
            // journalisé SANS la valeur.
            tracing::warn!(
                "VNL-APP-USEC-003: valeur de {subject} pour {reference} indéchiffrable ; \
                 elle compte comme absente"
            );
            return Ok(None);
        };
        Ok(Some(valeur))
    }

    /// Retire la valeur de `subject` pour `reference` ; `true` si une ligne est tombée.
    ///
    /// # Errors
    ///
    /// [`Erreur::Base`] si la base panne.
    pub(crate) async fn retirer(&self, subject: &str, reference: &str) -> Result<bool, Erreur> {
        let res = entite::Entity::delete_many()
            .filter(entite::Column::Subject.eq(subject))
            .filter(entite::Column::Reference.eq(reference))
            .exec(&self.db)
            .await?;
        Ok(res.rows_affected > 0)
    }
}

/// Magasin processus — configuré UNE fois au démarrage (`main.rs`) ; `None` avant
/// configuration (le résolveur délègue alors tout à l'environnement).
static MAGASIN: OnceLock<Arc<UserSecrets>> = OnceLock::new();

/// Configure le magasin processus : clé AES-256 dérivée de `cookie_secret` par HKDF
/// avec un libellé dédié. Échoue si déjà configuré — une seule configuration au
/// démarrage.
///
/// # Errors
///
/// [`Erreur::Chiffrement`] si la dérivation de clé échoue ; [`Erreur::DejaConfigure`] si
/// le magasin est déjà configuré.
pub(crate) fn configurer(
    db: DatabaseConnection,
    cookie_secret: &str,
) -> Result<Arc<UserSecrets>, Erreur> {
    let magasin = Arc::new(UserSecrets::nouveau(db, cookie_secret)?);
    MAGASIN
        .set(Arc::clone(&magasin))
        .map_err(|_| Erreur::DejaConfigure)?;
    Ok(magasin)
}

/// Le magasin configuré, `None` s'il ne l'est pas.
pub(crate) fn magasin() -> Option<Arc<UserSecrets>> {
    MAGASIN.get().cloned()
}

// ——— Routes HTTP (`Exposes` : `GET`/`PUT`/`DELETE /api/me/secrets`) ———

/// Entrée rendue par `GET /api/me/secrets` (`Exposes`) : une référence visible et le
/// savoir si l'appelant a posé SA valeur — jamais la valeur (`Must not`).
#[derive(Serialize)]
struct Entree {
    /// Référence du fournisseur (`VNL_SECRET_…`).
    reference: String,
    /// Nom du fournisseur qui nomme la référence.
    provider: String,
    /// L'appelant a posé sa valeur ; `false` : le repli est la variable d'environnement
    /// de l'administration (« clé partagée »).
    set: bool,
    /// Une clé partagée existe pour cette référence : la variable d'environnement du
    /// même nom est définie ET la référence n'est pas `VNL_SECRET_BYOT_` (jamais de
    /// repli environnement — `./user_secrets.sdd`, décision du 2026-12-25).
    shared: bool,
}

/// Corps de `PUT /api/me/secrets/{reference}` (`Exposes` : `{ "value": … }`) —
/// la valeur vit dans un `Zeroizing` (`Must`) : le tampon du corps est
/// DÉPLACÉ dans le `Zeroizing` (jamais copié) et zéroisé à la chute du corps.
pub(crate) struct CorpsPose {
    /// La valeur du jeton — jamais rendue en retour (`Must not`).
    value: Zeroizing<String>,
}

impl<'de> serde::Deserialize<'de> for CorpsPose {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        // Le dérive de `Zeroizing<String>` n'existe pas (la crate `zeroize`
        // n'a pas de feature `serde`) : le corps passe par un intermédiaire
        // dont le `String` est MOVED dans le `Zeroizing` — aucune seconde
        // copie de la valeur en clair.
        #[derive(serde::Deserialize)]
        struct Brut {
            value: String,
        }
        let brut = Brut::deserialize(deserializer)?;
        Ok(Self {
            value: Zeroizing::new(brut.value),
        })
    }
}

/// Les routes des jetons personnels, montées À LA RACINE par `build_router` (`main.rs`) :
/// chemins complets `/api/me/secrets…`, comme `/api/ws/sandbox-state` — les segments
/// littéraux priment sur le nest `/api` (jurisprudence matchit, `main.sdd`).
pub(crate) fn router() -> Router<AppState> {
    Router::new().route("/api/me/secrets", get(lister)).route(
        "/api/me/secrets/{reference}",
        put(poser_valeur).delete(retirer_valeur),
    )
}

/// `GET /api/me/secrets` — les références des fournisseurs visibles (préfixe
/// [`SECRET_PREFIX`]) avec le nom de ces fournisseurs, `set` et `shared` ; jamais de
/// valeur (`Exposes`, `Must not`).
pub(crate) async fn lister(State(state): State<AppState>, user: AuthUser) -> Response {
    let Some(magasin) = magasin() else {
        return magasin_absent();
    };
    let visibles = match references_visibles(&state.auth.db).await {
        Ok(visibles) => visibles,
        Err(erreur) => return reponse_erreur(&erreur),
    };
    let mut entrees = Vec::with_capacity(visibles.len());
    for (reference, fournisseur) in visibles {
        // `shared` : la variable d'environnement du même nom est définie ET la
        // référence n'est pas `VNL_SECRET_BYOT_` — une référence BYOT n'a jamais de
        // clé partagée (aucun repli environnement, `./user_secrets.sdd`). Seule la
        // PRÉSENCE de la variable est sondée : sa valeur n'est jamais lue.
        let partagee = !reference.starts_with(SECRET_BYOT_PREFIX)
            && std::env::var_os(&reference).is_some_and(|v| !v.is_empty());
        // `set` : la valeur de l'appelant déchiffre (`lire` compte une valeur
        // indéchiffrable comme absente — `Must`).
        match magasin.lire(&user.subject, &reference).await {
            Ok(valeur) => entrees.push(Entree {
                reference,
                provider: fournisseur,
                set: valeur.is_some(),
                shared: partagee,
            }),
            Err(erreur) => return reponse_erreur(&erreur),
        }
    }
    Json(entrees).into_response()
}

/// `PUT /api/me/secrets/{reference}` `{ "value": … }` — pose ou remplace la valeur de
/// l'appelant (`Exposes`). La référence doit porter le préfixe et être nommée par un
/// fournisseur visible (`Must`) ; `204` en succès, jamais la valeur en retour.
pub(crate) async fn poser_valeur(
    State(state): State<AppState>,
    user: AuthUser,
    Path(reference): Path<String>,
    Json(corps): Json<CorpsPose>,
) -> Response {
    let Some(magasin) = magasin() else {
        return magasin_absent();
    };
    // Bornes d'abord (référence puis valeur) : `VNL-APP-USEC-001`/`002` avant tout
    // accès base.
    if let Err(erreur) = valider(&reference, &corps.value) {
        return reponse_erreur(&erreur);
    }
    // « Nommée par un fournisseur visible » — contrôle des routes (doc de
    // `UserSecrets::poser`), AVANT toute écriture.
    let visibles = match references_visibles(&state.auth.db).await {
        Ok(visibles) => visibles,
        Err(erreur) => return reponse_erreur(&erreur),
    };
    if !visibles
        .iter()
        .any(|(nommée, _)| nommée.as_str() == reference)
    {
        return reponse_erreur(&Erreur::ReferenceNonNommee);
    }
    match magasin.poser(&user.subject, &reference, &corps.value).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(erreur) => reponse_erreur(&erreur),
    }
}

/// `DELETE /api/me/secrets/{reference}` — retire la valeur de l'appelant ; la variable
/// d'environnement redevient le repli (`Exposes`). Idempotent : `204` même sans ligne.
pub(crate) async fn retirer_valeur(user: AuthUser, Path(reference): Path<String>) -> Response {
    let Some(magasin) = magasin() else {
        return magasin_absent();
    };
    match magasin.retirer(&user.subject, &reference).await {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(erreur) => reponse_erreur(&erreur),
    }
}

/// Références nommées par les fournisseurs visibles, avec leur nom : `(référence,
/// fournisseur)`. Un fournisseur est visible quand sa référence d'authentification
/// porte le préfixe [`SECRET_PREFIX`] à queue non vide (`Must`) ; une référence nommée
/// par plusieurs fournisseurs n'apparaît qu'une fois. Une définition de fournisseur
/// illisible est écartée et journalisée sans son contenu.
///
/// # Errors
///
/// [`Erreur::Base`] si la base panne.
async fn references_visibles(db: &DatabaseConnection) -> Result<Vec<(String, String)>, Erreur> {
    use miryad_core::lymaille::definitions::provider;
    let lignes = provider::Entity::find().all(db).await?;
    let mut visibles: Vec<(String, String)> = Vec::new();
    for ligne in lignes {
        let Ok(moteur) = serde_json::from_value::<lymaille::Provider>(ligne.provider) else {
            tracing::warn!("définition de fournisseur illisible — écartée des références visibles");
            continue;
        };
        let Some(auth) = moteur.auth() else {
            continue;
        };
        let Some(reste) = auth.strip_prefix(SECRET_PREFIX) else {
            continue;
        };
        if reste.is_empty() || visibles.iter().any(|(déjà, _)| déjà == auth) {
            continue;
        }
        visibles.push((auth.to_string(), ligne.name));
    }
    Ok(visibles)
}

/// Réponse d'erreur d'une route — `422` pour une écriture refusée (le message porte son
/// marqueur), `500` pour une panne. Aucune ne porte la valeur (`Must not`) ; une panne
/// de base n'est jamais rendue telle quelle (ses paramètres pourraient porter des
/// données de requête).
fn reponse_erreur(erreur: &Erreur) -> Response {
    let (status, message) = match erreur {
        Erreur::ReferenceRefusee | Erreur::ValeurRefusee | Erreur::ReferenceNonNommee => {
            (StatusCode::UNPROCESSABLE_ENTITY, erreur.to_string())
        }
        Erreur::Chiffrement => (StatusCode::INTERNAL_SERVER_ERROR, erreur.to_string()),
        Erreur::Base(_) | Erreur::DejaConfigure => {
            tracing::error!("magasin des jetons personnels en panne : {erreur}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "user token store failure".to_string(),
            )
        }
    };
    (status, Json(json!({"error": message}))).into_response()
}

/// Réponse quand le magasin n'est pas configuré — inatteignable en production (refusé
/// fermé au démarrage, `VNL-APP-USEC-005`, `main.rs`) ; défensif.
fn magasin_absent() -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"error": "user token store unavailable"})),
    )
        .into_response()
}

/// Dérive la clé AES-256 du secret de cookie par HKDF-SHA256 — sel et libellé dédiés
/// (`./user_secrets.sdd` `Must` : « clé dérivée du secret de cookie par HKDF avec un
/// libellé propre »). Une rotation du secret de cookie rend les valeurs existantes
/// indéchiffrables : elles comptent alors comme absentes.
///
/// # Errors
///
/// [`Erreur::Chiffrement`] si l'HKDF refuse (longueur au-delà de la borne 255 ×
/// digest — inatteignable à 32 octets, mais le résultat de ring est porté).
fn deduire_cle(cookie_secret: &str) -> Result<[u8; 32], Erreur> {
    const SEL: &[u8] = b"vanyline.user_secrets.v1";
    const INFO: &[u8] = b"vanyline/user_secrets/aes-256-gcm/v1";
    let sel = ring::hkdf::Salt::new(ring::hkdf::HKDF_SHA256, SEL);
    let prk = sel.extract(cookie_secret.as_bytes());
    let mut cle = [0u8; 32];
    let okm = prk
        .expand(&[INFO], ring::hkdf::HKDF_SHA256)
        .map_err(|_| Erreur::Chiffrement)?;
    okm.fill(&mut cle).map_err(|_| Erreur::Chiffrement)?;
    Ok(cle)
}

/// Bornes d'une écriture (`./user_secrets.sdd` `Must`) : référence au préfixe
/// [`SECRET_PREFIX`] et à queue non vide (comparaison exacte — même règle que
/// `./secrets.sdd`), valeur non vide de [`VALEUR_MAX_OCTETS`] octets au plus.
fn valider(reference: &str, valeur: &str) -> Result<(), Erreur> {
    match reference.strip_prefix(SECRET_PREFIX) {
        Some(reste) if !reste.is_empty() => {}
        _ => return Err(Erreur::ReferenceRefusee),
    }
    if valeur.is_empty() || valeur.len() > VALEUR_MAX_OCTETS {
        return Err(Erreur::ValeurRefusee);
    }
    Ok(())
}

/// Nonce aléatoire par écriture (`./user_secrets.sdd` `Must`).
///
/// # Errors
///
/// [`Erreur::Chiffrement`] si le générateur système rend la main vide.
fn generer_nonce() -> Result<[u8; 12], Erreur> {
    let mut nonce = [0u8; 12];
    ring::rand::SystemRandom::new()
        .fill(&mut nonce)
        .map_err(|_| Erreur::Chiffrement)?;
    Ok(nonce)
}

/// Données associées liant `subject` et `reference` à la valeur
/// (`./user_secrets.sdd` `Must`) : un ligne posée pour un couple ne déchiffre pas sous
/// un autre. Le séparateur (0x1F, unit separator) n'apparaît ni dans un sujet OIDC ni
/// dans une référence `VNL_SECRET_`.
fn aad(subject: &str, reference: &str) -> Vec<u8> {
    format!("{subject}\x1f{reference}").into_bytes()
}

/// Clé AEAD ring à partir de la clé dérivée.
///
/// # Errors
///
/// [`Erreur::Chiffrement`] si ring refuse la clé (longueur — inatteignable à 32
/// octets, mais le résultat de ring est porté).
fn cle_aead(cle: &Zeroizing<[u8; 32]>) -> Result<ring::aead::LessSafeKey, Erreur> {
    ring::aead::UnboundKey::new(&ring::aead::AES_256_GCM, cle.as_slice())
        .map(ring::aead::LessSafeKey::new)
        .map_err(|_| Erreur::Chiffrement)
}

/// Chiffre `clair` (AES-256-GCM, nonce et données associées contractés) — le résultat
/// porte le tag d'authentification collé à la fin.
///
/// # Errors
///
/// [`Erreur::Chiffrement`] si le chiffrement échoue.
fn chiffrer(
    cle: &Zeroizing<[u8; 32]>,
    aad: &[u8],
    nonce: &[u8; 12],
    clair: &[u8],
) -> Result<Vec<u8>, Erreur> {
    let cle = cle_aead(cle)?;
    let nonce =
        ring::aead::Nonce::try_assume_unique_for_key(nonce).map_err(|_| Erreur::Chiffrement)?;
    let mut tampon = Vec::from(clair);
    cle.seal_in_place_append_tag(nonce, ring::aead::Aad::from(aad), &mut tampon)
        .map_err(|_| Erreur::Chiffrement)?;
    Ok(tampon)
}

/// Déchiffre ce que [`chiffrer`] a produit — une valeur indéchiffrable (secret de cookie
/// changé, ligne tronquée, clair non UTF-8) est une erreur : l'appelant la compte comme
/// absente (`./user_secrets.sdd` `Must`).
///
/// # Errors
///
/// [`Erreur::Chiffrement`] si le déchiffrement échoue.
fn dechiffrer(
    cle: &Zeroizing<[u8; 32]>,
    aad: &[u8],
    nonce: &[u8; 12],
    chiffré: &[u8],
) -> Result<Zeroizing<String>, Erreur> {
    let cle = cle_aead(cle)?;
    let nonce =
        ring::aead::Nonce::try_assume_unique_for_key(nonce).map_err(|_| Erreur::Chiffrement)?;
    // Le tampon porte le clair : il est zéroisé à la sortie de la fonction. `open_in_place`
    // REND la tranche de clair (le tag est vérifié mais le tampon n'est pas raccourci) —
    // c'est elle qu'il faut lire, pas le tampon entier.
    let mut tampon = Zeroizing::new(Vec::from(chiffré));
    let clair = cle
        .open_in_place(nonce, ring::aead::Aad::from(aad), &mut tampon)
        .map_err(|_| Erreur::Chiffrement)?;
    let texte = std::str::from_utf8(clair).map_err(|_| Erreur::Chiffrement)?;
    Ok(Zeroizing::new(texte.to_owned()))
}

#[cfg(test)]
mod tests {
    // Tests des Scenarios et `Must` de `./user_secrets.sdd` — table, magasin chiffré,
    // `resolve_for` et routes HTTP `/api/me/secrets`.

    use std::process::Command;

    use super::*;
    use crate::db::test_support::real_db;
    use axum::body::{Body, to_bytes};
    use axum::http::{Method, Request, StatusCode};
    use miryad_core::lymaille::definitions::provider;
    use miryad_core::lymaille::{LymailleError, SecretResolver};
    use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, PaginatorTrait, QueryFilter};
    use tower::ServiceExt;

    /// Secret de cookie des tests (valeur quelconque — HKDF accepte toute longueur).
    const SECRET: &str = "secret-de-test-des-jetons-personnels";
    /// Autre secret de cookie — une valeur écrite avec [`SECRET`] lui est indéchiffrable.
    const AUTRE_SECRET: &str = "autre-secret-de-test-des-jetons";
    /// Référence des tests — au préfixe dédié (`./secrets.sdd` `Exposes`).
    const REF: &str = "VNL_SECRET_PROXY";

    /// Lecture/écriture : une valeur posée est relue pour le même (`subject`, `reference`).
    #[tokio::test]
    async fn valeur_posee_est_lue() {
        let db = real_db().await;
        let magasin = UserSecrets::nouveau(db.clone(), SECRET).expect("magasin construit");
        magasin
            .poser("alice", REF, "sk-alice")
            .await
            .expect("la valeur se pose");
        let lue = magasin
            .lire("alice", REF)
            .await
            .expect("la lecture réussit")
            .expect("la valeur est relue");
        assert_eq!(&**lue, "sk-alice");
    }

    /// `Must` — chacun ne lit et n'écrit que les siennes : la valeur d'Alise est
    /// invisible pour Bob (même référence), et Bob pose la sienne.
    #[tokio::test]
    async fn chacun_ne_lit_que_ses_valeurs() {
        let db = real_db().await;
        let magasin = UserSecrets::nouveau(db.clone(), SECRET).expect("magasin construit");
        magasin
            .poser("alice", REF, "sk-alice")
            .await
            .expect("la valeur d'Alise se pose");
        let invisible = magasin.lire("bob", REF).await.expect("la lecture réussit");
        assert!(
            invisible.is_none(),
            "Bob ne doit pas voir la valeur d'Alise"
        );
        magasin
            .poser("bob", REF, "sk-bob")
            .await
            .expect("la valeur de Bob se pose");
        assert_eq!(
            &**magasin
                .lire("bob", REF)
                .await
                .expect("la lecture réussit")
                .expect("la valeur de Bob"),
            "sk-bob"
        );
        assert_eq!(
            &**magasin
                .lire("alice", REF)
                .await
                .expect("la lecture réussit")
                .expect("la valeur d'Alise"),
            "sk-alice"
        );
    }

    /// Scenario: `écriture seule` (partie base) — la valeur n'apparaît jamais en clair
    /// en base : la ligne posée porte un chiffré qui ne contient pas la valeur et un
    /// nonce de 12 octets.
    #[tokio::test]
    async fn valeur_jamais_en_clair_en_base() {
        const VALEUR: &str = "sk-ne-doit-jamais-paraitre-en-clair";
        let db = real_db().await;
        let magasin = UserSecrets::nouveau(db.clone(), SECRET).expect("magasin construit");
        magasin
            .poser("alice", REF, VALEUR)
            .await
            .expect("la valeur se pose");

        let ligne = entite::Entity::find()
            .filter(entite::Column::Subject.eq("alice"))
            .filter(entite::Column::Reference.eq(REF))
            .one(&db)
            .await
            .expect("la requête réussit")
            .expect("la ligne existe");
        assert!(
            !String::from_utf8_lossy(&ligne.ciphertext).contains(VALEUR),
            "le chiffré ne doit pas contenir la valeur en clair"
        );
        assert_eq!(ligne.nonce.len(), 12, "le nonce fait 12 octets");
    }

    /// `Must` — nonce aléatoire par écriture : remplacer la valeur donne un nonce neuf.
    #[tokio::test]
    async fn nonce_distinct_par_ecriture() {
        let db = real_db().await;
        let magasin = UserSecrets::nouveau(db.clone(), SECRET).expect("magasin construit");
        magasin
            .poser("alice", REF, "sk-premiere")
            .await
            .expect("première pose");
        let nonce_premier = nonce_de(&db, "alice").await;
        magasin
            .poser("alice", REF, "sk-seconde")
            .await
            .expect("remplacement");
        let nonce_second = nonce_de(&db, "alice").await;
        assert_ne!(nonce_premier, nonce_second, "chaque écriture a son nonce");
        assert_eq!(
            &**magasin
                .lire("alice", REF)
                .await
                .expect("la lecture réussit")
                .expect("la valeur"),
            "sk-seconde"
        );
    }

    /// Nonce stocké de la ligne de `subject` (par l'entité).
    async fn nonce_de(db: &DatabaseConnection, subject: &str) -> Vec<u8> {
        entite::Entity::find()
            .filter(entite::Column::Subject.eq(subject))
            .filter(entite::Column::Reference.eq(REF))
            .one(db)
            .await
            .expect("la requête réussit")
            .expect("la ligne existe")
            .nonce
    }

    /// `Must` — une valeur indéchiffrable (secret de cookie changé) compte comme
    /// absente : un magasin muni d'un autre secret ne lit pas une valeur écrite avec
    /// [`SECRET`].
    #[tokio::test]
    async fn valeur_indechiffrable_compte_comme_absente() {
        let db = real_db().await;
        let premier = UserSecrets::nouveau(db.clone(), SECRET).expect("magasin construit");
        premier
            .poser("alice", REF, "sk-alice")
            .await
            .expect("la valeur se pose");
        let autre = UserSecrets::nouveau(db.clone(), AUTRE_SECRET).expect("magasin construit");
        let lue = autre.lire("alice", REF).await.expect("la lecture réussit");
        assert!(
            lue.is_none(),
            "une valeur indéchiffrable compte comme absente"
        );
    }

    /// Scenario: `référence refusée` (partie magasin — le 422 de la route est partie 2) :
    /// une référence sans le préfixe `VNL_SECRET_` (ou à queue vide, ou sensible à la
    /// casse) est refusée et rien n'est écrit.
    #[tokio::test]
    async fn reference_sans_prefixe_refusee() {
        let db = real_db().await;
        let magasin = UserSecrets::nouveau(db.clone(), SECRET).expect("magasin construit");
        for refusee in [
            "DATABASE_URL",
            "VNL_SECRET_",
            "vnl_secret_proxy",
            " VNL_SECRET_PROXY",
        ] {
            let erreur = magasin
                .poser("alice", refusee, "sk-x")
                .await
                .expect_err("une référence sans le préfixe doit être refusée");
            assert!(
                matches!(erreur, Erreur::ReferenceRefusee),
                "ReferenceRefusee attendu pour {refusee:?}, obtenu : {erreur:?}"
            );
        }
        let total = entite::Entity::find()
            .count(&db)
            .await
            .expect("le comptage réussit");
        assert_eq!(total, 0, "rien ne doit être écrit");
    }

    /// `Must` — valeur non vide, 4096 octets au plus : vide et 4097 octets refusés,
    /// 4096 octets passent et se relisent.
    #[tokio::test]
    async fn valeur_hors_bornes_refusee() {
        let db = real_db().await;
        let magasin = UserSecrets::nouveau(db.clone(), SECRET).expect("magasin construit");
        let vide = magasin
            .poser("alice", REF, "")
            .await
            .expect_err("valeur vide refusée");
        assert!(matches!(vide, Erreur::ValeurRefusee), "obtenu : {vide:?}");
        let trop_gros = magasin
            .poser("alice", REF, &"x".repeat(VALEUR_MAX_OCTETS + 1))
            .await
            .expect_err("4097 octets refusés");
        assert!(
            matches!(trop_gros, Erreur::ValeurRefusee),
            "obtenu : {trop_gros:?}"
        );
        let au_bord = "x".repeat(VALEUR_MAX_OCTETS);
        magasin
            .poser("alice", REF, &au_bord)
            .await
            .expect("4096 octets passent");
        assert_eq!(
            &**magasin
                .lire("alice", REF)
                .await
                .expect("la lecture réussit")
                .expect("la valeur"),
            au_bord
        );
    }

    /// Lecture/écriture/suppression : une seconde pose remplace (une seule ligne),
    /// `retirer` retire (`true` puis `false`).
    #[tokio::test]
    async fn remplacement_et_retrait() {
        let db = real_db().await;
        let magasin = UserSecrets::nouveau(db.clone(), SECRET).expect("magasin construit");
        magasin
            .poser("alice", REF, "sk-premiere")
            .await
            .expect("première pose");
        magasin
            .poser("alice", REF, "sk-seconde")
            .await
            .expect("remplacement");
        assert_eq!(
            &**magasin
                .lire("alice", REF)
                .await
                .expect("la lecture réussit")
                .expect("la valeur"),
            "sk-seconde",
            "le remplacement prend effet"
        );
        let total = entite::Entity::find()
            .count(&db)
            .await
            .expect("le comptage réussit");
        assert_eq!(total, 1, "le remplacement ne duplique pas la ligne");
        assert!(
            magasin
                .retirer("alice", REF)
                .await
                .expect("le retrait réussit"),
            "la ligne existait"
        );
        assert!(
            magasin
                .lire("alice", REF)
                .await
                .expect("la lecture réussit")
                .is_none(),
            "la valeur a disparu"
        );
        assert!(
            !magasin
                .retirer("alice", REF)
                .await
                .expect("le retrait réussit"),
            "plus rien à retirer"
        );
    }

    /// Marqueur du mode processus fils (la valeur est le Scenario à jouer).
    const MARQUEUR_FILS: &str = "VNL_USER_SECRETS_TEST_MODE";

    /// Scenario: `chacun sa clé` — deux utilisateurs dont un seul a posé une valeur pour
    /// `VNL_SECRET_PROXY` : la référence résolue pour chacun, le premier obtient sa
    /// valeur, le second celle de la variable d'environnement. Une référence sans
    /// préfixe est refusée ; une valeur indéchiffrable (autre secret de cookie) compte
    /// comme absente et retombe sur l'environnement.
    ///
    /// Le test se relance lui-même dans un processus fils porteur de la variable
    /// d'environnement (`std::env::set_var` est `unsafe` sous l'édition 2024 et le
    /// harnais interdit `unsafe_code`) — même pattern que `../secrets.rs`.
    #[tokio::test]
    async fn chacun_sa_cle() {
        const VALEUR_ALICE: &str = "sk-alice-personnelle";
        const VALEUR_ENV: &str = "sk-partage-de-l-admin";
        match std::env::var(MARQUEUR_FILS).ok().as_deref() {
            Some("fils") => {
                assert_eq!(
                    std::env::var(REF).expect("prérequis du Scenario"),
                    VALEUR_ENV
                );
                let db = real_db().await;
                configurer(db.clone(), SECRET).expect("le magasin se configure");
                let magasin = magasin().expect("le magasin se lit");
                magasin
                    .poser("alice", REF, VALEUR_ALICE)
                    .await
                    .expect("la valeur d'Alise se pose");
                let resolveur = crate::secrets::AppSecretResolver;
                // Alise obtient sa valeur…
                let alice = resolveur
                    .resolve_for(REF, "alice")
                    .await
                    .expect("la valeur d'Alise se résout");
                assert_eq!(&**alice, VALEUR_ALICE);
                // …Bob obtient celle de la variable d'environnement.
                let bob = resolveur
                    .resolve_for(REF, "bob")
                    .await
                    .expect("Bob retombe sur l'environnement");
                assert_eq!(&**bob, VALEUR_ENV);
                // Une référence sans préfixe est refusée (l'environnement n'est pas lu).
                let refusee = resolveur
                    .resolve_for("DATABASE_URL", "alice")
                    .await
                    .expect_err("une référence sans préfixe est refusée");
                assert!(
                    matches!(refusee, LymailleError::SecretUnresolved(ref r) if r == "DATABASE_URL"),
                    "SecretUnresolved(DATABASE_URL) attendu, obtenu : {refusee:?}"
                );
                // Une valeur indéchiffrable (autre secret de cookie) compte comme
                // absente : Cléa retombe sur la variable d'environnement.
                UserSecrets::nouveau(db.clone(), AUTRE_SECRET)
                    .expect("magasin construit")
                    .poser("clea", REF, "sk-clea-indechiffrable")
                    .await
                    .expect("la valeur de Cléa se pose");
                let clea = resolveur
                    .resolve_for(REF, "clea")
                    .await
                    .expect("Cléa retombe sur l'environnement");
                assert_eq!(&**clea, VALEUR_ENV);
            }
            None => assert_fils_ok(
                &relancer("chacun_sa_cle", &[(REF, VALEUR_ENV)]),
                "chacun sa clé",
            ),
            Some(autre) => panic!("mode fils inattendu : {autre}"),
        }
    }

    /// Relance le test donné dans un processus fils porteur des variables `vars`
    /// (même pattern que `../secrets.rs`).
    fn relancer(test: &str, vars: &[(&str, &str)]) -> std::process::Output {
        let mut command =
            Command::new(std::env::current_exe().expect("binaire de test introuvable"));
        command
            .arg("--exact")
            .arg(format!("user_secrets::tests::{test}"))
            .env(MARQUEUR_FILS, "fils");
        for (nom, valeur) in vars {
            command.env(nom, valeur);
        }
        command.output().expect("le processus fils se lance")
    }

    /// Le fils a réussi son seul test (sinon : statut et sorties, pour diagnostic).
    fn assert_fils_ok(sortie: &std::process::Output, quoi: &str) {
        let stdout = String::from_utf8_lossy(&sortie.stdout);
        let stderr = String::from_utf8_lossy(&sortie.stderr);
        assert!(
            sortie.status.success() && stdout.contains("test result: ok. 1 passed"),
            "{quoi} : fils en échec, statut {:?}, stdout :\n{stdout}\nstderr :\n{stderr}",
            sortie.status.code(),
        );
    }

    /// Scenario: `jeton propre à chaque utilisateur, sans variable d'environnement` — une
    /// référence `VNL_SECRET_BYOT_` dont la variable d'environnement du même nom est
    /// définie : résolue pour un utilisateur qui n'a rien posé, puis pour un qui a posé sa
    /// valeur. Le premier obtient `SecretUnresolved` (JAMAIS la variable d'environnement,
    /// même si la lecture en base échoue), le second sa valeur. `resolve` seule ne lit
    /// jamais l'environnement pour une telle référence.
    ///
    /// Relancé dans un processus fils porteur de la variable (même pattern que
    /// `chacun_sa_cle`) ; la panne de base est simulée par la fermeture de la connexion
    /// partagée avec le magasin (`close_by_ref` : le pool est partagé par tous les clones).
    #[tokio::test]
    async fn jeton_byot_sans_repli_environnement() {
        const REF_BYOT: &str = "VNL_SECRET_BYOT_SMART_PROXY";
        const VALEUR_ENV: &str = "sk-de-l-environnement-ne-doit-sortir";
        const VALEUR_ALICE: &str = "sk-alice-byot";
        match std::env::var(MARQUEUR_FILS).ok().as_deref() {
            Some("fils") => {
                assert_eq!(
                    std::env::var(REF_BYOT).expect("prérequis du Scenario"),
                    VALEUR_ENV
                );
                let db = real_db().await;
                configurer(db.clone(), SECRET).expect("le magasin se configure");
                let magasin = magasin().expect("le magasin se lit");
                let resolveur = crate::secrets::AppSecretResolver;

                // `resolve` seule ne lit jamais l'environnement pour une référence BYOT.
                let seule = resolveur
                    .resolve(REF_BYOT)
                    .expect_err("une référence BYOT n'a jamais de repli environnement");
                assert!(
                    matches!(seule, LymailleError::SecretUnresolved(ref r) if r == REF_BYOT),
                    "SecretUnresolved({REF_BYOT}) attendu, obtenu : {seule:?}"
                );

                // Un utilisateur qui n'a rien posé : `SecretUnresolved`, jamais la variable.
                let absent = resolveur
                    .resolve_for(REF_BYOT, "bob")
                    .await
                    .expect_err("Bob n'a rien posé : pas de repli environnement");
                assert!(
                    matches!(absent, LymailleError::SecretUnresolved(ref r) if r == REF_BYOT),
                    "SecretUnresolved({REF_BYOT}) attendu, obtenu : {absent:?}"
                );

                // Un utilisateur qui a posé sa valeur : sa valeur.
                magasin
                    .poser("alice", REF_BYOT, VALEUR_ALICE)
                    .await
                    .expect("la valeur d'Alise se pose");
                let alice = resolveur
                    .resolve_for(REF_BYOT, "alice")
                    .await
                    .expect("la valeur d'Alise se résout");
                assert_eq!(&**alice, VALEUR_ALICE);

                // Même si la lecture en base échoue (connexion fermée) : jamais la
                // variable d'environnement.
                db.close_by_ref()
                    .await
                    .expect("la connexion partagée se ferme");
                let panne = resolveur
                    .resolve_for(REF_BYOT, "carla")
                    .await
                    .expect_err("panne de base : pas de repli environnement");
                assert!(
                    matches!(panne, LymailleError::SecretUnresolved(ref r) if r == REF_BYOT),
                    "SecretUnresolved({REF_BYOT}) attendu, obtenu : {panne:?}"
                );
            }
            None => assert_fils_ok(
                &relancer(
                    "jeton_byot_sans_repli_environnement",
                    &[(REF_BYOT, VALEUR_ENV)],
                ),
                "jeton BYOT sans repli",
            ),
            Some(autre) => panic!("mode fils inattendu : {autre}"),
        }
    }

    /// Scenario: `la liste dit s'il existe une clé partagée` — un fournisseur à référence
    /// partagée dont la variable est définie, un dont la variable manque, et un
    /// `VNL_SECRET_BYOT_` : chaque entrée de `GET /api/me/secrets` porte `shared` — vrai
    /// seulement pour la première (la variable existe ET la référence n'est pas BYOT).
    ///
    /// Relancé dans un processus fils porteur de la variable de la référence partagée.
    #[tokio::test]
    async fn la_liste_dit_une_cle_partagee() {
        const REF_PARTAGEE: &str = "VNL_SECRET_LISTE_PARTAGEE";
        const REF_ABSENTE: &str = "VNL_SECRET_LISTE_ABSENTE";
        const REF_BYOT: &str = "VNL_SECRET_BYOT_LISTE";
        const REF_VIDE: &str = "VNL_SECRET_LISTE_VIDE";
        const VALEUR_ENV: &str = "sk-cle-partagee-de-l-admin";
        match std::env::var(MARQUEUR_FILS).ok().as_deref() {
            Some("fils") => {
                assert_eq!(
                    std::env::var(REF_PARTAGEE).expect("prérequis du Scenario"),
                    VALEUR_ENV
                );
                let db = real_db().await;
                configurer(db.clone(), SECRET).expect("le magasin se configure");
                semer_fournisseur(&db, "fournisseur-liste-partagee", Some(REF_PARTAGEE)).await;
                semer_fournisseur(&db, "fournisseur-liste-absente", Some(REF_ABSENTE)).await;
                semer_fournisseur(&db, "fournisseur-liste-byot", Some(REF_BYOT)).await;
                semer_fournisseur(&db, "fournisseur-liste-vide", Some(REF_VIDE)).await;

                let resp = routeur(&db)
                    .oneshot(requete(
                        Method::GET,
                        "/api/me/secrets",
                        &cookie_session("alice-liste"),
                        None,
                    ))
                    .await
                    .expect("la requête aboutit");
                assert_eq!(resp.status(), StatusCode::OK);
                let texte = corps_texte(resp).await;
                assert_eq!(
                    entree_de(&texte, REF_PARTAGEE)["shared"],
                    serde_json::json!(true),
                    "variable définie et référence non BYOT : clé partagée"
                );
                assert_eq!(
                    entree_de(&texte, REF_ABSENTE)["shared"],
                    serde_json::json!(false),
                    "variable manquante : pas de clé partagée"
                );
                assert_eq!(
                    entree_de(&texte, REF_BYOT)["shared"],
                    serde_json::json!(false),
                    "une référence BYOT n'a jamais de clé partagée"
                );
                assert_eq!(
                    entree_de(&texte, REF_VIDE)["shared"],
                    serde_json::json!(false),
                    "variable définie mais vide : pas de clé partagée"
                );
            }
            None => assert_fils_ok(
                &relancer(
                    "la_liste_dit_une_cle_partagee",
                    &[(REF_PARTAGEE, VALEUR_ENV), (REF_VIDE, "")],
                ),
                "liste et clé partagée",
            ),
            Some(autre) => panic!("mode fils inattendu : {autre}"),
        }
    }

    // ——— Routes HTTP `GET`/`PUT`/`DELETE /api/me/secrets` ———

    // Les tests de routes qui écrivent ont besoin du magasin processus ([`MAGASIN`],
    // configuré UNE fois par processus) sur LEUR base : une connexion `sqlite::memory:`
    // ne se partage pas entre les runtimes des `#[tokio::test]` (la base migrée meurt
    // avec le runtime qui l'a créée — la pool rouvre alors une connexion vide). Chaque
    // test se relance donc dans un processus fils porteur de [`MARQUEUR_FILS`] — même
    // pattern que `chacun_sa_cle` : le fils configure le magasin sur sa propre base
    // migrée puis joue le Scenario.

    /// Routeur de test : le routeur de production ([`router`]) monté sur l'état de test
    /// de la base donnée.
    fn routeur(db: &DatabaseConnection) -> axum::Router {
        router().with_state(etat(db.clone()))
    }

    /// `AppState` de test sur la base fournie (même forme que `../api/feeds.rs`) — clé de
    /// cookies nulle, comme [`cookie_session`].
    fn etat(db: DatabaseConnection) -> crate::AppState {
        crate::AppState {
            config: crate::config::Config {
                oidc_issuer_url: "https://issuer.example.com".to_string(),
                oidc_client_id: "client-id".to_string(),
                oidc_client_secret: "client-secret".to_string(),
                oidc_redirect_url: "https://app.example.com/callback".to_string(),
                oidc_scopes: vec![],
                oidc_ca_cert: None,
                oidc_connect_timeout: std::time::Duration::from_secs(5),
                oidc_timeout: std::time::Duration::from_secs(15),
                cookie_secret: "0".repeat(64),
                database_url: "sqlite::memory:".to_string(),
                listen_addr: "0.0.0.0:8080".to_string(),
                static_dir: "./static".to_string(),
                k8s_namespace: None,
                application_name: None,
                default_home_storage_class: None,
                default_home_access_mode: None,
                default_project_storage_class: None,
                default_project_access_mode: None,
                restate_admin_url: None,
                restate_ingress_url: None,
                workflow_listen: "0.0.0.0:9080".to_string(),
                workflow_deployment_url: None,
                subagent_max_secs: 2700,
                widget_max_duration: std::time::Duration::from_secs(300),
                widget_max_operations: 0,
                widget_max_result_bytes: 1_048_576,
                metrics_listen: "0.0.0.0:9090".to_string(),
                prometheus_url: None,
                prometheus_tenant: None,
                prometheus_token: None,
                prometheus_username: None,
                prometheus_password: None,
            },
            cookie_key: cookie::Key::from(&[0u8; 64]),
            k8s: std::sync::Arc::new(tokio::sync::Mutex::new(None)),
            auth: crate::auth::test_support::test_auth_state_with_db(db),
            shared_sandbox_state: crate::ws::sandbox_state::SharedState::new(),
            workflow: None,
            feeds: None,
            widgets: crate::widgets::runtime::WidgetRuntime::pour_tests(),
        }
    }

    /// Cookie de session du sujet donné (même clé que [`etat`]) — comme
    /// `main.rs::session_cookie`.
    fn cookie_session(subject: &str) -> String {
        let identity = miryad_core::auth::OidcIdentity {
            id_token: "e30.eyJleHAiOjQxMDI0NDQ4MDB9.signature".to_string(),
            subject: subject.to_string(),
            email: None,
            preferred_username: None,
        };
        miryad_core::auth::cookie::build_set_cookie(
            &identity,
            &cookie::Key::from(&[0u8; 64]),
            false,
        )
        .split(';')
        .next()
        .expect("cookie avec paire nom=valeur")
        .to_string()
    }

    /// Sème un fournisseur (ligne `miryad_lymaille_providers`, colonne `provider` = la
    /// source de vérité) — même patron que `../api/probes.rs`.
    async fn semer_fournisseur(db: &DatabaseConnection, nom: &str, auth: Option<&str>) {
        let moteur = lymaille::Provider::new(
            nom.to_string(),
            "openai".to_string(),
            "https://proxy.example.com/v1".to_string(),
            auth.map(str::to_string),
            lymaille::ProviderLevel::User,
        )
        .expect("des références simples font un fournisseur");
        let actif = provider::ActiveModel {
            id: sea_orm::ActiveValue::NotSet,
            name: sea_orm::ActiveValue::Set(nom.to_string()),
            kind: sea_orm::ActiveValue::Set("openai".to_string()),
            level: sea_orm::ActiveValue::Set("user".to_string()),
            provider: sea_orm::ActiveValue::Set(
                serde_json::to_value(&moteur).expect("fournisseur sérialisable"),
            ),
            created_at: sea_orm::ActiveValue::Set(chrono::Utc::now()),
        };
        provider::Entity::insert(actif)
            .exec(db)
            .await
            .expect("fournisseur semé");
    }

    /// Requête portée par le cookie de `subject` ; corps JSON optionnel.
    fn requete(
        method: Method,
        uri: &str,
        cookie: &str,
        corps: Option<serde_json::Value>,
    ) -> Request<Body> {
        let mut builder = Request::builder()
            .method(method)
            .uri(uri)
            .header("Cookie", cookie);
        let body = match corps {
            Some(corps) => {
                builder = builder.header("Content-Type", "application/json");
                Body::from(corps.to_string())
            }
            None => Body::empty(),
        };
        builder.body(body).expect("requête valide")
    }

    /// Corps d'une réponse, lu en texte (assertions « la valeur n'apparaît dans aucune
    /// réponse » et « 422 avec un code »).
    async fn corps_texte(resp: axum::response::Response) -> String {
        let corps = to_bytes(resp.into_body(), 1 << 20)
            .await
            .expect("le corps se lit");
        String::from_utf8(corps.to_vec()).expect("corps UTF-8")
    }

    /// Le champ `error` d'un corps au format `{"error": …}`.
    async fn erreur_corps(resp: axum::response::Response) -> String {
        serde_json::from_str::<serde_json::Value>(&corps_texte(resp).await)
            .expect("corps JSON")
            .get("error")
            .and_then(serde_json::Value::as_str)
            .expect("corps au format {\"error\": …}")
            .to_owned()
    }

    /// Entrée d'un tableau `GET /api/me/secrets` pour une référence donnée.
    fn entree_de(corps: &str, reference: &str) -> serde_json::Value {
        let entrees: Vec<serde_json::Value> =
            serde_json::from_str(corps).expect("le corps est un tableau JSON");
        entrees
            .iter()
            .find(|entree| entree["reference"] == serde_json::json!(reference))
            .cloned()
            .expect("l'entrée de la référence est rendue")
    }

    /// Scenario: `écriture seule` — une valeur posée par `PUT` : `GET` rend `set` vrai
    /// pour l'appelant, la valeur n'apparaît dans aucune réponse et n'est pas en clair
    /// en base. (« Aucun log » : hors portée des tests — voir le rapport.)
    #[tokio::test]
    async fn ecriture_seule_via_les_routes() {
        match std::env::var(MARQUEUR_FILS).ok().as_deref() {
            Some("fils") => {
                let db = real_db().await;
                configurer(db.clone(), SECRET).expect("le magasin se configure");
                ecriture_seule_fils(routeur(&db), &db).await;
            }
            None => assert_fils_ok(
                &relancer("ecriture_seule_via_les_routes", &[]),
                "écriture seule",
            ),
            Some(autre) => panic!("mode fils inattendu : {autre}"),
        }
    }

    /// Le Scenario `écriture seule`, joué dans le processus fils (magasin configuré sur
    /// sa propre base).
    async fn ecriture_seule_fils(app: axum::Router, db: &DatabaseConnection) {
        const VALEUR: &str = "sk-jamais-rendue-par-une-route";
        const REF: &str = "VNL_SECRET_ECRITURE_SEULE";
        semer_fournisseur(db, "fournisseur-ecriture-seule", Some(REF)).await;

        // Pose : 204, corps vide.
        let resp = app
            .clone()
            .oneshot(requete(
                Method::PUT,
                &format!("/api/me/secrets/{REF}"),
                &cookie_session("alice-routes"),
                Some(serde_json::json!({"value": VALEUR})),
            ))
            .await
            .expect("la requête aboutit");
        assert_eq!(resp.status(), StatusCode::NO_CONTENT);

        // Lecture : l'entrée est là avec `set` vrai, la valeur absente de la réponse.
        let resp = app
            .clone()
            .oneshot(requete(
                Method::GET,
                "/api/me/secrets",
                &cookie_session("alice-routes"),
                None,
            ))
            .await
            .expect("la requête aboutit");
        assert_eq!(resp.status(), StatusCode::OK);
        let texte = corps_texte(resp).await;
        assert!(
            !texte.contains(VALEUR),
            "la valeur ne doit apparaître dans aucune réponse"
        );
        let entree = entree_de(&texte, REF);
        assert_eq!(
            entree["provider"],
            serde_json::json!("fournisseur-ecriture-seule")
        );
        assert_eq!(entree["set"], serde_json::json!(true));

        // Pas en clair en base : la ligne posée par la route porte un chiffré qui ne
        // contient pas la valeur.
        let ligne = entite::Entity::find()
            .filter(entite::Column::Subject.eq("alice-routes"))
            .filter(entite::Column::Reference.eq(REF))
            .one(db)
            .await
            .expect("la requête réussit")
            .expect("la ligne existe");
        assert!(
            !String::from_utf8_lossy(&ligne.ciphertext).contains(VALEUR),
            "le chiffré ne doit pas contenir la valeur en clair"
        );
    }

    /// Scenario: `référence refusée` — `DATABASE_URL` (sans préfixe), puis une référence
    /// au préfixe qu'aucun fournisseur ne nomme : `422` avec un code, rien d'écrit.
    #[tokio::test]
    async fn reference_refusee_via_les_routes() {
        match std::env::var(MARQUEUR_FILS).ok().as_deref() {
            Some("fils") => {
                let db = real_db().await;
                configurer(db.clone(), SECRET).expect("le magasin se configure");
                reference_refusee_fils(routeur(&db), &db).await;
            }
            None => assert_fils_ok(
                &relancer("reference_refusee_via_les_routes", &[]),
                "référence refusée",
            ),
            Some(autre) => panic!("mode fils inattendu : {autre}"),
        }
    }

    /// Le Scenario `référence refusée`, joué dans le processus fils.
    async fn reference_refusee_fils(app: axum::Router, db: &DatabaseConnection) {
        let cookie = cookie_session("bob-routes");

        for (reference, marqueur) in [
            ("DATABASE_URL", "VNL-APP-USEC-001"),
            (
                "VNL_SECRET_AUCUN_FORNISSEUR_NE_LA_NOMME",
                "VNL-APP-USEC-006",
            ),
        ] {
            let resp = app
                .clone()
                .oneshot(requete(
                    Method::PUT,
                    &format!("/api/me/secrets/{reference}"),
                    &cookie,
                    Some(serde_json::json!({"value": "sk-x"})),
                ))
                .await
                .expect("la requête aboutit");
            assert_eq!(
                resp.status(),
                StatusCode::UNPROCESSABLE_ENTITY,
                "{reference} doit être refusée en 422"
            );
            let erreur = erreur_corps(resp).await;
            assert!(
                erreur.contains(marqueur),
                "{reference} : marqueur {marqueur} attendu dans {erreur:?}"
            );
        }

        let total = entite::Entity::find()
            .filter(entite::Column::Subject.eq("bob-routes"))
            .count(db)
            .await
            .expect("le comptage réussit");
        assert_eq!(total, 0, "rien ne doit être écrit");
    }

    /// `Must` — « le `subject` vient de la session, jamais de la requête » : sans cookie,
    /// les trois routes rendent `401`. Pas besoin du magasin : la requête est rejetée par
    /// l'extracteur [`AuthUser`] avant d'atteindre le corps du gestionnaire.
    #[tokio::test]
    async fn sans_session_401() {
        let db = real_db().await;
        let app = routeur(&db);
        for (method, uri) in [
            (Method::GET, "/api/me/secrets"),
            (Method::PUT, "/api/me/secrets/VNL_SECRET_ROUTES"),
            (Method::DELETE, "/api/me/secrets/VNL_SECRET_ROUTES"),
        ] {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(method.clone())
                        .uri(uri)
                        .body(Body::empty())
                        .expect("requête valide"),
                )
                .await
                .expect("la requête aboutit");
            assert_eq!(
                resp.status(),
                StatusCode::UNAUTHORIZED,
                "{method} {uri} sans session"
            );
        }
    }

    /// `Must` — « la valeur vit dans un `Zeroizing` » : la valeur reçue par
    /// `PUT` porte le type [`Zeroizing`] — vérification AU TYPE : ce test ne
    /// compile pas si le champ redevient un `String` simple (la zéroisation
    /// d'un tampon abandonné n'est pas observable au runtime).
    #[test]
    fn la_valeur_recue_par_put_vit_dans_un_zeroizing() {
        fn lit_la_valeur(valeur: &Zeroizing<String>) -> usize {
            valeur.len()
        }
        let corps: CorpsPose = serde_json::from_str(r#"{"value": "sk-test"}"#)
            .expect("le corps au format `{ \"value\": … }` se désérialise");
        assert_eq!(lit_la_valeur(&corps.value), 7);
    }

    /// `Must` — « chacun ne lit et n'écrit que les siennes » : la valeur d'Alise est
    /// invisible pour Bob (`set` faux chez Bob, vrai chez Alise).
    #[tokio::test]
    async fn isolation_par_sujet_via_les_routes() {
        match std::env::var(MARQUEUR_FILS).ok().as_deref() {
            Some("fils") => {
                let db = real_db().await;
                configurer(db.clone(), SECRET).expect("le magasin se configure");
                isolation_fils(routeur(&db), &db).await;
            }
            None => assert_fils_ok(
                &relancer("isolation_par_sujet_via_les_routes", &[]),
                "isolation par sujet",
            ),
            Some(autre) => panic!("mode fils inattendu : {autre}"),
        }
    }

    /// L'isolation par sujet, jouée dans le processus fils.
    async fn isolation_fils(app: axum::Router, db: &DatabaseConnection) {
        const REF_ISO: &str = "VNL_SECRET_ISOLATION";
        semer_fournisseur(db, "fournisseur-isolation", Some(REF_ISO)).await;

        let resp = app
            .clone()
            .oneshot(requete(
                Method::PUT,
                &format!("/api/me/secrets/{REF_ISO}"),
                &cookie_session("alice-isolation"),
                Some(serde_json::json!({"value": "sk-alise-personnelle"})),
            ))
            .await
            .expect("la requête aboutit");
        assert_eq!(resp.status(), StatusCode::NO_CONTENT);

        let resp = app
            .clone()
            .oneshot(requete(
                Method::GET,
                "/api/me/secrets",
                &cookie_session("bob-isolation"),
                None,
            ))
            .await
            .expect("la requête aboutit");
        let entree = entree_de(&corps_texte(resp).await, REF_ISO);
        assert_eq!(
            entree["set"],
            serde_json::json!(false),
            "Bob ne voit pas la valeur d'Alise"
        );

        let resp = app
            .clone()
            .oneshot(requete(
                Method::GET,
                "/api/me/secrets",
                &cookie_session("alice-isolation"),
                None,
            ))
            .await
            .expect("la requête aboutit");
        let entree = entree_de(&corps_texte(resp).await, REF_ISO);
        assert_eq!(
            entree["set"],
            serde_json::json!(true),
            "Alise voit sa valeur posée"
        );
    }

    /// `Must` — « valeur non vide, 4096 octets au plus » : une valeur vide posée par la
    /// route est refusée `422` (`VNL-APP-USEC-002`), rien d'écrit.
    #[tokio::test]
    async fn valeur_vide_refusee_via_les_routes() {
        match std::env::var(MARQUEUR_FILS).ok().as_deref() {
            Some("fils") => {
                let db = real_db().await;
                configurer(db.clone(), SECRET).expect("le magasin se configure");
                valeur_vide_fils(routeur(&db), &db).await;
            }
            None => assert_fils_ok(
                &relancer("valeur_vide_refusee_via_les_routes", &[]),
                "valeur hors bornes",
            ),
            Some(autre) => panic!("mode fils inattendu : {autre}"),
        }
    }

    /// La borne de valeur, jouée dans le processus fils.
    async fn valeur_vide_fils(app: axum::Router, db: &DatabaseConnection) {
        const REF: &str = "VNL_SECRET_BORNES";
        semer_fournisseur(db, "fournisseur-bornes", Some(REF)).await;

        let resp = app
            .clone()
            .oneshot(requete(
                Method::PUT,
                &format!("/api/me/secrets/{REF}"),
                &cookie_session("sujet-bornes"),
                Some(serde_json::json!({"value": ""})),
            ))
            .await
            .expect("la requête aboutit");
        assert_eq!(
            resp.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "valeur vide refusée"
        );
        let erreur = erreur_corps(resp).await;
        assert!(
            erreur.contains("VNL-APP-USEC-002"),
            "marqueur VNL-APP-USEC-002 attendu dans {erreur:?}"
        );

        let total = entite::Entity::find()
            .filter(entite::Column::Subject.eq("sujet-bornes"))
            .count(db)
            .await
            .expect("le comptage réussit");
        assert_eq!(total, 0, "rien ne doit être écrit");
    }

    /// `Exposes` — `DELETE` retire : après la pose, le `DELETE` rend `204` et le `GET`
    /// suivant rend `set` faux ; un second `DELETE` reste `204` (idempotent).
    #[tokio::test]
    async fn retrait_via_les_routes() {
        match std::env::var(MARQUEUR_FILS).ok().as_deref() {
            Some("fils") => {
                let db = real_db().await;
                configurer(db.clone(), SECRET).expect("le magasin se configure");
                retrait_fils(routeur(&db), &db).await;
            }
            None => assert_fils_ok(&relancer("retrait_via_les_routes", &[]), "retrait"),
            Some(autre) => panic!("mode fils inattendu : {autre}"),
        }
    }

    /// Le retrait, joué dans le processus fils.
    async fn retrait_fils(app: axum::Router, db: &DatabaseConnection) {
        const REF: &str = "VNL_SECRET_RETRAIT";
        semer_fournisseur(db, "fournisseur-retrait", Some(REF)).await;
        let cookie = cookie_session("alice-retrait");

        let resp = app
            .clone()
            .oneshot(requete(
                Method::PUT,
                &format!("/api/me/secrets/{REF}"),
                &cookie,
                Some(serde_json::json!({"value": "sk-a-retirer"})),
            ))
            .await
            .expect("la requête aboutit");
        assert_eq!(resp.status(), StatusCode::NO_CONTENT);

        let resp = app
            .clone()
            .oneshot(requete(Method::GET, "/api/me/secrets", &cookie, None))
            .await
            .expect("la requête aboutit");
        let entree = entree_de(&corps_texte(resp).await, REF);
        assert_eq!(
            entree["set"],
            serde_json::json!(true),
            "posée avant retrait"
        );

        let resp = app
            .clone()
            .oneshot(requete(
                Method::DELETE,
                &format!("/api/me/secrets/{REF}"),
                &cookie,
                None,
            ))
            .await
            .expect("la requête aboutit");
        assert_eq!(resp.status(), StatusCode::NO_CONTENT);

        let resp = app
            .clone()
            .oneshot(requete(Method::GET, "/api/me/secrets", &cookie, None))
            .await
            .expect("la requête aboutit");
        let entree = entree_de(&corps_texte(resp).await, REF);
        assert_eq!(
            entree["set"],
            serde_json::json!(false),
            "retrait effectif : le repli environnement redevient la source"
        );

        let resp = app
            .clone()
            .oneshot(requete(
                Method::DELETE,
                &format!("/api/me/secrets/{REF}"),
                &cookie,
                None,
            ))
            .await
            .expect("la requête aboutit");
        assert_eq!(
            resp.status(),
            StatusCode::NO_CONTENT,
            "un second DELETE reste 204 (idempotent)"
        );
    }
}
