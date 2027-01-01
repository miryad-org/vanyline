import { afterEach, describe, expect, it, vi } from 'vitest';
import { mount, type VueWrapper } from '@vue/test-utils';
import { nextTick } from 'vue';
import type { UIMessage } from 'ai';
import ChatSubagentCard, { subSessionLoaderKey } from './ChatSubagentCard.vue';
import ChatMessageList from './ChatMessageList.vue';
import ChatNotice from './ChatNotice.vue';
import cardSource from './ChatSubagentCard.vue?raw';

/** Contrats testés : `chatRender.sdd` — Scenario `carte de sous-agent`
 *  (tâche 0.2.0) : une carte HORS du bloc d'activité montre le nom de
 *  l'agent, son état (« en cours », « terminé », « annulé », « échec »,
 *  « interrompu », « lancé en arrière-plan ») et, terminé, sa durée ; avec un
 *  chargeur de
 *  sous-conversation fourni par l'hôte (injection sous la clé exportée
 *  `subSessionLoaderKey` — l'UI ne connaît aucune URL), « Voir la
 *  conversation » l'ouvre en LECTURE seule ; un chargement en échec affiche
 *  une notice ; sans chargeur, pas de bouton. */

const mounted: VueWrapper[] = [];

afterEach(() => {
  while (mounted.length > 0) mounted.pop()!.unmount();
  document.body.innerHTML = '';
});

/** Propos de la carte, tels que produits par `groupParts` (`chatParts.ts`). */
type CardProps = {
  run: string;
  session: string;
  agent: string;
  state: string;
  durationMs: number | null;
};

/** Chargeur de sous-conversation : même type que la clé exportée. */
type SubSessionLoader = (session: string) => Promise<UIMessage[]>;

function mountCard(
  over: Partial<CardProps> = {},
  loader?: SubSessionLoader,
): VueWrapper {
  const wrapper = mount(ChatSubagentCard, {
    props: {
      run: 'r1',
      session: 's1',
      agent: 'sous-agent',
      state: 'running',
      durationMs: null,
      ...over,
    },
    ...(loader === undefined
      ? {}
      : { global: { provide: { [subSessionLoaderKey]: loader } } }),
  });
  mounted.push(wrapper);
  return wrapper;
}

/** Le composant `Markdown` (@comark/vue) a un setup async : sous `<Suspense>`
 *  il ne rend qu'après des macrotâches — même attente que
 *  `ChatMessageList.spec.ts`. */
async function settle(): Promise<void> {
  for (let i = 0; i < 5; i += 1) {
    await new Promise((r) => setTimeout(r, 20));
    await nextTick();
  }
}

function subMessage(id: string, role: 'user' | 'assistant', parts: unknown[]): UIMessage {
  return { id, role, parts: parts as UIMessage['parts'] };
}

/** Sous-conversation factice : la seconde partie contient une partie
 *  inconnue — la carte doit la sauter (rendu défensif, comme `chatParts.ts`). */
const SUB_MESSAGES: UIMessage[] = [
  subMessage('s-m1', 'user', [{ type: 'text', text: 'première question' }]),
  subMessage('s-m2', 'assistant', [
    { type: 'text', text: 'réponse' },
    { type: 'data-inconnue', data: { bruit: true } },
    { type: 'text', text: 'finale' },
  ]),
];

describe('ChatSubagentCard — carte de sous-agent (Scenario `carte de sous-agent`)', () => {
  it.each([
    ['running', 'en cours'],
    ['valid', 'terminé'],
    ['cancelled', 'annulé'],
    ['failed', 'échec'],
    ['interrupted', 'interrompu'],
    // Tour fini sans `run_ended` (lymailleTransport.sdd, Scenario
    // « un sous-agent détaché quand le tour finit ») : la carte ne dit plus
    // qu'il tourne — « lancé en arrière-plan ».
    ['detached', 'lancé en arrière-plan'],
    // État inconnu : le brut est affiché, jamais inventé.
    ['etat-inconnu', 'etat-inconnu'],
  ])('état %s → « %s »', (state, label) => {
    const wrapper = mountCard({ state });
    expect(wrapper.get('.chat-subagent-card__state').text()).toBe(label);
    // Le nom de l'agent est montré.
    expect(wrapper.text()).toContain('sous-agent');
  });

  it('terminé avec une durée connue : « 12,0 s » (format à virgule au-delà de 1000 ms)', () => {
    const wrapper = mountCard({ state: 'valid', durationMs: 12000 });
    expect(wrapper.get('.chat-subagent-card__duration').text()).toBe('12,0 s');
  });

  it('durée sous 1000 ms : « 350 ms »', () => {
    const wrapper = mountCard({ state: 'valid', durationMs: 350 });
    expect(wrapper.get('.chat-subagent-card__duration').text()).toBe('350 ms');
  });

  it('en cours : aucune durée, même connue', () => {
    const wrapper = mountCard({ state: 'running', durationMs: 12000 });
    expect(wrapper.find('.chat-subagent-card__duration').exists()).toBe(false);
  });

  it('durée inconnue (null) : aucune durée', () => {
    const wrapper = mountCard({ state: 'valid', durationMs: null });
    expect(wrapper.find('.chat-subagent-card__duration').exists()).toBe(false);
  });
});

describe('ChatSubagentCard — « Voir la conversation » (Scenario `carte de sous-agent`)', () => {
  it('sans chargeur fourni par l\'hôte : pas de bouton', () => {
    const wrapper = mountCard({ state: 'valid', durationMs: 120 });
    expect(wrapper.find('button').exists()).toBe(false);
    expect(wrapper.text()).not.toContain('Voir la conversation');
  });

  it('avec un chargeur : le bouton ouvre la sous-conversation en LECTURE seule ; un run FINI n\'est chargée qu\'une fois', async () => {
    const loader = vi.fn(async () => SUB_MESSAGES);
    // Run fini : la conversation est chargée UNE seule fois (cache) — un run
    // `running`/`detached` est rechargé à chaque réouverture (test dédié plus
    // bas, Scenario `carte de sous-agent`, dernier `And`).
    const wrapper = mountCard({ state: 'valid', durationMs: 120 }, loader);
    const button = wrapper.get('button');
    expect(button.text()).toBe('Voir la conversation');
    expect(button.attributes('aria-expanded')).toBe('false');
    expect(wrapper.findComponent(ChatMessageList).exists()).toBe(false);

    await button.trigger('click');
    expect(button.attributes('aria-expanded')).toBe('true');
    expect(loader).toHaveBeenCalledTimes(1);
    expect(loader).toHaveBeenCalledWith('s1');

    // Markdown asynchrone sous `Suspense` : attente des macrotâches.
    await settle();
    expect(wrapper.text()).toContain('première question');
    // Les parties texte sont rendues ; la partie inconnue est sautée, pas
    // rendue ni affichée comme bruit.
    expect(wrapper.text()).toContain('réponse');
    expect(wrapper.text()).toContain('finale');
    expect(wrapper.text()).not.toContain('bruit');
    expect(wrapper.text()).not.toContain('data-inconnue');

    // LECTURE seule : aucune saisie dans la carte ouverte.
    expect(wrapper.find('textarea').exists()).toBe(false);
    expect(wrapper.find('input').exists()).toBe(false);
    expect(wrapper.find('[contenteditable]').exists()).toBe(false);

    // Replier puis rouvrir : la sous-conversation est conservée, le chargeur
    // n'est rappelé qu'une seule fois (cache — run fini).
    await button.trigger('click');
    expect(button.attributes('aria-expanded')).toBe('false');
    await button.trigger('click');
    expect(button.attributes('aria-expanded')).toBe('true');
    expect(loader).toHaveBeenCalledTimes(1);
  });

  it('chargement en échec : une notice d\'erreur, jamais l\'erreur brute (elle peut fuir une URL)', async () => {
    const loader = vi.fn(async () => {
      throw new Error('boom http://interne/session');
    });
    const wrapper = mountCard({}, loader);
    await wrapper.get('button').trigger('click');
    await settle();

    const notice = wrapper.findComponent(ChatNotice);
    expect(notice.exists()).toBe(true);
    expect(notice.props('kind')).toBe('err');
    expect(notice.props('text')).toBe('Impossible de charger la sous-conversation');
    expect(wrapper.text()).not.toContain('boom');
    expect(wrapper.text()).not.toContain('http://interne');
  });
});

describe('ChatSubagentCard — « comme le chat » (Scenario `carte de sous-agent`, `And`)', () => {
  it('les messages chargés sont rendus par ChatMessageList, en status « ready »', async () => {
    const loader = vi.fn(async () => SUB_MESSAGES);
    const wrapper = mountCard({ state: 'valid', durationMs: 120 }, loader);
    await wrapper.get('button').trigger('click');
    await settle();

    // Le rendu des messages passe par `ChatMessageList` — scripts, outils,
    // raisonnement et notices compris (son propre contrat, `chat.sdd`) : la
    // carte ne rend plus les messages elle-même.
    const list = wrapper.findComponent(ChatMessageList);
    expect(list.exists()).toBe(true);
    expect(list.props('status')).toBe('ready');
    expect(list.props('messages')).toEqual(SUB_MESSAGES);

    // La demande est distinguée de la réponse : rendu par la liste (bulle
    // utilisateur / bloc assistant), pas par des textes empilés.
    expect(wrapper.text()).toContain('première question');
    expect(wrapper.text()).toContain('réponse');
    // Rendu défensif : la partie inconnue est sautée, jamais rendue comme
    // bruit (contracté par `ChatMessageList`/`groupParts`).
    expect(wrapper.text()).not.toContain('bruit');
    expect(wrapper.text()).not.toContain('data-inconnue');
  });

  it('la conversation est rendue dans un cadre de hauteur bornée qui défile (garde sur la source)', () => {
    // jsdom ne calcule pas les feuilles de style : la garde porte sur la
    // source — le gabarit pose un cadre autour de la liste et sa règle CSS
    // borne la hauteur (`max-height`) avec défilement (`overflow-y: auto`).
    expect(cardSource).toContain('chat-subagent-card__conversation-frame');
    const rule = /\.chat-subagent-card__conversation-frame\s*\{[^}]*\}/.exec(cardSource);
    expect(rule, 'règle CSS du cadre absente de ChatSubagentCard.vue').not.toBeNull();
    expect(rule![0]).toMatch(/max-height\s*:/);
    expect(rule![0]).toMatch(/overflow-y\s*:\s*auto/);
  });
});

describe('ChatSubagentCard — rechargement à la réouverture (Scenario `carte de sous-agent`, `And`)', () => {
  it('run « running » : la conversation est rechargée à chaque réouverture', async () => {
    const loader = vi.fn(async () => SUB_MESSAGES);
    const wrapper = mountCard({ state: 'running' }, loader);
    const button = wrapper.get('button');

    await button.trigger('click'); // ouverture → chargement 1
    await settle();
    await button.trigger('click'); // repli
    await button.trigger('click'); // réouverture → rechargement
    await settle();

    expect(loader).toHaveBeenCalledTimes(2);
  });

  it('run « detached » : la conversation est rechargée à chaque réouverture', async () => {
    const loader = vi.fn(async () => SUB_MESSAGES);
    const wrapper = mountCard({ state: 'detached' }, loader);
    const button = wrapper.get('button');

    await button.trigger('click');
    await settle();
    await button.trigger('click');
    await button.trigger('click');
    await settle();

    expect(loader).toHaveBeenCalledTimes(2);
  });

  it('ouverte pendant le run puis rouverte après sa fin : la conversation est RELUE — seul un chargement fait run fini est gardé', async () => {
    // Deux lots distincts : la relecture doit afficher le SECOND, jamais le
    // chargement fait pendant le run.
    const pendantLeRun: UIMessage[] = [
      subMessage('s-m1', 'user', [{ type: 'text', text: 'première question' }]),
    ];
    const apresLaFin: UIMessage[] = [
      subMessage('s-m1', 'user', [{ type: 'text', text: 'première question' }]),
      subMessage('s-m2', 'assistant', [{ type: 'text', text: 'réponse du run fini' }]),
    ];
    let appel = 0;
    const loader = vi.fn(async () => {
      appel += 1;
      return appel === 1 ? pendantLeRun : apresLaFin;
    });
    const wrapper = mountCard({ state: 'running' }, loader);
    const button = wrapper.get('button');

    // Ouverture PENDANT le run : chargement — jamais gardé (Scenario
    // `carte de sous-agent`, dernier `And` : « seul un chargement fait run
    // fini est gardé »).
    await button.trigger('click');
    await settle();
    await button.trigger('click'); // repli
    expect(loader).toHaveBeenCalledTimes(1);

    // Le run se termine ENTRE les deux ouvertures.
    await wrapper.setProps({ state: 'valid', durationMs: 120 });

    // Réouverture après la fin : ouverte pendant le run puis rouverte après
    // sa fin, la conversation est RELUE — le chargement fait pendant le run
    // n'est pas le cache ; le second lot s'affiche.
    await button.trigger('click');
    await settle();
    expect(loader).toHaveBeenCalledTimes(2);
    expect(wrapper.text()).toContain('réponse du run fini');

    // Le chargement venant d'être fait run fini EST gardé : repli puis
    // réouverture, pas de rechargement.
    await button.trigger('click');
    await button.trigger('click');
    await settle();
    expect(loader).toHaveBeenCalledTimes(2);
  });

  it('run fini (« valid ») : chargée une seule fois malgré les réouvertures', async () => {
    const loader = vi.fn(async () => SUB_MESSAGES);
    const wrapper = mountCard({ state: 'valid', durationMs: 120 }, loader);
    const button = wrapper.get('button');

    await button.trigger('click');
    await settle();
    await button.trigger('click');
    await button.trigger('click');
    await settle();

    expect(loader).toHaveBeenCalledTimes(1);
  });

  it('après un échec de chargement, rouvrir réessaie', async () => {
    let attempt = 0;
    const loader = vi.fn(async () => {
      attempt += 1;
      if (attempt === 1) throw new Error('boom http://interne/session');
      return SUB_MESSAGES;
    });
    const wrapper = mountCard({ state: 'valid', durationMs: 120 }, loader);
    const button = wrapper.get('button');

    await button.trigger('click');
    await settle();
    expect(wrapper.findComponent(ChatNotice).exists()).toBe(true);

    // Réouverture : la tentative est rejouée (le cache ne bloque JAMAIS après
    // un échec — Scenario `carte de sous-agent`, dernier `And`).
    await button.trigger('click');
    await button.trigger('click');
    await settle();

    expect(loader).toHaveBeenCalledTimes(2);
    expect(wrapper.findComponent(ChatNotice).exists()).toBe(false);
    expect(wrapper.text()).toContain('première question');
  });
});

describe('ChatSubagentCard — carte de sous-agent sans état connu', () => {
  it('aucun libellé d\'état', () => {
    const loader = vi.fn(async () => SUB_MESSAGES);
    const wrapper = mountCard({ state: '' }, loader);

    expect(wrapper.find('.chat-subagent-card__state').exists()).toBe(false);
  });

  it('la conversation est rechargée à chaque réouverture', async () => {
    const loader = vi.fn(async () => SUB_MESSAGES);
    const wrapper = mountCard({ state: '' }, loader);
    const button = wrapper.get('button');

    await button.trigger('click');
    await settle();
    await button.trigger('click');
    await button.trigger('click');
    await settle();

    expect(loader).toHaveBeenCalledTimes(2);
  });
});

/** Contrats testés ci-dessous : `chatRender.sdd` — Must `Sous-agent en direct`
 *  (0.2.0) et Scenario `suivre un sous-agent en cours` : tant que la carte est
 *  sans état final (en cours) et sa conversation ouverte, le chargeur est
 *  rappelé toutes les 3 s, UNE lecture à la fois ; les messages affichés sont
 *  remplacés sans replier les parties ouvertes par l'utilisateur ; la relecture
 *  s'arrête quand la conversation est fermée, la carte démontée, ou après une
 *  dernière lecture à l'arrivée de l'état final ; un échec garde le dernier
 *  contenu et l'essai suivant a lieu. */
describe('ChatSubagentCard — suivre un sous-agent en cours (Scenario `suivre un sous-agent en cours`, Must `Sous-agent en direct`)', () => {
  /** Vide les macrotâches et microtasks sous FAUX timers : le rendu markdown
   *  asynchrone de `@comark/vue` n'avance qu'avec elles (même attente que
   *  `SshKeySection.spec.ts`). */
  async function flushFake(): Promise<void> {
    for (let i = 0; i < 8; i += 1) await vi.advanceTimersByTimeAsync(0);
  }

  afterEach(() => {
    vi.useRealTimers();
  });

  it('Scenario `suivre un sous-agent en cours` : rappel toutes les 3 s, le second message apparaît, une dernière lecture à l\'état final, puis plus aucune', async () => {
    vi.useFakeTimers();
    const unMessage: UIMessage[] = [
      subMessage('s-m1', 'user', [{ type: 'text', text: 'première question' }]),
    ];
    const deuxMessages: UIMessage[] = [
      ...unMessage,
      subMessage('s-m2', 'assistant', [{ type: 'text', text: 'réponse du sous-agent' }]),
    ];
    let appel = 0;
    const loader = vi.fn(async () => {
      appel += 1;
      return appel === 1 ? unMessage : deuxMessages;
    });
    const wrapper = mountCard({ state: 'running' }, loader);

    // Ouverture de la conversation : première lecture.
    await wrapper.get('button').trigger('click');
    await flushFake();
    expect(loader).toHaveBeenCalledTimes(1);
    expect(loader).toHaveBeenCalledWith('s1');
    expect(wrapper.text()).toContain('première question');

    // 3 s passent : le chargeur est rappelé — le second message apparaît.
    await vi.advanceTimersByTimeAsync(3000);
    expect(loader).toHaveBeenCalledTimes(2);
    await flushFake();
    expect(wrapper.text()).toContain('réponse du sous-agent');

    // La carte reçoit son état final : une DERNIÈRE lecture a lieu.
    await wrapper.setProps({ state: 'valid', durationMs: 5000 });
    await flushFake();
    expect(loader).toHaveBeenCalledTimes(3);

    // … puis plus aucune.
    await vi.advanceTimersByTimeAsync(10_000);
    expect(loader).toHaveBeenCalledTimes(3);
  });

  it('pas de relecture tant que la conversation est fermée ; elle s\'arrête à la fermeture', async () => {
    vi.useFakeTimers();
    const loader = vi.fn(async () => SUB_MESSAGES);
    const wrapper = mountCard({ state: 'running' }, loader);
    const button = wrapper.get('button');

    // Conversation fermée : aucun rappel du chargeur.
    await vi.advanceTimersByTimeAsync(6000);
    expect(loader).toHaveBeenCalledTimes(0);

    await button.trigger('click'); // ouverture → lecture 1 + suivi
    await flushFake();
    expect(loader).toHaveBeenCalledTimes(1);

    await vi.advanceTimersByTimeAsync(3000); // rappel
    expect(loader).toHaveBeenCalledTimes(2);

    await button.trigger('click'); // fermeture : la relecture s'arrête
    await vi.advanceTimersByTimeAsync(9000);
    expect(loader).toHaveBeenCalledTimes(2);
  });

  it('une lecture à la fois : un rappel pendant une lecture en cours ne lance pas de seconde lecture', async () => {
    vi.useFakeTimers();
    // Première lecture : promesse gardée (never résolue par le timer) ; les
    // suivantes répondent immédiatement.
    let resolveFirst: ((messages: UIMessage[]) => void) | null = null;
    const loader = vi.fn(
      () =>
        new Promise<UIMessage[]>((resolve) => {
          if (resolveFirst === null) {
            resolveFirst = resolve;
            return;
          }
          resolve(SUB_MESSAGES);
        }),
    );
    const wrapper = mountCard({ state: 'running' }, loader);
    await wrapper.get('button').trigger('click'); // lecture 1, en cours
    expect(loader).toHaveBeenCalledTimes(1);

    // Rappels pendant la lecture 1 : sautés (une lecture à la fois).
    await vi.advanceTimersByTimeAsync(3000);
    expect(loader).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(3000);
    expect(loader).toHaveBeenCalledTimes(1);

    // La lecture 1 aboutit ; le rappel suivant relit.
    resolveFirst!(SUB_MESSAGES);
    await flushFake();
    await vi.advanceTimersByTimeAsync(3000);
    expect(loader).toHaveBeenCalledTimes(2);
  });

  it('l\'état final arrive pendant une lecture en cours : la dernière lecture a lieu après elle', async () => {
    vi.useFakeTimers();
    let release: ((messages: UIMessage[]) => void) | null = null;
    let appel = 0;
    const loader = vi.fn(
      () =>
        new Promise<UIMessage[]>((resolve) => {
          appel += 1;
          if (appel === 1) {
            release = resolve;
            return;
          }
          resolve([subMessage('s-m9', 'assistant', [{ type: 'text', text: 'dernier contenu' }])]);
        }),
    );
    const wrapper = mountCard({ state: 'running' }, loader);
    await wrapper.get('button').trigger('click'); // lecture 1, en cours
    expect(loader).toHaveBeenCalledTimes(1);

    // État final pendant la lecture 1 : pas de seconde lecture concurrente.
    await wrapper.setProps({ state: 'valid', durationMs: 100 });
    await flushFake();
    expect(loader).toHaveBeenCalledTimes(1);

    // La lecture 1 aboutit : la dernière lecture suit.
    release!(SUB_MESSAGES);
    await flushFake();
    expect(loader).toHaveBeenCalledTimes(2);
    expect(wrapper.text()).toContain('dernier contenu');

    // Plus aucune.
    await vi.advanceTimersByTimeAsync(9000);
    expect(loader).toHaveBeenCalledTimes(2);
  });

  it('la carte démontée arrête la relecture', async () => {
    vi.useFakeTimers();
    const loader = vi.fn(async () => SUB_MESSAGES);
    const wrapper = mountCard({ state: 'running' }, loader);
    await wrapper.get('button').trigger('click');
    await flushFake();
    await vi.advanceTimersByTimeAsync(3000);
    expect(loader).toHaveBeenCalledTimes(2);

    wrapper.unmount();
    const at = mounted.indexOf(wrapper);
    if (at !== -1) mounted.splice(at, 1);
    await vi.advanceTimersByTimeAsync(10_000);
    expect(loader).toHaveBeenCalledTimes(2);
  });

  it('un échec de lecture garde le dernier contenu ; l\'essai suivant a lieu', async () => {
    vi.useFakeTimers();
    let appel = 0;
    const loader = vi.fn(async () => {
      appel += 1;
      if (appel === 1) {
        return [subMessage('s-m1', 'user', [{ type: 'text', text: 'premier lot' }])];
      }
      if (appel === 2) throw new Error('boom http://interne');
      return [
        subMessage('s-m1', 'user', [{ type: 'text', text: 'premier lot' }]),
        subMessage('s-m2', 'assistant', [{ type: 'text', text: 'second lot' }]),
      ];
    });
    const wrapper = mountCard({ state: 'running' }, loader);
    await wrapper.get('button').trigger('click');
    await flushFake();
    expect(wrapper.text()).toContain('premier lot');

    // Échec : le dernier contenu est gardé (notice — Scenario `carte de
    // sous-agent` : « un chargement en échec affiche une notice »).
    await vi.advanceTimersByTimeAsync(3000);
    await flushFake();
    expect(wrapper.text()).toContain('premier lot');
    expect(wrapper.findComponent(ChatNotice).exists()).toBe(true);

    // L'essai suivant a lieu : le second lot s'affiche, la notice s'efface.
    await vi.advanceTimersByTimeAsync(3000);
    await flushFake();
    expect(wrapper.text()).toContain('second lot');
    expect(wrapper.findComponent(ChatNotice).exists()).toBe(false);
  });

  it('les messages remplacés ne replient pas les parties ouvertes par l\'utilisateur', async () => {
    vi.useFakeTimers();
    const lot1: UIMessage[] = [
      subMessage('s-m1', 'assistant', [
        { type: 'text', text: 'intro' },
        {
          type: 'data-script',
          data: {
            calls: [{ function: 'rhai_pad' }],
            script: 'let x = 1',
            result: '{"ok":true}',
            duration_ms: 12,
          },
        },
      ]),
    ];
    const lot2: UIMessage[] = [
      ...lot1,
      subMessage('s-m2', 'assistant', [{ type: 'text', text: 'nouveau message' }]),
    ];
    let appel = 0;
    const loader = vi.fn(async () => {
      appel += 1;
      return appel === 1 ? lot1 : lot2;
    });
    const wrapper = mountCard({ state: 'running' }, loader);
    await wrapper.get('button').trigger('click');
    await flushFake();

    // Un pas avec résultat : son détail se déplie (bouton « Résultat »).
    const resultToggle = wrapper
      .findAll('button')
      .find((button) => button.text() === 'Résultat');
    expect(resultToggle, 'bouton « Résultat » absent').toBeDefined();
    await resultToggle!.trigger('click');
    expect(wrapper.find('.chat-activity__body').exists()).toBe(true);

    // Relecture : les messages sont remplacés (même identifiant, contenu suivi).
    await vi.advanceTimersByTimeAsync(3000);
    await flushFake();
    expect(wrapper.text()).toContain('nouveau message');

    // La partie ouverte par l'utilisateur n'est PAS repliée.
    const after = wrapper
      .findAll('button')
      .find((button) => button.text() === 'Résultat');
    expect(after, 'bouton « Résultat » disparu après la relecture').toBeDefined();
    expect(after!.attributes('aria-expanded')).toBe('true');
    expect(wrapper.find('.chat-activity__body').exists()).toBe(true);
  });

  it.each([
    ['vide', ''],
    ['« detached »', 'detached'],
  ])('état %s : sans état final, suivi en direct aussi', async (_label, state) => {
    vi.useFakeTimers();
    const loader = vi.fn(async () => SUB_MESSAGES);
    const wrapper = mountCard({ state }, loader);
    await wrapper.get('button').trigger('click');
    await flushFake();
    expect(loader).toHaveBeenCalledTimes(1);

    await vi.advanceTimersByTimeAsync(3000);
    expect(loader).toHaveBeenCalledTimes(2);
  });

  it('un run fini dès l\'ouverture : chargé une fois, aucune relecture', async () => {
    // Garde : la relecture en direct ne concerne QUE les états sans état final.
    vi.useFakeTimers();
    const loader = vi.fn(async () => SUB_MESSAGES);
    const wrapper = mountCard({ state: 'valid', durationMs: 120 }, loader);
    await wrapper.get('button').trigger('click');
    await flushFake();
    expect(loader).toHaveBeenCalledTimes(1);

    await vi.advanceTimersByTimeAsync(9000);
    expect(loader).toHaveBeenCalledTimes(1);
  });
});