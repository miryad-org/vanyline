import { afterEach, describe, expect, it, vi } from 'vitest';
import { createApiClient } from './client';
import { WidgetRunError, runWidget } from './widgetsClient';
import type { RunResponse } from '@vanyline/protocol';

// Scenarios de ScriptedWidget.sdd relatifs au client (le composant est au lot B). Le mock
// imite le VRAI serveur (miryad-core `src/dashboards/routes.rs`) : POST
// /api/v1/dashboards/widgets/run rend 200 avec {status: 'ready'|'failed'}, un 404 EN TEXTE
// « MRD-REST-001: resource not found » (tableau absent ou d'autrui) et un 422 EN TEXTE
// « MRD-REST-005: invalid input: MRD-DASHBOARDS-0NN: … » (contexte refusé ou absent), et
// toute route inconnue rend une page HTML en 200.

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

// Le serveur rend `duration_ms` (u64) en NOMBRE JSON — le type généré `RunResponse`
// (ts-rs) le mappe en `bigint` : écart type/fil signalé au rapport, le client ne fait que
// caster. Les corps de mock imitent donc le FIL : nombre.
const ready = {
  status: 'ready',
  output: { type: 'bar', config: { data: [{ label: 'ok', value: 0.93 }] } },
  computed_at: '2026-12-11T10:00:00Z',
  duration_ms: 120,
  cached: true,
};

const text = (body: string, status: number): Response =>
  new Response(body, { status, headers: { 'Content-Type': 'text/plain' } });

afterEach(() => {
  vi.restoreAllMocks();
});

describe('widgetsClient', () => {
  it('Scenario: prêt puis actualiser — la réponse ready est rendue telle quelle, refresh: true part à l\'actualisation', async () => {
    let firstBody: Record<string, unknown> | undefined;
    let secondBody: Record<string, unknown> | undefined;
    setupFetch((method, url, body) => {
      if (method === 'POST' && url === '/api/v1/dashboards/widgets/run') {
        if (firstBody === undefined) {
          firstBody = JSON.parse(String(body)) as Record<string, unknown>;
          return json(ready);
        }
        secondBody = JSON.parse(String(body)) as Record<string, unknown>;
        return json({ ...ready, cached: false });
      }
      return undefined;
    });

    const client = createApiClient();
    await expect(runWidget(client, { dashboard: 5, widget: 'w1' })).resolves.toEqual(ready);
    await expect(runWidget(client, { dashboard: 5, widget: 'w1', refresh: true })).resolves.toMatchObject({
      status: 'ready',
      cached: false,
    });

    expect(firstBody).toEqual({ dashboard: 5, widget: 'w1' });
    expect(secondBody).toEqual({ dashboard: 5, widget: 'w1', refresh: true });
  });

  it('Scenario: le script n\'est jamais envoyé — le corps ne contient que dashboard, widget, refresh?, sandbox?', async () => {
    let sentBody: Record<string, unknown> | undefined;
    setupFetch((method, url, body) => {
      if (method === 'POST' && url === '/api/v1/dashboards/widgets/run') {
        sentBody = JSON.parse(String(body)) as Record<string, unknown>;
        return json(ready);
      }
      return undefined;
    });

    await runWidget(createApiClient(), { dashboard: 5, widget: 'w1', sandbox: 'sb1' });

    expect(sentBody).toEqual({ dashboard: 5, widget: 'w1', sandbox: 'sb1' });
    expect(Object.keys(sentBody as object).sort()).toEqual(['dashboard', 'sandbox', 'widget']);
    expect(sentBody).not.toHaveProperty('script');
  });

  it('Scenario: en cours puis interrompre — l\'AbortSignal annule la requête, aucun résultat partiel', async () => {
    // Le mock respecte le signal, comme le vrai fetch : la requête ne se résout que si
    // l'annulation n'arrive pas.
    vi.spyOn(globalThis, 'fetch').mockImplementation(
      (_url: unknown, init?: RequestInit) =>
        new Promise<Response>((_resolve, reject) => {
          init?.signal?.addEventListener(
            'abort',
            () => reject(new DOMException('The user aborted a request.', 'AbortError')),
            { once: true },
          );
        }),
    );

    const controller = new AbortController();
    const pending = runWidget(createApiClient(), { dashboard: 5, widget: 'w1' }, controller.signal);
    controller.abort();
    await expect(pending).rejects.toMatchObject({ name: 'AbortError' });
  });

  it('Scenario: échec relançable — la réponse failed (statut 200) est rendue avec son code et son message', async () => {
    const failed: RunResponse = {
      status: 'failed',
      error: { code: 'MRD-DASHBOARDS-017', message: 'script failed: boom' },
    };
    setupFetch((method, url) =>
      method === 'POST' && url === '/api/v1/dashboards/widgets/run' ? json(failed) : undefined,
    );

    await expect(runWidget(createApiClient(), { dashboard: 5, widget: 'w1' })).resolves.toEqual(failed);
  });

  it('404 « MRD-REST-001: resource not found » et 422 « MRD-DASHBOARDS-031 » portent leur code', async () => {
    const client = createApiClient();
    // Tableau absent ou d'autrui : 404 EN TEXTE (RestError::NotFound), pas de JSON.
    setupFetch((method, url) =>
      method === 'POST' && url === '/api/v1/dashboards/widgets/run'
        ? text('MRD-REST-001: resource not found', 404)
        : undefined,
    );
    const notFound = await runWidget(client, { dashboard: 5, widget: 'w1' }).catch((e: unknown) => e);
    expect(notFound).toBeInstanceOf(WidgetRunError);
    expect(notFound).toMatchObject({ status: 404, code: 'MRD-REST-001' });

    // Contexte refusé par l'hôte : 422 EN TEXTE enveloppé — le code du domaine prime sur
    // MRD-REST-005.
    setupFetch((method, url) =>
      method === 'POST' && url === '/api/v1/dashboards/widgets/run'
        ? text('MRD-REST-005: invalid input: MRD-DASHBOARDS-031: widget context refused', 422)
        : undefined,
    );
    const context = await runWidget(client, { dashboard: 5, widget: 'w1' }).catch((e: unknown) => e);
    expect(context).toMatchObject({ status: 422, code: 'MRD-DASHBOARDS-031' });
  });
});