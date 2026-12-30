<script setup lang="ts">
// CodeHealthDiagnosticDetail — détail de l'entrée diagnostic choisie (contrat :
// CodeHealthWidget.sdd, Handles « Détail de l'entrée choisie » ; le widget gère la
// sélection et la navigation). Chemin, ligne, colonne, message et code de l'issue
// (absents pour une entrée « vérification en échec sans issue » — sans fichier : ni
// « Copier chemin:ligne » ni « Ouvrir dans l'IDE »), les faits de SA vérification
// (statut, `exit_code` ou « — », durée), sa sortie (`output_tail`, texte brut jamais
// interprété — interpolation `{{ }}`, aucun `v-html` — bloc monospace défilant,
// « Copier la sortie » ; vide : « Aucune sortie. ») et « Ouvrir dans l'IDE » (désactivé
// sous 1024 px avec la raison : l'IDE n'y est pas disponible). Couleurs : jetons du
// thème uniquement.

import { computed, onBeforeUnmount, ref } from 'vue';
import type { CheckResult, CheckStatus, Issue, Severity } from '@vanyline/protocol/generated/health-report';
import { useSendToAssistant } from '../../sendToAssistant';

const props = defineProps<{
  /** L'issue choisie ; `null` pour une entrée « vérification en échec sans issue »
   *  (aucun fichier : ni « Copier chemin:ligne » ni « Ouvrir dans l'IDE »). */
  issue: Issue | null;
  /** La vérification de l'entrée (faits et sortie). */
  check: CheckResult;
  /** « Ouvrir dans l'IDE » disponible : fenêtre d'au moins 1024 px (en dessous, l'IDE
   *  n'y est pas disponible — le bouton est désactivé avec la raison). */
  ideAvailable: boolean;
}>();

const emit = defineEmits<{
  /** L'utilisateur choisit « Ouvrir dans l'IDE » : le widget navigue vers l'IDE de la
   *  sandbox avec `file` et `line` (route nommée `ide`, `../../ide.sdd`). */
  'open-ide': [file: string, line: number];
}>();

const STATUS_LABELS: Record<CheckStatus, string> = {
  passed: 'réussi',
  failed: 'échec',
  errored: 'erreur',
  skipped: 'ignoré',
};

const statusLabel = computed(() => STATUS_LABELS[props.check.status]);

/** Libellés de gravité d'une issue (`Issue.severity`, jamais reclassée). */
const SEVERITY_LABELS: Record<Severity, string> = {
  error: 'erreur',
  warning: 'avertissement',
};

/** Code de sortie : « — » s'il est absent (non démarrée ou tuée par signal). */
const exitCodeLabel = computed(() => (props.check.exit_code === null ? '—' : String(props.check.exit_code)));

/** « 747 ms » sous 1000 ms ; sinon secondes à une décimale avec virgule (« 134,9 s »). */
const durationLabel = computed(() => {
  const ms = props.check.duration_ms;
  if (ms < 1000) return `${ms} ms`;
  return `${(ms / 1000).toFixed(1).replace('.', ',')} s`;
});

/** Raison de la désactivation de « Ouvrir dans l'IDE » sous 1024 px (même formulation
 *  que la barre de contexte d'écran, `ScreenContextBar.vue`). */
const IDE_UNAVAILABLE_REASON = "L'IDE nécessite une fenêtre d'au moins 1024 px de large.";

/** Retour « Copié » de la presse-papiers : quelle bouton, puis retour au libellé. */
const copied = ref<'sortie' | 'chemin' | null>(null);
let copyTimer: number | undefined;

function copy(text: string, which: 'sortie' | 'chemin'): void {
  // Garde si l'API presse-papiers est absente du navigateur : on ne bloque pas le retour.
  if (navigator.clipboard) {
    void navigator.clipboard.writeText(text).catch(() => {});
  }
  copied.value = which;
  if (copyTimer !== undefined) window.clearTimeout(copyTimer);
  copyTimer = window.setTimeout(() => {
    copied.value = null;
  }, 1500);
}

function copyOutput(): void {
  copy(props.check.output_tail, 'sortie');
}

/** « Copier chemin:ligne » : `chemin:ligne` (la colonne n'y entre pas). */
function copyPathLine(): void {
  if (props.issue !== null) copy(`${props.issue.path}:${props.issue.line}`, 'chemin');
}

function openIde(): void {
  if (props.issue === null) return;
  emit('open-ide', props.issue.path, props.issue.line);
}

// --- « Envoyer à l'assistant » (sendToAssistant.sdd, Handles « santé ») ----------------

/** Composable (`sendToAssistant.sdd`, Exposes) : fonction `send(attachment)` jointe
 *  au registre `ide-attachments` injecté puis ouvrant l'assistant ; `null` sans
 *  registre — le bouton n'est alors pas rendu. */
const sendToAssistant = useSendToAssistant();

/** « Envoyer à l'assistant » : joint le détail — une pièce `santé` dont l'origine
 *  porte chemin, ligne et colonne de l'issue (si l'entrée en a une) — au registre
 *  injecté puis ouvre l'assistant ; rien n'est envoyé (`sendToAssistant.sdd`,
 *  Must not « envoyer un message »). Une vérification sans issue (entrée « vérification
 *  en échec ») joint statut et sortie, sans origine fichier. */
function sendDiagnosticToAssistant(): void {
  if (sendToAssistant === null) return;
  const issue = props.issue;
  if (issue !== null) {
    sendToAssistant({
      kind: 'santé',
      label: `${SEVERITY_LABELS[issue.severity]} ${props.check.id} ${issue.path}:${issue.line}`,
      source: `${issue.path}:${issue.line}:${issue.column}`,
      text: [issue.message, issue.code ?? '', props.check.output_tail]
        .filter((part) => part !== '')
        .join('\n'),
    });
    return;
  }
  sendToAssistant({
    kind: 'santé',
    label: `${STATUS_LABELS[props.check.status]} ${props.check.id}`,
    text: props.check.output_tail,
  });
}

onBeforeUnmount(() => {
  if (copyTimer !== undefined) window.clearTimeout(copyTimer);
});
</script>

<template>
  <div class="chdd" data-test="diagnostic-detail">
    <!-- L'issue choisie : chemin, ligne, colonne, code, message — absents pour une entrée
         sans fichier (vérification en échec sans issue). -->
    <template v-if="issue !== null">
      <p class="mono chdd-loc">
        {{ issue.path }}:{{ issue.line }}<template v-if="issue.column !== 0">:{{ issue.column }}</template
        ><template v-if="issue.code"> · {{ issue.code }}</template>
      </p>
      <p class="chdd-message">{{ issue.message }}</p>
    </template>

    <!-- Les faits de sa vérification : statut, code de sortie (« — » s'il est absent),
         durée. -->
    <p class="chdd-facts">
      Statut : {{ statusLabel }} · Code de sortie : {{ exitCodeLabel }} · Durée : {{ durationLabel }}
    </p>

    <!-- Sa sortie : texte brut jamais interprété, bloc monospace défilant, « Copier la
         sortie ». Vide : « Aucune sortie. » -->
    <pre v-if="check.output_tail !== ''" class="mono chdd-output">{{ check.output_tail }}</pre>
    <button v-if="check.output_tail !== ''" type="button" data-test="copy-output" class="chdd-btn" @click="copyOutput">
      {{ copied === 'sortie' ? 'Copié' : 'Copier la sortie' }}
    </button>
    <p v-else class="chdd-empty">Aucune sortie.</p>

    <!-- Entrée avec fichier : « Copier chemin:ligne » et « Ouvrir dans l'IDE » — ce
         dernier désactivé sous 1024 px, avec sa raison. -->
    <div v-if="issue !== null" class="chdd-actions">
      <button type="button" data-test="copy-path-line" class="chdd-btn" @click="copyPathLine">
        {{ copied === 'chemin' ? 'Copié' : 'Copier chemin:ligne' }}
      </button>
      <button type="button" data-test="open-in-ide" class="chdd-btn" :disabled="!ideAvailable" @click="openIde">
        Ouvrir dans l'IDE
      </button>
      <p v-if="!ideAvailable" data-test="ide-reason" class="chdd-reason">{{ IDE_UNAVAILABLE_REASON }}</p>
    </div>

    <!-- « Envoyer à l'assistant » (sendToAssistant.sdd) : joint le détail au chat de
         l'écran — rendu pour une entrée avec issue ET pour une vérification sans
         issue ; absent sans registre `ide-attachments` (tableau sans widget chat). -->
    <div v-if="sendToAssistant !== null" class="chdd-actions">
      <button type="button" data-test="send-to-assistant" class="chdd-btn" @click="sendDiagnosticToAssistant">
        Envoyer à l'assistant
      </button>
    </div>
  </div>
</template>

<style scoped>
.chdd {
  display: grid;
  gap: 8px;
  min-width: 0;
  font-size: 13px;
}

.chdd-loc,
.chdd-message {
  margin: 0;
  overflow-wrap: anywhere;
}

.chdd-facts {
  margin: 0;
  color: var(--muted, #59636e);
}

/* Sortie : bloc monospace défilant (240 px au plus), texte brut. */
.chdd-output {
  margin: 0;
  padding: 8px 12px;
  max-height: 240px;
  overflow: auto;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  background: var(--surface-2, #f6f8fa);
  border: 1px solid var(--border, #d1d9e0);
  border-radius: 8px;
  font-size: 12px;
}

.chdd-btn {
  justify-self: start;
  min-height: 32px;
  padding: 0 12px;
  border-radius: 6px;
  border: 1px solid var(--border, #d1d9e0);
  background: var(--surface-2, #f6f8fa);
  color: var(--text, inherit);
  font: inherit;
  font-size: 13px;
  cursor: pointer;
}

.chdd-btn:disabled {
  color: var(--muted, #59636e);
  cursor: not-allowed;
}

.chdd-btn:focus-visible {
  outline: 2px solid var(--accent, #4c6ef5);
  outline-offset: 2px;
}

.chdd-empty {
  margin: 0;
  color: var(--muted, #59636e);
}

.chdd-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.chdd-reason {
  margin: 0;
  color: var(--muted, #59636e);
  font-size: 12px;
  overflow-wrap: anywhere;
}

.mono {
  font-family: var(--font-mono);
}
</style>