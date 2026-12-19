import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { defineComponent, h } from 'vue';
import { mount } from '@vue/test-utils';
import { createMemoryHistory, createRouter } from 'vue-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import ScreenContextBar from './ScreenContextBar.vue';
import { provideDashboardData, type DashboardContext } from './useDashboardData';

// Scenarios de ScreenContextBar.sdd. Le bandeau lit le projet par `useDashboardData()`
// (clé `project:<nom>`) et la sandbox par le client d'API (forme complète : branche,
// suspension, VS Code) ; la phase vient du flux d'états. Le fetch est mocké comme dans
// les autres specs du dossier. Depuis « Une seule barre » (2026-12-19, shell.sdd) :
// plus aucun `h1` — le nom est le dernier segment du fil d'Ariane — et pastilles,
// méta et boutons sont posés dans la barre du haut par `ContextActions`.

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

function setViewportWidth(px: number): void {
  Object.defineProperty(window, 'innerWidth', { value: px, configurable: true, writable: true });
}

function createTestRouter() {
  return createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/', name: 'home', component: { template: '<div/>' } },
      { path: '/p/:projectName', name: 'project', component: { template: '<div/>' }, props: true },
      { path: '/p/:projectName/s/:sandboxName', name: 'ide', component: { template: '<div/>' }, props: true },
      { path: '/:pathMatch(.*)*', component: { template: '<div/>' } },
    ],
  });
}

/** Monte le bandeau sous un hôte qui fournit les données du tableau (racine d'écran),
 *  comme le fait `DashboardScreen`. */
function mountBar(
  props: InstanceType<typeof ScreenContextBar>['$props'],
  context: DashboardContext = {},
) {
  const router = createTestRouter();
  const Host = defineComponent({
    setup() {
      provideDashboardData(context);
      return () => h(ScreenContextBar, props);
    },
  });
  return { wrapper: mount(Host, { global: { plugins: [router] } }), router };
}

const sandboxJson = (extra: Record<string, unknown> = {}): Record<string, unknown> => ({
  metadata: { name: 'sb1' },
  spec: { project: 'demo', branch: 'feat' },
  status: { phase: 'Running' },
  ...extra,
});

beforeEach(() => {
  setViewportWidth(1280);
});

afterEach(() => {
  vi.restoreAllMocks();
  setViewportWidth(1280);
});

describe('ScreenContextBar', () => {
  it('Scenario: bandeau d\'un projet — dépôt, état « cloné » et bouton « Retour », sans h1', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects/demo') {
        return json({
          metadata: { name: 'demo' },
          spec: { repoUrl: 'git@x:y.git', defaultBranch: 'main' },
          status: { cloned: true },
        });
      }
      return undefined;
    });
    const { wrapper, router } = mountBar({ scope: 'project', projectName: 'demo' }, { project: 'demo' });
    await settle();

    // « Une seule barre » : aucun h1 ne répète le nom du projet (dernier segment du fil d'Ariane).
    expect(wrapper.find('h1').exists(), 'aucun h1').toBe(false);
    expect(wrapper.find('[data-test="project-name"]').exists(), 'plus de [data-test=project-name]').toBe(false);

    // Dépôt et branche par défaut en texte muted tronqué, valeur complète en `title`.
    expect(wrapper.get('[data-test="project-repo"]').text()).toContain('git@x:y.git');
    expect(wrapper.get('[data-test="project-default-branch"]').text()).toContain('main');
    expect(wrapper.get('[data-test="project-meta"]').attributes('title')).toBe('git@x:y.git · main');

    // État « Cloné » (pastille + texte) et bouton « Retour » vers l'accueil.
    expect(wrapper.get('[data-test="project-state"]').text()).toContain('Cloné');

    await wrapper.get('[data-test="context-back"]').trigger('click');
    await settle();
    expect(router.currentRoute.value.path).toBe('/');
  });

  it('Scenario: bandeau d\'une sandbox — phase, retour au projet, « Suspendre » et « Ouvrir l\'IDE », sans h1', async () => {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1' ? json(sandboxJson()) : undefined,
    );
    const { wrapper } = mountBar(
      { scope: 'sandbox', projectName: 'demo', sandboxName: 'sb1' },
      { project: 'demo', sandbox: 'sb1' },
    );
    await settle();

    // « Une seule barre » : aucun h1 ne répète le nom de la sandbox.
    expect(wrapper.find('h1').exists(), 'aucun h1').toBe(false);
    expect(wrapper.find('[data-test="sandbox-name"]').exists(), 'plus de [data-test=sandbox-name]').toBe(false);

    expect(wrapper.get('[data-test="project"]').text()).toBe('demo');
    expect(wrapper.get('[data-test="branch"]').text()).toBe('feat');
    expect(wrapper.get('[data-test="sandbox-meta"]').attributes('title')).toBe('Projet demo · branche feat');
    expect(wrapper.get('[data-test="phase"]').text()).toBe('Running');

    // Lien de retour au projet.
    const back = wrapper.get('[data-test="back-to-project"]');
    expect(back.attributes('href')).toBe('/p/demo');
    expect(back.text()).toContain('Retour au projet demo');

    // Suspension et ouverture de l'IDE (fenêtre large).
    expect(wrapper.get('[data-test="suspend"]').text()).toBe('Suspendre');
    expect(wrapper.find('[data-test="ide-link"]').exists()).toBe(true);
    expect(wrapper.get('[data-test="ide-link"]').attributes('href')).toBe('/p/demo/s/sb1');
  });

  it('Scenario: suspendre — la requête porte suspended: true et le libellé devient « Reprendre »', async () => {
    let suspended = false;
    const spy = setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/sandboxes/sb1') {
        return json(sandboxJson({ spec: { project: 'demo', branch: 'feat', suspended } }));
      }
      if (method === 'POST' && url === '/api/sandboxes/sb1/suspend') {
        suspended = true;
        return new Response(null, { status: 204 });
      }
      return undefined;
    });
    const { wrapper } = mountBar(
      { scope: 'sandbox', projectName: 'demo', sandboxName: 'sb1' },
      { project: 'demo', sandbox: 'sb1' },
    );
    await settle();
    expect(wrapper.get('[data-test="suspend"]').text()).toBe('Suspendre');

    await wrapper.get('[data-test="suspend"]').trigger('click');
    await settle();

    const posts = spy.mock.calls.filter(([u]) => String(u) === '/api/sandboxes/sb1/suspend');
    expect(posts, 'une seule requête de suspension').toHaveLength(1);
    expect(JSON.parse(String(posts[0]?.[1]?.body))).toStrictEqual({ suspended: true });
    // La sandbox est relue : le libellé devient « Reprendre ».
    expect(wrapper.get('[data-test="suspend"]').text()).toBe('Reprendre');
  });

  it('Scenario: IDE sous 1024 px — « Ouvrir l\'IDE » désactivé et message de largeur visible', async () => {
    setViewportWidth(800);
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1' ? json(sandboxJson()) : undefined,
    );
    const { wrapper } = mountBar(
      { scope: 'sandbox', projectName: 'demo', sandboxName: 'sb1' },
      { project: 'demo', sandbox: 'sb1' },
    );
    await settle();

    expect(wrapper.find('[data-test="ide-link"]').exists(), 'pas de lien vers l\'IDE').toBe(false);
    const disabled = wrapper.get('[data-test="ide-disabled"]');
    expect(disabled.get('button').attributes('disabled')).toBeDefined();
    expect(disabled.text()).toContain("L'IDE nécessite une fenêtre d'au moins 1024 px de large.");
  });

  it('Scenario: noms réservés — les liens et URL d\'API sont encodés', async () => {
    // Projet `a?b`, sandbox `sb c` : les segments d'URL sont `a%3Fb` / `sb%20c`, jamais bruts.
    const spy = setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb%20c'
        ? json({
            metadata: { name: 'sb c' },
            spec: { project: 'a?b', branch: 'feat' },
            status: { phase: 'Running' },
          })
        : undefined,
    );
    const { wrapper } = mountBar(
      { scope: 'sandbox', projectName: 'a?b', sandboxName: 'sb c' },
      { project: 'a?b', sandbox: 'sb c' },
    );
    await settle();

    // URL d'API encodée : jamais le nom brut dans une URL.
    const urls = spy.mock.calls.map(([u]) => String(u));
    expect(urls).toContain('/api/sandboxes/sb%20c');
    expect(urls.some((u) => u.includes('sb c'))).toBe(false);

    // Liens de navigation encodés.
    expect(wrapper.get('[data-test="back-to-project"]').attributes('href')).toBe('/p/a%3Fb');
    expect(wrapper.get('[data-test="ide-link"]').attributes('href')).toBe('/p/a%3Fb/s/sb%20c');
  });

  // Garde source (couleurs : jetons du thème uniquement, aucune valeur de repli
  // hexadécimale — shell.sdd « Barre de contexte », couleurs issues des jetons).
  it('garde source — ScreenContextBar.vue ne contient aucune couleur hexadécimale', () => {
    const source = readFileSync(
      join(dirname(fileURLToPath(import.meta.url)), 'ScreenContextBar.vue'),
      'utf8',
    );
    expect(source, 'pas de couleur hexadécimale en dur').not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
  });
});