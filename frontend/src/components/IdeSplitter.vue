<script setup lang="ts">
// Contrat : ./ide.sdd, section « séparateurs (IdeSplitter) » et Scenario
// `separateur_clavier_et_souris`. Séparateur SANS état propre de taille :
// `value` appartient à l'appelant, qu'il met à jour via `update:value` (valeur
// bornée à [min, max]) ; le composant ne fait que convertir les gestes (souris,
// clavier, double-clic) en valeurs bornées.
import { onBeforeUnmount, ref } from 'vue';
import { ARROW_STEP } from './ideLayoutState';

const props = withDefaults(
  defineProps<{
    /** `vertical` sépare deux colonnes (se tire en X), `horizontal` sépare
     *  deux rangées (se tire en Y). */
    orientation: 'vertical' | 'horizontal';
    /** Taille courante en px, tenue par l'appelant. */
    value: number;
    /** Basse borne en px. */
    min: number;
    /** Haute borne en px. */
    max: number;
    /** Taille restaurée par un double-clic. */
    defaultValue: number;
    /** La zone redimensionnée est APRÈS le séparateur : glisser vers la
     *  gauche / le haut l'agrandit (colonne d'assistant à droite, panneau
     *  inférieur sous le séparateur). */
    reverse?: boolean;
    /** Intitulé annoncé par `aria-label`. */
    label: string;
  }>(),
  { reverse: false },
);

const emit = defineEmits<{ 'update:value': [value: number] }>();

const handleEl = ref<HTMLElement | null>(null);
const dragging = ref(false);

/** Borne une taille entre [min, max]. */
function clamp(value: number): number {
  return Math.min(Math.max(value, props.min), props.max);
}

/** Émet une taille bornée : TOUTES les sorties passent par ici. */
function setValue(value: number): void {
  emit('update:value', clamp(value));
}

/** Position du pointeur sur l'axe de redimensionnement. */
function axisPosition(event: MouseEvent): number {
  return props.orientation === 'vertical' ? event.clientX : event.clientY;
}

/** Sens d'agrandissement : normal (tirer à droite / en bas) ou `reverse`
 *  (zone après le séparateur : tirer à gauche / en haut). */
function growSign(): number {
  return props.reverse ? -1 : 1;
}

// --- Glissement souris -------------------------------------------------------
// pointerdown capture le pointeur sur la poignée ; move/up/cancel sont ensuite
// écoutés sur la poignée (avec la capture, le navigateur les lui réachemine).
// jsdom n'implémente pas la capture : les appels sont gardés.

let dragStartAxis = 0;
let dragStartValue = 0;

function onPointerDown(event: PointerEvent): void {
  if (event.button !== 0 || dragging.value) return;
  dragging.value = true;
  dragStartAxis = axisPosition(event);
  dragStartValue = props.value;
  const el = handleEl.value;
  if (el && typeof el.setPointerCapture === 'function') {
    el.setPointerCapture(event.pointerId);
  }
  el?.addEventListener('pointermove', onPointerMove);
  el?.addEventListener('pointerup', onPointerUp);
  el?.addEventListener('pointercancel', onPointerUp);
  document.body.style.userSelect = 'none';
}

function onPointerMove(event: PointerEvent): void {
  if (!dragging.value) return;
  setValue(dragStartValue + growSign() * (axisPosition(event) - dragStartAxis));
}

function onPointerUp(event: PointerEvent): void {
  if (!dragging.value) return;
  const el = handleEl.value;
  if (el && typeof el.hasPointerCapture === 'function' && el.hasPointerCapture(event.pointerId)) {
    el.releasePointerCapture(event.pointerId);
  }
  stopDrag();
}

function stopDrag(): void {
  dragging.value = false;
  const el = handleEl.value;
  el?.removeEventListener('pointermove', onPointerMove);
  el?.removeEventListener('pointerup', onPointerUp);
  el?.removeEventListener('pointercancel', onPointerUp);
  document.body.style.userSelect = '';
}

// Contrat : les écouteurs sont retirés au démontage, même en plein glissement.
onBeforeUnmount(stopDrag);

// --- Clavier -----------------------------------------------------------------

function onKeydown(event: KeyboardEvent): void {
  const sign = growSign();
  const grow = props.orientation === 'vertical' ? 'ArrowRight' : 'ArrowDown';
  const shrink = props.orientation === 'vertical' ? 'ArrowLeft' : 'ArrowUp';
  let next: number;
  if (event.key === grow) {
    next = props.value + sign * ARROW_STEP;
  } else if (event.key === shrink) {
    next = props.value - sign * ARROW_STEP;
  } else if (event.key === 'Home') {
    next = props.min;
  } else if (event.key === 'End') {
    next = props.max;
  } else {
    return;
  }
  event.preventDefault();
  setValue(next);
}

// --- Double-clic : taille par défaut -----------------------------------------

function onDblclick(): void {
  setValue(props.defaultValue);
}
</script>

<template>
  <div
    ref="handleEl"
    class="ide-splitter"
    :class="[
      orientation === 'vertical' ? 'ide-splitter--vertical' : 'ide-splitter--horizontal',
      { 'ide-splitter--dragging': dragging },
    ]"
    role="separator"
    tabindex="0"
    :aria-orientation="orientation"
    :aria-valuenow="value"
    :aria-valuemin="min"
    :aria-valuemax="max"
    :aria-label="label"
    @pointerdown="onPointerDown"
    @keydown="onKeydown"
    @dblclick="onDblclick"
  />
</template>

<style scoped>
/* Zone de préhension de 6 px avec une ligne visible de 1 px au centre
   (contrat ide.sdd : « séparateurs de 1 px à zone de préhension de 4–6 px »).
   Couleurs exclusivement par les jetons de theme.css. */
.ide-splitter {
  position: relative;
  flex: none;
  touch-action: none;
}
.ide-splitter--vertical {
  align-self: stretch;
  width: 6px;
  cursor: col-resize;
}
.ide-splitter--horizontal {
  align-self: stretch;
  height: 6px;
  cursor: row-resize;
}
.ide-splitter::after {
  content: '';
  position: absolute;
  background: var(--border);
}
.ide-splitter--vertical::after {
  top: 0;
  bottom: 0;
  left: 50%;
  width: 1px;
  margin-left: -0.5px;
}
.ide-splitter--horizontal::after {
  left: 0;
  right: 0;
  top: 50%;
  height: 1px;
  margin-top: -0.5px;
}
/* Accent au survol, au focus et pendant le glissement. */
.ide-splitter:hover::after,
.ide-splitter:focus::after,
.ide-splitter--dragging::after {
  background: var(--accent);
}
.ide-splitter:focus {
  outline: none;
}
.ide-splitter:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: -2px;
}
</style>