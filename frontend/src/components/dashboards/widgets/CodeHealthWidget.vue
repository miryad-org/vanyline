<script setup lang="ts">
// CodeHealthWidget.sdd — widget `code-health` : la santé du code d'une sandbox, en triage
// à trois onglets (maquette 2026-12-24). En tête, toujours visibles : statut, synthèse,
// fraîcheur (un rapport `stale` ou `computing` n'est jamais présenté comme à jour),
// « Recalculer » (`POST …/code-health/refresh`), pastilles (erreurs, avertissements,
// couverture, nombre de vérifications), puis les avertissements de mesure manquante
// (langages non vérifiés, vérifications `errored`) : jamais un vert qui les masque.
// Onglets `role="tab"` : « Diagnostics (N) » (ouvert par défaut), « Vérifications (N) »,
// « Couverture ». L'onglet, la recherche et les filtres survivent à un recalcul (état du
// widget, pas du rapport).
// Diagnostics : recherche (chemin, message, code ; insensible à la casse) + deux filtres
// (sévérité, vérification) ; erreurs avant avertissements ; une entrée par issue, plus une
// entrée (identifiant, statut) pour une vérification `failed`/`errored` SANS issue — la
// liste n'est jamais vide quand le statut est en échec. Au plus 200 entrées.
// Vérifications : une ligne par vérification, dépliable (`CodeHealthCheckDetail` : faits,
// issues, sortie) ; plusieurs détails ouverts ensemble, l'ouverture survit à un recalcul.
// Couverture : pourcentage global, liste par fichier, puis « Code neuf (base …) ». Mesure
// absente : « non mesurée » en avertissement, jamais « 0 % ».
// Le rapport n'est JAMAIS interprété ici : statut et pourcentages viennent de l'API.
// Données : le relais de l'app via `useDashboardData` (jamais la sandbox directement).
// Diagnostics : l'entrée choisie (la première par défaut) se voit son détail
// (`CodeHealthDiagnosticDetail` : issue, faits et sortie de SA vérification, « Copier
// chemin:ligne », « Ouvrir dans l'IDE » — route nommée `ide` avec `file` et `line`,
// désactivé sous 1024 px). La sélection survit à un recalcul tant que la même issue
// (vérification, chemin, ligne, colonne, code) existe. Disposition : la liste et le
// détail sont côte à côte à partir de 800 px de largeur DU WIDGET (mesurée sur sa racine,
// pas de fenêtre) ; en dessous, le détail se déplie sous l'entrée choisie.

import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { useRouter } from 'vue-router';
import type { CheckStatus, HealthReport, HealthState } from '@vanyline/protocol';
import type { CheckResult, Issue, Severity } from '@vanyline/protocol/generated/health-report';
import { ApiError, createApiClient } from '../../../api/client';
import { createWorkflowsClient } from '../../../api/workflowsClient';
import { LG_MIN_WIDTH, useViewportWidth } from '../viewport';
import { useDashboardData } from '../useDashboardData';
import ErrorCard from '../../common/ErrorCard.vue';
import LoadingSkeleton from '../../common/LoadingSkeleton.vue';
import CodeHealthCheckDetail from './CodeHealthCheckDetail.vue';
import CodeHealthDiagnosticDetail from './CodeHealthDiagnosticDetail.vue';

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
const router = useRouter();
const viewportWidth = useViewportWidth();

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
  lint: 'Lint',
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

// --- Pastilles (erreurs, avertissements, couverture, nombre de vérifications) ------------

const errorCount = computed(() => (report.value?.issues ?? []).filter((i) => i.severity === 'error').length);
const warningCount = computed(() => {
  const issues = report.value?.issues ?? [];
  return issues.length - errorCount.value;
});
/** Une vérification `errored` ou un langage non vérifié : un compte nul ne prouve rien. */
const incomplete = computed(
  () =>
    (report.value?.checks ?? []).some((c) => c.status === 'errored') ||
    (report.value?.unchecked_languages ?? []).length > 0,
);
/** Couleur d'un compte : la sienne s'il y en a, le vert seulement si tout a été mesuré. */
function countClass(count: number, bad: string): string {
  if (count > 0) return bad;
  return incomplete.value ? '' : 'hw-pill--ok';
}
const checksCount = computed(() => (report.value?.checks ?? []).length);

function plural(n: number, word: string): string {
  return `${n} ${word}${n > 1 ? 's' : ''}`;
}

// --- Onglets ------------------------------------------------------------------------------

type TabId = 'diagnostics' | 'checks' | 'coverage';

/** Onglet actif : état du widget — il survit à un recalcul (le rapport est relu, pas
 *  l'état de triage). */
const activeTab = ref<TabId>('diagnostics');

function openTab(id: TabId): void {
  activeTab.value = id;
}

// --- Diagnostics ---------------------------------------------------------------------------

/** Recherche (chemin, message, code) et filtres (sévérité, vérification) : état du widget,
 *  ils survivent à un recalcul. */
const search = ref('');
const severityFilter = ref<'all' | Severity>('all');
const checkFilter = ref('all');

/** Au plus 200 entrées rendues, puis « … N autres ». */
const MAX_ENTRIES = 200;

/** Une entrée issue : sévérité en mot (jamais la couleur seule), `chemin:ligne:colonne`,
 *  message, code, vérification. */
interface IssueEntry {
  kind: 'issue';
  key: string;
  checkId: string;
  severity: Severity;
  issue: Issue;
}

/** Une entrée « vérification en échec sans issue » : identifiant, statut. */
interface CheckEntry {
  kind: 'check';
  key: string;
  checkId: string;
  check: CheckResult;
}

type DiagnosticEntry = IssueEntry | CheckEntry;

/** Toutes les entrées possibles (sans filtre) : les issues — erreurs avant avertissements,
 *  ordre du rapport conservé — puis une entrée pour chaque vérification `failed` ou
 *  `errored` SANS aucune issue : la liste n'est jamais vide quand le statut est en échec.
 *  Clés uniques même si deux issues partagent chemin et ligne (l'index les distingue). */
const allEntries = computed<DiagnosticEntry[]>(() => {
  const issues = report.value?.issues ?? [];
  const ordered: Issue[] = [
    ...issues.filter((i) => i.severity === 'error'),
    ...issues.filter((i) => i.severity === 'warning'),
  ];
  const entries: DiagnosticEntry[] = ordered.map((issue, index): IssueEntry => ({
    kind: 'issue',
    key: `${issue.check_id}|${issue.path}|${issue.line}|${issue.column}|${issue.code ?? ''}|${index}`,
    checkId: issue.check_id,
    severity: issue.severity,
    issue,
  }));
  const covered = new Set(issues.map((i) => i.check_id));
  for (const check of report.value?.checks ?? []) {
    if ((check.status === 'failed' || check.status === 'errored') && !covered.has(check.id)) {
      entries.push({ kind: 'check', key: `check|${check.id}`, checkId: check.id, check });
    }
  }
  return entries;
});

/** Entrées après recherche et filtres : la recherche porte sur chemin, message, code et
 *  identifiant de vérification (insensible à la casse) ; la sévérité ne laisse passer que
 *  les issues de ce niveau ; le filtre vérification ne laisse passer que les siennes. */
const filteredEntries = computed<DiagnosticEntry[]>(() => {
  const query = search.value.trim().toLowerCase();
  return allEntries.value.filter((entry) => {
    if (checkFilter.value !== 'all' && entry.checkId !== checkFilter.value) return false;
    if (severityFilter.value !== 'all') {
      if (entry.kind !== 'issue' || entry.severity !== severityFilter.value) return false;
    }
    if (query === '') return true;
    if (entry.kind === 'check') return entry.checkId.toLowerCase().includes(query);
    const haystack = `${entry.issue.path}\n${entry.issue.message}\n${entry.issue.code ?? ''}\n${entry.checkId}`;
    return haystack.toLowerCase().includes(query);
  });
});

/** Compteur de l'onglet : le TOTAL des entrées, pas la liste filtrée. */
const diagnosticCount = computed(() => allEntries.value.length);

const shownEntries = computed(() => filteredEntries.value.slice(0, MAX_ENTRIES));
const hiddenEntryCount = computed(() => filteredEntries.value.length - MAX_ENTRIES);

// --- Diagnostic choisi (détail) ----------------------------------------------------------------

/** Identité d'une entrée pour la sélection : une issue = (vérification, chemin, ligne,
 *  colonne, code) ; une vérification sans issue = son identifiant. La sélection survit à
 *  un recalcul tant que la même entrée existe (Handles de CodeHealthWidget.sdd). */
function identityOf(entry: DiagnosticEntry): string {
  return entry.kind === 'issue'
    ? `issue|${entry.checkId}|${entry.issue.path}|${entry.issue.line}|${entry.issue.column}|${entry.issue.code ?? ''}`
    : `check|${entry.checkId}`;
}

/** Entrée choisie : `null` tant qu'aucune identité n'est mémorisée → la première par
 *  défaut ; la sélection survit à un recalcul tant que la même identité existe dans la
 *  liste filtrée. */
const selectedIdentity = ref<string | null>(null);

function selectEntry(entry: DiagnosticEntry): void {
  selectedIdentity.value = identityOf(entry);
}

const selectedEntry = computed<DiagnosticEntry | null>(() => {
  const entries = filteredEntries.value;
  if (entries.length === 0) return null;
  if (selectedIdentity.value !== null) {
    const match = entries.find((entry) => identityOf(entry) === selectedIdentity.value);
    if (match !== undefined) return match;
  }
  return entries[0]!;
});

/** Le détail de l'entrée choisie : l'issue (`null` pour une entrée « vérification en
 *  échec sans issue » — sans fichier) et SA vérification (faits, sortie). Une issue
 *  orpheline (vérification absente du rapport) n'a pas de détail. */
const selectedDetail = computed<{ issue: Issue | null; check: CheckResult } | null>(() => {
  const entry = selectedEntry.value;
  if (entry === null) return null;
  if (entry.kind === 'check') return { issue: null, check: entry.check };
  const check = (report.value?.checks ?? []).find((c) => c.id === entry.checkId);
  return check === undefined ? null : { issue: entry.issue, check };
});

/** « Ouvrir dans l'IDE » disponible : fenêtre d'au moins 1024 px — en dessous, l'IDE n'y
 *  est pas disponible (même seuil que la garde de route, `router.ts`). */
const ideAvailable = computed(() => viewportWidth.value >= LG_MIN_WIDTH);

/** « Ouvrir dans l'IDE » : navigue vers l'IDE de la sandbox avec `file` et `line` (route
 *  nommée `ide`, `../../ide.sdd` « Ouvrir à une position »). */
function openInIde(file: string, line: number): void {
  if (props.project === undefined || props.sandbox === undefined) return;
  void router.push({
    name: 'ide',
    params: { projectName: props.project, sandboxName: props.sandbox },
    query: { file, line: String(line) },
  });
}

/** Disposition : la liste et le détail sont côte à côte à partir de 800 px de largeur DU
 *  WIDGET (pas de fenêtre). Une requête de conteneur CSS ne peut pas déplacer une seule
 *  instance entre « sous l'entrée choisie » et « panneau latéral » : la largeur du widget
 *  est mesurée par `ResizeObserver` sur sa racine (gardé par `typeof` : absent de jsdom),
 *  et le détail est rendu sous l'entrée choisie ou à côté de la liste. */
const SIDE_BY_SIDE_MIN_WIDTH = 800;

const widgetRoot = ref<HTMLElement | null>(null);
const sideBySide = ref(false);
let sizeObserver: ResizeObserver | undefined;

onMounted(() => {
  const el = widgetRoot.value;
  if (el === null || typeof ResizeObserver === 'undefined') return;
  sizeObserver = new ResizeObserver((entries) => {
    const entry = entries[0];
    if (entry !== undefined) sideBySide.value = entry.contentRect.width >= SIDE_BY_SIDE_MIN_WIDTH;
  });
  sizeObserver.observe(el);
});

onBeforeUnmount(() => {
  sizeObserver?.disconnect();
  sizeObserver = undefined;
});

// --- Vérifications --------------------------------------------------------------------------

/** Vignette : une par vérification, valeur issue des compteurs d'issues du rapport. */
interface Tile {
  id: string;
  name: string;
  state: string;
  tone: 'ok' | 'warn' | 'fail' | 'muted';
  value: string;
}

function tileFor(check: CheckResult, own: Issue[]): Tile {
  const errors = own.filter((i) => i.severity === 'error').length;
  const warnings = own.length - errors;
  let value: string;
  if (errors > 0) value = plural(errors, 'erreur');
  else if (warnings > 0) value = plural(warnings, 'avertissement');
  else if (check.status === 'passed' && check.kind !== 'tests') value = 'propre';
  else value = checkLabels[check.status];
  const tone: Tile['tone'] =
    check.status === 'passed' ? 'ok' : check.status === 'skipped' ? 'muted' : check.status === 'failed' ? 'fail' : 'warn';
  return {
    id: check.id,
    name: `${check.id} (${KIND_LABELS[check.kind]})`,
    state: checkLabels[check.status],
    tone,
    value,
  };
}

/** Ligne de vérification rendue : son résultat brut (`report.checks`, tel quel — la tuile
 *  en est dérivée, il est donc toujours là), la tuile affichée et ses issues
 *  (`report.issues` dont `check_id` est le sien). */
interface CheckRow {
  tile: Tile;
  check: CheckResult;
  issues: Issue[];
}

const checkRows = computed<CheckRow[]>(() => {
  const issues = report.value?.issues ?? [];
  return (report.value?.checks ?? []).map((check): CheckRow => {
    const own = issues.filter((i) => i.check_id === check.id);
    return { tile: tileFor(check, own), check, issues: own };
  });
});

/** Identifiants des vérifications dépliées : plusieurs peuvent l'être ensemble ; l'état
 *  survit à un recalcul tant que l'identifiant existe — un id disparu est simplement
 *  ignoré (aucune tuile ne le porte plus). */
const openChecks = ref<Set<string>>(new Set());

function isOpen(id: string): boolean {
  return openChecks.value.has(id);
}

function toggleCheck(id: string): void {
  const next = new Set(openChecks.value);
  if (next.has(id)) next.delete(id);
  else next.add(id);
  openChecks.value = next;
}

/** Éléments des lignes de vérification, pour le défilement depuis un avertissement ; les
 *  fonctions de référence sont stables par identifiant (une seule pose par élément). */
const checkEls = new Map<string, HTMLElement>();
const checkElFns = new Map<string, (el: unknown) => void>();

function checkElRef(id: string): (el: unknown) => void {
  let fn = checkElFns.get(id);
  if (fn === undefined) {
    fn = (el: unknown): void => {
      if (el instanceof HTMLElement) checkEls.set(id, el);
      else checkEls.delete(id);
    };
    checkElFns.set(id, fn);
  }
  return fn;
}

/** Ouvre une vérification (depuis son avertissement de synthèse) : l'amène dans l'onglet
 *  « Vérifications », la déplie, puis fait défiler jusqu'à elle une fois le détail rendu. */
function openCheck(id: string): void {
  activeTab.value = 'checks';
  if (!openChecks.value.has(id)) {
    const next = new Set(openChecks.value);
    next.add(id);
    openChecks.value = next;
  }
  void nextTick(() => {
    checkEls.get(id)?.scrollIntoView?.({ block: 'nearest' });
  });
}

/** Avertissement de synthèse : un texte, et l'identifiant de la vérification visée le cas
 *  échéant. Un avertissement qui vise une vérification devient un lien qui la déplie et
 *  fait défiler jusqu'à elle ; un langage non vérifié n'a rien à déplier (`checkId` nul).
 *  Jamais un vert qui masque une mesure manquante. */
interface HealthWarning {
  text: string;
  checkId: string | null;
}

const warnings = computed<HealthWarning[]>(() => {
  const list: HealthWarning[] = [];
  for (const c of report.value?.checks ?? []) {
    if (c.status === 'errored') {
      list.push({
        text: `La vérification « ${c.id} » est en erreur : la mesure est manquante.`,
        checkId: c.id,
      });
    }
  }
  for (const lang of report.value?.unchecked_languages ?? []) {
    list.push({
      text: `Langage « ${lang} » non vérifié : aucun preset de vérification.`,
      checkId: null,
    });
  }
  return list;
});

// --- Couverture ------------------------------------------------------------------------------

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
  const shown = ranges
    .slice(0, 3)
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

// --- Recalcul --------------------------------------------------------------------------------

const refreshError = ref<string | null>(null);
const refreshing = ref(false);

/** « Recalculer » : POST …/code-health/refresh (geste de l'utilisateur), puis relecture
 *  de la clé partagée par le store. L'onglet, la recherche et les filtres survivent :
 *  leur état vit dans le widget, pas dans le rapport. */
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
  <div ref="widgetRoot" class="health-widget" data-widget="code-health">
    <p v-if="sandbox === undefined" class="hw-error" role="alert">
      Le widget code-health exige une sandbox.
    </p>
    <LoadingSkeleton v-else-if="healthState === 'loading'" />
    <ErrorCard v-else-if="healthError !== null && displayed === null" :message="healthError" />
    <template v-else-if="displayed !== null">
      <!-- Premier calcul : aucun rapport encore — ni couverture ni statut, ni triage. -->
      <div v-if="firstComputation" data-test="health-loading" class="hw-loading" role="status">
        <LoadingSkeleton />
        <p>Premier calcul en cours…</p>
      </div>

      <div v-else class="hw-body">
        <!-- Sondage en échec : le dernier rapport reste affiché, signalé comme tel
             (jamais présenté comme à jour), avec le message de l'erreur. -->
        <p v-if="healthError !== null" data-test="health-poll-error" class="hw-poll-error" role="alert">
          Actualisation impossible : données possiblement périmées ({{ healthError }}).
        </p>

        <!-- En tête, toujours visibles : statut, synthèse, fraîcheur, « Recalculer »,
             pastilles, puis les avertissements de mesure manquante. -->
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
          <p data-test="health-synthesis" class="hw-synthesis">{{ synthesis }}</p>
          <button
            type="button"
            data-test="health-refresh"
            class="hw-btn"
            :disabled="refreshing"
            @click="refresh"
          >
            {{ refreshing ? 'Recalcul en cours…' : 'Recalculer' }}
          </button>
        </div>

        <div class="hw-pills">
          <span data-test="pill-errors" class="hw-pill" :class="countClass(errorCount, 'hw-pill--err')">{{ plural(errorCount, 'erreur') }}</span>
          <span data-test="pill-warnings" class="hw-pill" :class="countClass(warningCount, 'hw-pill--warn')">{{ plural(warningCount, 'avertissement') }}</span>
          <span data-test="pill-coverage" class="hw-pill" :class="summary?.coverage_percent == null ? 'hw-pill--warn' : ''">
            {{ summary?.coverage_percent == null ? 'Couverture : non mesurée' : `Couverture : ${formatPercent(summary.coverage_percent)} %` }}
          </span>
          <span data-test="pill-checks" class="hw-pill">{{ plural(checksCount, 'vérification') }}</span>
        </div>

        <!-- Avertissements de mesure manquante : jamais un vert qui les masque. Un
             avertissement qui vise une vérification `errored` est un lien qui l'ouvre, la
             déplie et fait défiler jusqu'à elle ; un langage non vérifié reste un texte. -->
        <ul v-if="warnings.length > 0" class="hw-warnings">
          <li v-for="warning in warnings" :key="warning.text" data-test="health-warning" class="hw-warning">
            <button
              v-if="warning.checkId !== null"
              type="button"
              data-test="health-warning-link"
              class="hw-warning__link"
              @click="openCheck(warning.checkId)"
            >
              {{ warning.text }}
            </button>
            <template v-else>{{ warning.text }}</template>
          </li>
        </ul>

        <!-- Triage : Diagnostics (ouvert par défaut), Vérifications, Couverture. -->
        <div role="tablist" class="hw-tabs" aria-label="Santé du code">
          <button
            type="button"
            role="tab"
            id="hw-tab-diagnostics"
            data-test="tab-diagnostics"
            class="hw-tab"
            :class="{ 'hw-tab--active': activeTab === 'diagnostics' }"
            :aria-selected="activeTab === 'diagnostics' ? 'true' : 'false'"
            aria-controls="hw-panel-diagnostics"
            @click="openTab('diagnostics')"
          >
            Diagnostics ({{ diagnosticCount }})
          </button>
          <button
            type="button"
            role="tab"
            id="hw-tab-checks"
            data-test="tab-checks"
            class="hw-tab"
            :class="{ 'hw-tab--active': activeTab === 'checks' }"
            :aria-selected="activeTab === 'checks' ? 'true' : 'false'"
            aria-controls="hw-panel-checks"
            @click="openTab('checks')"
          >
            Vérifications ({{ checksCount }})
          </button>
          <button
            type="button"
            role="tab"
            id="hw-tab-coverage"
            data-test="tab-coverage"
            class="hw-tab"
            :class="{ 'hw-tab--active': activeTab === 'coverage' }"
            :aria-selected="activeTab === 'coverage' ? 'true' : 'false'"
            aria-controls="hw-panel-coverage"
            @click="openTab('coverage')"
          >
            Couverture
          </button>
        </div>

        <!-- Diagnostics : recherche + deux filtres, puis la liste (erreurs avant
             avertissements) et le détail de l'entrée choisie (la première par défaut).
             Côte à côte à partir de 800 px de largeur DU WIDGET ; en dessous, le détail
             se déplie sous l'entrée choisie. -->
        <section
          v-if="activeTab === 'diagnostics'"
          role="tabpanel"
          id="hw-panel-diagnostics"
          data-test="panel-diagnostics"
          class="hw-panel"
          aria-labelledby="hw-tab-diagnostics"
        >
          <div class="hw-filters">
            <input
              v-model="search"
              type="search"
              data-test="diagnostic-search"
              class="hw-filter hw-filter--search"
              placeholder="Rechercher (chemin, message, code)"
              aria-label="Rechercher un diagnostic"
            />
            <select v-model="severityFilter" data-test="filter-severity" class="hw-filter" aria-label="Filtrer par sévérité">
              <option value="all">Toutes les sévérités</option>
              <option value="error">Erreur</option>
              <option value="warning">Avertissement</option>
            </select>
            <select v-model="checkFilter" data-test="filter-check" class="hw-filter" aria-label="Filtrer par vérification">
              <option value="all">Toutes les vérifications</option>
              <option v-for="c in report?.checks ?? []" :key="c.id" :value="c.id">{{ c.id }}</option>
            </select>
          </div>

          <div class="hw-diag" :class="{ 'hw-diag--side': sideBySide }">
            <div class="hw-diag-list">
              <ul v-if="shownEntries.length > 0" class="hw-entries">
                <template v-for="entry in shownEntries" :key="entry.key">
                  <li
                    data-test="diagnostic-entry"
                    class="hw-entry"
                    :class="[
                      entry.kind === 'issue' ? `hw-entry--${entry.severity}` : 'hw-entry--check',
                      { 'hw-entry--selected': selectedEntry?.key === entry.key },
                    ]"
                    tabindex="0"
                    @click="selectEntry(entry)"
                    @keydown.enter.prevent="selectEntry(entry)"
                    @keydown.space.prevent="selectEntry(entry)"
                  >
                    <template v-if="entry.kind === 'issue'">
                      <!-- La sévérité est toujours dite en mot, jamais portée par la couleur seule. -->
                      <span class="hw-entry__word">{{ entry.severity === 'error' ? 'erreur' : 'avertissement' }}</span>
                      <span data-test="issue-path" class="hw-issue-path" :title="entry.issue.path">
                        {{ truncatePath(entry.issue.path) }}
                      </span>
                      <span class="hw-entry__loc">:{{ entry.issue.line }}:{{ entry.issue.column }}</span>
                      <span v-if="entry.issue.code" class="mono">{{ entry.issue.code }}</span>
                      <span class="hw-entry__message">{{ entry.issue.message }}</span>
                      <span class="hw-entry__check">{{ entry.checkId }}</span>
                    </template>
                    <template v-else>
                      <!-- Vérification `failed`/`errored` SANS issue : identifiant, statut. -->
                      <span class="hw-entry__word">{{ checkLabels[entry.check.status] }}</span>
                      <span class="hw-entry__check">{{ entry.checkId }}</span>
                    </template>
                  </li>
                  <!-- Le détail se déplie SOUS l'entrée choisie (widget plus étroit que
                       800 px de large). -->
                  <li
                    v-if="!sideBySide && selectedDetail !== null && selectedEntry !== null && selectedEntry.key === entry.key"
                    class="hw-entry-detail"
                  >
                    <CodeHealthDiagnosticDetail
                      :issue="selectedDetail.issue"
                      :check="selectedDetail.check"
                      :ide-available="ideAvailable"
                      @open-ide="openInIde"
                    />
                  </li>
                </template>
              </ul>
              <p v-if="hiddenEntryCount > 0" data-test="diagnostic-more" class="hw-more">
                … {{ hiddenEntryCount }} autres
              </p>
              <p v-if="filteredEntries.length === 0" data-test="diagnostic-empty" class="hw-empty">
                Aucun diagnostic ne correspond.
              </p>
            </div>

            <!-- Côte à côte (widget d'au moins 800 px de large) : le détail de l'entrée
                 choisie à côté de la liste. -->
            <div v-if="sideBySide && selectedDetail !== null" class="hw-diag-side">
              <CodeHealthDiagnosticDetail
                :issue="selectedDetail.issue"
                :check="selectedDetail.check"
                :ide-available="ideAvailable"
                @open-ide="openInIde"
              />
            </div>
          </div>
        </section>

        <!-- Vérifications : une ligne par vérification, dépliable — le détail de CETTE
             vérification (`CodeHealthCheckDetail` : faits, issues, sortie). Plusieurs
             détails peuvent être ouverts ensemble ; l'état d'ouverture survit à un
             recalcul tant que l'identifiant existe. -->
        <section
          v-else-if="activeTab === 'checks'"
          role="tabpanel"
          id="hw-panel-checks"
          data-test="panel-checks"
          class="hw-panel"
          aria-labelledby="hw-tab-checks"
        >
          <ul class="hw-checks">
            <li
              v-for="row in checkRows"
              :key="row.tile.id"
              :ref="checkElRef(row.tile.id)"
              data-test="health-check"
              :data-check-id="row.tile.id"
              class="hw-check"
              :class="`hw-check--${row.tile.tone}`"
            >
              <!-- La ligne : un bouton pleine largeur (clavier natif Entrée/Espace) qui
                   déplie le détail de CETTE vérification dessous. -->
              <button
                type="button"
                data-test="health-check-row"
                class="hw-check__row"
                :aria-expanded="isOpen(row.tile.id) ? 'true' : 'false'"
                @click="toggleCheck(row.tile.id)"
              >
                <span class="hw-check__chevron" aria-hidden="true">{{ isOpen(row.tile.id) ? '▾' : '▸' }}</span>
                <span class="hw-check__name">{{ row.tile.name }}</span>
                <span class="hw-check__state">{{ row.tile.state }}</span>
                <span class="hw-check__value">{{ row.tile.value }}</span>
              </button>
              <CodeHealthCheckDetail
                v-if="isOpen(row.tile.id)"
                class="hw-check__detail"
                :check="row.check"
                :issues="row.issues"
              />
            </li>
          </ul>
        </section>

        <!-- Couverture : pourcentage global, liste par fichier (`summary.files`), puis
             « Code neuf (base …) » (`report.new_code`). La liste par fichier n'existe
             dans le DOM que dans cet onglet. Mesure absente : « non mesurée » en
             avertissement, jamais « 0 % ». -->
        <section
          v-else
          role="tabpanel"
          id="hw-panel-coverage"
          data-test="panel-coverage"
          class="hw-panel"
          aria-labelledby="hw-tab-coverage"
        >
          <div v-if="summary !== null && summary.coverage_percent != null" data-test="health-coverage" class="hw-coverage-block">
            <p class="hw-coverage">Couverture : {{ formatPercent(summary.coverage_percent) }} %</p>
            <ul v-if="summary.files.length > 0" class="hw-files">
              <li v-for="f in summary.files" :key="f.path" data-test="file-coverage" class="hw-file">
                <span class="hw-file__path" :title="f.path">{{ truncatePath(f.path) }}</span>
                <span class="hw-file__pct">{{ formatPercent(f.percent) }} %</span>
                <span v-if="(gapsByPath.get(f.path) ?? []).length > 0" class="hw-file__gaps">
                  non couvert : {{ gapText(gapsByPath.get(f.path) ?? []) }}
                </span>
              </li>
            </ul>
          </div>
          <p v-else data-test="health-coverage" class="hw-coverage hw-coverage--warn">
            Couverture : non mesurée
          </p>

          <!-- Section « Code neuf » (report.new_code), comme l'ancienne carte Santé. -->
          <div v-if="report?.new_code" data-test="new-code" class="hw-new-code">
            <p>Code neuf (base {{ report.new_code.base }}) : {{ report.new_code.issues.length }} issue(s)</p>
          </div>
        </section>
      </div>

      <p v-if="refreshError" data-test="health-refresh-error" class="hw-error">{{ refreshError }}</p>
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

/* Pastilles : erreurs, avertissements, couverture, nombre de vérifications. */
.hw-pills {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.hw-pill {
  font-size: 12px;
  padding: 2px 8px;
  border-radius: 999px;
  border: 1px solid var(--border, #d1d9e0);
  color: var(--muted, #59636e);
  overflow-wrap: anywhere;
}

.hw-pill--ok {
  color: var(--ok, #1a7f37);
  border-color: var(--ok, #1a7f37);
}

.hw-pill--err {
  color: var(--err, #cf222e);
  border-color: var(--err, #cf222e);
}

.hw-pill--warn {
  color: var(--warn, #9a6700);
  border-color: var(--warn, #9a6700);
}

/* Onglets du triage. */
.hw-tabs {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
  border-bottom: 1px solid var(--border, #d1d9e0);
}

.hw-tab {
  padding: 6px 12px;
  border: 1px solid transparent;
  border-bottom: none;
  border-radius: 8px 8px 0 0;
  background: transparent;
  color: var(--muted, #59636e);
  font: inherit;
  font-size: 13px;
  cursor: pointer;
}

.hw-tab--active {
  color: var(--text, inherit);
  font-weight: 600;
  border-color: var(--border, #d1d9e0);
  background: var(--surface-2, #f6f8fa);
}

.hw-tab:focus-visible {
  outline: 2px solid var(--accent, #4c6ef5);
  outline-offset: 2px;
}

.hw-panel {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
}

/* Recherche et filtres des diagnostics. */
.hw-filters {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.hw-filter {
  min-height: var(--ctl-h, 32px);
  padding: 0 8px;
  border: 1px solid var(--border, #d1d9e0);
  border-radius: 6px;
  background: var(--surface-2, #f6f8fa);
  color: var(--text, inherit);
  font: inherit;
  font-size: 13px;
  min-width: 0;
}

.hw-filter--search {
  flex: 1 1 160px;
}

.hw-filter:focus-visible {
  outline: 2px solid var(--accent, #4c6ef5);
  outline-offset: 2px;
}

/* Diagnostics : la liste et le détail de l'entrée choisie. Côte à côte à partir de
   800 px de largeur DU WIDGET (mesurée sur sa racine par `ResizeObserver` — pas de
   fenêtre) ; en dessous, le détail se déplie sous l'entrée choisie. */
.hw-diag {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
}

.hw-diag--side {
  flex-direction: row;
  align-items: flex-start;
}

.hw-diag-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
}

.hw-diag--side .hw-diag-list {
  flex: 1 1 0;
}

.hw-diag-side {
  flex: 1 1 0;
  min-width: 0;
  padding: 8px 10px;
  border: 1px solid var(--border, #d1d9e0);
  border-radius: 8px;
  background: var(--surface-2, #f6f8fa);
}

/* Liste des diagnostics : une entrée par issue (ou par vérification en échec sans issue). */
.hw-entries {
  list-style: none;
  margin: 0;
  padding: 0;
  display: grid;
  gap: 6px;
}

.hw-entry {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 6px;
  min-width: 0;
  padding: 6px 10px;
  border: 1px solid var(--border, #d1d9e0);
  border-left-width: 4px;
  border-radius: 8px;
  font-size: 13px;
  overflow-wrap: anywhere;
  cursor: pointer;
}

/* Entrée choisie : son détail est rendu dessous (widget étroit) ou à côté (widget large). */
.hw-entry--selected {
  box-shadow: inset 0 0 0 1px var(--accent, #4c6ef5);
}

/* Entrée focusable au clavier (Tab, puis Entrée/Espace pour choisir). */
.hw-entry:focus-visible {
  outline: 2px solid var(--accent, #4c6ef5);
  outline-offset: 2px;
}

/* Le détail déplié SOUS l'entrée choisie (widget plus étroit que 800 px). */
.hw-entry-detail {
  list-style: none;
  min-width: 0;
  padding: 8px 10px;
  border: 1px solid var(--border, #d1d9e0);
  border-left: 4px solid var(--accent, #4c6ef5);
  border-radius: 8px;
  background: var(--surface-2, #f6f8fa);
}

.hw-entry--error {
  border-left-color: var(--err, #cf222e);
}

.hw-entry--warning {
  border-left-color: var(--warn, #9a6700);
}

.hw-entry--check {
  border-left-color: var(--err, #cf222e);
}

.hw-entry__word {
  font-weight: 600;
}

.hw-entry--error .hw-entry__word {
  color: var(--err, #cf222e);
}

.hw-entry--warning .hw-entry__word {
  color: var(--warn, #9a6700);
}

.hw-entry__loc,
.hw-entry__check {
  color: var(--muted, #59636e);
}

.mono {
  font-family: var(--font-mono);
}

.hw-more,
.hw-empty {
  margin: 0;
  color: var(--muted, #59636e);
  font-size: 12px;
}

.hw-coverage {
  margin: 0;
  font-size: 13px;
}

.hw-coverage--warn {
  color: var(--warn, #9a6700);
}

.hw-coverage-block {
  display: grid;
  gap: 6px;
  min-width: 0;
}

.hw-checks {
  list-style: none;
  margin: 0;
  padding: 0;
  display: grid;
  gap: 6px;
}

/* Une vérification : un conteneur — la ligne (le bouton) et, déplié dessous, le détail de
   cette vérification. */
.hw-check {
  min-width: 0;
}

/* La ligne : un bouton pleine largeur, visuellement identique à l'ancienne ligne
   (bordure, gabarit, typographie). */
.hw-check__row {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 8px;
  width: 100%;
  min-width: 0;
  padding: 6px 10px;
  border: 1px solid var(--border, #d1d9e0);
  border-left-width: 4px;
  border-radius: 8px;
  background: transparent;
  color: inherit;
  font: inherit;
  font-size: 13px;
  text-align: left;
  cursor: pointer;
}

.hw-check__row:focus-visible {
  outline: 2px solid var(--accent, #4c6ef5);
  outline-offset: 2px;
}

.hw-check__chevron {
  color: var(--muted, #59636e);
  font-size: 11px;
}

.hw-check--ok .hw-check__row {
  border-left-color: var(--ok, #1a7f37);
}

.hw-check--warn .hw-check__row {
  border-left-color: var(--warn, #9a6700);
}

.hw-check--fail .hw-check__row {
  border-left-color: var(--err, #cf222e);
}

.hw-check--muted .hw-check__row {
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

.hw-check__detail {
  padding: 8px 10px 2px;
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

/* Un avertissement qui vise une vérification : le texte est un lien qui la déplie. */
.hw-warning__link {
  display: block;
  width: 100%;
  padding: 0;
  border: none;
  background: transparent;
  color: inherit;
  font: inherit;
  text-align: left;
  text-decoration: underline;
  cursor: pointer;
  overflow-wrap: anywhere;
}

.hw-warning__link:focus-visible {
  outline: 2px solid var(--accent, #4c6ef5);
  outline-offset: 2px;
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
  margin: 0;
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