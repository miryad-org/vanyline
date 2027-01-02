<script setup lang="ts">
import { onMounted, provide, ref, watch } from 'vue';
import type { ChatTransport, UIMessage, UIMessageChunk } from 'ai';
import type { lymaille } from '@vanyline/protocol';
import {
  ChatWindow,
  lymailleTransport,
  subSessionLoaderKey,
  type AttachmentsRegistry,
  type LymailleChatPort,
} from '@vanyline/ui';
import ChatTodo from './ChatTodo.vue';
import { codeHighlighter } from './codeHighlighter';
import { diagramRenderer } from './diagramRenderer';
import { createApiClient } from '../api/client';
import { createLymailleClient } from '../api/lymailleClient';
import {
  clearAgentPreference,
  contextChatBackend,
  contextId,
  findOrOpenSession,
  isNoProfileError,
  readAgentPreference,
  sendMessageWithResume,
  writeAgentPreference,
  type ContextData,
  type ContextKind,
} from '../api/contextChatBackend';
import { listAcpAgents, type AcpAgent } from '../api/acpAgentsClient';
import { handleHostEvent } from '../uiActions';

const props = withDefaults(
  defineProps<{
    kind: ContextKind;
    data?: ContextData;
    session?: string | null;
    /** Registre des pièces jointes de l'hôte (ide.sdd, Scenario « envoyer la
     *  sélection à l'assistant ») : transmis à `ChatWindow` (qui le passe à
     *  `ChatSession`, où la saisie montre les pièces en attente). Absent :
     *  `ChatSession` garde son registre propre. */
    attachments?: AttachmentsRegistry;
  }>(),
  {
    data: () => ({}),
    session: null,
  },
);
const emit = defineEmits<{ 'turn-finished': []; 'update:session': [id: string | null] }>();

type Phase = 'loading' | 'ready' | 'no-model-profile' | 'error';

const phase = ref<Phase>('loading');
const errorMessage = ref<string | null>(null);
const activeConversationId = ref<string | null>(null);
/** Session à laquelle le transport est lié. Le transport est lié à une session :
 *  tout changement d'identifiant le reconstruit et remonte `ChatWindow`. */
const transportSessionId = ref<string | null>(null);

const client = createLymailleClient(createApiClient());

/** Port de conversation exposé au transport lymaille (REST + flux d'événements).
 *  L'envoi sur une session fermée (`404`) est repris une fois —
 *  `sendMessageWithResume` (`contextChatBackend.sdd`). */
const port: LymailleChatPort = {
  sendMessage: (id, text, images) => sendMessageWithResume(client, id, text, images),
  cancel: (id) => client.cancel(id),
  openEvents: (id, signal) => client.openEvents(id, signal),
};

/** Backend du contexte courant — réadapté aux props à chaque ouverture. */
const backend = ref(contextChatBackend(props.kind, props.data));
/** Transport courant, lié à `transportSessionId`. */
const transport = ref<ChatTransport<UIMessage> | null>(null);

/** Liste des tâches de la session montrée (0.2.0, Must « Todo de la session ») :
 *  portée par les `todo_changed` du flux (`payload` = la liste complète), remise à
 *  vide à chaque changement de session. Le bandeau (`./ChatTodo.vue`) se cache
 *  quand elle est vide. */
const todoItems = ref<lymaille.TodoEntry[]>([]);

/** Les événements d'hôte du flux : la todo est capturée pour le bandeau, puis TOUT
 *  est passé à `handleHostEvent` (`Handles` — `../uiActions.sdd`, qui ignore
 *  `todo_changed` sans avertissement). */
function onSessionHostEvent(host: { kind: string; payload: unknown }): void {
  if (host.kind === 'todo_changed' && Array.isArray(host.payload)) {
    todoItems.value = host.payload as lymaille.TodoEntry[];
  }
  handleHostEvent(host);
}

/** Événements d'hôte du flux : passés tels quels à `handleHostEvent` de
 *  `../uiActions.sdd` — navigation immédiate et tableau jetable (`ContextChat.sdd`,
 *  `Handles`). Le module n'agit que sur le flux EN DIRECT : rien n'est rejoué depuis
 *  l'historique (`uiActions.sdd`, `Must`). */
function bindTransport(id: string): void {
  transportSessionId.value = id;
  // Changer de session change la liste (0.2.0) : la todo repart de vide.
  todoItems.value = [];
  transport.value = lymailleTransport(port, id, { onHostEvent: onSessionHostEvent });
}

/** Facades stables : `ChatWindow`/`ChatSession` injectent ces objets une fois ;
 *  ils délèguent au backend et au transport courants (reconstruits à chaque
 *  ouverture), sans jamais remonter la politique de contexte dans les composants. */
provide('vanyline.chatBackend', {
  listConversations: () => backend.value.listConversations(),
  loadMessages: (id: string) => backend.value.loadMessages(id),
  createConversation: () => backend.value.createConversation(),
});
/** Chargeur de sous-conversation de la carte de sous-agent (`ContextChat.sdd`,
 *  Scenario « la conversation d'un sous-agent s'ouvre » ; clé `subSessionLoaderKey`
 *  de `@vanyline/ui` — l'UI ne connaît aucune URL) : lit l'historique de la
 *  session du sous-agent AVEC ses scripts et le rend en messages — la conversion
 *  historique → messages de `contextChatBackend.loadMessages` (scripts demandés),
 *  puis la forme `UIMessage` de la reprise de `ChatSession` (parties si le
 *  message en porte, sinon le texte seul). N'agit QUE sur la session demandée :
 *  la conversation courante n'est pas changée. Une erreur se propage — la carte
 *  affiche sa notice, jamais l'erreur brute (`chatRender.sdd`). */
provide(subSessionLoaderKey, async (session: string): Promise<UIMessage[]> => {
  const records = await backend.value.loadMessages(session);
  return records.map((record) => ({
    id: record.id,
    role: record.role,
    parts:
      Array.isArray(record.parts) && record.parts.length > 0
        ? record.parts
        : [{ type: 'text' as const, text: record.content }],
  })) as UIMessage[];
});
/** Coloration des blocs de code du chat : mêmes langages et même thème que
 *  l'éditeur de l'IDE (`chatRender.sdd`, Exposes `ChatCodeBlock`). */
provide('vanyline.codeHighlighter', codeHighlighter);
/** Rendu des diagrammes mermaid du chat (`chatRender.sdd`, Exposes « Diagrammes ») :
 *  le rendu partagé de `MermaidWidget` — fourni là où le port de coloration l'est. */
provide('vanyline.diagramRenderer', diagramRenderer);
provide('vanyline.chatTransport', {
  sendMessages: (options: Parameters<ChatTransport<UIMessage>['sendMessages']>[0]) => {
    const current = transport.value;
    if (!current) return Promise.reject(new Error("La session de chat n'est pas prête."));
    return observeTurn(current.sendMessages(options));
  },
  reconnectToStream: (options: Parameters<ChatTransport<UIMessage>['reconnectToStream']>[0]) => {
    const current = transport.value;
    return current ? current.reconnectToStream(options) : Promise.resolve(null);
  },
});

/** Enveloppe le flux d'un tour : `turn-finished` est émis une fois à la fin du
 *  tour, qu'il réussisse (morceau `finish`) ou échoue (morceau `error`, flux
 *  rompu, promesse rejetée) — l'appelant recharge ses listes dans les deux cas
 *  (Scenario `fin_de_tour_notifie_l_appelant`). */
function observeTurn(
  stream: Promise<ReadableStream<UIMessageChunk>>,
): Promise<ReadableStream<UIMessageChunk>> {
  return stream.then(
    (inner) => {
      const reader = inner.getReader();
      let emitted = false;
      const notify = () => {
        if (emitted) return;
        emitted = true;
        emit('turn-finished');
      };
      return new ReadableStream<UIMessageChunk>({
        async pull(controller) {
          let result: ReadableStreamReadResult<UIMessageChunk>;
          try {
            result = await reader.read();
          } catch (err) {
            // Tour échoué : la fin de tour est quand même notifiée.
            notify();
            controller.error(err);
            return;
          }
          if (result.done) {
            controller.close();
            return;
          }
          const chunk = result.value;
          if (chunk.type === 'finish' || chunk.type === 'error') {
            notify();
          }
          controller.enqueue(chunk);
        },
        cancel(reason) {
          return reader.cancel(reason);
        },
      });
    },
    (err: unknown) => {
      // Le tour échoue avant même le flux : fin de tour notifiée, l'erreur se
      // propage au consommateur.
      emit('turn-finished');
      throw err;
    },
  );
}

/** Session déjà annoncée à l'appelant via `update:session` — évite les
 *  doubles émissions quand la prop change puis reclie la même session. */
let lastEmittedSession: string | null = null;

/** Liste « Agent » de l'écran (0.2.0, écran de sandbox seulement) : les
 *  déclarations lisibles de l'utilisateur. Liste illisible ou vide : pas de
 *  liste, le chat fonctionne comme avant. */
const agentOptions = ref<AcpAgent[]>([]);
/** Valeur de la liste « Agent » : `acp:<id de déclaration>` ou `''`
 *  (« Vanyline », défaut). La valeur suit la session montrée. */
const selectedAgent = ref('');

/** Identifiant du contexte de l'écran courant, ou `null` si les données sont
 *  invalides (`contextId` refuse) — la liste « Agent » n'existe alors pas. */
function currentContextId(): string | null {
  try {
    return contextId(props.kind, props.data);
  } catch {
    return null;
  }
}

/** Charge les déclarations de la liste « Agent » (écran de sandbox seulement,
 *  0.2.0). Fonction totale : aucune erreur ne se propage — une liste illisible
 *  vaut « pas de liste » et le chat fonctionne comme avant. Une préférence
 *  visant une déclaration disparue est retirée AVANT l'ouverture de session
 *  (`contextChatBackend.sdd`) : l'agent de vanyline s'ouvre alors. */
async function loadAgentOptions(): Promise<void> {
  agentOptions.value = [];
  selectedAgent.value = '';
  if (props.kind !== 'sandbox') return;
  const context = currentContextId();
  if (context === null) return;
  let agents: AcpAgent[];
  try {
    agents = await listAcpAgents();
  } catch {
    return; // Liste illisible : pas de liste, le chat fonctionne comme avant.
  }
  agentOptions.value = agents;
  const preferred = readAgentPreference(context);
  if (
    preferred !== undefined &&
    !agents.some((agent) => `acp:${agent.id}` === preferred)
  ) {
    // Préférence visant une déclaration disparue (liste vide comprise) :
    // retirée, l'agent de vanyline s'ouvre.
    clearAgentPreference(context);
    return;
  }
  selectedAgent.value = preferred ?? '';
}

/** L'utilisateur change la valeur de la liste « Agent » (0.2.0) : la
 *  préférence est écrite (ou retirée — « Vanyline »), puis une nouvelle
 *  session avec cet agent est ouverte et montrée. La préférence vaut pour les
 *  sessions suivantes de ce contexte (le backend la relit à la création). Un
 *  échec de création : la session montrée ne change pas, la valeur la suit et
 *  la préférence est annulée avec elle. */
async function onAgentChange(event: Event): Promise<void> {
  const value = (event.target as HTMLSelectElement).value;
  const previous = selectedAgent.value;
  const context = currentContextId();
  if (context === null) return;
  selectedAgent.value = value;
  if (value === '') clearAgentPreference(context);
  else writeAgentPreference(context, value);
  try {
    const id = await backend.value.createConversation();
    activeConversationId.value = id;
  } catch {
    selectedAgent.value = previous;
    if (previous === '') clearAgentPreference(context);
    else writeAgentPreference(context, previous);
  }
}

async function init(): Promise<void> {
  phase.value = 'loading';
  errorMessage.value = null;
  activeConversationId.value = null;
  transport.value = null;
  transportSessionId.value = null;
  backend.value = contextChatBackend(props.kind, props.data);
  // Liste « Agent » (écran de sandbox seulement, 0.2.0) : chargée avant
  // l'ouverture — une préférence visant une déclaration disparue doit être
  // retirée avant que le backend ne la lise. Fonction totale : pas d'erreur.
  await loadAgentOptions();
  try {
    // Session imposée par l'appelant (`v-model:session`) : montrée telle
    // quelle, jamais recréée. Absente ou nulle : la session du contexte est
    // trouvée ou ouverte.
    const sessionId = props.session ?? (await findOrOpenSession(props.kind, props.data));
    bindTransport(sessionId);
    activeConversationId.value = sessionId;
    phase.value = 'ready';
  } catch (err) {
    if (isNoProfileError(err)) {
      // Refus faute de profil par défaut : état explicite, jamais une erreur brute.
      phase.value = 'no-model-profile';
    } else {
      phase.value = 'error';
      errorMessage.value = err instanceof Error ? err.message : String(err);
    }
  }
}

onMounted(() => {
  void init();
});

// L'appelant change la session imposée (`v-model:session`) : le composant suit,
// sans jamais recréer. `null` : écho de la fermeture émise par le composant —
// le chat reste fermé ; sinon l'appelant veut la session du contexte.
watch(
  () => props.session,
  (id) => {
    if (id === null) {
      if (lastEmittedSession !== null) void init();
      return;
    }
    if (id === transportSessionId.value) return;
    phase.value = 'ready';
    bindTransport(id);
    activeConversationId.value = id;
  },
);

// La session montrée change (init, ou changement interne via `ChatWindow`) :
// le transport se reclie à la nouvelle session et `update:session` est émis.
// `null` (fermeture par « × ») : l'appelant est informé une seule fois et le
// chat reste fermé — il ne rouvre pas de session tout seul.
watch(activeConversationId, (id) => {
  if (id === null) {
    if (lastEmittedSession !== null) {
      lastEmittedSession = null;
      emit('update:session', null);
    }
    return;
  }
  if (id !== transportSessionId.value) bindTransport(id);
  if (id !== lastEmittedSession) {
    lastEmittedSession = id;
    emit('update:session', id);
  }
});

watch(
  () => [props.kind, JSON.stringify(props.data)],
  () => {
    void init();
  },
);
</script>

<template>
  <div class="context-chat">
    <div v-if="phase === 'loading'" class="context-chat__status" role="status">
      Chargement de l’assistant…
    </div>

    <div v-else-if="phase === 'no-model-profile'" class="context-chat__no-profile" role="alert">
      <p class="context-chat__no-profile-title">Aucun profil de modèle</p>
      <p>
        L’assistant a besoin d’un profil de modèle pour répondre. Crée d’abord un fournisseur
        et un profil de modèle dans la configuration, puis reviens ici.
      </p>
    </div>

    <div v-else-if="phase === 'error'" class="context-chat__status context-chat__status--error" role="alert">
      {{ errorMessage }}
    </div>

    <label
      v-if="phase === 'ready' && agentOptions.length > 0"
      class="context-chat__agent"
    >
      <span class="context-chat__agent-label">Agent</span>
      <select
        class="context-chat__agent-select"
        aria-label="Agent"
        :value="selectedAgent"
        @change="void onAgentChange($event)"
      >
        <option value="">Vanyline</option>
        <option v-for="agent in agentOptions" :key="agent.id" :value="`acp:${agent.id}`">
          {{ agent.name }}
        </option>
      </select>
    </label>

    <!-- Bandeau de la todo de la session (0.2.0, Must « Todo de la session ») :
         au-dessus du chat, masqué quand la liste est vide. -->
    <ChatTodo v-if="phase === 'ready'" :items="todoItems" />

    <ChatWindow
      v-if="phase === 'ready'"
      :key="transportSessionId ?? 'aucune-session'"
      v-model:activeConversationId="activeConversationId"
      :attachments="attachments"
      class="context-chat__chat"
    />
  </div>
</template>

<style scoped>
/* Occupe le reste de la colonne parente (sous la barre d'en-tête) : jamais height 100%. */
.context-chat {
  display: flex;
  flex-direction: column;
  flex: 1;
  width: 100%;
  min-width: 0;
  min-height: 0;
  overflow-x: hidden;
}

.context-chat__status,
.context-chat__no-profile,
.context-chat__error {
  padding: 12px 16px;
  font-size: 13px;
}

.context-chat__no-profile-title {
  font-weight: 600;
}

/* Liste « Agent » au-dessus du chat (écran de sandbox seulement, 0.2.0) :
   contrat layout.sdd — contrôles à var(--ctl-h), jetons de thème. */
.context-chat__agent {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 16px 0;
  min-width: 0;
}

.context-chat__agent-label {
  flex: none;
  font-size: 12px;
  color: var(--muted);
}

.context-chat__agent-select {
  flex: 1;
  min-width: 0;
  max-width: 320px;
  min-height: var(--ctl-h);
  padding: 0 8px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--surface-2);
  color: var(--text);
  font: inherit;
  font-size: 13px;
}

.context-chat__chat {
  flex: 1;
  min-height: 0;
}
</style>