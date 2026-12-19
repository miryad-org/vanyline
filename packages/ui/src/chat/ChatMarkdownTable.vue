<script setup lang="ts">
// Remplace le `<table>` de comark par un conteneur défilant
// (`chatRender.sdd`, Exposes `ChatMarkdown` et Scenario tableau_lisible).
// Le contenu (thead/tbody/tr) arrive en slot par défaut ; les styles des
// cellules ciblent ce contenu via :deep (rendu hors du scope de ce composant).
</script>

<template>
  <div class="chat-table-scroll">
    <table>
      <slot />
    </table>
  </div>
</template>

<style scoped>
.chat-table-scroll {
  overflow-x: auto;
  margin: 0 0 8px;
}

.chat-table-scroll :deep(table) {
  border-collapse: collapse;
}

.chat-table-scroll :deep(th),
.chat-table-scroll :deep(td) {
  padding: 4px 8px;
  border: 1px solid var(--border);
}

.chat-table-scroll :deep(tr:first-child) {
  background: var(--surface-2);
}
</style>