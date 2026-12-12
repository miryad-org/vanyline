import { describe, expect, it, vi } from 'vitest';
import { flushPromises, mount } from '@vue/test-utils';
import { getInstanceByDom } from 'echarts/core';
import type { VueWrapper } from '@vue/test-utils';
import TimeSeriesWidget from './TimeSeriesWidget.vue';

// Scenarios de TimeSeriesWidget.sdd. ECharts est la VRAIE bibliothèque (import dynamique,
// liste blanche de types de série avec `line` ajouté) : le rendu est vérifié par l'option
// que la bibliothèque retient, jamais par un mock. Le widget ne rafraîchit rien : il rend la
// donnée reçue, telle quelle.

/** Forme minimale de l'option ECharts telle que `getOption()` la restitue. */
interface SeriesOption {
  type?: string;
  data?: unknown[];
  connectNulls?: boolean;
  markLine?: { data?: Array<Record<string, unknown>> };
}
interface TsOption {
  series?: SeriesOption[];
}

const T0 = Date.UTC(2026, 11, 10, 9, 0, 0); // 2026-12-10T09:00:00Z

/** Monte le widget et attend le montage RÉEL d'ECharts (import dynamique du composant). */
async function mountTimeseries(config: unknown): Promise<VueWrapper> {
  const wrapper = mount(TimeSeriesWidget, { props: { config } });
  await vi.waitFor(
    () => {
      const el = wrapper.find('[data-test="timeseries"]');
      if (!el.exists()) throw new Error('conteneur de série temporelle absent');
      if (getInstanceByDom(el.element as HTMLElement) == null) throw new Error('ECharts pas encore monté');
    },
    { timeout: 30_000, interval: 50 },
  );
  return wrapper;
}

function optionOf(wrapper: VueWrapper): TsOption {
  const el = wrapper.get('[data-test="timeseries"]').element as HTMLElement;
  const chart = getInstanceByDom(el);
  expect(chart, 'la série est montée').not.toBeNull();
  return (chart?.getOption() ?? {}) as TsOption;
}

describe('TimeSeriesWidget', () => {
  it('Scenario: une série avec un trou — une ligne interrompue au point manquant et un résumé textuel', async () => {
    const wrapper = await mountTimeseries({
      unit: '%',
      series: [{ name: 'cpu', points: [[T0, 1], [T0 + 1000, null], [T0 + 2000, 5]] }],
    });

    const serie = optionOf(wrapper).series?.[0];
    expect(serie?.type).toBe('line');
    // La donnée reçue est rendue telle quelle : le `null` du milieu est un trou conservé.
    expect(serie?.data).toEqual([[T0, 1], [T0 + 1000, null], [T0 + 2000, 5]]);
    // Le trou : la ligne s'interrompt, elle ne relie pas.
    expect(serie?.connectNulls).toBe(false);

    // Résumé textuel : nombre de séries, plage de temps, minimum et maximum par série.
    const resume = wrapper.get('[data-test="timeseries-summary"]');
    expect(resume.text()).toContain('1 série');
    expect(resume.text()).toContain(new Date(T0).toISOString());
    expect(resume.text()).toContain(new Date(T0 + 2000).toISOString());
    expect(resume.text()).toContain('cpu : minimum 1, maximum 5');
  });

  it('Scenario: repères et seuils — une ligne verticale étiquetée et une ligne horizontale étiquetée', async () => {
    const wrapper = await mountTimeseries({
      series: [{ name: 's', points: [[T0, 1], [T0 + 2000, 2]] }],
      markers: [{ at: T0 + 1000, label: 'incident' }],
      thresholds: [{ value: 0.9, label: 'seuil' }],
    });

    const markLine = optionOf(wrapper).series?.[0]?.markLine?.data;
    expect(markLine).toHaveLength(2);
    // Repère vertical (marker) et horizontal (threshold), chacun étiqueté.
    const vertical = markLine?.find((entry) => entry.xAxis !== undefined);
    const horizontal = markLine?.find((entry) => entry.yAxis !== undefined);
    expect(vertical).toMatchObject({ xAxis: T0 + 1000 });
    expect(horizontal).toMatchObject({ yAxis: 0.9 });
    const etiquettes = JSON.stringify(markLine);
    expect(etiquettes).toContain('incident');
    expect(etiquettes).toContain('seuil');
  });

  it('Scenario: provenance rendue comme texte — la requête apparaît brute, sans lien ni interprétation', async () => {
    const query = '<b>up</b> == 1 <script>window.__srcPwned=1</script>';
    const wrapper = await mountTimeseries({
      series: [{ name: 's', points: [[T0, 1]] }],
      source: { kind: 'prom', query, from: T0, to: T0 + 1000 },
    });

    const source = wrapper.get('[data-test="timeseries-source"]');
    // La requête apparaît comme texte brut (échappé par le rendu), jamais interprétée.
    expect(source.text()).toContain(query);
    expect(source.text()).toContain('prom');
    expect(source.find('b').exists()).toBe(false);
    expect(source.find('script').exists()).toBe(false);
    // Jamais cliquable : aucun lien.
    expect(source.find('a').exists()).toBe(false);
    expect((window as unknown as Record<string, unknown>).__srcPwned).toBeUndefined();
  });

  it("Scenario: forme invalide — des t non croissants donnent un emplacement d'erreur, pas de plantage", async () => {
    const wrapper = mount(TimeSeriesWidget, {
      props: { config: { series: [{ name: 's', points: [[T0 + 2000, 1], [T0, 2]] }] } },
    });
    await flushPromises();

    expect(wrapper.get('[data-test="timeseries-error"]').text()).not.toBe('');
    // Jamais un rendu partiel : aucun graphique monté.
    expect(wrapper.find('[data-test="timeseries"]').exists()).toBe(false);

    // Les autres formes hors contrat (miroir des refus du serveur — miryad-core
    // `dashboards/builtin.rs`) donnent le même emplacement d'erreur.
    const invalides: unknown[] = [
      { series: [] },
      {
        series: Array.from({ length: 21 }, (_, i) => ({ name: `s${i}`, points: [[T0, 1]] })),
      },
      { series: [{ name: 's', points: [[1.5, 1]] }] },
      { series: [{ name: 's', points: [[T0, 'x']] }] },
      { series: [{ name: 's', points: [[T0, 1]] }], extra: 1 },
      { series: [{ name: 's', points: [[T0, 1]], couleur: 'bleu' }] },
      {
        series: [{ name: 's', points: Array.from({ length: 2001 }, (_, i) => [i, 1]) }],
      },
      {
        series: [{ name: 's', points: [[T0, 1]] }],
        markers: Array.from({ length: 26 }, (_, i) => ({ at: i, label: 'm' })),
        thresholds: Array.from({ length: 25 }, (_, i) => ({ value: i, label: 't' })),
      },
      { series: [{ name: 's', points: [[T0, 1]] }], source: { kind: 'prom', query: 'q', from: 'hier', to: 2 } },
      { series: [{ name: 's', points: [[T0, 1]] }], source: { kind: 'prom', query: 'q', from: T0 } },
      {},
      null,
    ];
    for (const config of invalides) {
      const w = mount(TimeSeriesWidget, { props: { config } });
      await flushPromises();
      const label = JSON.stringify(config).slice(0, 60);
      expect(w.find('[data-test="timeseries-error"]').exists(), label).toBe(true);
      expect(w.find('[data-test="timeseries"]').exists(), label).toBe(false);
    }
  });

  it('bornes atteintes mais non dépassées : 20 séries, 2 000 points et 50 repères passent', async () => {
    // 20 séries de 2 points, 25 markers + 25 thresholds (50 repères au total).
    const wrapper = await mountTimeseries({
      series: Array.from({ length: 20 }, (_, i) => ({ name: `s${i}`, points: [[T0 + i, 1], [T0 + i + 1, 2]] })),
      markers: Array.from({ length: 25 }, (_, i) => ({ at: T0 + i, label: 'm' })),
      thresholds: Array.from({ length: 25 }, (_, i) => ({ value: i, label: 't' })),
    });
    expect(optionOf(wrapper).series).toHaveLength(20);

    // Une série de 2 000 points passe aussi.
    const dense = await mountTimeseries({
      series: [{ name: 'dense', points: Array.from({ length: 2000 }, (_, i) => [i, i]) }],
    });
    expect(optionOf(dense).series?.[0]?.data).toHaveLength(2000);
  });
});