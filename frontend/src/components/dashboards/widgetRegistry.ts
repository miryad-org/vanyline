import type { Component } from 'vue';
import ArtifactsWidget from './widgets/ArtifactsWidget.vue';
import ChatWidget from './widgets/ChatWidget.vue';
import CodeHealthWidget from './widgets/CodeHealthWidget.vue';
import DashboardsWidget from './widgets/DashboardsWidget.vue';
import FeedWidget from './widgets/FeedWidget.vue';
import MarkdownWidget from './widgets/MarkdownWidget.vue';
import MemoryWidget from './widgets/MemoryWidget.vue';
import ProjectsWidget from './widgets/ProjectsWidget.vue';
import RunsWidget from './widgets/RunsWidget.vue';
import SandboxesWidget from './widgets/SandboxesWidget.vue';
import ScriptedWidget from './widgets/ScriptedWidget.vue';
import SpecddWidget from './widgets/SpecddWidget.vue';
import TimeSeriesWidget from './widgets/TimeSeriesWidget.vue';
import UsageWidget from './widgets/UsageWidget.vue';
import WorkflowsWidget from './widgets/WorkflowsWidget.vue';

/** Contrat : `widgetRegistry.sdd` — le registre `type → composant` du moteur de tableaux.
 *  SEUL point du frontend où les widgets de domaine rencontrent le moteur : la table
 *  distingue les types génériques (`bar`, `markdown`, `mermaid`, `pie`, `scripted`,
 *  `timeseries`) des types de domaine, comme le registre de l'app
 *  (`app/src/dashboards/registry.rs`). Le moteur (DashboardRenderer) place les widgets et
 *  ne connaît rien de leur contenu ; un type inconnu est un emplacement d'erreur. */

/** Les dix-huit types livrés par l'app (six génériques de miryad-core + douze de domaine ;
 *  `feed` et `memory` ajoutés en alpha.21, `dsd/app/feeds.md#FR-3`,
 *  `dsd/app/memory.md#FR-1` ; `usage` pour l'observabilité, `UsageWidget.sdd` ;
 *  `specdd` en 0.2.0, `SpecddWidget.sdd`). */
export type WidgetType =
  | 'artifacts'
  | 'bar'
  | 'chat'
  | 'code-health'
  | 'dashboards'
  | 'feed'
  | 'markdown'
  | 'memory'
  | 'mermaid'
  | 'pie'
  | 'projects'
  | 'runs'
  | 'sandboxes'
  | 'scripted'
  | 'specdd'
  | 'timeseries'
  | 'usage'
  | 'workflows';

/** Composant d'un widget : soit le composant lui-même, soit un chargeur dynamique
 *  (composants lourds, jamais chargés au démarrage). */
export type WidgetComponent = Component | (() => Promise<{ default: Component }>);

/** Entrée du registre : le composant qui rend le type, le contexte qu'il exige et sa
 *  source de données. */
export interface WidgetEntry {
  component: WidgetComponent;
  /** Contexte exigé par le type (contrôle de contexte du registre de l'app). */
  needs: { project: boolean; sandbox: boolean };
  /** Source de données : `config` (types génériques déclaratifs), `script` (exécuté côté
   *  serveur, `ScriptedWidget`) ou `shared` (`useDashboardData`, types de domaine). */
  source: 'config' | 'script' | 'shared';
  /** Le type n'a pas de hauteur propre (`widgetRegistry.sdd`, `Exposes`) : le moteur lui
   *  impose une hauteur fixe (`DashboardRenderer.sdd`, Must « Grille » et « Pile ») ;
   *  faux pour les autres — leur cellule a la hauteur de son contenu. */
  fill: boolean;
}

/** Le registre (`widgetRegistry.sdd`, `Exposes`). */
export const WIDGET_TYPES: Record<WidgetType, WidgetEntry> = {
  // Types génériques de la crate (config déclarative, sauf `scripted`).
  bar: {
    component: () => import('./widgets/ChartWidget.vue'),
    needs: { project: false, sandbox: false },
    source: 'config',
    fill: true,
  },
  markdown: { component: MarkdownWidget, needs: { project: false, sandbox: false }, source: 'config', fill: false },
  mermaid: {
    component: () => import('./widgets/MermaidWidget.vue'),
    needs: { project: false, sandbox: false },
    source: 'config',
    fill: false,
  },
  pie: {
    component: () => import('./widgets/ChartWidget.vue'),
    needs: { project: false, sandbox: false },
    source: 'config',
    fill: true,
  },
  scripted: { component: ScriptedWidget, needs: { project: false, sandbox: false }, source: 'script', fill: false },
  timeseries: { component: TimeSeriesWidget, needs: { project: false, sandbox: false }, source: 'config', fill: true },
  // Types de domaine (données partagées via `useDashboardData`).
  artifacts: { component: ArtifactsWidget, needs: { project: true, sandbox: false }, source: 'shared', fill: false },
  chat: { component: ChatWidget, needs: { project: false, sandbox: false }, source: 'shared', fill: true },
  'code-health': { component: CodeHealthWidget, needs: { project: false, sandbox: true }, source: 'shared', fill: false },
  dashboards: { component: DashboardsWidget, needs: { project: true, sandbox: false }, source: 'shared', fill: false },
  // `feed` (alpha.21, `dsd/app/feeds.md#FR-3`) : écran projet seul ; ses données viennent
  // de son propre client (`feedsClient.ts`), pas de `useDashboardData`.
  feed: { component: FeedWidget, needs: { project: true, sandbox: false }, source: 'shared', fill: false },
  // `memory` (alpha.21, `dsd/app/memory.md#FR-1`) : écran projet seul ; ses données
  // viennent de `memoryClient.ts` (REST de la crate), pas de `useDashboardData`.
  memory: { component: MemoryWidget, needs: { project: true, sandbox: false }, source: 'shared', fill: false },
  projects: { component: ProjectsWidget, needs: { project: false, sandbox: false }, source: 'shared', fill: false },
  runs: { component: RunsWidget, needs: { project: false, sandbox: false }, source: 'shared', fill: false },
  sandboxes: { component: SandboxesWidget, needs: { project: false, sandbox: false }, source: 'shared', fill: false },
  // `specdd` (0.2.0, `SpecddWidget.sdd`) : éléments ouverts SpecDD/DSD d'une sandbox ;
  // besoin d'une sandbox comme `code-health` (admis sur `sandbox/…` seul côté app).
  specdd: { component: SpecddWidget, needs: { project: false, sandbox: true }, source: 'shared', fill: false },
  // `usage` (observabilité, `dsd/workspaces/observability.md#FR-15`, UsageWidget.sdd) :
  // écran projet ou sandbox — la route sandbox porte les deux params, donc le besoin projet
  // couvre les deux écrans (comme `workflows`) ; `home` est refusé (registry.rs, type_usage).
  // Ses données viennent de `usageClient.ts`, pas de `useDashboardData`.
  usage: { component: UsageWidget, needs: { project: true, sandbox: false }, source: 'shared', fill: false },
  workflows: { component: WorkflowsWidget, needs: { project: true, sandbox: false }, source: 'shared', fill: false },
};

/** Contexte d'un écran (fourni par l'écran au moteur). */
export interface MountContext {
  project?: string;
  sandbox?: string;
}

/** L'entrée du registre pour un type, `undefined` pour un type inconnu (définition plus
 *  récente que l'application : emplacement d'erreur). */
export function lookup(type: string): WidgetEntry | undefined {
  return (WIDGET_TYPES as Record<string, WidgetEntry | undefined>)[type];
}

/** Un widget se monte-t-il dans ce contexte ? Faux quand le contexte exigé (projet,
 *  sandbox) manque — et pour un type que le registre ne connaît pas. */
export function canMount(type: string, ctx: MountContext): boolean {
  const entry = lookup(type);
  if (entry === undefined) return false;
  if (entry.needs.project && ctx.project === undefined) return false;
  if (entry.needs.sandbox && ctx.sandbox === undefined) return false;
  return true;
}