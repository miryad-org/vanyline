import type { ApiClient } from './client';
import type { ResourceClient } from './resourceClient';
import type { DashboardDef, DashboardView, Kind, Resolved } from '@vanyline/protocol';

/** Contrat : `dashboardClient.sdd` — résolution des tableaux de bord et gestion des
 *  tableaux complémentaires / personnalisations via le CRUD générique de la ressource
 *  `dashboards` de miryad-core. Ce fichier est le SEUL à connaître la forme `body` d'une
 *  ligne : il rend et accepte des `DashboardView` à plat. La chaîne `screen` est opaque
 *  côté navigateur : elle vient toujours d'une réponse du serveur. */

/** Écran demandé à la résolution (`GET /api/v1/dashboards/resolve`). */
export type ResolveScreen =
  | { scope: 'home' }
  | { scope: 'project'; project: string }
  | { scope: 'sandbox'; sandbox: string };

/** Erreur des tableaux de bord : statut HTTP, code `MRD-DASHBOARDS-NNN` ou
 *  `MRD-REST-NNN` (ou `undefined`), message verbatim du serveur — jamais corrigée. */
export class DashboardError extends Error {
  status: number;
  code: string | undefined;

  constructor(status: number, code: string | undefined, message: string) {
    super(message);
    this.name = 'DashboardError';
    this.status = status;
    this.code = code;
  }
}

/** Vrai si le refus est le 409 d'unicité d'une seconde personnalisation du même écran
 *  (contrainte partielle `kind = 'custom'` de miryad-core). */
export function isDuplicateCustom(err: unknown): boolean {
  return (err as { status?: number } | null)?.status === 409;
}

/** Client des tableaux de bord : résolution d'un écran, CRUD des complémentaires et
 *  personnalisations. Passe par `client.ts` (résolution) et `resourceClient` (CRUD). */
export interface DashboardClient {
  /** Tableau effectif d'un écran et son origine ; l'écran impossible (400 portant
   *  `MRD-DASHBOARDS-030`) est rendu en `DashboardError`. */
  resolve(screen: ResolveScreen): Promise<Resolved>;
  /** Une ligne `dashboards`, rendue à plat. */
  get(id: number): Promise<DashboardView>;
  /** Tableaux `complementary` de l'écran du projet (la chaîne `screen` vient de la
   *  résolution, jamais d'une concaténation). */
  listComplementary(project: string): Promise<DashboardView[]>;
  /** Premier tableau `complementary` d'un écran de projet. */
  createComplementary(project: string, def: DashboardDef): Promise<DashboardView>;
  /** Personnalisation de l'écran affiché : `update` si le tableau est déjà `custom`,
   *  `create` (kind `custom`) sinon. */
  saveCustom(view: DashboardView, def: DashboardDef): Promise<DashboardView>;
  rename(id: number, title: string): Promise<DashboardView>;
  update(id: number, def: DashboardDef): Promise<DashboardView>;
  remove(id: number): Promise<void>;
  /** Supprime la personnalisation : la résolution revient au défaut. */
  resetToDefault(id: number): Promise<void>;
}

/** Ligne `miryad_dashboards` telle que la crate la sérialise (`body` inclus). */
interface DashboardRow {
  id: number;
  screen: string;
  kind: Kind;
  title: string;
  body: { layout: DashboardView['layout']; widgets: DashboardView['widgets'] };
}

/** Étale une ligne en `DashboardView` à plat (seul endroit qui connaît `body`). */
function toView(row: DashboardRow): DashboardView {
  return {
    id: row.id,
    screen: row.screen,
    kind: row.kind,
    title: row.title,
    layout: row.body.layout,
    widgets: row.body.widgets,
  };
}

/** Corps d'écriture : la définition à plat devient la colonne `body` de la ligne. */
function toBody(def: DashboardDef): DashboardRow['body'] {
  return { layout: def.layout, widgets: def.widgets };
}

/** Query string de la résolution : `scope` puis l'identifiant de l'écran, s'il y en a un. */
function resolveQuery(screen: ResolveScreen): string {
  const params = new URLSearchParams({ scope: screen.scope });
  if (screen.scope === 'project') params.set('project', screen.project);
  if (screen.scope === 'sandbox') params.set('sandbox', screen.sandbox);
  return `?${params.toString()}`;
}

/** Code du domaine (`MRD-DASHBOARDS-NNN`) porté par un corps d'erreur : il prime sur le code
 *  d'enveloppe REST (`MRD-REST-NNN`) que miryad-core ajoute devant. */
const DOMAIN_CODE = /\bMRD-DASHBOARDS-\d+\b/;

/** Premier code `MRD-…`/`VNL-…` d'un corps d'erreur, sinon `undefined`. Le serveur rend les
 *  rejets EN TEXTE (`MRD-REST-008: invalid query: MRD-DASHBOARDS-030: screen refused`) — le
 *  code du domaine, quand il figure, est celui que l'écran distingue. */
function errorCode(body: string): string | undefined {
  return body.match(DOMAIN_CODE)?.[0] ?? body.match(/\b(?:MRD|VNL)(?:-[A-Z0-9]+)*-\d+\b/)?.[0];
}

/** Client des tableaux de bord (`dashboardClient.sdd`). */
export function createDashboardClient(
  client: ApiClient,
  resource: ResourceClient,
): DashboardClient {
  /** Chaîne `screen` de l'écran d'un projet, obtenue DE la résolution (jamais calculée). */
  async function screenOfProject(project: string): Promise<string> {
    const resolu = await resolve({ scope: 'project', project });
    return resolu.dashboard.screen;
  }

  async function resolve(screen: ResolveScreen): Promise<Resolved> {
    // `client.open` : le serveur rend les rejets EN TEXTE (pas JSON) — la réponse brute est
    // lue ici, code et message verbatim. Les rejets de `fetch` (réseau, `AbortError`) sont
    // rendus en `DashboardError` de statut 0.
    let response: Response;
    try {
      response = await client.open(`/api/v1/dashboards/resolve${resolveQuery(screen)}`);
    } catch (err) {
      throw new DashboardError(0, undefined, err instanceof Error ? err.message : String(err));
    }
    if (!response.ok) {
      const body = await response.text().catch(() => '');
      throw new DashboardError(response.status, errorCode(body), body);
    }
    return (await response.json()) as Resolved;
  }

  return {
    resolve,

    async get(id) {
      const row = await resource.get<DashboardRow>('dashboards', id);
      return toView(row);
    },

    async listComplementary(project) {
      const screen = await screenOfProject(project);
      const { items } = await resource.list<DashboardRow>('dashboards', {
        screen,
        kind: 'complementary',
      });
      return items.map(toView);
    },

    async createComplementary(project, def) {
      const screen = await screenOfProject(project);
      const row = await resource.create<DashboardRow>('dashboards', {
        screen,
        kind: 'complementary',
        title: def.title,
        body: toBody(def),
      });
      return toView(row);
    },

    async saveCustom(view, def) {
      if (view.kind === 'custom' && view.id !== null) {
        // `resource.update` relit la ligne et PUT le corps COMPLET : `screen` et `kind`
        // (immuables côté serveur) traversent inchangés.
        const row = await resource.update<DashboardRow>('dashboards', view.id, {
          title: def.title,
          body: toBody(def),
        });
        return toView(row);
      }
      const row = await resource.create<DashboardRow>('dashboards', {
        screen: view.screen,
        kind: 'custom',
        title: def.title,
        body: toBody(def),
      });
      return toView(row);
    },

    async rename(id, title) {
      const row = await resource.update<DashboardRow>('dashboards', id, { title });
      return toView(row);
    },

    async update(id, def) {
      const row = await resource.update<DashboardRow>('dashboards', id, {
        title: def.title,
        body: toBody(def),
      });
      return toView(row);
    },

    async remove(id) {
      await resource.remove('dashboards', id);
    },

    async resetToDefault(id) {
      await resource.remove('dashboards', id);
    },
  };
}