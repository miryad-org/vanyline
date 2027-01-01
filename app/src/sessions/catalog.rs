//! Catalogue publié au démarrage — contrat : `catalog.sdd`.
//!
//! Deux contextes stockés `G_home` / `G_config` (types du même nom, nature et agent par
//! défaut portés par le type) et les agents `G_*`, publiés create-only idempotents
//! (`DEC-7`, `FR-6`), plus la table compilée écran → agent pour les contextes `H_` (`DEC-6`).

use lymaille::{
    AgentDefinition, AgentKind, ContextLevel, ContextType, SessionKind, ToolsetContext,
};
use miryad_core::lymaille::host::ScriptGrants;
use miryad_core::lymaille::store::publish::{
    Provenance, ensure_agent, ensure_catalog_context, ensure_context_type,
};
use sea_orm::DatabaseConnection;

use super::host::{parse_project_id, parse_sandbox_id};
use super::toolsets::{self, G_VANYLINE_RESOURCES};
use crate::error::AppError;

/// Source déclarée de la publication : la marque `managed_by` des lignes publiées.
const SOURCE_CATALOGUE: &str = "vanyline";
/// Règle du point-virgule Rhai, consignée dans les cinq prompts d'agent
/// (`catalog.sdd`, Scenario « les agents connaissent la règle du point-virgule »,
/// 2026-12-24 ; `G_validator`, `catalog.sdd` `Must` 0.2.0).
const REGLE_POINT_VIRGULE: &str = " En Rhai, le point-virgule `;` est OBLIGATOIRE entre deux instructions : il ne s'omet que sur la dernière expression, pour retourner sa valeur. Un `let` seul n'est pas une valeur : `let x = f()` ne retourne rien (`()`), écris `f()` ou `let x = f(); x`. Un saut de ligne ne remplace jamais `;`. Un objet s'écrit `#{ clé: valeur }` (avec `#` ; `{ }` seul est un bloc, et l'erreur parle alors à tort de `;`). Exemple :\nlet p = G_domain::list_projects(#{});\nlet r = #{ total: p.len(), projets: p };\nr";

/// Version du schéma du type de contexte (champ `version` du `ContextType` lymaille), sans
/// rapport avec la version de provenance de la publication.
const VERSION_TYPE: &str = "1.0.0";

/// Publie le catalogue par défaut, à la version de l'app (`CARGO_PKG_VERSION`) : relancé, c'est
/// un no-op ; à une version supérieure, les lignes gérées non modifiées sont mises à jour et
/// les lignes d'un administrateur — ou modifiées par lui — restent intactes (`FR-6`, sémantique
/// de `miryad_core::lymaille::store::publish`). Ouverture par tout utilisateur authentifié
/// (`DEC-7`) : les lignes du catalogue sont `Public` en lecture chez miryad-core et le contexte
/// ne porte pas de groupes. Branché au démarrage en B9 (`mod.sdd` Tasks).
pub(crate) async fn ensure_catalog(db: &DatabaseConnection) -> Result<(), AppError> {
    ensure_catalog_version(db, env!("CARGO_PKG_VERSION")).await
}

/// [`ensure_catalog`] à une version de provenance explicite — seam des tests de montée de
/// version.
pub(crate) async fn ensure_catalog_version(
    db: &DatabaseConnection,
    version: &str,
) -> Result<(), AppError> {
    let provenance = Provenance {
        source: SOURCE_CATALOGUE.to_string(),
        version: version.to_string(),
    };
    // Les toolsets avant les contextes (`catalog.sdd` `Must`) : les contextes publiés
    // nomment `G_resources` — publié d'abord, ils le référencent toujours.
    // Le renommage « noms courts » (`toolsets.sdd`, Scenario « les définitions et leurs
    // références suivent le renommage ») précède TOUTE publication : publier avant
    // reviendrait à créer les noms courts à côté des définitions `G_vanyline_*` d'une
    // installation antérieure, qui garderaient alors leur vieux nom.
    toolsets::renommer_avant_publication(db).await?;
    toolsets::publier_toolsets(db, &provenance).await?;
    publier_type(db, &provenance, G_HOME, G_VANYLINE_HOME, SessionKind::Work).await?;
    // `G_home` nomme `G_ui` et `G_domain` en plus (`catalog.sdd` `Must`,
    // `dsd/app/sessions.md#DEC-15`), `G_agent_choices` (Scenario « les choix
    // d'agent à l'accueil et à la configuration » 0.2.0, `./choices_module.sdd`)
    // et `G_todo` (`toolsets.sdd`, `G_todo` 0.2.0, Scenario « la todo est offerte
    // aux agents » : la liste de tâches est offerte à l'accueil comme aux écrans
    // productifs) ; `G_config` nomme `G_ui` et `G_authoring` en plus (`catalog.sdd`,
    // Scenario « aide de l'agent de configuration (0.1.1) ») et `G_agent_choices`
    // (même Scenario 0.2.0) — JAMAIS `G_todo` (Scenario « la todo est offerte aux
    // agents », `toolsets.sdd`).
    publier_contexte(
        db,
        &provenance,
        G_HOME,
        &[
            toolsets::G_VANYLINE_UI,
            toolsets::G_VANYLINE_DOMAIN,
            toolsets::G_VANYLINE_AGENT_CHOICES,
            toolsets::G_VANYLINE_TODO,
        ],
    )
    .await?;
    publier_type(
        db,
        &provenance,
        G_CONFIG,
        G_VANYLINE_CONFIG,
        SessionKind::Config,
    )
    .await?;
    publier_contexte(
        db,
        &provenance,
        G_CONFIG,
        &[
            toolsets::G_VANYLINE_UI,
            toolsets::G_VANYLINE_AUTHORING,
            toolsets::G_VANYLINE_AGENT_CHOICES,
        ],
    )
    .await?;
    // Types d'écran sans contexte stocké : ils portent les `script_grants` des contextes `H_…`
    // (`host.sdd`, ticket #70).
    publier_type(
        db,
        &provenance,
        G_PROJECT,
        G_VANYLINE_PROJECT,
        SessionKind::Work,
    )
    .await?;
    publier_type(
        db,
        &provenance,
        G_SANDBOX,
        G_VANYLINE_SANDBOX,
        SessionKind::Work,
    )
    .await?;
    publier_agents_par_defaut(db, &provenance).await?;
    Ok(())
}

/// Publication des agents par défaut (`catalog.sdd`) — les quatre agents
/// d'écran (boucle extraite de [`ensure_catalog_version`], borne de lignes de
/// `clippy::too_many_lines`) puis le sous-agent `G_validator` (`catalog.sdd`
/// `Must` 0.2.0, « validateur livré »), publié à part : sa définition porte une
/// restriction de toolsets et un schéma de sortie.
async fn publier_agents_par_defaut(
    db: &DatabaseConnection,
    provenance: &Provenance,
) -> Result<(), AppError> {
    for (id, nature, prompt) in [
        (
            G_VANYLINE_HOME,
            AgentKind::Work,
            format!("Agent productif par défaut de l'accueil de vanyline.{REGLE_POINT_VIRGULE}"),
        ),
        (G_VANYLINE_CONFIG, AgentKind::Config, prompt_configuration()),
        (
            G_VANYLINE_PROJECT,
            AgentKind::Work,
            format!(
                "Agent productif par défaut des projets de vanyline. \
                 En début de tâche, consulte la mémoire du projet avec \
                 `memory_shared::list()`. \
                 Note sans attendre qu'on te le demande tout fait durable du projet \
                 appris en travaillant — décision, convention, piège, commande — avec \
                 `memory_shared::create(id, titre, corps)`, ou avec \
                 `memory_shared::update` si `memory_shared::list()` porte déjà le sujet. \
                 N'y consigne jamais de secret. \
                 La mémoire utilisateur est en lecture seule : `memory_user::list()` \
                 et `memory_user::read` seulement.{REGLE_POINT_VIRGULE}"
            ),
        ),
        (
            G_VANYLINE_SANDBOX,
            AgentKind::Work,
            format!(
                "Agent productif par défaut des sandboxes de vanyline. \
                 En début de tâche, consulte la mémoire du projet avec \
                 `memory_shared::list()`. \
                 Note sans attendre qu'on te le demande tout fait durable du projet \
                 appris en travaillant — décision, convention, piège, commande — avec \
                 `memory_shared::create(id, titre, corps)`, ou avec \
                 `memory_shared::update` si `memory_shared::list()` porte déjà le sujet. \
                 N'y consigne jamais de secret. \
                 La mémoire utilisateur est en lecture seule : `memory_user::list()` \
                 et `memory_user::read` seulement.{REGLE_POINT_VIRGULE}"
            ),
        ),
    ] {
        publier_agent(db, provenance, id, nature, &prompt).await?;
    }
    publier_validateur(db, provenance).await?;
    Ok(())
}

/// Publie le sous-agent `G_validator` (`catalog.sdd`, `Must` 0.2.0,
/// « validateur livré ») : nature `sub`, SANS profil (le profil vient de
/// `default_profile` de l'hôte, `host.sdd`), restriction de toolsets à
/// `G_review` et `G_specdd`, schéma de sortie [`schema_validateur`]. Un
/// sous-agent sans schéma de sortie n'est jamais délégable — le sien est
/// obligatoire. Consommé par [`publier_agents_par_defaut`].
///
/// # Errors
///
/// [`crate::error::AppError::InternalError`] citant `VNL-APP-SES-108` quand la
/// publication est refusée — même fatalité que les autres agents.
async fn publier_validateur(
    db: &DatabaseConnection,
    provenance: &Provenance,
) -> Result<(), AppError> {
    let definition = AgentDefinition::new(
        G_VANYLINE_VALIDATOR.to_string(),
        AgentKind::Sub,
        prompt_validateur(),
    )
    .with_toolset_restriction(vec![
        toolsets::G_VANYLINE_REVIEW.to_string(),
        toolsets::G_VANYLINE_SPECDD.to_string(),
    ])
    .with_output_schema(schema_validateur());
    ensure_agent(db, provenance, &definition)
        .await
        .map(|_| ())
        .map_err(panne_crate)
}

/// Schéma de sortie du validateur (`catalog.sdd`, `Must` 0.2.0) :
/// `{type: object, properties: {verdict: chaîne énumérée `PASS`/`FAIL`,
/// ecarts: tableau de chaînes, tests: tableau de chaînes}, required: les
/// trois clés}` — la forme que `result::submit` du sous-agent doit soumettre.
fn schema_validateur() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "verdict": {"type": "string", "enum": ["PASS", "FAIL"]},
            "ecarts": {"type": "array", "items": {"type": "string"}},
            "tests": {"type": "array", "items": {"type": "string"}},
        },
        "required": ["verdict", "ecarts", "tests"],
    })
}

/// Prompt du sous-agent `G_validator` (`catalog.sdd`, `Must` 0.2.0) : la
/// vérification du projet est déjà calculée, la lire par `code_health` (attendre
/// que la phase ne soit plus en cours ni en attente) puis ses détails ; relire
/// les fichiers modifiés face à la demande ; ne rien modifier ; signaler dans
/// `ecarts` ce que le rapport ne couvre pas, sans le donner pour vérifié ;
/// `FAIL` au moindre échec ou si la santé est indisponible ; plus la règle du
/// point-virgule. Utilisé par [`publier_validateur`] et lu tel quel par les
/// tests du catalogue.
fn prompt_validateur() -> String {
    format!(
        "Sous-agent de validation des projets de vanyline. \
         La vérification du projet est déjà calculée : lis-la par \
         `code_health` (attendre que la phase ne soit plus en cours ni en \
         attente), puis ses détails. Relis les fichiers modifiés face à la \
         demande. Ne rien modifier. Signale dans `ecarts` ce que le rapport \
         ne couvre pas, sans le donner pour vérifié. Rends `FAIL` au moindre \
         échec ou si la santé est indisponible.{REGLE_POINT_VIRGULE}"
    )
}

/// Prompt de l'agent `G_config` — consignes de mémoire (`catalog.sdd` `Must` du
/// 2026-12-23), lecture des skills avant d'écrire (Scenario « aide de l'agent de
/// configuration (0.1.1) ») et consigne « chercher d'abord » (Scenario « l'agent de
/// configuration cherche avant d'agir »). Utilisé par [`publier_agents_par_defaut`] et
/// lu tel quel par les tests du catalogue.
fn prompt_configuration() -> String {
    format!(
        "Agent de configuration par défaut de vanyline. \
         Commence toute demande par `find(\"mots de la demande\")` dans `rhai_pad`, \
         puis lis les skills rendus avant d'écrire quoi que ce soit ; si une \
         inspection est refusée ou échoue, dis-le à l'utilisateur sans réessayer. \
         Conserve les préférences durables que l'utilisateur exprime : \
         écris-les avec `memory_user::create` — ce contexte de configuration \
         autorise l'écriture dans la mémoire utilisateur ; \
         avant d'écrire un toolset, lis le skill `toolset-authoring` ; \
         avant d'exploiter l'historique des sessions, lis le skill \
         `config-sessions`. Tu disposes de `rhai_prod_inspect` pour \
         découvrir les modules et les serveurs MCP sans rien exécuter \
         (skill `config-sessions`) : ouvre d'abord la cible dans `rhai_pad` \
         avec `inspect::open_context(agent, contexte)` ou \
         `inspect::open_session(id)` (pour l'accueil : \
         `inspect::open_context(\"G_home\", \"G_home\")`), puis explore-la \
         dans `rhai_prod_inspect`, qui ne sait pas l'ouvrir lui-même.{REGLE_POINT_VIRGULE}"
    )
}

/// Correspondance compilée écran → agent pour les contextes `H_` (`DEC-6`) ; `None` pour un
/// contexte stocké, dont la nature et l'agent viennent du type lui-même (`Exposes`). La table
/// n'est ni administrable ni lisible par une session `Config` : constante compilée, isolée ici.
/// Appelant de production = l'ouverture par écran (tranche DEC-8, frontend + relais) ; B9 la
/// branche côté tests — tooling.sdd
#[allow(dead_code)]
#[must_use]
pub(crate) fn agent_pour_contexte(context: &str) -> Option<&'static str> {
    if parse_project_id(context).is_some() {
        return Some(G_VANYLINE_PROJECT);
    }
    if parse_sandbox_id(context).is_some() {
        return Some(G_VANYLINE_SANDBOX);
    }
    None
}

/// Publie le type de contexte `nom` : schéma minimal sans paramètre, nature et agent par
/// défaut portés par le type (`FR-6`), `allowed_agents` = l'agent par défaut (condition de
/// l'ouverture par défaut chez miryad-core), `script_grants` vides (aucun droit de script par
/// défaut, `widgets#OI-3`). La colonne `context_type` des contextes référence le type par ce
/// nom `G_` : c'est ce que résout l'ouverture de session de miryad-core.
async fn publier_type(
    db: &DatabaseConnection,
    provenance: &Provenance,
    nom: &str,
    agent: &str,
    nature: SessionKind,
) -> Result<(), AppError> {
    let definition = serde_json::from_value::<ContextType>(serde_json::json!({
        "name": nom,
        "version": VERSION_TYPE,
        "schema": { "type": "object" },
        "roles": [],
        "includes": [],
        "default_agent": agent,
        "session_kind": nature,
    }))
    .map_err(panne_crate)?;
    ensure_context_type(
        db,
        provenance,
        &definition,
        &[agent.to_string()],
        &ScriptGrants::default(),
    )
    .await
    .map(|_| ())
    .map_err(panne_crate)
}

/// Publie le contexte `nom`, de niveau `Shared`, référencé par son propre nom comme type
/// (`DEC-7`) : aucun paramètre, aucun rôle, le toolset des ressources nommé, et les
/// toolsets `en_plus` (`catalog.sdd` `Must`, `FR-13`, `DEC-12`,
/// `dsd/app/sessions.md#DEC-15` — `G_home` nomme `G_ui` et `G_domain` en plus,
/// `G_config` nomme `G_ui` et `G_authoring` en plus) ; aucun des deux contextes
/// d'écran ne nomme `G_sandbox`.
async fn publier_contexte(
    db: &DatabaseConnection,
    provenance: &Provenance,
    nom: &str,
    en_plus: &[&str],
) -> Result<(), AppError> {
    let mut contexte = ToolsetContext::new(nom.to_string(), ContextLevel::Shared)
        .and_then(|c| c.with_toolset(G_VANYLINE_RESOURCES.to_string()))
        .map_err(panne_crate)?;
    for toolset in en_plus {
        contexte = contexte
            .with_toolset((*toolset).to_string())
            .map_err(panne_crate)?;
    }
    ensure_catalog_context(db, provenance, &contexte, Some(nom))
        .await
        .map(|_| ())
        .map_err(panne_crate)
}

/// Publie l'agent `id` : définition minimale — nom, nature, prompt de consignes (mémoire :
/// `catalog.sdd` `Must` du 2026-12-23), **sans profil** (le profil vient de `default_profile`
/// de l'hôte, `host.sdd`).
async fn publier_agent(
    db: &DatabaseConnection,
    provenance: &Provenance,
    id: &str,
    nature: AgentKind,
    prompt: &str,
) -> Result<(), AppError> {
    let definition = AgentDefinition::new(id.to_string(), nature, prompt.to_string());
    ensure_agent(db, provenance, &definition)
        .await
        .map(|_| ())
        .map_err(panne_crate)
}

/// Panne de publication ou de construction d'une définition — implémentation interne à l'app,
/// jamais un refus d'appel utilisateur.
fn panne_crate(cause: impl std::fmt::Display) -> AppError {
    AppError::InternalError(format!(
        "VNL-APP-SES-108: catalogue — publication refusée: {cause}"
    ))
}

/// Identifiant du contexte de l'accueil (`DEC-7`).
pub(crate) const G_HOME: &str = "G_home";
/// Identifiant du contexte de configuration (`DEC-7`).
pub(crate) const G_CONFIG: &str = "G_config";
/// Type de contexte porteur des `script_grants` des écrans projet (`host.sdd`, #70).
pub(crate) const G_PROJECT: &str = "G_project";
/// Type de contexte porteur des `script_grants` des écrans sandbox (`host.sdd`, #70).
pub(crate) const G_SANDBOX: &str = "G_sandbox";
/// Agent productif par défaut de l'accueil (`DEC-6`, `DEC-7`).
pub(crate) const G_VANYLINE_HOME: &str = "G_home";
/// Agent de configuration par défaut (`DEC-7`).
pub(crate) const G_VANYLINE_CONFIG: &str = "G_config";
/// Agent productif par défaut des projets — désigné par la table écran → agent (`DEC-6`).
pub(crate) const G_VANYLINE_PROJECT: &str = "G_project";
/// Agent productif par défaut des sandboxes — désigné par la table écran → agent (`DEC-6`).
pub(crate) const G_VANYLINE_SANDBOX: &str = "G_sandbox";
/// Sous-agent de validation d'office (`catalog.sdd`, `Must` 0.2.0) : nature `sub`,
/// restriction `G_review` et `G_specdd`, schéma de sortie `{verdict, ecarts, tests}` ;
/// nommé par défaut quand un contexte `H_` n'a pas de ligne `project-subagents`
/// (`host.sdd`, « validateur d'office »).
pub(crate) const G_VANYLINE_VALIDATOR: &str = "G_validator";

#[cfg(test)]
mod tests {
    use super::*;

    use crate::db::test_support::real_db;
    use crate::sessions::host::{h_project_id, h_sandbox_id};
    use crate::sessions::toolsets::{
        G_VANYLINE_AGENT_CHOICES, G_VANYLINE_ARTIFACTS, G_VANYLINE_DELEGATE, G_VANYLINE_DOMAIN,
        G_VANYLINE_FEEDS, G_VANYLINE_PROJECT_SANDBOXES, G_VANYLINE_RESOURCES, G_VANYLINE_REVIEW,
        G_VANYLINE_SANDBOX, G_VANYLINE_SPECDD, G_VANYLINE_TODO, G_VANYLINE_UI,
        G_VANYLINE_WORKFLOWS,
    };
    use chrono::{DateTime, Utc};
    use lymaille::{AgentDefinition, AgentKind, ContextType, SessionKind, ToolsetContext};
    use miryad_core::lymaille::definitions::{agent, catalog_context, context_type, toolset};
    use sea_orm::EntityTrait;
    use sea_orm::QueryFilter;
    use sea_orm::{ActiveValue::NotSet, ActiveValue::Set, ColumnTrait};

    /// Identifiants attendus au catalogue : quatre types (dont `G_project`/`G_sandbox`, sans
    /// contexte stocké), deux contextes, cinq agents (les quatre agents d'écran et le
    /// sous-agent `G_validator`, `catalog.sdd` 0.2.0).
    const TYPES_ATTENDUS: [&str; 4] = [G_HOME, G_CONFIG, G_PROJECT, G_SANDBOX];
    const CONTEXTES_ATTENDUS: [&str; 2] = [G_HOME, G_CONFIG];
    const AGENTS_ATTENDUS: [&str; 5] = [
        G_VANYLINE_CONFIG,
        G_VANYLINE_HOME,
        G_VANYLINE_PROJECT,
        G_VANYLINE_SANDBOX,
        G_VANYLINE_VALIDATOR,
    ];

    /// Snapshot du catalogue : `(table, identifiant, created_at)` de chaque ligne, trié — la
    /// preuve d'idempotence compare les lignes elles-mêmes, pas seulement les comptes. Les
    /// toolsets publiés par `./toolsets.rs` y entrent aussi (même contrat create-only).
    async fn snapshot(db: &DatabaseConnection) -> Vec<(String, String, DateTime<Utc>)> {
        let mut lignes = Vec::new();
        for ligne in agent::Entity::find().all(db).await.unwrap() {
            lignes.push(("agents".to_string(), ligne.agent_id, ligne.created_at));
        }
        for ligne in context_type::Entity::find().all(db).await.unwrap() {
            lignes.push(("types".to_string(), ligne.name, ligne.created_at));
        }
        for ligne in catalog_context::Entity::find().all(db).await.unwrap() {
            lignes.push(("contextes".to_string(), ligne.name, ligne.created_at));
        }
        for ligne in toolset::Entity::find().all(db).await.unwrap() {
            lignes.push(("toolsets".to_string(), ligne.toolset_id, ligne.created_at));
        }
        lignes.sort();
        lignes
    }

    /// Scenario « démarrage répété idempotent (`AC-4`) » : trois démarrages sur une base vide
    /// laissent exactement les entrées attendues, sans doublon ni variante datée.
    #[tokio::test]
    async fn demarrage_repete_idempotent() {
        let db = real_db().await;
        ensure_catalog(&db)
            .await
            .expect("premier démarrage publie le catalogue");
        let premier = snapshot(&db).await;
        ensure_catalog(&db).await.expect("second démarrage");
        ensure_catalog(&db).await.expect("troisième démarrage");
        let troisieme = snapshot(&db).await;
        assert_eq!(
            premier, troisieme,
            "relancer n'ajoute ni ne duplique rien, aucune variante datée"
        );

        let noms = |mut noms: Vec<String>| {
            noms.sort();
            noms
        };
        let attendus = |noms_attendus: &[&str]| {
            noms(noms_attendus.iter().map(|nom| (*nom).to_string()).collect())
        };
        assert_eq!(
            noms(
                context_type::Entity::find()
                    .all(&db)
                    .await
                    .unwrap()
                    .into_iter()
                    .map(|ligne| ligne.name)
                    .collect(),
            ),
            attendus(&TYPES_ATTENDUS),
            "exactement quatre types de contexte"
        );
        assert_eq!(
            noms(
                catalog_context::Entity::find()
                    .all(&db)
                    .await
                    .unwrap()
                    .into_iter()
                    .map(|ligne| ligne.name)
                    .collect(),
            ),
            attendus(&CONTEXTES_ATTENDUS),
            "exactement deux contextes stockés"
        );
        assert_eq!(
            noms(
                agent::Entity::find()
                    .all(&db)
                    .await
                    .unwrap()
                    .into_iter()
                    .map(|ligne| ligne.agent_id)
                    .collect(),
            ),
            attendus(&AGENTS_ATTENDUS),
            "exactement cinq agents"
        );
        assert_eq!(
            noms(
                toolset::Entity::find()
                    .all(&db)
                    .await
                    .unwrap()
                    .into_iter()
                    .map(|ligne| ligne.toolset_id)
                    .collect(),
            ),
            attendus(&[
                G_VANYLINE_RESOURCES,
                G_VANYLINE_SANDBOX,
                G_VANYLINE_ARTIFACTS,
                G_VANYLINE_UI,
                G_VANYLINE_DOMAIN,
                G_VANYLINE_SPECDD,
                G_VANYLINE_WORKFLOWS,
                G_VANYLINE_FEEDS,
                // Scenario « toolset d'écriture pour la configuration »
                // (`toolsets.sdd`, 0.1.1) : le neuvième toolset.
                "G_authoring",
                // `G_delegate` (`toolsets.sdd`, 0.2.0, `dsd/app/sessions.md#DEC-21`) :
                // le dixième toolset, dépendance du module brut `delegate`.
                G_VANYLINE_DELEGATE,
                // `G_project_sandboxes` (`toolsets.sdd`, 0.2.0,
                // `dsd/app/sessions.md#FR-21`) : le onzième toolset, dépendance du
                // module d'hôte `project_sandboxes`.
                G_VANYLINE_PROJECT_SANDBOXES,
                // `G_agent_choices` (`toolsets.sdd`, 0.2.0,
                // `./choices_module.sdd`) : le douzième toolset, dépendance du
                // module d'hôte `agent_choices`.
                G_VANYLINE_AGENT_CHOICES,
                // `G_review` (`toolsets.sdd`, 0.2.0) : le treizième toolset,
                // lecture seule — dépendance `sandbox`, rôle optionnel.
                G_VANYLINE_REVIEW,
                // `G_todo` (`toolsets.sdd`, 0.2.0) : le quatorzième toolset,
                // dépendance du module natif `todo` de miryad-core.
                G_VANYLINE_TODO,
            ]),
            "exactement les quatorze toolsets du catalogue"
        );
    }

    /// Scenario « les contextes d'écran nomment leur toolset » (`catalog.sdd`) — après
    /// `ensure_catalog`, `G_config` nomme exactement `G_resources`, `G_ui`,
    /// `G_authoring` et `G_agent_choices`, et `G_home` nomme exactement `G_resources`,
    /// `G_ui`, `G_domain`, `G_agent_choices` et `G_todo` (`toolsets.sdd`, `G_todo`
    /// 0.2.0, Scenario « la todo est offerte aux agents » : `G_config` ne le liste
    /// PAS — `dsd/app/sessions.md#DEC-15`, Scenario « les choix d'agent à l'accueil et
    /// à la configuration » 0.2.0). Aucun des deux contextes ne nomme `G_sandbox`.
    #[tokio::test]
    async fn les_contextes_d_ecran_nomment_leur_toolset() {
        let db = real_db().await;
        ensure_catalog(&db).await.expect("démarrage");
        for (nom, attendus) in [
            (
                G_CONFIG,
                vec![
                    G_VANYLINE_RESOURCES.to_string(),
                    G_VANYLINE_UI.to_string(),
                    "G_authoring".to_string(),
                    G_VANYLINE_AGENT_CHOICES.to_string(),
                ],
            ),
            (
                G_HOME,
                vec![
                    G_VANYLINE_RESOURCES.to_string(),
                    G_VANYLINE_UI.to_string(),
                    G_VANYLINE_DOMAIN.to_string(),
                    G_VANYLINE_AGENT_CHOICES.to_string(),
                    // `G_todo` (`toolsets.sdd`, 0.2.0, Scenario « la todo est offerte
                    // aux agents ») : nommé par l'accueil, jamais par la configuration.
                    G_VANYLINE_TODO.to_string(),
                ],
            ),
        ] {
            let contexte = catalog_context::Entity::find()
                .filter(catalog_context::Column::Name.eq(nom))
                .one(&db)
                .await
                .unwrap()
                .expect("le contexte est publié");
            let lu = serde_json::from_value::<ToolsetContext>(contexte.context)
                .expect("la colonne context relit un `ToolsetContext`");
            assert_eq!(
                lu.toolset_names(),
                attendus.as_slice(),
                "{nom} nomme exactement {attendus:?}"
            );
        }
    }

    /// Scenario « un catalogue d'avant la montée reçoit ses toolsets » (`catalog.sdd`) — des
    /// contextes publiés par `vanyline` en version inférieure, sans toolset et non modifiés,
    /// sont mis à jour par `ensure_catalog` à la version courante et nomment alors
    /// `G_resources`, `G_ui`, leur toolset en plus et `G_agent_choices` (Scenario
    /// « les choix d'agent à l'accueil et à la configuration » 0.2.0).
    #[tokio::test]
    async fn un_catalogue_d_avant_la_montee_recoit_ses_toolsets() {
        let db = real_db().await;
        // Ancien catalogue : types et contextes publiés en 0.0.1, sans aucun toolset nomé.
        let ancien = Provenance {
            source: "vanyline".to_string(),
            version: "0.0.1".to_string(),
        };
        publier_type(&db, &ancien, G_HOME, G_VANYLINE_HOME, SessionKind::Work)
            .await
            .expect("type de l'accueil");
        publier_type(
            &db,
            &ancien,
            G_CONFIG,
            G_VANYLINE_CONFIG,
            SessionKind::Config,
        )
        .await
        .expect("type de la configuration");
        for nom in [G_HOME, G_CONFIG] {
            let contexte =
                ToolsetContext::new(nom.to_string(), ContextLevel::Shared).expect("contexte");
            ensure_catalog_context(&db, &ancien, &contexte, Some(nom))
                .await
                .expect("contexte d'avant la montée");
            let lu = serde_json::from_value::<ToolsetContext>(
                catalog_context::Entity::find()
                    .filter(catalog_context::Column::Name.eq(nom))
                    .one(&db)
                    .await
                    .unwrap()
                    .expect("le contexte est publié")
                    .context,
            )
            .expect("relit");
            assert!(
                lu.toolset_names().is_empty(),
                "le catalogue d'avant la montée ne nomme aucun toolset : {nom}"
            );
        }

        ensure_catalog(&db)
            .await
            .expect("démarrage à la version courante");

        for (nom, attendus) in [
            (
                G_CONFIG,
                vec![
                    G_VANYLINE_RESOURCES.to_string(),
                    G_VANYLINE_UI.to_string(),
                    "G_authoring".to_string(),
                    G_VANYLINE_AGENT_CHOICES.to_string(),
                ],
            ),
            (
                G_HOME,
                vec![
                    G_VANYLINE_RESOURCES.to_string(),
                    G_VANYLINE_UI.to_string(),
                    G_VANYLINE_DOMAIN.to_string(),
                    G_VANYLINE_AGENT_CHOICES.to_string(),
                    // `G_todo` (`toolsets.sdd`, 0.2.0, Scenario « la todo est offerte
                    // aux agents ») : nommé par l'accueil, jamais par la configuration.
                    G_VANYLINE_TODO.to_string(),
                ],
            ),
        ] {
            let lu = serde_json::from_value::<ToolsetContext>(
                catalog_context::Entity::find()
                    .filter(catalog_context::Column::Name.eq(nom))
                    .one(&db)
                    .await
                    .unwrap()
                    .expect("le contexte est toujours publié")
                    .context,
            )
            .expect("relit");
            assert_eq!(
                lu.toolset_names(),
                attendus.as_slice(),
                "{nom} reçoit {attendus:?} à la montée de version"
            );
        }
    }

    /// Scenario « définition administrateur intacte » : une ligne `G_config` posée
    /// avant le démarrage traverse `ensure_catalog` inchangée (`FR-6` : create-only, jamais de
    /// patch), le reste du catalogue étant publié.
    #[tokio::test]
    async fn definition_administrateur_intacte() {
        let db = real_db().await;
        let definition_admin = serde_json::to_value(
            AgentDefinition::new(
                G_VANYLINE_CONFIG.to_string(),
                AgentKind::Config,
                "prompt administrateur".to_string(),
            )
            .with_profile("profil-admin".to_string()),
        )
        .expect("la définition de l'administrateur se sérialise");
        agent::Entity::insert(agent::ActiveModel {
            id: NotSet,
            agent_id: Set(G_VANYLINE_CONFIG.to_string()),
            kind: Set("config".to_string()),
            profile: Set("profil-admin".to_string()),
            definition: Set(definition_admin.clone()),
            created_at: Set(Utc::now()),
            managed_by: NotSet,
            managed_version: NotSet,
            managed_digest: NotSet,
        })
        .exec(&db)
        .await
        .expect("l'administrateur publie sa définition avant le démarrage");

        ensure_catalog(&db).await.expect("démarrage");

        let apres = agent::Entity::find()
            .filter(agent::Column::AgentId.eq(G_VANYLINE_CONFIG))
            .one(&db)
            .await
            .unwrap()
            .expect("la ligne de l'administrateur est toujours là");
        assert_eq!(
            apres.definition, definition_admin,
            "la publication ne patche jamais une ligne existante"
        );
        assert_eq!(
            apres.profile, "profil-admin",
            "le profil de l'administrateur est intact"
        );
        assert_eq!(
            agent::Entity::find()
                .all(&db)
                .await
                .unwrap()
                .into_iter()
                .map(|ligne| ligne.agent_id)
                .collect::<Vec<_>>()
                .len(),
            5,
            "les quatre autres agents sont publiés, sans doublon"
        );
    }

    /// Scenario « ouverture selon l'écran (`AC-4`) » : accueil et configuration ouvrent les
    /// contextes stockés typés ; projet et sandbox ouvrent leur `H_` avec l'agent de la table
    /// compilée, sans que l'appelant nomme d'agent.
    #[tokio::test]
    async fn ouverture_selon_ecran() {
        let db = real_db().await;
        ensure_catalog(&db).await.expect("démarrage");

        // Table écran → agent (`DEC-6`) : les `H_` portent l'agent, les stockés rendent `None`.
        assert_eq!(
            agent_pour_contexte(&h_project_id("mon-projet")),
            Some(G_VANYLINE_PROJECT),
            "l'écran projet ouvre sur son `H_project_` avec `G_project`"
        );
        assert_eq!(
            agent_pour_contexte(&h_sandbox_id("alice", "mon-pod")),
            Some(G_VANYLINE_SANDBOX),
            "l'écran sandbox ouvre sur son `H_sandbox_` avec `G_sandbox`"
        );
        assert_eq!(
            agent_pour_contexte(G_HOME),
            None,
            "un contexte stocké n'a pas d'agent dans la table"
        );
        assert_eq!(agent_pour_contexte(G_CONFIG), None, "idem configuration");

        // Accueil : `G_home` de type `G_home`, nature `Work`, agent `G_home`.
        verifier_contexte_typ(&db, G_HOME, G_VANYLINE_HOME, SessionKind::Work).await;
        // Configuration : `G_config` de type `G_config`, nature `Config`, agent `G_config`.
        verifier_contexte_typ(&db, G_CONFIG, G_VANYLINE_CONFIG, SessionKind::Config).await;

        // Les agents désignés par la table existent au catalogue, productifs (`FR-6`).
        for identifiant in [G_VANYLINE_PROJECT, G_VANYLINE_SANDBOX] {
            let ligne = agent::Entity::find()
                .filter(agent::Column::AgentId.eq(identifiant))
                .one(&db)
                .await
                .unwrap()
                .unwrap_or_else(|| panic!("{identifiant} est publié au catalogue"));
            assert_eq!(ligne.kind, "work", "{identifiant} est un agent productif");
        }
    }

    /// Scenario « démarrage répété idempotent » (suite) : toute ligne publiée porte la marque
    /// `vanyline` et la version courante de l'app.
    #[tokio::test]
    async fn lignes_publiees_marquees_vanyline() {
        let db = real_db().await;
        ensure_catalog(&db).await.expect("démarrage");
        for ligne in agent::Entity::find().all(&db).await.unwrap() {
            assert_eq!(ligne.managed_by.as_deref(), Some("vanyline"));
            assert_eq!(
                ligne.managed_version.as_deref(),
                Some(env!("CARGO_PKG_VERSION"))
            );
        }
        for ligne in context_type::Entity::find().all(&db).await.unwrap() {
            assert_eq!(ligne.managed_by.as_deref(), Some("vanyline"));
        }
        for ligne in catalog_context::Entity::find().all(&db).await.unwrap() {
            assert_eq!(ligne.managed_by.as_deref(), Some("vanyline"));
        }
    }

    /// Scenario « les agents publiés ne désignent aucun profil » (ticket #75) : le profil vient
    /// de `default_profile` de l'hôte, jamais d'une ligne d'agent.
    #[tokio::test]
    async fn agents_publies_sans_profil() {
        let db = real_db().await;
        ensure_catalog(&db).await.expect("démarrage");
        let lignes = agent::Entity::find().all(&db).await.unwrap();
        assert_eq!(lignes.len(), AGENTS_ATTENDUS.len());
        for ligne in lignes {
            let definition = serde_json::from_value::<AgentDefinition>(ligne.definition)
                .expect("la colonne definition relit un `AgentDefinition`");
            assert_eq!(definition.profile(), None, "{} sans profil", ligne.agent_id);
            assert_eq!(
                ligne.profile, "",
                "colonne dérivée vide pour {}",
                ligne.agent_id
            );
        }
    }

    /// Scenario « les types publiés portent les droits de script attendus ».
    #[tokio::test]
    async fn types_publies_avec_script_grants_vides() {
        let db = real_db().await;
        ensure_catalog(&db).await.expect("démarrage");
        for ligne in context_type::Entity::find().all(&db).await.unwrap() {
            assert_eq!(
                ligne.script_grants,
                serde_json::json!({"toolsets": [], "modules": []}),
                "type {}",
                ligne.name
            );
        }
    }

    /// Scenario « le catalogue suit la montée de version » : une ligne gérée non modifiée est
    /// mise à jour, une ligne modifiée par un administrateur depuis sa publication reste intacte.
    #[tokio::test]
    async fn catalogue_suit_la_montee_de_version() {
        let db = real_db().await;
        ensure_catalog_version(&db, "0.0.1")
            .await
            .expect("ancienne version");

        // Un administrateur retouche l'agent projet après la publication.
        let projet = agent::Entity::find()
            .filter(agent::Column::AgentId.eq(G_VANYLINE_PROJECT))
            .one(&db)
            .await
            .unwrap()
            .expect("agent projet publié");
        let mut definition: serde_json::Value = projet.definition.clone();
        definition["prompt"] = serde_json::json!("prompt retouché par un administrateur");
        let mut active: agent::ActiveModel = projet.into();
        active.definition = Set(definition.clone());
        sea_orm::ActiveModelTrait::update(active, &db)
            .await
            .expect("retouche directe");

        ensure_catalog(&db).await.expect("version courante");

        let sandbox = agent::Entity::find()
            .filter(agent::Column::AgentId.eq(G_VANYLINE_SANDBOX))
            .one(&db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            sandbox.managed_version.as_deref(),
            Some(env!("CARGO_PKG_VERSION")),
            "ligne non modifiée : mise à jour"
        );
        let projet = agent::Entity::find()
            .filter(agent::Column::AgentId.eq(G_VANYLINE_PROJECT))
            .one(&db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(projet.definition, definition, "ligne modifiée : intacte");
        assert_eq!(projet.managed_version.as_deref(), Some("0.0.1"));
    }

    /// Scenario « les agents savent mémoriser » (`catalog.sdd`, 2026-12-23,
    /// `dsd/app/memory.md#P-3`) : les prompts des agents projet et sandbox nomment
    /// `memory_shared::create`, celui de configuration nomme `memory_user::create`, et celui
    /// d'accueil ne nomme aucun des deux. Renfort du `Must` : les agents de travail ne
    /// nomment jamais `memory_user::create` — la mémoire utilisateur y est en lecture seule.
    #[tokio::test]
    async fn les_agents_savent_memoriser() {
        let db = real_db().await;
        ensure_catalog(&db).await.expect("démarrage");

        let prompts: Vec<(String, String)> = agent::Entity::find()
            .all(&db)
            .await
            .unwrap()
            .into_iter()
            .map(|ligne| {
                let definition = serde_json::from_value::<AgentDefinition>(ligne.definition)
                    .expect("la colonne definition relit un `AgentDefinition`");
                (ligne.agent_id, definition.prompt().to_string())
            })
            .collect();
        let prompt_de = |id: &str| {
            prompts
                .iter()
                .find(|(agent_id, _)| agent_id == id)
                .unwrap_or_else(|| panic!("l'agent {id} est publié au catalogue"))
                .1
                .clone()
        };

        for id in [G_VANYLINE_PROJECT, G_VANYLINE_SANDBOX] {
            let prompt = prompt_de(id);
            assert!(
                prompt.contains("memory_shared::create"),
                "le prompt de {id} nomme `memory_shared::create` : {prompt}"
            );
            assert!(
                !prompt.contains("memory_user::create"),
                "la mémoire utilisateur est en lecture seule pour {id} : {prompt}"
            );
        }
        assert!(
            prompt_de(G_VANYLINE_CONFIG).contains("memory_user::create"),
            "le prompt de configuration nomme `memory_user::create`"
        );
        let accueil = prompt_de(G_VANYLINE_HOME);
        assert!(
            !accueil.contains("memory_shared::create") && !accueil.contains("memory_user::create"),
            "le prompt d'accueil ne nomme aucun des deux : {accueil}"
        );
    }

    /// Scenario « les agents connaissent la règle du point-virgule » (`catalog.sdd`,
    /// 2026-12-24) : chacun des cinq prompts (les quatre agents d'écran et le
    /// sous-agent `G_validator`, `catalog.sdd` `Must` 0.2.0) dit qu'en Rhai le `;`
    /// est OBLIGATOIRE entre deux instructions, et qu'il ne s'omet que sur la
    /// dernière expression, pour retourner sa valeur.
    #[tokio::test]
    async fn les_agents_connaissent_la_regle_du_point_virgule() {
        let db = real_db().await;
        ensure_catalog(&db).await.expect("démarrage");
        let lignes = agent::Entity::find().all(&db).await.unwrap();
        assert_eq!(lignes.len(), AGENTS_ATTENDUS.len());
        for ligne in lignes {
            let definition = serde_json::from_value::<AgentDefinition>(ligne.definition)
                .expect("la colonne definition relit un `AgentDefinition`");
            let prompt = definition.prompt();
            for fragment in [
                "point-virgule",
                "OBLIGATOIRE",
                "deux instructions",
                "dernière expression",
                "retourner sa valeur",
                "`let x = f()` ne retourne rien",
                "`let x = f(); x`",
                "#{ clé: valeur }",
                "let p = G_domain::list_projects(#{});\nlet r = #{ total: p.len(), projets: p };\nr",
            ] {
                assert!(
                    prompt.contains(fragment),
                    "le prompt de {} énonce la règle du point-virgule ({fragment}) : {prompt}",
                    ligne.agent_id
                );
            }
        }
    }

    /// Scenario « aide de l'agent de configuration (0.1.1) » (`catalog.sdd`) : le
    /// contexte `G_config` nomme exactement `G_resources`, `G_ui`, `G_authoring` et
    /// `G_agent_choices` (Scenario « les choix d'agent à l'accueil et à la
    /// configuration » 0.2.0), et le prompt de `G_config` dit de lire le skill
    /// `toolset-authoring` avant d'écrire un toolset, `config-sessions` avant
    /// d'exploiter l'historique, et qu'il dispose de `rhai_prod_inspect` pour
    /// découvrir sans exécuter.
    #[tokio::test]
    async fn aide_de_l_agent_de_configuration() {
        let db = real_db().await;
        ensure_catalog(&db).await.expect("démarrage");

        // Le contexte de configuration nomme les quatre toolsets.
        let contexte = catalog_context::Entity::find()
            .filter(catalog_context::Column::Name.eq(G_CONFIG))
            .one(&db)
            .await
            .unwrap()
            .expect("le contexte est publié");
        let lu = serde_json::from_value::<ToolsetContext>(contexte.context)
            .expect("la colonne context relit un `ToolsetContext`");
        assert_eq!(
            lu.toolset_names(),
            vec![
                G_VANYLINE_RESOURCES.to_string(),
                G_VANYLINE_UI.to_string(),
                "G_authoring".to_string(),
                G_VANYLINE_AGENT_CHOICES.to_string(),
            ],
            "G_config nomme exactement G_resources, G_ui, G_authoring et G_agent_choices"
        );

        // Le prompt nomme les deux skills et l'outil d'inspection.
        for skill in [
            include_str!("skills/config-sessions.md"),
            include_str!("skills/toolset-authoring.md"),
        ] {
            assert!(
                skill.contains("dans `rhai_pad`"),
                "le skill dit où ouvrir la cible"
            );
        }
        let ligne = agent::Entity::find()
            .filter(agent::Column::AgentId.eq(G_VANYLINE_CONFIG))
            .one(&db)
            .await
            .unwrap()
            .expect("l'agent de configuration est publié");
        let definition = serde_json::from_value::<AgentDefinition>(ligne.definition)
            .expect("la colonne definition relit un `AgentDefinition`");
        let prompt = definition.prompt();
        for fragment in [
            "toolset-authoring",
            "avant d'écrire un toolset",
            "config-sessions",
            "avant d'exploiter l'historique",
            "rhai_prod_inspect",
            "sans rien exécuter",
            "ouvre d'abord la cible dans `rhai_pad`",
        ] {
            assert!(
                prompt.contains(fragment),
                "le prompt de G_config doit dire « {fragment} » : {prompt}"
            );
        }
    }

    /// Scenario « l'agent de configuration cherche avant d'agir » (`catalog.sdd`,
    /// 0.2.0) : le prompt de `G_config` dit de commencer toute demande par
    /// `find("mots de la demande")` dans `rhai_pad`, puis de lire les skills rendus,
    /// avant d'écrire quoi que ce soit ; et, si une inspection est refusée ou échoue,
    /// de le dire à l'utilisateur sans réessayer.
    #[test]
    fn l_agent_de_configuration_cherche_avant_d_agir() {
        let prompt = prompt_configuration();
        for fragment in [
            "find(\"mots de la demande\")",
            "dans `rhai_pad`",
            "lis les skills rendus",
            "avant d'écrire quoi que ce soit",
            "refusée ou échoue",
            "dis-le à l'utilisateur",
            "sans réessayer",
        ] {
            assert!(
                prompt.contains(fragment),
                "le prompt de G_config doit dire « {fragment} » : {prompt}"
            );
        }
    }

    /// Scenario « le validateur est publié » (`catalog.sdd`, 0.2.0) : `G_validator`
    /// est un sous-agent (nature `sub`), SANS profil, dont la restriction de
    /// toolsets est `G_review` et `G_specdd`, et dont le schéma de sortie est
    /// `{type: object, properties: {verdict: PASS|FAIL, ecarts: [string],
    /// tests: [string]}, required: [verdict, ecarts, tests]}`. Son prompt (Must
    /// `catalog.sdd`, 0.2.0) dit : la vérification du projet est déjà calculée,
    /// la lire par `code_health` (attendre que la phase ne soit plus en cours ni
    /// en attente) puis ses détails ; relire les fichiers modifiés face à la
    /// demande ; ne rien modifier ; signaler dans `ecarts` ce que le rapport ne
    /// couvre pas, sans le donner pour vérifié ; `FAIL` au moindre échec ou si la
    /// santé est indisponible — et il porte la règle du point-virgule comme les
    /// quatre autres prompts.
    #[tokio::test]
    async fn le_validateur_est_publie() {
        let db = real_db().await;
        ensure_catalog(&db).await.expect("démarrage");

        let ligne = agent::Entity::find()
            .filter(agent::Column::AgentId.eq(G_VANYLINE_VALIDATOR))
            .one(&db)
            .await
            .unwrap()
            .unwrap_or_else(|| {
                panic!("le sous-agent {G_VANYLINE_VALIDATOR} est publié au catalogue")
            });
        assert_eq!(
            ligne.kind, "sub",
            "le validateur est un sous-agent — la forme sérialisée de `AgentKind::Sub`"
        );
        assert_eq!(
            ligne.managed_by.as_deref(),
            Some("vanyline"),
            "publié par vanyline"
        );

        let definition = serde_json::from_value::<AgentDefinition>(ligne.definition)
            .expect("la colonne definition relit un `AgentDefinition`");
        assert_eq!(
            definition.kind(),
            AgentKind::Sub,
            "la définition porte la nature `sub`"
        );
        assert_eq!(
            definition.profile(),
            None,
            "le validateur n'a pas de profil — le profil vient de `default_profile` de l'hôte"
        );
        assert_eq!(
            definition.toolset_restriction(),
            Some(
                [G_VANYLINE_REVIEW, G_VANYLINE_SPECDD]
                    .map(String::from)
                    .as_slice()
            ),
            "la restriction est exactement `G_review` et `G_specdd`"
        );

        // Le schéma de sortie : les trois clés, `verdict` énuméré, les tableaux
        // de chaînes, les trois requises.
        let schema = definition
            .output_schema()
            .expect("un sous-agent porte un schéma de sortie — sans lui il n'est jamais délégable");
        assert_eq!(schema["type"], serde_json::json!("object"));
        let proprietes = &schema["properties"];
        assert_eq!(proprietes["verdict"]["type"], serde_json::json!("string"));
        assert_eq!(
            proprietes["verdict"]["enum"],
            serde_json::json!(["PASS", "FAIL"]),
            "`verdict` vaut PASS ou FAIL"
        );
        assert_eq!(
            proprietes["ecarts"]["type"],
            serde_json::json!("array"),
            "`ecarts` est un tableau"
        );
        assert_eq!(
            proprietes["ecarts"]["items"]["type"],
            serde_json::json!("string"),
            "`ecarts` est un tableau de chaînes"
        );
        assert_eq!(
            proprietes["tests"]["type"],
            serde_json::json!("array"),
            "`tests` est un tableau"
        );
        assert_eq!(
            proprietes["tests"]["items"]["type"],
            serde_json::json!("string"),
            "`tests` est un tableau de chaînes"
        );
        assert_eq!(
            schema["required"],
            serde_json::json!(["verdict", "ecarts", "tests"]),
            "les trois clés sont requises"
        );

        // Le prompt (Must `catalog.sdd`, 0.2.0) et la règle du point-virgule.
        let prompt = definition.prompt();
        for fragment in [
            "code_health",
            "en cours",
            "en attente",
            "fichiers modifiés",
            "Ne rien modifier",
            "`ecarts`",
            "ne couvre pas",
            "sans le donner pour vérifié",
            "`FAIL`",
            "moindre échec",
            "santé est indisponible",
            "point-virgule",
            "OBLIGATOIRE",
            "deux instructions",
        ] {
            assert!(
                prompt.contains(fragment),
                "le prompt du validateur doit dire « {fragment} » : {prompt}"
            );
        }
    }

    /// Vérifie le contexte stocké `nom` : sa référence de type, la nature et l'agent par défaut
    /// portés par la colonne `active` du type, l'agent membre de `allowed_agents`, et la nature
    /// de la ligne d'agent.
    async fn verifier_contexte_typ(
        db: &DatabaseConnection,
        nom: &str,
        agent_attendu: &str,
        nature: SessionKind,
    ) {
        let contexte = catalog_context::Entity::find()
            .filter(catalog_context::Column::Name.eq(nom))
            .one(db)
            .await
            .unwrap()
            .expect("le contexte est publié");
        assert_eq!(
            contexte.context_type.as_deref(),
            Some(nom),
            "le contexte {nom} référence son type"
        );
        serde_json::from_value::<ToolsetContext>(contexte.context)
            .expect("la colonne context relit un `ToolsetContext`");

        let type_ligne = context_type::Entity::find()
            .filter(context_type::Column::Name.eq(nom))
            .one(db)
            .await
            .unwrap()
            .expect("le type de contexte est publié");
        let typ = serde_json::from_value::<ContextType>(
            type_ligne.active.expect("la version active est publiée"),
        )
        .expect("la colonne active relit un `ContextType`");
        assert_eq!(
            typ.default_agent(),
            Some(agent_attendu),
            "l'agent par défaut du type {nom}"
        );
        assert_eq!(typ.session_kind(), Some(nature), "la nature du type {nom}");
        assert!(
            type_ligne
                .allowed_agents
                .as_array()
                .is_some_and(|agents| agents.iter().any(|a| a.as_str() == Some(agent_attendu))),
            "l'agent par défaut est membre de `allowed_agents` : {:?}",
            type_ligne.allowed_agents
        );

        let agent_ligne = agent::Entity::find()
            .filter(agent::Column::AgentId.eq(agent_attendu))
            .one(db)
            .await
            .unwrap()
            .expect("l'agent par défaut est publié");
        let nature_attendue = match nature {
            SessionKind::Config => "config",
            _ => "work",
        };
        assert_eq!(
            agent_ligne.kind, nature_attendue,
            "{agent_attendu} porte la nature de {nom}"
        );
    }
}
