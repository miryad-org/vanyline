import {
  computed,
  getCurrentInstance,
  getCurrentScope,
  inject,
  onScopeDispose,
  provide,
  ref,
  type Ref,
} from 'vue';
import type { HealthState, RunSummary, WorkflowSummary } from '@vanyline/protocol';
import { ApiError, createApiClient, type ApiClient } from '../../api/client';
import {
  EngineUnavailable,
  createWorkflowsClient,
  type WorkflowsClient,
} from '../../api/workflowsClient';
import {
  registerProjectRefresh,
  registerRefresh,
  sandboxPhases,
  unregisterProjectRefresh,
  unregisterRefresh,
} from '../../composables/useSandboxState';

/** Contrat : `useDashboardData.sdd` — source unique des données que les widgets standard
 *  lisent (projets, sandboxes, workflows, runs, santé du code), avec cache partagé par clé :
 *  une clé demandée par plusieurs widgets n'émet qu'une requête. Aucun statut de run ni
 *  pourcentage de santé n'est calculé ici (ils viennent de l'API) ; la sandbox n'est jamais
 *  appelée directement (relais de l'app uniquement). Reprend la logique de chargement et
 *  de rafraîchissement des anciens écrans d'accueil, de projet et de vue de sandbox. */

/** Fenêtre des runs : 14 jours, 50 au plus (bornes de l'API). */
const RUNS_WINDOW = { limit: 50, since: 14 } as const;

/** Statuts de run « en cours » : tant qu'un run en porte un, les statuts sont relus à 10 s.
 *  `Suspended` y compris (`useDashboardData.sdd` : interrogations des runs). */
const ACTIVE_RUN_STATES: ReadonlySet<string> = new Set(['Pending', 'Running', 'BackingOff', 'Suspended']);

/** Intervalles d'interrogation de la santé du code (10 s pendant le calcul, 30 s sinon). */
const HEALTH_BUSY_MS = 10_000;
const HEALTH_IDLE_MS = 30_000;

/** Période de relecture des statuts de runs tant qu'un run est actif. */
const RUNS_POLL_MS = 10_000;

/** L'écran qui fournit les données (racine d'un tableau). */
export interface DashboardContext {
  project?: string;
  sandbox?: string;
}

/** État d'une clé de données : en cours, prêt, moteur de workflow indisponible (503 — un
 *  état porté, jamais une erreur brute), ou erreur. Une relecture d'une clé déjà lue ne
 *  passe JAMAIS par `loading` (`useDashboardData.sdd`, « Relecture sans squelette ») : en
 *  cas d'échec, l'état prêt conserve les anciennes données avec `error`. */
export type LoadState<T> =
  | { status: 'loading' }
  | { status: 'ready'; value: T; error?: string }
  | { status: 'engine-unavailable' }
  | { status: 'error'; message: string };

/** Projet de l'utilisateur (forme des listes `/api/projects`). */
export interface ProjectInfo {
  metadata: { name: string };
  spec?: { repoUrl?: string; defaultBranch?: string | null } | null;
  status?: { cloned?: boolean; lastFetch?: string | null } | null;
}

/** Sandbox de l'utilisateur (forme des listes `/api/sandboxes`). */
export interface SandboxInfo {
  metadata: { name: string };
  spec: { project: string };
  status?: { phase?: string | null } | null;
}

/** Sandbox avec sa phase en direct (le flux d'états prime sur le statut lu). */
export interface SandboxView extends SandboxInfo {
  phase: string | null;
}

/** Run d'une liste. `project` est porté par les lectures fusionnées (une lecture par
 *  projet de l'utilisateur) ; les lectures ciblées (projet ou sandbox nommés) viennent
 *  d'une seule source et ne portent pas de projet redondant. */
export interface DashboardRun extends RunSummary {
  project?: string;
}

/** Dépendances injectables (tests) ; sinon le client HTTP de l'app. */
export interface DashboardDataDeps {
  client?: ApiClient;
  workflows?: WorkflowsClient;
}

/** Les données partagées d'un tableau (`useDashboardData.sdd`, `Exposes`). */
export interface DashboardData {
  context: DashboardContext;
  /** Compteur de tours de chat : incrémenté par chaque `refreshAfterTurn()` ; les
   *  widgets l'observent pour relire leurs propres données (`useDashboardData.sdd`,
   *  `Exposes` — lecture seule). */
  turns: Readonly<Ref<number>>;
  /** Liste des projets, relue sur chaque événement `project` du flux. */
  projects(): Ref<LoadState<ProjectInfo[]>>;
  /** État de clonage d'un projet (relue sur chaque événement `project` du flux). */
  project(name: string): Ref<LoadState<ProjectInfo>>;
  /** Sandboxes, phases en direct ; sans projet, toutes. */
  sandboxes(project?: string): Ref<LoadState<SandboxView[]>>;
  workflows(project: string): Ref<LoadState<WorkflowSummary[]>>;
  /** Runs (14 jours, 50 au plus). Sans projet ni sandbox : une lecture par projet de
   *  l'utilisateur, fusionnées et triées du plus récent au plus ancien, chaque run portant
   *  son projet ; un projet en échec n'efface pas les autres. */
  runs(target?: { project?: string; sandbox?: string }): Ref<LoadState<DashboardRun[]>>;
  /** Santé du code d'une sandbox (relais de l'app `GET /api/sandboxes/{name}/code-health`). */
  codeHealth(sandbox: string): Ref<LoadState<HealthState>>;
  /** Relit la clé (`projects`, `project:<nom>`, `sandboxes`, `workflows:<projet>`,
   *  `runs:project:<nom>` / `runs:sandbox:<nom>` / `runs:all`, `code-health:<nom>`). */
  refresh(key: string): Promise<void>;
  /** Relit les clés `workflows:*` et `runs:*` déjà lues (fin d'un tour de chat :
   *  `DashboardScreen.sdd`). Les autres clés ne sont pas relues. Incrémente le
   *  compteur `turns`, que les widgets observent pour relire leurs propres données. */
  refreshAfterTurn(): Promise<void>;
}

/** Une clé de données : son état (valeur typée par l'accèsseur), sa requête en cours
 *  (dédoublonnée), sa minuterie, sa relance conditionnelle après lecture, et si elle a
 *  déjà été lue une fois (`hadData` : une relecture n'affiche jamais `loading`). */
interface Entry {
  state: Ref<LoadState<unknown>>;
  loader: (() => Promise<unknown>) | null;
  inflight: Promise<void> | null;
  timer: ReturnType<typeof setInterval> | ReturnType<typeof setTimeout> | undefined;
  postLoad: ((entry: Entry) => void) | null;
  hadData: boolean;
}

/** Liste `/api/projects` ou `/api/sandboxes` : tableau nu ou page. */
async function fetchList<T>(client: ApiClient, path: string): Promise<T[]> {
  const res = await client.get<T[] | { items: T[] }>(path);
  return Array.isArray(res) ? res : (res.items ?? []);
}

/** Étale un `LoadState` en transformant sa valeur prête (l'erreur d'une relecture en
 *  échec accompagne les anciennes données : elle est conservée). */
function mapState<T, U>(state: Ref<LoadState<T>>, fn: (value: T) => U): Ref<LoadState<U>> {
  return computed(() => {
    const s = state.value;
    if (s.status !== 'ready') return s;
    return s.error === undefined
      ? { status: 'ready' as const, value: fn(s.value) }
      : { status: 'ready' as const, value: fn(s.value), error: s.error };
  });
}

const key = 'vanyline:dashboard-data';

/** Crée le store des données d'un tableau (`provideDashboardData`, `useDashboardData`). */
export function provideDashboardData(
  context: DashboardContext,
  deps: DashboardDataDeps = {},
): DashboardData {
  const client = deps.client ?? createApiClient();
  const workflows: WorkflowsClient = deps.workflows ?? createWorkflowsClient(client);
  const entries = new Map<string, Entry>();
  /** Tours de chat terminés : incrémenté par `refreshAfterTurn()` ; les widgets
   *  l'observent pour relire leurs propres données (`useDashboardData.sdd`, `Exposes`). */
  const turns = ref(0);

  function entryFor(keyName: string): Entry {
    const existing = entries.get(keyName);
    if (existing !== undefined) return existing;
    const fresh: Entry = {
      state: ref({ status: 'loading' }),
      loader: null,
      inflight: null,
      timer: undefined,
      postLoad: null,
      hadData: false,
    };
    entries.set(keyName, fresh);
    return fresh;
  }

  function clearTimer(entry: Entry): void {
    if (entry.timer !== undefined) {
      clearInterval(entry.timer as ReturnType<typeof setInterval>);
      clearTimeout(entry.timer as ReturnType<typeof setTimeout>);
      entry.timer = undefined;
    }
  }

  function fail(err: unknown): LoadState<never> {
    if (err instanceof EngineUnavailable) return { status: 'engine-unavailable' };
    return { status: 'error', message: err instanceof ApiError ? err.message : String(err) };
  }

  /** Message d'échec affichable (relecture d'une clé déjà lue : les anciennes données
   *  sont conservées avec l'erreur, `useDashboardData.sdd`). */
  function failMessage(err: unknown): string {
    if (err instanceof EngineUnavailable) return 'Moteur de workflow indisponible';
    return err instanceof ApiError ? err.message : String(err);
  }

  /** Lecture dédoublonnée : une requête en cours sert tous les demandeurs ; une clé prête
   *  n'est relue que sur `force` (action de l'utilisateur, événement du flux, minuterie).
   *  Relecture SANS squelette (`useDashboardData.sdd`) : `loading` n'existe que tant que
   *  la clé n'a encore jamais été lue ; une relecture d'une clé déjà prête garde les
   *  données affichées jusqu'à l'arrivée des nouvelles — en cas d'échec, les anciennes
   *  données et l'erreur. */
  function load(entry: Entry, force: boolean): Promise<void> {
    if (entry.inflight !== null) return entry.inflight;
    if (!force && entry.state.value.status === 'ready') return Promise.resolve();
    if (entry.loader === null) return Promise.resolve();
    if (!entry.hadData) entry.state.value = { status: 'loading' };
    const loader = entry.loader;
    const previous = entry.state.value;
    const pending = (async () => {
      try {
        const value = await loader();
        entry.hadData = true;
        entry.state.value = { status: 'ready', value };
      } catch (err) {
        if (entry.hadData && previous.status === 'ready') {
          entry.state.value = { status: 'ready', value: previous.value, error: failMessage(err) };
        } else {
          entry.state.value = fail(err);
        }
      } finally {
        entry.inflight = null;
      }
      entry.postLoad?.(entry);
    })();
    entry.inflight = pending;
    return pending;
  }

  /** Entrée prête à lire ; la première lecture part immédiatement. */
  function ensure(
    keyName: string,
    loader: () => Promise<unknown>,
    postLoad?: (entry: Entry) => void,
  ): Entry {
    const entry = entryFor(keyName);
    if (entry.loader === null) {
      entry.loader = loader;
      entry.postLoad = postLoad ?? null;
      void load(entry, false);
    }
    return entry;
  }

  // --- Minuteries : runs actifs et santé du code -----------------------------

  function scheduleRunsPoll(entry: Entry): void {
    clearTimer(entry);
    const s = entry.state.value;
    if (s.status !== 'ready') return;
    const runs = s.value as DashboardRun[];
    if (runs.some((r) => ACTIVE_RUN_STATES.has(r.status.state))) {
      entry.timer = setInterval(() => void load(entry, true), RUNS_POLL_MS);
    }
  }

  function scheduleHealthPoll(entry: Entry): void {
    clearTimer(entry);
    if (document.visibilityState === 'hidden') return;
    const s = entry.state.value;
    const health = s.status === 'ready' ? (s.value as HealthState) : null;
    const busy = health !== null && (health.phase === 'computing' || health.phase === 'stale');
    entry.timer = setTimeout(() => void load(entry, true), busy ? HEALTH_BUSY_MS : HEALTH_IDLE_MS);
  }

  function onVisibilityChange(): void {
    for (const [keyName, entry] of entries) {
      if (!keyName.startsWith('code-health:')) continue;
      if (document.visibilityState === 'hidden') {
        clearTimer(entry);
      } else {
        void load(entry, true).then(() => scheduleHealthPoll(entry));
      }
    }
  }

  let visibilityBound = false;
  function bindVisibility(): void {
    if (visibilityBound) return;
    visibilityBound = true;
    document.addEventListener('visibilitychange', onVisibilityChange);
  }

  // --- Chargeurs ---------------------------------------------------------------

  const loadProjects = (): Promise<ProjectInfo[]> => fetchList<ProjectInfo>(client, '/api/projects');

  const runsFor = (project: string): Promise<DashboardRun[]> =>
    workflows.listProjectRuns(project, RUNS_WINDOW).then((runs) =>
      runs.map((r) => ({ ...r, project })),
    );

  const runsAll = async (): Promise<DashboardRun[]> => {
    const projectsEntry = ensure('projects', loadProjects);
    await (projectsEntry.inflight ?? Promise.resolve());
    const ps = projectsEntry.state.value;
    if (ps.status !== 'ready') {
      throw new ApiError(0, undefined, 'liste des projets illisible');
    }
    const names = (ps.value as ProjectInfo[]).map((p) => p.metadata.name);
    const results = await Promise.allSettled(names.map((name) => runsFor(name)));
    const merged: DashboardRun[] = [];
    let sawEngine = false;
    let sawError = false;
    for (const r of results) {
      if (r.status === 'fulfilled') merged.push(...r.value);
      else if (r.reason instanceof EngineUnavailable) sawEngine = true;
      else sawError = true;
    }
    if (merged.length === 0) {
      if (sawEngine) throw new EngineUnavailable('Moteur de workflow indisponible');
      if (sawError) throw new ApiError(0, undefined, 'runs illisibles');
    }
    merged.sort((a, b) => b.started_at.localeCompare(a.started_at));
    return merged;
  };

  // --- Store -------------------------------------------------------------------

  const onProjectEvent = (): void => {
    void load(entryFor('projects'), true);
    for (const [keyName, entry] of entries) {
      if (keyName.startsWith('project:')) void load(entry, true);
    }
  };
  const onSandboxEvent = (): void => {
    const entry = entries.get('sandboxes');
    if (entry !== undefined) void load(entry, true);
  };
  registerProjectRefresh(onProjectEvent);
  registerRefresh(onSandboxEvent);

  const data: DashboardData = {
    context,
    turns,

    projects() {
      return ensure('projects', loadProjects).state as Ref<LoadState<ProjectInfo[]>>;
    },

    project(name) {
      return ensure(`project:${name}`, () =>
        client.get<ProjectInfo>(`/api/projects/${encodeURIComponent(name)}`),
      ).state as Ref<LoadState<ProjectInfo>>;
    },

    sandboxes(project) {
      const entry = ensure('sandboxes', () => fetchList<SandboxInfo>(client, '/api/sandboxes'));
      return mapState(entry.state as Ref<LoadState<SandboxInfo[]>>, (list) =>
        list
          .filter((s) => project === undefined || s.spec.project === project)
          .map((s) => ({
            ...s,
            phase: sandboxPhases.value.get(s.metadata.name) ?? s.status?.phase ?? null,
          })),
      );
    },

    workflows(project) {
      return ensure(`workflows:${project}`, () => workflows.listWorkflows(project)).state as Ref<
        LoadState<WorkflowSummary[]>
      >;
    },

    runs(target) {
      if (target?.project !== undefined) {
        const project = target.project;
        return ensure(`runs:project:${project}`, () => runsFor(project), scheduleRunsPoll).state as Ref<
          LoadState<DashboardRun[]>
        >;
      }
      if (target?.sandbox !== undefined) {
        const sandbox = target.sandbox;
        // L'interrogation 10 s tant qu'un run est actif vaut aussi pour les runs d'une
        // sandbox (`useDashboardData.sdd`, « Interrogation des runs »).
        return ensure(
          `runs:sandbox:${sandbox}`,
          () => workflows.listSandboxRuns(sandbox, RUNS_WINDOW),
          scheduleRunsPoll,
        ).state as Ref<LoadState<DashboardRun[]>>;
      }
      return ensure('runs:all', runsAll, scheduleRunsPoll).state as Ref<LoadState<DashboardRun[]>>;
    },

    codeHealth(sandbox) {
      bindVisibility();
      return ensure(`code-health:${sandbox}`, () => workflows.getCodeHealth(sandbox), scheduleHealthPoll)
        .state as Ref<LoadState<HealthState>>;
    },

    async refresh(keyName) {
      const entry = entries.get(keyName);
      if (entry === undefined) return;
      await load(entry, true);
    },

    async refreshAfterTurn() {
      // Fin d'un tour de chat (`DashboardScreen.sdd`) : les workflows et les runs déjà
      // lus sont relus (sans squelette) ; les autres clés ne le sont pas. Le compteur
      // `turns` est incrémenté : les widgets qui l'observent relisent leurs propres
      // données (ex. les groupes de `ProjectsWidget`).
      turns.value += 1;
      const targets = [...entries.entries()].filter(
        ([keyName]) => keyName.startsWith('workflows:') || keyName.startsWith('runs:'),
      );
      await Promise.all(targets.map(([, entry]) => load(entry, true)));
    },
  };

  // Fourni aux widgets (`useDashboardData`) quand on est dans un setup d'écran.
  if (getCurrentInstance() !== null) {
    provide(key, data);
  }

  if (getCurrentScope() !== null) {
    onScopeDispose(() => {
      for (const entry of entries.values()) clearTimer(entry);
      if (visibilityBound) {
        document.removeEventListener('visibilitychange', onVisibilityChange);
        visibilityBound = false;
      }
      unregisterProjectRefresh(onProjectEvent);
      unregisterRefresh(onSandboxEvent);
    });
  }

  return data;
}

/** Le store des données du tableau courant (`useDashboardData.sdd`, `Exposes`). À appeler
 *  dans un widget monté sous `provideDashboardData`. */
export function useDashboardData(): DashboardData {
  const data = inject<DashboardData | null>(key, null);
  if (data === null) {
    throw new Error("useDashboardData : aucun tableau n'a fourni ses données (provideDashboardData)");
  }
  return data;
}