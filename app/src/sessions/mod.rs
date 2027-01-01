//! Sessions lymaille de l'app : hébergement des sessions par miryad-core — contrat :
//! `mod.sdd`. L'hôte vit dans ./host.rs, le catalogue dans ./catalog.rs, les événements dans
//! ./events.rs ; ce fichier porte le MONTAGE : l'unique hôte fourni à miryad-core, le
//! `SessionManager` et les routes de conversation sous `/api/v1/lymaille`, et le refus fermé
//! sans hôte (`FR-1`).

mod artifacts_module;
pub(crate) mod catalog;
mod choices_module;
mod domain_module;
#[allow(dead_code)]
// `publish_host`/`HostEvent` : aucun publieur branché avant la Solution `app/ui-actions`
// (`./events.sdd` `Tasks`) — le montage B9 branche l'hôte et le catalogue, pas les
// événements — tooling.sdd
mod events;
// `pub(crate)` : le nom du module (`FEEDS_MODULE`) est consommé par le Scenario de
// `../embedding.rs` (« les agents cherchent par le sens ») — `embedding.sdd` `Must`
// « Recherche ».
pub(crate) mod feeds_module;
mod host;
mod project_module;
mod toolsets;
mod ui_module;
mod workflows_module;

/// Formes des identifiants de contexte `H_…` (`./host.sdd`), consommées par `../dashboards/host.rs`.
pub(crate) use host::{h_project_id, h_sandbox_id, parse_sandbox_id};

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use axum::Router;
use sea_orm::DatabaseConnection;

use lymaille::CancelHandle;
use lymaille::SessionId;
use lymaille::SessionResult;
use lymaille::TurnGate;
use lymaille::TurnLock;
use lymaille::TurnPermit;
use miryad_core::lymaille::EventHub;
use miryad_core::lymaille::LymailleError;
use miryad_core::lymaille::SharedHost;
use miryad_core::lymaille::conversations_router;
use miryad_core::lymaille::host_module::HostModules;
use miryad_core::lymaille::interactive::assemble::AssembleDeps;
use miryad_core::lymaille::interactive::manager::{Limits, ManagerDeps, SessionManager};
use miryad_core::lymaille::resource_module::ResourceRegistry;

use vanyline_lib::k8s::VnlK8sClient;

use crate::AppState;
use crate::error::AppError;
use crate::secrets::AppSecretResolver;
use host::K8sHostGateway;
use host::VnlLymailleHost;

/// File par session du hub d'événements — le défaut conseillé par `EventHub::new` de
/// miryad-core (borné à `[16, 4096]` par la crate).
const CAPACITE_HUB: usize = 256;

/// L'unique implémentation de `LymailleHost` de l'app (`mod.sdd` `Must`, `FR-1`) : la
/// connexion de l'état miryad-core et le gateway branché sur le SLOT K8s lazy partagé avec
/// `AppState::k8s` — aucun second client, aucun second cache de jeton (`DEC-3`). Construction
/// sans I/O ni échec : la panne de l'hôte est fermée à l'usage, dans ./host.rs.
#[must_use]
pub(crate) fn lymaille_shared_host(state: &AppState) -> Arc<VnlLymailleHost> {
    lymaille_shared_host_des(
        state.auth.db.clone(),
        Arc::clone(&state.k8s),
        state.config.k8s_namespace.clone(),
    )
}

/// Même hôte, construit sur ses parties (connexion, slot K8s lazy, namespace) : le démarrage
/// (`../main.rs`) le construit AVANT l'`AppState`, qui porte le `WidgetService` partageant cet
/// hôte (`main.sdd` étape 10ter). Sans I/O ni échec.
#[must_use]
pub(crate) fn lymaille_shared_host_des(
    db: DatabaseConnection,
    k8s: Arc<tokio::sync::Mutex<Option<VnlK8sClient>>>,
    namespace: Option<String>,
) -> Arc<VnlLymailleHost> {
    Arc::new(VnlLymailleHost::new(
        db,
        Arc::new(K8sHostGateway::new(k8s, namespace)),
    ))
}

/// Les dépendances d'assemblage que miryad-core monte en production (`AssembleDeps`) :
/// l'hôte fourni (`AssembleDeps::host` est le SEUL point où miryad-core 0.4.0 accepte
/// l'hôte — `MiryadAuthState` ne porte aucun champ hôte), le registre des ressources de
/// configuration (`registre_des_sessions`, `dsd/app/sessions.md#DEC-15`), secrets par le
/// résolveur de l'app (`AppSecretResolver`, `../secrets.sdd`), modules d'hôte des écrans
/// (`ui`, `artifacts`) plus — quand l'`AppState` de l'app est fourni — les modules d'hôte
/// `domain` (`./domain_module.sdd`, tâche « Domaine » de `mod.sdd`), `workflows`
/// (`./workflows_module.sdd`, tâche « Montage ») et `project_feeds`
/// (`./feeds_module.sdd`, tâche « Montage ») dans `host_modules` : sans
/// eux l'assemblage omet `G_ui` et `G_artifacts`, que les contextes
/// `H_` nomment (`host.sdd`), `G_domain`, que `G_home` nomme
/// (`catalog.sdd`), et `G_workflows`, que les contextes `H_` nomment
/// (`host.sdd`). `state` vaut `None` chez les appelants sans domaine (registre vide
/// exigé par leurs `Must not`). `embedding` est le service d'embedding de
/// `../embedding.rs` (`Must` « Recherche » de `../embedding.sdd`) : passé à la mémoire
/// et à l'outil `skill` de la session pour la recherche sémantique, et au module d'hôte
/// `project_feeds` pour sa fonction `search` (`./feeds_module.sdd`) ; `None` (pas de
/// `pgvector`) laisse le comportement inchangé. La délégation interactive est câblée
/// (`AssembleDeps::delegation`, `dsd/app/sessions.md#DEC-21`, `Must` du `0.2.0`) : un seul
/// `DelegationSessions` au montage — [`table_delegation`], bornes de miryad-core et step de
/// sous-agent de miryad-core porté sur les mêmes dépendances que le sous-agent de workflow.
/// Séam `pub(crate)`
/// (jurisprudence `start_with`) : `lymaille_session_manager` en est le SEUL consommateur
/// en production et le test de verrou du montage l'exerce sans servir de HTTP.
///
/// # Errors
///
/// [`AppError::InternalError`] citant `VNL-APP-SES-109` quand un module d'hôte est refusé
/// au registre ou quand la table de délégation est refusée — fatalités de montage, comme la
/// publication du catalogue.
pub(crate) fn deps_assemblage_des_sessions(
    host: Option<SharedHost>,
    db: DatabaseConnection,
    state: Option<AppState>,
    embedding: Option<miryad_core::embedding::EmbeddingService>,
) -> Result<AssembleDeps, AppError> {
    let mut assemble = AssembleDeps::new(
        db,
        Arc::new(registre_des_sessions()),
        Arc::new(AppSecretResolver),
        Arc::new(EventHub::new(None, CAPACITE_HUB)),
    );
    assemble.host = host;
    assemble.host_modules = modules_hote_des_ecrans(&assemble.db, state, embedding.clone())?;
    assemble.embedding = embedding;
    assemble.delegation = Some(Arc::new(table_delegation(
        &assemble.db,
        assemble.host.clone(),
        assemble.embedding.clone(),
    )?));
    Ok(assemble)
}

/// La table de délégation câblée au montage (`mod.sdd` `Must`, `dsd/app/sessions.md#DEC-21`) :
/// un SEUL `DelegationSessions` — les bornes de miryad-core (`DelegationLimits::default()`,
/// valides par construction) et le step de sous-agent de miryad-core construit sur les
/// dépendances de `../workflow/runtime.rs` ([`crate::workflow::runtime::sous_agent_deps`] :
/// secrets par le résolveur de l'app, registre vide, l'hôte lymaille fourni et le service
/// d'embedding de `../embedding.sdd` `Must` « Recherche »). Sans elle, aucun module
/// `delegate`/`todo`/`watch` ne monte et aucune session ne délègue
/// (`AssembleDeps::delegation` vaut `None` par défaut).
///
/// # Errors
///
/// [`AppError::InternalError`] citant `VNL-APP-SES-109` quand les bornes sont refusées —
/// fatalité de montage, comme l'enregistrement d'un module d'hôte ; les bornes par défaut
/// sont valides, la branche est la défense fermée.
fn table_delegation(
    db: &DatabaseConnection,
    host: Option<SharedHost>,
    embedding: Option<miryad_core::embedding::EmbeddingService>,
) -> Result<miryad_core::lymaille::DelegationSessions, AppError> {
    let step = miryad_core::workflow::SubagentStep::new(crate::workflow::runtime::sous_agent_deps(
        db.clone(),
        host,
        embedding,
    ));
    miryad_core::lymaille::DelegationSessions::new(
        miryad_core::lymaille::DelegationLimits::default(),
        Arc::new(step),
    )
    .map_err(|cause| {
        AppError::InternalError(format!(
            "VNL-APP-SES-109: montage des sessions lymaille — table de délégation refusée: {cause}"
        ))
    })
}

/// Le registre de ressources des sessions (`mod.sdd`, tâches « Registre de ressources » et
/// 0.2.0, `dsd/app/sessions.md#DEC-15`) : les onze définitions de configuration de
/// miryad-core — dont les types de contexte PRIVÉS (`private_context_type`, ressource
/// `lymaille_context_types`, tâche 0.2.0 : l'agent de configuration les crée ; un type privé
/// ne donne aucun droit de script) —, les tableaux de bord, et les ressources de l'app
/// `project-contexts` et `project-subagents` (l'agent de configuration les écrit, `FR-27`)
/// et `project-groups` (`../db/entities/project_groups.sdd`, tâche 0.2.0 — l'agent d'accueil
/// range les projets), enregistrées en LECTURE ET ÉCRITURE (`register`) — les mêmes
/// politiques que la REST et le MCP (`resource_module` ne prend aucune décision d'accès
/// propre), donc un non-administrateur ne modifie que ce que ses droits permettent. JAMAIS
/// `app-settings`, `screen-toolsets` ni `artifacts` (`toolsets.sdd` `Must not`) ; les
/// registres de `../workflow/runtime.rs` et `../widgets/runtime.rs` restent vides
/// (`Must not` de leurs specs). Fonction pure : aucune entrée par défaut dans miryad-core,
/// l'application choisit celles qu'elle ouvre aux agents.
fn registre_des_sessions() -> ResourceRegistry {
    use miryad_core::lymaille::definitions;

    let mut registre = ResourceRegistry::new();
    registre
        .register::<definitions::agent::Entity>()
        .register::<definitions::toolset::Entity>()
        .register::<definitions::profile::Entity>()
        .register::<definitions::provider::Entity>()
        .register::<definitions::private_agent::Entity>()
        .register::<definitions::private_toolset::Entity>()
        .register::<definitions::private_context_type::Entity>()
        .register::<definitions::context_type::Entity>()
        .register::<definitions::catalog_context::Entity>()
        .register::<definitions::user_context::Entity>()
        .register::<definitions::mcp_server::Entity>()
        .register::<miryad_core::dashboards::entity::Entity>()
        .register::<crate::db::entities::project_contexts::Entity>()
        .register::<crate::db::entities::project_subagents::Entity>()
        .register::<crate::db::entities::project_groups::Entity>();
    registre
}

/// Le `SessionManager` de l'app : les dépendances d'assemblage sont montées par
/// `deps_assemblage_des_sessions` — le SEUL constructeur des deps en production (test de
/// verrou du montage : `les_deps_d_assemblage_portent_les_modules_des_ecrans`). `embedding`
/// est le service d'embedding de `../embedding.rs` (`Must` « Recherche » de
/// `../embedding.sdd`) ; `None` laisse la recherche sémantique désactivée. Séam
/// `pub(crate)` (jurisprudence `start_with`) : les Scenario d'ouverture par écran
/// l'exercent sans servir de HTTP.
///
/// # Errors
///
/// [`AppError::InternalError`] citant `VNL-APP-SES-109` quand un module d'hôte est refusé
/// au registre — fatalité de montage, comme la publication du catalogue.
pub(crate) fn lymaille_session_manager(
    host: Option<SharedHost>,
    db: DatabaseConnection,
    state: Option<AppState>,
    embedding: Option<miryad_core::embedding::EmbeddingService>,
) -> Result<SessionManager, AppError> {
    Ok(SessionManager::new(deps_du_session_manager(
        host, db, state, embedding,
    )?))
}

/// Porte de tour qui n'exclut RIEN (`mod.sdd` `Must`, mono-réplique) : chaque demande rend un
/// permis, deux demandes successives pour une même session réussissent toutes deux. Le montage
/// ne câble aucune porte de tour partagée entre répliques (`DEC-1`) — la contrainte est portée
/// par le déploiement — et la porte locale (`ManagerDeps::gate`) reste seule juge. Ce verrou ne
/// fait donc que rendre des permis, pour que le compteur de tours (`CountingTurnLock` de
/// ../metrics.rs) les compte.
#[derive(Debug)]
struct VerrouSansExclusion;

impl TurnLock for VerrouSansExclusion {
    fn try_begin(
        &self,
        session: SessionId,
    ) -> Pin<Box<dyn Future<Output = SessionResult<TurnPermit>> + Send>> {
        Box::pin(std::future::ready(Ok(TurnPermit::new(
            session,
            // Rien à relâcher : la porte n'exclut rien.
            || {},
            // Aucun bail à perdre : la porte locale reste seule juge (`DEC-1`).
            CancelHandle::new(),
        ))))
    }
}

/// Les dépendances du `SessionManager` montées par l'app (`mod.sdd`) : le montage même que
/// `lymailaille_session_manager`, exposé pour INSPECTION — le Scenario
/// `les_tours_sont_comptes` lit `turn_lock` sans construire de `SessionManager` (miryad-core
/// ne l'expose pas). Séam `pub(crate)`, comme `deps_assemblage_des_sessions`.
///
/// # Errors
///
/// [`AppError::InternalError`] citant `VNL-APP-SES-109` quand un module d'hôte est refusé
/// au registre — fatalité de montage, comme la publication du catalogue.
pub(crate) fn deps_du_session_manager(
    host: Option<SharedHost>,
    db: DatabaseConnection,
    state: Option<AppState>,
    embedding: Option<miryad_core::embedding::EmbeddingService>,
) -> Result<ManagerDeps, AppError> {
    Ok(ManagerDeps {
        assemble: deps_assemblage_des_sessions(host, db, state, embedding)?,
        gate: TurnGate::new(),
        // Uniquement le compteur de tours (`mod.sdd` `Must`) : `CountingTurnLock` de
        // ../metrics.rs sur un verrou qui accorde toujours — il ne refuse jamais.
        turn_lock: Some(Arc::new(crate::metrics::CountingTurnLock::new(Arc::new(
            VerrouSansExclusion,
        )))),
        // Aucun plafond de sessions ouvertes par utilisateur (`mod.sdd` `Must`,
        // décision du 2026-12-11) : miryad-core 0.6.0 l'a retiré de la crate
        // (sebt3/miryad-core#126, #127 livrés) — `Limits` ne porte plus que
        // `idle_ttl`. Le déchargement après 30 min d'inactivité reste.
        limits: Limits::default(),
    })
}

/// Les modules d'hôte des écrans (`ui`, `artifacts`) enregistrés dans les `host_modules`
/// des dépendances du `SessionManager` (tâches de `mod.sdd`), plus les modules d'hôte
/// `domain` (`./domain_module.sdd`), `workflows` (`./workflows_module.sdd`, tâche
/// « Montage »), `project_feeds` (`./feeds_module.sdd`, tâche « Montage »),
/// `project_sandboxes` (`./project_module.sdd`, tâche « Montage ») et `agent_choices`
/// (`./choices_module.sdd`, tâche 0.2.0) quand l'état de
/// l'app est fourni — chemin de production (`../main.rs`) : sans eux l'assemblage
/// omet `G_domain`, que `G_home` nomme (`catalog.sdd`), `G_workflows`, que les
/// contextes `H_` nomment (`host.sdd`), `G_project_sandboxes`, que le contexte
/// `H_project_` nomme (`host.sdd`, `dsd/app/sessions.md#FR-21`), et `G_agent_choices`,
/// que `G_config` et `G_home` nomment (`catalog.sdd`, Scenario « les choix d'agent à
/// l'accueil et à la configuration » 0.2.0). Sans
/// `AppState` (appelants sans domaine — registre vide exigé par leurs specs), seuls
/// `ui` et `artifacts` sont montés. `embedding` voyage jusqu'à `project_feeds` : sa
/// fonction `search` (`./feeds_module.sdd`) en a besoin (`../embedding.sdd`, `Must`
/// « Recherche ») ; sans `pgvector`, le module la rend indisponible. Les noms sont
/// valides et non réservés
/// (`./ui_module.sdd`, `./artifacts_module.sdd`, `./domain_module.sdd`,
/// `./workflows_module.sdd`, `./feeds_module.sdd`, `./project_module.sdd`,
/// `./choices_module.sdd`) :
/// l'enregistrement ne peut échouer que d'un bug de construction — propagé quand
/// même (fatalité de montage, échec fermé).
fn modules_hote_des_ecrans(
    db: &DatabaseConnection,
    state: Option<AppState>,
    embedding: Option<miryad_core::embedding::EmbeddingService>,
) -> Result<Arc<HostModules>, AppError> {
    let mut modules = HostModules::new();
    modules
        .register(Arc::new(ui_module::UiModule::new(db.clone())))
        .map_err(|cause| enregistrement_module_refuse(&cause))?;
    modules
        .register(Arc::new(artifacts_module::ArtifactsModule::new(db.clone())))
        .map_err(|cause| enregistrement_module_refuse(&cause))?;
    if let Some(state) = state {
        modules
            .register(Arc::new(domain_module::DomainModule::new(state.clone())))
            .map_err(|cause| enregistrement_module_refuse(&cause))?;
        modules
            .register(Arc::new(feeds_module::FeedsModule::new(
                state.clone(),
                embedding,
            )))
            .map_err(|cause| enregistrement_module_refuse(&cause))?;
        modules
            .register(Arc::new(project_module::ProjectSandboxesModule::new(
                state.clone(),
            )))
            .map_err(|cause| enregistrement_module_refuse(&cause))?;
        modules
            .register(Arc::new(choices_module::AgentChoicesModule::new(
                state.clone(),
            )))
            .map_err(|cause| enregistrement_module_refuse(&cause))?;
        modules
            .register(Arc::new(workflows_module::WorkflowsModule::new(state)))
            .map_err(|cause| enregistrement_module_refuse(&cause))?;
    }
    Ok(Arc::new(modules))
}

/// Refus d'enregistrement d'un module d'hôte au montage : `109` est une fatalité de
/// démarrage, jamais une réponse à une requête (`mod.sdd` `Must`).
fn enregistrement_module_refuse(cause: &LymailleError) -> AppError {
    AppError::InternalError(format!(
        "VNL-APP-SES-109: montage des sessions lymaille — enregistrement du module d'hôte refusé: {cause}"
    ))
}

/// Les routes de conversation de miryad-core (`conversations_router`, préfixe
/// `/api/v1/lymaille` FIGÉ par la crate — l'app ne sert aucune route de conversation propre
/// et ne proxy pas le SSE). Refus fermé (`FR-1`, Scenario « montage refusé sans hôte ») :
/// sans hôte fourni, AUCUNE route n'est montée et l'erreur cite `VNL-APP-SES-109` — la suite
/// des identifiants de montage après `VNL-APP-SES-101..107` (./host.rs) et `108`
/// (./catalog.rs, ./events.rs).
///
/// # Errors
///
/// [`AppError::InternalError`] citant `VNL-APP-SES-109` quand aucun hôte n'est fourni.
pub(crate) fn lymaille_router(
    host: Option<SharedHost>,
    db: DatabaseConnection,
    state: Option<AppState>,
    embedding: Option<miryad_core::embedding::EmbeddingService>,
) -> Result<Router<AppState>, AppError> {
    let Some(host) = host else {
        return Err(AppError::InternalError(
            "VNL-APP-SES-109: montage des sessions lymaille refusé — aucun hôte fourni".to_string(),
        ));
    };
    let manager = lymaille_session_manager(Some(host), db, state.clone(), embedding)?;
    let router = conversations_router::<AppState>(manager.clone());
    match state {
        Some(state) => Ok(crate::acp::relay::layer(
            router,
            crate::acp::relay::RelayState::new(manager, state),
        )),
        None => Ok(router),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::db::entities::owner_links;
    use crate::db::test_support::real_db;
    use crate::sessions::catalog::{
        G_CONFIG, G_HOME, G_VANYLINE_CONFIG, G_VANYLINE_HOME, G_VANYLINE_PROJECT,
        agent_pour_contexte, ensure_catalog,
    };
    use crate::sessions::host::{HostEntity, HostGatewayError, h_project_id, h_sandbox_id};
    use chrono::Utc;
    use sea_orm::{ActiveModelTrait, ActiveValue::NotSet, EntityTrait, Set};
    use std::collections::HashSet;
    use std::future::Future;
    use std::pin::Pin;
    use vanyline_lib::k8s::OwnerToken;

    /// Gateway factice de test : seuls les Projects existent (les contextes `H_` d'ouverture
    /// par écran) ; passe par le séam `HostGateway` (convention anti-mock `lib/src/k8s.sdd`).
    struct PorteurFactice {
        projects: HashSet<(String, String)>,
    }

    impl PorteurFactice {
        fn avec_project(owner: &str, nom: &str) -> Self {
            Self {
                projects: HashSet::from([(owner.to_string(), nom.to_string())]),
            }
        }
    }

    impl crate::sessions::host::HostGateway for PorteurFactice {
        fn sandbox_mcp_url<'a>(
            &'a self,
            _owner: &'a str,
            _name: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<String, HostGatewayError>> + Send + 'a>> {
            Box::pin(async { Ok("http://sandbox-web.ana-ns.svc:3000/mcp".to_string()) })
        }
        fn owner_token<'a>(
            &'a self,
            _owner: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<OwnerToken, HostGatewayError>> + Send + 'a>>
        {
            Box::pin(async {
                Ok(OwnerToken {
                    token: "jwt-du-sa-d-ana".to_string(),
                    expires_at: Utc::now(),
                })
            })
        }
        fn sandbox<'a>(
            &'a self,
            _owner: &'a str,
            _name: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<HostEntity, HostGatewayError>> + Send + 'a>>
        {
            Box::pin(async { Err(HostGatewayError::Refused) })
        }
        fn project<'a>(
            &'a self,
            owner: &'a str,
            name: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<HostEntity, HostGatewayError>> + Send + 'a>>
        {
            let existants = &self.projects;
            Box::pin(async move {
                let cle = (owner.to_string(), name.to_string());
                if existants.contains(&cle) {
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
            _owner: &'a str,
            _project: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<String>, HostGatewayError>> + Send + 'a>>
        {
            Box::pin(async { Ok(vec![]) })
        }
    }

    /// Scenario : « pas de plafond de sessions » (`mod.sdd`) — l'app ne pose aucun
    /// plafond, et miryad-core 0.6.0 n'en porte plus (`Limits` n'a que `idle_ttl`,
    /// sebt3/miryad-core#126 livré) : un utilisateur non
    /// administrateur ouvre neuf sessions d'accueil sans en fermer ; les neuf
    /// ouvertures réussissent.
    #[tokio::test]
    async fn pas_de_plafond_de_sessions() {
        let db = real_db().await;
        ensure_catalog(&db).await.expect("catalogue publié");
        miryad_core::users::resolve_user(&db, "sub-ana", None)
            .await
            .expect("utilisateur miryad résolu");

        let manager = lymaille_session_manager(None, db.clone(), None, None)
            .expect("le montage construit le SessionManager");

        for rang in 1..=9 {
            manager
                .open("sub-ana", G_HOME, None)
                .await
                .unwrap_or_else(|erreur| panic!("ouverture {rang} : {erreur}"));
        }
    }

    /// Scenario : « les tours sont comptés » (`mod.sdd`) — les dépendances du
    /// `SessionManager` montées par l'app portent un verrou de tour : `turn_lock` est
    /// présent, et deux demandes successives pour une MÊME session à travers ce verrou
    /// réussissent toutes deux — il n'exclut rien (mono-réplique, `DEC-1`) ; c'est le
    /// compteur de tours de `../metrics.rs` (`CountingTurnLock`) sur un verrou qui accorde
    /// toujours.
    #[tokio::test]
    async fn les_tours_sont_comptes() {
        let db = real_db().await;
        let deps = deps_du_session_manager(None, db, None, None).expect("dépendances montées");
        let verrou = deps
            .turn_lock
            .expect("`turn_lock` est présent au montage des dépendances");
        let session = lymaille::SessionId::new("session-une").expect("identifiant de session");

        let premier = verrou
            .try_begin(session.clone())
            .await
            .expect("première demande");
        let second = verrou
            .try_begin(session.clone())
            .await
            .expect("seconde demande pour la même session");
        drop(premier);
        drop(second);
    }

    /// Scenario : « montage refusé sans hôte » (`mod.sdd`) — aucun hôte fourni au montage
    /// n'EST PAS une option : `lymaille_router` rend une erreur citant `VNL-APP-SES-109` et
    /// aucune route de conversation n'existe (`FR-1`, échec fermé — le démarrage de l'app
    /// convertit cette erreur en sortie fatale, ./../main.rs).
    #[tokio::test]
    async fn montage_refuse_sans_hote() {
        let db = real_db().await;

        let Err(err) = lymaille_router(None, db, None, None) else {
            panic!("un montage sans hôte doit être refusé, jamais servir des routes");
        };
        let rendu = err.to_string();
        assert!(
            rendu.contains("VNL-APP-SES-109"),
            "l'erreur doit porter l'identifiant de montage : {rendu}"
        );
    }

    /// Scenario : « routes sous lymaille et pas ailleurs » (volet montage en base réelle) —
    /// avec l'hôte fourni, le routeur est construit ; la table complète des routes servies
    /// sous `/api/v1/lymaille` et nulle part ailleurs est verrouillée par le test du routeur
    /// complet de ./../main.rs (`routes_sous_lymaille_et_pas_ailleurs`).
    #[tokio::test]
    async fn montage_avec_hote_construit_le_routeur() {
        let db = real_db().await;
        let hote: SharedHost = Arc::new(VnlLymailleHost::new(
            db.clone(),
            Arc::new(PorteurFactice::avec_project("ana", "p")),
        ));

        drop(
            lymaille_router(Some(hote), db, None, None)
                .expect("avec l'hôte, le montage construit le routeur"),
        );
    }

    /// Scenario : « ouverture selon l'écran (`AC-4`) » — integration réelle sur Postgres de
    /// test (sqlite mémoire) : `ensure_catalog` puis ouverture par le `SessionManager`
    /// monté, SANS que l'appelant nomme d'agent pour les contextes stockés (`DEC-7`) et avec
    /// l'agent de la table compilée pour les `H_` (`DEC-6`). Le SSE multi-sessions réel et
    /// les tours d'agent relèvent du cluster (aucun fournisseur de modèle monté ici) —
    /// signalé au rapport.
    #[tokio::test]
    async fn ouverture_par_ecran_apres_catalogue() {
        let db = real_db().await;
        ensure_catalog(&db).await.expect("catalogue publié");
        let user = miryad_core::users::resolve_user(&db, "sub-ana", None)
            .await
            .expect("utilisateur miryad résolu");
        owner_links::ActiveModel {
            id: NotSet,
            user_id: Set(user.id),
            k8s_owner_name: Set(Some("ana".to_string())),
        }
        .insert(&db)
        .await
        .expect("lien d'owner posé");

        let hote: SharedHost = Arc::new(VnlLymailleHost::new(
            db.clone(),
            Arc::new(PorteurFactice::avec_project("ana", "mon-projet")),
        ));
        let manager = lymaille_session_manager(Some(hote), db.clone(), None, None)
            .expect("le montage construit le SessionManager");

        // Accueil (`DEC-7`) : nature et agent viennent du type, l'appelant ne nomme rien.
        let accueil = manager
            .open("sub-ana", G_HOME, None)
            .await
            .expect("l'accueil ouvre une session");
        assert_eq!(accueil.kind, lymaille::SessionKind::Work);
        assert_eq!(accueil.agent_id, G_VANYLINE_HOME);
        assert_eq!(accueil.context, G_HOME);

        // Configuration : la nature `Config` et son agent viennent aussi du type.
        let config = manager
            .open("sub-ana", G_CONFIG, None)
            .await
            .expect("la configuration ouvre une session");
        assert_eq!(config.kind, lymaille::SessionKind::Config);
        assert_eq!(config.agent_id, G_VANYLINE_CONFIG);

        // Écran projet (`DEC-6`) : l'identifiant `H_` ouvre avec l'agent de la table
        // compilée — c'est le montage qui le nomme, pas l'utilisateur.
        let id = h_project_id("mon-projet");
        let agent = agent_pour_contexte(&id).expect("l'écran projet désigne son agent");
        let projet = manager
            .open("sub-ana", &id, Some(agent))
            .await
            .expect("le projet ouvre une session sur son H_");
        assert_eq!(projet.kind, lymaille::SessionKind::Work);
        assert_eq!(projet.agent_id, G_VANYLINE_PROJECT);

        // Un `H_` sans agent explicite est refusé par miryad-core : la table compilée est
        // BIEN ce qui rend l'ouverture par écran possible (`DEC-6`).
        assert!(
            manager.open("sub-ana", &id, None).await.is_err(),
            "un contexte hôte sans agent explicite ne doit rien ouvrir"
        );
    }

    // ── Scenario `AC-9` (`dsd/app/sessions.md`) : sessions réellement assemblées, un
    // agent par écran, chacun appelle une fonction de `G_resources` ; seule la
    // session sandbox appelle une fonction de `G_sandbox`, qui atteint le
    // serveur MCP (`DEC-12`, `FR-13`, `FR-14`). ──

    /// Gateway factice de l'`AC-9` : le projet `mon-projet` et la sandbox `ma-sandbox`
    /// existent à portée d'Ana ; l'URL MCP de la sandbox est celle du serveur factice ;
    /// le jeton d'Owner porte une expiration future — `resolve_role` refuse un jeton
    /// expiré (échec fermé, `miryad-core/mcp_access`).
    struct PasserelleAc9 {
        mcp_url: String,
    }

    impl crate::sessions::host::HostGateway for PasserelleAc9 {
        fn sandbox_mcp_url<'a>(
            &'a self,
            _owner: &'a str,
            _name: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<String, HostGatewayError>> + Send + 'a>> {
            Box::pin(async { Ok(self.mcp_url.clone()) })
        }
        fn owner_token<'a>(
            &'a self,
            _owner: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<OwnerToken, HostGatewayError>> + Send + 'a>>
        {
            Box::pin(async {
                Ok(OwnerToken {
                    token: "jwt-du-sa-d-ana".to_string(),
                    expires_at: Utc::now()
                        .checked_add_signed(chrono::Duration::hours(1))
                        .expect("l'heure future se calcule"),
                })
            })
        }
        fn sandbox<'a>(
            &'a self,
            _owner: &'a str,
            _name: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<HostEntity, HostGatewayError>> + Send + 'a>>
        {
            Box::pin(async {
                Ok(HostEntity {
                    name: "ma-sandbox".to_string(),
                    namespace: Some("vanyline-ana".to_string()),
                    project: None,
                })
            })
        }
        fn project<'a>(
            &'a self,
            _owner: &'a str,
            _name: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<HostEntity, HostGatewayError>> + Send + 'a>>
        {
            Box::pin(async {
                Ok(HostEntity {
                    name: "mon-projet".to_string(),
                    namespace: Some("vanyline-ana".to_string()),
                    project: None,
                })
            })
        }
        fn sandboxes_of_project<'a>(
            &'a self,
            _owner: &'a str,
            _project: &'a str,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<String>, HostGatewayError>> + Send + 'a>>
        {
            Box::pin(async { Ok(vec![]) })
        }
    }

    /// Serveur MCP factice (streamable HTTP, jurisprudence du faux serveur de
    /// `lymaille/modules/mcp_client.rs`) : répond `initialize` (version de protocole
    /// `2025-11-25`), `tools/list` (un seul outil `read_file`, schéma d'entrée valide —
    /// `mcp_module` le compile) et `tools/call`, et note chaque appel d'outil reçu. Le
    /// connecteur rmcp s'ouvre pendant l'assemblage (`mcp_module` liste les outils à la
    /// construction du module) : le serveur doit donc répondre durant `assemble_session`.
    struct FausseSandboxMcp {
        url: String,
        appels: Arc<std::sync::Mutex<Vec<(String, serde_json::Value)>>>,
    }

    impl FausseSandboxMcp {
        async fn demarrer() -> Self {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("un port local se lie");
            let addr = listener
                .local_addr()
                .expect("un listener lié a une adresse");
            let appels: Arc<std::sync::Mutex<Vec<(String, serde_json::Value)>>> =
                Arc::new(std::sync::Mutex::new(Vec::new()));
            let notees = Arc::clone(&appels);
            tokio::spawn(async move {
                while let Ok((connexion, _pair)) = listener.accept().await {
                    let notees = Arc::clone(&notees);
                    tokio::spawn(async move {
                        servir_connexion(connexion, notees).await;
                    });
                }
            });
            Self {
                url: format!("http://{addr}/mcp"),
                appels,
            }
        }

        /// Les appels d'outil reçus, `(nom, arguments)`.
        fn appels(&self) -> Vec<(String, serde_json::Value)> {
            self.appels
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone()
        }
    }

    /// Lit une requête HTTP (une seule par connexion, `connection: close`) et répond.
    async fn servir_connexion(
        mut connexion: tokio::net::TcpStream,
        appels: Arc<std::sync::Mutex<Vec<(String, serde_json::Value)>>>,
    ) {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let mut tampon = Vec::new();
        let mut morceau = [0u8; 1024];
        let fin_tete: Option<usize> = loop {
            if let Some(position) = tampon.windows(4).position(|fenetre| fenetre == b"\r\n\r\n") {
                break Some(position);
            }
            match connexion.read(&mut morceau).await {
                Ok(0) | Err(_) => break None,
                Ok(lu) => tampon.extend_from_slice(&morceau[..lu]),
            }
        };
        let Some(fin_tete) = fin_tete else {
            return;
        };
        let entete = String::from_utf8_lossy(&tampon[..fin_tete]).into_owned();
        let longueur: usize = entete
            .lines()
            .find_map(|ligne| {
                let (nom, valeur) = ligne.split_once(':')?;
                nom.trim()
                    .eq_ignore_ascii_case("content-length")
                    .then(|| valeur.trim().parse().ok())?
            })
            .unwrap_or(0);
        let mut corps = tampon.split_at(fin_tete).1.get(4..).unwrap_or(&[]).to_vec();
        while corps.len() < longueur {
            match connexion.read(&mut morceau).await {
                Ok(0) | Err(_) => return,
                Ok(lu) => corps.extend_from_slice(&morceau[..lu]),
            }
        }

        let message: serde_json::Value =
            serde_json::from_slice(&corps).unwrap_or(serde_json::Value::Null);
        let methode = message
            .get("method")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let identifiant = message.get("id").cloned();
        let resultat = match methode {
            "initialize" => Some(serde_json::json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "fausse-sandbox", "version": "0.0.0"},
            })),
            "tools/list" => Some(serde_json::json!({"tools": [{
                "name": "read_file",
                "description": "Lit un fichier de la sandbox.",
                "inputSchema": {
                    "type": "object",
                    "properties": {"path": {"type": "string"}},
                    "required": ["path"],
                },
            }]})),
            "tools/call" => {
                let nom = message
                    .pointer("/params/name")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let arguments = message
                    .pointer("/params/arguments")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null);
                appels
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push((nom, arguments));
                Some(serde_json::json!({
                    "content": [{"type": "text", "text": "1: contenu du fichier"}],
                }))
            }
            _ => None,
        };
        let (statut, texte) = match (identifiant, resultat) {
            (Some(identifiant), Some(resultat)) => (
                200,
                serde_json::json!({"jsonrpc": "2.0", "id": identifiant, "result": resultat})
                    .to_string(),
            ),
            _ => (202, String::new()),
        };
        let reponse = format!(
            "HTTP/1.1 {statut} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{texte}",
            texte.len()
        );
        let _ = connexion.write_all(reponse.as_bytes()).await;
        let _ = connexion.shutdown().await;
    }

    /// Verrou du montage de production (`mod.sdd`) : le séam `deps_assemblage_des_sessions`
    /// — seul constructeur des dépendances d'assemblage, appelé par `lymaille_session_manager` —
    /// porte les modules d'hôte des écrans `ui` et `artifacts`. Sans eux l'assemblage omet
    /// `G_ui` et `G_artifacts`, que les contextes `H_` nomment (`host.sdd`).
    #[tokio::test]
    async fn les_deps_d_assemblage_portent_les_modules_des_ecrans() {
        let db = real_db().await;
        let deps = deps_assemblage_des_sessions(None, db, None, None)
            .expect("les dépendances d'assemblage se montent");
        let noms = deps.host_modules.names();
        assert!(
            noms.contains(&"ui"),
            "le module d'hôte `ui` est monté, obtenus : {noms:?}"
        );
        assert!(
            noms.contains(&"artifacts"),
            "le module d'hôte `artifacts` est monté, obtenus : {noms:?}"
        );
    }

    /// Verrou du montage des modules d'hôte avec `AppState` : quand un `AppState`
    /// est fourni — le chemin de production, `../main.rs` —
    /// `deps_assemblage_des_sessions` monte `domain` (`./domain_module.sdd`, tâche
    /// « Domaine »), `workflows` (`./workflows_module.sdd`, tâche « Montage » de
    /// `mod.sdd`), `project_feeds` (`./feeds_module.sdd`, tâche « Montage »),
    /// `project_sandboxes` (`./project_module.sdd`, tâche « Montage ») et
    /// `agent_choices` (`./choices_module.sdd`, tâche 0.2.0) à côté de
    /// `ui` et `artifacts` ; sans `AppState` (appelants sans domaine — registre
    /// vide exigé par leurs specs), ces modules ne sont pas montés.
    #[tokio::test]
    async fn les_deps_d_assemblage_portent_le_module_domain_avec_appstate() {
        let db = real_db().await;

        // Avec un AppState : les modules d'hôte `domain`, `workflows`,
        // `project_feeds`, `project_sandboxes` et `agent_choices`.
        let deps =
            deps_assemblage_des_sessions(None, db.clone(), Some(etat_de_test(db.clone())), None)
                .expect("les dépendances d'assemblage se montent");
        let noms = deps.host_modules.names();
        assert!(
            noms.contains(&"domain"),
            "le module d'hôte `domain` est monté avec un AppState, obtenus : {noms:?}"
        );
        assert!(
            noms.contains(&"workflows"),
            "le module d'hôte `workflows` est monté avec un AppState, obtenus : {noms:?}"
        );
        assert!(
            noms.contains(&"project_feeds"),
            "le module d'hôte `project_feeds` est monté avec un AppState, obtenus : {noms:?}"
        );
        assert!(
            noms.contains(&"project_sandboxes"),
            "le module d'hôte `project_sandboxes` est monté avec un AppState, obtenus : {noms:?}"
        );
        assert!(
            noms.contains(&"agent_choices"),
            "le module d'hôte `agent_choices` est monté avec un AppState, obtenus : {noms:?}"
        );
        assert!(
            noms.contains(&"ui") && noms.contains(&"artifacts"),
            "`ui` et `artifacts` restent montés, obtenus : {noms:?}"
        );

        // Sans AppState : `ui` et `artifacts` seulement — ni le domaine, ni les
        // workflows, ni les sources de veille, ni les sandboxes du projet, ni les
        // choix d'agents ne sont montés.
        let deps = deps_assemblage_des_sessions(None, db, None, None)
            .expect("les dépendances d'assemblage se montent");
        let noms = deps.host_modules.names();
        assert!(
            !noms.contains(&"domain"),
            "sans AppState le module `domain` n'est pas monté, obtenus : {noms:?}"
        );
        assert!(
            !noms.contains(&"workflows"),
            "sans AppState le module `workflows` n'est pas monté, obtenus : {noms:?}"
        );
        assert!(
            !noms.contains(&"project_feeds"),
            "sans AppState le module `project_feeds` n'est pas monté, obtenus : {noms:?}"
        );
        assert!(
            !noms.contains(&"project_sandboxes"),
            "sans AppState le module `project_sandboxes` n'est pas monté, obtenus : {noms:?}"
        );
        assert!(
            !noms.contains(&"agent_choices"),
            "sans AppState le module `agent_choices` n'est pas monté, obtenus : {noms:?}"
        );
        assert!(
            noms.contains(&"ui") && noms.contains(&"artifacts"),
            "`ui` et `artifacts` restent montés sans AppState, obtenus : {noms:?}"
        );
    }

    /// Tâches « Registre de ressources » et 0.2.0 (`mod.sdd`, `dsd/app/sessions.md#DEC-15`) :
    /// la liste EXACTE des noms rendus par `describe()` du registre construit par
    /// `registre_des_sessions` — les onze définitions lymaille de miryad-core (dont les types
    /// de contexte privés, `lymaille_context_types`), les tableaux de bord, et les ressources
    /// de l'app `project-contexts`, `project-subagents` (l'agent de configuration les
    /// écrit, `FR-27`) et `project-groups` (`../db/entities/project_groups.sdd`, tâche 0.2.0
    /// — l'agent d'accueil range les projets), triées (`BTreeMap` du registre), et JAMAIS
    /// `app-settings`, `screen-toolsets` ni `artifacts`. `describe()` est rendu par un
    /// utilisateur administrateur (toutes les ressources sont lisibles par un admin), via le
    /// module Rhai `resources` de miryad-core — mêmes chemins que l'assemblage d'une session.
    #[tokio::test(flavor = "multi_thread")]
    async fn le_registre_des_sessions_verrouille_sa_liste() {
        use miryad_core::users::{ADMIN_GROUP_NAME, resolve_user, sync_group_memberships};

        let db = real_db().await;
        let admin = resolve_user(&db, "sub-admin", None)
            .await
            .expect("compte administrateur créé");
        sync_group_memberships(&db, admin.id, &[ADMIN_GROUP_NAME.to_string()])
            .await
            .expect("appartenance au groupe admin");

        let moteur = moteur_ressources(registre_des_sessions(), db, "sub-admin");
        let decrit = moteur
            .eval::<rhai::Array>("resources::describe()")
            .expect("describe() du registre construit réussit");
        let noms: Vec<String> = decrit
            .iter()
            .map(|entree| {
                let carte = entree
                    .clone()
                    .try_cast::<rhai::Map>()
                    .expect("une entrée de describe est une carte");
                carte
                    .get("name")
                    .expect("chaque entrée porte son nom")
                    .clone()
                    .into_string()
                    .unwrap_or_else(|_erreur| panic!("le nom d'une ressource est une chaîne"))
            })
            .collect();
        assert_eq!(
            noms,
            vec![
                "dashboards",
                "lymaille_agents",
                "lymaille_catalog_agents",
                "lymaille_catalog_context_types",
                "lymaille_catalog_contexts",
                "lymaille_catalog_toolsets",
                "lymaille_context_types",
                "lymaille_contexts",
                "lymaille_mcp_servers",
                "lymaille_profiles",
                "lymaille_providers",
                "lymaille_toolsets",
                "project-contexts",
                "project-groups",
                "project-subagents",
            ],
            "la liste exacte des ressources ouvertes aux agents (`DEC-15`)"
        );
        for interdit in ["app-settings", "screen-toolsets", "artifacts"] {
            assert!(
                !noms.iter().any(|nom| nom == interdit),
                "`{interdit}` n'est jamais ouvert au registre des sessions (`toolsets.sdd` Must not)"
            );
        }
    }

    /// Tâche « Registre de ressources » (`mod.sdd`) : un utilisateur NON administrateur ne
    /// modifie pas une définition partagée. La règle vient de miryad-core (`rbac` :
    /// `write_policy` `AdminOnly` sur les définitions du catalogue, verdict statique avant
    /// toute écriture — tests de la crate `lymaille/resource_module` et `rest/core`) ; ici
    /// le test de bout en bout minimal sur le registre construit : le verbe `update` rendu
    /// par le module Rhai `resources` refuse `forbidden`, et aucune ligne n'a été touchée
    /// (le verdict `AdminOnly` statue sans lire la table de l'entité).
    #[tokio::test(flavor = "multi_thread")]
    async fn un_non_admin_ne_modifie_pas_une_definition_partagee() {
        use miryad_core::users::resolve_user;

        let db = real_db().await;
        resolve_user(&db, "sub-ana", None)
            .await
            .expect("compte d'Ana créé (non administrateur)");

        let moteur = moteur_ressources(registre_des_sessions(), db, "sub-ana");
        let resultat = moteur.eval::<rhai::Dynamic>(
            r#"resources::update("lymaille_catalog_agents", 1, #{
                id: 1,
                agent_id: "G_test",
                kind: "work",
                profile: "defaut",
                definition: #{},
                created_at: "2026-01-01T00:00:00Z",
                managed_by: (),
                managed_version: (),
                managed_digest: (),
            })"#,
        );
        let Err(erreur) = resultat else {
            panic!("la modification d'une définition partagée par un non-admin doit être refusée");
        };
        // Texte de l'erreur : le message utile porté par `ErrorRuntime` (forme des messages
        // fixes du module `resources`), sinon le `Display` de l'erreur de Rhai elle-même.
        let message = match *erreur {
            rhai::EvalAltResult::ErrorRuntime(valeur, _) => valeur
                .into_string()
                .unwrap_or_else(|_erreur| "valeur non textuelle".to_string()),
            autre => autre.to_string(),
        };
        assert_eq!(
            message, "forbidden",
            "le refus est le `Forbidden` délégué par miryad-core, sans fuite de détail"
        );
    }

    /// Scenario « l'agent de configuration crée un type de contexte privé » (`mod.sdd`,
    /// tâche 0.2.0) : le registre des ressources d'une session porte aussi
    /// `lymaille_context_types`, en LECTURE ET ÉCRITURE, avec les droits REST de
    /// l'utilisateur — un utilisateur non administrateur y crée son propre type privé
    /// (politique `OwnerOnly` de miryad-core : le moteur d'accès pose `owner_id` et
    /// cloisonne les lignes) puis le relit. Un type privé ne donne aucun droit de
    /// script : la ressource n'expose aucune colonne `script_grants` (contrairement au
    /// type de contexte du catalogue).
    // Un seul Scenario (`mod.sdd`, tâche 0.2.0) : describe, écriture et relecture dans un
    // flux — le découper masquerait la couverture du Scenario (précédent
    // `la_delegation_interactive_est_cablee` de ce fichier).
    #[allow(clippy::too_many_lines)]
    #[tokio::test(flavor = "multi_thread")]
    async fn l_agent_de_configuration_cree_un_type_de_contexte_prive() {
        let db = real_db().await;
        miryad_core::users::resolve_user(&db, "sub-ana", None)
            .await
            .expect("compte d'Ana créé (non administrateur)");

        let moteur = moteur_ressources(registre_des_sessions(), db, "sub-ana");

        // La ressource est au registre, EN ÉCRITURE (`register`, pas `register_read_only` :
        // `writable` de `describe()`), et sans colonne `script_grants` — un type privé ne
        // donne aucun droit de script.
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
        let nom_de = |carte: &rhai::Map| {
            carte
                .get("name")
                .and_then(|valeur| valeur.clone().into_string().ok())
        };
        assert!(
            entrees
                .iter()
                .any(|carte| nom_de(carte).as_deref() == Some("lymaille_context_types")),
            "le registre des sessions porte `lymaille_context_types` (tâche 0.2.0) : {:?}",
            entrees.iter().filter_map(nom_de).collect::<Vec<_>>()
        );
        let entree = entrees
            .iter()
            .find(|carte| nom_de(carte).as_deref() == Some("lymaille_context_types"))
            .expect("la ressource est décrite");
        assert_eq!(
            entree
                .get("writable")
                .and_then(|valeur| valeur.clone().try_cast::<bool>()),
            Some(true),
            "`lymaille_context_types` est enregistré en lecture ET écriture (`register`)"
        );
        let champs: Vec<String> = entree
            .get("fields")
            .and_then(|valeur| valeur.clone().try_cast::<rhai::Array>())
            .map(|champs| {
                champs
                    .iter()
                    .filter_map(|champ| {
                        let carte = champ.clone().try_cast::<rhai::Map>()?;
                        carte
                            .get("name")
                            .and_then(|valeur| valeur.clone().into_string().ok())
                    })
                    .collect()
            })
            .unwrap_or_default();
        assert!(
            !champs.iter().any(|champ| champ == "script_grants"),
            "un type privé ne donne aucun droit de script — champs de la ressource : {champs:?}"
        );

        // Le geste que pose l'agent de configuration, avec les droits REST de l'utilisateur :
        // création de SON type privé (`OwnerOnly` — `owner_id` posé par le moteur d'accès, la
        // version `active` désérialisée en `lymaille::ContextType` par le hook) puis relecture.
        let cree = moteur
            .eval::<rhai::Dynamic>(
                r#"resources::create("lymaille_context_types", #{
                    allowed_agents: [],
                    active: #{
                        name: "montype",
                        version: "1.0.0",
                        schema: #{ "type": "object" },
                        roles: [],
                        includes: []
                    },
                    draft: ()
                })"#,
            )
            .unwrap_or_else(|erreur| {
                panic!("l'utilisateur non administrateur crée son type privé : {erreur}")
            });
        let carte = cree
            .try_cast::<rhai::Map>()
            .expect("la ressource créée est rendue en carte");
        assert_eq!(
            nom_de(&carte).as_deref(),
            Some("montype"),
            "`name` est dérivé de la version active par le hook"
        );
        let identifiant = carte
            .get("id")
            .and_then(|valeur| valeur.clone().try_cast::<i64>())
            .expect("la ligne créée porte son identifiant");
        let relu = moteur
            .eval::<rhai::Dynamic>(&format!(
                "resources::get(\"lymaille_context_types\", {identifiant})"
            ))
            .unwrap_or_else(|erreur| panic!("la relecture du type créé réussit : {erreur}"));
        let carte = relu
            .try_cast::<rhai::Map>()
            .expect("la ligne relue est une carte");
        assert_eq!(
            nom_de(&carte).as_deref(),
            Some("montype"),
            "la lecture rend la ligne créée (droits REST de l'utilisateur)"
        );
    }

    /// Moteur Rhai portant le module `resources` de miryad-core sur un registre — exécution
    /// de scripts réels (même patron que les tests internes de miryad-core
    /// `lymaille/resource_module/tests.rs`), jamais d'appel Rust contournant le module.
    /// Session interactive (`scope = None`).
    fn moteur_ressources(
        registre: ResourceRegistry,
        db: DatabaseConnection,
        sujet: &str,
    ) -> rhai::Engine {
        let module = miryad_core::lymaille::resource_module::resources_module(
            Arc::new(registre),
            db,
            sujet.to_string(),
            None,
        );
        let mut moteur = rhai::Engine::new();
        let _enregistre = moteur.register_static_module("resources", Arc::new(module));
        moteur
    }

    /// Scenario `AC-9` : quatre sessions réellement assemblées — accueil, configuration,
    /// projet, sandbox — l'agent de chaque écran appelle une fonction de
    /// `G_resources` ; seule la session sandbox appelle une fonction de
    /// `G_sandbox`, qui atteint le serveur MCP factice ; aucun avis
    /// d'omission de rôle sur aucune session.
    #[tokio::test(flavor = "multi_thread")]
    async fn ac9_les_agents_de_chaque_ecran_agissent() {
        use miryad_core::lymaille::{CallerPrincipal, Identity};

        let db = real_db().await;
        ensure_catalog(&db).await.expect("catalogue publié");
        semer_configuration_modelle(&db).await;
        lier_ana(&db).await;
        // Test hors délégation : ligne vide — sans elle, le validateur d'office
        // (`host.sdd`, 0.2.0) nomme `G_delegate` dans les contextes `H_` du projet et le
        // module `delegate` (monté seulement pour une liste non vide) est omis à
        // l'assemblage — avis d'omission non toléré par `verifier_session_ac9`.
        poser_ligne_subagents_vide_pour_ana(&db, "mon-projet").await;

        let mcp = FausseSandboxMcp::demarrer().await;
        let hote: SharedHost = Arc::new(VnlLymailleHost::new(
            db.clone(),
            Arc::new(PasserelleAc9 {
                mcp_url: mcp.url.clone(),
            }),
        ));
        // L'`AppState` est fourni au montage comme en production (`../main.rs`) : le
        // module d'hôte `domain` se monte à côté de `ui` et `artifacts`.
        let state = etat_de_test(db.clone());
        let manager = lymaille_session_manager(
            Some(Arc::clone(&hote)),
            db.clone(),
            Some(state.clone()),
            None,
        )
        .expect("le montage construit le SessionManager");

        // Les quatre sessions, ouvertes par écran — les `H_` avec l'agent de la table
        // compilée (`DEC-6`), les stockés sans agent nommé (`DEC-7`).
        let accueil = manager
            .open("sub-ana", G_HOME, None)
            .await
            .expect("accueil");
        let config = manager
            .open("sub-ana", G_CONFIG, None)
            .await
            .expect("configuration");
        let id_projet = h_project_id("mon-projet");
        let projet = manager
            .open(
                "sub-ana",
                &id_projet,
                Some(crate::sessions::catalog::G_VANYLINE_PROJECT),
            )
            .await
            .expect("projet");
        let id_sandbox = h_sandbox_id("ana", "ma-sandbox");
        let sandbox = manager
            .open(
                "sub-ana",
                &id_sandbox,
                Some(crate::sessions::catalog::G_VANYLINE_SANDBOX),
            )
            .await
            .expect("sandbox");

        // Les dépendances d'assemblage, montées par le séam de production (`mod.rs`) avec
        // l'`AppState` — sans les modules d'hôte des écrans, `G_ui` et
        // `G_artifacts` nommés par les contextes `H_` seraient omis à
        // l'assemblage, comme `G_domain` que `G_home` nomme (`catalog.sdd`).
        let assemble = deps_assemblage_des_sessions(Some(hote), db.clone(), Some(state), None)
            .expect("les dépendances d'assemblage se montent");

        let caller: CallerPrincipal = Identity::new(db.clone())
            .resolve("sub-ana")
            .await
            .expect("principal relu");

        // Chaque écran : la session s'assemble, l'agent appelle `describe` du toolset des
        // ressources ; seule la sandbox atteint son outil.
        for anse in [&accueil, &config, &projet, &sandbox] {
            verifier_session_ac9(&assemble, &caller, anse, &id_sandbox).await;
        }

        // Le serveur MCP factice a bien reçu l'appel d'outil — la chaîne complète
        // toolset → rôle → connecteur → serveur est prouvée.
        let appels = mcp.appels();
        assert_eq!(
            appels.len(),
            1,
            "un seul appel d'outil, sur la session sandbox : {appels:?}"
        );
        assert_eq!(appels[0].0, "read_file");
        assert_eq!(
            appels[0].1,
            serde_json::json!({"path": "a"}),
            "l'argument traverse l'enrobage sans transformation"
        );
    }

    /// Scenario « le module `ui` est enregistré » (`mod.sdd`) — adapté à la vérité
    /// observable : la liste du contexte est autoritaire (`select_toolsets`) et c'est la
    /// session d'un écran `H_` qui nomme `G_ui` (`host.sdd` le nomme depuis la
    /// passe planification ; `G_home` ne nomme que `G_resources`, `catalog.sdd`).
    /// Une session projet réellement ouverte et assemblée avec les dépendances montées
    /// comme en production : `G_ui` n'est pas omis et un appel `open` publie
    /// `navigate` dans cette session.
    #[tokio::test(flavor = "multi_thread")]
    async fn le_module_ui_est_enregistre() {
        use lymaille::{CancelHandle, Redactor, RunEnv, RunStatus, Scratchpad, SystemClock};
        use miryad_core::lymaille::{
            CallerPrincipal, Identity, SessionEventKind, interactive::assemble::assemble_session,
        };

        let db = real_db().await;
        ensure_catalog(&db).await.expect("catalogue publié");
        semer_configuration_modelle(&db).await;
        lier_ana(&db).await;
        // Test hors délégation : ligne vide — sans elle, le validateur d'office
        // (`host.sdd`, 0.2.0) nomme `G_delegate` dans le contexte `H_` du projet et le
        // module `delegate` (monté seulement pour une liste non vide) est omis à
        // l'assemblage — avis « toolset omitted » non toléré par cet écran.
        poser_ligne_subagents_vide_pour_ana(&db, "mon-projet").await;

        let hote: SharedHost = Arc::new(VnlLymailleHost::new(
            db.clone(),
            Arc::new(PorteurFactice::avec_project("ana", "mon-projet")),
        ));
        let manager = lymaille_session_manager(Some(Arc::clone(&hote)), db.clone(), None, None)
            .expect("le montage construit le SessionManager");
        let id_projet = h_project_id("mon-projet");
        let projet = manager
            .open(
                "sub-ana",
                &id_projet,
                Some(crate::sessions::catalog::G_VANYLINE_PROJECT),
            )
            .await
            .expect("le projet ouvre une session");

        // Dépendances d'assemblage montées par le séam de production (`mod.rs`) : le hub
        // qu'elles portent reçoit l'enregistrement de la session et l'abonné, pour
        // recevoir l'événement publié par `open`. L'`AppState` est fourni comme en
        // production : le contexte `H_` du projet nomme `G_workflows`, dont le
        // module d'hôte se monte avec l'état (`./workflows_module.sdd`).
        let assemble = deps_assemblage_des_sessions(
            Some(hote),
            db.clone(),
            Some(etat_de_test(db.clone())),
            None,
        )
        .expect("les dépendances d'assemblage se montent");
        assemble.hub.register(&projet.id, "sub-ana");
        let mut abonné = assemble.hub.subscribe("sub-ana", &projet.id);

        let caller: CallerPrincipal = Identity::new(db.clone())
            .resolve("sub-ana")
            .await
            .expect("principal relu");
        let assembled = assemble_session(
            &assemble,
            &caller,
            projet.kind,
            &projet.agent_id,
            &projet.id,
            None,
            None,
        )
        .await
        .expect("la session s'assemble");
        assert!(
            assembled
                .notices()
                .iter()
                .all(|avis| !avis.contains("toolset omitted")),
            "G_ui n'est pas omis sur le projet, avis : {:?}",
            assembled.notices()
        );

        // L'appel `open` du toolset : publie `navigate` dans la session appelante.
        let pad = Scratchpad::new(assembled.engine());
        let clock = SystemClock::new();
        let redactor = Redactor::default();
        let env = RunEnv::new(projet.agent_id.as_str(), &redactor, &clock);
        let sortie = pad
            .run("G_ui::open(#{ to: \"home\" })", &CancelHandle::new(), &env)
            .await;
        assert!(
            matches!(sortie.status(), RunStatus::Ok),
            "l'agent appelle `open` du toolset ui : {:?}",
            sortie.status()
        );
        let recu = tokio::time::timeout(std::time::Duration::from_millis(500), abonné.recv())
            .await
            .expect("un événement publié doit être reçu")
            .expect("l'abonné reçoit l'événement");
        let SessionEventKind::Host { kind, payload } = recu.kind else {
            panic!("attendu un événement Host, obtenu {:?}", recu.kind);
        };
        assert_eq!(kind, "navigate", "l'événement est `navigate`");
        assert_eq!(
            payload,
            serde_json::json!({ "to": "home" }),
            "la charge nomme la destination"
        );
    }

    // ── Tâche `0.2.0 (DEC-21)` (`mod.sdd`) : la délégation interactive est câblée au
    // montage (`AssembleDeps::delegation`) — verrou du séam `deps_assemblage_des_sessions`. ──

    /// Script soumis par le sous-agent du scénario : `result::submit` conclut le
    /// collecteur — une seule réponse suffit à faire aboutir le run (lymaille termine
    /// le tour dès que le collecteur est conclu, sans requête de clôture).
    const SOUMISSION: &str = "result::submit(#{ verdict: \"rapport-delegation\" })";

    /// Fournisseur scripté du scénario : un VRAI faux serveur OpenAI-compatible (SSE).
    /// `ScriptedProvider` de miryad-core n'est pas injectable depuis vanyline
    /// (`SubagentStep::with_inference` est `cfg(test)` + `pub(crate)`,
    /// `AssembleDeps::inference` aussi) : le run de sous-agent construit un `RigProvider`
    /// réel depuis l'adresse en base — le « fournisseur scripté » est donc un serveur
    /// local (motif : les tests `rig` de lymaille, le fournisseur simulé de
    /// `../api/probes.rs`).
    // `pub(crate)` : les tests de `./host.rs` (run réel de délégation depuis la liste du
    // projet) montent le même fourreau — même motif que `etat_de_test`.
    pub(crate) struct FournisseurScripte {
        adresse: String,
        /// Corps JSON de chaque requête reçue — le test de run réel de délégation sans
        /// restriction lit l'avis « toolset omitted » que le premier message de la tâche
        /// ouvre (miryad-core 0.11.1).
        corps: Arc<std::sync::Mutex<Vec<String>>>,
    }

    impl FournisseurScripte {
        pub(crate) async fn demarrer() -> Self {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("un port local se lie");
            let addr = listener
                .local_addr()
                .expect("un listener lié a une adresse");
            let corps = Arc::new(std::sync::Mutex::new(Vec::new()));
            let notees = Arc::clone(&corps);
            tokio::spawn(async move {
                while let Ok((connexion, _pair)) = listener.accept().await {
                    let notees = Arc::clone(&notees);
                    tokio::spawn(async move {
                        servir_requete_fournisseur(connexion, notees).await;
                    });
                }
            });
            Self {
                adresse: format!("http://{addr}/v1"),
                corps,
            }
        }

        /// L'adresse de base du fournisseur (comme la colonne `address` d'un provider).
        pub(crate) fn adresse(&self) -> &str {
            &self.adresse
        }

        /// Le corps JSON de chaque requête reçue, dans l'ordre (messages + outils) : la
        /// tâche ouverte au sous-agent y porte les avis « toolset omitted ».
        pub(crate) fn corps(&self) -> Vec<String> {
            self.corps
                .lock()
                .expect("le verrou des corps reçus se reprend")
                .clone()
        }
    }

    /// Lit une requête HTTP (une seule par connexion, `connection: close`) et répond par
    /// le SSE scripté — le corps de la requête est lu avant la réponse (reqwest l'envoie
    /// avec `content-length`) et noté dans le fourreau.
    async fn servir_requete_fournisseur(
        mut connexion: tokio::net::TcpStream,
        notees: Arc<std::sync::Mutex<Vec<String>>>,
    ) {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let mut tampon = Vec::new();
        let mut morceau = [0u8; 4096];
        let fin_tete: Option<usize> = loop {
            if let Some(position) = tampon.windows(4).position(|fenetre| fenetre == b"\r\n\r\n") {
                break Some(position);
            }
            match connexion.read(&mut morceau).await {
                Ok(0) | Err(_) => break None,
                Ok(lu) => tampon.extend_from_slice(&morceau[..lu]),
            }
        };
        let Some(fin_tete) = fin_tete else {
            return;
        };
        let entete = String::from_utf8_lossy(&tampon[..fin_tete]).into_owned();
        let longueur: usize = entete
            .lines()
            .find_map(|ligne| {
                let (nom, valeur) = ligne.split_once(':')?;
                nom.trim()
                    .eq_ignore_ascii_case("content-length")
                    .then(|| valeur.trim().parse().ok())?
            })
            .unwrap_or(0);
        let mut corps = tampon.split_at(fin_tete).1.get(4..).unwrap_or(&[]).to_vec();
        while corps.len() < longueur {
            match connexion.read(&mut morceau).await {
                Ok(0) | Err(_) => return,
                Ok(lu) => corps.extend_from_slice(&morceau[..lu]),
            }
        }
        notees
            .lock()
            .expect("le verrou des corps reçus se reprend")
            .push(String::from_utf8_lossy(&corps).into_owned());
        let texte = corps_sse();
        let reponse = format!(
            "HTTP/1.1 200 X\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{texte}",
            texte.len()
        );
        let _ = connexion.write_all(reponse.as_bytes()).await;
        let _ = connexion.shutdown().await;
    }

    /// Le corps SSE scripté : l'appel d'outil `rhai_pad` portant la soumission du
    /// rapport, puis le marqueur de fin (motif : le faux serveur des tests `rig` de
    /// lymaille — `delta.tool_calls` décodé par le client d'inférence).
    fn corps_sse() -> String {
        let appel = serde_json::json!({
            "id": "c1",
            "choices": [{
                "index": 0,
                "delta": {"tool_calls": [{
                    "index": 0,
                    "id": "call-1",
                    "type": "function",
                    "function": {
                        "name": "rhai_pad",
                        "arguments": serde_json::json!({"script": SOUMISSION}).to_string(),
                    },
                }]},
            }],
        });
        let fin = serde_json::json!({
            "id": "c1",
            "choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}],
        });
        let usage = serde_json::json!({
            "id": "c1",
            "choices": [],
            "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2},
        });
        format!("data: {appel}\n\ndata: {fin}\n\ndata: {usage}\n\ndata: [DONE]\n\n")
    }

    /// Faux serveur MCP minimal (streamable HTTP) pour le run réel de `./host.rs`
    /// (tâche `0.2.0`) : le montage du rôle MCP `sandbox` du contexte de la cible se
    /// connecte pour réel à l'URL que l'hôte accorde (`resolve_mcp`, `mcp_mount`) —
    /// l'endpoint est local, le protocole est réel. Il répond à `initialize` (version
    /// héritée `2025-11-25` rendue), à la notification `notifications/initialized`
    /// (`202`) et à `tools/list` (aucun outil — le sous-agent du run réel ne monte
    /// aucun toolset : restriction vide de `relecteur`, `poser_agents_delegation`).
    /// Motif : `FournisseurScripte` juste au-dessus — un endpoint local pour une
    /// dépendance externe (les tests `rig` de lymaille, le fournisseur simulé de
    /// `../api/probes.rs`).
    pub(crate) struct ServeurMcpFactice {
        adresse: String,
        connexions: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl ServeurMcpFactice {
        pub(crate) async fn demarrer() -> Self {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("un port local se lie");
            let addr = listener
                .local_addr()
                .expect("un listener lié a une adresse");
            let connexions = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let notees = Arc::clone(&connexions);
            tokio::spawn(async move {
                while let Ok((connexion, _pair)) = listener.accept().await {
                    let notees = Arc::clone(&notees);
                    tokio::spawn(async move {
                        notees.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        servir_requete_mcp(connexion).await;
                    });
                }
            });
            Self {
                adresse: format!("http://{addr}/mcp"),
                connexions,
            }
        }

        /// L'adresse du endpoint MCP — l'URL que l'hôte accorde au rôle `sandbox`
        /// (`GatewayState::mcp_url` des tests de `./host.rs`).
        pub(crate) fn adresse(&self) -> &str {
            &self.adresse
        }

        /// Le nombre de connexions reçues. Le connecteur rmcp s'ouvre à la
        /// construction du module MCP (`mcp_module` liste les outils), donc une
        /// connexion prouve qu'un run a monté le rôle MCP de SON contexte : en
        /// contexte cible pour un run avec cible, jamais en contexte de la
        /// conversation (le projet n'a aucun rôle MCP).
        pub(crate) fn connexions(&self) -> usize {
            self.connexions.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    /// Lit une requête HTTP (une seule par connexion, `connection: close` — même
    /// motif que `servir_requete_fournisseur`) et répond au dialogue d'initialisation
    /// MCP : `initialize` (result JSON), `tools/list` (result JSON, aucun outil),
    /// toute notification sans identifiant (`202`), toute autre demande (erreur
    /// JSON-RPC `-32601`). L'identifiant JSON-RPC de la réponse est celui de la
    /// requête — le client corrèle par identifiant.
    async fn servir_requete_mcp(mut connexion: tokio::net::TcpStream) {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let mut tampon = Vec::new();
        let mut morceau = [0u8; 4096];
        let fin_tete: Option<usize> = loop {
            if let Some(position) = tampon.windows(4).position(|fenetre| fenetre == b"\r\n\r\n") {
                break Some(position);
            }
            match connexion.read(&mut morceau).await {
                Ok(0) | Err(_) => break None,
                Ok(lu) => tampon.extend_from_slice(&morceau[..lu]),
            }
        };
        let Some(fin_tete) = fin_tete else {
            return;
        };
        let entete = String::from_utf8_lossy(&tampon[..fin_tete]).into_owned();
        let longueur: usize = entete
            .lines()
            .find_map(|ligne| {
                let (nom, valeur) = ligne.split_once(':')?;
                nom.trim()
                    .eq_ignore_ascii_case("content-length")
                    .then(|| valeur.trim().parse().ok())?
            })
            .unwrap_or(0);
        let mut corps = tampon.split_at(fin_tete).1.get(4..).unwrap_or(&[]).to_vec();
        while corps.len() < longueur {
            match connexion.read(&mut morceau).await {
                Ok(0) | Err(_) => return,
                Ok(lu) => corps.extend_from_slice(&morceau[..lu]),
            }
        }
        let Ok(message) = serde_json::from_slice::<serde_json::Value>(&corps) else {
            return;
        };
        let methode = message
            .get("method")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let identifiant = message.get("id").cloned();
        let (statut, contenu) = match methode {
            "initialize" => (
                "200 OK",
                Some(serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": identifiant,
                    "result": {
                        "protocolVersion": "2025-11-25",
                        "capabilities": {"tools": {}},
                        "serverInfo": {"name": "vanyline-sandbox-factrice", "version": "0.0.0"},
                    },
                })),
            ),
            "tools/list" => (
                "200 OK",
                Some(serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": identifiant,
                    "result": {"tools": []},
                })),
            ),
            _ if identifiant.is_none() => ("202 Accepted", None),
            _ => (
                "200 OK",
                Some(serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": identifiant,
                    "error": {"code": -32601, "message": "method not found"},
                })),
            ),
        };
        let avec_contenu = contenu.is_some();
        let corps_texte = contenu.map(|valeur| valeur.to_string()).unwrap_or_default();
        let type_contenu = if avec_contenu {
            "content-type: application/json\r\n"
        } else {
            ""
        };
        let reponse = format!(
            "HTTP/1.1 {statut}\r\n{type_contenu}content-length: {}\r\nconnection: close\r\n\r\n{corps_texte}",
            corps_texte.len()
        );
        let _ = connexion.write_all(reponse.as_bytes()).await;
        let _ = connexion.shutdown().await;
    }

    /// Pose le toolset du catalogue `G_del`, en version active, déclarant `delegate` en
    /// dépendance — DEC-32 : le pad n'atteint le module brut que par un toolset qui le
    /// déclare. Pose directe hors hook, même motif que le `put_active_toolset` de
    /// miryad-core (le hook de sauvegarde refuse une dépendance brute ; l'assemblage la
    /// monte dès que la table de délégation est câblée).
    async fn poser_toolset_delegation(db: &DatabaseConnection) {
        use miryad_core::lymaille::definitions::toolset as catalogue_toolset;
        let definition = lymaille::Toolset::new(
            "G_del".to_string(),
            "toolset du test de délégation".to_string(),
            vynil_core::Semver::parse("1.0.0").expect("la version de fixture se parse"),
            "import \"delegate\" as d;\nfn nb() { d::agents().len() }\nfn nom(i) { d::agents()[i] }\nfn lancer(nom, texte) { d::start(nom, texte) }\nfn bilan(id) { let r = d::wait(id); r.state + \":\" + r.result.verdict }"
                .to_string(),
        )
        .expect("le toolset se construit")
        .with_dependency("delegate".to_string())
        .expect("une dependance distincte est acceptee");
        catalogue_toolset::ActiveModel {
            id: NotSet,
            toolset_id: Set("G_del".to_string()),
            version: Set("1.0.0".to_string()),
            active: Set(Some(
                serde_json::to_value(&definition).expect("l'actif se serialise"),
            )),
            draft: Set(None),
            created_at: Set(chrono::Utc::now()),
        }
        .insert(db)
        .await
        .expect("la ligne active de toolset se pose");
    }

    /// Pose le contexte privé `moncontexte` d'Ana listant `G_del` — DEC-32 : la liste du
    /// contexte est la source des toolsets de la session. Le nom est sans tiret
    /// (`identity::classify` ne relit jamais un identifiant à `-`).
    async fn poser_contexte_delegation(db: &DatabaseConnection, owner: i32) {
        use miryad_core::lymaille::definitions::user_context as contexte_prive;
        let contexte =
            lymaille::ToolsetContext::new("moncontexte".to_string(), lymaille::ContextLevel::User)
                .expect("le contexte se construit")
                .with_toolset("G_del".to_string())
                .expect("la liste du contexte accepte le toolset");
        contexte_prive::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            name: Set("moncontexte".to_string()),
            context: Set(serde_json::to_value(&contexte).expect("le contexte se serialise")),
            context_type: Set(None),
            created_at: Set(chrono::Utc::now()),
        }
        .insert(db)
        .await
        .expect("la ligne de contexte se pose");
    }

    /// Pose l'agent principal `dev` (nature `Work`, délégant vers `relecteur`) et le
    /// sous-agent `relecteur` (nature `Sub`, schéma de sortie présent, restriction de
    /// toolsets vide — un run délégué ne monte AUCUN toolset, `G_del` ne serait pas
    /// compilé dans son moteur), tous deux privés d'Ana et sur le profil `default`.
    // `pub(crate)` : les tests de `./host.rs` (run réel de délégation depuis la liste du
    // projet) posent les mêmes agents — même motif que `etat_de_test`.
    pub(crate) async fn poser_agents_delegation(db: &DatabaseConnection) {
        poser_agents_delegation_avec_restriction(db, Some(Vec::new())).await;
    }

    /// Même socle, sous-agent SANS restriction de toolsets (`None` — réglé par défaut) :
    /// le run délégué sélectionne la liste du contexte ; les toolsets que le sous-agent
    /// ne peut pas monter sont écartés avec un avis « toolset omitted », les autres lui
    /// sont donnés (miryad-core 0.11.1). Scenario « un sous-agent sans restriction de
    /// toolsets démarre » (`toolsets.sdd`, 0.2.0).
    // `pub(crate)` : le test de run réel de `./host.rs` pose le même sous-agent.
    pub(crate) async fn poser_agents_delegation_sans_restriction(db: &DatabaseConnection) {
        poser_agents_delegation_avec_restriction(db, None).await;
    }

    /// Le socle des deux fixtures : `dev` (Work, délégant vers `relecteur`) et `relecteur`
    /// (Sub, schéma de sortie présent), privés d'Ana sur le profil `default`. La
    /// restriction du sous-agent est `Some(liste)` (vide : aucun toolset monté) ou `None`
    /// (aucune restriction — la liste du contexte lui est donnée).
    async fn poser_agents_delegation_avec_restriction(
        db: &DatabaseConnection,
        restriction: Option<Vec<String>>,
    ) {
        use lymaille::AgentStore as _;
        let stores = miryad_core::lymaille::LymailleStores::new(db.clone(), "sub-ana");
        let principal = lymaille::AgentDefinition::new(
            "dev".to_string(),
            lymaille::AgentKind::Work,
            "le prompt".to_string(),
        )
        .with_profile("default".to_string())
        .with_delegable(vec!["relecteur".to_string()]);
        stores
            .agents()
            .put_agent(&principal)
            .await
            .expect("l'agent principal se pose");
        let mut sous_agent = lymaille::AgentDefinition::new(
            "relecteur".to_string(),
            lymaille::AgentKind::Sub,
            "le prompt".to_string(),
        )
        .with_profile("default".to_string())
        .with_output_schema(serde_json::json!({"type": "object"}));
        if let Some(restriction) = restriction {
            sous_agent = sous_agent.with_toolset_restriction(restriction);
        }
        stores
            .agents()
            .put_agent(&sous_agent)
            .await
            .expect("le sous-agent se pose");
    }

    /// Sème le profil `default` (celui des deux agents) et son fournisseur — adresse du
    /// faux serveur : le run de sous-agent y trouve son client d'inférence scripté. Auth
    /// `None` : aucune résolution de secret. Écriture de configuration réservée aux
    /// administrateurs (`miryad-core/store/catalog.rs`), même motif que
    /// `semer_configuration_modelle`.
    // `pub(crate)` : les tests de `./host.rs` (run réel de délégation depuis la liste du
    // projet) sèment le même profil sur le fournisseur scripté — même motif que
    // `etat_de_test`.
    pub(crate) async fn semer_profil_sur_fournisseur(db: &DatabaseConnection, adresse: &str) {
        use lymaille::{
            ModelProfile, ProfileStore as _, Provider, ProviderLevel, ProviderStore as _,
        };
        use miryad_core::users::{ADMIN_GROUP_NAME, resolve_user, sync_group_memberships};

        let admin = resolve_user(db, "sub-admin", None)
            .await
            .expect("compte administrateur créé");
        sync_group_memberships(db, admin.id, &[ADMIN_GROUP_NAME.to_string()])
            .await
            .expect("appartenance au groupe admin");
        let stores = miryad_core::lymaille::LymailleStores::new(db.clone(), "sub-admin");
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
                    adresse.to_string(),
                    None,
                    ProviderLevel::User,
                )
                .expect("des références simples font un provider"),
            )
            .await
            .expect("le fournisseur est semé");
    }

    /// Pose l'état de session (`Work`) lié au contexte — même motif que l'`inserer_session`
    /// de miryad-core : `assemble_session` lit la liste des toolsets dans l'état persisté
    /// (DEC-28), et le contexte stocké voyage jusqu'au run de sous-agent (issue #116).
    // `pub(crate)` : les tests de `./host.rs` (run réel de délégation depuis la liste du
    // projet) posent le même état de session — même motif que `etat_de_test`.
    pub(crate) async fn poser_etat_session(
        db: &DatabaseConnection,
        session: &lymaille::SessionId,
        contexte: &str,
    ) {
        use lymaille::{AgentRef, SessionState, SessionStore as _};
        let stores = miryad_core::lymaille::LymailleStores::new(db.clone(), "sub-ana");
        let etat = SessionState::new(
            session.clone(),
            AgentRef::new("dev", "empreinte"),
            contexte,
            std::collections::BTreeMap::new(),
            lymaille::Timestamp::from_millis(1_000_000),
        )
        .with_kind(lymaille::SessionKind::Work);
        stores
            .sessions()
            .save(&etat)
            .await
            .expect("l'état de session se sauve");
    }

    /// Tâche `0.2.0 (DEC-21)` (`mod.sdd`) : un agent principal avec un sous-agent autorisé
    /// voit le module `delegate` et le run aboutit avec un fournisseur scripté. Le verrou
    /// porte sur le séam `deps_assemblage_des_sessions` — sans la table de délégation au
    /// montage, le module `delegate` ne monte pas et le toolset qui le déclare est omis.
    // Un seul Scenario (`mod.sdd`, tâche `0.2.0`) : semis, assemblage, vision du module
    // `delegate` et run abouti dans un flux — le découper masquerait la couverture du
    // Scenario (précédent `routes_de_bout_en_bout` de `../api/usage.rs`).
    #[allow(clippy::too_many_lines)]
    #[tokio::test(flavor = "multi_thread")]
    async fn la_delegation_interactive_est_cablee() {
        use lymaille::{
            CancelHandle, Redactor, RunEnv, RunStatus, Scratchpad, ScriptErrorClass, SystemClock,
        };
        use miryad_core::lymaille::{
            CallerPrincipal, Identity, interactive::assemble::assemble_session,
        };

        miryad_core::lymaille::install_crypto_provider();
        let db = real_db().await;
        let ana = miryad_core::users::resolve_user(&db, "sub-ana", None)
            .await
            .expect("compte d'Ana créé");

        let fournisseur = FournisseurScripte::demarrer().await;
        poser_toolset_delegation(&db).await;
        poser_contexte_delegation(&db, ana.id).await;
        poser_agents_delegation(&db).await;
        semer_profil_sur_fournisseur(&db, fournisseur.adresse()).await;
        let session = lymaille::SessionId::new("s-delegation-cablee")
            .expect("l'identifiant de session est valide");
        poser_etat_session(&db, &session, "moncontexte").await;

        // Les dépendances d'assemblage par le séam de production — le SEUL constructeur
        // des dépendances (`mod.sdd`), hôte fourni comme en production.
        let hote: SharedHost = Arc::new(VnlLymailleHost::new(
            db.clone(),
            Arc::new(PorteurFactice::avec_project("ana", "p")),
        ));
        let assemble = deps_assemblage_des_sessions(Some(hote), db.clone(), None, None)
            .expect("les dépendances d'assemblage se montent");
        let caller: CallerPrincipal = Identity::new(db.clone())
            .resolve("sub-ana")
            .await
            .expect("principal relu");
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
            "`G_del` n'est pas omis — le module `delegate` est monté, avis : {:?}",
            assembled.notices()
        );

        let pad = Scratchpad::new(assembled.engine());
        let clock = SystemClock::new();
        let redactor = Redactor::default();
        let env = RunEnv::new("dev", &redactor, &clock);

        // DEC-32 : le module brut n'est jamais présenté au pad — l'appel direct échoue.
        let brut = pad
            .run("delegate::agents()", &CancelHandle::new(), &env)
            .await;
        assert!(
            matches!(brut.status(), RunStatus::Failed(ScriptErrorClass::NotFound)),
            "le module brut `delegate` n'est pas présenté au pad (DEC-32) : {:?}",
            brut.status()
        );

        // L'agent principal voit `delegate` par le toolset qui le déclare : la liste des
        // sous-agents autorisés lui est rendue.
        let nombre = pad.run("G_del::nb()", &CancelHandle::new(), &env).await;
        assert!(
            matches!(nombre.status(), RunStatus::Ok),
            "`delegate` répond via le toolset : {:?}",
            nombre.status()
        );
        assert_eq!(
            nombre.text().trim(),
            "1",
            "un sous-agent autorisé : {}",
            nombre.text()
        );
        let nom = pad.run("G_del::nom(0)", &CancelHandle::new(), &env).await;
        assert_eq!(nom.text().trim(), "relecteur", "le sous-agent est nommé");

        // Le run : lancé par `delegate`, il aboutit avec le fournisseur scripté —
        // `result::submit` conclut le collecteur, le run se termine valide.
        let lance = pad
            .run(
                "G_del::lancer(\"relecteur\", \"inspecter la chose\")",
                &CancelHandle::new(),
                &env,
            )
            .await;
        assert!(
            matches!(lance.status(), RunStatus::Ok),
            "`delegate::start` lance le run : {:?}",
            lance.status()
        );
        let run = lance.text().trim().to_string();
        assert!(!run.is_empty(), "`start` rend l'identifiant du run");
        let bilan = tokio::time::timeout(
            std::time::Duration::from_secs(30),
            pad.run(
                &format!("G_del::bilan(\"{run}\")"),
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
        assert_eq!(
            bilan.text().trim(),
            "valid:rapport-delegation",
            "le run aboutit avec le fournisseur scripté et le rapport soumis"
        );
    }

    /// Sème le profil `default` (le réglage `default_profile` absent retombe dessus) et
    /// son fournisseur — auth `None` : aucune résolution de secret, le client d'inférence
    /// est construit sans appel réseau. L'écriture de la configuration de modèle est
    /// réservée aux administrateurs (`miryad-core/store/catalog.rs`).
    async fn semer_configuration_modelle(db: &DatabaseConnection) {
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

    /// Lie l'utilisatrice `sub-ana` à l'owner `ana` — le projet et la sandbox sont à sa
    /// portée (`FR-2`).
    async fn lier_ana(db: &DatabaseConnection) {
        let ana = miryad_core::users::resolve_user(db, "sub-ana", None)
            .await
            .expect("compte d'Ana créé");
        owner_links::ActiveModel {
            id: NotSet,
            user_id: Set(ana.id),
            k8s_owner_name: Set(Some("ana".to_string())),
        }
        .insert(db)
        .await
        .expect("lien d'owner posé");
    }

    /// Pose une ligne `project-subagents` VIDE pour `sub-ana` sur `project` — fixture des
    /// tests hors délégation (`host.sdd`, 0.2.0 « validateur d'office ») : sans elle, le
    /// validateur s'applique d'office, nomme `G_delegate` dans les contextes `H_` du projet
    /// et le module `delegate` — qui ne se monte que pour une liste non vide — est omis à
    /// l'assemblage avec un avis d'omission.
    async fn poser_ligne_subagents_vide_pour_ana(db: &DatabaseConnection, project: &str) {
        let owner = miryad_core::users::resolve_user(db, "sub-ana", None)
            .await
            .expect("compte d'Ana résolu");
        crate::db::entities::project_subagents::Entity::insert(
            crate::db::entities::project_subagents::ActiveModel {
                id: NotSet,
                owner_id: Set(owner.id),
                project: Set(project.to_string()),
                agents: Set(serde_json::json!([])),
                created_at: Set(Utc::now()),
            },
        )
        .exec(db)
        .await
        .expect("la ligne de sous-agents vide se pose");
    }

    /// `AppState` de test (même forme que `state_sur` de `../main.rs`) : aucun appel réseau
    /// ni cluster — il ne sert qu'au montage des modules d'hôte `domain` et `workflows`
    /// (`./domain_module.sdd`, `./workflows_module.sdd`), dont les fonctions ne sont pas
    /// invoquées ici. `pub(crate)` : les tests de `./host.rs` (sessions assemblées sur un
    /// `H_` qui nomme `G_workflows`) en montent les modules.
    pub(crate) fn etat_de_test(db: sea_orm::DatabaseConnection) -> AppState {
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

    /// Une session assemblée pour de vrai (`AC-9`) : l'agent appelle une fonction de
    /// `G_resources` ; la fonction sandbox n'atteint le serveur MCP factice que
    /// sur la session sandbox (`NotFound` ailleurs — module non monté). Aucun avis
    /// d'omission ne subsiste : le module d'hôte `domain` est monté (l'`AppState` est
    /// fourni au montage — `./domain_module.sdd`, tâche « Montage »), donc l'avis
    /// transitoire de `G_domain` sur `G_home`, toléré tant que le module
    /// n'était pas monté, n'est plus admis.
    async fn verifier_session_ac9(
        assemble: &miryad_core::lymaille::interactive::assemble::AssembleDeps,
        caller: &miryad_core::lymaille::CallerPrincipal,
        anse: &miryad_core::lymaille::interactive::manager::SessionHandle,
        id_sandbox: &str,
    ) {
        use lymaille::{
            CancelHandle, Redactor, RunEnv, RunStatus, Scratchpad, ScriptErrorClass, SystemClock,
        };
        use miryad_core::lymaille::interactive::assemble::assemble_session;

        let assembled = assemble_session(
            assemble,
            caller,
            anse.kind,
            &anse.agent_id,
            &anse.id,
            None,
            None,
        )
        .await
        .unwrap_or_else(|erreur| panic!("la session {} s'assemble : {erreur}", anse.context));
        for avis in assembled.notices() {
            assert!(
                !avis.contains("omitted"),
                "aucun avis d'omission n'est toléré (le module d'hôte `domain` est \
                 monté, `./domain_module.sdd`) : {avis}"
            );
        }
        let pad = Scratchpad::new(assembled.engine());
        let clock = SystemClock::new();
        let redactor = Redactor::default();
        let env = RunEnv::new(anse.agent_id.as_str(), &redactor, &clock);
        let sortie = pad
            .run("G_resources::describe()", &CancelHandle::new(), &env)
            .await;
        assert!(
            matches!(sortie.status(), RunStatus::Ok),
            "l'agent de {} appelle une fonction de `G_resources` : {:?}",
            anse.context,
            sortie.status()
        );
        let sortie = pad
            .run(
                "G_sandbox::read_file(#{path: \"a\"})",
                &CancelHandle::new(),
                &env,
            )
            .await;
        if anse.context == id_sandbox {
            assert!(
                matches!(sortie.status(), RunStatus::Ok),
                "l'agent de la sandbox appelle son outil : {:?}",
                sortie.status()
            );
        } else {
            assert!(
                matches!(
                    sortie.status(),
                    RunStatus::Failed(ScriptErrorClass::NotFound)
                ),
                "l'agent de {} ne voit pas le toolset sandbox : {:?}",
                anse.context,
                sortie.status()
            );
        }
    }
}
