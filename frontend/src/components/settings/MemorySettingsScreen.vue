<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { ApiError } from '../../api/client';
import { getMemory, listMemories, removeMemory } from '../../api/memoryClient';
import type { MemoryEntry, MemorySummary } from '../../api/memoryClient';
import DialogShell from '../common/DialogShell.vue';

/** Contrat : ./MemorySettingsScreen.sdd — l'écran « Mémoire » des paramètres : ce que
 *  les agents ont retenu de l'utilisateur (mémoire lymaille, niveau `user` de la REST
 *  de la crate `GET /api/v1/lymaille/memories?level=user`, `dsd/app/memory.md#P-1`),
 *  en lecture et en suppression. Le corps est du TEXTE (`white-space: pre-wrap`,
 *  jamais rendu HTML brut) ; il ne s'affiche qu'après « Voir ». La suppression exige
 *  une confirmation explicite. Erreur : `role="alert"` + « Réessayer » ; 503 : message
 *  dédié, sans réessai. Toutes les requêtes passent par `memoryClient.ts`. */

/** Portée de l'écran : le niveau utilisateur de l'appelant (jamais l'URL). */
const SCOPE = { level: 'user' } as const;

/** Les mémoires utilisateur de l'appelant (résumés, sans corps). */
const entries = ref<MemorySummary[]>([]);
const loading = ref(true);
/** Erreur de la liste (message ; `null` : rien à signaler). */
const error = ref<string | null>(null);
/** 503 du store : message dédié, sans réessai. */
const unavailable = ref(false);
/** Recherche LOCALE par titre (aucune requête). */
const query = ref('');

/** Corps chargés à la demande (« Voir »), par identifiant. */
const bodies = ref<Record<string, MemoryEntry>>({});
/** Identifiants dépliés (le corps n'existe dans le DOM que déplié). */
const openIds = ref(new Set<string>());

function describe(err: unknown): string {
  return err instanceof ApiError ? err.message : String(err);
}

/** Lignes affichées : filtre local insensible à la casse sur le titre. */
const visible = computed(() => {
  const needle = query.value.trim().toLowerCase();
  if (needle === '') return entries.value;
  return entries.value.filter((entry) => entry.title.toLowerCase().includes(needle));
});

/** (Re)charge la liste ; un 503 bascule sur le message dédié, sans réessai. */
async function load(): Promise<void> {
  loading.value = true;
  error.value = null;
  unavailable.value = false;
  try {
    entries.value = await listMemories(SCOPE);
  } catch (err) {
    if (err instanceof ApiError && err.status === 503) {
      unavailable.value = true;
    } else {
      error.value = describe(err);
    }
  } finally {
    loading.value = false;
  }
}

/** « Voir » : déplie (et charge le corps à la première ouverture), replie ensuite. */
async function toggleView(entry: MemorySummary): Promise<void> {
  const id = entry.id;
  if (openIds.value.has(id)) {
    openIds.value.delete(id);
    return;
  }
  openIds.value.add(id);
  if (bodies.value[id] !== undefined) return;
  try {
    bodies.value[id] = await getMemory(id, SCOPE);
  } catch (err) {
    openIds.value.delete(id);
    error.value = describe(err);
  }
}

// --- Suppression : confirmation explicite qui nomme la mémoire ------------------

const deleteOpen = ref(false);
const deleteTarget = ref<MemorySummary | null>(null);
const deleteError = ref<string | null>(null);

/** Le bouton « Supprimer » de la ligne ouvre une confirmation ; annuler n'envoie
 *  aucune requête. */
function askDelete(entry: MemorySummary): void {
  deleteError.value = null;
  deleteTarget.value = entry;
  deleteOpen.value = true;
}

function closeDelete(): void {
  deleteOpen.value = false;
  deleteTarget.value = null;
}

/** Suppression confirmée : `DELETE` de l'identifiant, puis la ligne disparaît. */
async function confirmDelete(): Promise<void> {
  const target = deleteTarget.value;
  if (target === null) return;
  deleteError.value = null;
  try {
    await removeMemory(target.id, SCOPE);
    entries.value = entries.value.filter((entry) => entry.id !== target.id);
    closeDelete();
  } catch (err) {
    deleteError.value = describe(err);
  }
}

onMounted(load);
</script>

<template>
  <div class="mem">
    <p v-if="unavailable" class="mem-state" role="alert">
      La mémoire n'est pas disponible sur ce serveur
    </p>
    <template v-else-if="error !== null">
      <p class="mem-state" role="alert">{{ error }}</p>
      <button type="button" class="mem-btn" data-testid="mem-retry" @click="load">
        Réessayer
      </button>
    </template>
    <template v-else>
      <input
        v-model="query"
        class="mem-search"
        type="search"
        aria-label="Rechercher par titre"
        placeholder="Rechercher par titre"
      />
      <p v-if="!loading && visible.length === 0" class="mem-empty">
        Rien de retenu pour l'instant
      </p>
      <ul v-else-if="!loading" class="mem-list">
        <li v-for="entry in visible" :key="entry.id" class="mem-row" data-testid="mem-row">
          <div class="mem-row-head">
            <span class="mem-row-title">{{ entry.title }}</span>
            <span class="mem-row-actions">
              <button
                type="button"
                class="mem-btn"
                data-testid="mem-view"
                :aria-expanded="openIds.has(entry.id)"
                @click="toggleView(entry)"
              >
                Voir
              </button>
              <button
                type="button"
                class="mem-btn mem-btn--delete"
                data-testid="mem-delete"
                @click="askDelete(entry)"
              >
                Supprimer
              </button>
            </span>
          </div>
          <div v-if="openIds.has(entry.id)" class="mem-body" data-testid="mem-body">
            {{ bodies[entry.id]?.body ?? '' }}
          </div>
        </li>
      </ul>
    </template>

    <DialogShell
      v-model:open="deleteOpen"
      :title="`Supprimer la mémoire « ${deleteTarget?.title ?? ''} » ?`"
    >
      <p class="mem-delete-text">
        Cette mémoire sera définitivement supprimée de ce que vos agents retiennent de vous.
      </p>
      <p v-if="deleteError" class="mem-state" role="alert">{{ deleteError }}</p>
      <template #actions>
        <button
          type="button"
          class="mem-btn mem-btn--delete"
          data-testid="mem-delete-confirm"
          @click="confirmDelete"
        >
          Supprimer
        </button>
        <button type="button" class="mem-btn" data-testid="mem-delete-cancel" @click="closeDelete">
          Annuler
        </button>
      </template>
    </DialogShell>
  </div>
</template>

<style scoped>
/* Contrat : ./MemorySettingsScreen.sdd — jetons de theme.css uniquement (couleurs,
   contrôles à var(--ctl-h)) ; utilisable à 360 px (en-têtes de ligne repliables,
   corps en pre-wrap qui casse les mots longs). */
.mem {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
  max-width: 720px;
}

.mem-search {
  box-sizing: border-box;
  width: 100%;
  min-height: var(--ctl-h);
  padding: 0 10px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--surface);
  color: var(--text);
  font: inherit;
  font-size: 13px;
}

.mem-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.mem-row {
  min-width: 0;
  padding: 8px 12px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--surface);
}

.mem-row-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  flex-wrap: wrap;
}

.mem-row-title {
  min-width: 0;
  font-size: 13px;
  font-weight: 600;
  color: var(--text);
  overflow-wrap: anywhere;
}

.mem-row-actions {
  display: flex;
  gap: 8px;
}

.mem-btn {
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

.mem-btn--delete {
  color: var(--err);
}

/* Corps en TEXTE : pré-wrap (les sauts de ligne du corps sont conservés), jamais
   rendu HTML brut ; les mots longs cassent plutôt que de déborder (360 px). */
.mem-body {
  margin: 8px 0 0;
  padding: 8px 10px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--surface-2);
  color: var(--text);
  font-size: 13px;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.mem-empty {
  margin: 0;
  font-size: 13px;
  color: var(--muted);
}

.mem-state {
  margin: 0;
  font-size: 13px;
  color: var(--err);
}

.mem-delete-text {
  margin: 0;
  font-size: 13px;
  color: var(--text);
}
</style>