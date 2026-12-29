import { mount } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import Chat from './Chat.vue';
import { clearIdeActions, useIdeSession } from '../../composables/useIdeSession';
import { createAttachments } from '@vanyline/ui';

// Un test par Scenario de `panels/Chat.sdd` (celui du panneau) — taggé par
// son titre. Le contrat testé est celui des données reçues par `ContextChat` :
// stub qui les expose, `fetch` mocké, le vrai composable tourne.

vi.mock('../ContextChat.vue', async () => {
  const { defineComponent, h } = await import('vue');
  return {
    default: defineComponent({
      name: 'ContextChat',
      props: {
        kind: { type: String, required: true },
        data: { type: Object, default: () => ({}) },
        session: { type: String, default: null },
        // Registre des pièces jointes de l'IDE (ide.sdd, Scenario « envoyer la
        // sélection à l'assistant ») : fourni par IdeShell, transmis plus bas
        // dans la chaîne (ContextChat → ChatWindow → ChatSession).
        attachments: { type: Object, default: undefined },
      },
      emits: ['update:session', 'turn-finished'],
      render() {
        return h('div', { 'data-testid': 'context-chat' });
      },
    }),
  };
});

const { fetchSpy } = vi.hoisted(() => ({ fetchSpy: vi.fn() }));
vi.stubGlobal('fetch', fetchSpy);

interface Call {
  method: string;
  url: string;
}
const calls: Call[] = [];

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'content-type': 'application/json' },
  });
}

/** `owner` : valeur de `k8s_owner_name` (`null` = pas d'Owner). */
function mockMe(owner: string | null): void {
  fetchSpy.mockImplementation(async (input: unknown, init?: RequestInit) => {
    const url = String(input);
    const method = init?.method ?? 'GET';
    calls.push({ method, url });
    if (method === 'GET' && url === '/api/me') {
      return jsonResponse({ k8s_owner_name: owner });
    }
    if (method === 'POST' && url === '/api/v1/lymaille/conversations') {
      return jsonResponse({ id: 'sess-1', kind: 'work', agent_id: '', context: '' });
    }
    return jsonResponse({ error: `route non prévue : ${method} ${url}` }, 500);
  });
}

/** Laisse passer les promesses et les macrotâches (fetch mocké). */
async function settle(): Promise<void> {
  for (let i = 0; i < 10; i += 1) {
    await new Promise((resolve) => setTimeout(resolve, 0));
  }
}

describe('Chat.vue — panneau de l’IDE', () => {
  beforeEach(() => {
    calls.length = 0;
    fetchSpy.mockReset();
    clearIdeActions();
  });

  afterEach(() => {
    clearIdeActions();
  });

  // Scenario: le panneau ouvre le chat de la sandbox
  it('le_panneau_ouvre_le_chat_de_la_sandbox', async () => {
    mockMe('ana');

    const wrapper = mount(Chat, { global: { provide: { 'sandbox-name': 'web-dev' } } });
    await settle();

    const chat = wrapper.findComponent({ name: 'ContextChat' });
    expect(chat.exists()).toBe(true);
    expect(chat.props('kind')).toBe('sandbox');
    expect(chat.props('data')).toEqual({ owner: 'ana', sandbox: 'web-dev' });
    wrapper.unmount();
  });

  // Scenario: utilisateur sans Owner
  it('utilisateur_sans_owner', async () => {
    mockMe(null);

    const wrapper = mount(Chat, { global: { provide: { 'sandbox-name': 'web-dev' } } });
    await settle();

    // Un message l'explique…
    const alert = wrapper.find('[role="alert"]');
    expect(alert.exists()).toBe(true);
    expect(alert.text()).toMatch(/owner/i);
    // …et aucune conversation n'est demandée.
    expect(wrapper.find('[data-testid="context-chat"]').exists()).toBe(false);
    expect(
      calls.filter((c) => c.method === 'POST' && c.url === '/api/v1/lymaille/conversations'),
    ).toHaveLength(0);
    // La session active de l'IDE est inchangée.
    expect(useIdeSession().activeConversationId.value).toBeNull();
    wrapper.unmount();
  });

  // Scenario: fermer le chat de l'IDE
  it('fermer_le_chat_de_l_ide', async () => {
    mockMe('ana');

    const wrapper = mount(Chat, { global: { provide: { 'sandbox-name': 'web-dev' } } });
    await settle();

    const chat = wrapper.findComponent({ name: 'ContextChat' });
    expect(chat.exists()).toBe(true);

    // Une session ouverte…
    useIdeSession().activeConversationId.value = 'sess-1';
    await settle();
    expect(chat.props('session')).toBe('sess-1');

    // …fermée par le chat : `update:session` avec `null`.
    chat.vm.$emit('update:session', null);
    await settle();

    // Le panneau se ferme sur ce signal : la session active redevient nulle.
    expect(useIdeSession().activeConversationId.value).toBeNull();
    wrapper.unmount();
  });

  // Scenario « envoyer la sélection à l'assistant » (ide.sdd) : le registre
  // des pièces appartient à IdeShell — le panneau l'injecte (`ide-attachments`)
  // et le transmet à `ContextChat` (chaîne Chat → ContextChat → ChatWindow →
  // ChatSession, où la saisie le montre).
  it('transmet le registre « ide-attachments » fourni à ContextChat', async () => {
    mockMe('ana');
    const registry = createAttachments();

    const wrapper = mount(Chat, {
      global: { provide: { 'sandbox-name': 'web-dev', 'ide-attachments': registry } },
    });
    await settle();

    const chat = wrapper.findComponent({ name: 'ContextChat' });
    expect(chat.exists()).toBe(true);
    expect(chat.props('attachments')).toBe(registry);
    wrapper.unmount();
  });
});