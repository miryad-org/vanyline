import { afterEach, describe, expect, it, vi } from 'vitest';
import { mount } from '@vue/test-utils';
import AgentChoicesScreen from './AgentChoicesScreen.vue';

// Scenarios de AgentChoicesScreen.sdd (« Projets »). Le mock imite le VRAI serveur :
// listes paginées {items, page, per_page, total_items, total_pages} pour les ressources
// miryad-core, corps d'erreur JSON {error} pour l'app, et toute route inconnue rend une
// page HTML en 200 (fallback SPA de l'app).

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

/** Page miryad-core (`query::PagedResult`). */
function paged(items: unknown[]): unknown {
  return { items, page: 1, per_page: 100, total_items: items.length, total_pages: 1 };
}

function mockServer(routes: Record<string, () => Response>) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
    const method = (init?.method ?? 'GET').toUpperCase();
    const url = typeof input === 'string' ? input : String(input);
    const route = routes[`${method} ${url.split('?')[0]}`];
    if (route) return route();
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

/** Ligne d'agent (privée ou catalogue) telle que rendue par miryad-core. */
const AGENT = (name: string, kind: string): Record<string, unknown> => ({
  id: 1,
  agent_id: name,
  kind,
  profile: 'p',
  definition: { id: name, kind, prompt: '' },
  created_at: '2026-12-01T00:00:00Z',
});

const CHOIX_VIDE = {
  defaults: { config: null, home: null, project: null, sandbox: null },
  projects: {},
};

/** Contexte personnel (`lymaille_contexts`) rendu par miryad-core. */
const CTX_PERSONNEL = (name: string): Record<string, unknown> => ({
  id: 1,
  name,
  context: { name },
  context_type: null,
  created_at: '2026-12-01T00:00:00Z',
});

/** Contexte du catalogue (`lymaille_catalog_contexts`) — nom porté avec le préfixe `G_`. */
const CTX_CATALOGUE = (name: string): Record<string, unknown> => ({
  id: 2,
  name,
  context: { name },
  context_type: null,
  created_at: '2026-12-01T00:00:00Z',
});

/** Ligne `project-contexts` (au plus une par propriétaire, projet, emplacement). */
const LIGNE_CTX = (id: number, project: string, slot: string, context: string): Record<string, unknown> => ({
  id,
  owner_id: 1,
  project,
  slot,
  context,
  created_at: '2026-12-01T00:00:00Z',
});

/** Routes de lecture des contextes (Page « Projets » : lignes attribuées vides, contexte
 *  personnel et du catalogue vides) — à étaler dans chaque mock. */
const CTX_ROUTES: Record<string, () => Response> = {
  'GET /api/v1/project-contexts': () => json(paged([])),
  'GET /api/v1/lymaille_contexts': () => json(paged([])),
  'GET /api/v1/lymaille_catalog_contexts': () => json(paged([])),
};

function optionsOf(wrapper: ReturnType<typeof mount>, label: string): string[] {
  return wrapper
    .get(`select[aria-label="Agent — ${label}"]`)
    .findAll('option')
    .map((o) => (o.element as HTMLOptionElement).value);
}

describe('AgentChoicesScreen — listes', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  // Scenario: listes filtrées par nature
  it('listes filtrées par nature : « Configuration » propose l\'agent Config, les autres l\'agent Work, aucune le sous-agent', async () => {
    mockServer({
      ...CTX_ROUTES,
      'GET /api/agent-choices': () => json(CHOIX_VIDE),
      'GET /api/projects': () => json([]),
      'GET /api/v1/lymaille_agents': () =>
        json(paged([AGENT('a-cfg', 'config'), AGENT('a-work', 'work'), AGENT('a-sub', 'sub')])),
      'GET /api/v1/lymaille_catalog_agents': () => json(paged([])),
    });
    const wrapper = mount(AgentChoicesScreen);
    await flush();

    const config = optionsOf(wrapper, 'Configuration');
    expect(config).toContain('a-cfg');
    expect(config).not.toContain('a-work');
    expect(config).not.toContain('a-sub');

    for (const label of ['Accueil', 'Projet', 'Sandbox']) {
      const options = optionsOf(wrapper, label);
      expect(options, `liste « ${label} »`).toContain('a-work');
      expect(options, `liste « ${label} »`).not.toContain('a-cfg');
      expect(options, `liste « ${label} »`).not.toContain('a-sub');
    }
  });

  it('dit que le changement vaut pour les nouvelles conversations', async () => {
    mockServer({
      ...CTX_ROUTES,
      'GET /api/agent-choices': () => json(CHOIX_VIDE),
      'GET /api/projects': () => json([]),
      'GET /api/v1/lymaille_agents': () => json(paged([])),
      'GET /api/v1/lymaille_catalog_agents': () => json(paged([])),
    });
    const wrapper = mount(AgentChoicesScreen);
    await flush();
    expect(wrapper.text()).toContain('nouvelles conversations');
  });
});

describe('AgentChoicesScreen — enregistrer', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  // Scenario: enregistrer un choix de projet
  it('enregistrer un choix de projet : PUT /api/agent-choices avec { slot: "project", project: "p", agent }', async () => {
    const spy = mockServer({
      ...CTX_ROUTES,
      'GET /api/agent-choices': () => json(CHOIX_VIDE),
      'GET /api/projects': () => json([{ metadata: { name: 'p' } }]),
      'GET /api/v1/lymaille_agents': () => json(paged([AGENT('a-work', 'work')])),
      'GET /api/v1/lymaille_catalog_agents': () => json(paged([])),
      'PUT /api/agent-choices': () => new Response(null, { status: 204 }),
    });
    const wrapper = mount(AgentChoicesScreen);
    await flush();

    await wrapper.get('select[aria-label="Agent — Projet de p"]').setValue('a-work');
    await flush();

    const put = spy.mock.calls.find(
      ([u, i]) => u === '/api/agent-choices' && i?.method === 'PUT',
    );
    expect(put).toBeDefined();
    expect(JSON.parse(String(put![1]?.body))).toEqual({
      slot: 'project',
      project: 'p',
      agent: 'a-work',
    });
  });

  // Scenario: revenir à l'héritage
  it('revenir à l\'héritage : PUT /api/agent-choices avec agent: null', async () => {
    const spy = mockServer({
      ...CTX_ROUTES,
      'GET /api/agent-choices': () =>
        json({
          defaults: { config: null, home: 'a-work', project: null, sandbox: null },
          projects: {},
        }),
      'GET /api/projects': () => json([]),
      'GET /api/v1/lymaille_agents': () => json(paged([AGENT('a-work', 'work')])),
      'GET /api/v1/lymaille_catalog_agents': () => json(paged([])),
      'PUT /api/agent-choices': () => new Response(null, { status: 204 }),
    });
    const wrapper = mount(AgentChoicesScreen);
    await flush();

    // Le choix enregistré est préchargé ; la première option (héritage) le retire.
    const select = wrapper.get('select[aria-label="Agent — Accueil"]');
    expect((select.element as HTMLSelectElement).value).toBe('a-work');
    await select.setValue('');
    await flush();

    const put = spy.mock.calls.find(
      ([u, i]) => u === '/api/agent-choices' && i?.method === 'PUT',
    );
    expect(put).toBeDefined();
    expect(JSON.parse(String(put![1]?.body))).toEqual({
      slot: 'home',
      project: null,
      agent: null,
    });
  });

  it('un refus est affiché tel quel et la liste revient à la valeur enregistrée', async () => {
    mockServer({
      ...CTX_ROUTES,
      'GET /api/agent-choices': () =>
        json({
          defaults: { config: null, home: 'a-work', project: null, sandbox: null },
          projects: {},
        }),
      'GET /api/projects': () => json([]),
      'GET /api/v1/lymaille_agents': () => json(paged([AGENT('a-work', 'work'), AGENT('b-work', 'work')])),
      'GET /api/v1/lymaille_catalog_agents': () => json(paged([])),
      'PUT /api/agent-choices': () =>
        json({ error: 'VNL-APP-AGC-012: agent inutilisable' }, 422),
    });
    const wrapper = mount(AgentChoicesScreen);
    await flush();

    await wrapper.get('select[aria-label="Agent — Accueil"]').setValue('b-work');
    await flush();

    expect(wrapper.text()).toContain('VNL-APP-AGC-012');
    const select = wrapper.get('select[aria-label="Agent — Accueil"]');
    expect((select.element as HTMLSelectElement).value).toBe('a-work');
  });

  it('signale un choix dont l\'agent n\'existe plus, avec ce qui s\'applique à sa place', async () => {
    mockServer({
      ...CTX_ROUTES,
      'GET /api/agent-choices': () =>
        json({
          defaults: { config: null, home: 'fantome', project: null, sandbox: null },
          projects: {},
        }),
      'GET /api/projects': () => json([]),
      'GET /api/v1/lymaille_agents': () => json(paged([AGENT('a-work', 'work')])),
      'GET /api/v1/lymaille_catalog_agents': () => json(paged([])),
    });
    const wrapper = mount(AgentChoicesScreen);
    await flush();

    expect(wrapper.text()).toContain('fantome');
    expect(wrapper.text()).toContain("n'existe plus");
    expect(wrapper.text()).toContain('G_home');
  });
});

describe('AgentChoicesScreen — regroupement par défaut / par projet', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  // Scenario: groupés par projet
  it('groupés par projet : « Par défaut » porte quatre listes ; « Par projet » a une ligne p et une ligne q, chacune deux listes', async () => {
    mockServer({
      ...CTX_ROUTES,
      'GET /api/agent-choices': () => json(CHOIX_VIDE),
      'GET /api/projects': () => json([{ metadata: { name: 'p' } }, { metadata: { name: 'q' } }]),
      'GET /api/v1/lymaille_agents': () => json(paged([AGENT('a-work', 'work')])),
      'GET /api/v1/lymaille_catalog_agents': () => json(paged([])),
    });
    const wrapper = mount(AgentChoicesScreen);
    await flush();

    // Titres de groupe en h3, dans l'ordre.
    expect(wrapper.findAll('h3').map((h) => h.text())).toEqual(['Par défaut', 'Par projet']);

    // « Par défaut » : quatre listes, une par emplacement.
    const defaut = wrapper.get('[data-testid="groupe-defaut"]');
    expect(
      defaut.findAll('select').map((s) => s.attributes('aria-label')),
    ).toEqual([
      'Agent — Configuration',
      'Agent — Accueil',
      'Agent — Projet',
      'Agent — Sandbox',
    ]);

    // « Par projet » : un tableau, une ligne par projet, chacune deux listes.
    const projet = wrapper.get('[data-testid="groupe-projet"]');
    expect(projet.find('table').exists(), 'tableau « Par projet »').toBe(true);
    expect(projet.findAll('thead th').map((th) => th.text())).toEqual([
      '',
      'Conversation de projet',
      'Conversation de sandbox',
    ]);
    const lignes = projet.findAll('tbody tr');
    expect(lignes).toHaveLength(2);
    const noms = ['p', 'q'];
    lignes.forEach((ligne, i) => {
      expect(ligne.get('th').text(), `ligne ${noms[i]}`).toBe(noms[i]);
      // Deux listes d'agents par emplacement (le Scenario « groupés par projet »), plus —
      // Page « Projets » — une liste « Contexte » par emplacement.
      const labels = ligne.findAll('select').map((s) => s.attributes('aria-label'));
      expect(
        labels.filter((l) => l?.startsWith('Agent —')),
        `listes d'agents de ${noms[i]}`,
      ).toEqual([`Agent — Projet de ${noms[i]}`, `Agent — Sandbox de ${noms[i]}`]);
      expect(
        labels.filter((l) => l?.startsWith('Contexte —')),
        `listes de contexte de ${noms[i]}`,
      ).toEqual([`Contexte — Projet de ${noms[i]}`, `Contexte — Sandbox de ${noms[i]}`]);
    });
  });

  // Scenario: aucun projet
  it('aucun projet : seul « Par défaut » est affiché', async () => {
    mockServer({
      ...CTX_ROUTES,
      'GET /api/agent-choices': () => json(CHOIX_VIDE),
      'GET /api/projects': () => json([]),
      'GET /api/v1/lymaille_agents': () => json(paged([AGENT('a-work', 'work')])),
      'GET /api/v1/lymaille_catalog_agents': () => json(paged([])),
    });
    const wrapper = mount(AgentChoicesScreen);
    await flush();

    expect(wrapper.findAll('h3').map((h) => h.text())).toEqual(['Par défaut']);
    expect(wrapper.find('[data-testid="groupe-projet"]').exists()).toBe(false);
    expect(wrapper.find('table').exists()).toBe(false);
    expect(wrapper.findAll('select')).toHaveLength(4);
  });
});

// Page « Projets » (AgentChoicesScreen.sdd, `FR-27`) : l'écran s'intitule « Projets » ;
// chaque ligne de projet porte, par emplacement, une liste « Contexte » (aucun, les
// contextes personnels, ceux du catalogue) lue et écrite par la ressource
// `project-contexts`.
describe('AgentChoicesScreen — Page « Projets »', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  /** Routes d'un écran portant le projet p (contextes vides par défaut). */
  function routesProjet(extra: Record<string, () => Response> = {}): Record<string, () => Response> {
    return {
      ...CTX_ROUTES,
      'GET /api/agent-choices': () => json(CHOIX_VIDE),
      'GET /api/projects': () => json([{ metadata: { name: 'p' } }]),
      'GET /api/v1/lymaille_agents': () => json(paged([])),
      'GET /api/v1/lymaille_catalog_agents': () => json(paged([])),
      ...extra,
    };
  }

  /** Valeur affichée d'une liste (le contrat lie la liste à la valeur enregistrée). */
  function valeurDe(wrapper: ReturnType<typeof mount>, ariaLabel: string): string {
    return (wrapper.get(`select[aria-label="${ariaLabel}"]`).element as HTMLSelectElement).value;
  }

  // Page « Projets » : l'écran s'intitule « Projets ».
  it("l'écran s'intitule « Projets »", async () => {
    mockServer(routesProjet());
    const wrapper = mount(AgentChoicesScreen);
    await flush();
    expect(wrapper.get('h2').text()).toBe('Projets');
  });

  // Chaque ligne de projet porte, par emplacement, une liste « Contexte ».
  it('chaque emplacement d\'un projet porte une liste « Contexte » : « Aucun » d\'abord, puis les contextes personnels et ceux du catalogue', async () => {
    mockServer(
      routesProjet({
        'GET /api/v1/lymaille_contexts': () => json(paged([CTX_PERSONNEL('forge')])),
        'GET /api/v1/lymaille_catalog_contexts': () => json(paged([CTX_CATALOGUE('G_partage')])),
      }),
    );
    const wrapper = mount(AgentChoicesScreen);
    await flush();

    for (const emplacement of ['Projet de p', 'Sandbox de p']) {
      const options = wrapper
        .get(`select[aria-label="Contexte — ${emplacement}"]`)
        .findAll('option')
        .map((o) => (o.element as HTMLOptionElement).value);
      expect(options, `liste « ${emplacement} »`).toEqual(['', 'G_partage', 'forge']);
    }
    // Les listes du groupe « Par défaut » ne portent pas de contexte.
    expect(wrapper.find('select[aria-label^="Contexte — Configuration"]').exists()).toBe(false);
  });

  // La liste est LUE par la ressource `project-contexts` : la ligne enregistrée est
  // pré-sélectionnée.
  it('la ligne project-contexts enregistrée pré-sélectionne la liste de son emplacement', async () => {
    mockServer(
      routesProjet({
        'GET /api/v1/project-contexts': () => json(paged([LIGNE_CTX(7, 'p', 'project', 'forge')])),
        'GET /api/v1/lymaille_contexts': () => json(paged([CTX_PERSONNEL('forge')])),
      }),
    );
    const wrapper = mount(AgentChoicesScreen);
    await flush();

    expect(valeurDe(wrapper, 'Contexte — Projet de p')).toBe('forge');
    expect(valeurDe(wrapper, 'Contexte — Sandbox de p')).toBe('');
  });

  // Scenario: attribuer et retirer un contexte
  it('attribuer et retirer un contexte : la ligne project-contexts est créée puis supprimée', async () => {
    const spy = mockServer(
      routesProjet({
        'GET /api/v1/lymaille_contexts': () => json(paged([CTX_PERSONNEL('forge')])),
        'POST /api/v1/project-contexts': () => json(LIGNE_CTX(7, 'p', 'project', 'forge')),
        'DELETE /api/v1/project-contexts/7': () => new Response(null, { status: 204 }),
      }),
    );
    const wrapper = mount(AgentChoicesScreen);
    await flush();

    // Attribution : « forge » pour les conversations de projet de p.
    await wrapper.get('select[aria-label="Contexte — Projet de p"]').setValue('forge');
    await flush();

    const post = spy.mock.calls.find(
      ([u, i]) => u === '/api/v1/project-contexts' && i?.method === 'POST',
    );
    expect(post).toBeDefined();
    expect(JSON.parse(String(post![1]?.body))).toMatchObject({
      project: 'p',
      slot: 'project',
      context: 'forge',
    });
    expect(valeurDe(wrapper, 'Contexte — Projet de p')).toBe('forge');

    // Retrait : « aucun » supprime la ligne.
    await wrapper.get('select[aria-label="Contexte — Projet de p"]').setValue('');
    await flush();

    const del = spy.mock.calls.find(
      ([u, i]) => u === '/api/v1/project-contexts/7' && i?.method === 'DELETE',
    );
    expect(del).toBeDefined();
    expect(valeurDe(wrapper, 'Contexte — Projet de p')).toBe('');
  });

  // Changer le contexte d'une ligne enregistrée : `PUT` de la ligne (au plus une ligne par
  // emplacement — jamais une seconde création).
  it('changer le contexte d\'une ligne enregistrée : PUT de la ligne avec le nouveau contexte', async () => {
    const spy = mockServer(
      routesProjet({
        'GET /api/v1/project-contexts': () => json(paged([LIGNE_CTX(7, 'p', 'project', 'forge')])),
        'GET /api/v1/lymaille_contexts': () =>
          json(paged([CTX_PERSONNEL('forge'), CTX_PERSONNEL('autre')])),
        'GET /api/v1/project-contexts/7': () => json(LIGNE_CTX(7, 'p', 'project', 'forge')),
        'PUT /api/v1/project-contexts/7': () => json(LIGNE_CTX(7, 'p', 'project', 'autre')),
      }),
    );
    const wrapper = mount(AgentChoicesScreen);
    await flush();

    await wrapper.get('select[aria-label="Contexte — Projet de p"]').setValue('autre');
    await flush();

    const put = spy.mock.calls.find(
      ([u, i]) => u === '/api/v1/project-contexts/7' && i?.method === 'PUT',
    );
    expect(put).toBeDefined();
    expect(JSON.parse(String(put![1]?.body))).toMatchObject({
      project: 'p',
      slot: 'project',
      context: 'autre',
    });
    expect(valeurDe(wrapper, 'Contexte — Projet de p')).toBe('autre');
  });

  // Un refus est affiché tel quel et la liste revient à la valeur enregistrée.
  it('un refus de project-contexts est affiché tel quel et la liste revient à la valeur enregistrée', async () => {
    mockServer(
      routesProjet({
        'GET /api/v1/lymaille_contexts': () => json(paged([CTX_PERSONNEL('forge')])),
        'POST /api/v1/project-contexts': () =>
          json({ error: 'VNL-APP-PCX-002: contexte inutilisable' }, 422),
      }),
    );
    const wrapper = mount(AgentChoicesScreen);
    await flush();

    await wrapper.get('select[aria-label="Contexte — Projet de p"]').setValue('forge');
    await flush();

    expect(wrapper.text()).toContain('VNL-APP-PCX-002');
    expect(valeurDe(wrapper, 'Contexte — Projet de p')).toBe('');
  });
});