import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiError, createApiClient } from './client';
import {
  createMemory,
  generateMemoryId,
  getMemory,
  listMemories,
  removeMemory,
  updateMemory,
} from './memoryClient';

// Contrat : MemorySettingsScreen.sdd `Exposes` (memoryClient.ts — REST de la crate,
// `dsd/app/memory.md#P-1`, miryad-core 0.7.0) : `GET /api/v1/lymaille/memories?level=user`
// (liste `{ items: [{id, title}] }`, le client rend le tableau),
// `GET /api/v1/lymaille/memories/{id}?level=user` (détail `{id, title, body}`),
// `DELETE /api/v1/lymaille/memories/{id}?level=user` (204). Le scope partagé ajoute
// `&reference=<projet>` (URL-encodée). fetch est remplacé par route (méthode + URL
// exacte), comme dans appSettingsClient.spec.ts.
//
// Création et modification (2026-12-23, miryad-core 0.8.0 — `src/lymaille/http/
// memories.sdd`) : `POST /api/v1/lymaille/memories?level=…` corps `{ id, title, body }`
// → 201 `{ id, title, body }`, identifiant déjà pris → 409, hors bornes → 422 ;
// `PUT /api/v1/lymaille/memories/{id}?level=…` corps `{ title, body }` → 200, absent →
// 404. `id` à la création = titre réduit en minuscules, chiffres et `-`, au plus 100
// caractères, plus 6 caractères aléatoires (`generateMemoryId`).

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

  it('createMemory : POST /api/v1/lymaille/memories?level=user, corps {id, title, body}, rend l\'entrée 201', async () => {
    const spy = mockServer({
      'POST /api/v1/lymaille/memories': () =>
        json({ id: 'mon-titre-a1b2c3', title: 'Mon titre', body: 'corps' }, 201),
    });
    await expect(
      createMemory(
        { level: 'user' },
        { id: 'mon-titre-a1b2c3', title: 'Mon titre', body: 'corps' },
        createApiClient(),
      ),
    ).resolves.toEqual({ id: 'mon-titre-a1b2c3', title: 'Mon titre', body: 'corps' });
    const post = spy.mock.calls.find(
      ([url, init]) =>
        url === '/api/v1/lymaille/memories?level=user' && init?.method === 'POST',
    );
    expect(post).toBeDefined();
    expect(JSON.parse(String(post?.[1]?.body))).toEqual({
      id: 'mon-titre-a1b2c3',
      title: 'Mon titre',
      body: 'corps',
    });
  });

  it('createMemory : le scope partagé ajoute &reference=<projet> URL-encodée', async () => {
    const spy = mockServer({
      'POST /api/v1/lymaille/memories': () =>
        json({ id: 'i-1', title: 't', body: 'c' }, 201),
    });
    await createMemory(
      { level: 'shared', reference: 'Mon Projet / été' },
      { id: 'i-1', title: 't', body: 'c' },
      createApiClient(),
    );
    const post = spy.mock.calls.find(([, init]) => init?.method === 'POST');
    expect(post?.[0]).toBe(
      '/api/v1/lymaille/memories?level=shared&reference=Mon%20Projet%20%2F%20%C3%A9t%C3%A9',
    );
  });

  it('updateMemory : PUT /api/v1/lymaille/memories/{id}?level=user, corps {title, body}, rend l\'entrée', async () => {
    const spy = mockServer({
      'PUT /api/v1/lymaille/memories/m-1': () =>
        json({ id: 'm-1', title: 'Nouveau titre', body: 'nouveau corps' }),
    });
    await expect(
      updateMemory(
        'm-1',
        { level: 'user' },
        { title: 'Nouveau titre', body: 'nouveau corps' },
        createApiClient(),
      ),
    ).resolves.toEqual({ id: 'm-1', title: 'Nouveau titre', body: 'nouveau corps' });
    const put = spy.mock.calls.find(
      ([url, init]) =>
        url === '/api/v1/lymaille/memories/m-1?level=user' && init?.method === 'PUT',
    );
    expect(put).toBeDefined();
    expect(JSON.parse(String(put?.[1]?.body))).toEqual({
      title: 'Nouveau titre',
      body: 'nouveau corps',
    });
  });

  it('generateMemoryId : titre réduit en minuscules, chiffres et `-`, plus 6 caractères aléatoires', () => {
    const id = generateMemoryId('Ma Convention 2026!');
    expect(id).toMatch(/^ma-convention-2026-[a-z0-9]{6}$/);
  });

  it('generateMemoryId : la partie titre est bornée à 100 caractères', () => {
    const id = generateMemoryId('x'.repeat(150));
    expect(id).toMatch(/^x{100}-[a-z0-9]{6}$/);
  });

  it('generateMemoryId : les suffixes aléatoires diffèrent d\'un appel à l\'autre', () => {
    expect(generateMemoryId('Mémoire')).not.toBe(generateMemoryId('Mémoire'));
  });

  it('createMemory propage 409 (identifiant pris) et 422 (hors bornes) avec le statut', async () => {
    mockServer({
      'POST /api/v1/lymaille/memories': () => json({ error: 'identifiant déjà pris' }, 409),
    });
    const conflit = await createMemory(
      { level: 'user' },
      { id: 'pris', title: 't', body: 'c' },
      createApiClient(),
    ).catch((e: unknown) => e);
    expect(conflit).toBeInstanceOf(ApiError);
    expect((conflit as ApiError).status).toBe(409);

    mockServer({
      'POST /api/v1/lymaille/memories': () => json({ error: 'titre invalide' }, 422),
    });
    const invalide = await createMemory(
      { level: 'user' },
      { id: 'i-2', title: 't', body: 'c' },
      createApiClient(),
    ).catch((e: unknown) => e);
    expect(invalide).toBeInstanceOf(ApiError);
    expect((invalide as ApiError).status).toBe(422);
  });
});