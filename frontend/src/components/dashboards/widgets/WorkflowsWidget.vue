<script setup lang="ts">
// WorkflowsWidget.sdd — widget `workflows` : les workflows du projet (portée projet et
// sandbox), création, édition, suppression, lancement. Réutilise WorkflowList,
// LaunchDialog et WorkflowEditor (../../workflows/workflows.sdd) ; la LISTE passe par
// `useDashboardData` (client adapté : une clé demandée par plusieurs widgets n'émet
// qu'une requête), les mutations sont des gestes de l'utilisateur vers le client de
// l'app. Sur un écran de sandbox, la liste est filtrée sur la portée sandbox. 503 du
// moteur : « Moteur de workflow indisponible », jamais une erreur brute. Le contenu d'un
// script de workflow n'est jamais affiché dans la liste.

import { computed, ref } from 'vue';
import type { RunLaunch, Workflow, WorkflowCreate, WorkflowScope, WorkflowSummary, WorkflowUpdate } from '@vanyline/protocol';
import { ApiError, createApiClient } from '../../../api/client';
import {
  EngineUnavailable,
  createWorkflowsClient,
  type WorkflowsClient,
} from '../../../api/workflowsClient';
import { useDashboardData, type SandboxView } from '../useDashboardData';
import WorkflowList from '../../workflows/WorkflowList.vue';
import WorkflowEditor from '../../workflows/WorkflowEditor.vue';
import LaunchDialog from '../../workflows/LaunchDialog.vue';
import DialogShell from '../../common/DialogShell.vue';
import WidgetHeader from '../../common/WidgetHeader.vue';

const props = defineProps<{
  config?: unknown;
  /** Projet de l'écran — EXIGÉ par ce widget (le registre refuse le montage sans lui). */
  project?: string;
  /** Nom K8s de la sandbox : sur un écran de sandbox, portée sandbox seulement. */
  sandbox?: string;
}>();

const data = useDashboardData();
const client = createApiClient();
const wfClient = createWorkflowsClient(client);

/** Libellé dédié du 503 moteur (dashboards.sdd : pas d'erreur brute du serveur). */
const ENGINE_UNAVAILABLE_LABEL = 'Moteur de workflow indisponible';

/** Client dont la LISTE est lue dans le store partagé (`useDashboardData`) : la première
 *  lecture est dédoublonnée, les 503 deviennent `EngineUnavailable` (état porté). Le
 *  détail, les mutations et le lancement passent par le client de l'app (gestes). */
const shared = computed<WorkflowsClient>(() => {
  const project = props.project ?? '';
  const state = data.workflows(project);
  const key = `workflows:${project}`;
  return {
    ...wfClient,
    listWorkflows: async () => {
      // Le premier accès déclenche la première lecture du store.
      if (state.value.status === 'loading') {
        // `refresh` joint la lecture en cours (dédoublonnée par entrée).
        await data.refresh(key);
      }
      const s = state.value;
      if (s.status === 'ready') return s.value;
      if (s.status === 'engine-unavailable') throw new EngineUnavailable(ENGINE_UNAVAILABLE_LABEL);
      throw new ApiError(0, undefined, s.status === 'error' ? s.message : 'liste illisible');
    },
  };
});

/** Portée imposée sur un écran de sandbox : la liste ne montre que la portée sandbox. */
const fixedScope = computed(() => (props.sandbox !== undefined ? ('sandbox' as const) : undefined));

/** Sandboxes du projet pour le lancement : LaunchDialog ne propose que les `Running`. */
const launchSandboxes = computed(() => {
  if (props.project === undefined) return [];
  const s = data.sandboxes(props.project).value;
  if (s.status !== 'ready') return [];
  return s.value.map((sb) => ({ name: sb.metadata.name, phase: sb.phase ?? undefined }));
});

/** Sandbox de l'écran (écran sandbox) : sa phase en direct (flux d'états, via le store). */
const screenSandbox = computed<SandboxView | null>(() => {
  if (props.sandbox === undefined || props.project === undefined) return null;
  const s = data.sandboxes(props.project).value;
  if (s.status !== 'ready') return null;
  return s.value.find((sb) => sb.metadata.name === props.sandbox) ?? null;
});
const screenSandboxRunning = computed(() => screenSandbox.value?.phase === 'Running');

// Écran sandbox : la lecture des sandboxes du projet part dès le montage — le blocage
// du lancement ne dépend pas d'un clic survenu avant la fin du chargement.
if (props.sandbox !== undefined && props.project !== undefined) {
  data.sandboxes(props.project);
}

// --- Cycle liste / éditeur / lancement ------------------------------------------

/** Incrémenté après une mutation : remonte WorkflowList (liste relue par le store). */
const listKey = ref(0);

const editorOpen = ref(false);
const editingWorkflow = ref<Workflow | null>(null);
const editorSaving = ref(false);
const editorError = ref<unknown>(null);

const launchOpen = ref(false);
const launchTarget = ref<WorkflowSummary | null>(null);
/** Explication d'un lancement bloqué (écran sandbox, sandbox pas `Running`). */
const launchBlocked = ref<string | null>(null);

/** Portée du lancement : sur un écran de sandbox, toujours la portée sandbox (la liste
 *  n'en montre que celle-ci) ; sinon celle du workflow lancé. */
const launchScope = computed<WorkflowScope>(() =>
  props.sandbox !== undefined ? 'sandbox' : (launchTarget.value?.scope ?? 'project'),
);

function describeActionError(err: unknown): string {
  if (err instanceof EngineUnavailable) return ENGINE_UNAVAILABLE_LABEL;
  return err instanceof ApiError ? err.message : String(err);
}

/** Relit la clé partagée des workflows du projet (geste de l'utilisateur). */
async function refreshWorkflows(): Promise<void> {
  if (props.project === undefined) return;
  await data.refresh(`workflows:${props.project}`);
  listKey.value += 1;
}

function onCreateWorkflow(): void {
  editingWorkflow.value = null;
  editorError.value = null;
  editorOpen.value = true;
}

async function onEditWorkflow(id: number): Promise<void> {
  if (props.project === undefined) return;
  try {
    editingWorkflow.value = await wfClient.getWorkflow(props.project, id);
    editorError.value = null;
    editorOpen.value = true;
  } catch (err) {
    editorError.value = describeActionError(err);
    editorOpen.value = true;
  }
}

async function onSaveWorkflow(body: WorkflowCreate | WorkflowUpdate): Promise<void> {
  if (props.project === undefined) return;
  editorSaving.value = true;
  editorError.value = null;
  try {
    if (editingWorkflow.value !== null) {
      await wfClient.updateWorkflow(props.project, editingWorkflow.value.id, body as WorkflowUpdate);
    } else {
      await wfClient.createWorkflow(props.project, body as WorkflowCreate);
    }
    editorOpen.value = false;
    await refreshWorkflows();
  } catch (err) {
    editorError.value = err instanceof EngineUnavailable ? ENGINE_UNAVAILABLE_LABEL : err;
  } finally {
    editorSaving.value = false;
  }
}

function onLaunch(workflow: WorkflowSummary): void {
  // Écran sandbox : le lancement vise CETTE sandbox ; elle doit être `Running`, sinon
  // l'action est bloquée avec une explication (ancien écran de vue de sandbox).
  if (props.sandbox !== undefined && !screenSandboxRunning.value) {
    launchBlocked.value = `La sandbox ${props.sandbox} n'est pas Running : le lancement est désactivé.`;
    return;
  }
  launchBlocked.value = null;
  launchTarget.value = workflow;
  launchOpen.value = true;
}

async function onLaunched(_run: RunLaunch): Promise<void> {
  // Le widget `runs` du même tableau relit sa clé (un run vient d'être créé).
  const key =
    props.sandbox !== undefined
      ? `runs:sandbox:${props.sandbox}`
      : props.project !== undefined
        ? `runs:project:${props.project}`
        : 'runs:all';
  await data.refresh(key);
}
</script>

<template>
  <div class="workflows-widget" data-widget="workflows">
    <p v-if="project === undefined" class="ww-error" role="alert">
      Le widget workflows exige un projet.
    </p>
    <template v-else>
      <!-- En-tête du bloc (WorkflowsWidget.sdd, Scenario « en-tête et vide du bloc ») :
           le titre et l'action d'ajout « + » vivent ici ; la liste est embarquée (sans
           son propre en-tête ni grand cadre vide). -->
      <WidgetHeader title="Workflows" add-label="Nouveau workflow" @add="onCreateWorkflow" />
      <WorkflowList
        :key="listKey"
        :project="project"
        :client="shared"
        :fixed-scope="fixedScope"
        embedded
        @create="onCreateWorkflow"
        @edit="onEditWorkflow"
        @launch="onLaunch"
        @delete="refreshWorkflows"
      />
    </template>

    <DialogShell
      v-model:open="editorOpen"
      :title="editingWorkflow ? 'Éditer le workflow' : 'Nouveau workflow'"
    >
      <WorkflowEditor
        :workflow="editingWorkflow"
        :saving="editorSaving"
        :error="editorError"
        @save="onSaveWorkflow"
        @cancel="editorOpen = false"
      />
    </DialogShell>

    <p
      v-if="launchBlocked !== null"
      data-test="launch-blocked"
      class="ww-warning"
      role="alert"
    >
      {{ launchBlocked }}
    </p>

    <LaunchDialog
      v-if="launchTarget !== null && project !== undefined"
      v-model:open="launchOpen"
      :project="project"
      :workflow="launchTarget"
      :scope="launchScope"
      :fixed-sandbox="sandbox"
      :sandboxes="launchSandboxes"
      @launched="onLaunched"
    />
  </div>
</template>

<style scoped>
.workflows-widget {
  min-width: 0;
  overflow-x: hidden;
}

.ww-error {
  color: var(--err, #cf222e);
  font-size: 13px;
}

.ww-warning {
  margin: 0 0 10px;
  padding: 6px 10px;
  border: 1px solid var(--warn, #9a6700);
  border-radius: 8px;
  color: var(--warn, #9a6700);
  font-size: 13px;
  overflow-wrap: anywhere;
}
</style>