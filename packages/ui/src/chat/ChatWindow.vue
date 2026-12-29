<script setup lang="ts">
import { inject, onMounted, ref, watch } from 'vue';
import type { ChatBackend, ChatConversation } from '../ports';
import ChatSession from './ChatSession.vue';
import type { AttachmentsRegistry } from './attachments';

interface Props {
  activeConversationId: string | null; // v-model — l'embarqueur le possède
  startingSession?: boolean;           // défaut false — état global, l'embarqueur le possède
  /** Registre des pièces jointes de l'hôte (ide.sdd, Scenario « envoyer la
   *  sélection à l'assistant ») : transmis à `ChatSession`. Absent : la
   *  session garde son registre propre (`attachments.sdd`). */
  attachments?: AttachmentsRegistry;
}
type Emits = { 'update:activeConversationId': [string | null] };

const props = withDefaults(defineProps<Props>(), {
  startingSession: false,
});
const emit = defineEmits<Emits>();

const chatBackend = inject<ChatBackend>('vanyline.chatBackend');
const conversations = ref<ChatConversation[]>([]);
/** Message d'échec de la dernière création (« + »), affiché sous la barre de
 *  session ; effacé à la création ou au changement de session suivant. */
const createError = ref<string | null>(null);
/** Une création est en cours : le bouton « + » est inactif. */
const creating = ref(false);

async function loadConversations() {
  try {
    conversations.value = await chatBackend!.listConversations();
  } catch {
    // Liste optionnelle pour le sélecteur — un échec ne bloque pas
    // la session déjà active.
  }
}

/** Crée une session et l'active. Un échec s'affiche sous la barre de session
 *  (texte de l'erreur, `role="alert"`) ; la session active reste (`chat.sdd`,
 *  Scenario `echec_de_creation_visible`). */
async function onCreateConversation() {
  if (creating.value) return;
  creating.value = true;
  createError.value = null;
  try {
    const id = await chatBackend!.createConversation();
    emit('update:activeConversationId', id);
  } catch (err) {
    createError.value = err instanceof Error ? err.message : String(err);
  } finally {
    creating.value = false;
  }
}

function conversationLabel(c: ChatConversation): string {
  return c.title ?? `Session du ${new Date(c.createdAt).toLocaleString('fr-FR')}`;
}

function onSelectConversation(event: Event) {
  const id = (event.target as HTMLSelectElement).value;
  if (id && id !== props.activeConversationId) {
    emit('update:activeConversationId', id);
  }
}

watch(() => props.activeConversationId, () => {
  // Changement de session : le message d'échec éventuel s'efface.
  createError.value = null;
  void loadConversations();
});

onMounted(() => {
  void loadConversations();
});
</script>

<template>
  <div class="chat-host">
    <div class="session-bar">
      <select
        class="session-select"
        aria-label="Session"
        :value="activeConversationId ?? ''"
        @change="onSelectConversation"
      >
        <option v-for="c in conversations" :key="c.id" :value="c.id">
          {{ conversationLabel(c) }}
        </option>
      </select>
      <button
        class="session-btn"
        :disabled="props.startingSession || creating"
        title="Nouvelle session"
        @click="void onCreateConversation()"
      >
        +
      </button>
      <button class="session-btn" title="Fermer la session" @click="emit('update:activeConversationId', null)">
        ×
      </button>
    </div>
    <div v-if="createError" class="create-error" role="alert">
      {{ createError }}
    </div>
    <ChatSession
      v-if="activeConversationId"
      :key="activeConversationId"
      :conversation-id="activeConversationId"
      :attachments="attachments"
      class="chat-session-slot"
    />
  </div>
</template>

<style scoped>
/* Colonne du chat (Handles « Mise en page » de chat.sdd) : la hauteur est
   imposée par le parent — jamais la hauteur du contenu. Couleurs exclusivement
   par les jetons de theme.css (Must) : aucune couleur en dur, aucune variable
   dockview. */
.chat-host {
  display: flex;
  flex-direction: column;
  flex: 1;
  min-height: 0;
  height: 100%;
}

.chat-session-slot {
  flex: 1;
  min-height: 0;
}

/* Barre de session de 34 px (Handles « Barre de session »). */
.session-bar {
  flex: none;
  display: flex;
  align-items: center;
  gap: 4px;
  height: 34px;
  padding: 0 6px;
  background: var(--surface);
  border-bottom: 1px solid var(--border);
}

.create-error {
  flex: none;
  padding: 4px 8px;
  font-size: 11.5px;
  color: var(--err);
  border-bottom: 1px solid var(--border);
}

/* Contrôles de 28 px de haut, aux jetons du shell. */
.session-select {
  flex: 1;
  min-width: 0;
  height: 28px;
  background: var(--surface-2);
  color: var(--text);
  border: 1px solid var(--border);
  border-radius: 4px;
  font-size: 11.5px;
  padding: 0 4px;
}

.session-select:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: 1px;
}

.session-btn {
  flex: none;
  width: 28px;
  height: 28px;
  background: var(--surface-2);
  color: var(--text);
  border: 1px solid var(--border);
  border-radius: 4px;
  font-size: 13px;
  line-height: 1;
  cursor: pointer;
}

.session-btn:hover {
  border-color: var(--accent);
}

.session-btn:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: 1px;
}

.session-btn:disabled {
  color: var(--muted);
  cursor: not-allowed;
}
</style>