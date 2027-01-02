<script setup lang="ts">
/** Liste de messages du chat (`chat.sdd`, Exposes `ChatMessageList`) : possède
 *  le défilement — la liste est le seul élément qui défile de la session
 *  (Handles « Mise en page ») — et rend les messages par `chatRender.sdd`
 *  (`groupParts`, `ChatMarkdown`, `ChatActivity`, `ChatNotice`,
 *  `ChatSubagentCard`). Le message de
 *  l'utilisateur est rendu en markdown par le MÊME composant que l'assistant
 *  (`ChatMarkdown`) : aucun HTML brut (plugin `html` de comark désactivé),
 *  liens filtrés ; les retours à la ligne simples sont conservés par le
 *  `pre-wrap` hérité de la bulle (Handles « Message de l'utilisateur »). La
 *  liste affiche l'invite d'une session vide et la ligne d'attente ; le suivi
 *  du bas (Handles « Suivi du bas ») ne repose que sur l'état de défilement de
 *  la liste elle-même. Couleurs exclusivement par les jetons de
 *  `frontend/src/theme.css` (Must `chat.sdd`). Rien n'est journalisé. */
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import type { UIMessage } from 'ai';
import ChatMarkdown from './ChatMarkdown.vue';
import ChatActivity from './ChatActivity.vue';
import ChatNotice from './ChatNotice.vue';
import ChatSubagentCard from './ChatSubagentCard.vue';
import { groupParts, reasoningSummary } from './chatParts';
import { parseMessage, type Attachment } from './attachments';

const props = defineProps<{
  /** Messages de la session (parties AI SDK), ordre chronologique. */
  messages: UIMessage[];
  /** État du tour — même contrat que `ChatComposer`. */
  status: 'ready' | 'submitted' | 'streaming' | 'error';
}>();

/** Distance au bas en deçà de laquelle le suivi du bas reste actif
 *  (`chat.sdd`, Handles « Suivi du bas »). */
const BOTTOM_THRESHOLD_PX = 48;

/** Élément qui défile : la racine de la liste. */
const root = ref<HTMLElement | null>(null);

/** Élément INTERNE qui enveloppe la liste de messages : c'est sa TAILLE que
 *  observe le `ResizeObserver` (le markdown se rend de façon asynchrone, le
 *  contenu peut grandir après la mise à jour du DOM). */
const content = ref<HTMLElement | null>(null);

/** « Le lecteur suit le bas » (`chat.sdd`, Handles « Suivi du bas ») : vrai au
 *  départ, mis à jour par l'événement `scroll` (distance au bas ≤ 48 px),
 *  forcé à vrai par `scrollToBottom()` (envoi d'un message, reprise, clic
 *  « Aller en bas »). */
const stick = ref(true);

/** Observateur de la taille du contenu — déconnecté au démontage. */
let resizeObserver: ResizeObserver | null = null;

/** Ramène la liste au bas et reprend le suivi. Exposés : `ChatSession` (et
 *  tout parent) peut appeler `scrollToBottom()` après un envoi. `stick` est
 *  forcé à vrai AVANT le rendu ; le défilement est posé APRÈS la mise à jour
 *  du DOM (`nextTick`) — jamais avant (Handles « Suivi du bas »). */
function scrollToBottom(): void {
  stick.value = true;
  const el = root.value;
  if (el === null) return;
  void nextTick(() => {
    el.scrollTop = el.scrollHeight;
  });
}

/** Distance, en pixels, du lecteur au bas de la liste. */
function distanceToBottom(): number {
  const el = root.value;
  if (el === null) return 0;
  return el.scrollHeight - el.scrollTop - el.clientHeight;
}

/** Écouteur `scroll` : l'état de suivi vient de la liste elle-même
 *  (`chat.sdd` — jamais `document.querySelector`). */
function onScroll(): void {
  stick.value = distanceToBottom() <= BOTTOM_THRESHOLD_PX;
}

/** Dernier message de la session, ou `undefined` si la session est vide. */
const lastMessage = computed(() =>
  props.messages.length === 0 ? undefined : props.messages[props.messages.length - 1],
);

/** Ligne d'attente (`chat.sdd`, Handles « Attente ») : de l'envoi à la
 *  première partie de l'assistant — `submitted`, ou `streaming` dont le
 *  dernier message est de l'utilisateur ou n'a aucune partie. */
const waiting = computed<boolean>(() => {
  if (props.messages.length === 0) return false;
  if (props.status === 'submitted') return true;
  if (props.status !== 'streaming') return false;
  const last = lastMessage.value;
  return (
    last === undefined ||
    last.role === 'user' ||
    !Array.isArray(last.parts) ||
    last.parts.length === 0
  );
});

/** Texte d'un message utilisateur : concatenation de ses parties `text`, rendu
 *  en markdown par `ChatMarkdown` (`chat.sdd`, Handles « Message de
 *  l'utilisateur »). Le HTML brut reste du texte : le plugin `html` de comark
 *  n'est pas activé (Must `chat.sdd` — le texte d'un message utilisateur n'est
 *  jamais interprété comme du HTML). Déensif comme `chatParts.ts` : toute forme
 *  malformée donne une chaîne vide, jamais une exception. */
function userText(msg: UIMessage): string {
  if (!Array.isArray(msg.parts)) return '';
  let text = '';
  for (const part of msg.parts) {
    if (part === null || typeof part !== 'object') continue;
    const record = part as { type?: unknown; text?: unknown };
    if (record.type === 'text' && typeof record.text === 'string') text += record.text;
  }
  return text;
}

/** Pièces jointes relues d'un message utilisateur (`attachments.sdd`, tâche
 *  `pièces jointes` de `chat.sdd`) : le message envoyé par la session porte
 *  ses pièces en blocs délimités — `parseMessage` les sépare du texte tapé.
 *  Un message sans bloc est relu à l'identique (Must `attachments.sdd`) ; une
 *  ligne imitant l'ouverture d'un bloc sans fin assortie reste du texte. */
function userParsed(msg: UIMessage): { typed: string; attachments: Attachment[] } {
  return parseMessage(userText(msg));
}

/** Vignette d'une image jointe à un message utilisateur (`images.sdd`) :
 *  partie `file` de type image dont l'URL est un `data:`. */
interface UserImage {
  /** URL `data:` de la vignette. */
  src: string;
  /** Nom du fichier d'origine, ou chaîne vide. */
  name: string;
}

/** Images jointes d'un message utilisateur, dans l'ordre des parties.
 *  Déensif : une partie malformée (sans URL, non-image, `file` sans
 *  `mediaType` image) est ignorée, jamais une exception. */
function userImages(msg: UIMessage): UserImage[] {
  if (!Array.isArray(msg.parts)) return [];
  const images: UserImage[] = [];
  for (const part of msg.parts) {
    if (part === null || typeof part !== 'object') continue;
    const record = part as {
      type?: unknown;
      mediaType?: unknown;
      url?: unknown;
      filename?: unknown;
    };
    if (record.type !== 'file') continue;
    if (typeof record.mediaType !== 'string' || !record.mediaType.startsWith('image/'))
      continue;
    if (typeof record.url !== 'string' || !record.url.startsWith('data:')) continue;
    images.push({
      src: record.url,
      name: typeof record.filename === 'string' ? record.filename : '',
    });
  }
  return images;
}

/** Blocs d'un message assistant (`groupParts`, `chatRender.sdd`) : une partie
 *  malformée donne un bloc vide, jamais une exception. */
function blocksOf(msg: UIMessage) {
  return groupParts(Array.isArray(msg.parts) ? msg.parts : []);
}

/** Un bloc texte est-il en cours de flux ? Streaming seulement pour le
 *  dernier message d'un tour `streaming`. */
function isStreaming(index: number): boolean {
  return props.status === 'streaming' && index === props.messages.length - 1;
}

// Tout nouveau contenu (message, delta de texte, partie) maintient la liste au
// bas tant que le lecteur y est (`chat.sdd`, Handles « Suivi du bas ») ; sinon
// le bouton « Aller en bas » prend le relais. Envoyer un message — un message
// utilisateur apparaît en fin de liste — ramène toujours au bas et reprend le
// suivi (Scenario `envoi_ramene_au_bas`). `flush: 'post'` : les décisions de
// position sont prises APRÈS la mise à jour du DOM, jamais avant.
watch(
  [() => props.messages, () => props.status],
  () => {
    const last = lastMessage.value;
    if (last !== undefined && last.role === 'user') {
      scrollToBottom();
      return;
    }
    if (!stick.value) return;
    scrollToBottom();
  },
  { deep: true, flush: 'post' },
);

// À l'ouverture d'une session reprise : la liste est au bas. Le suivi du bas
// observe ensuite la TAILLE du contenu (`ResizeObserver`) : le markdown de
// `@comark/vue` se rend de façon asynchrone, le contenu peut grandir APRÈS le
// défilement — sans observateur, aucun événement `scroll` ne rattrape le
// retard (Scenario `contenu_qui_grandit_apres_coup`). `ResizeObserver` est
// absent de jsdom : la garde rend le suivi inerte là où l'API n'existe pas.
onMounted(() => {
  scrollToBottom();
  if (typeof ResizeObserver !== 'undefined' && content.value !== null) {
    resizeObserver = new ResizeObserver(() => {
      if (!stick.value) return;
      const el = root.value;
      if (el !== null) el.scrollTop = el.scrollHeight;
    });
    resizeObserver.observe(content.value);
  }
});

onBeforeUnmount(() => {
  resizeObserver?.disconnect();
  resizeObserver = null;
});

defineExpose({ scrollToBottom });
</script>

<template>
  <div ref="root" class="chat-message-list" @scroll="onScroll">
    <!-- Élément INTERNE dont le `ResizeObserver` suit la taille : le contenu
         qui grandit après coup (markdown asynchrone) est rattrapé ici. -->
    <div ref="content" class="chat-message-list__content">
      <div v-if="messages.length === 0" class="chat-message-list__empty">
        Posez une question ou demandez une action.
      </div>

      <div
        v-for="(msg, index) in messages"
        :key="msg.id"
        class="chat-message-list__message"
      >
        <div v-if="msg.role === 'user'" class="chat-message-list__user">
          <div class="chat-message-list__bubble">
            <!-- Vignettes des images jointes (`images.sdd`) : dans la bulle
                 de l'utilisateur, avant le texte. -->
            <div v-if="userImages(msg).length > 0" class="chat-message-list__thumbs">
              <img
                v-for="(image, imageIndex) in userImages(msg)"
                :key="imageIndex"
                class="chat-message-list__thumb"
                :src="image.src"
                :alt="image.name"
              />
            </div>
            <!-- Texte tapé (`attachments.sdd`, tâche `pièces jointes`) : le
                 markdown porte le texte relu par `parseMessage`, pas les blocs
                 des pièces — les pièces se relisent en blocs repliés dessous.
                 Rendu markdown (`chat.sdd`, Handles « Message de
                 l'utilisateur ») : le MÊME composant que les messages de
                 l'assistant (`chatRender.sdd` — aucun HTML brut, plugin
                 `html` de comark désactivé, liens filtrés). Les retours à la
                 ligne simples sont conservés par le `pre-wrap` hérité de la
                 bulle. Un message sans pièce est relu à l'identique. -->
            <ChatMarkdown v-if="userParsed(msg).typed !== ''" :text="userParsed(msg).typed" />
            <!-- Pièces jointes (`attachments.sdd`) : blocs repliés, chacun
                 nommé par son genre, son libellé et son origine (quand elle
                 est connue), l'extrait dedans — distincts du texte tapé. -->
            <details
              v-for="(piece, pieceIndex) in userParsed(msg).attachments"
              :key="pieceIndex"
              class="chat-message-list__attachment"
            >
              <summary class="chat-message-list__attachment-summary">
                {{ piece.kind }} : {{ piece.label }}<span v-if="piece.source"> ({{ piece.source }})</span>
              </summary>
              <p class="chat-message-list__attachment-text">{{ piece.text }}</p>
            </details>
          </div>
        </div>
        <div v-else class="chat-message-list__assistant">
          <template v-for="(block, blockIdx) in blocksOf(msg)" :key="blockIdx">
            <ChatMarkdown
              v-if="block.kind === 'text'"
              :text="block.text"
              :streaming="isStreaming(index)"
            />
            <details
              v-else-if="block.kind === 'reasoning'"
              class="chat-message-list__reasoning"
            >
              <!-- Libellé avec la durée du raisonnement quand elle est connue
                   (`lymailleTransport.sdd`, Must « Durée du raisonnement »,
                   0.2.0) : « Raisonnement · 3,2 s », « Raisonnement » seul
                   sans durée. -->
              <summary class="chat-message-list__reasoning-summary">{{
                reasoningSummary(block.durationMs)
              }}</summary>
              <p class="chat-message-list__reasoning-text">{{ block.text }}</p>
            </details>
            <ChatActivity v-else-if="block.kind === 'activity'" :steps="block.steps" />
            <ChatNotice v-else-if="block.kind === 'notice'" :text="block.text" />
            <ChatNotice
              v-else-if="block.kind === 'unavailable'"
              kind="warn"
              :text="`Outils indisponibles (${block.server}) : ${block.reason}`"
            />
            <!-- Ligne de séparation d'un chargement de skill (Scenario
                 `chargement de skill`, `chat.sdd`) : le nom du skill centré,
                 le document demandé s'il y en a un, l'échec de chargement dit
                 sur la ligne. Jamais repliée dans un groupe d'activité : bloc
                 à part entière du message, entre ce qui précède et ce qui
                 suit. -->
            <div v-else-if="block.kind === 'skill'" class="chat-message-list__skill">
              <span class="chat-message-list__skill-rule" aria-hidden="true"></span>
              <span class="chat-message-list__skill-text">
                <span class="chat-message-list__skill-name">{{ block.name }}</span>
                <span v-if="block.document !== ''" class="chat-message-list__skill-document">({{ block.document }})</span>
                <span v-if="block.error !== ''" class="chat-message-list__skill-error">{{ block.error }}</span>
              </span>
              <span class="chat-message-list__skill-rule" aria-hidden="true"></span>
            </div>
            <!-- Carte d'un sous-agent (Scenario `carte de sous-agent`,
                 `chatRender.sdd`, tâche 0.2.0) : hors du bloc d'activité —
                 `groupParts` lui-même coupe le groupe autour d'elle. Le
                 chargeur de sous-conversation, s'il existe, est fourni par
                 l'hôte (`subSessionLoaderKey`) : l'UI ne connaît aucune URL. -->
            <ChatSubagentCard
              v-else-if="block.kind === 'subagent'"
              :run="block.run"
              :session="block.session"
              :agent="block.agent"
              :state="block.state"
              :duration-ms="block.durationMs"
            />
          </template>
        </div>
      </div>

      <div v-if="waiting" class="chat-message-list__waiting" role="status">
        L’assistant réfléchit…
      </div>
    </div>

    <button
      v-if="!stick"
      type="button"
      class="chat-message-list__to-bottom"
      aria-label="Aller en bas"
      @click="scrollToBottom"
    >
      <svg
        viewBox="0 0 16 16"
        width="14"
        height="14"
        aria-hidden="true"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
        stroke-linecap="round"
        stroke-linejoin="round"
      >
        <polyline points="4 6 8 10 12 6" />
      </svg>
    </button>
  </div>
</template>

<style scoped>
/* Racine = élément qui défile, seul de la session (`chat.sdd`, Handles
   « Mise en page ») : la hauteur vient du parent, jamais du contenu.
   Couleurs exclusivement par les jetons de theme.css. */
.chat-message-list {
  position: relative;
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  padding: 12px;
  color: var(--text);
}

/* Élément INTERNE qui enveloppe la liste de messages : c'est sa TAILLE que le
   `ResizeObserver` suit (le markdown rendu en différé la fait grandir après
   le défilement — Handles « Suivi du bas »). Il s'étire pour que l'invite
   d'une session vide (`margin: auto`) reste centrée ; sans lui, le défilement
   rattraperait le contenu qui grandit après coup. */
.chat-message-list__content {
  display: flex;
  flex-direction: column;
  gap: 12px;
  flex: 1 0 auto;
  min-width: 0;
}

/* Session vide (`chat.sdd`, Handles « Session vide ») : invite discrète,
   centrée, jamais une zone vide. */
.chat-message-list__empty {
  margin: auto;
  color: var(--muted);
  font-size: 13px;
  text-align: center;
}

.chat-message-list__message {
  display: flex;
  flex-direction: column;
  min-width: 0;
}

/* Message utilisateur : bulle à droite, rendu en markdown par `ChatMarkdown`
   (`chat.sdd`, Handles « Message de l'utilisateur »). Le `white-space:
   pre-wrap` de la bulle est hérité par le contenu markdown : c'est lui qui
   conserve chaque retour à la ligne simple. */
.chat-message-list__user {
  display: flex;
  justify-content: flex-end;
}

.chat-message-list__bubble {
  max-width: 85%;
  background: var(--accent-bg);
  color: var(--accent-text);
  border-radius: 10px;
  padding: 6px 10px;
  font-size: 13px;
  line-height: 1.5;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

/* La racine de `ChatMarkdown` impose `color: var(--text)` (feuille « prose »
   de `chatRender.sdd`) : dans la bulle, on reprend le texte d'accent — la bulle
   garde `--accent-text` (Handles « Message de l'utilisateur »). */
.chat-message-list__bubble :deep(.chat-markdown) {
  color: var(--accent-text);
}

/* Vignettes des images jointes (`images.sdd`) : rangée dans la bulle
   utilisateur, au-dessus du texte. Couleurs par les jetons uniquement. */
.chat-message-list__thumbs {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-bottom: 4px;
}

.chat-message-list__thumb {
  max-width: 160px;
  max-height: 160px;
  border: 1px solid var(--border);
  border-radius: 6px;
  object-fit: cover;
}

/* Pièces jointes relues (`attachments.sdd`, tâche `pièces jointes`) : blocs
   repliés sous le texte tapé, distincts de lui. Le `pre-wrap` de la bulle est
   annulé sur le bloc — saisis et extrait gardent leur mise en forme propre.
   Couleurs par les jetons uniquement (le texte hérite de `--accent-text`, la
   bulle utilisateur). */
.chat-message-list__attachment {
  margin-top: 4px;
  font-size: 12px;
  white-space: normal;
}

.chat-message-list__attachment-summary {
  cursor: pointer;
}

.chat-message-list__attachment-text {
  margin: 4px 0 0;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

/* Message assistant : sans bulle, pleine largeur de la colonne. Colonne flex à
   `gap: 8px` : les blocs du message (activité, texte, raisonnement, notice)
   sont séparés de 8 px — l'activité n'est jamais collée au texte qui la suit
   (`chatRender.sdd`, Exposes « Espacement », Scenario `blocs_espaces`). */
.chat-message-list__assistant {
  display: flex;
  flex-direction: column;
  gap: 8px;
  width: 100%;
  min-width: 0;
}

/* Raisonnement : bloc discret, replié. */
.chat-message-list__reasoning {
  font-size: 12px;
  color: var(--muted);
}

.chat-message-list__reasoning-summary {
  color: var(--muted);
  cursor: pointer;
}

.chat-message-list__reasoning-text {
  margin: 4px 0 0;
  color: var(--muted);
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

/* Ligne de séparation d'un chargement de skill (Scenario `chargement de
   skill`, `chat.sdd`) : le nom du skill centré entre deux filets, le document
   demandé s'il y en a un, l'échec de chargement dit sur la ligne (`--warn`).
   Bloc à part entière du message — jamais replié dans un groupe d'activité. */
.chat-message-list__skill {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  font-size: 12px;
  color: var(--muted);
}

.chat-message-list__skill-rule {
  flex: 1;
  min-width: 0;
  border-top: 1px solid var(--border);
}

.chat-message-list__skill-text {
  text-align: center;
  overflow-wrap: anywhere;
  min-width: 0;
}

.chat-message-list__skill-document,
.chat-message-list__skill-error {
  margin-left: 4px;
}

.chat-message-list__skill-error {
  color: var(--warn);
}

/* Ligne d'attente (`chat.sdd`, Handles « Attente »). */
.chat-message-list__waiting {
  color: var(--muted);
  font-size: 12px;
}

/* Bouton « Aller en bas » : bas à droite de la zone, visible dès que le
   lecteur s'écarte du bas. */
.chat-message-list__to-bottom {
  position: absolute;
  right: 12px;
  bottom: 12px;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
  background: var(--surface-2);
  border: 1px solid var(--border);
  border-radius: 6px;
  color: var(--text);
  cursor: pointer;
}

.chat-message-list__to-bottom:focus-visible {
  outline: 2px solid var(--accent);
}
</style>