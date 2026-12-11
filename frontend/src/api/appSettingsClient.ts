import { createApiClient } from './client';
import type { ApiClient } from './client';

/** Groupe administrateur de miryad-core (`ADMIN_GROUP_NAME`, « admin »). */
export const ADMIN_GROUP = 'admin';

interface AppSettingRow {
  id: number;
  key: string;
  value: unknown;
}

type Paged<T> = T[] | { items: T[]; page: number; total_pages: number };

async function listAll<T>(client: ApiClient, base: string): Promise<T[]> {
  const first = await client.get<Paged<T>>(base);
  if (Array.isArray(first)) return first;
  const rows = [...first.items];
  for (let page = first.page + 1; page <= first.total_pages; page += 1) {
    const next = await client.get<Paged<T>>(`${base}?page=${page}`);
    rows.push(...(Array.isArray(next) ? next : next.items));
  }
  return rows;
}

/**
 * Vrai si le principal courant appartient au groupe `admin` (`GET /api/v1/me` de miryad-core).
 * Toute erreur (route absente, réponse non JSON, réseau) donne `false` : le groupe Global
 * reste masqué plutôt que d'être proposé à tort.
 */
export async function isAdmin(client: ApiClient = createApiClient()): Promise<boolean> {
  try {
    const me = await client.get<{ groups?: unknown }>('/api/v1/me');
    return Array.isArray(me.groups) && me.groups.includes(ADMIN_GROUP);
  } catch {
    return false;
  }
}

// --- API alignée sur `default_profile` (appSettingsClient.sdd) ---

/** Clé du réglage « profil par défaut » (app/src/db/entities/app_settings.sdd) ; remplace
 *  `default_model`, retiré. */
export const DEFAULT_PROFILE_KEY = 'default_profile';

/** Option de profil de modèle proposée par le sélecteur du réglage. */
export interface ProfileOption {
  id: number;
  name: string;
}

/** Ligne `default_profile` : son identifiant et sa valeur `{ profile: <nom> }`. */
export interface DefaultProfileSetting {
  id: number;
  value: { profile: string };
}

/** Profils de modèle (`GET /api/v1/lymaille_profiles`) : nom d'un profil, aucune clé n'existe
 *  côté profil. */
export async function listProfileOptions(client: ApiClient = createApiClient()): Promise<ProfileOption[]> {
  const rows = await listAll<Record<string, unknown>>(client, '/api/v1/lymaille_profiles');
  return rows
    .filter((r) => typeof r.id === 'number' && typeof r.name === 'string')
    .map((r) => ({ id: r.id as number, name: r.name as string }));
}

/** Ligne `default_profile` existante, ou `null` : un réglage absent signifie le profil nommé
 *  `"default"` (`app_settings.sdd`). */
export async function getDefaultProfile(
  client: ApiClient = createApiClient(),
): Promise<DefaultProfileSetting | null> {
  const rows = await listAll<AppSettingRow>(client, '/api/v1/app-settings');
  const row = rows.find((r) => r.key === DEFAULT_PROFILE_KEY);
  return row ? { id: row.id, value: row.value as { profile: string } } : null;
}

/** POST `{ key, value: { profile } }` à la création de la ligne, PUT `/{id}` ensuite ; la forme
 *  est validée par l'app (`VNL-SET-002` sinon). */
export async function saveDefaultProfile(
  current: { id: number } | null,
  profile: string,
  client: ApiClient = createApiClient(),
): Promise<void> {
  const value = { profile };
  if (current) {
    await client.put<void>(`/api/v1/app-settings/${current.id}`, { key: DEFAULT_PROFILE_KEY, value });
  } else {
    await client.post<void>('/api/v1/app-settings', { key: DEFAULT_PROFILE_KEY, value });
  }
}
