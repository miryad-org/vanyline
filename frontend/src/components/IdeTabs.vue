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
import { nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import {
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuPortal,
  DropdownMenuRoot,
  DropdownMenuTrigger,
} from 'reka-ui';
import ContextMenu, { type ContextMenuEntry } from './ContextMenu.vue';
import { isMarkdownPath } from './ideDocuments';
import type {
  IdeCenterGroup,
  IdeDocument,
  IdeDocumentGroup,
} from './ideDocuments';

const props = defineProps<{
  /** Documents ouverts, dans l'ordre d'affichage. */
  documents: IdeDocument[];
  /** Id du document actif, `null` si aucun. */
  activeId: string | null;
  /** État « modifié » par id de document. */
  dirty: Record<string, boolean>;
  /** Groupe du centre que cette barre affiche (« left » ou « right ») :
   *  c'est le groupe d'arrivée des lâchers de glisser-déposer. */
  group: IdeCenterGroup;
}>();

const emit = defineEmits<{
  (e: 'activate', id: string): void;
  (e: 'close', id: string): void;
  (e: 'closeOthers', id: string): void;
  (e: 'closeAll'): void;
  /** Ouvre l'aperçu Markdown d'un fichier (`ide.sdd`, Scenario « ouvrir
   *  l'aperçu à côté ») : émis par l'entrée « Ouvrir l'aperçu à côté » du
   *  menu contextuel d'un onglet editor markdown. `path` : chemin du
   *  fichier. Le câblage (entrée du menu → `IdeShell` → `requestPreviewFor`)
   *  relève de la coquille. */
  (e: 'preview', path: string): void;
  /** Déplace un document vers un emplacement (`ide.sdd` 0.1.1 « Déplacer et
   *  réordonner » : « Remettre dans le panneau » d'un terminal — lot IDE-B2 ;
   *  glisser-déposer et « Déplacer avant »/« Déplacer après » — index cible).
   *  `index` : position dans la liste du groupe d'ARRIVÉE, après retrait du
   *  document source (contrat de `useIdeDocuments().moveTo`) ; absent = fin
   *  de liste. Le déplacement est câblé par `IdeShell` sur `moveTo`. */
  (e: 'move', id: string, group: IdeDocumentGroup, index?: number): void;
}>();

/** Id du document en cours de drag dans CETTE barre (`null` : pas de drag).
 *  Sert de repli quand le `dataTransfer` est illisible (dragover). */
const dragId = ref<string | null>(null);

/** Onglet survolé par un drag (marque visuelle du point de dépôt). */
const dragOverId = ref<string | null>(null);

/** Id du document glissé : `dataTransfer` d'abord (drag entre deux barres),
 *  repli sur l'état local de la barre. */
function draggedId(event: DragEvent): string | null {
  return event.dataTransfer?.getData('text/plain') || dragId.value || null;
}

/** Début du drag d'un onglet : id du document dans le `dataTransfer`
 *  (lecture possible au dépôt, y compris dans l'AUTRE barre d'onglets). */
function onDragStart(doc: IdeDocument, event: DragEvent): void {
  dragId.value = doc.id;
  event.dataTransfer?.setData('text/plain', doc.id);
  if (event.dataTransfer) event.dataTransfer.effectAllowed = 'move';
}

/** Fin du drag (déposée ou annulée) : l'état local de la barre est effacé. */
function onDragEnd(): void {
  dragId.value = null;
  dragOverId.value = null;
}

/** Survol d'un onglet pendant un drag : dépôt accepté, marque visuelle. */
function onTabDragOver(doc: IdeDocument, event: DragEvent): void {
  event.preventDefault();
  if (event.dataTransfer) event.dataTransfer.dropEffect = 'move';
  dragOverId.value = doc.id;
}

/** Dépôt sur un onglet : le document glissé prend la place de l'onglet cible —
 *  `move(id, groupe de CETTE barre, index cible)` ; sans effet si le glissé
 *  EST l'onglet cible. */
function onTabDrop(doc: IdeDocument, event: DragEvent): void {
  const id = draggedId(event);
  dragOverId.value = null;
  if (id === null || id === doc.id) return;
  event.preventDefault();
  event.stopPropagation();
  const index = props.documents.findIndex((d) => d.id === doc.id);
  if (index === -1) return;
  emit('move', id, props.group, index);
}

/** Dépôt sur la zone vide de la barre : ajout à la FIN du groupe. */
function onBarDrop(event: DragEvent): void {
  const id = draggedId(event);
  if (id === null) return;
  event.preventDefault();
  dragOverId.value = null;
  emit('move', id, props.group, props.documents.length);
}

/** Onglet survolé (le bouton de fermeture le remplace sur un onglet modifié). */
const hovered = ref<string | null>(null);

/** Onglet qui contient le focus (focus-within : le ✕ y remplace le point de
 *  modification, comme au survol). */
const focused = ref<string | null>(null);

/** Racine de la tablist : sert à focaliser un onglet au clavier. */
const tablistRef = ref<HTMLElement | null>(null);

// --- Trop d'onglets (ide.sdd) : pas de barre de défilement, la molette fait
//     défiler, l'onglet actif est ramené en vue, et une liste apparaît.

const overflowing = ref(false);
let barObserver: ResizeObserver | undefined;

function measure(): void {
  const bar = tablistRef.value;
  overflowing.value = bar !== null && bar.scrollWidth > bar.clientWidth;
}

function onWheel(event: WheelEvent): void {
  const bar = tablistRef.value;
  // Un geste déjà horizontal (pavé tactile) reste au navigateur.
  if (bar === null || Math.abs(event.deltaX) >= Math.abs(event.deltaY)) return;
  if (bar.scrollWidth <= bar.clientWidth) return;
  // deltaMode 1 : le delta est en lignes.
  bar.scrollLeft += event.deltaMode === 1 ? event.deltaY * 16 : event.deltaY;
  event.preventDefault();
}

/** Mesure le débordement puis ramène l'onglet actif en vue. */
async function revealActive(): Promise<void> {
  await nextTick();
  measure();
  // Le bouton de liste, s'il vient d'apparaître, a rétréci la barre.
  await nextTick();
  const active = tablistRef.value?.querySelector<HTMLElement>('.ide-tabs__item > .tab-active');
  active?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
}

watch(() => [props.activeId, props.documents.map((doc) => doc.id).join('\n')], revealActive);

onMounted(() => {
  if (typeof ResizeObserver !== 'undefined' && tablistRef.value !== null) {
    barObserver = new ResizeObserver(measure);
    barObserver.observe(tablistRef.value);
  }
  void revealActive();
});
onBeforeUnmount(() => barObserver?.disconnect());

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
 *  Fermer tout, puis « Copier le chemin » pour les éditeurs uniquement
 *  (seuls éditeurs et diffs portent un `path` — spec 0.1.1), « Ouvrir
 *  l'aperçu à côté » pour les éditeurs markdown (`ide.sdd`, Scenario «
 *  ouvrir l'aperçu à côté » — pour un autre type de fichier, ni bouton ni
 *  entrée), « Remettre dans le panneau » pour les terminaux (lot IDE-B2) et
 *  « Déplacer à droite »/« Déplacer à gauche » pour les documents des deux
 *  groupes du centre. */
function entriesFor(doc: IdeDocument): ContextMenuEntry[] {
  const entries: ContextMenuEntry[] = [
    { label: 'Fermer', action: () => emit('close', doc.id) },
    { label: 'Fermer les autres', action: () => emit('closeOthers', doc.id) },
    { label: 'Fermer tout', action: () => emit('closeAll') },
  ];
  if (doc.kind === 'editor' && doc.path !== undefined) {
    const path = doc.path; // capture : le narrowing survit dans la closure
    entries.push({ sep: true });
    entries.push({ label: 'Copier le chemin', action: () => copyPath(path) });
    // Scenario « ouvrir l'aperçu à côté » : seuls les fichiers markdown —
    // pour un autre type, ni bouton ni entrée de menu d'onglet.
    if (isMarkdownPath(path)) {
      entries.push({
        label: 'Ouvrir l\'aperçu à côté',
        action: () => emit('preview', path),
      });
    }
  }
  if (doc.kind === 'terminal') {
    entries.push({ sep: true });
    entries.push({
      label: 'Remettre dans le panneau',
      action: () => emit('move', doc.id, 'bottom'),
    });
  }
  // Les deux groupes du centre : un document peut passer de l'un à l'autre
  // (« Déplacer à droite » depuis le groupe gauche, « Déplacer à gauche »
  // depuis le groupe droit). Le modèle (`moveTo`) ne recrée jamais le
  // document — le rendu d'`IdeShell` conserve l'élément (grille + v-show).
  if (doc.group === 'left' || doc.group === 'right') {
    const target: IdeDocumentGroup = doc.group === 'left' ? 'right' : 'left';
    entries.push({ sep: true });
    entries.push({
      label: target === 'right' ? 'Déplacer à droite' : 'Déplacer à gauche',
      action: () => emit('move', doc.id, target),
    });
    // Réordonnancement au clavier (glisser-déposer sans souris) : un cran
    // avant / après — l'index émis est celui du groupe d'ARRIVÉE après
    // retrait du document source (contrat de `moveTo`), donc `index ± 1`.
    const index = props.documents.findIndex((d) => d.id === doc.id);
    if (index > 0) {
      entries.push({
        label: 'Déplacer avant',
        action: () => emit('move', doc.id, doc.group, index - 1),
      });
    }
    if (index !== -1 && index < props.documents.length - 1) {
      entries.push({
        label: 'Déplacer après',
        action: () => emit('move', doc.id, doc.group, index + 1),
      });
    }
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
  <div class="ide-tabs-bar">
  <div
    ref="tablistRef"
    class="ide-tabs"
    role="tablist"
    aria-label="Documents ouverts"
    @keydown="onTablistKeydown"
    @dragover.prevent
    @drop="onBarDrop"
    @wheel="onWheel"
  >
    <ContextMenu v-for="(doc, index) in documents" :key="doc.id" :entries="entriesFor(doc)">
      <!-- Un conteneur par onglet : le `role="tab"` (titre + point de
           modification) et le bouton de fermeture sont FRÈRES — le bouton
           n'est jamais imbriqué dans le rôle tab (spec « Accessibilité des
           onglets »). -->
      <div
        class="ide-tabs__item"
        :class="{ 'ide-tabs__item--drag-over': dragOverId === doc.id }"
        :data-doc-id="doc.id"
        draggable="true"
        @dragstart="onDragStart(doc, $event)"
        @dragend="onDragEnd"
        @dragover="onTabDragOver(doc, $event)"
        @drop="onTabDrop(doc, $event)"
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
    <DropdownMenuRoot v-if="overflowing">
      <DropdownMenuTrigger class="ide-tabs__more" aria-label="Onglets ouverts" title="Onglets ouverts">
        ⌄
      </DropdownMenuTrigger>
      <DropdownMenuPortal>
        <DropdownMenuContent class="ide-tabs-menu" data-ide-tabs-menu align="end" :side-offset="2">
          <DropdownMenuItem
            v-for="doc in documents"
            :key="doc.id"
            class="ide-tabs-menu__item"
            :data-active="doc.id === activeId ? '' : undefined"
            @select="emit('activate', doc.id)"
          >
            <span class="ide-tabs-menu__title">{{ doc.title }}</span>
            <span v-if="dirty[doc.id]" class="dirty-dot" aria-label="modifié">●</span>
            <span class="ide-tabs-menu__path">{{ doc.path }}</span>
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenuPortal>
    </DropdownMenuRoot>
  </div>
</template>

<style scoped>
.ide-tabs-bar {
  display: flex;
  align-items: stretch;
  min-width: 0;
}
.ide-tabs__more {
  flex: none;
  width: 28px;
  border: none;
  border-left: 1px solid var(--border);
  border-bottom: 1px solid var(--border);
  background: var(--surface);
  color: var(--muted);
  cursor: pointer;
}
.ide-tabs__more:hover,
.ide-tabs__more[data-state='open'] {
  background: var(--surface-2);
  color: var(--text);
}
.ide-tabs__more:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: -2px;
}

.ide-tabs {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: row;
  align-items: stretch;
  height: 35px;
  overflow-x: auto;
  overflow-y: hidden;
  background: var(--surface);
  border-bottom: 1px solid var(--border);
  scrollbar-width: none;
}
.ide-tabs::-webkit-scrollbar {
  display: none;
}

.ide-tabs__item {
  display: inline-flex;
  align-items: stretch;
  flex: none;
  border-right: 1px solid var(--border);
}

/* Onglet survolé par un drag : marque du point de dépôt. */
.ide-tabs__item--drag-over > .tab {
  background: var(--surface-2);
  border-top-color: var(--accent);
}

.tab {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  box-sizing: border-box;
  height: 35px;
  max-width: 220px;
  padding: 0 6px 0 10px;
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
  color: var(--text);
}

/* Le relief de l'onglet actif est porté par le conteneur : la croix, sœur du
   `role="tab"`, en fait partie (ide.sdd). Liseré en ombre interne : aucune
   hauteur ajoutée. */
.ide-tabs__item:has(> .tab-active) {
  background: var(--surface-2);
  box-shadow: inset 0 2px 0 var(--accent);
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

<!-- Le menu est téléporté hors du composant : styles globaux, ciblés par attribut. -->
<style>
[data-ide-tabs-menu] {
  min-width: 240px;
  max-width: 480px;
  max-height: 60vh;
  overflow-y: auto;
  padding: 4px;
  background: var(--surface-2);
  border: 1px solid var(--border);
  border-radius: 6px;
  font-size: 12.5px;
  z-index: 9999;
}
[data-ide-tabs-menu] [role='menuitem'] {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 4px 8px;
  border-radius: 4px;
  color: var(--text);
  white-space: nowrap;
  cursor: default;
  outline: none;
}
[data-ide-tabs-menu] [role='menuitem'][data-highlighted],
[data-ide-tabs-menu] [role='menuitem'][data-active] {
  background: var(--accent-bg);
}
[data-ide-tabs-menu] .ide-tabs-menu__path {
  margin-left: auto;
  overflow: hidden;
  text-overflow: ellipsis;
  color: var(--muted);
  font-size: 11px;
}
</style>
