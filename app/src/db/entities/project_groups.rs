//! Groupes de projets d'un utilisateur — contrat : `./project_groups.sdd`.
//! Ressource miryad-core `project-groups` : au plus une ligne par (`owner_id`, `name`) —
//! index unique de la migration
//! `../../migration/m20261229_000002_create_vanyline_project_groups.rs`.

use miryad_core::auth::AuthPrincipal;
use miryad_core::lymaille::identity::caller_of;
use miryad_core::resource::{AccessPolicy, HookError, MiryadResource};
use sea_orm::ActiveValue;
use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

/// « Nom » (`./project_groups.sdd` `Raises` — 422).
const CODE_NOM: &str = "VNL-APP-PGR-001";
/// « Projets » (`./project_groups.sdd` `Raises` — 422).
const CODE_PROJETS: &str = "VNL-APP-PGR-002";
/// « Contrôle impossible » (`./project_groups.sdd` `Raises` — 422).
const CODE_CONTROLE_IMPOSSIBLE: &str = "VNL-APP-PGR-003";
/// Message fixe de `VNL-APP-PGR-001` — le même pour tout nom inutilisable : vide, blanc,
/// trop long et déjà pris ne se distinguent pas.
const MESSAGE_NOM: &str = "name must not be blank, be at most 100 bytes, and be unique per owner";
/// Message fixe de `VNL-APP-PGR-002` — le même pour toute liste inutilisable : trop de noms,
/// forme impossible et nom déjà rangé dans un autre groupe ne se distinguent pas.
const MESSAGE_PROJETS: &str =
    "projects must be at most 100 names and each must not belong to another group of the owner";
/// Message fixe de `VNL-APP-PGR-003` — la cause (panne de base, auteur inconnu) est
/// journalisée, jamais rendue au client.
const MESSAGE_CONTROLE_IMPOSSIBLE: &str = "project group control could not be completed";
/// Longueur maximale du nom en octets (`Must` : « 100 octets au plus »).
const NOM_MAX_OCTETS: usize = 100;
/// Nombre maximal de noms de projets (`Must` : « 100 noms de projets au plus »).
const PROJETS_MAX: usize = 100;

// Consommateur de production : montage REST (`../../main.rs`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, utoipa::ToSchema, DeriveEntityModel)]
#[schema(as = ProjectGroups)]
#[sea_orm(table_name = "vanyline_project_groups")]
pub struct Model {
    /// Clé primaire entière auto-incrémentée.
    #[sea_orm(primary_key)]
    #[serde(default)]
    pub id: i32,
    /// Utilisateur miryad-core propriétaire — posé par miryad-core, jamais éditable.
    #[serde(default)]
    pub owner_id: i32,
    /// Nom du groupe (`Must` : non blanc, 100 octets au plus, unique par utilisateur —
    /// contrôle `VNL-APP-PGR-001`).
    pub name: String,
    /// Noms de projets du groupe (`Must` : 100 noms au plus, doublons retirés, un projet
    /// dans un seul groupe de l'utilisateur — contrôle `VNL-APP-PGR-002`). Tableau JSON de
    /// noms, même motif que `./project_subagents.rs`.
    pub projects: serde_json::Value,
    /// Instant de création — posé par le hook à la création et gardé à la mise à jour
    /// (`Must` : `./project_groups.sdd`) ; la valeur envoyée par le client n'est jamais
    /// écrite. `#[serde(default)]` : les corps REST n'emportent pas ce champ serveur
    /// (même motif que `./project_subagents.rs`, issue #128).
    #[serde(default)]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: DateTimeUtc,
}

/// Aucune relation `SeaORM` déclarée : les accès sont des filtres explicites. L'unicité
/// (`owner_id`, `name`) est portée par l'index unique de la migration, pas par une relation.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}

/// Les noms de la liste portée (`Must` : « 100 noms de projets au plus »). Une forme qui ne
/// peut pas être une liste de noms — non tableau, élément non chaîne — ne désigne aucun
/// projet : refus `VNL-APP-PGR-002`, même message fixe que tout projet inutilisable (la spec
/// ne contracte pas de code dédié à la forme : lecture élargie de « noms de projets », même
/// motif que `./project_subagents.rs`).
fn noms_de(brut: &serde_json::Value) -> Result<Vec<String>, HookError> {
    let refus = || HookError::with_code(CODE_PROJETS, MESSAGE_PROJETS);
    let Some(liste) = brut.as_array() else {
        return Err(refus());
    };
    let mut noms = Vec::with_capacity(liste.len());
    for element in liste {
        let nom = element.as_str().ok_or_else(refus)?;
        noms.push(nom.to_string());
    }
    Ok(noms)
}

/// Retire les doublons en conservant l'ordre de première occurrence (`Must` : « doublons
/// retirés »), puis contrôle le plafond (`Must` : « 100 noms de projets au plus » — compté
/// après déduplication, la limite portant sur la liste rangée).
fn sans_doublons_jusqu_a_cent(liste: &[String]) -> Result<Vec<String>, HookError> {
    let mut vus: Vec<String> = Vec::with_capacity(liste.len());
    for nom in liste {
        if !vus.contains(nom) {
            vus.push(nom.clone());
        }
    }
    if vus.len() > PROJETS_MAX {
        return Err(HookError::with_code(CODE_PROJETS, MESSAGE_PROJETS));
    }
    Ok(vus)
}

/// La liste dedupliquée en tableau JSON (`Must`) — réécriture du champ porté par le hook.
fn liste_json(noms: &[String]) -> serde_json::Value {
    serde_json::Value::Array(
        noms.iter()
            .map(|nom| serde_json::Value::String(nom.clone()))
            .collect(),
    )
}

/// Le nom porté (`Must` : non blanc, 100 octets au plus) — un `name` absent du corps vaut
/// blanc, refus `VNL-APP-PGR-001` avant toute requête.
fn nom_porte(active: &ActiveModel) -> Result<String, HookError> {
    let brut = match &active.name {
        ActiveValue::Set(v) | ActiveValue::Unchanged(v) => v.clone(),
        ActiveValue::NotSet => String::new(),
    };
    if brut.trim().is_empty() || brut.len() > NOM_MAX_OCTETS {
        return Err(HookError::with_code(CODE_NOM, MESSAGE_NOM));
    }
    Ok(brut)
}

/// La liste de projets portée, dédupliquée et contrôlée en nombre (`Must`).
fn projets_portes(active: &ActiveModel) -> Result<Vec<String>, HookError> {
    let brut = match &active.projects {
        ActiveValue::Set(v) | ActiveValue::Unchanged(v) => v.clone(),
        ActiveValue::NotSet => serde_json::Value::Array(Vec::new()),
    };
    sans_doublons_jusqu_a_cent(&noms_de(&brut)?)
}

/// Le nom est-il déjà pris par un groupe de l'utilisateur — `VNL-APP-PGR-001` si oui ?
/// `excepte_id` exclut le propre groupe à la mise à jour (un nom porté identique au sien
/// n'est pas « déjà pris par un autre groupe »).
async fn nom_deja_pris<C: sea_orm::ConnectionTrait>(
    db: &C,
    owner: i32,
    nom: &str,
    excepte_id: Option<i32>,
) -> Result<(), HookError> {
    let mut requete = Entity::find()
        .filter(Column::OwnerId.eq(owner))
        .filter(Column::Name.eq(nom));
    if let Some(id) = excepte_id {
        requete = requete.filter(Column::Id.ne(id));
    }
    let ligne = requete.one(db).await.map_err(|cause| {
        tracing::warn!("lecture des groupes de {owner} échouée : {cause}");
        HookError::with_code(CODE_CONTROLE_IMPOSSIBLE, MESSAGE_CONTROLE_IMPOSSIBLE)
    })?;
    if ligne.is_some() {
        return Err(HookError::with_code(CODE_NOM, MESSAGE_NOM));
    }
    Ok(())
}

/// Les noms de projets déjà rangés dans les AUTRES groupes de l'utilisateur — tout nom de
/// la liste porté qui y figure est refusé `VNL-APP-PGR-002` (`Must` : « un nom déjà rangé
/// dans un autre groupe de l'utilisateur est refusé »). `excepte_id` exclut le propre
/// groupe à la mise à jour.
async fn projets_deja_ranges<C: sea_orm::ConnectionTrait>(
    db: &C,
    owner: i32,
    excepte_id: Option<i32>,
) -> Result<std::collections::HashSet<String>, HookError> {
    let mut requete = Entity::find().filter(Column::OwnerId.eq(owner));
    if let Some(id) = excepte_id {
        requete = requete.filter(Column::Id.ne(id));
    }
    let lignes = requete.all(db).await.map_err(|cause| {
        tracing::warn!("lecture des groupes de {owner} échouée : {cause}");
        HookError::with_code(CODE_CONTROLE_IMPOSSIBLE, MESSAGE_CONTROLE_IMPOSSIBLE)
    })?;
    let mut vus = std::collections::HashSet::new();
    for ligne in lignes {
        // Une ligne malformée en base ne range rien : ignorée ici (le contrôle à l'écriture
        // garantit la forme ; `Must` tolère les noms disparus, jamais une panne).
        if let Some(liste) = ligne.projects.as_array() {
            for element in liste {
                if let Some(nom) = element.as_str() {
                    vus.insert(nom.to_string());
                }
            }
        }
    }
    Ok(vus)
}

/// Contrôle commun : l'auteur est résolu (`VNL-APP-PGR-003` en échec), le nom n'est pas
/// déjà pris (`VNL-APP-PGR-001`) et aucun nom de la liste n'est déjà rangé dans un autre
/// groupe (`VNL-APP-PGR-002`).
async fn controler_groupe<C: sea_orm::ConnectionTrait>(
    db: &C,
    principal: &AuthPrincipal,
    nom: &str,
    projets: &[String],
    excepte_id: Option<i32>,
) -> Result<(), HookError> {
    let auteur = caller_of(db, &principal.subject).await.map_err(|cause| {
        tracing::warn!(
            "résolution de l'auteur {} échouée : {cause}",
            principal.subject
        );
        HookError::with_code(CODE_CONTROLE_IMPOSSIBLE, MESSAGE_CONTROLE_IMPOSSIBLE)
    })?;
    nom_deja_pris(db, auteur.user_id, nom, excepte_id).await?;
    let ranges = projets_deja_ranges(db, auteur.user_id, excepte_id).await?;
    if projets.iter().any(|projet| ranges.contains(projet)) {
        return Err(HookError::with_code(CODE_PROJETS, MESSAGE_PROJETS));
    }
    Ok(())
}

/// Corps de [`MiryadResource::before_create`] : `name` non blanc et de 100 octets au plus
/// (`VNL-APP-PGR-001`, avant toute requête — un `name` absent du corps vaut blanc), forme
/// et nombre de `projects` contrôlés (`VNL-APP-PGR-002`) puis doublons retirés, nom et
/// projets contrôlés contre les groupes existants de l'auteur (`VNL-APP-PGR-001` /
/// `VNL-APP-PGR-002` / `VNL-APP-PGR-003`), puis `created_at` posé à l'heure du serveur
/// (`Must`) — un corps REST sans ce champ vaut l'époque Unix après désérialisation, jamais
/// la valeur écrite.
async fn valider_creation<C: sea_orm::ConnectionTrait>(
    db: &C,
    mut active: ActiveModel,
    principal: &AuthPrincipal,
) -> Result<ActiveModel, HookError> {
    let nom = nom_porte(&active)?;
    let projets = projets_portes(&active)?;
    controler_groupe(db, principal, &nom, &projets, None).await?;
    active.name = ActiveValue::Set(nom);
    active.projects = ActiveValue::Set(liste_json(&projets));
    active.created_at = ActiveValue::Set(chrono::Utc::now());
    Ok(active)
}

/// Corps de [`MiryadResource::before_update`] : le `name` porté est revalidé non blanc,
/// 100 octets au plus et non pris par un AUTRE groupe (`VNL-APP-PGR-001`), la forme, le
/// nombre et l'exclusion des groupes AUTRES de `projects` contrôlés comme à la création
/// (`VNL-APP-PGR-002` / `VNL-APP-PGR-003`) ; un champ absent du corps n'est pas porté, donc
/// pas revalidé. `created_at` est remis non porté (`Must` : gardé à la mise à jour — la
/// valeur envoyée par le client n'est jamais écrite).
async fn valider_mise_a_jour<C: sea_orm::ConnectionTrait>(
    db: &C,
    mut active: ActiveModel,
    existante: &Model,
    principal: &AuthPrincipal,
) -> Result<ActiveModel, HookError> {
    // `created_at` n'est jamais porté (`Must`) : remis non porté dès l'entrée, donc exclu de
    // la clause `SET` quelle que soit la sortie du hook.
    active.created_at = ActiveValue::NotSet;
    let nom = match &active.name {
        ActiveValue::Set(_) | ActiveValue::Unchanged(_) => Some(nom_porte(&active)?),
        ActiveValue::NotSet => None,
    };
    let projets = match &active.projects {
        ActiveValue::Set(_) | ActiveValue::Unchanged(_) => Some(projets_portes(&active)?),
        ActiveValue::NotSet => None,
    };
    // Le nom porté n'est contrôlé que s'il est porté ; les projets portés sont contrôlés
    // contre les autres groupes (le propre groupe est exclu).
    if nom.is_some() || projets.is_some() {
        let auteur = caller_of(db, &principal.subject).await.map_err(|cause| {
            tracing::warn!(
                "résolution de l'auteur {} échouée : {cause}",
                principal.subject
            );
            HookError::with_code(CODE_CONTROLE_IMPOSSIBLE, MESSAGE_CONTROLE_IMPOSSIBLE)
        })?;
        if let Some(nom) = &nom {
            nom_deja_pris(db, auteur.user_id, nom, Some(existante.id)).await?;
        }
        if let Some(projets) = &projets {
            let ranges = projets_deja_ranges(db, auteur.user_id, Some(existante.id)).await?;
            if projets.iter().any(|projet| ranges.contains(projet)) {
                return Err(HookError::with_code(CODE_PROJETS, MESSAGE_PROJETS));
            }
        }
    }
    if let Some(nom) = nom {
        active.name = ActiveValue::Set(nom);
    }
    if let Some(projets) = projets {
        active.projects = ActiveValue::Set(liste_json(&projets));
    }
    Ok(active)
}

impl MiryadResource for Entity {
    fn resource_name() -> &'static str {
        "project-groups"
    }
    fn read_policy() -> AccessPolicy {
        AccessPolicy::OwnerOnly
    }
    fn write_policy() -> AccessPolicy {
        AccessPolicy::OwnerOnly
    }
    fn owner_column() -> Option<Column> {
        Some(Column::OwnerId)
    }

    /// Exposes : « tri `name` » — seule colonne triable de la liste.
    fn sortable_columns() -> Vec<Column> {
        vec![Column::Name]
    }

    /// Voir [`valider_creation`].
    fn before_create<C>(
        db: &C,
        active: Self::ActiveModel,
        principal: &AuthPrincipal,
    ) -> impl std::future::Future<Output = Result<Self::ActiveModel, HookError>> + Send
    where
        C: sea_orm::ConnectionTrait,
        Self::ActiveModel: Send,
    {
        valider_creation(db, active, principal)
    }

    /// Voir [`valider_mise_a_jour`].
    fn before_update<C>(
        db: &C,
        active: Self::ActiveModel,
        existante: &Self::Model,
        principal: &AuthPrincipal,
    ) -> impl std::future::Future<Output = Result<Self::ActiveModel, HookError>> + Send
    where
        C: sea_orm::ConnectionTrait,
        Self::ActiveModel: Send,
    {
        valider_mise_a_jour(db, active, existante, principal)
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {

    use super::*;
    use crate::db::test_support::real_db;
    use sea_orm::ActiveValue::NotSet;
    use sea_orm::ActiveValue::Set;
    use sea_orm::DatabaseConnection;
    use sea_orm::EntityTrait;
    use sea_orm::IntoActiveModel;

    /// Connexion factice pour les hooks qui ne consultent pas la base (les contrôles de
    /// forme tombent avant toute requête) et pour la panne de base de `VNL-APP-PGR-003`
    /// (buffer de requêtes vide : toute lecture échoue) — même motif que `mock_db` des
    /// tests de `./project_subagents.rs`.
    fn mock_db() -> DatabaseConnection {
        sea_orm::MockDatabase::new(sea_orm::DbBackend::Sqlite).into_connection()
    }

    /// Principal d'Ana — le `subject` est résolu par les seeds des tests.
    fn principal_ana() -> AuthPrincipal {
        AuthPrincipal {
            subject: "ana".to_string(),
            email: None,
            preferred_username: None,
            source: miryad_core::auth::PrincipalSource::ApiToken { token_id: 1 },
        }
    }

    /// Corps de création (mark-all-set : tout vient du body, comme par `resource_router`).
    fn creation(name: &str, projects: &[&str]) -> ActiveModel {
        ActiveModel {
            id: NotSet,
            owner_id: Set(0),
            name: Set(name.to_string()),
            projects: Set(serde_json::json!(projects)),
            created_at: NotSet,
        }
    }

    /// Identifiant d'un utilisateur via le chemin officiel miryad-core.
    async fn utilisateur(db: &DatabaseConnection, sujet: &str) -> i32 {
        miryad_core::users::resolve_user(db, sujet, None)
            .await
            .expect("compte créé")
            .id
    }

    /// Pose une ligne directement (fixture) — le hook ne la contrôle pas.
    async fn poser_ligne(
        db: &DatabaseConnection,
        owner: i32,
        name: &str,
        projects: serde_json::Value,
    ) -> i32 {
        Entity::insert(ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            name: Set(name.to_string()),
            projects: Set(projects),
            created_at: Set(chrono::Utc::now()),
        })
        .exec(db)
        .await
        .expect("ligne posée")
        .last_insert_id
    }

    /// Instant de l'époque Unix — la valeur que `#[serde(default)]` donne à `created_at`
    /// dans un corps REST qui ne l'envoie pas, puis que `mark_all_set` marque `Set` :
    /// c'est ce que le hook doit remplacer, jamais ce qui est écrit.
    fn epoque_unix() -> DateTimeUtc {
        chrono::DateTime::from_timestamp(0, 0).expect("l'époque Unix est representable")
    }

    /// `Exposes` : contrat de ressource — nom, politiques `OwnerOnly` en lecture ET en
    /// écriture, colonne propriétaire, tri `name`.
    #[test]
    fn contrat_de_ressource() {
        assert_eq!(Entity::resource_name(), "project-groups");
        assert_eq!(Entity::read_policy(), AccessPolicy::OwnerOnly);
        assert_eq!(Entity::write_policy(), AccessPolicy::OwnerOnly);
        assert!(matches!(Entity::owner_column(), Some(Column::OwnerId)));
        let tris = Entity::sortable_columns();
        assert_eq!(
            tris.len(),
            1,
            "seule la colonne name est triable (Exposes : tri name), got: {tris:?}"
        );
        assert!(
            tris.iter().any(|c| matches!(c, Column::Name)),
            "la colonne name doit être triable, got: {tris:?}"
        );
    }

    /// Scenario: `ranger ses projets` — Ana crée « maison » avec `["a","b"]` (créé), un
    /// second « maison » (refusé `VNL-APP-PGR-001`), puis « travail » avec `["b"]` (refusé
    /// `VNL-APP-PGR-002` : « b » est déjà rangé dans un autre groupe).
    #[tokio::test]
    async fn ranger_ses_projets() {
        let db = real_db().await;
        let ana = utilisateur(&db, "ana").await;

        let rendu = Entity::before_create(&db, creation("maison", &["a", "b"]), &principal_ana())
            .await
            .expect("premier groupe « maison » créé");
        poser_ligne(&db, ana, "maison", rendu_projects(&rendu)).await;

        let refus = Entity::before_create(&db, creation("maison", &["c"]), &principal_ana())
            .await
            .expect_err("un second « maison » est refusé");
        assert_eq!(
            refus.code.as_deref(),
            Some("VNL-APP-PGR-001"),
            "le nom déjà pris doit porter VNL-APP-PGR-001"
        );

        let refus = Entity::before_create(&db, creation("travail", &["b"]), &principal_ana())
            .await
            .expect_err("« b » déjà rangé dans un autre groupe est refusé");
        assert_eq!(
            refus.code.as_deref(),
            Some("VNL-APP-PGR-002"),
            "un projet déjà rangé ailleurs doit porter VNL-APP-PGR-002"
        );
    }

    /// Accesseur du champ `projects` rendu par le hook (fixture).
    fn rendu_projects(rendu: &ActiveModel) -> serde_json::Value {
        match &rendu.projects {
            sea_orm::ActiveValue::Set(v) => v.clone(),
            autre => panic!("projects doit être Set après le hook, got {autre:?}"),
        }
    }

    /// `Must` / `Raises` : `name` vide, absent ou blanc — `VNL-APP-PGR-001`, avant toute
    /// requête (connexion factice : le refus tombe avant la première lecture).
    #[tokio::test]
    async fn nom_vide_ou_blanc_refuse() {
        for brut in ["", "   ", "\t\n"] {
            let refus = Entity::before_create(&mock_db(), creation(brut, &[]), &principal_ana())
                .await
                .expect_err("name blanc refusé");
            assert_eq!(
                refus.code.as_deref(),
                Some("VNL-APP-PGR-001"),
                "name {brut:?} doit porter VNL-APP-PGR-001"
            );
        }
        // `name` absent du corps : vide pour le contrôle — même refus.
        let sans_name = ActiveModel {
            name: NotSet,
            ..creation("maison", &[]).into_active_model()
        };
        let refus = Entity::before_create(&mock_db(), sans_name, &principal_ana())
            .await
            .expect_err("name absent refusé");
        assert_eq!(refus.code.as_deref(), Some("VNL-APP-PGR-001"));
    }

    /// `Must` : `name` de plus de 100 octets — `VNL-APP-PGR-001` (avant toute requête) ;
    /// exactement 100 octets est accepté.
    #[tokio::test]
    async fn nom_trop_long_refuse() {
        let refus = Entity::before_create(
            &mock_db(),
            creation(&"a".repeat(101), &[]),
            &principal_ana(),
        )
        .await
        .expect_err("name de 101 octets refusé");
        assert_eq!(refus.code.as_deref(), Some("VNL-APP-PGR-001"));

        let db = real_db().await;
        let ana = utilisateur(&db, "ana").await;
        Entity::before_create(&db, creation(&"a".repeat(100), &[]), &principal_ana())
            .await
            .expect("name de 100 octets accepté");
        let _ = ana;
    }

    /// `Must` : nom déjà pris par un autre groupe de l'utilisateur — `VNL-APP-PGR-001` ;
    /// le même nom chez un autre utilisateur passe.
    #[tokio::test]
    async fn nom_deja_pris_refuse() {
        let db = real_db().await;
        let ana = utilisateur(&db, "ana").await;
        let bob = utilisateur(&db, "bob").await;
        poser_ligne(&db, ana, "maison", serde_json::json!([])).await;

        let refus = Entity::before_create(&db, creation("maison", &[]), &principal_ana())
            .await
            .expect_err("le nom déjà pris est refusé");
        assert_eq!(refus.code.as_deref(), Some("VNL-APP-PGR-001"));

        // L'unicité est par utilisateur : Bob peut ranger « maison ».
        Entity::before_create(&db, creation("maison", &[]), &bob_principal())
            .await
            .expect("l'unicité est par utilisateur");
        let _ = bob;
    }

    /// Principal de Bob — le `subject` est résolu par les seeds des tests.
    fn bob_principal() -> AuthPrincipal {
        AuthPrincipal {
            subject: "bob".to_string(),
            email: None,
            preferred_username: None,
            source: miryad_core::auth::PrincipalSource::ApiToken { token_id: 2 },
        }
    }

    /// `Must` : 101 noms de projets — `VNL-APP-PGR-002` (avant toute requête) ; exactement
    /// 100 noms sont acceptés.
    #[tokio::test]
    async fn projets_trop_nombres_refuses() {
        let noms: Vec<String> = (0..101).map(|i| format!("p{i}")).collect();
        let brut = serde_json::Value::Array(
            noms.iter()
                .map(|nom| serde_json::Value::String(nom.clone()))
                .collect(),
        );
        let corps = ActiveModel {
            projects: Set(brut),
            ..creation("maison", &[]).into_active_model()
        };
        let refus = Entity::before_create(&mock_db(), corps, &principal_ana())
            .await
            .expect_err("101 noms refusés");
        assert_eq!(refus.code.as_deref(), Some("VNL-APP-PGR-002"));

        let db = real_db().await;
        utilisateur(&db, "ana").await;
        let noms: Vec<String> = (0..100).map(|i| format!("p{i}")).collect();
        let brut = serde_json::Value::Array(
            noms.iter()
                .map(|nom| serde_json::Value::String(nom.clone()))
                .collect(),
        );
        let corps = ActiveModel {
            projects: Set(brut),
            ..creation("maison", &[]).into_active_model()
        };
        Entity::before_create(&db, corps, &principal_ana())
            .await
            .expect("100 noms acceptés");
    }

    /// `Must` : un nom déjà rangé dans un AUTRE groupe de l'utilisateur — `VNL-APP-PGR-002` ;
    /// un nom rangé chez un autre utilisateur, ou disparu, passe (toléré).
    #[tokio::test]
    async fn projet_deja_range_refuse() {
        let db = real_db().await;
        let ana = utilisateur(&db, "ana").await;
        let bob = utilisateur(&db, "bob").await;
        poser_ligne(&db, ana, "maison", serde_json::json!(["a", "b"])).await;
        poser_ligne(&db, bob, "cache-bob", serde_json::json!(["x"])).await;

        let refus = Entity::before_create(&db, creation("travail", &["a"]), &principal_ana())
            .await
            .expect_err("« a » déjà rangé par Ana est refusé");
        assert_eq!(refus.code.as_deref(), Some("VNL-APP-PGR-002"));

        // Le projet de Bob et un nom disparu ne sont pas rangés par Ana : tolérés.
        Entity::before_create(
            &db,
            creation("travail", &["x", "fantome"]),
            &principal_ana(),
        )
        .await
        .expect("un projet d'autrui ou disparu est toléré");
    }

    /// `Must` (forme) : une valeur qui ne peut pas être une liste de noms — non tableau,
    /// élément non chaîne — est refusée `VNL-APP-PGR-002` (la spec ne contracte pas de code
    /// dédié à la forme : lecture élargie de « 100 noms de projets au plus », même motif que
    /// `./project_subagents.rs`, tracé au rapport d'implémentation).
    #[tokio::test]
    async fn forme_de_liste_inutilisable_refuse() {
        for forme in [
            serde_json::json!("maison"),
            serde_json::json!(["a", 1]),
            serde_json::json!({"a": "b"}),
        ] {
            let corps = ActiveModel {
                projects: Set(forme.clone()),
                ..creation("maison", &[]).into_active_model()
            };
            let refus = Entity::before_create(&mock_db(), corps, &principal_ana())
                .await
                .expect_err("forme de liste inutilisable refusée");
            assert_eq!(
                refus.code.as_deref(),
                Some("VNL-APP-PGR-002"),
                "forme {forme} doit porter VNL-APP-PGR-002"
            );
        }
    }

    /// `Must` : les doublons de la liste sont retirés, ordre de première occurrence
    /// conservé — la ligne rendue par le hook porte la liste dedupliquée.
    #[tokio::test]
    async fn doublons_retires() {
        let db = real_db().await;
        utilisateur(&db, "ana").await;
        let rendu = Entity::before_create(
            &db,
            creation("maison", &["a", "b", "a", "c", "b"]),
            &principal_ana(),
        )
        .await
        .expect("création acceptée");
        assert_eq!(
            rendu_projects(&rendu),
            serde_json::json!(["a", "b", "c"]),
            "les doublons doivent être retirés, ordre de première occurrence conservé"
        );
    }

    /// `Must` (écriture) : la mise à jour revalide le `name` porté (`VNL-APP-PGR-001` :
    /// blanc, trop long, déjà pris par un AUTRE groupe) et chaque nom de `projects` porté
    /// (`VNL-APP-PGR-002` : déjà rangé dans un AUTRE groupe) ; un nom présent dans le même
    /// groupe n'est pas « un autre groupe » : accepté. `created_at` n'est jamais porté.
    #[tokio::test]
    async fn mise_a_jour_revalidee() {
        let db = real_db().await;
        let ana = utilisateur(&db, "ana").await;
        let maison = poser_ligne(&db, ana, "maison", serde_json::json!(["a"])).await;
        let travail = poser_ligne(&db, ana, "travail", serde_json::json!(["b"])).await;
        let _ = travail;

        let existante = Model {
            id: maison,
            owner_id: ana,
            name: "maison".to_string(),
            projects: serde_json::json!(["a"]),
            created_at: chrono::Utc::now(),
        };

        // Nom porté blanc : refusé.
        let nom_blanc = ActiveModel {
            name: Set(String::new()),
            ..existante.clone().into_active_model()
        };
        let refus = Entity::before_update(&db, nom_blanc, &existante, &principal_ana())
            .await
            .expect_err("name blanc refusé à la mise à jour");
        assert_eq!(refus.code.as_deref(), Some("VNL-APP-PGR-001"));

        // Nom porté déjà pris par un autre groupe (« travail ») : refusé.
        let nom_pris = ActiveModel {
            name: Set("travail".to_string()),
            ..existante.clone().into_active_model()
        };
        let refus = Entity::before_update(&db, nom_pris, &existante, &principal_ana())
            .await
            .expect_err("name déjà pris refusé à la mise à jour");
        assert_eq!(refus.code.as_deref(), Some("VNL-APP-PGR-001"));

        // Son propre nom porté : accepté (ce n'est pas « un autre » groupe).
        Entity::before_update(
            &db,
            ActiveModel {
                name: Set("maison".to_string()),
                ..existante.clone().into_active_model()
            },
            &existante,
            &principal_ana(),
        )
        .await
        .expect("le nom propre du groupe est accepté");

        // Projet porté déjà rangé dans « travail » : refusé.
        let vers_travail = ActiveModel {
            projects: Set(serde_json::json!(["b"])),
            ..existante.clone().into_active_model()
        };
        let refus = Entity::before_update(&db, vers_travail, &existante, &principal_ana())
            .await
            .expect_err("projet déjà rangé ailleurs refusé à la mise à jour");
        assert_eq!(refus.code.as_deref(), Some("VNL-APP-PGR-002"));

        // Projet déjà présent dans le même groupe : accepté, doublons retirés.
        let rendu = Entity::before_update(
            &db,
            ActiveModel {
                projects: Set(serde_json::json!(["a", "a", "c"])),
                ..existante.clone().into_active_model()
            },
            &existante,
            &principal_ana(),
        )
        .await
        .expect("mise à jour conforme acceptée");
        assert_eq!(rendu_projects(&rendu), serde_json::json!(["a", "c"]));

        // `created_at` portée par le client : jamais écrite.
        let portee = ActiveModel {
            created_at: Set(epoque_unix()),
            ..existante.clone().into_active_model()
        };
        let rendu = Entity::before_update(&db, portee, &existante, &principal_ana())
            .await
            .expect("mise à jour conforme acceptée");
        assert!(
            matches!(
                rendu.created_at,
                sea_orm::ActiveValue::NotSet | sea_orm::ActiveValue::Unchanged(_)
            ),
            "la created_at portée par le client ne doit pas être écrite : {:?}",
            rendu.created_at
        );
    }

    /// `Raises` : `VNL-APP-PGR-003` (« contrôle impossible ») — panne de base (connexion
    /// factice : la première lecture du hook échoue) ou auteur inconnu (`caller_of` en
    /// erreur : aucun compte `miryad_users` pour le `subject`).
    #[tokio::test]
    async fn controle_impossible_pgr_003() {
        let refus = Entity::before_create(&mock_db(), creation("maison", &["a"]), &principal_ana())
            .await
            .expect_err("panne de base → contrôle impossible");
        assert_eq!(refus.code.as_deref(), Some("VNL-APP-PGR-003"));

        let db = real_db().await;
        let principal_inconnu = AuthPrincipal {
            subject: "fantome".to_string(),
            email: None,
            preferred_username: None,
            source: miryad_core::auth::PrincipalSource::ApiToken { token_id: 1 },
        };
        let refus = Entity::before_create(&db, creation("maison", &["a"]), &principal_inconnu)
            .await
            .expect_err("auteur inconnu → contrôle impossible");
        assert_eq!(refus.code.as_deref(), Some("VNL-APP-PGR-003"));
    }

    /// `Must` : `created_at` posé par le serveur à la création, gardé à la mise à jour —
    /// la valeur envoyée par le client n'est jamais écrite (même scénario que
    /// `./project_subagents.rs`).
    #[tokio::test]
    async fn date_posee_par_le_serveur() {
        let db = real_db().await;
        let ana = utilisateur(&db, "ana").await;

        let avant = chrono::Utc::now();
        let corps = ActiveModel {
            created_at: Set(epoque_unix()),
            ..creation("maison", &["a"])
        };
        let pose = Entity::before_create(&db, corps, &principal_ana())
            .await
            .expect("création acceptée");
        let attendu = match &pose.created_at {
            sea_orm::ActiveValue::Set(instant) => *instant,
            autre => panic!("created_at doit être Set après le hook, got {autre:?}"),
        };
        assert!(
            attendu >= avant,
            "created_at doit valoir l'heure posée par le hook, pas l'époque Unix : {attendu}"
        );

        let id = Entity::insert(pose)
            .exec(&db)
            .await
            .expect("ligne écrite")
            .last_insert_id;
        let existante = Entity::find_by_id(id)
            .one(&db)
            .await
            .expect("lecture")
            .expect("ligne posée");
        assert_eq!(existante.created_at, attendu);
        let _ = ana;

        // Mise à jour qui envoie une `created_at` : ni le hook ni la ligne ne l'écrivent.
        let portee = ActiveModel {
            created_at: Set(epoque_unix()),
            projects: Set(serde_json::json!(["a", "b"])),
            ..existante.clone().into_active_model()
        };
        let rendu = Entity::before_update(&db, portee, &existante, &principal_ana())
            .await
            .expect("mise à jour conforme acceptée");
        assert!(matches!(
            rendu.created_at,
            sea_orm::ActiveValue::NotSet | sea_orm::ActiveValue::Unchanged(_)
        ));
        rendu.update(&db).await.expect("mise à jour écrite");
        let relue = Entity::find_by_id(id)
            .one(&db)
            .await
            .expect("lecture")
            .expect("ligne");
        assert_eq!(relue.created_at, attendu);
    }

    /// Moteur Rhai portant le module `resources` de miryad-core sur un registre local à
    /// `project-groups` — exécution des ressources elles-mêmes (même patron que
    /// `moteur_ressources` de `../../sessions/mod.rs`), jamais d'appel Rust contournant le
    /// module. Le registre réel des sessions (`registre_des_sessions`, privé à
    /// `../../sessions/mod.rs`) est verrouillé par son propre test ; celui-ci construit le
    /// registre d'une session avec la même mécanique (`ResourceRegistry::register`, écriture).
    /// Les natives du module posent leurs futures sur un runtime multi-fils
    /// (`vynil_core::rt::block_on`) : les tests qui les évaluent sont `multi_thread`.
    fn moteur_ressources_groupes(db: DatabaseConnection, sujet: &str) -> rhai::Engine {
        let mut registre = miryad_core::lymaille::resource_module::ResourceRegistry::new();
        registre.register::<Entity>();
        let module = miryad_core::lymaille::resource_module::resources_module(
            std::sync::Arc::new(registre),
            db,
            sujet.to_string(),
            None,
        );
        let mut moteur = rhai::Engine::new();
        moteur.register_static_module("resources", std::sync::Arc::new(module));
        moteur
    }

    /// Message porté par l'erreur Rhai d'une fonction native du module — forme des messages
    /// fixes (`ErrorRuntime` portant le texte) : motif
    /// `un_non_admin_ne_modifie_pas_une_definition_partagee` de `../../sessions/mod.rs`.
    fn message_rhai(erreur: rhai::EvalAltResult) -> String {
        match erreur {
            rhai::EvalAltResult::ErrorRuntime(valeur, _) => valeur
                .into_string()
                .unwrap_or_else(|_erreur| "valeur non textuelle".to_string()),
            autre => autre.to_string(),
        }
    }

    /// Extrait les blocs de code rhai d'un markdown — convention d'auteur de
    /// `../../sessions/toolsets.rs` (`blocs_rhai`) : les exemples vivent dans les fichiers
    /// .md, les tests les LISENT (plus de copie dans le test).
    fn blocs_rhai(markdown: &str) -> Vec<String> {
        let mut blocs = Vec::new();
        let mut dans = false;
        let mut lignes: Vec<&str> = Vec::new();
        for ligne in markdown.lines() {
            if dans {
                if ligne.trim_end() == "```" {
                    blocs.push(lignes.join("\n"));
                    lignes.clear();
                    dans = false;
                } else {
                    lignes.push(ligne);
                }
            } else if ligne.starts_with("```rhai") {
                dans = true;
            }
        }
        blocs
    }

    /// Scenario « l'agent range les projets » (`./project_groups.sdd`, tâche 0.2.0) : une
    /// session d'agent crée un groupe PAR LES RESSOURCES ELLES-MÊMES (module `resources` de
    /// miryad-core, jamais d'appel Rust contournant le module) — le groupe est le sien
    /// (`owner_id` posé par le moteur d'accès, `OwnerOnly`), les mêmes refus s'appliquent
    /// (message fixe rendu après `hook refused: ` ; le code `VNL-APP-PGR-*` ne traverse pas
    /// le module) et `describe()` nomme `project-groups` en écriture.
    // Un seul Scenario (describe, création, propriétaire, refus) dans un flux : le découper
    // masquerait sa couverture (précédent `l_agent_de_configuration_cree_un_type_de_contexte_prive`).
    #[allow(clippy::too_many_lines)]
    #[tokio::test(flavor = "multi_thread")]
    async fn l_agent_range_les_projets() {
        let db = real_db().await;
        let ana = utilisateur(&db, "ana").await;
        let moteur = moteur_ressources_groupes(db.clone(), "ana");

        // `describe()` nomme `project-groups`, EN ÉCRITURE (registre construit : la ressource
        // y est enregistrée par `register`, lecture ET écriture, comme le registre des sessions).
        let decrit = moteur
            .eval::<rhai::Array>("resources::describe()")
            .expect("describe() du registre construit réussit");
        let entrees: Vec<rhai::Map> = decrit
            .iter()
            .map(|entree| {
                entree
                    .clone()
                    .try_cast::<rhai::Map>()
                    .expect("une entrée de describe est une carte")
            })
            .collect();
        let entree = entrees
            .iter()
            .find(|carte| {
                carte
                    .get("name")
                    .and_then(|valeur| valeur.clone().into_string().ok())
                    .as_deref()
                    == Some("project-groups")
            })
            .expect("describe() nomme project-groups (tâche 0.2.0)");
        assert_eq!(
            entree
                .get("writable")
                .and_then(|valeur| valeur.clone().try_cast::<bool>()),
            Some(true),
            "`project-groups` est ouvert aux agents en lecture ET écriture"
        );

        // Création du groupe « maison » par les ressources : le groupe est le SIENT.
        let cree = moteur
            .eval::<rhai::Dynamic>(
                r#"resources::create("project-groups", #{ name: "maison", projects: ["a", "b"] })"#,
            )
            .unwrap_or_else(|erreur| {
                panic!("l'agent crée son groupe par les ressources : {erreur}")
            });
        let carte = cree
            .try_cast::<rhai::Map>()
            .expect("la ressource créée est rendue en carte");
        let identifiant = carte
            .get("id")
            .and_then(|valeur| valeur.clone().try_cast::<i64>())
            .expect("la ligne créée porte son identifiant");
        let ligne = Entity::find_by_id(i32::try_from(identifiant).expect("l'id tient en i32"))
            .one(&db)
            .await
            .expect("lecture")
            .expect("la ligne créée est relue en base");
        assert_eq!(
            ligne.owner_id, ana,
            "le groupe est le sien — owner_id posé par le moteur d'accès, pas par le script"
        );
        assert_eq!(ligne.name, "maison");
        assert_eq!(ligne.projects, serde_json::json!(["a", "b"]));

        // Un second « maison » : refusé, le message fixe du contrôle après `hook refused: `.
        let erreur = moteur
            .eval::<rhai::Dynamic>(
                r#"resources::create("project-groups", #{ name: "maison", projects: ["c"] })"#,
            )
            .expect_err("un second « maison » est refusé");
        assert_eq!(
            message_rhai(*erreur),
            format!("hook refused: {MESSAGE_NOM}"),
            "le nom déjà pris refuse VNL-APP-PGR-001 (message fixe ; le code ne traverse pas le module)"
        );

        // « travail » avec « b » déjà rangé dans « maison » : refusé.
        let erreur = moteur
            .eval::<rhai::Dynamic>(
                r#"resources::create("project-groups", #{ name: "travail", projects: ["b"] })"#,
            )
            .expect_err("« b » déjà rangé dans un autre groupe est refusé");
        assert_eq!(
            message_rhai(*erreur),
            format!("hook refused: {MESSAGE_PROJETS}"),
            "un projet déjà rangé refuse VNL-APP-PGR-002 (message fixe)"
        );

        // Les refus n'écrivent rien : seul « maison » existe.
        let lignes = Entity::find().all(&db).await.expect("lecture");
        assert_eq!(
            lignes.len(),
            1,
            "seul le groupe accepté est écrit : {:?}",
            lignes
                .iter()
                .map(|ligne| ligne.name.clone())
                .collect::<Vec<_>>()
        );
    }

    /// Tâche 0.2.0 : l'exemple de `../../sessions/skills/domain.md` (« Ranger les projets en
    /// groupes ») est EXÉCUTÉ par un test — les blocs rhai nommant `G_resources` sont extraits
    /// du .md (convention d'auteur : les exemples vivent dans les .md, les tests les lisent) et
    /// évalués dans un moteur portant le module `resources` de miryad-core sous le nom
    /// `G_resources` ; le groupe créé est relu en base : il est le sien.
    #[tokio::test(flavor = "multi_thread")]
    async fn lexemple_domain_md_est_execute_par_les_ressources() {
        let markdown = include_str!("../../sessions/skills/domain.md");
        let blocs: Vec<String> = blocs_rhai(markdown)
            .into_iter()
            .filter(|bloc| bloc.contains("G_resources::"))
            .collect();
        assert!(
            !blocs.is_empty(),
            "domain.md porte un exemple `G_resources` à exécuter"
        );

        let db = real_db().await;
        let ana = utilisateur(&db, "ana").await;
        let mut registre = miryad_core::lymaille::resource_module::ResourceRegistry::new();
        registre.register::<Entity>();
        let module = miryad_core::lymaille::resource_module::resources_module(
            std::sync::Arc::new(registre),
            db.clone(),
            "ana".to_string(),
            None,
        );
        let mut moteur = rhai::Engine::new();
        moteur.register_static_module("G_resources", std::sync::Arc::new(module));

        for bloc in &blocs {
            // Un bloc d'exemple peut empiler des appels : Rhai exige un `;` entre deux
            // instructions, on reconstitue donc les instructions candidate ligne à ligne —
            // le parseur rhai tranche : un candidat qui s'évalue seul est une instruction
            // complète (motif `exemples_evalues` de `../../sessions/toolsets.rs`).
            let mut courant = String::new();
            for ligne in bloc.lines() {
                let t = ligne.trim();
                if t.is_empty() || t.starts_with("//") {
                    continue;
                }
                let candidate = if courant.is_empty() {
                    ligne.to_string()
                } else {
                    format!("{courant}\n{ligne}")
                };
                match moteur.eval::<rhai::Dynamic>(candidate.as_str()) {
                    Ok(_) => courant.clear(),
                    Err(_) => courant = candidate,
                }
            }
            // `courant` vide : l'évaluation de la chaîne vide réussit ; non vide : la
            // dernière instruction candidate échoue — SON erreur est rendue (l'exemple
            // doit s'exécuter tel quel, pas seulement se passer de syntaxe).
            if let Err(erreur) = moteur.eval::<rhai::Dynamic>(courant.as_str()) {
                panic!(
                    "l'exemple de domain.md s'exécute tel quel : {}",
                    message_rhai(*erreur)
                );
            }
        }

        let ligne = Entity::find()
            .filter(Column::Name.eq("maison"))
            .one(&db)
            .await
            .expect("lecture")
            .expect("le groupe « maison » de l'exemple est créé");
        assert_eq!(
            ligne.owner_id, ana,
            "le groupe de l'exemple appartient à l'utilisateur de la session"
        );
        assert_eq!(ligne.projects, serde_json::json!(["home", "box"]));
    }
}
