<script setup lang="ts">
import { computed, provide, ref } from 'vue';
import { useRouter } from 'vue-router';
import type { DashboardView, Origin, Widget } from '@vanyline/protocol';
import { createApiClient } from '../../api/client';
import { createResourceClient } from '../../api/resourceClient';
import {
  DashboardError,
  createDashboardClient,
  type DashboardClient,
  type ResolveScreen,
} from '../../api/dashboardClient';
import { provideDashboardData } from './useDashboardData';
import { dashboardEventsKey, type DashboardEvents } from './WidgetFrame.vue';
import { MD_MIN_WIDTH, useViewportWidth } from './viewport';
import DashboardRenderer from './DashboardRenderer.vue';
import DashboardEditor from './DashboardEditor.vue';
import ScreenContextBar from './ScreenContextBar.vue';
import ChatWidget from './widgets/ChatWidget.vue';

/** Écran d'un tableau de bord (`DashboardScreen.sdd`) : résout le tableau effectif de
 *  l'écran (`dashboardClient`), le rend par `DashboardRenderer`, et offre de le
 *  personnaliser ou de rendre les défauts. Remplace `HomeDashboard.vue`,
 *  `ProjectDashboard.vue` et `SandboxOverview.vue`. Aucune définition n'est construite
 *  ni corrigée ici : elle vient de l'API ou de l'éditeur, validée par le serveur ; les
 *  données des widgets passent exclusivement par `provideDashboardData`. */
const props = defineProps<{
  /** Écran rendu : accueil, projet, vue de sandbox ou tableau complémentaire. */
  scope: 'home' | 'project' | 'sandbox' | 'complementary';
  /** Nom du projet de l'écran (routes projet, sandbox et complémentaires). */
  projectName?: string;
  /** Nom K8s de la CR de la sandbox (écran sandbox). */
  sandboxName?: string;
  /** Identifiant du tableau complémentaire (scope `complementary`). */
  dashboardId?: number;
  /** Définition éphémère à rendre à la place des widgets de l'écran (`FR-9`) : jamais
   *  écrite ni listée, elle disparaît au rechargement. Sa source (`useEphemeralDashboard`)
   *  viendra avec le chantier des actions d'interface. */
  ephemeral?: DashboardView;
}>();

const emit = defineEmits<{
  /** « Revenir au tableau » : l'appelant cesse de rendre le tableau éphémère. */
  'exit-ephemeral': [];
}>();

// --- Données et canal d'événements fournis aux widgets ---------------------------

/** Contexte de l'écran fourni aux widgets (`{ project?, sandbox? }`) : le projet d'une
 *  vue de sandbox est celui de la sandbox (paramètre de sa route). */
const context = computed(() => ({
  project: props.projectName,
  sandbox: props.sandboxName,
}));

// Données partagées à la racine : les widgets les lisent via `useDashboardData`.
const dashboardData = provideDashboardData({ project: props.projectName, sandbox: props.sandboxName });

/** Canal d'événements du tableau : l'emplacement du chat (hors grille) y relaie
 *  `turn-finished` ; l'écran est le propriétaire du canal. */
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

// Fin de tour du chat (`DashboardScreen.sdd`) : le `ChatWidget` monté par l'écran relaie
// `turn-finished` ; l'écran relit les workflows et les runs déjà lus, sans squelette.
events.onTurnFinished(() => {
  void dashboardData.refreshAfterTurn();
});

/** Bandeau de contexte (`ScreenContextBar.sdd`) : écrans `project` et `sandbox`
 *  seulement, au-dessus de l'en-tête du tableau. */
const contextBarScope = computed<'project' | 'sandbox' | null>(() =>
  props.scope === 'project' || props.scope === 'sandbox' ? props.scope : null,
);

// --- Chargement ------------------------------------------------------------------

const router = useRouter();
const client: DashboardClient = createDashboardClient(createApiClient(), createResourceClient(createApiClient()));

/** État de l'écran : chargement (squelette), prêt, écran impossible
 *  (`VNL-APP-DSH-010` : message explicite et retour à l'accueil) ou erreur (Réessayer). */
type ScreenState =
  | { status: 'loading' }
  | { status: 'ready'; view: DashboardView; origin: Origin | null }
  | { status: 'impossible'; message: string }
  | { status: 'error'; message: string };

const state = ref<ScreenState>({ status: 'loading' });

function resolveScreen(): ResolveScreen {
  if (props.scope === 'project') return { scope: 'project', project: props.projectName ?? '' };
  if (props.scope === 'sandbox') return { scope: 'sandbox', sandbox: props.sandboxName ?? '' };
  return { scope: 'home' };
}

async function load(): Promise<void> {
  state.value = { status: 'loading' };
  try {
    if (props.scope === 'complementary') {
      if (props.dashboardId === undefined) {
        state.value = { status: 'error', message: 'tableau complémentaire sans identifiant' };
        return;
      }
      // Un tableau complémentaire se lit par son identifiant (pas de résolution).
      const view = await client.get(props.dashboardId);
      state.value = { status: 'ready', view, origin: null };
      return;
    }
    const resolu = await client.resolve(resolveScreen());
    state.value = { status: 'ready', view: resolu.dashboard, origin: resolu.origin };
  } catch (err) {
    if (err instanceof DashboardError && err.code === 'VNL-APP-DSH-010') {
      state.value = { status: 'impossible', message: err.message };
    } else {
      state.value = { status: 'error', message: err instanceof Error ? err.message : String(err) };
    }
  }
}

void load();

// --- En-tête et actions -----------------------------------------------------------

const ready = computed(() => (state.value.status === 'ready' ? state.value : null));
const view = computed<DashboardView | null>(() => ready.value?.view ?? null);

/** Origine affichée : « par défaut » / « personnalisé » pour un écran résolu,
 *  « tableau complémentaire » pour une ligne complémentaire. */
const originLabel = computed<string | null>(() => {
  if (state.value.status !== 'ready') return null;
  if (state.value.origin === null) return 'tableau complémentaire';
  return state.value.origin === 'custom' ? 'personnalisé' : 'par défaut';
});

const editorOpen = ref(false);
const resetArmed = ref(false);
const renameOpen = ref(false);
const renameValue = ref('');
const deleteArmed = ref(false);
/** Erreur d'un geste d'en-tête (renommer, supprimer, rendre les défauts) : le message du
 *  serveur est affiché dans l'écran, jamais une promesse rejetée silencieusement. */
const actionError = ref<string | null>(null);

function describeActionError(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

function onSaved(saved: DashboardView): void {
  state.value = { status: 'ready', view: saved, origin: 'custom' };
  editorOpen.value = false;
}

async function resetToDefaults(): Promise<void> {
  const current = view.value;
  if (current === null || current.id === null) return;
  actionError.value = null;
  try {
    await client.resetToDefault(current.id);
    resetArmed.value = false;
    await load();
  } catch (err) {
    actionError.value = describeActionError(err);
  }
}

async function confirmRename(): Promise<void> {
  const current = view.value;
  if (current === null || current.id === null || renameValue.value.trim() === '') return;
  actionError.value = null;
  try {
    const renamed = await client.rename(current.id, renameValue.value.trim());
    state.value = { status: 'ready', view: renamed, origin: null };
    renameOpen.value = false;
  } catch (err) {
    actionError.value = describeActionError(err);
  }
}

async function confirmDelete(): Promise<void> {
  const current = view.value;
  if (current === null || current.id === null) return;
  actionError.value = null;
  try {
    await client.remove(current.id);
    // Le tableau complémentaire appartient à l'écran de son projet : on y revient.
    if (props.projectName !== undefined) {
      await router.push({ name: 'project', params: { projectName: props.projectName } });
    } else {
      await router.push({ name: 'home' });
    }
  } catch (err) {
    actionError.value = describeActionError(err);
  }
}

// --- Rendu ------------------------------------------------------------------------

/** Tableau rendu : celui de la prop `ephemeral` à la place des widgets de l'écran,
 *  sinon le tableau résolu. */
const displayed = computed<DashboardView | null>(() => props.ephemeral ?? view.value);

/** Le widget `chat` de l'écran (s'il y en a un dans le tableau résolu) : monté par
 *  l'écran dans un emplacement STABLE, jamais recréé quand le tableau éphémère arrive
 *  et repart — la conversation en cours continue. */
const screenChat = computed<Widget | null>(() => {
  const current = view.value;
  if (current === null) return null;
  return current.widgets.find((w) => w.type === 'chat') ?? null;
});

/** Widgets de la grille : le tableau rendu sans son widget `chat` — l'emplacement du
 *  chat de l'écran le porte, il traverse donc les échanges de tableau intacts. */
const gridDashboard = computed<DashboardView | null>(() => {
  const current = displayed.value;
  if (current === null) return null;
  return { ...current, widgets: current.widgets.filter((w) => w.type !== 'chat') };
});

const width = useViewportWidth();
/** Sous 768 px : le chat s'empile sous la grille (`layout.sdd`). */
const stacked = computed(() => width.value < MD_MIN_WIDTH);

const rootStyle = 'height: 100%; min-height: 0; display: flex; flex-direction: column; overflow: hidden';
const bodyStyle = computed(() => ({
  flex: '1',
  minHeight: '0',
  display: 'flex',
  flexDirection: stacked.value ? ('column' as const) : ('row' as const),
  gap: '12px',
  overflow: 'hidden',
}));
</script>

<template>
  <div data-test="dashboard-screen" class="dashboard-screen" :style="rootStyle">
    <ScreenContextBar
      v-if="contextBarScope !== null"
      :scope="contextBarScope"
      :project-name="props.projectName ?? ''"
      :sandbox-name="props.sandboxName"
    />
    <header v-if="ready !== null" class="dashboard-screen__head">
      <div class="dashboard-screen__titles">
        <h1 data-test="screen-title" class="dashboard-screen__title">{{ view?.title }}</h1>
        <span v-if="originLabel !== null" data-test="origin-badge" class="dashboard-screen__origin">
          {{ originLabel }}
        </span>
      </div>
      <div class="dashboard-screen__actions">
        <button type="button" data-test="btn-customize" class="ds-btn" @click="editorOpen = true">
          Personnaliser
        </button>
        <template v-if="ready.origin === 'custom' && view?.id !== null && props.scope !== 'complementary'">
          <button
            v-if="!resetArmed"
            type="button"
            data-test="btn-reset"
            class="ds-btn"
            @click="resetArmed = true"
          >
            Rendre les défauts
          </button>
          <button
            v-else
            type="button"
            data-test="btn-reset-confirm"
            class="ds-btn ds-btn--danger"
            @click="resetToDefaults"
          >
            Confirmer
          </button>
        </template>
        <template v-if="props.scope === 'complementary'">
          <template v-if="!renameOpen">
            <button
              type="button"
              data-test="btn-rename"
              class="ds-btn"
              @click="
                renameOpen = true;
                renameValue = view?.title ?? '';
              "
            >
              Renommer
            </button>
            <button
              v-if="!deleteArmed"
              type="button"
              data-test="btn-delete"
              class="ds-btn"
              @click="deleteArmed = true"
            >
              Supprimer
            </button>
            <button
              v-else
              type="button"
              data-test="btn-delete-confirm"
              class="ds-btn ds-btn--danger"
              @click="confirmDelete"
            >
              Confirmer
            </button>
          </template>
          <template v-else>
            <input
              v-model="renameValue"
              data-test="rename-input"
              class="ds-input"
              aria-label="Nouveau titre"
            />
            <button type="button" data-test="btn-rename-confirm" class="ds-btn" @click="confirmRename">
              Valider
            </button>
          </template>
        </template>
      </div>
    </header>

    <p
      v-if="actionError !== null"
      data-test="screen-action-error"
      class="dashboard-screen__action-error"
      role="alert"
    >
      {{ actionError }}
    </p>

    <div v-if="props.ephemeral !== undefined" data-test="ephemeral-bar" class="dashboard-screen__ephemeral">
      <span>Tableau éphémère — il disparaît au rechargement.</span>
      <button type="button" data-test="btn-back-dashboard" class="ds-btn" @click="emit('exit-ephemeral')">
        Revenir au tableau
      </button>
    </div>

    <div v-if="state.status === 'loading'" data-test="screen-loading" class="dashboard-screen__state">
      Chargement du tableau…
    </div>
    <div v-else-if="state.status === 'impossible'" data-test="screen-impossible" class="dashboard-screen__state">
      <p role="alert">{{ state.message }}</p>
      <button type="button" data-test="btn-home" class="ds-btn" @click="router.push({ name: 'home' })">
        Retour à l'accueil
      </button>
    </div>
    <div v-else-if="state.status === 'error'" data-test="screen-error" class="dashboard-screen__state">
      <p role="alert">{{ state.message }}</p>
      <button type="button" data-test="btn-retry" class="ds-btn" @click="load">Réessayer</button>
    </div>

    <DashboardEditor
      v-else-if="editorOpen && view !== null"
      :view="view"
      @saved="onSaved"
      @cancel="editorOpen = false"
    />

    <main v-else data-test="screen-body" class="dashboard-screen__body" :style="bodyStyle">
      <section class="dashboard-screen__grid" style="flex: 1; min-width: 0; min-height: 0">
        <DashboardRenderer v-if="gridDashboard !== null" :dashboard="gridDashboard" :context="context" />
      </section>
      <aside
        v-if="screenChat !== null && view !== null"
        data-test="chat-slot"
        class="dashboard-screen__chat"
        style="min-width: 0; min-height: 0"
      >
        <ChatWidget
          :key="screenChat.id"
          :config="screenChat.config"
          :id="screenChat.id"
          :dashboard="view.id ?? undefined"
          :project="props.projectName"
          :sandbox="props.sandboxName"
        />
      </aside>
    </main>
  </div>
</template>

<style scoped>
.dashboard-screen {
  background: var(--bg);
}

.dashboard-screen__head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
  padding: 12px 16px;
}

.dashboard-screen__titles {
  display: flex;
  align-items: baseline;
  gap: 10px;
  min-width: 0;
}

.dashboard-screen__title {
  margin: 0;
  font-size: 18px;
  font-weight: 600;
  overflow-wrap: anywhere;
}

.dashboard-screen__origin {
  font-size: 12px;
  color: var(--muted);
  border: 1px solid var(--border);
  border-radius: 999px;
  padding: 2px 8px;
  white-space: nowrap;
}

.dashboard-screen__actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.dashboard-screen__action-error {
  margin: 0;
  padding: 8px 16px;
  border-block: 1px solid var(--err, #cf222e);
  color: var(--err, #cf222e);
  font-size: 13px;
  overflow-wrap: anywhere;
}

.dashboard-screen__ephemeral {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 8px 16px;
  border-block: 1px solid var(--border);
  font-size: 13px;
  color: var(--muted);
}

.dashboard-screen__state {
  flex: 1;
  min-height: 0;
  overflow: auto;
  padding: 24px;
  font-size: 13px;
  color: var(--muted);
}

.dashboard-screen__chat {
  flex: 0 0 clamp(280px, 30%, 420px);
}

.ds-btn {
  height: var(--ctl-h, 32px);
  padding: 0 12px;
  font-size: 13px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--surface);
  color: var(--fg);
  cursor: pointer;
}

.ds-btn--danger {
  color: var(--err);
}

.ds-input {
  height: var(--ctl-h, 32px);
  padding: 0 8px;
  font-size: 13px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--surface);
  color: var(--fg);
}

/* Sous 768 px : le chat de l'écran s'empile sous la grille. */
@media (max-width: 767px) {
  .dashboard-screen__chat {
    flex: 1 1 auto;
  }
}
</style>