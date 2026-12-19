<!-- Contrat : ./shell.sdd (« ContextActions »). Slot SANS habillage : rend son contenu
     dans l'emplacement `#ctx-actions` de la barre de contexte de l'application
     (Teleport) quand cet emplacement existe, SINON en place (écran monté seul, tests,
     mobile sans barre). L'emplacement est résolu APRÈS le montage (`onMounted`),
     jamais au `setup` : un écran monté dans le même rendu que la barre (retour de
     l'IDE vers un écran hors IDE, premier chargement) ne doit pas se retrouver en
     place dans le contenu faute d'avoir vu la cible ; avant le montage, rien n'est
     rendu. C'est ainsi que les écrans placent leurs actions et leurs pastilles
     d'état dans l'unique barre du haut, sans qu'App.vue connaisse leur contenu.
     Aucune couleur, aucun style. -->
<script setup lang="ts">
import { onMounted, ref } from 'vue';

/** L'emplacement `#ctx-actions` de la barre de contexte, résolu au montage
 *  (`onMounted`) : la barre peut être montée dans le même rendu que l'écran. */
const target = ref<HTMLElement | null>(null);
/** Le montage a-t-il lieu ? Avant le montage, rien n'est rendu. */
const mounted = ref(false);

onMounted(() => {
  mounted.value = true;
  target.value = document.getElementById('ctx-actions');
});
</script>

<template>
  <Teleport v-if="mounted && target !== null" :to="target">
    <slot />
  </Teleport>
  <slot v-else-if="mounted" />
</template>