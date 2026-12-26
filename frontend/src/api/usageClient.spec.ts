import { afterEach, describe, expect, it, vi } from 'vitest';
import { createApiClient } from './client';
import { getProjectUsage, getSandboxUsage } from './usageClient';

// Contrat : UsageWidget.sdd `Owns` (usageClient.ts) — les deux relais de l'app
// (`app/src/api/usage.sdd` §Exposes) :
// `GET /api/sandboxes/{name}/usage?range=1h|24h|7d` et `GET /api/projects/{name}/usage`.
// Le client ne fait que composer l'URL et rendre le JSON : aucune expression PromQL n'est
// construite ici (Must not de UsageWidget.sdd). fetch est remplacé par route, comme dans
// memoryClient.spec.ts.

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

function mockServer(routes: Record<string, () => Response>) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
    const method = (init?.method ?? 'GET').toUpperCase();
    const url = typeof input === 'string' ? input : String(input);
    const route = routes[`${method} ${url.split('?')[0]}`];
    if (route) return route();
    return new Response('<!doctype html><html></html>', {
      status: 200,
      headers: { 'Content-Type': 'text/html' },
    });
  });
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('usageClient — relais de l\'app (`app/src/api/usage.sdd`)', () => {
  it('getSandboxUsage : GET /api/sandboxes/{name}/usage?range=… , nom URL-encodé', async () => {
    const spy = mockServer({
      'GET /api/sandboxes/sb%20a/usage': () =>
        json({ enabled: true, cpu: [[1, 0.5]], memory: [[1, 1024]] }),
    });
    await getSandboxUsage('sb a', '24h', createApiClient());
    expect(spy.mock.calls[0]?.[0]).toBe('/api/sandboxes/sb%20a/usage?range=24h');
  });

  it('getSandboxUsage : le corps rendu tel quel (séries de points)', async () => {
    mockServer({
      'GET /api/sandboxes/sb/usage': () =>
        json({ enabled: true, cpu: [[1_000, 0.5], [1_030, 0.25]], memory: [[1_000, 2048]] }),
    });
    await expect(getSandboxUsage('sb', '1h', createApiClient())).resolves.toEqual({
      enabled: true,
      cpu: [
        [1_000, 0.5],
        [1_030, 0.25],
      ],
      memory: [[1_000, 2048]],
    });
  });

  it('getSandboxUsage : Prometheus non configuré — { enabled: false } rendu tel quel', async () => {
    mockServer({ 'GET /api/sandboxes/sb/usage': () => json({ enabled: false }) });
    await expect(getSandboxUsage('sb', '7d', createApiClient())).resolves.toEqual({
      enabled: false,
    });
  });

  it('getProjectUsage : GET /api/projects/{name}/usage, volumes projet et home', async () => {
    const spy = mockServer({
      'GET /api/projects/mon%20projet/usage': () =>
        json({
          enabled: true,
          project: {
            used_bytes: 5_368_709_120,
            capacity_bytes: 10_737_418_240,
            source: 'kubelet',
            measured_at: null,
            partial: false,
          },
          home: {
            used_bytes: null,
            capacity_bytes: 1_073_741_824,
            source: null,
            measured_at: '2026-12-20T09:00:00+00:00',
            partial: true,
          },
        }),
    });
    const usage = await getProjectUsage('mon projet', createApiClient());
    expect(spy.mock.calls[0]?.[0]).toBe('/api/projects/mon%20projet/usage');
    expect(usage).toEqual({
      enabled: true,
      project: {
        used_bytes: 5_368_709_120,
        capacity_bytes: 10_737_418_240,
        source: 'kubelet',
        measured_at: null,
        partial: false,
      },
      home: {
        used_bytes: null,
        capacity_bytes: 1_073_741_824,
        source: null,
        measured_at: '2026-12-20T09:00:00+00:00',
        partial: true,
      },
    });
  });

  it('les deux routes propagent l\'erreur HTTP (502 du relais)', async () => {
    mockServer({
      'GET /api/sandboxes/sb/usage': () => json({ error: 'VNL-APP-USG-002' }, 502),
      'GET /api/projects/p/usage': () => json({ error: 'VNL-APP-USG-002' }, 502),
    });
    await expect(getSandboxUsage('sb', '1h', createApiClient())).rejects.toMatchObject({
      status: 502,
    });
    await expect(getProjectUsage('p', createApiClient())).rejects.toMatchObject({ status: 502 });
  });
});