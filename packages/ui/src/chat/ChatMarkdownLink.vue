<script setup lang="ts">
import { computed, useAttrs } from 'vue';

/** Lien markdown (`chatRender.sdd`, Handles « Sécurité ») : cliquable seulement
 *  pour les schémas `http://`, `https://` et `mailto:` — insensibles à la casse
 *  et en toute tête de l'href, sans tolérer d'espace de tête (les navigateurs
 *  l'ignorent : un href trompeur sinon passerait). Autre schéma : texte seul. */
const attrs = useAttrs();

const href = computed(() => (typeof attrs.href === 'string' ? attrs.href : ''));
const allowed = computed(() => /^(?:https?:\/\/|mailto:)/i.test(href.value));
</script>

<template>
  <a v-if="allowed" :href="href" target="_blank" rel="noopener noreferrer">
    <slot />
  </a>
  <span v-else>
    <slot />
  </span>
</template>