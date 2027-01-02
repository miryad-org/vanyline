import { describe, expect, it } from 'vitest';
import type { UIMessage, UIMessageChunk } from 'ai';
import type { lymaille } from '@vanyline/protocol';
import {
  closeSubagentCards,
  historyToAssistantParts,
  sessionEventsToUIStream,
  type SessionStreamItem,
} from './sessionEventsToUIStream';

// Un test par Scenario de lymailleTransport.sdd — taggé par son titre.

function ev(kind: lymaille.SessionEventKind): SessionStreamItem {
  const event: lymaille.SessionEvent = { session: 's1', at: '2026-12-11T00:00:00Z', kind };
  return { event };
}

function ses(kind: lymaille.SessionEventKind): lymaille.SessionEvent {
  return { session: 's1', at: '2026-12-11T00:00:00Z', kind };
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

/** Comme `ev`, avec un instant contrôlé (RFC 3339 UTC) : la durée d'une carte
 *  de sous-agent se calcule depuis les instants des événements. */
function evAt(kind: lymaille.SessionEventKind, at: string): SessionStreamItem {
  return { event: { session: 's1', at, kind } };
}

/** Comme `ses`, avec un instant contrôlé. */
function sesAt(kind: lymaille.SessionEventKind, at: string): lymaille.SessionEvent {
  return { session: 's1', at, kind };
}

/** Vue lâche d'un morceau `data-*` : `{ type, id, data }`. */
interface LooseChunk {
  type: string;
  id?: string;
  data?: Record<string, unknown>;
}

function looseChunk(chunk: UIMessageChunk): LooseChunk {
  return chunk as unknown as LooseChunk;
}

/** Lit un lecteur jusqu'à sa fermeture. */
async function drainReader(reader: ReadableStreamDefaultReader<UIMessageChunk>): Promise<UIMessageChunk[]> {
  const out: UIMessageChunk[] = [];
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    out.push(value);
  }
  return out;
}

/** Itérable contrôlé par le test, élément par élément : `next` attend l'élément
 *  poussé (`push`). Le flux s'observe en cours de tour — avant qu'un événement
 *  n'arrive (Scenario « un sous-agent a sa carte » : la carte `running` avant
 *  `run_ended`). */
function gated() {
  const items: SessionStreamItem[] = [];
  let wake: (() => void) | null = null;
  let closed = false;
  return {
    push(item: SessionStreamItem) {
      items.push(item);
      wake?.();
      wake = null;
    },
    close() {
      closed = true;
      wake?.();
      wake = null;
    },
    iterable(): AsyncIterable<SessionStreamItem> {
      let index = 0;
      return {
        [Symbol.asyncIterator]() {
          return {
            async next(): Promise<IteratorResult<SessionStreamItem>> {
              while (index >= items.length && !closed) {
                await new Promise<void>((resolve) => {
                  wake = resolve;
                });
              }
              if (index < items.length) return { done: false, value: items[index++] };
              return { done: true, value: undefined };
            },
          };
        },
      };
    },
  };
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

  // Scenario: la liste arrive à l'hôte
  it("la liste arrive à l'hôte", async () => {
    const hosts: Array<{ kind: string; payload: unknown }> = [];
    const items: lymaille.TodoEntry[] = [
      { id: 1, text: 'lire le dépôt', status: 'done' },
      { id: 2, text: 'écrire le rapport', status: 'in_progress' },
    ];
    await drain(
      sessionEventsToUIStream(
        iterable([
          ev({ type: 'turn_started', turn: 1 }),
          ev({ type: 'todo_changed', items }),
          ev({ type: 'turn_ended', turn: 1, outcome: 'valid', response: '' }),
        ]),
        { onHostEvent: (host) => hosts.push(host) },
      ),
    );

    expect(hosts).toEqual([{ kind: 'todo_changed', payload: items }]);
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

  // Scenario: texte, outil, texte (lymailleTransport.sdd, 2026-12-23) : une
  // plage de texte est close avant tout autre morceau visible ; le `text_delta`
  // suivant ouvre une NOUVELLE partie. Le repli sur `turn_ended.response` ne
  // joue que si AUCUN `text_delta` n'est arrivé : rien n'est doublé.
  it('texte, outil, texte', async () => {
    const chunks = await drain(
      sessionEventsToUIStream(
        iterable([
          ev({ type: 'text_delta', turn: 1, text: 'avant' }),
          ev({ type: 'tool_call_summary', turn: 1, tool: 'read', call_id: 'c1', has_result: true }),
          ev({ type: 'text_delta', turn: 1, text: 'après' }),
          ev({ type: 'turn_ended', turn: 1, outcome: 'valid', response: 'après' }),
        ]),
      ),
    );

    // Trois parties dans cet ordre : texte « avant », résumé d'outil, texte
    // « après » — `text-end` avant le résumé, nouvelle plage après lui.
    expect(chunks.map((c) => c.type)).toEqual([
      'text-start',
      'text-delta',
      'text-end',
      'data-tool_call_summary',
      'text-start',
      'text-delta',
      'text-end',
      'finish',
    ]);
    // Rien n'est doublé : le `response` « après » n'est pas re-émis, les
    // fragments « avant » et « après » apparaissent une fois.
    expect(textDeltas(chunks)).toEqual(['avant', 'après']);
  });

  // Scenario: texte, script, texte (lymailleTransport.sdd, 2026-12-23) : une
  // plage de texte est close (`text-end`) avant la partie « script » ; le
  // `text_delta` suivant ouvre une NOUVELLE plage — le texte écrit après un
  // script s'affiche après lui, en deux plages distinctes.
  it('texte, script, texte', async () => {
    const chunks = await drain(
      sessionEventsToUIStream(
        iterable([
          ev({ type: 'text_delta', turn: 1, text: 'avant' }),
          ev({
            type: 'script',
            agent: 'G_vanyline_sandbox',
            script: 'ecrire("bonjour")',
            script_truncated: false,
            duration_ms: 10,
            result: 'ok',
            truncated: false,
            error: null,
          }),
          ev({ type: 'text_delta', turn: 1, text: 'après' }),
          ev({ type: 'turn_ended', turn: 1, outcome: 'valid', response: 'après' }),
        ]),
      ),
    );

    // Deux plages de texte distinctes : la première close AVANT la partie
    // « script », la seconde ouverte APRÈS elle.
    expect(chunks.map((c) => c.type)).toEqual([
      'text-start',
      'text-delta',
      'text-end',
      'data-script',
      'text-start',
      'text-delta',
      'text-end',
      'finish',
    ]);
    const starts = chunks.filter(
      (c): c is Extract<UIMessageChunk, { type: 'text-start' }> => c.type === 'text-start',
    );
    expect(starts).toHaveLength(2);
    expect(starts[0].id).not.toBe(starts[1].id);
    expect(textDeltas(chunks)).toEqual(['avant', 'après']);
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

  // Scenario: script replié (lymailleTransport.sdd, `script` → `data-script`) :
  // le SOURCE du script exécuté (champs `script` / `script_truncated` de
  // l'événement, masqués par l'amont) est repris tels quels dans la partie.
  it('le source du script circule en direct', async () => {
    const chunks = await drain(
      sessionEventsToUIStream(
        iterable([
          ev({
            type: 'script',
            agent: 'G_vanyline_sandbox',
            script: 'ecrire("bonjour")',
            script_truncated: false,
            duration_ms: 10,
            result: 'ok',
            truncated: false,
            error: null,
          }),
          ev({ type: 'turn_ended', turn: 1, outcome: 'valid', response: 'fini' }),
        ]),
      ),
    );

    const scripts = chunks.filter((c) => c.type === 'data-script');
    expect(scripts).toHaveLength(1);
    const data = (scripts[0] as { data: Record<string, unknown> }).data;
    expect(data.script).toBe('ecrire("bonjour")');
    expect(data.script_truncated).toBe(false);
  });

  it('script tronqué : script_truncated repris tel quel', async () => {
    const chunks = await drain(
      sessionEventsToUIStream(
        iterable([
          ev({
            type: 'script',
            agent: 'G_vanyline_sandbox',
            script: 'x'.repeat(16_384),
            script_truncated: true,
            duration_ms: 10,
            result: 'ok',
            truncated: false,
            error: null,
          }),
          ev({ type: 'turn_ended', turn: 1, outcome: 'valid', response: 'fini' }),
        ]),
      ),
    );

    const scripts = chunks.filter((c) => c.type === 'data-script');
    expect(scripts).toHaveLength(1);
    const data = (scripts[0] as { data: Record<string, unknown> }).data;
    expect(data.script).toBe('x'.repeat(16_384));
    expect(data.script_truncated).toBe(true);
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

  // Scenario: l'échec d'un agent externe est lisible (validation alpha.9,
  // 2027-01-02) : un tour en échec dont le `code` commence par `VNL-APP-ACP-`
  // porte le texte écrit par `app` pour l'utilisateur — c'est CE texte qui est
  // affiché, et non « Le tour a échoué. » (`lymailleTransport.sdd`, Must).
  it('l\'échec d\'un agent externe est lisible', async () => {
    const chunks = await drain(
      sessionEventsToUIStream(
        iterable([
          ev({
            type: 'turn_ended',
            turn: 1,
            outcome: 'failed',
            response: '',
            code: 'VNL-APP-ACP-002: commande introuvable',
          }),
        ]),
      ),
    );
    expect(textDeltas(chunks)).toEqual([]);
    expect(chunks.some((c) => c.type === 'finish')).toBe(false);
    const errors = chunks.filter((c): c is Extract<UIMessageChunk, { type: 'error' }> => c.type === 'error');
    expect(errors).toHaveLength(1);
    expect(errors[0].errorText).toBe('VNL-APP-ACP-002: commande introuvable');
  });

  // Même Must à la relecture d'historique : un tour en échec dont le `code`
  // commence par `VNL-APP-ACP-` rend la notice portant ce code (mêmes libellés
  // que le direct — `historyToAssistantParts`).
  it('l\'échec d\'un agent externe est lisible à la relecture', () => {
    const parts = historyToAssistantParts([
      ses({
        type: 'turn_ended',
        turn: 1,
        outcome: 'failed',
        response: '',
        code: 'VNL-APP-ACP-002: commande introuvable',
      }),
    ]);
    const notices = parts.filter((p) => (p as { type?: string }).type === 'data-notice');
    expect(notices).toHaveLength(1);
    expect((notices[0] as { data: Record<string, unknown> }).data.text).toBe(
      'VNL-APP-ACP-002: commande introuvable',
    );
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

  // Scenario: raisonnement avant la réponse (lymailleTransport.sdd, 0.7.0) :
  // `reasoning_delta` ouvre une plage (une fois par tour et par plage
  // consécutive), close avant le premier `text_delta`.
  it('raisonnement avant la réponse', async () => {
    const chunks = await drain(
      sessionEventsToUIStream(
        iterable([
          ev({ type: 'turn_started', turn: 1 }),
          ev({ type: 'reasoning_delta', turn: 1, text: 'je ' }),
          ev({ type: 'reasoning_delta', turn: 1, text: 'réfléchis' }),
          ev({ type: 'text_delta', turn: 1, text: 'a' }),
          ev({ type: 'text_delta', turn: 1, text: 'b' }),
          ev({ type: 'turn_ended', turn: 1, outcome: 'valid', response: 'ab' }),
        ]),
      ),
    );

    expect(chunks.map((c) => c.type)).toEqual([
      'start',
      'reasoning-start',
      'reasoning-delta',
      'reasoning-delta',
      'reasoning-end',
      'text-start',
      'text-delta',
      'text-delta',
      'text-end',
      'finish',
    ]);
    const reasoning = chunks.filter(
      (c): c is Extract<UIMessageChunk, { type: 'reasoning-delta' }> => c.type === 'reasoning-delta',
    );
    expect(reasoning.map((c) => c.delta)).toEqual(['je ', 'réfléchis']);
  });

  // Scenario: raisonnement sans réponse (lymailleTransport.sdd) : la plage de
  // raisonnement est close avant `finish`, aucun plantage.
  it('raisonnement sans réponse', async () => {
    const chunks = await drain(
      sessionEventsToUIStream(
        iterable([
          ev({ type: 'reasoning_delta', turn: 1, text: 'hmm' }),
          ev({ type: 'turn_ended', turn: 1, outcome: 'valid', response: '' }),
        ]),
      ),
    );

    const types = chunks.map((c) => c.type);
    expect(types).toEqual(['reasoning-start', 'reasoning-delta', 'reasoning-end', 'finish']);
    // La plage est close avant `finish`.
    expect(types.indexOf('reasoning-end')).toBeLessThan(types.indexOf('finish'));
    expect(chunks.some((c) => c.type === 'error')).toBe(false);
    expect(textDeltas(chunks)).toEqual([]);
  });

  // Scenario: la durée du raisonnement s'affiche (lymailleTransport.sdd,
  // 0.2.0) — direct : la durée se mesure entre le premier `reasoning_delta`
  // et le premier autre morceau du tour (ici le premier `text_delta`, 2 s
  // après) et est portée par le morceau `reasoning-end`
  // (`providerMetadata`) — l'AI SDK la fusionne dans la partie `reasoning`
  // assemblée par `useChat` ; sans durée mesurable, le morceau n'en porte pas.
  it("la durée du raisonnement s'affiche — direct", async () => {
    const T0 = '2026-12-11T00:00:00Z';
    const T2 = '2026-12-11T00:00:02Z';
    const chunks = await drain(
      sessionEventsToUIStream(
        iterable([
          evAt({ type: 'turn_started', turn: 1 }, T0),
          evAt({ type: 'reasoning_delta', turn: 1, text: 'je ' }, T0),
          evAt({ type: 'reasoning_delta', turn: 1, text: 'réfléchis' }, T0),
          evAt({ type: 'text_delta', turn: 1, text: 'a' }, T2),
          evAt({ type: 'turn_ended', turn: 1, outcome: 'valid', response: 'a' }, T2),
        ]),
      ),
    );

    const end = chunks.find(
      (c): c is Extract<UIMessageChunk, { type: 'reasoning-end' }> => c.type === 'reasoning-end',
    );
    expect(end).toBeDefined();
    expect(end?.providerMetadata).toEqual({ vanyline: { duration_ms: 2000 } });
  });

  // Scenario: statistiques transmises (lymailleTransport.sdd) : `turn_stats`
  // et `context_usage` donnent chacun leur morceau `data-…` transitoire,
  // aucun morceau visible, et le tour se termine normalement.
  it('statistiques transmises', async () => {
    const chunks = await drain(
      sessionEventsToUIStream(
        iterable([
          ev({ type: 'turn_started', turn: 1 }),
          ev({
            type: 'turn_stats',
            turn: 1,
            elapsed_ms: 1200,
            inference_ms: 900,
            tools_ms: 300,
            steps: 2,
            prompt_tokens: 100,
            completion_tokens: 50,
            reasoning_tokens: 20,
            ttft_ms: [120],
            mean_ttft_ms: 120,
            tokens_per_second_milli: 41500,
          }),
          ev({ type: 'context_usage', used: 150, max: 8000, estimated: false }),
          ev({ type: 'text_delta', turn: 1, text: 'a' }),
          ev({ type: 'turn_ended', turn: 1, outcome: 'valid', response: 'a' }),
        ]),
      ),
    );

    // Chacun son morceau `data-…`, dans l'ordre des événements ; le tour se
    // termine normalement (`finish`), sans erreur.
    expect(chunks.map((c) => c.type)).toEqual([
      'start',
      'data-turn_stats',
      'data-context_usage',
      'text-start',
      'text-delta',
      'text-end',
      'finish',
    ]);
    const stats = chunks.find((c) => c.type === 'data-turn_stats') as {
      data: Record<string, unknown>;
      transient?: boolean;
    };
    expect(stats.transient).toBe(true);
    expect(stats.data).toEqual({
      turn: 1,
      elapsed_ms: 1200,
      inference_ms: 900,
      tools_ms: 300,
      steps: 2,
      prompt_tokens: 100,
      completion_tokens: 50,
      reasoning_tokens: 20,
      ttft_ms: [120],
      mean_ttft_ms: 120,
      tokens_per_second_milli: 41500,
    });
    const usage = chunks.find((c) => c.type === 'data-context_usage') as {
      data: Record<string, unknown>;
      transient?: boolean;
    };
    expect(usage.transient).toBe(true);
    expect(usage.data).toEqual({ used: 150, max: 8000, estimated: false });
    // Aucun morceau visible au-delà de ceux du texte et de la clôture du
    // tour : le texte ne vient que du `text_delta` / du `response`.
    expect(textDeltas(chunks)).toEqual(['a']);
    expect(chunks.some((c) => c.type === 'error')).toBe(false);
  });

  // Scenario: contexte compacté (lymailleTransport.sdd, 0.7.0) : la même
  // notice « Contexte compacté (<before> → <after> jetons). » au direct et à
  // la relecture d'historique.
  it('contexte compacté', async () => {
    const events = [
      ses({ type: 'turn_started', turn: 1 }),
      ses({ type: 'context_compacted', before: 9000, after: 3000 }),
      ses({ type: 'turn_ended', turn: 1, outcome: 'valid', response: 'ok' }),
    ];

    // Au direct : une notice, libellé exact.
    const direct = await drain(sessionEventsToUIStream(iterable(events.map((event) => ({ event })))));
    const directNotices = dataParts(direct, 'notice');
    expect(directNotices).toHaveLength(1);
    expect(directNotices[0].text).toBe('Contexte compacté (9000 → 3000 jetons).');

    // À la relecture : la MÊME notice.
    const parts = historyToAssistantParts(events);
    const replayed = parts.filter((p) => p.type === 'data-notice').map((p) => loose(p).data?.text);
    expect(replayed).toEqual(['Contexte compacté (9000 → 3000 jetons).']);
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

  // Scenario: recherche de skill (chat.sdd, 0.1.1 — miryad-core 0.9.0) : un
  // événement `skill` de forme `search` ou `list`, EN DIRECT, devient une
  // partie `data-skill` portant la forme, la requête et le résultat ; un échec
  // porte son erreur. Rien n'est masqué : la partie existe (aucun morceaux
  // d'erreur) et le tour se termine normalement.
  it('recherche de skill : search et list portent forme, requête et résultat en direct', async () => {
    const chunks = await drain(
      sessionEventsToUIStream(
        iterable([
          ev({ type: 'turn_started', turn: 1 }),
          ev({ type: 'skill', agent: '', form: 'search', query: 'deploy', result: 'skills: deploy, backup' }),
          ev({ type: 'skill', agent: '', form: 'list', result: 'skills: a, b' }),
          ev({ type: 'skill', agent: '', form: 'search', query: 'x', error: 'échec de recherche' }),
          ev({ type: 'turn_ended', turn: 1, outcome: 'valid', response: '' }),
        ]),
      ),
    );

    const skills = dataParts(chunks, 'skill');
    expect(skills).toHaveLength(3);
    expect(skills[0]).toMatchObject({ form: 'search', query: 'deploy', result: 'skills: deploy, backup' });
    expect(skills[1]).toMatchObject({ form: 'list', result: 'skills: a, b' });
    // Un échec porte son erreur et pas de résultat.
    expect(skills[2]).toMatchObject({ form: 'search', query: 'x', error: 'échec de recherche' });
    expect(skills[2]?.result).toBeNull();
    // Rien n'est masqué : pas de morceau d'erreur, le tour se termine.
    expect(chunks.some((c) => c.type === 'error')).toBe(false);
    expect(chunks.some((c) => c.type === 'finish')).toBe(true);
  });

  // Scenario: chargement de skill (chat.sdd, 0.1.1) : un événement `skill` de
  // forme `load` EN DIRECT porte le nom du skill et le document demandé s'il y
  // en a un ; un échec de chargement porte son erreur.
  it('chargement de skill : la forme load porte le nom et le document en direct', async () => {
    const chunks = await drain(
      sessionEventsToUIStream(
        iterable([
          ev({ type: 'turn_started', turn: 1 }),
          ev({ type: 'skill', agent: '', form: 'load', name: 'deploy', document: 'runbook.md' }),
          ev({ type: 'skill', agent: '', form: 'load', name: 'backup', error: 'skill introuvable' }),
          ev({ type: 'turn_ended', turn: 1, outcome: 'valid', response: '' }),
        ]),
      ),
    );

    const skills = dataParts(chunks, 'skill');
    expect(skills).toHaveLength(2);
    expect(skills[0]).toMatchObject({ form: 'load', name: 'deploy', document: 'runbook.md' });
    // Un load sans document : le champ vaut null (rien d'inventé).
    expect(skills[1]).toMatchObject({ form: 'load', name: 'backup', error: 'skill introuvable' });
    expect(skills[1]?.document).toBeNull();
  });

  // Scenario: chargement de skill (chat.sdd, 0.1.1) : la partie `data-skill`
  // est ENTRE ce qui précède et ce qui suit — le texte écrit après un appel de
  // skill ouvre une nouvelle plage (comme après un script).
  it('chargement de skill : la partie est entre le texte avant et le texte après', async () => {
    const chunks = await drain(
      sessionEventsToUIStream(
        iterable([
          ev({ type: 'turn_started', turn: 1 }),
          ev({ type: 'text_delta', turn: 1, text: 'avant' }),
          ev({ type: 'skill', agent: '', form: 'load', name: 'deploy' }),
          ev({ type: 'text_delta', turn: 1, text: 'après' }),
          ev({ type: 'turn_ended', turn: 1, outcome: 'valid', response: 'après' }),
        ]),
      ),
    );

    expect(chunks.map((c) => c.type)).toEqual([
      'start',
      'text-start',
      'text-delta',
      'text-end',
      'data-skill',
      'text-start',
      'text-delta',
      'text-end',
      'finish',
    ]);
  });

  // Scenario: un script d'inspection est marqué (lymailleTransport.sdd,
  // tâche 0.2.0 — miryad-core 0.13.0) : la clé `inspection` de l'événement
  // `script` n'est portée par la partie `data-script` que lorsque le script a
  // tourné dans une inspection ; un script ordinaire ne porte PAS la clé — au
  // direct comme à la relecture.
  it("un script d'inspection est marqué", async () => {
    const inspected: lymaille.SessionEventKind = {
      type: 'script',
      agent: 'G_vanyline_home',
      script: 'inspecter()',
      script_truncated: false,
      duration_ms: 5,
      result: 'ok',
      truncated: false,
      error: null,
      inspection: true,
    };
    const ordinary: lymaille.SessionEventKind = {
      type: 'script',
      agent: 'G_vanyline_home',
      script: 'ecrire()',
      script_truncated: false,
      duration_ms: 5,
      result: 'ok',
      truncated: false,
      error: null,
    };

    // Au direct : la première partie porte `inspection === true`, la seconde
    // ne porte pas la clé.
    const chunks = await drain(
      sessionEventsToUIStream(
        iterable([
          ev(inspected),
          ev(ordinary),
          ev({ type: 'turn_ended', turn: 1, outcome: 'valid', response: 'fini' }),
        ]),
      ),
    );
    const scripts = chunks.filter((c) => c.type === 'data-script').map(looseChunk);
    expect(scripts).toHaveLength(2);
    expect(scripts[0]?.data?.inspection).toBe(true);
    expect('inspection' in (scripts[1]?.data ?? {})).toBe(false);

    // À la relecture : mêmes formes, même règle de clé.
    const parts = historyToAssistantParts([
      ses(inspected),
      ses(ordinary),
      ses({ type: 'turn_ended', turn: 1, outcome: 'valid', response: 'fini' }),
    ]);
    const replayed = parts.filter((p) => p.type === 'data-script').map(loose);
    expect(replayed).toHaveLength(2);
    expect(replayed[0]?.data?.inspection).toBe(true);
    expect('inspection' in (replayed[1]?.data ?? {})).toBe(false);
  });

  // Scenario: un sous-agent a sa carte (lymailleTransport.sdd, tâche 0.2.0 —
  // miryad-core 0.13.0) : `subagent_started` ouvre la carte (`running`, pas
  // de durée), `run_ended` la clos (résultat du run, durée écoulée entre les
  // instants des événements). UNE SEULE partie par run : le morceau de
  // clôture réutilise l'`id` de la carte — le SDK fusionne les morceaux
  // `data-*` par id.
  it('un sous-agent a sa carte', async () => {
    const T0 = '2026-12-30T10:00:00.000Z';
    const T12 = '2026-12-30T10:00:12.000Z';
    const g = gated();
    const reader = sessionEventsToUIStream(g.iterable()).getReader();
    try {
      // Avant `run_ended` : la carte est `running`, sans durée.
      g.push(
        evAt({ type: 'subagent_started', run: 'run-1', session: 's-run-1', agent: 'sub_validation' }, T0),
      );
      const opened = looseChunk((await reader.read()).value as UIMessageChunk);
      expect(opened.type).toBe('data-subagent');
      expect(opened.data).toEqual({
        run: 'run-1',
        session: 's-run-1',
        agent: 'sub_validation',
        state: 'running',
        durationMs: null,
      });

      // `run_ended` 12 s plus tard : la carte se clos — MÊME `id` (une seule
      // partie après fusion par id côté SDK), résultat du run, durée écoulée.
      g.push(evAt({ type: 'run_ended', run: 'run-1', outcome: 'valid' }, T12));
      const closed = looseChunk((await reader.read()).value as UIMessageChunk);
      expect(closed.type).toBe('data-subagent');
      expect(closed.id).toBe(opened.id);
      expect(closed.data).toEqual({
        run: 'run-1',
        session: 's-run-1',
        agent: 'sub_validation',
        state: 'valid',
        durationMs: 12000,
      });

      // Le tour se termine normalement ; la carte n'est pas doublée : un seul
      // `id` pour tout le flux.
      g.push(evAt({ type: 'turn_ended', turn: 1, outcome: 'valid', response: 'fini' }, T12));
      const rest = await drainReader(reader);
      const cards = [opened, closed, ...rest.map(looseChunk)].filter((c) => c.type === 'data-subagent');
      expect(cards).toHaveLength(2);
      expect(new Set(cards.map((c) => c.id)).size).toBe(1);
    } finally {
      g.close();
    }

    // À la relecture : UNE SEULE partie, état final.
    const parts = historyToAssistantParts([
      sesAt({ type: 'subagent_started', run: 'run-1', session: 's-run-1', agent: 'sub_validation' }, T0),
      sesAt({ type: 'run_ended', run: 'run-1', outcome: 'valid' }, T12),
      ses({ type: 'turn_ended', turn: 1, outcome: 'valid', response: 'fini' }),
    ]);
    const cards = parts.filter((p) => p.type === 'data-subagent').map(loose);
    expect(cards).toHaveLength(1);
    expect(cards[0]?.data).toEqual({
      run: 'run-1',
      session: 's-run-1',
      agent: 'sub_validation',
      state: 'valid',
      durationMs: 12000,
    });
  });

  // Scenario: un sous-agent a sa carte (And, tâche 0.2.0) : `run_interrupted`
  // d'un run ouvert met sa carte à `interrupted` et garde la notice existante ;
  // un `run_ended` d'un run inconnu du flux est ignoré. Au direct comme à la
  // relecture.
  it('run_interrupted met la carte à interrupted et garde la notice ; run_ended inconnu ignoré', async () => {
    const T0 = '2026-12-30T10:00:00.000Z';
    const T5 = '2026-12-30T10:00:05.000Z';
    const T6 = '2026-12-30T10:00:06.000Z';

    // Au direct.
    const chunks = await drain(
      sessionEventsToUIStream(
        iterable([
          evAt({ type: 'subagent_started', run: 'run-1', session: 's-run-1', agent: 'sub_validation' }, T0),
          evAt({ type: 'run_interrupted', run: 'run-1', session: 's-run-1' }, T5),
          // Run inconnu du flux : ignoré — aucun morceau.
          evAt({ type: 'run_ended', run: 'inconnu', outcome: 'valid' }, T6),
          evAt({ type: 'turn_ended', turn: 1, outcome: 'valid', response: '' }, T6),
        ]),
      ),
    );

    // La notice existante est gardée.
    const notices = dataParts(chunks, 'notice');
    expect(notices).toHaveLength(1);
    expect(notices[0].text).toBe('Un sous-agent a été interrompu.');

    // La carte passe à `interrupted` : deux morceaux, MÊME `id` (une seule
    // partie), durée écoulée jusqu'à l'interruption ; aucun morceau pour le
    // run inconnu.
    const cards = chunks.map(looseChunk).filter((c) => c.type === 'data-subagent');
    expect(cards).toHaveLength(2);
    expect(cards[0].id).toBe(cards[1].id);
    expect(cards[1].data).toEqual({
      run: 'run-1',
      session: 's-run-1',
      agent: 'sub_validation',
      state: 'interrupted',
      durationMs: 5000,
    });
    expect(cards.some((c) => c.data?.run === 'inconnu')).toBe(false);

    // À la relecture : la carte est mise à jour en place (une seule partie, à
    // sa place), la notice est gardée, le run inconnu ignoré.
    const parts = historyToAssistantParts([
      sesAt({ type: 'subagent_started', run: 'run-1', session: 's-run-1', agent: 'sub_validation' }, T0),
      sesAt({ type: 'run_interrupted', run: 'run-1', session: 's-run-1' }, T5),
      sesAt({ type: 'run_ended', run: 'inconnu', outcome: 'valid' }, T6),
      ses({ type: 'turn_ended', turn: 1, outcome: 'valid', response: '' }),
    ]);
    const replayedCards = parts.filter((p) => p.type === 'data-subagent').map(loose);
    expect(replayedCards).toHaveLength(1);
    expect(replayedCards[0]?.data).toEqual({
      run: 'run-1',
      session: 's-run-1',
      agent: 'sub_validation',
      state: 'interrupted',
      durationMs: 5000,
    });
    const replayedNotices = parts
      .filter((p) => p.type === 'data-notice')
      .map((p) => loose(p).data?.text);
    expect(replayedNotices).toEqual(['Un sous-agent a été interrompu.']);
  });

  // Scenario: un sous-agent détaché quand le tour finit (lymailleTransport.sdd,
  // tâche 0.2.0) : `subagent_started` puis `turn_ended` SANS `run_ended` de ce
  // run — le flux (et l'historique) ne dira plus si le run tourne : la carte
  // passe à `detached`, sans durée. Au direct, le morceau de détachement
  // réutilise l'`id` de la carte (une SEULE partie après fusion par id).
  it('un sous-agent détaché quand le tour finit — au direct', async () => {
    const T0 = '2026-12-30T10:00:00.000Z';
    const T12 = '2026-12-30T10:00:12.000Z';
    const chunks = await drain(
      sessionEventsToUIStream(
        iterable([
          evAt({ type: 'subagent_started', run: 'run-1', session: 's-run-1', agent: 'sub_validation' }, T0),
          // Aucun `run_ended` de ce run avant la fin du tour.
          evAt({ type: 'turn_ended', turn: 1, outcome: 'valid', response: 'fini' }, T12),
        ]),
      ),
    );

    const cards = chunks.map(looseChunk).filter((c) => c.type === 'data-subagent');
    // Ouverture (`running`), puis détachement — MÊME `id` : une seule partie.
    expect(cards).toHaveLength(2);
    expect(cards[0].data).toEqual({
      run: 'run-1',
      session: 's-run-1',
      agent: 'sub_validation',
      state: 'running',
      durationMs: null,
    });
    expect(cards[1].id).toBe(cards[0].id);
    expect(cards[1].data).toEqual({
      run: 'run-1',
      session: 's-run-1',
      agent: 'sub_validation',
      state: 'detached',
      durationMs: null,
    });
    // Le tour se termine normalement malgré le détachement.
    expect(chunks.some((c) => c.type === 'finish')).toBe(true);
  });

  it('un sous-agent détaché quand le tour finit — à la relecture', () => {
    const T0 = '2026-12-30T10:00:00.000Z';
    const T12 = '2026-12-30T10:00:12.000Z';
    const parts = historyToAssistantParts([
      sesAt({ type: 'subagent_started', run: 'run-1', session: 's-run-1', agent: 'sub_validation' }, T0),
      sesAt({ type: 'turn_ended', turn: 1, outcome: 'valid', response: '' }, T12),
    ]);
    // UNE SEULE partie (mise à jour en place), à `detached`, sans durée.
    const cards = parts.filter((p) => p.type === 'data-subagent').map(loose);
    expect(cards).toHaveLength(1);
    expect(cards[0].data).toEqual({
      run: 'run-1',
      session: 's-run-1',
      agent: 'sub_validation',
      state: 'detached',
      durationMs: null,
    });
  });
});

// `historyToAssistantParts` (lymailleTransport.sdd) : la reprise d'une session
// s'affiche comme le direct — MÊMES formes et MÊMES libellés.

/** Vue lâche d'une partie : les parties `data-*` portent `{type, id, data}`,
 *  la partie texte un `text`. */
interface LoosePart {
  type: string;
  id?: string;
  data?: Record<string, unknown>;
  text?: string;
  state?: string;
  providerMetadata?: Record<string, unknown>;
}

function loose(part: UIMessage['parts'][number]): LoosePart {
  return part as unknown as LoosePart;
}

const UUID_V4 = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i;

describe('historyToAssistantParts', () => {
  // Scenario: raisonnement relu depuis l'historique (lymailleTransport.sdd,
  // 0.7.0) : les `reasoning_delta` consécutifs forment UNE seule partie
  // `reasoning` (texte concaténé, non en cours), dans l'ordre des événements,
  // avant la partie texte.
  it('raisonnement relu depuis l\'historique', () => {
    const parts = historyToAssistantParts([
      ses({ type: 'turn_started', turn: 1 }),
      ses({ type: 'reasoning_delta', turn: 1, text: 'je ' }),
      ses({ type: 'reasoning_delta', turn: 1, text: 'réfléchis' }),
      ses({ type: 'turn_ended', turn: 1, outcome: 'valid', response: 'fini' }),
    ]);

    expect(parts.map((p) => p.type)).toEqual(['reasoning', 'text']);
    const reasoning = loose(parts[0]);
    expect(reasoning.text).toBe('je réfléchis');
    // Partie terminée, jamais « en cours » à la relecture.
    expect(reasoning.state).not.toBe('streaming');
    expect(loose(parts[1]).text).toBe('fini');
  });

  // Scenario: la durée du raisonnement s'affiche (lymailleTransport.sdd,
  // 0.2.0) — relecture : la partie `reasoning` terminée porte la somme des
  // `duration_ms` des fragments regroupés (miryad-core 0.15.0 les porte dans
  // l'historique), dans la même forme que le direct (`providerMetadata`) ;
  // sans `duration_ms` (journal ancien), la durée est inconnue — rien n'est
  // inventé, la partie n'en porte pas.
  it("la durée du raisonnement s'affiche — relecture", () => {
    const avec = historyToAssistantParts([
      ses({ type: 'reasoning_delta', turn: 1, text: 'je ', duration_ms: 1200 }),
      ses({ type: 'reasoning_delta', turn: 1, text: 'réfléchis', duration_ms: 2000 }),
      ses({ type: 'turn_ended', turn: 1, outcome: 'valid', response: 'fini' }),
    ]);

    expect(avec.map((p) => p.type)).toEqual(['reasoning', 'text']);
    const reasoning = loose(avec[0]);
    expect(reasoning.text).toBe('je réfléchis');
    expect(reasoning.state).not.toBe('streaming');
    // Somme des fragments regroupés : 1200 + 2000 = 3200 ms.
    expect(reasoning.providerMetadata).toEqual({ vanyline: { duration_ms: 3200 } });

    // Sans `duration_ms` : durée inconnue — la partie n'en porte pas.
    const sans = historyToAssistantParts([
      ses({ type: 'reasoning_delta', turn: 1, text: 'hmm' }),
      ses({ type: 'turn_ended', turn: 1, outcome: 'valid', response: '' }),
    ]);
    expect(sans.map((p) => p.type)).toEqual(['reasoning']);
    expect(loose(sans[0]).providerMetadata).toBeUndefined();
  });

  // Scenario: textes intermédiaires à la relecture (lymailleTransport.sdd,
  // 2026-12-23, corrigé) : l'historique rend les textes INTERMÉDIAIRES en
  // `text_delta` (parties texte à leur place) et le texte FINAL seulement dans
  // `turn_ended.response` — donc le `response` est TOUJOURS ajouté en dernière
  // partie quand il est non vide, qu'il y ait eu des `text_delta` ou non.
  it('textes intermédiaires à la relecture', () => {
    const parts = historyToAssistantParts([
      ses({ type: 'text_delta', turn: 1, text: 'avant' }),
      ses({ type: 'tool_call_summary', turn: 1, tool: 'read', call_id: 'c1', has_result: true }),
      // Aucun `text_delta` « après » : le texte final n'existe que dans le
      // `response` du `turn_ended`.
      ses({ type: 'turn_ended', turn: 1, outcome: 'valid', response: 'après' }),
    ]);

    expect(parts.map((p) => p.type)).toEqual(['text', 'data-tool_call_summary', 'text']);
    expect(loose(parts[0]).text).toBe('avant');
    expect(loose(parts[1]).data).toEqual({ tool: 'read', call_id: 'c1', has_result: true });
    // Le texte final vient du `response`, en dernière partie.
    expect(loose(parts[2]).text).toBe('après');
    expect(parts).toHaveLength(3);
  });

  it('historique avec mcp_call + script + tool_call_summary + turn_ended', () => {
    const parts = historyToAssistantParts([
      ses({ type: 'turn_started', turn: 1 }),
      // user_message : ignoré (le message de l'utilisateur est déjà affiché).
      ses({ type: 'user_message', turn: 1, text: 'salut' }),
      ses({ type: 'mcp_call', role: 'sandbox', function: 'G_vanyline_sandbox::read', status: 'ok', duration_ms: 120 }),
      ses({
        type: 'script',
        agent: 'G_vanyline_sandbox',
        script: 'ecrire()',
        script_truncated: false,
        duration_ms: 1200,
        result: 'sortie du script',
        truncated: false,
        error: null,
      }),
      ses({ type: 'tool_call_summary', turn: 1, tool: 'read', call_id: 'c1', has_result: true }),
      ses({ type: 'turn_ended', turn: 1, outcome: 'valid', response: 'fini' }),
    ]);

    // Ordre des événements ; les mcp_call sont joints au script qui les précède.
    expect(parts.map((p) => p.type)).toEqual(['data-script', 'data-tool_call_summary', 'text']);

    const script = loose(parts[0]);
    expect(script.id).toMatch(UUID_V4);
    expect(script.data).toEqual({
      agent: 'G_vanyline_sandbox',
      script: 'ecrire()',
      script_truncated: false,
      duration_ms: 1200,
      result: 'sortie du script',
      truncated: false,
      error: null,
      calls: [{ role: 'sandbox', function: 'G_vanyline_sandbox::read', status: 'ok', duration_ms: 120 }],
    });

    expect(loose(parts[1]).data).toEqual({ tool: 'read', call_id: 'c1', has_result: true });
    expect(loose(parts[2]).text).toBe('fini');
  });

  // Scenario: script replié à la relecture (lymailleTransport.sdd) : la reprise
  // d'une session affiche le MÊME source que le direct — `script` et
  // `script_truncated` sont rejoués tels quels.
  it('historique : le source du script est rejoué tel quel', () => {
    const parts = historyToAssistantParts([
      ses({ type: 'turn_started', turn: 1 }),
      ses({
        type: 'script',
        agent: 'G_vanyline_sandbox',
        script: 'lire()',
        script_truncated: true,
        duration_ms: 5,
        result: 'r',
        truncated: false,
        error: null,
      }),
      ses({ type: 'turn_ended', turn: 1, outcome: 'valid', response: 'fini' }),
    ]);

    expect(parts.map((p) => p.type)).toEqual(['data-script', 'text']);
    const script = loose(parts[0]);
    expect(script.data?.script).toBe('lire()');
    expect(script.data?.script_truncated).toBe(true);
  });

  it('notices aux mêmes libellés que le direct', async () => {
    const kinds: lymaille.SessionEventKind[] = [
      { type: 'inference_retry', attempt: 2, delay_ms: 10, error_class: 'overloaded' },
      { type: 'mcp_reconnect', role: 'sandbox', attempt: 1, delay_ms: 5 },
      { type: 'overrun', elapsed_ms: 30000 },
      { type: 'empty_response', will_retry: true },
      { type: 'empty_response', will_retry: false },
      { type: 'response_truncated', has_text: true, has_tool_calls: false },
      { type: 'turn_lease_lost', turn: 1 },
      { type: 'run_interrupted', run: 'r1', session: 's-sub' },
    ];
    const events = [
      ses({ type: 'turn_started', turn: 1 }),
      ...kinds.map(ses),
      ses({ type: 'turn_ended', turn: 1, outcome: 'valid', response: '' }),
    ];

    const parts = historyToAssistantParts(events);
    const notices = parts.filter((p) => p.type === 'data-notice').map((p) => loose(p).data?.text);
    expect(notices).toEqual([
      "Rejeu de l'inférence (tentative 2).",
      'Reconnexion au serveur MCP sandbox (tentative 1).',
      'Le tour dépasse sa durée (30000 ms écoulées).',
      'Réponse vide du modèle — relance.',
      'Réponse vide du modèle.',
      'Réponse tronquée.',
      'Tour abandonné.',
      'Un sous-agent a été interrompu.',
    ]);

    // Mêmes libellés que le direct : aucun libellé dupliqué.
    const direct = await drain(sessionEventsToUIStream(iterable(events.map((event) => ({ event })))));
    expect(notices).toEqual(dataParts(direct, 'notice').map((d) => d.text));
  });

  it('tour en échec : notice lisible, texte déjà reçu conservé', async () => {
    // Échec d'assemblage (sebt3/miryad-core#124) : même message lisible que le
    // direct, et le `response` n'est jamais affiché comme réponse.
    const events = [
      ses({ type: 'turn_started', turn: 1 }),
      ses({ type: 'turn_ended', turn: 1, outcome: 'failed', response: 'session assembly failed' }),
    ];
    const parts = historyToAssistantParts(events);
    expect(parts.map((p) => p.type)).toEqual(['data-notice']);
    const text = loose(parts[0]).data?.text;
    expect(text).toMatch(/session/i);
    expect(text).toMatch(/préparée/);
    expect(text).toMatch(/profil de modèle par défaut/);
    expect(parts.some((p) => p.type === 'text')).toBe(false);

    // Le message est celui du morceau `error` du direct.
    const direct = await drain(sessionEventsToUIStream(iterable(events.map((event) => ({ event })))));
    const errors = direct.filter((c): c is Extract<UIMessageChunk, { type: 'error' }> => c.type === 'error');
    expect(errors).toHaveLength(1);
    expect(text).toBe(errors[0].errorText);

    // Échec générique : message générique. Le texte intermédiaire reste dans
    // le message (Must « ne jamais perdre de texte » — comme le direct qui
    // closé le texte reçu avant le morceau `error`), la notice vient après.
    const generic = historyToAssistantParts([
      ses({ type: 'text_delta', turn: 1, text: 'partiel' }),
      ses({ type: 'turn_ended', turn: 1, outcome: 'failed', response: 'ne jamais afficher' }),
    ]);
    expect(generic.map((p) => p.type)).toEqual(['text', 'data-notice']);
    expect(loose(generic[0]).text).toBe('partiel');
    expect(loose(generic[1]).data?.text).toBe('Le tour a échoué.');
  });

  it('séquence vide : parties vides, jamais d\'exception', () => {
    expect(historyToAssistantParts([])).toEqual([]);
  });

  it('séquence sans turn_ended : parties valides, texte intermédiaire à sa place', () => {
    const parts = historyToAssistantParts([
      ses({ type: 'user_message', turn: 1, text: 'salut' }),
      ses({ type: 'mcp_call', role: 'sandbox', function: 'f', status: 'ok', duration_ms: 1 }),
      ses({
        type: 'script',
        agent: 'a',
        script: 'f()',
        script_truncated: false,
        duration_ms: 5,
        result: 'r',
        truncated: false,
        error: null,
      }),
      // text_delta : forme une partie texte à sa place
      // (lymailleTransport.sdd, 2026-12-23) — sans `turn_ended`, il n'y a pas
      // de `response` sur laquelle se replier.
      ses({ type: 'text_delta', turn: 1, text: 'partiel' }),
    ]);

    expect(parts.map((p) => p.type)).toEqual(['data-script', 'text']);
    expect(loose(parts[0]).data).toEqual({
      agent: 'a',
      script: 'f()',
      script_truncated: false,
      duration_ms: 5,
      result: 'r',
      truncated: false,
      error: null,
      calls: [{ role: 'sandbox', function: 'f', status: 'ok', duration_ms: 1 }],
    });
    expect(loose(parts[1]).text).toBe('partiel');
  });

  it('appels MCP restants : partie script sans résultat, avant le texte', () => {
    const parts = historyToAssistantParts([
      ses({ type: 'mcp_call', role: 'sandbox', function: 'f', status: 'ok', duration_ms: 1 }),
      ses({ type: 'turn_ended', turn: 1, outcome: 'valid', response: 'réponse' }),
    ]);

    expect(parts.map((p) => p.type)).toEqual(['data-script', 'text']);
    expect(loose(parts[0]).data).toEqual({
      agent: '',
      script: '',
      script_truncated: false,
      duration_ms: 0,
      result: '',
      truncated: false,
      error: null,
      calls: [{ role: 'sandbox', function: 'f', status: 'ok', duration_ms: 1 }],
    });
    expect(loose(parts[1]).text).toBe('réponse');
  });
});
// Scenario « un script relu n'apparaît qu'une fois » (lymailleTransport.sdd).
describe('historyToAssistantParts — script relu', () => {
  it('absorbe le résumé rhai_pad que suit son script, et lui seul', () => {
    const summary = (tool: string, call_id: string) =>
      ses({ type: 'tool_call_summary', turn: 1, tool, call_id, has_result: true });
    const script = (source: string) =>
      ses({
        type: 'script',
        agent: 'G_vanyline_project',
        script: source,
        script_truncated: false,
        duration_ms: 0,
        result: 'ok',
        truncated: false,
        error: null,
      });

    const parts = historyToAssistantParts([
      summary('rhai_pad', 'c1'),
      script('1'),
      summary('rhai_pad', 'c2'),
      script('2'),
      summary('grep', 'c3'),
      script('3'),
      summary('rhai_pad', 'c4'),
    ]) as Array<{ type: string; data: Record<string, unknown> }>;

    expect(parts.map((p) => [p.type, p.data.script ?? p.data.call_id])).toEqual([
      ['data-script', '1'],
      ['data-script', '2'],
      ['data-tool_call_summary', 'c3'],
      ['data-script', '3'],
      ['data-tool_call_summary', 'c4'],
    ]);
  });

  // Scenario: script en échec relu (chat.sdd, 0.1.1 — miryad-core 0.9.0,
  // #152) : l'historique rechargé rend la durée et l'échec de chaque script ;
  // la partie `data-script` les porte tels quels — le rendu est celui du direct
  // (en échec, avec sa durée). Test de non-régression : la partie les portait
  // déjà, l'amont ne les rendait pas avant 0.9.0.
  it('script en échec relu : error et duration_ms sont conservés dans la partie', () => {
    const parts = historyToAssistantParts([
      ses({ type: 'tool_call_summary', turn: 1, tool: 'rhai_pad', call_id: 'c1', has_result: true }),
      ses({
        type: 'script',
        agent: 'G_vanyline_home',
        script: 'let x = 1;\nx',
        script_truncated: false,
        duration_ms: 123,
        result: '',
        truncated: false,
        error: 'boom',
      }),
      ses({ type: 'turn_ended', turn: 1, outcome: 'valid', response: '' }),
    ]);

    const scripts = parts.filter((p) => loose(p).type === 'data-script');
    expect(scripts).toHaveLength(1);
    expect(loose(scripts[0]!).data).toMatchObject({ error: 'boom', duration_ms: 123 });
  });
});

// Scenario « recherche de skill » et « chargement de skill » À LA RELECTURE
// (chat.sdd, 0.1.1) : l'historique (`?scripts=true`) rend un résumé d'appel
// `skill` suivi de l'événement `skill` reconstruit — l'événement remplace le
// résumé (parité avec `rhai_pad`, lymailleTransport.sdd) ; un résumé sans
// événement `skill` derrière (état antérieur au format qui le porte) reste
// visible : rien n'est masqué.
describe('historyToAssistantParts — skill relu', () => {
  it('recherche de skill : l\'événement skill remplace le résumé d\'appel qui le précède', () => {
    const parts = historyToAssistantParts([
      ses({ type: 'tool_call_summary', turn: 1, tool: 'skill', call_id: 'c1', has_result: true }),
      ses({ type: 'skill', agent: 'G_vanyline_home', form: 'search', query: 'deploy', result: 'skills: deploy' }),
      // Un résumé sans événement `skill` derrière : il reste (rien n'est masqué).
      ses({ type: 'tool_call_summary', turn: 1, tool: 'skill', call_id: 'c2', has_result: true }),
      ses({ type: 'turn_ended', turn: 1, outcome: 'valid', response: '' }),
    ]);

    expect(parts.map((p) => loose(p).type)).toEqual(['data-skill', 'data-tool_call_summary']);
    expect(loose(parts[0]!).data).toMatchObject({
      agent: 'G_vanyline_home',
      form: 'search',
      query: 'deploy',
      result: 'skills: deploy',
    });
    expect(loose(parts[1]!).data?.call_id).toBe('c2');
  });

  it('chargement de skill : la forme load est rejouée telle quelle, échec compris', () => {
    const parts = historyToAssistantParts([
      ses({ type: 'tool_call_summary', turn: 1, tool: 'skill', call_id: 'c1', has_result: true }),
      ses({ type: 'skill', agent: 'G_vanyline_home', form: 'load', name: 'deploy', document: 'runbook.md' }),
      ses({ type: 'skill', agent: 'G_vanyline_home', form: 'load', name: 'backup', error: 'skill introuvable' }),
      ses({ type: 'turn_ended', turn: 1, outcome: 'valid', response: '' }),
    ]);

    const skills = parts.filter((p) => loose(p).type === 'data-skill');
    expect(skills).toHaveLength(2);
    expect(loose(skills[0]!).data).toMatchObject({ form: 'load', name: 'deploy', document: 'runbook.md' });
    expect(loose(skills[1]!).data).toMatchObject({ form: 'load', name: 'backup', error: 'skill introuvable' });
  });
});

// Scenario: un sous-agent détaché quand le tour finit (And,
// lymailleTransport.sdd, tâche 0.2.0) : `closeSubagentCards(messages, events)`
// met à jour, sur les messages d'un historique, la carte de chaque `run_ended`
// / `run_interrupted` QUEL QUE SOIT le tour où il arrive (état et durée depuis
// `subagent_started`) ; un run inconnu est ignoré.
describe('closeSubagentCards', () => {
  it('met à jour la carte d\'un run clos dans un tour postérieur', () => {
    const T0 = '2026-12-30T10:00:00.000Z';
    const T12 = '2026-12-30T10:00:12.000Z';
    const T20 = '2026-12-30T10:00:20.000Z';

    const turn1: lymaille.SessionEvent[] = [
      sesAt({ type: 'subagent_started', run: 'run-1', session: 's-run-1', agent: 'sub_validation' }, T0),
      sesAt({ type: 'turn_ended', turn: 1, outcome: 'valid', response: '' }, T12),
    ];
    const turn2: lymaille.SessionEvent[] = [
      sesAt({ type: 'run_ended', run: 'run-1', outcome: 'valid' }, T20),
      sesAt({ type: 'turn_ended', turn: 2, outcome: 'valid', response: '' }, T20),
    ];
    const messages: UIMessage[] = [
      { id: 'm1', role: 'assistant', parts: historyToAssistantParts(turn1) },
      { id: 'm2', role: 'assistant', parts: historyToAssistantParts(turn2) },
    ];

    // Avant : la carte du premier message est `detached` (son tour a fini sans
    // `run_ended` de ce run).
    const before = messages[0]!.parts.filter((p) => p.type === 'data-subagent').map(loose);
    expect(before[0]?.data?.state).toBe('detached');

    closeSubagentCards(messages, [...turn1, ...turn2]);

    // La carte du PREMIER message porte l'état et la durée du `run_ended` du
    // second tour : durée écoulée depuis `subagent_started` (T0 → T20).
    const after = messages[0]!.parts.filter((p) => p.type === 'data-subagent').map(loose);
    expect(after).toHaveLength(1);
    expect(after[0]?.data).toEqual({
      run: 'run-1',
      session: 's-run-1',
      agent: 'sub_validation',
      state: 'valid',
      durationMs: 20000,
    });
  });

  it('un run_interrupted postérieur met la carte à interrupted', () => {
    const T0 = '2026-12-30T10:00:00.000Z';
    const T12 = '2026-12-30T10:00:12.000Z';
    const T20 = '2026-12-30T10:00:20.000Z';

    const turn1: lymaille.SessionEvent[] = [
      sesAt({ type: 'subagent_started', run: 'run-1', session: 's-run-1', agent: 'sub_validation' }, T0),
      sesAt({ type: 'turn_ended', turn: 1, outcome: 'cancelled', response: '' }, T12),
    ];
    const turn2: lymaille.SessionEvent[] = [
      sesAt({ type: 'run_interrupted', run: 'run-1', session: 's-run-1' }, T20),
      sesAt({ type: 'turn_ended', turn: 2, outcome: 'valid', response: '' }, T20),
    ];
    const messages: UIMessage[] = [
      { id: 'm1', role: 'assistant', parts: historyToAssistantParts(turn1) },
      { id: 'm2', role: 'assistant', parts: historyToAssistantParts(turn2) },
    ];

    closeSubagentCards(messages, [...turn1, ...turn2]);

    const card = messages[0]!.parts.filter((p) => p.type === 'data-subagent').map(loose);
    expect(card).toHaveLength(1);
    expect(card[0]?.data).toMatchObject({ state: 'interrupted', durationMs: 20000 });
  });

  it('un run inconnu est ignoré : aucune exception, aucune carte modifiée', () => {
    const T0 = '2026-12-30T10:00:00.000Z';
    const T12 = '2026-12-30T10:00:12.000Z';
    const T20 = '2026-12-30T10:00:20.000Z';

    const turn1: lymaille.SessionEvent[] = [
      sesAt({ type: 'subagent_started', run: 'run-1', session: 's-run-1', agent: 'sub_validation' }, T0),
      sesAt({ type: 'turn_ended', turn: 1, outcome: 'valid', response: '' }, T12),
    ];
    const turn2: lymaille.SessionEvent[] = [
      // `run_ended` sans `subagent_started` dans les événements : run inconnu.
      sesAt({ type: 'run_ended', run: 'inconnu', outcome: 'valid' }, T20),
      sesAt({ type: 'turn_ended', turn: 2, outcome: 'valid', response: '' }, T20),
    ];
    const messages: UIMessage[] = [
      { id: 'm1', role: 'assistant', parts: historyToAssistantParts(turn1) },
    ];

    expect(() => closeSubagentCards(messages, [...turn1, ...turn2])).not.toThrow();

    // La carte existante est intacte (reste `detached`).
    const card = messages[0]!.parts.filter((p) => p.type === 'data-subagent').map(loose);
    expect(card).toHaveLength(1);
    expect(card[0]?.data).toEqual({
      run: 'run-1',
      session: 's-run-1',
      agent: 'sub_validation',
      state: 'detached',
      durationMs: null,
    });
  });
});
