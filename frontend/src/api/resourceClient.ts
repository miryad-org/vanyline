import { createApiClient } from './client';
import type { ApiClient } from './client';
import type { lymaille } from '@vanyline/protocol';

/** Contrat : `resourceClient.sdd` — client générique du CRUD REST de miryad-core monté par
 *  `app` sous `/api/v1/<ressource>`. Une ressource se désigne par un identifiant entier ; le nom
 *  vit dans la définition. Les erreurs du serveur sont présentées telles quelles
 *  (`ResourceError`, corps « MRD-REST-00x: texte » ou hook JSON `{code, message}`) ; aucune
 *  décision de droit n'est prise ici (l'autorité est le serveur), aucune valeur de secret n'est
 *  lue ni écrite (une référence de secret est une chaîne lisible). */

/** Noms des ressources REST sous `/api/v1/` (`resourceClient.sdd` `Exposes`). */
export type ResourceName =
  | 'lymaille_providers'
  | 'lymaille_profiles'
  | 'lymaille_mcp_servers'
  | 'lymaille_agents'
  | 'lymaille_toolsets'
  | 'lymaille_contexts'
  | 'lymaille_catalog_agents'
  | 'lymaille_catalog_toolsets'
  | 'lymaille_catalog_context_types'
  | 'lymaille_catalog_contexts'
  | 'app-settings'
  | 'screen-toolsets'
  | 'dashboards'
  | 'artifacts'
  | 'project-contexts'
  | 'project-groups';

/** Requête de liste : critères d'égalité par colonne (miryad-core), tri, et `all` pour suivre
 *  la pagination jusqu'à épuisement. `all` n'est jamais envoyé au serveur. */
export type ListQuery = {
  all?: boolean;
  sort?: string;
  order?: 'asc' | 'desc';
  [filter: string]: string | number | boolean | undefined;
};

/** Patch d'édition : un champ vidé est transmis explicitement (`null`, `[]`, `{}` ou `""` selon
 *  son type), jamais omis — la mise à jour fusionne la ligne courante. */
export type ConfigPatch<T> = { [K in keyof T]?: T[K] | null };

/** Erreur d'une ressource REST : statut HTTP, code `MRD-*`/`VNL-*` du corps (ou `undefined`),
 *  message verbatim du serveur. */
export class ResourceError extends Error {
  status: number;
  code: string | undefined;

  constructor(status: number, code: string | undefined, message: string) {
    super(message);
    this.name = 'ResourceError';
    this.status = status;
    this.code = code;
  }
}

/** Vrai si le refus est un 403 (droits insuffisants côté serveur). */
export function isForbidden(err: unknown): boolean {
  return (err as { status?: number } | null)?.status === 403;
}

/** Vrai si le refus est un 409 (doublon — contrainte d'unicité). */
export function isUnique(err: unknown): boolean {
  return (err as { status?: number } | null)?.status === 409;
}

/** Client des ressources de configuration : CRUD par fusion, catalogue, identité, essais,
 *  duplication vers l'espace privé. Passe par `client.ts` (cookie de session, 401 → login). */
export interface ResourceClient {
  list<T = Record<string, unknown>>(resource: ResourceName, query?: ListQuery): Promise<{ items: T[]; total: number }>;
  get<T = Record<string, unknown>>(resource: ResourceName, id: number): Promise<T>;
  create<T = Record<string, unknown>>(resource: ResourceName, body: unknown): Promise<T>;
  update<T = Record<string, unknown>>(resource: ResourceName, id: number, patch: ConfigPatch<T>): Promise<T>;
  remove(resource: ResourceName, id: number): Promise<void>;
  duplicateToPrivate(catalogResource: ResourceName, row: Record<string, unknown>): Record<string, unknown>;
  me(): Promise<{ isAdmin: boolean }>;
  probeProviderModels(id: number): Promise<string[]>;
  probeMcpTools(id: number): Promise<{ name: string; description: string }[]>;
  /** Noms des groupes existants (`GET /api/groups`, administrateur seulement,
   *  `app/src/api/groups.sdd`) ; un refus du serveur remonte tel quel. */
  listGroups(): Promise<string[]>;
  /** Active le brouillon d'un toolset (`POST /api/v1/lymaille/toolsets/{name}/activate`) ;
   *  vaut pour un toolset privé comme pour un `G_…` (administrateur). */
  activateToolset(name: string): Promise<lymaille.ActivationBody>;
  /** Abandonne le brouillon d'un toolset (`DELETE …/draft`, 204 ; 404 sans brouillon). */
  discardToolsetDraft(name: string): Promise<void>;
}

/** Cibles privées des ressources catalogue dupliquables (`resourceClient.sdd` `Exposes`). */
const PRIVATE_TARGETS: Partial<Record<ResourceName, ResourceName>> = {
  lymaille_catalog_agents: 'lymaille_agents',
  lymaille_catalog_toolsets: 'lymaille_toolsets',
  lymaille_catalog_contexts: 'lymaille_contexts',
};

/** Colonne d'identifiant de chaque ressource catalogue dupliquable. */
const ID_COLUMN: Partial<Record<ResourceName, string>> = {
  lymaille_catalog_agents: 'agent_id',
  lymaille_catalog_toolsets: 'toolset_id',
  lymaille_catalog_contexts: 'name',
};

/** Colonnes de gestion retirées du corps dupliqué (posées par le serveur, jamais par le client). */
const MANAGED_COLUMNS = ['id', 'owner_id', 'created_at', 'managed_by', 'managed_version', 'managed_digest'];

/** Code `MRD-…`/`VNL-…` porté par un corps d'erreur texte (« MRD-REST-002: access denied »). */
const ERROR_CODE = /\b(?:MRD|VNL)(?:-[A-Z0-9]+)*-\d+\b/;

/** Objet JSON (pas tableau, pas null) — définitions imbriquées d'une ligne catalogue. */
function isJsonObject(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}

/** Retire le préfixe `G_` d'un nom porté par une définition (`resourceClient.sdd`
 *  `Exposes` : `definition.id`, `active.name`, `draft.name`, `context.name`). */
function stripCatalogPrefix(value: unknown): unknown {
  if (typeof value === 'string') return value.replace(/^G_/, '');
  return value;
}

/** Construit la query string : critères d'égalité (ordre d'insertion), puis `sort`, `order`,
 *  puis `page` (omis à la page 1 — le serveur commence à 1). */
function buildQuery(query: ListQuery | undefined, page: number | undefined): string {
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(query ?? {})) {
    if (key === 'all' || key === 'sort' || key === 'order' || value === undefined) continue;
    params.set(key, String(value));
  }
  if (query?.sort !== undefined) params.set('sort', query.sort);
  if (query?.order !== undefined) params.set('order', query.order);
  if (page !== undefined) params.set('page', String(page));
  const qs = params.toString();
  return qs ? `?${qs}` : '';
}

/** Lit un corps d'erreur serveur et en fait une `ResourceError` : JSON `{code, message}` (hook)
 *  ou texte porteur du code (« MRD-REST-00x: … »), message verbatim dans les deux cas. */
async function toResourceError(response: Response): Promise<ResourceError> {
  const body = await response.text().catch(() => '');
  let code: string | undefined;
  let message = body;
  try {
    const parsed: unknown = JSON.parse(body);
    if (parsed !== null && typeof parsed === 'object') {
      const obj = parsed as Record<string, unknown>;
      if (typeof obj.code === 'string') code = obj.code;
      if (typeof obj.message === 'string') message = obj.message;
      else if (typeof obj.error === 'string') message = obj.error;
    }
  } catch {
    // Corps non JSON : texte brut, message verbatim.
  }
  code ??= body.match(ERROR_CODE)?.[0];
  return new ResourceError(response.status, code, message);
}

/** Requête via `client.ts` en réponse brute (les corps d'erreur non JSON du serveur doivent
 *  être lus tels quels, `client.ts` ne les rend pas). */
async function call<T>(client: ApiClient, method: string, path: string, body?: unknown): Promise<T> {
  const response = await client.open(path, { method, body });
  if (!response.ok) throw await toResourceError(response);
  if (response.status === 204 || response.headers?.get('content-length') === '0') {
    return undefined as T;
  }
  return (await response.json()) as T;
}

/** Corps d'une page miryad-core (`query::PagedResult`). */
interface Paged<T> {
  items: T[];
  page: number;
  per_page: number;
  total_items: number;
  total_pages: number;
}

/** Client des ressources REST de miryad-core (`resourceClient.sdd`). */
export function createResourceClient(client: ApiClient = createApiClient()): ResourceClient {
  return {
    async list<T>(resource: ResourceName, query?: ListQuery): Promise<{ items: T[]; total: number }> {
      const base = `/api/v1/${resource}`;
      const items: T[] = [];
      let total = 0;
      let page = 1;
      for (;;) {
        const res = await call<Paged<T>>(client, 'GET', `${base}${buildQuery(query, page > 1 ? page : undefined)}`);
        items.push(...(res.items ?? []));
        total = res.total_items;
        if (!query?.all || page >= res.total_pages || (res.items ?? []).length === 0) break;
        page += 1;
      }
      return { items, total };
    },

    async get<T>(resource: ResourceName, id: number): Promise<T> {
      return call<T>(client, 'GET', `/api/v1/${resource}/${id}`);
    },

    async create<T>(resource: ResourceName, body: unknown): Promise<T> {
      return call<T>(client, 'POST', `/api/v1/${resource}`, body);
    },

    async update<T>(resource: ResourceName, id: number, patch: ConfigPatch<T>): Promise<T> {
      // Lecture de la ligne courante (jamais un cache), PUT du corps COMPLET : un champ vidé
      // porté par sa valeur vide traverse, aucun champ n'est fabriqué ni omis.
      const current = await call<Record<string, unknown>>(client, 'GET', `/api/v1/${resource}/${id}`);
      return call<T>(client, 'PUT', `/api/v1/${resource}/${id}`, { ...current, ...patch });
    },

    async remove(resource: ResourceName, id: number): Promise<void> {
      await call<void>(client, 'DELETE', `/api/v1/${resource}/${id}`);
    },

    duplicateToPrivate(catalogResource: ResourceName, row: Record<string, unknown>): Record<string, unknown> {
      const target = PRIVATE_TARGETS[catalogResource];
      if (target === undefined) {
        const suffix =
          catalogResource === 'lymaille_catalog_context_types' ? " — les types de contexte n'ont pas d'équivalent privé" : '';
        throw new Error(`duplicateToPrivate : pas d'équivalent privé pour « ${catalogResource} »${suffix}`);
      }
      const body: Record<string, unknown> = {};
      for (const [key, value] of Object.entries(row)) {
        if (MANAGED_COLUMNS.includes(key)) continue;
        if (key === ID_COLUMN[catalogResource] && typeof value === 'string') {
          body[key] = value.replace(/^G_/, '');
          continue;
        }
        body[key] = value;
      }
      // Le préfixe `G_` est retiré AUSSI des noms portés par les définitions
      // (`definition.id`, `active.name`, `draft.name`, `context.name`) : un corps
      // privé portant encore le préfixe serait refusé par les hooks.
      if (isJsonObject(body.definition) && typeof body.definition.id === 'string') {
        body.definition = { ...body.definition, id: stripCatalogPrefix(body.definition.id) };
      }
      for (const key of ['active', 'draft']) {
        if (isJsonObject(body[key]) && typeof body[key].name === 'string') {
          body[key] = { ...(body[key] as Record<string, unknown>), name: stripCatalogPrefix(body[key].name) };
        }
      }
      if (catalogResource === 'lymaille_catalog_contexts' && isJsonObject(body.context)) {
        // Un contexte dupliqué est au niveau `user` (le serveur refuse le reste).
        const context: Record<string, unknown> = { ...body.context, level: 'user' };
        if (typeof context.name === 'string') context.name = stripCatalogPrefix(context.name);
        body.context = context;
      }
      return body;
    },

    async me(): Promise<{ isAdmin: boolean }> {
      // Toute erreur (route absente, page HTML du fallback SPA, réseau) ⇒ faux : l'absence de
      // droit est le repli sûr ; l'autorité d'écriture reste le serveur.
      try {
        const res = await call<{ groups?: unknown }>(client, 'GET', '/api/v1/me');
        return { isAdmin: Array.isArray(res?.groups) && res.groups.includes('admin') };
      } catch {
        return { isAdmin: false };
      }
    },

    async probeProviderModels(id: number): Promise<string[]> {
      const res = await call<{ models?: string[] }>(client, 'POST', `/api/v1/probes/providers/${id}/models`);
      return res?.models ?? [];
    },

    async probeMcpTools(id: number): Promise<{ name: string; description: string }[]> {
      const res = await call<{ tools?: { name: string; description: string }[] }>(
        client,
        'POST',
        `/api/v1/probes/mcp-servers/${id}/tools`,
      );
      return res?.tools ?? [];
    },

    async listGroups(): Promise<string[]> {
      const res = await call<{ groups?: string[] }>(client, 'GET', '/api/groups');
      return res?.groups ?? [];
    },

    async activateToolset(name: string): Promise<lymaille.ActivationBody> {
      return call<lymaille.ActivationBody>(client, 'POST', `/api/v1/lymaille/toolsets/${name}/activate`);
    },

    async discardToolsetDraft(name: string): Promise<void> {
      await call<void>(client, 'DELETE', `/api/v1/lymaille/toolsets/${name}/draft`);
    },
  };
}