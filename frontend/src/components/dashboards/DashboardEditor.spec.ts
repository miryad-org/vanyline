import { mount } from '@vue/test-utils';
import { EditorView } from 'codemirror';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { DashboardView, Widget } from '@vanyline/protocol';
import DashboardEditor from './DashboardEditor.vue';

// Scenarios de DashboardEditor.sdd. Le mock imite le VRAI serveur (comme
// dashboardClient.spec.ts) : la CRUD de miryad-core sous /api/v1/dashboards, lignes
// {id, screen, kind, title, body}, et toute route inconnue rend une page HTML en 200.

type Responder = (method: string, url: string, init?: RequestInit) => Response | undefined;

function setupFetch(respond: Responder) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
    const method = (init?.method ?? 'GET').toUpperCase();
    const url = typeof input === 'string' ? input : String(input);
    const res = respond(method, url, init);
    if (res !== undefined) return res;
    return new Response('<!doctype html><html></html>', {
      status: 200,
      headers: { 'Content-Type': 'text/html' },
    });
  });
}

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

function widget(id: string): Widget {
  return { id, type: 'markdown', config: { text: `note ${id}` }, x: 0, y: 0, w: 6, h: 4 };
}

function view(fields: Partial<DashboardView> & { widgets: Widget[] }): DashboardView {
  return {
    id: null,
    screen: 'project/foo',
    kind: 'default',
    title: 'Tableau',
    layout: { columns: 12 },
    ...fields,
  };
}

/** Contenu courant de l'éditeur CodeMirror des widgets. */
function editorDoc(wrapper: ReturnType<typeof mount>): string {
  const host = wrapper.get('[data-test="widgets-editor"]').element;
  const cm = host.querySelector<HTMLElement>('.cm-editor');
  expect(cm, 'CodeMirror est monté').toBeTruthy();
  const view = EditorView.findFromDOM(cm as HTMLElement);
  expect(view).toBeTruthy();
  return view!.state.doc.toString();
}

function setEditorDoc(wrapper: ReturnType<typeof mount>, text: string): void {
  const host = wrapper.get('[data-test="widgets-editor"]').element;
  const view = EditorView.findFromDOM(host.querySelector<HTMLElement>('.cm-editor') as HTMLElement)!;
  view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: text } });
}

function setTitle(wrapper: ReturnType<typeof mount>, title: string): void {
  const input = wrapper.get<HTMLInputElement>('[data-test="editor-title"]');
  input.element.value = title;
  input.element.dispatchEvent(new Event('input', { bubbles: true }));
}

const settle = async (rounds = 6): Promise<void> => {
  for (let i = 0; i < rounds; i += 1) await new Promise((resolve) => setTimeout(resolve, 0));
};

afterEach(() => {
  vi.restoreAllMocks();
});

describe('DashboardEditor', () => {
  it('Scenario: enregistrer une définition valide — saveCustom est appelé et saved émis', async () => {
    const row = {
      id: 9,
      screen: 'project/foo',
      kind: 'custom',
      title: 'Nouveau titre',
      body: { layout: { columns: 12 }, widgets: [widget('w1')] },
    };
    const spy = setupFetch((method, url) => {
      if (method === 'POST' && url === '/api/v1/dashboards') return json(row, 201);
      return undefined;
    });

    const wrapper = mount(DashboardEditor, {
      props: { view: view({ widgets: [widget('w1')] }) },
    });
    setTitle(wrapper, 'Nouveau titre');
    await wrapper.get('[data-test="editor-save"]').trigger('click');
    await settle();

    const post = spy.mock.calls.find(
      ([url, init]) => String(url) === '/api/v1/dashboards' && (init?.method ?? 'GET') === 'POST',
    );
    expect(post, 'saveCustom crée la personnalisation').toBeTruthy();
    expect(JSON.parse(String(post![1]?.body))).toEqual({
      screen: 'project/foo',
      kind: 'custom',
      title: 'Nouveau titre',
      body: { layout: { columns: 12 }, widgets: [widget('w1')] },
    });
    const saved = wrapper.emitted('saved');
    expect(saved).toHaveLength(1);
    expect(saved![0]![0]).toMatchObject({ id: 9, title: 'Nouveau titre' });
  });

  it('un complémentaire s\'enregistre par update (PUT sur sa ligne)', async () => {
    const row = {
      id: 5,
      screen: 'project/foo',
      kind: 'complementary',
      title: 'Ops',
      body: { layout: { columns: 12 }, widgets: [widget('w1')] },
    };
    const spy = setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/dashboards/5') return json(row);
      if (method === 'PUT' && url === '/api/v1/dashboards/5') return json(row);
      return undefined;
    });

    const wrapper = mount(DashboardEditor, {
      props: { view: view({ id: 5, kind: 'complementary', title: 'Ops', widgets: [widget('w1')] }) },
    });
    await wrapper.get('[data-test="editor-save"]').trigger('click');
    await settle();

    const put = spy.mock.calls.find(
      ([url, init]) => String(url) === '/api/v1/dashboards/5' && (init?.method ?? 'GET') === 'PUT',
    );
    expect(put, 'update envoie la ligne complète (GET préalable de resource.update)').toBeTruthy();
    expect(wrapper.emitted('saved')).toHaveLength(1);
  });

  it('Scenario: définition refusée — le code et le message sont affichés, rien n\'est corrigé', async () => {
    setupFetch((method, url) => {
      if (method === 'POST' && url === '/api/v1/dashboards') {
        return json({ code: 'MRD-DASHBOARDS-001', message: 'tableau : 25 widgets (maximum 24)' }, 422);
      }
      return undefined;
    });

    const wrapper = mount(DashboardEditor, {
      props: { view: view({ title: 'Gardé', widgets: [widget('w1')] }) },
    });
    await wrapper.get('[data-test="editor-save"]').trigger('click');
    await settle();

    const error = wrapper.get('[data-test="editor-error"]');
    expect(error.text()).toContain('MRD-DASHBOARDS-001');
    expect(error.text()).toContain('tableau : 25 widgets (maximum 24)');
    // Rien n'est corrigé en silence : le titre et le JSON d'origine sont intacts.
    expect(wrapper.get<HTMLInputElement>('[data-test="editor-title"]').element.value).toBe('Gardé');
    expect(editorDoc(wrapper)).toContain('"w1"');
  });

  it('un doublon de personnalisation (409) est expliqué', async () => {
    setupFetch((method, url) => {
      if (method === 'POST' && url === '/api/v1/dashboards') {
        return new Response('MRD-REST-007: duplicate key value violates unique constraint', {
          status: 409,
          headers: { 'Content-Type': 'text/plain' },
        });
      }
      return undefined;
    });

    const wrapper = mount(DashboardEditor, {
      props: { view: view({ widgets: [widget('w1')] }) },
    });
    await wrapper.get('[data-test="editor-save"]').trigger('click');
    await settle();

    const error = wrapper.get('[data-test="editor-error"]');
    expect(error.text()).toContain('personnalisation');
    expect(error.text()).toContain('MRD-REST-007');
  });

  it('Scenario: JSON illisible — une erreur avant l\'envoi, aucune requête', async () => {
    const spy = setupFetch(() => undefined);

    const wrapper = mount(DashboardEditor, {
      props: { view: view({ widgets: [widget('w1')] }) },
    });
    setEditorDoc(wrapper, '[ {oops');
    await wrapper.get('[data-test="editor-save"]').trigger('click');
    await settle();

    expect(wrapper.get('[data-test="editor-error"]').text()).toContain('JSON');
    expect(
      spy.mock.calls.filter(([, init]) => (init?.method ?? 'GET') !== 'GET'),
      'aucune requête d\'écriture',
    ).toHaveLength(0);
  });

  it('le panneau d\'aide liste les types du registre et rappelle les bornes', () => {
    const wrapper = mount(DashboardEditor, {
      props: { view: view({ widgets: [] }) },
    });
    const help = wrapper.get('[data-test="editor-help"]');
    for (const type of ['markdown', 'chat', 'scripted', 'projects', 'code-health']) {
      expect(help.text()).toContain(type);
    }
    expect(help.text()).toContain('24');
    expect(help.text()).toContain('64 Kio');
    expect(help.text()).toContain('12 colonnes');
  });

  it('le contenu de config n\'est jamais exécuté : l\'éditeur ne rend que du texte', () => {
    const wrapper = mount(DashboardEditor, {
      props: {
        view: view({
          widgets: [{ id: 'x', type: 'scripted', config: { script: 'globalThis.__PWNED__ = 1' }, x: 0, y: 0, w: 6, h: 4 }],
        }),
      },
    });
    expect((globalThis as { __PWNED__?: unknown }).__PWNED__).toBeUndefined();
    expect(editorDoc(wrapper)).toContain('globalThis.__PWNED__ = 1');
  });
});

// Scenario « un tableau en cours d'édition se déclare » (DashboardEditor.sdd) : le
// déclarant `vanyline.unsavedInput` répond vrai jusqu'à l'enregistrement ou
// l'annulation, et il est retiré au démontage. Clé reprise de
// `frontend/src/uiActions.sdd`.
describe('DashboardEditor — saisie non enregistrée', () => {
  /** Port simulé : chaque déclaration ajoute une entrée, chaque retrait la retire. */
  function fauxPort() {
    const actifs = new Set<{ modifie: boolean }>();
    const port = vi.fn((estModifie: boolean) => {
      const entree = { modifie: estModifie };
      actifs.add(entree);
      return () => {
        actifs.delete(entree);
      };
    });
    return { port, actifs };
  }

  /** Au moins une entrée déclarée vraie ? */
  function declare(actifs: Set<{ modifie: boolean }>): boolean {
    for (const entree of actifs) if (entree.modifie) return true;
    return false;
  }

  it('Scenario: un tableau en cours d\'édition se déclare — champ modifié : vrai jusqu\'à l\'enregistrement ou l\'annulation, retiré au démontage', async () => {
    setupFetch((method, url) => {
      if (method === 'POST' && url === '/api/v1/dashboards') {
        return json(
          {
            id: 9,
            screen: 'project/foo',
            kind: 'custom',
            title: 'Nouveau titre',
            body: { layout: { columns: 12 }, widgets: [widget('w1')] },
          },
          201,
        );
      }
      return undefined;
    });
    const { port, actifs } = fauxPort();
    const wrapper = mount(DashboardEditor, {
      props: { view: view({ widgets: [widget('w1')] }) },
      global: { provide: { 'vanyline.unsavedInput': port } },
    });

    // Rien au montage : aucune saisie.
    expect(port).not.toHaveBeenCalled();

    // Titre modifié : le déclarant répond vrai.
    setTitle(wrapper, 'Nouveau titre');
    expect(port).toHaveBeenCalledWith(true);
    expect(declare(actifs)).toBe(true);

    // Widgets modifiés (éditeur CodeMirror) : toujours vrai (une seule déclaration).
    setEditorDoc(wrapper, '[]');
    expect(declare(actifs)).toBe(true);

    // Enregistrement réussi : retrait.
    await wrapper.get('[data-test="editor-save"]').trigger('click');
    await settle();
    expect(wrapper.emitted('saved')).toHaveLength(1);
    expect(declare(actifs)).toBe(false);

    // Nouvelle saisie puis annulation : retrait.
    setTitle(wrapper, 'Encore');
    expect(declare(actifs)).toBe(true);
    await wrapper.get('[data-test="editor-cancel"]').trigger('click');
    expect(declare(actifs)).toBe(false);

    // Saisie en cours au démontage : retrait.
    setEditorDoc(wrapper, '[{"id":"x","type":"markdown","config":{},"x":0,"y":0,"w":6,"h":4}]');
    expect(declare(actifs)).toBe(true);
    wrapper.unmount();
    expect(declare(actifs)).toBe(false);
  });

  it('Scenario: un tableau en cours d\'édition se déclare — port absent : l\'éditeur fonctionne sans déclaration', async () => {
    const wrapper = mount(DashboardEditor, {
      props: { view: view({ widgets: [widget('w1')] }) },
    });
    setTitle(wrapper, 'Sans port');
    setEditorDoc(wrapper, '[]');
    // La saisie se fait normalement, aucune erreur.
    expect(wrapper.get<HTMLInputElement>('[data-test="editor-title"]').element.value).toBe('Sans port');
    expect(editorDoc(wrapper)).toBe('[]');
  });
});