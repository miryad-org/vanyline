<script setup lang="ts">
/** Zone de saisie du chat (`chat.sdd`, Exposes `ChatComposer`, Handles « Saisie ») :
 *  `<form>` avec `<textarea>` qui grandit de 1 à 6 lignes puis défile, `Entrée`
 *  envoie, `Maj+Entrée` insère un retour à la ligne, `Entrée` pendant une
 *  composition IME n'envoie pas. Un texte vide ou blanc n'envoie rien ; après
 *  l'envoi la saisie est vidée, la hauteur remise et le focus gardé. Pendant un
 *  tour (`submitted`/`streaming`) la saisie reste utilisable mais n'envoie pas
 *  et le bouton d'envoi devient « Arrêter » (émet `stop`). Couleurs
 *  exclusivement par les jetons de `frontend/src/theme.css` (Must `chat.sdd`).
 *  Rien n'est journalisé. */
import { computed, ref } from 'vue';

/** Interligne de repli quand `getComputedStyle` ne renvoie pas de valeur
 *  numérique (tests jsdom) ; la borne de croissance vaut 6 × cet interligne. */
const LINE_HEIGHT_FALLBACK_PX = 20;
const MAX_LINES = 6;

const props = defineProps<{
  /** État du tour côté session : seuls `submitted`/`streaming` bloquent l'envoi. */
  status: 'ready' | 'submitted' | 'streaming' | 'error';
  /** Désactive la saisie et les boutons. */
  disabled?: boolean;
}>();

const emit = defineEmits<{
  /** Envoi du texte, déjà `trim()`é et non blanc. */
  submit: [text: string];
  /** Demande d'arrêt du tour en cours. */
  stop: [];
}>();

const text = ref('');
const input = ref<HTMLTextAreaElement | null>(null);

const turnInProgress = computed(
  () => props.status === 'submitted' || props.status === 'streaming',
);

function adjustHeight(): void {
  const element = input.value;
  if (element === null) return;
  element.style.height = 'auto';
  const lineHeight =
    Number.parseFloat(window.getComputedStyle(element).lineHeight) ||
    LINE_HEIGHT_FALLBACK_PX;
  const maxHeight = lineHeight * MAX_LINES;
  element.style.height = `${Math.min(element.scrollHeight, maxHeight)}px`;
}

function onInput(event: Event): void {
  text.value = (event.target as HTMLTextAreaElement).value;
  adjustHeight();
}

function onKeydown(event: KeyboardEvent): void {
  // Maj+Entrée laisse le saut de ligne ; une composition IME en cours garde
  // son Entrée (confirmation de composition, pas un envoi).
  if (event.key !== 'Enter' || event.shiftKey || event.isComposing) return;
  event.preventDefault();
  send();
}

function send(): void {
  const trimmed = text.value.trim();
  if (trimmed === '' || turnInProgress.value) return;
  emit('submit', trimmed);
  text.value = '';
  if (input.value !== null) {
    input.value.style.height = '';
    input.value.focus();
  }
}
</script>

<template>
  <form class="chat-composer" @submit.prevent="send">
    <textarea
      ref="input"
      class="chat-composer__input"
      rows="1"
      aria-label="Message"
      placeholder="Écrire un message…"
      :value="text"
      :disabled="props.disabled"
      @input="onInput"
      @keydown="onKeydown"
    />
    <button
      v-if="turnInProgress"
      type="button"
      class="chat-composer__button"
      aria-label="Arrêter"
      :disabled="props.disabled"
      @click="emit('stop')"
    >
      <svg
        viewBox="0 0 16 16"
        width="14"
        height="14"
        aria-hidden="true"
        fill="currentColor"
      >
        <rect x="4" y="4" width="8" height="8" rx="1" />
      </svg>
    </button>
    <button
      v-else
      type="button"
      class="chat-composer__button"
      aria-label="Envoyer"
      :disabled="props.disabled || text.trim() === ''"
      @click="send"
    >
      <svg
        viewBox="0 0 16 16"
        width="14"
        height="14"
        aria-hidden="true"
        fill="none"
        stroke="currentColor"
        stroke-width="1.5"
        stroke-linecap="round"
        stroke-linejoin="round"
      >
        <path d="M8 13 V3" />
        <path d="M4 7 l4 -4 4 4" />
      </svg>
    </button>
  </form>
</template>

<style scoped>
/* Coquille (Handles « Saisie » de chat.sdd) : bord --border, rayon 8 px, fond
   --surface-2, focus-within → bordure --accent. Hauteur au repos ≤ 44 px :
   1 ligne de 20 px + 2 × 10 px de padding + 2 × 1 px de bordure = 42 px. */
.chat-composer {
  display: flex;
  align-items: flex-end;
  gap: 8px;
  margin: 8px;
  padding: 0 8px 0 0;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--surface-2);
}

.chat-composer:focus-within {
  border-color: var(--accent);
}

.chat-composer__input {
  flex: 1;
  min-width: 0;
  box-sizing: border-box;
  padding: 10px 12px;
  border: none;
  background: transparent;
  color: var(--text);
  font: inherit;
  line-height: 20px;
  resize: none;
  overflow-y: auto;
}

.chat-composer__input:focus {
  outline: 2px solid var(--accent);
  outline-offset: -2px;
}

.chat-composer__input:disabled {
  color: var(--muted);
}

/* Bouton carré de var(--ctl-h) au plus (convention du dépôt : repli 32 px). */
.chat-composer__button {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: center;
  width: var(--ctl-h, 32px);
  height: var(--ctl-h, 32px);
  margin-bottom: 5px;
  padding: 0;
  border: none;
  border-radius: 6px;
  background: var(--accent-bg);
  color: var(--accent-text);
  cursor: pointer;
}

.chat-composer__button:disabled {
  opacity: 0.5;
  cursor: default;
}

.chat-composer__button:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: 2px;
}
</style>