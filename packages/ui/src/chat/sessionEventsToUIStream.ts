import type { UIMessageChunk } from 'ai';
import type { lymaille } from '@vanyline/protocol';

/** Un élément du flux d'événements de session : un événement de session, une
 *  rupture d'abonnement (`lagged`, des événements ont été perdus) ou une panne
 *  de lecture (`failed`, signalée par le serveur). Contrat :
 *  `lymailleTransport.sdd`, `frontend/src/api/lymailleClient.sdd`. */
export type SessionStreamItem =
  | { event: lymaille.SessionEvent }
  | { lagged: number }
  | { failed: true };

/** Enveloppe d'un événement d'hôte, transmise telle quelle à l'hôte de l'écran. */
export interface HostEventNotice {
  kind: string;
  payload: unknown;
}

export interface SessionEventsToUIStreamOptions {
  /** Reçoit les événements d'hôte tels quels (`{ kind, payload }`) et le
   *  `todo_changed` pour le panneau des tâches. */
  onHostEvent?: (host: HostEventNotice) => void;
  /** Annulation de l'appelant : le flux se ferme sans morceau d'erreur et le
   *  texte déjà reçu reste dans le message. */
  abortSignal?: AbortSignal;
  /** Appelé à la fermeture du flux, quelle qu'en soit la cause (fin de tour,
   *  annulation, erreur) : l'appelant abandonne l'abonnement et ferme la
   *  connexion HTTP — le serveur ne clôt pas le flux de lui-même
   *  (`lymailleTransport.sdd`). */
  onClose?: () => void;
}

/** Une fonction MCP appelée pendant un script (complète sa ligne). */
interface ScriptCall {
  role: string;
  function: string;
  status: string;
  duration_ms: number;
}

function notice(text: string, extra?: Record<string, unknown>): UIMessageChunk {
  return {
    type: 'data-notice',
    id: crypto.randomUUID(),
    data: extra === undefined ? { text } : { text, ...extra },
  };
}

/** Texte fixe du `TurnEnded` d'échec d'assemblage de miryad-core (sans code :
 *  sebt3/miryad-core#124 — le détail de l'erreur ne sort pas du serveur). */
const ASSEMBLY_FAILED_TEXT = 'session assembly failed';

/** Message lisible d'un tour en échec : l'échec d'assemblage dit que la session
 *  n'a pas pu être préparée et invite à vérifier le profil de modèle par défaut ;
 *  tout autre échec reste générique. Le `response` du serveur n'est jamais
 *  affiché comme réponse d'un tour en échec. */
function failedTurnMessage(response: string): string {
  if (response === ASSEMBLY_FAILED_TEXT) {
    return 'La session n\'a pas pu être préparée. Vérifiez le profil de modèle par défaut dans la configuration.';
  }
  return 'Le tour a échoué.';
}

/** Traduit le flux d'événements de session en morceaux `UIMessageChunk` pour
 *  `ChatSession` : `turn_started` ouvre le message, les `text_delta` alimentent
 *  la partie texte, le premier `turn_ended` le clôture (`response` complet fait
 *  foi si aucun fragment n'est arrivé). Tout autre événement devient une partie
 *  repliée (`data-script`, `data-notice`, …) ou un événement d'hôte.
 *  Total : toute séquence, même inattendue, laisse un flux valide et clos. */
export function sessionEventsToUIStream(
  items: AsyncIterable<SessionStreamItem>,
  options: SessionEventsToUIStreamOptions = {},
): ReadableStream<UIMessageChunk> {
  const iterator = items[Symbol.asyncIterator]();
  let closed = false;
  let started = false;
  let textId: string | null = null;
  /** Appels MCP reçus depuis le dernier `script` : les `mcp_call` précèdent le
   *  script qui les a provoqués, ils sont joints à la prochaine partie
   *  `data-script` (ou vidés en fin de tour, sans résultat). */
  const pendingCalls: ScriptCall[] = [];

  const enqueue = (ctrl: ReadableStreamDefaultController<UIMessageChunk>, chunk: UIMessageChunk) => {
    if (!closed) ctrl.enqueue(chunk);
  };

  const release = async () => {
    try {
      await iterator.return?.();
    } catch {
      // Itérateur déjà clos ou sans `return` : rien à libérer.
    }
  };

  return new ReadableStream<UIMessageChunk>({
    async start(ctrl) {
      const closeText = () => {
        if (textId) {
          enqueue(ctrl, { type: 'text-end', id: textId });
          textId = null;
        }
      };

      /** Les appels MCP restants (jamais joints à un script) forment une partie
       *  « script » sans résultat. */
      const flushPendingCalls = () => {
        if (pendingCalls.length === 0) return;
        const calls = pendingCalls.splice(0, pendingCalls.length);
        enqueue(ctrl, {
          type: 'data-script',
          id: crypto.randomUUID(),
          data: { agent: '', duration_ms: 0, result: '', truncated: false, error: null, calls },
        });
      };

      const close = () => {
        if (closed) return;
        closed = true;
        closeText();
        try {
          ctrl.close();
        } catch {
          // Déjà fermé (annulation concurrente).
        }
        options.onClose?.();
        void release();
      };

      // Annulation : le flux se ferme sans erreur, le texte reçu reste.
      const signal = options.abortSignal;
      if (signal) {
        if (signal.aborted) {
          close();
          return;
        }
        signal.addEventListener('abort', close, { once: true });
      }

      const handle = (kind: lymaille.SessionEventKind) => {
        switch (kind.type) {
          case 'turn_started':
            if (!started) {
              started = true;
              enqueue(ctrl, { type: 'start' });
            }
            break;
          case 'text_delta':
            if (!textId) {
              textId = crypto.randomUUID();
              enqueue(ctrl, { type: 'text-start', id: textId });
            }
            enqueue(ctrl, { type: 'text-delta', id: textId, delta: kind.text });
            break;
          case 'turn_ended': {
            // Les appels MCP restants (jamais joints à un script) forment une
            // partie « script » sans résultat.
            flushPendingCalls();
            if (kind.outcome === 'failed') {
              // Le texte déjà reçu est closé, puis le message lisible : le
              // `response` du serveur n'est jamais affiché comme réponse, et
              // pas de `finish`.
              closeText();
              enqueue(ctrl, { type: 'error', errorText: failedTurnMessage(kind.response) });
              close();
              break;
            }
            if (!textId && kind.response) {
              // Le `response` complet fait foi si aucun fragment n'est arrivé.
              textId = crypto.randomUUID();
              enqueue(ctrl, { type: 'text-start', id: textId });
              enqueue(ctrl, { type: 'text-delta', id: textId, delta: kind.response });
            }
            closeText();
            enqueue(ctrl, { type: 'finish' });
            close();
            break;
          }
          case 'script': {
            // Une seule partie « script » : le script texte et tous les appels
            // MCP mémorisés depuis le dernier script (les `mcp_call` arrivent
            // avant le script qui les a provoqués).
            const calls = pendingCalls.splice(0, pendingCalls.length);
            enqueue(ctrl, {
              type: 'data-script',
              id: crypto.randomUUID(),
              data: {
                agent: kind.agent,
                duration_ms: kind.duration_ms,
                result: kind.result,
                truncated: kind.truncated,
                error: kind.error,
                calls,
              },
            });
            break;
          }
          case 'mcp_call':
            // Retenu : joint à la partie « script » du prochain `script`, ou
            // vidé en fin de tour sans résultat.
            pendingCalls.push({
              role: kind.role,
              function: kind.function,
              status: kind.status,
              duration_ms: kind.duration_ms,
            });
            break;
          case 'inference_retry':
            enqueue(ctrl, notice(`Rejeu de l'inférence (tentative ${kind.attempt}).`));
            break;
          case 'mcp_reconnect':
            enqueue(ctrl, notice(`Reconnexion au serveur MCP ${kind.role} (tentative ${kind.attempt}).`));
            break;
          case 'overrun':
            enqueue(ctrl, notice(`Le tour dépasse sa durée (${kind.elapsed_ms} ms écoulées).`));
            break;
          case 'empty_response':
            enqueue(
              ctrl,
              notice(kind.will_retry ? 'Réponse vide du modèle — relance.' : 'Réponse vide du modèle.'),
            );
            break;
          case 'response_truncated':
            enqueue(ctrl, notice('Réponse tronquée.'));
            break;
          case 'turn_lease_lost':
            enqueue(ctrl, notice('Tour abandonné.'));
            break;
          case 'run_interrupted':
            enqueue(ctrl, notice('Un sous-agent a été interrompu.'));
            break;
          case 'token_usage':
            enqueue(ctrl, {
              type: 'data-token_usage',
              id: crypto.randomUUID(),
              data: { prompt: kind.prompt, completion: kind.completion },
            });
            break;
          case 'title_changed':
            enqueue(ctrl, {
              type: 'data-title_changed',
              id: crypto.randomUUID(),
              data: { title: kind.title },
            });
            break;
          case 'todo_changed':
            options.onHostEvent?.({ kind: 'todo_changed', payload: undefined });
            break;
          case 'host':
            options.onHostEvent?.({ kind: kind.kind, payload: kind.payload });
            break;
          case 'tool_call_summary':
            enqueue(ctrl, {
              type: 'data-tool_call_summary',
              id: crypto.randomUUID(),
              data: { tool: kind.tool, call_id: kind.call_id, has_result: kind.has_result },
            });
            break;
          default:
            // `user_message` (déjà affiché), `other`, `auto_turn_started`,
            // `watcher_disarmed`, `run_ended`, `review_requested` et toute autre
            // variante : ignorée sans erreur.
            break;
        }
      };

      for (;;) {
        if (closed) return;
        let result: IteratorResult<SessionStreamItem>;
        try {
          result = await iterator.next();
        } catch (err) {
          if (signal?.aborted) {
            close();
            return;
          }
          // Erreur de transport (SSE coupé, HTTP ≥ 400) : morceau lisible,
          // le flux se ferme proprement.
          const detail = err instanceof Error && err.message ? err.message : 'erreur inconnue';
          enqueue(ctrl, { type: 'error', errorText: `Flux interrompu : ${detail}` });
          close();
          return;
        }
        if (result.done) {
          close();
          return;
        }
        const item = result.value;
        if ('lagged' in item) {
          enqueue(ctrl, notice(`Des événements ont été perdus (${item.lagged}).`, { missed: item.lagged }));
          continue;
        }
        if ('failed' in item) {
          enqueue(ctrl, notice('Le flux a signalé une erreur de lecture.'));
          continue;
        }
        handle(item.event.kind);
      }
    },
    cancel() {
      if (closed) return;
      closed = true;
      options.onClose?.();
      void release();
    },
  });
}