import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { nextTick } from 'vue';
import { mount, type VueWrapper } from '@vue/test-utils';
import { useChat } from '@ai-sdk/vue';
import type { ChatBackend, ChatMessageRecord, UIMessage } from '../ports';
import ChatSession from './ChatSession.vue';
import ChatComposer from './ChatComposer.vue';
import { createAttachments, parseMessage, type AttachmentsRegistry } from './attachments';

// La stack AI SDK est mockée au point `useChat` : on pilote `messages`,
// `status` et `error` directement depuis les tests (le flux transport/streaming
// complet est couvert par ChatWindow.spec.ts, ChatMessageList.spec.ts et
// lymailleTransport.spec.ts — ici la session : reprise, signal de changement
// de fichiers, erreur du tour avec « Réessayer », branchement de la saisie,
// cf. `chat.sdd`).
vi.mock('@ai-sdk/vue', async () => {
  const { ref } = await import('vue');
  return {
    useChat: vi.fn(() => ({
      messages: ref([]),
      status: ref('ready'),
      error: ref<Error | null>(null),
      sendMessage: vi.fn(),
      regenerate: vi.fn(),
      stop: vi.fn(),
    })),
  };
});

/** État retourné par le mock de `useChat` pour le dernier montage. */
interface ChatState {
  messages: { value: UIMessage[] };
  status: { value: string };
  error: { value: Error | null };
  sendMessage: ReturnType<typeof vi.fn>;
  regenerate: ReturnType<typeof vi.fn>;
  stop: ReturnType<typeof vi.fn>;
}

const mounted: VueWrapper[] = [];

afterEach(() => {
  while (mounted.length > 0) mounted.pop()!.unmount();
});

function mountSession(
  loadMessages?: ChatBackend['loadMessages'],
  extraProps: { attachments?: AttachmentsRegistry } = {},
) {
  const notifyFsChange = vi.fn();
  const wrapper = mount(ChatSession, {
    props: { conversationId: 'conv-1', ...extraProps },
    global: {
      provide: {
        'vanyline.chatBackend': {
          listConversations: vi.fn(async () => []),
          loadMessages: loadMessages ?? vi.fn(async () => []),
          createConversation: vi.fn(async () => 'conv-1'),
        } as unknown as ChatBackend,
        'vanyline.chatTransport': {
          sendMessages: vi.fn(),
          reconnectToStream: vi.fn(async () => null),
        },
        'notify-fs-change': notifyFsChange,
      },
    },
  });
  mounted.push(wrapper);
  const call = vi.mocked(useChat).mock.results.at(-1);
  if (!call) throw new Error('useChat should have been called by ChatSession setup');
  return { wrapper, notifyFsChange, chat: call.value as unknown as ChatState };
}

async function flush() {
  await nextTick();
  await nextTick();
}

/** Laisse passer les macrotâches : le rendu markdown de `ChatMessageList`
 *  (`ChatMarkdown`, `@comark/vue`) a un setup async sous `<Suspense>`. */
async function flushMarkdown() {
  for (let i = 0; i < 5; i += 1) {
    await new Promise((resolve) => setTimeout(resolve, 20));
    await nextTick();
  }
}

/** Stub contrôlable de `ResizeObserver` (absent de jsdom) : le test déclenche
 *  le callback à la main, simulant le markdown qui grandit après coup. */
const observations: Array<{ callback: ResizeObserverCallback; disconnected: boolean }> = [];

beforeEach(() => {
  observations.length = 0;
  class StubResizeObserver {
    private readonly callback: ResizeObserverCallback;
    private readonly own: Array<{ callback: ResizeObserverCallback; disconnected: boolean }> = [];
    constructor(callback: ResizeObserverCallback) {
      this.callback = callback;
    }
    observe(): void {
      const entry = { callback: this.callback, disconnected: false };
      this.own.push(entry);
      observations.push(entry);
    }
    unobserve(): void {}
    disconnect(): void {
      for (const entry of this.own) entry.disconnected = true;
    }
  }
  (globalThis as { ResizeObserver?: unknown }).ResizeObserver = StubResizeObserver;
});

function triggerResize(): void {
  for (const o of observations) {
    if (!o.disconnected) o.callback([], {} as ResizeObserver);
  }
}

describe('ChatSession — reprise d\'une session', () => {
  // Scenario: reprise_identique_au_direct (chat.sdd) — un message de
  // l'historique portant des parties s'affiche par ces parties, au même rendu
  // que le direct ; la liste est au bas.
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

    // Les métriques de défilement existent avant le montage : « la liste est au
    // bas » après la reprise est observable (même motif que
    // ChatMessageList.spec.ts).
    const proto = Element.prototype;
    const scrollDesc = Object.getOwnPropertyDescriptor(proto, 'scrollHeight');
    const clientDesc = Object.getOwnPropertyDescriptor(proto, 'clientHeight');
    Object.defineProperty(proto, 'scrollHeight', { configurable: true, get: () => 1000 });
    Object.defineProperty(proto, 'clientHeight', { configurable: true, get: () => 200 });
    try {
      const { wrapper } = mountSession(loadMessages);
      await flush();
      await flushMarkdown();

      // La ligne d'activité reprend le rendu du direct : une étape, la durée,
      // l'échec signalé. Un groupe d'une seule étape est déplié dès
      // l'affichage (`chatRender.sdd`, Scenario `étape seule dépliée`) : les
      // fonctions appelées du pas sont visibles sans clic.
      const activity = wrapper.find('.chat-activity');
      expect(activity.exists()).toBe(true);
      const summary = activity.get('.chat-activity__summary').text();
      expect(summary).toContain('1 étape');
      expect(summary).toContain('1,2 s');
      expect(summary).toContain('⚠ échec');
      expect(activity.attributes('open')).toBeDefined();

      const labels = wrapper.findAll('.chat-activity__label').map((node) => node.text());
      expect(labels.some((label) => label.includes('read_file') && label.includes('write_file'))).toBe(true);

      // Le texte de la partie reprend le rendu du direct.
      expect(wrapper.text()).toContain("Voici ce que j'ai trouvé.");

      // La liste est au bas après la reprise.
      const list = wrapper.get('.chat-message-list').element;
      expect(list.scrollTop).toBe(1000);
    } finally {
      Object.defineProperty(proto, 'scrollHeight', scrollDesc ?? { configurable: true, get: () => 0 });
      Object.defineProperty(proto, 'clientHeight', clientDesc ?? { configurable: true, get: () => 0 });
    }
  });

  // Scenario: suivi_du_bas + contenu_qui_grandit_apres_coup (chat.sdd) —
  // après la reprise, la liste est au bas et le suivi continue : le markdown
  // rendu en différé fait grandir le contenu APRÈS le défilement de la reprise ;
  // c'est le ResizeObserver qui ramène au bas, pas l'appel initial.
  it('la reprise place la liste au bas puis le suivi suit une croissance du markdown rendu en différé', async () => {
    const loadMessages = vi.fn(async (): Promise<ChatMessageRecord[]> => [
      { id: 'msg-1', role: 'assistant', content: '', parts: [{ type: 'text', text: 'Bonjour' }] },
    ]);

    const proto = Element.prototype;
    const scrollDesc = Object.getOwnPropertyDescriptor(proto, 'scrollHeight');
    const clientDesc = Object.getOwnPropertyDescriptor(proto, 'clientHeight');
    let scrollHeight = 1000;
    Object.defineProperty(proto, 'scrollHeight', { configurable: true, get: () => scrollHeight });
    Object.defineProperty(proto, 'clientHeight', { configurable: true, get: () => 200 });
    try {
      const { wrapper } = mountSession(loadMessages);
      await flush();
      await flushMarkdown();

      // Au bas après la reprise.
      const list = wrapper.get('.chat-message-list').element;
      expect(list.scrollTop).toBe(1000);

      // Le markdown se rend en différé : la taille du contenu augmente sans
      // changement de données — la liste suit (ResizeObserver, suivi actif).
      scrollHeight = 1600;
      triggerResize();
      expect(list.scrollTop).toBe(1600);
    } finally {
      Object.defineProperty(proto, 'scrollHeight', scrollDesc ?? { configurable: true, get: () => 0 });
      Object.defineProperty(proto, 'clientHeight', clientDesc ?? { configurable: true, get: () => 0 });
    }
  });
});

describe('ChatSession — changement de fichiers', () => {
  // Scenario: un_script_rafraichit_les_fichiers (chat.sdd) — `notifyFsChange`
  // est appelé une fois par nouvelle partie `data-script`, jamais deux fois
  // pour la même.
  it('un_script_rafraichit_les_fichiers', async () => {
    const { notifyFsChange, chat } = mountSession();
    // Le montage charge l'historique (vide) et écrase `messages` pendant le
    // premier flush : les affectations suivantes sont les seules sources du
    // watch testé.
    await flush();
    const scriptPart = (id: string) => ({
      type: 'data-script',
      id,
      data: { agent: '', duration_ms: 5, result: 'ok', truncated: false, error: null, calls: [] },
    });

    chat.messages.value = [
      { id: 'msg-1', role: 'assistant', parts: [{ type: 'text', text: 'a' }, scriptPart('s-1')] },
    ] as unknown as UIMessage[];
    await flush();
    expect(notifyFsChange).toHaveBeenCalledTimes(1);

    // Le message change encore (le texte suit) : pas un second rappel.
    chat.messages.value = [
      { id: 'msg-1', role: 'assistant', parts: [{ type: 'text', text: 'ab' }, scriptPart('s-1')] },
    ] as unknown as UIMessage[];
    await flush();
    expect(notifyFsChange).toHaveBeenCalledTimes(1);

    // Un second script (autre identifiant) : un second rappel.
    chat.messages.value = [
      {
        id: 'msg-1',
        role: 'assistant',
        parts: [{ type: 'text', text: 'ab' }, scriptPart('s-1'), scriptPart('s-2')],
      },
    ] as unknown as UIMessage[];
    await flush();
    expect(notifyFsChange).toHaveBeenCalledTimes(2);
  });
});

describe('ChatSession — erreur du tour', () => {
  // Scenario: erreur_et_reessayer (chat.sdd) — le message est dans une bande
  // `role="alert"` au-dessus de la saisie ; « Réessayer » relance le dernier
  // tour ; la bande s'efface quand l'erreur disparaît.
  it('erreur_et_reessayer', async () => {
    const { wrapper, chat } = mountSession();
    await flush();

    // Pas de bande sans erreur.
    expect(wrapper.find('[role="alert"]').exists()).toBe(false);

    chat.error.value = new Error('connexion perdue');
    await flush();

    const band = wrapper.find('[role="alert"]');
    expect(band.exists()).toBe(true);
    expect(band.text()).toContain('connexion perdue');
    expect(band.get('button').text()).toBe('Réessayer');
    // La bande est au-dessus de la saisie (elle précède le formulaire).
    const form = wrapper.get('form');
    expect(
      band.element.compareDocumentPosition(form.element) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();

    // « Réessayer » relance le dernier tour.
    await band.get('button').trigger('click');
    expect(chat.regenerate).toHaveBeenCalledTimes(1);

    // La bande s'efface au tour suivant (erreur levée).
    chat.error.value = null;
    await flush();
    expect(wrapper.find('[role="alert"]').exists()).toBe(false);
  });
});

describe('ChatSession — mise en page', () => {
  // Scenario: la_saisie_reste_en_bas (chat.sdd, côté session) : la colonne est
  // la liste (seul élément qui défile, `flex: 1; min-height: 0`) puis la
  // bande d'erreur éventuelle puis la saisie, ancrée en bas (`flex: none`).
  // jsdom ne calcule pas la mise en page : on verrouille la structure — la
  // liste précède la saisie et la saisie est le dernier élément. (Depuis le
  // Scenario `indicateur de l'en-tête de l'assistant`, l'en-tête de la session
  // précède la liste : ce n'est plus le premier enfant.)
  it('la liste précède la saisie, ancrée en bas de la colonne', async () => {
    const { wrapper } = mountSession();
    await flush();

    const root = wrapper.get('.chat-session');
    const children = Array.from(root.element.children);
    const listIndex = children.findIndex((node) => node.classList.contains('chat-message-list'));
    const formIndex = children.findIndex((node) => node.querySelector('textarea') !== null);
    expect(listIndex).toBeGreaterThanOrEqual(0);
    expect(formIndex).toBeGreaterThanOrEqual(0);
    expect(listIndex).toBeLessThan(formIndex);
    expect(children.at(-1)?.querySelector('textarea')).not.toBeNull();
  });
});

describe('ChatSession — branchement de la saisie', () => {
  // Le `submit` de ChatComposer envoie le texte ; pendant un tour le bouton
  // devient « Arrêter » et émet `stop`. Le démontage N'annule PAS le tour
  // (Scenario `quitter_le_chat_n_annule_pas_le_tour` : seul « Arrêter »
  // annule — la chaîne complète est couverte dans `ChatSession.stream.spec.ts`).
  it('Entrée envoie le texte via sendMessage', async () => {
    const { wrapper, chat } = mountSession();
    await flush();

    const textarea = wrapper.get('textarea');
    await textarea.setValue('bonjour');
    await textarea.trigger('keydown', { key: 'Enter' });
    await flush();

    expect(chat.sendMessage).toHaveBeenCalledTimes(1);
    expect(chat.sendMessage).toHaveBeenCalledWith({ text: 'bonjour' });
  });

  // Scenario `coller une image` (images.sdd) : le message part avec ses
  // images en parties `file` — URL `data:` construite depuis le base64 nu
  // que porte `readImage`.
  it('un message avec une image jointe part avec une partie file en data:', async () => {
    const { wrapper, chat } = mountSession();
    await flush();

    const bytes = new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10]);
    const file = new File([bytes], 'capture.png', { type: 'image/png' });
    const paste = new Event('paste', { bubbles: true, cancelable: true });
    Object.defineProperty(paste, 'clipboardData', { value: { files: [file] } });
    wrapper.get('textarea').element.dispatchEvent(paste);
    // FileReader (readImage) rend son résultat en macrotâche.
    for (let round = 0; round < 3; round += 1) {
      await new Promise((resolve) => setTimeout(resolve, 0));
      await nextTick();
    }

    const textarea = wrapper.get('textarea');
    await textarea.setValue('regarde');
    await textarea.trigger('keydown', { key: 'Enter' });
    await flush();

    expect(chat.sendMessage).toHaveBeenCalledTimes(1);
    expect(chat.sendMessage).toHaveBeenCalledWith({
      text: 'regarde',
      files: [
        {
          type: 'file',
          mediaType: 'image/png',
          url: 'data:image/png;base64,iVBORw0KGgo=',
          filename: 'capture.png',
        },
      ],
    });
  });

  it('pendant un tour le bouton est « Arrêter » et arrête le tour', async () => {
    const { wrapper, chat } = mountSession();
    await flush();

    chat.status.value = 'streaming';
    await flush();

    const stopButton = wrapper.get('button[aria-label="Arrêter"]');
    await stopButton.trigger('click');
    expect(chat.stop).toHaveBeenCalledTimes(1);
  });

  // Scenario `quitter_le_chat_n_annule_pas_le_tour` (chat.sdd) : le démontage
  // ne rappelle PAS `stop` — seul le bouton « Arrêter » annule un tour.
  it("le démontage n'annule pas le tour en cours", async () => {
    const { wrapper, chat } = mountSession();
    await flush();

    wrapper.unmount();
    expect(chat.stop).not.toHaveBeenCalled();
  });
});

// --- Scenario: envoyer avec une pièce jointe (`chat.sdd`, tâche
//     `pièces jointes`) : la pièce part avec le message, disparaît de la
//     saisie et se relit en bloc replié, distinct du texte tapé
//     (`attachments.sdd` : composition par le registre, relecture par
//     `ChatMessageList`).

describe('ChatSession — pièces jointes (Scenario `envoyer avec une pièce jointe`)', () => {
  it('une pièce en attente part avec le message, disparaît de la saisie et se relit en bloc replié', async () => {
    const registry = createAttachments();
    registry.attach({
      kind: 'sélection',
      label: 'Sélection éditeur',
      source: 'src/foo.ts:10-20',
      text: 'const a = 1;',
    });
    const { wrapper, chat } = mountSession(undefined, { attachments: registry });
    await flush();

    const textarea = wrapper.get('textarea');
    await textarea.setValue('Que faire ?');
    await textarea.trigger('keydown', { key: 'Enter' });
    await flush();

    // La pièce part avec le message : le texte envoyé porte le bloc composing
    // `attachments.sdd`, relue en le même texte et la même pièce.
    expect(chat.sendMessage).toHaveBeenCalledTimes(1);
    const sent = chat.sendMessage.mock.calls[0]![0] as { text: string };
    const parsed = parseMessage(sent.text);
    expect(parsed.typed).toBe('Que faire ?');
    expect(parsed.attachments).toHaveLength(1);
    expect(parsed.attachments[0]).toMatchObject({
      kind: 'sélection',
      label: 'Sélection éditeur',
      source: 'src/foo.ts:10-20',
      text: 'const a = 1;',
    });

    // …et disparaît de la saisie : plus aucune pièce en attente, plus aucune
    // puce dans la zone de saisie.
    expect(registry.pending.value).toHaveLength(0);
    expect(wrapper.find('.chat-composer__piece').exists()).toBe(false);

    // Relecture du message envoyé : bloc replié, distinct du texte tapé.
    chat.messages.value = [
      {
        id: 'msg-user-1',
        role: 'user',
        parts: [{ type: 'text', text: sent.text }] as unknown as UIMessage['parts'],
      } as UIMessage,
    ];
    await flush();
    await flushMarkdown();

    const details = wrapper.get('.chat-message-list__attachment');
    // Replié par défaut, saisi par le genre et le libellé, l'extrait dedans.
    expect(details.attributes('open')).toBeUndefined();
    expect(details.get('summary').text()).toContain('Sélection éditeur');
    expect(details.text()).toContain('const a = 1;');

    // Distinct du texte tapé : le markdown porte le texte tapé, pas la pièce.
    const bubble = wrapper.get('.chat-message-list__bubble');
    const markdown = bubble.get('.chat-markdown');
    expect(markdown.text()).toContain('Que faire ?');
    expect(markdown.text()).not.toContain('const a = 1;');
    expect(bubble.text()).not.toContain('[pièce jointe]');
    expect(bubble.text()).not.toContain('fin de pièce jointe');
  });

  it('la session passe son registre à la saisie : celui de l\'hôte s\'il est fourni, un registre neuf sinon', async () => {
    const registry = createAttachments();
    const withProp = mountSession(undefined, { attachments: registry });
    expect(withProp.wrapper.findComponent(ChatComposer).props('attachments')).toBe(registry);

    const withoutProp = mountSession();
    const created = withoutProp.wrapper.findComponent(ChatComposer).props('attachments');
    expect(created).toBeDefined();
    expect(typeof (created as AttachmentsRegistry).attach).toBe('function');
    expect(typeof (created as AttachmentsRegistry).takeMessage).toBe('function');
  });
});