import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { defineComponent, h } from 'vue';
import { mount } from '@vue/test-utils';
import { createMemoryHistory, createRouter } from 'vue-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import ProjectsWidget from './ProjectsWidget.vue';
import {
  provideDashboardData,
  type DashboardContext,
  type DashboardData,
} from '../useDashboardData';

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
 *  avec le routeur installé : le widget navigue lui-même vers l'écran du projet.
 *  Renvoie aussi le store fourni (`data`) : les tests l'appellent directement
 *  (`refreshAfterTurn()` pour le Scenario « rangement fait par l'agent »). */
function mountWidget(context: DashboardContext = {}, extraProps: Record<string, unknown> = {}) {
  const router = createTestRouter();
  let store: DashboardData | undefined;
  const Host = defineComponent({
    setup() {
      store = provideDashboardData(context);
      return () => h(ProjectsWidget, { config: {}, ...extraProps });
    },
  });
  const wrapper = mount(Host, { global: { plugins: [router] } });
  return { wrapper, router, data: store as DashboardData };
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

  it("Scenario: changer l'URL d'un dépôt depuis la carte — un PATCH {repoUrl} part, la carte montre la nouvelle URL ; sur refus, un message s'affiche dans la carte et la saisie est gardée", async () => {
    // Le projet `p1` d'URL `a` ; le responder tient l'état serveur à jour : un PATCH
    // réussi change l'URL lue par le rechargement des projets, le second est refusé.
    let repoUrl = 'a';
    let patchCount = 0;
    let patchUrl: string | null = null;
    let patchBody: Record<string, unknown> | null = null;
    setupFetch((method, url, init) => {
      if (method === 'GET' && url === '/api/projects') {
        return json([project('p1', true, repoUrl)]);
      }
      if (method === 'GET' && url === '/api/sandboxes') return json([]);
      if (method === 'PATCH' && url === '/api/projects/p1') {
        patchCount += 1;
        patchUrl = url;
        patchBody = JSON.parse(String(init?.body ?? '{}')) as Record<string, unknown>;
        if (patchCount === 2) {
          return json({ error: 'VNL-APP-PRJ-001: URL du dépôt refusée par le serveur' }, 422);
        }
        repoUrl = String(patchBody.repoUrl ?? repoUrl);
        return json(project('p1', true, repoUrl));
      }
      return undefined;
    });

    const { wrapper } = mountWidget();
    await settle();

    const carte = () => wrapper.get('[data-test="project-card"]');
    expect(carte().get('.pw-card__repo').text()).toBe('a');

    // Le menu de la carte offre « Changer l'URL du dépôt… » ; le champ est prérempli
    // de l'URL actuelle.
    await carte().get('[data-test="project-repo-edit"]').trigger('click');
    await settle();
    const champ = carte().get('[data-test="repo-edit-input"]');
    expect((champ.element as HTMLInputElement).value).toBe('a');

    // « Enregistrer » : un PATCH `{repoUrl: "b"}` part vers le projet.
    (champ.element as HTMLInputElement).value = 'b';
    await champ.trigger('input');
    await carte().get('[data-test="repo-edit-submit"]').trigger('click');
    await settle();

    expect(patchUrl).toBe('/api/projects/p1');
    expect(patchBody).toEqual({ repoUrl: 'b' });
    // Les projets sont rechargés : la carte montre la nouvelle URL.
    expect(carte().get('.pw-card__repo').text()).toBe('b');

    // Sur un refus : un message s'affiche dans la carte et la saisie est gardée.
    await carte().get('[data-test="project-repo-edit"]').trigger('click');
    await settle();
    const champ2 = carte().get('[data-test="repo-edit-input"]');
    (champ2.element as HTMLInputElement).value = 'c';
    await champ2.trigger('input');
    await carte().get('[data-test="repo-edit-submit"]').trigger('click');
    await settle();

    const erreur = carte().get('[data-test="repo-edit-error"]');
    expect(erreur.text()).toContain('refusée par le serveur');
    // Le champ reste, avec la saisie ; la carte garde l'URL déjà en place.
    const reste = carte().get('[data-test="repo-edit-input"]');
    expect((reste.element as HTMLInputElement).value).toBe('c');
    expect(carte().get('.pw-card__repo').text()).toBe('b');
  });

  it('Scenario: ranger un projet — « maison » montre b, « travail » montre c, a sous « Sans groupe » ; un déplacé quitte son ancien groupe avant d’entrer dans le nouveau', async () => {
    // Groupe existant « maison » contenant `a`. Le responder tient l’état serveur à jour :
    // après chaque écriture, le widget relit la ressource (`project-groups`,
    // ProjectsWidget.sdd « Groupes ») et voit l’état écrit.
    const groups: { id: number; name: string; projects: string[] }[] = [
      { id: 1, name: 'maison', projects: ['a'] },
    ];
    /** Ordre des écritures observées (départs / arrivées d’un projet déplacé). */
    const mutations: string[] = [];
    /** Corps `projects` de chaque PUT, par identifiant de groupe. */
    const putBodies = new Map<number, unknown[]>();
    setupFetch((method, url, init) => {
      if (method === 'GET' && url === '/api/projects') {
        return json([project('a', true), project('b', true), project('c', true)]);
      }
      if (method === 'GET' && url === '/api/sandboxes') return json([]);
      if (method === 'GET' && url === '/api/v1/project-groups') {
        return json({
          items: groups.map((g) => ({ ...g, owner_id: 1, created_at: '2026-12-29T00:00:00Z' })),
          total_items: groups.length,
          page: 1,
          per_page: 50,
          total_pages: 1,
        });
      }
      const ligne = /^\/api\/v1\/project-groups\/(\d+)$/.exec(url);
      if (ligne !== null) {
        const id = Number(ligne[1]);
        if (method === 'GET') {
          const row = groups.find((g) => g.id === id);
          return row === undefined ? json({ message: 'introuvable' }, 404) : json({ ...row, owner_id: 1 });
        }
        if (method === 'PUT') {
          const body = JSON.parse(String(init?.body ?? '{}')) as { name?: unknown; projects?: unknown };
          mutations.push(`PUT ${id}`);
          const deja = putBodies.get(id);
          if (deja === undefined) putBodies.set(id, [body.projects]);
          else deja.push(body.projects);
          const row = groups.find((g) => g.id === id);
          if (row !== undefined) {
            if (Array.isArray(body.projects)) {
              row.projects = body.projects.filter((x): x is string => typeof x === 'string');
            }
            if (typeof body.name === 'string') row.name = body.name;
          }
          return json(row === undefined ? {} : { ...row, owner_id: 1 });
        }
      }
      if (method === 'POST' && url === '/api/v1/project-groups') {
        const body = JSON.parse(String(init?.body ?? '{}')) as { name?: unknown; projects?: unknown };
        mutations.push('POST');
        const row = {
          id: 2,
          name: String(body.name ?? ''),
          projects: Array.isArray(body.projects)
            ? body.projects.filter((x): x is string => typeof x === 'string')
            : [],
        };
        groups.push(row);
        return json({ ...row, owner_id: 1 }, 201);
      }
      return undefined;
    });

    const { wrapper } = mountWidget();
    await settle();

    /** Section (titre de groupe) contenant la carte du projet nommé. */
    const carteDe = (name: string) =>
      wrapper
        .findAll('[data-test="project-card"]')
        .find((c) => c.get('.pw-card__open').text() === name);
    const sectionDe = (name: string): string | null => {
      const carte = carteDe(name);
      expect(carte, `carte du projet ${name}`).toBeDefined();
      const section = carte!.element.closest('[data-test="project-group"]');
      expect(section, `section du projet ${name}`).toBeTruthy();
      return (section as HTMLElement).dataset.group ?? null;
    };

    // État initial : « maison » montre `a` ; `b` et `c` sont sous « Sans groupe ».
    expect(sectionDe('a')).toBe('maison');
    expect(sectionDe('b')).toBe('Sans groupe');
    expect(sectionDe('c')).toBe('Sans groupe');

    // Ranger `b` dans « maison » (menu de la carte → « Ranger dans… »).
    await carteDe('b')!.get('[data-test="organize-into"][data-group="maison"]').trigger('click');
    await settle();
    expect(sectionDe('b')).toBe('maison');
    expect(sectionDe('a')).toBe('maison');

    // Ranger `c` dans un nouveau groupe « travail ».
    await carteDe('c')!.get('[data-test="organize-new"]').trigger('click');
    const champNouveau = carteDe('c')!.get('[data-test="new-group-name"]');
    (champNouveau.element as HTMLInputElement).value = 'travail';
    await champNouveau.trigger('input');
    await carteDe('c')!.get('[data-test="new-group-submit"]').trigger('click');
    await settle();
    expect(sectionDe('c')).toBe('travail');

    // Ranger `a` dans « Aucun » : `a` quitte « maison ».
    await carteDe('a')!.get('[data-test="organize-none"]').trigger('click');
    await settle();
    expect(sectionDe('a')).toBe('Sans groupe');
    const maison = wrapper
      .findAll('[data-test="project-group"]')
      .find((s) => s.attributes('data-group') === 'maison');
    expect(maison, 'section « maison »').toBeDefined();
    expect(maison!.findAll('.pw-card__open').map((b) => b.text())).toEqual(['b']);

    // Un projet déplacé quitte son ancien groupe AVANT d'entrer dans le nouveau :
    // `b` passe de « maison » à « travail ».
    await carteDe('b')!.get('[data-test="organize-into"][data-group="travail"]').trigger('click');
    await settle();
    const dernierDepart = mutations.lastIndexOf('PUT 1');
    const entree = mutations.indexOf('PUT 2');
    expect(dernierDepart, 'départ de « maison » observé').toBeGreaterThanOrEqual(0);
    expect(entree, 'entrée dans « travail » observée').toBeGreaterThanOrEqual(0);
    expect(entree).toBeGreaterThan(dernierDepart);
    // Le départ retire `b` de « maison » ; l’arrivée range `b` dans « travail ».
    expect(putBodies.get(1)!.at(-1)).toEqual([]);
    expect(putBodies.get(2)!.at(-1)).toEqual(expect.arrayContaining(['b', 'c']));
    expect(sectionDe('b')).toBe('travail');
  });

  it('Scenario: groupes indisponibles — la ressource en erreur : tous les projets en cartes, sans titre de groupe, et le message', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects') {
        return json([project('a', true), project('b', true), project('c', true)]);
      }
      if (method === 'GET' && url === '/api/sandboxes') return json([]);
      if (method === 'GET' && url === '/api/v1/project-groups') {
        return json({ message: 'VNL-APP-PGR-003: contrôle impossible' }, 500);
      }
      return undefined;
    });

    const { wrapper } = mountWidget();
    await settle();

    // Tous les projets en cartes, sans aucun titre de groupe.
    expect(wrapper.findAll('[data-test="project-card"]')).toHaveLength(3);
    expect(wrapper.find('[data-test="project-group"]').exists()).toBe(false);
    // Le message de la ressource est affiché dans le widget.
    const message = wrapper.get('[data-test="project-groups-error"]');
    expect(message.text()).toContain('VNL-APP-PGR-003');
  });

  it('Scenario: chevron de groupe — groupe déplié : clic sur le titre → cartes masquées, chevron de « bas » à « droite »', async () => {
    // jsdom ne calcule aucune mise en page : `v-show` pose `display: none` en style
    // inline (cf. DashboardScreen.spec.ts : on lit l'attribut `style`, déterministe).
    localStorage.removeItem('vanyline:projects-widget:collapsed-groups');
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects') {
        return json([project('a', true), project('b', true)]);
      }
      if (method === 'GET' && url === '/api/sandboxes') return json([]);
      if (method === 'GET' && url === '/api/v1/project-groups') {
        return json({
          items: [{ id: 1, name: 'maison', projects: ['a', 'b'], owner_id: 1 }],
          total_items: 1,
          page: 1,
          per_page: 50,
          total_pages: 1,
        });
      }
      return undefined;
    });

    const { wrapper } = mountWidget();
    await settle();

    const section = wrapper.get('[data-test="project-group"]');
    const toggle = section.get('.pw-group__toggle');
    const chevron = () => toggle.get('[data-test="group-chevron"]');
    const grille = () => section.get('ul.pw-grid');
    const masque = () => (grille().attributes('style') ?? '').includes('display: none');

    // Déplié : les cartes sont visibles, le chevron pointe vers le BAS.
    expect(section.findAll('[data-test="project-card"]')).toHaveLength(2);
    expect(masque()).toBe(false);
    expect(chevron().text()).toBe('▾');
    // Masqué aux lecteurs d'écran : l'état est porté par `aria-expanded` du titre.
    expect(chevron().attributes('aria-hidden')).toBe('true');
    expect(toggle.attributes('aria-expanded')).toBe('true');

    // Clic sur le titre : les cartes sont masquées et le chevron passe à « droite ».
    await toggle.trigger('click');
    expect(masque()).toBe(true);
    expect(chevron().text()).toBe('▸');
    expect(toggle.attributes('aria-expanded')).toBe('false');

    // Second clic : déplié de nouveau, chevron « bas ».
    await toggle.trigger('click');
    expect(masque()).toBe(false);
    expect(chevron().text()).toBe('▾');
    expect(toggle.attributes('aria-expanded')).toBe('true');
  });

  it("Scenario: rangement fait par l'agent — fin de tour : les groupes sont relus, le titre du nouveau groupe apparaît", async () => {
    // État serveur tenu par le responder : d'abord aucun groupe, puis un groupe créé
    // « côté serveur » (par l'agent de chat) pendant que le widget est affiché.
    const groups: { id: number; name: string; projects: string[] }[] = [];
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects') {
        return json([project('a', true), project('b', true)]);
      }
      if (method === 'GET' && url === '/api/sandboxes') return json([]);
      if (method === 'GET' && url === '/api/v1/project-groups') {
        return json({
          items: groups.map((g) => ({ ...g, owner_id: 1, created_at: '2026-12-30T00:00:00Z' })),
          total_items: groups.length,
          page: 1,
          per_page: 50,
          total_pages: 1,
        });
      }
      return undefined;
    });

    const { wrapper, data } = mountWidget();
    await settle();

    // Aucun groupe côté serveur : affichage plat, sans titre de groupe.
    expect(wrapper.findAll('[data-test="project-card"]')).toHaveLength(2);
    expect(wrapper.find('[data-test="project-group"]').exists()).toBe(false);

    // Un groupe est créé côté serveur (rangement fait par l'agent).
    groups.push({ id: 7, name: 'travail', projects: ['a'] });

    // Fin d'un tour de chat : le store incrémente son compteur `turns`
    // (useDashboardData.sdd : « refreshAfterTurn() … incrémente le compteur turns,
    // que les widgets observent pour relire leurs propres données »).
    await data.refreshAfterTurn();
    await settle();

    // Les groupes sont relus : le titre du nouveau groupe apparaît, sans recharger la page.
    const titres = wrapper
      .findAll('[data-test="project-group"]')
      .map((section) => section.attributes('data-group'));
    expect(titres).toContain('travail');
  });
});
// Garde CSS (jsdom ne calcule aucune mise en page).
describe('menu d’une carte dans la carte', () => {
  const css = readFileSync(resolve(__dirname, 'ProjectsWidget.vue'), 'utf8');
  const regle = (selecteur: string): string =>
    css.split(`\n${selecteur} {`)[1]?.split('}')[0] ?? '';

  it('ancre le panneau sur la carte et le borne à sa largeur', () => {
    expect(regle('.pw-card .pw-menu')).toContain('position: static');
    expect(regle('.pw-card .pw-menu__panel')).toContain('max-width: calc(100% - 32px)');
    expect(regle('.pw-card .pw-menu[open]')).toContain('z-index: 3');
  });
});

// Garde CSS (jsdom ne calcule aucune mise en page) : le Must « Pliage visible (0.2.0) »
// exige que le titre d'un groupe réagisse au survol — on voit qu'il se clique.
describe('chevron de groupe : survol', () => {
  const css = readFileSync(resolve(__dirname, 'ProjectsWidget.vue'), 'utf8');

  it("le titre d'un groupe réagit au survol", () => {
    const survol = css.split('\n.pw-group__toggle:hover')[1]?.split('}')[0] ?? '';
    expect(survol, 'règle .pw-group__toggle:hover présente').not.toBe('');
    // Un changement visible au survol (couleur ou soulignement).
    expect(survol).toMatch(/color|text-decoration|background/);
  });
});
