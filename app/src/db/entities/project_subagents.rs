//! Sous-agents disponibles d'un projet — contrat : `./project_subagents.sdd`.
//! Ressource miryad-core `project-subagents` : au plus une ligne par (`owner_id`, `project`) —
//! index unique de la migration
//! `../../migration/m20261228_000002_create_vanyline_project_subagents.rs`.

use miryad_core::auth::AuthPrincipal;
use miryad_core::lymaille::definitions::{agent, private_agent};
use miryad_core::lymaille::identity::caller_of;
use miryad_core::resource::{AccessPolicy, HookError, MiryadResource};
use sea_orm::ActiveValue;
use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

/// « Projet » (`./project_subagents.sdd` `Raises` — 422).
const CODE_PROJET: &str = "VNL-APP-PSA-001";
/// « Agent inutilisable » (`./project_subagents.sdd` `Raises` — 422).
const CODE_AGENT_INUTILISABLE: &str = "VNL-APP-PSA-002";
/// « Contrôle impossible » (`./project_subagents.sdd` `Raises` — 422).
const CODE_CONTROLE_IMPOSSIBLE: &str = "VNL-APP-PSA-003";
/// Message fixe de `VNL-APP-PSA-001` — un projet absent ou vide est refusé (`Must`).
const MESSAGE_PROJET_VIDE: &str = "project must not be empty";
/// Message fixe de `VNL-APP-PSA-002` — le même pour tout agent inutilisable : l'inexistant,
/// l'interdit et l'agent principal ne se distinguent pas (`Must not`).
const MESSAGE_AGENT_INUTILISABLE: &str =
    "agent must name one of the author's personal subagents or a catalog subagent";
/// Message fixe de `VNL-APP-PSA-003` — la cause (panne de base, auteur inconnu) est
/// journalisée, jamais rendue au client.
const MESSAGE_CONTROLE_IMPOSSIBLE: &str = "subagent control could not be completed";
/// Nature d'un sous-agent (`lymaille::AgentKind::Sub`) — seul `kind` admissible dans la liste
/// (`Must` : chaque nom désigne un sous-agent ; un agent principal, `work` ou `config`, est
/// inutilisable comme un interdit).
const NATURE_SUB: &str = "sub";

// Consommateur de production : montage REST (`../../main.rs`) et registre MCP de
// configuration (`../../main.rs`) — même lot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, utoipa::ToSchema, DeriveEntityModel)]
#[schema(as = ProjectSubagents)]
#[sea_orm(table_name = "vanyline_project_subagents")]
pub struct Model {
    /// Clé primaire entière auto-incrémentée.
    #[sea_orm(primary_key)]
    #[serde(default)]
    pub id: i32,
    /// Utilisateur miryad-core propriétaire — posé par miryad-core, jamais éditable.
    #[serde(default)]
    pub owner_id: i32,
    /// Nom du projet (`Must` : non vide — contrôle `VNL-APP-PSA-001`).
    pub project: String,
    /// Sous-agents disponibles dans les conversations de ce projet (`Must` : chaque nom
    /// désigne à l'écriture un sous-agent lisible par l'auteur — privé à lui ou du catalogue —
    /// de nature `sub` ; les doublons sont retirés ; une liste vide est permise : aucune
    /// délégation dans ce projet). Tableau JSON de noms — forme contrôlée par le hook
    /// (`VNL-APP-PSA-002`), même motif que `./screen_toolsets.rs`.
    pub agents: serde_json::Value,
    /// Instant de création — posé par le hook à la création et gardé à la mise à jour (`Must` :
    /// `./project_subagents.sdd`) ; la valeur envoyée par le client n'est jamais écrite.
    /// `#[serde(default)]` : les corps REST n'emportent pas ce champ serveur (même motif que
    /// `miryad_core::lymaille::definitions::user_context`, issue #128) — sans lui, un PUT
    /// complet hors `created_at` échouerait la désérialisation (422) avant tout contrôle.
    #[serde(default)]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: DateTimeUtc,
}

/// Aucune relation `SeaORM` déclarée : les accès sont des filtres explicites. L'unicité
/// (`owner_id`, `project`) est portée par l'index unique de la migration, pas par une relation.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}

/// Contrôle des noms (`Must` : chaque nom désigne à l'écriture un sous-agent lisible par
/// l'auteur — privé à lui ou du catalogue — de nature `sub`). Toute lecture en échec est un
/// « contrôle impossible » (`VNL-APP-PSA-003`, échec fermé, cause journalisée) ; absent et
/// interdit rendent le même refus `VNL-APP-PSA-002` (`Must not` : pas d'oracle d'existence —
/// un agent principal, `work` ou `config`, est inutilisable comme un interdit).
async fn controler_noms<C: sea_orm::ConnectionTrait>(
    db: &C,
    auteur: i32,
    noms: &[String],
) -> Result<(), HookError> {
    for nom in noms {
        let prive = private_agent::Entity::find()
            .filter(private_agent::Column::OwnerId.eq(auteur))
            .filter(private_agent::Column::AgentId.eq(nom))
            .filter(private_agent::Column::Kind.eq(NATURE_SUB))
            .one(db)
            .await
            .map_err(|cause| {
                tracing::warn!("lecture des agents privés pour {nom} échouée : {cause}");
                HookError::with_code(CODE_CONTROLE_IMPOSSIBLE, MESSAGE_CONTROLE_IMPOSSIBLE)
            })?;
        if prive.is_some() {
            continue;
        }
        let catalogue = agent::Entity::find()
            .filter(agent::Column::AgentId.eq(nom))
            .filter(agent::Column::Kind.eq(NATURE_SUB))
            .one(db)
            .await
            .map_err(|cause| {
                tracing::warn!("lecture du catalogue d'agents pour {nom} échouée : {cause}");
                HookError::with_code(CODE_CONTROLE_IMPOSSIBLE, MESSAGE_CONTROLE_IMPOSSIBLE)
            })?;
        if catalogue.is_none() {
            return Err(HookError::with_code(
                CODE_AGENT_INUTILISABLE,
                MESSAGE_AGENT_INUTILISABLE,
            ));
        }
    }
    Ok(())
}

/// Les noms de la liste portée (`Must` : « chaque nom désigne à l'écriture un sous-agent
/// lisible par l'auteur »). Une forme qui ne peut pas être une liste de noms — non tableau,
/// élément non chaîne — ne désigne rien : refus `VNL-APP-PSA-002`, même message fixe que
/// tout agent inutilisable (la spec ne contracte pas de code dédié à la forme : lecture
/// élargie de « chaque nom », tracée au rapport d'implémentation).
fn noms_de(brut: &serde_json::Value) -> Result<Vec<String>, HookError> {
    let refus = || HookError::with_code(CODE_AGENT_INUTILISABLE, MESSAGE_AGENT_INUTILISABLE);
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

/// Retire les doublons en conservant l'ordre de première occurrence (`Must` : « les doublons
/// sont retirés »).
fn sans_doublons(liste: &[String]) -> Vec<String> {
    let mut vus: Vec<String> = Vec::with_capacity(liste.len());
    for nom in liste {
        if !vus.contains(nom) {
            vus.push(nom.clone());
        }
    }
    vus
}

/// La liste dedupliquée en tableau JSON (`Must` : « les doublons sont retirés », ordre de
/// première occurrence conservé) — réécriture du champ porté par le hook.
fn liste_json(noms: &[String]) -> serde_json::Value {
    serde_json::Value::Array(
        sans_doublons(noms)
            .into_iter()
            .map(serde_json::Value::String)
            .collect(),
    )
}

/// Corps de [`MiryadResource::before_create`] : `project` non vide (`VNL-APP-PSA-001`, avant
/// toute requête — un `project` absent du corps vaut vide), puis la forme de la liste et
/// chaque nom de `agents` contrôlés comme sous-agents lisibles par l'auteur
/// (`VNL-APP-PSA-002` / `VNL-APP-PSA-003`) et doublons retirés, puis `created_at` posé à
/// l'heure du serveur (`Must`) — un corps REST sans ce champ vaut l'époque Unix après
/// désérialisation, jamais la valeur écrite. Une liste vide est permise : aucune délégation
/// dans ce projet (`Must`).
async fn valider_creation<C: sea_orm::ConnectionTrait>(
    db: &C,
    mut active: ActiveModel,
    principal: &AuthPrincipal,
) -> Result<ActiveModel, HookError> {
    let projet = match &active.project {
        ActiveValue::Set(v) | ActiveValue::Unchanged(v) => v.as_str(),
        ActiveValue::NotSet => "",
    };
    if projet.is_empty() {
        return Err(HookError::with_code(CODE_PROJET, MESSAGE_PROJET_VIDE));
    }
    let brut = match &active.agents {
        ActiveValue::Set(v) | ActiveValue::Unchanged(v) => v.clone(),
        ActiveValue::NotSet => serde_json::Value::Array(Vec::new()),
    };
    let liste = noms_de(&brut)?;
    let auteur = caller_of(db, &principal.subject).await.map_err(|cause| {
        tracing::warn!(
            "résolution de l'auteur {} échouée : {cause}",
            principal.subject
        );
        HookError::with_code(CODE_CONTROLE_IMPOSSIBLE, MESSAGE_CONTROLE_IMPOSSIBLE)
    })?;
    controler_noms(db, auteur.user_id, &liste).await?;
    active.agents = ActiveValue::Set(liste_json(&liste));
    active.created_at = ActiveValue::Set(chrono::Utc::now());
    Ok(active)
}

/// Corps de [`MiryadResource::before_update`] : le `project` porté est revalidé non vide
/// (`VNL-APP-PSA-001`), la forme de `agents` et chaque nom porté contrôlés comme à la
/// création (`VNL-APP-PSA-002` / `VNL-APP-PSA-003`) et doublons retirés ; un champ absent du
/// corps n'est pas porté, donc pas revalidé. `created_at` est remis non porté (`Must` : gardé à
/// la mise à jour — la valeur envoyée par le client n'est jamais écrite).
async fn valider_mise_a_jour<C: sea_orm::ConnectionTrait>(
    db: &C,
    mut active: ActiveModel,
    principal: &AuthPrincipal,
) -> Result<ActiveModel, HookError> {
    // `created_at` n'est jamais porté (`Must`) : remis non porté dès l'entrée, donc exclu de la
    // clause `SET` quelle que soit la sortie du hook — y compris la sortie anticipée ci-dessous.
    active.created_at = ActiveValue::NotSet;
    if let ActiveValue::Set(projet) | ActiveValue::Unchanged(projet) = &active.project
        && projet.is_empty()
    {
        return Err(HookError::with_code(CODE_PROJET, MESSAGE_PROJET_VIDE));
    }
    let brut = match &active.agents {
        ActiveValue::Set(v) | ActiveValue::Unchanged(v) => v.clone(),
        ActiveValue::NotSet => return Ok(active),
    };
    let liste = noms_de(&brut)?;
    let auteur = caller_of(db, &principal.subject).await.map_err(|cause| {
        tracing::warn!(
            "résolution de l'auteur {} échouée : {cause}",
            principal.subject
        );
        HookError::with_code(CODE_CONTROLE_IMPOSSIBLE, MESSAGE_CONTROLE_IMPOSSIBLE)
    })?;
    controler_noms(db, auteur.user_id, &liste).await?;
    active.agents = ActiveValue::Set(liste_json(&liste));
    Ok(active)
}

impl MiryadResource for Entity {
    fn resource_name() -> &'static str {
        "project-subagents"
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
    use sea_orm::ActiveValue::NotSet;
    use sea_orm::ActiveValue::Set;
    use sea_orm::DatabaseConnection;
    use sea_orm::EntityTrait;
    use sea_orm::IntoActiveModel;

    /// Connexion factice pour les hooks qui ne consultent pas la base (`VNL-APP-PSA-001`
    /// tombe avant toute requête) et pour la panne de base de `VNL-APP-PSA-003` (buffer de
    /// requêtes vide : toute lecture échoue) — même motif que `mock_db` des tests de
    /// `./project_contexts.rs`.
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
    fn creation(project: &str, agents: &[&str]) -> ActiveModel {
        ActiveModel {
            id: NotSet,
            owner_id: Set(0),
            project: Set(project.to_string()),
            agents: Set(serde_json::json!(agents)),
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

    /// Pose un agent privé (`miryad_lymaille_agents`) — le hook ne lit que `agent_id` et
    /// `kind` : le JSON `definition` est un placeholder.
    async fn agent_prive(db: &DatabaseConnection, owner: i32, nom: &str, nature: &str) {
        private_agent::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            agent_id: Set(nom.to_string()),
            kind: Set(nature.to_string()),
            profile: Set(String::new()),
            definition: Set(serde_json::json!({"id": nom, "kind": nature})),
            created_at: Set(chrono::Utc::now()),
        }
        .insert(db)
        .await
        .expect("agent privé posé");
    }

    /// Pose un agent du catalogue (`miryad_lymaille_catalog_agents`).
    async fn agent_catalogue(db: &DatabaseConnection, nom: &str, nature: &str) {
        agent::ActiveModel {
            id: NotSet,
            agent_id: Set(nom.to_string()),
            kind: Set(nature.to_string()),
            profile: Set(String::new()),
            definition: Set(serde_json::json!({"id": nom, "kind": nature})),
            created_at: Set(chrono::Utc::now()),
            managed_by: Set(None),
            managed_version: Set(None),
            managed_digest: Set(None),
        }
        .insert(db)
        .await
        .expect("agent du catalogue posé");
    }

    /// `Exposes` : contrat de ressource — nom, politiques `OwnerOnly` en lecture ET en
    /// écriture, colonne propriétaire. (Aucune colonne filtrable n'est contractée.)
    #[test]
    fn contrat_de_ressource() {
        assert_eq!(Entity::resource_name(), "project-subagents");
        assert_eq!(Entity::read_policy(), AccessPolicy::OwnerOnly);
        assert_eq!(Entity::write_policy(), AccessPolicy::OwnerOnly);
        assert!(matches!(Entity::owner_column(), Some(Column::OwnerId)));
    }

    /// `Must` / `Raises` : `project` vide ou absent — `VNL-APP-PSA-001`, avant toute requête
    /// (connexion factice : le refus tombe avant la première lecture).
    #[tokio::test]
    async fn projet_vide_refuse() {
        let refus = Entity::before_create(&mock_db(), creation("", &[]), &principal_ana())
            .await
            .expect_err("project vide refusé");
        assert_eq!(
            refus.code.as_deref(),
            Some("VNL-APP-PSA-001"),
            "project vide doit porter VNL-APP-PSA-001"
        );
        // `project` absent du corps : vide pour le contrôle — même refus.
        let sans_projet = ActiveModel {
            project: NotSet,
            ..creation("p", &[]).into_active_model()
        };
        let refus = Entity::before_create(&mock_db(), sans_projet, &principal_ana())
            .await
            .expect_err("project absent refusé");
        assert_eq!(refus.code.as_deref(), Some("VNL-APP-PSA-001"));
    }

    /// Scenario: `régler la liste d'un projet` — les sous-agents privés `relecteur` et
    /// `testeur` d'Ana sont acceptés ; la ligne s'écrit à son nom ; une seconde pour (`ana`,
    /// `p`) est refusée par l'index unique ; les clés voisines (autre projet, autre
    /// propriétaire) passent. Les doublons de la liste sont retirés (`Must`).
    #[tokio::test]
    async fn regler_la_liste_dun_projet() {
        let db = real_db().await;
        let ana = utilisateur(&db, "ana").await;
        let bob = utilisateur(&db, "bob").await;
        agent_prive(&db, ana, "relecteur", "sub").await;
        agent_prive(&db, ana, "testeur", "sub").await;

        // Le hook accepte les sous-agents privés d'Ana et retire les doublons.
        let rendu = Entity::before_create(
            &db,
            creation("p", &["relecteur", "relecteur", "testeur"]),
            &principal_ana(),
        )
        .await
        .expect("sous-agents d'Ana acceptés");
        match rendu.agents {
            ActiveValue::Set(liste) => assert_eq!(
                liste,
                serde_json::json!(["relecteur", "testeur"]),
                "les doublons doivent être retirés, ordre de première occurrence conservé"
            ),
            autre => panic!("agents doit être Set après le hook, got {autre:?}"),
        }

        let ligne = |owner: i32, project: &str, agents: serde_json::Value| {
            Entity::insert(ActiveModel {
                id: NotSet,
                owner_id: Set(owner),
                project: Set(project.to_string()),
                agents: Set(agents),
                created_at: NotSet,
            })
        };
        ligne(ana, "p", serde_json::json!(["relecteur"]))
            .exec(&db)
            .await
            .expect("première ligne posée");
        let refus = ligne(ana, "p", serde_json::json!(["testeur"]))
            .exec(&db)
            .await
            .expect_err("la seconde ligne (ana, p) est refusée");
        assert!(
            refus.to_string().contains("UNIQUE"),
            "le refus doit venir de l'index unique, got: {refus}"
        );
        ligne(ana, "q", serde_json::json!([]))
            .exec(&db)
            .await
            .expect("un autre projet pour le même propriétaire");
        ligne(bob, "p", serde_json::json!([]))
            .exec(&db)
            .await
            .expect("l'unicité est par propriétaire");
    }

    /// Scenario: `agent inutilisable` — l'agent principal d'Ana, un agent principal du
    /// catalogue, le sous-agent privé de Bob, un nom inexistant, un nom vide et un
    /// identifiant hôte : tous refusés `VNL-APP-PSA-002`, même message fixe (l'inexistant et
    /// l'interdit ne se distinguent pas — `Must not`).
    #[tokio::test]
    async fn agent_inutilisable_refuse() {
        let db = real_db().await;
        let ana = utilisateur(&db, "ana").await;
        let bob = utilisateur(&db, "bob").await;
        agent_prive(&db, ana, "principal", "work").await;
        agent_prive(&db, bob, "cache-bob", "sub").await;
        agent_catalogue(&db, "G_principal", "work").await;
        agent_catalogue(&db, "G_cache", "sub").await;

        let cas = [
            "principal",   // agent principal d'Ana — pas un sous-agent
            "G_principal", // agent principal du catalogue
            "cache-bob",   // sous-agent privé de Bob — interdit pour Ana
            "fantome",     // inexistant
            "",            // vide — identifiant invalide
            "H_project_p", // identifiant hôte — jamais attribuable
        ];
        let mut reference: Option<String> = None;
        for nom in cas {
            let refus = Entity::before_create(&db, creation("p", &[nom]), &principal_ana())
                .await
                .expect_err("agent inutilisable refusé");
            assert_eq!(
                refus.code.as_deref(),
                Some("VNL-APP-PSA-002"),
                "agent {nom:?} doit porter VNL-APP-PSA-002"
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

    /// `Must` (forme) : une valeur qui ne peut pas être une liste de noms — non tableau,
    /// élément non chaîne — ne désigne aucun sous-agent : même refus `VNL-APP-PSA-002`, même
    /// message fixe. (La spec ne contracte pas de code dédié à la forme : lecture élargie de
    /// « chaque nom désigne un sous-agent », tracée au rapport d'implémentation.)
    #[tokio::test]
    async fn forme_de_liste_inutilisable_refuse() {
        let db = real_db().await;
        utilisateur(&db, "ana").await;
        for forme in [
            serde_json::json!("relecteur"),
            serde_json::json!(["relecteur", 1]),
            serde_json::json!({"a": "relecteur"}),
        ] {
            let corps = ActiveModel {
                agents: Set(forme.clone()),
                ..creation("p", &[]).into_active_model()
            };
            let refus = Entity::before_create(&db, corps, &principal_ana())
                .await
                .expect_err("forme de liste inutilisable refusée");
            assert_eq!(
                refus.code.as_deref(),
                Some("VNL-APP-PSA-002"),
                "forme {forme} doit porter VNL-APP-PSA-002"
            );
            assert_eq!(
                refus.message, MESSAGE_AGENT_INUTILISABLE,
                "la forme doit porter le message fixe, sans oracle"
            );
        }
    }

    /// `Must` : les listes acceptées — sous-agent privé de l'auteur, sous-agent du catalogue,
    /// mélange des deux, et liste vide (aucune délégation dans ce projet).
    #[tokio::test]
    async fn agents_acceptes() {
        let db = real_db().await;
        let ana = utilisateur(&db, "ana").await;
        agent_prive(&db, ana, "relecteur", "sub").await;
        agent_catalogue(&db, "G_relecteur", "sub").await;

        for agents in [
            vec!["relecteur"],
            vec!["G_relecteur"],
            vec!["relecteur", "G_relecteur"],
            Vec::<&str>::new(),
        ] {
            match Entity::before_create(&db, creation("p", &agents), &principal_ana()).await {
                Ok(_) => {}
                Err(refus) => panic!(
                    "liste {agents:?} doit être acceptée, refus {} : {}",
                    refus.code.as_deref().unwrap_or("sans code"),
                    refus.message
                ),
            }
        }
    }

    /// `Raises` : `VNL-APP-PSA-003` (« contrôle impossible ») — panne de base (connexion
    /// factice : la première lecture du hook échoue) ou auteur inconnu (`caller_of` en
    /// erreur : aucun compte `miryad_users` pour le `subject`).
    #[tokio::test]
    async fn controle_impossible_psa_003() {
        let refus =
            Entity::before_create(&mock_db(), creation("p", &["relecteur"]), &principal_ana())
                .await
                .expect_err("panne de base → contrôle impossible");
        assert_eq!(refus.code.as_deref(), Some("VNL-APP-PSA-003"));

        let db = real_db().await;
        let principal_inconnu = AuthPrincipal {
            subject: "fantome".to_string(),
            email: None,
            preferred_username: None,
            source: miryad_core::auth::PrincipalSource::ApiToken { token_id: 1 },
        };
        let refus = Entity::before_create(&db, creation("p", &["relecteur"]), &principal_inconnu)
            .await
            .expect_err("auteur inconnu → contrôle impossible");
        assert_eq!(refus.code.as_deref(), Some("VNL-APP-PSA-003"));
    }

    /// `Must` (écriture) : la mise à jour revalide le `project` porté (`VNL-APP-PSA-001`) et
    /// chaque nom de `agents` porté contre le propriétaire de la session
    /// (`VNL-APP-PSA-002`) ; une liste conforme est acceptée, doublons retirés.
    #[tokio::test]
    async fn mise_a_jour_revalidee() {
        let db = real_db().await;
        let ana = utilisateur(&db, "ana").await;
        let bob = utilisateur(&db, "bob").await;
        agent_prive(&db, ana, "relecteur", "sub").await;
        agent_prive(&db, bob, "cache-bob", "sub").await;

        let existante = Model {
            id: 1,
            owner_id: ana,
            project: "p".to_string(),
            agents: serde_json::json!(["relecteur"]),
            created_at: chrono::Utc::now(),
        };

        // Liste portée vers le sous-agent de Bob : refusée (introuvable sous Ana).
        let vers_bob = ActiveModel {
            agents: Set(serde_json::json!(["cache-bob"])),
            ..existante.clone().into_active_model()
        };
        let refus = Entity::before_update(&db, vers_bob, &existante, &principal_ana())
            .await
            .expect_err("sous-agent d'autrui refusé à la mise à jour");
        assert_eq!(refus.code.as_deref(), Some("VNL-APP-PSA-002"));

        // `project` porté vide : refusé.
        let projet_vide = ActiveModel {
            project: Set(String::new()),
            ..existante.clone().into_active_model()
        };
        let refus = Entity::before_update(&db, projet_vide, &existante, &principal_ana())
            .await
            .expect_err("project vide refusé à la mise à jour");
        assert_eq!(refus.code.as_deref(), Some("VNL-APP-PSA-001"));

        // Liste conforme portée : acceptée, doublons retirés.
        let conforme = ActiveModel {
            agents: Set(serde_json::json!(["relecteur", "relecteur"])),
            ..existante.clone().into_active_model()
        };
        let rendu = Entity::before_update(&db, conforme, &existante, &principal_ana())
            .await
            .expect("mise à jour conforme acceptée");
        match rendu.agents {
            ActiveValue::Set(liste) => assert_eq!(
                liste,
                serde_json::json!(["relecteur"]),
                "les doublons doivent être retirés"
            ),
            autre => panic!("agents doit être Set après le hook, got {autre:?}"),
        }
    }

    /// Scenario: `date posée par le serveur` — une écriture dont le corps ne porte pas
    /// `created_at` (corps REST : `#[serde(default)]` → l'époque Unix, marquée `Set` par
    /// `mark_all_set`) voit la ligne porter l'heure de sa création ; une mise à jour qui en
    /// envoie une ne la change pas — la valeur du client n'est jamais écrite.
    #[tokio::test]
    async fn date_posee_par_le_serveur() {
        let db = real_db().await;
        let ana = utilisateur(&db, "ana").await;
        agent_prive(&db, ana, "relecteur", "sub").await;

        let avant = chrono::Utc::now();
        let corps = ActiveModel {
            created_at: Set(epoque_unix()),
            ..creation("p", &["relecteur"])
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
            agents: Set(serde_json::json!(["relecteur"])),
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
