import { beforeEach, describe, expect, it, vi } from 'vitest';
import { nextTick } from 'vue';
import { mount } from '@vue/test-utils';
import ChatWindow from './ChatWindow.vue';
import ChatSession from './ChatSession.vue';
import { createAttachments } from './attachments';
import type { ChatBackend, ChatTransport, UIMessage } from '../ports';

function createBackend(overrides: Partial<ChatBackend> = {}): ChatBackend {
  return {
    listConversations: vi.fn(async () => [
      { id: 'conv-1', title: 'Test 1', createdAt: '2025-01-01T00:00:00Z' },
      { id: 'conv-2', title: null, createdAt: '2025-02-01T00:00:00Z' },
    ]),
    loadMessages: vi.fn(async () => []),
    createConversation: vi.fn(async () => 'conv-new'),
    ...overrides,
  } as unknown as ChatBackend;
}

function createTransport(): ChatTransport<UIMessage> {
  return {
    sendMessages: vi.fn(),
    reconnectToStream: vi.fn(async () => null),
  } as unknown as ChatTransport<UIMessage>;
}

const backend = createBackend();
const transport = createTransport();

function host(extraProps: Record<string, unknown> = {}) {
  return mount(ChatWindow, {
    props: { activeConversationId: null, ...extraProps },
    global: {
      provide: {
        'vanyline.chatBackend': backend,
        'vanyline.chatTransport': transport,
      },
    },
  });
}

async function tick() {
  await nextTick();
}

describe('ChatWindow', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('liste les conversations au montage', async () => {
    const wrapper = host();
    await tick();

    expect(backend.listConversations).toHaveBeenCalledTimes(1);
    const select = wrapper.find('.session-select');
    expect(select.find('option').exists()).toBe(true);
    expect(wrapper.text()).toContain('Test 1');
    // conv-2 a title=null → label formé date
    expect(wrapper.text()).toContain('Session du');
    wrapper.unmount();
  });

  it('charge l\'historique quand une conversation est active', async () => {
    const wrapper = host({ activeConversationId: 'conv-1' });
    await tick();

    expect(backend.loadMessages).toHaveBeenCalledWith('conv-1');
    wrapper.unmount();
  });

  it('le sélecteur change → émet update:activeConversationId', async () => {
    const wrapper = host({ activeConversationId: null });
    await tick();

    const select = wrapper.find('.session-select');
    select.setValue('conv-1');
    await tick();

    const emitted = wrapper.emitted('update:activeConversationId');
    expect(emitted ?? []).toHaveLength(1);
    expect((emitted![0] as string[])[0]).toBe('conv-1');
    wrapper.unmount();
  });

  it('bouton × → émet update:activeConversationId null', async () => {
    const wrapper = host({ activeConversationId: 'conv-1' });
    await tick();

    wrapper.find('[title="Fermer la session"]').trigger('click');
    await tick();

    const emitted = wrapper.emitted('update:activeConversationId');
    expect(emitted).toHaveLength(1);
    expect((emitted![0] as string[])[0]).toBeNull();
    wrapper.unmount();
  });

  it('bouton + → createConversation puis émet l\'id', async () => {
    vi.mocked(backend.createConversation).mockResolvedValue('new-42');
    const wrapper = host();
    await tick();

    wrapper.find('[title="Nouvelle session"]').trigger('click');
    await tick();

    expect(backend.createConversation).toHaveBeenCalledTimes(1);
    const emitted = wrapper.emitted('update:activeConversationId');
    expect(emitted).toHaveLength(1);
    expect((emitted![0] as string[])[0]).toBe('new-42');
    wrapper.unmount();
  });

  it('startingSession=true → bouton + disabled', async () => {
    const wrapper = host({ startingSession: true });
    await tick();

    const btn = wrapper.find('[title="Nouvelle session"]');
    expect(btn.attributes('disabled')).toBeDefined();
    wrapper.unmount();
  });

  // Scenario: echec_de_creation_visible (chat.sdd) — le message s'affiche sous
  // la barre de session, la session active reste, aucun
  // `update:activeConversationId` n'est émis.
  it('echec_de_creation_visible', async () => {
    vi.mocked(backend.createConversation).mockRejectedValue(new Error('boom'));
    const wrapper = host({ activeConversationId: 'conv-1' });
    await tick();

    wrapper.find('[title="Nouvelle session"]').trigger('click');
    await tick();
    await tick();

    const alert = wrapper.find('[role="alert"]');
    expect(alert.exists()).toBe(true);
    expect(alert.text()).toContain('boom');
    // Aucun changement de session émis ; la session active reste affichée.
    expect(wrapper.emitted('update:activeConversationId')).toBeUndefined();
    expect(wrapper.find('.chat-session-slot').exists()).toBe(true);
    wrapper.unmount();
  });

  // Must (chat.sdd) : le bouton est inactif tant qu'une création est en cours,
  // et le message d'échec s'efface à la création ou au changement de session.
  it('échec affiché puis effacé : création en cours inactive, succès ou changement de session', async () => {
    let rejectCreate: ((err: Error) => void) | undefined;
    vi.mocked(backend.createConversation).mockReturnValue(
      new Promise<string>((_resolve, reject) => {
        rejectCreate = reject;
      }),
    );
    const wrapper = host({ activeConversationId: 'conv-1' });
    await tick();

    wrapper.find('[title="Nouvelle session"]').trigger('click');
    await tick();
    // Création en cours : bouton inactif.
    const btn = wrapper.find('[title="Nouvelle session"]');
    expect(btn.attributes('disabled')).toBeDefined();

    // Échec : le message s'affiche.
    rejectCreate?.(new Error('boom'));
    await tick();
    await tick();
    expect(wrapper.find('[role="alert"]').text()).toContain('boom');
    expect(btn.attributes('disabled')).toBeUndefined();

    // Changement de session suivant : le message s'efface.
    await wrapper.setProps({ activeConversationId: 'conv-2' });
    await tick();
    expect(wrapper.find('[role="alert"]').exists()).toBe(false);
    wrapper.unmount();
  });

  // Scenario « envoyer la sélection à l'assistant » (ide.sdd) : la chaîne
  // IdeShell → Chat → ContextChat → ChatWindow transmet le registre des pièces
  // joints à `ChatSession` (prop optionnelle `attachments`). Sans registre,
  // `ChatSession` garde le sien (comportement existant, non régressé).
  it('transmet la prop attachments optionnelle à ChatSession', async () => {
    const registry = createAttachments();
    const wrapper = mount(ChatWindow, {
      props: { activeConversationId: 'conv-1', attachments: registry },
      global: {
        provide: {
          'vanyline.chatBackend': backend,
          'vanyline.chatTransport': transport,
        },
      },
    });
    await tick();

    expect(wrapper.findComponent(ChatSession).props('attachments')).toBe(registry);
    wrapper.unmount();
  });

  it('sans la prop attachments, ChatSession est montée sans registre fourni', async () => {
    const wrapper = host({ activeConversationId: 'conv-1' });
    await tick();

    expect(wrapper.findComponent(ChatSession).props('attachments')).toBeUndefined();
    wrapper.unmount();
  });
});