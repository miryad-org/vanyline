import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiError, createApiClient } from './client';
import { addSource, listEntries, listSources, removeSource, setEntryState } from './feedsClient';

// Contrat : FeedWidget.sdd `Exposes` (feedsClient.ts — les cinq fonctions) et
// app/src/api/feeds.sdd (routes `/api/projects/{p}/feeds…` : GET/POST la liste,
// DELETE une source, GET les entrées avec `unread`/`limit`, PUT l'état lu ;
// 404 VNL-APP-FDS-011, 409 VNL-APP-FDS-013, 422 VNL-APP-FDS-012, 503 VNL-APP-FDS-014).
// fetch est remplacé par route (méthode + URL), comme dans memoryClient.spec.ts ; la
// chaîne de requête des entrées est inspectée telle quelle.

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

interface Appel {
  method: string;
  url: string;
  body: string | undefined;
}

function mockServer(routes: Record<string, () => Response>): { calls: Appel[] } {
  const calls: Appel[] = [];
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
    const method = (init?.method ?? 'GET').toUpperCase();
    const url = typeof input === 'string' ? input : String(input);
    calls.push({ method, url, body: init?.body !== undefined ? String(init.body) : undefined });
    const route = routes[`${method} ${url.split('?')[0]}`];
    if (route) return route();
    // Route inconnue : page HTML en 200 (fallback SPA de l'app).
    return new Response('<!doctype html><html></html>', {
      status: 200,
      headers: { 'Content-Type': 'text/html' },
    });
  });
  return { calls };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('feedsClient — sources et entrées d\'un projet (app/src/api/feeds.sdd)', () => {
  it('listSources : GET /api/projects/{p}/feeds, la liste du projet rendue telle quelle', async () => {
    const sources = [
      { id: 1, url: 'https://example.org/issues.atom', label: 'Issues', kind: 'issues', created_at: '2026-12-19T08:00:00Z' },
      { id: 2, url: 'https://example.org/releases.atom', label: 'Depends', kind: 'releases', created_at: '2026-12-19T09:00:00Z' },
    ];
    const { calls } = mockServer({ 'GET /api/projects/demo/feeds': () => json(sources) });

    await expect(listSources('demo')).resolves.toEqual(sources);
    expect(calls[0]?.method).toBe('GET');
    expect(calls[0]?.url).toBe('/api/projects/demo/feeds');
  });

  it('listSources échappe le nom du projet dans l\'URL', async () => {
    const { calls } = mockServer({ 'GET /api/projects/a%2Fb/feeds': () => json([]) });

    await listSources('a/b');
    expect(calls[0]?.url).toBe('/api/projects/a%2Fb/feeds');
  });

  it('addSource : POST /api/projects/{p}/feeds avec le corps { url, label, kind }, 201 rendue', async () => {
    const creee = { id: 3, url: 'https://example.org/new.atom', label: 'Nouveau', kind: 'autre', created_at: '2026-12-20T10:00:00Z' };
    const { calls } = mockServer({ 'POST /api/projects/demo/feeds': () => json(creee, 201) });

    await expect(
      addSource('demo', { url: 'https://example.org/new.atom', label: 'Nouveau', kind: 'autre' }),
    ).resolves.toEqual(creee);
    expect(calls[0]?.method).toBe('POST');
    expect(calls[0]?.url).toBe('/api/projects/demo/feeds');
    expect(calls[0]?.body).toBe('{"url":"https://example.org/new.atom","label":"Nouveau","kind":"autre"}');
  });

  it('removeSource : DELETE /api/projects/{p}/feeds/{id}, 204', async () => {
    const { calls } = mockServer({ 'DELETE /api/projects/demo/feeds/7': () => new Response(null, { status: 204 }) });

    await expect(removeSource('demo', 7)).resolves.toBeUndefined();
    const del = calls.find((c) => c.method === 'DELETE');
    expect(del?.url).toBe('/api/projects/demo/feeds/7');
  });

  it('listEntries : les paramètres unread et limit ne partent que s\'ils sont posés, et le champ content passe tel quel', async () => {
    const entrees = [
      {
        id: 11,
        source_id: 1,
        source_label: 'Issues',
        title: 'Une entrée',
        link: 'https://example.org/e/11',
        published_at: '2026-12-20T09:00:00Z',
        summary: null,
        content: '<h2>Ajouts</h2><ul><li>images</li></ul>',
        read: false,
      },
    ];
    const { calls } = mockServer({ 'GET /api/projects/demo/feeds/entries': () => json(entrees) });

    await expect(listEntries('demo')).resolves.toEqual(entrees);
    expect(calls[0]?.url, 'aucun paramètre quand rien n\'est posé').toBe('/api/projects/demo/feeds/entries');

    await listEntries('demo', { unread: true, limit: 5 });
    expect(calls[1]?.url).toBe('/api/projects/demo/feeds/entries?unread=true&limit=5');

    await listEntries('demo', { limit: 50 });
    expect(calls[2]?.url, 'limit seule').toBe('/api/projects/demo/feeds/entries?limit=50');
  });

  it('setEntryState : PUT /api/projects/{p}/feeds/entries/{entry}/state avec { read }', async () => {
    const { calls } = mockServer({
      'PUT /api/projects/demo/feeds/entries/42/state': () => new Response(null, { status: 204 }),
    });

    await expect(setEntryState('demo', 42, true)).resolves.toBeUndefined();
    await expect(setEntryState('demo', 42, false)).resolves.toBeUndefined();

    const puts = calls.filter((c) => c.method === 'PUT');
    expect(puts[0]?.url).toBe('/api/projects/demo/feeds/entries/42/state');
    expect(puts[0]?.body).toBe('{"read":true}');
    expect(puts[1]?.body).toBe('{"read":false}');
  });

  it('les refus du serveur se propagent : ApiError avec le statut (422, 503)', async () => {
    mockServer({
      'POST /api/projects/demo/feeds': () =>
        json({ error: 'VNL-APP-FDS-012: adresse non publique' }, 422),
      'GET /api/projects/demo/feeds/entries': () =>
        json({ error: 'VNL-APP-FDS-014: feeds engine disabled' }, 503),
    });
    const client = createApiClient();

    const refuse = await addSource('demo', { url: 'http://10.0.0.1/a', label: 'x', kind: 'autre' }, client).catch(
      (e: unknown) => e,
    );
    expect(refuse).toBeInstanceOf(ApiError);
    expect(refuse).toMatchObject({ status: 422 });
    expect((refuse as ApiError).message).toContain('adresse non publique');

    const eteints = await listEntries('demo', {}, client).catch((e: unknown) => e);
    expect(eteints).toBeInstanceOf(ApiError);
    expect((eteints as ApiError).status).toBe(503);
  });
});