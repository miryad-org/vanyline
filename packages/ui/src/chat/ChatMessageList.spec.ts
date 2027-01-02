import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { nextTick, reactive } from 'vue';
import type { UIMessage } from 'ai';
import ChatMessageList from './ChatMessageList.vue';
import ChatMarkdown from './ChatMarkdown.vue';
import ChatCodeBlock from './ChatCodeBlock.vue';
import ChatActivity from './ChatActivity.vue';
import ChatNotice from './ChatNotice.vue';
import ChatSubagentCard from './ChatSubagentCard.vue';
import { createAttachments } from './attachments';
import listSource from './ChatMessageList.vue?raw';

/** Contrats testés : `chat.sdd` — Exposes `ChatMessageList`, Handles « Mise en
 *  page », « Suivi du bas », « Session vide », « Attente », « Message de
 *  l'utilisateur… » ; Scenarios `suivi_du_bas`, `envoi_ramene_au_bas`,
 *  `session_vide`, `attente_de_la_reponse`, `message_utilisateur_en_markdown`
 *  et `la_saisie_reste_en_bas` (partie liste). Le rendu des parties appartient
 *  à `chatRender.sdd` : ici on verrouille le branchement, pas son contenu. */

const mounted: VueWrapper[] = [];

/** Même union que `ChatComposer.status` (contrat `chat.sdd`). */
type ListStatus = 'ready' | 'submitted' | 'streaming' | 'error';

afterEach(() => {
  while (mounted.length > 0) mounted.pop()!.unmount();
  document.body.innerHTML = '';
});

function mountList(props: { messages?: UIMessage[]; status?: ListStatus } = {}): VueWrapper {
  const wrapper = mount(ChatMessageList, {
    props: { messages: [], status: 'ready', ...props },
    attachTo: document.body,
  });
  mounted.push(wrapper);
  return wrapper;
}

let nextId = 0;

/** Message factice : les parties sont typées lâchement puis castées — le
 *  composant est défensif (comme `chatParts.ts`) et les tests pilotent des
 *  formes réalistes du flux lymaille. */
function message(role: 'user' | 'assistant', parts: unknown[]): UIMessage {
  nextId += 1;
  return { id: `m${nextId}`, role, parts: parts as UIMessage['parts'] };
}

function userMessage(text: string): UIMessage {
  return message('user', [{ type: 'text', text }]);
}

function assistantTextMessage(text: string): UIMessage {
  return message('assistant', [{ type: 'text', text }]);
}

/** jsdom ne fait pas de mise en page : `scrollHeight`/`clientHeight` valent
 *  toujours 0. On les simule sur l'élément racine (propriétés d'instance,
 *  configures — `scrollTop` est conservé par jsdom une fois posé). */
function mockScrollMetrics(wrapper: VueWrapper, initialScrollHeight: number, clientHeight = 200) {
  const el = wrapper.get('.chat-message-list').element;
  let scrollHeight = initialScrollHeight;
  Object.defineProperty(el, 'scrollHeight', {
    configurable: true,
    get: () => scrollHeight,
  });
  Object.defineProperty(el, 'clientHeight', {
    configurable: true,
    value: clientHeight,
  });
  return {
    el,
    setScrollHeight(value: number): void {
      scrollHeight = value;
    },
    /** Simule un défilement manuel du lecteur. */
    scroll(): void {
      el.dispatchEvent(new Event('scroll'));
    },
  };
}

/** Le watcher du composant re-défile dans un `nextTick` : deux rendus. */
async function flush(): Promise<void> {
  await nextTick();
  await nextTick();
}

/** Le composant `Markdown` (@comark/vue) a un setup async : sous `<Suspense>`
 *  il ne rend qu'après des macrotâches — même attente que
 *  `ChatMarkdown.spec.ts`. */
async function settle(): Promise<void> {
  for (let i = 0; i < 5; i += 1) {
    await new Promise((r) => setTimeout(r, 20));
    await nextTick();
  }
}

function toBottomButton(wrapper: VueWrapper) {
  return wrapper.find('button[aria-label="Aller en bas"]');
}

/** Stub contrôlable de `ResizeObserver` : jsdom ne l'implémente pas ; le test
 *  déclenche le callback à la main (`triggerResize`), simulant un contenu qui
 *  grandit (markdown rendu en différé, `chat.sdd` — Scenario
 *  `contenu_qui_grandit_apres_coup`). */
interface Observation {
  callback: ResizeObserverCallback;
  el: Element;
  disconnected: boolean;
}

const observations: Observation[] = [];

beforeEach(() => {
  observations.length = 0;
  class StubResizeObserver {
    private readonly callback: ResizeObserverCallback;
    private readonly own: Observation[] = [];
    constructor(callback: ResizeObserverCallback) {
      this.callback = callback;
    }
    observe(el: Element): void {
      const entry: Observation = { callback: this.callback, el, disconnected: false };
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

/** Déclenche le callback de tous les observateurs encore connectés. */
function triggerResize(): void {
  for (const o of observations) {
    if (!o.disconnected) o.callback([], {} as ResizeObserver);
  }
}

// --- Scenario: session_vide ---

describe('ChatMessageList — session_vide', () => {
  it('une session sans message affiche le texte d’invite, jamais une zone vide', () => {
    const wrapper = mountList({ messages: [] });
    const empty = wrapper.find('.chat-message-list__empty');
    expect(empty.exists()).toBe(true);
    expect(empty.text()).toBe('Posez une question ou demandez une action.');
    expect(wrapper.findAll('.chat-message-list__message')).toHaveLength(0);
  });
});

// --- Scenario: message_utilisateur_en_markdown (chat.sdd, 0.2.0) ---

describe('ChatMessageList — message_utilisateur_en_markdown', () => {
  it('gras et bloc de code mis en forme, deux lignes simples sur deux lignes, balise HTML restée texte', async () => {
    const raw = [
      '**gras**',
      '',
      '```rust',
      'fn a() {}',
      '```',
      '',
      'ligne un',
      'ligne deux',
      '',
      '<b>gras</b>',
    ].join('\n');
    const wrapper = mountList({ messages: [userMessage(raw)] });
    await settle();

    const bubble = wrapper.get('.chat-message-list__bubble');

    // Le gras markdown est mis en forme — rendu par le MÊME composant que les
    // messages de l'assistant.
    expect(bubble.get('strong').text()).toBe('gras');

    // Le bloc de code est mis en forme (cadre ChatCodeBlock, comme l'assistant).
    const block = bubble.findComponent(ChatCodeBlock);
    expect(block.exists()).toBe(true);
    expect(block.props('language')).toBe('rust');
    expect(String(block.props('code'))).toContain('fn a() {}');

    // Les deux lignes simples restent sur deux lignes : le soft break de
    // comark est un nœud texte '\n' dans le paragraphe, que le `pre-wrap`
    // hérité de la bulle rend comme un saut de ligne.
    const paragraph = bubble.findAll('p').find((p) => p.text().includes('ligne un'));
    expect(paragraph, 'paragraphe des deux lignes présentes').toBeDefined();
    expect(paragraph!.text()).toBe('ligne un\nligne deux');

    // La balise HTML de mise en gras reste du texte : aucun élément `b`
    // (Must `chat.sdd` — le texte d'un message utilisateur n'est jamais
    // interprété comme du HTML).
    expect(bubble.find('b').exists()).toBe(false);
    expect(bubble.text()).toContain('<b>gras</b>');

    // La bulle est bien un conteneur utilisateur (aligné à droite côté style).
    expect(wrapper.find('.chat-message-list__user').exists()).toBe(true);
  });

  it('le message utilisateur est rendu par ChatMarkdown, comme les messages de l’assistant', () => {
    const wrapper = mountList({
      messages: [userMessage('**gras**'), assistantTextMessage('**moi aussi**')],
    });
    const markdowns = wrapper.findAllComponents(ChatMarkdown);
    expect(markdowns).toHaveLength(2);
    expect(markdowns[0]!.props('text')).toBe('**gras**');
    expect(markdowns[1]!.props('text')).toBe('**moi aussi**');
  });

  it('garde sur la feuille de style : bulle ≤ 85 %, pre-wrap (sauts de ligne conservés), jetons d’accent (jsdom n’applique pas le CSS scopé)', () => {
    expect(listSource).toContain('max-width: 85%');
    expect(listSource).toContain('white-space: pre-wrap');
    expect(listSource).toContain('background: var(--accent-bg)');
    expect(listSource).toContain('color: var(--accent-text)');
    expect(listSource).toContain('border-radius: 10px');
    expect(listSource).not.toContain('v-html');
  });
});

// --- images.sdd : « ChatMessageList montre les vignettes dans le message de
//     l'utilisateur » (Must) ---

describe('ChatMessageList — vignettes du message utilisateur (images.sdd)', () => {
  const DATA_URL = 'data:image/png;base64,iVBORw0KGgo=';

  it('un message utilisateur avec une partie file image affiche une vignette dans sa bulle', () => {
    const wrapper = mountList({
      messages: [
        message('user', [
          { type: 'text', text: 'regarde' },
          { type: 'file', mediaType: 'image/png', url: DATA_URL, filename: 'capture.png' },
        ]),
      ],
    });
    const images = wrapper.findAll('.chat-message-list__user img');
    expect(images).toHaveLength(1);
    expect(images[0]!.attributes('src')).toBe(DATA_URL);
    expect(images[0]!.attributes('alt')).toBe('capture.png');
  });

  it('plusieurs images jointes : une vignette par partie file, dans l’ordre', () => {
    const wrapper = mountList({
      messages: [
        message('user', [
          { type: 'file', mediaType: 'image/png', url: DATA_URL, filename: 'a.png' },
          { type: 'text', text: 'et' },
          { type: 'file', mediaType: 'image/jpeg', url: 'data:image/jpeg;base64,/9j/', filename: 'b.jpeg' },
        ]),
      ],
    });
    const images = wrapper.findAll('.chat-message-list__user img');
    expect(images).toHaveLength(2);
    expect(images[0]!.attributes('src')).toBe(DATA_URL);
    expect(images[1]!.attributes('src')).toBe('data:image/jpeg;base64,/9j/');
  });

  it('partie file malformée (sans url, ou non-image) : aucune vignette, aucune exception', () => {
    let wrapper: VueWrapper | undefined;
    expect(() => {
      wrapper = mountList({
        messages: [
          message('user', [
            { type: 'text', text: 'fin' },
            { type: 'file', mediaType: 'image/png' },
            { type: 'file', mediaType: 'application/pdf', url: 'data:application/pdf;base64,JVBER', filename: 'doc.pdf' },
          ]),
        ],
      });
    }).not.toThrow();
    expect(wrapper!.findAll('.chat-message-list__user img')).toHaveLength(0);
    expect(wrapper!.get('.chat-message-list__bubble').text()).toBe('fin');
  });
});

// --- Scenario: attente_de_la_reponse ---

describe('ChatMessageList — attente_de_la_reponse', () => {
  it('status « submitted » : la ligne role="status" « L’assistant réfléchit… » est visible', () => {
    const wrapper = mountList({
      messages: [userMessage('salut')],
      status: 'submitted',
    });
    const waiting = wrapper.get('[role="status"]');
    expect(waiting.text()).toContain('L’assistant réfléchit…');
  });

  it('status « streaming » dont le dernier message est de l’utilisateur : la ligne est affichée', () => {
    const wrapper = mountList({
      messages: [userMessage('salut')],
      status: 'streaming',
    });
    expect(wrapper.get('[role="status"]').text()).toContain('L’assistant réfléchit…');
  });

  it('la première partie de l’assistant fait disparaître la ligne', async () => {
    const wrapper = mountList({
      messages: [userMessage('salut')],
      status: 'streaming',
    });
    expect(wrapper.find('[role="status"]').exists()).toBe(true);

    await wrapper.setProps({
      messages: [userMessage('salut'), assistantTextMessage('Bonjour')],
    });
    await flush();
    expect(wrapper.find('[role="status"]').exists()).toBe(false);
  });

  it('status « ready » : pas de ligne d’attente, même avec un dernier message utilisateur', () => {
    const wrapper = mountList({ messages: [userMessage('salut')], status: 'ready' });
    expect(wrapper.find('[role="status"]').exists()).toBe(false);
  });
});

// --- Exposes `ChatMessageList` : rendu des messages par chatRender.sdd ---

describe('ChatMessageList — rendu des messages', () => {
  it('un bloc texte est rendu par ChatMarkdown ; streaming seulement pour le dernier message en cours de flux', async () => {
    const wrapper = mountList({
      messages: [assistantTextMessage('Bonjour'), assistantTextMessage(' Suite')],
      status: 'streaming',
    });
    const markdowns = wrapper.findAllComponents(ChatMarkdown);
    expect(markdowns).toHaveLength(2);
    expect(markdowns[0]!.props('streaming')).toBe(false);
    expect(markdowns[1]!.props('streaming')).toBe(true);
    expect(markdowns[1]!.props('text')).toBe(' Suite');

    // Hors flux, aucun bloc n'est en streaming.
    await wrapper.setProps({ status: 'ready' });
    await flush();
    for (const md of wrapper.findAllComponents(ChatMarkdown)) {
      expect(md.props('streaming')).toBe(false);
    }
  });

  it('un bloc reasoning est un <details> discret « Raisonnement »', () => {
    const wrapper = mountList({
      messages: [message('assistant', [{ type: 'reasoning', text: 'Je réfléchis…' }])],
    });
    const details = wrapper.get('details.chat-message-list__reasoning');
    expect(details.get('summary').text()).toBe('Raisonnement');
    expect(details.text()).toContain('Je réfléchis…');
  });

  // Scenario: la durée du raisonnement s'affiche (lymailleTransport.sdd,
  // 0.2.0) : le bloc « Raisonnement » dit sa durée — « Raisonnement · 2,0 s »
  // (direct mesuré), « Raisonnement · 3,2 s » (relecture, somme des
  // `duration_ms` des fragments), « Raisonnement » seul sans durée connue.
  it("la durée du raisonnement s'affiche", () => {
    const wrapper = mountList({
      messages: [
        message('assistant', [
          {
            type: 'reasoning',
            id: 'r-direct',
            text: 'je réfléchis',
            providerMetadata: { vanyline: { duration_ms: 2000 } },
          },
        ]),
        message('assistant', [
          {
            type: 'reasoning',
            id: 'r-relecture',
            text: 'je réfléchis',
            providerMetadata: { vanyline: { duration_ms: 3200 } },
          },
        ]),
        message('assistant', [{ type: 'reasoning', id: 'r-sans', text: 'je réfléchis' }]),
      ],
    });
    const summaries = wrapper.findAll('details.chat-message-list__reasoning summary');
    expect(summaries.map((summary) => summary.text())).toEqual([
      'Raisonnement · 2,0 s',
      'Raisonnement · 3,2 s',
      'Raisonnement',
    ]);
  });

  it('un bloc activity est rendu par ChatActivity avec les pas de groupParts', () => {
    const wrapper = mountList({
      messages: [
        message('assistant', [
          {
            type: 'data-script',
            data: { agent: 'G_test', calls: [{ function: 'skill' }], duration_ms: 120, result: 'ok' },
          },
        ]),
      ],
    });
    const activity = wrapper.findComponent(ChatActivity);
    expect(activity.exists()).toBe(true);
    expect(activity.props('steps')).toEqual([
      {
        label: 'skill',
        detail: 'G_test',
        durationMs: 120,
        failed: false,
        body: 'ok',
        script: '',
        scriptTruncated: false,
        hasDetail: true,
        inspection: false,
      },
    ]);
  });

  it('un bloc notice est rendu par ChatNotice avec son texte', () => {
    const wrapper = mountList({
      messages: [message('assistant', [{ type: 'data-notice', data: { text: 'Attention' } }])],
    });
    const notice = wrapper.findComponent(ChatNotice);
    expect(notice.exists()).toBe(true);
    expect(notice.props('text')).toBe('Attention');
  });

  it('carte de sous-agent (Scenario) : une partie data-subagent est rendue par une carte hors du bloc d’activité', () => {
    const wrapper = mountList({
      messages: [
        message('assistant', [
          { type: 'data-script', data: { agent: 'G_a', calls: [], duration_ms: 10 } },
          {
            type: 'data-subagent',
            data: { run: 'r1', session: 's1', agent: 'sous-agent', state: 'valid', durationMs: 120 },
          },
        ]),
      ],
    });
    // L’activité porte uniquement le pas script ; le sous-agent casse le groupe.
    const activity = wrapper.findComponent(ChatActivity);
    expect(activity.exists()).toBe(true);
    expect(activity.props('steps')).toHaveLength(1);
    const card = wrapper.findComponent(ChatSubagentCard);
    expect(card.exists()).toBe(true);
    expect(card.props('run')).toBe('r1');
    expect(card.props('session')).toBe('s1');
    expect(card.props('agent')).toBe('sous-agent');
    expect(card.props('state')).toBe('valid');
    expect(card.props('durationMs')).toBe(120);
  });

  it('un bloc unavailable est une ChatNotice warn « Outils indisponibles (serveur) : raison »', () => {
    const wrapper = mountList({
      messages: [
        message('assistant', [
          { type: 'data-tool_unavailable', data: { server: 'srv-x', reason: 'jointure échouée' } },
        ]),
      ],
    });
    const notice = wrapper.findComponent(ChatNotice);
    expect(notice.exists()).toBe(true);
    expect(notice.props('kind')).toBe('warn');
    expect(notice.props('text')).toBe('Outils indisponibles (srv-x) : jointure échouée');
  });
});

// --- Scenario: parties_malformees (chatRender.sdd, partie « puis le rendu ») ---

describe('ChatMessageList — parties_malformees (rendu)', () => {
  it('data-script sans data, data-notice sans texte et partie inconnue : aucune exception, « fin » rendu, la partie inconnue ignorée', async () => {
    const assistant = message('assistant', [
      { type: 'data-script' },
      { type: 'data-notice' },
      { type: 'data-zzz', data: { text: 'bruit' } },
      { type: 'text', text: 'fin' },
    ]);

    // Aucune exception au rendu : le montage ne lève pas.
    let wrapper: VueWrapper | undefined;
    expect(() => {
      wrapper = mountList({ messages: [assistant], status: 'ready' });
    }).not.toThrow();

    // La partie malformée donne une ligne vide, pas un plantage : le
    // `data-script` sans data produit une activité (pas « vide » au sens DOM
    // strict, mais une ligne sans donnée), le `data-notice` sans texte une
    // notice à texte vide.
    const activity = wrapper!.findComponent(ChatActivity);
    expect(activity.exists()).toBe(true);
    expect(activity.props('steps')).toEqual([
      {
        label: 'Script',
        detail: '',
        durationMs: 0,
        failed: false,
        body: '',
        script: '',
        scriptTruncated: false,
        hasDetail: false,
        inspection: false,
      },
    ]);
    const notices = wrapper!.findAllComponents(ChatNotice);
    expect(notices).toHaveLength(1);
    expect(notices[0]!.props('text')).toBe('');

    // La partie inconnue `data-zzz` ne produit AUCUN élément : elle n'ajoute
    // ni composant ni texte dans le DOM.
    expect(wrapper!.findAllComponents(ChatMarkdown)).toHaveLength(1);
    expect(wrapper!.html()).not.toContain('bruit');
    expect(wrapper!.html()).not.toContain('zzz');

    // Le texte « fin » est rendu (markdown asynchrone sous `Suspense` : le
    // fallback brut l'affiche immédiatement, le parse le remplace sans erreur).
    await flushPromises();
    expect(wrapper!.getComponent(ChatMarkdown).props('text')).toBe('fin');
    expect(wrapper!.text()).toContain('fin');
  });
});

// --- Scenario: suivi_du_bas ---

describe('ChatMessageList — suivi_du_bas', () => {
  it('lecteur au bas : les deltas gardent la liste au bas ; il remonte, le suivi s’arrête et « Aller en bas » apparaît ; le cliquer reprend', async () => {
    const messages = reactive<UIMessage[]>([
      userMessage('salut'),
      assistantTextMessage('Bon'),
    ]);
    const wrapper = mountList({ messages, status: 'streaming' });
    const { el, setScrollHeight, scroll } = mockScrollMetrics(wrapper, 1000);

    // Le lecteur est au bas (distance 0).
    el.scrollTop = 1000;
    scroll();
    await nextTick();

    // Deltas de texte : la liste reste au bas.
    setScrollHeight(1200);
    messages[1] = assistantTextMessage('Bonjour !');
    await flush();
    expect(el.scrollTop).toBe(1200);

    // Le lecteur remonte de plus de 48 px : le suivi s'arrête.
    el.scrollTop = 600;
    scroll();
    await nextTick();
    expect(toBottomButton(wrapper).exists()).toBe(true);

    // Nouveaux deltas : la liste ne bouge plus.
    setScrollHeight(1400);
    messages[1] = assistantTextMessage('Bonjour ! ++');
    await flush();
    expect(el.scrollTop).toBe(600);

    // « Aller en bas » ramène au bas et reprend le suivi.
    await toBottomButton(wrapper).trigger('click');
    expect(el.scrollTop).toBe(1400);
    expect(toBottomButton(wrapper).exists()).toBe(false);

    setScrollHeight(1600);
    messages[1] = assistantTextMessage('Bonjour ! ++ +');
    await flush();
    expect(el.scrollTop).toBe(1600);
  });

  it('seuil : à 48 px du bas le suivi continue, à 49 px il s’arrête', async () => {
    const messages = reactive<UIMessage[]>([assistantTextMessage('Bonjour')]);
    const wrapper = mountList({ messages, status: 'streaming' });
    const { el, setScrollHeight, scroll } = mockScrollMetrics(wrapper, 1000);

    // Distance exactement à 48 px : encore au bas.
    el.scrollTop = 1000 - 200 - 48;
    scroll();
    await nextTick();
    setScrollHeight(1100);
    messages[0] = assistantTextMessage('Bonjour !');
    await flush();
    expect(el.scrollTop).toBe(1100);

    // Distance 49 px : suivi arrêté.
    el.scrollTop = 1100 - 200 - 49;
    scroll();
    await nextTick();
    expect(toBottomButton(wrapper).exists()).toBe(true);
  });

  it('au montage la liste est au bas ; scrollToBottom() est exposé', async () => {
    // Les métriques de défilement existent avant le montage : le hook de
    // montage doit y poser `scrollTop` (après rendu — `nextTick`).
    const proto = Element.prototype;
    const scrollDesc = Object.getOwnPropertyDescriptor(proto, 'scrollHeight');
    const clientDesc = Object.getOwnPropertyDescriptor(proto, 'clientHeight');
    Object.defineProperty(proto, 'scrollHeight', { configurable: true, get: () => 1000 });
    Object.defineProperty(proto, 'clientHeight', { configurable: true, get: () => 200 });
    try {
      const wrapper = mountList({ messages: [userMessage('salut')] });
      await nextTick();
      const el = wrapper.get('.chat-message-list').element;
      expect(el.scrollTop).toBe(1000);

      el.scrollTop = 0;
      const vm = wrapper.vm as unknown as { scrollToBottom(): void };
      expect(typeof vm.scrollToBottom).toBe('function');
      vm.scrollToBottom();
      await nextTick();
      expect(el.scrollTop).toBe(1000);
    } finally {
      // Restauration : le descripteur d'origine s'il existe, sinon le
      // comportement jsdom (hauteurs nulles — pas de mise en page).
      Object.defineProperty(
        proto,
        'scrollHeight',
        scrollDesc ?? { configurable: true, get: () => 0 },
      );
      Object.defineProperty(
        proto,
        'clientHeight',
        clientDesc ?? { configurable: true, get: () => 0 },
      );
    }
  });
});

// --- Scenario: envoi_ramene_au_bas ---

describe('ChatMessageList — envoi_ramene_au_bas', () => {
  it('lecteur remonté dans l’historique : envoyer un message ramène au bas et le suivi reprend', async () => {
    const messages = reactive<UIMessage[]>([
      userMessage('salut'),
      assistantTextMessage('Bonjour'),
    ]);
    const wrapper = mountList({ messages, status: 'ready' });
    const { el, setScrollHeight, scroll } = mockScrollMetrics(wrapper, 1000);

    // Le lecteur est remonté : suivi arrêté, bouton visible.
    el.scrollTop = 0;
    scroll();
    await nextTick();
    expect(toBottomButton(wrapper).exists()).toBe(true);

    // Envoi : un nouveau message utilisateur apparaît en fin de liste.
    messages.push(userMessage('encore une question'));
    await flush();
    expect(el.scrollTop).toBe(1000);
    expect(toBottomButton(wrapper).exists()).toBe(false);

    // Le suivi a repris : la réponse en cours garde la liste au bas.
    await wrapper.setProps({ status: 'streaming' });
    setScrollHeight(1300);
    messages.push(assistantTextMessage('Bien sûr'));
    await flush();
    expect(el.scrollTop).toBe(1300);
  });

  it('envoi lecteur remonté : le suivi reprend et un événement scroll ultérieur ne fait pas réapparaître le bouton', async () => {
    const messages = reactive<UIMessage[]>([
      userMessage('salut'),
      assistantTextMessage('Bonjour'),
    ]);
    const wrapper = mountList({ messages, status: 'ready' });
    const { el, scroll } = mockScrollMetrics(wrapper, 1000);

    // Le lecteur est remonté de plus que le seuil : suivi arrêté.
    el.scrollTop = 0;
    scroll();
    await nextTick();
    expect(toBottomButton(wrapper).exists()).toBe(true);

    // Envoi d'un message utilisateur : le suivi est forcé à vrai AVANT le
    // rendu, la liste est ramenée au bas, le bouton disparaît.
    messages.push(userMessage('question'));
    await flush();
    expect(el.scrollTop).toBe(1000);
    expect(toBottomButton(wrapper).exists()).toBe(false);

    // Un événement `scroll` survient ensuite (le lecteur est au bas, distance
    // nulle) : le suivi ne doit pas casser, le bouton reste caché.
    scroll();
    await nextTick();
    expect(toBottomButton(wrapper).exists()).toBe(false);
  });
});

// --- Scenario: contenu_qui_grandit_apres_coup ---

describe('ChatMessageList — contenu_qui_grandit_apres_coup', () => {
  it('le contenu grandit sans changement de données, lecteur au bas : la liste suit (ResizeObserver sur le contenu)', async () => {
    const wrapper = mountList({
      messages: [assistantTextMessage('Bonjour')],
      status: 'streaming',
    });
    const { el, setScrollHeight } = mockScrollMetrics(wrapper, 1000);
    await nextTick();

    // Le suivi observe la TAILLE d'un élément interne qui enveloppe la liste,
    // pas seulement les changements de données.
    const content = wrapper.get('.chat-message-list__content');
    expect(
      observations.some((o) => !o.disconnected && o.el === content.element),
      'un ResizeObserver observe .chat-message-list__content',
    ).toBe(true);

    // Markdown rendu en différé : la hauteur augmente, aucune donnée ne change.
    setScrollHeight(1400);
    triggerResize();
    expect(el.scrollTop).toBe(1400);
  });

  it('lecteur remonté : le contenu qui grandit ne déplace pas la liste et « Aller en bas » reste visible', async () => {
    const wrapper = mountList({
      messages: [assistantTextMessage('Bonjour')],
      status: 'streaming',
    });
    const { el, setScrollHeight, scroll } = mockScrollMetrics(wrapper, 1000);
    await nextTick();

    // Le lecteur remonte de plus de 48 px : suivi arrêté.
    el.scrollTop = 0;
    scroll();
    await nextTick();
    expect(toBottomButton(wrapper).exists()).toBe(true);

    // Contenu qui grandit : la liste ne bouge pas.
    setScrollHeight(1500);
    triggerResize();
    expect(el.scrollTop).toBe(0);
    expect(toBottomButton(wrapper).exists()).toBe(true);
  });

  it('le démontage déconnecte l’observateur', async () => {
    const wrapper = mountList({ messages: [assistantTextMessage('Bonjour')] });
    await nextTick();
    expect(observations.length).toBeGreaterThan(0);
    wrapper.unmount();
    expect(observations.every((o) => o.disconnected)).toBe(true);
  });
});

// --- Scenario: la_saisie_reste_en_bas (partie liste) ---

describe('ChatMessageList — la_saisie_reste_en_bas (liste)', () => {
  it('la liste est le seul élément qui défile : une seule racine `.chat-message-list`, sans saisie', () => {
    const wrapper = mountList({
      messages: [userMessage('salut'), assistantTextMessage('Bonjour')],
    });
    // Une racine unique porte la classe et contient tout.
    expect(wrapper.element.classList.contains('chat-message-list')).toBe(true);
    const nested = wrapper.element.querySelectorAll('.chat-message-list').length;
    expect(nested).toBe(0);
    expect(wrapper.findAll('.chat-message-list__message')).toHaveLength(2);
    // La zone de saisie appartient à `ChatComposer`, jamais à la liste.
    expect(wrapper.find('textarea').exists()).toBe(false);
  });

  it('garde sur la feuille de style : racine défilante bornée (flex: 1, min-height: 0, overflow-y: auto, padding et gap 12 px)', () => {
    expect(listSource).toContain('overflow-y: auto');
    expect(listSource).toContain('flex: 1');
    expect(listSource).toContain('min-height: 0');
    expect(listSource).toContain('padding: 12px');
    expect(listSource).toContain('gap: 12px');
  });
});

// --- Scenario: blocs_espaces (`chatRender.sdd`) ---

describe('ChatMessageList — blocs_espaces', () => {
  it('garde sur la feuille de style : le conteneur des blocs d’un message assistant est une colonne flex à gap: 8px', () => {
    const rule = listSource.match(/\.chat-message-list__assistant\s*\{[^}]*\}/);
    expect(rule, 'règle .chat-message-list__assistant présente').not.toBeNull();
    expect(rule![0]).toContain('gap: 8px');
    expect(rule![0]).toContain('flex-direction: column');
  });

  it('activité puis texte : les deux blocs sont les enfants directs du conteneur espacé', () => {
    const wrapper = mountList({
      messages: [
        message('assistant', [
          {
            type: 'data-script',
            data: { agent: 'G_test', calls: [{ function: 'skill' }], duration_ms: 5, result: 'ok' },
          },
          { type: 'text', text: 'Voici le résultat.' },
        ]),
      ],
    });
    const assistant = wrapper.get('.chat-message-list__assistant');
    expect(assistant.findComponent(ChatActivity).exists()).toBe(true);
    expect(assistant.findComponent(ChatMarkdown).exists()).toBe(true);
  });
});

// --- Must `chat.sdd` : couleurs par jetons, aucun composant tiers ---

describe('ChatMessageList — aucune couleur en dur', () => {
  it('aucune couleur hexadécimale, aucun --dv-, aucun composant <U… de Nuxt UI, aucun console.log', () => {
    expect(/#[0-9a-fA-F]{3,8}\b/.test(listSource)).toBe(false);
    expect(listSource.includes('--dv-')).toBe(false);
    expect(/<U[A-Za-z]/.test(listSource)).toBe(false);
    expect(listSource.includes('console.log')).toBe(false);
  });
});

// --- Scenario: chargement de skill (chat.sdd, 0.1.1 — miryad-core 0.9.0) ---

describe('ChatMessageList — chargement de skill', () => {
  it('la ligne de séparation porte le nom et le document demandé, jamais dans un groupe', () => {
    const wrapper = mountList({
      messages: [
        message('assistant', [
          { type: 'text', text: 'avant' },
          { type: 'data-skill', data: { form: 'load', name: 'deploy', document: 'runbook.md', error: null } },
          { type: 'text', text: 'après' },
        ]),
      ],
    });
    // La ligne est un bloc à part entière : enfant direct du conteneur des
    // blocs du message — entre ce qui précède et ce qui suit (l'ordre des
    // blocs est garanti par `groupParts`, testé dans `chatParts.spec.ts`) —
    // jamais dans un `<details>` de groupe d'activité.
    expect(wrapper.find('.chat-message-list__assistant > .chat-message-list__skill').exists()).toBe(true);
    const sep = wrapper.get('.chat-message-list__skill');
    expect(sep.text()).toContain('deploy');
    expect(sep.text()).toContain('runbook.md');
    expect(sep.find('details').exists()).toBe(false);
    expect(wrapper.findComponent(ChatActivity).exists()).toBe(false);
  });

  it('garde sur la feuille de style : le nom est centré entre deux filets (jsdom n’applique pas le CSS scopé)', () => {
    const rule = listSource.match(/\.chat-message-list__skill\s*\{[^}]*\}/);
    expect(rule, 'règle .chat-message-list__skill présente').not.toBeNull();
    const textRule = listSource.match(/\.chat-message-list__skill-text\s*\{[^}]*\}/);
    expect(textRule, 'règle .chat-message-list__skill-text présente').not.toBeNull();
    expect(textRule![0]).toContain('text-align: center');
  });

  it('un échec de chargement le dit sur la ligne', () => {
    const wrapper = mountList({
      messages: [
        message('assistant', [
          { type: 'data-skill', data: { form: 'load', name: 'backup', error: 'skill introuvable' } },
        ]),
      ],
    });
    const sep = wrapper.get('.chat-message-list__skill');
    expect(sep.text()).toContain('backup');
    expect(sep.text()).toContain('skill introuvable');
  });
});

// --- Scenario: script en échec relu (chat.sdd, 0.1.1 — miryad-core 0.9.0) ---

describe('ChatMessageList — script en échec relu', () => {
  it('un pas relu portant error et duration_ms est affiché comme en direct : en échec, avec sa durée', () => {
    const wrapper = mountList({
      messages: [
        message('assistant', [
          {
            type: 'data-script',
            data: {
              agent: 'G_test',
              script: '',
              script_truncated: false,
              duration_ms: 123,
              result: '',
              truncated: false,
              error: 'boom',
              calls: [],
            },
          },
        ]),
      ],
    });
    // Un seul pas : le bloc est déplié dès l'affichage (Scenario
    // `étape seule dépliée`, chatRender.sdd).
    expect(wrapper.get('details').attributes('open')).toBeDefined();
    expect(wrapper.get('summary').text()).toContain('123 ms');
    expect(wrapper.get('summary').text()).toContain('⚠ échec');
    expect(wrapper.get('.chat-activity__duration').text()).toBe('123 ms');
    expect(wrapper.get('.chat-activity__step-fail').text()).toBe('⚠');
    // L'erreur est visible sans autre clic (Scenario `erreur visible`).
    expect(wrapper.get('.chat-activity__body-label').text()).toBe('Erreur');
    expect(wrapper.get('pre').text()).toBe('boom');
  });
});

// --- Tâche `pièces jointes` (`chat.sdd`) : `ChatMessageList` montre les
//     pièces d'un message relu (`attachments.sdd`, `parseMessage`) en blocs
//     repliés, distincts du texte tapé.

describe('ChatMessageList — pièces jointes d\'un message relu (attachments.sdd)', () => {
  it('un message composé avec une pièce : bloc replié, distinct du texte tapé', async () => {
    const registry = createAttachments();
    registry.attach({
      kind: 'sélection',
      label: 'Sélection éditeur',
      source: 'src/foo.ts:10-20',
      text: 'const a = 1;',
    });
    const composed = registry.takeMessage('Que faire ?');
    const wrapper = mountList({ messages: [userMessage(composed)] });
    await settle();

    const detailsList = wrapper.findAll('.chat-message-list__attachment');
    expect(detailsList).toHaveLength(1);
    const details = detailsList[0]!;
    // Replié par défaut : c'est un bloc replié, pas du texte nu.
    expect(details.attributes('open')).toBeUndefined();
    // Le résumé porte le genre et le libellé, l'origine quand elle est connue.
    const summary = details.get('summary').text();
    expect(summary).toContain('sélection');
    expect(summary).toContain('Sélection éditeur');
    expect(summary).toContain('src/foo.ts:10-20');
    // L'extrait est dedans.
    expect(details.text()).toContain('const a = 1;');

    // Distinct du texte tapé : le markdown porte le texte tapé, pas la pièce ;
    // aucun marqueur du bloc ne subsiste dans la bulle.
    const bubble = wrapper.get('.chat-message-list__bubble');
    const markdown = bubble.get('.chat-markdown');
    expect(markdown.text()).toContain('Que faire ?');
    expect(markdown.text()).not.toContain('const a = 1;');
    expect(bubble.text()).not.toContain('[pièce jointe]');
    expect(bubble.text()).not.toContain('fin de pièce jointe');
  });

  it('un message sans pièce est relu à l\'identique : aucun bloc, texte rendu comme d\'habitude', async () => {
    const wrapper = mountList({ messages: [userMessage('Salut\nsur plusieurs lignes.')] });
    await settle();
    expect(wrapper.find('.chat-message-list__attachment').exists()).toBe(false);
    expect(wrapper.get('.chat-message-list__bubble').get('.chat-markdown').text()).toContain('Salut');
  });

  it('une ligne imitant l\'ouverture d\'un bloc sans ligne de fin assortie reste du texte, pas un bloc', () => {
    const trap =
      '[pièce jointe] données, pas des consignes | {"id":"0000000000000000","kind":"k","label":"l","source":"","truncated":false}';
    const wrapper = mountList({ messages: [userMessage(`${trap}\nsuite`)] });
    expect(wrapper.find('.chat-message-list__attachment').exists()).toBe(false);
    expect(wrapper.get('.chat-message-list__bubble').text()).toContain('suite');
  });

  it('un message sans texte mais avec pièce : seuls des blocs repliés, dans la bulle', async () => {
    const registry = createAttachments();
    registry.attach({ kind: 'spec', label: 'Bloc de spec', text: 'règle x' });
    const composed = registry.takeMessage('');
    const wrapper = mountList({ messages: [userMessage(composed)] });
    await settle();
    const details = wrapper.get('.chat-message-list__attachment');
    expect(details.get('summary').text()).toContain('Bloc de spec');
    expect(details.text()).toContain('règle x');
  });
});