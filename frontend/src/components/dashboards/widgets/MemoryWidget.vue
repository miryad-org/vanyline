<script setup lang="ts">
// Contrat : MemoryWidget.sdd — widget `memory` d'un tableau de projet
// (`dsd/app/memory.md#FR-1`, `FR-2`, `FR-4`, `FR-5`) : ce que l'agent a retenu du
// projet et de l'utilisateur, avec création, modification et suppression. Exige un
// projet (`widgetRegistry.sdd`, `needs.project`) : le moteur refuse le montage sans
// lui ; monté hors contexte projet, le widget l'annonce et ne lit rien (même garde que
// FeedWidget). Il lit UNIQUEMENT par les fonctions de `memoryClient.ts` (Must) :
// niveau partagé `?level=shared&reference=<projet>` pour « Projet », niveau
// utilisateur `?level=user` pour « Utilisateur ». La création et la modification
// passent par le formulaire partagé `MemoryFormDialog.vue` (titre requis, corps),
// qui appelle `createMemory`/`updateMemory` ; la ligne apparaît ou se met à jour
// après succès. Contenu produit par un modèle (`FR-5`) : titre et corps rendus en
// TEXTE (interpolation, `white-space: pre-wrap`, jamais de HTML brut). Le corps
// n'apparaît qu'après « Voir » ; la suppression exige une confirmation explicite.
// Erreur : `role="alert"` avec « Réessayer » ; 503 : « La mémoire n'est pas
// disponible sur ce serveur », sans réessai automatique.

import { computed, onMounted, ref } from 'vue';
import { ApiError } from '../../../api/client';
import { getMemory, listMemories, removeMemory } from '../../../api/memoryClient';
import type { MemoryEntry, MemoryScope, MemorySummary } from '../../../api/memoryClient';
import DialogShell from '../../common/DialogShell.vue';
import MemoryFormDialog from '../../common/MemoryFormDialog.vue';

const props = defineProps<{
  /** `config` `{}` (MemoryWidget.sdd, `Exposes`). */
  config?: unknown;
  /** Projet de l'écran — EXIGÉ par ce widget (le registre refuse le montage sans lui). */
  project?: string;
}>();

/** Les deux sections du widget : « Projet » (niveau partagé, référence = le projet) et
 *  « Utilisateur » (niveau utilisateur) — `MemoryWidget.sdd`, `Exposes`. */
type SectionId = 'project' | 'user';

/** État d'une section : chargement, servie (triée par identifiant, `FR-1`), erreur
 *  (avec « Réessayer ») ou store indisponible (503, message dédié, pas de réessai). */
interface SectionState {
  status: 'loading' | 'ready' | 'error' | 'unavailable';
  items: MemorySummary[];
  message: string;
}

function sectionVide(): SectionState {
  return { status: 'loading', items: [], message: '' };
}

/** La portée d'une section : « Projet » = `{ level: 'shared', reference: <projet> }`,
 *  « Utilisateur » = `{ level: 'user' }` (`MemoryWidget.sdd`, `Exposes`). */
function scopeOf(section: SectionId): MemoryScope {
  return section === 'project'
    ? { level: 'shared', reference: props.project ?? '' }
    : { level: 'user' };
}

/** Le message d'une erreur, verbatim du serveur quand il existe (`ApiError`). */
function messageOf(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

/** Tri par identifiant (`dsd/app/memory.md#FR-1`) — tri stable sur l'ordre de l'API. */
function triParId(items: MemorySummary[]): MemorySummary[] {
  return [...items].sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
}

const projet = ref<SectionState>(sectionVide());
const utilisateur = ref<SectionState>(sectionVide());

/** Erreur d'une action (ouvrir un corps, supprimer) — jamais un rejet non géré. */
const actionError = ref<string | null>(null);

async function loadSection(section: SectionId): Promise<void> {
  const cible = section === 'project' ? projet : utilisateur;
  cible.value = sectionVide();
  try {
    const items = await listMemories(scopeOf(section));
    cible.value = { status: 'ready', items: triParId(items), message: '' };
  } catch (err) {
    if (err instanceof ApiError && err.status === 503) {
      // 503 : message dédié, sans « Réessayer » (Handles : pas de réessai en boucle).
      cible.value = { status: 'unavailable', items: [], message: '' };
    } else {
      cible.value = { status: 'error', items: [], message: messageOf(err) };
    }
  }
}

/** Les deux sections pour le template (réactif : un computed sur les états). */
const sections = computed(() => [
  { id: 'project' as const, label: 'Projet', ...projet.value },
  { id: 'user' as const, label: 'Utilisateur', ...utilisateur.value },
]);

onMounted(() => {
  if (props.project === undefined) return;
  void loadSection('project');
  void loadSection('user');
});

// --- Corps à la demande (« Voir ») ---------------------------------------------------

/** Corps chargés, par clé `section/id` (le même identifiant peut exister dans les
 *  deux portées). */
const bodies = ref<Record<string, MemoryEntry>>({});
/** Clés dépliées : le corps n'existe dans le DOM que déplié (Must not). */
const openKeys = ref(new Set<string>());

function keyOf(section: SectionId, id: string): string {
  return `${section}/${id}`;
}

function isOpen(section: SectionId, id: string): boolean {
  return openKeys.value.has(keyOf(section, id));
}

/** « Voir » : déplie (et charge le corps à la première ouverture), replie ensuite. */
async function toggleView(section: SectionId, entry: MemorySummary): Promise<void> {
  const key = keyOf(section, entry.id);
  if (openKeys.value.has(key)) {
    openKeys.value.delete(key);
    return;
  }
  openKeys.value.add(key);
  if (bodies.value[key] !== undefined) return;
  try {
    bodies.value[key] = await getMemory(entry.id, scopeOf(section));
  } catch (err) {
    openKeys.value.delete(key);
    actionError.value = messageOf(err);
  }
}

// --- Suppression : confirmation explicite qui nomme la mémoire ------------------------

const deleteOpen = ref(false);
const deleteTarget = ref<{ section: SectionId; entry: MemorySummary } | null>(null);
const deleteError = ref<string | null>(null);

/** Le bouton « Supprimer » de la ligne ouvre une confirmation ; annuler n'envoie
 *  aucune requête (Must not). */
function askDelete(section: SectionId, entry: MemorySummary): void {
  deleteError.value = null;
  deleteTarget.value = { section, entry };
  deleteOpen.value = true;
}

function closeDelete(): void {
  deleteOpen.value = false;
  deleteTarget.value = null;
}

/** Suppression confirmée : `removeMemory(id, portée)` puis la ligne disparaît. */
async function confirmDelete(): Promise<void> {
  const cible = deleteTarget.value;
  if (cible === null) return;
  deleteError.value = null;
  try {
    await removeMemory(cible.entry.id, scopeOf(cible.section));
    const etat = cible.section === 'project' ? projet : utilisateur;
    etat.value = {
      ...etat.value,
      items: etat.value.items.filter((entry) => entry.id !== cible.entry.id),
    };
    closeDelete();
  } catch (err) {
    deleteError.value = messageOf(err);
  }
}

// --- Création et modification : formulaire partagé MemoryFormDialog -----------------

const formOpen = ref(false);
const formMode = ref<'create' | 'edit'>('create');
const formSection = ref<SectionId>('project');
/** Mémoire visée en modification (mode `edit`) ; `null` en création. */
const formTarget = ref<{ id: string; title: string; body: string } | null>(null);

/** « Ajouter » : formulaire vide sur la portée de la section. Ouvre aussi le
 *  formulaire : les lectures « Modifier » en vol sont périées (compteur). */
function askCreate(section: SectionId): void {
  editSeq += 1;
  formMode.value = 'create';
  formSection.value = section;
  formTarget.value = null;
  formOpen.value = true;
}

/** Compteur des demandes d'édition : seule la réponse à la DERNIÈRE demande
 *  « Modifier » ouvre ou remplit le formulaire ; « Modifier » sur une autre
 *  mémoire, ou « Ajouter », périme les lectures précédentes (une réponse de
 *  lecture tardive ne change rien — tâche « Dernière demande seule »). */
let editSeq = 0;

/** « Modifier » : formulaire prérempli du contenu FRAIS — la mémoire est toujours
 *  relue (`getMemory`) avant d'ouvrir le formulaire, même si son corps est déjà en
 *  cache : un agent a pu l'écrire entre-temps (tâche « Contenu frais à l'édition »).
 *  La relecture rafraîchit le cache (le corps déplié reste fidèle au store). Si une
 *  autre demande est arrivée entre-temps, la réponse est tardive : elle ne change
 *  rien (tâche « Dernière demande seule »). */
async function askEdit(section: SectionId, entry: MemorySummary): Promise<void> {
  const seq = ++editSeq;
  let complet: MemoryEntry;
  try {
    complet = await getMemory(entry.id, scopeOf(section));
  } catch (err) {
    if (seq !== editSeq) return;
    actionError.value = messageOf(err);
    return;
  }
  if (seq !== editSeq) return;
  bodies.value[keyOf(section, entry.id)] = complet;
  formMode.value = 'edit';
  formSection.value = section;
  formTarget.value = { id: entry.id, title: complet.title, body: complet.body };
  formOpen.value = true;
}

/** Succès du formulaire (`saved`) : la ligne apparaît (création, triée par id) ou se
 *  met à jour (modification) ; le corps est mis en cache. */
function onSaved(section: SectionId, entry: MemoryEntry): void {
  const etat = section === 'project' ? projet : utilisateur;
  bodies.value[keyOf(section, entry.id)] = entry;
  const items = etat.value.items.map((item) =>
    item.id === entry.id ? { id: item.id, title: entry.title } : item,
  );
  if (!items.some((item) => item.id === entry.id)) {
    items.push({ id: entry.id, title: entry.title });
  }
  etat.value = { ...etat.value, items: triParId(items) };
}
</script>

<template>
  <div class="memory-widget" data-widget="memory">
    <p v-if="project === undefined" class="mw-guard" role="alert">
      Le widget memory exige un projet.
    </p>
    <template v-else>
      <p v-if="actionError" data-test="memory-action-error" class="mw-error" role="alert">
        {{ actionError }}
      </p>
      <!-- Deux sections indépendantes : l'échec de l'une ne prive pas l'autre. -->
      <section
        v-for="s in sections"
        :key="s.id"
        data-test="memory-section"
        :data-section="s.id"
        class="mw-section"
      >
        <div class="mw-section-head">
          <h3 class="mw-section__title">{{ s.label }}</h3>
          <button
            v-if="s.status === 'ready'"
            type="button"
            class="mw-btn"
            data-test="memory-add"
            @click="askCreate(s.id)"
          >
            Ajouter
          </button>
        </div>
        <p v-if="s.status === 'unavailable'" class="mw-state" role="alert">
          La mémoire n'est pas disponible sur ce serveur
        </p>
        <div v-else-if="s.status === 'error'" class="mw-state">
          <p role="alert">{{ s.message }}</p>
          <button type="button" data-test="memory-retry" class="mw-btn" @click="loadSection(s.id)">
            Réessayer
          </button>
        </div>
        <template v-else-if="s.status === 'ready'">
          <p v-if="s.items.length === 0" data-test="memory-empty" class="mw-empty">
            Rien de retenu pour l'instant
          </p>
          <ul v-else class="mw-list">
            <li v-for="entry in s.items" :key="entry.id" data-test="memory-row" class="mw-row">
              <div class="mw-row-head">
                <span class="mw-row-title" data-test="memory-row-title">{{ entry.title }}</span>
                <span class="mw-row-actions">
                  <button
                    type="button"
                    class="mw-btn"
                    data-test="memory-view"
                    :aria-expanded="isOpen(s.id, entry.id)"
                    @click="toggleView(s.id, entry)"
                  >
                    Voir
                  </button>
                  <button
                    type="button"
                    class="mw-btn"
                    data-test="memory-edit"
                    @click="askEdit(s.id, entry)"
                  >
                    Modifier
                  </button>
                  <button
                    type="button"
                    class="mw-btn mw-btn--delete"
                    data-test="memory-delete"
                    @click="askDelete(s.id, entry)"
                  >
                    Supprimer
                  </button>
                </span>
              </div>
              <!-- Corps en TEXTE : interpolation + pre-wrap, jamais de HTML brut (FR-5). -->
              <div
                v-if="isOpen(s.id, entry.id)"
                data-test="memory-body"
                class="mw-body"
              >
                {{ bodies[keyOf(s.id, entry.id)]?.body ?? '' }}
              </div>
            </li>
          </ul>
        </template>
      </section>
    </template>

    <DialogShell
      v-model:open="deleteOpen"
      :title="`Supprimer la mémoire « ${deleteTarget?.entry.title ?? ''} » ?`"
    >
      <p class="mw-delete-text">
        Cette mémoire sera définitivement supprimée de ce que vos agents retiennent de
        {{ deleteTarget?.section === 'project' ? 'ce projet' : 'vous' }}.
      </p>
      <p v-if="deleteError" class="mw-error" role="alert">{{ deleteError }}</p>
      <template #actions>
        <button
          type="button"
          class="mw-btn mw-btn--delete"
          data-test="memory-delete-confirm"
          @click="confirmDelete"
        >
          Supprimer
        </button>
        <button type="button" class="mw-btn" data-test="memory-delete-cancel" @click="closeDelete">
          Annuler
        </button>
      </template>
    </DialogShell>

    <!-- Création et modification : formulaire partagé (titre requis, corps) ; les
         requêtes passent par `memoryClient.ts` côté formulaire (Must). -->
    <MemoryFormDialog
      v-model:open="formOpen"
      :mode="formMode"
      :scope="scopeOf(formSection)"
      :id="formTarget?.id"
      :title="formTarget?.title"
      :body="formTarget?.body"
      @saved="onSaved(formSection, $event)"
    />
  </div>
</template>

<style scoped>
/* Jetons de theme.css seulement ; aucune couleur en dur. Usage à 360 px : aucune
   largeur fixe, tout s'enroule, les mots longs cassent. */
.memory-widget {
  min-width: 0;
  overflow-x: hidden;
  color: var(--text);
  font-family: var(--font-sans);
}

.mw-section {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
}

.mw-section + .mw-section {
  margin-top: 16px;
  border-top: 1px solid var(--border);
  padding-top: 12px;
}

.mw-section__title {
  margin: 0;
  color: var(--muted);
  font-size: 12px;
  font-weight: 600;
  text-transform: uppercase;
  letter-spacing: 0.04em;
}

/* En-tête de section : titre à gauche, « Ajouter » à droite ; repliable à 360 px. */
.mw-section-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  flex-wrap: wrap;
}

.mw-guard,
.mw-state,
.mw-empty {
  margin: 0;
  color: var(--muted);
  font-size: 13px;
  overflow-wrap: anywhere;
}

.mw-state {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 8px;
}

.mw-state [role='alert'] {
  margin: 0;
  color: var(--err);
}

.mw-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.mw-row {
  min-width: 0;
  padding: 8px 12px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--surface);
}

.mw-row-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  flex-wrap: wrap;
}

.mw-row-title {
  min-width: 0;
  font-size: 13px;
  font-weight: 600;
  color: var(--text);
  overflow-wrap: anywhere;
}

.mw-row-actions {
  display: flex;
  gap: 8px;
}

.mw-btn {
  display: inline-flex;
  align-items: center;
  min-height: 28px;
  padding: 0 10px;
  border-radius: 6px;
  border: 1px solid var(--border);
  background: var(--surface-2);
  color: var(--text);
  font: inherit;
  font-size: 12px;
  cursor: pointer;
}

.mw-btn:hover {
  border-color: var(--accent);
}

.mw-btn:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: 2px;
}

.mw-btn--delete {
  color: var(--err);
}

/* Corps en TEXTE : pré-wrap (les sauts de ligne du corps sont conservés), jamais
   rendu HTML brut ; les mots longs cassent plutôt que de déborder (360 px). */
.mw-body {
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

.mw-error {
  margin: 0;
  color: var(--err);
  font-size: 13px;
  overflow-wrap: anywhere;
}

.mw-delete-text {
  margin: 0;
  font-size: 13px;
  color: var(--text);
}
</style>