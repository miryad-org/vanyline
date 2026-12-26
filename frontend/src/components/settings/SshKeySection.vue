<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue';
import { ApiError, createApiClient } from '../../api/client';

// Contrat : `frontend/src/frontend.sdd` (Scenario « clé SSH au compte ») et
// `app/src/api/me.sdd` (`GET`/`POST /api/me/ssh-key` → `{ publicKey: string | null }`).
// Section « Clé SSH » de l'écran « Mon compte » : sans clé, un bouton « Créer ma clé » ;
// après POST, la clé peut ne pas être prête — on la relit par GET toutes les 3 s
// (« en préparation ») jusqu'à l'obtenir, le marquage s'arrêtant au démontage ou au
// délai de 2 min (préparation déclarée en échec, `role="alert"` + « Réessayer »). Avec une
// clé : la clé publique avec « Copier » et la phrase d'ajout à la forge. La clé privée
// n'apparaît JAMAIS ici — l'API ne rend que la clé publique.

const POLL_DELAY_MS = 3000;
/** Au-delà de ce délai sans clé, la préparation est déclarée en échec (contrat :
 *  `SshKeySection.sdd` — « Après 2 min sans clé : la relecture cesse, un role=alert … »). */
const PREPARE_TIMEOUT_MS = 120_000;

const client = createApiClient();

/** Clé publique rendue par l'API ; `null` : pas encore de clé. */
const publicKey = ref<string | null>(null);
const loading = ref(true);
/** Erreur affichée (`role="alert"`) ; `null` : rien à signaler. */
const error = ref<string | null>(null);
/** POST envoyé, clé pas encore là : relectures en cours (« en préparation »). */
const preparing = ref(false);

/** Minuterie de relecture ; `null` : aucune relecture en cours. */
let poll: ReturnType<typeof setInterval> | null = null;
/** Minuterie du délai de préparation (2 min) ; `null` : aucune en cours. */
let prepareDeadline: ReturnType<typeof setTimeout> | null = null;

function describe(err: unknown): string {
  return err instanceof ApiError ? err.message : String(err);
}

/** Écran quitté : une réponse tardive ne doit plus démarrer de relecture. */
let unmounted = false;

function stopPolling(): void {
  if (poll !== null) {
    clearInterval(poll);
    poll = null;
  }
  if (prepareDeadline !== null) {
    clearTimeout(prepareDeadline);
    prepareDeadline = null;
  }
}

interface SshKey {
  publicKey: string | null;
}

/** Relecture de la clé ; rend vrai si la clé est obtenue (arrêt du marquage). */
async function pollOnce(): Promise<boolean> {
  try {
    const key = await client.get<SshKey>('/api/me/ssh-key');
    publicKey.value = key.publicKey;
    if (key.publicKey !== null) {
      error.value = null;
      return true;
    }
  } catch (err) {
    // Erreur transitoire de relecture : affichée, la relecture continue.
    error.value = describe(err);
  }
  return false;
}

/** Démarre la relecture périodique (toutes les 3 s) jusqu'à la clé obtenue ou au délai
 *  de 2 min écoulé (préparation déclarée en échec). */
function startPolling(): void {
  stopPolling();
  if (unmounted) return;
  poll = setInterval(async () => {
    const obtained = await pollOnce();
    if (obtained) {
      preparing.value = false;
      stopPolling();
    }
  }, POLL_DELAY_MS);
  prepareDeadline = setTimeout(() => {
    preparing.value = false;
    stopPolling();
    error.value =
      "La préparation de la clé n'aboutit pas (clé protégée par une phrase de passe, ou " +
      "initialisation en échec). Réessayez dans un instant.";
  }, PREPARE_TIMEOUT_MS);
}

onMounted(async () => {
  try {
    const key = await client.get<SshKey>('/api/me/ssh-key');
    publicKey.value = key.publicKey;
  } catch (err) {
    error.value = describe(err);
  } finally {
    loading.value = false;
  }
});

onBeforeUnmount(() => {
  unmounted = true;
  stopPolling();
});

/** (Re)charge la clé après une erreur de chargement (« Réessayer »). */
async function retry(): Promise<void> {
  loading.value = true;
  error.value = null;
  try {
    const key = await client.get<SshKey>('/api/me/ssh-key');
    publicKey.value = key.publicKey;
  } catch (err) {
    error.value = describe(err);
  } finally {
    loading.value = false;
  }
}

/** « Créer ma clé » : POST ; la clé rendue immédiatement s'affiche, sinon on passe en
 *  « en préparation » et on relit toutes les 3 s. Un refus s'affiche (`role="alert"`)
 *  et le bouton de création revient — aucune relecture. */
async function create(): Promise<void> {
  error.value = null;
  try {
    const key = await client.post<SshKey>('/api/me/ssh-key');
    publicKey.value = key.publicKey;
    if (key.publicKey !== null) return;
    preparing.value = true;
    startPolling();
  } catch (err) {
    error.value = describe(err);
  }
}

/** « Copier » : écrit la clé publique dans le presse-papiers. */
async function copy(): Promise<void> {
  if (publicKey.value === null) return;
  try {
    await navigator.clipboard.writeText(publicKey.value);
  } catch (err) {
    error.value = describe(err);
  }
}
</script>

<template>
  <section class="ssh" aria-label="Clé SSH">
    <h2 class="ssh__title">Clé SSH</h2>

    <p v-if="loading" class="ssh__empty">Chargement…</p>
    <template v-else>
      <p v-if="error !== null" class="ssh__error" role="alert">
        {{ error }}
        <button
          v-if="publicKey === null && !preparing"
          type="button"
          class="ssh__btn"
          data-testid="ssh-retry"
          @click="retry"
        >
          Réessayer
        </button>
      </p>

      <template v-if="publicKey !== null">
        <p class="ssh__key-row">
          <code class="ssh__key" data-testid="ssh-key">{{ publicKey }}</code>
          <button type="button" class="ssh__btn" data-testid="ssh-copy" @click="copy">
            Copier
          </button>
        </p>
        <p class="ssh__hint">
          Ajoutez cette clé publique à votre forge (Git) pour pouvoir cloner et pousser vos
          dépôts privés.
        </p>
      </template>

      <template v-else-if="preparing">
        <p class="ssh__empty" data-testid="ssh-preparing">
          Clé en préparation… votre clé est en cours de génération.
        </p>
      </template>

      <button
        v-else
        type="button"
        class="ssh__btn"
        data-testid="ssh-create"
        @click="create"
      >
        Créer ma clé
      </button>
    </template>
  </section>
</template>

<style scoped>
/* Style aligné sur `UserSecretsSection.vue` : tokens de thème, utilisable à 360 px. */
.ssh {
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
  max-width: 760px;
  padding: 20px 24px;
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 10px;
  color: var(--text);
}

.ssh__title {
  margin: 0;
  font-size: 14px;
  font-weight: 600;
  color: var(--text);
}

.ssh__key-row {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  margin: 0;
}

.ssh__key {
  flex: 1;
  min-width: 0;
  padding: 8px 10px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--surface-2);
  color: var(--text);
  font-size: 12.5px;
  overflow-wrap: anywhere;
}

.ssh__btn {
  min-height: var(--ctl-h);
  padding: 0 12px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--surface-2);
  color: var(--text);
  font: inherit;
  font-size: 12.5px;
  cursor: pointer;
}

.ssh__btn:disabled {
  opacity: 0.5;
  cursor: default;
}

.ssh__hint {
  margin: 0;
  font-size: 13px;
  color: var(--muted);
}

.ssh__empty {
  margin: 0;
  font-size: 13px;
  color: var(--muted);
}

.ssh__error {
  margin: 0;
  font-size: 13px;
  color: var(--err);
}
</style>