import type { UIMessage, UIMessageChunk } from 'ai';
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

/** Les données d'une partie « script » : fonctions MCP appelées, durée,
 *  résultat ou erreur, troncature, ET le source du script exécuté (masqué par
 *  l'amont — `lymailleTransport.sdd`). Alias (et non interface) : assignable
 *  aux `Record<string, unknown>` des parties `data-*`. */
type ScriptData = {
  agent: string;
  script: string;
  script_truncated: boolean;
  duration_ms: number;
  result: string;
  truncated: boolean;
  error: string | null;
  calls: ScriptCall[];
  /** Le script a tourné dans une inspection (tâche 0.2.0, miryad-core 0.13.0) :
   *  la clé n'est portée QUE par un événement `script` avec `inspection: true`
   *  — un script ordinaire ne porte pas la clé (`lymailleTransport.sdd`). */
  inspection?: boolean;
};

/** Une partie visible `data-*` : la forme `{type, id, data}` que l'AI SDK
 *  produit à partir des morceaux du direct (`id` = `crypto.randomUUID()`),
 *  réutilisée à l'identique par la rejoue d'historique
 *  (`historyToAssistantParts`) — un seul constructeur, aucun libellé dupliqué. */
interface DataPart {
  type: `data-${string}`;
  id: string;
  data: Record<string, unknown>;
}

function notice(text: string, extra?: Record<string, unknown>): DataPart {
  return {
    type: 'data-notice',
    id: crypto.randomUUID(),
    data: extra === undefined ? { text } : { text, ...extra },
  };
}

/** La partie « script » : une seule, joignant le script et les appels MCP
 *  mémorisés depuis le dernier script. */
function scriptPart(data: ScriptData): DataPart {
  return { type: 'data-script', id: crypto.randomUUID(), data };
}

/** Les appels MCP restants (jamais joints à un script) forment une partie
 *  « script » sans résultat — sans source : journal sans script exécuté. */
function resultlessScriptPart(calls: ScriptCall[]): DataPart {
  return scriptPart({
    agent: '',
    script: '',
    script_truncated: false,
    duration_ms: 0,
    result: '',
    truncated: false,
    error: null,
    calls,
  });
}

/** La ligne de résumé d'un appel d'outil, repliée. */
function toolCallSummaryPart(
  kind: Extract<lymaille.SessionEventKind, { type: 'tool_call_summary' }>,
): DataPart {
  return {
    type: 'data-tool_call_summary',
    id: crypto.randomUUID(),
    data: { tool: kind.tool, call_id: kind.call_id, has_result: kind.has_result },
  };
}

/** L'état d'une carte de sous-agent (`data-subagent`, miryad-core 0.13.0) :
 *  `running` tant que le run n'a pas terminé, puis le résultat du run
 *  (`valid`, `failed`, `cancelled`), `interrupted`, ou `detached` — le tour a
 *  fini sans que le run n'ait terminé : le flux ne le dira plus, la carte
 *  n'affirme pas qu'il tourne encore (`lymailleTransport.sdd`). */
type SubagentState = 'running' | 'detached' | lymaille.SessionOutcome | 'interrupted';

/** Un run ouvert dans le flux (ou l'historique) : ce qu'il faut pour clore sa
 *  carte. `part` est la carte poussée à `subagent_started` — la clôture met
 *  ses données à jour EN PLACE (relecture) ; au direct, le morceau de clôture
 *  réutilise son `id` : le SDK fusionne les morceaux `data-*` par id, une
 *  SEULE partie par run. */
interface OpenRun {
  session: string;
  agent: string;
  startedAt: string;
  part: DataPart;
}

/** Durée écoulée d'un run entre les instants de ses événements, en ms ; `null`
 *  si un instant est illisible (jamais de durée inventée). */
function runDurationMs(startedAt: string, endedAt: string): number | null {
  const start = Date.parse(startedAt);
  const end = Date.parse(endedAt);
  if (!Number.isFinite(start) || !Number.isFinite(end)) return null;
  return end - start;
}

/** La carte d'un run qui vient d'être lancé : `running`, sans durée. L'`id`
 *  est réutilisé par la clôture (`run_ended`, `run_interrupted`). */
function subagentCardPart(run: string, session: string, agent: string): DataPart {
  return {
    type: 'data-subagent',
    id: crypto.randomUUID(),
    data: { run, session, agent, state: 'running', durationMs: null },
  };
}

/** Les données de clôture d'une carte de sous-agent : même run, session et
 *  agent que l'ouverture, état final et durée écoulée. */
function subagentCloseData(
  run: string,
  open: OpenRun,
  state: SubagentState,
  endedAt: string,
): Record<string, unknown> {
  return {
    run,
    session: open.session,
    agent: open.agent,
    state,
    durationMs: runDurationMs(open.startedAt, endedAt),
  };
}

/** Les données d'une partie « skill » (`chat.sdd`, Scenario 0.1.1) : la forme
 *  réellement exécutée (`list`, `search` ou `load`), ses arguments, son
 *  résultat ou son erreur. Mêmes champs au direct et à la relecture ; les
 *  champs absents de l'événement valent `null` (forme fixe, jamais inventée). */
type SkillData = {
  agent: string;
  form: string;
  query: string | null;
  name: string | null;
  document: string | null;
  result: string | null;
  error: string | null;
};

/** La partie « skill » d'un événement `skill` (miryad-core 0.9.0, #151) :
 *  une seule forme, au direct comme à la relecture (`chat.sdd` — les
 *  Scenarios `recherche de skill` et `chargement de skill`). */
function skillPart(kind: Extract<lymaille.SessionEventKind, { type: 'skill' }>): DataPart {
  const data: SkillData = {
    agent: kind.agent,
    form: kind.form,
    query: kind.query ?? null,
    name: kind.name ?? null,
    document: kind.document ?? null,
    result: kind.result ?? null,
    error: kind.error ?? null,
  };
  return { type: 'data-skill', id: crypto.randomUUID(), data };
}

/** La notice visible d'un kind d'événement, s'il y en a une — libellés
 *  partagés par le direct et la rejoue d'historique (aucun dupliqué). */
function noticeForKind(kind: lymaille.SessionEventKind): DataPart | null {
  switch (kind.type) {
    case 'inference_retry':
      return notice(`Rejeu de l'inférence (tentative ${kind.attempt}).`);
    case 'mcp_reconnect':
      return notice(`Reconnexion au serveur MCP ${kind.role} (tentative ${kind.attempt}).`);
    case 'overrun':
      return notice(`Le tour dépasse sa durée (${kind.elapsed_ms} ms écoulées).`);
    case 'empty_response':
      return notice(kind.will_retry ? 'Réponse vide du modèle — relance.' : 'Réponse vide du modèle.');
    case 'response_truncated':
      return notice('Réponse tronquée.');
    case 'turn_lease_lost':
      return notice('Tour abandonné.');
    case 'run_interrupted':
      return notice('Un sous-agent a été interrompu.');
    case 'context_compacted':
      return notice(`Contexte compacté (${kind.before} → ${kind.after} jetons).`);
    default:
      return null;
  }
}

/** Texte fixe du `TurnEnded` d'échec d'assemblage de miryad-core (sans code :
 *  sebt3/miryad-core#124 — le détail de l'erreur ne sort pas du serveur). */
const ASSEMBLY_FAILED_TEXT = 'session assembly failed';

/** Préfixe des codes d'échec écrits par `app` pour l'utilisateur (validation
 *  alpha.9, 2027-01-02) : le `code` d'un tour en échec qui en dépend porte un
 *  message lisible — il est affiché tel quel (`lymailleTransport.sdd`, Must). */
const EXTERNAL_AGENT_CODE_PREFIX = 'VNL-APP-ACP-';

/** Message lisible d'un tour en échec : l'échec d'assemblage dit que la session
 *  n'a pas pu être préparée et invite à vérifier le profil de modèle par défaut ;
 *  un `code` commençant par `VNL-APP-ACP-` est le texte écrit par `app` pour
 *  l'utilisateur et est affiché tel quel ; tout autre échec reste générique. Le
 *  `response` du serveur n'est jamais affiché comme réponse d'un tour en échec. */
function failedTurnMessage(response: string, code?: string | null): string {
  if (response === ASSEMBLY_FAILED_TEXT) {
    return 'La session n\'a pas pu être préparée. Vérifiez le profil de modèle par défaut dans la configuration.';
  }
  if (typeof code === 'string' && code.startsWith(EXTERNAL_AGENT_CODE_PREFIX)) {
    return code;
  }
  return 'Le tour a échoué.';
}

/** Traduit le flux d'événements de session en morceaux `UIMessageChunk` pour
 *  `ChatSession` : `turn_started` ouvre le message, les `text_delta` alimentent
 *  la plage de texte — close avant tout autre morceau visible, le `text_delta`
 *  suivant ouvre une NOUVELLE partie — et le premier `turn_ended` le clôture
 *  (`response` complet fait foi si AUCUN `text_delta` n'est arrivé, jamais de
 *  doublon). Tout autre événement devient une partie repliée (`data-script`,
 *  `data-notice`, …) ou un événement d'hôte. Un run délégué ouvre sa carte
 *  `data-subagent` (`subagent_started`) ; `run_ended` et `run_interrupted` la
 *  closent — même `id`, le SDK fusionne par id : une SEULE partie par run ; un
 *  run inconnu du flux est ignoré. À la fin d'un tour, les runs encore ouverts
 *  passent à `detached` : le flux ne dira plus s'ils tournent.
 *  Total : toute séquence, même inattendue, laisse un flux valide et clos. */
export function sessionEventsToUIStream(
  items: AsyncIterable<SessionStreamItem>,
  options: SessionEventsToUIStreamOptions = {},
): ReadableStream<UIMessageChunk> {
  const iterator = items[Symbol.asyncIterator]();
  let closed = false;
  let started = false;
  let textId: string | null = null;
  /** Un `text_delta` est arrivé pendant le tour : le repli sur
   *  `turn_ended.response` ne joue pas (jamais de doublon — les fragments ont
   *  déjà formé des parties texte, `lymailleTransport.sdd`). */
  let sawTextDelta = false;
  /** Plage de raisonnement en cours (0.7.0) : `reasoning-start` émis une fois
   *  par tour et par plage consécutive, close avant le premier `text_delta`,
   *  avant tout autre morceau visible et à la fin du tour. */
  let reasoningId: string | null = null;
  /** Instant (`at`) du premier `reasoning_delta` de la plage en cours : la
   *  durée du raisonnement se mesure entre lui et le premier autre morceau du
   *  tour (`lymailleTransport.sdd`, Must « Durée du raisonnement », 0.2.0). */
  let reasoningStartedAt: string | null = null;
  /** Appels MCP reçus depuis le dernier `script` : les `mcp_call` précèdent le
   *  script qui les a provoqués, ils sont joints à la prochaine partie
   *  `data-script` (ou vidés en fin de tour, sans résultat). */
  const pendingCalls: ScriptCall[] = [];
  /** Runs ouverts (`subagent_started` sans clôture) : leur carte est mise à
   *  jour par le morceau de clôture, qui réutilise l'`id` de la carte. */
  const openRuns = new Map<string, OpenRun>();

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

      /** Close la plage de raisonnement en cours, s'il y en a une : avant le
       *  premier `text_delta`, avant tout autre morceau visible et à la fin du
       *  tour (`lymailleTransport.sdd`). Idempotent. La durée mesurée entre le
       *  premier `reasoning_delta` et le premier autre morceau du tour
       *  (`endedAt` : l'instant de l'événement qui referme la plage) est
       *  portée par le morceau `reasoning-end` dans son `providerMetadata` —
       *  l'AI SDK la fusionne dans la partie `reasoning` assemblée par
       *  `useChat`. Sans deux instants lisibles (fermeture sans événement,
       *  instant illisible), la durée est inconnue et omise : jamais inventée
       *  (Must « Durée du raisonnement », 0.2.0). */
      const closeReasoning = (endedAt?: string) => {
        if (!reasoningId) return;
        const durationMs =
          endedAt === undefined || reasoningStartedAt === null
            ? null
            : runDurationMs(reasoningStartedAt, endedAt);
        const end: Extract<UIMessageChunk, { type: 'reasoning-end' }> = {
          type: 'reasoning-end',
          id: reasoningId,
        };
        if (durationMs !== null) {
          end.providerMetadata = { vanyline: { duration_ms: durationMs } };
        }
        enqueue(ctrl, end);
        reasoningId = null;
        reasoningStartedAt = null;
      };

      /** Les appels MCP restants (jamais joints à un script) forment une partie
       *  « script » sans résultat. */
      const flushPendingCalls = () => {
        if (pendingCalls.length === 0) return;
        enqueue(ctrl, resultlessScriptPart(pendingCalls.splice(0, pendingCalls.length)));
      };

      /** Clôture la carte d'un run connu du flux (`run_ended`,
       *  `run_interrupted`) : morceau de mise à jour même `id` — le SDK
       *  fusionne les morceaux `data-*` par id, une SEULE partie. Un run
       *  inconnu du flux est ignoré (aucun morceau). */
      const closeRunCard = (run: string, state: SubagentState, endedAt: string) => {
        const open = openRuns.get(run);
        if (open === undefined) return;
        openRuns.delete(run);
        // Morceau visible : la plage de texte est close avant lui.
        closeText();
        enqueue(ctrl, {
          type: 'data-subagent',
          id: open.part.id,
          data: subagentCloseData(run, open, state, endedAt),
        });
      };

      /** Détache les cartes des runs encore ouverts à la fin d'un tour : le
       *  flux se ferme sans plus les annoncer — la carte passe à `detached`
       *  (sans durée), elle n'affirme pas que le run tourne encore et le flux
       *  ne le dira plus (`lymailleTransport.sdd`, Scenario « un sous-agent
       *  détaché quand le tour finit »). Même `id` : une SEULE partie par
       *  run. */
      const detachOpenRuns = () => {
        for (const [run, open] of openRuns) {
          openRuns.delete(run);
          enqueue(ctrl, {
            type: 'data-subagent',
            id: open.part.id,
            data: { ...open.part.data, state: 'detached', durationMs: null },
          });
        }
      };

      const close = () => {
        if (closed) return;
        closed = true;
        closeReasoning();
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

      const handle = (kind: lymaille.SessionEventKind, at: string) => {
        // La plage de raisonnement est close avant tout autre événement :
        // avant le premier `text_delta`, avant tout autre morceau visible et à
        // la fin du tour — donc une nouvelle plage (ou la fin) referme la
        // plage consécutive en cours. L'instant de l'événement qui referme la
        // plage termine la mesure de sa durée (Must « Durée du raisonnement »,
        // 0.2.0).
        if (kind.type !== 'reasoning_delta') closeReasoning(at);
        switch (kind.type) {
          case 'turn_started':
            if (!started) {
              started = true;
              enqueue(ctrl, { type: 'start' });
            }
            break;
          case 'reasoning_delta':
            // La plage de texte est close avant le bloc de raisonnement
            // (morceau visible `reasoning-start`).
            closeText();
            if (!reasoningId) {
              reasoningId = crypto.randomUUID();
              // Début de la mesure : jusqu'au premier autre morceau du tour.
              reasoningStartedAt = at;
              enqueue(ctrl, { type: 'reasoning-start', id: reasoningId });
            }
            enqueue(ctrl, { type: 'reasoning-delta', id: reasoningId, delta: kind.text });
            break;
          case 'text_delta':
            sawTextDelta = true;
            if (!textId) {
              textId = crypto.randomUUID();
              enqueue(ctrl, { type: 'text-start', id: textId });
            }
            enqueue(ctrl, { type: 'text-delta', id: textId, delta: kind.text });
            break;
          case 'turn_ended': {
            // La plage de texte est close avant tout autre morceau : la partie
            // « script » sans résultat, l'erreur, `finish`.
            closeText();
            // Les appels MCP restants (jamais joints à un script) forment une
            // partie « script » sans résultat.
            flushPendingCalls();
            // Les runs encore ouverts passent à `detached` : le flux se ferme
            // sans plus annoncer leurs runs — la carte n'affirme pas qu'ils
            // tournent encore (`lymailleTransport.sdd`).
            detachOpenRuns();
            if (kind.outcome === 'failed') {
              // Le texte déjà reçu est closé, puis le message lisible : le
              // `response` du serveur n'est jamais affiché comme réponse, et
              // pas de `finish`.
              enqueue(ctrl, { type: 'error', errorText: failedTurnMessage(kind.response, kind.code) });
              close();
              break;
            }
            if (!sawTextDelta && kind.response) {
              // Le `response` complet fait foi si AUCUN `text_delta` n'est
              // arrivé de tout le tour (jamais de doublon).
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
            // Le texte écrit après un script s'affiche après lui : la plage de
            // texte est close avant la partie `data-script`.
            closeText();
            // Une seule partie « script » : le script texte et tous les appels
            // MCP mémorisés depuis le dernier script (les `mcp_call` arrivent
            // avant le script qui les a provoqués).
            const data: ScriptData = {
              agent: kind.agent,
              script: kind.script,
              script_truncated: kind.script_truncated,
              duration_ms: kind.duration_ms,
              result: kind.result,
              truncated: kind.truncated,
              error: kind.error,
              calls: pendingCalls.splice(0, pendingCalls.length),
            };
            // La marque d'inspection (tâche 0.2.0) : la clé n'est portée que
            // par un script qui a tourné dans une inspection — jamais inventée
            // pour un script ordinaire.
            if (kind.inspection === true) data.inspection = true;
            enqueue(ctrl, scriptPart(data));
            break;
          }
          case 'skill': {
            // Appel de l'outil `skill` (miryad-core 0.9.0, #151) : la partie
            // `data-skill` est entre ce qui précède et ce qui suit — la plage
            // de texte est close avant elle (comme pour `script`) ; le
            // `text_delta` suivant ouvre une nouvelle plage.
            closeText();
            enqueue(ctrl, skillPart(kind));
            break;
          }
          case 'subagent_started': {
            // Carte du sous-agent (miryad-core 0.13.0) : morceau visible — la
            // plage de texte est close avant elle ; l'`id` de la carte sera
            // réutilisé par sa clôture (une SEULE partie par run).
            closeText();
            const card = subagentCardPart(kind.run, kind.session, kind.agent);
            openRuns.set(kind.run, {
              session: kind.session,
              agent: kind.agent,
              startedAt: at,
              part: card,
            });
            enqueue(ctrl, card);
            break;
          }
          case 'run_ended':
            // Clôture de la carte du run connu du flux ; un run inconnu est
            // ignoré (aucun morceau).
            closeRunCard(kind.run, kind.outcome, at);
            break;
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
          case 'mcp_reconnect':
          case 'overrun':
          case 'empty_response':
          case 'response_truncated':
          case 'turn_lease_lost':
          case 'context_compacted': {
            // Libellés partagés avec la rejoue d'historique (aucun dupliqué) ;
            // la plage de texte est close avant la partie visible.
            closeText();
            const shared = noticeForKind(kind);
            if (shared !== null) enqueue(ctrl, shared);
            break;
          }
          case 'run_interrupted': {
            // La notice existante est gardée ; la carte d'un run ouvert passe
            // à `interrupted` (même clôture que `run_ended`).
            closeText();
            const shared = noticeForKind(kind);
            if (shared !== null) enqueue(ctrl, shared);
            closeRunCard(kind.run, 'interrupted', at);
            break;
          }
          case 'token_usage':
            closeText();
            enqueue(ctrl, {
              type: 'data-token_usage',
              id: crypto.randomUUID(),
              data: { prompt: kind.prompt, completion: kind.completion },
            });
            break;
          case 'title_changed':
            closeText();
            enqueue(ctrl, {
              type: 'data-title_changed',
              id: crypto.randomUUID(),
              data: { title: kind.title },
            });
            break;
          case 'todo_changed':
            // La liste COMPLÈTE voyage avec l'événement (0.2.0) : elle est
            // transmise à l'hôte telle quelle (`payload`).
            options.onHostEvent?.({ kind: 'todo_changed', payload: kind.items });
            break;
          case 'host':
            options.onHostEvent?.({ kind: kind.kind, payload: kind.payload });
            break;
          case 'tool_call_summary':
            // La plage de texte est close avant la partie visible : le
            // `text_delta` suivant ouvre une NOUVELLE partie.
            closeText();
            enqueue(ctrl, toolCallSummaryPart(kind));
            break;
          case 'turn_stats':
            // Statistiques du tour (0.7.0) : morceau de données TRANSITOIRE
            // portant les champs de l'événement — jamais une partie de
            // message, consommé par `ChatSession` (`chat.sdd`). Les champs
            // optionnels absents valent `null` (forme fixe, jamais inventée —
            // même convention que la partie « skill »).
            enqueue(ctrl, {
              type: 'data-turn_stats',
              id: crypto.randomUUID(),
              data: {
                turn: kind.turn,
                elapsed_ms: kind.elapsed_ms,
                inference_ms: kind.inference_ms,
                tools_ms: kind.tools_ms,
                steps: kind.steps,
                prompt_tokens: kind.prompt_tokens,
                completion_tokens: kind.completion_tokens,
                reasoning_tokens: kind.reasoning_tokens ?? null,
                ttft_ms: kind.ttft_ms,
                mean_ttft_ms: kind.mean_ttft_ms ?? null,
                tokens_per_second_milli: kind.tokens_per_second_milli ?? null,
              },
              transient: true,
            });
            break;
          case 'context_usage':
            // Occupation de la fenêtre de contexte (0.7.0) : idem — morceau
            // transitoire portant les champs de l'événement, consommé par
            // `ChatSession`.
            enqueue(ctrl, {
              type: 'data-context_usage',
              id: crypto.randomUUID(),
              data: { used: kind.used, max: kind.max, estimated: kind.estimated },
              transient: true,
            });
            break;
          default:
            // `user_message` (déjà affiché), `other`, `auto_turn_started`,
            // `watcher_disarmed`, `review_requested` et toute autre variante :
            // ignorée sans erreur.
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
          closeReasoning();
          closeText();
          enqueue(ctrl, notice(`Des événements ont été perdus (${item.lagged}).`, { missed: item.lagged }));
          continue;
        }
        if ('failed' in item) {
          closeReasoning();
          closeText();
          enqueue(ctrl, notice('Le flux a signalé une erreur de lecture.'));
          continue;
        }
        handle(item.event.kind, item.event.at);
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

/** Rejoue les événements d'UN message d'assistant — les événements d'un tour
 *  jusqu'à son `turn_ended` — en parties aux MÊMES formes et MÊMES libellés
 *  que le direct (`lymailleTransport.sdd`) : les `reasoning_delta`
 *  consécutifs forment une partie `reasoning` (terminée), les `text_delta`
 *  forment des parties texte à leur place (textes intermédiaires d'un tour),
 *  `data-script` joint aux `mcp_call` qui le précèdent, `data-skill` (l'événement
 *  `skill` remplace le résumé d'appel `skill` qui le précède, parité avec
 *  `rhai_pad`), `data-notice` (dont `context_compacted`), `data-tool_call_summary`, la carte `data-subagent`
 *  (`subagent_started`, mise à jour en place par `run_ended` /
 *  `run_interrupted` — une SEULE partie par run, un run inconnu ignoré) ; à la
 *  fin d'un tour, les runs encore ouverts passent à `detached` — un
 *  `run_ended` / `run_interrupted` postérieur les clôt via `closeSubagentCards` ;
 *  les appels MCP restants
 *  vidés en partie « script » sans résultat, puis le texte de
 *  `turn_ended.response` — TOUJOURS en dernière partie quand il est non vide,
 *  qu'il y ait eu des `text_delta` ou non (l'historique ne rend le texte FINAL
 *  que dans le `response`) ; un tour en échec devient une notice
 *  lisible, le texte déjà reçu restant dans le message. `user_message` et les
 *  autres événements sont ignorés. Total : toute séquence, même inattendue,
 *  rend un tableau valide et ne lève jamais d'exception. */
export function historyToAssistantParts(events: lymaille.SessionEvent[]): UIMessage['parts'] {
  const parts: UIMessage['parts'] = [];
  /** Appels MCP reçus depuis le dernier `script` : ils précèdent le script qui
   *  les a provoqués, ils sont joints à la prochaine partie `data-script`. */
  const pendingCalls: ScriptCall[] = [];
  /** Runs ouverts (`subagent_started` sans clôture) : leur carte est mise à
   *  jour EN PLACE à la clôture — une SEULE partie, à sa place. */
  const openRuns = new Map<string, OpenRun>();

  /** Clôture la carte d'un run connu de l'historique (`run_ended`,
   *  `run_interrupted`) ; un run inconnu est ignoré (aucune partie). */
  const closeRunCard = (run: string, state: SubagentState, endedAt: string) => {
    const open = openRuns.get(run);
    if (open === undefined) return;
    openRuns.delete(run);
    open.part.data = subagentCloseData(run, open, state, endedAt);
  };

  /** Texte de raisonnement des `reasoning_delta` consécutifs en cours : ils
   *  forment UNE seule partie `reasoning` (terminée), dans l'ordre des
   *  événements (`lymailleTransport.sdd`). */
  let reasoningText: string | null = null;
  /** Durée regroupée de la plage de raisonnement en cours : somme des
   *  `duration_ms` des fragments (miryad-core 0.15.0 les porte dans
   *  l'historique). `null` quand la durée est inconnue — un fragment sans
   *  `duration_ms` lisible (journal ancien) la rend inconnue : jamais de
   *  somme partielle ni de durée inventée (`lymailleTransport.sdd`, Must
   *  « Durée du raisonnement », 0.2.0). */
  let reasoningDurationMs: number | null = null;
  /** Texte des `text_delta` consécutifs en cours : une plage consécutive
   *  forme UNE partie texte ; tout autre événement la ferme — les textes
   *  intermédiaires d'un tour restent à leur place. */
  let textChunk: string | null = null;
  let ended = false;

  /** Vide le raisonnement en cours en une partie `reasoning` terminée — avant
   *  la partie qui suit, dans l'ordre des événements. La durée regroupée,
   *  quand elle est connue, est portée dans le même `providerMetadata` que le
   *  direct (lu par `groupParts` — `lymailleTransport.sdd`, Must « Durée du
   *  raisonnement »). */
  const flushReasoning = () => {
    if (reasoningText === null) return;
    parts.push({
      type: 'reasoning',
      id: crypto.randomUUID(),
      text: reasoningText,
      state: 'done',
      ...(reasoningDurationMs !== null
        ? { providerMetadata: { vanyline: { duration_ms: reasoningDurationMs } } }
        : {}),
    });
    reasoningText = null;
    reasoningDurationMs = null;
  };

  /** Vide la plage de texte en cours en une partie texte — à sa place, dans
   *  l'ordre des événements. */
  const flushText = () => {
    if (textChunk === null) return;
    parts.push({ type: 'text', text: textChunk });
    textChunk = null;
  };

  for (const event of events) {
    const { kind } = event;
    // Un message d'assistant s'arrête à son premier `turn_ended`.
    if (ended) break;
    // Les `reasoning_delta` consécutifs se regroupent ; tout autre événement
    // referme la partie `reasoning` en cours.
    if (kind.type !== 'reasoning_delta') flushReasoning();
    // Tout autre événement referme la plage de texte en cours : les textes
    // intermédiaires restent à leur place (`lymailleTransport.sdd`).
    if (kind.type !== 'text_delta') flushText();
    switch (kind.type) {
      case 'reasoning_delta': {
        const opening = reasoningText === null;
        reasoningText = (reasoningText ?? '') + kind.text;
        // Somme des `duration_ms` des fragments regroupés ; un fragment sans
        // durée lisible rend la durée regroupée inconnue (jamais de somme
        // partielle — Must « Durée du raisonnement », 0.2.0).
        const fragmentMs =
          typeof kind.duration_ms === 'number' && Number.isFinite(kind.duration_ms)
            ? kind.duration_ms
            : null;
        if (opening) {
          reasoningDurationMs = fragmentMs;
        } else if (reasoningDurationMs !== null) {
          reasoningDurationMs = fragmentMs === null ? null : reasoningDurationMs + fragmentMs;
        }
        break;
      }
      case 'text_delta':
        textChunk = (textChunk ?? '') + kind.text;
        break;
      case 'mcp_call':
        // Retenu : joint à la partie « script » du prochain `script`, ou vidé
        // en fin de tour sans résultat.
        pendingCalls.push({
          role: kind.role,
          function: kind.function,
          status: kind.status,
          duration_ms: kind.duration_ms,
        });
        break;
      case 'script': {
        // La relecture annonce chaque `rhai_pad` par un résumé sans détail, que
        // son `script` remplace (`lymailleTransport.sdd`).
        const last = parts.at(-1) as { type?: string; data?: { tool?: unknown } } | undefined;
        if (last?.type === 'data-tool_call_summary' && last.data?.tool === 'rhai_pad') parts.pop();
        const data: ScriptData = {
          agent: kind.agent,
          script: kind.script,
          script_truncated: kind.script_truncated,
          duration_ms: kind.duration_ms,
          result: kind.result,
          truncated: kind.truncated,
          error: kind.error,
          calls: pendingCalls.splice(0, pendingCalls.length),
        };
        // La marque d'inspection (tâche 0.2.0) : la clé n'est portée que par
        // un script qui a tourné dans une inspection — jamais inventée pour un
        // script ordinaire.
        if (kind.inspection === true) data.inspection = true;
        parts.push(scriptPart(data));
        break;
      }
      case 'skill': {
        // La relecture annonce chaque appel `skill` par un résumé sans détail,
        // que l'événement `skill` reconstruit remplace (parité avec `rhai_pad`,
        // `chat.sdd` — Scenario `recherche de skill`) ; un résumé sans événement
        // `skill` derrière (état antérieur) reste visible : rien n'est masqué.
        const last = parts.at(-1) as { type?: string; data?: { tool?: unknown } } | undefined;
        if (last?.type === 'data-tool_call_summary' && last.data?.tool === 'skill') parts.pop();
        parts.push(skillPart(kind));
        break;
      }
      case 'subagent_started': {
        // Carte du sous-agent, à la place de l'événement ; la clôture la met
        // à jour EN PLACE (même objet poussé dans `parts`).
        const card = subagentCardPart(kind.run, kind.session, kind.agent);
        openRuns.set(kind.run, {
          session: kind.session,
          agent: kind.agent,
          startedAt: event.at,
          part: card,
        });
        parts.push(card);
        break;
      }
      case 'run_ended':
        // Clôture de la carte du run connu de l'historique ; un run inconnu
        // est ignoré (aucune partie).
        closeRunCard(kind.run, kind.outcome, event.at);
        break;
      case 'run_interrupted': {
        // La notice existante (mêmes libellés que le direct) ; la carte d'un
        // run ouvert passe à `interrupted`, mise à jour en place.
        const shared = noticeForKind(kind);
        if (shared !== null) parts.push(shared);
        closeRunCard(kind.run, 'interrupted', event.at);
        break;
      }
      case 'tool_call_summary':
        parts.push(toolCallSummaryPart(kind));
        break;
      case 'turn_ended': {
        ended = true;
        // Les runs encore ouverts : leur carte passe à `detached`, mise à jour
        // EN PLACE — le flux ne dira plus s'ils tournent. Un `run_ended` /
        // `run_interrupted` postérieur (tour suivant) mettra la carte à jour
        // via `closeSubagentCards` (`lymailleTransport.sdd`).
        for (const open of openRuns.values()) {
          open.part.data = { ...open.part.data, state: 'detached', durationMs: null };
        }
        openRuns.clear();
        // Les appels MCP restants (jamais joints à un script) forment une
        // partie « script » sans résultat, avant le texte.
        if (pendingCalls.length > 0) {
          parts.push(resultlessScriptPart(pendingCalls.splice(0, pendingCalls.length)));
        }
        if (kind.outcome === 'failed') {
          // Le même message lisible que le direct ; le `response` du serveur
          // n'est jamais affiché comme réponse d'un tour en échec. Le texte
          // déjà reçu (plage flushée ci-dessus) reste dans le message.
          parts.push(notice(failedTurnMessage(kind.response, kind.code)));
        } else if (kind.response) {
          // L'historique ne rend le texte FINAL que dans le `response` (les
          // `text_delta` ne portent que les textes intermédiaires) : il est
          // TOUJOURS ajouté en dernière partie quand il est non vide, qu'il y
          // ait eu des `text_delta` ou non (`lymailleTransport.sdd`).
          parts.push({ type: 'text', text: kind.response });
        }
        break;
      }
      default: {
        // Notices aux mêmes libellés que le direct ; tout le reste
        // (`user_message` déjà affiché, `token_usage`, `host`, …) ignoré sans
        // erreur.
        const shared = noticeForKind(kind);
        if (shared !== null) parts.push(shared);
        break;
      }
    }
  }

  // Total : sans `turn_ended`, le raisonnement en cours forme quand même sa
  // partie, le texte intermédiaire en cours sa partie texte, puis les appels
  // restants une partie « script » sans résultat.
  flushReasoning();
  flushText();
  if (pendingCalls.length > 0) {
    parts.push(resultlessScriptPart(pendingCalls.splice(0, pendingCalls.length)));
  }

  return parts;
}
/** Clôture les cartes de sous-agent sur les messages d'un historique
 *  (`lymailleTransport.sdd`, Scenario « un sous-agent détaché quand le tour
 *  finit ») : chaque événement `run_ended` / `run_interrupted` met à jour EN
 *  PLACE la carte de son run — QUEL QUE SOIT le tour où il arrive — avec son
 *  état final et la durée écoulée depuis le `subagent_started` du run. Un run
 *  sans `subagent_started` dans les événements (inconnu), ou sans carte dans
 *  les messages, est ignoré. Total : ne lève jamais d'exception. */
export function closeSubagentCards(
  messages: UIMessage[],
  events: lymaille.SessionEvent[],
): void {
  /** Instant de lancement de chaque run annoncé par un `subagent_started`. */
  const startedAt = new Map<string, string>();
  for (const event of events) {
    if (event.kind.type === 'subagent_started') {
      startedAt.set(event.kind.run, event.at);
    }
  }
  for (const event of events) {
    const kind = event.kind;
    if (kind.type !== 'run_ended' && kind.type !== 'run_interrupted') continue;
    const start = startedAt.get(kind.run);
    // Run inconnu du flux : ignoré (aucune carte, aucune durée inventée).
    if (start === undefined) continue;
    const state: SubagentState = kind.type === 'run_ended' ? kind.outcome : 'interrupted';
    const durationMs = runDurationMs(start, event.at);
    for (const message of messages) {
      for (const part of message.parts) {
        // Vue lâche : seules les parties `data-subagent` portant ce run sont
        // mises à jour ; le reste du message est intact.
        const loose = part as unknown as { type?: string; data?: Record<string, unknown> };
        if (loose.type !== 'data-subagent') continue;
        if (loose.data?.run !== kind.run) continue;
        loose.data = { ...loose.data, state, durationMs };
      }
    }
  }
}
