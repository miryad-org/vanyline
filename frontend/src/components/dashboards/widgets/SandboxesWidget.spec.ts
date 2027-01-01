import { defineComponent, h } from 'vue';
import { mount } from '@vue/test-utils';
import { createMemoryHistory, createRouter } from 'vue-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import SandboxesWidget from './SandboxesWidget.vue';
import { provideDashboardData, type DashboardContext } from '../useDashboardData';
import { sandboxPhases } from '../../../composables/useSandboxState';

// Scenarios de SandboxesWidget.sdd (+ case « VS Code » à la création, dashboards.sdd).
// Le widget lit ses données via `useDashboardData` : monté sous un hôte qui fournit le
// store, branché sur un `fetch` mocké. Les phases viennent du flux d'états
// (`sandboxPhases`, module réel conservé par le mock du hub).

const hooks = vi.hoisted(() => ({ projectRefresh: [] as Array<() => void> }));
vi.mock('../../../composables/useSandboxState', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../../composables/useSandboxState')>();
  return {
    ...actual,
    registerProjectRefresh: vi.fn((fn: () => void) => {
      hooks.projectRefresh.push(fn);
    }),
    unregisterProjectRefresh: vi.fn(),
    registerRefresh: vi.fn(),
    unregisterRefresh: vi.fn(),
  };
});

const vscode = vi.hoisted(() => ({ openInVsCode: vi.fn() }));
vi.mock('../../../api/vscode', () => ({
  openInVsCode: vscode.openInVsCode,
  PopupBlocked: class PopupBlocked extends Error {
    constructor() {
      super('bloqué');
    }
  },
}));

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
  Object.defineProperty(window, 'innerWidth', { value: px, configurable: true });
}

function createTestRouter() {
  return createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/', component: { template: '<div/>' } },
      { path: '/p/:projectName', component: { template: '<div/>' } },
      { path: '/p/:projectName/s/:sandboxName', component: { template: '<div/>' } },
      { path: '/p/:projectName/s/:sandboxName/overview', component: { template: '<div/>' } },
      { path: '/:pathMatch(.*)*', component: { template: '<div/>' } },
    ],
  });
}

/** Monte le widget sous un hôte qui fournit les données du tableau (racine d'écran).
 *  Le contexte est transmis en props, comme le fait `WidgetFrame` (câblage). */
function mountWidget(context: DashboardContext = {}) {
  const router = createTestRouter();
  const Host = defineComponent({
    setup() {
      provideDashboardData(context);
      return () => h(SandboxesWidget, { config: {}, project: context.project, sandbox: context.sandbox });
    },
  });
  return { wrapper: mount(Host, { global: { plugins: [router] } }), router };
}

function sandbox(name: string, project: string, phase: string, extra: Record<string, unknown> = {}) {
  return {
    metadata: { name },
    spec: { project, branch: 'main', ...extra },
    status: { phase },
  };
}

beforeEach(() => {
  hooks.projectRefresh.length = 0;
  sandboxPhases.value = new Map();
  vscode.openInVsCode.mockReset();
  vscode.openInVsCode.mockResolvedValue(undefined);
  setViewportWidth(1280);
});

afterEach(() => {
  vi.restoreAllMocks();
  setViewportWidth(1024);
  for (const dialog of document.body.querySelectorAll('[role="dialog"]')) dialog.remove();
});

describe('SandboxesWidget', () => {
  it('Scenario: phases en direct — la phase change par le flux d\'états, la carte suit sans rechargement', async () => {
    const spy = setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes'
        ? json([sandbox('sb1', 'demo', 'Pending')])
        : undefined,
    );

    const { wrapper } = mountWidget({ project: 'demo' });
    await settle();
    expect(wrapper.text()).toContain('Pending');
    expect(spy.mock.calls.filter(([url]) => url === '/api/sandboxes')).toHaveLength(1);

    // Le flux d'états pousse la phase : le record réactif du hub est la source.
    sandboxPhases.value = new Map([['sb1', 'Running']]);
    await settle();

    expect(wrapper.text()).toContain('Running');
    expect(wrapper.text()).not.toContain('Pending');
    // Sans rechargement : aucune nouvelle lecture de la liste.
    expect(spy.mock.calls.filter(([url]) => url === '/api/sandboxes')).toHaveLength(1);
  });

  it('Scenario: deux actions d\'ouverture — « IDE » et « Vue d\'ensemble » présentes, « IDE » désactivée sous 1024 px', async () => {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes' ? json([sandbox('sb1', 'demo', 'Running')]) : undefined,
    );

    setViewportWidth(1280);
    const large = mountWidget({ project: 'demo' });
    await settle();
    expect(large.wrapper.find('[data-test="open-ide"]').exists()).toBe(true);
    expect(large.wrapper.find('[data-test="open-overview"]').exists()).toBe(true);
    expect(large.wrapper.get('[data-test="open-ide"]').attributes('disabled')).toBeUndefined();

    setViewportWidth(800);
    const etroit = mountWidget({ project: 'demo' });
    await settle();
    const ide = etroit.wrapper.find('[data-test="open-ide"]')!;
    expect(ide.exists()).toBe(true);
    expect(etroit.wrapper.find('[data-test="open-overview"]').exists()).toBe(true);
    expect(ide.attributes('disabled')).toBeDefined();
    // Désactivée AVEC explication (jamais la couleur ou l'état seul).
    expect(ide.attributes('title')).toContain('1024');
  });

  it('Scenario: création bloquée tant que le clone n\'est pas fait — puis active sans nouveau montage', async () => {
    let cloné = false;
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/sandboxes') return json([]);
      if (method === 'GET' && url === '/api/projects/demo') {
        return json({ metadata: { name: 'demo' }, status: { cloned: cloné } });
      }
      return undefined;
    });

    const { wrapper } = mountWidget({ project: 'demo' });
    await settle();

    // La création est le bouton « + » de l'en-tête WidgetHeader, nommé « Nouvelle sandbox ».
    const bouton = wrapper.get('button[aria-label="Nouvelle sandbox"]');
    expect(bouton.attributes('disabled')).toBeDefined();
    expect(wrapper.get('[data-test="clone-hint"]').text()).toContain(
      'Clone du projet en cours — la création de sandbox sera disponible une fois terminé.',
    );

    // Événement `project` du flux : le store relit le projet (hook capturé).
    cloné = true;
    for (const fn of hooks.projectRefresh) fn();
    await settle();

    // Le MÊME composant (aucun nouveau montage) : le bouton s'active, le message disparaît.
    expect(wrapper.get('button[aria-label="Nouvelle sandbox"]').attributes('disabled')).toBeUndefined();
    expect(wrapper.find('[data-test="clone-hint"]').exists()).toBe(false);
  });

  it('Scenario: ouverture dans VS Code — seule la sandbox avec vscode a le bouton, openInVsCode est appelée avec son nom', async () => {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes'
        ? json([
            sandbox('sb-avec', 'demo', 'Running', { vscode: true }),
            sandbox('sb-sans', 'demo', 'Running'),
          ])
        : undefined,
    );
    setViewportWidth(1280);

    const { wrapper } = mountWidget({ project: 'demo' });
    await settle();

    const cartes = wrapper.findAll('[data-test="sandbox-card"]');
    expect(cartes).toHaveLength(2);
    const avec = cartes.find((c) => c.text().includes('sb-avec'));
    const sans = cartes.find((c) => c.text().includes('sb-sans'));
    expect(avec!.find('[data-test="open-vscode"]').exists()).toBe(true);
    expect(sans!.find('[data-test="open-vscode"]').exists()).toBe(false);

    await avec!.get('[data-test="open-vscode"]').trigger('click');
    await settle();
    expect(vscode.openInVsCode).toHaveBeenCalledTimes(1);
    expect(vscode.openInVsCode).toHaveBeenCalledWith('sb-avec');
  });

  it('Scenario: sandboxes de l\'accueil — toutes les sandboxes avec le nom de leur projet, leurs liens, aucune création', async () => {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes'
        ? json([sandbox('sb-demo', 'demo', 'Running'), sandbox('sb-autre', 'autre', 'Suspended')])
        : undefined,
    );

    const { wrapper } = mountWidget({});
    await settle();

    const cartes = wrapper.findAll('[data-test="sandbox-card"]');
    expect(cartes).toHaveLength(2);
    // Chaque sandbox porte le nom de son projet et un lien vers ce projet.
    const carteDemo = cartes.find((c) => c.text().includes('sb-demo'));
    const carteAutre = cartes.find((c) => c.text().includes('sb-autre'));
    expect(carteDemo!.text()).toContain('demo');
    expect(carteAutre!.text()).toContain('autre');
    expect(carteDemo!.get('[data-test="project-link"]').attributes('href')).toBe('/p/demo');
    expect(carteAutre!.get('[data-test="project-link"]').attributes('href')).toBe('/p/autre');
    // Pas de création sur l'accueil (elle se fait sur l'écran du projet).
    expect(wrapper.find('button[aria-label="Nouvelle sandbox"]').exists()).toBe(false);
    expect(wrapper.find('[data-test="clone-hint"]').exists()).toBe(false);
  });

  it('Scenario: supprimer une sandbox — menu de la carte, confirmation nommant la sandbox, DELETE puis relecture ; annulé, aucune requête', async () => {
    let supprimee = false;
    const spy = setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects/demo') {
        return json({ metadata: { name: 'demo' }, status: { cloned: true } });
      }
      if (method === 'DELETE' && url === '/api/sandboxes/sb-to-del') {
        supprimee = true;
        return new Response(null, { status: 204 });
      }
      if (method === 'GET' && url === '/api/sandboxes') {
        return json(supprimee ? [] : [sandbox('sb-to-del', 'demo', 'Running', { suspended: false })]);
      }
      return undefined;
    });

    const { wrapper } = mountWidget({ project: 'demo' });
    await settle();
    expect(wrapper.find('[data-test="sandbox-card"]').exists()).toBe(true);

    // La suppression passe par le menu de la carte.
    await wrapper.get('[data-test="sandbox-delete"]').trigger('click');
    await settle();
    const dialog = document.querySelector('[role="dialog"]');
    expect(dialog).toBeTruthy();
    // La confirmation nomme la sandbox.
    expect(dialog!.textContent).toContain('sb-to-del');

    // Annuler : aucune requête DELETE, la carte est toujours là.
    (dialog!.querySelector('[data-test="delete-cancel"]') as HTMLElement).click();
    await settle();
    expect(
      spy.mock.calls.filter(
        ([url, init]) => String(url) === '/api/sandboxes/sb-to-del' && init?.method === 'DELETE',
      ),
    ).toHaveLength(0);
    expect(wrapper.find('[data-test="sandbox-card"]').exists()).toBe(true);
    for (const d of document.body.querySelectorAll('[role="dialog"]')) d.remove();

    // Suppression confirmée : DELETE puis liste relue.
    await wrapper.get('[data-test="sandbox-delete"]').trigger('click');
    await settle();
    const dialog2 = document.querySelector('[role="dialog"]')!;
    expect(dialog2.textContent).toContain('sb-to-del');
    (dialog2.querySelector('[data-test="delete-confirm"]') as HTMLElement).click();
    await settle();

    expect(supprimee).toBe(true);
    expect(
      spy.mock.calls.filter(
        ([url, init]) => String(url) === '/api/sandboxes/sb-to-del' && init?.method === 'DELETE',
      ),
    ).toHaveLength(1);
    // La liste a été relue : la carte a disparu.
    expect(wrapper.find('[data-test="sandbox-card"]').exists()).toBe(false);
    expect(wrapper.text()).toContain('Aucune sandbox');
  });

  it('Scenario: suspendre puis reprendre — la requête porte suspended: true, la liste est relue, le libellé devient « Reprendre »', async () => {
    let suspendue = false;
    const corps: Array<Record<string, unknown>> = [];
    setupFetch((method, url, init) => {
      if (method === 'GET' && url === '/api/projects/demo') {
        return json({ metadata: { name: 'demo' }, status: { cloned: true } });
      }
      if (method === 'POST' && url === '/api/sandboxes/sb-1/suspend') {
        const body = JSON.parse(String(init?.body ?? '{}')) as Record<string, unknown>;
        corps.push(body);
        suspendue = body.suspended === true;
        return json({ metadata: { name: 'sb-1' } });
      }
      if (method === 'GET' && url === '/api/sandboxes') {
        return json([
          sandbox('sb-1', 'demo', suspendue ? 'Suspended' : 'Running', { suspended: suspendue }),
        ]);
      }
      return undefined;
    });

    const { wrapper } = mountWidget({ project: 'demo' });
    await settle();
    expect(wrapper.get('[data-test="suspend-toggle"]').text()).toContain('Suspendre');

    await wrapper.get('[data-test="suspend-toggle"]').trigger('click');
    await settle();

    // La requête porte `suspended: true`, la liste relue, le libellé devient « Reprendre ».
    expect(corps[0]).toEqual({ suspended: true });
    expect(wrapper.get('[data-test="suspend-toggle"]').text()).toContain('Reprendre');

    // Puis reprendre : `suspended: false`, le libellé redevient « Suspendre ».
    await wrapper.get('[data-test="suspend-toggle"]').trigger('click');
    await settle();
    expect(corps[1]).toEqual({ suspended: false });
    expect(wrapper.get('[data-test="suspend-toggle"]').text()).toContain('Suspendre');
  });

  it('Scenario: sandbox pas démarrée — pas de bouton d\'ouverture (« Reprendre » à leur place), un clic sur la carte ne navigue pas', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects/demo') {
        return json({ metadata: { name: 'demo' }, status: { cloned: true } });
      }
      if (method === 'GET' && url === '/api/sandboxes') {
        return json([sandbox('sb-down', 'demo', 'Suspended', { suspended: true, vscode: true })]);
      }
      return undefined;
    });

    const { wrapper, router } = mountWidget({ project: 'demo' });
    await settle();

    // La carte suspendue n'a plus de boutons d'ouverture : « Reprendre » est le bouton
    // visible à leur place (Scenario « carte d'une sandbox suspendue »).
    expect(wrapper.find('[data-test="open-ide"]').exists()).toBe(false);
    expect(wrapper.find('[data-test="open-vscode"]').exists()).toBe(false);
    expect(wrapper.get('[data-test="suspend-toggle"]').text()).toContain('Reprendre');

    // Un clic sur la carte d'une sandbox qui n'est pas Running ne navigue pas.
    await wrapper.get('[data-test="sandbox-card"]').trigger('click');
    await settle();
    expect(router.currentRoute.value.path).toBe('/');
  });

  it('Scenario: sandbox pas démarrée — ni suspendue ni Running, « IDE » est rendu désactivé avec son explication', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects/demo') {
        return json({ metadata: { name: 'demo' }, status: { cloned: true } });
      }
      if (method === 'GET' && url === '/api/sandboxes') {
        return json([sandbox('sb-wait', 'demo', 'Pending')]);
      }
      return undefined;
    });

    const { wrapper } = mountWidget({ project: 'demo' });
    await settle();

    const ide = wrapper.get('[data-test="open-ide"]');
    expect(ide.attributes('disabled')).toBeDefined();
    expect(ide.attributes('title')).toContain('prête');
  });

  it('Scenario: clic sur une carte sous 1024 px — sandbox Running, fenêtre 800 px : le clic mène à la vue d\'ensemble', async () => {
    setViewportWidth(800);
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects/demo') {
        return json({ metadata: { name: 'demo' }, status: { cloned: true } });
      }
      if (method === 'GET' && url === '/api/sandboxes') {
        return json([sandbox('sb1', 'demo', 'Running')]);
      }
      return undefined;
    });

    const { wrapper, router } = mountWidget({ project: 'demo' });
    await settle();

    // Sous 1024 px, l'IDE est inaccessible : le clic sur la carte d'une sandbox
    // Running mène à sa vue d'ensemble responsive.
    await wrapper.get('[data-test="sandbox-card"]').trigger('click');
    await settle();
    expect(router.currentRoute.value.path).toBe('/p/demo/s/sb1/overview');
  });

  it('Scenario: noms réservés — URL d\'API et de navigation encodées (IDE puis vue d\'ensemble)', async () => {
    // Projet `a?b`, sandbox `sb c` : les segments d'URL sont `a%3Fb` / `sb%20c`, jamais bruts.
    const spy = setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects/a%3Fb') {
        return json({ metadata: { name: 'a?b' }, status: { cloned: true } });
      }
      if (method === 'GET' && url === '/api/sandboxes') {
        return json([sandbox('sb c', 'a?b', 'Running', { suspended: false })]);
      }
      return undefined;
    });

    const { wrapper, router } = mountWidget({ project: 'a?b' });
    await settle();

    // URL d'API encodées : jamais le nom brut dans une URL.
    const urls = spy.mock.calls.map(([u]) => String(u));
    expect(urls).toContain('/api/projects/a%3Fb');
    expect(urls.some((u) => u.includes('a?b'))).toBe(false);
    expect(urls.some((u) => u.includes('sb c'))).toBe(false);

    // Ouverture de l'IDE : navigation encodée, paramètres décodés.
    await wrapper.get('[data-test="sandbox-card"]').trigger('click');
    await settle();
    expect(router.currentRoute.value.path).toBe('/p/a%3Fb/s/sb%20c');
    expect(router.currentRoute.value.params.projectName).toBe('a?b');
    expect(router.currentRoute.value.params.sandboxName).toBe('sb c');

    // Puis la vue d'ensemble : également encodée.
    await wrapper.get('[data-test="open-overview"]').trigger('click');
    await settle();
    expect(router.currentRoute.value.path).toBe('/p/a%3Fb/s/sb%20c/overview');
  });

  it('Scenario: toolchains_effectives — les pastilles viennent de status.toolchains (détectée colorée, manuelle titrée) ; sans statut, repli sur spec.toolchains', async () => {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes'
        ? json([
            {
              metadata: { name: 'sb-avec-statut' },
              spec: { project: 'demo', branch: 'main', toolchains: [{ name: 'spec-only' }] },
              status: {
                phase: 'Running',
                toolchains: [
                  { name: 'rust', derived: true },
                  { name: 'node', derived: false },
                ],
              },
            },
            {
              metadata: { name: 'sb-sans-statut' },
              spec: { project: 'demo', branch: 'main', toolchains: [{ name: 'python' }] },
              status: { phase: 'Suspended' },
            },
            {
              metadata: { name: 'sb-vides' },
              spec: { project: 'demo', branch: 'main' },
              status: { phase: 'Suspended' },
            },
          ])
        : undefined,
    );

    const { wrapper } = mountWidget({ project: 'demo' });
    await settle();

    const cartes = wrapper.findAll('[data-test="sandbox-card"]');
    const avec = cartes.find((c) => c.text().includes('sb-avec-statut'))!;
    const sans = cartes.find((c) => c.text().includes('sb-sans-statut'))!;
    const vides = cartes.find((c) => c.text().includes('sb-vides'))!;

    // Deux pastilles : `status.toolchains` prime sur `spec.toolchains`.
    const pastilles = avec.findAll('.sw-pill');
    expect(pastilles).toHaveLength(2);
    expect(avec.text()).toContain('rust');
    expect(avec.text()).toContain('node');
    expect(avec.text()).not.toContain('spec-only');

    // Plus de suffixe « auto » : une toolchain détectée porte une couleur de pastille
    // distincte et le titre « détectée automatiquement », une toolchain manuelle
    // « ajoutée à la main » (Scenario « carte de sandbox compacte »).
    const rust = pastilles.find((p) => p.text().includes('rust'))!;
    expect(rust.text()).not.toContain('auto');
    expect(rust.classes()).toContain('sw-pill--detected');
    expect(rust.attributes('title')).toBe('détectée automatiquement');
    const node = pastilles.find((p) => p.text().includes('node'))!;
    expect(node.text()).not.toContain('auto');
    expect(node.classes()).not.toContain('sw-pill--detected');
    expect(node.attributes('title')).toBe('ajoutée à la main');

    // Repli : sans `status.toolchains`, les pastilles viennent de `spec.toolchains`.
    expect(sans.text()).toContain('python');
    expect(sans.findAll('.sw-pill')).toHaveLength(1);

    // Les deux vides : « aucune toolchain ».
    expect(vides.text()).toContain('aucune toolchain');
  });

  it('Scenario: carte de sandbox compacte — branche et phase sur une même ligne, pastilles sans « auto » (détectée colorée, manuelle titrée), « Suspendre » dans le menu « … »', async () => {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes'
        ? json([
            {
              metadata: { name: 'sb-compacte' },
              spec: { project: 'demo', branch: 'feat/x', suspended: false },
              status: {
                phase: 'Running',
                toolchains: [
                  { name: 'rust', derived: true },
                  { name: 'node', derived: false },
                ],
              },
            },
          ])
        : undefined,
    );

    const { wrapper } = mountWidget({ project: 'demo' });
    await settle();

    const carte = wrapper.get('[data-test="sandbox-card"]');

    // Branche et phase sur une MÊME ligne (un seul conteneur).
    const meta = carte.get('.sw-card__meta');
    expect(meta.text()).toContain('feat/x');
    expect(meta.text()).toContain('Running');

    // Le suffixe « auto » disparaît : deux pastilles, ni l'une ni l'autre ne portent « auto ».
    const pastilles = carte.findAll('.sw-pill');
    expect(pastilles.map((p) => p.text().trim())).toEqual(['rust', 'node']);

    // Une toolchain détectée porte une couleur de pastille distincte (classe posée ; les
    // couleurs viennent des jetons de theme.css) et le titre « détectée automatiquement ».
    const rust = pastilles[0]!;
    const node = pastilles[1]!;
    expect(rust.classes()).toContain('sw-pill--detected');
    expect(rust.attributes('title')).toBe('détectée automatiquement');
    // Une toolchain manuelle : pas la couleur détectée, titre « ajoutée à la main ».
    expect(node.classes()).not.toContain('sw-pill--detected');
    expect(node.attributes('title')).toBe('ajoutée à la main');

    // « Suspendre » est dans le menu « … » avec « Supprimer » (plus de bouton permanent).
    const menu = carte.get('.sw-menu__panel');
    expect(menu.text()).toContain('Suspendre');
    expect(menu.find('[data-test="suspend-toggle"]').exists()).toBe(true);
    expect(menu.find('[data-test="sandbox-delete"]').exists()).toBe(true);
    expect(carte.find('.sw-card__actions [data-test="suspend-toggle"]').exists()).toBe(false);
  });

  it('Scenario: carte d\'une sandbox suspendue — « Reprendre » est un bouton visible à la place de « IDE » et « VS Code »', async () => {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes'
        ? json([sandbox('sb-susp', 'demo', 'Suspended', { suspended: true, vscode: true })])
        : undefined,
    );

    const { wrapper } = mountWidget({ project: 'demo' });
    await settle();

    const carte = wrapper.get('[data-test="sandbox-card"]');
    // « Reprendre » est visible (dans les actions de la carte, pas replié dans le menu).
    const reprendre = carte.get('.sw-card__actions [data-test="suspend-toggle"]');
    expect(reprendre.text()).toContain('Reprendre');
    // À la place de « IDE » et « VS Code » : aucun des deux n'est rendu.
    expect(carte.find('[data-test="open-ide"]').exists()).toBe(false);
    expect(carte.find('[data-test="open-vscode"]').exists()).toBe(false);
  });

  it('Scenario: en-tête du bloc sandboxes — en-tête « Sandboxes » avec un bouton « + » nommé « Nouvelle sandbox » sur l\'écran d\'un projet', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/sandboxes') return json([]);
      if (method === 'GET' && url === '/api/projects/demo') {
        return json({ metadata: { name: 'demo' }, status: { cloned: true } });
      }
      return undefined;
    });

    const { wrapper } = mountWidget({ project: 'demo' });
    await settle();

    // En-tête « Sandboxes » (WidgetHeader) avec son action d'ajout en bouton « + »
    // nommé « Nouvelle sandbox » (aria-label et title).
    const header = wrapper.get('header.widget-header');
    expect(header.text()).toContain('Sandboxes');
    const add = header.get('button.widget-header__add');
    expect(add.text()).toBe('+');
    expect(add.attributes('aria-label')).toBe('Nouvelle sandbox');
    expect(add.attributes('title')).toBe('Nouvelle sandbox');

    // Sur l'accueil (pas de projet) : pas de bouton de création.
    const { wrapper: accueil } = mountWidget({});
    await settle();
    expect(accueil.find('button[aria-label="Nouvelle sandbox"]').exists()).toBe(false);
  });

  it('case « VS Code » à la création : décochée à chaque ouverture, cochée → vscode: true, sinon absent', async () => {
    const corps: Array<Record<string, unknown>> = [];
    setupFetch((method, url, init) => {
      if (method === 'GET' && url === '/api/sandboxes') return json([]);
      if (method === 'GET' && url === '/api/projects/demo') {
        return json({ metadata: { name: 'demo' }, status: { cloned: true } });
      }
      if (method === 'POST' && url === '/api/sandboxes') {
        corps.push(JSON.parse(String(init?.body ?? '{}')) as Record<string, unknown>);
        return json({ metadata: { name: 'sb' } }, 201);
      }
      return undefined;
    });

    const { wrapper } = mountWidget({ project: 'demo' });
    await settle();

    // Première création : la case est décochée à l'ouverture.
    await wrapper.get('button[aria-label="Nouvelle sandbox"]').trigger('click');
    await settle();
    let dialog = document.querySelector('[role="dialog"]')!;
    const cochee = dialog.querySelector('[data-test="create-vscode"]') as HTMLInputElement;
    expect(cochee.checked).toBe(false);

    const inputs = dialog.querySelectorAll('input[type="text"]');
    const setInput = (el: Element, val: string) => {
      (el as HTMLInputElement).value = val;
      el.dispatchEvent(new Event('input', { bubbles: true }));
    };
    setInput(inputs[0]!, 'sb-cochee');
    cochee.checked = true;
    cochee.dispatchEvent(new Event('change', { bubbles: true }));
    await (dialog.querySelector('[data-test="sandbox-create-submit"]') as HTMLElement).click();
    await settle();
    for (const d of document.body.querySelectorAll('[role="dialog"]')) d.remove();

    // Seconde création : la case est redevenue décochée.
    await wrapper.get('button[aria-label="Nouvelle sandbox"]').trigger('click');
    await settle();
    dialog = document.querySelector('[role="dialog"]')!;
    const inputs2 = dialog.querySelectorAll('input[type="text"]');
    setInput(inputs2[0]!, 'sb-sans');
    const cochee2 = dialog.querySelector('[data-test="create-vscode"]') as HTMLInputElement;
    expect(cochee2.checked).toBe(false);
    await (dialog.querySelector('[data-test="sandbox-create-submit"]') as HTMLElement).click();
    await settle();

    expect(corps).toHaveLength(2);
    expect(corps[0]).toEqual({ name: 'sb-cochee', project: 'demo', branch: 'main', vscode: true });
    expect(corps[1]).toEqual({ name: 'sb-sans', project: 'demo', branch: 'main' });
    expect('vscode' in (corps[1] as object)).toBe(false);
  });

  it('Scenario: sandbox à redémarrer — seule celle à RestartPending True porte le repère, son infobulle reprend le message et dit « suspendre puis reprendre »', async () => {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes'
        ? json([
            {
              metadata: { name: 'sb-redemarrer' },
              spec: { project: 'demo', branch: 'main' },
              status: {
                phase: 'Running',
                conditions: [
                  { type: 'Ready', status: 'True', message: 'phase=Running' },
                  {
                    type: 'RestartPending',
                    status: 'True',
                    message: 'spec modifiée depuis le dernier démarrage',
                  },
                ],
              },
            },
            {
              metadata: { name: 'sb-a-jour' },
              spec: { project: 'demo', branch: 'main' },
              status: {
                phase: 'Running',
                conditions: [
                  { type: 'Ready', status: 'True', message: 'phase=Running' },
                  {
                    type: 'RestartPending',
                    status: 'False',
                    message: 'pod à jour avec la spec courante',
                  },
                ],
              },
            },
          ])
        : undefined,
    );

    const { wrapper } = mountWidget({ project: 'demo' });
    await settle();

    const cartes = wrapper.findAll('[data-test="sandbox-card"]');
    expect(cartes).toHaveLength(2);
    const aRedemarrer = cartes.find((c) => c.text().includes('sb-redemarrer'))!;
    const aJour = cartes.find((c) => c.text().includes('sb-a-jour'))!;

    // Seul le repère « à redémarrer » : la sandbox à `RestartPending` `False` n'en porte pas.
    const repere = aRedemarrer.get('[data-test="restart-marker"]');
    expect(repere.text()).toContain('à redémarrer');
    expect(aJour.find('[data-test="restart-marker"]').exists()).toBe(false);

    // L'infobulle reprend le message de la condition et dit « suspendre puis
    // reprendre » (SandboxesWidget.sdd, Must « À redémarrer »).
    const infobulle = repere.attributes('title');
    expect(infobulle).toContain('spec modifiée depuis le dernier démarrage');
    expect(infobulle).toContain('suspendre puis reprendre');
  });
});