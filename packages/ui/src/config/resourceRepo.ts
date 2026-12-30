import { inject, provide } from 'vue';
import type { lymaille } from '@vanyline/protocol';

/** Contrat : `resourceRepo.sdd` — port des ressources de configuration pour les écrans de
 *  `@vanyline/ui`, agnostique du backend. Le frontend injecte l'implémentation
 *  (`frontend/src/api/resourceClient.ts`). Ne dépend ni de `frontend/` ni d'un `fetch` ;
 *  n'expose jamais de valeur de secret (une référence de secret est une chaîne lisible). */

/** Noms des ressources REST (miroir de `frontend/src/api/resourceClient.sdd`). */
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
  | 'dashboards';

/** Requête de liste : critères d'égalité par colonne, tri (`sort`, `order`), et `all` pour
 *  suivre la pagination jusqu'à épuisement (`all` n'est jamais envoyé au serveur). */
export type ListQuery = {
  all?: boolean;
  sort?: string;
  order?: 'asc' | 'desc';
  [filter: string]: string | number | boolean | undefined;
};

/** Patch d'édition : un champ vidé est transmis explicitement (`null`, `[]`, `{}` ou `""` selon
 *  son type), jamais omis — la mise à jour fusionne la ligne courante. */
export type ConfigPatch<T> = { [K in keyof T]?: T[K] | null };

// Types de lignes, ré-exportés depuis `@vanyline/protocol` (générés par ts-rs depuis
// miryad-core — espace de nom `lymaille`).

export type AgentModel = lymaille.AgentModel;
export type ProfileModel = lymaille.ProfileModel;
export type ProviderModel = lymaille.ProviderModel;
export type McpServerModel = lymaille.McpServerModel;
export type ToolsetModel = lymaille.ToolsetModel;
export type ContextTypeModel = lymaille.ContextTypeModel;
export type CatalogContextModel = lymaille.CatalogContextModel;

/** Contexte personnel (`resourceRepo.sdd` nomme ce type `ContextModel` ; miryad-core 0.5.0
 *  l'appelle `UserContextModel` — table `miryad_lymaille_user_contexts`). */
export type ContextModel = lymaille.UserContextModel;

/** Ligne `app-settings` (`{ id, key, value }`, `app/src/db/entities/app_settings.sdd`). Le type
 *  n'existe pas dans `@vanyline/protocol` : forme reprise de la spec de l'entité. */
export interface AppSetting {
  id: number;
  key: string;
  value: unknown;
}

/** Port des ressources de configuration : même contrat que le `ResourceClient` du frontend. */
export interface ResourceRepo {
  list<T = Record<string, unknown>>(resource: ResourceName, query?: ListQuery): Promise<{ items: T[]; total: number }>;
  get<T = Record<string, unknown>>(resource: ResourceName, id: number): Promise<T>;
  create<T = Record<string, unknown>>(resource: ResourceName, body: unknown): Promise<T>;
  update<T = Record<string, unknown>>(resource: ResourceName, id: number, patch: ConfigPatch<T>): Promise<T>;
  remove(resource: ResourceName, id: number): Promise<void>;
  duplicateToPrivate(catalogResource: ResourceName, row: Record<string, unknown>): Record<string, unknown>;
  me(): Promise<{ isAdmin: boolean }>;
  probeProviderModels(id: number): Promise<string[]>;
  probeMcpTools(id: number): Promise<{ name: string; description: string }[]>;
  /** Noms des groupes existants (`GET /api/groups`, administrateur seulement —
   *  `frontend/src/api/resourceClient.sdd`) ; un refus du serveur remonte tel quel. */
  listGroups(): Promise<string[]>;
  /** Active le brouillon d'un toolset (`POST /api/v1/lymaille/toolsets/{name}/activate`) ;
   *  vaut pour un toolset privé comme pour un `G_…` (administrateur). */
  activateToolset(name: string): Promise<lymaille.ActivationBody>;
  /** Abandonne le brouillon d'un toolset (`DELETE …/draft`, 204 ; 404 sans brouillon). */
  discardToolsetDraft(name: string): Promise<void>;
}

/** Clé d'injection du `ResourceRepo` (fournie par l'embarqueur via `provideResourceRepo`). */
export const RESOURCE_REPO_KEY = 'vanyline.resourceRepo';

/** Fournit le dépôt aux composants enfants (à appeler dans un `setup`). */
export function provideResourceRepo(repo: ResourceRepo): void {
  provide(RESOURCE_REPO_KEY, repo);
}

/** Le `ResourceRepo` fourni à la racine ; erreur explicite sans fourniture. */
export function useResourceRepo(): ResourceRepo {
  const repo = inject<ResourceRepo>(RESOURCE_REPO_KEY);
  if (!repo) {
    throw new Error(`VNL-UI-002 ResourceRepo non fourni — provideResourceRepo(…) dans le composant racine ('${RESOURCE_REPO_KEY}')`);
  }
  return repo;
}