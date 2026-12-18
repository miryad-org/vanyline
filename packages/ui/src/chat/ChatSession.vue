<script setup lang="ts">
import { computed, inject, nextTick, onMounted, onUnmounted, ref, watch } from 'vue';
import { useChat } from '@ai-sdk/vue';
import type { ChatTransport, UIMessage, ChatBackend } from '../ports';
import { Markdown } from '@comark/vue';

const props = defineProps<{ conversationId: string }>();

const chatBackend = inject<ChatBackend>('vanyline.chatBackend');
const transport = inject<ChatTransport<UIMessage>>('vanyline.chatTransport');
const notifyFsChange = inject<() => void>('notify-fs-change', () => {});

const { messages, status, sendMessage, error, stop } = useChat({
  id: props.conversationId,
  transport,
});

const displayMessages = computed(() =>
  messages.value.map((m) => ({
    ...m,
    parts: (m.parts as unknown[]).map((p) => ({ ...(p as Record<string, unknown>) })) as unknown as UIMessage['parts'],
  })),
);

const chatMessagesRef = ref<HTMLElement | null>(null);

watch(
  displayMessages,
  async () => {
    if (status.value !== 'streaming') return;
    await nextTick();
    const raw = chatMessagesRef.value as unknown as { $el?: HTMLElement } | HTMLElement | null;
    const el = (raw as { $el?: HTMLElement })?.$el ?? (raw as HTMLElement | null);
    const target = el ?? (document.querySelector('.chat-messages') as HTMLElement | null);
    if (!target) return;
    const scrollParent = target.parentElement?.classList.contains('chat-messages')
      ? target.parentElement
      : target;
    const scrollEl = (scrollParent.scrollHeight ? scrollParent : target) as HTMLElement;
    scrollEl.scrollTop = scrollEl.scrollHeight;
  },
  { deep: true },
);

/** Identifiants des parties `data-script` déjà signalées : un script peut avoir
 *  écrit dans la sandbox, l'explorateur de l'IDE se rafraîchit une fois par
 *  nouvelle partie (`chat.sdd`). */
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

/** Forme d'une partie `data-script` (`lymailleTransport.sdd`) — lue de façon
 *  défensive : une partie malformée rend une ligne vide, jamais d'erreur. */
interface ScriptPart {
  agent: string;
  durationMs: number;
  result: string;
  error: string | null;
  calls: Array<{ function: string }>;
}

function asScriptPart(part: unknown): ScriptPart {
  const data = (part as { data?: unknown } | null | undefined)?.data;
  const d = (data !== null && typeof data === 'object' ? data : {}) as Record<string, unknown>;
  const rawCalls = Array.isArray(d.calls) ? (d.calls as unknown[]) : [];
  return {
    agent: typeof d.agent === 'string' ? d.agent : '',
    durationMs: typeof d.duration_ms === 'number' ? d.duration_ms : 0,
    result: typeof d.result === 'string' ? d.result : '',
    error: typeof d.error === 'string' ? d.error : null,
    calls: rawCalls
      .map((c) => (c !== null && typeof c === 'object' ? (c as Record<string, unknown>) : {}))
      .map((c) => ({ function: typeof c.function === 'string' ? c.function : '' })),
  };
}

/** La ligne repliée d'un script : fonctions appelées, durée, échec signalé. */
function scriptSummary(script: ScriptPart): string {
  const names = script.calls.map((c) => c.function).filter((name) => name !== '');
  const label = names.length > 0 ? names.join(', ') : script.agent !== '' ? script.agent : 'Script';
  const duration = `${script.durationMs} ms`;
  return script.error !== null ? `${label} · ${duration} · ⚠️ échec` : `${label} · ${duration}`;
}

/** Texte d'une partie `data-notice` (défensif). */
function noticeText(part: unknown): string {
  const data = (part as { data?: unknown } | null | undefined)?.data;
  const text = data !== null && typeof data === 'object' ? (data as Record<string, unknown>).text : undefined;
  return typeof text === 'string' ? text : '';
}

/** Nom d'un outil d'un `data-tool_call_summary` (défensif). */
function toolCallText(part: unknown): string {
  const data = (part as { data?: unknown } | null | undefined)?.data;
  const tool = data !== null && typeof data === 'object' ? (data as Record<string, unknown>).tool : undefined;
  return typeof tool === 'string' ? tool : '';
}

onUnmounted(() => {
  void stop();
});

onMounted(async () => {
  try {
    const records = await chatBackend!.loadMessages(props.conversationId);
    // Reprise d'une session (`chat.sdd`) : un enregistrement qui porte des
    // parties s'affiche par ces parties (même rendu que le direct) ; sinon le
    // texte de `content` seul.
    messages.value = records.map((r) => ({
      id: r.id,
      role: r.role,
      parts:
        Array.isArray(r.parts) && r.parts.length > 0
          ? r.parts
          : [{ type: 'text' as const, text: r.content }],
    })) as UIMessage[];
  } catch {
    // Historique optionnel — une conversation neuve n'a simplement aucun message.
  }
});

const input = ref('');

/**
 * Densité du champ de saisie (chat.sdd, champ_de_saisie_compact) : paddings réduits par
 * les emplacements `ui` de UChatPrompt (root = coquille, base = zone de texte).
 */
const promptUi = {
  root: 'px-1.5 py-1 gap-1',
  base: 'px-2 py-1 text-sm/5',
};

function onSubmit(e: Event) {
  e.preventDefault();
  const text = input.value.trim();
  if (!text || status.value === 'streaming' || status.value === 'submitted') return;
  input.value = '';
  void sendMessage({ text });
}
</script>

<template>
  <div class="chat-session">
    <Suspense>
      <UChatMessages
        ref="chatMessagesRef"
        :messages="displayMessages"
        :status="status"
        should-auto-scroll
        class="chat-messages"
      >
        <template #content="{ parts }">
          <template v-for="(part, idx) in parts" :key="idx">
            <UChatReasoning
              v-if="part.type === 'reasoning'"
              :text="part.text"
              :streaming="part.state === 'streaming'"
            />
            <Markdown v-else-if="part.type === 'text'" :value="part.text" streaming class="chat-markdown" />
            <details v-else-if="part.type === 'data-script'" class="chat-script">
              <summary>{{ scriptSummary(asScriptPart(part)) }}</summary>
              <pre v-if="asScriptPart(part).error !== null" class="chat-script__error">{{ asScriptPart(part).error }}</pre>
              <pre v-else-if="asScriptPart(part).result !== ''" class="chat-script__result">{{ asScriptPart(part).result }}</pre>
            </details>
            <div v-else-if="part.type === 'data-notice'" class="chat-notice">⚠️ {{ noticeText(part) }}</div>
            <div v-else-if="part.type === 'data-tool_call_summary'" class="tool-call-summary">{{ toolCallText(part) }}</div>
            <div v-else-if="part.type === 'data-tool_unavailable'" class="tool-unavailable">
              ⚠️ Outils indisponibles ({{ (part as { data: { server: string } }).data.server }}) :
              {{ (part as { data: { reason: string } }).data.reason }}
            </div>
          </template>
        </template>
      </UChatMessages>
    </Suspense>
    <div v-if="error" class="chat-error">⚠️ {{ error.message }}</div>
    <UChatPrompt
      v-model="input"
      class="chat-prompt"
      :rows="1"
      :maxrows="6"
      :ui="promptUi"
      @submit="onSubmit"
    >
      <UChatPromptSubmit :status="status" size="sm" />
    </UChatPrompt>
  </div>
</template>

<style scoped>
.chat-session {
  height: 100%;
  display: flex;
  flex-direction: column;
  min-height: 0;
}

.chat-messages {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
}

.chat-prompt {
  flex: none;
}

.chat-error {
  flex: none;
  padding: 6px 12px;
  font-size: 12px;
  color: #e85d5d;
}

.tool-unavailable {
  font-size: 12px;
  color: #d9a441;
  padding: 4px 0;
}

.chat-script {
  font-size: 12px;
  padding: 4px 0;
}

.chat-script summary {
  cursor: pointer;
  color: rgba(255, 255, 255, 0.6);
}

.chat-script__error,
.chat-script__result {
  margin: 4px 0 0;
  font-size: 11px;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.chat-script__error {
  color: #e85d5d;
}

.chat-notice {
  font-size: 12px;
  color: #d9a441;
  padding: 4px 0;
}

.tool-call-summary {
  font-size: 11px;
  color: rgba(255, 255, 255, 0.45);
  padding: 2px 0;
}
</style>