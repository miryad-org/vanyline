<script setup lang="ts">
// ChartWidget.sdd — widgets `bar` et `pie` : un seul composant, ECharts dépendance locale
// chargée à la demande (import dynamique — morceau séparé au build, jamais au démarrage).
// La grammaire est fermée (`{ title?, data: [{ label, value }] }`, miroir du
// `categorical_schema` de miryad-core `dashboards/builtin.rs`) : toute autre forme produit
// un emplacement d'erreur lisible, jamais un rendu partiel. Les données ne sont jamais
// interprétées comme HTML ou code : renderer SVG, infobulles richText par défaut, aucune
// fonction dans les options (DEC-4).

import { computed, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue';
import type { EChartsType } from 'echarts/core';

/** Une entrée de données validée : libellé (chaîne) et valeur (nombre fini). */
interface ChartDatum {
  label: string;
  value: number;
}

/** Configuration validée : la grammaire fermée ou son refus, sans jamais citer la valeur. */
type ParsedChart = { ok: true; data: ChartDatum[] } | { ok: false; message: string };

const props = defineProps<{
  /** Forme du widget — fermée : `bar` ou `pie` (le MÊME composant rend les deux). */
  kind?: string;
  /** Configuration déclarative `{ title?, data }`. */
  config?: unknown;
}>();

/** Grammaire fermée de `bar`/`pie` (miroir de `categorical_schema`) : clés bornées à
 *  `title`/`data`, `data` requis, chaque entrée réduite à `label` (chaîne) et `value`
 *  (nombre fini). Tout le reste est refusé — sans citer la valeur. */
function parseChart(kind: string | undefined, config: unknown): ParsedChart {
  if (kind !== 'bar' && kind !== 'pie') {
    return { ok: false, message: 'Forme du widget inconnue : « bar » ou « pie » attendu.' };
  }
  if (config === null || typeof config !== 'object' || Array.isArray(config)) {
    return { ok: false, message: 'Configuration hors contrat : objet attendu.' };
  }
  const obj = config as Record<string, unknown>;
  for (const key of Object.keys(obj)) {
    if (key !== 'title' && key !== 'data') {
      return { ok: false, message: 'Configuration hors contrat : clé inconnue.' };
    }
  }
  if (obj.title !== undefined && typeof obj.title !== 'string') {
    return { ok: false, message: 'Configuration hors contrat : « title » doit être une chaîne.' };
  }
  if (!Array.isArray(obj.data)) {
    return { ok: false, message: 'Configuration hors contrat : « data » (tableau) manquante.' };
  }
  const data: ChartDatum[] = [];
  for (const item of obj.data) {
    if (item === null || typeof item !== 'object' || Array.isArray(item)) {
      return { ok: false, message: 'Configuration hors contrat : entrée « data » invalide.' };
    }
    const entry = item as Record<string, unknown>;
    for (const key of Object.keys(entry)) {
      if (key !== 'label' && key !== 'value') {
        return { ok: false, message: 'Configuration hors contrat : clé inconnue dans « data ».' };
      }
    }
    if (typeof entry.label !== 'string') {
      return { ok: false, message: 'Configuration hors contrat : « label » (chaîne) manquant.' };
    }
    if (typeof entry.value !== 'number' || !Number.isFinite(entry.value)) {
      return { ok: false, message: 'Configuration hors contrat : « value » (nombre fini) manquant.' };
    }
    data.push({ label: entry.label, value: entry.value });
  }
  return { ok: true, data };
}

const parsed = computed<ParsedChart>(() => parseChart(props.kind, props.config));

/** Résumé textuel accessible : libellés et valeurs accompagnent le graphique. */
const summary = computed<string>(() => {
  const p = parsed.value;
  if (!p.ok) return '';
  return p.data.map((entry) => `${entry.label} : ${entry.value}`).join(' · ');
});

/** Attribut de type du widget (convention `data-widget`). */
const rootKind = computed<string>(() => (parsed.value.ok ? (props.kind === 'pie' ? 'pie' : 'bar') : 'chart'));

const canvas = ref<HTMLElement | null>(null);
const chart = shallowRef<EChartsType | null>(null);

/** Thème de l'application : `main.ts` force `dark` sur `<html>`. */
function isDark(): boolean {
  return document.documentElement.classList.contains('dark');
}

function palette(dark: boolean): { text: string; muted: string; border: string; accent: string } {
  return dark
    ? { text: '#e8eaed', muted: '#9aa1ab', border: '#2a2e33', accent: '#8b9bff' }
    : { text: '#1f2328', muted: '#59636e', border: '#d1d9e0', accent: '#4c6ef5' };
}

/** Option ECharts — aucune fonction nulle part (DEC-4) : les libellés de données ne sont
 *  rendus que comme texte (infobulles richText, formateur par défaut). */
function buildOption(p: { ok: true; data: ChartDatum[] }, kind: 'bar' | 'pie'): Record<string, unknown> {
  const colors = palette(isDark());
  const tooltip = { trigger: 'item', renderMode: 'richText' };
  if (kind === 'pie') {
    return {
      tooltip,
      legend: { bottom: 0, textStyle: { color: colors.text } },
      series: [
        {
          type: 'pie',
          radius: ['38%', '62%'],
          data: p.data.map((entry) => ({ name: entry.label, value: entry.value })),
          label: { color: colors.text },
          itemStyle: { borderColor: colors.border },
        },
      ],
    };
  }
  return {
    tooltip,
    // echarts 6 déprécie `grid.containLabel` (warning ; containment via plugin legacy ou
    // `grid.outerBounds` — à trancher en suivi). Marges explicites, défilement interne.
    grid: { left: 8, right: 16, top: 16, bottom: 8 },
    xAxis: {
      type: 'category',
      data: p.data.map((entry) => entry.label),
      // `interval: 0` : tous les libellés sont rendus — l'intervalle automatique d'echarts
      // les masque quand la mesure ne « rentre » pas (et le widget doit rendre chaque
      // libellé de données, comme son résumé textuel).
      axisLabel: { color: colors.muted, interval: 0 },
      axisLine: { lineStyle: { color: colors.border } },
    },
    yAxis: {
      type: 'value',
      axisLabel: { color: colors.muted },
      splitLine: { lineStyle: { color: colors.border } },
    },
    series: [
      {
        type: 'bar',
        data: p.data.map((entry) => entry.value),
        itemStyle: { color: colors.accent },
      },
    ],
  };
}

function teardown(): void {
  chart.value?.dispose();
  chart.value = null;
}

/** Monte ECharts à la demande (import dynamique), puis (ré)applique l'option. Une forme
 *  invalide ne monte jamais de graphique : uniquement l'emplacement d'erreur. */
async function ensureChart(): Promise<void> {
  const p = parsed.value;
  if (!p.ok) {
    teardown();
    return;
  }
  const kind: 'bar' | 'pie' = props.kind === 'pie' ? 'pie' : 'bar';
  if (chart.value !== null) {
    chart.value.setOption(buildOption(p, kind), true);
    return;
  }
  if (canvas.value === null) return;
  const core = await import('echarts/core');
  const { BarChart, PieChart } = await import('echarts/charts');
  const { GridComponent, LegendComponent, TooltipComponent } = await import('echarts/components');
  const { SVGRenderer } = await import('echarts/renderers');
  // Liste blanche des types de série et des composants — jamais le bundle complet.
  core.use([BarChart, PieChart, GridComponent, TooltipComponent, LegendComponent, SVGRenderer]);
  if (chart.value !== null || canvas.value === null) return; // un ensureChart parallèle a monté.
  // Le conteneur n'a pas de taille intrinsèque (cellule de grille) : replis fixes pour que
  // ECharts puisse mesurer (jsdom et première mesure comprises).
  const el = canvas.value;
  // echarts 6 : `init(dom, opts)` — renderer et taille passent en SECOND argument ; un
  // troisième argument est ignoré (« Renderer 'undefined' is not imported »).
  const instance = core.init(el, {
    renderer: 'svg',
    width: el.clientWidth || 320,
    height: el.clientHeight || 220,
  });
  instance.setOption(buildOption(p, kind));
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
  <div class="chart-widget" :data-widget="rootKind">
    <div v-if="!parsed.ok" data-test="chart-error" class="chart-widget__error" role="alert">
      {{ parsed.message }}
    </div>
    <template v-else>
      <div ref="canvas" data-test="chart" class="chart-widget__canvas"></div>
      <p data-test="chart-summary" class="chart-widget__summary">{{ summary }}</p>
    </template>
  </div>
</template>

<style scoped>
.chart-widget {
  display: flex;
  flex-direction: column;
  min-width: 0;
  height: 100%;
}

.chart-widget__canvas {
  flex: 1;
  min-height: 220px;
  min-width: 0;
}

.chart-widget__summary {
  margin: 8px 0 0;
  font-size: 12px;
  color: var(--muted, #59636e);
  overflow-wrap: anywhere;
}

.chart-widget__error {
  padding: 12px;
  color: var(--err, #cf222e);
  font-size: 13px;
  overflow-wrap: anywhere;
}
</style>