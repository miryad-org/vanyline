import { createApiClient } from './client';
import type { ApiClient } from './client';

/** Contrat : `app/src/user_secrets.sdd` (`Exposes`), partie client du frontend — jeton
 *  personnel par référence de fournisseur. Le serveur ne rend JAMAIS de valeur : le
 *  client ne connaît que la référence, le nom du fournisseur et le savoir si l'utilisateur
 *  a posé une valeur (`set`). Toute requête de la section « Mes jetons » passe ici. */

/** Un fournisseur visible qui nomme une référence : sa référence (`VNL_SECRET_…`), son
 *  nom, et si l'utilisateur a posé SA valeur (`false` : la variable d'environnement de
 *  l'administration sert de repli — « clé partagée »). */
export interface UserSecretEntry {
  reference: string;
  provider: string;
  set: boolean;
}

/** Les références des fournisseurs visibles (`GET /api/me/secrets`) — jamais de valeur. */
export async function listUserSecrets(
  client: ApiClient = createApiClient(),
): Promise<UserSecretEntry[]> {
  return client.get<UserSecretEntry[]>('/api/me/secrets');
}

/** Pose ou remplace la valeur de l'utilisateur pour une référence
 *  (`PUT /api/me/secrets/{reference}`, corps `{ "value": … }`). */
export async function setUserSecret(
  reference: string,
  value: string,
  client: ApiClient = createApiClient(),
): Promise<void> {
  await client.put<void>(`/api/me/secrets/${encodeURIComponent(reference)}`, { value });
}

/** Retire la valeur de l'utilisateur pour une référence
 *  (`DELETE /api/me/secrets/{reference}`) : la variable d'environnement redevient le
 *  repli. */
export async function removeUserSecret(
  reference: string,
  client: ApiClient = createApiClient(),
): Promise<void> {
  await client.delete(`/api/me/secrets/${encodeURIComponent(reference)}`);
}