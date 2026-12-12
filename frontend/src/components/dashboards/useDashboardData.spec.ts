import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { effectScope, type EffectScope } from 'vue';
import { provideDashboardData } from './useDashboardData';
import type { DashboardContext, DashboardData } from './useDashboardData';
import type { RunSummary } from '@vanyline/protocol';

// Scenarios de useDashboardData.sdd. Le mock imite le VRAI serveur : listes /api/projects
// et /api/sandboxes (tableau ou page), runs via /api/projects/{p}/runs?limit=&since=,
// santé via /api/sandboxes/{n}/code-health, 503 du moteur en corps JSON {"error": "…"} ;
// toute route inconnue rend une page HTML en 200 (fallback SPA).

type Responder = (method: string, url: string) => Response | Promise<Response> | undefined;

function setupFetch(respond: Responder) {
  const spy = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
    const method = (init?.method ?? 'GET').toUpperCase();
    const url = typeof input === 'string' ? input : String(input);
    const res = respond(method, url);
    if (res !== undefined) return res;
    return new Response('<!doctype html><html></html>', {
      status: 200,
      headers: { 'Content-Type': 'text/html' },
    });
  });
  return spy;
}

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

function run(id: string, state: string, startedAt = '2026-12-11T10:00:00Z'): RunSummary {
  return {
    run_id: id,
    workflow: 'owner/demo/wf',
    scope: 'project',
    triggered_by: 'user',
    started_at: startedAt,
    status: {
      invocation_id: `inv-${id}`,
      state: state as RunSummary['status']['state'],
      started_at: startedAt,
      ended_at: null,
      error: null,
    },
  };
}

/** Laisse passer les promesses en attente (timers réels). */
const settle = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

// Le store s'abonne aux événements `project`/`sandbox` du hub via les fonctions
// d'enregistrement de useSandboxState ; on capture celles des événements `project`
// pour simuler un événement du flux sans WebSocket.
const hooks = vi.hoisted(() => ({ projectRefresh: [] as Array<() => void> }));
vi.mock('../../composables/useSandboxState', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../composables/useSandboxState')>();
  return {
    ...actual,
    registerProjectRefresh: vi.fn((fn: () => void) => {
      hooks.projectRefresh.push(fn);
    }),
    unregisterProjectRefresh: vi.fn(),
    registerRefresh: vi.fn(),
    unregisterRefresh: vi.fn(),
  };
});

beforeEach(() => {
  hooks.projectRefresh.length = 0;
});

/** Monte le store dans une portée (comme le fait un écran) pour que le nettoyage
 *  (`onScopeDispose`) libère minuteries, écouteurs et abonnements du hub. */
const scopes: EffectScope[] = [];
function start(context: DashboardContext): DashboardData {
  const scope = effectScope();
  scopes.push(scope);
  return scope.run(() => provideDashboardData(context)) as DashboardData;
}

afterEach(() => {
  for (const scope of scopes.splice(0)) scope.stop();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe('useDashboardData', () => {
  it('Scenario: une requête pour plusieurs widgets — deux lectures de sandboxes(\'demo\') n\'émètent qu\'une seule lecture', async () => {
    const spy = setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes'
        ? json([{ metadata: { name: 'sb1' }, spec: { project: 'demo' }, status: { phase: 'Running' } }])
        : undefined,
    );

    const data = start({ project: 'demo' });
    const a = data.sandboxes('demo');
    const b = data.sandboxes('demo');
    await settle();

    const reads = spy.mock.calls.filter(([url]) => url === '/api/sandboxes');
    expect(reads).toHaveLength(1);
    expect(a.value).toStrictEqual(b.value);
    expect(a.value).toMatchObject({ status: 'ready' });
  });

  it('Scenario: runs interrogés tant qu\'un run est actif — relecture à 10 s pendant, plus après', async () => {
    vi.useFakeTimers();
    let actif = true;
    const spy = setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects/demo/runs?limit=50&since=14') {
        return json([run('r1', actif ? 'Running' : 'Succeeded')]);
      }
      return undefined;
    });

    const data = start({ project: 'demo' });
    const runs = data.runs({ project: 'demo' });
    await vi.advanceTimersByTimeAsync(0);
    expect(runs.value).toMatchObject({ status: 'ready' });
    expect(spy).toHaveBeenCalledTimes(1);

    // Un run actif : une relecture à 10 s, qui rend Succeeded et coupe la boucle.
    actif = false;
    await vi.advanceTimersByTimeAsync(10_000);
    expect(spy).toHaveBeenCalledTimes(2);

    // Plus aucun run actif : plus aucune relecture.
    await vi.advanceTimersByTimeAsync(60_000);
    expect(spy).toHaveBeenCalledTimes(2);
  });

  it('Scenario: moteur indisponible — le 503 est un état porté, pas une erreur brute', async () => {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/projects/demo/workflows'
        ? json({ error: 'VNL-WKF-002: moteur de workflow non configuré' }, 503)
        : undefined,
    );

    const data = start({ project: 'demo' });
    const workflows = data.workflows('demo');
    await settle();

    expect(workflows.value).toStrictEqual({ status: 'engine-unavailable' });
  });

  it('Scenario: clone terminé sans rechargement — l\'événement project relit et project(name) passe à cloné', async () => {
    let cloné = false;
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects/demo') {
        return json({ metadata: { name: 'demo' }, spec: { repoUrl: 'https://x' }, status: { cloned: cloné } });
      }
      return undefined;
    });

    const data = start({ project: 'demo' });
    const projet = data.project('demo');
    await settle();
    expect(projet.value).toMatchObject({ status: 'ready' });
    expect(projet.value.status === 'ready' && projet.value.value.status?.cloned).toBe(false);

    // Événement `project` du flux : le store a enregistré une relecture.
    cloné = true;
    for (const fn of hooks.projectRefresh) fn();
    await settle();

    expect(projet.value.status === 'ready' && projet.value.value.status?.cloned).toBe(true);
  });

  it('runs sans projet ni sandbox : une lecture par projet, fusionnées, triées, chacune portant son projet', async () => {
    const spy = setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects') {
        return json([{ metadata: { name: 'demo' } }, { metadata: { name: 'autre' } }, { metadata: { name: 'casse' } }]);
      }
      if (method === 'GET' && url === '/api/projects/demo/runs?limit=50&since=14') {
        return json([run('r-demo', 'Succeeded', '2026-12-11T09:00:00Z')]);
      }
      if (method === 'GET' && url === '/api/projects/autre/runs?limit=50&since=14') {
        return json([run('r-autre', 'Succeeded', '2026-12-11T11:00:00Z')]);
      }
      if (method === 'GET' && url === '/api/projects/casse/runs?limit=50&since=14') {
        return json({ error: 'panne' }, 500);
      }
      return undefined;
    });

    const data = start({});
    const runs = data.runs();
    await settle();

    expect(runs.value).toMatchObject({ status: 'ready' });
    if (runs.value.status !== 'ready') return;
    // Tri du plus récent au plus ancien, chaque run portant son projet.
    expect(runs.value.value.map((r) => r.run_id)).toEqual(['r-autre', 'r-demo']);
    expect(runs.value.value.map((r) => r.project)).toEqual(['autre', 'demo']);
    // Un projet en échec n'efface pas les autres.
    expect(spy.mock.calls.some(([url]) => url === '/api/projects/casse/runs?limit=50&since=14')).toBe(true);
  });

  it('codeHealth : 10 s pendant computing/stale, 30 s sinon', async () => {
    vi.useFakeTimers();
    let phase = 'computing';
    const spy = setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/sandboxes/sb1/code-health') {
        return json({ phase, report: null, summary: null });
      }
      return undefined;
    });

    const data = start({ sandbox: 'sb1' });
    const sante = data.codeHealth('sb1');
    await vi.advanceTimersByTimeAsync(0);
    expect(sante.value).toMatchObject({ status: 'ready' });
    expect(spy).toHaveBeenCalledTimes(1);

    // Phase `computing` : relecture à 10 s ; cette lecture rend `fresh`.
    phase = 'fresh';
    await vi.advanceTimersByTimeAsync(10_000);
    expect(spy).toHaveBeenCalledTimes(2);

    // Phase fraîche : plus de relecture à 10 s, la suivante est à 30 s.
    await vi.advanceTimersByTimeAsync(10_000);
    expect(spy).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(20_000);
    expect(spy).toHaveBeenCalledTimes(3);
  });

  it('codeHealth : l\'interrogation s\'arrête quand l\'onglet est masqué', async () => {
    vi.useFakeTimers();
    const spy = setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1/code-health'
        ? json({ phase: 'computing', report: null, summary: null })
        : undefined,
    );

    const data = start({ sandbox: 'sb1' });
    data.codeHealth('sb1');
    await vi.advanceTimersByTimeAsync(0);
    expect(spy).toHaveBeenCalledTimes(1);

    Object.defineProperty(document, 'visibilityState', { value: 'hidden', configurable: true });
    document.dispatchEvent(new Event('visibilitychange'));
    await vi.advanceTimersByTimeAsync(60_000);
    expect(spy).toHaveBeenCalledTimes(1);

    Object.defineProperty(document, 'visibilityState', { value: 'visible', configurable: true });
    document.dispatchEvent(new Event('visibilitychange'));
    await vi.advanceTimersByTimeAsync(0);
    expect(spy).toHaveBeenCalledTimes(2);
  });

  it('sandboxes : les phases en direct du flux priment sur le statut lu', async () => {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes'
        ? json([
            { metadata: { name: 'sb1' }, spec: { project: 'demo' }, status: { phase: 'Pending' } },
            { metadata: { name: 'sb2' }, spec: { project: 'autre' }, status: { phase: 'Running' } },
          ])
        : undefined,
    );

    const data = start({});
    const toutes = data.sandboxes();
    await settle();
    if (toutes.value.status !== 'ready') throw new Error('liste non prête');
    expect(toutes.value.value).toHaveLength(2);

    const duProjet = data.sandboxes('demo');
    expect(duProjet.value.status === 'ready' && duProjet.value.value).toHaveLength(1);
    expect(duProjet.value.status === 'ready' && duProjet.value.value[0]?.metadata.name).toBe('sb1');
  });

  it('Scenario: relecture sans squelette — une clé ready reste ready pendant la relecture, avec les anciennes données ; en cas d\'échec, les anciennes données et l\'erreur', async () => {
    let lecture = 0;
    // Remplacé par le responder dès qu'une relecture est retenue (exécuteur synchrone).
    let relancer: (res: Response) => void = () => {};
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects') {
        lecture += 1;
        if (lecture === 1) return json([{ metadata: { name: 'demo' } }]);
        // Toute relecture est retenue : le test la relâche (succès ou échec).
        return new Promise<Response>((resolve) => {
          relancer = (res) => resolve(res);
        });
      }
      return undefined;
    });

    const data = start({});
    const projets = data.projects();
    await settle();
    expect(projets.value).toMatchObject({ status: 'ready' });

    // Relecture forcée (sondage, événement du flux, geste) : JAMAIS `loading`.
    void data.refresh('projects');
    await settle();
    expect(projets.value.status, 'l\'état reste ready pendant la relecture').toBe('ready');
    expect(projets.value.status === 'ready' && projets.value.value).toHaveLength(1);

    // Succès : les nouvelles données arrivent, sans squelette.
    relancer?.(json([{ metadata: { name: 'demo' } }, { metadata: { name: 'autre' } }]));
    await settle();
    expect(projets.value.status === 'ready' && projets.value.value).toHaveLength(2);
    expect(projets.value.status === 'ready' && projets.value.error).toBeUndefined();

    // Échec de la relecture suivante : les anciennes données sont conservées, avec l'erreur.
    void data.refresh('projects');
    await settle();
    expect(projets.value.status, 'toujours ready pendant la relecture en échec').toBe('ready');
    relancer?.(json({ error: 'panne' }, 500));
    await settle();
    expect(projets.value.status).toBe('ready');
    if (projets.value.status !== 'ready') return;
    expect(projets.value.value).toHaveLength(2);
    expect(projets.value.error, 'l\'erreur accompagne les anciennes données').toBeTruthy();
  });

  it('Scenario: runs d\'une sandbox interrogés — un run Suspended compte comme actif, relecture à 10 s puis plus', async () => {
    vi.useFakeTimers();
    let actif = true;
    const spy = setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/sandboxes/sb1/runs?limit=50&since=14') {
        return json([run('r1', actif ? 'Suspended' : 'Succeeded')]);
      }
      return undefined;
    });

    const data = start({ sandbox: 'sb1' });
    const runs = data.runs({ sandbox: 'sb1' });
    await vi.advanceTimersByTimeAsync(0);
    expect(runs.value).toMatchObject({ status: 'ready' });
    expect(spy).toHaveBeenCalledTimes(1);

    // Un run `Suspended` est actif : une relecture à 10 s, qui rend Succeeded et coupe la boucle.
    actif = false;
    await vi.advanceTimersByTimeAsync(10_000);
    expect(spy).toHaveBeenCalledTimes(2);

    // Plus aucun run actif : plus aucune relecture.
    await vi.advanceTimersByTimeAsync(60_000);
    expect(spy).toHaveBeenCalledTimes(2);
  });

  it('Scenario: fin de tour — refreshAfterTurn() relit les clés workflows et runs déjà lues, les autres non', async () => {
    const spy = setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects/demo/workflows') return json([]);
      if (method === 'GET' && url === '/api/projects/demo/runs?limit=50&since=14') return json([]);
      if (method === 'GET' && url === '/api/projects') return json([{ metadata: { name: 'demo' } }]);
      if (method === 'GET' && url === '/api/sandboxes') return json([]);
      return undefined;
    });

    const data = start({ project: 'demo' });
    data.workflows('demo');
    data.runs({ project: 'demo' });
    // Lu elles aussi, mais pas concernées par un fin de tour.
    data.projects();
    data.sandboxes('demo');
    await settle();

    const nb = (url: string): number =>
      spy.mock.calls.filter(([u]) => u === url).length;
    expect(nb('/api/projects/demo/workflows')).toBe(1);
    expect(nb('/api/projects/demo/runs?limit=50&since=14')).toBe(1);

    await data.refreshAfterTurn();

    expect(nb('/api/projects/demo/workflows'), 'workflows relu').toBe(2);
    expect(nb('/api/projects/demo/runs?limit=50&since=14'), 'runs relu').toBe(2);
    expect(nb('/api/projects'), 'projects non relu').toBe(1);
    expect(nb('/api/sandboxes'), 'sandboxes non relu').toBe(1);
  });
});