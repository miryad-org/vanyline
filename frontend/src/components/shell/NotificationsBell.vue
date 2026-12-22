<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted } from 'vue';
import { useRouter } from 'vue-router';
import { useNotifications } from '../../composables/notifications';

// Contrat : ./notifications.sdd (« NotificationsBell »). Bouton à badge dans le rail
// (à partir de `md`) et la barre d'onglets (dessous) : UNE instance, posée par `AppNav`,
// habillée comme les autres entrées (`.app-nav-link`, boîte commune — shell.sdd
// « Alignement »). Badge masqué à zéro, « 99+ » au-delà ; `aria-label` « Notifications »
// (+ nombre de non lues). L'interrogation suit la vie de la cloche : `start()` au
// montage, `stop()` au démontage (`Must` : aucune interrogation avant la connexion,
// `stop()` à la déconnexion). La cloche et chaque ligne sont des boutons natifs
// (`Must` clavier : Entrée/Espace).

const router = useRouter();
const { unread, start, stop } = useNotifications();

/** Texte du badge : masqué à zéro (`null`), « 99+ » au-delà de 99 (contrat). */
const badge = computed<string | null>(() => {
  const n = unread.value;
  if (n <= 0) return null;
  return n > 99 ? '99+' : String(n);
});

/** « Notifications » (+ le nombre de non lues quand il y en a) — le badge porte
 *  `aria-hidden`, le libellé accessible porte le compteur. */
const ariaLabel = computed(() =>
  unread.value > 0 ? `Notifications (${unread.value})` : 'Notifications',
);

onMounted(() => start());
onBeforeUnmount(() => stop());

/** Ouvre la boîte de réception (`notifications.sdd` : « ouvre `/notifications` »).
 *  La route est déclarée dans router.sdd ; son montage dans router.ts est le lot 16. */
function open(): void {
  void router.push('/notifications');
}
</script>

<template>
  <button
    type="button"
    class="app-nav-link notif-bell"
    :aria-label="ariaLabel"
    @click="open"
  >
    <span class="notif-bell-icon">
      <svg
        class="notif-bell-svg"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="1.8"
        stroke-linecap="round"
        stroke-linejoin="round"
        aria-hidden="true"
        focusable="false"
      >
        <path d="M6 8a6 6 0 0 1 12 0c0 7 3 9 3 9H3s3-2 3-9" />
        <path d="M10.3 21a1.94 1.94 0 0 0 3.4 0" />
      </svg>
      <span v-if="badge" class="notif-bell-badge" aria-hidden="true">{{ badge }}</span>
    </span>
    <span class="notif-bell-label">Notifications</span>
  </button>
</template>

<style scoped>
/* La cloche partage la boîte des entrées (`.app-nav-link` d'AppNav — le CSS scopé du
   parent s'applique à la racine du composant enfant) ; le badge s'ancre sur l'icône,
   dans le rail comme dans la barre d'onglets. Couleurs : jetons de theme.css seulement
   (`notifications.sdd`, `Must`) — `--err` pour l'état « non lues », jamais décoration. */
.notif-bell-icon {
  position: relative;
  display: inline-flex;
}
.notif-bell-svg {
  width: 20px;
  height: 20px;
  flex: none;
}
.notif-bell-badge {
  position: absolute;
  top: -6px;
  right: -10px;
  min-width: 16px;
  padding: 0 4px;
  box-sizing: border-box;
  border-radius: 999px;
  background: var(--err);
  color: var(--bg);
  font-size: 10px;
  font-weight: 600;
  line-height: 16px;
  text-align: center;
}
/* Libellé : masqué sur le rail (nom accessible porté par aria-label), visible sous
   l'icône dans la barre d'onglets (shell.sdd — même comportement qu'`.app-nav-label`). */
.notif-bell-label {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  clip: rect(0 0 0 0);
  white-space: nowrap;
}
@media (max-width: 767px) {
  .notif-bell-label {
    position: static;
    width: auto;
    height: auto;
    clip: auto;
    overflow: visible;
  }
}
</style>