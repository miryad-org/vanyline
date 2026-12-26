<script setup lang="ts">
import { computed, onMounted, provide, ref } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { createApiClient } from './api/client';
import type { ProjectInfo, SandboxInfo } from './components/dashboards/useDashboardData';
import AppBreadcrumb from './components/AppBreadcrumb.vue';
import AppNav from './components/shell/AppNav.vue';
import MenuBar from './components/MenuBar.vue';
import StatusBar from './components/StatusBar.vue';
import EphemeralOverlay from './components/EphemeralOverlay.vue';
import {
  declareUnsavedInput,
  installUiActions,
  UNSAVED_INPUT_KEY,
  useAssistantNavigation,
  useEphemeralDashboard,
} from './uiActions';

const route = useRoute();
const router = useRouter();
const isIdeRoute = computed(() => route.name === 'ide');
/** Clé de remontée des écrans (`router.sdd`, tâche « Navigation entre écrans » ;
 *  `ide.sdd`, Scenario « changer de sandbox depuis l'IDE remonte la coquille ») :
 *  les quatre routes de tableau montent le même composant ; clées par `route.fullPath`, elles
 *  sont remontées à chaque changement de requête — tableau résolu, données et chat sont ceux
 *  de la nouvelle route. La route IDE est clée par le projet et la sandbox de la route :
 *  passer d'une sandbox à l'autre remonte la coquille (connexions, contexte de données,
 *  explorateur) ; un changement de la seule query (le fichier ouvert, `file=`) ne la
 *  remonte pas. Les autres routes ne sont jamais remontées par un changement de requête :
 *  leur clé vaut `undefined` (pas de clé). */
const screenKey = computed(() => {
  if (route.meta.dashboardScreen === true) return route.fullPath;
  if (route.name === 'ide') return `ide:${route.params.projectName}:${route.params.sandboxName}`;
  return undefined;
});
// Plus de "media-station" en dur : la barre d'état lit elle-même la sandbox de la
// route (`GET /api/sandboxes/<nom>`), plus de prop `workspace` (ide.sdd, Scenario
// « barre d'état sans valeur factice »).
/** La vue de sandbox porte sa propre barre d'onglets mobile : celle du shell est retirée sous md. */
const ownsBottomBar = computed(() => route.name === 'sandbox-overview');

// --- Actions d'interface (`uiActions.sdd`) --------------------------------------------

/** Le routeur installé à la racine : `navigate` (événement d'hôte du chat) y pousse les
 *  destinations par leur nom, et le tableau jetable disparaît au changement de route. */
installUiActions(router);
/** Le déclarant de saisie non enregistrée est fourni à la racine (`uiActions.sdd`,
 *  Scenario « plusieurs écrans déclarent leur saisie ») : les composants agnostiques
 *  (coque de configuration) l'injectent sous `vanyline.unsavedInput`. */
provide(UNSAVED_INPUT_KEY, declareUnsavedInput);
const { dashboard: ephemeralDashboard, dismiss: dismissEphemeralDashboard } = useEphemeralDashboard();
const { opened: assistantOpened, goBack: revenirArriere } = useAssistantNavigation();
/** L'écran courant est un écran de tableau : le tableau jetable y est rendu par
 *  l'écran lui-même (`DashboardScreen`), jamais dans la superposition. */
const isDashboardScreen = computed(() => route.meta.dashboardScreen === true);

// --- Rail : listes de projets et de sandboxes (layout.sdd, « Rail ») -------------------

/** Noms passés à `AppNav` : chargés au montage, jamais à chaque navigation. */
const navProjects = ref<string[]>([]);
const navSandboxes = ref<{ project: string; name: string }[]>([]);

/** Charge les deux listes via le client REST existant. Un échec de chargement laisse
 *  la liste vide — jamais d'affichée d'erreur (contrat : layout.sdd, « Rail »). */
async function loadNavLists(): Promise<void> {
  const client = createApiClient();
  try {
    const res = await client.get<ProjectInfo[] | { items: ProjectInfo[] }>('/api/projects');
    const list = Array.isArray(res) ? res : (res?.items ?? []);
    navProjects.value = list.map((p) => p.metadata.name);
  } catch {
    navProjects.value = [];
  }
  try {
    const res = await client.get<SandboxInfo[] | { items: SandboxInfo[] }>('/api/sandboxes');
    const list = Array.isArray(res) ? res : (res?.items ?? []);
    navSandboxes.value = list.map((s) => ({ project: s.spec.project, name: s.metadata.name }));
  } catch {
    navSandboxes.value = [];
  }
}

onMounted(() => {
  void loadNavLists();
});
</script>

<template>
  <UApp>
    <!-- Route IDE : coquille inchangée (barre de menu, dock, barre d'état). -->
    <div v-if="isIdeRoute" class="shell shell-ide">
      <div class="topbar">
        <MenuBar />
      </div>
      <div class="dock">
        <router-view :key="screenKey" />
      </div>
      <StatusBar :extended="true" />
    </div>
    <!-- Hors IDE : shell commun (cf. components/shell/shell.sdd). La page ne défile jamais ;
         seule la région de contenu défile. -->
    <div v-else class="shell shell-app" :class="{ 'shell-app--own-bar': ownsBottomBar }">
      <AppNav :projects="navProjects" :sandboxes="navSandboxes" />
      <div class="app-main">
        <div class="ctx-bar">
          <AppBreadcrumb />
          <div id="ctx-actions" class="ctx-actions"></div>
        </div>
        <div class="app-content">
          <router-view :key="screenKey" />
        </div>
      </div>
    </div>

    <!-- Actions d'interface (`uiActions.sdd`) : le tableau jetable affiché par-dessus
         les écrans qui ne sont pas des tableaux (paramètres, IDE), et la notification
         « Ouvert par l'assistant » avec « Revenir ». Montées à la racine : au-dessus
         de la coquille, quel que soit l'écran. -->
    <EphemeralOverlay
      v-if="ephemeralDashboard !== null && !isDashboardScreen"
      :dashboard="ephemeralDashboard"
      @close="dismissEphemeralDashboard"
    />
    <div v-if="assistantOpened" data-test="assistant-notification" class="assistant-notification" role="status">
      <span>Ouvert par l'assistant</span>
      <button type="button" data-test="btn-revenir" class="assistant-notification__btn" @click="revenirArriere">
        Revenir
      </button>
    </div>
  </UApp>
</template>

<style scoped>
.shell {
  height: 100%;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}
/* Coquille IDE : les couleurs viennent des jetons de `theme.css`
   (ide.sdd, Scenarios « barre de menu au thème » et « aucune couleur en dur
   autour de l'IDE ») — aucun aplat propre à l'IDE. */
.shell-ide {
  background: var(--bg);
  color: var(--text);
}
.topbar {
  flex: none;
  height: 34px;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 8px 0 6px;
  background: var(--surface);
  border-bottom: 1px solid var(--border);
  color: var(--muted);
  font-size: 13px;
}
.dock {
  flex: 1;
  min-height: 0;
  overflow: hidden;
}

/* Shell hors IDE : rail à gauche à partir de md, barre d'onglets en bas en dessous. */
.shell-app {
  flex-direction: row;
  background: var(--bg);
  color: var(--text);
}
.app-main {
  flex: 1;
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
}
/* Barre de contexte unique (shell.sdd, « Barre de contexte ») : fil d'Ariane à gauche,
   emplacement des actions à droite. Hauteur var(--ctl-h) + 4 px au plus ; jamais
   d'enroulement à partir de md, le fil d'Ariane et les actions passent à la ligne
   sous md (règle @media plus bas). */
.ctx-bar {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  min-height: calc(var(--ctl-h) + 4px);
  padding: 0 12px;
  border-bottom: 1px solid var(--border);
  background: var(--bg);
  color: var(--muted);
  font-size: 12px;
}
.ctx-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}
.app-content {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: auto;
}

/* Notification « Ouvert par l'assistant » (`uiActions.sdd`) : au-dessus de la coquille,
   en bas à droite ; la superposition du tableau jetable passe dessous. */
.assistant-notification {
  position: fixed;
  right: 16px;
  bottom: 16px;
  z-index: 1001;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 8px 12px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--surface);
  color: var(--text);
  font-size: 13px;
}
.assistant-notification__btn {
  flex: none;
  height: var(--ctl-h);
  padding: 0 12px;
  font-size: 13px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--surface-2);
  color: var(--text);
  cursor: pointer;
}

@media (max-width: 767px) {
  .shell-app--own-bar :deep(.app-nav) {
    display: none;
  }
  .shell-app {
    /* La nav est en premier dans le DOM : column-reverse la place en bas. */
    flex-direction: column-reverse;
  }
  /* Sous md, le fil d'Ariane se réduit et les actions passent à la ligne
     (shell.sdd, « Barre de contexte ») — jamais d'enroulement à partir de md. */
  .ctx-bar {
    flex-wrap: wrap;
  }
}
</style>
