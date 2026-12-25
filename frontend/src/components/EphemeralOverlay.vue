<script setup lang="ts">
import { computed } from 'vue';
import { useRoute } from 'vue-router';
import type { DashboardView } from '@vanyline/protocol';
import DashboardRenderer from './dashboards/DashboardRenderer.vue';
import type { MountContext } from './dashboards/widgetRegistry';

/** Superposition du tableau jetable (`uiActions.sdd`, `Exposes`) : affichage par-dessus
 *  les écrans qui ne sont pas des tableaux (paramètres, IDE), avec « Fermer ». Le
 *  tableau est rendu par le moteur habituel (`DashboardRenderer`) ; aucune requête
 *  d'écriture n'est émise — le tableau n'est jamais stocké (`Handles`). Monteé à la
 *  racine de l'application par `App.vue` ; les écrans de tableau, eux, le rendent à la
 *  place du leur (`DashboardScreen`). */
const props = defineProps<{ dashboard: DashboardView }>();
const emit = defineEmits<{ close: [] }>();

/** Contexte de la route courante : les types de domaine (refusés pour un tableau
 *  jetable par le serveur, `ui_module.sdd`) y trouveraient projet/sandbox si l'écran
 *  les porte ; les types génériques n'en ont pas besoin. */
const route = useRoute();
const context = computed<MountContext>(() => ({
  project: typeof route.params.projectName === 'string' ? route.params.projectName : undefined,
  sandbox: typeof route.params.sandboxName === 'string' ? route.params.sandboxName : undefined,
}));
</script>

<template>
  <div
    data-test="ephemeral-overlay"
    class="ephemeral-overlay"
    role="dialog"
    aria-label="Tableau proposé par l'assistant"
  >
    <header class="ephemeral-overlay__bar">
      <span class="ephemeral-overlay__title">{{ props.dashboard.title }}</span>
      <button
        type="button"
        data-test="btn-close-ephemeral"
        class="ephemeral-overlay__close"
        @click="emit('close')"
      >
        Fermer
      </button>
    </header>
    <div class="ephemeral-overlay__body">
      <DashboardRenderer :dashboard="props.dashboard" :context="context" />
    </div>
  </div>
</template>

<style scoped>
/* Par-dessus les écrans qui ne sont pas des tableaux (paramètres, IDE) : la coquille
   est recouverte, la page ne défile pas (`layout.sdd`) — seule la région du tableau
   défile en interne. */
.ephemeral-overlay {
  position: fixed;
  inset: 0;
  z-index: 1000;
  display: flex;
  flex-direction: column;
  min-height: 0;
  background: var(--bg);
  color: var(--text);
}

.ephemeral-overlay__bar {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  min-height: calc(var(--ctl-h) + 8px);
  padding: 0 12px;
  border-bottom: 1px solid var(--border);
  background: var(--surface);
}

.ephemeral-overlay__title {
  font-size: 13px;
  color: var(--muted);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.ephemeral-overlay__close {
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

.ephemeral-overlay__body {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}
</style>