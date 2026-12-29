use miryad_core::auth::AuthPrincipal;
use miryad_core::resource::{AccessPolicy, HookError, MiryadResource};
use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

/// Borne de `group` et `title` : 200 octets, non vides (`VNL-ART-001`).
pub(crate) const MAX_NOM_OCTETS: usize = 200;
/// Borne de `html` : 1 Mio d'octets (`VNL-ART-002`, `dsd/app/artifacts.md#FR-5`).
pub(crate) const MAX_HTML_OCTETS: usize = 1_048_576;
/// Nombre maximal d'artefacts par projet (`VNL-ART-004`, `dsd/app/artifacts.md#FR-5`).
pub(crate) const MAX_ARTIFACTS_PAR_PROJET: u64 = 200;
/// Format « page HTML autonome » — le défaut quand `format` n'est pas fourni
/// (`./artifacts.sdd` `Exposes`, migration `m20261229_000001_add_artifacts_format`).
const FORMAT_HTML: &str = "html";
/// Format « dessin SVG » — le contenu doit commencer par `<svg` (`VNL-ART-006`).
const FORMAT_SVG: &str = "svg";

/// Rejet applicatif partagé : `(code, message)` — enveloppé en `HookError` par l'entité et
/// rendu au script rhai par le module d'hôte (`../../sessions/artifacts_module.sdd`), qui
/// applique « les mêmes bornes et contrôles que l'entité ».
pub(crate) type Rejet = (&'static str, String);

/// Bornes de `group` et `title` : non vides, au plus [`MAX_NOM_OCTETS`] octets — sinon
/// `VNL-ART-001`.
pub(crate) fn valider_noms(groupe: &str, titre: &str) -> Result<(), Rejet> {
    for (champ, valeur) in [("group", groupe), ("title", titre)] {
        if valeur.is_empty() {
            return Err(("VNL-ART-001", format!("{champ} must not be empty")));
        }
        if valeur.len() > MAX_NOM_OCTETS {
            return Err((
                "VNL-ART-001",
                format!("{champ} must be at most {MAX_NOM_OCTETS} bytes"),
            ));
        }
    }
    Ok(())
}

/// Borne de `html` : au plus [`MAX_HTML_OCTETS`] octets — sinon `VNL-ART-002`. Le contenu
/// n'est jamais transformé ni journalisé (`./artifacts.sdd` `Must not`).
pub(crate) fn valider_html(html: &str) -> Result<(), Rejet> {
    if html.len() > MAX_HTML_OCTETS {
        return Err((
            "VNL-ART-002",
            format!("html must be at most {MAX_HTML_OCTETS} bytes"),
        ));
    }
    Ok(())
}

/// Le contenu commence-t-il par `<svg`, blanks, déclaration XML (`<?xml ... ?>`) et
/// commentaires (`<!-- ... -->`) passés ? (`VNL-ART-006`, `./artifacts.sdd` `Raises`.)
fn commence_par_svg(contenu: &str) -> bool {
    let mut reste = contenu;
    loop {
        reste = reste.trim_start();
        if let Some(sans) = reste.strip_prefix("<?") {
            match sans.split_once("?>") {
                Some((_, apres)) => reste = apres,
                None => return false,
            }
        } else if let Some(sans) = reste.strip_prefix("<!--") {
            match sans.split_once("-->") {
                Some((_, apres)) => reste = apres,
                None => return false,
            }
        } else {
            return reste.starts_with("<svg");
        }
    }
}

/// `VNL-ART-006` (`./artifacts.sdd` `Raises`) : `format` vaut `html` ou `svg` ; un contenu
/// `svg` commence par `<svg` (blancs, déclaration XML et commentaires passés). Le contenu
/// n'est jamais journalisé — seul le format divergent l'est, dans le message de rejet.
/// `pub(crate)` : le module d'hôte `../../sessions/artifacts_module.rs` applique « les mêmes
/// bornes et contrôles que l'entité » (`../../sessions/artifacts_module.sdd` `Must`).
pub(crate) fn valider_format(format: &str, contenu: &str) -> Result<(), Rejet> {
    match format {
        FORMAT_HTML => Ok(()),
        FORMAT_SVG => {
            if commence_par_svg(contenu) {
                Ok(())
            } else {
                Err((
                    "VNL-ART-006",
                    "svg content must start with <svg".to_string(),
                ))
            }
        }
        autre => Err((
            "VNL-ART-006",
            format!("format must be html or svg, got {autre:?}"),
        )),
    }
}

/// Le projet `project_id` existe et appartient à `owner_id` — sinon `VNL-ART-003`.
///
/// # Errors
///
/// [`HookError`] portant `VNL-ART-003` si le projet est absent ou d'un autre utilisateur ;
/// toute `DbErr` de lecture est enveloppée en `HookError` sans code (panne de base).
pub(crate) async fn verifier_projet<C>(
    db: &C,
    project_id: i32,
    owner_id: i32,
) -> Result<(), HookError>
where
    C: sea_orm::ConnectionTrait,
{
    let projet = super::projects::Entity::find()
        .filter(super::projects::Column::Id.eq(project_id))
        .filter(super::projects::Column::OwnerId.eq(owner_id))
        .one(db)
        .await?;
    if projet.is_none() {
        return Err(HookError::with_code(
            "VNL-ART-003",
            "project not found for this caller",
        ));
    }
    Ok(())
}

/// Au plus [`MAX_ARTIFACTS_PAR_PROJET`] artefacts dans le projet — sinon `VNL-ART-004`.
///
/// # Errors
///
/// [`HookError`] portant `VNL-ART-004` si le projet est plein ; toute `DbErr` de comptage
/// est enveloppée en `HookError` sans code (panne de base).
pub(crate) async fn verifier_compteur<C>(db: &C, project_id: i32) -> Result<(), HookError>
where
    C: sea_orm::ConnectionTrait,
{
    let total = Entity::find()
        .filter(Column::ProjectId.eq(project_id))
        .count(db)
        .await?;
    if total >= MAX_ARTIFACTS_PAR_PROJET {
        return Err(HookError::with_code(
            "VNL-ART-004",
            format!("project already holds {MAX_ARTIFACTS_PAR_PROJET} artifacts"),
        ));
    }
    Ok(())
}

/// Valeur texte d'un champ d'`ActiveModel` à la création : `NotSet` vaut la chaîne vide
/// (un champ absent à la création est un champ vide — refusé par [`valider_noms`]).
fn texte_creation(champ: &sea_orm::ActiveValue<String>) -> &str {
    match champ {
        sea_orm::ActiveValue::Set(v) | sea_orm::ActiveValue::Unchanged(v) => v.as_str(),
        sea_orm::ActiveValue::NotSet => "",
    }
}

/// Valeur texte d'un champ d'`ActiveModel` à la mise à jour : `None` si le champ n'est pas
/// porté (non fourni — [`avant_mise_a_jour`] retombant alors sur la valeur courante de
/// [`Model`], déjà validée à sa pose).
fn texte_mise_a_jour(champ: &sea_orm::ActiveValue<String>) -> Option<&str> {
    match champ {
        sea_orm::ActiveValue::Set(v) | sea_orm::ActiveValue::Unchanged(v) => Some(v.as_str()),
        sea_orm::ActiveValue::NotSet => None,
    }
}

/// Enveloppe un [`Rejet`] en [`HookError`] portant son code (422 côté REST).
fn rejet(erreur: Rejet) -> HookError {
    HookError::with_code(erreur.0, erreur.1)
}

/// Page HTML autonome de planification rattachée à un projet et rangée dans un groupe nommé
/// (`dsd/app/artifacts.md#FR-1`, `DEC-1`). Son contenu vient d'un LLM : l'application le
/// stocke et ne l'interprète jamais. Schéma :
/// `../../migration/m20261210_000002_create_vanyline_artifacts.sdd`. Contrat : `./artifacts.sdd`.
// Consommateurs de production : montage REST (`../../main.rs`) et module d'hôte
// (`../../sessions/artifacts_module.rs`) — mêmes lots.
#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, utoipa::ToSchema, DeriveEntityModel)]
#[schema(as = Artifact)]
#[sea_orm(table_name = "vanyline_artifacts")]
pub struct Model {
    // `#[serde(default)]` sur `id`/`owner_id` : les payloads de création du frontend
    // n'envoient ni l'un ni l'autre (écrasés de toute façon par `resource_router`).
    #[sea_orm(primary_key)]
    #[serde(default)]
    pub id: i32,
    /// Utilisateur miryad-core propriétaire — posé par miryad-core, jamais éditable.
    #[serde(default)]
    pub owner_id: i32,
    /// Projet propriétaire (`vanyline_projects.id`), immuable après création.
    pub project_id: i32,
    /// Nom du groupe de planification (≤ 200 octets, non vide).
    pub group: String,
    /// Titre de la page (≤ 200 octets, non vide).
    pub title: String,
    /// Format du contenu : `html` (défaut — posé par le hook quand le champ n'est pas
    /// fourni) ou `svg` (`VNL-ART-006`, `./artifacts.sdd` `Exposes`). Le nom de colonne
    /// `html` est gardé quel que soit le format : c'est le contenu, pas le format, que la
    /// colonne porte.
    #[serde(default)]
    pub format: String,
    /// Contenu HTML autonome — jamais transformé, nettoyé ou journalisé.
    pub html: String,
    /// Horodatage de création, posé côté serveur.
    #[schema(value_type = String, format = DateTime)]
    pub created_at: DateTimeUtc,
    /// Horodatage de dernière modification, posé côté serveur.
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: DateTimeUtc,
}

/// Aucune relation `SeaORM` déclarée : les accès sont des filtres explicites.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
#[allow(dead_code)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}

/// Corps de [`MiryadResource::before_create`] : bornes + `format` (défaut `html` quand il
/// n'est pas fourni, `VNL-ART-006` sur la paire format/contenu) + « le projet est à
/// l'appelant » + compteur, puis `created_at`/`updated_at` posés côté serveur
/// (`./artifacts.sdd` `Must`). La connexion est empruntée en lecture (contrat des hooks,
/// miryad-core `DEC-3`) : `resolve_user` ne fait qu'une lecture ici — `rest::core::create` a
/// déjà résolu l'appelant avant le hook. Helper séparé pour que le hook rende directement ce
/// futur (harnais clippy `manual_async_fn`, précédent `../app_settings.rs`).
async fn avant_creation<C>(
    db: &C,
    mut active: ActiveModel,
    principal: &AuthPrincipal,
) -> Result<ActiveModel, HookError>
where
    C: sea_orm::ConnectionTrait,
{
    valider_noms(texte_creation(&active.group), texte_creation(&active.title)).map_err(rejet)?;
    valider_html(texte_creation(&active.html)).map_err(rejet)?;
    // `format` non fourni (`NotSet`, ou chaîne vide — payload REST sans la clé,
    // `#[serde(default)]`) : il vaut `html` (`./artifacts.sdd` `Exposes`, migration
    // `m20261229_000001_add_artifacts_format`) ; la paire format/contenu est ensuite
    // validée ensemble (`VNL-ART-006`).
    let format: String = texte_creation(&active.format).into();
    let format = if format.is_empty() {
        String::from(FORMAT_HTML)
    } else {
        format
    };
    active.format = sea_orm::Set(format.clone());
    valider_format(&format, texte_creation(&active.html)).map_err(rejet)?;
    let project_id = match &active.project_id {
        sea_orm::ActiveValue::Set(v) | sea_orm::ActiveValue::Unchanged(v) => *v,
        sea_orm::ActiveValue::NotSet => 0,
    };
    let appelant =
        miryad_core::users::resolve_user(db, &principal.subject, principal.email.as_deref())
            .await?;
    verifier_projet(db, project_id, appelant.id).await?;
    verifier_compteur(db, project_id).await?;
    let maintenant = chrono::Utc::now();
    active.created_at = sea_orm::Set(maintenant);
    active.updated_at = sea_orm::Set(maintenant);
    Ok(active)
}

/// Corps de [`MiryadResource::before_update`] : `project_id` est immuable (`VNL-ART-005`) ;
/// les champs bornés revalidés s'ils sont portés (`VNL-ART-001`/`VNL-ART-002`) ; la paire
/// `format`/`html` fusionnée est revalidée `VNL-ART-006` si l'un des deux est porté ; un
/// `format` absent ou vide (payload REST sans la clé) laisse la ligne avec son format
/// existant ; `updated_at` reposé côté serveur. Synchrone (aucun accès base) ; le hook rend
/// ce résultat via [`std::future::ready`] (harnais clippy `manual_async_fn`/`unused_async`,
/// précédent `../app_settings.rs`).
fn avant_mise_a_jour(mut active: ActiveModel, existing: &Model) -> Result<ActiveModel, HookError> {
    match &active.project_id {
        sea_orm::ActiveValue::Set(project_id) if *project_id != existing.project_id => {
            return Err(HookError::with_code(
                "VNL-ART-005",
                "project_id is immutable",
            ));
        }
        _ => {}
    }
    // Chaque champ porté est revalidé seul, ou non ; un champ non porté retombe sur sa
    // valeur courante (même motif que le module d'hôte
    // `../../sessions/artifacts_module.rs::mettre_a_jour`).
    let groupe = texte_mise_a_jour(&active.group).unwrap_or(existing.group.as_str());
    let titre = texte_mise_a_jour(&active.title).unwrap_or(existing.title.as_str());
    valider_noms(groupe, titre).map_err(rejet)?;
    if let Some(html) = texte_mise_a_jour(&active.html) {
        valider_html(html).map_err(rejet)?;
    }
    // `format` et `html` portés : la paire fusionnée (champ porté, sinon valeur courante)
    // est revalidée `VNL-ART-006` — une mise à jour du contenu ou du format est revalidée de
    // même (`./artifacts.sdd`, Scenario « un dessin SVG »). Une chaîne vide (payload REST
    // sans la clé) vaut « non porté ».
    let format_porte = texte_mise_a_jour(&active.format).filter(|format| !format.is_empty());
    let html_porte = texte_mise_a_jour(&active.html);
    if format_porte.is_some() || html_porte.is_some() {
        let format = format_porte.unwrap_or(existing.format.as_str());
        let contenu = html_porte.unwrap_or(existing.html.as_str());
        valider_format(format, contenu).map_err(rejet)?;
    }
    // `format` non porté ou vide (`NotSet`, ou payload REST sans la clé — `#[serde(default)]`
    // puis mark-all-set du `resource_router`) : la ligne garde son format existant, la
    // chaîne vide n'est jamais écrite (Scenario « mise à jour REST sans format »).
    if format_porte.is_none() {
        active.format = sea_orm::Set(existing.format.clone());
    }
    active.updated_at = sea_orm::Set(chrono::Utc::now());
    Ok(active)
}

impl MiryadResource for Entity {
    fn resource_name() -> &'static str {
        "artifacts"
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

    fn filterable_columns() -> Vec<Column> {
        vec![Column::ProjectId, Column::Group]
    }

    fn sortable_columns() -> Vec<Column> {
        vec![Column::Title, Column::UpdatedAt]
    }

    /// Voir [`avant_creation`].
    fn before_create<C>(
        db: &C,
        active: Self::ActiveModel,
        principal: &AuthPrincipal,
    ) -> impl std::future::Future<Output = Result<Self::ActiveModel, HookError>> + Send
    where
        C: sea_orm::ConnectionTrait,
        Self::ActiveModel: Send,
    {
        avant_creation(db, active, principal)
    }

    /// Voir [`avant_mise_a_jour`].
    fn before_update<C>(
        _db: &C,
        active: Self::ActiveModel,
        existing: &Self::Model,
        _principal: &AuthPrincipal,
    ) -> impl std::future::Future<Output = Result<Self::ActiveModel, HookError>> + Send
    where
        C: sea_orm::ConnectionTrait,
        Self::ActiveModel: Send,
    {
        std::future::ready(avant_mise_a_jour(active, existing))
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {

    use super::*;
    use crate::db::test_support::real_db;
    use sea_orm::{
        ActiveModelTrait, ActiveValue::NotSet, ColumnTrait, IntoActiveModel, QueryFilter, Set,
    };

    /// Identifiant d'un utilisateur, via le chemin officiel miryad-core.
    async fn user(db: &DatabaseConnection, subject: &str) -> i32 {
        miryad_core::users::resolve_user(db, subject, None)
            .await
            .expect("user resolves")
            .id
    }

    /// Pose un projet (SQL brut, indépendamment du hook) et rend son identifiant.
    async fn poser_projet(db: &DatabaseConnection, owner: i32, name: &str) -> i32 {
        crate::db::entities::projects::Entity::insert(crate::db::entities::projects::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            name: Set(name.to_string()),
            missing_since: NotSet,
            created_at: NotSet,
        })
        .exec(db)
        .await
        .expect("project inserts")
        .last_insert_id
    }

    /// Pose un artefact DIRECTEMENT (hors hook — fixture), et rend son identifiant.
    async fn artefact(db: &DatabaseConnection, owner: i32, project: i32, title: &str) -> i32 {
        let now = chrono::Utc::now();
        Entity::insert(ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            project_id: Set(project),
            group: Set("plan".to_string()),
            title: Set(title.to_string()),
            format: Set("html".to_string()),
            html: Set("<p>coucou</p>".to_string()),
            created_at: Set(now),
            updated_at: Set(now),
        })
        .exec(db)
        .await
        .expect("artifact inserts");
        Entity::find()
            .filter(Column::ProjectId.eq(project))
            .filter(Column::Title.eq(title))
            .one(db)
            .await
            .expect("query succeeds")
            .expect("artifact exists")
            .id
    }

    /// `AuthPrincipal` d'un appelant de test.
    fn principal(subject: &str) -> miryad_core::auth::AuthPrincipal {
        miryad_core::auth::AuthPrincipal {
            subject: subject.to_string(),
            email: None,
            preferred_username: None,
            source: miryad_core::auth::PrincipalSource::ApiToken { token_id: 1 },
        }
    }

    /// Corps de création (mark-all-set : tout vient du body, comme par `resource_router`).
    /// `format` non porté — le hook pose le défaut `html` (`format_de_faut_html`).
    fn creation(project: i32, group: &str, title: &str, html: &str) -> ActiveModel {
        ActiveModel {
            id: NotSet,
            owner_id: Set(0),
            project_id: Set(project),
            group: Set(group.to_string()),
            title: Set(title.to_string()),
            format: NotSet,
            html: Set(html.to_string()),
            created_at: NotSet,
            updated_at: NotSet,
        }
    }

    /// Code porté par un refus de hook.
    fn code(erreur: miryad_core::resource::HookError) -> Option<String> {
        erreur.code
    }

    /// `Exposes` : contrat de ressource — nom, politiques `OwnerOnly`, colonne propriétaire,
    /// filtres `project_id`/`group`, tri `title`/`updated_at`.
    #[test]
    fn contrat_de_ressource() {
        assert_eq!(Entity::resource_name(), "artifacts");
        assert_eq!(Entity::read_policy(), AccessPolicy::OwnerOnly);
        assert_eq!(Entity::write_policy(), AccessPolicy::OwnerOnly);
        assert!(matches!(Entity::owner_column(), Some(Column::OwnerId)));
        let filtres = Entity::filterable_columns();
        assert!(
            filtres.iter().any(|c| matches!(c, Column::ProjectId)),
            "filtre project_id"
        );
        assert!(
            filtres.iter().any(|c| matches!(c, Column::Group)),
            "filtre group"
        );
        let tris = Entity::sortable_columns();
        assert!(tris.iter().any(|c| matches!(c, Column::Title)), "tri title");
        assert!(
            tris.iter().any(|c| matches!(c, Column::UpdatedAt)),
            "tri updated_at"
        );
    }

    /// Scenario: `sur son projet seulement` — Ana crée dans chacun de ses… non : dans son
    /// projet puis dans celui de Bob ; le premier est créé, le second refusé `VNL-ART-003`.
    #[tokio::test]
    async fn sur_son_projet_seulement() {
        let db = real_db().await;
        let ana = user(&db, "ana").await;
        let bob = user(&db, "bob").await;
        let projet_ana = poser_projet(&db, ana, "web").await;
        let projet_bob = poser_projet(&db, bob, "web").await;

        let ok = Entity::before_create(
            &db,
            creation(projet_ana, "plan", "Maquette", "<p>x</p>"),
            &principal("ana"),
        )
        .await;
        assert!(ok.is_ok(), "le projet d'Ana accepte : {:?}", ok.err());

        let refus = Entity::before_create(
            &db,
            creation(projet_bob, "plan", "Maquette", "<p>x</p>"),
            &principal("ana"),
        )
        .await
        .expect_err("le projet de Bob doit être refusé");
        assert_eq!(code(refus).as_deref(), Some("VNL-ART-003"));
    }

    /// Scenario: `bornes` — titre vide, groupe vide ou de plus de 200 octets : `VNL-ART-001`.
    #[tokio::test]
    async fn bornes_groupe_et_titre() {
        let db = real_db().await;
        let ana = user(&db, "ana").await;
        let projet = poser_projet(&db, ana, "web").await;

        let vide = Entity::before_create(
            &db,
            creation(projet, "plan", "", "<p>x</p>"),
            &principal("ana"),
        )
        .await
        .expect_err("titre vide refusé");
        assert_eq!(code(vide).as_deref(), Some("VNL-ART-001"));

        let groupe_vide = Entity::before_create(
            &db,
            creation(projet, "", "Maquette", "<p>x</p>"),
            &principal("ana"),
        )
        .await
        .expect_err("groupe vide refusé");
        assert_eq!(code(groupe_vide).as_deref(), Some("VNL-ART-001"));

        let long = "x".repeat(201);
        let trop_long = Entity::before_create(
            &db,
            creation(projet, &long, "Maquette", "<p>x</p>"),
            &principal("ana"),
        )
        .await
        .expect_err("groupe de 201 octets refusé");
        assert_eq!(code(trop_long).as_deref(), Some("VNL-ART-001"));

        // 200 octets : la borne passe (200 exactement est autorisé).
        let au_bord = "x".repeat(200);
        assert!(
            Entity::before_create(
                &db,
                creation(projet, &au_bord, "Maquette", "<p>x</p>"),
                &principal("ana")
            )
            .await
            .is_ok(),
            "200 octets est dans la borne"
        );
    }

    /// Scenario: `bornes` — `html` de 1 Mio plus un octet : `VNL-ART-002` ; 1 Mio exactement
    /// passe.
    #[tokio::test]
    async fn bornes_html() {
        let db = real_db().await;
        let ana = user(&db, "ana").await;
        let projet = poser_projet(&db, ana, "web").await;

        let trop_gros = "x".repeat(1_048_577);
        let refus = Entity::before_create(
            &db,
            creation(projet, "plan", "Maquette", &trop_gros),
            &principal("ana"),
        )
        .await
        .expect_err("html de 1 Mio plus un octet refusé");
        assert_eq!(code(refus).as_deref(), Some("VNL-ART-002"));

        let au_bord = "x".repeat(1_048_576);
        assert!(
            Entity::before_create(
                &db,
                creation(projet, "plan", "Maquette", &au_bord),
                &principal("ana")
            )
            .await
            .is_ok(),
            "1 Mio exactement est dans la borne"
        );
    }

    /// Scenario: `bornes` — un 201e artefact dans le projet est refusé `VNL-ART-004` ; le
    /// 200e (après 199 posés) passe.
    #[tokio::test]
    async fn bornes_compteur() {
        let db = real_db().await;
        let ana = user(&db, "ana").await;
        let projet = poser_projet(&db, ana, "web").await;

        // 199 artefacts posés hors hook : le prochain est le 200e.
        for rang in 0..199 {
            artefact(&db, ana, projet, &format!("a{rang}")).await;
        }
        assert!(
            Entity::before_create(
                &db,
                creation(projet, "plan", "Maquette", "<p>x</p>"),
                &principal("ana")
            )
            .await
            .is_ok(),
            "le 200e artefact passe"
        );

        // Le 200e est posé ; le suivant est refusé.
        artefact(&db, ana, projet, "a200").await;
        let plein = Entity::before_create(
            &db,
            creation(projet, "plan", "Maquette", "<p>x</p>"),
            &principal("ana"),
        )
        .await
        .expect_err("le 201e artefact doit être refusé");
        assert_eq!(code(plein).as_deref(), Some("VNL-ART-004"));
    }

    /// `Must` : `created_at` et `updated_at` sont posés côté serveur à la création ; la mise à
    /// jour re-pose `updated_at`.
    #[tokio::test]
    async fn horodatages_poses_cote_serveur() {
        let db = real_db().await;
        let ana = user(&db, "ana").await;
        let projet = poser_projet(&db, ana, "web").await;
        let avant = chrono::Utc::now()
            .checked_sub_signed(chrono::TimeDelta::try_minutes(5).expect("5 minutes est valide"))
            .expect("representable");

        let active = Entity::before_create(
            &db,
            creation(projet, "plan", "Maquette", "<p>x</p>"),
            &principal("ana"),
        )
        .await
        .expect("création acceptée");
        assert!(
            !matches!(active.created_at, sea_orm::ActiveValue::NotSet)
                && !matches!(active.updated_at, sea_orm::ActiveValue::NotSet),
            "les deux horodatages sont posés par le hook"
        );
        let id = Entity::insert(active)
            .exec(&db)
            .await
            .expect("inserts")
            .last_insert_id;

        let ligne = Entity::find_by_id(id)
            .one(&db)
            .await
            .expect("query succeeds")
            .expect("row exists");
        assert!(ligne.created_at > avant, "created_at dans la fenêtre");
        assert!(
            ligne.updated_at >= ligne.created_at,
            "updated_at ≥ created_at"
        );
    }

    /// `Raises` : `VNL-ART-005` — `project_id` modifié à la mise à jour ; `VNL-ART-001`/
    /// `VNL-ART-002` sur les champs bornés d'une mise à jour.
    #[tokio::test]
    async fn maj_bornes_et_immutabilite_du_projet() {
        let db = real_db().await;
        let ana = user(&db, "ana").await;
        let projet = poser_projet(&db, ana, "web").await;
        let autre = poser_projet(&db, ana, "autre").await;
        let id = artefact(&db, ana, projet, "Maquette").await;
        let existante = Entity::find_by_id(id)
            .one(&db)
            .await
            .expect("query succeeds")
            .expect("row exists");

        // `project_id` différent : refusé.
        let deplace = ActiveModel {
            project_id: Set(autre),
            ..existante.clone().into_active_model()
        };
        let refus = Entity::before_update(&db, deplace, &existante, &principal("ana"))
            .await
            .expect_err("project_id modifié refusé");
        assert_eq!(code(refus).as_deref(), Some("VNL-ART-005"));

        // `project_id` inchangé : accepté.
        let stable = ActiveModel {
            project_id: Set(projet),
            ..existante.clone().into_active_model()
        };
        assert!(
            Entity::before_update(&db, stable, &existante, &principal("ana"))
                .await
                .is_ok(),
            "project_id inchangé accepté"
        );

        // Titre hors borne à la mise à jour : refusé.
        let titre_vide = ActiveModel {
            title: Set(String::new()),
            ..existante.clone().into_active_model()
        };
        let refus = Entity::before_update(&db, titre_vide, &existante, &principal("ana"))
            .await
            .expect_err("titre vide à la mise à jour refusé");
        assert_eq!(code(refus).as_deref(), Some("VNL-ART-001"));

        // `html` hors borne à la mise à jour : refusé.
        let trop_gros = "x".repeat(1_048_577);
        let html_gros = ActiveModel {
            html: Set(trop_gros),
            ..existante.clone().into_active_model()
        };
        let refus = Entity::before_update(&db, html_gros, &existante, &principal("ana"))
            .await
            .expect_err("html hors borne à la mise à jour refusé");
        assert_eq!(code(refus).as_deref(), Some("VNL-ART-002"));
    }

    /// Scenario: `mise à jour partielle bornée` — chaque champ porté est revalidé seul, un
    /// champ non porté retombant sur la valeur courante (`existing`).
    #[tokio::test]
    async fn maj_partielle_bornee() {
        let db = real_db().await;
        let ana = user(&db, "ana").await;
        let projet = poser_projet(&db, ana, "web").await;
        let id = artefact(&db, ana, projet, "Maquette").await;
        let existante = Entity::find_by_id(id)
            .one(&db)
            .await
            .expect("query succeeds")
            .expect("row exists");

        // `title: ""` porté seul : `VNL-ART-001`.
        let seul_titre = ActiveModel {
            title: Set(String::new()),
            ..Default::default()
        };
        let refus = Entity::before_update(&db, seul_titre, &existante, &principal("ana"))
            .await
            .expect_err("titre vide porté seul doit être refusé");
        assert_eq!(code(refus).as_deref(), Some("VNL-ART-001"));

        // `group` de 201 octets porté seul : `VNL-ART-001`.
        let seul_groupe = ActiveModel {
            group: Set("x".repeat(201)),
            ..Default::default()
        };
        let refus = Entity::before_update(&db, seul_groupe, &existante, &principal("ana"))
            .await
            .expect_err("group de 201 octets porté seul doit être refusé");
        assert_eq!(code(refus).as_deref(), Some("VNL-ART-001"));

        // `html` de 1 Mio plus un octet porté seul : `VNL-ART-002`.
        let seul_html = ActiveModel {
            html: Set("x".repeat(1_048_577)),
            ..Default::default()
        };
        let refus = Entity::before_update(&db, seul_html, &existante, &principal("ana"))
            .await
            .expect_err("html hors borne porté seul doit être refusé");
        assert_eq!(code(refus).as_deref(), Some("VNL-ART-002"));
    }

    /// Corps de création avec un `format` explicite — Scenario `un dessin SVG`
    /// (`./artifacts.sdd`).
    fn creation_format(project: i32, format: &str, html: &str) -> ActiveModel {
        ActiveModel {
            format: Set(format.to_string()),
            ..creation(project, "plan", "Maquette", html)
        }
    }

    /// Scenario: `un dessin SVG` — un artefact `format: "svg"` au contenu
    /// `<?xml ...?><svg>…</svg>` est créé ; un `svg` au contenu `<p>` est refusé
    /// `VNL-ART-006`, comme tout `format` autre que `html`/`svg`.
    #[tokio::test]
    async fn un_dessin_svg() {
        let db = real_db().await;
        let ana = user(&db, "ana").await;
        let projet = poser_projet(&db, ana, "web").await;

        // svg valide : déclaration XML et commentaires passés.
        let dessin = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- un commentaire -->\n  \
                      <svg xmlns=\"http://www.w3.org/2000/svg\"></svg>";
        let ok = Entity::before_create(
            &db,
            creation_format(projet, "svg", dessin),
            &principal("ana"),
        )
        .await
        .expect("un svg valide est accepté");
        assert!(
            matches!(ok.format, Set(ref valeur) if valeur == "svg"),
            "le format porté est conservé : {:?}",
            ok.format
        );
        let id = Entity::insert(ok)
            .exec(&db)
            .await
            .expect("inserts")
            .last_insert_id;
        let ligne = Entity::find_by_id(id)
            .one(&db)
            .await
            .expect("query succeeds")
            .expect("row exists");
        assert_eq!(ligne.format, "svg", "format persisté");
        assert_eq!(ligne.html, dessin, "contenu stocké tel quel");

        // `svg` au contenu `<p>` : refusé `VNL-ART-006`.
        let refus = Entity::before_create(
            &db,
            creation_format(projet, "svg", "<p>x</p>"),
            &principal("ana"),
        )
        .await
        .expect_err("un svg qui n'est pas un dessin est refusé");
        assert_eq!(code(refus).as_deref(), Some("VNL-ART-006"));

        // `format` inconnu (`pdf`) : refusé `VNL-ART-006`.
        let refus = Entity::before_create(
            &db,
            creation_format(projet, "pdf", "<p>x</p>"),
            &principal("ana"),
        )
        .await
        .expect_err("un format inconnu est refusé");
        assert_eq!(code(refus).as_deref(), Some("VNL-ART-006"));
    }

    /// Scenario: `un dessin SVG` (seconde moitié) — une mise à jour du contenu ou du format
    /// est revalidée de même : la paire fusionnée (champ porté, sinon valeur courante) doit
    /// rester valide.
    #[tokio::test]
    async fn maj_svg_revalidee() {
        let db = real_db().await;
        let ana = user(&db, "ana").await;
        let projet = poser_projet(&db, ana, "web").await;
        let id = artefact(&db, ana, projet, "Maquette").await; // html `<p>coucou</p>`
        let existante = Entity::find_by_id(id)
            .one(&db)
            .await
            .expect("query succeeds")
            .expect("row exists");

        // `format: "svg"` porté seul sur un contenu html : refusé `VNL-ART-006`.
        let format_seul = ActiveModel {
            format: Set("svg".to_string()),
            ..Default::default()
        };
        let refus = Entity::before_update(&db, format_seul, &existante, &principal("ana"))
            .await
            .expect_err("un format svg sur contenu html est refusé");
        assert_eq!(code(refus).as_deref(), Some("VNL-ART-006"));

        // `format: "svg"` + contenu svg valide : accepté, puis écrit (partie construite
        // depuis la ligne — `id` porté, comme par le module d'hôte).
        let couple = ActiveModel {
            format: Set("svg".to_string()),
            html: Set("<svg></svg>".to_string()),
            ..existante.clone().into_active_model()
        };
        let ok = Entity::before_update(&db, couple, &existante, &principal("ana"))
            .await
            .expect("la paire valide est acceptée");
        let dessin = ok.update(&db).await.expect("la mise à jour s'applique");
        assert_eq!(dessin.format, "svg", "format persisté");

        // Puis : contenu `<p>` porté seul (format non porté, valeur courante `svg`) :
        // refusé `VNL-ART-006`.
        let html_seul = ActiveModel {
            html: Set("<p>x</p>".to_string()),
            ..Default::default()
        };
        let refus = Entity::before_update(&db, html_seul, &dessin, &principal("ana"))
            .await
            .expect_err("un contenu html sur un artefact svg est refusé");
        assert_eq!(code(refus).as_deref(), Some("VNL-ART-006"));

        // `format: "pdf"` porté : refusé `VNL-ART-006`.
        let pdf = ActiveModel {
            format: Set("pdf".to_string()),
            ..Default::default()
        };
        let refus = Entity::before_update(&db, pdf, &dessin, &principal("ana"))
            .await
            .expect_err("un format inconnu à la mise à jour est refusé");
        assert_eq!(code(refus).as_deref(), Some("VNL-ART-006"));
    }

    /// Contrat : `format` vaut `html` quand il n'est pas fourni — `NotSet` (`ActiveModel`)
    /// et la chaîne vide (payload REST sans la clé, `#[serde(default)]`) retombent tous
    /// deux sur le défaut, que le hook pose à la création.
    #[tokio::test]
    async fn format_de_faut_html() {
        let db = real_db().await;
        let ana = user(&db, "ana").await;
        let projet = poser_projet(&db, ana, "web").await;

        // `format` non porté : le hook pose `html`.
        let ok = Entity::before_create(
            &db,
            creation(projet, "plan", "Maquette", "<p>x</p>"),
            &principal("ana"),
        )
        .await
        .expect("création acceptée");
        assert!(
            matches!(ok.format, Set(ref valeur) if valeur == "html"),
            "le hook pose le défaut html : {:?}",
            ok.format
        );
        let id = Entity::insert(ok)
            .exec(&db)
            .await
            .expect("inserts")
            .last_insert_id;
        let ligne = Entity::find_by_id(id)
            .one(&db)
            .await
            .expect("query succeeds")
            .expect("row exists");
        assert_eq!(ligne.format, "html", "format persisté");

        // `format` vide (payload REST sans la clé) : le hook pose `html`.
        let vide = ActiveModel {
            format: Set(String::new()),
            ..creation(projet, "plan", "Maquette", "<p>x</p>")
        };
        let ok = Entity::before_create(&db, vide, &principal("ana"))
            .await
            .expect("un format vide retombe sur html");
        assert!(
            matches!(ok.format, Set(ref valeur) if valeur == "html"),
            "le hook pose le défaut html : {:?}",
            ok.format
        );
    }
}
