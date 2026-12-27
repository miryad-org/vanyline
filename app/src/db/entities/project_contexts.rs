//! Contexte attribué à l'un des projets de l'utilisateur — contrat : `./project_contexts.sdd`.
//! Ressource miryad-core `project-contexts` : au plus une ligne par (`owner_id`, `project`,
//! `slot`) — index unique de la migration
//! `../../migration/m20261228_000001_create_vanyline_project_contexts.rs`.
//! Squelette TDD : les hooks sont des stubs à ce stade, les tests portent les Scenario.

use miryad_core::auth::AuthPrincipal;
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
    /// Instant de création — défaut de la base (migration), jamais posé par le hook.
    #[schema(value_type = String, format = DateTime)]
    pub created_at: DateTimeUtc,
}

/// Aucune relation `SeaORM` déclarée : les accès sont des filtres explicites. L'unicité
/// (`owner_id`, `project`, `slot`) est portée par l'index unique de la migration, pas par une
/// relation.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}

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

    /// Squelette TDD : stub — le corps arrive avec l'implémentation (`./project_contexts.sdd`).
    fn before_create<C>(
        _db: &C,
        active: Self::ActiveModel,
        _principal: &AuthPrincipal,
    ) -> impl std::future::Future<Output = Result<Self::ActiveModel, HookError>> + Send
    where
        C: sea_orm::ConnectionTrait,
        Self::ActiveModel: Send,
    {
        std::future::ready(Ok(active))
    }

    /// Squelette TDD : stub — le corps arrive avec l'implémentation (`./project_contexts.sdd`).
    fn before_update<C>(
        _db: &C,
        active: Self::ActiveModel,
        _existing: &Self::Model,
        _principal: &AuthPrincipal,
    ) -> impl std::future::Future<Output = Result<Self::ActiveModel, HookError>> + Send
    where
        C: sea_orm::ConnectionTrait,
        Self::ActiveModel: Send,
    {
        std::future::ready(Ok(active))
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
    use sea_orm::ActiveModelTrait as _;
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
    async fn type_contexte(db: &DatabaseConnection, nom: &str, session_kind: lymaille::SessionKind) {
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
            "forge",       // contexte de Bob — introuvable sous Ana
            "fantome",     // inexistant
            "H_project_p", // identifiant hôte — jamais attribuable
            "h_project_p", // casse de préfixe réservée — identifiant invalide
            "config_ctx",  // de nature config (personnel)
            "G_config_ctx", // de nature config (catalogue)
            "",            // vide — identifiant invalide
        ];
        let mut reference: Option<String> = None;
        for contexte in cas {
            let refus = Entity::before_create(
                &db,
                creation("p", "project", contexte),
                &principal_ana(),
            )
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
                    &refus.message,
                    attendu,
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
        let refus = Entity::before_create(
            &db,
            creation("p", "project", "forge"),
            &principal_inconnu,
        )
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
}