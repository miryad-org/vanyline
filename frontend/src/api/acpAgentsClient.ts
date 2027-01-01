import { createApiClient } from './client';
import type { ApiClient } from './client';

/** Contrat : `../components/settings/AcpAgentsScreen.sdd` — déclarations d'agents
 *  externes de l'utilisateur (`app/src/api/acp_agents.sdd`) : commandes d'agents
 *  ACP lancées dans ses sandboxes. Un utilisateur ne lit, ne modifie et ne supprime
 *  que ses déclarations ; l'identifiant d'autrui est un 404. */

/** Déclaration d'un agent externe (`GET /api/acp-agents`, `acp_agents.sdd`
 *  `Returns` : `{ id, name, command, args, env, nativeTools }`). */
export interface AcpAgent {
  id: number;
  name: string;
  command: string;
  args: string[];
  env: Record<string, string>;
  nativeTools: boolean;
}

/** Corps `POST /api/acp-agents` et `PUT /api/acp-agents/{id}`
 *  (`acp_agents.sdd` `Accepts`). */
export interface AcpAgentBody {
  name: string;
  command: string;
  args: string[];
  env: Record<string, string>;
  nativeTools: boolean;
}

/** Les déclarations de l'appelant (`GET /api/acp-agents`). */
export async function listAcpAgents(client: ApiClient = createApiClient()): Promise<AcpAgent[]> {
  return client.get<AcpAgent[]>('/api/acp-agents');
}

/** Crée une déclaration (`POST /api/acp-agents`, 201) ; rend la ligne écrite. Un
 *  refus se propage tel quel (`ApiError`) : 422 `VNL-APP-ACP-010` déclaration
 *  invalide (le champ est nommé), 409 `VNL-APP-ACP-012` nom déjà pris. */
export async function createAcpAgent(
  body: AcpAgentBody,
  client: ApiClient = createApiClient(),
): Promise<AcpAgent> {
  return client.post<AcpAgent>('/api/acp-agents', body);
}

/** Change une déclaration (`PUT /api/acp-agents/{id}`) ; rend la ligne écrite. Un
 *  refus se propage tel quel (`ApiError`) ; l'identifiant d'autrui est un 404. */
export async function updateAcpAgent(
  id: number,
  body: AcpAgentBody,
  client: ApiClient = createApiClient(),
): Promise<AcpAgent> {
  return client.put<AcpAgent>(`/api/acp-agents/${id}`, body);
}

/** Supprime une déclaration (`DELETE /api/acp-agents/{id}`, 204) ; l'identifiant
 *  d'autrui est un 404 (`VNL-APP-ACP-011`). */
export async function deleteAcpAgent(id: number, client: ApiClient = createApiClient()): Promise<void> {
  await client.delete(`/api/acp-agents/${id}`);
}