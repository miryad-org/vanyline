//! Sources de veille d'un projet et abonnement de l'Owner (`./sources.sdd`) — contrat :
//! `./sources.sdd` (`dsd/app/feeds.md#FR-1` à `FR-4`, `P-3`, `DEC-1`, `DEC-2`).
//!
//! Fonctions de service SANS extracteur axum (sujet en paramètre), appelées par les routes
//! (`../api/feeds.sdd`, lot 20) ET par le module d'hôte (`../sessions/feeds_module.sdd`,
//! lot 21) : aucune seconde logique d'autorisation. L'abonnement de l'Owner passe par la
//! seam [`Abonnement`] (implémentation de production [`AbonnementCrate`] sur le
//! `FeedsService` de l'état, faux sans réseau dans les tests — patron du trait
//! `IdentityCluster` de `../identity.sdd`). Le réconciliateur ([`reconcilier`] +
//! [`spawn_reconcileur`]) corrige la dérive entre la table et les abonnements.
//!
//! `Tasks [?]` de `./sources.sdd` — origine d'un abonnement : la table de la crate
//! (`miryad_feeds_subscriptions`, quatre colonnes : `id`, `user_id`, `feed_id`,
//! `created_at`) ne porte AUCUN champ d'origine ni de métadonnée (constat miryad-core
//! 0.6.0, `feeds/entity.rs`) : le réconciliateur ne supprime JAMAIS (réabonne seulement)
//! et un abonnement orphelin est toléré.

// Aucun consommateur de production des fonctions de service avant les lots 20
// (`../api/feeds.sdd`) et 21 (`../sessions/feeds_module.sdd`) — exemption `dead_code` du
// fichier entier, justification d'une ligne citant la spec (`./sources.sdd`, harnais
// `tooling.sdd`).
#![allow(dead_code)]

use crate::error::AppError;
use miryad_core::feeds::FeedsError;
use miryad_core::feeds::FeedsFailure;
use miryad_core::feeds::FeedsService;
use sea_orm::ActiveModelTrait;
use sea_orm::ColumnTrait;
use sea_orm::EntityTrait;
use sea_orm::PaginatorTrait;
use sea_orm::QueryFilter;
use sea_orm::QueryOrder;

/// Seam d'abonnement de l'Owner (`./sources.sdd`, seam injectable pour l'abonnement) :
/// l'implémentation de production [`AbonnementCrate`] appelle `subscribe` / `unsubscribe`
/// de la crate ; les tests injectent un faux sans réseau (patron `IdentityCluster` de
/// `../identity.sdd` — trait généré, faux en mémoire dans les tests).
pub trait Abonnement: Send + Sync {
    /// Abonne `user_id` au flux `url`, rend l'identifiant du flux (récupéré si le flux
    /// existe déjà — la crate dédoublonne par URL normalisée, garde réseau et plafond
    /// appliqués par la crate).
    ///
    /// # Errors
    ///
    /// Refus de la crate ([`FeedsFailure`]) : cause lisible fixe (code `MRD-FEEDS-*` +
    /// message), jamais l'URL complète.
    async fn souscrire(&self, user_id: i32, url: &str) -> Result<i32, FeedsFailure>;

    /// Désabonne `user_id` du flux `feed_id` (la crate retire le flux quand plus aucun
    /// abonné ne reste).
    ///
    /// # Errors
    ///
    /// [`miryad_core::feeds::FeedsError::NotFound`] si le flux ou l'abonnement est absent,
    /// sans distinction ; toute panne de base par [`FeedsFailure::Db`].
    async fn desabonner(&self, user_id: i32, feed_id: i32) -> Result<(), FeedsFailure>;
}

/// Implémentation de production de [`Abonnement`] : `subscribe` / `unsubscribe` de la
/// crate (`Depends on` de `./sources.sdd`) sur le [`FeedsService`] porté par l'état
/// (`feeds/mod.sdd`).
#[derive(Clone)]
pub struct AbonnementCrate {
    service: FeedsService,
}

impl AbonnementCrate {
    /// Construit la seam de production depuis l'état.
    ///
    /// # Errors
    ///
    /// [`AppError`] portant `VNL-APP-FDS-014` — flux indisponible : la crate n'est pas
    /// montée (moteur de workflow absent au démarrage, `feeds/mod.sdd`,
    /// `VNL-APP-FDS-002`).
    pub fn nouveau(state: &crate::AppState) -> Result<Self, AppError> {
        let Some(service) = state.feeds.clone() else {
            return Err(flux_indisponible());
        };
        Ok(Self { service })
    }
}

impl Abonnement for AbonnementCrate {
    async fn souscrire(&self, user_id: i32, url: &str) -> Result<i32, FeedsFailure> {
        let (vue, _cree) = miryad_core::feeds::subscribe(&self.service, user_id, url).await?;
        Ok(vue.feed_id)
    }

    async fn desabonner(&self, user_id: i32, feed_id: i32) -> Result<(), FeedsFailure> {
        miryad_core::feeds::unsubscribe(&self.service, user_id, feed_id).await
    }
}

/// Marqueur « projet introuvable ou d'un autre Owner (indistinct) » (`./sources.sdd`
/// `Raises`, `VNL-APP-FDS-011`).
const CODE_PROJET_INTROUVABLE: &str = "VNL-APP-FDS-011";
/// Marqueur « abonnement refusé par la crate » (`./sources.sdd` `Raises`,
/// `VNL-APP-FDS-012`) : la cause lisible de la crate suit le code, jamais l'URL complète.
const CODE_ABONNEMENT_REFUSE: &str = "VNL-APP-FDS-012";
/// Marqueur « source déjà déclarée pour ce projet » (`./sources.sdd` `Raises`,
/// `VNL-APP-FDS-013`).
const CODE_SOURCE_DEJA_DECLAREE: &str = "VNL-APP-FDS-013";
/// Marqueur « flux indisponible (crate non montée) » (`./sources.sdd` `Raises`,
/// `VNL-APP-FDS-014`).
const CODE_FLUX_INDISPONIBLE: &str = "VNL-APP-FDS-014";

/// « Projet introuvable ou d'un autre Owner » — message fixe, aucune distinction
/// (`Must` de `./sources.sdd`), aucune valeur de l'appelant.
fn projet_introuvable() -> AppError {
    AppError::InternalError(format!("{CODE_PROJET_INTROUVABLE}: project not found"))
}

/// « Introuvable dans ce projet » (source ou entrée hors du projet visé) — même marqueur
/// `VNL-APP-FDS-011`, indistinct par construction (`Must` de `./sources.sdd`).
fn ressource_introuvable() -> AppError {
    AppError::InternalError(format!(
        "{CODE_PROJET_INTROUVABLE}: not found in this project"
    ))
}

/// « Source déjà déclarée pour ce projet » — message fixe, jamais l'URL (elle peut porter
/// une requête, `Must` de `./sources.sdd`).
fn source_deja_declaree() -> AppError {
    AppError::InternalError(format!(
        "{CODE_SOURCE_DEJA_DECLAREE}: source already declared for this project"
    ))
}

/// « Flux indisponible (crate non montée) » — message fixe.
fn flux_indisponible() -> AppError {
    AppError::InternalError(format!("{CODE_FLUX_INDISPONIBLE}: feeds unavailable"))
}

/// Traduit un refus d'abonnement en [`AppError`] : la cause lisible de la crate (code
/// `MRD-FEEDS-*` + message fixe, jamais l'URL) suit `VNL-APP-FDS-012` ; une panne de base
/// traverse nu par le `From<DbErr>` de `../error.rs` (`VNL-DB-006`).
fn abonnement_refuse(echec: FeedsFailure) -> AppError {
    match echec {
        FeedsFailure::Invalid(erreur) => {
            AppError::InternalError(format!("{CODE_ABONNEMENT_REFUSE}: {erreur}"))
        }
        FeedsFailure::Db(erreur) => AppError::from(erreur),
    }
}

/// Traduit un refus de lecture d'entrée : `NotFound` devient un « introuvable »
/// `VNL-APP-FDS-011` (l'appartenance au projet est déjà vérifiée en amont — le `NotFound`
/// ne survient que sur une course), une panne de base traverse nu (`VNL-DB-006`).
fn erreur_entree(echec: FeedsFailure) -> AppError {
    match echec {
        FeedsFailure::Invalid(_) => ressource_introuvable(),
        FeedsFailure::Db(erreur) => AppError::from(erreur),
    }
}

/// Nouvelle source à déclarer (`./sources.sdd` `Exposes`) : URL, libellé court et type
/// libre — validée par `./entity.sdd` AVANT toute écriture (`VNL-APP-FDS-010`).
#[derive(Clone, Debug, PartialEq)]
pub struct NouvelleSource {
    /// URL du flux — 1 à 2048 octets, schéma `http`/`https`, sans identifiants.
    pub url: String,
    /// Libellé court — 1 à 80 caractères.
    pub label: String,
    /// Type libre — `issues`, `releases` ou `autre`.
    pub kind: String,
}

/// Une source d'un projet telle que rendue (`./sources.sdd` `Exposes`) : la ligne de
/// déclaration, SANS le `feed_id` de la crate (`Must not` de `../api/feeds.sdd` : ni
/// `feed_id`, ni identifiant d'abonnement, ni identifiant d'utilisateur de la crate).
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Source {
    /// Identifiant de la déclaration (`vanyline_project_feeds.id`).
    pub id: i32,
    /// URL du flux.
    pub url: String,
    /// Libellé court.
    pub label: String,
    /// Type libre (`issues`, `releases`, `autre`).
    pub kind: String,
    /// Horodatage de création.
    pub created_at: chrono::DateTime<chrono::Utc>,
}

/// Une entrée d'une source du projet telle que rendue (`./sources.sdd` `Exposes`,
/// `../api/feeds.sdd`) : le titre et le résumé sont rendus TELS QUELS (texte — la route
/// n'assainit rien, `Must` de `../api/feeds.sdd` ; le front les affiche en texte, `FR-5`).
/// Le `content` est le HTML déjà assaini à l'ingestion par miryad-core, borné à 64 Kio sur
/// une frontière de caractère (`../api/feeds.sdd` Scenario « le contenu d'une entrée est
/// rendu » — la règle « le contenu brut n'est jamais porté » est levée par sa tâche 0.2.0).
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Entree {
    /// Identifiant de l'entrée dans la crate.
    pub id: i64,
    /// Identifiant de la déclaration de la source dont l'entrée est issue.
    pub source_id: i32,
    /// Libellé de cette source.
    pub source_label: String,
    /// Titre tel quel.
    pub title: Option<String>,
    /// Lien canonique tel quel.
    pub link: Option<String>,
    /// Publication déclarée par le flux.
    pub published_at: Option<chrono::DateTime<chrono::Utc>>,
    /// Résumé tel quel (HTML assaini par la crate, affiché en texte par le front).
    pub summary: Option<String>,
    /// Contenu HTML assaini à l'ingestion par miryad-core, `None` s'il n'y en a pas ;
    /// borné à 64 Kio, coupé sur une frontière de caractère (`../api/feeds.sdd`).
    pub content: Option<String>,
    /// État lu de l'appelant.
    pub read: bool,
}

/// Borne haute de `lister_entrees` (`Exposes` : `limite` bornée à 100).
const LIMITE_ENTREES_MAX: u64 = 100;

/// Borne du `content` rendu (`../api/feeds.sdd` Scenario : 64 Kio).
const CONTENU_MAX_OCTETS: usize = 64 * 1024;

/// Borne le contenu rendu à [`CONTENU_MAX_OCTETS`] octets en reculant à la frontière de
/// caractère (`../api/feeds.sdd` Scenario « coupé sur une frontière de caractère ») ;
/// `None` traverse et un contenu dans la bornne est rendu TEL QUEL — la route n'assainit
/// rien (`Must` de `../api/feeds.sdd`), l'assainissement vient de l'ingestion miryad-core.
fn borner_contenu(contenu: Option<String>) -> Option<String> {
    let contenu = contenu?;
    if contenu.len() <= CONTENU_MAX_OCTETS {
        return Some(contenu);
    }
    let mut borne = CONTENU_MAX_OCTETS;
    while !contenu.is_char_boundary(borne) {
        borne = borne.saturating_sub(1);
    }
    Some(contenu[..borne].to_string())
}

/// Résout l'appelant (`subject`) et vérifie que le projet `project` est bien sien :
/// l'utilisateur est résolu par miryad-core, le projet cherché dans `vanyline_projects`
/// pour CE Owner. Un projet introuvable OU d'un autre Owner rend la même erreur
/// `VNL-APP-FDS-011`, sans distinction (`Must` de `./sources.sdd`,
/// `../api/projects.sdd` — résolution de l'Owner).
async fn resoudre_projet(
    state: &crate::AppState,
    subject: &str,
    project: &str,
) -> Result<i32, AppError> {
    let db = &state.auth.db;
    let utilisateur = miryad_core::users::resolve_user(db, subject, None)
        .await
        .map_err(AppError::from)?;
    let existe = crate::db::entities::projects::Entity::find()
        .filter(crate::db::entities::projects::Column::OwnerId.eq(utilisateur.id))
        .filter(crate::db::entities::projects::Column::Name.eq(project))
        .one(db)
        .await
        .map_err(AppError::from)?;
    if existe.is_none() {
        return Err(projet_introuvable());
    }
    Ok(utilisateur.id)
}

/// Les sources du projet `project` de l'appelant, par date de création
/// (`./sources.sdd` `Exposes`).
///
/// # Errors
///
/// `VNL-APP-FDS-011` projet introuvable ou d'un autre Owner ; toute panne de base
/// (`VNL-DB-006`).
pub async fn lister_sources(
    state: &crate::AppState,
    subject: &str,
    project: &str,
) -> Result<Vec<Source>, AppError> {
    let owner_id = resoudre_projet(state, subject, project).await?;
    let db = &state.auth.db;
    let lignes = crate::feeds::entity::Entity::find()
        .filter(crate::feeds::entity::Column::OwnerId.eq(owner_id))
        .filter(crate::feeds::entity::Column::ProjectName.eq(project))
        .order_by_asc(crate::feeds::entity::Column::CreatedAt)
        .all(db)
        .await
        .map_err(AppError::from)?;
    Ok(lignes.iter().map(source_de).collect())
}

/// La [`Source`] rendue depuis la ligne de déclaration (le `feed_id` ne voyage pas).
fn source_de(ligne: &crate::feeds::entity::Model) -> Source {
    Source {
        id: ligne.id,
        url: ligne.url.clone(),
        label: ligne.label.clone(),
        kind: ligne.kind.clone(),
        created_at: ligne.created_at,
    }
}

/// Ajoute une source au projet `project` de l'appelant (`./sources.sdd` `Exposes`) :
/// valide (`./entity.sdd`), vérifie que le projet est à l'Owner, appelle la seam
/// [`Abonnement::souscrire`] (garde réseau et plafond par la crate), puis écrit la ligne
/// avec le `feed_id` rendu — ABONNEMENT D'ABORD, LIGNE ENSUITE : en cas d'échec rien
/// n'est écrit et la cause lisible remonte.
///
/// # Errors
///
/// `VNL-APP-FDS-010` valeur hors bornes ; `VNL-APP-FDS-011` projet introuvable ou d'un
/// autre Owner ; `VNL-APP-FDS-012` abonnement refusé par la crate (cause lisible suit le
/// code, jamais l'URL complète) ; `VNL-APP-FDS-013` source déjà déclarée pour ce projet ;
/// `VNL-APP-FDS-014` flux indisponible (crate non montée).
pub async fn ajouter_source<A: Abonnement + ?Sized>(
    state: &crate::AppState,
    subject: &str,
    project: &str,
    nouvelle: &NouvelleSource,
    abonnement: &A,
) -> Result<Source, AppError> {
    let owner_id = resoudre_projet(state, subject, project).await?;
    // Validation AVANT toute écriture (`./entity.sdd`, `VNL-APP-FDS-010`).
    crate::feeds::entity::valider(&nouvelle.url, &nouvelle.label, &nouvelle.kind)?;
    let db = &state.auth.db;
    // Source déjà déclarée pour ce projet (`VNL-APP-FDS-013`) — vérifiée AVANT
    // l'abonnement : une source déjà présente ne doit pas laisser d'abonnement orphelin.
    let deja = crate::feeds::entity::Entity::find()
        .filter(crate::feeds::entity::Column::OwnerId.eq(owner_id))
        .filter(crate::feeds::entity::Column::ProjectName.eq(project))
        .filter(crate::feeds::entity::Column::Url.eq(&nouvelle.url))
        .one(db)
        .await
        .map_err(AppError::from)?;
    if deja.is_some() {
        return Err(source_deja_declaree());
    }
    // Abonnement d'abord, ligne ensuite (`Exposes`) : sur refus de la crate, aucune ligne
    // n'est écrite. Une course entre deux ajouts concurrents peut laisser un abonnement
    // orphelin après un refus d'insertion `UNIQUE` — toléré (`Tasks [?]` : la crate ne
    // porte pas d'origine d'abonnement, le réconciliateur ne supprime jamais).
    let feed_id = abonnement
        .souscrire(owner_id, &nouvelle.url)
        .await
        .map_err(abonnement_refuse)?;
    let insere = crate::feeds::entity::ActiveModel {
        id: sea_orm::ActiveValue::NotSet,
        owner_id: sea_orm::ActiveValue::Set(owner_id),
        project_name: sea_orm::ActiveValue::Set(project.to_string()),
        url: sea_orm::ActiveValue::Set(nouvelle.url.clone()),
        label: sea_orm::ActiveValue::Set(nouvelle.label.clone()),
        kind: sea_orm::ActiveValue::Set(nouvelle.kind.clone()),
        feed_id: sea_orm::ActiveValue::Set(feed_id),
        created_at: sea_orm::ActiveValue::NotSet,
    }
    .insert(db)
    .await;
    match insere {
        Ok(modele) => Ok(source_de(&modele)),
        Err(erreur) if erreur.to_string().contains("UNIQUE") => Err(source_deja_declaree()),
        Err(erreur) => Err(AppError::from(erreur)),
    }
}

/// Retire une source du projet `project` de l'appelant (`./sources.sdd` `Exposes`) :
/// supprime la ligne PUIS désabonne l'Owner SI aucune autre ligne de l'Owner ne référence
/// ce `feed_id` (`Must`, `dsd/app/feeds.md#FR-4`, `AC-4` : un flux partagé par deux
/// projets reste abonné tant que l'un le déclare).
///
/// # Errors
///
/// `VNL-APP-FDS-011` projet introuvable ou d'un autre Owner, OU source hors du projet
/// (indistinct) ; `VNL-APP-FDS-012` désabonnement refusé par la crate ; pannes de base.
pub async fn retirer_source<A: Abonnement + ?Sized>(
    state: &crate::AppState,
    subject: &str,
    project: &str,
    id: i32,
    abonnement: &A,
) -> Result<(), AppError> {
    let owner_id = resoudre_projet(state, subject, project).await?;
    retirer_ligne(state, owner_id, project, id, abonnement).await
}

/// Retire les sources du projet `project` de l'Owner `owner_id` (`./sources.sdd`
/// `Exposes`) : appelée à la suppression du projet (`../api/projects.sdd`), même règle de
/// désabonnement — ligne supprimée puis désabonnement des flux que plus aucune autre
/// ligne de l'Owner ne référence (`dsd/app/feeds.md#FR-4`).
///
/// # Errors
///
/// `VNL-APP-FDS-012` désabonnement refusé par la crate ; pannes de base.
pub async fn retirer_sources_du_projet<A: Abonnement + ?Sized>(
    state: &crate::AppState,
    owner_id: i32,
    project: &str,
    abonnement: &A,
) -> Result<(), AppError> {
    let db = &state.auth.db;
    let lignes = crate::feeds::entity::Entity::find()
        .filter(crate::feeds::entity::Column::OwnerId.eq(owner_id))
        .filter(crate::feeds::entity::Column::ProjectName.eq(project))
        .all(db)
        .await
        .map_err(AppError::from)?;
    if lignes.is_empty() {
        return Ok(());
    }
    let feed_ids: Vec<i32> = lignes.iter().map(|ligne| ligne.feed_id).collect();
    // Lignes d'abord, désabonnements ensuite (même ordre que `retirer_source`).
    crate::feeds::entity::Entity::delete_many()
        .filter(crate::feeds::entity::Column::OwnerId.eq(owner_id))
        .filter(crate::feeds::entity::Column::ProjectName.eq(project))
        .exec(db)
        .await
        .map_err(AppError::from)?;
    for feed_id in feed_ids {
        desabonner_si_orphelin(db, owner_id, feed_id, abonnement).await?;
    }
    Ok(())
}

/// Retire la ligne de déclaration puis désabonne si plus aucune autre ligne de l'Owner ne
/// référence le flux (`retirer_source` et `retirer_sources_du_projet` partagent cette
/// règle).
async fn retirer_ligne<A: Abonnement + ?Sized>(
    state: &crate::AppState,
    owner_id: i32,
    project: &str,
    id: i32,
    abonnement: &A,
) -> Result<(), AppError> {
    let db = &state.auth.db;
    let ligne = crate::feeds::entity::Entity::find()
        .filter(crate::feeds::entity::Column::Id.eq(id))
        .filter(crate::feeds::entity::Column::OwnerId.eq(owner_id))
        .filter(crate::feeds::entity::Column::ProjectName.eq(project))
        .one(db)
        .await
        .map_err(AppError::from)?;
    let Some(ligne) = ligne else {
        // Source hors du projet visé (ou d'un autre Owner) : indistinct
        // (`VNL-APP-FDS-011`, `Must`).
        return Err(ressource_introuvable());
    };
    crate::feeds::entity::Entity::delete_by_id(ligne.id)
        .exec(db)
        .await
        .map_err(AppError::from)?;
    desabonner_si_orphelin(db, owner_id, ligne.feed_id, abonnement).await
}

/// Désabonne l'Owner `owner_id` du flux `feed_id` SI aucune autre ligne de cet Owner ne le
/// référence (`Must` de `./sources.sdd`, `dsd/app/feeds.md#FR-4`). Un abonnement déjà
/// disparu (dérive) est l'état final voulu : journalisé, jamais une erreur.
async fn desabonner_si_orphelin<A: Abonnement + ?Sized>(
    db: &sea_orm::DatabaseConnection,
    owner_id: i32,
    feed_id: i32,
    abonnement: &A,
) -> Result<(), AppError> {
    let restantes = crate::feeds::entity::Entity::find()
        .filter(crate::feeds::entity::Column::OwnerId.eq(owner_id))
        .filter(crate::feeds::entity::Column::FeedId.eq(feed_id))
        .count(db)
        .await
        .map_err(AppError::from)?;
    if restantes > 0 {
        // Flux partagé par un autre projet (ou une autre source) de l'Owner : il reste
        // abonné tant qu'une ligne le déclare (`dsd/app/feeds.md#FR-4`, `AC-4`).
        return Ok(());
    }
    match abonnement.desabonner(owner_id, feed_id).await {
        // Abonnement déjà disparu (dérive) : l'état final voulu est atteint.
        Err(FeedsFailure::Invalid(FeedsError::NotFound)) => {
            tracing::debug!("feeds sources: désabonnement déjà effectif");
            Ok(())
        }
        Err(autre) => Err(abonnement_refuse(autre)),
        Ok(()) => Ok(()),
    }
}

/// Les entrées des flux des sources DU PROJET `project` seulement (`./sources.sdd`
/// `Exposes`) : de la plus récente à la plus ancienne, avec l'état lu de l'appelant,
/// `limite` bornée à [`LIMITE_ENTREES_MAX`]. Le `content` de chaque entrée RETENUE (après
/// tri et limite) est lu par `get_entry` de la crate ; une entrée purgée entre la liste et
/// sa lecture est rendue sans `content` — la liste n'échoue pas (Scenario « le contenu des
/// entrées listées »).
///
/// # Errors
///
/// `VNL-APP-FDS-011` projet introuvable ou d'un autre Owner ; `VNL-APP-FDS-014` flux
/// indisponible (crate non montée) ; pannes de base.
pub async fn lister_entrees(
    state: &crate::AppState,
    subject: &str,
    project: &str,
    non_lues_seulement: bool,
    limite: u64,
) -> Result<Vec<Entree>, AppError> {
    let owner_id = resoudre_projet(state, subject, project).await?;
    let Some(service) = state.feeds.clone() else {
        return Err(flux_indisponible());
    };
    let db = &state.auth.db;
    let sources = crate::feeds::entity::Entity::find()
        .filter(crate::feeds::entity::Column::OwnerId.eq(owner_id))
        .filter(crate::feeds::entity::Column::ProjectName.eq(project))
        .all(db)
        .await
        .map_err(AppError::from)?;
    if sources.is_empty() || limite == 0 {
        return Ok(Vec::new());
    }
    let limite = limite.min(LIMITE_ENTREES_MAX);
    let mut candidates: Vec<(chrono::DateTime<chrono::Utc>, Entree)> = Vec::new();
    for source in &sources {
        // Filtré par `feed_id` de la source (`dsd/app/feeds.md` OI-1 : la crate filtre —
        // aucune entrée d'un flux hors du projet n'est chargée, `Must not`).
        let page = miryad_core::feeds::list_entries(
            &service,
            owner_id,
            &miryad_core::feeds::EntryFilter {
                feed_id: Some(source.feed_id),
                unread_only: non_lues_seulement,
                liked_only: false,
            },
            miryad_core::query::Pagination {
                page: 1,
                per_page: limite,
            },
        )
        .await
        .map_err(erreur_entree)?;
        for item in page.items {
            let cle = item
                .published_at
                .or(item.updated_at)
                .unwrap_or(item.fetched_at);
            candidates.push((
                cle,
                Entree {
                    id: item.id,
                    source_id: source.id,
                    source_label: source.label.clone(),
                    title: item.title,
                    link: item.link,
                    published_at: item.published_at,
                    summary: item.summary,
                    // Le contenu se lit APRÈS tri et limite (Scenario « le contenu des
                    // entrées listées ») : absent tant que la lecture n'a pas eu lieu.
                    content: None,
                    read: item.read_at.is_some(),
                },
            ));
        }
    }
    // De la plus récente à la plus ancienne (`Exposes`), bornée à `limite`.
    candidates.sort_by_key(|(cle, _)| std::cmp::Reverse(*cle));
    candidates.truncate(limite_to_usize(limite));
    // Seules les entrées retenues sont lues (Scenario « le contenu des entrées listées ») :
    // le contenu ne voyage pas dans la liste de la crate (`Must not` de miryad-core : jamais
    // de contenu dans une liste) : il se lit entrée par entrée par la fonction publique
    // `get_entry` (règle d'accès de la crate réappliquée), borné à 64 Kio sur une frontière
    // de caractère (`../api/feeds.sdd` Scenario « le contenu d'une entrée est rendu »). Une
    // entrée purgée entre la liste et sa lecture est rendue SANS `content` — la liste
    // n'échoue pas (Scenario) ; aucune panne de base n'est avalée.
    for (_, entree) in &mut candidates {
        let contenu = match miryad_core::feeds::get_entry(&service, owner_id, entree.id).await {
            Ok(detail) => detail.content,
            Err(FeedsFailure::Invalid(FeedsError::NotFound)) => {
                // Ni contenu ni URL dans le journal (`Must` de `./sources.sdd`) : seul
                // l'identifiant interne de l'entrée, aucun contenu.
                tracing::debug!(
                    entree_id = entree.id,
                    "feeds sources: entrée purgée entre la liste et sa lecture"
                );
                None
            }
            Err(autre) => return Err(erreur_entree(autre)),
        };
        entree.content = borner_contenu(contenu);
    }
    Ok(candidates.into_iter().map(|(_, entree)| entree).collect())
}

/// Conversion bornée d'une limite en `usize` (aucun débordement : la limite est ≤ 100).
fn limite_to_usize(limite: u64) -> usize {
    usize::try_from(limite).unwrap_or(usize::MAX)
}

/// L'état lu de l'appelant sur une entrée d'une source du projet `project`
/// (`./sources.sdd` `Exposes`) : une entrée d'un autre projet ou d'un flux hors des
/// sources du projet est introuvable (`VNL-APP-FDS-011`, `Must` — `Must not` de la spec :
/// jamais lire une entrée d'un flux non rattaché au projet).
///
/// # Errors
///
/// `VNL-APP-FDS-011` projet introuvable ou d'un autre Owner, OU entrée hors du projet
/// (indistinct) ; `VNL-APP-FDS-014` flux indisponible (crate non montée) ; pannes de base.
pub async fn definir_etat_entree(
    state: &crate::AppState,
    subject: &str,
    project: &str,
    entree: i64,
    lu: bool,
) -> Result<(), AppError> {
    let owner_id = resoudre_projet(state, subject, project).await?;
    let Some(service) = state.feeds.clone() else {
        return Err(flux_indisponible());
    };
    let db = &state.auth.db;
    let feed_ids: Vec<i32> = crate::feeds::entity::Entity::find()
        .filter(crate::feeds::entity::Column::OwnerId.eq(owner_id))
        .filter(crate::feeds::entity::Column::ProjectName.eq(project))
        .all(db)
        .await
        .map_err(AppError::from)?
        .iter()
        .map(|ligne| ligne.feed_id)
        .collect();
    // La crate vérifie l'abonnement, pas l'appartenance au projet : le contrôle du
    // rattachement est fait ici AVANT toute écriture (`Must`).
    let detail = miryad_core::feeds::get_entry(&service, owner_id, entree)
        .await
        .map_err(erreur_entree)?;
    if !feed_ids.contains(&detail.entry.feed_id) {
        return Err(ressource_introuvable());
    }
    miryad_core::feeds::set_entry_state(
        &service,
        owner_id,
        entree,
        miryad_core::feeds::EntryStateChange {
            read: Some(lu),
            liked: None,
        },
    )
    .await
    .map_err(erreur_entree)?;
    Ok(())
}

/// Corrige la dérive entre la table et les abonnements (`./sources.sdd` `Exposes`) : pour
/// chaque source sans abonnement (panne entre les deux écritures), réabonne l'Owner. Si la
/// crate recrée un flux (suppression du dernier abonné), la ligne porte le nouveau
/// `feed_id` — sinon le passage suivant réabonnerait à l'infini.
///
/// NE SUPPRIME JAMAIS (`Must`, `Tasks [?]`) : la table d'abonnement de la crate
/// (`miryad_feeds_subscriptions`) ne porte aucun champ d'origine — un abonnement posé
/// directement par l'utilisateur (route de la crate) est indistinguable d'un abonnement
/// émis par l'app ; il lui est étranger et un abonnement orphelin est toléré.
///
/// # Errors
///
/// Le premier refus rencontrée abandonne le passage (journalisé et réessayé par
/// [`spawn_reconcileur`]) : `VNL-APP-FDS-012` abonnement refusé par la crate ; pannes de
/// base.
pub async fn reconcilier<A: Abonnement + ?Sized>(
    state: &crate::AppState,
    abonnement: &A,
) -> Result<(), AppError> {
    let db = &state.auth.db;
    let lignes = crate::feeds::entity::Entity::find()
        .all(db)
        .await
        .map_err(AppError::from)?;
    for ligne in lignes {
        let abonnene = miryad_core::feeds::entity::subscription::Entity::find()
            .filter(miryad_core::feeds::entity::subscription::Column::UserId.eq(ligne.owner_id))
            .filter(miryad_core::feeds::entity::subscription::Column::FeedId.eq(ligne.feed_id))
            .one(db)
            .await
            .map_err(AppError::from)?;
        if abonnene.is_some() {
            continue;
        }
        // Réabonnements : la crate recrée un flux disparu sous un nouvel identifiant —
        // la ligne doit le porter, sinon le passage suivant réabonnerait à l'infini.
        let feed_id = abonnement
            .souscrire(ligne.owner_id, &ligne.url)
            .await
            .map_err(abonnement_refuse)?;
        if feed_id != ligne.feed_id {
            crate::feeds::entity::Entity::update_many()
                .col_expr(
                    crate::feeds::entity::Column::FeedId,
                    sea_orm::sea_query::Expr::value(feed_id),
                )
                .filter(crate::feeds::entity::Column::Id.eq(ligne.id))
                .exec(db)
                .await
                .map_err(AppError::from)?;
        }
    }
    Ok(())
}

/// Intervalle entre deux passages de réconciliation (`./sources.sdd` `Exposes` : tâche de
/// fond, toutes les 10 minutes).
pub const RECONCILIATION_SECS: u64 = 600;

/// Lance le réconciliateur (`./sources.sdd` `Exposes`, `Tasks`) : passage immédiat au
/// démarrage puis toutes les [`RECONCILIATION_SECS`] secondes — même patron que
/// `../identity.sdd` (`spawn_identity_reconciler`). Service de flux absent (moteur non
/// configuré) : les passages sont écartés. Un passage en erreur est journalisé et
/// réessayé au tour suivant ; la tâche vit avec le processus.
pub fn spawn_reconcileur(state: &crate::AppState) -> tokio::task::JoinHandle<()> {
    let state = state.clone();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(RECONCILIATION_SECS));
        // Le premier tick d'un `tokio::time::interval` est immédiat : le premier passage
        // démarre sans attendre (même commentaire que `../identity.rs`).
        loop {
            ticker.tick().await;
            let Ok(abonnement) = AbonnementCrate::nouveau(&state) else {
                tracing::debug!(
                    "feeds sources: réconciliation écartée — service de flux absent \
                     (moteur de workflow non configuré)"
                );
                continue;
            };
            if let Err(erreur) = reconcilier(&state, &abonnement).await {
                tracing::warn!(
                    error = %erreur,
                    "feeds sources: passage de réconciliation en erreur, \
                     nouvelle tentative au prochain tour"
                );
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::sync::PoisonError;

    use super::Abonnement;
    use super::NouvelleSource;
    use super::ajouter_source;
    use super::definir_etat_entree;
    use super::lister_entrees;
    use super::lister_sources;
    use super::reconcilier;
    use super::retirer_source;
    use crate::db::test_support::real_db;
    use miryad_core::feeds::FeedsError;
    use miryad_core::feeds::FeedsFailure;
    use miryad_core::feeds::FeedsLimits;
    use miryad_core::feeds::FeedsNetPolicy;
    use miryad_core::feeds::FeedsService;
    use sea_orm::ActiveValue::NotSet;
    use sea_orm::ActiveValue::Set;
    use sea_orm::ColumnTrait;
    use sea_orm::ConnectionTrait;
    use sea_orm::EntityTrait;
    use sea_orm::ExprTrait;
    use sea_orm::QueryFilter;
    use sea_orm::Statement;

    /// Marqueur « projet introuvable ou d'un autre Owner » (`./sources.sdd` `Raises`).
    const MARQUEUR_011: &str = "VNL-APP-FDS-011";
    /// Marqueur « abonnement refusé par la crate » (`./sources.sdd` `Raises`).
    const MARQUEUR_012: &str = "VNL-APP-FDS-012";

    /// Nombre de lignes d'une table (`COUNT(*)`, requête brute).
    async fn compte(db: &sea_orm::DatabaseConnection, table: &str) -> i64 {
        let stmt = Statement::from_sql_and_values(
            db.get_database_backend(),
            format!("SELECT COUNT(*) FROM {table}"),
            [],
        );
        db.query_one_raw(stmt)
            .await
            .expect("la requête de compte s'exécute")
            .expect("le compte répond une ligne")
            .try_get_by_index::<i64>(0)
            .expect("le compte se décode")
    }

    /// Crée (ou retrouve) l'utilisateur `sujet` et rend son identifiant.
    async fn utilisateur(db: &sea_orm::DatabaseConnection, sujet: &str) -> i32 {
        miryad_core::users::resolve_user(db, sujet, None)
            .await
            .expect("le compte se résout")
            .id
    }

    /// Pose la ligne de projet `vanyline_projects` (owner `owner`, nom `name`).
    async fn projet(db: &sea_orm::DatabaseConnection, owner: i32, name: &str) {
        crate::db::entities::projects::Entity::insert(crate::db::entities::projects::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            name: Set(name.to_string()),
            missing_since: NotSet,
            created_at: NotSet,
        })
        .exec(db)
        .await
        .expect("le projet se pose");
    }

    /// La ligne de déclaration de (`owner`, `projet`).
    async fn ligne_source(
        db: &sea_orm::DatabaseConnection,
        owner: i32,
        projet: &str,
    ) -> crate::feeds::entity::Model {
        crate::feeds::entity::Entity::find()
            .filter(crate::feeds::entity::Column::OwnerId.eq(owner))
            .filter(crate::feeds::entity::Column::ProjectName.eq(projet))
            .one(db)
            .await
            .expect("la lecture réussit")
            .expect("la ligne de déclaration existe")
    }

    /// `AppState` de test sur la base fournie, avec ou sans service de flux (même forme que
    /// `feeds::tests::etat` — les helpers privés des modules frères ne sont pas accessibles
    /// d'ici).
    fn etat(db: sea_orm::DatabaseConnection, feeds: Option<FeedsService>) -> crate::AppState {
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
            k8s: Arc::new(tokio::sync::Mutex::new(None)),
            auth: crate::auth::test_support::test_auth_state_with_db(db),
            shared_sandbox_state: crate::ws::sandbox_state::SharedState::new(),
            workflow: None,
            widgets: crate::widgets::runtime::WidgetRuntime::pour_tests(),
            feeds,
        }
    }

    /// [`FeedsService`] de test sur la base fournie (politique et bornes par défaut de la
    /// crate ; aucune requête à la construction, aucune variable `MIRYAD_FEEDS_*` posée).
    fn service_de(db: &sea_orm::DatabaseConnection) -> FeedsService {
        FeedsService::new(
            db.clone(),
            FeedsNetPolicy::default(),
            FeedsLimits::default(),
        )
        .expect("le service se construit sur les bornes par défaut")
    }

    /// Faux [`Abonnement`] SANS réseau : écrit les vraies lignes de la crate (flux +
    /// abonnement) dans la base du test, dédoublonne par URL comme la crate (même URL →
    /// même `feed_id`). Les Scenarios qui exigent `list_subscriptions` de la crate
    /// lecture : le faux pose des lignes réelles.
    struct FauxAbonnement {
        db: sea_orm::DatabaseConnection,
        flux: Mutex<HashMap<String, i32>>,
    }

    impl FauxAbonnement {
        fn nouveau(db: sea_orm::DatabaseConnection) -> Self {
            Self {
                db,
                flux: Mutex::new(HashMap::new()),
            }
        }
    }

    impl Abonnement for FauxAbonnement {
        async fn souscrire(&self, user_id: i32, url: &str) -> Result<i32, FeedsFailure> {
            // La garde du `Mutex` est relâchée avant tout await
            // (`clippy::await_holding_lock`) : la map est lue dans une expression
            // temporaire (la garde meurt au `;` du bloc) puis reverrouillée pour
            // l'écriture. Tests mono-thread : le dédoublement par URL tient.
            let connu = {
                let flux = self.flux.lock().unwrap_or_else(PoisonError::into_inner);
                flux.get(url).copied()
            };
            let feed_id = if let Some(existant) = connu {
                existant
            } else {
                let maintenant = chrono::Utc::now();
                let insere = miryad_core::feeds::entity::feed::Entity::insert(
                    miryad_core::feeds::entity::feed::ActiveModel {
                        id: NotSet,
                        url_hash: Set(url.to_string()),
                        url: Set(url.to_string()),
                        title: Set(None),
                        etag: Set(None),
                        last_modified: Set(None),
                        last_fetched_at: Set(None),
                        last_success_at: Set(None),
                        next_fetch_at: Set(maintenant),
                        created_at: Set(maintenant),
                        failure_count: Set(0),
                    },
                )
                .exec(&self.db)
                .await
                .expect("la ligne de flux du faux s'écrit")
                .last_insert_id;
                self.flux
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(url.to_string(), insere);
                insere
            };
            miryad_core::feeds::entity::subscription::Entity::insert(
                miryad_core::feeds::entity::subscription::ActiveModel {
                    id: NotSet,
                    user_id: Set(user_id),
                    feed_id: Set(feed_id),
                    created_at: Set(chrono::Utc::now()),
                },
            )
            .on_conflict_do_nothing_on([
                miryad_core::feeds::entity::subscription::Column::UserId,
                miryad_core::feeds::entity::subscription::Column::FeedId,
            ])
            .exec(&self.db)
            .await
            .expect("l'abonnement du faux s'écrit");
            Ok(feed_id)
        }

        async fn desabonner(&self, user_id: i32, feed_id: i32) -> Result<(), FeedsFailure> {
            let retire = miryad_core::feeds::entity::subscription::Entity::delete_many()
                .filter(
                    miryad_core::feeds::entity::subscription::Column::UserId
                        .eq(user_id)
                        .and(miryad_core::feeds::entity::subscription::Column::FeedId.eq(feed_id)),
                )
                .exec(&self.db)
                .await
                .expect("le désabonnement du faux s'exécute");
            if retire.rows_affected == 0 {
                return Err(FeedsError::NotFound.into());
            }
            Ok(())
        }
    }

    /// Pose une entrée dans le flux `feed_id` de la crate (semaille de test : la table des
    /// entrées est celle de la crate, écrite directement ici — la production n'y écrit que
    /// par ses fonctions publiques, `Must not` de `./sources.sdd`).
    async fn entree(db: &sea_orm::DatabaseConnection, feed_id: i32, identite: &str) -> i64 {
        miryad_core::feeds::entity::entry::Entity::insert(
            miryad_core::feeds::entity::entry::ActiveModel {
                id: NotSet,
                feed_id: Set(feed_id),
                identity: Set(identite.to_string()),
                title: Set(Some(format!("entrée {identite}"))),
                link: Set(None),
                summary: Set(None),
                content: Set(None),
                author: Set(None),
                published_at: Set(None),
                updated_at: Set(None),
                fetched_at: Set(chrono::Utc::now()),
            },
        )
        .exec(db)
        .await
        .expect("l'entrée se pose")
        .last_insert_id
    }

    /// Pose une entrée dans le flux `feed_id` de la crate AVEC un contenu (semaille de
    /// test : la table des entrées est celle de la crate, écrite directement ici — la
    /// production n'y écrit que par ses fonctions publiques, `Must not` de `./sources.sdd`).
    async fn entree_avec_contenu(
        db: &sea_orm::DatabaseConnection,
        feed_id: i32,
        identite: &str,
        contenu: &str,
    ) -> i64 {
        miryad_core::feeds::entity::entry::Entity::insert(
            miryad_core::feeds::entity::entry::ActiveModel {
                id: NotSet,
                feed_id: Set(feed_id),
                identity: Set(identite.to_string()),
                title: Set(Some(format!("entrée {identite}"))),
                link: Set(None),
                summary: Set(None),
                content: Set(Some(contenu.to_string())),
                author: Set(None),
                published_at: Set(None),
                updated_at: Set(None),
                fetched_at: Set(chrono::Utc::now()),
            },
        )
        .exec(db)
        .await
        .expect("l'entrée se pose")
        .last_insert_id
    }

    /// Ligne de déclaration de source (`vanyline_project_feeds`) pointant vers `feed_id` :
    /// les tests de seam n'ont pas besoin des tables de la crate dans la base réelle — les
    /// requêtes de la crate passent par la connexion scriptée du [`FeedsService`].
    async fn source_ligne(
        db: &sea_orm::DatabaseConnection,
        owner: i32,
        projet: &str,
        feed_id: i32,
        label: &str,
    ) {
        crate::feeds::entity::Entity::insert(crate::feeds::entity::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            project_name: Set(projet.to_string()),
            url: Set(format!("https://example.org/flux-{feed_id}.atom")),
            label: Set(label.to_string()),
            kind: Set("autre".to_string()),
            feed_id: Set(feed_id),
            created_at: NotSet,
        })
        .exec(db)
        .await
        .expect("la ligne de source se pose");
    }

    /// Ligne d'entrée de la crate sous forme de [`Model`](miryad_core::feeds::entity::entry::Model)
    /// — les tests de seam programment les résultats des requêtes de la crate
    /// (`list_entries`, `get_entry`) sur une connexion `MockDatabase` : les lignes sont
    /// rendues telles quelles et l'ORDRE des requêtes compte (un résultat programmé par
    /// requête, consommés dans l'ordre).
    fn modele_entree(
        id: i64,
        feed_id: i32,
        identite: &str,
        publie_le: chrono::DateTime<chrono::Utc>,
        contenu: Option<&str>,
    ) -> miryad_core::feeds::entity::entry::Model {
        miryad_core::feeds::entity::entry::Model {
            id,
            feed_id,
            identity: identite.to_string(),
            title: Some(format!("entrée {identite}")),
            link: None,
            summary: None,
            content: contenu.map(str::to_string),
            author: None,
            published_at: Some(publie_le),
            updated_at: None,
            fetched_at: publie_le,
        }
    }

    /// Ligne du compte du paginateur de la crate (`COUNT(*) AS num_items`, décodée en
    /// `i64` par la crate).
    fn comptage(nb: i64) -> BTreeMap<String, sea_orm::Value> {
        let mut ligne = BTreeMap::new();
        ligne.insert("num_items".to_string(), sea_orm::Value::BigInt(Some(nb)));
        ligne
    }

    /// [`FeedsService`] sur une connexion scriptée (`MockDatabase`) : la construction
    /// n'émet AUCUNE requête (politique et bornes par défaut, aucune variable
    /// `MIRYAD_FEEDS_*` posée) — seules les requêtes de lecture de la crate
    /// (`list_entries`, `get_entry`) consommuent le programme.
    fn service_sur_mock(mock: sea_orm::MockDatabase) -> FeedsService {
        FeedsService::new(
            mock.into_connection(),
            FeedsNetPolicy::default(),
            FeedsLimits::default(),
        )
        .expect("le service se construit sur la connexion scriptée")
    }

    /// Scenario: `ajouter puis lister` (`./sources.sdd`) — un projet de l'utilisateur ;
    /// `@ajouter_source` (URL `https://example.org/releases.atom`, kind `releases`) puis
    /// `@lister_sources` : la source est listée, l'Owner est abonné au flux
    /// (`list_subscriptions`) et la ligne porte son `feed_id`.
    #[tokio::test]
    async fn ajouter_puis_lister() {
        let db = real_db().await;
        let alice = utilisateur(&db, "sub-alice").await;
        projet(&db, alice, "p").await;
        let service = service_de(&db);
        let state = etat(db.clone(), Some(service.clone()));
        let faux = FauxAbonnement::nouveau(db.clone());

        let nouvelle = NouvelleSource {
            url: "https://example.org/releases.atom".to_string(),
            label: "releases".to_string(),
            kind: "releases".to_string(),
        };
        let source = ajouter_source(&state, "sub-alice", "p", &nouvelle, &faux)
            .await
            .expect("la source s'ajoute");

        let liste = lister_sources(&state, "sub-alice", "p")
            .await
            .expect("la liste se rend");
        assert_eq!(liste.len(), 1, "une source listée : {liste:?}");
        assert_eq!(liste[0].id, source.id);
        assert_eq!(liste[0].url, nouvelle.url);
        assert_eq!(liste[0].label, nouvelle.label);
        assert_eq!(liste[0].kind, nouvelle.kind);

        // L'Owner est abonné au flux (la crate le rend) et la ligne porte son `feed_id`.
        let abonnements = miryad_core::feeds::list_subscriptions(
            &service,
            alice,
            miryad_core::query::Pagination {
                page: 1,
                per_page: 100,
            },
        )
        .await
        .expect("la liste de la crate se rend");
        assert_eq!(
            abonnements.items.len(),
            1,
            "l'Owner est abonné : {:?}",
            abonnements.items
        );
        let ligne = ligne_source(&db, alice, "p").await;
        assert_eq!(
            ligne.feed_id, abonnements.items[0].feed_id,
            "la ligne porte le feed_id de l'abonnement"
        );
    }

    /// Scenario: `adresse non publique` (`./sources.sdd`) — une URL `http://127.0.0.1/atom` ;
    /// `@ajouter_source` s'exécute : `VNL-APP-FDS-012` avec la cause lisible, aucune ligne
    /// n'est écrite, aucun abonnement n'existe. La garde réseau de la crate refuse le
    /// loopback AVANT toute requête (adresse littérale jugée sans résolution) — la seam de
    /// production est ici sans réseau.
    #[tokio::test]
    async fn adresse_non_publique() {
        let db = real_db().await;
        let alice = utilisateur(&db, "sub-alice").await;
        projet(&db, alice, "p").await;
        let state = etat(db.clone(), Some(service_de(&db)));
        let abonnement =
            super::AbonnementCrate::nouveau(&state).expect("la seam de production se construit");

        let nouvelle = NouvelleSource {
            url: "http://127.0.0.1/atom".to_string(),
            label: "flux".to_string(),
            kind: "autre".to_string(),
        };
        let erreur = ajouter_source(&state, "sub-alice", "p", &nouvelle, &abonnement)
            .await
            .expect_err("une adresse non publique est refusée");
        let message = erreur.to_string();
        assert!(
            message.contains(MARQUEUR_012),
            "VNL-APP-FDS-012 attendu : {message}"
        );
        assert!(
            message.contains("MRD-FEEDS"),
            "la cause lisible de la crate suit le code : {message}"
        );
        assert!(
            !message.contains("127.0.0.1"),
            "jamais l'URL complète dans un refus : {message}"
        );
        assert_eq!(
            compte(&db, "vanyline_project_feeds").await,
            0,
            "aucune ligne n'est écrite"
        );
        assert_eq!(
            compte(&db, "miryad_feeds_subscriptions").await,
            0,
            "aucun abonnement n'existe"
        );
    }

    /// Scenario: `flux partagé par deux projets` (`./sources.sdd`, `dsd/app/feeds.md#AC-4`)
    /// — deux projets de l'Owner déclarant la même URL ; `@retirer_source` retire la
    /// première puis la seconde : l'abonnement subsiste après la première et disparaît
    /// après la seconde.
    #[tokio::test]
    async fn flux_partage_par_deux_projets() {
        let db = real_db().await;
        let alice = utilisateur(&db, "sub-alice").await;
        projet(&db, alice, "p1").await;
        projet(&db, alice, "p2").await;
        let state = etat(db.clone(), None);
        let faux = FauxAbonnement::nouveau(db.clone());

        let url = "https://example.org/issues.atom";
        let nouvelle = NouvelleSource {
            url: url.to_string(),
            label: "issues".to_string(),
            kind: "issues".to_string(),
        };
        let s1 = ajouter_source(&state, "sub-alice", "p1", &nouvelle, &faux)
            .await
            .expect("la première source s'ajoute");
        let s2 = ajouter_source(&state, "sub-alice", "p2", &nouvelle, &faux)
            .await
            .expect("la seconde source s'ajoute");
        let ligne1 = ligne_source(&db, alice, "p1").await;
        let ligne2 = ligne_source(&db, alice, "p2").await;
        assert_eq!(
            ligne1.feed_id, ligne2.feed_id,
            "une même URL : un seul flux, deux déclarations"
        );

        retirer_source(&state, "sub-alice", "p1", s1.id, &faux)
            .await
            .expect("le premier retrait réussit");
        assert_eq!(
            compte(&db, "miryad_feeds_subscriptions").await,
            1,
            "l'abonnement subsiste : p2 référence encore le flux"
        );

        retirer_source(&state, "sub-alice", "p2", s2.id, &faux)
            .await
            .expect("le second retrait réussit");
        assert_eq!(
            compte(&db, "miryad_feeds_subscriptions").await,
            0,
            "l'abonnement disparaît après la seconde"
        );
    }

    /// Scenario: `projet d'autrui` (`./sources.sdd`) — un projet d'un autre utilisateur ;
    /// `@lister_sources`, `@ajouter_source` et `@lister_entrees` le visent :
    /// `VNL-APP-FDS-011` partout, rien n'est écrit. Un projet inconnu rend la même erreur
    /// (indistinct).
    #[tokio::test]
    async fn projet_d_autrui() {
        let db = real_db().await;
        let alice = utilisateur(&db, "sub-alice").await;
        projet(&db, alice, "p").await;
        utilisateur(&db, "sub-bob").await;
        let state = etat(db.clone(), None);
        let faux = FauxAbonnement::nouveau(db.clone());

        let erreur = lister_sources(&state, "sub-bob", "p")
            .await
            .expect_err("la liste de bob est refusée");
        assert!(
            erreur.to_string().contains(MARQUEUR_011),
            "VNL-APP-FDS-011 attendu : {erreur}"
        );

        let nouvelle = NouvelleSource {
            url: "https://example.org/atom".to_string(),
            label: "flux".to_string(),
            kind: "autre".to_string(),
        };
        let erreur = ajouter_source(&state, "sub-bob", "p", &nouvelle, &faux)
            .await
            .expect_err("l'ajout de bob est refusé");
        assert!(
            erreur.to_string().contains(MARQUEUR_011),
            "VNL-APP-FDS-011 attendu : {erreur}"
        );

        let erreur = lister_entrees(&state, "sub-bob", "p", false, 30)
            .await
            .expect_err("les entrées de bob sont refusées");
        assert!(
            erreur.to_string().contains(MARQUEUR_011),
            "VNL-APP-FDS-011 attendu : {erreur}"
        );

        // Projet inconnu : la même erreur, sans distinction (`Must`).
        let erreur = lister_sources(&state, "sub-alice", "inconnu")
            .await
            .expect_err("un projet inconnu est introuvable");
        assert!(
            erreur.to_string().contains(MARQUEUR_011),
            "VNL-APP-FDS-011 attendu : {erreur}"
        );

        assert_eq!(
            compte(&db, "vanyline_project_feeds").await,
            0,
            "rien n'est écrit"
        );
        assert_eq!(
            compte(&db, "miryad_feeds_subscriptions").await,
            0,
            "aucun abonnement n'existe"
        );
    }

    /// Scenario: `entrées du projet seulement` (`./sources.sdd`) — deux projets ayant
    /// chacun une source, des entrées dans les deux flux ; `@lister_entrees` vise le
    /// premier : seules les entrées de son flux sont rendues ; viser une entrée de l'autre
    /// flux est introuvable.
    #[tokio::test]
    async fn entrees_du_projet_seulement() {
        let db = real_db().await;
        let alice = utilisateur(&db, "sub-alice").await;
        projet(&db, alice, "p1").await;
        projet(&db, alice, "p2").await;
        let state = etat(db.clone(), Some(service_de(&db)));
        let faux = FauxAbonnement::nouveau(db.clone());

        let s1 = ajouter_source(
            &state,
            "sub-alice",
            "p1",
            &NouvelleSource {
                url: "https://example.org/a.atom".to_string(),
                label: "flux A".to_string(),
                kind: "autre".to_string(),
            },
            &faux,
        )
        .await
        .expect("la source de p1 s'ajoute");
        let s2 = ajouter_source(
            &state,
            "sub-alice",
            "p2",
            &NouvelleSource {
                url: "https://example.org/b.atom".to_string(),
                label: "flux B".to_string(),
                kind: "autre".to_string(),
            },
            &faux,
        )
        .await
        .expect("la source de p2 s'ajoute");
        assert_ne!(s1.id, s2.id, "deux déclarations distinctes");
        let f1 = ligne_source(&db, alice, "p1").await.feed_id;
        let f2 = ligne_source(&db, alice, "p2").await.feed_id;
        entree(&db, f1, "a1").await;
        entree(&db, f1, "a2").await;
        let id_etrangere = entree(&db, f2, "b1").await;

        let entrees = lister_entrees(&state, "sub-alice", "p1", false, 100)
            .await
            .expect("la liste se rend");
        assert_eq!(
            entrees.len(),
            2,
            "seules les entrées du flux de p1 sont rendues : {entrees:?}"
        );
        assert!(
            entrees.iter().all(|e| e.source_id == s1.id),
            "chaque entrée porte sa source : {entrees:?}"
        );
        assert!(
            entrees.iter().all(|e| e.source_label == "flux A"),
            "le libellé de la source voyage : {entrees:?}"
        );
        assert!(
            entrees.iter().all(|e| !e.read),
            "aucune entrée lue au départ : {entrees:?}"
        );

        // Viser une entrée de l'autre flux : introuvable (`VNL-APP-FDS-011`, `Must`).
        let erreur = definir_etat_entree(&state, "sub-alice", "p1", id_etrangere, true)
            .await
            .expect_err("une entrée d'un autre flux est introuvable");
        assert!(
            erreur.to_string().contains(MARQUEUR_011),
            "VNL-APP-FDS-011 attendu : {erreur}"
        );
    }

    /// Scenario: `dérive corrigée` (`./sources.sdd`) — une ligne sans abonnement (panne
    /// entre les deux écritures) ; `@reconcilier` s'exécute : l'abonnement est recréé ; un
    /// second passage ne change rien.
    #[tokio::test]
    async fn derive_corrigee() {
        let db = real_db().await;
        let alice = utilisateur(&db, "sub-alice").await;
        projet(&db, alice, "p").await;
        let state = etat(db.clone(), None);
        let faux = FauxAbonnement::nouveau(db.clone());

        // La ligne porte un feed_id sans abonnement : panne entre les deux écritures.
        crate::feeds::entity::Entity::insert(crate::feeds::entity::ActiveModel {
            id: NotSet,
            owner_id: Set(alice),
            project_name: Set("p".to_string()),
            url: Set("https://example.org/releases.atom".to_string()),
            label: Set("releases".to_string()),
            kind: Set("releases".to_string()),
            feed_id: Set(999),
            created_at: NotSet,
        })
        .exec(&db)
        .await
        .expect("la ligne en dérive se pose");

        reconcilier(&state, &faux)
            .await
            .expect("le passage s'exécute");

        assert_eq!(
            compte(&db, "miryad_feeds_subscriptions").await,
            1,
            "l'abonnement est recréé"
        );
        let ligne = ligne_source(&db, alice, "p").await;
        assert_ne!(
            ligne.feed_id, 999,
            "la ligne porte le feed_id recréé (sinon le réabonnement repartirait)"
        );
        assert_eq!(
            compte(&db, "miryad_feeds").await,
            1,
            "un seul flux a été créé"
        );

        // Un second passage ne change rien.
        reconcilier(&state, &faux)
            .await
            .expect("le second passage s'exécute");
        assert_eq!(
            compte(&db, "miryad_feeds_subscriptions").await,
            1,
            "toujours un abonnement"
        );
        assert_eq!(compte(&db, "miryad_feeds").await, 1, "toujours un flux");
        assert_eq!(
            ligne_source(&db, alice, "p").await.feed_id,
            ligne.feed_id,
            "la ligne est intacte"
        );
    }

    /// Scenario: `le contenu des entrées listées` (`./sources.sdd`), clause « chaque
    /// entrée porte son `content` (lu par `get_entry`, borné à 64 Kio sur une frontière de
    /// caractère) » — verrou de non-régression sur base réelle : l'aller-retour complet
    /// (liste de la crate puis lecture par `get_entry`) rend le contenu tel quel, coupé
    /// sur une frontière de caractère au-delà de 64 Kio.
    #[tokio::test]
    async fn contenu_des_entrees_listees() {
        let db = real_db().await;
        let alice = utilisateur(&db, "sub-alice").await;
        projet(&db, alice, "p").await;
        let state = etat(db.clone(), Some(service_de(&db)));
        let faux = FauxAbonnement::nouveau(db.clone());
        ajouter_source(
            &state,
            "sub-alice",
            "p",
            &NouvelleSource {
                url: "https://example.org/veille.atom".to_string(),
                label: "veille".to_string(),
                kind: "autre".to_string(),
            },
            &faux,
        )
        .await
        .expect("la source s'ajoute");
        let feed_id = ligne_source(&db, alice, "p").await.feed_id;

        // Le 65537e octet du grand contenu porte un « é » deux octets entamé à la borne
        // de 64 Kio : la coupure doit reculer à la frontière de caractère précédente.
        let grand = "a".repeat(65535) + "é";
        let id_court = entree_avec_contenu(&db, feed_id, "c1", "<p>bon</p>").await;
        let id_grand = entree_avec_contenu(&db, feed_id, "c2", &grand).await;

        let entrees = lister_entrees(&state, "sub-alice", "p", false, 10)
            .await
            .expect("la liste se rend");
        assert_eq!(entrees.len(), 2, "deux entrées rendues : {entrees:?}");
        let court = entrees
            .iter()
            .find(|e| e.id == id_court)
            .expect("l'entrée courte est rendue");
        assert_eq!(
            court.content.as_deref(),
            Some("<p>bon</p>"),
            "le contenu voyage tel quel dans la borne"
        );
        let grand_rendu = entrees
            .iter()
            .find(|e| e.id == id_grand)
            .expect("l'entrée longue est rendue");
        let contenu = grand_rendu
            .content
            .as_deref()
            .expect("le contenu de l'entrée longue est rendu");
        assert_eq!(
            contenu.len(),
            65535,
            "borné sous 64 Kio à la frontière de caractère : {}",
            contenu.len()
        );
        assert!(
            contenu.is_char_boundary(contenu.len()),
            "la coupure tombe sur une frontière de caractère"
        );
        assert_eq!(
            contenu,
            "a".repeat(65535),
            "le caractère entamé est retiré tout entier"
        );
    }

    /// Scenario: `le contenu des entrées listées` (`./sources.sdd`), clause « l'entrée
    /// purgée est rendue sans `content`, la liste n'échoue pas » — la purge entre la
    /// liste et sa lecture est scriptée sur une connexion `MockDatabase` (une base réelle
    /// applique les MÊMES règles d'abonnement aux deux requêtes de la crate : la course
    /// est immatérielle hors seam) : `list_entries` rend l'entrée, `get_entry` la rend
    /// absente (`NotFound`). La liste doit se rendre, l'entrée purgée sans `content`,
    /// l'autre avec le sien.
    #[tokio::test]
    async fn entree_purgee_rendue_sans_contenu() {
        let db = real_db().await;
        let alice = utilisateur(&db, "sub-alice").await;
        projet(&db, alice, "p").await;
        source_ligne(&db, alice, "p", 42, "veille").await;

        let instant = chrono::DateTime::from_timestamp(1_770_000_000, 0).expect("instant valide");
        let recente = instant;
        let ancienne =
            instant - chrono::TimeDelta::try_hours(1).expect("1 heure est representable");

        // Ordre des requêtes de la crate sur la connexion scriptée : compte, page, états
        // de la liste, puis `get_entry` de chaque entrée retenue (entrée puis état).
        // L'entrée 11 est purgée entre la liste et sa lecture : `get_entry` ne rend
        // aucune ligne — aucun résultat n'est programmé au-delà, lire plus coûte cher.
        let mock = sea_orm::MockDatabase::new(sea_orm::DatabaseBackend::Sqlite)
            .append_query_results([vec![comptage(2)]])
            .append_query_results([vec![
                modele_entree(11, 42, "a", recente, None),
                modele_entree(12, 42, "f", ancienne, None),
            ]])
            .append_query_results([Vec::<miryad_core::feeds::entity::state::Model>::new()])
            .append_query_results([Vec::<miryad_core::feeds::entity::entry::Model>::new()])
            .append_query_results([vec![modele_entree(
                12,
                42,
                "f",
                ancienne,
                Some("contenu de f"),
            )]])
            .append_query_results([Vec::<miryad_core::feeds::entity::state::Model>::new()]);
        let state = etat(db.clone(), Some(service_sur_mock(mock)));

        let entrees = lister_entrees(&state, "sub-alice", "p", false, 10)
            .await
            .expect("la liste n'échoue pas sur une entrée purgée");
        assert_eq!(
            entrees.len(),
            2,
            "les deux entrées sont rendues : {entrees:?}"
        );
        assert_eq!(entrees[0].id, 11, "la plus récente d'abord");
        assert_eq!(
            entrees[0].content, None,
            "l'entrée purgée est rendue sans contenu"
        );
        assert_eq!(entrees[1].id, 12);
        assert_eq!(
            entrees[1].content.as_deref(),
            Some("contenu de f"),
            "l'autre entrée porte son contenu"
        );
    }

    /// Scenario: `le contenu des entrées listées` (`./sources.sdd`), clause « seules les
    /// entrées retenues après tri et limite sont lues » — deux sources, quatre entrées,
    /// limite 2 : le programme de la connexion scriptée ne contient la lecture
    /// (`get_entry`) que des deux entrées les plus récentes. Une lecture hors des
    /// retenues épuiserait le programme (résultat vide ⇒ erreur de la mock ⇒ la liste
    /// échouerait) — le comportement actuel, qui lit chaque candidat AVANT tri et limite,
    /// doit donc échouer ici.
    #[tokio::test]
    async fn seules_les_entrees_retenues_sont_lues() {
        let db = real_db().await;
        let alice = utilisateur(&db, "sub-alice").await;
        projet(&db, alice, "p").await;
        source_ligne(&db, alice, "p", 42, "flux A").await;
        source_ligne(&db, alice, "p", 43, "flux B").await;

        let instant = chrono::DateTime::from_timestamp(1_770_000_000, 0).expect("instant valide");
        let heures = |n: i64| {
            instant - chrono::TimeDelta::try_hours(n).expect("n heures sont representables")
        };

        // Deux pages de deux entrées (les listes de la crate ne portent jamais de
        // contenu) ; après tri de la plus récente à la plus ancienne : 21, 22, 23, 24.
        // Seules les deux retenues (21 puis 22) ont une lecture programmée. L'ordre
        // d'itération des sources n'importe pas : le jeu de candidats est le même et le
        // tri est déterministe.
        let mock = sea_orm::MockDatabase::new(sea_orm::DatabaseBackend::Sqlite)
            .append_query_results([vec![comptage(2)]])
            .append_query_results([vec![
                modele_entree(21, 42, "b", instant, None),
                modele_entree(22, 42, "d", heures(1), None),
            ]])
            .append_query_results([Vec::<miryad_core::feeds::entity::state::Model>::new()])
            .append_query_results([vec![comptage(2)]])
            .append_query_results([vec![
                modele_entree(23, 43, "c", heures(2), None),
                modele_entree(24, 43, "e", heures(3), None),
            ]])
            .append_query_results([Vec::<miryad_core::feeds::entity::state::Model>::new()])
            .append_query_results([vec![modele_entree(
                21,
                42,
                "b",
                instant,
                Some("contenu de b"),
            )]])
            .append_query_results([Vec::<miryad_core::feeds::entity::state::Model>::new()])
            .append_query_results([vec![modele_entree(
                22,
                42,
                "d",
                heures(1),
                Some("contenu de d"),
            )]])
            .append_query_results([Vec::<miryad_core::feeds::entity::state::Model>::new()]);
        let state = etat(db.clone(), Some(service_sur_mock(mock)));

        let entrees = lister_entrees(&state, "sub-alice", "p", false, 2)
            .await
            .expect("seules les entrées retenues sont lues : la liste se rend");
        assert_eq!(
            entrees.len(),
            2,
            "la limite de 2 est respectée : {entrees:?}"
        );
        assert_eq!(entrees[0].id, 21, "la plus récente d'abord");
        assert_eq!(
            entrees[0].content.as_deref(),
            Some("contenu de b"),
            "l'entrée retenue porte son contenu"
        );
        assert_eq!(entrees[1].id, 22);
        assert_eq!(
            entrees[1].content.as_deref(),
            Some("contenu de d"),
            "l'entrée retenue porte son contenu"
        );
    }
}
