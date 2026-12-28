import { describe, expect, it, vi, beforeEach } from 'vitest';
import { createApiClient } from './client';
import { createLymailleClient, LymailleError } from './lymailleClient';

// Un test par Scenario de lymailleClient.sdd — taggé par son titre ;
// les méthodes Exposes sans Scenario (list, history, resume, ouverture eager
// du flux) sont figées par des tests de couverture distincts.

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function textResponse(text: string, status: number): Response {
  return new Response(text, { status });
}

function sseResponse(text: string): Response {
  return new Response(text, { status: 200, headers: { 'Content-Type': 'text/event-stream' } });
}

describe('createLymailleClient', () => {
  let fetchSpy: ReturnType<typeof vi.spyOn>;

  beforeEach(() => {
    fetchSpy = vi.spyOn(globalThis, 'fetch');
    fetchSpy.mockReset();
  });

  // Scenario: ouverture d'une session
  it("ouverture d'une session", async () => {
    const body = { id: 'sess-1', kind: 'work', agent_id: '', context: 'G_home' };
    fetchSpy.mockResolvedValue(jsonResponse(body));

    const client = createLymailleClient(createApiClient());
    const session = await client.createConversation('G_home');

    expect(fetchSpy).toHaveBeenCalledWith(
      '/api/v1/lymaille/conversations',
      expect.objectContaining({ method: 'POST', credentials: 'include' }),
    );
    const init = fetchSpy.mock.calls[0]?.[1] as RequestInit;
    // Le champ `agent` est omis quand il n'est pas donné.
    expect(JSON.parse(init.body as string)).toEqual({ context: 'G_home' });
    expect(session).toEqual(body);
  });

  // Scenario: ouverture avec un agent
  it('ouverture avec un agent', async () => {
    const body = { id: 'sess-2', kind: 'work', agent_id: 'G_project', context: 'H_project_web' };
    fetchSpy.mockResolvedValue(jsonResponse(body));

    const client = createLymailleClient(createApiClient());
    await client.createConversation('H_project_web', 'G_project');

    const init = fetchSpy.mock.calls[0]?.[1] as RequestInit;
    expect(JSON.parse(init.body as string)).toEqual({
      context: 'H_project_web',
      agent: 'G_project',
    });
  });

  // Scenario: flux d'événements
  it("flux d'événements", async () => {
    const sse = [
      ': keepalive',
      '',
      'event: text_delta',
      'data: {"session":"s1","at":"2026-12-11T00:00:00Z","kind":{"type":"text_delta","turn":1,"text":"salut"}}',
      '',
      'event: lagged',
      'data: {"missed":3}',
      '',
      '',
    ].join('\n');
    fetchSpy.mockResolvedValue(sseResponse(sse));

    const client = createLymailleClient(createApiClient());
    // L'ouverture est une promesse résolue à la réception de la réponse HTTP.
    const stream = await client.openEvents('s1');
    const items = [];
    for await (const item of stream) {
      items.push(item);
    }

    expect(items).toEqual([
      {
        event: {
          session: 's1',
          at: '2026-12-11T00:00:00Z',
          kind: { type: 'text_delta', turn: 1, text: 'salut' },
        },
      },
      { lagged: 3 },
    ]);
  });

  // Scenario: erreur de l'API
  it("erreur de l'API", async () => {
    fetchSpy.mockResolvedValueOnce(textResponse('MRD-REST-001: resource not found', 404));
    fetchSpy.mockResolvedValueOnce(textResponse('MRD-REST-005: invalid input: text too long', 422));

    const client = createLymailleClient(createApiClient());

    const notFound = await client.history('nope').catch((err: unknown) => err);
    expect(notFound).toBeInstanceOf(LymailleError);
    expect(notFound).toMatchObject({
      status: 404,
      code: 'MRD-REST-001',
      message: 'MRD-REST-001: resource not found',
    });

    const refused = await client.sendMessage('s1', 'x'.repeat(1)).catch((err: unknown) => err);
    expect(refused).toBeInstanceOf(LymailleError);
    expect(refused).toMatchObject({
      status: 422,
      code: 'MRD-REST-005',
      message: 'MRD-REST-005: invalid input: text too long',
    });
  });

  // Scenario: envoi, annulation, fermeture
  it('envoi, annulation, fermeture', async () => {
    fetchSpy
      .mockResolvedValueOnce(new Response(null, { status: 202 }))
      .mockResolvedValueOnce(jsonResponse({ cancelled: true }))
      .mockResolvedValueOnce(new Response(null, { status: 204 }));

    const client = createLymailleClient(createApiClient());

    await client.sendMessage('sess-9', 'bonjour');
    const first = fetchSpy.mock.calls[0] as [string, RequestInit];
    expect(first[0]).toBe('/api/v1/lymaille/conversations/sess-9/messages');
    expect(first[1].method).toBe('POST');
    expect(JSON.parse(first[1].body as string)).toEqual({ text: 'bonjour' });

    const cancelled = await client.cancel('sess-9');
    const second = fetchSpy.mock.calls[1] as [string, RequestInit];
    expect(second[0]).toBe('/api/v1/lymaille/conversations/sess-9/cancel');
    expect(second[1].method).toBe('POST');
    expect(cancelled).toEqual({ cancelled: true });

    await client.close('sess-9');
    const third = fetchSpy.mock.calls[2] as [string, RequestInit];
    expect(third[0]).toBe('/api/v1/lymaille/conversations/sess-9');
    expect(third[1].method).toBe('DELETE');
  });

  // images.sdd (Must) : le client REST ajoute `images: [{ mediaType, data }]`
  // au corps ; SANS image, le champ `images` est absent du corps.
  it('sendMessage porte les images ; champ `images` absent sans image', async () => {
    fetchSpy
      .mockResolvedValueOnce(new Response(null, { status: 202 }))
      .mockResolvedValueOnce(new Response(null, { status: 202 }));

    const client = createLymailleClient(createApiClient());

    await client.sendMessage('s1', 'regarde', [{ mediaType: 'image/png', data: 'iVBORw0KGgo=' }]);
    const withImages = JSON.parse(
      (fetchSpy.mock.calls[0] as [string, RequestInit])[1].body as string,
    ) as Record<string, unknown>;
    expect(withImages).toEqual({
      text: 'regarde',
      images: [{ mediaType: 'image/png', data: 'iVBORw0KGgo=' }],
    });

    await client.sendMessage('s1', 'bonjour');
    const body = JSON.parse(
      (fetchSpy.mock.calls[1] as [string, RequestInit])[1].body as string,
    ) as Record<string, unknown>;
    expect(body).toEqual({ text: 'bonjour' });
    expect('images' in body).toBe(false);
  });

  // Couverture Exposes : list, history, resume.
  it('Exposes : listConversations lit `items`, history et resume rendent leur corps', async () => {
    const items = [{ id: 'a', title: 't', agent: '', kind: 'work', turns: 1, review: null, armed: false }];
    fetchSpy
      .mockResolvedValueOnce(jsonResponse({ items }))
      .mockResolvedValueOnce(jsonResponse({ items }))
      .mockResolvedValueOnce(jsonResponse({ events: [] }))
      .mockResolvedValueOnce(jsonResponse({ id: 'a', kind: 'work', agent_id: '', context: 'G_home', notices: [] }));

    const client = createLymailleClient(createApiClient());

    await expect(client.listConversations({ agent: 'G_x', kind: 'work', limit: 5 })).resolves.toEqual(items);
    const listCall = fetchSpy.mock.calls[0] as [string];
    expect(listCall[0]).toContain('/api/v1/lymaille/conversations?');
    expect(listCall[0]).toContain('agent=G_x');
    expect(listCall[0]).toContain('kind=work');
    expect(listCall[0]).toContain('limit=5');

    await expect(client.listConversations()).resolves.toEqual(items);
    expect((fetchSpy.mock.calls[1] as [string])[0]).toBe('/api/v1/lymaille/conversations');

    await expect(client.history('a')).resolves.toEqual({ events: [] });
    expect((fetchSpy.mock.calls[2] as [string])[0]).toBe('/api/v1/lymaille/conversations/a/history');

    await expect(client.resume('a')).resolves.toEqual({
      id: 'a',
      kind: 'work',
      agent_id: '',
      context: 'G_home',
      notices: [],
    });
    expect((fetchSpy.mock.calls[3] as [string, RequestInit])[0]).toBe('/api/v1/lymaille/conversations/a/resume');
  });

  // Scenario: historique avec scripts
  it('historique avec scripts', async () => {
    fetchSpy
      .mockResolvedValueOnce(jsonResponse({ events: [] }))
      .mockResolvedValueOnce(jsonResponse({ events: [] }))
      .mockResolvedValueOnce(jsonResponse({ events: [] }));

    const client = createLymailleClient(createApiClient());
    await client.history('c1', { scripts: true });
    await client.history('c1');
    await client.history('c1', { scripts: false });

    // `scripts` vrai : le serveur ajoute les événements `script` (source et
    // résultat expurgés, miryad-core 0.7.0 #144).
    expect((fetchSpy.mock.calls[0] as [string])[0]).toBe(
      '/api/v1/lymaille/conversations/c1/history?scripts=true',
    );
    // Sans option : aucune query.
    expect((fetchSpy.mock.calls[1] as [string])[0]).toBe('/api/v1/lymaille/conversations/c1/history');
    // `scripts` faux : aucun paramètre non plus (le serveur n'ajoute les
    // scripts que sur demande explicite).
    expect((fetchSpy.mock.calls[2] as [string])[0]).toBe('/api/v1/lymaille/conversations/c1/history');
  });

  // Couverture Exposes : `event: error` → `{ failed: true }`.
  it("Exposes : un événement `error` du flux devient { failed: true }", async () => {
    const sse = ['event: error', 'data: {"code":"MRD-LYMAILLE-012"}', '', ''].join('\n');
    fetchSpy.mockResolvedValue(sseResponse(sse));

    const client = createLymailleClient(createApiClient());
    const stream = await client.openEvents('s1');
    const items = [];
    for await (const item of stream) {
      items.push(item);
    }
    expect(items).toEqual([{ failed: true }]);
  });

  // Couverture Exposes : la requête du flux part dès l'appel (abonnement actif avant envoi).
  it('Exposes : openEvents lance la requête dès l\'appel', () => {
    fetchSpy.mockReturnValue(new Promise<Response>(() => {}));

    const client = createLymailleClient(createApiClient());
    client.openEvents('s1');

    expect(fetchSpy).toHaveBeenCalledTimes(1);
    expect((fetchSpy.mock.calls[0] as [string])[0]).toBe('/api/v1/lymaille/conversations/s1/events');
  });

  // Scenario: fermer l'itérateur ferme la connexion
  it("fermer l'itérateur ferme la connexion", async () => {
    let readerCancelled = false;
    const encoder = new TextEncoder();
    const body = new ReadableStream<Uint8Array>({
      start(controller) {
        controller.enqueue(
          encoder.encode(
            'event: text_delta\n' +
              'data: {"session":"s1","at":"2026-12-11T00:00:00Z","kind":{"type":"text_delta","turn":1,"text":"salut"}}\n\n',
          ),
        );
        // Le flux reste ouvert : le serveur ne clôture jamais.
      },
      cancel() {
        readerCancelled = true;
      },
    });
    fetchSpy.mockResolvedValue(new Response(body, { status: 200, headers: { 'Content-Type': 'text/event-stream' } }));

    const client = createLymailleClient(createApiClient());
    const items = await client.openEvents('s1');
    const iterator = items[Symbol.asyncIterator]();
    const first = await iterator.next();
    expect(first.value).toEqual({
      event: { session: 's1', at: '2026-12-11T00:00:00Z', kind: { type: 'text_delta', turn: 1, text: 'salut' } },
    });

    // Lecture suivante : le flux reste ouvert, la lecture pend. Fermer
    // l'itérateur doit annuler le lecteur — un générateur async bloqué dans une
    // lecture ne peut pas se fermer (`return()` pendrait sans fin).
    const pending = iterator.next();
    pending.catch(() => {});
    const result = await Promise.race([
      iterator.return?.().then(() => 'closed'),
      new Promise((resolve) => setTimeout(() => resolve('stuck'), 100)),
    ]);
    expect(result).toBe('closed');
    expect(readerCancelled).toBe(true);
  });

  // Couverture Exposes : la promesse d'ouverture se résout à la réception de la
  // réponse HTTP (abonnement actif), pas avant.
  it("Exposes : openEvents résout la promesse à la réception de la réponse HTTP", async () => {
    let respond: (response: Response) => void = () => {};
    fetchSpy.mockReturnValue(
      new Promise<Response>((resolve) => {
        respond = resolve;
      }),
    );

    const client = createLymailleClient(createApiClient());
    const opened = client.openEvents('s1');
    // Contrat : une promesse (pas un itérateur brut résolus d'emblée).
    expect(opened).toBeInstanceOf(Promise);

    let settled = false;
    void opened.then(
      () => {
        settled = true;
      },
      () => {
        settled = true;
      },
    );
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(settled).toBe(false); // la réponse HTTP n'est pas encore arrivée

    respond(
      sseResponse(
        [
          'event: text_delta',
          'data: {"session":"s1","at":"2026-12-11T00:00:00Z","kind":{"type":"text_delta","turn":1,"text":"salut"}}',
          '',
          '',
        ].join('\n'),
      ),
    );
    const stream = await opened;
    const iterator = stream[Symbol.asyncIterator]();
    const first = await iterator.next();
    expect(first.value).toEqual({
      event: { session: 's1', at: '2026-12-11T00:00:00Z', kind: { type: 'text_delta', turn: 1, text: 'salut' } },
    });
  });

  // Couverture Exposes : une ouverture refusée rejette la promesse (LymailleError).
  it("Exposes : openEvents rejette (LymailleError) si le serveur refuse l'ouverture", async () => {
    fetchSpy.mockResolvedValue(textResponse('MRD-REST-001: resource not found', 404));

    const client = createLymailleClient(createApiClient());
    await expect(client.openEvents('s1')).rejects.toMatchObject({
      name: 'LymailleError',
      status: 404,
      code: 'MRD-REST-001',
      message: 'MRD-REST-001: resource not found',
    });
  });
});