/**
 * Spec : `ide.sdd` — sections « Coquille (IdeLayout) », « CENTRE »,
 * « Documents (ideDocuments.ts) », « Contrats des provide » et Scenarios
 * `ouvrir_un_fichier`, `fermeture_d_un_document_modifie` (le garde « plus de
 * docking » vit dans `ide.guard.spec.ts`).
 *
 * Refonte du 2026-12-19 : la coquille est `IdeLayout` (mise en page par
 * slots) alimentée par `useIdeDocuments()` (état des documents ouverts) —
 * plus aucune bibliothèque de docking. Les panneaux lourds (Explorer,
 * GitPanel, Editor, DiffView, Terminal, Workflow) sont remplacés par des
 * stubs via `vi.mock` : ce contrat teste le CÂBLAGE d'`IdeShell` (documents,
 * provides, terminaux, actions de menu, démontage), pas le rendu de ces
 * panneaux.
 *
 * jsdom : `ResizeObserver` absent (garde par `typeof` dans IdeLayout),
 * `localStorage` disponible (vidé avant chaque test).
 */
import { mount } from '@vue/test-utils';
import type { VueWrapper } from '@vue/test-utils';
import { nextTick } from 'vue';
import { createMemoryHistory, createRouter } from 'vue-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import IdeShell from './IdeShell.vue';
import IdeLayout from './IdeLayout.vue';
import IdeTabs, { docPanelId } from './IdeTabs.vue';
import Editor from './panels/Editor.vue';
import DiffView from './panels/DiffView.vue';
import Terminal from './panels/Terminal.vue';
import AssistantPanel from './shell/AssistantPanel.vue';
// Lot IDE-C : composants d'onglets de ressource (stubbés ci-dessus — les
// assertions lisent leurs props via findComponent). Depuis la refonte
// « mémoire éditée dans un onglet » (ide.sdd), c'est `panels/MemoryEditor.vue`
// qui porte l'édition d'une mémoire — plus `common/MemoryFormDialog.vue`.
import MemoryEditor from './panels/MemoryEditor.vue';
import MarkdownPreview from './panels/MarkdownPreview.vue';
import ImagePreview from './panels/ImagePreview.vue';
import ArtifactView from './artifacts/ArtifactView.vue';
import RunDetail from './workflows/RunDetail.vue';
import WorkflowEditor from './workflows/WorkflowEditor.vue';
import CodeHealthWidget from './dashboards/widgets/CodeHealthWidget.vue';
import type { IdeDocument } from './ideDocuments';
import type { AttachmentsRegistry } from '@vanyline/ui';
import { clearIdeActions, registerIdeActions, useIdeSession } from '../composables/useIdeSession';
import ideShellSource from './IdeShell.vue?raw';
import ideLayoutSource from './IdeLayout.vue?raw';

// --- Mocks des dépendances d'infra et des modules lourds ----------------------

const { getLspClient, disposeLspClients } = vi.hoisted(() => ({
  getLspClient: vi.fn(async () => null),
  disposeLspClients: vi.fn(),
}));

vi.mock('../api/lsp', () => ({
  getLspClient,
  disposeLspClients,
}));

const mockWs = { addEventListener: vi.fn(), removeEventListener: vi.fn() };

const { openSandboxWs, SandboxFsClient, fsOnEvent } = vi.hoisted(() => {
  const onEventSpy = vi.fn();
  return {
    openSandboxWs: vi.fn(() => Promise.resolve(mockWs)),
    fsOnEvent: onEventSpy,
    SandboxFsClient: class SandboxFsClient {
      constructor(ws: WebSocket) {
        this.ws = ws;
      }
      ws: WebSocket;
      onEvent = onEventSpy;
    },
  };
});

vi.mock('../api/sandboxWs', () => ({
  openSandboxWs,
  SandboxFsClient,
}));

vi.mock('./panels/editorAutosave', () => ({
  makeFileChangedHandler: vi.fn(() => () => {}),
  makeFlushRequestHandler: vi.fn(() => () => {}),
}));

vi.mock('./panels/editorLanguage', () => ({
  dirRootUri: vi.fn((path: string) => `file://${path}`),
}));

// Phases de sandbox (hub WS d'états) : un Map réactif fixé par test, avant le
// montage — même pattern que Workflow.spec.ts, mais en vrai `ref` pour pouvoir
// changer la phase APRÈS le montage (document déjà ouvert non démonté).
const { sandboxPhases } = await vi.hoisted(async () => {
  const { ref } = await import('vue');
  return { sandboxPhases: ref(new Map<string, string>()) };
});

vi.mock('../composables/useSandboxState', () => ({
  useSandboxState: () => ({ phases: sandboxPhases, connected: { value: true } }),
  // Exports consommés par `provideDashboardData` (monté par IdeShell depuis
  // 0.1.1-alpha.2 — Scenario « la santé du code en onglet lit les données de
  // la sandbox ») : le store s'inscrit aux rafraîchissements projet/sandbox.
  sandboxPhases,
  registerRefresh: vi.fn(),
  unregisterRefresh: vi.fn(),
  registerProjectRefresh: vi.fn(),
  unregisterProjectRefresh: vi.fn(),
}));

// --- Valeurs capturées par les stubs ------------------------------------------

const captured = vi.hoisted(() => ({
  openFile: undefined as ((path: string) => void) | undefined,
  closeFile: undefined as ((path: string) => void) | undefined,
  openDiff: undefined as ((path: string, staged?: boolean) => void) | undefined,
  /** Ouvreur injecté `open-preview` (ide.sdd, Scenario « aperçu depuis
   *  l'arborescence ») capté par le stub de l'Explorer : les tests
   *  l'appellent comme le ferait le menu contextuel d'un fichier markdown
   *  (« Ouvrir l'aperçu »). */
  openPreview: undefined as ((path: string) => void) | undefined,
  projectName: undefined as unknown,
  /** Ouvreur injecté `ide-open` (ide.sdd 0.1.1) capté par les stubs de widgets :
   *  les tests l'appellent comme le ferait un widget (« Modifier » une mémoire,
   *  choisir un artefact, sélectionner un run). */
  ideOpen: undefined as
    | ((kind: 'memory' | 'artifact' | 'workflow' | 'run', key: string, title?: string) => void)
    | undefined,
  /** Compteur `memory-version` fourni par IdeShell et injecté par le stub du
   *  widget Mémoire (ide.sdd, Scenario « le titre suit un renommage ») : un
   *  enregistrement réussi depuis un onglet mémoire l'incrémente — le widget
   *  relit sa liste. */
  memoryVersion: undefined as { value: number } | undefined,
  /** Valeurs de la prop `line` reçues par le stub d'Editor, dans l'ordre des
   *  rendus (« Ouvrir à une position », ide.sdd : la position est une commande
   *  à usage unique — IdeShell la retire une fois transmise, d'où la séquence
   *  et pas l'état final). */
  editorLineValues: [] as Array<number | undefined>,
  /** Registre du texte vivant fourni par IdeShell (ide.sdd, Scenario «
   *  l'aperçu suit la frappe »), capté par les stubs d'Editor et de
   *  MarkdownPreview : les tests le manipulent comme le feraient l'éditeur
   *  (publish/unpublish) et l'aperçu (lecture de `texts`). */
  previewTextSource: undefined as
    | {
        texts: Record<string, string>;
        publish: (path: string, text: string) => void;
        unpublish: (path: string) => void;
      }
    | undefined,
  /** Chemin reçu par le stub de MarkdownPreview (dernier onglet aperçu monté). */
  previewPath: undefined as string | undefined,
  /** Chemin reçu par le stub d'ImagePreview (ide.sdd, Scenario « visualiser
   *  une image » — dernier aperçu d'image monté). */
  imagePreviewPath: undefined as string | undefined,
  /** Chemins dont IdeShell a demandé le retour de focus DOM à l'éditeur
   *  (journalisé par le stub d'Editor à chaque incrémentation du jeton
   *  `focusToken`) — Scenario « aperçu — le focus reste à l'éditeur » : les
   *  trois points d'entrée de l'aperçu (bouton, menu d'onglet, arborescence
   *  — action injectée `open-preview`) rendent le focus à l'éditeur concerné. */
  focusedEditorPaths: [] as string[],
  /** Registre des pièces jointes fourni par IdeShell (`ide-attachments`,
   *  ide.sdd Scenario « envoyer la sélection à l'assistant ») : capté par le
   *  stub du Chat — l'éditeur l'injecte pour y attacher la sélection. */
  ideAttachments: undefined as AttachmentsRegistry | undefined,
  /** Action injectée `open-assistant` (idem Scenario) : ouvre la colonne
   *  d'assistant masquée quand l'éditeur envoie une sélection. */
  openAssistant: undefined as (() => void) | undefined,
}));

const terminalMounts = vi.hoisted(() => ({ count: 0 }));

// --- Stubs des panneaux lourds (vi.mock : résolu indépendamment du nom
//     inféré des SFC, contrairement à global.stubs) ------------------------------

vi.mock('./panels/Explorer.vue', async () => {
  const { defineComponent: dc, h: hj, inject: inj } = await import('vue');
  return {
    default: dc({
      name: 'ExplorerStub',
      setup() {
        // L'Explorer injecte exactement ce contrat (ide.sdd « Handles »).
        captured.openFile = inj('open-file', undefined) as ((path: string) => void) | undefined;
        captured.closeFile = inj('close-file', undefined) as ((path: string) => void) | undefined;
        // Scenario « aperçu depuis l'arborescence » (ide.sdd) : l'action
        // injectée `open-preview` du menu contextuel des fichiers markdown.
        captured.openPreview = inj('open-preview', undefined) as
          | ((path: string) => void)
          | undefined;
        return () => hj('div', { class: 'explorer-stub' });
      },
    }),
  };
});

vi.mock('./panels/GitPanel.vue', async () => {
  const { defineComponent: dc, h: hj, inject: inj } = await import('vue');
  return {
    default: dc({
      name: 'GitPanelStub',
      setup() {
        captured.openDiff = inj('open-diff', undefined) as
          | ((path: string, staged?: boolean) => void)
          | undefined;
        return () => hj('div', { class: 'git-stub' });
      },
    }),
  };
});

vi.mock('./panels/Editor.vue', async () => {
  const {
    defineComponent: dc,
    h: hj,
    watchEffect: we,
    inject: inj,
    watch: wa,
  } = await import('vue');
  return {
    default: dc({
      name: 'EditorStub',
      props: {
        path: { type: String, required: true },
        active: { type: Boolean, default: false },
        // « Ouvrir à une position » (ide.sdd) : IdeShell transmet la ligne
        // issue des paramètres de requête — le stub la déclare pour que les
        // tests la lisent.
        line: { type: Number, default: undefined },
        // Jeton de demande de focus DOM (ide.sdd, Scenario « aperçu — le
        // focus reste à l'éditeur ») : le vrai Editor rend le focus à
        // CodeMirror à chaque incrémentation ; le stub la journalise pour
        // tester le câblage d'IdeShell. PAS d'`expose` : la comparaison
        // d'identité des VM (« sans remontage ») exige le proxy complet.
        focusToken: { type: Number, default: 0 },
      },
      emits: ['dirty'],
      setup(props: { path: string; line?: number; focusToken: number }) {
        // Enregistre chaque valeur de `line` reçue (commande à usage unique :
        // IdeShell la retire après transmission — cf. `captured`).
        we(() => {
          captured.editorLineValues.push(props.line);
        });
        // Texte vivant de l'aperçu Markdown (ide.sdd, Scenario « l'aperçu
        // suit la frappe ») : le stub capte le registre fourni par IdeShell.
        captured.previewTextSource = inj('preview-text', undefined);
        // Chaque incrémentation du jeton journalise le chemin (watch SANS
        // `immediate` : le montage d'un éditeur rouvert avec un jeton déjà
        // positif ne journalise rien — commande à usage unique).
        wa(
          () => props.focusToken,
          () => {
            captured.focusedEditorPaths.push(props.path);
          },
        );
        return () => hj('div', { class: 'editor-stub' });
      },
    }),
  };
});

vi.mock('./panels/DiffView.vue', async () => {
  const { defineComponent: dc, h: hj } = await import('vue');
  return {
    default: dc({
      name: 'DiffViewStub',
      props: {
        path: { type: String, required: true },
        staged: { type: Boolean, default: false },
      },
      setup() {
        return () => hj('div', { class: 'diff-stub' });
      },
    }),
  };
});

vi.mock('./panels/Terminal.vue', async () => {
  const { defineComponent: dc, h: hj, onMounted: om } = await import('vue');
  return {
    default: dc({
      name: 'TerminalStub',
      // Scenario « exit ferme le terminal » (ide.sdd, tâche 0.2.0) : le vrai
      // Terminal émet `exit` quand le serveur annonce la fin du shell
      // (Close 1000 raison « exit ») ; le stub le déclare pour que les tests
      // déclenchent `vm.$emit('exit')` comme le ferait la trame du serveur.
      emits: ['exit'],
      setup() {
        // Compte les MONTAGES : le Scenario exige qu'un ajout de terminal ne
        // démonte pas le premier (Must not « ne pas remonter »).
        om(() => {
          terminalMounts.count += 1;
        });
        return () => hj('div', { class: 'terminal-stub' });
      },
    }),
  };
});

vi.mock('./panels/Workflow.vue', async () => {
  const { defineComponent: dc, h: hj, inject: inj } = await import('vue');
  return {
    default: dc({
      name: 'WorkflowStub',
      setup() {
        captured.projectName = inj('project-name', null);
        // Lot IDE-C : le panneau reçoit l'ouvreur `ide-open` (choisir un run
        // l'ouvre dans un onglet du centre).
        captured.ideOpen = inj('ide-open', undefined);
        return () => hj('div', { class: 'workflow-stub' });
      },
    }),
  };
});

// --- Lot IDE-C (ide.sdd 0.1.1) : stubs des widgets de ressource et des
//     contenus d'onglets — IdeShell teste le CÂBLAGE (provide `ide-open`,
//     documents `memory`/`artifact`/`workflow`/`run`/`health`), pas le rendu
//     de ces composants (propres specs).

vi.mock('./dashboards/widgets/MemoryWidget.vue', async () => {
  const { defineComponent: dc, h: hj, inject: inj } = await import('vue');
  return {
    default: dc({
      name: 'MemoryWidgetStub',
      setup() {
        captured.ideOpen = inj('ide-open', undefined);
        captured.memoryVersion = inj('memory-version', undefined);
        return () => hj('div', { class: 'memory-widget-stub' });
      },
    }),
  };
});

vi.mock('./dashboards/widgets/ArtifactsWidget.vue', async () => {
  const { defineComponent: dc, h: hj, inject: inj } = await import('vue');
  return {
    default: dc({
      name: 'ArtifactsWidgetStub',
      setup() {
        captured.ideOpen = inj('ide-open', undefined);
        return () => hj('div', { class: 'artifacts-widget-stub' });
      },
    }),
  };
});

vi.mock('./dashboards/widgets/FeedWidget.vue', async () => {
  const { defineComponent: dc, h: hj } = await import('vue');
  return {
    default: dc({
      name: 'FeedWidgetStub',
      setup() {
        return () => hj('div', { class: 'feed-widget-stub' });
      },
    }),
  };
});

vi.mock('./dashboards/widgets/CodeHealthWidget.vue', async () => {
  const { defineComponent: dc, h: hj } = await import('vue');
  return {
    default: dc({
      name: 'CodeHealthWidgetStub',
      props: {
        sandbox: { type: String, default: undefined },
        project: { type: String, default: undefined },
      },
      setup() {
        return () => hj('div', { class: 'code-health-stub' });
      },
    }),
  };
});

// Aperçu Markdown (ide.sdd, Scenarios « ouvrir l'aperçu à côté » et « l'aperçu
// suit la frappe ») : IdeShell teste le CÂBLAGE (registre du texte vivant
// fourni, document `preview:<chemin>` monté dans son groupe), pas le rendu de
// markdown-it — propre spec `panels/MarkdownPreview.spec.ts`.
vi.mock('./panels/MarkdownPreview.vue', async () => {
  const { defineComponent: dc, h: hj, inject: inj } = await import('vue');
  return {
    default: dc({
      name: 'MarkdownPreviewStub',
      props: {
        path: { type: String, required: true },
      },
      setup(props: { path: string }) {
        captured.previewPath = props.path;
        captured.previewTextSource = inj('preview-text', undefined);
        return () => hj('div', { class: 'markdown-preview-stub' });
      },
    }),
  };
});

// Aperçu d'images (ide.sdd, Scenario « visualiser une image ») : IdeShell
// teste le CÂBLAGE (un document `preview:<chemin>` d'image ou de SVG monte
// `panels/ImagePreview.vue` plutôt que `panels/MarkdownPreview.vue`), pas le
// rendu — propre spec `panels/ImagePreview.spec.ts`.
vi.mock('./panels/ImagePreview.vue', async () => {
  const { defineComponent: dc, h: hj } = await import('vue');
  return {
    default: dc({
      name: 'ImagePreviewStub',
      props: {
        path: { type: String, required: true },
      },
      setup(props: { path: string }) {
        captured.imagePreviewPath = props.path;
        return () => hj('div', { class: 'image-preview-stub' });
      },
    }),
  };
});

vi.mock('./panels/MemoryEditor.vue', async () => {
  const { defineComponent: dc, h: hj } = await import('vue');
  return {
    default: dc({
      name: 'MemoryEditorStub',
      props: {
        id: { type: String, required: true },
        project: { type: String, default: '' },
        title: { type: String, default: '' },
        body: { type: String, default: '' },
        // Scenario « Ctrl+S vise l'onglet actif » : IdeShell transmet si la
        // mémoire est l'onglet visible — seule l'instance active réclame
        // `saveActiveFile` (même contrat que `Editor.vue`).
        active: { type: Boolean, default: false },
      },
      // Scenario « le titre suit un renommage » : l'enregistrement réussi
      // émet `saved` avec le nouveau titre — IdeShell renomme l'onglet.
      emits: ['dirty', 'saved'],
      setup() {
        return () => hj('div', { class: 'memory-editor-stub' });
      },
    }),
  };
});

vi.mock('./artifacts/ArtifactView.vue', async () => {
  const { defineComponent: dc, h: hj } = await import('vue');
  return {
    default: dc({
      name: 'ArtifactViewStub',
      props: {
        projectName: { type: String, required: true },
        artifactId: { type: Number, required: true },
      },
      setup() {
        return () => hj('div', { class: 'artifact-view-stub' });
      },
    }),
  };
});

vi.mock('./workflows/RunDetail.vue', async () => {
  const { defineComponent: dc, h: hj } = await import('vue');
  return {
    default: dc({
      name: 'RunDetailStub',
      props: {
        runId: { type: String, required: true },
      },
      setup() {
        return () => hj('div', { class: 'run-detail-stub' });
      },
    }),
  };
});

vi.mock('./workflows/WorkflowEditor.vue', async () => {
  const { defineComponent: dc, h: hj } = await import('vue');
  return {
    default: dc({
      name: 'WorkflowEditorStub',
      props: {
        workflow: { type: Object, default: undefined },
        saving: { type: Boolean, default: false },
        error: { type: undefined, default: undefined },
      },
      emits: ['save', 'cancel'],
      setup() {
        return () => hj('div', { class: 'workflow-editor-stub' });
      },
    }),
  };
});

// --- Lot IDE-C : clients des onglets de ressource mockés (les lectures du
//     conteneur `memory:` / `workflow:` d'IdeShell ; les panneaux qui les
//     consomment sont stubbés ci-dessus).

const { getMemory } = vi.hoisted(() => ({ getMemory: vi.fn() }));

vi.mock('../api/memoryClient', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../api/memoryClient')>()),
  getMemory,
}));

const { wfClient } = vi.hoisted(() => {
  const client = {
    getWorkflow: vi.fn(),
    updateWorkflow: vi.fn(),
    listWorkflows: vi.fn(async () => []),
    listSandboxRuns: vi.fn(async () => []),
    listProjectRuns: vi.fn(async () => []),
  };
  return { wfClient: client };
});

vi.mock('../api/workflowsClient', () => ({
  createWorkflowsClient: () => wfClient,
  EngineUnavailable: class EngineUnavailable extends Error {},
}));

vi.mock('./panels/Chat.vue', async () => {
  const { defineComponent: dc, h: hj, inject: inj } = await import('vue');
  return {
    default: dc({
      name: 'ChatStub',
      setup() {
        // Scenario « envoyer la sélection à l'assistant » (ide.sdd) : le chat
        // du contexte sandbox reçoit le registre des pièces et l'action
        // d'ouverture de la colonne fournis par IdeShell.
        captured.ideAttachments = inj('ide-attachments', undefined);
        captured.openAssistant = inj('open-assistant', undefined);
        return () => hj('div', { class: 'chat-stub' });
      },
    }),
  };
});

// --- Aide au montage ------------------------------------------------------------

async function flush(): Promise<void> {
  await nextTick();
  await new Promise((r) => setTimeout(r, 0));
}

/** Dispatche un `keydown` sur `document.body` : l'écouteur des raccourcis de
 *  la coquille vit sur le `document` (ide.sdd « Raccourcis » amendé, Scenario
 *  `raccourcis_apres_repli`), jamais sur la seule racine de l'IDE. */
function pressOnDocument(key: string, init: KeyboardEventInit = {}): void {
  document.body.dispatchEvent(
    new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...init }),
  );
}

// Routeur mémoire : l'action `showOverview` (menu « Affichage » → « Vue
// d'ensemble », ide.sdd 0.1.1-alpha.2) mène à la route `sandbox-overview`
// (router.ts) ; les tests montent donc IdeShell avec un routeur minimal
// reprenant ces deux routes.
function testRouter() {
  return createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/', name: 'home', component: { template: '<div />' } },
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

async function mountShell(
  props: { sandboxName: string; projectName?: string } = { sandboxName: 'foo' },
  provides: Record<string | symbol, unknown> = {},
) {
  current = mount(IdeShell, { props, global: { plugins: [testRouter()], provide: provides } });
  await flush();
  return current;
}

beforeEach(() => {
  localStorage.clear();
  openSandboxWs.mockClear();
  openSandboxWs.mockResolvedValue(mockWs);
  fsOnEvent.mockClear();
  getLspClient.mockClear();
  disposeLspClients.mockClear();
  captured.openFile = undefined;
  captured.closeFile = undefined;
  captured.openDiff = undefined;
  captured.openPreview = undefined;
  captured.projectName = undefined;
  captured.ideOpen = undefined;
  captured.memoryVersion = undefined;
  captured.editorLineValues.length = 0;
  captured.previewTextSource = undefined;
  captured.previewPath = undefined;
  captured.imagePreviewPath = undefined;
  captured.focusedEditorPaths.length = 0;
  captured.ideAttachments = undefined;
  captured.openAssistant = undefined;
  terminalMounts.count = 0;
  sandboxPhases.value = new Map();
  getMemory.mockReset();
  wfClient.getWorkflow.mockReset();
  wfClient.updateWorkflow.mockReset();
});

afterEach(() => {
  if (current?.exists()) current.unmount();
  current = undefined;
  vi.restoreAllMocks();
});

describe('IdeShell — refonte sans bibliothèque de docking (ide.sdd)', () => {
  it('plus de bibliothèque de docking : aucune référence dans IdeShell.vue', () => {
    // Le garde global (`ide.guard.spec.ts`) interdit la chaîne littérale dans
    // les sources ; ce test par fichier la reconstruit pour vérifier
    // IdeShell.vue sans porter lui-même le mot interdit.
    const dockingLib = ['dock', 'view'].join('');
    expect(ideShellSource).not.toMatch(new RegExp(dockingLib, 'i'));
  });

  it('ouvrir_un_fichier : deux appels sur le même fichier puis un autre — deux onglets, un Editor par fichier, tous montés ; fermer tout ramène l\'état vide', async () => {
    const wrapper = await mountShell();

    captured.openFile!('src/main.rs');
    await flush();
    // Le même fichier ouvert deux fois : jamais de doublon, l'onglet est réactivé.
    captured.openFile!('src/main.rs');
    await flush();
    captured.openFile!('Cargo.toml');
    await flush();

    const tabs = wrapper.findComponent(IdeTabs);
    expect(tabs.findAll('.tab')).toHaveLength(2);
    expect(tabs.findAll('.tab-title').map((t) => t.text())).toEqual(['main.rs', 'Cargo.toml']);

    const editors = wrapper.findAllComponents(Editor);
    // Un Editor MONTÉ par fichier (les deux persistent, pas un seul actif).
    expect(editors).toHaveLength(2);
    expect(editors[0].props('path')).toBe('src/main.rs');
    expect(editors[1].props('path')).toBe('Cargo.toml');
    // Seul le dernier ouvert est actif.
    expect(editors[0].props('active')).toBe(false);
    expect(editors[1].props('active')).toBe(true);

    // Tous montés, l'inactif masqué par v-show (JAMAIS v-if : l'état — curseur,
    // défilement, historique — est conservé).
    const containers = wrapper.findAll('.ide-shell__document');
    expect(containers).toHaveLength(2);
    expect(containers[0].attributes('style') ?? '').toContain('display: none');
    expect(containers[1].attributes('style') ?? '').not.toContain('display: none');

    // Fermer les deux (action de menu « Ctrl+W » → closeActiveTab) ramène
    // l'état vide.
    const { ideActions } = useIdeSession();
    expect(typeof ideActions.value.closeActiveTab).toBe('function');
    ideActions.value.closeActiveTab!();
    await flush();
    ideActions.value.closeActiveTab!();
    await flush();

    expect(tabs.findAll('.tab')).toHaveLength(0);
    expect(wrapper.findAllComponents(Editor)).toHaveLength(0);
    expect(wrapper.find('.ide-shell__empty').text()).toBe('Ouvrez un fichier depuis l\'explorateur');
  });

  it('fermeture_d_un_document_modifie : confirmation demandée, refus → l\'onglet reste, acceptation → l\'onglet se ferme', async () => {
    const confirmSpy = vi.spyOn(window, 'confirm').mockReturnValue(false);
    const wrapper = await mountShell();
    captured.openFile!('src/main.rs');
    captured.openFile!('Cargo.toml');
    await flush();

    // Un éditeur signale une écriture autosave en attente → document modifié :
    // la marque apparaît sur l'onglet (le bouton de fermeture de l'onglet ACTIF
    // la remplace — contrat IdeTabs — d'où le second fichier ouvert).
    const editorMain = wrapper
      .findAllComponents(Editor)
      .find((e) => e.props('path') === 'src/main.rs')!;
    editorMain.vm.$emit('dirty', true);
    await flush();
    expect(wrapper.findComponent(IdeTabs).find('.dirty-dot').exists()).toBe(true);

    // Fermeture du document modifié : clic sur son onglet (activation), puis
    // son bouton de fermeture.
    const tabs = wrapper.findComponent(IdeTabs);
    await tabs.get('[data-doc-id="editor:src/main.rs"]').trigger('click');
    await flush();
    await tabs.get('[data-doc-id="editor:src/main.rs"] .tab-close').trigger('click');
    await flush();

    // Refus : la confirmation a été demandée et l'onglet reste.
    expect(confirmSpy).toHaveBeenCalledTimes(1);
    expect(tabs.findAll('.tab')).toHaveLength(2);
    expect(wrapper.findAllComponents(Editor)).toHaveLength(2);

    // Acceptation : l'onglet se ferme.
    confirmSpy.mockReturnValue(true);
    await tabs.get('[data-doc-id="editor:src/main.rs"] .tab-close').trigger('click');
    await flush();
    expect(tabs.findAll('.tab')).toHaveLength(1);
    expect(wrapper.findAllComponents(Editor)).toHaveLength(1);
  });

  // Scenario « un onglet modifié de l'IDE se déclare » (ide.sdd) : le déclarant
  // `vanyline.unsavedInput` répond vrai tant qu'un document l'est, et il est retiré
  // au démontage. Clé reprise de `frontend/src/uiActions.sdd`.
  it('Scenario: un onglet modifié de l\'IDE se déclare — vrai tant qu\'un document l\'est, retiré au démontage', async () => {
    const actifs = new Set<{ modifie: boolean }>();
    const port = vi.fn((estModifie: boolean) => {
      const entree = { modifie: estModifie };
      actifs.add(entree);
      return () => {
        actifs.delete(entree);
      };
    });
    const wrapper = await mountShell({ sandboxName: 'foo' }, { 'vanyline.unsavedInput': port });

    // Ouvrir un fichier : aucune saisie, rien de déclaré.
    captured.openFile!('src/main.rs');
    await flush();
    expect(port).not.toHaveBeenCalled();

    // Le stub d'éditeur signale une écriture → document modifié : déclaré vrai.
    const editorMain = wrapper
      .findAllComponents(Editor)
      .find((e) => e.props('path') === 'src/main.rs')!;
    editorMain.vm.$emit('dirty', true);
    await flush();
    expect(port).toHaveBeenCalledWith(true);
    expect(actifs.size).toBe(1);

    // Le document redevient propre : retrait.
    editorMain.vm.$emit('dirty', false);
    await flush();
    expect(actifs.size).toBe(0);

    // Nouveau document modifié puis démontage : retrait.
    editorMain.vm.$emit('dirty', true);
    await flush();
    expect(actifs.size).toBe(1);
    wrapper.unmount();
    expect(actifs.size).toBe(0);
  });

  it('open-diff crée un onglet « Diff · nom » avec le staged transmis', async () => {
    const wrapper = await mountShell();

    captured.openDiff!('src/main.rs', true);
    await flush();

    expect(wrapper.findComponent(IdeTabs).findAll('.tab-title').map((t) => t.text())).toEqual([
      'Diff · main.rs',
    ]);

    const diffs = wrapper.findAllComponents(DiffView);
    expect(diffs).toHaveLength(1);
    expect(diffs[0].props('path')).toBe('src/main.rs');
    expect(diffs[0].props('staged')).toBe(true);
  });

  it('open-file / close-file / open-diff fonctionnent via l\'inject des enfants (Explorer, GitPanel) et l\'API exposée', async () => {
    const wrapper = await mountShell();

    // Les trois provides sont bien des fonctions (contrats d'Explorer/GitPanel).
    expect(typeof captured.openFile).toBe('function');
    expect(typeof captured.closeFile).toBe('function');
    expect(typeof captured.openDiff).toBe('function');

    // open-file : réactive sans doublon.
    captured.openFile!('a.txt');
    await flush();
    captured.openFile!('a.txt');
    await flush();
    expect(wrapper.findComponent(IdeTabs).findAll('.tab')).toHaveLength(1);

    // close-file : ferme l'éditeur ET la diff d'un chemin.
    captured.openDiff!('a.txt');
    await flush();
    expect(wrapper.findComponent(IdeTabs).findAll('.tab')).toHaveLength(2);
    captured.closeFile!('a.txt');
    await flush();
    expect(wrapper.findComponent(IdeTabs).findAll('.tab')).toHaveLength(0);

    // L'API exposée d'IdeShell (closeFile, openDiff) est conservée.
    const vm = wrapper.vm as unknown as {
      closeFile: (path: string) => void;
      openDiff: (path: string, staged?: boolean) => void;
    };
    vm.openDiff('b.txt', false);
    await flush();
    expect(wrapper.findComponent(IdeTabs).findAll('.tab-title').map((t) => t.text())).toEqual([
      'Diff · b.txt',
    ]);
    vm.closeFile('b.txt');
    await flush();
    expect(wrapper.findComponent(IdeTabs).findAll('.tab')).toHaveLength(0);
  });

  it('le « + » ajoute un terminal sans démonter le premier ; le dernier terminal ne se ferme pas', async () => {
    const wrapper = await mountShell();

    // Toujours au moins un terminal.
    expect(wrapper.findAllComponents(Terminal)).toHaveLength(1);
    expect(terminalMounts.count).toBe(1);
    expect(wrapper.find('button[aria-label="Nouveau terminal"]').exists()).toBe(true);

    await wrapper.get('button[aria-label="Nouveau terminal"]').trigger('click');
    await flush();

    // Le second terminal est monté, le premier n'est PAS remonté.
    expect(wrapper.findAllComponents(Terminal)).toHaveLength(2);
    expect(terminalMounts.count).toBe(2);
    // Titre dans le role="tab" du sous-onglet (tâche F3 : plus de <button>
    // titre imbriqué dans le rôle tab).
    const subTabs = wrapper.findAll('.ide-shell__terminal-item [role="tab"]');
    expect(subTabs.map((t) => t.text())).toEqual(['Terminal', 'Terminal 2']);

    // Fermer le second terminal (aria-label « Fermer <titre> », ide.sdd
    // « Accessibilité des onglets »).
    await wrapper.get('button[aria-label="Fermer Terminal 2"]').trigger('click');
    await flush();
    expect(wrapper.findAllComponents(Terminal)).toHaveLength(1);
    expect(terminalMounts.count).toBe(2); // toujours pas de remontage

    // Le dernier terminal ne se ferme pas.
    await wrapper.get('button[aria-label="Fermer Terminal"]').trigger('click');
    await flush();
    expect(wrapper.findAllComponents(Terminal)).toHaveLength(1);
  });

  it('project-name fourni est réactif : le panneau Workflows suit le changement de projet', async () => {
    current = mount(IdeShell, {
      props: { sandboxName: 'foo', projectName: 'demo' },
      global: { plugins: [testRouter()] },
    });
    await flush();
    const injected = captured.projectName as { value: string };
    expect(injected).toBeTruthy();
    expect(injected.value).toBe('demo');
    await current.setProps({ projectName: 'autre' });
    expect(injected.value).toBe('autre');
  });

  it('le démontage appelle clearIdeActions et disposeLspClients', async () => {
    const wrapper = await mountShell({ sandboxName: 'sbx-dispose' });
    const { ideActions } = useIdeSession();
    expect(typeof ideActions.value.closeActiveTab).toBe('function');

    wrapper.unmount();

    expect(disposeLspClients).toHaveBeenCalledWith('sbx-dispose');
    expect(useIdeSession().ideActions.value).toEqual({});
  });

  it('crée un client /ws/fs partagé pour la sandbox et abonne file-changed / flush-request', async () => {
    await mountShell({ sandboxName: 'sbx' });

    expect(openSandboxWs).toHaveBeenCalledWith('sbx', '/ws/fs');
    expect(fsOnEvent).toHaveBeenCalledWith('file-changed', expect.any(Function));
    expect(fsOnEvent).toHaveBeenCalledWith('flush-request', expect.any(Function));
  });

});

// --- Tâche D8 : colonne d'assistant, raccourcis Ctrl+S / Ctrl+W, lien overview
//     (ide.sdd « COLONNE D'ASSISTANT », « Raccourcis », « Garde — lien vers la
//     vue d'ensemble » ; shell.sdd « Montage dans les écrans »).

describe('IdeShell — assistant et raccourcis (tâche D8)', () => {
  function assistantAside(wrapper: VueWrapper) {
    return wrapper.find('aside[role="complementary"][aria-label="Assistant"]');
  }

  it('monte la colonne d\'assistant À DROITE de la coquille, ouverte par défaut, avec le chat dedans', async () => {
    const wrapper = await mountShell();

    expect(wrapper.findComponent(AssistantPanel).exists()).toBe(true);
    const aside = assistantAside(wrapper);
    expect(aside.exists()).toBe(true);
    // Ouverte par défaut (stockage absent) : pas masquée.
    expect(aside.attributes('style') ?? '').not.toContain('display: none');
    // Le chat du contexte sandbox est monté dans le panneau.
    expect(aside.find('.chat-stub').exists()).toBe(true);

    // Même rangée flex que IdeLayout : les deux sont des enfants directs de la
    // rangée (le plein largeur masquera IdeLayout sans le démonter).
    const body = wrapper.get('.ide-shell__body');
    expect(body.element.children).toHaveLength(2);
    expect(aside.element.parentElement).toBe(body.element);
    expect(wrapper.get('.ide-layout').element.parentElement).toBe(body.element);
  });

  it('Ctrl+Alt+B masque la colonne (toujours montée) puis la rouvre ; la clé vanyline.assistant.open est écrite', async () => {
    const wrapper = await mountShell();

    // Masquée : l'aside reste dans le DOM (v-show), l'état est mémorisé.
    pressOnDocument('b', { ctrlKey: true, altKey: true });
    await flush();
    const aside = assistantAside(wrapper);
    expect(aside.exists()).toBe(true);
    expect(aside.attributes('style') ?? '').toContain('display: none');
    expect(localStorage.getItem('vanyline.assistant.open')).toBe('false');

    // Rouverte : de nouveau visible, état mémorisé.
    pressOnDocument('b', { ctrlKey: true, altKey: true });
    await flush();
    expect(assistantAside(wrapper).attributes('style') ?? '').not.toContain('display: none');
    expect(localStorage.getItem('vanyline.assistant.open')).toBe('true');
  });

  it('l\'état mémorisé « false » au chargement vaut fermé ; l\'action toggleAssistant (ideActions) inverse', async () => {
    localStorage.setItem('vanyline.assistant.open', 'false');
    const wrapper = await mountShell();
    expect(assistantAside(wrapper).attributes('style') ?? '').toContain('display: none');

    const { ideActions } = useIdeSession();
    expect(typeof ideActions.value.toggleAssistant).toBe('function');
    ideActions.value.toggleAssistant!();
    await flush();
    expect(assistantAside(wrapper).attributes('style') ?? '').not.toContain('display: none');
    expect(localStorage.getItem('vanyline.assistant.open')).toBe('true');
  });

  it('« Plein largeur » couvre les autres zones sans les démonter (IdeLayout et documents restent montés)', async () => {
    const wrapper = await mountShell();
    captured.openFile!('src/main.rs');
    await flush();

    await wrapper.get('aside[aria-label="Assistant"] .assistant-panel-full').trigger('click');
    await flush();

    // Le bouton bascule, l'état plein est mémorisé (clés du shell).
    expect(
      wrapper.get('aside[aria-label="Assistant"] .assistant-panel-full').attributes('aria-pressed'),
    ).toBe('true');
    expect(localStorage.getItem('vanyline.assistant.full')).toBe('true');

    // Les zones RESTENT DANS LE DOM (le masquage plein largeur est CSS, pas
    // démontage — Must not « ne pas remonter »).
    expect(wrapper.find('.ide-layout').exists()).toBe(true);
    expect(wrapper.findAllComponents(Editor)).toHaveLength(1);
    expect(wrapper.findComponent(IdeTabs).findAll('.tab')).toHaveLength(1);
  });

  it('Ctrl+S dispatché sur le document appelle ideActions.saveActiveFile', async () => {
    await mountShell();
    const save = vi.fn();
    registerIdeActions({ saveActiveFile: save });

    pressOnDocument('s', { ctrlKey: true });
    await flush();
    expect(save).toHaveBeenCalledTimes(1);
  });

  it('Ctrl+W dispatché sur le document ferme l\'onglet actif et preventDefault', async () => {
    const wrapper = await mountShell();
    captured.openFile!('src/main.rs');
    captured.openFile!('Cargo.toml');
    await flush();

    const event = new KeyboardEvent('keydown', {
      key: 'w',
      ctrlKey: true,
      bubbles: true,
      cancelable: true,
    });
    document.body.dispatchEvent(event);
    await flush();

    expect(event.defaultPrevented).toBe(true);
    // L'onglet actif (Cargo.toml, le dernier ouvert) est fermé ; l'autre reste.
    expect(wrapper.findComponent(IdeTabs).findAll('.tab-title').map((t) => t.text())).toEqual([
      'main.rs',
    ]);
  });

  it('Ctrl+S et Ctrl+W ignorent un focus dans une saisie hors de l\'éditeur', async () => {
    const wrapper = await mountShell();
    captured.openFile!('src/main.rs');
    await flush();

    const save = vi.fn();
    registerIdeActions({ saveActiveFile: save });

    // Une saisie hors .cm-editor, dans le document : les raccourcis ne s'y
    // appliquent pas (l'écouteur vit sur le document, la garde lit la cible).
    const input = document.createElement('input');
    document.body.appendChild(input);
    try {
      input.dispatchEvent(
        new KeyboardEvent('keydown', { key: 's', ctrlKey: true, bubbles: true, cancelable: true }),
      );
      input.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'w', ctrlKey: true, bubbles: true, cancelable: true }),
      );
      await flush();
    } finally {
      input.remove();
    }

    expect(save).not.toHaveBeenCalled();
    expect(wrapper.findComponent(IdeTabs).findAll('.tab')).toHaveLength(1);
  });

  it('activeConversationId défini ouvre l\'assistant (session démarrée)', async () => {
    localStorage.setItem('vanyline.assistant.open', 'false');
    const wrapper = await mountShell();
    expect(assistantAside(wrapper).attributes('style') ?? '').toContain('display: none');

    const { activeConversationId } = useIdeSession();
    activeConversationId.value = 'conv-1';
    await flush();

    expect(assistantAside(wrapper).attributes('style') ?? '').not.toContain('display: none');
    expect(localStorage.getItem('vanyline.assistant.open')).toBe('true');
  });

  // Tâche 0.1.1-alpha.2 (ide.sdd, Scenario `vue d'ensemble au menu`) : le lien
  // « Vue d'ensemble » de la zone d'actions du panneau inférieur est RETIRÉ —
  // l'accès à la vue d'ensemble passe au menu « Affichage ». Les contrats du
  // menu (MenuBar) et de la navigation (action `showOverview`) sont testés
  // ci-dessous et dans `MenuBar.spec.ts`.
});

// Scenario « envoyer la sélection à l'assistant » (ide.sdd) : le registre des
// pièces jointes appartient à IdeShell — il le fournit au chat de l'IDE
// (`ide-attachments`, chainé par `Chat` → `ContextChat` → `ChatWindow` →
// `ChatSession`) et fournit l'action `open-assistant` que l'éditeur appelle
// quand une sélection est envoyée : la colonne masquée s'ouvre. Une pièce en
// attente survit au masquage de la colonne (le panneau n'est jamais démonté,
// le registre vit dans la coquille).

describe('IdeShell — envoyer la sélection à l\'assistant (ide.sdd)', () => {
  function assistantAside(wrapper: VueWrapper) {
    return wrapper.find('aside[role="complementary"][aria-label="Assistant"]');
  }

  function isHidden(el: Element): boolean {
    return (el.getAttribute('style') ?? '').includes('display: none');
  }

  it('fournit le registre des pièces (« ide-attachments ») et l\'action d\'ouverture (« open-assistant ») au chat', async () => {
    await mountShell();

    // Le registre est celui d'`attachments.sdd` : attachement, retrait,
    // pièces en attente, composition.
    expect(captured.ideAttachments).toBeDefined();
    expect(typeof captured.ideAttachments!.attach).toBe('function');
    expect(typeof captured.ideAttachments!.remove).toBe('function');
    expect(Array.isArray(captured.ideAttachments!.pending.value)).toBe(true);
    expect(typeof captured.ideAttachments!.takeMessage).toBe('function');
    // L'action d'ouverture de la colonne est fournie.
    expect(typeof captured.openAssistant).toBe('function');
  });

  it('l\'action open-assistant ouvre la colonne masquée et mémorise l\'état', async () => {
    localStorage.setItem('vanyline.assistant.open', 'false');
    const wrapper = await mountShell();
    expect(isHidden(assistantAside(wrapper).element)).toBe(true);

    captured.openAssistant!();
    await flush();

    expect(isHidden(assistantAside(wrapper).element)).toBe(false);
    expect(localStorage.getItem('vanyline.assistant.open')).toBe('true');
  });

  it('une pièce en attente survit au masquage de la colonne (registre de la coquille, panneau jamais démonté)', async () => {
    const wrapper = await mountShell();

    // L'éditeur a attaché une pièce (sélection) avant l'envoi.
    captured.ideAttachments!.attach({
      kind: 'sélection',
      label: 'Sélection de src/a.txt (lignes 3-5)',
      source: 'src/a.txt:3-5',
      text: 'l3\nl4\nl5',
    });
    await flush();

    // Colonne masquée (Ctrl+Alt+B) : le panneau reste monté (v-show) et le
    // registre — propriété d'IdeShell — garde la pièce.
    pressOnDocument('b', { ctrlKey: true, altKey: true });
    await flush();
    expect(isHidden(assistantAside(wrapper).element)).toBe(true);
    expect(captured.ideAttachments!.pending.value).toHaveLength(1);

    // La pièce est toujours là quand la colonne revient.
    pressOnDocument('b', { ctrlKey: true, altKey: true });
    await flush();
    expect(isHidden(assistantAside(wrapper).element)).toBe(false);
    expect(captured.ideAttachments!.pending.value).toHaveLength(1);
  });
});

// --- Tâche 0.1.1-alpha.2 (ide.sdd, Scenarios « le panneau inférieur tient
//     sur une rangée », « panneau inférieur replié », « vue d'ensemble au
//     menu ») : UNE SEULE rangée d'en-tête pour le panneau inférieur — les
//     onglets des terminaux (slot `bottom-tabs` d'`IdeLayout`), puis « + » et
//     le bouton replier/agrandir ; aucun onglet de panneau « Terminal » au-
//     dessus, aucun lien « Vue d'ensemble » dans la barre. Replié, la barre et
//     ses onglets restent visibles ; activer un onglet de terminal ou « + »
//     agrandit le panneau.

describe('IdeShell — panneau inférieur sur une rangée et « Vue d\'ensemble » au menu (0.1.1-alpha.2)', () => {
  /** Vrai si l'élément est masqué (`v-show` pose `display: none`). */
  function isHidden(el: Element): boolean {
    return (el.getAttribute('style') ?? '').includes('display: none');
  }

  it('le panneau inférieur tient sur une rangée : onglets de terminaux, « + » et ▼ dans la barre ; ni onglet « Terminal » de panneau, ni lien « Vue d\'ensemble »', async () => {
    const wrapper = await mountShell({ sandboxName: 'base', projectName: 'demo' });

    // La barre du panneau inférieur porte les onglets de terminaux (slot
    // `bottom-tabs`, dans la barre et non au-dessus du panneau), « + » et le
    // bouton replier/agrandir.
    const bar = wrapper.get('.ide-layout__bottom-bar');
    expect(bar.find('.ide-shell__terminal-tabs').exists()).toBe(true);
    expect(bar.find('button[aria-label="Nouveau terminal"]').exists()).toBe(true);
    expect(bar.find('.ide-layout__bottom-toggle').exists()).toBe(true);

    // Aucun onglet de panneau « Terminal » au-dessus : la barre d'`IdeLayout`
    // ne rend plus ses onglets propres.
    expect(wrapper.findAll('.ide-layout__bottom-tab')).toHaveLength(0);
    expect(
      wrapper.findAll('[role="tab"]').some((t) => t.text() === 'TERMINAL'),
    ).toBe(false);

    // Aucun lien « Vue d'ensemble » dans l'IDE (l'accès est au menu).
    expect(wrapper.findAll('a').some((a) => a.text() === "Vue d'ensemble")).toBe(false);
  });

  // Scenario « la barre des terminaux reste une cible et ne déborde pas » :
  // jsdom n'a pas de mise en page — le contrat de la rangée se vérifie sur les
  // règles CSS des sources des deux composants : la zone des onglets
  // (`.ide-shell__terminal-tabs`, le tablist qui porte déjà le dépôt des
  // terminaux) occupe toute la place restante avant « + » et ▼ — elle grandit
  // et rétrécit (`flex: 1; min-width: 0`), même vide — et défile en
  // débordement ; les actions de la barre ne prennent plus cette place.

  /** Déclarations de la règle CSS d'un sélecteur dans une source `.vue`. */
  function cssRule(source: string, selector: string): string {
    const escaped = selector.replace(/\./g, '\\.');
    const match = source.match(new RegExp(`${escaped}\\s*\\{([^}]*)\\}`));
    expect(match, `la règle ${selector} doit exister dans la source`).not.toBeNull();
    return match![1];
  }

  it('la barre des terminaux reste une cible et ne déborde pas : la zone des onglets prend la place restante (flex: 1, min-width: 0, défilement) ; « + » et ▼ ne rétrécissent pas avec elle', () => {
    const tabs = cssRule(ideShellSource, '.ide-shell__terminal-tabs');
    // La zone des onglets occupe toute la place restante avant « + » et ▼ :
    // elle grandit et rétrécit — même vide, toute la zone accepte le dépôt
    // (le tablist porte `@dragover`/`@drop`, testé plus haut).
    expect(tabs).toMatch(/flex:\s*1\b/);
    expect(tabs).toMatch(/min-width:\s*0\b/);
    expect(tabs).not.toMatch(/flex:\s*none\b/);
    // Au-delà de la largeur, les onglets défilent : la zone ne pousse pas la
    // barre, « + » et ▼ restent visibles.
    expect(tabs).toMatch(/overflow-x:\s*auto\b/);
    // Vide, la zone garde une hauteur : la barre est centrée verticalement.
    expect(tabs).toMatch(/align-self:\s*stretch\b/);
    expect(tabs).toMatch(/min-height:\s*28px/);

    // C'est la zone des onglets qui prend la place, pas les actions (« + ») :
    // `.ide-layout__bottom-actions` ne grandit plus.
    const actions = cssRule(ideLayoutSource, '.ide-layout__bottom-actions');
    expect(actions).not.toMatch(/flex:\s*1\b/);
    expect(actions).toMatch(/flex:\s*none\b/);
  });

  // Scenario: le terminal remplit le panneau inférieur. jsdom ne met rien en
  // page : la règle de style est vérifiée dans la source du composant.
  it('le corps des terminaux occupe toute la hauteur du panneau', () => {
    expect(cssRule(ideShellSource, '.ide-shell__terminal-body')).toMatch(/height:\s*100%/);
  });

  it('panneau inférieur replié : la barre et ses onglets restaient visibles ; un onglet de terminal ou « + » agrandit le panneau', async () => {
    const wrapper = await mountShell({ sandboxName: 'base', projectName: 'demo' });

    // Repli par le bouton ▼.
    wrapper.get('.ide-layout__bottom-toggle').trigger('click');
    await flush();
    expect(isHidden(wrapper.get('.ide-layout__bottom-body').element)).toBe(true);

    // Replié, la barre et ses onglets restaient visibles.
    const bar = wrapper.get('.ide-layout__bottom-bar');
    expect(isHidden(bar.element)).toBe(false);
    expect(bar.find('.ide-shell__terminal-tabs').exists()).toBe(true);
    expect(bar.find('button[aria-label="Nouveau terminal"]').exists()).toBe(true);

    // Activer un onglet de terminal agrandit le panneau.
    wrapper.get('.ide-shell__terminal-tab').trigger('click');
    await flush();
    expect(isHidden(wrapper.get('.ide-layout__bottom-body').element)).toBe(false);

    // Repli de nouveau, puis « + » : le panneau se rouvre (et le terminal est
    // créé — activer « + » agrandit le panneau).
    wrapper.get('.ide-layout__bottom-toggle').trigger('click');
    await flush();
    expect(isHidden(wrapper.get('.ide-layout__bottom-body').element)).toBe(true);
    wrapper.get('button[aria-label="Nouveau terminal"]').trigger('click');
    await flush();
    expect(isHidden(wrapper.get('.ide-layout__bottom-body').element)).toBe(false);
  });

  it('vue d\'ensemble au menu : l\'action showOverview enregistrée mène à la route sandbox-overview', async () => {
    const router = testRouter();
    current = mount(IdeShell, {
      props: { sandboxName: 'base', projectName: 'demo' },
      global: { plugins: [router] },
    });
    await flush();

    // Une sandbox rattachée à un projet connu : l'action est enregistrée et
    // mène à la vue d'ensemble de la sandbox.
    const showOverview = useIdeSession().ideActions.value.showOverview;
    expect(showOverview).toBeTypeOf('function');
    showOverview!();
    await flush();
    expect(router.currentRoute.value.path).toBe('/p/demo/s/base/overview');
  });

  it('vue d\'ensemble au menu : sans projet connu, aucune action showOverview (entrée absente du menu)', async () => {
    await mountShell({ sandboxName: 'base' });
    expect(useIdeSession().ideActions.value.showOverview).toBeUndefined();
  });
});

// --- Tâche G1 : raccourcis écoutés sur le `document` (ide.sdd « Raccourcis »
//     amendé + Scenario `raccourcis_apres_repli`) : jamais sur la seule racine
//     — un focus tombé sur `body` (repli de la barre latérale dont l'élément
//     focalisé disparaissait) ne doit pas désactiver les raccourcis ; l'écouteur
//     est retiré au démontage ; il s'ignore si l'événement est déjà traité
//     (`defaultPrevented`) ou qu'une boîte de dialogue modale est ouverte.

describe('IdeShell — raccourcis écoutés sur le document (tâche G1, Scenario raccourcis_apres_repli)', () => {
  it('Ctrl+S dispatché sur document.body appelle saveActiveFile ; Ctrl+W ferme l\'onglet actif', async () => {
    const wrapper = await mountShell();
    captured.openFile!('src/main.rs');
    captured.openFile!('Cargo.toml');
    await flush();

    const save = vi.fn();
    registerIdeActions({ saveActiveFile: save });

    // Le focus peut être tombé sur `body` : les raccourcis fonctionnent quand
    // même (l'écouteur vit sur le document, pas sur la racine de l'IDE).
    pressOnDocument('s', { ctrlKey: true });
    await flush();
    expect(save).toHaveBeenCalledTimes(1);

    pressOnDocument('w', { ctrlKey: true });
    await flush();
    // L'onglet actif (Cargo.toml) est fermé ; l'autre reste.
    expect(wrapper.findComponent(IdeTabs).findAll('.tab-title').map((t) => t.text())).toEqual([
      'main.rs',
    ]);
  });

  it('le démontage retire l\'écouteur du document : un keydown ultérieur ne fait plus rien', async () => {
    const removeSpy = vi.spyOn(document, 'removeEventListener');
    const wrapper = await mountShell();
    captured.openFile!('src/main.rs');
    await flush();

    wrapper.unmount();
    expect(removeSpy).toHaveBeenCalledWith('keydown', expect.any(Function));

    // Handlers réenregistrés APRÈS le démontage : s'ils étaient invoqués, la
    // preuve serait que l'écouteur du document a survécu au démontage.
    const save = vi.fn();
    registerIdeActions({ saveActiveFile: save });
    pressOnDocument('s', { ctrlKey: true });
    pressOnDocument('w', { ctrlKey: true });
    await flush();
    expect(save).not.toHaveBeenCalled();
    clearIdeActions();
  });

  it('une boîte de dialogue modale ouverte : Ctrl+S et Ctrl+W sont ignorés', async () => {
    const wrapper = await mountShell();
    captured.openFile!('src/main.rs');
    await flush();

    const save = vi.fn();
    registerIdeActions({ saveActiveFile: save });

    const dialog = document.createElement('div');
    dialog.setAttribute('role', 'dialog');
    dialog.setAttribute('aria-modal', 'true');
    document.body.appendChild(dialog);
    try {
      pressOnDocument('s', { ctrlKey: true });
      pressOnDocument('w', { ctrlKey: true });
      await flush();
    } finally {
      dialog.remove();
    }

    expect(save).not.toHaveBeenCalled();
    expect(wrapper.findComponent(IdeTabs).findAll('.tab')).toHaveLength(1);
  });

  it('un keydown déjà traité (defaultPrevented) est ignoré', async () => {
    const wrapper = await mountShell();
    captured.openFile!('src/main.rs');
    await flush();

    const save = vi.fn();
    registerIdeActions({ saveActiveFile: save });

    const event = new KeyboardEvent('keydown', {
      key: 's',
      ctrlKey: true,
      bubbles: true,
      cancelable: true,
    });
    event.preventDefault();
    document.body.dispatchEvent(event);
    await flush();

    expect(save).not.toHaveBeenCalled();
    expect(wrapper.findComponent(IdeTabs).findAll('.tab')).toHaveLength(1);
  });
});

// --- Tâche F2 : tabpanels du centre, purge de l'état « modifié » à la
//     fermeture, phase de sandbox non Running (ide.sdd « Accessibilité des
//     onglets », « Handles — Fermer un document retire son état modifié »,
//     « Handles — Une sandbox qui n'est pas Running », Scenario
//     `sandbox_non_demarree`).

describe('IdeShell — tabpanels, état modifié, phase de sandbox (tâche F2)', () => {
  it('chaque conteneur de document porte role="tabpanel", l\'id docPanelId et aria-label = titre', async () => {
    const wrapper = await mountShell();
    captured.openFile!('src/main.rs');
    captured.openDiff!('lib.rs');
    await flush();

    const containers = wrapper.findAll('.ide-shell__document');
    expect(containers).toHaveLength(2);

    // Éditeur : id du tabpanel = docPanelId(id du document), label = titre.
    expect(containers[0].attributes('role')).toBe('tabpanel');
    expect(containers[0].attributes('id')).toBe(docPanelId('editor:src/main.rs'));
    expect(containers[0].attributes('aria-label')).toBe('main.rs');

    // Diff : idem avec le titre « Diff · <nom> ».
    expect(containers[1].attributes('role')).toBe('tabpanel');
    expect(containers[1].attributes('id')).toBe(docPanelId('diff:lib.rs'));
    expect(containers[1].attributes('aria-label')).toBe('Diff · lib.rs');

    // Chaque onglet pointe vers son panneau (aria-controls = id du tabpanel).
    const tabs = wrapper.findComponent(IdeTabs).findAll('[role="tab"]');
    expect(tabs.map((t) => t.attributes('aria-controls'))).toEqual([
      docPanelId('editor:src/main.rs'),
      docPanelId('diff:lib.rs'),
    ]);
  });

  it('fermer un document modifié (confirm accepté) puis le rouvrir ne montre aucun point périmé', async () => {
    const confirmSpy = vi.spyOn(window, 'confirm').mockReturnValue(true);
    const wrapper = await mountShell();
    captured.openFile!('src/main.rs');
    await flush();

    // Écriture autosave en attente → document modifié : la marque apparaît.
    wrapper.findComponent(Editor).vm.$emit('dirty', true);
    await flush();
    expect(wrapper.findComponent(IdeTabs).find('.dirty-dot').exists()).toBe(true);

    // Fermeture via le bouton de fermeture de l'onglet (confirm accepté).
    const tabs = wrapper.findComponent(IdeTabs);
    await tabs.get('[data-doc-id="editor:src/main.rs"] .tab-close').trigger('click');
    await flush();
    expect(confirmSpy).toHaveBeenCalledTimes(1);
    expect(tabs.findAll('.tab')).toHaveLength(0);

    // Réouverture : éditeur neuf, aucun point périmé (l'entrée dirty de
    // l'id fermé a été purgée à la fermeture).
    captured.openFile!('src/main.rs');
    await flush();
    expect(wrapper.findAllComponents(Editor)).toHaveLength(1);
    expect(wrapper.findComponent(IdeTabs).find('.dirty-dot').exists()).toBe(false);
  });

  it('sandbox_non_demarree : phase Pending → le centre indique la phase, la coquille reste utilisable, aucune erreur console', async () => {
    sandboxPhases.value = new Map([['foo', 'Pending']]);
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    try {
      const wrapper = await mountShell({ sandboxName: 'foo' });

      // Le centre affiche la phase au lieu de l'état vide.
      const status = wrapper.get('[role="status"]');
      expect(status.text()).toContain('Sandbox non démarrée');
      expect(status.text()).toContain('Pending');
      expect(wrapper.text()).not.toContain("Ouvrez un fichier depuis l'explorateur");

      // La coquille reste intacte et utilisable : séparateurs, barre latérale
      // (explorateur), assistant — tous montés.
      expect(wrapper.findAll('[role="separator"]').length).toBeGreaterThan(0);
      expect(wrapper.find('.ide-layout').exists()).toBe(true);
      expect(wrapper.find('.explorer-stub').exists()).toBe(true);
      expect(wrapper.find('aside[role="complementary"][aria-label="Assistant"]').exists()).toBe(true);

      // Aucune erreur console (le Scenario l'exige explicitement).
      expect(errorSpy).not.toHaveBeenCalled();
    } finally {
      errorSpy.mockRestore();
    }
  });

  it('phase Running → état vide normal du centre', async () => {
    sandboxPhases.value = new Map([['foo', 'Running']]);
    const wrapper = await mountShell({ sandboxName: 'foo' });

    expect(wrapper.find('[role="status"]').exists()).toBe(false);
    expect(wrapper.get('.ide-shell__empty').text()).toBe("Ouvrez un fichier depuis l'explorateur");
  });

  it('phase inconnue (undefined) → comportement actuel : état vide normal', async () => {
    // Map vide : la phase de la sandbox est inconnue (hub pas encore connecté).
    const wrapper = await mountShell({ sandboxName: 'foo' });

    expect(wrapper.find('[role="status"]').exists()).toBe(false);
    expect(wrapper.get('.ide-shell__empty').text()).toBe("Ouvrez un fichier depuis l'explorateur");
  });

  it('un document déjà ouvert n\'est pas démonté quand la phase devient non Running (v-show, jamais v-if)', async () => {
    const wrapper = await mountShell({ sandboxName: 'foo' });
    captured.openFile!('src/main.rs');
    await flush();

    // La phase bascule après le montage (document déjà ouvert).
    sandboxPhases.value = new Map([['foo', 'Pending']]);
    await flush();

    // L'éditeur reste monté ; le document ouvert garde sa zone (pas d'état
    // vide affiché à sa place).
    expect(wrapper.findAllComponents(Editor)).toHaveLength(1);
    expect(wrapper.find('.ide-shell__document').exists()).toBe(true);
    expect(wrapper.find('.ide-shell__empty').exists()).toBe(false);
  });
});

// --- Tâche F4 : mesure de la colonne d'assistant — la largeur qu'elle occupe
//     à droite est réservée au maximum dynamique de la barre latérale (ide.sdd
//     « le centre jamais sous 320 px » : la barre latérale, tirée ou restaurée,
//     est réduite en conséquence).

describe('IdeShell — mesure de la colonne d\'assistant (tâche F4)', () => {
  /** Stub : jsdom n'implémente pas `ResizeObserver` ; `IdeShell` le garde par
   *  `typeof` et observe la racine `.assistant-panel`. Les tests déclenchent
   *  le callback avec la largeur de leur choix. */
  class ResizeObserverStub {
    static instances: ResizeObserverStub[] = [];
    readonly targets: Element[] = [];
    private readonly callback: ResizeObserverCallback;

    constructor(callback: ResizeObserverCallback) {
      this.callback = callback;
      ResizeObserverStub.instances.push(this);
    }

    observe(el: Element): void {
      this.targets.push(el);
    }

    unobserve(el: Element): void {
      const index = this.targets.indexOf(el);
      if (index !== -1) this.targets.splice(index, 1);
    }

    disconnect(): void {
      this.targets.length = 0;
    }

    /** Déclenche le callback avec une largeur donnée pour `target`. */
    fire(width: number, target: Element): void {
      const entry = { target, contentRect: { width } } as unknown as ResizeObserverEntry;
      this.callback([entry], this as unknown as ResizeObserver);
    }
  }

  const g = globalThis as { ResizeObserver?: unknown };

  beforeEach(() => {
    ResizeObserverStub.instances = [];
    g.ResizeObserver = ResizeObserverStub;
  });

  afterEach(() => {
    delete g.ResizeObserver;
    ResizeObserverStub.instances = [];
  });

  /** Le stub qui observe la racine de l'`AssistantPanel`. */
  function assistantObserver(wrapper: VueWrapper): ResizeObserverStub {
    const aside = wrapper.get('aside.assistant-panel').element;
    const observer = ResizeObserverStub.instances.find((o) => o.targets.includes(aside));
    expect(observer, 'un ResizeObserver doit observer la racine de l\'assistant').toBeTruthy();
    return observer!;
  }

  function reservedRightOf(wrapper: VueWrapper): number | undefined {
    return wrapper.findComponent(IdeLayout).props('reservedRight');
  }

  it('un ResizeObserver observe la racine .assistant-panel et la largeur mesurée va à IdeLayout', async () => {
    const wrapper = await mountShell();

    const aside = wrapper.get('aside.assistant-panel').element;
    assistantObserver(wrapper).fire(480, aside);
    await flush();

    expect(reservedRightOf(wrapper)).toBe(480);
  });

  it('assistant masqué → reservedRight 0 même si le callback annonce une largeur', async () => {
    localStorage.setItem('vanyline.assistant.open', 'false');
    const wrapper = await mountShell();

    const aside = wrapper.get('aside.assistant-panel').element;
    assistantObserver(wrapper).fire(480, aside);
    await flush();

    expect(reservedRightOf(wrapper)).toBe(0);
  });

  it('plein largeur → reservedRight 0 ; largeur réduite → la largeur mesurée revient', async () => {
    const wrapper = await mountShell();
    const aside = wrapper.get('aside.assistant-panel');
    const observer = assistantObserver(wrapper);

    observer.fire(480, aside.element);
    await flush();
    expect(reservedRightOf(wrapper)).toBe(480);

    // Plein largeur : la colonne couvre les autres régions → rien de réservé.
    aside.element.classList.add('assistant-panel--full');
    observer.fire(1440, aside.element);
    await flush();
    expect(reservedRightOf(wrapper)).toBe(0);

    // Retour en colonne : la largeur mesurée est de nouveau réservée.
    aside.element.classList.remove('assistant-panel--full');
    observer.fire(340, aside.element);
    await flush();
    expect(reservedRightOf(wrapper)).toBe(340);
  });
});

// --- Tâche F3 : sous-onglets de terminal accessibles (ide.sdd « Accessibilité
//     des onglets » — même structure que `IdeTabs`, livré par F1) : un
//     conteneur par terminal avec le `role="tab"` (titre) et, FRÈRE, un
//     `<button>` de fermeture (jamais imbriqué), roving tabindex, clavier
//     flèches/Home/End/Entrée/Espace/Delete, `aria-controls` vers le conteneur
//     du terminal qui reçoit `role="tabpanel"` et l'id `ide-term-<n>`.
//     Les cas sont ceux d'`IdeTabs.spec.ts`, adaptés aux terminaux.

describe('IdeShell — sous-onglets de terminal accessibles (tâche F3)', () => {
  // jsdom ne déplace `activeElement` que pour un élément focusable rattaché
  // au document : montage attaché (même pattern qu'`IdeTabs.spec.ts`).
  async function mountShellAttached(): Promise<VueWrapper> {
    current = mount(IdeShell, {
      props: { sandboxName: 'foo' },
      global: { plugins: [testRouter()] },
      attachTo: document.body,
    });
    await flush();
    return current;
  }

  /** Ouvre un second terminal via le bouton « + » (inchangé). */
  async function addSecondTerminal(wrapper: VueWrapper): Promise<void> {
    await wrapper.get('button[aria-label="Nouveau terminal"]').trigger('click');
    await flush();
  }

  /** Presse une touche (keydown bubbling — le handler vit sur la tablist). */
  function pressKey(el: Element, key: string): void {
    el.dispatchEvent(
      new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }),
    );
  }

  afterEach(() => {
    // Démontage avant le purge du body (les hooks onBeforeUnmount d'IdeShell
    // doivent tourner), puis nettoyage des nœuds attachés.
    if (current?.exists()) current.unmount();
    current = undefined;
    document.body.innerHTML = '';
  });

  it('chaque sous-onglet : un conteneur avec role="tab" (titre) et, frère, un bouton de fermeture — jamais imbriqué', async () => {
    const wrapper = await mountShellAttached();
    await addSecondTerminal(wrapper);

    const items = wrapper.findAll('.ide-shell__terminal-item');
    expect(items).toHaveLength(2);

    items.forEach((item, i) => {
      const tab = item.get('[role="tab"]');
      const btn = item.get('button.ide-shell__terminal-close');
      // Le titre vit dans le role="tab" (plus de <button> titre imbriqué).
      expect(tab.text()).toBe(i === 0 ? 'Terminal' : 'Terminal 2');
      // Bouton de fermeture : vrai <button> frère, aria-label « Fermer <titre> ».
      expect(btn.element.tagName).toBe('BUTTON');
      expect(btn.attributes('type')).toBe('button');
      expect(btn.attributes('aria-label')).toBe(
        i === 0 ? 'Fermer Terminal' : 'Fermer Terminal 2',
      );
      // Frère, pas descendant : le role="tab" ne contient jamais le bouton.
      expect(tab.element.contains(btn.element)).toBe(false);
      expect(btn.element.parentElement).toBe(item.element);
    });
  });

  it('aria-selected et roving tabindex : seul le sous-onglet actif a tabindex=0 ; le clic active', async () => {
    const wrapper = await mountShellAttached();
    await addSecondTerminal(wrapper);

    // Le « + » active le nouveau terminal : le second est l'actif.
    let tabs = wrapper.findAll('.ide-shell__terminal-item [role="tab"]');
    expect(tabs.map((t) => t.attributes('aria-selected'))).toEqual(['false', 'true']);
    expect(tabs.map((t) => t.attributes('tabindex'))).toEqual(['-1', '0']);
    // Bouton de fermeture : tabindex=0 sur le sous-onglet actif, -1 ailleurs.
    let closes = wrapper.findAll('button.ide-shell__terminal-close');
    expect(closes.map((b) => b.attributes('tabindex'))).toEqual(['-1', '0']);

    // Clic sur le premier sous-onglet : il devient l'actif.
    await tabs[0].trigger('click');
    await flush();

    tabs = wrapper.findAll('.ide-shell__terminal-item [role="tab"]');
    expect(tabs.map((t) => t.attributes('aria-selected'))).toEqual(['true', 'false']);
    expect(tabs.map((t) => t.attributes('tabindex'))).toEqual(['0', '-1']);
    closes = wrapper.findAll('button.ide-shell__terminal-close');
    expect(closes.map((b) => b.attributes('tabindex'))).toEqual(['0', '-1']);
  });

  it('ArrowRight/ArrowLeft déplacent le focus ET activent (circulaire)', async () => {
    const wrapper = await mountShellAttached();
    await addSecondTerminal(wrapper);
    const tabs = wrapper.findAll('.ide-shell__terminal-item [role="tab"]');

    // Actif : terminal-2. ArrowLeft depuis tabs[1] → focus ET activation
    // de terminal-1.
    pressKey(tabs[1].element, 'ArrowLeft');
    await flush();
    expect(document.activeElement).toBe(tabs[0].element);
    expect(tabs[0].attributes('aria-selected')).toBe('true');
    expect(tabs[1].attributes('aria-selected')).toBe('false');

    // Circulaire : ArrowLeft sur le premier passe au dernier.
    pressKey(tabs[0].element, 'ArrowLeft');
    await flush();
    expect(document.activeElement).toBe(tabs[1].element);
    expect(tabs[1].attributes('aria-selected')).toBe('true');

    // Circulaire : ArrowRight sur le dernier revient au premier.
    pressKey(tabs[1].element, 'ArrowRight');
    await flush();
    expect(document.activeElement).toBe(tabs[0].element);
    expect(tabs[0].attributes('aria-selected')).toBe('true');
  });

  it('Home/End déplacent le focus au premier/dernier sous-onglet', async () => {
    const wrapper = await mountShellAttached();
    await addSecondTerminal(wrapper);
    const tabs = wrapper.findAll('.ide-shell__terminal-item [role="tab"]');

    pressKey(tabs[0].element, 'End');
    await flush();
    expect(document.activeElement).toBe(tabs[1].element);
    pressKey(tabs[1].element, 'Home');
    await flush();
    expect(document.activeElement).toBe(tabs[0].element);
  });

  it('Entrée active le sous-onglet focalisé', async () => {
    const wrapper = await mountShellAttached();
    await addSecondTerminal(wrapper);
    const tabs = wrapper.findAll('.ide-shell__terminal-item [role="tab"]');

    (tabs[0].element as HTMLElement).focus();
    pressKey(tabs[0].element, 'Enter');
    await flush();
    expect(tabs[0].attributes('aria-selected')).toBe('true');
    expect(tabs[1].attributes('aria-selected')).toBe('false');
  });

  it('Espace active le sous-onglet focalisé', async () => {
    const wrapper = await mountShellAttached();
    await addSecondTerminal(wrapper);
    const tabs = wrapper.findAll('.ide-shell__terminal-item [role="tab"]');

    (tabs[0].element as HTMLElement).focus();
    pressKey(tabs[0].element, ' ');
    await flush();
    expect(tabs[0].attributes('aria-selected')).toBe('true');
  });

  it('Delete ferme le sous-onglet focalisé (sans remontage) ; fermer le dernier terminal est refusé', async () => {
    const wrapper = await mountShellAttached();
    await addSecondTerminal(wrapper);
    expect(wrapper.findAllComponents(Terminal)).toHaveLength(2);
    expect(terminalMounts.count).toBe(2);

    // Delete sur le premier sous-onglet : le terminal-1 se ferme, l'actif
    // bascule sur le survivant.
    pressKey(wrapper.findAll('.ide-shell__terminal-item [role="tab"]')[0].element, 'Delete');
    await flush();
    expect(wrapper.findAllComponents(Terminal)).toHaveLength(1);
    // Pas de remontage : l'instance restante est la même instance.
    expect(terminalMounts.count).toBe(2);
    const remaining = wrapper.get('.ide-shell__terminal-item [role="tab"]');
    expect(remaining.text()).toBe('Terminal 2');
    expect(remaining.attributes('aria-selected')).toBe('true');

    // Delete sur le dernier terminal : refusé — il y en a toujours au moins un.
    pressKey(remaining.element, 'Delete');
    await flush();
    expect(wrapper.findAllComponents(Terminal)).toHaveLength(1);
    expect(wrapper.findAll('.ide-shell__terminal-item')).toHaveLength(1);
  });

  it('chaque sous-onglet porte aria-controls vers son role="tabpanel" (id `ide-term-<n>`)', async () => {
    const wrapper = await mountShellAttached();
    await addSecondTerminal(wrapper);

    const tabs = wrapper.findAll('.ide-shell__terminal-item [role="tab"]');
    expect(tabs.map((t) => t.attributes('aria-controls'))).toEqual([
      'ide-term-1',
      'ide-term-2',
    ]);

    // Le conteneur du terminal reçoit role="tabpanel" et l'id pointé.
    const panels = wrapper.findAll('.ide-shell__terminal[role="tabpanel"]');
    expect(panels).toHaveLength(2);
    expect(panels.map((p) => p.attributes('id'))).toEqual(['ide-term-1', 'ide-term-2']);

    // Tous les terminaux restent montés (v-show, jamais v-if) : l'inactif
    // reste dans le DOM, masqué (actif ici : terminal-2, ouvert par le « + »).
    const styles = panels.map((p) => p.attributes('style') ?? '');
    expect(styles[0]).toContain('display: none');
    expect(styles[1]).not.toContain('display: none');
  });
});

// --- Lot « Ouvrir à une position » (ide.sdd, paragraphe « Ouvrir à une
//     position », Scenarios `ouvrir un fichier à une ligne` et `position
//     invalide`) : la route de l'IDE accepte `file` (chemin relatif à la racine
//     du workspace) et `line` (entier ≥ 1) en paramètres de requête. L'IDE
//     ouvre ou active l'onglet du fichier, transmet la position à l'éditeur
//     (prop `line` — le curseur, appliqué une fois le contenu chargé, est
//     vérifié dans `panels/Editor.spec.ts`), puis retire les paramètres de
//     l'URL (un rechargement ne la rejoue pas).

describe('IdeShell — ouvrir à une position (ide.sdd « Ouvrir à une position »)', () => {
  /** Monte l'IDE sur `/p/demo/s/<sandboxName>` portant `query`, la navigation
   *  étant achevée avant le montage (params présents au setup). */
  async function mountShellWithQuery(
    query: Record<string, string>,
    sandboxName = 'foo',
  ): Promise<ReturnType<typeof testRouter>> {
    const router = testRouter();
    await router.push({ path: `/p/demo/s/${sandboxName}`, query });
    current = mount(IdeShell, {
      props: { sandboxName, projectName: 'demo' },
      global: { plugins: [router] },
    });
    await flush();
    return router;
  }

  /** Le stub d'Editor monté pour `path`. */
  function editorFor(wrapper: VueWrapper, path: string) {
    return wrapper.findAllComponents(Editor).find((e) => e.props('path') === path);
  }

  it('ouvrir un fichier à une ligne : onglet ouvert et actif, position transmise à l\'éditeur, params retirés de l\'URL', async () => {
    const router = await mountShellWithQuery({ file: 'sandbox/src/a.rs', line: '92' });
    const wrapper = current!;

    // Un seul onglet, celui du fichier, actif.
    const tabs = wrapper.findComponent(IdeTabs);
    expect(tabs.findAll('.tab')).toHaveLength(1);
    expect(tabs.findAll('.tab-title').map((t) => t.text())).toEqual(['a.rs']);
    expect(tabs.get('[role="tab"][aria-selected="true"]').text()).toBe('a.rs');

    // La position est bien transmise à l'éditeur (commande à usage unique :
    // la séquence des valeurs reçues, pas l'état final).
    expect(captured.editorLineValues).toContain(92);

    // L'URL ne porte plus file ni line (un rechargement ne la rejoue pas).
    expect(router.currentRoute.value.query).toEqual({});
  });

  it('position invalide : file=../secret (segment ..) ne ouvre rien', async () => {
    // Passe d'emblée : garde contre une implémentation qui ouvrirait malgré
    // tout un chemin hors du workspace.
    await mountShellWithQuery({ file: '../secret' });
    const wrapper = current!;
    expect(wrapper.findAllComponents(Editor)).toHaveLength(0);
    expect(wrapper.findComponent(IdeTabs).findAll('.tab')).toHaveLength(0);
    expect(wrapper.find('.ide-shell__empty').exists()).toBe(true);
  });

  it('position invalide : file=a.rs&line=abc ouvre a.rs sans déplacer le curseur (aucune position transmise)', async () => {
    await mountShellWithQuery({ file: 'a.rs', line: 'abc' });
    const wrapper = current!;
    expect(wrapper.findComponent(IdeTabs).findAll('.tab-title').map((t) => t.text())).toEqual([
      'a.rs',
    ]);
    expect(editorFor(wrapper, 'a.rs')).toBeTruthy();
    expect(captured.editorLineValues.every((v) => v === undefined)).toBe(true);
  });

  it('un chemin absolu est ignoré : rien ne s\'ouvre', async () => {
    await mountShellWithQuery({ file: '/etc/passwd', line: '3' });
    const wrapper = current!;
    expect(wrapper.findAllComponents(Editor)).toHaveLength(0);
    expect(wrapper.findComponent(IdeTabs).findAll('.tab')).toHaveLength(0);
  });

  it('line absente : le fichier s\'ouvre sans position', async () => {
    await mountShellWithQuery({ file: 'src/main.rs' });
    const wrapper = current!;
    expect(wrapper.findComponent(IdeTabs).findAll('.tab-title').map((t) => t.text())).toEqual([
      'main.rs',
    ]);
    expect(editorFor(wrapper, 'src/main.rs')).toBeTruthy();
    expect(captured.editorLineValues.every((v) => v === undefined)).toBe(true);
  });

  it('file déjà ouvert : la requête avec line active l\'onglet et transmet la position (l\'IDE n\'est pas remonté au changement de requête)', async () => {
    const router = testRouter();
    await router.push('/p/demo/s/foo');
    current = mount(IdeShell, {
      props: { sandboxName: 'foo', projectName: 'demo' },
      global: { plugins: [router] },
    });
    await flush();
    const wrapper = current;

    captured.openFile!('a.rs');
    await flush();
    expect(captured.editorLineValues.every((v) => v === undefined)).toBe(true);

    // Navigation vers la même route avec file/line : l'instance d'IDE existante
    // traite la requête (App.vue ne clé que les écrans de tableau — router.ts).
    await router.push({ path: '/p/demo/s/foo', query: { file: 'a.rs', line: '5' } });
    await flush();

    expect(wrapper.findAllComponents(Editor)).toHaveLength(1);
    expect(captured.editorLineValues).toContain(5);
    expect(router.currentRoute.value.query).toEqual({});
  });

  it('la position est à usage unique : fermer puis rouvrir le fichier depuis l\'explorateur ne la rejoue pas', async () => {
    await mountShellWithQuery({ file: 'a.rs', line: '92' });
    const wrapper = current!;
    expect(captured.editorLineValues).toContain(92);
    captured.editorLineValues.length = 0;

    // Fermeture puis réouverture via le handler `open-file` de l'Explorer.
    captured.closeFile!('a.rs');
    await flush();
    captured.openFile!('a.rs');
    await flush();

    expect(wrapper.findAllComponents(Editor)).toHaveLength(1);
    expect(captured.editorLineValues).not.toContain(92);
  });
});

// --- Lot IDE-C (ide.sdd 0.1.1, Scenarios `nouveaux outils de la barre d'activité`,
//     `ouvrir une ressource dans un onglet` et `santé du code en onglet`) : les
//     widgets de ressource reçoivent l'ouvreur injecté `ide-open` ; une mémoire,
//     un artefact, un workflow ou un run s'ouvre dans un onglet du centre (jamais
//     de doublon) ; « Affichage » → « Santé du code » ouvre le widget de santé de
//     la sandbox dans un onglet `health`.

describe('IdeShell — ressources en onglets (lot IDE-C, ide.sdd 0.1.1)', () => {
  /** Monte l'IDE d'une sandbox AVEC projet connu (les quatre entrées projet
   *  de la barre d'activité sont alors présentes). */
  async function mountShellWithProject(): Promise<VueWrapper> {
    current = mount(IdeShell, {
      props: { sandboxName: 'foo', projectName: 'demo' },
      global: { plugins: [testRouter()] },
    });
    await flush();
    return current;
  }

  it('nouveaux outils : has-project transmis ; six entrées avec projet, deux sans ; le panneau inférieur n\'a plus d\'onglet Workflows', async () => {
    const wrapper = await mountShellWithProject();

    expect(wrapper.findComponent(IdeLayout).props('hasProject')).toBe(true);
    expect(
      wrapper.findAll('.ide-layout__activity [role="tab"]').map((t) => t.attributes('aria-label')),
    ).toEqual(['Fichiers', 'Git', 'Workflows', 'Artefacts', 'Flux', 'Mémoire']);
    // Le panneau inférieur ne porte plus que des terminaux — et depuis la
    // 0.1.1-alpha.2, plus aucun onglet de panneau « Terminal » : la barre est
    // une seule rangée (slot `bottom-tabs` d'`IdeLayout`).
    expect(wrapper.find('#ide-bottom-tab-workflows').exists()).toBe(false);
    expect(wrapper.findAll('.ide-layout__bottom-tab')).toHaveLength(0);

    // Sans projet connu : les quatre entrées projet sont absentes.
    wrapper.unmount();
    current = undefined;
    const sansProjet = await mountShell();
    expect(sansProjet.findComponent(IdeLayout).props('hasProject')).toBe(false);
    expect(
      sansProjet.findAll('.ide-layout__activity [role="tab"]').map((t) => t.attributes('aria-label')),
    ).toEqual(['Fichiers', 'Git']);
  });

  it('ouvrir une ressource dans un onglet : la mémoire choisie s\'ouvre dans un éditeur d\'onglet (sans fenêtre modale, un seul onglet), l\'artefact et le run de même', async () => {
    getMemory.mockResolvedValue({
      id: 'm-1',
      title: 'Convention du dépôt',
      body: 'corps de la mémoire',
    });
    const wrapper = await mountShellWithProject();

    // Les widgets reçoivent l'ouvreur injecté `ide-open` (ide.sdd 0.1.1).
    expect(typeof captured.ideOpen).toBe('function');

    // « Modifier » une mémoire depuis le widget Mémoire : l'édition s'ouvre dans
    // un onglet, préremplie du contenu FRAIS (portée projet, comme le widget).
    captured.ideOpen!('memory', 'm-1', 'Convention du dépôt');
    await flush();
    await flush();
    expect(getMemory).toHaveBeenCalledWith('m-1', { level: 'shared', reference: 'demo' });

    const tabs = wrapper.findComponent(IdeTabs);
    expect(tabs.findAll('.tab-title').map((t) => t.text())).toEqual(['Convention du dépôt']);

    // Scenario « mémoire éditée dans un onglet, sans fenêtre modale » : l'onglet
    // porte l'éditeur de la mémoire (props id/portée/titre/corps) et AUCUNE
    // boîte de dialogue n'est montée.
    const editor = wrapper.findComponent(MemoryEditor);
    expect(editor.exists()).toBe(true);
    expect(editor.props('id')).toBe('m-1');
    expect(editor.props('project')).toBe('demo');
    expect(editor.props('title')).toBe('Convention du dépôt');
    expect(editor.props('body')).toBe('corps de la mémoire');
    expect(wrapper.find('[role="dialog"]').exists()).toBe(false);
    expect(wrapper.find('.memory-form-stub').exists()).toBe(false);

    // Une seconde fois : un seul onglet d'édition, actif (jamais de doublon).
    captured.ideOpen!('memory', 'm-1', 'Convention du dépôt');
    await flush();
    expect(tabs.findAll('.tab')).toHaveLength(1);
    expect(tabs.findAll('.tab-title').map((t) => t.text())).toEqual(['Convention du dépôt']);

    // Scenario « enregistrement d'une mémoire » : l'éditeur signale une saisie
    // → le point ● apparaît sur l'onglet (même mécanisme que les éditeurs de
    // fichiers) ; fermer ce document modifié demande confirmation.
    const confirmSpy = vi.spyOn(window, 'confirm').mockReturnValue(false);
    editor.vm.$emit('dirty', true);
    await flush();
    expect(tabs.find('.dirty-dot').exists()).toBe(true);
    await tabs.get('[data-doc-id="memory:m-1"] .tab-close').trigger('click');
    await flush();
    expect(confirmSpy).toHaveBeenCalledTimes(1);
    expect(tabs.findAll('.tab')).toHaveLength(1);

    // L'enregistrement réussi (dirty false) : le point disparaît et l'onglet
    // RESTE ouvert — aucune fermeture ne vient de l'édition.
    confirmSpy.mockReturnValue(true);
    editor.vm.$emit('dirty', false);
    await flush();
    expect(tabs.find('.dirty-dot').exists()).toBe(false);
    expect(tabs.findAll('.tab')).toHaveLength(1);
    expect(wrapper.findComponent(MemoryEditor).exists()).toBe(true);
    confirmSpy.mockRestore();

    // Un artefact choisi s'ouvre dans un onglet de consultation.
    captured.ideOpen!('artifact', '7', 'Maquette accueil');
    await flush();
    expect(tabs.findAll('.tab-title').map((t) => t.text())).toEqual([
      'Convention du dépôt',
      'Maquette accueil',
    ]);
    const artifactView = wrapper.findComponent(ArtifactView);
    expect(artifactView.props('projectName')).toBe('demo');
    expect(artifactView.props('artifactId')).toBe(7);

    // Un run choisi s'ouvre dans un onglet.
    captured.ideOpen!('run', 'run-current');
    await flush();
    expect(tabs.findAll('.tab-title').map((t) => t.text())).toEqual([
      'Convention du dépôt',
      'Maquette accueil',
      'run-current',
    ]);
    expect(wrapper.findComponent(RunDetail).props('runId')).toBe('run-current');
  });

  // Scenario « Ctrl+S vise l'onglet actif » : un fichier puis une mémoire
  // ouverts, la mémoire active, le focus hors de son formulaire — c'est la
  // mémoire qui est enregistrée, jamais le fichier masqué. IdeShell cable
  // cela en transmettant `active` au `MemoryEditor` (même contrat que
  // `Editor.vue`) : seule l'instance de l'onglet visible réclame
  // `saveActiveFile` ; revenir sur le fichier lui rend le raccourci.
  it('Ctrl+S vise l\'onglet actif : la mémoire active reçoit active=true, le fichier masqué active=false ; revenir sur le fichier inverse', async () => {
    getMemory.mockResolvedValue({
      id: 'm-1',
      title: 'Convention du dépôt',
      body: 'corps de la mémoire',
    });
    const wrapper = await mountShellWithProject();

    captured.openFile!('src/main.rs');
    await flush();
    captured.ideOpen!('memory', 'm-1', 'Convention du dépôt');
    await flush();
    await flush();

    // La mémoire est le dernier onglet ouvert : elle est l'onglet actif du
    // groupe gauche — c'est ELLE qui doit porter le raccourci d'enregistrement.
    expect(wrapper.findComponent(MemoryEditor).exists()).toBe(true);
    expect(wrapper.findComponent(MemoryEditor).props('active')).toBe(true);
    expect(wrapper.findComponent(Editor).props('active')).toBe(false);

    // Revenir sur le fichier : le raccourci lui est rendu, la mémoire masquée
    // ne le réclame plus.
    wrapper.findComponent(IdeTabs).vm.$emit('activate', 'editor:src/main.rs');
    await flush();
    expect(wrapper.findComponent(Editor).props('active')).toBe(true);
    expect(wrapper.findComponent(MemoryEditor).props('active')).toBe(false);
  });

  it('ouvrir une ressource dans un onglet : la lecture d\'une mémoire en échec affiche une erreur lisible', async () => {
    getMemory.mockRejectedValue(new Error('mémoire introuvable'));
    const wrapper = await mountShellWithProject();

    captured.ideOpen!('memory', 'm-x', 'Mémoire');
    await flush();
    await flush();

    const alert = wrapper.get('.ide-shell__document [role="alert"]');
    expect(alert.text()).toContain('mémoire introuvable');
  });

  it('un workflow choisi s\'ouvre dans un onglet : consultation, enregistrement puis fermeture ; annuler ferme aussi', async () => {
    wfClient.getWorkflow.mockResolvedValue({
      id: 5,
      name: 'lint-sandbox',
      scope: 'sandbox',
      kinds: ['shell'],
      steps: [],
    });
    wfClient.updateWorkflow.mockResolvedValue(undefined);
    const wrapper = await mountShellWithProject();

    captured.ideOpen!('workflow', '5', 'lint-sandbox');
    await flush();
    await flush();
    expect(wfClient.getWorkflow).toHaveBeenCalledWith('demo', 5);

    const editor = wrapper.findComponent(WorkflowEditor);
    expect(editor.exists()).toBe(true);
    expect(editor.props('workflow')).toMatchObject({ id: 5, name: 'lint-sandbox' });

    // Enregistrement : updateWorkflow puis fermeture de l'onglet.
    editor.vm.$emit('save', { name: 'lint-sandbox', scope: 'sandbox', kinds: ['shell'], steps: [] });
    await flush();
    await flush();
    expect(wfClient.updateWorkflow).toHaveBeenCalledWith(
      'demo',
      5,
      expect.objectContaining({ name: 'lint-sandbox' }),
    );
    expect(wrapper.findComponent(IdeTabs).findAll('.tab')).toHaveLength(0);

    // Annuler : fermeture de l'onglet sans requête d'écriture.
    wfClient.updateWorkflow.mockClear();
    captured.ideOpen!('workflow', '5', 'lint-sandbox');
    await flush();
    await flush();
    wrapper.findComponent(WorkflowEditor).vm.$emit('cancel');
    await flush();
    expect(wfClient.updateWorkflow).not.toHaveBeenCalled();
    expect(wrapper.findComponent(IdeTabs).findAll('.tab')).toHaveLength(0);
  });

  it('santé du code en onglet : l\'action showCodeHealth ouvre le widget de santé de la sandbox', async () => {
    const wrapper = await mountShell({ sandboxName: 'foo' });

    const { ideActions } = useIdeSession();
    expect(typeof ideActions.value.showCodeHealth).toBe('function');
    ideActions.value.showCodeHealth!();
    await flush();

    const tabs = wrapper.findComponent(IdeTabs);
    expect(tabs.findAll('.tab-title').map((t) => t.text())).toEqual(['Santé du code']);
    const health = wrapper.findComponent(CodeHealthWidget);
    expect(health.exists()).toBe(true);
    expect(health.props('sandbox')).toBe('foo');

    // Une seconde fois : un seul onglet (jamais de doublon).
    ideActions.value.showCodeHealth!();
    await flush();
    expect(tabs.findAll('.tab')).toHaveLength(1);
  });
});

// --- Lot IDE-B2 (ide.sdd 0.1.1, Scenario `un terminal monte dans l'éditeur
//     sans redémarrer`) : un onglet terminal peut monter dans la zone d'édition
//     et redescendre SANS être remonté — une seule connexion /ws/terminal
//     ouverte — grâce au <Teleport> de son élément vers la zone de son
//     emplacement. Le panneau inférieur garde au moins la possibilité d'ouvrir
//     un terminal.

describe('IdeShell — un terminal monte dans l\'éditeur sans redémarrer (lot IDE-B2)', () => {
  // Montage attaché au document : le portail du menu contextuel (reka-ui) vit
  // dans `document.body`, comme les tests d'accessibilité de la tâche F3.
  async function mountShellAttached(): Promise<VueWrapper> {
    current = mount(IdeShell, {
      props: { sandboxName: 'foo' },
      global: { plugins: [testRouter()] },
      attachTo: document.body,
    });
    await flush();
    return current;
  }

  afterEach(() => {
    // Démontage avant le purge du body (les hooks onBeforeUnmount d'IdeShell
    // doivent tourner), puis nettoyage des nœuds attachés.
    if (current?.exists()) current.unmount();
    current = undefined;
    document.body.innerHTML = '';
  });

  /** Ouvre le menu contextuel d'un élément (contextmenu sur l'élément) : le
   *  portail de reka-ui téléporte les items dans `document.body`. */
  async function openMenuOn(selector: string): Promise<void> {
    current!.get(selector).element.dispatchEvent(
      new MouseEvent('contextmenu', { bubbles: true, cancelable: true }),
    );
    await flush();
  }

  /** Clique l'item de menu dont le libellé contient `label`. */
  async function clickMenuItem(label: string): Promise<void> {
    const item = [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].find(
      (el) => (el.textContent ?? '').includes(label),
    );
    expect(item, `un item « ${label} » doit exister`).toBeTruthy();
    item!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    await flush();
  }

  it('« Déplacer dans l\'éditeur » puis « Remettre dans le panneau » : même instance, une seule connexion, le panneau garde le « + »', async () => {
    const wrapper = await mountShellAttached();

    // Given : un terminal connecté dans le panneau inférieur (une instance).
    expect(wrapper.findAllComponents(Terminal)).toHaveLength(1);
    const instance = wrapper.findComponent(Terminal).vm;
    expect(terminalMounts.count).toBe(1);

    // When : « Déplacer dans l'éditeur » (menu contextuel du sous-onglet).
    await openMenuOn('.ide-shell__terminal-item');
    await clickMenuItem('Déplacer dans l\'éditeur');

    // Then : c'est la même instance de composant — jamais remontée, donc une
    // seule connexion /ws/terminal ouverte.
    expect(wrapper.findComponent(Terminal).vm).toBe(instance);
    expect(terminalMounts.count).toBe(1);

    // Le terminal est un document du centre : son onglet est dans la barre,
    // son élément est téléporté dans la zone d'édition (il y porte le
    // `role="tabpanel"` pointé par l'onglet) et n'est plus dans le panneau
    // inférieur.
    expect(wrapper.findComponent(IdeTabs).find('[data-doc-id="terminal:1"]').exists()).toBe(true);
    expect(
      wrapper.find(`.ide-shell__documents #${docPanelId('terminal:1')}`).exists(),
    ).toBe(true);
    expect(wrapper.get('#ide-bottom-terminal-body').find('.ide-shell__terminal').exists()).toBe(false);

    // Le panneau inférieur garde au moins la possibilité d'ouvrir un terminal.
    expect(wrapper.find('button[aria-label="Nouveau terminal"]').exists()).toBe(true);

    // When : « Remettre dans le panneau » (menu contextuel de l'onglet).
    await openMenuOn('[data-doc-id="terminal:1"]');
    await clickMenuItem('Remettre dans le panneau');

    // Then : toujours la même instance, toujours une seule connexion.
    expect(wrapper.findComponent(Terminal).vm).toBe(instance);
    expect(terminalMounts.count).toBe(1);

    // De retour dans le panneau inférieur : sous-onglet et élément y, plus
    // dans la zone d'édition.
    expect(wrapper.get('.ide-shell__terminal-item').text()).toContain('Terminal');
    expect(wrapper.find('#ide-bottom-terminal-body .ide-shell__terminal').exists()).toBe(true);
    expect(
      wrapper.find(`.ide-shell__documents #${docPanelId('terminal:1')}`).exists(),
    ).toBe(false);
  });

  it('un terminal dans l\'éditeur ne ferme pas la voie : « + » ouvre un second terminal sans le remonter', async () => {
    const wrapper = await mountShellAttached();

    await openMenuOn('.ide-shell__terminal-item');
    await clickMenuItem('Déplacer dans l\'éditeur');
    const instance = wrapper.findComponent(Terminal).vm;

    await wrapper.get('button[aria-label="Nouveau terminal"]').trigger('click');
    await flush();

    // Deux instances, chacune montée UNE fois : le premier n'a pas été remonté.
    expect(wrapper.findAllComponents(Terminal)).toHaveLength(2);
    expect(terminalMounts.count).toBe(2);
    expect(wrapper.findComponent(Terminal).vm).toBe(instance);

    // Le premier reste dans la zone d'édition ; le second est dans le panneau
    // inférieur (sous-onglet « Terminal 2 »).
    expect(
      wrapper.find(`.ide-shell__documents #${docPanelId('terminal:1')}`).exists(),
    ).toBe(true);
    const items = wrapper.findAll('.ide-shell__terminal-item');
    expect(items).toHaveLength(1);
    expect(items[0].text()).toContain('Terminal 2');
  });
});

// --- Glisser-déposer des terminaux dans les deux sens
// (ide.sdd 0.1.1-alpha.2, Scenarios « un sous-onglet de terminal se glisse
// dans l'éditeur » / « un terminal de l'éditeur revient dans le panneau par
// glisser-déposer ») : le sous-onglet d'un terminal se glisse sur la barre
// d'onglets d'un groupe, et son onglet se dépose sur la barre de sous-onglets
// du panneau inférieur — SANS remontage (même élément téléporté, même
// connexion). Un onglet de fichier déposé sur le panneau inférieur ne bouge
// pas (le panneau est réservé aux terminaux).

/** `dataTransfer` minimal contrôlable (jsdom n'implémente pas `DataTransfer` —
 *  même aide que `IdeTabs.spec.ts`). */
function createDataTransfer(): DataTransfer {
  const store = new Map<string, string>();
  return {
    setData: (format: string, value: string) => store.set(format, value),
    getData: (format: string) => store.get(format) ?? '',
    effectAllowed: 'none',
    dropEffect: 'none',
  } as unknown as DataTransfer;
}

/** Événement de drag porteur d'un `dataTransfer` contrôlable. */
function dragEvent(type: string, dataTransfer: DataTransfer): Event {
  const event = new Event(type, { bubbles: true, cancelable: true });
  Object.defineProperty(event, 'dataTransfer', { value: dataTransfer });
  return event;
}

describe('IdeShell — glisser-déposer des terminaux dans les deux sens (ide.sdd 0.1.1-alpha.2)', () => {
  // Montage attaché au document : le portail du menu contextuel (reka-ui) vit
  // dans `document.body`, comme les tests d'accessibilité de la tâche F3.
  async function mountShellAttached(): Promise<VueWrapper> {
    current = mount(IdeShell, {
      props: { sandboxName: 'foo' },
      global: { plugins: [testRouter()] },
      attachTo: document.body,
    });
    await flush();
    return current;
  }

  afterEach(() => {
    if (current?.exists()) current.unmount();
    current = undefined;
    document.body.innerHTML = '';
  });

  /** Ouvre le menu contextuel d'un élément (contextmenu sur l'élément) : le
   *  portail de reka-ui téléporte les items dans `document.body`. */
  async function openMenuOn(selector: string): Promise<void> {
    current!.get(selector).element.dispatchEvent(
      new MouseEvent('contextmenu', { bubbles: true, cancelable: true }),
    );
    await flush();
  }

  /** Clique l'item de menu dont le libellé contient `label`. */
  async function clickMenuItem(label: string): Promise<void> {
    const item = [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].find(
      (el) => (el.textContent ?? '').includes(label),
    );
    expect(item, `un item « ${label} » doit exister`).toBeTruthy();
    item!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    await flush();
  }

  it('un sous-onglet de terminal se glisse dans l\'éditeur : déposé sur la barre d\'un groupe, il y devient un onglet, sans remontage', async () => {
    const wrapper = await mountShellAttached();

    // Given un terminal dans le panneau inférieur et un fichier ouvert.
    captured.openFile!('src/main.rs');
    await flush();
    const instance = wrapper.findComponent(Terminal).vm;
    expect(terminalMounts.count).toBe(1);
    // L'élément téléporté du terminal (même nœud DOM après le déplacement).
    const termEl = wrapper.get('.ide-shell__terminal').element;

    // When son sous-onglet est glissé sur la barre d'onglets d'un groupe et
    // déposé (le drag porte l'id du document dans le `dataTransfer`).
    const dt = createDataTransfer();
    wrapper.get('.ide-shell__terminal-item').element.dispatchEvent(dragEvent('dragstart', dt));
    const bar = wrapper.get('.ide-tabs');
    bar.element.dispatchEvent(dragEvent('dragover', dt));
    bar.element.dispatchEvent(dragEvent('drop', dt));
    await flush();

    // Then le terminal est un onglet de ce groupe…
    expect(wrapper.findComponent(IdeTabs).find('[data-doc-id="terminal:1"]').exists()).toBe(true);
    expect(wrapper.find(`.ide-shell__documents #${docPanelId('terminal:1')}`).exists()).toBe(true);
    // …sans remontage : même instance de composant, même élément (téléporté
    // dans la zone d'édition), donc une seule connexion /ws/terminal.
    expect(wrapper.findComponent(Terminal).vm).toBe(instance);
    expect(terminalMounts.count).toBe(1);
    expect(wrapper.find('.ide-shell__documents').element.contains(termEl)).toBe(true);
    expect(wrapper.find('#ide-bottom-terminal-body .ide-shell__terminal').exists()).toBe(false);
  });

  it('un terminal de l\'éditeur revient dans le panneau par glisser-déposer : déposé sur la barre de sous-onglets, il redevient le sous-onglet actif, sans remontage ; un onglet de fichier déposé au même endroit ne bouge pas', async () => {
    const wrapper = await mountShellAttached();

    // Given un terminal en onglet dans un groupe (déplacé par le menu
    // contextuel — le glisser-déposer sens inverse est testé ci-dessus).
    await openMenuOn('.ide-shell__terminal-item');
    await clickMenuItem('Déplacer dans l\'éditeur');
    const instance = wrapper.findComponent(Terminal).vm;
    expect(terminalMounts.count).toBe(1);
    const termEl = wrapper.get('.ide-shell__terminal').element;

    // When son onglet est glissé depuis la barre et déposé sur la barre de
    // sous-onglets du panneau inférieur.
    const dt = createDataTransfer();
    wrapper
      .get('.ide-tabs__item[data-doc-id="terminal:1"]')
      .element.dispatchEvent(dragEvent('dragstart', dt));
    const bottomBar = wrapper.get('.ide-shell__terminal-tabs');
    bottomBar.element.dispatchEvent(dragEvent('dragover', dt));
    bottomBar.element.dispatchEvent(dragEvent('drop', dt));
    await flush();

    // Then il redevient le sous-onglet actif du panneau, sans remontage :
    // même instance, même élément (de retour dans le corps du panneau), son
    // sous-onglet est sélectionné, plus d'onglet dans le groupe.
    expect(wrapper.findComponent(Terminal).vm).toBe(instance);
    expect(terminalMounts.count).toBe(1);
    expect(wrapper.find('.ide-shell__terminal-body').element.contains(termEl)).toBe(true);
    expect(wrapper.find('#ide-bottom-terminal-body .ide-shell__terminal').exists()).toBe(true);
    expect(wrapper.find(`.ide-shell__documents #${docPanelId('terminal:1')}`).exists()).toBe(false);
    const item = wrapper.get('.ide-shell__terminal-item[data-terminal-id="terminal:1"]');
    expect(item.find('.ide-shell__terminal-tab[aria-selected="true"]').exists()).toBe(true);

    // Un onglet de fichier déposé au même endroit ne bouge pas : le panneau
    // inférieur est réservé aux terminaux (garde du modèle).
    captured.openFile!('src/main.rs');
    await flush();
    const dt2 = createDataTransfer();
    wrapper
      .get('.ide-tabs__item[data-doc-id="editor:src/main.rs"]')
      .element.dispatchEvent(dragEvent('dragstart', dt2));
    bottomBar.element.dispatchEvent(dragEvent('dragover', dt2));
    bottomBar.element.dispatchEvent(dragEvent('drop', dt2));
    await flush();

    expect(wrapper.findComponent(IdeTabs).find('[data-doc-id="editor:src/main.rs"]').exists()).toBe(true);
    // Le panneau inférieur n'a toujours que le sous-onglet du terminal.
    const items = wrapper.findAll('.ide-shell__terminal-item');
    expect(items).toHaveLength(1);
    expect(items[0].attributes('data-terminal-id')).toBe('terminal:1');
  });
});

// --- Deux groupes d'onglets côte à côte -------------------------------------------
// La rangée du centre porte DEUX barres d'onglets : gauche et droit. La zone
// des documents est une grille d'une ou deux colonnes ; chaque conteneur (et
// l'élément téléporté d'un terminal) porte sa colonne selon son groupe. Aucun
// composant n'est remonté quand un document change de groupe.

describe('IdeShell — deux groupes d\'onglets côte à côte', () => {
  // Montage attaché au document : le portail du menu contextuel (reka-ui) vit
  // dans `document.body`.
  async function mountShellAttached(): Promise<VueWrapper> {
    current = mount(IdeShell, {
      props: { sandboxName: 'foo' },
      global: { plugins: [testRouter()] },
      attachTo: document.body,
    });
    await flush();
    return current;
  }

  afterEach(() => {
    if (current?.exists()) current.unmount();
    current = undefined;
    document.body.innerHTML = '';
  });

  /** Ouvre le menu contextuel d'un élément (contextmenu sur l'élément). */
  async function openMenuOn(selector: string): Promise<void> {
    current!.get(selector).element.dispatchEvent(
      new MouseEvent('contextmenu', { bubbles: true, cancelable: true }),
    );
    await flush();
  }

  /** Clique l'item de menu dont le libellé contient `label`. */
  async function clickMenuItem(label: string): Promise<void> {
    const item = [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].find(
      (el) => (el.textContent ?? '').includes(label),
    );
    expect(item, `un item « ${label} » doit exister`).toBeTruthy();
    item!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    await flush();
  }

  it('déplacer un fichier à droite : deux barres d\'onglets, les deux documents visibles sans remontage ; fermer le dernier de droite rend une seule colonne', async () => {
    const wrapper = await mountShellAttached();

    // Given : deux fichiers ouverts — tous deux dans le groupe gauche.
    captured.openFile!('src/main.rs');
    captured.openFile!('Cargo.toml');
    await flush();

    // Une seule colonne et une seule barre d'onglets au départ.
    expect(wrapper.findAllComponents(IdeTabs)).toHaveLength(1);
    const docZone = wrapper.get('.ide-shell__documents');
    expect(docZone.classes()).not.toContain('ide-shell__documents--split');

    // Références DOM/instances AVANT le déplacement (preuve du non-remontage).
    const mainDocEl = wrapper.get(`#${CSS.escape(docPanelId('editor:src/main.rs'))}`).element;
    const mainEditorVm = wrapper
      .findAllComponents(Editor)
      .find((e) => e.props('path') === 'src/main.rs')!
      .vm;

    // When : « Déplacer à droite » au menu contextuel de l'onglet.
    await openMenuOn('[data-doc-id="editor:src/main.rs"]');
    await clickMenuItem('Déplacer à droite');

    // Then : deux barres d'onglets — gauche (Cargo.toml) et droite (main.rs,
    // le document déplacé y est actif).
    const bars = wrapper.findAllComponents(IdeTabs);
    expect(bars).toHaveLength(2);
    expect(bars[0].findAll('.tab-title').map((t) => t.text())).toEqual(['Cargo.toml']);
    expect(bars[1].findAll('.tab-title').map((t) => t.text())).toEqual(['main.rs']);
    // Le groupe droit a des documents → la zone devient une grille à deux
    // colonnes.
    expect(docZone.classes()).toContain('ide-shell__documents--split');

    // Les DEUX documents sont visibles (chacun est l'actif de son groupe) et
    // AUCUN n'est remonté : mêmes éléments DOM, même instance d'Editor.
    const containers = wrapper.findAll('.ide-shell__document');
    expect(containers).toHaveLength(2);
    for (const container of containers) {
      expect(container.attributes('style') ?? '').not.toContain('display: none');
    }
    expect(wrapper.get(`#${CSS.escape(docPanelId('editor:src/main.rs'))}`).element).toBe(mainDocEl);
    expect(
      wrapper.findAllComponents(Editor).find((e) => e.props('path') === 'src/main.rs')!.vm,
    ).toBe(mainEditorVm);
    // Colonne de grille selon le groupe.
    const moved = wrapper.get(`#${CSS.escape(docPanelId('editor:src/main.rs'))}`);
    expect(moved.attributes('style') ?? '').toContain('grid-column: 2');
    const kept = wrapper.get(`#${CSS.escape(docPanelId('editor:Cargo.toml'))}`);
    expect(kept.attributes('style') ?? '').toContain('grid-column: 1');

    // When : fermeture du dernier document du groupe droit (son onglet est
    // actif → son bouton de fermeture est visible).
    await bars[1].get('[data-doc-id="editor:src/main.rs"] .tab-close').trigger('click');
    await flush();

    // Then : le groupe droit est vidé — une seule barre d'onglets, une seule
    // colonne, et le document restant visible.
    expect(wrapper.findAllComponents(IdeTabs)).toHaveLength(1);
    expect(docZone.classes()).not.toContain('ide-shell__documents--split');
    const remaining = wrapper.findAll('.ide-shell__document');
    expect(remaining).toHaveLength(1);
    expect(remaining[0].attributes('style') ?? '').not.toContain('display: none');
    expect(remaining[0].attributes('style') ?? '').toContain('grid-column: 1');
  });

  // --- Glisser-déposer des onglets : `IdeTabs` émet move(id, groupe, index)
  //     et `IdeShell` le transmet à `useIdeDocuments().moveTo` (réordonner
  //     ou changer de groupe — lot « Déplacer et réordonner »).

  it('le move d\'IdeTabs transmet l\'index cible à moveTo : réordonner dans le groupe', async () => {
    const wrapper = await mountShellAttached();
    captured.openFile!('src/main.rs');
    captured.openFile!('Cargo.toml');
    captured.openFile!('README.md');
    await flush();

    const bar = wrapper.findAllComponents(IdeTabs)[0]!;
    expect(bar.findAll('.tab-title').map((t) => t.text())).toEqual([
      'main.rs',
      'Cargo.toml',
      'README.md',
    ]);

    // When : lâcher main.rs sur Cargo.toml (index 1 du groupe d'arrivée).
    bar.vm.$emit('move', 'editor:src/main.rs', 'left', 1);
    await flush();

    // Then : main.rs prend la place de Cargo.toml — l'index a bien été transmis.
    expect(bar.findAll('.tab-title').map((t) => t.text())).toEqual([
      'Cargo.toml',
      'main.rs',
      'README.md',
    ]);
  });

  it('le move d\'IdeTabs transmet le groupe d\'arrivée : changer de groupe à l\'index demandé', async () => {
    const wrapper = await mountShellAttached();
    captured.openFile!('src/main.rs');
    captured.openFile!('Cargo.toml');
    await flush();

    const left = wrapper.findAllComponents(IdeTabs)[0]!;
    // When : lâcher main.rs sur le premier onglet du groupe droit.
    left.vm.$emit('move', 'editor:src/main.rs', 'right', 0);
    await flush();

    // Then : le groupe droit existe et main.rs y est (seul → index respecté).
    const bars = wrapper.findAllComponents(IdeTabs);
    expect(bars).toHaveLength(2);
    expect(bars[1].findAll('.tab-title').map((t) => t.text())).toEqual(['main.rs']);
    expect(bars[0].findAll('.tab-title').map((t) => t.text())).toEqual(['Cargo.toml']);
  });

  it('chaque barre d\'onglets reçoit son groupe (prop group)', async () => {
    const wrapper = await mountShellAttached();
    captured.openFile!('src/main.rs');
    captured.openFile!('Cargo.toml');
    await flush();
    wrapper.findAllComponents(IdeTabs)[0]!.vm.$emit('move', 'editor:src/main.rs', 'right', 0);
    await flush();
    const bars = wrapper.findAllComponents(IdeTabs);
    expect(bars[0].props('group')).toBe('left');
    expect(bars[1].props('group')).toBe('right');
  });
});

describe('IdeShell — les panneaux latéraux ne touchent pas le bord', () => {
  /** Déclarations de la règle CSS d'un sélecteur dans une source `.vue`. */
  function cssRule(source: string, selector: string): string {
    const escaped = selector.replace(/\./g, '\\.');
    const match = source.match(new RegExp(`${escaped}\\s*\\{([^}]*)\\}`));
    expect(match, `la règle ${selector} doit exister dans la source`).not.toBeNull();
    return match![1];
  }

  // Scenario « les panneaux latéraux ne touchent pas le bord » (ide.sdd) : les
  // panneaux « Artefacts », « Flux » et « Mémoire » de la barre latérale ont
  // chacun 8 px de marge à gauche et à droite. jsdom ne met rien en page : la
  // marge se vérifie sur la règle CSS de la source (`.ide-shell__side-widget`)
  // et sur la classe posée sur les trois widgets du gabarit — montés en
  // permanence (`v-show`) dès qu'un projet est connu.
  it('les panneaux « Artefacts », « Flux » et « Mémoire » ont 8 px de marge à gauche et à droite', async () => {
    // La règle : 8 px à gauche et à droite (`margin: 0 8px`).
    expect(cssRule(ideShellSource, '.ide-shell__side-widget')).toMatch(/margin:\s*0\s+8px\b/);

    current = mount(IdeShell, {
      props: { sandboxName: 'foo', projectName: 'demo' },
      global: { plugins: [testRouter()] },
    });
    await flush();

    // Les trois widgets portent la classe — et eux seuls.
    const widgets = current.findAll('.ide-shell__side-widget');
    expect(widgets).toHaveLength(3);
    for (const stub of ['artifacts-widget-stub', 'feed-widget-stub', 'memory-widget-stub']) {
      expect(current.get(`.${stub}`).classes(), `le widget ${stub} porte la classe`).toContain(
        'ide-shell__side-widget',
      );
    }
  });
});

// --- Scenario « quitter l'IDE avec une mémoire modifiée » (ide.sdd) ------------
// Quitter l'IDE (lien, rail, fil d'Ariane, changement de sandbox sur la même
// route) ou recharger la page avec au moins une MÉMOIRE modifiée demande une
// confirmation ; refusée, on reste et la saisie est intacte. Les fichiers, à
// enregistrement automatique, ne déclenchent JAMAIS la question. Les écouteurs
// (garde de route + `beforeunload`) sont retirés au démontage.

describe('IdeShell — quitter l\'IDE avec une mémoire modifiée (ide.sdd)', () => {
  /** Monte l'IDE d'une sandbox avec projet connu, déjà sur sa route
   *  (`/p/demo/s/foo`), et retourne le routeur pour naviguer. */
  async function mountOnIdeRoute(): Promise<ReturnType<typeof testRouter>> {
    const router = testRouter();
    await router.push('/p/demo/s/foo');
    current = mount(IdeShell, {
      props: { sandboxName: 'foo', projectName: 'demo' },
      global: { plugins: [router] },
    });
    await flush();
    return router;
  }

  /** Ouvre la mémoire `m-1` dans un onglet et la marque modifiée (saisie en
   *  attente — le point ● de l'onglet). */
  async function openDirtyMemory(wrapper: VueWrapper): Promise<void> {
    getMemory.mockResolvedValue({
      id: 'm-1',
      title: 'Convention du dépôt',
      body: 'corps de la mémoire',
    });
    captured.ideOpen!('memory', 'm-1', 'Convention du dépôt');
    await flush();
    await flush();
    const editor = wrapper.findComponent(MemoryEditor);
    expect(editor.exists()).toBe(true);
    editor.vm.$emit('dirty', true);
    await flush();
  }

  it('quitter avec une mémoire modifiée : confirmation demandée ; refusée, la route et l\'onglet restent (saisie intacte)', async () => {
    const confirmSpy = vi.spyOn(window, 'confirm').mockReturnValue(false);
    const router = await mountOnIdeRoute();
    const wrapper = current!;
    await openDirtyMemory(wrapper);

    await router.push('/');
    await flush();

    expect(confirmSpy).toHaveBeenCalledTimes(1);
    // Refus : la navigation est annulée et la saisie intacte — le document
    // mémoire est toujours ouvert, toujours modifié.
    expect(router.currentRoute.value.path).toBe('/p/demo/s/foo');
    expect(wrapper.findComponent(MemoryEditor).exists()).toBe(true);
    expect(wrapper.findComponent(IdeTabs).find('.dirty-dot').exists()).toBe(true);
  });

  it('quitter avec une mémoire modifiée : acceptée, la navigation passe', async () => {
    const confirmSpy = vi.spyOn(window, 'confirm').mockReturnValue(true);
    const router = await mountOnIdeRoute();
    const wrapper = current!;
    await openDirtyMemory(wrapper);

    await router.push('/');
    await flush();

    expect(confirmSpy).toHaveBeenCalledTimes(1);
    expect(router.currentRoute.value.path).toBe('/');
  });

  it('changement de sandbox sur la même route : la garde s\'applique aussi', async () => {
    const confirmSpy = vi.spyOn(window, 'confirm').mockReturnValue(false);
    const router = await mountOnIdeRoute();
    const wrapper = current!;
    await openDirtyMemory(wrapper);

    // `/p/demo/s/foo` → `/p/demo/s/bar` : même route record, autre sandbox.
    await router.push('/p/demo/s/bar');
    await flush();

    expect(confirmSpy).toHaveBeenCalledTimes(1);
    expect(router.currentRoute.value.path).toBe('/p/demo/s/foo');
    expect(wrapper.findComponent(MemoryEditor).exists()).toBe(true);
  });

  it('sans mémoire modifiée : aucune question — un fichier modifié seul (autosave) ne déclenche pas la garde', async () => {
    const confirmSpy = vi.spyOn(window, 'confirm').mockReturnValue(false);
    const router = await mountOnIdeRoute();
    const wrapper = current!;

    captured.openFile!('src/main.rs');
    await flush();
    const editor = wrapper.findComponent(Editor);
    editor.vm.$emit('dirty', true);
    await flush();
    // Le fichier est bien marqué modifié (point ●) — mais c'est un FICHIER :
    // l'enregistrement automatique le rendra propre, aucune question.
    expect(wrapper.findComponent(IdeTabs).find('.dirty-dot').exists()).toBe(true);

    await router.push('/');
    await flush();

    expect(confirmSpy).not.toHaveBeenCalled();
    expect(router.currentRoute.value.path).toBe('/');
  });

  it('rechargement de page : beforeunload intercepté tant qu\'une mémoire est modifiée ; écouteur retiré au démontage', async () => {
    const addSpy = vi.spyOn(window, 'addEventListener');
    const removeSpy = vi.spyOn(window, 'removeEventListener');
    await mountOnIdeRoute();
    const wrapper = current!;

    // Sans mémoire modifiée : le rechargement n'est pas intercepté.
    const neutre = new Event('beforeunload', { cancelable: true });
    window.dispatchEvent(neutre);
    expect(neutre.defaultPrevented).toBe(false);

    await openDirtyMemory(wrapper);

    // Mémoire modifiée : le navigateur est prévenu (preventDefault — la boîte
    // de dialogue « quitter la page ? » du navigateur).
    const garde = new Event('beforeunload', { cancelable: true });
    window.dispatchEvent(garde);
    expect(garde.defaultPrevented).toBe(true);

    // Démonté : l'écouteur `beforeunload` est retiré (et avait bien été posé).
    wrapper.unmount();
    current = undefined;
    expect(
      addSpy.mock.calls.some(([nom]) => nom === 'beforeunload'),
      'l\'écouteur beforeunload a été posé',
    ).toBe(true);
    expect(
      removeSpy.mock.calls.some(([nom]) => nom === 'beforeunload'),
      'l\'écouteur beforeunload est retiré au démontage',
    ).toBe(true);
  });

  it('démonté : la garde de route est retirée — naviguer sans question', async () => {
    const confirmSpy = vi.spyOn(window, 'confirm').mockReturnValue(false);
    const router = await mountOnIdeRoute();
    const wrapper = current!;
    await openDirtyMemory(wrapper);

    wrapper.unmount();
    current = undefined;

    await router.push('/');
    await flush();

    expect(confirmSpy).not.toHaveBeenCalled();
    expect(router.currentRoute.value.path).toBe('/');
  });
});

// --- Scenario « le titre suit un renommage » (ide.sdd) --------------------------
// L'enregistrement réussi d'une mémoire (émis par `panels/MemoryEditor.vue`
// avec le titre FIGÉ envoyé) renomme l'onglet (`setTitle` du document
// `memory:<clé>`) et fait relire la liste du panneau « Mémoire » via le
// compteur `memory-version` fourni par IdeShell (modèle `git-version`).

describe('IdeShell — le titre suit un renommage (ide.sdd)', () => {
  it('enregistrement réussi : l\'onglet prend le nouveau titre et le panneau « Mémoire » relit sa liste', async () => {
    getMemory.mockResolvedValue({
      id: 'm-1',
      title: 'Convention du dépôt',
      body: 'corps de la mémoire',
    });
    const router = testRouter();
    await router.push('/p/demo/s/foo');
    current = mount(IdeShell, {
      props: { sandboxName: 'foo', projectName: 'demo' },
      global: { plugins: [router] },
    });
    await flush();
    const wrapper = current;

    captured.ideOpen!('memory', 'm-1', 'Convention du dépôt');
    await flush();
    await flush();

    // IdeShell fournit le compteur `memory-version` que le widget Mémoire
    // injecte : il existe et vaut un entier avant l'enregistrement.
    expect(captured.memoryVersion).toBeDefined();
    const avant = captured.memoryVersion!.value;

    const editor = wrapper.findComponent(MemoryEditor);
    expect(editor.exists()).toBe(true);
    // L'éditeur émet `saved` avec le titre FIGÉ envoyé à l'API.
    editor.vm.$emit('saved', 'Nouveau titre');
    await flush();

    // L'onglet porte le nouveau titre ; le compteur a été incrémenté — le
    // widget Mémoire (qui l'injecte) relit sa liste.
    expect(
      wrapper.findComponent(IdeTabs).findAll('.tab-title').map((t) => t.text()),
    ).toEqual(['Nouveau titre']);
    expect(captured.memoryVersion!.value).toBe(avant + 1);
  });
});

// --- Aperçu Markdown (ide.sdd, Scenarios « ouvrir l'aperçu à côté »,
//     « aperçu depuis l'arborescence », « l'aperçu suit la frappe » et
//     « l'aperçu n'exécute ni ne télécharge rien ») — CÂBLAGE de la coquille :
//     les TROIS points d'entrée du Scenario « ouvrir l'aperçu à côté »
//     (bouton « Aperçu » de l'éditeur, entrée « Ouvrir l'aperçu à côté » du
//     menu d'onglet, entrée « Ouvrir l'aperçu » du menu contextuel de
//     l'arborescence — action injectée `open-preview`), le registre du texte
//     vivant fourni (publish/unpublish) et le document `preview:<chemin>`
//     monté dans l'AUTRE groupe du centre. Le rendu du composant
//     (markdown-it, sécurité, défilement) est testé dans
//     `panels/MarkdownPreview.spec.ts` ; l'entrée du menu d'onglet (présence,
//     emit) dans `IdeTabs.spec.ts` ; l'entrée de l'arborescence (présence,
//     inject) dans `panels/Explorer.spec.ts`.

describe('IdeShell — aperçu Markdown : points d\'entrée et texte vivant (ide.sdd)', () => {
  it('fournit un registre de texte vivant fonctionnel (Scenario « l\'aperçu suit la frappe »)', async () => {
    await mountShell();
    captured.openFile!('docs/guide.md');
    await flush();

    const source = captured.previewTextSource;
    expect(source, 'le registre « preview-text » doit être fourni').toBeDefined();
    source!.publish('docs/guide.md', '# vif');
    expect(source!.texts['docs/guide.md']).toBe('# vif');
    // L'éditeur fermé retire son texte : l'aperçu retombe sur le fichier
    // lu dans la sandbox.
    source!.unpublish('docs/guide.md');
    expect(source!.texts['docs/guide.md']).toBeUndefined();
  });

  // Scenario « les deux groupes restent côte à côte » : sans ligne imposée, la
  // grille renvoie à la ligne suivante un document de gauche placé après un de droite.
  it('tout document du centre est sur la première ligne, même ouvert après l’aperçu', async () => {
    const wrapper = await mountShell();
    captured.openFile!('docs/guide.md');
    await flush();
    await wrapper.get('[data-test="ide-preview-button"]').trigger('click');
    await flush();
    captured.openFile!('Cargo.toml');
    await flush();

    const containers = wrapper.findAll('.ide-shell__document');
    expect(containers.length).toBe(3);
    for (const container of containers) {
      expect((container.element as HTMLElement).style.gridRow).toBe('1');
    }
    wrapper.unmount();
  });

  it('bouton « Aperçu » : document preview:<chemin> dans l\'autre groupe, éditeur intact ; redemander, pas de doublon', async () => {
    const wrapper = await mountShell();
    captured.openFile!('docs/guide.md');
    await flush();

    // Le bouton « Aperçu » couronne l'éditeur d'un fichier markdown
    // (ide.sdd, Scenario « ouvrir l'aperçu à côté »).
    const button = wrapper.get('[data-test="ide-preview-button"]');
    expect(button.text()).toBe('Aperçu');

    await button.trigger('click');
    await flush();

    // Deux barres d'onglets : l'éditeur reste à gauche, l'aperçu s'ouvre à
    // droite (le droit est créé au besoin).
    const bars = wrapper.findAllComponents(IdeTabs);
    expect(bars).toHaveLength(2);
    expect((bars[0]!.props('documents') as IdeDocument[]).map((d) => d.id)).toEqual([
      'editor:docs/guide.md',
    ]);
    expect((bars[1]!.props('documents') as IdeDocument[]).map((d) => d.id)).toEqual([
      'preview:docs/guide.md',
    ]);

    // L'onglet de l'aperçu porte « Aperçu · <nom> » — dans la barre du groupe
    // d'arrivée (le droit), pas dans celle de l'éditeur.
    const previewBar = bars.find((bar) =>
      bar.find('[data-doc-id="preview:docs/guide.md"]').exists(),
    );
    expect(previewBar, 'l\'aperçu doit avoir sa barre d\'onglets').toBeDefined();
    expect(
      previewBar!.find('[data-doc-id="preview:docs/guide.md"] .tab-title').text(),
    ).toBe('Aperçu · guide.md');

    // MarkdownPreview est monté dans le panneau du document, avec le chemin
    // du fichier.
    const preview = wrapper.findComponent(MarkdownPreview);
    expect(preview.exists()).toBe(true);
    expect(preview.props('path')).toBe('docs/guide.md');
    expect(captured.previewPath).toBe('docs/guide.md');

    // L'éditeur reste visible (son conteneur n'est pas masqué) et reste
    // l'actif de SON groupe : les deux documents sont les actifs de leur
    // groupe (Scenario « l'éditeur reste visible et garde le focus »).
    const containers = wrapper.findAll('.ide-shell__document');
    expect(containers).toHaveLength(2);
    for (const container of containers) {
      expect(container.attributes('style') ?? '').not.toContain('display: none');
    }
    expect(bars[0]!.props('activeId')).toBe('editor:docs/guide.md');

    // Redemander (bouton) : le même onglet, jamais de doublon.
    await wrapper.get('[data-test="ide-preview-button"]').trigger('click');
    await flush();
    const barsAfter = wrapper.findAllComponents(IdeTabs);
    expect(barsAfter).toHaveLength(2);
    expect(barsAfter[1]!.props('documents')).toHaveLength(1);
    expect(wrapper.findAllComponents(MarkdownPreview)).toHaveLength(1);
  });

  it('un autre type de fichier : pas de bouton « Aperçu » (Scenario « ouvrir l\'aperçu à côté »)', async () => {
    const wrapper = await mountShell();
    captured.openFile!('src/main.rs');
    await flush();

    // Ni bouton pour un fichier qui n'est pas markdown.
    expect(wrapper.find('[data-test="ide-preview-button"]').exists()).toBe(false);
    expect(wrapper.findComponent(IdeTabs).findAll('.tab')).toHaveLength(1);
    expect(wrapper.findComponent(MarkdownPreview).exists()).toBe(false);
  });

  it('menu de l\'onglet : « Ouvrir l\'aperçu à côté » ouvre l\'aperçu dans l\'autre groupe', async () => {
    const wrapper = await mountShell();
    captured.openFile!('docs/guide.md');
    await flush();

    // Clic droit sur l'onglet de l'éditeur : le menu contextuel (reka-ui)
    // est téléporté dans `document.body`.
    wrapper
      .get('[data-doc-id="editor:docs/guide.md"]')
      .element.dispatchEvent(
        new MouseEvent('contextmenu', { bubbles: true, cancelable: true }),
      );
    await flush();
    const items = [...document.querySelectorAll('[role="menuitem"]')];
    expect(
      items.some((el) => el.textContent?.includes('Fermer')),
      'le menu contextuel de l\'onglet doit s\'ouvrir',
    ).toBe(true);
    const item = items.find((el) =>
      el.textContent?.includes('Ouvrir l\'aperçu à côté'),
    );
    expect(item, 'l\'entrée « Ouvrir l\'aperçu à côté » doit exister').toBeTruthy();
    item!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    await flush();

    // Le document preview est ouvert dans l'AUTRE groupe du centre.
    const bars = wrapper.findAllComponents(IdeTabs);
    expect(bars).toHaveLength(2);
    expect((bars[1]!.props('documents') as IdeDocument[]).map((d) => d.id)).toEqual([
      'preview:docs/guide.md',
    ]);
    expect(wrapper.findComponent(MarkdownPreview).exists()).toBe(true);
    expect(captured.previewPath).toBe('docs/guide.md');
  });

  it("arborescence : l'action injectée `open-preview` ouvre SEUL l'aperçu — aucun éditeur créé, dans le dernier groupe utilisé, actif ; redemander, pas de doublon (Scenario « aperçu depuis l'arborescence »)", async () => {
    const wrapper = await mountShell();
    expect(
      captured.openPreview,
      "l'action injectée `open-preview` doit être fournie par IdeShell",
    ).toBeDefined();

    // Le fichier n'est pas ouvert : SEUL l'aperçu s'ouvre — AUCUN éditeur
    // n'est créé (Scenario « aperçu depuis l'arborescence », ide.sdd).
    captured.openPreview!('docs/guide.md');
    await flush();

    // Un seul groupe : l'aperçu y est, dans le dernier groupe utilisé.
    const bars = wrapper.findAllComponents(IdeTabs);
    expect(bars).toHaveLength(1);
    expect((bars[0]!.props('documents') as IdeDocument[]).map((d) => d.id)).toEqual([
      'preview:docs/guide.md',
    ]);
    expect(bars[0]!.props('activeId')).toBe('preview:docs/guide.md');
    // Aucun éditeur monté : le document preview seul l'est.
    expect(wrapper.findComponent(Editor).exists()).toBe(false);
    expect(wrapper.findComponent(MarkdownPreview).exists()).toBe(true);
    expect(captured.previewPath).toBe('docs/guide.md');

    // Redemander : le même onglet, jamais de doublon.
    captured.openPreview!('docs/guide.md');
    await flush();
    expect(wrapper.findAllComponents(MarkdownPreview)).toHaveLength(1);
    expect(wrapper.findComponent(IdeTabs)!.props('documents')).toHaveLength(1);
  });

  it('arborescence avec éditeur ouvert sur le chemin : l\'aperçu s\'ouvre dans l\'autre groupe comme par le bouton, l\'éditeur reste (Scenario « aperçu depuis l\'arborescence »)', async () => {
    const wrapper = await mountShell();
    captured.openFile!('docs/guide.md');
    await flush();

    captured.openPreview!('docs/guide.md');
    await flush();

    // L'éditeur reste dans son groupe ; l'aperçu s'ouvre dans l'AUTRE.
    const bars = wrapper.findAllComponents(IdeTabs);
    expect(bars).toHaveLength(2);
    expect((bars[0]!.props('documents') as IdeDocument[]).map((d) => d.id)).toEqual([
      'editor:docs/guide.md',
    ]);
    expect((bars[1]!.props('documents') as IdeDocument[]).map((d) => d.id)).toEqual([
      'preview:docs/guide.md',
    ]);
    expect(bars[0]!.props('activeId')).toBe('editor:docs/guide.md');
  });

  it('focus DOM : les trois points d\'entrée le rendent à l\'éditeur concerné (Scenario « aperçu — le focus reste à l\'éditeur »)', async () => {
    const wrapper = await mountShell();
    captured.openFile!('docs/guide.md');
    await flush();

    // 1. Bouton « Aperçu » de l'éditeur : le focus (sur le bouton) revient à
    //    CodeMirror de l'éditeur concerné.
    await wrapper.get('[data-test="ide-preview-button"]').trigger('click');
    await flush();
    expect(
      captured.focusedEditorPaths,
      'le bouton « Aperçu » doit rendre le focus à l\'éditeur',
    ).toContain('docs/guide.md');

    // 2. Menu de l'onglet — « Ouvrir l'aperçu à côté » (onglet actif ou non) :
    //    même retour de focus, y compris en redemande (aperçu déjà ouvert).
    captured.focusedEditorPaths.length = 0;
    wrapper
      .get('[data-doc-id="editor:docs/guide.md"]')
      .element.dispatchEvent(
        new MouseEvent('contextmenu', { bubbles: true, cancelable: true }),
      );
    await flush();
    const items = [...document.querySelectorAll('[role="menuitem"]')];
    const item = items.find((el) =>
      el.textContent?.includes('Ouvrir l\'aperçu à côté'),
    );
    expect(item, 'l\'entrée « Ouvrir l\'aperçu à côté » doit exister').toBeTruthy();
    item!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    await flush();
    expect(captured.focusedEditorPaths).toContain('docs/guide.md');

    // 3. Arborescence — entrée « Ouvrir l'aperçu » du menu contextuel
    //    d'un fichier markdown (action injectée `open-preview`) : idem.
    captured.focusedEditorPaths.length = 0;
    captured.openPreview!('docs/guide.md');
    await flush();
    expect(captured.focusedEditorPaths).toContain('docs/guide.md');
  });

  it('le bouton « Aperçu » ne recouvre pas le panneau de recherche de l\'éditeur (garde source)', () => {
    // CodeMirror `search({ top: true })` (panel de recherche en haut de
    // l'éditeur, pleine largeur — `.cm-panel.cm-search`) : le bouton
    // « Aperçu » (haut à droite, en superposition) se cache tant que le
    // panneau est ouvert — sans cette règle, il recouvrirait le panneau.
    // jsdom n'applique pas les styles scopés (`:has()`) : la garde est au
    // niveau de la source, comme « plus de bibliothèque de docking ».
    expect(ideShellSource).toContain('.cm-panel.cm-search');
    expect(ideShellSource).toMatch(
      /\.ide-shell__document:has\(\.cm-panel\.cm-search\) \.ide-shell__preview-button \{[^}]*display: none;/,
    );
  });
});

// Scenario « visualiser une image » (ide.sdd) : « un fichier .png, .jpg,
// .jpeg, .gif, .webp, .avif, .bmp ou .ico — on l'ouvre (clic dans
// l'arborescence ou tout autre ouvreur de fichier) : un document
// preview:<chemin> l'affiche (panels/ImagePreview.sdd), aucun éditeur de
// texte n'est créé ». Les ouvriers de fichier d'IdeShell : l'action injectée
// `open-file` (clic d'arborescence, lien markdown relatif) et le paramètre
// `?file=` de la requête. Le rendu du composant est testé dans
// `panels/ImagePreview.spec.ts`.
describe('IdeShell — visualiser une image (ide.sdd, Scenario « visualiser une image »)', () => {
  it('open-file sur un PNG : document preview:<chemin> monté par ImagePreview, aucun éditeur', async () => {
    const wrapper = await mountShell();
    captured.openFile!('docs/logo.png');
    await flush();

    // Un seul document, l'aperçu — l'onglet porte « Aperçu · <nom> ».
    const tabs = wrapper.findComponent(IdeTabs);
    expect((tabs.props('documents') as IdeDocument[]).map((d) => d.id)).toEqual([
      'preview:docs/logo.png',
    ]);
    expect(tabs.findAll('.tab-title').map((t) => t.text())).toEqual(['Aperçu · logo.png']);

    // Aucun éditeur de texte : ImagePreview est monté, pas MarkdownPreview.
    expect(wrapper.findComponent(Editor).exists()).toBe(false);
    expect(wrapper.findComponent(MarkdownPreview).exists()).toBe(false);
    const preview = wrapper.findComponent(ImagePreview);
    expect(preview.exists()).toBe(true);
    expect(preview.props('path')).toBe('docs/logo.png');
    expect(captured.imagePreviewPath).toBe('docs/logo.png');
  });

  it('open-file sur un SVG : l\'éditeur de texte, PAS l\'aperçu ; son image s\'obtient par « Ouvrir l\'aperçu » (ligne And du Scenario « visualiser une image »)', async () => {
    // « un `.svg` n'est PAS une image matricielle : il s'ouvre dans l'éditeur
    // de texte comme tout fichier ; son image s'obtient par « Ouvrir
    // l'aperçu » » (ide.sdd, Scenario « visualiser une image »).
    const wrapper = await mountShell();
    captured.openFile!('assets/logo.svg');
    await flush();

    // Le SVG ouvre l'éditeur de texte : document `editor:<chemin>`, aucun
    // aperçu créé.
    const tabs = wrapper.findComponent(IdeTabs);
    expect((tabs.props('documents') as IdeDocument[]).map((d) => d.id)).toEqual([
      'editor:assets/logo.svg',
    ]);
    expect(wrapper.findComponent(Editor).exists()).toBe(true);
    expect(wrapper.findComponent(ImagePreview).exists()).toBe(false);
    expect(wrapper.findComponent(MarkdownPreview).exists()).toBe(false);

    // Son image s'obtient par « Ouvrir l'aperçu » (action injectée
    // `open-preview`, menu contextuel de l'arborescence) : l'aperçu
    // d'image s'ouvre dans l'AUTRE groupe (l'éditeur reste à gauche) et est
    // rendu par ImagePreview.
    captured.openPreview!('assets/logo.svg');
    await flush();
    const bars = wrapper.findAllComponents(IdeTabs);
    expect(bars).toHaveLength(2);
    expect((bars[0]!.props('documents') as IdeDocument[]).map((d) => d.id)).toEqual([
      'editor:assets/logo.svg',
    ]);
    expect((bars[1]!.props('documents') as IdeDocument[]).map((d) => d.id)).toEqual([
      'preview:assets/logo.svg',
    ]);
    expect(wrapper.findComponent(ImagePreview).exists()).toBe(true);
    expect(captured.imagePreviewPath).toBe('assets/logo.svg');
  });

  it('?file= sur une image : document preview:<chemin>, aucun éditeur (tout ouvreur de fichier)', async () => {
    // Même montage que « ouvrir à une position » : la requête porte `file`,
    // la navigation étant achevée avant le montage.
    const router = testRouter();
    await router.push({ path: '/p/demo/s/foo', query: { file: 'docs/logo.png' } });
    current = mount(IdeShell, {
      props: { sandboxName: 'foo', projectName: 'demo' },
      global: { plugins: [router] },
    });
    await flush();
    const wrapper = current!;

    const tabs = wrapper.findComponent(IdeTabs);
    expect((tabs.props('documents') as IdeDocument[]).map((d) => d.id)).toEqual([
      'preview:docs/logo.png',
    ]);
    expect(wrapper.findComponent(Editor).exists()).toBe(false);
    expect(wrapper.findComponent(ImagePreview).exists()).toBe(true);
    expect(captured.imagePreviewPath).toBe('docs/logo.png');
    // L'URL ne porte plus le paramètre (un rechargement ne le rejoue pas).
    expect(router.currentRoute.value.query).toEqual({});
  });

  it('un autre fichier ouvre toujours l\'éditeur (non-régression du routage)', async () => {
    const wrapper = await mountShell();
    captured.openFile!('src/main.rs');
    await flush();

    const tabs = wrapper.findComponent(IdeTabs);
    expect((tabs.props('documents') as IdeDocument[]).map((d) => d.id)).toEqual([
      'editor:src/main.rs',
    ]);
    expect(wrapper.findComponent(Editor).exists()).toBe(true);
    expect(wrapper.findComponent(ImagePreview).exists()).toBe(false);
  });
});

// --- Tâche 0.2.0 (ide.sdd, Scenario « exit ferme le terminal ») : le serveur
//     annonce la fin du shell d'un terminal par une trame Close code 1000,
//     raison `exit`, sur /ws/terminal ; `panels/Terminal.vue` n'émet `exit`
//     que pour ce couple (le garde « une coupure sans cette raison ne ferme
//     rien » vit là — Terminal.spec.ts). IdeShell ferme alors l'onglet du
//     terminal concerné, OÙ QU'IL SOIT (panneau inférieur ou éditeur). Si
//     c'était le dernier terminal, un terminal neuf le remplace et le panneau
//     inférieur se replie (le shell est mort : rien à afficher).

describe('IdeShell — exit ferme le terminal (ide.sdd, Scenario « exit ferme le terminal »)', () => {
  /** Vrai si l'élément est masqué (`v-show` pose `display: none`). */
  function isHidden(el: Element): boolean {
    return (el.getAttribute('style') ?? '').includes('display: none');
  }

  // Montage attaché au document pour le test « dans l'éditeur » : le portail
  // du menu contextuel (reka-ui) vit dans `document.body` — même pattern que
  // les lots IDE-B2 et F3.
  async function mountShellAttached(): Promise<VueWrapper> {
    current = mount(IdeShell, {
      props: { sandboxName: 'foo' },
      global: { plugins: [testRouter()] },
      attachTo: document.body,
    });
    await flush();
    return current;
  }

  afterEach(() => {
    if (current?.exists()) current.unmount();
    current = undefined;
    document.body.innerHTML = '';
  });

  /** Ouvre le menu contextuel d'un élément (contextmenu sur l'élément). */
  async function openMenuOn(selector: string): Promise<void> {
    current!.get(selector).element.dispatchEvent(
      new MouseEvent('contextmenu', { bubbles: true, cancelable: true }),
    );
    await flush();
  }

  /** Clique l'item de menu dont le libellé contient `label`. */
  async function clickMenuItem(label: string): Promise<void> {
    const item = [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].find(
      (el) => (el.textContent ?? '').includes(label),
    );
    expect(item, `un item « ${label} » doit exister`).toBeTruthy();
    item!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    await flush();
  }

  it('exit sur un terminal du panneau (deux terminaux) : son onglet se ferme, le survivant reste, le panneau ne se replie pas', async () => {
    const wrapper = await mountShell({ sandboxName: 'foo' });
    await wrapper.get('button[aria-label="Nouveau terminal"]').trigger('click');
    await flush();
    expect(wrapper.findAllComponents(Terminal)).toHaveLength(2);

    // When : le shell du premier terminal se termine — Terminal émet exit.
    wrapper.findAllComponents(Terminal)[0]!.vm.$emit('exit');
    await flush();

    // Then : son onglet se ferme (panneau inférieur) ; le survivant reste,
    // actif, sans remontage.
    expect(wrapper.findAllComponents(Terminal)).toHaveLength(1);
    expect(wrapper.findAll('.ide-shell__terminal-item')).toHaveLength(1);
    const tab = wrapper.get('.ide-shell__terminal-item [role="tab"]');
    expect(tab.text()).toBe('Terminal 2');
    expect(tab.attributes('aria-selected')).toBe('true');
    expect(terminalMounts.count).toBe(2);
    // Pas le dernier terminal : le panneau inférieur reste ouvert.
    expect(isHidden(wrapper.get('.ide-layout__bottom-body').element)).toBe(false);
  });

  it('exit sur un terminal de l\'éditeur : son onglet se ferme aussi — où qu\'il soit', async () => {
    const wrapper = await mountShellAttached();

    // Given : le terminal-1 déplacé dans l'éditeur (menu contextuel du
    // sous-onglet), et un second terminal dans le panneau pour qu'il ne soit
    // pas le dernier.
    await openMenuOn('.ide-shell__terminal-item');
    await clickMenuItem('Déplacer dans l\'éditeur');
    await wrapper.get('button[aria-label="Nouveau terminal"]').trigger('click');
    await flush();
    expect(wrapper.findAllComponents(Terminal)).toHaveLength(2);

    // When : le shell du terminal de l'éditeur se termine (ordre des
    // documents : terminal:1 — éditeur — puis terminal:2 — panneau).
    wrapper.findAllComponents(Terminal)[0]!.vm.$emit('exit');
    await flush();

    // Then : son onglet a disparu de la barre du centre ET de la zone des
    // documents ; le survivant du panneau reste, sans remontage.
    expect(
      wrapper.findComponent(IdeTabs).find('[data-doc-id="terminal:1"]').exists(),
    ).toBe(false);
    expect(
      wrapper.find(`.ide-shell__documents #${docPanelId('terminal:1')}`).exists(),
    ).toBe(false);
    expect(wrapper.findAllComponents(Terminal)).toHaveLength(1);
    expect(wrapper.get('.ide-shell__terminal-item [role="tab"]').text()).toBe('Terminal 2');
    // Montages : terminal:1 à l'ouverture, terminal:2 par le « + » — aucun
    // remontage au déplacement ni à la fermeture de l'autre.
    expect(terminalMounts.count).toBe(2);
    expect(isHidden(wrapper.get('.ide-layout__bottom-body').element)).toBe(false);
  });

  it('exit sur le dernier terminal : un terminal neuf le remplace et le panneau inférieur se replie', async () => {
    const wrapper = await mountShell({ sandboxName: 'foo' });
    expect(wrapper.findAllComponents(Terminal)).toHaveLength(1);
    const instance = wrapper.findComponent(Terminal).vm;
    expect(isHidden(wrapper.get('.ide-layout__bottom-body').element)).toBe(false);

    // When : le shell de l'unique terminal se termine.
    wrapper.findComponent(Terminal).vm.$emit('exit');
    await flush();

    // Then : un terminal neuf le remplace — nouvelle instance montée (l'ancienne
    // est démontée avec sa connexion), pas la même.
    expect(wrapper.findAllComponents(Terminal)).toHaveLength(1);
    expect(wrapper.findComponent(Terminal).vm).not.toBe(instance);
    expect(terminalMounts.count).toBe(2);

    // Le panneau inférieur se replie ; la barre et ses onglets restaient
    // visibles (contrat « panneau inférieur replié »).
    expect(isHidden(wrapper.get('.ide-layout__bottom-body').element)).toBe(true);
    const bar = wrapper.get('.ide-layout__bottom-bar');
    expect(isHidden(bar.element)).toBe(false);
    expect(bar.find('.ide-shell__terminal-tabs').exists()).toBe(true);

    // Le sous-onglet porte le terminal neuf, actif.
    const tab = wrapper.get('.ide-shell__terminal-item [role="tab"]');
    expect(tab.text()).toBe('Terminal 2');
    expect(tab.attributes('aria-selected')).toBe('true');
  });
});
