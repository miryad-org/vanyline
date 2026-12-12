import { describe, expect, it, vi } from 'vitest';
import { flushPromises, mount } from '@vue/test-utils';
import { getInstanceByDom } from 'echarts/core';
import type { VueWrapper } from '@vue/test-utils';
import ChartWidget from './ChartWidget.vue';

// Scenarios de ChartWidget.sdd. ECharts est la VRAIE bibliothèque, chargée à la demande par
// le composant (import dynamique) : le rendu est vérifié par l'option que la bibliothèque
// elle-même retient (getInstanceByDom + getOption), jamais par un mock. Les payloads
// hostiles passent par le vrai chemin de rendu (renderer SVG, texte) — rien n'est simulé.

/** Forme minimale de l'option ECharts telle que `getOption()` la restitue. */
interface ChartOption {
  series?: Array<{ type?: string; data?: unknown[] }>;
  tooltip?: Array<{ renderMode?: string }>;
}

const THREE = [
  { label: 'alpha', value: 1 },
  { label: 'beta', value: 2 },
  { label: 'gamma', value: 3 },
];

/** Monte le widget et attend le montage RÉEL d'ECharts (import dynamique du composant). */
async function mountChart(kind: 'bar' | 'pie', config: unknown): Promise<VueWrapper> {
  const wrapper = mount(ChartWidget, { props: { kind, config } });
  await vi.waitFor(
    () => {
      const el = wrapper.find('[data-test="chart"]');
      if (!el.exists()) throw new Error('conteneur de graphique absent');
      if (getInstanceByDom(el.element as HTMLElement) == null) throw new Error('ECharts pas encore monté');
    },
    { timeout: 30_000, interval: 50 },
  );
  return wrapper;
}

function optionOf(wrapper: VueWrapper): ChartOption {
  const el = wrapper.get('[data-test="chart"]').element as HTMLElement;
  const chart = getInstanceByDom(el);
  expect(chart, 'le graphique est monté').not.toBeNull();
  return (chart?.getOption() ?? {}) as ChartOption;
}

describe('ChartWidget', () => {
  it('Scenario: diagramme en barres — trois barres et un résumé textuel', async () => {
    const wrapper = await mountChart('bar', { data: THREE });

    const option = optionOf(wrapper);
    expect(option.series?.[0]?.type).toBe('bar');
    // Trois barres : trois valeurs dans la série de barres que la bibliothèque retient.
    expect(option.series?.[0]?.data).toHaveLength(3);

    // Rendu accessible : le résumé textuel (libellés et valeurs) accompagne le graphique.
    const resume = wrapper.get('[data-test="chart-summary"]');
    for (const entry of THREE) {
      expect(resume.text()).toContain(entry.label);
      expect(resume.text()).toContain(String(entry.value));
    }
  });

  it('Scenario: diagramme en secteurs — trois secteurs', async () => {
    const wrapper = await mountChart('pie', { data: THREE });

    const option = optionOf(wrapper);
    expect(option.series?.[0]?.type).toBe('pie');
    expect(option.series?.[0]?.data).toHaveLength(3);

    const resume = wrapper.get('[data-test="chart-summary"]');
    for (const entry of THREE) {
      expect(resume.text()).toContain(entry.label);
    }
  });

  it("Scenario: forme invalide — une valeur non numérique donne un emplacement d'erreur, pas de plantage", async () => {
    const wrapper = mount(ChartWidget, {
      props: { kind: 'bar', config: { data: [{ label: 'a', value: 'pas-un-nombre' }] } },
    });
    await flushPromises();

    expect(wrapper.get('[data-test="chart-error"]').text()).not.toBe('');
    // Pas de rendu partiel : aucune instance ECharts n'est montée.
    expect(wrapper.find('[data-test="chart"]').exists()).toBe(false);

    // La grammaire est fermée : toute autre forme produit le même emplacement d'erreur.
    const invalides: unknown[] = [
      { data: 3 },
      { data: [{ label: 'a', value: 1, extra: 2 }] },
      { data: [{ value: 1 }] },
      { data: [{ label: 1, value: 1 }] },
      { data: [{ label: 'a', value: Number.POSITIVE_INFINITY }] },
      {},
      null,
      'texte',
    ];
    for (const config of invalides) {
      const w = mount(ChartWidget, { props: { kind: 'bar', config } });
      await flushPromises();
      expect(w.find('[data-test="chart-error"]').exists(), JSON.stringify(config)).toBe(true);
      expect(w.find('[data-test="chart"]').exists(), JSON.stringify(config)).toBe(false);
    }

    // `kind` absent : la forme du composant est fermée — emplacement d'erreur aussi.
    const sansKind = mount(ChartWidget, { props: { config: { data: THREE } } });
    await flushPromises();
    expect(sansKind.find('[data-test="chart-error"]').exists()).toBe(true);
  });

  it('sécurité : les libellés des données ne sont jamais interprétés comme HTML dans les infobulles', async () => {
    const hostile = '<img src=x onerror=window.__chartPwned=1><script>window.__chartPwned=2</script>';
    const wrapper = await mountChart('bar', { data: [{ label: hostile, value: 1 }, { label: 'b', value: 2 }] });

    const option = optionOf(wrapper);
    // Infobulles : rendu richText (texte), jamais HTML ; formateur par défaut, aucune
    // concaténation HTML côté composant.
    expect(option.tooltip?.[0]?.renderMode).toBe('richText');

    // Aucune fonction dans les options (DEC-4) : parcours complet, rien de function.
    const fonctions: string[] = [];
    const walk = (value: unknown, chemin: string): void => {
      if (typeof value === 'function') {
        fonctions.push(chemin);
        return;
      }
      if (Array.isArray(value)) {
        value.forEach((item, index) => walk(item, `${chemin}[${index}]`));
        return;
      }
      if (value !== null && typeof value === 'object') {
        for (const [key, val] of Object.entries(value as Record<string, unknown>)) walk(val, `${chemin}.${key}`);
      }
    };
    walk(option, 'option');
    expect(fonctions).toEqual([]);

    // Le libellé hostile n'existe que comme texte : aucun élément injecté, aucun script.
    const el = wrapper.get('[data-test="chart"]').element as HTMLElement;
    expect(el.querySelectorAll('img')).toHaveLength(0);
    expect(el.querySelectorAll('script')).toHaveLength(0);
    expect((window as unknown as Record<string, unknown>).__chartPwned).toBeUndefined();
    expect(el.textContent).toContain(hostile.slice(0, 12));
  });
});