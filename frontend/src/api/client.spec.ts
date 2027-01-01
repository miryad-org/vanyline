import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { ApiError, createApiClient, restoreSavedRoute } from './client';

describe('createApiClient', () => {
  let fetchSpy: ReturnType<typeof vi.spyOn>;

  beforeEach(() => {
    fetchSpy = vi.spyOn(globalThis, 'fetch');
    fetchSpy.mockClear();
    sessionStorage.clear();
  });

  it("get envoie credentials: 'include' et renvoie le JSON typé", async () => {
    const client = createApiClient();
    const mockData = { name: 'foo' };

    (fetchSpy as any).mockResolvedValue(
      new Response(JSON.stringify(mockData), { status: 200 }),
    );

    const result = await client.get<{ name: string }>('/api/resource');

    expect(fetchSpy).toHaveBeenCalledWith(
      '/api/resource',
      expect.objectContaining({
        method: 'GET',
        credentials: 'include',
        headers: {},
      }),
    );
    expect(result).toEqual(mockData);
  });

  it("post avec corps JSON envoie Content-Type et le corps sérialisé", async () => {
    const client = createApiClient();
    const mockData = { created: true };
    const input = { key: 'value' };

    (fetchSpy as any).mockResolvedValue(
      new Response(JSON.stringify(mockData), { status: 200 }),
    );

    await client.post('/api/resource', input);

    expect(fetchSpy).toHaveBeenCalledWith(
      '/api/resource',
      expect.objectContaining({
        method: 'POST',
        credentials: 'include',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(input),
      }),
    );
  });

  it("post sans corps envoie aucun Content-Type et pas de body", async () => {
    const client = createApiClient();
    const mockData = { created: true };

    (fetchSpy as any).mockResolvedValue(
      new Response(JSON.stringify(mockData), { status: 201 }),
    );

    await client.post<{ created: boolean }>('/api/resource', undefined);

    // body: undefined → la clé n'apparaît pas dans l'objet RequestInit de jsdom
    const callArgs = (fetchSpy as any).mock.calls[0];
    const init = callArgs[1] as RequestInit;
    expect(init.method).toBe('POST');
    expect(init.credentials).toBe('include');
    expect(init.headers).toEqual({});
    expect(init.body).toBeUndefined();
  });

  it("réponse non-ok avec corps JSON lève ApiError avec code extrait", async () => {
    const client = createApiClient();

    (fetchSpy as any).mockResolvedValue(
      new Response(
        JSON.stringify({ error: 'VNL-LLM-002: Model not found' }),
        { status: 422, headers: { 'Content-Type': 'application/json' } },
      ),
    );

    try {
      await client.get('/api/resource');
      expect.unreachable('should have thrown');
    } catch (err) {
      expect(err).toBeInstanceOf(ApiError);
      const apiErr = err as ApiError;
      expect(apiErr.status).toBe(422);
      expect(apiErr.code).toBe('VNL-LLM-002');
      expect(apiErr.message).toBe('VNL-LLM-002: Model not found');
    }
  });

  it("réponse non-ok sans corps JSON lève ApiError avec message HTTP <status>", async () => {
    const client = createApiClient();

    (fetchSpy as any).mockResolvedValue(
      new Response(null, { status: 500 }),
    );

    try {
      await client.get('/api/resource');
      expect.unreachable('should have thrown');
    } catch (err) {
      expect(err).toBeInstanceOf(ApiError);
      const apiErr = err as ApiError;
      expect(apiErr.status).toBe(500);
      expect(apiErr.code).toBeUndefined();
      expect(apiErr.message).toBe('HTTP 500');
    }
  });

  it("réponse non-ok avec corps non-JSON lève ApiError HTTP <status>", async () => {
    const client = createApiClient();

    (fetchSpy as any).mockResolvedValue(
      new Response('not json', {
        status: 500,
        headers: { 'Content-Type': 'text/plain' },
      }),
    );

    try {
      await client.get('/api/resource');
      expect.unreachable('should have thrown');
    } catch (err) {
      expect(err).toBeInstanceOf(ApiError);
      const apiErr = err as ApiError;
      expect(apiErr.status).toBe(500);
      expect(apiErr.message).toBe('HTTP 500');
    }
  });

  it('réponse 401 redirige vers /auth/login', async () => {
    vi.stubGlobal('location', { href: '', pathname: '/p/demo/s/base', search: '' });
    const client = createApiClient();
    (fetchSpy as any).mockResolvedValue(
      new Response(JSON.stringify({ error: 'VNL-AUTH-001: Not authenticated' }), {
        status: 401,
        headers: { 'Content-Type': 'application/json' },
      }),
    );

    await expect(client.get('/api/me')).rejects.toBeInstanceOf(ApiError);
    expect(window.location.href).toBe('/auth/login');

    vi.unstubAllGlobals();
  });

  it('delete avec réponse 401 redirige vers /auth/login', async () => {
    vi.stubGlobal('location', { href: '', pathname: '/p/demo/s/base', search: '' });
    const client = createApiClient();
    (fetchSpy as any).mockResolvedValue(
      new Response(JSON.stringify({ error: 'VNL-AUTH-001: Not authenticated' }), {
        status: 401,
        headers: { 'Content-Type': 'application/json' },
      }),
    );

    await expect(client.delete('/api/resource')).rejects.toBeInstanceOf(ApiError);
    expect(window.location.href).toBe('/auth/login');

    vi.unstubAllGlobals();
  });

  it("delete sur 204 ne tente pas de parser et résout void", async () => {
    const client = createApiClient();

    (fetchSpy as any).mockResolvedValue(
      new Response(null, { status: 204 }),
    );

    await expect(client.delete('/api/resource')).resolves.toBeUndefined();
    expect(fetchSpy).toHaveBeenCalledWith(
      '/api/resource',
      expect.objectContaining({
        method: 'DELETE',
        credentials: 'include',
        headers: {},
      }),
    );
  });

  it("erreur réseau lève ApiError avec status: 0", async () => {
    const client = createApiClient();

    (fetchSpy as any).mockRejectedValue(new Error('ENOTFOUND'));

    try {
      await client.get('/api/resource');
      expect.unreachable('should have thrown');
    } catch (err) {
      expect(err).toBeInstanceOf(ApiError);
      const apiErr = err as ApiError;
      expect(apiErr.status).toBe(0);
      expect(apiErr.message).toContain('Network error');
    }
  });

  it("delete erreur réseau lève ApiError avec status: 0", async () => {
    const client = createApiClient();

    (fetchSpy as any).mockRejectedValue(new Error('ENOTFOUND'));

    try {
      await client.delete('/api/resource');
      expect.unreachable('should have thrown');
    } catch (err) {
      expect(err).toBeInstanceOf(ApiError);
      const apiErr = err as ApiError;
      expect(apiErr.status).toBe(0);
      expect(apiErr.message).toContain('Network error');
    }
  });

  it("put envoie credentials et body sérialisé", async () => {
    const client = createApiClient();

    (fetchSpy as any).mockResolvedValue(
      new Response(JSON.stringify({ updated: true }), { status: 200 }),
    );

    await client.put('/api/resource', { name: 'bar' });

    expect(fetchSpy).toHaveBeenCalledWith(
      '/api/resource',
      expect.objectContaining({
        method: 'PUT',
        credentials: 'include',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ name: 'bar' }),
      }),
    );
  });

  it("utilise baseUrl pour construire le chemin", async () => {
    const client = createApiClient('http://localhost:8080');

    (fetchSpy as any).mockResolvedValue(
      new Response(JSON.stringify({ a: 1 }), { status: 200 }),
    );

    await client.get<{ a: number }>('/test');

    expect(fetchSpy).toHaveBeenCalledWith(
      'http://localhost:8080/test',
      expect.any(Object),
    );
  });

  it("reponse_sans_corps : POST 202 sans corps résout undefined sans SyntaxError", async () => {
    const client = createApiClient();

    (fetchSpy as any).mockResolvedValue(new Response(null, { status: 202, headers: { 'content-length': '0' } }));

    await expect(client.post('/api/runs/r1/cancel')).resolves.toBeUndefined();
  });

  it("reponse_sans_corps : POST 204 sans corps résout undefined", async () => {
    const client = createApiClient();

    (fetchSpy as any).mockResolvedValue(new Response(null, { status: 204 }));

    await expect(client.post('/api/resource', { a: 1 })).resolves.toBeUndefined();
  });

  it("reponse_sans_corps : une erreur 5xx sans corps garde ApiError HTTP <status>", async () => {
    const client = createApiClient();

    (fetchSpy as any).mockResolvedValue(new Response(null, { status: 503 }));

    await expect(client.post('/api/resource')).rejects.toMatchObject({
      status: 503,
      message: 'HTTP 503',
    });
  });

  it('reponse_sans_corps : un succès 200 au JSON malformé reste une erreur', async () => {
    vi.spyOn(globalThis, 'fetch').mockResolvedValueOnce(
      new Response('{pas du json', { status: 200 }),
    );
    const client = createApiClient();
    await expect(client.get('/api/x')).rejects.toBeInstanceOf(SyntaxError);
  });
});
/** Clés `sessionStorage` contractualisées par les tests du scenario
 *  « la reconnexion ramène où l'on était » (`client.sdd`) — littérales volontaires :
 *  elles figent le format stocké, pas seulement le comportement. */
const RETURN_ROUTE_KEY = 'vanyline:return-route';
const RETURN_ROUTE_AT_KEY = 'vanyline:return-route-at';

describe("la reconnexion ramène où l'on était (client.sdd)", () => {
  let fetchSpy: ReturnType<typeof vi.spyOn>;

  beforeEach(() => {
    fetchSpy = vi.spyOn(globalThis, 'fetch');
    fetchSpy.mockClear();
    sessionStorage.clear();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it('avant de partir vers /auth/login, un 401 garde la route actuelle dans sessionStorage', async () => {
    vi.stubGlobal('location', { href: '', pathname: '/p/demo/s/base', search: '' });
    const client = createApiClient();
    (fetchSpy as any).mockResolvedValue(
      new Response(JSON.stringify({ error: 'VNL-AUTH-001: Not authenticated' }), {
        status: 401,
        headers: { 'Content-Type': 'application/json' },
      }),
    );

    await expect(client.get('/api/me')).rejects.toBeInstanceOf(ApiError);

    expect(window.location.href).toBe('/auth/login');
    expect(sessionStorage.getItem(RETURN_ROUTE_KEY)).toBe('#/p/demo/s/base');
    expect(Number(sessionStorage.getItem(RETURN_ROUTE_AT_KEY))).toBeGreaterThan(0);
  });

  it('un stockage refusé à la sauvegarde n’empêche pas le départ vers /auth/login', async () => {
    vi.stubGlobal('location', { href: '', pathname: '/p/demo/s/base', search: '' });
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new DOMException('QuotaExceededError');
    });
    const client = createApiClient();
    (fetchSpy as any).mockResolvedValue(
      new Response(JSON.stringify({ error: 'VNL-AUTH-001: Not authenticated' }), {
        status: 401,
        headers: { 'Content-Type': 'application/json' },
      }),
    );

    await expect(client.get('/api/me')).rejects.toBeInstanceOf(ApiError);

    expect(window.location.href).toBe('/auth/login');
  });

  it("au démarrage à l'accueil, la route gardée est rétablie UNE fois puis effacée", () => {
    vi.stubGlobal('location', { href: '', pathname: '/', search: '' });
    seedReturnRoute('#/p/demo/s/base', Date.now());
    const navigate = vi.fn();

    restoreSavedRoute(navigate);

    expect(navigate).toHaveBeenCalledTimes(1);
    expect(navigate).toHaveBeenCalledWith('/p/demo/s/base');
    expect(sessionStorage.getItem(RETURN_ROUTE_KEY)).toBeNull();
    expect(sessionStorage.getItem(RETURN_ROUTE_AT_KEY)).toBeNull();

    // Un second démarrage ne la rétablit pas : la valeur a été effacée.
    restoreSavedRoute(navigate);
    expect(navigate).toHaveBeenCalledTimes(1);
  });

  it('une valeur de plus de 10 minutes est ignorée', () => {
    vi.stubGlobal('location', { href: '', pathname: '/', search: '' });
    seedReturnRoute('#/p/demo/s/base', Date.now() - 11 * 60 * 1000);
    const navigate = vi.fn();

    restoreSavedRoute(navigate);

    expect(navigate).not.toHaveBeenCalled();
  });

  it('une valeur qui ne commence pas par #/ est ignorée', () => {
    vi.stubGlobal('location', { href: '', pathname: '/', search: '' });
    seedReturnRoute('https://example.org/p/demo', Date.now());
    const navigate = vi.fn();

    restoreSavedRoute(navigate);

    expect(navigate).not.toHaveBeenCalled();
  });

  it("un démarrage ailleurs qu'à l'accueil ignore la route gardée", () => {
    vi.stubGlobal('location', { href: '', pathname: '/settings', search: '' });
    seedReturnRoute('#/p/demo/s/base', Date.now());
    const navigate = vi.fn();

    restoreSavedRoute(navigate);

    expect(navigate).not.toHaveBeenCalled();
  });

  it("un stockage refusé au démarrage n'est pas une erreur", () => {
    vi.stubGlobal('location', { href: '', pathname: '/', search: '' });
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new DOMException('SecurityError');
    });

    expect(() => restoreSavedRoute(vi.fn())).not.toThrow();
  });
});

function seedReturnRoute(route: string, at: number): void {
  sessionStorage.setItem(RETURN_ROUTE_KEY, route);
  sessionStorage.setItem(RETURN_ROUTE_AT_KEY, String(at));
}

/** Scenario « un 401 rafraîchit la session » (`client.sdd`, tâche 0.2.0) : un 401
 *  déclenche `POST /auth/refresh` — un seul vol, partagé entre les appels en vol — ;
 *  si le refresh rend 2xx, chaque appel est rejoué une fois ; si le refresh est
 *  refusé ou que le rejeu rend encore 401, la route est gardée et on part vers
 *  `/auth/login`. Tous les chemins 401 de `client.ts` sont couverts : `request`
 *  (get/post/put), `requestVoid` (delete) et `open`. */
describe('un 401 rafraîchit la session (client.sdd)', () => {
  const REFRESH_PATH = '/auth/refresh';

  let fetchSpy: ReturnType<typeof vi.spyOn>;

  beforeEach(() => {
    fetchSpy = vi.spyOn(globalThis, 'fetch');
    fetchSpy.mockClear();
    sessionStorage.clear();
    vi.stubGlobal('location', { href: '', pathname: '/p/demo/s/base', search: '' });
  });

  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  /** Nombre de requêtes fetch dont l'URL est `path` (toutes méthodes confondues). */
  function callsTo(path: string): number {
    return (fetchSpy as any).mock.calls.filter(
      (call: unknown[]) => (typeof call[0] === 'string' ? call[0] : String(call[0])) === path,
    ).length;
  }

  function expiredResponse(): Response {
    return new Response(JSON.stringify({ error: 'VNL-AUTH-001: Session expirée' }), {
      status: 401,
      headers: { 'Content-Type': 'application/json' },
    });
  }

  it('trois appels en vol sur 401 : un seul refresh, les trois rejoués une fois et aboutissant, aucune navigation', async () => {
    const attempts = new Map<string, number>();
    (fetchSpy as any).mockImplementation(async (input: unknown, init?: RequestInit) => {
      const method = (init?.method ?? 'GET').toUpperCase();
      const url = typeof input === 'string' ? input : String(input);
      const key = `${method} ${url}`;
      const attempt = (attempts.get(key) ?? 0) + 1;
      attempts.set(key, attempt);
      if (url === REFRESH_PATH) {
        return new Response(null, { status: 204 });
      }
      if (attempt === 1) {
        return expiredResponse();
      }
      return new Response(JSON.stringify({ ok: key }), {
        status: 200,
        headers: { 'Content-Type': 'application/json' },
      });
    });
    const client = createApiClient();

    const results = await Promise.all([
      client.get<{ ok: string }>('/api/a'),
      client.post<{ ok: string }>('/api/b', { x: 1 }),
      client.delete('/api/c'),
    ]);

    // Un seul rafraîchissement demandé, sans corps ni Content-Type, avec le cookie.
    const refreshes = (fetchSpy as any).mock.calls.filter(
      (call: unknown[]) => call[0] === REFRESH_PATH,
    );
    expect(refreshes).toHaveLength(1);
    expect(refreshes[0][1].method).toBe('POST');
    expect(refreshes[0][1].credentials).toBe('include');
    expect(refreshes[0][1].body).toBeUndefined();
    expect(refreshes[0][1].headers).toEqual({});

    // Les trois appels rejoués une fois, et aboutissent.
    expect(results[0]).toEqual({ ok: 'GET /api/a' });
    expect(results[1]).toEqual({ ok: 'POST /api/b' });
    expect(results[2]).toBeUndefined();
    expect(attempts.get('GET /api/a')).toBe(2);
    expect(attempts.get('POST /api/b')).toBe(2);
    expect(attempts.get('DELETE /api/c')).toBe(2);

    // Aucune navigation.
    expect(window.location.href).toBe('');
  });

  it('refresh refusé : la route est gardée et on part vers /auth/login', async () => {
    (fetchSpy as any).mockImplementation(async (input: unknown) => {
      const url = typeof input === 'string' ? input : String(input);
      if (url === REFRESH_PATH) {
        return new Response(null, { status: 401 });
      }
      return expiredResponse();
    });
    const client = createApiClient();

    await expect(client.get('/api/me')).rejects.toBeInstanceOf(ApiError);

    // Le refresh a bien été demandé (une seule fois) avant de partir.
    expect(callsTo(REFRESH_PATH)).toBe(1);
    expect(window.location.href).toBe('/auth/login');
    expect(sessionStorage.getItem(RETURN_ROUTE_KEY)).toBe('#/p/demo/s/base');
  });

  it('rejeu encore 401 : la route est gardée et on part vers /auth/login', async () => {
    const attempts = new Map<string, number>();
    (fetchSpy as any).mockImplementation(async (input: unknown) => {
      const url = typeof input === 'string' ? input : String(input);
      if (url === REFRESH_PATH) {
        return new Response(null, { status: 204 });
      }
      const attempt = (attempts.get(url) ?? 0) + 1;
      attempts.set(url, attempt);
      return expiredResponse();
    });
    const client = createApiClient();

    await expect(client.get('/api/me')).rejects.toBeInstanceOf(ApiError);

    // Refresh demandé une fois, appel original rejoué une fois (deux tentatives).
    expect(callsTo(REFRESH_PATH)).toBe(1);
    expect(attempts.get('/api/me')).toBe(2);
    expect(window.location.href).toBe('/auth/login');
    expect(sessionStorage.getItem(RETURN_ROUTE_KEY)).toBe('#/p/demo/s/base');
  });

  it('refresh en erreur réseau : refusé — la route est gardée et on part vers /auth/login', async () => {
    (fetchSpy as any).mockImplementation(async (input: unknown) => {
      const url = typeof input === 'string' ? input : String(input);
      if (url === REFRESH_PATH) {
        throw new TypeError('Failed to fetch');
      }
      return expiredResponse();
    });
    const client = createApiClient();

    await expect(client.get('/api/me')).rejects.toBeInstanceOf(ApiError);

    expect(callsTo(REFRESH_PATH)).toBe(1);
    expect(window.location.href).toBe('/auth/login');
    expect(sessionStorage.getItem(RETURN_ROUTE_KEY)).toBe('#/p/demo/s/base');
  });

  it('open sur 401 : refresh puis rejeu abouti — la réponse rejouée est rendue, aucune navigation', async () => {
    const attempts = new Map<string, number>();
    (fetchSpy as any).mockImplementation(async (input: unknown) => {
      const url = typeof input === 'string' ? input : String(input);
      if (url === REFRESH_PATH) {
        return new Response(null, { status: 204 });
      }
      const attempt = (attempts.get(url) ?? 0) + 1;
      attempts.set(url, attempt);
      if (attempt === 1) {
        return new Response(null, { status: 401 });
      }
      return new Response(JSON.stringify({ events: [1, 2] }), {
        status: 200,
        headers: { 'Content-Type': 'application/json' },
      });
    });
    const client = createApiClient();

    const response = await client.open('/api/v1/lymaille/conversations/c1/events');

    expect(response.status).toBe(200);
    expect(await response.json()).toEqual({ events: [1, 2] });
    expect(callsTo(REFRESH_PATH)).toBe(1);
    expect(attempts.get('/api/v1/lymaille/conversations/c1/events')).toBe(2);
    expect(window.location.href).toBe('');
  });

  it('open sur 401 avec refresh refusé : la route est gardée, départ vers /auth/login, la réponse 401 est rendue', async () => {
    (fetchSpy as any).mockImplementation(async (input: unknown) => {
      const url = typeof input === 'string' ? input : String(input);
      if (url === REFRESH_PATH) {
        return new Response(null, { status: 403 });
      }
      return expiredResponse();
    });
    const client = createApiClient();

    const response = await client.open('/api/x');

    expect(response.status).toBe(401);
    expect(callsTo(REFRESH_PATH)).toBe(1);
    expect(window.location.href).toBe('/auth/login');
    expect(sessionStorage.getItem(RETURN_ROUTE_KEY)).toBe('#/p/demo/s/base');
  });
});

/** Clé `sessionStorage` contractualisée par les tests du scenario
 *  « une route qui rend toujours 401 ne boucle pas » (`client.sdd`) — littérale
 *  volontaire : elle fige le format stocké, pas seulement le comportement. */
const RETURN_ROUTE_RESTORED_AT_KEY = 'vanyline:return-route-restored-at';

describe('une route qui rend toujours 401 ne boucle pas (client.sdd)', () => {
  let fetchSpy: ReturnType<typeof vi.spyOn>;

  beforeEach(() => {
    fetchSpy = vi.spyOn(globalThis, 'fetch');
    fetchSpy.mockClear();
    sessionStorage.clear();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  function expiredResponse(): Response {
    return new Response(JSON.stringify({ error: 'VNL-AUTH-001: Session expirée' }), {
      status: 401,
      headers: { 'Content-Type': 'application/json' },
    });
  }

  /** Appel toujours 401, refresh toujours refusé (`/auth/refresh` rend 401). */
  function mockAlwaysExpired(): void {
    (fetchSpy as any).mockImplementation(async (input: unknown) => {
      const url = typeof input === 'string' ? input : String(input);
      if (url === '/auth/refresh') {
        return new Response(null, { status: 401 });
      }
      return expiredResponse();
    });
  }

  it("l'instant du rétablissement est gardé dans sessionStorage quand la route est rétablie", () => {
    vi.stubGlobal('location', { href: '', pathname: '/', search: '' });
    seedReturnRoute('#/p/demo/s/base', Date.now());
    const navigate = vi.fn();

    restoreSavedRoute(navigate);

    expect(navigate).toHaveBeenCalledWith('/p/demo/s/base');
    const restoredAt = Number(sessionStorage.getItem(RETURN_ROUTE_RESTORED_AT_KEY));
    expect(Number.isFinite(restoredAt)).toBe(true);
    expect(restoredAt).toBeGreaterThan(0);
  });

  it('401 moins d’une minute après le rétablissement : départ vers /auth/login sans garder la route (au retour, accueil)', async () => {
    // Route rétablie après reconnexion, il y a moins d'une minute.
    vi.stubGlobal('location', { href: '', pathname: '/', search: '' });
    seedReturnRoute('#/p/demo/s/base', Date.now());
    restoreSavedRoute(vi.fn());
    // De retour sur la page rétablie.
    vi.stubGlobal('location', { href: '', pathname: '/p/demo/s/base', search: '' });
    mockAlwaysExpired();
    const client = createApiClient();

    await expect(client.get('/api/me')).rejects.toBeInstanceOf(ApiError);

    expect(window.location.href).toBe('/auth/login');
    // La route n'est PAS gardée : au retour après reconnexion, on reste sur
    // l'accueil — pas de boucle rétablissement → 401 → login → rétablissement.
    expect(sessionStorage.getItem(RETURN_ROUTE_KEY)).toBeNull();
    expect(sessionStorage.getItem(RETURN_ROUTE_AT_KEY)).toBeNull();
  });

  it("plus d'une minute après le rétablissement : la route est de nouveau gardée", async () => {
    vi.stubGlobal('location', { href: '', pathname: '/p/demo/s/base', search: '' });
    seedReturnRoute('#/p/demo/s/base', Date.now());
    restoreSavedRoute(vi.fn());
    // Le rétablissement date de plus d'une minute (la fenêtre est dépassée).
    sessionStorage.setItem(
      RETURN_ROUTE_RESTORED_AT_KEY,
      String(Date.now() - 90 * 1000),
    );
    mockAlwaysExpired();
    const client = createApiClient();

    await expect(client.get('/api/me')).rejects.toBeInstanceOf(ApiError);

    expect(window.location.href).toBe('/auth/login');
    expect(sessionStorage.getItem(RETURN_ROUTE_KEY)).toBe('#/p/demo/s/base');
    expect(Number(sessionStorage.getItem(RETURN_ROUTE_AT_KEY))).toBeGreaterThan(0);
  });

  it('stockage refusé à la garde de l’instant du rétablissement : pas une erreur, la route est rétablie quand même', () => {
    vi.stubGlobal('location', { href: '', pathname: '/', search: '' });
    seedReturnRoute('#/p/demo/s/base', Date.now());
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new DOMException('QuotaExceededError');
    });
    const navigate = vi.fn();

    expect(() => restoreSavedRoute(navigate)).not.toThrow();
    expect(navigate).toHaveBeenCalledWith('/p/demo/s/base');
  });

  it('stockage refusé à la lecture de l’instant du rétablissement sur 401 : pas une erreur, départ vers /auth/login', async () => {
    vi.stubGlobal('location', { href: '', pathname: '/p/demo/s/base', search: '' });
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new DOMException('SecurityError');
    });
    mockAlwaysExpired();
    const client = createApiClient();

    await expect(client.get('/api/me')).rejects.toBeInstanceOf(ApiError);

    expect(window.location.href).toBe('/auth/login');
  });
});

/** Tâche 0.2.0 « jamais de message vide » (`client.sdd`) : un corps d'erreur JSON
 *  dont le message est vide ou absent donne `HTTP <statut>` ; le message d'une
 *  `ApiError` n'est jamais vide. */
describe('jamais de message vide (client.sdd)', () => {
  let fetchSpy: ReturnType<typeof vi.spyOn>;

  beforeEach(() => {
    fetchSpy = vi.spyOn(globalThis, 'fetch');
    fetchSpy.mockClear();
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  function jsonError(body: unknown, status: number): Response {
    return new Response(JSON.stringify(body), {
      status,
      headers: { 'Content-Type': 'application/json' },
    });
  }

  it('Scenario: erreur au message vide — une réponse 404 {"error": ""} donne le message HTTP 404', async () => {
    (fetchSpy as any).mockResolvedValue(jsonError({ error: '' }, 404));
    const client = createApiClient();

    await expect(client.get('/api/resource')).rejects.toMatchObject({
      name: 'ApiError',
      status: 404,
      message: 'HTTP 404',
    });
  });

  it('un message absent (corps JSON sans error) donne aussi HTTP <statut>', async () => {
    (fetchSpy as any).mockResolvedValue(jsonError({ detail: 'x' }, 422));
    const client = createApiClient();

    await expect(client.get('/api/resource')).rejects.toMatchObject({
      name: 'ApiError',
      status: 422,
      message: 'HTTP 422',
    });
  });

  it('le chemin delete ne rend jamais un message vide', async () => {
    (fetchSpy as any).mockResolvedValue(jsonError({ error: '' }, 409));
    const client = createApiClient();

    await expect(client.delete('/api/resource')).rejects.toMatchObject({
      name: 'ApiError',
      status: 409,
      message: 'HTTP 409',
    });
  });

  it('un message non vide reste le message du corps', async () => {
    (fetchSpy as any).mockResolvedValue(
      jsonError({ error: 'VNL-LLM-008: contexte trop long' }, 422),
    );
    const client = createApiClient();

    await expect(client.get('/api/resource')).rejects.toMatchObject({
      name: 'ApiError',
      status: 422,
      code: 'VNL-LLM-008',
      message: 'VNL-LLM-008: contexte trop long',
    });
  });
});
