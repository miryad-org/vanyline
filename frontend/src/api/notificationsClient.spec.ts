// Contrat : ./notifications.sdd (« notificationsClient ») — formes de la crate
// miryad-core 0.6 (`/api/v1/notifications` : liste, `items`, `count`, `read-group`,
// `read-all`, `kinds`, `mutes`, `{id}/read`) et de l'app (`GET /api/runs/by-key/{run_key}`,
// `app/src/api/workflows.sdd`). Via `client.ts` : cookie, erreurs typées.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createApiClient } from './client';
import { createNotificationsClient } from './notificationsClient';

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

describe('notificationsClient', () => {
  let fetchSpy: ReturnType<typeof vi.spyOn>;
  const seenUrls: string[] = [];

  beforeEach(() => {
    fetchSpy = vi.spyOn(globalThis, 'fetch');
    fetchSpy.mockReset();
    seenUrls.length = 0;
  });

  afterEach(() => {
    fetchSpy.mockRestore();
  });

  /** Faux serveur : répond `body`/`status` et enregistre chaque URL vue. */
  function serve(body: unknown, status = 200): void {
    fetchSpy.mockImplementation(async (url: string) => {
      seenUrls.push(url);
      return jsonResponse(body, status);
    });
  }

  /** Faux serveur sans corps (204) : enregistre chaque URL vue. */
  function serveEmpty(status = 204): void {
    fetchSpy.mockImplementation(async (url: string) => {
      seenUrls.push(url);
      return new Response(null, { status });
    });
  }

  function lastInit(): RequestInit {
    return fetchSpy.mock.calls[fetchSpy.mock.calls.length - 1][1] as RequestInit;
  }

  it('getCounts — GET /api/v1/notifications/count ; { unread, groups } (la crate rend unread_groups)', async () => {
    serve({ unread: 3, unread_groups: 2 });
    const client = createNotificationsClient(createApiClient());

    const counts = await client.getCounts();

    expect(seenUrls).toEqual(['/api/v1/notifications/count']);
    expect(lastInit().method).toBe('GET');
    expect(lastInit().credentials).toBe('include');
    expect(counts).toEqual({ unread: 3, groups: 2 });
  });

  it('listGroups — GET /api/v1/notifications ; include_read optionnel (absent/false : query absente)', async () => {
    const page = {
      items: [{ kind: 'workflow.run.finished', scope: 'projet/demo', count: 2, unread: 1, latest_id: 7, latest_at: '2026-12-20T10:00:00Z', latest_payload: {} }],
      page: 1,
      per_page: 20,
      total_items: 1,
      total_pages: 1,
    };
    serve(page);
    const client = createNotificationsClient(createApiClient());

    expect(await client.listGroups()).toEqual(page);
    expect(seenUrls).toEqual(['/api/v1/notifications']);

    await client.listGroups({ includeRead: true });
    expect(seenUrls[1]).toBe('/api/v1/notifications?include_read=true');

    await client.listGroups({ includeRead: false });
    expect(seenUrls[2]).toBe('/api/v1/notifications');
  });

  it('listItems — GET /api/v1/notifications/items ; kind et scope REQUIS (query), include_read optionnel', async () => {
    const page = {
      items: [{ id: 7, kind: 'workflow.run.finished', scope: 'projet/demo', payload: { run_key: 'k1' }, created_at: '2026-12-20T10:00:00Z', read_at: null }],
      page: 1,
      per_page: 20,
      total_items: 1,
      total_pages: 1,
    };
    serve(page);
    const client = createNotificationsClient(createApiClient());

    const result = await client.listItems({ group: { kind: 'workflow.run.finished', scope: 'projet/demo' } });

    expect(result).toEqual(page);
    expect(seenUrls[0]).toBe('/api/v1/notifications/items?kind=workflow.run.finished&scope=projet%2Fdemo');

    await client.listItems({ group: { kind: 'k', scope: 's' }, includeRead: true });
    expect(seenUrls[1]).toBe('/api/v1/notifications/items?kind=k&scope=s&include_read=true');
  });

  it('markRead — POST /api/v1/notifications/{id}/read sans corps ni Content-Type ; 204 → undefined', async () => {
    serveEmpty();
    const client = createNotificationsClient(createApiClient());

    await expect(client.markRead(7)).resolves.toBeUndefined();

    expect(seenUrls).toEqual(['/api/v1/notifications/7/read']);
    const init = lastInit();
    expect(init.method).toBe('POST');
    expect(init.body).toBeUndefined();
    expect((init.headers as Record<string, string>)['Content-Type']).toBeUndefined();
  });

  it('markGroupRead — POST /api/v1/notifications/read-group { kind, scope, up_to: latest_id } ; { marked }', async () => {
    serve({ marked: 3 });
    const client = createNotificationsClient(createApiClient());

    const result = await client.markGroupRead({ kind: 'workflow.run.finished', scope: 'projet/demo', latest_id: 42 });

    expect(seenUrls).toEqual(['/api/v1/notifications/read-group']);
    expect(lastInit().body).toBe(
      JSON.stringify({ kind: 'workflow.run.finished', scope: 'projet/demo', up_to: 42 }),
    );
    expect(result).toEqual({ marked: 3 });
  });

  it('markAllRead — POST /api/v1/notifications/read-all { up_to: upTo } (la borne est la plus grande id affichée, jamais MAX_SAFE_INTEGER)', async () => {
    serve({ marked: 2 });
    const client = createNotificationsClient(createApiClient());

    const result = await client.markAllRead(42);

    expect(seenUrls).toEqual(['/api/v1/notifications/read-all']);
    // Le corps porte la borne reçue : une notification d'id supérieur reste non lue.
    expect(lastInit().body).toBe(JSON.stringify({ up_to: 42 }));
    expect(result).toEqual({ marked: 2 });
  });

  it('listKinds — GET /api/v1/notifications/kinds', async () => {
    const kinds = [{ name: 'workflow.run.finished', description: 'Fin de run' }];
    serve(kinds);
    const client = createNotificationsClient(createApiClient());

    expect(await client.listKinds()).toEqual(kinds);
    expect(seenUrls).toEqual(['/api/v1/notifications/kinds']);
  });

  it('listMutes — GET /api/v1/notifications/mutes', async () => {
    const mutes = [{ id: 5, kind: 'workflow.run.finished', scope: null }];
    serve(mutes);
    const client = createNotificationsClient(createApiClient());

    expect(await client.listMutes()).toEqual(mutes);
    expect(seenUrls).toEqual(['/api/v1/notifications/mutes']);
  });

  it('addMute — POST /api/v1/notifications/mutes { kind, scope? } (scope absent = toutes les portées)', async () => {
    serve({ id: 9, kind: 'workflow.run.finished', scope: 'projet/demo' }, 201);
    const client = createNotificationsClient(createApiClient());

    const mute = await client.addMute({ kind: 'workflow.run.finished', scope: 'projet/demo' });

    expect(seenUrls).toEqual(['/api/v1/notifications/mutes']);
    expect(lastInit().body).toBe(JSON.stringify({ kind: 'workflow.run.finished', scope: 'projet/demo' }));
    expect(mute).toEqual({ id: 9, kind: 'workflow.run.finished', scope: 'projet/demo' });

    await client.addMute({ kind: 'workflow.run.finished' });
    expect(lastInit().body).toBe(JSON.stringify({ kind: 'workflow.run.finished' }));
  });

  it('removeMute — DELETE /api/v1/notifications/mutes/{id}', async () => {
    serveEmpty();
    const client = createNotificationsClient(createApiClient());

    await expect(client.removeMute(5)).resolves.toBeUndefined();

    expect(seenUrls).toEqual(['/api/v1/notifications/mutes/5']);
    expect(lastInit().method).toBe('DELETE');
  });

  it('resolveRun — GET /api/runs/by-key/{run_key} (clé encodée) → { project, run_id }', async () => {
    serve({ project: 'demo', run_id: 'r1' });
    const client = createNotificationsClient(createApiClient());

    expect(await client.resolveRun('k1')).toEqual({ project: 'demo', run_id: 'r1' });
    expect(seenUrls).toEqual(['/api/runs/by-key/k1']);

    await client.resolveRun('a/b c');
    expect(seenUrls[1]).toBe('/api/runs/by-key/a%2Fb%20c');
  });

  // Must 0.2.0 (notifications.sdd) : la seule route ajoutée à celles permises — le détail
  // d'une entrée de flux (miryad-core 0.14.0, `feeds/rest.rs` `get_entry_handler` →
  // `EntryDetail` : `EntryItem` aplati plus `content`).
  it('getFeedEntry — GET /api/v1/feeds/entries/{id} (détail : EntryItem aplati + content)', async () => {
    const detail = {
      id: 12,
      feed_id: 42,
      title: 'v1.2.0',
      link: 'https://example.org/releases/v1.2.0',
      author: null,
      summary: 'Notes de version',
      published_at: '2027-01-01T00:00:00Z',
      updated_at: null,
      fetched_at: '2027-01-01T00:00:05Z',
      read_at: null,
      liked_at: null,
      content: '<h2>v1.2.0</h2>',
    };
    serve(detail);
    const client = createNotificationsClient(createApiClient());

    expect(await client.getFeedEntry(12)).toEqual(detail);
    expect(seenUrls).toEqual(['/api/v1/feeds/entries/12']);
    expect(lastInit().method).toBe('GET');
  });

  it('getFeedEntry — 404 (entrée disparue) se propage en ApiError', async () => {
    serve({ error: 'entrée introuvable' }, 404);
    const client = createNotificationsClient(createApiClient());

    await expect(client.getFeedEntry(12)).rejects.toMatchObject({ status: 404 });
  });
});