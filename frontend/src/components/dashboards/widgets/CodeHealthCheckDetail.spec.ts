import { mount } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { CheckResult, Issue } from '@vanyline/protocol/generated/health-report';
import CodeHealthCheckDetail from './CodeHealthCheckDetail.vue';

// Scenarios detail_d_une_verification et sortie_vide_et_inerte de CodeHealthWidget.sdd,
// appliqués AU COMPOSANT DE DÉTAIL (CodeHealthCheckDetail.sdd contracte ce fichier via
// CodeHealthWidget.sdd « Owns »). Le détail affiche les faits de la vérification, ses
// issues (déjà filtrées par le widget) et sa sortie — toujours en texte brut, jamais
// interprété.

function makeCheck(overrides: Partial<CheckResult> = {}): CheckResult {
  return {
    id: 'ts-check:frontend',
    kind: 'lint',
    status: 'failed',
    exit_code: 127,
    duration_ms: 747,
    output_tail: 'vue-tsc: not found',
    ...overrides,
  };
}

function makeIssue(overrides: Partial<Issue> = {}): Issue {
  return {
    check_id: 'ts-check:frontend',
    path: 'src/a.ts',
    line: 12,
    column: 5,
    severity: 'error',
    code: 'TS2322',
    message: "Type 'string' is not assignable to type 'number'.",
    ...overrides,
  };
}

function mountDetail(check: Partial<CheckResult> = {}, issues: Issue[] = []) {
  return mount(CodeHealthCheckDetail, {
    props: { check: makeCheck(check), issues },
  });
}

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
  delete (globalThis.navigator as { clipboard?: unknown }).clipboard;
});

describe('CodeHealthCheckDetail.vue — détail d\'une vérification', () => {
  it('ligne de faits : statut en français, code de sortie, durée en ms (Scenario detail_d_une_verification)', () => {
    const wrapper = mountDetail();
    const text = wrapper.text();
    expect(text).toContain('Statut : échec');
    expect(text).toContain('127');
    expect(text).toContain('747 ms');
  });

  it('code de sortie absent (null) : « — »', () => {
    const wrapper = mountDetail({ exit_code: null });
    expect(wrapper.text()).toContain('Code de sortie : —');
  });

  it('durée ≥ 1 s : secondes à une décimale avec virgule', () => {
    const wrapper = mountDetail({ duration_ms: 134_900 });
    expect(wrapper.text()).toContain('134,9 s');
  });

  it('deux issues rendues : chemin:ligne:colonne, code, message, libellé de sévérité en texte', () => {
    const wrapper = mountDetail({}, [
      makeIssue(),
      makeIssue({
        path: 'src/b.ts',
        line: 3,
        column: 1,
        severity: 'warning',
        code: null,
        message: 'Unused variable.',
      }),
    ]);
    const items = wrapper.findAll('li');
    expect(items).toHaveLength(2);
    expect(items[0]!.text()).toContain('src/a.ts:12:5');
    expect(items[0]!.text()).toContain('TS2322');
    expect(items[0]!.text()).toContain("Type 'string' is not assignable to type 'number'.");
    expect(items[0]!.text()).toContain('erreur');
    expect(items[1]!.text()).toContain('src/b.ts:3:1');
    expect(items[1]!.text()).toContain('Unused variable.');
    expect(items[1]!.text()).toContain('avertissement');
  });

  it('colonne 0 omise dans chemin:ligne:colonne', () => {
    const wrapper = mountDetail({}, [makeIssue({ column: 0 })]);
    expect(wrapper.get('li').text()).toContain('src/a.ts:12');
    expect(wrapper.get('li').text()).not.toContain(':0');
  });

  it('plus de 50 issues : 50 rendues puis « … N autres »', () => {
    const issues = Array.from({ length: 60 }, (_, i) => makeIssue({ path: `src/f${i}.ts` }));
    const wrapper = mountDetail({}, issues);
    expect(wrapper.findAll('li')).toHaveLength(50);
    expect(wrapper.text()).toContain('… 10 autres');
  });

  it('aucune issue : rien de rendu pour la liste', () => {
    const wrapper = mountDetail({}, []);
    expect(wrapper.findAll('li')).toHaveLength(0);
    expect(wrapper.text()).not.toContain('autres');
  });

  it('« Copier la sortie » écrit la sortie dans le presse-papiers puis affiche « Copié » 1,5 s', async () => {
    vi.useFakeTimers();
    const spyClipboard = { writeText: vi.fn().mockResolvedValue(undefined) };
    Object.defineProperty(navigator, 'clipboard', { value: spyClipboard, configurable: true });

    const wrapper = mountDetail({ output_tail: 'vue-tsc: not found\n  at something' });
    const button = wrapper.get('button[type="button"]');
    expect(button.text()).toBe('Copier la sortie');

    await button.trigger('click');

    expect(spyClipboard.writeText).toHaveBeenCalledWith('vue-tsc: not found\n  at something');
    expect(wrapper.get('button[type="button"]').text()).toBe('Copié');

    vi.advanceTimersByTime(1500);
    await wrapper.vm.$nextTick();
    expect(wrapper.get('button[type="button"]').text()).toBe('Copier la sortie');
  });

  it('API presse-papiers absente : pas d\'erreur au clic', async () => {
    vi.useFakeTimers();
    const wrapper = mountDetail();
    await wrapper.get('button[type="button"]').trigger('click');
    expect(wrapper.get('button[type="button"]').text()).toBe('Copié');
  });

  it('sortie vide : « Aucune sortie. », pas de <pre>, pas de bouton (Scenario sortie_vide_et_inerte)', () => {
    const wrapper = mountDetail({ output_tail: '' });
    expect(wrapper.text()).toContain('Aucune sortie.');
    expect(wrapper.find('pre').exists()).toBe(false);
    expect(wrapper.find('button').exists()).toBe(false);
  });

  it('sortie contenant <script> : affichée comme texte, aucun élément script (Scenario sortie_vide_et_inerte)', () => {
    const evil = '<script>alert(1)</script>';
    const wrapper = mountDetail({ output_tail: evil });
    const pre = wrapper.get('pre');
    expect(pre.text()).toContain(evil);
    expect(wrapper.element.querySelector('script')).toBeNull();
  });

  it('vérification errored : avertissement FIXE en tête, la sortie n\'apparaît qu\'une fois (bloc <pre>) (Scenario detail_d_une_verification, point 4)', () => {
    const sortie = 'commande introuvable';
    const wrapper = mountDetail({ status: 'errored', output_tail: sortie });
    const alert = wrapper.get('p[role="alert"]');
    // L'avertissement est une ligne FIXE de la spec — il ne répète pas la sortie.
    expect(alert.text()).toBe('La vérification n\'a pas pu s\'exécuter');
    // « en tête » : premier élément rendu du détail.
    expect(wrapper.element.firstElementChild).toBe(alert.element);
    // La sortie n'apparaît qu'UNE seule fois, dans le bloc monospace.
    const occurrences = wrapper.text().split(sortie).length - 1;
    expect(occurrences).toBe(1);
    expect(wrapper.get('pre').text()).toBe(sortie);
  });

  it('vérification errored à sortie vide : l\'avertissement fixe est affiché, « Aucune sortie. »', () => {
    const wrapper = mountDetail({ status: 'errored', output_tail: '' });
    expect(wrapper.get('p[role="alert"]').text()).toBe('La vérification n\'a pas pu s\'exécuter');
    expect(wrapper.find('pre').exists()).toBe(false);
    expect(wrapper.text()).toContain('Aucune sortie.');
  });
});