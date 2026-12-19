/**
 * Spec : `ide.sdd` — section « Coquille (IdeLayout) », « le centre jamais sous
 * 320 px » (bornes dynamiques, tâche F4) et Scenarios
 * `trois_zones_au_chargement`, `repli_de_la_barre_laterale`,
 * `panneau_inferieur_replie`, `panneau_defaillant_isole`, `ancien_format_ignore`
 * et `assistant_commun_au_reste_de_l_application` (l'événement
 * `toggle-assistant` : la colonne d'assistant elle-même est montée par
 * `IdeShell`, PAS par ce composant).
 *
 * jsdom : `ResizeObserver` absent (le composant le garde par `typeof`),
 * `localStorage` disponible. Les raccourcis sont écoutés sur le `document`
 * tant que l'IDE est monté (ide.sdd « Raccourcis » : jamais sur la seule
 * racine — un focus tombé sur `body` ne doit pas les désactiver) ; les tests
 * les dispatchent donc sur la racine ET sur `document.body` (Scenario
 * `raccourcis_apres_repli`).
 */
import { mount } from '@vue/test-utils';
import type { DOMWrapper, VueWrapper } from '@vue/test-utils';
import { defineComponent, h, nextTick, onMounted } from 'vue';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import IdeLayout from './IdeLayout.vue';
import IdeSplitter from './IdeSplitter.vue';
import { layoutStorageKey } from './ideLayoutState';

const SANDBOX = 'sbx-test';

type LayoutWrapper = VueWrapper<InstanceType<typeof IdeLayout>>;

const mounted: LayoutWrapper[] = [];

/** Terminal factice qui compte ses montages : le Scenario
 *  `panneau_inferieur_replie` exige que le MÊME instance survive au repli
 *  (Must not « ne pas remonter »). */
interface MountCounter {
  mounts: number;
}

function makeCountedTerminal(counter: MountCounter) {
  return defineComponent({
    name: 'FakeTerminal',
    setup() {
      onMounted(() => {
        counter.mounts += 1;
      });
      return () => h('div', { class: 'fake-terminal' }, 'terminal factice');
    },
  });
}

/** Composant factice dont le montage lève — pour le Scenario
 *  `panneau_defaillant_isole`. */
const BoomPanel = defineComponent({
  name: 'BoomPanel',
  setup() {
    throw new Error('boom-panneau');
  },
});

/** Slots par défaut : un composant ou un nœud identifiable par zone. Le
 *  terminal factice est créé UNE fois (le récréer à chaque rendu du slot
 *  changerait de type de composant et Vue le remonterait légitimement). */
function defaultSlots(counter: MountCounter = { mounts: 0 }) {
  const Terminal = makeCountedTerminal(counter);
  return {
    'sidebar-files': () => h('div', { class: 'fake-files' }, 'fichiers'),
    'sidebar-git': () => h('div', { class: 'fake-git' }, 'git'),
    center: () => h('div', { class: 'fake-center' }, 'centre'),
    'bottom-terminal': () => h(Terminal),
    'bottom-workflows': () => h('div', { class: 'fake-workflows' }, 'workflows'),
    'bottom-actions': () => h('button', { type: 'button', class: 'fake-plus' }, '+'),
  };
}

function mountLayout(
  slots: ReturnType<typeof defaultSlots>,
  overrides: Partial<InstanceType<typeof IdeLayout>['$props']> = {},
): LayoutWrapper {
  const wrapper = mount(IdeLayout, {
    props: { sandboxName: SANDBOX, ...overrides },
    slots,
    attachTo: document.body,
  });
  mounted.push(wrapper);
  return wrapper;
}

/** Dispatche un `keydown` sur la racine du composant (bubbling jusqu'au
 *  `document`, où vit l'écouteur des raccourcis). */
function pressKey(wrapper: LayoutWrapper, key: string, init: KeyboardEventInit = {}): void {
  wrapper.element.dispatchEvent(
    new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...init }),
  );
}

/** Dispatche un `keydown` sur `document.body` — le focus peut y être tombé
 *  (Scenario `raccourcis_apres_repli` : après le repli de la barre latérale) :
 *  l'écouteur des raccourcis vit sur le `document`, il doit les recevoir. */
function pressOnDocument(key: string, init: KeyboardEventInit = {}): void {
  document.body.dispatchEvent(
    new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...init }),
  );
}

/** Wrapper minimal : tout ce qui expose `attributes` — `DOMWrapper`,
 *  `VueWrapper` et le résultat de `get()` (qui omet `exists`). */
type AttrsWrapper = { attributes(key: string): string | undefined };

/** Vrai si l'élément est masqué : `v-show` pose `display: none` dans le
 *  style (les panneaux inactifs restent montés — Must not « ne pas remonter »). */
function isHidden(wrapper: AttrsWrapper): boolean {
  return (wrapper.attributes('style') ?? '').includes('display: none');
}

/** Corps du panneau inférieur (onglets + contenu) : c'est LUI qui se replie,
 *  la barre d'onglets — avec le bouton déplier — restant visible. */
function bottomBody(wrapper: LayoutWrapper): AttrsWrapper {
  return wrapper.get('.ide-layout__bottom-body');
}

/** Panneau de barre latérale contenant le nœud donné (les panneaux inactifs
 *  restent montés, masqués par `v-show`). */
function sidebarPanelOf(wrapper: LayoutWrapper, nodeClass: string): DOMWrapper<Element> {
  const panel = wrapper
    .findAll('.ide-layout__side-panel')
    .find((p) => p.find(`.${nodeClass}`).exists());
  expect(panel, `le panneau contenant .${nodeClass} doit exister`).toBeDefined();
  return panel!;
}

/** Panneau inférieur (role=tabpanel) contenant le nœud donné. */
function bottomPanelOf(wrapper: LayoutWrapper, nodeClass: string): DOMWrapper<Element> {
  const panel = wrapper
    .findAll('[role="tabpanel"]')
    .find((p) => p.find(`.${nodeClass}`).exists());
  expect(panel, `le panneau contenant .${nodeClass} doit exister`).toBeDefined();
  return panel!;
}

/** Onglet (role=tab) dont le texte visible est donné. */
function tabByText(wrapper: LayoutWrapper, text: string): DOMWrapper<Element> {
  const tab = wrapper.findAll('[role="tab"]').find((t) => t.text() === text);
  expect(tab, `l'onglet « ${text} » doit exister`).toBeDefined();
  return tab!;
}

/** Séparateur vertical (barre latérale) en tant que composant. */
function verticalSplitter(wrapper: LayoutWrapper) {
  const splitter = wrapper
    .findAllComponents(IdeSplitter)
    .find((s) => s.props('orientation') === 'vertical');
  expect(splitter, 'le séparateur vertical doit être rendu').toBeDefined();
  return splitter!;
}

beforeEach(() => {
  localStorage.clear();
});

afterEach(() => {
  while (mounted.length > 0) {
    const wrapper = mounted.pop();
    if (wrapper?.exists()) wrapper.unmount();
  }
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe('trois zones au chargement (Scenario trois_zones_au_chargement)', () => {
  it('barre d\'activité (Fichiers actif), panneau Fichiers, centre, panneau inférieur (onglet Terminal) et slot bottom-actions présents', () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));

    // Barre d'activité : deux entrées, « Fichiers » active.
    const activity = wrapper.get('.ide-layout__activity');
    const filesTab = activity.get('[aria-label="Fichiers"]');
    const gitTab = activity.get('[aria-label="Git"]');
    expect(filesTab.attributes('role')).toBe('tab');
    expect(gitTab.attributes('role')).toBe('tab');
    expect(filesTab.attributes('aria-selected')).toBe('true');
    expect(gitTab.attributes('aria-selected')).toBe('false');
    expect(activity.attributes('aria-orientation')).toBe('vertical');

    // Panneau Fichiers affiché, panneau Git monté mais masqué (jamais v-if).
    expect(isHidden(sidebarPanelOf(wrapper, 'fake-files'))).toBe(false);
    expect(sidebarPanelOf(wrapper, 'fake-git').exists()).toBe(true);
    expect(isHidden(sidebarPanelOf(wrapper, 'fake-git'))).toBe(true);

    // Centre.
    expect(wrapper.find('.fake-center').exists()).toBe(true);

    // Panneau inférieur : onglet Terminal actif, terminal monté, workflows
    // monté mais masqué.
    expect(tabByText(wrapper, 'TERMINAL').attributes('aria-selected')).toBe('true');
    expect(tabByText(wrapper, 'WORKFLOWS').attributes('aria-selected')).toBe('false');
    expect(wrapper.find('.fake-terminal').exists()).toBe(true);
    expect(isHidden(bottomPanelOf(wrapper, 'fake-workflows'))).toBe(true);
    expect(wrapper.find('.fake-plus').exists()).toBe(true);
  });

  it('en-têtes de la barre latérale en capitales : « EXPLORATEUR » et « CONTRÔLE DE CODE SOURCE »', () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));
    expect(sidebarPanelOf(wrapper, 'fake-files').text()).toContain('EXPLORATEUR');
    expect(sidebarPanelOf(wrapper, 'fake-git').text()).toContain('CONTRÔLE DE CODE SOURCE');
  });

  it('clic sur l\'entrée inactive « Git » : commute l\'onglet et garde la barre latérale dépliée', async () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));

    wrapper.get('[aria-label="Git"]').trigger('click');
    await nextTick();

    expect(wrapper.get('[aria-label="Git"]').attributes('aria-selected')).toBe('true');
    expect(wrapper.get('[aria-label="Fichiers"]').attributes('aria-selected')).toBe('false');
    expect(isHidden(sidebarPanelOf(wrapper, 'fake-git'))).toBe(false);
    expect(isHidden(sidebarPanelOf(wrapper, 'fake-files'))).toBe(true);
    expect(isHidden(wrapper.get('.ide-layout__sidebar'))).toBe(false);
  });

  it('largeur par défaut de la barre latérale : 260 px (LAYOUT_DEFAULT)', () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));
    expect(wrapper.get('.ide-layout__sidebar').attributes('style')).toContain('260px');
  });
});

describe('accessibilité des onglets de la barre latérale (tâche F6, ide.sdd « Accessibilité des onglets »)', () => {
  it('chaque entrée de la barre d\'activité (role=tab) a aria-controls vers un role=tabpanel dont aria-labelledby revient à l\'entrée', () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));

    const expected: Array<[label: string, tabId: string, panelId: string]> = [
      ['Fichiers', 'ide-activity-files', 'ide-side-files'],
      ['Git', 'ide-activity-git', 'ide-side-git'],
    ];
    for (const [label, tabId, panelId] of expected) {
      const tab = wrapper.get(`[aria-label="${label}"]`);
      expect(tab.attributes('role')).toBe('tab');
      expect(tab.attributes('id')).toBe(tabId);
      expect(tab.attributes('aria-controls')).toBe(panelId);

      // aria-controls pointe vers un élément EXISTANT de role=tabpanel dont
      // aria-labelledby revient à l'onglet.
      const panel = wrapper.find(`#${panelId}`);
      expect(panel.exists(), `le panneau #${panelId} doit exister`).toBe(true);
      expect(panel!.attributes('role')).toBe('tabpanel');
      expect(panel!.attributes('aria-labelledby')).toBe(tabId);
    }
  });

  it('les deux panneaux restent dans le DOM quand l\'un est masqué (v-show, jamais v-if), y compris la barre repliée', async () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));
    expect(wrapper.findAll('.ide-layout__side-panel')).toHaveLength(2);

    // Passage sur Git : le panneau Fichiers reste monté, masqué.
    wrapper.get('[aria-label="Git"]').trigger('click');
    await nextTick();
    const panels = wrapper.findAll('.ide-layout__side-panel');
    expect(panels).toHaveLength(2);
    expect(isHidden(panels[0]!)).toBe(true);
    expect(isHidden(panels[1]!)).toBe(false);
    expect(panels[0]!.attributes('role')).toBe('tabpanel');

    // Repli de la barre latérale : les deux panneaux restent dans le DOM.
    wrapper.get('[aria-label="Git"]').trigger('click');
    await nextTick();
    expect(isHidden(wrapper.get('.ide-layout__sidebar'))).toBe(true);
    expect(wrapper.findAll('.ide-layout__side-panel')).toHaveLength(2);
  });
});

describe('repli de la barre latérale (Scenario repli_de_la_barre_laterale)', () => {
  it('clic sur l\'entrée active : la barre latérale se replie, le contenu reste dans le DOM ; re-clic : se rouvre à la largeur précédente', async () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));

    // Réglage préalable de la largeur via le séparateur (le composant est
    // sans état propre de taille).
    verticalSplitter(wrapper).vm.$emit('update:value', 300);
    await nextTick();
    expect(wrapper.get('.ide-layout__sidebar').attributes('style')).toContain('300px');

    // Clic sur l'entrée ACTIVE (« Fichiers ») : repli.
    wrapper.get('[aria-label="Fichiers"]').trigger('click');
    await nextTick();
    expect(isHidden(wrapper.get('.ide-layout__sidebar'))).toBe(true);
    // Le contenu reste monté (Must not « ne pas remonter »).
    expect(wrapper.find('.fake-files').exists()).toBe(true);
    expect(sidebarPanelOf(wrapper, 'fake-files').exists()).toBe(true);

    // Re-clic : se rouvre À LA LARGEUR PRÉCÉDENTE (300 px).
    wrapper.get('[aria-label="Fichiers"]').trigger('click');
    await nextTick();
    expect(isHidden(wrapper.get('.ide-layout__sidebar'))).toBe(false);
    expect(wrapper.get('.ide-layout__sidebar').attributes('style')).toContain('300px');
    expect(wrapper.find('.fake-files').exists()).toBe(true);
  });

  it('Ctrl+B replie puis rouvre la barre latérale', async () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));

    pressKey(wrapper, 'b', { ctrlKey: true });
    await nextTick();
    expect(isHidden(wrapper.get('.ide-layout__sidebar'))).toBe(true);
    expect(wrapper.find('.fake-files').exists()).toBe(true);

    pressKey(wrapper, 'b', { ctrlKey: true });
    await nextTick();
    expect(isHidden(wrapper.get('.ide-layout__sidebar'))).toBe(false);
  });

  it('Ctrl+Alt+B émet toggle-assistant (la colonne est montée par IdeShell, pas ici)', () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));
    pressKey(wrapper, 'b', { ctrlKey: true, altKey: true });
    expect(wrapper.emitted('toggle-assistant')).toHaveLength(1);
    // Sans effet sur la barre latérale.
    expect(isHidden(wrapper.get('.ide-layout__sidebar'))).toBe(false);
  });
});

describe('showSidebar exposé (action « Ouvrir l\'explorateur » d\'IdeShell)', () => {
  it('showSidebar(tab) sélectionne l\'entrée et déplie la barre latérale', async () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));

    // Repli par l'entrée active (« Fichiers »).
    wrapper.get('[aria-label="Fichiers"]').trigger('click');
    await nextTick();
    expect(isHidden(wrapper.get('.ide-layout__sidebar'))).toBe(true);

    // showSidebar rouvre sur l'entrée demandée.
    wrapper.vm.showSidebar('git');
    await nextTick();
    expect(wrapper.get('[aria-label="Git"]').attributes('aria-selected')).toBe('true');
    expect(isHidden(sidebarPanelOf(wrapper, 'fake-git'))).toBe(false);
    expect(isHidden(wrapper.get('.ide-layout__sidebar'))).toBe(false);
  });
});

describe('panneau inférieur (Scenarios panneau_inferieur_replie et raccourcis)', () => {
  it('Ctrl+` deux fois : le panneau se replie puis se rouvre et le terminal n\'est PAS recréé (même instance, 1 seul montage)', async () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));
    expect(counter.mounts).toBe(1);
    const terminalEl = wrapper.get('.fake-terminal').element;

    // Premier Ctrl+` : repli — le contenu reste dans le DOM.
    pressKey(wrapper, '`', { ctrlKey: true });
    await nextTick();
    expect(isHidden(bottomBody(wrapper))).toBe(true);
    expect(wrapper.find('.fake-terminal').exists()).toBe(true);

    // Second Ctrl+` : réouverture sur l'onglet Terminal.
    pressKey(wrapper, '`', { ctrlKey: true });
    await nextTick();
    expect(isHidden(bottomBody(wrapper))).toBe(false);
    expect(wrapper.find('.fake-terminal').element).toBe(terminalEl);
    expect(counter.mounts).toBe(1);
  });

  it('Ctrl+` rouvre sur l\'onglet Terminal même si « Workflows » était choisi', async () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));

    tabByText(wrapper, 'WORKFLOWS').trigger('click');
    await nextTick();
    expect(tabByText(wrapper, 'WORKFLOWS').attributes('aria-selected')).toBe('true');
    expect(isHidden(bottomPanelOf(wrapper, 'fake-workflows'))).toBe(false);

    pressKey(wrapper, '`', { ctrlKey: true });
    await nextTick();
    pressKey(wrapper, '`', { ctrlKey: true });
    await nextTick();
    expect(tabByText(wrapper, 'TERMINAL').attributes('aria-selected')).toBe('true');
    expect(isHidden(bottomPanelOf(wrapper, 'fake-terminal'))).toBe(false);
  });

  it('showBottom(tab) exposé : sélectionne l\'onglet et déplie le panneau', async () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));

    wrapper.vm.showBottom('workflows');
    await nextTick();
    expect(tabByText(wrapper, 'WORKFLOWS').attributes('aria-selected')).toBe('true');
    expect(isHidden(bottomPanelOf(wrapper, 'fake-workflows'))).toBe(false);

    // Repli par le bouton, puis showBottom rouvre sur l'onglet demandé.
    wrapper.get('.ide-layout__bottom-toggle').trigger('click');
    await nextTick();
    expect(isHidden(bottomBody(wrapper))).toBe(true);
    wrapper.vm.showBottom('terminal');
    await nextTick();
    expect(tabByText(wrapper, 'TERMINAL').attributes('aria-selected')).toBe('true');
    expect(isHidden(bottomBody(wrapper))).toBe(false);
  });

  it('toggleSidebar() et toggleBottom() exposés', async () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));

    wrapper.vm.toggleSidebar();
    await nextTick();
    expect(isHidden(wrapper.get('.ide-layout__sidebar'))).toBe(true);
    wrapper.vm.toggleSidebar();
    await nextTick();
    expect(isHidden(wrapper.get('.ide-layout__sidebar'))).toBe(false);

    wrapper.vm.toggleBottom();
    await nextTick();
    expect(isHidden(bottomBody(wrapper))).toBe(true);
    wrapper.vm.toggleBottom();
    await nextTick();
    expect(isHidden(bottomBody(wrapper))).toBe(false);
  });

  it('le bouton replier/déplier du panneau inférieur bascule le repli', async () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));
    wrapper.get('.ide-layout__bottom-toggle').trigger('click');
    await nextTick();
    expect(isHidden(bottomBody(wrapper))).toBe(true);
    wrapper.get('.ide-layout__bottom-toggle').trigger('click');
    await nextTick();
    expect(isHidden(bottomBody(wrapper))).toBe(false);
  });

  it('panneau inférieur : role=tablist/tab/tabpanel avec aria-selected sur les deux onglets', () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));
    const terminal = tabByText(wrapper, 'TERMINAL');
    const workflows = tabByText(wrapper, 'WORKFLOWS');
    expect(terminal.attributes('role')).toBe('tab');
    expect(workflows.attributes('role')).toBe('tab');
    const tablist = wrapper.find('[aria-label="Panneau inférieur"]');
    expect(tablist.exists()).toBe(true);
    expect(tablist.attributes('role')).toBe('tablist');
  });
});

describe('raccourcis ignorés dans les saisies', () => {
  it('Ctrl+B sans effet quand le focus est dans un input hors de .cm-editor', async () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout({
      ...defaultSlots(counter),
      center: () => h('div', {}, [h('input', { class: 'fake-input' })]),
    });
    const input = wrapper.get('input.fake-input').element as HTMLInputElement;
    input.focus();
    input.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'b', ctrlKey: true, bubbles: true, cancelable: true }),
    );
    await nextTick();
    expect(isHidden(wrapper.get('.ide-layout__sidebar'))).toBe(false);
  });

  it('Ctrl+B s\'applique quand le focus est dans un input de .cm-editor (l\'éditeur gère ses propres touches)', async () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout({
      ...defaultSlots(counter),
      center: () =>
        h('div', { class: 'cm-editor' }, [h('input', { class: 'fake-input' })]),
    });
    const input = wrapper.get('input.fake-input').element as HTMLInputElement;
    input.focus();
    input.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'b', ctrlKey: true, bubbles: true, cancelable: true }),
    );
    await nextTick();
    expect(isHidden(wrapper.get('.ide-layout__sidebar'))).toBe(true);
  });
});

// --- Tâche G1 : raccourcis écoutés sur le `document` (ide.sdd « Raccourcis »
//     amendé + Scenario `raccourcis_apres_repli`) : jamais sur la seule racine
//     — un focus tombé sur `body` (repli de la barre latérale dont l'élément
//     focalisé disparaissait) ne doit pas désactiver les raccourcis ; l'écouteur
//     est retiré au démontage ; il s'ignore si l'événement est déjà traité
//     (`defaultPrevented`) ou qu'une boîte de dialogue modale est ouverte.

describe('raccourcis écoutés sur le document (Scenario raccourcis_apres_repli, tâche G1)', () => {
  it('Ctrl+B dispatché sur document.body (focus hors de l\'IDE) replie puis rouvre la barre latérale', async () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));

    pressOnDocument('b', { ctrlKey: true });
    await nextTick();
    expect(isHidden(wrapper.get('.ide-layout__sidebar'))).toBe(true);

    pressOnDocument('b', { ctrlKey: true });
    await nextTick();
    expect(isHidden(wrapper.get('.ide-layout__sidebar'))).toBe(false);
  });

  it('Ctrl+` dispatché sur document.body replie puis rouvre le panneau inférieur', async () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));

    pressOnDocument('`', { ctrlKey: true });
    await nextTick();
    expect(isHidden(bottomBody(wrapper))).toBe(true);

    pressOnDocument('`', { ctrlKey: true });
    await nextTick();
    expect(isHidden(bottomBody(wrapper))).toBe(false);
  });

  it('Ctrl+Alt+B dispatché sur document.body émet toggle-assistant', () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));
    pressOnDocument('b', { ctrlKey: true, altKey: true });
    expect(wrapper.emitted('toggle-assistant')).toHaveLength(1);
  });

  it('le démontage retire l\'écouteur du document et un keydown ultérieur ne fait plus rien', async () => {
    const removeSpy = vi.spyOn(document, 'removeEventListener');
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));

    wrapper.unmount();
    // L'écouteur des raccourcis est retiré du document au démontage.
    expect(removeSpy).toHaveBeenCalledWith('keydown', expect.any(Function));

    // Plus d'écouteur : le même keydown sur le document ne modifie plus la
    // barre latérale (le DOM rendu fige — plus de composant pour le piloter).
    const sidebarStyle = wrapper.get('.ide-layout__sidebar').attributes('style');
    pressOnDocument('b', { ctrlKey: true });
    await nextTick();
    expect(wrapper.get('.ide-layout__sidebar').attributes('style')).toBe(sidebarStyle);
  });

  it('une boîte de dialogue modale ouverte : Ctrl+B est ignoré', async () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));

    const dialog = document.createElement('div');
    dialog.setAttribute('role', 'dialog');
    dialog.setAttribute('aria-modal', 'true');
    document.body.appendChild(dialog);
    try {
      pressOnDocument('b', { ctrlKey: true });
      await nextTick();
      expect(isHidden(wrapper.get('.ide-layout__sidebar'))).toBe(false);
    } finally {
      dialog.remove();
    }
  });

  it('un keydown déjà traité (defaultPrevented) est ignoré', async () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));

    const event = new KeyboardEvent('keydown', {
      key: 'b',
      ctrlKey: true,
      bubbles: true,
      cancelable: true,
    });
    event.preventDefault();
    document.body.dispatchEvent(event);
    await nextTick();
    expect(isHidden(wrapper.get('.ide-layout__sidebar'))).toBe(false);
  });
});

describe('persistance via ideLayoutState.ts (loadLayout au setup, saveLayout debouncé 400 ms)', () => {
  it('séparateur vertical : update:value applique la largeur bornée et la persiste après 400 ms (fake timers)', async () => {
    vi.useFakeTimers();
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));

    verticalSplitter(wrapper).vm.$emit('update:value', 300);
    // Le watcher de persistance se déclenche en microtâche (flush pre Vue).
    await nextTick();
    expect(wrapper.get('.ide-layout__sidebar').attributes('style')).toContain('300px');

    // Anti-rebond : rien avant 400 ms.
    vi.advanceTimersByTime(399);
    expect(localStorage.getItem(layoutStorageKey(SANDBOX))).toBeNull();
    vi.advanceTimersByTime(1);
    const saved = localStorage.getItem(layoutStorageKey(SANDBOX));
    expect(saved).not.toBeNull();
    expect(JSON.parse(saved ?? '{}')).toMatchObject({
      version: 2,
      sidebar: { width: 300 },
    });
  });

  it('repli de la barre latérale persisté : collapsed true après l\'anti-rebond', async () => {
    vi.useFakeTimers();
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));

    wrapper.get('[aria-label="Fichiers"]').trigger('click');
    await nextTick();
    vi.advanceTimersByTime(400);
    const saved = JSON.parse(localStorage.getItem(layoutStorageKey(SANDBOX)) ?? '{}');
    expect(saved.sidebar.collapsed).toBe(true);
  });

  it('une disposition valide mémorisée est restaurée au setup (loadLayout)', () => {
    localStorage.setItem(
      layoutStorageKey(SANDBOX),
      JSON.stringify({
        version: 2,
        sidebar: { width: 300, tab: 'git', collapsed: false },
        bottom: { height: 300, tab: 'workflows', collapsed: false },
      }),
    );
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));

    expect(wrapper.get('[aria-label="Git"]').attributes('aria-selected')).toBe('true');
    expect(isHidden(sidebarPanelOf(wrapper, 'fake-git'))).toBe(false);
    expect(tabByText(wrapper, 'WORKFLOWS').attributes('aria-selected')).toBe('true');
    expect(isHidden(bottomPanelOf(wrapper, 'fake-workflows'))).toBe(false);
    expect(isHidden(bottomPanelOf(wrapper, 'fake-terminal'))).toBe(true);
    expect(wrapper.get('.ide-layout__sidebar').attributes('style')).toContain('300px');
  });
});

// --- Bornes dynamiques de la barre latérale (tâche F4) -------------------------

describe('bornes dynamiques de la barre latérale (tâche F4, ide.sdd « le centre jamais sous 320 px »)', () => {
  /** Le séparateur vertical rendu (role=separator, poignée de la barre latérale). */
  function verticalSeparator(wrapper: LayoutWrapper) {
    return wrapper.get('.ide-splitter--vertical');
  }

  it('reservedRight (assistant 480 px, viewport 1024) réduit la largeur à 176 px et aria-valuemax le reflète', () => {
    const counter: MountCounter = { mounts: 0 };
    // sidebarMax(1024, 480) = 1024 − 48 − 480 − 320 = 176 : la largeur par
    // défaut (260) est réduite au maximum dynamique, au chargement comme à
    // l'affichage.
    const wrapper = mountLayout(defaultSlots(counter), { reservedRight: 480 });

    expect(wrapper.get('.ide-layout__sidebar').attributes('style')).toContain('176px');
    expect(verticalSeparator(wrapper).attributes('aria-valuemax')).toBe('176');
    expect(verticalSplitter(wrapper).props('max')).toBe(176);
  });

  it('une demande de 900 px est bornée au maximum dynamique (reservedRight 0 → 480)', async () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));

    verticalSplitter(wrapper).vm.$emit('update:value', 900);
    await nextTick();

    expect(wrapper.get('.ide-layout__sidebar').attributes('style')).toContain('480px');
    expect(verticalSeparator(wrapper).attributes('aria-valuemax')).toBe('480');
  });

  it('reservedRight change après le montage : la largeur est réduite sans réécrire la valeur mémorisée — réécrite au prochain déplacement', async () => {
    vi.useFakeTimers();
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));

    // Largeur 400 posée par un déplacement, mémorisée après l'anti-rebond.
    verticalSplitter(wrapper).vm.$emit('update:value', 400);
    await nextTick();
    expect(wrapper.get('.ide-layout__sidebar').attributes('style')).toContain('400px');
    vi.advanceTimersByTime(400);
    expect(JSON.parse(localStorage.getItem(layoutStorageKey(SANDBOX)) ?? '{}')).toMatchObject({
      sidebar: { width: 400 },
    });

    // L'assistant s'élargit à 480 px : la largeur affichée est réduite au
    // maximum dynamique (176), aria-valuemax suit.
    await wrapper.setProps({ reservedRight: 480 });
    expect(wrapper.get('.ide-layout__sidebar').attributes('style')).toContain('176px');
    expect(verticalSeparator(wrapper).attributes('aria-valuemax')).toBe('176');

    // La valeur mémorisée n'est PAS réécrite par la réduction automatique.
    vi.advanceTimersByTime(400);
    expect(JSON.parse(localStorage.getItem(layoutStorageKey(SANDBOX)) ?? '{}')).toMatchObject({
      sidebar: { width: 400 },
    });

    // Au prochain déplacement, la valeur est bornée au maximum dynamique.
    verticalSplitter(wrapper).vm.$emit('update:value', 300);
    await nextTick();
    vi.advanceTimersByTime(400);
    expect(JSON.parse(localStorage.getItem(layoutStorageKey(SANDBOX)) ?? '{}')).toMatchObject({
      sidebar: { width: 176 },
    });
  });

  it('la fenêtre change (resize) : la largeur dépasse le nouveau maximum → réduite', async () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));

    verticalSplitter(wrapper).vm.$emit('update:value', 400);
    await nextTick();
    expect(wrapper.get('.ide-layout__sidebar').attributes('style')).toContain('400px');

    // Viewport 600 : sidebarMax(600, 0) = 600 − 48 − 320 = 232.
    vi.spyOn(window, 'innerWidth', 'get').mockReturnValue(600);
    window.dispatchEvent(new Event('resize'));
    await nextTick();

    expect(wrapper.get('.ide-layout__sidebar').attributes('style')).toContain('232px');
    expect(verticalSeparator(wrapper).attributes('aria-valuemax')).toBe('232');
  });
});

describe('ancien format ignoré (Scenario ancien_format_ignore)', () => {
  it('ancien layout en localStorage : disposition par défaut, sans erreur ni avertissement en console', () => {
    const errorSpy = vi.spyOn(console, 'error');
    const warnSpy = vi.spyOn(console, 'warn');
    localStorage.setItem(
      layoutStorageKey(SANDBOX),
      JSON.stringify({
        version: 1,
        grid: { type: 'area', sizes: [200, 800] },
        panels: [{ id: 'explorer', component: 'explorer' }],
      }),
    );
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout(defaultSlots(counter));

    // Défaut : 260 px, Fichiers actif, Terminal actif.
    expect(wrapper.get('.ide-layout__sidebar').attributes('style')).toContain('260px');
    expect(wrapper.get('[aria-label="Fichiers"]').attributes('aria-selected')).toBe('true');
    expect(tabByText(wrapper, 'TERMINAL').attributes('aria-selected')).toBe('true');
    expect(errorSpy).not.toHaveBeenCalled();
    expect(warnSpy).not.toHaveBeenCalled();
  });
});

describe('panneau défaillant isolé (Scenario panneau_defaillant_isole)', () => {
  it('un slot dont le montage lève : sa zone affiche une erreur (ErrorCard, role=alert) et les autres zones restent présentes', async () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout({
      ...defaultSlots(counter),
      'bottom-terminal': () => h(BoomPanel),
    });
    await nextTick();

    // La zone du panneau défaillant affiche un message d'erreur lisible.
    const alert = wrapper.find('[role="alert"]');
    expect(alert.exists()).toBe(true);
    expect(alert.text()).toContain('boom-panneau');

    // Les autres zones restent présentes et utilisables.
    expect(wrapper.find('.ide-layout__activity').exists()).toBe(true);
    expect(wrapper.find('.fake-files').exists()).toBe(true);
    expect(wrapper.find('.fake-center').exists()).toBe(true);
    expect(wrapper.find('.fake-workflows').exists()).toBe(true);
    // Le terminal défaillant n'est pas monté (son remplacement l'est).
    expect(wrapper.find('.fake-terminal').exists()).toBe(false);
  });

  it('deux zones défaillantes sont isolées chacune dans sa propre zone', async () => {
    const counter: MountCounter = { mounts: 0 };
    const wrapper = mountLayout({
      ...defaultSlots(counter),
      'bottom-terminal': () => h(BoomPanel),
      'bottom-workflows': () => h(BoomPanel),
    });
    await nextTick();

    const alerts = wrapper.findAll('[role="alert"]');
    expect(alerts).toHaveLength(2);
    expect(wrapper.find('.fake-files').exists()).toBe(true);
    expect(wrapper.find('.fake-center').exists()).toBe(true);
  });
});