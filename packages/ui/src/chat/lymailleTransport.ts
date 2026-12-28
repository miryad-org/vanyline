import type { ChatTransport, UIMessage, UIMessageChunk } from 'ai';
import {
  sessionEventsToUIStream,
  type HostEventNotice,
  type SessionStreamItem,
} from './sessionEventsToUIStream';

/** Image passée au port avec le message (`images.sdd`) : type MIME et
 *  contenu en base64 NU — le préfixe `data:` est retiré à l'extraction de
 *  la partie `file` du message utilisateur. */
export interface LymailleImage {
  /** Type MIME de l'image (`image/png`, `image/jpeg`, `image/webp`). */
  mediaType: string;
  /** Contenu en base64, SANS préfixe `data:`. */
  data: string;
}

/** Port REST de la conversation lymaille, injecté par l'écran embarquant
 *  (implémenté par `frontend/src/api/lymailleClient.sdd`) — agnostique du
 *  backend : aucun `fetch` direct ici. */
export interface LymailleChatPort {
  /** Envoie le message de l'utilisateur (réponse `202`, le tour n'est pas
   *  attendu) ; rejette sur refus (`409` tour déjà actif, `4xx`/`5xx`).
   *  `images` : les images jointes du message (base64 nu), omises sans
   *  image (`images.sdd`). */
  sendMessage(id: string, text: string, images?: readonly LymailleImage[]): Promise<void>;
  /** Annulation coopérative du tour actif. */
  cancel(id: string): Promise<unknown>;
  /** Ouvre le flux d'événements de session : la promesse se résout quand
   *  l'abonnement est actif (réponse HTTP reçue) et rend l'itérateur des
   *  événements ; elle rejette si l'ouverture est refusée. Le `signal` dado
   *  abandonne l'abonnement (le serveur ne clôture jamais le flux de lui-même). */
  openEvents(id: string, signal: AbortSignal): Promise<AsyncIterable<SessionStreamItem>>;
}

export interface LymailleTransportOptions {
  /** Reçoit les événements d'hôte du flux (`{ kind, payload }`) tels quels. */
  onHostEvent?: (host: HostEventNotice) => void;
}

/** Parties `file` d'un message utilisateur converties pour l'envoi
 *  (`images.sdd`) : chaque URL `data:` devient `{ mediaType, data }` avec le
 *  base64 NU (préfixe `data:` jusqu'à la première virgule retiré). Toute
 *  autre partie — et toute URL qui n'est pas `data:` — est ignorée. */
function fileImages(parts: UIMessage['parts']): LymailleImage[] {
  const images: LymailleImage[] = [];
  for (const part of parts) {
    if (part.type !== 'file') continue;
    if (!part.url.startsWith('data:')) continue;
    const comma = part.url.indexOf(',');
    if (comma === -1) continue;
    images.push({ mediaType: part.mediaType, data: part.url.slice(comma + 1) });
  }
  return images;
}

/** Dernier message utilisateur envoyé : son texte (parties `text` jointes)
 *  et ses images jointes (parties `file`, base64 nu — `images.sdd`). Le
 *  premier message utilisateur parcouru en partant de la fin doit porter un
 *  texte non vide (le texte est obligatoire à la saisie). */
function lastUserSend(messages: UIMessage[]): { text: string; images: LymailleImage[] } {
  for (let i = messages.length - 1; i >= 0; i -= 1) {
    const message = messages[i];
    if (message.role !== 'user') continue;
    const text = message.parts
      .filter((part): part is { type: 'text'; text: string } => part.type === 'text')
      .map((part) => part.text)
      .join('');
    if (text) return { text, images: fileImages(message.parts) };
  }
  return { text: '', images: [] };
}

function errorStream(text: string): ReadableStream<UIMessageChunk> {
  return new ReadableStream<UIMessageChunk>({
    start(ctrl) {
      ctrl.enqueue({ type: 'error', errorText: text });
      ctrl.close();
    },
  });
}

/** Flux vide déjà clos, sans erreur : l'appelant a annulé pendant l'ouverture. */
function emptyStream(): ReadableStream<UIMessageChunk> {
  return new ReadableStream<UIMessageChunk>({
    start(ctrl) {
      ctrl.close();
    },
  });
}

/** Adaptateur du port `ChatTransport` de l'AI SDK pour une session lymaille :
 *  `sendMessages` ouvre le flux d'événements, PUIS envoie le dernier message
 *  utilisateur (pas de reprise de flux : un événement émis hors abonnement est
 *  perdu — d'où l'ordre), et rend `sessionEventsToUIStream`. Une annulation
 *  (`abort`) appelle `port.cancel(id)` puis ferme le flux sans erreur. */
export function lymailleTransport(
  port: LymailleChatPort,
  sessionId: string,
  options: LymailleTransportOptions = {},
): ChatTransport<UIMessage> {
  return {
    async sendMessages(request) {
      const controller = new AbortController();
      const outer = request.abortSignal;
      let cancelling = false;
      const onOuterAbort = () => {
        if (cancelling) return;
        cancelling = true;
        void port.cancel(sessionId).catch(() => {
          // L'annulation déjà faite côté serveur n'est pas une erreur à signaler.
        });
        controller.abort();
      };
      if (outer) {
        if (outer.aborted) onOuterAbort();
        else outer.addEventListener('abort', onOuterAbort, { once: true });
      }

      // Ordre imposé : s'abonner (attente de la réponse HTTP — l'abonnement
      // n'est actif qu'à sa résolution), puis envoyer.
      let items: AsyncIterable<SessionStreamItem>;
      try {
        items = await port.openEvents(sessionId, controller.signal);
      } catch (err) {
        // Ouverture refusée : abonnement abandonné. Si l'appelant a annulé
        // pendant l'ouverture, le flux se ferme sans erreur ; sinon un morceau
        // d'erreur lisible.
        controller.abort();
        if (outer?.aborted) return emptyStream();
        const detail = err instanceof Error && err.message ? err.message : 'erreur inconnue';
        return errorStream(`L'ouverture du flux a échoué : ${detail}`);
      }

      try {
        const { text, images } = lastUserSend(request.messages);
        // Sans image, le port est appelé sans le troisième argument
        // (`images?` — le client REST omet alors le champ du corps).
        await port.sendMessage(sessionId, text, images.length > 0 ? images : undefined);
      } catch (err) {
        // Envoi refusé : abonnement abandonné, un morceau d'erreur lisible,
        // le flux se ferme proprement.
        controller.abort();
        const status = (err as { status?: unknown } | null)?.status;
        if (status === 409) return errorStream('Un tour est déjà en cours.');
        const detail = err instanceof Error && err.message ? err.message : 'erreur inconnue';
        return errorStream(`L'envoi du message a échoué : ${detail}`);
      }

      return sessionEventsToUIStream(items, {
        onHostEvent: options.onHostEvent,
        abortSignal: controller.signal,
        // Fermeture du flux (fin de tour, annulation, erreur) : abandon de
        // l'abonnement — le serveur ne clôture jamais le flux de lui-même.
        onClose: () => controller.abort(),
      });
    },
    reconnectToStream() {
      // Pas de reprise de flux : l'appelant relit l'historique.
      return Promise.resolve(null);
    },
  };
}