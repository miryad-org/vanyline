<script setup lang="ts">
// ScriptedWidget.sdd — hôte du widget `scripted` : le script vit dans la `config` de la
// définition et s'exécute CÔTÉ SERVEUR (miryad-core `src/dashboards/routes.rs`, route
// `POST /api/v1/dashboards/widgets/run`) ; ce composant n'affiche
// que le résultat — un widget graphique : `bar`/`pie` rendus par ChartWidget, `timeseries`
// par TimeSeriesWidget. Trois états visibles : prêt, en cours, échec. Le texte du script
// n'est jamais lu, affiché ni envoyé (le serveur le relit dans la définition de
// l'utilisateur). Interrompre annule la requête (`AbortSignal`) : aucun résultat partiel.

import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
import type { RunResponse } from '@vanyline/protocol';
import { createApiClient } from '../../../api/client';
import { runWidget, WidgetRunError } from '../../../api/widgetsClient';
import ChartWidget from './ChartWidget.vue';
import TimeSeriesWidget from './TimeSeriesWidget.vue';

/** Réponse serveur `ready` : sortie validée, instant du calcul, durée, cache. */
type ReadyResult = Extract<RunResponse, { status: 'ready' }>;

/** États visibles du widget. */
type WidgetState = 'loading' | 'ready' | 'failed' | 'display-error';

const props = defineProps<{
  /** Identifiant de ligne du tableau (celui que la résolution rend en `id`). */
  dashboard?: number;
  /** Identifiant du widget dans ce tableau. */
  id?: string;
  /** Nom K8s de la sandbox — exigé pour un tableau d'écran `sandbox`. */
  sandbox?: string;
  /** Configuration de la définition — `script` n'est JAMAIS lu, affiché ni envoyé par ce
   *  composant (le serveur le relit dans la définition de l'utilisateur). */
  config?: unknown;
}>();

const state = ref<WidgetState>('loading');
const result = ref<ReadyResult | null>(null);
const failure = ref<{ code?: string; message: string } | null>(null);

/** Requête en cours : l'annuler annule l'exécution côté serveur (dernier demandeur). */
let controller: AbortController | null = null;
/** Identifiant d'exécution : la réponse tardive d'une exécution surclassée ne touche
 *  jamais l'état. */
let generation = 0;

const client = createApiClient();

/** Sortie acheminée par le contrat : seuls `bar`, `pie` et `timeseries` se rendent. Tout
 *  autre type est un échec d'affichage — jamais un rendu libre. */
const display = computed<{ kind: 'bar' | 'pie' | 'timeseries'; config: unknown } | null>(() => {
  const r = result.value;
  if (state.value !== 'ready' || r === null || r.status !== 'ready') return null;
  const type = r.output.type;
  if (type === 'bar' || type === 'pie' || type === 'timeseries') {
    return { kind: type, config: r.output.config };
  }
  return null;
});

/** Ancienneté (`computed_at`) et durée du dernier calcul. */
const metaText = computed<string>(() => {
  const r = result.value;
  if (r === null || r.status !== 'ready') return '';
  return `Calculé le ${r.computed_at} · ${r.duration_ms} ms`;
});

/** Exécute (ou réexécute) le widget côté serveur. Le corps ne contient que `dashboard`,
 *  `widget`, `refresh?`, `sandbox?` — le script n'y figure jamais. */
async function run(refresh: boolean): Promise<void> {
  // Contexte d'écran incomplet : aucune requête n'est émise (le serveur répondrait
  // 422 portant un `MRD-DASHBOARDS-0NN` — contexte refusé `031`, contexte absent `025`).
  if (props.dashboard === undefined || !Number.isFinite(props.dashboard)) {
    failure.value = { message: "Contexte d'écran incomplet : identifiant du dashboard absent." };
    state.value = 'failed';
    return;
  }
  if (props.id === undefined || props.id === '') {
    failure.value = { message: "Contexte d'écran incomplet : identifiant du widget absent." };
    state.value = 'failed';
    return;
  }
  const gen = ++generation;
  controller?.abort();
  const ctrl = new AbortController();
  controller = ctrl;
  state.value = 'loading';
  try {
    const response = await runWidget(
      client,
      { dashboard: props.dashboard, widget: props.id, refresh, sandbox: props.sandbox },
      ctrl.signal,
    );
    if (gen !== generation) return; // une exécution plus récente a pris le relais.
    if (response.status === 'failed') {
      failure.value = { code: response.error.code, message: response.error.message };
      state.value = 'failed';
      return;
    }
    const type = response.output.type;
    if (type === 'bar' || type === 'pie' || type === 'timeseries') {
      result.value = response;
      state.value = 'ready';
    } else {
      // Sortie hors contrat : échec d'affichage, jamais un rendu libre — le type ni la
      // configuration ne sont renvoyés à l'écran.
      result.value = null;
      state.value = 'display-error';
    }
  } catch (err) {
    if (gen !== generation) return; // surclassée : l'exécution courante possède l'état.
    if (ctrl.signal.aborted) {
      // Interrompu : aucun résultat partiel — retour à l'état précédent (le dernier
      // résultat prêt, sinon un échec relançable).
      if (result.value !== null) {
        state.value = 'ready';
      } else {
        failure.value = { message: 'Exécution interrompue.' };
        state.value = 'failed';
      }
      return;
    }
    if (err instanceof WidgetRunError) {
      failure.value = { code: err.code, message: err.message };
    } else {
      failure.value = { message: err instanceof Error ? err.message : String(err) };
    }
    state.value = 'failed';
  }
}

function interrupt(): void {
  controller?.abort();
}

function refresh(): void {
  void run(true);
}

function retry(): void {
  void run(false);
}

// Un seul lancement au montage : aucun chargement automatique répété (l'actualisation est
// un geste de l'utilisateur).
onMounted(() => {
  void run(false);
});

onBeforeUnmount(() => {
  generation += 1;
  controller?.abort();
});
</script>

<template>
  <div class="scripted-widget" data-widget="scripted">
    <div v-if="state === 'loading'" data-test="scripted-loading" class="scripted-widget__state" role="status">
      <span>Exécution en cours…</span>
      <button type="button" data-test="scripted-interrupt" @click="interrupt">Interrompre</button>
    </div>
    <div
      v-else-if="state === 'failed'"
      data-test="scripted-failed"
      class="scripted-widget__state scripted-widget__state--error"
      role="alert"
    >
      <p v-if="failure?.code !== undefined" class="scripted-widget__code">{{ failure.code }}</p>
      <p>{{ failure?.message ?? 'Exécution en échec.' }}</p>
      <button type="button" data-test="scripted-retry" @click="retry">Réessayer</button>
    </div>
    <div
      v-else-if="state === 'display-error'"
      data-test="scripted-display-error"
      class="scripted-widget__state scripted-widget__state--error"
      role="alert"
    >
      <p>Sortie hors contrat : ce widget ne rend que des graphiques (bar, pie, timeseries).</p>
      <button type="button" data-test="scripted-retry" @click="retry">Réessayer</button>
    </div>
    <div v-else data-test="scripted-ready" class="scripted-widget__ready">
      <ChartWidget
        v-if="display !== null && display.kind !== 'timeseries'"
        :kind="display.kind"
        :config="display.config"
      />
      <TimeSeriesWidget v-else-if="display !== null" :config="display.config" />
      <p data-test="scripted-meta" class="scripted-widget__meta">{{ metaText }}</p>
      <button type="button" data-test="scripted-refresh" @click="refresh">Actualiser</button>
    </div>
  </div>
</template>

<style scoped>
.scripted-widget {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
  height: 100%;
}

.scripted-widget__state {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 12px;
  font-size: 13px;
  overflow-wrap: anywhere;
}

.scripted-widget__state--error {
  color: var(--err, #cf222e);
}

.scripted-widget__code {
  font-weight: 600;
}

.scripted-widget__ready {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
  flex: 1;
}

.scripted-widget__meta {
  margin: 0;
  font-size: 12px;
  color: var(--muted, #59636e);
  overflow-wrap: anywhere;
}

.scripted-widget button {
  align-self: flex-start;
  padding: 4px 10px;
  font-size: 13px;
  border: 1px solid var(--border, #d1d9e0);
  border-radius: 6px;
  background: var(--surface, #ffffff);
  color: inherit;
  cursor: pointer;
}
</style>