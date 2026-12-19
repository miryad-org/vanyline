<script lang="ts">
/**
 * Id du `role="tabpanel"` associé au document `id` (spec `ide.sdd`,
 * « Accessibilité des onglets » : chaque onglet porte `aria-controls` vers
 * son panneau). Préfixe `ide-doc-` suivi de l'id nettoyé : tout caractère
 * hors `[A-Za-z0-9_-]` devient `_`. `IdeShell` s'en sert pour les ids des
 * tabpanels du centre.
 */
export function docPanelId(id: string): string {
  return `ide-doc-${id.replace(/[^A-Za-z0-9_-]/g, '_')}`;
}
</script>

<script setup lang="ts">
/**
 * Barre d'onglets des documents ouverts du centre de l'IDE
 * (spec `ide.sdd`, sections « CENTRE », « Accessibilité des onglets »,
 * « Marque de modification », Scenario `clic_droit_sur_un_onglet_editeur`).
 *
 * Composant présentational : il reçoit l'état (`documents`, `activeId`,
 * `dirty`) tenu par `useIdeDocuments()` et émet les intentions
 * (`activate`, `close`, `closeOthers`, `closeAll`) — la confirmation d'un
 * document modifié reste du côté de `useIdeDocuments.close()`.
 *
 * Accessibilité (tabulation unique « roving tabindex », clavier des flèches,
 * bouton de fermeture frère du `role="tab"`, `aria-controls` via
 * `docPanelId`) et marque de modification : cf. la spec.
 */
import { ref } from 'vue';
import ContextMenu, { type ContextMenuEntry } from './ContextMenu.vue';
import type { IdeDocument } from './ideDocuments';

const props = defineProps<{
  /** Documents ouverts, dans l'ordre d'affichage. */
  documents: IdeDocument[];
  /** Id du document actif, `null` si aucun. */
  activeId: string | null;
  /** État « modifié » par id de document. */
  dirty: Record<string, boolean>;
}>();

const emit = defineEmits<{
  (e: 'activate', id: string): void;
  (e: 'close', id: string): void;
  (e: 'closeOthers', id: string): void;
  (e: 'closeAll'): void;
}>();

/** Onglet survolé (le bouton de fermeture le remplace sur un onglet modifié). */
const hovered = ref<string | null>(null);

/** Onglet qui contient le focus (focus-within : le ✕ y remplace le point de
 *  modification, comme au survol). */
const focused = ref<string | null>(null);

/** Racine de la tablist : sert à focaliser un onglet au clavier. */
const tablistRef = ref<HTMLElement | null>(null);

/** Le bouton de fermeture est visible sur l'onglet actif, au survol ou au
 *  focus de l'onglet. */
function showClose(doc: IdeDocument): boolean {
  return (
    props.activeId === doc.id ||
    hovered.value === doc.id ||
    focused.value === doc.id
  );
}

/** Marque de modification (spec « Marque de modification ») : un document
 *  modifié montre TOUJOURS le point ● — actif ou non — ; au survol ou au
 *  focus-within de l'onglet, le point cède la place au bouton de fermeture. */
function showDot(doc: IdeDocument): boolean {
  return (
    props.dirty[doc.id] === true &&
    hovered.value !== doc.id &&
    focused.value !== doc.id
  );
}

/** Roving tabindex (spec « Accessibilité des onglets ») : seul l'onglet actif
 *  est dans l'ordre de tabulation ; sans onglet actif, le premier. */
function tabIndexFor(index: number): number {
  const doc = props.documents[index];
  if (doc === undefined) return -1;
  if (props.activeId === null) return index === 0 ? 0 : -1;
  return doc.id === props.activeId ? 0 : -1;
}

/** Éléments `[role="tab"]` de la tablist, dans l'ordre des documents. */
function tabElements(): HTMLElement[] {
  return [...(tablistRef.value?.querySelectorAll<HTMLElement>('[role="tab"]') ?? [])];
}

/** Focalise l'onglet d'index `index` (circulaire : modulo la longueur). */
function focusTabAt(index: number): void {
  const tabs = tabElements();
  if (tabs.length === 0) return;
  const wrapped = ((index % tabs.length) + tabs.length) % tabs.length;
  tabs[wrapped]?.focus();
}

/** Clavier de la tablist (spec « Accessibilité des onglets ») : flèches
 *  circulaires qui déplacent le focus ET activent, Début/Fin au
 *  premier/dernier, Entrée/Espace activent l'onglet focalisé, Suppr ferme. */
function onTablistKeydown(event: KeyboardEvent): void {
  const target = event.target;
  if (!(target instanceof HTMLElement)) return;
  const holder = target.closest<HTMLElement>('[data-doc-id]');
  const currentId = holder?.dataset.docId;
  if (currentId === undefined) return;
  const index = props.documents.findIndex((doc) => doc.id === currentId);
  if (index === -1) return;
  const count = props.documents.length;
  switch (event.key) {
    case 'ArrowRight':
      event.preventDefault();
      focusTabAt(index + 1);
      emit('activate', props.documents[(index + 1) % count].id);
      break;
    case 'ArrowLeft':
      event.preventDefault();
      focusTabAt(index - 1);
      emit('activate', props.documents[(index - 1 + count) % count].id);
      break;
    case 'Home':
      event.preventDefault();
      focusTabAt(0);
      break;
    case 'End':
      event.preventDefault();
      focusTabAt(count - 1);
      break;
    case 'Enter':
    case ' ':
      // Un vrai <button> déclenche déjà son clic natif sur Entrée/Espace :
      // pas de double action quand le focus est sur le bouton de fermeture.
      if (target.closest('button') !== null) return;
      event.preventDefault();
      emit('activate', currentId);
      break;
    case 'Delete':
      event.preventDefault();
      emit('close', currentId);
      break;
    default:
      break;
  }
}

/** focus-within de l'onglet : le ✕ remplace le point de modification. */
function onItemFocusIn(doc: IdeDocument): void {
  focused.value = doc.id;
}

function onItemFocusOut(doc: IdeDocument, event: FocusEvent): void {
  // Le focus reste dans l'onglet (onglet ↔ bouton) : le suivi continue.
  const next = event.relatedTarget;
  const holder = event.currentTarget;
  if (next instanceof Node && holder instanceof Node && holder.contains(next)) {
    return;
  }
  if (focused.value === doc.id) focused.value = null;
}

/** Entrées du menu contextuel d'un onglet : Fermer, Fermer les autres,
 *  Fermer tout, puis « Copier le chemin » pour les éditeurs uniquement. */
function entriesFor(doc: IdeDocument): ContextMenuEntry[] {
  const entries: ContextMenuEntry[] = [
    { label: 'Fermer', action: () => emit('close', doc.id) },
    { label: 'Fermer les autres', action: () => emit('closeOthers', doc.id) },
    { label: 'Fermer tout', action: () => emit('closeAll') },
  ];
  if (doc.kind === 'editor') {
    entries.push({ sep: true });
    entries.push({ label: 'Copier le chemin', action: () => copyPath(doc.path) });
  }
  return entries;
}

/** Écrit le chemin (sans le préfixe `editor:`) dans le presse-papiers ;
 *  sans effet si l'API clipboard est absente du navigateur. */
function copyPath(path: string): void {
  void navigator.clipboard?.writeText(path);
}

/** Clic gauche = activer ; clic du milieu = fermer (sans activer). */
function onTabClick(doc: IdeDocument, event: MouseEvent): void {
  if (event.button === 1) {
    emit('close', doc.id);
    return;
  }
  if (event.button === 0) emit('activate', doc.id);
}
</script>

<template>
  <div
    ref="tablistRef"
    class="ide-tabs"
    role="tablist"
    aria-label="Documents ouverts"
    @keydown="onTablistKeydown"
  >
    <ContextMenu v-for="(doc, index) in documents" :key="doc.id" :entries="entriesFor(doc)">
      <!-- Un conteneur par onglet : le `role="tab"` (titre + point de
           modification) et le bouton de fermeture sont FRÈRES — le bouton
           n'est jamais imbriqué dans le rôle tab (spec « Accessibilité des
           onglets »). -->
      <div
        class="ide-tabs__item"
        :data-doc-id="doc.id"
        @click="onTabClick(doc, $event)"
        @mouseenter="hovered = doc.id"
        @mouseleave="hovered = null"
        @focusin="onItemFocusIn(doc)"
        @focusout="onItemFocusOut(doc, $event)"
      >
        <div
          role="tab"
          class="tab"
          :class="{ 'tab-active': doc.id === activeId }"
          :data-doc-id="doc.id"
          :aria-selected="doc.id === activeId"
          :aria-controls="docPanelId(doc.id)"
          :tabindex="tabIndexFor(index)"
          :title="doc.path"
        >
          <span class="tab-title">{{ doc.title }}</span>
          <!-- Marque de modification : le point ● est TOUJOURS visible sur un
               document modifié (actif ou non) tant que l'onglet n'est ni
               survolé ni focus — le point cède alors la place au ✕. -->
          <span
            v-if="showDot(doc)"
            class="dirty-dot"
            aria-hidden="true"
            >●</span
          >
        </div>
        <button
          v-if="showClose(doc)"
          type="button"
          class="tab-close"
          :aria-label="`Fermer ${doc.title}`"
          :tabindex="doc.id === activeId ? 0 : -1"
          @click.stop="emit('close', doc.id)"
        >
          ✕
        </button>
      </div>
    </ContextMenu>
  </div>
</template>

<style scoped>
.ide-tabs {
  display: flex;
  flex-direction: row;
  align-items: stretch;
  height: 35px;
  overflow-x: auto;
  overflow-y: hidden;
  background: var(--surface);
  border-bottom: 1px solid var(--border);
  scrollbar-width: thin;
}

.ide-tabs__item {
  display: inline-flex;
  align-items: stretch;
  flex: none;
  border-right: 1px solid var(--border);
}

.tab {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  box-sizing: border-box;
  height: 35px;
  max-width: 220px;
  padding: 0 6px 0 10px;
  background: var(--surface);
  color: var(--muted);
  font-size: 13px;
  white-space: nowrap;
  cursor: default;
  user-select: none;
  border-top: 2px solid transparent;
}

.tab:hover {
  color: var(--text);
}

.tab-active {
  background: var(--surface-2);
  color: var(--text);
  border-top-color: var(--accent);
}

.tab-title {
  overflow: hidden;
  text-overflow: ellipsis;
}

.tab-close {
  align-self: center;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 16px;
  height: 16px;
  margin-right: 4px;
  padding: 0;
  border: none;
  border-radius: 3px;
  background: none;
  color: var(--muted);
  font-size: 11px;
  cursor: pointer;
}

.tab-close:hover {
  background: var(--border);
  color: var(--text);
}

/* Focus visible (spec « Accessibilité des onglets »). */
.tab:focus-visible,
.tab-close:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: -2px;
}

.dirty-dot {
  color: var(--accent);
  font-size: 10px;
  line-height: 1;
}
</style>