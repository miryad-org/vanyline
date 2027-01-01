import { afterEach, describe, expect, it, vi } from 'vitest';
import { mount } from '@vue/test-utils';
import AcpAgentsScreen from './AcpAgentsScreen.vue';

// Scenarios de AcpAgentsScreen.sdd (« Agents externes »). Le mock imite le VRAI
// serveur : corps d'erreur JSON {error} pour les refus de l'app (acp_agents.sdd
// `Raises` : 422 VNL-APP-ACP-010, 409 VNL-APP-ACP-012), 201 à la création, et
// toute route inconnue rend une page HTML en 200 (fallback SPA de l'app).

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

/** Serveur simulé : chaque route reçoit l'`init` de la requête (corps du POST). */
function mockServer(routes: Record<string, (init?: RequestInit) => Response>) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
    const method = (init?.method ?? 'GET').toUpperCase();
    const url = typeof input === 'string' ? input : String(input);
    const route = routes[`${method} ${url.split('?')[0]}`];
    if (route) return route(init);
    // Route inconnue : page HTML en 200 (fallback SPA de l'app).
    return new Response('<!doctype html><html></html>', {
      status: 200,
      headers: { 'Content-Type': 'text/html' },
    });
  });
}

async function flush() {
  for (let i = 0; i < 8; i++) await new Promise((r) => setTimeout(r, 0));
}

/** Le corps JSON du premier POST vers `/api/acp-agents`, ou un échec net si absent. */
function corpsPost(spy: ReturnType<typeof mockServer>): Record<string, unknown> {
  const post = spy.mock.calls.find(
    ([url, init]) => String(url).split('?')[0] === '/api/acp-agents' && init?.method === 'POST',
  );
  expect(post, 'un POST /api/acp-agents a été émis').toBeTruthy();
  return JSON.parse(String(post?.[1]?.body ?? '{}')) as Record<string, unknown>;
}

describe('AcpAgentsScreen — déclarer ses agents externes', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  // Scenario: déclarer depuis le modèle
  it('Scenario: déclarer depuis le modèle — « Modèle Claude » puis enregistrer : POST claude-agent-acp, args [], env {}, nativeTools true, la ligne apparaît', async () => {
    const agents: Array<Record<string, unknown>> = [];
    const spy = mockServer({
      'GET /api/acp-agents': () => json(agents),
      'POST /api/acp-agents': (init) => {
        const corps = JSON.parse(String(init?.body ?? '{}')) as Record<string, unknown>;
        const agent = { id: agents.length + 1, ...corps };
        agents.push(agent);
        return json(agent, 201);
      },
    });
    const wrapper = mount(AcpAgentsScreen);
    await flush();

    // Aucun agent : la liste est vide.
    expect(wrapper.findAll('[data-testid="acp-agent-row"]')).toHaveLength(0);

    await wrapper.get('[data-testid="acp-model-claude"]').trigger('click');
    await wrapper.get('form').trigger('submit');
    await flush();

    // Le POST porte la déclaration du modèle, telle quelle — la case « Outils
    // natifs » est cochée par défaut (`FR-11`).
    const corps = corpsPost(spy);
    expect(corps.name).toBe('claude');
    expect(corps.command).toBe('claude-agent-acp');
    expect(corps.args).toEqual([]);
    expect(corps.env).toEqual({});
    expect(corps.nativeTools).toBe(true);

    // La ligne apparaît dans la liste rechargée (nom, commande).
    const rows = wrapper.findAll('[data-testid="acp-agent-row"]');
    expect(rows).toHaveLength(1);
    expect(rows[0]?.text()).toContain('claude');
    expect(rows[0]?.text()).toContain('claude-agent-acp');
  });

  // Scenario: arguments et variables
  it("Scenario: arguments et variables — deux lignes d'arguments et LANG=fr_FR.UTF-8, envoyés tels quels", async () => {
    const agents: Array<Record<string, unknown>> = [];
    const spy = mockServer({
      'GET /api/acp-agents': () => json(agents),
      'POST /api/acp-agents': (init) => {
        const corps = JSON.parse(String(init?.body ?? '{}')) as Record<string, unknown>;
        const agent = { id: agents.length + 1, ...corps };
        agents.push(agent);
        return json(agent, 201);
      },
    });
    const wrapper = mount(AcpAgentsScreen);
    await flush();

    await wrapper.get('#acp-agent-name').setValue('mon-agent');
    await wrapper.get('#acp-agent-command').setValue('mon-commande');
    await wrapper.get('#acp-agent-args').setValue('--port\n--verbose');
    await wrapper.get('#acp-agent-env').setValue('LANG=fr_FR.UTF-8');
    await wrapper.get('form').trigger('submit');
    await flush();

    const corps = corpsPost(spy);
    expect(corps.command).toBe('mon-commande');
    // Deux arguments, tels quels — un par ligne.
    expect(corps.args).toEqual(['--port', '--verbose']);
    // Et la variable `NOM=valeur`.
    expect(corps.env).toEqual({ LANG: 'fr_FR.UTF-8' });
  });

  // Scenario: refus
  it('Scenario: refus — le serveur répond 422 : le message est affiché tel quel, la saisie reste', async () => {
    mockServer({
      'GET /api/acp-agents': () => json([]),
      'POST /api/acp-agents': () =>
        json({ error: 'VNL-APP-ACP-010: la commande est invalide' }, 422),
    });
    const wrapper = mount(AcpAgentsScreen);
    await flush();

    await wrapper.get('#acp-agent-name').setValue('mon-agent');
    await wrapper.get('#acp-agent-command').setValue('');
    await wrapper.get('form').trigger('submit');
    await flush();

    // Le refus du serveur est montré tel quel.
    expect(wrapper.text()).toContain('VNL-APP-ACP-010');
    expect(wrapper.text()).toContain('la commande est invalide');
    // Sans perdre la saisie.
    expect((wrapper.get('#acp-agent-name').element as HTMLInputElement).value).toBe('mon-agent');
    // Aucune ligne n'a été créée.
    expect(wrapper.findAll('[data-testid="acp-agent-row"]')).toHaveLength(0);
  });

  // `Must` (AcpAgentsScreen.sdd) : dire, sur l'écran, que le client s'installe et
  // s'authentifie dans le home depuis le terminal d'une sandbox avec une toolchain
  // node, et que les secrets ne se déclarent pas ici.
  it("Must : dit installer et authentifier le client depuis le terminal d'une sandbox, et que les secrets ne se déclarent pas ici", async () => {
    mockServer({ 'GET /api/acp-agents': () => json([]) });
    const wrapper = mount(AcpAgentsScreen);
    await flush();

    expect(wrapper.get('h2').text()).toBe('Agents externes');
    expect(wrapper.text()).toContain(
      'npm install -g --prefix ~/.npm-global @agentclientprotocol/claude-agent-acp',
    );
    expect(wrapper.text()).toContain('Les secrets ne se déclarent pas ici');
  });
});