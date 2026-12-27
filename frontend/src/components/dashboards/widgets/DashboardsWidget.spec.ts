import { defineComponent, h } from 'vue';
import { mount } from '@vue/test-utils';
import { createMemoryHistory, createRouter } from 'vue-router';
import { afterEach, describe, expect, it, vi } from 'vitest';
import DashboardsWidget from './DashboardsWidget.vue';
import { provideDashboardData, type DashboardContext } from '../useDashboardData';

// Scenarios de DashboardsWidget.sdd. Le widget liste les tableaux COMPLÉMENTAIRES du
// projet via `dashboardClient.listComplementary` (résolution puis CRUD `dashboards`) :
// monté sous un hôte qui fournit le store, branché sur un `fetch` mocké imitant l'app
// (résolution + ressource miryad-core `/api/v1/dashboards`).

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

const settle = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

/** Ligne `miryad_dashboards` (forme `body` : seul le client la connaît). */
function row(id: number, title: string) {
  return {
    id,
    screen: 'p-demo',
    kind: 'complementary',
    title,
    body: { layout: { columns: 12 }, widgets: [] },
  };
}

function paged(items: unknown[]) {
  return { items, page: 1, per_page: 50, total_items: items.length, total_pages: 1 };
}

function createTestRouter() {
  return createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/', component: { template: '<div/>' } },
      { path: '/p/:projectName/d/:id', component: { template: '<div/>' } },
      { path: '/:pathMatch(.*)*', component: { template: '<div/>' } },
    ],
  });
}

/** Monte le widget sous un hôte qui fournit les données du tableau (racine d'écran). */
function mountWidget(context: DashboardContext = {}) {
  const router = createTestRouter();
  const Host = defineComponent({
    setup() {
      provideDashboardData(context);
      return () => h(DashboardsWidget, { config: {}, project: context.project });
    },
  });
  return { wrapper: mount(Host, { global: { plugins: [router] } }), router };
}

afterEach(() => {
  vi.restoreAllMocks();
  for (const dialog of document.body.querySelectorAll('[role="dialog"]')) dialog.remove();
});

describe('DashboardsWidget', () => {
  it('Scenario: lister et ouvrir — deux tableaux complémentaires, l\'ouverture mène à /p/demo/d/<id>', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url.startsWith('/api/v1/dashboards/resolve')) {
        return json({
          origin: 'default',
          dashboard: {
            id: null,
            screen: 'p-demo',
            kind: 'default',
            title: 'Projet demo',
            layout: { columns: 12 },
            widgets: [],
          },
        });
      }
      if (method === 'GET' && url.startsWith('/api/v1/dashboards?')) {
        return json(paged([row(11, 'Revue'), row(12, 'Suivi')]));
      }
      return undefined;
    });

    const { wrapper, router } = mountWidget({ project: 'demo' });
    await settle();

    const entrees = wrapper.findAll('[data-test="dashboard-entry"]');
    expect(entrees).toHaveLength(2);
    expect(wrapper.text()).toContain('Revue');
    expect(wrapper.text()).toContain('Suivi');

    await entrees[0]!.get('[data-test="dashboard-open"]').trigger('click');
    await settle();
    expect(router.currentRoute.value.path).toBe('/p/demo/d/11');
  });

  it('Scenario: créer, renommer, supprimer — trois requêtes (création, PUT du titre, suppression) et liste rechargée', async () => {
    const requetes: string[] = [];
    setupFetch((method, url) => {
      requetes.push(`${method} ${url.split('?')[0]}`);
      if (method === 'GET' && url.startsWith('/api/v1/dashboards/resolve')) {
        return json({
          origin: 'default',
          dashboard: {
            id: null,
            screen: 'p-demo',
            kind: 'default',
            title: 'Projet demo',
            layout: { columns: 12 },
            widgets: [],
          },
        });
      }
      if (method === 'GET' && url.startsWith('/api/v1/dashboards?')) {
        // Création : la liste rend le nouveau tableau ; sinon vide.
        return json(paged(created ? [row(21, 'Revue')] : []));
      }
      if (method === 'POST' && url === '/api/v1/dashboards') {
        created = true;
        return json(row(21, 'Revue'), 201);
      }
      if (method === 'GET' && url === '/api/v1/dashboards/21') {
        return json(row(21, renamed ? 'Revue b' : 'Revue'));
      }
      if (method === 'PUT' && url === '/api/v1/dashboards/21') {
        renamed = true;
        return json(row(21, 'Revue b'));
      }
      if (method === 'DELETE' && url === '/api/v1/dashboards/21') {
        return new Response(null, { status: 204 });
      }
      return undefined;
    });
    let created = false;
    let renamed = false;

    const { wrapper } = mountWidget({ project: 'demo' });
    await settle();

    // Création : « Revue » (déclenchée par le bouton « + » de l'en-tête).
    await wrapper.get('button[aria-label="Nouveau dashboard"]').trigger('click');
    await settle();
    let dialog = document.querySelector('[role="dialog"]')!;
    const titre = dialog.querySelector('[data-test="dashboard-title"]') as HTMLInputElement;
    titre.value = 'Revue';
    titre.dispatchEvent(new Event('input', { bubbles: true }));
    await (dialog.querySelector('[data-test="dashboard-create-submit"]') as HTMLElement).click();
    await settle();
    for (const d of document.body.querySelectorAll('[role="dialog"]')) d.remove();

    // Renommage.
    const entree = wrapper.get('[data-test="dashboard-entry"]');
    await entree.get('[data-test="dashboard-rename"]').trigger('click');
    await settle();
    dialog = document.querySelector('[role="dialog"]')!;
    const nouveau = dialog.querySelector('[data-test="dashboard-title"]') as HTMLInputElement;
    nouveau.value = 'Revue b';
    nouveau.dispatchEvent(new Event('input', { bubbles: true }));
    await (dialog.querySelector('[data-test="dashboard-rename-submit"]') as HTMLElement).click();
    await settle();
    for (const d of document.body.querySelectorAll('[role="dialog"]')) d.remove();

    // Suppression.
    await wrapper.get('[data-test="dashboard-delete"]').trigger('click');
    await settle();

    // Trois requêtes : création (POST), PUT du titre, suppression (DELETE).
    expect(requetes).toContain('POST /api/v1/dashboards');
    expect(requetes).toContain('PUT /api/v1/dashboards/21');
    expect(requetes).toContain('DELETE /api/v1/dashboards/21');
    // La liste a été rechargée après les mutations.
    expect(requetes.filter((r) => r === 'GET /api/v1/dashboards').length).toBeGreaterThanOrEqual(2);
  });

  it('Scenario: en-tête et vide du bloc — en-tête « Dashboards » avec « + », vide en UNE ligne, « dashboard » et non « tableau »', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url.startsWith('/api/v1/dashboards/resolve')) {
        return json({
          origin: 'default',
          dashboard: {
            id: null,
            screen: 'p-demo',
            kind: 'default',
            title: 'Projet demo',
            layout: { columns: 12 },
            widgets: [],
          },
        });
      }
      if (method === 'GET' && url.startsWith('/api/v1/dashboards?')) {
        return json(paged([]));
      }
      return undefined;
    });

    const { wrapper } = mountWidget({ project: 'demo' });
    await settle();

    // En-tête du bloc (WidgetHeader) : titre en h2.
    expect(wrapper.get('h2').text()).toBe('Dashboards');

    // Action d'ajout : bouton « + » nommé par aria-label et title.
    const add = wrapper.get('button[aria-label="Nouveau dashboard"]');
    expect(add.text()).toBe('+');
    expect(add.attributes('title')).toBe('Nouveau dashboard');

    // Le vide tient en UNE ligne discrète, sans grand cadre.
    const vide = wrapper.get('[data-test="dashboards-empty"]');
    expect(vide.text()).toContain('Aucun dashboard');
    expect(vide.element.tagName).toBe('P');

    // Le mot « tableau » désignant un dashboard n'apparaît plus à l'écran.
    expect(wrapper.text().toLowerCase()).not.toContain('tableau');
  });
});