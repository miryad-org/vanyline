<script setup lang="ts">
// Contrat : ArtifactView.sdd `Exposes` — widget `artifacts` : `ArtifactList` du projet de
// l'écran (`config` `{}`). Le registre (`widgetRegistry.sdd`) exige un projet
// (`needs.project`) : monté hors contexte projet, le widget l'annonce et ne rend aucune
// liste (même garde que DashboardsWidget).

import ArtifactList from '../../artifacts/ArtifactList.vue';
import WidgetHeader from '../../common/WidgetHeader.vue';

defineProps<{
  config?: unknown;
  /** Projet de l'écran — EXIGÉ par ce widget (le registre refuse le montage sans lui). */
  project?: string;
}>();
</script>

<template>
  <div class="artifacts-widget" data-widget="artifacts">
    <p v-if="project === undefined" class="aw-error" role="alert">
      Le widget artifacts exige un projet.
    </p>
    <template v-else>
      <!-- En-tête du bloc (Retours UI 2026-12-24, lot G) : « Artefacts », sans action
           d'ajout ; le vide de la liste tient en UNE ligne discrète. -->
      <WidgetHeader title="Artefacts" />
      <ArtifactList :project-name="project" />
    </template>
  </div>
</template>

<style scoped>
/* Tokens du thème (theme.css) ; aucune couleur en dur. */
.artifacts-widget {
  min-width: 0;
  overflow-x: hidden;
}

.aw-error {
  margin: 0;
  color: var(--err);
  font-size: 13px;
  overflow-wrap: anywhere;
}
</style>