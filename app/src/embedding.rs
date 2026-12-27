//! Modèle d'embedding de l'application — contrat `./embedding.sdd` : montage du service
//! d'embedding de miryad-core (`@mount`, après les migrations) et routes d'administration
//! `GET`/`PUT`/`DELETE /api/v1/admin/embedding`. Le réglage vit dans la clé
//! `embedding_model` de `vanyline_app_settings` ; elle n'est écrite que par la route `PUT`,
//! après essai réel du modèle — la ressource générique `app-settings` la refuse
//! (`VNL-SET-001`, `../db/entities/app_settings.rs`).
//!
//! Aucune de ces routes ne bloque le démarrage (`Must`) : extension absente, réglage
//! illisible, fournisseur supprimé ou secret introuvable laissent l'application démarrer,
//! la recherche dégradée et la raison rendue par l'état `GET`. Ni la clé du fournisseur, ni
//! l'adresse complète, ni le texte vectorisé ne sont journalisés ni rendus (`Must not`).
//!
//! Une tâche de fond (`Must` « Réconciliation », lancée depuis le montage de `main.rs`)
//! appelle `miryad_core::embedding::reconcile` à intervalle fixe : l'existant est vectorisé
//! sans intervention, sans step de workflow — la recherche ne dépend pas de Restate.

use std::num::NonZeroUsize;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::Extension;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::response::Response;
use axum::routing::get;
use miryad_core::auth::AuthUser;
use miryad_core::embedding::EmbeddingService;
use miryad_core::embedding::LymailleProvider;
use sea_orm::DatabaseConnection;
use serde::Deserialize;
use serde::Serialize;

use crate::AppState;
use crate::error::AppError;
use crate::secrets::AppSecretResolver;

/// Clé du réglage dans `vanyline_app_settings` (`Purpose` de `./embedding.sdd`).
const CLE_REGLAGE: &str = "embedding_model";

/// Nom du profil d'embedding posé sur le fournisseur (libellé interne — jamais rendu).
const PROFIL: &str = "vanyline-embedding";

/// Nombre de textes au plus par requête d'embedding — l'essai n'en vectorise qu'un ; la
/// borne vaut pour les lots que le service adressera au fournisseur (`EmbeddingProfile`).
const LOT_MAX: NonZeroUsize = match NonZeroUsize::new(32) {
    Some(valeur) => valeur,
    None => NonZeroUsize::MIN,
};

/// Limite de caractères d'une entrée d'embedding — l'essai vectorise [`ESSAI`], très en
/// deçà ; la borne vaut pour les textes vectorisés par le service (`EmbeddingProfile`).
const LIMITE_CARACTERES: NonZeroUsize = match NonZeroUsize::new(8192) {
    Some(valeur) => valeur,
    None => NonZeroUsize::MIN,
};

/// Texte fixe de l'appel d'essai (`Must` : vérifier par un appel réel) — jamais un texte
/// vectorisé d'utilisateur (`Must not`).
const ESSAI: &str = "vanyline";

/// La valeur du réglage : `{ "provider": <nom d'un fournisseur lymaille>, "model": <nom>,
/// "dimensions": <n> }` (`Purpose`). Corps de la `PUT` et forme de `setting` dans l'état
/// `GET` (`Exposes`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Reglage {
    /// Nom du fournisseur lymaille qui sert le modèle.
    provider: String,
    /// Nom du modèle d'embedding.
    model: String,
    /// Dimension des vecteurs du modèle.
    dimensions: u64,
}

/// L'état rendu par `GET /api/v1/admin/embedding` (`Exposes`).
#[derive(Serialize)]
struct Etat {
    /// L'extension `vector` est-elle posée (colonnes vectorielles assurées) ?
    extension: bool,
    /// Le réglage lu, `null` s'il est absent ou illisible.
    setting: Option<Reglage>,
    /// La raison de la recherche dégradée (`Must`), `null` quand tout est sain.
    error: Option<String>,
    /// Nombre de lignes à vectoriser pour le fournisseur courant (travail restant).
    pending: u64,
}

/// Le résultat du montage (`Exposes @mount`) : la capacité vectorielle et le service,
/// `None` quand `vector` est indisponible.
#[derive(Clone)]
pub(crate) struct Montage {
    /// Les colonnes vectorielles sont-elles posées (`ensure_vector_schema`) ?
    extension: bool,
    /// Le service d'embedding, construit seulement sous PostgreSQL avec l'extension.
    /// `pub(crate)` : le montage voyage jusqu'aux dépendances d'assemblage des sessions et
    /// au sous-agent de workflow (`Must` « Recherche », `../main.rs` et
    /// `../workflow/runtime.rs`).
    pub(crate) service: Option<EmbeddingService>,
}

/// Erreur rendue par les routes (`Raises` de `./embedding.sdd`) — même motif que
/// `./api/agent_choices.rs` : `../error.rs` n'est pas modifiable depuis cette spec, les
/// marqueurs `VNL-EMB-*` sont rendus ici ; toute autre erreur est rendue par `AppError`.
#[derive(Debug)]
pub(crate) enum Erreur {
    /// `VNL-EMB-001` (422) — le réglage ne nomme aucun fournisseur déclaré.
    FournisseurInconnu(String),
    /// `VNL-EMB-002` (422) — essai refusé ou injoignable ; la raison ne porte ni secret.
    EssaiRefuse(String),
    /// `VNL-EMB-003` (422) — le modèle rend une autre dimension ; la dimension rendue est dite.
    DimensionInattendue {
        /// Dimension des vecteurs rendus par le modèle.
        rendu: usize,
    },
    /// `VNL-EMB-004` (409) — l'extension `vector` est absente.
    ExtensionIndisponible,
    /// Toute autre erreur : son rendu propre (`../error.rs`, p. ex. `VNL-DB-006` → 500).
    App(AppError),
}

impl From<AppError> for Erreur {
    fn from(erreur: AppError) -> Self {
        Self::App(erreur)
    }
}

impl From<sea_orm::DbErr> for Erreur {
    fn from(erreur: sea_orm::DbErr) -> Self {
        Self::App(AppError::from(erreur))
    }
}

impl Erreur {
    /// La raison sans marqueur — champ `error` de l'état `GET` et journaux : jamais la clé
    /// du fournisseur, l'adresse complète ni le texte vectorisé (`Must not`).
    fn raison(&self) -> String {
        match self {
            Self::FournisseurInconnu(nom) => format!("unknown embedding provider: {nom}"),
            Self::EssaiRefuse(raison) => raison.clone(),
            Self::DimensionInattendue { rendu } => {
                format!(
                    "the embedding model returned vectors of dimension {rendu}, not the announced one"
                )
            }
            Self::ExtensionIndisponible => "vector extension unavailable".to_string(),
            Self::App(erreur) => erreur.to_string(),
        }
    }
}

impl IntoResponse for Erreur {
    fn into_response(self) -> Response {
        // La raison est calculée avant le `match` : l'variant `App` est rendu par son propre
        // rendu (`../error.rs`), les autres portent un marqueur `VNL-EMB-*` (`Raises`).
        let raison = self.raison();
        match self {
            Self::App(erreur) => erreur.into_response(),
            Self::FournisseurInconnu(_) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("VNL-EMB-001: {raison}"),
            )
                .into_response(),
            Self::EssaiRefuse(_) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("VNL-EMB-002: {raison}"),
            )
                .into_response(),
            Self::DimensionInattendue { .. } => (
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("VNL-EMB-003: {raison}"),
            )
                .into_response(),
            Self::ExtensionIndisponible => {
                (StatusCode::CONFLICT, format!("VNL-EMB-004: {raison}")).into_response()
            }
        }
    }
}

/// `@mount(db, secrets)` (`Exposes` de `./embedding.sdd`) : appelé APRÈS les migrations —
/// pose les colonnes vectorielles manquantes (`ensure_vector_schema`), construit le service,
/// enregistre les cibles (flux, `Memory`) et pose le fournisseur du réglage s'il existe.
/// Rend le service, ou rien quand `vector` est indisponible. Ne bloque JAMAIS le démarrage
/// (`Must`) : toute panne est journalisée et se voit dans l'état `GET`.
pub(crate) async fn monter(db: DatabaseConnection, secrets: &AppSecretResolver) -> Arc<Montage> {
    let extension = match miryad_core::migration::ensure_vector_schema(&db).await {
        Ok(posées) => posées,
        Err(cause) => {
            // Jamais bloquant (`Must`) : la raison se voit dans l'état `GET`. La cause est
            // une erreur d'infrastructure — ni clé, ni adresse de fournisseur, ni texte.
            tracing::warn!("embedding : colonnes vectorielles non posées ({cause})");
            false
        }
    };
    let service = if extension {
        // Le service est PostgreSQL uniquement (`MRD-EMBEDDING-005`) : l'extension posée
        // implique PostgreSQL, la construction ne peut qu'échouer sur une déclaration de
        // cible — journalisée, jamais bloquante.
        match EmbeddingService::new(db.clone())
            .and_then(miryad_core::feeds::register_feed_entries)
            .and_then(miryad_core::lymaille::store::register_lymaille_memories)
        {
            Ok(service) => Some(service),
            Err(cause) => {
                tracing::warn!("embedding : service non construit ({cause})");
                None
            }
        }
    } else {
        None
    };
    // Pose du fournisseur du réglage, s'il existe et se matérialise : sans lui le service
    // reste inerte (recherche dégradée au mot-clé) et l'état `GET` en rend la raison.
    if let Some(service) = &service {
        match lire_reglage(&db).await {
            Ok(LectureReglage::Lu(reglage)) => {
                match construire_embedder(
                    &db,
                    secrets,
                    &reglage.provider,
                    &reglage.model,
                    reglage.dimensions,
                )
                .await
                {
                    Ok(embedder) => {
                        if let Err(cause) =
                            service.set_provider(Some(Arc::new(LymailleProvider::new(embedder))))
                        {
                            tracing::warn!("embedding : fournisseur du réglage non posé ({cause})");
                        }
                    }
                    Err(erreur) => tracing::warn!(
                        "embedding : fournisseur du réglage non posé : {}",
                        erreur.raison()
                    ),
                }
            }
            Ok(LectureReglage::Absente) => {}
            Ok(LectureReglage::Illisible) => {
                tracing::warn!("embedding : réglage illisible au démarrage");
            }
            Err(erreur) => {
                tracing::warn!(
                    "embedding : réglage non lu au démarrage : {}",
                    erreur.raison()
                );
            }
        }
    }
    Arc::new(Montage { extension, service })
}

/// Intervalle entre deux passages de la tâche de fond de réconciliation (`Must` : 30 s ;
/// injectable pour les tests par [`lancer_reconciliation`]).
pub(crate) const INTERVALLE_RECONCILIATION: std::time::Duration =
    std::time::Duration::from_secs(30);

/// La tâche de fond de réconciliation (`Must` « Réconciliation », FR-2 AC-2) : quand le
/// service existe, un passage par `intervalle` appelle `miryad_core::embedding::reconcile`.
/// Un échec est journalisé sans texte ni secret et la boucle continue ; sans fournisseur,
/// un passage ne fait rien (contrat de l'amont). Pas de step de workflow : la recherche ne
/// dépend pas de Restate (les baux de la crate supportent plusieurs répliques). L'intervalle
/// est injectable pour les tests ; `None` est rendu sans service — aucune tâche n'est lancée.
pub(crate) fn lancer_reconciliation(
    montage: &Montage,
    intervalle: std::time::Duration,
) -> Option<tokio::task::JoinHandle<()>> {
    // Sans service (pas de `pgvector`) : aucune tâche n'est lancée (`Must`).
    let service = montage.service.clone()?;
    Some(tokio::spawn(async move {
        loop {
            tokio::time::sleep(intervalle).await;
            match miryad_core::embedding::reconcile(&service).await {
                Ok(_) => {}
                Err(cause) => {
                    // La cause est une erreur d'infrastructure (base) — jamais la clé du
                    // fournisseur, l'adresse complète ni le texte vectorisé (`Must not`).
                    // La boucle continue : un échec ne tue jamais la tâche.
                    tracing::warn!("embedding : réconciliation en échec ({cause})");
                }
            }
        }
    }))
}

/// Le routeur des trois routes d'administration (`Exposes`) — chemins COMPLETS
/// `/api/v1/admin/embedding`, montés À LA RACINE par `main.rs` : les segments littéraux
/// priment sur le nest `/api` (jurisprudence matchit, `main.sdd`). Le montage voyage dans
/// les extensions de la requête (l'état du routeur est `AppState`).
pub(crate) fn router(montage: Arc<Montage>) -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/admin/embedding",
            get(obtenir).put(enregistrer).delete(retirer),
        )
        .layer(axum::middleware::from_fn_with_state(
            montage,
            injecter_montage,
        ))
}

/// Pose le montage dans les extensions de la requête — le routeur porte `AppState`, le
/// montage lui est propre à ce routeur ; les handlers l'extraient par
/// [`Extension`].
async fn injecter_montage(
    montage: State<Arc<Montage>>,
    mut requete: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    requete.extensions_mut().insert(Arc::clone(&montage));
    next.run(requete).await
}

/// Droit d'administrateur — PREMIER geste des trois handlers (`Must`) : un non-administrateur
/// obtient 403 même sans réglage (jamais 404). Dupliqué de `./api/probes.rs` : cette spec ne
/// peut pas modifier ce fichier.
async fn exiger_admin(state: &AppState, user: &AuthUser) -> Result<(), AppError> {
    let compte =
        miryad_core::users::resolve_user(&state.auth.db, &user.subject, user.email.as_deref())
            .await?;
    if !miryad_core::users::is_admin(&state.auth.db, compte.id).await? {
        return Err(AppError::Forbidden);
    }
    Ok(())
}

/// `GET /api/v1/admin/embedding` (`Exposes`) : état `{ extension, setting, error, pending }`.
/// La raison de la dégradation est recalculée À CHAQUE requête (`Must` : jamais bloquer, la
/// raison est rendue) — aucun réglage n'est stocké ni verrouillé pour elle.
async fn obtenir(
    user: AuthUser,
    State(state): State<AppState>,
    Extension(montage): Extension<Arc<Montage>>,
) -> Result<Json<Etat>, Erreur> {
    exiger_admin(&state, &user).await?;
    let reglage = lire_reglage(&state.auth.db).await?;
    let error = raison_degradation(&state.auth.db, &montage, &reglage).await;
    // Le travail restant se compte sur le service (fournisseur posé) ; sans service ou sur
    // échec de compte, `pending` vaut 0 et la panne est journalisée — l'état reste servi.
    let pending = match &montage.service {
        Some(service) => match service.pending().await {
            Ok(compte) => compte
                .iter()
                .fold(0u64, |acc, (_, nombre)| acc.saturating_add(*nombre)),
            Err(cause) => {
                tracing::warn!("embedding : travail restant non compté ({cause})");
                0
            }
        },
        None => 0,
    };
    Ok(Json(Etat {
        extension: montage.extension,
        setting: match reglage {
            LectureReglage::Lu(valeur) => Some(valeur),
            LectureReglage::Absente | LectureReglage::Illisible => None,
        },
        error,
        pending,
    }))
}

/// `PUT /api/v1/admin/embedding` (`Exposes`) : corps `{provider, model, dimensions}` — essai
/// réel du modèle (`Must`), puis écriture du réglage et pose du fournisseur sans redémarrage
/// (`Must` : `set_provider`). Un essai refusé ne laisse RIEN derrière lui (`Scenario` refus à
/// l'essai) : le réglage et le fournisseur précédents restent.
async fn enregistrer(
    user: AuthUser,
    State(state): State<AppState>,
    Extension(montage): Extension<Arc<Montage>>,
    Json(corps): Json<Reglage>,
) -> Result<StatusCode, Erreur> {
    exiger_admin(&state, &user).await?;
    if !montage.extension {
        return Err(Erreur::ExtensionIndisponible);
    }
    let Some(service) = montage.service.as_ref() else {
        // Extension posée mais service absent : seule une panne de construction — le 409 dit
        // l'infrastructure vectorielle indisponible, la cause est journalisée au montage.
        return Err(Erreur::ExtensionIndisponible);
    };
    let embedder = construire_embedder(
        &state.auth.db,
        &AppSecretResolver,
        &corps.provider,
        &corps.model,
        corps.dimensions,
    )
    .await?;
    essayer(&embedder).await?;
    // Écriture PUIS pose : un crash entre les deux relit le réglage au prochain démarrage et
    // reproduit la pose (`monter`) ; la pose ne peut plus échouer après la validation de
    // `construire_embedder` (mêmes bornes que `verifier_fournisseur`).
    ecrire_reglage(&state.auth.db, &corps).await?;
    service
        .set_provider(Some(Arc::new(LymailleProvider::new(embedder))))
        .map_err(|cause| {
            tracing::error!("embedding : fournisseur non posé après l'essai ({cause})");
            Erreur::App(AppError::InternalError(
                "the embedding provider could not be applied".to_string(),
            ))
        })?;
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /api/v1/admin/embedding` (`Exposes`) : retire le réglage et le fournisseur ; les
/// vecteurs restent en base. Idempotent : aucune ligne n'étant réglée, le retrait réussit
/// quand même (204).
async fn retirer(
    user: AuthUser,
    State(state): State<AppState>,
    Extension(montage): Extension<Arc<Montage>>,
) -> Result<StatusCode, Erreur> {
    use crate::db::entities::app_settings::{Column, Entity};
    use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
    exiger_admin(&state, &user).await?;
    Entity::delete_many()
        .filter(Column::Key.eq(CLE_REGLAGE))
        .exec(&state.auth.db)
        .await?;
    if let Some(service) = montage.service.as_ref() {
        // `set_provider(None)` ne valide rien (la borne ne court que sur `Some`) : le retrait
        // ne peut pas échouer — le repli ne sert que de garde typée.
        service.set_provider(None).map_err(|cause| {
            tracing::error!("embedding : fournisseur non retiré ({cause})");
            Erreur::App(AppError::InternalError(
                "the embedding provider could not be removed".to_string(),
            ))
        })?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// La forme de lecture du réglage [`CLE_REGLAGE`] : absente, présente mais hors forme, ou
/// lue. Les trois cas se distinguent pour la raison de l'état `GET` (`Must`).
enum LectureReglage {
    /// Aucune ligne `embedding_model`.
    Absente,
    /// La ligne existe mais sa valeur JSON n'est pas la forme `{provider, model, dimensions}`.
    Illisible,
    /// La ligne et sa valeur, lues.
    Lu(Reglage),
}

/// Lit la ligne `embedding_model` (`Purpose`). Les routes de ce fichier en sont les seules
/// écrivaines ; la lecture ne valide rien d'autre que la forme.
///
/// # Errors
///
/// [`Erreur::App`] si la base est en panne (l'état `GET` la rend telle quelle — `VNL-DB-006`).
async fn lire_reglage(db: &DatabaseConnection) -> Result<LectureReglage, Erreur> {
    use crate::db::entities::app_settings::{Column, Entity};
    use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
    let ligne = Entity::find()
        .filter(Column::Key.eq(CLE_REGLAGE))
        .one(db)
        .await?;
    Ok(match ligne {
        None => LectureReglage::Absente,
        Some(ligne) => serde_json::from_value(ligne.value)
            .map_or(LectureReglage::Illisible, LectureReglage::Lu),
    })
}

/// Écrit la ligne `embedding_model` : mise à jour si la ligne existe, insertion sinon (la
/// colonne `key` est UNIQUE). N'appelle PAS les hooks de la ressource générique : cette route
/// en est l'écrivain légitime (`Purpose` — la ressource refuse la clé, `VNL-SET-001`).
///
/// # Errors
///
/// [`Erreur::App`] si la base est en panne ou si la valeur n'est pas sérialisable.
async fn ecrire_reglage(db: &DatabaseConnection, reglage: &Reglage) -> Result<(), Erreur> {
    use crate::db::entities::app_settings::{ActiveModel, Column, Entity};
    use sea_orm::{ActiveValue, ColumnTrait, EntityTrait, QueryFilter};
    let valeur = serde_json::to_value(reglage).map_err(|cause| {
        tracing::warn!("embedding : réglage non sérialisable ({cause})");
        Erreur::App(AppError::InternalError(
            "the embedding setting could not be serialized".to_string(),
        ))
    })?;
    let existante = Entity::find()
        .filter(Column::Key.eq(CLE_REGLAGE))
        .one(db)
        .await?;
    match existante {
        Some(ligne) => {
            let actif = ActiveModel {
                id: ActiveValue::Set(ligne.id),
                key: ActiveValue::Unchanged(CLE_REGLAGE.to_string()),
                value: ActiveValue::Set(valeur),
            };
            Entity::update(actif).exec(db).await?;
        }
        None => {
            Entity::insert(ActiveModel {
                id: ActiveValue::NotSet,
                key: ActiveValue::Set(CLE_REGLAGE.to_string()),
                value: ActiveValue::Set(valeur),
            })
            .exec(db)
            .await?;
        }
    }
    Ok(())
}

/// La raison de la recherche dégradée, recalculée à chaque `GET` (`Must`) : raison liée au
/// réglage d'abord (réglage illisible, fournisseur inconnu, définition illisible, secret
/// introuvable), sinon la raison d'extension absente, sinon `None`. La raison ne porte ni clé,
/// ni adresse, ni texte (`Must not`) — les causes techniques sont journalisées, jamais rendues
/// telles quelles quand elles pourraient porter une valeur.
async fn raison_degradation(
    db: &DatabaseConnection,
    montage: &Montage,
    reglage: &LectureReglage,
) -> Option<String> {
    if let LectureReglage::Lu(valeur) = reglage {
        match lire_fournisseur(db, &valeur.provider).await {
            Err(erreur) => return Some(erreur.raison()),
            Ok(None) => {
                return Some(Erreur::FournisseurInconnu(valeur.provider.clone()).raison());
            }
            Ok(Some(moteur)) => {
                if let Err(erreur) = cle_fournisseur(&AppSecretResolver, &moteur) {
                    return Some(erreur.raison());
                }
            }
        }
    }
    if !montage.extension {
        return Some(Erreur::ExtensionIndisponible.raison());
    }
    None
}

/// Le fournisseur nommé `fournisseur`, lu dans `miryad_lymaille_providers` et parsé — `None`
/// si aucune ligne ne le nomme. La colonne JSON `provider` est la source de vérité (même motif
/// que `./api/probes.rs`) ; la cause serde est abandonnée (ses textes pourraient citer une
/// valeur — `Must not`).
///
/// # Errors
///
/// [`Erreur::App`] si la base est en panne ; [`Erreur::EssaiRefuse`] si la définition est
/// illisible.
async fn lire_fournisseur(
    db: &DatabaseConnection,
    fournisseur: &str,
) -> Result<Option<lymaille::Provider>, Erreur> {
    use miryad_core::lymaille::definitions::provider::{Column, Entity};
    use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
    let ligne = Entity::find()
        .filter(Column::Name.eq(fournisseur))
        .one(db)
        .await?;
    let Some(ligne) = ligne else {
        return Ok(None);
    };
    let moteur: lymaille::Provider = serde_json::from_value(ligne.provider).map_err(|_cause| {
        tracing::warn!("embedding : définition de fournisseur illisible");
        Erreur::EssaiRefuse("the embedding provider definition is unreadable".to_string())
    })?;
    Ok(Some(moteur))
}

/// La clé du fournisseur si sa définition en porte une référence, résolue par le magasin de
/// secrets de l'app ; `None` si aucune référence. Le nom de la référence n'est jamais rendu —
/// seule une raison fixe est rendue (`Must not` : ni clé, ni adresse).
fn cle_fournisseur(
    secrets: &AppSecretResolver,
    moteur: &lymaille::Provider,
) -> Result<Option<String>, Erreur> {
    use miryad_core::lymaille::SecretResolver as _;
    let Some(reference) = moteur.auth() else {
        return Ok(None);
    };
    if let Ok(valeur) = secrets.resolve(reference) {
        return Ok(Some(valeur.to_string()));
    }
    // Le nom de la référence est journalisé, jamais sa valeur.
    tracing::warn!("embedding : référence de secret non résolue ({reference})");
    Err(Erreur::EssaiRefuse(
        "the embedding provider secret was not found".to_string(),
    ))
}

/// Construit le fournisseur `fournisseur` pour le modèle `modele` de la dimension annoncée
/// (`Must` : vérifier avant d'enregistrer, par un appel réel — l'appel lui-même est
/// [`essayer`] ; aucune requête réseau ici).
///
/// # Errors
///
/// [`Erreur::FournisseurInconnu`] si le fournisseur ne nomme aucun fournisseur déclaré ;
/// [`Erreur::EssaiRefuse`] si l'annonce n'est pas essayable (bornes de
/// `verifier_fournisseur` de miryad-core, repliées dans `VNL-EMB-002` avec une raison fixe),
/// la définition est illisible ou le secret est introuvable — la raison ne porte aucun secret
/// (`Must not`).
async fn construire_embedder(
    db: &DatabaseConnection,
    secrets: &AppSecretResolver,
    fournisseur: &str,
    modele: &str,
    dimensions: u64,
) -> Result<lymaille::RigEmbedder, Erreur> {
    // Bornes de `verifier_fournisseur` (miryad-core) : le service refuserait après coup un
    // modèle hors plage ou un nom vide/trop long — la `PUT` doit le dire avant l'essai, dans
    // `VNL-EMB-002` (aucun marqueur inventé pour ces cas que `Raises` ne nomme pas).
    let hors_bornes =
        modele.is_empty() || modele.len() > 256 || dimensions == 0 || dimensions > 16_000;
    if hors_bornes {
        return Err(Erreur::EssaiRefuse(
            "the embedding model name or the announced dimensions are out of bounds".to_string(),
        ));
    }
    let Some(moteur) = lire_fournisseur(db, fournisseur).await? else {
        return Err(Erreur::FournisseurInconnu(fournisseur.to_string()));
    };
    let api_key = cle_fournisseur(secrets, &moteur)?;
    let Some(dimensions) = NonZeroUsize::new(usize::try_from(dimensions).unwrap_or(0)) else {
        // Hors de portée : la garde de bornes ci-dessus l'a déjà écarté — garde typée, sans
        // `unwrap`.
        return Err(Erreur::EssaiRefuse(
            "the embedding model name or the announced dimensions are out of bounds".to_string(),
        ));
    };
    let profil = lymaille::EmbeddingProfile::new(
        PROFIL.to_string(),
        fournisseur.to_string(),
        modele.to_string(),
        dimensions,
        LOT_MAX,
        LIMITE_CARACTERES,
    );
    // Le provider TLS que l'hôte pose en production (idempotent) : `rig` refuse de construire
    // son client sans lui — même motif que `./api/probes.rs`.
    miryad_core::lymaille::install_crypto_provider();
    Ok(lymaille::RigEmbedder::new(
        &lymaille::RigEmbedderConfig::new(profil, moteur.address().to_string(), api_key),
    ))
}

/// L'appel réel d'essai (`Must`) : vectorise le texte fixe [`ESSAI`] et rend le signal du
/// modèle — la dimension est comparée par l'embedder lui-même. Les vecteurs rendus sont
/// jetés (`Must not` : aucun texte vectorisé ni vecteur rendu).
///
/// # Errors
///
/// [`Erreur::DimensionInattendue`] citant la dimension rendue, ou [`Erreur::EssaiRefuse`]
/// avec la raison de l'embedder (jamais l'adresse, la clé ni le texte vectorisé — contrat
/// de l'amont).
async fn essayer(embedder: &lymaille::RigEmbedder) -> Result<(), Erreur> {
    use lymaille::Embedder as _;
    embedder
        .embed(&[ESSAI.to_string()])
        .await
        .map(|_vecteurs| ())
        .map_err(|erreur| match erreur.kind() {
            lymaille::EmbedderErrorKind::UnexpectedDimension { received, .. } => {
                Erreur::DimensionInattendue { rendu: received }
            }
            _ => Erreur::EssaiRefuse(erreur.message().to_string()),
        })
}

#[cfg(test)]
mod tests {
    // Tests des Scenarios de `./embedding.sdd` : chaque test porte en commentaire doc le
    // Scenario (ou le point du contrat) dont il dérive. Les cibles d'embedding sont simulées
    // par un serveur local (jurisprudence du faux serveur de `../api/probes.rs` et des tests
    // de `lymaille/src/agents/embedder.rs`).

    use std::sync::Mutex;
    use std::sync::PoisonError;

    use axum::Router;
    use axum::body::Body;
    use axum::extract::State as AxumState;
    use axum::http::{Request, StatusCode, header};
    use axum::response::Response;
    use axum::routing::post;
    use sea_orm_migration::MigratorTrait as _;
    use serde_json::json;
    use tower::ServiceExt;

    use sea_orm::DatabaseConnection;

    use super::*;
    use crate::db::test_support::real_db;

    // ── Fixtures ───────────────────────────────────────────────────────────────────

    /// Ordinateur des schémas de banc créés par ce processus : les deux Scenarios de banc
    /// tournent dans des fils différents d'un même processus, et l'horloge seule ne suffit
    /// pas à les distinguer (voir [`schema_pg_neuf`]).
    static COMPTEUR_SCHEMAS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    /// `AppState` sur la base fournie (même forme que `../api/probes.rs`) — clé de cookies
    /// nulle, comme [`cookie_session`].
    fn etat_sur(db: DatabaseConnection) -> AppState {
        AppState {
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
            feeds: None,
            widgets: crate::widgets::runtime::WidgetRuntime::pour_tests(),
        }
    }

    /// Cookie de session du sujet `sujet` (administrateur si demandé) — même chemin que
    /// `../api/probes.rs` : utilisateur résolu, appartenance au groupe, cookie scellé.
    async fn cookie_session(state: &AppState, sujet: &str, admin: bool) -> String {
        use miryad_core::users::{resolve_user, sync_group_memberships};
        let utilisateur = resolve_user(&state.auth.db, sujet, None)
            .await
            .expect("utilisateur résolu");
        if admin {
            sync_group_memberships(
                &state.auth.db,
                utilisateur.id,
                &[miryad_core::users::ADMIN_GROUP_NAME.to_string()],
            )
            .await
            .expect("groupe admin synchronisé");
        }
        let identite = miryad_core::auth::OidcIdentity {
            id_token: "e30.eyJleHAiOjQxMDI0NDQ4MDB9.signature".to_string(),
            subject: sujet.to_string(),
            email: None,
            preferred_username: None,
        };
        miryad_core::auth::cookie::build_set_cookie(
            &identite,
            &cookie::Key::from(&[0u8; 64]),
            false,
        )
        .split(';')
        .next()
        .expect("cookie avec paire nom=valeur")
        .to_string()
    }

    /// Sème un fournisseur (ligne `miryad_lymaille_providers`, colonne `provider` = la
    /// source de vérité) servant à `adresse`, sans secret — même forme que
    /// `../api/probes.rs`.
    async fn semer_fournisseur(db: &DatabaseConnection, nom: &str, adresse: &str) {
        use miryad_core::lymaille::definitions::provider::{ActiveModel, Entity};
        use sea_orm::ActiveValue::{NotSet, Set};
        use sea_orm::EntityTrait as _;
        let moteur = lymaille::Provider::new(
            nom.to_string(),
            "openai".to_string(),
            adresse.to_string(),
            None,
            lymaille::ProviderLevel::User,
        )
        .expect("des références simples font un fournisseur");
        let actif = ActiveModel {
            id: NotSet,
            name: Set(nom.to_string()),
            kind: Set("openai".to_string()),
            level: Set("user".to_string()),
            provider: Set(serde_json::to_value(&moteur).expect("fournisseur sérialisable")),
            created_at: Set(chrono::Utc::now()),
        };
        Entity::insert(actif)
            .exec(db)
            .await
            .expect("fournisseur semé");
    }

    /// Sème la ligne de réglage `embedding_model` — prémisse d'un Scenario ; les routes de
    /// ce fichier en sont les seules écrivains dans le contrat.
    async fn semer_reglage(db: &DatabaseConnection, valeur: serde_json::Value) {
        use crate::db::entities::app_settings::{ActiveModel, Entity};
        use sea_orm::ActiveValue::{NotSet, Set};
        use sea_orm::EntityTrait as _;
        Entity::insert(ActiveModel {
            id: NotSet,
            key: Set(CLE_REGLAGE.to_string()),
            value: Set(valeur),
        })
        .exec(db)
        .await
        .expect("réglage semé");
    }

    /// La ligne `embedding_model` relue telle quelle, `None` si absente.
    async fn lire_ligne_reglage(db: &DatabaseConnection) -> Option<serde_json::Value> {
        use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
        crate::db::entities::app_settings::Entity::find()
            .filter(crate::db::entities::app_settings::Column::Key.eq(CLE_REGLAGE))
            .one(db)
            .await
            .expect("lecture de la ligne")
            .map(|ligne| ligne.value)
    }

    /// Requête au routeur avec le cookie et le corps donnés ; statut et corps bruts —
    /// même forme que `sonder` de `../api/probes.rs`.
    async fn requeter(
        app: &Router,
        methode: &str,
        uri: &str,
        cookie: Option<&str>,
        corps: Option<&str>,
    ) -> (StatusCode, String) {
        let mut builder = Request::builder().method(methode).uri(uri);
        if let Some(cookie) = cookie {
            builder = builder.header(header::COOKIE, cookie);
        }
        let requete = if let Some(corps) = corps {
            builder
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(corps.to_string()))
                .expect("requête valide")
        } else {
            builder.body(Body::empty()).expect("requête valide")
        };
        let reponse = app
            .clone()
            .oneshot(requete)
            .await
            .expect("le routeur répond");
        let statut = reponse.status();
        let corps = axum::body::to_bytes(reponse.into_body(), usize::MAX)
            .await
            .expect("corps lisible");
        (statut, String::from_utf8_lossy(&corps).into_owned())
    }

    // ── Faux serveur d'embeddings (OpenAI-compatible, `POST <base>/embeddings`) ─────

    /// Comportement du faux serveur : sert un modèle de la dimension donnée (un vecteur
    /// par entrée), ou refuse toute requête (400 — modèle inconnu).
    #[derive(Clone)]
    enum ModeEmbeddings {
        /// Sert un modèle de la dimension donnée.
        Modele {
            /// Dimension des vecteurs rendus.
            dimensions: usize,
        },
        /// Refuse toute requête (400).
        Refus,
    }

    /// Serveur local compatible `OpenAI` — même pattern que le faux fournisseur de
    /// `../api/probes.rs` ; le fil de `rig` (`POST <base>/embeddings`, réponse avec
    /// `usage` exigée par le dialecte) est celui des tests de lymaille.
    struct FauxEmbeddings {
        adresse: String,
        mode: Arc<Mutex<ModeEmbeddings>>,
    }

    impl FauxEmbeddings {
        /// L'adresse de base du fournisseur (elle porte le segment `/v1`).
        fn adresse(&self) -> &str {
            &self.adresse
        }

        /// Bascule le comportement du serveur.
        fn definir(&self, mode: ModeEmbeddings) {
            *self.mode.lock().unwrap_or_else(PoisonError::into_inner) = mode;
        }
    }

    /// Répond une requête d'embeddings selon le mode courant.
    async fn servir_embeddings(
        AxumState(mode): AxumState<Arc<Mutex<ModeEmbeddings>>>,
        Json(corps): Json<serde_json::Value>,
    ) -> Response {
        let mode = mode.lock().unwrap_or_else(PoisonError::into_inner).clone();
        match mode {
            ModeEmbeddings::Modele { dimensions } => {
                let entrees = corps
                    .get("input")
                    .and_then(serde_json::Value::as_array)
                    .map_or(0, Vec::len);
                let donnees: Vec<serde_json::Value> = (0..entrees)
                    .map(|index| {
                        json!({
                            "object": "embedding",
                            "index": index,
                            "embedding": vec![0.1f64; dimensions],
                        })
                    })
                    .collect();
                Json(json!({
                    "object": "list",
                    "model": "faux-modele",
                    "data": donnees,
                    "usage": {"prompt_tokens": 1, "total_tokens": 1},
                }))
                .into_response()
            }
            ModeEmbeddings::Refus => (
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "error": {"message": "unknown model", "type": "invalid_request_error"},
                })),
            )
                .into_response(),
        }
    }

    /// Démarre le faux serveur ; rend son adresse de base (segment `/v1` porté).
    async fn demarrer_faux_embeddings(mode: ModeEmbeddings) -> FauxEmbeddings {
        // Le provider TLS que l'hôte pose en production (idempotent) : `rig` refuse de
        // construire son client sans lui, même pour une adresse `http://`.
        miryad_core::lymaille::install_crypto_provider();
        let ecouteur = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("un port local se lie");
        let adresse = ecouteur
            .local_addr()
            .expect("un listener lié a une adresse");
        let mode = Arc::new(Mutex::new(mode));
        let app = Router::new()
            .route("/v1/embeddings", post(servir_embeddings))
            .with_state(Arc::clone(&mode));
        tokio::spawn(async move {
            axum::serve(ecouteur, app)
                .await
                .expect("le serveur simulé répond");
        });
        FauxEmbeddings {
            adresse: format!("http://{adresse}/v1"),
            mode,
        }
    }

    // ── Scenarios de `./embedding.sdd` ─────────────────────────────────────────────

    /// Scenario « démarrer sans pgvector » : une base sans l'extension (ici sqlite —
    /// `ensure_vector_schema` rend `false` sans requête, le service n'est pas construit) ;
    /// l'application démarre, `GET` rend `extension: false` et `PUT` répond `VNL-EMB-004`.
    #[tokio::test]
    async fn scenario_demarrer_sans_pgvector() {
        let db = real_db().await;
        let montage = super::monter(db.clone(), &AppSecretResolver).await;
        assert!(
            !montage.extension,
            "sqlite : pas d'extension vector, le montage rend rien"
        );
        let state = etat_sur(db);
        let admin = cookie_session(&state, "admin-sans-pgvector", true).await;
        let app = super::router(montage).with_state(state);

        // `GET` rend `extension: false` ; la raison de la dégradation est dans `error`.
        let (statut, corps) =
            requeter(&app, "GET", "/api/v1/admin/embedding", Some(&admin), None).await;
        assert_eq!(statut, StatusCode::OK, "l'état est servi");
        let corps: serde_json::Value = serde_json::from_str(&corps).expect("corps JSON");
        assert_eq!(corps["extension"], json!(false), "extension absente");
        assert!(corps["setting"].is_null(), "aucun réglage semé");
        assert!(
            corps["error"]
                .as_str()
                .is_some_and(|raison| !raison.is_empty()),
            "la raison de la dégradation est dans `error` : {corps}"
        );
        assert_eq!(
            corps["pending"],
            json!(0),
            "aucun service, aucun travail compté"
        );

        // `PUT` répond `VNL-EMB-004` (409).
        let corps_put =
            json!({"provider": "fournisseur", "model": "modele", "dimensions": 768}).to_string();
        let (statut, rendu) = requeter(
            &app,
            "PUT",
            "/api/v1/admin/embedding",
            Some(&admin),
            Some(&corps_put),
        )
        .await;
        assert_eq!(statut, StatusCode::CONFLICT, "extension absente : 409");
        assert!(
            rendu.contains("VNL-EMB-004"),
            "le marqueur est rendu : {rendu}"
        );
    }

    /// Scenario « fournisseur disparu » : un réglage dont le fournisseur a été supprimé ;
    /// l'application démarre (`monter` est infaillible — `Must`) et `error` le dit (le
    /// fournisseur disparu est nommé).
    #[tokio::test]
    async fn scenario_fournisseur_disparu() {
        let db = real_db().await;
        semer_reglage(
            &db,
            json!({"provider": "fournisseur-supprime", "model": "modele", "dimensions": 768}),
        )
        .await;
        let montage = super::monter(db.clone(), &AppSecretResolver).await;
        let state = etat_sur(db);
        let admin = cookie_session(&state, "admin-fournisseur-disparu", true).await;
        let app = super::router(montage).with_state(state);

        let (statut, corps) =
            requeter(&app, "GET", "/api/v1/admin/embedding", Some(&admin), None).await;
        assert_eq!(
            statut,
            StatusCode::OK,
            "l'application démarre et l'état est servi"
        );
        let corps: serde_json::Value = serde_json::from_str(&corps).expect("corps JSON");
        assert!(
            corps["error"]
                .as_str()
                .is_some_and(|raison| raison.contains("fournisseur-supprime")),
            "`error` dit le fournisseur disparu : {corps}"
        );
        assert_eq!(
            corps["setting"]["provider"],
            json!("fournisseur-supprime"),
            "le réglage est toujours rendu"
        );
    }

    /// Scenario « réservé aux administrateurs » : un utilisateur ordinaire appelle l'une
    /// des trois routes → 403 (`Must`).
    #[tokio::test]
    async fn scenario_reserve_aux_administrateurs() {
        let db = real_db().await;
        let montage = super::monter(db.clone(), &AppSecretResolver).await;
        let state = etat_sur(db);
        let ordinaire = cookie_session(&state, "ordinaire", false).await;
        let app = super::router(montage).with_state(state);
        let corps =
            json!({"provider": "fournisseur", "model": "modele", "dimensions": 768}).to_string();

        for methode in ["GET", "PUT", "DELETE"] {
            let (statut, _corps) = requeter(
                &app,
                methode,
                "/api/v1/admin/embedding",
                Some(&ordinaire),
                Some(&corps),
            )
            .await;
            assert_eq!(
                statut,
                StatusCode::FORBIDDEN,
                "{methode} réservée aux administrateurs"
            );
        }
    }

    /// Scenario « enregistrer un modèle » — banc PostgreSQL (`#[ignore]`) : un fournisseur
    /// qui sert un modèle de dimension 768 ; `PUT` avec 768 → le réglage est écrit et le
    /// fournisseur remplacé sans redémarrage ; `pending` compte le travail restant.
    /// `EmbeddingService` est PostgreSQL uniquement (`MRD-EMBEDDING-005`) et les colonnes
    /// vectorielles viennent de `ensure_vector_schema` : sqlite ne sait pas les poser.
    /// Banc : `MIRYAD_TEST_PG_URL=postgres://… cargo test -p vanyline-app --bin
    /// vanyline-app -- --ignored` (base portant l'extension `vector`).
    #[tokio::test]
    #[ignore = "exige PostgreSQL réel (MIRYAD_TEST_PG_URL) portant l'extension vector : le \
                service d'embedding est PostgreSQL uniquement ; banc : MIRYAD_TEST_PG_URL=postgres://… \
                cargo test -p vanyline-app --bin vanyline-app -- --ignored"]
    async fn scenario_enregistrer_un_modele() {
        let Some(banc) = banc_embedding(ModeEmbeddings::Modele { dimensions: 768 }).await else {
            saut_trace("enregistrer un modèle");
            return;
        };
        let db = &banc.db;
        assert!(
            banc.montage.service.is_some(),
            "le service est construit sur PostgreSQL avec l'extension"
        );
        let state = etat_sur(db.clone());
        let admin = cookie_session(&state, "admin-embedding", true).await;
        let app = super::router(Arc::clone(&banc.montage)).with_state(state);

        // When `PUT` avec 768 …
        let corps =
            json!({"provider": "fournisseur-essai", "model": "modele-768", "dimensions": 768})
                .to_string();
        let (statut, _corps) = requeter(
            &app,
            "PUT",
            "/api/v1/admin/embedding",
            Some(&admin),
            Some(&corps),
        )
        .await;
        assert_eq!(
            statut,
            StatusCode::NO_CONTENT,
            "l'enregistrement réussit après l'essai"
        );

        // … then le réglage est écrit …
        let reglage = lire_ligne_reglage(db).await.expect("la ligne est écrite");
        assert_eq!(reglage["provider"], json!("fournisseur-essai"));
        assert_eq!(reglage["model"], json!("modele-768"));
        assert_eq!(reglage["dimensions"], json!(768));

        // … et le fournisseur remplacé sans redémarrage.
        assert!(
            banc.montage
                .service
                .as_ref()
                .is_some_and(miryad_core::embedding::EmbeddingService::has_provider),
            "le fournisseur est remplacé sans redémarrage"
        );

        // `pending` compte le travail restant : une entrée de flux à vectoriser.
        inserer_entree_flux(db).await;
        let (statut, corps_get) =
            requeter(&app, "GET", "/api/v1/admin/embedding", Some(&admin), None).await;
        assert_eq!(statut, StatusCode::OK);
        let corps: serde_json::Value = serde_json::from_str(&corps_get).expect("corps JSON");
        assert_eq!(corps["extension"], json!(true));
        assert!(
            corps["error"].is_null(),
            "aucune raison de dégradation : {corps}"
        );
        assert_eq!(
            corps["pending"],
            json!(1),
            "une entrée de flux à vectoriser"
        );
    }

    /// Scenario « refus à l'essai » — banc PostgreSQL (`#[ignore]`) : un modèle inconnu
    /// puis une dimension annoncée de 512 pour un modèle qui rend 768 → `VNL-EMB-002` puis
    /// `VNL-EMB-003` citant 768 ; le réglage et le fournisseur précédents restent.
    #[tokio::test]
    #[ignore = "exige PostgreSQL réel (MIRYAD_TEST_PG_URL) portant l'extension vector : le \
                service d'embedding est PostgreSQL uniquement ; banc : MIRYAD_TEST_PG_URL=postgres://… \
                cargo test -p vanyline-app --bin vanyline-app -- --ignored"]
    async fn scenario_refus_a_essai() {
        let Some(banc) = banc_embedding(ModeEmbeddings::Refus).await else {
            saut_trace("refus à l'essai");
            return;
        };
        let db = &banc.db;
        let state = etat_sur(db.clone());
        let admin = cookie_session(&state, "admin-refus", true).await;
        let app = super::router(Arc::clone(&banc.montage)).with_state(state);

        // Un modèle inconnu : le service refuse (400) → `VNL-EMB-002`, rien n'est écrit,
        // la raison ne porte ni l'adresse ni la clé.
        let corps =
            json!({"provider": "fournisseur-essai", "model": "modele-inconnu", "dimensions": 768})
                .to_string();
        let (statut, rendu) = requeter(
            &app,
            "PUT",
            "/api/v1/admin/embedding",
            Some(&admin),
            Some(&corps),
        )
        .await;
        assert_eq!(
            statut,
            StatusCode::UNPROCESSABLE_ENTITY,
            "essai refusé : 422"
        );
        assert!(
            rendu.contains("VNL-EMB-002"),
            "le marqueur est rendu : {rendu}"
        );
        assert!(
            !rendu.contains("127.0.0.1"),
            "l'adresse ne doit pas paraître : {rendu}"
        );
        assert!(
            lire_ligne_reglage(db).await.is_none(),
            "le réglage n'est pas écrit"
        );

        // Un premier enregistrement valide (768) établit le réglage et le fournisseur
        // « précédents » du Scenario.
        banc.faux
            .definir(ModeEmbeddings::Modele { dimensions: 768 });
        let corps =
            json!({"provider": "fournisseur-essai", "model": "modele-768", "dimensions": 768})
                .to_string();
        let (statut, _corps) = requeter(
            &app,
            "PUT",
            "/api/v1/admin/embedding",
            Some(&admin),
            Some(&corps),
        )
        .await;
        assert_eq!(
            statut,
            StatusCode::NO_CONTENT,
            "l'enregistrement valide réussit"
        );

        // Une dimension annoncée de 512 pour un modèle qui rend 768 : `VNL-EMB-003` citant
        // 768.
        let corps =
            json!({"provider": "fournisseur-essai", "model": "modele-768", "dimensions": 512})
                .to_string();
        let (statut, rendu) = requeter(
            &app,
            "PUT",
            "/api/v1/admin/embedding",
            Some(&admin),
            Some(&corps),
        )
        .await;
        assert_eq!(
            statut,
            StatusCode::UNPROCESSABLE_ENTITY,
            "dimension inattendue : 422"
        );
        assert!(
            rendu.contains("VNL-EMB-003") && rendu.contains("768"),
            "la dimension rendue est dite : {rendu}"
        );

        // Le réglage et le fournisseur précédents restent.
        let reglage = lire_ligne_reglage(db)
            .await
            .expect("le réglage précédent reste");
        assert_eq!(
            reglage["dimensions"],
            json!(768),
            "le réglage précédent reste"
        );
        assert!(
            banc.montage
                .service
                .as_ref()
                .is_some_and(miryad_core::embedding::EmbeddingService::has_provider),
            "le fournisseur précédent reste"
        );
    }

    /// Scenario « l'existant est vectorisé sans intervention » — banc PostgreSQL
    /// (`#[ignore]`) : `pgvector` installée, un modèle enregistré et des entrées de flux
    /// sans vecteur ; quand la tâche de fond passe, `pending` vaut 0, sans redémarrage ni
    /// Restate (`Must` « Réconciliation », FR-2 AC-2).
    #[tokio::test]
    #[ignore = "exige PostgreSQL réel (MIRYAD_TEST_PG_URL) portant l'extension vector : le \
                service d'embedding est PostgreSQL uniquement ; banc : MIRYAD_TEST_PG_URL=postgres://… \
                cargo test -p vanyline-app --bin vanyline-app -- --ignored"]
    async fn scenario_l_existant_est_vectorise_sans_intervention() {
        let Some(banc) = banc_embedding(ModeEmbeddings::Modele { dimensions: 768 }).await else {
            saut_trace("l'existant est vectorisé sans intervention");
            return;
        };
        let db = &banc.db;
        let state = etat_sur(db.clone());
        let admin = cookie_session(&state, "admin-reconciliation", true).await;
        let app = super::router(Arc::clone(&banc.montage)).with_state(state);
        let service = banc
            .montage
            .service
            .as_ref()
            .expect("le service est construit sur le banc");

        // Un modèle enregistré : `PUT` avec 768 — le fournisseur est posé sans redémarrage.
        let corps =
            json!({"provider": "fournisseur-essai", "model": "modele-768", "dimensions": 768})
                .to_string();
        let (statut, _corps) = requeter(
            &app,
            "PUT",
            "/api/v1/admin/embedding",
            Some(&admin),
            Some(&corps),
        )
        .await;
        assert_eq!(statut, StatusCode::NO_CONTENT, "le modèle s'enregistre");

        // Des entrées de flux sans vecteur : le travail restant est bien là avant la tâche.
        inserer_entree_flux(db).await;
        let compte = service.pending().await.expect("le compte aboutit");
        let total: u64 = compte
            .iter()
            .fold(0u64, |acc, (_, nombre)| acc.saturating_add(*nombre));
        assert_eq!(total, 1, "une entrée de flux à vectoriser avant la tâche");

        // When la tâche de fond passe — intervalle COURT injecté (`Must` : injectable pour
        // les tests) ; ni redémarrage, ni Restate n'interviennent entre les deux mesures.
        let tache =
            super::lancer_reconciliation(&banc.montage, std::time::Duration::from_millis(50))
                .expect("avec un service, la tâche de fond est lancée");
        let rendu = tokio::time::timeout(std::time::Duration::from_secs(20), async {
            loop {
                let compte = service.pending().await.expect("le compte aboutit");
                let total: u64 = compte
                    .iter()
                    .fold(0u64, |acc, (_, nombre)| acc.saturating_add(*nombre));
                if total == 0 {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        })
        .await;
        tache.abort();
        assert!(
            rendu.is_ok(),
            "la tâche de fond vectorise l'existant : `pending` doit tomber à 0 sans \
             redémarrage ni Restate"
        );
    }

    /// Scenario « les agents cherchent par le sens » (`./embedding.sdd`, `Must`
    /// « Recherche ») : le service monté est passé à l'assemblage des sessions, au
    /// sous-agent de workflow et au module d'hôte `project_feeds` — chacune de ces
    /// dépendances le porte ; sans `pgvector`, aucune ne le porte. Le service « avec
    /// `pgvector` » est construit EXACTEMENT comme au montage (`monter` : cibles des
    /// entrées de flux et des `Memory` enregistrées) sur une connexion PostgreSQL
    /// fictive — `EmbeddingService` est PostgreSQL uniquement, et ni la construction ni
    /// l'enregistrement des cibles n'émettent de requête (témoin mock de miryad-core,
    /// `feeds/host.rs`). La moitié « sans `pgvector` » tourne sur la base réelle :
    /// `monter` n'y construit aucun service. La vérification du module `project_feeds`
    /// est comportementale et passe par le MÊME chemin que la production (assemblage →
    /// registre → `functions`) : sans le service, `search` rend « search unavailable »
    /// AVANT toute E/S ; avec, le garde est franchi puis la recherche échoue en base —
    /// le service fictif n'aboutit à aucune requête.
    ///
    /// Le pont des fonctions d'hôte (`vynil_core::rt::block_on`) exige un runtime
    /// multi-thread — même flavor que `../workflow/steps/rhai.rs`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn scenario_les_agents_cherchent_par_le_sens() {
        // ── Sans pgvector (sqlite) : `monter` ne construit aucun service, donc
        //    AUCUNE des trois dépendances n'en porte. ─────────────────────────────
        let db = real_db().await;
        let montage = super::monter(db.clone(), &AppSecretResolver).await;
        assert!(
            montage.service.is_none(),
            "sqlite : pas de service d'embedding"
        );
        let sans_service = montage.service.clone();

        let deps = crate::sessions::deps_assemblage_des_sessions(
            None,
            db.clone(),
            Some(etat_sur(db.clone())),
            sans_service.clone(),
        )
        .expect("les dépendances d'assemblage se montent");
        assert!(
            deps.embedding.is_none(),
            "sans `pgvector`, l'assemblage des sessions ne porte aucun service"
        );
        let sous_agent =
            crate::workflow::runtime::sous_agent_deps(db.clone(), None, sans_service.clone());
        assert!(
            sous_agent.embedding.is_none(),
            "sans `pgvector`, le sous-agent de workflow ne porte aucun service"
        );
        let erreur = appeler_search(&deps.host_modules, "recherche")
            .expect_err("sans `pgvector`, la recherche est indisponible");
        assert!(
            erreur.message().contains("search unavailable"),
            "le module monté sans service la dit AVANT toute E/S : {}",
            erreur.message()
        );

        // ── Avec le service monté : chacune des trois dépendances le porte. ──────
        let fictif = sea_orm::MockDatabase::new(sea_orm::DbBackend::Postgres).into_connection();
        let service = miryad_core::embedding::EmbeddingService::new(fictif)
            .and_then(miryad_core::feeds::register_feed_entries)
            .and_then(miryad_core::lymaille::store::register_lymaille_memories)
            .expect("le service se construit comme au montage (`monter`)");

        let deps = crate::sessions::deps_assemblage_des_sessions(
            None,
            db.clone(),
            Some(etat_sur(db.clone())),
            Some(service.clone()),
        )
        .expect("les dépendances d'assemblage se montent");
        assert!(
            deps.embedding.is_some(),
            "l'assemblage des sessions porte le service d'embedding"
        );
        let sous_agent =
            crate::workflow::runtime::sous_agent_deps(db.clone(), None, Some(service.clone()));
        assert!(
            sous_agent.embedding.is_some(),
            "le sous-agent de workflow porte le service d'embedding"
        );
        let erreur = appeler_search(&deps.host_modules, "recherche")
            .expect_err("la recherche échoue en base : le service fictif n'aboutit à aucune requête");
        assert!(
            !erreur.message().contains("search unavailable"),
            "le service monté voyage jusqu'au module — le garde est franchi : {}",
            erreur.message()
        );
        assert!(
            erreur.message().contains("operation failed"),
            "l'échec de base rend le message fixe, jamais une trace interne : {}",
            erreur.message()
        );
    }

    /// Appelle `search(#{ query })` du module `project_feeds` monté dans `modules` — le
    /// chemin de production (registre → [`HostModule::functions`]) — et rend le résultat
    /// brut de l'appel. Le `query` est valide : l'extracteur passe, c'est le worker qui
    /// parle (map vide → `VNL-APP-FDS-001` AVANT le garde « sans service », rien à voir
    /// avec le voyage du service).
    fn appeler_search(
        modules: &miryad_core::lymaille::host_module::HostModules,
        requete: &str,
    ) -> Result<rhai::Dynamic, miryad_core::lymaille::host_module::HostCallError> {
        use miryad_core::lymaille::host_module::HostCall;
        use miryad_core::lymaille::host_module::HostModule as _;
        use rhai::Dynamic;
        use rhai::Map;

        let module = modules
            .get(crate::sessions::feeds_module::FEEDS_MODULE)
            .expect("le module d'hôte `project_feeds` est monté");
        let search = module
            .functions(&HostCall::new("sub-alice"))
            .into_iter()
            .find(|fonction| fonction.name == "search")
            .expect("`search` est l'une des cinq fonctions du module");
        let mut map = Map::new();
        map.insert("query".into(), Dynamic::from(requete.to_string()));
        let mut arguments = [Dynamic::from(map)];
        (search.call)(&mut arguments[..])
    }

    /// `VNL-SET-001` (`Purpose` de `./embedding.sdd`) : la ressource générique
    /// `app-settings` refuse la clé `embedding_model` — le réglage n'est écrit que par les
    /// routes de ce fichier, après essai. Verrou de non-régression du comportement
    /// existant de `../db/entities/app_settings.rs` (seule clé connue : `default_profile`) :
    /// ce test passe d'emblée, c'est son rôle.
    #[tokio::test]
    async fn app_settings_refuse_la_cle_embedding_model() {
        use crate::db::entities::app_settings::{ActiveModel, Entity};
        use miryad_core::auth::AuthPrincipal;
        use miryad_core::auth::PrincipalSource;
        use miryad_core::resource::MiryadResource as _;
        use sea_orm::ActiveValue;

        // Connexion factice : les hooks testés n'effectuent aucune requête (même motif que
        // les tests de `../db/entities/app_settings.rs`).
        let db = sea_orm::MockDatabase::new(sea_orm::DbBackend::Sqlite).into_connection();
        let principal = AuthPrincipal {
            subject: "admin".to_string(),
            email: None,
            preferred_username: None,
            source: PrincipalSource::ApiToken { token_id: 1 },
        };
        let actif = ActiveModel {
            id: ActiveValue::NotSet,
            key: ActiveValue::Set(CLE_REGLAGE.to_string()),
            value: ActiveValue::Set(json!({"provider": "p", "model": "m", "dimensions": 768})),
        };
        let erreur = Entity::before_create(&db, actif, &principal)
            .await
            .expect_err("la clé embedding_model doit être refusée par la ressource générique");
        assert_eq!(erreur.code.as_deref(), Some("VNL-SET-001"));
    }

    // ── Compléments vérifiables sans PostgreSQL ────────────────────────────────────

    /// Partie du Scenario « enregistrer un modèle » vérifiable sans PostgreSQL : un
    /// fournisseur qui sert un modèle de la dimension annoncée (768) passe l'essai réel
    /// (`Must`). Le Scenario entier (réglage écrit, fournisseur remplacé, `pending`) est le
    /// test de banc `#[ignore]` ci-dessus.
    #[tokio::test]
    async fn essai_modele_valide_passe() {
        let faux = demarrer_faux_embeddings(ModeEmbeddings::Modele { dimensions: 768 }).await;
        let db = real_db().await;
        semer_fournisseur(&db, "fournisseur-essai", faux.adresse()).await;
        let embedder = super::construire_embedder(
            &db,
            &AppSecretResolver,
            "fournisseur-essai",
            "modele-768",
            768,
        )
        .await
        .expect("le fournisseur se matérialise");
        super::essayer(&embedder)
            .await
            .expect("le modèle répond la dimension annoncée");
    }

    /// Partie du Scenario « refus à l'essai » vérifiable sans PostgreSQL : un modèle
    /// inconnu → `VNL-EMB-002` ; une dimension annoncée de 512 pour un modèle qui rend 768
    /// → `VNL-EMB-003` citant 768. Le Scenario entier (le réglage et le fournisseur
    /// précédents restent) est le test de banc `#[ignore]` ci-dessus.
    #[tokio::test]
    async fn essai_modele_inconnu_et_dimension_inattendue() {
        let faux = demarrer_faux_embeddings(ModeEmbeddings::Refus).await;
        let db = real_db().await;
        semer_fournisseur(&db, "fournisseur-essai", faux.adresse()).await;

        // Un modèle inconnu : le service refuse (400) → `VNL-EMB-002`, la raison ne porte
        // ni l'adresse ni la clé.
        let embedder = super::construire_embedder(
            &db,
            &AppSecretResolver,
            "fournisseur-essai",
            "modele-inconnu",
            768,
        )
        .await
        .expect("le fournisseur se matérialise");
        let erreur = super::essayer(&embedder)
            .await
            .expect_err("l'essai doit être refusé");
        let reponse = erreur.into_response();
        assert_eq!(reponse.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let corps = axum::body::to_bytes(reponse.into_body(), usize::MAX)
            .await
            .expect("corps lisible");
        let corps = String::from_utf8_lossy(&corps).into_owned();
        assert!(
            corps.contains("VNL-EMB-002"),
            "le marqueur est rendu : {corps}"
        );
        assert!(
            !corps.contains("127.0.0.1"),
            "l'adresse ne doit pas paraître : {corps}"
        );

        // Une dimension annoncée de 512 pour un modèle qui rend 768 : `VNL-EMB-003` citant
        // 768.
        faux.definir(ModeEmbeddings::Modele { dimensions: 768 });
        let embedder = super::construire_embedder(
            &db,
            &AppSecretResolver,
            "fournisseur-essai",
            "modele-768",
            512,
        )
        .await
        .expect("le fournisseur se matérialise");
        let erreur = super::essayer(&embedder)
            .await
            .expect_err("la dimension doit être refusée");
        let reponse = erreur.into_response();
        assert_eq!(reponse.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let corps = axum::body::to_bytes(reponse.into_body(), usize::MAX)
            .await
            .expect("corps lisible");
        let corps = String::from_utf8_lossy(&corps).into_owned();
        assert!(
            corps.contains("VNL-EMB-003") && corps.contains("768"),
            "la dimension rendue est dite : {corps}"
        );
    }

    /// `Must` « Réconciliation » : la tâche de fond n'est lancée QUE quand le service
    /// existe — sur sqlite (pas d'extension `vector`), `monter` ne construit pas de service
    /// et aucune tâche n'est lancée.
    #[tokio::test]
    async fn reconciliation_sans_service_ne_lance_rien() {
        let db = real_db().await;
        let montage = super::monter(db, &AppSecretResolver).await;
        assert!(
            montage.service.is_none(),
            "sqlite : pas de service d'embedding"
        );
        assert!(
            super::lancer_reconciliation(&montage, std::time::Duration::from_millis(10)).is_none(),
            "sans service, aucune tâche de fond de réconciliation"
        );
    }

    /// Couverture `Exposes` au-delà des Scenarios : `DELETE` retire le réglage et le
    /// fournisseur ; les vecteurs restent en base (rien de vectorisé ici à vérifier —
    /// sqlite n'a pas de colonnes vectorielles).
    #[tokio::test]
    async fn delete_retire_le_reglage() {
        let db = real_db().await;
        semer_reglage(
            &db,
            json!({"provider": "fournisseur", "model": "modele", "dimensions": 768}),
        )
        .await;
        let montage = super::monter(db.clone(), &AppSecretResolver).await;
        let state = etat_sur(db.clone());
        let admin = cookie_session(&state, "admin-delete", true).await;
        let app = super::router(montage).with_state(state);

        let (statut, _corps) = requeter(
            &app,
            "DELETE",
            "/api/v1/admin/embedding",
            Some(&admin),
            None,
        )
        .await;
        assert_eq!(statut, StatusCode::NO_CONTENT, "le retrait réussit");
        assert!(
            lire_ligne_reglage(&db).await.is_none(),
            "la ligne de réglage est retirée"
        );

        let (statut, corps) =
            requeter(&app, "GET", "/api/v1/admin/embedding", Some(&admin), None).await;
        assert_eq!(statut, StatusCode::OK);
        let corps: serde_json::Value = serde_json::from_str(&corps).expect("corps JSON");
        assert!(corps["setting"].is_null(), "le réglage n'est plus rendu");
    }

    // ── Banc PostgreSQL (`#[ignore]`, même convention que `../notifications.rs`) ────

    /// Variable portant l'URL PostgreSQL de test (jamais affichée — elle porte un mot de
    /// passe).
    const PG_URL_VAR: &str = "MIRYAD_TEST_PG_URL";

    /// URL PostgreSQL de test, si posée et non vide.
    fn pg_url() -> Option<String> {
        std::env::var(PG_URL_VAR)
            .ok()
            .filter(|valeur| !valeur.is_empty())
    }

    /// Les messages d'échec ne contiennent jamais l'URL (elle porte un mot de passe).
    fn scrub_url(texte: &str, url: &str) -> String {
        texte.replace(url, "<url>")
    }

    /// Saut tracé d'un Scenario de banc sans `MIRYAD_TEST_PG_URL` — même convention que
    /// `../notifications.rs` (le test est `#[ignore]` ; ce corps ne tourne que sous
    /// `--ignored`).
    #[allow(clippy::print_stderr)] // convention des bancs `#[ignore]` de la crate (`../notifications.rs`)
    fn saut_trace(scenario: &str) {
        eprintln!(
            "scénario « {scenario} » sauté : {PG_URL_VAR} absente — PostgreSQL réel portant \
             l'extension vector requis"
        );
    }

    /// Le banc des deux Scenarios d'embedding : schéma jetable migré (miryad-core puis app),
    /// faux serveur d'embeddings, fournisseur `fournisseur-essai` semé sur son adresse et
    /// montage construit sur cette base.
    struct BancEmbedding {
        /// La base du banc.
        db: DatabaseConnection,
        /// Le montage construit sur cette base.
        montage: Arc<Montage>,
        /// Le faux serveur d'embeddings adressé par le fournisseur semé.
        faux: FauxEmbeddings,
    }

    /// Monte le [`BancEmbedding`] dans l'état demandé du faux serveur. `None` quand
    /// `MIRYAD_TEST_PG_URL` est absente — le Scenario est alors tracé comme sauté par
    /// l'appelant (convention des bancs `#[ignore]` de la crate). La prémise « base portant
    /// l'extension `vector` » est vérifiée par [`schema_pg_neuf`].
    async fn banc_embedding(mode: ModeEmbeddings) -> Option<BancEmbedding> {
        let url = pg_url()?;
        let db = schema_pg_neuf(&url).await;
        miryad_core::migration::Migrator::up(&db, None)
            .await
            .unwrap_or_else(|erreur| {
                panic!(
                    "migrations miryad-core sur le schéma de test : {}",
                    scrub_url(&erreur.to_string(), &url)
                )
            });
        crate::migration::Migrator::up(&db, None)
            .await
            .unwrap_or_else(|erreur| {
                panic!(
                    "migrations app sur le schéma de test : {}",
                    scrub_url(&erreur.to_string(), &url)
                )
            });
        let faux = demarrer_faux_embeddings(mode).await;
        semer_fournisseur(&db, "fournisseur-essai", faux.adresse()).await;
        let montage = super::monter(db.clone(), &AppSecretResolver).await;
        assert!(
            montage.extension,
            "le banc doit porter l'extension vector (MIRYAD_TEST_PG_URL)"
        );
        Some(BancEmbedding { db, montage, faux })
    }

    /// Un schéma PostgreSQL neuf — `search_path` « <schéma>,public » : l'extension `vector`
    /// du banc vit dans `public` (même patron que les bancs de
    /// `miryad-core/src/migration/mod.rs`).
    async fn schema_pg_neuf(url: &str) -> DatabaseConnection {
        use sea_orm::ConnectOptions;
        use sea_orm::ConnectionTrait as _;
        use sea_orm::Statement;
        let amorcage = sea_orm::Database::connect(url)
            .await
            .unwrap_or_else(|erreur| {
                panic!(
                    "connexion PostgreSQL impossible : {}",
                    scrub_url(&erreur.to_string(), url)
                )
            });
        // Nom unique par appel : `process::id()` est partagé par les fils du banc et
        // l'horloge ne rend pas deux instants distincts à deux appels rapprochés
        // (granularité de la mise à jour du temps) — sans [`COMPTEUR_SCHEMAS`], deux
        // Scenarios lancés ensemble créaient le MÊME schéma et se marchaient sur la
        // contrainte `pg_namespace_nspname_index`.
        let unique = COMPTEUR_SCHEMAS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let maintenant = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duree| duree.as_nanos());
        let schema = format!(
            "t_vnl_emb_{:x}_{maintenant:x}_{unique:x}",
            std::process::id()
        );
        amorcage
            .execute_unprepared(&format!("CREATE SCHEMA \"{schema}\""))
            .await
            .unwrap_or_else(|erreur| {
                panic!(
                    "création du schéma de test impossible : {}",
                    scrub_url(&erreur.to_string(), url)
                )
            });
        amorcage.close().await.expect("fermeture de l'amorçage");
        let mut options = ConnectOptions::new(url.to_string());
        options.set_schema_search_path(format!("{schema},public"));
        let db = sea_orm::Database::connect(options)
            .await
            .unwrap_or_else(|erreur| {
                panic!(
                    "pool sur le schéma de test impossible : {}",
                    scrub_url(&erreur.to_string(), url)
                )
            });
        // Prémise vérifiée du banc : le type `vector` se résout depuis le `search_path` de ce
        // test. Il vit dans `public` — laissé au premier schéma de test créé (ce qu'il fait
        // quand l'extension manque), il serait INVISIBLE aux schémas suivants, dont les
        // colonnes vectorielles non qualifiées échoueraient (`ensure_vector_schema` rend
        // alors `false` et les deux Scenarios tombent sur une assertion opaque).
        let resolvable = db
            .query_one_raw(Statement::from_string(
                db.get_database_backend(),
                "SELECT 1 FROM pg_type t JOIN pg_namespace n ON n.oid = t.typnamespace \
                 WHERE t.typname = 'vector' \
                   AND n.nspname = ANY (current_schemas(false))"
                    .to_owned(),
            ))
            .await
            .expect("la sonde du type vector réussit");
        assert!(
            resolvable.is_some(),
            "le banc MIRYAD_TEST_PG_URL doit porter l'extension vector installée dans un schéma \
             du search_path de test (typiquement `public`) : CREATE EXTENSION vector"
        );
        db
    }

    /// Une entrée de flux posée après le `up` complet (pas de clé étrangère sur `feed_id` —
    /// même patron que les bancs de `miryad-core/src/migration/mod.rs`) : elle compte dans
    /// `pending` (`embedding_stale` vaut `true` par défaut).
    async fn inserer_entree_flux(db: &DatabaseConnection) {
        use sea_orm::ConnectionTrait as _;
        db.execute_unprepared(
            "INSERT INTO miryad_feeds_entries (feed_id, identity, fetched_at, title, summary, \
             content, author) \
             VALUES (1, 'urn:uuid:vanyline-embedding', '2026-12-27T00:00:00Z', 'Titre', \
             'Résumé', 'Contenu', 'Auteure')",
        )
        .await
        .expect("l'entrée de flux se pose");
    }
}
