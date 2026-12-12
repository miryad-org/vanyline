import { createMemoryHistory, createRouter } from 'vue-router';
import { mount } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { DashboardView, Resolved, Widget } from '@vanyline/protocol';
import DashboardScreen from './DashboardScreen.vue';
import ScreenContextBar from './ScreenContextBar.vue';
import ContextChat from '../ContextChat.vue';

// Scenarios de DashboardScreen.sdd. `ContextChat` est remplacé par une souche qui
// compte ses montages : le Scenario « le chat survit au tableau éphémère » vérifie
// l'IDENTITÉ du composant monté (même instance avant, pendant et après).

const chatStub = vi.hoisted(() => ({ mounts: 0 }));
vi.mock('../ContextChat.vue', async () => {
  const { defineComponent, h } = await import('vue');
  return {
    default: defineComponent({
      name: 'ContextChatStub',
      props: {
        kind: { type: String, default: '' },
        data: { type: Object, default: () => ({}) },
      },
      emits: ['turn-finished', 'update:session'],
      setup() {
        chatStub.mounts += 1;
        return () => h('div', { 'data-test': 'context-chat-stub' });
      },
    }),
  };
});

type Responder = (method: string, url: string, init?: RequestInit) => Response | Promise<Response> | undefined;

function setupFetch(respond: Responder) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
    const method = (init?.method ?? 'GET').toUpperCase();
    const url = typeof input === 'string' ? input : String(input);
    const res = respond(method, url, init);
    if (res !== undefined) return res;
    // Fallback SPA de l'app (comme dashboardClient.spec.ts) : une URL erronée rend
    // une page HTML en 200 et ne peut donc pas passer inaperçue.
    return new Response('<!doctype html><html></html>', {
      status: 200,
      headers: { 'Content-Type': 'text/html' },
    });
  });
}

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

function widget(id: string, type: string, text?: string): Widget {
  return { id, type, config: text === undefined ? {} : { text }, x: 0, y: 0, w: 6, h: 4 };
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

const settle = async (rounds = 6): Promise<void> => {
  for (let i = 0; i < rounds; i += 1) await new Promise((resolve) => setTimeout(resolve, 0));
};

function setViewportWidth(px: number): void {
  Object.defineProperty(window, 'innerWidth', { value: px, configurable: true, writable: true });
}

function makeRouter() {
  return createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/', name: 'home', component: { render: () => null } },
      { path: '/p/:projectName', name: 'project', component: { render: () => null }, props: true },
      // Route utilisée par le lien « Ouvrir l'IDE » du bandeau de contexte
      // (ScreenContextBar.sdd : routes nommées, noms encodés par vue-router).
      { path: '/p/:projectName/s/:sandboxName', name: 'ide', component: { render: () => null }, props: true },
    ],
  });
}

async function mountScreen(props: Record<string, unknown>) {
  const router = makeRouter();
  await router.push('/');
  await router.isReady();
  const wrapper = mount(DashboardScreen, {
    props: props as unknown as InstanceType<typeof DashboardScreen>['$props'],
    global: { plugins: [router] },
  });
  await settle();
  return { wrapper, router };
}

beforeEach(() => {
  chatStub.mounts = 0;
  setViewportWidth(1024);
});

afterEach(() => {
  vi.restoreAllMocks();
  setViewportWidth(1024);
});

describe('DashboardScreen', () => {
  it('Scenario: accueil par défaut — le tableau par défaut avec l\'origine « par défaut »', async () => {
    const resolved: Resolved = {
      origin: 'default',
      dashboard: view({
        screen: 'home',
        title: 'Accueil',
        widgets: [widget('p', 'projects'), widget('chat', 'chat')],
      }),
    };
    const spy = setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/dashboards/resolve?scope=home') return json(resolved);
      if (method === 'GET' && url === '/api/projects') return json([]);
      if (method === 'GET' && url === '/api/sandboxes') return json([]);
      return undefined;
    });
    const { wrapper } = await mountScreen({ scope: 'home' });

    expect(
      spy.mock.calls.some(([url]) => String(url) === '/api/dashboards/resolve?scope=home'),
      'la résolution de l\'écran est demandée',
    ).toBe(true);
    expect(wrapper.text()).toContain('Accueil');
    expect(wrapper.get('[data-test="origin-badge"]').text()).toContain('par défaut');
    // Le widget chat du tableau par défaut est monté (emplacement du chat de l'écran).
    expect(wrapper.findComponent(ContextChat).exists()).toBe(true);
  });

  it('Scenario: personnalisation puis retour aux défauts — la personnalisation est supprimée et le défaut rendu', async () => {
    let custom = true;
    const spy = setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/dashboards/resolve?scope=project&project=foo') {
        return json(
          custom
            ? ({
                origin: 'custom',
                dashboard: view({
                  id: 7,
                  kind: 'custom',
                  title: 'Mon tableau',
                  widgets: [widget('m', 'markdown', 'note')],
                }),
              } satisfies Resolved)
            : ({
                origin: 'default',
                dashboard: view({ title: 'Défaut', widgets: [widget('m', 'markdown', 'note')] }),
              } satisfies Resolved),
        );
      }
      if (method === 'DELETE' && url === '/api/v1/dashboards/7') return new Response(null, { status: 204 });
      return undefined;
    });
    const { wrapper } = await mountScreen({ scope: 'project', projectName: 'foo' });

    expect(wrapper.text()).toContain('Mon tableau');
    expect(wrapper.get('[data-test="origin-badge"]').text()).toContain('personnalisé');

    // « Rendre les défauts » : confirmation puis suppression de la personnalisation.
    await wrapper.get('[data-test="btn-reset"]').trigger('click');
    await settle();
    custom = false;
    await wrapper.get('[data-test="btn-reset-confirm"]').trigger('click');
    await settle();

    expect(
      spy.mock.calls.some(
        ([url, init]) => String(url) === '/api/v1/dashboards/7' && (init?.method ?? 'GET') === 'DELETE',
      ),
      'resetToDefault supprime la ligne de personnalisation',
    ).toBe(true);
    expect(wrapper.text()).toContain('Défaut');
    expect(wrapper.get('[data-test="origin-badge"]').text()).toContain('par défaut');
  });

  it('Scenario: tableau complémentaire — lu par identifiant, avec Renommer et Supprimer', async () => {
    const row = {
      id: 42,
      screen: 'project/foo',
      kind: 'complementary',
      title: 'Ops',
      body: { layout: { columns: 12 }, widgets: [widget('m', 'markdown', 'ops')] },
    };
    const spy = setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/dashboards/42') return json(row);
      if (method === 'PUT' && url === '/api/v1/dashboards/42') return json({ ...row, title: 'Renommé' });
      if (method === 'DELETE' && url === '/api/v1/dashboards/42') return new Response(null, { status: 204 });
      return undefined;
    });
    const { wrapper, router } = await mountScreen({
      scope: 'complementary',
      projectName: 'foo',
      dashboardId: 42,
    });

    expect(
      spy.mock.calls.some(([url]) => String(url) === '/api/v1/dashboards/42'),
      'le tableau complémentaire est lu par son identifiant',
    ).toBe(true);
    expect(wrapper.text()).toContain('Ops');
    expect(wrapper.find('[data-test="btn-reset"]').exists(), 'pas de « Rendre les défauts »').toBe(false);
    expect(wrapper.find('[data-test="btn-rename"]').exists()).toBe(true);
    expect(wrapper.find('[data-test="btn-delete"]').exists()).toBe(true);

    // Renommer : PUT du titre, l'en-tête suit.
    await wrapper.get('[data-test="btn-rename"]').trigger('click');
    await wrapper.get('[data-test="rename-input"]').setValue('Renommé');
    await wrapper.get('[data-test="btn-rename-confirm"]').trigger('click');
    await settle();
    expect(wrapper.get('[data-test="screen-title"]').text()).toContain('Renommé');

    // Supprimer : DELETE puis retour à l'écran du projet.
    await wrapper.get('[data-test="btn-delete"]').trigger('click');
    await wrapper.get('[data-test="btn-delete-confirm"]').trigger('click');
    await settle();
    expect(router.currentRoute.value.path).toBe('/p/foo');
  });

  it('Scenario: écran impossible — un message explicite et un retour à l\'accueil', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url.startsWith('/api/dashboards/resolve')) {
        return json({ error: 'VNL-APP-DSH-010: écran impossible' }, 400);
      }
      return undefined;
    });
    const { wrapper, router } = await mountScreen({ scope: 'project', projectName: 'foo' });

    const impossible = wrapper.get('[data-test="screen-impossible"]');
    expect(impossible.text()).toContain('VNL-APP-DSH-010');
    expect(impossible.text()).toContain('écran impossible');

    await wrapper.get('[data-test="btn-home"]').trigger('click');
    await settle();
    expect(router.currentRoute.value.path).toBe('/');
  });

  it('Scenario: tableau éphémère — rendu à la place des widgets, aucune requête d\'écriture', async () => {
    const spy = setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/dashboards/resolve?scope=project&project=foo') {
        return json({
          origin: 'default',
          dashboard: view({ title: 'Écran', widgets: [widget('m', 'markdown', 'note écran')] }),
        } satisfies Resolved);
      }
      return undefined;
    });
    const { wrapper } = await mountScreen({ scope: 'project', projectName: 'foo' });
    expect(wrapper.text()).toContain('note écran');

    const ephemeral = view({
      kind: 'ephemeral',
      title: 'Éphémère',
      widgets: [widget('e', 'markdown', 'note éphémère')],
    });
    await wrapper.setProps({ ephemeral });
    await settle();

    expect(wrapper.text()).toContain('note éphémère');
    expect(wrapper.text()).not.toContain('note écran');
    expect(wrapper.find('[data-test="ephemeral-bar"]').exists()).toBe(true);
    expect(
      spy.mock.calls.every(([, init]) => (init?.method ?? 'GET') === 'GET'),
      'aucune requête d\'écriture n\'est émise',
    ).toBe(true);

    await wrapper.get('[data-test="btn-back-dashboard"]').trigger('click');
    expect(wrapper.emitted('exit-ephemeral')).toHaveLength(1);
  });

  it('Scenario: le chat survit au tableau éphémère — le même ContextChat du début à la fin', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/dashboards/resolve?scope=project&project=foo') {
        return json({
          origin: 'default',
          dashboard: view({
            title: 'Écran',
            widgets: [widget('chat', 'chat'), widget('m', 'markdown', 'note')],
          }),
        } satisfies Resolved);
      }
      return undefined;
    });
    const { wrapper } = await mountScreen({ scope: 'project', projectName: 'foo' });

    const before = wrapper.findComponent(ContextChat);
    expect(before.exists()).toBe(true);
    const instance = before.vm;
    const montages = chatStub.mounts;
    expect(montages).toBe(1);

    const ephemeral = view({
      kind: 'ephemeral',
      title: 'Éphémère',
      widgets: [widget('e', 'markdown', 'éphémère')],
    });
    await wrapper.setProps({ ephemeral });
    await settle();

    // Le chat reste monté À CÔTÉ du tableau éphémère, sans être recréé.
    const during = wrapper.findComponent(ContextChat);
    expect(during.exists()).toBe(true);
    expect(during.vm).toBe(instance);
    expect(chatStub.mounts).toBe(montages);
    expect(wrapper.find('[data-test="chat-slot"]').exists()).toBe(true);
    expect(wrapper.text()).toContain('éphémère');

    await wrapper.get('[data-test="btn-back-dashboard"]').trigger('click');
    await wrapper.setProps({ ephemeral: undefined });
    await settle();

    const after = wrapper.findComponent(ContextChat);
    expect(after.exists()).toBe(true);
    expect(after.vm).toBe(instance);
    expect(chatStub.mounts).toBe(montages);
  });

  it('Scenario: mobile — widgets empilés, aucun défilement de la page', async () => {
    setViewportWidth(360);
    setupFetch((method, url) => {
      if (method === 'GET' && url.startsWith('/api/dashboards/resolve')) {
        return json({
          origin: 'default',
          dashboard: view({
            screen: 'home',
            title: 'Accueil',
            widgets: [widget('a', 'markdown', 'a'), widget('b', 'markdown', 'b')],
          }),
        } satisfies Resolved);
      }
      return undefined;
    });
    const { wrapper } = await mountScreen({ scope: 'home' });

    const root = wrapper.get('[data-test="dashboard-screen"]');
    // La page ne défile jamais.
    expect(root.attributes('style')).toContain('overflow: hidden');
    const body = wrapper.get('[data-test="screen-body"]');
    // Empilement sous 768 px.
    expect(body.attributes('style')).toContain('flex-direction: column');
    const grid = wrapper.get('[data-test="dashboard-grid"]');
    expect(grid.attributes('style')).toContain('grid-template-columns: minmax(0, 1fr)');
  });

  it('Bandeau de contexte — monté sur les écrans project et sandbox au-dessus de l\'en-tête du tableau, absent de l\'accueil', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url.startsWith('/api/dashboards/resolve')) {
        return json({
          origin: 'default',
          dashboard: view({ title: 'Écran', widgets: [widget('m', 'markdown', 'note')] }),
        } satisfies Resolved);
      }
      return undefined;
    });

    const { wrapper: projet } = await mountScreen({ scope: 'project', projectName: 'foo' });
    expect(projet.findComponent(ScreenContextBar).exists(), 'écran projet').toBe(true);
    // Au-dessus de l'en-tête du tableau.
    const headers = projet.findAll('header');
    expect(headers[0]?.attributes('data-test'), 'le bandeau précède l\'en-tête').toBe('context-bar');

    const { wrapper: sandbox } = await mountScreen({ scope: 'sandbox', projectName: 'foo', sandboxName: 'sb1' });
    expect(sandbox.findComponent(ScreenContextBar).exists(), 'écran sandbox').toBe(true);

    const { wrapper: accueil } = await mountScreen({ scope: 'home' });
    expect(accueil.findComponent(ScreenContextBar).exists(), 'accueil sans bandeau').toBe(false);
  });

  it('Scenario: geste d\'en-tête en échec — le message du serveur est affiché dans l\'écran, aucune exception non gérée', async () => {
    const row = {
      id: 42,
      screen: 'project/foo',
      kind: 'complementary',
      title: 'Ops',
      body: { layout: { columns: 12 }, widgets: [widget('m', 'markdown', 'ops')] },
    };
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/dashboards/42') return json(row);
      if (method === 'PUT' && url === '/api/v1/dashboards/42') {
        return json({ error: 'VNL-APP-DSH-012: titre refusé' }, 500);
      }
      if (method === 'DELETE' && url === '/api/v1/dashboards/42') {
        return json({ error: 'VNL-APP-DSH-013: suppression refusée' }, 500);
      }
      return undefined;
    });

    // Renommage refusé : le message du serveur s'affiche dans l'écran.
    const { wrapper: renommage } = await mountScreen({
      scope: 'complementary',
      projectName: 'foo',
      dashboardId: 42,
    });
    await renommage.get('[data-test="btn-rename"]').trigger('click');
    await renommage.get('[data-test="rename-input"]').setValue('Renommé');
    await renommage.get('[data-test="btn-rename-confirm"]').trigger('click');
    await settle();
    expect(renommage.get('[data-test="screen-action-error"]').text()).toContain('titre refusé');

    // Suppression refusée : idem, dans un écran neuf (le formulaire de renommage
    // refusé reste ouvert — pas de bouton de suppression pendant ce temps).
    const { wrapper: suppression } = await mountScreen({
      scope: 'complementary',
      projectName: 'foo',
      dashboardId: 42,
    });
    await suppression.get('[data-test="btn-delete"]').trigger('click');
    await suppression.get('[data-test="btn-delete-confirm"]').trigger('click');
    await settle();
    expect(suppression.get('[data-test="screen-action-error"]').text()).toContain('suppression refusée');
  });

  it('Scenario: fin de tour de chat — les workflows et les runs sont relus, sans squelette entre-temps', async () => {
    let lectureRuns = 0;
    // Remplacé par le responder dès que la relecture des runs est retenue (exécuteur
    // synchrone) : le test la relâche à la fin.
    let relancer: (res: Response) => void = () => {};
    const spy = setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/dashboards/resolve?scope=sandbox&sandbox=sb1') {
        return json({
          origin: 'default',
          dashboard: view({
            screen: 'sandbox/sb1',
            title: 'Vue de sb1',
            widgets: [widget('chat', 'chat'), widget('wf', 'workflows'), widget('runs', 'runs')],
          }),
        } satisfies Resolved);
      }
      if (method === 'GET' && url === '/api/projects/demo/workflows') return json([]);
      if (method === 'GET' && url === '/api/sandboxes/sb1/runs?limit=50&since=14') {
        lectureRuns += 1;
        if (lectureRuns === 1) return json([]);
        // Relecture retenue : on observe l'affichage PENDANT qu'elle est en cours.
        return new Promise<Response>((resolve) => {
          relancer = (res) => resolve(res);
        });
      }
      return undefined;
    });
    const { wrapper } = await mountScreen({ scope: 'sandbox', projectName: 'demo', sandboxName: 'sb1' });

    // Les clés workflows et runs sont lues une fois.
    const nb = (url: string): number => spy.mock.calls.filter(([u]) => u === url).length;
    expect(nb('/api/projects/demo/workflows')).toBe(1);
    expect(nb('/api/sandboxes/sb1/runs?limit=50&since=14')).toBe(1);
    expect(wrapper.findComponent(ContextChat).exists()).toBe(true);

    // Fin de tour : le chat relaie, l'écran relit workflows et runs — SANS squelette.
    wrapper.findComponent(ContextChat).vm.$emit('turn-finished');
    await settle();
    expect(nb('/api/projects/demo/workflows'), 'workflows relu').toBe(2);
    expect(nb('/api/sandboxes/sb1/runs?limit=50&since=14'), 'runs relus').toBe(2);
    expect(wrapper.text(), 'les runs gardent leur contenu pendant la relecture').toContain('Aucun run.');
    expect(wrapper.find('[data-test="screen-loading"]').exists()).toBe(false);

    relancer?.(json([]));
    await settle();
    expect(nb('/api/sandboxes/sb1/runs?limit=50&since=14')).toBe(2);
  });
});