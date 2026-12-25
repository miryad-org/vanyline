/**
 * Spec : `ide.sdd` — Scenario « la santé du code en onglet lit les données de la
 * sandbox » (lot 0.1.1-alpha.2 « santé du code en onglet : la coquille fournit le
 * contexte de données »).
 *
 * Ce fichier monte IdeShell AVEC LE VRAI `CodeHealthWidget` (non substitué — d'où
 * un fichier séparé : `IdeShell.spec.ts` stubbe ce widget globalement via
 * `vi.mock`, propre à son fichier) et SANS mocker `../api/workflowsClient` : le
 * client réel doit lire `GET /api/sandboxes/sb/code-health` via `globalThis.fetch`
 * — c'est le contrat du Scenario. Les panneaux lourds (Explorer, Editor,
 * Terminal, Chat…) restent stubbés : le contrat testé est le CÂBLAGE de données
 * de la coquille (`provideDashboardData`), pas le rendu de ces panneaux.
 */
import { mount } from '@vue/test-utils';
import type { VueWrapper } from '@vue/test-utils';
import { nextTick } from 'vue';
import { createMemoryHistory, createRouter } from 'vue-router';
import type { HealthReport, HealthState } from '@vanyline/protocol';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import IdeShell from './IdeShell.vue';
import CodeHealthWidget from './dashboards/widgets/CodeHealthWidget.vue';
import { useIdeSession } from '../composables/useIdeSession';

// --- Mocks des dépendances d'infra et des panneaux lourds ----------------------

vi.mock('../api/lsp', () => ({
  getLspClient: vi.fn(async () => null),
  disposeLspClients: vi.fn(),
}));

const mockWs = { addEventListener: vi.fn(), removeEventListener: vi.fn() };

vi.mock('../api/sandboxWs', () => ({
  openSandboxWs: vi.fn(() => Promise.resolve(mockWs)),
  SandboxFsClient: class SandboxFsClient {
    constructor(ws: WebSocket) {
      this.ws = ws;
    }
    ws: WebSocket;
    onEvent = vi.fn();
  },
}));

vi.mock('./panels/editorAutosave', () => ({
  makeFileChangedHandler: vi.fn(() => () => {}),
  makeFlushRequestHandler: vi.fn(() => () => {}),
}));

vi.mock('./panels/editorLanguage', () => ({
  dirRootUri: vi.fn((path: string) => `file://${path}`),
}));

// Phases de sandbox (hub WS d'états) : Map vide — le Scenario ne dépend pas de
// la phase. Le mock porte TOUTS les exports consommés par `useDashboardData`
// (`registerProjectRefresh`, `registerRefresh`, …) : `provideDashboardData`
// les appelle au montage de la coquille.
const { sandboxPhases } = await vi.hoisted(async () => {
  const { ref } = await import('vue');
  return { sandboxPhases: ref(new Map<string, string>()) };
});

vi.mock('../composables/useSandboxState', () => ({
  useSandboxState: () => ({ phases: sandboxPhases, connected: { value: true } }),
  sandboxPhases,
  registerRefresh: vi.fn(),
  unregisterRefresh: vi.fn(),
  registerProjectRefresh: vi.fn(),
  unregisterProjectRefresh: vi.fn(),
}));

// Stubs des panneaux lourds — ce fichier teste le CÂBLAGE de données de la
// coquille, pas le rendu de ces panneaux (leurs specs propres les couvrent).
vi.mock('./panels/Explorer.vue', async () => {
  const { defineComponent: dc, h: hj } = await import('vue');
  return { default: dc({ name: 'ExplorerStub', setup: () => () => hj('div') }) };
});

vi.mock('./panels/GitPanel.vue', async () => {
  const { defineComponent: dc, h: hj } = await import('vue');
  return { default: dc({ name: 'GitPanelStub', setup: () => () => hj('div') }) };
});

vi.mock('./panels/Editor.vue', async () => {
  const { defineComponent: dc, h: hj } = await import('vue');
  return { default: dc({ name: 'EditorStub', setup: () => () => hj('div') }) };
});

vi.mock('./panels/DiffView.vue', async () => {
  const { defineComponent: dc, h: hj } = await import('vue');
  return { default: dc({ name: 'DiffViewStub', setup: () => () => hj('div') }) };
});

vi.mock('./panels/Terminal.vue', async () => {
  const { defineComponent: dc, h: hj } = await import('vue');
  return { default: dc({ name: 'TerminalStub', setup: () => () => hj('div') }) };
});

vi.mock('./panels/Workflow.vue', async () => {
  const { defineComponent: dc, h: hj } = await import('vue');
  return { default: dc({ name: 'WorkflowStub', setup: () => () => hj('div') }) };
});

vi.mock('./panels/Chat.vue', async () => {
  const { defineComponent: dc, h: hj } = await import('vue');
  return { default: dc({ name: 'ChatStub', setup: () => () => hj('div') }) };
});

vi.mock('./dashboards/widgets/MemoryWidget.vue', async () => {
  const { defineComponent: dc, h: hj } = await import('vue');
  return { default: dc({ name: 'MemoryWidgetStub', setup: () => () => hj('div') }) };
});

vi.mock('./dashboards/widgets/ArtifactsWidget.vue', async () => {
  const { defineComponent: dc, h: hj } = await import('vue');
  return { default: dc({ name: 'ArtifactsWidgetStub', setup: () => () => hj('div') }) };
});

vi.mock('./dashboards/widgets/FeedWidget.vue', async () => {
  const { defineComponent: dc, h: hj } = await import('vue');
  return { default: dc({ name: 'FeedWidgetStub', setup: () => () => hj('div') }) };
});

// PAS de mock de `./dashboards/widgets/CodeHealthWidget.vue` : le Scenario
// exige le vrai widget (non substitué). PAS de mock de `../api/workflowsClient`
// non plus : le client réel lit `GET /api/sandboxes/sb/code-health`.

vi.mock('./common/MemoryFormDialog.vue', async () => {
  const { defineComponent: dc, h: hj } = await import('vue');
  return { default: dc({ name: 'MemoryFormDialogStub', setup: () => () => hj('div') }) };
});

vi.mock('./artifacts/ArtifactView.vue', async () => {
  const { defineComponent: dc, h: hj } = await import('vue');
  return { default: dc({ name: 'ArtifactViewStub', setup: () => () => hj('div') }) };
});

vi.mock('./workflows/RunDetail.vue', async () => {
  const { defineComponent: dc, h: hj } = await import('vue');
  return { default: dc({ name: 'RunDetailStub', setup: () => () => hj('div') }) };
});

vi.mock('./workflows/WorkflowEditor.vue', async () => {
  const { defineComponent: dc, h: hj } = await import('vue');
  return { default: dc({ name: 'WorkflowEditorStub', setup: () => () => hj('div') }) };
});

const { getMemory } = vi.hoisted(() => ({ getMemory: vi.fn() }));

vi.mock('../api/memoryClient', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../api/memoryClient')>()),
  getMemory,
}));

// --- API mockée au niveau `fetch` ----------------------------------------------

interface Call {
  method: string;
  url: string;
}

let calls: Call[] = [];

/** Réponse HTTP factice (le client HTTP ne lit que `ok`, `status`,
 *  `headers.get` et `json()` — cf. `StatusBar.spec.ts`). */
function jsonResponse(body: unknown, status = 200): Response {
  return {
    ok: status >= 200 && status < 300,
    status,
    headers: new Map([['content-type', 'application/json']]),
    json: () => Promise.resolve(body),
  } as unknown as Response;
}

/** Santé de la sandbox `sb` : statut réussi, couverture mesurée. */
function healthState(): HealthState {
  return {
    phase: 'fresh',
    report: {} as HealthReport,
    summary: { status: 'passed', coverage_percent: 82, files: [] },
    computed_at: 1,
  } as HealthState;
}

function mockApi(): void {
  calls = [];
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
    const url = String(input);
    const method = (init?.method ?? 'GET').toUpperCase();
    calls.push({ method, url });
    if (method === 'GET' && url === '/api/sandboxes/sb/code-health') {
      return jsonResponse(healthState());
    }
    return jsonResponse({ error: 'non mocké' }, 404);
  });
}

// --- Aide au montage ------------------------------------------------------------

async function flush(): Promise<void> {
  await nextTick();
  await new Promise((r) => setTimeout(r, 0));
}

function testRouter() {
  return createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/p/:projectName/s/:sandboxName', name: 'ide', component: { template: '<div />' } },
      {
        path: '/p/:projectName/s/:sandboxName/overview',
        name: 'sandbox-overview',
        component: { template: '<div />' },
      },
    ],
  });
}

let current: VueWrapper | undefined;

beforeEach(() => {
  localStorage.clear();
  mockApi();
});

afterEach(() => {
  if (current?.exists()) current.unmount();
  current = undefined;
  vi.restoreAllMocks();
});

describe('IdeShell — la santé du code en onglet lit les données de la sandbox (ide.sdd 0.1.1-alpha.2)', () => {
  it('avec le vrai widget : le contexte de données est fourni par la coquille, l\'endpoint de la sandbox est lu, aucune « Panneau indisponible »', async () => {
    // Given l'IDE de la sandbox `sb` du projet `foo`, avec le vrai widget de santé.
    current = mount(IdeShell, {
      props: { sandboxName: 'sb', projectName: 'foo' },
      global: { plugins: [testRouter()] },
    });
    await flush();

    // When « Affichage » puis « Santé du code » (action enregistrée par la
    // coquille — le menu global `MenuBar` la déclenche, cf. `useIdeSession`).
    const { ideActions } = useIdeSession();
    expect(typeof ideActions.value.showCodeHealth).toBe('function');
    ideActions.value.showCodeHealth!();
    await flush();
    await flush();

    // Then le widget lit `GET /api/sandboxes/sb/code-health` : le client réel
    // (non mocké) passe par `fetch`, et la clé lue est bien celle de `sb`.
    expect(calls).toContainEqual({ method: 'GET', url: '/api/sandboxes/sb/code-health' });

    // …et aucune « Panneau indisponible » n'est affichée : la coquille fournit
    // elle-même le contexte de données que les widgets attendent
    // (`provideDashboardData`) — le vrai widget se rend et affiche la santé lue.
    expect(current.text()).not.toContain('Panneau indisponible');
    const widget = current.findComponent(CodeHealthWidget);
    expect(widget.exists()).toBe(true);
    expect(widget.props('sandbox')).toBe('sb');
    expect(current.find('[data-widget="code-health"]').exists()).toBe(true);
    expect(current.get('[data-test="health-status"]').text()).toBe('Réussi');
  });
});