import { afterEach, describe, expect, it } from 'vitest';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import type { UIMessageChunk } from 'ai';
import ChatSession, { chatHeaderTarget } from './ChatSession.vue';
import ChatMessageList from './ChatMessageList.vue';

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
    const text = () => wrapper.find('.md');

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
  // l'hôte — « 19 % » (préfixé « ~ » si estimé) et « 41,5 t/s », chacun absent
  // tant qu'il n'est pas connu ; au survol ou au focus, une info-bulle donne
  // jetons utilisés et maximum, durées totale, d'inférence et d'outils, temps
  // jusqu'au premier jeton, jetons d'entrée, de sortie et de raisonnement,
  // nombre d'inférences.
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

    // Au survol ou au focus, une info-bulle (l'indicateur est focusable)
    // donne les détails du contexte et du tour.
    const stats = target.querySelector<HTMLElement>('.chat-stats');
    expect(stats?.getAttribute('tabindex')).toBe('0');
    const tooltip = stats?.getAttribute('title') ?? '';
    expect(tooltip).toContain('12 000');
    expect(tooltip).toContain('64 000');
    expect(tooltip).toContain('estimé');
    expect(tooltip).toContain('1,2 s');
    expect(tooltip).toContain('900 ms');
    expect(tooltip).toContain('300 ms');
    expect(tooltip).toContain('120 ms');
    expect(tooltip).toContain('100 entrée');
    expect(tooltip).toContain('50 sortie');
    expect(tooltip).toContain('20 raisonnement');
    expect(tooltip).toContain('2');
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
