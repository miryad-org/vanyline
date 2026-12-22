import { defineComponent, h } from 'vue';
import { mount } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { CheckStatus, HealthReport, HealthState, HealthSummary } from '@vanyline/protocol';
import CodeHealthWidget from './CodeHealthWidget.vue';
import { provideDashboardData, type DashboardContext } from '../useDashboardData';

// Scenarios de CodeHealthWidget.sdd. Le widget lit la santé via `useDashboardData`
// (relais de l'app `GET /api/sandboxes/{name}/code-health`) ; « Recalculer » poste le
// refresh puis relit la clé. Statut et pourcentages viennent de l'API, jamais d'un
// calcul client.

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

/** Monte le widget sous un hôte qui fournit les données du tableau (racine d'écran).
 *  Le contexte est transmis en props, comme le fait `WidgetFrame` (câblage). */
function mountWidget(context: DashboardContext = {}) {
  const Host = defineComponent({
    setup() {
      provideDashboardData(context);
      return () => h(CodeHealthWidget, { config: {}, project: context.project, sandbox: context.sandbox });
    },
  });
  return mount(Host);
}

type Check = HealthReport['checks'][number];

function check(id: string, status: CheckStatus): Check {
  return { id, kind: 'lint', status, exit_code: status === 'passed' ? 0 : 1, duration_ms: 10, output_tail: '' };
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

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
  setViewportWidth(1024);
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

    // Statut et pourcentage tels que rendus par l'API.
    expect(wrapper.get('[data-test="health-status"]').text()).toContain('Réussi');
    expect(wrapper.get('[data-test="health-coverage"]').text()).toContain('82');
    // Une ligne par vérification.
    expect(wrapper.findAll('[data-test="health-check"]')).toHaveLength(3);
    // L'heure du calcul est visible.
    const computed = wrapper.get('[data-test="health-computed"]');
    expect(computed.text()).not.toContain('—');
    expect(computed.text()).toContain('2026');
    // Fraîcheur : `fresh` est présenté à jour.
    expect(wrapper.get('[data-test="health-freshness"]').text()).toContain('À jour');
    wrapper.unmount();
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

    // La vérification en erreur ET le langage non vérifié : deux avertissements.
    const avertissements = wrapper.findAll('[data-test="health-warning"]');
    expect(avertissements).toHaveLength(2);
    expect(wrapper.text()).toContain('python');
    // Aucun vert trompeur : le statut global n'est pas présenté comme réussi.
    expect(wrapper.get('[data-test="health-status"]').text()).not.toContain('Réussi');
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

    // Jamais un « 0 % » qui passerait une mesure absente pour une mesure nulle.
    expect(wrapper.text()).not.toContain('0 %');
    const bloc = wrapper.get('[data-test="health-coverage"]');
    expect(bloc.text()).toContain('non mesurée');
    // Mesure absente : un avertissement, PAS de bouton ni de chevron (rien à montrer).
    expect(bloc.classes()).toContain('hw-coverage--warn');
    expect(bloc.find('button').exists()).toBe(false);
    expect(bloc.text()).not.toContain('▸');
    expect(bloc.text()).not.toContain('▾');
    expect(wrapper.findAll('[data-test="file-coverage"]')).toHaveLength(0);
    wrapper.unmount();
  });

  it('Scenario: chemins longs à 360 px — chemin tronqué au milieu, sans défilement horizontal', async () => {
    setViewportWidth(360);
    const etat = healthState('fresh', 'failed', [check('clippy', 'failed')]);
    const long = 'very/long/nested/directory/structure/that/goes/on/and/on/file.rs';
    etat.report.issues = [
      {
        check_id: 'clippy',
        path: long,
        line: 4,
        column: 1,
        severity: 'warning',
        code: null,
        message: 'message',
      },
    ];
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1/code-health' ? json(etat) : undefined,
    );

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();

    // Aucun tableau : les issues restent des listes.
    expect(wrapper.find('table').exists()).toBe(false);
    // Le chemin très long est tronqué au milieu, le nom de fichier reste visible.
    const chemin = wrapper.get('[data-test="issue-path"]');
    expect(chemin.text()).toContain('file.rs');
    expect(chemin.text().length).toBeLessThan(long.length);
    // Le chemin complet reste accessible (infobulle).
    expect(chemin.attributes('title')).toBe(long);
    wrapper.unmount();
  });

  it('Scenario: couverture par fichier — replié aucun fichier dans le DOM ; déplié la liste ; un nouveau clic la replie', async () => {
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

    // Replié par défaut : UNE ligne « Couverture » et le pourcentage global ;
    // aucun fichier dans le DOM.
    const bloc = wrapper.get('[data-test="health-coverage"]');
    expect(bloc.text()).toContain('Couverture');
    expect(bloc.text()).toContain('89.1');
    expect(wrapper.findAll('[data-test="file-coverage"]')).toHaveLength(0);
    const ligne = bloc.get('[data-test="coverage-row"]');
    expect(ligne.attributes('type')).toBe('button');
    expect(ligne.attributes('aria-expanded')).toBe('false');
    expect(ligne.text()).toContain('▸');

    // Déplié : la liste des fichiers avec leur pourcentage et « non couvert : lignes ».
    await ligne.trigger('click');
    expect(ligne.attributes('aria-expanded')).toBe('true');
    expect(ligne.text()).toContain('▾');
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

    // Un nouveau clic replie : la liste quitte le DOM.
    await ligne.trigger('click');
    expect(ligne.attributes('aria-expanded')).toBe('false');
    expect(wrapper.findAll('[data-test="file-coverage"]')).toHaveLength(0);
    wrapper.unmount();
  });

  it("la couverture ouverte survit à un recalcul", async () => {
    const etat = healthState('fresh', 'passed', [check('coverage', 'passed')]);
    etat.summary.coverage_percent = 89.1;
    etat.summary.files = [{ path: 'src/lib.rs', percent: 91.5 }];
    etat.report.coverage = {
      files: [{ path: 'src/lib.rs', lines_found: 100, lines_hit: 91, uncovered: [] }],
    };
    let lectures = 0;
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/sandboxes/sb1/code-health') {
        lectures += 1;
        return json(
          lectures === 1 ? etat : { ...etat, summary: { ...etat.summary, coverage_percent: 90.2 } },
        );
      }
      if (method === 'POST' && url === '/api/sandboxes/sb1/code-health/refresh') {
        return new Response(null, { status: 204 });
      }
      return undefined;
    });

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();

    await wrapper.get('[data-test="coverage-row"]').trigger('click');
    expect(wrapper.get('[data-test="coverage-row"]').attributes('aria-expanded')).toBe('true');
    expect(wrapper.findAll('[data-test="file-coverage"]')).toHaveLength(1);

    // « Recalculer » : POST refresh puis relecture — l'ouverture survit au recalcul.
    await wrapper.get('[data-test="health-refresh"]').trigger('click');
    await settle();

    expect(wrapper.get('[data-test="coverage-row"]').attributes('aria-expanded')).toBe('true');
    expect(wrapper.findAll('[data-test="file-coverage"]')).toHaveLength(1);
    // Le pourcentage global est relu, jamais figé.
    expect(wrapper.get('[data-test="health-coverage"]').text()).toContain('90.2');
    wrapper.unmount();
  });

  it('Scenario: code neuf — la section « Code neuf (base main) » avec ses mesures', async () => {
    const etat = healthState('fresh', 'passed', [check('clippy', 'passed')]);
    etat.report.new_code = {
      base: 'main',
      coverage: { files: [] },
      issues: [
        {
          check_id: 'clippy',
          path: 'src/lib.rs',
          line: 3,
          column: 1,
          severity: 'warning',
          code: null,
          message: 'première',
        },
        {
          check_id: 'fmt',
          path: 'src/main.rs',
          line: 8,
          column: 1,
          severity: 'error',
          code: null,
          message: 'seconde',
        },
      ],
    };
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1/code-health' ? json(etat) : undefined,
    );

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();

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
    const issue = (path: string, line: number, message: string): HealthReport['issues'][number] => ({
      check_id: 'clippy',
      path,
      line,
      column: 1,
      severity: 'error',
      code: null,
      message,
    });
    const etat = healthState('fresh', 'failed', [check('clippy', 'failed')]);
    // Deux issues au MÊME chemin et à la MÊME ligne, plus une troisième (réordonnée au
    // sondage suivant : le diff des clés atteignent les doublons).
    etat.report.issues = [issue('src/lib.rs', 3, 'première'), issue('src/lib.rs', 3, 'seconde'), issue('src/other.rs', 9, 'tierce')];
    let sondage = 0;
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/sandboxes/sb1/code-health') {
        sondage += 1;
        if (sondage === 1) return json(etat);
        return json({
          ...etat,
          report: {
            ...etat.report,
            issues: [issue('src/other.rs', 9, 'tierce'), issue('src/lib.rs', 3, 'première'), issue('src/lib.rs', 3, 'seconde')],
          },
        });
      }
      return undefined;
    });

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await vi.advanceTimersByTimeAsync(0);

    expect(wrapper.findAll('.hw-issue')).toHaveLength(3);
    expect(wrapper.text()).toContain('première');
    expect(wrapper.text()).toContain('seconde');

    // Sondage : la liste est réordonnée et refondue — aucune clé dupliquée ne doit alerter.
    await vi.advanceTimersByTimeAsync(30_000);
    const doublons = warns.filter((args) => String(args[0]).includes('Duplicate keys'));
    expect(doublons, 'aucune clé dupliquée').toHaveLength(0);
    expect(wrapper.findAll('.hw-issue')).toHaveLength(3);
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
    const issue = (over: Partial<HealthReport['issues'][number]>): HealthReport['issues'][number] => ({
      check_id: 'ts-check:frontend',
      path: 'src/a.ts',
      line: 1,
      column: 1,
      severity: 'error',
      code: null,
      message: 'x',
      ...over,
    });
    etat.report.issues = [
      issue({
        path: 'src/a.ts',
        line: 12,
        column: 5,
        code: 'TS2322',
        message: "Type 'string' is not assignable to type 'number'.",
      }),
      issue({ path: 'src/b.ts', line: 3, column: 1, severity: 'warning', message: 'Unused variable.' }),
      issue({ check_id: 'clippy', path: 'src/lib.rs', line: 1, message: "issue d'un autre check" }),
    ];
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/sandboxes/sb1/code-health' ? json(etat) : undefined,
    );

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();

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

    const lignes = wrapper.findAll('[data-test="health-check"]');
    await lignes[0]!.get('[data-test="health-check-row"]').trigger('click');
    await lignes[1]!.get('[data-test="health-check-row"]').trigger('click');

    expect(lignes[0]!.get('[data-test="health-check-row"]').attributes('aria-expanded')).toBe('true');
    expect(lignes[1]!.get('[data-test="health-check-row"]').attributes('aria-expanded')).toBe('true');
    expect(wrapper.findAll('[data-test="check-detail"]')).toHaveLength(2);
    wrapper.unmount();
  });

  it("Scenario: avertissement_qui_deplie — cliquer l'avertissement déplie la vérification et fait défiler jusqu'à elle", async () => {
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
    let lectures = 0;
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/sandboxes/sb1/code-health') {
        lectures += 1;
        return json(lectures === 1 ? premier : second);
      }
      if (method === 'POST' && url === '/api/sandboxes/sb1/code-health/refresh') {
        return new Response(null, { status: 204 });
      }
      return undefined;
    });

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();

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
});