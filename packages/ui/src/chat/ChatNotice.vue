<script setup lang="ts">
/** Notice d'un message de chat (`chatRender.sdd`, Exposes `ChatNotice`) :
 *  ligne d'avertissement `--warn` (icône SVG), `role="status"` ; `--err` pour
 *  une notice d'échec. Couleurs exclusivement par les jetons de
 *  `frontend/src/theme.css` (Must `chatRender.sdd`). Rien n'est journalisé. */
defineProps<{
  /** Texte de la notice. */
  text: string;
  /** Sévérité : avertissement (défaut) ou échec. */
  kind?: 'warn' | 'err';
}>();
</script>

<template>
  <div
    class="chat-notice"
    :class="kind === 'err' ? 'chat-notice--err' : 'chat-notice--warn'"
    role="status"
  >
    <svg
      class="chat-notice__icon"
      viewBox="0 0 16 16"
      width="14"
      height="14"
      aria-hidden="true"
      fill="none"
      stroke="currentColor"
      stroke-width="1.5"
      stroke-linecap="round"
      stroke-linejoin="round"
    >
      <path d="M8 2 L14.5 13.5 H1.5 Z" />
      <line x1="8" y1="6.5" x2="8" y2="10" />
      <line x1="8" y1="11.9" x2="8" y2="12" />
    </svg>
    <span class="chat-notice__text">{{ text }}</span>
  </div>
</template>

<style scoped>
.chat-notice {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 4px 8px;
  font-size: 12px;
}

.chat-notice--warn {
  color: var(--warn);
}

.chat-notice--err {
  color: var(--err);
}

.chat-notice__icon {
  flex: none;
}
</style>