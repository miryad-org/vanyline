/**
 * Spec : `SpecddWidget.sdd` (FR-4 : « un onglet de l'IDE (menu « Affichage ») et
 * un widget de tableau de bord », sur le modèle de la santé du code) — Scenario
 * du câblage : « Affichage > Spécifications » ouvre un onglet du centre qui rend
 * le VRAI `SpecddWidget`, lequel lit les éléments ouverts par le relais de l'app
 * (`GET /api/sandboxes/{name}/specdd`) avec le contexte de la sandbox.
 *
 * Même patron que `IdeShellCodeHealth.spec.ts` : IdeShell monté avec le vrai
 * widget (non substitué), `fetch` mocké au niveau global, panneaux lourds stubés.
 */
import { mount } from '@vue/test-utils';
import type { VueWrapper } from '@vue/test-utils';
import { nextTick } from 'vue';
import { createMemoryHistory, createRouter } from 'vue-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import IdeShell from './IdeShell.vue';
import SpecddWidget from './dashboards/widgets/SpecddWidget.vue';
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

// Stubs des panneaux lourds — ce fichier teste le CÂBLAGE de l'onglet, pas le
// rendu de ces panneaux (leurs specs propres les couvrent).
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

// PAS de mock de `./dashboards/widgets/SpecddWidget.vue` : le Scenario exige le
// vrai widget (non substitué). PAS de mock de `../api/client` non plus : le client
// réel lit `GET /api/sandboxes/sb/specdd` via `globalThis.fetch`.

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
 *  `headers.get` et `json()`). */
function jsonResponse(body: unknown, status = 200): Response {
  return {
    ok: status >= 200 && status < 300,
    status,
    headers: new Map([['content-type', 'application/json']]),
    json: () => Promise.resolve(body),
  } as unknown as Response;
}

function mockApi(): void {
  calls = [];
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
    const url = String(input);
    const method = (init?.method ?? 'GET').toUpperCase();
    calls.push({ method, url });
    if (method === 'GET' && url === '/api/sandboxes/sb/specdd') {
      return jsonResponse({
        items: [
          {
            kind: 'task_open',
            path: 'app/src/a.rs',
            line: 3,
            component: 'app',
            title: 'A',
            text: 'tâche ouverte',
            id: null,
          },
        ],
        unreadable: [],
      });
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

describe('IdeShell — les spécifications en onglet (SpecddWidget.sdd, FR-4)', () => {
  it('« Spécifications » ouvre un onglet qui rend le widget et lit GET /api/sandboxes/sb/specdd', async () => {
    // Given l'IDE de la sandbox `sb` du projet `foo`.
    current = mount(IdeShell, {
      props: { sandboxName: 'sb', projectName: 'foo' },
      global: { plugins: [testRouter()] },
    });
    await flush();

    // When « Affichage » puis « Spécifications » (action enregistrée par la
    // coquille — le menu global `MenuBar` la déclenche, cf. `useIdeSession`).
    const { ideActions } = useIdeSession();
    expect(typeof ideActions.value.showSpecdd).toBe('function');
    ideActions.value.showSpecdd!();
    await flush();
    await flush();

    // Then le widget lit `GET /api/sandboxes/sb/specdd` : le client réel (non
    // mocké) passe par `fetch`, et la clé lue est bien celle de `sb`.
    expect(calls).toContainEqual({ method: 'GET', url: '/api/sandboxes/sb/specdd' });

    // …et le vrai widget est rendu dans l'onglet, avec la sandbox de l'IDE.
    const widget = current.findComponent(SpecddWidget);
    expect(widget.exists()).toBe(true);
    expect(widget.props('sandbox')).toBe('sb');
    expect(current.find('[data-widget="specdd"]').exists()).toBe(true);
    expect(current.text()).toContain('tâche ouverte');
    expect(current.text()).not.toContain('Panneau indisponible');
  });

  it('le rouvrir depuis le menu active l\'onglet existant (jamais de doublon)', async () => {
    current = mount(IdeShell, {
      props: { sandboxName: 'sb', projectName: 'foo' },
      global: { plugins: [testRouter()] },
    });
    await flush();

    const { ideActions } = useIdeSession();
    ideActions.value.showSpecdd!();
    await flush();
    ideActions.value.showSpecdd!();
    await flush();

    expect(current.findAllComponents(SpecddWidget)).toHaveLength(1);
  });
});