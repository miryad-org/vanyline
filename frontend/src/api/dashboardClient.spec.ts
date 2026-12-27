import { afterEach, describe, expect, it, vi } from 'vitest';
import { createApiClient } from './client';
import { createResourceClient } from './resourceClient';
import { DashboardError, createDashboardClient, isDuplicateCustom } from './dashboardClient';
import type { DashboardDef, DashboardView, Resolved } from '@vanyline/protocol';

// Scenarios de dashboardClient.sdd. Le mock imite le VRAI serveur : la résolution
// (miryad-core `src/dashboards/routes.rs`, monté sous `/api/v1/dashboards`) répond
// `{origin, dashboard}` avec `screen` = `project/<id>` ; un écran refusé rend un 400 EN TEXTE
// `MRD-REST-008: invalid query: MRD-DASHBOARDS-030: screen refused` ; le CRUD est celui de
// miryad-core (`resource_router`) : pages {items, page, per_page, total_items, total_pages},
// lignes {id, screen, kind, title, body}, 409 en corps texte « MRD-REST-007: … », et toute
// route inconnue rend une page HTML en 200 (fallback SPA de l'app) — une URL erronée ne peut
// donc pas passer inaperçue.

type Responder = (method: string, url: string, body?: string) => Response | undefined;

function setupFetch(respond: Responder) {
  const spy = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
    const method = (init?.method ?? 'GET').toUpperCase();
    const url = typeof input === 'string' ? input : String(input);
    const res = respond(method, url, init?.body !== undefined ? String(init.body) : undefined);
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

const text = (body: string, status: number): Response =>
  new Response(body, { status, headers: { 'Content-Type': 'text/plain' } });

/** Page miryad-core (`query::PagedResult`). */
function paged(items: unknown[], page: number, perPage: number, totalItems: number): unknown {
  return {
    items,
    page,
    per_page: perPage,
    total_items: totalItems,
    total_pages: Math.ceil(totalItems / perPage),
  };
}

/** Ligne `miryad_dashboards` telle que la crate la sérialise (miryad-core 0.5.0). */
function row(id: number, screen: string, kind: string, title: string, body: unknown): Record<string, unknown> {
  return {
    id,
    owner_id: 1,
    screen,
    kind,
    title,
    body,
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
  };
}

function client() {
  return createDashboardClient(createApiClient(), createResourceClient(createApiClient()));
}

function resolu(origin: 'default' | 'custom', id: number | null, screen: string): Resolved {
  return {
    origin,
    dashboard: {
      id,
      screen,
      kind: origin === 'custom' ? 'custom' : 'default',
      title: 'Tableau',
      layout: { columns: 12 },
      widgets: [{ id: 'w1', type: 'markdown', config: { text: 'x' }, x: 0, y: 0, w: 6, h: 4 }],
    },
  };
}

const defExemple: DashboardDef = {
  title: 'Mon tableau',
  layout: { columns: 12 },
  widgets: [{ id: 'w1', type: 'markdown', config: { text: 'perso' }, x: 0, y: 0, w: 6, h: 4 }],
};

afterEach(() => {
  vi.restoreAllMocks();
});

describe('dashboardClient', () => {
  it('Scenario: résolution d\'un écran — GET /api/v1/dashboards/resolve?scope=project&project=demo', async () => {
    const spy = setupFetch((method, url) =>
      method === 'GET' && url === '/api/v1/dashboards/resolve?scope=project&project=demo'
        ? json(resolu('custom', 5, 'project/7'))
        : undefined,
    );

    const res = await client().resolve({ scope: 'project', project: 'demo' });

    expect(spy.mock.calls[0]?.[0]).toBe('/api/v1/dashboards/resolve?scope=project&project=demo');
    expect(res.origin).toBe('custom');
    expect(res.dashboard.screen).toBe('project/7');
  });

  it('Scenario: écran impossible — 400 texte portant MRD-DASHBOARDS-030 rendu en DashboardError portant le code', async () => {
    setupFetch((method, url) =>
      method === 'GET' && url.startsWith('/api/v1/dashboards/resolve')
        ? text('MRD-REST-008: invalid query: MRD-DASHBOARDS-030: screen refused', 400)
        : undefined,
    );

    const err = await client().resolve({ scope: 'project', project: 'inconnu' }).catch((e: unknown) => e);
    expect(err).toBeInstanceOf(DashboardError);
    expect(err).toMatchObject({ status: 400, code: 'MRD-DASHBOARDS-030' });
    expect((err as DashboardError).message).toBe('MRD-REST-008: invalid query: MRD-DASHBOARDS-030: screen refused');
  });

  it('Scenario: rendre les défauts — resetToDefault(5) émet DELETE /api/v1/dashboards/5', async () => {
    const spy = setupFetch((method, url) =>
      method === 'DELETE' && url === '/api/v1/dashboards/5' ? new Response(null, { status: 204 }) : undefined,
    );

    await client().resetToDefault(5);

    expect(
      spy.mock.calls.some(
        ([url, init]) => url === '/api/v1/dashboards/5' && (init as RequestInit | undefined)?.method === 'DELETE',
      ),
    ).toBe(true);
  });

  it('Scenario: première personnalisation — POST /api/v1/dashboards avec screen, kind et body', async () => {
    let postBody: Record<string, unknown> | undefined;
    setupFetch((method, url, body) => {
      if (method === 'POST' && url === '/api/v1/dashboards') {
        postBody = JSON.parse(String(body)) as Record<string, unknown>;
        return json(row(9, 'project/7', 'custom', 'Mon tableau', postBody.body));
      }
      return undefined;
    });

    const view: DashboardView = { ...resolu('default', null, 'project/7').dashboard };
    await client().saveCustom(view, defExemple);

    expect(postBody).toMatchObject({ screen: 'project/7', kind: 'custom', title: 'Mon tableau' });
    expect(postBody?.body).toEqual({ layout: defExemple.layout, widgets: defExemple.widgets });
  });

  it('Scenario: mise à jour d\'une personnalisation — PUT de la ligne 5 complète, screen et kind inchangés', async () => {
    const courante = row(5, 'project/7', 'custom', 'Ancien titre', {
      layout: { columns: 12 },
      widgets: [],
    });
    let putBody: Record<string, unknown> | undefined;
    setupFetch((method, url, body) => {
      if (method === 'GET' && url === '/api/v1/dashboards/5') return json(courante);
      if (method === 'PUT' && url === '/api/v1/dashboards/5') {
        putBody = JSON.parse(String(body)) as Record<string, unknown>;
        return json({ ...courante, ...(putBody as object) });
      }
      return undefined;
    });

    const view: DashboardView = { ...resolu('custom', 5, 'project/7').dashboard };
    await client().saveCustom(view, defExemple);

    expect(putBody).toBeDefined();
    // PUT de la ligne COMPLÈTE : screen et kind inchangés, titre et corps remplacés.
    expect(putBody).toMatchObject({
      id: 5,
      screen: 'project/7',
      kind: 'custom',
      title: 'Mon tableau',
    });
    expect(putBody?.body).toEqual({ layout: defExemple.layout, widgets: defExemple.widgets });
  });

  it('Scenario: tableaux complémentaires d\'un projet — résolution puis liste filtrée, lignes à plat', async () => {
    const seen: string[] = [];
    setupFetch((method, url) => {
      seen.push(`${method} ${url}`);
      if (method === 'GET' && url === '/api/v1/dashboards/resolve?scope=project&project=demo') {
        return json(resolu('default', null, 'project/7'));
      }
      if (method === 'GET' && url === '/api/v1/dashboards?screen=project%2F7&kind=complementary') {
        return json(
          paged(
            [row(11, 'project/7', 'complementary', 'Annexe', { layout: { columns: 12 }, widgets: [] })],
            1,
            100,
            1,
          ),
        );
      }
      return undefined;
    });

    const vues = await client().listComplementary('demo');

    expect(seen).toEqual([
      'GET /api/v1/dashboards/resolve?scope=project&project=demo',
      'GET /api/v1/dashboards?screen=project%2F7&kind=complementary',
    ]);
    // Chaque ligne est rendue À PLAT (body étalé : layout et widgets au premier niveau).
    expect(vues).toEqual([
      {
        id: 11,
        screen: 'project/7',
        kind: 'complementary',
        title: 'Annexe',
        layout: { columns: 12 },
        widgets: [],
      },
    ]);
  });

  it('Scenario: doublon de personnalisation — le 409 d\'unicité est reconnu par isDuplicateCustom', async () => {
    setupFetch((method, url) =>
      method === 'POST' && url === '/api/v1/dashboards'
        ? text('MRD-REST-007: unique constraint violated', 409)
        : undefined,
    );

    const err = await client()
      .saveCustom({ ...resolu('default', null, 'project/7').dashboard }, defExemple)
      .catch((e: unknown) => e);
    expect(isDuplicateCustom(err)).toBe(true);
    expect(isDuplicateCustom(new Error('autre'))).toBe(false);
  });

  it('get(id) lit la ligne et la rend à plat', async () => {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/v1/dashboards/5'
        ? json(row(5, 'project/7', 'custom', 'Titre', { layout: { columns: 12 }, widgets: [] }))
        : undefined,
    );

    await expect(client().get(5)).resolves.toEqual({
      id: 5,
      screen: 'project/7',
      kind: 'custom',
      title: 'Titre',
      layout: { columns: 12 },
      widgets: [],
    });
  });
});