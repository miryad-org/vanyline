<script setup lang="ts">
// Contrat : ./shell.sdd. Enveloppe le ContextChat fourni par l'écran appelant.
import { computed, onBeforeUnmount, onMounted, provide, ref } from 'vue';
import { chatHeaderTarget } from '@vanyline/ui';

// `shown` : masquage qui garde le slot monté (le chat n'est pas détruit). Le panneau le porte
// lui-même : masqué, il ne doit plus se déclarer plein largeur, sinon la règle `:has` du bloc
// global cache aussi le contenu de l'écran (shell.sdd, Scenario fermer_en_plein_largeur).
withDefaults(defineProps<{ open: boolean; title: string; shown?: boolean }>(), { shown: true });
const emit = defineEmits<{ close: [] }>();

/** Emplacement d'en-tête du chat (`shell.sdd`, Scenario
 *  `emplacement d'en-tête de l'assistant`) : un élément situé juste après le
 *  titre du panneau, fourni sous la clé `chatHeaderTarget` de
 *  `@vanyline/ui` — le `ChatSession` du slot y téléporte son indicateur de
 *  statistiques de session. Une ref : l'élément n'existe qu'après le rendu
 *  de l'en-tête. */
const chatHeaderEl = ref<HTMLElement | null>(null);
provide(chatHeaderTarget, chatHeaderEl);

const STORAGE_WIDTH = 'vanyline.assistant.width';
const STORAGE_FULL = 'vanyline.assistant.full';
/** Largeur par défaut de la colonne (la valeur CSS 340 px n'est qu'un repli). */
const DEFAULT_WIDTH = 340;
const MIN_WIDTH = 280;
/** La colonne ne dépasse jamais 60 % de la fenêtre. */
const MAX_FRACTION = 0.6;
/** Pas de réglage au clavier (flèches gauche/droite). */
const ARROW_STEP = 16;
/** Breakpoint `md` : à partir de ici la colonne est redimensionnable. */
const MD_MIN_WIDTH = 768;

/** 60 % de la fenêtre courante, au moins `MIN_WIDTH`. */
function maxWidthPx(): number {
  return Math.max(MIN_WIDTH, Math.floor(MAX_FRACTION * window.innerWidth));
}

/** Relit la largeur mémorisée. Stockage absent, refusé, illisible ou hors bornes
 *  vaut la largeur par défaut — jamais une erreur. */
function readStoredWidth(): number {
  let raw: string | null;
  try {
    raw = localStorage.getItem(STORAGE_WIDTH);
  } catch {
    return DEFAULT_WIDTH;
  }
  if (raw === null) return DEFAULT_WIDTH;
  const value = Number(raw);
  if (!Number.isFinite(value) || value < MIN_WIDTH || value > maxWidthPx()) return DEFAULT_WIDTH;
  return Math.round(value);
}

/** Relit l'état plein mémorisé ; toute valeur inattendue vaut « pas plein ». */
function readStoredFull(): boolean {
  try {
    return localStorage.getItem(STORAGE_FULL) === 'true';
  } catch {
    return false;
  }
}

const width = ref(readStoredWidth());
const full = ref(readStoredFull());
const isMd = ref(window.innerWidth >= MD_MIN_WIDTH);
const viewport = ref(window.innerWidth);
const handleEl = ref<HTMLElement | null>(null);

function onResize(): void {
  isMd.value = window.innerWidth >= MD_MIN_WIDTH;
  viewport.value = window.innerWidth;
}

/** Borne la largeur entre 280 px et 60 % de la fenêtre courante. */
function clampWidth(value: number): number {
  const max = Math.max(MIN_WIDTH, Math.floor(MAX_FRACTION * viewport.value));
  return Math.min(Math.max(value, MIN_WIDTH), max);
}

function setWidth(value: number): void {
  const next = clampWidth(value);
  if (next === width.value) return;
  width.value = next;
  try {
    localStorage.setItem(STORAGE_WIDTH, String(next));
  } catch {
    // Stockage refusé : la largeur ne sera pas relue au prochain chargement.
  }
}

function toggleFull(): void {
  full.value = !full.value;
  try {
    localStorage.setItem(STORAGE_FULL, full.value ? 'true' : 'false');
  } catch {
    // Stockage refusé : l'état ne sera pas relu au prochain chargement.
  }
}

// Glissement à la souris : pointerdown sur la poignée, puis move/up écoutés sur
// window. Quand le navigateur implémente setPointerCapture, les événements sont
// rétrooutés sur la poignée qui remonment quand même jusqu'à window ; jsdom
// n'implémente pas la capture, l'appel est gardé.
let dragging = false;
let dragStartX = 0;
let dragStartWidth = 0;

function onPointerDown(event: PointerEvent): void {
  if (event.button !== 0) return;
  dragging = true;
  dragStartX = event.clientX;
  dragStartWidth = width.value;
  if (handleEl.value && typeof handleEl.value.setPointerCapture === 'function') {
    handleEl.value.setPointerCapture(event.pointerId);
  }
  window.addEventListener('pointermove', onPointerMove);
  window.addEventListener('pointerup', onPointerUp);
}

function onPointerMove(event: PointerEvent): void {
  if (!dragging) return;
  // Le panneau est à droite : tirer vers la gauche l'élargit.
  setWidth(dragStartWidth + (dragStartX - event.clientX));
}

function onPointerUp(event: PointerEvent): void {
  if (!dragging) return;
  dragging = false;
  window.removeEventListener('pointermove', onPointerMove);
  window.removeEventListener('pointerup', onPointerUp);
  const el = handleEl.value;
  if (el && typeof el.hasPointerCapture === 'function' && el.hasPointerCapture(event.pointerId)) {
    el.releasePointerCapture(event.pointerId);
  }
}

function onKeydown(event: KeyboardEvent): void {
  if (event.key === 'ArrowLeft') {
    event.preventDefault();
    // Panneau à droite : la flèche gauche l'élargit.
    setWidth(width.value + ARROW_STEP);
  } else if (event.key === 'ArrowRight') {
    event.preventDefault();
    setWidth(width.value - ARROW_STEP);
  }
}

onMounted(() => window.addEventListener('resize', onResize));
onBeforeUnmount(() => {
  window.removeEventListener('resize', onResize);
  window.removeEventListener('pointermove', onPointerMove);
  window.removeEventListener('pointerup', onPointerUp);
});

/** Largeur inline pilotée par l'état (à partir de md, hors plein largeur) ; la
 *  valeur CSS 340 px de la règle @media n'est qu'un repli. */
const panelStyle = computed((): Record<string, string> => {
  if (!isMd.value || full.value) return {};
  return { width: `${width.value}px` };
});
</script>

<template>
  <aside
    v-if="open"
    v-show="shown"
    class="assistant-panel"
    :class="{ 'assistant-panel--full': full && shown }"
    :style="panelStyle"
    role="complementary"
    :aria-label="title"
  >
    <div
      v-if="isMd && !full"
      ref="handleEl"
      class="assistant-panel-handle"
      role="separator"
      aria-orientation="vertical"
      tabindex="0"
      :aria-valuenow="width"
      @pointerdown="onPointerDown"
      @keydown="onKeydown"
    />
    <header class="assistant-panel-head">
      <!-- Le titre occupe son conteneur à gauche ; le groupe d'actions (agrandissement
           + croix) est collé à droite (shell.sdd « commandes de fenêtre de l'assistant »). -->
      <div class="assistant-panel-head-main">
        <span class="assistant-panel-title">{{ title }}</span>
        <!-- Emplacement d'en-tête du chat (`shell.sdd`, Scenario
             `emplacement d'en-tête de l'assistant`) : juste après le titre, il
             reçoit — fourni sous la clé `chatHeaderTarget` — l'indicateur de
             statistiques que le `ChatSession` du slot y téléporte. -->
        <span ref="chatHeaderEl" class="assistant-panel-chat-header" />
      </div>
      <!-- « commandes de fenêtre de l'assistant » (shell.sdd) : le bouton d'agrandissement
           est une ICÔNE collée à la croix de fermeture — les deux forment le groupe à
           droite de l'en-tête (titre à gauche). -->
      <div class="assistant-panel-head-actions">
        <button
          v-if="isMd"
          type="button"
          class="assistant-panel-full"
          :aria-pressed="full"
          :aria-label="full ? 'Largeur réduite' : 'Plein largeur'"
          :title="full ? 'Largeur réduite' : 'Plein largeur'"
          @click="toggleFull"
        >
          <svg
            v-if="!full"
            data-icon="expand"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.8"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
            focusable="false"
          >
            <path d="M15 3h6v6M9 21H3v-6M21 3l-7 7M3 21l7-7" />
          </svg>
          <svg
            v-else
            data-icon="restore"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.8"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
            focusable="false"
          >
            <path d="M4 14h6v6M20 10h-6V4M14 10l7-7M3 21l7-7" />
          </svg>
        </button>
        <button type="button" class="assistant-panel-close" aria-label="Fermer" @click="emit('close')">
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true" focusable="false">
            <path d="M6 6l12 12M18 6L6 18" />
          </svg>
        </button>
      </div>
    </header>
    <div class="assistant-panel-body">
      <slot />
    </div>
  </aside>
</template>

<style scoped>
/* Colonne redimensionnable à partir de md (768 px) ; feuille plein écran en
   dessous, au-dessus du contenu, la barre d'onglets restant accessible. */
.assistant-panel {
  position: relative;
  display: flex;
  flex-direction: column;
  min-height: 0;
  background: var(--surface);
  color: var(--text);
  font-family: var(--font-sans);
  font-size: 13px;
}
.assistant-panel-head {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  min-height: var(--ctl-h);
  padding: 4px 8px 4px 12px;
  border-bottom: 1px solid var(--border);
}
/* Conteneur du titre à gauche de l'en-tête : il cède la place au groupe d'actions. */
.assistant-panel-head-main {
  flex: 1;
  min-width: 0;
}
.assistant-panel-title {
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
/* Emplacement d'en-tête du chat (`shell.sdd`) : juste après le titre, il
   reçoit l'indicateur de statistiques que le `ChatSession` du slot y
   téléporte. Couleurs héritées (aucune en dur — Must). */
.assistant-panel-chat-header {
  display: inline-flex;
  margin-left: 8px;
  min-width: 0;
  vertical-align: middle;
}
/* Groupe d'actions à droite de l'en-tête : l'agrandissement est collé à la croix
   (shell.sdd « commandes de fenêtre de l'assistant »). */
.assistant-panel-head-actions {
  flex: none;
  display: inline-flex;
  align-items: center;
  gap: 4px;
}
/* Poignée de redimensionnement sur le bord gauche de la colonne (md et plus). */
.assistant-panel-handle {
  position: absolute;
  top: 0;
  bottom: 0;
  left: 0;
  width: 6px;
  margin-left: -3px;
  cursor: col-resize;
  touch-action: none;
}
.assistant-panel-handle:hover {
  background: var(--accent-bg);
}
.assistant-panel-handle:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: -2px;
}
/* Bouton « Plein largeur » / « Largeur réduite » : icône (même boîte que la croix),
   nommée par `aria-label` et `title` selon l'état. */
.assistant-panel-full {
  appearance: none;
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: var(--ctl-h);
  height: var(--ctl-h);
  padding: 0;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: transparent;
  color: var(--muted);
  cursor: pointer;
}
.assistant-panel-full svg {
  width: 16px;
  height: 16px;
}
.assistant-panel-full:hover {
  color: var(--text);
  background: var(--surface-2);
}
.assistant-panel-full[aria-pressed='true'] {
  color: var(--accent-text);
  background: var(--accent-bg);
  border-color: var(--accent);
}
.assistant-panel-full:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: -2px;
}
.assistant-panel-close {
  appearance: none;
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: var(--ctl-h);
  height: var(--ctl-h);
  padding: 0;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: var(--muted);
  cursor: pointer;
}
.assistant-panel-close:hover {
  color: var(--text);
  background: var(--surface-2);
}
.assistant-panel-close:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: -2px;
}
.assistant-panel-close svg {
  width: 16px;
  height: 16px;
}
/* Le slot occupe le reste de la colonne ; le contenu défile en interne. */
.assistant-panel-body {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
}

@media (max-width: 767px) {
  .assistant-panel {
    position: fixed;
    inset: 0 0 var(--nav-h) 0;
    z-index: 20;
  }
  /* Sous md : ni poignée ni bouton (également retirés du DOM par v-if ; ici la
     défense CSS, pour qu'ils restent inaccessibles même masqués). */
  .assistant-panel-handle,
  .assistant-panel-full {
    display: none;
  }
}
@media (min-width: 768px) {
  .assistant-panel {
    width: 340px;
    flex: none;
    border-left: 1px solid var(--border);
  }
}

/* Plein largeur (md et plus) : toute la région de contenu. La largeur inline
   n'est plus posée (panelStyle) et les frères sont masqués par la règle :has
   du bloc global ci-dessous. Declaré après les @media : à spécificité égale,
   la dernière règle gagne. */
.assistant-panel--full {
  flex: 1 1 auto;
  width: auto;
  min-width: 0;
  max-width: none;
}
</style>

<style>
/* Plein largeur (md et plus) : le contenu de l'écran reste MONTÉ mais caché —
   tout frère direct du panneau cède la région de contenu. Règle globale car
   les frères n'appartiennent pas à ce composant : l'appelant n'a rien à gérer.
   Contrat : ./shell.sdd (Scenario panneau_plein_largeur). */
@media (min-width: 768px) {
  :has(> .assistant-panel--full) > :not(.assistant-panel) {
    display: none;
  }
}
</style>