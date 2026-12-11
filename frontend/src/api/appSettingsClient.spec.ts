import { afterEach, describe, expect, it, vi } from 'vitest';
import { createApiClient } from './client';
import {
  DEFAULT_PROFILE_KEY,
  getDefaultProfile,
  isAdmin,
  listProfileOptions,
  saveDefaultProfile,
} from './appSettingsClient';

// Scenarios de appSettingsClient.sdd. fetch est remplacé par route (méthode + URL exacte).

type Reply = { status?: number; contentType?: string; body?: unknown; html?: string };

function routeFetch(routes: Record<string, Reply>) {
  const spy = vi.spyOn(globalThis, 'fetch');
  spy.mockClear();
  spy.mockImplementation(async (input, init) => {
    const key = `${(init?.method ?? 'GET').toUpperCase()} ${String(input)}`;
    const r = routes[key] ?? { status: 500, body: { error: `non routé : ${key}` } };
    const status = r.status ?? 200;
    const isHtml = r.contentType === 'text/html' || r.html !== undefined;
    return {
      ok: status < 400,
      status,
      headers: new Map([['content-type', isHtml ? 'text/html' : 'application/json']]),
      json: () =>
        isHtml
          ? Promise.reject(new SyntaxError('Unexpected token <'))
          : Promise.resolve(r.body),
    } as unknown as Response;
  });
  return spy;
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('appSettingsClient', () => {
  it('admin_reconnu_par_son_groupe', async () => {
    routeFetch({ 'GET /api/v1/me': { body: { groups: ['admin'] } } });
    await expect(isAdmin(createApiClient())).resolves.toBe(true);
  });

  it('admin_reconnu_par_son_groupe : sans le groupe admin, faux', async () => {
    routeFetch({ 'GET /api/v1/me': { body: { groups: [] } } });
    await expect(isAdmin(createApiClient())).resolves.toBe(false);
  });

  it('erreur_de_me_vaut_non_admin : 404 JSON ou page HTML, jamais d\'exception', async () => {
    routeFetch({ 'GET /api/v1/me': { status: 404, body: { error: 'not found' } } });
    await expect(isAdmin(createApiClient())).resolves.toBe(false);

    routeFetch({ 'GET /api/v1/me': { status: 404, html: '<!doctype html><title>404</title>' } });
    await expect(isAdmin(createApiClient())).resolves.toBe(false);

    routeFetch({ 'GET /api/v1/me': { status: 200, html: '<!doctype html><html></html>' } });
    await expect(isAdmin(createApiClient())).resolves.toBe(false);
  });
});

// --- API alignée sur `default_profile` (scenarios dédiés de appSettingsClient.sdd) ---

describe('appSettingsClient — default_profile', () => {
  const json = (body: unknown, status = 200): Response =>
    new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

  const text = (body: string, status: number): Response =>
    new Response(body, { status, headers: { 'Content-Type': 'text/plain' } });

  /** Page miryad-core (`query::PagedResult`), ?page= à partir de 1. */
  const paged = (items: unknown[], page: number, perPage: number): unknown => ({
    items,
    page,
    per_page: perPage,
    total_items: items.length,
    total_pages: 1,
  });

  function mockServer(routes: Record<string, (url: string) => Response>) {
    return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
      const method = (init?.method ?? 'GET').toUpperCase();
      const url = typeof input === 'string' ? input : String(input);
      const route = routes[`${method} ${url.split('?')[0]}`];
      if (route) return route(url);
      // Route inconnue : page HTML en 200 (fallback SPA de l'app).
      return new Response('<!doctype html><html></html>', {
        status: 200,
        headers: { 'Content-Type': 'text/html' },
      });
    });
  }

  it('DEFAULT_PROFILE_KEY vaut default_profile', () => {
    expect(DEFAULT_PROFILE_KEY).toBe('default_profile');
  });

  it('admin_reconnu_par_son_groupe : true avec le groupe admin, false sans', async () => {
    mockServer({ 'GET /api/v1/me': () => json({ subject: 's', email: 'e@x', groups: ['admin'] }) });
    await expect(isAdmin(createApiClient())).resolves.toBe(true);

    mockServer({ 'GET /api/v1/me': () => json({ subject: 's', email: 'e@x', groups: [] }) });
    await expect(isAdmin(createApiClient())).resolves.toBe(false);
  });

  it('erreur_de_me_vaut_non_admin : 404 texte MRD-REST ou page HTML, sans lever', async () => {
    mockServer({ 'GET /api/v1/me': () => text('MRD-REST-001: resource not found', 404) });
    await expect(isAdmin(createApiClient())).resolves.toBe(false);

    mockServer({});
    await expect(isAdmin(createApiClient())).resolves.toBe(false);
  });

  it('listProfileOptions lit lymaille_profiles paginé et ne rend que id+name', async () => {
    const spy = mockServer({
      'GET /api/v1/lymaille_profiles': () =>
        json(paged(
          [
            { id: 1, name: 'rapide', profile: { name: 'rapide' }, created_at: '2026-01-01T00:00:00Z' },
            { id: 2, name: 'lent', profile: { name: 'lent' }, created_at: '2026-01-01T00:00:00Z' },
          ],
          1,
          100,
        )),
    });
    await expect(listProfileOptions(createApiClient())).resolves.toEqual([
      { id: 1, name: 'rapide' },
      { id: 2, name: 'lent' },
    ]);
    expect(spy.mock.calls[0]?.[0]).toBe('/api/v1/lymaille_profiles');
  });

  it('getDefaultProfile : null sans la ligne, { id, value } avec', async () => {
    mockServer({ 'GET /api/v1/app-settings': () => json(paged([{ id: 3, key: 'autre', value: {} }], 1, 100)) });
    await expect(getDefaultProfile(createApiClient())).resolves.toBeNull();

    mockServer({
      'GET /api/v1/app-settings': () => json(paged([{ id: 7, key: 'default_profile', value: { profile: 'qwen' } }], 1, 100)),
    });
    await expect(getDefaultProfile(createApiClient())).resolves.toEqual({ id: 7, value: { profile: 'qwen' } });
  });

  it('getDefaultProfile suit la pagination jusqu\'à la ligne', async () => {
    const spy = mockServer({
      'GET /api/v1/app-settings': (url) => {
        const page = new URL(url, 'http://x').searchParams.get('page') ?? '1';
        if (page === '1') {
          return json({ items: [{ id: 1, key: 'autre', value: {} }], page: 1, per_page: 1, total_items: 2, total_pages: 2 });
        }
        return json({ items: [{ id: 7, key: 'default_profile', value: { profile: 'qwen' } }], page: 2, per_page: 1, total_items: 2, total_pages: 2 });
      },
    });
    await expect(getDefaultProfile(createApiClient())).resolves.toEqual({ id: 7, value: { profile: 'qwen' } });
    expect(spy.mock.calls.some(([u]) => String(u).includes('page=2'))).toBe(true);
  });

  it('premiere_sauvegarde_puis_mise_a_jour : POST puis PUT /app-settings/7 avec default_profile', async () => {
    const spy = mockServer({
      'POST /api/v1/app-settings': () => json({ id: 8, key: 'default_profile', value: { profile: 'qwen' } }, 201),
      'PUT /api/v1/app-settings/7': () => json({ id: 7, key: 'default_profile', value: { profile: 'lent' } }),
    });

    await saveDefaultProfile(null, 'qwen', createApiClient());
    const post = spy.mock.calls.find(([u, i]) => u === '/api/v1/app-settings' && i?.method === 'POST');
    expect(post).toBeDefined();
    expect(JSON.parse(String(post![1]?.body))).toEqual({ key: 'default_profile', value: { profile: 'qwen' } });

    await saveDefaultProfile({ id: 7 }, 'lent', createApiClient());
    const put = spy.mock.calls.find(([u, i]) => u === '/api/v1/app-settings/7' && i?.method === 'PUT');
    expect(put).toBeDefined();
    expect(JSON.parse(String(put![1]?.body))).toEqual({ key: 'default_profile', value: { profile: 'lent' } });
    // La ligne existante (id 7) passe par PUT : un seul POST au total, celui de la première phase.
    expect(spy.mock.calls.filter(([u, i]) => u === '/api/v1/app-settings' && i?.method === 'POST')).toHaveLength(1);
  });
});
