//! Routes REST des choix d'agents de l'utilisateur — contrat : `./agent_choices.sdd`
//! (`dsd/app/sessions.md#FR-17`, `FR-18`). Sous le routeur `/api` : lecture des choix,
//! inscription ou retrait d'un choix, et agent effectif d'un contexte.
//!
//! [`effective`] est la résolution réutilisable par l'hôte lymaille (`allows_agent`,
//! `../sessions/host.sdd`) ; les routes ne font que la cable sur l'état de l'app.
//!
//! Le routage est monté par `./mod.rs`.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::Query;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::response::Response;
use sea_orm::ActiveModelTrait as _;
use sea_orm::ActiveValue::NotSet;
use sea_orm::ActiveValue::Set;
use sea_orm::ColumnTrait;
use sea_orm::DatabaseConnection;
use sea_orm::EntityTrait;
use sea_orm::QueryFilter;
use serde::Deserialize;
use serde::Serialize;
use serde_json::json;

use lymaille::AgentKind;
use lymaille::AgentStore;
use lymaille::ContextType;
use miryad_core::auth::AuthUser;
use miryad_core::lymaille::LymailleStores;
use miryad_core::lymaille::definitions;
use miryad_core::lymaille::identity::{IdKind, classify};

use crate::AppState;
use crate::db::entities;
use crate::error::AppError;
use crate::sessions::catalog::{G_CONFIG, G_HOME, G_PROJECT, G_SANDBOX};

/// Préfixe des identifiants de contexte projet (`../sessions/host.sdd`) : forme
/// contractuelle, reproduite localement — le parseur de l'hôte vit dans un module privé et
/// l'alternative (étendre le `pub(crate) use host::{…}` de `../sessions/mod.rs`) sortirait
/// du périmètre de cette spec. Un nom invalide ne correspond à aucun choix écrit (le `PUT`
/// valide le projet) et tombe sur le défaut : la validation DNS de l'hôte n'est pas
/// requise ici.
const PROJECT_PREFIX: &str = "H_project_";
/// Préfixe des identifiants de contexte sandbox (`../sessions/host.sdd`), même remarque.
const SANDBOX_PREFIX: &str = "H_sandbox_";

/// Le nom du projet du contexte `H_project_<p>`, `None` sinon.
fn projet_du_contexte(contexte: &str) -> Option<String> {
    contexte
        .strip_prefix(PROJECT_PREFIX)
        .filter(|nom| !nom.is_empty())
        .map(str::to_string)
}

/// `(owner, cr_name)` du contexte `H_sandbox_<owner>_<cr_name>`, `None` sinon.
fn sandbox_du_contexte(contexte: &str) -> Option<(String, String)> {
    let (owner, cr_name) = contexte.strip_prefix(SANDBOX_PREFIX)?.split_once('_')?;
    (!owner.is_empty() && !cr_name.is_empty()).then(|| (owner.to_string(), cr_name.to_string()))
}

/// « Emplacement ou combinaison invalide » (`./agent_choices.sdd` `Raises` — 400).
const CODE_EMPLACEMENT_INVALIDE: &str = "VNL-APP-AGC-010";
/// « Projet ou contexte introuvable ou d'autrui (indistinct) » (`./agent_choices.sdd`
/// `Raises` — 404).
const CODE_CONTEXTE_INTROUVABLE: &str = "VNL-APP-AGC-011";
/// « Agent inutilisable » (`./agent_choices.sdd` `Raises` — 422).
const CODE_AGENT_INUTILISABLE: &str = "VNL-APP-AGC-012";

/// Les emplacements offrant un agent (`Exposes`).
const SLOTS: [&str; 4] = ["config", "home", "project", "sandbox"];

/// Agent effectif d'une session d'un contexte (`Exposes` : rendu de
/// `GET /agent-choices/effective` et retourné par [`effective`] pour l'hôte).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Effective {
    /// L'agent à ouvrir sur ce contexte.
    pub agent: String,
    /// Les choix écartés parce que l'agent n'existe plus ou n'a pas la bonne nature
    /// (`Must`) — jamais effacés, seulement cités.
    pub fallback: Vec<String>,
}

/// Corps `PUT /agent-choices` (`Exposes`) : `{ slot, project, agent }`. Les corps inconnus
/// sont refusés (même motif que `./feeds.rs`).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CorpsChoix {
    /// Emplacement visé : `config`, `home`, `project` ou `sandbox`.
    pub slot: String,
    /// Nom du projet — permis seulement pour les emplacements `project` et `sandbox`
    /// (`Exposes`) ; `None` : le choix porte sur le défaut de l'utilisateur.
    pub project: Option<String>,
    /// Agent choisi ; `null` retire le choix (`Exposes`).
    pub agent: Option<String>,
}

/// Paramètres `GET /agent-choices/effective` (`Exposes`) : `?context=<id>`.
#[derive(Debug, Deserialize)]
pub struct ContexteQuery {
    /// Identifiant de contexte hôte (`H_project_…`, `H_sandbox_…`, `G_home`, `G_config`).
    pub context: String,
}

/// Corps `GET /agent-choices` (`Exposes`) : `{ defaults, projects }`, valeurs nom d'agent ou
/// `null`.
#[derive(Debug, Serialize)]
pub struct Vue {
    /// Les choix par défaut de l'appelant, par emplacement.
    pub defaults: Defauts,
    /// Les choix par projet (nom du projet → choix), triés par nom.
    pub projects: BTreeMap<String, ChoixProjet>,
}

/// Les choix par défaut par emplacement (`Exposes`).
#[derive(Debug, Default, Serialize)]
pub struct Defauts {
    /// Choix de l'emplacement `config`.
    pub config: Option<String>,
    /// Choix de l'emplacement `home`.
    pub home: Option<String>,
    /// Choix de l'emplacement `project`.
    pub project: Option<String>,
    /// Choix de l'emplacement `sandbox`.
    pub sandbox: Option<String>,
}

/// Les choix d'un projet (`Exposes` : emplacements `project` et `sandbox`).
#[derive(Debug, Default, Serialize)]
pub struct ChoixProjet {
    /// Choix de l'emplacement `project` pour ce projet.
    pub project: Option<String>,
    /// Choix de l'emplacement `sandbox` pour ce projet.
    pub sandbox: Option<String>,
}

/// Erreur rendue par les routes des choix d'agents (`Raises` de `./agent_choices.sdd`) :
/// traduit l'`AppError` portant un marqueur `VNL-APP-AGC-*` dans le statut de la table
/// `Raises`, le message portant le marqueur suivi de la cause ; toute autre erreur est rendue
/// par `AppError` elle-même (même motif que `./feeds.rs` : pas de variante dédiée tant que
/// `../error.sdd` n'est pas amendée).
#[derive(Debug)]
pub enum ErreurAgentChoices {
    /// Marqueur `VNL-APP-AGC-*` traduit : statut de la table `Raises` et message (marqueur +
    /// cause).
    Marque {
        /// Statut HTTP de la table `Raises`.
        statut: StatusCode,
        /// Message rendu (`{"error": message}`, même forme que `../error.rs`).
        message: String,
    },
    /// Toute autre `AppError` : son rendu propre (`../error.rs` — p. ex. `VNL-DB-006` → 500).
    App(AppError),
}

impl ErreurAgentChoices {
    /// Traduit une [`AppError`] : une `InternalError` portant un marqueur `VNL-APP-AGC-*`
    /// devient [`ErreurAgentChoices::Marque`] avec le statut de la table `Raises` ; toute
    /// autre erreur garde son rendu propre.
    fn traduire(erreur: AppError) -> Self {
        let AppError::InternalError(payload) = &erreur else {
            return Self::App(erreur);
        };
        match statut_marque(payload) {
            Some(statut) => Self::Marque {
                statut,
                message: payload.clone(),
            },
            None => Self::App(erreur),
        }
    }
}

impl IntoResponse for ErreurAgentChoices {
    fn into_response(self) -> Response {
        match self {
            Self::Marque { statut, message } => {
                (statut, Json(json!({ "error": message }))).into_response()
            }
            Self::App(erreur) => erreur.into_response(),
        }
    }
}

/// Statut de la table `Raises` de `./agent_choices.sdd` pour un marqueur, `None` pour tout
/// autre payload (rendu par [`AppError`] lui-même).
fn statut_marque(payload: &str) -> Option<StatusCode> {
    match marque(payload) {
        CODE_EMPLACEMENT_INVALIDE => Some(StatusCode::BAD_REQUEST),
        CODE_CONTEXTE_INTROUVABLE => Some(StatusCode::NOT_FOUND),
        CODE_AGENT_INUTILISABLE => Some(StatusCode::UNPROCESSABLE_ENTITY),
        _ => None,
    }
}

/// Marqueur d'un payload — sa tête jusqu'au premier `:` (les payloads sont construits en
/// `"{CODE}: {cause}"`).
fn marque(payload: &str) -> &str {
    payload.split_once(':').map_or(payload, |(tete, _)| tete)
}

/// L'agent par défaut d'un emplacement (`Exposes` : `G_home` → `home`, `G_config` →
/// `config`, `G_project` → `project`, `G_sandbox` → `sandbox`).
fn agent_par_defaut(slot: &str) -> &'static str {
    match slot {
        "config" => G_CONFIG,
        "home" => G_HOME,
        "project" => G_PROJECT,
        // « sandbox » — les deux autres emplacements sont refusés en amont (`SLOTS`).
        _ => G_SANDBOX,
    }
}

/// La nature requise pour un emplacement (`Exposes` : `Config` pour `config`, `Work` pour
/// les autres). Un sous-agent (`Sub`) n'est jamais de ces deux natures — donc inutilisable.
fn nature_attendue(slot: &str) -> AgentKind {
    if slot == "config" {
        AgentKind::Config
    } else {
        AgentKind::Work
    }
}

/// L'emplacement d'un contexte et, s'il en porte un, son projet (`Must`) : `G_home` →
/// `home`, `G_config` → `config`, `H_project_<p>` → `project` (portée `p`),
/// `H_sandbox_<owner>_<s>` → `sandbox` (le projet se résout depuis la sandbox). `None` pour
/// un contexte inconnu.
fn emplacement(contexte: &str) -> Option<(&'static str, Option<String>)> {
    if contexte == G_HOME {
        return Some(("home", None));
    }
    if contexte == G_CONFIG {
        return Some(("config", None));
    }
    if let Some(projet) = projet_du_contexte(contexte) {
        return Some(("project", Some(projet)));
    }
    sandbox_du_contexte(contexte).map(|_| ("sandbox", None))
}

/// L'agent `agent` est-il utilisable par `subject` pour l'emplacement `slot` (`Must`) : un
/// agent privé de l'utilisateur ou du catalogue, lisible par lui, de la nature de
/// l'emplacement, et pas un sous-agent ? Une lecture en échec est une ERREUR propagée
/// (`Must` : « Une panne de lecture est une erreur, jamais un choix ignoré en silence ») —
/// seule l'absence (`Ok(None)`) compte « inutilisable » : le choix est alors ignoré, jamais
/// effacé. La panne est mise au seau `VNL-DB-006` des pannes de base (`../error.sdd`).
async fn utilisable(
    db: &DatabaseConnection,
    subject: &str,
    agent: &str,
    slot: &str,
) -> Result<bool, AppError> {
    let stores = LymailleStores::new(db.clone(), subject.to_string());
    match stores.agents().get_agent(agent).await {
        Ok(Some(definition)) => Ok(definition.kind() == nature_attendue(slot)),
        Ok(None) => Ok(false),
        Err(erreur) => {
            tracing::warn!("lecture d'utilisabilité de l'agent {agent} échouée : {erreur}");
            Err(AppError::InternalError(format!("VNL-DB-006: {erreur}")))
        }
    }
}

/// Relit la ligne de choix de (`subject`, `project`, `slot`), s'il existe (`Must` : une
/// seule ligne par triple — index unique de la migration).
async fn choix(
    db: &DatabaseConnection,
    subject: &str,
    project: &str,
    slot: &str,
) -> Result<Option<String>, AppError> {
    Ok(entities::agent_choices::Entity::find()
        .filter(entities::agent_choices::Column::Subject.eq(subject))
        .filter(entities::agent_choices::Column::Project.eq(project))
        .filter(entities::agent_choices::Column::Slot.eq(slot))
        .one(db)
        .await?
        .map(|ligne| ligne.agent))
}

/// Le projet `name` appartient-il à `subject` (`Must` : le projet doit être le sien) ?
async fn projet_de_l_appelant(
    db: &DatabaseConnection,
    subject: &str,
    name: &str,
) -> Result<bool, AppError> {
    let utilisateur = miryad_core::users::resolve_user(db, subject, None).await?;
    Ok(entities::projects::Entity::find()
        .filter(entities::projects::Column::OwnerId.eq(utilisateur.id))
        .filter(entities::projects::Column::Name.eq(name))
        .one(db)
        .await?
        .is_some())
}

/// Le projet de la sandbox `cr_name` (contexte `H_sandbox_<owner>_<cr_name>`) pour
/// `subject`, résolu depuis les tables locales (`vanyline_owner_links`, `vanyline_sandboxes`,
/// `vanyline_projects`) — pas de cluster. Sandbox inconnue, sans lien, ou d'un autre Owner ⇒
/// `None` sans distinction : la résolution ne porte alors pas de portée projet.
async fn projet_de_sandbox(
    db: &DatabaseConnection,
    subject: &str,
    owner: &str,
    cr_name: &str,
) -> Result<Option<String>, AppError> {
    let utilisateur = miryad_core::users::resolve_user(db, subject, None).await?;
    let lien = entities::owner_links::Entity::find()
        .filter(entities::owner_links::Column::UserId.eq(utilisateur.id))
        .one(db)
        .await?;
    let Some(lien) = lien else {
        return Ok(None);
    };
    if lien.k8s_owner_name.as_deref() != Some(owner) {
        return Ok(None);
    }
    let sandbox = entities::sandboxes::Entity::find()
        .filter(entities::sandboxes::Column::OwnerId.eq(utilisateur.id))
        .filter(entities::sandboxes::Column::CrName.eq(cr_name))
        .one(db)
        .await?;
    let Some(sandbox) = sandbox else {
        return Ok(None);
    };
    Ok(entities::projects::Entity::find_by_id(sandbox.project_id)
        .filter(entities::projects::Column::OwnerId.eq(utilisateur.id))
        .one(db)
        .await?
        .map(|projet| projet.name))
}

/// La référence de type (`context_type`) du contexte `context` — contexte personnel de
/// `user_id` d'abord, puis contexte du catalogue ; `None` quand le contexte est absent des
/// deux tables ou ne référence aucun type. Les noms personnels ne portent jamais le préfixe
/// `G_` du catalogue et inversement (`../db/entities/project_contexts.sdd` `Must`) : l'ordre
/// de la recherche est sans incidence.
async fn reference_du_contexte(
    db: &DatabaseConnection,
    user_id: i32,
    context: &str,
) -> Result<Option<String>, AppError> {
    if let Some(personnel) = definitions::user_context::Entity::find()
        .filter(definitions::user_context::Column::OwnerId.eq(user_id))
        .filter(definitions::user_context::Column::Name.eq(context))
        .one(db)
        .await?
    {
        return Ok(personnel.context_type);
    }
    if let Some(catalogue) = definitions::catalog_context::Entity::find()
        .filter(definitions::catalog_context::Column::Name.eq(context))
        .one(db)
        .await?
    {
        return Ok(catalogue.context_type);
    }
    Ok(None)
}

/// L'agent par défaut du type du contexte attribué au projet `projet` pour l'emplacement
/// `slot` (`Must`, `../db/entities/project_contexts.sdd`, `dsd/app/sessions.md#DEC-20`) : la
/// ligne (`owner_id`, `projet`, `slot`) de `vanyline_project_contexts` nomme un contexte
/// personnel de l'appelant ou du catalogue ; son `context_type` référence un type — du
/// catalogue (`G_…`) ou privé de l'appelant (nom nu, filtré par `OwnerId`, miryad-core
/// 0.11.0 `DEC-39`) — dont la version active (un `lymaille::ContextType`) porte l'agent par
/// défaut. La liste `allowed_agents` du type ne restreint pas ces écrans (`DEC-20`) : seul
/// l'agent par défaut est retenu, jugé ensuite par la même porte d'utilisabilité
/// ([`utilisable`]).
///
/// # Errors
///
/// [`AppError`] — pannes de base : une panne de lecture est une erreur, jamais un choix ignoré
/// en silence (`Must`) ; propagée comme les autres lectures de [`effective`].
///
/// `None` — l'absence n'est jamais une erreur (le type ne fait que proposer) : aucun contexte
/// n'est attribué, le contexte est absent des deux tables ou ne référence aucun type, le type
/// est absent ou sans version active lisible, ou le type ne porte pas d'agent par défaut.
async fn lire_agent_du_type_contexte(
    db: &DatabaseConnection,
    subject: &str,
    projet: &str,
    slot: &str,
) -> Result<Option<String>, AppError> {
    let utilisateur = miryad_core::users::resolve_user(db, subject, None).await?;
    let attribue = entities::project_contexts::Entity::find()
        .filter(entities::project_contexts::Column::OwnerId.eq(utilisateur.id))
        .filter(entities::project_contexts::Column::Project.eq(projet))
        .filter(entities::project_contexts::Column::Slot.eq(slot))
        .one(db)
        .await?;
    let Some(attribue) = attribue else {
        return Ok(None);
    };
    let Some(reference) = reference_du_contexte(db, utilisateur.id, &attribue.context).await?
    else {
        return Ok(None);
    };
    // La table se choisit sur le nom de la référence (miryad-core 0.11.0, `DEC-39` —
    // réplique de `Manager::context_type`) : un nom nu (`classify` = `Private`) est un type
    // privé de l'appelant (`miryad_lymaille_user_context_types`, filtré par `OwnerId`), tout
    // le reste (catalogue `G_…`, nom qui ne se classe pas) est lu au catalogue.
    let active = if matches!(classify(&reference), Ok(IdKind::Private)) {
        definitions::private_context_type::Entity::find()
            .filter(definitions::private_context_type::Column::OwnerId.eq(utilisateur.id))
            .filter(definitions::private_context_type::Column::Name.eq(&reference))
            .one(db)
            .await?
            .and_then(|ligne| ligne.active)
    } else {
        definitions::context_type::Entity::find()
            .filter(definitions::context_type::Column::Name.eq(&reference))
            .one(db)
            .await?
            .and_then(|ligne| ligne.active)
    }
    .filter(|valeur| !valeur.is_null());
    let Some(active) = active else {
        return Ok(None);
    };
    match serde_json::from_value::<ContextType>(active) {
        Ok(typed) => Ok(typed.default_agent().map(str::to_string)),
        Err(cause) => {
            // Version active illisible (schéma, grammaire) : le type ne propose rien — la
            // cause est journalisée, jamais rendue.
            tracing::warn!(
                "la version active du type de contexte {reference} est illisible : {cause}"
            );
            Ok(None)
        }
    }
}

/// L'agent effectif d'une session du contexte `context` et les choix écartés parce que
/// l'agent est inutilisable (`Exposes` — réutilisable par l'hôte pour `allows_agent`,
/// `../sessions/host.sdd`).
///
/// Résolution (`Must`) : choix du projet du contexte (`H_project_<p>` ;
/// `H_sandbox_<owner>_<s>` → projet de la sandbox), puis agent par défaut du type du contexte
/// attribué au projet (`../db/entities/project_contexts.sdd`, `dsd/app/sessions.md#DEC-20`),
/// puis défaut de l'utilisateur, puis agent du catalogue de l'emplacement. Un choix
/// inutilisable est ignoré (cité dans `fallback`), jamais effacé ; une panne de lecture est
/// une erreur propagée, jamais un choix ignoré en silence. Un changement ne vaut que
/// pour les sessions ouvertes ensuite : la résolution se fait à l'ouverture, ici.
///
/// # Errors
///
/// [`AppError`] — `VNL-APP-AGC-011` contexte projet ou sandbox introuvable ou d'autrui ; pannes de base (`../error.rs`).
pub async fn effective(
    db: &DatabaseConnection,
    subject: &str,
    context: &str,
) -> Result<Effective, AppError> {
    let Some((slot, projet)) = emplacement(context) else {
        return Err(AppError::InternalError(format!(
            "{CODE_CONTEXTE_INTROUVABLE}: contexte introuvable"
        )));
    };
    // Le contexte doit exister et appartenir à l'appelant (`Raises` — 404 `VNL-APP-AGC-011`,
    // sans distinction avec « introuvable ») : projet ou sandbox du contexte, jamais les
    // défauts en 200.
    // Contexte projet : le projet doit être le sien.
    let projet = if let Some(projet) = projet {
        if !projet_de_l_appelant(db, subject, &projet).await? {
            return Err(AppError::InternalError(format!(
                "{CODE_CONTEXTE_INTROUVABLE}: projet ou contexte introuvable ou d'autrui"
            )));
        }
        Some(projet)
    // Contexte sandbox : le projet se résout depuis la sandbox (tables locales) ; sandbox
    // inconnue, sans lien, ou d'un autre Owner ⇒ 404, sans distinction.
    } else if slot == "sandbox" {
        match sandbox_du_contexte(context) {
            Some((owner, cr_name)) => {
                match projet_de_sandbox(db, subject, &owner, &cr_name).await? {
                    Some(projet) => Some(projet),
                    None => {
                        return Err(AppError::InternalError(format!(
                            "{CODE_CONTEXTE_INTROUVABLE}: projet ou contexte introuvable ou d'autrui"
                        )));
                    }
                }
            }
            // Inatteignable : `emplacement` n'a rendu « sandbox » qu'après parsing.
            None => None,
        }
    } else {
        projet
    };
    let mut ecartes: Vec<String> = Vec::new();
    // 1. Le choix du projet du contexte, s'il en porte un.
    let choix_projet = match projet.as_deref() {
        Some(projet) => choix(db, subject, projet, slot).await?,
        None => None,
    };
    if let Some(agent) = choix_projet {
        if utilisable(db, subject, &agent, slot).await? {
            return Ok(Effective {
                agent,
                fallback: ecartes,
            });
        }
        ecartes.push(agent);
    }
    // 2. L'agent par défaut du type du contexte attribué au projet (`Must`, `DEC-20` :
    //    « choix du projet, sinon agent par défaut du type du contexte attribué, sinon
    //    défaut de l'utilisateur, sinon catalogue »). Un agent inutilisable est ignoré
    //    (cité dans `fallback`), jamais effacé.
    if let Some(projet) = projet.as_deref()
        && let Some(agent) = lire_agent_du_type_contexte(db, subject, projet, slot).await?
    {
        if utilisable(db, subject, &agent, slot).await? {
            return Ok(Effective {
                agent,
                fallback: ecartes,
            });
        }
        ecartes.push(agent);
    }
    // 3. Le défaut de l'utilisateur.
    if let Some(agent) = choix(db, subject, "", slot).await? {
        if utilisable(db, subject, &agent, slot).await? {
            return Ok(Effective {
                agent,
                fallback: ecartes,
            });
        }
        ecartes.push(agent);
    }
    // 4. L'agent du catalogue de l'emplacement — le défaut contractuel.
    let defaut = agent_par_defaut(slot);
    if !utilisable(db, subject, defaut, slot).await? {
        // État impossible : le catalogue garantit l'agent par défaut. Il est rendu quand
        // même (dernier recours), les choix écartés étant déjà cités.
        tracing::warn!("l'agent du catalogue {defaut} est inutilisable pour {slot}");
    }
    Ok(Effective {
        agent: defaut.to_string(),
        fallback: ecartes,
    })
}

/// `GET /agent-choices` — les défauts et les choix par projet de l'appelant
/// (`{ defaults: {config, home, project, sandbox}, projects: {<projet>: {project, sandbox}}}`,
/// valeurs : nom d'agent ou `null` — `Exposes`). Un utilisateur ne lit que ses choix
/// (`Must`).
///
/// # Errors
///
/// [`ErreurAgentChoices`] — pannes de base (`../error.rs`).
pub async fn list(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<Vue>, ErreurAgentChoices> {
    listar(&state.auth.db, &user.subject)
        .await
        .map_err(ErreurAgentChoices::traduire)
        .map(Json)
}

/// Cœur de [`list`] : relit les lignes de l'appelant et les groupe (`Exposes`).
/// `pub(crate)` : réutilisé à l'identique par le module d'hôte `agent_choices`
/// (`../sessions/choices_module.sdd` — aucune seconde logique de lecture).
pub(crate) async fn listar(db: &DatabaseConnection, subject: &str) -> Result<Vue, AppError> {
    let lignes = entities::agent_choices::Entity::find()
        .filter(entities::agent_choices::Column::Subject.eq(subject))
        .all(db)
        .await?;
    let mut vue = Vue {
        defaults: Defauts::default(),
        projects: BTreeMap::new(),
    };
    for ligne in lignes {
        let entities::agent_choices::Model {
            project,
            slot,
            agent,
            ..
        } = ligne;
        match slot.as_str() {
            "config" if project.is_empty() => vue.defaults.config = Some(agent),
            "home" if project.is_empty() => vue.defaults.home = Some(agent),
            "project" if project.is_empty() => vue.defaults.project = Some(agent),
            "sandbox" if project.is_empty() => vue.defaults.sandbox = Some(agent),
            "project" => vue.projects.entry(project).or_default().project = Some(agent),
            "sandbox" => vue.projects.entry(project).or_default().sandbox = Some(agent),
            // Emplacement inconnu : plus écrit (le `PUT` valide), ignoré à la lecture.
            _ => {}
        }
    }
    Ok(vue)
}

/// `PUT /agent-choices` — pose ou retire le choix de l'appelant pour un emplacement
/// (`{ slot, project, agent }` ; `agent: null` retire le choix ; 204 — `Exposes`).
/// `project` n'est permis que pour `project` et `sandbox`, et le projet doit être le sien
/// (`Must`).
///
/// # Errors
///
/// [`ErreurAgentChoices`] — 400 `VNL-APP-AGC-010` emplacement ou combinaison invalide ;
/// 404 `VNL-APP-AGC-011` projet introuvable ou d'autrui ; 422 `VNL-APP-AGC-012` agent
/// inutilisable ; pannes de base.
pub async fn put(
    State(state): State<AppState>,
    user: AuthUser,
    Json(corps): Json<CorpsChoix>,
) -> Result<StatusCode, ErreurAgentChoices> {
    inscrire(&state.auth.db, &user.subject, &corps)
        .await
        .map_err(ErreurAgentChoices::traduire)
}

/// Cœur de [`put`] : validations dans l'ordre de la table `Raises` (`./agent_choices.sdd`),
/// puis écriture (upsert — une ligne par (`subject`, `project`, `slot`), `Must`).
/// `pub(crate)` : réutilisé à l'identique par le module d'hôte `agent_choices`
/// (`../sessions/choices_module.sdd` — aucun second contrôle).
pub(crate) async fn inscrire(
    db: &DatabaseConnection,
    subject: &str,
    corps: &CorpsChoix,
) -> Result<StatusCode, AppError> {
    // 400 — emplacement inconnu.
    if !SLOTS.contains(&corps.slot.as_str()) {
        return Err(AppError::InternalError(format!(
            "{CODE_EMPLACEMENT_INVALIDE}: emplacement inconnu"
        )));
    }
    // 400 — `project` porté hors des emplacements `project`/`sandbox` (`Exposes`).
    if corps.project.is_some() && !matches!(corps.slot.as_str(), "project" | "sandbox") {
        return Err(AppError::InternalError(format!(
            "{CODE_EMPLACEMENT_INVALIDE}: project hors des emplacements project/sandbox"
        )));
    }
    let projet = corps.project.clone().unwrap_or_default();
    // Le projet doit être le sien (`Must`) — 404, sans distinction avec « introuvable ».
    if !projet.is_empty() && !projet_de_l_appelant(db, subject, &projet).await? {
        return Err(AppError::InternalError(format!(
            "{CODE_CONTEXTE_INTROUVABLE}: projet introuvable ou d'autrui"
        )));
    }
    // `agent: null` — retrait du choix (`Exposes`), 204.
    let Some(agent) = corps.agent.as_deref() else {
        entities::agent_choices::Entity::delete_many()
            .filter(entities::agent_choices::Column::Subject.eq(subject))
            .filter(entities::agent_choices::Column::Project.eq(&projet))
            .filter(entities::agent_choices::Column::Slot.eq(&corps.slot))
            .exec(db)
            .await?;
        return Ok(StatusCode::NO_CONTENT);
    };
    // 422 — agent inutilisable (`Must` : jamais d'agent inutilisable stocké).
    if !utilisable(db, subject, agent, &corps.slot).await? {
        return Err(AppError::InternalError(format!(
            "{CODE_AGENT_INUTILISABLE}: agent inutilisable pour l'emplacement {}",
            corps.slot
        )));
    }
    // Upsert — l'unicité (`subject`, `project`, `slot`) est garantie par la ligne existante.
    let existante = entities::agent_choices::Entity::find()
        .filter(entities::agent_choices::Column::Subject.eq(subject))
        .filter(entities::agent_choices::Column::Project.eq(&projet))
        .filter(entities::agent_choices::Column::Slot.eq(&corps.slot))
        .one(db)
        .await?;
    match existante {
        Some(modele) => {
            let mut actif: entities::agent_choices::ActiveModel = modele.into();
            actif.agent = Set(agent.to_string());
            actif.update(db).await?;
        }
        None => {
            entities::agent_choices::Entity::insert(entities::agent_choices::ActiveModel {
                id: NotSet,
                subject: Set(subject.to_string()),
                project: Set(projet),
                slot: Set(corps.slot.clone()),
                agent: Set(agent.to_string()),
            })
            .exec(db)
            .await?;
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /agent-choices/effective?context=<id>` — l'agent à ouvrir sur ce contexte et les
/// choix écartés parce que l'agent n'existe plus ou n'a pas la bonne nature
/// (`{ agent, fallback }` — `Exposes`). Câble [`effective`] sur l'état de l'app.
///
/// # Errors
///
/// [`ErreurAgentChoices`] — 404 `VNL-APP-AGC-011` contexte introuvable ; pannes de base.
pub async fn get_effective(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<ContexteQuery>,
) -> Result<Json<Effective>, ErreurAgentChoices> {
    effective(&state.auth.db, &user.subject, &query.context)
        .await
        .map_err(ErreurAgentChoices::traduire)
        .map(Json)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::CorpsChoix;
    use super::ErreurAgentChoices;
    use super::effective;
    use super::get_effective;
    use super::list;
    use super::put;
    use crate::db::entities;
    use crate::db::test_support::real_db;
    use crate::error::AppError;
    use crate::sessions::catalog::{G_CONFIG, G_HOME, G_PROJECT, G_SANDBOX};
    use axum::Json;
    use axum::extract::Query;
    use axum::extract::State;
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    use lymaille::AgentKind;
    use miryad_core::auth::AuthUser;
    use sea_orm::ActiveModelTrait as _;
    use sea_orm::ActiveValue::NotSet;
    use sea_orm::ActiveValue::Set;
    use sea_orm::ColumnTrait;
    use sea_orm::DatabaseConnection;
    use sea_orm::EntityTrait;
    use sea_orm::QueryFilter;

    /// Marqueur « emplacement ou combinaison invalide » (`./agent_choices.sdd` `Raises`).
    const MARQUEUR_010: &str = "VNL-APP-AGC-010";
    /// Marqueur « projet ou contexte introuvable ou d'autrui » (`./agent_choices.sdd`
    /// `Raises`).
    const MARQUEUR_011: &str = "VNL-APP-AGC-011";
    /// Marqueur « agent inutilisable » (`./agent_choices.sdd` `Raises`).
    const MARQUEUR_012: &str = "VNL-APP-AGC-012";

    /// `AppState` de test sur la base fournie (même forme que les tests de `./feeds.rs`).
    fn etat(db: sea_orm::DatabaseConnection) -> crate::AppState {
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

    /// L'appelant `subject` tel que l'extracteur `AuthUser` le fournit.
    fn appelant(subject: &str) -> AuthUser {
        AuthUser {
            subject: subject.to_string(),
            email: Some(format!("{subject}@example.com")),
            id_token: format!("id-token-{subject}"),
        }
    }

    /// Crée (ou retrouve) l'utilisateur `sujet` et rend son identifiant.
    async fn utilisateur(db: &DatabaseConnection, sujet: &str) -> i32 {
        miryad_core::users::resolve_user(db, sujet, None)
            .await
            .expect("le compte se résout")
            .id
    }

    /// Pose le lien utilisateur → Owner K8s (`vanyline_owner_links`).
    async fn lien_owner(db: &DatabaseConnection, user_id: i32, k8s_owner: &str) {
        entities::owner_links::Entity::insert(entities::owner_links::ActiveModel {
            id: NotSet,
            user_id: Set(user_id),
            k8s_owner_name: Set(Some(k8s_owner.to_string())),
        })
        .exec(db)
        .await
        .expect("le lien Owner se pose");
    }

    /// Pose un projet (`vanyline_projects`) et rend son identifiant.
    async fn projet(db: &DatabaseConnection, owner: i32, name: &str) -> i32 {
        entities::projects::Entity::insert(entities::projects::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            name: Set(name.to_string()),
            missing_since: NotSet,
            created_at: NotSet,
        })
        .exec(db)
        .await
        .expect("le projet se pose")
        .last_insert_id
    }

    /// Pose une sandbox (`vanyline_sandboxes`).
    async fn sandbox(
        db: &DatabaseConnection,
        owner: i32,
        project_id: i32,
        name: &str,
        cr_name: &str,
    ) {
        entities::sandboxes::Entity::insert(entities::sandboxes::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            project_id: Set(project_id),
            name: Set(name.to_string()),
            cr_name: Set(cr_name.to_string()),
            missing_since: NotSet,
            created_at: NotSet,
        })
        .exec(db)
        .await
        .expect("la sandbox se pose");
    }

    /// La nature en texte de la table (`snake_case` — la forme sérialisée de `AgentKind`).
    fn nature_texte(nature: AgentKind) -> String {
        serde_json::to_value(nature)
            .expect("la nature se sérialise")
            .as_str()
            .expect("la nature est un texte")
            .to_string()
    }

    /// Pose un agent du catalogue (`miryad_lymaille_catalog_agents`) — même motif que les
    /// seeds de `../sessions/toolsets.rs`.
    async fn agent_catalogue(db: &DatabaseConnection, id: &str, nature: AgentKind) {
        use miryad_core::lymaille::definitions::agent;
        let definition =
            lymaille::AgentDefinition::new(id.to_string(), nature, format!("Agent de test {id}."));
        agent::ActiveModel {
            id: NotSet,
            agent_id: Set(id.to_string()),
            kind: Set(nature_texte(nature)),
            profile: Set(String::new()),
            definition: Set(serde_json::to_value(definition).expect("la définition se sérialise")),
            created_at: Set(chrono::Utc::now()),
            managed_by: Set(Some("vanyline".to_string())),
            managed_version: Set(Some("0.1.0".to_string())),
            managed_digest: Set(None),
        }
        .insert(db)
        .await
        .expect("l'agent du catalogue se pose");
    }

    /// Pose les quatre agents par défaut du catalogue (`G_home`, `G_config`, `G_project`,
    /// `G_sandbox`) — les natures de `../sessions/catalog.sdd`.
    async fn agents_du_catalogue(db: &DatabaseConnection) {
        for (id, nature) in [
            (G_HOME, AgentKind::Work),
            (G_CONFIG, AgentKind::Config),
            (G_PROJECT, AgentKind::Work),
            (G_SANDBOX, AgentKind::Work),
        ] {
            agent_catalogue(db, id, nature).await;
        }
    }

    /// Pose un agent privé de `owner` (`miryad_lymaille_agents`) — cloisonné par propriétaire
    /// côté store (`get_agent` filtre par `owner_id`).
    async fn agent_prive(db: &DatabaseConnection, owner: i32, id: &str, nature: AgentKind) {
        use miryad_core::lymaille::definitions::private_agent;
        let definition =
            lymaille::AgentDefinition::new(id.to_string(), nature, format!("Agent privé {id}."));
        private_agent::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            agent_id: Set(id.to_string()),
            kind: Set(nature_texte(nature)),
            profile: Set(String::new()),
            definition: Set(serde_json::to_value(definition).expect("la définition se sérialise")),
            created_at: Set(chrono::Utc::now()),
        }
        .insert(db)
        .await
        .expect("l'agent privé se pose");
    }

    /// Pose une ligne de choix (`vanyline_agent_choices`) directement — fixture pour les
    /// scénarios d'écrasement projet/défaut.
    async fn choix(db: &DatabaseConnection, subject: &str, project: &str, slot: &str, agent: &str) {
        entities::agent_choices::Entity::insert(entities::agent_choices::ActiveModel {
            id: NotSet,
            subject: Set(subject.to_string()),
            project: Set(project.to_string()),
            slot: Set(slot.to_string()),
            agent: Set(agent.to_string()),
        })
        .exec(db)
        .await
        .expect("le choix se pose");
    }

    /// Pose un type de contexte du catalogue (`miryad_lymaille_catalog_context_types`) dont la
    /// version active porte l'agent par défaut `defaut` — la forme publiée par
    /// `../sessions/catalog.rs` : `default_agent` est un champ du `lymaille::ContextType`
    /// sérialisé dans `active` (miryad-core 0.10.0, `definitions/context_type.rs` — la colonne
    /// miryad `allowed_agents` ne restreint pas ces écrans, `dsd/app/sessions.md#DEC-20`).
    /// L'insertion directe contourne les hooks miryad-core (comme partout dans ce module).
    async fn type_contexte(db: &DatabaseConnection, nom: &str, defaut: &str) {
        use miryad_core::lymaille::definitions::context_type;
        let active = serde_json::json!({
            "name": nom,
            "version": "1.0.0",
            "schema": { "type": "object" },
            "roles": [],
            "includes": [],
            "default_agent": defaut,
            "session_kind": "work",
        });
        context_type::ActiveModel {
            id: NotSet,
            name: Set(nom.to_string()),
            version: Set("1.0.0".to_string()),
            allowed_agents: Set(serde_json::json!([defaut])),
            script_grants: Set(serde_json::json!({"toolsets": [], "modules": []})),
            active: Set(Some(active)),
            draft: Set(None),
            created_at: Set(chrono::Utc::now()),
            managed_by: Set(None),
            managed_version: Set(None),
            managed_digest: Set(None),
        }
        .insert(db)
        .await
        .expect("le type de contexte se pose");
    }

    /// Pose un type de contexte PRIVÉ (`miryad_lymaille_user_context_types`) de `owner` dont la
    /// version active porte l'agent par défaut `defaut` — colonnes de
    /// `miryad_core::lymaille::definitions::private_context_type` (pas de `script_grants`, pas de
    /// `managed_*`). L'insertion directe contourne les hooks miryad-core (même motif que
    /// [`type_contexte`]).
    async fn type_prive(db: &DatabaseConnection, owner: i32, nom: &str, defaut: &str) {
        use miryad_core::lymaille::definitions::private_context_type;
        let active = serde_json::json!({
            "name": nom,
            "version": "1.0.0",
            "schema": { "type": "object" },
            "roles": [],
            "includes": [],
            "default_agent": defaut,
            "session_kind": "work",
        });
        private_context_type::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            name: Set(nom.to_string()),
            version: Set("1.0.0".to_string()),
            allowed_agents: Set(serde_json::json!([defaut])),
            active: Set(Some(active)),
            draft: Set(None),
            created_at: Set(chrono::Utc::now()),
        }
        .insert(db)
        .await
        .expect("le type de contexte privé se pose");
    }

    /// Pose un contexte personnel (`miryad_lymaille_user_contexts`) référencant le type de
    /// contexte `reference` — le hook ne lit que `name` et `context_type` : le JSON `context`
    /// est un placeholder (même fixture que les tests de `../db/entities/project_contexts.rs`).
    async fn contexte_personnel(db: &DatabaseConnection, owner: i32, nom: &str, reference: &str) {
        use miryad_core::lymaille::definitions::user_context;
        user_context::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            name: Set(nom.to_string()),
            context: Set(serde_json::json!({"name": nom})),
            context_type: Set(Some(reference.to_string())),
            created_at: Set(chrono::Utc::now()),
        }
        .insert(db)
        .await
        .expect("le contexte personnel se pose");
    }

    /// Pose un contexte du catalogue (`miryad_lymaille_catalog_contexts`) référencant le type
    /// de contexte `reference` — même fixture que [`contexte_personnel`] : le hook ne lit que
    /// `name` et `context_type`, le JSON `context` est un placeholder.
    async fn contexte_catalogue(db: &DatabaseConnection, nom: &str, reference: &str) {
        use miryad_core::lymaille::definitions::catalog_context;
        catalog_context::ActiveModel {
            id: NotSet,
            name: Set(nom.to_string()),
            context: Set(serde_json::json!({"name": nom})),
            context_type: Set(Some(reference.to_string())),
            created_at: Set(chrono::Utc::now()),
            managed_by: Set(None),
            managed_version: Set(None),
            managed_digest: Set(None),
        }
        .insert(db)
        .await
        .expect("le contexte du catalogue se pose");
    }

    /// Attribue le contexte `contexte` au projet `projet` pour l'emplacement `slot`
    /// (`vanyline_project_contexts`, `../db/entities/project_contexts.rs`).
    async fn contexte_attribue(
        db: &DatabaseConnection,
        owner: i32,
        projet: &str,
        slot: &str,
        contexte: &str,
    ) {
        entities::project_contexts::Entity::insert(entities::project_contexts::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            project: Set(projet.to_string()),
            slot: Set(slot.to_string()),
            context: Set(contexte.to_string()),
            created_at: NotSet,
        })
        .exec(db)
        .await
        .expect("le contexte attribué se pose");
    }

    /// Corps rendu d'une `ErreurAgentChoices` (même motif que les tests de `./feeds.rs`).
    async fn render(err: ErreurAgentChoices) -> (StatusCode, serde_json::Value) {
        let (parts, body) = err.into_response().into_parts();
        let bytes = axum::body::to_bytes(body, usize::MAX)
            .await
            .expect("corps lisible");
        (
            parts.status,
            serde_json::from_slice(&bytes).expect("corps JSON"),
        )
    }

    /// Le champ `error` d'un corps d'erreur rendu.
    fn erreur_message(corps: &serde_json::Value) -> String {
        corps
            .get("error")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_string()
    }

    /// Rend l'erreur d'un appel de route qui DOIT répondre une erreur (`Ok` est un échec du
    /// test).
    async fn rendu<T>(resultat: Result<T, ErreurAgentChoices>) -> (StatusCode, serde_json::Value) {
        match resultat {
            Ok(_) => panic!("la route doit répondre une erreur"),
            Err(erreur) => render(erreur).await,
        }
    }

    /// Scenario: `sans choix` (`./agent_choices.sdd`) — un utilisateur sans choix ;
    /// `effective` pour `G_home`, `G_config`, un projet et une sandbox : `G_home`,
    /// `G_config`, `G_project`, `G_sandbox`, `fallback` vide. Le handler de la route
    /// `effective` est câblé sur la même résolution (même scénario).
    #[tokio::test]
    async fn sans_choix() {
        let db = real_db().await;
        let alice = utilisateur(&db, "alice").await;
        agents_du_catalogue(&db).await;
        lien_owner(&db, alice, "alice").await;
        let p = projet(&db, alice, "p").await;
        sandbox(&db, alice, p, "sb", "p-sb").await;
        let state = etat(db.clone());

        for (contexte, attendu) in [
            (G_HOME, G_HOME),
            (G_CONFIG, G_CONFIG),
            ("H_project_p", G_PROJECT),
            ("H_sandbox_alice_p-sb", G_SANDBOX),
        ] {
            let effectif = effective(&db, "alice", contexte)
                .await
                .expect("la résolution réussit sans choix");
            assert_eq!(
                effectif.agent, attendu,
                "contexte {contexte} : l'agent par défaut de l'emplacement"
            );
            assert!(
                effectif.fallback.is_empty(),
                "contexte {contexte} : fallback vide sans choix écarté"
            );
        }

        // La route `GET /agent-choices/effective` cable la même résolution.
        let Json(effectif) = get_effective(
            State(state),
            appelant("alice"),
            Query(super::ContexteQuery {
                context: "H_project_p".to_string(),
            }),
        )
        .await
        .expect("la route effective se rend");
        assert_eq!(effectif.agent, G_PROJECT, "la route rend le même agent");
    }

    /// Scenario: `le projet prime sur le défaut` (`./agent_choices.sdd`) — un défaut
    /// `project` = a, un choix du projet p = b ; `effective` pour `H_project_p` puis pour un
    /// autre projet : b puis a.
    #[tokio::test]
    async fn le_projet_prime_sur_le_defaut() {
        let db = real_db().await;
        let alice = utilisateur(&db, "alice").await;
        agents_du_catalogue(&db).await;
        agent_prive(&db, alice, "a", AgentKind::Work).await;
        agent_prive(&db, alice, "b", AgentKind::Work).await;
        projet(&db, alice, "p").await;
        projet(&db, alice, "q").await;
        choix(&db, "alice", "", "project", "a").await;
        choix(&db, "alice", "p", "project", "b").await;

        let sur_p = effective(&db, "alice", "H_project_p")
            .await
            .expect("la résolution réussit");
        assert_eq!(sur_p.agent, "b", "le choix du projet prime sur le défaut");
        let sur_q = effective(&db, "alice", "H_project_q")
            .await
            .expect("la résolution réussit");
        assert_eq!(sur_q.agent, "a", "un autre projet prend le défaut");
    }

    /// Scenario: `le choix d'un projet vaut pour ses sandboxes` (`./agent_choices.sdd`) —
    /// un choix `sandbox` = c pour le projet p ; `effective` pour une sandbox de p puis
    /// d'un autre projet : c puis `G_sandbox`.
    #[tokio::test]
    async fn le_choix_d_un_projet_vaut_pour_ses_sandboxes() {
        let db = real_db().await;
        let alice = utilisateur(&db, "alice").await;
        agents_du_catalogue(&db).await;
        agent_prive(&db, alice, "c", AgentKind::Work).await;
        lien_owner(&db, alice, "alice").await;
        let p = projet(&db, alice, "p").await;
        let q = projet(&db, alice, "q").await;
        sandbox(&db, alice, p, "sb-p", "p-sb-p").await;
        sandbox(&db, alice, q, "sb-q", "q-sb-q").await;
        choix(&db, "alice", "p", "sandbox", "c").await;

        let sur_p = effective(&db, "alice", "H_sandbox_alice_p-sb-p")
            .await
            .expect("la résolution réussit");
        assert_eq!(
            sur_p.agent, "c",
            "le choix sandbox du projet vaut pour ses sandboxes"
        );
        let sur_q = effective(&db, "alice", "H_sandbox_alice_q-sb-q")
            .await
            .expect("la résolution réussit");
        assert_eq!(
            sur_q.agent, G_SANDBOX,
            "une sandbox d'un autre projet prend l'agent du catalogue"
        );
    }

    /// Scenario: `agent supprimé` (`./agent_choices.sdd`) — un choix du projet = b supprimé,
    /// un défaut = a ; `effective` : `{ agent: a, fallback: [b] }`.
    #[tokio::test]
    async fn agent_supprime() {
        use miryad_core::lymaille::definitions::private_agent;

        let db = real_db().await;
        let alice = utilisateur(&db, "alice").await;
        agent_prive(&db, alice, "a", AgentKind::Work).await;
        agent_prive(&db, alice, "b", AgentKind::Work).await;
        projet(&db, alice, "p").await;
        choix(&db, "alice", "p", "project", "b").await;
        choix(&db, "alice", "", "project", "a").await;

        // L'agent b est supprimé : sa ligne disparaît (`get_agent` le rendra `None`).
        private_agent::Entity::delete_many()
            .filter(private_agent::Column::AgentId.eq("b"))
            .exec(&db)
            .await
            .expect("l'agent b se supprime");

        let effectif = effective(&db, "alice", "H_project_p")
            .await
            .expect("la résolution réussit");
        assert_eq!(
            effectif.agent, "a",
            "le choix écarté cède au défaut de l'utilisateur"
        );
        assert_eq!(
            effectif.fallback,
            vec!["b".to_string()],
            "le choix écarté est cité, jamais effacé"
        );
    }

    /// Scenario: `mauvaise nature et autrui` (`./agent_choices.sdd`) — un agent de nature
    /// `Work` pour l'emplacement `config`, puis l'agent privé d'un autre utilisateur pour
    /// `home` ; `PUT` : 422 les deux fois (`VNL-APP-AGC-012`), rien n'est écrit.
    #[tokio::test]
    async fn mauvaise_nature_et_autrui() {
        let db = real_db().await;
        let alice = utilisateur(&db, "alice").await;
        let bob = utilisateur(&db, "bob").await;
        // Un agent de nature Work d'Alice — mauvaise nature pour `config`.
        agent_prive(&db, alice, "w", AgentKind::Work).await;
        // L'agent privé de Bob — de la bonne nature pour `home`, mais d'autrui.
        agent_prive(&db, bob, "prive-bob", AgentKind::Work).await;
        let state = etat(db.clone());

        let (statut, corps) = rendu(
            put(
                State(state.clone()),
                appelant("alice"),
                Json(CorpsChoix {
                    slot: "config".to_string(),
                    project: None,
                    agent: Some("w".to_string()),
                }),
            )
            .await,
        )
        .await;
        assert_eq!(
            statut,
            StatusCode::UNPROCESSABLE_ENTITY,
            "un agent de mauvaise nature est refusé : 422"
        );
        assert!(
            erreur_message(&corps).contains(MARQUEUR_012),
            "VNL-APP-AGC-012 attendu : {}",
            erreur_message(&corps)
        );

        let (statut, corps) = rendu(
            put(
                State(state.clone()),
                appelant("alice"),
                Json(CorpsChoix {
                    slot: "home".to_string(),
                    project: None,
                    agent: Some("prive-bob".to_string()),
                }),
            )
            .await,
        )
        .await;
        assert_eq!(
            statut,
            StatusCode::UNPROCESSABLE_ENTITY,
            "l'agent d'un autre utilisateur est refusé : 422"
        );
        assert!(
            erreur_message(&corps).contains(MARQUEUR_012),
            "VNL-APP-AGC-012 attendu : {}",
            erreur_message(&corps)
        );

        // Rien n'est écrit : les deux PUT ont été refusés.
        let Json(vue) = list(State(state), appelant("alice"))
            .await
            .expect("la liste se rend");
        assert_eq!(vue.defaults.config, None, "config non écrit");
        assert_eq!(vue.defaults.home, None, "home non écrit");
    }

    /// Scenario: `retirer un choix` (`./agent_choices.sdd`) — un défaut `home` = a ; `PUT`
    /// avec `agent: null` puis `GET` : `home: null`.
    #[tokio::test]
    async fn retirer_un_choix() {
        let db = real_db().await;
        let alice = utilisateur(&db, "alice").await;
        agent_prive(&db, alice, "a", AgentKind::Work).await;
        let state = etat(db.clone());

        // Pose du défaut home = a (204).
        let statut = put(
            State(state.clone()),
            appelant("alice"),
            Json(CorpsChoix {
                slot: "home".to_string(),
                project: None,
                agent: Some("a".to_string()),
            }),
        )
        .await
        .expect("le choix s'écrit");
        assert_eq!(statut, StatusCode::NO_CONTENT, "204 à l'écriture");

        // GET : home = a.
        let Json(vue) = list(State(state.clone()), appelant("alice"))
            .await
            .expect("la liste se rend");
        assert_eq!(vue.defaults.home.as_deref(), Some("a"), "le choix figure");

        // PUT avec agent: null — retrait (204).
        let statut = put(
            State(state.clone()),
            appelant("alice"),
            Json(CorpsChoix {
                slot: "home".to_string(),
                project: None,
                agent: None,
            }),
        )
        .await
        .expect("le retrait réussit");
        assert_eq!(statut, StatusCode::NO_CONTENT, "204 au retrait");

        // GET : home = null.
        let Json(vue) = list(State(state), appelant("alice"))
            .await
            .expect("la liste se rend");
        assert_eq!(vue.defaults.home, None, "le choix est retiré");
    }

    /// Scenario: `le type du contexte attribué propose l'agent` (`./agent_choices.sdd`) — un
    /// défaut `project` = a, un contexte attribué à p dont le type a pour agent par défaut b ;
    /// `effective` pour p, puis après un choix de projet c : b puis c
    /// (`dsd/app/sessions.md#DEC-20` : choix du projet, sinon agent par défaut du type du
    /// contexte attribué, sinon défaut de l'utilisateur, sinon catalogue).
    #[tokio::test]
    async fn le_type_du_contexte_attribue_propose_l_agent() {
        let db = real_db().await;
        let alice = utilisateur(&db, "alice").await;
        agent_prive(&db, alice, "a", AgentKind::Work).await;
        agent_prive(&db, alice, "b", AgentKind::Work).await;
        agent_prive(&db, alice, "c", AgentKind::Work).await;
        projet(&db, alice, "p").await;
        // Le défaut `project` de l'utilisateur : a.
        choix(&db, "alice", "", "project", "a").await;
        // Le contexte attribué à p : personnel `forge`, de type `G_forge` dont l'agent par
        // défaut est b.
        type_contexte(&db, "G_forge", "b").await;
        contexte_personnel(&db, alice, "forge", "G_forge").await;
        contexte_attribue(&db, alice, "p", "project", "forge").await;

        let sans_choix = effective(&db, "alice", "H_project_p")
            .await
            .expect("la résolution réussit");
        assert_eq!(
            sans_choix.agent, "b",
            "l'agent par défaut du type du contexte attribué prime sur le défaut de l'utilisateur"
        );
        assert!(
            sans_choix.fallback.is_empty(),
            "aucun choix écarté sans agent inutilisable"
        );

        // Un choix de projet c prime sur le type (`FR-18`).
        choix(&db, "alice", "p", "project", "c").await;
        let avec_choix = effective(&db, "alice", "H_project_p")
            .await
            .expect("la résolution réussit");
        assert_eq!(
            avec_choix.agent, "c",
            "le choix du projet prime sur le type du contexte attribué"
        );
    }

    /// Scenario: `l'agent par défaut d'un type privé est proposé` (`./agent_choices.sdd`) — un
    /// contexte attribué au projet dont le type, désigné par un nom nu, est un type privé de
    /// l'appelant portant un agent par défaut : c'est cet agent, sous la même porte
    /// d'utilisabilité (un agent de mauvaise nature est ignoré, cité dans `fallback`, jamais
    /// effacé). La clause « un nom en `G_` reste lu au catalogue » est verrouillée par
    /// `le_type_du_contexte_attribue_propose_l_agent` (non-régression).
    #[tokio::test]
    async fn l_agent_par_defaut_d_un_type_prive_est_propose() {
        let db = real_db().await;
        let alice = utilisateur(&db, "alice").await;
        agent_prive(&db, alice, "a", AgentKind::Work).await;
        agent_prive(&db, alice, "b", AgentKind::Work).await;
        // Agent de nature Config — mauvaise nature pour l'emplacement `project` (Work).
        agent_prive(&db, alice, "mauvais", AgentKind::Config).await;
        projet(&db, alice, "p").await;
        projet(&db, alice, "q").await;
        // Le défaut `project` de l'utilisateur : a.
        choix(&db, "alice", "", "project", "a").await;
        // Type privé d'Alice `mon_type` (nom nu), agent par défaut b ; le contexte personnel
        // `forge` le désigne par ce nom nu et est attribué à p.
        type_prive(&db, alice, "mon_type", "b").await;
        contexte_personnel(&db, alice, "forge", "mon_type").await;
        contexte_attribue(&db, alice, "p", "project", "forge").await;

        let effectif = effective(&db, "alice", "H_project_p")
            .await
            .expect("la résolution réussit");
        assert_eq!(
            effectif.agent, "b",
            "l'agent par défaut du type privé du contexte attribué est proposé"
        );
        assert!(
            effectif.fallback.is_empty(),
            "aucun choix écarté sans agent inutilisable"
        );

        // Même porte d'utilisabilité : le type privé `type_conf` (défaut `mauvais`, de nature
        // Config) est ignoré pour l'emplacement `project`, cité dans `fallback`, et la
        // résolution continue vers le défaut de l'utilisateur.
        type_prive(&db, alice, "type_conf", "mauvais").await;
        contexte_personnel(&db, alice, "ctx-conf", "type_conf").await;
        contexte_attribue(&db, alice, "q", "project", "ctx-conf").await;

        let effectif_q = effective(&db, "alice", "H_project_q")
            .await
            .expect("la résolution réussit");
        assert_eq!(
            effectif_q.agent, "a",
            "l'agent inutilisable du type privé cède au défaut de l'utilisateur"
        );
        assert_eq!(
            effectif_q.fallback,
            vec!["mauvais".to_string()],
            "l'agent inutilisable est cité dans fallback, jamais effacé"
        );
    }

    /// Dérivé du `Must` (pas de `Scenario` dédié) — l'agent par défaut du type du contexte
    /// attribué est inutilisable (mauvaise nature ici) : ignoré, cité dans `fallback`, et la
    /// résolution continue vers le défaut de l'utilisateur.
    #[tokio::test]
    async fn agent_par_defaut_du_type_inutilisable() {
        let db = real_db().await;
        let alice = utilisateur(&db, "alice").await;
        agent_prive(&db, alice, "a", AgentKind::Work).await;
        // Agent de nature Config — mauvaise nature pour l'emplacement `project` (Work).
        agent_prive(&db, alice, "b", AgentKind::Config).await;
        projet(&db, alice, "p").await;
        choix(&db, "alice", "", "project", "a").await;
        type_contexte(&db, "G_forge", "b").await;
        contexte_personnel(&db, alice, "forge", "G_forge").await;
        contexte_attribue(&db, alice, "p", "project", "forge").await;

        let effectif = effective(&db, "alice", "H_project_p")
            .await
            .expect("la résolution réussit");
        assert_eq!(
            effectif.agent, "a",
            "l'agent inutilisable du type cède au défaut de l'utilisateur"
        );
        assert_eq!(
            effectif.fallback,
            vec!["b".to_string()],
            "l'agent inutilisable est cité dans fallback, jamais effacé"
        );
    }

    /// Dérivé du `Must` (pas de `Scenario` dédié) — le contexte attribué à l'emplacement
    /// `sandbox` d'un projet propose son agent par défaut sur les sandboxes du projet, et
    /// l'attribution d'un emplacement ne déborde pas sur l'autre.
    #[tokio::test]
    async fn le_type_du_contexte_attribue_vaut_pour_sa_sandbox() {
        let db = real_db().await;
        let alice = utilisateur(&db, "alice").await;
        agent_prive(&db, alice, "b", AgentKind::Work).await;
        agent_prive(&db, alice, "d", AgentKind::Work).await;
        lien_owner(&db, alice, "alice").await;
        let p = projet(&db, alice, "p").await;
        sandbox(&db, alice, p, "sb", "p-sb").await;
        // Emplacements séparés : `project` → type dont le défaut est b, `sandbox` → défaut d.
        type_contexte(&db, "G_projet", "b").await;
        type_contexte(&db, "G_sandbox_type", "d").await;
        contexte_personnel(&db, alice, "ctx-projet", "G_projet").await;
        contexte_personnel(&db, alice, "ctx-sandbox", "G_sandbox_type").await;
        contexte_attribue(&db, alice, "p", "project", "ctx-projet").await;
        contexte_attribue(&db, alice, "p", "sandbox", "ctx-sandbox").await;

        let sur_sandbox = effective(&db, "alice", "H_sandbox_alice_p-sb")
            .await
            .expect("la résolution réussit");
        assert_eq!(
            sur_sandbox.agent, "d",
            "l'attribution sandbox propose son propre agent par défaut"
        );
        let sur_projet = effective(&db, "alice", "H_project_p")
            .await
            .expect("la résolution réussit");
        assert_eq!(
            sur_projet.agent, "b",
            "l'attribution project propose son propre agent par défaut"
        );
    }

    /// Dérivé de `Exposes` (pas de `Scenario` dédié) — `GET /agent-choices` rend le shape
    /// complet : défauts par emplacement et choix par projet (valeurs nom ou `null`).
    #[tokio::test]
    async fn liste_rend_defauts_et_choix_projet() {
        let db = real_db().await;
        let alice = utilisateur(&db, "alice").await;
        agents_du_catalogue(&db).await;
        agent_prive(&db, alice, "a", AgentKind::Work).await;
        projet(&db, alice, "p").await;
        choix(&db, "alice", "", "home", "a").await;
        choix(&db, "alice", "p", "project", "a").await;
        choix(&db, "alice", "p", "sandbox", "a").await;
        let state = etat(db.clone());

        let Json(vue) = list(State(state.clone()), appelant("alice"))
            .await
            .expect("la liste se rend");
        assert_eq!(vue.defaults.home.as_deref(), Some("a"));
        assert_eq!(vue.defaults.config, None, "emplacement sans choix : null");
        assert_eq!(vue.defaults.project, None);
        assert_eq!(vue.defaults.sandbox, None);
        assert_eq!(vue.projects.len(), 1, "un seul projet choisi");
        let choix_p = vue.projects.get("p").expect("le projet p figure");
        assert_eq!(choix_p.project.as_deref(), Some("a"));
        assert_eq!(choix_p.sandbox.as_deref(), Some("a"));

        // Un utilisateur ne lit que ses choix (`Must`) : le choix de Bob est invisible.
        let bob = utilisateur(&db, "bob").await;
        agent_prive(&db, bob, "b", AgentKind::Work).await;
        choix(&db, "bob", "", "home", "b").await;
        let Json(vue_bob) = list(State(state.clone()), appelant("bob"))
            .await
            .expect("la liste de Bob se rend");
        assert_eq!(vue_bob.defaults.home.as_deref(), Some("b"));
        assert!(
            vue_bob.projects.is_empty(),
            "Bob n'a pas de choix par projet"
        );
        assert_eq!(vue.projects.len(), 1, "les choix d'Alice sont inchangés");
    }

    /// Dérivé de `Raises` (pas de `Scenario` dédié) — emplacement inconnu : 400
    /// `VNL-APP-AGC-010` ; `project` porté hors des emplacements `project`/`sandbox` : 400.
    /// Rien n'est écrit.
    #[tokio::test]
    async fn emplacement_ou_combinaison_invalide() {
        let db = real_db().await;
        let alice = utilisateur(&db, "alice").await;
        agent_prive(&db, alice, "a", AgentKind::Work).await;
        projet(&db, alice, "p").await;
        let state = etat(db.clone());

        let (statut, corps) = rendu(
            put(
                State(state.clone()),
                appelant("alice"),
                Json(CorpsChoix {
                    slot: "boulot".to_string(),
                    project: None,
                    agent: Some("a".to_string()),
                }),
            )
            .await,
        )
        .await;
        assert_eq!(statut, StatusCode::BAD_REQUEST, "emplacement inconnu : 400");
        assert!(
            erreur_message(&corps).contains(MARQUEUR_010),
            "VNL-APP-AGC-010 attendu : {}",
            erreur_message(&corps)
        );

        let (statut, corps) = rendu(
            put(
                State(state.clone()),
                appelant("alice"),
                Json(CorpsChoix {
                    slot: "home".to_string(),
                    project: Some("p".to_string()),
                    agent: Some("a".to_string()),
                }),
            )
            .await,
        )
        .await;
        assert_eq!(
            statut,
            StatusCode::BAD_REQUEST,
            "project hors project/sandbox : 400"
        );
        assert!(
            erreur_message(&corps).contains(MARQUEUR_010),
            "VNL-APP-AGC-010 attendu : {}",
            erreur_message(&corps)
        );

        // Rien n'est écrit.
        let Json(vue) = list(State(state), appelant("alice"))
            .await
            .expect("la liste se rend");
        assert_eq!(vue.defaults.home, None);
        assert!(vue.projects.is_empty());
    }

    /// Dérivé de `Raises` (pas de `Scenario` dédié) — projet d'autrui au `PUT` : 404
    /// `VNL-APP-AGC-011`, sans distinction avec « introuvable ». Rien n'est écrit.
    #[tokio::test]
    async fn projet_d_autrui_refuse() {
        let db = real_db().await;
        let alice = utilisateur(&db, "alice").await;
        let bob = utilisateur(&db, "bob").await;
        agent_prive(&db, alice, "a", AgentKind::Work).await;
        projet(&db, bob, "p").await;
        let state = etat(db.clone());

        let (statut, corps) = rendu(
            put(
                State(state.clone()),
                appelant("alice"),
                Json(CorpsChoix {
                    slot: "project".to_string(),
                    project: Some("p".to_string()),
                    agent: Some("a".to_string()),
                }),
            )
            .await,
        )
        .await;
        assert_eq!(statut, StatusCode::NOT_FOUND, "projet d'autrui : 404");
        assert!(
            erreur_message(&corps).contains(MARQUEUR_011),
            "VNL-APP-AGC-011 attendu : {}",
            erreur_message(&corps)
        );

        // Le projet inexistant répond pareil (aucune fuite d'existence).
        let (statut_inconnu, corps_inconnu) = rendu(
            put(
                State(state.clone()),
                appelant("alice"),
                Json(CorpsChoix {
                    slot: "project".to_string(),
                    project: Some("inconnu".to_string()),
                    agent: Some("a".to_string()),
                }),
            )
            .await,
        )
        .await;
        assert_eq!(
            statut_inconnu,
            StatusCode::NOT_FOUND,
            "projet inconnu : 404"
        );
        assert_eq!(
            erreur_message(&corps_inconnu),
            erreur_message(&corps),
            "même réponse pour « inexistant » et « à un autre »"
        );

        // Rien n'est écrit.
        let Json(vue) = list(State(state), appelant("alice"))
            .await
            .expect("la liste se rend");
        assert!(vue.projects.is_empty());
    }

    /// Dérivé de `Raises` (pas de `Scenario` dédié) — `GET /agent-choices/effective` sur un
    /// contexte projet ou sandbox inexistant ou d'autrui : 404 `VNL-APP-AGC-011`, sans
    /// distinction (aucune fuite d'existence) — jamais 200 avec les défauts.
    #[tokio::test]
    async fn effective_contexte_inconnu_ou_autrui_404() {
        let db = real_db().await;
        let alice = utilisateur(&db, "alice").await;
        let bob = utilisateur(&db, "bob").await;
        agents_du_catalogue(&db).await;
        // Alice : lien Owner + projet « a-p » + sandbox « a-sb » (ses propres références).
        lien_owner(&db, alice, "alice").await;
        let p_a = projet(&db, alice, "a-p").await;
        sandbox(&db, alice, p_a, "a-sb", "a-sb").await;
        // Bob : lien Owner + projet « b-p » + sandbox « b-sb ».
        lien_owner(&db, bob, "bob").await;
        let p_b = projet(&db, bob, "b-p").await;
        sandbox(&db, bob, p_b, "b-sb", "b-sb").await;
        let state = etat(db.clone());

        // (contexte, cause attendue dans le message)
        let cas = [
            ("H_project_inconnu", "projet inexistant"),
            ("H_project_b-p", "projet d'autrui"),
            ("H_sandbox_alice_inconnu", "sandbox inconnue"),
            ("H_sandbox_bob_b-sb", "sandbox d'autrui"),
            ("H_sandbox_autre_b-sb", "Owner inconnu d'Alice"),
        ];
        let mut reference: Option<String> = None;
        for (contexte, cause) in cas {
            let (statut, corps) = rendu(
                get_effective(
                    State(state.clone()),
                    appelant("alice"),
                    Query(super::ContexteQuery {
                        context: contexte.to_string(),
                    }),
                )
                .await,
            )
            .await;
            assert_eq!(
                statut,
                StatusCode::NOT_FOUND,
                "contexte {contexte} ({cause}) : 404 attendu, pas les défauts"
            );
            let message = erreur_message(&corps);
            assert!(
                message.contains(MARQUEUR_011),
                "contexte {contexte} : VNL-APP-AGC-011 attendu : {message}"
            );
            // Aucune distinction entre « inexistant » et « d'autrui » : mêmes messages.
            match &reference {
                Some(attendu) => assert_eq!(&message, attendu, "réponse indistincte"),
                None => reference = Some(message),
            }
        }

        // La résolution cœur (`effective`, réutilisée par l'hôte) échoue pareil.
        for (contexte, _) in cas {
            let erreur = effective(&db, "alice", contexte)
                .await
                .expect_err("la résolution refuse un contexte inconnu ou d'autrui");
            let AppError::InternalError(message) = erreur else {
                panic!("contexte {contexte} : InternalError attendu, pas {erreur:?}");
            };
            assert!(
                message.contains(MARQUEUR_011),
                "contexte {contexte} : VNL-APP-AGC-011 attendu : {message}"
            );
        }

        // Contrôle : le contexte d'Alice lui-même reste résolu (200).
        let Json(effectif) = get_effective(
            State(state),
            appelant("alice"),
            Query(super::ContexteQuery {
                context: "H_project_a-p".to_string(),
            }),
        )
        .await
        .expect("le contexte d'Alice se résout");
        assert_eq!(effectif.agent, G_PROJECT);
    }

    /// Dérivé du `Must` « Une panne de lecture est une erreur, jamais un choix ignoré en
    /// silence » (pas de `Scenario` dédié) — la table `vanyline_project_contexts` est supprimée
    /// (panne de base simulée par `DROP TABLE`, même motif que `main.rs`) : `effective` sur un
    /// projet répond l'erreur de base (`VNL-DB-006`), jamais le défaut en 200.
    #[tokio::test]
    async fn panne_de_lecture_du_contexte_attribue_est_une_erreur() {
        let db = real_db().await;
        let alice = utilisateur(&db, "alice").await;
        agents_du_catalogue(&db).await;
        projet(&db, alice, "p").await;
        // Panne de base sur la lecture du contexte attribué au projet.
        sea_orm::ConnectionTrait::execute_unprepared(&db, "DROP TABLE vanyline_project_contexts")
            .await
            .expect("la table est supprimée");

        let erreur = effective(&db, "alice", "H_project_p")
            .await
            .expect_err("une panne de lecture est une erreur, pas un choix ignoré en silence");
        let AppError::InternalError(message) = erreur else {
            panic!("la panne de base est rendue par AppError, pas {erreur:?}");
        };
        assert!(
            message.contains("VNL-DB-006"),
            "VNL-DB-006 attendu : {message}"
        );
    }

    /// Dérivé du `Must` « Une panne de lecture est une erreur, jamais un choix ignoré en
    /// silence » (pas de `Scenario` dédié) — la table des agents du catalogue est supprimée
    /// (panne de base simulée par `DROP TABLE`, même motif que `main.rs`) : `effective` et le
    /// `PUT` répondent l'erreur de base (`VNL-DB-006`), jamais le défaut en 200 ni un 422.
    #[tokio::test]
    async fn panne_de_lecture_de_l_agent_est_une_erreur() {
        let db = real_db().await;
        agents_du_catalogue(&db).await;
        let state = etat(db.clone());
        // Panne de base sur la table des agents du catalogue.
        sea_orm::ConnectionTrait::execute_unprepared(
            &db,
            "DROP TABLE miryad_lymaille_catalog_agents",
        )
        .await
        .expect("la table est supprimée");

        // `effective` : la panne remonte, le défaut du catalogue n'est pas rendu en 200.
        let erreur = effective(&db, "alice", G_HOME)
            .await
            .expect_err("une panne de lecture est une erreur, pas un choix ignoré en silence");
        let AppError::InternalError(message) = erreur else {
            panic!("la panne de base est rendue par AppError, pas {erreur:?}");
        };
        assert!(
            message.contains("VNL-DB-006"),
            "VNL-DB-006 attendu : {message}"
        );

        // Le `PUT` répond pareil : la panne n'est pas un « agent inutilisable » (422).
        let (statut, corps) = rendu(
            put(
                State(state),
                appelant("alice"),
                Json(CorpsChoix {
                    slot: "home".to_string(),
                    project: None,
                    agent: Some("G_home".to_string()),
                }),
            )
            .await,
        )
        .await;
        assert_eq!(
            statut,
            StatusCode::INTERNAL_SERVER_ERROR,
            "panne de lecture au PUT : 500, pas 422"
        );
        assert!(
            erreur_message(&corps).contains("VNL-DB-006"),
            "VNL-DB-006 attendu : {}",
            erreur_message(&corps)
        );
    }

    /// Dérivé du `Must` « Un utilisateur ne lit et n'écrit que ses choix » (pas de `Scenario`
    /// dédié) — les lignes `vanyline_project_contexts` d'un AUTRE utilisateur ne filtent
    /// jamais dans la résolution d'Alice : son propre défaut reste rendu, dans les deux
    /// chemins de lecture filtrés par `owner_id` :
    ///
    /// - Cas 1 : la ligne de Bob (projet homonyme « p ») pointe un contexte du CATALOGUE
    ///   (`G_…`) dont le type propose un agent utilisable par Alice — sans le filtre
    ///   `owner_id` sur `vanyline_project_contexts`, Alice obtiendrait cet agent au lieu de
    ///   son défaut.
    /// - Cas 2 : Alice attribue à son projet le nom « forge » que seul Bob possède comme
    ///   contexte PERSONNEL, dont le type propose un agent utilisable par Alice — sans le
    ///   filtre `owner_id` sur la recherche du contexte personnel, Alice obtiendrait le
    ///   contexte de Bob au lieu de son défaut.
    #[tokio::test]
    async fn la_ligne_d_un_autre_utilisateur_n_influence_pas() {
        // Cas 1 — la ligne `project_contexts` de Bob, sur un projet du MÊME nom, pointe un
        // contexte du catalogue dont le type propose un agent utilisable par Alice.
        let db = real_db().await;
        let alice = utilisateur(&db, "alice").await;
        let bob = utilisateur(&db, "bob").await;
        agent_prive(&db, alice, "a", AgentKind::Work).await;
        // Un agent du catalogue, utilisable par n'importe quel sujet.
        agent_catalogue(&db, "G_outil", AgentKind::Work).await;
        projet(&db, alice, "p").await;
        projet(&db, bob, "p").await;
        // Le défaut `project` d'Alice : a.
        choix(&db, "alice", "", "project", "a").await;
        // Le contexte du catalogue `G_forge` dont le type propose l'agent du catalogue
        // `G_outil` ; Bob l'attribue à SON « p ».
        type_contexte(&db, "G_forge_type", "G_outil").await;
        contexte_catalogue(&db, "G_forge", "G_forge_type").await;
        contexte_attribue(&db, bob, "p", "project", "G_forge").await;

        let effectif = effective(&db, "alice", "H_project_p")
            .await
            .expect("la résolution réussit");
        assert_eq!(
            effectif.agent, "a",
            "la ligne du contexte attribué de Bob (contexte du catalogue) est invisible pour Alice"
        );
        assert!(
            effectif.fallback.is_empty(),
            "aucun choix écarté : la lecture d'Alice ne touche aucune ligne de Bob"
        );

        // Cas 2 — Alice attribue le nom « forge » que seul Bob possède comme contexte
        // personnel ; la recherche du contexte personnel est filtrée par `owner_id`.
        let db = real_db().await;
        let alice = utilisateur(&db, "alice").await;
        let bob = utilisateur(&db, "bob").await;
        agent_prive(&db, alice, "a", AgentKind::Work).await;
        agent_catalogue(&db, "G_outil", AgentKind::Work).await;
        projet(&db, alice, "p").await;
        choix(&db, "alice", "", "project", "a").await;
        // Le contexte personnel de Bob « forge », dont le type propose `G_outil`.
        type_contexte(&db, "G_forge_type", "G_outil").await;
        contexte_personnel(&db, bob, "forge", "G_forge_type").await;
        // Alice attribue « forge » à SON projet : le nom ne désigne pas son contexte.
        contexte_attribue(&db, alice, "p", "project", "forge").await;

        let effectif = effective(&db, "alice", "H_project_p")
            .await
            .expect("la résolution réussit");
        assert_eq!(
            effectif.agent, "a",
            "le contexte personnel « forge » de Bob est invisible pour Alice"
        );
        assert!(
            effectif.fallback.is_empty(),
            "aucun choix écarté : le nom attribué par Alice ne désigne aucun contexte d'Alice"
        );
    }

    /// Scenario: `le type privé homonyme d'un autre n'est jamais lu` (`./agent_choices.sdd`) —
    /// deux utilisateurs ayant chacun un type privé `mon_type` (nom nu ; le `-` du scénario est
    /// la ponctuation de la prose, `classify` n'accepte que `[A-Za-z0-9_]` — cf. la fixture
    /// [`l_agent_par_defaut_d_un_type_prive_est_propose`]) avec un agent par défaut différent :
    /// chacun obtient le sien. La lecture du type privé est filtrée par `OwnerId` (miryad-core
    /// 0.11.0, `DEC-39`) ; le type de Bob est posé le PREMIER pour qu'un retrait du filtre
    /// fasse lire le sien à Alice (échec déterministe).
    #[tokio::test]
    async fn le_type_prive_homonyme_d_un_autre_n_est_jamais_lu() {
        let db = real_db().await;
        let alice = utilisateur(&db, "alice").await;
        let bob = utilisateur(&db, "bob").await;
        agent_prive(&db, alice, "a1", AgentKind::Work).await;
        agent_prive(&db, bob, "b1", AgentKind::Work).await;
        projet(&db, alice, "p").await;
        projet(&db, bob, "p").await;
        // Deux types PRIVÉS du même nom `mon_type`, agent par défaut différent. Bob est posé
        // le premier : sans le filtre `OwnerId`, la lecture par nom rendrait sa ligne aux
        // deux utilisateurs.
        type_prive(&db, bob, "mon_type", "b1").await;
        type_prive(&db, alice, "mon_type", "a1").await;
        // Chaque utilisateur a un contexte personnel `forge` pointant sur SON `mon_type`,
        // attribué à SON projet `p`.
        contexte_personnel(&db, bob, "forge", "mon_type").await;
        contexte_personnel(&db, alice, "forge", "mon_type").await;
        contexte_attribue(&db, bob, "p", "project", "forge").await;
        contexte_attribue(&db, alice, "p", "project", "forge").await;

        let sur_alice = effective(&db, "alice", "H_project_p")
            .await
            .expect("la résolution réussit");
        assert_eq!(
            sur_alice.agent, "a1",
            "Alice obtient l'agent par défaut de SON type privé homonyme"
        );
        let sur_bob = effective(&db, "bob", "H_project_p")
            .await
            .expect("la résolution réussit");
        assert_eq!(
            sur_bob.agent, "b1",
            "Bob obtient l'agent par défaut de SON type privé homonyme"
        );
    }

    /// Dérivé du `Must` (pas de `Scenario` dédié) — un contexte du CATALOGUE (nom `G_…`, ligne
    /// `miryad_lymaille_catalog_contexts`) attribué à un projet propose bien l'agent par défaut
    /// de son type, comme un contexte personnel.
    #[tokio::test]
    async fn un_contexte_du_catalogue_propose_son_agent() {
        let db = real_db().await;
        let alice = utilisateur(&db, "alice").await;
        agent_prive(&db, alice, "b", AgentKind::Work).await;
        projet(&db, alice, "p").await;
        // Le type du catalogue `G_forge_type` (agent par défaut b) et le contexte du catalogue
        // `G_forge` qui le référence ; Alice n'a NI défaut, NI choix de projet.
        type_contexte(&db, "G_forge_type", "b").await;
        contexte_catalogue(&db, "G_forge", "G_forge_type").await;
        contexte_attribue(&db, alice, "p", "project", "G_forge").await;

        let effectif = effective(&db, "alice", "H_project_p")
            .await
            .expect("la résolution réussit");
        assert_eq!(
            effectif.agent, "b",
            "le contexte du catalogue attribué propose l'agent par défaut de son type"
        );
        assert!(
            effectif.fallback.is_empty(),
            "aucun choix écarté sans agent inutilisable"
        );
    }
}
