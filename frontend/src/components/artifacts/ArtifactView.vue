<script setup lang="ts">
// Contrat : ./ArtifactView.sdd — page d'un artefact, route `/p/:projectName/a/:artifactId`.
// Tout le contenu d'un artefact est rendu par `ArtifactFrame` et par lui seul (Must) ;
// les données passent par `resourceClient` (`artifacts`). Zoom (+, −, ajuster) borné à
// [0,25 ; 2] comme le cadre ; « ajuster » ramène le zoom à sa valeur initiale (1) : la
// largeur naturelle du document de l'artefact n'est pas mesurable (origine opaque du
// cadre, aucun postMessage — ArtifactFrame.sdd `Must not`). Plein écran : la page occupe
// le viewport. Renommer : `update` (fusion côté client). Supprimer : confirmé, puis
// `remove("artifacts", id)` et retour à la liste (écran projet). États : chargement,
// vide (« demandez à l'assistant une maquette »), introuvable, erreur avec Réessayer.
// « Envoyer à l'assistant » (sendToAssistant.sdd, Handles « artefact ») : la barre d'outils
// joint l'artefact (titre, contenu source tel quel) au registre `ide-attachments` injecté
// puis ouvre l'assistant ; absent sans registre, rien n'est envoyé.

import { computed, ref, watch } from 'vue';
import { useRouter } from 'vue-router';
import ArtifactFrame from './ArtifactFrame.vue';
import { createResourceClient, ResourceError, type ResourceClient } from '../../api/resourceClient';
import { createApiClient } from '../../api/client';
import { useSendToAssistant } from '../sendToAssistant';

/** Ligne `artifacts` (colonnes de `app/src/db/entities/artifacts.rs`). */
interface ArtifactRow {
  id: number;
  owner_id: number;
  project_id: number;
  group: string;
  title: string;
  /** Format de l'artefact (`app/src/api/artifacts.sdd` : `html` ou `svg`). */
  format: 'html' | 'svg';
  html: string;
  created_at: string;
  updated_at: string;
}

const props = defineProps<{
  /** Projet de l'écran : sert au retour à la liste. */
  projectName: string;
  /** Identifiant entier de l'artefact (contrainte de route, router.sdd). */
  artifactId: number;
}>();

const router = useRouter();
const client: ResourceClient = createResourceClient(createApiClient());

/** État de la page : chargement, artefact lu, introuvable (404) ou erreur. */
type ViewState =
  | { status: 'loading' }
  | { status: 'ready'; artifact: ArtifactRow }
  | { status: 'not-found' }
  | { status: 'error'; message: string };

const state = ref<ViewState>({ status: 'loading' });

/** L'artefact lu, `null` hors de l'état prêt. */
const artifact = computed(() => (state.value.status === 'ready' ? state.value.artifact : null));

/** Un artefact sans contenu est à l'état vide (Handles de la spec). */
const isEmpty = computed(() => artifact.value !== null && artifact.value.html.trim() === '');

async function load(): Promise<void> {
  state.value = { status: 'loading' };
  renaming.value = false;
  confirmingDelete.value = false;
  try {
    const row = await client.get<ArtifactRow>('artifacts', props.artifactId);
    state.value = { status: 'ready', artifact: row };
  } catch (err) {
    if (err instanceof ResourceError && err.status === 404) {
      state.value = { status: 'not-found' };
    } else {
      state.value = { status: 'error', message: err instanceof Error ? err.message : String(err) };
    }
  }
}

// Zoom : transformation CSS portée par le cadre, bornée à [0,25 ; 2] (ArtifactFrame).
const ZOOM_STEP = 0.25;
const ZOOM_MIN = 0.25;
const ZOOM_MAX = 2;
const zoom = ref(1);

function zoomIn(): void {
  zoom.value = Math.min(ZOOM_MAX, zoom.value + ZOOM_STEP);
}

function zoomOut(): void {
  zoom.value = Math.max(ZOOM_MIN, zoom.value - ZOOM_STEP);
}

/** « Ajuster » : retour à la valeur initiale du zoom (voir le commentaire de contrat). */
function zoomFit(): void {
  zoom.value = 1;
}

const fullscreen = ref(false);

// Renommage : `update` relit la ligne courante et envoie le corps COMPLET fusionné.
const renaming = ref(false);
const draftTitle = ref('');
const renameError = ref<string | null>(null);

function startRename(): void {
  draftTitle.value = artifact.value?.title ?? '';
  renameError.value = null;
  renaming.value = true;
}

async function confirmRename(): Promise<void> {
  try {
    const updated = await client.update<ArtifactRow>('artifacts', props.artifactId, { title: draftTitle.value });
    state.value = { status: 'ready', artifact: updated };
    renaming.value = false;
  } catch (err) {
    renameError.value = err instanceof Error ? err.message : String(err);
  }
}

// Suppression confirmée : un premier clic demande confirmation, `remove("artifacts", id)`
// puis retour à la liste (écran projet du projet de l'artefact).
const confirmingDelete = ref(false);
const deleteError = ref<string | null>(null);

async function confirmDelete(): Promise<void> {
  try {
    await client.remove('artifacts', props.artifactId);
    await router.push({ name: 'project', params: { projectName: props.projectName } });
  } catch (err) {
    deleteError.value = err instanceof Error ? err.message : String(err);
  }
}

// --- « Envoyer à l'assistant » (sendToAssistant.sdd, Handles « artefact ») -------------

/** Composable (`sendToAssistant.sdd`, Exposes) : fonction `send(attachment)` jointe
 *  au registre `ide-attachments` injecté puis ouvrant l'assistant ; `null` sans
 *  registre — le bouton n'est alors pas rendu. */
const sendToAssistant = useSendToAssistant();

/** « Envoyer à l'assistant » : joint l'artefact — une pièce `artefact` (titre ; son
 *  contenu source, le texte part tel quel) au registre injecté puis ouvre l'assistant.
 *  N'envoie rien et n'émet aucune requête (`sendToAssistant.sdd`, Must not). */
function sendArtifactToAssistant(): void {
  if (sendToAssistant === null) return;
  const courant = artifact.value;
  if (courant === null) return;
  sendToAssistant({ kind: 'artefact', label: courant.title, text: courant.html });
}

// Lecture initiale puis relecture à chaque changement d'artefact (après toutes les
// déclarations : `load` remet à zéro renommage et confirmation).
load();
watch(() => props.artifactId, load);
</script>

<template>
  <div
    class="artifact-view"
    :class="{ 'artifact-view--fullscreen': fullscreen }"
    data-test="artifact-view"
  >
    <div class="artifact-view__bar">
      <RouterLink
        :to="{ name: 'project', params: { projectName: props.projectName } }"
        class="artifact-view__back"
        data-test="btn-back"
      >
        ← {{ props.projectName }}
      </RouterLink>
      <div v-if="artifact !== null" class="artifact-view__tools" role="toolbar" aria-label="Outils de l'artefact">
        <button type="button" class="av-btn" aria-label="Dézoomer" data-test="btn-zoom-out" @click="zoomOut">
          −
        </button>
        <button type="button" class="av-btn" aria-label="Zoomer" data-test="btn-zoom-in" @click="zoomIn">+</button>
        <button type="button" class="av-btn" data-test="btn-zoom-fit" @click="zoomFit">Ajuster</button>
        <button
          type="button"
          class="av-btn"
          :aria-pressed="fullscreen"
          data-test="btn-fullscreen"
          @click="fullscreen = !fullscreen"
        >
          {{ fullscreen ? 'Quitter le plein écran' : 'Plein écran' }}
        </button>
        <!-- « Envoyer à l'assistant » (sendToAssistant.sdd, Handles « artefact ») : joint
             l'artefact au chat de l'écran ; absent sans registre `ide-attachments`
             (tableau sans widget chat). -->
        <button
          v-if="sendToAssistant !== null"
          type="button"
          class="av-btn"
          data-test="btn-send"
          @click="sendArtifactToAssistant"
        >
          Envoyer à l'assistant
        </button>
        <button v-if="!renaming" type="button" class="av-btn" data-test="btn-rename" @click="startRename">
          Renommer
        </button>
        <button
          v-if="!confirmingDelete"
          type="button"
          class="av-btn av-btn--danger"
          data-test="btn-delete"
          @click="confirmingDelete = true"
        >
          Supprimer
        </button>
      </div>
    </div>

    <div v-if="renaming" class="artifact-view__rename">
      <input
        v-model="draftTitle"
        class="av-input"
        aria-label="Nouveau titre"
        data-test="rename-input"
      />
      <button type="button" class="av-btn" data-test="btn-rename-confirm" @click="confirmRename">
        Confirmer
      </button>
      <button type="button" class="av-btn" data-test="btn-rename-cancel" @click="renaming = false">
        Annuler
      </button>
      <p v-if="renameError !== null" class="artifact-view__error" role="alert" data-test="rename-error">
        {{ renameError }}
      </p>
    </div>

    <div v-if="confirmingDelete" class="artifact-view__confirm" role="alertdialog" aria-label="Confirmer la suppression">
      <p>Supprimer définitivement cet artefact ?</p>
      <button type="button" class="av-btn av-btn--danger" data-test="btn-delete-confirm" @click="confirmDelete">
        Confirmer la suppression
      </button>
      <button type="button" class="av-btn" data-test="btn-delete-cancel" @click="confirmingDelete = false">
        Annuler
      </button>
      <p v-if="deleteError !== null" class="artifact-view__error" role="alert" data-test="delete-error">
        {{ deleteError }}
      </p>
    </div>

    <main class="artifact-view__body">
      <p v-if="state.status === 'loading'" data-test="artifact-loading">Chargement…</p>
      <template v-else-if="artifact !== null && !isEmpty">
        <h1 class="artifact-view__title" data-test="artifact-title">{{ artifact.title }}</h1>
        <div class="artifact-view__frame">
          <ArtifactFrame
            :html="artifact.html"
            :format="artifact.format"
            :title="artifact.title"
            :zoom="zoom"
          />
        </div>
      </template>
      <p v-else-if="artifact !== null" class="artifact-view__state" data-test="artifact-empty">
        Cet artefact est vide — demandez à l'assistant une maquette.
      </p>
      <div v-else-if="state.status === 'not-found'" class="artifact-view__state" data-test="artifact-not-found">
        <p>Cet artefact est introuvable.</p>
      </div>
      <div v-else class="artifact-view__state" data-test="artifact-error">
        <p role="alert">{{ state.status === 'error' ? state.message : '' }}</p>
        <button type="button" class="av-btn" data-test="btn-retry" @click="load">Réessayer</button>
      </div>
    </main>
  </div>
</template>

<style scoped>
/* Tokens du thème (theme.css) ; la page reste utilisable à 360 px : barre qui
   passe à la ligne, corps en pleine largeur. */
.artifact-view {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-height: 100%;
  padding: 16px;
  background: var(--bg);
  color: var(--text);
  font-family: var(--font-sans);
}

.artifact-view--fullscreen {
  position: fixed;
  inset: 0;
  z-index: 50;
  overflow: auto;
}

.artifact-view__bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 16px;
}

.artifact-view__back {
  color: var(--muted);
  font-size: 13px;
  text-decoration: none;
}

.artifact-view__back:hover {
  color: var(--text);
}

.artifact-view__tools {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.av-btn {
  padding: 6px 12px;
  background: var(--surface-2);
  border: 1px solid var(--border);
  border-radius: 6px;
  color: var(--text);
  font-size: 13px;
  cursor: pointer;
}

.av-btn:hover {
  border-color: var(--accent);
}

.av-btn--danger {
  color: var(--err);
}

.av-input {
  min-width: 0;
  flex: 1 1 160px;
  padding: 6px 10px;
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 6px;
  color: var(--text);
  font-size: 13px;
}

.artifact-view__rename,
.artifact-view__confirm {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  padding: 12px;
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 8px;
}

.artifact-view__error {
  flex-basis: 100%;
  margin: 0;
  color: var(--err);
  font-size: 13px;
}

.artifact-view__body {
  flex: 1;
  min-width: 0;
}

.artifact-view__title {
  margin: 0 0 12px;
  font-size: 18px;
  font-weight: 600;
}

.artifact-view__frame {
  width: 100%;
  overflow: auto;
}

.artifact-view__frame :deep(iframe) {
  width: 100%;
  min-height: 70vh;
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 8px;
}

.artifact-view__state {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 12px;
  padding: 24px;
  color: var(--muted);
  font-size: 14px;
}

@media (max-width: 480px) {
  .artifact-view {
    padding: 12px;
  }

  .artifact-view__title {
    font-size: 16px;
  }
}
</style>