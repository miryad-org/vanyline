import { afterEach, describe, expect, it, vi } from 'vitest';
import { createApiClient } from './client';
import { listUserSecrets, removeUserSecret, setUserSecret } from './userSecretsClient';

// Contrat : `app/src/user_secrets.sdd` (`Exposes`), partie client du frontend. fetch est
// remplacé par route (méthode + URL exacte), comme dans appSettingsClient.spec.ts :
// `GET /api/me/secrets` (références visibles avec nom de fournisseur, `set` et `shared`,
// jamais de valeur), `PUT /api/me/secrets/{reference}` (`{ "value": … }`), `DELETE`
// (retrait).

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

function mockServer(routes: Record<string, () => Response>) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
    const method = (init?.method ?? 'GET').toUpperCase();
    const url = typeof input === 'string' ? input : String(input);
    const route = routes[`${method} ${url}`];
    return route ? route() : json({ error: 'route inconnue' }, 404);
  });
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('userSecretsClient — app/src/user_secrets.sdd (Exposes)', () => {
  it('listUserSecrets : GET /api/me/secrets rend les entrées (jamais de valeur)', async () => {
    const entries = [
      { reference: 'VNL_SECRET_PROXY', provider: 'Proxy malin', set: false, shared: true },
      { reference: 'VNL_SECRET_OPENAI', provider: 'OpenAI', set: true, shared: false },
    ];
    const spy = mockServer({ 'GET /api/me/secrets': () => json(entries) });
    await expect(listUserSecrets(createApiClient())).resolves.toEqual(entries);
    expect(spy).toHaveBeenCalledWith('/api/me/secrets', expect.any(Object));
  });

  it('setUserSecret : PUT /api/me/secrets/{reference} avec le corps { value }', async () => {
    const spy = mockServer({
      'PUT /api/me/secrets/VNL_SECRET_PROXY': () => new Response(null, { status: 204 }),
    });
    await setUserSecret('VNL_SECRET_PROXY', 'sk-personnel', createApiClient());
    const put = spy.mock.calls.find(
      ([u, i]) => String(u) === '/api/me/secrets/VNL_SECRET_PROXY' && i?.method === 'PUT',
    );
    expect(put).toBeDefined();
    expect(JSON.parse(String(put?.[1]?.body))).toEqual({ value: 'sk-personnel' });
  });

  it('removeUserSecret : DELETE /api/me/secrets/{reference}', async () => {
    const spy = mockServer({
      'DELETE /api/me/secrets/VNL_SECRET_PROXY': () => new Response(null, { status: 204 }),
    });
    await removeUserSecret('VNL_SECRET_PROXY', createApiClient());
    expect(
      spy.mock.calls.some(
        ([u, i]) => String(u) === '/api/me/secrets/VNL_SECRET_PROXY' && i?.method === 'DELETE',
      ),
    ).toBe(true);
  });

  it('la référence est URL-encodée dans le chemin', async () => {
    const spy = mockServer({
      'PUT /api/me/secrets/VNL_SECRET_PROXY%20x': () => new Response(null, { status: 204 }),
    });
    await setUserSecret('VNL_SECRET_PROXY x', 'v', createApiClient());
    expect(spy.mock.calls.some(([u]) => String(u).includes('VNL_SECRET_PROXY%20x'))).toBe(true);
  });
});