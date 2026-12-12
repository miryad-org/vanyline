import { afterEach, describe, expect, it, vi } from 'vitest';
import { createApiClient } from './client';
import { WidgetRunError, runWidget } from './widgetsClient';
import type { RunResponse } from '@vanyline/protocol';

// Scenarios de ScriptedWidget.sdd relatifs au client (le composant est au lot B). Le mock
// imite le VRAI serveur (app/src/widgets/run.rs) : POST /api/widgets/run rend 200 avec
// {status: 'ready'|'failed'}, 404 VNL-APP-WDG-001 et 422 VNL-APP-WDG-002 en corps JSON
// {"error": "<code>: <message>"}, et toute route inconnue rend une page HTML en 200.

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

const ready: RunResponse = {
  status: 'ready',
  output: { type: 'bar', config: { data: [{ label: 'ok', value: 0.93 }] } },
  computed_at: '2026-12-11T10:00:00Z',
  duration_ms: 120,
  cached: true,
};

afterEach(() => {
  vi.restoreAllMocks();
});

describe('widgetsClient', () => {
  it('Scenario: prêt puis actualiser — la réponse ready est rendue telle quelle, refresh: true part à l\'actualisation', async () => {
    let firstBody: Record<string, unknown> | undefined;
    let secondBody: Record<string, unknown> | undefined;
    setupFetch((method, url, body) => {
      if (method === 'POST' && url === '/api/widgets/run') {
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
      if (method === 'POST' && url === '/api/widgets/run') {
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
      error: { code: 'MRD-DASHBOARDS-018', message: 'le script a dépassé sa limite de durée' },
    };
    setupFetch((method, url) =>
      method === 'POST' && url === '/api/widgets/run' ? json(failed) : undefined,
    );

    await expect(runWidget(createApiClient(), { dashboard: 5, widget: 'w1' })).resolves.toEqual(failed);
  });

  it('404 VNL-APP-WDG-001 et 422 VNL-APP-WDG-002 portent leur code', async () => {
    const client = createApiClient();
    setupFetch((method, url) =>
      method === 'POST' && url === '/api/widgets/run'
        ? json({ error: 'VNL-APP-WDG-001: widget introuvable' }, 404)
        : undefined,
    );
    const notFound = await runWidget(client, { dashboard: 5, widget: 'w1' }).catch((e: unknown) => e);
    expect(notFound).toBeInstanceOf(WidgetRunError);
    expect(notFound).toMatchObject({ status: 404, code: 'VNL-APP-WDG-001' });

    setupFetch((method, url) =>
      method === 'POST' && url === '/api/widgets/run'
        ? json({ error: 'VNL-APP-WDG-002: contexte d\'écran incomplet' }, 422)
        : undefined,
    );
    const context = await runWidget(client, { dashboard: 5, widget: 'w1' }).catch((e: unknown) => e);
    expect(context).toMatchObject({ status: 422, code: 'VNL-APP-WDG-002' });
  });
});