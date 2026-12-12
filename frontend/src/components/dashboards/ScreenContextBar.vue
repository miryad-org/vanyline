<script setup lang="ts">
// ScreenContextBar.sdd — bandeau de contexte des écrans `project` et `sandbox` : il rend
// l'en-tête qu'avaient ProjectDashboard.vue et SandboxOverview.vue (retirés en G7) et que
// les tableaux par défaut ne portent pas : qui est le projet ou la sandbox, dans quel état,
// et comment en sortir ou l'ouvrir. Les données passent par `useDashboardData()` (projet)
// et le client d'API (sandbox, forme complète) ; la phase vient du flux d'états, jamais
// d'un calcul client ; la sandbox n'est jamais appelée directement. Les noms sont encodés
// dans les URL (routes nommées : vue-router encode les paramètres). Erreurs de suspension
// et d'ouverture VS Code affichées dans le bandeau. Utilisable à 360 px, sans défilement
// horizontal (en-têtes qui s'enroulent).

import { computed, ref } from 'vue';
import { RouterLink, useRouter } from 'vue-router';
import { createApiClient } from '../../api/client';
import { openInVsCode } from '../../api/vscode';
import { useSandboxState } from '../../composables/useSandboxState';
import { useDashboardData } from './useDashboardData';
import { LG_MIN_WIDTH, useViewportWidth } from './viewport';
import ErrorCard from '../common/ErrorCard.vue';

const props = defineProps<{
  /** Écran porteur du bandeau : projet ou sandbox. */
  scope: 'project' | 'sandbox';
  /** Nom du projet de l'écran. */
  projectName: string;
  /** Nom K8s de la CR de la sandbox (écran sandbox). */
  sandboxName?: string;
}>();

/** Forme réelle d'une sandbox (branches, suspension et VS Code vivent dans la spec, lus
 *  tels quels depuis l'API — comme l'ancienne vue de sandbox). */
interface Sandbox {
  metadata: { name: string };
  spec: { project: string; branch: string; suspended?: boolean; vscode?: boolean };
  status?: { phase?: string | null };
}

const router = useRouter();
const client = createApiClient();
const data = useDashboardData();
const { phases } = useSandboxState();

const segment = (s: string): string => encodeURIComponent(s);

// --- Écran projet : nom, dépôt, branche par défaut, état de clonage -----------------

const projectState = computed(() =>
  props.scope === 'project' ? data.project(props.projectName).value : null,
);
const project = computed(() =>
  projectState.value !== null && projectState.value.status === 'ready'
    ? projectState.value.value
    : null,
);
const projectError = computed(() =>
  projectState.value !== null && projectState.value.status === 'error'
    ? projectState.value.message
    : null,
);

/** État de clonage : libellé texte (jamais la couleur seule). */
const cloneLabel = computed<string>(() => {
  const cloned = project.value?.status?.cloned;
  if (cloned === true) return 'Cloné';
  if (cloned === false) return 'Clonage en cours';
  return '—';
});

function goHome(): void {
  void router.push({ name: 'home' });
}

// --- Écran sandbox : phase en direct, suspension, VS Code, IDE ----------------------

const sandbox = ref<Sandbox | null>(null);
const sandboxError = ref<string | null>(null);
const suspendError = ref<string | null>(null);
const vscodeError = ref<string | null>(null);

/** Phase K8s : le flux d'états prime sur la valeur lue au chargement (jamais un calcul
 *  client). */
const phase = computed<string | null>(() => {
  if (props.sandboxName === undefined) return null;
  return phases.value.get(props.sandboxName) ?? sandbox.value?.status?.phase ?? null;
});
const isRunning = computed(() => phase.value === 'Running');

const width = useViewportWidth();
const wideEnough = computed(() => width.value >= LG_MIN_WIDTH);

async function loadSandbox(): Promise<void> {
  if (props.sandboxName === undefined) return;
  try {
    sandbox.value = await client.get<Sandbox>(
      `/api/sandboxes/${segment(props.sandboxName)}`,
    );
    sandboxError.value = null;
  } catch (err) {
    sandboxError.value = err instanceof Error ? err.message : String(err);
  }
}

if (props.scope === 'sandbox') void loadSandbox();

async function toggleSuspend(): Promise<void> {
  if (props.sandboxName === undefined || sandbox.value === null) return;
  suspendError.value = null;
  try {
    await client.post<unknown>(`/api/sandboxes/${segment(props.sandboxName)}/suspend`, {
      suspended: !sandbox.value.spec.suspended,
    });
    await loadSandbox();
  } catch (err) {
    suspendError.value = err instanceof Error ? err.message : String(err);
  }
}

/** Titre du bouton VS Code : pourquoi il est désactivé, sinon rien. */
const vscodeTitle = computed(() => {
  if (!isRunning.value) return "VS Code nécessite une sandbox en cours d'exécution";
  if (!wideEnough.value) return "VS Code nécessite une fenêtre d'au moins 1024 px de large";
  return undefined;
});

/** Ouvre VS Code dans un nouvel onglet (api/vscode.sdd) : ouvrir cet onglet est une
 *  navigation, pas un appel à la sandbox. Un échec s'affiche dans le bandeau. */
async function openVsCode(): Promise<void> {
  if (props.sandboxName === undefined) return;
  vscodeError.value = null;
  try {
    await openInVsCode(props.sandboxName);
  } catch (err) {
    // `message` seul : celui d'un onglet bloqué est écrit pour l'utilisateur.
    vscodeError.value = err instanceof Error ? err.message : String(err);
  }
}
</script>

<template>
  <header data-test="context-bar" class="context-bar">
    <div class="context-bar__row">
      <RouterLink
        v-if="scope === 'sandbox'"
        data-test="back-to-project"
        class="context-bar__back"
        :to="{ name: 'project', params: { projectName } }"
        :aria-label="`Retour au projet ${projectName}`"
      >
        ← Retour au projet {{ projectName }}
      </RouterLink>
      <div class="context-bar__main">
        <h1 v-if="scope === 'sandbox'" data-test="sandbox-name" class="context-bar__title">
          {{ sandboxName }}
        </h1>
        <h1 v-else data-test="project-name" class="context-bar__title">{{ projectName }}</h1>

        <!-- Écran projet : dépôt, branche par défaut, état de clonage. -->
        <template v-if="scope === 'project'">
          <p v-if="project?.spec?.repoUrl" class="context-bar__meta">
            <span data-test="project-repo" class="context-bar__mono">{{ project.spec.repoUrl }}</span>
            <span
              v-if="project.spec.defaultBranch"
              data-test="project-default-branch"
              class="context-bar__mono"
            >
              · {{ project.spec.defaultBranch }}
            </span>
          </p>
          <p data-test="project-state" class="context-bar__meta">
            <span
              class="context-bar__dot"
              :class="project?.status?.cloned === true ? 'context-bar__dot--ok' : 'context-bar__dot--warn'"
              aria-hidden="true"
            ></span>
            {{ cloneLabel }}
          </p>
        </template>

        <!-- Écran sandbox : projet, branche, phase. -->
        <template v-else>
          <p class="context-bar__meta">
            Projet <span data-test="project">{{ projectName }}</span>
            · branche <span data-test="branch">{{ sandbox?.spec.branch ?? '—' }}</span>
          </p>
        </template>
      </div>
      <span
        v-if="scope === 'sandbox'"
        data-test="phase"
        class="context-bar__phase"
        :class="`context-bar__phase--${phase === 'Running' ? 'ok' : 'muted'}`"
      >
        {{ phase ?? '—' }}
      </span>
    </div>

    <div class="context-bar__actions">
      <button v-if="scope === 'project'" type="button" data-test="context-back" class="scb-btn" @click="goHome">
        Retour
      </button>
      <template v-else>
        <button
          type="button"
          class="scb-btn"
          data-test="suspend"
          :disabled="sandbox === null"
          @click="toggleSuspend"
        >
          {{ sandbox?.spec.suspended ? 'Reprendre' : 'Suspendre' }}
        </button>
        <button
          v-if="sandbox?.spec.vscode"
          type="button"
          class="scb-btn"
          data-test="vscode-open"
          :disabled="!isRunning || !wideEnough"
          :title="vscodeTitle"
          @click="openVsCode"
        >
          Ouvrir dans VS Code
        </button>
        <RouterLink
          v-if="wideEnough"
          data-test="ide-link"
          class="scb-btn"
          :to="{ name: 'ide', params: { projectName, sandboxName } }"
        >
          Ouvrir l'IDE
        </RouterLink>
        <div v-else data-test="ide-disabled" class="context-bar__ide-unavailable">
          <button type="button" class="scb-btn" disabled>Ouvrir l'IDE</button>
          <p>L'IDE nécessite une fenêtre d'au moins 1024 px de large.</p>
        </div>
      </template>
    </div>

    <ErrorCard v-if="projectError" :message="projectError" />
    <ErrorCard v-if="sandboxError" :message="sandboxError" />
    <ErrorCard v-if="suspendError" :message="suspendError" />
    <ErrorCard v-if="vscodeError" :message="vscodeError" />
  </header>
</template>

<style scoped>
.context-bar {
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
  padding: 12px 16px;
  border-bottom: 1px solid var(--border, #d1d9e0);
  background: var(--surface, #ffffff);
}

.context-bar__row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px;
  min-width: 0;
}

.context-bar__back {
  font-size: 13px;
  color: var(--accent-text, #0969da);
  overflow-wrap: anywhere;
}

.context-bar__main {
  flex: 1 1 200px;
  min-width: 0;
}

.context-bar__title {
  margin: 0;
  font-size: 18px;
  font-weight: 600;
  overflow-wrap: anywhere;
}

.context-bar__meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  margin: 0;
  font-size: 12px;
  color: var(--muted, #59636e);
  overflow-wrap: anywhere;
}

.context-bar__mono {
  font-family: var(--font-mono, monospace);
}

.context-bar__dot {
  display: inline-block;
  flex: none;
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--muted, #59636e);
}

.context-bar__dot--ok {
  background: var(--ok, #1a7f37);
}

.context-bar__dot--warn {
  background: var(--warn, #9a6700);
}

.context-bar__phase {
  padding: 2px 10px;
  border-radius: 999px;
  border: 1px solid var(--border, #d1d9e0);
  font-size: 12px;
  white-space: nowrap;
}

.context-bar__phase--ok {
  border-color: var(--ok, #1a7f37);
  color: var(--ok, #1a7f37);
}

.context-bar__phase--muted {
  color: var(--muted, #59636e);
}

.context-bar__actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.context-bar__ide-unavailable {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.context-bar__ide-unavailable p {
  margin: 0;
  font-size: 12px;
  color: var(--muted, #59636e);
  overflow-wrap: anywhere;
}

.scb-btn {
  min-height: var(--ctl-h, 32px);
  padding: 0 12px;
  border: 1px solid var(--border, #d1d9e0);
  border-radius: 8px;
  background: var(--surface-2, #f6f8fa);
  color: var(--text, inherit);
  font: inherit;
  font-size: 13px;
  cursor: pointer;
}

.scb-btn:disabled {
  color: var(--muted, #59636e);
  cursor: not-allowed;
}

.scb-btn:focus-visible {
  outline: 2px solid var(--accent, #4c6ef5);
  outline-offset: 2px;
}
</style>