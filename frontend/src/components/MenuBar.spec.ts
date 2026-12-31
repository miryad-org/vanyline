import { createMemoryHistory, createRouter } from 'vue-router';
import { mount } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import MenuBar from './MenuBar.vue';
import { clearIdeActions, registerIdeActions } from '../composables/useIdeSession';

/** Ouvre `menuLabel` (pointerdown, pas click — cf. reka-ui) puis clique
 *  l'item dont le texte contient `itemLabel`. Le contenu du menu est
 *  téléporté dans document.body (MenubarPortal). */
async function openMenuAndClick(wrapper: ReturnType<typeof mount>, menuLabel: string, itemLabel: string) {
  const trigger = wrapper.find(`[data-value="${menuLabel}"]`);
  expect(trigger.exists()).toBe(true);
  trigger.element.dispatchEvent(
    new PointerEvent('pointerdown', { button: 0, bubbles: true, cancelable: true }),
  );
  await wrapper.vm.$nextTick();
  await new Promise((r) => setTimeout(r, 0));

  const items = [...document.querySelectorAll('[role="menuitem"]')];
  const item = items.find((el) => el.textContent?.includes(itemLabel));
  expect(item).toBeTruthy();
  item!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
  await wrapper.vm.$nextTick();
  await new Promise((r) => setTimeout(r, 0));
}

describe('MenuBar', () => {
  afterEach(() => {
    clearIdeActions();
  });

  it("Enregistrer appelle ideActions.saveActiveFile", async () => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/start', component: { template: '<div>Start</div>' } }],
    });
    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/start');
    await router.isReady();

    const save = vi.fn();
    registerIdeActions({ saveActiveFile: save });

    await openMenuAndClick(wrapper, 'Fichier', 'Enregistrer');

    expect(save).toHaveBeenCalledTimes(1);
  });

  it("Fermer l'onglet appelle ideActions.closeActiveTab", async () => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/start', component: { template: '<div>Start</div>' } }],
    });
    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/start');
    await router.isReady();

    const closeTab = vi.fn();
    registerIdeActions({ closeActiveTab: closeTab });

    await openMenuAndClick(wrapper, 'Fichier', "Fermer l'onglet");

    expect(closeTab).toHaveBeenCalledTimes(1);
  });

  it('Vers le projet navigue vers /p/:projectName depuis la route sandbox', async () => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/p/:projectName', component: { template: '<div>Project</div>' } },
        {
          path: '/p/:projectName/s/:sandboxName',
          component: { template: '<div>Sandbox</div>' },
        },
      ],
    });
    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/p/demo/s/main');
    await router.isReady();

    await openMenuAndClick(wrapper, 'Fichier', 'Vers le projet');

    expect(router.currentRoute.value.path).toBe('/p/demo');
  });

  it("Affichage n'a pas d'entrée « Explorer » (la barre latérale l'offre déjà)", async () => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/start', component: { template: '<div>Start</div>' } }],
    });
    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/start');
    await router.isReady();

    // L'entrée voisine prouve que le menu est bien ouvert.
    await openMenuAndClick(wrapper, 'Affichage', 'Santé du code');
    wrapper.find('[data-value="Affichage"]').element.dispatchEvent(
      new PointerEvent('pointerdown', { button: 0, bubbles: true, cancelable: true }),
    );
    await new Promise((r) => setTimeout(r, 0));
    const labels = [...document.querySelectorAll('[role="menuitem"]')].map((el) => el.textContent);
    expect(labels.some((l) => l?.includes('Santé du code'))).toBe(true);
    expect(labels.some((l) => l?.includes('Explorer'))).toBe(false);
  });

  it('Nouveau terminal (Affichage) appelle ideActions.newTerminal', async () => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/start', component: { template: '<div>Start</div>' } }],
    });
    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/start');
    await router.isReady();

    const newTerminal = vi.fn();
    registerIdeActions({ newTerminal });

    await openMenuAndClick(wrapper, 'Affichage', 'Nouveau terminal');

    expect(newTerminal).toHaveBeenCalledTimes(1);
  });

  // Lot IDE-C (ide.sdd 0.1.1, Scenario `santé du code en onglet`) : le menu
  // « Affichage » porte « Santé du code », qui ouvre le widget de santé de la
  // sandbox dans un onglet (l'ouverture elle-même est testée dans IdeShell).
  it('Santé du code (Affichage) appelle ideActions.showCodeHealth', async () => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/start', component: { template: '<div>Start</div>' } }],
    });
    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/start');
    await router.isReady();

    const showCodeHealth = vi.fn();
    registerIdeActions({ showCodeHealth });

    await openMenuAndClick(wrapper, 'Affichage', 'Santé du code');

    expect(showCodeHealth).toHaveBeenCalledTimes(1);
  });

  // SpecddWidget.sdd (FR-4) : le menu « Affichage » porte « Spécifications », qui
  // ouvre le widget des éléments ouverts dans un onglet du centre (l'ouverture
  // elle-même est testée dans IdeShell, comme « Santé du code »).
  it('Spécifications (Affichage) appelle ideActions.showSpecdd', async () => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/start', component: { template: '<div>Start</div>' } }],
    });
    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/start');
    await router.isReady();

    const showSpecdd = vi.fn();
    registerIdeActions({ showSpecdd });

    await openMenuAndClick(wrapper, 'Affichage', 'Spécifications');

    expect(showSpecdd).toHaveBeenCalledTimes(1);
  });

  // Scenario « ouvrir l'aperçu à côté » (ide.sdd) : le menu « Affichage »
  // n'a PAS d'entrée d'aperçu — les fichiers markdown ouvrent leur aperçu
  // depuis l'arborescence (menu contextuel « Ouvrir l'aperçu »,
  // Scenario « aperçu depuis l'arborescence », câblage testé dans IdeShell)
  // et depuis le bouton de l'éditeur.
  it("Affichage : aucune entrée d'aperçu (ide.sdd, Scenario « ouvrir l'aperçu à côté »)", async () => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/start', component: { template: '<div>Start</div>' } }],
    });
    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/start');
    await router.isReady();

    try {
      const items = await openMenu(wrapper, 'Affichage');
      expect(
        items.some((el) => el.textContent?.includes('Aperçu')),
        'le menu « Affichage » ne doit pas porter d\'entrée d\'aperçu',
      ).toBe(false);
      // Les autres entrées du menu restent présentes.
      expect(items.some((el) => el.textContent?.includes('Santé du code'))).toBe(true);
    } finally {
      // Le menu ouvert est téléporté dans `document.body` : le démonter ici
      // pour ne pas laisser de portail derrière ce test.
      wrapper.unmount();
    }
  });

  // Tâche 0.1.1-alpha.2 (ide.sdd, Scenario `vue d'ensemble au menu`) : le menu
  // « Affichage » porte « Vue d'ensemble », qui mène à la route
  // `sandbox-overview` — l'entrée n'existe que si l'IDE courant a enregistré
  // l'action `showOverview` (IdeShell ne l'enregistre que pour une sandbox
  // rattachée à un projet connu ; sans projet, l'entrée est absente).
  async function openMenu(wrapper: ReturnType<typeof mount>, menuLabel: string) {
    const trigger = wrapper.find(`[data-value="${menuLabel}"]`);
    expect(trigger.exists()).toBe(true);
    trigger.element.dispatchEvent(
      new PointerEvent('pointerdown', { button: 0, bubbles: true, cancelable: true }),
    );
    await wrapper.vm.$nextTick();
    await new Promise((r) => setTimeout(r, 0));
    return [...document.querySelectorAll('[role="menuitem"]')];
  }

  it('vue d\'ensemble au menu : l\'entrée appelle ideActions.showOverview', async () => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/start', component: { template: '<div>Start</div>' } }],
    });
    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/start');
    await router.isReady();

    const showOverview = vi.fn();
    registerIdeActions({ showOverview });

    try {
      await openMenuAndClick(wrapper, 'Affichage', 'Vue d\'ensemble');
      expect(showOverview).toHaveBeenCalledTimes(1);
    } finally {
      // Pas de portail de menu laissé derrière ce test (téléporté dans body).
      wrapper.unmount();
    }
  });

  it('vue d\'ensemble au menu : sans projet connu (aucune action showOverview), l\'entrée est absente', async () => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/start', component: { template: '<div>Start</div>' } }],
    });
    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/start');
    await router.isReady();

    try {
      // Aucune action `showOverview` enregistrée (pas d'IDE, ou IDE sans projet
      // connu) : l'entrée « Vue d'ensemble » ne figure pas au menu.
      const items = await openMenu(wrapper, 'Affichage');
      expect(items.some((el) => el.textContent?.includes('Vue d\'ensemble'))).toBe(false);
      // Les autres entrées du menu restent présentes.
      expect(items.some((el) => el.textContent?.includes('Santé du code'))).toBe(true);
    } finally {
      // Le menu ouvert est téléporté dans `document.body` : le démonter ici
      // pour ne pas laisser de portail derrière ce test.
      wrapper.unmount();
    }
  });

  it("l'assistant au menu : Affichage > Assistant appelle ideActions.toggleAssistant, sans menu Exécution", async () => {
    const toggle = vi.fn();
    registerIdeActions({ toggleAssistant: toggle });
    const router = createRouter({ history: createMemoryHistory(), routes: [{ path: '/', component: { template: '<div />' } }] });
    router.push('/');
    await router.isReady();
    const wrapper = mount(MenuBar, { attachTo: document.body, global: { plugins: [router] } });

    expect(wrapper.find('[data-value="Exécution"]').exists()).toBe(false);
    await openMenuAndClick(wrapper, 'Affichage', 'Assistant');
    expect(toggle).toHaveBeenCalledOnce();
    wrapper.unmount();
  });

  it('navigue vers /settings quand on clique sur Configuration', async () => {
    // Route initiale ≠ /settings : le test échoue si le clic ne déclenche pas
    // la navigation (pas de faux positif via un redirect initial).
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/start', component: { template: '<div>Start</div>' } },
        { path: '/settings', component: { template: '<div>Settings</div>' } },
      ],
    });

    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/start');
    await router.isReady();
    expect(router.currentRoute.value.path).toBe('/start');

    // 1. Ouvrir le menu "Affichage" : le trigger reka-ui ouvre le menu sur
    //    pointerdown (bouton gauche, sans ctrl) — pas un simple click.
    const trigger = wrapper.find('[data-value="Affichage"]');
    expect(trigger.exists()).toBe(true);
    trigger.element.dispatchEvent(
      new PointerEvent('pointerdown', { button: 0, bubbles: true, cancelable: true }),
    );
    await wrapper.vm.$nextTick();
    await new Promise((r) => setTimeout(r, 0));

    // 2. Le contenu du menu est téléporté dans document.body (MenubarPortal).
    //    L'item "Configuration" est rendu avec role="menuitem" : un click DOM
    //    déclenche le handler onClick de reka-ui qui émet @select.
    const items = [...document.querySelectorAll('[role="menuitem"]')];
    const configItem = items.find((el) => el.textContent?.includes('Configuration'));
    expect(configItem).toBeTruthy();
    configItem!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    await wrapper.vm.$nextTick();
    await new Promise((r) => setTimeout(r, 0));

    expect(router.currentRoute.value.path).toBe('/settings');
  });

  it('Rechercher (Édition) appelle ideActions.findInActiveFile', async () => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/start', component: { template: '<div>Start</div>' } }],
    });
    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/start');
    await router.isReady();

    const findInActiveFile = vi.fn();
    registerIdeActions({ findInActiveFile });

    await openMenuAndClick(wrapper, 'Édition', 'Rechercher');

    expect(findInActiveFile).toHaveBeenCalledTimes(1);
  });

  it('Remplacer (Édition) appelle ideActions.replaceInActiveFile', async () => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/start', component: { template: '<div>Start</div>' } }],
    });
    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/start');
    await router.isReady();

    const replaceInActiveFile = vi.fn();
    registerIdeActions({ replaceInActiveFile });

    await openMenuAndClick(wrapper, 'Édition', 'Remplacer');

    expect(replaceInActiveFile).toHaveBeenCalledTimes(1);
  });
});
