import { afterEach, describe, expect, it, vi } from 'vitest';
import { createApiClient } from './client';
import { createResourceClient, isForbidden, isUnique, ResourceError } from './resourceClient';

// Scenarios de resourceClient.sdd. Le mock imite le VRAI serveur (miryad-core 0.5.0) :
// pages {items, page, per_page, total_items, total_pages} avec ?page= à partir de 1,
// erreurs en corps texte « MRD-REST-00x: texte » (ou JSON {code, message} pour un hook),
// et toute route inconnue rend une page HTML en 200 (fallback SPA de l'app).

type Responder = (method: string, url: string) => Response | undefined;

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

afterEach(() => {
  vi.restoreAllMocks();
});

describe('resourceClient', () => {
  it('mise à jour par fusion : PUT du profil COMPLET avec le patch, autres champs inchangés', async () => {
    const current = { id: 3, name: 'p1', profile: { name: 'p1', model: 'm1' }, created_at: '2026-01-01T00:00:00Z' };
    let putBody: unknown;
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/lymaille_profiles/3') return json(current);
      if (method === 'PUT' && url === '/api/v1/lymaille_profiles/3') {
        putBody = JSON.parse(String(vi.mocked(globalThis.fetch).mock.calls.at(-1)?.[1]?.body));
        return json({ ...current, ...putBody as object });
      }
      return undefined;
    });

    const client = createResourceClient(createApiClient());
    const updated = await client.update('lymaille_profiles', 3, { model: 'm2' });

    expect(putBody).toEqual({ ...current, model: 'm2' });
    expect(updated).toMatchObject({ model: 'm2' });
    // La ligne courante a bien été relue (GET), jamais un cache.
    expect(vi.mocked(globalThis.fetch).mock.calls.some(([u]) => u === '/api/v1/lymaille_profiles/3')).toBe(true);
  });

  it('champ vidé envoyé vidé : profile: null présent dans le corps du PUT', async () => {
    const current = {
      id: 5,
      agent_id: 'a1',
      kind: 'work',
      profile: 'p',
      definition: { id: 'a1', kind: 'work', profile: 'p' },
      created_at: '2026-01-01T00:00:00Z',
    };
    let putBody: Record<string, unknown> | undefined;
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/lymaille_agents/5') return json(current);
      if (method === 'PUT' && url === '/api/v1/lymaille_agents/5') {
        putBody = JSON.parse(String(vi.mocked(globalThis.fetch).mock.calls.at(-1)?.[1]?.body)) as Record<string, unknown>;
        return json(current);
      }
      return undefined;
    });

    const client = createResourceClient(createApiClient());
    await client.update('lymaille_agents', 5, { profile: null });

    expect(putBody).toBeDefined();
    expect(putBody as Record<string, unknown>).toHaveProperty('profile', null);
    expect('profile' in (putBody as object)).toBe(true);
    expect(putBody?.definition).toEqual(current.definition);
  });

  it('liste filtrée et triée : GET avec kind, sort, order', async () => {
    const spy = setupFetch((_method, url) =>
      url === '/api/v1/lymaille_catalog_agents?kind=work&sort=agent_id&order=asc'
        ? json(paged([{ id: 1, agent_id: 'G_a' }], 1, 100, 1))
        : undefined,
    );

    const client = createResourceClient(createApiClient());
    const res = await client.list('lymaille_catalog_agents', { kind: 'work', sort: 'agent_id', order: 'asc' });

    expect(spy.mock.calls[0]?.[0]).toBe('/api/v1/lymaille_catalog_agents?kind=work&sort=agent_id&order=asc');
    expect(res.total).toBe(1);
    expect(res.items).toEqual([{ id: 1, agent_id: 'G_a' }]);
  });

  it('liste all:true suit la pagination jusqu\'à épuisement (?page= à partir de 1)', async () => {
    const seen: string[] = [];
    setupFetch((method, url) => {
      if (method !== 'GET' || !url.startsWith('/api/v1/lymaille_agents')) return undefined;
      seen.push(url);
      const page = new URL(url, 'http://x').searchParams.get('page');
      if (page === null) return json(paged([{ id: 1 }, { id: 2 }], 1, 2, 3));
      return page === '2' ? json(paged([{ id: 3 }], 2, 2, 3)) : json(paged([], 3, 2, 3));
    });

    const client = createResourceClient(createApiClient());
    const res = await client.list('lymaille_agents', { all: true });

    expect(seen).toEqual(['/api/v1/lymaille_agents', '/api/v1/lymaille_agents?page=2']);
    expect(res.items).toHaveLength(3);
    expect(res.total).toBe(3);
  });

  it('dupliquer une entrée du catalogue : corps privé sans G_, id, managed_* ni dates', () => {
    const client = createResourceClient(createApiClient());
    const body = client.duplicateToPrivate('lymaille_catalog_agents', {
      id: 9,
      agent_id: 'G_home',
      kind: 'config',
      profile: 'default',
      definition: { id: 'G_home', kind: 'config', profile: 'default' },
      created_at: '2026-01-01T00:00:00Z',
      managed_by: 'host',
      managed_version: '1.0.0',
      managed_digest: 'abc',
    });

    expect(body).toEqual({
      agent_id: 'home',
      kind: 'config',
      profile: 'default',
      // Le préfixe `G_` est retiré AUSSI des noms portés par les définitions
      // (resourceClient.sdd `Exposes` : `definition.id`) — un agent privé du
      // catalogue sans le préfixe serait refusé par le hook.
      definition: { id: 'home', kind: 'config', profile: 'default' },
    });
    for (const forbidden of ['id', 'created_at', 'managed_by', 'managed_version', 'managed_digest', 'owner_id']) {
      expect(body).not.toHaveProperty(forbidden);
    }
  });

  // Task « Duplication : renommer dans les définitions (2026-12-11) » : le préfixe
  // `G_` est retiré des noms portés par `active.name` / `draft.name` (toolsets) et
  // `context.name` (contextes), et un contexte dupliqué porte `context.level =
  // "user"` (le serveur refuse le reste).
  it('duplication : G_ retiré des définitions imbriquées, contexte dupliqué au niveau user', () => {
    const client = createResourceClient(createApiClient());

    // Toolset : active et draft portent leurs noms en `G_…`.
    expect(
      client.duplicateToPrivate('lymaille_catalog_toolsets', {
        id: 2,
        toolset_id: 'G_tools',
        version: '1.0.0',
        active: { name: 'G_tools', version: '1.0.0', source: 'let x = 1;' },
        draft: { name: 'G_tools', version: '1.1.0', source: 'let x = 2;' },
        created_at: 'x',
      }),
    ).toEqual({
      toolset_id: 'tools',
      version: '1.0.0',
      active: { name: 'tools', version: '1.0.0', source: 'let x = 1;' },
      draft: { name: 'tools', version: '1.1.0', source: 'let x = 2;' },
    });

    // Contexte : `context.name` sans `G_` et `context.level = "user"` (le serveur
    // refuse un autre niveau pour un contexte privé).
    expect(
      client.duplicateToPrivate('lymaille_catalog_contexts', {
        id: 3,
        name: 'G_ctx',
        context: { name: 'G_ctx', level: 'shared', parameters: {}, roles: {}, overrides: {} },
        context_type: null,
        created_at: 'x',
        managed_digest: 'd',
      }),
    ).toEqual({
      name: 'ctx',
      context: { name: 'ctx', level: 'user', parameters: {}, roles: {}, overrides: {} },
      context_type: null,
    });
  });

  it('duplicateToPrivate : les toolsets et contextes catalogues aussi, les types de contexte sont refusés', () => {
    const client = createResourceClient(createApiClient());
    expect(
      client.duplicateToPrivate('lymaille_catalog_toolsets', {
        id: 2, toolset_id: 'G_tools', version: '1.0.0', active: null, draft: null, created_at: 'x',
      }),
    ).toEqual({ toolset_id: 'tools', version: '1.0.0', active: null, draft: null });
    expect(
      client.duplicateToPrivate('lymaille_catalog_contexts', {
        id: 3, name: 'G_ctx', context: { kind: 'x' }, context_type: null, created_at: 'x', managed_digest: 'd',
      }),
    ).toEqual({ name: 'ctx', context: { kind: 'x', level: 'user' }, context_type: null });
    expect(() => client.duplicateToPrivate('lymaille_catalog_context_types', { id: 4 })).toThrow(/équivalent privé/);
  });

  it('administrateur reconnu : vrai avec le groupe admin, faux sans, faux sur erreur', async () => {
    const client = createResourceClient(createApiClient());

    setupFetch((_m, url) => (url === '/api/v1/me' ? json({ subject: 's', email: 'e@x', groups: ['admin'] }) : undefined));
    await expect(client.me()).resolves.toEqual({ isAdmin: true });

    setupFetch((_m, url) => (url === '/api/v1/me' ? json({ subject: 's', email: 'e@x', groups: [] }) : undefined));
    await expect(client.me()).resolves.toEqual({ isAdmin: false });

    setupFetch((_m, url) => (url === '/api/v1/me' ? text('MRD-REST-001: resource not found', 404) : undefined));
    await expect(client.me()).resolves.toEqual({ isAdmin: false });

    // Route inconnue = page HTML en 200 (fallback SPA) : pas une exception.
    setupFetch(() => undefined);
    await expect(client.me()).resolves.toEqual({ isAdmin: false });
  });

  it('refus du serveur : ResourceError statut+code verbatim, isForbidden, isUnique', async () => {
    const client = createResourceClient(createApiClient());

    setupFetch((m, url) => (m === 'POST' && url === '/api/v1/lymaille_agents' ? text('MRD-REST-002: access denied', 403) : undefined));
    const forbidden = await client.create('lymaille_agents', { agent_id: 'x' }).catch((e: unknown) => e);
    expect(forbidden).toBeInstanceOf(ResourceError);
    expect(forbidden).toMatchObject({ status: 403, code: 'MRD-REST-002', message: 'MRD-REST-002: access denied' });
    expect(isForbidden(forbidden)).toBe(true);
    expect(isUnique(forbidden)).toBe(false);

    setupFetch((m, url) => (m === 'POST' && url === '/api/v1/lymaille_agents' ? text('MRD-REST-007: unique constraint violated', 409) : undefined));
    const dup = await client.create('lymaille_agents', { agent_id: 'x' }).catch((e: unknown) => e);
    expect(dup).toMatchObject({ status: 409, code: 'MRD-REST-007' });
    expect(isUnique(dup)).toBe(true);
    expect(isForbidden(dup)).toBe(false);

    // 422 de hook : corps JSON {code, message} — code MRD-LYMAILLE-… porté tel quel.
    setupFetch((m, url) =>
      m === 'POST' && url === '/api/v1/lymaille_agents'
        ? json({ code: 'MRD-LYMAILLE-001', message: 'définition invalide' }, 422)
        : undefined,
    );
    const hook = await client.create('lymaille_agents', { agent_id: 'x' }).catch((e: unknown) => e);
    expect(hook).toMatchObject({ status: 422, code: 'MRD-LYMAILLE-001', message: 'définition invalide' });
  });

  it('activer et abandonner un brouillon : POST …/toolsets/{name}/activate puis DELETE …/draft', async () => {
    const seen: string[] = [];
    setupFetch((method, url) => {
      seen.push(`${method} ${url}`);
      if (method === 'POST' && url === '/api/v1/lymaille/toolsets/ops/activate') {
        return json({ name: 'ops', version: '1.1.0', previous_version: '1.0.0' });
      }
      if (method === 'DELETE' && url === '/api/v1/lymaille/toolsets/ops/draft') {
        return new Response(null, { status: 204 });
      }
      return undefined;
    });

    const client = createResourceClient(createApiClient());
    await expect(client.activateToolset('ops')).resolves.toEqual({
      name: 'ops',
      version: '1.1.0',
      previous_version: '1.0.0',
    });
    await expect(client.discardToolsetDraft('ops')).resolves.toBeUndefined();
    expect(seen).toEqual([
      'POST /api/v1/lymaille/toolsets/ops/activate',
      'DELETE /api/v1/lymaille/toolsets/ops/draft',
    ]);
  });

  it('listGroups : GET /api/groups rend les noms des groupes (string[]), refus remonte tel quel', async () => {
    const seen: string[] = [];
    setupFetch((method, url) => {
      seen.push(`${method} ${url}`);
      if (method === 'GET' && url === '/api/groups') return json({ groups: ['admin', 'me'] });
      return undefined;
    });

    const client = createResourceClient(createApiClient());
    await expect(client.listGroups()).resolves.toEqual(['admin', 'me']);
    expect(seen).toEqual(['GET /api/groups']);

    // Un refus du serveur (403, « droits insuffisants ») remonte tel quel : c'est
    // l'écran qui décide du repli (resourceClient.sdd `Must`).
    setupFetch(() => text('MRD-REST-002: access denied', 403));
    const err = await client.listGroups().catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ResourceError);
    expect(err).toMatchObject({ status: 403, code: 'MRD-REST-002' });
  });

  it('get, remove et essais de connexion tapent les bonnes routes', async () => {
    const seen: string[] = [];
    setupFetch((method, url) => {
      seen.push(`${method} ${url}`);
      if (method === 'GET' && url === '/api/v1/lymaille_mcp_servers/2') return json({ id: 2, name: 'srv' });
      if (method === 'DELETE' && url === '/api/v1/lymaille_mcp_servers/2') return new Response(null, { status: 204 });
      if (method === 'POST' && url === '/api/v1/probes/providers/1/models') return json({ models: ['a', 'b'] });
      if (method === 'POST' && url === '/api/v1/probes/mcp-servers/2/tools') {
        return json({ tools: [{ name: 't', description: 'd' }] });
      }
      return undefined;
    });

    const client = createResourceClient(createApiClient());
    await expect(client.get('lymaille_mcp_servers', 2)).resolves.toEqual({ id: 2, name: 'srv' });
    await expect(client.remove('lymaille_mcp_servers', 2)).resolves.toBeUndefined();
    await expect(client.probeProviderModels(1)).resolves.toEqual(['a', 'b']);
    await expect(client.probeMcpTools(2)).resolves.toEqual([{ name: 't', description: 'd' }]);
    expect(seen).toEqual([
      'GET /api/v1/lymaille_mcp_servers/2',
      'DELETE /api/v1/lymaille_mcp_servers/2',
      'POST /api/v1/probes/providers/1/models',
      'POST /api/v1/probes/mcp-servers/2/tools',
    ]);
  });
});