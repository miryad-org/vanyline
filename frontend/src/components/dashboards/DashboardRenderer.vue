<script setup lang="ts">
import { computed, provide } from 'vue';
import type { DashboardView, Widget } from '@vanyline/protocol';
import { canMount, lookup, type MountContext } from './widgetRegistry';
import WidgetFrame from './WidgetFrame.vue';
import { dashboardEventsKey, type DashboardEvents } from './WidgetFrame.vue';
import { MD_MIN_WIDTH, useViewportWidth } from './viewport';

/** Moteur de rendu d'un tableau (`DashboardRenderer.sdd`) : place chaque widget sur la
 *  grille de 12 colonnes (ou en pile sous 768 px) et le monte dans un cadre qui isole ses
 *  erreurs. Le moteur est LUI-MÊME la région de contenu qui défile en interne (une grille
 *  plus haute que la zone doit pouvoir défiler) ; la page ne défile jamais. Aucune donnée
 *  n'est lue ici (les widgets prennent leurs données de `useDashboardData`) ; aucune
 *  requête, aucun secret, aucun script. Le moteur ne connaît que le registre — jamais un
 *  widget de domaine importé ou nommé. */
const props = defineProps<{
  dashboard: DashboardView;
  /** Contexte de l'écran (`{ project?, sandbox? }`), fourni par l'écran. */
  context: MountContext;
}>();

const width = useViewportWidth();
/** Grille de 12 colonnes à partir de 768 px ; une colonne en dessous. */
const wide = computed(() => width.value >= MD_MIN_WIDTH);

/** Canal d'événements du tableau : le relais de `turn-finished` de `ChatWidget` remonte
 *  ici ; l'écran (`DashboardScreen`) branche les écouteurs. Le moteur ne connaît aucun
 *  widget — seul le canal, neutre, traverse. */
const turnFinishedListeners = new Set<() => void>();
const events: DashboardEvents = {
  onTurnFinished(listener) {
    turnFinishedListeners.add(listener);
    return () => {
      turnFinishedListeners.delete(listener);
    };
  },
  emitTurnFinished() {
    for (const listener of [...turnFinishedListeners]) listener();
  },
};
provide(dashboardEventsKey, events);

/** Sous 768 px : une colonne, dans l'ordre `y` puis `x`. */
const ordered = computed<Widget[]>(() => {
  const widgets = [...props.dashboard.widgets];
  if (wide.value) return widgets;
  return widgets.sort((a, b) => a.y - b.y || a.x - b.x);
});

/** Ce que le moteur place pour un widget : le composant du registre, ou un message
 *  d'emplacement d'erreur (type inconnu du registre ou contexte manquant, `FR-4`). */
const placed = computed(() =>
  ordered.value.map((widget) => {
    const entry = lookup(widget.type);
    if (entry === undefined || !canMount(widget.type, props.context)) {
      return { widget, component: null, error: `widget non pris en charge : ${widget.type}` };
    }
    return { widget, component: entry.component, error: undefined };
  }),
);

const gridStyle = computed(() => ({
  display: 'grid',
  gridTemplateColumns: wide.value ? 'repeat(12, minmax(0, 1fr))' : 'minmax(0, 1fr)',
  // La pile ne porte PAS les lignes automatiques de 96 px : chaque cellule a la
  // hauteur de son contenu, `h` n'étant qu'un minimum (Must « Pile »). La grille
  // large garde ses lignes de 96 px (Must « Grille »).
  gridAutoRows: wide.value ? '96px' : 'auto',
  gap: '12px',
  minWidth: '0',
}));

/** Hauteur minimale d'une cellule en pile : `h` lignes de 96 px espacées de 12 px,
 *  soit `h` × 96 + (`h` − 1) × 12 px, avec `h` ≥ 1 — la cellule grandit ensuite
 *  avec son contenu (Must « Pile »). */
function stackMinHeight(widget: Widget): string {
  const rows = Math.max(1, widget.h);
  return `${rows * 96 + (rows - 1) * 12}px`;
}

function cellStyle(widget: Widget): Record<string, string> {
  if (!wide.value) {
    return {
      gridColumn: '1 / -1',
      display: 'flex',
      flexDirection: 'column',
      minHeight: stackMinHeight(widget),
    };
  }
  return {
    gridColumn: `${widget.x + 1} / span ${widget.w}`,
    gridRow: `${widget.y + 1} / span ${widget.h}`,
  };
}

/** En pile, le cadre prend `flex: 1` dans sa cellule : il occupe au moins le
 *  minimum `h`, puis prend la hauteur de son contenu — le `height: 100%` du cadre
 *  ne résout rien sur une ligne automatique. En grille large, rien de plus : le
 *  rendu existant ne change pas. */
const frameStyle = computed(() => (wide.value ? {} : { flex: '1' }));
</script>

<template>
  <div
    class="dashboard-renderer"
    style="height: 100%; min-width: 0; overflow-y: auto; overflow-x: hidden; min-height: 0"
  >
    <p v-if="dashboard.widgets.length === 0" data-test="dashboard-empty" class="dashboard-renderer__empty">
      Ce tableau ne contient aucun widget.
    </p>
    <div v-else data-test="dashboard-grid" :style="gridStyle">
      <div
        v-for="{ widget, component, error } in placed"
        :key="widget.id"
        data-test="widget-cell"
        :data-widget-id="widget.id"
        :style="cellStyle(widget)"
      >
        <WidgetFrame
          :widget="widget"
          :context="context"
          :component="component"
          :dashboard-id="dashboard.id"
          :error="error"
          :style="frameStyle"
        />
      </div>
    </div>
  </div>
</template>

<style scoped>
.dashboard-renderer {
  background: var(--bg);
}

.dashboard-renderer__empty {
  padding: 24px;
  color: var(--muted);
  font-size: 13px;
}
</style>