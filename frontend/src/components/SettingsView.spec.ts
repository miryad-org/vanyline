import { afterEach, describe, expect, it, vi } from 'vitest';
import { defineComponent, h } from 'vue';
import { mount } from '@vue/test-utils';
import SettingsView from './SettingsView.vue';
import { activeNav } from './settings/navState';

// Scenarios de SettingsView.sdd (réécriture lot C : ConfigShell sur `resources.ts`,
// `ContextChat` `settings` sans sélecteur, amorçage par `NoProfileError`). Le mock
// imite le VRAI serveur (miryad-core 0.5.0) : listes paginées
// {items, page, per_page, total_items, total_pages}, et toute route inconnue rend
// une page HTML en 200 (fallback SPA de l'app).

const ContextChatStub = defineComponent({
  name: 'ContextChat',
  props: { kind: String, data: Object },
  emits: ['turn-finished'],
  setup() {
    return () => h('div', { class: 'ctx-stub' });
  },
});

function setWidth(width: number) {
  Object.defineProperty(window, 'innerWidth', { configurable: true, writable: true, value: width });
}

async function flush() {
  for (let i = 0; i < 8; i++) await new Promise((r) => setTimeout(r, 0));
}

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

/** Page miryad-core (`query::PagedResult`). */
function paged(items: unknown[]): unknown {
  return { items, page: 1, per_page: 100, total_items: items.length, total_pages: 1 };
}

function mockServer(routes: Record<string, () => Response>) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
    const method = (init?.method ?? 'GET').toUpperCase();
    const url = typeof input === 'string' ? input : String(input);
    const route = routes[`${method} ${url.split('?')[0]}`];
    if (route) return route();
    // Route inconnue : page HTML en 200 (fallback SPA de l'app).
    return new Response('<!doctype html><html></html>', {
      status: 200,
      headers: { 'Content-Type': 'text/html' },
    });
  });
}

function countCalls(spy: { mock: { calls: unknown[][] } }, prefix: string, method?: string) {
  return spy.mock.calls.filter(([url, init]) => {
    if (!String(url).startsWith(prefix)) return false;
    return method === undefined || (init as RequestInit | undefined)?.method === method;
  }).length;
}

const QWEN = { id: 1, name: 'qwen', profile: { name: 'qwen' }, created_at: '2026-12-01T00:00:00Z' };
const LENT = { id: 2, name: 'lent', profile: { name: 'lent' }, created_at: '2026-12-01T00:00:00Z' };
const GRAFANA = { id: 3, name: 'grafana', url: 'http://grafana:3000', auth_mode: 'none', active: true };

/** Routes communes : identité (`/api/v1/me` miryad-core, `/api/me` app), clé SSH
 *  (`/api/me/ssh-key`, section « Clé SSH » de l'écran Compte), jetons
 *  personnels de la section « Mes jetons » montée dans l'écran Compte
 *  (`app/src/user_secrets.sdd`), profils, réglages et serveurs MCP. */
function commonRoutes(
  groups: string[],
  overrides: Record<string, () => Response> = {},
): Record<string, () => Response> {
  return {
    'GET /api/v1/me': () => json({ subject: 'u', email: null, groups }),
    'GET /api/me': () => json({ email: 'u@example.org', k8s_owner_name: 'owner' }),
    'GET /api/me/ssh-key': () => json({ publicKey: null }),
    'GET /api/me/secrets': () => json([]),
    'GET /api/v1/lymaille_profiles': () => json(paged([QWEN, LENT])),
    'GET /api/v1/app-settings': () => json(paged([])),
    'GET /api/v1/lymaille_mcp_servers': () => json(paged([GRAFANA])),
    ...overrides,
  };
}

describe('SettingsView — SettingsView.sdd (lot C)', () => {
  afterEach(() => {
    setWidth(1024);
    // `activeNav` est un état de module : remis à sa valeur initiale (écran Compte).
    activeNav.value = { groupLabel: 'Compte', screenLabel: 'Compte' };
    vi.restoreAllMocks();
  });

  // Scenario: `fil_d_ariane_suit_l_ecran` (SettingsView.sdd) — chaque `nav-change` de
  // ConfigShell est écrit dans `settings/navState.ts` (`activeNav`).
  it('fil_d_ariane_suit_l_ecran : chaque nav-change écrit activeNav', async () => {
    setWidth(1280);
    activeNav.value = { groupLabel: 'Compte', screenLabel: 'Compte' };
    mockServer(commonRoutes(['admin']));
    const wrapper = mount(SettingsView, { global: { stubs: { ContextChat: ContextChatStub } } });
    await flush();

    // Au montage : ConfigShell annonce l'écran ouvert (Compte).
    expect(activeNav.value).toEqual({ groupLabel: 'Compte', screenLabel: 'Compte' });

    // L'utilisateur ouvre l'écran « Agents » : activeNav suit.
    await wrapper.get('[data-screen="res:lymaille_agents"]').trigger('click');
    await flush();
    expect(activeNav.value).toEqual({ groupLabel: 'Configuration', screenLabel: 'Agents' });
    wrapper.unmount();
  });

  // Test d'intégration : la VRAIE chaîne — ConfigShell réel, formulaire réel
  // (McpServerForm) et resourceClient réel ; seul `fetch` est mocké.
  // Lot 12b — SettingsView.sdd `Exposes` « Mémoire (alpha.21) » : un écran « Mémoire »,
  // visible de tous, dans le groupe « Compte » de ConfigShell (slot `memory`), monte
  // `MemorySettingsScreen` ; le fil d'Ariane donne « Compte › Mémoire ».
  it('memoire : écran « Mémoire » visible de tous, MemorySettingsScreen monté, fil d\'Ariane Compte › Mémoire', async () => {
    setWidth(1280);

    // Administrateur, puis utilisateur ordinaire : les deux voient l'écran.
    for (const groups of [['admin'], []]) {
      mockServer(
        commonRoutes(groups, {
          // `memoryClient.listMemories` : `GET /api/v1/lymaille/memories?level=user`
          // (REST de la crate, `dsd/app/memory.md#P-1` — résumés sans corps).
          'GET /api/v1/lymaille/memories': () =>
            json({ items: [{ id: 'm1', title: 'Éditeur : espaces' }] }),
        }),
      );
      const wrapper = mount(SettingsView, { global: { stubs: { ContextChat: ContextChatStub } } });
      await flush();

      // Le groupe « Compte » liste le compte puis « Mémoire », juste après.
      const items = wrapper.get('[data-group="account"]').findAll('.nav-item');
      expect(items[0].attributes('data-screen')).toBe('account');
      expect(items[1].attributes('data-screen')).toBe('memory');
      expect(items[1].text()).toBe('Mémoire');

      // Clic : le VRAI MemorySettingsScreen est monté (seul `fetch` est mocké).
      await wrapper.get('[data-screen="memory"]').trigger('click');
      await flush();
      expect(wrapper.find('.mem').exists()).toBe(true);
      expect(wrapper.get('[data-testid="mem-row"]').text()).toContain('Éditeur : espaces');

      // Fil d'Ariane : `nav-change` porté par ConfigShell, écrit dans `activeNav`.
      expect(activeNav.value).toEqual({ groupLabel: 'Compte', screenLabel: 'Mémoire' });
      wrapper.unmount();
      vi.restoreAllMocks();
    }
  });

  // Écran « Projets » (AgentChoicesScreen.sdd, Page « Projets » : écran de `/settings`
  // pour TOUT utilisateur) : le groupe « Compte » de ConfigShell porte l'entrée
  // « Projets » (slot `agent-choices`) et monte le VRAI AgentChoicesScreen ; le fil
  // d'Ariane donne « Compte › Projets ».
  it('projets : entrée « Projets » visible de tous, AgentChoicesScreen monté, fil d\'Ariane Compte › Projets', async () => {
    setWidth(1280);

    // Administrateur, puis utilisateur ordinaire : les deux voient l'écran.
    for (const groups of [['admin'], []]) {
      mockServer(
        commonRoutes(groups, {
          // Routes de l'écran « Projets » (AgentChoicesScreen.sdd) : les choix, les
          // projets, les agents proposés (privés + catalogue, par nature), puis les
          // contextes (lignes attribuées vides, contextes personnels et catalogue).
          'GET /api/agent-choices': () =>
            json({ defaults: { config: null, home: null, project: null, sandbox: null }, projects: {} }),
          'GET /api/projects': () => json([]),
          'GET /api/v1/lymaille_agents': () =>
            json(paged([{ id: 1, agent_id: 'mes_agents', kind: 'work', profile: 'qwen' }])),
          'GET /api/v1/lymaille_catalog_agents': () =>
            json(paged([{ id: 2, agent_id: 'G_home', kind: 'work', profile: 'qwen' }])),
          'GET /api/v1/project-contexts': () => json(paged([])),
          'GET /api/v1/lymaille_contexts': () => json(paged([])),
          'GET /api/v1/lymaille_catalog_contexts': () => json(paged([])),
        }),
      );
      const wrapper = mount(SettingsView, { global: { stubs: { ContextChat: ContextChatStub } } });
      await flush();

      // Le groupe « Compte » liste le compte, « Mémoire », puis « Projets ».
      const items = wrapper.get('[data-group="account"]').findAll('.nav-item');
      expect(items[0].attributes('data-screen')).toBe('account');
      expect(items[1].attributes('data-screen')).toBe('memory');
      expect(items[2].attributes('data-screen')).toBe('agent-choices');
      expect(items[2].text()).toBe('Projets');

      // Clic : le VRAI AgentChoicesScreen est monté (seul `fetch` est mocké) et
      // propose les agents de la nature attendue.
      await wrapper.get('[data-screen="agent-choices"]').trigger('click');
      await flush();
      expect(wrapper.find('.agent-choices').exists()).toBe(true);
      const sandboxSelect = wrapper.get('select[aria-label="Agent — Sandbox"]');
      expect(sandboxSelect.findAll('option').map((o) => o.attributes('value'))).toContain('mes_agents');
      // La nature « Config » n'est pas proposée aux emplacements de travail.
      const configSelect = wrapper.get('select[aria-label="Agent — Configuration"]');
      expect(configSelect.findAll('option').map((o) => o.attributes('value'))).not.toContain('mes_agents');

      // Fil d'Ariane : `nav-change` porté par ConfigShell, écrit dans `activeNav`.
      expect(activeNav.value).toEqual({ groupLabel: 'Compte', screenLabel: 'Projets' });
      wrapper.unmount();
      vi.restoreAllMocks();
    }
  });

  it('configuration_par_l_assistant : la liste est rechargée à la fin du tour', async () => {
    setWidth(1280);
    const spy = mockServer(commonRoutes(['admin']));
    const wrapper = mount(SettingsView, { global: { stubs: { ContextChat: ContextChatStub } } });
    await flush();

    // Écran « Serveurs MCP » (administration) : la liste réelle affiche la ligne.
    await wrapper.get('[data-screen="res:lymaille_mcp_servers"]').trigger('click');
    await flush();
    expect(wrapper.text()).toContain('grafana');

    // Le formulaire réel s'ouvre sur la ligne (ligne complète portée).
    await wrapper.get('[data-testid="edit"]').trigger('click');
    await flush();
    const nameInput = wrapper.findAll('input').find((i) => i.element.value === 'grafana');
    expect(nameInput).toBeDefined();
    await wrapper.get('[data-testid="cancel"]').trigger('click');
    await flush();

    // Fin de tour de l'agent : la liste ouverte est rechargée (GET à nouveau).
    const before = countCalls(spy, '/api/v1/lymaille_mcp_servers', 'GET');
    wrapper.findComponent({ name: 'ContextChat' }).vm.$emit('turn-finished');
    await flush();
    expect(countCalls(spy, '/api/v1/lymaille_mcp_servers', 'GET')).toBeGreaterThan(before);
  });

  it('premier_demarrage_sans_profil : assistant désactivé, explication selon le rôle', async () => {
    setWidth(1280);
    activeNav.value = { groupLabel: 'Compte', screenLabel: 'Compte' };

    // Utilisateur ordinaire : on lui demande de voir son administrateur ; aucun écran
    // n'est ouvert pour lui (l'écran « Fournisseurs » est réservé aux administrateurs).
    const spy = mockServer(commonRoutes([], { 'GET /api/v1/lymaille_profiles': () => json(paged([])) }));
    const ordinary = mount(SettingsView, { global: { stubs: { ContextChat: ContextChatStub } } });
    await flush();
    expect(ordinary.findComponent({ name: 'ContextChat' }).exists()).toBe(false);
    const alertOrdinary = ordinary.get('[role="alert"]');
    expect(alertOrdinary.text().toLowerCase()).toContain('administrateur');
    expect(activeNav.value).toEqual({ groupLabel: 'Compte', screenLabel: 'Compte' });
    ordinary.unmount();

    // Administrateur : on lui indique fournisseur, profil, puis l'écran « Global » — et
    // l'écran « Fournisseurs » est OUVERT une fois au montage (il reste libre d'en changer).
    spy.mockImplementation(async (input: unknown, init?: RequestInit) => {
      const method = (init?.method ?? 'GET').toUpperCase();
      const url = typeof input === 'string' ? input : String(input);
      const routes = commonRoutes(['admin'], {
        'GET /api/v1/lymaille_profiles': () => json(paged([])),
        // « Fournisseurs » est ouvert au montage : sa liste (vide) doit se charger.
        'GET /api/v1/lymaille_providers': () => json(paged([])),
      });
      const route = routes[`${method} ${url.split('?')[0]}`];
      if (route) return route();
      return new Response('<!doctype html><html></html>', { status: 200, headers: { 'Content-Type': 'text/html' } });
    });
    const admin = mount(SettingsView, { global: { stubs: { ContextChat: ContextChatStub } } });
    await flush();
    expect(admin.findComponent({ name: 'ContextChat' }).exists()).toBe(false);
    const alertAdmin = admin.get('[role="alert"]');
    expect(alertAdmin.text().toLowerCase()).toContain('fournisseur');
    expect(alertAdmin.text()).toContain('Global');
    // « Fournisseurs » ouvert au montage : nav-change porté, écran actif dans la coque.
    expect(activeNav.value).toEqual({ groupLabel: 'Administration', screenLabel: 'Fournisseurs' });
    expect(admin.get('[data-screen="res:lymaille_providers"]').classes()).toContain('active');
    // Une fois au montage : il reste libre d'en changer.
    await admin.get('[data-screen="res:lymaille_mcp_servers"]').trigger('click');
    await flush();
    expect(activeNav.value).toEqual({ groupLabel: 'Administration', screenLabel: 'Serveurs MCP' });
    admin.unmount();

    // `default_profile` désigne un profil absent : refus aussi (amorçage complet).
    spy.mockImplementation(async (input: unknown, init?: RequestInit) => {
      const method = (init?.method ?? 'GET').toUpperCase();
      const url = typeof input === 'string' ? input : String(input);
      const routes = commonRoutes(['admin'], {
        'GET /api/v1/app-settings': () =>
          json(paged([{ id: 7, key: 'default_profile', value: { profile: 'gpt' } }])),
      });
      const route = routes[`${method} ${url.split('?')[0]}`];
      if (route) return route();
      return new Response('<!doctype html><html></html>', { status: 200, headers: { 'Content-Type': 'text/html' } });
    });
    const staleDefault = mount(SettingsView, { global: { stubs: { ContextChat: ContextChatStub } } });
    await flush();
    expect(staleDefault.findComponent({ name: 'ContextChat' }).exists()).toBe(false);
    expect(staleDefault.get('[role="alert"]').text()).toContain('gpt');
    staleDefault.unmount();

    // Vérification impossible (liste illisible) : l'ouverture est tentée quand même.
    spy.mockImplementation(async (input: unknown, init?: RequestInit) => {
      const method = (init?.method ?? 'GET').toUpperCase();
      const url = typeof input === 'string' ? input : String(input);
      if (url.split('?')[0] === '/api/v1/lymaille_profiles') {
        return new Response('<!doctype html><html></html>', { status: 200, headers: { 'Content-Type': 'text/html' } });
      }
      const routes = commonRoutes(['admin']);
      const route = routes[`${method} ${url.split('?')[0]}`];
      if (route) return route();
      return new Response('<!doctype html><html></html>', { status: 200, headers: { 'Content-Type': 'text/html' } });
    });
    const unreadable = mount(SettingsView, { global: { stubs: { ContextChat: ContextChatStub } } });
    await flush();
    expect(unreadable.findComponent({ name: 'ContextChat' }).exists()).toBe(true);
    unreadable.unmount();
  });

  it('reglages_globaux_pour_les_admins : le groupe « Global » n\'existe que pour l\'administrateur', async () => {
    setWidth(1280);
    mockServer(commonRoutes(['admin']));
    const admin = mount(SettingsView, { global: { stubs: { ContextChat: ContextChatStub } } });
    await flush();
    expect(admin.find('[data-group="administration"]').exists()).toBe(true);
    // Écran « Global » réel (slot) : le réglage `default_profile` est proposé.
    await admin.get('[data-screen="res:app-settings"]').trigger('click');
    await flush();
    expect(admin.find('select[aria-label="Profil par défaut"]').exists()).toBe(true);
    admin.unmount();
    vi.restoreAllMocks();

    mockServer(commonRoutes([]));
    const ordinary = mount(SettingsView, { global: { stubs: { ContextChat: ContextChatStub } } });
    await flush();
    expect(ordinary.find('[data-group="administration"]').exists()).toBe(false);
    expect(ordinary.find('[data-screen="res:app-settings"]').exists()).toBe(false);
    expect(ordinary.text()).not.toContain('Global');
    ordinary.unmount();
  });

  it('aucun_choix_pour_l_assistant : aucun sélecteur d\'agent ni de modèle', async () => {
    setWidth(1280);
    mockServer(commonRoutes(['admin']));
    const wrapper = mount(SettingsView, { global: { stubs: { ContextChat: ContextChatStub } } });
    await flush();
    const chat = wrapper.findComponent({ name: 'ContextChat' });
    expect(chat.exists()).toBe(true);
    // Le chat reçoit le contexte `settings` et rien d'autre : pas d'agent, pas de profil.
    expect(chat.props('kind')).toBe('settings');
    expect(chat.props('data')).toEqual({});
    // `session` n'est déclaré ni en prop ni en attribut : aucun choix n'est imposé au chat.
    expect(chat.props('session')).toBeUndefined();
    expect(chat.attributes('session')).toBeUndefined();
    expect(wrapper.findAll('select')).toHaveLength(0);
    wrapper.unmount();
  });

  it('controle_segmente_sous_md', async () => {
    setWidth(390);
    mockServer(commonRoutes(['admin']));
    const wrapper = mount(SettingsView, { global: { stubs: { ContextChat: ContextChatStub } } });
    await flush();

    const tablist = wrapper.find('[role="tablist"]');
    expect(tablist.exists()).toBe(true);
    const tabs = tablist.findAll('[role="tab"]');
    expect(tabs.map((t) => t.text())).toEqual(['Configuration', 'Assistant']);
    expect(tabs[0].attributes('aria-selected')).toBe('true');
    expect(tabs[1].attributes('aria-selected')).toBe('false');
    expect(wrapper.find('.settings-main').attributes('style') ?? '').not.toContain('display: none');

    await tabs[1].trigger('click');
    await flush();
    expect(tabs[1].attributes('aria-selected')).toBe('true');
    expect(tabs[0].attributes('aria-selected')).toBe('false');
    expect(wrapper.findComponent({ name: 'ContextChat' }).exists()).toBe(true);
    expect(wrapper.find('.settings-main').attributes('style')).toContain('display: none');
  });

  it('panneau_assistant_a_partir_de_md', async () => {
    setWidth(1280);
    mockServer(commonRoutes(['admin']));
    const wrapper = mount(SettingsView, { global: { stubs: { ContextChat: ContextChatStub } } });
    await flush();

    expect(wrapper.find('[role="tablist"]').exists()).toBe(false);
    const panel = wrapper.findComponent({ name: 'AssistantPanel' });
    expect(panel.exists()).toBe(true);
    expect(panel.findComponent({ name: 'ContextChat' }).exists()).toBe(true);
  });

  it('mise_en_page_mobile : navigation repliable, assistant en onglet plein écran', async () => {
    setWidth(360);
    mockServer(commonRoutes(['admin']));
    const wrapper = mount(SettingsView, { global: { stubs: { ContextChat: ContextChatStub } } });
    await flush();

    // Navigation de ConfigShell repliable sous md.
    expect(wrapper.find('[data-testid="nav-toggle"]').exists()).toBe(true);
    const tab = wrapper.findAll('[role="tab"]').find((b) => b.text() === 'Assistant');
    expect(tab).toBeDefined();
    await tab!.trigger('click');
    await flush();
    // Assistant en section plein contenu (et non la feuille fixe d'AssistantPanel).
    expect(wrapper.find('[data-layout="tab"]').exists()).toBe(true);
    expect(wrapper.findComponent({ name: 'ContextChat' }).exists()).toBe(true);
  });

  // Scenarios manquants de SettingsView.sdd (ajoutés 2026-12-11).
  it('secret_jamais_affiche : la clé d\'API n\'apparaît ni dans les écrans ni dans les messages', async () => {
    setWidth(1280);
    // Le fournisseur a une clé d'API définie : le VRAI serveur ne rend jamais la
    // valeur — la référence `VNL_SECRET_…` seulement. Garde anti-vacuité du même
    // calibre que `ContextChat.spec` (`aucun_secret_affiche`) : même si la valeur
    // fuit dans une réponse, elle n'atteint pas le DOM.
    const secret = 'sk-live-SECRET-42';
    mockServer(
      commonRoutes(['admin'], {
        'GET /api/v1/lymaille_providers': () =>
          json(
            paged([
              {
                id: 4,
                name: 'moteur',
                kind: 'openai',
                level: 'user',
                provider: {
                  name: 'moteur',
                  kind: 'openai',
                  address: 'https://api.example.test/v1',
                  auth: 'VNL_SECRET_MOTEUR',
                  level: 'user',
                  api_key: secret,
                },
                created_at: '2026-12-01T00:00:00Z',
              },
            ]),
          ),
      }),
    );
    const wrapper = mount(SettingsView, { global: { stubs: { ContextChat: ContextChatStub } } });
    await flush();

    // Garde anti-vacuité : l'assistant est rendu.
    expect(wrapper.findComponent({ name: 'ContextChat' }).exists()).toBe(true);

    // Écran « Fournisseurs » : la liste, puis le formulaire — `auth` est une
    // référence en clair, jamais une valeur de secret.
    await wrapper.get('[data-screen="res:lymaille_providers"]').trigger('click');
    await flush();
    await wrapper.get('[data-testid="edit"]').trigger('click');
    await flush();
    const auth = wrapper.get('#provider-auth');
    expect((auth.element as HTMLInputElement).value).toBe('VNL_SECRET_MOTEUR');
    // Aucun champ de valeur de secret (pas de `password`) dans la vue.
    expect(wrapper.findAll('input[type="password"]')).toHaveLength(0);
    // La clé n'atteint pas le DOM, même présente dans la réponse du serveur.
    expect(wrapper.html()).not.toContain(secret);
    expect(wrapper.text()).not.toContain(secret);
    wrapper.unmount();
  });

  it('erreur_de_l_agent : un tour qui échoue affiche un message lisible dans le chat, la vue reste utilisable', async () => {
    setWidth(1280);
    localStorage.clear();
    // Le VRAI ContextChat est monté : seul `fetch` est mocké, comme dans
    // `ContextChat.spec` (scenario `erreur_d_un_tour`). Le flux du tour tombe
    // en route : le tour échoue (fournisseur injoignable).
    let sessionCount = 0;
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
      const method = (init?.method ?? 'GET').toUpperCase();
      const url = typeof input === 'string' ? input : String(input);
      const path = url.split('?')[0];
      const routes = commonRoutes(['admin']);
      if (method === 'GET' && /^\/api\/v1\/lymaille\/conversations\/[^/]+\/events$/.test(path)) {
        throw new Error('fournisseur injoignable');
      }
      if (method === 'POST' && path === '/api/v1/lymaille/conversations') {
        sessionCount += 1;
        return json({ id: `sess-${sessionCount}`, kind: 'work', agent_id: '', context: 'G_settings' });
      }
      if (method === 'GET' && path === '/api/v1/lymaille/conversations') {
        return json({ items: [] });
      }
      if (method === 'POST' && /^\/api\/v1\/lymaille\/conversations\/[^/]+\/messages$/.test(path)) {
        return new Response(null, { status: 202 });
      }
      if (method === 'GET' && /^\/api\/v1\/lymaille\/conversations\/[^/]+\/history$/.test(path)) {
        return json({ events: [] });
      }
      const route = routes[`${method} ${path}`];
      if (route) return route();
      return new Response('<!doctype html><html></html>', { status: 200, headers: { 'Content-Type': 'text/html' } });
    });

    const wrapper = mount(SettingsView); // ContextChat réel (pas de stub).
    await flush();

    // Un tour : saisie puis envoi dans le chat.
    const textarea = wrapper.find('textarea');
    expect(textarea.exists(), 'le chat est prêt').toBe(true);
    await textarea.setValue('ajoute le serveur MCP grafana');
    await wrapper.find('form').trigger('submit');
    await flush();

    // Un message d'erreur lisible dans le chat…
    const erreur = wrapper.find('.chat-error');
    expect(erreur.exists()).toBe(true);
    expect(erreur.text()).toContain('fournisseur injoignable');
    // …et la vue reste utilisable : la navigation répond, la saisie du chat
    // reste disponible.
    await wrapper.get('[data-screen="res:lymaille_mcp_servers"]').trigger('click');
    await flush();
    expect(wrapper.text()).toContain('grafana');
    expect(wrapper.find('textarea').exists()).toBe(true);
    expect((wrapper.find('textarea').element as HTMLTextAreaElement).disabled).toBe(false);
    wrapper.unmount();
  });
});