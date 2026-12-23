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

/** Identifiant d'une mémoire à créer (`MemorySettingsScreen.sdd`, `Exposes`) : titre
 *  réduit en minuscules, lettres, chiffres et `-` (tout autre caractère devient `-`,
 *  borné à 100 caractères), plus 6 caractères aléatoires (`[a-z0-9]`). Le suffixe
 *  aléatoire évite les collisions dans la portée (sinon 409 du serveur). */
export function generateMemoryId(title: string): string {
  const slug = title
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 100);
  const alphabet = 'abcdefghijklmnopqrstuvwxyz0123456789';
  const bytes = new Uint8Array(6);
  crypto.getRandomValues(bytes);
  let suffix = '';
  for (const byte of bytes) {
    suffix += alphabet[byte % alphabet.length];
  }
  return slug === '' ? suffix : `${slug}-${suffix}`;
}

/** Crée une mémoire dans la portée
 *  (`POST /api/v1/lymaille/memories?level=…[&reference=…]`, corps `{ id, title, body }`,
 *  201 `{ id, title, body }`). 409 si l'identifiant est déjà pris dans la portée, 422
 *  hors bornes ; l'appelant génère l'`id` via `generateMemoryId`. */
export async function createMemory(
  scope: MemoryScope,
  entry: { id: string; title: string; body: string },
  client: ApiClient = createApiClient(),
): Promise<MemoryEntry> {
  return client.post<MemoryEntry>(`${MEMORIES}?${scopeQuery(scope)}`, {
    id: entry.id,
    title: entry.title,
    body: entry.body,
  });
}

/** Modifie une mémoire de la portée
 *  (`PUT /api/v1/lymaille/memories/{id}?level=…[&reference=…]`, corps `{ title, body }`,
 *  200 `{ id, title, body }`). 404 si elle n'existe pas (jamais de création), 422 hors
 *  bornes. */
export async function updateMemory(
  id: string,
  scope: MemoryScope,
  entry: { title: string; body: string },
  client: ApiClient = createApiClient(),
): Promise<MemoryEntry> {
  return client.put<MemoryEntry>(
    `${MEMORIES}/${encodeURIComponent(id)}?${scopeQuery(scope)}`,
    { title: entry.title, body: entry.body },
  );
}