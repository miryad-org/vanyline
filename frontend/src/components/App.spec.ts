import { createMemoryHistory, createRouter } from 'vue-router';
import { defineComponent, h, onUnmounted } from 'vue';
import { mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { DashboardView } from '@vanyline/protocol';
import App from '../App.vue';
import MenuBar from './MenuBar.vue';
import StatusBar from './StatusBar.vue';
import AppNav from './shell/AppNav.vue';
import AppBreadcrumb from './AppBreadcrumb.vue';
import ContextActions from './shell/ContextActions.vue';
import DashboardScreen from './dashboards/DashboardScreen.vue';
import { routes } from '../router';

describe('App', () => {
  function mountApp(): VueWrapper {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/', name: 'home', component: { template: '<div>Home</div>' } },
        { path: '/p/:projectName', name: 'project', component: { template: '<div>Project</div>' }, props: true },
        {
          path: '/p/:projectName/s/:sandboxName',
          name: 'ide',
          component: { template: '<div>IdeShell</div>' },
          props: true,
        },
        {
          path: '/p/:projectName/s/:sandboxName/overview',
          name: 'sandbox-overview',
          component: { template: '<div>Overview</div>' },
          props: true,
        },
        { path: '/settings', name: 'settings', component: { template: '<div>Settings</div>' } },
      ],
    });
    return mount(App, { global: { plugins: [router] } });
  }

  it('route IDE : MenuBar, StatusBar étendue, pas de nav du shell (coquille IDE inchangée)', async () => {
    const wrapper = mountApp();
    await wrapper.vm.$router.push('/p/foo/s/bar');
    expect(wrapper.findComponent(MenuBar).exists()).toBe(true);
    expect(wrapper.findComponent(StatusBar).exists()).toBe(true);
    expect(wrapper.findComponent(StatusBar).props('extended')).toBe(true);
    // Pas de prop `workspace` : la barre d'état lit la sandbox par la route elle-même
    // (ide.sdd, Scenario « barre d'état sans valeur factice » — pas de nom répété).
    expect(Object.keys(wrapper.findComponent(StatusBar).props())).not.toContain('workspace');
    expect(wrapper.findComponent(AppBreadcrumb).exists()).toBe(true);
    expect(wrapper.findComponent(AppNav).exists()).toBe(false);
  });

  it('hors IDE sur / : nav « Navigation principale », pas de MenuBar ni de StatusBar, fil d’Ariane', async () => {
    const wrapper = mountApp();
    await wrapper.vm.$router.push('/');
    expect(wrapper.find('nav[aria-label="Navigation principale"]').exists()).toBe(true);
    expect(wrapper.findComponent(MenuBar).exists()).toBe(false);
    expect(wrapper.findComponent(StatusBar).exists()).toBe(false);
    expect(wrapper.findComponent(AppBreadcrumb).exists()).toBe(true);
  });

  it('hors IDE sur /p/:projectName : nav, pas de StatusBar', async () => {
    const wrapper = mountApp();
    await wrapper.vm.$router.push('/p/foo');
    expect(wrapper.findComponent(AppNav).exists()).toBe(true);
    expect(wrapper.findComponent(MenuBar).exists()).toBe(false);
    expect(wrapper.findComponent(StatusBar).exists()).toBe(false);
    expect(wrapper.findComponent(AppBreadcrumb).exists()).toBe(true);
  });

  it('hors IDE sur /settings : nav, pas de StatusBar', async () => {
    const wrapper = mountApp();
    await wrapper.vm.$router.push('/settings');
    expect(wrapper.findComponent(AppNav).exists()).toBe(true);
    expect(wrapper.findComponent(MenuBar).exists()).toBe(false);
    expect(wrapper.findComponent(StatusBar).exists()).toBe(false);
    expect(wrapper.findComponent(AppBreadcrumb).exists()).toBe(true);
  });

  // Scenario « barre_de_contexte_unique » de shell.sdd (partie 1 : emplacement dans
  // App.vue) : hors route IDE, UNE SEULE barre de contexte, qui porte le fil d'Ariane
  // et l'emplacement des actions `#ctx-actions`.
  it('Scenario: barre_de_contexte_unique — hors IDE, un seul .ctx-bar contenant nav.breadcrumb et #ctx-actions', async () => {
    const wrapper = mountApp();
    for (const path of ['/', '/p/demo/s/base/overview']) {
      await wrapper.vm.$router.push(path);
      await wrapper.vm.$nextTick();
      const bars = wrapper.findAll('.ctx-bar');
      expect(bars, `un seul .ctx-bar sur ${path}`).toHaveLength(1);
      expect(bars[0]!.find('nav.breadcrumb').exists()).toBe(true);
      expect(bars[0]!.find('#ctx-actions').exists()).toBe(true);
    }
  });

  // Scenario « actions_dans_la_coquille_reelle » de shell.sdd : dans la VRAIE coquille
  // (App.vue montée dans le document), un écran monté dans le même rendu que la barre
  // (retour de l'IDE vers un écran hors IDE) voit l'emplacement `#ctx-actions` : la
  // cible est résolue au montage (`onMounted`), jamais au `setup`.
  it('Scenario: actions_dans_la_coquille_reelle — le bouton de ContextActions est dans #ctx-actions, y compris après un passage IDE → hors IDE', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async () => json({}));

    const Ecran = defineComponent({
      components: { ContextActions },
      template: '<div><ContextActions><button data-test="x">x</button></ContextActions></div>',
    });
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        {
          path: '/p/:projectName/s/:sandboxName',
          name: 'ide',
          component: { template: '<div>Ide</div>' },
          props: true,
        },
        { path: '/ctx', name: 'ctx', component: Ecran },
        { path: '/:pathMatch(.*)*', component: { template: '<div/>' } },
      ],
    });

    const host = document.createElement('div');
    document.body.append(host);
    const wrapper = mount(App, { global: { plugins: [router] }, attachTo: host });
    try {
      await router.push('/ctx');
      await router.isReady();
      await settle();
      expect(
        document.querySelector('#ctx-actions [data-test="x"]'),
        'le bouton est dans l\'emplacement de la barre',
      ).not.toBeNull();
      expect(
        wrapper.find('.app-content [data-test="x"]').exists(),
        'pas dans la région de contenu',
      ).toBe(false);

      // Passage de la route IDE à une route hors IDE : écran et barre montés dans le
      // même rendu — la cible est quand même trouvée.
      await router.push('/p/foo/s/bar');
      await settle();
      await router.push('/ctx');
      await settle();
      expect(
        document.querySelector('#ctx-actions [data-test="x"]'),
        'le bouton est toujours dans l\'emplacement de la barre',
      ).not.toBeNull();
    } finally {
      wrapper.unmount();
      host.remove();
    }
  });

  // Scenario « vue_de_sandbox_garde_la_barre » (layout.sdd) : la vue de sandbox
  // n'a pas de barre propre — AppNav y est affichée comme sur les autres routes,
  // aucune classe de coquille ne la masque (la feuille plein écran de l'assistant
  // s'arrête au-dessus d'elle via --nav-h ; cf. shell.guard.spec.ts).
  it('Scenario: vue_de_sandbox_garde_la_barre — la vue de sandbox garde AppNav, aucune classe ne la masque', async () => {
    const wrapper = mountApp();
    await wrapper.vm.$router.push('/p/foo/s/bar/overview');
    expect(wrapper.findComponent(AppNav).exists()).toBe(true);
    expect(wrapper.find('nav[aria-label="Navigation principale"]').exists()).toBe(true);
    expect(
      wrapper.find('.shell-app').classes(),
      'aucune classe de coquille ne masque la barre sur cette route',
    ).not.toContain('shell-app--own-bar');
    // Comparaison avec une autre route hors IDE : même rendu de barre.
    await wrapper.vm.$router.push('/');
    expect(wrapper.findComponent(AppNav).exists()).toBe(true);
    expect(wrapper.find('.shell-app').classes()).not.toContain('shell-app--own-bar');
  });

  // Rail (layout.sdd, « Rail ») : App.vue charge les listes de projets et de sandboxes au
  // montage et les passe à AppNav ; un échec laisse des listes vides, jamais une erreur.
  const json = (body: unknown): Response =>
    new Response(JSON.stringify(body), { status: 200, headers: { 'Content-Type': 'application/json' } });

  const settle = async (): Promise<void> => {
    for (let i = 0; i < 4; i += 1) await new Promise((resolve) => setTimeout(resolve, 0));
  };

  function dashboardView(title: string): DashboardView {
    return {
      id: null,
      screen: 'test',
      kind: 'default',
      title,
      layout: { columns: 12 },
      widgets: [],
    };
  }

  it('Rail : au montage, charge GET /api/projects et GET /api/sandboxes et passe les noms à AppNav', async () => {
    const spy = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown) => {
      const url = typeof input === 'string' ? input : String(input);
      if (url === '/api/projects') {
        return json([{ metadata: { name: 'vynil' } }, { metadata: { name: 'kuberest' } }]);
      }
      if (url === '/api/sandboxes') {
        return json([
          { metadata: { name: 'base' }, spec: { project: 'vanyline' } },
          { metadata: { name: 'dev' }, spec: { project: 'vynil' } },
        ]);
      }
      return json({});
    });

    const wrapper = mountApp();
    await settle();

    const nav = wrapper.findComponent(AppNav);
    expect(nav.props('projects')).toEqual(['vynil', 'kuberest']);
    expect(nav.props('sandboxes')).toEqual([
      { project: 'vanyline', name: 'base' },
      { project: 'vynil', name: 'dev' },
    ]);
    spy.mockRestore();
  });

  it('Rail : un échec de chargement laisse des listes vides, sans erreur affichée', async () => {
    const spy = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown) => {
      const url = typeof input === 'string' ? input : String(input);
      if (url === '/api/projects' || url === '/api/sandboxes') {
        return new Response(JSON.stringify({ error: 'boom' }), {
          status: 500,
          headers: { 'Content-Type': 'application/json' },
        });
      }
      return json({});
    });

    const wrapper = mountApp();
    await settle();

    const nav = wrapper.findComponent(AppNav);
    expect(nav.props('projects')).toEqual([]);
    expect(nav.props('sandboxes')).toEqual([]);
    expect(wrapper.find('[role="alert"]').exists()).toBe(false);
    spy.mockRestore();
  });

  it('Rail : ne recharge pas les listes à chaque navigation (une seule fois au montage)', async () => {
    let projectsCalls = 0;
    const spy = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown) => {
      const url = typeof input === 'string' ? input : String(input);
      if (url === '/api/projects') {
        projectsCalls += 1;
        return json([{ metadata: { name: 'vynil' } }]);
      }
      if (url === '/api/sandboxes') return json([]);
      return json({});
    });

    const wrapper = mountApp();
    await settle();
    await wrapper.vm.$router.push('/settings');
    await settle();
    await wrapper.vm.$router.push('/p/foo');
    await settle();

    expect(projectsCalls).toBe(1);
    spy.mockRestore();
  });

  // Scénario « navigation entre écrans » de router.sdd (et DashboardScreen.sdd) : les
  // quatre routes de tableau montent le MÊME composant ; App.vue les clé par
  // route.fullPath, donc chaque changement de requête remonte l'écran — tableau résolu,
  // titre et données sont ceux de la nouvelle route. Les autres routes (IDE compris) ne
  // sont jamais remontées par un changement de requête.

  it('Scenario: navigation entre écrans de tableau — de / vers /p/a puis /p/a/s/x/overview, l\'écran change à chaque étape (vrai routeur)', async () => {
    const spy = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
      const method = (init?.method ?? 'GET').toUpperCase();
      const url = typeof input === 'string' ? input : String(input);
      if (method === 'GET' && url.startsWith('/api/v1/dashboards/resolve')) {
        if (url.includes('scope=home')) return json({ origin: 'default', dashboard: dashboardView('Accueil') });
        if (url.includes('scope=project') && url.includes('project=a')) {
          return json({ origin: 'default', dashboard: dashboardView('Projet a') });
        }
        if (url.includes('scope=sandbox') && url.includes('sandbox=x')) {
          return json({ origin: 'default', dashboard: dashboardView('Vue de la sandbox x') });
        }
      }
      return new Response('<!doctype html><html></html>', {
        status: 200,
        headers: { 'Content-Type': 'text/html' },
      });
    });

    // Le VRAI routeur : les routes réelles de router.ts (celles de l'application).
    const router = createRouter({ history: createMemoryHistory(), routes });
    const wrapper = mount(App, { global: { plugins: [router] } });

    await router.push('/');
    await router.isReady();
    await settle();
    // Le titre est porté par le fil d'Ariane de la barre de contexte (Scenario
    // `barre_de_contexte_unique` de shell.sdd : aucun h1 de l'écran ne répète le
    // dernier segment). Le dernier segment est lu depuis la route.
    const breadcrumbTitle = (): string => wrapper.get('nav.breadcrumb .current').text();
    expect(breadcrumbTitle(), 'titre au fil d\'Ariane sur /').toBe('Accueil');
    expect(wrapper.find('[data-test="screen-title"]').exists(), 'aucun h1 d\'écran').toBe(false);
    const home = wrapper.findComponent(DashboardScreen).vm;

    await router.push('/p/a');
    await settle();
    expect(breadcrumbTitle(), 'le dernier segment suit la route').toBe('a');
    const project = wrapper.findComponent(DashboardScreen).vm;
    expect(project, 'l\'écran projet est un NOUVEL montage (clé de route)').not.toBe(home);

    await router.push('/p/a/s/x/overview');
    await settle();
    expect(breadcrumbTitle(), 'le dernier segment suit la route').toBe('x');
    const sandbox = wrapper.findComponent(DashboardScreen).vm;
    expect(sandbox, 'l\'écran sandbox est un NOUVEAU montage (clé de route)').not.toBe(project);

    // Trois résolutions : une par écran atteint.
    const resolves = spy.mock.calls.filter(([url]) => String(url).startsWith('/api/v1/dashboards/resolve'));
    expect(resolves).toHaveLength(3);
    spy.mockRestore();
  });

  // Scenario « changer de sandbox depuis l'IDE remonte la coquille » (ide.sdd) :
  // la route IDE est clée par le projet et la sandbox de la route (pas par la
  // requête) — passer de la sandbox `a` à la sandbox `b` remonte la coquille
  // (connexions, contexte de données, explorateur) ; un changement de la seule
  // query (le fichier ouvert, `file=`) ne la remonte pas.
  it("Scenario: changer de sandbox depuis l'IDE remonte la coquille ; un changement de la seule query ne la remonte pas", async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async () => json({}));

    const mounts: string[] = [];
    const unmounts: string[] = [];
    const IdeStub = defineComponent({
      name: 'IdeStub',
      props: { projectName: String, sandboxName: String },
      setup(props) {
        mounts.push(`${props.projectName}/${props.sandboxName}`);
        onUnmounted(() => {
          unmounts.push(`${props.projectName}/${props.sandboxName}`);
        });
        return () => h('div', { class: 'ide-stub' }, `IdeShell ${props.sandboxName}`);
      },
    });
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/p/:projectName/s/:sandboxName', name: 'ide', component: IdeStub, props: true },
        { path: '/:pathMatch(.*)*', component: { template: '<div/>' } },
      ],
    });
    const wrapper = mount(App, { global: { plugins: [router] } });
    try {
      await router.push('/p/foo/s/a');
      await router.isReady();
      await settle();
      expect(mounts, 'la coquille de `a` est montée').toEqual(['foo/a']);

      // Un changement de la seule query (le fichier ouvert) : la coquille n'est
      // PAS remontée — c'est la même instance.
      await router.push('/p/foo/s/a?file=src/main.rs');
      await settle();
      expect(mounts, 'la query seule ne remonte pas la coquille').toEqual(['foo/a']);
      expect(unmounts, 'aucun démontage pour la query seule').toEqual([]);

      // Passage à une autre sandbox : la coquille EST remontée pour `b`
      // (nouvelle instance, l'ancienne démontée).
      await router.push('/p/foo/s/b');
      await settle();
      expect(mounts, 'passer de `a` à `b` remonte la coquille').toEqual(['foo/a', 'foo/b']);
      expect(unmounts, 'la coquille de `a` est démontée').toEqual(['foo/a']);
      expect(wrapper.get('.ide-stub').text()).toBe('IdeShell b');
    } finally {
      wrapper.unmount();
      vi.restoreAllMocks();
    }
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });
});
