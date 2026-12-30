<script setup lang="ts">
import { computed, defineComponent, onBeforeUnmount, provide, ref } from 'vue';
import { useRouter } from 'vue-router';
import { createAttachments } from '@vanyline/ui';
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
import { useScreenTitle } from '../../composables/screenTitle';
import DashboardRenderer from './DashboardRenderer.vue';
import DashboardEditor from './DashboardEditor.vue';
import ScreenContextBar from './ScreenContextBar.vue';
import ContextActions from '../shell/ContextActions.vue';
import AssistantPanel from '../shell/AssistantPanel.vue';
import ChatWidget from './widgets/ChatWidget.vue';
import { useEphemeralDashboard } from '../../uiActions';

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
   *  écrite ni listée, elle disparaît au rechargement. Sa source (`useEphemeralDashboard`,
   *  `../../uiActions.sdd`) alimente la prop quand l'appelant n'en impose pas une. */
  ephemeral?: DashboardView;
}>();

const emit = defineEmits<{
  /** « Revenir au tableau » : l'appelant cesse de rendre le tableau éphémère. */
  'exit-ephemeral': [];
}>();

/** Source du tableau éphémère (`DashboardScreen.sdd`, « Tableau éphémère ») : la prop
 *  `ephemeral` explicite, sinon le tableau jetable déposé par l'agent
 *  (`useEphemeralDashboard`, `../../uiActions.sdd`). « Revenir au tableau » retire le
 *  tableau jetable de l'état du module ; une prop imposée par l'appelant n'est pas
 *  retirée ici. */
const { dashboard: assistantDashboard, dismiss: dismissAssistantDashboard } = useEphemeralDashboard();
const shownEphemeral = computed<DashboardView | undefined>(
  () => props.ephemeral ?? assistantDashboard.value ?? undefined,
);

function exitEphemeral(): void {
  emit('exit-ephemeral');
  if (props.ephemeral === undefined) dismissAssistantDashboard();
}

/** Titre partagé du tableau complémentaire (shell.sdd « screenTitle ») : posé au
 *  chargement et après un renommage validé, retiré au démontage — `AppBreadcrumb`
 *  le lit pour le dernier segment du fil d'Ariane. */
const { setTitle: setScreenTitle, clear: clearScreenTitle } = useScreenTitle();

onBeforeUnmount(() => {
  if (props.scope === 'complementary') clearScreenTitle();
});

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
 *  seulement, au-dessus du contenu du tableau. */
const contextBarScope = computed<'project' | 'sandbox' | null>(() =>
  props.scope === 'project' || props.scope === 'sandbox' ? props.scope : null,
);

// --- Chargement ------------------------------------------------------------------

const router = useRouter();
const client: DashboardClient = createDashboardClient(createApiClient(), createResourceClient(createApiClient()));

/** État de l'écran : chargement (squelette), prêt, écran impossible
 *  (`MRD-DASHBOARDS-030` : message explicite et retour à l'accueil) ou erreur (Réessayer). */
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
        state.value = { status: 'error', message: 'dashboard complémentaire sans identifiant' };
        return;
      }
      // Un tableau complémentaire se lit par son identifiant (pas de résolution).
      const view = await client.get(props.dashboardId);
      // Son titre n'est pas dans la route : il est posé dans le titre partagé
      // (screenTitle.ts) que le fil d'Ariane lit pour son dernier segment.
      setScreenTitle(view.title);
      state.value = { status: 'ready', view, origin: null };
      return;
    }
    const resolu = await client.resolve(resolveScreen());
    state.value = { status: 'ready', view: resolu.dashboard, origin: resolu.origin };
  } catch (err) {
    if (err instanceof DashboardError && err.code === 'MRD-DASHBOARDS-030') {
      state.value = { status: 'impossible', message: err.message };
    } else {
      state.value = { status: 'error', message: err instanceof Error ? err.message : String(err) };
    }
  }
}

void load();

// --- Actions (posées dans la barre de contexte par `ContextActions`) ----------------

const ready = computed(() => (state.value.status === 'ready' ? state.value : null));
const view = computed<DashboardView | null>(() => ready.value?.view ?? null);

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
    // Le renommage validé met à jour le titre du fil d'Ariane (screenTitle.ts).
    setScreenTitle(renamed.title);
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

/** Tableau rendu : l'éphémère affiché (prop ou tableau jetable de l'agent) à la place
 *  des widgets de l'écran, sinon le tableau résolu. */
const displayed = computed<DashboardView | null>(() => shownEphemeral.value ?? view.value);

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

// --- Colonne d'assistant (shell.sdd « Montage dans les écrans », DashboardScreen.sdd
// « Colonne d'assistant ») ------------------------------------------------------------

/** Clé de mémorisation de l'état ouvert/fermé de l'assistant. */
const STORAGE_ASSISTANT_OPEN = 'vanyline.assistant.open';

/** Relit l'état mémorisé ; stockage absent, refusé, illisible ou valeur inattendue vaut
 *  le défaut — ouvert à partir de `md`, FERMÉ en dessous (la feuille plein écran
 *  couvrirait l'écran) — jamais une erreur. */
function readStoredAssistantOpen(): boolean {
  let raw: string | null;
  try {
    raw = localStorage.getItem(STORAGE_ASSISTANT_OPEN);
  } catch {
    raw = null;
  }
  if (raw === 'true') return true;
  if (raw === 'false') return false;
  return window.innerWidth >= MD_MIN_WIDTH;
}

const assistantOpen = ref(readStoredAssistantOpen());

/** Ouvre ou ferme l'assistant et mémorise l'état (stockage refusé : l'état ne sera pas
 *  relu au prochain chargement, jamais une erreur). */
function setAssistantOpen(open: boolean): void {
  assistantOpen.value = open;
  try {
    localStorage.setItem(STORAGE_ASSISTANT_OPEN, open ? 'true' : 'false');
  } catch {
    // Stockage refusé : l'état ne sera pas relu au prochain chargement.
  }
}

// --- Registre des pièces jointes de l'écran (sendToAssistant.sdd, Handles) -------------

/** Registre des pièces jointes de l'écran (`sendToAssistant.sdd`, Handles) : un par
 *  écran — il suit l'écran quand le tableau change (un rechargement remonte l'écran).
 *  Fourni à la grille ET au chat du panneau seulement quand l'écran a un chat à part
 *  (`AssistedBody` ci-dessous) ; sans chat, rien n'est fourni : aucun bouton. */
const attachments = createAttachments();

/** Corps du tableau avec son contexte d'assistant (`sendToAssistant.sdd`, Handles) :
 *  fournit le registre `ide-attachments` et l'action `open-assistant` (ouvre le
 *  panneau) à la grille ET au chat du panneau quand l'écran a un chat à part —
 *  l'écran retire le widget `chat` du tableau qu'il passe au rendu et le monte dans
 *  `AssistantPanel`, le moteur ne le voit donc jamais. Sans chat, rien n'est fourni :
 *  aucun bouton « Envoyer à l'assistant » n'est rendu. Le composant monte avec le
 *  corps (quand le tableau est prêt) : le provide suit l'écran quand le tableau
 *  change — un rechargement démonte puis remonte le corps. */
const AssistedBody = defineComponent({
  name: 'AssistedBody',
  props: { withChat: { type: Boolean, required: true } },
  setup(props, { slots }) {
    if (props.withChat) {
      provide('ide-attachments', attachments);
      provide('open-assistant', () => setAssistantOpen(true));
    }
    return () => slots.default?.();
  },
});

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
    <ContextActions v-if="ready !== null">
      <div class="dashboard-screen__actions">
        <span v-if="ready.origin === 'custom'" data-test="origin-badge" class="dashboard-screen__origin">
          personnalisé
        </span>
        <button
          type="button"
          data-test="btn-customize"
          class="ds-btn ds-btn--icon"
          aria-label="Personnaliser"
          title="Personnaliser"
          @click="editorOpen = true"
        >
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.8"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
            focusable="false"
          >
            <path d="M4 21v-7M4 10V3M12 21v-9M12 8V3M20 21v-5M20 12V3M1 14h6M9 8h6M17 16h6" />
          </svg>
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
        <button
          v-if="screenChat !== null"
          type="button"
          data-test="btn-assistant"
          class="ds-btn ds-btn--icon"
          aria-label="Assistant"
          title="Assistant"
          :aria-pressed="assistantOpen"
          @click="setAssistantOpen(!assistantOpen)"
        >
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.8"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
            focusable="false"
          >
            <path d="M21 11.5a8.38 8.38 0 0 1-.9 3.8 8.5 8.5 0 0 1-7.6 4.7 8.38 8.38 0 0 1-3.8-.9L3 21l1.9-5.7a8.38 8.38 0 0 1-.9-3.8 8.5 8.5 0 0 1 4.7-7.6 8.38 8.38 0 0 1 3.8-.9h.5a8.48 8.48 0 0 1 8 8v.5z" />
          </svg>
        </button>
      </div>
    </ContextActions>

    <p
      v-if="actionError !== null"
      data-test="screen-action-error"
      class="dashboard-screen__action-error"
      role="alert"
    >
      {{ actionError }}
    </p>

    <div v-if="shownEphemeral !== undefined" data-test="ephemeral-bar" class="dashboard-screen__ephemeral">
      <span>Dashboard éphémère — il disparaît au rechargement.</span>
      <button type="button" data-test="btn-back-dashboard" class="ds-btn" @click="exitEphemeral">
        Revenir au dashboard
      </button>
    </div>

    <div v-if="state.status === 'loading'" data-test="screen-loading" class="dashboard-screen__state">
      Chargement du dashboard…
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
      <!-- Corps avec le contexte d'assistant (sendToAssistant.sdd, Handles) : registre
           et ouverture fournis à la grille ET au chat du panneau, seulement si l'écran
           a un chat à part. Rendu en fragment : la mise en page de `main` (grille +
           colonne d'assistant) est inchangée. -->
      <AssistedBody :with-chat="screenChat !== null">
        <section class="dashboard-screen__grid" style="flex: 1; min-width: 0; min-height: 0">
          <DashboardRenderer v-if="gridDashboard !== null" :dashboard="gridDashboard" :context="context" />
        </section>
        <!-- Colonne d'assistant (shell.sdd « Montage dans les écrans ») : le panneau ne
             reçoit JAMAIS `open=false` — il ne rend rien quand fermé et détruirait la
             session ; on le masque plutôt par `shown`, pour que le chat reste monté une
             seule fois (fermé : il masque le contenu, il ne le détruit pas). -->
        <AssistantPanel
          v-if="screenChat !== null && view !== null"
          :open="true"
          :shown="assistantOpen"
          title="Assistant"
          @close="setAssistantOpen(false)"
        >
          <ChatWidget
            :key="screenChat.id"
            :config="screenChat.config"
            :id="screenChat.id"
            :dashboard="view.id ?? undefined"
            :project="props.projectName"
            :sandbox="props.sandboxName"
          />
        </AssistantPanel>
      </AssistedBody>
    </main>
  </div>
</template>

<style scoped>
.dashboard-screen {
  background: var(--bg);
}

.dashboard-screen__grid {
  /* Marge intérieure de 12 px (DashboardScreen.sdd « Marges ») : les widgets ne
     touchent ni le rail, ni la barre de contexte, ni la colonne d'assistant. */
  box-sizing: border-box;
  padding: 12px;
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

/* Bouton à icône nommé (« personnaliser en icône », 2026-12-24) : boîte carrée,
   même style que les icônes de la barre de contexte (`ScreenContextBar.vue`). */
.ds-btn--icon {
  background: var(--surface-2);
  color: var(--muted);
  width: var(--ctl-h, 32px);
  padding: 0;
  display: inline-flex;
  align-items: center;
  justify-content: center;
}

.ds-btn--icon svg {
  width: 16px;
  height: 16px;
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
/* Sous md, les commandes restent côte à côte (shell.sdd, « barre du bas et en-tête
   sur téléphone ») : c'est le texte voisin qui cède la place. */
@media (max-width: 767px) {
  .dashboard-screen__actions {
    flex: none;
    flex-wrap: nowrap;
  }
}
</style>