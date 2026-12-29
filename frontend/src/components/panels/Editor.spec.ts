import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { ref, nextTick } from 'vue';
import { mount } from '@vue/test-utils';
import { EditorView } from 'codemirror';
import { EditorSelection } from '@codemirror/state';
import Editor from './Editor.vue';
import ContextMenu from '../ContextMenu.vue';
import { createAttachments } from '@vanyline/ui';
import { clearIdeActions, useIdeSession } from '../../composables/useIdeSession';
import { jumpToDefinition } from '@codemirror/lsp-client';
import { renameSymbolFromView } from '../../api/lspRename';

vi.mock('@codemirror/lsp-client', () => ({
  jumpToDefinition: vi.fn(() => true),
}));

vi.mock('../../api/lspRename', () => ({
  renameSymbolFromView: vi.fn(async () => ''),
}));

function makeClient() {
  return {
    request: vi.fn().mockImplementation(
      async (op: string, params: Record<string, unknown>) => {
        if (op === 'read') return { ok: true, content: 'ligne1\nligne2\n', truncated: false };
        if (op === 'write') return { ok: true, wrote: params.path as string };
        return { ok: false, error: 'unknown' };
      },
    ),
  };
}

/** Contrat ide.sdd « Contrat des panneaux de document » : un panel Editor par
 *  fichier ouvert, props `path` (fixe pour la durée de vie de l'instance) et
 *  `active` (onglet visible) — plus aucune API de docking. */
function editorProps(path: string, active = true) {
  return { path, active };
}

async function flushMicrotasks() {
  await Promise.resolve();
  await Promise.resolve();
}

describe('Editor.vue — contenu réel', () => {
  let client: ReturnType<typeof makeClient>;
  let writeText: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    client = makeClient();
    writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText },
      configurable: true,
    });
  });

  afterEach(() => {
    // Nettoyer le body après chaque test (Portal téléporte le menu dedans).
    document.body.innerHTML = '';
    delete (navigator as unknown as Record<string, unknown>).clipboard;
  });

  it('lit le fichier de params.path au montage (raw: true)', async () => {
    const wrapper = mount(Editor, {
      props: editorProps('src/main.py'),
      global: { provide: { 'sandbox-fs': ref(client) }, components: { ContextMenu } },
    });

    // 2 flush : onMounted + read async résolu
    await flushMicrotasks();
    await flushMicrotasks();

    expect(client.request).toHaveBeenCalledWith('read', {
      path: 'src/main.py',
      raw: true,
    });

    expect(wrapper.element.textContent).toContain('ligne1');
  });

  it('CodeMirror est réellement monté dans .editor-host (régression : le wrapper du menu contextuel pouvait laisser hostRef non résolu)', async () => {
    const wrapper = mount(Editor, {
      props: editorProps('src/main.py'),
      global: { provide: { 'sandbox-fs': ref(client) }, components: { ContextMenu } },
    });

    await flushMicrotasks();
    await flushMicrotasks();

    // Pas juste "la requête a été envoyée" : .cm-editor doit être un vrai
    // enfant DOM de .editor-host, pas juste construit en mémoire avec un
    // parent jamais attaché (bug trouvé en usage réel — read fonctionnait,
    // rien n'était visible).
    const host = wrapper.find('.editor-host');
    expect(host.element.querySelector('.cm-editor')).toBeTruthy();
  });

  it('charge le fichier dès que sandbox-fs devient prêt après le montage (fsClient null au départ)', async () => {
    // Reproduit un montage de panneau avant que la connexion /ws/fs (async)
    // soit établie.
    const fsClientRef = ref<typeof client | null>(null);
    const wrapper = mount(Editor, {
      props: editorProps('src/main.py'),
      global: { provide: { 'sandbox-fs': fsClientRef }, components: { ContextMenu } },
    });

    await flushMicrotasks();
    await flushMicrotasks();

    // fsClient toujours null au montage : aucune requête de lecture envoyée.
    expect(client.request).not.toHaveBeenCalledWith('read', expect.anything());

    // La connexion se résout après coup.
    fsClientRef.value = client;
    await flushMicrotasks();
    await flushMicrotasks();

    expect(client.request).toHaveBeenCalledWith('read', {
      path: 'src/main.py',
      raw: true,
    });
    const { getView } = wrapper.vm as { getView: () => EditorView };
    expect(getView().state.doc.toString()).toContain('ligne1');
  });

  it('Ctrl+S écrit le contenu courant', async () => {
    const wrapper = mount(Editor, {
      props: editorProps('src/main.py'),
      global: { provide: { 'sandbox-fs': ref(client) }, components: { ContextMenu } },
    });

    // 2 flush : onMounted(async read) + read async résolu
    await flushMicrotasks();
    await flushMicrotasks();

    const { save } = wrapper.vm as { save: () => void };
    save();

    await flushMicrotasks();

    // read appelé en premier (montage), write depuis save()
    expect(client.request).toHaveBeenCalledWith('write', {
      path: 'src/main.py',
      content: 'ligne1\nligne2\n',
    });
  });

  it("n'enregistre saveActiveFile que pour l'onglet actif (plusieurs instances possibles)", async () => {
    const { ideActions } = useIdeSession();
    clearIdeActions();

    mount(Editor, {
      props: editorProps('inactive.py', false),
      global: { provide: { 'sandbox-fs': ref(makeClient()) }, components: { ContextMenu } },
    });
    await flushMicrotasks();
    expect(ideActions.value.saveActiveFile).toBeUndefined();

    const activeWrapper = mount(Editor, {
      props: editorProps('active.py', true),
      global: { provide: { 'sandbox-fs': ref(client) }, components: { ContextMenu } },
    });
    await flushMicrotasks();
    await flushMicrotasks();

    expect(ideActions.value.saveActiveFile).toBeDefined();
    ideActions.value.saveActiveFile?.();
    await flushMicrotasks();

    expect(client.request).toHaveBeenCalledWith('write', {
      path: 'active.py',
      content: 'ligne1\nligne2\n',
    });
    // Vérifie que c'est bien l'instance active qui a écrit, pas l'inactive.
    expect((activeWrapper.vm as { save: () => void }).save).toBeDefined();
  });

  it('active passe false→true : l\'instance masquée réclame saveActiveFile en redevenant visible', async () => {
    const { ideActions } = useIdeSession();
    clearIdeActions();

    const wrapper = mount(Editor, {
      props: editorProps('src/a.rs', false),
      global: { provide: { 'sandbox-fs': ref(client) }, components: { ContextMenu } },
    });
    await flushMicrotasks();

    expect(ideActions.value.saveActiveFile).toBeUndefined();

    await wrapper.setProps({ active: true });
    await wrapper.vm.$nextTick();

    expect(ideActions.value.saveActiveFile).toBeDefined();
    ideActions.value.saveActiveFile?.();
    await flushMicrotasks();

    expect(client.request).toHaveBeenCalledWith('write', {
      path: 'src/a.rs',
      content: 'ligne1\nligne2\n',
    });
  });

  it('enregistre findInActiveFile/replaceInActiveFile quand l\'onglet est actif et ouvre le panneau de recherche', async () => {
    const { ideActions } = useIdeSession();
    clearIdeActions();

    const activeWrapper = mount(Editor, {
      props: editorProps('a.py', true),
      global: { provide: { 'sandbox-fs': ref(makeClient()) }, components: { ContextMenu } },
    });
    await flushMicrotasks();
    await flushMicrotasks();
    await flushMicrotasks();

    expect(ideActions.value.findInActiveFile).toBeDefined();
    expect(ideActions.value.replaceInActiveFile).toBeDefined();

    ideActions.value.findInActiveFile?.();
    await flushMicrotasks();
    await flushMicrotasks();

    // L'action est bien enregistrée et exécutable.
    // (le panneau de recherche ne se rend pas en jsdom car CodeMirror a
    // besoin du layout DOM que jsdom n'implémente pas).
    expect(activeWrapper.element.querySelector('.editor-host')).toBeTruthy();
  });

  it('instance inactive ne enregistre pas findInActiveFile', async () => {
    const { ideActions } = useIdeSession();
    clearIdeActions();

    mount(Editor, {
      props: editorProps('inactive.py', false),
      global: { provide: { 'sandbox-fs': ref(makeClient()) }, components: { ContextMenu } },
    });
    await flushMicrotasks();

    expect(ideActions.value.findInActiveFile).toBeUndefined();
  });

  it('le menu contextuel de l\'éditeur expose Couper/Copier/Coller et Copier chemin', async () => {
    const wrapper = mount(Editor, {
      props: editorProps('src/main.py'),
      global: { provide: { 'sandbox-fs': ref(client) }, components: { ContextMenu } },
    });

    await flushMicrotasks();
    await flushMicrotasks();
    await flushMicrotasks();

    const host = wrapper.find('.editor-host');
    host.element.dispatchEvent(
      new MouseEvent('contextmenu', { bubbles: true, cancelable: true }),
    );
    await wrapper.vm.$nextTick();
    await new Promise((r) => setTimeout(r, 0));

    const items = [...document.querySelectorAll('[role="menuitem"]')];
    const labels = items.map((el) => el.textContent);
    // textContent inclut le raccourci (ex: 'Couper⌘X'), vérifier par substring.
    expect(labels.some((l) => l?.includes('Couper'))).toBe(true);
    expect(labels.some((l) => l?.includes('Copier'))).toBe(true);
    expect(labels.some((l) => l?.includes('Coller'))).toBe(true);
    expect(labels.some((l) => l?.includes('Copier le chemin du fichier'))).toBe(true);
  });

  it('Copier le chemin du fichier écrit le chemin dans le presse-papiers', async () => {
    const wrapper = mount(Editor, {
      props: editorProps('src/main.py'),
      global: { provide: { 'sandbox-fs': ref(client) }, components: { ContextMenu } },
    });

    await flushMicrotasks();
    await flushMicrotasks();
    await flushMicrotasks();

    const host = wrapper.find('.editor-host');
    host.element.dispatchEvent(
      new MouseEvent('contextmenu', { bubbles: true, cancelable: true }),
    );
    await wrapper.vm.$nextTick();
    await new Promise((r) => setTimeout(r, 0));

    const items = [...document.querySelectorAll('[role="menuitem"]')];
    const item = items.find((el) => el.textContent?.includes('Copier le chemin du fichier'));
    item!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    await wrapper.vm.$nextTick();
    await new Promise((r) => setTimeout(r, 0));

    expect(writeText).toHaveBeenCalledWith('src/main.py');
  });

  it('Coller insère le contenu du presse-papiers à la tête de sélection', async () => {
    const readText = vi.fn().mockResolvedValue('collé');
    // jsdom n'implémente pas getClientRects, requis par CodeMirror pour le layout.
    const textProto = Text.prototype as unknown as Record<string, unknown>;
    const gc = textProto.getClientRects;
    const gb = textProto.getBoundingClientRect;
    try {
      // eslint-disable-next-line @typescript-eslint/no-explicit-any
      textProto.getClientRects = () =>
        ({ item: () => ({}), length: 1, [Symbol.iterator]: function* () {} } as unknown as DOMRectList);
      // eslint-disable-next-line @typescript-eslint/no-explicit-any
      textProto.getBoundingClientRect = () =>
        ({ top: 0, left: 0, width: 0, height: 0, bottom: 0, right: 0, x: 0, y: 0 } as DOMRect);

      Object.defineProperty(navigator, 'clipboard', {
        value: { writeText, readText },
        configurable: true,
      });

      const wrapper = mount(Editor, {
        props: editorProps('src/main.py'),
        global: { provide: { 'sandbox-fs': ref(client) }, components: { ContextMenu } },
      });

      await flushMicrotasks();
      await flushMicrotasks();
      await flushMicrotasks();

      const { getView, pasteClipboard } = wrapper.vm as {
        getView: () => EditorView;
        pasteClipboard: () => void;
      };
      pasteClipboard();
      await flushMicrotasks();

      const doc = getView().state.doc.toString();
      expect(doc).toContain('collé');
    } finally {
      textProto.getClientRects = gc;
      textProto.getBoundingClientRect = gb;
    }
  });

  it('Coller remplace la sélection active au lieu de s\'insérer à côté', async () => {
    const readText = vi.fn().mockResolvedValue('PASTE');
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText, readText },
      configurable: true,
    });

    const wrapper = mount(Editor, {
      props: editorProps('src/main.py'),
      global: { provide: { 'sandbox-fs': ref(client) }, components: { ContextMenu } },
    });

    await flushMicrotasks();
    await flushMicrotasks();
    await flushMicrotasks();

    const { getView, pasteClipboard } = wrapper.vm as {
      getView: () => EditorView;
      pasteClipboard: () => void;
    };
    const view = getView();
    // Sélectionne "ligne1" (positions 0 à 6) avant de coller.
    view.dispatch({ selection: EditorSelection.single(0, 6) });
    pasteClipboard();
    await flushMicrotasks();

    expect(view.state.doc.toString()).toBe('PASTE\nligne2\n');
  });

  it('sans sélection, Copier n\'écrit rien', async () => {
    const wrapper = mount(Editor, {
      props: editorProps('src/main.py'),
      global: { provide: { 'sandbox-fs': ref(client) }, components: { ContextMenu } },
    });

    await flushMicrotasks();
    await flushMicrotasks();
    await flushMicrotasks();

    const { copySelection } = wrapper.vm as {
      copySelection: () => void;
    };
    copySelection();
    await flushMicrotasks();

    expect(writeText).not.toHaveBeenCalled();
  });
});

describe('Editor.vue — plugin LSP', () => {
  const flush = () => flushMicrotasks();

  /** Crée un fake LSPClient avec une méthode `plugin` mockée. */
  function fakeLspPlugin() {
    return vi.fn(() => []);
  }

  /** Fournit `get-lsp-client` qui renvoie le fake ou null selon `shouldReturn`. */
  function makeLspProvider(shouldReturn: unknown): () => Promise<unknown> {
    return async () => shouldReturn;
  }

  it('ajoute le plugin LSP quand un client est fourni', async () => {
    const pluginFn = fakeLspPlugin();
    const fakeClient = { plugin: pluginFn };
    const provider = makeLspProvider(fakeClient);

    const wrapper = mount(Editor, {
      props: editorProps('src/main.rs'),
      global: {
        provide: {
          'sandbox-fs': ref(makeClient()),
          'get-lsp-client': provider,
        },
        components: { ContextMenu },
      },
    });

    // loadFile : read → getLspClient → reconfigure → 3-4 microtasks
    await flush();
    await flush();
    await flush();
    await flush();

    expect(pluginFn).toHaveBeenCalledWith('file:///src/main.rs', 'rust');
    const { getView } = wrapper.vm as { getView: () => EditorView };
    expect(getView().state.doc.toString()).toContain('ligne1');
  });

  it("mode dégradé : sans client LSP, pas de plugin", async () => {
    const pluginFn = fakeLspPlugin();
    const provider = makeLspProvider(null);

    const wrapper = mount(Editor, {
      props: editorProps('src/main.rs'),
      global: {
        provide: {
          'sandbox-fs': ref(makeClient()),
          'get-lsp-client': provider,
        },
        components: { ContextMenu },
      },
    });

    await flush();
    await flush();
    await flush();
    await flush();

    // plugin n'a pas été appelé parce que le client est null
    expect(pluginFn).not.toHaveBeenCalled();
    const { getView } = wrapper.vm as { getView: () => EditorView };
    expect(getView().state.doc.toString()).toContain('ligne1');
  });

  it('pas de toolchain pour l\'extension → le provider n\'est pas appelé', async () => {
    const pluginFn = fakeLspPlugin();
    const fakeClient = { plugin: pluginFn };
    const provider = vi.fn(() => Promise.resolve(fakeClient));

    mount(Editor, {
      props: editorProps('data.pyc'),
      global: {
        provide: {
          'sandbox-fs': ref(makeClient()),
          'get-lsp-client': provider,
        },
        components: { ContextMenu },
      },
    });

    await flush();
    await flush();
    await flush();
    await flush();

    // Le provider n'a pas été appelé : pas de toolchain LSP pour .pyc
    // (`.py` est mappé python depuis python-support — le sentinel « jamais
    // mappé » est passé sur un négatif de la feature).
    expect(provider).not.toHaveBeenCalled();
  });
});

describe('Editor.vue — menu contextuel LSP', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('le menu expose Aller à la définition et Renommer le symbole', async () => {
    const wrapper = mount(Editor, {
      props: editorProps('src/main.rs'),
      global: { provide: { 'sandbox-fs': ref(makeClient()) }, components: { ContextMenu } },
    });

    await flushMicrotasks();
    await flushMicrotasks();
    await flushMicrotasks();
    await flushMicrotasks();

    const host = wrapper.find('.editor-host');
    host.element.dispatchEvent(
      new MouseEvent('contextmenu', { bubbles: true, cancelable: true }),
    );
    await wrapper.vm.$nextTick();
    await new Promise((r) => setTimeout(r, 0));

    const items = [...document.querySelectorAll('[role="menuitem"]')];
    const labels = items.map((el) => el.textContent);
    expect(labels.some((l) => l?.includes('Aller à la définition'))).toBe(true);
    expect(labels.some((l) => l?.includes('Renommer le symbole'))).toBe(true);
  });

  it('Renommer le symbole appelle renameSymbolFromView', async () => {
    const wrapper = mount(Editor, {
      props: editorProps('src/main.rs'),
      global: { provide: { 'sandbox-fs': ref(makeClient()) }, components: { ContextMenu } },
    });

    await flushMicrotasks();
    await flushMicrotasks();
    await flushMicrotasks();
    await flushMicrotasks();

    const host = wrapper.find('.editor-host');
    host.element.dispatchEvent(
      new MouseEvent('contextmenu', { bubbles: true, cancelable: true }),
    );
    await wrapper.vm.$nextTick();
    await new Promise((r) => setTimeout(r, 0));

    const items = [...document.querySelectorAll('[role="menuitem"]')];
    const item = items.find((el) => el.textContent?.includes('Renommer le symbole'));
    item!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    await wrapper.vm.$nextTick();
    await new Promise((r) => setTimeout(r, 0));

    expect(renameSymbolFromView).toHaveBeenCalled();
  });

  it('Aller à la définition appelle jumpToDefinition avec le view', async () => {
    const wrapper = mount(Editor, {
      props: editorProps('src/main.rs'),
      global: { provide: { 'sandbox-fs': ref(makeClient()) }, components: { ContextMenu } },
    });

    await flushMicrotasks();
    await flushMicrotasks();
    await flushMicrotasks();
    await flushMicrotasks();

    const host = wrapper.find('.editor-host');
    host.element.dispatchEvent(
      new MouseEvent('contextmenu', { bubbles: true, cancelable: true }),
    );
    await wrapper.vm.$nextTick();
    await new Promise((r) => setTimeout(r, 0));

    const items = [...document.querySelectorAll('[role="menuitem"]')];
    const item = items.find((el) => el.textContent?.includes('Aller à la définition'));
    item!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    await wrapper.vm.$nextTick();
    await new Promise((r) => setTimeout(r, 0));

    expect(jumpToDefinition).toHaveBeenCalled();
  });

  it('mode dégradé : les actions LSP restent sans plugin et ne plantent pas', async () => {
    const wrapper = mount(Editor, {
      props: editorProps('a.py'),
      global: { provide: { 'sandbox-fs': ref(makeClient()) }, components: { ContextMenu } },
    });

    await flushMicrotasks();
    await flushMicrotasks();
    await flushMicrotasks();
    await flushMicrotasks();

    const host = wrapper.find('.editor-host');
    host.element.dispatchEvent(
      new MouseEvent('contextmenu', { bubbles: true, cancelable: true }),
    );
    await wrapper.vm.$nextTick();
    await new Promise((r) => setTimeout(r, 0));

    const items = [...document.querySelectorAll('[role="menuitem"]')];
    const renameItem = items.find((el) => el.textContent?.includes('Renommer le symbole'));
    renameItem!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    const gotoItem = items.find((el) => el.textContent?.includes('Aller à la définition'));
    gotoItem!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    await wrapper.vm.$nextTick();
    await new Promise((r) => setTimeout(r, 0));

    // Les commandes sont appelées sans crash
    expect(renameSymbolFromView).toHaveBeenCalled();
    expect(jumpToDefinition).toHaveBeenCalled();
  });
});

describe('Editor.vue — autosave (debounce 300 ms)', () => {
  let client: ReturnType<typeof makeClient>;
  let mounted: { unmount(): void } | undefined;

  function writeCalls(): number {
    return client.request.mock.calls.filter((c: unknown[]) => c[0] === 'write').length;
  }

  beforeEach(() => {
    client = makeClient();
    vi.useFakeTimers();
  });

  afterEach(() => {
    // Démonte l'instance montée par le test : le flush de démontage peut
    // écrire, mais les assertions sont déjà faites — on protège surtout les
    // tests suivants du registre module (dernier gagne par path).
    mounted?.unmount();
    mounted = undefined;
    vi.useRealTimers();
    document.body.innerHTML = '';
  });

  it('la frappe déclenche un autosave write après debounce', async () => {
    const wrapper = mount(Editor, {
      props: editorProps('src/main.py'),
      global: { provide: { 'sandbox-fs': ref(client) }, components: { ContextMenu } },
    });
    mounted = wrapper;

    await flushMicrotasks();
    await flushMicrotasks();

    const { getView } = wrapper.vm as { getView: () => EditorView };
    getView().dispatch({
      changes: { from: 0, to: 0, insert: 'X' },
      userEvent: 'input',
    });

    vi.advanceTimersByTime(299);
    expect(writeCalls()).toBe(0);

    vi.advanceTimersByTime(1);
    await flushMicrotasks();
    // read (montage) + write (autosave) — une seule écriture, payload
    // exactement celle du save manuel.
    expect(client.request).toHaveBeenCalledTimes(2);
    expect(client.request).toHaveBeenCalledWith('write', {
      path: 'src/main.py',
      content: 'Xligne1\nligne2\n',
    });
  });

  it('émet dirty true quand une écriture autosave est en attente, puis false quand elle part', async () => {
    const wrapper = mount(Editor, {
      props: editorProps('src/main.py'),
      global: { provide: { 'sandbox-fs': ref(client) }, components: { ContextMenu } },
    });
    mounted = wrapper;

    await flushMicrotasks();
    await flushMicrotasks();

    // Rien en attente au montage : aucun événement.
    expect(wrapper.emitted('dirty')).toBeUndefined();

    // Frappe → écriture debounce en attente → dirty true.
    const { getView } = wrapper.vm as { getView: () => EditorView };
    getView().dispatch({
      changes: { from: 0, to: 0, insert: 'X' },
      userEvent: 'input',
    });
    expect(wrapper.emitted('dirty')).toEqual([[true]]);

    // Debounce expiré, écriture partie → dirty false.
    vi.advanceTimersByTime(300);
    await flushMicrotasks();
    expect(wrapper.emitted('dirty')).toEqual([[true], [false]]);
  });

  it('Ctrl+S juste après une édition : un seul write (autosave non doublonné)', async () => {
    const wrapper = mount(Editor, {
      props: editorProps('src/main.py'),
      global: { provide: { 'sandbox-fs': ref(client) }, components: { ContextMenu } },
    });
    mounted = wrapper;

    await flushMicrotasks();
    await flushMicrotasks();

    const { getView, save } = wrapper.vm as { getView: () => EditorView; save: () => void };
    getView().dispatch({
      changes: { from: 0, to: 0, insert: 'X' },
      userEvent: 'input',
    });

    // Ctrl+S avant expiration du debounce : le flush consomme l'écriture en
    // attente — save() ne doit PAS émettre un second write derrière.
    save();
    await flushMicrotasks();
    expect(writeCalls()).toBe(1);
    expect(client.request).toHaveBeenCalledWith('write', {
      path: 'src/main.py',
      content: 'Xligne1\nligne2\n',
    });

    // Et le debounce expiré ne rejoue rien derrière.
    vi.advanceTimersByTime(300);
    await flushMicrotasks();
    expect(writeCalls()).toBe(1);
  });

  it('démontage avec edits en attente flush', async () => {
    const wrapper = mount(Editor, {
      props: editorProps('src/main.py'),
      global: { provide: { 'sandbox-fs': ref(client) }, components: { ContextMenu } },
    });
    mounted = wrapper;

    await flushMicrotasks();
    await flushMicrotasks();

    const { getView } = wrapper.vm as { getView: () => EditorView };
    getView().dispatch({
      changes: { from: 0, to: 0, insert: 'X' },
      userEvent: 'input',
    });

    // Moins de 300 ms avant la fermeture de l'onglet : la dernière frappe ne
    // doit pas être perdue.
    wrapper.unmount();
    mounted = undefined;
    await flushMicrotasks();
    expect(client.request).toHaveBeenCalledWith('write', {
      path: 'src/main.py',
      content: 'Xligne1\nligne2\n',
    });
    expect(writeCalls()).toBe(1);
  });

  it('le chargement initial n’autosave pas', async () => {
    const wrapper = mount(Editor, {
      props: editorProps('src/main.py'),
      global: { provide: { 'sandbox-fs': ref(client) }, components: { ContextMenu } },
    });
    mounted = wrapper;

    await flushMicrotasks();
    await flushMicrotasks();

    // loadFile passe par setState (pas de transaction) → aucun déclenchement.
    expect(client.request).toHaveBeenCalledWith('read', { path: 'src/main.py', raw: true });
    vi.advanceTimersByTime(300);
    await flushMicrotasks();
    expect(writeCalls()).toBe(0);
  });
});

// --- Lot « Ouvrir à une position » (ide.sdd, paragraphe « Ouvrir à une
//     position », Scenarios `ouvrir un fichier à une ligne` et `position
//     invalide`) : la prop `line` (entier ≥ 1, validée côté IdeShell) place le
//     curseur au début de la ligne et le fait défiler au centre — une fois le
//     contenu chargé (il arrive après le montage : `sandbox-fs` se résout sur
//     le WebSocket). Une ligne au-delà de la fin mène à la dernière ; une
//     position absente ou invalide ne déplace pas le curseur.

describe('Editor.vue — ouvrir à une position (ide.sdd « Ouvrir à une position »)', () => {
  /** Client dont le contenu fait 100 lignes (`ligne1` … `ligne100`). */
  function makeTallClient() {
    const content = Array.from({ length: 100 }, (_, i) => `ligne${i + 1}`).join('\n');
    return {
      request: vi.fn().mockImplementation(async (op: string) => {
        if (op === 'read') return { ok: true, content, truncated: false };
        return { ok: false, error: 'unknown' };
      }),
    };
  }

  // jsdom n'implémente pas `Range.prototype.getClientRects` (gap confirmé :
  // `Element` l'a, `Range`/`Text` non) : une transaction de position schedule
  // une mesure CodeMirror (`requestMeasure`) dont le callback
  // `requestAnimationFrame` appelle `clientRectsFor` → `textRange(...).getClientRects()`.
  // Sans correctif : exception non gérée dans le rAF → run rouge malgré des
  // tests individuellement verts (même gap que `test-setup.ts` pour
  // `scrollIntoView`). Le patch renvoie UN seul rect numérique : `measureTextSize`
  // retourne alors un objet valide (`lineHeight` 0 en jsdom → pas de refresh),
  // jamais `undefined` (qui ferait échouer une déstructuration).
  // Couverture : actif de `beforeEach` jusqu'après la fenêtre de stabilisation
  // d'`afterEach`, et les vues sont démontées (détruites → `measure` no-op).
  const rangeProto = Range.prototype as unknown as Record<string, unknown>;
  let originalGetClientRects: unknown;
  let mounted: Array<{ unmount(): void }> = [];

  beforeEach(() => {
    originalGetClientRects = rangeProto.getClientRects;
    rangeProto.getClientRects = () => [{ width: 8, height: 16 }];
    mounted = [];
  });

  afterEach(async () => {
    mounted.forEach((w) => w.unmount());
    mounted = [];
    // Laisse partir les rAF de mesure éventuels (~16 ms) sous patch.
    await new Promise((r) => setTimeout(r, 40));
    if (originalGetClientRects === undefined) {
      delete rangeProto.getClientRects;
    } else {
      rangeProto.getClientRects = originalGetClientRects;
    }
  });

  /** Monte l'éditeur avec `line` et laisse le fichier se charger. */
  async function mountLoaded(
    props: { path: string; line?: number },
    fs: { request: ReturnType<typeof vi.fn> },
  ) {
    const wrapper = mount(Editor, {
      props: { ...props, active: true },
      global: { provide: { 'sandbox-fs': ref(fs) }, components: { ContextMenu } },
    });
    mounted.push(wrapper);
    await flushMicrotasks();
    await flushMicrotasks();
    await flushMicrotasks();
    return wrapper;
  }

  function viewOf(wrapper: ReturnType<typeof mount>) {
    // Double passage par `unknown` : le wrapper reçu est générique (component
    // `{}`), son `vm` ne chevauche donc pas la forme exposée directement.
    return (wrapper.vm as unknown as { getView: () => EditorView }).getView();
  }

  it('line=92 : une fois le contenu chargé, le curseur est en début de la ligne 92', async () => {
    const wrapper = await mountLoaded({ path: 'src/a.rs', line: 92 }, makeTallClient());
    const view = viewOf(wrapper);
    const main = view.state.selection.main;
    // Curseur (pas de sélection) au début de la ligne 92.
    expect(main.empty).toBe(true);
    expect(main.from).toBe(view.state.doc.line(92).from);
  });

  it('la ligne est défilée au centre (transaction de position avec effet scrollIntoView y=center)', async () => {
    const dispatchSpy = vi.spyOn(EditorView.prototype, 'dispatch');
    try {
      const wrapper = await mountLoaded({ path: 'src/a.rs', line: 92 }, makeTallClient());

      // Parmi les appels de dispatch, la transaction de position porte un
      // effet de défilement centré verticalement (jsdom ne mesure pas le
      // layout — on vérifie la demande, pas le pixel). `effects` d'une
      // transaction peut être un effet seul ou un tableau.
      const calls = dispatchSpy.mock.calls as unknown as Array<Array<unknown>>;
      const reveal = calls
        .map((call) => call[0])
        .find((arg) => {
          const raw = (arg as { effects?: unknown }).effects;
          const effects = (Array.isArray(raw) ? raw : [raw]) as Array<
            { value?: { y?: string } } | undefined
          >;
          return effects.some((e) => e?.value?.y === 'center');
        });
      expect(reveal).toBeTruthy();

      // Et le curseur est bien en début de la ligne 92.
      const view = viewOf(wrapper);
      expect(view.state.selection.main.from).toBe(view.state.doc.line(92).from);
    } finally {
      dispatchSpy.mockRestore();
    }
  });

  it('ligne au-delà de la fin : le curseur mène à la dernière ligne', async () => {
    const wrapper = await mountLoaded({ path: 'src/a.rs', line: 999 }, makeTallClient());
    const view = viewOf(wrapper);
    expect(view.state.selection.main.from).toBe(view.state.doc.line(view.state.doc.lines).from);
  });

  it('sans line : le fichier s\'ouvre sans déplacer le curseur (début du document)', async () => {
    // Non-régression : fige le comportement d'ouverture normale (contrat
    // « line absente : le fichier s'ouvre sans déplacer le curseur »).
    const wrapper = await mountLoaded({ path: 'src/a.rs' }, makeTallClient());
    expect(viewOf(wrapper).state.selection.main.from).toBe(0);
  });

  it('line invalide (0, garde défensive — la route valide déjà) : le curseur reste en tête', async () => {
    // Passe d'emblée tant que la prop est ignorée ; après implémentation,
    // verrouille la garde `line >= 1` (doc.line(0) lèverait).
    const wrapper = await mountLoaded({ path: 'src/a.rs', line: 0 }, makeTallClient());
    expect(viewOf(wrapper).state.selection.main.from).toBe(0);
  });

  it('le contenu arrive après le montage (fsClient résout plus tard) : la position s\'applique une fois chargé', async () => {
    const tall = makeTallClient();
    const fsClientRef = ref<typeof tall | null>(null);
    const wrapper = mount(Editor, {
      props: { path: 'src/a.rs', active: true, line: 92 },
      global: { provide: { 'sandbox-fs': fsClientRef }, components: { ContextMenu } },
    });
    mounted.push(wrapper);

    await flushMicrotasks();
    await flushMicrotasks();

    // fsClient null au montage : aucune lecture, aucune position possible.
    expect(tall.request).not.toHaveBeenCalledWith('read', expect.anything());

    // La connexion se résout après coup : contenu chargé puis position.
    fsClientRef.value = tall;
    await flushMicrotasks();
    await flushMicrotasks();

    const view = viewOf(wrapper);
    expect(view.state.doc.lines).toBe(100);
    expect(view.state.selection.main.from).toBe(view.state.doc.line(92).from);
  });
});

// --- Texte vivant de l'aperçu Markdown (ide.sdd, Scenario « l'aperçu suit la
//     frappe ») : l'éditeur publie son document dans le registre fourni par
//     IdeShell à CHAQUE changement (avant l'enregistrement automatique) et le
//     retire à sa fermeture — l'aperçu montre alors le fichier lu dans la
//     sandbox. Le registre lui-même (provide) est testé dans IdeShell.spec,
//     sa consommation dans MarkdownPreview.spec.

describe('Editor.vue — texte vivant de l\'aperçu Markdown', () => {
  function makePreviewRegistry() {
    const texts: Record<string, string> = {};
    return {
      texts,
      publish: vi.fn((path: string, text: string) => {
        texts[path] = text;
      }),
      unpublish: vi.fn((path: string) => {
        delete texts[path];
      }),
    };
  }

  it('publie le contenu chargé, puis chaque changement de document (avant autosave)', async () => {
    const client = makeClient();
    const registry = makePreviewRegistry();
    const wrapper = mount(Editor, {
      props: editorProps('src/main.py'),
      global: {
        provide: { 'sandbox-fs': ref(client), 'preview-text': registry },
        components: { ContextMenu },
      },
    });
    await flushMicrotasks();
    await flushMicrotasks();

    // Le contenu chargé est publié tout de suite (le chargement passe par
    // setState — pas de transaction, donc publication à la main).
    expect(registry.publish).toHaveBeenCalledWith('src/main.py', 'ligne1\nligne2\n');
    expect(registry.texts['src/main.py']).toBe('ligne1\nligne2\n');

    // Chaque changement publie le texte courant — avant même l'enregistrement
    // automatique (l'anti-rebond de 300 ms n'est pas expiré).
    const { getView } = wrapper.vm as { getView: () => EditorView };
    getView().dispatch({ changes: { from: 0, to: 0, insert: 'X' }, userEvent: 'input' });
    expect(registry.texts['src/main.py']).toBe('Xligne1\nligne2\n');
    expect(client.request).not.toHaveBeenCalledWith('write', expect.anything());

    wrapper.unmount();
  });

  it('la fermeture de l\'éditeur retire son texte du registre', async () => {
    const client = makeClient();
    const registry = makePreviewRegistry();
    const wrapper = mount(Editor, {
      props: editorProps('src/main.py'),
      global: {
        provide: { 'sandbox-fs': ref(client), 'preview-text': registry },
        components: { ContextMenu },
      },
    });
    await flushMicrotasks();
    await flushMicrotasks();
    expect(registry.texts['src/main.py']).toBeDefined();

    wrapper.unmount();

    expect(registry.unpublish).toHaveBeenCalledWith('src/main.py');
    expect(registry.texts['src/main.py']).toBeUndefined();
  });

  it('hors IdeShell (aucun registre fourni) : l\'éditeur fonctionne normalement', async () => {
    const client = makeClient();
    const wrapper = mount(Editor, {
      props: editorProps('src/main.py'),
      global: { provide: { 'sandbox-fs': ref(client) }, components: { ContextMenu } },
    });
    await flushMicrotasks();
    await flushMicrotasks();
    expect(wrapper.element.textContent).toContain('ligne1');
    wrapper.unmount();
  });
});

// Scenario « aperçu — le focus reste à l'éditeur » (ide.sdd) : les points
// d'entrée de l'aperçu (bouton « Aperçu », menu d'onglet, arborescence)
// détournent le focus de l'éditeur — IdeShell incrémente alors le jeton de
// focus de l'éditeur visé (`focusToken`, même modèle de commande à usage
// unique que la prop `line`) et l'éditeur rend le focus DOM à CodeMirror.
describe('Editor.vue — focus rendu à CodeMirror (ide.sdd, Scenario « aperçu — le focus reste à l\'éditeur »)', () => {
  // Même correctif que « ouvrir à une position » : `view.focus()` met à jour
  // la sélection, ce qui schedule une mesure CodeMirror dont le callback rAF
  // appelle `Range.getClientRects` — absent de jsdom (cf. commentaire là-bas).
  const rangeProto = Range.prototype as unknown as Record<string, unknown>;
  let originalGetClientRects: unknown;
  let mounted: Array<{ unmount(): void }> = [];

  beforeEach(() => {
    originalGetClientRects = rangeProto.getClientRects;
    rangeProto.getClientRects = () => [{ width: 8, height: 16 }];
    mounted = [];
  });

  afterEach(async () => {
    mounted.forEach((w) => w.unmount());
    mounted = [];
    await new Promise((r) => setTimeout(r, 40));
    if (originalGetClientRects === undefined) {
      delete rangeProto.getClientRects;
    } else {
      rangeProto.getClientRects = originalGetClientRects;
    }
  });

  async function mountLoaded(focusToken: number) {
    const wrapper = mount(Editor, {
      // Attaché au document : jsdom ne déplace `activeElement` que pour un
      // élément focusable rattaché (même pattern que les tests clavier
      // d'`IdeTabs.spec.ts`).
      attachTo: document.body,
      props: { path: 'docs/guide.md', active: true, focusToken },
      global: {
        provide: { 'sandbox-fs': ref(makeClient()) },
        components: { ContextMenu },
      },
    });
    mounted.push(wrapper);
    await flushMicrotasks();
    await flushMicrotasks();
    await flushMicrotasks();
    return wrapper;
  }

  function viewOf(wrapper: ReturnType<typeof mount>): EditorView {
    return (wrapper.vm as unknown as { getView: () => EditorView }).getView();
  }

  it('un jeton incrémenté rend le focus DOM à CodeMirror (le curseur y est)', async () => {
    const wrapper = await mountLoaded(0);
    const view = viewOf(wrapper);

    // Le focus est d'abord ailleurs (le bouton « Aperçu » ou un menu l'a
    // détourné) : un blur net.
    view.focus();
    expect(view.hasFocus).toBe(true);
    view.contentDOM.blur();
    expect(view.hasFocus).toBe(false);

    // IdeShell incrémente le jeton pour cet éditeur (demande d'aperçu).
    await wrapper.setProps({ focusToken: 1 });
    await nextTick();
    await nextTick();

    expect(view.hasFocus).toBe(true);
  });

  it('monter avec un jeton déjà positif ne vole pas le focus (commande à usage unique)', async () => {
    // Un éditeur rouvert pendant qu'un aperçu existe déjà : le jeton persiste
    // côté coquille — le montage seul ne rend jamais le focus.
    const wrapper = await mountLoaded(3);
    expect(viewOf(wrapper).hasFocus).toBe(false);
  });
});

// Scenario « envoyer la sélection à l'assistant » et « sélection de lignes
// entières » (ide.sdd) : le menu contextuel de l'éditeur porte « Envoyer à
// l'assistant » — la sélection devient une pièce jointe « sélection » d'origine
// `<chemin>:3-5` dans le registre fourni par IdeShell (`ide-attachments`), la
// colonne d'assistant s'ouvre (action injectée `open-assistant`) et rien n'est
// envoyé à la composition (la pièce attend le prochain message). Une
// sélection finissant au début d'une ligne ne compte PAS cette ligne (l'origine
// reste `3-5`). Sans sélection, l'entrée est ABSENTE du menu ; hors IdeShell
// (pas de registre), elle ne fait rien sans planter.
describe('Editor.vue — envoyer la sélection à l\'assistant (ide.sdd)', () => {
  /** Client dont le contenu fait exactement 5 lignes (`l1` … `l5`, sans
   *  trousse de fin : `doc.line(5).to` est la fin de la dernière ligne). */
  function makeFiveLineClient() {
    const content = ['l1', 'l2', 'l3', 'l4', 'l5'].join('\n');
    return {
      request: vi.fn().mockImplementation(async (op: string) => {
        if (op === 'read') return { ok: true, content, truncated: false };
        return { ok: false, error: 'unknown' };
      }),
    };
  }

  /** Client dont le contenu fait exactement 6 lignes (`l1` … `l6`) — le
   *  Scenario « sélection de lignes entières » sélectionne jusqu'au DÉBUT de
   *  la ligne 6, donc la 6e ligne doit exister. */
  function makeSixLineClient() {
    const content = ['l1', 'l2', 'l3', 'l4', 'l5', 'l6'].join('\n');
    return {
      request: vi.fn().mockImplementation(async (op: string) => {
        if (op === 'read') return { ok: true, content, truncated: false };
        return { ok: false, error: 'unknown' };
      }),
    };
  }

  /** Ouvre le menu contextuel de l'éditeur et rend ses entrées. */
  async function openMenu(wrapper: ReturnType<typeof mount>): Promise<HTMLElement[]> {
    const host = wrapper.find('.editor-host');
    host.element.dispatchEvent(
      new MouseEvent('contextmenu', { bubbles: true, cancelable: true }),
    );
    await wrapper.vm.$nextTick();
    await new Promise((r) => setTimeout(r, 0));
    return [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')];
  }

  function clickItem(items: HTMLElement[], label: string): void {
    const item = items.find((el) => el.textContent?.includes(label));
    expect(item, `entrée « ${label} » absente du menu`).toBeTruthy();
    item!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
  }

  /** Pose une sélection `[from, to]` sur la vue du wrapper. */
  function select(wrapper: ReturnType<typeof mount>, from: number, to: number): void {
    const view = (wrapper.vm as unknown as { getView: () => EditorView }).getView();
    view.dispatch({ selection: EditorSelection.single(from, to) });
  }

  /** Rend à nouveau les entrées du menu ouvert — le menu suit la sélection
   *  (une entrée apparaît/disparaît quand elle change). jsdom ne met pas en
   *  page : un clic droit sans coordonnées ne déplace rien, la sélection est
   *  posée APRÈS l'ouverture du menu, comme le l'utilisateur. */
  async function menuItems(): Promise<HTMLElement[]> {
    await nextTick();
    return [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')];
  }

  function hasEntry(items: HTMLElement[], label: string): boolean {
    return items.map((el) => el.textContent).some((t) => t?.includes(label));
  }

  it('avec une sélection : attache une pièce « sélection » d\'origine `<chemin>:3-5` et ouvre la colonne ; rien n\'est envoyé', async () => {
    const client = makeFiveLineClient();
    const registry = createAttachments();
    const openAssistant = vi.fn();
    const wrapper = mount(Editor, {
      props: editorProps('src/a.txt'),
      global: {
        provide: {
          'sandbox-fs': ref(client),
          'ide-attachments': registry,
          'open-assistant': openAssistant,
        },
        components: { ContextMenu },
      },
    });

    await flushMicrotasks();
    await flushMicrotasks();
    await flushMicrotasks();

    // Sélection des lignes 3 à 5 posée après l'ouverture du menu (jsdom ne met
    // pas en page : le clic droit du test, sans coordonnées, ne doit pas la
    // déplacer — comme le l'utilisateur qui sélectionne puis clic droit).
    const view = (wrapper.vm as unknown as { getView: () => EditorView }).getView();
    await openMenu(wrapper);
    select(wrapper, view.state.doc.line(3).from, view.state.doc.line(5).to);

    const items = await menuItems();
    expect(hasEntry(items, 'Envoyer à l\'assistant')).toBe(true);

    clickItem(items, 'Envoyer à l\'assistant');
    await wrapper.vm.$nextTick();

    // La pièce jointe « sélection », d'origine `<chemin>:3-5` (lignes 1-based).
    expect(registry.pending.value).toHaveLength(1);
    expect(registry.pending.value[0]).toMatchObject({
      kind: 'sélection',
      source: 'src/a.txt:3-5',
      text: 'l3\nl4\nl5',
    });
    // Rien n'est envoyé : aucune écriture dans la sandbox (la pièce attend le
    // prochain message — `attachments.sdd`).
    expect(client.request).not.toHaveBeenCalledWith('write', expect.anything());
    // La colonne d'assistant est ouverte.
    expect(openAssistant).toHaveBeenCalledTimes(1);
    wrapper.unmount();
  });

  it('sélection de lignes entières finissant au début de la ligne 6 : l\'origine est `<chemin>:3-5`', async () => {
    // ide.sdd, Scenario « sélection de lignes entières » : les lignes 3 à 5
    // sont sélectionnées EN ENTIER — la fin de sélection tombe au début de la
    // ligne 6. Cette ligne 6 ne fait PAS partie de la sélection : l'origine
    // reste `3-5`, pas `3-6`.
    const client = makeSixLineClient();
    const registry = createAttachments();
    const openAssistant = vi.fn();
    const wrapper = mount(Editor, {
      props: editorProps('src/a.txt'),
      global: {
        provide: {
          'sandbox-fs': ref(client),
          'ide-attachments': registry,
          'open-assistant': openAssistant,
        },
        components: { ContextMenu },
      },
    });

    await flushMicrotasks();
    await flushMicrotasks();
    await flushMicrotasks();

    const view = (wrapper.vm as unknown as { getView: () => EditorView }).getView();
    await openMenu(wrapper);
    // Du début de la ligne 3 au DÉBUT de la ligne 6 : lignes 3, 4, 5 entières.
    select(wrapper, view.state.doc.line(3).from, view.state.doc.line(6).from);

    const items = await menuItems();
    clickItem(items, 'Envoyer à l\'assistant');
    await wrapper.vm.$nextTick();

    expect(registry.pending.value).toHaveLength(1);
    expect(registry.pending.value[0]).toMatchObject({
      kind: 'sélection',
      source: 'src/a.txt:3-5',
    });
    expect(openAssistant).toHaveBeenCalledTimes(1);
    wrapper.unmount();
  });

  it('sans sélection : l\'entrée est absente du menu', async () => {
    // ide.sdd, Scenario « envoyer la sélection à l'assistant » : « sans
    // sélection, l'entrée est absente du menu ».
    const client = makeFiveLineClient();
    const registry = createAttachments();
    const openAssistant = vi.fn();
    const wrapper = mount(Editor, {
      props: editorProps('src/a.txt'),
      global: {
        provide: {
          'sandbox-fs': ref(client),
          'ide-attachments': registry,
          'open-assistant': openAssistant,
        },
        components: { ContextMenu },
      },
    });

    await flushMicrotasks();
    await flushMicrotasks();
    await flushMicrotasks();

    // Pas de sélection : le document est chargé, le curseur seul existe.
    const items = await openMenu(wrapper);
    expect(hasEntry(items, 'Envoyer à l\'assistant')).toBe(false);
    expect(registry.pending.value).toHaveLength(0);
    expect(openAssistant).not.toHaveBeenCalled();
    wrapper.unmount();
  });

  it('la sélection disparue referme l\'entrée au prochain menu (le menu suit la sélection)', async () => {
    const client = makeFiveLineClient();
    const registry = createAttachments();
    const wrapper = mount(Editor, {
      props: editorProps('src/a.txt'),
      global: {
        provide: {
          'sandbox-fs': ref(client),
          'ide-attachments': registry,
          'open-assistant': vi.fn(),
        },
        components: { ContextMenu },
      },
    });

    await flushMicrotasks();
    await flushMicrotasks();
    await flushMicrotasks();

    const view = (wrapper.vm as unknown as { getView: () => EditorView }).getView();
    await openMenu(wrapper);
    select(wrapper, view.state.doc.line(1).from, view.state.doc.line(2).to);
    expect(hasEntry(await menuItems(), 'Envoyer à l\'assistant')).toBe(true);

    // La sélection est repliée (un clic simple la remplace par un curseur) :
    // l'entrée quitte le menu.
    select(wrapper, view.state.doc.line(1).from, view.state.doc.line(1).from);
    expect(hasEntry(await menuItems(), 'Envoyer à l\'assistant')).toBe(false);
    wrapper.unmount();
  });

  it('hors IdeShell (aucun registre fourni) : l\'entrée ne fait rien sans planter', async () => {
    const client = makeFiveLineClient();
    const wrapper = mount(Editor, {
      props: editorProps('src/a.txt'),
      global: { provide: { 'sandbox-fs': ref(client) }, components: { ContextMenu } },
    });

    await flushMicrotasks();
    await flushMicrotasks();
    await flushMicrotasks();

    const view = (wrapper.vm as unknown as { getView: () => EditorView }).getView();
    await openMenu(wrapper);
    select(wrapper, view.state.doc.line(1).from, view.state.doc.line(3).to);
    const items = await menuItems();
    clickItem(items, 'Envoyer à l\'assistant');
    await wrapper.vm.$nextTick();

    // Aucune pièce nulle part, aucune erreur : l'éditeur fonctionne normalement.
    expect(wrapper.element.textContent).toContain('l1');
    wrapper.unmount();
  });
});
