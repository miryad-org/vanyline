use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use k8s_openapi::api::batch::v1::{CronJob, CronJobSpec, Job, JobSpec};
use k8s_openapi::api::core::v1::{
    Affinity, Container, EnvVar, PersistentVolumeClaim, PersistentVolumeClaimSpec,
    PersistentVolumeClaimVolumeSource, PodAffinity, PodAffinityTerm, PodSecurityContext, PodSpec,
    PodTemplateSpec, ServiceAccount, Volume, VolumeMount, VolumeResourceRequirements,
};
use k8s_openapi::api::rbac::v1::{PolicyRule, Role, RoleBinding, RoleRef, Subject};
use k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{Condition, LabelSelector, ObjectMeta, Time};
use kube::api::{Api, ListParams, Patch, PatchParams, PostParams};
use kube::runtime::controller::{Action, Controller};
use kube::runtime::finalizer::{Event, finalizer};
use kube::{Client, Resource, ResourceExt};

use crate::error::ControllerError;
use crate::namespace;
use crate::owner;
use crate::owner::HOME_MOUNT_PATH;
use vanyline_crds::Project;
use vanyline_crds::{Owner, ProjectStatus, Sandbox};

/// Point de montage du PVC workspace dans les pods (Jobs et, plus tard, Sandbox).
#[allow(dead_code)]
pub const WORKSPACE_MOUNT_PATH: &str = "/workspace";
#[allow(dead_code)]
const DEFAULT_WORKSPACE_SIZE: &str = "10Gi";
#[allow(dead_code)]
const DEFAULT_WORKSPACE_ACCESS_MODE: &str = "ReadWriteOnce";

/// Nom du PVC workspace créé par le controller.
#[allow(dead_code)]
pub fn project_pvc_name(project_name: &str) -> String {
    format!("project-{project_name}")
}

/// Label porté par tout pod qui monte le PVC workspace — les jobs git de
/// `git_pod_template` et le Pod de sandbox (Must project.sdd « Co-localisation
/// sur le volume du workspace », Must sandbox.sdd « Co-localisation »). Valeur :
/// le nom du Project. Posé dans tous les modes d'accès ; seule l'affinité
/// ([`workspace_pod_affinity`]) dépend de `ReadWriteOnce`.
pub const WORKSPACE_LABEL: &str = "vanyline.solidite.fr/workspace";

/// `topologyKey` de l'affinité de co-localisation — par nœud (Must project.sdd
/// « Co-localisation sur le volume du workspace »).
const WORKSPACE_AFFINITY_TOPOLOGY_KEY: &str = "kubernetes.io/hostname";

/// Nom de PVC exposé au status — toujours le PVC créé par le controller
/// (`existing_pvc` retiré, décision 2026-10-04).
#[allow(dead_code)]
pub fn effective_pvc_name(project: &Project) -> String {
    project_pvc_name(&project.name_any())
}

/// Mode d'accès effectif du PVC workspace : lit `spec.accessModes` du PVC
/// (`ReadWriteOnce` présent ⇒ co-localisation obligatoire des pods qui le
/// montent — Must project.sdd « Co-localisation sur le volume du workspace »).
/// Résolu par l'appelant (les builders restent purs) : PVC absent ⇒ `false` ;
/// l'erreur de lecture est propagée — le reconciler Project la propage (requeue),
/// le cleanup loggue et retombe sur `false`.
pub async fn workspace_read_write_once(
    client: &Client,
    ns: &str,
    project: &Project,
) -> Result<bool, ControllerError> {
    let pvcs: Api<PersistentVolumeClaim> = Api::namespaced(client.clone(), ns);
    let pvc = pvcs.get_opt(&project_pvc_name(&project.name_any())).await?;
    Ok(pvc
        .and_then(|p| p.spec)
        .and_then(|s| s.access_modes)
        .is_some_and(|modes| modes.iter().any(|m| m == DEFAULT_WORKSPACE_ACCESS_MODE)))
}

/// `podAffinity` REQUISE sur le label du workspace, par nœud
/// (`topologyKey: kubernetes.io/hostname`), même namespace — la co-localisation
/// qui garantit qu'un job monte un volume `ReadWriteOnce` déjà monté par le Pod
/// de sandbox (Must project.sdd « Co-localisation sur le volume du workspace »).
/// Le premier pod se satisfait de lui-même (règle du scheduler, telle que
/// contractée par la spec).
pub fn workspace_pod_affinity(project_name: &str) -> Affinity {
    Affinity {
        pod_affinity: Some(PodAffinity {
            required_during_scheduling_ignored_during_execution: Some(vec![PodAffinityTerm {
                label_selector: Some(LabelSelector {
                    match_labels: Some(BTreeMap::from([(
                        WORKSPACE_LABEL.to_string(),
                        project_name.to_string(),
                    )])),
                    ..Default::default()
                }),
                topology_key: WORKSPACE_AFFINITY_TOPOLOGY_KEY.to_string(),
                ..Default::default()
            }]),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// Chemin (relatif à la racine du volume, donc à `WORKSPACE_MOUNT_PATH` une fois
/// monté) du clone bare du remote.
#[allow(dead_code)]
pub const fn bare_repo_path() -> &'static str {
    "repo.git"
}

/// Chemin (relatif) du worktree d'une sandbox donnée.
#[allow(dead_code)]
pub fn worktree_path(sandbox_name: &str) -> String {
    format!("worktrees/{sandbox_name}")
}

/// Nom du répertoire de cache pour un identifiant de `ProjectSpec.caches` donné.
/// La plupart des identifiants sont utilisés tels quels comme nom de répertoire ;
/// `"pnpm"` est le seul actuellement mappé (répertoire `pnpm-store`, convention de
/// la toolchain pnpm — cf. design § Layout des volumes). `"pip"` non plus n'est
/// pas mappé (répertoire `pip`, feature python-support — fallback `other`).
#[allow(dead_code)]
pub fn cache_dir_name(cache: &str) -> String {
    match cache {
        "pnpm" => "pnpm-store".to_string(),
        other => other.to_string(),
    }
}

/// Chemin (relatif) du répertoire de cache pour un identifiant donné.
#[allow(dead_code)]
pub fn cache_path(cache: &str) -> String {
    format!("cache/{}", cache_dir_name(cache))
}

/// Liste effective des caches à provisionner : `spec.caches` si fourni, sinon
/// `["cargo", "pnpm", "pip"]`.
#[allow(dead_code)]
pub fn effective_caches(project: &Project) -> Vec<String> {
    project
        .spec
        .caches
        .clone()
        .unwrap_or_else(|| vec!["cargo".to_string(), "pnpm".to_string(), "pip".to_string()])
}

/// `ownerReference` vers ce Project, pour la GC en cascade du PVC créé.
#[allow(dead_code)]
#[allow(clippy::expect_used)] // garanti par #[derive(CustomResource)] : apiVersion/kind toujours renseignes
fn owner_reference(
    project: &Project,
) -> k8s_openapi::apimachinery::pkg::apis::meta::v1::OwnerReference {
    project
        .controller_owner_ref(&())
        .expect("Project a apiVersion/kind renseignés par le derive CustomResource")
}

/// Nom commun des objets RBAC des Jobs de maintenance d'un Project :
/// `ServiceAccount`, Role et `RoleBinding` — `project-<name>-maint` (même patron
/// que `owner-<name>` / `application-<name>`).
#[allow(dead_code)]
pub fn maint_sa_name(project_name: &str) -> String {
    format!("project-{project_name}-maint")
}

/// `ServiceAccount` des Jobs git (init/fetch exécutent `detect`, qui patche
/// `Project.status` via l'API K8s). `ownerReference` vers le Project — la GC
/// en cascade nettoie SA/Role/RoleBinding à la suppression du Project.
#[allow(clippy::expect_used)] // garanti par #[derive(CustomResource)] : apiVersion/kind toujours renseignes
#[allow(dead_code)]
pub fn build_maint_service_account(project: &Project) -> ServiceAccount {
    ServiceAccount {
        metadata: ObjectMeta {
            name: Some(maint_sa_name(&project.name_any())),
            namespace: project.namespace(),
            owner_references: Some(vec![owner_reference(project)]),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// `Role` (namespaced) donnant aux Jobs de maintenance exactement le droit
/// utilisé par `vanyline-maint detect --project` : `patch` sur le status
/// subresource de CE Project (`resourceNames`), rien de plus. Sans
/// `resourceNames`, le SA dédié d'un Project pourrait patcher le status de
/// n'importe quel Project du même namespace — un namespace avec plusieurs
/// Projects (plusieurs dépôts pour un même Owner) le permettrait sinon.
#[allow(clippy::expect_used)] // garanti par #[derive(CustomResource)] : apiVersion/kind toujours renseignes
#[allow(dead_code)]
pub fn build_maint_role(project: &Project) -> Role {
    Role {
        metadata: ObjectMeta {
            name: Some(maint_sa_name(&project.name_any())),
            namespace: project.namespace(),
            owner_references: Some(vec![owner_reference(project)]),
            ..Default::default()
        },
        rules: Some(vec![PolicyRule {
            api_groups: Some(vec!["vanyline.solidite.fr".to_string()]),
            resources: Some(vec!["projects/status".to_string()]),
            resource_names: Some(vec![project.name_any()]),
            verbs: vec!["patch".to_string()],
            ..Default::default()
        }]),
    }
}

/// `RoleBinding` liant le `ServiceAccount` des Jobs au `Role` ci-dessus —
/// même nom (`project-<name>-maint`) pour les trois objets.
#[allow(clippy::expect_used)] // garanti par #[derive(CustomResource)] : apiVersion/kind toujours renseignes
#[allow(dead_code)]
pub fn build_maint_role_binding(project: &Project) -> RoleBinding {
    let name = maint_sa_name(&project.name_any());
    RoleBinding {
        metadata: ObjectMeta {
            name: Some(name.clone()),
            namespace: project.namespace(),
            owner_references: Some(vec![owner_reference(project)]),
            ..Default::default()
        },
        role_ref: RoleRef {
            api_group: Some("rbac.authorization.k8s.io".to_string()),
            kind: "Role".to_string(),
            name: name.clone(),
        },
        subjects: Some(vec![Subject {
            kind: "ServiceAccount".to_string(),
            name,
            namespace: project.namespace(),
            ..Default::default()
        }]),
    }
}

/// Construit le PVC workspace du Project — toujours créé par le controller
/// (mêmes règles que `owner::build_home_pvc`, `existing_pvc` retiré le
/// 2026-10-04).
#[allow(dead_code)]
///
/// `default_size`/`default_class`/`default_access_mode` sont les valeurs
/// `Owner.spec.project_defaults` résolues par l'appelant (le reconciler
/// Project ira chercher l'Owner — cette fonction reste pure et ne fait aucun
/// appel réseau). Priorité : `spec.storage_size`/`spec.storage_class`/
/// `spec.storage_access_mode` > défauts passés en paramètre >
/// `DEFAULT_WORKSPACE_SIZE` ("10Gi")/`DEFAULT_WORKSPACE_ACCESS_MODE`
/// ("`ReadWriteOnce`") ; pas de valeur de repli pour la storage class (`None`
/// => `StorageClass` par défaut du cluster).
pub fn build_workspace_pvc(
    project: &Project,
    default_size: Option<&str>,
    default_class: Option<&str>,
    default_access_mode: Option<&str>,
) -> PersistentVolumeClaim {
    let size = project
        .spec
        .storage_size
        .clone()
        .or_else(|| default_size.map(str::to_string))
        .unwrap_or_else(|| DEFAULT_WORKSPACE_SIZE.to_string());
    let class = project
        .spec
        .storage_class
        .clone()
        .or_else(|| default_class.map(str::to_string));
    let access_mode = project
        .spec
        .storage_access_mode
        .clone()
        .or_else(|| default_access_mode.map(str::to_string))
        .unwrap_or_else(|| DEFAULT_WORKSPACE_ACCESS_MODE.to_string());

    let mut requests = BTreeMap::new();
    requests.insert("storage".to_string(), Quantity(size));

    PersistentVolumeClaim {
        metadata: ObjectMeta {
            name: Some(project_pvc_name(&project.name_any())),
            namespace: project.namespace(),
            owner_references: Some(vec![owner_reference(project)]),
            ..Default::default()
        },
        spec: Some(PersistentVolumeClaimSpec {
            access_modes: Some(vec![access_mode]),
            storage_class_name: class,
            resources: Some(VolumeResourceRequirements {
                requests: Some(requests),
                ..Default::default()
            }),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// Context nécessaire pour les builders de Jobs git. Résolu par l'appelant (le reconciler Project
/// ira chercher l'image sandbox par défaut du controller, éventuellement surchargée).
#[allow(dead_code)]
pub struct ProjectJobContext {
    /// Image utilisée par tous les Jobs git (elle contient git — c'est l'image sandbox).
    pub sandbox_image: String,
    /// Nom du PVC home de l'Owner du Project (résolu par l'appelant depuis `owner::effective_pvc_name`).
    pub owner_pvc_name: String,
    /// Le PVC workspace est en `ReadWriteOnce` : le mode d'accès effectif est lu
    /// par l'appelant sur `spec.accessModes` du PVC (`workspace_read_write_once`) —
    /// les builders restent purs. En `ReadWriteOnce`, tout pod qui monte le
    /// workspace co-localise (affinité requise par nœud) ; sinon, label seul.
    /// Must project.sdd « Co-localisation sur le volume du workspace ».
    pub workspace_rwo: bool,
}

#[allow(dead_code)]
pub fn init_job_name(project_name: &str) -> String {
    format!("project-{project_name}-init")
}

#[allow(dead_code)]
pub fn fetch_cronjob_name(project_name: &str) -> String {
    format!("project-{project_name}-fetch")
}

#[allow(dead_code)]
pub fn purge_job_name(project_name: &str) -> String {
    format!("project-{project_name}-purge")
}

/// `schedule` de `CronJob` pour `spec.fetch_interval` (défaut `"1h"`) — cf. note `@every` dans le contexte de cette tâche.
#[allow(dead_code)]
pub fn fetch_schedule(project: &Project) -> String {
    let interval = project
        .spec
        .fetch_interval
        .clone()
        .unwrap_or_else(|| "1h".to_string());
    format!("@every {interval}")
}

/// UID/GID non-root partagé par tous les workloads utilisant l'image sandbox
/// (pod sandbox long-running + Jobs `vanyline-maint` : init/fetch/purge/
/// checkout/remove) — ni le terminal utilisateur ni le tool shell MCP ne
/// doivent tourner root. `fs_group` aligne la propriété des PVC déjà montés
/// en écriture (home/workspace) sur ce même GID au montage (mécanisme K8s
/// standard, cf. `fsGroupPolicy` du CSI driver).
pub const SANDBOX_UID: i64 = 1000;

pub fn sandbox_security_context() -> PodSecurityContext {
    PodSecurityContext {
        run_as_user: Some(SANDBOX_UID),
        run_as_group: Some(SANDBOX_UID),
        run_as_non_root: Some(true),
        fs_group: Some(SANDBOX_UID),
        // Scenario project.sdd `les droits du home ne sont pas élargis à chaque
        // montage` : sans OnRootMismatch, le kubelet ajoute g+rw à chaque montage
        // et ssh refuse la clé privée du home.
        fs_group_change_policy: Some("OnRootMismatch".to_string()),
        ..Default::default()
    }
}

/// Construit le `PodTemplateSpec` commun aux Jobs git. `init_command` :
/// si `Some`, un initContainer nommé `"git"` l'exécute AVANT le container
/// principal nommé `"detect"` qui exécute `command` (argv direct, jamais de
/// shell) — c'est le mécanisme qui garantit `detect` après `init`/`fetch`.
/// Si `None`, un seul container nommé `"git"` exécute `command` (comportement
/// actuel, ex: `purge`). `service_account_name` : posé sur `PodSpec` quand le
/// job appelle l'API K8s (`detect`). Les env (HOME, `GIT_SSH_COMMAND`) et les
/// volumeMounts sont appliqués aux deux containers (init et principal).
// Must project.sdd « Co-localisation sur le volume du workspace » : label,
// affinité, volumes, env et containers des jobs git sont contractés en un seul
// endroit (tous les jobs partagent ce template) — la scinder diluerait le motif
// unique du builder (cf. `build_sandbox_pod`, même motif).
#[allow(clippy::too_many_lines)]
#[allow(dead_code)]
pub fn git_pod_template(
    project: &Project,
    ctx: &ProjectJobContext,
    init_command: Option<Vec<String>>,
    command: Vec<String>,
    service_account_name: Option<&str>,
) -> PodTemplateSpec {
    let volumes = vec![
        Volume {
            name: "workspace".to_string(),
            persistent_volume_claim: Some(PersistentVolumeClaimVolumeSource {
                claim_name: effective_pvc_name(project),
                ..Default::default()
            }),
            ..Default::default()
        },
        Volume {
            name: "home".to_string(),
            persistent_volume_claim: Some(PersistentVolumeClaimVolumeSource {
                claim_name: ctx.owner_pvc_name.clone(),
                ..Default::default()
            }),
            ..Default::default()
        },
    ];
    let mounts = vec![
        VolumeMount {
            name: "workspace".to_string(),
            mount_path: WORKSPACE_MOUNT_PATH.to_string(),
            sub_path: None,
            ..Default::default()
        },
        VolumeMount {
            name: "home".to_string(),
            mount_path: HOME_MOUNT_PATH.to_string(),
            ..Default::default()
        },
    ];
    let mut env = vec![EnvVar {
        name: "HOME".to_string(),
        value: Some(HOME_MOUNT_PATH.to_string()),
        ..Default::default()
    }];

    // SSH key in the Owner home PVC — unconditional (works for HTTPS remotes,
    // inopérant pour un remote SSH tant que la clé n'existe pas).
    env.push(EnvVar {
        name: "GIT_SSH_COMMAND".to_string(),
        value: Some(
            "ssh -i /home/vanyline/.ssh/id_ed25519 -o StrictHostKeyChecking=accept-new".to_string(),
        ),
        ..Default::default()
    });

    let mut labels = BTreeMap::new();
    labels.insert(
        "vanyline.solidite.fr/project".to_string(),
        project.name_any(),
    );
    // Co-localisation (Must project.sdd « Co-localisation sur le volume du
    // workspace ») : le label du workspace est posé dans tous les modes
    // d'accès ; l'affinité REQUISE par nœud n'est ajoutée que lorsque le PVC
    // workspace est `ReadWriteOnce` (sinon le job monterait un volume que
    // aucun nœud distant ne peut partager).
    labels.insert(WORKSPACE_LABEL.to_string(), project.name_any());

    let (init_containers, containers) = if let Some(init) = init_command {
        let init_env = env.clone();
        let init_mounts = mounts.clone();

        (
            Some(vec![Container {
                name: "git".to_string(),
                image: Some(ctx.sandbox_image.clone()),
                command: Some(init),
                env: Some(init_env),
                volume_mounts: Some(init_mounts),
                ..Default::default()
            }]),
            vec![Container {
                name: "detect".to_string(),
                image: Some(ctx.sandbox_image.clone()),
                command: Some(command),
                env: Some(env),
                volume_mounts: Some(mounts),
                ..Default::default()
            }],
        )
    } else {
        (
            None,
            vec![Container {
                name: "git".to_string(),
                image: Some(ctx.sandbox_image.clone()),
                command: Some(command),
                env: Some(env),
                volume_mounts: Some(mounts),
                ..Default::default()
            }],
        )
    };

    PodTemplateSpec {
        metadata: Some(ObjectMeta {
            labels: Some(labels),
            ..Default::default()
        }),
        spec: Some(PodSpec {
            init_containers,
            containers,
            restart_policy: Some("Never".to_string()),
            volumes: Some(volumes),
            security_context: Some(sandbox_security_context()),
            service_account_name: service_account_name.map(str::to_string),
            affinity: ctx
                .workspace_rwo
                .then(|| workspace_pod_affinity(&project.name_any())),
            ..Default::default()
        }),
    }
}

/// Job une fois : clone bare le remote (initContainer git) puis lance
/// `detect --project` (container detect) qui patche `Project.status`.
#[allow(dead_code)]
#[allow(clippy::expect_used)] // garanti par #[derive(CustomResource)] : apiVersion/kind toujours renseignes
pub fn build_init_job(project: &Project, ctx: &ProjectJobContext) -> Job {
    let mut init_command = vec![
        "vanyline-maint".to_string(),
        "init".to_string(),
        "--repo".to_string(),
        project.spec.repo_url.clone(),
        "--workspace".to_string(),
        WORKSPACE_MOUNT_PATH.to_string(),
    ];
    for cache in effective_caches(project) {
        init_command.push("--cache".to_string());
        init_command.push(cache);
    }
    let detect_command = vec![
        "vanyline-maint".to_string(),
        "detect".to_string(),
        "--workspace".to_string(),
        WORKSPACE_MOUNT_PATH.to_string(),
        "--project".to_string(),
        project.name_any(),
    ];
    Job {
        metadata: ObjectMeta {
            name: Some(init_job_name(&project.name_any())),
            namespace: project.namespace(),
            owner_references: Some(vec![
                project
                    .controller_owner_ref(&())
                    .expect("Project a apiVersion/kind"),
            ]),
            ..Default::default()
        },
        spec: Some(JobSpec {
            backoff_limit: Some(3),
            ttl_seconds_after_finished: Some(3600),
            template: git_pod_template(
                project,
                ctx,
                Some(init_command),
                detect_command,
                Some(&maint_sa_name(&project.name_any())),
            ),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// `CronJob` périodique : `git fetch --prune` (initContainer git) puis
/// `detect --project` (container detect) pour rafraîchir la détection.
#[allow(dead_code)]
#[allow(clippy::expect_used)] // garanti par #[derive(CustomResource)] : apiVersion/kind toujours renseignes
pub fn build_fetch_cronjob(project: &Project, ctx: &ProjectJobContext) -> CronJob {
    // 0.2.0 (changement d'URL du dépôt, project.sdd Must) : `--repo` après
    // `--workspace` — le fetch réaligne `remote.origin.url` du bare
    // (vanyline-maint fetch --repo), donc repoUrl est modifiable après clone.
    let init_command = vec![
        "vanyline-maint".to_string(),
        "fetch".to_string(),
        "--workspace".to_string(),
        WORKSPACE_MOUNT_PATH.to_string(),
        "--repo".to_string(),
        project.spec.repo_url.clone(),
    ];
    let detect_command = vec![
        "vanyline-maint".to_string(),
        "detect".to_string(),
        "--workspace".to_string(),
        WORKSPACE_MOUNT_PATH.to_string(),
        "--project".to_string(),
        project.name_any(),
    ];

    CronJob {
        metadata: ObjectMeta {
            name: Some(fetch_cronjob_name(&project.name_any())),
            namespace: project.namespace(),
            owner_references: Some(vec![
                project
                    .controller_owner_ref(&())
                    .expect("Project a apiVersion/kind"),
            ]),
            ..Default::default()
        },
        spec: CronJobSpec {
            schedule: fetch_schedule(project),
            job_template: k8s_openapi::api::batch::v1::JobTemplateSpec {
                metadata: None,
                spec: Some(JobSpec {
                    backoff_limit: Some(3),
                    ttl_seconds_after_finished: Some(3600),
                    template: git_pod_template(
                        project,
                        ctx,
                        Some(init_command),
                        detect_command,
                        Some(&maint_sa_name(&project.name_any())),
                    ),
                    ..Default::default()
                }),
            },
            ..Default::default()
        },
        status: None,
    }
}

/// URL portée par l'argv `fetch` d'un `CronJob` de fetch (paire `--repo`), si
/// présente — `None` pour un `CronJob` créé avant 0.2.0 (sans `--repo`) ou
/// sans initContainer. Utilisée par [`apply`] pour détecter un changement de
/// `spec.repoUrl` (Scenario « changer l'URL prend effet tout de suite »).
fn fetch_cronjob_repo_url(cronjob: &CronJob) -> Option<&str> {
    let pod_spec = cronjob
        .spec
        .job_template
        .spec
        .as_ref()?
        .template
        .spec
        .as_ref()?;
    let command = pod_spec
        .init_containers
        .as_ref()?
        .first()
        .and_then(|init| init.command.as_ref())?;
    let position = command.iter().position(|arg| arg == "--repo")?;
    command.get(position.saturating_add(1)).map(String::as_str)
}

/// Nom du Job de fetch immédiat `project-<name>-seturl-<generation>` — partagé
/// entre [`build_seturl_job`] (création) et [`apply`] (relecture de son état
/// pour la condition `RepoUrlApplied`, Must project.sdd « Échec du
/// changement d'URL »).
fn seturl_job_name(project: &Project) -> String {
    format!(
        "project-{}-seturl-{}",
        project.name_any(),
        project.meta().generation.unwrap_or_default()
    )
}

/// Job de fetch immédiat `project-<name>-seturl-<generation>` (0.2.0,
/// project.sdd Must « changement d'URL du dépôt ») : reprend le gabarit du
/// nouveau `CronJob` de fetch (fetch avec `--repo` + detect, `backoffLimit` 3,
/// TTL 3600) pour que le changement d'URL prenne effet sans attendre la
/// période. Créé une fois par génération par [`apply`] (déjà existant toléré).
fn build_seturl_job(project: &Project, ctx: &ProjectJobContext) -> Job {
    let cronjob = build_fetch_cronjob(project, ctx);
    let owner_references = cronjob.metadata.owner_references;
    let job_spec = cronjob.spec.job_template.spec.unwrap_or_default();
    Job {
        metadata: ObjectMeta {
            name: Some(seturl_job_name(project)),
            namespace: project.namespace(),
            owner_references,
            ..Default::default()
        },
        spec: Some(job_spec),
        ..Default::default()
    }
}

/// Job de purge : supprime `repo.git`, `worktrees` et `cache` sous le point de
/// montage. Invoqué par le finalizer du reconciler Project (tâche 05) avant
/// suppression d'un PVC créé par le controller — sûr aussi pour un PVC référencé
/// grâce au `subPath` (voir note de contexte).
#[allow(dead_code)]
#[allow(clippy::expect_used)] // garanti par #[derive(CustomResource)] : apiVersion/kind toujours renseignes
pub fn build_purge_job(project: &Project, ctx: &ProjectJobContext) -> Job {
    let command = vec![
        "vanyline-maint".to_string(),
        "purge".to_string(),
        "--workspace".to_string(),
        WORKSPACE_MOUNT_PATH.to_string(),
    ];

    Job {
        metadata: ObjectMeta {
            name: Some(purge_job_name(&project.name_any())),
            namespace: project.namespace(),
            owner_references: Some(vec![
                project
                    .controller_owner_ref(&())
                    .expect("Project a apiVersion/kind"),
            ]),
            ..Default::default()
        },
        spec: Some(JobSpec {
            backoff_limit: Some(3),
            ttl_seconds_after_finished: Some(3600),
            template: git_pod_template(project, ctx, None, command, None),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// Identifiant finalizer (tâche 05).
const FINALIZER: &str = "vanyline.solidite.fr/project-cleanup";

/// Contexte client Kubernetes + image sandbox par défaut.
pub struct Context {
    pub client: Client,
    /// Image sandbox par défaut pour tous les Jobs git (contient git). Résolu au
    /// démarrage du controller (`main.rs`) depuis l'env `SANDBOX_IMAGE`.
    pub sandbox_image: String,
}

/// Le Job a-t-il échoué définitivement — condition `Failed`/`True` posée par
/// le contrôleur Job (backoffLimit dépassé) ou Pods échoués sans Pod actif ni
/// réussi ? Même détection que `owner::home_init_requeue`.
fn job_failed_definitively(job: &Job) -> bool {
    job.status.as_ref().is_some_and(|status| {
        let terminal_failure = status.conditions.as_ref().is_some_and(|conditions| {
            conditions
                .iter()
                .any(|condition| condition.type_ == "Failed" && condition.status == "True")
        });
        let failed_pods_without_active = status.failed.unwrap_or(0) > 0
            && status.active.unwrap_or(0) == 0
            && status.succeeded.unwrap_or(0) == 0;
        terminal_failure || failed_pods_without_active
    })
}

/// Condition `RepoUrlApplied` d'après le Job seturl de la génération
/// courante (project.sdd Must « Échec du changement d'URL », 0.2.0) :
/// `True`/`SetUrlSucceeded` quand le Job a réussi, `False`/`SetUrlFailed`
/// quand il a échoué définitivement, `None` sinon — absente sans Job, et tant
/// que le Job n'a pas d'issue définitive (encours). Le message est statique :
/// aucune sortie du Job ni URL du dépôt n'y figure.
fn repo_url_applied_condition(project: &Project, seturl: Option<&Job>) -> Option<Condition> {
    let job = seturl?;
    let succeeded = job
        .status
        .as_ref()
        .and_then(|status| status.succeeded)
        .unwrap_or(0)
        > 0;
    let (status, reason, message) = if succeeded {
        (
            "True",
            "SetUrlSucceeded",
            "changement d'URL du dépôt appliqué",
        )
    } else if job_failed_definitively(job) {
        (
            "False",
            "SetUrlFailed",
            "le changement d'URL du dépôt a échoué",
        )
    } else {
        return None;
    };
    Some(Condition {
        type_: "RepoUrlApplied".to_string(),
        status: status.to_string(),
        reason: reason.to_string(),
        message: message.to_string(),
        last_transition_time: Time(k8s_openapi::jiff::Timestamp::now()),
        observed_generation: project.meta().generation,
    })
}

/// Status attendu : `pvc_name`, `cloned`, condition `Ready` reflétant `cloned`
/// (`True`/`"Init job succeeded"` une fois cloné, `False`/`"Waiting for init job"`
/// sinon). En plus, la condition `RepoUrlApplied` (project.sdd Must « Échec du
/// changement d'URL », 0.2.0) d'après `seturl` — le Job
/// `project-<name>-seturl-<generation>` de la génération courante relu par
/// l'appelant : `True`/`SetUrlSucceeded` s'il a réussi, `False`/`SetUrlFailed`
/// s'il a échoué définitivement, absente sans Job (ou sans issue définitive).
/// `last_fetch` et `worktrees` restent vides en v1 (pas encore suivis —
/// `last_fetch` viendrait du status du `CronJob`, `worktrees` du reconciler Sandbox,
/// tous deux hors scope ici).
pub fn compute_status(project: &Project, cloned: bool, seturl: Option<&Job>) -> ProjectStatus {
    let (status, reason, message) = if cloned {
        (
            "True",
            "InitJobSucceeded",
            "PVC workspace et clone bare en place",
        )
    } else {
        (
            "False",
            "WaitingForInitJob",
            "En attente de la fin du job project-init",
        )
    };
    let mut conditions = vec![Condition {
        type_: "Ready".to_string(),
        status: status.to_string(),
        reason: reason.to_string(),
        message: message.to_string(),
        last_transition_time: Time(k8s_openapi::jiff::Timestamp::now()),
        observed_generation: project.meta().generation,
    }];
    // Must project.sdd « Échec du changement d'URL » (0.2.0) : `seturl` est le
    // Job `project-<name>-seturl-<generation>` de la génération courante relu
    // par l'appelant — son état rapporté en condition `RepoUrlApplied`.
    if let Some(condition) = repo_url_applied_condition(project, seturl) {
        conditions.push(condition);
    }
    ProjectStatus {
        pvc_name: Some(effective_pvc_name(project)),
        cloned,
        last_fetch: None,
        worktrees: Vec::new(),
        conditions,
        languages: Vec::new(),
        detected_at: None,
    }
}

/// Récupère l'Owner référencé par le Project. L'Owner vit dans le namespace
/// d'application (UN OWNER = UN NAMESPACE, `namespace.sdd`) : le namespace du
/// Project est celui de l'Owner, on résout le namespace d'application par le
/// label du Namespace — plus jamais par `project.namespace()` directement.
async fn fetch_owner(project: &Project, ctx: &Context, ns: &str) -> Result<Owner, ControllerError> {
    let app_ns = namespace::app_namespace_of(&ctx.client, ns).await?;
    let owners: Api<Owner> = Api::namespaced(ctx.client.clone(), &app_ns);
    Ok(owners.get(&project.spec.owner).await?)
}

/// `Event::Apply` : PVC workspace (si à créer) + Job init (une fois) + `CronJob`
/// fetch (une fois cloné) + status.
// tooling.sdd D4 — project.sdd §"Appliquer dans l'ordre, à chaque Event::Apply" :
// @apply déroule précondition Owner puis ServiceAccount/RBAC, PVC workspace, Job
// init, CronJob fetch (une fois cloné) et status — l'ordre est contracté par la
// spec ; la scinder diluerait la séquence transactionnelle.
#[allow(clippy::too_many_lines)]
async fn apply(project: &Project, ctx: &Context, ns: &str) -> Result<Action, ControllerError> {
    let owner = fetch_owner(project, ctx, ns).await?;
    let owner_pvc_name = owner
        .status
        .as_ref()
        .and_then(|s| s.pvc_name.clone())
        .ok_or_else(|| ControllerError::OwnerNotReady {
            owner: project.spec.owner.clone(),
            project: project.name_any(),
        })?;

    let pp = PatchParams::apply(owner::FIELD_MANAGER).force();

    // RBAC des Jobs de maintenance : SA + Role (projects/status: patch) + RoleBinding
    let service_accounts: Api<ServiceAccount> = Api::namespaced(ctx.client.clone(), ns);
    let service_account = build_maint_service_account(project);
    service_accounts
        .patch(
            &maint_sa_name(&project.name_any()),
            &pp,
            &Patch::Apply(&service_account),
        )
        .await?;

    let roles: Api<Role> = Api::namespaced(ctx.client.clone(), ns);
    let role = build_maint_role(project);
    roles
        .patch(
            &maint_sa_name(&project.name_any()),
            &pp,
            &Patch::Apply(&role),
        )
        .await?;

    let role_bindings: Api<RoleBinding> = Api::namespaced(ctx.client.clone(), ns);
    let role_binding = build_maint_role_binding(project);
    role_bindings
        .patch(
            &maint_sa_name(&project.name_any()),
            &pp,
            &Patch::Apply(&role_binding),
        )
        .await?;

    let pvc = build_workspace_pvc(
        project,
        owner
            .spec
            .project_defaults
            .as_ref()
            .and_then(|d| d.storage_size.as_deref()),
        owner
            .spec
            .project_defaults
            .as_ref()
            .and_then(|d| d.storage_class.as_deref()),
        owner
            .spec
            .project_defaults
            .as_ref()
            .and_then(|d| d.storage_access_mode.as_deref()),
    );
    let pvcs: Api<PersistentVolumeClaim> = Api::namespaced(ctx.client.clone(), ns);
    pvcs.patch(
        &project_pvc_name(&project.name_any()),
        &pp,
        &Patch::Apply(&pvc),
    )
    .await?;

    // Co-localisation (Must project.sdd « Co-localisation sur le volume du
    // workspace ») : le mode d'accès effectif est lu sur le PVC que l'apply
    // vient de poser — les builders restent purs, la résolution appartient à
    // l'appelant.
    let workspace_rwo = workspace_read_write_once(&ctx.client, ns, project).await?;
    let job_ctx = ProjectJobContext {
        sandbox_image: ctx.sandbox_image.clone(),
        owner_pvc_name,
        workspace_rwo,
    };

    let jobs: Api<Job> = Api::namespaced(ctx.client.clone(), ns);
    let cloned = if let Some(job) = jobs.get_opt(&init_job_name(&project.name_any())).await? {
        job.status.and_then(|s| s.succeeded).unwrap_or(0) > 0
    } else {
        let job = build_init_job(project, &job_ctx);
        jobs.create(&PostParams::default(), &job).await?;
        false
    };

    if cloned {
        let cronjobs: Api<CronJob> = Api::namespaced(ctx.client.clone(), ns);
        // 0.2.0 (changement d'URL du dépôt, project.sdd Must) : un CronJob
        // existant qui ne porte pas la même `spec.repoUrl` (ou aucune URL —
        // CronJob d'avant 0.2.0) déclenche un Job de fetch immédiat tiré du
        // gabarit du nouveau CronJob ; à URL égale, aucun Job n'est créé.
        let url_mismatch = match cronjobs
            .get_opt(&fetch_cronjob_name(&project.name_any()))
            .await?
        {
            Some(existing) => {
                fetch_cronjob_repo_url(&existing) != Some(project.spec.repo_url.as_str())
            }
            None => false,
        };
        let mut cronjob = build_fetch_cronjob(project, &job_ctx);
        cronjob.spec.concurrency_policy = Some("Forbid".to_string());
        cronjobs
            .patch(
                &fetch_cronjob_name(&project.name_any()),
                &pp,
                &Patch::Apply(&cronjob),
            )
            .await?;
        if url_mismatch {
            let seturl = build_seturl_job(project, &job_ctx);
            match jobs.create(&PostParams::default(), &seturl).await {
                Ok(_) => {}
                // Déjà existant toléré : le Job n'est créé qu'une fois par
                // génération (redémarrage du controller, recréation après TTL).
                Err(e) if matches!(&e, kube::Error::Api(status) if status.code == 409) => {}
                Err(e) => return Err(e.into()),
            }
        }
    }

    // Scenario project.sdd « la date du dernier fetch » (0.2.0) : `lastFetch`
    // suit `status.lastSuccessfulTime` du CronJob de fetch ; absent du
    // CronJob (jamais réussi ou recréé sans historique), la valeur déjà
    // écrite dans le status du Project est conservée.
    let cronjobs: Api<CronJob> = Api::namespaced(ctx.client.clone(), ns);
    let last_fetch = cronjobs
        .get_opt(&fetch_cronjob_name(&project.name_any()))
        .await?
        .and_then(|cj| cj.status.and_then(|s| s.last_successful_time))
        .or_else(|| project.status.as_ref().and_then(|s| s.last_fetch.clone()));

    // Must project.sdd « Échec du changement d'URL » (0.2.0) : le statut
    // rapporte l'état du Job seturl de la génération courante — son nom
    // encode la génération, donc cette relecture ne porte que sur elle.
    let seturl_job = jobs.get_opt(&seturl_job_name(project)).await?;

    let projects: Api<Project> = Api::namespaced(ctx.client.clone(), ns);
    let mut status = compute_status(project, cloned, seturl_job.as_ref());
    status.last_fetch = last_fetch;
    let patch = serde_json::json!({ "status": status });
    projects
        .patch_status(
            &project.name_any(),
            &PatchParams::default(),
            &Patch::Merge(&patch),
        )
        .await?;

    // Bump inconditionnel : force le reconcile immediat des Sandboxes de ce
    // Project (watch natif kube-runtime sur leur propre objet), sans watch
    // inter-CRD permanent. Cf. design ws13-sandbox-runtime section 2.
    let sandboxes: Api<Sandbox> = Api::namespaced(ctx.client.clone(), ns);
    let bump = serde_json::json!({
        "metadata": {
            "annotations": {
                "vanyline.solidite.fr/egress-bump": k8s_openapi::jiff::Timestamp::now().to_string()
            }
        }
    });
    for sandbox in sandboxes.list(&ListParams::default()).await? {
        if sandbox.spec.project == project.name_any() {
            sandboxes
                .patch(
                    &sandbox.name_any(),
                    &PatchParams::default(),
                    &Patch::Merge(&bump),
                )
                .await?;
        }
    }

    Ok(Action::requeue(Duration::from_secs(if cloned {
        300
    } else {
        15
    })))
}

/// `Event::Cleanup` : Job de purge, en attente de succès (voir note sur la
/// sémantique du finalizer : un `Ok` retire le finalizer, donc on renvoie
/// `Err(PurgePending)` tant que ce n'est pas terminé).
async fn cleanup(project: &Project, ctx: &Context, ns: &str) -> Result<Action, ControllerError> {
    let owner_pvc_name = match fetch_owner(project, ctx, ns).await {
        Ok(owner) => owner.status.and_then(|s| s.pvc_name),
        Err(_) => None,
    };
    let Some(owner_pvc_name) = owner_pvc_name else {
        tracing::warn!(
            project = %project.name_any(),
            "owner introuvable pendant le cleanup — purge ignorée (best-effort v1)"
        );
        return Ok(Action::await_change());
    };

    // Co-localisation (Must project.sdd) : lecture best-effort du mode d'accès
    // du PVC workspace — en cas d'échec, le job de purge part sans affinité
    // (le label du workspace, lui, est inconditionnel).
    let workspace_rwo = match workspace_read_write_once(&ctx.client, ns, project).await {
        Ok(rwo) => rwo,
        Err(e) => {
            tracing::warn!(
                project = %project.name_any(),
                %e,
                "PVC workspace illisible pendant le cleanup — purge sans affinité de co-localisation"
            );
            false
        }
    };
    let job_ctx = ProjectJobContext {
        sandbox_image: ctx.sandbox_image.clone(),
        owner_pvc_name,
        workspace_rwo,
    };
    let jobs: Api<Job> = Api::namespaced(ctx.client.clone(), ns);
    let name = purge_job_name(&project.name_any());
    match jobs.get_opt(&name).await? {
        Some(job) if job.status.as_ref().and_then(|s| s.succeeded).unwrap_or(0) > 0 => {
            Ok(Action::await_change())
        }
        Some(_) => Err(ControllerError::PurgePending {
            project: project.name_any(),
        }),
        None => {
            let job = build_purge_job(project, &job_ctx);
            jobs.create(&PostParams::default(), &job).await?;
            Err(ControllerError::PurgePending {
                project: project.name_any(),
            })
        }
    }
}

pub async fn reconcile(
    project: Arc<Project>,
    ctx: Arc<Context>,
) -> Result<Action, ControllerError> {
    let ns = project.namespace().unwrap_or_else(|| "default".to_string());
    let api: Api<Project> = Api::namespaced(ctx.client.clone(), &ns);
    finalizer(&api, FINALIZER, project, |event| async {
        match event {
            Event::Apply(p) => apply(&p, &ctx, &ns).await,
            Event::Cleanup(p) => cleanup(&p, &ctx, &ns).await,
        }
    })
    .await
    .map_err(|e| ControllerError::Finalizer(e.to_string()))
}

pub fn error_policy(_project: Arc<Project>, error: &ControllerError, _ctx: Arc<Context>) -> Action {
    if let ControllerError::PurgePending { .. } = error {
        tracing::info!(%error, "purge job pending, requeue in 10s");
        Action::requeue(Duration::from_secs(10))
    } else {
        tracing::warn!(%error, "project reconcile error, requeue in 30s");
        Action::requeue(Duration::from_secs(30))
    }
}

pub fn build_controller(client: Client) -> Controller<Project> {
    let projects: Api<Project> = Api::all(client.clone());
    // Scenario project.sdd « la date du dernier fetch » (0.2.0) : le
    // reconciler observe ses CronJobs pour que `status.lastFetch` suive
    // chaque fetch réussi (RBAC batch/cronjobs déjà accordé —
    // deploy/controller/controller.yaml).
    let cronjobs: Api<CronJob> = Api::all(client);
    Controller::new(projects, kube::runtime::watcher::Config::default())
        .owns(cronjobs, kube::runtime::watcher::Config::default())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use k8s_openapi::api::batch::v1::{JobCondition, JobStatus};
    use std::sync::{Mutex, PoisonError};
    use vanyline_crds::ProjectSpec;

    fn make_project(storage_size: Option<String>) -> Project {
        let mut project = Project::new(
            "demo",
            ProjectSpec {
                owner: "alice".to_string(),
                repo_url: "https://github.com/owner/repo".to_string(),
                default_branch: None,
                storage_size,
                storage_class: None,
                storage_access_mode: None,
                git_secret: None,
                caches: None,
                fetch_interval: None,
                egress: Vec::new(),
            },
        );
        project.meta_mut().namespace = Some("ns".into());
        project.meta_mut().uid = Some("test-uid-demo".into());
        project
    }

    // 1. project_pvc_name_format
    #[test]
    fn project_pvc_name_format() {
        assert_eq!(project_pvc_name("demo"), "project-demo");
    }

    // 2. bare_repo_and_worktree_paths
    #[test]
    fn bare_repo_and_worktree_paths() {
        assert_eq!(bare_repo_path(), "repo.git");
        assert_eq!(worktree_path("sb1"), "worktrees/sb1");
    }

    // 3. cache_dir_name_mapping
    #[test]
    fn cache_dir_name_mapping() {
        assert_eq!(cache_dir_name("cargo"), "cargo");
        assert_eq!(cache_dir_name("pnpm"), "pnpm-store");
        assert_eq!(cache_dir_name("custom"), "custom");
        // `pip` passe par le fallback `other` (feature python-support).
        assert_eq!(cache_dir_name("pip"), "pip");
    }

    // 4. cache_path_uses_mapping
    #[test]
    fn cache_path_uses_mapping() {
        assert_eq!(cache_path("pnpm"), "cache/pnpm-store");
        assert_eq!(cache_path("cargo"), "cache/cargo");
    }

    // 5. effective_caches_default
    #[test]
    fn effective_caches_default() {
        let project = make_project(None);
        assert_eq!(
            effective_caches(&project),
            vec!["cargo".to_string(), "pnpm".to_string(), "pip".to_string()]
        );
    }

    // 6. effective_caches_custom
    #[test]
    fn effective_caches_custom() {
        let project = make_project(None);
        let mut project = project;
        project.spec.caches = Some(vec!["cargo".into()]);
        assert_eq!(effective_caches(&project), vec!["cargo".to_string()]);
    }

    // 7. effective_pvc_name_generated
    #[test]
    fn effective_pvc_name_generated() {
        let project = make_project(None);
        assert_eq!(effective_pvc_name(&project), "project-demo");
    }

    // 11. build_workspace_pvc_default_size
    #[test]
    fn build_workspace_pvc_default_size() {
        let project = make_project(None);
        let pvc = build_workspace_pvc(&project, None, None, None);
        let requests = pvc
            .spec
            .as_ref()
            .unwrap()
            .resources
            .as_ref()
            .unwrap()
            .requests
            .as_ref()
            .unwrap();
        assert_eq!(requests.get("storage").unwrap(), &Quantity("10Gi".into()));
        assert_eq!(
            pvc.spec.as_ref().unwrap().access_modes.as_ref().unwrap(),
            &vec!["ReadWriteOnce".to_string()]
        );
        // namespace et nom du PVC (extension Scenario build_workspace_pvc_default_size)
        assert_eq!(pvc.metadata.namespace.as_deref(), Some("ns"));
        assert_eq!(pvc.metadata.name.as_deref(), Some("project-demo"));
    }

    // 12. build_workspace_pvc_owner_default_size
    #[test]
    fn build_workspace_pvc_owner_default_size() {
        let project = make_project(None);
        let pvc = build_workspace_pvc(&project, Some("20Gi"), None, None);
        let requests = pvc
            .spec
            .as_ref()
            .unwrap()
            .resources
            .as_ref()
            .unwrap()
            .requests
            .as_ref()
            .unwrap();
        assert_eq!(requests.get("storage").unwrap(), &Quantity("20Gi".into()));
    }

    #[test]
    fn build_workspace_pvc_access_mode_owner_default() {
        let project = make_project(None);
        let pvc = build_workspace_pvc(&project, None, None, Some("ReadWriteMany"));
        assert_eq!(
            pvc.spec.as_ref().unwrap().access_modes.as_ref().unwrap(),
            &vec!["ReadWriteMany".to_string()]
        );
    }

    #[test]
    fn build_workspace_pvc_access_mode_spec_overrides_default() {
        let mut project = make_project(None);
        project.spec.storage_access_mode = Some("ReadWriteOncePod".to_string());
        let pvc = build_workspace_pvc(&project, None, None, Some("ReadWriteMany"));
        assert_eq!(
            pvc.spec.as_ref().unwrap().access_modes.as_ref().unwrap(),
            &vec!["ReadWriteOncePod".to_string()]
        );
    }

    // 13. build_workspace_pvc_spec_overrides_default
    #[test]
    fn build_workspace_pvc_spec_overrides_default() {
        let project = make_project(Some("5Gi".to_string()));
        let pvc = build_workspace_pvc(&project, Some("20Gi"), None, None);
        let requests = pvc
            .spec
            .as_ref()
            .unwrap()
            .resources
            .as_ref()
            .unwrap()
            .requests
            .as_ref()
            .unwrap();
        assert_eq!(requests.get("storage").unwrap(), &Quantity("5Gi".into()));
    }

    // 14. build_workspace_pvc_owner_reference
    #[test]
    fn build_workspace_pvc_owner_reference() {
        let project = make_project(None);
        let pvc = build_workspace_pvc(&project, None, None, None);
        let refs = pvc
            .metadata
            .owner_references
            .as_ref()
            .expect("owner_references should be present");
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].name.as_str(), "demo");
        assert_eq!(refs[0].kind.as_str(), "Project");
    }

    // ===== Tests git jobs (tâche 04) =====

    fn make_ctx() -> ProjectJobContext {
        ProjectJobContext {
            sandbox_image: "registry.example/vanyline-sandbox:latest".to_string(),
            owner_pvc_name: "owner-alice-home".to_string(),
            workspace_rwo: false,
        }
    }

    // 15. job_names
    #[test]
    fn job_names() {
        assert_eq!(init_job_name("demo"), "project-demo-init");
        assert_eq!(fetch_cronjob_name("demo"), "project-demo-fetch");
        assert_eq!(purge_job_name("demo"), "project-demo-purge");
    }

    // 16. fetch_schedule_default
    #[test]
    fn fetch_schedule_default() {
        let project = make_project(None);
        assert_eq!(fetch_schedule(&project), "@every 1h");
    }

    // 17. fetch_schedule_custom
    #[test]
    fn fetch_schedule_custom() {
        let mut project = make_project(None);
        project.spec.fetch_interval = Some("30m".to_string());
        assert_eq!(fetch_schedule(&project), "@every 30m");
    }

    #[test]
    fn git_pod_template_runs_as_non_root() {
        let project = make_project(None);
        let ctx = make_ctx();
        let template = git_pod_template(
            &project,
            &ctx,
            None, // no init container (purge path)
            vec!["vanyline-maint".to_string()],
            None, // no service account
        );
        let sc = template
            .spec
            .as_ref()
            .unwrap()
            .security_context
            .as_ref()
            .unwrap();
        assert_eq!(sc.run_as_user, Some(SANDBOX_UID));
        assert_eq!(sc.run_as_group, Some(SANDBOX_UID));
        assert_eq!(sc.run_as_non_root, Some(true));
        assert_eq!(sc.fs_group, Some(SANDBOX_UID));
    }

    // 18. build_init_job_shape
    #[test]
    fn build_init_job_shape() {
        let project = make_project(None);
        let ctx = make_ctx();
        let job = build_init_job(&project, &ctx);

        assert_eq!(job.metadata.name, Some("project-demo-init".to_string()));

        let pod_spec = job.spec.as_ref().unwrap().template.spec.as_ref().unwrap();

        // initContainer[0] = "git", command = init argv
        let init_cmd = pod_spec.init_containers.as_ref().unwrap().first().unwrap();
        assert_eq!(init_cmd.name, "git");
        assert_eq!(
            init_cmd.command.as_ref().unwrap(),
            &vec![
                "vanyline-maint".to_string(),
                "init".to_string(),
                "--repo".to_string(),
                "https://github.com/owner/repo".to_string(),
                "--workspace".to_string(),
                "/workspace".to_string(),
                "--cache".to_string(),
                "cargo".to_string(),
                "--cache".to_string(),
                "pnpm".to_string(),
                "--cache".to_string(),
                "pip".to_string(),
            ]
        );
        assert_eq!(init_cmd.image, Some(ctx.sandbox_image.clone()));

        // containers[0] = "detect", command = detect argv
        let detect_cmd = pod_spec.containers[0].command.as_ref().unwrap();
        assert_eq!(pod_spec.containers[0].name, "detect".to_string());
        assert_eq!(
            detect_cmd,
            &vec![
                "vanyline-maint".to_string(),
                "detect".to_string(),
                "--workspace".to_string(),
                "/workspace".to_string(),
                "--project".to_string(),
                "demo".to_string(),
            ]
        );

        // service_account_name
        assert_eq!(
            pod_spec.service_account_name,
            Some("project-demo-maint".to_string())
        );

        let volumes = pod_spec.volumes.as_ref().unwrap();
        assert_eq!(volumes.len(), 2);
        let names: Vec<_> = volumes.iter().map(|v| &v.name).collect();
        assert!(names.contains(&&"workspace".to_string()));
        assert!(names.contains(&&"home".to_string()));

        let refs = job.metadata.owner_references.as_ref().unwrap();
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].name, "demo");
        assert_eq!(refs[0].kind, "Project");
    }

    // 19. build_init_job_ignores_git_secret
    #[test]
    fn build_init_job_ignores_git_secret() {
        let mut project = make_project(None);
        project.spec.git_secret = Some("demo-deploy-key".to_string());
        let ctx = make_ctx();

        let job = build_init_job(&project, &ctx);

        let pod_spec = job.spec.as_ref().unwrap().template.spec.as_ref().unwrap();
        let volumes = pod_spec.volumes.as_ref().unwrap();
        assert_eq!(volumes.len(), 2);
        let names: Vec<_> = volumes.iter().map(|v| &v.name).collect();
        assert!(names.contains(&&"workspace".to_string()));
        assert!(names.contains(&&"home".to_string()));
        // aucun volume "git-secret"
        assert!(!names.contains(&&"git-secret".to_string()));

        // GIT_SSH_COMMAND inconditionnel, pointant sur le home, pas sur /git-secret
        let env_vars = job
            .spec
            .as_ref()
            .unwrap()
            .template
            .spec
            .as_ref()
            .unwrap()
            .containers[0]
            .env
            .as_ref()
            .unwrap();
        let ssh_env = env_vars
            .iter()
            .find(|e| e.name == "GIT_SSH_COMMAND")
            .expect("should have GIT_SSH_COMMAND unconditionally");
        let ssh_value = ssh_env.value.as_ref().unwrap();
        assert!(
            ssh_value.contains("/home/vanyline/.ssh/id_ed25519"),
            "GIT_SSH_COMMAND should point to home SSH key, got: {ssh_value}"
        );
        assert!(
            !ssh_value.contains("/git-secret"),
            "GIT_SSH_COMMAND must not reference /git-secret, got: {ssh_value}"
        );
    }

    // 21. build_fetch_cronjob_shape
    #[test]
    fn build_fetch_cronjob_shape() {
        let project = make_project(None);
        let ctx = make_ctx();

        let cronjob = build_fetch_cronjob(&project, &ctx);

        assert_eq!(
            cronjob.metadata.name,
            Some("project-demo-fetch".to_string())
        );
        assert_eq!(cronjob.spec.schedule, "@every 1h");

        let job_spec = cronjob.spec.job_template.spec.as_ref().unwrap();
        let pod_spec = job_spec.template.spec.as_ref().unwrap();

        // init_containers[0] = "git" runs fetch argv — 0.2.0 : `--repo` après
        // `--workspace` (Scenario build_fetch_cronjob_shape).
        let init_cmd = pod_spec.init_containers.as_ref().unwrap().first().unwrap();
        assert_eq!(init_cmd.name, "git");
        assert_eq!(
            init_cmd.command.as_ref().unwrap(),
            &vec![
                "vanyline-maint".to_string(),
                "fetch".to_string(),
                "--workspace".to_string(),
                "/workspace".to_string(),
                "--repo".to_string(),
                "https://github.com/owner/repo".to_string(),
            ]
        );

        // containers[0] = "detect" runs detect argv with --project demo
        let detect_cmd = pod_spec.containers[0].command.as_ref().unwrap();
        assert_eq!(pod_spec.containers[0].name, "detect".to_string());
        assert_eq!(
            detect_cmd,
            &vec![
                "vanyline-maint".to_string(),
                "detect".to_string(),
                "--workspace".to_string(),
                "/workspace".to_string(),
                "--project".to_string(),
                "demo".to_string(),
            ]
        );

        // service_account_name
        assert_eq!(
            pod_spec.service_account_name,
            Some("project-demo-maint".to_string())
        );

        // ownerReferences du CronJob vers le Project + concurrencyPolicy non posée
        // par le builder (extension Scenario build_fetch_cronjob_shape)
        let refs = cronjob
            .metadata
            .owner_references
            .as_ref()
            .expect("should have ownerReferences");
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].kind, "Project");
        assert_eq!(refs[0].name, "demo");
        assert_eq!(refs[0].controller, Some(true));
        assert_eq!(cronjob.spec.concurrency_policy, None);
    }

    // Scenario project.sdd « changer l'URL prend effet tout de suite » (0.2.0,
    // partie pure) : l'URL du remote portée par le CronJob de fetch existant se
    // lit depuis son argv `--repo` — absente (`--repo` manquant, initContainer
    // absent), aucune URL.
    #[test]
    fn le_cronjob_de_fetch_porte_son_url_en_repo() {
        let project = make_project(None);
        let ctx = make_ctx();

        let cronjob = build_fetch_cronjob(&project, &ctx);
        assert_eq!(
            fetch_cronjob_repo_url(&cronjob),
            Some("https://github.com/owner/repo")
        );

        // Un CronJob sans `--repo` dans l'argv de fetch (d'avant 0.2.0) : aucune URL.
        let mut sans_repo = build_fetch_cronjob(&project, &ctx);
        sans_repo
            .spec
            .job_template
            .spec
            .as_mut()
            .unwrap()
            .template
            .spec
            .as_mut()
            .unwrap()
            .init_containers
            .as_mut()
            .unwrap()[0]
            .command = Some(vec![
            "vanyline-maint".to_string(),
            "fetch".to_string(),
            "--workspace".to_string(),
            "/workspace".to_string(),
        ]);
        assert_eq!(fetch_cronjob_repo_url(&sans_repo), None);

        // Sans initContainer du tout : aucune URL.
        let mut sans_init = build_fetch_cronjob(&project, &ctx);
        sans_init
            .spec
            .job_template
            .spec
            .as_mut()
            .unwrap()
            .template
            .spec
            .as_mut()
            .unwrap()
            .init_containers = None;
        assert_eq!(fetch_cronjob_repo_url(&sans_init), None);
    }

    // Scenario project.sdd « changer l'URL prend effet tout de suite » (0.2.0,
    // partie pure) : le Job immédiat `project-<name>-seturl-<generation>`
    // reprend le gabarit du nouveau CronJob (fetch avec `--repo` + detect), la
    // même discipline de Jobs (backoffLimit 3 / TTL 3600) et le même
    // ownerReference vers le Project.
    #[test]
    fn le_job_seturl_reprend_le_gabarit_du_nouveau_cronjob() {
        let mut project = make_project(None);
        project.meta_mut().generation = Some(7);
        let ctx = make_ctx();

        let job = build_seturl_job(&project, &ctx);

        assert_eq!(job.metadata.name.as_deref(), Some("project-demo-seturl-7"));
        assert_eq!(job.metadata.namespace.as_deref(), Some("ns"));
        let spec = job.spec.unwrap();
        assert_eq!(spec.backoff_limit, Some(3));
        assert_eq!(spec.ttl_seconds_after_finished, Some(3600));
        let pod_spec = spec.template.spec.as_ref().unwrap();
        let init_cmd = pod_spec.init_containers.as_ref().unwrap().first().unwrap();
        assert_eq!(init_cmd.name, "git");
        assert_eq!(
            init_cmd.command.as_ref().unwrap(),
            &vec![
                "vanyline-maint".to_string(),
                "fetch".to_string(),
                "--workspace".to_string(),
                "/workspace".to_string(),
                "--repo".to_string(),
                "https://github.com/owner/repo".to_string(),
            ]
        );
        assert_eq!(pod_spec.containers[0].name, "detect");
        assert_eq!(
            pod_spec.service_account_name.as_deref(),
            Some("project-demo-maint")
        );
        let refs = job
            .metadata
            .owner_references
            .as_ref()
            .expect("ownerReferences");
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].kind, "Project");
        assert_eq!(refs[0].name, "demo");
    }

    // Scenario project.sdd: l'URL n'a pas pu être appliquée (0.2.0, Must
    // « Échec du changement d'URL ») : le Job seturl de la génération
    // courante a échoué définitivement ⇒ condition `RepoUrlApplied` False,
    // raison SetUrlFailed ; aucune sortie du Job ni URL dans le message.
    #[test]
    fn url_n_a_pas_pu_etre_appliquee() {
        let project = make_project(None);
        let failed_job = Job {
            status: Some(JobStatus {
                conditions: Some(vec![JobCondition {
                    type_: "Failed".to_string(),
                    status: "True".to_string(),
                    message: Some("sortie interne du Job".to_string()),
                    ..Default::default()
                }]),
                ..Default::default()
            }),
            ..Default::default()
        };
        let status = compute_status(&project, true, Some(&failed_job));
        let cond = status
            .conditions
            .iter()
            .find(|c| c.type_ == "RepoUrlApplied")
            .expect("RepoUrlApplied présente");
        assert_eq!(cond.status, "False");
        assert_eq!(cond.reason, "SetUrlFailed");
        assert!(
            !cond.message.contains("sortie interne du Job"),
            "aucune sortie du Job dans le message : {}",
            cond.message
        );
        assert!(
            !cond.message.contains(&project.spec.repo_url),
            "aucune URL dans le message : {}",
            cond.message
        );
        assert_eq!(cond.observed_generation, project.meta().generation);
    }

    // Must project.sdd « Échec du changement d'URL » (0.2.0) : Job seturl
    // réussi ⇒ condition `RepoUrlApplied` True ; absente sans Job (verrou
    // existant : `compute_status_cloned_true/false`, une seule condition).
    #[test]
    fn repo_url_applied_true_quand_le_job_seturl_a_reussi() {
        let project = make_project(None);
        let succeeded_job = Job {
            status: Some(JobStatus {
                succeeded: Some(1),
                ..Default::default()
            }),
            ..Default::default()
        };
        let status = compute_status(&project, true, Some(&succeeded_job));
        let cond = status
            .conditions
            .iter()
            .find(|c| c.type_ == "RepoUrlApplied")
            .expect("RepoUrlApplied présente");
        assert_eq!(cond.status, "True");
        assert!(
            !cond.message.contains(&project.spec.repo_url),
            "aucune URL dans le message : {}",
            cond.message
        );
    }

    // 22. build_purge_job_shape
    #[test]
    fn build_purge_job_shape() {
        let project = make_project(None);
        let ctx = make_ctx();

        let job = build_purge_job(&project, &ctx);

        let pod_spec = job.spec.as_ref().unwrap().template.spec.as_ref().unwrap();
        let container = pod_spec.containers.first().unwrap();
        let command = container.command.as_ref().unwrap();
        assert_eq!(
            command,
            &vec![
                "vanyline-maint".to_string(),
                "purge".to_string(),
                "--workspace".to_string(),
                "/workspace".to_string(),
            ]
        );

        // volumes (workspace + home) et absence de ServiceAccount
        // (extension Scenario build_purge_job_shape)
        let volumes = pod_spec.volumes.as_ref().expect("should have volumes");
        let names: Vec<&str> = volumes.iter().map(|v| v.name.as_str()).collect();
        assert_eq!(names, vec!["workspace", "home"]);
        assert_eq!(pod_spec.service_account_name, None);
    }

    // 23. git_jobs_service_account
    #[test]
    fn git_jobs_service_account() {
        let project = make_project(None);
        let ctx = make_ctx();

        let init_job = build_init_job(&project, &ctx);
        assert_eq!(
            init_job
                .spec
                .as_ref()
                .unwrap()
                .template
                .spec
                .as_ref()
                .unwrap()
                .service_account_name,
            Some("project-demo-maint".to_string())
        );

        let fetch_cronjob = build_fetch_cronjob(&project, &ctx);
        assert_eq!(
            fetch_cronjob
                .spec
                .job_template
                .spec
                .as_ref()
                .unwrap()
                .template
                .spec
                .as_ref()
                .unwrap()
                .service_account_name,
            Some("project-demo-maint".to_string())
        );

        let purge_job = build_purge_job(&project, &ctx);
        assert!(
            purge_job
                .spec
                .as_ref()
                .unwrap()
                .template
                .spec
                .as_ref()
                .unwrap()
                .service_account_name
                .is_none()
        );
    }

    // 24. git_pod_template_no_shell
    #[test]
    fn git_pod_template_no_shell() {
        let project = make_project(None);
        let ctx = make_ctx();

        let init_job = build_init_job(&project, &ctx);
        let init_p = init_job
            .spec
            .as_ref()
            .unwrap()
            .template
            .spec
            .as_ref()
            .unwrap();
        // initContainer[0] (git)
        let init_cmd = init_p
            .init_containers
            .as_ref()
            .unwrap()
            .first()
            .unwrap()
            .command
            .as_ref()
            .unwrap();
        assert_eq!(init_cmd[0], "vanyline-maint");
        assert!(!init_cmd.iter().any(|a| a == "sh"));
        assert!(!init_cmd.iter().any(|a| a == "-c"));
        // containers[0] (detect)
        let detect_cmd = init_p.containers[0].command.as_ref().unwrap();
        assert_eq!(detect_cmd[0], "vanyline-maint");
        assert!(!detect_cmd.iter().any(|a| a == "sh"));
        assert!(!detect_cmd.iter().any(|a| a == "-c"));

        let fetch_cronjob = build_fetch_cronjob(&project, &ctx);
        let fetch_p = fetch_cronjob
            .spec
            .job_template
            .spec
            .as_ref()
            .unwrap()
            .template
            .spec
            .as_ref()
            .unwrap();
        // initContainer[0] (git)
        let fetch_init_cmd = fetch_p
            .init_containers
            .as_ref()
            .unwrap()
            .first()
            .unwrap()
            .command
            .as_ref()
            .unwrap();
        assert_eq!(fetch_init_cmd[0], "vanyline-maint");
        assert!(!fetch_init_cmd.iter().any(|a| a == "sh"));
        assert!(!fetch_init_cmd.iter().any(|a| a == "-c"));
        // containers[0] (detect)
        let detect_cmd2 = fetch_p.containers[0].command.as_ref().unwrap();
        assert_eq!(detect_cmd2[0], "vanyline-maint");
        assert!(!detect_cmd2.iter().any(|a| a == "sh"));
        assert!(!detect_cmd2.iter().any(|a| a == "-c"));

        let purge_job = build_purge_job(&project, &ctx);
        let purge_p = purge_job
            .spec
            .as_ref()
            .unwrap()
            .template
            .spec
            .as_ref()
            .unwrap();
        // single container (git)
        let purge_cmd = purge_p.containers[0].command.as_ref().unwrap();
        assert_eq!(purge_cmd[0], "vanyline-maint");
        assert!(!purge_cmd.iter().any(|a| a == "sh"));
        assert!(!purge_cmd.iter().any(|a| a == "-c"));
    }

    // 25. compute_status_cloned_true
    #[test]
    fn compute_status_cloned_true() {
        let project = make_project(None);
        let status = compute_status(&project, true, None);
        assert!(status.cloned);
        assert_eq!(status.pvc_name.as_ref().unwrap(), "project-demo");
        assert_eq!(status.conditions.len(), 1);
        let cond = &status.conditions[0];
        assert_eq!(cond.type_, "Ready");
        assert_eq!(cond.status, "True");
        assert_eq!(cond.reason, "InitJobSucceeded");
    }

    // 26. compute_status_cloned_false
    #[test]
    fn compute_status_cloned_false() {
        let project = make_project(None);
        let status = compute_status(&project, false, None);
        assert!(!status.cloned);
        assert_eq!(status.pvc_name.as_ref().unwrap(), "project-demo");
        assert_eq!(status.conditions.len(), 1);
        let cond = &status.conditions[0];
        assert_eq!(cond.type_, "Ready");
        assert_eq!(cond.status, "False");
        assert_eq!(cond.reason, "WaitingForInitJob");
    }

    // 27. compute_status_worktrees_and_last_fetch_empty
    #[test]
    fn compute_status_worktrees_and_last_fetch_empty() {
        let project = make_project(None);
        let status_true = compute_status(&project, true, None);
        assert!(status_true.worktrees.is_empty());
        assert!(status_true.last_fetch.is_none());

        let status_false = compute_status(&project, false, None);
        assert!(status_false.worktrees.is_empty());
        assert!(status_false.last_fetch.is_none());
    }

    // ===== New tests for RBAC + detect chaining =====

    // 28. maint_sa_name_value
    #[test]
    fn maint_sa_name_value() {
        assert_eq!(maint_sa_name("demo"), "project-demo-maint");
    }

    // 29. build_maint_service_account_shape
    #[test]
    fn build_maint_service_account_shape() {
        let project = make_project(None);
        let sa = build_maint_service_account(&project);

        assert_eq!(sa.metadata.name, Some("project-demo-maint".to_string()));
        assert_eq!(sa.metadata.namespace, Some("ns".to_string()));
        let refs = sa
            .metadata
            .owner_references
            .as_ref()
            .expect("should have ownerReferences");
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].name, "demo");
        assert_eq!(refs[0].kind, "Project");
    }

    // 30. build_maint_role_shape
    #[test]
    fn build_maint_role_shape() {
        let project = make_project(None);
        let role = build_maint_role(&project);

        assert_eq!(role.metadata.name, Some("project-demo-maint".to_string()));
        let rules = role.rules.as_ref().expect("should have rules");
        assert_eq!(rules.len(), 1);
        let first_rule = &rules[0];
        assert_eq!(
            first_rule.api_groups.as_ref().unwrap().as_slice(),
            &["vanyline.solidite.fr".to_string()]
        );
        assert_eq!(
            first_rule.resources.as_ref().unwrap().as_slice(),
            &["projects/status".to_string()]
        );
        assert_eq!(
            first_rule.resource_names.as_ref().unwrap().as_slice(),
            &["demo".to_string()],
            "scoped to this Project only — must not grant patch on other Projects' status"
        );
        assert_eq!(first_rule.verbs.as_slice(), &["patch".to_string()]);
    }

    // 31. build_maint_role_binding_shape
    #[test]
    fn build_maint_role_binding_shape() {
        let project = make_project(None);
        let rb = build_maint_role_binding(&project);

        assert_eq!(rb.metadata.name, Some("project-demo-maint".to_string()));
        assert_eq!(rb.role_ref.kind, "Role");
        assert_eq!(rb.role_ref.name, "project-demo-maint");
        assert_eq!(
            rb.role_ref.api_group,
            Some("rbac.authorization.k8s.io".to_string())
        );

        let subjects = rb.subjects.as_ref().expect("should have subjects");
        assert_eq!(subjects.len(), 1);
        assert_eq!(subjects[0].kind, "ServiceAccount");
        assert_eq!(subjects[0].name, "project-demo-maint");
        assert_eq!(subjects[0].namespace, Some("ns".to_string()));
    }

    // 32. init_job_detect_container_order
    #[test]
    fn init_job_detect_container_order() {
        let project = make_project(None);
        let ctx = make_ctx();
        let job = build_init_job(&project, &ctx);
        let p = job.spec.as_ref().unwrap().template.spec.as_ref().unwrap();

        // initContainer[0] runs "init"
        let init_cmd = p
            .init_containers
            .as_ref()
            .unwrap()
            .first()
            .unwrap()
            .command
            .as_ref()
            .unwrap();
        assert_eq!(init_cmd[1], "init");

        // containers[0] runs "detect" with --project demo
        let detect_cmd = p.containers[0].command.as_ref().unwrap();
        assert_eq!(detect_cmd[1], "detect");
        // argv order: --project -> demo
        let project_idx = detect_cmd
            .iter()
            .position(|a| a == "--project")
            .expect("should have --project");
        assert_eq!(detect_cmd[project_idx + 1], "demo");
    }

    // Scenarios de construction pure de project.sdd sans test existant (tâche « Convertir en tests … »).

    fn pod_spec_of(t: &PodTemplateSpec) -> &PodSpec {
        t.spec.as_ref().expect("pod spec")
    }

    fn only_owner_ref_is_project(
        refs: Option<&Vec<k8s_openapi::apimachinery::pkg::apis::meta::v1::OwnerReference>>,
    ) {
        let refs = refs.expect("ownerReferences posées");
        assert_eq!(refs.len(), 1, "unique ownerReference");
        assert_eq!(refs[0].kind, "Project");
        assert_eq!(refs[0].name, "demo");
        assert_eq!(refs[0].controller, Some(true));
        // blockOwnerDeletion volontairement NON asserté : le Scenario exige `true`, or
        // `controller_owner_ref` (kube) le laisse à None. Contradiction consignée (Q7).
    }

    #[test]
    fn build_workspace_pvc_classe_absente_sans_defaut() {
        let project = make_project(None);
        let pvc = build_workspace_pvc(&project, None, None, None);
        assert_eq!(
            pvc.spec.as_ref().unwrap().storage_class_name,
            None,
            "pas de repli constant : la classe par défaut du cluster tranche"
        );
    }

    #[test]
    fn build_workspace_pvc_classe_defaut_owner_surchargee_par_spec() {
        let mut project = make_project(None);
        let pvc = build_workspace_pvc(&project, None, Some("fast"), None);
        assert_eq!(
            pvc.spec.as_ref().unwrap().storage_class_name.as_deref(),
            Some("fast")
        );
        project.spec.storage_class = Some("gold".to_string());
        let pvc = build_workspace_pvc(&project, None, Some("fast"), None);
        assert_eq!(
            pvc.spec.as_ref().unwrap().storage_class_name.as_deref(),
            Some("gold"),
            "priorité spec > défaut Owner"
        );
    }

    #[test]
    fn rbac_trois_objets_owner_reference_controle() {
        let project = make_project(None);
        only_owner_ref_is_project(
            build_maint_service_account(&project)
                .metadata
                .owner_references
                .as_ref(),
        );
        only_owner_ref_is_project(
            build_maint_role(&project)
                .metadata
                .owner_references
                .as_ref(),
        );
        only_owner_ref_is_project(
            build_maint_role_binding(&project)
                .metadata
                .owner_references
                .as_ref(),
        );
    }

    #[test]
    fn fetch_schedule_transcrit_intervalle_sans_validation() {
        for raw in ["1heures", "-5m", "1j"] {
            let mut project = make_project(None);
            project.spec.fetch_interval = Some(raw.to_string());
            assert_eq!(fetch_schedule(&project), format!("@every {raw}"));
        }
    }

    #[test]
    fn sandbox_security_context_valeurs_uid_1000() {
        let sc = sandbox_security_context();
        assert_eq!(sc.run_as_user, Some(1000));
        assert_eq!(sc.run_as_group, Some(1000));
        assert_eq!(sc.run_as_non_root, Some(true));
        assert_eq!(sc.fs_group, Some(1000));
    }

    #[test]
    fn git_pod_template_sans_init_un_seul_container_git() {
        let project = make_project(None);
        let ctx = make_ctx();
        let argv = vec!["vanyline-maint".to_string(), "purge".to_string()];
        let t = git_pod_template(&project, &ctx, None, argv.clone(), None);
        let spec = pod_spec_of(&t);
        assert!(spec.init_containers.is_none());
        assert_eq!(spec.containers.len(), 1);
        let c = &spec.containers[0];
        assert_eq!(c.name, "git");
        assert_eq!(c.image.as_deref(), Some(ctx.sandbox_image.as_str()));
        assert_eq!(c.command.as_ref(), Some(&argv));
    }

    #[test]
    fn git_pod_template_avec_init_env_et_mounts_dupliques() {
        let project = make_project(None);
        let ctx = make_ctx();
        let init = vec!["vanyline-maint".to_string(), "init".to_string()];
        let detect = vec!["vanyline-maint".to_string(), "detect".to_string()];
        let t = git_pod_template(&project, &ctx, Some(init.clone()), detect.clone(), None);
        let spec = pod_spec_of(&t);
        let inits = spec.init_containers.as_ref().expect("initContainers");
        assert_eq!(inits.len(), 1);
        let i = &inits[0];
        let d = &spec.containers[0];
        assert_eq!(i.name, "git");
        assert_eq!(i.command.as_ref(), Some(&init));
        assert_eq!(d.name, "detect");
        assert_eq!(d.command.as_ref(), Some(&detect));
        assert_eq!(i.image, d.image);
        assert_eq!(i.env, d.env, "mêmes env sur init et principal");
        assert_eq!(i.volume_mounts, d.volume_mounts, "mêmes volumeMounts");
    }

    #[test]
    fn git_pod_template_env_home_et_ssh_inconditionnel() {
        let project = make_project(None);
        let ctx = make_ctx();
        let cmd = vec!["x".to_string()];
        for t in [
            git_pod_template(&project, &ctx, None, cmd.clone(), None),
            git_pod_template(&project, &ctx, Some(cmd.clone()), cmd.clone(), None),
        ] {
            let spec = pod_spec_of(&t);
            let mut containers = spec.containers.clone();
            containers.extend(spec.init_containers.clone().unwrap_or_default());
            for c in containers {
                let env = c.env.expect("env");
                let get = |k: &str| {
                    env.iter()
                        .find(|e| e.name == k)
                        .and_then(|e| e.value.clone())
                };
                assert_eq!(get("HOME").as_deref(), Some("/home/vanyline"));
                assert_eq!(
                    get("GIT_SSH_COMMAND").as_deref(),
                    Some(
                        "ssh -i /home/vanyline/.ssh/id_ed25519 -o StrictHostKeyChecking=accept-new"
                    )
                );
            }
        }
    }

    #[test]
    fn git_pod_template_labels_du_template_seulement() {
        let project = make_project(None);
        let t = git_pod_template(&project, &make_ctx(), None, vec!["x".to_string()], None);
        let labels = t.metadata.as_ref().unwrap().labels.clone().unwrap();
        // project + workspace : le label du workspace s'ajoute dans TOUS les
        // modes d'accès (Must project.sdd « Co-localisation sur le volume du
        // workspace »), seul le type d'affinité en dépend.
        assert_eq!(labels.len(), 2);
        assert_eq!(
            labels
                .get("vanyline.solidite.fr/project")
                .map(String::as_str),
            Some("demo")
        );
        assert_eq!(
            labels
                .get("vanyline.solidite.fr/workspace")
                .map(String::as_str),
            Some("demo")
        );
    }

    // ===== Co-localisation (Must project.sdd « Co-localisation sur le volume du workspace ») =====
    // Scenario « les jobs suivent le volume ReadWriteOnce » : tout job qui monte
    // le PVC workspace porte le label `vanyline.solidite.fr/workspace` ;
    // l'affinité REQUISE par nœud (`topologyKey: kubernetes.io/hostname`, même
    // namespace) n'est posée que lorsque le mode d'accès effectif est
    // `ReadWriteOnce`.

    fn make_rwo_ctx() -> ProjectJobContext {
        ProjectJobContext {
            workspace_rwo: true,
            ..make_ctx()
        }
    }

    #[test]
    fn git_pod_template_poses_le_label_workspace_dans_tous_les_modes() {
        let project = make_project(None);
        for ctx in [make_ctx(), make_rwo_ctx()] {
            let t = git_pod_template(&project, &ctx, None, vec!["x".to_string()], None);
            let labels = t.metadata.as_ref().unwrap().labels.clone().unwrap();
            assert_eq!(
                labels
                    .get("vanyline.solidite.fr/workspace")
                    .map(String::as_str),
                Some("demo"),
                "le label du workspace est posé quel que soit le mode d'accès"
            );
        }
    }

    #[test]
    fn git_pod_template_affinite_requise_seulement_en_rwo() {
        let project = make_project(None);
        // ReadWriteOnce : affinité REQUISE sur le label du workspace, par nœud,
        // même namespace.
        let t = git_pod_template(&project, &make_rwo_ctx(), None, vec!["x".to_string()], None);
        let affinity = pod_spec_of(&t)
            .affinity
            .as_ref()
            .expect("affinité en ReadWriteOnce");
        let terms = affinity
            .pod_affinity
            .as_ref()
            .expect("podAffinity en ReadWriteOnce")
            .required_during_scheduling_ignored_during_execution
            .as_ref()
            .expect("affinité REQUISE (pas preferred)");
        assert_eq!(terms.len(), 1);
        assert_eq!(terms[0].topology_key, "kubernetes.io/hostname");
        assert_eq!(terms[0].namespaces, None, "même namespace que le pod");
        let labels = terms[0]
            .label_selector
            .as_ref()
            .expect("sélecteur de labels")
            .match_labels
            .as_ref()
            .expect("matchLabels");
        assert_eq!(
            labels
                .get("vanyline.solidite.fr/workspace")
                .map(String::as_str),
            Some("demo")
        );
        // ReadWriteMany : le label reste posé (test dédié), aucune affinité.
        let t = git_pod_template(&project, &make_ctx(), None, vec!["x".to_string()], None);
        assert_eq!(pod_spec_of(&t).affinity, None);
    }

    #[test]
    fn jobs_git_portent_label_workspace_et_affinite_selon_le_mode() {
        let project = make_project(None);
        for ctx in [make_ctx(), make_rwo_ctx()] {
            let templates = [
                build_init_job(&project, &ctx).spec.unwrap().template,
                build_fetch_cronjob(&project, &ctx)
                    .spec
                    .job_template
                    .spec
                    .unwrap()
                    .template,
                build_purge_job(&project, &ctx).spec.unwrap().template,
            ];
            for t in &templates {
                let labels = t.metadata.as_ref().unwrap().labels.clone().unwrap();
                assert_eq!(
                    labels
                        .get("vanyline.solidite.fr/workspace")
                        .map(String::as_str),
                    Some("demo")
                );
                assert_eq!(
                    pod_spec_of(t).affinity.is_some(),
                    ctx.workspace_rwo,
                    "affinité requise sur le label du workspace seulement en ReadWriteOnce"
                );
            }
        }
    }

    // Mode d'accès effectif du PVC workspace — lu sur `spec.accessModes`
    // (Must project.sdd « Co-localisation sur le volume du workspace »).
    // Apiserver simulé, même motif que `fake_project_apiserver`.
    #[tokio::test]
    async fn workspace_read_write_once_lit_les_modes_du_pvc() {
        async fn read_with(access_modes: Option<Vec<String>>) -> bool {
            let service = tower::service_fn(move |_req: http::Request<kube::client::Body>| {
                let spec = access_modes
                    .clone()
                    .map(|modes| serde_json::json!({ "accessModes": modes }));
                let body = serde_json::json!({
                    "apiVersion": "v1",
                    "kind": "PersistentVolumeClaim",
                    "metadata": { "name": "project-demo", "namespace": "ns" },
                    "spec": spec,
                });
                let bytes = serde_json::to_vec(&body).expect("JSON sérialisable");
                async move {
                    Ok::<_, std::convert::Infallible>(http::Response::new(
                        kube::client::Body::from(bytes),
                    ))
                }
            });
            let client = Client::new(service, "ns");
            workspace_read_write_once(&client, "ns", &make_project(None))
                .await
                .expect("lecture du PVC workspace")
        }

        assert!(
            read_with(Some(vec!["ReadWriteOnce".to_string()])).await,
            "ReadWriteOnce ⇒ co-localisation obligatoire"
        );
        assert!(
            !read_with(Some(vec!["ReadWriteMany".to_string()])).await,
            "ReadWriteMany ⇒ ni affinité"
        );
        assert!(
            !read_with(None).await,
            "PVC sans spec ⇒ pas d'affinité (mode inconnu)"
        );
    }

    #[test]
    fn git_pod_template_volumes_et_mounts_fixes() {
        let project = make_project(None);
        let t = git_pod_template(&project, &make_ctx(), None, vec!["x".to_string()], None);
        let spec = pod_spec_of(&t);
        let vols = spec.volumes.as_ref().unwrap();
        assert_eq!(vols.len(), 2);
        assert_eq!(vols[0].name, "workspace");
        assert_eq!(
            vols[0].persistent_volume_claim.as_ref().unwrap().claim_name,
            "project-demo"
        );
        assert_eq!(vols[1].name, "home");
        assert_eq!(
            vols[1].persistent_volume_claim.as_ref().unwrap().claim_name,
            "owner-alice-home"
        );
        let mounts = spec.containers[0].volume_mounts.as_ref().unwrap();
        assert_eq!(mounts.len(), 2);
        assert_eq!(mounts[0].name, "workspace");
        assert_eq!(mounts[0].mount_path, "/workspace");
        assert_eq!(mounts[0].sub_path, None);
        assert_eq!(mounts[1].name, "home");
        assert_eq!(mounts[1].mount_path, "/home/vanyline");
        assert_eq!(mounts[1].sub_path, None);
    }

    #[test]
    fn git_pod_template_restart_policy_never() {
        let project = make_project(None);
        let ctx = make_ctx();
        let cmd = vec!["x".to_string()];
        let a = git_pod_template(&project, &ctx, None, cmd.clone(), None);
        let b = git_pod_template(&project, &ctx, Some(cmd.clone()), cmd, None);
        assert_eq!(pod_spec_of(&a).restart_policy.as_deref(), Some("Never"));
        assert_eq!(pod_spec_of(&b).restart_policy.as_deref(), Some("Never"));
    }

    #[test]
    fn init_job_caches_repetes_dans_l_ordre_de_la_spec() {
        let mut project = make_project(None);
        project.spec.caches = Some(vec![
            "pnpm".to_string(),
            "cargo".to_string(),
            "pnpm".to_string(),
        ]);
        let job = build_init_job(&project, &make_ctx());
        let spec = job.spec.as_ref().unwrap();
        let init = &pod_spec_of(&spec.template)
            .init_containers
            .as_ref()
            .unwrap()[0];
        let argv = init.command.as_ref().unwrap();
        let n = argv.len();
        assert_eq!(
            &argv[n - 6..],
            &[
                "--cache".to_string(),
                "pnpm".to_string(),
                "--cache".to_string(),
                "cargo".to_string(),
                "--cache".to_string(),
                "pnpm".to_string(),
            ]
        );
    }

    #[test]
    fn git_jobs_backoff_limit_3_et_ttl_3600() {
        let project = make_project(None);
        let ctx = make_ctx();
        let init = build_init_job(&project, &ctx);
        let fetch = build_fetch_cronjob(&project, &ctx);
        let purge = build_purge_job(&project, &ctx);
        let specs = [
            init.spec.unwrap(),
            fetch.spec.job_template.spec.unwrap(),
            purge.spec.unwrap(),
        ];
        for s in specs {
            assert_eq!(s.backoff_limit, Some(3));
            assert_eq!(s.ttl_seconds_after_finished, Some(3600));
        }
    }

    #[test]
    fn jobs_et_cronjob_owner_references_vers_project() {
        let project = make_project(None);
        let ctx = make_ctx();
        only_owner_ref_is_project(
            build_init_job(&project, &ctx)
                .metadata
                .owner_references
                .as_ref(),
        );
        only_owner_ref_is_project(
            build_fetch_cronjob(&project, &ctx)
                .metadata
                .owner_references
                .as_ref(),
        );
        only_owner_ref_is_project(
            build_purge_job(&project, &ctx)
                .metadata
                .owner_references
                .as_ref(),
        );
    }

    #[test]
    fn fetch_cronjob_concurrency_policy_non_posee_par_le_builder() {
        let project = make_project(None);
        let cj = build_fetch_cronjob(&project, &make_ctx());
        assert_eq!(cj.spec.concurrency_policy, None);
    }

    #[test]
    fn compute_status_json_omet_languages_et_detected_at() {
        let project = make_project(None);
        let status = compute_status(&project, true, None);
        assert!(status.languages.is_empty());
        assert!(status.detected_at.is_none());
        let envelope = serde_json::json!({ "status": status });
        let st = envelope["status"].as_object().expect("status objet");
        assert!(!st.contains_key("languages"), "languages doit être omis");
        assert!(!st.contains_key("detectedAt"), "detectedAt doit être omis");
    }

    #[test]
    fn compute_status_conditions_generation_et_transition() {
        let mut project = make_project(None);
        project.meta_mut().generation = Some(7);
        let before = k8s_openapi::jiff::Timestamp::now();
        let first = compute_status(&project, true, None);
        let second = compute_status(&project, true, None);
        let c1 = &first.conditions[0];
        assert_eq!(c1.observed_generation, Some(7));
        assert!(c1.last_transition_time.0 >= before);
        assert!(second.conditions[0].last_transition_time.0 >= c1.last_transition_time.0);
    }

    // Scenario project.sdd: les droits du home ne sont pas élargis à chaque montage
    // — sans OnRootMismatch, le kubelet ajoute g+rw à chaque montage et ssh refuse
    // la clé privée.
    #[test]
    fn les_droits_du_home_ne_sont_pas_elargis_a_chaque_montage() {
        let sc = sandbox_security_context();
        assert_eq!(
            sc.fs_group_change_policy.as_deref(),
            Some("OnRootMismatch"),
            "fsGroupChangePolicy doit valoir OnRootMismatch (sinon ssh refuse la clé privée)"
        );
    }

    // Scenario project.sdd: la date du dernier fetch — `lastFetch` du status
    // suit `status.lastSuccessfulTime` du CronJob de fetch ; absent du
    // CronJob (jamais réussi ou recréé sans historique), la valeur déjà
    // écrite dans le status du Project est conservée. Apiserver simulé
    // (`kube::Client::new` sur `tower::service_fn`), même motif que
    // namespace.sdd / application.sdd.
    #[tokio::test]
    async fn la_date_du_dernier_fetch() {
        const T: &str = "2026-12-26T10:00:00Z";
        let requests: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));

        // Étape 1 : projet cloné dont le CronJob n'a jamais réussi ⇒
        // `lastFetch` reste absent du patch de status.
        let client = fake_project_apiserver(requests.clone(), serde_json::json!({}));
        let ctx = Context {
            client,
            sandbox_image: "registry.example/vanyline-sandbox:latest".to_string(),
        };
        apply(&make_project(None), &ctx, "ns")
            .await
            .expect("étape 1 : CronJob sans historique");
        let body = status_patch_body(&requests);
        assert!(
            !body.contains(T),
            "étape 1 : lastFetch doit rester absent : {body}"
        );

        // Étape 2 : le CronJob réussit à T ⇒ le patch porte T.
        requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        let client = fake_project_apiserver(
            requests.clone(),
            serde_json::json!({ "lastSuccessfulTime": T }),
        );
        let ctx = Context {
            client,
            sandbox_image: "registry.example/vanyline-sandbox:latest".to_string(),
        };
        apply(&make_project(None), &ctx, "ns")
            .await
            .expect("étape 2 : CronJob réussi à T");
        let body = status_patch_body(&requests);
        assert!(
            body.contains(T),
            "étape 2 : lastFetch doit suivre le CronJob : {body}"
        );

        // Étape 3 : CronJob recréé sans historique, mais le status du
        // Project porte déjà T ⇒ la valeur déjà écrite est conservée.
        requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        let client = fake_project_apiserver(requests.clone(), serde_json::json!({}));
        let ctx = Context {
            client,
            sandbox_image: "registry.example/vanyline-sandbox:latest".to_string(),
        };
        let mut project = make_project(None);
        project.status = Some(ProjectStatus {
            last_fetch: Some(Time(
                T.parse::<k8s_openapi::jiff::Timestamp>()
                    .expect("horodatage RFC 3339"),
            )),
            ..Default::default()
        });
        apply(&project, &ctx, "ns")
            .await
            .expect("étape 3 : CronJob recréé sans historique");
        let body = status_patch_body(&requests);
        assert!(
            body.contains(T),
            "étape 3 : lastFetch déjà écrit doit être conservé : {body}"
        );
    }

    // Scenario project.sdd « changer l'URL prend effet tout de suite » (0.2.0,
    // changement d'URL du dépôt) : le CronJob existant porte l'ancienne URL —
    // ou aucune (`--repo` absent, CronJob d'avant 0.2.0) — ; le reconcile
    // patche le CronJob avec la nouvelle `--repo` ET crée le Job immédiat
    // `project-demo-seturl-<generation>` ; à URL égale, aucun Job n'est créé.
    // Apiserver simulé, même motif que `fake_project_apiserver`.
    #[tokio::test]
    async fn changer_l_url_prend_effet_tout_de_suite() {
        // Cas 1 : le CronJob existant porte l'ancienne URL.
        let recorded = reconcile_avec_cronjob_existex(Some(vec![
            "vanyline-maint".to_string(),
            "fetch".to_string(),
            "--workspace".to_string(),
            "/workspace".to_string(),
            "--repo".to_string(),
            "https://github.com/old/repo".to_string(),
        ]))
        .await;
        assert_changement_url_effectue(&recorded);

        // Cas 2 : le CronJob existant ne porte aucune URL (d'avant 0.2.0).
        let recorded = reconcile_avec_cronjob_existex(None).await;
        assert_changement_url_effectue(&recorded);

        // Cas 3 : à URL égale, aucun Job n'est créé.
        let recorded = reconcile_avec_cronjob_existex(Some(vec![
            "vanyline-maint".to_string(),
            "fetch".to_string(),
            "--workspace".to_string(),
            "/workspace".to_string(),
            "--repo".to_string(),
            "https://github.com/new/repo".to_string(),
        ]))
        .await;
        assert!(
            !recorded
                .iter()
                .any(|r| r.starts_with("POST /apis/batch/v1/namespaces/ns/jobs ")),
            "à URL égale, aucun Job seturl ne doit être créé : {recorded:?}"
        );
        assert!(
            recorded.iter().any(|r| {
                r.starts_with("PATCH /apis/batch/v1/namespaces/ns/cronjobs/project-demo-fetch ")
                    && r.contains("--repo")
                    && r.contains("https://github.com/new/repo")
            }),
            "le CronJob doit porter la nouvelle --repo : {recorded:?}"
        );
    }

    // Scenario project.sdd « l'URL n'a pas pu être appliquée » (0.2.0) bout-en-
    // bout : le Job seturl de la génération courante existe en échec
    // définitif ⇒ le patch de status porte `RepoUrlApplied` False/SetUrlFailed,
    // et la relecture porte bien sur le Job de la génération courante.
    #[tokio::test]
    async fn le_statut_rapporte_l_echec_du_job_seturl() {
        let requests: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let client = fake_seturl_failed_apiserver(requests.clone());
        let ctx = Context {
            client,
            sandbox_image: "registry.example/vanyline-sandbox:latest".to_string(),
        };
        let mut project = make_project(None);
        project.spec.repo_url = "https://github.com/new/repo".to_string();
        project.meta_mut().generation = Some(3);
        apply(&project, &ctx, "ns")
            .await
            .expect("reconcile du projet avec Job seturl en échec");
        let recorded = requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        assert!(
            recorded
                .iter()
                .any(|r| r
                    .starts_with("GET /apis/batch/v1/namespaces/ns/jobs/project-demo-seturl-3 ")),
            "le Job seturl de la génération courante doit être relu : {recorded:?}"
        );
        let body = status_patch_body(&requests);
        assert!(
            body.contains("RepoUrlApplied"),
            "le statut doit porter RepoUrlApplied : {body}"
        );
        assert!(
            body.contains("SetUrlFailed"),
            "la raison doit être SetUrlFailed : {body}"
        );
        assert!(
            !body.contains("sortie interne du Job"),
            "aucune sortie du Job dans le message : {body}"
        );
    }

    /// Réconcilie un projet cloné (generation 3) dont `spec.repoUrl` vaut
    /// `https://github.com/new/repo`, avec un `CronJob` de fetch existant dont
    /// l'argv init est passé en paramètre (`None` ⇒ pas d'initContainer —
    /// `CronJob` d'avant 0.2.0, sans `--repo`). Rend les requêtes enregistrées.
    async fn reconcile_avec_cronjob_existex(existing_argv: Option<Vec<String>>) -> Vec<String> {
        let requests: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let client = fake_url_change_apiserver(requests.clone(), existing_argv);
        let ctx = Context {
            client,
            sandbox_image: "registry.example/vanyline-sandbox:latest".to_string(),
        };
        let mut project = make_project(None);
        project.spec.repo_url = "https://github.com/new/repo".to_string();
        project.meta_mut().generation = Some(3);
        apply(&project, &ctx, "ns")
            .await
            .expect("reconcile du changement d'URL");
        requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Le `CronJob` est patché avec `--repo` sur la nouvelle URL, et le Job
    /// immédiat `project-demo-seturl-3` est créé.
    fn assert_changement_url_effectue(recorded: &[String]) {
        assert!(
            recorded.iter().any(|r| {
                r.starts_with("PATCH /apis/batch/v1/namespaces/ns/cronjobs/project-demo-fetch ")
                    && r.contains("--repo")
                    && r.contains("https://github.com/new/repo")
            }),
            "le CronJob doit porter --repo avec la nouvelle URL : {recorded:?}"
        );
        assert!(
            recorded.iter().any(|r| {
                r.starts_with("POST /apis/batch/v1/namespaces/ns/jobs ")
                    && r.contains("project-demo-seturl-3")
            }),
            "un Job project-demo-seturl-<generation> doit être créé : {recorded:?}"
        );
    }

    /// Apiserver simulé pour le Scenario « changer l'URL prend effet tout de
    /// suite » : enregistre chaque requête (`METHODE chemin corps`) ; le
    /// `CronJob` de fetch existant porte l'argv init passé en paramètre
    /// (`None` ⇒ pas d'initContainer) ; le POST de création de Job répond un
    /// Job `batch/v1` désérialisable.
    fn fake_url_change_apiserver(
        requests: Arc<Mutex<Vec<String>>>,
        existing_argv: Option<Vec<String>>,
    ) -> Client {
        let service = tower::service_fn(move |req: http::Request<kube::client::Body>| {
            let requests = requests.clone();
            let existing_argv = existing_argv.clone();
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
                Ok::<_, std::convert::Infallible>(fake_url_change_response(
                    &path,
                    existing_argv.as_deref(),
                ))
            }
        });
        Client::new(service, "ns")
    }

    /// Corps du patch de status du Project (`demo`) dans les requêtes
    /// enregistrées par l'apiserver simulé.
    fn status_patch_body(requests: &Arc<Mutex<Vec<String>>>) -> String {
        const NEEDLE: &str =
            "PATCH /apis/vanyline.solidite.fr/v1alpha1/namespaces/ns/projects/demo/status ";
        let recorded = requests.lock().unwrap_or_else(PoisonError::into_inner);
        match recorded.iter().find_map(|r| r.strip_prefix(NEEDLE)) {
            Some(body) => body.to_string(),
            None => panic!("patch de status attendu, enregistré : {recorded:?}"),
        }
    }

    /// Apiserver simulé pour `apply` : enregistre chaque requête
    /// (`METHODE chemin corps`) ; répond au Namespace d'entrée (label
    /// `app-namespace` ⇒ `media`), à l'Owner prêt (`status.pvcName` posé), au
    /// Job init réussi (`succeeded: 1` ⇒ `cloned`), et au `CronJob` de fetch
    /// avec le `status` passé en paramètre (historique ou non).
    fn fake_project_apiserver(
        requests: Arc<Mutex<Vec<String>>>,
        cronjob_status: serde_json::Value,
    ) -> Client {
        let service = tower::service_fn(move |req: http::Request<kube::client::Body>| {
            let requests = requests.clone();
            let cronjob_status = cronjob_status.clone();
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
                Ok::<_, std::convert::Infallible>(fake_project_response(&path, &cronjob_status))
            }
        });
        Client::new(service, "ns")
    }

    /// argv fetch complet porté par le `CronJob` de l'apiserver simulé —
    /// aligné sur `build_fetch_cronjob`.
    fn fake_fetch_argv() -> Vec<String> {
        [
            "vanyline-maint",
            "fetch",
            "--workspace",
            "/workspace",
            "--repo",
            "https://github.com/owner/repo",
        ]
        .iter()
        .map(|arg| (*arg).to_string())
        .collect()
    }

    /// Corps du `CronJob` de fetch de l'apiserver simulé ; `init_argv` `None`
    /// ⇒ pas d'initContainer (`CronJob` d'avant 0.2.0, sans `--repo`). La clé
    /// `status` est ajoutée par l'appelant.
    fn fake_fetch_cronjob_body(init_argv: Option<Vec<String>>) -> serde_json::Value {
        let init_containers = init_argv.map(|argv| {
            serde_json::json!([
                { "name": "git", "image": "i", "command": argv }
            ])
        });
        serde_json::json!({
            "apiVersion": "batch/v1",
            "kind": "CronJob",
            "metadata": { "name": "project-demo-fetch", "namespace": "ns" },
            "spec": {
                "schedule": "@every 1h",
                "jobTemplate": {
                    "spec": {
                        "template": {
                            "spec": {
                                "initContainers": init_containers,
                                "containers": [ { "name": "git", "image": "i" } ]
                            }
                        }
                    }
                }
            }
        })
    }

    /// Réponse 200 au corps JSON adapté au chemin demandé — `kind`/`apiVersion`
    /// exacts et champs requis selon le type désérialisé par kube.
    fn fake_project_response(
        path: &str,
        cronjob_status: &serde_json::Value,
    ) -> http::Response<kube::client::Body> {
        let body = if path == "/api/v1/namespaces/ns" {
            serde_json::json!({
                "apiVersion": "v1",
                "kind": "Namespace",
                "metadata": {
                    "name": "ns",
                    "labels": { "vanyline.solidite.fr/app-namespace": "media" }
                }
            })
        } else if path.ends_with("/owners/alice") {
            serde_json::json!({
                "apiVersion": "vanyline.solidite.fr/v1alpha1",
                "kind": "Owner",
                "metadata": { "name": "alice", "namespace": "media" },
                "spec": {},
                "status": { "pvcName": "owner-alice-home" }
            })
        } else if path.ends_with("/jobs/project-demo-init") {
            serde_json::json!({
                "apiVersion": "batch/v1",
                "kind": "Job",
                "metadata": { "name": "project-demo-init", "namespace": "ns" },
                "status": { "succeeded": 1 }
            })
        } else if path.contains("/jobs/project-demo-seturl-") {
            // Job seturl de la génération courante (Must project.sdd « Échec
            // du changement d'URL ») : existant sans issue définitive — le
            // statut ne porte alors pas de condition `RepoUrlApplied`.
            serde_json::json!({
                "apiVersion": "batch/v1",
                "kind": "Job",
                "metadata": { "name": "project-demo-seturl", "namespace": "ns" },
                "spec": {
                    "template": {
                        "spec": {
                            "containers": [ { "name": "git", "image": "i" } ],
                            "restartPolicy": "Never"
                        }
                    }
                }
            })
        } else if path.contains("/cronjobs/project-demo-fetch") {
            let mut cronjob = fake_fetch_cronjob_body(Some(fake_fetch_argv()));
            cronjob["status"] = cronjob_status.clone();
            cronjob
        } else if path.contains("/projects/demo/status") {
            serde_json::json!({
                "apiVersion": "vanyline.solidite.fr/v1alpha1",
                "kind": "Project",
                "metadata": { "name": "demo", "namespace": "ns" },
                "spec": { "owner": "alice", "repoUrl": "https://github.com/owner/repo" },
                "status": { "cloned": true }
            })
        } else if path.ends_with("/sandboxes") {
            serde_json::json!({
                "apiVersion": "vanyline.solidite.fr/v1alpha1",
                "kind": "SandboxList",
                "metadata": {},
                "items": []
            })
        } else if path.ends_with("/persistentvolumeclaims/project-demo") {
            serde_json::json!({
                "apiVersion": "v1",
                "kind": "PersistentVolumeClaim",
                "metadata": { "name": "project-demo", "namespace": "ns" }
            })
        } else if path.ends_with("/serviceaccounts/project-demo-maint") {
            serde_json::json!({
                "apiVersion": "v1",
                "kind": "ServiceAccount",
                "metadata": { "name": "project-demo-maint", "namespace": "ns" }
            })
        } else if path.ends_with("/roles/project-demo-maint") {
            serde_json::json!({
                "apiVersion": "rbac.authorization.k8s.io/v1",
                "kind": "Role",
                "metadata": { "name": "project-demo-maint", "namespace": "ns" },
                "rules": []
            })
        } else if path.ends_with("/rolebindings/project-demo-maint") {
            serde_json::json!({
                "apiVersion": "rbac.authorization.k8s.io/v1",
                "kind": "RoleBinding",
                "metadata": { "name": "project-demo-maint", "namespace": "ns" },
                "roleRef": {
                    "apiGroup": "rbac.authorization.k8s.io",
                    "kind": "Role",
                    "name": "project-demo-maint"
                },
                "subjects": []
            })
        } else {
            serde_json::json!({
                "apiVersion": "v1",
                "kind": "Object",
                "metadata": { "name": "x", "namespace": "ns" }
            })
        };
        let bytes = serde_json::to_vec(&body).expect("JSON sérialisable");
        http::Response::new(kube::client::Body::from(bytes))
    }

    /// Réponse 200 au corps JSON adapté au chemin — les chemins communs sont
    /// délégués à `fake_project_response` ; seuls le `CronJob` de fetch
    /// (paramétré par l'argv existant) et le POST de création du Job seturl
    /// diffèrent.
    fn fake_url_change_response(
        path: &str,
        existing_argv: Option<&[String]>,
    ) -> http::Response<kube::client::Body> {
        let body = if path.contains("/cronjobs/project-demo-fetch") {
            fake_fetch_cronjob_body(existing_argv.map(<[String]>::to_vec))
        } else if path.ends_with("/jobs") {
            // POST de création du Job seturl — réponse Job désérialisable.
            serde_json::json!({
                "apiVersion": "batch/v1",
                "kind": "Job",
                "metadata": { "name": "project-demo-seturl-3", "namespace": "ns" },
                "spec": {
                    "template": {
                        "spec": {
                            "containers": [ { "name": "git", "image": "i" } ],
                            "restartPolicy": "Never"
                        }
                    }
                }
            })
        } else {
            return fake_project_response(path, &serde_json::json!({}));
        };
        let bytes = serde_json::to_vec(&body).expect("JSON sérialisable");
        http::Response::new(kube::client::Body::from(bytes))
    }

    /// Apiserver simulé pour le Scenario « l'URL n'a pas pu être appliquée » :
    /// même motif que `fake_url_change_apiserver`, mais le GET du Job seturl
    /// répond un Job en échec définitif (condition `Failed`/`True`, avec une
    /// sortie interne qui ne doit jamais figurer dans le message du statut).
    fn fake_seturl_failed_apiserver(requests: Arc<Mutex<Vec<String>>>) -> Client {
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
                let body = if path.ends_with("/jobs/project-demo-seturl-3") {
                    serde_json::json!({
                        "apiVersion": "batch/v1",
                        "kind": "Job",
                        "metadata": { "name": "project-demo-seturl-3", "namespace": "ns" },
                        "status": {
                            "failed": 3,
                            "conditions": [
                                {
                                    "type": "Failed",
                                    "status": "True",
                                    "message": "sortie interne du Job",
                                    "lastTransitionTime": "2026-12-31T00:00:00Z"
                                }
                            ]
                        }
                    })
                } else {
                    return Ok::<_, std::convert::Infallible>(fake_url_change_response(
                        &path, None,
                    ));
                };
                let bytes = serde_json::to_vec(&body).expect("JSON sérialisable");
                Ok::<_, std::convert::Infallible>(http::Response::new(kube::client::Body::from(
                    bytes,
                )))
            }
        });
        Client::new(service, "ns")
    }
}
