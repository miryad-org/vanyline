import { describe, expect, it } from 'vitest';
import type { UIMessageChunk } from 'ai';
import type { lymaille } from '@vanyline/protocol';
import {
  sessionEventsToUIStream,
  type SessionStreamItem,
} from './sessionEventsToUIStream';

// Un test par Scenario de lymailleTransport.sdd — taggé par son titre.

function ev(kind: lymaille.SessionEventKind): SessionStreamItem {
  const event: lymaille.SessionEvent = { session: 's1', at: '2026-12-11T00:00:00Z', kind };
  return { event };
}

function iterable(items: SessionStreamItem[]): AsyncIterable<SessionStreamItem> {
  return {
    [Symbol.asyncIterator]() {
      let index = 0;
      return {
        async next(): Promise<IteratorResult<SessionStreamItem>> {
          if (index < items.length) return { done: false, value: items[index++] };
          return { done: true, value: undefined };
        },
      };
    },
  };
}

async function drain(stream: ReadableStream<UIMessageChunk>): Promise<UIMessageChunk[]> {
  const reader = stream.getReader();
  const out: UIMessageChunk[] = [];
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    out.push(value);
  }
  return out;
}

function textDeltas(chunks: UIMessageChunk[]): string[] {
  return chunks
    .filter((c): c is Extract<UIMessageChunk, { type: 'text-delta' }> => c.type === 'text-delta')
    .map((c) => c.delta);
}

function dataParts(chunks: UIMessageChunk[], name: string): Array<Record<string, unknown>> {
  return chunks
    .filter((c) => c.type === `data-${name}`)
    .map((c) => (c as { data: Record<string, unknown> }).data);
}

describe('sessionEventsToUIStream', () => {
  // Scenario: événement d'hôte transmis
  it("événement d'hôte transmis", async () => {
    const hosts: Array<{ kind: string; payload: unknown }> = [];
    const chunks = await drain(
      sessionEventsToUIStream(
        iterable([
          ev({ type: 'turn_started', turn: 1 }),
          ev({ type: 'text_delta', turn: 1, text: 'salut' }),
          ev({ type: 'host', kind: 'dashboard.show', payload: { trace_id: 'abc' } }),
          ev({ type: 'turn_ended', turn: 1, outcome: 'valid', response: 'salut' }),
        ]),
        { onHostEvent: (host) => hosts.push(host) },
      ),
    );

    expect(hosts).toEqual([{ kind: 'dashboard.show', payload: { trace_id: 'abc' } }]);
    // Le texte du message n'est pas modifié par l'événement d'hôte.
    expect(textDeltas(chunks)).toEqual(['salut']);
  });

  // Scenario: événements perdus
  it('événements perdus', async () => {
    const chunks = await drain(
      sessionEventsToUIStream(
        iterable([
          ev({ type: 'turn_started', turn: 1 }),
          { lagged: 3 },
          ev({ type: 'turn_ended', turn: 1, outcome: 'valid', response: 'texte complet' }),
        ]),
      ),
    );

    const notices = dataParts(chunks, 'notice');
    expect(notices).toHaveLength(1);
    expect(String(notices[0].text)).toContain('perdus');
    // Le texte final vient de `response`.
    expect(textDeltas(chunks).join('')).toBe('texte complet');
  });

  // Scenario: tour de texte
  it('tour de texte', async () => {
    const chunks = await drain(
      sessionEventsToUIStream(
        iterable([
          ev({ type: 'turn_started', turn: 1 }),
          ev({ type: 'text_delta', turn: 1, text: 'a' }),
          ev({ type: 'text_delta', turn: 1, text: 'b' }),
          ev({ type: 'text_delta', turn: 1, text: 'c' }),
          ev({ type: 'turn_ended', turn: 1, outcome: 'valid', response: 'abc' }),
        ]),
      ),
    );

    expect(chunks.map((c) => c.type)).toEqual([
      'start',
      'text-start',
      'text-delta',
      'text-delta',
      'text-delta',
      'text-end',
      'finish',
    ]);
    expect(textDeltas(chunks)).toEqual(['a', 'b', 'c']);
  });

  // Scenario: script replié — les mcp_call arrivent AVANT le script qui les
  // a provoqués : retenus, ils sont joints à la partie « script » du prochain.
  it('script replié', async () => {
    const chunks = await drain(
      sessionEventsToUIStream(
        iterable([
          ev({ type: 'turn_started', turn: 1 }),
          ev({
            type: 'mcp_call',
            role: 'sandbox',
            function: 'G_vanyline_sandbox::read',
            status: 'ok',
            duration_ms: 120,
          }),
          ev({
            type: 'mcp_call',
            role: 'sandbox',
            function: 'G_vanyline_sandbox::write',
            status: 'ok',
            duration_ms: 300,
          }),
          ev({
            type: 'script',
            agent: 'G_vanyline_sandbox',
            script: 'ecrire()',
            script_truncated: false,
            duration_ms: 1200,
            result: 'sortie du script',
            truncated: false,
            error: null,
          }),
          ev({ type: 'turn_ended', turn: 1, outcome: 'valid', response: 'fini' }),
        ]),
      ),
    );

    // Une seule partie « script » : les deux fonctions, la durée, le résultat.
    const scripts = chunks.filter((c) => c.type === 'data-script');
    expect(scripts).toHaveLength(1);
    const script = scripts[0] as { data: Record<string, unknown> };
    expect(script.data.agent).toBe('G_vanyline_sandbox');
    expect(script.data.duration_ms).toBe(1200);
    expect(script.data.result).toBe('sortie du script');
    expect(script.data.calls).toEqual([
      { role: 'sandbox', function: 'G_vanyline_sandbox::read', status: 'ok', duration_ms: 120 },
      { role: 'sandbox', function: 'G_vanyline_sandbox::write', status: 'ok', duration_ms: 300 },
    ]);
  });

  // Scenario: tour en échec
  it('tour en échec', async () => {
    // `response` vide : aucun texte d'assistant, un error lisible, pas de finish.
    const empty = await drain(
      sessionEventsToUIStream(
        iterable([
          ev({ type: 'turn_started', turn: 1 }),
          ev({ type: 'turn_ended', turn: 1, outcome: 'failed', response: '' }),
        ]),
      ),
    );
    expect(textDeltas(empty)).toEqual([]);
    expect(empty.some((c) => c.type === 'finish')).toBe(false);
    const emptyErrors = empty.filter((c): c is Extract<UIMessageChunk, { type: 'error' }> => c.type === 'error');
    expect(emptyErrors).toHaveLength(1);
    expect(emptyErrors[0].errorText.length).toBeGreaterThan(0);

    // `session assembly failed` (texte fixe de miryad-core, sebt3/miryad-core#124) :
    // la session n'a pas pu être préparée, invitation à vérifier le profil par défaut.
    const assembly = await drain(
      sessionEventsToUIStream(
        iterable([
          ev({ type: 'turn_ended', turn: 1, outcome: 'failed', response: 'session assembly failed' }),
        ]),
      ),
    );
    expect(textDeltas(assembly)).toEqual([]);
    expect(assembly.some((c) => c.type === 'finish')).toBe(false);
    const assemblyErrors = assembly.filter(
      (c): c is Extract<UIMessageChunk, { type: 'error' }> => c.type === 'error',
    );
    expect(assemblyErrors).toHaveLength(1);
    expect(assemblyErrors[0].errorText).toMatch(/session/i);
    expect(assemblyErrors[0].errorText).toMatch(/préparée/);
    expect(assemblyErrors[0].errorText).toMatch(/profil de modèle par défaut/);

    // Le texte déjà reçu est closé, puis l'error ; le `response` n'est jamais
    // affiché comme réponse.
    const partial = await drain(
      sessionEventsToUIStream(
        iterable([
          ev({ type: 'turn_started', turn: 1 }),
          ev({ type: 'text_delta', turn: 1, text: 'partiel' }),
          ev({ type: 'turn_ended', turn: 1, outcome: 'failed', response: 'ne jamais afficher' }),
        ]),
      ),
    );
    expect(textDeltas(partial)).toEqual(['partiel']);
    expect(partial.map((c) => c.type)).toEqual(['start', 'text-start', 'text-delta', 'text-end', 'error']);
  });

  // Scenario: SSE coupé
  it('SSE coupé', async () => {
    async function* broken(): AsyncGenerator<SessionStreamItem> {
      yield ev({ type: 'turn_started', turn: 1 });
      yield ev({ type: 'text_delta', turn: 1, text: 'salut' });
      throw new Error('connexion perdue');
    }

    const chunks = await drain(sessionEventsToUIStream(broken()));

    const errors = chunks.filter((c): c is Extract<UIMessageChunk, { type: 'error' }> => c.type === 'error');
    expect(errors).toHaveLength(1);
    expect(errors[0].errorText.length).toBeGreaterThan(0);
    // Le flux se ferme proprement : `drain` est rendu, aucune chunk après l'erreur.
    expect(chunks[chunks.length - 1].type).toBe('error');
  });

  // Scenario: séquence inattendue
  it('séquence inattendue', async () => {
    const chunks = await drain(
      sessionEventsToUIStream(
        iterable([
          // mcp_call sans script : retenu, il forme une partie « script » sans résultat.
          ev({ type: 'mcp_call', role: 'sandbox', function: 'f', status: 'ok', duration_ms: 1 }),
          // turn_ended valide sans fragment : le texte vient de `response`.
          ev({ type: 'turn_ended', turn: 1, outcome: 'valid', response: 'réponse' }),
        ]),
      ),
    );

    expect(textDeltas(chunks).join('')).toBe('réponse');
    expect(chunks.some((c) => c.type === 'finish')).toBe(true);
    expect(chunks.some((c) => c.type === 'error')).toBe(false);
    // L'appel apparaît dans une partie « script » sans résultat.
    const scripts = chunks.filter((c) => c.type === 'data-script');
    expect(scripts).toHaveLength(1);
    const data = (scripts[0] as { data: Record<string, unknown> }).data;
    expect(data.calls).toEqual([{ role: 'sandbox', function: 'f', status: 'ok', duration_ms: 1 }]);
    expect(data.result).toBe('');
  });
});