<script setup lang="ts">
import { computed, inject, provide, ref } from 'vue';
import type { DashboardView, Widget } from '@vanyline/protocol';
import { createAttachments, type AttachmentsRegistry } from '@vanyline/ui';
import { canMount, lookup, type MountContext } from './widgetRegistry';
import WidgetFrame from './WidgetFrame.vue';
import { dashboardEventsKey, type DashboardEvents } from './WidgetFrame.vue';
import { MD_MIN_WIDTH, useViewportWidth } from './viewport';
import { CHAT_WIDGET_TYPE } from '../sendToAssistant';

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

// --- Registre des pièces jointes du tableau (sendToAssistant.sdd, Handles) -----
// Fourni quand le tableau contient un widget `chat` et qu'aucun registre n'est
// déjà fourni : dans l'IDE c'est IdeShell qui fournit `ide-attachments` (ce
// provide ne s'y substitue pas). `open-assistant` amène le premier widget chat à
// l'écran. Le type du widget est cité via la constante du composable — le moteur
// n'importe aucun widget ni ne connaît leur contenu (`DashboardRenderer.sdd`,
// Must not) ; la détection se fait sur la DEFINITION du tableau, au montage.
const rootEl = ref<HTMLElement | null>(null);
const registreDejaFourni = inject<AttachmentsRegistry | null>('ide-attachments', null);
if (
  registreDejaFourni === null &&
  props.dashboard.widgets.some((w) => w.type === CHAT_WIDGET_TYPE)
) {
  provide('ide-attachments', createAttachments());
  provide('open-assistant', () => {
    const chat = props.dashboard.widgets.find((w) => w.type === CHAT_WIDGET_TYPE);
    if (chat === undefined) return;
    // La cellule du premier widget chat (ordre de la definition), amenée à
    // l'écran par le défilement le plus court.
    const cellule = [...(rootEl.value?.querySelectorAll('[data-widget-id]') ?? [])].find(
      (element) => element.getAttribute('data-widget-id') === chat.id,
    );
    cellule?.scrollIntoView({ block: 'nearest' });
  });
}

/** Sous 768 px : une colonne, dans l'ordre `y` puis `x` — sauf une disposition en
 *  colonnes (`DashboardRenderer.sdd`, Scenario `colonnes indépendantes`), qui
 *  s'empile colonne par colonne : ordre `x` puis `y`. */
const ordered = computed<Widget[]>(() => {
  const widgets = [...props.dashboard.widgets];
  if (wide.value) return widgets;
  const cols = colonnes.value;
  if (cols !== null) return cols.flatMap((col) => col.widgets);
  return widgets.sort((a, b) => a.y - b.y || a.x - b.x);
});

/** Un groupe de la disposition en colonnes (`DashboardRenderer.sdd`, Scenario
 *  `colonnes indépendantes`, 2026-12-24) : les widgets de même `x` et même `w`,
 *  empilés dans l'ordre `y`. */
interface ColumnGroup {
  x: number;
  w: number;
  widgets: Widget[];
}

/** Disposition en colonnes : `null` sauf si les intervalles `[x, x+w)` des widgets
 *  forment au moins deux groupes disjoints, chacun composé de widgets de même `x` et
 *  même `w` — toute autre disposition garde la grille actuelle. Chaque groupe est
 *  rendu comme une colonne empilée dans l'ordre `y`, à la hauteur de son contenu :
 *  la hauteur d'un widget d'une colonne ne crée aucun vide dans l'autre. */
const colonnes = computed<ColumnGroup[] | null>(() => {
  const groupes = new Map<string, ColumnGroup>();
  for (const widget of props.dashboard.widgets) {
    const cle = `${widget.x}/${widget.w}`;
    const existant = groupes.get(cle);
    if (existant !== undefined) existant.widgets.push(widget);
    else groupes.set(cle, { x: widget.x, w: widget.w, widgets: [widget] });
  }
  if (groupes.size < 2) return null;
  const tries = [...groupes.values()].sort((a, b) => a.x - b.x);
  let borne = Number.NEGATIVE_INFINITY;
  for (const groupe of tries) {
    // Intervalles `[x, x+w)` disjoints : un groupe qui empiète sur le précédent
    // n'est pas une disposition en colonnes.
    if (groupe.x < borne) return null;
    borne = groupe.x + groupe.w;
    groupe.widgets.sort((a, b) => a.y - b.y || a.x - b.x);
  }
  return tries;
});

/** Ce que le moteur place pour un widget : le composant du registre, ou un message
 *  d'emplacement d'erreur (type inconnu du registre ou contexte manquant, `FR-4`).
 *  `fill` vient du registre (`widgetRegistry.sdd`, `Exposes`) : les types sans
 *  hauteur propre reçoivent une hauteur fixe (Must « Grille » et « Pile »). */
function place(widget: Widget) {
  const entry = lookup(widget.type);
  if (entry === undefined || !canMount(widget.type, props.context)) {
    return { widget, component: null, error: `widget non pris en charge : ${widget.type}`, fill: false };
  }
  return { widget, component: entry.component, error: undefined, fill: entry.fill };
}

const placed = computed(() => ordered.value.map(place));

const gridStyle = computed(() => ({
  display: 'grid',
  gridTemplateColumns: wide.value ? 'repeat(12, minmax(0, 1fr))' : 'minmax(0, 1fr)',
  // Hauteur au contenu (Must « Grille » et « Pile », 2026-12-23) : les lignes ont la
  // hauteur de leur CONTENU — jamais de lignes automatiques de 96 px, en grille comme
  // en pile. En grille large, les widgets sont alignés en haut.
  gridAutoRows: 'auto',
  gap: '12px',
  minWidth: '0',
  ...(wide.value ? { alignItems: 'start' } : {}),
}));

/** Hauteur fixe d'un type `fill` (`widgetRegistry.sdd`, `Exposes`) : `h` × 96 +
 *  (`h` − 1) × 12 px, avec `h` ≥ 1 (Must « Grille » et « Pile »). */
function fixedHeight(widget: Widget): string {
  const rows = Math.max(1, widget.h);
  return `${rows * 96 + (rows - 1) * 12}px`;
}

/** Rangs des `y` distincts : les lignes de grille sont ces rangs — aucune ligne
 *  vide, donc aucun vide (Must « Grille », 2026-12-23). */
const rowRanks = computed<number[]>(() =>
  [...new Set(props.dashboard.widgets.map((w) => w.y))].sort((a, b) => a - b),
);

/** Ligne d'un widget : rang de son `y`, portant les rangs dont le `y` tombe dans
 *  `[y, y+h)` (Must « Grille », 2026-12-23 — `y` et `h` ne servent qu'à l'ordre et
 *  au chevauchement vertical). */
function gridRowFor(widget: Widget): string {
  const ranks = rowRanks.value;
  const start = ranks.indexOf(widget.y);
  let end = start;
  for (let i = start; i < ranks.length; i++) {
    const rank = ranks[i];
    if (rank !== undefined && rank < widget.y + widget.h) end = i;
  }
  return `${start + 1} / span ${end - start + 1}`;
}

/** Style d'une cellule : `x`, `w` placent les colonnes ; en grille large, `y` et `h`
 *  donnent le rang et l'étendue. Aucun type non `fill` n'a de hauteur imposée ni de
 *  minimum (hauteur au contenu) ; un type `fill` a la hauteur fixe `fixedHeight`.
 *  En disposition en colonnes (`colonnes indépendantes`), la cellule est une pile à
 *  la hauteur de son contenu — aucun rang de grille, donc aucun vide croisé entre
 *  colonnes. */
function cellStyle(widget: Widget, fill: boolean): Record<string, string> {
  const height: Record<string, string> = fill ? { height: fixedHeight(widget) } : {};
  if (!wide.value) {
    return {
      gridColumn: '1 / -1',
      display: 'flex',
      flexDirection: 'column',
      ...height,
    };
  }
  if (colonnes.value !== null) {
    return {
      display: 'flex',
      flexDirection: 'column',
      ...height,
    };
  }
  return {
    gridColumn: `${widget.x + 1} / span ${widget.w}`,
    gridRow: gridRowFor(widget),
    ...height,
  };
}

/** Style de la rangée de colonnes (`colonnes indépendantes`) : les colonnes sont
 *  côte à côte, chacune à la hauteur de son contenu. */
const colonnesStyle = computed(() => ({
  display: 'flex',
  gap: '12px',
  alignItems: 'flex-start',
  minWidth: '0',
}));

/** Style d'une colonne : largeur proportionnelle au `w` du groupe. */
function colonneStyle(colonne: ColumnGroup): Record<string, string> {
  return {
    flex: `${colonne.w} 1 0%`,
    minWidth: '0',
    display: 'flex',
    flexDirection: 'column',
    gap: '12px',
  };
}

/** En pile et en colonnes, le cadre prend `flex: 1` dans sa cellule : il prend la
 *  hauteur de son contenu (ou la hauteur fixe d'un type `fill`) — le `height: 100%`
 *  du cadre ne résout rien sur une ligne automatique. En grille large, rien de plus. */
const frameStyle = computed(() =>
  !wide.value || colonnes.value !== null ? { flex: '1' } : {},
);
</script>

<template>
  <div
    ref="rootEl"
    class="dashboard-renderer"
    style="height: 100%; min-width: 0; overflow-y: auto; overflow-x: hidden; min-height: 0"
  >
    <p v-if="dashboard.widgets.length === 0" data-test="dashboard-empty" class="dashboard-renderer__empty">
      Ce dashboard ne contient aucun widget.
    </p>
    <div
      v-else-if="wide && colonnes !== null"
      data-test="dashboard-columns"
      :style="colonnesStyle"
    >
      <div
        v-for="colonne in colonnes"
        :key="`${colonne.x}/${colonne.w}`"
        data-test="dashboard-column"
        :style="colonneStyle(colonne)"
      >
        <div
          v-for="entree in colonne.widgets.map(place)"
          :key="entree.widget.id"
          data-test="widget-cell"
          :data-widget-id="entree.widget.id"
          :style="cellStyle(entree.widget, entree.fill)"
        >
          <WidgetFrame
            :widget="entree.widget"
            :context="context"
            :component="entree.component"
            :dashboard-id="dashboard.id"
            :error="entree.error"
            :style="frameStyle"
          />
        </div>
      </div>
    </div>
    <div v-else data-test="dashboard-grid" :style="gridStyle">
      <div
        v-for="{ widget, component, error, fill } in placed"
        :key="widget.id"
        data-test="widget-cell"
        :data-widget-id="widget.id"
        :style="cellStyle(widget, fill)"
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