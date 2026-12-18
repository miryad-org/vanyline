import { describe, expect, it, vi } from 'vitest';
import { nextTick } from 'vue';
import { mount } from '@vue/test-utils';
import { useChat } from '@ai-sdk/vue';
import type { UIMessage, ChatBackend, ChatMessageRecord } from '../ports';
import ChatSession from './ChatSession.vue';

// La stack AI SDK est mockée au point `useChat` : on pilote `messages`
// directement depuis les tests (le flux transport/streaming complet est
// couvert par ChatWindow.spec.ts et lymailleTransport.spec.ts — ici le rendu
// des parties lymaille et le rafraîchissement des fichiers, cf. `chat.sdd`).
vi.mock('@ai-sdk/vue', async () => {
  const { ref } = await import('vue');
  return {
    useChat: vi.fn(() => ({
      messages: ref([]),
      status: ref('ready'),
      sendMessage: vi.fn(),
      error: ref(null),
      stop: vi.fn(),
    })),
  };
});

function mountSession(loadMessages?: ChatBackend['loadMessages']) {
  const notifyFsChange = vi.fn();
  const wrapper = mount(ChatSession, {
    props: { conversationId: 'conv-1' },
    global: {
      provide: {
        'vanyline.chatBackend': {
          listConversations: vi.fn(async () => []),
          loadMessages: loadMessages ?? vi.fn(async () => []),
          createConversation: vi.fn(async () => 'conv-1'),
        },
        'vanyline.chatTransport': {
          sendMessages: vi.fn(),
          reconnectToStream: vi.fn(async () => null),
        },
        'notify-fs-change': notifyFsChange,
      },
      // Les composants Nuxt UI sont auto-importés à la compilation : les stubs
      // ne s'y appliquent pas — les vrais composants tournent (cf. le test du
      // champ de saisie ci-dessous) et rendent le slot `#content` : c'est ce
      // rendu qui est testé ici.
    },
  });
  return { wrapper, notifyFsChange };
}

function latestMessages() {
  const call = vi.mocked(useChat).mock.results.at(-1);
  if (!call) throw new Error('useChat should have been called by ChatSession setup');
  return call.value.messages;
}

async function flush() {
  await nextTick();
  await nextTick();
}

describe('ChatSession — rendu des parties lymaille', () => {
  // Scenario: script_et_notice_visibles
  it('script_et_notice_visibles', async () => {
    const { wrapper } = mountSession();
    // Le montage charge l'historique (vide) et écrase `messages` pendant le
    // premier flush : l'affectation suivante est la seule source du rendu.
    await flush();
    latestMessages().value = [
      {
        id: 'msg-1',
        role: 'assistant',
        parts: [
          { type: 'text', text: "Voici ce que j'ai trouvé." },
          {
            type: 'data-script',
            id: 'script-1',
            data: {
              agent: 'G_vanyline_project',
              duration_ms: 1234,
              result: '',
              truncated: false,
              error: 'shell a rendu 127',
              calls: [
                { role: 'config', function: 'read_file', status: 'ok', duration_ms: 10 },
                { role: 'config', function: 'write_file', status: 'ok', duration_ms: 20 },
              ],
            },
          },
          { type: 'data-notice', id: 'notice-1', data: { text: 'Réponse tronquée.' } },
          {
            type: 'data-tool_call_summary',
            id: 'tcs-1',
            data: { tool: 'recherche', call_id: 'c1', has_result: true },
          },
        ],
      },
    ] as unknown as UIMessage[];
    await flush();

    // La ligne du script nomme ses fonctions, sa durée et signale l'échec.
    const script = wrapper.find('details.chat-script');
    expect(script.exists()).toBe(true);
    const summary = script.find('summary').text();
    expect(summary).toContain('read_file');
    expect(summary).toContain('write_file');
    expect(summary).toContain('1234 ms');
    expect(summary).toContain('⚠️ échec');
    // Au dépli : l'erreur (le contenu d'un <details> reste dans le DOM).
    expect(script.text()).toContain('shell a rendu 127');
    // La notice est lisible.
    expect(wrapper.find('.chat-notice').text()).toContain('Réponse tronquée.');
    // Le résumé d'appel d'outil est une ligne discrète.
    expect(wrapper.find('.tool-call-summary').text()).toContain('recherche');
    wrapper.unmount();
  });

  // Scenario: un_script_rafraichit_les_fichiers
  it('un_script_rafraichit_les_fichiers', async () => {
    const { wrapper, notifyFsChange } = mountSession();
    // Le montage charge l'historique (vide) et écrase `messages` pendant le
    // premier flush : les affectations suivantes sont les seules sources du
    // rendu et du watch testés.
    await flush();
    const scriptPart = (id: string) => ({
      type: 'data-script',
      id,
      data: { agent: '', duration_ms: 5, result: 'ok', truncated: false, error: null, calls: [] },
    });

    latestMessages().value = [
      { id: 'msg-1', role: 'assistant', parts: [{ type: 'text', text: 'a' }, scriptPart('s-1')] },
    ] as unknown as UIMessage[];
    await flush();
    expect(notifyFsChange).toHaveBeenCalledTimes(1);

    // Le message change encore (le texte suit) : pas un second rappel.
    latestMessages().value = [
      { id: 'msg-1', role: 'assistant', parts: [{ type: 'text', text: 'ab' }, scriptPart('s-1')] },
    ] as unknown as UIMessage[];
    await flush();
    expect(notifyFsChange).toHaveBeenCalledTimes(1);

    // Un second script (autre identifiant) : un second rappel.
    latestMessages().value = [
      {
        id: 'msg-1',
        role: 'assistant',
        parts: [{ type: 'text', text: 'ab' }, scriptPart('s-1'), scriptPart('s-2')],
      },
    ] as unknown as UIMessage[];
    await flush();
    expect(notifyFsChange).toHaveBeenCalledTimes(2);
    wrapper.unmount();
  });
});

describe('ChatSession — reprise d\'une session', () => {
  // Scenario: reprise_identique_au_direct
  it('reprise_identique_au_direct', async () => {
    const loadMessages = vi.fn(async (): Promise<ChatMessageRecord[]> => [
      {
        id: 'msg-1',
        role: 'assistant',
        content: '',
        parts: [
          {
            type: 'data-script',
            id: 'script-1',
            data: {
              agent: 'G_vanyline_project',
              duration_ms: 1234,
              result: '',
              truncated: false,
              error: 'shell a rendu 127',
              calls: [
                { role: 'config', function: 'read_file', status: 'ok', duration_ms: 10 },
                { role: 'config', function: 'write_file', status: 'ok', duration_ms: 20 },
              ],
            },
          },
          { type: 'text', text: "Voici ce que j'ai trouvé." },
        ] as unknown as UIMessage['parts'],
      },
    ]);
    const { wrapper } = mountSession(loadMessages);
    await flush();
    // Le composant `Markdown` (@comark/vue) a un setup async sous Suspense : le
    // texte de la partie `text` ne rend qu'après des macrotâches.
    for (let i = 0; i < 5; i += 1) {
      await new Promise((r) => setTimeout(r, 20));
      await nextTick();
    }

    // La ligne du script reprend le rendu du direct : fonctions, durée, échec.
    const script = wrapper.find('details.chat-script');
    expect(script.exists()).toBe(true);
    const summary = script.find('summary').text();
    expect(summary).toContain('read_file');
    expect(summary).toContain('write_file');
    expect(summary).toContain('1234 ms');
    expect(summary).toContain('⚠️ échec');
    // Le texte de la partie reprend le rendu du direct.
    expect(wrapper.text()).toContain("Voici ce que j'ai trouvé.");
    wrapper.unmount();
  });
});

// Scenario `champ_de_saisie_compact` (chat.sdd) : champ d'une ligne au repos, paddings
// réduits par l'emplacement `ui`, bouton d'envoi petit (xs/sm). Les composants Nuxt UI sont
// auto-importés : on inspecte les vrais composants (pas de stub, qui ne s'applique pas ici).
describe('ChatSession — champ de saisie compact (champ_de_saisie_compact)', () => {
  function mountSessionReal() {
    return mount(ChatSession, {
      props: { conversationId: 'conv-1' },
      global: {
        provide: {
          'vanyline.chatBackend': {
            listConversations: vi.fn(async () => []),
            loadMessages: vi.fn(async () => []),
            createConversation: vi.fn(async () => 'conv-1'),
          },
          'vanyline.chatTransport': {
            sendMessages: vi.fn(),
            reconnectToStream: vi.fn(async () => null),
          },
          'notify-fs-change': vi.fn(),
        },
        stubs: { UChatMessages: true, UChatReasoning: true, Markdown: true },
      },
    });
  }

  it('UChatPrompt : une ligne au repos, paddings réduits via `ui`, croissance plafonnée à 6 lignes', () => {
    const wrapper = mountSessionReal();
    const prompt = wrapper.findComponent({ name: 'ChatPrompt' });
    expect(prompt.exists()).toBe(true);
    expect(prompt.props('rows')).toBe(1);
    expect(prompt.props('maxrows')).toBe(6);
    const ui = prompt.props('ui') as Record<string, string> | undefined;
    expect(ui).toBeDefined();
    expect(ui?.root).toMatch(/(?:^|\s)py-1(?:\s|$)/);
    expect(ui?.root).not.toMatch(/(?:^|\s)py-2(?:\s|$)/);
    expect(ui?.base).toMatch(/(?:^|\s)py-1(?:\s|$)/);
    wrapper.unmount();
  });

  it('UChatPromptSubmit : bouton petit (xs ou sm), jamais lg', () => {
    const wrapper = mountSessionReal();
    const submit = wrapper.findComponent({ name: 'ChatPromptSubmit' });
    expect(submit.exists()).toBe(true);
    expect(['xs', 'sm']).toContain(submit.props('size'));
    wrapper.unmount();
  });
});
