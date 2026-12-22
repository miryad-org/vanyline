import { createApiClient } from './client';
import type { ApiClient } from './client';

/** Contrat : `MemorySettingsScreen.sdd` `Exposes` — memoryClient.ts, partagé avec le
 *  widget (`MemoryWidget.sdd`) et l'écran « Mémoire » des paramètres. REST de la
 *  crate (`dsd/app/memory.md#P-1`, miryad-core 0.7.0) sous
 *  `/api/v1/lymaille/memories` : l'app ne sert plus de relais (les routes
 *  `/api/memory` sont retirées). La portée est toujours celle de l'utilisateur de
 *  la requête : `reference` n'est qu'une clé, jamais lue d'un autre sujet. */

/** Résumé d'une mémoire lymaille : identifiant et titre, sans corps (liste). */
export interface MemorySummary {
  id: string;
  title: string;
}

/** Mémoire complète : le corps est du texte, renvoyé tel quel par la crate
 *  (aucun assainissement ; l'affichage reste en TEXTE). */
export interface MemoryEntry extends MemorySummary {
  body: string;
}

/** Portée d'une mémoire : niveau utilisateur, ou niveau partagé indexé par la
 *  référence du projet (URL-encodée dans la query). */
export type MemoryScope = { level: 'user' } | { level: 'shared'; reference: string };

/** Préfixe des mémoires, monté par miryad-core sous `/api/v1/lymaille`. */
const MEMORIES = '/api/v1/lymaille/memories';

/** Query `level=…[&reference=…]` d'un scope (`reference` URL-encodée). */
function scopeQuery(scope: MemoryScope): string {
  if (scope.level === 'shared') {
    return `level=shared&reference=${encodeURIComponent(scope.reference)}`;
  }
  return 'level=user';
}

/** Les mémoires de la portée (`GET /api/v1/lymaille/memories?level=…[&reference=…]`,
 *  corps `{ items: [{id, title}] }`) ; rend le tableau `items`. 503 si le store est
 *  indisponible. */
export async function listMemories(
  scope: MemoryScope,
  client: ApiClient = createApiClient(),
): Promise<MemorySummary[]> {
  const body = await client.get<{ items: MemorySummary[] }>(`${MEMORIES}?${scopeQuery(scope)}`);
  return body.items;
}

/** La mémoire de la portée, corps compris
 *  (`GET /api/v1/lymaille/memories/{id}?level=…[&reference=…]`). 404 si elle
 *  n'existe pas. */
export async function getMemory(
  id: string,
  scope: MemoryScope,
  client: ApiClient = createApiClient(),
): Promise<MemoryEntry> {
  return client.get<MemoryEntry>(
    `${MEMORIES}/${encodeURIComponent(id)}?${scopeQuery(scope)}`,
  );
}

/** Supprime la mémoire de la portée
 *  (`DELETE /api/v1/lymaille/memories/{id}?level=…[&reference=…]`, 204). 404 si
 *  elle n'existe pas. */
export async function removeMemory(
  id: string,
  scope: MemoryScope,
  client: ApiClient = createApiClient(),
): Promise<void> {
  await client.delete(`${MEMORIES}/${encodeURIComponent(id)}?${scopeQuery(scope)}`);
}