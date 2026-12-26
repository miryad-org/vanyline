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
// méta et boutons sont posés dans la barre du haut par `ContextActions`. Depuis
// « barre de contexte en icônes » (2026-12-24) : plus aucun bouton ni lien « Retour »,
// les commandes sont des icônes nommées (`aria-label` + `title`), « Suspendre » vit
// dans un menu « … » et le nom du projet est un lien vers le projet.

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
  it('Scenario: bandeau d\'un projet — dépôt, état « cloné », sans h1 ni bouton « Retour »', async () => {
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
    const { wrapper } = mountBar({ scope: 'project', projectName: 'demo' }, { project: 'demo' });
    await settle();

    // « Une seule barre » : aucun h1 ne répète le nom du projet (dernier segment du fil d'Ariane).
    expect(wrapper.find('h1').exists(), 'aucun h1').toBe(false);
    expect(wrapper.find('[data-test="project-name"]').exists(), 'plus de [data-test=project-name]').toBe(false);

    // Dépôt et branche par défaut en texte muted tronqué, valeur complète en `title`.
    expect(wrapper.get('[data-test="project-repo"]').text()).toContain('git@x:y.git');
    expect(wrapper.get('[data-test="project-default-branch"]').text()).toContain('main');
    expect(wrapper.get('[data-test="project-meta"]').attributes('title')).toBe('git@x:y.git · main');

    // État « Cloné » (pastille + texte).
    expect(wrapper.get('[data-test="project-state"]').text()).toContain('Cloné');

    // « Barre de contexte en icônes » (2026-12-24) : aucun bouton « Retour » — la
    // navigation le permet (remplace le bouton décrit dans « bandeau d'un projet »).
    expect(wrapper.find('[data-test="context-back"]').exists(), 'plus de bouton « Retour »').toBe(false);
    expect(wrapper.text()).not.toContain('Retour');
  });

  it('Scenario: bandeau d\'une sandbox — phase, projet, « Suspendre » dans le menu « … » et « Ouvrir l\'IDE », sans h1', async () => {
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

    expect(wrapper.get('[data-test="phase"]').text()).toBe('Running');
    expect(wrapper.get('[data-test="sandbox-meta"]').attributes('title')).toBe('Projet demo · branche feat');
    expect(wrapper.get('[data-test="project"]').text()).toBe('demo');
    expect(wrapper.get('[data-test="branch"]').text()).toBe('feat');

    // « Barre de contexte en icônes » (2026-12-24) : plus de « Retour au projet » ; le nom
    // du projet est un lien vers le projet.
    expect(wrapper.find('[data-test="back-to-project"]').exists(), 'plus de « Retour au projet »').toBe(false);
    expect(wrapper.get('[data-test="project"]').attributes('href')).toBe('/p/demo');

    // Suspension : dans le menu « … » (plus de bouton direct dans la barre).
    expect(wrapper.find('[data-test="suspend"]').exists(), 'suspendre cache dans le menu').toBe(false);
    await wrapper.get('[data-test="more-menu"]').trigger('click');
    expect(wrapper.get('[data-test="suspend"]').text()).toBe('Suspendre');

    // Ouverture de l'IDE (fenêtre large) : bouton à icône nommé.
    expect(wrapper.find('[data-test="ide-link"]').exists()).toBe(true);
    expect(wrapper.get('[data-test="ide-link"]').attributes('href')).toBe('/p/demo/s/sb1');
    expect(wrapper.get('[data-test="ide-link"]').find('svg').exists(), 'icône').toBe(true);
    expect(wrapper.get('[data-test="ide-link"]').attributes('aria-label')).toBe("Ouvrir l'IDE");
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

    // « Suspendre » vit dans le menu « … » (Scenario « barre de contexte en icônes »).
    await wrapper.get('[data-test="more-menu"]').trigger('click');
    expect(wrapper.get('[data-test="suspend"]').text()).toBe('Suspendre');

    await wrapper.get('[data-test="suspend"]').trigger('click');
    await settle();

    const posts = spy.mock.calls.filter(([u]) => String(u) === '/api/sandboxes/sb1/suspend');
    expect(posts, 'une seule requête de suspension').toHaveLength(1);
    expect(JSON.parse(String(posts[0]?.[1]?.body))).toStrictEqual({ suspended: true });
    // La sandbox est relue : le menu rouvert porte « Reprendre ».
    await wrapper.get('[data-test="more-menu"]').trigger('click');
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
    const button = disabled.get('button');
    expect(button.attributes('disabled')).toBeDefined();
    // Bouton à icône nommé ; la raison de la désactivation remplace le `title`.
    expect(button.find('svg').exists(), 'icône').toBe(true);
    expect(button.attributes('aria-label')).toBe("Ouvrir l'IDE");
    expect(button.attributes('title')).toContain('1024 px');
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

    // Liens de navigation encodés : le nom du projet (lien de la méta, remplace le
    // « Retour au projet » retiré par « barre de contexte en icônes ») et l'IDE.
    expect(wrapper.get('[data-test="project"]').attributes('href')).toBe('/p/a%3Fb');
    expect(wrapper.get('[data-test="ide-link"]').attributes('href')).toBe('/p/a%3Fb/s/sb%20c');
  });

  it('Scenario: barre de contexte en icônes — commandes à icône nommées, mêmes boîtes, menu « … », sans « Retour »', async () => {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1'
        ? json(sandboxJson({ spec: { project: 'demo', branch: 'feat', vscode: true } }))
        : undefined,
    );
    const { wrapper } = mountBar(
      { scope: 'sandbox', projectName: 'demo', sandboxName: 'sb1' },
      { project: 'demo', sandbox: 'sb1' },
    );
    await settle();

    // Aucun bouton ni lien « Retour » (la navigation le permet).
    expect(wrapper.find('[data-test="back-to-project"]').exists(), 'plus de « Retour au projet »').toBe(false);
    expect(wrapper.find('[data-test="context-back"]').exists(), 'plus de « Retour »').toBe(false);
    expect(wrapper.text()).not.toContain('Retour');

    // « Ouvrir l'IDE » et « Ouvrir dans VS Code » : boutons à icône, sans texte visible,
    // nommés par `aria-label` et `title`.
    for (const test of ['ide-link', 'vscode-open']) {
      const control = wrapper.get(`[data-test="${test}"]`);
      expect(control.find('svg').exists(), `${test} : icône`).toBe(true);
      expect(control.text(), `${test} : aucun texte visible`).toBe('');
      expect(control.attributes('aria-label'), `${test} : aria-label`).toBeTruthy();
      expect(control.attributes('title'), `${test} : title`).toBeTruthy();
    }
    expect(wrapper.get('[data-test="ide-link"]').attributes('aria-label')).toBe("Ouvrir l'IDE");
    expect(wrapper.get('[data-test="vscode-open"]').attributes('aria-label')).toBe('Ouvrir dans VS Code');

    // Même taille et même alignement : toutes les commandes partagent la même boîte.
    for (const test of ['ide-link', 'vscode-open', 'more-menu']) {
      expect(wrapper.get(`[data-test="${test}"]`).classes(), `${test} : même boîte`).toContain('scb-icon-btn');
    }

    // « Suspendre » / « Reprendre » est dans un menu « … ».
    expect(wrapper.find('[data-test="suspend"]').exists(), 'suspendre cache dans le menu').toBe(false);
    await wrapper.get('[data-test="more-menu"]').trigger('click');
    expect(wrapper.find('[role="menu"]').exists(), 'le menu « … » s\'ouvre').toBe(true);
    expect(wrapper.get('[role="menu"]').get('[data-test="suspend"]').text()).toBe('Suspendre');

    // Écran sandbox : état puis « Projet <nom> · branche <b> », le nom du projet étant
    // un lien vers le projet.
    expect(wrapper.get('[data-test="phase"]').text()).toBe('Running');
    expect(wrapper.get('[data-test="project"]').attributes('href')).toBe('/p/demo');
    const meta = wrapper.get('[data-test="sandbox-meta"]').text();
    expect(meta).toContain('Projet');
    expect(meta).toContain('branche');
    expect(meta).toContain('feat');
  });

  it("Scenario: barre de contexte en icônes — la raison d'une désactivation remplace le title", async () => {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1'
        ? json(
            sandboxJson({
              status: { phase: 'Pending' },
              spec: { project: 'demo', branch: 'feat', vscode: true },
            }),
          )
        : undefined,
    );
    const { wrapper } = mountBar(
      { scope: 'sandbox', projectName: 'demo', sandboxName: 'sb1' },
      { project: 'demo', sandbox: 'sb1' },
    );
    await settle();

    const vscode = wrapper.get('[data-test="vscode-open"]');
    expect(vscode.attributes('disabled'), 'désactivé hors Running').toBeDefined();
    expect(vscode.attributes('title')).toContain("en cours d'exécution");
  });

  it('garde source — les commandes de la barre partagent la même boîte (hauteur --ctl-h)', () => {
    const source = readFileSync(
      join(dirname(fileURLToPath(import.meta.url)), 'ScreenContextBar.vue'),
      'utf8',
    );
    const rule = /\.scb-icon-btn\s*\{([^}]*)\}/.exec(source);
    expect(rule?.[1] ?? '', 'règle .scb-icon-btn').not.toBe('');
    expect(rule?.[1] ?? '').toMatch(/width\s*:\s*var\(--ctl-h/);
    expect(rule?.[1] ?? '').toMatch(/height\s*:\s*var\(--ctl-h/);
  });

  it('Scenario: dernier fetch affiché — « Cloné » + âge avec la date complète en info-bulle, puis « Cloné » seul sans lastFetch', async () => {
    // Âge figé : un fetch il y a 12 min (tâche 0.2.0, ScreenContextBar.sdd).
    const ilYa12Min = new Date(Date.now() - 12 * 60_000).toISOString();
    let avecFetch = true;
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects/demo') {
        return json({
          metadata: { name: 'demo' },
          spec: { repoUrl: 'git@x:y.git', defaultBranch: 'main' },
          status: avecFetch ? { cloned: true, lastFetch: ilYa12Min } : { cloned: true },
        });
      }
      return undefined;
    });

    const premier = mountBar({ scope: 'project', projectName: 'demo' }, { project: 'demo' });
    await settle();
    const etat = premier.wrapper.get('[data-test="project-state"]');
    expect(etat.text()).toContain('Cloné');
    // À côté de « Cloné » : l'âge relatif du dernier fetch, date complète en info-bulle.
    const age = etat.get('[data-test="project-fetch-age"]');
    expect(age.text()).toContain('il y a 12 min');
    expect(age.attributes('title')).toBe(new Date(ilYa12Min).toLocaleString('fr-FR'));

    // Puis sans `lastFetch` : « Cloné » seul, rien de plus.
    avecFetch = false;
    const second = mountBar({ scope: 'project', projectName: 'demo' }, { project: 'demo' });
    await settle();
    const etat2 = second.wrapper.get('[data-test="project-state"]');
    expect(etat2.text()).toContain('Cloné');
    expect(etat2.find('[data-test="project-fetch-age"]').exists()).toBe(false);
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