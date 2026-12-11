import type { ResourceName } from './resourceRepo';

/** Contrat : `resources.sdd` — table unique des ressources de configuration
 *  (`dsd/app/configuration.md#CON-1`, `FR-1`, `FR-2`) et groupes de navigation de `/settings`
 *  (Compte, Configuration, Administration). Les écrans et la coque ne contiennent aucun nom de
 *  ressource en dur. Ne masquer que ce que l'interface sait d'avance (groupe `admin`) ; un 403
 *  reste présenté tel quel (`CON-3`) — l'autorité est le serveur. */

/** Groupe de navigation de `/settings`. */
export type ConfigGroupId = 'account' | 'configuration' | 'administration';

/** Entrée de la table des ressources : nom REST, libellé, espace, droit visible, colonnes de la
 *  liste et identifiant de formulaire (les composants de formulaire arrivent au lot B). */
export interface ResourceEntry {
  name: ResourceName;
  label: string;
  group: ConfigGroupId;
  /** Espace de la liste privée (`user`) ou du catalogue (`catalog`) ; `null` hors deux espaces. */
  space: 'user' | 'catalog' | null;
  adminOnly: boolean;
  columns: string[];
  /** Identifiant de formulaire (chaîne), jamais un composant ; `null` pour un écran spécial. */
  form: string | null;
}

/** Groupe de navigation. */
export interface ConfigGroup {
  id: ConfigGroupId;
  label: string;
  order: number;
}

/** Table unique des ressources de configuration. Une seule liste par type à deux espaces
 *  (`FR-1`, `DEC-3`) : les entrées « Agents », « Toolsets » et « Contextes » portent la ressource
 *  privée, le catalogue se rejoint par `pairOf` (badge d'espace). */
export const RESOURCES: ResourceEntry[] = [
  {
    name: 'lymaille_agents',
    label: 'Agents',
    group: 'configuration',
    space: 'user',
    adminOnly: false,
    columns: ['agent_id', 'kind', 'profile'],
    form: 'agent',
  },
  {
    name: 'lymaille_toolsets',
    label: 'Toolsets',
    group: 'configuration',
    space: 'user',
    adminOnly: false,
    columns: ['toolset_id', 'version'],
    form: 'toolset',
  },
  {
    // Lecture pour tous ; l'écriture du catalogue est réservée à l'administrateur côté serveur.
    name: 'lymaille_contexts',
    label: 'Contextes',
    group: 'configuration',
    space: 'user',
    adminOnly: false,
    columns: ['name', 'context_type'],
    form: 'context',
  },
  {
    name: 'lymaille_providers',
    label: 'Fournisseurs',
    group: 'administration',
    space: null,
    adminOnly: true,
    columns: ['name', 'kind', 'level'],
    form: 'provider',
  },
  {
    name: 'lymaille_profiles',
    label: 'Profils de modèle',
    group: 'administration',
    space: null,
    adminOnly: true,
    columns: ['name'],
    form: 'profile',
  },
  {
    name: 'lymaille_mcp_servers',
    label: 'Serveurs MCP',
    group: 'administration',
    space: null,
    adminOnly: true,
    columns: ['name', 'url', 'auth_mode'],
    form: 'mcp-server',
  },
  {
    name: 'lymaille_catalog_context_types',
    label: 'Types de contexte',
    group: 'administration',
    space: 'catalog',
    adminOnly: true,
    columns: ['name', 'version'],
    form: 'context-type',
  },
  {
    // Écran spécial (réglage clé/valeur), sans formulaire de ressource.
    name: 'app-settings',
    label: 'Global',
    group: 'administration',
    space: null,
    adminOnly: true,
    columns: ['key'],
    form: null,
  },
];

/** Groupes de navigation de `/settings`, dans l'ordre d'affichage. Le compte est hors ressource. */
export const GROUPS: ConfigGroup[] = [
  { id: 'account', label: 'Compte', order: 1 },
  { id: 'configuration', label: 'Configuration', order: 2 },
  { id: 'administration', label: 'Administration', order: 3 },
];

/** Groupes affichés : `administration` seulement pour un administrateur (confort d'affichage ;
 *  l'autorité reste le serveur). */
export function visibleGroups(isAdmin: boolean): ConfigGroup[] {
  return GROUPS.filter((group) => group.id !== 'administration' || isAdmin);
}

/** Paire privé/catalogue d'une liste à deux espaces ; `undefined` hors liste à deux espaces. */
export function pairOf(name: ResourceName): ResourceName | undefined {
  switch (name) {
    case 'lymaille_agents':
      return 'lymaille_catalog_agents';
    case 'lymaille_catalog_agents':
      return 'lymaille_agents';
    case 'lymaille_toolsets':
      return 'lymaille_catalog_toolsets';
    case 'lymaille_catalog_toolsets':
      return 'lymaille_toolsets';
    case 'lymaille_contexts':
      return 'lymaille_catalog_contexts';
    case 'lymaille_catalog_contexts':
      return 'lymaille_contexts';
    default:
      return undefined;
  }
}