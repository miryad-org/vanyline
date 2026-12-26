/**
 * Tests de la barre d'onglets des documents de l'IDE
 * (spec `ide.sdd`, sections « CENTRE », « Accessibilité des onglets »,
 * « Marque de modification », Scenario `clic_droit_sur_un_onglet_editeur`).
 */
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { mount } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import IdeTabs, { docPanelId } from './IdeTabs.vue';
import type { IdeDocument } from './ideDocuments';

const SOURCE = readFileSync(
  join(dirname(fileURLToPath(import.meta.url)), 'IdeTabs.vue'),
  'utf8',
);

function editorDoc(path: string): IdeDocument {
  const base = path.slice(path.lastIndexOf('/') + 1);
  return { id: `editor:${path}`, kind: 'editor', path, title: base, group: 'left' };
}

function diffDoc(path: string): IdeDocument {
  const base = path.slice(path.lastIndexOf('/') + 1);
  return { id: `diff:${path}`, kind: 'diff', path, title: `Diff · ${base}`, group: 'left' };
}

const DOCS: IdeDocument[] = [
  editorDoc('src/main.rs'),
  diffDoc('src/lib.rs'),
  editorDoc('Cargo.toml'),
];

function mountTabs(overrides: Record<string, unknown> = {}) {
  return mount(IdeTabs, {
    // Attaché au document : jsdom ne déplace `activeElement` que pour un
    // élément focusable rattaché (tests du clavier).
    attachTo: document.body,
    props: {
      documents: DOCS,
      activeId: 'editor:src/main.rs',
      dirty: {} as Record<string, boolean>,
      group: 'left' as const,
      ...overrides,
    },
  });
}

/** Ouvre le menu contextuel d'un onglet (contextmenu sur l'onglet) et retourne
 *  les items du menu (le portal de reka-ui téléporte dans `document.body`). */
async function openMenuOf(wrapper: ReturnType<typeof mount>, docId: string) {
  const tab = wrapper.find(`[data-doc-id="${docId}"]`);
  expect(tab.exists()).toBe(true);
  tab.element.dispatchEvent(
    new MouseEvent('contextmenu', { bubbles: true, cancelable: true }),
  );
  await wrapper.vm.$nextTick();
  await new Promise((r) => setTimeout(r, 0));
  return [...document.querySelectorAll('[role="menuitem"]')];
}

/** Presse une touche (keydown bubbling — le handler vit sur la tablist). */
function pressKey(el: Element, key: string): void {
  el.dispatchEvent(
    new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }),
  );
}

describe('IdeTabs', () => {
  afterEach(() => {
    document.body.innerHTML = '';
    vi.restoreAllMocks();
  });

  it('rend une barre d\'onglets tablist avec un onglet par document (Scenario ouvrir_un_fichier)', () => {
    const wrapper = mountTabs();
    const tablist = wrapper.find('[role="tablist"]');
    expect(tablist.exists()).toBe(true);
    expect(tablist.attributes('aria-label')).toBe('Documents ouverts');
    const tabs = wrapper.findAll('[role="tab"]');
    expect(tabs).toHaveLength(3);
    expect(tabs.map((t) => t.attributes('data-doc-id'))).toEqual([
      'editor:src/main.rs',
      'diff:src/lib.rs',
      'editor:Cargo.toml',
    ]);
    expect(tabs[0].text()).toContain('main.rs');
    expect(tabs[2].text()).toContain('Cargo.toml');
  });

  it('aria-selected seulement sur l\'onglet actif', () => {
    const wrapper = mountTabs({ activeId: 'diff:src/lib.rs' });
    const tabs = wrapper.findAll('[role="tab"]');
    expect(tabs[0].attributes('aria-selected')).toBe('false');
    expect(tabs[1].attributes('aria-selected')).toBe('true');
    expect(tabs[2].attributes('aria-selected')).toBe('false');
  });

  it('clic gauche sur un onglet émet activate(id)', async () => {
    const wrapper = mountTabs();
    const tab = wrapper.find('[data-doc-id="editor:Cargo.toml"]');
    await tab.trigger('click');
    expect(wrapper.emitted('activate')).toEqual([['editor:Cargo.toml']]);
    expect(wrapper.emitted('close')).toBeUndefined();
  });

  it('clic du milieu sur un onglet émet close(id) sans activate', async () => {
    const wrapper = mountTabs();
    const tab = wrapper.find('[data-doc-id="editor:Cargo.toml"]');
    tab.element.dispatchEvent(
      new MouseEvent('click', { button: 1, bubbles: true, cancelable: true }),
    );
    await wrapper.vm.$nextTick();
    expect(wrapper.emitted('close')).toEqual([['editor:Cargo.toml']]);
    expect(wrapper.emitted('activate')).toBeUndefined();
  });

  it('clic sur le bouton de fermeture émet close(id) sans activer (stopPropagation)', async () => {
    const wrapper = mountTabs({ activeId: null });
    const tab = wrapper.find('[data-doc-id="editor:src/main.rs"]');
    // Le ✕ n'est visible qu'au survol d'un onglet inactif.
    await tab.trigger('mouseenter');
    const close = tab.find('button[aria-label="Fermer main.rs"]');
    expect(close.exists()).toBe(true);
    await close.trigger('click');
    expect(wrapper.emitted('close')).toEqual([['editor:src/main.rs']]);
    expect(wrapper.emitted('activate')).toBeUndefined();
  });

  it('point de modification sur l\'onglet modifié non survolé ; ✕ sur l\'onglet actif', () => {
    const wrapper = mountTabs({
      dirty: { 'editor:Cargo.toml': true },
      activeId: 'editor:src/main.rs',
    });
    const dirtyTab = wrapper.find('[data-doc-id="editor:Cargo.toml"]');
    expect(dirtyTab.find('.dirty-dot').exists()).toBe(true);
    expect(dirtyTab.text()).toContain('●');
    // L'onglet actif montre le bouton de fermeture même sans survol.
    const activeTab = wrapper.find('[data-doc-id="editor:src/main.rs"]');
    expect(activeTab.find('button[aria-label="Fermer main.rs"]').exists()).toBe(true);
  });

  it('au survol d\'un onglet modifié, le ✕ remplace le point de modification', async () => {
    const wrapper = mountTabs({
      dirty: { 'editor:Cargo.toml': true },
      activeId: null,
    });
    const dirtyTab = wrapper.find('[data-doc-id="editor:Cargo.toml"]');
    await dirtyTab.trigger('mouseenter');
    expect(dirtyTab.find('button[aria-label="Fermer Cargo.toml"]').exists()).toBe(true);
    expect(dirtyTab.find('.dirty-dot').exists()).toBe(false);
  });

  it('menu contextuel d\'un onglet editor : Fermer, Fermer les autres, Fermer tout, séparateur, Copier le chemin (Scenario clic_droit_sur_un_onglet_editeur)', async () => {
    const wrapper = mountTabs();
    const items = await openMenuOf(wrapper, 'editor:src/main.rs');
    const labels = items.map((el) => el.textContent ?? '');
    expect(labels.some((l) => l.includes('Fermer'))).toBe(true);
    expect(labels.some((l) => l.includes('Fermer les autres'))).toBe(true);
    expect(labels.some((l) => l.includes('Fermer tout'))).toBe(true);
    expect(labels.some((l) => l.includes('Copier le chemin'))).toBe(true);
    expect(document.querySelector('[role="separator"]')).toBeTruthy();
  });

  it('« Copier le chemin » écrit le chemin sans le préfixe editor: dans le presse-papiers', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText },
      configurable: true,
    });
    const wrapper = mountTabs();
    const items = await openMenuOf(wrapper, 'editor:src/main.rs');
    const item = items.find((el) => el.textContent?.includes('Copier le chemin'));
    expect(item).toBeTruthy();
    item!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    await wrapper.vm.$nextTick();
    await new Promise((r) => setTimeout(r, 0));
    expect(writeText).toHaveBeenCalledWith('src/main.rs');
  });

  it('pas de « Copier le chemin » sur un onglet de diff', async () => {
    const wrapper = mountTabs();
    const items = await openMenuOf(wrapper, 'diff:src/lib.rs');
    const labels = items.map((el) => el.textContent ?? '');
    expect(labels.some((l) => l.includes('Copier le chemin'))).toBe(false);
    expect(labels.some((l) => l.includes('Fermer les autres'))).toBe(true);
  });

  it('un document du groupe gauche propose « Déplacer à droite » et émet move(id, right)', async () => {
    const wrapper = mountTabs();
    const items = await openMenuOf(wrapper, 'editor:src/main.rs');
    const item = items.find((el) => el.textContent?.includes('Déplacer à droite'));
    expect(item, 'un item « Déplacer à droite » doit exister').toBeTruthy();
    item!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    await wrapper.vm.$nextTick();
    expect(wrapper.emitted('move')).toEqual([['editor:src/main.rs', 'right']]);
  });

  it('un document du groupe droit propose « Déplacer à gauche » et émet move(id, left)', async () => {
    const rightDoc: IdeDocument = { ...editorDoc('src/main.rs'), group: 'right' };
    const wrapper = mountTabs({ documents: [rightDoc], activeId: rightDoc.id });
    const items = await openMenuOf(wrapper, 'editor:src/main.rs');
    const item = items.find((el) => el.textContent?.includes('Déplacer à gauche'));
    expect(item, 'un item « Déplacer à gauche » doit exister').toBeTruthy();
    item!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    await wrapper.vm.$nextTick();
    expect(wrapper.emitted('move')).toEqual([['editor:src/main.rs', 'left']]);
  });

  it('garde : aucune couleur hexadécimale ni console.log dans IdeTabs.vue', () => {
    expect(SOURCE).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
    expect(SOURCE).not.toContain('console.log');
  });
});

describe('IdeTabs — accessibilité clavier (ide.sdd « Accessibilité des onglets »)', () => {
  afterEach(() => {
    document.body.innerHTML = '';
    vi.restoreAllMocks();
  });

  it('roving tabindex : seul l\'onglet actif a tabindex=0, les autres -1', () => {
    const wrapper = mountTabs({ activeId: 'diff:src/lib.rs' });
    const tabs = wrapper.findAll('[role="tab"]');
    expect(tabs.map((t) => t.attributes('tabindex'))).toEqual(['-1', '0', '-1']);
  });

  it('roving tabindex : sans onglet actif, le premier a tabindex=0', () => {
    const wrapper = mountTabs({ activeId: null });
    expect(wrapper.findAll('[role="tab"]').map((t) => t.attributes('tabindex')))
      .toEqual(['0', '-1', '-1']);
  });

  it('ArrowRight déplace le focus sur l\'onglet voisin ET l\'active', async () => {
    const wrapper = mountTabs();
    const tabs = wrapper.findAll('[role="tab"]');
    pressKey(tabs[0].element, 'ArrowRight');
    await wrapper.vm.$nextTick();
    expect(wrapper.emitted('activate')).toEqual([['diff:src/lib.rs']]);
    expect(document.activeElement).toBe(tabs[1].element);
  });

  it('ArrowLeft sur le premier onglet passe au dernier (circulaire) et l\'active', async () => {
    const wrapper = mountTabs();
    const tabs = wrapper.findAll('[role="tab"]');
    pressKey(tabs[0].element, 'ArrowLeft');
    await wrapper.vm.$nextTick();
    expect(wrapper.emitted('activate')).toEqual([['editor:Cargo.toml']]);
    expect(document.activeElement).toBe(tabs[2].element);
  });

  it('ArrowRight sur le dernier onglet passe au premier (circulaire) et l\'active', async () => {
    const wrapper = mountTabs({ activeId: 'editor:Cargo.toml' });
    const tabs = wrapper.findAll('[role="tab"]');
    pressKey(tabs[2].element, 'ArrowRight');
    await wrapper.vm.$nextTick();
    expect(wrapper.emitted('activate')).toEqual([['editor:src/main.rs']]);
    expect(document.activeElement).toBe(tabs[0].element);
  });

  it('Home/End déplacent le focus au premier/dernier onglet', async () => {
    const wrapper = mountTabs();
    const tabs = wrapper.findAll('[role="tab"]');
    pressKey(tabs[0].element, 'End');
    await wrapper.vm.$nextTick();
    expect(document.activeElement).toBe(tabs[2].element);
    pressKey(tabs[2].element, 'Home');
    await wrapper.vm.$nextTick();
    expect(document.activeElement).toBe(tabs[0].element);
  });

  it('Entrée active l\'onglet focalisé', async () => {
    const wrapper = mountTabs();
    const tabs = wrapper.findAll('[role="tab"]');
    (tabs[2].element as HTMLElement).focus();
    pressKey(tabs[2].element, 'Enter');
    await wrapper.vm.$nextTick();
    expect(wrapper.emitted('activate')).toEqual([['editor:Cargo.toml']]);
  });

  it('Espace active l\'onglet focalisé', async () => {
    const wrapper = mountTabs();
    const tabs = wrapper.findAll('[role="tab"]');
    (tabs[2].element as HTMLElement).focus();
    pressKey(tabs[2].element, ' ');
    await wrapper.vm.$nextTick();
    expect(wrapper.emitted('activate')).toEqual([['editor:Cargo.toml']]);
  });

  it('Delete (Suppr) émet close sur l\'onglet focalisé, sans activate', async () => {
    const wrapper = mountTabs();
    const tabs = wrapper.findAll('[role="tab"]');
    (tabs[1].element as HTMLElement).focus();
    pressKey(tabs[1].element, 'Delete');
    await wrapper.vm.$nextTick();
    expect(wrapper.emitted('close')).toEqual([['diff:src/lib.rs']]);
    expect(wrapper.emitted('activate')).toBeUndefined();
  });

  it('chaque role="tab" porte aria-controls = docPanelId(id du document)', () => {
    const wrapper = mountTabs();
    wrapper.findAll('[role="tab"]').forEach((tab, i) => {
      expect(tab.attributes('aria-controls')).toBe(docPanelId(DOCS[i].id));
    });
  });

  it('docPanelId : préfixe « ide-doc- » et tout caractère hors [A-Za-z0-9_-] remplacé par _', () => {
    expect(docPanelId('editor:src/main.rs')).toBe('ide-doc-editor_src_main_rs');
    expect(docPanelId('diff:src/lib.rs')).toBe('ide-doc-diff_src_lib_rs');
    expect(docPanelId('a b+c.d')).toBe('ide-doc-a_b_c_d');
  });
});

describe('IdeTabs — structure du bouton de fermeture et marque de modification (ide.sdd)', () => {
  afterEach(() => {
    document.body.innerHTML = '';
    vi.restoreAllMocks();
  });

  it('le bouton de fermeture est un vrai <button> frère du role="tab", pas imbriqué', () => {
    const wrapper = mountTabs(); // actif : main.rs → ✕ visible
    const item = wrapper.get('.ide-tabs__item');
    const tab = item.get('[role="tab"]');
    const btn = item.get('button.tab-close');
    expect(btn.element.tagName).toBe('BUTTON');
    expect(btn.attributes('type')).toBe('button');
    expect(btn.attributes('aria-label')).toBe('Fermer main.rs');
    // Frère, pas descendant : le role="tab" ne contient jamais le bouton.
    expect(tab.element.contains(btn.element)).toBe(false);
    expect(btn.element.parentElement).toBe(item.element);
  });

  it('le bouton ✕ : tabindex=0 sur l\'onglet actif, -1 sur un onglet inactif', async () => {
    const wrapper = mountTabs();
    expect(wrapper.get('button.tab-close').attributes('tabindex')).toBe('0');
    // Onglet inactif : le ✕ n'apparaît qu'au survol, avec tabindex=-1.
    const inactive = wrapper.findAll('.ide-tabs__item')[1];
    await inactive.trigger('mouseenter');
    expect(inactive.get('button.tab-close').attributes('tabindex')).toBe('-1');
  });

  it('un document modifié ACTIF montre toujours le point ● (non survolé, sans focus)', () => {
    const wrapper = mountTabs({
      dirty: { 'editor:src/main.rs': true },
      activeId: 'editor:src/main.rs',
    });
    const item = wrapper.get('.ide-tabs__item');
    // Le point est présent même quand l'onglet est actif (spec « Marque de
    // modification » : TOUJOURS le point ●, actif ou non).
    expect(item.find('.dirty-dot').exists()).toBe(true);
    expect(item.text()).toContain('●');
  });

  it('au focus (focus-within) d\'un onglet modifié inactif, le ✕ remplace le point', async () => {
    const wrapper = mountTabs({
      dirty: { 'editor:Cargo.toml': true },
      activeId: null,
    });
    const tabs = wrapper.findAll('[role="tab"]');
    (tabs[2].element as HTMLElement).focus();
    await wrapper.vm.$nextTick();
    const item = wrapper.get('[data-doc-id="editor:Cargo.toml"]');
    expect(item.find('button[aria-label="Fermer Cargo.toml"]').exists()).toBe(true);
    expect(item.find('.dirty-dot').exists()).toBe(false);
  });
});

// --- Lot IDE-B2 (ide.sdd 0.1.1, Scenario `un terminal monte dans l'éditeur
//     sans redémarrer`) : le menu contextuel d'un onglet terminal propose
//     « Remettre dans le panneau » — le déplacement d'un terminal est donc
//     aussi utilisable au clavier (contrat 0.1.1 « Déplacer et réordonner »).
//     L'émission `move(id, 'bottom')` est câblée par `IdeShell` sur
//     `useIdeDocuments().moveTo` ; le « même instance » côté rendu relève du
//     Teleport (tests dans `IdeShell.spec.ts`).

function terminalDoc(group: IdeDocument['group'] = 'left'): IdeDocument {
  return { id: 'terminal:1', kind: 'terminal', title: 'Terminal', group };
}

describe('IdeTabs — menu contextuel d\'un onglet terminal (lot IDE-B2)', () => {
  afterEach(() => {
    document.body.innerHTML = '';
    vi.restoreAllMocks();
  });

  it('« Remettre dans le panneau » émet move(id, \'bottom\')', async () => {
    const wrapper = mountTabs({ documents: [terminalDoc()], activeId: 'terminal:1' });
    const items = await openMenuOf(wrapper, 'terminal:1');
    const labels = items.map((el) => el.textContent ?? '');
    expect(labels.some((l) => l.includes('Remettre dans le panneau'))).toBe(true);
    const item = items.find((el) => el.textContent?.includes('Remettre dans le panneau'));
    expect(item).toBeTruthy();
    item!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    await wrapper.vm.$nextTick();
    expect(wrapper.emitted('move')).toEqual([['terminal:1', 'bottom']]);
  });

  it('un onglet editor n\'a pas « Remettre dans le panneau »', async () => {
    const wrapper = mountTabs();
    const items = await openMenuOf(wrapper, 'editor:src/main.rs');
    const labels = items.map((el) => el.textContent ?? '');
    expect(labels.some((l) => l.includes('Remettre dans le panneau'))).toBe(false);
    // Les entrées habituelles d'un éditeur restent là.
    expect(labels.some((l) => l.includes('Copier le chemin'))).toBe(true);
  });
});
// --- Glisser-déposer des onglets (lot « Déplacer et réordonner ») -------------------------------------------------
// Lâcher un onglet sur un autre onglet émet `move(id, groupe, index)` — index
// = position de l'onglet cible dans la liste d'arrivée ; le modèle
// (`useIdeDocuments().moveTo`) ajuste la suppression du document source.

/** `dataTransfer` minimal contrôlable (jsdom n'implémente pas `DataTransfer`). */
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

describe('IdeTabs — glisser-déposer des onglets', () => {
  afterEach(() => {
    document.body.innerHTML = '';
    vi.restoreAllMocks();
  });

  it('lâcher un onglet sur un autre onglet émet move(id, groupe, index)', () => {
    const wrapper = mountTabs({ group: 'left' });
    const dt = createDataTransfer();
    const items = wrapper.findAll('.ide-tabs__item');
    items[0]!.element.dispatchEvent(dragEvent('dragstart', dt));
    items[2]!.element.dispatchEvent(dragEvent('dragover', dt));
    items[2]!.element.dispatchEvent(dragEvent('drop', dt));
    expect(wrapper.emitted('move')).toEqual([['editor:src/main.rs', 'left', 2]]);
  });

  it('les onglets portent draggable="true"', () => {
    const wrapper = mountTabs();
    const items = wrapper.findAll('.ide-tabs__item');
    expect(items.length).toBe(DOCS.length);
    for (const item of items) {
      expect(item.attributes('draggable')).toBe('true');
    }
  });

  it('lâcher sur la zone vide de la barre ajoute à la fin du groupe', () => {
    const wrapper = mountTabs({ group: 'right' });
    const dt = createDataTransfer();
    wrapper.findAll('.ide-tabs__item')[0]!.element.dispatchEvent(
      dragEvent('dragstart', dt),
    );
    wrapper.get('[role="tablist"]').element.dispatchEvent(dragEvent('drop', dt));
    // Index = longueur du groupe (fin de liste, contrat de `moveTo`).
    expect(wrapper.emitted('move')).toEqual([['editor:src/main.rs', 'right', DOCS.length]]);
  });

  it('un drag sans drop n\'émet rien et dragend efface l\'état', async () => {
    const wrapper = mountTabs();
    const dt = createDataTransfer();
    const items = wrapper.findAll('.ide-tabs__item');
    items[0]!.element.dispatchEvent(dragEvent('dragstart', dt));
    items[1]!.element.dispatchEvent(dragEvent('dragover', dt));
    await wrapper.vm.$nextTick();
    expect(items[1]!.classes()).toContain('ide-tabs__item--drag-over');
    items[0]!.element.dispatchEvent(dragEvent('dragend', dt));
    await wrapper.vm.$nextTick();
    expect(wrapper.emitted('move')).toBeUndefined();
    expect(items[1]!.classes()).not.toContain('ide-tabs__item--drag-over');
  });

  it('le menu contextuel propose « Déplacer avant » et « Déplacer après » avec l\'index cible', async () => {
    const wrapper = mountTabs();
    // lib.rs (diff) est au milieu : les deux entrées sont proposées.
    const items = await openMenuOf(wrapper, 'diff:src/lib.rs');
    const before = items.find((el) => el.textContent?.includes('Déplacer avant'));
    const after = items.find((el) => el.textContent?.includes('Déplacer après'));
    expect(before, 'un item « Déplacer avant » doit exister').toBeTruthy();
    expect(after, 'un item « Déplacer après » doit exister').toBeTruthy();
    before!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    await wrapper.vm.$nextTick();
    after!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    await wrapper.vm.$nextTick();
    expect(wrapper.emitted('move')).toEqual([
      ['diff:src/lib.rs', 'left', 0],
      ['diff:src/lib.rs', 'left', 2],
    ]);
  });

  // Deux menus dans le MÊME test = deux portails dans `document.body` : les
  // requêtes `openMenuOf` (globales) se contamineraient — un test par menu.
  it('le premier onglet n\'a pas « Déplacer avant » mais a « Déplacer après »', async () => {
    const wrapper = mountTabs();
    const first = await openMenuOf(wrapper, 'editor:src/main.rs');
    expect(first.some((el) => el.textContent?.includes('Déplacer avant'))).toBe(false);
    expect(first.some((el) => el.textContent?.includes('Déplacer après'))).toBe(true);
  });

  it('le dernier onglet a « Déplacer avant » mais pas « Déplacer après »', async () => {
    const wrapper = mountTabs();
    const last = await openMenuOf(wrapper, 'editor:Cargo.toml');
    expect(last.some((el) => el.textContent?.includes('Déplacer avant'))).toBe(true);
    expect(last.some((el) => el.textContent?.includes('Déplacer après'))).toBe(false);
  });
});

describe('IdeTabs — la croix fait partie de l’onglet actif', () => {
  it('le fond et le liseré sont portés par le conteneur, croix comprise', () => {
    expect(SOURCE).toMatch(
      /\.ide-tabs__item:has\(> \.tab-active\)\s*\{[^}]*background: var\(--surface-2\);[^}]*box-shadow: inset 0 2px 0 var\(--accent\);/,
    );
    expect(SOURCE).not.toMatch(/\n\.tab-active\s*\{[^}]*(background|border-top-color)/);
  });
});

describe('IdeTabs — trop d’onglets', () => {
  function size(el: Element, scroll: number, client: number): void {
    Object.defineProperty(el, 'scrollWidth', { configurable: true, get: () => scroll });
    Object.defineProperty(el, 'clientWidth', { configurable: true, get: () => client });
  }

  async function settle(wrapper: ReturnType<typeof mount>): Promise<void> {
    await wrapper.vm.$nextTick();
    await new Promise((r) => setTimeout(r, 0));
  }

  it('aucune barre de défilement', () => {
    expect(SOURCE).toContain('scrollbar-width: none');
  });

  it('le bouton « Onglets ouverts » n’existe qu’au débordement, et active le document choisi', async () => {
    const wrapper = mountTabs();
    await settle(wrapper);
    const button = () => wrapper.find('[aria-label="Onglets ouverts"]');
    expect(button().exists()).toBe(false);

    size(wrapper.get('[role="tablist"]').element, 900, 300);
    await wrapper.setProps({ documents: [...DOCS, editorDoc('README.md')] });
    await settle(wrapper);
    expect(button().exists()).toBe(true);

    await button().trigger('keydown', { key: 'Enter' });
    await settle(wrapper);
    const items = [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')];
    expect(items).toHaveLength(4);
    items[2].click();
    await settle(wrapper);
    expect(wrapper.emitted('activate')?.at(-1)).toEqual(['editor:Cargo.toml']);
    wrapper.unmount();
  });

  it('la molette verticale défile horizontalement', () => {
    const wrapper = mountTabs();
    const bar = wrapper.get('[role="tablist"]').element;
    size(bar, 900, 300);
    bar.dispatchEvent(new WheelEvent('wheel', { deltaY: 120, bubbles: true, cancelable: true }));
    expect(bar.scrollLeft).toBe(120);
    wrapper.unmount();
  });

  it('activer un document le fait défiler en vue', async () => {
    const seen: string[] = [];
    Element.prototype.scrollIntoView = function (this: Element) {
      seen.push((this as HTMLElement).dataset.docId ?? '');
    };
    const wrapper = mountTabs();
    await wrapper.setProps({ activeId: 'editor:Cargo.toml' });
    await settle(wrapper);
    expect(seen.at(-1)).toBe('editor:Cargo.toml');
    delete (Element.prototype as Partial<Element>).scrollIntoView;
    wrapper.unmount();
  });
});

// --- Scenario « ouvrir l'aperçu à côté » (ide.sdd) : le menu contextuel ----
// L'onglet d'un éditeur markdown propose « Ouvrir l'aperçu à côté » (emit
// `preview(path)` — le câblage vers `openPreview` relève d'IdeShell) ; pour
// un autre type de fichier, ni bouton ni entrée de menu d'onglet. Un menu
// par test (les portails `document.body` se contamineraient — cf. plus haut).

describe('IdeTabs — menu contextuel : « Ouvrir l\'aperçu à côté » (ide.sdd, Scenario « ouvrir l\'aperçu à côté »)', () => {
  afterEach(() => {
    // Le menu contextuel est téléporté dans `document.body` (reka-ui) :
    // aucun portail laissé derrière un test qui l'ouvre sans le fermer.
    document.body.innerHTML = '';
  });

  function mdEditorDoc(path: string): IdeDocument {
    const base = path.slice(path.lastIndexOf('/') + 1);
    return { id: `editor:${path}`, kind: 'editor', path, title: base, group: 'left' };
  }

  function mountSingle(doc: IdeDocument) {
    return mount(IdeTabs, {
      // Attaché au document : le menu contextuel de reka-ui s'ouvre comme en
      // usage réel (cf. `mountTabs`).
      attachTo: document.body,
      props: {
        documents: [doc],
        activeId: doc.id,
        dirty: {} as Record<string, boolean>,
        group: 'left' as const,
      },
    });
  }

  it('un onglet editor markdown propose « Ouvrir l\'aperçu à côté » et émet preview(path)', async () => {
    const wrapper = mountSingle(mdEditorDoc('docs/guide.md'));
    const items = await openMenuOf(wrapper, 'editor:docs/guide.md');
    const labels = items.map((el) => el.textContent ?? '');
    expect(labels.some((l) => l.includes('Ouvrir l\'aperçu à côté'))).toBe(true);
    const item = items.find((el) => el.textContent?.includes('Ouvrir l\'aperçu à côté'));
    expect(item).toBeTruthy();
    item!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    await wrapper.vm.$nextTick();
    expect(wrapper.emitted('preview')).toEqual([['docs/guide.md']]);
    wrapper.unmount();
  });

  it('.markdown (insensible à la casse) l\'a aussi', async () => {
    const wrapper = mountSingle(mdEditorDoc('docs/NOTES.MARKDOWN'));
    const items = await openMenuOf(wrapper, 'editor:docs/NOTES.MARKDOWN');
    expect(items.some((el) => el.textContent?.includes('Ouvrir l\'aperçu à côté'))).toBe(true);
    wrapper.unmount();
  });

  it('un editor d\'un autre type de fichier : aucune entrée « Ouvrir l\'aperçu à côté »', async () => {
    const wrapper = mountSingle(editorDoc('src/main.rs'));
    const items = await openMenuOf(wrapper, 'editor:src/main.rs');
    expect(items.some((el) => el.textContent?.includes('Ouvrir l\'aperçu à côté'))).toBe(false);
    // Les autres entrées de l'onglet restent présentes.
    expect(items.some((el) => el.textContent?.includes('Copier le chemin'))).toBe(true);
    wrapper.unmount();
  });

  it('la diff d\'un fichier .md : aucune entrée (le Given est « ouvert dans un éditeur »)', async () => {
    const wrapper = mountSingle(diffDoc('docs/guide.md'));
    const items = await openMenuOf(wrapper, 'diff:docs/guide.md');
    expect(items.some((el) => el.textContent?.includes('Ouvrir l\'aperçu à côté'))).toBe(false);
    wrapper.unmount();
  });
});
