import { defineComponent, h } from 'vue';
import { mount, type VueWrapper } from '@vue/test-utils';
import { createMemoryHistory, createRouter } from 'vue-router';
import { createAttachments } from '@vanyline/ui';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { CheckStatus, HealthReport, HealthState, HealthSummary } from '@vanyline/protocol';
import CodeHealthWidget from './CodeHealthWidget.vue';
import { provideDashboardData, type DashboardContext } from '../useDashboardData';

// Scenarios de CodeHealthWidget.sdd (triage en trois onglets, maquette 2026-12-24).
// Le widget lit la santé via `useDashboardData` (relais de l'app
// `GET /api/sandboxes/{name}/code-health`) ; « Recalculer » poste le refresh puis relit la
// clé. Statut et pourcentages viennent de l'API, jamais d'un calcul client. Le détail de
// l'entrée diagnostic choisie (« choisir un diagnostic », « ouvrir dans l'IDE ») est testé
// en fin de fichier : il montre l'issue et la sortie de SA vérification, copie `chemin:ligne`
// et mène à l'IDE de la sandbox (route nommée `ide`, requête `file` et `line`).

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

/** Routeur mémoire de test : la route `ide` (l'IDE de la sandbox, `/p/:projectName/s/:sandboxName`)
 *  pour vérifier la navigation de « Ouvrir dans l'IDE » (Scenario `ouvrir dans l'IDE`). */
function createTestRouter() {
  return createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/', component: { template: '<div/>' } },
      { path: '/p/:projectName/s/:sandboxName', name: 'ide', component: { template: '<div/>' } },
      { path: '/:pathMatch(.*)*', component: { template: '<div/>' } },
    ],
  });
}

/** Monte le widget sous un hôte qui fournit les données du tableau (racine d'écran).
 *  Le contexte est transmis en props, comme le fait `WidgetFrame` (câblage). Un routeur
 *  mémoire est installé (le widget en a besoin pour « Ouvrir dans l'IDE »). */
function mountWidgetWithRouter(context: DashboardContext = {}) {
  const router = createTestRouter();
  const Host = defineComponent({
    setup() {
      provideDashboardData(context);
      return () => h(CodeHealthWidget, { config: {}, project: context.project, sandbox: context.sandbox });
    },
  });
  return { wrapper: mount(Host, { global: { plugins: [router] } }), router };
}

function mountWidget(context: DashboardContext = {}): VueWrapper {
  return mountWidgetWithRouter(context).wrapper;
}

/** Ouvre un onglet du triage (`role="tab"`). */
async function openTab(wrapper: VueWrapper, tab: 'diagnostics' | 'checks' | 'coverage'): Promise<void> {
  await wrapper.get(`[data-test="tab-${tab}"]`).trigger('click');
}

type Check = HealthReport['checks'][number];

function check(id: string, status: CheckStatus): Check {
  return { id, kind: 'lint', status, exit_code: status === 'passed' ? 0 : 1, duration_ms: 10, output_tail: '' };
}

function issue(overrides: Partial<HealthReport['issues'][number]>): HealthReport['issues'][number] {
  return {
    check_id: 'clippy',
    path: 'src/a.rs',
    line: 1,
    column: 1,
    severity: 'error',
    code: null,
    message: 'x',
    ...overrides,
  };
}

function healthState(
  phase: HealthState['phase'],
  status: CheckStatus,
  checks: Check[],
  unchecked: string[] = [],
): HealthState & { report: HealthReport; summary: HealthSummary } {
  return {
    phase,
    report: {
      revision: 'a1b2c3d',
      checks,
      coverage: { files: [] },
      issues: [],
      new_code: null,
      unchecked_languages: unchecked,
    },
    summary: { status, coverage_percent: 82, files: [] },
    computed_at: Date.parse('2026-12-11T10:00:00Z'),
    stale_since: null,
    base: null,
  };
}

/** Rapport avec « Recalculer » fonctionnel (POST refresh 204 + relecture de la clé). */
function setupFetchWithRefresh(states: (HealthState & { report: HealthReport; summary: HealthSummary })[]) {
  let lectures = 0;
  setupFetch((method, url) => {
    if (method === 'GET' && url === '/api/sandboxes/sb1/code-health') {
      const etat = states[Math.min(lectures, states.length - 1)]!;
      lectures += 1;
      return json(etat);
    }
    if (method === 'POST' && url === '/api/sandboxes/sb1/code-health/refresh') {
      return new Response(null, { status: 204 });
    }
    return undefined;
  });
}

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
  setViewportWidth(1024);
  delete (globalThis.navigator as { clipboard?: unknown }).clipboard;
});

describe('CodeHealthWidget', () => {
  it('Scenario: santé complète — statut passed, 82 %, trois lignes, heure du calcul', async () => {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1/code-health'
        ? json(healthState('fresh', 'passed', [check('clippy', 'passed'), check('test', 'passed'), check('fmt', 'passed')]))
        : undefined,
    );

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();

    // Statut tel que rendu par l'API, en tête (toujours visible).
    expect(wrapper.get('[data-test="health-status"]').text()).toContain('Réussi');
    // L'heure du calcul est visible.
    const computed = wrapper.get('[data-test="health-computed"]');
    expect(computed.text()).not.toContain('—');
    expect(computed.text()).toContain('2026');
    // Pastille : le nombre de vérifications.
    expect(wrapper.get('[data-test="pill-checks"]').text()).toContain('3');

    // 82 % : dans l'onglet « Couverture ».
    await openTab(wrapper, 'coverage');
    expect(wrapper.get('[data-test="health-coverage"]').text()).toContain('82');

    // Trois lignes : dans l'onglet « Vérifications ».
    await openTab(wrapper, 'checks');
    expect(wrapper.findAll('[data-test="health-check"]')).toHaveLength(3);
    wrapper.unmount();
  });

  it('pastilles : erreurs, avertissements, couverture, nombre de vérifications', async () => {
    const etat = healthState('fresh', 'failed', [
      check('clippy', 'failed'),
      check('fmt', 'failed'),
      check('test', 'passed'),
    ]);
    etat.report.issues = [
      issue({ check_id: 'clippy', severity: 'error', message: 'une' }),
      issue({ check_id: 'fmt', severity: 'error', message: 'deux' }),
      issue({ check_id: 'test', severity: 'warning', message: 'trois' }),
    ];
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1/code-health' ? json(etat) : undefined,
    );

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();

    expect(wrapper.get('[data-test="pill-errors"]').text()).toContain('2 erreurs');
    expect(wrapper.get('[data-test="pill-warnings"]').text()).toContain('1 avertissement');
    expect(wrapper.get('[data-test="pill-coverage"]').text()).toContain('82');
    expect(wrapper.get('[data-test="pill-checks"]').text()).toContain('3 vérifications');
    wrapper.unmount();
  });

  it('Scenario: pastilles vertes à zéro, chacune pour son compte', async () => {
    const etat = healthState('fresh', 'failed', [check('clippy', 'failed')]);
    etat.report.issues = [issue({ check_id: 'clippy', severity: 'warning', message: 'une' })];
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1/code-health' ? json(etat) : undefined,
    );

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();

    expect(wrapper.get('[data-test="pill-errors"]').classes()).toContain('hw-pill--ok');
    expect(wrapper.get('[data-test="pill-errors"]').classes()).not.toContain('hw-pill--err');
    expect(wrapper.get('[data-test="pill-warnings"]').classes()).toContain('hw-pill--warn');
    expect(wrapper.get('[data-test="pill-warnings"]').classes()).not.toContain('hw-pill--ok');
    wrapper.unmount();
  });

  it('Scenario: pastilles à zéro sans vert quand une mesure manque', async () => {
    for (const etat of [
      healthState('fresh', 'failed', [check('clippy', 'errored')]),
      healthState('fresh', 'passed', [check('fmt', 'passed')], ['go']),
    ]) {
      setupFetch((method, url) =>
        method === 'GET' && url === '/api/sandboxes/sb1/code-health' ? json(etat) : undefined,
      );
      const wrapper = mountWidget({ sandbox: 'sb1' });
      await settle();

      for (const id of ['pill-errors', 'pill-warnings']) {
        const classes = wrapper.get(`[data-test="${id}"]`).classes();
        expect(classes).not.toContain('hw-pill--ok');
        expect(classes).not.toContain('hw-pill--err');
        expect(classes).not.toContain('hw-pill--warn');
      }
      wrapper.unmount();
    }
  });

  it('Scenario: rapport périmé — signalé comme périmé, jamais comme à jour', async () => {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1/code-health'
        ? json(healthState('stale', 'passed', [check('clippy', 'passed')]))
        : undefined,
    );

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();

    expect(wrapper.get('[data-test="health-freshness"]').text()).toContain('Périmé');
    // Jamais présenté comme à jour.
    expect(wrapper.text()).not.toContain('À jour');
    wrapper.unmount();
  });

  it('Scenario: vérification en erreur — deux avertissements, aucun vert trompeur', async () => {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1/code-health'
        ? json(healthState('fresh', 'errored', [check('clippy', 'errored'), check('test', 'passed')], ['python']))
        : undefined,
    );

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();

    // La vérification en erreur ET le langage non vérifié : deux avertissements, en tête.
    const avertissements = wrapper.findAll('[data-test="health-warning"]');
    expect(avertissements).toHaveLength(2);
    expect(wrapper.text()).toContain('python');
    // Aucun vert trompeur : le statut global n'est pas présenté comme réussi.
    expect(wrapper.get('[data-test="health-status"]').text()).not.toContain('Réussi');
    wrapper.unmount();
  });

  it('Scenario: recherche et filtres — chemin puis sévérité ; le compteur garde le total ; vide : message', async () => {
    const etat = healthState('fresh', 'failed', [
      check('clippy', 'failed'),
      check('fmt', 'failed'),
      check('test', 'passed'),
    ]);
    etat.report.issues = [
      issue({ check_id: 'clippy', path: 'src/a.rs', line: 1, column: 2, severity: 'error', code: 'E0308', message: 'première' }),
      issue({ check_id: 'clippy', path: 'src/a.rs', line: 9, column: 1, severity: 'warning', message: 'seconde' }),
      issue({ check_id: 'fmt', path: 'src/b.rs', line: 3, column: 1, severity: 'error', message: 'troisième' }),
      issue({ check_id: 'test', path: 'src/c.rs', line: 4, column: 1, severity: 'warning', message: 'quatrième' }),
    ];
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1/code-health' ? json(etat) : undefined,
    );

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();

    // Quatre issues sur trois vérifications : l'onglet porte le total.
    expect(wrapper.get('[data-test="tab-diagnostics"]').text()).toContain('Diagnostics (4)');
    expect(wrapper.findAll('[data-test="diagnostic-entry"]')).toHaveLength(4);

    // Un fragment de chemin (insensible à la casse) : les deux issues de src/a.rs.
    await wrapper.get('[data-test="diagnostic-search"]').setValue('A.RS');
    expect(wrapper.findAll('[data-test="diagnostic-entry"]')).toHaveLength(2);

    // Puis la sévérité « erreur » : seule l'issue qui satisfait les DEUX critères reste.
    await wrapper.get('[data-test="filter-severity"]').setValue('error');
    const restantes = wrapper.findAll('[data-test="diagnostic-entry"]');
    expect(restantes).toHaveLength(1);
    expect(restantes[0]!.text()).toContain('src/a.rs');
    expect(restantes[0]!.text()).toContain('E0308');
    // Le compteur de l'onglet garde le TOTAL, pas la liste filtrée.
    expect(wrapper.get('[data-test="tab-diagnostics"]').text()).toContain('Diagnostics (4)');

    // Un critère sans résultat : le message de liste vide.
    await wrapper.get('[data-test="diagnostic-search"]').setValue('zzz');
    expect(wrapper.findAll('[data-test="diagnostic-entry"]')).toHaveLength(0);
    expect(wrapper.get('[data-test="diagnostic-empty"]').text()).toBe('Aucun diagnostic ne correspond.');
    wrapper.unmount();
  });

  it('Scenario: échec sans diagnostic — la liste porte une entrée pour la vérification en échec', async () => {
    const etat = healthState('fresh', 'failed', [
      { id: 'coverage', kind: 'coverage', status: 'failed', exit_code: 2, duration_ms: 850, output_tail: 'lcov: introuvable' },
    ]);
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1/code-health' ? json(etat) : undefined,
    );

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();

    // Onglet « Diagnostics » ouvert par défaut : la liste n'est pas vide, elle porte une
    // entrée pour la vérification `failed` SANS issue (identifiant, statut).
    const entrees = wrapper.findAll('[data-test="diagnostic-entry"]');
    expect(entrees).toHaveLength(1);
    expect(entrees[0]!.text()).toContain('coverage');
    expect(entrees[0]!.text()).toContain('Échec');
    wrapper.unmount();
  });

  it('Scenario: premier calcul — report nul : « premier calcul en cours », aucune couverture ni statut', async () => {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1/code-health'
        ? json({ phase: 'computing', report: null, summary: null, computed_at: null })
        : undefined,
    );

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();

    // Le premier calcul est signalé comme tel.
    expect(wrapper.get('[data-test="health-loading"]').text()).toContain('Premier calcul en cours');
    // Aucune couverture ni statut : rien ne peut être affirmé avant le premier rapport.
    expect(wrapper.find('[data-test="health-status"]').exists()).toBe(false);
    expect(wrapper.find('[data-test="health-coverage"]').exists()).toBe(false);
    expect(wrapper.findAll('[data-test="health-check"]')).toHaveLength(0);
    wrapper.unmount();
  });

  it('Scenario: erreur de sondage — le dernier rapport avec la mention « possiblement périmé » et le message', async () => {
    let enEchec = false;
    setupFetch((method, url) => {
      if (method !== 'GET' || url !== '/api/sandboxes/sb1/code-health') return undefined;
      return enEchec
        ? json({ error: 'boom' }, 500)
        : json(
            healthState('fresh', 'passed', [
              check('clippy', 'passed'),
              check('test', 'passed'),
              check('fmt', 'passed'),
            ]),
          );
    });

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();
    await openTab(wrapper, 'checks');
    expect(wrapper.findAll('[data-test="health-check"]')).toHaveLength(3);
    expect(wrapper.get('[data-test="health-freshness"]').text()).toContain('À jour');
    expect(wrapper.find('[data-test="health-poll-error"]').exists()).toBe(false);

    // Le sondage suivant échoue : relecture forcée au retour de visibilité.
    enEchec = true;
    document.dispatchEvent(new Event('visibilitychange'));
    await settle();
    await settle();

    // Le dernier rapport reste affiché, mais plus comme à jour.
    expect(wrapper.findAll('[data-test="health-check"]')).toHaveLength(3);
    const banniere = wrapper.get('[data-test="health-poll-error"]');
    expect(banniere.text()).toContain('possiblement périmées');
    // Le message de l'erreur est visible.
    expect(banniere.text()).toContain('boom');
    expect(wrapper.get('[data-test="health-freshness"]').text()).not.toContain('À jour');
    wrapper.unmount();
  });

  it('Scenario: échec compté — « 1 vérification à corriger », jamais « Tout est vert »', async () => {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1/code-health'
        ? json(healthState('fresh', 'failed', [check('clippy', 'failed'), check('test', 'passed')]))
        : undefined,
    );

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();

    const synthese = wrapper.get('[data-test="health-synthesis"]');
    expect(synthese.text()).toContain('1 vérification à corriger');
    expect(wrapper.text()).not.toContain('Tout est vert');
    wrapper.unmount();
  });

  it('Scenario: mesure manquante — couverture non mesurée : aucun « 0 % », la mesure est dite absente', async () => {
    const etat = healthState('fresh', 'passed', [check('clippy', 'passed')]);
    etat.report.coverage = { files: [] };
    etat.summary.coverage_percent = null;
    etat.summary.files = [];
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1/code-health' ? json(etat) : undefined,
    );

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();

    // Jamais un « 0 % » qui passerait une mesure absente pour une mesure nulle — ni dans
    // l'onglet, ni dans les pastilles.
    expect(wrapper.text()).not.toContain('0 %');

    // Dans l'onglet « Couverture » : un avertissement, PAS de bouton ni de chevron (rien
    // à montrer), jamais « 0 % ».
    await openTab(wrapper, 'coverage');
    const bloc = wrapper.get('[data-test="health-coverage"]');
    expect(bloc.text()).toContain('non mesurée');
    expect(bloc.classes()).toContain('hw-coverage--warn');
    expect(bloc.find('button').exists()).toBe(false);
    expect(bloc.text()).not.toContain('▸');
    expect(bloc.text()).not.toContain('▾');
    expect(wrapper.findAll('[data-test="file-coverage"]')).toHaveLength(0);
    // La pastille couverture ne dit pas une mesure nulle.
    expect(wrapper.get('[data-test="pill-coverage"]').text()).not.toContain('0 %');
    wrapper.unmount();
  });

  it('Scenario: chemins longs à 360 px — chemin tronqué au milieu, sans défilement horizontal', async () => {
    setViewportWidth(360);
    const etat = healthState('fresh', 'failed', [check('clippy', 'failed')]);
    const long = 'very/long/nested/directory/structure/that/goes/on/and/on/file.rs';
    etat.report.issues = [issue({ path: long, line: 4, severity: 'warning', message: 'message' })];
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1/code-health' ? json(etat) : undefined,
    );

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();

    // Onglet « Diagnostics » ouvert par défaut ; aucun tableau : les issues restent des listes.
    expect(wrapper.find('table').exists()).toBe(false);
    // Le chemin très long est tronqué au milieu, le nom de fichier reste visible.
    const chemin = wrapper.get('[data-test="issue-path"]');
    expect(chemin.text()).toContain('file.rs');
    expect(chemin.text().length).toBeLessThan(long.length);
    // Le chemin complet reste accessible (infobulle).
    expect(chemin.attributes('title')).toBe(long);
    wrapper.unmount();
  });

  it('Scenario: couverture par fichier — aucun fichier dans le DOM tant que l\'onglet n\'est pas ouvert ; ouvert : pourcentage global et liste', async () => {
    const etat = healthState('fresh', 'passed', [check('coverage', 'passed')]);
    etat.summary.coverage_percent = 89.1;
    etat.summary.files = [
      { path: 'src/lib.rs', percent: 91.5 },
      { path: 'src/main.rs', percent: 40 },
    ];
    etat.report.coverage = {
      files: [
        {
          path: 'src/lib.rs',
          lines_found: 200,
          lines_hit: 183,
          uncovered: [
            { start: 10, end: 20 },
            { start: 30, end: 35 },
          ],
        },
        {
          path: 'src/main.rs',
          lines_found: 100,
          lines_hit: 60,
          uncovered: [
            { start: 1, end: 2 },
            { start: 5, end: 6 },
            { start: 9, end: 10 },
            { start: 12, end: 13 },
          ],
        },
      ],
    };
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1/code-health' ? json(etat) : undefined,
    );

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();

    // Onglet « Diagnostics » ouvert par défaut : aucun fichier dans le DOM.
    expect(wrapper.findAll('[data-test="file-coverage"]')).toHaveLength(0);
    expect(wrapper.find('[data-test="panel-coverage"]').exists()).toBe(false);

    // Onglet « Couverture » : le pourcentage global et la liste des fichiers avec leur
    // pourcentage et « non couvert : lignes ».
    await openTab(wrapper, 'coverage');
    expect(wrapper.find('[data-test="panel-coverage"]').exists()).toBe(true);
    expect(wrapper.get('[data-test="health-coverage"]').text()).toContain('89.1');
    const fichiers = wrapper.findAll('[data-test="file-coverage"]');
    expect(fichiers).toHaveLength(2);
    // Pourcentage tel que rendu par l'API, chemins tronqués au milieu.
    expect(fichiers[0]!.text()).toContain('src/lib.rs');
    expect(fichiers[0]!.text()).toContain('91.5');
    expect(fichiers[1]!.text()).toContain('src/main.rs');
    expect(fichiers[1]!.text()).toContain('40');
    // Lignes non couvertes (comme l'ancienne carte Santé) ; plus de trois plages : tronquées.
    expect(fichiers[0]!.text()).toContain('non couvert : 10–20, 30–35');
    expect(fichiers[1]!.text()).toContain('non couvert : 1–2, 5–6, 9–10…');
    wrapper.unmount();
  });

  it('Scenario: code neuf — la section « Code neuf (base main) » avec ses mesures', async () => {
    const etat = healthState('fresh', 'passed', [check('clippy', 'passed')]);
    etat.report.new_code = {
      base: 'main',
      coverage: { files: [] },
      issues: [
        issue({ check_id: 'clippy', path: 'src/lib.rs', line: 3, severity: 'warning', message: 'première' }),
        issue({ check_id: 'fmt', path: 'src/main.rs', line: 8, severity: 'error', message: 'seconde' }),
      ],
    };
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1/code-health' ? json(etat) : undefined,
    );

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();

    // La section « Code neuf » vit dans l'onglet « Couverture ».
    expect(wrapper.find('[data-test="new-code"]').exists()).toBe(false);
    await openTab(wrapper, 'coverage');
    const section = wrapper.get('[data-test="new-code"]');
    expect(section.text()).toContain('Code neuf (base main)');
    expect(section.text()).toContain('2 issue(s)');
    wrapper.unmount();
  });

  it('Scenario: issues de même chemin et ligne — les deux sont rendues, sans clé dupliquée', async () => {
    vi.useFakeTimers();
    const warns: unknown[][] = [];
    vi.spyOn(console, 'warn').mockImplementation((...args: unknown[]) => {
      warns.push(args);
    });
    const etat = healthState('fresh', 'failed', [check('clippy', 'failed')]);
    // Deux issues au MÊME chemin et à la MÊME ligne, plus une troisième (réordonnée au
    // sondage suivant : le diff des clés atteignent les doublons).
    etat.report.issues = [
      issue({ path: 'src/lib.rs', line: 3, message: 'première' }),
      issue({ path: 'src/lib.rs', line: 3, message: 'seconde' }),
      issue({ path: 'src/other.rs', line: 9, message: 'tierce' }),
    ];
    let sondage = 0;
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/sandboxes/sb1/code-health') {
        sondage += 1;
        if (sondage === 1) return json(etat);
        return json({
          ...etat,
          report: {
            ...etat.report,
            issues: [
              issue({ path: 'src/other.rs', line: 9, message: 'tierce' }),
              issue({ path: 'src/lib.rs', line: 3, message: 'première' }),
              issue({ path: 'src/lib.rs', line: 3, message: 'seconde' }),
            ],
          },
        });
      }
      return undefined;
    });

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await vi.advanceTimersByTimeAsync(0);

    expect(wrapper.findAll('[data-test="diagnostic-entry"]')).toHaveLength(3);
    expect(wrapper.text()).toContain('première');
    expect(wrapper.text()).toContain('seconde');

    // Sondage : la liste est réordonnée et refondue — aucune clé dupliquée ne doit alerter.
    await vi.advanceTimersByTimeAsync(30_000);
    const doublons = warns.filter((args) => String(args[0]).includes('Duplicate keys'));
    expect(doublons, 'aucune clé dupliquée').toHaveLength(0);
    expect(wrapper.findAll('[data-test="diagnostic-entry"]')).toHaveLength(3);
    expect(wrapper.text()).toContain('première');
    expect(wrapper.text()).toContain('seconde');
    wrapper.unmount();
    vi.useRealTimers();
  });

  it('« Recalculer » poste le refresh puis relit la santé', async () => {
    let lectures = 0;
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/sandboxes/sb1/code-health') {
        lectures += 1;
        return json(healthState('fresh', 'passed', [check('clippy', 'passed')]));
      }
      if (method === 'POST' && url === '/api/sandboxes/sb1/code-health/refresh') {
        return new Response(null, { status: 204 });
      }
      return undefined;
    });

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();
    expect(lectures).toBe(1);

    await wrapper.get('[data-test="health-refresh"]').trigger('click');
    await settle();

    expect(lectures).toBe(2);
    wrapper.unmount();
  });

  it("l'onglet, la recherche et les filtres survivent à un recalcul", async () => {
    const etat = healthState('fresh', 'failed', [check('clippy', 'failed'), check('fmt', 'failed')]);
    etat.report.issues = [
      issue({ check_id: 'clippy', path: 'src/a.rs', severity: 'error', message: 'gardée' }),
      issue({ check_id: 'fmt', path: 'src/b.rs', severity: 'warning', message: 'filtrée' }),
    ];
    setupFetchWithRefresh([etat, etat]);

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();

    await wrapper.get('[data-test="diagnostic-search"]').setValue('src/a');
    await wrapper.get('[data-test="filter-severity"]').setValue('error');
    expect(wrapper.findAll('[data-test="diagnostic-entry"]')).toHaveLength(1);

    // « Recalculer » : POST refresh puis relecture — recherche et filtres sont conservés.
    await wrapper.get('[data-test="health-refresh"]').trigger('click');
    await settle();
    expect((wrapper.get('[data-test="diagnostic-search"]').element as HTMLInputElement).value).toBe('src/a');
    expect((wrapper.get('[data-test="filter-severity"]').element as HTMLSelectElement).value).toBe('error');
    expect(wrapper.findAll('[data-test="diagnostic-entry"]')).toHaveLength(1);

    // L'onglet actif survit lui aussi au recalcul.
    await openTab(wrapper, 'coverage');
    expect(wrapper.get('[data-test="tab-coverage"]').attributes('aria-selected')).toBe('true');
    await wrapper.get('[data-test="health-refresh"]').trigger('click');
    await settle();
    expect(wrapper.get('[data-test="tab-coverage"]').attributes('aria-selected')).toBe('true');
    expect(wrapper.find('[data-test="panel-coverage"]').exists()).toBe(true);
    wrapper.unmount();
  });

  // --- Détail d'une vérification (CodeHealthWidget.sdd, « Détail d'une vérification ») --

  it('Scenario: detail_d_une_verification — déplier montre faits, issues et sortie (aria-expanded vrai) ; replier masque', async () => {
    const etat = healthState('fresh', 'failed', [
      {
        id: 'ts-check:frontend',
        kind: 'lint',
        status: 'failed',
        exit_code: 127,
        duration_ms: 747,
        output_tail: 'vue-tsc: not found',
      },
      check('clippy', 'passed'),
    ]);
    etat.report.issues = [
      issue({
        check_id: 'ts-check:frontend',
        path: 'src/a.ts',
        line: 12,
        column: 5,
        code: 'TS2322',
        message: "Type 'string' is not assignable to type 'number'.",
      }),
      issue({ check_id: 'ts-check:frontend', path: 'src/b.ts', line: 3, column: 1, severity: 'warning', message: 'Unused variable.' }),
      issue({ check_id: 'clippy', path: 'src/lib.rs', line: 1, message: "issue d'un autre check" }),
    ];
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1/code-health' ? json(etat) : undefined,
    );

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();
    await openTab(wrapper, 'checks');

    const ligne = wrapper.get('[data-check-id="ts-check:frontend"]');
    const bouton = ligne.get('[data-test="health-check-row"]');
    expect(bouton.attributes('type')).toBe('button');
    expect(bouton.attributes('aria-expanded')).toBe('false');
    expect(ligne.find('[data-test="check-detail"]').exists()).toBe(false);

    await bouton.trigger('click');

    expect(bouton.attributes('aria-expanded')).toBe('true');
    const detail = ligne.get('[data-test="check-detail"]');
    // (1) Les faits : statut, code de sortie, durée.
    expect(detail.text()).toContain('Statut : échec');
    expect(detail.text()).toContain('127');
    expect(detail.text()).toContain('747 ms');
    // (2) Les deux issues de CETTE vérification — pas celles d'un autre check.
    expect(detail.text()).toContain('src/a.ts:12:5');
    expect(detail.text()).toContain('TS2322');
    expect(detail.text()).toContain("Type 'string' is not assignable to type 'number'.");
    expect(detail.text()).toContain('src/b.ts:3:1');
    expect(detail.text()).toContain('Unused variable.');
    expect(detail.text()).toContain('avertissement');
    expect(detail.text()).not.toContain("issue d'un autre check");
    // (3) La sortie de la commande.
    expect(detail.text()).toContain('vue-tsc: not found');

    // Replier : le détail est masqué.
    await bouton.trigger('click');
    expect(bouton.attributes('aria-expanded')).toBe('false');
    expect(ligne.find('[data-test="check-detail"]').exists()).toBe(false);
    wrapper.unmount();
  });

  it('plusieurs détails peuvent être ouverts ensemble', async () => {
    const etat = healthState('fresh', 'failed', [
      { id: 'clippy', kind: 'lint', status: 'failed', exit_code: 1, duration_ms: 1200, output_tail: 'clippy : erreur' },
      { id: 'test', kind: 'tests', status: 'failed', exit_code: 2, duration_ms: 300, output_tail: 'test : échec' },
    ]);
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1/code-health' ? json(etat) : undefined,
    );

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();
    await openTab(wrapper, 'checks');

    const lignes = wrapper.findAll('[data-test="health-check"]');
    await lignes[0]!.get('[data-test="health-check-row"]').trigger('click');
    await lignes[1]!.get('[data-test="health-check-row"]').trigger('click');

    expect(lignes[0]!.get('[data-test="health-check-row"]').attributes('aria-expanded')).toBe('true');
    expect(lignes[1]!.get('[data-test="health-check-row"]').attributes('aria-expanded')).toBe('true');
    expect(wrapper.findAll('[data-test="check-detail"]')).toHaveLength(2);
    wrapper.unmount();
  });

  it("Scenario: avertissement_qui_deplie — cliquer l'avertissement ouvre l'onglet, déplie la vérification et fait défiler jusqu'à elle", async () => {
    const scrollSpy = vi.spyOn(Element.prototype, 'scrollIntoView');
    const etat = healthState(
      'fresh',
      'errored',
      [{ id: 'ruff', kind: 'lint', status: 'errored', exit_code: null, duration_ms: 0, output_tail: '' }],
      ['python'],
    );
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1/code-health' ? json(etat) : undefined,
    );

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();

    // L'avertissement qui vise une vérification est un lien ; celui du langage non vérifié, un texte.
    const lien = wrapper.get('[data-test="health-warning-link"]');
    expect(lien.text()).toContain('La vérification « ruff » est en erreur');
    await lien.trigger('click');
    await settle();

    // La vérification vit dans l'onglet « Vérifications » : le lien l'y amène, la déplie
    // et fait défiler jusqu'à elle.
    expect(wrapper.get('[data-test="tab-checks"]').attributes('aria-selected')).toBe('true');
    const ligne = wrapper.get('[data-check-id="ruff"]');
    expect(ligne.get('[data-test="health-check-row"]').attributes('aria-expanded')).toBe('true');
    expect(ligne.get('[data-test="check-detail"]').text()).toContain('Statut : erreur');
    // Défilement jusqu'à la vérification.
    expect(scrollSpy).toHaveBeenCalledWith({ block: 'nearest' });

    // Le langage non vérifié : toujours un avertissement, jamais un lien (rien à déplier).
    const avertissements = wrapper.findAll('[data-test="health-warning"]');
    expect(avertissements).toHaveLength(2);
    expect(avertissements[1]!.find('button').exists()).toBe(false);
    wrapper.unmount();
  });

  it("un recalcul avec le même identifiant de vérification garde l'ouverture", async () => {
    const premier = healthState('fresh', 'failed', [
      { id: 'clippy', kind: 'lint', status: 'failed', exit_code: 1, duration_ms: 100, output_tail: 'ancienne sortie' },
    ]);
    const second = healthState('fresh', 'failed', [
      { id: 'clippy', kind: 'lint', status: 'failed', exit_code: 1, duration_ms: 900, output_tail: 'nouvelle sortie' },
    ]);
    setupFetchWithRefresh([premier, second]);

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();
    await openTab(wrapper, 'checks');

    await wrapper.get('[data-test="health-check-row"]').trigger('click');
    expect(wrapper.get('[data-test="health-check-row"]').attributes('aria-expanded')).toBe('true');

    // « Recalculer » : POST refresh puis relecture — le rapport change, l'identifiant reste.
    await wrapper.get('[data-test="health-refresh"]').trigger('click');
    await settle();

    // L'ouverture survit au recalcul (même identifiant).
    expect(wrapper.get('[data-test="health-check-row"]').attributes('aria-expanded')).toBe('true');
    // Le détail montre les données nouvelles : le rapport brut est relu, jamais figé.
    expect(wrapper.get('[data-test="check-detail"]').text()).toContain('nouvelle sortie');
    expect(wrapper.get('[data-test="check-detail"]').text()).not.toContain('ancienne sortie');
    wrapper.unmount();
  });

  // --- Détail de l'entrée diagnostic choisie (Scenarios `choisir un diagnostic` et
  //     `ouvrir dans l'IDE`) ----------------------------------------------------------------

  it("Scenario: choisir un diagnostic — le détail montre l'issue choisie et la sortie de SA vérification ; « Copier chemin:ligne » copie chemin:ligne", async () => {
    const spyClipboard = { writeText: vi.fn().mockResolvedValue(undefined) };
    Object.defineProperty(navigator, 'clipboard', { value: spyClipboard, configurable: true });

    const etat = healthState('fresh', 'failed', [
      { id: 'clippy', kind: 'lint', status: 'failed', exit_code: 1, duration_ms: 1200, output_tail: 'sortie de clippy' },
      { id: 'ruff', kind: 'lint', status: 'failed', exit_code: 1, duration_ms: 300, output_tail: 'sortie de ruff' },
    ]);
    etat.report.issues = [
      issue({ check_id: 'clippy', path: 'src/a.rs', line: 1, column: 2, code: 'E0308', message: 'première issue' }),
      issue({ check_id: 'ruff', path: 'src/b.rs', line: 9, column: 3, severity: 'warning', message: 'seconde issue' }),
    ];
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1/code-health' ? json(etat) : undefined,
    );

    const { wrapper } = mountWidgetWithRouter({ project: 'demo', sandbox: 'sb1' });
    await settle();

    // La première entrée est choisie par défaut : son détail est rendu — chemin, ligne,
    // colonne, message, code, les faits de SA vérification et sa sortie.
    const detail = wrapper.get('[data-test="diagnostic-detail"]');
    expect(detail.text()).toContain('src/a.rs:1:2');
    expect(detail.text()).toContain('E0308');
    expect(detail.text()).toContain('première issue');
    expect(detail.text()).toContain('Code de sortie : 1');
    expect(detail.text()).toContain('1,2 s');
    expect(detail.text()).toContain('sortie de clippy');

    // Choisir la seconde issue : le détail montre SON chemin, SON message et la sortie
    // de SA vérification (ruff — pas celle de clippy).
    await wrapper.findAll('[data-test="diagnostic-entry"]')[1]!.trigger('click');

    const seconde = wrapper.get('[data-test="diagnostic-detail"]');
    expect(seconde.text()).toContain('src/b.rs:9:3');
    expect(seconde.text()).toContain('seconde issue');
    expect(seconde.text()).toContain('300 ms');
    expect(seconde.text()).toContain('sortie de ruff');
    expect(seconde.text()).not.toContain('sortie de clippy');

    // « Copier chemin:ligne » copie `chemin:ligne` (la colonne n'y entre pas).
    await seconde.get('[data-test="copy-path-line"]').trigger('click');
    expect(spyClipboard.writeText).toHaveBeenCalledWith('src/b.rs:9');
    wrapper.unmount();
  });

  it('les entrées de la liste des diagnostics sont sélectionnables au clavier (focusables, Entrée et Espace)', async () => {
    const etat = healthState('fresh', 'failed', [
      { id: 'clippy', kind: 'lint', status: 'failed', exit_code: 1, duration_ms: 100, output_tail: 'sortie de clippy' },
      { id: 'ruff', kind: 'lint', status: 'failed', exit_code: 1, duration_ms: 100, output_tail: 'sortie de ruff' },
    ]);
    etat.report.issues = [
      issue({ check_id: 'clippy', path: 'src/a.rs', line: 1, column: 2, code: 'E0308', message: 'première issue' }),
      issue({ check_id: 'ruff', path: 'src/b.rs', line: 9, column: 3, severity: 'warning', message: 'seconde issue' }),
    ];
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1/code-health' ? json(etat) : undefined,
    );

    const { wrapper } = mountWidgetWithRouter({ project: 'demo', sandbox: 'sb1' });
    await settle();

    // Chaque entrée est atteignable au clavier (focusable par Tab).
    const entrees = wrapper.findAll('[data-test="diagnostic-entry"]');
    expect(entrees).toHaveLength(2);
    for (const entree of entrees) {
      expect(entree.attributes('tabindex')).toBe('0');
    }

    // Entrée sur la seconde : son détail s'affiche.
    await entrees[1]!.trigger('keydown', { key: 'Enter' });
    const seconde = wrapper.get('[data-test="diagnostic-detail"]');
    expect(seconde.text()).toContain('src/b.rs:9:3');
    expect(seconde.text()).toContain('seconde issue');
    expect(seconde.text()).not.toContain('sortie de clippy');

    // Espace sur la première : le détail revient à elle.
    await entrees[0]!.trigger('keydown', { key: ' ' });
    const premiere = wrapper.get('[data-test="diagnostic-detail"]');
    expect(premiere.text()).toContain('src/a.rs:1:2');
    expect(premiere.text()).toContain('première issue');
    wrapper.unmount();
  });

  it("Scenario: ouvrir dans l'IDE — la route devient l'IDE de la sandbox avec file et line ; à 800 px le bouton est désactivé avec sa raison", async () => {
    setViewportWidth(1280);
    const etat = healthState('fresh', 'failed', [
      { id: 'clippy', kind: 'lint', status: 'failed', exit_code: 1, duration_ms: 100, output_tail: '' },
    ]);
    etat.report.issues = [
      issue({ check_id: 'clippy', path: 'sandbox/src/a.rs', line: 92, column: 4, message: 'erreur de lint' }),
    ];
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1/code-health' ? json(etat) : undefined,
    );

    const { wrapper, router } = mountWidgetWithRouter({ project: 'demo', sandbox: 'sb1' });
    await settle();

    // À 1280 px : « Ouvrir dans l'IDE » mène à l'IDE de la sandbox avec `file` et `line`.
    const bouton = wrapper.get('[data-test="open-in-ide"]');
    expect(bouton.attributes('disabled')).toBeUndefined();
    await bouton.trigger('click');
    await settle();

    expect(router.currentRoute.value.name).toBe('ide');
    expect(router.currentRoute.value.params).toMatchObject({ projectName: 'demo', sandboxName: 'sb1' });
    expect(router.currentRoute.value.query).toMatchObject({ file: 'sandbox/src/a.rs', line: '92' });

    // À 800 px : le bouton est désactivé, avec sa raison (l'IDE n'y est pas disponible).
    setViewportWidth(800);
    window.dispatchEvent(new Event('resize'));
    await settle();

    const etroit = wrapper.get('[data-test="open-in-ide"]');
    expect(etroit.attributes('disabled')).toBeDefined();
    expect(wrapper.get('[data-test="ide-reason"]').text()).toContain('1024');
    wrapper.unmount();
  });

  it("le détail d'une entrée « vérification en échec » (sans issue) montre les faits et la sortie, sans « Ouvrir dans l'IDE »", async () => {
    const etat = healthState('fresh', 'failed', [
      { id: 'coverage', kind: 'coverage', status: 'failed', exit_code: 2, duration_ms: 850, output_tail: 'lcov: introuvable' },
    ]);
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1/code-health' ? json(etat) : undefined,
    );

    const { wrapper } = mountWidgetWithRouter({ project: 'demo', sandbox: 'sb1' });
    await settle();

    // Scenario `échec sans diagnostic` (sa seconde partie) : le détail montre le code de
    // sortie, la durée et la sortie ; « Ouvrir dans l'IDE » est absent (entrée sans fichier).
    const detail = wrapper.get('[data-test="diagnostic-detail"]');
    expect(detail.text()).toContain('Code de sortie : 2');
    expect(detail.text()).toContain('Durée : 850 ms');
    expect(detail.text()).toContain('lcov: introuvable');
    expect(detail.find('[data-test="copy-path-line"]').exists()).toBe(false);
    expect(detail.find('[data-test="open-in-ide"]').exists()).toBe(false);
    wrapper.unmount();
  });

  it('la sélection survit à un recalcul tant que la même issue (vérification, chemin, ligne, colonne, code) existe', async () => {
    const etat = (sortieRuff: string) => {
      const e = healthState('fresh', 'failed', [
        { id: 'clippy', kind: 'lint', status: 'failed', exit_code: 1, duration_ms: 100, output_tail: 'sortie clippy' },
        { id: 'ruff', kind: 'lint', status: 'failed', exit_code: 1, duration_ms: 100, output_tail: sortieRuff },
      ]);
      e.report.issues = [
        issue({ check_id: 'clippy', path: 'src/a.rs', line: 1, column: 1, message: 'première' }),
        issue({ check_id: 'ruff', path: 'src/b.rs', line: 9, column: 2, severity: 'warning', message: 'choisie' }),
      ];
      return e;
    };
    setupFetchWithRefresh([etat('sortie ruff'), etat('nouvelle sortie ruff')]);

    const { wrapper } = mountWidgetWithRouter({ project: 'demo', sandbox: 'sb1' });
    await settle();

    // Choisir la seconde issue (avertissement : après l'erreur dans la liste).
    await wrapper.findAll('[data-test="diagnostic-entry"]')[1]!.trigger('click');
    expect(wrapper.get('[data-test="diagnostic-detail"]').text()).toContain('src/b.rs');

    // « Recalculer » : la même issue existe → la sélection survit, avec les données nouvelles.
    await wrapper.get('[data-test="health-refresh"]').trigger('click');
    await settle();

    const detail = wrapper.get('[data-test="diagnostic-detail"]');
    expect(detail.text()).toContain('src/b.rs');
    expect(detail.text()).toContain('nouvelle sortie ruff');
    expect(detail.text()).not.toContain('sortie clippy');
    wrapper.unmount();
  });
});

describe('catégorie lint neutre', () => {
  it('ne nomme pas Clippy pour un outil d\'un autre langage', async () => {
    const src = (await import('./CodeHealthWidget.vue?raw')).default;
    expect(src).toMatch(/lint: 'Lint'/);
  });
});

// -----------------------------------------------------------------------------
// Bouton « Envoyer à l'assistant » du détail diagnostic (sendToAssistant.sdd,
// tâche 0.2.0 « boutons santé et mémoire ») : le détail joint une pièce `santé`
// — « <sévérité> <vérification> <chemin:ligne> », origine `chemin:ligne:colonne`,
// texte : message, code et sortie (`output_tail`) — au registre `ide-attachments`
// injecté puis ouvre l'assistant, sans rien envoyer. Une vérification sans issue
// (entrée « vérification en échec ») a le même bouton. Sans registre (tableau
// sans widget chat), le bouton n'est pas rendu (Exposes « null sans registre »).
describe('sendToAssistant — bouton santé (sendToAssistant.sdd)', () => {
  /** Monte le widget sous un hôte qui fournit le registre des pièces jointes et
   *  l'action d'ouverture de l'assistant (comme IdeShell / DashboardRenderer). */
  function mountWithRegistry(context: DashboardContext = {}) {
    const registry = createAttachments();
    const open = vi.fn();
    const router = createTestRouter();
    const Host = defineComponent({
      setup() {
        provideDashboardData(context);
        return () => h(CodeHealthWidget, { config: {}, project: context.project, sandbox: context.sandbox });
      },
    });
    const wrapper = mount(Host, {
      global: { plugins: [router], provide: { 'ide-attachments': registry, 'open-assistant': open } },
    });
    return { wrapper, registry, open };
  }

  function servirEtat(etat: ReturnType<typeof healthState>): void {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1/code-health' ? json(etat) : undefined,
    );
  }

  it("Scenario: joindre un diagnostic — la pièce `santé` attend dans la saisie, son origine porte chemin, ligne et colonne ; rien n'est envoyé", async () => {
    const etat = healthState('fresh', 'failed', [
      { id: 'clippy', kind: 'lint', status: 'failed', exit_code: 1, duration_ms: 100, output_tail: 'sortie de clippy' },
    ]);
    etat.report.issues = [
      issue({ check_id: 'clippy', path: 'src/a.rs', line: 92, column: 4, code: 'E0308', message: 'erreur de lint' }),
    ];
    servirEtat(etat);

    const { wrapper, registry, open } = mountWithRegistry({ project: 'demo', sandbox: 'sb1' });
    await settle();

    // Bouton natif, nom accessible « Envoyer à l'assistant » (sendToAssistant.sdd, Must).
    const bouton = wrapper.get('[data-test="send-to-assistant"]');
    expect(bouton.element.tagName).toBe('BUTTON');
    expect(bouton.text()).toBe("Envoyer à l'assistant");

    const takeSpy = vi.spyOn(registry, 'takeMessage');
    await bouton.trigger('click');

    // Une pièce `santé` attend dans la saisie.
    expect(registry.pending.value).toHaveLength(1);
    const piece = registry.pending.value[0]!;
    expect(piece.kind).toBe('santé');
    // L'origine du diagnostic porte chemin, ligne et colonne.
    expect(piece.source).toBe('src/a.rs:92:4');
    // Libellé : « <sévérité> <vérification> <chemin:ligne> ».
    expect(piece.label).toContain('erreur');
    expect(piece.label).toContain('clippy');
    expect(piece.label).toContain('src/a.rs:92');
    // Texte : message, code et sortie (`output_tail`).
    expect(piece.text).toContain('erreur de lint');
    expect(piece.text).toContain('E0308');
    expect(piece.text).toContain('sortie de clippy');
    // L'assistant est ouvert…
    expect(open).toHaveBeenCalledTimes(1);
    // …rien n'est envoyé : la composition (chemin de l'envoi) n'est jamais appelée.
    expect(takeSpy).not.toHaveBeenCalled();
    wrapper.unmount();
  });

  it('joindre une vérification sans issue : la pièce `santé` porte statut, vérification et sortie, sans origine fichier', async () => {
    const etat = healthState('fresh', 'failed', [
      { id: 'coverage', kind: 'coverage', status: 'failed', exit_code: 2, duration_ms: 850, output_tail: 'lcov: introuvable' },
    ]);
    servirEtat(etat);

    const { wrapper, registry } = mountWithRegistry({ project: 'demo', sandbox: 'sb1' });
    await settle();

    await wrapper.get('[data-test="send-to-assistant"]').trigger('click');

    expect(registry.pending.value).toHaveLength(1);
    const piece = registry.pending.value[0]!;
    expect(piece.kind).toBe('santé');
    // Entrée sans fichier : pas d'origine `chemin:ligne:colonne`.
    expect(piece.source).toBeUndefined();
    expect(piece.label).toContain('coverage');
    expect(piece.text).toContain('lcov: introuvable');
    wrapper.unmount();
  });

  it("sans chat à l'écran (aucun registre fourni) : aucun bouton « Envoyer à l'assistant » dans le détail", async () => {
    const etat = healthState('fresh', 'failed', [
      { id: 'clippy', kind: 'lint', status: 'failed', exit_code: 1, duration_ms: 100, output_tail: 'sortie de clippy' },
    ]);
    etat.report.issues = [issue({ check_id: 'clippy', path: 'src/a.rs', line: 1, column: 1 })];
    servirEtat(etat);

    // Montage sans registre `ide-attachments` : le composable rend null, le
    // bouton n'est pas rendu (sendToAssistant.sdd, Exposes).
    const { wrapper } = mountWidgetWithRouter({ project: 'demo', sandbox: 'sb1' });
    await settle();
    expect(wrapper.find('[data-test="diagnostic-detail"]').exists()).toBe(true);
    expect(wrapper.find('[data-test="send-to-assistant"]').exists()).toBe(false);
    wrapper.unmount();
  });
});
