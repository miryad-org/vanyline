//! Contexte attribué à l'un des projets de l'utilisateur — contrat : `./project_contexts.sdd`.
//! Ressource miryad-core `project-contexts` : au plus une ligne par (`owner_id`, `project`,
//! `slot`) — index unique de la migration
//! `../../migration/m20261228_000001_create_vanyline_project_contexts.rs`.

use miryad_core::auth::AuthPrincipal;
use miryad_core::lymaille::definitions::{
    catalog_context, context_type, private_context_type, user_context,
};
use miryad_core::lymaille::identity::{IdKind, caller_of, classify};
use miryad_core::resource::{AccessPolicy, HookError, MiryadResource};
use sea_orm::ActiveValue;
use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

/// Emplacement « conversation de projet » (`Must` — contrôle `VNL-APP-PCX-001`).
const SLOT_PROJECT: &str = "project";
/// Emplacement « conversation de sandbox » (`Must` — contrôle `VNL-APP-PCX-001`).
const SLOT_SANDBOX: &str = "sandbox";
/// « Emplacement ou projet » (`./project_contexts.sdd` `Raises` — 422).
const CODE_EMPLACEMENT: &str = "VNL-APP-PCX-001";
/// Message fixe de `VNL-APP-PCX-001` — `slot` hors {`project`, `sandbox`} ou `project` vide
/// (`Must`).
const MESSAGE_EMPLACEMENT: &str =
    "slot must be one of: project, sandbox, and project must not be empty";
/// « Contexte inutilisable » (`./project_contexts.sdd` `Raises` — 422).
const CODE_CONTEXTE_INUTILISABLE: &str = "VNL-APP-PCX-002";
/// « Contrôle impossible » (`./project_contexts.sdd` `Raises` — 422).
const CODE_CONTROLE_IMPOSSIBLE: &str = "VNL-APP-PCX-003";
/// Message fixe de `VNL-APP-PCX-002` — le même pour tout contexte inutilisable :
/// l'inexistant et l'interdit ne se distinguent pas (`Must not`).
const MESSAGE_CONTEXTE_INUTILISABLE: &str =
    "context must name one of the author's personal contexts or a catalog context";
/// Message fixe de `VNL-APP-PCX-003` — la cause (panne de base, auteur inconnu, type
/// illisible) est journalisée, jamais rendue au client.
const MESSAGE_CONTROLE_IMPOSSIBLE: &str = "context control could not be completed";

// Consommateurs de production : montage REST (`../../main.rs`) et registre MCP de
// configuration (`../../main.rs`) — même lot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, utoipa::ToSchema, DeriveEntityModel)]
#[schema(as = ProjectContexts)]
#[sea_orm(table_name = "vanyline_project_contexts")]
pub struct Model {
    /// Clé primaire entière auto-incrémentée.
    #[sea_orm(primary_key)]
    #[serde(default)]
    pub id: i32,
    /// Utilisateur miryad-core propriétaire — posé par miryad-core, jamais éditable.
    #[serde(default)]
    pub owner_id: i32,
    /// Nom du projet (`Must` : non vide ; un projet inconnu n'est pas refusé — le hook
    /// n'interroge pas le cluster, la ligne est sans effet).
    pub project: String,
    /// Emplacement : `project` ou `sandbox` (`Must` — contrôle `VNL-APP-PCX-001`).
    pub slot: String,
    /// Contexte attribué : nom d'un contexte personnel de l'auteur ou du catalogue (`G_…`),
    /// jamais `H_…` (`Must` — contrôle `VNL-APP-PCX-002`).
    pub context: String,
    /// Instant de création — posé par le hook à la création et gardé à la mise à jour (`Must` :
    /// `./project_contexts.sdd`) ; la valeur envoyée par le client n'est jamais écrite.
    /// `#[serde(default)]` : les corps REST n'emportent pas ce champ serveur (même motif que
    /// `miryad_core::lymaille::definitions::user_context`, issue #128) — sans lui, un PUT
    /// complet hors `created_at` échouerait la désérialisation (422) avant tout contrôle.
    #[serde(default)]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: DateTimeUtc,
}

/// Aucune relation `SeaORM` déclarée : les accès sont des filtres explicites. L'unicité
/// (`owner_id`, `project`, `slot`) est portée par l'index unique de la migration, pas par une
/// relation.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}

/// Refus fixe de `VNL-APP-PCX-002` — le même pour tout contexte inutilisable : l'inexistant,
/// l'interdit, l'identifiant hôte et le contexte de nature `config` ne se distinguent pas
/// (`Must not` : pas d'oracle d'existence).
fn refus_contexte_inutilisable() -> HookError {
    HookError::with_code(CODE_CONTEXTE_INUTILISABLE, MESSAGE_CONTEXTE_INUTILISABLE)
}

/// Panne de lecture ou de contrôle → « contrôle impossible » (`VNL-APP-PCX-003`, échec fermé :
/// la cause — panne de base, auteur inconnu, type illisible — est journalisée, jamais rendue
/// au client).
fn controle_impossible(cause: impl std::fmt::Display) -> HookError {
    tracing::warn!("contrôle du contexte impossible : {cause}");
    HookError::with_code(CODE_CONTROLE_IMPOSSIBLE, MESSAGE_CONTROLE_IMPOSSIBLE)
}

/// `slot` vaut `project` ou `sandbox` et `project` est non vide (`Must` — contrôle
/// `VNL-APP-PCX-001`). Synchrone : le refus tombe avant toute requête.
fn valider_emplacement(slot: &str, projet: &str) -> Result<(), HookError> {
    if (slot != SLOT_PROJECT && slot != SLOT_SANDBOX) || projet.is_empty() {
        return Err(HookError::with_code(CODE_EMPLACEMENT, MESSAGE_EMPLACEMENT));
    }
    Ok(())
}

/// Nature « config » d'un type de contexte (`Must` : un contexte dont le type est de nature
/// `config` est refusé) — la nature est lue dans la colonne `active` du type
/// (`lymaille::ContextType::session_kind`), même chemin que `../sessions/catalog.rs`. La table
/// se choisit sur le nom de la référence (miryad-core 0.11.0, `DEC-39` — réplique de
/// `Manager::context_type`) : un nom nu (`classify` = `Private`) est un type privé du
/// propriétaire (`miryad_lymaille_user_context_types`, filtré par `OwnerId`), tout le reste
/// (catalogue `G_…`, nom qui ne se classe pas) est lu au catalogue. Un type introuvable ou
/// sans version active reste un « contrôle impossible » (`VNL-APP-PCX-003`).
async fn nature_config<C: sea_orm::ConnectionTrait>(
    db: &C,
    auteur: i32,
    reference: &str,
) -> Result<bool, HookError> {
    let prive = matches!(classify(reference), Ok(IdKind::Private));
    let actif = if prive {
        private_context_type::Entity::find()
            .filter(private_context_type::Column::OwnerId.eq(auteur))
            .filter(private_context_type::Column::Name.eq(reference))
            .one(db)
            .await
            .map_err(controle_impossible)?
            .and_then(|ligne| ligne.active)
    } else {
        context_type::Entity::find()
            .filter(context_type::Column::Name.eq(reference))
            .one(db)
            .await
            .map_err(controle_impossible)?
            .and_then(|ligne| ligne.active)
    };
    let actif = actif.ok_or_else(|| {
        controle_impossible(format!("type de contexte {reference} sans version active"))
    })?;
    let typ: lymaille::ContextType = serde_json::from_value(actif).map_err(controle_impossible)?;
    Ok(typ.session_kind() == Some(lymaille::SessionKind::Config))
}

/// Contrôle du contexte porté (`Must` : contexte personnel de l'auteur ou du catalogue
/// (`G_…`), jamais un identifiant `H_…`, jamais de nature `config`). Un projet inconnu n'est
/// pas interrogé (`Must` : le hook n'interroge pas le cluster). Toute lecture en échec est un
/// « contrôle impossible » (`VNL-APP-PCX-003`) ; absent et interdit rendent le même refus
/// `VNL-APP-PCX-002` (`Must not` : pas d'oracle d'existence).
async fn controler_contexte<C: sea_orm::ConnectionTrait>(
    db: &C,
    auteur: i32,
    contexte: &str,
) -> Result<(), HookError> {
    // Préfixe hôte (`H_…`, casse réservée) : jamais attribuable, sans requête. Le nom n'est pas
    // nécessairement ASCII : `get(..2)` vaut `None` dès que les deux premiers octets ne forment
    // pas une frontière de caractère (`aé`) — le nom passe alors au contrôle en base.
    if contexte
        .get(..2)
        .is_some_and(|prefixe| prefixe.eq_ignore_ascii_case("H_"))
    {
        return Err(refus_contexte_inutilisable());
    }
    let prive = user_context::Entity::find()
        .filter(user_context::Column::OwnerId.eq(auteur))
        .filter(user_context::Column::Name.eq(contexte))
        .one(db)
        .await
        .map_err(controle_impossible)?;
    let reference = if let Some(ligne) = prive {
        ligne.context_type
    } else {
        let catalogue = catalog_context::Entity::find()
            .filter(catalog_context::Column::Name.eq(contexte))
            .one(db)
            .await
            .map_err(controle_impossible)?;
        match catalogue {
            Some(ligne) => ligne.context_type,
            None => return Err(refus_contexte_inutilisable()),
        }
    };
    if let Some(nom_type) = reference
        && nature_config(db, auteur, &nom_type).await?
    {
        return Err(refus_contexte_inutilisable());
    }
    Ok(())
}

/// Corps de [`MiryadResource::before_create`] : `slot` et `project` validés d'abord
/// (`VNL-APP-PCX-001`, avant toute requête), puis le `context` contrôlé contre le catalogue et
/// les contextes personnels de l'auteur (`VNL-APP-PCX-002` / `VNL-APP-PCX-003`), puis
/// `created_at` posé à l'heure du serveur (`Must`) — un corps REST sans ce champ vaut l'époque
/// Unix après désérialisation, jamais la valeur écrite. Un champ absent du corps vaut sa forme
/// vide (`""`) — refusée par les contrôleurs.
async fn valider_creation<C: sea_orm::ConnectionTrait>(
    db: &C,
    mut active: ActiveModel,
    principal: &AuthPrincipal,
) -> Result<ActiveModel, HookError> {
    let slot = match &active.slot {
        ActiveValue::Set(v) | ActiveValue::Unchanged(v) => v.as_str(),
        ActiveValue::NotSet => "",
    };
    let projet = match &active.project {
        ActiveValue::Set(v) | ActiveValue::Unchanged(v) => v.as_str(),
        ActiveValue::NotSet => "",
    };
    valider_emplacement(slot, projet)?;
    let contexte = match &active.context {
        ActiveValue::Set(v) | ActiveValue::Unchanged(v) => v.clone(),
        ActiveValue::NotSet => String::new(),
    };
    let auteur = caller_of(db, &principal.subject).await.map_err(|cause| {
        tracing::warn!(
            "résolution de l'auteur {} échouée : {cause}",
            principal.subject
        );
        controle_impossible(cause)
    })?;
    controler_contexte(db, auteur.user_id, &contexte).await?;
    active.created_at = ActiveValue::Set(chrono::Utc::now());
    Ok(active)
}

/// Corps de [`MiryadResource::before_update`] : le `slot` et le `project` portés sont
/// revalidés (`VNL-APP-PCX-001`), le `context` porté contrôlé comme à la création
/// (`VNL-APP-PCX-002` / `VNL-APP-PCX-003`) ; un champ absent du corps n'est pas porté, donc
/// pas revalidé. `created_at` est remis non porté (`Must` : gardé à la mise à jour — la valeur
/// envoyée par le client n'est jamais écrite).
async fn valider_mise_a_jour<C: sea_orm::ConnectionTrait>(
    db: &C,
    mut active: ActiveModel,
    principal: &AuthPrincipal,
) -> Result<ActiveModel, HookError> {
    // `created_at` n'est jamais porté (`Must`) : remis non porté dès l'entrée, donc exclu de la
    // clause `SET` quelle que soit la sortie du hook — y compris la sortie anticipée ci-dessous.
    active.created_at = ActiveValue::NotSet;
    if let ActiveValue::Set(slot) | ActiveValue::Unchanged(slot) = &active.slot
        && slot != SLOT_PROJECT
        && slot != SLOT_SANDBOX
    {
        return Err(HookError::with_code(CODE_EMPLACEMENT, MESSAGE_EMPLACEMENT));
    }
    if let ActiveValue::Set(projet) | ActiveValue::Unchanged(projet) = &active.project
        && projet.is_empty()
    {
        return Err(HookError::with_code(CODE_EMPLACEMENT, MESSAGE_EMPLACEMENT));
    }
    let contexte = match &active.context {
        ActiveValue::Set(v) | ActiveValue::Unchanged(v) => v.clone(),
        ActiveValue::NotSet => return Ok(active),
    };
    let auteur = caller_of(db, &principal.subject).await.map_err(|cause| {
        tracing::warn!(
            "résolution de l'auteur {} échouée : {cause}",
            principal.subject
        );
        controle_impossible(cause)
    })?;
    controler_contexte(db, auteur.user_id, &contexte).await?;
    Ok(active)
}

impl MiryadResource for Entity {
    fn resource_name() -> &'static str {
        "project-contexts"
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
        _existing: &Self::Model,
        principal: &AuthPrincipal,
    ) -> impl std::future::Future<Output = Result<Self::ActiveModel, HookError>> + Send
    where
        C: sea_orm::ConnectionTrait,
        Self::ActiveModel: Send,
    {
        valider_mise_a_jour(db, active, principal)
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {

    use super::*;
    use crate::db::test_support::real_db;
    use miryad_core::lymaille::definitions::{catalog_context, context_type, user_context};
    use sea_orm::ActiveValue::NotSet;
    use sea_orm::ActiveValue::Set;
    use sea_orm::DatabaseConnection;
    use sea_orm::EntityTrait;
    use sea_orm::IntoActiveModel;

    /// Connexion factice pour les hooks qui ne consultent pas la base (`VNL-APP-PCX-001`
    /// tombe avant toute requête) et pour la panne de base de `VNL-APP-PCX-003` (buffer de
    /// requêtes vide : toute lecture échoue) — même motif que `mock_db` des tests de
    /// `./screen_toolsets.rs`.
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
    fn creation(project: &str, slot: &str, context: &str) -> ActiveModel {
        ActiveModel {
            id: NotSet,
            owner_id: Set(0),
            project: Set(project.to_string()),
            slot: Set(slot.to_string()),
            context: Set(context.to_string()),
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

    /// Instant de l'époque Unix — la valeur que `#[serde(default)]` donne à `created_at` dans
    /// un corps REST qui ne l'envoie pas, puis que `mark_all_set` (miryad-core `rest/core`)
    /// marque `Set` : c'est ce que le hook doit remplacer, jamais ce qui est écrit.
    fn epoque_unix() -> DateTimeUtc {
        chrono::DateTime::from_timestamp(0, 0).expect("l'époque Unix est representable")
    }

    /// Pose un contexte personnel (`miryad_lymaille_user_contexts`) — le hook ne lit que
    /// `name` et `context_type` : le JSON `context` est un placeholder.
    async fn contexte_personnel(
        db: &DatabaseConnection,
        owner: i32,
        nom: &str,
        type_reference: Option<&str>,
    ) {
        user_context::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            name: Set(nom.to_string()),
            context: Set(serde_json::json!({"name": nom})),
            context_type: Set(type_reference.map(str::to_string)),
            created_at: Set(chrono::Utc::now()),
        }
        .insert(db)
        .await
        .expect("contexte personnel posé");
    }

    /// Pose un contexte du catalogue (`miryad_lymaille_catalog_contexts`).
    async fn contexte_catalogue(db: &DatabaseConnection, nom: &str, type_reference: Option<&str>) {
        catalog_context::ActiveModel {
            id: NotSet,
            name: Set(nom.to_string()),
            context: Set(serde_json::json!({"name": nom})),
            context_type: Set(type_reference.map(str::to_string)),
            created_at: Set(chrono::Utc::now()),
            managed_by: Set(None),
            managed_version: Set(None),
            managed_digest: Set(None),
        }
        .insert(db)
        .await
        .expect("contexte du catalogue posé");
    }

    /// Pose un type de contexte du catalogue (`miryad_lymaille_catalog_context_types`) avec
    /// une version active de la nature donnée — la colonne `active` porte le JSON d'un
    /// `lymaille::ContextType` (forme publiée par `../sessions/catalog.rs`).
    async fn type_contexte(
        db: &DatabaseConnection,
        nom: &str,
        session_kind: lymaille::SessionKind,
    ) {
        let active = serde_json::json!({
            "name": nom,
            "version": "1.0.0",
            "schema": { "type": "object" },
            "roles": [],
            "includes": [],
            "session_kind": session_kind,
        });
        context_type::ActiveModel {
            id: NotSet,
            name: Set(nom.to_string()),
            version: Set("1.0.0".to_string()),
            allowed_agents: Set(serde_json::json!([])),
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
        .expect("type de contexte posé");
    }

    /// Pose un type de contexte PRIVÉ (`miryad_lymaille_user_context_types`) de `owner`, avec
    /// une version active de la nature donnée — colonnes de
    /// `miryad_core::lymaille::definitions::private_context_type` (pas de `script_grants`, pas de
    /// `managed_*` : un type privé n'accorde aucun droit de script). L'insertion directe
    /// contourne les hooks miryad-core (motif déjà documenté pour [`type_contexte`]).
    async fn type_prive(
        db: &DatabaseConnection,
        owner: i32,
        nom: &str,
        session_kind: lymaille::SessionKind,
    ) {
        use miryad_core::lymaille::definitions::private_context_type;
        let active = serde_json::json!({
            "name": nom,
            "version": "1.0.0",
            "schema": { "type": "object" },
            "roles": [],
            "includes": [],
            "session_kind": session_kind,
        });
        private_context_type::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            name: Set(nom.to_string()),
            version: Set("1.0.0".to_string()),
            allowed_agents: Set(serde_json::json!([])),
            active: Set(Some(active)),
            draft: Set(None),
            created_at: Set(chrono::Utc::now()),
        }
        .insert(db)
        .await
        .expect("type de contexte privé posé");
    }

    /// `Exposes` : contrat de ressource — nom, politiques `OwnerOnly` en lecture ET en
    /// écriture, colonne propriétaire. (Aucune colonne filtrable n'est contractée.)
    #[test]
    fn contrat_de_ressource() {
        assert_eq!(Entity::resource_name(), "project-contexts");
        assert_eq!(Entity::read_policy(), AccessPolicy::OwnerOnly);
        assert_eq!(Entity::write_policy(), AccessPolicy::OwnerOnly);
        assert!(matches!(Entity::owner_column(), Some(Column::OwnerId)));
    }

    /// `Must` / `Raises` : `slot` hors {`project`, `sandbox`} ou `project` vide —
    /// `VNL-APP-PCX-001`, avant toute requête (connexion factice : le refus tombe avant la
    /// première lecture).
    #[tokio::test]
    async fn emplacement_hors_contrat_refuse() {
        for (project, slot) in [
            ("p", "home"),
            ("p", ""),
            ("p", "Project"),
            ("p", "config"),
            ("", "project"),
            ("", "sandbox"),
        ] {
            let refus = Entity::before_create(
                &mock_db(),
                creation(project, slot, "forge"),
                &principal_ana(),
            )
            .await
            .expect_err("emplacement hors contrat refusé");
            assert_eq!(
                refus.code.as_deref(),
                Some("VNL-APP-PCX-001"),
                "({project:?}, {slot:?}) doit porter VNL-APP-PCX-001"
            );
        }
    }

    /// Scenario: `attribuer un contexte` — le contexte personnel `forge` d'Ana est accepté ;
    /// la ligne s'écrit à son nom ; une seconde pour (`p`, `project`) est refusée par
    /// l'index unique ; les clés voisines (autre slot, autre projet, autre propriétaire)
    /// passent.
    #[tokio::test]
    async fn attribuer_un_contexte() {
        let db = real_db().await;
        let ana = utilisateur(&db, "ana").await;
        let bob = utilisateur(&db, "bob").await;
        contexte_personnel(&db, ana, "forge", None).await;

        // Le hook accepte le contexte personnel de l'auteur.
        Entity::before_create(&db, creation("p", "project", "forge"), &principal_ana())
            .await
            .expect("contexte personnel d'Ana accepté");

        let ligne = |owner: i32, project: &str, slot: &str, context: &str| {
            Entity::insert(ActiveModel {
                id: NotSet,
                owner_id: Set(owner),
                project: Set(project.to_string()),
                slot: Set(slot.to_string()),
                context: Set(context.to_string()),
                created_at: NotSet,
            })
        };
        ligne(ana, "p", "project", "forge")
            .exec(&db)
            .await
            .expect("première ligne posée");
        let refus = ligne(ana, "p", "project", "forge")
            .exec(&db)
            .await
            .expect_err("la seconde ligne (p, project) est refusée");
        assert!(
            refus.to_string().contains("UNIQUE"),
            "le refus doit venir de l'index unique, got: {refus}"
        );
        ligne(ana, "p", "sandbox", "forge")
            .exec(&db)
            .await
            .expect("un autre slot pour le même projet");
        ligne(ana, "q", "project", "forge")
            .exec(&db)
            .await
            .expect("un autre projet pour le même slot");
        ligne(bob, "p", "project", "forge")
            .exec(&db)
            .await
            .expect("l'unicité est par propriétaire");
    }

    /// Scenario: `contexte inutilisable` — le contexte d'un autre utilisateur, un identifiant
    /// `H_project_p`, un contexte de nature `config` (personnel et du catalogue), un contexte
    /// inexistant, un identifiant invalide : tous refusés `VNL-APP-PCX-002`, même message
    /// fixe (l'inexistant et l'interdit ne se distinguent pas — `Must not`).
    #[tokio::test]
    async fn contexte_inutilisable_refuse() {
        let db = real_db().await;
        let ana = utilisateur(&db, "ana").await;
        let bob = utilisateur(&db, "bob").await;
        contexte_personnel(&db, bob, "forge", None).await;
        type_contexte(&db, "G_nature_config", lymaille::SessionKind::Config).await;
        contexte_personnel(&db, ana, "config_ctx", Some("G_nature_config")).await;
        contexte_catalogue(&db, "G_config_ctx", Some("G_nature_config")).await;

        let cas = [
            "forge",        // contexte de Bob — introuvable sous Ana
            "fantome",      // inexistant
            "H_project_p",  // identifiant hôte — jamais attribuable
            "h_project_p",  // casse de préfixe réservée — identifiant invalide
            "config_ctx",   // de nature config (personnel)
            "G_config_ctx", // de nature config (catalogue)
            "",             // vide — identifiant invalide
        ];
        let mut reference: Option<String> = None;
        for contexte in cas {
            let refus =
                Entity::before_create(&db, creation("p", "project", contexte), &principal_ana())
                    .await
                    .expect_err("contexte inutilisable refusé");
            assert_eq!(
                refus.code.as_deref(),
                Some("VNL-APP-PCX-002"),
                "contexte {contexte:?} doit porter VNL-APP-PCX-002"
            );
            match &reference {
                None => reference = Some(refus.message.clone()),
                Some(attendu) => assert_eq!(
                    &refus.message, attendu,
                    "inexistant et interdit doivent porter le même message fixe"
                ),
            }
        }
    }

    /// `Must` : les contextes acceptés — personnel de l'auteur sans type, personnel de nature
    /// `Work`, du catalogue sans type ou de nature `Work` ; et un projet inconnu n'est pas
    /// refusé (le hook n'interroge pas le cluster — la ligne est sans effet).
    #[tokio::test]
    async fn contextes_acceptes() {
        let db = real_db().await;
        let ana = utilisateur(&db, "ana").await;
        contexte_personnel(&db, ana, "forge", None).await;
        type_contexte(&db, "G_nature_work", lymaille::SessionKind::Work).await;
        contexte_personnel(&db, ana, "work_ctx", Some("G_nature_work")).await;
        contexte_catalogue(&db, "G_partage", None).await;
        contexte_catalogue(&db, "G_partage_work", Some("G_nature_work")).await;

        for contexte in ["forge", "work_ctx", "G_partage", "G_partage_work"] {
            match Entity::before_create(&db, creation("p", "project", contexte), &principal_ana())
                .await
            {
                Ok(_) => {}
                Err(refus) => panic!(
                    "contexte {contexte} doit être accepté, refus {} : {}",
                    refus.code.as_deref().unwrap_or("sans code"),
                    refus.message
                ),
            }
        }
        // Un projet inconnu n'est pas refusé (`Must` : la ligne est sans effet).
        Entity::before_create(
            &db,
            creation("projet-inexistant", "sandbox", "forge"),
            &principal_ana(),
        )
        .await
        .expect("projet inconnu non refusé");
    }

    /// Scenario: `un contexte à type privé s'attribue` (`./project_contexts.sdd`) — le type
    /// privé `mon_type` (nature `work`) d'Ana et son contexte `forge` qui le désigne par ce nom
    /// nu : l'attribution est acceptée ; le type privé d'un autre utilisateur n'est jamais lu
    /// (la recherche filtrée par propriétaire le rend « absent » → `VNL-APP-PCX-003`, jamais
    /// `VNL-APP-PCX-002`) ; de nature `config`, il est refusé comme un type du catalogue
    /// (`VNL-APP-PCX-002`).
    #[tokio::test]
    async fn un_contexte_a_type_prive_s_attribue() {
        let db = real_db().await;
        let ana = utilisateur(&db, "ana").await;
        let bob = utilisateur(&db, "bob").await;
        // Le type privé d'Ana (nature work) et son contexte `forge` qui le désigne par nom nu.
        type_prive(&db, ana, "mon_type", lymaille::SessionKind::Work).await;
        contexte_personnel(&db, ana, "forge", Some("mon_type")).await;

        Entity::before_create(&db, creation("p", "project", "forge"), &principal_ana())
            .await
            .expect("le contexte à type privé d'Ana est accepté");

        // Le type privé d'un autre utilisateur n'est jamais lu : le nom nu `prive_de_bob`
        // n'existe pas sous Ana — la recherche filtrée par propriétaire ne le voit pas, la
        // référence tombe en « type absent » → contrôle impossible `VNL-APP-PCX-003`
        // (comportement existant pour une référence de type introuvable, échec fermé) — et
        // surtout JAMAIS `VNL-APP-PCX-002` : le type de nature `config` de Bob n'a pas été lu.
        type_prive(&db, bob, "prive_de_bob", lymaille::SessionKind::Config).await;
        contexte_personnel(&db, ana, "ctx-bob", Some("prive_de_bob")).await;
        let refus =
            Entity::before_create(&db, creation("p", "project", "ctx-bob"), &principal_ana())
                .await
                .expect_err("le type privé de Bob n'est pas lu sous Ana");
        assert_eq!(
            refus.code.as_deref(),
            Some("VNL-APP-PCX-003"),
            "le type privé de Bob doit rester « absent » sous Ana : VNL-APP-PCX-003, jamais VNL-APP-PCX-002"
        );

        // De nature `config`, le type privé est refusé comme un type du catalogue.
        type_prive(&db, ana, "prive_config", lymaille::SessionKind::Config).await;
        contexte_personnel(&db, ana, "ctx-config", Some("prive_config")).await;
        let refus = Entity::before_create(
            &db,
            creation("p", "project", "ctx-config"),
            &principal_ana(),
        )
        .await
        .expect_err("le type privé de nature config est refusé");
        assert_eq!(
            refus.code.as_deref(),
            Some("VNL-APP-PCX-002"),
            "le type privé de nature config doit porter VNL-APP-PCX-002"
        );
    }

    /// `Raises` : `VNL-APP-PCX-003` (« contrôle impossible ») — panne de base (connexion
    /// factice : la première lecture du hook échoue) ou auteur inconnu (`caller_of` en
    /// erreur : aucun compte `miryad_users` pour le `subject`).
    #[tokio::test]
    async fn controle_impossible_pcx_003() {
        let refus = Entity::before_create(
            &mock_db(),
            creation("p", "project", "forge"),
            &principal_ana(),
        )
        .await
        .expect_err("panne de base → contrôle impossible");
        assert_eq!(refus.code.as_deref(), Some("VNL-APP-PCX-003"));

        let db = real_db().await;
        let principal_inconnu = AuthPrincipal {
            subject: "fantome".to_string(),
            email: None,
            preferred_username: None,
            source: miryad_core::auth::PrincipalSource::ApiToken { token_id: 1 },
        };
        let refus =
            Entity::before_create(&db, creation("p", "project", "forge"), &principal_inconnu)
                .await
                .expect_err("auteur inconnu → contrôle impossible");
        assert_eq!(refus.code.as_deref(), Some("VNL-APP-PCX-003"));
    }

    /// `Must` (écriture) : la mise à jour revalide le `context` porté contre le propriétaire
    /// de la ligne (`VNL-APP-PCX-002`) et la forme de `slot` / `project` portés
    /// (`VNL-APP-PCX-001`) ; un contexte conforme est accepté.
    #[tokio::test]
    async fn mise_a_jour_revalidee() {
        let db = real_db().await;
        let ana = utilisateur(&db, "ana").await;
        let bob = utilisateur(&db, "bob").await;
        contexte_personnel(&db, ana, "forge", None).await;
        contexte_personnel(&db, bob, "prive-bob", None).await;

        let existante = Model {
            id: 1,
            owner_id: ana,
            project: "p".to_string(),
            slot: "project".to_string(),
            context: "forge".to_string(),
            created_at: chrono::Utc::now(),
        };

        // Contexte porté vers celui de Bob : refusé (introuvable sous le propriétaire).
        let vers_bob = ActiveModel {
            context: Set("prive-bob".to_string()),
            ..existante.clone().into_active_model()
        };
        let refus = Entity::before_update(&db, vers_bob, &existante, &principal_ana())
            .await
            .expect_err("contexte d'autrui refusé à la mise à jour");
        assert_eq!(refus.code.as_deref(), Some("VNL-APP-PCX-002"));

        // Contexte porté hôte : refusé.
        let vers_hote = ActiveModel {
            context: Set("H_project_p".to_string()),
            ..existante.clone().into_active_model()
        };
        let refus = Entity::before_update(&db, vers_hote, &existante, &principal_ana())
            .await
            .expect_err("contexte hôte refusé à la mise à jour");
        assert_eq!(refus.code.as_deref(), Some("VNL-APP-PCX-002"));

        // `slot` porté hors contrat : refusé.
        let slot_invalide = ActiveModel {
            slot: Set("home".to_string()),
            ..existante.clone().into_active_model()
        };
        let refus = Entity::before_update(&db, slot_invalide, &existante, &principal_ana())
            .await
            .expect_err("slot hors contrat refusé à la mise à jour");
        assert_eq!(refus.code.as_deref(), Some("VNL-APP-PCX-001"));

        // `project` porté vide : refusé.
        let projet_vide = ActiveModel {
            project: Set(String::new()),
            ..existante.clone().into_active_model()
        };
        let refus = Entity::before_update(&db, projet_vide, &existante, &principal_ana())
            .await
            .expect_err("project vide refusé à la mise à jour");
        assert_eq!(refus.code.as_deref(), Some("VNL-APP-PCX-001"));

        // Contexte conforme porté : accepté.
        let conforme = ActiveModel {
            context: Set("forge".to_string()),
            ..existante.clone().into_active_model()
        };
        assert!(
            Entity::before_update(&db, conforme, &existante, &principal_ana())
                .await
                .is_ok(),
            "mise à jour conforme acceptée"
        );
    }

    /// Scenario: `nom accentué` — un contexte personnel au nom accentué (`bébé`) est accepté ;
    /// un nom accentué inconnu (`aé`) est refusé `VNL-APP-PCX-002`. Le contrôle du préfixe hôte
    /// ne doit jamais découper un nom au milieu d'un caractère (le `contexte[..2]` par octets
    /// paniquait sur `aé` — « sans panique » du Scenario).
    #[tokio::test]
    async fn nom_accentue() {
        let db = real_db().await;
        let ana = utilisateur(&db, "ana").await;
        contexte_personnel(&db, ana, "bébé", None).await;

        Entity::before_create(&db, creation("p", "project", "bébé"), &principal_ana())
            .await
            .expect("le contexte personnel accentué d'Ana est accepté");

        let refus = Entity::before_create(&db, creation("p", "project", "aé"), &principal_ana())
            .await
            .expect_err("le nom accentué inconnu est refusé");
        assert_eq!(
            refus.code.as_deref(),
            Some("VNL-APP-PCX-002"),
            "le nom accentué inconnu doit porter VNL-APP-PCX-002"
        );
    }

    /// Scenario: `date posée par le serveur` — une écriture dont le corps ne porte pas
    /// `created_at` (corps REST : `#[serde(default)]` → l'époque Unix, marquée `Set` par
    /// `mark_all_set`) voit la ligne porter l'heure de sa création ; une mise à jour qui en
    /// envoie une ne la change pas — la valeur du client n'est jamais écrite.
    #[tokio::test]
    async fn date_posee_par_le_serveur() {
        let db = real_db().await;
        let ana = utilisateur(&db, "ana").await;
        contexte_personnel(&db, ana, "forge", None).await;

        let avant = chrono::Utc::now();
        let corps = ActiveModel {
            created_at: Set(epoque_unix()),
            ..creation("p", "project", "forge")
        };
        let pose = Entity::before_create(&db, corps, &principal_ana())
            .await
            .expect("création acceptée");
        let attendu = match &pose.created_at {
            ActiveValue::Set(instant) => *instant,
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
        assert_eq!(
            existante.created_at, attendu,
            "la ligne porte l'heure de sa création"
        );

        // Mise à jour qui envoie une `created_at` : ni le hook ni la ligne ne l'écrivent.
        let portee = ActiveModel {
            created_at: Set(epoque_unix()),
            context: Set("forge".to_string()),
            ..existante.clone().into_active_model()
        };
        let rendu = Entity::before_update(&db, portee, &existante, &principal_ana())
            .await
            .expect("mise à jour conforme acceptée");
        assert!(
            matches!(
                rendu.created_at,
                ActiveValue::NotSet | ActiveValue::Unchanged(_)
            ),
            "la created_at portée par le client ne doit pas être écrite : {:?}",
            rendu.created_at
        );
        rendu.update(&db).await.expect("mise à jour écrite");
        let relue = Entity::find_by_id(id)
            .one(&db)
            .await
            .expect("lecture")
            .expect("ligne");
        assert_eq!(
            relue.created_at, attendu,
            "created_at inchangée après une mise à jour qui en envoie une"
        );
    }
}
