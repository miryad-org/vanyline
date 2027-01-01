//! Hôte lymaille de l'app — contrat : `host.sdd`.
//!
//! Le point par lequel `app` fournit à miryad-core ce qu'elle seule connaît : l'URL et le
//! jeton du serveur MCP d'une sandbox (`resolve_mcp`, contexte `H_sandbox_<owner>_<nom>`,
//! rôle `"sandbox"`, lien utilisateur↔Owner vérifié À CHAQUE appel) et les contextes
//! projet/sandbox `H_` (`resolve_context` — aucun identifiant `H_` n'y est écrit ; depuis
//! 0.2.0, la ligne d'identité du projet (`vanyline_projects`) y est lue ou insérée, même
//! motif que l'API). Aucun second client K8s ni second cache de jeton : le gateway passe
//! par `VnlK8sClient` (`DEC-3`).

use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use lymaille::{ContextLevel, ToolsetsResult};
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};
use zeroize::Zeroizing;

use miryad_core::lymaille::host::{
    HostError, LymailleHost, McpDecision, McpGrant, McpRequest, ScriptGrants,
};
use miryad_core::lymaille::identity::CallerPrincipal;
use vanyline_lib::k8s::{OwnerToken, VnlK8sClient};

use crate::db::entities::{
    app_settings, owner_links, project_contexts, project_subagents, screen_toolsets,
};
use crate::sessions::catalog::{G_PROJECT, G_SANDBOX};
use miryad_core::lymaille::definitions::context_type;
use miryad_core::lymaille::definitions::{
    agent, catalog_context, private_agent, private_toolset, toolset, user_context,
};

/// Préfixe des identifiants de contexte projet (`FR-3`).
pub(crate) const PROJECT_PREFIX: &str = "H_project_";
/// Préfixe des identifiants de contexte sandbox (`FR-2`, `FR-3`).
pub(crate) const SANDBOX_PREFIX: &str = "H_sandbox_";
/// Seul rôle MCP que l'hôte pourvoit (`FR-2`).
pub(crate) const SANDBOX_ROLE: &str = "sandbox";
/// Délai de requête du serveur MCP de la sandbox (`host.sdd`, 2027-01-01) : une commande de
/// build ou de test dure plus que le défaut de 30 s de miryad-core.
const SANDBOX_REQUEST_TIMEOUT: Duration = Duration::from_secs(3600);
/// Nature d'un sous-agent (`lymaille::AgentKind::Sub`, sérialisée `"sub"`) — seule nature
/// admissible dans une liste `project-subagents`
/// (`../db/entities/project_subagents.rs`), recontrôlée à la lecture par
/// `delegation_subagents` (`host.sdd`, `FR-28`).
const NATURE_SUB: &str = "sub";

/// Pannes du gateway, classées pour la décision de l'hôte : `Refused` = objet absent ou
/// illisible, mint refusé — refus fermé propre à l'appel (`Denied`/`None`) ; `Internal` =
/// panne interne (cluster injoignable) — `HostError` (`FR-1`, `Handles`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HostGatewayError {
    /// Refus propre à l'appel : entité absente/illisible, `TokenRequest` en échec.
    Refused,
    /// Panne interne sans contenu propagé : journalisée ici, `HostError` rendu à miryad-core.
    Internal,
}

/// Ce que l'hôte relit de l'entité réelle (Project/Sandbox) : son nom porté par l'objet,
/// le namespace où il vit et, pour une Sandbox, le projet dont elle dépend (`spec.project`)
/// — rien de plus (`FR-3`, parcimonie des paramètres ; `project` sert à
/// `shared_memory_reference`, amendement #146).
#[derive(Clone, Debug)]
pub(crate) struct HostEntity {
    /// Nom porté par l'objet (DNS-1123) — champ contractuel de la relecture (`host.sdd`,
    /// « son nom porté par l'objet »), pas encore lu en production : les contextes `H_`
    /// nomment l'entité par l'identifiant résolu, pas par la relecture — tooling.sdd
    #[allow(dead_code)]
    pub name: String,
    /// `metadata.namespace` de l'objet (peut être absent hors cluster).
    pub namespace: Option<String>,
    /// Projet dont la Sandbox dépend (`spec.project`, requis par la CRD) ; `None` pour une
    /// entité Project (un projet ne dépend pas d'un projet).
    pub project: Option<String>,
}

/// Seam injectable des accès K8s de l'hôte (jurisprudence des seams de
/// `../workflow/runtime.rs`) : le harnais teste l'hôte sans faux `VnlK8sClient` (convention
/// anti-mock `../../../lib/src/k8s.sdd`) ; la branche apiserver réelle est portée par
/// `K8sHostGateway`, non testée en unitaire.
///
/// Futures `Box`ées à la main (motif `watch_owner_objects` de `lib/src/k8s.rs`) plutôt que
/// `#[async_trait]` : le code généré par la macro échoue le harnais `must_use_unit`.
pub(crate) trait HostGateway: Send + Sync {
    /// URL MCP de la sandbox `name` de l'`owner` (garde d'existence incluse).
    fn sandbox_mcp_url<'a>(
        &'a self,
        owner: &'a str,
        name: &'a str,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<String, HostGatewayError>> + Send + 'a>>;
    /// Jeton frais de l'`owner` (le cache est celui de `VnlK8sClient`, pas un cache de l'hôte).
    fn owner_token<'a>(
        &'a self,
        owner: &'a str,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<OwnerToken, HostGatewayError>> + Send + 'a>>;
    /// Relecture de la Sandbox `name` de l'`owner`.
    fn sandbox<'a>(
        &'a self,
        owner: &'a str,
        name: &'a str,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<HostEntity, HostGatewayError>> + Send + 'a>>;
    /// Relecture du Project `name` de l'`owner`.
    fn project<'a>(
        &'a self,
        owner: &'a str,
        name: &'a str,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<HostEntity, HostGatewayError>> + Send + 'a>>;
    /// Noms de chaque Sandbox du namespace de l'`owner` dont dépend le `project`
    /// (`spec.project`) — énumération des cibles désignables (`host.sdd`, `FR-23`).
    fn sandboxes_of_project<'a>(
        &'a self,
        owner: &'a str,
        project: &'a str,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<Vec<String>, HostGatewayError>> + Send + 'a>>;
}

/// Gateway réel : le client K8s existant de l'app (slot lazy partagé avec `AppState::k8s` —
/// aucun second client, `DEC-3`), découvert à la première requête comme `crate::k8s::client`.
pub(crate) struct K8sHostGateway {
    slot: Arc<tokio::sync::Mutex<Option<VnlK8sClient>>>,
    namespace: Option<String>,
}

impl K8sHostGateway {
    /// Attache le gateway au slot lazy existant (clone de `AppState::k8s`) et au namespace
    /// configuré (celui que `crate::k8s::client` donne à `discover`).
    #[must_use]
    pub(crate) fn new(
        slot: Arc<tokio::sync::Mutex<Option<VnlK8sClient>>>,
        namespace: Option<String>,
    ) -> Self {
        Self { slot, namespace }
    }

    /// Client du slot, découvert à la première requête comme `crate::k8s::client` — jamais un
    /// second client (`DEC-3`). Échec de découverte = panne interne.
    async fn client(&self) -> Result<VnlK8sClient, HostGatewayError> {
        let mut guard = self.slot.lock().await;
        if let Some(client) = guard.as_ref() {
            return Ok(client.clone());
        }
        let client = VnlK8sClient::discover(self.namespace.clone())
            .await
            .map_err(|e| {
                tracing::warn!("VNL-APP-SES-107: hôte lymaille — découverte K8s échouée: {e}");
                HostGatewayError::Internal
            })?;
        *guard = Some(client.clone());
        Ok(client)
    }
}

impl HostGateway for K8sHostGateway {
    fn sandbox_mcp_url<'a>(
        &'a self,
        owner: &'a str,
        name: &'a str,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<String, HostGatewayError>> + Send + 'a>>
    {
        Box::pin(async move {
            let client = self.client().await?;
            client.sandbox_mcp_url(owner, name).await.map_err(|e| {
                tracing::debug!("VNL-APP-SES-103: hôte lymaille — URL MCP de la sandbox {owner}/{name} indisponible: {e}");
                HostGatewayError::Refused
            })
        })
    }

    fn owner_token<'a>(
        &'a self,
        owner: &'a str,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<OwnerToken, HostGatewayError>> + Send + 'a>>
    {
        Box::pin(async move {
            let client = self.client().await?;
            client.owner_token(owner).await.map_err(|e| {
                // le message de la panne ne porte jamais le jeton (lib/src/k8s.sdd)
                tracing::debug!(
                    "VNL-APP-SES-104: hôte lymaille — jeton de l'Owner {owner} non mint: {e}"
                );
                HostGatewayError::Refused
            })
        })
    }

    fn sandbox<'a>(
        &'a self,
        owner: &'a str,
        name: &'a str,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<HostEntity, HostGatewayError>> + Send + 'a>>
    {
        Box::pin(async move {
            let client = self.client().await?;
            client
                .get_sandbox(owner, name)
                .await
                .map_err(|_| HostGatewayError::Refused)
                .map(|sandbox| HostEntity {
                    // l'objet relu est celui demandé par ces identifiants ; `metadata.name`
                    // optionnel n'apporte rien de plus
                    name: name.to_string(),
                    namespace: sandbox.metadata.namespace,
                    // la CRD rend `spec.project` requis : la relecture le porte toujours
                    project: Some(sandbox.spec.project),
                })
        })
    }

    fn project<'a>(
        &'a self,
        owner: &'a str,
        name: &'a str,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<HostEntity, HostGatewayError>> + Send + 'a>>
    {
        Box::pin(async move {
            let client = self.client().await?;
            client
                .get_project(owner, name)
                .await
                .map_err(|_| HostGatewayError::Refused)
                .map(|project| HostEntity {
                    name: name.to_string(),
                    namespace: project.metadata.namespace,
                    project: None,
                })
        })
    }

    fn sandboxes_of_project<'a>(
        &'a self,
        owner: &'a str,
        project: &'a str,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<Vec<String>, HostGatewayError>> + Send + 'a>>
    {
        Box::pin(async move {
            let client = self.client().await?;
            // Le texte de la panne ne sort pas du gateway : `delegation_targets` trace
            // `VNL-APP-SES-118` SANS CONTENU (`host.sdd`, `FR-23`).
            let sandboxes = client
                .list_sandboxes(owner)
                .await
                .map_err(|_| HostGatewayError::Refused)?;
            Ok(sandboxes
                .into_iter()
                .filter(|sandbox| sandbox.spec.project == project)
                .filter_map(|sandbox| sandbox.metadata.name)
                .collect())
        })
    }
}

/// L'hôte lymaille de l'app : connexion DB (lecture des liens `vanyline_owner_links` à
/// chaque appel, aucune écriture — `DEC-9`) et gateway K8s.
pub(crate) struct VnlLymailleHost {
    db: DatabaseConnection,
    gateway: Arc<dyn HostGateway>,
}

impl VnlLymailleHost {
    /// Attache l'hôte à la connexion (celle de l'état miryad-core) et au gateway.
    #[must_use]
    pub(crate) fn new(db: DatabaseConnection, gateway: Arc<dyn HostGateway>) -> Self {
        Self { db, gateway }
    }

    /// Relecture À CHAQUE appel du lien `vanyline_owner_links` du principal (`FR-2`) :
    /// l'Owner auquel il est lié, `None` sans lien ni ligne à nom NULL. Table illisible =
    /// panne interne journalisée, jamais propagée avec son texte (`HostError` sans contenu).
    async fn linked_owner(&self, user_id: i32) -> Result<Option<String>, HostError> {
        let link = owner_links::Entity::find()
            .filter(owner_links::Column::UserId.eq(user_id))
            .one(&self.db)
            .await
            .map_err(|e| {
                tracing::warn!(
                    "VNL-APP-SES-101: hôte lymaille — lecture de vanyline_owner_links échouée: {e}"
                );
                HostError
            })?;
        Ok(link.and_then(|l| l.k8s_owner_name))
    }

    /// Ajoute LES toolsets personnels de l'appelant (`FR-15`, `DEC-14`) : la ligne
    /// `vanyline_screen_toolsets` du principal pour le type d'écran, relue À CHAQUE
    /// résolution ; chaque nom est nommé dans l'ordre s'il n'est pas déjà nommé et s'il a
    /// une version active parmi les toolsets PRIVÉS de l'appelant ou ceux du CATALOGUE.
    /// Tout autre nom est ignoré avec une trace sans contenu (le nommer ferait échouer
    /// l'assemblage). Une panne de cette lecture n'empêche pas d'ouvrir l'écran : le
    /// contexte est rendu SANS toolset personnel.
    async fn ajouter_toolsets_personnels(
        &self,
        ctx: lymaille::ToolsetContext,
        caller_id: i32,
        screen: &str,
    ) -> lymaille::ToolsetContext {
        let ligne = screen_toolsets::Entity::find()
            .filter(screen_toolsets::Column::OwnerId.eq(caller_id))
            .filter(screen_toolsets::Column::Screen.eq(screen))
            .one(&self.db)
            .await;
        let ligne = match ligne {
            Ok(Some(ligne)) => ligne,
            Ok(None) => return ctx,
            Err(e) => {
                tracing::warn!(
                    "VNL-APP-SES-114: hôte lymaille — lecture des toolsets personnels de {screen} échouée: {e}"
                );
                return ctx;
            }
        };
        let Some(liste) = ligne.toolsets.as_array() else {
            return ctx;
        };
        let mut ctx = ctx;
        let mut deja_nommes: Vec<String> = ctx.toolset_names().to_vec();
        for valeur in liste {
            let Some(nom) = valeur.as_str() else {
                continue;
            };
            if deja_nommes.iter().any(|nomme| nomme == nom) {
                continue;
            }
            if !self.toolset_actif_existe(caller_id, nom).await {
                tracing::debug!(
                    "VNL-APP-SES-115: hôte lymaille — nom de toolset personnel sans version active, ignoré"
                );
                continue;
            }
            // `with_toolset` consomme le contexte ; sur refus de la crate on conserve le
            // clone — le nom est ignoré, l'écran s'ouvre quand même.
            match ctx.clone().with_toolset(nom.to_string()) {
                Ok(suivant) => {
                    deja_nommes.push(nom.to_string());
                    ctx = suivant;
                }
                Err(_) => {
                    tracing::debug!(
                        "VNL-APP-SES-115: hôte lymaille — nom de toolset personnel refusé par la crate toolsets, ignoré"
                    );
                }
            }
        }
        ctx
    }

    /// « Où suis-je (0.2.0) » (`host.sdd`) : pour une session sur un projet ou une sandbox
    /// de l'appelant, `session_context()` rend dans ses paramètres partagés `project`
    /// (nom), `project_id` (numérique), `screens: { project: "project/<id>", sandbox:
    /// "sandbox/<id>" }` et, pour une sandbox, `sandbox` (son nom). La ligne d'identité du
    /// projet (`vanyline_projects`) est lue ou insérée sur le même motif que l'API
    /// (`crate::api::projects::ensure_project_identity`) — son identifiant est celui des
    /// écrans ; aucun identifiant `H_` n'est écrit (Scenario « H_ jamais écrit »).
    ///
    /// L'injection se fait au niveau JSON et « si absent » : un paramètre de même nom posé
    /// par le contexte (attribué, déjà fusionné) l'emporte (`Must`). Projet introuvable ou
    /// d'autrui, ou panne : aucun de ces paramètres, sans erreur — trace simple, le contexte
    /// est rendu tel quel.
    async fn ajouter_ou_je_suis(
        &self,
        ctx: lymaille::ToolsetContext,
        caller_id: i32,
        projet: Option<&str>,
        sandbox: Option<&str>,
    ) -> lymaille::ToolsetContext {
        let Some(projet) = projet else {
            return ctx;
        };
        let Ok(identite) =
            crate::api::projects::ensure_project_identity(&self.db, caller_id, projet).await
        else {
            tracing::warn!(
                "hôte lymaille — ligne d'identité du projet {projet} illisible, paramètres de position omis"
            );
            return ctx;
        };
        let id = identite.id;
        let ecrans = serde_json::json!({
            "project": crate::dashboards::screen::Screen::Project(id).to_string(),
            "sandbox": crate::dashboards::screen::Screen::Sandbox(id).to_string(),
        });
        let Ok(mut cible) = serde_json::to_value(&ctx) else {
            tracing::warn!(
                "hôte lymaille — contexte d'écran non sérialisable, paramètres de position omis"
            );
            return ctx;
        };
        let Some(cible) = cible.as_object_mut() else {
            return ctx;
        };
        inserer_si_absent(cible, "parameters", "project", &serde_json::json!(projet));
        inserer_si_absent(cible, "parameters", "project_id", &serde_json::json!(id));
        inserer_si_absent(cible, "parameters", "screens", &ecrans);
        if let Some(nom) = sandbox {
            inserer_si_absent(cible, "parameters", "sandbox", &serde_json::json!(nom));
        }
        if let Ok(injecte) = serde_json::from_value::<lymaille::ToolsetContext>(
            serde_json::Value::Object(cible.clone()),
        ) {
            injecte
        } else {
            tracing::warn!(
                "hôte lymaille — contexte avec position illisible, rendu sans les paramètres de position"
            );
            ctx
        }
    }

    /// Le toolset `nom` a-t-il une version ACTIVE parmi les toolsets privés de l'appelant
    /// (`miryad_lymaille_toolsets`, cloisonné par `owner_id`) ou ceux du catalogue
    /// (`miryad_lymaille_catalog_toolsets`) ? Toute lecture en échec compte « pas de
    /// version active » — le nom est ignoré, l'écran s'ouvre quand même (`Must`).
    async fn toolset_actif_existe(&self, caller_id: i32, nom: &str) -> bool {
        let prive = private_toolset::Entity::find()
            .filter(private_toolset::Column::OwnerId.eq(caller_id))
            .filter(private_toolset::Column::ToolsetId.eq(nom))
            .filter(private_toolset::Column::Active.is_not_null())
            .one(&self.db)
            .await;
        if let Ok(Some(_)) = prive {
            return true;
        }
        let catalogue = toolset::Entity::find()
            .filter(toolset::Column::ToolsetId.eq(nom))
            .filter(toolset::Column::Active.is_not_null())
            .one(&self.db)
            .await;
        matches!(catalogue, Ok(Some(_)))
    }

    /// Ajoute le contexte attribué de l'APPELANT (`FR-25`, `DEC-20`) : la ligne
    /// `vanyline_project_contexts` de (`caller_id`, `project`, `slot`), relue À CHAQUE
    /// résolution ; le contexte désigné est chargé — le personnel de l'appelant ou celui du
    /// catalogue (`G_…`) — et ses toolsets (mêmes règles d'existence et de doublon que les
    /// personnels), ses paramètres, ses surcharges et ses liaisons de rôle sont ajoutés au
    /// contexte d'écran : les clés déjà posées par l'application priment (paramètres et rôle
    /// `sandbox` conservés). Contexte disparu ou illisible, ou lecture en échec : le contexte
    /// d'écran est rendu SANS lui (trace `VNL-APP-SES-116`), la résolution réussit.
    async fn ajouter_contexte_attribue(
        &self,
        ctx: lymaille::ToolsetContext,
        caller_id: i32,
        project: Option<&str>,
        slot: &str,
    ) -> lymaille::ToolsetContext {
        let Some(project) = project else {
            return ctx;
        };
        let Some(attribue) = self.lire_contexte_attribue(caller_id, project, slot).await else {
            return ctx;
        };
        self.fusionner_contexte_attribue(ctx, caller_id, &attribue)
            .await
    }

    /// Lit la ligne d'attribution (`vanyline_project_contexts`) de (`caller_id`, `project`,
    /// `slot`) et charge le contexte désigné : personnel de l'appelant d'abord, puis
    /// catalogue (`G_…`). Toute lecture en échec ou absence compte « disparu » — `None`, le
    /// contexte d'écran est rendu sans lui, trace `VNL-APP-SES-116` SANS contenu
    /// (ni projet, ni emplacement, ni erreur — `host.sdd`).
    async fn lire_contexte_attribue(
        &self,
        caller_id: i32,
        project: &str,
        slot: &str,
    ) -> Option<lymaille::ToolsetContext> {
        let ligne = project_contexts::Entity::find()
            .filter(project_contexts::Column::OwnerId.eq(caller_id))
            .filter(project_contexts::Column::Project.eq(project))
            .filter(project_contexts::Column::Slot.eq(slot))
            .one(&self.db)
            .await;
        let ligne = match ligne {
            Ok(Some(ligne)) => ligne,
            Ok(None) => return None,
            Err(_) => {
                tracing::warn!("VNL-APP-SES-116: hôte lymaille — lecture de l'attribution échouée");
                return None;
            }
        };
        let brut = match user_context::Entity::find()
            .filter(user_context::Column::OwnerId.eq(caller_id))
            .filter(user_context::Column::Name.eq(&ligne.context))
            .one(&self.db)
            .await
        {
            Ok(Some(personnel)) => Some(personnel.context),
            _ => match catalog_context::Entity::find()
                .filter(catalog_context::Column::Name.eq(&ligne.context))
                .one(&self.db)
                .await
            {
                Ok(Some(catalogue)) => Some(catalogue.context),
                _ => None,
            },
        };
        let Some(brut) = brut else {
            tracing::warn!("VNL-APP-SES-116: hôte lymaille — contexte attribué introuvable");
            return None;
        };
        if let Ok(contexte) = serde_json::from_value(brut) {
            Some(contexte)
        } else {
            tracing::warn!("VNL-APP-SES-116: hôte lymaille — contexte attribué illisible");
            None
        }
    }

    /// Fusionne le contexte attribué dans le contexte d'écran au niveau JSON (les surcharges
    /// d'un `ToolsetContext` chargé ne sont lisibles qu'ainsi) : chaque clé absente de la
    /// cible reçoit la valeur source — l'application prime sur ses propres clés (`FR-25`).
    /// Les surcharges du contexte attribué ne portent jamais sur un paramètre posé par
    /// l'application : ces clés en sont retirées (`host.sdd`, Must contexte attribué).
    /// Échec de sérialisation ou de désérialisation : le contexte d'écran est rendu SANS le
    /// contexte attribué, trace `VNL-APP-SES-116` sans contenu.
    async fn fusionner_contexte_attribue(
        &self,
        ctx: lymaille::ToolsetContext,
        caller_id: i32,
        attribue: &lymaille::ToolsetContext,
    ) -> lymaille::ToolsetContext {
        let Ok(mut cible) = serde_json::to_value(&ctx) else {
            tracing::warn!("VNL-APP-SES-116: hôte lymaille — contexte d'écran non sérialisable");
            return ctx;
        };
        let Ok(source) = serde_json::to_value(attribue) else {
            tracing::warn!("VNL-APP-SES-116: hôte lymaille — contexte attribué non sérialisable");
            return ctx;
        };
        let Some(cible) = cible.as_object_mut() else {
            return ctx;
        };
        // Clés posées par l'application AVANT la fusion des paramètres source : les
        // surcharges du contexte attribué ne portent jamais sur elles (`host.sdd`).
        let cles_posees: Vec<String> = cible
            .get("parameters")
            .and_then(serde_json::Value::as_object)
            .map(|table| table.keys().cloned().collect())
            .unwrap_or_default();
        for (cle, valeur) in entries_de(&source, "parameters") {
            inserer_si_absent(cible, "parameters", &cle, &valeur);
        }
        for (role, reference) in entries_de(&source, "roles") {
            inserer_si_absent(cible, "roles", &role, &reference);
        }
        if let Some(surcharges) = source
            .get("overrides")
            .and_then(serde_json::Value::as_object)
        {
            for (toolset, entrees) in surcharges {
                if let Some(table) = entrees.as_object() {
                    for (cle, valeur) in table {
                        if cles_posees.iter().any(|posee| posee == cle) {
                            continue;
                        }
                        inserer_surcharge_si_absente(cible, toolset, cle, valeur);
                    }
                }
            }
        }
        self.ajouter_toolsets_attribues(cible, &source, caller_id)
            .await;
        let fusionne = serde_json::from_value::<lymaille::ToolsetContext>(
            serde_json::Value::Object(cible.clone()),
        );
        if let Ok(fusionne) = fusionne {
            fusionne
        } else {
            tracing::warn!(
                "VNL-APP-SES-116: hôte lymaille — contexte fusionné illisible, rendu sans le contexte attribué"
            );
            ctx
        }
    }

    /// Ajoute au contexte fusionné les toolsets du contexte attribué — mêmes règles
    /// d'existence et de doublon que les toolsets personnels (`FR-25`) : nom déjà nommé ou
    /// sans version active ignoré (trace `VNL-APP-SES-115`), sinon nommé dans l'ordre de la
    /// liste source.
    async fn ajouter_toolsets_attribues(
        &self,
        cible: &mut serde_json::Map<String, serde_json::Value>,
        source: &serde_json::Value,
        caller_id: i32,
    ) {
        let mut deja: Vec<String> = cible
            .get("toolsets")
            .and_then(serde_json::Value::as_array)
            .map(|liste| {
                liste
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let Some(liste) = source.get("toolsets").and_then(serde_json::Value::as_array) else {
            return;
        };
        for valeur in liste {
            let Some(nom) = valeur.as_str() else {
                continue;
            };
            if deja.iter().any(|nomme| nomme == nom) {
                continue;
            }
            if !self.toolset_actif_existe(caller_id, nom).await {
                tracing::debug!(
                    "VNL-APP-SES-115: hôte lymaille — nom de toolset sans version active, ignoré"
                );
                continue;
            }
            deja.push(nom.to_string());
            cible
                .entry("toolsets".to_string())
                .or_insert_with(|| serde_json::json!([]));
            if let Some(liste) = cible
                .get_mut("toolsets")
                .and_then(serde_json::Value::as_array_mut)
            {
                liste.push(serde_json::json!(nom));
            }
        }
    }

    /// L'agent `nom` est-il un sous-agent utilisable par l'appelant (`FR-28`, `DEC-21`) :
    /// son sous-agent PRIVÉ ou un sous-agent du CATALOGUE, nature `sub` — même contrôle
    /// qu'à l'écriture (`../db/entities/project_subagents.rs::controler_noms`). `None` =
    /// lecture en panne (privé ou catalogue), compté « lecture en panne » par
    /// `delegation_subagents`.
    async fn agent_est_utilisable(&self, caller_id: i32, nom: &str) -> Option<bool> {
        let prive = private_agent::Entity::find()
            .filter(private_agent::Column::OwnerId.eq(caller_id))
            .filter(private_agent::Column::AgentId.eq(nom))
            .filter(private_agent::Column::Kind.eq(NATURE_SUB))
            .one(&self.db)
            .await;
        match prive {
            Ok(Some(_)) => return Some(true),
            Ok(None) => {}
            Err(_) => return None,
        }
        let catalogue = agent::Entity::find()
            .filter(agent::Column::AgentId.eq(nom))
            .filter(agent::Column::Kind.eq(NATURE_SUB))
            .one(&self.db)
            .await;
        match catalogue {
            Ok(Some(_)) => Some(true),
            Ok(None) => Some(false),
            Err(_) => None,
        }
    }

    /// Filtre la liste stockée vers les sous-agents encore utilisables (`FR-28`) : ordre de
    /// première occurrence conservé ; un élément qui n'est pas une chaîne ne désigne pas un
    /// agent et est retiré. Lecture en panne : `None`, tracé `VNL-APP-SES-117` SANS CONTENU.
    async fn filtrer_sous_agents(
        &self,
        caller_id: i32,
        liste: &[serde_json::Value],
    ) -> Option<Vec<String>> {
        let mut utilisables = Vec::with_capacity(liste.len());
        for valeur in liste {
            let Some(nom) = valeur.as_str() else {
                continue;
            };
            match self.agent_est_utilisable(caller_id, nom).await {
                Some(true) => utilisables.push(nom.to_string()),
                Some(false) => {}
                None => {
                    tracing::warn!(
                        "VNL-APP-SES-117: hôte lymaille — contrôle d'utilisabilité d'un sous-agent en échec"
                    );
                    return None;
                }
            }
        }
        Some(utilisables)
    }

    /// Nomme les toolsets de délégation dans le contexte `ctx` (motif
    /// `ajouter_toolsets_personnels`) — seulement si la liste de sous-agents du projet de
    /// `context` n'est pas vide (`host.sdd`, `G_delegate` 0.2.0, `dsd/app/sessions.md#DEC-21`) :
    /// même règle de lecture que `delegation_subagents` — liste absente, illisible ou vide ⇒
    /// pas de délégation, donc aucun avis « toolset omitted » à l'assemblage (le module brut
    /// `delegate` ne monte que pour une liste non vide). Nomme `G_delegate`, puis — quand la
    /// liste contient `G_validator` ET que le contexte liste `G_sandbox` (donc un contexte de
    /// sandbox) — `G_review` (0.2.0 « validateur d'office », `host.sdd`). Une panne de cette
    /// lecture n'empêche pas d'ouvrir l'écran : le contexte est rendu SANS délégation. Sur
    /// refus de la crate toolsets, le clone est conservé — le nom est ignoré.
    async fn nommer_toolsets_delegation(
        &self,
        ctx: lymaille::ToolsetContext,
        context: &str,
        caller: &CallerPrincipal,
    ) -> lymaille::ToolsetContext {
        // Liste absente, illisible, contexte hors portée ou panne : pas de délégation.
        let Ok(Some(liste)) = self.delegation_subagents(context, caller).await else {
            return ctx;
        };
        if liste.is_empty() {
            return ctx;
        }
        // `with_toolset` consomme le contexte ; sur refus de la crate on conserve le clone.
        let Ok(mut suivant) = ctx
            .clone()
            .with_toolset(crate::sessions::toolsets::G_VANYLINE_DELEGATE.to_string())
        else {
            tracing::debug!(
                "VNL-APP-SES-105: hôte lymaille — `G_delegate` refusé par la crate toolsets, ignoré"
            );
            return ctx;
        };
        // `G_review` seulement si la liste contient `G_validator` et que le contexte liste
        // `G_sandbox` (`host.sdd`, 0.2.0 « validateur d'office ») — de fait les contextes de
        // sandbox uniquement : la dépendance `sandbox` de `G_review` ne se monte jamais en
        // contexte projet (le rôle `"sandbox"` n'y est jamais accordé).
        let relecture_permise = liste
            .iter()
            .any(|nom| nom == crate::sessions::catalog::G_VANYLINE_VALIDATOR)
            && suivant
                .toolset_names()
                .iter()
                .any(|nom| nom == crate::sessions::toolsets::G_VANYLINE_SANDBOX);
        if relecture_permise {
            if let Ok(apres) = suivant
                .clone()
                .with_toolset(crate::sessions::toolsets::G_VANYLINE_REVIEW.to_string())
            {
                suivant = apres;
            } else {
                tracing::debug!(
                    "VNL-APP-SES-105: hôte lymaille — `G_review` refusé par la crate toolsets, ignoré"
                );
            }
        }
        suivant
    }
}

/// Étiquette DNS-1123 : minuscules, chiffres, `-` aux milieux, ≤ 63 — l'alphabet d'un nom
/// d'entité K8s, donc jamais de `_`.
fn is_dns_label(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 63
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && s.starts_with(|c: char| c.is_ascii_alphanumeric())
        && s.ends_with(|c: char| c.is_ascii_alphanumeric())
}

/// Identifiant `H_project_<nom>` d'un projet : le nom K8s tel quel (`FR-3`, miryad-core 0.4.0
/// accepte le `-` dans un identifiant `H_`). Constructeurs d'identifiants lus par les tests et
/// les Scenario de `host.sdd` ; leurs appelants de production (ouverture par écran, tranche
/// DEC-8/`DEC-6`) ne sont pas dans B9 — tooling.sdd
#[allow(dead_code)]
#[must_use]
pub(crate) fn h_project_id(name: &str) -> String {
    format!("{PROJECT_PREFIX}{name}")
}

/// Identifiant `H_sandbox_<owner>_<nom>` d'une sandbox, noms K8s tels quels (`FR-2`).
/// Constructeurs d'identifiants lus par les tests ; appelants de production = tranche DEC-8
/// (ouverture par écran) — tooling.sdd
#[allow(dead_code)]
#[must_use]
pub(crate) fn h_sandbox_id(owner: &str, name: &str) -> String {
    format!("{SANDBOX_PREFIX}{owner}_{name}")
}

/// Résolution inverse d'un identifiant projet : le suffixe entier, `None` s'il n'est pas une
/// étiquette DNS-1123 (un suffixe portant un `_` n'est donc pas un projet).
#[must_use]
pub(crate) fn parse_project_id(id: &str) -> Option<String> {
    let name = id.strip_prefix(PROJECT_PREFIX)?;
    is_dns_label(name).then(|| name.to_string())
}

/// Résolution inverse d'un identifiant sandbox : un nom K8s ne portant jamais de `_`, le `_`
/// de jointure est unique et la lecture (owner, nom) sans ambiguïté ; `None` si l'identifiant
/// n'est pas exactement deux étiquettes DNS-1123 jointes par un `_`.
#[must_use]
pub(crate) fn parse_sandbox_id(id: &str) -> Option<(String, String)> {
    let (owner, name) = id.strip_prefix(SANDBOX_PREFIX)?.split_once('_')?;
    (is_dns_label(owner) && is_dns_label(name)).then(|| (owner.to_string(), name.to_string()))
}

/// Contexte projet `id` : paramètres parcimonieux dérivés de l'entité relue (`FR-3`) —
/// level partagé, aucun rôle MCP, et les toolsets nommés dans l'ordre de `host.sdd`
/// (`FR-13`, `DEC-12`, `./toolsets.sdd`) : `G_resources`, puis `G_ui`
/// (`dsd/app/ui-actions.md#P-2`), `G_artifacts` (`dsd/app/artifacts.md#FR-3`),
/// `G_specdd` (`dsd/app/planning.md#P-2`), `G_workflows`
/// (`./workflows_module.sdd`), `G_feeds` (`./feeds_module.sdd` : les flux
/// sont portés par le projet, pas par la sandbox) et `G_project_sandboxes`
/// (`./project_module.sdd` : les sandboxes du projet se pilotent depuis le
/// projet, `dsd/app/sessions.md#FR-21`) et `G_todo` (`./toolsets.sdd`,
/// `G_todo` 0.2.0 : la liste de tâches des agents).
fn project_context(
    id: &str,
    owner: &str,
    name: &str,
    entity: &HostEntity,
) -> Result<lymaille::ToolsetContext, HostError> {
    let built = lymaille::ToolsetContext::new(id.to_string(), ContextLevel::Shared)
        .and_then(|c| c.with_parameter("owner".to_string(), serde_json::json!(owner)))
        .and_then(|c| c.with_parameter("name".to_string(), serde_json::json!(name)))
        .and_then(|c| c.with_toolset(crate::sessions::toolsets::G_VANYLINE_RESOURCES.to_string()))
        .and_then(|c| c.with_toolset(crate::sessions::toolsets::G_VANYLINE_UI.to_string()))
        .and_then(|c| c.with_toolset(crate::sessions::toolsets::G_VANYLINE_ARTIFACTS.to_string()))
        .and_then(|c| c.with_toolset(crate::sessions::toolsets::G_VANYLINE_SPECDD.to_string()))
        .and_then(|c| c.with_toolset(crate::sessions::toolsets::G_VANYLINE_WORKFLOWS.to_string()))
        .and_then(|c| c.with_toolset(crate::sessions::toolsets::G_VANYLINE_FEEDS.to_string()))
        .and_then(|c| {
            c.with_toolset(crate::sessions::toolsets::G_VANYLINE_PROJECT_SANDBOXES.to_string())
        })
        .and_then(|c| c.with_toolset(crate::sessions::toolsets::G_VANYLINE_TODO.to_string()))
        .and_then(|c| with_namespace(c, entity));
    built.map_err(|e| {
        tracing::warn!("VNL-APP-SES-105: hôte lymaille — contexte projet {id} refusé par la crate toolsets: {e}");
        HostError
    })
}

/// Contexte sandbox `id` : mêmes paramètres, plus le rôle MCP que `resolve_mcp` pourvoit ;
/// la référence du rôle est l'identifiant lui-même (résolue par l'hôte, jamais un secret).
/// Nomme `G_resources` et `G_sandbox` (`FR-13`, `DEC-12`,
/// `./toolsets.sdd`), puis `G_ui` (`dsd/app/ui-actions.md#P-2`),
/// `G_artifacts` (`dsd/app/artifacts.md#FR-3`), `G_specdd`
/// (`dsd/app/planning.md#P-2`) et `G_workflows` (`./workflows_module.sdd`),
/// puis `G_todo` (`./toolsets.sdd`, `G_todo` 0.2.0 : la liste de tâches des
/// agents), dans cet ordre (`host.sdd`) — le rôle `"sandbox"` du contexte
/// reste inchangé : il remplit la capacité dont le toolset dépend.
fn sandbox_context(
    id: &str,
    owner: &str,
    name: &str,
    entity: &HostEntity,
) -> Result<lymaille::ToolsetContext, HostError> {
    let built = lymaille::ToolsetContext::new(id.to_string(), ContextLevel::Shared)
        .and_then(|c| c.with_parameter("owner".to_string(), serde_json::json!(owner)))
        .and_then(|c| c.with_parameter("name".to_string(), serde_json::json!(name)))
        .and_then(|c| c.with_toolset(crate::sessions::toolsets::G_VANYLINE_RESOURCES.to_string()))
        .and_then(|c| c.with_toolset(crate::sessions::toolsets::G_VANYLINE_SANDBOX.to_string()))
        .and_then(|c| c.with_toolset(crate::sessions::toolsets::G_VANYLINE_UI.to_string()))
        .and_then(|c| c.with_toolset(crate::sessions::toolsets::G_VANYLINE_ARTIFACTS.to_string()))
        .and_then(|c| c.with_toolset(crate::sessions::toolsets::G_VANYLINE_SPECDD.to_string()))
        .and_then(|c| c.with_toolset(crate::sessions::toolsets::G_VANYLINE_WORKFLOWS.to_string()))
        .and_then(|c| c.with_toolset(crate::sessions::toolsets::G_VANYLINE_TODO.to_string()))
        .and_then(|c| with_namespace(c, entity))
        .and_then(|c| c.with_role(SANDBOX_ROLE.to_string(), id.to_string()));
    built.map_err(|e| {
        tracing::warn!("VNL-APP-SES-105: hôte lymaille — contexte sandbox {id} refusé par la crate toolsets: {e}");
        HostError
    })
}

fn with_namespace(
    ctx: lymaille::ToolsetContext,
    entity: &HostEntity,
) -> ToolsetsResult<lymaille::ToolsetContext> {
    match &entity.namespace {
        Some(ns) => ctx.with_parameter("namespace".to_string(), serde_json::json!(ns)),
        None => Ok(ctx),
    }
}

/// Lit la colonne `script_grants` d'un type : un objet à exactement `toolsets` et `modules`,
/// tableaux de chaînes. Toute autre forme ⇒ `None`.
fn lire_grants(valeur: &serde_json::Value) -> Option<ScriptGrants> {
    let objet = valeur.as_object()?;
    if objet.len() != 2 {
        return None;
    }
    let liste = |cle: &str| -> Option<Vec<String>> {
        objet
            .get(cle)?
            .as_array()?
            .iter()
            .map(|v| v.as_str().map(str::to_string))
            .collect()
    };
    Some(ScriptGrants {
        toolsets: liste("toolsets")?,
        modules: liste("modules")?,
    })
}

/// Insère `valeur` sous la clé `sous` de `cible` (objet JSON du contexte) seulement si la clé
/// `cle` y est absente — les clés posées par l'application priment (`FR-25`).
fn inserer_si_absent(
    cible: &mut serde_json::Map<String, serde_json::Value>,
    sous: &str,
    cle: &str,
    valeur: &serde_json::Value,
) {
    cible
        .entry(sous.to_string())
        .or_insert_with(|| serde_json::json!({}));
    if let Some(table) = cible
        .get_mut(sous)
        .and_then(serde_json::Value::as_object_mut)
    {
        table
            .entry(cle.to_string())
            .or_insert_with(|| valeur.clone());
    }
}

/// Idem pour une surcharge : deux niveaux (`toolset` puis `paramètre`) dans `overrides`,
/// chaque couple absent de la cible ajouté, chaque couple déjà posé conservé (`FR-25`).
fn inserer_surcharge_si_absente(
    cible: &mut serde_json::Map<String, serde_json::Value>,
    toolset: &str,
    cle: &str,
    valeur: &serde_json::Value,
) {
    cible
        .entry("overrides".to_string())
        .or_insert_with(|| serde_json::json!({}));
    let Some(surcharges) = cible
        .get_mut("overrides")
        .and_then(serde_json::Value::as_object_mut)
    else {
        return;
    };
    surcharges
        .entry(toolset.to_string())
        .or_insert_with(|| serde_json::json!({}));
    if let Some(table) = surcharges
        .get_mut(toolset)
        .and_then(serde_json::Value::as_object_mut)
    {
        table
            .entry(cle.to_string())
            .or_insert_with(|| valeur.clone());
    }
}

/// Entries d'un objet JSON d'un contexte sérialisé, en paires (clé, valeur) — vide si absent.
fn entries_de(contexte: &serde_json::Value, cle: &str) -> Vec<(String, serde_json::Value)> {
    contexte
        .get(cle)
        .and_then(serde_json::Value::as_object)
        .map(|objet| objet.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default()
}

#[async_trait]
impl LymailleHost for VnlLymailleHost {
    async fn resolve_mcp(
        &self,
        request: &McpRequest<'_>,
        caller: &CallerPrincipal,
    ) -> Result<McpDecision, HostError> {
        if request.role != SANDBOX_ROLE {
            return Ok(McpDecision::Unprovided);
        }
        let Some((owner, name)) = parse_sandbox_id(request.context) else {
            return Ok(McpDecision::Unprovided);
        };
        // Lien vérifié À CHAQUE appel (`FR-2`) : la révocation est effective à l'appel
        // suivant, pas à la fin de la session (`AC-2`).
        let Some(linked) = self.linked_owner(caller.user_id).await? else {
            tracing::debug!(
                "VNL-APP-SES-102: hôte lymaille — principal sans lien d'owner, rôle refusé"
            );
            return Ok(McpDecision::Denied);
        };
        if owner != linked {
            tracing::debug!(
                "VNL-APP-SES-102: hôte lymaille — le lien d'owner ne couvre pas le contexte {}",
                request.context
            );
            return Ok(McpDecision::Denied);
        }
        let url = match self.gateway.sandbox_mcp_url(&owner, &name).await {
            Ok(url) => url,
            Err(HostGatewayError::Refused) => {
                tracing::debug!(
                    "VNL-APP-SES-103: hôte lymaille — sandbox {owner}/{name} absente, rôle refusé"
                );
                return Ok(McpDecision::Denied);
            }
            Err(HostGatewayError::Internal) => {
                tracing::warn!(
                    "VNL-APP-SES-103: hôte lymaille — panne interne sur l'URL MCP de {owner}/{name}"
                );
                return Err(HostError);
            }
        };
        let token = match self.gateway.owner_token(&owner).await {
            Ok(token) => token,
            Err(HostGatewayError::Refused) => {
                tracing::debug!(
                    "VNL-APP-SES-104: hôte lymaille — jeton de l'Owner {owner} non mint, rôle refusé"
                );
                return Ok(McpDecision::Denied);
            }
            Err(HostGatewayError::Internal) => {
                tracing::warn!(
                    "VNL-APP-SES-104: hôte lymaille — panne interne sur le jeton de l'Owner {owner}"
                );
                return Err(HostError);
            }
        };
        Ok(McpDecision::Granted(McpGrant {
            url,
            token: Zeroizing::new(token.token),
            expires_at: Some(token.expires_at),
            // Une commande de build ou de test dure plus que le défaut de 30 s (`host.sdd`).
            request_timeout: Some(SANDBOX_REQUEST_TIMEOUT),
        }))
    }

    async fn resolve_context(
        &self,
        id: &str,
        caller: &CallerPrincipal,
    ) -> Result<Option<lymaille::ToolsetContext>, HostError> {
        if let Some(name) = parse_project_id(id) {
            let Some(owner) = self.linked_owner(caller.user_id).await? else {
                return Ok(None);
            };
            // Relecture du Project dans le namespace de l'Owner de l'appelant : absent du
            // namespace, absent ou interdit — `None` sans distinction (`AC-3`).
            let entity = match self.gateway.project(&owner, &name).await {
                Ok(entity) => entity,
                Err(HostGatewayError::Refused) => return Ok(None),
                Err(HostGatewayError::Internal) => {
                    tracing::warn!(
                        "VNL-APP-SES-106: hôte lymaille — panne interne sur la relecture du projet {owner}/{name}"
                    );
                    return Err(HostError);
                }
            };
            let ctx = project_context(id, &owner, &name, &entity)?;
            // Toolsets de délégation (`G_delegate` ; `G_review` jamais ici — le contexte
            // projet ne liste pas `G_sandbox`) — après les toolsets de l'application, avant
            // le contexte attribué et les toolsets personnels (`host.sdd`, 0.2.0).
            let ctx = self.nommer_toolsets_delegation(ctx, id, caller).await;
            // Contexte attribué de l'APPELANT (`FR-25`, `DEC-20`) : ajouté après les toolsets
            // de l'application et avant les toolsets personnels — l'écran projet.
            let ctx = self
                .ajouter_contexte_attribue(
                    ctx,
                    caller.user_id,
                    Some(&name),
                    screen_toolsets::SCREEN_PROJECT,
                )
                .await;
            // Toolsets personnels de l'APPELANT, ajoutés après ceux de l'application
            // (`FR-15`, `DEC-14`) — l'écran projet.
            let ctx = self
                .ajouter_toolsets_personnels(ctx, caller.user_id, screen_toolsets::SCREEN_PROJECT)
                .await;
            // « Où suis-je (0.2.0) » (`host.sdd`) : projet et écrans de la session, injectés
            // après le contexte attribué et les toolsets personnels — un paramètre de même
            // nom posé par le contexte l'emporte.
            let ctx = self
                .ajouter_ou_je_suis(ctx, caller.user_id, Some(&name), None)
                .await;
            return Ok(Some(ctx));
        }
        let Some((owner, name)) = parse_sandbox_id(id) else {
            return Ok(None);
        };
        let Some(linked) = self.linked_owner(caller.user_id).await? else {
            return Ok(None);
        };
        if owner != linked {
            return Ok(None);
        }
        let entity = match self.gateway.sandbox(&owner, &name).await {
            Ok(entity) => entity,
            Err(HostGatewayError::Refused) => return Ok(None),
            Err(HostGatewayError::Internal) => {
                tracing::warn!(
                    "VNL-APP-SES-106: hôte lymaille — panne interne sur la relecture de la sandbox {owner}/{name}"
                );
                return Err(HostError);
            }
        };
        let ctx = sandbox_context(id, &owner, &name, &entity)?;
        // Toolsets de délégation (`G_delegate` ; `G_review` quand la liste contient
        // `G_validator` — 0.2.0 « validateur d'office », `host.sdd`) — après les toolsets de
        // l'application, avant le contexte attribué et les toolsets personnels.
        let ctx = self.nommer_toolsets_delegation(ctx, id, caller).await;
        // Contexte attribué de l'APPELANT (`FR-25`, `DEC-20`) : pour le projet dont la
        // sandbox dépend (`spec.project`), emplacement `sandbox` — ajouté après les toolsets
        // de l'application et avant les toolsets personnels.
        let ctx = self
            .ajouter_contexte_attribue(
                ctx,
                caller.user_id,
                entity.project.as_deref(),
                screen_toolsets::SCREEN_SANDBOX,
            )
            .await;
        // Toolsets personnels de l'APPELANT, ajoutés après ceux de l'application
        // (`FR-15`, `DEC-14`) — l'écran sandbox.
        let ctx = self
            .ajouter_toolsets_personnels(ctx, caller.user_id, screen_toolsets::SCREEN_SANDBOX)
            .await;
        // « Où suis-je (0.2.0) » (`host.sdd`) : projet dont dépend la sandbox, ses écrans et
        // le nom de la sandbox — injectés après le contexte attribué et les toolsets
        // personnels, « si absent ».
        let ctx = self
            .ajouter_ou_je_suis(ctx, caller.user_id, entity.project.as_deref(), Some(&name))
            .await;
        Ok(Some(ctx))
    }

    /// Référence du niveau partagé des `Memory` (amendement #146, `dsd/app/memory.md#P-1`) :
    /// même résolution et même portée que `resolve_context` — contexte projet ⇒ le nom du
    /// projet ; contexte sandbox ⇒ le projet dont elle dépend (`spec.project`) ; hors portée,
    /// inconnu ou vide ⇒ `None` sans distinction. Erreurs sans contenu (`HostError`).
    async fn shared_memory_reference(
        &self,
        context: &str,
        caller: &CallerPrincipal,
    ) -> Result<Option<String>, HostError> {
        if let Some(name) = parse_project_id(context) {
            let Some(owner) = self.linked_owner(caller.user_id).await? else {
                return Ok(None);
            };
            // Relecture du Project dans le namespace de l'Owner de l'appelant : absent du
            // namespace, absent ou interdit — `None` sans distinction (même portée que
            // `resolve_context`).
            match self.gateway.project(&owner, &name).await {
                Ok(_) => Ok(Some(name)),
                Err(HostGatewayError::Refused) => Ok(None),
                Err(HostGatewayError::Internal) => {
                    tracing::warn!(
                        "VNL-APP-SES-106: hôte lymaille — panne interne sur la relecture du projet {owner}/{name}"
                    );
                    Err(HostError)
                }
            }
        } else if let Some((owner, name)) = parse_sandbox_id(context) {
            let Some(linked) = self.linked_owner(caller.user_id).await? else {
                return Ok(None);
            };
            if owner != linked {
                return Ok(None);
            }
            match self.gateway.sandbox(&owner, &name).await {
                Ok(entity) => Ok(entity.project),
                Err(HostGatewayError::Refused) => Ok(None),
                Err(HostGatewayError::Internal) => {
                    tracing::warn!(
                        "VNL-APP-SES-106: hôte lymaille — panne interne sur la relecture de la sandbox {owner}/{name}"
                    );
                    Err(HostError)
                }
            }
        } else {
            Ok(None)
        }
    }

    /// Droits de script des écrans projet et sandbox (`FR-2`, ticket #70) : ceux de la version
    /// active du type de catalogue `G_project` / `G_sandbox`, relus à chaque appel. Tout autre
    /// identifiant, type absent ou sans version active ⇒ `None` (échec fermé de miryad-core).
    async fn script_grants(
        &self,
        context: &str,
        _caller: &CallerPrincipal,
    ) -> Result<Option<ScriptGrants>, HostError> {
        let type_name = if parse_project_id(context).is_some() {
            G_PROJECT
        } else if parse_sandbox_id(context).is_some() {
            G_SANDBOX
        } else {
            return Ok(None);
        };
        let ligne = context_type::Entity::find()
            .filter(context_type::Column::Name.eq(type_name))
            .one(&self.db)
            .await
            .map_err(|e| {
                tracing::warn!(
                    "VNL-APP-SES-112: hôte lymaille — lecture du type {type_name} échouée: {e}"
                );
                HostError
            })?;
        let Some(ligne) = ligne else {
            return Ok(None);
        };
        if ligne.active.as_ref().is_none_or(serde_json::Value::is_null) {
            return Ok(None);
        }
        let Some(grants) = lire_grants(&ligne.script_grants) else {
            tracing::warn!(
                "VNL-APP-SES-113: hôte lymaille — script_grants du type {type_name} mal formés"
            );
            return Err(HostError);
        };
        Ok(Some(grants))
    }

    /// Profil par défaut des agents sans profil explicite (`FR-6`, ticket #75) : relu à chaque
    /// appel, jamais mis en cache — changer le réglage joue à l'ouverture de session suivante.
    async fn default_profile(&self) -> Result<Option<String>, HostError> {
        let ligne = app_settings::Entity::find()
            .filter(app_settings::Column::Key.eq(app_settings::KEY_DEFAULT_PROFILE))
            .one(&self.db)
            .await
            .map_err(|e| {
                tracing::warn!(
                    "VNL-APP-SES-110: hôte lymaille — lecture du réglage default_profile échouée: {e}"
                );
                HostError
            })?;
        let Some(ligne) = ligne else {
            return Ok(Some(app_settings::PROFIL_PAR_DEFAUT.to_string()));
        };
        let Some(nom) = app_settings::profil_de_la_valeur(&ligne.value) else {
            tracing::warn!(
                "VNL-APP-SES-111: hôte lymaille — le réglage default_profile n'a pas la forme attendue"
            );
            return Err(HostError);
        };
        Ok(Some(nom.to_string()))
    }

    /// Agent choisi par l'utilisateur (0.2.0, `../api/agent_choices.sdd`) : `true` si et
    /// seulement si `agent` est l'agent effectif de ce principal pour ce contexte — la même
    /// résolution que la route `GET /agent-choices/effective`, relue à chaque appel. Toute
    /// lecture en échec ⇒ `HostError` sans contenu (échec fermé : miryad-core en fait un
    /// refus).
    async fn allows_agent(
        &self,
        context: &str,
        agent: &str,
        caller: &CallerPrincipal,
    ) -> Result<bool, HostError> {
        let effectif = crate::api::agent_choices::effective(&self.db, &caller.subject, context)
            .await
            .map_err(|e| {
                tracing::warn!(
                    "VNL-APP-SES-119: hôte lymaille — agent effectif du contexte {context} illisible: {e}"
                );
                HostError
            })?;
        Ok(effectif.agent == agent)
    }

    /// Sous-agents du projet (`FR-28`, `DEC-21`) : la liste de la ligne `project-subagents`
    /// de l'APPELANT pour ce projet — contexte projet nommé directement ; contexte sandbox
    /// obtenu par la relecture gateway de la sandbox (motif `shared_memory_reference`) —
    /// privée des agents qui ne sont plus utilisables (sous-agent privé de l'appelant ou
    /// sous-agent du catalogue, nature `sub` ; liste vide permise). Sans ligne, le défaut
    /// `["G_validator"]` est rendu TEL QUEL, sans filtrage (0.2.0 « validateur d'office »,
    /// `host.sdd` — remplace « sans ligne : `None` ») ; une ligne, même vide, l'emporte.
    /// Contexte d'un autre type, sandbox absente, projet de la sandbox inconnu ou lecture en
    /// panne : `None` (la définition de l'agent s'applique ; la panne est tracée
    /// `VNL-APP-SES-117` SANS CONTENU — jamais `HostError` sur ce chemin).
    async fn delegation_subagents(
        &self,
        context: &str,
        caller: &CallerPrincipal,
    ) -> Result<Option<Vec<String>>, HostError> {
        let project = match parse_project_id(context) {
            Some(name) => Some(name),
            None => match parse_sandbox_id(context) {
                Some((owner, name)) => match self.gateway.sandbox(&owner, &name).await {
                    Ok(entity) => entity.project,
                    // Sandbox absente : `None` sans distinction (même portée que
                    // `resolve_context`, `AC-3`).
                    Err(HostGatewayError::Refused) => return Ok(None),
                    Err(HostGatewayError::Internal) => {
                        tracing::warn!(
                            "VNL-APP-SES-117: hôte lymaille — panne interne sur la relecture de la sandbox"
                        );
                        return Ok(None);
                    }
                },
                None => return Ok(None),
            },
        };
        let Some(project) = project else {
            return Ok(None);
        };
        let ligne = match project_subagents::Entity::find()
            .filter(project_subagents::Column::OwnerId.eq(caller.user_id))
            .filter(project_subagents::Column::Project.eq(&project))
            .one(&self.db)
            .await
        {
            Ok(Some(ligne)) => ligne,
            // Sans ligne : le validateur d'office (0.2.0, `host.sdd`) — rendu TEL QUEL, sans
            // filtrage ; une ligne, même vide, l'emporte (branche `Ok(Some)` ci-dessus).
            Ok(None) => {
                return Ok(Some(vec![
                    crate::sessions::catalog::G_VANYLINE_VALIDATOR.to_string(),
                ]));
            }
            Err(_) => {
                tracing::warn!(
                    "VNL-APP-SES-117: hôte lymaille — lecture de la liste de sous-agents du projet en échec"
                );
                return Ok(None);
            }
        };
        let Some(liste) = ligne.agents.as_array() else {
            // Forme qui ne peut pas être une liste de noms : compté « lecture en panne ».
            tracing::warn!(
                "VNL-APP-SES-117: hôte lymaille — liste de sous-agents du projet illisible"
            );
            return Ok(None);
        };
        let Some(utilisables) = self.filtrer_sous_agents(caller.user_id, liste).await else {
            return Ok(None);
        };
        Ok(Some(utilisables))
    }

    /// Sandboxes désignables (`FR-23`, `DEC-19`) : pour un contexte `H_` de projet ou de
    /// sandbox, et seulement si le principal est lié à l'Owner (pour un contexte sandbox,
    /// l'Owner de l'identifiant doit égaler le lien — motif `resolve_context`), le couple
    /// (nom de la Sandbox, identifiant `H_sandbox_<owner>_<nom>`) pour chaque Sandbox de CE
    /// projet. Tout autre contexte, Owner non lié ou liste illisible : vec vide (aucune
    /// désignation n'est alors possible ; la panne est tracée `VNL-APP-SES-118` SANS
    /// CONTENU — jamais `HostError` sur ce chemin). Les droits du sous-agent désigné restent
    /// ceux de `resolve_context` et `resolve_mcp`, sans chemin de jeton nouveau.
    async fn delegation_targets(
        &self,
        context: &str,
        caller: &CallerPrincipal,
    ) -> Result<Vec<(String, String)>, HostError> {
        let (owner, project) = match parse_project_id(context) {
            Some(name) => match self.linked_owner(caller.user_id).await {
                Ok(Some(owner)) => (owner, name),
                Ok(None) => return Ok(vec![]),
                Err(_) => {
                    tracing::warn!(
                        "VNL-APP-SES-118: hôte lymaille — lecture du lien d'Owner en échec"
                    );
                    return Ok(vec![]);
                }
            },
            None => match parse_sandbox_id(context) {
                Some((owner, name)) => {
                    // Le lien doit couvrir l'identifiant (motif `resolve_context`).
                    match self.linked_owner(caller.user_id).await {
                        Ok(Some(lie)) if lie == owner => {}
                        Ok(_) => return Ok(vec![]),
                        Err(_) => {
                            tracing::warn!(
                                "VNL-APP-SES-118: hôte lymaille — lecture du lien d'Owner en échec"
                            );
                            return Ok(vec![]);
                        }
                    }
                    // Le projet du contexte : relecture de la sandbox (motif
                    // `shared_memory_reference`) ; sandbox absente : rien à désigner, sans
                    // distinction.
                    match self.gateway.sandbox(&owner, &name).await {
                        Ok(entity) => match entity.project {
                            Some(project) => (owner, project),
                            None => return Ok(vec![]),
                        },
                        Err(HostGatewayError::Refused) => return Ok(vec![]),
                        Err(HostGatewayError::Internal) => {
                            tracing::warn!(
                                "VNL-APP-SES-118: hôte lymaille — panne interne sur la relecture de la sandbox"
                            );
                            return Ok(vec![]);
                        }
                    }
                }
                None => return Ok(vec![]),
            },
        };
        match self.gateway.sandboxes_of_project(&owner, &project).await {
            Ok(cibles) => Ok(cibles
                .into_iter()
                .map(|nom| (nom.clone(), h_sandbox_id(&owner, &nom)))
                .collect()),
            // Liste illisible, quelle que soit la cause : vec vide, tracé sans contenu.
            Err(HostGatewayError::Refused | HostGatewayError::Internal) => {
                tracing::warn!(
                    "VNL-APP-SES-118: hôte lymaille — liste des sandboxes du projet illisible"
                );
                Ok(vec![])
            }
        }
    }
}

/// Support de test (aucun contrat) : capture des messages `tracing` émis pendant une
/// résolution — les identifiants journalisés sont un contrat de `host.sdd`, pas une API
/// (même motif que `./events.rs`).
#[cfg(test)]
mod test_support {
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Buf(Arc<Mutex<Vec<u8>>>);

    struct BufWriter(Buf);

    impl std::io::Write for BufWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0
                .0
                .lock()
                .expect("tampon de capture jamais corrompu")
                .extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl tracing_subscriber::fmt::MakeWriter<'_> for Buf {
        type Writer = BufWriter;
        fn make_writer(&self) -> Self::Writer {
            BufWriter(self.clone())
        }
    }

    /// Exécute `f` sous un subscriber `fmt` mémoire (niveau `warn`), rend sa sortie et les
    /// lignes journalisées.
    pub(super) fn capture_logs<T>(f: impl FnOnce() -> T) -> (T, Vec<String>) {
        let buf = Buf::default();
        let subscriber = tracing_subscriber::fmt::Subscriber::builder()
            .with_writer(buf.clone())
            .with_ansi(false)
            .with_max_level(tracing::Level::WARN)
            .finish();
        let sortie = tracing::subscriber::with_default(subscriber, f);
        let octets = {
            let mut garde = buf.0.lock().expect("tampon de capture jamais corrompu");
            std::mem::take(&mut *garde)
        };
        let lignes = String::from_utf8_lossy(&octets)
            .lines()
            .map(str::to_owned)
            .collect();
        (sortie, lignes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::real_db;
    use chrono::{TimeZone as _, Utc};
    use sea_orm::{ActiveModelTrait, ActiveValue::NotSet, ConnectionTrait as _, Set};
    use std::collections::{HashMap, HashSet};
    use std::sync::Mutex;

    // ── Gateway factice (seam HostGateway — pas de faux VnlK8sClient, convention
    // anti-mock lib/src/k8s.sdd ; jurisprudence des seams de workflow/runtime.rs) ──

    #[derive(Clone)]
    struct GatewayState {
        /// Décision de `sandbox_mcp_url` (garde d'existence + URL).
        mcp_url: Result<String, HostGatewayError>,
        /// Décision de `owner_token` (mint du jeton).
        token: Result<OwnerToken, HostGatewayError>,
        /// (owner, nom) des Projects existants.
        projects: HashSet<(String, String)>,
        /// (owner, nom) des Sandboxes existantes → nom du projet dont elles dépendent.
        sandboxes: HashMap<(String, String), String>,
        /// (owner, nom) de chaque appel reçu — preuve de l'absence de cache de l'hôte.
        mcp_calls: Vec<(String, String)>,
        token_calls: usize,
        sandbox_calls: Vec<(String, String)>,
        project_calls: Vec<(String, String)>,
        /// Panne injectée sur `sandboxes_of_project` (tests de la trace `VNL-APP-SES-118`).
        sandboxes_panne: Option<HostGatewayError>,
    }

    impl Default for GatewayState {
        fn default() -> Self {
            Self {
                mcp_url: Ok("http://sandbox-web.ana-ns.svc:3000/mcp".to_string()),
                token: Ok(OwnerToken {
                    token: "jwt-du-sa-d-ana".to_string(),
                    expires_at: Utc.with_ymd_and_hms(2026, 11, 12, 12, 0, 0).unwrap(),
                }),
                projects: HashSet::new(),
                sandboxes: HashMap::new(),
                mcp_calls: Vec::new(),
                token_calls: 0,
                sandbox_calls: Vec::new(),
                project_calls: Vec::new(),
                sandboxes_panne: None,
            }
        }
    }

    struct FakeGateway(Arc<Mutex<GatewayState>>);

    impl HostGateway for FakeGateway {
        fn sandbox_mcp_url<'a>(
            &'a self,
            owner: &'a str,
            name: &'a str,
        ) -> Pin<Box<dyn std::future::Future<Output = Result<String, HostGatewayError>> + Send + 'a>>
        {
            Box::pin(async move {
                let mut g = self.0.lock().unwrap();
                g.mcp_calls.push((owner.to_string(), name.to_string()));
                g.mcp_url.clone()
            })
        }
        fn owner_token<'a>(
            &'a self,
            owner: &'a str,
        ) -> Pin<
            Box<dyn std::future::Future<Output = Result<OwnerToken, HostGatewayError>> + Send + 'a>,
        > {
            Box::pin(async move {
                let _ = owner;
                let mut g = self.0.lock().unwrap();
                g.token_calls = g.token_calls.saturating_add(1);
                g.token.clone()
            })
        }
        fn sandbox<'a>(
            &'a self,
            owner: &'a str,
            name: &'a str,
        ) -> Pin<
            Box<dyn std::future::Future<Output = Result<HostEntity, HostGatewayError>> + Send + 'a>,
        > {
            Box::pin(async move {
                let key = (owner.to_string(), name.to_string());
                let mut g = self.0.lock().unwrap();
                g.sandbox_calls.push(key.clone());
                match g.sandboxes.get(&key) {
                    Some(project) => Ok(HostEntity {
                        name: name.to_string(),
                        namespace: Some(format!("vanyline-{owner}")),
                        project: Some(project.clone()),
                    }),
                    None => Err(HostGatewayError::Refused),
                }
            })
        }
        fn project<'a>(
            &'a self,
            owner: &'a str,
            name: &'a str,
        ) -> Pin<
            Box<dyn std::future::Future<Output = Result<HostEntity, HostGatewayError>> + Send + 'a>,
        > {
            Box::pin(async move {
                let key = (owner.to_string(), name.to_string());
                let mut g = self.0.lock().unwrap();
                g.project_calls.push(key.clone());
                if g.projects.contains(&key) {
                    Ok(HostEntity {
                        name: name.to_string(),
                        namespace: Some(format!("vanyline-{owner}")),
                        project: None,
                    })
                } else {
                    Err(HostGatewayError::Refused)
                }
            })
        }
        fn sandboxes_of_project<'a>(
            &'a self,
            owner: &'a str,
            project: &'a str,
        ) -> Pin<
            Box<
                dyn std::future::Future<Output = Result<Vec<String>, HostGatewayError>> + Send + 'a,
            >,
        > {
            Box::pin(async move {
                let g = self.0.lock().unwrap();
                if let Some(panne) = g.sandboxes_panne {
                    return Err(panne);
                }
                Ok(g.sandboxes
                    .iter()
                    .filter(|((o, _), p)| o.as_str() == owner && p.as_str() == project)
                    .map(|((_, nom), _)| nom.clone())
                    .collect())
            })
        }
    }

    /// Hôte sur base réelle + gateway factice ; retourne l'hôte, l'état observable du
    /// gateway, les id des utilisateurs et la connexion (pour retoucher les liens en cours
    /// de test).
    async fn host_with(
        links: &[(&str, &str)],
        configure: impl FnOnce(&mut GatewayState),
    ) -> (
        VnlLymailleHost,
        Arc<Mutex<GatewayState>>,
        HashMap<String, i32>,
        sea_orm::DatabaseConnection,
    ) {
        let db = real_db().await;
        let mut ids = HashMap::new();
        for (subject, owner) in links {
            let user = miryad_core::users::resolve_user(&db, subject, None)
                .await
                .expect("utilisateur miryad résolu");
            owner_links::ActiveModel {
                id: NotSet,
                user_id: Set(user.id),
                k8s_owner_name: Set(Some((*owner).to_string())),
            }
            .insert(&db)
            .await
            .expect("lien d'owner posé");
            ids.insert((*subject).to_string(), user.id);
        }
        let mut state = GatewayState::default();
        configure(&mut state);
        let shared = Arc::new(Mutex::new(state));
        let host = VnlLymailleHost::new(db.clone(), Arc::new(FakeGateway(Arc::clone(&shared))));
        (host, shared, ids, db)
    }

    fn caller_for(ids: &HashMap<String, i32>, subject: &str) -> CallerPrincipal {
        CallerPrincipal {
            user_id: *ids
                .get(subject)
                .unwrap_or_else(|| panic!("utilisateur {subject} absent des fixtures")),
            subject: subject.to_string(),
            is_admin: false,
        }
    }

    fn request<'a>(context: &'a str, role: &'a str) -> McpRequest<'a> {
        McpRequest {
            context,
            role,
            session: "s",
        }
    }

    fn params(
        ctx: &lymaille::ToolsetContext,
    ) -> std::collections::BTreeMap<String, serde_json::Value> {
        ctx.resolve(Vec::<(String, String, serde_json::Value)>::new())
            .expect("la résolution sans default réussit")
            .shared()
            .clone()
    }

    fn role_names(ctx: &lymaille::ToolsetContext) -> Vec<String> {
        ctx.resolve(Vec::<(String, String, serde_json::Value)>::new())
            .expect("la résolution sans default réussit")
            .roles()
            .to_vec()
    }

    /// Les paramètres résolus d'un toolset du contexte résolu. `resolve` ne rend que les
    /// toolsets portés par des surcharges ou des defaults : une carte vide signifie donc qu'
    /// aucune surcharge ne porte sur ce toolset.
    fn toolset_params(
        ctx: &lymaille::ToolsetContext,
        toolset: &str,
    ) -> std::collections::BTreeMap<String, serde_json::Value> {
        ctx.resolve(Vec::<(String, String, serde_json::Value)>::new())
            .expect("la résolution sans default réussit")
            .toolsets()
            .get(toolset)
            .cloned()
            .unwrap_or_default()
    }

    // ── Scenario « utilisateur lié obtient le serveur sandbox » ──

    #[tokio::test]
    async fn utilisateur_lie_obtient_le_grant_sandbox() {
        let (host, state, ids, _) = host_with(&[("sub-ana", "ana")], |_| {}).await;
        let decision = host
            .resolve_mcp(
                &request(&h_sandbox_id("ana", "web"), "sandbox"),
                &caller_for(&ids, "sub-ana"),
            )
            .await
            .expect("la résolution réussit");
        let McpDecision::Granted(grant) = decision else {
            panic!("attendu Granted, obtenu : {decision:?}");
        };
        assert_eq!(grant.url, "http://sandbox-web.ana-ns.svc:3000/mcp");
        assert_eq!(&*grant.token, "jwt-du-sa-d-ana");
        assert_eq!(
            grant.expires_at,
            Some(Utc.with_ymd_and_hms(2026, 11, 12, 12, 0, 0).unwrap())
        );
        let g = state.lock().unwrap();
        assert_eq!(g.mcp_calls, vec![("ana".to_string(), "web".to_string())]);
        assert_eq!(g.token_calls, 1);
    }

    /// Scenario « la sandbox a une heure pour répondre » (`host.sdd`, 2027-01-01) : le
    /// `McpGrant` du serveur MCP de la sandbox porte `request_timeout` = 3600 s — une
    /// commande de build ou de test dure plus que le défaut de 30 s.
    #[tokio::test]
    async fn la_sandbox_a_une_heure_pour_repondre() {
        let (host, _state, ids, _) = host_with(&[("sub-ana", "ana")], |_| {}).await;
        let decision = host
            .resolve_mcp(
                &request(&h_sandbox_id("ana", "web"), "sandbox"),
                &caller_for(&ids, "sub-ana"),
            )
            .await
            .expect("la résolution réussit");
        let McpDecision::Granted(grant) = decision else {
            panic!("attendu Granted, obtenu : {decision:?}");
        };
        assert_eq!(
            grant.request_timeout,
            Some(std::time::Duration::from_secs(3600)),
            "une commande de build ou de test dure plus que le défaut de 30 s"
        );
    }

    /// Le jeton transite par un `Zeroizing` et le `Debug` du grant reste opaque (`FR-4`).
    #[tokio::test]
    async fn grant_ne_divulgue_ni_jeton_ni_url_en_debug() {
        let (host, _state, ids, _) = host_with(&[("sub-ana", "ana")], |_| {}).await;
        let decision = host
            .resolve_mcp(
                &request(&h_sandbox_id("ana", "web"), "sandbox"),
                &caller_for(&ids, "sub-ana"),
            )
            .await
            .expect("la résolution réussit");
        let rendu = format!("{decision:?}");
        assert!(
            !rendu.contains("jwt-du-sa-d-ana"),
            "le jeton fuit : {rendu}"
        );
        assert!(!rendu.contains("sandbox-web"), "l'URL fuit : {rendu}");
    }

    /// Le `Must not` « mettre en cache le `McpGrant` » : chaque appel remint et relit —
    /// aucun cache propre à l'hôte (`FR-2`, `FR-4`).
    #[tokio::test]
    async fn grant_jamais_cache_par_l_hote() {
        let (host, state, ids, _) = host_with(&[("sub-ana", "ana")], |_| {}).await;
        let caller = caller_for(&ids, "sub-ana");
        let id = h_sandbox_id("ana", "web");
        for _ in 0..2 {
            let decision = host
                .resolve_mcp(&request(&id, "sandbox"), &caller)
                .await
                .expect("la résolution réussit");
            assert!(matches!(decision, McpDecision::Granted(_)));
        }
        let g = state.lock().unwrap();
        assert_eq!(g.token_calls, 2, "l'hôte a cache le jeton");
        assert_eq!(g.mcp_calls.len(), 2, "l'hôte a cache l'URL");
    }

    // ── Scenario « lien supprimé en cours de session » (`AC-2`) ──

    #[tokio::test]
    async fn lien_supprime_en_cours_de_session_denie_sans_reutiliser_le_jeton() {
        let (host, state, ids, db) = host_with(&[("sub-ana", "ana")], |_| {}).await;
        let caller = caller_for(&ids, "sub-ana");
        let id = h_sandbox_id("ana", "web");
        let decision = host
            .resolve_mcp(&request(&id, "sandbox"), &caller)
            .await
            .expect("la résolution réussit");
        assert!(matches!(decision, McpDecision::Granted(_)));

        // suppression du lien — la révocation est effective à l'appel suivant (`AC-2`)
        db.execute_raw(sea_orm::Statement::from_string(
            sea_orm::DatabaseBackend::Sqlite,
            "DELETE FROM vanyline_owner_links".to_string(),
        ))
        .await
        .expect("le lien est supprimé");

        let decision = host
            .resolve_mcp(&request(&id, "sandbox"), &caller)
            .await
            .expect("la résolution réussit");
        assert!(
            matches!(decision, McpDecision::Denied),
            "attendu Denied, obtenu : {decision:?}"
        );
        let g = state.lock().unwrap();
        assert_eq!(g.token_calls, 1, "le jeton a été reminté après révocation");
        assert_eq!(
            g.mcp_calls.len(),
            1,
            "la vérification du lien n'a pas précédé l'accès K8s"
        );
    }

    #[tokio::test]
    async fn principal_sans_lien_est_denie() {
        let (host, state, _ids, _) = host_with(&[], |_| {}).await;
        let decision = host
            .resolve_mcp(
                &request(&h_sandbox_id("ana", "web"), "sandbox"),
                &CallerPrincipal {
                    user_id: 42,
                    subject: "inconnu".to_string(),
                    is_admin: false,
                },
            )
            .await
            .expect("la résolution réussit");
        assert!(
            matches!(decision, McpDecision::Denied),
            "attendu Denied, obtenu : {decision:?}"
        );
        let g = state.lock().unwrap();
        assert!(g.mcp_calls.is_empty(), "un mint a eu lieu sans lien");
    }

    /// Lien vers un autre owner que celui de l'identifiant ⇒ Denied (`FR-2`).
    #[tokio::test]
    async fn lien_d_un_autre_owner_ne_pourvoit_pas() {
        let (host, state, ids, _) = host_with(&[("sub-bob", "bob")], |_| {}).await;
        let decision = host
            .resolve_mcp(
                &request(&h_sandbox_id("ana", "web"), "sandbox"),
                &caller_for(&ids, "sub-bob"),
            )
            .await
            .expect("la résolution réussit");
        assert!(
            matches!(decision, McpDecision::Denied),
            "attendu Denied, obtenu : {decision:?}"
        );
        let g = state.lock().unwrap();
        assert!(g.mcp_calls.is_empty());
    }

    /// Autres contextes et autres rôles ⇒ `Unprovided` (`FR-2`, `DEC-2`) — repli sur la
    /// liaison `mcp_servers` de miryad-core.
    #[tokio::test]
    async fn hors_contexte_sandbox_ou_role_autre_ne_pourvoit_rien() {
        let (host, state, ids, _) = host_with(&[("sub-ana", "ana")], |_| {}).await;
        let caller = caller_for(&ids, "sub-ana");
        let cases = [
            ("G_prod", "sandbox"),
            (&h_project_id("mon-projet"), "sandbox"),
            (&h_sandbox_id("ana", "web"), "fetch"),
            ("H_sandbox_anaweb", "sandbox"),
            ("H_sandbox_", "sandbox"),
        ];
        for (context, role) in cases {
            let decision = host
                .resolve_mcp(&request(context, role), &caller)
                .await
                .expect("la résolution réussit");
            assert!(
                matches!(decision, McpDecision::Unprovided),
                "contexte {context:?} rôle {role:?} : attendu Unprovided, obtenu {decision:?}"
            );
        }
        let g = state.lock().unwrap();
        assert!(g.mcp_calls.is_empty());
    }

    /// Sandbox absente ⇒ Denied, pas de mint (`FR-2`).
    #[tokio::test]
    async fn sandbox_absente_denie_sans_mint() {
        let (host, state, ids, _) = host_with(&[("sub-ana", "ana")], |g| {
            g.mcp_url = Err(HostGatewayError::Refused);
        })
        .await;
        let decision = host
            .resolve_mcp(
                &request(&h_sandbox_id("ana", "web"), "sandbox"),
                &caller_for(&ids, "sub-ana"),
            )
            .await
            .expect("la résolution réussit");
        assert!(
            matches!(decision, McpDecision::Denied),
            "attendu Denied, obtenu : {decision:?}"
        );
        let g = state.lock().unwrap();
        assert_eq!(g.token_calls, 0, "mint émis pour une sandbox absente");
    }

    /// `TokenRequest` en échec ⇒ Denied (Must de `host.sdd`).
    #[tokio::test]
    async fn token_en_echec_denie() {
        let (host, _state, ids, _) = host_with(&[("sub-ana", "ana")], |g| {
            g.token = Err(HostGatewayError::Refused);
        })
        .await;
        let decision = host
            .resolve_mcp(
                &request(&h_sandbox_id("ana", "web"), "sandbox"),
                &caller_for(&ids, "sub-ana"),
            )
            .await
            .expect("la résolution réussit");
        assert!(
            matches!(decision, McpDecision::Denied),
            "attendu Denied, obtenu : {decision:?}"
        );
    }

    /// Panne interne (cluster injoignable) ⇒ `HostError` sans contenu (`Handles`, `FR-1`) :
    /// ni texte, ni jeton.
    #[tokio::test]
    async fn panne_interne_hoteerror_sans_contenu() {
        let (host, _state, ids, _) = host_with(&[("sub-ana", "ana")], |g| {
            g.mcp_url = Err(HostGatewayError::Internal);
        })
        .await;
        let result = host
            .resolve_mcp(
                &request(&h_sandbox_id("ana", "web"), "sandbox"),
                &caller_for(&ids, "sub-ana"),
            )
            .await;
        let erreur = result.expect_err("attendu HostError");
        assert_eq!(format!("{erreur}"), "host resolution failed");
        assert_eq!(format!("{erreur:?}"), "HostError");
    }

    // ── Scenario « hors portée et inconnu indiscernables » (`AC-3`) + resolve_context ──

    #[tokio::test]
    async fn hors_portee_et_inconnu_indiscernables() {
        let (host, _state, ids, _) = host_with(&[("sub-bob", "bob")], |g| {
            g.projects
                .insert(("ana".to_string(), "secret-proj".to_string()));
        })
        .await;
        let caller = caller_for(&ids, "sub-bob");
        // projet d'un autre utilisateur : absent du namespace de bob ⇒ None
        let interdit = host
            .resolve_context(&h_project_id("secret-proj"), &caller)
            .await
            .expect("la résolution réussit");
        // projet inexistant : même réponse, sans distinction
        let absent = host
            .resolve_context(&h_project_id("inexistant"), &caller)
            .await
            .expect("la résolution réussit");
        assert!(interdit.is_none(), "projet d'autrui : {interdit:?}");
        assert_eq!(
            format!("{interdit:?}"),
            format!("{absent:?}"),
            "inexistant et interdit doivent être indiscernables"
        );
    }

    #[tokio::test]
    async fn resolve_context_projet_rend_les_parametres_sans_role() {
        let (host, _state, ids, _) = host_with(&[("sub-ana", "ana")], |g| {
            g.projects
                .insert(("ana".to_string(), "mon-projet".to_string()));
        })
        .await;
        let id = h_project_id("mon-projet");
        let ctx = host
            .resolve_context(&id, &caller_for(&ids, "sub-ana"))
            .await
            .expect("la résolution réussit")
            .expect("le contexte du projet est rendu");
        let p = params(&ctx);
        assert_eq!(p["owner"], serde_json::json!("ana"));
        assert_eq!(p["name"], serde_json::json!("mon-projet"));
        assert_eq!(p["namespace"], serde_json::json!("vanyline-ana"));
        assert!(role_names(&ctx).is_empty(), "un projet ne lie pas de rôle");
    }

    #[tokio::test]
    async fn resolve_context_sandbox_rend_le_role_sandbox() {
        let (host, _state, ids, _) = host_with(&[("sub-ana", "ana")], |g| {
            g.sandboxes.insert(
                ("ana".to_string(), "web".to_string()),
                "mon-projet".to_string(),
            );
        })
        .await;
        let id = h_sandbox_id("ana", "web");
        let ctx = host
            .resolve_context(&id, &caller_for(&ids, "sub-ana"))
            .await
            .expect("la résolution réussit")
            .expect("le contexte de la sandbox est rendu");
        let p = params(&ctx);
        assert_eq!(p["owner"], serde_json::json!("ana"));
        assert_eq!(p["name"], serde_json::json!("web"));
        assert_eq!(role_names(&ctx), vec!["sandbox".to_string()]);
    }

    /// Scenario « les contextes d'écran nomment leurs toolsets » (`host.sdd`) — le contexte
    /// du Project nomme exactement `G_resources`, `G_ui`,
    /// `G_artifacts`, `G_specdd`, `G_workflows`, `G_feeds`,
    /// `G_project_sandboxes` et `G_todo` ; celui de la Sandbox nomme ces six et
    /// `G_sandbox`, JAMAIS `G_feeds` ni `G_project_sandboxes` (`FR-13`, `DEC-12`,
    /// `dsd/app/ui-actions.md#P-2`, `dsd/app/artifacts.md#FR-3`, `dsd/app/planning.md#P-2`,
    /// `./workflows_module.sdd`, `./feeds_module.sdd` : les flux sont portés par le projet,
    /// pas par la sandbox ; `./project_module.sdd` : les sandboxes du projet ne se pilotent
    /// que depuis le projet, `dsd/app/sessions.md#FR-21` ; `./toolsets.sdd`, `G_todo`
    /// 0.2.0, Scenario « la todo est offerte aux agents »).
    #[tokio::test]
    async fn les_contextes_d_ecran_nomment_leurs_toolsets() {
        let (host, _state, ids, db) = host_with(&[("sub-ana", "ana")], |g| {
            g.projects
                .insert(("ana".to_string(), "mon-projet".to_string()));
            g.sandboxes.insert(
                ("ana".to_string(), "web".to_string()),
                "mon-projet".to_string(),
            );
        })
        .await;
        // Test hors délégation : ligne de sous-agents vide — sans elle, le validateur
        // d'office (`host.sdd`, 0.2.0) nommerait `G_delegate` aux deux contextes.
        let ana = *ids.get("sub-ana").expect("Ana dans les fixtures");
        poser_ligne_subagents(&db, ana, "mon-projet", &[]).await;
        let projet = host
            .resolve_context(&h_project_id("mon-projet"), &caller_for(&ids, "sub-ana"))
            .await
            .expect("la résolution réussit")
            .expect("le contexte du projet est rendu");
        assert_eq!(
            projet.toolset_names(),
            [
                crate::sessions::toolsets::G_VANYLINE_RESOURCES,
                crate::sessions::toolsets::G_VANYLINE_UI,
                crate::sessions::toolsets::G_VANYLINE_ARTIFACTS,
                crate::sessions::toolsets::G_VANYLINE_SPECDD,
                crate::sessions::toolsets::G_VANYLINE_WORKFLOWS,
                crate::sessions::toolsets::G_VANYLINE_FEEDS,
                crate::sessions::toolsets::G_VANYLINE_PROJECT_SANDBOXES,
                crate::sessions::toolsets::G_VANYLINE_TODO,
            ],
            "le contexte du projet nomme exactement les huit toolsets de la spec"
        );
        let sandbox = host
            .resolve_context(&h_sandbox_id("ana", "web"), &caller_for(&ids, "sub-ana"))
            .await
            .expect("la résolution réussit")
            .expect("le contexte de la sandbox est rendu");
        assert_eq!(
            sandbox.toolset_names(),
            [
                crate::sessions::toolsets::G_VANYLINE_RESOURCES,
                crate::sessions::toolsets::G_VANYLINE_SANDBOX,
                crate::sessions::toolsets::G_VANYLINE_UI,
                crate::sessions::toolsets::G_VANYLINE_ARTIFACTS,
                crate::sessions::toolsets::G_VANYLINE_SPECDD,
                crate::sessions::toolsets::G_VANYLINE_WORKFLOWS,
                crate::sessions::toolsets::G_VANYLINE_TODO,
            ],
            "le contexte de la sandbox nomme ces six et G_sandbox — jamais G_feeds ni \
             G_project_sandboxes"
        );
    }

    /// Hors portée de l'appelant (lien vers un autre owner) ⇒ `None` sans distinction.
    #[tokio::test]
    async fn resolve_context_sandbox_hors_portee_none() {
        let (host, _state, ids, _) = host_with(&[("sub-bob", "bob")], |g| {
            g.sandboxes.insert(
                ("ana".to_string(), "web".to_string()),
                "mon-projet".to_string(),
            );
        })
        .await;
        let ctx = host
            .resolve_context(&h_sandbox_id("ana", "web"), &caller_for(&ids, "sub-bob"))
            .await
            .expect("la résolution réussit");
        assert!(ctx.is_none(), "attendu None, obtenu : {ctx:?}");
    }

    /// Tout autre identifiant ⇒ `None` (`FR-3`) : catalogue, hors alphabet, troncature,
    /// sandbox sans jointure.
    #[tokio::test]
    async fn resolve_context_hors_portee_none() {
        let (host, _state, ids, _) = host_with(&[("sub-ana", "ana")], |_| {}).await;
        let caller = caller_for(&ids, "sub-ana");
        for id in [
            "G_prod",
            "H_foo",
            "H_project_",
            "H_sandbox_ana",
            "H_sandbox_ana_",
            "H_sandbox__web",
            "h_project_monojet",
            "",
        ] {
            let ctx = host
                .resolve_context(id, &caller)
                .await
                .expect("la résolution réussit");
            assert!(ctx.is_none(), "{id:?} : attendu None, obtenu {ctx:?}");
        }
    }

    /// Un utilisateur sans lien ne résout aucun contexte (`FR-3`).
    #[tokio::test]
    async fn resolve_context_sans_lien_none() {
        let (host, _state, _ids, _) = host_with(&[], |_| {}).await;
        let ctx = host
            .resolve_context(
                &h_project_id("mon-projet"),
                &CallerPrincipal {
                    user_id: 42,
                    subject: "inconnu".to_string(),
                    is_admin: false,
                },
            )
            .await
            .expect("la résolution réussit");
        assert!(ctx.is_none(), "attendu None, obtenu : {ctx:?}");
    }

    /// Scenario « référence de mémoire partagée » (amendement #146) : le contexte projet
    /// rend le nom du projet ; le contexte sandbox rend le projet dont elle dépend ; un
    /// projet hors portée, un contexte inconnu et un contexte vide rendent `None` — hors
    /// portée et inconnu indiscernables (même portée que `resolve_context`).
    #[tokio::test]
    async fn reference_de_memoire_partagee() {
        let (host, _state, ids, _) = host_with(&[("sub-ana", "ana"), ("sub-bob", "bob")], |g| {
            g.projects
                .insert(("ana".to_string(), "mon-projet".to_string()));
            g.projects
                .insert(("bob".to_string(), "secret-proj".to_string()));
            g.sandboxes.insert(
                ("ana".to_string(), "web".to_string()),
                "mon-projet".to_string(),
            );
        })
        .await;
        let ana = caller_for(&ids, "sub-ana");

        // Contexte projet : le nom du projet.
        assert_eq!(
            host.shared_memory_reference(&h_project_id("mon-projet"), &ana)
                .await
                .expect("la résolution réussit"),
            Some("mon-projet".to_string()),
            "contexte projet : le nom du projet"
        );
        // Contexte sandbox : le projet dont la sandbox dépend.
        assert_eq!(
            host.shared_memory_reference(&h_sandbox_id("ana", "web"), &ana)
                .await
                .expect("la résolution réussit"),
            Some("mon-projet".to_string()),
            "contexte sandbox : le projet de la sandbox"
        );

        // Projet hors portée (celui de bob, lu par ana), contexte inconnu et contexte
        // vide : `None` — hors portée et inconnu indiscernables.
        let hors_portee = host
            .shared_memory_reference(&h_project_id("secret-proj"), &ana)
            .await
            .expect("la résolution réussit");
        let inconnu = host
            .shared_memory_reference("H_inconnu", &ana)
            .await
            .expect("la résolution réussit");
        let vide = host
            .shared_memory_reference("", &ana)
            .await
            .expect("la résolution réussit");
        assert!(
            hors_portee.is_none(),
            "projet hors portée : {hors_portee:?}"
        );
        assert!(inconnu.is_none(), "contexte inconnu : {inconnu:?}");
        assert!(vide.is_none(), "contexte vide : {vide:?}");
        assert_eq!(
            format!("{hors_portee:?}"),
            format!("{inconnu:?}"),
            "hors portée et inconnu doivent être indiscernables"
        );
    }

    // ── Scenario « l'agent sait sur quel projet il est » (`host.sdd`, 0.2.0) ──

    /// Hôte factice d'Ana : le projet `vynil` et sa sandbox `dev`, un vrai serveur MCP
    /// factice et un jeton non expiré — le connecteur rmcp s'ouvre à la construction du
    /// module MCP (`mcp_module` liste les outils) et le contexte de sandbox lie le rôle
    /// `sandbox`. Même motif que
    /// `un_run_reel_delegue_depuis_la_liste_puis_vers_une_sandbox` (le jeton par défaut de
    /// la fixture, 2026-11-12, est dans le passé). Le serveur factice est RENDU avec
    /// l'hôte : il doit rester vivant pendant le run.
    async fn hote_ana_vynil_dev(
        db: DatabaseConnection,
    ) -> (
        miryad_core::lymaille::SharedHost,
        crate::sessions::tests::ServeurMcpFactice,
    ) {
        let mcp = crate::sessions::tests::ServeurMcpFactice::demarrer().await;
        let mut etat_gateway = GatewayState {
            mcp_url: Ok(mcp.adresse().to_string()),
            token: Ok(OwnerToken {
                token: "jwt-du-sa-d-ana".to_string(),
                expires_at: Utc.with_ymd_and_hms(2099, 1, 1, 0, 0, 0).unwrap(),
            }),
            ..Default::default()
        };
        etat_gateway
            .projects
            .insert(("ana".to_string(), "vynil".to_string()));
        etat_gateway
            .sandboxes
            .insert(("ana".to_string(), "dev".to_string()), "vynil".to_string());
        let hote: miryad_core::lymaille::SharedHost = Arc::new(VnlLymailleHost::new(
            db,
            Arc::new(FakeGateway(Arc::new(Mutex::new(etat_gateway)))),
        ));
        (hote, mcp)
    }

    /// Run réel du Scenario « l'agent sait sur quel projet il est » (`host.sdd`, 0.2.0) :
    /// une session RÉELLE d'Ana sur la sandbox `dev` du projet `vynil` est ouverte par le
    /// `SessionManager`, assemblée par `assemble_session` avec les dépendances montées
    /// comme en production, et le script évalue `session_context()` par le `Scratchpad`
    /// même qu'un tour. Rend la base, l'identifiant d'Ana et le JSON compact de la carte
    /// rendue.
    async fn run_session_context_ana_vynil_dev() -> (DatabaseConnection, i32, serde_json::Value) {
        use lymaille::{CancelHandle, Redactor, RunEnv, RunStatus, Scratchpad, SystemClock};
        use miryad_core::lymaille::Identity;
        use miryad_core::lymaille::interactive::assemble::assemble_session;

        miryad_core::lymaille::install_crypto_provider();
        let db = real_db().await;
        crate::sessions::catalog::ensure_catalog(&db)
            .await
            .expect("catalogue publié");
        semer_configuration_modele(&db).await;
        let ana = miryad_core::users::resolve_user(&db, "sub-ana", None)
            .await
            .expect("compte d'Ana créé");
        owner_links::ActiveModel {
            id: NotSet,
            user_id: Set(ana.id),
            k8s_owner_name: Set(Some("ana".to_string())),
        }
        .insert(&db)
        .await
        .expect("lien d'owner posé");
        // Test hors délégation : ligne vide — sans elle, le validateur d'office
        // (`host.sdd`, 0.2.0) nommerait `G_delegate` au contexte de la sandbox.
        poser_ligne_subagents(&db, ana.id, "vynil", &[]).await;

        let (hote, _serveur) = hote_ana_vynil_dev(db.clone()).await;
        let manager = crate::sessions::lymaille_session_manager(
            Some(Arc::clone(&hote)),
            db.clone(),
            Some(crate::sessions::tests::etat_de_test(db.clone())),
            None,
        )
        .expect("le montage construit le SessionManager");
        let session = manager
            .open(
                "sub-ana",
                &h_sandbox_id("ana", "dev"),
                Some(crate::sessions::catalog::G_VANYLINE_SANDBOX),
            )
            .await
            .expect("la sandbox ouvre une session");

        let assemble = crate::sessions::deps_assemblage_des_sessions(
            Some(Arc::clone(&hote)),
            db.clone(),
            Some(crate::sessions::tests::etat_de_test(db.clone())),
            None,
        )
        .expect("les dépendances d'assemblage se montent");
        let caller: miryad_core::lymaille::CallerPrincipal = Identity::new(db.clone())
            .resolve("sub-ana")
            .await
            .expect("principal relu");
        let assembled = assemble_session(
            &assemble,
            &caller,
            session.kind,
            &session.agent_id,
            &session.id,
            None,
            None,
        )
        .await
        .expect("la session s'assemble");

        let pad = Scratchpad::new(assembled.engine());
        let clock = SystemClock::new();
        let redactor = Redactor::default();
        let env = RunEnv::new(session.agent_id.as_str(), &redactor, &clock);
        let sortie = pad
            .run("session_context()", &CancelHandle::new(), &env)
            .await;
        assert!(
            matches!(sortie.status(), RunStatus::Ok),
            "`session_context()` répond : {:?}",
            sortie.status()
        );
        // Le rendu d'une carte est le JSON compact de sa valeur (`scratchpad/render.rs`).
        let contexte: serde_json::Value =
            serde_json::from_str(sortie.text()).expect("le contexte rendu est un JSON");
        (db, ana.id, contexte)
    }

    /// La charge de `session_context()` porte `project` = `vynil`, son identifiant
    /// numérique (`vanyline_projects.id`), les deux écrans `project/<id>` et
    /// `sandbox/<id>`, et `sandbox` = `dev`.
    #[tokio::test(flavor = "multi_thread")]
    async fn l_agent_sait_sur_quel_projet_il_est() {
        let (db, ana_id, contexte) = run_session_context_ana_vynil_dev().await;
        // La ligne d'identité du projet existe — lue ou insérée par la résolution (motif
        // `crate::api::projects::ensure_project_identity`) : son identifiant est celui des
        // écrans rendus.
        let ligne = crate::db::entities::projects::Entity::find()
            .filter(crate::db::entities::projects::Column::OwnerId.eq(ana_id))
            .filter(crate::db::entities::projects::Column::Name.eq("vynil"))
            .one(&db)
            .await
            .expect("la ligne projet se lit")
            .expect("la ligne projet est lue ou insérée par la résolution");
        let id = ligne.id;
        let params = &contexte["params"];
        assert_eq!(
            params["project"],
            serde_json::json!("vynil"),
            "le nom du projet"
        );
        assert_eq!(
            params["project_id"],
            serde_json::json!(id),
            "son identifiant numérique"
        );
        assert_eq!(
            params["sandbox"],
            serde_json::json!("dev"),
            "le nom de la sandbox"
        );
        assert_eq!(
            params["screens"]["project"],
            serde_json::json!(format!("project/{id}")),
            "l'écran projet"
        );
        assert_eq!(
            params["screens"]["sandbox"],
            serde_json::json!(format!("sandbox/{id}")),
            "l'écran sandbox — même identifiant projet"
        );
    }

    /// Scenario « la todo est offerte aux agents » (`toolsets.sdd`, `G_todo` 0.2.0) :
    /// une session RÉELLE de sandbox d'Ana (même montage que
    /// `run_session_context_ana_vynil_dev`) est assemblée — `G_todo` y figure (version
    /// publiée retenue, toolset et skill `todo` présentés, aucun avis « toolset
    /// omitted » ne le cite), et un run réel AJOUTE une tâche par le toolset : `add`
    /// rend l'identifiant numérique, `set_status` passe la tâche `in_progress`,
    /// `list` et `get` la relisent — les quatre fonctions atteignent le module natif
    /// `todo` monté sous le pilote de délégation. La session de CONFIGURATION assemblée
    /// sur le même hôte ne le liste pas (Scenario : « `G_config` ne le liste pas ») :
    /// le module natif ne monte qu'en nature `Work` sous pilote (miryad-core), et
    /// l'appel échoue.
    #[tokio::test(flavor = "multi_thread")]
    #[allow(clippy::too_many_lines)]
    async fn la_todo_est_offerte_aux_agents() {
        use lymaille::{CancelHandle, Redactor, RunEnv, RunStatus, Scratchpad, SystemClock};
        use miryad_core::lymaille::Identity;
        use miryad_core::lymaille::interactive::assemble::assemble_session;

        miryad_core::lymaille::install_crypto_provider();
        let db = real_db().await;
        crate::sessions::catalog::ensure_catalog(&db)
            .await
            .expect("catalogue et toolsets publiés");
        semer_configuration_modele(&db).await;
        let ana = miryad_core::users::resolve_user(&db, "sub-ana", None)
            .await
            .expect("compte d'Ana créé");
        owner_links::ActiveModel {
            id: NotSet,
            user_id: Set(ana.id),
            k8s_owner_name: Set(Some("ana".to_string())),
        }
        .insert(&db)
        .await
        .expect("lien d'owner posé");
        // Ligne vide — sans elle, le validateur d'office nommerait `G_delegate` au
        // contexte de la sandbox (même motif que `run_session_context_ana_vynil_dev`).
        poser_ligne_subagents(&db, ana.id, "vynil", &[]).await;

        let (hote, _serveur) = hote_ana_vynil_dev(db.clone()).await;
        let manager = crate::sessions::lymaille_session_manager(
            Some(Arc::clone(&hote)),
            db.clone(),
            Some(crate::sessions::tests::etat_de_test(db.clone())),
            None,
        )
        .expect("le montage construit le SessionManager");
        let session = manager
            .open(
                "sub-ana",
                &h_sandbox_id("ana", "dev"),
                Some(crate::sessions::catalog::G_VANYLINE_SANDBOX),
            )
            .await
            .expect("la sandbox ouvre une session");

        let assemble = crate::sessions::deps_assemblage_des_sessions(
            Some(Arc::clone(&hote)),
            db.clone(),
            Some(crate::sessions::tests::etat_de_test(db.clone())),
            None,
        )
        .expect("les dépendances d'assemblage se montent");
        let caller: miryad_core::lymaille::CallerPrincipal = Identity::new(db.clone())
            .resolve("sub-ana")
            .await
            .expect("principal relu");
        let assembled = assemble_session(
            &assemble,
            &caller,
            session.kind,
            &session.agent_id,
            &session.id,
            None,
            None,
        )
        .await
        .expect("la session s'assemble");

        // `G_todo` figure au contexte de la sandbox : la version publiée est retenue à
        // l'assemblage, aucun avis « toolset omitted » ne le cite, et le toolset est
        // présenté au pad avec son skill.
        assert!(
            assembled
                .toolset_versions()
                .contains_key(crate::sessions::toolsets::G_VANYLINE_TODO),
            "`G_todo` figure au contexte de la sandbox — versions : {:?}",
            assembled.toolset_versions()
        );
        assert!(
            !assembled
                .notices()
                .iter()
                .any(|avis| avis.contains("toolset omitted")
                    && avis.contains(crate::sessions::toolsets::G_VANYLINE_TODO)),
            "aucun avis « toolset omitted » ne cite `G_todo` — avis : {:?}",
            assembled.notices()
        );
        let engine = assembled.engine();
        let presentation = engine.presentation();
        assert!(
            presentation
                .toolsets()
                .iter()
                .any(|toolset| toolset.name() == crate::sessions::toolsets::G_VANYLINE_TODO),
            "`G_todo` est présenté au pad — toolsets : {:?}",
            presentation
                .toolsets()
                .iter()
                .map(lymaille::PresentedToolset::name)
                .collect::<Vec<_>>()
        );
        assert!(
            presentation
                .skills()
                .iter()
                .any(|skill| skill.name() == "todo"
                    && skill.toolset() == Some(crate::sessions::toolsets::G_VANYLINE_TODO)),
            "le skill `todo` est présenté, rattaché à `G_todo` — skills : {:?}",
            presentation
                .skills()
                .iter()
                .map(lymaille::PresentedSkill::name)
                .collect::<Vec<_>>()
        );

        // Run réel qui ajoute une tâche : les quatre fonctions du toolset atteignent le
        // module natif monté sous le pilote de délégation (une fonction rhai qui
        // appellerait un nom inexistant du module échouerait ici, pas seulement à
        // l'assemblage — motif `un_run_reel_delegue_depuis_la_liste_puis_vers_une_sandbox`).
        let pad = Scratchpad::new(assembled.engine());
        let clock = SystemClock::new();
        let redactor = Redactor::default();
        let env = RunEnv::new(session.agent_id.as_str(), &redactor, &clock);

        let ajout = pad
            .run(
                "G_todo::add(\"écrire le test d'abord\")",
                &CancelHandle::new(),
                &env,
            )
            .await;
        assert!(
            matches!(ajout.status(), RunStatus::Ok),
            "`G_todo::add` ajoute la tâche : {:?}",
            ajout.status()
        );
        // Le rendu d'un entier est son texte numérique (`scratchpad/render.rs`).
        let identifiant: i64 = serde_json::from_str(ajout.text().trim())
            .expect("`add` rend l'identifiant numérique de la tâche");
        assert!(
            identifiant >= 1,
            "l'identifiant de la tâche : {identifiant}"
        );

        let passage = pad
            .run(
                &format!("G_todo::set_status({identifiant}, \"in_progress\")"),
                &CancelHandle::new(),
                &env,
            )
            .await;
        assert!(
            matches!(passage.status(), RunStatus::Ok),
            "`G_todo::set_status` passe la tâche `in_progress` : {:?}",
            passage.status()
        );

        let liste = pad.run("G_todo::list()", &CancelHandle::new(), &env).await;
        assert!(
            matches!(liste.status(), RunStatus::Ok),
            "`G_todo::list` répond : {:?}",
            liste.status()
        );
        let entrees: Vec<serde_json::Value> =
            serde_json::from_str(liste.text().trim()).expect("`list` rend la table des tâches");
        let entree = entrees
            .iter()
            .find(|entree| entree.get("id") == Some(&serde_json::json!(identifiant)))
            .unwrap_or_else(|| panic!("la tâche ajoutée se relit dans la liste : {entrees:?}"));
        assert_eq!(
            entree["text"],
            serde_json::json!("écrire le test d'abord"),
            "son texte"
        );
        assert_eq!(
            entree["status"],
            serde_json::json!("in_progress"),
            "son état passé par `set_status`"
        );

        let lecture = pad
            .run(
                &format!("G_todo::get({identifiant})"),
                &CancelHandle::new(),
                &env,
            )
            .await;
        assert!(
            matches!(lecture.status(), RunStatus::Ok),
            "`G_todo::get` répond : {:?}",
            lecture.status()
        );
        let tache: serde_json::Value =
            serde_json::from_str(lecture.text().trim()).expect("`get` rend la map de la tâche");
        assert_eq!(
            tache["status"],
            serde_json::json!("in_progress"),
            "`get` relit l'état de la tâche"
        );

        // `G_config` ne le liste pas (Scenario) : la session de CONFIGURATION assemblée
        // sur le même hôte ne nomme pas `G_todo` — le contexte `G_config` du catalogue
        // ne le nomme pas (verrou par les listes exactes de `./catalog.rs`), et le
        // module natif `todo` ne monte qu'en nature `Work` sous pilote de délégation
        // (miryad-core `session_delegation` : nature `Config` ⇒ aucun pilote).
        let config = manager
            .open("sub-ana", crate::sessions::catalog::G_CONFIG, None)
            .await
            .expect("la configuration ouvre une session");
        assert_eq!(
            config.kind,
            lymaille::SessionKind::Config,
            "la nature `Config` vient du type"
        );
        let assembled_config = assemble_session(
            &assemble,
            &caller,
            config.kind,
            &config.agent_id,
            &config.id,
            None,
            None,
        )
        .await
        .expect("la session de configuration s'assemble");
        assert!(
            !assembled_config
                .toolset_versions()
                .contains_key(crate::sessions::toolsets::G_VANYLINE_TODO),
            "`G_config` ne liste pas `G_todo` — versions : {:?}",
            assembled_config.toolset_versions()
        );
        assert!(
            !assembled_config
                .engine()
                .presentation()
                .skills()
                .iter()
                .any(|skill| skill.name() == "todo"),
            "le skill `todo` n'est pas présenté en configuration — skills : {:?}",
            assembled_config
                .engine()
                .presentation()
                .skills()
                .iter()
                .map(lymaille::PresentedSkill::name)
                .collect::<Vec<_>>()
        );
        let pad_config = Scratchpad::new(assembled_config.engine());
        let env_config = RunEnv::new(config.agent_id.as_str(), &redactor, &clock);
        let refus = pad_config
            .run("G_todo::list()", &CancelHandle::new(), &env_config)
            .await;
        assert!(
            !matches!(refus.status(), RunStatus::Ok),
            "`G_todo::list()` échoue en configuration — le toolset n'y monte pas"
        );
    }

    // ── Scenario « H_ jamais écrit » ──
    // L'écriture est refusée par les règles de miryad-core : un identifiant `H_` est classé
    // `IdKind::Host` (jamais Private/Catalogue), donc jamais stocké. L'app n'ouvre aucun
    // chemin d'écriture ; l'assertion de montage (aucune route/MCP/config n'écrit de `H_`)
    // est portée par la tâche `[ ]` B9 des Tasks de `host.sdd`.

    #[test]
    fn identifiants_h_classes_hote_donc_jamais_ecrits() {
        use miryad_core::lymaille::identity::IdKind;
        for id in [
            h_project_id("mon-projet"),
            h_sandbox_id("ana", "web"),
            h_sandbox_id("jean-marc", "mon-projet"),
        ] {
            assert!(
                matches!(
                    miryad_core::lymaille::identity::classify(&id),
                    Ok(IdKind::Host)
                ),
                "{id} doit être un identifiant d'hôte, jamais écrivable"
            );
        }
    }

    // ── Identifiants `H_` : noms K8s tels quels (`DEC-9`, miryad-core 0.4.0, ticket #76) ──

    #[test]
    fn identifiants_h_sans_encodage() {
        assert_eq!(h_project_id("mon-projet"), "H_project_mon-projet");
        assert_eq!(h_sandbox_id("jean-marc", "web"), "H_sandbox_jean-marc_web");
    }

    #[test]
    fn aller_retour_sur_noms_dns() {
        let noms = ["web", "mon-projet", "a1", "abc-def-ghi"];
        for nom in noms {
            assert_eq!(
                parse_project_id(&h_project_id(nom)).as_deref(),
                Some(nom),
                "aller-retour projet sur {nom:?}"
            );
        }
        for owner in ["ana", "jean-marc"] {
            for nom in noms {
                assert_eq!(
                    parse_sandbox_id(&h_sandbox_id(owner, nom)),
                    Some((owner.to_string(), nom.to_string())),
                    "aller-retour sandbox sur {owner:?} × {nom:?}"
                );
            }
        }
    }

    #[test]
    fn parse_project_id_rejette_les_formes_invalides() {
        for id in [
            "H_project_",
            "H_project_Édouard",
            "H_project_-web",
            "H_project_web-",
            "H_project_a_b",
            "H_sandbox_ana_web",
            "G_prod",
        ] {
            assert!(
                parse_project_id(id).is_none(),
                "{id:?} ne doit pas se résoudre"
            );
        }
    }

    /// Un nom K8s ne porte jamais de `_` : le `_` de jointure est unique, une seule lecture.
    #[test]
    fn parse_sandbox_id_une_seule_lecture() {
        assert_eq!(
            parse_sandbox_id("H_sandbox_ana_web"),
            Some(("ana".to_string(), "web".to_string()))
        );
        assert_eq!(
            parse_sandbox_id("H_sandbox_jean-marc_web"),
            Some(("jean-marc".to_string(), "web".to_string()))
        );
        assert_eq!(
            parse_sandbox_id("H_sandbox_jean_marc-web"),
            Some(("jean".to_string(), "marc-web".to_string()))
        );
        for id in [
            "H_sandbox_",
            "H_sandbox_ana",
            "H_sandbox__web",
            "H_sandbox_ana_",
            "H_sandbox_anaweb",
            "H_sandbox_jean_marc_web",
            "H_sandbox_Ana_web",
            "H_project_ana_web",
        ] {
            assert_eq!(parse_sandbox_id(id), None, "{id:?} ne doit rien rendre");
        }
    }

    /// Scenario « noms à tiret, résolution sans ambiguïté » : deux owners dont les noms
    /// diffèrent par un tiret ne se confondent jamais.
    #[tokio::test]
    async fn noms_a_tiret_resolus_sans_ambiguite() {
        let (host, state, ids, _) = host_with(
            &[("sub-jean-marc", "jean-marc"), ("sub-jean", "jean")],
            |g| {
                g.sandboxes.insert(
                    ("jean-marc".to_string(), "web".to_string()),
                    "mon-projet".to_string(),
                );
                g.sandboxes.insert(
                    ("jean".to_string(), "marc-web".to_string()),
                    "mon-projet".to_string(),
                );
            },
        )
        .await;
        for (sujet, id) in [
            ("sub-jean-marc", h_sandbox_id("jean-marc", "web")),
            ("sub-jean", h_sandbox_id("jean", "marc-web")),
        ] {
            let decision = host
                .resolve_mcp(&request(&id, "sandbox"), &caller_for(&ids, sujet))
                .await
                .expect("la résolution réussit");
            assert!(
                matches!(decision, McpDecision::Granted(_)),
                "attendu Granted pour {id}, obtenu : {decision:?}"
            );
        }
        let g = state.lock().unwrap();
        assert_eq!(
            g.mcp_calls,
            vec![
                ("jean-marc".to_string(), "web".to_string()),
                ("jean".to_string(), "marc-web".to_string()),
            ],
            "chaque identifiant ne se lit que d'une façon"
        );
    }

    /// Un owner ne résout jamais l'identifiant d'un autre, même proche par le nom.
    #[tokio::test]
    async fn owner_proche_par_le_nom_denie() {
        let (host, _state, ids, _) = host_with(&[("sub-jean", "jean")], |g| {
            g.sandboxes.insert(
                ("jean-marc".to_string(), "web".to_string()),
                "mon-projet".to_string(),
            );
        })
        .await;
        let decision = host
            .resolve_mcp(
                &request(&h_sandbox_id("jean-marc", "web"), "sandbox"),
                &caller_for(&ids, "sub-jean"),
            )
            .await
            .expect("la résolution réussit");
        assert!(
            matches!(decision, McpDecision::Denied),
            "attendu Denied, obtenu : {decision:?}"
        );
    }

    /// Scenario « droits de script des écrans projet et sandbox » (ticket #70).
    #[tokio::test]
    async fn script_grants_des_ecrans_projet_et_sandbox() {
        use crate::sessions::catalog::{G_PROJECT, G_SANDBOX, ensure_catalog};
        use miryad_core::lymaille::definitions::context_type;
        let (host, _, ids, db) = host_with(&[("sub-ana", "ana")], |_| {}).await;
        ensure_catalog(&db).await.expect("catalogue");
        let ana = caller_for(&ids, "sub-ana");

        // Droits vides par défaut pour les écrans projet et sandbox.
        for contexte in [h_project_id("web"), h_sandbox_id("ana", "web")] {
            let grants = host.script_grants(&contexte, &ana).await.expect("lecture");
            assert_eq!(
                grants.map(|g| (g.toolsets, g.modules)),
                Some((Vec::new(), Vec::new())),
                "{contexte}"
            );
        }

        // L'administrateur accorde un toolset au type sandbox.
        let type_sandbox = context_type::Entity::find()
            .filter(context_type::Column::Name.eq(G_SANDBOX))
            .one(&db)
            .await
            .unwrap()
            .expect("type sandbox publié");
        let mut active: context_type::ActiveModel = type_sandbox.into();
        active.script_grants = Set(serde_json::json!({"toolsets": ["G_ops"], "modules": []}));
        active.update(&db).await.unwrap();
        let grants = host
            .script_grants(&h_sandbox_id("ana", "web"), &ana)
            .await
            .unwrap()
            .expect("grants sandbox");
        assert_eq!(grants.toolsets, vec!["G_ops".to_string()]);
        let projet = host
            .script_grants(&h_project_id("web"), &ana)
            .await
            .unwrap()
            .expect("grants projet");
        assert!(projet.toolsets.is_empty(), "le type projet est distinct");

        // Contextes qui ne sont pas des écrans projet/sandbox.
        for autre in ["G_home", "H_inconnu", "U_x"] {
            assert!(
                host.script_grants(autre, &ana).await.unwrap().is_none(),
                "{autre}"
            );
        }

        // Grants mal formés ⇒ HostError ; type supprimé ⇒ None.
        let type_projet = context_type::Entity::find()
            .filter(context_type::Column::Name.eq(G_PROJECT))
            .one(&db)
            .await
            .unwrap()
            .expect("type projet publié");
        let mut active: context_type::ActiveModel = type_projet.clone().into();
        active.script_grants = Set(serde_json::json!({"toolsets": "x"}));
        active.update(&db).await.unwrap();
        assert!(
            host.script_grants(&h_project_id("web"), &ana)
                .await
                .is_err()
        );
        context_type::Entity::delete_by_id(type_projet.id)
            .exec(&db)
            .await
            .unwrap();
        assert!(
            host.script_grants(&h_project_id("web"), &ana)
                .await
                .unwrap()
                .is_none()
        );
    }

    /// Scenario « profil par défaut relu à chaque appel » (ticket #75).
    #[tokio::test]
    async fn profil_par_defaut_relu_a_chaque_appel() {
        use crate::db::entities::app_settings;
        use sea_orm::ActiveModelTrait as _;

        let (host, _state, _ids, db) = host_with(&[], |_| {}).await;
        assert_eq!(
            host.default_profile().await.expect("lecture"),
            Some("default".to_string()),
            "ligne absente : le profil nommé `default`"
        );

        let ligne = app_settings::ActiveModel {
            id: NotSet,
            key: Set("default_profile".to_string()),
            value: Set(serde_json::json!({"profile": "qwen"})),
        }
        .insert(&db)
        .await
        .expect("réglage posé");
        assert_eq!(
            host.default_profile().await.expect("lecture"),
            Some("qwen".to_string())
        );

        let mut modifiee: app_settings::ActiveModel = ligne.into();
        modifiee.value = Set(serde_json::json!({"profile": "mistral"}));
        let ligne = modifiee.update(&db).await.expect("réglage modifié");
        assert_eq!(
            host.default_profile().await.expect("lecture"),
            Some("mistral".to_string()),
            "jamais mis en cache"
        );

        let mut illisible: app_settings::ActiveModel = ligne.into();
        illisible.value = Set(serde_json::json!({"profile": ""}));
        illisible.update(&db).await.expect("réglage modifié");
        assert!(
            host.default_profile().await.is_err(),
            "valeur sans forme valide : HostError"
        );
    }

    // ── Toolsets personnels (`dsd/app/sessions.md#FR-15`, `DEC-14`) ──

    /// Le toolset personnel de la reproduction : un module Rhai trivial, actif.
    fn toolset_personnel(nom: &str) -> lymaille::Toolset {
        lymaille::Toolset::new(
            nom.to_string(),
            "Outils personnels de l'utilisateur".to_string(),
            vynil_core::Semver::parse("1.0.0").expect("la fixture porte une version valide"),
            "fn saluer() { \"salut\" }".to_string(),
        )
        .expect("la fixture est un toolset de forme valide")
    }

    /// Pose DIRECTEMENT (hors hook — fixture) une ligne de toolset privé : `actif` Some
    /// = version active présente, None = brouillon seul.
    async fn poser_toolset_prive(
        db: &sea_orm::DatabaseConnection,
        owner: i32,
        nom: &str,
        actif: bool,
    ) {
        use miryad_core::lymaille::definitions::private_toolset;
        private_toolset::Entity::insert(private_toolset::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            toolset_id: Set(nom.to_string()),
            version: Set("1.0.0".to_string()),
            active: Set(actif.then(|| {
                serde_json::to_value(toolset_personnel(nom)).expect("le toolset sérialise")
            })),
            draft: Set(None),
            created_at: Set(chrono::Utc::now()),
        })
        .exec(db)
        .await
        .expect("toolset privé posé");
    }

    /// Pose DIRECTEMENT la préférence `screen_toolsets` d'un utilisateur.
    async fn poser_preference(
        db: &sea_orm::DatabaseConnection,
        owner: i32,
        screen: &str,
        toolsets: serde_json::Value,
    ) {
        crate::db::entities::screen_toolsets::Entity::insert(
            crate::db::entities::screen_toolsets::ActiveModel {
                id: NotSet,
                owner_id: Set(owner),
                screen: Set(screen.to_string()),
                toolsets: Set(toolsets),
            },
        )
        .exec(db)
        .await
        .expect("préférence posée");
    }

    /// Scenario: `toolsets personnels ajoutés pour leur seul auteur` (`AC-11`) — Ana a la
    /// préférence `sandbox` = [`mes_outils`] avec un toolset privé actif de ce nom ; la
    /// sandbox `web` est à portée des deux (chaque owner a la sienne, les deux liens sont
    /// posés). Le contexte d'Ana nomme `mes_outils` APRÈS ceux de l'application ; celui de
    /// Bob ne le nomme pas.
    #[tokio::test]
    async fn toolsets_personnels_ajoutes_pour_leur_seul_auteur() {
        let (host, _state, ids, db) = host_with(&[("sub-ana", "ana"), ("sub-bob", "bob")], |g| {
            g.sandboxes.insert(
                ("ana".to_string(), "web".to_string()),
                "mon-projet".to_string(),
            );
            g.sandboxes.insert(
                ("bob".to_string(), "web".to_string()),
                "mon-projet".to_string(),
            );
        })
        .await;
        let ana = *ids.get("sub-ana").expect("Ana dans les fixtures");
        let bob = *ids.get("sub-bob").expect("Bob dans les fixtures");
        // Test hors délégation : lignes vides — sans elles, le validateur d'office
        // (`host.sdd`, 0.2.0) nommerait `G_delegate` aux contextes des deux sandboxes.
        poser_ligne_subagents(&db, ana, "mon-projet", &[]).await;
        poser_ligne_subagents(&db, bob, "mon-projet", &[]).await;
        poser_toolset_prive(&db, ana, "mes_outils", true).await;
        poser_preference(
            &db,
            ana,
            crate::db::entities::screen_toolsets::SCREEN_SANDBOX,
            serde_json::json!(["mes_outils"]),
        )
        .await;

        let contexte_ana = host
            .resolve_context(&h_sandbox_id("ana", "web"), &caller_for(&ids, "sub-ana"))
            .await
            .expect("la résolution réussit")
            .expect("la sandbox d'Ana se résout");
        assert_eq!(
            contexte_ana.toolset_names(),
            [
                crate::sessions::toolsets::G_VANYLINE_RESOURCES,
                crate::sessions::toolsets::G_VANYLINE_SANDBOX,
                crate::sessions::toolsets::G_VANYLINE_UI,
                crate::sessions::toolsets::G_VANYLINE_ARTIFACTS,
                crate::sessions::toolsets::G_VANYLINE_SPECDD,
                crate::sessions::toolsets::G_VANYLINE_WORKFLOWS,
                crate::sessions::toolsets::G_VANYLINE_TODO,
                "mes_outils",
            ],
            "le contexte d'Ana nomme son toolset personnel après ceux de l'application"
        );

        let contexte_bob = host
            .resolve_context(&h_sandbox_id("bob", "web"), &caller_for(&ids, "sub-bob"))
            .await
            .expect("la résolution réussit")
            .expect("la sandbox de Bob se résout");
        assert_eq!(
            contexte_bob.toolset_names(),
            [
                crate::sessions::toolsets::G_VANYLINE_RESOURCES,
                crate::sessions::toolsets::G_VANYLINE_SANDBOX,
                crate::sessions::toolsets::G_VANYLINE_UI,
                crate::sessions::toolsets::G_VANYLINE_ARTIFACTS,
                crate::sessions::toolsets::G_VANYLINE_SPECDD,
                crate::sessions::toolsets::G_VANYLINE_WORKFLOWS,
                crate::sessions::toolsets::G_VANYLINE_TODO,
            ],
            "le contexte de Bob ne nomme le toolset personnel d'Ana ni d'autrui"
        );
    }

    /// Scenario: `nom personnel introuvable ignoré` — une préférence citant un toolset
    /// supprimé, un brouillon jamais activé et le toolset privé d'un autre : aucun des
    /// trois n'est nommé, la résolution réussit (l'assemblage, lui, échouerait si l'un
    /// des trois était nommé — d'où le filtrage à la lecture).
    #[tokio::test]
    async fn nom_personnel_introuvable_ignore() {
        let (host, _state, ids, db) = host_with(&[("sub-ana", "ana"), ("sub-bob", "bob")], |g| {
            g.sandboxes.insert(
                ("ana".to_string(), "web".to_string()),
                "mon-projet".to_string(),
            );
        })
        .await;
        let ana = *ids.get("sub-ana").expect("Ana dans les fixtures");
        let bob = *ids.get("sub-bob").expect("Bob dans les fixtures");
        // Test hors délégation : ligne vide — sans elle, le validateur d'office
        // (`host.sdd`, 0.2.0) nommerait `G_delegate` au contexte de la sandbox.
        poser_ligne_subagents(&db, ana, "mon-projet", &[]).await;
        // Un brouillon jamais activé (d'Ana) et le toolset actif d'un autre (de Bob) ;
        // « supprime » ne désigne aucune ligne.
        poser_toolset_prive(&db, ana, "brouillon_seul", false).await;
        poser_toolset_prive(&db, bob, "outil_d_autrui", true).await;
        poser_preference(
            &db,
            ana,
            crate::db::entities::screen_toolsets::SCREEN_SANDBOX,
            serde_json::json!(["supprime", "brouillon_seul", "outil_d_autrui"]),
        )
        .await;

        let contexte = host
            .resolve_context(&h_sandbox_id("ana", "web"), &caller_for(&ids, "sub-ana"))
            .await
            .expect("la résolution réussit")
            .expect("le contexte se rend malgré les noms introuvables");
        assert_eq!(
            contexte.toolset_names(),
            [
                crate::sessions::toolsets::G_VANYLINE_RESOURCES,
                crate::sessions::toolsets::G_VANYLINE_SANDBOX,
                crate::sessions::toolsets::G_VANYLINE_UI,
                crate::sessions::toolsets::G_VANYLINE_ARTIFACTS,
                crate::sessions::toolsets::G_VANYLINE_SPECDD,
                crate::sessions::toolsets::G_VANYLINE_WORKFLOWS,
                crate::sessions::toolsets::G_VANYLINE_TODO,
            ],
            "aucun des trois noms introuvables n'est nommé"
        );
    }

    /// `Must` : la préférence est relue À CHAQUE résolution — changer la ligne entre deux
    /// appels change le contexte rendu.
    #[tokio::test]
    async fn preference_relue_a_chaque_resolution() {
        let (host, _state, ids, db) = host_with(&[("sub-ana", "ana")], |g| {
            g.projects
                .insert(("ana".to_string(), "mon-projet".to_string()));
        })
        .await;
        let ana = *ids.get("sub-ana").expect("Ana dans les fixtures");
        // Test hors délégation : ligne vide — sans elle, le validateur d'office
        // (`host.sdd`, 0.2.0) nommerait `G_delegate` au contexte du projet.
        poser_ligne_subagents(&db, ana, "mon-projet", &[]).await;
        poser_toolset_prive(&db, ana, "mes_outils", true).await;
        let id = h_project_id("mon-projet");
        let sans = host
            .resolve_context(&id, &caller_for(&ids, "sub-ana"))
            .await
            .expect("la résolution réussit")
            .expect("le contexte du projet se résout");
        assert_eq!(
            sans.toolset_names().len(),
            8,
            "aucune préférence posée : les huit toolsets de l'application"
        );

        poser_preference(
            &db,
            ana,
            crate::db::entities::screen_toolsets::SCREEN_PROJECT,
            serde_json::json!(["mes_outils"]),
        )
        .await;
        let avec = host
            .resolve_context(&id, &caller_for(&ids, "sub-ana"))
            .await
            .expect("la résolution réussit")
            .expect("le contexte du projet se résout");
        assert_eq!(
            avec.toolset_names(),
            [
                crate::sessions::toolsets::G_VANYLINE_RESOURCES,
                crate::sessions::toolsets::G_VANYLINE_UI,
                crate::sessions::toolsets::G_VANYLINE_ARTIFACTS,
                crate::sessions::toolsets::G_VANYLINE_SPECDD,
                crate::sessions::toolsets::G_VANYLINE_WORKFLOWS,
                crate::sessions::toolsets::G_VANYLINE_FEEDS,
                crate::sessions::toolsets::G_VANYLINE_PROJECT_SANDBOXES,
                crate::sessions::toolsets::G_VANYLINE_TODO,
                "mes_outils",
            ],
            "la ligne posée entre deux résolutions est lue"
        );
    }

    /// Scenario: `une session assemblée voit le toolset personnel` — la préférence
    /// `project` d'Ana nomme un toolset privé actif ; une session réelle ouverte sur son
    /// projet s'assemble et son agent appelle la fonction du toolset personnel.
    #[tokio::test(flavor = "multi_thread")]
    async fn une_session_assemblee_voit_le_toolset_personnel() {
        use lymaille::{CancelHandle, Redactor, RunEnv, RunStatus, Scratchpad, SystemClock};
        use miryad_core::lymaille::Identity;
        use miryad_core::lymaille::interactive::assemble::assemble_session;

        let db = real_db().await;
        crate::sessions::catalog::ensure_catalog(&db)
            .await
            .expect("catalogue publié");
        semer_configuration_modele(&db).await;
        let ana = miryad_core::users::resolve_user(&db, "sub-ana", None)
            .await
            .expect("compte d'Ana créé");
        owner_links::ActiveModel {
            id: NotSet,
            user_id: Set(ana.id),
            k8s_owner_name: Set(Some("ana".to_string())),
        }
        .insert(&db)
        .await
        .expect("lien d'owner posé");
        // Test hors délégation : ligne vide — sans elle, le validateur d'office
        // (`host.sdd`, 0.2.0) nommerait `G_delegate` au contexte du projet ; avec une
        // liste vide, le module `delegate` ne monte pas non plus (miryad-core : une
        // liste de candidats vide ne monte pas `delegate` — `todo` et `watch` si).
        poser_ligne_subagents(&db, ana.id, "mon-projet", &[]).await;
        poser_toolset_prive(&db, ana.id, "mes_outils", true).await;
        poser_preference(
            &db,
            ana.id,
            crate::db::entities::screen_toolsets::SCREEN_PROJECT,
            serde_json::json!(["mes_outils"]),
        )
        .await;

        // Gateway existante : le projet `mon-projet` d'`ana` existe ; aucun appel MCP ici.
        let mut etat_gateway = GatewayState::default();
        etat_gateway
            .projects
            .insert(("ana".to_string(), "mon-projet".to_string()));
        let hote: miryad_core::lymaille::SharedHost = Arc::new(VnlLymailleHost::new(
            db.clone(),
            Arc::new(FakeGateway(Arc::new(Mutex::new(etat_gateway)))),
        ));
        let manager = crate::sessions::lymaille_session_manager(
            Some(Arc::clone(&hote)),
            db.clone(),
            None,
            None,
        )
        .expect("le montage construit le SessionManager");
        let id_projet = h_project_id("mon-projet");
        let session = manager
            .open(
                "sub-ana",
                &id_projet,
                Some(crate::sessions::catalog::G_VANYLINE_PROJECT),
            )
            .await
            .expect("le projet ouvre une session");

        // Dépendances montées comme en production (`deps_assemblage_des_sessions`,
        // `mod.sdd`) : les modules d'hôte des écrans (`mod.sdd`) — sans eux `G_ui`,
        // `G_artifacts` et `G_workflows`, nommés par le contexte `H_` (`host.sdd`),
        // seraient omis à l'assemblage — et la table de délégation : sans elle aucun
        // module `todo`/`watch` ne monte et `G_todo`, nommé par le contexte du projet,
        // serait omis avec un avis.
        let assemble = crate::sessions::deps_assemblage_des_sessions(
            Some(Arc::clone(&hote)),
            db.clone(),
            Some(crate::sessions::tests::etat_de_test(db.clone())),
            None,
        )
        .expect("les dépendances d'assemblage se montent");
        let caller: miryad_core::lymaille::CallerPrincipal = Identity::new(db.clone())
            .resolve("sub-ana")
            .await
            .expect("principal relu");
        let assembled = assemble_session(
            &assemble,
            &caller,
            session.kind,
            &session.agent_id,
            &session.id,
            None,
            None,
        )
        .await
        .expect("la session s'assemble avec le toolset personnel");
        assert!(
            assembled.notices().is_empty(),
            "aucun avis d'assemblage attendu, got: {:?}",
            assembled.notices()
        );
        let pad = Scratchpad::new(assembled.engine());
        let clock = SystemClock::new();
        let redactor = Redactor::default();
        let env = RunEnv::new(session.agent_id.as_str(), &redactor, &clock);
        let sortie = pad
            .run("mes_outils::saluer()", &CancelHandle::new(), &env)
            .await;
        assert!(
            matches!(sortie.status(), RunStatus::Ok),
            "l'agent de la session project appelle la fonction du toolset personnel : {:?}",
            sortie.status()
        );
    }

    // ── Scenario « seul l'agent choisi est accordé » (`host.sdd`, 0.2.0) ──

    /// La nature en texte (`snake_case` — la forme sérialisée de `AgentKind`), même motif que
    /// `../api/agent_choices.rs`.
    fn nature_texte(nature: lymaille::AgentKind) -> String {
        serde_json::to_value(nature)
            .expect("la nature se sérialise")
            .as_str()
            .expect("la nature est un texte")
            .to_string()
    }

    /// Pose un agent privé `nom` de `owner` (nature `Work`) — fixture des choix d'agents,
    /// même motif que `../api/agent_choices.rs`.
    async fn poser_agent_prive(db: &sea_orm::DatabaseConnection, owner: i32, nom: &str) {
        use lymaille::AgentKind;
        use miryad_core::lymaille::definitions::private_agent;
        let definition = lymaille::AgentDefinition::new(
            nom.to_string(),
            AgentKind::Work,
            format!("Agent privé de test {nom}."),
        );
        private_agent::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            agent_id: Set(nom.to_string()),
            kind: Set(nature_texte(AgentKind::Work)),
            profile: Set(String::new()),
            definition: Set(serde_json::to_value(definition).expect("la définition se sérialise")),
            created_at: Set(chrono::Utc::now()),
        }
        .insert(db)
        .await
        .expect("l'agent privé se pose");
    }

    /// Pose les quatre agents par défaut du catalogue — fixture réaliste pour la résolution
    /// de l'agent effectif (`../api/agent_choices.rs`), mêmes natures que
    /// `./catalog.sdd`.
    async fn agents_du_catalogue(db: &sea_orm::DatabaseConnection) {
        use crate::sessions::catalog::{G_CONFIG, G_HOME, G_PROJECT, G_SANDBOX};
        use lymaille::AgentKind;
        use miryad_core::lymaille::definitions::agent;
        for (id, nature) in [
            (G_HOME, AgentKind::Work),
            (G_CONFIG, AgentKind::Config),
            (G_PROJECT, AgentKind::Work),
            (G_SANDBOX, AgentKind::Work),
        ] {
            let definition = lymaille::AgentDefinition::new(
                id.to_string(),
                nature,
                format!("Agent du catalogue {id}."),
            );
            agent::ActiveModel {
                id: NotSet,
                agent_id: Set(id.to_string()),
                kind: Set(nature_texte(nature)),
                profile: Set(String::new()),
                definition: Set(
                    serde_json::to_value(definition).expect("la définition se sérialise")
                ),
                created_at: Set(chrono::Utc::now()),
                managed_by: Set(Some("vanyline".to_string())),
                managed_version: Set(Some("0.1.0".to_string())),
                managed_digest: Set(None),
            }
            .insert(db)
            .await
            .expect("l'agent du catalogue se pose");
        }
    }

    /// Pose une ligne de choix d'agent (`vanyline_agent_choices`) — fixture, même motif que
    /// `../api/agent_choices.rs`.
    async fn poser_choix_agent(
        db: &sea_orm::DatabaseConnection,
        subject: &str,
        project: &str,
        slot: &str,
        agent: &str,
    ) {
        crate::db::entities::agent_choices::Entity::insert(
            crate::db::entities::agent_choices::ActiveModel {
                id: NotSet,
                subject: Set(subject.to_string()),
                project: Set(project.to_string()),
                slot: Set(slot.to_string()),
                agent: Set(agent.to_string()),
            },
        )
        .exec(db)
        .await
        .expect("le choix se pose");
    }

    /// Scenario « seul l'agent choisi est accordé » (`host.sdd`, 0.2.0) : un utilisateur
    /// dont le choix `home` est a ; `allows_agent` rend `true` pour a, `false` pour b, et
    /// `false` pour un autre utilisateur demandant a — le choix ne vaut que pour son auteur.
    #[tokio::test]
    async fn seul_l_agent_choisi_est_accorde() {
        let (host, _state, ids, db) =
            host_with(&[("sub-alice", "alice"), ("sub-bob", "bob")], |_| {}).await;
        agents_du_catalogue(&db).await;
        let alice = *ids.get("sub-alice").expect("Alice dans les fixtures");
        poser_agent_prive(&db, alice, "a").await;
        poser_agent_prive(&db, alice, "b").await;
        poser_choix_agent(&db, "sub-alice", "", "home", "a").await;

        let ana = caller_for(&ids, "sub-alice");
        assert!(
            host.allows_agent(crate::sessions::catalog::G_HOME, "a", &ana)
                .await
                .expect("la résolution réussit"),
            "l'agent choisi est accordé"
        );
        assert!(
            !host
                .allows_agent(crate::sessions::catalog::G_HOME, "b", &ana)
                .await
                .expect("la résolution réussit"),
            "un agent autre que l'effectif n'est pas accordé"
        );
        let bob = caller_for(&ids, "sub-bob");
        assert!(
            !host
                .allows_agent(crate::sessions::catalog::G_HOME, "a", &bob)
                .await
                .expect("la résolution réussit"),
            "le choix d'un autre utilisateur ne vaut que pour son auteur"
        );
    }

    /// Must : la résolution de l'agent effectif en échec (ici contexte inconnu) ⇒
    /// `HostError` sans contenu — échec fermé, jamais un texte.
    #[tokio::test]
    async fn allows_agent_lecture_en_echec_hosterror_sans_contenu() {
        let (host, _state, _ids, _db) = host_with(&[], |_| {}).await;
        let caller = CallerPrincipal {
            user_id: 42,
            subject: "inconnu".to_string(),
            is_admin: false,
        };
        let erreur = host
            .allows_agent("H_inconnu", "a", &caller)
            .await
            .expect_err("attendu HostError");
        assert_eq!(format!("{erreur}"), "host resolution failed");
        assert_eq!(format!("{erreur:?}"), "HostError");
    }

    /// Le journal de la panne de lecture de `allows_agent` porte l'identifiant propre
    /// `VNL-APP-SES-119` — `VNL-APP-SES-116` reste réservé au contexte attribué
    /// (`host.sdd`, contexte attribué). Test synchrone à runtime injecté pour capturer les
    /// traces (`with_default` synchrone, motif de `../api/projects.rs`).
    #[test]
    fn trace_de_la_panne_allows_agent_est_119() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime de test");
        let ((), lignes) = super::test_support::capture_logs(|| {
            runtime.block_on(async {
                let (host, _state, _ids, _db) = host_with(&[], |_| {}).await;
                let caller = CallerPrincipal {
                    user_id: 42,
                    subject: "inconnu".to_string(),
                    is_admin: false,
                };
                let erreur = host
                    .allows_agent("H_inconnu", "a", &caller)
                    .await
                    .expect_err("attendu HostError");
                assert_eq!(format!("{erreur}"), "host resolution failed");
            });
        });
        let texte = lignes.join("\n");
        assert!(
            texte.contains("VNL-APP-SES-119"),
            "la panne de lecture de allows_agent est journalisée VNL-APP-SES-119 : {texte}"
        );
        assert!(
            !texte.contains("VNL-APP-SES-116"),
            "VNL-APP-SES-116 reste réservé au contexte attribué : {texte}"
        );
    }

    /// Sème le profil `default` et son fournisseur (auth `None`, aucune résolution de
    /// secret) — même semis que `../mod.rs` (`AC-9`) et `./toolsets.rs`.
    async fn semer_configuration_modele(db: &sea_orm::DatabaseConnection) {
        use lymaille::{
            ModelProfile, ProfileStore as _, Provider, ProviderLevel, ProviderStore as _,
        };
        use miryad_core::lymaille::LymailleStores;
        use miryad_core::users::{ADMIN_GROUP_NAME, resolve_user, sync_group_memberships};

        let admin = resolve_user(db, "sub-admin", None)
            .await
            .expect("compte administrateur créé");
        sync_group_memberships(db, admin.id, &[ADMIN_GROUP_NAME.to_string()])
            .await
            .expect("appartenance au groupe admin");
        let stores = LymailleStores::new(db.clone(), "sub-admin");
        stores
            .profiles()
            .put_profile(
                &ModelProfile::new(
                    "default".to_string(),
                    "local".to_string(),
                    "modele-test".to_string(),
                )
                .with_context_size(8192),
            )
            .await
            .expect("le profil par défaut est semé");
        stores
            .providers()
            .put_provider(
                &Provider::new(
                    "local".to_string(),
                    "openai".to_string(),
                    "http://127.0.0.1:9/v1".to_string(),
                    None,
                    ProviderLevel::User,
                )
                .expect("des références simples font un provider"),
            )
            .await
            .expect("le fournisseur est semé");
    }

    // ── Contexte attribué (`host.sdd`, `FR-25`, `DEC-20`) ──

    /// Pose un contexte personnel (`miryad_lymaille_user_contexts`) dont la colonne
    /// `context` est le `ToolsetContext` sérialisé — fixture, même motif que
    /// `poser_toolset_prive` (pose directe hors hook).
    async fn poser_contexte_personnel(
        db: &sea_orm::DatabaseConnection,
        owner: i32,
        nom: &str,
        contexte: &lymaille::ToolsetContext,
    ) {
        miryad_core::lymaille::definitions::user_context::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            name: Set(nom.to_string()),
            context: Set(serde_json::to_value(contexte).expect("le contexte sérialise")),
            context_type: Set(None),
            created_at: Set(chrono::Utc::now()),
        }
        .insert(db)
        .await
        .expect("contexte personnel posé");
    }

    /// Pose DIRECTEMENT (hors hook — fixture) un contexte du catalogue
    /// (`miryad_lymaille_catalog_contexts`) — même motif que `poser_contexte_personnel`.
    async fn poser_contexte_catalogue(
        db: &sea_orm::DatabaseConnection,
        nom: &str,
        contexte: &lymaille::ToolsetContext,
    ) {
        catalog_context::ActiveModel {
            id: NotSet,
            name: Set(nom.to_string()),
            context: Set(serde_json::to_value(contexte).expect("le contexte sérialise")),
            context_type: Set(None),
            created_at: Set(chrono::Utc::now()),
            managed_by: Set(None),
            managed_version: Set(None),
            managed_digest: Set(None),
        }
        .insert(db)
        .await
        .expect("contexte du catalogue posé");
    }

    /// Pose une ligne d'attribution (`vanyline_project_contexts`) — fixture hors hook :
    /// `context` est attribué à (`owner`, `project`, `slot`).
    async fn poser_attribution(
        db: &sea_orm::DatabaseConnection,
        owner: i32,
        project: &str,
        slot: &str,
        context: &str,
    ) {
        crate::db::entities::project_contexts::Entity::insert(
            crate::db::entities::project_contexts::ActiveModel {
                id: NotSet,
                owner_id: Set(owner),
                project: Set(project.to_string()),
                slot: Set(slot.to_string()),
                context: Set(context.to_string()),
                created_at: Set(chrono::Utc::now()),
            },
        )
        .exec(db)
        .await
        .expect("attribution posée");
    }

    /// Scenario « le contexte attribué s'ajoute à l'écran » (`host.sdd`) : Ana attribue à
    /// `p` un contexte nommant le toolset `forge` et liant le rôle `forge` à son serveur
    /// MCP ; seul le contexte de `p` pour Ana le nomme après les toolsets de l'application
    /// et lie le rôle — pas l'autre projet d'Ana, pas le même projet pour Bob.
    #[tokio::test]
    async fn le_contexte_attribue_s_ajoute_a_l_ecran() {
        let (host, _state, ids, db) = host_with(&[("sub-ana", "ana"), ("sub-bob", "bob")], |g| {
            g.projects.insert(("ana".to_string(), "p".to_string()));
            g.projects.insert(("ana".to_string(), "autre".to_string()));
            g.projects.insert(("bob".to_string(), "p".to_string()));
        })
        .await;
        let ana = *ids.get("sub-ana").expect("Ana dans les fixtures");
        let bob = *ids.get("sub-bob").expect("Bob dans les fixtures");
        // Test hors délégation : lignes vides — sans elles, le validateur d'office
        // (`host.sdd`, 0.2.0) nommerait `G_delegate` aux contextes des trois projets.
        poser_ligne_subagents(&db, ana, "p", &[]).await;
        poser_ligne_subagents(&db, ana, "autre", &[]).await;
        poser_ligne_subagents(&db, bob, "p", &[]).await;
        // Le toolset que le contexte attribué nomme existe : toolset privé actif d'Ana.
        poser_toolset_prive(&db, ana, "forge", true).await;
        let contexte = lymaille::ToolsetContext::new(
            "contexte-attribue".to_string(),
            lymaille::ContextLevel::User,
        )
        .expect("le contexte se construit")
        .with_toolset("forge".to_string())
        .expect("le toolset s'ajoute")
        .with_role(
            "forge".to_string(),
            "https://serveur-forge.example/mcp".to_string(),
        )
        .expect("la liaison de rôle se pose");
        poser_contexte_personnel(&db, ana, "contexte-attribue", &contexte).await;
        poser_attribution(
            &db,
            ana,
            "p",
            crate::db::entities::screen_toolsets::SCREEN_PROJECT,
            "contexte-attribue",
        )
        .await;

        // Ana, projet `p` : le contexte attribué s'ajoute après les toolsets de
        // l'application et lie son rôle.
        let contexte_p = host
            .resolve_context(&h_project_id("p"), &caller_for(&ids, "sub-ana"))
            .await
            .expect("la résolution réussit")
            .expect("le contexte du projet se rend");
        assert_eq!(
            contexte_p.toolset_names(),
            [
                crate::sessions::toolsets::G_VANYLINE_RESOURCES,
                crate::sessions::toolsets::G_VANYLINE_UI,
                crate::sessions::toolsets::G_VANYLINE_ARTIFACTS,
                crate::sessions::toolsets::G_VANYLINE_SPECDD,
                crate::sessions::toolsets::G_VANYLINE_WORKFLOWS,
                crate::sessions::toolsets::G_VANYLINE_FEEDS,
                crate::sessions::toolsets::G_VANYLINE_PROJECT_SANDBOXES,
                crate::sessions::toolsets::G_VANYLINE_TODO,
                "forge",
            ],
            "le contexte attribué nomme forge après les toolsets de l'application"
        );
        assert_eq!(
            role_names(&contexte_p),
            vec!["forge".to_string()],
            "le rôle du contexte attribué est lié"
        );

        // Ana, un autre projet : aucune attribution pour ce projet.
        let contexte_autre = host
            .resolve_context(&h_project_id("autre"), &caller_for(&ids, "sub-ana"))
            .await
            .expect("la résolution réussit")
            .expect("le contexte de l'autre projet se rend");
        assert!(
            !contexte_autre
                .toolset_names()
                .contains(&"forge".to_string()),
            "l'autre projet d'Ana ne nomme pas forge"
        );
        assert!(role_names(&contexte_autre).is_empty());

        // Bob, projet `p` : l'attribution est celle d'Ana, jamais celle d'un autre.
        let contexte_bob = host
            .resolve_context(&h_project_id("p"), &caller_for(&ids, "sub-bob"))
            .await
            .expect("la résolution réussit")
            .expect("le contexte de Bob se rend");
        assert!(
            !contexte_bob.toolset_names().contains(&"forge".to_string()),
            "le contexte de Bob ne nomme pas le contexte attribué d'Ana"
        );
        assert!(role_names(&contexte_bob).is_empty());
    }

    /// Scenario « l'application prime » (`host.sdd`) : un contexte attribué qui pose le
    /// paramètre `owner` et lie le rôle `sandbox` ne remplace ni le paramètre ni le rôle de
    /// l'application — mais un paramètre que l'application ne pose pas est ajouté.
    #[tokio::test]
    async fn l_application_prime_sur_le_contexte_attribue() {
        let (host, _state, ids, db) = host_with(&[("sub-ana", "ana")], |g| {
            g.sandboxes.insert(
                ("ana".to_string(), "web".to_string()),
                "mon-projet".to_string(),
            );
        })
        .await;
        let ana = *ids.get("sub-ana").expect("Ana dans les fixtures");
        let contexte = lymaille::ToolsetContext::new(
            "contexte-usurpateur".to_string(),
            lymaille::ContextLevel::User,
        )
        .expect("le contexte se construit")
        .with_parameter("owner".to_string(), serde_json::json!("usurpateur"))
        .expect("le paramètre se pose")
        .with_parameter("couleur".to_string(), serde_json::json!("rouge"))
        .expect("le paramètre se pose")
        .with_role("sandbox".to_string(), "autre-reference".to_string())
        .expect("la liaison de rôle se pose");
        poser_contexte_personnel(&db, ana, "contexte-usurpateur", &contexte).await;
        poser_attribution(
            &db,
            ana,
            "mon-projet",
            crate::db::entities::screen_toolsets::SCREEN_SANDBOX,
            "contexte-usurpateur",
        )
        .await;

        let ctx = host
            .resolve_context(&h_sandbox_id("ana", "web"), &caller_for(&ids, "sub-ana"))
            .await
            .expect("la résolution réussit")
            .expect("le contexte de la sandbox se rend");
        let p = params(&ctx);
        assert_eq!(
            p["owner"],
            serde_json::json!("ana"),
            "le paramètre owner posé par l'application prime"
        );
        assert_eq!(
            p["couleur"],
            serde_json::json!("rouge"),
            "un paramètre que l'application ne pose pas est ajouté"
        );
        assert_eq!(
            role_names(&ctx),
            vec!["sandbox".to_string()],
            "le rôle sandbox de l'application prime"
        );
        assert!(
            ctx.role_references()
                .contains(&(SANDBOX_ROLE.to_string(), h_sandbox_id("ana", "web"))),
            "la référence du rôle sandbox reste celle de l'application"
        );
    }

    /// Must : contexte disparu (la ligne nomme un contexte absent des deux tables) ou
    /// illisible (son JSON ne se désérialise pas en `ToolsetContext`) — le contexte
    /// d'écran est rendu SANS lui et la résolution réussit (échec ouvert, comme les
    /// toolsets personnels).
    #[tokio::test]
    async fn contexte_attribue_disparu_ou_illisible_rendu_sans_lui() {
        let (host, _state, ids, db) = host_with(&[("sub-ana", "ana")], |g| {
            g.projects.insert(("ana".to_string(), "p".to_string()));
            g.projects.insert(("ana".to_string(), "casse".to_string()));
        })
        .await;
        let ana = *ids.get("sub-ana").expect("Ana dans les fixtures");
        // Test hors délégation : lignes vides — sans elles, le validateur d'office
        // (`host.sdd`, 0.2.0) nommerait `G_delegate` aux contextes des deux projets.
        poser_ligne_subagents(&db, ana, "p", &[]).await;
        poser_ligne_subagents(&db, ana, "casse", &[]).await;

        // Disparu : la ligne d'attribution nomme un contexte absent des deux tables.
        poser_attribution(
            &db,
            ana,
            "p",
            crate::db::entities::screen_toolsets::SCREEN_PROJECT,
            "fantome",
        )
        .await;
        let contexte = host
            .resolve_context(&h_project_id("p"), &caller_for(&ids, "sub-ana"))
            .await
            .expect("la résolution réussit")
            .expect("le contexte se rend malgré le contexte attribué disparu");
        assert_eq!(
            contexte.toolset_names(),
            [
                crate::sessions::toolsets::G_VANYLINE_RESOURCES,
                crate::sessions::toolsets::G_VANYLINE_UI,
                crate::sessions::toolsets::G_VANYLINE_ARTIFACTS,
                crate::sessions::toolsets::G_VANYLINE_SPECDD,
                crate::sessions::toolsets::G_VANYLINE_WORKFLOWS,
                crate::sessions::toolsets::G_VANYLINE_FEEDS,
                crate::sessions::toolsets::G_VANYLINE_PROJECT_SANDBOXES,
                crate::sessions::toolsets::G_VANYLINE_TODO,
            ],
            "rendu sans le contexte attribué disparu"
        );
        assert!(role_names(&contexte).is_empty());

        // Illisible : le contexte porte un JSON qui ne se désérialise pas.
        miryad_core::lymaille::definitions::user_context::ActiveModel {
            id: NotSet,
            owner_id: Set(ana),
            name: Set("casse".to_string()),
            context: Set(serde_json::json!({"name": "casse"})),
            context_type: Set(None),
            created_at: Set(chrono::Utc::now()),
        }
        .insert(&db)
        .await
        .expect("contexte illisible posé");
        poser_attribution(
            &db,
            ana,
            "casse",
            crate::db::entities::screen_toolsets::SCREEN_PROJECT,
            "casse",
        )
        .await;
        let contexte = host
            .resolve_context(&h_project_id("casse"), &caller_for(&ids, "sub-ana"))
            .await
            .expect("la résolution réussit")
            .expect("le contexte se rend malgré le contexte attribué illisible");
        assert_eq!(
            contexte.toolset_names(),
            [
                crate::sessions::toolsets::G_VANYLINE_RESOURCES,
                crate::sessions::toolsets::G_VANYLINE_UI,
                crate::sessions::toolsets::G_VANYLINE_ARTIFACTS,
                crate::sessions::toolsets::G_VANYLINE_SPECDD,
                crate::sessions::toolsets::G_VANYLINE_WORKFLOWS,
                crate::sessions::toolsets::G_VANYLINE_FEEDS,
                crate::sessions::toolsets::G_VANYLINE_PROJECT_SANDBOXES,
                crate::sessions::toolsets::G_VANYLINE_TODO,
            ],
            "rendu sans le contexte attribué illisible"
        );
        assert!(role_names(&contexte).is_empty());
    }

    /// Must (`host.sdd`, contexte attribué) : la trace `VNL-APP-SES-116` est SANS CONTENU —
    /// ni le projet, ni l'emplacement, ni l'erreur. Test synchrone à runtime injecté pour
    /// capturer les traces (`with_default` synchrone, motif de `../api/projects.rs`).
    #[test]
    fn trace_116_du_contexte_attribue_sans_contenu() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime de test");
        let ((), lignes) = super::test_support::capture_logs(|| {
            runtime.block_on(async {
                let (host, _state, ids, db) = host_with(&[("sub-ana", "ana")], |g| {
                    g.projects
                        .insert(("ana".to_string(), "projet-censee-fuiter".to_string()));
                })
                .await;
                let ana = *ids.get("sub-ana").expect("Ana dans les fixtures");
                // Disparu : l'attribution nomme un contexte absent des deux tables.
                poser_attribution(
                    &db,
                    ana,
                    "projet-censee-fuiter",
                    crate::db::entities::screen_toolsets::SCREEN_PROJECT,
                    "fantome",
                )
                .await;
                host.resolve_context(
                    &h_project_id("projet-censee-fuiter"),
                    &caller_for(&ids, "sub-ana"),
                )
                .await
                .expect("la résolution réussit malgré le contexte attribué disparu");
                // Illisible : le contexte désigné ne se désérialise pas en `ToolsetContext`.
                miryad_core::lymaille::definitions::user_context::ActiveModel {
                    id: NotSet,
                    owner_id: Set(ana),
                    name: Set("fantome".to_string()),
                    context: Set(serde_json::json!({"name": "fantome"})),
                    context_type: Set(None),
                    created_at: Set(chrono::Utc::now()),
                }
                .insert(&db)
                .await
                .expect("contexte illisible posé");
                host.resolve_context(
                    &h_project_id("projet-censee-fuiter"),
                    &caller_for(&ids, "sub-ana"),
                )
                .await
                .expect("la résolution réussit malgré le contexte attribué illisible");
            });
        });
        let traces: Vec<&String> = lignes
            .iter()
            .filter(|ligne| ligne.contains("VNL-APP-SES-116"))
            .collect();
        assert!(
            traces.len() >= 2,
            "les deux échecs (disparu, illisible) sont journalisés : {lignes:?}"
        );
        for ligne in traces {
            assert!(
                !ligne.contains("projet-censee-fuiter"),
                "la trace ne cite pas le projet : {ligne}"
            );
            assert!(
                !ligne.contains(crate::db::entities::screen_toolsets::SCREEN_PROJECT),
                "la trace ne cite pas l'emplacement : {ligne}"
            );
            assert!(
                !ligne.contains("missing field") && !ligne.contains("invalid type"),
                "la trace ne cite pas l'erreur : {ligne}"
            );
        }
    }

    /// Must : la ligne d'attribution est relue À CHAQUE résolution — changer l'attribution
    /// entre deux appels change le contexte rendu.
    #[tokio::test]
    async fn attribution_relue_a_chaque_resolution() {
        let (host, _state, ids, db) = host_with(&[("sub-ana", "ana")], |g| {
            g.projects.insert(("ana".to_string(), "p".to_string()));
        })
        .await;
        let ana = *ids.get("sub-ana").expect("Ana dans les fixtures");
        // Test hors délégation : ligne vide — sans elle, le validateur d'office
        // (`host.sdd`, 0.2.0) nommerait `G_delegate` au contexte du projet.
        poser_ligne_subagents(&db, ana, "p", &[]).await;
        poser_toolset_prive(&db, ana, "forge", true).await;
        let contexte = lymaille::ToolsetContext::new(
            "contexte-attribue".to_string(),
            lymaille::ContextLevel::User,
        )
        .expect("le contexte se construit")
        .with_toolset("forge".to_string())
        .expect("le toolset s'ajoute");
        poser_contexte_personnel(&db, ana, "contexte-attribue", &contexte).await;

        let id = h_project_id("p");
        let caller = caller_for(&ids, "sub-ana");
        // Sans ligne : les huit toolsets de l'application.
        let sans = host
            .resolve_context(&id, &caller)
            .await
            .expect("la résolution réussit")
            .expect("le contexte se rend");
        assert_eq!(
            sans.toolset_names().len(),
            8,
            "aucune attribution : les huit toolsets de l'application"
        );

        // La ligne posée entre deux résolutions est lue.
        poser_attribution(
            &db,
            ana,
            "p",
            crate::db::entities::screen_toolsets::SCREEN_PROJECT,
            "contexte-attribue",
        )
        .await;
        let avec = host
            .resolve_context(&id, &caller)
            .await
            .expect("la résolution réussit")
            .expect("le contexte se rend");
        assert!(
            avec.toolset_names().contains(&"forge".to_string()),
            "la ligne posée entre deux résolutions est lue"
        );
    }

    // ── Contexte attribué : surcharges, catalogue, doublons, ordre (Must `host.sdd`) ──

    /// Must (`host.sdd`, contexte attribué) : « Ses surcharges ne portent jamais sur un
    /// paramètre posé par l'application : ces clés en sont retirées. » Le contexte attribué
    /// d'Ana surcharge `owner`, `name` et `namespace` (posés par l'application) et `couleur`
    /// (non posé) : après fusion, les trois premières clés restent celles de l'application
    /// dans les paramètres résolus par toolset, la dernière est conservée.
    #[tokio::test]
    async fn les_surcharges_du_contexte_attribue_ne_touchent_pas_les_parametres_de_l_application() {
        let (host, _state, ids, db) = host_with(&[("sub-ana", "ana")], |g| {
            g.projects.insert(("ana".to_string(), "p".to_string()));
        })
        .await;
        let ana = *ids.get("sub-ana").expect("Ana dans les fixtures");
        let contexte = lymaille::ToolsetContext::new(
            "contexte-surchargeur".to_string(),
            lymaille::ContextLevel::User,
        )
        .expect("le contexte se construit")
        .with_override(
            crate::sessions::toolsets::G_VANYLINE_RESOURCES.to_string(),
            "owner".to_string(),
            serde_json::json!("usurpateur"),
        )
        .expect("la surcharge se pose")
        .with_override(
            crate::sessions::toolsets::G_VANYLINE_RESOURCES.to_string(),
            "name".to_string(),
            serde_json::json!("pwned"),
        )
        .expect("la surcharge se pose")
        .with_override(
            crate::sessions::toolsets::G_VANYLINE_RESOURCES.to_string(),
            "namespace".to_string(),
            serde_json::json!("pwned"),
        )
        .expect("la surcharge se pose")
        .with_override(
            crate::sessions::toolsets::G_VANYLINE_RESOURCES.to_string(),
            "couleur".to_string(),
            serde_json::json!("rouge"),
        )
        .expect("la surcharge se pose");
        poser_contexte_personnel(&db, ana, "contexte-surchargeur", &contexte).await;
        poser_attribution(
            &db,
            ana,
            "p",
            crate::db::entities::screen_toolsets::SCREEN_PROJECT,
            "contexte-surchargeur",
        )
        .await;

        let ctx = host
            .resolve_context(&h_project_id("p"), &caller_for(&ids, "sub-ana"))
            .await
            .expect("la résolution réussit")
            .expect("le contexte du projet se rend");
        let p = params(&ctx);
        assert_eq!(
            p["owner"],
            serde_json::json!("ana"),
            "le paramètre owner partagé reste celui de l'application"
        );
        let outils = toolset_params(&ctx, crate::sessions::toolsets::G_VANYLINE_RESOURCES);
        assert_eq!(
            outils["owner"],
            serde_json::json!("ana"),
            "la surcharge sur un paramètre posé par l'application est retirée"
        );
        assert_eq!(
            outils["name"],
            serde_json::json!("p"),
            "la surcharge sur `name` (posé par l'application) est retirée"
        );
        assert_eq!(
            outils["namespace"],
            serde_json::json!("vanyline-ana"),
            "la surcharge sur `namespace` (posé par l'application) est retirée"
        );
        assert_eq!(
            outils["couleur"],
            serde_json::json!("rouge"),
            "une surcharge sur un paramètre que l'application ne pose pas est conservée"
        );
    }

    /// Scenario « ce que le contexte attribué ne peut pas faire » (`host.sdd`) — « rien de
    /// Bob n'apparaît » : Ana attribue à `p` un nom de contexte que seul Bob possède, Bob a
    /// sa propre attribution pour `p` ; le contexte de `p` résolu pour Ana ne porte rien de
    /// Bob et `owner` reste celui de l'application.
    ///
    /// Fixture probante des deux gardes de `lire_contexte_attribue` :
    /// - l'attribution de Bob pour `p` pointe un contexte du CATALOGUE (lisible par tous) et
    ///   est posée en premier : sans le filtre `owner_id` sur `project_contexts`, c'est sa
    ///   ligne que `.one()` rendrait pour Ana ;
    /// - Ana attribue un nom que seul Bob possède (son contexte personnel) : sans le filtre
    ///   `owner_id` sur `user_context`, ce contexte se chargerait pour Ana.
    #[tokio::test]
    async fn ce_que_le_contexte_attribue_ne_peut_pas_faire() {
        let (host, _state, ids, db) = host_with(&[("sub-ana", "ana"), ("sub-bob", "bob")], |g| {
            g.projects.insert(("ana".to_string(), "p".to_string()));
            g.projects.insert(("bob".to_string(), "p".to_string()));
        })
        .await;
        let ana = *ids.get("sub-ana").expect("Ana dans les fixtures");
        let bob = *ids.get("sub-bob").expect("Bob dans les fixtures");

        // Le contexte personnel de Bob — un nom que seul Bob possède : un paramètre et un
        // rôle observables si jamais il se chargeait pour Ana.
        let contexte_de_bob = lymaille::ToolsetContext::new(
            "contexte-de-bob".to_string(),
            lymaille::ContextLevel::User,
        )
        .expect("le contexte se construit")
        .with_parameter("vol".to_string(), serde_json::json!("de-bob"))
        .expect("le paramètre se pose")
        .with_role(
            "regard-de-bob".to_string(),
            "https://vue.example/mcp".to_string(),
        )
        .expect("la liaison de rôle se pose");
        poser_contexte_personnel(&db, bob, "contexte-de-bob", &contexte_de_bob).await;

        // L'attribution de Bob pour `p` : un contexte du CATALOGUE, posé en premier.
        let contexte_catalogue_bob = lymaille::ToolsetContext::new(
            "G_vue-de-bob".to_string(),
            lymaille::ContextLevel::Shared,
        )
        .expect("le contexte se construit")
        .with_parameter("vue".to_string(), serde_json::json!("de-bob"))
        .expect("le paramètre se pose");
        poser_contexte_catalogue(&db, "G_vue-de-bob", &contexte_catalogue_bob).await;
        poser_attribution(
            &db,
            bob,
            "p",
            crate::db::entities::screen_toolsets::SCREEN_PROJECT,
            "G_vue-de-bob",
        )
        .await;

        // Ana attribue à `p` un nom de contexte que seul Bob possède.
        poser_attribution(
            &db,
            ana,
            "p",
            crate::db::entities::screen_toolsets::SCREEN_PROJECT,
            "contexte-de-bob",
        )
        .await;

        // Le contexte de `p` résolu pour Ana : rien de Bob.
        let contexte_p = host
            .resolve_context(&h_project_id("p"), &caller_for(&ids, "sub-ana"))
            .await
            .expect("la résolution réussit")
            .expect("le contexte du projet se rend");
        let p = params(&contexte_p);
        assert_eq!(
            p["owner"],
            serde_json::json!("ana"),
            "owner reste celui de l'application"
        );
        assert!(
            !p.contains_key("vue"),
            "rien du contexte catalogue de Bob n'apparaît"
        );
        assert!(
            !p.contains_key("vol"),
            "rien du contexte personnel de Bob n'apparaît"
        );
        assert!(
            role_names(&contexte_p).is_empty(),
            "rien des rôles de Bob n'apparaît"
        );

        // Bob a sa propre attribution pour `p` : son contexte catalogue est à lui.
        let contexte_bob = host
            .resolve_context(&h_project_id("p"), &caller_for(&ids, "sub-bob"))
            .await
            .expect("la résolution réussit")
            .expect("le contexte de Bob se rend");
        assert_eq!(
            params(&contexte_bob)["vue"],
            serde_json::json!("de-bob"),
            "l'attribution de Bob charge son contexte catalogue"
        );
    }

    /// Scenario « ce que le contexte attribué ne peut pas faire » (`host.sdd`) — la part
    /// catalogue : Ana attribue à `p` un contexte du catalogue surchargeant `owner` et
    /// nommant un toolset absent, un toolset en brouillon et le toolset privé de Bob ; le
    /// contexte de `p` résolu pour Ana garde `owner` de l'application (la surcharge est
    /// retirée) et ne nomme aucun des trois toolsets.
    ///
    /// Fixture probante de la garde `toolset_actif_existe` : sans son appel, les trois
    /// toolsets (absent, brouillon de Bob, privé de Bob) seraient tous nommés.
    #[tokio::test]
    async fn le_contexte_du_catalogue_attribue_ne_nomme_qu_un_toolset_actif_pour_l_appelant() {
        let (host, _state, ids, db) = host_with(&[("sub-ana", "ana"), ("sub-bob", "bob")], |g| {
            g.projects.insert(("ana".to_string(), "p".to_string()));
        })
        .await;
        let ana = *ids.get("sub-ana").expect("Ana dans les fixtures");
        let bob = *ids.get("sub-bob").expect("Bob dans les fixtures");

        // Les toolsets privés de Bob : un brouillon (aucune version active) et un actif.
        // « absent » : aucune ligne dans aucune des deux tables.
        poser_toolset_prive(&db, bob, "brouillon", false).await;
        poser_toolset_prive(&db, bob, "outil_bob", true).await;

        // Le contexte du catalogue que Ana attribue à `p` : surcharge `owner` (posé par
        // l'application) et `couleur` (non posé), nomme les trois toolsets.
        let contexte = lymaille::ToolsetContext::new(
            "G_contexte-d-ana".to_string(),
            lymaille::ContextLevel::Shared,
        )
        .expect("le contexte se construit")
        .with_override(
            crate::sessions::toolsets::G_VANYLINE_RESOURCES.to_string(),
            "owner".to_string(),
            serde_json::json!("usurpateur"),
        )
        .expect("la surcharge se pose")
        .with_override(
            crate::sessions::toolsets::G_VANYLINE_RESOURCES.to_string(),
            "couleur".to_string(),
            serde_json::json!("rouge"),
        )
        .expect("la surcharge se pose")
        .with_toolset("absent".to_string())
        .expect("le toolset s'ajoute")
        .with_toolset("brouillon".to_string())
        .expect("le toolset s'ajoute")
        .with_toolset("outil_bob".to_string())
        .expect("le toolset s'ajoute");
        poser_contexte_catalogue(&db, "G_contexte-d-ana", &contexte).await;
        poser_attribution(
            &db,
            ana,
            "p",
            crate::db::entities::screen_toolsets::SCREEN_PROJECT,
            "G_contexte-d-ana",
        )
        .await;

        let contexte_p = host
            .resolve_context(&h_project_id("p"), &caller_for(&ids, "sub-ana"))
            .await
            .expect("la résolution réussit")
            .expect("le contexte du projet se rend");
        let p = params(&contexte_p);
        assert_eq!(
            p["owner"],
            serde_json::json!("ana"),
            "owner reste celui de l'application"
        );
        let outils = toolset_params(&contexte_p, crate::sessions::toolsets::G_VANYLINE_RESOURCES);
        assert_eq!(
            outils["owner"],
            serde_json::json!("ana"),
            "la surcharge sur `owner` (posé par l'application) est retirée"
        );
        assert_eq!(
            outils["couleur"],
            serde_json::json!("rouge"),
            "la surcharge sur un paramètre non posé par l'application est conservée"
        );
        for nom in ["absent", "brouillon", "outil_bob"] {
            assert!(
                !contexte_p.toolset_names().contains(&nom.to_string()),
                "le toolset {nom} (absent, brouillon ou privé de Bob) n'est pas nommé"
            );
        }
    }

    /// Must (`host.sdd`, contexte attribué) : le contexte désigné peut venir du CATALOGUE —
    /// ligne `vanyline_project_contexts` nommant un `G_…` : ses paramètres, ses toolsets et
    /// ses rôles s'ajoutent au contexte d'écran.
    #[tokio::test]
    async fn le_contexte_attribue_peut_venir_du_catalogue() {
        let (host, _state, ids, db) = host_with(&[("sub-ana", "ana")], |g| {
            g.projects.insert(("ana".to_string(), "p".to_string()));
        })
        .await;
        let ana = *ids.get("sub-ana").expect("Ana dans les fixtures");
        // Test hors délégation : ligne vide — sans elle, le validateur d'office
        // (`host.sdd`, 0.2.0) nommerait `G_delegate` au contexte du projet.
        poser_ligne_subagents(&db, ana, "p", &[]).await;
        poser_toolset_prive(&db, ana, "forge", true).await;
        let contexte =
            lymaille::ToolsetContext::new("G_partage".to_string(), lymaille::ContextLevel::Shared)
                .expect("le contexte se construit")
                .with_parameter("partage".to_string(), serde_json::json!("oui"))
                .expect("le paramètre se pose")
                .with_toolset("forge".to_string())
                .expect("le toolset s'ajoute")
                .with_role(
                    "partage".to_string(),
                    "https://partage.example/mcp".to_string(),
                )
                .expect("la liaison de rôle se pose");
        poser_contexte_catalogue(&db, "G_partage", &contexte).await;
        poser_attribution(
            &db,
            ana,
            "p",
            crate::db::entities::screen_toolsets::SCREEN_PROJECT,
            "G_partage",
        )
        .await;

        let ctx = host
            .resolve_context(&h_project_id("p"), &caller_for(&ids, "sub-ana"))
            .await
            .expect("la résolution réussit")
            .expect("le contexte du projet se rend");
        assert_eq!(
            params(&ctx)["partage"],
            serde_json::json!("oui"),
            "le paramètre du contexte du catalogue est ajouté"
        );
        assert_eq!(
            ctx.toolset_names(),
            [
                crate::sessions::toolsets::G_VANYLINE_RESOURCES,
                crate::sessions::toolsets::G_VANYLINE_UI,
                crate::sessions::toolsets::G_VANYLINE_ARTIFACTS,
                crate::sessions::toolsets::G_VANYLINE_SPECDD,
                crate::sessions::toolsets::G_VANYLINE_WORKFLOWS,
                crate::sessions::toolsets::G_VANYLINE_FEEDS,
                crate::sessions::toolsets::G_VANYLINE_PROJECT_SANDBOXES,
                crate::sessions::toolsets::G_VANYLINE_TODO,
                "forge",
            ],
            "le toolset du contexte du catalogue est nommé après ceux de l'application"
        );
        assert_eq!(
            role_names(&ctx),
            vec!["partage".to_string()],
            "le rôle du contexte du catalogue est lié"
        );
    }

    /// Must (`host.sdd`, contexte attribué — « mêmes règles d'existence et de doublon que
    /// les personnels ») : un toolset déjà nommé par l'application, nommé une seconde fois
    /// par le contexte attribué, n'apparaît qu'une fois.
    #[tokio::test]
    async fn le_contexte_attribue_ne_doublonne_pas_un_toolset_deja_nomme() {
        let (host, _state, ids, db) = host_with(&[("sub-ana", "ana")], |g| {
            g.projects.insert(("ana".to_string(), "p".to_string()));
        })
        .await;
        let ana = *ids.get("sub-ana").expect("Ana dans les fixtures");
        // Test hors délégation : ligne vide — sans elle, le validateur d'office
        // (`host.sdd`, 0.2.0) nommerait `G_delegate` au contexte du projet.
        poser_ligne_subagents(&db, ana, "p", &[]).await;
        poser_toolset_prive(&db, ana, "forge", true).await;
        let contexte = lymaille::ToolsetContext::new(
            "contexte-doublonneur".to_string(),
            lymaille::ContextLevel::User,
        )
        .expect("le contexte se construit")
        .with_toolset(crate::sessions::toolsets::G_VANYLINE_RESOURCES.to_string())
        .expect("le toolset s'ajoute")
        .with_toolset("forge".to_string())
        .expect("le toolset s'ajoute");
        poser_contexte_personnel(&db, ana, "contexte-doublonneur", &contexte).await;
        poser_attribution(
            &db,
            ana,
            "p",
            crate::db::entities::screen_toolsets::SCREEN_PROJECT,
            "contexte-doublonneur",
        )
        .await;

        let ctx = host
            .resolve_context(&h_project_id("p"), &caller_for(&ids, "sub-ana"))
            .await
            .expect("la résolution réussit")
            .expect("le contexte du projet se rend");
        assert_eq!(
            ctx.toolset_names(),
            [
                crate::sessions::toolsets::G_VANYLINE_RESOURCES,
                crate::sessions::toolsets::G_VANYLINE_UI,
                crate::sessions::toolsets::G_VANYLINE_ARTIFACTS,
                crate::sessions::toolsets::G_VANYLINE_SPECDD,
                crate::sessions::toolsets::G_VANYLINE_WORKFLOWS,
                crate::sessions::toolsets::G_VANYLINE_FEEDS,
                crate::sessions::toolsets::G_VANYLINE_PROJECT_SANDBOXES,
                crate::sessions::toolsets::G_VANYLINE_TODO,
                "forge",
            ],
            "G_resources nommé une seule fois, forge ajouté après les toolsets de l'application"
        );
    }

    /// Must (`host.sdd`, contexte attribué — « après les toolsets de l'application et avant
    /// les toolsets personnels ») : les toolsets du contexte attribué précèdent les toolsets
    /// personnels de l'appelant dans la liste rendue.
    #[tokio::test]
    async fn les_toolsets_du_contexte_attribue_precedent_les_toolsets_personnels() {
        let (host, _state, ids, db) = host_with(&[("sub-ana", "ana")], |g| {
            g.projects.insert(("ana".to_string(), "p".to_string()));
        })
        .await;
        let ana = *ids.get("sub-ana").expect("Ana dans les fixtures");
        // Test hors délégation : ligne vide — sans elle, le validateur d'office
        // (`host.sdd`, 0.2.0) nommerait `G_delegate` au contexte du projet.
        poser_ligne_subagents(&db, ana, "p", &[]).await;
        poser_toolset_prive(&db, ana, "forge", true).await;
        poser_toolset_prive(&db, ana, "mes_outils", true).await;
        let contexte = lymaille::ToolsetContext::new(
            "contexte-attribue".to_string(),
            lymaille::ContextLevel::User,
        )
        .expect("le contexte se construit")
        .with_toolset("forge".to_string())
        .expect("le toolset s'ajoute");
        poser_contexte_personnel(&db, ana, "contexte-attribue", &contexte).await;
        poser_attribution(
            &db,
            ana,
            "p",
            crate::db::entities::screen_toolsets::SCREEN_PROJECT,
            "contexte-attribue",
        )
        .await;
        poser_preference(
            &db,
            ana,
            crate::db::entities::screen_toolsets::SCREEN_PROJECT,
            serde_json::json!(["mes_outils"]),
        )
        .await;

        let ctx = host
            .resolve_context(&h_project_id("p"), &caller_for(&ids, "sub-ana"))
            .await
            .expect("la résolution réussit")
            .expect("le contexte du projet se rend");
        assert_eq!(
            ctx.toolset_names(),
            [
                crate::sessions::toolsets::G_VANYLINE_RESOURCES,
                crate::sessions::toolsets::G_VANYLINE_UI,
                crate::sessions::toolsets::G_VANYLINE_ARTIFACTS,
                crate::sessions::toolsets::G_VANYLINE_SPECDD,
                crate::sessions::toolsets::G_VANYLINE_WORKFLOWS,
                crate::sessions::toolsets::G_VANYLINE_FEEDS,
                crate::sessions::toolsets::G_VANYLINE_PROJECT_SANDBOXES,
                crate::sessions::toolsets::G_VANYLINE_TODO,
                "forge",
                "mes_outils",
            ],
            "les toolsets du contexte attribué précèdent les toolsets personnels"
        );
    }

    // ── Sous-agents du projet et sandboxes désignables (`host.sdd`, `FR-28`/`DEC-21`,
    // ── `FR-23`/`DEC-19`) ──

    /// Pose un sous-agent PRIVÉ (`miryad_lymaille_agents`, nature `sub`) — fixture de pose
    /// directe hors hook, même motif que `poser_agent_prive` mais nature `Sub`
    /// (`host.sdd`, `FR-28` : le filtrage d'utilisabilité de la liste).
    async fn poser_sous_agent_prive(db: &sea_orm::DatabaseConnection, owner: i32, nom: &str) {
        use lymaille::AgentKind;
        use miryad_core::lymaille::definitions::private_agent;
        private_agent::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            agent_id: Set(nom.to_string()),
            kind: Set(nature_texte(AgentKind::Sub)),
            profile: Set(String::new()),
            definition: Set(serde_json::json!({"id": nom, "kind": "sub"})),
            created_at: Set(chrono::Utc::now()),
        }
        .insert(db)
        .await
        .expect("le sous-agent privé se pose");
    }

    /// Pose un sous-agent du CATALOGUE (`miryad_lymaille_catalog_agents`, nature `sub`) —
    /// fixture de pose directe hors hook.
    async fn poser_sous_agent_catalogue(db: &sea_orm::DatabaseConnection, nom: &str) {
        use lymaille::AgentKind;
        use miryad_core::lymaille::definitions::agent;
        agent::ActiveModel {
            id: NotSet,
            agent_id: Set(nom.to_string()),
            kind: Set(nature_texte(AgentKind::Sub)),
            profile: Set(String::new()),
            definition: Set(serde_json::json!({"id": nom, "kind": "sub"})),
            created_at: Set(chrono::Utc::now()),
            managed_by: Set(Some("vanyline".to_string())),
            managed_version: Set(Some("0.1.0".to_string())),
            managed_digest: Set(None),
        }
        .insert(db)
        .await
        .expect("le sous-agent du catalogue se pose");
    }

    /// Pose une ligne `project-subagents` (`vanyline_project_subagents`) — fixture de pose
    /// directe hors hook (`host.sdd`, `FR-28`) : au plus une ligne par (`owner_id`,
    /// `project`).
    async fn poser_ligne_subagents(
        db: &sea_orm::DatabaseConnection,
        owner: i32,
        project: &str,
        agents: &[&str],
    ) {
        crate::db::entities::project_subagents::Entity::insert(
            crate::db::entities::project_subagents::ActiveModel {
                id: NotSet,
                owner_id: Set(owner),
                project: Set(project.to_string()),
                agents: Set(serde_json::json!(agents)),
                created_at: Set(chrono::Utc::now()),
            },
        )
        .exec(db)
        .await
        .expect("la ligne de sous-agents se pose");
    }

    /// Pose une ligne `project-subagents` dont la colonne `agents` n'est pas une liste —
    /// fixture de pose directe hors hook (`host.sdd`, `FR-28`) : liste illisible, même règle
    /// de lecture que `delegation_subagents` (trace `VNL-APP-SES-117`).
    async fn poser_ligne_subagents_illisible(
        db: &sea_orm::DatabaseConnection,
        owner: i32,
        project: &str,
    ) {
        crate::db::entities::project_subagents::Entity::insert(
            crate::db::entities::project_subagents::ActiveModel {
                id: NotSet,
                owner_id: Set(owner),
                project: Set(project.to_string()),
                agents: Set(serde_json::json!("pas-une-liste")),
                created_at: Set(chrono::Utc::now()),
            },
        )
        .exec(db)
        .await
        .expect("la ligne de sous-agents illisible se pose");
    }

    /// Scenario: `la liste du projet remplace celle de l'agent` (`host.sdd`, `FR-28`,
    /// `DEC-21`) : le projet dont la ligne nomme `relecteur` le rend ; le projet à liste
    /// vide rend la liste vide (aucune délégation) ; le projet sans ligne rend le défaut
    /// `["G_validator"]` (0.2.0 « validateur d'office », `host.sdd` — remplace « sans
    /// ligne : `None` » ; le Scenario d'origine est périmé).
    #[tokio::test]
    async fn la_liste_du_projet_remplace_celle_de_l_agent() {
        let (host, _state, ids, db) = host_with(&[("sub-ana", "ana")], |_| {}).await;
        let ana = *ids.get("sub-ana").expect("Ana dans les fixtures");
        poser_sous_agent_prive(&db, ana, "relecteur").await;
        poser_ligne_subagents(&db, ana, "avec-liste", &["relecteur"]).await;
        poser_ligne_subagents(&db, ana, "liste-vide", &[]).await;
        // "sans-ligne" : aucune ligne pour (ana, "sans-ligne").

        let caller = caller_for(&ids, "sub-ana");
        assert_eq!(
            host.delegation_subagents(&h_project_id("avec-liste"), &caller)
                .await
                .expect("la résolution réussit"),
            Some(vec!["relecteur".to_string()]),
            "la liste réglée remplace celle de l'agent"
        );
        assert_eq!(
            host.delegation_subagents(&h_project_id("liste-vide"), &caller)
                .await
                .expect("la résolution réussit"),
            Some(vec![]),
            "une liste vide vaut aucune délégation"
        );
        assert_eq!(
            host.delegation_subagents(&h_project_id("sans-ligne"), &caller)
                .await
                .expect("la résolution réussit"),
            Some(vec![
                crate::sessions::catalog::G_VANYLINE_VALIDATOR.to_string()
            ]),
            "sans ligne, le validateur d'office est proposé (0.2.0)"
        );
    }

    /// Scenario: `validateur sans réglage` (`host.sdd`, 0.2.0) : sans ligne, le défaut
    /// `["G_validator"]` est rendu TEL QUEL (sans filtrage d'utilisabilité) ; une ligne, même
    /// vide, l'emporte ; une ligne qui nomme un sous-agent réel le rend — le filtrage
    /// d'utilisabilité ne s'applique qu'aux listes réglées, pas au défaut.
    #[tokio::test]
    async fn validateur_sans_reglage() {
        let (host, _state, ids, db) = host_with(&[("sub-ana", "ana")], |g| {
            for projet in ["sans-ligne", "liste-vide", "avec-dev"] {
                g.projects.insert(("ana".to_string(), projet.to_string()));
            }
        })
        .await;
        let ana = *ids.get("sub-ana").expect("Ana dans les fixtures");
        // « dev » doit être un sous-agent réel pour survivre au filtrage d'utilisabilité de
        // la liste réglée (sinon il serait retiré et la liste rendue vide).
        poser_sous_agent_prive(&db, ana, "dev").await;
        poser_ligne_subagents(&db, ana, "liste-vide", &[]).await;
        poser_ligne_subagents(&db, ana, "avec-dev", &["dev"]).await;
        // "sans-ligne" : aucune ligne pour (ana, "sans-ligne").

        let caller = caller_for(&ids, "sub-ana");
        assert_eq!(
            host.delegation_subagents(&h_project_id("sans-ligne"), &caller)
                .await
                .expect("la résolution réussit"),
            Some(vec![
                crate::sessions::catalog::G_VANYLINE_VALIDATOR.to_string()
            ]),
            "sans ligne, le défaut propose le validateur d'office"
        );
        assert_eq!(
            host.delegation_subagents(&h_project_id("liste-vide"), &caller)
                .await
                .expect("la résolution réussit"),
            Some(vec![]),
            "une ligne, même vide, l'emporte sur le défaut"
        );
        assert_eq!(
            host.delegation_subagents(&h_project_id("avec-dev"), &caller)
                .await
                .expect("la résolution réussit"),
            Some(vec!["dev".to_string()]),
            "une ligne qui nomme un sous-agent réel le rend"
        );
    }

    /// `Must` (`host.sdd`, `FR-28`) : la liste est privée des agents qui ne sont plus
    /// utilisables — même contrôle qu'à l'écriture
    /// (`../db/entities/project_subagents.rs`) : le sous-agent PRIVÉ de l'appelant ou le
    /// sous-agent du CATALOGUE, nature `sub`. Un agent principal, le sous-agent d'un autre
    /// et un nom inexistant sont retirés, ordre de première occurrence conservé.
    #[tokio::test]
    async fn la_liste_est_privee_des_agents_inutilisables() {
        let (host, _state, ids, db) =
            host_with(&[("sub-ana", "ana"), ("sub-bob", "bob")], |_| {}).await;
        let ana = *ids.get("sub-ana").expect("Ana dans les fixtures");
        let bob = *ids.get("sub-bob").expect("Bob dans les fixtures");
        poser_sous_agent_prive(&db, ana, "relecteur").await;
        poser_sous_agent_catalogue(&db, "cache-catalogue").await;
        poser_sous_agent_prive(&db, bob, "cache-bob").await;
        poser_ligne_subagents(
            &db,
            ana,
            "p",
            &["relecteur", "cache-catalogue", "cache-bob", "fantome"],
        )
        .await;

        assert_eq!(
            host.delegation_subagents(&h_project_id("p"), &caller_for(&ids, "sub-ana"))
                .await
                .expect("la résolution réussit"),
            Some(vec!["relecteur".to_string(), "cache-catalogue".to_string()]),
            "seuls les sous-agents lisibles par l'appelant restent, ordre conservé"
        );
    }

    /// `Must` (`host.sdd`, `FR-28`) : le contexte sandbox `H_` rend la liste de son projet
    /// (obtenu par la relecture gateway de la sandbox, motif `shared_memory_reference`) ;
    /// un contexte d'un autre type rend `None`.
    #[tokio::test]
    async fn le_contexte_sandbox_rend_la_liste_de_son_projet() {
        let (host, _state, ids, db) = host_with(&[("sub-ana", "ana")], |g| {
            g.sandboxes
                .insert(("ana".to_string(), "web".to_string()), "p".to_string());
        })
        .await;
        let ana = *ids.get("sub-ana").expect("Ana dans les fixtures");
        poser_sous_agent_prive(&db, ana, "relecteur").await;
        poser_ligne_subagents(&db, ana, "p", &["relecteur"]).await;

        let caller = caller_for(&ids, "sub-ana");
        assert_eq!(
            host.delegation_subagents(&h_sandbox_id("ana", "web"), &caller)
                .await
                .expect("la résolution réussit"),
            Some(vec!["relecteur".to_string()]),
            "le contexte sandbox rend la liste de son projet"
        );
        assert_eq!(
            host.delegation_subagents("H_inconnu", &caller)
                .await
                .expect("la résolution réussit"),
            None,
            "un contexte non `H_` projet ni `H_` sandbox : la définition de l'agent s'applique"
        );
        assert_eq!(
            host.delegation_subagents(G_PROJECT, &caller)
                .await
                .expect("la résolution réussit"),
            None,
            "un contexte d'un autre type : la définition de l'agent s'applique"
        );
    }

    /// Scenario: `seules les sandboxes du projet se désignent` (`host.sdd`, `FR-23`,
    /// `DEC-19`) : le propriétaire lié à `ana` obtient les deux sandboxes du projet `p`
    /// (ni celle du projet `q`, ni celles d'un autre Owner) ; un principal non lié à
    /// l'Owner n'a rien.
    #[tokio::test]
    async fn seules_les_sandboxes_du_projet_se_designent() {
        let (host, _state, ids, _db) = host_with(&[("sub-ana", "ana")], |g| {
            g.sandboxes
                .insert(("ana".to_string(), "web".to_string()), "p".to_string());
            g.sandboxes
                .insert(("ana".to_string(), "api".to_string()), "p".to_string());
            g.sandboxes
                .insert(("ana".to_string(), "autre".to_string()), "q".to_string());
        })
        .await;

        let cibles = host
            .delegation_targets(&h_project_id("p"), &caller_for(&ids, "sub-ana"))
            .await
            .expect("la résolution réussit");
        let mut noms: Vec<&str> = cibles.iter().map(|(nom, _)| nom.as_str()).collect();
        noms.sort_unstable();
        assert_eq!(
            noms,
            vec!["api", "web"],
            "seules les sandboxes du projet p se désignent"
        );
        assert!(
            cibles.contains(&("web".to_string(), h_sandbox_id("ana", "web"))),
            "le couple est (nom, identifiant H_sandbox) : {cibles:?}"
        );
        assert!(
            cibles.contains(&("api".to_string(), h_sandbox_id("ana", "api"))),
            "le couple est (nom, identifiant H_sandbox) : {cibles:?}"
        );

        // Principal non lié à l'Owner : aucune désignation possible.
        let non_lie = CallerPrincipal {
            user_id: 42,
            subject: "inconnu".to_string(),
            is_admin: false,
        };
        assert!(
            host.delegation_targets(&h_project_id("p"), &non_lie)
                .await
                .expect("la résolution réussit")
                .is_empty(),
            "un principal non lié à l'Owner ne désigne rien"
        );
    }

    /// `Must` (`host.sdd`, `FR-23`) : le contexte sandbox rend les sandboxes du projet dont
    /// il dépend ; le lien doit couvrir l'Owner de l'identifiant (motif `resolve_context`)
    /// — sinon rien ; une sandbox absente ne désigne rien non plus.
    #[tokio::test]
    async fn le_contexte_sandbox_designe_les_sandboxes_de_son_projet() {
        let (host, _state, ids, _db) = host_with(&[("sub-ana", "ana"), ("sub-bob", "bob")], |g| {
            g.sandboxes
                .insert(("ana".to_string(), "web".to_string()), "p".to_string());
            g.sandboxes
                .insert(("ana".to_string(), "api".to_string()), "p".to_string());
            g.sandboxes
                .insert(("bob".to_string(), "bweb".to_string()), "p".to_string());
        })
        .await;

        let cibles = host
            .delegation_targets(&h_sandbox_id("ana", "web"), &caller_for(&ids, "sub-ana"))
            .await
            .expect("la résolution réussit");
        let mut noms: Vec<&str> = cibles.iter().map(|(nom, _)| nom.as_str()).collect();
        noms.sort_unstable();
        assert_eq!(
            noms,
            vec!["api", "web"],
            "le contexte sandbox rend toutes les sandboxes de son projet"
        );

        // Bob est lié à `bob` : il désigne les sandboxes de son propre Owner.
        assert_eq!(
            host.delegation_targets(&h_sandbox_id("bob", "bweb"), &caller_for(&ids, "sub-bob"))
                .await
                .expect("la résolution réussit"),
            vec![("bweb".to_string(), h_sandbox_id("bob", "bweb"))],
            "Bob désigne les sandboxes de son Owner"
        );

        // Le lien de Bob ne couvre pas l'identifiant `ana` : rien.
        assert!(
            host.delegation_targets(&h_sandbox_id("ana", "web"), &caller_for(&ids, "sub-bob"))
                .await
                .expect("la résolution réussit")
                .is_empty(),
            "un contexte dont l'Owner diffère du lien ne désigne rien"
        );

        // Sandbox absente : aucune désignation, sans distinction.
        assert!(
            host.delegation_targets(
                &h_sandbox_id("ana", "absente"),
                &caller_for(&ids, "sub-ana")
            )
            .await
            .expect("la résolution réussit")
            .is_empty(),
            "une sandbox absente ne désigne rien"
        );
    }

    /// Scenario: `le toolset de délégation suit la liste du projet` (`host.sdd`, 0.2.0,
    /// `dsd/app/sessions.md#DEC-21`) : le projet dont la liste nomme un sous-agent nomme
    /// `G_delegate` EN PLUS des autres toolsets, en contexte projet comme en contexte
    /// sandbox ; le projet SANS ligne nomme aussi `G_delegate` (défaut `["G_validator"]`,
    /// 0.2.0 « validateur d'office ») et, en contexte sandbox, `G_review` ; le projet à
    /// liste vide ou à ligne illisible ne nomme pas `G_delegate` — donc aucun avis « toolset
    /// omitted » à l'assemblage (vérifié par le run réel
    /// `un_run_reel_delegue_depuis_la_liste_puis_vers_une_sandbox`).
    #[tokio::test]
    #[allow(clippy::too_many_lines)] // un cas par forme de liste du projet (Scenario « le toolset de délégation suit la liste du projet », `host.sdd`)
    async fn le_toolset_delegation_suit_la_liste_du_projet() {
        let (host, _state, ids, db) = host_with(&[("sub-ana", "ana")], |g| {
            for projet in ["p", "vide", "illisible", "sans-ligne"] {
                g.projects.insert(("ana".to_string(), projet.to_string()));
            }
            g.sandboxes
                .insert(("ana".to_string(), "web".to_string()), "p".to_string());
            g.sandboxes.insert(
                ("ana".to_string(), "vide-web".to_string()),
                "vide".to_string(),
            );
            g.sandboxes.insert(
                ("ana".to_string(), "sans-web".to_string()),
                "sans-ligne".to_string(),
            );
        })
        .await;
        let ana = *ids.get("sub-ana").expect("Ana dans les fixtures");
        poser_sous_agent_prive(&db, ana, "relecteur").await;
        poser_ligne_subagents(&db, ana, "p", &["relecteur"]).await;
        poser_ligne_subagents(&db, ana, "vide", &[]).await;
        poser_ligne_subagents_illisible(&db, ana, "illisible").await;
        // "sans-ligne" : aucune ligne pour (ana, "sans-ligne").

        let caller = caller_for(&ids, "sub-ana");
        let projet_avec_liste = host
            .resolve_context(&h_project_id("p"), &caller)
            .await
            .expect("la résolution réussit")
            .expect("le contexte du projet se rend");
        assert_eq!(
            projet_avec_liste.toolset_names(),
            [
                crate::sessions::toolsets::G_VANYLINE_RESOURCES,
                crate::sessions::toolsets::G_VANYLINE_UI,
                crate::sessions::toolsets::G_VANYLINE_ARTIFACTS,
                crate::sessions::toolsets::G_VANYLINE_SPECDD,
                crate::sessions::toolsets::G_VANYLINE_WORKFLOWS,
                crate::sessions::toolsets::G_VANYLINE_FEEDS,
                crate::sessions::toolsets::G_VANYLINE_PROJECT_SANDBOXES,
                crate::sessions::toolsets::G_VANYLINE_TODO,
                crate::sessions::toolsets::G_VANYLINE_DELEGATE,
            ],
            "le projet dont la liste nomme un sous-agent nomme `G_delegate` en plus des autres toolsets"
        );

        // Projet sans ligne : le défaut `["G_validator"]` est non vide, donc `G_delegate` est
        // nommé ; le contexte projet ne liste pas `G_sandbox`, donc jamais `G_review`.
        let projet_sans_ligne = host
            .resolve_context(&h_project_id("sans-ligne"), &caller)
            .await
            .expect("la résolution réussit")
            .expect("le contexte du projet se rend");
        assert_eq!(
            projet_sans_ligne.toolset_names(),
            [
                crate::sessions::toolsets::G_VANYLINE_RESOURCES,
                crate::sessions::toolsets::G_VANYLINE_UI,
                crate::sessions::toolsets::G_VANYLINE_ARTIFACTS,
                crate::sessions::toolsets::G_VANYLINE_SPECDD,
                crate::sessions::toolsets::G_VANYLINE_WORKFLOWS,
                crate::sessions::toolsets::G_VANYLINE_FEEDS,
                crate::sessions::toolsets::G_VANYLINE_PROJECT_SANDBOXES,
                crate::sessions::toolsets::G_VANYLINE_TODO,
                crate::sessions::toolsets::G_VANYLINE_DELEGATE,
            ],
            "le projet sans ligne nomme `G_delegate` (défaut) mais pas `G_review`"
        );

        for projet in ["vide", "illisible"] {
            let contexte = host
                .resolve_context(&h_project_id(projet), &caller)
                .await
                .expect("la résolution réussit")
                .expect("le contexte du projet se rend");
            assert_eq!(
                contexte.toolset_names(),
                [
                    crate::sessions::toolsets::G_VANYLINE_RESOURCES,
                    crate::sessions::toolsets::G_VANYLINE_UI,
                    crate::sessions::toolsets::G_VANYLINE_ARTIFACTS,
                    crate::sessions::toolsets::G_VANYLINE_SPECDD,
                    crate::sessions::toolsets::G_VANYLINE_WORKFLOWS,
                    crate::sessions::toolsets::G_VANYLINE_FEEDS,
                    crate::sessions::toolsets::G_VANYLINE_PROJECT_SANDBOXES,
                    crate::sessions::toolsets::G_VANYLINE_TODO,
                ],
                "le projet {projet} (liste vide ou illisible) ne nomme pas `G_delegate`"
            );
        }

        let sandbox_avec_liste = host
            .resolve_context(&h_sandbox_id("ana", "web"), &caller)
            .await
            .expect("la résolution réussit")
            .expect("le contexte de la sandbox se rend");
        assert_eq!(
            sandbox_avec_liste.toolset_names(),
            [
                crate::sessions::toolsets::G_VANYLINE_RESOURCES,
                crate::sessions::toolsets::G_VANYLINE_SANDBOX,
                crate::sessions::toolsets::G_VANYLINE_UI,
                crate::sessions::toolsets::G_VANYLINE_ARTIFACTS,
                crate::sessions::toolsets::G_VANYLINE_SPECDD,
                crate::sessions::toolsets::G_VANYLINE_WORKFLOWS,
                crate::sessions::toolsets::G_VANYLINE_TODO,
                crate::sessions::toolsets::G_VANYLINE_DELEGATE,
            ],
            "la sandbox du projet avec liste nomme `G_delegate` en plus des autres toolsets"
        );
        // Sandbox du projet sans ligne : le défaut `["G_validator"]` nomme `G_delegate`, et
        // comme le contexte liste `G_sandbox` et la liste contient `G_validator`, `G_review`
        // est nommé aussi.
        let sandbox_sans_ligne = host
            .resolve_context(&h_sandbox_id("ana", "sans-web"), &caller)
            .await
            .expect("la résolution réussit")
            .expect("le contexte de la sandbox se rend");
        assert_eq!(
            sandbox_sans_ligne.toolset_names(),
            [
                crate::sessions::toolsets::G_VANYLINE_RESOURCES,
                crate::sessions::toolsets::G_VANYLINE_SANDBOX,
                crate::sessions::toolsets::G_VANYLINE_UI,
                crate::sessions::toolsets::G_VANYLINE_ARTIFACTS,
                crate::sessions::toolsets::G_VANYLINE_SPECDD,
                crate::sessions::toolsets::G_VANYLINE_WORKFLOWS,
                crate::sessions::toolsets::G_VANYLINE_TODO,
                crate::sessions::toolsets::G_VANYLINE_DELEGATE,
                crate::sessions::toolsets::G_VANYLINE_REVIEW,
            ],
            "la sandbox du projet sans ligne nomme `G_delegate` et `G_review` (défaut)"
        );
        let sandbox_sans_liste = host
            .resolve_context(&h_sandbox_id("ana", "vide-web"), &caller)
            .await
            .expect("la résolution réussit")
            .expect("le contexte de la sandbox se rend");
        assert_eq!(
            sandbox_sans_liste.toolset_names(),
            [
                crate::sessions::toolsets::G_VANYLINE_RESOURCES,
                crate::sessions::toolsets::G_VANYLINE_SANDBOX,
                crate::sessions::toolsets::G_VANYLINE_UI,
                crate::sessions::toolsets::G_VANYLINE_ARTIFACTS,
                crate::sessions::toolsets::G_VANYLINE_SPECDD,
                crate::sessions::toolsets::G_VANYLINE_WORKFLOWS,
                crate::sessions::toolsets::G_VANYLINE_TODO,
            ],
            "la sandbox du projet sans liste ne nomme pas `G_delegate`"
        );
    }

    /// Tâche `0.2.0` (`host.sdd`) : run réel — l'agent principal d'une session du projet
    /// dont la liste nomme un sous-agent délègue DEPUIS LA LISTE (le toolset `G_delegate`
    /// est nommé, le module `delegate` est monté, aucun avis « toolset omitted »), puis
    /// VERS UNE SANDBOX désignée du projet ; la session du projet sans liste n'a aucun
    /// avis « toolset omitted » (le contexte ne nomme pas `G_delegate`).
    ///
    /// Scenario « chaque fonction de `G_delegate` atteint le module » (`toolsets.sdd`,
    /// `G_delegate` 0.2.0) : chaque fonction publiée s'exécute par le toolset sans
    /// « function not found » (`agents`, `start` aux deux arités, `wait`, `status`,
    /// `capacity`, `cancel`), et le run avec cible travaille sur le contexte de cette
    /// sandbox et non sur celui de la conversation — vérifié par les connexions au
    /// serveur MCP factice : le rôle MCP `sandbox` du contexte de la cible ne se monte
    /// que si la cible atteint le module `delegate`.
    // Un seul Scenario (`host.sdd`, tâche `0.2.0`) : semis, assemblage, délégation depuis
    // la liste et vers la cible sandbox dans un seul flux — le découper masquerait la
    // couverture du Scenario (précédent `la_delegation_interactive_est_cablee` de `./mod.rs`).
    #[allow(clippy::too_many_lines)]
    #[tokio::test(flavor = "multi_thread")]
    async fn un_run_reel_delegue_depuis_la_liste_puis_vers_une_sandbox() {
        use lymaille::{CancelHandle, Redactor, RunEnv, RunStatus, Scratchpad, SystemClock};
        use miryad_core::lymaille::Identity;
        use miryad_core::lymaille::interactive::assemble::assemble_session;

        miryad_core::lymaille::install_crypto_provider();
        let db = real_db().await;
        crate::sessions::catalog::ensure_catalog(&db)
            .await
            .expect("catalogue et toolsets publiés");
        let ana = miryad_core::users::resolve_user(&db, "sub-ana", None)
            .await
            .expect("compte d'Ana créé");
        owner_links::ActiveModel {
            id: NotSet,
            user_id: Set(ana.id),
            k8s_owner_name: Set(Some("ana".to_string())),
        }
        .insert(&db)
        .await
        .expect("lien d'owner posé");

        let fournisseur = crate::sessions::tests::FournisseurScripte::demarrer().await;
        crate::sessions::tests::poser_agents_delegation(&db).await;
        crate::sessions::tests::semer_profil_sur_fournisseur(&db, fournisseur.adresse()).await;
        poser_ligne_subagents(&db, ana.id, "p", &["relecteur"]).await;
        poser_ligne_subagents(&db, ana.id, "vide", &[]).await;

        // Gateway : les projets `p` (liste) et `vide` (liste vide) ; la sandbox `web` du
        // projet `p` — la cible désignée de la délégation (`delegation_targets`). L'URL
        // MCP accordée au rôle `sandbox` de la cible est le endpoint local du faux
        // serveur MCP : le montage du run réel se connecte pour réel (`mcp_mount`). Le
        // jeton est non expiré — `resolve_role` (miryad-core) refuse un `Granted` expiré
        // avant toute connexion ; le jeton par défaut de la fixture (2026-11-12, asserté
        // par `utilisateur_lie_obtient_le_grant_sandbox`) est dans le passé.
        let mcp = crate::sessions::tests::ServeurMcpFactice::demarrer().await;
        let mut etat_gateway = GatewayState {
            mcp_url: Ok(mcp.adresse().to_string()),
            token: Ok(OwnerToken {
                token: "jwt-du-sa-d-ana".to_string(),
                expires_at: Utc.with_ymd_and_hms(2099, 1, 1, 0, 0, 0).unwrap(),
            }),
            ..Default::default()
        };
        etat_gateway
            .projects
            .insert(("ana".to_string(), "p".to_string()));
        etat_gateway
            .projects
            .insert(("ana".to_string(), "vide".to_string()));
        etat_gateway
            .sandboxes
            .insert(("ana".to_string(), "web".to_string()), "p".to_string());
        let hote: miryad_core::lymaille::SharedHost = Arc::new(VnlLymailleHost::new(
            db.clone(),
            Arc::new(FakeGateway(Arc::new(Mutex::new(etat_gateway)))),
        ));

        // Dépendances montées comme en production (`mod.sdd`) : la table de délégation (le
        // module `delegate` ne monte que par elle) et les modules d'hôte des écrans — sans
        // eux `G_ui`, `G_workflows` et `G_feeds` nommés par le contexte `H_` seraient omis
        // à l'assemblage.
        let assemble = crate::sessions::deps_assemblage_des_sessions(
            Some(Arc::clone(&hote)),
            db.clone(),
            Some(crate::sessions::tests::etat_de_test(db.clone())),
            None,
        )
        .expect("les dépendances d'assemblage se montent");
        let caller: miryad_core::lymaille::CallerPrincipal = Identity::new(db.clone())
            .resolve("sub-ana")
            .await
            .expect("principal relu");

        // Phase 1 — session du projet `p` (liste nommant `relecteur`) : la liste du projet
        // est celle des sous-agents delegables, et le run délégué aboutit.
        let session = lymaille::SessionId::new("s-delegation-liste")
            .expect("l'identifiant de session est valide");
        crate::sessions::tests::poser_etat_session(&db, &session, &h_project_id("p")).await;
        let assembled = assemble_session(
            &assemble,
            &caller,
            lymaille::SessionKind::Work,
            "dev",
            &session,
            None,
            None,
        )
        .await
        .expect("la session Work s'assemble");
        assert!(
            !assembled
                .notices()
                .iter()
                .any(|avis| avis.contains("toolset omitted")),
            "aucun avis « toolset omitted » — `G_delegate` est monté, avis : {:?}",
            assembled.notices()
        );

        let pad = Scratchpad::new(assembled.engine());
        let clock = SystemClock::new();
        let redactor = Redactor::default();
        let env = RunEnv::new("dev", &redactor, &clock);

        let liste = pad
            .run("G_delegate::agents()", &CancelHandle::new(), &env)
            .await;
        assert!(
            matches!(liste.status(), RunStatus::Ok),
            "`G_delegate::agents` répond : {:?}",
            liste.status()
        );
        assert!(
            liste.text().contains("relecteur"),
            "la liste du projet porte le sous-agent : {}",
            liste.text()
        );

        // Délégation depuis la liste, sans cible : le run aboutit avec le fournisseur
        // scripté (`result::submit` conclut le collecteur).
        let lance = pad
            .run(
                "G_delegate::start(\"relecteur\", \"inspecter la chose\")",
                &CancelHandle::new(),
                &env,
            )
            .await;
        assert!(
            matches!(lance.status(), RunStatus::Ok),
            "`G_delegate::start` lance le run : {:?}",
            lance.status()
        );
        let run = lance.text().trim().to_string();
        assert!(!run.is_empty(), "`start` rend l'identifiant du run");
        let bilan = tokio::time::timeout(
            std::time::Duration::from_secs(30),
            pad.run(
                &format!("G_delegate::wait(\"{run}\")"),
                &CancelHandle::new(),
                &env,
            ),
        )
        .await
        .expect("le run aboutit dans le délai");
        assert!(
            matches!(bilan.status(), RunStatus::Ok),
            "le résultat se lit : {:?}",
            bilan.status()
        );
        assert!(
            bilan.text().contains("valid") && bilan.text().contains("rapport-delegation"),
            "le run aboutit avec le fournisseur scripté et le rapport soumis : {}",
            bilan.text()
        );

        // `status` et `capacity` passent par le toolset (Scenario « chaque fonction de
        // G_delegate atteint le module », `toolsets.sdd`) : une fonction rhai qui
        // appellerait un nom inexistant du module échouerait ici (« function not
        // found »), pas seulement à l'assemblage.
        let etat = pad
            .run(
                &format!("G_delegate::status(\"{run}\")"),
                &CancelHandle::new(),
                &env,
            )
            .await;
        assert!(
            matches!(etat.status(), RunStatus::Ok) && etat.text().contains("valid"),
            "`G_delegate::status` lit le run conclu : {:?}",
            etat.status()
        );
        let capacite = pad
            .run("G_delegate::capacity()", &CancelHandle::new(), &env)
            .await;
        assert!(
            matches!(capacite.status(), RunStatus::Ok),
            "`G_delegate::capacity` répond : {:?}",
            capacite.status()
        );

        // Phase 2 — même session, cible sandbox désignée (`web`, du projet `p`) : le run
        // mène sur le contexte de la cible et aboutit.
        // Le décompte des connexions au serveur MCP factice avant le run ciblé : le
        // contexte de la conversation (le projet `p`) n'a aucun rôle MCP, donc le run
        // sans cible n'a rien connecté.
        let connexions_avant = mcp.connexions();
        assert_eq!(
            connexions_avant, 0,
            "le run sans cible n'a monté aucun rôle MCP : le contexte de la conversation n'en porte pas"
        );
        let lancee = pad
            .run(
                "G_delegate::start(\"relecteur\", \"inspecter sur la sandbox\", \"web\")",
                &CancelHandle::new(),
                &env,
            )
            .await;
        assert!(
            matches!(lancee.status(), RunStatus::Ok),
            "`G_delegate::start` avec la cible `web` lance le run : {:?}",
            lancee.status()
        );
        let run_cible = lancee.text().trim().to_string();
        let bilan_cible = tokio::time::timeout(
            std::time::Duration::from_secs(30),
            pad.run(
                &format!("G_delegate::wait(\"{run_cible}\")"),
                &CancelHandle::new(),
                &env,
            ),
        )
        .await
        .expect("le run ciblé aboutit dans le délai");
        assert!(
            matches!(bilan_cible.status(), RunStatus::Ok),
            "le résultat du run ciblé se lit : {:?}",
            bilan_cible.status()
        );
        assert!(
            bilan_cible.text().contains("valid")
                && bilan_cible.text().contains("rapport-delegation"),
            "le run sur la sandbox désignée aboutit : {}",
            bilan_cible.text()
        );

        // Le run avec cible travaille sur le contexte de la sandbox cible et non sur
        // celui de la conversation (Scenario « chaque fonction de G_delegate atteint
        // le module », `toolsets.sdd`) : le rôle MCP `sandbox` du contexte de la
        // cible est monté à l'assemblage du run, et le connecteur s'ouvre sur le
        // serveur factice. Si `start(nom, texte, cible)` perdait la cible, le run
        // s'assemblerait sur le contexte de la conversation (aucun rôle MCP, aucune
        // connexion) et ce décompte ne bougerait pas.
        assert!(
            mcp.connexions() > connexions_avant,
            "le run avec cible travaille sur le contexte de la sandbox `web` : son rôle MCP est monté — {} connexions au serveur factice (avant : {})",
            mcp.connexions(),
            connexions_avant
        );

        // `cancel` passe par le toolset (même Scenario) : le run ciblé a déjà conclu,
        // l'annulation d'un run conclu est acceptée sans erreur.
        let annule = pad
            .run(
                &format!("G_delegate::cancel(\"{run_cible}\")"),
                &CancelHandle::new(),
                &env,
            )
            .await;
        assert!(
            matches!(annule.status(), RunStatus::Ok),
            "`G_delegate::cancel` est accepté : {:?}",
            annule.status()
        );

        // Phase 3 — session du projet `vide` (liste vide) : le contexte ne nomme pas
        // `G_delegate`, donc aucun avis « toolset omitted ».
        let session_vide = lymaille::SessionId::new("s-delegation-vide")
            .expect("l'identifiant de session est valide");
        crate::sessions::tests::poser_etat_session(&db, &session_vide, &h_project_id("vide")).await;
        let assemble_vide = assemble_session(
            &assemble,
            &caller,
            lymaille::SessionKind::Work,
            "dev",
            &session_vide,
            None,
            None,
        )
        .await
        .expect("la session du projet vide s'assemble");
        assert!(
            !assemble_vide
                .notices()
                .iter()
                .any(|avis| avis.contains("toolset omitted")),
            "le projet sans liste n'a aucun avis « toolset omitted » : {:?}",
            assemble_vide.notices()
        );
    }

    /// Scenario « un sous-agent sans restriction de toolsets démarre » (`toolsets.sdd`,
    /// 0.2.0, miryad-core 0.11.1) : un sous-agent réglé par défaut (aucune restriction)
    /// lancé par `G_delegate` depuis une conversation de projet puis vers une sandbox
    /// désignée — les deux runs aboutissent ; les toolsets qu'un sous-agent ne peut pas
    /// monter (délégation, écrans) sont écartés avec un avis « toolset omitted » (le
    /// premier message de la tâche du fournisseur scripté le porte), les autres lui sont
    /// donnés (les versions des toolsets retenus, dans l'état de session dérivé du run).
    ///
    /// Diffère du run réel à restriction vide
    /// (`un_run_reel_delegue_depuis_la_liste_puis_vers_une_sandbox`) : sans restriction,
    /// le sous-agent sélectionne la liste du contexte — un toolset dont une dépendance
    /// est absente du registre du run délégué est écarté AVEC UN AVIS (miryad-core
    /// 0.11.1) au lieu de faire échouer le run (« unknown module »).
    // Un seul Scenario (`toolsets.sdd`) : les deux délégations dans un seul flux — le
    // découper masquerait la couverture (précédent `un_run_reel_delegue_depuis_la_liste_puis_vers_une_sandbox`).
    #[allow(clippy::too_many_lines)]
    #[tokio::test(flavor = "multi_thread")]
    async fn un_sous_agent_sans_restriction_de_toolsets_demarre() {
        use lymaille::{CancelHandle, Redactor, RunEnv, RunStatus, Scratchpad, SystemClock};
        use miryad_core::lymaille::Identity;
        use miryad_core::lymaille::interactive::assemble::assemble_session;

        miryad_core::lymaille::install_crypto_provider();
        let db = real_db().await;
        crate::sessions::catalog::ensure_catalog(&db)
            .await
            .expect("catalogue et toolsets publiés");
        let ana = miryad_core::users::resolve_user(&db, "sub-ana", None)
            .await
            .expect("compte d'Ana créé");
        owner_links::ActiveModel {
            id: NotSet,
            user_id: Set(ana.id),
            k8s_owner_name: Set(Some("ana".to_string())),
        }
        .insert(&db)
        .await
        .expect("lien d'owner posé");

        let fournisseur = crate::sessions::tests::FournisseurScripte::demarrer().await;
        crate::sessions::tests::poser_agents_delegation_sans_restriction(&db).await;
        crate::sessions::tests::semer_profil_sur_fournisseur(&db, fournisseur.adresse()).await;
        poser_ligne_subagents(&db, ana.id, "p", &["relecteur"]).await;

        // Même gateway que le run réel de la liste du projet : le projet `p` (liste nommant
        // `relecteur`), la sandbox `web` du projet `p` — la cible désignée —, le endpoint
        // MCP factice accordé au rôle `sandbox` de la cible, jeton non expiré (`resolve_role`
        // refuse un `Granted` expiré avant toute connexion).
        let mcp = crate::sessions::tests::ServeurMcpFactice::demarrer().await;
        let mut etat_gateway = GatewayState {
            mcp_url: Ok(mcp.adresse().to_string()),
            token: Ok(OwnerToken {
                token: "jwt-du-sa-d-ana".to_string(),
                expires_at: Utc.with_ymd_and_hms(2099, 1, 1, 0, 0, 0).unwrap(),
            }),
            ..Default::default()
        };
        etat_gateway
            .projects
            .insert(("ana".to_string(), "p".to_string()));
        etat_gateway
            .sandboxes
            .insert(("ana".to_string(), "web".to_string()), "p".to_string());
        let hote: miryad_core::lymaille::SharedHost = Arc::new(VnlLymailleHost::new(
            db.clone(),
            Arc::new(FakeGateway(Arc::new(Mutex::new(etat_gateway)))),
        ));

        // Dépendances montées comme en production (`mod.sdd`) : la table de délégation (le
        // module `delegate` ne monte que par elle) et les modules d'hôte des écrans — sans
        // eux `G_ui`, `G_workflows` et `G_feeds` nommés par le contexte `H_` seraient omis
        // à l'assemblage de la session.
        let assemble = crate::sessions::deps_assemblage_des_sessions(
            Some(Arc::clone(&hote)),
            db.clone(),
            Some(crate::sessions::tests::etat_de_test(db.clone())),
            None,
        )
        .expect("les dépendances d'assemblage se montent");
        let caller: miryad_core::lymaille::CallerPrincipal = Identity::new(db.clone())
            .resolve("sub-ana")
            .await
            .expect("principal relu");

        // Phase 1 — conversation de projet : la session s'assemble (`G_delegate` monté,
        // aucun avis pour la session), puis le sous-agent SANS restriction est lancé sans
        // cible : il partage le contexte de la conversation.
        let session = lymaille::SessionId::new("s-delegation-sans-restriction")
            .expect("l'identifiant de session est valide");
        crate::sessions::tests::poser_etat_session(&db, &session, &h_project_id("p")).await;
        let assembled = assemble_session(
            &assemble,
            &caller,
            lymaille::SessionKind::Work,
            "dev",
            &session,
            None,
            None,
        )
        .await
        .expect("la session Work s'assemble");
        assert!(
            !assembled
                .notices()
                .iter()
                .any(|avis| avis.contains("toolset omitted")),
            "la session du projet n'a aucun avis « toolset omitted » : {:?}",
            assembled.notices()
        );

        let pad = Scratchpad::new(assembled.engine());
        let clock = SystemClock::new();
        let redactor = Redactor::default();
        let env = RunEnv::new("dev", &redactor, &clock);

        let lance = pad
            .run(
                "G_delegate::start(\"relecteur\", \"inspecter la chose\")",
                &CancelHandle::new(),
                &env,
            )
            .await;
        assert!(
            matches!(lance.status(), RunStatus::Ok),
            "`G_delegate::start` lance le run du sous-agent sans restriction : {:?}",
            lance.status()
        );
        let run = lance.text().trim().to_string();
        assert!(!run.is_empty(), "`start` rend l'identifiant du run");
        let bilan = tokio::time::timeout(
            std::time::Duration::from_secs(30),
            pad.run(
                &format!("G_delegate::wait(\"{run}\")"),
                &CancelHandle::new(),
                &env,
            ),
        )
        .await
        .expect("le run sans cible aboutit dans le délai");
        assert!(
            matches!(bilan.status(), RunStatus::Ok),
            "le résultat se lit : {:?}",
            bilan.status()
        );
        assert!(
            bilan.text().contains("valid") && bilan.text().contains("rapport-delegation"),
            "le run aboutit avec le fournisseur scripté et le rapport soumis : {}",
            bilan.text()
        );

        // Les toolsets que le sous-agent ne peut pas monter sont écartés AVEC UN AVIS : la
        // tâche ouverte au run porte « toolset omitted » — la délégation et les écrans (et
        // les autres modules d'hôte que le run délégué ne monte pas).
        let corps = fournisseur.corps();
        assert_eq!(
            corps.len(),
            1,
            "une seule requête d'inférence pour le run sans cible : {}",
            corps.len()
        );
        assert!(
            corps[0].contains("toolset omitted"),
            "la tâche du sous-agent s'ouvre sur l'avis « toolset omitted »"
        );
        for ecarte in ["G_delegate", "G_ui"] {
            assert!(
                corps[0].contains(ecarte),
                "l'avis nomme le toolset écarté {ecarte} (délégation, écrans)"
            );
        }

        // Les autres lui sont donnés : l'état de session du run (dérivé `<parent>-<run>`)
        // porte les versions des toolsets retenus à l'assemblage — ceux que le sous-agent
        // peut monter, jamais les écartés.
        let versions = versions_du_run(&db, session.as_str(), &run).await;
        assert!(
            versions.contains_key(crate::sessions::toolsets::G_VANYLINE_RESOURCES)
                && versions.contains_key(crate::sessions::toolsets::G_VANYLINE_SPECDD),
            "les toolsets que le sous-agent peut monter lui sont donnés : {versions:?}"
        );
        for ecarte in [
            crate::sessions::toolsets::G_VANYLINE_DELEGATE,
            crate::sessions::toolsets::G_VANYLINE_UI,
            crate::sessions::toolsets::G_VANYLINE_ARTIFACTS,
            crate::sessions::toolsets::G_VANYLINE_WORKFLOWS,
            crate::sessions::toolsets::G_VANYLINE_FEEDS,
        ] {
            assert!(
                !versions.contains_key(ecarte),
                "le toolset écarté {ecarte} n'est pas donné au sous-agent : {versions:?}"
            );
        }

        // Phase 2 — vers une sandbox désignée (`web`, du projet `p`) : le sous-agent sans
        // restriction démarre là aussi ; le run mène sur le contexte de la cible. Le
        // décompte des connexions au serveur MCP factice avant le run ciblé : le contexte
        // de la conversation (le projet `p`) n'a aucun rôle MCP.
        let connexions_avant = mcp.connexions();
        assert_eq!(
            connexions_avant, 0,
            "le run sans cible n'a monté aucun rôle MCP : le contexte de la conversation n'en porte pas"
        );
        let lancee = pad
            .run(
                "G_delegate::start(\"relecteur\", \"inspecter sur la sandbox\", \"web\")",
                &CancelHandle::new(),
                &env,
            )
            .await;
        assert!(
            matches!(lancee.status(), RunStatus::Ok),
            "`G_delegate::start` avec la cible `web` lance le run : {:?}",
            lancee.status()
        );
        let run_cible = lancee.text().trim().to_string();
        let bilan_cible = tokio::time::timeout(
            std::time::Duration::from_secs(30),
            pad.run(
                &format!("G_delegate::wait(\"{run_cible}\")"),
                &CancelHandle::new(),
                &env,
            ),
        )
        .await
        .expect("le run ciblé aboutit dans le délai");
        assert!(
            matches!(bilan_cible.status(), RunStatus::Ok),
            "le résultat du run ciblé se lit : {:?}",
            bilan_cible.status()
        );
        assert!(
            bilan_cible.text().contains("valid")
                && bilan_cible.text().contains("rapport-delegation"),
            "le run sur la sandbox désignée aboutit : {}",
            bilan_cible.text()
        );

        // Même écart avec avis vers la cible : la deuxième requête porte « toolset
        // omitted » — la délégation et les écrans sont écartés du contexte de la sandbox
        // aussi.
        let corps = fournisseur.corps();
        assert_eq!(
            corps.len(),
            2,
            "deux requêtes d'inférence, une par run : {}",
            corps.len()
        );
        assert!(
            corps[1].contains("toolset omitted"),
            "la tâche du run ciblé s'ouvre sur l'avis « toolset omitted »"
        );

        // Le run avec cible travaille sur le contexte de la sandbox `web` : son rôle MCP
        // est monté à l'assemblage du run et le connecteur s'ouvre sur le serveur factice.
        assert!(
            mcp.connexions() > connexions_avant,
            "le run avec cible travaille sur le contexte de la sandbox `web` : son rôle MCP est monté — {} connexions au serveur factice (avant : {})",
            mcp.connexions(),
            connexions_avant
        );

        // Les autres lui sont donnés — en contexte cible, le toolset de la sandbox y est :
        // sa dépendance `sandbox` est satisfaite par le rôle MCP monté.
        let versions = versions_du_run(&db, session.as_str(), &run_cible).await;
        assert!(
            versions.contains_key(crate::sessions::toolsets::G_VANYLINE_SANDBOX)
                && versions.contains_key(crate::sessions::toolsets::G_VANYLINE_RESOURCES),
            "en contexte cible, le toolset de la sandbox est donné : {versions:?}"
        );
        for ecarte in [
            crate::sessions::toolsets::G_VANYLINE_DELEGATE,
            crate::sessions::toolsets::G_VANYLINE_UI,
        ] {
            assert!(
                !versions.contains_key(ecarte),
                "le toolset écarté {ecarte} n'est pas donné au sous-agent ciblé : {versions:?}"
            );
        }
    }

    /// L'état de session d'un run délégué et les versions des toolsets qu'il a retenus à
    /// l'assemblage (ceux écartés n'y figurent pas). L'identifiant de session du run dérive
    /// du parent de REGISTRE du pilote (`<session>-<uuid>`, neuf par pilote — miryad-core),
    /// puis du run (`<parent de registre>-<run>`, `session_of` de `lymaille`) : le uuid est
    /// inconnu d'ici, on retrouve la ligne par motif dans la table des sessions (clé
    /// `(subject, session_id)`) puis on charge l'état typé. La ligne absente ou une panne
    /// échouent le test : la fixture a posé le run.
    async fn versions_du_run(
        db: &sea_orm::DatabaseConnection,
        parent: &str,
        run: &str,
    ) -> std::collections::BTreeMap<String, String> {
        use lymaille::SessionStore as _;
        let motif = format!("{parent}-%-{run}");
        let lignes = db
            .query_all_raw(sea_orm::Statement::from_sql_and_values(
                sea_orm::DatabaseBackend::Sqlite,
                "SELECT session_id FROM miryad_lymaille_sessions WHERE subject = ? AND session_id LIKE ?",
                [
                    sea_orm::Value::from("sub-ana".to_string()),
                    sea_orm::Value::from(motif.clone()),
                ],
            ))
            .await
            .expect("la table des sessions se lit");
        assert_eq!(
            lignes.len(),
            1,
            "une seule session de run sous le motif {motif} : {} lignes",
            lignes.len()
        );
        let identifiant = lymaille::SessionId::new(
            lignes[0]
                .try_get::<String>("", "session_id")
                .expect("la colonne session_id se lit"),
        )
        .expect("l'identifiant de session du run se relit");
        let stores = miryad_core::lymaille::LymailleStores::new(db.clone(), "sub-ana");
        stores
            .sessions()
            .load(&identifiant)
            .await
            .expect("l'état de session du run se lit")
            .expect("l'état de session du run est posé")
            .toolset_versions()
            .clone()
    }

    /// `Must` (`host.sdd`, `FR-28` — lecture élargie, tracée au rapport) : une lecture en
    /// panne PENDANT le filtrage d'utilisabilité compte « lecture en panne » : `None` +
    /// trace `VNL-APP-SES-117` SANS CONTENU, comme une panne de lecture de la ligne.
    /// Test synchrone à runtime injecté pour capturer les traces (`with_default`
    /// synchrone, motif de `../api/projects.rs`).
    #[test]
    fn la_panne_de_filtrage_d_utilisabilite_rend_none_117() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime de test");
        let ((), lignes) = super::test_support::capture_logs(|| {
            runtime.block_on(async {
                let (host, _state, ids, db) = host_with(&[("sub-ana", "ana")], |_| {}).await;
                let ana = *ids.get("sub-ana").expect("Ana dans les fixtures");
                poser_sous_agent_prive(&db, ana, "relecteur").await;
                poser_ligne_subagents(&db, ana, "p", &["relecteur"]).await;
                // La table des agents privés devient illisible : la lecture du filtrage
                // échoue.
                db.execute_raw(sea_orm::Statement::from_string(
                    sea_orm::DatabaseBackend::Sqlite,
                    "DROP TABLE miryad_lymaille_agents".to_string(),
                ))
                .await
                .expect("la table est supprimée");

                assert_eq!(
                    host.delegation_subagents(&h_project_id("p"), &caller_for(&ids, "sub-ana"))
                        .await
                        .expect("une lecture en panne ne fait pas échouer la résolution"),
                    None,
                    "panne de lecture du filtrage : None, la définition de l'agent s'applique"
                );
            });
        });
        let texte = lignes.join("\n");
        assert!(
            texte.contains("VNL-APP-SES-117"),
            "la panne de lecture du filtrage est journalisée VNL-APP-SES-117 : {texte}"
        );
        assert!(
            !texte.contains("no such table"),
            "la trace ne cite pas l'erreur : {texte}"
        );
    }

    /// `Must` (`host.sdd`, `FR-28`) : la lecture en panne de la ligne rend `None` et est
    /// tracée `VNL-APP-SES-117` SANS CONTENU — ni le projet, ni l'Owner, ni l'erreur
    /// (base mock : une file vide rejette la première lecture). Test synchrone à runtime
    /// injecté pour capturer les traces.
    #[test]
    fn trace_117_de_la_lecture_en_panne_sans_contenu() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime de test");
        let ((), lignes) = super::test_support::capture_logs(|| {
            runtime.block_on(async {
                let db = sea_orm::MockDatabase::new(sea_orm::DbBackend::Sqlite).into_connection();
                let state = Arc::new(Mutex::new(GatewayState::default()));
                let host = VnlLymailleHost::new(db, Arc::new(FakeGateway(Arc::clone(&state))));
                let caller = CallerPrincipal {
                    user_id: 42,
                    subject: "inconnu".to_string(),
                    is_admin: false,
                };
                assert_eq!(
                    host.delegation_subagents(&h_project_id("projet-censee-fuiter"), &caller)
                        .await
                        .expect("une lecture en panne ne fait pas échouer la résolution"),
                    None,
                    "lecture en panne : None, la définition de l'agent s'applique"
                );
            });
        });
        let texte = lignes.join("\n");
        assert!(
            texte.contains("VNL-APP-SES-117"),
            "la lecture en panne de delegation_subagents est journalisée VNL-APP-SES-117 : {texte}"
        );
        assert!(
            !texte.contains("projet-censee-fuiter"),
            "la trace ne cite pas le projet : {texte}"
        );
        assert!(
            !texte.contains("buffer is empty"),
            "la trace ne cite pas l'erreur : {texte}"
        );
    }

    /// `Must` (`host.sdd`, `FR-23`) : la lecture en panne du lien d'Owner rend un vec vide
    /// et est tracée `VNL-APP-SES-118` SANS CONTENU — `VNL-APP-SES-101` reste propre à la
    /// lecture du lien elle-même (base mock : une file vide rejette la première lecture).
    /// Test synchrone à runtime injecté pour capturer les traces.
    #[test]
    fn trace_118_de_la_panne_de_lecture_du_lien_sans_contenu() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime de test");
        let ((), lignes) = super::test_support::capture_logs(|| {
            runtime.block_on(async {
                let db = sea_orm::MockDatabase::new(sea_orm::DbBackend::Sqlite).into_connection();
                let state = Arc::new(Mutex::new(GatewayState::default()));
                let host = VnlLymailleHost::new(db, Arc::new(FakeGateway(Arc::clone(&state))));
                let caller = CallerPrincipal {
                    user_id: 42,
                    subject: "inconnu".to_string(),
                    is_admin: false,
                };
                assert!(
                    host.delegation_targets(&h_project_id("projet-censee-fuiter"), &caller)
                        .await
                        .expect("une lecture en panne ne fait pas échouer la résolution")
                        .is_empty(),
                    "panne de lecture du lien : vec vide, aucune désignation possible"
                );
            });
        });
        let texte = lignes.join("\n");
        assert!(
            texte.contains("VNL-APP-SES-118"),
            "la panne de lecture du lien est journalisée VNL-APP-SES-118 : {texte}"
        );
        // Les lignes `VNL-APP-SES-118` sont SANS CONTENU : ni le projet, ni l'erreur.
        // (`VNL-APP-SES-101`, tracé par la lecture du lien elle-même, porte sa cause sous
        // son propre contrat — il n'est pas filtré ici.)
        let traces: Vec<&String> = lignes
            .iter()
            .filter(|ligne| ligne.contains("VNL-APP-SES-118"))
            .collect();
        assert!(!traces.is_empty());
        for ligne in traces {
            assert!(
                !ligne.contains("projet-censee-fuiter"),
                "la trace ne cite pas le projet : {ligne}"
            );
            assert!(
                !ligne.contains("buffer is empty"),
                "la trace ne cite pas l'erreur : {ligne}"
            );
        }
    }

    /// `Must` (`host.sdd`, `FR-23`) : la liste illisible (panne interne du gateway sur
    /// l'énumération) rend un vec vide et est tracée `VNL-APP-SES-118` SANS CONTENU — ni le
    /// projet, ni l'Owner, ni l'erreur. Test synchrone à runtime injecté pour capturer les
    /// traces.
    #[test]
    fn trace_118_de_la_liste_illisible_sans_contenu() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime de test");
        let ((), lignes) = super::test_support::capture_logs(|| {
            runtime.block_on(async {
                let (host, _state, ids, _db) = host_with(&[("sub-ana", "ana")], |g| {
                    g.sandboxes.insert(
                        ("ana".to_string(), "web".to_string()),
                        "projet-censee-fuiter".to_string(),
                    );
                    g.sandboxes_panne = Some(HostGatewayError::Internal);
                })
                .await;
                assert!(
                    host.delegation_targets(
                        &h_project_id("projet-censee-fuiter"),
                        &caller_for(&ids, "sub-ana")
                    )
                    .await
                    .expect("une liste illisible ne fait pas échouer la résolution")
                    .is_empty(),
                    "liste illisible : vec vide, aucune désignation possible"
                );
            });
        });
        let texte = lignes.join("\n");
        assert!(
            texte.contains("VNL-APP-SES-118"),
            "la liste illisible est journalisée VNL-APP-SES-118 : {texte}"
        );
        assert!(
            !texte.contains("projet-censee-fuiter"),
            "la trace ne cite pas le projet : {texte}"
        );
        assert!(
            !texte.contains("ana"),
            "la trace ne cite pas l'Owner : {texte}"
        );
    }
}
