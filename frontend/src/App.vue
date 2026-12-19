<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { useRoute } from 'vue-router';
import { createApiClient } from './api/client';
import type { ProjectInfo, SandboxInfo } from './components/dashboards/useDashboardData';
import AppBreadcrumb from './components/AppBreadcrumb.vue';
import AppNav from './components/shell/AppNav.vue';
import MenuBar from './components/MenuBar.vue';
import StatusBar from './components/StatusBar.vue';

const route = useRoute();
const isIdeRoute = computed(() => route.name === 'ide');
/** Clé de remontée des écrans de tableau (`router.sdd`, tâche « Navigation entre écrans ») :
 *  les quatre routes de tableau montent le même composant ; clées par `route.fullPath`, elles
 *  sont remontées à chaque changement de requête — tableau résolu, données et chat sont ceux
 *  de la nouvelle route. Les autres routes, IDE compris, ne sont jamais remontées par un
 *  changement de requête : leur clé vaut `undefined` (pas de clé). */
const screenKey = computed(() =>
  route.meta.dashboardScreen === true ? route.fullPath : undefined,
);
// Plus de "media-station" en dur : le workspace vient de la route.
// Hors route IDE (pas de sandbox) → chaîne vide.
/** La vue de sandbox porte sa propre barre d'onglets mobile : celle du shell est retirée sous md. */
const ownsBottomBar = computed(() => route.name === 'sandbox-overview');
const workspace = computed(() =>
  typeof route.params.sandboxName === 'string' ? route.params.sandboxName : '',
);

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
      <StatusBar :workspace="workspace" :extended="true" />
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
  </UApp>
</template>

<style scoped>
.shell {
  height: 100%;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}
.shell-ide {
  background: #10192c;
}
.topbar {
  flex: none;
  height: 34px;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 8px 0 6px;
  background: #000c18;
  border-bottom: 1px solid #1c1c2a;
  color: white;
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
