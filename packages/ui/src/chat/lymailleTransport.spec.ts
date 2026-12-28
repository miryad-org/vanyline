import { describe, expect, it } from 'vitest';
import type { ChatTransport, UIMessage, UIMessageChunk } from 'ai';
import type { lymaille } from '@vanyline/protocol';
import { lymailleTransport, type LymailleChatPort } from './lymailleTransport';
import type { SessionStreamItem } from './sessionEventsToUIStream';

// Un test par Scenario de lymailleTransport.sdd — taggé par son titre.
// Le serveur ne clôture jamais le flux d'événements (miryad-core `sse.rs` :
// « le flux reste ouvert après turn_ended ») : les mocks de flux restent
// ouverts tant que l'abonnement n'est pas abandonné.

type SendOptions = Parameters<ChatTransport<UIMessage>['sendMessages']>[0];

function userMessage(text: string): UIMessage {
  return { id: 'm1', role: 'user', parts: [{ type: 'text', text }] } as UIMessage;
}

function sendOptions(abortSignal?: AbortSignal): SendOptions {
  return {
    trigger: 'submit-message',
    chatId: 's1',
    messageId: undefined,
    messages: [userMessage('bonjour')],
    abortSignal,
  };
}

function ev(kind: lymaille.SessionEventKind): SessionStreamItem {
  return { event: { session: 's1', at: '2026-12-11T00:00:00Z', kind } };
}

function itemsOf(...items: SessionStreamItem[]): AsyncIterable<SessionStreamItem> {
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

/** Laisse passer les macrotâches jusqu'à ce que `pred` soit vrai (ou échoue). */
async function waitFor(pred: () => boolean, attempts = 50): Promise<void> {
  for (let i = 0; i < attempts; i += 1) {
    if (pred()) return;
    await new Promise((resolve) => setTimeout(resolve, 0));
  }
  throw new Error('Condition jamais atteinte');
}

describe('lymailleTransport', () => {
  // Scenario: abonnement avant envoi
  it('abonnement avant envoi', async () => {
    const order: string[] = [];
    let resolveOpen: (items: AsyncIterable<SessionStreamItem>) => void = () => {};
    // L'ouverture du flux ne se résout que plus tard (abonnement pas encore actif).
    const openDeferred = new Promise<AsyncIterable<SessionStreamItem>>((resolve) => {
      resolveOpen = resolve;
    });
    const port: LymailleChatPort = {
      sendMessage: async () => {
        order.push('sendMessage');
      },
      cancel: async () => {},
      openEvents: () => {
        order.push('openEvents');
        return openDeferred;
      },
    };

    const transport = lymailleTransport(port, 's1');
    const sending = transport.sendMessages(sendOptions());
    // Rejet attendu tant que l'ouverture n'est pas résolue : le signaler ici
    // pour ne pas polluer la run (l'assertion ci-dessous porte l'ordre).
    sending.catch(() => {});

    // sendMessage n'est pas appelé tant que l'ouverture n'est pas résolue.
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(order).toEqual(['openEvents']);

    resolveOpen(itemsOf());
    const stream = await sending;
    expect(order).toEqual(['openEvents', 'sendMessage']);
    // Le flux résout (le flux d'événements vide se ferme).
    expect(await drain(stream)).toEqual([]);
  });

  // Scenario: la connexion est fermée après le tour
  it('la connexion est fermée après le tour', async () => {
    let capturedSignal: AbortSignal | undefined;
    let iteratorClosed = false;
    const port: LymailleChatPort = {
      sendMessage: async () => {},
      cancel: async () => {},
      openEvents: (_id, signal) => {
        capturedSignal = signal;
        return Promise.resolve({
          [Symbol.asyncIterator]() {
            return (async function* (): AsyncGenerator<SessionStreamItem> {
              try {
                yield ev({ type: 'turn_started', turn: 1 });
                yield ev({ type: 'text_delta', turn: 1, text: 'salut' });
                yield ev({ type: 'turn_ended', turn: 1, outcome: 'valid', response: 'salut' });
                // Le serveur ne clôture jamais le flux : il reste ouvert tant
                // que l'abonnement n'est pas abandonné.
                await new Promise<void>((resolve) => {
                  if (signal.aborted) resolve();
                  else signal.addEventListener('abort', () => resolve(), { once: true });
                });
              } finally {
                iteratorClosed = true;
              }
            })();
          },
        });
      },
    };

    const transport = lymailleTransport(port, 's1');
    const stream = await transport.sendMessages(sendOptions());
    // Le flux se ferme après `turn_ended` (le serveur, lui, resterait ouvert).
    const chunks = await drain(stream);
    expect(chunks.some((c) => c.type === 'finish')).toBe(true);

    // Le signal dado à `openEvents` est abandonné et l'itérateur est fermé.
    await waitFor(() => iteratorClosed);
    expect(capturedSignal?.aborted).toBe(true);
    expect(iteratorClosed).toBe(true);
  });

  // Scenario: tour déjà actif
  it('tour déjà actif', async () => {
    let captured: AbortSignal | undefined;
    const port: LymailleChatPort = {
      sendMessage: async () => {
        throw Object.assign(new Error('MRD-REST-006: conflict'), { status: 409 });
      },
      cancel: async () => {},
      openEvents: (_id, signal) => {
        captured = signal;
        return Promise.resolve(itemsOf());
      },
    };

    const transport = lymailleTransport(port, 's1');
    const stream = await transport.sendMessages(sendOptions());
    const chunks = await drain(stream);

    const errors = chunks.filter((c): c is Extract<UIMessageChunk, { type: 'error' }> => c.type === 'error');
    expect(errors).toHaveLength(1);
    expect(errors[0].errorText).toContain('déjà en cours');
    expect(chunks[chunks.length - 1].type).toBe('error');
    // Abandonnement de l'abonnement : le signal dado à openEvents est aborté.
    expect(captured?.aborted).toBe(true);
  });

  // Scenario: annulation
  it('annulation', async () => {
    const controller = new AbortController();
    const cancelled: string[] = [];
    const port: LymailleChatPort = {
      sendMessage: async () => {},
      cancel: async (id) => {
        cancelled.push(id);
      },
      openEvents: (_id, signal) =>
        Promise.resolve({
          [Symbol.asyncIterator]() {
            return (async function* (): AsyncGenerator<SessionStreamItem> {
              yield ev({ type: 'turn_started', turn: 1 });
              yield ev({ type: 'text_delta', turn: 1, text: 'salut' });
              // Le tour continue jusqu'à l'annulation de l'appelant.
              await new Promise<void>((resolve) => {
                if (signal.aborted) resolve();
                else signal.addEventListener('abort', () => resolve(), { once: true });
              });
            })();
          },
        }),
    };

    const transport = lymailleTransport(port, 's1');
    const stream = await transport.sendMessages(sendOptions(controller.signal));

    const reader = stream.getReader();
    // Le texte déjà reçu est émis avant l'annulation.
    const before: UIMessageChunk[] = [];
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      before.push(value);
      if (before.some((c) => c.type === 'text-delta')) break;
    }

    controller.abort();

    const rest: UIMessageChunk[] = [];
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      rest.push(value);
    }

    expect(cancelled).toEqual(['s1']);
    const chunks = [...before, ...rest];
    expect(textOf(chunks)).toBe('salut');
    // Le flux se ferme sans erreur.
    expect(chunks.some((c) => c.type === 'error')).toBe(false);
    expect(chunks.some((c) => c.type === 'finish')).toBe(false);
  });

  // Scenario: le transport porte les images (images.sdd) — le texte et les
  // parties `file` du dernier message utilisateur partent ensemble : `file`
  // devient `{ mediaType, data }`, le base64 NU (préfixe `data:` retiré).
  it('le transport porte les images', async () => {
    const sent: Array<[string, string, unknown]> = [];
    const port: LymailleChatPort = {
      sendMessage: async (id, text, images) => {
        sent.push([id, text, images]);
      },
      cancel: async () => {},
      openEvents: () => Promise.resolve(itemsOf()),
    };

    const withImage: UIMessage = {
      id: 'm2',
      role: 'user',
      parts: [
        { type: 'text', text: 'regarde' },
        {
          type: 'file',
          mediaType: 'image/png',
          url: 'data:image/png;base64,iVBORw0KGgo=',
          filename: 'capture.png',
        },
      ],
    } as UIMessage;

    const transport = lymailleTransport(port, 's1');
    const stream = await transport.sendMessages({ ...sendOptions(), messages: [withImage] });
    await drain(stream);

    expect(sent).toEqual([
      ['s1', 'regarde', [{ mediaType: 'image/png', data: 'iVBORw0KGgo=' }]],
    ]);
  });
});

function textOf(chunks: UIMessageChunk[]): string {
  return chunks
    .filter((c): c is Extract<UIMessageChunk, { type: 'text-delta' }> => c.type === 'text-delta')
    .map((c) => c.delta)
    .join('');
}