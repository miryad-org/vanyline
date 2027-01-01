//! Déclarations d'agents ACP externes et rattachement des sessions externes —
//! contrat : `./acp_agents.sdd`.
//!
//! Les routes sont montées sous `/api` par `./mod.rs`. Les fonctions [`find`],
//! [`remember_session`] et [`session_of`] sont aussi le point d'entrée du relais
//! des sessions externes.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::Path;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::response::Response;
use miryad_core::auth::AuthUser;
use sea_orm::ActiveModelTrait as _;
use sea_orm::ActiveValue::NotSet;
use sea_orm::ActiveValue::Set;
use sea_orm::ColumnTrait;
use sea_orm::DatabaseConnection;
use sea_orm::EntityTrait;
use sea_orm::Order;
use sea_orm::QueryFilter;
use sea_orm::QueryOrder;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use serde_json::json;

use crate::AppState;
use crate::db::entities;
use crate::error::AppError;

/// Marqueur d'une déclaration invalide (`Raises` — 422).
const CODE_INVALIDE: &str = "VNL-APP-ACP-010";
/// Marqueur d'une déclaration absente ou d'autrui (`Raises` — 404).
const CODE_INTROUVABLE: &str = "VNL-APP-ACP-011";
/// Marqueur d'un nom déjà pris par le même utilisateur (`Raises` — 409).
const CODE_NOM_PRIS: &str = "VNL-APP-ACP-012";
/// Limite de caractères d'un nom (`Must`).
const NOM_MAX_CARACTERES: usize = 64;
/// Limite d'arguments (`Must`).
const ARGS_MAX: usize = 64;
/// Limite de variables d'environnement (`Must`).
const ENV_MAX: usize = 64;

/// Objet JSON rendu par les routes ACP (`Exposes`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Declaration {
    /// Identifiant de la déclaration.
    pub id: i32,
    /// Nom de la déclaration.
    pub name: String,
    /// Commande de l'agent.
    pub command: String,
    /// Arguments de la commande.
    pub args: Vec<String>,
    /// Variables d'environnement non secrètes.
    pub env: BTreeMap<String, String>,
    /// Conservation des outils natifs.
    #[serde(rename = "nativeTools")]
    pub native_tools: bool,
}

/// Corps de création ou de modification d'une déclaration (`Accepts`).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CorpsDeclaration {
    /// Nom de la déclaration.
    pub name: String,
    /// Commande de l'agent.
    pub command: String,
    /// Arguments de la commande.
    pub args: Vec<String>,
    /// Variables d'environnement non secrètes.
    pub env: BTreeMap<String, String>,
    /// Conservation des outils natifs.
    #[serde(rename = "nativeTools")]
    pub native_tools: bool,
}

/// Erreur rendue par les routes ACP (`Raises`). Les marqueurs du contrat sont
/// traduits en statut HTTP ; les autres erreurs conservent leur rendu `AppError`.
#[derive(Debug)]
pub enum ErreurAcpAgents {
    /// Erreur de contrat avec son statut et son message JSON.
    Marque {
        /// Statut HTTP de la table `Raises`.
        statut: StatusCode,
        /// Message portant le marqueur et le champ concerné.
        message: String,
    },
    /// Erreur interne ou de base, rendue par [`AppError`].
    App(AppError),
}

impl ErreurAcpAgents {
    /// Traduit une [`AppError`] portant un marqueur ACP, sans modifier les autres.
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

    /// Traduit un rejet de désérialisation JSON en 422 du contrat.
    fn de_json(rejet: &JsonRejection) -> Self {
        Self::Marque {
            statut: StatusCode::UNPROCESSABLE_ENTITY,
            message: format!("{CODE_INVALIDE}: declaration: {rejet}"),
        }
    }
}

impl IntoResponse for ErreurAcpAgents {
    fn into_response(self) -> Response {
        match self {
            Self::Marque { statut, message } => {
                (statut, Json(json!({ "error": message }))).into_response()
            }
            Self::App(erreur) => erreur.into_response(),
        }
    }
}

/// Statut HTTP associé à un marqueur ACP (`Raises`).
fn statut_marque(payload: &str) -> Option<StatusCode> {
    match marque(payload) {
        CODE_INVALIDE => Some(StatusCode::UNPROCESSABLE_ENTITY),
        CODE_INTROUVABLE => Some(StatusCode::NOT_FOUND),
        CODE_NOM_PRIS => Some(StatusCode::CONFLICT),
        _ => None,
    }
}

/// Tête d'un payload `MARQUEUR: cause`.
fn marque(payload: &str) -> &str {
    payload.split_once(':').map_or(payload, |(tete, _)| tete)
}

/// Erreur 422 dont le message nomme le champ fautif.
fn invalide(champ: &str, cause: &str) -> AppError {
    AppError::InternalError(format!("{CODE_INVALIDE}: {champ}: {cause}"))
}

/// Erreur 404 indistincte pour une déclaration absente ou d'autrui.
fn introuvable() -> AppError {
    AppError::InternalError(format!("{CODE_INTROUVABLE}: declaration not found"))
}

/// Erreur 409 pour un nom déjà pris par le même utilisateur.
fn nom_pris() -> AppError {
    AppError::InternalError(format!("{CODE_NOM_PRIS}: name already taken"))
}

/// Erreur de base pour une valeur JSON ACP illisible.
fn json_illisible(erreur: &serde_json::Error) -> AppError {
    AppError::InternalError(format!("VNL-DB-006: ACP JSON illisible: {erreur}"))
}

/// Un nom de variable suit `[A-Za-z_][A-Za-z0-9_]*` (`Must`).
fn nom_variable_valide(nom: &str) -> bool {
    let mut caracteres = nom.chars();
    let Some(premier) = caracteres.next() else {
        return false;
    };
    (premier.is_ascii_alphabetic() || premier == '_')
        && caracteres_all_numeriques_ou_souligne(caracteres)
}

/// Les caractères restants d'un nom de variable sont alphanumériques ASCII ou `_`.
fn caracteres_all_numeriques_ou_souligne(mut caracteres: impl Iterator<Item = char>) -> bool {
    caracteres.all(|caractere| caractere.is_ascii_alphanumeric() || caractere == '_')
}

/// Valide tous les champs d'une déclaration avant toute écriture (`Must`).
fn valider(corps: &CorpsDeclaration) -> Result<(), AppError> {
    let longueur_nom = corps.name.chars().count();
    if longueur_nom == 0
        || longueur_nom > NOM_MAX_CARACTERES
        || corps.name.chars().any(char::is_control)
    {
        return Err(invalide(
            "name",
            "must contain 1 to 64 characters without control characters",
        ));
    }
    if corps.command.is_empty()
        || corps.command.chars().any(char::is_control)
        || corps.command.starts_with('-')
    {
        return Err(invalide(
            "command",
            "must be non-empty, without control characters, and must not start with '-'",
        ));
    }
    if corps.args.len() > ARGS_MAX {
        return Err(invalide("args", "must contain at most 64 arguments"));
    }
    if corps.env.len() > ENV_MAX {
        return Err(invalide("env", "must contain at most 64 variables"));
    }
    for nom in corps.env.keys() {
        if !nom_variable_valide(nom) {
            return Err(invalide(
                "env",
                &format!("invalid variable name `{nom}`; expected [A-Za-z_][A-Za-z0-9_]*"),
            ));
        }
        let majuscules = nom.to_uppercase();
        if ["TOKEN", "SECRET", "PASSWORD", "API_KEY"]
            .iter()
            .any(|interdit| majuscules.contains(interdit))
        {
            return Err(invalide(
                "env",
                &format!("variable `{nom}` is reserved for secrets; declare it in the Owner home"),
            ));
        }
    }
    Ok(())
}

/// Tableau JSON d'arguments, sans conversion potentiellement faillible.
fn args_json(args: &[String]) -> Value {
    Value::Array(args.iter().cloned().map(Value::String).collect())
}

/// Objet JSON de variables, sans conversion potentiellement faillible.
fn env_json(env: &BTreeMap<String, String>) -> Value {
    Value::Object(
        env.iter()
            .map(|(nom, valeur)| (nom.clone(), Value::String(valeur.clone())))
            .collect(),
    )
}

/// `ActiveModel` de création d'une déclaration.
fn actif_de(subject: &str, corps: &CorpsDeclaration) -> entities::acp_agents::ActiveModel {
    entities::acp_agents::ActiveModel {
        id: NotSet,
        subject: Set(subject.to_string()),
        name: Set(corps.name.clone()),
        command: Set(corps.command.clone()),
        args: Set(args_json(&corps.args)),
        env: Set(env_json(&corps.env)),
        native_tools: Set(corps.native_tools),
    }
}

/// Convertit une ligne en objet JSON rendu, sans exposer `subject`.
fn declaration_de(modele: entities::acp_agents::Model) -> Result<Declaration, AppError> {
    let entities::acp_agents::Model {
        id,
        subject: _,
        name,
        command,
        args,
        env,
        native_tools,
    } = modele;
    let args =
        serde_json::from_value::<Vec<String>>(args).map_err(|erreur| json_illisible(&erreur))?;
    let env = serde_json::from_value::<BTreeMap<String, String>>(env)
        .map_err(|erreur| json_illisible(&erreur))?;
    Ok(Declaration {
        id,
        name,
        command,
        args,
        env,
        native_tools,
    })
}

/// Une erreur de base est-elle une violation d'unicité ? Les deux dialectes
/// utilisés par l'app (SQLite et PostgreSQL) la signalent ainsi.
fn est_unicite(erreur: &sea_orm::DbErr) -> bool {
    let message = erreur.to_string().to_lowercase();
    message.contains("unique") || message.contains("duplicate key")
}

/// Retrouve une déclaration de `subject` par identifiant (`Exposes`).
///
/// # Errors
///
/// [`AppError`] en cas de panne de base.
pub async fn find(
    db: &DatabaseConnection,
    subject: &str,
    id: i32,
) -> Result<Option<entities::acp_agents::Model>, AppError> {
    Ok(entities::acp_agents::Entity::find()
        .filter(entities::acp_agents::Column::Subject.eq(subject))
        .filter(entities::acp_agents::Column::Id.eq(id))
        .one(db)
        .await?)
}

/// Retient le rattachement d'une session externe (`Exposes`). La déclaration doit
/// appartenir à `subject`, ce qui empêche de rattacher la session d'autrui.
///
/// # Errors
///
/// [`AppError`] — 404 `VNL-APP-ACP-011` si la déclaration est absente ou d'autrui,
/// ou panne de base.
// Consommateur de production à venir : `../acp/relay.sdd` — `./acp_agents.sdd` `Exposes`.
#[allow(dead_code)]
pub async fn remember_session(
    db: &DatabaseConnection,
    subject: &str,
    session_id: &str,
    agent_id: i32,
    sandbox: &str,
    context: &str,
) -> Result<(), AppError> {
    let declaration = find(db, subject, agent_id).await?.ok_or_else(introuvable)?;
    entities::acp_sessions::ActiveModel {
        session_id: Set(session_id.to_string()),
        subject: Set(subject.to_string()),
        agent_id: Set(declaration.id),
        sandbox: Set(sandbox.to_string()),
        context: Set(context.to_string()),
    }
    .insert(db)
    .await?;
    Ok(())
}

/// Retrouve une session externe de `subject` par identifiant (`Exposes`).
///
/// # Errors
///
/// [`AppError`] en cas de panne de base.
// Consommateur de production à venir : `../acp/relay.sdd` — `./acp_agents.sdd` `Exposes`.
#[allow(dead_code)]
pub async fn session_of(
    db: &DatabaseConnection,
    subject: &str,
    session_id: &str,
) -> Result<Option<entities::acp_sessions::Model>, AppError> {
    Ok(entities::acp_sessions::Entity::find()
        .filter(entities::acp_sessions::Column::SessionId.eq(session_id))
        .filter(entities::acp_sessions::Column::Subject.eq(subject))
        .one(db)
        .await?)
}

/// Liste les déclarations de `subject`, triées par identifiant.
async fn lister(db: &DatabaseConnection, subject: &str) -> Result<Vec<Declaration>, AppError> {
    let lignes = entities::acp_agents::Entity::find()
        .filter(entities::acp_agents::Column::Subject.eq(subject))
        .order_by(entities::acp_agents::Column::Id, Order::Asc)
        .all(db)
        .await?;
    lignes.into_iter().map(declaration_de).collect()
}

/// Cherche une déclaration du même nom, en excluant éventuellement sa propre ligne.
async fn declaration_par_nom(
    db: &DatabaseConnection,
    subject: &str,
    nom: &str,
    excepte_id: Option<i32>,
) -> Result<Option<entities::acp_agents::Model>, AppError> {
    let mut requete = entities::acp_agents::Entity::find()
        .filter(entities::acp_agents::Column::Subject.eq(subject))
        .filter(entities::acp_agents::Column::Name.eq(nom));
    if let Some(id) = excepte_id {
        requete = requete.filter(entities::acp_agents::Column::Id.ne(id));
    }
    Ok(requete.one(db).await?)
}

/// Cœur de la création d'une déclaration.
async fn creer(
    db: &DatabaseConnection,
    subject: &str,
    corps: &CorpsDeclaration,
) -> Result<(StatusCode, Json<Declaration>), AppError> {
    valider(corps)?;
    if declaration_par_nom(db, subject, &corps.name, None)
        .await?
        .is_some()
    {
        return Err(nom_pris());
    }
    let modele = match actif_de(subject, corps).insert(db).await {
        Ok(modele) => modele,
        Err(erreur) if est_unicite(&erreur) => return Err(nom_pris()),
        Err(erreur) => return Err(erreur.into()),
    };
    Ok((StatusCode::CREATED, Json(declaration_de(modele)?)))
}

/// Cœur de la modification d'une déclaration de l'appelant.
async fn mettre_a_jour(
    db: &DatabaseConnection,
    subject: &str,
    id: i32,
    corps: &CorpsDeclaration,
) -> Result<Json<Declaration>, AppError> {
    // La propriété est vérifiée avant la validation pour ne pas révéler l'existence
    // d'une déclaration d'autrui.
    let existante = find(db, subject, id).await?.ok_or_else(introuvable)?;
    valider(corps)?;
    if declaration_par_nom(db, subject, &corps.name, Some(id))
        .await?
        .is_some()
    {
        return Err(nom_pris());
    }
    let mut actif: entities::acp_agents::ActiveModel = existante.into();
    actif.name = Set(corps.name.clone());
    actif.command = Set(corps.command.clone());
    actif.args = Set(args_json(&corps.args));
    actif.env = Set(env_json(&corps.env));
    actif.native_tools = Set(corps.native_tools);
    let modele = match actif.update(db).await {
        Ok(modele) => modele,
        Err(erreur) if est_unicite(&erreur) => return Err(nom_pris()),
        Err(erreur) => return Err(erreur.into()),
    };
    Ok(Json(declaration_de(modele)?))
}

/// Cœur de la suppression d'une déclaration de l'appelant.
async fn supprimer(
    db: &DatabaseConnection,
    subject: &str,
    id: i32,
) -> Result<StatusCode, AppError> {
    find(db, subject, id).await?.ok_or_else(introuvable)?;
    entities::acp_agents::Entity::delete_by_id(id)
        .exec(db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /acp-agents` — liste les déclarations de l'appelant (`Exposes`).
///
/// # Errors
///
/// [`ErreurAcpAgents`] — 401 sans cookie, ou panne de base.
pub async fn list(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<Vec<Declaration>>, ErreurAcpAgents> {
    lister(&state.auth.db, &user.subject)
        .await
        .map_err(ErreurAcpAgents::traduire)
        .map(Json)
}

/// `POST /acp-agents` — crée une déclaration et rend 201 avec l'objet (`Exposes`).
///
/// # Errors
///
/// [`ErreurAcpAgents`] — 401 sans cookie ; 422 `VNL-APP-ACP-010` déclaration
/// invalide ; 409 `VNL-APP-ACP-012` nom déjà pris ; panne de base.
pub async fn create(
    State(state): State<AppState>,
    user: AuthUser,
    corps: Result<Json<CorpsDeclaration>, JsonRejection>,
) -> Result<(StatusCode, Json<Declaration>), ErreurAcpAgents> {
    let Json(corps) = corps.map_err(|rejet| ErreurAcpAgents::de_json(&rejet))?;
    creer(&state.auth.db, &user.subject, &corps)
        .await
        .map_err(ErreurAcpAgents::traduire)
}

/// `PUT /acp-agents/{id}` — modifie une déclaration de l'appelant et rend l'objet.
///
/// # Errors
///
/// [`ErreurAcpAgents`] — 401 sans cookie ; 404 `VNL-APP-ACP-011` absente ou
/// d'autrui ; 422 declaration invalide ; 409 nom déjà pris ; panne de base.
pub async fn update(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<i32>,
    corps: Result<Json<CorpsDeclaration>, JsonRejection>,
) -> Result<Json<Declaration>, ErreurAcpAgents> {
    let Json(corps) = corps.map_err(|rejet| ErreurAcpAgents::de_json(&rejet))?;
    mettre_a_jour(&state.auth.db, &user.subject, id, &corps)
        .await
        .map_err(ErreurAcpAgents::traduire)
}

/// `DELETE /acp-agents/{id}` — supprime une déclaration de l'appelant, 204.
///
/// # Errors
///
/// [`ErreurAcpAgents`] — 401 sans cookie ; 404 `VNL-APP-ACP-011` absente ou
/// d'autrui ; panne de base.
pub async fn delete(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<i32>,
) -> Result<StatusCode, ErreurAcpAgents> {
    supprimer(&state.auth.db, &user.subject, id)
        .await
        .map_err(ErreurAcpAgents::traduire)
}

#[cfg(test)]
mod tests {
    use super::{find, remember_session, session_of};
    use crate::db::entities;
    use crate::db::test_support::real_db;
    use sea_orm::ActiveValue::{NotSet, Set};
    use sea_orm::{DatabaseConnection, EntityTrait};

    async fn declaration(db: &DatabaseConnection, subject: &str) -> i32 {
        entities::acp_agents::Entity::insert(entities::acp_agents::ActiveModel {
            id: NotSet,
            subject: Set(subject.to_string()),
            name: Set("claude".to_string()),
            command: Set("claude-agent-acp".to_string()),
            args: Set(serde_json::json!([])),
            env: Set(serde_json::json!({})),
            native_tools: Set(true),
        })
        .exec(db)
        .await
        .expect("la déclaration se pose")
        .last_insert_id
    }

    /// `Exposes` : les trois fonctions de lecture/écriture ne franchissent pas la
    /// frontière `subject`.
    #[tokio::test]
    async fn sessions_et_declarations_sont_isolees_par_sujet() {
        let db = real_db().await;
        let agent_id = declaration(&db, "sujet-a").await;

        remember_session(
            &db,
            "sujet-a",
            "session-1",
            agent_id,
            "sandbox-1",
            "context-1",
        )
        .await
        .expect("la session de son déclarant est retenue");

        let session = session_of(&db, "sujet-a", "session-1")
            .await
            .expect("la session se relit")
            .expect("la session existe");
        assert_eq!(session.agent_id, agent_id);
        assert_eq!(session.sandbox, "sandbox-1");
        assert_eq!(session.context, "context-1");
        assert!(
            session_of(&db, "sujet-b", "session-1")
                .await
                .expect("la lecture isolée réussit")
                .is_none()
        );

        assert!(
            find(&db, "sujet-a", agent_id)
                .await
                .expect("la déclaration se relit")
                .is_some()
        );
        assert!(
            find(&db, "sujet-b", agent_id)
                .await
                .expect("la lecture isolée réussit")
                .is_none()
        );
        assert!(
            remember_session(
                &db,
                "sujet-b",
                "session-2",
                agent_id,
                "sandbox-2",
                "context-2",
            )
            .await
            .is_err(),
            "une déclaration d'autrui ne peut pas être rattachement d'une session"
        );
    }
}
