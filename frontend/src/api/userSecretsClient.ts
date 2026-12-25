import { createApiClient } from './client';
import type { ApiClient } from './client';

/** Contrat : `app/src/user_secrets.sdd` (`Exposes`), partie client du frontend — jeton
 *  personnel par référence de fournisseur. Le serveur ne rend JAMAIS de valeur : le
 *  client ne connaît que la référence, le nom du fournisseur et le savoir si l'utilisateur
 *  a posé une valeur (`set`). Toute requête de la section « Mes jetons » passe ici. */

/** Un fournisseur visible qui nomme une référence : sa référence (`VNL_SECRET_…`), son
 *  nom, si l'utilisateur a posé SA valeur (`set`), et si une clé partagée existe
 *  (`shared` : la variable d'environnement de l'administration est définie — un
 *  fournisseur à jeton personnel `VNL_SECRET_BYOT_…` n'en a pas : `false`). */
export interface UserSecretEntry {
  reference: string;
  provider: string;
  set: boolean;
  shared: boolean;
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