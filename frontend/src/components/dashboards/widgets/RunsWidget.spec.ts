import { defineComponent, h } from 'vue';
import { mount } from '@vue/test-utils';
import { createMemoryHistory, createRouter } from 'vue-router';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { RunSummary } from '@vanyline/protocol';
import RunsWidget from './RunsWidget.vue';
import { provideDashboardData, type DashboardContext } from '../useDashboardData';

// Scenarios de RunsWidget.sdd. Le widget lit ses runs via `useDashboardData` (une lecture
// par projet sur l'accueil, fusionnées ; ciblée projet ou sandbox ailleurs) : monté sous
// un hôte qui fournit le store, branché sur un `fetch` mocké.

type Responder = (method: string, url: string, init?: RequestInit) => Response | undefined;

function setupFetch(respond: Responder) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
    const method = (init?.method ?? 'GET').toUpperCase();
    const url = typeof input === 'string' ? input : String(input);
    const res = respond(method, url, init);
    if (res !== undefined) return res;
    return new Response('<!doctype html><html></html>', {
      status: 200,
      headers: { 'Content-Type': 'text/html' },
    });
  });
}

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

const settle = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

function createTestRouter() {
  return createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/', component: { template: '<div/>' } },
      { path: '/p/:projectName/runs/:runId', component: { template: '<div/>' } },
      { path: '/:pathMatch(.*)*', component: { template: '<div/>' } },
    ],
  });
}

/** Monte le widget sous un hôte qui fournit les données du tableau (racine d'écran).
 *  Le contexte est transmis en props, comme le fait `WidgetFrame` (câblage). */
function mountWidget(context: DashboardContext = {}, extraProps: Record<string, unknown> = {}) {
  const router = createTestRouter();
  const Host = defineComponent({
    setup() {
      provideDashboardData(context);
      return () =>
        h(RunsWidget, { config: {}, project: context.project, sandbox: context.sandbox, ...extraProps });
    },
  });
  return { wrapper: mount(Host, { global: { plugins: [router] } }), router };
}

/** Run dont le départ est il y a `daysAgo` jours (fenêtre des 14 derniers jours). */
function run(id: string, state: string, daysAgo: number, extra: Partial<RunSummary> = {}): RunSummary {
  const started = new Date(Date.now() - daysAgo * 86_400_000).toISOString();
  return {
    run_id: id,
    workflow: 'owner/demo/wf',
    scope: 'project',
    triggered_by: 'user',
    started_at: started,
    status: { invocation_id: `inv-${id}`, state: state as RunSummary['status']['state'], started_at: started, ended_at: null, error: null },
    ...extra,
  };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('RunsWidget', () => {
  it('Scenario: runs récents — trois runs des deux dernières semaines, avec statut, du plus récent au plus ancien', async () => {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/projects/demo/runs?limit=50&since=14'
        ? json([
            // Rendus du plus ANCIEN au plus récent : le widget affiche du plus récent
            // au plus ancien.
            run('r-ancien', 'Succeeded', 12),
            run('r-moyen', 'Failed', 5),
            run('r-recent', 'Running', 1),
          ])
        : undefined,
    );

    const { wrapper } = mountWidget({ project: 'demo' });
    await settle();

    const lignes = wrapper.findAll('[data-test="run-row"]');
    expect(lignes).toHaveLength(3);
    expect(lignes.map((l) => l.attributes('data-run-id'))).toEqual(['r-recent', 'r-moyen', 'r-ancien']);
    // Statut tel que rendu par l'API, jamais recalculé.
    expect(lignes[0]!.text()).toContain('Running');
    expect(lignes[1]!.text()).toContain('Failed');
    expect(lignes[2]!.text()).toContain('Succeeded');

    // Un run `Running` armé la minuterie du store : démonter coupe la boucle.
    wrapper.unmount();
  });

  it('Scenario: runs d\'une sandbox — sur l\'écran d\'une sandbox, seuls les runs de cette sandbox', async () => {
    const spy = setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1/runs?limit=50&since=14'
        ? json([run('r-sb1', 'Succeeded', 2, { sandbox: 'sb1' })])
        : undefined,
    );

    const { wrapper } = mountWidget({ project: 'demo', sandbox: 'sb1' });
    await settle();

    const lignes = wrapper.findAll('[data-test="run-row"]');
    expect(lignes).toHaveLength(1);
    expect(lignes[0]!.attributes('data-run-id')).toBe('r-sb1');
    // Aucune requête vers une autre sandbox ni vers « tous » : la lecture est ciblée.
    const urls = spy.mock.calls.map(([url]) => String(url));
    expect(urls.filter((u) => u.includes('/runs'))).toEqual(['/api/sandboxes/sb1/runs?limit=50&since=14']);
  });

  it("Scenario: état vide — aucun run : « aucun run »", async () => {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/projects/demo/runs?limit=50&since=14' ? json([]) : undefined,
    );

    const { wrapper } = mountWidget({ project: 'demo' });
    await settle();

    expect(wrapper.find('[data-test="run-row"]').exists()).toBe(false);
    expect(wrapper.get('[data-test="runs-empty"]').text()).toContain('Aucun run');
  });

  it('Scenario: déclencheur — un run dont triggered_by vaut manual montre son déclencheur sur sa ligne', async () => {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/projects/demo/runs?limit=50&since=14'
        ? json([
            run('r-manuel', 'Succeeded', 2, { triggered_by: 'manual' }),
            run('r-user', 'Succeeded', 1, { triggered_by: 'user' }),
          ])
        : undefined,
    );

    const { wrapper } = mountWidget({ project: 'demo' });
    await settle();

    // Chaque run montre son déclencheur (comme l'ancienne liste de runs).
    const lignes = wrapper.findAll('[data-test="run-row"]');
    expect(lignes).toHaveLength(2);
    expect(lignes[0]!.get('[data-test="run-triggered"]').text()).toBe('user');
    expect(lignes[1]!.get('[data-test="run-triggered"]').text()).toBe('manual');
  });

  it('Scenario: runs de l\'accueil — runs des projets fusionnés, triés, chacun avec son projet et menant au run de SON projet', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects') {
        return json([{ metadata: { name: 'demo' } }, { metadata: { name: 'autre' } }]);
      }
      if (method === 'GET' && url === '/api/projects/demo/runs?limit=50&since=14') {
        return json([run('r-demo', 'Succeeded', 3)]);
      }
      if (method === 'GET' && url === '/api/projects/autre/runs?limit=50&since=14') {
        return json([run('r-autre', 'Succeeded', 1)]);
      }
      return undefined;
    });

    const { wrapper, router } = mountWidget({});
    await settle();

    const lignes = wrapper.findAll('[data-test="run-row"]');
    // Deux runs, du plus récent au plus ancien, chacun portant le nom de son projet.
    expect(lignes.map((l) => l.attributes('data-run-id'))).toEqual(['r-autre', 'r-demo']);
    expect(lignes[0]!.text()).toContain('autre');
    expect(lignes[1]!.text()).toContain('demo');

    // Un run mène au run de SON projet.
    await lignes[0]!.get('[data-test="run-open"]').trigger('click');
    await settle();
    expect(router.currentRoute.value.path).toBe('/p/autre/runs/r-autre');
    await lignes[1]!.get('[data-test="run-open"]').trigger('click');
    await settle();
    expect(router.currentRoute.value.path).toBe('/p/demo/runs/r-demo');
  });

  it('moteur indisponible : le 503 est un message dédié, sans erreur brute', async () => {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/projects/demo/runs?limit=50&since=14'
        ? json({ error: 'VNL-WKF-002: moteur de workflow non configuré' }, 503)
        : undefined,
    );

    const { wrapper } = mountWidget({ project: 'demo' });
    await settle();

    expect(wrapper.text()).toContain('Moteur de workflow indisponible');
    expect(wrapper.text()).not.toContain('VNL-WKF-002');
  });

  it('Scenario: en-tête et vide du bloc — en-tête « Derniers runs », vide en UNE ligne discrète', async () => {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/projects/demo/runs?limit=50&since=14' ? json([]) : undefined,
    );

    const { wrapper } = mountWidget({ project: 'demo' });
    await settle();

    // En-tête du bloc (WidgetHeader) : titre en h2.
    expect(wrapper.get('h2').text()).toBe('Derniers runs');
    // Le widget runs n'a pas d'action d'ajout : pas de bouton « + ».
    expect(wrapper.find('button[aria-label]').exists()).toBe(false);

    // Le vide tient en UNE ligne discrète, sans grand cadre : un <p>, pas de carte.
    const vide = wrapper.get('[data-test="runs-empty"]');
    expect(vide.text()).toContain('Aucun run');
    expect(vide.element.tagName).toBe('P');
  });
});