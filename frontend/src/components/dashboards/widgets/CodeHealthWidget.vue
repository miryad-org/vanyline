<script setup lang="ts">
// CodeHealthWidget.sdd — widget `code-health` : la santé du code d'une sandbox — statut
// global, fraîcheur, une ligne par vérification, couverture, issues par sévérité,
// langages non vérifiés, « recalculer ». Reprend la carte Santé de l'ancienne vue de
// sandbox. Données : le relais de l'app via `useDashboardData` (jamais la sandbox directement).
// Le rapport n'est JAMAIS interprété ici : statut et pourcentages viennent de l'API.
// Un rapport `stale` ou `computing` n'est jamais présenté comme à jour ; langages non
// vérifiés et vérifications `errored` sont des avertissements (jamais un vert qui masque
// une mesure manquante).

import { computed, ref, watch } from 'vue';
import type { CheckStatus, HealthReport, HealthState } from '@vanyline/protocol';
import { ApiError, createApiClient } from '../../../api/client';
import { createWorkflowsClient } from '../../../api/workflowsClient';
import { useDashboardData } from '../useDashboardData';
import ErrorCard from '../../common/ErrorCard.vue';
import LoadingSkeleton from '../../common/LoadingSkeleton.vue';

const props = defineProps<{
  config?: unknown;
  /** Nom K8s de la sandbox — EXIGÉ par ce widget (le registre refuse le montage sans lui). */
  sandbox?: string;
  /** Projet de l'écran (non utilisé : la santé est celle de la sandbox). */
  project?: string;
}>();

const data = useDashboardData();
const client = createApiClient();
const wfClient = createWorkflowsClient(client);

const health = computed<HealthState | null>(() => {
  const s = data.codeHealth(props.sandbox ?? '').value;
  return s.status === 'ready' ? s.value : null;
});
const healthState = computed(() => data.codeHealth(props.sandbox ?? '').value.status);
/** Erreur de la clé : l'état erreur pur (première lecture) OU l'erreur d'une relecture
 *  en échec — qui conserve les anciennes données (`useDashboardData.sdd`, « Relecture
 *  sans squelette »). */
const healthError = computed(() => {
  const s = data.codeHealth(props.sandbox ?? '').value;
  if (s.status === 'error') return s.message;
  if (s.status === 'ready') return s.error ?? null;
  return null;
});

/** Dernier état de santé connu : conservé localement pour survivre à un sondage en
 *  échec (une lecture en erreur ne conserve pas la dernière valeur prête du store). */
const lastKnown = ref<HealthState | null>(null);
watch(
  health,
  (h) => {
    if (h !== null) lastKnown.value = h;
  },
  { immediate: true },
);

/** Santé affichée : la valeur du store ; quand la lecture échoue après un succès, le
 *  dernier rapport connu — signalé « possiblement périmé » dans le gabarit, jamais
 *  présenté comme à jour. */
const displayed = computed<HealthState | null>(() => {
  if (health.value !== null) return health.value;
  if (healthState.value === 'error') return lastKnown.value;
  return null;
});

/** Premier calcul : aucun rapport encore — ni couverture ni statut ne peuvent être
 *  affirmés (« premier calcul en cours »). */
const firstComputation = computed(
  () => displayed.value !== null && (displayed.value.report === null || displayed.value.summary === null),
);

const report = computed<HealthReport | null>(() => displayed.value?.report ?? null);

/** Fraîcheur : l'état porté par le store, avec un libellé texte — un rapport `stale` ou
 *  `computing` n'est jamais présenté comme à jour. Sondage en échec : le dernier rapport
 *  n'est plus confirmé, il est « possiblement périmé ». */
const freshness = computed<{ label: string; tone: 'ok' | 'warn' | 'busy' } | null>(() => {
  if (healthError.value !== null && displayed.value !== null) {
    return { label: 'Possiblement périmé', tone: 'warn' };
  }
  switch (displayed.value?.phase) {
    case 'computing':
      return { label: 'Calcul en cours', tone: 'busy' };
    case 'stale':
      return { label: 'Périmé', tone: 'warn' };
    case 'fresh':
      return { label: 'À jour', tone: 'ok' };
    default:
      return null;
  }
});

const verdictLabels: Record<CheckStatus, string> = {
  passed: 'Réussi',
  failed: 'Échec',
  errored: 'Erreur de mesure',
  skipped: 'Ignoré',
};

const checkLabels: Record<CheckStatus, string> = {
  passed: 'Réussie',
  failed: 'Échec',
  errored: 'Erreur',
  skipped: 'Ignorée',
};

const KIND_LABELS: Record<HealthReport['checks'][number]['kind'], string> = {
  format: 'Format',
  lint: 'Clippy / lint',
  tests: 'Tests',
  coverage: 'Couverture',
  new_code: 'Code neuf',
};

/** Statut global : lu tel quel depuis `summary` (dérivé par la sandbox). */
const summary = computed(() => displayed.value?.summary ?? null);

/** Synthèse : décompte d'affichage des vérifications non passed/skipped (aucune
 *  interprétation du rapport). */
const toCorrect = computed(
  () => (report.value?.checks ?? []).filter((c) => c.status !== 'passed' && c.status !== 'skipped').length,
);

const synthesis = computed<string>(() => {
  if (report.value === null) return '';
  return toCorrect.value > 0
    ? `${toCorrect.value} vérification${toCorrect.value > 1 ? 's' : ''} à corriger`
    : 'Tout est vert';
});

/** Vignettes : une par vérification, valeur issue des compteurs d'issues du rapport. */
interface Tile {
  id: string;
  name: string;
  state: string;
  tone: 'ok' | 'warn' | 'fail' | 'muted';
  value: string;
}

const checkTiles = computed<Tile[]>(() => {
  const issues = report.value?.issues ?? [];
  return (report.value?.checks ?? []).map((c): Tile => {
    const own = issues.filter((i) => i.check_id === c.id);
    const errors = own.filter((i) => i.severity === 'error').length;
    const warnings = own.length - errors;
    const plural = (n: number, word: string) => `${n} ${word}${n > 1 ? 's' : ''}`;
    let value: string;
    if (errors > 0) value = plural(errors, 'erreur');
    else if (warnings > 0) value = plural(warnings, 'avertissement');
    else if (c.status === 'passed' && c.kind !== 'tests') value = 'propre';
    else value = checkLabels[c.status];
    const tone: Tile['tone'] =
      c.status === 'passed' ? 'ok' : c.status === 'skipped' ? 'muted' : c.status === 'failed' ? 'fail' : 'warn';
    return { id: c.id, name: `${c.id} (${KIND_LABELS[c.kind]})`, state: checkLabels[c.status], tone, value };
  });
});

/** Avertissements : vérifications `errored` et langages non vérifiés — jamais un vert
 *  qui masque une mesure manquante. */
const warnings = computed<string[]>(() => {
  const list: string[] = [];
  for (const c of report.value?.checks ?? []) {
    if (c.status === 'errored') list.push(`La vérification « ${c.id} » est en erreur : la mesure est manquante.`);
  }
  for (const lang of report.value?.unchecked_languages ?? []) {
    list.push(`Langage « ${lang} » non vérifié : aucun preset de vérification.`);
  }
  return list;
});

const issuesBySeverity = computed(() => {
  const issues = report.value?.issues ?? [];
  return {
    error: issues.filter((i) => i.severity === 'error'),
    warning: issues.filter((i) => i.severity === 'warning'),
  };
});

/** Chemin tronqué au milieu, nom de fichier toujours visible. */
function truncatePath(path: string, max = 40): string {
  if (path.length <= max) return path;
  const slash = path.lastIndexOf('/');
  const name = slash >= 0 ? path.slice(slash + 1) : path;
  if (name.length >= max - 2) return `…${name.slice(-(max - 1))}`;
  const keep = max - name.length - 2;
  return `${path.slice(0, keep)}…/${name}`;
}

/** Lacunes de couverture par chemin, pour l'affichage (pas de pourcentage recalculé) :
 *  `report.coverage.files`, comme l'ancienne carte Santé. */
const gapsByPath = computed(
  () => new Map((report.value?.coverage?.files ?? []).map((f) => [f.path, f.uncovered])),
);

/** Plages de lignes non couvertes : au plus trois, puis ellipse (ancienne carte Santé). */
function gapText(ranges: { start: number; end: number }[]): string {
  const shown = ranges.slice(0, 3)
    .map((r) => `${r.start}–${r.end}`)
    .join(', ');
  return ranges.length > 3 ? `${shown}…` : shown;
}

/** Format d'affichage d'un pourcentage déjà calculé par la sandbox. */
function formatPercent(value: number): string {
  return Number.isInteger(value) ? `${value}` : value.toFixed(1);
}

function formatDate(ms: number | null | undefined): string {
  return ms == null ? '—' : new Date(ms).toLocaleString('fr-FR');
}

// --- Recalcul ----------------------------------------------------------------------

const refreshError = ref<string | null>(null);
const refreshing = ref(false);

/** « Recalculer » : POST …/code-health/refresh (geste de l'utilisateur), puis relecture
 *  de la clé partagée par le store. */
async function refresh(): Promise<void> {
  if (props.sandbox === undefined || refreshing.value) return;
  refreshing.value = true;
  refreshError.value = null;
  try {
    await wfClient.refreshCodeHealth(props.sandbox);
    await data.refresh(`code-health:${props.sandbox}`);
  } catch (err) {
    refreshError.value = err instanceof ApiError ? err.message : String(err);
  } finally {
    refreshing.value = false;
  }
}
</script>

<template>
  <div class="health-widget" data-widget="code-health">
    <p v-if="sandbox === undefined" class="hw-error" role="alert">
      Le widget code-health exige une sandbox.
    </p>
    <LoadingSkeleton v-else-if="healthState === 'loading'" />
    <ErrorCard v-else-if="healthError !== null && displayed === null" :message="healthError" />
    <template v-else-if="displayed !== null">
      <!-- Sondage en échec : le dernier rapport reste affiché, signalé comme tel. -->
      <p v-if="healthError !== null" data-test="health-poll-error" class="hw-poll-error" role="alert">
        Actualisation impossible : données possiblement périmées ({{ healthError }}).
      </p>

      <!-- Premier calcul : aucun rapport encore — ni couverture ni statut. -->
      <div v-if="firstComputation" data-test="health-loading" class="hw-loading" role="status">
        <LoadingSkeleton />
        <p>Premier calcul en cours…</p>
      </div>

      <div v-else class="hw-body">
        <div class="hw-head">
          <span data-test="health-status" class="hw-status" :class="`hw-status--${summary?.status === 'passed' ? 'ok' : 'warn'}`">
            {{ summary === null ? 'Pas de mesure' : (verdictLabels[summary.status] ?? summary.status) }}
          </span>
          <span
            v-if="freshness !== null"
            data-test="health-freshness"
            class="hw-freshness"
            :class="`hw-freshness--${freshness.tone}`"
          >
            {{ freshness.label }}
          </span>
          <span data-test="health-computed" class="hw-computed">
            Calculé le {{ formatDate(displayed.computed_at) }}
          </span>
        </div>

        <p data-test="health-synthesis" class="hw-synthesis">{{ synthesis }}</p>

        <p v-if="summary?.coverage_percent != null" data-test="health-coverage" class="hw-coverage">
          Couverture : {{ formatPercent(summary.coverage_percent) }} %
        </p>
        <p v-else data-test="health-coverage" class="hw-coverage hw-coverage--warn">
          Couverture : non mesurée
        </p>

        <!-- Couverture par fichier (summary.files), comme l'ancienne carte Santé. -->
        <ul v-if="summary !== null && summary.files.length > 0" class="hw-files">
          <li v-for="f in summary.files" :key="f.path" data-test="file-coverage" class="hw-file">
            <span class="hw-file__path" :title="f.path">{{ truncatePath(f.path) }}</span>
            <span class="hw-file__pct">{{ formatPercent(f.percent) }} %</span>
            <span v-if="(gapsByPath.get(f.path) ?? []).length > 0" class="hw-file__gaps">
              non couvert : {{ gapText(gapsByPath.get(f.path) ?? []) }}
            </span>
          </li>
        </ul>

        <ul class="hw-checks">
          <li v-for="tile in checkTiles" :key="tile.id" data-test="health-check" class="hw-check" :class="`hw-check--${tile.tone}`">
            <span class="hw-check__name">{{ tile.name }}</span>
            <span class="hw-check__state">{{ tile.state }}</span>
            <span class="hw-check__value">{{ tile.value }}</span>
          </li>
        </ul>

        <ul v-if="warnings.length > 0" class="hw-warnings">
          <li v-for="warning in warnings" :key="warning" data-test="health-warning" class="hw-warning">
            {{ warning }}
          </li>
        </ul>

        <details v-if="issuesBySeverity.error.length + issuesBySeverity.warning.length > 0" class="hw-issues">
          <summary>
            Issues ({{ issuesBySeverity.error.length + issuesBySeverity.warning.length }})
          </summary>
          <!-- Clés d'INDEX : uniques même si deux issues partagent chemin et ligne
               (l'ancienne carte Santé les rendait toutes). -->
          <p v-for="(issue, i) in issuesBySeverity.error" :key="`e-${i}`" class="hw-issue hw-issue--error">
            {{ issue.check_id }} ·
            <span data-test="issue-path" class="hw-issue-path" :title="issue.path">{{ truncatePath(issue.path) }}</span>:{{ issue.line }} ·
            <span v-if="issue.code">{{ issue.code }} · </span>{{ issue.message }}
          </p>
          <p v-for="(issue, i) in issuesBySeverity.warning" :key="`w-${i}`" class="hw-issue hw-issue--warn">
            {{ issue.check_id }} ·
            <span data-test="issue-path" class="hw-issue-path" :title="issue.path">{{ truncatePath(issue.path) }}</span>:{{ issue.line }} ·
            <span v-if="issue.code">{{ issue.code }} · </span>{{ issue.message }}
          </p>
        </details>

        <!-- Section « Code neuf » (report.new_code), comme l'ancienne carte Santé. -->
        <div v-if="report?.new_code" data-test="new-code" class="hw-new-code">
          <p>Code neuf (base {{ report.new_code.base }}) : {{ report.new_code.issues.length }} issue(s)</p>
        </div>
      </div>

      <p v-if="refreshError" data-test="health-refresh-error" class="hw-error">{{ refreshError }}</p>
      <button type="button" data-test="health-refresh" class="hw-btn" :disabled="refreshing" @click="refresh">
        {{ refreshing ? 'Recalcul en cours…' : 'Recalculer' }}
      </button>
    </template>
  </div>
</template>

<style scoped>
.health-widget {
  min-width: 0;
  overflow-x: hidden;
}

.hw-body {
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
}

.hw-head {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 10px;
}

.hw-status {
  font-weight: 600;
  font-size: 14px;
}

.hw-status--ok {
  color: var(--ok, #1a7f37);
}

.hw-status--warn {
  color: var(--warn, #9a6700);
}

.hw-freshness {
  font-size: 12px;
  padding: 2px 8px;
  border-radius: 999px;
  border: 1px solid var(--border, #d1d9e0);
  color: var(--muted, #59636e);
}

.hw-freshness--ok {
  color: var(--ok, #1a7f37);
  border-color: var(--ok, #1a7f37);
}

.hw-freshness--warn {
  color: var(--warn, #9a6700);
  border-color: var(--warn, #9a6700);
}

.hw-computed {
  font-size: 12px;
  color: var(--muted, #59636e);
  overflow-wrap: anywhere;
}

.hw-synthesis {
  margin: 0;
  font-size: 13px;
  font-weight: 600;
}

.hw-coverage {
  margin: 0;
  font-size: 13px;
}

.hw-coverage--warn {
  color: var(--warn, #9a6700);
}

.hw-checks {
  list-style: none;
  margin: 0;
  padding: 0;
  display: grid;
  gap: 6px;
}

.hw-check {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 8px;
  min-width: 0;
  padding: 6px 10px;
  border: 1px solid var(--border, #d1d9e0);
  border-left-width: 4px;
  border-radius: 8px;
  font-size: 13px;
}

.hw-check--ok {
  border-left-color: var(--ok, #1a7f37);
}

.hw-check--warn {
  border-left-color: var(--warn, #9a6700);
}

.hw-check--fail {
  border-left-color: var(--err, #cf222e);
}

.hw-check--muted {
  border-left-color: var(--muted, #59636e);
}

.hw-check__name {
  font-weight: 600;
  overflow-wrap: anywhere;
}

.hw-check__state,
.hw-check__value {
  color: var(--muted, #59636e);
}

.hw-warnings {
  list-style: none;
  margin: 0;
  padding: 0;
  display: grid;
  gap: 6px;
}

.hw-warning {
  padding: 6px 10px;
  border: 1px solid var(--warn, #9a6700);
  border-radius: 8px;
  color: var(--warn, #9a6700);
  font-size: 13px;
  overflow-wrap: anywhere;
}

.hw-issues {
  font-size: 13px;
}

/* Couverture par fichier : chemin tronqué, pourcentage, lignes non couvertes. */
.hw-files {
  list-style: none;
  margin: 0;
  padding: 0;
  display: grid;
  gap: 4px;
  font-size: 12px;
}

.hw-file {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  min-width: 0;
  padding: 4px 8px;
  border: 1px solid var(--border, #d1d9e0);
  border-radius: 6px;
}

.hw-file__path {
  overflow-wrap: anywhere;
}

.hw-file__pct {
  color: var(--muted, #59636e);
  white-space: nowrap;
}

.hw-file__gaps {
  color: var(--warn, #9a6700);
  overflow-wrap: anywhere;
}

.hw-new-code {
  font-size: 13px;
}

.hw-new-code p {
  margin: 0;
}

.hw-issue {
  margin: 4px 0;
  overflow-wrap: anywhere;
}

.hw-issue--error {
  color: var(--err, #cf222e);
}

.hw-issue--warn {
  color: var(--warn, #9a6700);
}

.hw-btn {
  align-self: flex-start;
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

.hw-btn:disabled {
  color: var(--muted, #59636e);
  cursor: not-allowed;
}

.hw-btn:focus-visible {
  outline: 2px solid var(--accent, #4c6ef5);
  outline-offset: 2px;
}

.hw-error {
  color: var(--err, #cf222e);
  font-size: 13px;
  overflow-wrap: anywhere;
}

/* Sondage en échec : avertissement, jamais une erreur brute qui efface le rapport. */
.hw-poll-error {
  margin: 0 0 10px;
  padding: 6px 10px;
  border: 1px solid var(--warn, #9a6700);
  border-radius: 8px;
  color: var(--warn, #9a6700);
  font-size: 13px;
  overflow-wrap: anywhere;
}

/* Premier calcul : squelette + message (role=status), sans statut ni couverture. */
.hw-loading {
  display: flex;
  flex-direction: column;
  gap: 8px;
  color: var(--muted, #59636e);
  font-size: 13px;
}

.hw-loading p {
  margin: 0;
}

/* Chemin d'issue : tronqué au milieu, jamais de défilement horizontal. */
.hw-issue-path {
  overflow-wrap: anywhere;
}
</style>