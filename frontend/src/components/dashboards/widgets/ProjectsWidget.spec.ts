import { defineComponent, h } from 'vue';
import { mount } from '@vue/test-utils';
import { createMemoryHistory, createRouter } from 'vue-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import ProjectsWidget from './ProjectsWidget.vue';
import { provideDashboardData, type DashboardContext } from '../useDashboardData';

// Scenarios de ProjectsWidget.sdd. Le widget lit ses données via `useDashboardData` :
// on le monte sous un hôte qui fournit le store (comme le fait un écran), avec le VRAI
// store branché sur un `fetch` mocké imitant l'app (listes /api/projects, /api/sandboxes).

// Le hub est mocké pour observer l'appel à `reconnectNow` après une création
// (contrat de l'ancien écran d'accueil : `creation_de_project_relance_le_hub`).
const hub = vi.hoisted(() => ({ reconnectNow: vi.fn() }));
vi.mock('../../../composables/useSandboxState', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../../composables/useSandboxState')>();
  return {
    ...actual,
    reconnectNow: hub.reconnectNow,
    registerProjectRefresh: vi.fn(),
    unregisterProjectRefresh: vi.fn(),
    registerRefresh: vi.fn(),
    unregisterRefresh: vi.fn(),
  };
});

type Responder = (method: string, url: string, init?: RequestInit) => Response | undefined;

function setupFetch(respond: Responder) {
  const spy = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
    const method = (init?.method ?? 'GET').toUpperCase();
    const url = typeof input === 'string' ? input : String(input);
    const res = respond(method, url, init);
    if (res !== undefined) return res;
    return new Response('<!doctype html><html></html>', {
      status: 200,
      headers: { 'Content-Type': 'text/html' },
    });
  });
  return spy;
}

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

const settle = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

function createTestRouter() {
  return createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/', component: { template: '<div/>' } },
      { path: '/p/:projectName', component: { template: '<div/>' } },
      { path: '/:pathMatch(.*)*', component: { template: '<div/>' } },
    ],
  });
}

/** Monte le widget sous un hôte qui fournit les données du tableau (racine d'écran),
 *  avec le routeur installé : le widget navigue lui-même vers l'écran du projet. */
function mountWidget(context: DashboardContext = {}, extraProps: Record<string, unknown> = {}) {
  const router = createTestRouter();
  const Host = defineComponent({
    setup() {
      provideDashboardData(context);
      return () => h(ProjectsWidget, { config: {}, ...extraProps });
    },
  });
  const wrapper = mount(Host, { global: { plugins: [router] } });
  return { wrapper, router };
}

function project(name: string, cloned: boolean | null, repoUrl = `https://git.test/${name}`) {
  return {
    metadata: { name },
    spec: { repoUrl },
    status: cloned === null ? null : { cloned },
  };
}

beforeEach(() => {
  hub.reconnectNow.mockClear();
});

afterEach(() => {
  vi.restoreAllMocks();
  // Téléport reka-ui : les dialogues quittent l'arborescence du composant.
  for (const dialog of document.body.querySelectorAll('[role="dialog"]')) dialog.remove();
});

describe('ProjectsWidget', () => {
  it('Scenario: projets en cartes — trois projets dont un en cours de clonage, trois cartes, aucun tableau', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects') {
        return json([project('alpha', true), project('beta', false), project('gamma', true)]);
      }
      if (method === 'GET' && url === '/api/sandboxes') {
        return json([
          { metadata: { name: 'sb-alpha' }, spec: { project: 'alpha' }, status: { phase: 'Running' } },
          { metadata: { name: 'sb-beta' }, spec: { project: 'beta' }, status: { phase: 'Suspended' } },
        ]);
      }
      return undefined;
    });

    const { wrapper } = mountWidget();
    await settle();

    const cartes = wrapper.findAll('[data-test="project-card"]');
    expect(cartes).toHaveLength(3);
    // Aucun élément `table` : les projets sont des cartes.
    expect(wrapper.find('table').exists()).toBe(false);

    // L'état de clonage est visible sur la carte concernée, avec un libellé texte.
    const carteBeta = cartes.find((c) => c.text().includes('beta'));
    expect(carteBeta).toBeDefined();
    expect(carteBeta!.text()).toContain('En cours');
    expect(carteBeta!.find('[role="progressbar"]').exists()).toBe(true);
    const carteAlpha = cartes.find((c) => c.text().includes('alpha'));
    // Jamais la couleur seule : chaque état porte un libellé.
    expect(carteAlpha!.text()).toContain('Cloné');
  });

  it('Scenario: création relance le flux — création réussie → reconnectNow() appelé une fois', async () => {
    let postedBody: Record<string, unknown> | null = null;
    const spy = setupFetch((method, url, init) => {
      if (method === 'GET' && url === '/api/projects') return json([]);
      if (method === 'GET' && url === '/api/sandboxes') return json([]);
      if (method === 'POST' && url === '/api/projects') {
        postedBody = JSON.parse(String(init?.body ?? '{}')) as Record<string, unknown>;
        return json({ metadata: { name: 'mon-projet' } }, 201);
      }
      return undefined;
    });

    const created = vi.fn();
    const { wrapper } = mountWidget({}, { onCreated: created });
    await settle();

    // Le bouton de création ouvre le formulaire (nom, dépôt).
    await wrapper.get('[data-test="project-create"]').trigger('click');
    await settle();
    const dialog = document.querySelector('[role="dialog"]');
    expect(dialog).toBeTruthy();
    const inputs = dialog!.querySelectorAll('input');
    const setInput = (el: Element, val: string) => {
      (el as HTMLInputElement).value = val;
      el.dispatchEvent(new Event('input', { bubbles: true }));
    };
    setInput(inputs[0]!, 'mon-projet');
    setInput(inputs[1]!, 'https://git.test/mon-projet');

    await (dialog!.querySelector('[data-test="project-create-submit"]') as HTMLElement).click();
    await settle();

    expect(postedBody).toEqual({
      name: 'mon-projet',
      repoUrl: 'https://git.test/mon-projet',
      defaultBranch: 'main',
    });
    expect(hub.reconnectNow).toHaveBeenCalledTimes(1);
    expect(created).toHaveBeenCalledTimes(1);
    // La liste des projets est relue après la création.
    expect(spy.mock.calls.filter(([url]) => url === '/api/projects').length).toBeGreaterThanOrEqual(2);
  });

  it('Scenario: branche par défaut — le formulaire envoie defaultBranch (vide = main)', async () => {
    let postedBody: Record<string, unknown> | null = null;
    const spy = setupFetch((method, url, init) => {
      if (method === 'GET' && url === '/api/projects') return json([]);
      if (method === 'GET' && url === '/api/sandboxes') return json([]);
      if (method === 'POST' && url === '/api/projects') {
        postedBody = JSON.parse(String(init?.body ?? '{}')) as Record<string, unknown>;
        return json({ metadata: { name: 'avec-branche' } }, 201);
      }
      return undefined;
    });

    const { wrapper } = mountWidget();
    await settle();

    // Le formulaire de création porte un champ « Branche par défaut ».
    await wrapper.get('[data-test="project-create"]').trigger('click');
    await settle();
    let dialog = document.querySelector('[role="dialog"]');
    expect(dialog).toBeTruthy();
    const labels = [...dialog!.querySelectorAll('label')].map((l) => l.textContent ?? '');
    expect(labels.some((l) => l.includes('Branche par défaut'))).toBe(true);
    const inputs = dialog!.querySelectorAll('input');
    const setInput = (el: Element, val: string) => {
      (el as HTMLInputElement).value = val;
      el.dispatchEvent(new Event('input', { bubbles: true }));
    };
    setInput(inputs[0]!, 'avec-branche');
    setInput(inputs[1]!, 'https://git.test/avec-branche');
    setInput(inputs[2]!, 'develop');
    await wrapper.vm.$nextTick();
    await (dialog!.querySelector('.pw-btn--create') as HTMLElement).click();
    await settle();

    expect(postedBody).toEqual({
      name: 'avec-branche',
      repoUrl: 'https://git.test/avec-branche',
      defaultBranch: 'develop',
    });

    // Champ laissé vide : la requête porte `main`.
    const wrapper2 = mountWidget().wrapper;
    await settle();
    await wrapper2.get('[data-test="project-create"]').trigger('click');
    await settle();
    dialog = document.querySelector('[role="dialog"]');
    expect(dialog).toBeTruthy();
    const inputs2 = dialog!.querySelectorAll('input');
    expect(inputs2).toHaveLength(3);
    setInput(inputs2[0]!, 'sans-branche');
    setInput(inputs2[1]!, 'https://git.test/sans-branche');
    await wrapper2.vm.$nextTick();
    await (dialog!.querySelector('.pw-btn--create') as HTMLElement).click();
    await settle();

    expect(postedBody).toEqual({
      name: 'sans-branche',
      repoUrl: 'https://git.test/sans-branche',
      defaultBranch: 'main',
    });
    spy.mockRestore();
  });

  it('Scenario: suppression refusée — le message du serveur est visible dans le widget', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects') return json([project('a-supprimer', true)]);
      if (method === 'GET' && url === '/api/sandboxes') return json([]);
      if (method === 'DELETE' && url === '/api/projects/a-supprimer') {
        return json({ error: 'VNL-APP-PRJ-004: suppression refusée par le serveur' }, 500);
      }
      return undefined;
    });

    const { wrapper } = mountWidget();
    await settle();

    // La suppression passe par le menu de la carte (bouton Supprimer).
    await wrapper.get('[data-test="project-delete"]').trigger('click');
    await settle();

    // Le message du serveur est affiché dans le widget — jamais dans une boîte fermée.
    const message = wrapper.get('[data-test="project-delete-error"]');
    expect(message.text()).toContain('suppression refusée par le serveur');
    // La carte est toujours là : le projet n'a pas été supprimé.
    expect(wrapper.get('[data-test="project-card"]').text()).toContain('a-supprimer');
  });

  it("Scenario: état vide — aucun projet : message d'état vide et bouton de création", async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects') return json([]);
      if (method === 'GET' && url === '/api/sandboxes') return json([]);
      return undefined;
    });

    const { wrapper } = mountWidget();
    await settle();

    expect(wrapper.get('[data-test="projects-empty"]').text()).toContain('Aucun projet');
    expect(wrapper.find('[data-test="project-create"]').exists()).toBe(true);
  });

  it('Scenario: ouvrir un projet — clic sur la carte : navigation vers /p/<nom encodé>, événement open émis', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects') {
        // Nom contenant un caractère réservé : la navigation doit l'encoder.
        return json([project('a?b c', true)]);
      }
      if (method === 'GET' && url === '/api/sandboxes') return json([]);
      return undefined;
    });

    const open = vi.fn();
    const { wrapper, router } = mountWidget({}, { onOpen: open });
    await settle();

    await wrapper.get('.pw-card__open').trigger('click');
    await settle();

    // Le widget navigue lui-même, avec le nom encodé.
    expect(router.currentRoute.value.path).toBe('/p/a%3Fb%20c');
    expect(router.currentRoute.value.params.projectName).toBe('a?b c');
    // L'événement `open` reste émis (contrat inchangé).
    expect(open).toHaveBeenCalledWith('a?b c');
  });

  it('Scenario: dernier fetch affiché — « Cloné » + âge relatif avec la date complète en title, puis « Cloné » seul sans lastFetch', async () => {
    // Âge figé : un fetch il y a 12 min (tâche 0.2.0, ProjectsWidget.sdd).
    const ilYa12Min = new Date(Date.now() - 12 * 60_000).toISOString();
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects') {
        return json([
          {
            ...project('avec-fetch', true),
            status: { cloned: true, lastFetch: ilYa12Min },
          },
          project('sans-fetch', true),
        ]);
      }
      if (method === 'GET' && url === '/api/sandboxes') return json([]);
      return undefined;
    });

    const { wrapper } = mountWidget();
    await settle();

    const cartes = wrapper.findAll('[data-test="project-card"]');
    const avec = cartes.find((c) => c.text().includes('avec-fetch'));
    expect(avec, 'carte avec lastFetch').toBeDefined();
    expect(avec!.text()).toContain('Cloné');
    // À côté de « Cloné » : l'âge relatif du dernier fetch, date complète en info-bulle.
    const age = avec!.get('[data-test="project-fetch-age"]');
    expect(age.text()).toContain('il y a 12 min');
    expect(age.attributes('title')).toBe(new Date(ilYa12Min).toLocaleString('fr-FR'));

    // Sans `lastFetch` : « Cloné » seul, rien de plus.
    const sans = cartes.find((c) => c.text().includes('sans-fetch'));
    expect(sans, 'carte sans lastFetch').toBeDefined();
    expect(sans!.text()).toContain('Cloné');
    expect(sans!.find('[data-test="project-fetch-age"]').exists()).toBe(false);
  });
});