<script setup lang="ts">
import { computed } from 'vue';
import { useRoute } from 'vue-router';
import { activeNav } from './settings/navState';
import { useScreenTitle } from '../composables/screenTitle';

defineProps<{
  /** Rendu dans la barre d'état (fond `--accent`) : tous les textes reprennent la
   *  couleur de texte de la barre au lieu des jetons `--muted` / `--border` /
   *  `--text` (ide.sdd, Scenario « barre d'état lisible »). */
  inStatusBar?: boolean;
}>();

const route = useRoute();
/** Titre partagé posé par l'écran complémentaire (screenTitle.ts) : dernier segment
 *  de la route `dashboard` (« Accueil » seul tant qu'il est vide). */
const { title: screenTitle } = useScreenTitle();

/** Segments : [libellé, chemin] — "Accueil" est toujours le premier segment. */
const segments = computed<[string, string][]>(() => {
  // '/'          → [['Accueil', '/']]
  // '/p/:project' → [['Accueil', '/'], [projectName, '/p/' + projet encodé]]
  // '/p/:project/s/:sandbox' → [['Accueil', '/'], [projectName, '/p/' + projet encodé],
  //                              [sandboxName, '/p/' + projet encodé + '/s/' + sandbox encodée]]
  // '/p/:project/s/:sandbox/overview' (sandbox-overview) → même forme que l'IDE,
  //                              le lien du segment sandbox pointe sur …/overview
  // '/p/:project/d/:dashboardId' (dashboard) → [['Accueil', '/'],
  //                              [titre partagé, route]] — « Accueil » seul sans titre
  // '/settings'   → [['Accueil', '/'], ['Paramètres', '/settings'],
  //                   [activeNav.groupLabel, '/settings'],
  //                   [activeNav.screenLabel, '/settings']]
  if (route.path === '/') {
    return [['Accueil', '/']];
  }

  if (route.name === 'ide') {
    const projectName =
      typeof route.params.projectName === 'string' ? route.params.projectName : '';
    const sandboxName =
      typeof route.params.sandboxName === 'string' ? route.params.sandboxName : '';
    return [
      ['Accueil', '/'],
      [projectName, `/p/${encodeURIComponent(projectName)}`],
      [sandboxName, `/p/${encodeURIComponent(projectName)}/s/${encodeURIComponent(sandboxName)}`],
    ];
  }

  if (route.name === 'sandbox-overview') {
    const projectName =
      typeof route.params.projectName === 'string' ? route.params.projectName : '';
    const sandboxName =
      typeof route.params.sandboxName === 'string' ? route.params.sandboxName : '';
    return [
      ['Accueil', '/'],
      [projectName, `/p/${encodeURIComponent(projectName)}`],
      [
        sandboxName,
        `/p/${encodeURIComponent(projectName)}/s/${encodeURIComponent(sandboxName)}/overview`,
      ],
    ];
  }

  if (route.name === 'project') {
    const projectName =
      typeof route.params.projectName === 'string' ? route.params.projectName : '';
    return [
      ['Accueil', '/'],
      [projectName, `/p/${encodeURIComponent(projectName)}`],
    ];
  }

  // Tableau complémentaire : le titre est celui posé par l'écran (screenTitle.ts),
  // pas dans la route ; « Accueil » seul tant qu'il est vide.
  if (route.name === 'dashboard') {
    const titre = screenTitle.value;
    return titre === ''
      ? [['Accueil', '/']]
      : [['Accueil', '/'], [titre, route.fullPath]];
  }

  if (route.path === '/settings') {
    return [
      ['Accueil', '/'],
      ['Paramètres', '/settings'],
      [activeNav.value.groupLabel, '/settings'],
      [activeNav.value.screenLabel, '/settings'],
    ];
  }

  return [['Accueil', '/']];
});
/** Le segment parent visé par le lien « retour » sous md : l'avant-dernier segment ;
 *  absent quand il n'y a qu'un segment. */
const parentSegment = computed<[string, string] | null>(() =>
  segments.value.length > 1 ? segments.value[segments.value.length - 2]! : null,
);
</script>

<template>
  <nav class="breadcrumb" :class="{ 'breadcrumb--in-bar': inStatusBar }">
    <!-- Sous md le fil d'Ariane se réduit au dernier segment précédé d'un lien
         « retour » vers le parent (shell.sdd, « Barre de contexte ») ; le lien est
         masqué à partir de md par la règle CSS ci-dessous. -->
    <router-link
      v-if="parentSegment !== null"
      class="breadcrumb__back"
      :to="parentSegment[1]"
      aria-label="Retour"
    >‹</router-link>
    <template v-for="(segment, i) in segments" :key="segment[1]">
      <span v-if="i > 0" class="separator"> / </span>
      <router-link v-if="i < segments.length - 1" :to="segment[1]">
        {{ segment[0] }}
      </router-link>
      <span v-else class="current">{{ segment[0] }}</span>
    </template>
  </nav>
</template>

<style scoped>
.breadcrumb {
  display: flex;
  align-items: center;
  gap: 4px;
  font-size: 13px;
  white-space: nowrap;
}

.breadcrumb a {
  color: var(--muted);
  text-decoration: none;
}

.breadcrumb a:hover {
  color: var(--text);
}

.breadcrumb .separator {
  color: var(--border);
  padding: 0 4px;
}

.breadcrumb .current {
  color: var(--text);
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* Lien « retour » vers le segment parent : masqué à partir de md (le fil d'Ariane
   complet y fait le travail), affiché sous md où les segments non courants sont
   masqués (shell.sdd, Scenario fil_d_ariane_sous_md). */
.breadcrumb__back {
  display: none;
  color: var(--muted);
  text-decoration: none;
}

.breadcrumb__back:hover {
  color: var(--text);
}

@media (max-width: 767px) {
  .breadcrumb__back {
    display: inline;
  }
  .breadcrumb a:not(.breadcrumb__back),
  .breadcrumb .separator {
    display: none;
  }
}

/* Dans la barre d'état (fond `--accent`) : liens, séparateurs, segment courant et
   lien « retour » reprennent la couleur de texte de la barre — aucun jeton de
   couleur propre posé par-dessus (ide.sdd, Scenario « barre d'état lisible »).
   Ces règles suivent les règles de base : à spécificité égale, la dernière gagne. */
.breadcrumb--in-bar a,
.breadcrumb--in-bar a:hover,
.breadcrumb--in-bar .separator,
.breadcrumb--in-bar .current,
.breadcrumb--in-bar .breadcrumb__back,
.breadcrumb--in-bar .breadcrumb__back:hover {
  color: inherit;
}
</style>
