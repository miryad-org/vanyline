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
import { clearIdeActions, registerIdeActions, useIdeSession } from '../composables/useIdeSession';
import ideShellSource from './IdeShell.vue?raw';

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
}));

// --- Valeurs capturées par les stubs ------------------------------------------

const captured = vi.hoisted(() => ({
  openFile: undefined as ((path: string) => void) | undefined,
  closeFile: undefined as ((path: string) => void) | undefined,
  openDiff: undefined as ((path: string, staged?: boolean) => void) | undefined,
  projectName: undefined as unknown,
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
  const { defineComponent: dc, h: hj } = await import('vue');
  return {
    default: dc({
      name: 'EditorStub',
      props: {
        path: { type: String, required: true },
        active: { type: Boolean, default: false },
      },
      emits: ['dirty'],
      setup() {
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
        return () => hj('div', { class: 'workflow-stub' });
      },
    }),
  };
});

vi.mock('./panels/Chat.vue', async () => {
  const { defineComponent: dc, h: hj } = await import('vue');
  return {
    default: dc({
      name: 'ChatStub',
      setup() {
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

// Routeur mémoire : le lien « Vue d'ensemble » de la zone d'actions est un
// RouterLink vers `sandbox-overview` (router.ts) ; les tests montent donc
// IdeShell avec un routeur minimal reprenant ces deux routes.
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

async function mountShell(props: { sandboxName: string; projectName?: string } = { sandboxName: 'foo' }) {
  current = mount(IdeShell, { props, global: { plugins: [testRouter()] } });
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
  captured.projectName = undefined;
  terminalMounts.count = 0;
  sandboxPhases.value = new Map();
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

  it('sessionError s\'affiche en alerte (role=alert)', async () => {
    const { sessionError } = useIdeSession();
    sessionError.value = 'échec de session';
    try {
      const wrapper = await mountShell();
      const alert = wrapper.find('[role="alert"]');
      expect(alert.exists()).toBe(true);
      expect(alert.text()).toBe('échec de session');
    } finally {
      sessionError.value = null;
    }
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

  it('lien vers la vue d\'ensemble de la sandbox (route sandbox-overview) dans la zone d\'actions', async () => {
    current = mount(IdeShell, {
      props: { sandboxName: 'base', projectName: 'demo' },
      global: { plugins: [testRouter()] },
    });
    await flush();

    const link = current.findAll('a').find((a) => a.text() === "Vue d'ensemble");
    expect(link).toBeTruthy();
    expect(link!.attributes('href')).toBe('/p/demo/s/base/overview');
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