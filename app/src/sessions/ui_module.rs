//! Le module d'hôte `ui` (`./ui_module.sdd`) : les actions d'interface qu'un agent peut
//! déclencher (`dsd/app/ui-actions.md#FR-1`, `FR-2`) — ouvrir un écran, montrer un tableau
//! éphémère — et, en lecture seule, les écrans d'un tableau d'un projet de l'appelant
//! (0.2.0, `Must` « Écrans d'un projet »). Accès aux mêmes bornes et contrôles que partout
//! ailleurs, sous l'identité de l'appelant (`HostCall::subject`) ; il n'écrit rien.

use std::sync::Arc;

use miryad_core::dashboards::DashboardDef;
use miryad_core::dashboards::Layout;
use miryad_core::dashboards::Widget;
use miryad_core::dashboards::validate_ephemeral;
use miryad_core::lymaille::host_module::HostAccess;
use miryad_core::lymaille::host_module::HostCall;
use miryad_core::lymaille::host_module::HostCallError;
use miryad_core::lymaille::host_module::HostFunction;
use miryad_core::lymaille::host_module::HostModule;
use miryad_core::lymaille::host_module::HostSession;
use rhai::Array;
use rhai::Dynamic;
use rhai::Map;
use sea_orm::ColumnTrait;
use sea_orm::DatabaseConnection;
use sea_orm::EntityTrait;
use sea_orm::QueryFilter;
use serde::Serialize;
use serde_json::Value;
use serde_json::json;

/// Nom du module d'hôte (`./ui_module.sdd` `Exposes`).
pub(crate) const UI_MODULE: &str = "ui";

/// L'énumération fermée des destinations d'un `open` (`./ui_module.sdd` `Exposes`,
/// `dsd/app/ui-actions.md#FR-1`) : aucune URL ni chemin n'est une destination.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum UiDestination {
    /// L'accueil.
    Home,
    /// Un projet — exige `project` (nom).
    Project,
    /// La vue d'ensemble d'une sandbox — exige `sandbox` (nom K8s).
    Overview,
    /// Une sandbox — exige `sandbox` (nom K8s).
    Sandbox,
    /// Un run — exige `run` (identifiant).
    Run,
    /// Un tableau complémentaire — exige `dashboard` (identifiant).
    Dashboard,
    /// Les réglages.
    Settings,
}

impl std::str::FromStr for UiDestination {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "home" => Ok(Self::Home),
            "project" => Ok(Self::Project),
            "sandbox" => Ok(Self::Sandbox),
            "overview" => Ok(Self::Overview),
            "run" => Ok(Self::Run),
            "dashboard" => Ok(Self::Dashboard),
            "settings" => Ok(Self::Settings),
            _ => Err(()),
        }
    }
}

/// La charge de l'événement `navigate` (`./ui_module.sdd` `Exposes`), exportée en TypeScript
/// (`../../../packages/protocol/src/generated/ui-actions.ts`).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ts-rs", derive(ts_rs::TS))]
pub(crate) struct UiNavigate {
    /// La destination — énumération fermée (`Must not` : aucune URL ni chemin).
    #[cfg_attr(
        feature = "ts-rs",
        ts(
            type = "\"home\" | \"project\" | \"sandbox\" | \"overview\" | \"run\" | \"dashboard\" | \"settings\""
        )
    )]
    pub to: UiDestination,
    /// Le nom du projet — complété par la fonction pour une sandbox, un run ou un tableau :
    /// le navigateur n'a rien à résoudre.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-rs", ts(optional, type = "string"))]
    pub project: Option<String>,
    /// Le nom K8s de la sandbox.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-rs", ts(optional, type = "string"))]
    pub sandbox: Option<String>,
    /// L'identifiant du run.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-rs", ts(optional, type = "number"))]
    pub run: Option<i32>,
    /// L'identifiant du tableau complémentaire.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-rs", ts(optional, type = "number"))]
    pub dashboard: Option<i32>,
}

/// Les cinq types de widget acceptés dans un tableau éphémère (`Handles` de
/// `./ui_module.sdd`) : `scripted` est refusé par `validate_ephemeral` (code
/// `MRD-DASHBOARDS-009`), et un widget de domaine dépend de l'écran, que la fonction ne
/// connaît pas.
const TYPES_ACCEPTES: [&str; 5] = ["bar", "markdown", "mermaid", "pie", "timeseries"];

/// `VNL-APP-UI-001` : pas de session interactive (workflow, script de widget, sous-agent
/// hors session) — texte fixe (`Raises` de `./ui_module.sdd`, `FR-4`).
fn pas_de_session() -> HostCallError {
    HostCallError::new("VNL-APP-UI-001: no interactive session")
}

/// `VNL-APP-UI-002` : destination invalide (champ manquant ou inconnu) — texte fixe.
fn destination_invalide() -> HostCallError {
    HostCallError::new("VNL-APP-UI-002: invalid destination")
}

/// `VNL-APP-UI-003` : objet introuvable ou interdit, sans distinction — pas d'existence
/// révélée.
fn introuvable() -> HostCallError {
    HostCallError::new("VNL-APP-UI-003: not found")
}

/// `VNL-APP-UI-004` : tableau refusé, suivi du code `MRD-DASHBOARDS-*` de la crate ou du
/// type refusé — jamais le contenu du tableau (`Must not`).
fn tableau_refuse(raison: impl std::fmt::Display) -> HostCallError {
    HostCallError::new(format!("VNL-APP-UI-004: {raison}"))
}

/// `VNL-APP-UI-005` : événement refusé (charge au-delà de 64 Kio) ou panne — texte fixe,
/// le détail d'une panne n'est jamais rendu au script (journalisé à la source).
fn panne(cause: impl std::fmt::Display) -> HostCallError {
    HostCallError::new(format!("VNL-APP-UI-005: {cause}"))
}

/// Panne de base : journalisée avec son détail (l'app seul le voit), rendue au script sous
/// un texte fixe (`Raises` de `./ui_module.sdd`).
fn panne_base(cause: &sea_orm::DbErr) -> HostCallError {
    tracing::warn!(error = %cause, "ui host module: database failure");
    HostCallError::new("VNL-APP-UI-005: database failure")
}

/// La demande `open` après lecture stricte de la map (`Accepts` de `./ui_module.sdd`) :
/// clés connues uniquement, destination de l'énumération fermée, champs exigés par la
/// destination présents et typés.
struct Demande {
    to: UiDestination,
    project: Option<String>,
    sandbox: Option<String>,
    run: Option<i32>,
    dashboard: Option<i32>,
}

impl Demande {
    /// Lit la map d'un `open` ; toute clé inconnue, toute destination hors de
    /// l'énumération et tout champ manquant sont `VNL-APP-UI-002`.
    fn lire(map: &Map) -> Result<Self, HostCallError> {
        for cle in map.keys() {
            let nom = cle.to_string();
            if !["to", "project", "sandbox", "run", "dashboard"].contains(&nom.as_str()) {
                return Err(destination_invalide());
            }
        }
        let to: UiDestination = texte(map, "to")?
            .parse()
            .map_err(|()| destination_invalide())?;
        let mut demande = Self {
            to,
            project: None,
            sandbox: None,
            run: None,
            dashboard: None,
        };
        match to {
            UiDestination::Home | UiDestination::Settings => {}
            UiDestination::Project => demande.project = Some(texte(map, "project")?),
            UiDestination::Sandbox | UiDestination::Overview => {
                demande.sandbox = Some(texte(map, "sandbox")?);
            }
            UiDestination::Run => demande.run = Some(entier(map, "run")?),
            UiDestination::Dashboard => demande.dashboard = Some(entier(map, "dashboard")?),
        }
        Ok(demande)
    }
}

/// Enregistre le corps d'une fonction d'hôte sous son nom et son arité contractuelle (un
/// argument map — `./ui_module.sdd` `Exposes`).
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

/// L'argument unique d'un appel : une map, sinon `refus`.
fn argument(valeur: &Dynamic, refus: impl Fn() -> HostCallError) -> Result<Map, HostCallError> {
    valeur.clone().try_cast::<Map>().ok_or_else(refus)
}

/// Clé texte obligatoire.
fn texte(map: &Map, cle: &str) -> Result<String, HostCallError> {
    map.get(cle)
        .cloned()
        .and_then(Dynamic::try_cast::<String>)
        .ok_or_else(destination_invalide)
}

/// Clé entière obligatoire, dans la plage d'un identifiant `i32`.
fn entier(map: &Map, cle: &str) -> Result<i32, HostCallError> {
    let valeur = map
        .get(cle)
        .cloned()
        .and_then(Dynamic::try_cast::<i64>)
        .ok_or_else(destination_invalide)?;
    i32::try_from(valeur).map_err(|_| destination_invalide())
}

/// Le projet de l'appelant par son nom — `None` s'il est introuvable ou d'autrui.
async fn projet_par_nom(
    db: &DatabaseConnection,
    proprietaire: i32,
    nom: &str,
) -> Result<Option<crate::db::entities::projects::Model>, sea_orm::DbErr> {
    crate::db::entities::projects::Entity::find()
        .filter(crate::db::entities::projects::Column::Name.eq(nom))
        .filter(crate::db::entities::projects::Column::OwnerId.eq(proprietaire))
        .one(db)
        .await
}

/// Les deux écrans d'un tableau pour le projet NOMÉ par l'appelant (`Must` « Écrans d'un
/// projet » de `./ui_module.sdd`, 0.2.0) : `#{ project: "project/<id>", sandbox:
/// "sandbox/<id>" }`, `<id>` étant l'identifiant de la ligne `vanyline_projects` — les
/// valeurs du champ `screen` d'un tableau (`../dashboards/screen.rs`, même identifiant
/// projet pour les deux écrans). Lecture seule : aucun événement, aucun effet à l'écran,
/// aucune écriture. Projet inconnu ou d'autrui : la même erreur, qui ne révèle rien
/// (`VNL-APP-UI-003`).
async fn ecrans_projet(
    db: DatabaseConnection,
    sujet: String,
    nom: String,
) -> Result<Dynamic, HostCallError> {
    let compte = miryad_core::users::resolve_user(&db, &sujet, None)
        .await
        .map_err(|cause| panne_base(&cause))?;
    let projet = projet_par_nom(&db, compte.id, &nom)
        .await
        .map_err(|cause| panne_base(&cause))?;
    let Some(projet) = projet else {
        return Err(introuvable());
    };
    let id = projet.id;
    let mut map = Map::new();
    map.insert(
        "project".into(),
        Dynamic::from(crate::dashboards::screen::Screen::Project(id).to_string()),
    );
    map.insert(
        "sandbox".into(),
        Dynamic::from(crate::dashboards::screen::Screen::Sandbox(id).to_string()),
    );
    Ok(Dynamic::from(map))
}

/// Le projet de l'appelant par son identifiant — `None` s'il est introuvable ou d'autrui.
async fn projet_par_id(
    db: &DatabaseConnection,
    proprietaire: i32,
    id: i32,
) -> Result<Option<crate::db::entities::projects::Model>, sea_orm::DbErr> {
    crate::db::entities::projects::Entity::find_by_id(id)
        .filter(crate::db::entities::projects::Column::OwnerId.eq(proprietaire))
        .one(db)
        .await
}

/// La destination en clair rendue à l'agent (`Returns` de `./ui_module.sdd`).
fn en_clair(charge: &UiNavigate) -> String {
    match charge.to {
        UiDestination::Home => "home".to_string(),
        UiDestination::Settings => "settings".to_string(),
        UiDestination::Project => {
            format!("project {}", charge.project.as_deref().unwrap_or_default())
        }
        UiDestination::Sandbox => {
            format!("sandbox {}", charge.sandbox.as_deref().unwrap_or_default())
        }
        UiDestination::Overview => {
            format!("overview {}", charge.sandbox.as_deref().unwrap_or_default())
        }
        UiDestination::Run => format!("run {}", charge.run.unwrap_or_default()),
        UiDestination::Dashboard => format!("dashboard {}", charge.dashboard.unwrap_or_default()),
    }
}

/// Le `open` : vérifie l'appartenance sous l'identité de l'appelant (`HostCall::subject`)
/// AVANT de publier (`Must`), complète la charge avec le nom du projet pour une sandbox, un
/// run ou un tableau (`Handles`), puis publie `navigate` dans la session appelante
/// seulement (`HostSession::emit`).
async fn ouvrir(
    db: DatabaseConnection,
    sujet: String,
    session: HostSession,
    demande: Demande,
) -> Result<Dynamic, HostCallError> {
    let compte = miryad_core::users::resolve_user(&db, &sujet, None)
        .await
        .map_err(|cause| panne_base(&cause))?;
    let charge = charge_navigate(&db, compte.id, demande).await?;
    publier_navigate(&session, &charge)?;
    let mut map = Map::new();
    map.insert("opened".into(), Dynamic::from(en_clair(&charge)));
    Ok(Dynamic::from(map))
}

/// La charge `navigate` d'une demande : les destinations simples d'abord, l'appartenance
/// vérifiée sous l'identité de l'appelant ensuite (`Must` de `./ui_module.sdd`) — un objet
/// introuvable ou d'autrui est `VNL-APP-UI-003`, sans distinction.
async fn charge_navigate(
    db: &DatabaseConnection,
    proprietaire: i32,
    demande: Demande,
) -> Result<UiNavigate, HostCallError> {
    match demande.to {
        UiDestination::Home | UiDestination::Settings => Ok(UiNavigate {
            to: demande.to,
            project: None,
            sandbox: None,
            run: None,
            dashboard: None,
        }),
        UiDestination::Project => charge_projet(db, proprietaire, demande).await,
        UiDestination::Sandbox | UiDestination::Overview => {
            charge_sandbox(db, proprietaire, demande).await
        }
        UiDestination::Run => charge_run(db, proprietaire, demande).await,
        UiDestination::Dashboard => charge_tableau(db, proprietaire, demande).await,
    }
}

/// La charge d'un projet — le projet doit être celui de l'appelant.
async fn charge_projet(
    db: &DatabaseConnection,
    proprietaire: i32,
    demande: Demande,
) -> Result<UiNavigate, HostCallError> {
    let nom = demande
        .project
        .as_deref()
        .ok_or_else(destination_invalide)?;
    let projet = projet_par_nom(db, proprietaire, nom)
        .await
        .map_err(|cause| panne_base(&cause))?;
    if projet.is_none() {
        return Err(introuvable());
    }
    Ok(UiNavigate {
        to: demande.to,
        project: Some(nom.to_string()),
        sandbox: None,
        run: None,
        dashboard: None,
    })
}

/// La charge d'une sandbox ou d'une vue d'ensemble — la sandbox porte son projet
/// (`Handles` de `./ui_module.sdd`), le navigateur n'a rien à résoudre.
async fn charge_sandbox(
    db: &DatabaseConnection,
    proprietaire: i32,
    demande: Demande,
) -> Result<UiNavigate, HostCallError> {
    let nom = demande
        .sandbox
        .as_deref()
        .ok_or_else(destination_invalide)?;
    let sandbox = crate::db::entities::sandboxes::Entity::find()
        .filter(crate::db::entities::sandboxes::Column::Name.eq(nom))
        .filter(crate::db::entities::sandboxes::Column::OwnerId.eq(proprietaire))
        .one(db)
        .await
        .map_err(|cause| panne_base(&cause))?;
    let Some(sandbox) = sandbox else {
        return Err(introuvable());
    };
    let projet = projet_par_id(db, proprietaire, sandbox.project_id)
        .await
        .map_err(|cause| panne_base(&cause))?;
    let Some(projet) = projet else {
        return Err(introuvable());
    };
    Ok(UiNavigate {
        to: demande.to,
        project: Some(projet.name),
        sandbox: Some(nom.to_string()),
        run: None,
        dashboard: None,
    })
}

/// La charge d'un run — le run porte son projet (`Handles` de `./ui_module.sdd`).
async fn charge_run(
    db: &DatabaseConnection,
    proprietaire: i32,
    demande: Demande,
) -> Result<UiNavigate, HostCallError> {
    let id = demande.run.ok_or_else(destination_invalide)?;
    let ligne = crate::db::entities::workflow_runs::Entity::find_by_id(id)
        .filter(crate::db::entities::workflow_runs::Column::OwnerId.eq(proprietaire))
        .one(db)
        .await
        .map_err(|cause| panne_base(&cause))?;
    let Some(ligne) = ligne else {
        return Err(introuvable());
    };
    Ok(UiNavigate {
        to: demande.to,
        project: Some(ligne.project_name),
        sandbox: None,
        run: Some(id),
        dashboard: None,
    })
}

/// La charge d'un tableau complémentaire — porte le projet de son écran quand celui-ci est
/// rattaché à un projet (`Handles` de `./ui_module.sdd`).
async fn charge_tableau(
    db: &DatabaseConnection,
    proprietaire: i32,
    demande: Demande,
) -> Result<UiNavigate, HostCallError> {
    let id = demande.dashboard.ok_or_else(destination_invalide)?;
    let ligne = miryad_core::dashboards::entity::Entity::find_by_id(id)
        .filter(miryad_core::dashboards::entity::Column::OwnerId.eq(proprietaire))
        .one(db)
        .await
        .map_err(|cause| panne_base(&cause))?;
    let Some(ligne) = ligne else {
        return Err(introuvable());
    };
    // Le projet de l'écran du tableau — la vue d'ensemble de sandbox se personnalise
    // par projet (`../dashboards/screen.sdd`), l'accueil n'en porte pas.
    let projet = match crate::dashboards::screen::Screen::parse(&ligne.screen) {
        Some(crate::dashboards::screen::Screen::Home) => None,
        Some(
            crate::dashboards::screen::Screen::Project(identifiant)
            | crate::dashboards::screen::Screen::Sandbox(identifiant),
        ) => {
            let projet = projet_par_id(db, proprietaire, identifiant)
                .await
                .map_err(|cause| panne_base(&cause))?;
            let Some(projet) = projet else {
                return Err(introuvable());
            };
            Some(projet.name)
        }
        // Écran illisible : donnée incohérente, sans distinction.
        None => return Err(introuvable()),
    };
    Ok(UiNavigate {
        to: demande.to,
        project: projet,
        sandbox: None,
        run: None,
        dashboard: Some(id),
    })
}

/// Publie `navigate` dans la session appelante seulement (`HostSession::emit`, `Must` de
/// `./ui_module.sdd`) — une panne d'événement est `VNL-APP-UI-005`.
fn publier_navigate(session: &HostSession, charge: &UiNavigate) -> Result<(), HostCallError> {
    let payload = serde_json::to_value(charge).map_err(|erreur| {
        tracing::warn!(error = %erreur, "ui host module: navigate payload serialization");
        panne("event refused")
    })?;
    session
        .emit("navigate", payload)
        .map_err(|_| panne("event refused"))
}

/// Une valeur Rhai en `Value` JSON — pour la `config` d'un widget, forme quelconque (la
/// grammaire appartient au type déclaré, validée par la crate).
fn valeur_json(valeur: &Dynamic) -> Result<Value, HostCallError> {
    if let Some(texte) = valeur.clone().try_cast::<String>() {
        return Ok(Value::String(texte));
    }
    if let Some(entier) = valeur.clone().try_cast::<i64>() {
        return Ok(json!(entier));
    }
    if let Some(booléen) = valeur.clone().try_cast::<bool>() {
        return Ok(Value::Bool(booléen));
    }
    if let Some(reel) = valeur.clone().try_cast::<f64>() {
        return Ok(json!(reel));
    }
    if let Some(tableau) = valeur.clone().try_cast::<Array>() {
        let mut elements = Vec::with_capacity(tableau.len());
        for element in &tableau {
            elements.push(valeur_json(element)?);
        }
        return Ok(Value::Array(elements));
    }
    if let Some(objet) = valeur.clone().try_cast::<Map>() {
        let mut converti = serde_json::Map::new();
        for (cle, element) in &objet {
            converti.insert(cle.to_string(), valeur_json(element)?);
        }
        return Ok(Value::Object(converti));
    }
    Err(tableau_refuse("malformed widget"))
}

/// Clé entière obligatoire d'un widget, dans la plage d'un `u16` de grille.
fn entier_grille(objet: &Map, cle: &str) -> Result<u16, HostCallError> {
    let valeur = objet
        .get(cle)
        .cloned()
        .and_then(Dynamic::try_cast::<i64>)
        .ok_or_else(|| tableau_refuse("malformed widget"))?;
    u16::try_from(valeur).map_err(|_| tableau_refuse("malformed widget"))
}

/// La forme d'un `DashboardDef` (`Accepts` de `./ui_module.sdd`) : `title`, `widgets`,
/// `layout` optionnel valant la grille par défaut de la crate. Toute forme hors là est
/// `VNL-APP-UI-004`.
fn tableau(map: &Map) -> Result<DashboardDef, HostCallError> {
    for cle in map.keys() {
        let nom = cle.to_string();
        if !["title", "layout", "widgets"].contains(&nom.as_str()) {
            return Err(tableau_refuse("malformed dashboard definition"));
        }
    }
    let title = map
        .get("title")
        .cloned()
        .and_then(Dynamic::try_cast::<String>)
        .ok_or_else(|| tableau_refuse("malformed dashboard definition"))?;
    let layout = match map.get("layout") {
        None => Layout::default(),
        Some(valeur) => {
            let objet = valeur
                .clone()
                .try_cast::<Map>()
                .ok_or_else(|| tableau_refuse("malformed dashboard definition"))?;
            for cle in objet.keys() {
                let nom = cle.to_string();
                if nom != "columns" {
                    return Err(tableau_refuse("malformed dashboard definition"));
                }
            }
            Layout {
                columns: entier_grille(&objet, "columns")?,
            }
        }
    };
    let elements = map
        .get("widgets")
        .cloned()
        .and_then(Dynamic::try_cast::<Array>)
        .ok_or_else(|| tableau_refuse("malformed dashboard definition"))?;
    let mut widgets = Vec::with_capacity(elements.len());
    for element in &elements {
        let objet = element
            .clone()
            .try_cast::<Map>()
            .ok_or_else(|| tableau_refuse("malformed widget"))?;
        let widget = json!({
            "id": objet.get("id").map(valeur_json).transpose()?.unwrap_or(Value::Null),
            "type": objet.get("type").map(valeur_json).transpose()?.unwrap_or(Value::Null),
            "config": objet.get("config").map(valeur_json).transpose()?.unwrap_or(Value::Null),
            "x": entier_grille(&objet, "x")?,
            "y": entier_grille(&objet, "y")?,
            "w": entier_grille(&objet, "w")?,
            "h": entier_grille(&objet, "h")?,
        });
        let widget: Widget =
            serde_json::from_value(widget).map_err(|_| tableau_refuse("malformed widget"))?;
        widgets.push(widget);
    }
    Ok(DashboardDef {
        title,
        layout,
        widgets,
    })
}

/// Le `show_dashboard` : valide par `validate_ephemeral` sur l'écran `home`, refuse tout
/// type qui n'est pas générique (`Handles`), puis publie `dashboard.show` portant la
/// définition dans la session appelante seulement. Ne journalise jamais le contenu du
/// tableau (`Must not`).
fn afficher(session: &HostSession, def: &DashboardDef) -> Result<Dynamic, HostCallError> {
    if let Err(erreur) = validate_ephemeral(def, "home") {
        return Err(tableau_refuse(format!(
            "{} ({})",
            erreur.message(),
            erreur.code()
        )));
    }
    for widget in &def.widgets {
        if !TYPES_ACCEPTES.contains(&widget.widget_type.as_str()) {
            return Err(tableau_refuse(format!(
                "widget type {} is not accepted for an ephemeral dashboard",
                widget.widget_type
            )));
        }
    }
    let payload = serde_json::to_value(def).map_err(|erreur| {
        tracing::warn!(error = %erreur, "ui host module: dashboard payload serialization");
        panne("event refused")
    })?;
    session
        .emit("dashboard.show", payload)
        .map_err(|_| panne("event refused"))?;
    let nombre = i64::try_from(def.widgets.len()).map_err(|_| panne("event refused"))?;
    let mut map = Map::new();
    map.insert("shown".into(), Dynamic::from(true));
    map.insert("widgets".into(), Dynamic::from(nombre));
    Ok(Dynamic::from(map))
}

/// Le module d'hôte `ui` : `open`, `show_dashboard` et `dashboard_screens` (0.2.0, lecture
/// seule) sous l'identité de l'appelant, publiés dans la session appelante seulement
/// (`Must`).
pub(crate) struct UiModule {
    db: DatabaseConnection,
}

impl UiModule {
    /// Construit sur la connexion de l'app — clonée dans chaque fonction au montage.
    #[must_use]
    pub(crate) fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

impl HostModule for UiModule {
    fn name(&self) -> &'static str {
        UI_MODULE
    }

    fn access(&self) -> HostAccess {
        HostAccess::Authenticated
    }

    fn functions(&self, call: &HostCall) -> Vec<HostFunction> {
        let db = self.db.clone();
        let sujet = call.subject().to_string();
        let session = call.session().cloned();
        vec![
            fonction("open", {
                let (db, sujet, session) = (db.clone(), sujet.clone(), session.clone());
                move |args: &mut [Dynamic]| {
                    let Some(session) = session.as_ref() else {
                        return Err(pas_de_session());
                    };
                    let map = argument(&args[0], destination_invalide)?;
                    let demande = Demande::lire(&map)?;
                    let db = db.clone();
                    let sujet = sujet.clone();
                    let session = session.clone();
                    // Les lectures en base depuis la fonction synchrone (`Handles` de
                    // `./ui_module.sdd`) — même pont que le module `artifacts`.
                    vynil_core::rt::block_on(ouvrir(db, sujet, session, demande)).map_err(
                        |cause| {
                            tracing::warn!(
                                error = %cause,
                                "ui host module: runtime bridge failure"
                            );
                            panne("database failure")
                        },
                    )?
                }
            }),
            fonction("show_dashboard", {
                let session = session.clone();
                move |args: &mut [Dynamic]| {
                    let Some(session) = session.as_ref() else {
                        return Err(pas_de_session());
                    };
                    let map = argument(&args[0], || tableau_refuse("malformed argument"))?;
                    let def = tableau(&map)?;
                    afficher(session, &def)
                }
            }),
            // Lecture seule (`Must` « Écrans d'un projet », 0.2.0) : aucun événement publié,
            // donc aucune session interactive exigée — seule l'identité de l'appelant
            // (`HostCall::subject`) désigne le projet.
            fonction("dashboard_screens", {
                let (db, sujet) = (db.clone(), sujet.clone());
                move |args: &mut [Dynamic]| {
                    let map = argument(&args[0], destination_invalide)?;
                    // Seule clé : `project` (le nom du projet) — toute clé inconnue est
                    // refusée, comme pour `open`.
                    for cle in map.keys() {
                        if cle != "project" {
                            return Err(destination_invalide());
                        }
                    }
                    let nom = texte(&map, "project")?;
                    let db = db.clone();
                    let sujet = sujet.clone();
                    // Les lectures en base depuis la fonction synchrone (`Handles` de
                    // `./ui_module.sdd`) — même pont que le module `artifacts`.
                    vynil_core::rt::block_on(ecrans_projet(db, sujet, nom)).map_err(|cause| {
                        tracing::warn!(
                            error = %cause,
                            "ui host module: runtime bridge failure"
                        );
                        panne("database failure")
                    })?
                }
            }),
        ]
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Arc as StdArc;

    use crate::dashboards::configuration_garantie;
    use crate::db::test_support::real_db;
    use miryad_core::lymaille::EventHub;
    use miryad_core::lymaille::SessionEventKind;
    use miryad_core::lymaille::host_module::{HostModules, HostSelect, mount_host_modules};
    use miryad_core::lymaille::interactive::hub::Subscription;
    use rhai::{Dynamic, Engine, EvalAltResult, Map, Scope};
    use sea_orm::{ActiveValue::NotSet, EntityTrait, Set};
    use serde_json::{Value, json};

    /// Un run et un tableau d'un autre utilisateur — les deux objets lus par identifiant
    /// dans le Scenario « l'objet d'autrui est introuvable » ; le projet et la sandbox de
    /// Bob sont posés en amont (adressés par nom dans les scripts du Scenario).
    struct Autrui {
        run: i32,
        tableau: i32,
    }

    /// Moteur Rhai avec le module `ui` monté pour le `subject` — le montage même que
    /// miryad-core (`mount_host_modules`, `HostSelect::All`), enrobage d'autorité compris.
    /// `session` lie l'appel à une session interactive du hub quand elle est fournie.
    fn moteur(
        db: DatabaseConnection,
        sujet: &str,
        session: Option<(&EventHub, &lymaille::SessionId)>,
    ) -> Engine {
        let call = match session {
            Some((hub, id)) => HostCall::new(sujet).with_session(hub.host_session(id)),
            None => HostCall::new(sujet),
        };
        let mut registre = HostModules::new();
        registre
            .register(StdArc::new(UiModule::new(db.clone())))
            .expect("le module d'hôte s'enregistre");
        let mut engine = Engine::new();
        for (nom, module) in mount_host_modules(&registre, db, &call, HostSelect::All) {
            engine.register_static_module(nom, StdArc::new(module));
        }
        engine
    }

    /// Le hub d'une session interactive de test : session enregistrée pour `sujet`, avec un
    /// abonné qui reçoit les événements publiés.
    struct SessionTest {
        hub: EventHub,
        id: lymaille::SessionId,
        abonné: Subscription,
    }

    fn session_test(sujet: &str) -> SessionTest {
        let hub = EventHub::new(None, 16);
        let id = lymaille::SessionId::new("s-ui")
            .expect("un texte non vide fait un identifiant de session");
        hub.register(&id, sujet);
        let abonné = hub.subscribe(sujet, &id);
        SessionTest { hub, id, abonné }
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

    /// L'événement `Host` reçu par l'abonné dans la fenêtre observée : `(kind, payload)`.
    async fn evenement_recu(abonné: &mut Subscription) -> (String, Value) {
        let recu = tokio::time::timeout(std::time::Duration::from_millis(500), abonné.recv())
            .await
            .expect("un événement publié doit être reçu")
            .expect("l'abonné reçoit l'événement");
        match recu.kind {
            SessionEventKind::Host { kind, payload } => (kind, payload),
            autre => panic!("attendu un événement Host, obtenu {autre:?}"),
        }
    }

    /// Rien n'arrive à l'abonné dans la fenêtre observée.
    async fn reste_silencieux(abonné: &mut Subscription) -> bool {
        tokio::time::timeout(std::time::Duration::from_millis(50), abonné.recv())
            .await
            .is_err()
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

    /// Pose une sandbox du projet `projet_id` et rend son identifiant.
    async fn sandbox(db: &DatabaseConnection, proprietaire: i32, projet_id: i32, nom: &str) -> i32 {
        crate::db::entities::sandboxes::Entity::insert(
            crate::db::entities::sandboxes::ActiveModel {
                id: NotSet,
                owner_id: Set(proprietaire),
                project_id: Set(projet_id),
                name: Set(nom.to_string()),
                cr_name: Set(format!("{projet_id}-{nom}")),
                missing_since: NotSet,
                created_at: NotSet,
            },
        )
        .exec(db)
        .await
        .expect("la sandbox se pose")
        .last_insert_id
    }

    /// Pose un run de portée projet et rend son identifiant.
    async fn run(db: &DatabaseConnection, proprietaire: i32, projet_nom: &str) -> i32 {
        crate::db::entities::workflow_runs::Entity::insert(
            crate::db::entities::workflow_runs::ActiveModel {
                id: NotSet,
                owner_id: Set(proprietaire),
                project_name: Set(projet_nom.to_string()),
                sandbox_name: Set(None),
                definition_id: Set(None),
                definition_name: Set("définition".to_string()),
                run_id: Set(format!("run-{proprietaire}")),
                run_key: Set(format!("key-{proprietaire}")),
                invocation_id: Set(format!("inv-{proprietaire}")),
                scope: Set("project".to_string()),
                triggered_by: Set("ui".to_string()),
                started_at: Set(chrono::Utc::now()),
            },
        )
        .exec(db)
        .await
        .expect("le run se pose")
        .last_insert_id
    }

    /// Pose une ligne `custom` de tableau sur l'écran `ecran` et rend son identifiant.
    async fn tableau(db: &DatabaseConnection, proprietaire: i32, ecran: &str) -> i32 {
        let maintenant = chrono::Utc::now();
        miryad_core::dashboards::entity::Entity::insert(
            miryad_core::dashboards::entity::ActiveModel {
                id: NotSet,
                owner_id: Set(proprietaire),
                screen: Set(ecran.to_string()),
                kind: Set("custom".to_string()),
                title: Set("Tableau".to_string()),
                body: Set(miryad_core::dashboards::DashboardBody {
                    layout: miryad_core::dashboards::Layout::default(),
                    widgets: Vec::new(),
                }),
                created_at: Set(maintenant),
                updated_at: Set(maintenant),
            },
        )
        .exec(db)
        .await
        .expect("le tableau se pose")
        .last_insert_id
    }

    /// La valeur texte d'un champ de la map rendue au script.
    fn champ_texte(valeur: &Dynamic, cle: &str) -> String {
        valeur
            .clone()
            .try_cast::<Map>()
            .and_then(|map| map.get(cle).cloned())
            .and_then(Dynamic::try_cast::<String>)
            .unwrap_or_else(|| panic!("le champ {cle} est une chaîne dans {valeur:?}"))
    }

    /// La valeur entière d'un champ de la map rendue au script.
    fn champ_entier(valeur: &Dynamic, cle: &str) -> i64 {
        valeur
            .clone()
            .try_cast::<Map>()
            .and_then(|map| map.get(cle).cloned())
            .and_then(Dynamic::try_cast::<i64>)
            .unwrap_or_else(|| panic!("le champ {cle} est un entier dans {valeur:?}"))
    }

    /// Scenario « ouvrir un projet » — une session interactive, un projet `web` de l'appelant
    /// : `open(#{ to: "project", project: "web" })` publie `navigate`
    /// `{ to: "project", project: "web" }` dans cette session, et rend `#{ opened }`.
    #[tokio::test(flavor = "multi_thread")]
    async fn ouvrir_un_projet() {
        let db = real_db().await;
        let ana = user(&db, "sub-ana").await;
        projet(&db, ana, "web").await;
        let mut session = session_test("sub-ana");
        let engine = moteur(db, "sub-ana", Some((&session.hub, &session.id)));

        let rendu = engine
            .eval_with_scope::<Dynamic>(
                &mut Scope::new(),
                "ui::open(#{ to: \"project\", project: \"web\" })",
            )
            .expect("open réussit");
        assert_eq!(
            champ_texte(&rendu, "opened"),
            "project web",
            "open rend `#{{ opened }}`, la destination en clair : {rendu:?}"
        );

        let (kind, payload) = evenement_recu(&mut session.abonné).await;
        assert_eq!(kind, "navigate", "l'événement est `navigate`");
        assert_eq!(
            payload,
            json!({ "to": "project", "project": "web" }),
            "la charge nomme la destination et le projet"
        );
    }

    /// Scenario « la sandbox porte son projet » — une sandbox `dev` de l'appelant dans le
    /// projet `web` : `open(#{ to: "overview", sandbox: "dev" })` publie une charge portant
    /// `sandbox: "dev"` et `project: "web"` — le navigateur n'a rien à résoudre.
    #[tokio::test(flavor = "multi_thread")]
    async fn la_sandbox_porte_son_projet() {
        let db = real_db().await;
        let ana = user(&db, "sub-ana").await;
        let web = projet(&db, ana, "web").await;
        sandbox(&db, ana, web, "dev").await;
        let mut session = session_test("sub-ana");
        let engine = moteur(db, "sub-ana", Some((&session.hub, &session.id)));

        let _ = engine
            .eval_with_scope::<Dynamic>(
                &mut Scope::new(),
                "ui::open(#{ to: \"overview\", sandbox: \"dev\" })",
            )
            .expect("open réussit");

        let (kind, payload) = evenement_recu(&mut session.abonné).await;
        assert_eq!(kind, "navigate");
        assert_eq!(
            payload,
            json!({ "to": "overview", "sandbox": "dev", "project": "web" }),
            "la charge porte la sandbox et son projet"
        );
    }

    /// Scenario « l'objet d'autrui est introuvable » — un projet, une sandbox, un run et un
    /// tableau d'un autre utilisateur : `VNL-APP-UI-003` à chaque fois et aucun événement,
    /// sans révéler que l'objet existe.
    #[tokio::test(flavor = "multi_thread")]
    async fn l_objet_d_autrui_est_introuvable() {
        let db = real_db().await;
        let _ana = user(&db, "sub-ana").await;
        let bob = user(&db, "sub-bob").await;
        let projet_bob = projet(&db, bob, "prive").await;
        // La sandbox de Bob existe — adressée par nom dans les scripts, introuvable
        // pour Ana sans distinction.
        sandbox(&db, bob, projet_bob, "perso").await;
        let autrui = Autrui {
            run: run(&db, bob, "prive").await,
            tableau: tableau(&db, bob, "home").await,
        };
        let mut session = session_test("sub-ana");
        let engine = moteur(db, "sub-ana", Some((&session.hub, &session.id)));

        let scripts = vec![
            "ui::open(#{ to: \"project\", project: \"prive\" })".to_string(),
            "ui::open(#{ to: \"overview\", sandbox: \"perso\" })".to_string(),
            format!("ui::open(#{{ to: \"run\", run: {} }})", autrui.run),
            format!(
                "ui::open(#{{ to: \"dashboard\", dashboard: {} }})",
                autrui.tableau
            ),
        ];
        for script in scripts {
            let texte = erreur(engine.eval_with_scope::<Dynamic>(&mut Scope::new(), &script));
            assert!(
                texte.contains("VNL-APP-UI-003"),
                "objet d'autrui introuvable sans distinction, pour `{script}` : {texte}"
            );
            assert!(
                reste_silencieux(&mut session.abonné).await,
                "aucun événement ne part pour un objet d'autrui : {script}"
            );
        }
    }

    /// Scenario « destination libre refusée » — `open(#{ to: "https://exemple.invalid" })`
    /// puis `open(#{ to: "home", url: "x" })` : `VNL-APP-UI-002` à chaque fois et aucun
    /// événement — aucune URL ni chemin n'est une destination, toute clé inconnue est refusée.
    #[tokio::test(flavor = "multi_thread")]
    async fn destination_libre_refusee() {
        let db = real_db().await;
        let _ana = user(&db, "sub-ana").await;
        let mut session = session_test("sub-ana");
        let engine = moteur(db, "sub-ana", Some((&session.hub, &session.id)));

        for script in [
            "ui::open(#{ to: \"https://exemple.invalid\" })",
            "ui::open(#{ to: \"home\", url: \"x\" })",
            "ui::open(#{ to: \"project\" })",
        ] {
            let texte = erreur(engine.eval_with_scope::<Dynamic>(&mut Scope::new(), script));
            assert!(
                texte.contains("VNL-APP-UI-002"),
                "destination invalide refusée, pour `{script}` : {texte}"
            );
            assert!(
                reste_silencieux(&mut session.abonné).await,
                "aucun événement ne part pour une destination refusée : {script}"
            );
        }
    }

    /// Scenario « hors session interactive » — un `HostCall` sans session (workflow, script
    /// de widget, sous-agent) : `VNL-APP-UI-001` pour l'une ou l'autre fonction (`FR-4`).
    #[tokio::test(flavor = "multi_thread")]
    async fn hors_session_interactive() {
        let db = real_db().await;
        let _ana = user(&db, "sub-ana").await;
        let engine = moteur(db, "sub-ana", None);

        for script in [
            "ui::open(#{ to: \"home\" })",
            "ui::show_dashboard(#{ title: \"Vue\", widgets: [] })",
        ] {
            let texte = erreur(engine.eval_with_scope::<Dynamic>(&mut Scope::new(), script));
            assert!(
                texte.contains("VNL-APP-UI-001"),
                "hors session interactive refusée, pour `{script}` : {texte}"
            );
        }
    }

    /// Scenario « tableau jetable » — un tableau avec un `markdown` et un `bar` valides :
    /// `show_dashboard` publie `dashboard.show` portant la définition, et rend
    /// `#{ shown: true, widgets: 2 }`.
    #[tokio::test(flavor = "multi_thread")]
    async fn tableau_jetable() {
        configuration_garantie();
        let db = real_db().await;
        let _ana = user(&db, "sub-ana").await;
        let mut session = session_test("sub-ana");
        let engine = moteur(db, "sub-ana", Some((&session.hub, &session.id)));

        let script = "ui::show_dashboard(#{ \
            title: \"Vue\", \
            widgets: [ \
                #{ id: \"m\", type: \"markdown\", config: #{ text: \"# Bonjour\" }, x: 0, y: 0, w: 12, h: 4 }, \
                #{ id: \"b\", type: \"bar\", config: #{ data: [#{ label: \"a\", value: 1 }] }, x: 0, y: 4, w: 6, h: 4 } \
            ] })";
        let rendu = engine
            .eval_with_scope::<Dynamic>(&mut Scope::new(), script)
            .expect("show_dashboard réussit");
        assert_eq!(
            champ_entier(&rendu, "widgets"),
            2,
            "le compte des widgets est rendu : {rendu:?}"
        );
        assert!(
            rendu.clone().try_cast::<Map>().is_some_and(|map| map
                .get("shown")
                .is_some_and(|v| { v.clone().try_cast::<bool>().unwrap_or(false) })),
            "show_dashboard rend `#{{ shown: true, widgets }}` : {rendu:?}"
        );

        let (kind, payload) = evenement_recu(&mut session.abonné).await;
        assert_eq!(kind, "dashboard.show", "l'événement est `dashboard.show`");
        assert_eq!(
            payload,
            json!({
                "title": "Vue",
                "layout": { "columns": 12 },
                "widgets": [
                    { "id": "m", "type": "markdown", "config": { "text": "# Bonjour" }, "x": 0, "y": 0, "w": 12, "h": 4 },
                    { "id": "b", "type": "bar", "config": { "data": [ { "label": "a", "value": 1 } ] }, "x": 0, "y": 4, "w": 6, "h": 4 }
                ]
            }),
            "l'événement porte la définition validée, grille par défaut"
        );
    }

    /// Scenario « tableau refusé » — un widget `scripted`, puis un widget `projects`, puis
    /// une grille hors bornes : `VNL-APP-UI-004` à chaque fois, avec la raison, et aucun
    /// événement.
    #[tokio::test(flavor = "multi_thread")]
    async fn tableau_refuse() {
        configuration_garantie();
        let db = real_db().await;
        let _ana = user(&db, "sub-ana").await;
        let mut session = session_test("sub-ana");
        let engine = moteur(db, "sub-ana", Some((&session.hub, &session.id)));

        let refuses: [(&str, &str); 3] = [
            (
                "ui::show_dashboard(#{ title: \"Vue\", widgets: [ \
                    #{ id: \"s\", type: \"scripted\", config: #{ script: \"1 + 1\" }, x: 0, y: 0, w: 12, h: 4 } ] })",
                "MRD-DASHBOARDS-009",
            ),
            (
                "ui::show_dashboard(#{ title: \"Vue\", widgets: [ \
                    #{ id: \"p\", type: \"projects\", config: #{}, x: 0, y: 0, w: 12, h: 4 } ] })",
                "projects",
            ),
            (
                "ui::show_dashboard(#{ title: \"Vue\", widgets: [ \
                    #{ id: \"m\", type: \"markdown\", config: #{ text: \"x\" }, x: 6, y: 0, w: 12, h: 4 } ] })",
                "MRD-DASHBOARDS-004",
            ),
        ];
        for (script, raison_attendue) in refuses {
            let texte = erreur(engine.eval_with_scope::<Dynamic>(&mut Scope::new(), script));
            assert!(
                texte.contains("VNL-APP-UI-004"),
                "tableau refusé, pour `{script}` : {texte}"
            );
            assert!(
                texte.contains(raison_attendue),
                "le refus porte sa raison `{raison_attendue}`, pour `{script}` : {texte}"
            );
            assert!(
                reste_silencieux(&mut session.abonné).await,
                "aucun événement ne part pour un tableau refusé : {script}"
            );
        }
    }

    /// `Handles` — un run porte son projet dans la charge : `open(#{ to: "run", run })`
    /// complète avec le nom du projet du run.
    #[tokio::test(flavor = "multi_thread")]
    async fn un_run_porte_son_projet() {
        let db = real_db().await;
        let ana = user(&db, "sub-ana").await;
        let id = run(&db, ana, "web").await;
        let mut session = session_test("sub-ana");
        let engine = moteur(db, "sub-ana", Some((&session.hub, &session.id)));

        let _ = engine
            .eval_with_scope::<Dynamic>(
                &mut Scope::new(),
                &format!("ui::open(#{{ to: \"run\", run: {id} }})"),
            )
            .expect("open réussit");

        let (kind, payload) = evenement_recu(&mut session.abonné).await;
        assert_eq!(kind, "navigate");
        assert_eq!(
            payload,
            json!({ "to": "run", "run": id, "project": "web" }),
            "la charge porte le run et son projet"
        );
    }

    /// `Handles` — un tableau complémentaire porte son projet dans la charge quand son écran
    /// est rattaché à un projet.
    #[tokio::test(flavor = "multi_thread")]
    async fn un_tableau_porte_son_projet() {
        let db = real_db().await;
        let ana = user(&db, "sub-ana").await;
        let web = projet(&db, ana, "web").await;
        let id = tableau(&db, ana, &format!("project/{web}")).await;
        let mut session = session_test("sub-ana");
        let engine = moteur(db, "sub-ana", Some((&session.hub, &session.id)));

        let _ = engine
            .eval_with_scope::<Dynamic>(
                &mut Scope::new(),
                &format!("ui::open(#{{ to: \"dashboard\", dashboard: {id} }})"),
            )
            .expect("open réussit");

        let (kind, payload) = evenement_recu(&mut session.abonné).await;
        assert_eq!(kind, "navigate");
        assert_eq!(
            payload,
            json!({ "to": "dashboard", "dashboard": id, "project": "web" }),
            "la charge porte le tableau et le projet de son écran"
        );
    }

    /// Scenario « trouver l'écran d'un projet » (`./ui_module.sdd`, 0.2.0) — le projet
    /// `vynil` d'Ana : Ana reçoit `project/<id>` et `sandbox/<id>` de SA ligne (même
    /// identifiant projet pour les deux écrans), sans aucun événement (lecture seule, sans
    /// effet à l'écran) ; Bob, pour qui ce projet est introuvable, reçoit une erreur — la
    /// même, qui ne révèle rien. Run réel : le module est monté par le montage même que
    /// miryad-core (`mount_host_modules`) et appelé par un script Rhai.
    #[tokio::test(flavor = "multi_thread")]
    async fn trouver_l_ecran_d_un_projet() {
        let db = real_db().await;
        let ana = user(&db, "sub-ana").await;
        let _bob = user(&db, "sub-bob").await;
        let vynil = projet(&db, ana, "vynil").await;

        let mut session_ana = session_test("sub-ana");
        let moteur_ana = moteur(
            db.clone(),
            "sub-ana",
            Some((&session_ana.hub, &session_ana.id)),
        );
        let rendu = moteur_ana
            .eval_with_scope::<Dynamic>(
                &mut Scope::new(),
                "ui::dashboard_screens(#{ project: \"vynil\" })",
            )
            .expect("dashboard_screens d'Ana réussit");
        assert_eq!(
            champ_texte(&rendu, "project"),
            format!("project/{vynil}"),
            "l'écran projet de sa ligne : {rendu:?}"
        );
        assert_eq!(
            champ_texte(&rendu, "sandbox"),
            format!("sandbox/{vynil}"),
            "l'écran sandbox porte le même identifiant projet : {rendu:?}"
        );
        assert!(
            reste_silencieux(&mut session_ana.abonné).await,
            "lecture seule : aucun événement ne part"
        );

        // Bob : le projet d'Ana est introuvable pour lui — la même erreur, sans révéler.
        let mut session_bob = session_test("sub-bob");
        let moteur_bob = moteur(db, "sub-bob", Some((&session_bob.hub, &session_bob.id)));
        let texte = erreur(moteur_bob.eval_with_scope::<Dynamic>(
            &mut Scope::new(),
            "ui::dashboard_screens(#{ project: \"vynil\" })",
        ));
        assert!(
            texte.contains("VNL-APP-UI-003"),
            "le projet d'autrui est introuvable sans distinction : {texte}"
        );
        assert!(
            reste_silencieux(&mut session_bob.abonné).await,
            "aucun événement ne part pour une erreur"
        );
    }

    /// Scenario « export TypeScript vérifié » — `UiNavigate` est écrit dans
    /// `packages/protocol/src/generated/ui-actions.ts` ; fichier commité, le job CI `tsrs`
    /// régénère et vérifie `git diff --exit-code`.
    #[cfg(feature = "ts-rs")]
    #[test]
    fn export_ui_actions_ts() {
        use ts_rs::{Config, TS};
        let cfg = Config::from_env();
        let type_ui = <UiNavigate as TS>::export_to_string(&cfg).expect("UiNavigate exportable");
        let out = format!(
            "// Generated by vanyline-app (ts-rs) from `UiNavigate` (module d'hôte `ui`, \
             `./ui_module.sdd`).\n\
             // DO NOT EDIT — regenerate: cargo test -p vanyline-app --features ts-rs\n\n\
             {type_ui}\n"
        );
        let target = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../packages/protocol/src/generated/ui-actions.ts"
        );
        std::fs::write(target, out).expect("l'export s'écrit");
        assert!(type_ui.contains("export type UiNavigate"), "{type_ui}");
        assert!(
            type_ui.contains("\"home\" | \"project\" | \"sandbox\" | \"overview\" | \"run\" | \"dashboard\" | \"settings\""),
            "la destination est une énumération fermée côté TypeScript : {type_ui}"
        );
    }
}
