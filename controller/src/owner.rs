use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use k8s_openapi::api::batch::v1::{Job, JobSpec};
use k8s_openapi::api::core::v1::{
    Affinity, Container, EnvVar, PersistentVolumeClaim, PersistentVolumeClaimSpec,
    PersistentVolumeClaimVolumeSource, Pod, PodAffinity, PodAffinityTerm, PodSpec, PodTemplateSpec,
    ServiceAccount, Volume, VolumeMount, VolumeResourceRequirements, WeightedPodAffinityTerm,
};
use k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{Condition, Time};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{LabelSelector, LabelSelectorRequirement};
use kube::api::{Api, ListParams, ObjectMeta, Patch, PatchParams, PostParams};
use kube::runtime::controller::{Action, Controller};
use kube::{Client, Resource, ResourceExt};

use crate::error::ControllerError;
use crate::namespace::{self, OWNER_FINALIZER};
use vanyline_crds::{Owner, OwnerStatus, Project, Sandbox};

/// Field manager utilisé pour tous les server-side apply du controller.
pub const FIELD_MANAGER: &str = "vanyline-controller";
const DEFAULT_HOME_SIZE: &str = "1Gi";
const DEFAULT_HOME_ACCESS_MODE: &str = "ReadWriteMany";

/// Point de montage du PVC home (Owner) — sert de `$HOME` partout où il est monté
/// (Jobs git du Project, pod Sandbox).
pub const HOME_MOUNT_PATH: &str = "/home/vanyline";

/// Label porté par les pods sandbox (`sandbox.rs::build_sandbox_pod`) — cible de
/// l'affinité préférée du Job `home-init` (home RWO : préférer le nœud qui porte
/// déjà une sandbox de l'Owner).
const SANDBOX_POD_LABEL: &str = "vanyline.solidite.fr/sandbox";

/// Contexte unique du reconciler Owner.
pub struct Context {
    pub client: Client,
    /// Supervision Prometheus activée (`--monitoring` / `VNL_MONITORING`,
    /// amendement 0.2.0 de `main.sdd`) : true ⇒ le reconcileur Owner crée
    /// les objets de collecte (`ServiceMonitor`, `namespace.sdd`).
    pub monitoring: bool,
    /// Image sandbox utilisée pour le Job d'initialisation du home.
    pub sandbox_image: String,
}

/// Nom du PVC home créé par le controller (`owner-<name>-home`).
pub fn home_pvc_name(owner_name: &str) -> String {
    format!("owner-{owner_name}-home")
}

/// Nom du `ServiceAccount` de l'Owner — toujours `owner-<name>`.
pub fn service_account_name(owner_name: &str) -> String {
    format!("owner-{owner_name}")
}

/// Nom de PVC exposé au status — toujours le PVC home créé par le controller
/// (`existing_pvc` retiré, décision 2026-10-04).
pub fn effective_pvc_name(owner: &Owner) -> String {
    home_pvc_name(&owner.name_any())
}

/// Namespace d'application : celui de la CR Owner (repli défensif `"default"`
/// — la CRD étant namespaced, le watcher fournit toujours un namespace).
fn app_namespace_of_cr(owner: &Owner) -> String {
    owner.namespace().unwrap_or_else(|| "default".to_string())
}

/// Namespace de l'Owner calculé (`{app_namespace}-{owner}`). `None` seulement
/// si le nom est hors contrat (`VNL-CTL-007`) — branche inaccessible dans le
/// reconcile, qui valide le nom dans `ensure_namespace` AVANT d'appeler ces
/// constructeurs ; les constructeurs purs restent sans erreur (`owner.sdd`).
fn owner_namespace_of_cr(owner: &Owner) -> Option<String> {
    namespace::owner_namespace_name(&app_namespace_of_cr(owner), &owner.name_any()).ok()
}

/// Construit le PVC home de l'Owner — toujours créé par le controller dans le
/// namespace de l'Owner, sans `ownerReference` (inter-namespaces interdite ;
/// la suppression du namespace est le seul nettoyage).
pub fn build_home_pvc(owner: &Owner) -> PersistentVolumeClaim {
    let size = owner
        .spec
        .home_size
        .clone()
        .unwrap_or_else(|| DEFAULT_HOME_SIZE.to_string());
    let mut requests = BTreeMap::new();
    requests.insert("storage".to_string(), Quantity(size));

    PersistentVolumeClaim {
        metadata: ObjectMeta {
            name: Some(home_pvc_name(&owner.name_any())),
            namespace: owner_namespace_of_cr(owner),
            // AUCUNE owner_reference vers la CR Owner (cross-namespace
            // interdite) : la durée de vie du PVC est celle du namespace.
            ..Default::default()
        },
        spec: Some(PersistentVolumeClaimSpec {
            access_modes: Some(vec![
                owner
                    .spec
                    .home_access_mode
                    .clone()
                    .unwrap_or_else(|| DEFAULT_HOME_ACCESS_MODE.to_string()),
            ]),
            storage_class_name: owner.spec.home_storage_class.clone(),
            resources: Some(VolumeResourceRequirements {
                requests: Some(requests),
                ..Default::default()
            }),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// Construit le `ServiceAccount` de l'Owner — toujours créé par le controller,
/// dans le namespace de l'Owner, sans `ownerReference`. Pure identité
/// d'authentification (aucun droit RBAC ne lui est jamais attaché).
pub fn build_service_account(owner: &Owner) -> ServiceAccount {
    ServiceAccount {
        metadata: ObjectMeta {
            name: Some(service_account_name(&owner.name_any())),
            namespace: owner_namespace_of_cr(owner),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Status attendu une fois PVC et `ServiceAccount` en place : `namespace`
/// (celui de l'Owner, calculé — UN OWNER = UN NAMESPACE), `pvc_name`,
/// `service_account`, condition `Ready: True`.
pub fn compute_status(owner: &Owner) -> OwnerStatus {
    OwnerStatus {
        namespace: owner_namespace_of_cr(owner),
        pvc_name: Some(effective_pvc_name(owner)),
        service_account: Some(service_account_name(&owner.name_any())),
        // Écrite par la seule initialisation du home ; omise ici, donc préservée.
        ssh_public_key: None,
        conditions: vec![Condition {
            type_: "Ready".to_string(),
            status: "True".to_string(),
            reason: "Reconciled".to_string(),
            message: "PVC home et ServiceAccount en place".to_string(),
            last_transition_time: Time(k8s_openapi::jiff::Timestamp::now()),
            observed_generation: owner.meta().generation,
        }],
    }
}

fn home_init_job_name(owner_name: &str) -> String {
    format!("owner-{owner_name}-home-init")
}

fn build_home_init_job(owner: &Owner, sandbox_image: &str) -> Job {
    let owner_name = owner.name_any();
    let command = vec![
        "vanyline-maint".to_string(),
        "home-init".to_string(),
        "--home".to_string(),
        HOME_MOUNT_PATH.to_string(),
        "--comment".to_string(),
        format!("{owner_name}@vanyline"),
    ];
    let env = vec![EnvVar {
        name: "HOME".to_string(),
        value: Some(HOME_MOUNT_PATH.to_string()),
        ..Default::default()
    }];
    let volumes = vec![Volume {
        name: "home".to_string(),
        persistent_volume_claim: Some(PersistentVolumeClaimVolumeSource {
            claim_name: effective_pvc_name(owner),
            ..Default::default()
        }),
        ..Default::default()
    }];
    let mounts = vec![VolumeMount {
        name: "home".to_string(),
        mount_path: HOME_MOUNT_PATH.to_string(),
        ..Default::default()
    }];
    let mut labels = BTreeMap::new();
    labels.insert("vanyline.solidite.fr/owner".to_string(), owner_name.clone());

    Job {
        metadata: ObjectMeta {
            name: Some(home_init_job_name(&owner_name)),
            namespace: owner_namespace_of_cr(owner),
            // Le Job vit dans le namespace de l'Owner, pas dans celui de la CR :
            // aucune ownerReference inter-namespaces.
            ..Default::default()
        },
        spec: Some(JobSpec {
            backoff_limit: Some(3),
            ttl_seconds_after_finished: Some(3600),
            // Tâche owner.sdd 0.2.0 : borne du Job (un Job bloqué ne peut pas
            // survivre au-delà de 10 minutes).
            active_deadline_seconds: Some(600),
            template: PodTemplateSpec {
                metadata: Some(ObjectMeta {
                    labels: Some(labels),
                    ..Default::default()
                }),
                spec: Some(PodSpec {
                    containers: vec![Container {
                        name: "home-init".to_string(),
                        image: Some(sandbox_image.to_string()),
                        command: Some(command),
                        env: Some(env),
                        volume_mounts: Some(mounts),
                        ..Default::default()
                    }],
                    restart_policy: Some("Never".to_string()),
                    volumes: Some(volumes),
                    security_context: Some(crate::project::sandbox_security_context()),
                    // Tâche owner.sdd 0.2.0 : le SA `owner-<nom>` est une pure
                    // identité d'authentification — aucun droit RBAC, donc aucun
                    // jeton à monter dans ce pod.
                    automount_service_account_token: Some(false),
                    // Tâche owner.sdd 0.2.0 : le home est RWO — préférer le nœud
                    // qui porte déjà un pod sandbox (label posé par
                    // `sandbox.rs::build_sandbox_pod`) pour éviter un montage
                    // concurrent depuis un autre nœud. Affinité PRÉFÉRÉE : sans
                    // pod sandbox sur le cluster, le Job tourne quand même.
                    affinity: Some(Affinity {
                        pod_affinity: Some(PodAffinity {
                            preferred_during_scheduling_ignored_during_execution: Some(vec![
                                WeightedPodAffinityTerm {
                                    weight: 100,
                                    pod_affinity_term: PodAffinityTerm {
                                        label_selector: Some(LabelSelector {
                                            match_expressions: Some(vec![
                                                LabelSelectorRequirement {
                                                    key: SANDBOX_POD_LABEL.to_string(),
                                                    operator: "Exists".to_string(),
                                                    values: None,
                                                },
                                            ]),
                                            ..Default::default()
                                        }),
                                        topology_key: "kubernetes.io/hostname".to_string(),
                                        ..Default::default()
                                    },
                                },
                            ]),
                            ..Default::default()
                        }),
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
            },
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn ssh_public_key_from_pods(pods: &[Pod], job_name: &str) -> Option<String> {
    pods.iter()
        .filter(|pod| {
            pod.metadata
                .labels
                .as_ref()
                .and_then(|labels| labels.get("job-name"))
                .is_some_and(|label| label == job_name)
        })
        .filter_map(|pod| pod.status.as_ref())
        .flat_map(|status| status.container_statuses.iter().flatten())
        .find_map(|container| {
            let terminated = container.state.as_ref()?.terminated.as_ref()?;
            if terminated.exit_code != 0 {
                return None;
            }
            let message = terminated.message.as_deref()?.trim();
            (!message.is_empty()).then_some(message.to_string())
        })
}

fn has_ssh_public_key(owner: &Owner) -> bool {
    owner
        .status
        .as_ref()
        .and_then(|status| status.ssh_public_key.as_deref())
        .is_some_and(|key| !key.trim().is_empty())
}

fn home_init_requeue(job: Option<&Job>) -> Duration {
    let failed = job
        .and_then(|job| job.status.as_ref())
        .is_some_and(|status| {
            let terminal_failure = status.conditions.as_ref().is_some_and(|conditions| {
                conditions
                    .iter()
                    .any(|condition| condition.type_ == "Failed" && condition.status == "True")
            });
            let failed_pods_without_active = status.failed.unwrap_or(0) > 0
                && status.active.unwrap_or(0) == 0
                && status.succeeded.unwrap_or(0) == 0;
            terminal_failure || failed_pods_without_active
        });
    Duration::from_secs(if failed { 300 } else { 10 })
}

/// Initialise le home sans jamais bloquer le reste du reconcile Owner.
///
/// Le retour est le délai du prochain passage : `300 s` quand la clé est en
/// place (ou que le Job a échoué), `10 s` tant qu'il faut encore interroger le
/// Job ou ses Pods. Les erreurs Kubernetes sont journalisées et transformées en
/// nouveau passage, afin de laisser `Ready` et le bump egress intacts.
async fn reconcile_home_init(
    ctx: &Context,
    owners: &Api<Owner>,
    owner: &Owner,
    owner_ns: &str,
) -> Duration {
    if has_ssh_public_key(owner) {
        return Duration::from_mins(5);
    }

    let owner_name = owner.name_any();
    let job_name = home_init_job_name(&owner_name);
    let jobs: Api<Job> = Api::namespaced(ctx.client.clone(), owner_ns);
    let job = match jobs.get_opt(&job_name).await {
        Ok(job) => job,
        Err(error) => {
            tracing::warn!(%error, job = %job_name, "owner home-init get error");
            return Duration::from_secs(10);
        }
    };

    let Some(job) = job else {
        let job = build_home_init_job(owner, &ctx.sandbox_image);
        if let Err(error) = jobs.create(&PostParams::default(), &job).await {
            tracing::warn!(%error, job = %job_name, "owner home-init create error");
        }
        return Duration::from_secs(10);
    };

    let succeeded = job
        .status
        .as_ref()
        .and_then(|status| status.succeeded)
        .unwrap_or(0)
        > 0;
    if !succeeded {
        return home_init_requeue(Some(&job));
    }

    let pods: Api<Pod> = Api::namespaced(ctx.client.clone(), owner_ns);
    let pod_list = match pods
        .list(&ListParams::default().labels(&format!("job-name={job_name}")))
        .await
    {
        Ok(pods) => pods,
        Err(error) => {
            tracing::warn!(%error, job = %job_name, "owner home-init pod list error");
            return Duration::from_secs(10);
        }
    };
    let Some(public_key) = ssh_public_key_from_pods(&pod_list.items, &job_name) else {
        // Job réussi sans clé (clé protégée) : rien à espérer avant sa disparition.
        return Duration::from_mins(5);
    };

    // Merge patch dédié : les autres champs du status, dont Ready, ne sont pas
    // réécrits par cette initialisation.
    let patch = serde_json::json!({ "status": { "sshPublicKey": public_key } });
    match owners
        .patch_status(&owner_name, &PatchParams::default(), &Patch::Merge(&patch))
        .await
    {
        Ok(_) => Duration::from_mins(5),
        Err(error) => {
            tracing::warn!(%error, job = %job_name, "owner home-init status patch error");
            Duration::from_secs(10)
        }
    }
}

/// Reconciler kube-rs — ordre exact (`namespace.sdd`, `owner.sdd`) :
/// (0) finalizer posé AVANT toute création, puis `ensure_namespace` ;
/// (1) PVC home ; (2) `ServiceAccount` — les deux DANS le namespace de
/// l'Owner, sans `ownerReference` ; (3) status (`namespace`, `pvcName`,
/// `serviceAccount`) ; (4) bump egress ; (5) initialisation best-effort du home ;
/// (6) requeue selon l'état de l'initialisation.
/// Suppression : `cleanup_namespace` jusqu'à `Done`, le finalizer n'est
/// retiré qu'alors. Un Owner sans namespace créé n'est jamais `Ready`
/// (toute erreur aux étapes (1)–(3) abandonne les suivantes, sans status).
pub async fn reconcile(owner: Arc<Owner>, ctx: Arc<Context>) -> Result<Action, ControllerError> {
    let app_ns = app_namespace_of_cr(&owner);
    let owners: Api<Owner> = Api::namespaced(ctx.client.clone(), &app_ns);
    let name = owner.name_any();

    // Suppression de l'Owner : nettoyage du namespace, finalizer retiré
    // seulement à `Done` (jamais le namespace d'un autre propriétaire).
    if owner.meta().deletion_timestamp.is_some() {
        return match namespace::cleanup_namespace(&ctx.client, &owner, &app_ns).await? {
            namespace::Cleanup::Pending => Ok(Action::requeue(Duration::from_secs(30))),
            namespace::Cleanup::Done => {
                let remaining: Vec<String> = owner
                    .finalizers()
                    .to_vec()
                    .into_iter()
                    .filter(|f| f != OWNER_FINALIZER)
                    .collect();
                let patch = serde_json::json!({ "metadata": { "finalizers": remaining } });
                owners
                    .patch(&name, &PatchParams::default(), &Patch::Merge(&patch))
                    .await?;
                Ok(Action::await_change())
            }
        };
    }

    // (0) Finalizer posé AVANT de créer le namespace.
    if !owner
        .finalizers()
        .iter()
        .any(|f| f.as_str() == OWNER_FINALIZER)
    {
        let mut finalizers: Vec<String> = owner.finalizers().to_vec();
        finalizers.push(OWNER_FINALIZER.to_string());
        let patch = serde_json::json!({ "metadata": { "finalizers": finalizers } });
        owners
            .patch(&name, &PatchParams::default(), &Patch::Merge(&patch))
            .await?;
    }

    // (1) Namespace de l'Owner — et RoleBinding de l'app seulement si
    // `application_ref` résout une Application (namespace.sdd). Sous
    // supervision, le ServiceMonitor de collecte y est aussi appliqué.
    namespace::ensure_namespace(&ctx.client, &owner, &app_ns, ctx.monitoring).await?;
    let owner_ns = namespace::owner_namespace_name(&app_ns, &name)?;

    let pp = PatchParams::apply(FIELD_MANAGER).force();

    // (2) PVC home DANS le namespace de l'Owner.
    let pvc = build_home_pvc(&owner);
    let pvcs: Api<PersistentVolumeClaim> = Api::namespaced(ctx.client.clone(), &owner_ns);
    pvcs.patch(&home_pvc_name(&name), &pp, &Patch::Apply(&pvc))
        .await?;

    // (2) ServiceAccount DANS le namespace de l'Owner.
    let sas: Api<ServiceAccount> = Api::namespaced(ctx.client.clone(), &owner_ns);
    let sa = build_service_account(&owner);
    sas.patch(&service_account_name(&name), &pp, &Patch::Apply(&sa))
        .await?;

    // (3) Status (`namespace`, `pvcName`, `serviceAccount`, Ready).
    let status = compute_status(&owner);
    let patch = serde_json::json!({ "status": status });
    owners
        .patch_status(&name, &PatchParams::default(), &Patch::Merge(&patch))
        .await?;

    // (4) Bump inconditionnel, 2 sauts (Owner -> ses Projects -> leurs
    // Sandboxes) : force le reconcile immediat de toutes les Sandboxes de
    // cet Owner. Meme logique que project.rs::apply(), cf. design
    // ws13-sandbox-runtime section 2. Projects et Sandboxes vivent desormais
    // dans le namespace de l'Owner, plus dans celui de la CR.
    let projects: Api<Project> = Api::namespaced(ctx.client.clone(), &owner_ns);
    let project_names: Vec<String> = projects
        .list(&ListParams::default())
        .await?
        .into_iter()
        .filter(|p| p.spec.owner == name)
        .map(|p| p.name_any())
        .collect();

    if !project_names.is_empty() {
        let sandboxes: Api<Sandbox> = Api::namespaced(ctx.client.clone(), &owner_ns);
        let bump = serde_json::json!({
            "metadata": {
                "annotations": {
                    "vanyline.solidite.fr/egress-bump": k8s_openapi::jiff::Timestamp::now().to_string()
                }
            }
        });
        for sandbox in sandboxes.list(&ListParams::default()).await? {
            if project_names.contains(&sandbox.spec.project) {
                sandboxes
                    .patch(
                        &sandbox.name_any(),
                        &PatchParams::default(),
                        &Patch::Merge(&bump),
                    )
                    .await?;
            }
        }
    }

    // (5) Initialisation best-effort : une erreur ou un Job en échec ne change
    // ni le status Ready déjà écrit ni le bump egress.
    let home_init_delay =
        reconcile_home_init(ctx.as_ref(), &owners, owner.as_ref(), &owner_ns).await;

    // (6) Requeue : 10 s tant que la clé manque, 300 s après échec du Job ou
    // une fois la clé en place.
    Ok(Action::requeue(home_init_delay))
}

/// Politique d'erreur : requeue à 30s, quelle que soit l'erreur (pas de
/// distinction transitoire/fatale en v1 — le design prévoit un requeue exponentiel
/// ultérieur si nécessaire).
pub fn error_policy(_owner: Arc<Owner>, error: &ControllerError, _ctx: Arc<Context>) -> Action {
    tracing::warn!(%error, "owner reconcile error, requeue in 30s");
    Action::requeue(Duration::from_secs(30))
}

/// Construit le `Controller<Owner>` prêt à tourner (`.run(...)` reste à l'appelant
/// dans `main.rs`, qui pilote aussi l'arrêt).
pub fn build_controller(client: Client) -> Controller<Owner> {
    let owners: Api<Owner> = Api::all(client);
    Controller::new(owners, kube::runtime::watcher::Config::default())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use std::sync::{Mutex, PoisonError};

    fn make_owner(home_size: Option<String>, home_storage_class: Option<String>) -> Owner {
        let mut owner = Owner::new(
            "alice",
            vanyline_crds::OwnerSpec {
                home_size,
                home_storage_class,
                home_access_mode: None,
                project_defaults: None,
                application_ref: None,
                egress: Vec::new(),
            },
        );
        owner.meta_mut().namespace = Some("ns".into());
        owner.meta_mut().uid = Some("test-uid-alice".into());
        owner
    }

    #[test]
    fn home_pvc_name_and_sa_name() {
        assert_eq!(home_pvc_name("alice"), "owner-alice-home");
        assert_eq!(service_account_name("alice"), "owner-alice");
    }

    #[test]
    fn effective_pvc_name_generated() {
        let owner = make_owner(None, None);
        assert_eq!(effective_pvc_name(&owner), "owner-alice-home");
    }

    #[test]
    fn build_home_pvc_default_size() {
        let owner = make_owner(None, None);
        let pvc = build_home_pvc(&owner);
        assert_eq!(
            pvc.spec
                .as_ref()
                .unwrap()
                .resources
                .as_ref()
                .unwrap()
                .requests
                .as_ref()
                .unwrap()["storage"],
            Quantity("1Gi".into())
        );
        assert_eq!(
            pvc.spec.as_ref().unwrap().access_modes.as_ref().unwrap(),
            &["ReadWriteMany".to_string()]
        );
    }

    #[test]
    fn build_home_pvc_custom_access_mode() {
        let mut owner = make_owner(None, None);
        owner.spec.home_access_mode = Some("ReadWriteOnce".to_string());
        let pvc = build_home_pvc(&owner);
        assert_eq!(
            pvc.spec.as_ref().unwrap().access_modes.as_ref().unwrap(),
            &["ReadWriteOnce".to_string()]
        );
    }

    #[test]
    fn build_home_pvc_custom_size_and_class() {
        let owner = make_owner(Some("5Gi".into()), Some("cephfs".into()));
        let pvc = build_home_pvc(&owner);
        assert_eq!(
            pvc.spec
                .as_ref()
                .unwrap()
                .resources
                .as_ref()
                .unwrap()
                .requests
                .as_ref()
                .unwrap()["storage"],
            Quantity("5Gi".into())
        );
        assert_eq!(
            pvc.spec
                .as_ref()
                .unwrap()
                .storage_class_name
                .as_ref()
                .unwrap(),
            "cephfs"
        );
    }

    // Scenario owner.sdd: build_home_pvc_sans_owner_reference — le PVC vit dans
    // le namespace de l'Owner et disparaît avec lui (ownerReference
    // inter-namespaces interdite).
    #[test]
    fn build_home_pvc_sans_owner_reference() {
        let owner = make_owner(None, None);
        let pvc = build_home_pvc(&owner);
        assert!(
            pvc.metadata.owner_references.is_none(),
            "aucune ownerReference vers la CR Owner (inter-namespaces interdite)"
        );
    }

    // Scenario owner.sdd: build_home_pvc_metadata_champs_nus — contrat du
    // constructeur verrouillé champ par champ.
    #[test]
    fn build_home_pvc_metadata_champs_nus() {
        let owner = make_owner(None, None);
        let pvc = build_home_pvc(&owner);
        assert_eq!(pvc.metadata.name.as_deref(), Some("owner-alice-home"));
        assert_eq!(pvc.metadata.namespace.as_deref(), Some("ns-alice"));
        assert!(pvc.metadata.labels.is_none());
        assert!(pvc.metadata.annotations.is_none());
        assert!(pvc.metadata.finalizers.is_none());
        let spec = pvc.spec.as_ref().unwrap();
        assert_eq!(
            spec.access_modes.as_ref().unwrap(),
            &["ReadWriteMany".to_string()]
        );
        assert!(spec.storage_class_name.is_none());
        let resources = spec.resources.as_ref().unwrap();
        assert!(resources.limits.is_none());
        assert_eq!(
            resources.requests.as_ref().unwrap()["storage"],
            Quantity("1Gi".into())
        );
        assert!(spec.selector.is_none());
        assert!(spec.data_source.is_none());
        assert!(spec.volume_name.is_none());
        assert!(spec.volume_mode.is_none());
    }

    #[test]
    fn build_service_account_always_created() {
        let owner = make_owner(None, None);
        let sa = build_service_account(&owner);
        assert_eq!(sa.metadata.name, Some("owner-alice".to_string()));
    }

    // Scenario owner.sdd: build_service_account_champs_nus — le SA ne porte QUE
    // name + namespace (celui de l'Owner), spec par défaut, sans ownerReferences.
    #[test]
    fn build_service_account_champs_nus() {
        let owner = make_owner(None, None);
        let sa = build_service_account(&owner);
        assert_eq!(sa.metadata.name.as_deref(), Some("owner-alice"));
        assert_eq!(sa.metadata.namespace.as_deref(), Some("ns-alice"));
        assert!(sa.metadata.owner_references.is_none());
        assert!(sa.metadata.labels.is_none());
        assert!(sa.metadata.annotations.is_none());
        assert!(sa.secrets.is_none());
        assert!(sa.image_pull_secrets.is_none());
        assert!(sa.automount_service_account_token.is_none());
    }

    #[test]
    fn compute_status_ready() {
        let owner = make_owner(None, None);
        let status = compute_status(&owner);
        assert_eq!(status.pvc_name.as_ref().unwrap(), "owner-alice-home");
        assert_eq!(status.service_account.as_ref().unwrap(), "owner-alice");
        assert_eq!(
            status.namespace.as_deref(),
            Some("ns-alice"),
            "UN OWNER = UN NAMESPACE : le status porte le namespace calculé"
        );
        assert_eq!(status.conditions.len(), 1);
        assert_eq!(status.conditions[0].type_, "Ready");
        assert_eq!(status.conditions[0].status, "True");
    }

    #[test]
    fn compute_status_observed_generation_reprise() {
        let mut owner = make_owner(None, None);
        owner.meta_mut().generation = Some(7);
        let before = k8s_openapi::jiff::Timestamp::now();
        let first = compute_status(&owner);
        let second = compute_status(&owner);
        let ready = &first.conditions[0];
        assert_eq!(ready.observed_generation, Some(7));
        // horodatage frais : posé à l'appel, pas figé à une valeur antérieure
        assert!(ready.last_transition_time.0 >= before);
        assert!(second.conditions[0].last_transition_time.0 >= ready.last_transition_time.0);
    }

    #[test]
    fn compute_status_serialisation_merge_patch() {
        let mut owner = make_owner(None, None);
        // génération posée : sans elle, observedGeneration est omis (skip_serializing_if)
        owner.meta_mut().generation = Some(1);
        let status = compute_status(&owner);
        let value = serde_json::to_value(&status).expect("serialisation du status");
        let obj = value.as_object().expect("status en objet JSON");

        assert_eq!(
            obj.get("pvcName").and_then(|v| v.as_str()),
            Some("owner-alice-home")
        );
        assert_eq!(
            obj.get("serviceAccount").and_then(|v| v.as_str()),
            Some("owner-alice")
        );
        assert_eq!(
            obj.get("namespace").and_then(|v| v.as_str()),
            Some("ns-alice")
        );

        let conditions = obj
            .get("conditions")
            .and_then(|v| v.as_array())
            .expect("conditions en tableau");
        assert_eq!(conditions.len(), 1);
        let c = conditions[0].as_object().expect("condition en objet");
        for key in [
            "type",
            "status",
            "reason",
            "message",
            "lastTransitionTime",
            "observedGeneration",
        ] {
            assert!(c.contains_key(key), "condition sans clé {key}");
        }

        // enveloppe Merge : aucun null d'effacement dans le status produit
        let envelope = serde_json::json!({ "status": status });
        assert!(
            !envelope.to_string().contains("null"),
            "null d'effacement présent"
        );
    }

    fn pod_with_termination(job_name: &str, message: &str, exit_code: i32) -> Pod {
        let mut labels = BTreeMap::new();
        labels.insert("job-name".to_string(), job_name.to_string());
        Pod {
            metadata: ObjectMeta {
                labels: Some(labels),
                ..Default::default()
            },
            status: Some(k8s_openapi::api::core::v1::PodStatus {
                container_statuses: Some(vec![k8s_openapi::api::core::v1::ContainerStatus {
                    name: "home-init".to_string(),
                    state: Some(k8s_openapi::api::core::v1::ContainerState {
                        terminated: Some(k8s_openapi::api::core::v1::ContainerStateTerminated {
                            exit_code,
                            message: Some(message.to_string()),
                            ..Default::default()
                        }),
                        ..Default::default()
                    }),
                    ..Default::default()
                }]),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    // Scenario owner.sdd: initialisation du home une seule fois — manifeste du Job.
    #[test]
    fn home_init_job_manifest() {
        let owner = make_owner(None, None);
        let job = build_home_init_job(&owner, "registry.example/sandbox:test");
        assert_eq!(job.metadata.name.as_deref(), Some("owner-alice-home-init"));
        assert_eq!(job.metadata.namespace.as_deref(), Some("ns-alice"));
        assert!(job.metadata.owner_references.is_none());
        let spec = job.spec.as_ref().unwrap();
        assert_eq!(spec.ttl_seconds_after_finished, Some(3600));
        let pod_spec = spec.template.spec.as_ref().unwrap();
        assert_eq!(pod_spec.restart_policy.as_deref(), Some("Never"));
        assert_eq!(
            pod_spec.security_context,
            Some(crate::project::sandbox_security_context())
        );
        let container = pod_spec.containers.first().unwrap();
        assert_eq!(
            container.image.as_deref(),
            Some("registry.example/sandbox:test")
        );
        assert_eq!(
            container.command.as_ref().unwrap(),
            &vec![
                "vanyline-maint".to_string(),
                "home-init".to_string(),
                "--home".to_string(),
                "/home/vanyline".to_string(),
                "--comment".to_string(),
                "alice@vanyline".to_string(),
            ]
        );
        assert!(
            !container
                .command
                .as_ref()
                .unwrap()
                .iter()
                .any(|arg| arg == "sh" || arg == "-c")
        );
        let volumes = pod_spec.volumes.as_ref().unwrap();
        assert_eq!(volumes.len(), 1);
        assert_eq!(volumes[0].name, "home");
        assert_eq!(
            volumes[0]
                .persistent_volume_claim
                .as_ref()
                .unwrap()
                .claim_name,
            "owner-alice-home"
        );
        assert_eq!(
            container.volume_mounts.as_ref().unwrap()[0].mount_path,
            HOME_MOUNT_PATH
        );
    }

    // Scenario owner.sdd: initialisation du home une seule fois — lecture du message.
    #[test]
    fn initialisation_du_home_une_seule_fois() {
        let key = "ssh-ed25519 AAAAC3 alice@vanyline";
        let pods = vec![
            pod_with_termination("another-job", "ssh-ed25519 BAD other@vanyline", 0),
            pod_with_termination("owner-alice-home-init", key, 0),
        ];
        assert_eq!(
            ssh_public_key_from_pods(&pods, "owner-alice-home-init").as_deref(),
            Some(key)
        );
        assert_eq!(ssh_public_key_from_pods(&pods, "missing-job"), None);
        let empty = vec![pod_with_termination("owner-alice-home-init", " \n", 0)];
        assert_eq!(
            ssh_public_key_from_pods(&empty, "owner-alice-home-init"),
            None
        );
        let failed = vec![pod_with_termination("owner-alice-home-init", key, 1)];
        assert_eq!(
            ssh_public_key_from_pods(&failed, "owner-alice-home-init"),
            None
        );

        let mut owner = make_owner(None, None);
        assert!(!has_ssh_public_key(&owner));
        owner.status = Some(OwnerStatus {
            ssh_public_key: Some(key.to_string()),
            ..Default::default()
        });
        assert!(has_ssh_public_key(&owner));
        owner.status.as_mut().unwrap().ssh_public_key = Some(String::new());
        assert!(!has_ssh_public_key(&owner));
    }

    // Scenario owner.sdd: initialisation du home une seule fois — requeue d'un Job échoué.
    #[test]
    fn home_init_requeue_apres_echec() {
        assert_eq!(home_init_requeue(None), Duration::from_secs(10));
        assert_eq!(
            home_init_requeue(Some(&Job::default())),
            Duration::from_secs(10)
        );
        let job = Job {
            status: Some(k8s_openapi::api::batch::v1::JobStatus {
                conditions: Some(vec![k8s_openapi::api::batch::v1::JobCondition {
                    type_: "Failed".to_string(),
                    status: "True".to_string(),
                    ..Default::default()
                }]),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(home_init_requeue(Some(&job)), Duration::from_secs(300));
    }

    // Tâche owner.sdd 0.2.0 : le Job home-init porte `activeDeadlineSeconds: 600`,
    // `automountServiceAccountToken: false` et une affinité de pod PRÉFÉRÉE
    // (`kubernetes.io/hostname`) envers les pods portant le label
    // `vanyline.solidite.fr/sandbox` (home RWO — le label réellement posé sur les
    // pods sandbox par `sandbox.rs::build_sandbox_pod`).
    #[test]
    fn home_init_job_deadline_affinite_automount() {
        let owner = make_owner(None, None);
        let job = build_home_init_job(&owner, "registry.example/sandbox:test");
        let spec = job.spec.as_ref().unwrap();
        assert_eq!(
            spec.active_deadline_seconds,
            Some(600),
            "activeDeadlineSeconds: 600 attendu sur le Job home-init"
        );
        let pod_spec = spec.template.spec.as_ref().unwrap();
        assert_eq!(
            pod_spec.automount_service_account_token,
            Some(false),
            "automountServiceAccountToken: false attendu (le SA owner-<nom> est une pure identité)"
        );
        let affinity = pod_spec.affinity.as_ref().expect("affinité posée");
        let pod_affinity = affinity.pod_affinity.as_ref().expect("podAffinity");
        let preferred = pod_affinity
            .preferred_during_scheduling_ignored_during_execution
            .as_ref()
            .expect("affinité préférée (pas exigeante)");
        assert_eq!(preferred.len(), 1, "un seul terme préféré");
        let term = &preferred[0].pod_affinity_term;
        assert_eq!(term.topology_key, "kubernetes.io/hostname");
        let selector = term
            .label_selector
            .as_ref()
            .expect("sélecteur de pods sandbox");
        assert!(
            selector.match_labels.is_none(),
            "sélecteur par expressions uniquement (existence du label)"
        );
        let exprs = selector
            .match_expressions
            .as_ref()
            .expect("matchExpressions");
        assert_eq!(exprs.len(), 1);
        assert_eq!(exprs[0].key, "vanyline.solidite.fr/sandbox");
        assert_eq!(exprs[0].operator, "Exists");
        assert!(exprs[0].values.is_none());
    }

    // ── Apiserver simulé (Scenario `le_reconcile_cree_le_job_puis_publie_la_cle`) ──
    //
    // Même motif que `namespace.rs` : `kube::Client::new` sur `tower::service_fn`.
    // Ce test ÉCHOUE si l'appel à `reconcile_home_init` est retiré du
    // `reconcile` : ni création de Job, ni patch de statut portant `sshPublicKey`.

    const TEST_SSH_KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAATEST alice@vanyline";

    /// État piloté du Job home-init dans l'apiserver simulé.
    #[derive(Default)]
    struct HomeInitState {
        job_exists: bool,
        pod_key: Option<String>,
    }

    /// Réponse 200 au corps JSON donné.
    fn ok_json(body: &serde_json::Value) -> http::Response<kube::client::Body> {
        let bytes = serde_json::to_vec(body).expect("JSON sérialisable");
        http::Response::new(kube::client::Body::from(bytes))
    }

    /// Réponse d'erreur (corps `Status` kube) au code et à la reason donnés.
    fn error_json(code: u16, reason: &str, message: &str) -> http::Response<kube::client::Body> {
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

    /// Corps JSON du Job `owner-alice-home-init` (minimal, désérialisable) —
    /// `succeeded: true` pose `status.succeeded = 1`.
    fn home_init_job_body(succeeded: bool) -> serde_json::Value {
        let mut body = serde_json::json!({
            "apiVersion": "batch/v1",
            "kind": "Job",
            "metadata": { "name": "owner-alice-home-init", "namespace": "ns-alice" },
            "spec": {
                "template": { "spec": { "containers": [
                    { "name": "home-init", "image": "registry.example/sandbox:test" }
                ] } }
            },
        });
        if succeeded {
            body["status"] = serde_json::json!({ "succeeded": 1 });
        }
        body
    }

    /// Corps JSON du `PodList` du Job réussi : un pod terminé exit 0 dont le
    /// message de terminaison porte la clé (`None` ⇒ liste vide).
    fn home_init_pod_list_body(key: Option<&str>) -> serde_json::Value {
        let items = match key {
            Some(key) => serde_json::json!([{
                "metadata": {
                    "name": "home-init-pod",
                    "namespace": "ns-alice",
                    "labels": { "job-name": "owner-alice-home-init" },
                },
                "status": {
                    "containerStatuses": [{
                        "name": "home-init",
                        "state": { "terminated": { "exitCode": 0, "message": key } },
                    }],
                },
            }]),
            None => serde_json::json!([]),
        };
        serde_json::json!({
            "apiVersion": "v1",
            "kind": "PodList",
            "metadata": {},
            "items": items,
        })
    }

    /// Aiguillage de l'apiserver simulé : chaque chemin connu du reconcile Owner
    /// rend un objet JSON minimal désérialisable ; un chemin inattendu rend une
    /// erreur 500 (le test échoue bruyamment plutôt que silencieusement).
    fn route(
        path: &str,
        method: http::Method,
        state: &HomeInitState,
    ) -> http::Response<kube::client::Body> {
        let unexpected = format!("chemin inattendu : {method} {path}");
        match (method, path) {
            // ensure_namespace : label de tenant du namespace d'application,
            // namespace d'Owner absent (404), puis apply.
            (http::Method::GET, "/api/v1/namespaces/ns") => ok_json(&serde_json::json!({
                "apiVersion": "v1",
                "kind": "Namespace",
                "metadata": { "name": "ns" },
            })),
            (http::Method::GET, "/api/v1/namespaces/ns-alice") => {
                error_json(404, "NotFound", "namespaces \"ns-alice\" not found")
            }
            (http::Method::PATCH, "/api/v1/namespaces/ns-alice") => ok_json(&serde_json::json!({
                "apiVersion": "v1",
                "kind": "Namespace",
                "metadata": { "name": "ns-alice" },
            })),
            // PVC home et ServiceAccount (apply SSA).
            (
                http::Method::PATCH,
                "/api/v1/namespaces/ns-alice/persistentvolumeclaims/owner-alice-home",
            ) => ok_json(&serde_json::json!({
                "apiVersion": "v1",
                "kind": "PersistentVolumeClaim",
                "metadata": { "name": "owner-alice-home", "namespace": "ns-alice" },
            })),
            (http::Method::PATCH, "/api/v1/namespaces/ns-alice/serviceaccounts/owner-alice") => {
                ok_json(&serde_json::json!({
                    "apiVersion": "v1",
                    "kind": "ServiceAccount",
                    "metadata": { "name": "owner-alice", "namespace": "ns-alice" },
                }))
            }
            // Status de l'Owner (routine puis publication de la clé).
            (http::Method::PATCH, p) if p.ends_with("/owners/alice/status") => {
                ok_json(&serde_json::json!({
                    "apiVersion": "vanyline.solidite.fr/v1alpha1",
                    "kind": "Owner",
                    "metadata": { "name": "alice", "namespace": "ns" },
                    "spec": {},
                }))
            }
            // Bump egress : aucun Project ⇒ scan des Sandboxes court-circuité.
            (
                http::Method::GET,
                "/apis/vanyline.solidite.fr/v1alpha1/namespaces/ns-alice/projects",
            ) => ok_json(&serde_json::json!({
                "apiVersion": "vanyline.solidite.fr/v1alpha1",
                "kind": "ProjectList",
                "metadata": {},
                "items": [],
            })),
            // Job home-init : lecture puis création (état 1) ou lecture réussie (état 2).
            (
                http::Method::GET,
                "/apis/batch/v1/namespaces/ns-alice/jobs/owner-alice-home-init",
            ) => {
                if state.job_exists {
                    ok_json(&home_init_job_body(true))
                } else {
                    error_json(404, "NotFound", "jobs \"owner-alice-home-init\" not found")
                }
            }
            (http::Method::POST, "/apis/batch/v1/namespaces/ns-alice/jobs") => {
                ok_json(&home_init_job_body(false))
            }
            // Pods du Job réussi : le message de terminaison porte la clé.
            (http::Method::GET, "/api/v1/namespaces/ns-alice/pods") => {
                ok_json(&home_init_pod_list_body(state.pod_key.as_deref()))
            }
            _ => error_json(500, "InternalError", &unexpected),
        }
    }

    /// Apiserver simulé : enregistre chaque requête (`METHODE chemin corps`) et
    /// aiguille via [`route`].
    fn fake_owner_apiserver(
        requests: Arc<Mutex<Vec<String>>>,
        state: Arc<Mutex<HomeInitState>>,
    ) -> Client {
        let service = tower::service_fn(move |req: http::Request<kube::client::Body>| {
            let requests = requests.clone();
            let state = state.clone();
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
                let state = state.lock().unwrap_or_else(PoisonError::into_inner);
                let response = route(&path, parts.method, &state);
                Ok::<_, std::convert::Infallible>(response)
            }
        });
        Client::new(service, "ns")
    }

    // Scenario owner.sdd: le reconcile crée le Job puis publie la clé —
    // d'abord sans Job (création), puis avec un Job réussi et son Pod terminé
    // avec une clé en message (patch de statut portant `sshPublicKey`, sans
    // nouvelle création de Job).
    #[tokio::test]
    async fn le_reconcile_cree_le_job_puis_publie_la_cle() {
        let requests: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let state: Arc<Mutex<HomeInitState>> = Arc::new(Mutex::new(HomeInitState::default()));
        let ctx = Arc::new(Context {
            client: fake_owner_apiserver(requests.clone(), state.clone()),
            monitoring: false,
            sandbox_image: "registry.example/sandbox:test".to_string(),
        });
        let mut owner = make_owner(None, None);
        // Finalizer déjà posé : le test cible l'initialisation du home, pas le cadre.
        owner.meta_mut().finalizers = Some(vec![OWNER_FINALIZER.to_string()]);

        // État 1 : pas de Job — le reconcile doit le créer et requeue 10 s.
        let action = reconcile(Arc::new(owner.clone()), ctx.clone())
            .await
            .expect("reconcile réussi (état 1)");
        assert_eq!(
            action,
            Action::requeue(Duration::from_secs(10)),
            "requeue 10 s tant que la clé manque"
        );
        let recorded = requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        assert!(
            recorded
                .iter()
                .any(|r| r.starts_with("POST /apis/batch/v1/namespaces/ns-alice/jobs ")),
            "création du Job home-init attendue : {recorded:?}"
        );
        assert!(
            !recorded.iter().any(|r| r.contains("sshPublicKey")),
            "aucun sshPublicKey tant que le Job n'a pas réussi : {recorded:?}"
        );

        // État 2 : Job réussi, Pod terminé avec la clé en message.
        state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .job_exists = true;
        state.lock().unwrap_or_else(PoisonError::into_inner).pod_key =
            Some(TEST_SSH_KEY.to_string());
        requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();

        let action = reconcile(Arc::new(owner), ctx)
            .await
            .expect("reconcile réussi (état 2)");
        assert_eq!(
            action,
            Action::requeue(Duration::from_secs(300)),
            "requeue 300 s une fois la clé au statut"
        );
        let recorded = requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        assert!(
            recorded.iter().any(|r| {
                r.starts_with(
                    "PATCH /apis/vanyline.solidite.fr/v1alpha1/namespaces/ns/owners/alice/status",
                ) && r.contains("sshPublicKey")
                    && r.contains(TEST_SSH_KEY)
            }),
            "patch de statut portant sshPublicKey attendu : {recorded:?}"
        );
        assert!(
            !recorded
                .iter()
                .any(|r| r.starts_with("POST /apis/batch/v1/namespaces/ns-alice/jobs")),
            "aucune nouvelle création de Job : {recorded:?}"
        );
    }
}
