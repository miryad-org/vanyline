<script setup lang="ts">
import { computed, ref } from 'vue';
import { formatBody, summarizeActivity } from './chatParts';
import type { ActivityStep } from './chatParts';
import ChatCodeBlock from './ChatCodeBlock.vue';

/** Activité de l'agent (`chatRender.sdd`, Exposes `ChatActivity`) : un
 *  `<details>` replié dont le résumé est `summarizeActivity` ; au dépli, une
 *  ligne par pas ; le détail d'un pas montre D'ABORD le script que le modèle a
 *  envoyé (`ChatCodeBlock` de langage `rhai`, « … source tronqué » si
 *  `scriptTruncated`), puis le résultat ou l'erreur dans un `<pre>` de hauteur
 *  bornée, précédé de l'étiquette « Résultat » / « Erreur ». Un pas sans
 *  source n'affiche que son corps. Un pas SANS détail (`hasDetail` faux —
 *  reprise d'une session) affiche « détail non conservé » en `--muted`, sans
 *  bouton ni étiquette ni `<pre>`. Aucune couleur en dur : uniquement les
 *  jetons de `frontend/src/theme.css` (Must `chatRender.sdd`). Rien n'est
 *  journalisé. */
const props = defineProps<{
  /** Les pas d'activité du bloc (`groupParts` → bloc `activity`). */
  steps: ActivityStep[];
}>();

/** Suffixe d'échec que `summarizeActivity` joint à son résumé : il est rendu
 *  séparément, en pastille `var(--warn)`, pour ne pas le dupliquer. */
const FAILED_SUFFIX = '⚠ échec';

/** Le bloc est-il déplié ? Piloté par le composant (clic sur le résumé) pour
 *  que les lignes de pas — et les corps de pas — n'existent dans le DOM qu'à
 *  leur affichage (Scenario `activite_repliee_puis_depliee`). */
const expanded = ref(false);

/** Résumé sans le suffixe « ⚠ échec » : la pastille d'échec est rendue à
 *  part, colorée `var(--warn)`. */
const baseSummary = computed(() => {
  const summary = summarizeActivity(props.steps);
  return summary.endsWith(FAILED_SUFFIX)
    ? summary.slice(0, -FAILED_SUFFIX.length).trimEnd()
    : summary;
});

/** Vrai si au moins un pas a échoué : affiche la pastille « ⚠ échec ». */
const failed = computed(() => props.steps.some((step) => step.failed));

/** Indices des pas dont le corps est déplié : le corps (`<pre>`) n'est dans
 *  le DOM qu'une fois le pas déplié (`v-if`, Scenario
 *  `activite_repliee_puis_depliee`). */
const openBodies = ref<number[]>([]);

function toggleBody(index: number): void {
  const at = openBodies.value.indexOf(index);
  if (at === -1) openBodies.value.push(index);
  else openBodies.value.splice(at, 1);
}

function isBodyOpen(index: number): boolean {
  return openBodies.value.includes(index);
}

/** Durée d'un pas : « 120 ms » jusqu'à 1000 ms compris, « 1,2 s » au-delà —
 *  même format que le résumé de `summarizeActivity`. */
function formatDuration(ms: number): string {
  if (ms >= 1000) return `${(ms / 1000).toFixed(1).replace('.', ',')} s`;
  return `${ms} ms`;
}

/** Corps formaté d'un pas (`formatBody`, `chatParts.ts`) : JSON ré-indenté,
 *  texte coupé à 4000 caractères sinon ; « … tronqué » est ajouté par le
 *  gabarit. Le corps s'affiche en texte brut, jamais interprété (Must not). */
function bodyOf(step: ActivityStep) {
  return formatBody(step.body);
}
</script>

<template>
  <details class="chat-activity" :open="expanded">
    <summary class="chat-activity__summary" @click.prevent="expanded = !expanded">
      <svg
        class="chat-activity__chevron"
        :class="{ 'chat-activity__chevron--open': expanded }"
        viewBox="0 0 16 16"
        width="12"
        height="12"
        aria-hidden="true"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
        stroke-linecap="round"
        stroke-linejoin="round"
      >
        <polyline points="6 4 10 8 6 12" />
      </svg>
      <span class="chat-activity__summary-text">{{ baseSummary }}</span>
      <span v-if="failed" class="chat-activity__fail">{{ FAILED_SUFFIX }}</span>
    </summary>
    <ul v-if="expanded" class="chat-activity__steps">
      <li v-for="(step, index) in steps" :key="index" class="chat-activity__step">
        <div class="chat-activity__step-head">
          <span class="chat-activity__label">{{ step.label }}</span>
          <span v-if="step.detail !== ''" class="chat-activity__detail">{{ step.detail }}</span>
          <span v-if="step.durationMs > 0" class="chat-activity__duration">{{ formatDuration(step.durationMs) }}</span>
          <span v-if="step.failed" class="chat-activity__step-fail">⚠</span>
        </div>
        <button
          v-if="step.hasDetail"
          type="button"
          class="chat-activity__toggle"
          @click="toggleBody(index)"
        >
          {{ isBodyOpen(index) ? 'Masquer le détail' : 'Voir le détail' }}
        </button>
        <!-- Pas SANS détail (reprise d'une session : la route d'historique ne
             rend que des `tool_call_summary`, DEC-30) : ni bouton, ni étiquette,
             ni `<pre>` vide — « détail non conservé » (`chatRender.sdd`,
             Scenario `pas_repris_sans_detail`). -->
        <span v-else class="chat-activity__no-detail">détail non conservé</span>
        <div v-if="step.hasDetail && isBodyOpen(index)" class="chat-activity__detail-body">
          <!-- Le source envoyé par le modèle, en lecture seule et colorisé comme
               le reste du chat (`chatRender.sdd`, Exposes `ChatActivity`), avant
               le résultat. Le source n'est jamais interprété comme HTML. -->
          <template v-if="step.script !== ''">
            <div class="chat-activity__script">
              <ChatCodeBlock :code="step.script" language="rhai" />
            </div>
            <p v-if="step.scriptTruncated" class="chat-activity__script-truncated">
              … source tronqué
            </p>
          </template>
          <span class="chat-activity__body-label">{{ step.failed ? 'Erreur' : 'Résultat' }}</span>
          <pre class="chat-activity__body"
            >{{ bodyOf(step).text }}{{ bodyOf(step).truncated ? '… tronqué' : '' }}</pre
          >
        </div>
      </li>
    </ul>
  </details>
</template>

<style scoped>
.chat-activity {
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 6px;
}

.chat-activity__summary {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 6px 8px;
  font-size: 12px;
  color: var(--muted);
  cursor: pointer;
  list-style: none;
}

.chat-activity__summary::-webkit-details-marker {
  display: none;
}

.chat-activity__chevron {
  flex: none;
  transition: transform 0.15s ease;
}

.chat-activity__chevron--open {
  transform: rotate(90deg);
}

.chat-activity__fail {
  color: var(--warn);
}

.chat-activity__steps {
  margin: 0;
  padding: 0;
  list-style: none;
}

.chat-activity__step {
  padding: 4px 8px 6px;
  border-top: 1px solid var(--border);
}

.chat-activity__step-head {
  display: flex;
  align-items: baseline;
  gap: 6px;
  font-size: 12px;
}

.chat-activity__label {
  font-weight: 600;
  font-size: 12px;
  color: var(--text);
}

.chat-activity__detail {
  color: var(--muted);
  font-size: 12px;
}

.chat-activity__duration {
  margin-left: auto;
  color: var(--muted);
  font-size: 12px;
}

.chat-activity__step-fail {
  color: var(--warn);
}

.chat-activity__toggle {
  background: none;
  border: none;
  padding: 0;
  margin-top: 2px;
  color: var(--muted);
  font-size: 11px;
  font-family: inherit;
  cursor: pointer;
}

.chat-activity__toggle:hover {
  color: var(--text);
}

/* Pas sans détail : « détail non conservé » à la place du bouton
   (`chatRender.sdd`, Scenario `pas_repris_sans_detail`) — même position et
   même taille que le bouton, en `--muted`. */
.chat-activity__no-detail {
  display: block;
  margin-top: 2px;
  color: var(--muted);
  font-size: 11px;
}

/* Conteneur du source : hauteur bornée à 240 px avec défilement —
   `ChatCodeBlock` ne borne que le défilement horizontal. */
.chat-activity__script {
  max-height: 240px;
  overflow: auto;
  margin-top: 4px;
}

.chat-activity__script-truncated {
  margin: 2px 0 0;
  color: var(--muted);
  font-size: 11px;
}

.chat-activity__body-label {
  display: block;
  margin-top: 6px;
  color: var(--muted);
  font-size: 11px;
}

.chat-activity__body {
  margin: 4px 0 0;
  padding: 8px;
  background: var(--surface-2);
  border-radius: 4px;
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text);
  max-height: 240px;
  overflow: auto;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}
</style>