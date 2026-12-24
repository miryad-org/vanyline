<script setup lang="ts">
/** Session de chat (`chat.sdd`, Exposes `ChatSession`) : porte `useChat`
 *  (identifiant = conversation, transport injecté), reprend l'historique via
 *  le port `ChatBackend`, signale un changement de fichiers une fois par
 *  nouvelle partie `data-script` et compose `ChatMessageList` (liste, seul
 *  élément qui défile) et `ChatComposer` (saisie ancrée en bas). La colonne
 *  est une colonne flex à hauteur imposée par le parent : la hauteur ne vient
 *  jamais du contenu (Handles « Mise en page »). L'erreur d'un tour s'affiche
 *  dans une bande `role="alert"` avec « Réessayer » (`regenerate`) ; la bande
 *  s'efface au tour suivant (Handles « Erreur du tour »). Couleurs
 *  exclusivement par les jetons de `frontend/src/theme.css` (Must). Rien n'est
 *  journalisé. */
import { inject, nextTick, onMounted, onUnmounted, ref, watch } from 'vue';
import { useChat } from '@ai-sdk/vue';
import type { ChatTransport, UIMessage, ChatBackend } from '../ports';
import ChatMessageList from './ChatMessageList.vue';
import ChatComposer from './ChatComposer.vue';

const props = defineProps<{ conversationId: string }>();

const chatBackend = inject<ChatBackend>('vanyline.chatBackend');
const transport = inject<ChatTransport<UIMessage>>('vanyline.chatTransport');
const notifyFsChange = inject<() => void>('notify-fs-change', () => {});

const { messages, status, error, sendMessage, regenerate, stop } = useChat({
  id: props.conversationId,
  transport,
});

/** Liste de messages — `scrollToBottom()` est exposé par `ChatMessageList`
 *  (appelé après la reprise de l'historique). */
const listRef = ref<InstanceType<typeof ChatMessageList> | null>(null);

/** Identifiants des parties `data-script` déjà signalées : un script peut
 *  avoir écrit dans la sandbox, l'explorateur de l'IDE se rafraîchit une fois
 *  par nouvelle partie (`chat.sdd`, Handles « Signaler un changement de
 *  fichiers »). */
const seenScriptIds = new Set<string>();
watch(
  messages,
  (msgs) => {
    for (const m of msgs) {
      for (const p of m.parts as Array<Record<string, unknown>>) {
        if (p.type !== 'data-script') continue;
        const id = p.id;
        if (typeof id !== 'string' || seenScriptIds.has(id)) continue;
        seenScriptIds.add(id);
        notifyFsChange();
      }
    }
  },
  { deep: true },
);

onUnmounted(() => {
  void stop();
});

onMounted(async () => {
  try {
    const records = await chatBackend!.loadMessages(props.conversationId);
    // Reprise d'une session (`chat.sdd`, Handles « Reprise ») : un
    // enregistrement qui porte des parties s'affiche par ces parties (même
    // rendu que le direct) ; sinon le texte de `content` seul.
    messages.value = records.map((r) => ({
      id: r.id,
      role: r.role,
      parts:
        Array.isArray(r.parts) && r.parts.length > 0
          ? r.parts
          : [{ type: 'text' as const, text: r.content }],
    })) as UIMessage[];
    // À l'ouverture d'une session reprise, la liste est au bas. `stick` reste
    // vrai : le `ResizeObserver` de la liste suit ensuite le markdown rendu en
    // différé jusqu'à stabilisation (`chat.sdd`, Handles « Suivi du bas »).
    await nextTick();
    listRef.value?.scrollToBottom();
  } catch {
    // Historique optionnel — une conversation neuve n'a simplement aucun message.
  }
});

/** Envoi de la saisie (`ChatComposer` émet un texte déjà `trim()`é). */
function onSubmit(text: string): void {
  void sendMessage({ text });
}

/** Arrêt du tour en cours (bouton « Arrêter » de `ChatComposer`). */
function onStop(): void {
  void stop();
}

/** « Réessayer » : relance le dernier tour en échec. */
function onRetry(): void {
  void regenerate();
}
</script>

<template>
  <div class="chat-session">
    <!-- Copie : `useChat` mute le même tableau à chaque fragment, une référence
         neuve fait redessiner la liste (`chat.sdd`, Handles « Flux »). -->
    <ChatMessageList
      ref="listRef"
      :messages="[...messages]"
      :status="status"
      class="chat-session__list"
    />

    <div v-if="error" class="chat-error" role="alert">
      <span class="chat-error__text">{{ error.message }}</span>
      <button type="button" class="chat-error__retry" @click="onRetry">
        Réessayer
      </button>
    </div>

    <ChatComposer :status="status" @submit="onSubmit" @stop="onStop" />
  </div>
</template>

<style scoped>
/* Colonne à hauteur imposée par le parent (Handles « Mise en page ») : la
   liste est seule à défiler, la saisie reste ancrée en bas. Couleurs
   exclusivement par les jetons de theme.css. */
.chat-session {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
}

.chat-session__list {
  flex: 1;
  min-height: 0;
}

/* Bande d'erreur du tour (Handles « Erreur du tour ») : message lisible,
   bouton « Réessayer », au-dessus de la saisie. */
.chat-error {
  flex: none;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 12px;
  font-size: 12px;
  color: var(--err);
  border-top: 1px solid var(--err);
  background: var(--surface);
}

.chat-error__text {
  flex: 1;
  min-width: 0;
  overflow-wrap: anywhere;
}

.chat-error__retry {
  flex: none;
  padding: 2px 10px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--surface-2);
  color: var(--text);
  font: inherit;
  cursor: pointer;
}

.chat-error__retry:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: 2px;
}
</style>