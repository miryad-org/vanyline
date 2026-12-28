import type { lymaille } from '@vanyline/protocol';
import type { SessionStreamItem } from '@vanyline/ui';
import type { ApiClient } from './client';

/** Préfixe des routes de conversation lymaille, montées par `app` sous
 *  `/api/v1/lymaille` (préfixe FIGÉ par miryad-core — `app/src/sessions/mod.rs`). */
const CONVERSATIONS = '/api/v1/lymaille/conversations';

/** Erreur normalisée depuis le corps d'erreur de miryad-core : texte brut
 *  `MRD-*` (la plupart des variantes, rendu tel quel) ou JSON `{"code","message"}`
 *  (erreurs applicatives). Le message est rendu VERBATIM (corps de l'API, jamais
 *  une trace interne inventée) ; le code `MRD-*` est extrait pour un usage programmatique.
 *  Contrat : `lymailleClient.sdd`. */
export class LymailleError extends Error {
  status: number;
  code: string | undefined;

  constructor(status: number, code: string | undefined, message: string) {
    super(message);
    this.name = 'LymailleError';
    this.status = status;
    this.code = code;
  }
}

/** Filtres de `listConversations` (query string de `GET /conversations`). */
export interface ConversationFilter {
  agent?: string;
  kind?: 'work' | 'config';
  limit?: number;
}

/** Client REST des conversations lymaille. Contrat : `lymailleClient.sdd`. */
export interface LymailleClient {
  /** Ouvre une session sur un contexte (`agent` omis s'il n'est pas donné). */
  createConversation(context: string, agent?: string): Promise<lymaille.SessionBody>;
  /** Résumés des sessions de l'appelante, lus dans `items`. */
  listConversations(filter?: ConversationFilter): Promise<lymaille.SessionItem[]>;
  /** Lance le tour sans l'attendre (`202`) ; `409` si un tour est déjà actif.
   *  `images` : images jointes au message (base64 nu, `images.sdd`) — le
   *  corps porte alors `images: [{ mediaType, data }]`, champ absent sans
   *  image. */
  sendMessage(
    id: string,
    text: string,
    images?: readonly { mediaType: string; data: string }[],
  ): Promise<void>;
  /** L'état persisté rendu sous les types du flux. `scripts` vrai : le serveur
   *  ajoute après chaque résumé d'appel `rhai_pad` l'événement `script` (source
   *  et résultat expurgés — miryad-core 0.7.0, #144) ; sinon aucune query. */
  history(id: string, options?: { scripts?: boolean }): Promise<lymaille.HistoryBody>;
  /** Annulation coopérative du tour actif. */
  cancel(id: string): Promise<lymaille.CancelledBody>;
  /** Reprise de l'état persisté avec les avis de provenance. */
  resume(id: string): Promise<lymaille.ResumeBody>;
  /** Ferme la session (`DELETE`). */
  close(id: string): Promise<void>;
  /** Flux d'événements SSE : la requête part dès l'appel ; la promesse se résout
   *  à la réception de la réponse HTTP (l'abonnement est alors actif — avant
   *  l'envoi côté appelant) et rejette si le serveur refuse (`LymailleError`).
   *  Abandonner `signal` ou fermer l'itérateur ferme la connexion (lecteur
   *  annulé). Un nom d'événement SSE est le discriminant `type` du `SessionEvent` ;
   *  `lagged` porte `{"missed": n}` ; `error` une panne de sérialisation serveur ;
   *  les commentaires `: keepalive` sont ignorés. */
  openEvents(id: string, signal?: AbortSignal): Promise<AsyncIterable<SessionStreamItem>>;
}

/** Traduit une réponse non-ok en `LymailleError` (corps brut `MRD-*` rendu verbatim,
 *  code extrait ; JSON `{"code","message"}` utilisé champ par champ). */
async function toLymailleError(response: Response): Promise<LymailleError> {
  const status = response.status;
  const contentType = response.headers.get('content-type') ?? '';

  if (contentType.includes('application/json')) {
    try {
      const json = (await response.json()) as { code?: unknown; message?: unknown };
      const code = typeof json.code === 'string' ? json.code : undefined;
      const message = typeof json.message === 'string' ? json.message : `HTTP ${status}`;
      return new LymailleError(status, code, message);
    } catch {
      return new LymailleError(status, undefined, `HTTP ${status}`);
    }
  }

  let text = '';
  try {
    text = await response.text();
  } catch {
    text = '';
  }
  if (text.trim() === '') {
    return new LymailleError(status, undefined, `HTTP ${status}`);
  }
  const match = text.match(/^(MRD-[A-Z]+-\d+):/);
  return new LymailleError(status, match?.[1], text);
}

/** Séparateur de trames SSE : ligne vide (`\n\n` ou `\r\n\r\n`). */
const FRAME_SEPARATOR = /\r?\n\r?\n/;

/** Décode une trame SSE en élément du flux ; `null` quand la trame ne porte rien
 *  (commentaire `: keepalive`, champ inconnu, charge malformée — le flux continue). */
function parseFrame(raw: string): SessionStreamItem | null {
  let eventName: string | null = null;
  const dataLines: string[] = [];
  for (const line of raw.split('\n')) {
    if (line.startsWith(':')) continue; // commentaire : keepalive
    const colon = line.indexOf(':');
    const field = colon === -1 ? line : line.slice(0, colon);
    let value = colon === -1 ? '' : line.slice(colon + 1);
    if (value.startsWith(' ')) value = value.slice(1);
    if (field === 'event') eventName = value;
    else if (field === 'data') dataLines.push(value);
    // `id:` (curseur du journal), `retry:` et champs inconnus : ignorés.
  }

  // Panne de sérialisation côté serveur : le flux continue, l'appelant décide.
  if (eventName === 'error') return { failed: true };
  if (dataLines.length === 0) return null;
  const data = dataLines.join('\n');

  if (eventName === 'lagged') {
    try {
      const parsed = JSON.parse(data) as { missed?: unknown };
      if (typeof parsed.missed === 'number') return { lagged: parsed.missed };
    } catch {
      // Charge malformée : trame ignorée, le flux continue.
    }
    return null;
  }

  try {
    return { event: JSON.parse(data) as lymaille.SessionEvent };
  } catch {
    return null;
  }
}

/** Itérateur du flux SSE d'une réponse déjà reçue. Objet itérateur personnalisé
 *  (non un générateur async) : `return()` annule le lecteur immédiatement — un
 *  générateur bloqué dans une lecture ne peut pas traiter la fermeture, et
 *  `return()` pendrait sans fin. Contrat : `lymailleClient.sdd` (fermer
 *  l'itérateur ferme la connexion). L'annulation (`signal`) ferme le lecteur :
 *  l'itération se termine sans erreur ; une panne de lecture se propage. */
function sseIterator(
  response: Response,
  signal: AbortSignal | undefined,
): AsyncIterable<SessionStreamItem> {
  const reader = response.body?.getReader();
  const decoder = new TextDecoder();
  let buffer = '';
  let finished = reader === undefined;

  /** Annule le lecteur : ferme la connexion, l'itération se termine sans erreur. */
  const stop = () => {
    if (finished) return;
    finished = true;
    void reader?.cancel().catch(() => {
      // Lecteur déjà clos : rien à libérer.
    });
  };

  const onAbort = () => stop();
  if (signal) {
    if (signal.aborted) onAbort();
    else signal.addEventListener('abort', onAbort, { once: true });
  }

  return {
    [Symbol.asyncIterator]() {
      return {
        async next(): Promise<IteratorResult<SessionStreamItem>> {
          for (;;) {
            if (finished) return { done: true, value: undefined };
            const match = FRAME_SEPARATOR.exec(buffer);
            if (match !== null) {
              const raw = buffer.slice(0, match.index);
              buffer = buffer.slice(match.index + match[0].length);
              const item = parseFrame(raw);
              if (item !== null) return { done: false, value: item };
              continue;
            }
            if (reader === undefined) {
              finished = true;
              return { done: true, value: undefined };
            }
            let result: ReadableStreamReadResult<Uint8Array>;
            try {
              result = await reader.read();
            } catch (err) {
              if (signal?.aborted) return { done: true, value: undefined };
              throw err;
            }
            if (result.done) {
              // Trame résiduelle sans ligne vide finale : flux coupé en plein
              // événement, ignorée.
              finished = true;
              return { done: true, value: undefined };
            }
            buffer += decoder.decode(result.value, { stream: true });
          }
        },
        async return(): Promise<IteratorResult<SessionStreamItem>> {
          if (signal) signal.removeEventListener('abort', onAbort);
          stop();
          return { done: true, value: undefined };
        },
      };
    },
  };
}

/** Client REST des conversations lymaille au-dessus d'un `ApiClient` (session par
 *  cookie, en-têtes communs). Aucun `fetch` direct, aucune logique de présentation,
 *  rien n'est journalisé du contenu des messages. Contrat : `lymailleClient.sdd`. */
export function createLymailleClient(client: ApiClient): LymailleClient {
  async function request<T>(
    path: string,
    init?: { method?: string; body?: unknown },
  ): Promise<T> {
    let response: Response;
    try {
      response = await client.open(path, init);
    } catch (err) {
      if (err instanceof Error && err.name === 'AbortError') throw err;
      throw new LymailleError(0, undefined, `Network error: ${path}`);
    }
    if (!response.ok) {
      throw await toLymailleError(response);
    }
    if (response.status === 204) return undefined as T;
    // Corps vide (ex. `202` sans corps) → `undefined` ; sinon JSON.
    const text = await response.text();
    if (text.trim() === '') return undefined as T;
    try {
      return JSON.parse(text) as T;
    } catch {
      throw new LymailleError(response.status, undefined, `HTTP ${response.status}`);
    }
  }

  return {
    createConversation(context, agent) {
      const body = agent === undefined ? { context } : { context, agent };
      return request<lymaille.SessionBody>(CONVERSATIONS, { method: 'POST', body });
    },

    listConversations(filter) {
      const params = new URLSearchParams();
      if (filter?.agent !== undefined) params.set('agent', filter.agent);
      if (filter?.kind !== undefined) params.set('kind', filter.kind);
      if (filter?.limit !== undefined) params.set('limit', String(filter.limit));
      const query = params.toString();
      return request<lymaille.ListBody>(query ? `${CONVERSATIONS}?${query}` : CONVERSATIONS).then(
        (body) => body.items,
      );
    },

    sendMessage(id, text, images) {
      // `images` jointes : le corps porte `{ text, images }` (base64 nu,
      // `images.sdd`) ; sans image, le champ `images` est ABSENT du corps.
      const body =
        images === undefined || images.length === 0
          ? { text }
          : { text, images: images.map(({ mediaType, data }) => ({ mediaType, data })) };
      return request<void>(`${CONVERSATIONS}/${encodeURIComponent(id)}/messages`, {
        method: 'POST',
        body,
      });
    },

    history(id, options) {
      // `scripts` vrai : le serveur ajoute les événements `script` (expurgés)
      // après chaque résumé d'appel `rhai_pad` (miryad-core 0.7.0, #144).
      const query = options?.scripts ? '?scripts=true' : '';
      return request<lymaille.HistoryBody>(
        `${CONVERSATIONS}/${encodeURIComponent(id)}/history${query}`,
      );
    },

    cancel(id) {
      return request<lymaille.CancelledBody>(`${CONVERSATIONS}/${encodeURIComponent(id)}/cancel`, {
        method: 'POST',
      });
    },

    resume(id) {
      return request<lymaille.ResumeBody>(`${CONVERSATIONS}/${encodeURIComponent(id)}/resume`, {
        method: 'POST',
      });
    },

    close(id) {
      return request<void>(`${CONVERSATIONS}/${encodeURIComponent(id)}`, { method: 'DELETE' });
    },

    openEvents(id, signal) {
      // La requête part dès l'appel : l'abonnement est actif avant l'envoi.
      const opened = client.open(`${CONVERSATIONS}/${encodeURIComponent(id)}/events`, { signal });
      // La promesse se résout à la réception de la réponse HTTP ; un refus se
      // propage en `LymailleError` (corps lu pour le code et le message).
      const stream = opened.then(async (response) => {
        if (!response.ok) {
          throw await toLymailleError(response);
        }
        return sseIterator(response, signal);
      });
      // Garde contre le rejet non géré si l'appelant abandonne la promesse
      // (abonnement abandonné avant ouverture) ; l'appelant qui l'attend reçoit
      // quand même le rejet.
      stream.catch(() => {});
      return stream;
    },
  };
}