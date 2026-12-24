<script setup lang="ts">
// WidgetHeader.sdd — en-tête commun des blocs de dashboard : le titre (h2) à gauche,
// ses actions à droite (slot `actions`). `addLabel` ajoute un bouton « + » nommé par
// `aria-label` et `title`, qui émet `add` ; désactivé, `disabledReason` remplace le
// `title`. Couleurs exclusivement par les jetons de theme.css ; aucune dépendance.

defineProps<{
  /** Titre du bloc, rendu en `h2`. */
  title: string;
  /** Libellé du bouton « + » d'ajout ; absent, aucun bouton n'est rendu. */
  addLabel?: string;
  /** Désactive le bouton « + ». */
  disabled?: boolean;
  /** Remplace le `title` du bouton « + » quand il est désactivé. */
  disabledReason?: string;
}>();

const emit = defineEmits<{ add: [] }>();
</script>

<template>
  <header class="widget-header">
    <h2 class="widget-header__title">{{ title }}</h2>
    <div class="widget-header__actions">
      <slot name="actions" />
      <button
        v-if="addLabel"
        type="button"
        class="widget-header__add"
        :aria-label="addLabel"
        :title="disabled && disabledReason !== undefined ? disabledReason : addLabel"
        :disabled="disabled"
        @click="emit('add')"
      >+</button>
    </div>
  </header>
</template>

<style scoped>
.widget-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  min-width: 0;
  margin-bottom: 12px;
}

.widget-header__title {
  margin: 0;
  font-size: 14px;
  font-weight: 600;
  color: var(--text);
  overflow-wrap: anywhere;
}

.widget-header__actions {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-shrink: 0;
}

.widget-header__add {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
  padding: 0;
  border-radius: 6px;
  border: 1px solid var(--border);
  background: var(--surface-2);
  color: var(--text);
  font: inherit;
  font-size: 16px;
  line-height: 1;
  cursor: pointer;
}

.widget-header__add:hover {
  background: var(--accent-bg);
}

.widget-header__add:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: 2px;
}

.widget-header__add:disabled {
  color: var(--muted);
  cursor: default;
}
</style>