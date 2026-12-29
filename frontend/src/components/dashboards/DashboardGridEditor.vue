<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue';
import type { Widget } from '@vanyline/protocol';
import { GRID_COLUMNS, MAX_WIDGETS, add, addAt, move, remove, resize } from './gridLayout';
import { WIDGET_TYPES, type WidgetType } from './widgetRegistry';

/** Mode par défaut de l'éditeur d'un tableau (`DashboardGridEditor.sdd`) : on déplace,
 *  redimensionne, ajoute et retire les tuiles sur la grille de 12 colonnes. Le composant
 *  ne possède aucune donnée et n'appelle aucune API : il rend `widgets` et émet
 *  `update:widgets`. Aucun `config` n'est exécuté ni évalué (`Must`) : le champ de
 *  configuration n'est que du texte JSON relu par `JSON.parse`. Seule la géométrie
 *  (`x`, `y`, `w`, `h`) — et le `config` par le champ prévu — change jamais d'un widget. */
const props = defineProps<{
  /** Les tuiles du tableau (rendues telles quelles, jamais mutées). */
  widgets: Widget[];
  /** Le type glissé depuis la liste d'aide (`DashboardEditor`, `Handles` « Ajouter par
   *  glisser ») : tant qu'il est déclaré, la grille suit le pointeur, montre l'aperçu
   *  de la place et ajoute la tuile à la case visée au lâcher. */
  glisse?: string | null;
}>();

const emit = defineEmits<{
  /** Le tableau après un geste, un ajout ou un retrait. */
  'update:widgets': [widgets: Widget[]];
  /** Existe-t-il un brouillon de configuration illisible sur une tuile ?
   *  (`Handles`) : saisie non enregistrée vers `DashboardEditor` — le brouillon
   *  reste attaché à sa tuile quand on en change, et empêche d'enregistrer ou de
   *  passer en mode expert. */
  invalid: [invalid: boolean];
  /** Fin du geste « ajout par glisser » (`Handles`) : le parent vide le type glissé —
   *  un nouveau glisser est alors possible. Émis aussi bien au lâcher (même hors de
   *  la grille) qu'à l'annulation (`Échap`, `pointercancel`). */
  'glisse-fin': [];
}>();

/** Hauteur fixe d'une rangée (`Handles` : une unité de `y`/`h` = 96 px). La largeur
 *  d'une colonne vient de la grille elle-même (largeur / 12). */
const ROW_HEIGHT = 96;

const surfaceRef = ref<HTMLElement | null>(null);
const selectedId = ref<string | null>(null);

// --- Gestes pointeur (souris et tactile : même canal) --------------------------------

interface Gesture {
  id: string;
  kind: 'move' | 'resize';
  startX: number;
  startY: number;
  /** Géométrie au début du geste : la tuile reprend sa place si `Échap` annule. */
  orig: { x: number; y: number; w: number; h: number };
}

const gesture = ref<Gesture | null>(null);
/** Rendu pendant le geste : la position s'aligne sur la grille sans rien émettre ;
 *  `Échap` jette ce prévisualisé (Scenario « annuler un geste »). */
const preview = ref<Widget[] | null>(null);

const displayed = computed<Widget[]>(() => preview.value ?? props.widgets);

function startGesture(event: MouseEvent, id: string, kind: Gesture['kind']): void {
  const widget = props.widgets.find((t) => t.id === id);
  if (widget === undefined) return;
  selectedId.value = id;
  gesture.value = {
    id,
    kind,
    startX: event.clientX,
    startY: event.clientY,
    orig: { x: widget.x, y: widget.y, w: widget.w, h: widget.h },
  };
  window.addEventListener('pointermove', onGestureMove);
  window.addEventListener('pointerup', onGestureUp);
  // `pointercancel` annule le geste comme `Échap` (`Handles`) : le canal est repris
  // (geste système sur le tactile), la tuile reprend sa place, aucun report.
  window.addEventListener('pointercancel', endGesture);
  window.addEventListener('keydown', onGestureKeydown);
}

function endGesture(): void {
  gesture.value = null;
  preview.value = null;
  window.removeEventListener('pointermove', onGestureMove);
  window.removeEventListener('pointerup', onGestureUp);
  window.removeEventListener('pointercancel', endGesture);
  window.removeEventListener('keydown', onGestureKeydown);
}

function onGestureMove(event: Event): void {
  const g = gesture.value;
  if (g === null) return;
  // Les gestes pointeur portent des coordonnées client (souris et tactile : même canal).
  const point = event as MouseEvent;
  const surface = surfaceRef.value;
  const colWidth = surface !== null && surface.clientWidth > 0 ? surface.clientWidth / GRID_COLUMNS : 0;
  const dx = colWidth > 0 ? Math.round((point.clientX - g.startX) / colWidth) : 0;
  const dy = Math.round((point.clientY - g.startY) / ROW_HEIGHT);
  preview.value =
    g.kind === 'move'
      ? move(props.widgets, g.id, g.orig.x + dx, g.orig.y + dy)
      : resize(props.widgets, g.id, g.orig.w + dx, g.orig.h + dy);
}

function onGestureUp(): void {
  const shown = preview.value;
  // Un geste qui ne change rien n'émet rien (`Handles`) : le rendu final du geste est
  // comparé aux tuiles telles quelles — seul un changement réel est reporté. `Échap`
  // et `pointercancel` jettent le prévisualisé : ils n'arrivent jamais ici.
  if (shown !== null && aChange(shown)) emit('update:widgets', shown);
  endGesture();
}

/** Le rendu final du geste diffère-t-il des tuiles telles quelles ? Même nombre de
 *  tuiles et même géométrie (`x`, `y`, `w`, `h`) pour chaque tuile, dans l'ordre :
 *  le geste n'a rien changé. */
function aChange(shown: Widget[]): boolean {
  if (shown.length !== props.widgets.length) return true;
  return shown.some((tuile, index) => {
    const actuelle = props.widgets[index];
    return (
      actuelle === undefined ||
      actuelle.id !== tuile.id ||
      actuelle.x !== tuile.x ||
      actuelle.y !== tuile.y ||
      actuelle.w !== tuile.w ||
      actuelle.h !== tuile.h
    );
  });
}

/** `Échap` annule le geste en cours : la tuile reprend sa place, aucun report. */
function onGestureKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape') endGesture();
}

onBeforeUnmount(endGesture);

// --- Ajout par glisser (prop `glisse`) ---------------------------------------------------

/** La case visée par le pointeur, `null` hors de la grille : les colonnes viennent
 *  de la largeur de la grille (largeur / 12) et les rangées de `ROW_HEIGHT` — même
 *  géométrie que les gestes de tuile existants. */
function caseVisee(point: MouseEvent): { x: number; y: number } | null {
  const surface = surfaceRef.value;
  if (surface === null) return null;
  const rect = surface.getBoundingClientRect();
  if (point.clientX < rect.left || point.clientX >= rect.right) return null;
  if (point.clientY < rect.top || point.clientY >= rect.bottom) return null;
  const colWidth = surface.clientWidth > 0 ? surface.clientWidth / GRID_COLUMNS : 0;
  if (colWidth <= 0) return null;
  return {
    x: Math.floor((point.clientX - rect.left) / colWidth),
    y: Math.floor((point.clientY - rect.top) / ROW_HEIGHT),
  };
}

/** Le pointeur bouge pendant le glisser : l'aperçu montre la place à la case visée,
 *  rien n'est émis ; hors de la grille, l'aperçu disparaît. */
function onGlisseMove(event: Event): void {
  const type = props.glisse;
  if (type === null || type === undefined) return;
  const casee = caseVisee(event as MouseEvent);
  preview.value = casee === null ? null : addAt(props.widgets, type, casee.x, casee.y);
}

/** Lâcher sur la grille : la tuile neuve prend la place visée, les recouvertes
 *  descendent. Un geste qui ne change rien n'émet rien (`Handles`) — à 24 tuiles,
 *  `addAt` rend le tableau tel quel. */
function onGlisseUp(): void {
  const shown = preview.value;
  if (shown !== null && aChange(shown)) emit('update:widgets', shown);
  terminerGlisse();
}

/** `Échap` annule le glisser comme un geste de tuile (`Handles`) : rien n'est ajouté. */
function onGlisseKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape') terminerGlisse();
}

/** Termine le glisser : l'aperçu est jeté, les écouteurs sont détachés et le parent
 *  est annoncé (`glisse-fin`) pour vider le type glissé. */
function terminerGlisse(): void {
  detacherGlisse();
  emit('glisse-fin');
}

function detacherGlisse(): void {
  preview.value = null;
  window.removeEventListener('pointermove', onGlisseMove);
  window.removeEventListener('pointerup', onGlisseUp);
  // `pointercancel` annule le glisser comme `Échap` (même canal que les gestes de
  // tuile : le geste système sur le tactile repris par l'OS).
  window.removeEventListener('pointercancel', terminerGlisse);
  window.removeEventListener('keydown', onGlisseKeydown);
}

// Le type glissé est déclaré par le parent (`pointerdown` sur une entrée de la liste
// d'aide) : tant qu'il l'est, la grille suit le pointeur ; vidé (`glisse-fin` consommé
// par le parent), les écouteurs se détachent — un nouveau glisser les raccroche.
watch(
  () => props.glisse,
  (type) => {
    detacherGlisse();
    if (type === null || type === undefined) return;
    window.addEventListener('pointermove', onGlisseMove);
    window.addEventListener('pointerup', onGlisseUp);
    window.addEventListener('pointercancel', terminerGlisse);
    window.addEventListener('keydown', onGlisseKeydown);
  },
);

onBeforeUnmount(detacherGlisse);

// --- Clavier (tuile sélectionnée) ------------------------------------------------------

/** Flèches : déplacer d'une case ; `Maj`+flèches : redimensionner d'une case. */
const ARROWS: Record<string, [number, number]> = {
  ArrowRight: [1, 0],
  ArrowLeft: [-1, 0],
  ArrowUp: [0, -1],
  ArrowDown: [0, 1],
};

function onTileKeydown(event: KeyboardEvent, widget: Widget): void {
  const delta = ARROWS[event.key];
  if (delta !== undefined) {
    event.preventDefault();
    const next = event.shiftKey
      ? resize(props.widgets, widget.id, widget.w + delta[0], widget.h + delta[1])
      : move(props.widgets, widget.id, widget.x + delta[0], widget.y + delta[1]);
    // « Un geste qui ne change rien n'émet rien » vaut aussi au clavier
    // (`Handles`) : une flèche en butée — la place demandée est bornée par la
    // grille — ne change aucune géométrie et n'est pas reportée.
    if (aChange(next)) emit('update:widgets', next);
    return;
  }
  if (event.key === 'Delete' || event.key === 'Suppr') {
    event.preventDefault();
    removeTile(widget.id);
  }
}

// --- Ajout et retrait -------------------------------------------------------------------

const types = Object.keys(WIDGET_TYPES) as WidgetType[];
const nouveauType = ref<WidgetType>(types[0]);
const addFull = computed(() => props.widgets.length >= MAX_WIDGETS);

function addWidget(): void {
  if (addFull.value) return;
  const next = add(props.widgets, nouveauType.value);
  const nouveau = next[next.length - 1];
  emit('update:widgets', next);
  selectedId.value = nouveau.id;
}

function removeTile(id: string): void {
  emit('update:widgets', remove(props.widgets, id));
  if (selectedId.value === id) selectedId.value = null;
}

// --- Configuration JSON de la tuile sélectionnée ------------------------------------------

/** Un brouillon de configuration illisible, attaché à sa tuile (`Handles` : « reste
 *  attaché à sa tuile quand on en change »). Seuls les brouillons ILLISIBLES sont
 *  gardés : un JSON lisible est reporté (`update:widgets`) dès la frappe. La carte
 *  n'est pas rendue directement — le champ affiche `configText`/`configError`, relu
 *  depuis le brouillon à chaque changement de sélection. */
interface Brouillon {
  /** Le texte saisi, tel quel. */
  texte: string;
  /** La raison du refus — non nulle tant que le brouillon est illisible. */
  raison: string;
}

const brouillons = new Map<string, Brouillon>();

const configText = ref('');
const configError = ref<string | null>(null);

const selected = computed<Widget | undefined>(() =>
  selectedId.value === null ? undefined : props.widgets.find((t) => t.id === selectedId.value),
);

watch(selectedId, (id) => {
  if (id === null) {
    configText.value = '';
    configError.value = null;
    return;
  }
  // Le brouillon illisible de la tuile est toujours là (`Handles`) : il reprend la
  // place du champ, sinon le champ est relu depuis le `config` de la tuile.
  const brouillon = brouillons.get(id);
  if (brouillon !== undefined) {
    configText.value = brouillon.texte;
    configError.value = brouillon.raison;
    return;
  }
  const widget = props.widgets.find((t) => t.id === id);
  configText.value = widget === undefined ? '' : JSON.stringify(widget.config, null, 2);
  configError.value = null;
});

// Tuile retirée (ou remplacée par le parent) : la sélection et son champ tombent, et
// le brouillon de la tuile retirée part avec elle (`Handles` : il lui est attaché) —
// la déclaration d'invalidité suit.
watch(
  () => props.widgets,
  (widgets) => {
    if (selectedId.value !== null && !widgets.some((t) => t.id === selectedId.value)) selectedId.value = null;
    const retires = [...brouillons.keys()].filter((id) => !widgets.some((t) => t.id === id));
    for (const id of retires) brouillons.delete(id);
    if (retires.length > 0) emit('invalid', brouillons.size > 0);
  },
);

/** JSON relu sans jamais l'exécuter ni l'évaluer (`Must`) : illisible, le champ le
 *  signale, le brouillon reste attaché à sa tuile et la saisie est déclarée
 *  invalide (`invalid`) ; valide, seul le `config` de la tuile change et le
 *  brouillon tombe. */
function onConfigInput(event: Event): void {
  const id = selectedId.value;
  if (id === null) return;
  configText.value = (event.target as HTMLTextAreaElement).value;
  let parsed: unknown;
  try {
    parsed = JSON.parse(configText.value);
  } catch {
    garderBrouillon(id, 'JSON illisible : la configuration n\'est pas reportée.');
    return;
  }
  if (parsed === null || typeof parsed !== 'object' || Array.isArray(parsed)) {
    garderBrouillon(id, 'La configuration doit être un objet JSON.');
    return;
  }
  configError.value = null;
  oublierBrouillon(id);
  emit(
    'update:widgets',
    props.widgets.map((t) => (t.id === id ? { ...t, config: parsed } : t)),
  );
}

/** Le brouillon est gardé attaché à sa tuile et la saisie déclarée invalide
 *  (`Handles`). */
function garderBrouillon(id: string, raison: string): void {
  configError.value = raison;
  brouillons.set(id, { texte: configText.value, raison });
  emit('invalid', true);
}

/** Le JSON est relu : le brouillon de la tuile tombe ; s'il n'y a plus de brouillon
 *  illisible nulle part, la saisie n'est plus déclarée invalide. */
function oublierBrouillon(id: string): void {
  if (brouillons.delete(id)) emit('invalid', brouillons.size > 0);
}

/** Titre éventuel du `config` — chaîne uniquement, jamais interprétée (comme
 *  `WidgetFrame.vue`). */
function tileTitle(widget: Widget): string | null {
  const cfg = widget.config;
  if (cfg !== null && typeof cfg === 'object' && typeof (cfg as { title?: unknown }).title === 'string') {
    return (cfg as { title: string }).title;
  }
  return null;
}
</script>

<template>
  <div data-test="dashboard-grid-editor" class="dge">
    <div class="dge__toolbar">
      <label class="dge__type-field">
        Type
        <select v-model="nouveauType" data-test="grid-add-type" class="dge__select">
          <option v-for="type in types" :key="type" :value="type">{{ type }}</option>
        </select>
      </label>
      <button type="button" data-test="grid-add" class="dge__btn" :disabled="addFull" @click="addWidget">
        Ajouter
      </button>
      <p v-if="addFull" data-test="grid-add-reason" class="dge__add-reason">
        {{ MAX_WIDGETS }} tuiles au plus — retirez une tuile pour en ajouter une.
      </p>
    </div>

    <div class="dge__body">
      <div ref="surfaceRef" data-test="grid-surface" class="dge__grid">
        <div
          v-for="widget in displayed"
          :key="widget.id"
          data-test="grid-tile"
          :data-widget-id="widget.id"
          class="dge__tile"
          :class="{ 'dge__tile--selected': widget.id === selectedId }"
          tabindex="0"
          :style="{
            gridColumn: `${widget.x + 1} / span ${widget.w}`,
            gridRow: `${widget.y + 1} / span ${widget.h}`,
          }"
          @pointerdown="selectedId = widget.id"
          @keydown="onTileKeydown($event, widget)"
        >
          <header data-test="grid-tile-head" class="dge__head" @pointerdown="startGesture($event, widget.id, 'move')">
            <span class="dge__head-type">{{ widget.type }}</span>
            <span v-if="tileTitle(widget) !== null" class="dge__head-title">{{ tileTitle(widget) }}</span>
            <button
              type="button"
              data-test="grid-tile-remove"
              class="dge__btn dge__btn--remove"
              @pointerdown.stop
              @click="removeTile(widget.id)"
            >
              Retirer
            </button>
          </header>
          <div
            data-test="grid-tile-resize"
            class="dge__resize"
            title="Redimensionner"
            aria-label="Redimensionner"
            tabindex="0"
            @pointerdown.stop="startGesture($event, widget.id, 'resize')"
          />
        </div>
      </div>

      <!-- La place du panneau est réservée en permanence (`Handles`) : la grille ne
           change JAMAIS de largeur quand une tuile est sélectionnée — le panneau est
           là dès le montage, vide tant qu'aucune tuile n'est sélectionnée. -->
      <aside data-test="grid-config-panel" class="dge__config">
        <template v-if="selected !== undefined">
          <label class="dge__config-field">
            Configuration (JSON) — {{ selected.type }}
            <textarea
              :value="configText"
              data-test="grid-config"
              class="dge__config-text"
              rows="12"
              spellcheck="false"
              @input="onConfigInput"
            />
          </label>
          <p v-if="configError !== null" data-test="grid-config-error" class="dge__config-error" role="alert">
            {{ configError }}
          </p>
        </template>
      </aside>
    </div>
  </div>
</template>

<style scoped>
.dge {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-height: 0;
  flex: 1;
}

.dge__toolbar {
  display: flex;
  align-items: end;
  gap: 8px;
  flex-wrap: wrap;
}

.dge__type-field {
  display: flex;
  flex-direction: column;
  gap: 4px;
  font-size: 12px;
  color: var(--muted);
}

.dge__select {
  height: var(--ctl-h, 32px);
  padding: 0 8px;
  font-size: 13px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--surface);
  color: var(--fg);
}

.dge__btn {
  height: var(--ctl-h, 32px);
  padding: 0 12px;
  font-size: 13px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--surface);
  color: var(--fg);
  cursor: pointer;
}

.dge__btn:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}

.dge__btn--remove {
  height: 24px;
  padding: 0 8px;
  font-size: 12px;
}

.dge__add-reason {
  margin: 0;
  font-size: 12px;
  color: var(--muted);
}

/* Corps de l'éditeur : grille + panneau côte à côte. Écran étroit (`Handles` : grille
   et panneau ne tiennent pas côte à côte), le corps s'enroule — le panneau passe sous
   la grille, qui garde toute la largeur de sa rangée. */
.dge__body {
  display: flex;
  flex-wrap: wrap;
  gap: 12px;
  flex: 1;
  min-height: 0;
}

/* Rangées de hauteur fixe (une unité de `y`/`h` = 96 px) : la grille montre le
   placement, pas le contenu. Le seuil de largeur (`flex-basis` 480 px) porte le
   repli étroit : sous seuil + interligne + panneau (300 px), le panneau s'enroule
   sous la grille, qui garde toute la largeur (`Handles`). */
.dge__grid {
  display: grid;
  grid-template-columns: repeat(12, 1fr);
  grid-auto-rows: 96px;
  flex: 1 1 480px;
  min-width: 0;
  min-height: 0;
  overflow: auto;
  border: 1px solid var(--border);
  border-radius: 8px;
  padding: 4px;
}

.dge__tile {
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--surface);
  overflow: hidden;
  outline: none;
}

.dge__tile--selected {
  border-color: var(--accent, var(--border));
  box-shadow: 0 0 0 1px var(--accent, var(--border));
}

.dge__head {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 4px 8px;
  font-size: 12px;
  border-bottom: 1px solid var(--border);
  cursor: grab;
  /* Le geste pointeur (souris et tactile) pilote la tuile : pas de défilement ni de
     sélection de texte pendant un glisser. */
  touch-action: none;
  user-select: none;
}

.dge__head-type {
  font-weight: 600;
}

.dge__head-title {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--muted);
}

/* Poignée de redimensionnement VISIBLE (`Handles` : motif de stries au jeton
   --muted, au moins 16 px — un div vide ne se voit pas). */
.dge__resize {
  margin-top: auto;
  align-self: flex-end;
  width: 16px;
  height: 16px;
  background: repeating-linear-gradient(
    135deg,
    var(--muted) 0,
    var(--muted) 2px,
    transparent 2px,
    transparent 5px
  );
  cursor: nwse-resize;
  touch-action: none;
}

/* `--accent` au survol et au focus (`Handles`) ; le focus est atteignable
   (`tabindex="0"` sur la poignée). */
.dge__resize:hover,
.dge__resize:focus {
  background: repeating-linear-gradient(
    135deg,
    var(--accent, var(--muted)) 0,
    var(--accent, var(--muted)) 2px,
    transparent 2px,
    transparent 5px
  );
}

/* Pointeur grossier (`Handles`) : la poignée vaut 32 px pour viser juste au doigt. */
@media (pointer: coarse) {
  .dge__resize {
    width: 32px;
    height: 32px;
  }
}

.dge__config {
  flex: 0 0 300px;
  min-height: 0;
  overflow: auto;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.dge__config-field {
  display: flex;
  flex-direction: column;
  gap: 4px;
  font-size: 12px;
  color: var(--muted);
}

.dge__config-text {
  font-family: var(--mono, monospace);
  font-size: 12px;
  padding: 8px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--surface);
  color: var(--fg);
  resize: vertical;
}

.dge__config-error {
  margin: 0;
  padding: 8px 12px;
  font-size: 12px;
  color: var(--err);
  border: 1px solid var(--err);
  border-radius: 8px;
  overflow-wrap: anywhere;
}
</style>