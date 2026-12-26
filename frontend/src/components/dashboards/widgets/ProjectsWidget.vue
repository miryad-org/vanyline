<script setup lang="ts">
// ProjectsWidget.sdd — widget `projects` : les projets de l'utilisateur en CARTES (nom,
// URL du dépôt en police mono, état de clonage, nombre de sandboxes par phase), création
// d'un projet. Reprend l'accueil en cartes. Toute donnée partagée passe par
// `useDashboardData` (`FR-10`) ; la suppression passe par un menu de la carte ; les états
// utilisent `--ok`/`--warn`/`--err` AVEC un libellé texte (jamais la couleur seule).
// Le défilement est interne au widget (`layout.sdd`) : aucune largeur fixe, tout
// s'enroule à 360 px.

import { computed, ref } from 'vue';
import { useRouter } from 'vue-router';
import { DialogClose } from 'reka-ui';
import { ApiError, createApiClient } from '../../../api/client';
import { reconnectNow } from '../../../composables/useSandboxState';
import { useDashboardData, type ProjectInfo } from '../useDashboardData';
import { fetchAge, type FetchAge } from '../fetchAge';
import DialogShell from '../../common/DialogShell.vue';
import ErrorCard from '../../common/ErrorCard.vue';
import Field from '../../common/Field.vue';
import LoadingSkeleton from '../../common/LoadingSkeleton.vue';

const emit = defineEmits<{
  /** Navigation vers l'écran du projet (l'écran décide de la route). */
  open: [project: string];
  /** Un projet vient d'être créé (l'écran peut rafraîchir). */
  created: [];
}>();

defineProps<{ config?: unknown }>();

const data = useDashboardData();
const router = useRouter();
const projects = data.projects();
/** Sandboxes de TOUS les projets : seulement pour les pastilles par phase des cartes. */
const allSandboxes = data.sandboxes();
const client = createApiClient();

/** État du clone initial : tiré du statut du Project, sans recalcul côté client. */
function cloneLabel(p: ProjectInfo): string {
  if (p.status?.cloned === true) return 'Cloné';
  if (p.status?.cloned === false) return 'En cours';
  return '—';
}

function isCloning(p: ProjectInfo): boolean {
  return p.status?.cloned === false;
}

/** Âge du dernier fetch affiché à côté de « Cloné » (tâche 0.2.0, ProjectsWidget.sdd) ;
 *  `null` sans `status.lastFetch` — alors rien de plus. */
function lastFetch(p: ProjectInfo): FetchAge | null {
  return fetchAge(p.status?.lastFetch);
}

function stateTone(p: ProjectInfo): 'ok' | 'warn' | 'muted' {
  if (p.status?.cloned === true) return 'ok';
  if (p.status?.cloned === false) return 'warn';
  return 'muted';
}

/** Pastilles d'une carte : décompte des sandboxes du projet par phase (« Running » = active). */
function sandboxPills(name: string): { label: string; active: boolean }[] {
  const s = allSandboxes.value;
  if (s.status !== 'ready') return [];
  const counts = new Map<string, number>();
  for (const sb of s.value) {
    if (sb.spec.project !== name) continue;
    const phase = sb.phase ?? 'inconnue';
    counts.set(phase, (counts.get(phase) ?? 0) + 1);
  }
  if (counts.size === 0) return [{ label: 'aucune sandbox', active: false }];
  return [...counts].map(([phase, n]) =>
    phase === 'Running'
      ? { label: `${n} active${n > 1 ? 's' : ''}`, active: true }
      : { label: `${n} ${phase}`, active: false },
  );
}

// --- Création -------------------------------------------------------------------

const modalOpen = ref(false);
const formName = ref('');
const formRepo = ref('');
/** Branche par défaut demandée à la création : vide = `main` (ProjectsWidget.sdd). */
const formBranch = ref('');
const creationError = ref<string | null>(null);
/** Échec de suppression : affiché dans le widget, jamais dans une boîte fermée
 *  (ProjectsWidget.sdd : « un échec de suppression ou de création est affiché dans le
 *  widget »). */
const deleteError = ref<string | null>(null);

function openCreate(): void {
  formName.value = '';
  formRepo.value = '';
  formBranch.value = '';
  creationError.value = null;
  modalOpen.value = true;
}

async function createProject(): Promise<void> {
  creationError.value = null;
  try {
    await client.post('/api/projects', {
      name: formName.value.trim(),
      repoUrl: formRepo.value.trim(),
      // Branche par défaut : vide = `main` (ProjectsWidget.sdd, « branche par défaut »).
      defaultBranch: formBranch.value.trim() || 'main',
    });
    // Un utilisateur sans Owner voit son socket fermé aussitôt par le backend :
    // on rouvre sans attendre le back-off pour s'abonner au premier Project.
    reconnectNow();
    emit('created');
    modalOpen.value = false;
    await data.refresh('projects');
  } catch (e) {
    creationError.value = e instanceof ApiError ? e.message : String(e);
  }
}

async function deleteProject(name: string): Promise<void> {
  deleteError.value = null;
  try {
    await client.delete(`/api/projects/${encodeURIComponent(name)}`);
    await data.refresh('projects');
  } catch (e) {
    // Le message du serveur est affiché dans le widget, pas dans une boîte fermée.
    deleteError.value = e instanceof ApiError ? e.message : String(e);
  }
}

const cards = computed<ProjectInfo[]>(() =>
  projects.value.status === 'ready' ? projects.value.value : [],
);

/** Clic sur une carte : navigue vers l'écran du projet (nom encodé dans l'URL) ;
 *  l'événement `open` reste émis pour l'hôte du widget. */
function openProject(name: string): void {
  emit('open', name);
  void router.push(`/p/${encodeURIComponent(name)}`);
}
</script>

<template>
  <div class="projects-widget" data-widget="projects">
    <div class="projects-widget__head">
      <button type="button" data-test="project-create" class="pw-btn pw-btn--create" @click="openCreate">
        Nouveau projet
      </button>
    </div>

    <LoadingSkeleton v-if="projects.status === 'loading'" />
    <ErrorCard v-else-if="projects.status === 'error'" :message="projects.message" />
    <div v-else-if="projects.status === 'ready'">
      <p v-if="cards.length === 0" data-test="projects-empty" class="pw-empty">Aucun projet.</p>
      <ul v-else class="pw-grid">
        <li v-for="p in cards" :key="p.metadata.name" data-test="project-card" class="pw-card">
          <div class="pw-card__head">
            <button
              type="button"
              class="pw-card__open"
              @click="openProject(p.metadata.name)"
            >
              {{ p.metadata.name }}
            </button>
            <details class="pw-menu">
              <summary class="pw-menu__toggle" :aria-label="`Actions du projet ${p.metadata.name}`">…</summary>
              <div class="pw-menu__panel">
                <button
                  type="button"
                  data-test="project-delete"
                  class="pw-btn pw-btn--delete"
                  @click="deleteProject(p.metadata.name)"
                >
                  Supprimer
                </button>
              </div>
            </details>
          </div>
          <p v-if="p.spec?.repoUrl" class="pw-card__repo">{{ p.spec.repoUrl }}</p>
          <p class="pw-card__state">
            <span class="pw-dot" :class="`pw-dot--${stateTone(p)}`" aria-hidden="true"></span>
            {{ cloneLabel(p) }}
            <span
              v-if="lastFetch(p)"
              data-test="project-fetch-age"
              class="pw-fetch-age"
              :title="lastFetch(p)?.full"
            >
              {{ lastFetch(p)?.label }}
            </span>
          </p>
          <div v-if="isCloning(p)" class="pw-clone" role="progressbar" aria-label="Clonage en cours">
            <span class="pw-clone__bar"></span>
          </div>
          <div class="pw-pills">
            <span
              v-for="pill in sandboxPills(p.metadata.name)"
              :key="pill.label"
              class="pw-pill"
              :class="{ 'pw-pill--active': pill.active }"
            >
              {{ pill.label }}
            </span>
          </div>
        </li>
      </ul>
    </div>

    <!-- Échec de suppression : dans le widget, jamais dans une boîte fermée. -->
    <p v-if="deleteError !== null" data-test="project-delete-error" class="pw-error" role="alert">
      {{ deleteError }}
    </p>

    <DialogShell v-model:open="modalOpen" title="Créer un projet">
      <Field label="Nom">
        <input
          class="pw-field"
          v-model="formName"
          type="text"
          placeholder="mon-projet"
          aria-label="Nom du projet"
        />
      </Field>
      <Field label="Repo URL">
        <input
          class="pw-field"
          v-model="formRepo"
          type="text"
          placeholder="https://github.com/org/repo"
          aria-label="URL du dépôt"
        />
      </Field>
      <Field label="Branche par défaut">
        <input
          class="pw-field"
          v-model="formBranch"
          type="text"
          placeholder="main"
          aria-label="Branche par défaut"
        />
      </Field>
      <div v-if="creationError" class="pw-error">{{ creationError }}</div>
      <template #actions>
        <button type="button" data-test="project-create-submit" class="pw-btn pw-btn--create" @click="createProject">
          Créer
        </button>
        <DialogClose class="pw-btn pw-btn--cancel">Annuler</DialogClose>
      </template>
    </DialogShell>
  </div>
</template>

<style scoped>
.projects-widget {
  min-width: 0;
  overflow-x: hidden;
}

.projects-widget__head {
  display: flex;
  justify-content: flex-end;
  margin-bottom: 12px;
}

.pw-btn {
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
  font-weight: 500;
  cursor: pointer;
}

.pw-btn--create {
  background: var(--accent, #4c6ef5);
  border-color: var(--accent, #4c6ef5);
  color: var(--bg, #ffffff);
}

.pw-btn--cancel {
  background: transparent;
}

.pw-btn:focus-visible,
.pw-card__open:focus-visible,
.pw-menu__toggle:focus-visible {
  outline: 2px solid var(--accent, #4c6ef5);
  outline-offset: 2px;
}

.pw-empty {
  color: var(--muted, #59636e);
  font-size: 13px;
}

/* Cartes : grille auto-fill, 260 px au minimum — jamais plus large que le widget. */
.pw-grid {
  list-style: none;
  margin: 0;
  padding: 0;
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(min(260px, 100%), 1fr));
  gap: 16px;
}

.pw-card {
  position: relative;
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
  padding: 14px 16px;
  background: var(--surface, #ffffff);
  border: 1px solid var(--border, #d1d9e0);
  border-radius: 12px;
}

.pw-card__head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 8px;
}

.pw-card__open {
  appearance: none;
  padding: 0;
  border: none;
  background: none;
  color: inherit;
  font: inherit;
  font-weight: 600;
  text-align: left;
  overflow-wrap: anywhere;
  cursor: pointer;
}

.pw-card__repo {
  margin: 0;
  font-family: var(--font-mono, monospace);
  font-size: 12px;
  color: var(--muted, #59636e);
  overflow-wrap: anywhere;
}

.pw-card__state {
  display: flex;
  align-items: center;
  gap: 6px;
  margin: 0;
  font-size: 12px;
  color: var(--muted, #59636e);
}

/* Âge du dernier fetch (tâche 0.2.0) : texte muted comme l'état, jamais la couleur
   seule — le libellé « à jour il y a … » porte l'information. */
.pw-fetch-age {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.pw-dot {
  display: inline-block;
  flex: none;
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--muted, #59636e);
}
.pw-dot--ok {
  background: var(--ok, #1a7f37);
}
.pw-dot--warn {
  background: var(--warn, #9a6700);
}

/* Menu de la carte : la suppression est repliée, jamais un bouton rouge permanent. */
.pw-menu {
  position: relative;
  z-index: 1;
}

.pw-menu__toggle {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: var(--ctl-h, 32px);
  height: var(--ctl-h, 32px);
  border-radius: 6px;
  color: var(--muted, #59636e);
  cursor: pointer;
  list-style: none;
  user-select: none;
}

.pw-menu__toggle::-webkit-details-marker {
  display: none;
}

.pw-menu__panel {
  position: absolute;
  right: 0;
  top: calc(var(--ctl-h, 32px) + 4px);
  z-index: 2;
  padding: 4px;
  background: var(--surface-2, #f6f8fa);
  border: 1px solid var(--border, #d1d9e0);
  border-radius: 8px;
}

.pw-btn--delete {
  display: block;
  min-height: var(--ctl-h, 32px);
  padding: 0 12px;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: var(--err, #cf222e);
  white-space: nowrap;
}

/* Clonage en cours : barre fine, indéterminée (aucune mesure de progression disponible). */
.pw-clone {
  position: relative;
  height: 2px;
  overflow: hidden;
  border-radius: 2px;
  background: var(--surface-2, #f6f8fa);
}

.pw-clone__bar {
  position: absolute;
  inset: 0 auto 0 0;
  width: 35%;
  background: var(--accent, #4c6ef5);
  animation: pw-clone-slide 1.4s ease-in-out infinite;
}

@keyframes pw-clone-slide {
  from {
    transform: translateX(-100%);
  }
  to {
    transform: translateX(300%);
  }
}

@media (prefers-reduced-motion: reduce) {
  .pw-clone__bar {
    animation: none;
    width: 100%;
    opacity: 0.5;
  }
}

.pw-pills {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: auto;
}

.pw-pill {
  display: inline-flex;
  align-items: center;
  padding: 2px 8px;
  border: 1px solid var(--border, #d1d9e0);
  border-radius: 999px;
  background: var(--surface-2, #f6f8fa);
  color: var(--muted, #59636e);
  font-size: 11px;
  white-space: nowrap;
}

.pw-pill--active {
  border-color: transparent;
  background: var(--accent-bg, #ddf4ff);
  color: var(--accent-text, #0969da);
}

.pw-field {
  width: 100%;
  min-height: var(--ctl-h, 32px);
  padding: 0 10px;
  border-radius: 6px;
  border: 1px solid var(--border, #d1d9e0);
  background: var(--surface, #ffffff);
  color: inherit;
  font: inherit;
}

.pw-error {
  color: var(--err, #cf222e);
  font-size: 13px;
  overflow-wrap: anywhere;
}
</style>