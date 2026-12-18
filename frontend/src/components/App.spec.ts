import { createMemoryHistory, createRouter } from 'vue-router';
import { mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { DashboardView } from '@vanyline/protocol';
import App from '../App.vue';
import MenuBar from './MenuBar.vue';
import StatusBar from './StatusBar.vue';
import AppNav from './shell/AppNav.vue';
import AppBreadcrumb from './AppBreadcrumb.vue';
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
    expect(wrapper.findComponent(StatusBar).props('workspace')).toBe('bar');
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

  it('vue de sandbox : la barre inférieure du shell est retirée sous md (barre à onglets propre)', async () => {
    const wrapper = mountApp();
    await wrapper.vm.$router.push('/p/foo/s/bar/overview');
    expect(wrapper.find('.shell-app').classes()).toContain('shell-app--own-bar');
    await wrapper.vm.$router.push('/');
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
      if (method === 'GET' && url.startsWith('/api/dashboards/resolve')) {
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
    expect(wrapper.get('[data-test="screen-title"]').text()).toBe('Accueil');
    const home = wrapper.findComponent(DashboardScreen).vm;

    await router.push('/p/a');
    await settle();
    expect(wrapper.get('[data-test="screen-title"]').text()).toBe('Projet a');
    const project = wrapper.findComponent(DashboardScreen).vm;
    expect(project, 'l\'écran projet est un NOUVEL montage (clé de route)').not.toBe(home);

    await router.push('/p/a/s/x/overview');
    await settle();
    expect(wrapper.get('[data-test="screen-title"]').text()).toBe('Vue de la sandbox x');
    const sandbox = wrapper.findComponent(DashboardScreen).vm;
    expect(sandbox, 'l\'écran sandbox est un NOUVEAU montage (clé de route)').not.toBe(project);

    // Trois résolutions : une par écran atteint.
    const resolves = spy.mock.calls.filter(([url]) => String(url).startsWith('/api/dashboards/resolve'));
    expect(resolves).toHaveLength(3);
    spy.mockRestore();
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });
});
