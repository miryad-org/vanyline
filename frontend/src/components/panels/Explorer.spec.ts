import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { ref } from 'vue';
import { mount, type DOMWrapper, type VueWrapper } from '@vue/test-utils';
import { ElTree } from 'element-plus';
import Explorer from './Explorer.vue';
import explorerSource from './Explorer.vue?raw';

/** Mock singleton pour `gitClient.status` — partagé entre tous les tests
 *  git states. Créé avec `vi.hoisted` pour éviter le TDZ. */
const { mockGitStatus } = vi.hoisted(() => ({
  mockGitStatus: vi.fn(),
}));

vi.mock('../../api/gitClient', () => ({
  gitClient: { status: mockGitStatus },
}));

vi.mock('../../api/gitClient', () => ({
  gitClient: { status: mockGitStatus },
}));

function makeClient() {
  const mockRequests: { resolved: boolean; rejects?: Error | null; called: Map<string, boolean> }[] = [];

  function resetMocks() {
    mockRequests.forEach((m) => {
      m.called.clear();
      if (m.rejects) {
        m.rejects.stack = undefined;
      }
    });
  }

  return {
    resetMocks,
    request: vi.fn().mockImplementation(
      async (op: string, params: Record<string, unknown>) => {
        // write, mkdir, rename, delete
        if (op === 'write') return { ok: true };
        if (op === 'mkdir') return { ok: true };
        if (op === 'rename') return { ok: true };
        if (op === 'delete') return { ok: true };
        if (op === 'list' && params.path === '.') {
          return { ok: true, entries: 'README.md\nsrc/\nworkflows/\n' };
        }
        if (op === 'list' && params.path === 'src') {
          return { ok: true, entries: 'main.py\njobs/\n' };
        }
        if (op === 'list' && params.path === 'src/jobs') {
          return { ok: true, entries: 'sync_library.py\n' };
        }
        return { ok: false, error: 'unknown' };
      },
    ),
  };
}

async function flushMicrotasks() {
  await Promise.resolve();
  await Promise.resolve();
}

/** Le nœud de l'arbre rendu portant ce nom de fichier/dossier (premier
 *  niveau ou enfants chargés), ou `undefined`. */
function nodeNamed(wrapper: VueWrapper, name: string): DOMWrapper<Element> | undefined {
  const nodes = wrapper.findAll('.el-tree-node[role="treeitem"]');
  return nodes.find((n) => n.find('.label-text').text() === name);
}

describe('Explorer.vue — arbre réel', () => {
  let client: ReturnType<typeof makeClient>;
  let openFileSpy: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    client = makeClient();
    openFileSpy = vi.fn();
  });

  describe('pas_de_racine', () => {
    it('le niveau 0 (racine invisible de l\'arbre lazy) liste le dépôt sur le chemin "." — pas de nœud racine', async () => {
      const wrapper = mount(Explorer, {
        global: {
          provide: {
            'sandbox-fs': ref(client),
            'sandbox-name': 'foo',
            'open-file': openFileSpy,
            'close-file': vi.fn(),
          } as Record<string, unknown>,
          components: { ElTree },
        },
        attachTo: document.body,
      });

      await flushMicrotasks();

      // le client est fourni → pas de placeholder
      expect(wrapper.find('.empty').exists()).toBe(false);

      // loadNode, exposée via defineExpose. L'arbre `lazy` sans prop `data`
      // appelle `load` avec son nœud racine invisible : `level === 0` et
      // `node.data` est le tableau vide par défaut de la prop `data`
      // (element-plus, TreeStore.initialize). Ce niveau 0 doit query `list`
      // sur '.' — les entrées du dépôt deviennent le premier niveau visible.
      const { loadNode } = wrapper.vm as {
        loadNode: (
          node: { data: unknown; level: number },
          resolve: (d: unknown[]) => void,
          reject: (e: Error) => void,
        ) => Promise<void>;
        parseEntries: (p: string, t: string) => unknown[];
      };
      const rootResolve = vi.fn();
      const rootReject = vi.fn();

      await loadNode({ level: 0, data: [] }, rootResolve, rootReject);

      expect(client.request).toHaveBeenCalledWith('list', { path: '.' });
      expect(rootReject).not.toHaveBeenCalled();
      const resolved = rootResolve.mock.calls[0][0];
      expect(resolved).toHaveLength(3);
      expect(resolved.map((e: { label: string }) => e.label)).toContain('README.md');
      expect(resolved.map((e: { label: string }) => e.label)).toContain('src');
      expect(resolved.map((e: { label: string }) => e.label)).toContain('workflows');
    });

    it('charge le dépôt automatiquement au montage (niveau 0), sans nœud nommé d\'après la sandbox', async () => {
      // Régression : un arbre `lazy` sans prop `data` appelle `load` une
      // première fois pour sa racine invisible (`node.level === 0`,
      // `node.data` = tableau vide). Ce niveau 0 porte la requête `list`
      // sur '.' ; les entrées du dépôt sont alors les nœuds de premier
      // niveau — AUCUN nœud racine nommé d'après la sandbox (spec
      // Explorer.sdd, Scenario pas_de_racine). Ce test n'appelle PAS
      // loadNode manuellement — il vérifie le déclenchement automatique réel.
      const wrapper = mount(Explorer, {
        global: {
          provide: {
            'sandbox-fs': ref(client),
            'sandbox-name': 'foo',
            'open-file': openFileSpy,
            'close-file': vi.fn(),
          } as Record<string, unknown>,
          components: { ElTree },
        },
        attachTo: document.body,
      });

      await flushMicrotasks();
      await flushMicrotasks();

      // Première requête : list sur la racine du dépôt.
      expect(client.request.mock.calls[0]).toEqual(['list', { path: '.' }]);
      expect(client.request).toHaveBeenCalledWith('list', { path: '.' });
      expect(wrapper.text()).toContain('README.md');
      expect(wrapper.text()).toContain('src');
      // Les entrées du dépôt sont au premier niveau : exactement 3 nœuds,
      // aucun nommé d'après la sandbox ('foo').
      const nodes = wrapper.findAll('.el-tree-node[role="treeitem"]');
      expect(nodes).toHaveLength(3);
      const labels = wrapper.findAll('.label-text').map((n) => n.text());
      expect(labels).not.toContain('foo');
      expect(labels.sort()).toEqual(['README.md', 'src', 'workflows']);
    });
  });

  it('déplie un dossier et charge paresseusement ses enfants', async () => {
    const wrapper = mount(Explorer, {
      global: {
        provide: {
          'sandbox-fs': ref(makeClient()),
          'sandbox-name': 'foo',
          'open-file': vi.fn(),
          'close-file': vi.fn(),
        } as Record<string, unknown>,
        components: { ElTree },
      },
      attachTo: document.body,
    });

    await flushMicrotasks();

    // loadNode, exposée via defineExpose, pour le nœud 'src' (niveau 1)
    const { loadNode } = wrapper.vm as {
      loadNode: (
        node: { data: unknown; level: number },
        resolve: (d: unknown[]) => void,
        reject: (e: Error) => void,
      ) => Promise<void>;
    };

    const resolve = vi.fn();
    const reject = vi.fn();

    await loadNode(
      { level: 1, data: { id: 'src', label: 'src', path: 'src', leaf: false, children: [] } },
      resolve,
      reject,
    );

    const resolveArgs = resolve.mock.calls[0][0];
    expect(resolveArgs).toHaveLength(2);
    const mainPy = resolveArgs.find((n: { label: string }) => n.label === 'main.py') as {
      id: string;
      path: string;
      leaf: boolean;
    };
    const jobs = resolveArgs.find((n: { label: string }) => n.label === 'jobs') as {
      id: string;
      leaf: boolean;
    };
    expect(mainPy).toBeDefined();
    expect(mainPy.id).toBe('src/main.py');
    expect(mainPy.leaf).toBe(true);
    expect(jobs).toBeDefined();
    expect(jobs.id).toBe('src/jobs');
    expect(jobs.leaf).toBe(false);
  });

  it('clic sur un fichier invoque open-file avec le chemin relatif', async () => {
    const wrapper = mount(Explorer, {
      global: {
        provide: {
          'sandbox-fs': ref(makeClient()),
          'sandbox-name': 'foo',
          'open-file': openFileSpy,
          'close-file': vi.fn(),
        } as Record<string, unknown>,
        components: { ElTree },
      },
      attachTo: document.body,
    });

    await flushMicrotasks();

    // onNodeClick, exposée via defineExpose
    const { onNodeClick } = wrapper.vm as { onNodeClick: (...args: unknown[]) => void };

    onNodeClick({ id: 'README.md', label: 'README.md', path: 'README.md', leaf: true });
    expect(openFileSpy).toHaveBeenCalledWith('README.md');

    onNodeClick({ id: 'src/main.py', label: 'main.py', path: 'src/main.py', leaf: true });
    expect(openFileSpy).toHaveBeenCalledWith('src/main.py');

    // un dossier ne déclenche pas openFile (le spy a 2 appels précédents, on vérifie
    // que le dossier n'en ajoute pas un 3e)
    const appelsAvant = openFileSpy.mock.calls.length;
    onNodeClick({ id: 'src', label: 'src', path: 'src', leaf: false });
    expect(openFileSpy.mock.calls.length).toBe(appelsAvant);
  });

  describe('fleche_a_la_place_de_l_icone_de_dossier', () => {
    it('un dossier n\'a pas d\'icône (sa flèche tient lieu d\'icône), un fichier a son icône de type', async () => {
      // Scenario fleche_a_la_place_de_l_icone_de_dossier (Explorer.sdd) :
      // `app` (dossier) n'a AUCUNE icône de dossier — sa flèche de dépliage
      // tient lieu d'icône ; `Cargo.toml` (fichier) porte l'icône de son type.
      const wrapper = mount(Explorer, {
        global: {
          provide: {
            'sandbox-fs': ref(client),
            'sandbox-name': 'foo',
            'open-file': openFileSpy,
            'close-file': vi.fn(),
          } as Record<string, unknown>,
          components: { ElTree },
        },
        attachTo: document.body,
      });

      await flushMicrotasks();
      await flushMicrotasks();

      // 3 nœuds de premier niveau (pas de racine) : README.md, src, workflows
      const labels = wrapper.findAll('.label');
      expect(labels).toHaveLength(3);

      const nodes = wrapper.findAll('.el-tree-node[role="treeitem"]');
      const srcNode = nodes.find((n) => n.find('.label-text').text() === 'src');
      const readmeNode = nodes.find((n) => n.find('.label-text').text() === 'README.md');
      expect(srcNode).toBeDefined();
      expect(readmeNode).toBeDefined();

      // Dossier `src` : aucune icône de fichier/dossier, mais sa flèche de
      // dépliage (`.el-tree-node__expand-icon`) — elle remplace l'icône.
      expect(srcNode!.find('.file-icon').exists()).toBe(false);
      expect(srcNode!.find('.el-tree-node__expand-icon').exists()).toBe(true);

      // Fichier `README.md` : son icône de type (`.file-icon`), et sa flèche
      // de dépliage est la version feuille (is-leaf) — masquée par la CSS
      // (Scenario « flèches et icônes dans la même colonne ») : le fichier
      // ne réserve pas de place vide de flèche devant son icône.
      expect(readmeNode!.find('.file-icon').exists()).toBe(true);
      const leafIcon = readmeNode!.find('.el-tree-node__expand-icon');
      expect(leafIcon.exists()).toBe(true);
      expect(leafIcon.classes()).toContain('is-leaf');
    });
  });

  it('client non prêt → placeholder, pas de requête', async () => {
    const nullClient = ref(null) as ReturnType<typeof ref>;

    const wrapper = mount(Explorer, {
      global: {
        provide: {
          'sandbox-fs': nullClient,
          'sandbox-name': 'foo',
          'open-file': vi.fn(),
          'close-file': vi.fn(),
        } as Record<string, unknown>,
        components: { ElTree },
      },
      attachTo: document.body,
    });

    await flushMicrotasks();

    // aucune requête n'est envoyée
    // (le client n'est pas fourni, donc loadNode n'est pas invoqué)
    expect(wrapper.text()).toContain('Connexion à la sandbox');
    expect(wrapper.find('.empty').text()).toBe('Connexion à la sandbox…');
  });
});

// ---------- Tests CRUD ----------

describe('Explorer.vue — CRUD arbre', () => {
  let client: ReturnType<typeof makeClient>;
  let closeFileSpy: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    client = makeClient();
    closeFileSpy = vi.fn();
    vi.stubGlobal('prompt', vi.fn());
    vi.stubGlobal('confirm', vi.fn().mockReturnValue(true));
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    client.resetMocks();
  });

  it('nouveau fichier envoie write avec contenu vide et rafraîchit', async () => {
    vi.mocked(window.prompt).mockReturnValue('new.txt');

    const wrapper = mount(Explorer, {
      global: {
        provide: {
          'sandbox-fs': ref(client),
          'sandbox-name': 'foo',
          'open-file': vi.fn(),
          'close-file': closeFileSpy,
        } as Record<string, unknown>,
        components: { ElTree },
      },
      attachTo: document.body,
    });

    await flushMicrotasks();

    const { createFile } = wrapper.vm as { createFile: (p: string) => void };
    createFile('src');

    await flushMicrotasks();
    await flushMicrotasks();

    expect(client.request).toHaveBeenCalledWith('write', { path: 'src/new.txt', content: '' });
    // refresh → requête list '.'
    expect(client.request).toHaveBeenCalledWith('list', { path: '.' });
  });

  describe('creation_a_la_racine', () => {
    it('creation_a_la_racine : Nouveau fichier depuis la zone vide écrit le chemin relatif à la racine ("a.txt", pas "./a.txt")', async () => {
      // Scenario creation_a_la_racine (Explorer.sdd) : le menu de la zone vide
      // crée à la racine du dépôt — joinPath('.', 'a.txt') vaut 'a.txt'.
      vi.mocked(window.prompt).mockReturnValue('a.txt');

      const wrapper = mount(Explorer, {
        global: {
          provide: {
            'sandbox-fs': ref(client),
            'sandbox-name': 'foo',
            'open-file': vi.fn(),
            'close-file': closeFileSpy,
          } as Record<string, unknown>,
          components: { ElTree },
        },
        attachTo: document.body,
      });

      await flushMicrotasks();

      const { createFile } = wrapper.vm as { createFile: (p: string) => void };
      createFile('.');

      await flushMicrotasks();
      await flushMicrotasks();

      expect(client.request).toHaveBeenCalledWith('write', { path: 'a.txt', content: '' });
      // jamais de préfixe './'
      const writeCalls = client.request.mock.calls.filter((c) => c[0] === 'write');
      for (const c of writeCalls) {
        expect((c[1] as { path: string }).path).not.toMatch(/^\.\//);
      }
    });
  });

  it('nouveau dossier envoie mkdir et rafraîchit', async () => {
    vi.mocked(window.prompt).mockReturnValue('d');

    const wrapper = mount(Explorer, {
      global: {
        provide: {
          'sandbox-fs': ref(client),
          'sandbox-name': 'foo',
          'open-file': vi.fn(),
          'close-file': closeFileSpy,
        } as Record<string, unknown>,
        components: { ElTree },
      },
      attachTo: document.body,
    });

    await flushMicrotasks();

    const { createDir } = wrapper.vm as { createDir: (p: string) => void };
    createDir('src');

    await flushMicrotasks();
    await flushMicrotasks();

    expect(client.request).toHaveBeenCalledWith('mkdir', { path: 'src/d' });
    expect(client.request).toHaveBeenCalledWith('list', { path: '.' });
  });

  it('renommer un dossier n\'appelle pas close-file', async () => {
    vi.mocked(window.prompt).mockReturnValue('lib');

    const wrapper = mount(Explorer, {
      global: {
        provide: {
          'sandbox-fs': ref(client),
          'sandbox-name': 'foo',
          'open-file': vi.fn(),
          'close-file': closeFileSpy,
        } as Record<string, unknown>,
        components: { ElTree },
      },
      attachTo: document.body,
    });

    await flushMicrotasks();

    const { renameNode } = wrapper.vm as { renameNode: (n: unknown) => void };
    renameNode({ id: 'src', label: 'src', path: 'src', leaf: false });

    await flushMicrotasks();
    await flushMicrotasks();

    expect(client.request).toHaveBeenCalledWith('rename', {
      path: 'src',
      to: 'lib',
    });
    expect(closeFileSpy).not.toHaveBeenCalled();
  });

  it('supprimer envoie delete, ferme l\'onglet si fichier ouvert et rafraîchit', async () => {
    const wrapper = mount(Explorer, {
      global: {
        provide: {
          'sandbox-fs': ref(client),
          'sandbox-name': 'foo',
          'open-file': vi.fn(),
          'close-file': closeFileSpy,
        } as Record<string, unknown>,
        components: { ElTree },
      },
      attachTo: document.body,
    });

    await flushMicrotasks();

    const { deleteNode } = wrapper.vm as { deleteNode: (n: unknown) => void };
    deleteNode({ path: 'src/main.py', label: 'main.py', leaf: true });

    await flushMicrotasks();
    await flushMicrotasks();

    expect(client.request).toHaveBeenCalledWith('delete', { path: 'src/main.py' });
    expect(closeFileSpy).toHaveBeenCalledWith('src/main.py');
    expect(client.request).toHaveBeenCalledWith('list', { path: '.' });
  });

  it('échec de suppression affiche une erreur', async () => {
    // Remplacer request pour que delete retourne une erreur
    client.request = vi.fn().mockImplementation(
      async (op: string, params: Record<string, unknown>) => {
        if (op === 'delete' && params.path === 'src/jobs') {
          return { ok: false, error: 'directory is not empty' };
        }
        if (op === 'write') return { ok: true };
        if (op === 'mkdir') return { ok: true };
        if (op === 'rename') return { ok: true };
        if (op === 'list' && params.path === '.') {
          return { ok: true, entries: 'README.md\nsrc/\nworkflows/\n' };
        }
        return { ok: false, error: 'unknown' };
      },
    );

    const wrapper = mount(Explorer, {
      global: {
        provide: {
          'sandbox-fs': ref(client),
          'sandbox-name': 'foo',
          'open-file': vi.fn(),
          'close-file': closeFileSpy,
        } as Record<string, unknown>,
        components: { ElTree },
      },
      attachTo: document.body,
    });

    await flushMicrotasks();

    const { deleteNode } = wrapper.vm as { deleteNode: (n: unknown) => void };
    deleteNode({ path: 'src/jobs', label: 'jobs', leaf: false });

    await flushMicrotasks();
    await flushMicrotasks();

    // delete a été appelé, pas de refresh (list '.') après erreur
    expect(client.request).toHaveBeenCalledWith('delete', { path: 'src/jobs' });
    const deleteCallIndex = client.request.mock.calls.findIndex(
      (c) => c[0] === 'delete' && c[1]?.path === 'src/jobs',
    );
    // Aucune requête list '.' après la suppression (refresh seulement en cas de succès)
    const listAfterDelete = client.request.mock.calls.slice(deleteCallIndex + 1).some(
      (c) => c[0] === 'list',
    );
    expect(listAfterDelete).toBe(false);
    // bannière d'erreur visible
    expect(wrapper.text()).toContain('Suppression impossible');
    expect(wrapper.text()).toContain('directory is not empty');
  });

  it('annulation du prompt n\'envoie aucune requête', async () => {
    vi.mocked(window.prompt).mockReturnValue(null);

    const wrapper = mount(Explorer, {
      global: {
        provide: {
          'sandbox-fs': ref(client),
          'sandbox-name': 'foo',
          'open-file': vi.fn(),
          'close-file': closeFileSpy,
        } as Record<string, unknown>,
        components: { ElTree },
      },
      attachTo: document.body,
    });

    await flushMicrotasks();

    const callCountBefore = client.request.mock.calls.length;

    const { createFile } = wrapper.vm as { createFile: (p: string) => void };
    createFile('src');

    await flushMicrotasks();

    // Aucune requête supplémentaire après l'annulation
    expect(client.request.mock.calls.length).toBe(callCountBefore);
  });

  it('annulation de la confirmation de suppression n\'envoie aucune requête', async () => {
    vi.mocked(window.confirm).mockReturnValue(false);

    const wrapper = mount(Explorer, {
      global: {
        provide: {
          'sandbox-fs': ref(client),
          'sandbox-name': 'foo',
          'open-file': vi.fn(),
          'close-file': closeFileSpy,
        } as Record<string, unknown>,
        components: { ElTree },
      },
      attachTo: document.body,
    });

    await flushMicrotasks();

    const callCountBefore = client.request.mock.calls.length;

    const { deleteNode } = wrapper.vm as { deleteNode: (n: unknown) => void };
    deleteNode({ path: 'src/main.py', label: 'main.py', leaf: true });

    await flushMicrotasks();

    expect(client.request.mock.calls.length).toBe(callCountBefore);
    expect(closeFileSpy).not.toHaveBeenCalled();
  });

  describe('menus_par_type', () => {
    it('entriesForNode selon le type de nœud', async () => {
      const wrapper = mount(Explorer, {
        global: {
          provide: {
            'sandbox-fs': ref(client),
            'sandbox-name': 'foo',
            'open-file': vi.fn(),
            'close-file': vi.fn(),
          } as Record<string, unknown>,
          components: { ElTree },
        },
        attachTo: document.body,
      });

      await flushMicrotasks();

      const { entriesForNode } = wrapper.vm as { entriesForNode: (n: unknown) => unknown[] };

      // racine { path: '.', leaf: false } → Nouveau fichier, Nouveau dossier
      const rootEntries = entriesForNode({ id: '.', label: 'foo', path: '.', leaf: false });
      expect(rootEntries).toHaveLength(2);
      expect((rootEntries[0] as { label?: string }).label).toBe('Nouveau fichier');
      expect((rootEntries[1] as { label?: string }).label).toBe('Nouveau dossier');

      // fichier { path: 'a.py', leaf: true } → séparateur + copie de chemins + séparateur + Renommer + Supprimer
      const fileEntries = entriesForNode({ id: 'a.py', label: 'a.py', path: 'a.py', leaf: true });
      expect(fileEntries).toHaveLength(6);
      expect((fileEntries[0] as { sep?: boolean }).sep).toBe(true);
      expect((fileEntries[1] as { label?: string }).label).toBe('Copier le chemin relatif');
      expect((fileEntries[2] as { label?: string }).label).toBe('Copier le chemin absolu');
      expect((fileEntries[3] as { sep?: boolean }).sep).toBe(true);
      expect((fileEntries[4] as { label?: string }).label).toBe('Renommer');
      expect((fileEntries[5] as { label?: string }).label).toBe('Supprimer');

      // dossier { path: 'src', leaf: false } → Nouveau fichier, Nouveau dossier, séparateur,
      // copie de chemins, séparateur, Renommer, Supprimer
      const dirEntries = entriesForNode({ id: 'src', label: 'src', path: 'src', leaf: false });
      expect(dirEntries).toHaveLength(8);
      expect((dirEntries[0] as { label?: string }).label).toBe('Nouveau fichier');
      expect((dirEntries[1] as { label?: string }).label).toBe('Nouveau dossier');
      expect((dirEntries[2] as { sep?: boolean }).sep).toBe(true);
      expect((dirEntries[3] as { label?: string }).label).toBe('Copier le chemin relatif');
      expect((dirEntries[4] as { label?: string }).label).toBe('Copier le chemin absolu');
      expect((dirEntries[5] as { sep?: boolean }).sep).toBe(true);
      expect((dirEntries[6] as { label?: string }).label).toBe('Renommer');
      expect((dirEntries[7] as { label?: string }).label).toBe('Supprimer');
    });

    it("entrée d'aperçu : un .md/.markdown ou .svg a « Ouvrir l'aperçu » (qui appelle l'action injectée `open-preview`), une image matricielle non (Scenario « entrée d'aperçu des fichiers Markdown »)", async () => {
      // Scenario Explorer.sdd : « seul le premier a « Ouvrir l'aperçu »
      // (action injectée `open-preview`, ide.sdd) ; un `.svg` l'a aussi, une
      // image matricielle non (le clic la montre déjà) » — l'entrée ouvre SEUL
      // l'aperçu, sans créer d'éditeur (câblage testé dans IdeShell).
      const openPreviewSpy = vi.fn();
      const wrapper = mount(Explorer, {
        global: {
          provide: {
            'sandbox-fs': ref(client),
            'sandbox-name': 'foo',
            'open-file': vi.fn(),
            'close-file': vi.fn(),
            'open-preview': openPreviewSpy,
          } as Record<string, unknown>,
          components: { ElTree },
        },
        attachTo: document.body,
      });

      await flushMicrotasks();

      const { entriesForNode } = wrapper.vm as {
        entriesForNode: (
          n: unknown,
        ) => Array<{ label?: string; action?: () => void }>;
      };

      // Fichier .md : l'entrée existe et appelle l'action injectée avec le
      // chemin du fichier.
      const mdEntries = entriesForNode({
        id: 'README.md',
        label: 'README.md',
        path: 'README.md',
        leaf: true,
      });
      const mdPreview = mdEntries.find((e) => e.label === "Ouvrir l'aperçu");
      expect(mdPreview, "l'entrée doit exister pour un .md").toBeDefined();
      mdPreview!.action!();
      expect(openPreviewSpy).toHaveBeenCalledWith('README.md');

      // Fichier .markdown : idem.
      const markdownEntries = entriesForNode({
        id: 'docs/notes.markdown',
        label: 'notes.markdown',
        path: 'docs/notes.markdown',
        leaf: true,
      });
      expect(
        markdownEntries.some((e) => e.label === "Ouvrir l'aperçu"),
        "l'entrée doit exister pour un .markdown",
      ).toBe(true);

      // Fichier .svg : l'entrée existe aussi (Scenario Explorer.sdd) —
      // l'aperçu l'affiche comme une image (panels/ImagePreview.sdd).
      const svgEntries = entriesForNode({
        id: 'assets/logo.svg',
        label: 'logo.svg',
        path: 'assets/logo.svg',
        leaf: true,
      });
      const svgPreview = svgEntries.find((e) => e.label === "Ouvrir l'aperçu");
      expect(svgPreview, "l'entrée doit exister pour un .svg").toBeDefined();
      svgPreview!.action!();
      expect(openPreviewSpy).toHaveBeenCalledWith('assets/logo.svg');

      // Un autre fichier : pas d'entrée.
      const pyEntries = entriesForNode({
        id: 'a.py',
        label: 'a.py',
        path: 'a.py',
        leaf: true,
      });
      expect(
        pyEntries.some((e) => e.label === "Ouvrir l'aperçu"),
        "un autre fichier n'a pas d'entrée d'aperçu",
      ).toBe(false);

      // Image matricielle : pas d'entrée — le clic la montre déjà (l'ouvreur
      // `open-file` route vers l'aperçu, ide.sdd Scenario « visualiser une
      // image »).
      const pngEntries = entriesForNode({
        id: 'docs/logo.png',
        label: 'logo.png',
        path: 'docs/logo.png',
        leaf: true,
      });
      expect(
        pngEntries.some((e) => e.label === "Ouvrir l'aperçu"),
        "une image matricielle n'a pas d'entrée d'aperçu",
      ).toBe(false);

      // Un dossier : pas d'entrée.
      const dirEntries = entriesForNode({
        id: 'src',
        label: 'src',
        path: 'src',
        leaf: false,
      });
      expect(
        dirEntries.some((e) => e.label === "Ouvrir l'aperçu"),
        "un dossier n'a pas d'entrée d'aperçu",
      ).toBe(false);
      expect(openPreviewSpy).toHaveBeenCalledTimes(2);
    });

    it('renommer envoie rename, ferme l\'onglet du fichier et rafraîchit', async () => {
      // Scenario menus_par_type (Explorer.sdd) : « Renommer » d'un fichier
      // ouvert ferme son onglet (close-file).
      vi.mocked(window.prompt).mockReturnValue('renamed.txt');

      const wrapper = mount(Explorer, {
        global: {
          provide: {
            'sandbox-fs': ref(client),
            'sandbox-name': 'foo',
            'open-file': vi.fn(),
            'close-file': closeFileSpy,
          } as Record<string, unknown>,
          components: { ElTree },
        },
        attachTo: document.body,
      });

      await flushMicrotasks();

      const { renameNode } = wrapper.vm as { renameNode: (n: unknown) => void };
      renameNode({ id: 'src/main.py', label: 'main.py', path: 'src/main.py', leaf: true });

      await flushMicrotasks();
      await flushMicrotasks();

      expect(client.request).toHaveBeenCalledWith('rename', {
        path: 'src/main.py',
        to: 'src/renamed.txt',
      });
      expect(closeFileSpy).toHaveBeenCalledWith('src/main.py');
      expect(client.request).toHaveBeenCalledWith('list', { path: '.' });
    });
  });

  it('copier le chemin relatif écrit le chemin dans le presse-papiers', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });

    const wrapper = mount(Explorer, {
      global: {
        provide: {
          'sandbox-fs': ref(client),
          'sandbox-name': 'foo',
          'open-file': vi.fn(),
          'close-file': vi.fn(),
        } as Record<string, unknown>,
        components: { ElTree },
      },
      attachTo: document.body,
    });
    await flushMicrotasks();

    const { copyRelativePath } = wrapper.vm as { copyRelativePath: (n: unknown) => void };
    copyRelativePath({ id: 'src/a.py', label: 'a.py', path: 'src/a.py', leaf: true });
    await flushMicrotasks();

    expect(writeText).toHaveBeenCalledWith('src/a.py');
    expect(client.request).not.toHaveBeenCalledWith('root', {});
  });

  it('copier le chemin absolu appelle l\'op root et écrit le chemin joint', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    client.request.mockImplementation(async (op: string, params: Record<string, unknown>) => {
      if (op === 'root') return { ok: true, root: '/home/vanyline/workspace' };
      if (op === 'list' && params.path === '.') {
        return { ok: true, entries: 'README.md\nsrc/\nworkflows/\n' };
      }
      return { ok: false, error: 'unknown' };
    });

    const wrapper = mount(Explorer, {
      global: {
        provide: {
          'sandbox-fs': ref(client),
          'sandbox-name': 'foo',
          'open-file': vi.fn(),
          'close-file': vi.fn(),
        } as Record<string, unknown>,
        components: { ElTree },
      },
      attachTo: document.body,
    });
    await flushMicrotasks();

    const { copyAbsolutePath } = wrapper.vm as { copyAbsolutePath: (n: unknown) => void };
    copyAbsolutePath({ id: 'src/a.py', label: 'a.py', path: 'src/a.py', leaf: true });
    await flushMicrotasks();
    await flushMicrotasks();

    expect(client.request).toHaveBeenCalledWith('root', {});
    expect(writeText).toHaveBeenCalledWith('/home/vanyline/workspace/src/a.py');
  });
});

// ---------- Scenario « couleurs d'état git » ----------

describe('Explorer.vue — Scenario « couleurs d\'état git »', () => {
  let client: ReturnType<typeof gitStatusClient>;

  /** Le statut du Scenario : `a.rs` modifié, `n.rs` non suivi, `c.rs` en
   *  conflit, `b.rs` ajouté à l'index, `r.rs` renommé ; `clean.rs` (listé,
   *  absent du statut) est propre. Des dossiers portent des changements à
   *  toute profondeur : `d/e.rs` modifié ; `x/conflict.rs` en conflit et
   *  `x/deep/more.rs` non suivi ; `y/new.rs` non suivi ; `z` mêle modifié et
   *  non suivi. */
  const STATUS = {
    branch: 'main',
    clean: false,
    files: [
      { path: 'a.rs', state: 'modified', staged: false },
      { path: 'n.rs', state: 'untracked', staged: false },
      { path: 'c.rs', state: 'conflicted', staged: true },
      { path: 'b.rs', state: 'added', staged: true },
      { path: 'r.rs', state: 'renamed', staged: true },
      { path: 'd/e.rs', state: 'modified', staged: false },
      { path: 'x/conflict.rs', state: 'conflicted', staged: true },
      { path: 'x/deep/more.rs', state: 'untracked', staged: false },
      { path: 'y/new.rs', state: 'untracked', staged: false },
      { path: 'z/m.rs', state: 'modified', staged: false },
      { path: 'z/u.rs', state: 'untracked', staged: false },
    ],
  };

  /** Client listant le dépôt du Scenario. */
  function gitStatusClient() {
    const entries: Record<string, string> = {
      '.': 'a.rs\nb.rs\nc.rs\nn.rs\nr.rs\nclean.rs\nd/\nx/\ny/\nz/\n',
      'd': 'e.rs\n',
      'x': 'conflict.rs\ndeep/\n',
      'x/deep': 'more.rs\n',
      'y': 'new.rs\n',
      'z': 'm.rs\nu.rs\n',
    };
    return {
      request: vi.fn().mockImplementation(
        async (op: string, params: Record<string, unknown>) => {
          if (op === 'list') {
            const listed = entries[params.path as string];
            if (listed !== undefined) return { ok: true, entries: listed };
          }
          return { ok: false, error: 'unknown' };
        },
      ),
    };
  }

  beforeEach(() => {
    client = gitStatusClient();
    mockGitStatus.mockResolvedValue(STATUS);
  });

  afterEach(() => {
    mockGitStatus.mockReset();
    mockGitStatus.mockResolvedValue({ branch: 'main', files: [], clean: true });
    document.body.innerHTML = '';
  });

  function mountExplorer() {
    return mount(Explorer, {
      global: {
        provide: {
          'sandbox-fs': ref(client),
          'sandbox-name': 'foo',
          'open-file': vi.fn(),
          'close-file': vi.fn(),
        } as Record<string, unknown>,
        components: { ElTree },
      },
      attachTo: document.body,
    });
  }

  it('chaque état de fichier colore le nom d\'un jeton et porte sa lettre avec l\'état en français ; un fichier propre garde la couleur du texte', async () => {
    // Scenario « couleurs d'état git » : a.rs modifié → --warn + M ; n.rs non
    // suivi → --ok + U ; c.rs en conflit → --err + C ; b.rs ajouté à l'index
    // → --ok + A ; renommé → R. Chaque lettre porte l'état en français en
    // title et aria-label.
    const wrapper = mountExplorer();
    await flushMicrotasks();
    await flushMicrotasks();

    const expected = [
      { name: 'a.rs', color: 'git-warn', letter: 'M', title: 'Modifié' },
      { name: 'n.rs', color: 'git-ok', letter: 'U', title: 'Non suivi' },
      { name: 'c.rs', color: 'git-err', letter: 'C', title: 'Conflit' },
      { name: 'b.rs', color: 'git-ok', letter: 'A', title: 'Ajouté' },
      { name: 'r.rs', color: 'git-ok', letter: 'R', title: 'Renommé' },
    ];

    for (const e of expected) {
      const node = nodeNamed(wrapper, e.name);
      expect(node, `nœud ${e.name} absent`).toBeDefined();
      expect(node!.find('.label-text').classes(), `couleur de ${e.name}`).toContain(e.color);
      const letter = node!.find('.git-letter');
      expect(letter.exists(), `lettre de ${e.name}`).toBe(true);
      expect(letter.text()).toBe(e.letter);
      expect(letter.attributes('title')).toBe(e.title);
      expect(letter.attributes('aria-label')).toBe(e.title);
    }

    // Fichier propre : aucune couleur git (il garde la couleur du texte),
    // aucune lettre.
    const clean = nodeNamed(wrapper, 'clean.rs');
    expect(clean, 'nœud clean.rs absent').toBeDefined();
    for (const c of ['git-warn', 'git-ok', 'git-err']) {
      expect(clean!.find('.label-text').classes(), `classe ${c} sur clean.rs`).not.toContain(c);
    }
    expect(clean!.find('.git-letter').exists()).toBe(false);
  });

  it('un dossier qui contient un changement, à toute profondeur, a son nom coloré sans lettre (conflit, sinon modifié, sinon nouveau)', async () => {
    // Scenario « couleurs d'état git » : d contient d/e.rs modifié → --warn ;
    // x contient un conflit (x/conflict.rs) et un non suivi à la profondeur 2
    // (x/deep/more.rs) → --err, le conflit l'emporte ; y ne contient qu'un
    // non suivi → --ok ; z mêle modifié et non suivi → --warn. Aucun dossier
    // ne porte de lettre.
    const wrapper = mountExplorer();
    await flushMicrotasks();
    await flushMicrotasks();

    const folders = [
      { name: 'd', color: 'git-warn' },
      { name: 'x', color: 'git-err' },
      { name: 'y', color: 'git-ok' },
      { name: 'z', color: 'git-warn' },
    ];

    for (const f of folders) {
      const node = nodeNamed(wrapper, f.name);
      expect(node, `dossier ${f.name} absent`).toBeDefined();
      expect(node!.find('.label-text').classes(), `couleur du dossier ${f.name}`).toContain(f.color);
      expect(node!.find('.git-letter').exists(), `lettre du dossier ${f.name}`).toBe(false);
    }
  });

  it('les couleurs d\'état viennent des jetons --warn, --ok, --err (source ?raw)', () => {
    // Must « Couleurs EXCLUSIVEMENT par les jetons de theme.css » : la classe
    // posée sur le nom et sur la lettre du fichier prend sa couleur d'un
    // jeton ; l'état git n'apporte aucune autre couleur.
    expect(explorerSource).toMatch(/\.git-warn[^{}]*\{[^}]*color:\s*var\(--warn\)/);
    expect(explorerSource).toMatch(/\.git-ok[^{}]*\{[^}]*color:\s*var\(--ok\)/);
    expect(explorerSource).toMatch(/\.git-err[^{}]*\{[^}]*color:\s*var\(--err\)/);
  });

  it('échec du statut git laisse l\'arbre neutre, sans erreur', async () => {
    // Paragraphe « État git » : un échec (pas un dépôt, réseau) laisse
    // l'arbre neutre, sans erreur.
    mockGitStatus.mockRejectedValueOnce(new Error('network error'));

    const wrapper = mountExplorer();
    await flushMicrotasks();
    await flushMicrotasks();

    const { fileStates } = wrapper.vm as { fileStates: Map<string, string> };
    expect(fileStates.size).toBe(0);
    expect(wrapper.findAll('.git-letter').length).toBe(0);
    for (const c of ['git-warn', 'git-ok', 'git-err']) {
      expect(wrapper.findAll(`.${c}`).length, `classe ${c}`).toBe(0);
    }
    expect(wrapper.find('.explorer-error').exists()).toBe(false);
  });
});

// ---------- Scenario « un enregistrement ne referme pas l'arbre » ----------

describe('Explorer.vue — Scenario « un enregistrement ne referme pas l\'arbre »', () => {
  let client: ReturnType<typeof makeClient>;

  beforeEach(() => {
    client = makeClient();
    mockGitStatus.mockResolvedValue({ branch: 'main', files: [], clean: true });
  });

  afterEach(() => {
    mockGitStatus.mockReset();
    mockGitStatus.mockResolvedValue({ branch: 'main', files: [], clean: true });
    document.body.innerHTML = '';
  });

  function mountWithVersions() {
    const fsVersion = ref(0);
    const gitVersion = ref(0);
    const wrapper = mount(Explorer, {
      global: {
        provide: {
          'sandbox-fs': ref(client),
          'sandbox-name': 'foo',
          'open-file': vi.fn(),
          'close-file': vi.fn(),
          'fs-version': fsVersion,
          'git-version': gitVersion,
        } as Record<string, unknown>,
        components: { ElTree },
      },
      attachTo: document.body,
    });
    return { wrapper, fsVersion, gitVersion };
  }

  it('un changement de git-version relit les états sans recharger l\'arbre : le dossier déplié reste déplié', async () => {
    const { wrapper, gitVersion } = mountWithVersions();

    await flushMicrotasks();
    await flushMicrotasks();

    // Déplie « src » : ses enfants sont chargés (op list sur « src »).
    const srcNode = nodeNamed(wrapper, 'src');
    expect(srcNode, 'nœud src absent').toBeDefined();
    srcNode!.find('.el-tree-node__expand-icon').trigger('click');
    await flushMicrotasks();
    await flushMicrotasks();
    expect(wrapper.text()).toContain('main.py');

    const statusCalls = mockGitStatus.mock.calls.length;
    const listCalls = client.request.mock.calls.filter((c) => c[0] === 'list').length;
    const treeEl = wrapper.find('.el-tree').element;

    // Enregistrement depuis l'éditeur : IdeShell incrémente git-version —
    // jamais fs-version (celui-ci rechargerait l'arbre).
    gitVersion.value += 1;
    await flushMicrotasks();
    await flushMicrotasks();

    // Les états git sont relus…
    expect(mockGitStatus.mock.calls.length).toBe(statusCalls + 1);
    // …mais l'arbre n'est pas rechargé : aucune requête list de plus, l'arbre
    // n'est pas remonté (même élément) et le dossier reste déplié.
    expect(client.request.mock.calls.filter((c) => c[0] === 'list').length).toBe(listCalls);
    expect(wrapper.find('.el-tree').element).toBe(treeEl);
    expect(wrapper.text()).toContain('main.py');

    wrapper.unmount();
  });

  it('non-régression : un changement de fs-version recharge toujours l\'arbre (opérations de fichier)', async () => {
    // Comportement existant figé : fs-version (création, renommage,
    // suppression depuis l'explorateur) recharge l'arbre — seul
    // l'enregistrement de l'éditeur passe par git-version.
    const { wrapper, fsVersion } = mountWithVersions();

    await flushMicrotasks();
    await flushMicrotasks();

    const listCalls = client.request.mock.calls.filter((c) => c[0] === 'list').length;
    fsVersion.value += 1;
    await flushMicrotasks();
    await flushMicrotasks();

    expect(
      client.request.mock.calls.filter((c) => c[0] === 'list').length,
    ).toBeGreaterThan(listCalls);

    wrapper.unmount();
  });
});

// ---------- Scenario « statut git périmé ignoré » ----------

describe('Explorer.vue — Scenario « statut git périmé ignoré »', () => {
  let client: ReturnType<typeof makeClient>;

  beforeEach(() => {
    client = makeClient();
  });

  afterEach(() => {
    mockGitStatus.mockReset();
    document.body.innerHTML = '';
  });

  /** Promesse contrôlée à la main — les deux lectures de statut sont en vol
   *  en même temps et on decide de l'ordre de leur réponse. */
  function deferred<T>() {
    let resolve!: (v: T) => void;
    let reject!: (e: unknown) => void;
    const promise = new Promise<T>((res, rej) => { resolve = res; reject = rej; });
    return { promise, resolve, reject };
  }

  function mountExplorer() {
    return mount(Explorer, {
      global: {
        provide: {
          'sandbox-fs': ref(client),
          'sandbox-name': 'foo',
          'open-file': vi.fn(),
          'close-file': vi.fn(),
        } as Record<string, unknown>,
        components: { ElTree },
      },
      attachTo: document.body,
    });
  }

  it('la plus ancienne des deux lectures en vol répond après la plus récente : sa réponse est ignorée', async () => {
    // Given deux lectures de statut en vol : le montage engage la plus
    // ancienne (premier appel), refreshStatus() expose la plus récente.
    const older = deferred<unknown>();
    const newer = deferred<unknown>();
    mockGitStatus
      .mockReturnValueOnce(older.promise)
      .mockReturnValueOnce(newer.promise);

    const wrapper = mountExplorer();
    const vm = wrapper.vm as {
      refreshStatus: () => Promise<void>;
      fileStates: Map<string, string>;
    };
    const second = vm.refreshStatus();

    // When la plus récente répond d'abord…
    newer.resolve({
      branch: 'main',
      clean: false,
      files: [{ path: 'a.rs', state: 'modified', staged: false }],
    });
    await second;
    await flushMicrotasks();

    // …puis la plus ancienne répond, avec un statut différent.
    older.resolve({
      branch: 'main',
      clean: false,
      files: [
        { path: 'a.rs', state: 'untracked', staged: false },
        { path: 'b.rs', state: 'modified', staged: false },
      ],
    });
    await flushMicrotasks();

    // Then elle est ignorée : les états restent ceux de la plus récente.
    expect(vm.fileStates.get('a.rs')).toBe('modified');
    expect(vm.fileStates.has('b.rs')).toBe(false);

    wrapper.unmount();
  });

  it('la plus ancienne des deux lectures en vol ÉCHOUE après la plus récente : son échec est ignoré', async () => {
    const older = deferred<unknown>();
    const newer = deferred<unknown>();
    mockGitStatus
      .mockReturnValueOnce(older.promise)
      .mockReturnValueOnce(newer.promise);

    const wrapper = mountExplorer();
    const vm = wrapper.vm as {
      refreshStatus: () => Promise<void>;
      fileStates: Map<string, string>;
    };
    const second = vm.refreshStatus();

    newer.resolve({
      branch: 'main',
      clean: false,
      files: [{ path: 'a.rs', state: 'modified', staged: false }],
    });
    await second;
    await flushMicrotasks();

    older.reject(new Error('stale failure'));
    await flushMicrotasks();

    // Then l'échec périmé ne vide pas les états de la plus récente.
    expect(vm.fileStates.get('a.rs')).toBe('modified');

    wrapper.unmount();
  });
});

// ---------- Paragraphe « État git » : relevances du statut ----------

describe('Explorer.vue — relevances du statut git (paragraphe « État git »)', () => {
  let client: ReturnType<typeof makeClient>;

  beforeEach(() => {
    client = makeClient();
    mockGitStatus.mockResolvedValue({ branch: 'main', files: [], clean: true });
  });

  afterEach(() => {
    mockGitStatus.mockReset();
    mockGitStatus.mockResolvedValue({ branch: 'main', files: [], clean: true });
    vi.useRealTimers();
    document.body.innerHTML = '';
  });

  function mountExplorer() {
    return mount(Explorer, {
      global: {
        provide: {
          'sandbox-fs': ref(client),
          'sandbox-name': 'foo',
          'open-file': vi.fn(),
          'close-file': vi.fn(),
        } as Record<string, unknown>,
        components: { ElTree },
      },
      attachTo: document.body,
    });
  }

  it('relit le statut toutes les 5 s tant que le document est visible ; l\'intervalle est retiré au démontage', async () => {
    // Paragraphe « État git » : « Relu au montage, à chaque changement de
    // fs-version et de git-version […], et toutes les 5 s tant que le
    // document est visible ; l'intervalle est retiré au démontage. »
    vi.useFakeTimers();

    const wrapper = mountExplorer();
    await flushMicrotasks();

    // relu au montage
    const afterMount = mockGitStatus.mock.calls.length;
    expect(afterMount).toBeGreaterThan(0);

    vi.advanceTimersByTime(5000);
    await flushMicrotasks();
    expect(mockGitStatus.mock.calls.length).toBe(afterMount + 1);

    // pas encore 5 s après le dernier relèvement
    vi.advanceTimersByTime(4999);
    await flushMicrotasks();
    expect(mockGitStatus.mock.calls.length).toBe(afterMount + 1);

    // démonté : plus aucun relèvement
    wrapper.unmount();
    vi.advanceTimersByTime(30000);
    await flushMicrotasks();
    expect(mockGitStatus.mock.calls.length).toBe(afterMount + 1);
  });

  it('ne relit pas le statut par intervalle quand le document est masqué', async () => {
    vi.useFakeTimers();
    Object.defineProperty(document, 'visibilityState', {
      configurable: true,
      value: 'hidden',
    });

    try {
      const wrapper = mountExplorer();
      await flushMicrotasks();

      // le montage lit quand même — seule la relevance par intervalle est
      // conditionnée à la visibilité du document
      const afterMount = mockGitStatus.mock.calls.length;
      expect(afterMount).toBeGreaterThan(0);

      vi.advanceTimersByTime(30000);
      await flushMicrotasks();
      expect(mockGitStatus.mock.calls.length).toBe(afterMount);

      wrapper.unmount();
    } finally {
      Reflect.deleteProperty(document, 'visibilityState');
    }
  });
});

// ---------- Styles lus dans la source (Scenarios indentation_reduite,
// ---------- animation_rapide et rendu sans icône de dossier) ----------

describe('Explorer.vue — source ?raw : indentation, animations, sans racine', () => {
  describe('indentation_reduite', () => {
    it('indentation de 9 px par niveau (:indent="9")', () => {
      // Scenario indentation_reduite : l'indentation par niveau vaut 9 px.
      expect(explorerSource).toContain(':indent="9"');
    });

    it('le composant el-tree reçoit la prop indent valant 9 au montage', async () => {
      // Renfort du Scenario indentation_reduite : au-delà de la chaîne
      // `:indent="9"` lue dans la source, on vérifie que le composant
      // `el-tree` réellement monté reçoit la prop `indent` à 9.
      const wrapper = mount(Explorer, {
        global: {
          provide: {
            'sandbox-fs': ref(makeClient()),
            'sandbox-name': 'foo',
            'open-file': vi.fn(),
            'close-file': vi.fn(),
          } as Record<string, unknown>,
          components: { ElTree },
        },
        attachTo: document.body,
      });

      await flushMicrotasks();

      const tree = wrapper.findComponent(ElTree);
      expect(tree.exists()).toBe(true);
      expect(tree.props('indent')).toBe(9);
      wrapper.unmount();
    });
  });

  it('la flèche des dossiers occupe 16 px ; les fichiers ne réservent PAS de place vide de flèche (is-leaf masquée)', () => {
    // Scenarios fleche_a_la_place_de_l_icone_de_dossier et
    // « flèches et icônes dans la même colonne » : la flèche d'un dossier
    // occupe 16 px ; un fichier ne réserve pas de place vide devant son
    // icône — la flèche invisible `.is-leaf` rendue par element-plus est
    // masquée, c'est elle qui décalait l'icône.
    expect(explorerSource).toMatch(/\.el-tree-node__expand-icon[^{}]*\{[^}]*width:\s*16px/);
    expect(explorerSource).toMatch(/\.el-tree-node__expand-icon\.is-leaf[^{}]*\{[^}]*display:\s*none/);
  });

  describe('flèches et icônes dans la même colonne', () => {
    it('l\'icône d\'un fichier occupe la colonne de la flèche (16 px) — les noms commencent à la même abscisse', () => {
      // Scenario « flèches et icônes dans la même colonne » : la flèche du
      // dossier occupe la colonne de l'icône du fichier. La colonne fait
      // 16 px (largeur de la flèche) ; l'icône du fichier doit mesurer la
      // même largeur pour que les noms commencent à la même abscisse.
      expect(explorerSource).toMatch(/\.file-icon[^{}]*\{[^}]*width:\s*16px/);
    });

    it('le premier élément visible du label d\'un fichier est son icône, sans place vide de flèche devant', async () => {
      // Côté rendu : element-plus rend toujours la flèche (invisible,
      // `.is-leaf`) devant un fichier ; masquée par la feuille de style, la
      // colonne visible devant un nom de fichier est l'icône elle-même.
      const wrapper = mount(Explorer, {
        global: {
          provide: {
            'sandbox-fs': ref(makeClient()),
            'sandbox-name': 'foo',
            'open-file': vi.fn(),
            'close-file': vi.fn(),
          } as Record<string, unknown>,
          components: { ElTree },
        },
        attachTo: document.body,
      });

      await flushMicrotasks();
      await flushMicrotasks();

      const labels = wrapper.findAll('.label');
      const fileLabel = labels.find((l) => l.find('.file-icon').exists());
      expect(fileLabel).toBeDefined();
      // Premier élément du label d'un fichier : son icône (pas de place
      // vide de flèche avant).
      const firstChild = fileLabel!.element.firstElementChild;
      expect(firstChild).not.toBeNull();
      expect(firstChild!.classList.contains('file-icon')).toBe(true);
      wrapper.unmount();
    });
  });

  describe('tri de l\'explorateur', () => {
    it('parseEntries trie les dossiers d\'abord puis les fichiers, chacun par nom sans tenir compte de la casse', async () => {
      // Scenario « tri de l'explorateur » : dossiers d'abord puis fichiers,
      // chacun trié par nom sans tenir compte de la casse.
      const wrapper = mount(Explorer, {
        global: {
          provide: {
            'sandbox-fs': ref(makeClient()),
            'sandbox-name': 'foo',
            'open-file': vi.fn(),
            'close-file': vi.fn(),
          } as Record<string, unknown>,
          components: { ElTree },
        },
        attachTo: document.body,
      });
      await flushMicrotasks();

      const { parseEntries } = wrapper.vm as {
        parseEntries: (p: string, t: string) => { label: string; leaf: boolean }[];
      };
      const nodes = parseEntries('.', [
        'zebra.txt', 'app/', 'Alpha.md', 'Cargo.toml', 'beta/', 'apple.txt',
      ].join('\n'));

      expect(nodes.map((n) => n.label)).toEqual([
        'app', 'beta',            // dossiers d'abord, insensibles à la casse
        'Alpha.md', 'apple.txt', 'Cargo.toml', 'zebra.txt', // puis fichiers
      ]);
      wrapper.unmount();
    });

    it('l\'entrée nommée exactement ".git" (worktree) n\'est pas affichée ; ".github" et ".gitignore" le restent', async () => {
      // Scenario « tri de l'explorateur » : `.git` (fichier d'un worktree)
      // est exclu ; les noms qui commencent par `.git` restent.
      const wrapper = mount(Explorer, {
        global: {
          provide: {
            'sandbox-fs': ref(makeClient()),
            'sandbox-name': 'foo',
            'open-file': vi.fn(),
            'close-file': vi.fn(),
          } as Record<string, unknown>,
          components: { ElTree },
        },
        attachTo: document.body,
      });
      await flushMicrotasks();

      const { parseEntries } = wrapper.vm as {
        parseEntries: (p: string, t: string) => { label: string }[];
      };
      const nodes = parseEntries('.', [
        '.git', '.gitignore', '.github/', 'README.md',
      ].join('\n'));

      const labels = nodes.map((n) => n.label);
      expect(labels).not.toContain('.git');
      expect(labels).toContain('.gitignore');
      expect(labels).toContain('.github');
      expect(labels).toContain('README.md');
      wrapper.unmount();
    });

    it('le tri s\'applique à tous les niveaux (loadNode sur un sous-dossier)', async () => {
      // Scenario « tri de l'explorateur » : « à tous les niveaux » — le tri
      // passe par parseEntries, utilisé par loadNode à chaque niveau.
      const localClient = makeClient();
      localClient.request.mockImplementation(async (op: string, params: Record<string, unknown>) => {
        if (op === 'list' && params.path === '.') {
          return { ok: true, entries: 'README.md\nsrc/\n' };
        }
        if (op === 'list' && params.path === 'src') {
          return { ok: true, entries: 'zebra.py\njobs/\nAlpha.py\n.git\n' };
        }
        return { ok: false, error: 'unknown' };
      });

      const wrapper = mount(Explorer, {
        global: {
          provide: {
            'sandbox-fs': ref(localClient),
            'sandbox-name': 'foo',
            'open-file': vi.fn(),
            'close-file': vi.fn(),
          } as Record<string, unknown>,
          components: { ElTree },
        },
        attachTo: document.body,
      });
      await flushMicrotasks();

      const { loadNode } = wrapper.vm as {
        loadNode: (
          node: { data: unknown; level: number },
          resolve: (d: unknown[]) => void,
          reject: (e: Error) => void,
        ) => Promise<void>;
      };
      const resolve = vi.fn();
      await loadNode(
        { level: 1, data: { id: 'src', label: 'src', path: 'src', leaf: false, children: [] } },
        resolve,
        vi.fn(),
      );

      const children = resolve.mock.calls[0][0] as { label: string }[];
      expect(children.map((n) => n.label)).toEqual(['jobs', 'Alpha.py', 'zebra.py']);
      wrapper.unmount();
    });
  });

  describe('animation_rapide', () => {
    it('transitions de dépliage ≤ 80 ms et annulées sous prefers-reduced-motion', () => {
      // Scenario animation_rapide : transition de hauteur des enfants et
      // rotation de la flèche à 80 ms au plus, supprimées quand l'utilisateur
      // demande moins de mouvement.
      expect(explorerSource).toContain('transition-duration: 80ms !important');
      expect(explorerSource).toMatch(/\.el-tree-node__children[^{}]*\{[^}]*transition-duration:\s*80ms/);
      expect(explorerSource).toContain('transition: transform 80ms');
      expect(explorerSource).toMatch(/\.el-tree-node__expand-icon[^{}]*\{[^}]*transition:\s*transform 80ms/);
      expect(explorerSource).toContain('@media (prefers-reduced-motion: reduce)');
      expect(explorerSource).toMatch(/prefers-reduced-motion[^}]*\{[\s\S]*?transition:\s*none\s*!important/);
    });
  });

  it('plus de nœud racine ni d\'icône de dossier dans la source', () => {
    // Scenario pas_de_racine : rootNode/treeData et l'expansion forcée de
    // la racine disparaissent ; le rendu ne porte plus d'icône de dossier.
    expect(explorerSource).not.toContain('rootNode');
    expect(explorerSource).not.toContain('treeData');
    expect(explorerSource).not.toContain('default-expanded-keys');
    expect(explorerSource).not.toContain('folderIcon');
  });
});

// ---------- Menu contextuel de la zone vide (Scenario creation_a_la_racine,
// ---------- côté rendu : seul accès à la création à la racine) ----------

describe('Explorer.vue — menu contextuel de la zone vide', () => {
  let client: ReturnType<typeof makeClient>;

  beforeEach(() => {
    client = makeClient();
  });

  afterEach(() => {
    // Nettoyer le body après chaque test (les menus sont téléportés dedans).
    document.body.innerHTML = '';
    vi.restoreAllMocks();
  });

  /** Dispatche un `contextmenu` (bulles) sur `el`, ouvre le menu et rend
   *  les libellés des items `[role=menuitem]` visibles dans le document. */
  async function openMenu(el: Element): Promise<string[]> {
    const before = document.querySelectorAll('[role="menuitem"]').length;
    el.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
    await new Promise((r) => setTimeout(r, 0));
    const items = [...document.querySelectorAll('[role="menuitem"]')];
    return items.slice(before).map((n) => n.textContent ?? '');
  }

  it('le conteneur .explorer est enveloppé par le ContextMenu de la racine', () => {
    const wrapper = mount(Explorer, {
      global: {
        provide: {
          'sandbox-fs': ref(client),
          'sandbox-name': 'foo',
          'open-file': vi.fn(),
          'close-file': vi.fn(),
        } as Record<string, unknown>,
        components: { ElTree },
      },
      attachTo: document.body,
    });

    // Le trigger du ContextMenu enveloppe `.explorer` (zone vide comprise).
    expect(wrapper.find('.explorer').element.closest('.trigger')).not.toBeNull();
  });

  it('clic droit sur la zone vide : Nouveau fichier / Nouveau dossier à la racine', async () => {
    const wrapper = mount(Explorer, {
      global: {
        provide: {
          'sandbox-fs': ref(client),
          'sandbox-name': 'foo',
          'open-file': vi.fn(),
          'close-file': vi.fn(),
        } as Record<string, unknown>,
        components: { ElTree },
      },
      attachTo: document.body,
    });
    await flushMicrotasks();
    await flushMicrotasks();

    const labels = await openMenu(wrapper.find('.explorer').element);
    expect(labels.some((t) => t.includes('Nouveau fichier'))).toBe(true);
    expect(labels.some((t) => t.includes('Nouveau dossier'))).toBe(true);
    // Pas de Renommer/Supprimer/Copier : la racine ne les offre pas.
    expect(labels.some((t) => t.includes('Renommer'))).toBe(false);
    expect(labels.some((t) => t.includes('Supprimer'))).toBe(false);
    expect(labels.some((t) => t.includes('Copier'))).toBe(false);
  });

  describe('menus_par_type', () => {
    it('clic droit sur un nœud : seul le menu du nœud s\'ouvre, pas celui de la zone', async () => {
      // Scenario menus_par_type (Explorer.sdd) : le menu contextuel d'un
      // dossier porte ses entrées ; Priorité : le ContextMenu du nœud garde
      // la main — un clic droit sur un nœud ne déclenche PAS celui de la
      // zone vide (ContextMenu.vue ne stoppe pas la propagation ; reka-ui
      // ouvre le trigger le plus proche et pose preventDefault, que le
      // trigger de la zone voit en remontée).
      const wrapper = mount(Explorer, {
        global: {
          provide: {
            'sandbox-fs': ref(client),
            'sandbox-name': 'foo',
            'open-file': vi.fn(),
            'close-file': vi.fn(),
          } as Record<string, unknown>,
          components: { ElTree },
        },
        attachTo: document.body,
      });
      await flushMicrotasks();
      await flushMicrotasks();

      const nodes = wrapper.findAll('.el-tree-node[role="treeitem"]');
      const srcNode = nodes.find((n) => n.find('.label-text').text() === 'src');
      expect(srcNode).toBeDefined();

      const labels = await openMenu(srcNode!.find('.label-text').element);
      // Menu dossier 'src' : Nouveau fichier, Nouveau dossier, Copier le chemin
      // relatif, Copier le chemin absolu, Renommer, Supprimer — 6 items
      // (les 2 séparateurs ne sont pas des menuitem). Le menu de la zone
      // (2 items supplémentaires) ne doit PAS s'ouvrir.
      expect(labels).toHaveLength(6);
      expect(labels.some((t) => t.includes('Nouveau fichier'))).toBe(true);
      expect(labels.some((t) => t.includes('Renommer'))).toBe(true);
      expect(labels.some((t) => t.includes('Supprimer'))).toBe(true);
    });
  });
});

// Scenario: une marge entre le bord et l'arbre (jsdom ne met rien en page : la
// règle est lue dans la source).
describe('marge de l\'arbre', () => {
  it('le conteneur a 8 px à gauche', () => {
    expect(explorerSource).toMatch(/\.explorer \{[^}]*padding: 6px 0 6px 8px;/);
  });
});
