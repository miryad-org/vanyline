import {
  closeSubagentCards,
  historyToAssistantParts,
  type ChatBackend,
  type ChatConversation,
  type ChatMessageRecord,
  type UIMessage,
} from '@vanyline/ui';
import type { lymaille } from '@vanyline/protocol';
import { createApiClient } from './client';
import { getEffectiveAgent } from './agentChoicesClient';
import { LymailleError, createLymailleClient, type LymailleClient } from './lymailleClient';
import type { PagedResult } from '../composables/useCrudResource';

/** Types de contexte de chat d'un écran (cf. `components/ContextChat.sdd`). */
export type ContextKind = 'settings' | 'home' | 'project' | 'sandbox';
export type ContextData = Record<string, unknown>;

/** Sous-domaine DNS-1123 : alphanumériques minuscules et `-`, commençant et se
 *  terminant par un alphanumérique, séparés par des points, au plus 253 caractères
 *  (noms de ressources K8s — les noms sont ceux de K8s, sans encodage). */
const DNS_1123_SUBDOMAIN = /^[a-z0-9]([-a-z0-9]*[a-z0-9])?(\.[a-z0-9]([-a-z0-9]*[a-z0-9])?)*$/;

/** Table figée de l'agent par contexte, miroir de `app/src/sessions/catalog.rs` :
 *  un contexte `H_` n'a pas de type — miryad-core exige un agent explicite
 *  (`dsd/app/sessions.md#DEC-6`) ; `home` et `settings` (`G_`) prennent leur agent
 *  du type du contexte. */
const CONTEXT_AGENTS: Partial<Record<ContextKind, string>> = {
  project: 'G_project',
  sandbox: 'G_sandbox',
};

/** Identifiant de contexte d'un écran : `home` → `G_home` ; `settings` → `G_config` ;
 *  `project` → `H_project_<nom>` ; `sandbox` → `H_sandbox_<owner>_<cr_name>`. Refuse
 *  (`Error`) une donnée manquante ou un nom hors DNS-1123. Contrat :
 *  `contextChatBackend.sdd`. */
export function contextId(kind: ContextKind, data: ContextData): string {
  if (kind === 'home') return 'G_home';
  if (kind === 'settings') return 'G_config';
  if (kind === 'project') return `H_project_${dnsLabel(data.project_name, 'project_name')}`;
  const owner = dnsLabel(data.owner, 'owner');
  const sandbox = dnsLabel(data.sandbox, 'sandbox');
  return `H_sandbox_${owner}_${sandbox}`;
}

/** Valide un nom de ressource K8s (DNS-1123) fourni en donnée de contexte. */
function dnsLabel(value: unknown, field: string): string {
  if (typeof value !== 'string' || value === '') {
    throw new Error(`donnée de contexte manquante : ${field}`);
  }
  if (value.length > 253 || !DNS_1123_SUBDOMAIN.test(value)) {
    throw new Error(`nom hors DNS-1123 : ${field}`);
  }
  return value;
}

/** L'agent du contexte : `project` → `G_project`, `sandbox` →
 *  `G_sandbox`, `home` et `settings` → `undefined` (l'agent vient du type
 *  du contexte). Table figée — aucun autre choix d'agent n'existe. */
export function contextAgent(kind: ContextKind): string | undefined {
  return CONTEXT_AGENTS[kind];
}

/** Une ouverture refusée parce qu'aucun profil de modèle n'existe
 *  (`listModelProfiles()` ne rend aucun profil) : un état explicite « aucun profil
 *  de modèle », jamais une erreur brute (`ContextChat` le rend avec l'indication
 *  d'en créer un). Levée AVANT toute ouverture, par `findOrOpenSession` comme par
 *  la création de `contextChatBackend`. */
export class NoProfileError extends Error {
  constructor() {
    super('Aucun profil de modèle par défaut : créez un fournisseur et un profil de modèle dans la configuration.');
    this.name = 'NoProfileError';
  }
}

/** Vrai si l'erreur est un refus « aucun profil de modèle » (`NoProfileError`). */
export function isNoProfileError(err: unknown): boolean {
  return err instanceof NoProfileError;
}

const MEMORY_PREFIX = 'vanyline.chat.';
/** Préférence d'agent d'un contexte (0.2.0) : `acp:<id de déclaration>` ou
 *  absente. Clé par contexte, distincte de la mémoire des sessions. */
const AGENT_PREFIX = 'vanyline.chat.agent.';
/** Au plus 20 entrées mémorisées par contexte ; la plus ancienne sort. */
const MEMORY_LIMIT = 20;
/** La liste des sessions est demandée avec cette limite : une réponse pleine
 *  (200 éléments) ne prouve plus l'absence d'un identifiant mémorisé — la
 *  mémoire n'est alors pas purgée. */
const LIST_LIMIT = 200;

interface MemoryEntry {
  id: string;
  createdAt: string;
  /** L'agent rendu par la création quand il est externe (`acp:…`) — 0.2.0. */
  agent?: string;
}

/** Mémoire des sessions d'un contexte (plus récentes d'abord). La liste de
 *  miryad-core ne porte pas le contexte d'une session ; le navigateur le retient
 *  ici — jamais un contenu ni un titre. Un stockage absent, refusé ou illisible
 *  vaut une mémoire vide (nouvelle session, aucune erreur). */
function readMemory(context: string): MemoryEntry[] {
  try {
    const raw = localStorage.getItem(MEMORY_PREFIX + context);
    if (raw === null) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter(
      (entry): entry is MemoryEntry =>
        entry !== null &&
        typeof entry === 'object' &&
        typeof (entry as MemoryEntry).id === 'string' &&
        typeof (entry as MemoryEntry).createdAt === 'string',
    );
  } catch {
    return [];
  }
}

function writeMemory(context: string, entries: MemoryEntry[]): void {
  try {
    localStorage.setItem(MEMORY_PREFIX + context, JSON.stringify(entries.slice(0, MEMORY_LIMIT)));
  } catch {
    // Stockage refusé : la mémoire sera relue vide.
  }
}

/** Mémorise une session ouverte (en tête ; la plus ancienne sort au-delà de 20).
 *  `agent` : l'agent rendu par la création quand il est externe (`acp:…`) —
 *  chaque session mémorisée le retient (0.2.0). */
function remember(context: string, id: string, agent?: string): void {
  writeMemory(context, [
    { id, createdAt: new Date().toISOString(), agent },
    ...readMemory(context),
  ]);
}

/** Ouvre une session du contexte et la mémorise aussitôt. Un refus se propage
 *  telle quelle — le chat ne ferme jamais une session de lui-même. La mémoire
 *  retient l'agent rendu par la création quand il est externe (0.2.0). */
async function openSession(
  context: string,
  agent: string | undefined,
  client: LymailleClient,
): Promise<string> {
  const session = await client.createConversation(context, agent);
  remember(
    context,
    session.id,
    session.agent_id.startsWith('acp:') ? session.agent_id : undefined,
  );
  return session.id;
}

/** La préférence d'agent d'un contexte (0.2.0) : `acp:<id de déclaration>` ou
 *  `undefined` (aucune préférence). Un stockage absent, refusé ou illisible vaut
 *  « aucune préférence ». */
export function readAgentPreference(context: string): string | undefined {
  try {
    const raw = localStorage.getItem(AGENT_PREFIX + context);
    return raw === null || raw === '' ? undefined : raw;
  } catch {
    return undefined;
  }
}

/** Écrit la préférence d'agent d'un contexte (0.2.0). Un stockage refusé est
 *  silencieux : la préférence sera relue absente. */
export function writeAgentPreference(context: string, agent: string): void {
  try {
    localStorage.setItem(AGENT_PREFIX + context, agent);
  } catch {
    // Stockage refusé : la préférence sera relue absente.
  }
}

/** Retire la préférence d'agent d'un contexte (0.2.0) — préférence visant une
 *  déclaration disparue, ou retour à l'agent de vanyline. */
export function clearAgentPreference(context: string): void {
  try {
    localStorage.removeItem(AGENT_PREFIX + context);
  } catch {
    // Stockage refusé : rien à retirer.
  }
}

/** L'agent à l'ouverture d'une session (`contextChatBackend.sdd`, 0.2.0) :
 *  la préférence d'agent externe d'un contexte de sandbox (`acp:<id>`), si elle
 *  existe, est utilisée telle quelle — l'agent effectif n'est pas consulté.
 *  Sinon : l'agent effectif de `GET /api/agent-choices/effective?context=…`,
 *  qui remplace la table figée pour les contextes `H_` ; pour `G_home` et
 *  `G_config`, il n'est passé que s'il diffère de celui du catalogue (sinon
 *  l'agent vient du type du contexte). Route en échec : le comportement
 *  antérieur, la table figée. */
async function openingAgent(kind: ContextKind, context: string): Promise<string | undefined> {
  if (kind === 'sandbox') {
    const preferred = readAgentPreference(context);
    if (preferred !== undefined) return preferred;
  }
  let agent: string;
  try {
    agent = (await getEffectiveAgent(context)).agent;
  } catch {
    return contextAgent(kind);
  }
  if ((kind === 'home' && agent === 'G_home') || (kind === 'settings' && agent === 'G_config')) {
    return undefined;
  }
  return agent;
}

const api = createApiClient();
const lymailleClient = createLymailleClient(api);

/** Vérifie qu'au moins un profil de modèle existe avant d'ouvrir une session :
 *  le serveur, lui, ouvre sans broncher et n'échoue qu'au premier tour. Une
 *  liste illisible ne bloque pas l'ouverture (elle est tentée quand même). */
async function ensureModelProfile(): Promise<void> {
  let profiles: ModelProfileRow[];
  try {
    profiles = await listModelProfiles();
  } catch {
    return; // Liste illisible : l'ouverture est tentée quand même.
  }
  if (profiles.length === 0) throw new NoProfileError();
}

/** La plus récente session mémorisée du contexte qui existe encore côté serveur,
 *  sinon une session neuve du contexte (mémorisée aussitôt). Avant d'ouvrir,
 *  vérifie qu'au moins un profil de modèle existe. */
export async function findOrOpenSession(
  kind: ContextKind,
  data: ContextData,
  client: LymailleClient = lymailleClient,
): Promise<string> {
  const context = contextId(kind, data);
  const remembered = readMemory(context);
  if (remembered.length > 0) {
    const rows = await client.listConversations({ limit: LIST_LIMIT });
    const alive = new Set(rows.map((row) => row.id));
    const kept = remembered.filter((entry) => alive.has(entry.id));
    // Une réponse pleine (200) ne prouve plus l'absence : pas de purge.
    if (rows.length < LIST_LIMIT) writeMemory(context, kept);
    if (kept.length > 0) return kept[0].id;
  }
  await ensureModelProfile();
  return openSession(context, await openingAgent(kind, context), client);
}

/** Envoie un message sur une session. Si le serveur répond `404` (session
 *  fermée alors qu'elle figure dans la liste), la session est reprise
 *  (`resume`) puis l'envoi est réessayé une seule fois ; un second échec se
 *  propage. Toute autre erreur se propage sans reprise. `images` : images
 *  jointes du message (base64 nu, `images.sdd`) — transmises au premier envoi
 *  ET à la reprise. */
export async function sendMessageWithResume(
  client: LymailleClient,
  id: string,
  text: string,
  images?: readonly { mediaType: string; data: string }[],
): Promise<void> {
  try {
    await client.sendMessage(id, text, images);
  } catch (err) {
    if (err instanceof LymailleError && err.status === 404) {
      await client.resume(id);
      await client.sendMessage(id, text, images);
      return;
    }
    throw err;
  }
}

/** Backend de chat d'un écran pour `ChatWindow` de `@vanyline/ui` : liste des
 *  sessions mémorisées du contexte (plus récentes d'abord, titre du serveur, date
 *  de la mémoire locale), historique (`HistoryBody` → messages), création d'une
 *  nouvelle session du contexte — profil de modèle vérifié avant, mémorisée.
 *  Contrat : `contextChatBackend.sdd`. */
export function contextChatBackend(
  kind: ContextKind,
  data: ContextData,
  client: LymailleClient = lymailleClient,
): ChatBackend {
  return {
    async listConversations(): Promise<ChatConversation[]> {
      const context = contextId(kind, data);
      const remembered = readMemory(context);
      if (remembered.length === 0) return [];
      const rows = await client.listConversations({ limit: LIST_LIMIT });
      const byId = new Map(rows.map((row) => [row.id, row]));
      const kept = remembered.filter((entry) => byId.has(entry.id));
      // Une réponse pleine (200) ne prouve plus l'absence : pas de purge.
      if (rows.length < LIST_LIMIT) writeMemory(context, kept);
      return kept.map((entry) => ({
        id: entry.id,
        title: byId.get(entry.id)?.title ?? null,
        createdAt: entry.createdAt,
      }));
    },

    async loadMessages(conversationId: string): Promise<ChatMessageRecord[]> {
      // L'historique est demandé avec les scripts (miryad-core 0.7.0 #144) :
      // le serveur rend le source et le résultat expurgés de chaque appel
      // `rhai_pad`, donc la reprise d'une session affiche les scripts comme le
      // direct (« détail non conservé » réservé aux journaux anciens).
      const history = await client.history(conversationId, { scripts: true });
      const messages: ChatMessageRecord[] = [];
      // Le serveur rend un `turn_ended` par message d'assistant : plusieurs par
      // tour possible — l'identifiant porte un rang par rôle et par tour
      // (`<rôle>-<turn>-<rang>`).
      const rangs = new Map<string, number>();
      const nextRang = (role: string, turn: number): number => {
        const key = `${role}:${turn}`;
        const rang = rangs.get(key) ?? 0;
        rangs.set(key, rang + 1);
        return rang;
      };
      /** Événements depuis le `user_message` ou le `turn_ended` précédent :
       *  ils forment, avec le prochain `turn_ended`, les parties du message
       *  d'assistant (script et ses `mcp_call`, notices,
       *  `tool_call_summary` — `historyToAssistantParts`, mêmes formes et
       *  mêmes libellés que le direct). */
      let sinceLastMessage: lymaille.SessionEvent[] = [];
      for (const event of history.events) {
        const eventKind = event.kind;
        if (eventKind.type === 'user_message') {
          // Nouvelle frontière : les événements accumulés sans `turn_ended`
          // n'appartiennent à aucun message d'assistant.
          sinceLastMessage = [];
          messages.push({
            id: `user-${eventKind.turn}-${nextRang('user', eventKind.turn)}`,
            role: 'user',
            content: eventKind.text,
          });
        } else if (eventKind.type === 'turn_ended') {
          const parts = historyToAssistantParts([...sinceLastMessage, event]);
          sinceLastMessage = [];
          // Le message d'assistant n'est omis que si la réponse est vide ET
          // qu'aucune partie autre que le texte n'existe ; sinon on le garde
          // avec ses parties — un tour sans réponse peut avoir écrit dans la
          // sandbox (script), et la reprise doit l'afficher comme le direct.
          if (eventKind.response === '' && !parts.some((part) => part.type !== 'text')) {
            continue;
          }
          messages.push({
            id: `assistant-${eventKind.turn}-${nextRang('assistant', eventKind.turn)}`,
            role: 'assistant',
            content: eventKind.response,
            parts,
          });
        } else {
          sinceLastMessage.push(event);
        }
      }
      // Scenario « sous-agent clos après son tour » : un `run_ended` ou un
      // `run_interrupted` postérieur au tour qui a lancé le run met à jour EN
      // PLACE la carte `data-subagent` — état final et durée écoulée depuis
      // `subagent_started`, quel que soit le tour où il arrive
      // (`closeSubagentCards`, `lymailleTransport.sdd`). Seuls les messages
      // portant des parties sont passés : les messages `user` n'en portent pas
      // et ne peuvent pas porter de carte.
      closeSubagentCards(
        messages.filter(
          (message): message is ChatMessageRecord & { parts: UIMessage['parts'] } =>
            message.parts !== undefined,
        ),
        history.events,
      );

      // Scenario « les sous-agents restent après rechargement » : les cartes
      // persistées par le serveur sont rejouées si aucune carte du flux ne
      // porte déjà leur session. Elles forment un dernier message assistant,
      // sans partie texte, dans l'ordre de `history.subagents`.
      const knownSubagentSessions = new Set<string>();
      for (const message of messages) {
        for (const part of message.parts ?? []) {
          const loose = part as unknown as
            | { type?: string; data?: { session?: unknown } }
            | null
            | undefined;
          if (loose?.type !== 'data-subagent') continue;
          const session = loose.data?.session;
          if (typeof session === 'string') knownSubagentSessions.add(session);
        }
      }
      const historyParts: UIMessage['parts'] = [];
      for (const subagent of history.subagents ?? []) {
        if (knownSubagentSessions.has(subagent.session)) continue;
        knownSubagentSessions.add(subagent.session);
        historyParts.push({
          type: 'data-subagent',
          id: crypto.randomUUID(),
          data: {
            run: subagent.session,
            session: subagent.session,
            agent: subagent.agent,
            state: '',
            durationMs: null,
          },
        });
      }
      if (historyParts.length > 0) {
        messages.push({
          id: 'subagents-history',
          role: 'assistant',
          content: '',
          parts: historyParts,
        });
      }
      return messages;
    },

    async createConversation(): Promise<string> {
      const context = contextId(kind, data);
      await ensureModelProfile();
      return openSession(context, await openingAgent(kind, context), client);
    },
  };
}

/** Profil de modèle (`GET /api/v1/lymaille_profiles`, la ressource lisible par
 *  tous de miryad-core) — seuls `id` et `name` sont lus ici. */
export type ModelProfileRow = { id: number; name: string } & Record<string, unknown>;

async function listAll<T>(base: string): Promise<T[]> {
  const first = await api.get<T[] | PagedResult<T>>(base);
  if (Array.isArray(first)) return first;
  const rows = [...first.items];
  for (let page = first.page + 1; page <= first.total_pages; page += 1) {
    const next = await api.get<T[] | PagedResult<T>>(`${base}?page=${page}`);
    rows.push(...(Array.isArray(next) ? next : next.items));
  }
  return rows;
}

/** Liste héritée des profils de modèle, consommée par le backend de chat
 *  (`contextChatBackend.sdd` — vérification avant ouverture de session). */
export async function listModelProfiles(): Promise<ModelProfileRow[]> {
  return listAll<ModelProfileRow>('/api/v1/lymaille_profiles');
}