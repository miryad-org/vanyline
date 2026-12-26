<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { RouterLink, useRoute } from 'vue-router';
import type { CheckStatus, HealthState } from '@vanyline/protocol';
import { createApiClient } from '../api/client';
import { createWorkflowsClient } from '../api/workflowsClient';
import { useSandboxState } from '../composables/useSandboxState';
import AppBreadcrumb from './AppBreadcrumb.vue';

defineProps<{ extended?: boolean }>();

/** Intervalles d'interrogation de la santé du code (ide.sdd, sandbox-overview.sdd). */
const POLL_BUSY_MS = 10_000;
const POLL_IDLE_MS = 30_000;

const route = useRoute();
const client = createApiClient();
const workflows = createWorkflowsClient(client);
/** Flux d'états : la phase lue par le flux prime sur la valeur lue au chargement. */
const { phases } = useSandboxState();

/** Sandbox et projet de la route IDE ; `null` hors IDE (pas d'indicateur). */
const sandboxName = computed<string | null>(() =>
  route.name === 'ide' && typeof route.params.sandboxName === 'string'
    ? route.params.sandboxName
    : null,
);
const projectName = computed<string>(() =>
  typeof route.params.projectName === 'string' ? route.params.projectName : '',
);

/** Vue d'ensemble de la même sandbox (chemin, pas nom de route : la barre d'état ne dépend pas du routeur complet). */
const overviewPath = computed<string>(
  () =>
    `/p/${encodeURIComponent(projectName.value)}/s/${encodeURIComponent(sandboxName.value ?? '')}/overview`,
);

/** Forme réelle d'une sandbox rendue par `GET /api/sandboxes/<nom>` : la branche vit
 *  dans la spec, la phase dans le statut — lus tels quels, jamais recalculés (ide.sdd,
 *  Scenario « barre d'état sans valeur factice »). Champs optionnels : une lecture
 *  partielle ou en échec laisse l'élément absent, jamais une erreur. */
interface Sandbox {
  metadata?: { name?: string };
  spec?: { branch?: string };
  status?: { phase?: string | null };
}

const sandbox = ref<Sandbox | null>(null);

/** Branche de la sandbox ; `null` quand la lecture échoue ou qu'aucune branche n'est
 *  renseignée — l'élément est alors absent, jamais une valeur de remplacement. */
const branch = computed<string | null>(() => sandbox.value?.spec?.branch || null);

/** Phase K8s : le flux d'états prime sur la valeur lue au chargement (jamais un
 *  calcul côté client). */
const phase = computed<string | null>(() => {
  const name = sandboxName.value;
  if (name === null) return null;
  return phases.value.get(name) ?? sandbox.value?.status?.phase ?? null;
});

const health = ref<HealthState | null>(null);
const healthError = ref<string | null>(null);
let timer: ReturnType<typeof setTimeout> | undefined;

/** Chaque état de santé porte un symbole avec son texte : l'état se lit sans couleur
 *  (ide.sdd, Scenario « barre d'état lisible » — jamais de vert ou d'orange sur le
 *  fond `--accent`). */
const statusLabels: Record<CheckStatus, string> = {
  passed: '✓ réussi',
  failed: '✗ échec',
  errored: '⚠ erreur',
  skipped: '– ignoré',
};

/** Statut global lu tel quel depuis `summary` (dérivé par la sandbox, jamais recalculé). */
const statusText = computed<string | null>(() => {
  const status = health.value?.summary?.status;
  return status === undefined ? null : statusLabels[status];
});

const coverageText = computed<string | null>(() => {
  const percent = health.value?.summary?.coverage_percent;
  if (percent === undefined) return null;
  if (percent === null) return 'couverture n/d';
  return `${Number.isInteger(percent) ? percent : percent.toFixed(1)} %`;
});

const freshness = computed<{ label: string } | null>(() => {
  switch (health.value?.phase) {
    case 'computing':
      return { label: '… calcul en cours' };
    case 'stale':
      return { label: '⚠ périmé' };
    case 'fresh':
      return { label: '✓ à jour' };
    default:
      return null;
  }
});

function pollDelay(): number {
  return health.value?.phase === 'fresh' ? POLL_IDLE_MS : POLL_BUSY_MS;
}

function stopPolling() {
  if (timer !== undefined) {
    clearTimeout(timer);
    timer = undefined;
  }
}

function schedulePoll() {
  stopPolling();
  if (sandboxName.value === null || document.visibilityState === 'hidden') return;
  timer = setTimeout(() => void loadHealth(), pollDelay());
}

async function loadHealth() {
  stopPolling();
  const sandbox = sandboxName.value;
  if (sandbox === null) return;
  try {
    const state = await workflows.getCodeHealth(sandbox);
    if (sandboxName.value === sandbox) {
      health.value = state;
      healthError.value = null;
    }
  } catch (err) {
    healthError.value = err instanceof Error ? err.message : String(err);
  } finally {
    schedulePoll();
  }
}

function onVisibilityChange() {
  if (document.visibilityState === 'hidden') {
    stopPolling();
  } else {
    void loadHealth();
  }
}

/** Lit la sandbox (branche, phase de repli) par l'API de l'app — jamais d'appel
 *  direct à la sandbox. Un échec de lecture laisse `sandbox` à `null` : l'élément
 *  de branche est alors absent (Scenario « barre d'état sans valeur factice »). */
async function loadSandbox() {
  const name = sandboxName.value;
  if (name === null) {
    sandbox.value = null;
    return;
  }
  try {
    const read = await client.get<Sandbox>(`/api/sandboxes/${encodeURIComponent(name)}`);
    if (sandboxName.value === name) sandbox.value = read;
  } catch {
    if (sandboxName.value === name) sandbox.value = null;
  }
}

watch(sandboxName, () => {
  health.value = null;
  healthError.value = null;
  sandbox.value = null;
  void loadHealth();
  void loadSandbox();
});

onMounted(() => {
  void loadHealth();
  void loadSandbox();
  document.addEventListener('visibilitychange', onVisibilityChange);
});

onBeforeUnmount(() => {
  stopPolling();
  document.removeEventListener('visibilitychange', onVisibilityChange);
});
</script>

<template>
  <div class="statusbar">
    <AppBreadcrumb in-status-bar />
    <span class="grow" />
    <template v-if="extended">
      <RouterLink
        v-if="sandboxName !== null"
        data-testid="health-indicator"
        class="item health"
        :to="overviewPath"
        title="Santé du code : ouvrir la vue de sandbox"
      >
        <span class="health-label">santé</span>
        <span v-if="healthError" class="health-error">⚠ indisponible</span>
        <template v-else-if="health">
          <span v-if="statusText" class="health-status">{{ statusText }}</span>
          <span v-if="coverageText" class="health-coverage">{{ coverageText }}</span>
          <span v-if="freshness" class="health-fresh">{{ freshness.label }}</span>
        </template>
        <span v-else class="health-fresh">… chargement…</span>
      </RouterLink>
      <!-- Branche lue par l'API de l'app ; absente si la lecture échoue (jamais de
           valeur en dur — ide.sdd, Scenario « barre d'état sans valeur factice »). -->
      <span v-if="branch !== null" data-testid="branch" class="item branch" :title="`Branche ${branch}`">
        ⎇ {{ branch }}
      </span>
      <!-- Phase de la sandbox (flux d'états d'abord) avec sa pastille ; une phase
           autre que `Running` ne se présente jamais comme connectée. -->
      <span v-if="phase !== null" data-testid="phase" class="item phase">
        <span
          class="phase-dot"
          :class="{ 'phase-dot--live': phase === 'Running' }"
          aria-hidden="true"
        ></span>
        {{ phase }}
      </span>
      <span v-if="phase === 'Running'" data-testid="connected" class="item">connecté</span>
    </template>
  </div>
</template>

<style scoped>
/* Barre d'état sur le fond du thème, séparée du contenu par une bordure —
   jamais un aplat `--accent` ; textes en `--muted`, survol en `--text`
   (ide.sdd, Scenario « barre d'état lisible »). */
.statusbar {
  height: 22px;
  flex: none;
  display: flex;
  align-items: center;
  gap: 14px;
  padding: 0 10px;
  background: var(--surface);
  border-top: 1px solid var(--border);
  color: var(--muted);
  font-size: 11px;
  font-family: ui-monospace, "SFMono-Regular", Menlo, Consolas, monospace;
}
.grow { flex: 1; }
.item { opacity: 0.92; }
.item:hover { color: var(--text); }
.health {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  /* La couleur de texte de la barre, jamais un jeton de santé posé sur un
     aplat (ide.sdd, Scenario « barre d'état lisible »). */
  color: inherit;
  text-decoration: none;
}
.health:hover { color: var(--text); text-decoration: underline; }
.health-label { opacity: 0.75; }
.health-status { font-weight: 600; }
/* Pastille de phase : neutre (couleur de texte de la barre), le texte l'accompagne
   toujours ; `--live` ne fait que la rendre pleine quand la sandbox tourne. */
.phase {
  display: inline-flex;
  align-items: center;
  gap: 5px;
}
.phase-dot {
  display: inline-block;
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: currentColor;
  opacity: 0.4;
}
.phase-dot--live { opacity: 1; }
</style>
