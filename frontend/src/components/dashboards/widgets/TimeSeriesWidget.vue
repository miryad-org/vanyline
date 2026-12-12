<script setup lang="ts">
// TimeSeriesWidget.sdd — widget `timeseries` : rend, avec ECharts (chargé à la demande,
// même liste blanche de types de série que ChartWidget avec `line` ajouté), une ou
// plusieurs séries `[t, v]` figées, avec leurs repères et seuils. Ne rafraîchit rien et
// n'interroge aucune source : la donnée reçue est rendue telle quelle. La grammaire est
// celle de miryad-core (`dashboards/builtin.rs`, type `timeseries`), reprise ici y compris
// les contrôles Rust qu'un schéma JSON n'exprime pas : `t` entier et strictement croissant,
// bornes 20 séries / 2 000 points / 50 repères. `null` est un trou : la ligne s'interrompt.

import { computed, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue';
import type { EChartsType } from 'echarts/core';

/** Bornes par défaut (`TimeseriesLimits::default()` de miryad-core). */
const MAX_SERIES = 20;
const MAX_POINTS = 2000;
const MAX_MARKERS = 50;

/** Une série validée : nom, points `[t, v]` où `v` est un nombre fini ou `null` (trou). */
interface TsSeries {
  name: string;
  points: Array<[number, number | null]>;
}

interface TsMarker {
  at: number;
  label: string;
}

interface TsThreshold {
  value: number;
  label: string;
}

interface TsSource {
  kind: string;
  query: string;
  from: number;
  to: number;
}

/** Configuration validée : la grammaire fermée ou son refus, sans jamais citer la valeur. */
type ParsedTs =
  | {
      ok: true;
      unit?: string;
      series: TsSeries[];
      markers: TsMarker[];
      thresholds: TsThreshold[];
      source?: TsSource;
    }
  | { ok: false; message: string };

const props = defineProps<{
  /** Configuration déclarative `{ title?, unit?, series, markers?, thresholds?, source? }`. */
  config?: unknown;
}>();

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}

/** Grammaire fermée de `timeseries` (miroir du schéma et du `TypeCheck` Rust) : toute
 *  autre forme — clé inconnue, `t` non entier ou non croissant, `v` hors nombre fini/null,
 *  bornes dépassées — produit un refus lisible, jamais un rendu partiel. */
function parseTimeseries(config: unknown): ParsedTs {
  if (!isPlainObject(config)) {
    return { ok: false, message: 'Configuration hors contrat : objet attendu.' };
  }
  for (const key of Object.keys(config)) {
    if (!['title', 'unit', 'series', 'markers', 'thresholds', 'source'].includes(key)) {
      return { ok: false, message: 'Configuration hors contrat : clé inconnue.' };
    }
  }
  if (config.title !== undefined && typeof config.title !== 'string') {
    return { ok: false, message: 'Configuration hors contrat : « title » doit être une chaîne.' };
  }
  if (config.unit !== undefined && typeof config.unit !== 'string') {
    return { ok: false, message: 'Configuration hors contrat : « unit » doit être une chaîne.' };
  }
  if (!Array.isArray(config.series) || config.series.length === 0) {
    return { ok: false, message: 'Configuration hors contrat : « series » (au moins une) manquante.' };
  }
  if (config.series.length > MAX_SERIES) {
    return { ok: false, message: 'Configuration hors contrat : limite de séries dépassée.' };
  }
  const series: TsSeries[] = [];
  for (const item of config.series) {
    if (!isPlainObject(item)) {
      return { ok: false, message: 'Configuration hors contrat : entrée « series » invalide.' };
    }
    for (const key of Object.keys(item)) {
      if (key !== 'name' && key !== 'labels' && key !== 'points') {
        return { ok: false, message: 'Configuration hors contrat : clé inconnue dans « series ».' };
      }
    }
    if (typeof item.name !== 'string') {
      return { ok: false, message: 'Configuration hors contrat : « name » (chaîne) manquant.' };
    }
    if (item.labels !== undefined) {
      if (!isPlainObject(item.labels)) {
        return { ok: false, message: 'Configuration hors contrat : « labels » doit être un objet.' };
      }
      for (const value of Object.values(item.labels)) {
        if (typeof value !== 'string') {
          return { ok: false, message: 'Configuration hors contrat : « labels » attend des chaînes.' };
        }
      }
    }
    if (!Array.isArray(item.points)) {
      return { ok: false, message: 'Configuration hors contrat : « points » (tableau) manquant.' };
    }
    if (item.points.length > MAX_POINTS) {
      return { ok: false, message: 'Configuration hors contrat : limite de points dépassée.' };
    }
    const points: Array<[number, number | null]> = [];
    let previous: number | undefined;
    for (const pair of item.points) {
      if (!Array.isArray(pair) || pair.length !== 2) {
        return { ok: false, message: 'Configuration hors contrat : point `[t, v]` attendu.' };
      }
      const t = pair[0];
      const v = pair[1];
      if (typeof t !== 'number' || !Number.isInteger(t)) {
        return { ok: false, message: 'Configuration hors contrat : « t » doit être un entier.' };
      }
      if (previous !== undefined && t <= previous) {
        return { ok: false, message: 'Configuration hors contrat : les temps doivent croître strictement.' };
      }
      previous = t;
      if (v === null) {
        points.push([t, null]);
        continue;
      }
      if (typeof v !== 'number' || !Number.isFinite(v)) {
        return { ok: false, message: 'Configuration hors contrat : « v » doit être un nombre fini ou null.' };
      }
      points.push([t, v]);
    }
    series.push({ name: item.name, points });
  }
  const markers: TsMarker[] = [];
  if (config.markers !== undefined) {
    if (!Array.isArray(config.markers)) {
      return { ok: false, message: 'Configuration hors contrat : « markers » doit être un tableau.' };
    }
    for (const item of config.markers) {
      if (!isPlainObject(item)) {
        return { ok: false, message: 'Configuration hors contrat : repère invalide.' };
      }
      for (const key of Object.keys(item)) {
        if (key !== 'at' && key !== 'label') {
          return { ok: false, message: 'Configuration hors contrat : clé inconnue dans « markers ».' };
        }
      }
      if (typeof item.at !== 'number' || !Number.isInteger(item.at)) {
        return { ok: false, message: 'Configuration hors contrat : « at » (entier) manquant.' };
      }
      if (typeof item.label !== 'string') {
        return { ok: false, message: 'Configuration hors contrat : « label » (chaîne) manquant.' };
      }
      markers.push({ at: item.at, label: item.label });
    }
  }
  const thresholds: TsThreshold[] = [];
  if (config.thresholds !== undefined) {
    if (!Array.isArray(config.thresholds)) {
      return { ok: false, message: 'Configuration hors contrat : « thresholds » doit être un tableau.' };
    }
    for (const item of config.thresholds) {
      if (!isPlainObject(item)) {
        return { ok: false, message: 'Configuration hors contrat : seuil invalide.' };
      }
      for (const key of Object.keys(item)) {
        if (key !== 'value' && key !== 'label') {
          return { ok: false, message: 'Configuration hors contrat : clé inconnue dans « thresholds ».' };
        }
      }
      if (typeof item.value !== 'number' || !Number.isFinite(item.value)) {
        return { ok: false, message: 'Configuration hors contrat : « value » (nombre fini) manquant.' };
      }
      if (typeof item.label !== 'string') {
        return { ok: false, message: 'Configuration hors contrat : « label » (chaîne) manquant.' };
      }
      thresholds.push({ value: item.value, label: item.label });
    }
  }
  if (markers.length + thresholds.length > MAX_MARKERS) {
    return { ok: false, message: 'Configuration hors contrat : limite de repères dépassée.' };
  }
  let source: TsSource | undefined;
  if (config.source !== undefined) {
    if (!isPlainObject(config.source)) {
      return { ok: false, message: 'Configuration hors contrat : « source » doit être un objet.' };
    }
    for (const key of Object.keys(config.source)) {
      if (!['kind', 'query', 'from', 'to'].includes(key)) {
        return { ok: false, message: 'Configuration hors contrat : clé inconnue dans « source ».' };
      }
    }
    if (
      typeof config.source.kind !== 'string' ||
      typeof config.source.query !== 'string' ||
      typeof config.source.from !== 'number' ||
      !Number.isInteger(config.source.from) ||
      typeof config.source.to !== 'number' ||
      !Number.isInteger(config.source.to)
    ) {
      return {
        ok: false,
        message: 'Configuration hors contrat : « source » complet (kind, query, from, to) attendu.',
      };
    }
    source = {
      kind: config.source.kind,
      query: config.source.query,
      from: config.source.from,
      to: config.source.to,
    };
  }
  const result: Extract<ParsedTs, { ok: true }> = { ok: true, series, markers, thresholds };
  if (typeof config.unit === 'string') result.unit = config.unit;
  if (source !== undefined) result.source = source;
  return result;
}

const parsed = computed<ParsedTs>(() => parseTimeseries(props.config));

/** Résumé textuel accessible : nombre de séries, plage de temps, minimum et maximum par
 *  série (valeurs non nulles). */
const summary = computed<string>(() => {
  const p = parsed.value;
  if (!p.ok) return '';
  const count = p.series.length;
  const parts: string[] = [`${count} série${count > 1 ? 's' : ''}`];
  let min = Number.POSITIVE_INFINITY;
  let max = Number.NEGATIVE_INFINITY;
  for (const entry of p.series) {
    for (const [t] of entry.points) {
      if (t < min) min = t;
      if (t > max) max = t;
    }
  }
  if (Number.isFinite(min) && Number.isFinite(max)) {
    parts.push(`${new Date(min).toISOString()} → ${new Date(max).toISOString()}`);
  }
  for (const entry of p.series) {
    let low = Number.POSITIVE_INFINITY;
    let high = Number.NEGATIVE_INFINITY;
    let values = 0;
    for (const [, v] of entry.points) {
      if (v === null) continue;
      values += 1;
      if (v < low) low = v;
      if (v > high) high = v;
    }
    if (values === 0) parts.push(`${entry.name} : aucune valeur`);
    else parts.push(`${entry.name} : minimum ${low}, maximum ${high}`);
  }
  return parts.join(' · ');
});

/** Provenance sous le graphique : type, requête, plage — texte brut, jamais interprété
 *  ni cliquable (l'interpolation Vue échappe). */
const sourceText = computed<string>(() => {
  const p = parsed.value;
  if (!p.ok || p.source === undefined) return '';
  const from = new Date(p.source.from).toISOString();
  const to = new Date(p.source.to).toISOString();
  return `${p.source.kind} — ${p.source.query} — ${from} → ${to}`;
});

const canvas = ref<HTMLElement | null>(null);
const chart = shallowRef<EChartsType | null>(null);

function isDark(): boolean {
  return document.documentElement.classList.contains('dark');
}

function palette(dark: boolean): { text: string; muted: string; border: string } {
  return dark
    ? { text: '#e8eaed', muted: '#9aa1ab', border: '#2a2e33' }
    : { text: '#1f2328', muted: '#59636e', border: '#d1d9e0' };
}

/** Option ECharts — aucune fonction (DEC-4). Axe du temps en UTC (`useUTC`) : sans
 *  formateur, l'infobulle est UTC comme l'axe. Repères (markers) en lignes verticales,
 *  seuils (thresholds) en lignes horizontales, étiquetés, sur la première série. */
function buildOption(p: Extract<ParsedTs, { ok: true }>): Record<string, unknown> {
  const colors = palette(isDark());
  const markLine: Array<Record<string, unknown>> = [];
  for (const marker of p.markers) {
    markLine.push({ xAxis: marker.at, label: { formatter: marker.label } });
  }
  for (const threshold of p.thresholds) {
    markLine.push({ yAxis: threshold.value, label: { formatter: threshold.label } });
  }
  const series = p.series.map((entry, index) => {
    const line: Record<string, unknown> = {
      type: 'line',
      name: entry.name,
      // La donnée reçue est rendue telle quelle : le `null` du milieu reste un trou.
      data: entry.points,
      connectNulls: false,
    };
    if (index === 0 && markLine.length > 0) {
      line.markLine = { data: markLine, symbol: 'none' };
    }
    return line;
  });
  return {
    useUTC: true,
    tooltip: { trigger: 'axis', renderMode: 'richText' },
    // echarts 6 déprécie `grid.containLabel` (warning ; containment via plugin legacy ou
    // `grid.outerBounds` — à trancher en suivi). Marges explicites, défilement interne.
    grid: { left: 8, right: 16, top: 16, bottom: 8 },
    xAxis: {
      type: 'time',
      axisLabel: { color: colors.muted },
      axisLine: { lineStyle: { color: colors.border } },
    },
    yAxis: {
      type: 'value',
      name: p.unit ?? '',
      nameTextStyle: { color: colors.muted },
      axisLabel: { color: colors.muted },
      splitLine: { lineStyle: { color: colors.border } },
    },
    series,
  };
}

function teardown(): void {
  chart.value?.dispose();
  chart.value = null;
}

/** Monte ECharts à la demande (import dynamique), puis (ré)applique l'option. Une forme
 *  invalide ne monte jamais de graphique. */
async function ensureChart(): Promise<void> {
  const p = parsed.value;
  if (!p.ok) {
    teardown();
    return;
  }
  if (chart.value !== null) {
    chart.value.setOption(buildOption(p), true);
    return;
  }
  if (canvas.value === null) return;
  const core = await import('echarts/core');
  const { BarChart, PieChart, LineChart } = await import('echarts/charts');
  const { GridComponent, MarkLineComponent, TooltipComponent } = await import('echarts/components');
  const { SVGRenderer } = await import('echarts/renderers');
  // Même liste blanche que ChartWidget, `line` ajouté (TimeSeriesWidget.sdd, Must).
  core.use([BarChart, PieChart, LineChart, GridComponent, TooltipComponent, MarkLineComponent, SVGRenderer]);
  if (chart.value !== null || canvas.value === null) return; // un ensureChart parallèle a monté.
  const el = canvas.value;
  // echarts 6 : `init(dom, opts)` — renderer et taille passent en SECOND argument ; un
  // troisième argument est ignoré (« Renderer 'undefined' is not imported »).
  const instance = core.init(el, {
    renderer: 'svg',
    width: el.clientWidth || 320,
    height: el.clientHeight || 220,
  });
  instance.setOption(buildOption(p));
  chart.value = instance;
}

function onWindowResize(): void {
  chart.value?.resize();
}

let observer: ResizeObserver | null = null;

onMounted(() => {
  void ensureChart();
  window.addEventListener('resize', onWindowResize);
  if (typeof ResizeObserver !== 'undefined' && canvas.value !== null) {
    observer = new ResizeObserver(() => chart.value?.resize());
    observer.observe(canvas.value);
  }
});

watch(parsed, () => void ensureChart(), { flush: 'post' });

onBeforeUnmount(() => {
  window.removeEventListener('resize', onWindowResize);
  observer?.disconnect();
  teardown();
});
</script>

<template>
  <div class="timeseries-widget" data-widget="timeseries">
    <div v-if="!parsed.ok" data-test="timeseries-error" class="timeseries-widget__error" role="alert">
      {{ parsed.message }}
    </div>
    <template v-else>
      <div ref="canvas" data-test="timeseries" class="timeseries-widget__canvas"></div>
      <p data-test="timeseries-summary" class="timeseries-widget__summary">{{ summary }}</p>
      <div
        v-if="parsed.source !== undefined"
        data-test="timeseries-source"
        class="timeseries-widget__source"
      >
        {{ sourceText }}
      </div>
    </template>
  </div>
</template>

<style scoped>
.timeseries-widget {
  display: flex;
  flex-direction: column;
  min-width: 0;
  height: 100%;
}

.timeseries-widget__canvas {
  flex: 1;
  min-height: 220px;
  min-width: 0;
}

.timeseries-widget__summary {
  margin: 8px 0 0;
  font-size: 12px;
  color: var(--muted, #59636e);
  overflow-wrap: anywhere;
}

.timeseries-widget__source {
  margin-top: 4px;
  font-size: 12px;
  color: var(--muted, #59636e);
  overflow-wrap: anywhere;
}

.timeseries-widget__error {
  padding: 12px;
  color: var(--err, #cf222e);
  font-size: 13px;
  overflow-wrap: anywhere;
}
</style>