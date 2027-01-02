import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import type { lymaille } from '@vanyline/protocol';
import {
  NoProfileError,
  contextAgent,
  contextChatBackend,
  contextId,
  findOrOpenSession,
  isNoProfileError,
  sendMessageWithResume,
} from './contextChatBackend';
import { LymailleError, type LymailleClient } from './lymailleClient';

// Un test par Scenario de contextChatBackend.sdd — taggé par son titre ;
// la mémoire locale et les methods Exposes restantes sont figées par des
// tests de couverture distincts.

const MEMORY_PREFIX = 'vanyline.chat.';

/** Route des profils de modèle : la ressource de miryad-core, lisible par tous. */
const PROFILES_ROUTE = '/api/v1/lymaille_profiles';

/** Page HTML de l'application : toute route inconnue répond cette page en 200,
 *  comme le vrai serveur (le frontend est servi en SPA). */
function htmlPage(): Response {
  return new Response('<!doctype html><html><head><title>vanyline</title></head><body></body></html>', {
    status: 200,
    headers: { 'content-type': 'text/html' },
  });
}

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function sessionItem(id: string, title = 'titre'): lymaille.SessionItem {
  return { id, title, agent: '', kind: 'work', turns: 1, review: null, armed: false, context: '', updated_at: '2026-12-01T00:00:00Z' };
}

function fakeClient(overrides: Partial<LymailleClient> = {}): LymailleClient {
  return {
    createConversation: vi.fn(async () => ({ id: 'new-1', kind: 'work' as const, agent_id: '', context: '' })),
    listConversations: vi.fn(async () => [] as lymaille.SessionItem[]),
    sendMessage: vi.fn(async () => {}),
    history: vi.fn(async () => ({ events: [] as lymaille.SessionEvent[], subagents: [], todo: [] })),
    cancel: vi.fn(async () => ({ cancelled: true })),
    resume: vi.fn(async () => ({ id: '', kind: 'work' as const, agent_id: '', context: '', notices: [] })),
    close: vi.fn(async () => {}),
    openEvents: vi.fn(() =>
      Promise.resolve({
        [Symbol.asyncIterator]() {
          return { next: async () => ({ done: true as const, value: undefined }) };
        },
      }),
    ),
    ...overrides,
  };
}

function seedMemory(contextId: string, ids: string[]): void {
  localStorage.setItem(
    MEMORY_PREFIX + contextId,
    JSON.stringify(ids.map((id) => ({ id, createdAt: '2026-12-01T00:00:00Z' }))),
  );
}

function readMemory(contextId: string): Array<{ id: string; createdAt: string }> {
  return JSON.parse(localStorage.getItem(MEMORY_PREFIX + contextId) ?? '[]');
}

describe('contextChatBackend (lymaille)', () => {
  let fetchSpy: ReturnType<typeof vi.spyOn>;
  /** Profils rendus par `GET /api/v1/lymaille_profiles` (modifiable par test). */
  let modelProfiles: unknown[];

  beforeEach(() => {
    localStorage.clear();
    modelProfiles = [{ id: 1, name: 'profil' }];
    fetchSpy = vi.spyOn(globalThis, 'fetch');
    fetchSpy.mockReset();
    // Réponse selon l'URL : la ressource des profils rend la liste, toute autre
    // route rend la page HTML de l'application en 200, comme le vrai serveur.
    fetchSpy.mockImplementation(async (input: unknown) => {
      const url = String(input);
      if (url.startsWith(PROFILES_ROUTE)) return jsonResponse(modelProfiles);
      return htmlPage();
    });
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  // Scenario: contexte de chaque écran
  it('contexte de chaque écran', () => {
    expect(contextId('home', {})).toBe('G_home');
    expect(contextId('settings', {})).toBe('G_config');
    expect(contextId('project', { project_name: 'web' })).toBe('H_project_web');
    expect(contextId('sandbox', { owner: 'ana', sandbox: 'web-dev' })).toBe('H_sandbox_ana_web-dev');
  });

  // Scenario: session réutilisée sinon ouverte
  it('session réutilisée sinon ouverte', async () => {
    seedMemory('G_home', ['s-old']);
    const client = fakeClient({ listConversations: vi.fn(async () => [sessionItem('s-old')]) });

    const reused = await findOrOpenSession('home', {}, client);
    expect(reused).toBe('s-old');
    expect(client.createConversation).not.toHaveBeenCalled();

    localStorage.removeItem(MEMORY_PREFIX + 'G_home');
    const client2 = fakeClient();
    const opened = await findOrOpenSession('home', {}, client2);
    expect(opened).toBe('new-1');
    // `home` n'a pas d'agent explicite : le corps du POST ne porte que le contexte.
    expect(client2.createConversation).toHaveBeenCalledWith('G_home', undefined);
    // L'identifiant est mémorisé.
    expect(readMemory('G_home')[0]?.id).toBe('new-1');
  });

  // Scenario: agent explicite sur un contexte H_
  it('agent explicite sur un contexte H_', async () => {
    const client = fakeClient();

    await findOrOpenSession('project', { project_name: 'web' }, client);
    expect(client.createConversation).toHaveBeenNthCalledWith(1, 'H_project_web', 'G_project');

    await findOrOpenSession('sandbox', { owner: 'ana', sandbox: 'dev' }, client);
    expect(client.createConversation).toHaveBeenNthCalledWith(2, 'H_sandbox_ana_dev', 'G_sandbox');
  });

  // Scenario: l'agent choisi est ouvert (contextChatBackend.sdd, 0.2.0) — avant
  // d'ouvrir une session, l'agent effectif de
  // `GET /api/agent-choices/effective?context=…` remplace la table figée
  // `G_project`/`G_sandbox` ; route en échec (ici : la page HTML de l'app, JSON
  // illisible) : comportement antérieur, la table figée reprend la main.
  it("l'agent choisi est ouvert : agent effectif puis route en échec", async () => {
    localStorage.clear();
    const urls: string[] = [];
    let effectiveCalls = 0;
    fetchSpy.mockImplementation(async (input: unknown) => {
      const url = String(input);
      urls.push(url);
      if (url.startsWith(PROFILES_ROUTE)) return jsonResponse(modelProfiles);
      if (url.startsWith('/api/agent-choices/effective')) {
        effectiveCalls += 1;
        // Première ouverture : l'agent effectif est `a`. Seconde : route en
        // échec (aucune réponse JSON : la page HTML par défaut).
        if (effectiveCalls === 1) return jsonResponse({ agent: 'a', fallback: [] });
      }
      return htmlPage();
    });

    const client = fakeClient();
    await findOrOpenSession('project', { project_name: 'p' }, client);

    // La route porte le contexte de l'écran.
    expect(
      urls.some((url) => url.startsWith('/api/agent-choices/effective?context=H_project_p')),
    ).toBe(true);
    // La session est créée avec l'agent effectif.
    expect(client.createConversation).toHaveBeenNthCalledWith(1, 'H_project_p', 'a');

    await findOrOpenSession('project', { project_name: 'p' }, client);
    // Route en échec : comportement antérieur (table figée).
    expect(client.createConversation).toHaveBeenNthCalledWith(2, 'H_project_p', 'G_project');
  });

  // Complément du Scenario « l'agent choisi est ouvert » (0.2.0, Must) : pour
  // `G_home` et `G_config`, l'agent effectif n'est passé que s'il diffère de
  // celui du catalogue — sinon l'agent vient du type du contexte (`undefined`).
  it("agent effectif sur G_home et G_config : passé seulement s'il diffère du catalogue", async () => {
    localStorage.clear();
    let agent = 'G_home';
    fetchSpy.mockImplementation(async (input: unknown) => {
      const url = String(input);
      if (url.startsWith(PROFILES_ROUTE)) return jsonResponse(modelProfiles);
      if (url.startsWith('/api/agent-choices/effective')) {
        return jsonResponse({ agent, fallback: [] });
      }
      return htmlPage();
    });

    // Agent du catalogue : non passé.
    const catalogue = fakeClient();
    await findOrOpenSession('home', {}, catalogue);
    expect(catalogue.createConversation).toHaveBeenCalledWith('G_home', undefined);

    // Agent choisi par l'utilisateur : passé.
    agent = 'mon-agent';
    const choisi = fakeClient();
    await findOrOpenSession('home', {}, choisi);
    expect(choisi.createConversation).toHaveBeenCalledWith('G_home', 'mon-agent');

    // `settings` : même règle avec `G_config`.
    agent = 'G_config';
    const settingsCatalogue = fakeClient();
    await findOrOpenSession('settings', {}, settingsCatalogue);
    expect(settingsCatalogue.createConversation).toHaveBeenCalledWith('G_config', undefined);

    agent = 'autre';
    const settingsChoisi = fakeClient();
    await findOrOpenSession('settings', {}, settingsChoisi);
    expect(settingsChoisi.createConversation).toHaveBeenCalledWith('G_config', 'autre');
  });

  // La création d'une session (bouton « nouvelle conversation ») résout
  // également l'agent effectif avant d'ouvrir (0.2.0 : « avant d'ouvrir une
  // session »).
  it("création d'une session : l'agent effectif est résolu avant l'ouverture", async () => {
    localStorage.clear();
    fetchSpy.mockImplementation(async (input: unknown) => {
      const url = String(input);
      if (url.startsWith(PROFILES_ROUTE)) return jsonResponse(modelProfiles);
      if (url.startsWith('/api/agent-choices/effective')) {
        return jsonResponse({ agent: 'a', fallback: [] });
      }
      return htmlPage();
    });

    const client = fakeClient();
    const backend = contextChatBackend('project', { project_name: 'p' }, client);
    await backend.createConversation();
    expect(client.createConversation).toHaveBeenCalledWith('H_project_p', 'a');
  });

  // Scenario: préférence d'agent externe (0.2.0) — la préférence `acp:7` pour
  // une sandbox : le POST porte `agent: "acp:7"` et l'agent effectif n'est PAS
  // consulté (la préférence remplace l'agent effectif à la création).
  it("préférence d'agent externe", async () => {
    localStorage.setItem('vanyline.chat.agent.H_sandbox_ana_dev', 'acp:7');
    const client = fakeClient();

    const opened = await findOrOpenSession('sandbox', { owner: 'ana', sandbox: 'dev' }, client);

    expect(opened).toBe('new-1');
    expect(client.createConversation).toHaveBeenCalledWith('H_sandbox_ana_dev', 'acp:7');
    // L'agent effectif n'est pas consulté : aucune route effective.
    const effective = fetchSpy.mock.calls.filter((call: unknown[]) =>
      String(call[0]).startsWith('/api/agent-choices/effective'),
    );
    expect(effective).toHaveLength(0);

    // Idem pour la création de `contextChatBackend` (« + » de ChatWindow).
    const backend = contextChatBackend('sandbox', { owner: 'ana', sandbox: 'dev' }, client);
    await backend.createConversation();
    expect(client.createConversation).toHaveBeenNthCalledWith(2, 'H_sandbox_ana_dev', 'acp:7');
  });

  // Couverture (Must 0.2.0) : chaque session mémorisée retient l'agent rendu
  // par la création quand il est externe ; une session de vanyline n'en retient
  // aucun.
  it("Handles : la mémoire retient l'agent externe rendu par la création", async () => {
    localStorage.setItem('vanyline.chat.agent.H_sandbox_ana_dev', 'acp:7');
    const external = fakeClient({
      createConversation: vi.fn(async () => ({
        id: 'new-1',
        kind: 'work' as const,
        agent_id: 'acp:7',
        context: 'H_sandbox_ana_dev',
      })),
    });

    await findOrOpenSession('sandbox', { owner: 'ana', sandbox: 'dev' }, external);

    const memory = JSON.parse(
      localStorage.getItem('vanyline.chat.H_sandbox_ana_dev') ?? '[]',
    ) as Array<{ id: string; createdAt: string; agent?: string }>;
    expect(memory[0]).toMatchObject({ id: 'new-1', agent: 'acp:7' });

    // Une session de vanyline (agent rendu non externe) ne retient aucun agent.
    const ordinary = fakeClient();
    await findOrOpenSession('home', {}, ordinary);
    const homeMemory = JSON.parse(
      localStorage.getItem('vanyline.chat.G_home') ?? '[]',
    ) as Array<{ id: string; agent?: string }>;
    expect(homeMemory[0]).not.toHaveProperty('agent');
  });

  // Scenario: deux projets ne partagent pas de session
  it('deux projets ne partagent pas de session', async () => {
    seedMemory('H_project_web', ['w1']);
    const client = fakeClient({ listConversations: vi.fn(async () => [sessionItem('w1')]) });

    const opened = await findOrOpenSession('project', { project_name: 'api' }, client);

    expect(opened).toBe('new-1');
    expect(client.createConversation).toHaveBeenCalledWith('H_project_api', 'G_project');
  });

  // Scenario: session disparue
  it('session disparue', async () => {
    seedMemory('G_home', ['gone']);
    const client = fakeClient({ listConversations: vi.fn(async () => []) });

    const opened = await findOrOpenSession('home', {}, client);

    expect(opened).toBe('new-1');
    expect(client.createConversation).toHaveBeenCalledWith('G_home', undefined);
    // L'identifiant absent du serveur est retiré de la mémoire ; la neuve y est.
    expect(readMemory('G_home').map((entry) => entry.id)).toEqual(['new-1']);
  });

  // Scenario: historique en messages
  it('historique en messages', async () => {
    const events: lymaille.SessionEvent[] = [
      { session: 's1', at: '2026-12-01T00:00:00Z', kind: { type: 'user_message', turn: 1, text: 'salut' } },
      {
        session: 's1',
        at: '2026-12-01T00:00:01Z',
        kind: { type: 'tool_call_summary', turn: 1, tool: 'recherche', call_id: 'c1', has_result: true },
      },
      {
        session: 's1',
        at: '2026-12-01T00:00:02Z',
        kind: { type: 'turn_ended', turn: 1, outcome: 'valid', response: 'réponse' },
      },
    ];
    const client = fakeClient({ history: vi.fn(async () => ({ events, subagents: [], todo: [] })) });

    const backend = contextChatBackend('home', {}, client);
    const messages = await backend.loadMessages('s1');

    // Deux messages, `user` puis `assistant`. Le `tool_call_summary` qui
    // précède le `turn_ended` devient une partie de CE message d'assistant
    // (spec approuvée : le message porte `parts`, son `content` reste la
    // réponse) — la partie `data-*` porte un identifiant aléatoire, d'où la
    // vérification par type plutôt qu'un `toEqual` strict.
    expect(messages).toHaveLength(2);
    expect(messages[0]).toEqual({ id: 'user-1-0', role: 'user', content: 'salut' });
    expect(messages[1]).toMatchObject({ id: 'assistant-1-0', role: 'assistant', content: 'réponse' });
    expect(messages[1]?.parts?.map((part) => part.type)).toEqual(['data-tool_call_summary', 'text']);
  });

  // Scenario: sous-agent clos après son tour
  it('sous-agent clos après son tour', async () => {
    // miryad-core 0.13.0 : un run de sous-agent lancé dans un tour peut se
    // terminer dans un tour postérieur. À la relecture, la carte du premier
    // message porte l'état et la durée du `run_ended` — pas le `detached` de
    // la fin de tour : `closeSubagentCards` (@vanyline/ui) la met à jour sur
    // tout l'historique.
    const T0 = '2026-12-01T00:00:00Z';
    const T5 = '2026-12-01T00:00:05Z';
    const T12 = '2026-12-01T00:00:12Z';
    const events: lymaille.SessionEvent[] = [
      {
        session: 's1',
        at: T0,
        kind: { type: 'subagent_started', run: 'run-1', session: 's-run-1', agent: 'sub_validation' },
      },
      { session: 's1', at: T5, kind: { type: 'turn_ended', turn: 1, outcome: 'valid', response: 'premier tour' } },
      { session: 's1', at: T12, kind: { type: 'run_ended', run: 'run-1', outcome: 'valid' } },
    ];
    const client = fakeClient({ history: vi.fn(async () => ({ events, subagents: [], todo: [] })) });

    const backend = contextChatBackend('home', {}, client);
    const messages = await backend.loadMessages('s1');

    expect(messages).toHaveLength(1);
    // Vue lâche : les parties `data-*` portent `{type, id, data}`.
    const parts = (messages[0]?.parts ?? []) as unknown as Array<{
      type?: string;
      data?: Record<string, unknown>;
    }>;
    const cards = parts.filter((part) => part.type === 'data-subagent');
    expect(cards).toHaveLength(1);
    // État et durée du `run_ended` : durée écoulée depuis `subagent_started`
    // (T0 → T12), et non le `detached` / `null` de la fin de tour.
    expect(cards[0]?.data).toEqual({
      run: 'run-1',
      session: 's-run-1',
      agent: 'sub_validation',
      state: 'valid',
      durationMs: 12000,
    });
  });

  // Scenario: historique avec script
  it('historique avec script', async () => {
    const events: lymaille.SessionEvent[] = [
      { session: 's1', at: '2026-12-01T00:00:00Z', kind: { type: 'user_message', turn: 1, text: 'salut' } },
      {
        session: 's1',
        at: '2026-12-01T00:00:01Z',
        kind: { type: 'mcp_call', role: 'sandbox', function: 'G_sandbox::read', status: 'ok', duration_ms: 120 },
      },
      {
        session: 's1',
        at: '2026-12-01T00:00:02Z',
        kind: {
          type: 'script',
          agent: 'G_sandbox',
          script: 'lire()',
          script_truncated: false,
          duration_ms: 1200,
          result: 'sortie du script',
          truncated: false,
          error: null,
        },
      },
      {
        session: 's1',
        at: '2026-12-01T00:00:03Z',
        kind: { type: 'tool_call_summary', turn: 1, tool: 'read', call_id: 'c1', has_result: true },
      },
      {
        session: 's1',
        at: '2026-12-01T00:00:04Z',
        kind: { type: 'turn_ended', turn: 1, outcome: 'valid', response: 'voilà' },
      },
    ];
    const client = fakeClient({ history: vi.fn(async () => ({ events, subagents: [], todo: [] })) });

    const backend = contextChatBackend('home', {}, client);
    const messages = await backend.loadMessages('s1');

    // Le message user est inchangé ; l'assistant porte ses parties.
    expect(messages).toHaveLength(2);
    expect(messages[0]).toEqual({ id: 'user-1-0', role: 'user', content: 'salut' });
    const assistant = messages[1];
    expect(assistant?.id).toBe('assistant-1-0');
    expect(assistant?.content).toBe('voilà');

    const parts = assistant?.parts ?? [];
    expect(parts.map((part) => part.type)).toEqual(['data-script', 'data-tool_call_summary', 'text']);
    // Vue lâche : les parties `data-*` portent `{type, id, data}`, la partie texte un `text`.
    const script = parts[0] as unknown as { data?: Record<string, unknown> };
    expect(script.data).toMatchObject({
      agent: 'G_sandbox',
      duration_ms: 1200,
      calls: [{ role: 'sandbox', function: 'G_sandbox::read', status: 'ok', duration_ms: 120 }],
    });
    const summary = parts[1] as unknown as { data?: Record<string, unknown> };
    expect(summary.data).toMatchObject({ tool: 'read', call_id: 'c1', has_result: true });
    const text = parts[2] as unknown as { text?: string };
    expect(text.text).toBe('voilà');
  });

  // Scenario: historique demandé avec les scripts
  it('historique demandé avec les scripts', async () => {
    // miryad-core 0.7.0 #144 : l'historique doit être demandé avec les scripts
    // pour que la reprise affiche source et résultat de chaque appel `rhai_pad`.
    const events: lymaille.SessionEvent[] = [
      { session: 's1', at: '2026-12-01T00:00:00Z', kind: { type: 'user_message', turn: 1, text: 'salut' } },
      {
        session: 's1',
        at: '2026-12-01T00:00:01Z',
        kind: { type: 'mcp_call', role: 'mcp', function: 'rhai_pad', status: 'ok', duration_ms: 22 },
      },
      {
        session: 's1',
        at: '2026-12-01T00:00:02Z',
        kind: {
          type: 'script',
          agent: 'G_home',
          script: 'pad.lire("note.txt")',
          script_truncated: false,
          duration_ms: 30,
          result: 'premier résultat expurgé',
          truncated: false,
          error: null,
        },
      },
      {
        session: 's1',
        at: '2026-12-01T00:00:03Z',
        kind: { type: 'mcp_call', role: 'mcp', function: 'rhai_pad', status: 'ok', duration_ms: 18 },
      },
      {
        session: 's1',
        at: '2026-12-01T00:00:04Z',
        kind: {
          type: 'script',
          agent: 'G_home',
          script: 'pad.ecrire("note.txt", "v2")',
          script_truncated: false,
          duration_ms: 25,
          result: 'second résultat expurgé',
          truncated: false,
          error: null,
        },
      },
      {
        session: 's1',
        at: '2026-12-01T00:00:05Z',
        kind: { type: 'turn_ended', turn: 1, outcome: 'valid', response: 'voilà' },
      },
    ];
    const history = vi.fn(async () => ({ events, subagents: [], todo: [] }));
    const client = fakeClient({ history });

    const backend = contextChatBackend('home', {}, client);
    const messages = await backend.loadMessages('s1');

    // L'historique est demandé avec les scripts.
    expect(history).toHaveBeenCalledWith('s1', { scripts: true });

    // Chaque appel `rhai_pad` apporte une partie `data-script` portant le
    // source et le résultat (expurgés par l'amont).
    const assistant = messages[1];
    expect(assistant?.content).toBe('voilà');
    const scripts = (assistant?.parts ?? []).filter((part) => part.type === 'data-script');
    expect(scripts).toHaveLength(2);
    const [premier, second] = scripts as unknown as Array<{ data?: Record<string, unknown> }>;
    expect(premier?.data).toMatchObject({
      script: 'pad.lire("note.txt")',
      result: 'premier résultat expurgé',
      calls: [{ role: 'mcp', function: 'rhai_pad', status: 'ok', duration_ms: 22 }],
    });
    expect(second?.data).toMatchObject({
      script: 'pad.ecrire("note.txt", "v2")',
      result: 'second résultat expurgé',
      calls: [{ role: 'mcp', function: 'rhai_pad', status: 'ok', duration_ms: 18 }],
    });
    // Le texte de la réponse reste en dernière partie.
    const parts = assistant?.parts ?? [];
    expect(parts[parts.length - 1]).toEqual({ type: 'text', text: 'voilà' });
  });

  // Scenario: les sous-agents restent après rechargement
  it('les sous-agents restent après rechargement', async () => {
    const events: lymaille.SessionEvent[] = [
      { session: 's1', at: '2026-12-01T00:00:00Z', kind: { type: 'user_message', turn: 1, text: 'question' } },
      {
        session: 's1',
        at: '2026-12-01T00:00:01Z',
        kind: { type: 'turn_ended', turn: 1, outcome: 'valid', response: 'réponse' },
      },
    ];
    const load = async (
      subagents: lymaille.HistoryBody['subagents'],
      historyEvents: lymaille.SessionEvent[] = events,
    ) => {
      const client = fakeClient({
        history: vi.fn(async () => ({ events: historyEvents, subagents, todo: [] })),
      });
      return contextChatBackend('home', {}, client).loadMessages('s1');
    };

    // Une entrée absente des cartes existantes devient la carte finale demandée.
    const withSubagent = await load([{ session: 'c-1', agent: 'dev' }]);
    expect(withSubagent).toHaveLength(3);
    expect(withSubagent[2]).toMatchObject({
      id: 'subagents-history',
      role: 'assistant',
      content: '',
    });
    const historyParts = withSubagent[2]?.parts ?? [];
    expect(historyParts).toHaveLength(1);
    expect(historyParts[0]).toMatchObject({
      type: 'data-subagent',
      data: { run: 'c-1', session: 'c-1', agent: 'dev', state: '', durationMs: null },
    });
    expect(historyParts[0]).not.toHaveProperty('text');

    // Sans entrée à ajouter, l'historique reste à deux messages.
    expect(await load([])).toHaveLength(2);

    // Une session déjà portée par une carte n'est pas répétée.
    const existingCardEvents: lymaille.SessionEvent[] = [
      events[0]!,
      {
        session: 's1',
        at: '2026-12-01T00:00:00Z',
        kind: { type: 'subagent_started', run: 'run-1', session: 'c-1', agent: 'dev' },
      },
      events[1]!,
    ];
    const withExistingCard = await load([{ session: 'c-1', agent: 'dev' }], existingCardEvents);
    expect(withExistingCard).toHaveLength(2);
    expect(withExistingCard.some((message) => message.id === 'subagents-history')).toBe(false);
  });

  // Scenario: deux réponses dans un même tour
  it('deux réponses dans un même tour', async () => {
    // Le serveur rend un `turn_ended` par message d'assistant : plusieurs par
    // tour possible (sebt3/miryad-core#122) — identifiants distincts. Chaque
    // message porte ses parties (spec approuvée) : ici la seule partie texte.
    const events: lymaille.SessionEvent[] = [
      { session: 's1', at: '2026-12-01T00:00:00Z', kind: { type: 'user_message', turn: 1, text: 'salut' } },
      {
        session: 's1',
        at: '2026-12-01T00:00:01Z',
        kind: { type: 'turn_ended', turn: 1, outcome: 'valid', response: 'première réponse' },
      },
      {
        session: 's1',
        at: '2026-12-01T00:00:02Z',
        kind: { type: 'turn_ended', turn: 1, outcome: 'valid', response: 'seconde réponse' },
      },
    ];
    const client = fakeClient({ history: vi.fn(async () => ({ events, subagents: [], todo: [] })) });

    const backend = contextChatBackend('home', {}, client);
    const messages = await backend.loadMessages('s1');

    expect(messages).toEqual([
      { id: 'user-1-0', role: 'user', content: 'salut' },
      {
        id: 'assistant-1-0',
        role: 'assistant',
        content: 'première réponse',
        parts: [{ type: 'text', text: 'première réponse' }],
      },
      {
        id: 'assistant-1-1',
        role: 'assistant',
        content: 'seconde réponse',
        parts: [{ type: 'text', text: 'seconde réponse' }],
      },
    ]);
  });

  // Couverture Handles : un tour sans réponse mais avec un script garde son
  // message, pour que le script s'affiche aussi à la reprise.
  it('Handles : turn_ended vide avec script — message conservé avec ses parties', async () => {
    const events: lymaille.SessionEvent[] = [
      {
        session: 's1',
        at: '2026-12-01T00:00:01Z',
        kind: {
          type: 'script',
          agent: 'a',
          script: 'f()',
          script_truncated: false,
          duration_ms: 5,
          result: 'r',
          truncated: false,
          error: null,
        },
      },
      { session: 's1', at: '2026-12-01T00:00:02Z', kind: { type: 'turn_ended', turn: 1, outcome: 'valid', response: '' } },
    ];
    const client = fakeClient({ history: vi.fn(async () => ({ events, subagents: [], todo: [] })) });

    const backend = contextChatBackend('home', {}, client);
    const messages = await backend.loadMessages('s1');

    expect(messages).toHaveLength(1);
    expect(messages[0]).toMatchObject({ id: 'assistant-1-0', role: 'assistant', content: '' });
    expect(messages[0]?.parts?.map((part) => part.type)).toEqual(['data-script']);
  });

  // Scenario: longue liste
  it('longue liste', async () => {
    seedMemory('G_home', ['mem1']);
    // Réponse pleine (200 sessions) ne contenant pas la session mémorisée.
    const rows = Array.from({ length: 200 }, (_, k) => sessionItem(`s-${k}`));
    const list = vi.fn(async () => rows);
    const client = fakeClient({ listConversations: list });

    const opened = await findOrOpenSession('home', {}, client);

    expect(opened).toBe('new-1');
    // La liste est demandée avec `limit: 200`.
    expect(list).toHaveBeenCalledWith({ limit: 200 });
    // La mémoire n'est pas purgée : une absence dans une réponse pleine (200)
    // ne prouve plus l'absence de la session.
    expect(readMemory('G_home').map((entry) => entry.id)).toContain('mem1');
  });

  // Scenario: aucun profil
  it('aucun profil', async () => {
    // La ressource des profils rend une page vide ; toute autre route répond la
    // page HTML de l'application (défaut du mock).
    modelProfiles = [];
    const client = fakeClient();

    // `findOrOpenSession` refuse avant toute ouverture.
    const err = await findOrOpenSession('home', {}, client).catch((caught: unknown) => caught);

    expect(err).toBeInstanceOf(NoProfileError);
    expect(isNoProfileError(err)).toBe(true);
    expect(isNoProfileError(new Error('autre erreur'))).toBe(false);
    // Aucune conversation n'est créée.
    expect(client.createConversation).not.toHaveBeenCalled();
    // Rien n'est mémorisé quand l'ouverture est refusée.
    expect(localStorage.getItem(MEMORY_PREFIX + 'G_home')).toBeNull();

    // La création de `contextChatBackend` vérifie le profil de la même façon.
    const err2 = await contextChatBackend('home', {}, client)
      .createConversation()
      .catch((caught: unknown) => caught);

    expect(err2).toBeInstanceOf(NoProfileError);
    expect(isNoProfileError(err2)).toBe(true);
    expect(client.createConversation).not.toHaveBeenCalled();
  });

  // Scenario: création refusée
  it('création refusée', async () => {
    // Deux sessions mémorisées sur `G_home` ; l'ouverture porte sur un autre
    // contexte, dont la création est refusée `403`.
    seedMemory('G_home', ['recent', 'older']);
    const refusal = new LymailleError(403, undefined, 'MRD-LYMAILLE-003: too many open sessions');
    const create = vi.fn().mockRejectedValue(refusal);
    const client = fakeClient({ createConversation: create });

    const err = await findOrOpenSession('project', { project_name: 'web' }, client).catch(
      (caught: unknown) => caught,
    );

    // L'erreur se propage telle quelle — le chat ne ferme jamais une session de
    // lui-même : une seule tentative de création, aucun `close`.
    expect(err).toBeInstanceOf(LymailleError);
    expect((err as LymailleError).status).toBe(403);
    expect(create).toHaveBeenCalledTimes(1);
    expect(client.close).not.toHaveBeenCalled();
  });

  // Scenario: donnée de contexte invalide
  it('donnée de contexte invalide', async () => {
    expect(() => contextId('sandbox', {})).toThrow();
    expect(() => contextId('project', {})).toThrow();
    expect(() => contextId('sandbox', { owner: 'Web_Dev', sandbox: 'x' })).toThrow();

    const client = fakeClient();
    await expect(findOrOpenSession('sandbox', {}, client)).rejects.toThrow();
    // Aucune requête n'est émise.
    expect(client.listConversations).not.toHaveBeenCalled();
    expect(client.createConversation).not.toHaveBeenCalled();
  });

  // Couverture Exposes : table d'agents figée.
  it('Exposes : contextAgent — agent du contexte, undefined pour G_', () => {
    expect(contextAgent('project')).toBe('G_project');
    expect(contextAgent('sandbox')).toBe('G_sandbox');
    expect(contextAgent('home')).toBeUndefined();
    expect(contextAgent('settings')).toBeUndefined();
  });

  // Couverture Handles : au plus 20 entrées, la plus ancienne sort.
  it('Handles : la mémoire borne à 20 entrées, la plus ancienne sort', async () => {
    seedMemory('G_home', Array.from({ length: 20 }, (_, k) => `s-${k}`));
    const client = fakeClient();
    const backend = contextChatBackend('home', {}, client);

    await backend.createConversation();

    const memory = readMemory('G_home');
    expect(memory).toHaveLength(20);
    // La nouvelle session en tête, la plus ancienne (`s-19`) est sortie.
    expect(memory[0]?.id).toBe('new-1');
    expect(memory[memory.length - 1]?.id).toBe('s-18');
    expect(memory.some((entry) => entry.id === 's-19')).toBe(false);
  });

  // Couverture Handles : stockage refusé ou illisible vaut une mémoire vide.
  it('Handles : stockage illisible vaut une mémoire vide, sans erreur', async () => {
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('stockage refusé');
    });
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('stockage refusé');
    });
    const client = fakeClient();

    const opened = await findOrOpenSession('home', {}, client);

    expect(opened).toBe('new-1');
    expect(client.createConversation).toHaveBeenCalledWith('G_home', undefined);
  });

  // Couverture Exposes : liste des sessions mémorisées, plus récentes d'abord,
  // titre du serveur, date de la mémoire locale, disparues retirées.
  it('Exposes : listConversations du backend — ordre, titre serveur, purge', async () => {
    // Mémoire, plus récentes d'abord : s2, s1, s3 ; `s2` a disparu du serveur.
    seedMemory('G_home', ['s2', 's1', 's3']);
    const list = vi.fn(async () => [sessionItem('s3', 'trois'), sessionItem('s1', 'un')]);
    const client = fakeClient({ listConversations: list });

    const backend = contextChatBackend('home', {}, client);
    const conversations = await backend.listConversations();

    // La liste est demandée avec `limit: 200`.
    expect(list).toHaveBeenCalledWith({ limit: 200 });
    // Ordre de la mémoire (plus récentes d'abord) moins la disparue.
    expect(conversations.map((c) => c.id)).toEqual(['s1', 's3']);
    expect(conversations[0]).toMatchObject({ id: 's1', title: 'un', createdAt: '2026-12-01T00:00:00Z' });
    expect(conversations[1]).toMatchObject({ id: 's3', title: 'trois' });
    // La mémoire purgée ne garde que les vivantes, dans l'ordre.
    expect(readMemory('G_home').map((entry) => entry.id)).toEqual(['s1', 's3']);
  });

  // Couverture Handles : la création mémorise, un `turn_ended` sans réponse est omis.
  it('Handles : createConversation mémorise ; turn_ended vide omis de l\'historique', async () => {
    const client = fakeClient({
      history: vi.fn(async () => ({
        events: [
          {
            session: 's1',
            at: '2026-12-01T00:00:02Z',
            kind: { type: 'turn_ended', turn: 1, outcome: 'valid', response: '' },
          } as lymaille.SessionEvent,
        ],
        subagents: [],
        todo: [],
      })),
    });

    const backend = contextChatBackend('project', { project_name: 'web' }, client);
    const created = await backend.createConversation();

    expect(created).toBe('new-1');
    expect(client.createConversation).toHaveBeenCalledWith('H_project_web', 'G_project');
    expect(readMemory('H_project_web')[0]?.id).toBe('new-1');

    await expect(backend.loadMessages('s1')).resolves.toEqual([]);
  });

  // Scenario Handles : envoi sur une session fermée (`404` alors qu'elle figure
  // dans la liste) — `resume` puis un seul nouvel essai.
  it('Handles : envoi réussi sans resume', async () => {
    const client = fakeClient();

    await sendMessageWithResume(client, 's1', 'salut');

    // Sans image, le paramètre `images` du port est `undefined` (le corps REST
    // omet alors le champ — `images.sdd`).
    expect(client.sendMessage).toHaveBeenCalledWith('s1', 'salut', undefined);
    expect(client.resume).not.toHaveBeenCalled();
  });

  it('Handles : envoi 404 → resume puis un seul réessai réussi', async () => {
    const refusal = new LymailleError(404, undefined, 'MRD-LYMAILLE-004: session not found');
    const send = vi.fn().mockRejectedValueOnce(refusal).mockResolvedValueOnce(undefined);
    const client = fakeClient({ sendMessage: send });

    await sendMessageWithResume(client, 's1', 'salut');

    expect(send).toHaveBeenCalledTimes(2);
    expect(client.resume).toHaveBeenCalledTimes(1);
    expect(client.resume).toHaveBeenCalledWith('s1');
  });

  it('Handles : second 404 après resume se propage, sans troisième essai', async () => {
    const refusal = new LymailleError(404, undefined, 'MRD-LYMAILLE-004: session not found');
    const send = vi.fn().mockRejectedValue(refusal);
    const client = fakeClient({ sendMessage: send });

    const err = await sendMessageWithResume(client, 's1', 'salut').catch(
      (caught: unknown) => caught,
    );

    expect(err).toBeInstanceOf(LymailleError);
    expect((err as LymailleError).status).toBe(404);
    // Un seul resume, un seul réessai : le second échec se propage.
    expect(client.resume).toHaveBeenCalledTimes(1);
    expect(send).toHaveBeenCalledTimes(2);
  });

  it('Handles : erreur autre que 404 se propage sans resume', async () => {
    const conflict = new LymailleError(409, undefined, 'MRD-LYMAILLE-002: turn in progress');
    const client = fakeClient({
      sendMessage: vi.fn(async () => {
        throw conflict;
      }),
    });

    const err = await sendMessageWithResume(client, 's1', 'salut').catch(
      (caught: unknown) => caught,
    );

    expect(err).toBeInstanceOf(LymailleError);
    expect((err as LymailleError).status).toBe(409);
    expect(client.resume).not.toHaveBeenCalled();
  });
});