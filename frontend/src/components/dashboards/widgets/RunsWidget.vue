<script setup lang="ts">
// RunsWidget.sdd — widget `runs` : les runs des 14 derniers jours, 50 au plus, avec leur
// statut TEL QUE RENDU PAR L'API (jamais calculé côté client) ; un run mène à
// /p/:projectName/runs/:runId. Le projet est FACULTATIF : sur l'accueil, les runs de TOUS
// les projets de l'utilisateur, fusionnés du plus récent au plus ancien, chacun avec le
// nom de son projet ; sur un écran de sandbox, uniquement ceux de cette sandbox. Reprend
// les sections runs des anciens écrans de projet et de vue de sandbox. Toute donnée passe par
// `useDashboardData` (interrogation 10 s tant qu'un run est actif : c'est le store qui
// tient le rythme). Le défilement est interne au widget (`layout.sdd`).

import { computed } from 'vue';
import { useRouter } from 'vue-router';
import { useDashboardData, type DashboardRun } from '../useDashboardData';
import ErrorCard from '../../common/ErrorCard.vue';
import LoadingSkeleton from '../../common/LoadingSkeleton.vue';
import WidgetHeader from '../../common/WidgetHeader.vue';

/** Fenêtre par défaut : 14 jours, 50 runs (bornes de l'API, reprises par le store). */
const DEFAULT_DAYS = 14;
const DEFAULT_MAX = 50;

const props = defineProps<{
  config?: unknown;
  /** Projet de l'écran (facultatif : sur l'accueil, les runs de tous les projets). */
  project?: string;
  /** Nom K8s de la sandbox : sur un écran de sandbox, seuls ses runs. */
  sandbox?: string;
}>();

const data = useDashboardData();
const router = useRouter();

/** `config` `{ days?, max? }` : nombres finis positifs seulement, sinon les défauts. */
const window = computed(() => {
  const cfg = props.config;
  let days = DEFAULT_DAYS;
  let max = DEFAULT_MAX;
  if (cfg !== null && typeof cfg === 'object' && !Array.isArray(cfg)) {
    const obj = cfg as { days?: unknown; max?: unknown };
    if (typeof obj.days === 'number' && Number.isFinite(obj.days) && obj.days > 0) days = obj.days;
    if (typeof obj.max === 'number' && Number.isFinite(obj.max) && obj.max > 0) max = obj.max;
  }
  return { days, max };
});

/** Cible de lecture : la sandbox de l'écran, sinon le projet, sinon tout fusionné. */
const runsState = computed(() =>
  data.runs(
    props.sandbox !== undefined
      ? { sandbox: props.sandbox }
      : props.project !== undefined
        ? { project: props.project }
        : undefined,
  ).value,
);

/** Runs affichés : fenêtre `days` puis `max`, du plus récent au plus ancien (l'ordre est
 *  un affichage, pas un statut — le statut vient de l'API). */
const runs = computed<DashboardRun[]>(() => {
  if (runsState.value.status !== 'ready') return [];
  const since = Date.now() - window.value.days * 86_400_000;
  return runsState.value.value
    .filter((r) => {
      const t = Date.parse(r.started_at);
      return Number.isNaN(t) || t >= since;
    })
    .sort((a, b) => b.started_at.localeCompare(a.started_at))
    .slice(0, window.value.max);
});

function projectOf(r: DashboardRun): string | undefined {
  return r.project ?? props.project;
}

function openRun(r: DashboardRun): void {
  const project = projectOf(r);
  if (project === undefined) return;
  void router.push(`/p/${encodeURIComponent(project)}/runs/${encodeURIComponent(r.run_id)}`);
}

function formatDate(iso: string): string {
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? iso : d.toLocaleString('fr-FR');
}
</script>

<template>
  <div class="runs-widget" data-widget="runs">
    <!-- En-tête du bloc (RunsWidget.sdd : « Derniers runs », sans action d'ajout). -->
    <WidgetHeader title="Derniers runs" />
    <LoadingSkeleton v-if="runsState.status === 'loading'" />
    <p
      v-else-if="runsState.status === 'engine-unavailable'"
      data-test="runs-engine"
      class="rw-engine"
      role="alert"
    >
      Moteur de workflow indisponible
    </p>
    <ErrorCard v-else-if="runsState.status === 'error'" :message="runsState.message" />
    <div v-else-if="runsState.status === 'ready'">
      <p v-if="runs.length === 0" data-test="runs-empty" class="rw-empty">Aucun run.</p>
      <ul v-else class="rw-list">
        <li v-for="r in runs" :key="`${projectOf(r) ?? '-'}/${r.run_id}`">
          <div data-test="run-row" class="rw-row" :data-run-id="r.run_id">
            <div class="rw-row__main">
              <span class="rw-row__workflow">{{ r.workflow }}</span>
              <span v-if="r.project" class="rw-row__project">{{ r.project }}</span>
            </div>
            <div class="rw-row__meta">
              <span class="rw-row__state">{{ r.status.state }}</span>
              <!-- Déclencheur du run (comme l'ancienne liste de runs). -->
              <span class="rw-row__triggered" data-test="run-triggered">{{ r.triggered_by }}</span>
              <span class="rw-row__date">{{ formatDate(r.started_at) }}</span>
            </div>
            <button type="button" data-test="run-open" class="rw-btn" @click="openRun(r)">Détail</button>
          </div>
        </li>
      </ul>
    </div>
  </div>
</template>

<style scoped>
.runs-widget {
  min-width: 0;
  overflow-x: hidden;
}

.rw-empty {
  color: var(--muted, #59636e);
  font-size: 13px;
}

.rw-engine {
  color: var(--warn, #9a6700);
  font-size: 13px;
  overflow-wrap: anywhere;
}

.rw-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: grid;
  gap: 8px;
}

.rw-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  min-width: 0;
  padding: 8px 12px;
  background: var(--surface, #ffffff);
  border: 1px solid var(--border, #d1d9e0);
  border-radius: 10px;
}

.rw-row__main {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 8px;
  min-width: 0;
  flex: 1 1 160px;
}

.rw-row__workflow {
  font-weight: 600;
  font-size: 13px;
  overflow-wrap: anywhere;
}

.rw-row__project {
  font-size: 12px;
  color: var(--accent-text, #0969da);
  overflow-wrap: anywhere;
}

.rw-row__meta {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  font-size: 12px;
  color: var(--muted, #59636e);
}

.rw-btn {
  min-height: var(--ctl-h, 32px);
  padding: 0 12px;
  border-radius: 6px;
  border: 1px solid var(--border, #d1d9e0);
  background: var(--surface-2, #f6f8fa);
  color: var(--text, inherit);
  font: inherit;
  font-size: 13px;
  cursor: pointer;
}

.rw-btn:focus-visible {
  outline: 2px solid var(--accent, #4c6ef5);
  outline-offset: 2px;
}
</style>