<script setup lang="ts">
import { computed, ref } from 'vue';
import { formatBody, isActivityReasoning, reasoningSummary, summarizeActivity } from './chatParts';
import type { ActivityEntry, ActivityStep } from './chatParts';
import ChatCodeBlock from './ChatCodeBlock.vue';

/** Activité de l'agent (`chatRender.sdd`, Exposes `ChatActivity`) : un
 *  `<details>` dont le résumé est `summarizeActivity` ; au dépli, une ligne par
 *  entrée — un pas, ou un raisonnement rangé dans le groupe (pas de type
 *  raisonnement, replié sous « Raisonnement », Scenario `étapes regroupées
 *  pour de bon`). Le détail d'un pas n'a PAS de second dépliage (Scenario
 *  `détail d'une étape sans second dépliage`) : le script que le modèle a
 *  envoyé est visible d'emblée (`ChatCodeBlock` de langage `rhai`, en-tête de
 *  langage masqué, « … source tronqué » si `scriptTruncated`), seul le
 *  résultat se déplie (bouton « Résultat », `aria-expanded`) et le message
 *  d'erreur d'un pas en échec est visible sans autre clic (Scenario `erreur
 *  visible`). Un pas SANS détail (`hasDetail` faux — reprise d'une session)
 *  affiche « détail non conservé » en `--muted`, sans bouton ni étiquette ni
 *  `<pre>`. Un groupe d'une SEULE étape est déplié dès l'affichage (Scenario
 *  `étape seule dépliée`) ; le choix de l'utilisateur (replier) est conservé
 *  quand le message se met à jour. Aucune couleur en dur : uniquement les
 *  jetons de `frontend/src/theme.css` (Must `chatRender.sdd`). Rien n'est
 *  journalisé. */
const props = defineProps<{
  /** Les entrées du bloc d'activité (`groupParts` → bloc `activity`) : pas et
   *  raisonnements rangés dans le groupe. */
  steps: ActivityEntry[];
}>();

/** Suffixe d'échec que `summarizeActivity` joint à son résumé : il est rendu
 *  séparément, en pastille `var(--warn)`, pour ne pas le dupliquer. */
const FAILED_SUFFIX = '⚠ échec';

/** Nombre de pas réels du groupe : les raisonnements rangés ne comptent pas
 *  (Scenario `étapes regroupées pour de bon`). */
const stepCount = computed(
  () => props.steps.filter((entry) => !isActivityReasoning(entry)).length,
);

/** Le bloc est-il déplié ? Un groupe d'une SEULE étape est déplié dès
 *  l'affichage (Scenario `étape seule dépliée`) ; deux étapes ou plus restent
 *  repliées. Piloté par le composant (clic sur le résumé) et initialisé UNE
 *  fois : le choix de l'utilisateur (replier) est conservé quand le message se
 *  met à jour. Les lignes de pas — et les corps de pas — n'existent dans le
 *  DOM qu'à l'affichage (Scenario `activite_repliee_puis_depliee`). */
/** `null` tant que l'utilisateur n'a rien choisi : le pli suit alors le nombre
 *  d'étapes, qui grandit pendant le flux (`chatRender.sdd`, « étape seule dépliée »). */
const choice = ref<boolean | null>(null);
const expanded = computed(() => choice.value ?? stepCount.value === 1);

/** Résumé sans le suffixe « ⚠ échec » : la pastille d'échec est rendue à
 *  part, colorée `var(--warn)`. */
const baseSummary = computed(() => {
  const summary = summarizeActivity(props.steps);
  return summary.endsWith(FAILED_SUFFIX)
    ? summary.slice(0, -FAILED_SUFFIX.length).trimEnd()
    : summary;
});

/** Vrai si au moins un pas a échoué : affiche la pastille « ⚠ échec ». */
const failed = computed(() =>
  props.steps.some((entry) => !isActivityReasoning(entry) && entry.failed),
);

/** Indices des entrées dont le résultat est déplié : le `<pre>` du résultat
 *  n'est dans le DOM qu'une fois déplié (`v-if`, Scenario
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
    <summary class="chat-activity__summary" @click.prevent="choice = !expanded">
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
      <li v-for="(entry, index) in steps" :key="index" class="chat-activity__entry">
        <!-- Raisonnement RANGÉ dans le groupe (Scenario `étapes regroupées
             pour de bon`) : un pas de type raisonnement, replié sous
             « Raisonnement » — il ne compte pas dans « N étapes ». -->
        <details v-if="isActivityReasoning(entry)" class="chat-activity__reasoning">
          <!-- Même libellé que hors groupe, durée comprise
               (`lymailleTransport.sdd`, Must « Durée du raisonnement »,
               0.2.0) : « Raisonnement · 3,2 s », « Raisonnement » seul sans
               durée connue. -->
          <summary class="chat-activity__reasoning-summary">{{
            reasoningSummary(entry.durationMs)
          }}</summary>
          <p class="chat-activity__reasoning-text">{{ entry.text }}</p>
        </details>
        <div v-else class="chat-activity__step">
          <div class="chat-activity__step-head">
            <!-- Libellé SEULEMENT s'il nomme des fonctions ou un outil :
                 « Script » est le repli de `describeStep`, jamais un libellé
                 (Scenario `détail d'une étape sans second dépliage`). Le nom
                 de l'agent (`detail`) n'est pas affiché. -->
            <span v-if="entry.label !== 'Script'" class="chat-activity__label">{{ entry.label }}</span>
            <!-- Pastille « inspection » (Scenario `inspection visible`,
                 tâche 0.2.0) : un script d'inspection décrit les outils,
                 n'exécute rien — l'infobulle le dit exactement. Couleur
                 distincte par un jeton du thème (`--accent`), jamais en dur. -->
            <span
              v-if="entry.inspection"
              class="chat-activity__inspection"
              title="Script d'inspection : décrit les outils, n'exécute rien"
              >inspection</span
            >
            <span v-if="entry.durationMs > 0" class="chat-activity__duration">{{ formatDuration(entry.durationMs) }}</span>
            <span v-if="entry.failed" class="chat-activity__step-fail">⚠</span>
          </div>
          <!-- Pas SANS détail (reprise d'une session : la route d'historique
               ne rend que des `tool_call_summary`, DEC-30) : ni bouton, ni
               étiquette, ni `<pre>` vide — « détail non conservé »
               (`chatRender.sdd`, Scenario `pas_repris_sans_detail`). -->
          <span v-if="!entry.hasDetail" class="chat-activity__no-detail">détail non conservé</span>
          <template v-else>
            <!-- Le source envoyé par le modèle, visible d'EMBLÉE (aucun second
                 dépliage), en lecture seule et colorisé comme le reste du chat,
                 SANS en-tête de langage (Scenario `détail d'une étape sans
                 second dépliage`). Le source n'est jamais interprété comme
                 HTML. -->
            <template v-if="entry.script !== ''">
              <div class="chat-activity__script">
                <ChatCodeBlock :code="entry.script" language="rhai" hide-language />
              </div>
              <p v-if="entry.scriptTruncated" class="chat-activity__script-truncated">
                … source tronqué
              </p>
            </template>
            <!-- Échec : le message d'erreur est visible sans autre clic
                 (Scenario `erreur visible`). -->
            <template v-if="entry.failed">
              <span class="chat-activity__body-label">Erreur</span>
              <pre class="chat-activity__body"
                >{{ bodyOf(entry).text }}{{ bodyOf(entry).truncated ? '… tronqué' : '' }}</pre
              >
            </template>
            <!-- Sinon, seul le RÉSULTAT se déplie (bouton « Résultat »,
                 `aria-expanded`) : le corps n'est dans le DOM qu'une fois
                 déplié (`chatRender.sdd`). -->
            <template v-else-if="entry.body !== ''">
              <button
                type="button"
                class="chat-activity__result-toggle"
                :aria-expanded="isBodyOpen(index)"
                @click="toggleBody(index)"
              >
                Résultat
              </button>
              <pre v-if="isBodyOpen(index)" class="chat-activity__body"
                >{{ bodyOf(entry).text }}{{ bodyOf(entry).truncated ? '… tronqué' : '' }}</pre
              >
            </template>
          </template>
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

.chat-activity__entry {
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

/* Raisonnement rangé dans le groupe (Scenario `étapes regroupées pour de
   bon`) : bloc discret, replié sous « Raisonnement ». */
.chat-activity__reasoning {
  font-size: 12px;
  color: var(--muted);
}

.chat-activity__reasoning-summary {
  color: var(--muted);
  font-size: 12px;
  cursor: pointer;
}

.chat-activity__reasoning-text {
  margin: 4px 0 0;
  color: var(--muted);
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.chat-activity__duration {
  margin-left: auto;
  color: var(--muted);
  font-size: 12px;
}

/* Pastille « inspection » (Scenario `inspection visible`) : couleur distincte
   par un jeton du thème — jamais de couleur en dur (Must `chatRender.sdd`). */
.chat-activity__inspection {
  color: var(--accent);
  font-size: 11px;
  border: 1px solid var(--accent);
  border-radius: 4px;
  padding: 0 4px;
  cursor: help;
}

.chat-activity__step-fail {
  color: var(--warn);
}

/* Bouton « Résultat » : seul le résultat se déplie (Scenario `détail d'une
   étape sans second dépliage`). */
.chat-activity__result-toggle {
  background: none;
  border: none;
  padding: 0;
  margin-top: 2px;
  color: var(--muted);
  font-size: 11px;
  font-family: inherit;
  cursor: pointer;
}

.chat-activity__result-toggle:hover {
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