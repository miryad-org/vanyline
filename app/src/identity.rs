//! Réconciliateur d'identité : garde la base alignée sur le cluster (golden source) —
//! contrat : `./identity.sdd`.

use chrono::{DateTime, Utc};
use sea_orm::{
    ActiveValue::NotSet, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set,
};
use vanyline_lib::k8s::VnlK8sClient;

use crate::db::entities::{owner_links, projects, sandboxes};
use crate::{AppState, error::AppError};

/// Annotation de l'`Owner` portant le sujet (`sub` OIDC) de l'utilisateur miryad-core lié.
pub const OWNER_USER_ANNOTATION: &str = "vanyline.solidite.fr/user";

/// Vue en lecture d'une CR `Owner` : son nom et le sujet utilisateur de son annotation
/// [`OWNER_USER_ANNOTATION`] (`None` si absente).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnerView {
    /// `metadata.name` de la CR.
    pub name: String,
    /// Valeur de [`OWNER_USER_ANNOTATION`], `None` si l'annotation est absente.
    pub user_subject: Option<String>,
}

/// Vue en lecture d'une CR `Sandbox` : son nom (`metadata.name`) et le nom du projet de sa
/// spec (`spec.project`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxView {
    /// `metadata.name` de la CR `Sandbox`.
    pub name: String,
    /// `spec.project` de la CR `Sandbox`.
    pub project: String,
}

/// Compteurs d'un passage de réconciliation (`./identity.sdd` `Exposes`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PassReport {
    /// Nombre de liens `vanyline_owner_links` créés pendant ce passage.
    pub owners_linked: usize,
    /// Nombre de lignes `vanyline_projects` créées pendant ce passage.
    pub projects_adopted: usize,
    /// Nombre de lignes `vanyline_sandboxes` créées pendant ce passage.
    pub sandboxes_adopted: usize,
    /// Nombre de lignes marquées absentes (`missing_since` posé, étape 4).
    pub marked_missing: usize,
    /// Nombre de lignes restaurées (`missing_since` remis à `NULL`) (étape 4).
    pub restored: usize,
    /// Nombre de lignes supprimées après délai de grâce et `NotFound` confirmé (étape 4).
    pub deleted: usize,
    /// Owners signalés et non adoptés (sans annotation ni lien, sujet inconnu, déjà lié
    /// ailleurs).
    pub unlinked_owners: Vec<String>,
}

/// Port de lecture du cluster pour le réconciliateur — LECTURE SEULE : le
/// réconciliateur lit les CR, il n'en crée, n'en modifie ni n'en supprime aucune
/// (`./identity.sdd` `Must`). Pas de `dyn` : consommé par fonctions génériques.
pub trait IdentityCluster {
    /// Liste les CR `Owner` du namespace d'application.
    ///
    /// # Errors
    /// Toute panne de listage ; le passage entier est abandonné (`VNL-APP-IDN-001`).
    async fn list_owners(&self) -> Result<Vec<OwnerView>, AppError>;

    /// Liste les noms (`metadata.name`) des CR `Project` du namespace `<app-ns>-<owner>`.
    ///
    /// # Errors
    /// Toute panne de listage ; le passage entier est abandonné (`VNL-APP-IDN-001`).
    async fn list_projects(&self, owner: &str) -> Result<Vec<String>, AppError>;

    /// Liste les CR `Sandbox` du namespace `<app-ns>-<owner>`.
    ///
    /// # Errors
    /// Toute panne de listage ; le passage entier est abandonné (`VNL-APP-IDN-001`).
    async fn list_sandboxes(&self, owner: &str) -> Result<Vec<SandboxView>, AppError>;

    /// Indique si la CR `Project` `name` de l'Owner `owner` existe. `false` uniquement sur
    /// `NotFound` ; toute autre panne est une erreur. Déclaré pour l'étape 4 (absence).
    ///
    /// # Errors
    /// Toute panne autre que le `NotFound` de la ressource.
    async fn project_exists(&self, owner: &str, name: &str) -> Result<bool, AppError>;

    /// Indique si la CR `Sandbox` `name` de l'Owner `owner` existe. `false` uniquement sur
    /// `NotFound` ; toute autre panne est une erreur. Déclaré pour l'étape 4 (absence).
    ///
    /// # Errors
    /// Toute panne autre que le `NotFound` de la ressource.
    async fn sandbox_exists(&self, owner: &str, name: &str) -> Result<bool, AppError>;
}

impl IdentityCluster for VnlK8sClient {
    async fn list_owners(&self) -> Result<Vec<OwnerView>, AppError> {
        // La méthode inhérente `list_owners` de `VnlK8sClient` est prioritaire sur la
        // méthode de trait du même nom en syntaxe de méthode : pas de récursion.
        let owners = self.list_owners().await?;
        Ok(owners
            .iter()
            .map(|owner| OwnerView {
                name: owner.metadata.name.clone().unwrap_or_default(),
                user_subject: owner
                    .metadata
                    .annotations
                    .as_ref()
                    .and_then(|annotations| annotations.get(OWNER_USER_ANNOTATION).cloned()),
            })
            .collect())
    }

    async fn list_projects(&self, owner: &str) -> Result<Vec<String>, AppError> {
        let projects = self.list_projects(owner).await?;
        Ok(projects
            .iter()
            .map(|project| project.metadata.name.clone().unwrap_or_default())
            .collect())
    }

    async fn list_sandboxes(&self, owner: &str) -> Result<Vec<SandboxView>, AppError> {
        let sandboxes = self.list_sandboxes(owner).await?;
        Ok(sandboxes
            .iter()
            .map(|sandbox| SandboxView {
                name: sandbox.metadata.name.clone().unwrap_or_default(),
                project: sandbox.spec.project.clone(),
            })
            .collect())
    }

    async fn project_exists(&self, owner: &str, name: &str) -> Result<bool, AppError> {
        match self.get_project(owner, name).await {
            Ok(_) => Ok(true),
            Err(vanyline_lib::VnyError::K8sNotFound(_)) => Ok(false),
            Err(e) => Err(AppError::from(e)),
        }
    }

    async fn sandbox_exists(&self, owner: &str, name: &str) -> Result<bool, AppError> {
        match self.get_sandbox(owner, name).await {
            Ok(_) => Ok(true),
            Err(vanyline_lib::VnyError::K8sNotFound(_)) => Ok(false),
            Err(e) => Err(AppError::from(e)),
        }
    }
}

/// Délai de grâce (en secondes) avant suppression d'une ligne dont la CR est absente :
/// `missing_since` + ce délai ET un GET de la CR rendant `NotFound` sont requis pour
/// supprimer (`./identity.sdd` Handles étape 4 — jamais sur la seule absence d'un listing).
const MISSING_GRACE_SECS: i64 = 180;

/// Délai entre deux passages du réconciliateur en arrière-plan (en secondes)
/// (`./identity.sdd` `@RESYNC_SECS`) : constante — aucune variable de configuration tant
/// qu'aucun besoin réel n'est exprimé.
pub const RESYNC_SECS: u64 = 60;

/// Entrée de l'instantané : un Owner lié et ses CR levées. `subject` est le sujet de
/// l'annotation pour un Owner annoté, `None` pour un Owner lié sans annotation (l'utilisateur
/// vient alors de la ligne `vanyline_owner_links` existante, jamais écrasée).
struct SnapshotEntry {
    name: String,
    subject: Option<String>,
    projects: Vec<String>,
    sandboxes: Vec<SandboxView>,
}

/// Instantané COMPLET (étape 1) : Owners, puis pour chaque Owner lié ses Projects et ses
/// Sandboxes. Sont liés : les Owners annotés (étape 2 ensuite) ET les Owners portant déjà
/// une ligne `vanyline_owner_links` de ce `k8s_owner_name`, annotés ou non (un Owner
/// antérieur à l'annotation reste adopté, sujet `None` — l'utilisateur vient de la ligne).
/// Les Owners sans annotation ET sans lien sont signalés et non listés (borne : un nombre
/// de listages proportionnel aux Owners). Toute erreur de listage abandonne le passage
/// avant la moindre écriture.
async fn snapshot<C: IdentityCluster>(
    db: &DatabaseConnection,
    cluster: &C,
    owners: &[OwnerView],
    report: &mut PassReport,
) -> Result<Vec<SnapshotEntry>, AppError> {
    let mut entries = Vec::new();
    for owner in owners {
        let subject = owner.user_subject.clone();
        if subject.is_none() {
            // Sans annotation : listé seulement si un lien existe déjà en base (un Owner
            // antérieur à l'annotation reste adopté, l'utilisateur vient de la ligne).
            let linked = owner_links::Entity::find()
                .filter(owner_links::Column::K8sOwnerName.eq(&owner.name))
                .one(db)
                .await?;
            if linked.is_none() {
                tracing::warn!(owner = %owner.name, "Owner sans annotation ni lien : non adopté");
                report.unlinked_owners.push(owner.name.clone());
                continue;
            }
        }
        let projects = cluster
            .list_projects(&owner.name)
            .await
            .map_err(|e| listing_error(&e))?;
        let sandboxes = cluster
            .list_sandboxes(&owner.name)
            .await
            .map_err(|e| listing_error(&e))?;
        entries.push(SnapshotEntry {
            name: owner.name.clone(),
            subject,
            projects,
            sandboxes,
        });
    }
    Ok(entries)
}

/// Lien idempotent (étape 2, `FR-11`) : le lien de `name` existe (jamais écrasé) ou est
/// créé pour l'utilisateur de `subject`. Rend l'`id` utilisateur du lien ; `None` quand
/// le cas est signalé (`unlinked_owners`) sans aucune écriture. `subject` vaut `None` pour
/// un Owner lié sans annotation : la ligne existante porte l'utilisateur ; si cette ligne
/// avait disparu entre l'instantané et ici (course), le cas est signalé sans écriture.
///
/// # Errors
/// Panne de base (`VNL-DB-006`) ; un conflit d'unicité (passage concurrent) est absorbé.
async fn ensure_link(
    db: &DatabaseConnection,
    name: &str,
    subject: Option<&str>,
    report: &mut PassReport,
) -> Result<Option<i32>, AppError> {
    let existing = owner_links::Entity::find()
        .filter(owner_links::Column::K8sOwnerName.eq(name))
        .one(db)
        .await?;
    if let Some(link) = existing {
        return Ok(Some(link.user_id));
    }
    let Some(subject) = subject else {
        tracing::warn!(owner = %name, "Owner sans annotation et sans lien : aucun lien créé");
        report.unlinked_owners.push(name.to_owned());
        return Ok(None);
    };
    // Lecture seule du compte : `resolve_user` créerait un compte pour un sujet inconnu —
    // interdit ici (« sujet inconnu : ne rien écrire, signaler »).
    let user = miryad_core::users::user::Entity::find()
        .filter(miryad_core::users::user::Column::Subject.eq(subject))
        .one(db)
        .await?;
    let Some(user) = user else {
        tracing::warn!(owner = %name, "Owner au sujet inconnu : aucun lien créé");
        report.unlinked_owners.push(name.to_owned());
        return Ok(None);
    };
    let taken = owner_links::Entity::find()
        .filter(owner_links::Column::UserId.eq(user.id))
        .one(db)
        .await?;
    if taken.is_some() {
        tracing::warn!(owner = %name, "Utilisateur déjà lié à un autre Owner : aucun lien créé");
        report.unlinked_owners.push(name.to_owned());
        return Ok(None);
    }
    // Un conflit (ligne déjà posée par un passage concurrent) n'est pas une erreur :
    // `ON CONFLICT DO NOTHING` rend 0 ligne, que `sea-orm` rapporte en
    // `DbErr::RecordNotInserted` — absorbé, l'idempotence tient.
    if let Err(e) = owner_links::Entity::insert(owner_links::ActiveModel {
        id: NotSet,
        user_id: Set(user.id),
        k8s_owner_name: Set(Some(name.to_owned())),
    })
    .on_conflict(
        sea_orm::sea_query::OnConflict::column(owner_links::Column::UserId)
            .do_nothing()
            .to_owned(),
    )
    .exec(db)
    .await
        && !matches!(e, sea_orm::DbErr::RecordNotInserted)
    {
        return Err(AppError::from(e));
    }
    report.owners_linked = report.owners_linked.saturating_add(1);
    Ok(Some(user.id))
}

/// Adoption des Projects (étape 3, `FR-2`) : une CR sans ligne reçoit sa ligne
/// (`(owner_id, name)`), une ligne existante n'est jamais réécrite. Rend l'`id` de chaque
/// projet, par nom.
///
/// # Errors
/// Panne de base (`VNL-DB-006`, `VNL-APP-IDN-002` si la relecture d'une ligne vient d'être
/// posée ne la retrouve pas) ; les conflits d'unicité sont absorbés.
async fn adopt_projects(
    db: &DatabaseConnection,
    owner_id: i32,
    project_names: Vec<String>,
    report: &mut PassReport,
) -> Result<std::collections::HashMap<String, i32>, AppError> {
    let mut project_ids = std::collections::HashMap::new();
    for project_name in project_names {
        if let Some(row) = projects::Entity::find()
            .filter(projects::Column::OwnerId.eq(owner_id))
            .filter(projects::Column::Name.eq(&project_name))
            .one(db)
            .await?
        {
            project_ids.insert(project_name, row.id);
            continue;
        }
        // Conflit absorbé : voir `ensure_link`.
        if let Err(e) = projects::Entity::insert(projects::ActiveModel {
            id: NotSet,
            owner_id: Set(owner_id),
            name: Set(project_name.clone()),
            missing_since: NotSet,
            created_at: NotSet,
        })
        .on_conflict(
            sea_orm::sea_query::OnConflict::columns([
                projects::Column::OwnerId,
                projects::Column::Name,
            ])
            .do_nothing()
            .to_owned(),
        )
        .exec(db)
        .await
            && !matches!(e, sea_orm::DbErr::RecordNotInserted)
        {
            return Err(AppError::from(e));
        }
        // Relecture : sous concurrence, l'`ON CONFLICT DO NOTHING` peut avoir laissé
        // l'autre réplique poser la ligne — `last_insert_id` n'est pas fiable là.
        let row = projects::Entity::find()
            .filter(projects::Column::OwnerId.eq(owner_id))
            .filter(projects::Column::Name.eq(&project_name))
            .one(db)
            .await?
            .ok_or_else(|| {
                AppError::InternalError(
                    "VNL-APP-IDN-002: ligne projet introuvable après insertion".to_owned(),
                )
            })?;
        project_ids.insert(project_name, row.id);
        report.projects_adopted = report.projects_adopted.saturating_add(1);
    }
    Ok(project_ids)
}

/// Adoption des Sandboxes (étape 3, `FR-2`/`FR-8`) : `project_id` de la ligne du projet
/// `spec.project` du même Owner (adopté dans le même passage si besoin), nom affiché =
/// `cr_name` privé du préfixe `<projet>-` si le reste est non vide, sinon `cr_name` tel
/// quel. Une sandbox dont le projet est inconnu est signalée et non adoptée.
///
/// # Errors
/// Panne de base (`VNL-DB-006`) ; les conflits d'unicité sont absorbés.
async fn adopt_sandboxes(
    db: &DatabaseConnection,
    owner_name: &str,
    owner_id: i32,
    project_ids: &std::collections::HashMap<String, i32>,
    sandbox_views: Vec<SandboxView>,
    report: &mut PassReport,
) -> Result<(), AppError> {
    for sandbox in sandbox_views {
        let Some(project_id) = project_ids.get(&sandbox.project).copied() else {
            tracing::warn!(
                owner = %owner_name,
                sandbox = %sandbox.name,
                "Sandbox sans projet connu : non adoptée"
            );
            continue;
        };
        let existing = sandboxes::Entity::find()
            .filter(sandboxes::Column::OwnerId.eq(owner_id))
            .filter(sandboxes::Column::CrName.eq(&sandbox.name))
            .one(db)
            .await?;
        if existing.is_some() {
            continue;
        }
        let displayed = vanyline_crds::display_name(&sandbox.project, &sandbox.name);
        // Conflit absorbé : voir `ensure_link`.
        if let Err(e) = sandboxes::Entity::insert(sandboxes::ActiveModel {
            id: NotSet,
            owner_id: Set(owner_id),
            project_id: Set(project_id),
            name: Set(displayed),
            cr_name: Set(sandbox.name.clone()),
            missing_since: NotSet,
            created_at: NotSet,
        })
        .on_conflict(
            sea_orm::sea_query::OnConflict::columns([
                sandboxes::Column::OwnerId,
                sandboxes::Column::CrName,
            ])
            .do_nothing()
            .to_owned(),
        )
        .exec(db)
        .await
            && !matches!(e, sea_orm::DbErr::RecordNotInserted)
        {
            return Err(AppError::from(e));
        }
        report.sandboxes_adopted = report.sandboxes_adopted.saturating_add(1);
    }
    Ok(())
}

/// Un passage complet de réconciliation (`./identity.sdd` `Handles`, étapes 1 à 4) :
/// instantané COMPLET du cluster d'abord (Owners, puis projets et sandboxes de chaque
/// Owner lié), puis écritures idempotentes (`ON CONFLICT DO NOTHING` sur les unicités,
/// `owner_links` unique sur `user_id`) — jamais d'écrasement d'un lien existant, puis
/// traitement des absences (`missing_since`, grâce [`MISSING_GRACE_SECS`], GET `NotFound`).
/// `now` horodate les marques d'absence et borne le délai de grâce.
///
/// # Errors
/// `AppError::InternalError` citant `VNL-APP-IDN-001` sur toute erreur de listage, avant
/// la moindre écriture, et sur tout GET de confirmation en échec (étape 4) ; panne de base
/// propagée (`VNL-DB-006`). Les cas signalés (Owner sans annotation ni lien, sujet
/// inconnu, utilisateur déjà lié, sandbox sans projet) sont des `tracing::warn` nommant
/// la CR, jamais des erreurs.
pub async fn reconcile_once<C: IdentityCluster>(
    db: &DatabaseConnection,
    cluster: &C,
    now: DateTime<Utc>,
) -> Result<PassReport, AppError> {
    let mut report = PassReport::default();
    // (1) Instantané COMPLET — toute erreur de listage abandonne le passage avant la
    // moindre écriture.
    let owners = cluster.list_owners().await.map_err(|e| listing_error(&e))?;
    let entries = snapshot(db, cluster, &owners, &mut report).await?;
    // (2)-(3) Écritures idempotentes, Owner par Owner.
    for entry in &entries {
        let Some(owner_id) =
            ensure_link(db, &entry.name, entry.subject.as_deref(), &mut report).await?
        else {
            // Cas signalé : aucune CR de cet Owner n'est adoptée.
            continue;
        };
        let project_ids = adopt_projects(db, owner_id, entry.projects.clone(), &mut report).await?;
        adopt_sandboxes(
            db,
            &entry.name,
            owner_id,
            &project_ids,
            entry.sandboxes.clone(),
            &mut report,
        )
        .await?;
    }
    // (4) Absence, délai de grâce, suppression — après les écritures d'adoption, sur
    // l'instantané COMPLET déjà levé.
    reconcile_absences(db, cluster, &entries, now, &mut report).await?;
    Ok(report)
}

/// Un passage de la boucle de fond (`./identity.sdd` `@spawn_identity_reconciler`) :
/// journalise toute erreur (`warn`, avec son identifiant porté par l'`AppError`) et ne la
/// propage jamais — la boucle réessaie au tour suivant ; ne journalise le rapport en
/// `info` que si le passage a changé quelque chose (au moins un compteur non nul ; les
/// cas signalés sont déjà journalisés `warn` là où ils sont constatés).
async fn run_pass<C: IdentityCluster>(db: &DatabaseConnection, cluster: &C, now: DateTime<Utc>) {
    match reconcile_once(db, cluster, now).await {
        Ok(report) => {
            let changed = report.owners_linked != 0
                || report.projects_adopted != 0
                || report.sandboxes_adopted != 0
                || report.marked_missing != 0
                || report.restored != 0
                || report.deleted != 0;
            if changed {
                tracing::info!(
                    ?report,
                    "réconciliation d'identité : passage avec changement"
                );
            }
        }
        Err(e) => {
            tracing::warn!(error = %e, "réconciliation d'identité : passage en échec");
        }
    }
}

/// Lance le réconciliateur d'identité en tâche de fond (`./identity.sdd`
/// `@spawn_identity_reconciler`) : passage immédiat puis toutes les [`RESYNC_SECS`]
/// secondes ; la tâche vit avec le processus (s'arrête avec l'app). Le client Kubernetes
/// est construit par [`crate::k8s::client`] À CHAQUE passage (lazy, `./k8s.sdd`) : un
/// cluster injoignable au démarrage n'empêche pas l'app de servir. Les erreurs (client ou
/// passage) sont journalisées (`warn`, avec leur identifiant) et réessayées au tour
/// suivant ; le passage lui-même ne fait jamais échouer la boucle ([`run_pass`]).
pub fn spawn_identity_reconciler(state: &AppState) -> tokio::task::JoinHandle<()> {
    let state = state.clone();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(RESYNC_SECS));
        // Le premier tick d'un `tokio::time::interval` est immédiat (comportement par
        // défaut, sans `set_missed_tick_behavior`) : le premier passage démarre sans
        // attendre, puis un passage toutes les `RESYNC_SECS`.
        loop {
            ticker.tick().await;
            let db = state.auth.db.clone();
            match crate::k8s::client(&state).await {
                Ok(client) => run_pass(&db, &client, chrono::Utc::now()).await,
                Err(e) => {
                    tracing::warn!(error = %e, "réconciliation d'identité : client Kubernetes indisponible");
                }
            }
        }
    })
}

/// Toute erreur de listage du cluster abandonne le passage au marqueur `VNL-APP-IDN-001`
/// (`./identity.sdd` `Raises`).
fn listing_error(e: &AppError) -> AppError {
    AppError::InternalError(format!(
        "VNL-APP-IDN-001: listage du cluster en échec : {e}"
    ))
}

/// Toute erreur de GET de confirmation (étape 4) abandonne le passage au marqueur
/// `VNL-APP-IDN-001` (`./identity.sdd` `Raises` : listage OU GET du cluster en échec), sans
/// autre écriture après ce point.
fn get_error(e: &AppError) -> AppError {
    AppError::InternalError(format!(
        "VNL-APP-IDN-001: GET de confirmation en échec : {e}"
    ))
}

/// Absence, délai de grâce et suppression (étape 4, `FR-3`/`FR-4`) : pour les lignes des
/// Owners liés dont tous les listages ont réussi (l'instantané COMPLET), une CR absente
/// marque `missing_since` à sa première constatation, une CR de retour le remet à `NULL`,
/// et une ligne dont le délai [`MISSING_GRACE_SECS`] est dépassé n'est supprimée que sur un
/// GET `NotFound` confirmé. La suppression d'une ligne projet cascade sur ses sandboxes
/// (FK `ON DELETE CASCADE`). Un GET en échec abandonne le passage ; les écritures déjà
/// faites avant l'erreur restent.
///
/// # Errors
/// Panne de base (`VNL-DB-006`) ; GET de confirmation en échec (`VNL-APP-IDN-001`, passage
/// abandonné).
async fn reconcile_absences<C: IdentityCluster>(
    db: &DatabaseConnection,
    cluster: &C,
    entries: &[SnapshotEntry],
    now: DateTime<Utc>,
    report: &mut PassReport,
) -> Result<(), AppError> {
    let grace = chrono::Duration::seconds(MISSING_GRACE_SECS);
    for entry in entries {
        // Candidates : uniquement les lignes des Owners liés dont tous les listages ont
        // réussi — un Owner sans lien (ou absent de l'instantané) n'est pas traité.
        let Some(link) = owner_links::Entity::find()
            .filter(owner_links::Column::K8sOwnerName.eq(&entry.name))
            .one(db)
            .await?
        else {
            continue;
        };
        reconcile_project_absences(db, cluster, entry, link.user_id, now, grace, report).await?;
        // Les sandboxes : même cycle sur `cr_name`. Les lignes cascade-déjà supprimées avec
        // leur projet (suppression ci-dessus) ne sont plus dans la table.
        reconcile_sandbox_absences(db, cluster, entry, link.user_id, now, grace, report).await?;
    }
    Ok(())
}

/// Absence, grâce et suppression des lignes `vanyline_projects` d'un Owner lié : voir
/// [`reconcile_absences`]. Le projet est traité avant les sandboxes — sa suppression
/// cascade emporte leurs lignes.
///
/// # Errors
/// Panne de base (`VNL-DB-006`) ; GET de confirmation en échec (`VNL-APP-IDN-001`).
async fn reconcile_project_absences<C: IdentityCluster>(
    db: &DatabaseConnection,
    cluster: &C,
    entry: &SnapshotEntry,
    owner_id: i32,
    now: DateTime<Utc>,
    grace: chrono::Duration,
    report: &mut PassReport,
) -> Result<(), AppError> {
    let rows = projects::Entity::find()
        .filter(projects::Column::OwnerId.eq(owner_id))
        .all(db)
        .await?;
    for row in rows {
        if entry.projects.iter().any(|name| name == &row.name) {
            // CR de retour dans l'instantané : `missing_since` repasse à NULL.
            if row.missing_since.is_some() {
                projects::Entity::update(projects::ActiveModel {
                    id: Set(row.id),
                    missing_since: Set(None),
                    ..Default::default()
                })
                .exec(db)
                .await?;
                report.restored = report.restored.saturating_add(1);
            }
            continue;
        }
        let Some(missing_since) = row.missing_since else {
            // Première constatation : on marque, on ne supprime jamais sur l'absence
            // seule d'un listing.
            projects::Entity::update(projects::ActiveModel {
                id: Set(row.id),
                missing_since: Set(Some(now)),
                ..Default::default()
            })
            .exec(db)
            .await?;
            report.marked_missing = report.marked_missing.saturating_add(1);
            continue;
        };
        // Grâce dépassée uniquement si l'échéance est calculable et atteinte.
        let elapsed = missing_since
            .checked_add_signed(grace)
            .is_none_or(|deadline| deadline <= now);
        if !elapsed {
            continue;
        }
        match cluster.project_exists(&entry.name, &row.name).await {
            Ok(false) => {
                projects::Entity::delete_by_id(row.id).exec(db).await?;
                report.deleted = report.deleted.saturating_add(1);
            }
            Ok(true) => {
                // CR réapparue entre le listage et le GET.
                projects::Entity::update(projects::ActiveModel {
                    id: Set(row.id),
                    missing_since: Set(None),
                    ..Default::default()
                })
                .exec(db)
                .await?;
                report.restored = report.restored.saturating_add(1);
            }
            Err(e) => return Err(get_error(&e)),
        }
    }
    Ok(())
}

/// Absence, grâce et suppression des lignes `vanyline_sandboxes` d'un Owner lié : voir
/// [`reconcile_absences`], sur `cr_name` et [`IdentityCluster::sandbox_exists`].
///
/// # Errors
/// Panne de base (`VNL-DB-006`) ; GET de confirmation en échec (`VNL-APP-IDN-001`).
async fn reconcile_sandbox_absences<C: IdentityCluster>(
    db: &DatabaseConnection,
    cluster: &C,
    entry: &SnapshotEntry,
    owner_id: i32,
    now: DateTime<Utc>,
    grace: chrono::Duration,
    report: &mut PassReport,
) -> Result<(), AppError> {
    let rows = sandboxes::Entity::find()
        .filter(sandboxes::Column::OwnerId.eq(owner_id))
        .all(db)
        .await?;
    for row in rows {
        if entry.sandboxes.iter().any(|view| view.name == row.cr_name) {
            if row.missing_since.is_some() {
                sandboxes::Entity::update(sandboxes::ActiveModel {
                    id: Set(row.id),
                    missing_since: Set(None),
                    ..Default::default()
                })
                .exec(db)
                .await?;
                report.restored = report.restored.saturating_add(1);
            }
            continue;
        }
        let Some(missing_since) = row.missing_since else {
            sandboxes::Entity::update(sandboxes::ActiveModel {
                id: Set(row.id),
                missing_since: Set(Some(now)),
                ..Default::default()
            })
            .exec(db)
            .await?;
            report.marked_missing = report.marked_missing.saturating_add(1);
            continue;
        };
        let elapsed = missing_since
            .checked_add_signed(grace)
            .is_none_or(|deadline| deadline <= now);
        if !elapsed {
            continue;
        }
        match cluster.sandbox_exists(&entry.name, &row.cr_name).await {
            Ok(false) => {
                sandboxes::Entity::delete_by_id(row.id).exec(db).await?;
                report.deleted = report.deleted.saturating_add(1);
            }
            Ok(true) => {
                sandboxes::Entity::update(sandboxes::ActiveModel {
                    id: Set(row.id),
                    missing_since: Set(None),
                    ..Default::default()
                })
                .exec(db)
                .await?;
                report.restored = report.restored.saturating_add(1);
            }
            Err(e) => return Err(get_error(&e)),
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {

    use super::*;
    use crate::db::entities::{owner_links, projects, sandboxes};
    use crate::db::test_support::real_db;
    use sea_orm::{ActiveValue::NotSet, PaginatorTrait};
    use std::sync::{Arc, Mutex, atomic::AtomicUsize, atomic::Ordering};

    /// Méthodes de LECTURE du trait `IdentityCluster` : seules autorisées à être appelées
    /// par le réconciliateur (Scenario `le réconciliateur n'écrit jamais dans le cluster`).
    const READ_METHODS: &[&str] = &[
        "IdentityCluster::list_owners",
        "IdentityCluster::list_projects",
        "IdentityCluster::list_sandboxes",
        "IdentityCluster::project_exists",
        "IdentityCluster::sandbox_exists",
    ];

    /// Journal d'appels du faux cluster : nom de chaque méthode du trait appelée et
    /// compteur d'appels d'écriture. `IdentityCluster` n'expose AUCUNE opération
    /// d'écriture (lecture seule, `./identity.sdd` `Must`) : `writes` ne peut donc jamais
    /// être incrémenté — le test `reconciliateur_n_ecrit_jamais_dans_le_cluster` vérifie
    /// qu'il reste à 0 et que le journal ne contient que des [`READ_METHODS`].
    #[derive(Default)]
    struct CallLog {
        calls: Mutex<Vec<&'static str>>,
        writes: AtomicUsize,
    }

    /// Faux cluster en mémoire : listages programmés, aucune écriture possible (le trait est
    /// en lecture seule). `fail_project_listing` simule une panne de listage des projets ;
    /// `fail_project_get` / `fail_sandbox_get` simulent une panne du GET de confirmation de
    /// l'étape 4 (autre chose qu'un `NotFound`). `log` (optionnel) enregistre le nom de
    /// chaque méthode appelée ([`CallLog`]).
    #[derive(Default)]
    struct FakeCluster {
        owners: Vec<OwnerView>,
        projects: Vec<(String, Vec<String>)>,
        sandboxes: Vec<(String, Vec<SandboxView>)>,
        fail_project_listing: bool,
        fail_project_get: bool,
        fail_sandbox_get: bool,
        log: Option<Arc<CallLog>>,
    }

    impl FakeCluster {
        /// Enregistre l'appel d'une méthode dans [`CallLog`] si un journal est actif.
        fn record(&self, method: &'static str) {
            if let Some(log) = &self.log {
                log.calls.lock().expect("call log lock").push(method);
            }
        }
    }

    // Le trait `IdentityCluster` (`app/src/identity.sdd`) impose `async` à chaque méthode :
    // le mot-clé ne peut pas être retiré de l'impl, même sans `.await` dans le corps.
    #[allow(clippy::unused_async_trait_impl)]
    impl IdentityCluster for FakeCluster {
        async fn list_owners(&self) -> Result<Vec<OwnerView>, AppError> {
            self.record("IdentityCluster::list_owners");
            Ok(self.owners.clone())
        }

        async fn list_projects(&self, owner: &str) -> Result<Vec<String>, AppError> {
            self.record("IdentityCluster::list_projects");
            if self.fail_project_listing {
                return Err(AppError::InternalError(
                    "simulation: listage projet en échec".into(),
                ));
            }
            Ok(self
                .projects
                .iter()
                .find(|(o, _)| o == owner)
                .map_or_default(|(_, names)| names.clone()))
        }

        async fn list_sandboxes(&self, owner: &str) -> Result<Vec<SandboxView>, AppError> {
            self.record("IdentityCluster::list_sandboxes");
            Ok(self
                .sandboxes
                .iter()
                .find(|(o, _)| o == owner)
                .map_or_default(|(_, views)| views.clone()))
        }

        async fn project_exists(&self, owner: &str, name: &str) -> Result<bool, AppError> {
            self.record("IdentityCluster::project_exists");
            if self.fail_project_get {
                return Err(AppError::InternalError(
                    "simulation: GET projet en échec".into(),
                ));
            }
            Ok(self.list_projects(owner).await?.iter().any(|p| p == name))
        }

        async fn sandbox_exists(&self, owner: &str, name: &str) -> Result<bool, AppError> {
            self.record("IdentityCluster::sandbox_exists");
            if self.fail_sandbox_get {
                return Err(AppError::InternalError(
                    "simulation: GET sandbox en échec".into(),
                ));
            }
            Ok(self
                .list_sandboxes(owner)
                .await?
                .iter()
                .any(|s| s.name == name))
        }
    }

    /// Crée (ou retrouve) l'utilisateur de `subject` et rend son id.
    async fn user_id(db: &DatabaseConnection, subject: &str) -> i32 {
        miryad_core::users::resolve_user(db, subject, None)
            .await
            .expect("user resolves")
            .id
    }

    /// Scenario: `base vide, cluster rempli`.
    #[tokio::test]
    async fn base_vide_cluster_rempli() {
        let db = real_db().await;
        let seb = user_id(&db, "sub-1").await;
        let cluster = FakeCluster {
            owners: vec![OwnerView {
                name: "seb".into(),
                user_subject: Some("sub-1".into()),
            }],
            projects: vec![(
                "seb".to_string(),
                vec!["vanyline".to_string(), "vynil".to_string()],
            )],
            sandboxes: vec![(
                "seb".to_string(),
                vec![SandboxView {
                    name: "vanyline-dev".into(),
                    project: "vanyline".into(),
                }],
            )],
            ..Default::default()
        };

        let report = reconcile_once(&db, &cluster, chrono::Utc::now())
            .await
            .expect("pass succeeds");
        assert_eq!(report.owners_linked, 1, "one link created");
        assert_eq!(report.projects_adopted, 2, "two projects adopted");
        assert_eq!(report.sandboxes_adopted, 1, "one sandbox adopted");
        assert_eq!(report.marked_missing, 0);
        assert_eq!(report.restored, 0);
        assert_eq!(report.deleted, 0);
        assert!(report.unlinked_owners.is_empty(), "no owner reported");

        let links = owner_links::Entity::find().all(&db).await.expect("query");
        assert_eq!(links.len(), 1, "exactly one link");
        assert_eq!(links[0].user_id, seb);
        assert_eq!(links[0].k8s_owner_name.as_deref(), Some("seb"));

        let mut rows = projects::Entity::find().all(&db).await.expect("query");
        rows.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(rows.len(), 2, "exactly two projects");
        assert_eq!(rows[0].name, "vanyline");
        assert_eq!(rows[0].owner_id, seb);
        assert_eq!(rows[1].name, "vynil");
        assert_eq!(rows[1].owner_id, seb);
        let vanyline_id = rows[0].id;

        let sbs = sandboxes::Entity::find().all(&db).await.expect("query");
        assert_eq!(sbs.len(), 1, "exactly one sandbox");
        assert_eq!(sbs[0].name, "dev", "display name strips the project prefix");
        assert_eq!(sbs[0].cr_name, "vanyline-dev");
        assert_eq!(sbs[0].owner_id, seb);
        assert_eq!(sbs[0].project_id, vanyline_id);

        // Un second passage ne change rien : aucun compteur, aucune ligne ajoutée.
        let again = reconcile_once(&db, &cluster, chrono::Utc::now())
            .await
            .expect("second pass succeeds");
        assert_eq!(again, PassReport::default(), "second pass changes nothing");
        assert_eq!(
            owner_links::Entity::find().count(&db).await.expect("count"),
            1
        );
        assert_eq!(projects::Entity::find().count(&db).await.expect("count"), 2);
        assert_eq!(
            sandboxes::Entity::find().count(&db).await.expect("count"),
            1
        );
    }

    /// Scenario: `Owner sans annotation`.
    #[tokio::test]
    async fn owner_sans_annotation() {
        let db = real_db().await;
        let cluster = FakeCluster {
            owners: vec![OwnerView {
                name: "seb".into(),
                user_subject: None,
            }],
            projects: vec![("seb".to_string(), vec!["p1".to_string()])],
            ..Default::default()
        };

        let report = reconcile_once(&db, &cluster, chrono::Utc::now())
            .await
            .expect("pass succeeds");
        assert!(report.unlinked_owners.iter().any(|n| n == "seb"));
        assert_eq!(report.owners_linked, 0);
        assert_eq!(report.projects_adopted, 0);
        assert_eq!(report.sandboxes_adopted, 0);
        assert_eq!(
            owner_links::Entity::find().count(&db).await.expect("count"),
            0
        );
        assert_eq!(projects::Entity::find().count(&db).await.expect("count"), 0);
        assert_eq!(
            sandboxes::Entity::find().count(&db).await.expect("count"),
            0
        );
    }

    /// Scenario: `Owner lié sans annotation` — un Owner déjà lié en base reste adopté sans
    /// annotation : l'utilisateur du lien vient de la ligne existante (jamais écrasée), ses
    /// CR sont adoptées, il n'est pas signalé.
    #[tokio::test]
    async fn owner_lie_sans_annotation() {
        let db = real_db().await;
        let seb = user_id(&db, "sub-1").await;
        // Lien en base pour `seb`, mais l'Owner du cluster ne porte pas l'annotation.
        owner_links::Entity::insert(owner_links::ActiveModel {
            id: NotSet,
            user_id: Set(seb),
            k8s_owner_name: Set(Some("seb".to_string())),
        })
        .exec(&db)
        .await
        .expect("link inserts");
        let cluster = FakeCluster {
            owners: vec![OwnerView {
                name: "seb".into(),
                user_subject: None,
            }],
            projects: vec![("seb".to_string(), vec!["p1".to_string()])],
            ..Default::default()
        };

        let report = reconcile_once(&db, &cluster, chrono::Utc::now())
            .await
            .expect("pass succeeds");
        assert!(
            !report.unlinked_owners.iter().any(|n| n == "seb"),
            "a linked owner without annotation is not reported"
        );
        assert_eq!(
            report.owners_linked, 0,
            "the existing link is not rewritten"
        );
        assert_eq!(report.projects_adopted, 1, "the project is adopted");
        let rows = projects::Entity::find().all(&db).await.expect("query");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "p1");
        assert_eq!(rows[0].owner_id, seb, "owner comes from the existing link");
        assert_eq!(
            owner_links::Entity::find().count(&db).await.expect("count"),
            1,
            "no new link written"
        );
    }

    /// Scenario: `sujet inconnu ou utilisateur déjà lié`.
    #[tokio::test]
    async fn sujet_inconnu_ou_utilisateur_deja_lie() {
        let db = real_db().await;
        let other_user = user_id(&db, "sub-2").await;
        // `sub-2` est déjà lié à l'Owner `other`.
        owner_links::Entity::insert(owner_links::ActiveModel {
            id: NotSet,
            user_id: Set(other_user),
            k8s_owner_name: Set(Some("other".to_string())),
        })
        .exec(&db)
        .await
        .expect("link inserts");

        let cluster = FakeCluster {
            owners: vec![
                OwnerView {
                    name: "a1".into(),
                    user_subject: Some("sub-ghost".into()),
                },
                OwnerView {
                    name: "b1".into(),
                    user_subject: Some("sub-2".into()),
                },
            ],
            ..Default::default()
        };

        let report = reconcile_once(&db, &cluster, chrono::Utc::now())
            .await
            .expect("pass succeeds");
        assert!(
            report.unlinked_owners.iter().any(|n| n == "a1"),
            "unknown subject reported"
        );
        assert!(
            report.unlinked_owners.iter().any(|n| n == "b1"),
            "already linked reported"
        );
        assert_eq!(report.owners_linked, 0, "no link written");
        let links = owner_links::Entity::find().all(&db).await.expect("query");
        assert_eq!(links.len(), 1, "only the pre-existing link remains");
        assert_eq!(links[0].k8s_owner_name.as_deref(), Some("other"));
    }

    /// Scenario: `sandbox sans projet`.
    #[tokio::test]
    async fn sandbox_sans_projet() {
        let db = real_db().await;
        user_id(&db, "sub-1").await;
        let cluster = FakeCluster {
            owners: vec![OwnerView {
                name: "seb".into(),
                user_subject: Some("sub-1".into()),
            }],
            projects: vec![("seb".to_string(), vec!["p1".to_string()])],
            sandboxes: vec![(
                "seb".to_string(),
                vec![SandboxView {
                    name: "p2-x".into(),
                    project: "p2".into(),
                }],
            )],
            ..Default::default()
        };

        let report = reconcile_once(&db, &cluster, chrono::Utc::now())
            .await
            .expect("pass succeeds");
        assert_eq!(report.projects_adopted, 1, "the known project is adopted");
        assert_eq!(report.sandboxes_adopted, 0, "orphan sandbox is not adopted");
        assert_eq!(projects::Entity::find().count(&db).await.expect("count"), 1);
        assert_eq!(
            sandboxes::Entity::find().count(&db).await.expect("count"),
            0
        );
    }

    /// Scenario: `listage en erreur` — une panne de listage abandonne le passage avant toute
    /// écriture : aucune ligne ajoutée, aucune marquée (`missing_since`), aucune supprimée,
    /// étape 4 comprise.
    #[tokio::test]
    async fn listage_en_erreur() {
        let db = real_db().await;
        let (_uid, pid) = seed_link_and_project(&db, "seb", "sub-1", "p1", None).await;
        let cluster = FakeCluster {
            owners: vec![OwnerView {
                name: "seb".into(),
                user_subject: Some("sub-1".into()),
            }],
            projects: vec![("seb".to_string(), vec!["p1".to_string()])],
            fail_project_listing: true,
            ..Default::default()
        };

        let err = reconcile_once(&db, &cluster, chrono::Utc::now())
            .await
            .expect_err("listing failure aborts the pass");
        assert!(
            err.to_string().contains("VNL-APP-IDN-001"),
            "the error must cite VNL-APP-IDN-001, got: {err}"
        );
        assert_eq!(
            owner_links::Entity::find().count(&db).await.expect("count"),
            1,
            "no new link written (the seeded one remains)"
        );
        let row = projects::Entity::find_by_id(pid)
            .one(&db)
            .await
            .expect("query succeeds")
            .expect("row remains");
        assert_eq!(row.missing_since, None, "the row is not marked");
        assert_eq!(
            sandboxes::Entity::find().count(&db).await.expect("count"),
            0,
            "no sandbox written"
        );
    }

    /// Scenario: `deux passages concurrents`.
    #[tokio::test]
    async fn deux_passages_concurrents() {
        let db = real_db().await;
        user_id(&db, "sub-1").await;
        let cluster = FakeCluster {
            owners: vec![OwnerView {
                name: "seb".into(),
                user_subject: Some("sub-1".into()),
            }],
            projects: vec![("seb".to_string(), vec!["p1".to_string()])],
            sandboxes: vec![(
                "seb".to_string(),
                vec![SandboxView {
                    name: "p1-dev".into(),
                    project: "p1".into(),
                }],
            )],
            ..Default::default()
        };

        let (first, second) = tokio::join!(
            reconcile_once(&db, &cluster, chrono::Utc::now()),
            reconcile_once(&db, &cluster, chrono::Utc::now()),
        );
        first.expect("first concurrent pass");
        second.expect("second concurrent pass");

        assert_eq!(
            owner_links::Entity::find().count(&db).await.expect("count"),
            1,
            "one link, no duplicate"
        );
        assert_eq!(
            projects::Entity::find().count(&db).await.expect("count"),
            1,
            "one project, no duplicate"
        );
        assert_eq!(
            sandboxes::Entity::find().count(&db).await.expect("count"),
            1,
            "one sandbox, no duplicate"
        );
    }

    /// Sème un lien d'`owner` (utilisateur de `subject`) et une ligne projet `(owner, name)`
    /// avec un `missing_since` initial optionnel. Rend `(user_id, project_id)`.
    async fn seed_link_and_project(
        db: &DatabaseConnection,
        owner: &str,
        subject: &str,
        name: &str,
        missing_since: Option<chrono::DateTime<Utc>>,
    ) -> (i32, i32) {
        let uid = user_id(db, subject).await;
        owner_links::Entity::insert(owner_links::ActiveModel {
            id: NotSet,
            user_id: Set(uid),
            k8s_owner_name: Set(Some(owner.to_owned())),
        })
        .exec(db)
        .await
        .expect("link inserts");
        let pid = projects::Entity::insert(projects::ActiveModel {
            id: NotSet,
            owner_id: Set(uid),
            name: Set(name.to_owned()),
            missing_since: Set(missing_since),
            created_at: NotSet,
        })
        .exec(db)
        .await
        .expect("project inserts")
        .last_insert_id;
        (uid, pid)
    }

    /// Sème une ligne sandbox enfant `(owner, project_id, name, cr_name)`. Rend son id.
    async fn seed_sandbox(
        db: &DatabaseConnection,
        owner: i32,
        project_id: i32,
        name: &str,
        cr_name: &str,
    ) -> i32 {
        sandboxes::Entity::insert(sandboxes::ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            project_id: Set(project_id),
            name: Set(name.to_owned()),
            cr_name: Set(cr_name.to_owned()),
            missing_since: NotSet,
            created_at: NotSet,
        })
        .exec(db)
        .await
        .expect("sandbox inserts")
        .last_insert_id
    }

    /// Scenario: `absence puis délai de grâce`.
    #[tokio::test]
    async fn absence_puis_delai_de_grace() {
        let db = real_db().await;
        let t0 = chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("valid instant");
        let (uid, pid) = seed_link_and_project(&db, "seb", "sub-1", "p1", None).await;
        let sid = seed_sandbox(&db, uid, pid, "dev", "p1-dev").await;
        // Owner lié, aucune CR : la ligne projet (et sa sandbox enfant) est absente.
        let cluster = FakeCluster {
            owners: vec![OwnerView {
                name: "seb".into(),
                user_subject: Some("sub-1".into()),
            }],
            ..Default::default()
        };

        // Passage à t : première constatation d'absence — `missing_since` posé à t, pour la
        // ligne projet ET la ligne sandbox enfant (toutes deux hors de l'instantané).
        let first = reconcile_once(&db, &cluster, t0)
            .await
            .expect("pass succeeds");
        assert_eq!(
            first.marked_missing, 2,
            "project and child marked missing at t"
        );
        let row = projects::Entity::find_by_id(pid)
            .one(&db)
            .await
            .expect("query succeeds")
            .expect("row exists");
        assert_eq!(row.missing_since, Some(t0), "missing_since is t");

        // Passage à t + 100 s : délai de grâce non dépassé — la ligne existe encore, rien
        // n'est écrit.
        let mid = reconcile_once(
            &db,
            &cluster,
            chrono::DateTime::from_timestamp(1_700_000_100, 0).expect("valid instant"),
        )
        .await
        .expect("pass succeeds");
        assert_eq!(mid, PassReport::default(), "within grace: nothing written");
        let row = projects::Entity::find_by_id(pid)
            .one(&db)
            .await
            .expect("query succeeds")
            .expect("row exists");
        assert_eq!(row.missing_since, Some(t0), "still marked, still present");
        assert!(
            sandboxes::Entity::find_by_id(sid)
                .one(&db)
                .await
                .expect("query succeeds")
                .is_some(),
            "the child row still exists"
        );

        // Passage à t + 200 s : grâce dépassée et GET `NotFound` confirmé — suppression de
        // la ligne, les FK en cascade emportent l'enfant.
        let late = reconcile_once(
            &db,
            &cluster,
            chrono::DateTime::from_timestamp(1_700_000_200, 0).expect("valid instant"),
        )
        .await
        .expect("pass succeeds");
        assert_eq!(late.deleted, 1, "row deleted after grace and NotFound");
        assert_eq!(
            projects::Entity::find().count(&db).await.expect("count"),
            0,
            "project row gone"
        );
        assert_eq!(
            sandboxes::Entity::find().count(&db).await.expect("count"),
            0,
            "children cascade-deleted"
        );
    }

    /// Scenario: `la CR réapparaît`.
    #[tokio::test]
    async fn la_cr_reapparait() {
        let db = real_db().await;
        let marked = chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("valid instant");
        let (uid, pid) = seed_link_and_project(&db, "seb", "sub-1", "p1", Some(marked)).await;
        let sid = seed_sandbox(&db, uid, pid, "dev", "p1-dev").await;
        // La CR projet et sa sandbox sont de retour dans l'instantané.
        let cluster = FakeCluster {
            owners: vec![OwnerView {
                name: "seb".into(),
                user_subject: Some("sub-1".into()),
            }],
            projects: vec![("seb".to_string(), vec!["p1".to_string()])],
            sandboxes: vec![(
                "seb".to_string(),
                vec![SandboxView {
                    name: "p1-dev".into(),
                    project: "p1".into(),
                }],
            )],
            ..Default::default()
        };

        let report = reconcile_once(
            &db,
            &cluster,
            chrono::DateTime::from_timestamp(1_700_000_100, 0).expect("valid instant"),
        )
        .await
        .expect("pass succeeds");
        assert_eq!(report.restored, 1, "missing_since reset to NULL");
        assert_eq!(report.marked_missing, 0);
        assert_eq!(report.deleted, 0);

        let row = projects::Entity::find_by_id(pid)
            .one(&db)
            .await
            .expect("query succeeds")
            .expect("row exists");
        assert_eq!(row.missing_since, None, "restored");
        assert_eq!(row.name, "p1", "row intact");
        assert_eq!(row.owner_id, uid, "row intact");
        let child = sandboxes::Entity::find_by_id(sid)
            .one(&db)
            .await
            .expect("query succeeds")
            .expect("child intact");
        assert_eq!(child.cr_name, "p1-dev");
        assert_eq!(child.project_id, pid);
    }

    /// Scenario: `GET en erreur avant suppression`.
    #[tokio::test]
    async fn get_en_erreur_avant_suppression() {
        let db = real_db().await;
        // Absente depuis plus de 180 s (t - 300 s), grâce donc déjà dépassée.
        let absent = chrono::DateTime::from_timestamp(1_699_999_700, 0).expect("valid instant");
        let (_uid, pid) = seed_link_and_project(&db, "seb", "sub-1", "p1", Some(absent)).await;
        let cluster = FakeCluster {
            owners: vec![OwnerView {
                name: "seb".into(),
                user_subject: Some("sub-1".into()),
            }],
            fail_project_get: true,
            ..Default::default()
        };

        let err = reconcile_once(
            &db,
            &cluster,
            chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("valid instant"),
        )
        .await
        .expect_err("GET failure aborts the pass");
        assert!(
            err.to_string().contains("VNL-APP-IDN-001"),
            "the error must cite VNL-APP-IDN-001, got: {err}"
        );
        let row = projects::Entity::find_by_id(pid)
            .one(&db)
            .await
            .expect("query succeeds")
            .expect("row remains");
        assert_eq!(row.missing_since, Some(absent), "the row stays, untouched");
    }

    /// Scenario: `le réconciliateur n'écrit jamais dans le cluster` — un passage COMPLET,
    /// cas riche (adoption : lien, projet, sandbox ; absence : GET de confirmation puis
    /// suppression), laisse le compteur d'écritures du faux cluster à 0 : le journal
    /// n'enregistre que des méthodes de lecture du trait, et le passage a bien exercé le
    /// faux (journal non vide).
    #[tokio::test]
    async fn reconciliateur_n_ecrit_jamais_dans_le_cluster() {
        let db = real_db().await;
        // Ligne projet absente du cluster depuis plus que la grâce : le passage la
        // confirme par GET (`project_exists`) puis la supprime — l'étape 4 est exercée.
        let absent = chrono::DateTime::from_timestamp(1_699_999_700, 0).expect("valid instant");
        seed_link_and_project(&db, "seb", "sub-1", "p2", Some(absent)).await;
        let log = Arc::new(CallLog::default());
        let cluster = FakeCluster {
            owners: vec![OwnerView {
                name: "seb".into(),
                user_subject: Some("sub-1".into()),
            }],
            projects: vec![("seb".to_string(), vec!["p1".to_string()])],
            sandboxes: vec![(
                "seb".to_string(),
                vec![SandboxView {
                    name: "p1-dev".into(),
                    project: "p1".into(),
                }],
            )],
            log: Some(Arc::clone(&log)),
            ..Default::default()
        };

        let now = chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("valid instant");
        let report = reconcile_once(&db, &cluster, now)
            .await
            .expect("pass succeeds");
        // Cas riche : adoption ET absence, toutes deux exercées dans le même passage.
        assert_eq!(report.projects_adopted, 1, "p1 is adopted");
        assert_eq!(report.sandboxes_adopted, 1, "p1-dev is adopted");
        assert_eq!(report.deleted, 1, "p2 is deleted after grace and NotFound");

        assert_eq!(
            log.writes.load(Ordering::Relaxed),
            0,
            "no cluster write was issued"
        );
        let calls = log.calls.lock().expect("call log lock");
        assert!(
            !calls.is_empty(),
            "the pass really exercised the fake cluster"
        );
        for call in calls.iter() {
            assert!(
                READ_METHODS.contains(call),
                "only read methods may be called, got: {call}"
            );
        }
    }

    /// `run_pass` (boucle du réconciliateur) : un passage en échec (listage en panne) ne
    /// panique pas, ne propage pas l'erreur et laisse la base intacte.
    #[tokio::test]
    async fn run_pass_en_erreur_ne_panique_pas() {
        let db = real_db().await;
        let (_uid, pid) = seed_link_and_project(&db, "seb", "sub-1", "p1", None).await;
        let cluster = FakeCluster {
            owners: vec![OwnerView {
                name: "seb".into(),
                user_subject: Some("sub-1".into()),
            }],
            projects: vec![("seb".to_string(), vec!["p1".to_string()])],
            fail_project_listing: true,
            ..Default::default()
        };

        run_pass(&db, &cluster, chrono::Utc::now()).await;

        let row = projects::Entity::find_by_id(pid)
            .one(&db)
            .await
            .expect("query succeeds")
            .expect("row remains");
        assert_eq!(row.missing_since, None, "the failed pass writes nothing");
    }

    /// `run_pass` (boucle du réconciliateur) : un passage réussi adopte les lignes du
    /// cluster (lien + projet).
    #[tokio::test]
    async fn run_pass_reussi_adopte_les_lignes() {
        let db = real_db().await;
        let seb = user_id(&db, "sub-1").await;
        let cluster = FakeCluster {
            owners: vec![OwnerView {
                name: "seb".into(),
                user_subject: Some("sub-1".into()),
            }],
            projects: vec![("seb".to_string(), vec!["vanyline".to_string()])],
            ..Default::default()
        };

        run_pass(&db, &cluster, chrono::Utc::now()).await;

        assert_eq!(
            owner_links::Entity::find().count(&db).await.expect("count"),
            1,
            "the link is created"
        );
        let rows = projects::Entity::find().all(&db).await.expect("query");
        assert_eq!(rows.len(), 1, "the project is adopted");
        assert_eq!(rows[0].name, "vanyline");
        assert_eq!(rows[0].owner_id, seb);
    }
}
