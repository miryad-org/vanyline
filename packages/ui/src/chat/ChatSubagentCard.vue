<script lang="ts">
import type { InjectionKey } from 'vue';
import type { UIMessage } from 'ai';

/** Clé d'injection du chargeur de sous-conversation (`chatRender.sdd`,
 *  Scenario `carte de sous-agent`, tâche 0.2.0) : l'hôte fournit par
 *  `provide` une fonction `(session) => Promise<UIMessage[]>` — l'UI ne
 *  connaît aucune URL. Sans fournisseur, la carte n'offre pas le bouton
 *  « Voir la conversation ». */
export const subSessionLoaderKey: InjectionKey<(session: string) => Promise<UIMessage[]>> =
  Symbol('subSessionLoader');
</script>

<script setup lang="ts">
import { computed, inject, onBeforeUnmount, ref, watch } from 'vue';
import ChatMessageList from './ChatMessageList.vue';
import ChatNotice from './ChatNotice.vue';

/** Carte d'un sous-agent (`chatRender.sdd`, Exposes — Scenario
 *  `carte de sous-agent`, tâche 0.2.0) : une partie `data-subagent` du flux
 *  lymaille, rendue HORS du bloc d'activité. Elle montre le nom de l'agent,
 *  son état (« en cours », « terminé », « annulé », « échec »,
 *  « interrompu », « lancé en arrière-plan » — un état inconnu non vide passe
 *  tel quel, jamais inventé ; un état vide n'affiche aucun libellé) et, le run
 *  terminé, sa durée. Avec un chargeur de sous-conversation fourni par l'hôte
 *  (`subSessionLoaderKey` — l'UI ne connaît aucune URL), « Voir la
 *  conversation » l'ouvre en LECTURE seule : les messages sont rendus PAR
 *  `ChatMessageList` (`status: 'ready'`) — scripts, outils, raisonnement et
 *  notices compris, la demande distinguée de la réponse — dans un cadre de
 *  hauteur bornée qui défile. La conversation d'un run `running` ou
 *  `detached` est rechargée à chaque réouverture, celle d'un run fini une
 *  seule fois — seul un chargement fait run fini est gardé : ouverte pendant
 *  le run puis rouverte après sa fin, elle est relue ; un état vide est aussi
 *  relu à chaque réouverture ; après un échec de chargement, rouvrir réessaie — une notice
 *  au texte fixe s'affiche alors, jamais l'erreur brute, qui peut fuir une
 *  URL. Sans chargeur, pas de bouton.
 *  SOUS-AGENT EN DIRECT (Must `chatRender.sdd`, Scenario `suivre un
 *  sous-agent en cours`) : tant que la carte est sans état final (en cours —
 *  `running`, `detached` ou un état vide, qui ne permet pas de conclure que le
 *  run est fini) et sa conversation ouverte, le chargeur est rappelé toutes
 *  les 3 s, UNE lecture à la fois ; les messages affichés sont remplacés sans
 *  replier les parties ouvertes par l'utilisateur (la liste garde ses
 *  instances par identifiant de message). La relecture s'arrête quand la
 *  conversation est fermée, la carte démontée, ou après une DERNIÈRE lecture à
 *  l'arrivée de l'état final — si un état final arrive pendant une lecture en
 *  cours, la dernière lecture suit celle-ci (jamais de lecture concurrente).
 *  Un échec de lecture garde le dernier contenu (la notice s'affiche, jamais
 *  l'erreur brute) et l'essai suivant a lieu. Couleurs exclusivement par les
 *  jetons de `frontend/src/theme.css` (Must `chatRender.sdd`). Rien n'est
 *  journalisé : ni les messages de la sous-conversation, ni l'erreur. */
const props = defineProps<{
  /** Identifiant du run du sous-agent (tel que produit par `groupParts`). */
  run: string;
  /** Identifiant de la session du sous-agent : passe au chargeur fourni par
   *  l'hôte (`subSessionLoaderKey`). */
  session: string;
  /** Nom de l'agent sous-agent. */
  agent: string;
  /** État du run : `running`, puis `valid`, `failed`, `cancelled`,
   *  `interrupted` ou `detached` (le tour a fini sans que le run n'ait
   *  terminé). Un état inconnu non vide est affiché tel quel ; un état vide
   *  n'affiche aucun libellé et force le rechargement. */
  state: string;
  /** Durée du run en millisecondes ; `null` tant qu'il est en cours ou que la
   *  durée est inconnue — rien n'est affiché dans ce cas. */
  durationMs: number | null;
}>();

/** Libellés des états connus (Scenario `carte de sous-agent`) : un état
 *  inconnu non vide est rendu tel quel — la carte ne l'invente pas. Un état
 *  vide ne produit aucun libellé (Scenario `carte de sous-agent sans état connu`). */
const STATE_LABELS: Record<string, string> = {
  running: 'en cours',
  valid: 'terminé',
  cancelled: 'annulé',
  failed: 'échec',
  interrupted: 'interrompu',
  // Le tour a fini sans que le run n'ait terminé : la carte n'affirme pas
  // qu'il tourne encore (`lymailleTransport.sdd`, Scenario « un sous-agent
  // détaché quand le tour finit » ; libellé : `chatRender.sdd`).
  detached: 'lancé en arrière-plan',
};

const stateLabel = computed(() => STATE_LABELS[props.state] ?? props.state);

/** Durée d'un pas : « 120 ms » jusqu'à 1000 ms compris, « 12,0 s » au-delà —
 *  même format que le résumé de `summarizeActivity` (`chatParts.ts`). */
function formatDuration(ms: number): string {
  if (ms >= 1000) return `${(ms / 1000).toFixed(1).replace('.', ',')} s`;
  return `${ms} ms`;
}

/** La durée n'est affichée QUE quand le run est terminé et qu'elle est
 *  connue (Scenario `carte de sous-agent` : « et, terminé, sa durée »). */
const duration = computed<string | null>(() => {
  if (props.state === 'running' || props.durationMs === null) return null;
  return formatDuration(props.durationMs);
});

/** Chargeur de sous-conversation fourni par l'hôte, ou `null` : sans lui, la
 *  carte n'offre pas de bouton (Scenario `carte de sous-agent`). */
const loader = inject(subSessionLoaderKey, null);

/** La conversation est-elle ouverte ? */
const open = ref(false);
const loaded = ref<UIMessage[] | null>(null);
const loadError = ref(false);
/** Le chargement en cache a-t-il été fait run fini ? SEUL un chargement fait
 *  run fini est gardé (Scenario `carte de sous-agent`, dernier `And`) : un
 *  chargement fait pendant le run n'est jamais mis en cache — ouverte pendant
 *  le run puis rouverte après sa fin, la conversation est relue. */
let loadedWhileFinished = false;

/** États où le run peut encore évoluer : sa conversation est RECHARGÉE à
 *  chaque réouverture (Scenario `carte de sous-agent`, dernier `And`). L'état
 *  vide suit la même règle, car il ne permet pas de conclure que le run est fini. */
const RELOADING_STATES: readonly string[] = ['running', 'detached'];

/** La carte est-elle SANS ÉTAT FINAL (en cours) ? Un run `running` ou
 *  `detached` peut encore évoluer ; un état vide ne permet pas de conclure que
 *  le run est fini (même règle que le rechargement à la réouverture). Tant
 *  qu'elle l'est et que sa conversation est ouverte, le chargeur est rappelé
 *  toutes les 3 s (Must `chatRender.sdd`, `Sous-agent en direct`). */
function isUnfinished(state: string): boolean {
  return state === '' || RELOADING_STATES.includes(state);
}

/** Intervalle entre deux lectures de la sous-conversation tant que la carte
 *  suit un run en cours (Must `chatRender.sdd`, `Sous-agent en direct`). */
const POLL_INTERVAL_MS = 3000;

/** Timer de suivi en direct, ou `null` : jamais deux intervalles. */
let pollTimer: ReturnType<typeof setInterval> | null = null;
/** Une lecture est-elle en cours ? UNE lecture à la fois : un rappel pendant
 *  une lecture en cours est sauté. */
let inFlight = false;
/** La carte est-elle démontée ? Une lecture aboutie après le démontage ne
 *  touche plus rien. */
let unmounted = false;
/** L'état final est arrivé pendant une lecture en cours : la dernière lecture
 *  suivra celle-ci (une lecture à la fois). */
let finalReadDue = false;

function stopPolling(): void {
  if (pollTimer === null) return;
  clearInterval(pollTimer);
  pollTimer = null;
}

function startPolling(): void {
  if (loader === null || pollTimer !== null) return;
  pollTimer = setInterval(() => {
    void read();
  }, POLL_INTERVAL_MS);
}

/** Lit la sous-conversation et remplace les messages affichés. UNE lecture à
 *  la fois ; en cas d'échec, le DERNIER CONTENU est gardé (rien n'est effacé,
 *  rien n'est journalisé — l'erreur brute peut fuir une URL) et l'essai
 *  suivant a lieu. */
async function read(): Promise<void> {
  if (loader === null || inFlight || unmounted) return;
  inFlight = true;
  try {
    const messages = await loader(props.session);
    if (unmounted) return;
    loaded.value = messages;
    loadError.value = false;
    loadedWhileFinished = !isUnfinished(props.state);
  } catch {
    if (unmounted) return;
    // Échec : le dernier contenu est gardé, la notice s'affiche (jamais
    // l'erreur brute), et le rappel suivant retentera sa lecture.
    loadError.value = true;
    loadedWhileFinished = false;
  } finally {
    inFlight = false;
    // L'état final est arrivé pendant cette lecture : la dernière lecture suit
    // ici — une lecture à la fois (Must `Sous-agent en direct`).
    if (finalReadDue) {
      finalReadDue = false;
      if (open.value) void read();
    }
  }
}

async function toggle(): Promise<void> {
  open.value = !open.value;
  if (!open.value) {
    // La relecture s'arrête quand la conversation est fermée (Must
    // `chatRender.sdd`, `Sous-agent en direct`).
    stopPolling();
    finalReadDue = false;
    return;
  }
  if (loader === null) return;
  // Un run FINI est chargé une seule fois — mais SEUL un chargement fait run
  // fini est gardé : ouverte pendant le run puis rouverte après sa fin, la
  // conversation est relue. Après un échec de chargement, rouvrir réessaie
  // TOUJOURS : le cache ne bloque jamais après un échec (Scenario
  // `carte de sous-agent`). Un état vide ne dit pas que le run est fini : il
  // est rechargé à chaque réouverture (Scenario `carte de sous-agent sans état
  // connu`).
  const finished = !isUnfinished(props.state);
  if (finished && loaded.value !== null && !loadError.value && loadedWhileFinished) return;
  await read();
  // Tant que la carte est sans état final et la conversation ouverte : le
  // chargeur est rappelé toutes les 3 s (Must `Sous-agent en direct`).
  if (open.value && isUnfinished(props.state)) startPolling();
}

// Arrivée d'un état final pendant que la conversation est ouverte : la
// relecture s'arrête APRÈS UNE dernière lecture (qui suit une lecture déjà en
// cours — une lecture à la fois). Un état qui redevient non final (ouverture
// puis retour en arrière d'un état inconnu) reprend le suivi.
watch(
  () => props.state,
  (state, previous) => {
    if (loader === null || !open.value) return;
    const wasUnfinished = isUnfinished(previous);
    const nowUnfinished = isUnfinished(state);
    if (wasUnfinished && !nowUnfinished) {
      stopPolling();
      if (inFlight) {
        finalReadDue = true;
      } else {
        void read();
      }
    } else if (!wasUnfinished && nowUnfinished) {
      startPolling();
    }
  },
);

// La carte démontée arrête la relecture (Must `chatRender.sdd`, `Sous-agent
// en direct`) : le timer est nettoyé et une lecture aboutie après le démontage
// ne touche plus rien.
onBeforeUnmount(() => {
  unmounted = true;
  stopPolling();
});
</script>

<template>
  <div class="chat-subagent-card">
    <div class="chat-subagent-card__head">
      <span class="chat-subagent-card__agent">{{ agent }}</span>
      <span v-if="stateLabel !== ''" class="chat-subagent-card__state">{{ stateLabel }}</span>
      <span v-if="duration !== null" class="chat-subagent-card__duration">{{ duration }}</span>
    </div>
    <!-- Bouton OFFERT seulement quand l'hôte a fourni un chargeur
         (`subSessionLoaderKey`) : sans chargeur, pas de bouton. -->
    <button
      v-if="loader !== null"
      type="button"
      class="chat-subagent-card__toggle"
      :aria-expanded="open"
      @click="toggle"
    >
      Voir la conversation
    </button>
    <div v-if="open && loader !== null" class="chat-subagent-card__conversation">
      <!-- Chargement en échec : notice au texte fixe, jamais l'erreur brute. -->
      <ChatNotice v-if="loadError" kind="err" text="Impossible de charger la sous-conversation" />
      <!-- « Comme le chat » (Scenario `carte de sous-agent`) : les messages
           chargés sont rendus PAR `ChatMessageList` (`status: 'ready'`) —
           scripts, outils, raisonnement et notices compris, la demande
           distinguée de la réponse — dans un cadre de hauteur bornée qui
           défile. LECTURE seule : la liste ne porte aucun champ de saisie. -->
      <div v-if="loaded !== null" class="chat-subagent-card__conversation-frame">
        <ChatMessageList :messages="loaded" status="ready" />
      </div>
    </div>
  </div>
</template>

<style scoped>
.chat-subagent-card {
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 6px;
  padding: 6px 8px;
}

.chat-subagent-card__head {
  display: flex;
  align-items: baseline;
  gap: 6px;
  font-size: 12px;
}

.chat-subagent-card__agent {
  font-weight: 600;
  color: var(--text);
}

.chat-subagent-card__state {
  color: var(--muted);
}

.chat-subagent-card__duration {
  margin-left: auto;
  color: var(--muted);
  font-size: 12px;
}

.chat-subagent-card__toggle {
  background: none;
  border: none;
  padding: 0;
  margin-top: 4px;
  color: var(--muted);
  font-size: 11px;
  font-family: inherit;
  cursor: pointer;
}

.chat-subagent-card__toggle:hover {
  color: var(--text);
}

.chat-subagent-card__conversation {
  margin-top: 6px;
  padding-top: 6px;
  border-top: 1px solid var(--border);
}

/* Cadre de hauteur bornée qui défile (Scenario `carte de sous-agent`,
   « comme le chat ») : la liste est bornée dans la carte et défile en son
   sein — elle ne fait pas grandir la carte sans limite. Couleurs
   exclusivement par les jetons (Must `chatRender.sdd`). */
.chat-subagent-card__conversation-frame {
  display: flex;
  flex-direction: column;
  max-height: 320px;
  overflow-y: auto;
}
</style>