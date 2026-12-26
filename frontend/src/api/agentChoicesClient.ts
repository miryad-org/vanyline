import { createApiClient } from './client';
import type { ApiClient } from './client';
import { createResourceClient } from './resourceClient';

/** Contrat : `../components/settings/AgentChoicesScreen.sdd` — choix des agents de
 *  l'utilisateur et par projet (`app/src/api/agent_choices.sdd`). Emplacements : `config`,
 *  `home`, `project`, `sandbox` ; agents par défaut `G_config`, `G_home`, `G_project`,
 *  `G_sandbox`. */

/** Emplacement offrant un agent (`agent_choices.sdd` `Exposes`). */
export type AgentSlot = 'config' | 'home' | 'project' | 'sandbox';

/** Les choix de l'appelant (`GET /api/agent-choices`) : défauts par emplacement et choix par
 *  projet ; valeurs : nom d'agent ou `null` (pas de choix). */
export interface AgentChoices {
  defaults: Record<AgentSlot, string | null>;
  projects: Record<string, { project: string | null; sandbox: string | null }>;
}

/** Corps `PUT /api/agent-choices` ; `agent: null` retire le choix, `project` n'est permis que
 *  pour les emplacements `project` et `sandbox` (`agent_choices.sdd` `Exposes`). */
export interface AgentChoiceBody {
  slot: AgentSlot;
  project: string | null;
  agent: string | null;
}

/** Les choix de l'appelant (`GET /api/agent-choices`). */
export async function getAgentChoices(client: ApiClient = createApiClient()): Promise<AgentChoices> {
  return client.get<AgentChoices>('/api/agent-choices');
}

/** Agent effectif d'un contexte (`GET /api/agent-choices/effective?context=<id>`,
 *  `app/src/api/agent_choices.sdd` `Exposes`) : l'agent à ouvrir sur ce contexte et
 *  les choix écartés parce que l'agent n'existe plus ou n'a pas la bonne nature. */
export interface EffectiveAgent {
  agent: string;
  fallback: string[];
}

/** L'agent effectif d'un contexte (`GET /api/agent-choices/effective`). Une route
 *  en échec (404, corps illisible) se propage — l'appelant décide du repli
 *  (`contextChatBackend.sdd` 0.2.0). */
export async function getEffectiveAgent(
  context: string,
  client: ApiClient = createApiClient(),
): Promise<EffectiveAgent> {
  return client.get<EffectiveAgent>(`/api/agent-choices/effective?context=${encodeURIComponent(context)}`);
}

/** Inscrit ou retire un choix (`PUT /api/agent-choices`, 204). Un refus (400/404/422) se propage
 *  tel quel (`ApiError`). */
export async function putAgentChoice(
  body: AgentChoiceBody,
  client: ApiClient = createApiClient(),
): Promise<void> {
  await client.put<void>('/api/agent-choices', body);
}

/** Les noms de la nature attendue d'un emplacement : agents privés (`lymaille_agents`) et du
 *  catalogue (`lymaille_catalog_agents`) de cette nature, triés et dédupliqués ; les sous-agents
 *  (`sub`) en sont exclus par le filtre de nature. */
export async function listAgentOptions(
  kind: 'config' | 'work',
  client: ApiClient = createApiClient(),
): Promise<string[]> {
  const resources = createResourceClient(client);
  const [prives, catalogues] = await Promise.all([
    resources.list<Record<string, unknown>>('lymaille_agents', { all: true }),
    resources.list<Record<string, unknown>>('lymaille_catalog_agents', { all: true }),
  ]);
  const names = [...prives.items, ...catalogues.items]
    .filter((row) => row.kind === kind && typeof row.agent_id === 'string')
    .map((row) => row.agent_id as string);
  return [...new Set(names)].sort();
}

/** Noms des projets de l'utilisateur (`GET /api/projects` — tableau ou page `{items}`), via
 *  `metadata.name` (même forme que le rail de navigation, `layout.sdd`). */
export async function listProjectNames(client: ApiClient = createApiClient()): Promise<string[]> {
  interface ProjectRow {
    metadata?: { name?: unknown };
  }
  const res = await client.get<ProjectRow[] | { items?: ProjectRow[] }>('/api/projects');
  const rows = Array.isArray(res) ? res : (res.items ?? []);
  return rows
    .map((p) => p.metadata?.name)
    .filter((name): name is string => typeof name === 'string');
}