import { createMemoryHistory, createRouter } from 'vue-router';
import { mount } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import MenuBar from './MenuBar.vue';
import { clearIdeActions, registerIdeActions, useIdeSession } from '../composables/useIdeSession';

/** Ouvre `menuLabel` (pointerdown, pas click — cf. reka-ui) puis clique
 *  l'item dont le texte contient `itemLabel`. Le contenu du menu est
 *  téléporté dans document.body (MenubarPortal). */
async function openMenuAndClick(wrapper: ReturnType<typeof mount>, menuLabel: string, itemLabel: string) {
  const trigger = wrapper.find(`[data-value="${menuLabel}"]`);
  expect(trigger.exists()).toBe(true);
  trigger.element.dispatchEvent(
    new PointerEvent('pointerdown', { button: 0, bubbles: true, cancelable: true }),
  );
  await wrapper.vm.$nextTick();
  await new Promise((r) => setTimeout(r, 0));

  const items = [...document.querySelectorAll('[role="menuitem"]')];
  const item = items.find((el) => el.textContent?.includes(itemLabel));
  expect(item).toBeTruthy();
  item!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
  await wrapper.vm.$nextTick();
  await new Promise((r) => setTimeout(r, 0));
}

describe('MenuBar', () => {
  afterEach(() => {
    clearIdeActions();
  });

  it("Enregistrer appelle ideActions.saveActiveFile", async () => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/start', component: { template: '<div>Start</div>' } }],
    });
    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/start');
    await router.isReady();

    const save = vi.fn();
    registerIdeActions({ saveActiveFile: save });

    await openMenuAndClick(wrapper, 'Fichier', 'Enregistrer');

    expect(save).toHaveBeenCalledTimes(1);
  });

  it("Fermer l'onglet appelle ideActions.closeActiveTab", async () => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/start', component: { template: '<div>Start</div>' } }],
    });
    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/start');
    await router.isReady();

    const closeTab = vi.fn();
    registerIdeActions({ closeActiveTab: closeTab });

    await openMenuAndClick(wrapper, 'Fichier', "Fermer l'onglet");

    expect(closeTab).toHaveBeenCalledTimes(1);
  });

  it('Vers le projet navigue vers /p/:projectName depuis la route sandbox', async () => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/p/:projectName', component: { template: '<div>Project</div>' } },
        {
          path: '/p/:projectName/s/:sandboxName',
          component: { template: '<div>Sandbox</div>' },
        },
      ],
    });
    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/p/demo/s/main');
    await router.isReady();

    await openMenuAndClick(wrapper, 'Fichier', 'Vers le projet');

    expect(router.currentRoute.value.path).toBe('/p/demo');
  });

  it('Explorer (Affichage) appelle ideActions.openExplorer', async () => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/start', component: { template: '<div>Start</div>' } }],
    });
    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/start');
    await router.isReady();

    const openExplorer = vi.fn();
    registerIdeActions({ openExplorer });

    await openMenuAndClick(wrapper, 'Affichage', 'Explorer');

    expect(openExplorer).toHaveBeenCalledTimes(1);
  });

  it('Nouveau terminal (Affichage) appelle ideActions.newTerminal', async () => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/start', component: { template: '<div>Start</div>' } }],
    });
    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/start');
    await router.isReady();

    const newTerminal = vi.fn();
    registerIdeActions({ newTerminal });

    await openMenuAndClick(wrapper, 'Affichage', 'Nouveau terminal');

    expect(newTerminal).toHaveBeenCalledTimes(1);
  });

  // Lot IDE-C (ide.sdd 0.1.1, Scenario `santé du code en onglet`) : le menu
  // « Affichage » porte « Santé du code », qui ouvre le widget de santé de la
  // sandbox dans un onglet (l'ouverture elle-même est testée dans IdeShell).
  it('Santé du code (Affichage) appelle ideActions.showCodeHealth', async () => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/start', component: { template: '<div>Start</div>' } }],
    });
    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/start');
    await router.isReady();

    const showCodeHealth = vi.fn();
    registerIdeActions({ showCodeHealth });

    await openMenuAndClick(wrapper, 'Affichage', 'Santé du code');

    expect(showCodeHealth).toHaveBeenCalledTimes(1);
  });

  // Tâche 0.1.1-alpha.2 (ide.sdd, Scenario `vue d'ensemble au menu`) : le menu
  // « Affichage » porte « Vue d'ensemble », qui mène à la route
  // `sandbox-overview` — l'entrée n'existe que si l'IDE courant a enregistré
  // l'action `showOverview` (IdeShell ne l'enregistre que pour une sandbox
  // rattachée à un projet connu ; sans projet, l'entrée est absente).
  async function openMenu(wrapper: ReturnType<typeof mount>, menuLabel: string) {
    const trigger = wrapper.find(`[data-value="${menuLabel}"]`);
    expect(trigger.exists()).toBe(true);
    trigger.element.dispatchEvent(
      new PointerEvent('pointerdown', { button: 0, bubbles: true, cancelable: true }),
    );
    await wrapper.vm.$nextTick();
    await new Promise((r) => setTimeout(r, 0));
    return [...document.querySelectorAll('[role="menuitem"]')];
  }

  it('vue d\'ensemble au menu : l\'entrée appelle ideActions.showOverview', async () => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/start', component: { template: '<div>Start</div>' } }],
    });
    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/start');
    await router.isReady();

    const showOverview = vi.fn();
    registerIdeActions({ showOverview });

    try {
      await openMenuAndClick(wrapper, 'Affichage', 'Vue d\'ensemble');
      expect(showOverview).toHaveBeenCalledTimes(1);
    } finally {
      // Pas de portail de menu laissé derrière ce test (téléporté dans body).
      wrapper.unmount();
    }
  });

  it('vue d\'ensemble au menu : sans projet connu (aucune action showOverview), l\'entrée est absente', async () => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/start', component: { template: '<div>Start</div>' } }],
    });
    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/start');
    await router.isReady();

    try {
      // Aucune action `showOverview` enregistrée (pas d'IDE, ou IDE sans projet
      // connu) : l'entrée « Vue d'ensemble » ne figure pas au menu.
      const items = await openMenu(wrapper, 'Affichage');
      expect(items.some((el) => el.textContent?.includes('Vue d\'ensemble'))).toBe(false);
      // Les autres entrées du menu restent présentes.
      expect(items.some((el) => el.textContent?.includes('Santé du code'))).toBe(true);
    } finally {
      // Le menu ouvert est téléporté dans `document.body` : le démonter ici
      // pour ne pas laisser de portail derrière ce test.
      wrapper.unmount();
    }
  });

  // Scenario: nouvelle session depuis le menu (panels/Chat.sdd)
  it('nouvelle_session_depuis_le_menu', async () => {
    let createdBody: Record<string, unknown> | undefined;
    const fetchSpy = vi.fn(async (input: unknown, init?: RequestInit) => {
      const url = String(input);
      const method = init?.method ?? 'GET';
      const body = init?.body ? (JSON.parse(String(init.body)) as Record<string, unknown>) : undefined;
      if (method === 'GET' && url === '/api/me') {
        return new Response(JSON.stringify({ k8s_owner_name: 'ana' }), {
          status: 200,
          headers: { 'content-type': 'application/json' },
        });
      }
      if (method === 'POST' && url === '/api/v1/lymaille/conversations') {
        createdBody = body;
        return new Response(
          JSON.stringify({ id: 'sess-9', kind: 'work', agent_id: body?.agent ?? '', context: body?.context ?? '' }),
          { status: 200, headers: { 'content-type': 'application/json' } },
        );
      }
      return new Response('{}', { status: 404, headers: { 'content-type': 'application/json' } });
    });
    vi.stubGlobal('fetch', fetchSpy);

    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/p/:projectName/s/:sandboxName', component: { template: '<div>Sandbox</div>' } },
      ],
    });
    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/p/demo/s/web-dev');
    await router.isReady();

    await openMenuAndClick(wrapper, 'Exécution', 'Nouvelle session agent');
    // La création attend la réponse à `GET /api/me` : laisser les promesses s'écouler.
    for (let i = 0; i < 10; i += 1) await new Promise((r) => setTimeout(r, 0));

    expect(createdBody).toEqual({ context: 'H_sandbox_ana_web-dev', agent: 'G_sandbox' });
    expect(useIdeSession().activeConversationId.value).toBe('sess-9');
    expect(useIdeSession().startingSession.value).toBe(false);
    expect(useIdeSession().sessionError.value).toBeNull();
    vi.unstubAllGlobals();
  });

  // Scenario: échec de la nouvelle session (panels/Chat.sdd)
  it('echec_de_la_nouvelle_session', async () => {
    const fetchSpy = vi.fn(async (input: unknown, init?: RequestInit) => {
      const url = String(input);
      const method = init?.method ?? 'GET';
      if (method === 'GET' && url === '/api/me') {
        return new Response(JSON.stringify({ k8s_owner_name: 'ana' }), {
          status: 200,
          headers: { 'content-type': 'application/json' },
        });
      }
      if (method === 'POST' && url === '/api/v1/lymaille/conversations') {
        return new Response('panne serveur', { status: 500, headers: { 'content-type': 'text/plain' } });
      }
      return new Response('{}', { status: 404, headers: { 'content-type': 'application/json' } });
    });
    vi.stubGlobal('fetch', fetchSpy);

    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/p/:projectName/s/:sandboxName', component: { template: '<div>Sandbox</div>' } },
      ],
    });
    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/p/demo/s/web-dev');
    await router.isReady();

    const { activeConversationId, sessionError, startingSession } = useIdeSession();
    activeConversationId.value = 'conv-keep';

    await openMenuAndClick(wrapper, 'Exécution', 'Nouvelle session agent');
    for (let i = 0; i < 10; i += 1) await new Promise((r) => setTimeout(r, 0));

    // `sessionError` porte un message lisible, `startingSession` retombe à
    // faux et `activeConversationId` n'a pas changé.
    expect(sessionError.value).toBeTruthy();
    expect(sessionError.value).toContain('panne serveur');
    expect(startingSession.value).toBe(false);
    expect(activeConversationId.value).toBe('conv-keep');
    vi.unstubAllGlobals();
  });

  // Couverture Handles (panels/Chat.sdd) : `startingSession` retombe à faux
  // même si l'utilisateur quitte la sandbox avant la réponse — la route change
  // pendant l'attente de `GET /api/me`, qui ne peut plus jamais répondre.
  it('départ de la route pendant le chargement : startingSession ne reste pas bloqué', async () => {
    let resolveMe: ((value: Response) => void) | undefined;
    const fetchSpy = vi.fn(async (input: unknown, init?: RequestInit) => {
      const url = String(input);
      const method = init?.method ?? 'GET';
      if (method === 'GET' && url === '/api/me') {
        return new Promise<Response>((resolve) => {
          resolveMe = resolve;
        });
      }
      return new Response('{}', { status: 404, headers: { 'content-type': 'application/json' } });
    });
    vi.stubGlobal('fetch', fetchSpy);

    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/start', component: { template: '<div>Start</div>' } },
        { path: '/p/:projectName/s/:sandboxName', component: { template: '<div>Sandbox</div>' } },
      ],
    });
    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/p/demo/s/web-dev');
    await router.isReady();

    const { activeConversationId, startingSession } = useIdeSession();
    activeConversationId.value = null;

    await openMenuAndClick(wrapper, 'Exécution', 'Nouvelle session agent');
    for (let i = 0; i < 10; i += 1) await new Promise((r) => setTimeout(r, 0));
    // L'action attend la réponse à `GET /api/me`.
    expect(startingSession.value).toBe(true);

    // L'utilisateur quitte la route de la sandbox avant la réponse…
    await router.push('/start');
    await new Promise((r) => setTimeout(r, 0));
    // …la réponse arrive quand même, tard.
    resolveMe?.(
      new Response(JSON.stringify({ k8s_owner_name: 'ana' }), {
        status: 200,
        headers: { 'content-type': 'application/json' },
      }),
    );
    for (let i = 0; i < 10; i += 1) await new Promise((r) => setTimeout(r, 0));

    // `startingSession` retombe à faux et aucune session n'est posée.
    expect(startingSession.value).toBe(false);
    expect(activeConversationId.value).toBeNull();
    vi.unstubAllGlobals();
  });

  // Couverture Handles (panels/Chat.sdd) : la session créée tardivement n'est
  // pas posée comme active si l'utilisateur a quitté la route de la sandbox
  // entre le clic et la réponse du serveur.
  it('départ de la route pendant la création : pas de session posée', async () => {
    let resolvePost: ((value: Response) => void) | undefined;
    const fetchSpy = vi.fn(async (input: unknown, init?: RequestInit) => {
      const url = String(input);
      const method = init?.method ?? 'GET';
      if (method === 'GET' && url === '/api/me') {
        return new Response(JSON.stringify({ k8s_owner_name: 'ana' }), {
          status: 200,
          headers: { 'content-type': 'application/json' },
        });
      }
      if (method === 'POST' && url === '/api/v1/lymaille/conversations') {
        return new Promise<Response>((resolve) => {
          resolvePost = resolve;
        });
      }
      return new Response('{}', { status: 404, headers: { 'content-type': 'application/json' } });
    });
    vi.stubGlobal('fetch', fetchSpy);

    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/start', component: { template: '<div>Start</div>' } },
        { path: '/p/:projectName/s/:sandboxName', component: { template: '<div>Sandbox</div>' } },
      ],
    });
    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/p/demo/s/web-dev');
    await router.isReady();

    const { activeConversationId, startingSession } = useIdeSession();
    activeConversationId.value = null;

    await openMenuAndClick(wrapper, 'Exécution', 'Nouvelle session agent');
    for (let i = 0; i < 10; i += 1) await new Promise((r) => setTimeout(r, 0));
    // La création est en vol (le serveur tarde).
    expect(resolvePost).toBeDefined();
    expect(startingSession.value).toBe(true);

    // L'utilisateur quitte la route de la sandbox…
    await router.push('/start');
    await new Promise((r) => setTimeout(r, 0));
    // …la réponse arrive tard, avec une session.
    resolvePost?.(
      new Response(JSON.stringify({ id: 'sess-x', kind: 'work', agent_id: '', context: '' }), {
        status: 200,
        headers: { 'content-type': 'application/json' },
      }),
    );
    for (let i = 0; i < 10; i += 1) await new Promise((r) => setTimeout(r, 0));

    // La session tardive n'est pas posée comme active.
    expect(activeConversationId.value).toBeNull();
    expect(startingSession.value).toBe(false);
    vi.unstubAllGlobals();
  });

  it('navigue vers /settings quand on clique sur Configuration', async () => {
    // Route initiale ≠ /settings : le test échoue si le clic ne déclenche pas
    // la navigation (pas de faux positif via un redirect initial).
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/start', component: { template: '<div>Start</div>' } },
        { path: '/settings', component: { template: '<div>Settings</div>' } },
      ],
    });

    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/start');
    await router.isReady();
    expect(router.currentRoute.value.path).toBe('/start');

    // 1. Ouvrir le menu "Affichage" : le trigger reka-ui ouvre le menu sur
    //    pointerdown (bouton gauche, sans ctrl) — pas un simple click.
    const trigger = wrapper.find('[data-value="Affichage"]');
    expect(trigger.exists()).toBe(true);
    trigger.element.dispatchEvent(
      new PointerEvent('pointerdown', { button: 0, bubbles: true, cancelable: true }),
    );
    await wrapper.vm.$nextTick();
    await new Promise((r) => setTimeout(r, 0));

    // 2. Le contenu du menu est téléporté dans document.body (MenubarPortal).
    //    L'item "Configuration" est rendu avec role="menuitem" : un click DOM
    //    déclenche le handler onClick de reka-ui qui émet @select.
    const items = [...document.querySelectorAll('[role="menuitem"]')];
    const configItem = items.find((el) => el.textContent?.includes('Configuration'));
    expect(configItem).toBeTruthy();
    configItem!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    await wrapper.vm.$nextTick();
    await new Promise((r) => setTimeout(r, 0));

    expect(router.currentRoute.value.path).toBe('/settings');
  });

  it('Rechercher (Édition) appelle ideActions.findInActiveFile', async () => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/start', component: { template: '<div>Start</div>' } }],
    });
    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/start');
    await router.isReady();

    const findInActiveFile = vi.fn();
    registerIdeActions({ findInActiveFile });

    await openMenuAndClick(wrapper, 'Édition', 'Rechercher');

    expect(findInActiveFile).toHaveBeenCalledTimes(1);
  });

  it('Remplacer (Édition) appelle ideActions.replaceInActiveFile', async () => {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/start', component: { template: '<div>Start</div>' } }],
    });
    const wrapper = mount(MenuBar, { global: { plugins: [router] } });
    await router.push('/start');
    await router.isReady();

    const replaceInActiveFile = vi.fn();
    registerIdeActions({ replaceInActiveFile });

    await openMenuAndClick(wrapper, 'Édition', 'Remplacer');

    expect(replaceInActiveFile).toHaveBeenCalledTimes(1);
  });
});
