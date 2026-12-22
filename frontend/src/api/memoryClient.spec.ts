import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiError, createApiClient } from './client';
import { getMemory, listMemories, removeMemory } from './memoryClient';

// Contrat : MemorySettingsScreen.sdd `Exposes` (memoryClient.ts — REST de la crate,
// `dsd/app/memory.md#P-1`, miryad-core 0.7.0) : `GET /api/v1/lymaille/memories?level=user`
// (liste `{ items: [{id, title}] }`, le client rend le tableau),
// `GET /api/v1/lymaille/memories/{id}?level=user` (détail `{id, title, body}`),
// `DELETE /api/v1/lymaille/memories/{id}?level=user` (204). Le scope partagé ajoute
// `&reference=<projet>` (URL-encodée). fetch est remplacé par route (méthode + URL
// exacte), comme dans appSettingsClient.spec.ts.

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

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

afterEach(() => {
  vi.restoreAllMocks();
});

describe('memoryClient — REST de la crate (`dsd/app/memory.md#P-1`)', () => {
  it('listMemories : GET /api/v1/lymaille/memories?level=user, rend le tableau items', async () => {
    const spy = mockServer({
      'GET /api/v1/lymaille/memories': () =>
        json({
          items: [
            { id: 'm-1', title: "Préférences de l'agent" },
            { id: 'm-2', title: 'Projet vanyline' },
          ],
        }),
    });
    await expect(listMemories({ level: 'user' }, createApiClient())).resolves.toEqual([
      { id: 'm-1', title: "Préférences de l'agent" },
      { id: 'm-2', title: 'Projet vanyline' },
    ]);
    expect(spy.mock.calls[0]?.[0]).toBe('/api/v1/lymaille/memories?level=user');
  });

  it('listMemories : le scope partagé ajoute &reference=<projet> URL-encodée', async () => {
    const spy = mockServer({
      'GET /api/v1/lymaille/memories': () => json({ items: [] }),
    });
    await listMemories({ level: 'shared', reference: 'Mon Projet / été' }, createApiClient());
    expect(spy.mock.calls[0]?.[0]).toBe(
      '/api/v1/lymaille/memories?level=shared&reference=Mon%20Projet%20%2F%20%C3%A9t%C3%A9',
    );
  });

  it('getMemory : GET /api/v1/lymaille/memories/{id}?level=user, corps tel quel', async () => {
    const spy = mockServer({
      'GET /api/v1/lymaille/memories/m-1': () =>
        json({ id: 'm-1', title: 'Préférences', body: 'ligne 1\nligne 2' }),
    });
    await expect(getMemory('m-1', { level: 'user' }, createApiClient())).resolves.toEqual({
      id: 'm-1',
      title: 'Préférences',
      body: 'ligne 1\nligne 2',
    });
    expect(spy.mock.calls[0]?.[0]).toBe('/api/v1/lymaille/memories/m-1?level=user');
  });

  it('getMemory échappe l\'identifiant dans l\'URL', async () => {
    const spy = mockServer({
      'GET /api/v1/lymaille/memories/a%2Fb': () => json({ id: 'a/b', title: 't', body: 'c' }),
    });
    await getMemory('a/b', { level: 'user' }, createApiClient());
    expect(spy.mock.calls[0]?.[0]).toBe('/api/v1/lymaille/memories/a%2Fb?level=user');
  });

  it('removeMemory : DELETE /api/v1/lymaille/memories/{id}?level=user, 204 sans corps', async () => {
    const spy = mockServer({
      'DELETE /api/v1/lymaille/memories/m-1': () => new Response(null, { status: 204 }),
    });
    await removeMemory('m-1', { level: 'user' }, createApiClient());
    const del = spy.mock.calls.find(
      ([url, init]) =>
        url === '/api/v1/lymaille/memories/m-1?level=user' && init?.method === 'DELETE',
    );
    expect(del).toBeDefined();
  });

  it('les erreurs du serveur se propagent : ApiError avec le statut', async () => {
    mockServer({
      'GET /api/v1/lymaille/memories': () => json({ error: 'memory store unavailable' }, 503),
      'GET /api/v1/lymaille/memories/m-2': () => json({ error: 'memory not found' }, 404),
    });
    const indisponible = await listMemories({ level: 'user' }, createApiClient()).catch((e: unknown) => e);
    expect(indisponible).toBeInstanceOf(ApiError);
    expect((indisponible as ApiError).status).toBe(503);

    const absente = await getMemory('m-2', { level: 'user' }, createApiClient()).catch((e: unknown) => e);
    expect(absente).toBeInstanceOf(ApiError);
    expect((absente as ApiError).status).toBe(404);
  });
});