<script setup lang="ts">
defineProps<{ label: string; topAlign?: boolean }>();
</script>

<template>
  <label class="field" :class="{ 'field--top': topAlign }">
    <span class="field-label">{{ label }}</span>
    <!-- Tout le contenu du slot tient dans UN conteneur en seconde colonne
         (Field.sdd, Must « plusieurs éléments s'y empilent, aucun ne retombe
         sous le libellé ») : sans lui, chaque élément du slot devenait un
         enfant direct de la grille `.field` et retombait sous le libellé. -->
    <div class="field-content">
      <slot />
    </div>
  </label>
</template>

<style scoped>
/* .field-input (appliqué au contrôle passé en slot) vit dans style.css :
   authoré dans le template de l'appelant, il ne serait pas atteint par le
   CSS scoped de ce composant. */
.field {
  display: grid;
  grid-template-columns: auto 1fr;
  gap: 8px 12px;
  align-items: center;
  margin-bottom: 12px;
}
.field.field--top {
  align-items: start;
}

.field-content {
  /* Le conteneur peut rétrécir (Field.sdd, Must) : les contrôles qu'il
     contient occupent sa largeur. */
  min-width: 0;
}

.field-label {
  font-size: 12px;
  font-weight: 600;
  color: #6a7185;
  text-transform: uppercase;
}
.field--top .field-label {
  padding-top: 6px;
}
</style>
