<script setup lang="ts">
// Contrat : MemoryWidget.sdd — widget `memory` d'un tableau de projet
// (`dsd/app/memory.md#FR-1`, `FR-2`, `FR-4`, `FR-5`) : ce que l'agent a retenu du
// projet, avec création, modification et suppression. Exige un projet
// (`widgetRegistry.sdd`, `needs.project`) : le moteur refuse le montage sans lui ;
// monté hors contexte projet, le widget l'annonce et ne lit rien (même garde que
// FeedWidget). Sur l'écran d'un projet, SEULE la mémoire du projet est affichée
// (Scenario « en-tête et vide du bloc ») : la section « Utilisateur » n'y est pas,
// elle reste dans les paramètres. Il lit UNIQUEMENT par les fonctions de
// `memoryClient.ts` (Must) : niveau partagé `?level=shared&reference=<projet>`.
// La création et la modification
// passent par le formulaire partagé `MemoryFormDialog.vue` (titre requis, corps),
// qui appelle `createMemory`/`updateMemory` ; la ligne apparaît ou se met à jour
// après succès. Contenu produit par un modèle (`FR-5`) : titre et corps rendus en
// TEXTE (interpolation, `white-space: pre-wrap`, jamais de HTML brut). Le corps
// n'apparaît qu'après « Voir » ; la suppression exige une confirmation explicite.
// Erreur : `role="alert"` avec « Réessayer » ; 503 : « La mémoire n'est pas
// disponible sur ce serveur », sans réessai automatique.

import { inject, onMounted, ref, watch, type Ref } from 'vue';
import { ApiError } from '../../../api/client';
import { getMemory, listMemories, removeMemory } from '../../../api/memoryClient';
import type { MemoryEntry, MemoryScope, MemorySummary } from '../../../api/memoryClient';
import type { IdeOpenFn } from '../../ideDocuments';
import { useSendToAssistant } from '../../sendToAssistant';
import DialogShell from '../../common/DialogShell.vue';
import MemoryFormDialog from '../../common/MemoryFormDialog.vue';
import WidgetHeader from '../../common/WidgetHeader.vue';

const props = defineProps<{
  /** `config` `{}` (MemoryWidget.sdd, `Exposes`). */
  config?: unknown;
  /** Projet de l'écran — EXIGÉ par ce widget (le registre refuse le montage sans lui). */
  project?: string;
}>();

// Ouvreur injecté par `IdeShell` (ide.sdd 0.1.1, « les widgets reçoivent un
// ouvreur injecté `ide-open` ») : dans l'IDE, « Modifier » ouvre l'édition
// dans un onglet du centre au lieu de monter le formulaire partagé par-dessus
// l'IDE. Hors de l'IDE (non injecté), comportement inchangé.
const ideOpen = inject<IdeOpenFn | undefined>('ide-open', undefined);

// Compteur des mémoires enregistrées depuis un onglet (ide.sdd, Scenario « le
// titre suit un renommage », modèle `git-version`) : fourni par `IdeShell`,
// absent hors de l'IDE. Un enregistrement réussi l'incrémente — la liste est
// relue (le titre d'une mémoire peut avoir changé).
const memoryVersion = inject<Ref<number> | undefined>('memory-version', undefined);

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

/** La portée du widget : `{ level: 'shared', reference: <projet> }` — sur l'écran d'un
 *  projet, seule la mémoire du projet est affichée (`MemoryWidget.sdd`, Scenario
 *  « en-tête et vide du bloc ») ; la mémoire utilisateur reste dans les paramètres. */
function scopeProjet(): MemoryScope {
  return { level: 'shared', reference: props.project ?? '' };
}

/** Le message d'une erreur, verbatim du serveur quand il existe (`ApiError`). */
function messageOf(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

/** Tri par identifiant (`dsd/app/memory.md#FR-1`) — tri stable sur l'ordre de l'API. */
function triParId(items: MemorySummary[]): MemorySummary[] {
  return [...items].sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
}

const etat = ref<SectionState>(sectionVide());

/** Erreur d'une action (ouvrir un corps, supprimer) — jamais un rejet non géré. */
const actionError = ref<string | null>(null);

async function load(): Promise<void> {
  etat.value = sectionVide();
  try {
    const items = await listMemories(scopeProjet());
    etat.value = { status: 'ready', items: triParId(items), message: '' };
  } catch (err) {
    if (err instanceof ApiError && err.status === 503) {
      // 503 : message dédié, sans « Réessayer » (Handles : pas de réessai en boucle).
      etat.value = { status: 'unavailable', items: [], message: '' };
    } else {
      etat.value = { status: 'error', items: [], message: messageOf(err) };
    }
  }
}

onMounted(() => {
  if (props.project === undefined) return;
  void load();
});

// Relit la liste à chaque enregistrement réussi depuis un onglet mémoire de
// l'IDE (ide.sdd, Scenario « le titre suit un renommage »). Hors de l'IDE
// (compteur non injecté), aucune relecture — comportement inchangé.
if (memoryVersion !== undefined) {
  watch(memoryVersion, () => {
    if (props.project === undefined) return;
    void load();
  });
}

// --- Corps à la demande (« Voir ») ---------------------------------------------------

/** Corps chargés, par identifiant (une seule portée : la mémoire du projet). */
const bodies = ref<Record<string, MemoryEntry>>({});
/** Clés dépliées : le corps n'existe dans le DOM que déplié (Must not). */
const openKeys = ref(new Set<string>());

function isOpen(id: string): boolean {
  return openKeys.value.has(id);
}

/** « Voir » : déplie (et charge le corps à la première ouverture), replie ensuite. */
async function toggleView(entry: MemorySummary): Promise<void> {
  if (openKeys.value.has(entry.id)) {
    openKeys.value.delete(entry.id);
    return;
  }
  openKeys.value.add(entry.id);
  if (bodies.value[entry.id] !== undefined) return;
  try {
    bodies.value[entry.id] = await getMemory(entry.id, scopeProjet());
  } catch (err) {
    openKeys.value.delete(entry.id);
    actionError.value = messageOf(err);
  }
}

// --- « Envoyer à l'assistant » (sendToAssistant.sdd, Handles « mémoire ») -------------

/** Composable (`sendToAssistant.sdd`, Exposes) : fonction `send(attachment)` jointe
 *  au registre `ide-attachments` injecté puis ouvrant l'assistant ; `null` sans
 *  registre — le bouton n'est alors pas rendu. */
const sendToAssistant = useSendToAssistant();

/** « Envoyer à l'assistant » : joint la ligne — une pièce `mémoire` (titre, corps).
 *  Le corps est chargé au clic s'il ne l'est pas ; un échec de chargement s'affiche
 *  comme les autres erreurs du widget et rien n'est joint. Rien n'est jamais envoyé
 *  (`sendToAssistant.sdd`, Must not « envoyer un message »). */
async function sendMemoryToAssistant(entry: MemorySummary): Promise<void> {
  if (sendToAssistant === null) return;
  let body = bodies.value[entry.id]?.body;
  if (body === undefined) {
    try {
      const complet = await getMemory(entry.id, scopeProjet());
      bodies.value[entry.id] = complet;
      body = complet.body;
    } catch (err) {
      actionError.value = messageOf(err);
      return;
    }
  }
  sendToAssistant({ kind: 'mémoire', label: entry.title, text: body });
}

// --- Suppression : confirmation explicite qui nomme la mémoire ------------------------

const deleteOpen = ref(false);
const deleteTarget = ref<MemorySummary | null>(null);
const deleteError = ref<string | null>(null);

/** Le bouton « Supprimer » de la ligne ouvre une confirmation ; annuler n'envoie
 *  aucune requête (Must not). */
function askDelete(entry: MemorySummary): void {
  deleteError.value = null;
  deleteTarget.value = entry;
  deleteOpen.value = true;
}

function closeDelete(): void {
  deleteOpen.value = false;
  deleteTarget.value = null;
}

/** Suppression confirmée : `removeMemory(id, portée projet)` puis la ligne disparaît. */
async function confirmDelete(): Promise<void> {
  const cible = deleteTarget.value;
  if (cible === null) return;
  deleteError.value = null;
  try {
    await removeMemory(cible.id, scopeProjet());
    etat.value = {
      ...etat.value,
      items: etat.value.items.filter((entry) => entry.id !== cible.id),
    };
    closeDelete();
  } catch (err) {
    deleteError.value = messageOf(err);
  }
}

// --- Création et modification : formulaire partagé MemoryFormDialog -----------------

const formOpen = ref(false);
const formMode = ref<'create' | 'edit'>('create');
/** Mémoire visée en modification (mode `edit`) ; `null` en création. */
const formTarget = ref<{ id: string; title: string; body: string } | null>(null);

/** « Ajouter » (le « + » de l'en-tête) : formulaire vide sur la portée projet. Ouvre
 *  aussi le formulaire : les lectures « Modifier » en vol sont périées (compteur). */
function askCreate(): void {
  editSeq += 1;
  formMode.value = 'create';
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
async function askEdit(entry: MemorySummary): Promise<void> {
  // Dans l'IDE (ide.sdd 0.1.1) : l'édition vit dans un onglet — ni relecture
  // ni formulaire côté widget (l'onglet relit le contenu FRAIS à son ouverture).
  if (ideOpen !== undefined) {
    ideOpen('memory', entry.id, entry.title);
    return;
  }
  const seq = ++editSeq;
  let complet: MemoryEntry;
  try {
    complet = await getMemory(entry.id, scopeProjet());
  } catch (err) {
    if (seq !== editSeq) return;
    actionError.value = messageOf(err);
    return;
  }
  if (seq !== editSeq) return;
  bodies.value[entry.id] = complet;
  formMode.value = 'edit';
  formTarget.value = { id: entry.id, title: complet.title, body: complet.body };
  formOpen.value = true;
}

/** Succès du formulaire (`saved`) : la ligne apparaît (création, triée par id) ou se
 *  met à jour (modification) ; le corps est mis en cache. */
function onSaved(entry: MemoryEntry): void {
  bodies.value[entry.id] = entry;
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
      <!-- En-tête du bloc (Scenario « en-tête et vide du bloc ») : « Mémoire », avec
           son action d'ajout en bouton « + » nommé par aria-label et title. -->
      <WidgetHeader title="Mémoire" add-label="Ajouter une mémoire" :disabled="etat.status !== 'ready'" @add="askCreate" />
      <p v-if="actionError" data-test="memory-action-error" class="mw-error" role="alert">
        {{ actionError }}
      </p>
      <!-- Sur l'écran d'un projet, seule la mémoire du projet : pas de section
           « Utilisateur » (elle reste dans les paramètres). -->
      <section data-test="memory-section" data-section="project" class="mw-section">
        <h3 class="mw-section__title">Projet</h3>
        <p v-if="etat.status === 'unavailable'" class="mw-state" role="alert">
          La mémoire n'est pas disponible sur ce serveur
        </p>
        <div v-else-if="etat.status === 'error'" class="mw-state">
          <p role="alert">{{ etat.message }}</p>
          <button type="button" data-test="memory-retry" class="mw-btn" @click="load">
            Réessayer
          </button>
        </div>
        <template v-else-if="etat.status === 'ready'">
          <!-- Le vide tient en UNE ligne discrète, sans grand cadre. -->
          <p v-if="etat.items.length === 0" data-test="memory-empty" class="mw-empty">
            Rien de retenu pour l'instant
          </p>
          <ul v-else class="mw-list">
            <li v-for="entry in etat.items" :key="entry.id" data-test="memory-row" class="mw-row">
              <div class="mw-row-head">
                <span class="mw-row-title" data-test="memory-row-title">{{ entry.title }}</span>
                <span class="mw-row-actions">
                  <button
                    type="button"
                    class="mw-btn"
                    data-test="memory-view"
                    :aria-expanded="isOpen(entry.id)"
                    @click="toggleView(entry)"
                  >
                    Voir
                  </button>
                  <!-- « Envoyer à l'assistant » (sendToAssistant.sdd, Handles « mémoire ») :
                       joint la ligne au chat de l'écran ; absent sans registre
                       `ide-attachments` (tableau sans widget chat). -->
                  <button
                    v-if="sendToAssistant !== null"
                    type="button"
                    class="mw-btn"
                    data-test="memory-send"
                    @click="sendMemoryToAssistant(entry)"
                  >
                    Envoyer à l'assistant
                  </button>
                  <button
                    type="button"
                    class="mw-btn"
                    data-test="memory-edit"
                    @click="askEdit(entry)"
                  >
                    Modifier
                  </button>
                  <button
                    type="button"
                    class="mw-btn mw-btn--delete"
                    data-test="memory-delete"
                    @click="askDelete(entry)"
                  >
                    Supprimer
                  </button>
                </span>
              </div>
              <!-- Corps en TEXTE : interpolation + pre-wrap, jamais de HTML brut (FR-5). -->
              <div
                v-if="isOpen(entry.id)"
                data-test="memory-body"
                class="mw-body"
              >
                {{ bodies[entry.id]?.body ?? '' }}
              </div>
            </li>
          </ul>
        </template>
      </section>
    </template>

    <DialogShell
      v-model:open="deleteOpen"
      :title="`Supprimer la mémoire « ${deleteTarget?.title ?? ''} » ?`"
    >
      <p class="mw-delete-text">
        Cette mémoire sera définitivement supprimée de ce que vos agents retiennent de
        ce projet.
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
      :scope="scopeProjet()"
      :id="formTarget?.id"
      :title="formTarget?.title"
      :body="formTarget?.body"
      @saved="onSaved($event)"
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

.mw-section__title {
  margin: 0;
  color: var(--muted);
  font-size: 12px;
  font-weight: 600;
  text-transform: uppercase;
  letter-spacing: 0.04em;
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