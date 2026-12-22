// Contrat : ./notifications.sdd (« useNotifications »). État réactif PARTAGÉ de la cloche
// — un seul compteur pour toute l'application (état au niveau du module, comme
// `screenTitle.ts`). `start()` interroge toutes les 30 s tant que l'onglet est visible
// (`document.visibilityState`) et à chaque retour au premier plan ; `stop()` arrête ; un
// échec d'interrogation garde la dernière valeur et ne remonte aucune erreur à l'écran.
import { ref, type Ref } from 'vue';
import { createApiClient } from '../api/client';
import { createNotificationsClient } from '../api/notificationsClient';

/** Intervalle d'interrogation de la cloche (`notifications.sdd`, `Exposes` ;
 *  `dsd/app/notifications.md#OI-2` : 30 s, onglet visible). */
const POLL_MS = 30_000;

/** Compteur de non lues partagé (un seul dans l'application). */
const unread = ref(0);

/** Client unique du store (cookie, erreurs typées — contrat `api/client.sdd`). */
const client = createNotificationsClient(createApiClient());

let running = false;
let timer: ReturnType<typeof setInterval> | null = null;

function isVisible(): boolean {
  return document.visibilityState !== 'hidden';
}

/** Interroge les compteurs. Un échec garde la dernière valeur et ne rejette jamais
 *  (`notifications.sdd`, Scenario « échec silencieux » : aucune erreur à l'écran). */
async function poll(): Promise<void> {
  try {
    const counts = await client.getCounts();
    unread.value = counts.unread;
  } catch {
    // Échec silencieux : la dernière valeur tient jusqu'à l'interrogation suivante.
  }
}

function clearTimer(): void {
  if (timer !== null) {
    clearInterval(timer);
    timer = null;
  }
}

function startTimer(): void {
  clearTimer();
  timer = setInterval(() => {
    if (isVisible()) void poll();
  }, POLL_MS);
}

/** Au retour au premier plan : interrogation immédiate puis cadence de 30 s ; au
 *  masquage : plus aucune interrogation (Scenario « interrogation tant que visible »). */
function onVisibilityChange(): void {
  if (!running) return;
  if (isVisible()) {
    void poll();
    startTimer();
  } else {
    clearTimer();
  }
}

/** Le compteur de non lues partagé et ses gestes (contrat : `notifications.sdd`,
 *  `Exposes`). `start()` est idempotent ; `stop()` rend la main (démontage de la cloche,
 *  déconnexion — `Must` : aucune interrogation avant la connexion). */
export function useNotifications(): {
  unread: Readonly<Ref<number>>;
  refresh(): Promise<void>;
  start(): void;
  stop(): void;
} {
  return {
    unread,
    refresh: poll,
    start(): void {
      if (running) return;
      running = true;
      document.addEventListener('visibilitychange', onVisibilityChange);
      if (isVisible()) {
        void poll();
        startTimer();
      }
      // Onglet masqué au démarrage : aucune interrogation, la première vient au retour
      // au premier plan (`onVisibilityChange`).
    },
    stop(): void {
      running = false;
      clearTimer();
      document.removeEventListener('visibilitychange', onVisibilityChange);
    },
  };
}