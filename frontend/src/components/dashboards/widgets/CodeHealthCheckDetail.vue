<script setup lang="ts">
// CodeHealthCheckDetail — détail déplié d'UNE vérification (contrat : CodeHealthWidget.sdd,
// « Détail d'une vérification », Owns ./CodeHealthCheckDetail.vue) : une ligne de faits
// (statut, code de sortie, durée), les issues de CETTE vérification (50 au plus puis
// « … N autres ») et la sortie de la commande dans un bloc monospace défilant — texte brut,
// jamais interprété (interpolation `{{ }}`, aucun v-html) — avec un bouton « Copier la
// sortie ». Pour une vérification `errored` (non lancée, mesure manquante), une ligne
// d'avertissement FIXE (« La vérification n'a pas pu s'exécuter ») est mise en tête, sans
// répéter la sortie. Le widget gère l'ouverture ; les issues arrivent déjà
// filtrées sur ce check. Couleurs : jetons du thème uniquement, jamais de hex.

import { computed, onBeforeUnmount, ref } from 'vue';
import type {
  CheckResult,
  CheckStatus,
  Issue,
  Severity,
} from '@vanyline/protocol/generated/health-report';

const props = defineProps<{
  /** La vérification dépliée (telle que rendue par l'API, jamais requalifiée). */
  check: CheckResult;
  /** Issues dont `check_id` est celle de `check` (filtrées par le widget appelant). */
  issues: Issue[];
}>();

/** Issues affichées au plus ; au-delà, « … N autres ». */
const MAX_ISSUES = 50;

/** Durée d'affichage du retour « Copié », en millisecondes. */
const COPIED_MS = 1500;

const STATUS_LABELS: Record<CheckStatus, string> = {
  passed: 'réussi',
  failed: 'échec',
  errored: 'erreur',
  skipped: 'ignoré',
};

const SEVERITY_LABELS: Record<Severity, string> = {
  error: 'erreur',
  warning: 'avertissement',
};

const statusLabel = computed(() => STATUS_LABELS[props.check.status]);

/** Code de sortie : « — » s'il est absent (non démarrée ou tuée par signal). */
const exitCodeLabel = computed(() =>
  props.check.exit_code === null ? '—' : String(props.check.exit_code),
);

/** « 747 ms » sous 1000 ms ; sinon secondes à une décimale avec virgule (« 134,9 s »). */
const durationLabel = computed(() => {
  const ms = props.check.duration_ms;
  if (ms < 1000) return `${ms} ms`;
  return `${(ms / 1000).toFixed(1).replace('.', ',')} s`;
});

const shownIssues = computed(() => props.issues.slice(0, MAX_ISSUES));
const hiddenIssues = computed(() => props.issues.length - MAX_ISSUES);

const copied = ref(false);
let copyTimer: number | undefined;

function copyOutput(): void {
  // Garde si l'API presse-papiers est absente du navigateur : on ne bloque pas le retour.
  if (navigator.clipboard) {
    void navigator.clipboard.writeText(props.check.output_tail).catch(() => {});
  }
  copied.value = true;
  if (copyTimer !== undefined) window.clearTimeout(copyTimer);
  copyTimer = window.setTimeout(() => {
    copied.value = false;
  }, COPIED_MS);
}

onBeforeUnmount(() => {
  if (copyTimer !== undefined) window.clearTimeout(copyTimer);
});

function severityLabel(severity: Severity): string {
  return SEVERITY_LABELS[severity];
}
</script>

<template>
  <div class="chd" data-test="check-detail">
    <!-- Vérification `errored` (non lancée, mesure manquante) : une ligne d'avertissement
         FIXE, mise en tête, SANS répéter la sortie (elle n'apparaît qu'une fois, dans le
         bloc monospace). -->
    <p v-if="check.status === 'errored'" class="chd-alert" role="alert">
      La vérification n'a pas pu s'exécuter
    </p>
    <p class="chd-facts">
      Statut : {{ statusLabel }} · Code de sortie : {{ exitCodeLabel }} · Durée : {{ durationLabel }}
    </p>
    <ul v-if="shownIssues.length > 0" class="chd-issues">
      <li
        v-for="(issue, i) in shownIssues"
        :key="i"
        class="chd-issue"
        :class="`chd-issue--${issue.severity}`"
      >
        <span class="mono"
          >{{ issue.path }}:{{ issue.line }}<template v-if="issue.column !== 0">:{{ issue.column }}</template></span
        >
        <span v-if="issue.code" class="mono">{{ issue.code }}</span>
        <span>{{ issue.message }}</span>
        <!-- La sévérité est toujours dite en texte, jamais portée par la couleur seule. -->
        <span class="chd-severity">{{ severityLabel(issue.severity) }}</span>
      </li>
    </ul>
    <p v-if="hiddenIssues > 0" class="chd-more">… {{ hiddenIssues }} autres</p>
    <pre v-if="check.output_tail !== ''" class="mono chd-output">{{ check.output_tail }}</pre>
    <button v-if="check.output_tail !== ''" type="button" class="chd-copy" @click="copyOutput">
      {{ copied ? 'Copié' : 'Copier la sortie' }}
    </button>
    <p v-else class="chd-empty">Aucune sortie.</p>
  </div>
</template>

<style scoped>
.chd {
  min-width: 0;
  overflow-x: hidden;
}

.chd-alert {
  margin: 0 0 8px;
  padding: 8px 12px;
  background: var(--surface-2);
  border: 1px solid var(--warn);
  border-radius: 8px;
  color: var(--warn);
  font-size: 13px;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.chd-facts {
  margin: 0 0 8px;
  color: var(--text);
  font-size: 13px;
}

.chd-issues {
  list-style: none;
  margin: 0;
  padding: 0;
  display: grid;
  gap: 6px;
}

.chd-issue {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 6px;
  min-width: 0;
  font-size: 13px;
  overflow-wrap: anywhere;
}

.mono {
  font-family: var(--font-mono);
}

.chd-issue--error {
  color: var(--err);
}

.chd-issue--warning {
  color: var(--warn);
}

.chd-severity {
  font-weight: 600;
}

.chd-more {
  margin: 6px 0 0;
  color: var(--muted);
  font-size: 12px;
}

.chd-output {
  margin: 8px 0;
  padding: 8px 12px;
  max-height: 240px;
  overflow: auto;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  background: var(--surface-2);
  border: 1px solid var(--border);
  border-radius: 8px;
  font-size: 12px;
}

.chd-copy {
  min-height: 32px;
  padding: 0 12px;
  border-radius: 6px;
  border: 1px solid var(--border);
  background: var(--surface-2);
  color: var(--text);
  font: inherit;
  font-size: 13px;
  cursor: pointer;
}

.chd-empty {
  margin: 8px 0 0;
  color: var(--muted);
  font-size: 13px;
}
</style>