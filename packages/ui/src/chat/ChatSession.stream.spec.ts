import { afterEach, describe, expect, it } from 'vitest';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import type { UIMessageChunk } from 'ai';
import type { lymaille } from '@vanyline/protocol';
import ChatSession, { chatHeaderTarget } from './ChatSession.vue';
import ChatMessageList from './ChatMessageList.vue';
import { lymailleTransport, type LymailleChatPort } from './lymailleTransport';
import type { HostEventNotice, SessionStreamItem } from './sessionEventsToUIStream';

// Vrai `useChat` (contrairement à `ChatSession.spec.ts`, qui le mocke avec un
// `ref` profond et ne peut donc pas voir un défaut de rafraîchissement) :
// seuls le transport et le rendu markdown (asynchrone) sont doublés.
const mounted: VueWrapper[] = [];

afterEach(() => {
  while (mounted.length > 0) mounted.pop()!.unmount();
});

async function settle(): Promise<void> {
  await new Promise((resolve) => setTimeout(resolve, 10));
  await flushPromises();
}

describe('ChatSession — flux', () => {
  it('chaque_fragment_est_affiche', async () => {
    let controller!: ReadableStreamDefaultController<UIMessageChunk>;
    const stream = new ReadableStream<UIMessageChunk>({
      start: (c) => {
        controller = c;
      },
    });
    const wrapper = mount(ChatSession, {
      props: { conversationId: 'conv-flux' },
      global: {
        provide: {
          'vanyline.chatBackend': { loadMessages: async () => [] },
          'vanyline.chatTransport': {
            sendMessages: async () => stream,
            reconnectToStream: async () => null,
          },
        },
        stubs: { ChatMarkdown: { props: ['text'], template: '<div class="md">{{ text }}</div>' } },
      },
    });
    mounted.push(wrapper);
    await settle();

    const textarea = wrapper.get('textarea');
    await textarea.setValue('salut');
    await textarea.trigger('keydown', { key: 'Enter' });

    async function push(chunk: UIMessageChunk): Promise<void> {
      controller.enqueue(chunk);
      await settle();
    }
    const reasoning = () => wrapper.find('.chat-message-list__reasoning-text');
    // Le message utilisateur est lui aussi rendu par `ChatMarkdown`
    // (`chat.sdd`, Handles « Message de l'utilisateur » — le MÊME composant
    // que l'assistant) : le bloc de texte en flux est celui du message
    // assistant, le dernier de sa colonne.
    const text = () => wrapper.findAll('.chat-message-list__assistant .md').at(-1)!;

    await push({ type: 'start' });
    await push({ type: 'reasoning-start', id: 'r' });
    await push({ type: 'reasoning-delta', id: 'r', delta: 'je ' });
    expect(reasoning().element.textContent).toBe('je ');
    await push({ type: 'reasoning-delta', id: 'r', delta: 'pense' });
    expect(reasoning().text()).toBe('je pense');

    await push({ type: 'reasoning-end', id: 'r' });
    await push({ type: 'text-start', id: 't' });
    await push({ type: 'text-delta', id: 't', delta: 'un' });
    expect(text().text()).toBe('un');
    await push({ type: 'text-delta', id: 't', delta: ' deux' });
    expect(text().text()).toBe('un deux');

    await push({ type: 'text-end', id: 't' });
    await push({ type: 'finish' });
    controller.close();
    await settle();
  });

  // Scenario: la durée du raisonnement s'affiche (lymailleTransport.sdd,
  // 0.2.0) — bout en bout : le vrai `useChat` assemble les morceaux du
  // transport lymaille ; la durée mesurée entre le premier `reasoning_delta`
  // et le premier autre morceau du tour (2 s d'écart du premier `text_delta`)
  // voyage dans le `providerMetadata` du morceau `reasoning-end`, fusionnée
  // par l'AI SDK dans la partie `reasoning`, et le bloc dit « Raisonnement ·
  // 2,0 s ».
  it("la durée du raisonnement s'affiche (direct, bout en bout)", async () => {
    const T0 = '2026-12-11T00:00:00Z';
    const T2 = '2026-12-11T00:00:02Z';
    const events: lymaille.SessionEvent[] = [
      { session: 's1', at: T0, kind: { type: 'turn_started', turn: 1 } },
      { session: 's1', at: T0, kind: { type: 'reasoning_delta', turn: 1, text: 'je ' } },
      { session: 's1', at: T0, kind: { type: 'reasoning_delta', turn: 1, text: 'pense' } },
      { session: 's1', at: T2, kind: { type: 'text_delta', turn: 1, text: 'salut' } },
      { session: 's1', at: T2, kind: { type: 'turn_ended', turn: 1, outcome: 'valid', response: 'salut' } },
    ];
    /** Port factice : le flux d'événements est déjà complet (le tour se clôt
     *  sur son `turn_ended`) ; l'envoi est accepté sans serveur. */
    const port: LymailleChatPort = {
      sendMessage: async () => {},
      cancel: async () => {},
      openEvents: async () => ({
        [Symbol.asyncIterator]() {
          let index = 0;
          return {
            async next(): Promise<IteratorResult<SessionStreamItem>> {
              if (index < events.length) {
                return { done: false, value: { event: events[index++] } };
              }
              return { done: true, value: undefined };
            },
          };
        },
      }),
    };
    const wrapper = mount(ChatSession, {
      props: { conversationId: 'conv-duree' },
      global: {
        provide: {
          'vanyline.chatBackend': { loadMessages: async () => [] },
          'vanyline.chatTransport': lymailleTransport(port, 'conv-duree'),
        },
        stubs: { ChatMarkdown: { props: ['text'], template: '<div class="md">{{ text }}</div>' } },
      },
    });
    mounted.push(wrapper);
    await settle();

    const textarea = wrapper.get('textarea');
    await textarea.setValue('salut');
    await textarea.trigger('keydown', { key: 'Enter' });
    await settle();
    await settle();

    expect(wrapper.get('details.chat-message-list__reasoning summary').text()).toBe(
      'Raisonnement · 2,0 s',
    );
  });
});

// Statistiques de session (`chat.sdd`, Scenarios `statistiques de session`,
// `indicateur de l'en-tête de l'assistant` et `un seul titre`, tâche 0.1.1) :
// le flux porte les morceaux `data-context_usage` puis `data-turn_stats`
// (mêmes morceaux que `data-token_usage` de `sessionEventsToUIStream`).
// `ChatSession` les absorbe (rien n'est ajouté aux messages) et émet `stats` ;
// l'indicateur est téléporté dans l'emplacement d'en-tête fourni par l'hôte
// (`chatHeaderTarget`) et, sans emplacement, tient en une ligne discrète
// alignée à droite au-dessus des messages. La session ne rend aucun titre
// « Assistant » ni en-tête à elle.
describe('ChatSession — statistiques de session', () => {
  /** Morceau `data-context_usage` : used 12000 sur 64000, estimation. */
  const CONTEXT_USAGE = {
    type: 'data-context_usage',
    data: { used: 12000, max: 64000, estimated: true },
  } as unknown as UIMessageChunk;

  /** Morceau `data-turn_stats` : 41,5 jetons/s (41500 millièmes). */
  const TURN_STATS = {
    type: 'data-turn_stats',
    data: {
      elapsed_ms: 1200,
      inference_ms: 900,
      tools_ms: 300,
      steps: 2,
      prompt_tokens: 100,
      completion_tokens: 50,
      reasoning_tokens: 20,
      ttft_ms: [120],
      mean_ttft_ms: 120,
      tokens_per_second_milli: 41500,
    },
  } as unknown as UIMessageChunk;

  /** Monte une session sur un flux piloté morceau par morceau ;
   *  `extraProvides` ajoute des fournisseurs à l'application de test —
   *  l'emplacement d'en-tête `chatHeaderTarget` du Scenario
   *  `indicateur de l'en-tête de l'assistant`. */
  async function mountWithStream(extraProvides: Record<PropertyKey, unknown> = {}) {
    let controller!: ReadableStreamDefaultController<UIMessageChunk>;
    const stream = new ReadableStream<UIMessageChunk>({
      start: (c) => {
        controller = c;
      },
    });
    const wrapper = mount(ChatSession, {
      props: { conversationId: 'conv-stats' },
      global: {
        provide: {
          'vanyline.chatBackend': { loadMessages: async () => [] },
          'vanyline.chatTransport': {
            sendMessages: async () => stream,
            reconnectToStream: async () => null,
          },
          ...extraProvides,
        },
        stubs: { ChatMarkdown: { props: ['text'], template: '<div class="md">{{ text }}</div>' } },
      },
    });
    mounted.push(wrapper);
    await settle();

    async function push(chunk: UIMessageChunk): Promise<void> {
      controller.enqueue(chunk);
      await settle();
    }
    return { wrapper, push, close: () => controller.close() };
  }

  /** Dernier payload émis sur `stats`, ou `undefined`. */
  function lastStats(wrapper: VueWrapper): Record<string, unknown> | undefined {
    const emitted = wrapper.emitted('stats');
    if (emitted === undefined || emitted.length === 0) return undefined;
    return emitted.at(-1)![0] as Record<string, unknown>;
  }

  /** Clic complet sur une étiquette, comme le fait un vrai navigateur :
   *  `pointerdown` puis `click`. Le `pointerdown` préalable est ce qui dit
   *  aux bulles déjà ouvertes qu'elles sont sollicitées de l'extérieur —
   *  sans lui, la bulle fermée rendrait le focus à son propre étiquette et
   *  la bulle qui s'ouvre la refermerait (focus extérieur). */
  async function clickTag(tag: HTMLElement): Promise<void> {
    tag.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true }));
    await settle();
    tag.click();
    await settle();
  }

  // Scenario: statistiques de session (chat.sdd) — un flux portant
  // `context_usage` puis `turn_stats` : `ChatSession` émet `stats` avec
  // l'occupation du contexte et les dernières statistiques de tour, sans rien
  // ajouter aux messages ; les valeurs sont remises à zéro au changement de
  // conversation.
  it('statistiques de session', async () => {
    const { wrapper, push, close } = await mountWithStream();
    const textarea = wrapper.get('textarea');
    await textarea.setValue('salut');
    await textarea.trigger('keydown', { key: 'Enter' });

    await push({ type: 'start' });
    expect(wrapper.emitted('stats')).toBeUndefined();

    await push(CONTEXT_USAGE);
    expect(lastStats(wrapper)).toEqual({
      contextUsage: { used: 12000, max: 64000, estimated: true },
      turnStats: null,
    });

    await push(TURN_STATS);
    expect(lastStats(wrapper)).toEqual({
      contextUsage: { used: 12000, max: 64000, estimated: true },
      turnStats: {
        elapsedMs: 1200,
        inferenceMs: 900,
        toolsMs: 300,
        steps: 2,
        promptTokens: 100,
        completionTokens: 50,
        reasoningTokens: 20,
        ttftMs: 120,
        tokensPerSecondMilli: 41500,
      },
    });

    // Rien n'est ajouté aux messages : aucun morceau de statistique n'est
    // devenu partie d'un message — le tour ne porte que les textes.
    await push({ type: 'text-start', id: 't' });
    await push({ type: 'text-delta', id: 't', delta: 'un' });
    await push({ type: 'text-end', id: 't' });
    await push({ type: 'finish' });
    close();
    await settle();
    const messages = wrapper.findComponent(ChatMessageList).props('messages') as Array<{
      parts?: Array<{ type?: string }>;
    }>;
    const partTypes = messages.flatMap((m) => (m.parts ?? []).map((p) => p.type));
    expect(partTypes).toEqual(['text', 'text']);
    expect(wrapper.get('.chat-message-list').text()).toContain('un');

    // Les valeurs d'une autre conversation sont remises à zéro au changement
    // de conversation.
    await wrapper.setProps({ conversationId: 'conv-autre' });
    await settle();
    expect(lastStats(wrapper)).toEqual({ contextUsage: null, turnStats: null });
  });

  // Scenario: indicateur de l'en-tête de l'assistant (chat.sdd) — l'hôte
  // fournit par `provide` (clé exportée `chatHeaderTarget`, un élément) un
  // emplacement d'en-tête : l'indicateur y est téléporté, à côté du titre de
  // l'hôte — « ~ 19 % » (estimé) et « 41,5 t/s », chacun absent tant qu'il
  // n'est pas connu. Ce sont deux étiquettes-boutons (le détail vit dans leur
  // bulle, Scenario `détail d'une étiquette de statistiques`) : aucune
  // info-bulle native (`title`) n'est rendue.
  it("indicateur de l'en-tête de l'assistant", async () => {
    // L'emplacement de l'hôte : un élément situé juste après son titre.
    const hostTitle = document.createElement('span');
    hostTitle.textContent = 'Assistant';
    const target = document.createElement('div');
    target.className = 'host-header';
    target.append(hostTitle);

    const { wrapper, push } = await mountWithStream({ [chatHeaderTarget]: target });

    // Sans statistique, rien n'est rendu dans l'emplacement.
    expect(target.querySelector('.chat-stats')).toBeNull();

    const textarea = wrapper.get('textarea');
    await textarea.setValue('salut');
    await textarea.trigger('keydown', { key: 'Enter' });
    await push({ type: 'start' });

    // Occupation du contexte connue seule : « ~ 19 % » (estimé), téléporté
    // DANS l'emplacement de l'hôte ; la vitesse est absente tant qu'elle n'est
    // pas connue.
    await push(CONTEXT_USAGE);
    expect(target.querySelector('.chat-stats__usage')?.textContent).toBe('~ 19 %');
    expect(target.querySelector('.chat-stats__speed')).toBeNull();
    // La session ne rend ni indicateur ni en-tête en place (Scenario
    // `un seul titre`).
    expect(wrapper.find('.chat-stats').exists()).toBe(false);
    expect(wrapper.find('header').exists()).toBe(false);

    // Statistiques de tour connues : « 41,5 t/s » à côté.
    await push(TURN_STATS);
    expect(target.querySelector('.chat-stats__usage')?.textContent).toBe('~ 19 %');
    expect(target.querySelector('.chat-stats__speed')?.textContent).toBe('41,5 t/s');

    // Les deux étiquettes sont des boutons (nom accessible natif, activation
    // au clavier par Entrée / Espace) et portent AUCUNE info-bulle native
    // (`title`) — le détail vit dans la bulle du Scenario suivant.
    const stats = target.querySelector<HTMLElement>('.chat-stats');
    expect(stats?.getAttribute('title')).toBeNull();
    const usageTag = target.querySelector('.chat-stats__usage');
    const speedTag = target.querySelector('.chat-stats__speed');
    expect(usageTag?.tagName).toBe('BUTTON');
    expect(speedTag?.tagName).toBe('BUTTON');
    expect(usageTag?.getAttribute('title')).toBeNull();
    expect(speedTag?.getAttribute('title')).toBeNull();
  });

  // Scenario: détail d'une étiquette de statistiques (chat.sdd) — un clic sur
  // une étiquette (ou Entrée / Espace au clavier : ce sont des boutons) ouvre
  // sous elle une bulle qui RESTE ouverte, texte sélectionnable, jusqu'à un
  // nouveau clic sur l'étiquette, un clic ailleurs ou Échap ; une seule à la
  // fois. « % » : jetons utilisés et maximum, mention « estimé » ; « t/s » :
  // débit, durées totale, d'inférence et d'outils, temps jusqu'au premier
  // jeton, jetons d'entrée, de sortie et de raisonnement, nombre d'inférences.
  // Les valeurs suivent le flux bulle ouverte.
  it("détail d'une étiquette de statistiques", async () => {
    // L'emplacement de l'hôte est attaché au DOM : la bulle est positionnée
    // par floating-ui par rapport à l'étiquette.
    const target = document.createElement('div');
    target.className = 'host-header';
    document.body.append(target);

    const { wrapper, push } = await mountWithStream({ [chatHeaderTarget]: target });
    const textarea = wrapper.get('textarea');
    await textarea.setValue('salut');
    await textarea.trigger('keydown', { key: 'Enter' });
    await push({ type: 'start' });
    await push(CONTEXT_USAGE);
    await push(TURN_STATS);

    const usageTag = target.querySelector<HTMLElement>('.chat-stats__usage')!;
    const speedTag = target.querySelector<HTMLElement>('.chat-stats__speed')!;
    const bubbles = (): NodeListOf<Element> =>
      document.body.querySelectorAll('[role="dialog"]');

    try {
      // Clic sur l'étiquette « % » : la bulle s'ouvre sous elle — jetons
      // utilisés et maximum, mention « estimé » — et RESTE ouverte (un rendu
      // de plus ne la referme pas).
      await clickTag(usageTag);
      await settle();
      expect(bubbles()).toHaveLength(1);
      expect(bubbles()[0]!.textContent).toContain('12 000');
      expect(bubbles()[0]!.textContent).toContain('64 000');
      expect(bubbles()[0]!.textContent).toContain('Estimé');
      await settle();
      expect(bubbles()).toHaveLength(1);

      // Les valeurs suivent le flux bulle ouverte : un nouveau contexte
      // remplace les valeurs de la bulle ET de l'étiquette.
      await push({
        type: 'data-context_usage',
        data: { used: 32000, max: 64000, estimated: false },
      } as unknown as UIMessageChunk);
      expect(usageTag.textContent).toBe('50 %');
      expect(bubbles()[0]!.textContent).toContain('32 000');

      // Une seule à la fois : clic sur l'étiquette « t/s » — la bulle
      // précédente se ferme, la nouvelle porte débit, durées totale,
      // d'inférence et d'outils, temps jusqu'au premier jeton, jetons
      // d'entrée, de sortie et de raisonnement, nombre d'inférences.
      await clickTag(speedTag);
      expect(bubbles()).toHaveLength(1);
      const speedText = bubbles()[0]!.textContent ?? '';
      expect(speedText).toContain('Débit : 41,5 t/s');
      expect(speedText).toContain('Durée : 1,2 s');
      expect(speedText).toContain('Inférence : 900 ms');
      expect(speedText).toContain('Outils : 300 ms');
      expect(speedText).toContain('Premier jeton : 120 ms');
      expect(speedText).toContain("Jetons d'entrée : 100");
      expect(speedText).toContain('Jetons de sortie : 50');
      expect(speedText).toContain('Jetons de raisonnement : 20');
      expect(speedText).toContain('Inférences : 2');

      // Un nouveau clic sur l'étiquette referme sa bulle.
      speedTag.click();
      await settle();
      expect(bubbles()).toHaveLength(0);

      // Un clic ailleurs referme la bulle.
      speedTag.click();
      await settle();
      expect(bubbles()).toHaveLength(1);
      document.body.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true }));
      await settle();
      expect(bubbles()).toHaveLength(0);

      // Échap referme la bulle.
      speedTag.click();
      await settle();
      expect(bubbles()).toHaveLength(1);
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
      await settle();
      expect(bubbles()).toHaveLength(0);
    } finally {
      target.remove();
    }
  });

  // Scenario: barre modèle / outils (chat.sdd) — la bulle « t/s » présente
  // la part du temps modèle à gauche en `--err` et celle des outils à droite
  // en `--ok`, proportionnellement à leur somme. Une part non nulle conserve
  // au moins 2 px ; une légende donne les deux durées. Deux durées nulles ne
  // produisent aucune barre.
  it('barre modèle / outils', async () => {
    const target = document.createElement('div');
    document.body.append(target);

    const statsChunk = (inferenceMs: number, toolsMs: number): UIMessageChunk =>
      ({
        type: 'data-turn_stats',
        data: {
          tokens_per_second_milli: 41500,
          inference_ms: inferenceMs,
          tools_ms: toolsMs,
        },
      }) as unknown as UIMessageChunk;

    try {
      const { wrapper, push } = await mountWithStream({ [chatHeaderTarget]: target });
      const textarea = wrapper.get('textarea');
      await textarea.setValue('salut');
      await textarea.trigger('keydown', { key: 'Enter' });
      await push({ type: 'start' });
      await push(statsChunk(36800, 83));

      const speedTag = target.querySelector<HTMLElement>('.chat-stats__speed')!;
      await clickTag(speedTag);
      const bubble = (): HTMLElement | null =>
        document.body.querySelector<HTMLElement>('.chat-stats-popover');

      expect(bubble()).not.toBeNull();
      const bar = bubble()!.querySelector<HTMLElement>('.chat-stats-popover__time-bar');
      expect(bar).not.toBeNull();
      const model = bar!.querySelector<HTMLElement>('.chat-stats-popover__time-model');
      const tools = bar!.querySelector<HTMLElement>('.chat-stats-popover__time-tools');
      expect(model).not.toBeNull();
      expect(tools).not.toBeNull();

      // Le modèle est à gauche en rouge, les outils à droite en vert ; leurs
      // facteurs de croissance sont leurs parts de la somme des durées.
      expect(bar!.children[0]).toBe(model);
      expect(bar!.children[1]).toBe(tools);
      expect(model!.getAttribute('style')).toContain('var(--err)');
      expect(tools!.getAttribute('style')).toContain('var(--ok)');
      expect(Number(model!.style.flexGrow)).toBeCloseTo(36800 / (36800 + 83), 8);
      expect(Number(tools!.style.flexGrow)).toBeCloseTo(83 / (36800 + 83), 8);
      // La part outils est infime mais non nulle : elle reste visible.
      expect(model!.style.minWidth).toBe('2px');
      expect(tools!.style.minWidth).toBe('2px');

      // La légende donne les deux durées, avec le formatage existant.
      expect(bubble()!.textContent).toContain('Modèle : 36,8 s');
      expect(bubble()!.textContent).toContain('Outils : 83 ms');

      // Deux durées nulles : la barre disparaît, y compris bulle ouverte.
      await push(statsChunk(0, 0));
      expect(bubble()!.querySelector('.chat-stats-popover__time-bar')).toBeNull();
    } finally {
      target.remove();
    }
  });

  // Scenario: un seul titre (chat.sdd) — `ChatSession` avec ou sans emplacement
  // fourni ne rend AUCUN titre « Assistant » ni en-tête à lui ; sans
  // emplacement, l'indicateur tient en une ligne discrète alignée à droite
  // au-dessus des messages ; sans statistique, rien n'est rendu.
  it('un seul titre', async () => {
    // Sans emplacement fourni.
    const { wrapper, push } = await mountWithStream();

    // Aucun titre « Assistant », aucun en-tête à lui.
    expect(wrapper.find('.chat-head').exists()).toBe(false);
    expect(wrapper.find('header').exists()).toBe(false);
    expect(wrapper.text()).not.toContain('Assistant');
    // Sans statistique, rien n'est rendu.
    expect(wrapper.find('.chat-stats').exists()).toBe(false);

    const textarea = wrapper.get('textarea');
    await textarea.setValue('salut');
    await textarea.trigger('keydown', { key: 'Enter' });
    await push({ type: 'start' });
    await push(CONTEXT_USAGE);

    // L'indicateur tient en une ligne (variante pleine largeur alignée à
    // droite) au-dessus des messages.
    const stats = wrapper.get('.chat-stats');
    expect(stats.classes()).toContain('chat-stats--line');
    const list = wrapper.get('.chat-message-list');
    expect(
      stats.element.compareDocumentPosition(list.element) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).not.toBe(0);
    // Toujours aucun titre « Assistant » de la session.
    expect(wrapper.text()).not.toContain('Assistant');
  });
});

// Scenario: quitter_le_chat_n_annule_pas_le_tour (chat.sdd) — quitter le chat
// (démontage du composant de session : navigation, dont une ouverture
// demandée par l'agent, ou changement de conversation) N'ANNULE PAS le tour en
// cours : `port.cancel` n'est pas appelé et le flux continue d'être consommé
// — un événement d'hôte reçu après le démontage est encore transmis. Seul
// « Arrêter » annule un tour (défaut vu le 2026-12-25 : `G_ui::open` annulait
// le tour qui le demandait). Vrai `lymailleTransport` sur un port ouvert et
// pilotable : le transport doublé des autres tests de ce fichier ne peut pas
// voir cette chaîne (démontage → `stop()` → abort → `port.cancel`).
describe('ChatSession — quitter le chat (quitter_le_chat_n_annule_pas_le_tour)', () => {
  /** Flux d'événements de session ouvert et pilotable : `push` livre un
   *  événement (mis en file si l'abonnement n'écoute pas encore), `close`
   *  referme l'abonnement. Comme le serveur, le flux ne se clôture jamais de
   *  lui-même : il reste ouvert tant que l'abonnement n'est pas abandonné. */
  function controllableSessionStream() {
    const queue: SessionStreamItem[] = [];
    const waiters: Array<(result: IteratorResult<SessionStreamItem>) => void> = [];
    let closed = false;
    const deliver = (item: SessionStreamItem): void => {
      const wait = waiters.shift();
      if (wait !== undefined) wait({ done: false, value: item });
      else queue.push(item);
    };
    const closeAll = (): void => {
      closed = true;
      while (waiters.length > 0) waiters.shift()!({ done: true, value: undefined });
    };
    return {
      push(kind: lymaille.SessionEventKind): void {
        deliver({
          event: { session: 'conv-1', at: '2026-12-25T00:00:00Z', kind },
        });
      },
      close: closeAll,
      iterable: {
        [Symbol.asyncIterator]() {
          return {
            next(): Promise<IteratorResult<SessionStreamItem>> {
              if (queue.length > 0) {
                return Promise.resolve({ done: false, value: queue.shift()! });
              }
              if (closed) return Promise.resolve({ done: true, value: undefined });
              return new Promise((resolve) => {
                waiters.push((result) => {
                  if (result.done) closed = true;
                  resolve(result);
                });
              });
            },
            return(): Promise<IteratorResult<SessionStreamItem>> {
              // Abandon de l'abonnement (fermeture du flux) : plus rien à venir.
              closeAll();
              return Promise.resolve({ done: true, value: undefined });
            },
          };
        },
      },
    };
  }

  /** Monte une session sur le VRAI `lymailleTransport` d'un port pilotable :
   *  `cancelled` reçoit les identifiants annulés, `hostEvents` les événements
   *  d'hôte transmis, `stream` le flux d'événements de session. */
  function mountWithOpenPort() {
    const stream = controllableSessionStream();
    const cancelled: string[] = [];
    const hostEvents: HostEventNotice[] = [];
    const port: LymailleChatPort = {
      sendMessage: async () => {},
      cancel: async (id) => {
        cancelled.push(id);
      },
      openEvents: (_id, signal) => {
        // Le signal dado abandonne l'abonnement quand l'appelant annule.
        signal.addEventListener('abort', () => stream.close(), { once: true });
        return Promise.resolve(stream.iterable);
      },
    };
    const transport = lymailleTransport(port, 'conv-1', {
      onHostEvent: (host) => {
        hostEvents.push(host);
      },
    });
    const wrapper = mount(ChatSession, {
      props: { conversationId: 'conv-1' },
      global: {
        provide: {
          'vanyline.chatBackend': { loadMessages: async () => [] },
          'vanyline.chatTransport': transport,
        },
        stubs: { ChatMarkdown: { props: ['text'], template: '<div class="md">{{ text }}</div>' } },
      },
    });
    mounted.push(wrapper);
    return { wrapper, stream, cancelled, hostEvents };
  }

  /** Ouvre un tour en cours : envoi depuis la saisie puis `turn_started`. */
  async function startTurn(wrapper: VueWrapper, stream: ReturnType<typeof controllableSessionStream>) {
    const textarea = wrapper.get('textarea');
    await textarea.setValue('salut');
    await textarea.trigger('keydown', { key: 'Enter' });
    await settle();
    stream.push({ type: 'turn_started', turn: 1 });
    await settle();
  }

  it("le démontage n'annule pas le tour en cours et le flux continue d'être consommé", async () => {
    const { wrapper, stream, cancelled, hostEvents } = mountWithOpenPort();
    await settle();
    await startTurn(wrapper, stream);

    // When : le composant de session est démonté (navigation, ouverture
    // demandée par l'agent, changement de conversation).
    wrapper.unmount();

    // Then : `port.cancel` n'est pas appelé…
    expect(cancelled).toEqual([]);

    // …et le flux continue d'être consommé : un événement d'hôte reçu après
    // le démontage est encore transmis.
    stream.push({ type: 'host', kind: 'open_request', payload: { id: 'req-1' } });
    await settle();
    expect(hostEvents).toEqual([{ kind: 'open_request', payload: { id: 'req-1' } }]);
    expect(cancelled).toEqual([]);
  });

  it('« Arrêter » annule le tour en cours', async () => {
    const { wrapper, stream, cancelled } = mountWithOpenPort();
    await settle();
    await startTurn(wrapper, stream);

    // When : « Arrêter » (bouton du composer pendant le tour).
    const stopButton = wrapper.get('button[aria-label="Arrêter"]');
    await stopButton.trigger('click');
    await settle();

    // Then : le tour est annulé côté serveur — seul ce chemin annule.
    expect(cancelled).toEqual(['conv-1']);
  });
});
