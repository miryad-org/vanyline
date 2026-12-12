<script setup lang="ts">
import { computed, provide } from 'vue';
import type { DashboardView, Widget } from '@vanyline/protocol';
import { canMount, lookup, type MountContext } from './widgetRegistry';
import WidgetFrame from './WidgetFrame.vue';
import { dashboardEventsKey, type DashboardEvents } from './WidgetFrame.vue';
import { MD_MIN_WIDTH, useViewportWidth } from './viewport';

/** Moteur de rendu d'un tableau (`DashboardRenderer.sdd`) : place chaque widget sur la
 *  grille de 12 colonnes (ou en pile sous 768 px) et le monte dans un cadre qui isole ses
 *  erreurs. Aucune donnée n'est lue ici (les widgets prennent leurs données de
 *  `useDashboardData`) ; aucune requête, aucun secret, aucun script. Le moteur ne connaît
 *  que le registre — jamais un widget de domaine importé ou nommé. */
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
  gridAutoRows: '96px',
  gap: '12px',
  minWidth: '0',
}));

function cellStyle(widget: Widget): Record<string, string> {
  if (!wide.value) return { gridColumn: '1 / -1' };
  return {
    gridColumn: `${widget.x + 1} / span ${widget.w}`,
    gridRow: `${widget.y + 1} / span ${widget.h}`,
  };
}
</script>

<template>
  <div class="dashboard-renderer" style="height: 100%; min-width: 0; overflow: hidden">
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