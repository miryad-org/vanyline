/**
 * Documents ouverts de l'IDE (spec `ide.sdd`, section
 * « Documents (ideDocuments.ts) », Scenarios `ouvrir_un_fichier` et
 * `fermeture_d_un_document_modifie`).
 *
 * Logique pure : `ref`/`computed` de Vue, aucun DOM au-delà du `window.confirm`
 * par défaut (injectable par `options.confirm`). `IdeTabs.vue` en est la barre
 * d'onglets.
 */
import { computed, ref, type ComputedRef, type Ref } from 'vue';

/** Un document ouvert dans le centre de l'IDE : éditeur (`editor:<chemin>`) ou
 *  diff (`diff:<chemin>`, `staged` pour une diff indexée). `title` = nom de
 *  base, `Diff · <nom>` pour une diff. */
export interface IdeDocument {
  id: string;
  kind: 'editor' | 'diff';
  path: string;
  staged?: boolean;
  title: string;
}

/** Options de `useIdeDocuments` : `confirm` demande si un document modifié
 *  peut être fermé ; par défaut `window.confirm`. */
export interface IdeDocumentsOptions {
  confirm?: (title: string) => boolean;
}

/** State des documents ouverts : liste ordonnée, document actif, état
 *  « modifié » par id, et les opérations d'ouverture / fermeture. */
export interface IdeDocuments {
  /** Documents ouverts, dans l'ordre d'ouverture. */
  documents: Ref<IdeDocument[]>;
  /** Id du document actif, `null` si aucun. */
  activeId: Ref<string | null>;
  /** Document actif (dérivé de `activeId`). */
  active: ComputedRef<IdeDocument | undefined>;
  /** Ouvre (ou active) l'éditeur d'un chemin — jamais de doublon. */
  openEditor(path: string): void;
  /** Ouvre (ou active) la diff d'un chemin ; un `staged` différent met à jour
   *  la diff existante — jamais de doublon. */
  openDiff(path: string, staged?: boolean): void;
  /** Rend un document ouvert actif (sans effet si inconnu). */
  activate(id: string): void;
  /** Ferme un document : `false` si modifié et `confirm` refuse (rien ne
   *  change) ; sinon retire le document et son état dirty, et active le
   *  voisin (précédent, sinon suivant) s'il était actif. */
  close(id: string): boolean;
  /** Ferme tous les autres documents ; un refus de `confirm` laisse l'onglet. */
  closeOthers(id: string): void;
  /** Ferme tous les documents ; un refus de `confirm` laisse l'onglet. */
  closeAll(): void;
  /** Ferme l'éditeur ET la diff d'un chemin, sans confirmation (le fichier
   *  n'existe plus). */
  closeByPath(path: string): void;
  /** Pose (ou retire) l'état « modifié » d'un document. */
  setDirty(id: string, dirty: boolean): void;
  /** L'état « modifié » d'un document (faux si inconnu). */
  isDirty(id: string): boolean;
}

function editorId(path: string): string {
  return `editor:${path}`;
}

function diffId(path: string): string {
  return `diff:${path}`;
}

/** Nom de base : dernier segment après `/`. */
function baseName(path: string): string {
  const slash = path.lastIndexOf('/');
  return slash === -1 ? path : path.slice(slash + 1);
}

/** Message de confirmation d'un document modifié (contrat `ide.sdd`). */
function confirmMessage(title: string): string {
  return `${title} a des modifications non enregistrées. Fermer quand même ?`;
}

/** State des documents ouverts de l'IDE (logique pure, sans DOM). */
export function useIdeDocuments(options: IdeDocumentsOptions = {}): IdeDocuments {
  const confirm =
    options.confirm ??
    ((title: string) => {
      return window.confirm(confirmMessage(title));
    });

  const documents = ref<IdeDocument[]>([]);
  const activeId = ref<string | null>(null);
  const dirtyStates = new Map<string, boolean>();

  const active = computed(() => documents.value.find((d) => d.id === activeId.value));

  function activate(id: string): void {
    if (documents.value.some((d) => d.id === id)) {
      activeId.value = id;
    }
  }

  /** Retire un document (et son état dirty) ; s'il était actif, active le
   *  voisin : le précédent, sinon le suivant, sinon `null`. */
  function removeDocument(id: string): void {
    const index = documents.value.findIndex((d) => d.id === id);
    if (index === -1) return;
    documents.value.splice(index, 1);
    dirtyStates.delete(id);
    if (activeId.value === id) {
      const previous = documents.value[index - 1];
      const next = documents.value[index];
      activeId.value = previous?.id ?? next?.id ?? null;
    }
  }

  function close(id: string): boolean {
    const document = documents.value.find((d) => d.id === id);
    if (!document) return false;
    if (isDirty(id) && !confirm(document.title)) return false;
    removeDocument(id);
    return true;
  }

  function openEditor(path: string): void {
    const id = editorId(path);
    const existing = documents.value.find((d) => d.id === id);
    if (existing) {
      activeId.value = id;
      return;
    }
    documents.value.push({ id, kind: 'editor', path, title: baseName(path) });
    activeId.value = id;
  }

  function openDiff(path: string, staged?: boolean): void {
    const id = diffId(path);
    const existing = documents.value.find((d) => d.id === id);
    if (existing) {
      if (staged !== undefined) existing.staged = staged;
      activeId.value = id;
      return;
    }
    const document: IdeDocument = { id, kind: 'diff', path, title: `Diff · ${baseName(path)}` };
    if (staged !== undefined) document.staged = staged;
    documents.value.push(document);
    activeId.value = id;
  }

  function closeOthers(id: string): void {
    for (const document of [...documents.value]) {
      if (document.id !== id) close(document.id);
    }
  }

  function closeAll(): void {
    for (const document of [...documents.value]) {
      close(document.id);
    }
  }

  function closeByPath(path: string): void {
    for (const document of [...documents.value]) {
      if (document.path === path) removeDocument(document.id);
    }
  }

  function setDirty(id: string, dirty: boolean): void {
    dirtyStates.set(id, dirty);
  }

  function isDirty(id: string): boolean {
    return dirtyStates.get(id) ?? false;
  }

  return {
    documents,
    activeId,
    active,
    openEditor,
    openDiff,
    activate,
    close,
    closeOthers,
    closeAll,
    closeByPath,
    setDirty,
    isDirty,
  };
}