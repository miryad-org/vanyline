<script setup lang="ts">
// DashboardsWidget.sdd — widget `dashboards` : la liste des tableaux COMPLÉMENTAIRES du
// projet ; l'utilisateur en ouvre, crée, renomme et supprime. Lit
// `listComplementary(project)` (api/dashboardClient.sdd — la résolution fournit la chaîne
// `screen`, jamais calculée ici) ; ouvrir mène à /p/:projectName/d/<id>. Création : titre
// et définition de départ vide. Un tableau d'un autre utilisateur n'est jamais listé
// (la ressource est `OwnerOnly` : le serveur filtre).

import { onMounted, ref } from 'vue';
import { useRouter } from 'vue-router';
import { DialogClose } from 'reka-ui';
import type { DashboardView } from '@vanyline/protocol';
import { createApiClient } from '../../../api/client';
import { createDashboardClient, type DashboardClient } from '../../../api/dashboardClient';
import { createResourceClient } from '../../../api/resourceClient';
import EmptyState from '../../common/EmptyState.vue';
import ErrorCard from '../../common/ErrorCard.vue';
import LoadingSkeleton from '../../common/LoadingSkeleton.vue';
import DialogShell from '../../common/DialogShell.vue';
import Field from '../../common/Field.vue';

const props = defineProps<{
  config?: unknown;
  /** Projet de l'écran — EXIGÉ par ce widget (le registre refuse le montage sans lui). */
  project?: string;
}>();

const router = useRouter();
const client: DashboardClient = createDashboardClient(createApiClient(), createResourceClient(createApiClient()));

const dashboards = ref<DashboardView[]>([]);
const loading = ref(true);
const error = ref<string | null>(null);

async function load(): Promise<void> {
  if (props.project === undefined) return;
  loading.value = true;
  error.value = null;
  try {
    dashboards.value = await client.listComplementary(props.project);
  } catch (err) {
    error.value = err instanceof Error ? err.message : String(err);
  } finally {
    loading.value = false;
  }
}

onMounted(load);

function open(view: DashboardView): void {
  if (props.project === undefined || view.id === null) return;
  void router.push(`/p/${encodeURIComponent(props.project)}/d/${view.id}`);
}

// --- Création -------------------------------------------------------------------

const createOpen = ref(false);
const createTitle = ref('');
const createError = ref<string | null>(null);

function openCreate(): void {
  createTitle.value = '';
  createError.value = null;
  createOpen.value = true;
}

/** Définition de départ : vide (une grille de 12 colonnes sans widget), validée par le
 *  serveur à la création. */
async function create(): Promise<void> {
  if (props.project === undefined) return;
  createError.value = null;
  try {
    await client.createComplementary(props.project, {
      title: createTitle.value.trim(),
      layout: { columns: 12 },
      widgets: [],
    });
    createOpen.value = false;
    await load();
  } catch (err) {
    createError.value = err instanceof Error ? err.message : String(err);
  }
}

// --- Renommage ------------------------------------------------------------------

const renameOpen = ref(false);
const renameTarget = ref<DashboardView | null>(null);
const renameTitle = ref('');
const renameError = ref<string | null>(null);

function openRename(view: DashboardView): void {
  renameTarget.value = view;
  renameTitle.value = view.title;
  renameError.value = null;
  renameOpen.value = true;
}

async function rename(): Promise<void> {
  if (renameTarget.value?.id == null) return;
  renameError.value = null;
  try {
    await client.rename(renameTarget.value.id, renameTitle.value.trim());
    renameOpen.value = false;
    await load();
  } catch (err) {
    renameError.value = err instanceof Error ? err.message : String(err);
  }
}

// --- Suppression ------------------------------------------------------------------

async function remove(view: DashboardView): Promise<void> {
  if (view.id === null) return;
  error.value = null;
  try {
    await client.remove(view.id);
    await load();
  } catch (err) {
    error.value = err instanceof Error ? err.message : String(err);
  }
}
</script>

<template>
  <div class="dashboards-widget" data-widget="dashboards">
    <p v-if="project === undefined" class="dw-error" role="alert">
      Le widget dashboards exige un projet.
    </p>
    <template v-else>
      <div class="dw-head">
        <button type="button" data-test="dashboard-create" class="dw-btn dw-btn--create" @click="openCreate">
          Nouveau tableau
        </button>
      </div>

      <LoadingSkeleton v-if="loading" />
      <ErrorCard v-else-if="error !== null" :message="error" />
      <div v-else>
        <EmptyState v-if="dashboards.length === 0" message="Aucun tableau complémentaire." />
        <ul v-else class="dw-list">
          <li v-for="view in dashboards" :key="view.id ?? view.title">
            <div data-test="dashboard-entry" class="dw-entry">
              <span class="dw-entry__title">{{ view.title }}</span>
              <div class="dw-entry__actions">
                <button type="button" data-test="dashboard-open" class="dw-btn" @click="open(view)">
                  Ouvrir
                </button>
                <button type="button" data-test="dashboard-rename" class="dw-btn" @click="openRename(view)">
                  Renommer
                </button>
                <button type="button" data-test="dashboard-delete" class="dw-btn dw-btn--delete" @click="remove(view)">
                  Supprimer
                </button>
              </div>
            </div>
          </li>
        </ul>
      </div>

      <DialogShell v-model:open="createOpen" title="Nouveau tableau">
        <Field label="Titre">
          <input
            v-model="createTitle"
            data-test="dashboard-title"
            class="dw-field"
            type="text"
            placeholder="Revue"
            aria-label="Titre du tableau"
          />
        </Field>
        <div v-if="createError" class="dw-error">{{ createError }}</div>
        <template #actions>
          <button type="button" data-test="dashboard-create-submit" class="dw-btn dw-btn--create" @click="create">
            Créer
          </button>
          <DialogClose class="dw-btn">Annuler</DialogClose>
        </template>
      </DialogShell>

      <DialogShell v-model:open="renameOpen" title="Renommer le tableau">
        <Field label="Titre">
          <input
            v-model="renameTitle"
            data-test="dashboard-title"
            class="dw-field"
            type="text"
            aria-label="Titre du tableau"
          />
        </Field>
        <div v-if="renameError" class="dw-error">{{ renameError }}</div>
        <template #actions>
          <button type="button" data-test="dashboard-rename-submit" class="dw-btn dw-btn--create" @click="rename">
            Renommer
          </button>
          <DialogClose class="dw-btn">Annuler</DialogClose>
        </template>
      </DialogShell>
    </template>
  </div>
</template>

<style scoped>
.dashboards-widget {
  min-width: 0;
  overflow-x: hidden;
}

.dw-head {
  display: flex;
  justify-content: flex-end;
  margin-bottom: 12px;
}

.dw-btn {
  display: inline-flex;
  align-items: center;
  min-height: var(--ctl-h, 32px);
  padding: 0 12px;
  border-radius: 6px;
  border: 1px solid var(--border, #d1d9e0);
  background: var(--surface-2, #f6f8fa);
  color: var(--text, inherit);
  font: inherit;
  font-size: 13px;
  cursor: pointer;
}

.dw-btn--create {
  background: var(--accent, #4c6ef5);
  border-color: var(--accent, #4c6ef5);
  color: var(--bg, #ffffff);
}

.dw-btn--delete {
  color: var(--err, #cf222e);
}

.dw-btn:focus-visible {
  outline: 2px solid var(--accent, #4c6ef5);
  outline-offset: 2px;
}

.dw-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: grid;
  gap: 8px;
}

.dw-entry {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  min-width: 0;
  padding: 8px 12px;
  background: var(--surface, #ffffff);
  border: 1px solid var(--border, #d1d9e0);
  border-radius: 10px;
}

.dw-entry__title {
  font-weight: 600;
  font-size: 13px;
  overflow-wrap: anywhere;
}

.dw-entry__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.dw-field {
  width: 100%;
  min-height: var(--ctl-h, 32px);
  padding: 0 10px;
  border-radius: 6px;
  border: 1px solid var(--border, #d1d9e0);
  background: var(--surface, #ffffff);
  color: inherit;
  font: inherit;
}

.dw-error {
  color: var(--err, #cf222e);
  font-size: 13px;
  overflow-wrap: anywhere;
}
</style>