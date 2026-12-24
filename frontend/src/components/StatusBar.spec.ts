import { createMemoryHistory, createRouter } from 'vue-router';
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import type { HealthReport, HealthState } from '@vanyline/protocol';
import StatusBar from './StatusBar.vue';
import AppBreadcrumb from './AppBreadcrumb.vue';
import { sandboxPhases } from '../composables/useSandboxState';

// Le flux d'états (`useSandboxState`) ouvre un WebSocket au montage : on le neutralise
// (promesse qui ne se résout jamais — ni ouverture, ni erreur, ni temporisation).
vi.mock('../api/sandboxStateWs', () => ({
  openSandboxStateWs: vi.fn(() => new Promise<WebSocket>(() => {})),
}));

interface Call {
  method: string;
  url: string;
}

let calls: Call[] = [];
let healthReply: HealthState | null = null;
/** Réponse de `GET /api/sandboxes/s1` ; `null` → 500 (lecture en échec). */
let sandboxReply: Record<string, unknown> | null = null;

/** Forme réelle d'une sandbox rendue par l'app (comme `GET /api/sandboxes/<nom>`). */
function sandboxJson(branch: string | null, phase: string): Record<string, unknown> {
  return {
    metadata: { name: 's1' },
    spec: { project: 'demo', branch },
    status: { phase },
  };
}

function mockHealthApi() {
  calls = [];
  vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
    const url = String(input);
    const method = (init?.method ?? 'GET').toUpperCase();
    calls.push({ method, url });
    if (method === 'GET' && url === '/api/sandboxes/s1') {
      const ok = sandboxReply !== null;
      return {
        ok,
        status: ok ? 200 : 500,
        headers: new Map([['content-type', 'application/json']]),
        json: () => Promise.resolve(ok ? sandboxReply : { error: 'non mocké' }),
      } as unknown as Response;
    }
    const ok = method === 'GET' && url === '/api/sandboxes/s1/code-health' && healthReply !== null;
    return {
      ok,
      status: ok ? 200 : 404,
      headers: new Map([['content-type', 'application/json']]),
      json: () => Promise.resolve(ok ? healthReply : { error: 'non mocké' }),
    } as unknown as Response;
  });
}

function healthState(overrides: Partial<HealthState>): HealthState {
  return {
    phase: 'fresh',
    report: {} as HealthReport,
    summary: { status: 'passed', coverage_percent: 82, files: [] },
    computed_at: 1,
    ...overrides,
  } as HealthState;
}

afterEach(() => {
  vi.restoreAllMocks();
  sandboxPhases.value = new Map();
});

describe('StatusBar', () => {
  function mountStatusBar(props: { extended?: boolean }): VueWrapper {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [{ path: '/', name: 'home', component: { template: '<div>Home</div>' } }],
    });
    return mount(StatusBar, { props, global: { plugins: [router] } });
  }

  it('affiche toujours le breadcrumb', () => {
    const wrapper = mountStatusBar({});
    expect(wrapper.findComponent(AppBreadcrumb).exists()).toBe(true);
  });

  it("n'affiche pas les infos étendues quand extended est absent", () => {
    const wrapper = mountStatusBar({});
    expect(wrapper.text()).not.toContain('feat/x');
    expect(wrapper.text()).not.toContain('strix-cluster');
    expect(wrapper.text()).not.toContain('UTF-8');
    expect(wrapper.find('[data-testid="branch"]').exists()).toBe(false);
    expect(wrapper.find('[data-testid="phase"]').exists()).toBe(false);
  });

  // Scenario « barre d'état sans valeur factice » (ide.sdd, retours UI 2026-12-24) :
  // branche et phase lues par `GET /api/sandboxes/<nom>` + `useSandboxState` ; ni
  // « strix-cluster », ni « UTF-8 », ni « main » en dur, ni le nom de la sandbox répété.
  describe('Scenario: barre d\'état sans valeur factice', () => {
    async function mountOnIde(): Promise<VueWrapper> {
      const router = createRouter({
        history: createMemoryHistory(),
        routes: [
          { path: '/', name: 'home', component: { template: '<div>Home</div>' } },
          {
            path: '/p/:projectName/s/:sandboxName',
            name: 'ide',
            component: { template: '<div>IDE</div>' },
          },
          {
            path: '/p/:projectName/s/:sandboxName/overview',
            name: 'sandbox-overview',
            component: { template: '<div>Overview</div>' },
          },
        ],
      });
      await router.push('/p/demo/s/s1');
      await router.isReady();
      const wrapper = mount(StatusBar, {
        props: { extended: true },
        global: { plugins: [router] },
      });
      await flushPromises();
      return wrapper;
    }

    beforeEach(() => {
      healthReply = healthState({});
      sandboxReply = sandboxJson('feat/x', 'Running');
      mockHealthApi();
    });

    it('affiche la branche lue et la phase avec une pastille, sans valeur en dur', async () => {
      const wrapper = await mountOnIde();

      expect(wrapper.text()).toContain('feat/x');
      expect(wrapper.get('[data-testid="branch"]').text()).toContain('feat/x');
      expect(wrapper.get('[data-testid="phase"]').text()).toContain('Running');
      // La pastille accompagne la phase.
      expect(wrapper.find('[data-testid="phase"] .phase-dot').exists()).toBe(true);
      expect(wrapper.text()).toContain('connecté');

      // Aucune valeur factice.
      expect(wrapper.text()).not.toContain('strix-cluster');
      expect(wrapper.text()).not.toContain('UTF-8');
      expect(wrapper.text()).not.toContain('⎇ main');
      // Le nom de la sandbox n'est répété après le fil d'Ariane qu'une seule fois.
      const occurrences = wrapper.text().match(/s1/g) ?? [];
      expect(occurrences).toHaveLength(1);

      // La branche vient de l'API de l'app, jamais d'un appel direct à la sandbox.
      expect(calls.some((c) => c.method === 'GET' && c.url === '/api/sandboxes/s1')).toBe(true);
      expect(calls.every((c) => c.url.startsWith('/api/'))).toBe(true);
    });

    it('le flux d\'états useSandboxState prime sur la valeur lue', async () => {
      // La lecture rend `Running` ; le flux d'états dit `Pending`.
      sandboxPhases.value = new Map([['s1', 'Pending']]);
      const wrapper = await mountOnIde();

      expect(wrapper.get('[data-testid="phase"]').text()).toContain('Pending');
      expect(wrapper.text()).not.toContain('Running');
      // Une phase autre que `Running` ne se présente jamais comme connectée.
      expect(wrapper.text()).not.toContain('connecté');
    });

    it('une phase autre que Running ne se présente jamais comme connectée', async () => {
      sandboxReply = sandboxJson('feat/x', 'Pending');
      const wrapper = await mountOnIde();

      expect(wrapper.get('[data-testid="phase"]').text()).toContain('Pending');
      expect(wrapper.text()).not.toContain('connecté');
    });

    it('lecture en échec : l\'élément de branche est absent', async () => {
      sandboxReply = null;
      const wrapper = await mountOnIde();

      expect(wrapper.find('[data-testid="branch"]').exists()).toBe(false);
      expect(wrapper.text()).not.toContain('feat/x');
      // La coquille et la santé restent affichées.
      expect(wrapper.find('[data-testid="health-indicator"]').exists()).toBe(true);
      expect(wrapper.findComponent(AppBreadcrumb).exists()).toBe(true);
    });
  });

  describe('indicateur de santé (route IDE)', () => {
    async function mountOnIde(): Promise<{ wrapper: VueWrapper; router: ReturnType<typeof createRouter> }> {
      const router = createRouter({
        history: createMemoryHistory(),
        routes: [
          { path: '/', name: 'home', component: { template: '<div>Home</div>' } },
          { path: '/p/:projectName/s/:sandboxName', name: 'ide', component: { template: '<div>IDE</div>' } },
          {
            path: '/p/:projectName/s/:sandboxName/overview',
            name: 'sandbox-overview',
            component: { template: '<div>Overview</div>' },
          },
        ],
      });
      await router.push('/p/demo/s/s1');
      await router.isReady();
      const wrapper = mount(StatusBar, { props: { extended: true }, global: { plugins: [router] } });
      await flushPromises();
      return { wrapper, router };
    }

    beforeEach(() => {
      healthReply = null;
      sandboxReply = sandboxJson('feat/x', 'Running');
      mockHealthApi();
    });

    it('indicateur_de_sante : « échec », « 61 % » et l\'indicateur « calcul en cours »', async () => {
      healthReply = healthState({
        phase: 'computing',
        summary: { status: 'failed', coverage_percent: 61, files: [] },
      });
      const { wrapper } = await mountOnIde();

      expect(wrapper.text()).toContain('échec');
      expect(wrapper.text()).toContain('61 %');
      expect(wrapper.text()).toContain('calcul en cours');
      expect(calls.some((c) => c.url === '/api/sandboxes/s1/code-health')).toBe(true);
      expect(calls.every((c) => c.url.startsWith('/api/'))).toBe(true);
    });

    it('clic_sur_l_indicateur : le détail de santé s\'ouvre', async () => {
      healthReply = healthState({
        phase: 'computing',
        summary: { status: 'failed', coverage_percent: 61, files: [] },
      });
      const { wrapper, router } = await mountOnIde();

      const indicator = wrapper.find('[data-testid="health-indicator"]');
      expect(indicator.exists()).toBe(true);
      await indicator.trigger('click');
      await flushPromises();

      expect(router.currentRoute.value.name).toBe('sandbox-overview');
      expect(router.currentRoute.value.path).toBe('/p/demo/s/s1/overview');
    });
  });

  // Scenario « barre d'état lisible » (ide.sdd, retours UI 2026-12-24) : sur le fond
  // `--accent`, tous les textes (liens du fil d'Ariane, séparateurs, santé, « à jour »)
  // utilisent la couleur de texte de la barre ; l'état de santé se distingue par le texte
  // et un symbole, jamais par du vert ou de l'orange posé sur le bleu.
  describe('Scenario: barre d\'état lisible', () => {
    async function mountOnIde(): Promise<VueWrapper> {
      const router = createRouter({
        history: createMemoryHistory(),
        routes: [
          { path: '/', name: 'home', component: { template: '<div>Home</div>' } },
          { path: '/p/:projectName/s/:sandboxName', name: 'ide', component: { template: '<div>IDE</div>' } },
          {
            path: '/p/:projectName/s/:sandboxName/overview',
            name: 'sandbox-overview',
            component: { template: '<div>Overview</div>' },
          },
        ],
      });
      await router.push('/p/demo/s/s1');
      await router.isReady();
      const wrapper = mount(StatusBar, {
        props: { extended: true },
        global: { plugins: [router] },
      });
      await flushPromises();
      return wrapper;
    }

    beforeEach(() => {
      healthReply = healthState({
        phase: 'fresh',
        summary: { status: 'passed', coverage_percent: 82, files: [] },
      });
      sandboxReply = sandboxJson('feat/x', 'Running');
      mockHealthApi();
    });

    it('l\'état de santé se distingue par le texte et un symbole, sans classe de couleur', async () => {
      const wrapper = await mountOnIde();
      const indicator = wrapper.get('[data-testid="health-indicator"]');

      // Texte + symbole pour chaque état.
      expect(indicator.text()).toContain('réussi');
      expect(indicator.text()).toContain('à jour');
      expect(indicator.text()).toMatch(/[✓✗⚠…–]/);

      // Aucun jeton de couleur posé sur le bleu : plus de classes porteuses de
      // vert/orange/rouge (les couleurs vertes et orangées du thème).
      const colored = indicator.findAll(
        '[class*="busy"], [class*="warn"], [class*="ok"], [class*="err"]',
      );
      expect(colored.map((c) => c.attributes('class'))).toEqual([]);
    });

    it('le fil d\'Ariane rendu dans la barre hérite de sa couleur de texte', async () => {
      const wrapper = await mountOnIde();

      // Le fil d'Ariane est marqué « dans la barre d'état » : ses liens, séparateurs
      // et segments courants reprennent la couleur de texte de la barre (pas de jetons
      // `--muted` / `--border` / `--text` posés par-dessus le fond `--accent`).
      expect(wrapper.findComponent(AppBreadcrumb).props('inStatusBar')).toBe(true);
      expect(wrapper.find('.breadcrumb--in-bar').exists()).toBe(true);
    });

    it('garde source — aucun vert, orange ni rouge de santé dans StatusBar.vue', () => {
      const source = readFileSync(
        join(dirname(fileURLToPath(import.meta.url)), 'StatusBar.vue'),
        'utf8',
      );
      expect(source).not.toContain('var(--ok)');
      expect(source).not.toContain('var(--warn)');
      expect(source).not.toContain('var(--err)');
    });

    it('garde source — les textes du fil d\'Ariane dans la barre utilisent la couleur de texte de la barre', () => {
      const source = readFileSync(
        join(dirname(fileURLToPath(import.meta.url)), 'AppBreadcrumb.vue'),
        'utf8',
      );
      // La variante « dans la barre » existe et ne pose aucune couleur de jeton :
      // elle hérite (`inherit`) de la couleur de texte de la barre d'état.
      expect(source).toContain('.breadcrumb--in-bar');
      const inBar = source.slice(source.indexOf('.breadcrumb--in-bar'));
      expect(inBar).toMatch(/color:\s*inherit/);
      expect(inBar.slice(0, inBar.indexOf('}') + 1)).not.toMatch(/var\(--(muted|border|text|ok|warn|err)\)/);
    });
  });
});
