<script setup lang="ts">
import { computed, ref } from 'vue';
import type { lymaille } from '@vanyline/protocol';

/** Bandeau de la todo d'une session (`ContextChat.sdd`, Must « Todo de la
 *  session ») : la liste COMPLÈTE portée par les `todo_changed` du flux.
 *  Replié (défaut) : « Tâches 2/5 » (faites/total), un chevron et la tâche en
 *  cours s'il y en a une, sur une ligne. Déplié au clic sur l'en-tête : toutes
 *  les tâches dans l'ordre de la liste, les faites barrées, la tâche en cours
 *  mise en évidence, les tâches à venir normales ; chaque état a un signe et
 *  un nom accessible. L'état replié ou déplié est gardé pendant que la liste
 *  avance (le composant vit tant que la liste est non vide). Hauteur bornée
 *  avec défilement interne, utilisable à 360 px. Liste vide : pas de bandeau. */
const props = defineProps<{ items: lymaille.TodoEntry[] }>();

/** Replié par défaut ; l'état est gardé pendant que la liste avance. */
const expanded = ref(false);

const total = computed(() => props.items.length);
const doneCount = computed(() => props.items.filter((item) => item.status === 'done').length);
const current = computed(() => props.items.find((item) => item.status === 'in_progress') ?? null);

/** Nom accessible de chaque état (le signe est décoratif). */
const ETAT_NOM: Record<lymaille.TodoEntry['status'], string> = {
  done: 'faite',
  in_progress: 'en cours',
  pending: 'à venir',
};

/** Signe de chaque état : décoratif (`aria-hidden`), le nom accessible est le
 *  texte de l'état. */
const ETAT_SIGNE: Record<lymaille.TodoEntry['status'], string> = {
  done: '✓',
  in_progress: '▶',
  pending: '○',
};

function toggle(): void {
  expanded.value = !expanded.value;
}
</script>

<template>
  <section v-if="items.length > 0" class="chat-todo" aria-label="Tâches de la session">
    <button
      type="button"
      class="chat-todo__header"
      :aria-expanded="expanded"
      @click="toggle"
    >
      <span class="chat-todo__count">Tâches {{ doneCount }}/{{ total }}</span>
      <span v-if="!expanded && current !== null" class="chat-todo__current">{{ current.text }}</span>
      <span
        class="chat-todo__chevron"
        :class="{ 'chat-todo__chevron--ouverte': expanded }"
        aria-hidden="true"
      >▾</span>
    </button>
    <ol v-if="expanded" class="chat-todo__list">
      <li
        v-for="item in items"
        :key="item.id"
        class="chat-todo__item"
        :class="`chat-todo__item--${item.status}`"
      >
        <span class="chat-todo__sign" aria-hidden="true">{{ ETAT_SIGNE[item.status] }}</span>
        <span class="chat-todo__etat">{{ ETAT_NOM[item.status] }}</span>
        <span class="chat-todo__texte">{{ item.text }}</span>
      </li>
    </ol>
  </section>
</template>

<style scoped>
/* Bandeau au-dessus du chat : densité du chat, jetons de thème (layout.sdd —
   contrôles à var(--ctl-h)). */
.chat-todo {
  border-bottom: 1px solid var(--border);
  background: var(--surface-2);
  font-size: 13px;
}

.chat-todo__header {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  min-height: var(--ctl-h);
  padding: 4px 16px;
  border: 0;
  background: transparent;
  color: var(--text);
  font: inherit;
  font-size: 13px;
  text-align: left;
  cursor: pointer;
}

.chat-todo__count {
  flex: none;
  font-weight: 600;
}

/* La tâche en cours, repliée : sur la même ligne, tronquée. */
.chat-todo__current {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--muted);
}

.chat-todo__chevron {
  flex: none;
  margin-left: auto;
  color: var(--muted);
}

.chat-todo__chevron--ouverte {
  transform: rotate(180deg);
}

/* Hauteur bornée : défilement interne, utilisable à 360 px (les lignes
   replient leur texte, jamais de défilement horizontal). */
.chat-todo__list {
  max-height: 160px;
  margin: 0;
  padding: 0 16px 8px;
  list-style: none;
  overflow-y: auto;
}

.chat-todo__item {
  display: flex;
  align-items: baseline;
  gap: 8px;
  padding: 2px 0;
  min-width: 0;
}

.chat-todo__sign {
  flex: none;
}

.chat-todo__etat {
  flex: none;
  font-size: 11px;
  color: var(--muted);
}

.chat-todo__texte {
  min-width: 0;
  overflow-wrap: anywhere;
}

/* La tâche en cours, mise en évidence. */
.chat-todo__item--in_progress .chat-todo__texte {
  color: var(--accent);
  font-weight: 600;
}

/* Les tâches faites, barrées. */
.chat-todo__item--done .chat-todo__texte {
  color: var(--muted);
  text-decoration: line-through;
}
</style>