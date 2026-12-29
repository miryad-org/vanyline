//! Le module d'hôte `artifacts` (`./artifacts_module.sdd`) : la façon dont un agent de projet
//! ou de sandbox écrit et relit des artefacts (`dsd/app/artifacts.md#FR-3`). Accès aux mêmes
//! bornes et contrôles que l'entité (`../db/entities/artifacts.rs`), sous l'identité de
//! l'appelant (`HostCall::subject`) ; il n'ouvre aucune autre donnée aux agents.
//!
//! Les fonctions sont synchrones (contrat [`HostFunction`]) : les lectures et écrits en base
//! passent par `vynil_core::rt::block_on`, même pont que l'enrobage d'autorité de miryad-core.

use std::sync::Arc;

use miryad_core::lymaille::host_module::{
    HostAccess, HostCall, HostCallError, HostFunction, HostModule,
};
use miryad_core::resource::HookError;
use rhai::{Dynamic, Map};
use sea_orm::{
    ActiveModelTrait, ActiveValue::NotSet, ColumnTrait, DatabaseConnection, EntityTrait,
    IntoActiveModel, QueryFilter, QueryOrder, Set,
};

/// Nom du module d'hôte (`./artifacts_module.sdd` `Exposes`).
pub(crate) const ARTIFACTS_MODULE: &str = "artifacts";

/// Le module d'hôte `artifacts` : `list`, `read`, `create` et `update` sous l'identité de
/// l'appelant. Suppression volontairement absente (geste de l'utilisateur, `Must not`).
pub(crate) struct ArtifactsModule {
    db: DatabaseConnection,
}

impl ArtifactsModule {
    /// Construit sur la connexion de l'app — clonée dans chaque fonction au montage.
    #[must_use]
    pub(crate) fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

impl HostModule for ArtifactsModule {
    fn name(&self) -> &'static str {
        ARTIFACTS_MODULE
    }

    fn access(&self) -> HostAccess {
        HostAccess::Authenticated
    }

    fn functions(&self, call: &HostCall) -> Vec<HostFunction> {
        let db = self.db.clone();
        let sujet = call.subject().to_string();
        vec![
            fonction("list", {
                let (db, sujet) = (db.clone(), sujet.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0])?;
                    verrouiller_cles(&map, &["project"])?;
                    let reference = projet(&map, "project")?;
                    let db = db.clone();
                    let sujet = sujet.clone();
                    pont(async move { lister(db, sujet, reference).await })
                }
            }),
            fonction("read", {
                let (db, sujet) = (db.clone(), sujet.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0])?;
                    verrouiller_cles(&map, &["id"])?;
                    let id = i64_to_i32(entier(&map, "id")?)?;
                    let db = db.clone();
                    let sujet = sujet.clone();
                    pont(async move { lire(db, sujet, id).await })
                }
            }),
            fonction("create", {
                let (db, sujet) = (db.clone(), sujet.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0])?;
                    verrouiller_cles(&map, &["project", "group", "title", "html", "format"])?;
                    let reference = projet(&map, "project")?;
                    let group = texte(&map, "group")?;
                    let title = texte(&map, "title")?;
                    let html = texte(&map, "html")?;
                    let format = option_texte(&map, "format")?;
                    let db = db.clone();
                    let sujet = sujet.clone();
                    pont(
                        async move { creer(db, sujet, reference, group, title, html, format).await },
                    )
                }
            }),
            fonction("update", {
                let (db, sujet) = (db.clone(), sujet.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0])?;
                    verrouiller_cles(&map, &["id", "title", "group", "html", "format"])?;
                    let id = i64_to_i32(entier(&map, "id")?)?;
                    let title = option_texte(&map, "title")?;
                    let group = option_texte(&map, "group")?;
                    let html = option_texte(&map, "html")?;
                    let format = option_texte(&map, "format")?;
                    let db = db.clone();
                    let sujet = sujet.clone();
                    pont(
                        async move { mettre_a_jour(db, sujet, id, title, group, html, format).await },
                    )
                }
            }),
        ]
    }
}

/// Erreur interne d'une fonction du module : `Ok(rejet)` = rejet applicatif porté par un code
/// de l'entité, `Err(panne)` = panne de base. `traduire` en fait un `HostCallError`.
type ErreurInterne = Result<HookError, sea_orm::DbErr>;

/// Enregistre le corps d'une fonction d'hôte sous son nom et son arité contractuelle (un
/// argument map — `./artifacts_module.sdd` `Exposes`).
fn fonction(
    nom: &'static str,
    corps: impl Fn(&mut [Dynamic]) -> Result<Dynamic, HostCallError> + Send + Sync + 'static,
) -> HostFunction {
    HostFunction {
        name: nom,
        params: 1,
        call: Arc::new(corps),
    }
}

/// `VNL-APP-ART-001` : argument manquant ou inconnu.
fn argument_inconnu(detail: &str) -> HostCallError {
    HostCallError::new(format!("VNL-APP-ART-001: {detail}"))
}

/// `VNL-APP-ART-002` : projet ou artefact introuvable ou interdit, sans distinction.
fn introuvable() -> HostCallError {
    HostCallError::new("VNL-APP-ART-002: not found")
}

/// L'argument unique d'un appel : une map.
fn argument(valeur: &Dynamic) -> Result<Map, HostCallError> {
    valeur
        .clone()
        .try_cast::<Map>()
        .ok_or_else(|| argument_inconnu("expected a map argument"))
}

/// Verrou de clés : toute clé hors de `attendues` est un argument inconnu ; `id` et les clés
/// obligatoires sont vérifiés par les extracteurs appelés ensuite.
fn verrouiller_cles(map: &Map, attendues: &[&str]) -> Result<(), HostCallError> {
    for cle in map.keys() {
        let nom = cle.to_string();
        if !attendues.contains(&nom.as_str()) {
            return Err(argument_inconnu(&format!("unknown key: {nom}")));
        }
    }
    Ok(())
}

/// La référence `project` d'un appel : le NOM du projet — la façon dont l'agent le
/// désigne partout ailleurs (skill `vanyline-artifacts`) — ou son identifiant entier
/// (`Exposes` : « l'identifiant entier reste accepté »).
enum ProjetRef {
    /// Le nom du projet, résolu parmi les projets de l'appelant.
    Nom(String),
    /// L'identifiant entier du projet.
    Identifiant(i32),
}

/// Clé `project` obligatoire : nom ou identifiant entier — tout autre type est un
/// argument inconnu (`VNL-APP-ART-001`).
fn projet(map: &Map, cle: &str) -> Result<ProjetRef, HostCallError> {
    let Some(valeur) = map.get(cle).cloned() else {
        return Err(argument_inconnu(&format!("missing key: {cle}")));
    };
    if valeur.is::<String>() {
        return valeur
            .try_cast::<String>()
            .map(ProjetRef::Nom)
            .ok_or_else(|| argument_inconnu(&format!("key {cle} is not a string")));
    }
    if valeur.is::<i64>() {
        let id = valeur
            .try_cast::<i64>()
            .ok_or_else(|| argument_inconnu(&format!("key {cle} is not an integer")))?;
        return Ok(ProjetRef::Identifiant(i64_to_i32(id)?));
    }
    Err(argument_inconnu(&format!(
        "key {cle} must be a project name or identifier"
    )))
}

/// Résout la référence `project` de l'appelant en identifiant : par nom, parmi SES
/// projets (même requête que `../../api/artifacts.rs` : `OwnerId` + `Name`) ; par
/// identifiant, les contrôles de l'entité. Introuvable ou interdit : `VNL-ART-003`
/// sans distinction — [`traduire`] en fait un `VNL-APP-ART-002`.
async fn resoudre_projet(
    db: &DatabaseConnection,
    proprietaire: i32,
    reference: ProjetRef,
) -> Result<i32, ErreurInterne> {
    match reference {
        ProjetRef::Identifiant(id) => {
            crate::db::entities::artifacts::verifier_projet(db, id, proprietaire)
                .await
                .map_err(Ok)?;
            Ok(id)
        }
        ProjetRef::Nom(nom) => {
            let trouve = crate::db::entities::projects::Entity::find()
                .filter(crate::db::entities::projects::Column::OwnerId.eq(proprietaire))
                .filter(crate::db::entities::projects::Column::Name.eq(&nom))
                .one(db)
                .await
                .map_err(Err)?;
            trouve
                .map(|projet| projet.id)
                .ok_or_else(|| Ok(HookError::with_code("VNL-ART-003", "project not found")))
        }
    }
}

/// Clé entière obligatoire.
fn entier(map: &Map, cle: &str) -> Result<i64, HostCallError> {
    map.get(cle)
        .cloned()
        .and_then(Dynamic::try_cast::<i64>)
        .ok_or_else(|| argument_inconnu(&format!("missing or non-integer key: {cle}")))
}

/// Clé texte obligatoire.
fn texte(map: &Map, cle: &str) -> Result<String, HostCallError> {
    map.get(cle)
        .cloned()
        .and_then(Dynamic::try_cast::<String>)
        .ok_or_else(|| argument_inconnu(&format!("missing or non-string key: {cle}")))
}

/// Clé texte optionnelle (`update`).
fn option_texte(map: &Map, cle: &str) -> Result<Option<String>, HostCallError> {
    let Some(valeur) = map.get(cle) else {
        return Ok(None);
    };
    valeur
        .clone()
        .try_cast::<String>()
        .map(Some)
        .ok_or_else(|| argument_inconnu(&format!("key {cle} must be a string")))
}

/// Fait tourner une requête depuis le corps synchrone d'une fonction d'hôte
/// (`./artifacts_module.sdd`, même pont que l'enrobage de miryad-core). Une panne du pont ou
/// de base est un `VNL-APP-ART-004` ; un rejet borné un `VNL-APP-ART-003` portant le code de
/// l'entité ; un « pas le vôtre » un `VNL-APP-ART-002`.
fn pont(
    requete: impl std::future::Future<Output = Result<Dynamic, ErreurInterne>>,
) -> Result<Dynamic, HostCallError> {
    let rendu = vynil_core::rt::block_on(requete)
        .map_err(|panne| HostCallError::new(format!("VNL-APP-ART-004: {panne}")))?;
    match rendu {
        Ok(valeur) => Ok(valeur),
        Err(resultat) => Err(traduire(resultat)),
    }
}

/// Traduit un rejet ou une panne en erreur rendue au script : le détail d'une panne de base
/// n'est jamais rendu (même discipline que l'enrobage d'autorité de miryad-core).
fn traduire(resultat: ErreurInterne) -> HostCallError {
    match resultat {
        // Panne de base : détail jamais rendu au script.
        Err(panne) => {
            tracing::warn!(error = %panne, "artifacts host module: database failure");
            HostCallError::new("VNL-APP-ART-004: database failure")
        }
        // Le projet ou l'artefact n'est pas à l'appelant : sans distinction.
        Ok(rejet) if rejet.code.as_deref() == Some("VNL-ART-003") => introuvable(),
        // Borne dépassée : `VNL-APP-ART-003` suivie du code de l'entité.
        Ok(rejet) => HostCallError::new(format!(
            "VNL-APP-ART-003: {} ({})",
            rejet.message,
            rejet.code.unwrap_or_default()
        )),
    }
}

/// Résout l'appelant (`HostCall::subject`) en compte local.
async fn appelant(
    db: &DatabaseConnection,
    sujet: &str,
) -> Result<miryad_core::users::user::Model, sea_orm::DbErr> {
    miryad_core::users::resolve_user(db, sujet, None).await
}

/// Un `i64` rhai tient dans un identifiant `i32` — sinon argument hors bornes.
fn i64_to_i32(valeur: i64) -> Result<i32, HostCallError> {
    i32::try_from(valeur).map_err(|_| argument_inconnu("identifier out of range"))
}

/// Scenario `créer puis relire` / `désigner le projet par son nom` —
/// `list(#{ project })` : les artefacts du projet de l'appelant (projet désigné par
/// son nom ou par identifiant, résolu parmi SES projets), `#{ id, group, title,
/// format, updated_at }` par artefact (`Exposes` : `list` rend aussi `format`).
async fn lister(
    db: DatabaseConnection,
    sujet: String,
    reference: ProjetRef,
) -> Result<Dynamic, ErreurInterne> {
    let appelant = appelant(&db, &sujet).await.map_err(Err)?;
    let project = resoudre_projet(&db, appelant.id, reference).await?;
    let artefacts = crate::db::entities::artifacts::Entity::find()
        .filter(crate::db::entities::artifacts::Column::ProjectId.eq(project))
        .filter(crate::db::entities::artifacts::Column::OwnerId.eq(appelant.id))
        .order_by_asc(crate::db::entities::artifacts::Column::Id)
        .all(&db)
        .await
        .map_err(Err)?;
    let lignes: Vec<Dynamic> = artefacts
        .iter()
        .map(|ligne| {
            let mut map = Map::new();
            map.insert("id".into(), Dynamic::from(i64::from(ligne.id)));
            map.insert("group".into(), Dynamic::from(ligne.group.clone()));
            map.insert("title".into(), Dynamic::from(ligne.title.clone()));
            map.insert("format".into(), Dynamic::from(ligne.format.clone()));
            map.insert(
                "updated_at".into(),
                Dynamic::from(ligne.updated_at.to_rfc3339()),
            );
            Dynamic::from(map)
        })
        .collect();
    Ok(Dynamic::from_array(lignes))
}

/// Scenario `créer puis relire` / `désigner le projet par son nom` — `read(#{ id })` :
/// `#{ id, project, group, title, format, html }`, relu à l'identique — `project` rend
/// le NOM du projet ; celui d'autrui est introuvable sans distinction.
async fn lire(db: DatabaseConnection, sujet: String, id: i32) -> Result<Dynamic, ErreurInterne> {
    let appelant = appelant(&db, &sujet).await.map_err(Err)?;
    let ligne = crate::db::entities::artifacts::Entity::find_by_id(id)
        .one(&db)
        .await
        .map_err(Err)?;
    let Some(ligne) = ligne.filter(|ligne| ligne.owner_id == appelant.id) else {
        return Err(Ok(HookError::with_code(
            "VNL-ART-003",
            "artifact not found for this caller",
        )));
    };
    // `read` rend le NOM du projet : la clé étrangère en cascade garantit que le projet
    // existe tant que l'artefact ; une ligne manquante est un « introuvable, sans
    // distinction » comme le reste du module.
    let projet = crate::db::entities::projects::Entity::find()
        .filter(crate::db::entities::projects::Column::Id.eq(ligne.project_id))
        .filter(crate::db::entities::projects::Column::OwnerId.eq(appelant.id))
        .one(&db)
        .await
        .map_err(Err)?;
    let Some(projet) = projet else {
        return Err(Ok(HookError::with_code("VNL-ART-003", "project not found")));
    };
    let mut map = Map::new();
    map.insert("id".into(), Dynamic::from(i64::from(ligne.id)));
    map.insert("project".into(), Dynamic::from(projet.name));
    map.insert("group".into(), Dynamic::from(ligne.group.clone()));
    map.insert("title".into(), Dynamic::from(ligne.title.clone()));
    map.insert("format".into(), Dynamic::from(ligne.format.clone()));
    map.insert("html".into(), Dynamic::from(ligne.html.clone()));
    Ok(Dynamic::from(map))
}

/// Scenario `créer puis relire` / `créer un SVG` / `trop gros` /
/// `désigner le projet par son nom` —
/// `create(#{ project, group, title, html, format? })` : mêmes bornes et contrôles que
/// l'entité (`format` : `html` par défaut ou `svg`, paire format/contenu `VNL-ART-006`),
/// `#{ id }` en sortie. Le projet est désigné par son nom ou par identifiant, résolu
/// parmi les projets de l'appelant.
async fn creer(
    db: DatabaseConnection,
    sujet: String,
    reference: ProjetRef,
    group: String,
    title: String,
    html: String,
    format: Option<String>,
) -> Result<Dynamic, ErreurInterne> {
    let appelant = appelant(&db, &sujet).await.map_err(Err)?;
    crate::db::entities::artifacts::valider_noms(&group, &title)
        .map_err(|rejet| Ok(HookError::with_code(rejet.0, rejet.1)))?;
    crate::db::entities::artifacts::valider_html(&html)
        .map_err(|rejet| Ok(HookError::with_code(rejet.0, rejet.1)))?;
    // `format` : `html` par défaut, ou `svg` — même borne que l'entité
    // (`valider_format`, `VNL-ART-006`) ; une chaîne vide vaut « non porté »
    // (même règle que le hook de l'entité).
    let format = format
        .filter(|format| !format.is_empty())
        .unwrap_or_else(|| "html".to_string());
    crate::db::entities::artifacts::valider_format(&format, &html)
        .map_err(|rejet| Ok(HookError::with_code(rejet.0, rejet.1)))?;
    let project = resoudre_projet(&db, appelant.id, reference).await?;
    crate::db::entities::artifacts::verifier_compteur(&db, project)
        .await
        .map_err(Ok)?;
    let maintenant = chrono::Utc::now();
    let id = crate::db::entities::artifacts::Entity::insert(
        crate::db::entities::artifacts::ActiveModel {
            id: NotSet,
            owner_id: Set(appelant.id),
            project_id: Set(project),
            group: Set(group),
            title: Set(title),
            format: Set(format),
            html: Set(html),
            created_at: Set(maintenant),
            updated_at: Set(maintenant),
        },
    )
    .exec(&db)
    .await
    .map_err(Err)?
    .last_insert_id;
    let mut map = Map::new();
    map.insert("id".into(), Dynamic::from(i64::from(id)));
    Ok(Dynamic::from(map))
}

/// `update(#{ id, title?, group?, html?, format? })` : `project_id` n'est pas accepté
/// (immuable, `VNL-ART-005` côté entité) ; les champs portés sont revalidés aux bornes de
/// l'entité ; la paire `format`/`html` fusionnée (champ porté, sinon valeur courante) est
/// revalidée de même (`VNL-ART-006`), comme le hook de l'entité.
async fn mettre_a_jour(
    db: DatabaseConnection,
    sujet: String,
    id: i32,
    title: Option<String>,
    group: Option<String>,
    html: Option<String>,
    format: Option<String>,
) -> Result<Dynamic, ErreurInterne> {
    let appelant = appelant(&db, &sujet).await.map_err(Err)?;
    let existante = crate::db::entities::artifacts::Entity::find_by_id(id)
        .one(&db)
        .await
        .map_err(Err)?;
    let Some(existante) = existante.filter(|ligne| ligne.owner_id == appelant.id) else {
        return Err(Ok(HookError::with_code(
            "VNL-ART-003",
            "artifact not found for this caller",
        )));
    };
    crate::db::entities::artifacts::valider_noms(
        group.as_deref().unwrap_or(&existante.group),
        title.as_deref().unwrap_or(&existante.title),
    )
    .map_err(|rejet| Ok(HookError::with_code(rejet.0, rejet.1)))?;
    if let Some(html) = &html {
        crate::db::entities::artifacts::valider_html(html)
            .map_err(|rejet| Ok(HookError::with_code(rejet.0, rejet.1)))?;
    }
    // `format` et `html` portés : la paire fusionnée (champ porté, sinon valeur
    // courante) est revalidée `VNL-ART-006` ; une chaîne vide vaut « non porté ».
    let format_porte = format.filter(|format| !format.is_empty());
    if format_porte.is_some() || html.is_some() {
        let format = format_porte.as_deref().unwrap_or(existante.format.as_str());
        let contenu = html.as_deref().unwrap_or(existante.html.as_str());
        crate::db::entities::artifacts::valider_format(format, contenu)
            .map_err(|rejet| Ok(HookError::with_code(rejet.0, rejet.1)))?;
    }
    let mut active = existante.clone().into_active_model();
    if let Some(title) = title {
        active.title = Set(title);
    }
    if let Some(group) = group {
        active.group = Set(group);
    }
    if let Some(html) = html {
        active.html = Set(html);
    }
    if let Some(format) = format_porte {
        active.format = Set(format);
    }
    active.updated_at = Set(chrono::Utc::now());
    active.update(&db).await.map_err(Err)?;
    let mut map = Map::new();
    map.insert("id".into(), Dynamic::from(i64::from(id)));
    Ok(Dynamic::from(map))
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::real_db;
    use miryad_core::lymaille::host_module::{HostModules, HostSelect, mount_host_modules};
    use rhai::{Engine, EvalAltResult, Scope};
    use sea_orm::PaginatorTrait;

    /// Moteur Rhai avec le module monté pour le `subject` — le montage même que miryad-core
    /// (`mount_host_modules`, `HostSelect::All`), enrobage d'autorité compris.
    fn moteur(db: DatabaseConnection, sujet: &str) -> Engine {
        let mut registre = HostModules::new();
        registre
            .register(Arc::new(ArtifactsModule::new(db.clone())))
            .expect("le module d'hôte s'enregistre");
        let mut engine = Engine::new();
        for (nom, module) in
            mount_host_modules(&registre, db, &HostCall::new(sujet), HostSelect::All)
        {
            engine.register_static_module(nom, Arc::new(module));
        }
        engine
    }

    /// Texte de l'erreur d'un script qui doit échouer — forme de l'enrobage miryad-core : le
    /// message porté par `ErrorRuntime`, ou le `Display` de l'erreur de Rhai elle-même.
    fn erreur(outcome: Result<Dynamic, Box<EvalAltResult>>) -> String {
        match outcome {
            Ok(valeur) => panic!("le script doit échouer, il a rendu {valeur:?}"),
            Err(erreur) => match *erreur {
                EvalAltResult::ErrorRuntime(valeur, _) => {
                    valeur.into_string().unwrap_or_else(ToString::to_string)
                }
                autre => autre.to_string(),
            },
        }
    }

    /// Identifiant d'un utilisateur, via le chemin officiel miryad-core.
    async fn user(db: &DatabaseConnection, sujet: &str) -> i32 {
        miryad_core::users::resolve_user(db, sujet, None)
            .await
            .expect("l'utilisateur se résout")
            .id
    }

    /// Pose un projet (SQL brut, indépendamment du hook) et rend son identifiant.
    async fn projet(db: &DatabaseConnection, proprietaire: i32, nom: &str) -> i32 {
        crate::db::entities::projects::Entity::insert(crate::db::entities::projects::ActiveModel {
            id: NotSet,
            owner_id: Set(proprietaire),
            name: Set(nom.to_string()),
            missing_since: NotSet,
            created_at: NotSet,
        })
        .exec(db)
        .await
        .expect("le projet se pose")
        .last_insert_id
    }

    /// Pose un artefact DIRECTEMENT (hors module — fixture) et rend son identifiant.
    async fn artefact(db: &DatabaseConnection, proprietaire: i32, projet: i32, titre: &str) -> i32 {
        let maintenant = chrono::Utc::now();
        crate::db::entities::artifacts::Entity::insert(
            crate::db::entities::artifacts::ActiveModel {
                id: NotSet,
                owner_id: Set(proprietaire),
                project_id: Set(projet),
                group: Set("plan".to_string()),
                title: Set(titre.to_string()),
                format: Set("html".to_string()),
                html: Set("<p>coucou</p>".to_string()),
                created_at: Set(maintenant),
                updated_at: Set(maintenant),
            },
        )
        .exec(db)
        .await
        .expect("l'artefact se pose");
        crate::db::entities::artifacts::Entity::find()
            .filter(crate::db::entities::artifacts::Column::ProjectId.eq(projet))
            .filter(crate::db::entities::artifacts::Column::Title.eq(titre))
            .one(db)
            .await
            .expect("la requête aboutit")
            .expect("l'artefact existe")
            .id
    }

    /// La valeur entière d'un champ de la map rendue au script.
    fn champ_id(valeur: &Dynamic, cle: &str) -> i64 {
        valeur
            .clone()
            .try_cast::<Map>()
            .and_then(|map| map.get(cle).cloned())
            .and_then(Dynamic::try_cast::<i64>)
            .unwrap_or_else(|| panic!("le champ {cle} est un entier dans {valeur:?}"))
    }

    /// Scenario « créer puis relire » — `create` puis `list` puis `read` sous l'identité de
    /// l'appelant : l'artefact est listé sous son groupe et relu à l'identique.
    #[tokio::test(flavor = "multi_thread")]
    async fn creer_puis_relire() {
        let db = real_db().await;
        let ana = user(&db, "sub-ana").await;
        let web = projet(&db, ana, "web").await;
        let engine = moteur(db.clone(), "sub-ana");

        // create -> #{ id }
        let cree = engine
            .eval_with_scope::<Dynamic>(
                &mut Scope::new(),
                &format!(
                    "artifacts::create(#{{ project: {web}, group: \"plan\", title: \"Maquette\", html: \"<p>x</p>\" }})"
                ),
            )
            .expect("create réussit");
        let id = champ_id(&cree, "id");
        assert!(id > 0, "create rend un identifiant : {cree:?}");

        // list -> [#{ id, group, title, updated_at }]
        let liste = engine
            .eval_with_scope::<Dynamic>(
                &mut Scope::new(),
                &format!("artifacts::list(#{{ project: {web} }})"),
            )
            .expect("list réussit");
        let lignes: Vec<Map> = liste
            .as_array_ref()
            .expect("list rend un tableau")
            .iter()
            .map(|element| {
                element
                    .clone()
                    .try_cast::<Map>()
                    .expect("chaque ligne est une map")
            })
            .collect();
        assert_eq!(lignes.len(), 1, "un seul artefact listé : {liste:?}");
        assert_eq!(
            lignes[0]
                .get("group")
                .and_then(|v| v.clone().try_cast::<String>()),
            Some("plan".to_string()),
            "listé sous son groupe"
        );
        assert_eq!(
            lignes[0]
                .get("title")
                .and_then(|v| v.clone().try_cast::<String>()),
            Some("Maquette".to_string())
        );
        assert!(
            lignes[0].contains_key("updated_at"),
            "chaque ligne porte updated_at"
        );
        // `Exposes` : `list` rend aussi `format` — défaut `html` quand `create` ne le
        // porte pas (`./artifacts_module.sdd`, tâche 0.2.0 `format`).
        assert_eq!(
            lignes[0]
                .get("format")
                .and_then(|v| v.clone().try_cast::<String>()),
            Some("html".to_string()),
            "list rend aussi format — défaut html"
        );

        // read -> #{ id, project, group, title, html }, relu à l'identique.
        let relu = engine
            .eval_with_scope::<Dynamic>(
                &mut Scope::new(),
                &format!("artifacts::read(#{{ id: {id} }})"),
            )
            .expect("read réussit");
        let map = relu.clone().try_cast::<Map>().expect("read rend une map");
        assert_eq!(champ_id(&relu, "id"), id);
        // Scenario « désigner le projet par son nom » : `read` rend le NOM du projet.
        assert_eq!(
            map.get("project")
                .and_then(|v| v.clone().try_cast::<String>()),
            Some("web".to_string()),
            "read rend le nom du projet : {relu:?}"
        );
        assert_eq!(
            map.get("html").and_then(|v| v.clone().try_cast::<String>()),
            Some("<p>x</p>".to_string()),
            "relu à l'identique"
        );
        // `Exposes` : `read` rend `format` — défaut `html`.
        assert_eq!(
            map.get("format")
                .and_then(|v| v.clone().try_cast::<String>()),
            Some("html".to_string()),
            "read rend format — défaut html"
        );
    }

    /// Scenario « celui d'autrui » — `list`, `read`, `create`, `update` sur le projet et
    /// l'artefact d'un autre utilisateur : `VNL-APP-ART-002` partout et rien n'est écrit.
    #[tokio::test(flavor = "multi_thread")]
    async fn celui_d_autrui() {
        let db = real_db().await;
        let _ana = user(&db, "sub-ana").await;
        let bob = user(&db, "sub-bob").await;
        let projet_bob = projet(&db, bob, "web").await;
        let id_bob = artefact(&db, bob, projet_bob, "de-Bob").await;
        let engine = moteur(db.clone(), "sub-ana");

        let texte = erreur(engine.eval_with_scope::<Dynamic>(
            &mut Scope::new(),
            &format!("artifacts::list(#{{ project: {projet_bob} }})"),
        ));
        assert!(
            texte.contains("VNL-APP-ART-002"),
            "list sans distinction : {texte}"
        );

        let texte = erreur(engine.eval_with_scope::<Dynamic>(
            &mut Scope::new(),
            &format!("artifacts::read(#{{ id: {id_bob} }})"),
        ));
        assert!(
            texte.contains("VNL-APP-ART-002"),
            "read sans distinction : {texte}"
        );

        let texte = erreur(engine.eval_with_scope::<Dynamic>(
            &mut Scope::new(),
            &format!(
                "artifacts::create(#{{ project: {projet_bob}, group: \"plan\", title: \"Maquette\", html: \"<p>x</p>\" }})"
            ),
        ));
        assert!(
            texte.contains("VNL-APP-ART-002"),
            "create sans distinction : {texte}"
        );

        let texte = erreur(engine.eval_with_scope::<Dynamic>(
            &mut Scope::new(),
            &format!("artifacts::update(#{{ id: {id_bob}, title: \"Piraté\" }})"),
        ));
        assert!(
            texte.contains("VNL-APP-ART-002"),
            "update sans distinction : {texte}"
        );

        // Rien n'est écrit : l'artefact de Bob est intact, aucun autre n'apparaît.
        let total = crate::db::entities::artifacts::Entity::find()
            .count(&db)
            .await
            .expect("le comptage aboutit");
        assert_eq!(total, 1, "rien n'est écrit");
        let ligne = crate::db::entities::artifacts::Entity::find_by_id(id_bob)
            .one(&db)
            .await
            .expect("la requête aboutit")
            .expect("l'artefact de Bob existe toujours");
        assert_eq!(ligne.title, "de-Bob");
        assert_eq!(ligne.html, "<p>coucou</p>");
    }

    /// Scenario « trop gros » — un `html` de plus de 1 Mio à `create` : `VNL-APP-ART-003`
    /// suivie du code de l'entité.
    #[tokio::test(flavor = "multi_thread")]
    async fn trop_gros() {
        let db = real_db().await;
        let ana = user(&db, "sub-ana").await;
        let web = projet(&db, ana, "web").await;
        let engine = moteur(db.clone(), "sub-ana");

        let mut scope = Scope::new();
        scope.push("gros", "x".repeat(1_048_577));
        let texte = erreur(engine.eval_with_scope::<Dynamic>(
            &mut scope,
            &format!(
                "artifacts::create(#{{ project: {web}, group: \"plan\", title: \"Maquette\", html: gros }})"
            ),
        ));
        assert!(
            texte.contains("VNL-APP-ART-003"),
            "borne dépassée : {texte}"
        );
        assert!(
            texte.contains("VNL-ART-002"),
            "le code de l'entité suit : {texte}"
        );
    }

    /// `Raises` — `VNL-APP-ART-001` : argument manquant à `create`, clé inconnue.
    #[tokio::test(flavor = "multi_thread")]
    async fn argument_manquant_ou_inconnu() {
        let db = real_db().await;
        let ana = user(&db, "sub-ana").await;
        let web = projet(&db, ana, "web").await;
        let engine = moteur(db.clone(), "sub-ana");

        // `html` manquant à create.
        let texte = erreur(engine.eval_with_scope::<Dynamic>(
            &mut Scope::new(),
            &format!(
                "artifacts::create(#{{ project: {web}, group: \"plan\", title: \"Maquette\" }})"
            ),
        ));
        assert!(
            texte.contains("VNL-APP-ART-001"),
            "argument manquant : {texte}"
        );

        // Clé inconnue.
        let texte = erreur(engine.eval_with_scope::<Dynamic>(
            &mut Scope::new(),
            &format!(
                "artifacts::create(#{{ project: {web}, group: \"plan\", title: \"Maquette\", html: \"<p>x</p>\", extra: 1 }})"
            ),
        ));
        assert!(texte.contains("VNL-APP-ART-001"), "clé inconnue : {texte}");
    }

    /// Scenario « créer un SVG » (`./artifacts_module.sdd`) — `create` avec
    /// `format: "svg"` puis `read` : le format et le contenu sont relus ; `list` rend
    /// aussi `format` (`Exposes`) ; un format inconnu rend `VNL-APP-ART-003` suivi de
    /// `VNL-ART-006` (même borne que l'entité).
    #[tokio::test(flavor = "multi_thread")]
    async fn creer_un_svg() {
        let db = real_db().await;
        let ana = user(&db, "sub-ana").await;
        let web = projet(&db, ana, "web").await;
        let engine = moteur(db.clone(), "sub-ana");

        let dessin = "<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>";
        let mut scope = Scope::new();
        scope.push("dessin", dessin);

        // create avec format svg -> #{ id }.
        let cree = engine
            .eval_with_scope::<Dynamic>(
                &mut scope,
                &format!(
                    "artifacts::create(#{{ project: {web}, group: \"plans\", title: \"Schema\", html: dessin, format: \"svg\" }})"
                ),
            )
            .expect("create svg réussit");
        let id = champ_id(&cree, "id");
        assert!(id > 0, "create rend un identifiant : {cree:?}");

        // read : le format ET le contenu sont relus à l'identique.
        let relu = engine
            .eval_with_scope::<Dynamic>(
                &mut Scope::new(),
                &format!("artifacts::read(#{{ id: {id} }})"),
            )
            .expect("read réussit");
        let map = relu.clone().try_cast::<Map>().expect("read rend une map");
        assert_eq!(
            map.get("format")
                .and_then(|v| v.clone().try_cast::<String>()),
            Some("svg".to_string()),
            "le format est relu : {relu:?}"
        );
        assert_eq!(
            map.get("html").and_then(|v| v.clone().try_cast::<String>()),
            Some(dessin.to_string()),
            "le contenu est relu à l'identique"
        );

        // `Exposes` : `list` rend aussi `format`.
        let liste = engine
            .eval_with_scope::<Dynamic>(
                &mut Scope::new(),
                &format!("artifacts::list(#{{ project: {web} }})"),
            )
            .expect("list réussit");
        let ligne = liste
            .as_array_ref()
            .expect("list rend un tableau")
            .first()
            .cloned()
            .and_then(Dynamic::try_cast::<Map>)
            .expect("une ligne listée");
        assert_eq!(
            ligne
                .get("format")
                .and_then(|v| v.clone().try_cast::<String>()),
            Some("svg".to_string()),
            "list rend le format : {liste:?}"
        );

        // Un format inconnu : `VNL-APP-ART-003` suivi du code de l'entité `VNL-ART-006`.
        let texte = erreur(engine.eval_with_scope::<Dynamic>(
            &mut scope,
            &format!(
                "artifacts::create(#{{ project: {web}, group: \"plans\", title: \"Doc\", html: dessin, format: \"pdf\" }})"
            ),
        ));
        assert!(
            texte.contains("VNL-APP-ART-003"),
            "format inconnu : {texte}"
        );
        assert!(texte.contains("VNL-ART-006"), "le code suit : {texte}");

        // Un `svg` qui n'est pas un dessin : même borne, même code (entité).
        let texte = erreur(engine.eval_with_scope::<Dynamic>(
            &mut Scope::new(),
            &format!(
                "artifacts::create(#{{ project: {web}, group: \"plans\", title: \"Doc\", html: \"<p>x</p>\", format: \"svg\" }})"
            ),
        ));
        assert!(
            texte.contains("VNL-APP-ART-003"),
            "svg non-dessin : {texte}"
        );
        assert!(texte.contains("VNL-ART-006"), "le code suit : {texte}");
    }

    /// `Exposes` : `update(#{ id, title?, group?, html?, format? })` — la paire
    /// format/contenu fusionnée (champ porté, sinon valeur courante) est revalidée comme
    /// par l'entité : un format inconnu ou un `svg` hors dessin rend `VNL-APP-ART-003`
    /// suivi de `VNL-ART-006`.
    #[tokio::test(flavor = "multi_thread")]
    async fn maj_format_svg() {
        let db = real_db().await;
        let ana = user(&db, "sub-ana").await;
        let web = projet(&db, ana, "web").await;
        let engine = moteur(db.clone(), "sub-ana");

        // Un artefact html de départ.
        let cree = engine
            .eval_with_scope::<Dynamic>(
                &mut Scope::new(),
                &format!(
                    "artifacts::create(#{{ project: {web}, group: \"plans\", title: \"Page\", html: \"<p>x</p>\" }})"
                ),
            )
            .expect("create réussit");
        let id = champ_id(&cree, "id");

        // format svg + contenu svg : accepté, puis relu.
        let dessin = "<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>";
        let mut scope = Scope::new();
        scope.push("dessin", dessin);
        let maj = engine
            .eval_with_scope::<Dynamic>(
                &mut scope,
                &format!("artifacts::update(#{{ id: {id}, html: dessin, format: \"svg\" }})"),
            )
            .expect("la paire svg valide est acceptée");
        assert_eq!(champ_id(&maj, "id"), id, "update rend #{{ id }}");
        let relu = engine
            .eval_with_scope::<Dynamic>(
                &mut Scope::new(),
                &format!("artifacts::read(#{{ id: {id} }})"),
            )
            .expect("read réussit");
        let map = relu.clone().try_cast::<Map>().expect("read rend une map");
        assert_eq!(
            map.get("format")
                .and_then(|v| v.clone().try_cast::<String>()),
            Some("svg".to_string()),
            "format persisté : {relu:?}"
        );
        assert_eq!(
            map.get("html").and_then(|v| v.clone().try_cast::<String>()),
            Some(dessin.to_string()),
            "contenu relu à l'identique"
        );

        // format inconnu porté : `VNL-APP-ART-003` suivi de `VNL-ART-006`.
        let texte = erreur(engine.eval_with_scope::<Dynamic>(
            &mut Scope::new(),
            &format!("artifacts::update(#{{ id: {id}, format: \"pdf\" }})"),
        ));
        assert!(
            texte.contains("VNL-APP-ART-003"),
            "format inconnu à la mise à jour : {texte}"
        );
        assert!(texte.contains("VNL-ART-006"), "le code suit : {texte}");

        // Contenu html porté seul sur un artefact svg : la paire fusionnée est
        // revalidée — refusé de même.
        let texte = erreur(engine.eval_with_scope::<Dynamic>(
            &mut Scope::new(),
            &format!("artifacts::update(#{{ id: {id}, html: \"<p>x</p>\" }})"),
        ));
        assert!(
            texte.contains("VNL-APP-ART-003"),
            "contenu html sur artefact svg : {texte}"
        );
        assert!(texte.contains("VNL-ART-006"), "le code suit : {texte}");
    }

    /// Scenario « désigner le projet par son nom » — un projet `web` de l'appelant et un
    /// projet `web` d'un autre utilisateur : `create` puis `list` avec `project: "web"`
    /// créent et listent dans le projet DE L'APPELANT ; `read` rend `project: "web"` ;
    /// un nom inconnu rend `VNL-APP-ART-002`.
    #[tokio::test(flavor = "multi_thread")]
    async fn designer_le_projet_par_son_nom() {
        let db = real_db().await;
        let ana = user(&db, "sub-ana").await;
        let bob = user(&db, "sub-bob").await;
        let web_ana = projet(&db, ana, "web").await;
        let web_bob = projet(&db, bob, "web").await;
        // Un artefact dans le projet d'autrui du MÊME nom : ne doit jamais apparaître.
        let _id_bob = artefact(&db, bob, web_bob, "de-Bob").await;
        let engine = moteur(db.clone(), "sub-ana");

        // create avec le nom : l'artefact va dans le projet de l'appelant.
        let cree = engine
            .eval_with_scope::<Dynamic>(
                &mut Scope::new(),
                "artifacts::create(#{ project: \"web\", group: \"plan\", title: \"Maquette\", html: \"<p>x</p>\" })",
            )
            .expect("create par nom réussit");
        let id = champ_id(&cree, "id");

        // L'artefact est bien rangé dans le projet de l'appelant, pas dans celui de Bob.
        let ligne = crate::db::entities::artifacts::Entity::find_by_id(
            i32::try_from(id).expect("l'identifiant tient dans un i32"),
        )
        .one(&db)
        .await
        .expect("la requête aboutit")
        .expect("l'artefact existe");
        assert_eq!(
            ligne.project_id, web_ana,
            "créé dans le projet de l'appelant"
        );
        assert_eq!(ligne.owner_id, ana);

        // list par nom : l'artefact de l'appelant, pas ceux de Bob.
        let liste = engine
            .eval_with_scope::<Dynamic>(&mut Scope::new(), "artifacts::list(#{ project: \"web\" })")
            .expect("list par nom réussit");
        let lignes: Vec<Map> = liste
            .as_array_ref()
            .expect("list rend un tableau")
            .iter()
            .map(|element| {
                element
                    .clone()
                    .try_cast::<Map>()
                    .expect("chaque ligne est une map")
            })
            .collect();
        assert_eq!(
            lignes.len(),
            1,
            "seul l'artefact de l'appelant est listé : {liste:?}"
        );
        assert_eq!(
            lignes[0]
                .get("title")
                .and_then(|v| v.clone().try_cast::<String>()),
            Some("Maquette".to_string())
        );

        // read rend le NOM du projet.
        let relu = engine
            .eval_with_scope::<Dynamic>(
                &mut Scope::new(),
                &format!("artifacts::read(#{{ id: {id} }})"),
            )
            .expect("read réussit");
        let map = relu.clone().try_cast::<Map>().expect("read rend une map");
        assert_eq!(
            map.get("project")
                .and_then(|v| v.clone().try_cast::<String>()),
            Some("web".to_string()),
            "read rend le nom du projet : {relu:?}"
        );

        // Un nom inconnu : `VNL-APP-ART-002`, sans distinction (list et create).
        let texte = erreur(engine.eval_with_scope::<Dynamic>(
            &mut Scope::new(),
            "artifacts::list(#{ project: \"inconnu\" })",
        ));
        assert!(
            texte.contains("VNL-APP-ART-002"),
            "nom inconnu à list : {texte}"
        );
        let texte = erreur(engine.eval_with_scope::<Dynamic>(
            &mut Scope::new(),
            "artifacts::create(#{ project: \"inconnu\", group: \"plan\", title: \"X\", html: \"<p>x</p>\" })",
        ));
        assert!(
            texte.contains("VNL-APP-ART-002"),
            "nom inconnu à create : {texte}"
        );

        // L'identifiant entier reste accepté (`Exposes` : « l'identifiant entier reste
        // accepté ») — non-régression de la forme précédente.
        let liste_entier = engine
            .eval_with_scope::<Dynamic>(
                &mut Scope::new(),
                &format!("artifacts::list(#{{ project: {web_ana} }})"),
            )
            .expect("list par identifiant réussit");
        assert_eq!(
            liste_entier
                .as_array_ref()
                .expect("list rend un tableau")
                .len(),
            1,
            "l'identifiant entier liste le même projet"
        );
    }

    /// Scenario « les exemples du skill s'exécutent » — chaque bloc `rhai` du skill
    /// `vanyline-artifacts` qui appelle `G_artifacts::` est extrait du fichier source
    /// (LU, pas recopié — même patron que `les_exemples_des_skills_s_executent` de
    /// `toolsets.rs`) et exécuté par le module d'hôte monté sous le nom `G_artifacts`
    /// (le toolset `G_artifacts` transmet l'argument sans transformation,
    /// `./artifacts_toolset.rhai`). Le projet du nom que le skill emploie est semé
    /// (Given : « un projet du nom qu'ilemploie »). Aucun exemple ne doit échouer.
    #[tokio::test(flavor = "multi_thread")]
    async fn les_exemples_du_skill_s_executent() {
        let skill = include_str!("./skills/vanyline-artifacts.md");

        // Le nom du projet que le skill emploie dans ses exemples — c'est lui que le
        // test sème. Extrait du texte (pas recopié) : un renommage fait échouer ce test.
        let nom_projet = skill
            .split("project: \"")
            .nth(1)
            .and_then(|reste| reste.split('"').next())
            .expect("le skill cite un projet entre guillemets dans ses exemples");

        // Dans l'ordre du document, chaque bloc `rhai` contenant `G_artifacts::`.
        let blocs: Vec<String> = blocs_rhai(skill)
            .into_iter()
            .filter(|bloc| bloc.contains("G_artifacts::"))
            .collect();
        // Garde de non-vacuité : le skill cite `G_artifacts::` donc porte au moins un
        // exemple exécutable ; une extraction qui ne trouve rien échoue ici.
        assert!(
            !blocs.is_empty(),
            "le skill `vanyline-artifacts` cite `G_artifacts::` mais aucun bloc \
             d'exemple n'est extrait"
        );

        let db = real_db().await;
        let ana = user(&db, "sub-ana").await;
        projet(&db, ana, nom_projet).await;
        let engine = moteur_g_artifacts(db.clone(), "sub-ana");

        for bloc in &blocs {
            // Chaque exemple est un appel complet `G_artifacts::fonction(#{ … })` suivi
            // d'un commentaire `// => …` : le parseur rhai tranche — une évaluation qui
            // échoue porte la dernière erreur avec le bloc fautif.
            if let Err(erreur) = engine.eval_with_scope::<Dynamic>(&mut Scope::new(), bloc) {
                panic!(
                    "l'exemple du skill `vanyline-artifacts` échoue : {erreur}\n\
                     --- bloc ---\n{bloc}"
                );
            }
        }

        // Les exemples ont réellement écrit : un artefact par exemple `create`.
        let total = crate::db::entities::artifacts::Entity::find()
            .count(&db)
            .await
            .expect("le comptage aboutit");
        let nb_create = blocs
            .iter()
            .filter(|bloc| bloc.contains("G_artifacts::create("))
            .count();
        assert_eq!(
            total,
            u64::try_from(nb_create).expect("le comptage des exemples tient dans un u64"),
            "un artefact créé par exemple `create` du skill"
        );
    }

    /// Le module d'hôte `artifacts` monté SOUS LE NOM `G_artifacts` — le nom que les
    /// exemples du skill citent — pour le sujet donné. Le toolset `G_artifacts`
    /// (`./artifacts_toolset.rhai`) se contente de transmettre l'argument au module
    /// `artifacts` sans transformation : monter le module directement sous le nom du
    /// toolset revient à exécuter les exemples tels quels.
    fn moteur_g_artifacts(db: DatabaseConnection, sujet: &str) -> Engine {
        let mut registre = HostModules::new();
        registre
            .register(Arc::new(ArtifactsModule::new(db.clone())))
            .expect("le module d'hôte s'enregistre");
        let mut engine = Engine::new();
        for (_nom, module) in
            mount_host_modules(&registre, db, &HostCall::new(sujet), HostSelect::All)
        {
            engine.register_static_module("G_artifacts", Arc::new(module));
        }
        engine
    }

    /// Extrait les blocs de code rhai d'un skill — la convention d'auteur : les exemples
    /// vivent dans les fichiers .md, les tests les LISENT (plus de copie dans le test).
    /// Même extraction que `blocs_rhai` de `toolsets.rs` (fonction privée de ce module).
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
}
