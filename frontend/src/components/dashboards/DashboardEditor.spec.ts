import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { mount } from '@vue/test-utils';
import { nextTick } from 'vue';
import { EditorView } from 'codemirror';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { DashboardView, Widget } from '@vanyline/protocol';
import DashboardEditor from './DashboardEditor.vue';
import DashboardGridEditor from './DashboardGridEditor.vue';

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

function tuile(id: string, champs: Partial<Widget> = {}): Widget {
  return { id, type: 'markdown', config: {}, x: 0, y: 0, w: 6, h: 2, ...champs };
}

/** Événement pointeur : `MouseEvent` porte `clientX`/`clientY` et déclenche les
 *  écouteurs `pointerdown`/`pointermove`/`pointerup` de la grille (jsdom n'a pas de
 *  constructeur `PointerEvent` fiable — même recette que `DashboardGridEditor.spec.ts`). */
function pointer(type: string, x: number, y: number): Event {
  return new MouseEvent(type, { bubbles: true, cancelable: true, clientX: x, clientY: y });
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

/** Ouvre le mode « Expert » (la grille est le mode par défaut) : l'éditeur JSON de
 *  CodeMirror apparaît. */
async function ouvrirExpert(wrapper: ReturnType<typeof mount>): Promise<void> {
  await wrapper.get('[data-test="editor-mode-expert"]').trigger('click');
  await settle();
}

/** Tente de revenir au mode grille depuis le mode « Expert ». */
async function versGrille(wrapper: ReturnType<typeof mount>): Promise<void> {
  await wrapper.get('[data-test="editor-mode-grille"]').trigger('click');
  await settle();
}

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
    // La grille est le mode par défaut : le JSON se lit en mode « Expert ».
    await ouvrirExpert(wrapper);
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
    // Le JSON des widgets vit en mode « Expert » (la grille est le mode par défaut).
    await ouvrirExpert(wrapper);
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

  // `Handles` de DashboardGridEditor.sdd « écran étroit » : l'aide de l'éditeur passe
  // elle aussi dessous (à 390 px rien n'est à côté de la grille ni ne la chevauche).
  // jsdom ne fait pas de mise en page : le mécanisme CSS (corps enroulable, seuil de
  // largeur de la grille) est vérifié à la source — comme le « écran étroit » de
  // DashboardGridEditor.spec.ts ; la vérification dans un vrai navigateur reste la
  // référence.
  it('Handles: écran étroit — le corps s\'enroule et la grille porte un seuil de largeur, l\'aide passe dessous', () => {
    const source = readFileSync(join(dirname(fileURLToPath(import.meta.url)), 'DashboardEditor.vue'), 'utf8');
    const corps = /\.dashboard-editor__body \{([^}]*)\}/.exec(source)?.[1] ?? '';
    expect(corps).toMatch(/flex-wrap: wrap;/);
    const grille = /\.dashboard-editor__grid \{([^}]*)\}/.exec(source)?.[1] ?? '';
    // La grille porte un seuil de largeur (`flex-basis`) : sous seuil + interligne +
    // aide, l'aide s'enroule sous la grille, qui garde toute la largeur de sa rangée.
    expect(grille).toMatch(/flex: 1 1 [1-9]\d*px;/);
  });

// Scenario « éditeur sur téléphone » (DashboardGridEditor.sdd) : à 390 × 740, la grille
// et l'aide sont l'une sous l'autre — le corps de l'éditeur DOIT DÉFILER, la grille
// garde une hauteur minimale (320 px au moins) sans être écrasée par l'aide ni le
// panneau, et en mode expert l'éditeur de code a lui aussi toute la largeur. jsdom ne
// fait pas de mise en page : le mécanisme CSS est vérifié à la source — comme le
// « écran étroit » ci-dessus ; la vérification dans un vrai navigateur reste la
// référence.
describe('DashboardEditor — éditeur sur téléphone', () => {
  const source = readFileSync(
    join(dirname(fileURLToPath(import.meta.url)), 'DashboardEditor.vue'),
    'utf8',
  );

  it("Scenario: éditeur sur téléphone — le corps de l'éditeur défile", () => {
    const corps = /\.dashboard-editor__body \{([^}]*)\}/.exec(source)?.[1] ?? '';
    // Le corps est défilant : sous la hauteur disponible, le contenu (grille + aide, ou
    // éditeur expert + aide) défile au lieu d'écraser la grille.
    expect(corps).toMatch(/overflow-y: (auto|scroll);/);
  });

  it("Scenario: éditeur sur téléphone — la grille garde une hauteur minimale (320 px au moins), jamais écrasée", () => {
    const grille = /\.dashboard-editor__grid \{([^}]*)\}/.exec(source)?.[1] ?? '';
    // La grille porte une hauteur minimale explicite d'au moins 320 px : ni l'aide (ni
    // le panneau de configuration) ne l'écrase à 390 × 740.
    const minimum = /min-height: (\d+)px;/.exec(grille);
    expect(minimum, 'la grille porte un min-height explicite').toBeTruthy();
    expect(Number(minimum![1])).toBeGreaterThanOrEqual(320);
    // Pas de `min-height: 0` : c'est lui qui laissait la grille s'écraser.
    expect(grille).not.toMatch(/min-height: 0;/);
  });

  it("Scenario: éditeur sur téléphone — en mode expert l'éditeur de code a toute la largeur", () => {
    const cm = /\.dashboard-editor__cm \{([^}]*)\}/.exec(source)?.[1] ?? '';
    // Même seuil de largeur que la grille (`flex-basis`) : sous seuil + interligne +
    // aide (260 px), l'aide passe dessous et l'éditeur de code garde toute la largeur.
    expect(cm).toMatch(/flex: 1 1 [1-9]\d*px;/);
  });
});

  it('le contenu de config n\'est jamais exécuté : l\'éditeur ne rend que du texte', async () => {
    const wrapper = mount(DashboardEditor, {
      props: {
        view: view({
          widgets: [{ id: 'x', type: 'scripted', config: { script: 'globalThis.__PWNED__ = 1' }, x: 0, y: 0, w: 6, h: 4 }],
        }),
      },
    });
    expect((globalThis as { __PWNED__?: unknown }).__PWNED__).toBeUndefined();
    // Le JSON se lit en mode « Expert » ; le script n'y est que du texte.
    await ouvrirExpert(wrapper);
    expect(editorDoc(wrapper)).toContain('globalThis.__PWNED__ = 1');
  });
});

// Tâche « grille par défaut et mode « Expert » » (DashboardEditor.sdd) : la grille est
// le mode par défaut, le JSON des widgets reste disponible en mode « Expert » ; la
// bascule garde la même définition (`Handles`) : la grille écrit le JSON, le JSON relu
// alimente la grille.
describe('DashboardEditor — grille par défaut et mode « Expert »', () => {
  it('Scenario: passer d\'un mode à l\'autre — déplacer une tuile puis passer en mode expert : le JSON porte la nouvelle place', async () => {
    const a = tuile('a', { x: 0, y: 0, w: 6, h: 2 });
    const b = tuile('b', { x: 6, y: 0, w: 6, h: 2 });
    const wrapper = mount(DashboardEditor, {
      props: { view: view({ widgets: [a, b] }) },
    });

    // Le tableau est ouvert sur la grille : c'est le mode par défaut, l'éditeur JSON
    // n'est pas rendu.
    expect(wrapper.find('[data-test="dashboard-grid-editor"]').exists()).toBe(true);
    expect(wrapper.find('[data-test="widgets-editor"]').exists()).toBe(false);

    // On déplace une tuile : glisser l'en-tête de `a` de 6 colonnes à droite
    // (1200 px / 12 = 100 px par colonne).
    const surface = wrapper.get('[data-test="grid-surface"]').element;
    Object.defineProperty(surface, 'clientWidth', { value: 1200, configurable: true });
    const head = wrapper.get('[data-test="grid-tile"][data-widget-id="a"] [data-test="grid-tile-head"]');
    head.element.dispatchEvent(pointer('pointerdown', 100, 50));
    window.dispatchEvent(pointer('pointermove', 700, 50));
    window.dispatchEvent(pointer('pointerup', 700, 50));
    await nextTick();

    // Puis on passe en mode expert.
    await ouvrirExpert(wrapper);

    // Le JSON porte la nouvelle place : `a` à x 6, `b` descendue sous elle (y 2).
    const def = JSON.parse(editorDoc(wrapper)) as Widget[];
    expect(def).toEqual([
      { ...a, x: 6, y: 0 },
      { ...b, x: 6, y: 2 },
    ]);
  });

  it('Scenario: passer d\'un mode à l\'autre — un JSON illisible retient en mode expert, texte intact', async () => {
    const wrapper = mount(DashboardEditor, {
      props: { view: view({ widgets: [tuile('a')] }) },
    });
    await ouvrirExpert(wrapper);
    setEditorDoc(wrapper, '[ {oops');

    // On tente de revenir à la grille avec un JSON illisible.
    await versGrille(wrapper);

    // Le mode expert est retenu : la grille n'est pas rendue, la raison est affichée,
    // le texte est intact.
    expect(wrapper.find('[data-test="dashboard-grid-editor"]').exists()).toBe(false);
    expect(wrapper.find('[data-test="widgets-editor"]').exists()).toBe(true);
    expect(wrapper.get('[data-test="editor-error"]').text()).toContain('JSON');
    expect(editorDoc(wrapper)).toBe('[ {oops');
  });

  it('Scenario: passer d\'un mode à l\'autre — un JSON qui n\'est pas un tableau de widgets retient aussi en mode expert', async () => {
    const wrapper = mount(DashboardEditor, {
      props: { view: view({ widgets: [tuile('a')] }) },
    });
    await ouvrirExpert(wrapper);
    const texte = JSON.stringify({ id: 'a', type: 'markdown', config: {}, x: 0, y: 0, w: 6, h: 2 });
    setEditorDoc(wrapper, texte);

    await versGrille(wrapper);

    expect(wrapper.find('[data-test="dashboard-grid-editor"]').exists()).toBe(false);
    expect(wrapper.get('[data-test="editor-error"]').text()).toContain('tableau');
    expect(editorDoc(wrapper)).toBe(texte);
  });

  it('Scenario: passer d\'un mode à l\'autre — le JSON relu alimente la grille', async () => {
    const a = tuile('a', { x: 0, y: 0, w: 6, h: 2 });
    const wrapper = mount(DashboardEditor, {
      props: { view: view({ widgets: [a] }) },
    });
    await ouvrirExpert(wrapper);
    // On édite le JSON en mode expert, puis on revient à la grille.
    setEditorDoc(wrapper, JSON.stringify([{ ...a, x: 3, y: 1 }], null, 2));
    await versGrille(wrapper);

    // La grille porte la définition relue : la tuile `a` à x 3, y 1.
    expect(wrapper.find('[data-test="dashboard-grid-editor"]').exists()).toBe(true);
    const tile = wrapper.get('[data-test="grid-tile"][data-widget-id="a"]').element as HTMLElement;
    expect(tile.style.gridColumn).toBe('4 / span 6');
    expect(tile.style.gridRow).toBe('2 / span 2');
  });
});

// Scenario « pas un tableau de widgets » (DashboardEditor.sdd) : en mode expert,
// `[null]`, `[{}]`, un `"x":"1"` ou deux `id` identiques ne sont pas un tableau de
// widgets (`Handles` : un widget est un objet avec `id` chaîne non vide et unique,
// `type` chaîne et `x`, `y`, `w`, `h` entiers dans les bornes de la grille) ; on ne
// quitte pas le mode expert, le texte est intact, la raison est affichée.
describe('DashboardEditor — pas un tableau de widgets', () => {
  const casInvalides: Array<{ nom: string; texte: string }> = [
    { nom: '`[null]`', texte: '[null]' },
    { nom: '`[{}]`', texte: '[{}]' },
    { nom: 'un `\"x\":\"1\"`', texte: '"x":"1"' },
    {
      nom: 'deux `id` identiques',
      texte: JSON.stringify([tuile('doublon'), tuile('doublon', { x: 6 })]),
    },
  ];

  it.each(casInvalides)(
    'Scenario: pas un tableau de widgets — $nom : le mode expert est gardé, le texte intact, la raison affichée',
    async ({ texte }) => {
      const wrapper = mount(DashboardEditor, {
        props: { view: view({ widgets: [tuile('a')] }) },
      });
      await ouvrirExpert(wrapper);
      setEditorDoc(wrapper, texte);

      // On demande la grille.
      await versGrille(wrapper);

      // Le mode expert est gardé : la grille n'est pas rendue, l'éditeur JSON l'est.
      expect(wrapper.find('[data-test="dashboard-grid-editor"]').exists()).toBe(false);
      expect(wrapper.find('[data-test="widgets-editor"]').exists()).toBe(true);
      // La raison est affichée (elle décrit la forme attendue des widgets).
      const erreur = wrapper.get('[data-test="editor-error"]');
      expect(erreur.text().trim()).not.toBe('');
      expect(erreur.text()).toContain('widget');
      // Le texte est intact : rien n'est perdu ni corrigé en silence.
      expect(editorDoc(wrapper)).toBe(texte);
    },
  );

  it('Scenario: pas un tableau de widgets — un tableau de widgets valides passe', async () => {
    const wrapper = mount(DashboardEditor, {
      props: { view: view({ widgets: [tuile('a')] }) },
    });
    await ouvrirExpert(wrapper);
    const valides = [tuile('a', { x: 0, y: 0, w: 6, h: 2 }), tuile('b', { x: 6, y: 0, w: 6, h: 2 })];
    const texte = JSON.stringify(valides, null, 2);
    setEditorDoc(wrapper, texte);

    await versGrille(wrapper);

    // Définition valide : la grille reprend la définition relue, aucune erreur.
    expect(wrapper.find('[data-test="dashboard-grid-editor"]').exists()).toBe(true);
    expect(wrapper.find('[data-test="editor-error"]').exists()).toBe(false);
    expect(wrapper.findAll('[data-test="grid-tile"]')).toHaveLength(2);
  });
});

// Scenario « un tableau en cours d'édition se déclare » (DashboardEditor.sdd) : le
// déclarant `vanyline.unsavedInput` répond vrai jusqu'à l'enregistrement ou
// l'annulation, et il est retiré au démontage. Clé reprise de
// `frontend/src/uiActions.sdd`.
describe('DashboardEditor — saisie non enregistrée', () => {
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

    // Rien au montage : aucune saisie (la grille est le mode par défaut).
    expect(port).not.toHaveBeenCalled();

    // Titre modifié : le déclarant répond vrai.
    setTitle(wrapper, 'Nouveau titre');
    expect(port).toHaveBeenCalledWith(true);
    expect(declare(actifs)).toBe(true);

    // Widgets modifiés (éditeur JSON du mode « Expert ») : toujours vrai (une seule déclaration).
    await ouvrirExpert(wrapper);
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
    await ouvrirExpert(wrapper);
    setEditorDoc(wrapper, '[]');
    // La saisie se fait normalement, aucune erreur.
    expect(wrapper.get<HTMLInputElement>('[data-test="editor-title"]').element.value).toBe('Sans port');
    expect(editorDoc(wrapper)).toBe('[]');
  });

  it('Scenario: un tableau en cours d\'édition se déclare — un geste sur la grille (mode par défaut) déclare', async () => {
    setupFetch(() => undefined);
    const { port, actifs } = fauxPort();
    const wrapper = mount(DashboardEditor, {
      props: { view: view({ widgets: [tuile('a'), tuile('b', { x: 6 })] }) },
      global: { provide: { 'vanyline.unsavedInput': port } },
    });

    // La grille est la surface d'édition par défaut : déplacer une tuile est une saisie.
    const surface = wrapper.get('[data-test="grid-surface"]').element;
    Object.defineProperty(surface, 'clientWidth', { value: 1200, configurable: true });
    const head = wrapper.get('[data-test="grid-tile"][data-widget-id="a"] [data-test="grid-tile-head"]');
    head.element.dispatchEvent(pointer('pointerdown', 100, 50));
    window.dispatchEvent(pointer('pointermove', 200, 50));
    window.dispatchEvent(pointer('pointerup', 200, 50));
    await nextTick();

    expect(port).toHaveBeenCalledWith(true);
    expect(declare(actifs)).toBe(true);
  });
});

// Scenario « configuration illisible » (DashboardGridEditor.sdd) et la ligne du
// brouillon dans `Handles` : un brouillon de configuration illisible est une saisie
// non enregistrée (prop d'émission `invalid(boolean)` vers `DashboardEditor`), reste
// attaché à sa tuile quand on en change, et empêche d'enregistrer ou de passer en
// expert — les deux actions sont refusées avec la raison.
describe('DashboardEditor — brouillon de configuration illisible', () => {
  it('Scenario: configuration illisible — le brouillon reste attaché à sa tuile, le mode expert et l\'enregistrement sont refusés avec la raison, la saisie est déclarée', async () => {
    const spy = setupFetch(() => undefined);
    const { port, actifs } = fauxPort();
    const wrapper = mount(DashboardEditor, {
      props: { view: view({ widgets: [tuile('a'), tuile('b', { x: 6 })] }) },
      global: { provide: { 'vanyline.unsavedInput': port } },
    });
    const surface = wrapper.get('[data-test="grid-surface"]').element;
    Object.defineProperty(surface, 'clientWidth', { value: 1200, configurable: true });

    // Une tuile dont le JSON de configuration est illisible : sélection de la tuile,
    // puis saisie d'un JSON illisible dans le champ de configuration (brouillon).
    wrapper
      .get('[data-test="grid-tile"][data-widget-id="a"]')
      .element.dispatchEvent(pointer('pointerdown', 100, 100));
    await nextTick();
    const zone = wrapper.get('[data-test="grid-config"]').element as HTMLTextAreaElement;
    zone.value = '{ pas du JSON';
    zone.dispatchEvent(new Event('input'));
    await nextTick();

    // La saisie est déclarée non enregistrée (le déclarant répond vrai).
    expect(port).toHaveBeenCalledWith(true);
    expect(declare(actifs)).toBe(true);

    // On sélectionne une autre tuile puis revient : le brouillon est toujours là.
    wrapper
      .get('[data-test="grid-tile"][data-widget-id="b"]')
      .element.dispatchEvent(pointer('pointerdown', 700, 100));
    await nextTick();
    wrapper
      .get('[data-test="grid-tile"][data-widget-id="a"]')
      .element.dispatchEvent(pointer('pointerdown', 100, 100));
    await nextTick();
    expect((wrapper.get('[data-test="grid-config"]').element as HTMLTextAreaElement).value).toBe(
      '{ pas du JSON',
    );

    // On demande le mode expert : refusé avec la raison, on reste en grille.
    await wrapper.get('[data-test="editor-mode-expert"]').trigger('click');
    await settle();
    expect(wrapper.find('[data-test="dashboard-grid-editor"]').exists()).toBe(true);
    expect(wrapper.find('[data-test="widgets-editor"]').exists()).toBe(false);
    expect(wrapper.get('[data-test="editor-error"]').text()).toContain('illisible');

    // On demande l'enregistrement : refusé avec la raison, aucune requête d'écriture.
    await wrapper.get('[data-test="editor-save"]').trigger('click');
    await settle();
    expect(wrapper.get('[data-test="editor-error"]').text()).toContain('illisible');
    expect(
      spy.mock.calls.filter(([, init]) => (init?.method ?? 'GET') !== 'GET'),
      'aucune requête d\'écriture',
    ).toHaveLength(0);
    expect(wrapper.emitted('saved')).toBeUndefined();
  });

  it('le brouillon résolu (JSON relu) débloque le passage en mode expert', async () => {
    const wrapper = mount(DashboardEditor, {
      props: { view: view({ widgets: [tuile('a')] }) },
    });
    wrapper
      .get('[data-test="grid-tile"][data-widget-id="a"]')
      .element.dispatchEvent(pointer('pointerdown', 100, 100));
    await nextTick();
    const zone = wrapper.get('[data-test="grid-config"]').element as HTMLTextAreaElement;
    zone.value = '{ pas du JSON';
    zone.dispatchEvent(new Event('input'));
    await nextTick();
    // Tant que le brouillon est illisible : le mode expert est refusé.
    await wrapper.get('[data-test="editor-mode-expert"]').trigger('click');
    await settle();
    expect(wrapper.find('[data-test="widgets-editor"]').exists()).toBe(false);
    // JSON relu : le brouillon est résolu, le passage en mode expert passe, la raison
    // de refus n'est plus affichée.
    zone.value = '{"titre":"C"}';
    zone.dispatchEvent(new Event('input'));
    await nextTick();
    await wrapper.get('[data-test="editor-mode-expert"]').trigger('click');
    await settle();
    expect(wrapper.find('[data-test="widgets-editor"]').exists()).toBe(true);
    expect(wrapper.find('[data-test="editor-error"]').exists()).toBe(false);
    const def = JSON.parse(editorDoc(wrapper)) as Widget[];
    expect(def[0]).toMatchObject({ id: 'a', config: { titre: 'C' } });
  });
});

// Tâche « ajout par glisser depuis l'aide » (DashboardGridEditor.sdd, `Handles` et
// Scenario « glisser un type sur la grille ») : le parent déclare le type glissé à la
// grille (prop `glisse`) au `pointerdown` sur une entrée de la liste d'aide, et vide le
// type à la fin du geste (`glisse-fin`) — un nouveau glisser est alors possible. La
// mécanique du geste elle-même (aperçu, ajout à la case visée, bornes) appartient aux
// tests de `DashboardGridEditor.spec.ts` ; ici on verrouille le câblage parent.
describe("DashboardEditor — ajout par glisser depuis l'aide", () => {
  /** L'entrée de la liste d'aide pour `type` (contenu du `<code>`). */
  function entreeAide(wrapper: ReturnType<typeof mount>, type: string): HTMLElement {
    const items = wrapper.findAll('[data-test="editor-help"] li');
    const item = items.find((li) => li.get('code').text() === type);
    expect(item, `le type ${type} est listé dans l'aide`).toBeTruthy();
    return item!.element as HTMLElement;
  }

  /** La place de la grille, stubée : 1200 px de large → 100 px par colonne (comme les
   *  gestes existants) et une emprise couvrant la surface (jsdom ne fait pas de mise en
   *  page — le geste lit `clientWidth` et `getBoundingClientRect`). */
  function avecPlaceGrille(wrapper: ReturnType<typeof mount>): void {
    const surface = wrapper.get('[data-test="grid-surface"]').element;
    Object.defineProperty(surface, 'clientWidth', { value: 1200, configurable: true });
    Object.defineProperty(surface, 'getBoundingClientRect', {
      value: () => ({
        left: 0,
        top: 0,
        right: 1200,
        bottom: 9999,
        width: 1200,
        height: 9999,
        x: 0,
        y: 0,
        toJSON: () => ({}),
      }),
      configurable: true,
    });
  }

  it("Scenario: glisser un type sur la grille — le pointerdown sur un type de l'aide le déclare à la grille ; glisse-fin le vide", async () => {
    setupFetch(() => undefined);
    const a = tuile('a', { x: 0, y: 0, w: 6, h: 2 });
    const wrapper = mount(DashboardEditor, {
      props: { view: view({ widgets: [a] }) },
    });
    avecPlaceGrille(wrapper);
    const grille = wrapper.findComponent(DashboardGridEditor);
    expect(grille.exists(), 'la grille est rendue (mode par défaut)').toBe(true);

    // Rien n'est glissé au montage.
    expect(grille.props('glisse')).toBeNull();

    // Pointerdown sur le type « pie » de la liste d'aide : la grille reçoit le type
    // glissé.
    entreeAide(wrapper, 'pie').dispatchEvent(pointer('pointerdown', 0, 0));
    await nextTick();
    expect(grille.props('glisse')).toBe('pie');

    // Glisser jusqu'à la tuile `a` (case 0,0), puis lâcher : le widget neuf prend la
    // place, l'ancien descend, le geste est annoncé terminé.
    window.dispatchEvent(pointer('pointermove', 50, 50));
    await nextTick();
    window.dispatchEvent(pointer('pointerup', 50, 50));
    await nextTick();

    // Le parent a vidé le type glissé (`glisse-fin`) : un nouveau glisser est possible.
    expect(grille.props('glisse')).toBeNull();
    // Le report est appliqué : la tuile neuve est dans la définition en cours d'édition.
    const emits = grille.emitted('update:widgets');
    expect(emits).toHaveLength(1);
    const applique = emits![0]![0] as Widget[];
    expect(applique).toHaveLength(2);
    expect(applique[1]).toMatchObject({ type: 'pie', x: 0, y: 0, w: 6, h: 2, config: {} });
    expect(applique[0]).toMatchObject({ id: 'a', y: 2 });
    // La grille rend la tuile neuve.
    expect(wrapper.findAll('[data-test="grid-tile"]')).toHaveLength(2);
  });

  it('non-régression : le menu « Type » et le bouton « Ajouter » restent — l\'ajout au bouton fonctionne après un glisser', async () => {
    setupFetch(() => undefined);
    const a = tuile('a', { x: 0, y: 0, w: 6, h: 2 });
    const wrapper = mount(DashboardEditor, {
      props: { view: view({ widgets: [a] }) },
    });
    avecPlaceGrille(wrapper);
    const grille = wrapper.findComponent(DashboardGridEditor);

    // Un glisser complet depuis l'aide.
    entreeAide(wrapper, 'pie').dispatchEvent(pointer('pointerdown', 0, 0));
    await nextTick();
    window.dispatchEvent(pointer('pointermove', 50, 50));
    await nextTick();
    window.dispatchEvent(pointer('pointerup', 50, 50));
    await nextTick();
    expect(grille.props('glisse')).toBeNull();

    // Le menu « Type » et le bouton « Ajouter » sont toujours là et fonctionnent.
    const choix = wrapper.get('[data-test="grid-add-type"]');
    expect((choix.element as HTMLSelectElement).options.length).toBeGreaterThan(0);
    await wrapper.get('[data-test="grid-add"]').trigger('click');
    const emits = grille.emitted('update:widgets');
    expect(emits).toHaveLength(2);
    expect(emits![1]![0]).toHaveLength(3);
  });

  // Tâche ouverte (DashboardGridEditor.sdd) : glisser un type depuis l'aide ne
  // sélectionne aucun texte — `user-select: none` sur les entrées glissables de la
  // liste d'aide, dans `DashboardEditor.vue` (`Handles` : « Le geste ne sélectionne
  // aucun texte de la page », même motif que la poignée de tuile `.dge__head`).
  // jsdom ne fait pas de mise en page et n'applique pas les styles scopés : le
  // mécanisme CSS est vérifié à la source — comme « écran étroit » ci-dessus ; la
  // vérification dans un vrai navigateur reste la référence.
  it("Tâche: glisser un type depuis l'aide ne sélectionne aucun texte — user-select: none sur les entrées de la liste", () => {
    setupFetch(() => undefined);
    const wrapper = mount(DashboardEditor, {
      props: { view: view({ widgets: [] }) },
    });
    // Le sélecteur CSS cible bien les entrées rendues : le panneau d'aide porte la
    // classe visée et chaque type du registre est un `<li>` de cette liste.
    const aide = wrapper.get('[data-test="editor-help"]');
    expect(aide.classes(), 'le panneau d\'aide porte la classe visée par la règle').toContain(
      'dashboard-editor__help',
    );
    expect(wrapper.findAll('[data-test="editor-help"] li').length).toBeGreaterThan(0);

    const source = readFileSync(join(dirname(fileURLToPath(import.meta.url)), 'DashboardEditor.vue'), 'utf8');
    const entrees = /\.dashboard-editor__help li \{([^}]*)\}/.exec(source)?.[1] ?? '';
    expect(entrees, 'les entrées glissables de la liste portent une règle CSS').not.toBe('');
    expect(entrees, 'aucun texte de la page n\'est sélectionné pendant le glisser').toMatch(/user-select: none;/);
  });
});