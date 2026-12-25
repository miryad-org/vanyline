<script setup lang="ts">
// Contrat : ./ide.sdd, section « Coquille (IdeLayout) », « Fidélité à VS Code »,
// « Raccourcis », « Must not », le lot 0.1.1 « Barre d'activité » (Scenario
// `nouveaux outils de la barre d'activité`) et Scenarios
// `trois_zones_au_chargement`, `repli_de_la_barre_laterale`,
// `panneau_inferieur_replie`, `raccourcis_apres_repli`, `panneau_defaillant_isole`,
// `ancien_format_ignore`.
//
// Composant de MISE EN PAGE : il ne connaît ni Editor ni Terminal — chaque
// panneau est un slot. TOUS les panneaux sont rendus en permanence, les
// inactifs masqués par `v-show` (Must not : un repli ou un changement d'onglet
// ne remonte jamais un panneau). La colonne d'assistant n'est PAS ici :
// `IdeShell` la monte à droite et reçoit l'événement `toggle-assistant` ; elle
// lui passe sa largeur occupée en `reservedRight` pour que la barre latérale
// ne réduise jamais le centre sous 320 px (ide.sdd « le centre jamais sous
// 320 px », tâche F4).
import {
  computed,
  defineComponent,
  h,
  onErrorCaptured,
  onBeforeUnmount,
  onMounted,
  ref,
  watch,
} from 'vue';
import IdeSplitter from './IdeSplitter.vue';
import ErrorCard from './common/ErrorCard.vue';
import {
  BOTTOM_MAX_FRACTION,
  BOTTOM_MIN,
  LAYOUT_DEFAULT,
  SIDEBAR_MIN,
  clampBottom,
  clampSidebar,
  debounce,
  loadLayout,
  saveLayout,
  sidebarMax,
  type IdeBottomTab,
  type IdeLayoutState,
  type IdeSidebarTab,
} from './ideLayoutState';

const props = withDefaults(
  defineProps<{
    sandboxName: string;
    /** Largeur (px) occupée à droite par la colonne d'assistant : le maximum
     *  de la barre latérale laisse au centre ses 320 px en la déduisant
     *  (0 quand l'assistant est masqué ou plein largeur). */
    reservedRight?: number;
    /** La sandbox est rattachée à un projet connu (ide.sdd 0.1.1) : les
     *  quatre entrées « Workflows », « Artefacts », « Flux » et « Mémoire »
     *  de la barre d'activité n'existent QUE avec un projet. */
    hasProject?: boolean;
  }>(),
  { reservedRight: 0, hasProject: false },
);

const emit = defineEmits<{ 'toggle-assistant': [] }>();

// --- État (ideLayoutState.ts : loadLayout au setup, saveLayout debouncé) ---------

/** État mémorisé de la disposition : restauré au setup, bornes appliquées aux
 *  gestes, persistance anti-rebond à chaque changement. */
const state = ref<IdeLayoutState>(loadLayout(props.sandboxName));

// Clamp au chargement : la largeur restaurée ne peut pas dépasser le maximum
// dynamique (centre ≥ 320 px, assistant tel qu'il est). Avant l'enregistrement
// du watcher de persistance : la valeur mémorisée n'est pas réécrite ici.
state.value.sidebar.width = clampSidebar(
  state.value.sidebar.width,
  window.innerWidth,
  props.reservedRight,
);

/** Écriture temporisée (400 ms) : un drag de séparateur émet à chaque frame,
 *  écrire à chaque frame serait du gaspillage. */
const scheduleSave = debounce(() => saveLayout(props.sandboxName, state.value), 400);

watch(state, () => scheduleSave(), { deep: true });

const DEFAULT_SIDEBAR_WIDTH = LAYOUT_DEFAULT.sidebar.width;
const DEFAULT_BOTTOM_HEIGHT = LAYOUT_DEFAULT.bottom.height;

// --- Entrées des deux barres d'onglets --------------------------------------

/** Entrées de la barre d'activité (ide.sdd 0.1.1) : « Fichiers » et « Git »
 *  toujours présents ; « Workflows », « Artefacts », « Flux » et « Mémoire »
 *  réutilisent les vues du projet de la sandbox — absentes sans projet
 *  connu (`hasProject`). */
const SIDEBAR_ENTRIES: ReadonlyArray<{
  tab: IdeSidebarTab;
  label: string;
  title: string;
  /** Entrée réservée au projet : masquée sans projet connu. */
  project: boolean;
}> = [
  { tab: 'files', label: 'Fichiers', title: 'EXPLORATEUR', project: false },
  { tab: 'git', label: 'Git', title: 'CONTRÔLE DE CODE SOURCE', project: false },
  { tab: 'workflows', label: 'Workflows', title: 'WORKFLOWS', project: true },
  { tab: 'artifacts', label: 'Artefacts', title: 'ARTEFACTS', project: true },
  { tab: 'feed', label: 'Flux', title: 'FLUX', project: true },
  { tab: 'memory', label: 'Mémoire', title: 'MÉMOIRE', project: true },
];

/** Entrées réellement affichées : les quatre entrées projet disparaissent
 *  quand la sandbox n'est rattachée à aucun projet. */
const visibleEntries = computed(() =>
  SIDEBAR_ENTRIES.filter((entry) => !entry.project || props.hasProject),
);

/** Onglet affiché de la barre latérale : l'onglet mémorisé s'il est visible,
 *  sinon « Fichiers » — un onglet mémorisé non visible (projet apparu/disparu)
 *  retombe sur Fichiers À L'AFFICHAGE, la largeur mémorisée étant conservée
 *  (contrairement à un état illisible, qui repart tout du défaut). */
const activeTab = computed<IdeSidebarTab>(() => {
  const tab = state.value.sidebar.tab;
  return visibleEntries.value.some((entry) => entry.tab === tab) ? tab : 'files';
});

/** Panneau inférieur : les terminaux seuls (ide.sdd 0.1.1 — l'onglet
 *  « Workflows » a été retiré, les workflows vivent dans la barre
 *  d'activité). */
const BOTTOM_TABS = [{ id: 'terminal', label: 'TERMINAL' }] as const;

// --- Mesure du centre (bornes du panneau inférieur) --------------------------

const centerEl = ref<HTMLElement | null>(null);
/** Hauteur mesurée de la zone centre ; 0 tant que la mesure n'a pas lieu
 *  (`ResizeObserver` absent de jsdom — garde par `typeof` ci-dessous). */
const centerHeight = ref(0);

let resizeObserver: ResizeObserver | undefined;

onMounted(() => {
  window.addEventListener('resize', onWindowResize);
  // Raccourcis écoutés sur le `document` tant que l'IDE est monté (ide.sdd
  // « Raccourcis ») : jamais sur la seule racine — un focus tombé sur `body`
  // (repli de la barre latérale dont l'élément focalisé disparaissait) ne
  // doit pas les désactiver (Scenario `raccourcis_apres_repli`).
  document.addEventListener('keydown', onKeydown);
  if (typeof ResizeObserver === 'undefined') return;
  const el = centerEl.value;
  if (!el) return;
  resizeObserver = new ResizeObserver((entries) => {
    for (const entry of entries) {
      centerHeight.value = entry.contentRect.height;
    }
  });
  resizeObserver.observe(el);
});

onBeforeUnmount(() => {
  window.removeEventListener('resize', onWindowResize);
  document.removeEventListener('keydown', onKeydown);
  resizeObserver?.disconnect();
  resizeObserver = undefined;
});

/** Hauteur de référence pour borner le panneau inférieur : la mesure du
 *  centre quand elle existe, sinon la fenêtre (repli jsdom / avant mesure). */
function referenceHeight(): number {
  return centerHeight.value > 0 ? centerHeight.value : window.innerHeight;
}

/** Haute borne du séparateur inférieur : 70 % de la hauteur du centre. */
const bottomMax = computed(() =>
  Math.max(BOTTOM_MIN, Math.floor(BOTTOM_MAX_FRACTION * referenceHeight())),
);

// --- Viewport et maximum dynamique de la barre latérale -------------------------

/** Largeur du viewport suivie pour recalculer le maximum dynamique quand la
 *  fenêtre change (le `ResizeObserver` du centre ne couvre que la hauteur). */
const viewportWidth = ref(window.innerWidth);

function onWindowResize(): void {
  viewportWidth.value = window.innerWidth;
}

/** Maximum dynamique de la barre latérale : `sidebarMax(viewport, assistant)`
 *  — jamais sous `SIDEBAR_MIN`. Le séparateur le reçoit (`aria-valuemax`) et
 *  borne l'écriture. */
const sidebarMaxValue = computed(() => sidebarMax(viewportWidth.value, props.reservedRight));

/** Largeur affichée : la largeur mémorisée, réduite au maximum dynamique quand
 *  l'assistant s'élargit ou la fenêtre rétrécit. La valeur mémorisée n'est
 *  réécrite qu'au prochain déplacement du séparateur. */
const effectiveSidebarWidth = computed(() =>
  Math.min(state.value.sidebar.width, sidebarMaxValue.value),
);

// --- Redimensionnements (les valeurs restent bornées, ideLayoutState.ts) ---------

function onSidebarResize(value: number): void {
  state.value.sidebar.width = clampSidebar(value, viewportWidth.value, props.reservedRight);
}

function onBottomResize(value: number): void {
  state.value.bottom.height = clampBottom(value, referenceHeight());
}

// --- Barre latérale ------------------------------------------------------------

/** Clic sur une entrée de la barre d'activité : cliquer l'entrée ACTIVE replie
 *  la barre latérale ; cliquer une autre entrée (ou l'entrée active d'une
 *  barre repliée) commute l'onglet et déplie. Le contenu des panneaux
 *  reste monté (v-show), jamais recréé. */
function selectSidebarTab(tab: IdeSidebarTab): void {
  if (activeTab.value === tab && !state.value.sidebar.collapsed) {
    state.value.sidebar.collapsed = true;
  } else {
    state.value.sidebar.tab = tab;
    state.value.sidebar.collapsed = false;
  }
}

/** Ouvre la barre latérale sur l'entrée donnée et la déplie (exposée pour
 *  IdeShell : action « Ouvrir l'explorateur » du menu). */
function showSidebar(tab: IdeSidebarTab): void {
  state.value.sidebar.tab = tab;
  state.value.sidebar.collapsed = false;
}

/** Replie / déplie la barre latérale (Ctrl+B). La largeur précédente est
 *  conservée : le repli ne fait que masquer. */
function toggleSidebar(): void {
  state.value.sidebar.collapsed = !state.value.sidebar.collapsed;
}

// --- Panneau inférieur ------------------------------------------------------------

/** Replie / déplie le panneau inférieur (Ctrl+`). À la réouverture, l'onglet
 *  Terminal est choisi (contrat « Raccourcis » de ide.sdd). */
function toggleBottom(): void {
  if (state.value.bottom.collapsed) {
    state.value.bottom.collapsed = false;
    state.value.bottom.tab = 'terminal';
  } else {
    state.value.bottom.collapsed = true;
  }
}

/** Ouvre le panneau inférieur sur l'onglet donné (exposé pour IdeShell).
 *  Les terminaux seuls (ide.sdd 0.1.1). */
function showBottom(tab: IdeBottomTab): void {
  state.value.bottom.tab = tab;
  state.value.bottom.collapsed = false;
}

// --- Raccourcis (écouteur sur le `document` — ide.sdd « Raccourcis ») ---------------

/** Vrai si le focus est dans une saisie HORS de l'éditeur CodeMirror : les
 *  raccourcis de la coquille ne s'y appliquent pas (l'éditeur gère ses
 *  propres touches). */
function blockedByEditable(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  const field = target.closest('input, textarea, select');
  return field !== null && field.closest('.cm-editor') === null;
}

/** Vrai si une boîte de dialogue modale est ouverte : les raccourcis
 *  s'ignorent (ide.sdd « Raccourcis »). */
function modalOpen(): boolean {
  return document.querySelector('[role="dialog"][aria-modal="true"]') !== null;
}

function onKeydown(event: KeyboardEvent): void {
  if (!event.ctrlKey) return;
  // Événement déjà traité par un autre écouteur, ou modale ouverte : ignoré.
  if (event.defaultPrevented || modalOpen() || blockedByEditable(event.target)) return;
  const key = event.key.toLowerCase();
  if (key === 'b') {
    if (event.altKey) {
      // Ctrl+Alt+B : la colonne d'assistant (montée par IdeShell).
      emit('toggle-assistant');
    } else {
      toggleSidebar();
    }
    event.preventDefault();
    return;
  }
  if (key === '`' && !event.altKey) {
    toggleBottom();
    event.preventDefault();
  }
}

// --- Frontière d'erreur par zone (Scenario panneau_defaillant_isole) ----------

/** Entoure chaque slot : une exception levée par le montage d'un panneau ne
 *  fait pas tomber la coquille — la zone affiche `ErrorCard` et les autres
 *  zones restent utilisables. */
const SlotBoundary = defineComponent({
  name: 'IdeSlotBoundary',
  setup(_props, { slots }) {
    const failure = ref<string | null>(null);
    onErrorCaptured((error: unknown) => {
      failure.value = error instanceof Error ? error.message : String(error);
      return false; // Erreur capturée : pas de propagation plus haut.
    });
    return () =>
      failure.value === null
        ? slots.default?.()
        : h(ErrorCard, { message: `Panneau indisponible : ${failure.value}` });
  },
});

defineExpose({ toggleSidebar, toggleBottom, showBottom, showSidebar });
</script>

<template>
  <div class="ide-layout">
    <!-- (1) Barre d'activité : 48 px. « Fichiers » et « Git » toujours ;
         « Workflows », « Artefacts », « Flux » et « Mémoire » seulement avec
         un projet connu (ide.sdd 0.1.1). -->
    <div
      class="ide-layout__activity"
      role="tablist"
      aria-orientation="vertical"
      aria-label="Barre d'activité"
    >
      <button
        v-for="entry in visibleEntries"
        :key="entry.tab"
        type="button"
        class="ide-layout__activity-btn"
        role="tab"
        :id="`ide-activity-${entry.tab}`"
        :aria-selected="activeTab === entry.tab"
        :aria-controls="`ide-side-${entry.tab}`"
        :aria-label="entry.label"
        :title="entry.label"
        @click="selectSidebarTab(entry.tab)"
      >
        <svg
          v-if="entry.tab === 'files'"
          class="ide-layout__icon"
          viewBox="0 0 24 24"
          width="24"
          height="24"
          fill="none"
          stroke="currentColor"
          stroke-width="1.5"
          aria-hidden="true"
        >
          <path d="M6 2.5h8l4 4V21.5H6z" />
          <path d="M14 2.5v4h4" />
        </svg>
        <svg
          v-else-if="entry.tab === 'git'"
          class="ide-layout__icon"
          viewBox="0 0 24 24"
          width="24"
          height="24"
          fill="none"
          stroke="currentColor"
          stroke-width="1.5"
          aria-hidden="true"
        >
          <circle cx="7" cy="6" r="2.5" />
          <circle cx="7" cy="18" r="2.5" />
          <circle cx="17" cy="9" r="2.5" />
          <path d="M7 8.5v7" />
          <path d="M7 14.5c5.5 0 7.6-1.6 8-3.2" />
        </svg>
        <svg
          v-else-if="entry.tab === 'workflows'"
          class="ide-layout__icon"
          viewBox="0 0 24 24"
          width="24"
          height="24"
          fill="none"
          stroke="currentColor"
          stroke-width="1.5"
          aria-hidden="true"
        >
          <circle cx="6" cy="6" r="2.5" />
          <circle cx="18" cy="6" r="2.5" />
          <circle cx="12" cy="18" r="2.5" />
          <path d="M6 8.5v2a2 2 0 0 0 2 2h8a2 2 0 0 0 2-2v-2" />
          <path d="M12 12.5v3" />
        </svg>
        <svg
          v-else-if="entry.tab === 'artifacts'"
          class="ide-layout__icon"
          viewBox="0 0 24 24"
          width="24"
          height="24"
          fill="none"
          stroke="currentColor"
          stroke-width="1.5"
          aria-hidden="true"
        >
          <path d="M12 3l8 4.5v9L12 21l-8-4.5v-9L12 3z" />
          <path d="M4 7.5l8 4.5 8-4.5" />
          <path d="M12 12v9" />
        </svg>
        <svg
          v-else-if="entry.tab === 'feed'"
          class="ide-layout__icon"
          viewBox="0 0 24 24"
          width="24"
          height="24"
          fill="none"
          stroke="currentColor"
          stroke-width="1.5"
          aria-hidden="true"
        >
          <path d="M3 12h4l2-6 4 12 2-6h6" />
        </svg>
        <svg
          v-else
          class="ide-layout__icon"
          viewBox="0 0 24 24"
          width="24"
          height="24"
          fill="none"
          stroke="currentColor"
          stroke-width="1.5"
          aria-hidden="true"
        >
          <ellipse cx="12" cy="5.5" rx="7" ry="2.5" />
          <path d="M5 5.5v13c0 1.4 3.1 2.5 7 2.5s7-1.1 7-2.5v-13" />
          <path d="M5 12c0 1.4 3.1 2.5 7 2.5s7-1.1 7-2.5" />
        </svg>
      </button>
    </div>

    <!-- Barre latérale : panneau de l'entrée active, tous montés en
         permanence (v-show), en-tête en capitales 11 px. La largeur affichée
         est réduite au maximum dynamique (centre ≥ 320 px, assistant). -->
    <aside
      v-show="!state.sidebar.collapsed"
      class="ide-layout__sidebar"
      :style="{ width: `${effectiveSidebarWidth}px` }"
    >
      <div
        v-for="entry in visibleEntries"
        :key="entry.tab"
        v-show="activeTab === entry.tab"
        class="ide-layout__side-panel"
        role="tabpanel"
        :id="`ide-side-${entry.tab}`"
        :aria-labelledby="`ide-activity-${entry.tab}`"
      >
        <div class="ide-layout__panel-title">{{ entry.title }}</div>
        <div class="ide-layout__panel-body">
          <SlotBoundary>
            <slot :name="`sidebar-${entry.tab}`" />
          </SlotBoundary>
        </div>
      </div>
    </aside>

    <IdeSplitter
      v-show="!state.sidebar.collapsed"
      orientation="vertical"
      :value="effectiveSidebarWidth"
      :min="SIDEBAR_MIN"
      :max="sidebarMaxValue"
      :default-value="DEFAULT_SIDEBAR_WIDTH"
      label="Redimensionner la barre latérale"
      @update:value="onSidebarResize"
    />

    <!-- Colonne centre + panneau inférieur. -->
    <div class="ide-layout__main">
      <div ref="centerEl" class="ide-layout__center">
        <SlotBoundary>
          <slot name="center" />
        </SlotBoundary>
      </div>

      <IdeSplitter
        v-show="!state.bottom.collapsed"
        orientation="horizontal"
        reverse
        :value="state.bottom.height"
        :min="BOTTOM_MIN"
        :max="bottomMax"
        :default-value="DEFAULT_BOTTOM_HEIGHT"
        label="Redimensionner le panneau inférieur"
        @update:value="onBottomResize"
      />

      <div
        class="ide-layout__bottom"
        :style="state.bottom.collapsed ? undefined : { height: `${state.bottom.height}px` }"
      >
        <div class="ide-layout__bottom-bar">
          <div
            class="ide-layout__bottom-tabs"
            role="tablist"
            aria-orientation="horizontal"
            aria-label="Panneau inférieur"
          >
            <button
              v-for="tab in BOTTOM_TABS"
              :key="tab.id"
              type="button"
              class="ide-layout__bottom-tab"
              role="tab"
              :id="`ide-bottom-tab-${tab.id}`"
              :aria-selected="state.bottom.tab === tab.id"
              :aria-controls="`ide-bottom-panel-${tab.id}`"
              @click="showBottom(tab.id)"
            >
              {{ tab.label }}
            </button>
          </div>
          <div class="ide-layout__bottom-actions">
            <slot name="bottom-actions" />
          </div>
          <button
            type="button"
            class="ide-layout__bottom-toggle"
            :aria-label="state.bottom.collapsed ? 'Agrandir le panneau inférieur' : 'Réduire le panneau inférieur'"
            :aria-expanded="!state.bottom.collapsed"
            @click="toggleBottom"
          >
            <span aria-hidden="true">{{ state.bottom.collapsed ? '▲' : '▼' }}</span>
          </button>
        </div>
        <div v-show="!state.bottom.collapsed" class="ide-layout__bottom-body">
          <div
            v-show="state.bottom.tab === 'terminal'"
            class="ide-layout__bottom-panel"
            role="tabpanel"
            :id="`ide-bottom-panel-terminal`"
            aria-labelledby="ide-bottom-tab-terminal"
          >
            <SlotBoundary>
              <slot name="bottom-terminal" />
            </SlotBoundary>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
/* Coquille : occupe exactement la fenêtre, chaque zone défile en interne
   (contrat ide.sdd « Handles — Hauteur »). Couleurs exclusivement par les
   jetons de theme.css. */
.ide-layout {
  display: flex;
  height: 100%;
  min-height: 0;
  overflow: hidden;
  background: var(--bg);
  color: var(--text);
  font-family: var(--font-sans);
}

/* --- Barre d'activité (48 px, liseré 2 px --accent sur l'actif) --- */
.ide-layout__activity {
  flex: none;
  display: flex;
  flex-direction: column;
  align-items: center;
  width: 48px;
  background: var(--surface);
  border-right: 1px solid var(--border);
}
.ide-layout__activity-btn {
  position: relative;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 48px;
  height: 48px;
  padding: 0;
  background: none;
  border: none;
  color: var(--muted);
  cursor: pointer;
}
.ide-layout__activity-btn:hover {
  color: var(--text);
}
.ide-layout__activity-btn[aria-selected='true'] {
  color: var(--text);
}
.ide-layout__activity-btn[aria-selected='true']::before {
  content: '';
  position: absolute;
  top: 0;
  bottom: 0;
  left: 0;
  width: 2px;
  background: var(--accent);
}
.ide-layout__activity-btn:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: -2px;
}
.ide-layout__icon {
  display: block;
}

/* --- Barre latérale --- */
.ide-layout__sidebar {
  flex: none;
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
  background: var(--surface);
}
.ide-layout__side-panel {
  display: flex;
  flex-direction: column;
  flex: 1;
  min-height: 0;
  min-width: 0;
  overflow: hidden;
}
.ide-layout__panel-title {
  flex: none;
  padding: 10px 14px 8px;
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.06em;
  text-transform: uppercase;
  color: var(--muted);
}
.ide-layout__panel-body {
  flex: 1;
  min-height: 0;
  min-width: 0;
  overflow: auto;
}

/* --- Colonne centre + panneau inférieur --- */
.ide-layout__main {
  flex: 1;
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
}
.ide-layout__center {
  flex: 1;
  min-height: 0;
  min-width: 0;
  overflow: auto;
}
.ide-layout__bottom {
  flex: none;
  display: flex;
  flex-direction: column;
  min-height: 0;
  min-width: 0;
  overflow: hidden;
  background: var(--surface);
  border-top: 1px solid var(--border);
}
.ide-layout__bottom-bar {
  flex: none;
  display: flex;
  align-items: center;
  gap: 4px;
  padding: 0 8px;
  border-bottom: 1px solid var(--border);
}
.ide-layout__bottom-tabs {
  display: flex;
  align-items: stretch;
}
.ide-layout__bottom-tab {
  padding: 8px 10px;
  background: none;
  border: none;
  border-bottom: 2px solid transparent;
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.06em;
  text-transform: uppercase;
  color: var(--muted);
  cursor: pointer;
}
.ide-layout__bottom-tab:hover {
  color: var(--text);
}
.ide-layout__bottom-tab[aria-selected='true'] {
  color: var(--text);
  border-bottom-color: var(--accent);
}
.ide-layout__bottom-tab:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: -2px;
}
.ide-layout__bottom-actions {
  flex: 1;
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 4px;
  min-width: 0;
}
.ide-layout__bottom-toggle {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 26px;
  height: 26px;
  padding: 0;
  background: none;
  border: none;
  color: var(--muted);
  font-size: 10px;
  cursor: pointer;
}
.ide-layout__bottom-toggle:hover {
  color: var(--text);
}
.ide-layout__bottom-toggle:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: -2px;
}
.ide-layout__bottom-body {
  flex: 1;
  display: flex;
  flex-direction: column;
  min-height: 0;
  min-width: 0;
  overflow: hidden;
}
.ide-layout__bottom-panel {
  flex: 1;
  min-height: 0;
  min-width: 0;
  overflow: auto;
}
</style>