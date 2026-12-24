// Contrat : ./shell.sdd (Scenarios nav_entrees, favori_dans_le_rail, nav_entree_active).
import { createMemoryHistory, createRouter, type Router } from 'vue-router';
import { enableAutoUnmount, mount, type DOMWrapper, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import AppNav from './AppNav.vue';

const STORAGE_KEY = 'vanyline.nav.favorites';

enableAutoUnmount(afterEach);

let fetchSpy: ReturnType<typeof vi.spyOn>;

// La cloche (NotificationsBell, notifications.sdd) interroge
// `/api/v1/notifications/count` à son montage : faux serveur hermetique pour tous les
// montages de la nav (compteurs à zéro — badge masqué).
beforeEach(() => {
  fetchSpy = vi.spyOn(globalThis, 'fetch');
  fetchSpy.mockReset();
  fetchSpy.mockImplementation(async () =>
    new Response(JSON.stringify({ unread: 0, unread_groups: 0 }), {
      status: 200,
      headers: { 'Content-Type': 'application/json' },
    }),
  );
});

afterEach(() => {
  fetchSpy.mockRestore();
});

interface NavProps {
  projects?: string[];
  sandboxes?: { project: string; name: string }[];
}

async function mountNav(
  path: string,
  props: NavProps = {},
): Promise<{ wrapper: VueWrapper; router: Router }> {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/', name: 'home', component: { template: '<div>Home</div>' } },
      { path: '/p/:projectName', name: 'project', component: { template: '<div>Project</div>' }, props: true },
      {
        path: '/p/:projectName/s/:sandboxName/overview',
        name: 'sandbox-overview',
        component: { template: '<div>Overview</div>' },
        props: true,
      },
      { path: '/settings', name: 'settings', component: { template: '<div>Settings</div>' } },
    ],
  });
  const wrapper = mount(AppNav, { props, global: { plugins: [router] } });
  await router.push(path);
  await wrapper.vm.$nextTick();
  return { wrapper, router };
}

function linkByText(wrapper: VueWrapper, text: string): DOMWrapper<Element> | undefined {
  return wrapper.findAll('a').find((a) => a.text().includes(text));
}

function buttonByText(wrapper: VueWrapper, text: string): DOMWrapper<Element> | undefined {
  return wrapper.findAll('button').find((b) => b.text().includes(text));
}

/** `a` précède `b` dans le DOM (ordre de lecture haut en bas). */
function isBefore(a: Element, b: Element): boolean {
  return (a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0;
}

const PROPS: NavProps = {
  projects: ['vynil'],
  sandboxes: [{ project: 'vanyline', name: 'base' }],
};

describe('AppNav — nav_entrees', () => {
  beforeEach(() => {
    localStorage.clear();
  });

  it('de haut en bas : « Accueil » (/), « Projets » et « Sandboxes » (boutons de menu), « Paramètres » (/settings)', async () => {
    const { wrapper } = await mountNav('/', PROPS);
    expect(wrapper.get('nav').attributes('aria-label')).toBe('Navigation principale');

    const accueil = linkByText(wrapper, 'Accueil');
    expect(accueil?.attributes('href')).toBe('/');
    const projets = buttonByText(wrapper, 'Projets');
    expect(projets).toBeDefined();
    const sandboxes = buttonByText(wrapper, 'Sandboxes');
    expect(sandboxes).toBeDefined();
    const reglages = linkByText(wrapper, 'Paramètres');
    expect(reglages?.attributes('href')).toBe('/settings');

    // Ordre de haut en bas dans la nav.
    expect(isBefore(accueil!.element, projets!.element)).toBe(true);
    expect(isBefore(projets!.element, sandboxes!.element)).toBe(true);
    expect(isBefore(sandboxes!.element, reglages!.element)).toBe(true);
  });

  it('ouvrir « Projets » liste vynil (lien /p/vynil), ouvrir « Sandboxes » liste base (lien /p/vanyline/s/base/overview)', async () => {
    const { wrapper } = await mountNav('/', PROPS);

    const projets = buttonByText(wrapper, 'Projets')!;
    await projets.trigger('click');
    const menuProjets = wrapper.get('[role="menu"]');
    const lienProjet = menuProjets.get('a');
    expect(lienProjet.text()).toBe('vynil');
    expect(lienProjet.attributes('href')).toBe('/p/vynil');

    await projets.trigger('click');
    expect(wrapper.find('[role="menu"]').exists()).toBe(false);

    const sandboxes = buttonByText(wrapper, 'Sandboxes')!;
    await sandboxes.trigger('click');
    const menuSandboxes = wrapper.get('[role="menu"]');
    const lienSandbox = menuSandboxes.get('a');
    expect(lienSandbox.text()).toBe('base');
    expect(lienSandbox.attributes('href')).toBe('/p/vanyline/s/base/overview');
  });

  it('Échap ou un clic dehors ferme le menu', async () => {
    const { wrapper } = await mountNav('/', PROPS);
    const projets = buttonByText(wrapper, 'Projets')!;

    await projets.trigger('click');
    expect(wrapper.find('[role="menu"]').exists()).toBe(true);
    document.body.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    await wrapper.vm.$nextTick();
    expect(wrapper.find('[role="menu"]').exists()).toBe(false);

    await projets.trigger('click');
    expect(wrapper.find('[role="menu"]').exists()).toBe(true);
    document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    await wrapper.vm.$nextTick();
    expect(wrapper.find('[role="menu"]').exists()).toBe(false);
  });

  it('sans projets ni sandboxes (props par défaut), les menus sont vides — jamais une erreur', async () => {
    const { wrapper } = await mountNav('/');
    await buttonByText(wrapper, 'Projets')!.trigger('click');
    const menu = wrapper.get('[role="menu"]');
    expect(menu.findAll('a')).toHaveLength(0);
    expect(wrapper.find('[role="alert"]').exists()).toBe(false);
  });
});

describe('AppNav — menu_ferme_par_un_lien', () => {
  beforeEach(() => {
    localStorage.clear();
  });

  it('le lien vynil est cliqué : la navigation a lieu et le menu est fermé', async () => {
    const { wrapper, router } = await mountNav('/', PROPS);
    await buttonByText(wrapper, 'Projets')!.trigger('click');
    expect(wrapper.find('[role="menu"]').exists()).toBe(true);

    await linkByText(wrapper, 'vynil')!.trigger('click');
    await vi.waitFor(() => expect(router.currentRoute.value.path).toBe('/p/vynil'));
    expect(wrapper.find('[role="menu"]').exists()).toBe(false);
  });

  it("l'étoile du menu bascule le favori et le menu reste ouvert", async () => {
    const { wrapper } = await mountNav('/', PROPS);
    await buttonByText(wrapper, 'Projets')!.trigger('click');
    const etoile = wrapper.get('[role="menu"] button[aria-pressed]');
    expect(etoile.attributes('aria-pressed')).toBe('false');

    await etoile.trigger('click');
    await wrapper.vm.$nextTick();

    expect(wrapper.find('[role="menu"]').exists()).toBe(true);
    expect(wrapper.get('[role="menu"] button[aria-pressed]').attributes('aria-pressed')).toBe('true');
  });
});

describe('AppNav — favori_dans_le_rail', () => {
  beforeEach(() => {
    localStorage.clear();
  });

  it("un favori sandbox apparaît sous « Sandboxes » (lien aria-label = nom), l'étoile du menu le montre actif", async () => {
    localStorage.setItem(
      STORAGE_KEY,
      JSON.stringify([{ kind: 'sandbox', project: 'vanyline', name: 'base' }]),
    );
    const { wrapper } = await mountNav('/', PROPS);

    const favori = wrapper.get('a[aria-label="base"]');
    expect(favori.attributes('href')).toBe('/p/vanyline/s/base/overview');
    // Icône à initiales, décorative.
    const initiales = favori.get('[aria-hidden="true"]');
    expect(initiales.text()).toBe('B');

    // Le lien apparaît sous « Sandboxes ».
    const sandboxes = buttonByText(wrapper, 'Sandboxes')!;
    expect(isBefore(sandboxes.element, favori.element)).toBe(true);

    // L'étoile du menu « Sandboxes » montre le favori actif.
    await sandboxes.trigger('click');
    const etoile = wrapper.get('[role="menu"] button[aria-pressed]');
    expect(etoile.attributes('aria-pressed')).toBe('true');

    // Un second toggle du même favori le retire du rail.
    await etoile.trigger('click');
    expect(wrapper.find('a[aria-label="base"]').exists()).toBe(false);
    expect(wrapper.get('[role="menu"] button[aria-pressed]').attributes('aria-pressed')).toBe('false');
  });
});

describe('AppNav — nav_entree_active', () => {
  beforeEach(() => {
    localStorage.clear();
  });

  /** Nombre d'éléments de la nav portant aria-current="page" (au plus UN, contrat shell.sdd). */
  function currentCount(wrapper: VueWrapper): number {
    return wrapper.findAll('[aria-current="page"]').length;
  }

  it('« Accueil » seul sur /, « Projets » sur /p/demo, « Sandboxes » sur /p/demo/s/base/overview, « Paramètres » seul sur /settings', async () => {
    const { wrapper, router } = await mountNav('/', PROPS);
    const current = (label: string, kind: 'a' | 'button'): string | undefined => {
      const e = kind === 'a' ? linkByText(wrapper, label) : buttonByText(wrapper, label);
      return e?.attributes('aria-current');
    };

    // Une seule entrée à la fois porte aria-current sur chacune des routes.
    expect(currentCount(wrapper)).toBe(1);
    expect(current('Accueil', 'a')).toBe('page');
    expect(current('Projets', 'button')).toBeUndefined();
    expect(current('Sandboxes', 'button')).toBeUndefined();
    expect(current('Paramètres', 'a')).toBeUndefined();

    await router.push('/p/demo');
    await wrapper.vm.$nextTick();
    expect(currentCount(wrapper)).toBe(1);
    expect(current('Accueil', 'a')).toBeUndefined();
    expect(current('Projets', 'button')).toBe('page');
    expect(current('Sandboxes', 'button')).toBeUndefined();
    expect(current('Paramètres', 'a')).toBeUndefined();

    await router.push('/p/demo/s/base/overview');
    await wrapper.vm.$nextTick();
    expect(currentCount(wrapper)).toBe(1);
    expect(current('Sandboxes', 'button')).toBe('page');
    expect(current('Projets', 'button')).toBeUndefined();
    expect(current('Accueil', 'a')).toBeUndefined();
    expect(current('Paramètres', 'a')).toBeUndefined();

    await router.push('/settings');
    await wrapper.vm.$nextTick();
    expect(currentCount(wrapper)).toBe(1);
    expect(current('Projets', 'button')).toBeUndefined();
    expect(current('Sandboxes', 'button')).toBeUndefined();
    expect(current('Paramètres', 'a')).toBe('page');
    expect(current('Accueil', 'a')).toBeUndefined();
  });

  it('un favori porte aria-current sur sa propre route', async () => {
    localStorage.setItem(
      STORAGE_KEY,
      JSON.stringify([{ kind: 'project', project: 'demo', name: 'demo' }]),
    );
    const { wrapper, router } = await mountNav('/p/demo', PROPS);
    expect(wrapper.get('a[aria-label="demo"]').attributes('aria-current')).toBe('page');

    await router.push('/settings');
    await wrapper.vm.$nextTick();
    expect(wrapper.get('a[aria-label="demo"]').attributes('aria-current')).toBeUndefined();
  });

  it('les icônes sont décoratives (aria-hidden)', async () => {
    const { wrapper } = await mountNav('/', PROPS);
    for (const svg of wrapper.findAll('svg')) {
      expect(svg.attributes('aria-hidden')).toBe('true');
    }
  });
});

// Contrat : ./shell.sdd (« notifications avec les paramètres »). « Notifications » et
// « Paramètres » forment le groupe secondaire : en bas du rail à partir de 768 px, calés
// contre le bord droit de la barre du bas en dessous (position CSS vérifiée par le test de
// garde shell.guard.spec.ts ; ici, la composition du groupe dans le DOM).
describe('AppNav — notifications avec les paramètres', () => {
  beforeEach(() => {
    localStorage.clear();
  });

  it('« Notifications » et « Paramètres » forment le groupe secondaire, en bas de la nav', async () => {
    const { wrapper } = await mountNav('/', PROPS);

    const groupe = wrapper.get('.app-nav-list--bottom');
    const bell = groupe.find('button[aria-label^="Notifications"]');
    const reglages = groupe.find('a[href="/settings"]');
    expect(bell.exists(), 'la cloche est dans le groupe secondaire').toBe(true);
    expect(reglages.exists(), '« Paramètres » est dans le groupe secondaire').toBe(true);
    expect(reglages.text()).toContain('Paramètres');
    // Notifications avant Paramètres.
    expect(isBefore(bell.element, reglages.element)).toBe(true);
    // Le groupe secondaire vient après les entrées principales.
    const sandboxes = buttonByText(wrapper, 'Sandboxes')!;
    expect(isBefore(sandboxes.element, bell.element)).toBe(true);
    // La cloche n'existe qu'UNE fois dans la nav (groupe secondaire, pas le haut du rail).
    expect(wrapper.findAll('button[aria-label^="Notifications"]')).toHaveLength(1);
  });
});

// Contrat : ./notifications.sdd (montage — lot 15). La cloche est une entrée de la nav :
// même boîte que les autres entrées (rail aligné, shell.sdd « Alignement »), badge masqué
// à zéro (compteurs à zéro servis par le faux serveur du fichier).
describe('AppNav — cloche (montage)', () => {
  it('la nav porte la cloche : bouton « Notifications », sans badge à zéro', async () => {
    const { wrapper } = await mountNav('/', PROPS);

    const bell = wrapper.get('button[aria-label^="Notifications"]');
    expect(bell.attributes('aria-label')).toBe('Notifications');
    expect(bell.find('.notif-bell-badge').exists()).toBe(false);
    // Même boîte que les autres entrées du rail (classe partagée).
    expect(bell.classes()).toContain('app-nav-link');
    // L'icône de la cloche est décorative (aria-hidden), comme les autres.
    expect(bell.get('svg').attributes('aria-hidden')).toBe('true');
  });
});