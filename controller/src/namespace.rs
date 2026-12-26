//! Cycle de vie du NAMESPACE d'un Owner — UN OWNER = UN NAMESPACE (décision
//! 2026-10-04). Nommage (fonction pure partagée de `vanyline-crds`), construction
//! et application du `Namespace` et du `RoleBinding` qui y délègue à `app` ses
//! droits, refus d'adoption d'un namespace étranger, nettoyage par finalizer.
//! Contrat détaillé : `namespace.sdd`. Appelé par `owner.rs` (qui n'en garde que
//! l'orchestration).
//!
//! Découpage : toute DÉCISION (adoption, collision, terminating, nettoyage,
//! résolution du label) est une fonction pure sur objets k8s passés en
//! paramètre ; les fonctions `async` ne sont que le transport (get/apply/delete).

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock, PoisonError};

use k8s_openapi::api::core::v1::Namespace;
use k8s_openapi::api::rbac::v1::{RoleBinding, RoleRef, Subject};
use kube::api::{Api, ApiResource, DynamicObject, ObjectMeta, Patch, PatchParams, TypeMeta};
use kube::{Client, Resource, ResourceExt};

use crate::application::application_name;
use crate::error::ControllerError;
use crate::owner::FIELD_MANAGER;
use vanyline_crds::{Application, Owner};

/// Label portant le nom de l'Owner sur son namespace.
pub const OWNER_LABEL: &str = "vanyline.solidite.fr/owner";
/// Label portant le namespace d'application sur le namespace de l'Owner.
pub const APP_NAMESPACE_LABEL: &str = "vanyline.solidite.fr/app-namespace";
/// Label de tenant recopié à l'identique du namespace d'application vers le
/// namespace de l'Owner (`namespace.sdd`, `dsd/workspaces/observability.md#FR-11`).
pub const TENANT_LABEL: &str = "vynil.solidite.fr/tenant";
/// Finalizer porté par la CR `Owner` : le namespace n'est abandonné qu'une fois
/// réellement disparu.
pub const OWNER_FINALIZER: &str = "vanyline.solidite.fr/owner-namespace";
/// Nom du `ClusterRole` fourni par le déploiement
/// (`deploy/controller/controller.yaml`) — seul droit jamais délégué à `app`
/// dans un namespace d'Owner.
pub const APP_SCOPE_CLUSTER_ROLE: &str = "vanyline-app-owner-scope";

/// Nom du `RoleBinding` de l'app dans chaque namespace d'Owner.
const APP_ROLE_BINDING_NAME: &str = "vanyline-app";
/// Label de traçabilité posé sur le namespace (non discriminant pour l'adoption).
const MANAGED_BY_LABEL: &str = "app.kubernetes.io/managed-by";
/// Valeur du label `managed-by` : ce controller.
const MANAGED_BY: &str = "vanyline-controller";

/// Groupe d'API des CRD de collecte Prometheus Operator (`ServiceMonitor`,
/// `PodMonitor`) — présentes seulement sous supervision installée.
const MONITORING_API_GROUP: &str = "monitoring.coreos.com";
/// Version de la ressource `ServiceMonitor`.
const MONITORING_API_VERSION: &str = "v1";
/// Kind de l'objet de collecte appliqué dans les namespaces d'Owner.
const SERVICE_MONITOR_KIND: &str = "ServiceMonitor";
/// Nom du `ServiceMonitor` appliqué dans chaque namespace d'Owner supervisé.
const SERVICE_MONITOR_NAME: &str = "vanyline-sandboxes";
/// Pluriel de la ressource `ServiceMonitor` (adresse de l'apiserver).
const SERVICE_MONITOR_PLURAL: &str = "servicemonitors";
/// Label porté par les Services de métriques de sandbox (`sandbox.sdd`) —
/// sélecteur du `ServiceMonitor`.
const METRICS_SERVICE_LABEL: &str = "vanyline.solidite.fr/metrics";
/// Valeur du label de métriques identifiant les Services de métriques de
/// sandbox (et eux seuls).
const METRICS_SERVICE_LABEL_VALUE: &str = "sandbox";
/// Nom du port du Service de métriques de sandbox (port d'exploitation).
const OPS_PORT_NAME: &str = "ops";
/// Chemin exposé par le port d'exploitation de la sandbox.
const METRICS_PATH: &str = "/metrics";

/// Nom du namespace d'un Owner — `"{app_namespace}-{owner}"`, par la fonction
/// pure de `vanyline-crds` (source unique partagée avec `app`), l'erreur de
/// validation étant convertie en `InvalidNamespaceName` (`VNL-CTL-007`).
///
/// # Errors
///
/// [`ControllerError::InvalidNamespaceName`] si la concaténation n'est pas un
/// label DNS-1123 d'au plus 63 caractères.
pub fn owner_namespace_name(app_namespace: &str, owner: &str) -> Result<String, ControllerError> {
    vanyline_crds::owner_namespace_name(app_namespace, owner).map_err(|reason| {
        ControllerError::InvalidNamespaceName {
            name: format!("{app_namespace}-{owner}"),
            reason,
        }
    })
}

/// Construit le `Namespace` de l'Owner (labels contractuels, AUCUNE
/// `ownerReference` : un objet namespacé ne peut pas posséder un objet
/// cluster-scopé).
///
/// `tenant` : valeur du label [`TENANT_LABEL`] du namespace d'application,
/// recopiée à l'identique ; `None` (label absent à la source) ⇒ le label
/// n'est pas posé, et l'apply SSA retire celui que ce controller aurait posé
/// antérieurement (`namespace.sdd`, `dsd/workspaces/observability.md#FR-11`).
///
/// # Errors
///
/// [`ControllerError::InvalidNamespaceName`] (`VNL-CTL-007`) si le nom calculé
/// n'est pas valide.
pub fn build_owner_namespace(
    owner: &Owner,
    app_namespace: &str,
    tenant: Option<&str>,
) -> Result<Namespace, ControllerError> {
    let name = owner_namespace_name(app_namespace, &owner.name_any())?;
    let mut labels = BTreeMap::new();
    labels.insert(OWNER_LABEL.to_string(), owner.name_any());
    labels.insert(APP_NAMESPACE_LABEL.to_string(), app_namespace.to_string());
    labels.insert(MANAGED_BY_LABEL.to_string(), MANAGED_BY.to_string());
    // Label de tenant : recopié à l'identique s'il est porté par le
    // namespace d'application ; absent à la source, il n'est pas posé — et
    // l'apply SSA (même field manager) retire celui que ce controller aurait
    // posé antérieurement.
    if let Some(tenant) = tenant {
        labels.insert(TENANT_LABEL.to_string(), tenant.to_string());
    }
    Ok(Namespace {
        metadata: ObjectMeta {
            name: Some(name),
            labels: Some(labels),
            // AUCUNE owner_reference : la CR Owner est namespacée, elle ne peut
            // pas posséder ce objet cluster-scopé (namespace.sdd).
            ..Default::default()
        },
        ..Default::default()
    })
}

/// Construit le `RoleBinding` déléguant à `app` le `ClusterRole`
/// [`APP_SCOPE_CLUSTER_ROLE`] dans le namespace de l'Owner : nom `vanyline-app`,
/// un seul sujet, le `ServiceAccount` d'application du namespace d'application.
#[must_use]
pub fn build_app_role_binding(
    owner_namespace: &str,
    app_service_account: &str,
    app_namespace: &str,
) -> RoleBinding {
    RoleBinding {
        metadata: ObjectMeta {
            name: Some(APP_ROLE_BINDING_NAME.to_string()),
            namespace: Some(owner_namespace.to_string()),
            ..Default::default()
        },
        role_ref: RoleRef {
            api_group: Some("rbac.authorization.k8s.io".to_string()),
            kind: "ClusterRole".to_string(),
            name: APP_SCOPE_CLUSTER_ROLE.to_string(),
        },
        subjects: Some(vec![Subject {
            kind: "ServiceAccount".to_string(),
            name: app_service_account.to_string(),
            namespace: Some(app_namespace.to_string()),
            ..Default::default()
        }]),
    }
}

/// Le namespace porte-t-il les labels de cet Owner (aux valeurs attendues) ?
fn owned_by(namespace: &Namespace, owner_name: &str, app_namespace: &str) -> bool {
    let labels = namespace.labels();
    labels.get(OWNER_LABEL).map(String::as_str) == Some(owner_name)
        && labels.get(APP_NAMESPACE_LABEL).map(String::as_str) == Some(app_namespace)
}

/// Décision pure d'`ensure_namespace` sur le `Namespace` existant (l'appel API
/// n'est que le transport) : `Ok(())` autorise le server-side apply (création
/// ou adoption idempotente) ; toute erreur interdit tout patch.
fn ensure_decision(
    existing: Option<&Namespace>,
    owner_name: &str,
    app_namespace: &str,
) -> Result<(), ControllerError> {
    match existing {
        None => Ok(()),
        Some(namespace) => {
            if !owned_by(namespace, owner_name, app_namespace) {
                // Jamais adopter, modifier ou supprimer un namespace qui ne
                // porte pas les labels de cet Owner (VNL-CTL-008).
                return Err(ControllerError::NamespaceCollision {
                    namespace: namespace.name_any(),
                    owner: owner_name.to_string(),
                });
            }
            if namespace.meta().deletion_timestamp.is_some() {
                // Terminating : ni création ni adoption, l'Owner est requeué
                // (VNL-CTL-009).
                return Err(ControllerError::NamespaceTerminating {
                    namespace: namespace.name_any(),
                });
            }
            Ok(())
        }
    }
}

/// Décision pure de `cleanup_namespace`.
#[derive(Debug, PartialEq, Eq)]
enum CleanupStep {
    /// Le namespace n'existe plus — le finalizer peut être retiré.
    Done,
    /// Le namespace existe, il faut émettre la suppression.
    Delete,
    /// Le namespace existe déjà en `Terminating` — attendre, sans re-patch.
    Wait,
}

/// Étape de suppression rendue par [`cleanup_namespace`].
#[derive(Debug, PartialEq, Eq)]
pub enum Cleanup {
    /// Le namespace n'existe plus.
    Done,
    /// Le namespace existe encore (en suppression) — l'Owner est requeué.
    Pending,
}

/// Décision pure de `cleanup_namespace` sur le `Namespace` existant : jamais de
/// suppression d'un namespace qui ne porte pas les labels de cet Owner.
fn cleanup_decision(
    existing: Option<&Namespace>,
    owner_name: &str,
    app_namespace: &str,
) -> Result<CleanupStep, ControllerError> {
    match existing {
        None => Ok(CleanupStep::Done),
        Some(namespace) => {
            if !owned_by(namespace, owner_name, app_namespace) {
                // Aucune suppression émise sur un namespace étranger
                // (VNL-CTL-008).
                return Err(ControllerError::NamespaceCollision {
                    namespace: namespace.name_any(),
                    owner: owner_name.to_string(),
                });
            }
            if namespace.meta().deletion_timestamp.is_some() {
                Ok(CleanupStep::Wait)
            } else {
                Ok(CleanupStep::Delete)
            }
        }
    }
}

/// Décision pure : le `RoleBinding` de l'app est-il dû, et lequel ? Créé
/// seulement si `spec.application_ref` résout une Application (le nom du SA de
/// l'app est celui de l'Application, `application.sdd`) ; sans Application
/// aucun droit n'est délégué.
fn app_role_binding_for(
    owner: &Owner,
    application_resolves: bool,
    owner_namespace: &str,
    app_namespace: &str,
) -> Option<RoleBinding> {
    match owner.spec.application_ref.as_deref() {
        Some(ref_name) if application_resolves => Some(build_app_role_binding(
            owner_namespace,
            &application_name(ref_name),
            app_namespace,
        )),
        _ => None,
    }
}

/// Extrait le namespace d'application du label [`APP_NAMESPACE_LABEL`] d'un
/// `Namespace` (partie pure d'`app_namespace_of`).
fn app_namespace_of_namespace(namespace: &Namespace) -> Result<String, ControllerError> {
    namespace
        .labels()
        .get(APP_NAMESPACE_LABEL)
        .cloned()
        .ok_or_else(|| ControllerError::NamespaceNotManaged {
            namespace: namespace.name_any(),
        })
}

/// Valeur du label [`TENANT_LABEL`] d'un `Namespace` (`Option` : absence ⇒
/// aucun label de tenant à recopier).
fn tenant_label_of(namespace: &Namespace) -> Option<String> {
    namespace.labels().get(TENANT_LABEL).cloned()
}

/// Étape rendue par [`service_monitor_step`] pour le `ServiceMonitor` d'un
/// namespace d'Owner.
#[derive(Debug, PartialEq, Eq)]
enum ServiceMonitorStep {
    /// Drapeau désactivé : aucun objet, rien d'appliqué.
    Disabled,
    /// L'objet a été appliqué.
    Applied,
    /// CRD `monitoring.coreos.com` absente : avertissement `VNL-CTL-022`, la
    /// réconciliation continue.
    CrdAbsent,
}

/// Avertissement émis quand la supervision est activée mais que la CRD de
/// collecte est absente (`VNL-CTL-022`, marqueur sans données — la
/// réconciliation continue, `namespace.sdd`).
const CRD_ABSENT_WARNING: &str = "VNL-CTL-022: ServiceMonitor CRD (monitoring.coreos.com) absente du cluster — objets de collecte ignorés";

/// Décision pure sur le `ServiceMonitor` du namespace d'Owner : le drapeau
/// commande-t-il un objet, et l'application a-t-elle réussi ou signalé une
/// CRD absente (404 de l'apiserver) ? Les autres erreurs d'apiserver sont
/// propagées, jamais avalées.
fn service_monitor_step(
    monitoring: bool,
    applied: Result<(), ControllerError>,
) -> Result<ServiceMonitorStep, ControllerError> {
    if !monitoring {
        // Drapeau retiré : aucun objet, rien d'appliqué — l'objet existant
        // éventuel est laissé en place.
        return Ok(ServiceMonitorStep::Disabled);
    }
    match applied {
        Ok(()) => Ok(ServiceMonitorStep::Applied),
        Err(err) if crd_absent(&err) => Ok(ServiceMonitorStep::CrdAbsent),
        Err(err) => Err(err),
    }
}

/// L'apiserver a rendu 404 pour la ressource de collecte : la CRD
/// `monitoring.coreos.com` est absente du cluster.
fn crd_absent(err: &ControllerError) -> bool {
    matches!(err, ControllerError::Kube(kube_err) if api_not_found(kube_err))
}

/// L'erreur kube est un `Status` d'apiserver en 404 (ressource inconnue ou
/// introuvable). Le code HTTP seul fait foi : `Status::is_not_found` ne
/// regarde que le champ `reason`, et l'apiserver rend 404 avec une `reason`
/// vide pour un type de ressource non enregistré (CRD absente).
fn api_not_found(err: &kube::Error) -> bool {
    matches!(err, kube::Error::Api(status) if status.code == 404)
}

/// Construit le `ServiceMonitor` (`monitoring.coreos.com/v1`) appliqué dans
/// chaque namespace d'Owner sous supervision : nom `vanyline-sandboxes`,
/// sélecteur sur le label des Services de métriques de sandbox (eux seuls),
/// endpoint port nommé `ops`, chemin `/metrics`.
#[must_use]
pub fn build_service_monitor(owner_namespace: &str) -> DynamicObject {
    DynamicObject {
        types: Some(TypeMeta {
            api_version: format!("{MONITORING_API_GROUP}/{MONITORING_API_VERSION}"),
            kind: SERVICE_MONITOR_KIND.to_string(),
        }),
        metadata: ObjectMeta {
            name: Some(SERVICE_MONITOR_NAME.to_string()),
            namespace: Some(owner_namespace.to_string()),
            ..Default::default()
        },
        data: serde_json::json!({
            "spec": {
                "selector": {
                    "matchLabels": {
                        METRICS_SERVICE_LABEL: METRICS_SERVICE_LABEL_VALUE,
                    },
                },
                "endpoints": [{ "port": OPS_PORT_NAME, "path": METRICS_PATH }],
            },
        }),
    }
}

/// Applique le `ServiceMonitor` du namespace d'Owner par server-side apply.
///
/// # Errors
///
/// [`ControllerError::Kube`] (`VNL-CTL-001`) sur erreur d'apiserver — dont le
/// 404 (CRD absente), que [`service_monitor_step`] convertit en avertissement
/// `VNL-CTL-022` sans bloquer la réconciliation.
async fn apply_service_monitor(
    client: &Client,
    owner_namespace: &str,
    pp: &PatchParams,
) -> Result<(), ControllerError> {
    let api_resource = ApiResource {
        group: MONITORING_API_GROUP.to_string(),
        version: MONITORING_API_VERSION.to_string(),
        api_version: format!("{MONITORING_API_GROUP}/{MONITORING_API_VERSION}"),
        kind: SERVICE_MONITOR_KIND.to_string(),
        plural: SERVICE_MONITOR_PLURAL.to_string(),
    };
    let monitors: Api<DynamicObject> =
        Api::namespaced_with(client.clone(), owner_namespace, &api_resource);
    monitors
        .patch(
            SERVICE_MONITOR_NAME,
            pp,
            &Patch::Apply(&build_service_monitor(owner_namespace)),
        )
        .await?;
    Ok(())
}

/// Cache processus `namespace → app_namespace` : le label est posé à la
/// création par ce controller et n'est plus modifié depuis.
fn app_namespace_cache() -> &'static Mutex<BTreeMap<String, String>> {
    static CACHE: OnceLock<Mutex<BTreeMap<String, String>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BTreeMap::new()))
}

/// Le namespace d'application d'un namespace d'Owner : la valeur du label
/// [`APP_NAMESPACE_LABEL`] du `Namespace` (mise en cache). Utilisée par
/// `project.rs` et `sandbox.rs`, dont les CR vivent dans le namespace de
/// l'Owner, pour retrouver la CR `Owner` et l'`Application` du namespace
/// d'application.
///
/// # Errors
///
/// [`ControllerError::NamespaceNotManaged`] (`VNL-CTL-010`) si le namespace est
/// dépourvu de ce label ; [`ControllerError::Kube`] (`VNL-CTL-001`) sur erreur
/// d'apiserver.
pub async fn app_namespace_of(client: &Client, namespace: &str) -> Result<String, ControllerError> {
    {
        let cache = app_namespace_cache()
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(app_namespace) = cache.get(namespace) {
            return Ok(app_namespace.clone());
        }
    }
    let namespaces: Api<Namespace> = Api::all(client.clone());
    let ns = namespaces.get(namespace).await?;
    let app_namespace = app_namespace_of_namespace(&ns)?;
    app_namespace_cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(namespace.to_string(), app_namespace.clone());
    Ok(app_namespace)
}

/// Garantit le Namespace de l'Owner (et le `RoleBinding` de l'app si
/// `application_ref` résout une Application) par server-side apply idempotent.
/// Sous supervision (`monitoring`), applique aussi le `ServiceMonitor` de
/// collecte dans le namespace d'Owner ; la lecture du label de tenant du
/// namespace d'application a lieu à chaque réconciliation.
///
/// # Errors
///
/// `VNL-CTL-007` (nom invalide, validé avant tout appel), `VNL-CTL-008`
/// (namespace étranger, aucun patch émis), `VNL-CTL-009` (`Terminating`),
/// `VNL-CTL-001` (erreurs d'apiserver — dont la lecture du namespace
/// d'application : une erreur est un requeue, jamais un retrait du label de
/// tenant ; la CRD de collecte absente n'est PAS une erreur : avertissement
/// `VNL-CTL-022`, la réconciliation continue).
pub async fn ensure_namespace(
    client: &Client,
    owner: &Owner,
    app_namespace: &str,
    monitoring: bool,
) -> Result<(), ControllerError> {
    // Validation du nom AVANT tout appel à l'apiserver (VNL-CTL-007).
    let owner_namespace = owner_namespace_name(app_namespace, &owner.name_any())?;
    let namespaces: Api<Namespace> = Api::all(client.clone());
    // Label de tenant : lu à chaque réconciliation sur le namespace
    // d'application ; un échec de lecture est une erreur (requeue), jamais
    // un retrait d'un label déjà posé.
    let tenant = tenant_label_of(&namespaces.get(app_namespace).await?);
    let existing = namespaces.get_opt(&owner_namespace).await?;
    // Décision pure : collision (VNL-CTL-008) ou Terminating (VNL-CTL-009) ⇒
    // aucun patch émis, le namespace existant reste intact.
    ensure_decision(existing.as_ref(), &owner.name_any(), app_namespace)?;
    let pp = PatchParams::apply(FIELD_MANAGER).force();
    // Le label de tenant n'est posé que s'il est présent à la source ; sinon
    // il n'est pas posé — et l'apply SSA (même field manager) retire celui
    // que ce controller aurait posé antérieurement.
    let ns = build_owner_namespace(owner, app_namespace, tenant.as_deref())?;
    namespaces
        .patch(&owner_namespace, &pp, &Patch::Apply(&ns))
        .await?;
    // RoleBinding de l'app : seulement si `application_ref` résout une
    // Application ; sans Application aucun droit n'est délégué.
    let application_resolves = match owner.spec.application_ref.as_deref() {
        Some(ref_name) => {
            let applications: Api<Application> = Api::namespaced(client.clone(), app_namespace);
            applications.get_opt(ref_name).await?.is_some()
        }
        None => false,
    };
    if let Some(role_binding) =
        app_role_binding_for(owner, application_resolves, &owner_namespace, app_namespace)
    {
        let role_bindings: Api<RoleBinding> = Api::namespaced(client.clone(), &owner_namespace);
        role_bindings
            .patch(APP_ROLE_BINDING_NAME, &pp, &Patch::Apply(&role_binding))
            .await?;
    }
    // ServiceMonitor sous supervision : drapeau désactivé ⇒ aucun objet ;
    // CRD absente (404) ⇒ avertissement VNL-CTL-022, la réconciliation
    // continue ; drapeau retiré après coup ⇒ l'objet existant est laissé en
    // place (aucune suppression d'ici).
    let applied = if monitoring {
        apply_service_monitor(client, &owner_namespace, &pp).await
    } else {
        Ok(())
    };
    match service_monitor_step(monitoring, applied)? {
        ServiceMonitorStep::CrdAbsent => tracing::warn!("{CRD_ABSENT_WARNING}"),
        ServiceMonitorStep::Applied | ServiceMonitorStep::Disabled => {}
    }
    Ok(())
}

/// Supprime le Namespace de l'Owner (s'il porte bien ses labels) et rend
/// [`Cleanup::Pending`] tant qu'il existe, [`Cleanup::Done`] quand il a disparu.
///
/// # Errors
///
/// `VNL-CTL-007` (nom invalide), `VNL-CTL-008` (namespace homonyme d'un autre
/// propriétaire — aucune suppression émise), `VNL-CTL-001` (apiserver).
pub async fn cleanup_namespace(
    client: &Client,
    owner: &Owner,
    app_namespace: &str,
) -> Result<Cleanup, ControllerError> {
    let owner_namespace = owner_namespace_name(app_namespace, &owner.name_any())?;
    let namespaces: Api<Namespace> = Api::all(client.clone());
    let existing = namespaces.get_opt(&owner_namespace).await?;
    match cleanup_decision(existing.as_ref(), &owner.name_any(), app_namespace)? {
        CleanupStep::Done => Ok(Cleanup::Done),
        CleanupStep::Wait => Ok(Cleanup::Pending),
        CleanupStep::Delete => {
            namespaces
                .delete(&owner_namespace, &kube::api::DeleteParams::default())
                .await?;
            Ok(Cleanup::Pending)
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use k8s_openapi::apimachinery::pkg::apis::meta::v1::Time;
    use std::sync::Arc;

    fn make_owner(name: &str, application_ref: Option<&str>) -> Owner {
        let mut owner = Owner::new(
            name,
            vanyline_crds::OwnerSpec {
                home_size: None,
                home_storage_class: None,
                home_access_mode: None,
                project_defaults: None,
                application_ref: application_ref.map(str::to_string),
                egress: Vec::new(),
            },
        );
        owner.meta_mut().namespace = Some("media-test".into());
        owner
    }

    fn make_namespace(name: &str, labels: &[(&str, &str)], deletion_timestamp: bool) -> Namespace {
        let mut ns = Namespace {
            metadata: ObjectMeta {
                name: Some(name.to_string()),
                ..Default::default()
            },
            ..Default::default()
        };
        if !labels.is_empty() {
            ns.metadata.labels = Some(
                labels
                    .iter()
                    .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                    .collect(),
            );
        }
        if deletion_timestamp {
            ns.metadata.deletion_timestamp = Some(Time(k8s_openapi::jiff::Timestamp::now()));
        }
        ns
    }

    fn owner_labels<'a>(owner: &'a str, app_ns: &'a str) -> Vec<(&'a str, &'a str)> {
        vec![(OWNER_LABEL, owner), (APP_NAMESPACE_LABEL, app_ns)]
    }

    // Scenario: nom_du_namespace
    #[test]
    fn nom_du_namespace() {
        assert_eq!(
            owner_namespace_name("media-test", "seb").unwrap(),
            "media-test-seb"
        );
    }

    // Scenario: nom_trop_long — InvalidNamespaceName (VNL-CTL-007), aucun appel
    // à l'apiserver (la validation est une fonction pure, appelée avant toute
    // décision d'appel par ensure/cleanup).
    #[test]
    fn nom_trop_long() {
        let err =
            owner_namespace_name(&"a".repeat(32), &"b".repeat(31)).expect_err("64 caractères > 63");
        assert!(
            matches!(err, ControllerError::InvalidNamespaceName { .. }),
            "variante attendue InvalidNamespaceName, obtenu {err:?}"
        );
        if let ControllerError::InvalidNamespaceName { name, .. } = &err {
            assert_eq!(name.len(), 64);
        }
        assert!(err.to_string().starts_with("VNL-CTL-007: "));
    }

    // Scenario: nom_invalide — majuscule ou `_` rejetés (VNL-CTL-007).
    #[test]
    fn nom_invalide() {
        let err =
            owner_namespace_name("media-Test", "seb").expect_err("majuscule interdite en DNS-1123");
        assert!(err.to_string().starts_with("VNL-CTL-007: "));
        assert!(owner_namespace_name("media-test", "se_b").is_err());
    }

    // Scenario: namespace_construit_avec_labels_sans_owner_reference
    #[test]
    fn namespace_construit_avec_labels_sans_owner_reference() {
        let owner = make_owner("seb", None);
        let ns = build_owner_namespace(&owner, "media-test", None).unwrap();
        assert_eq!(ns.metadata.name.as_deref(), Some("media-test-seb"));
        assert_eq!(ns.metadata.namespace, None, "objet cluster-scopé");
        let labels = ns.metadata.labels.as_ref().unwrap();
        assert_eq!(labels.get(OWNER_LABEL).map(String::as_str), Some("seb"));
        assert_eq!(
            labels.get(APP_NAMESPACE_LABEL).map(String::as_str),
            Some("media-test")
        );
        assert_eq!(
            labels.get(MANAGED_BY_LABEL).map(String::as_str),
            Some("vanyline-controller")
        );
        assert!(
            ns.metadata.owner_references.is_none(),
            "un objet namespacé ne peut pas posséder un objet cluster-scopé"
        );
    }

    // Scenario: role_binding_de_l_app
    #[test]
    fn role_binding_de_l_app() {
        let rb =
            build_app_role_binding("media-test-seb", "application-vanyline-test", "media-test");
        assert_eq!(rb.metadata.name.as_ref().unwrap(), "vanyline-app");
        assert_eq!(rb.metadata.namespace.as_deref(), Some("media-test-seb"));
        assert_eq!(rb.role_ref.kind, "ClusterRole");
        assert_eq!(rb.role_ref.name, APP_SCOPE_CLUSTER_ROLE);
        assert_eq!(
            rb.role_ref.api_group.as_deref(),
            Some("rbac.authorization.k8s.io")
        );
        let subjects = rb.subjects.as_ref().unwrap();
        assert_eq!(subjects.len(), 1, "un seul sujet");
        assert_eq!(subjects[0].kind, "ServiceAccount");
        assert_eq!(subjects[0].name, "application-vanyline-test");
        assert_eq!(
            subjects[0].namespace.as_deref(),
            Some("media-test"),
            "le SA de l'app vit dans le namespace d'application"
        );
    }

    // Scenario: pas_de_role_binding_sans_application — la décision est pure :
    // sans `application_ref`, aucun RoleBinding n'est dû, même si une
    // Application existe ; avec ref résolvant une Application, le RoleBinding
    // est construit sur le SA `application-<ref>` du namespace d'application.
    #[test]
    fn pas_de_role_binding_sans_application() {
        let owner = make_owner("seb", None);
        assert!(app_role_binding_for(&owner, true, "media-test-seb", "media-test").is_none());

        let owner_with_ref = make_owner("seb", Some("vanyline-test"));
        // L'application_ref ne résout pas (Application absente) : pas de RB.
        assert!(
            app_role_binding_for(&owner_with_ref, false, "media-test-seb", "media-test").is_none()
        );
        // Elle résout : RoleBinding sur le SA de l'Application.
        let rb = app_role_binding_for(&owner_with_ref, true, "media-test-seb", "media-test")
            .expect("application_ref résolvant une Application ⇒ RoleBinding");
        assert_eq!(rb.metadata.name.as_ref().unwrap(), APP_ROLE_BINDING_NAME);
        assert_eq!(rb.metadata.namespace.as_deref(), Some("media-test-seb"));
        let subjects = rb.subjects.as_ref().unwrap();
        assert_eq!(subjects[0].name, application_name("vanyline-test"));
        assert_eq!(subjects[0].namespace.as_deref(), Some("media-test"));
    }

    // Scenario: collision_avec_un_namespace_etranger — NamespaceCollision
    // (VNL-CTL-008), le namespace existant est intact (aucun patch : la
    // décision rend l'erreur AVANT tout appel d'apply).
    #[test]
    fn collision_avec_un_namespace_etranger() {
        let foreign = make_namespace("media-test-seb", &[("app", "quelqu-un-d-autre")], false);
        let err = ensure_decision(Some(&foreign), "seb", "media-test")
            .expect_err("namespace sans les labels de l'Owner ⇒ collision");
        assert!(err.to_string().starts_with("VNL-CTL-008: "));
        // Labels partiellement présents (owner mis, app-namespace faux) : idem.
        let half = make_namespace("media-test-seb", &[(OWNER_LABEL, "seb")], false);
        assert!(ensure_decision(Some(&half), "seb", "media-test").is_err());
        // Nom d'Owner visant le namespace d'un autre Owner : même refus.
        let other_owner = make_namespace(
            "media-test-seb",
            &owner_labels("alice", "media-test"),
            false,
        );
        assert!(ensure_decision(Some(&other_owner), "bob", "media-test").is_err());
    }

    // Scenario: adoption_d_un_namespace_a_nous — bons labels ⇒ décision Ok,
    // l'apply est idempotent (SSA), et absent ⇒ Ok aussi (création).
    #[test]
    fn adoption_d_un_namespace_a_nous() {
        let ours = make_namespace("media-test-seb", &owner_labels("seb", "media-test"), false);
        ensure_decision(Some(&ours), "seb", "media-test").expect("adoption Ok");
        ensure_decision(None, "seb", "media-test").expect("création Ok");
    }

    // Scenario: namespace_en_terminating — NamespaceTerminating (VNL-CTL-009),
    // l'Owner est requeué sans erreur fatale (error_policy : warn + 30 s).
    #[test]
    fn namespace_en_terminating() {
        let terminating =
            make_namespace("media-test-seb", &owner_labels("seb", "media-test"), true);
        let err = ensure_decision(Some(&terminating), "seb", "media-test")
            .expect_err("Terminating ⇒ ni création ni adoption");
        assert!(err.to_string().starts_with("VNL-CTL-009: "));
    }

    // Scenario: suppression_par_finalizer — la décision de cleanup est pure :
    // disparu ⇒ Done ; présent et à nous ⇒ Delete (le finalizer reste, l'appel
    // rend Pending) ; déjà Terminating ⇒ Wait sans re-suppression (Pending).
    #[test]
    fn suppression_par_finalizer() {
        let ours = make_namespace("media-test-seb", &owner_labels("seb", "media-test"), false);
        assert_eq!(
            cleanup_decision(Some(&ours), "seb", "media-test").unwrap(),
            CleanupStep::Delete
        );
        let terminating =
            make_namespace("media-test-seb", &owner_labels("seb", "media-test"), true);
        assert_eq!(
            cleanup_decision(Some(&terminating), "seb", "media-test").unwrap(),
            CleanupStep::Wait
        );
        assert_eq!(
            cleanup_decision(None, "seb", "media-test").unwrap(),
            CleanupStep::Done
        );
    }

    // Scenario: suppression_ne_touche_pas_un_namespace_etranger — aucune
    // suppression n'est émise, l'erreur VNL-CTL-008 est rendue.
    #[test]
    fn suppression_ne_touche_pas_un_namespace_etranger() {
        let foreign = make_namespace("media-test-seb", &[], false);
        let err = cleanup_decision(Some(&foreign), "seb", "media-test")
            .expect_err("le namespace d'un autre propriétaire n'est jamais supprimé");
        assert!(err.to_string().starts_with("VNL-CTL-008: "));
    }

    // Scenario: app_namespace_depuis_le_label
    #[test]
    fn app_namespace_depuis_le_label() {
        let ns = make_namespace("media-test-seb", &owner_labels("seb", "media-test"), false);
        assert_eq!(app_namespace_of_namespace(&ns).unwrap(), "media-test");
    }

    // Scenario: namespace_non_gere — NamespaceNotManaged (VNL-CTL-010).
    #[test]
    fn namespace_non_gere() {
        let ns = make_namespace("default", &[], false);
        let err =
            app_namespace_of_namespace(&ns).expect_err("un namespace non géré ne se résout pas");
        assert!(err.to_string().starts_with("VNL-CTL-010: "));
    }

    // Scenario: label_de_tenant_recopie — le label de tenant du namespace
    // d'application est recopié à l'identique sur le namespace d'Owner ;
    // absent à la source : non posé (et retiré s'il avait été posé par ce
    // controller — l'objet reconstruit sans le label, SSA .force()).
    #[test]
    fn label_de_tenant_recopie() {
        assert_eq!(
            TENANT_LABEL, "vynil.solidite.fr/tenant",
            "domaine de label épinglé (vynil, pas vanyline)"
        );

        let app_ns = make_namespace("media-test", &[(TENANT_LABEL, "home")], false);
        assert_eq!(
            tenant_label_of(&app_ns).as_deref(),
            Some("home"),
            "le label de tenant est lu à l'identique"
        );

        let owner = make_owner("seb", None);
        let ns = build_owner_namespace(&owner, "media-test", Some("home")).unwrap();
        let labels = ns.metadata.labels.as_ref().unwrap();
        assert_eq!(labels.get(TENANT_LABEL).map(String::as_str), Some("home"));

        // Namespace d'application sans le label : non lu, non posé.
        let app_ns_sans = make_namespace("media-test", &[], false);
        assert_eq!(tenant_label_of(&app_ns_sans), None);
        let ns = build_owner_namespace(&owner, "media-test", None).unwrap();
        let labels = ns.metadata.labels.as_ref().unwrap();
        assert!(
            !labels.contains_key(TENANT_LABEL),
            "label absent à la source ⇒ non posé (et retiré par SSA s'il avait été posé)"
        );
    }

    // Scenario: service_monitor_sous_drapeau — désactivée : aucun
    // ServiceMonitor ; activée : `vanyline-sandboxes` avec son sélecteur et
    // son endpoint ; activée sans la CRD : 404 de l'apiserver ⇒ avertissement
    // VNL-CTL-022 (marqueur sans données) et résultat Ok, la réconciliation
    // continue. Les autres erreurs d'apiserver sont propagées.
    #[test]
    fn service_monitor_sous_drapeau() {
        // Supervision désactivée ⇒ aucun ServiceMonitor, rien d'appliqué.
        assert_eq!(
            service_monitor_step(false, Ok(())).unwrap(),
            ServiceMonitorStep::Disabled
        );

        // Supervision activée ⇒ `vanyline-sandboxes`, sélecteur et endpoint.
        let monitor = build_service_monitor("media-test-seb");
        let types = monitor.types.as_ref().expect("champs de type");
        assert_eq!(types.api_version, "monitoring.coreos.com/v1");
        assert_eq!(types.kind, "ServiceMonitor");
        assert_eq!(monitor.metadata.name.as_deref(), Some("vanyline-sandboxes"));
        assert_eq!(
            monitor.metadata.namespace.as_deref(),
            Some("media-test-seb")
        );
        let spec = monitor.data.get("spec").expect("spec du ServiceMonitor");
        assert_eq!(
            spec.pointer("/selector/matchLabels/vanyline.solidite.fr~1metrics"),
            Some(&serde_json::json!("sandbox")),
            "sélecteur sur le label des Services de métriques de sandbox"
        );
        assert_eq!(
            spec.pointer("/endpoints/0"),
            Some(&serde_json::json!({ "port": "ops", "path": "/metrics" })),
            "endpoint : port nommé ops, chemin /metrics"
        );
        assert_eq!(
            service_monitor_step(true, Ok(())).unwrap(),
            ServiceMonitorStep::Applied
        );

        // Activée sur un cluster sans la CRD : 404 ⇒ avertissement
        // VNL-CTL-022 et Ok — la décision n'est pas une erreur.
        let crd_absent = ControllerError::Kube(kube::Error::Api(
            kube::core::Status {
                code: 404,
                message: "the server could not find the requested resource".to_string(),
                ..Default::default()
            }
            .boxed(),
        ));
        assert_eq!(
            service_monitor_step(true, Err(crd_absent)).unwrap(),
            ServiceMonitorStep::CrdAbsent
        );
        assert!(
            CRD_ABSENT_WARNING.starts_with("VNL-CTL-022"),
            "marqueur VNL-CTL-022 sans données"
        );

        // Autre erreur d'apiserver (403 interdit ici) : propagée, jamais avalée.
        let forbidden = ControllerError::Kube(kube::Error::Api(
            kube::core::Status {
                code: 403,
                ..Default::default()
            }
            .boxed(),
        ));
        assert!(matches!(
            service_monitor_step(true, Err(forbidden)),
            Err(ControllerError::Kube(_))
        ));
    }

    // Scenario: ensure_namespace_applique_tenant_et_service_monitor —
    // apiserver simulé (`kube::Client::new` sur `tower::service_fn`) : les
    // requêtes émises montrent la lecture du namespace d'application, le
    // label de tenant dans le namespace appliqué, et le patch du
    // ServiceMonitor dans le premier cas seulement ; un échec de lecture du
    // namespace d'application rend une erreur sans aucun patch.
    #[tokio::test]
    async fn ensure_namespace_applique_tenant_et_service_monitor() {
        let requests: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let client = fake_apiserver(requests.clone(), true);
        let owner = make_owner("seb", None);

        // Supervision activée : lecture du namespace d'application, label de
        // tenant recopié dans le namespace appliqué, ServiceMonitor patché.
        ensure_namespace(&client, &owner, "media-test", true)
            .await
            .expect("supervision activée : Ok");
        let recorded = requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        assert!(
            recorded
                .iter()
                .any(|r| r.starts_with("GET /api/v1/namespaces/media-test ")),
            "lecture du namespace d'application attendue : {recorded:?}"
        );
        let namespace_patch = recorded
            .iter()
            .find(|r| r.starts_with("PATCH /api/v1/namespaces/media-test-seb"))
            .expect("patch SSA du namespace d'Owner");
        let tenant_needle = format!(r#""{TENANT_LABEL}":"home""#);
        assert!(
            namespace_patch.contains(&tenant_needle),
            "label de tenant dans le namespace appliqué : {namespace_patch}"
        );
        assert!(
            recorded.iter().any(|r| r.starts_with(
                "PATCH /apis/monitoring.coreos.com/v1/namespaces/media-test-seb/servicemonitors/vanyline-sandboxes"
            )),
            "ServiceMonitor patché sous supervision : {recorded:?}"
        );

        // Supervision désactivée : la lecture du namespace d'application a
        // toujours lieu, mais aucun ServiceMonitor n'est patché.
        requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        ensure_namespace(&client, &owner, "media-test", false)
            .await
            .expect("supervision désactivée : Ok");
        let recorded = requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        assert!(
            !recorded.iter().any(|r| r.contains("/servicemonitors")),
            "aucun ServiceMonitor patché hors supervision : {recorded:?}"
        );

        // Échec de lecture du namespace d'application : erreur rendue, aucun
        // patch émis (jamais un retrait du label de tenant).
        let failed_requests: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let failed_client = fake_apiserver(failed_requests.clone(), false);
        let err = ensure_namespace(&failed_client, &owner, "media-test", true)
            .await
            .expect_err("échec de lecture du namespace d'application ⇒ erreur");
        assert!(
            matches!(err, ControllerError::Kube(_)),
            "erreur kube attendue, obtenu {err:?}"
        );
        let recorded = failed_requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        assert!(
            !recorded.iter().any(|r| r.starts_with("PATCH")),
            "aucun patch émis après l'échec de lecture : {recorded:?}"
        );
    }

    /// Apiserver simulé : enregistre chaque requête (`METHODE chemin corps`)
    /// et répond des objets JSON minimaux. `app_ns_ok: false` ⇒ la lecture
    /// du namespace d'application (`media-test`) rend une erreur 500.
    fn fake_apiserver(requests: Arc<Mutex<Vec<String>>>, app_ns_ok: bool) -> Client {
        let service = tower::service_fn(move |req: http::Request<kube::client::Body>| {
            let requests = requests.clone();
            async move {
                let (parts, body) = req.into_parts();
                let bytes = body.collect_bytes().await.unwrap_or_default();
                let path = parts.uri.path().to_string();
                requests
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(format!(
                        "{} {path} {}",
                        parts.method,
                        String::from_utf8_lossy(&bytes)
                    ));
                let response = if path == "/api/v1/namespaces/media-test" {
                    if app_ns_ok {
                        ok_response(&serde_json::json!({
                            "apiVersion": "v1",
                            "kind": "Namespace",
                            "metadata": {
                                "name": "media-test",
                                "labels": { TENANT_LABEL: "home" },
                            },
                        }))
                    } else {
                        error_response(500, "InternalError", "panne de l'apiserver simulé")
                    }
                } else if parts.method == http::Method::GET
                    && path == "/api/v1/namespaces/media-test-seb"
                {
                    error_response(404, "NotFound", "namespaces \"media-test-seb\" not found")
                } else {
                    ok_response(&serde_json::json!({
                        "apiVersion": "v1",
                        "kind": "Namespace",
                        "metadata": { "name": "media-test-seb" },
                    }))
                };
                Ok::<_, std::convert::Infallible>(response)
            }
        });
        Client::new(service, "media-test")
    }

    /// Réponse 200 au corps JSON donné.
    fn ok_response(body: &serde_json::Value) -> http::Response<kube::client::Body> {
        let bytes = serde_json::to_vec(body).expect("JSON sérialisable");
        http::Response::new(kube::client::Body::from(bytes))
    }

    /// Réponse d'erreur (corps `Status` kube) au code et à la reason donnés.
    fn error_response(
        code: u16,
        reason: &str,
        message: &str,
    ) -> http::Response<kube::client::Body> {
        let body = serde_json::json!({
            "kind": "Status",
            "apiVersion": "v1",
            "status": "Failure",
            "message": message,
            "reason": reason,
            "code": code,
        });
        let bytes = serde_json::to_vec(&body).expect("JSON sérialisable");
        http::Response::builder()
            .status(code)
            .body(kube::client::Body::from(bytes))
            .expect("réponse valide")
    }
}
