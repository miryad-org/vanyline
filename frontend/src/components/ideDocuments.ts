/**
 * Documents ouverts de l'IDE (spec `ide.sdd`, sections
 * « Documents (ideDocuments.ts) » et « Espace de travail à onglets (0.1.1) »,
 * Scenarios `ouvrir_un_fichier`, `fermeture_d_un_document_modifie`,
 * `ouvrir une ressource dans un onglet`, `santé du code en onglet`,
 * `scinder et fermer le groupe`, `réordonner` et
 * `un terminal monte dans l'éditeur sans redémarrer`).
 *
 * Logique pure : `ref`/`computed` de Vue, aucun DOM au-delà du `window.confirm`
 * par défaut (injectable par `options.confirm`). `IdeTabs.vue` en est la barre
 * d'onglets.
 *
 * Modèle 0.1.1 : chaque document porte un `kind` (`editor`, `diff`,
 * `terminal`, `memory`, `artifact`, `workflow`, `run`, `health`, `preview`),
 * un identifiant unique `<kind>:<clé>` et un emplacement — groupe `left` ou
 * `right` du centre, ou panneau inférieur (`bottom`, terminaux seuls). Le
 * groupe droit n'existe que s'il a un onglet ; chaque groupe a son document
 * actif ; le dernier groupe utilisé reçoit les ouvertures. Déplacer
 * (`moveTo`) ne recrée jamais un document : même identifiant, même état
 * « modifié » (le « même instance » côté rendu relève du Teleport, lot IDE-B).
 */
import { computed, ref, type ComputedRef, type Ref } from 'vue';

/** Kind d'un document ouvert (spec `ide.sdd`, « Espace de travail à onglets
 *  (0.1.1) »). */
export type IdeDocumentKind =
  | 'editor'
  | 'diff'
  | 'terminal'
  | 'memory'
  | 'artifact'
  | 'workflow'
  | 'run'
  | 'health'
  | 'specdd'
  | 'preview';

/** Emplacement d'un document : groupe `left` ou `right` du centre, ou panneau
 *  inférieur (`bottom`, réservé aux terminaux). */
export type IdeDocumentGroup = 'left' | 'right' | 'bottom';

/** Kinds de ressource qu'un widget peut demander à ouvrir dans un onglet
 *  (ide.sdd 0.1.1, « les widgets reçoivent un ouvreur injecté `ide-open` ») :
 *  une mémoire, un artefact, un workflow ou un run. */
export type IdeOpenKind = 'memory' | 'artifact' | 'workflow' | 'run';

/** Ouvreur injecté `ide-open` (clé d'injection du même nom) : ouvre (ou
 *  active) la ressource `<kind>:<clé>` dans un onglet du centre, avec un
 *  titre lisible facultatif. Fourni par `IdeShell` ; les widgets l'injectent
 *  pour déléguer l'ouverture à l'IDE (hors de l'IDE, ils conservent leur
 *  comportement propre — navigation ou affichage inline). */
export type IdeOpenFn = (kind: IdeOpenKind, key: string, title?: string) => void;

/** Groupe du centre (le panneau inférieur n'en est pas un). */
export type IdeCenterGroup = 'left' | 'right';

/** Un document ouvert dans l'IDE. `id` = `<kind>:<clé>` (jamais de doublon) ;
 *  `title` = nom de base (`Diff · <nom>` pour une diff, `Aperçu · <nom>` pour
 *  un aperçu, la clé pour une ressource tant que l'appelant ne fournit pas de
 *  titre) ; `path` réservé aux éditeurs, diffs et aperçus ; `group` =
 *  emplacement. */
export interface IdeDocument {
  id: string;
  kind: IdeDocumentKind;
  /** Chemin du fichier — éditeurs, diffs et aperçus uniquement. */
  path?: string;
  /** Diff indexée (diffs uniquement). */
  staged?: boolean;
  title: string;
  /** Emplacement : groupe du centre ou panneau inférieur. */
  group: IdeDocumentGroup;
}

/** Options de `useIdeDocuments` : `confirm` demande si un document modifié
 *  peut être fermé ; par défaut `window.confirm`. */
export interface IdeDocumentsOptions {
  confirm?: (title: string) => boolean;
}

/** State des documents ouverts : liste ordonnée (tous emplacements), document
 *  actif par groupe du centre, état « modifié » par id, et les opérations
 *  d'ouverture / fermeture / déplacement / réordonnancement. */
export interface IdeDocuments {
  /** Documents ouverts, dans l'ordre d'ouverture (tous emplacements). */
  documents: Ref<IdeDocument[]>;
  /** Id du document actif du dernier groupe utilisé, `null` si aucun. */
  activeId: ComputedRef<string | null>;
  /** Document actif (dérivé de `activeId`). */
  active: ComputedRef<IdeDocument | undefined>;
  /** Documents d'un emplacement, dans l'ordre d'affichage. */
  documentsIn(group: IdeDocumentGroup): ComputedRef<IdeDocument[]>;
  /** Id du document actif d'un groupe du centre, `null` si aucun. */
  activeIdIn(group: IdeCenterGroup): ComputedRef<string | null>;
  /** Groupe du centre qui reçoit les ouvertures : le dernier groupe utilisé. */
  targetGroup: ComputedRef<IdeCenterGroup>;
  /** Ouvre (ou active) l'éditeur d'un chemin — jamais de doublon. */
  openEditor(path: string): void;
  /** Ouvre un chemin depuis un ouvreur de fichier (clic d'arborescence, lien
   *  markdown relatif, paramètre `?file=`) : une image MATRICIELLE ouvre son
   *  APERÇU (`preview:<chemin>`, aucun éditeur de texte) ; un `.svg` n'est
   *  pas une image matricielle — il ouvre l'éditeur de texte comme tout
   *  fichier, son image s'obtenant par « Ouvrir l'aperçu » (`openPreview`) ;
   *  tout autre fichier ouvre l'éditeur (`ide.sdd`, Scenario « visualiser une
   *  image », ligne And). */
  openFile(path: string): void;
  /** Ouvre (ou active) la diff d'un chemin ; un `staged` différent met à jour
   *  la diff existante — jamais de doublon. */
  openDiff(path: string, staged?: boolean): void;
  /** Ouvre (ou active) l'aperçu d'un chemin dans l'AUTRE groupe du centre
   *  (`ide.sdd`, Scenarios « ouvrir l'aperçu à côté », « aperçu — le focus
   *  reste à l'éditeur » et « aperçu depuis l'arborescence ») : le groupe
   *  opposé à celui de l'éditeur du fichier ; SANS éditeur ouvert sur le
   *  chemin (entrée « Ouvrir l'aperçu » de l'arborescence), le DERNIER groupe
   *  utilisé, et l'aperçu y devient actif — aucun éditeur n'est créé. La
   *  demande avec éditeur ouvert ne fait JAMAIS de l'aperçu le document actif
   *  ni le dernier groupe : c'est l'éditeur concerné qui est activé (visible,
   *  curseur, ouvertures suivantes dans SON groupe) ; un aperçu déplacé dans
   *  le groupe de l'éditeur repart dans l'autre. Ont un aperçu : markdown
   *  (`isMarkdownPath`), SVG et images matricielles (`isImageOrSvgPath`) —
   *  sans effet pour tout autre chemin, ni bouton ni entrée de menu pour
   *  ceux-là. Jamais de doublon. */
  openPreview(path: string): void;
  /** Ouvre (ou laisse ouvert) un terminal dans le panneau inférieur — jamais
   *  de doublon. Le sous-onglet actif du panneau inférieur reste la décision
   *  de l'IDE (lot IDE-B) : rouvrir un terminal existant n'a pas d'effet ici. */
  openTerminal(key: string, title?: string): void;
  /** Ouvre (ou active) l'édition d'une mémoire dans un onglet — jamais de
   *  doublon. */
  openMemory(key: string, title?: string): void;
  /** Ouvre (ou active) la consultation d'un artefact dans un onglet — jamais
   *  de doublon. */
  openArtifact(key: string, title?: string): void;
  /** Ouvre (ou active) la consultation d'un workflow dans un onglet — jamais
   *  de doublon. */
  openWorkflow(key: string, title?: string): void;
  /** Ouvre (ou active) la consultation d'un run dans un onglet — jamais de
   *  doublon. */
  openRun(key: string, title?: string): void;
  /** Ouvre (ou active) la santé du code dans un onglet `health` — jamais de
   *  doublon. */
  openHealth(key: string, title?: string): void;
  /** Ouvre (ou active) les spécifications (éléments ouverts SpecDD/DSD) dans un
   *  onglet `specdd` — jamais de doublon (SpecddWidget.sdd, FR-4). */
  openSpecdd(key: string, title?: string): void;
  /** Rend un document ouvert actif dans son groupe (sans effet si inconnu ou
   *  dans le panneau inférieur) et fait de ce groupe le dernier utilisé. */
  activate(id: string): void;
  /** Ferme un document : `false` si modifié et `confirm` refuse (rien ne
   *  change) ; sinon retire le document et son état dirty, et active le voisin
   *  de son emplacement (précédent, sinon suivant) s'il était actif. */
  close(id: string): boolean;
  /** Ferme tous les autres documents ; un refus de `confirm` laisse l'onglet. */
  closeOthers(id: string): void;
  /** Ferme tous les documents ; un refus de `confirm` laisse l'onglet. */
  closeAll(): void;
  /** Ferme l'éditeur ET la diff d'un chemin, sans confirmation (le fichier
   *  n'existe plus). */
  closeByPath(path: string): void;
  /** Déplace un document : réordonnancement dans son emplacement (avec
   *  `index`, position dans la liste du groupe d'arrivée — bornée), changement
   *  de groupe, ou vers/depuis le panneau inférieur (terminaux seuls — sans
   *  effet pour un autre kind). Sans effet si le document est inconnu. Le
   *  document n'est jamais recréé (même `id`, même état dirty) : à l'arrivée
   *  dans un groupe du centre il y devient actif et le groupe devient le
   *  dernier utilisé ; un réordonnancement ne change pas le document actif. */
  moveTo(id: string, group: IdeDocumentGroup, index?: number): void;
  /** Pose (ou retire) l'état « modifié » d'un document. */
  setDirty(id: string, dirty: boolean): void;
  /** L'état « modifié » d'un document (faux si inconnu). */
  isDirty(id: string): boolean;
  /** Renomme un document ouvert (ide.sdd, Scenario « le titre suit un
   *  renommage » — l'enregistrement réussi d'une mémoire renomme son onglet).
   *  Sans effet si le document est inconnu. */
  setTitle(id: string, title: string): void;
}

/** Kinds de ressource : tout sauf fichier (éditeur/diff/aperçu) et terminal. */
type IdeResourceKind = Exclude<IdeDocumentKind, 'editor' | 'diff' | 'terminal' | 'preview'>;

function editorId(path: string): string {
  return `editor:${path}`;
}

function diffId(path: string): string {
  return `diff:${path}`;
}

/** Un chemin est markdown quand son extension est `.md` ou `.markdown`
 *  (insensible à la casse) — seuls ces fichiers ont un aperçu (`ide.sdd`,
 *  Scenario « ouvrir l'aperçu à côté »). */
export function isMarkdownPath(path: string): boolean {
  return /\.(md|markdown)$/i.test(path);
}

/** Extensions d'image matricielle (`ide.sdd`, Scenario « visualiser une
 *  image ») : ouvertes dans un document `preview:<chemin>` affiché par
 *  `panels/ImagePreview.vue`, jamais dans un éditeur de texte. */
const IMAGE_EXTENSIONS: readonly string[] = [
  'png',
  'jpg',
  'jpeg',
  'gif',
  'webp',
  'avif',
  'bmp',
  'ico',
];

/** MIME par extension d'image — source de l'URL `data:` de
 *  `panels/ImagePreview.vue`. Table unique avec `IMAGE_EXTENSIONS` + `svg` :
 *  les deux listes d'extensions ne peuvent pas diverger. */
const IMAGE_MIME: Record<string, string> = {
  png: 'image/png',
  jpg: 'image/jpeg',
  jpeg: 'image/jpeg',
  gif: 'image/gif',
  webp: 'image/webp',
  avif: 'image/avif',
  bmp: 'image/bmp',
  ico: 'image/x-icon',
  svg: 'image/svg+xml',
};

/** Extension (en minuscules) d'un chemin, `''` si aucune. */
function pathExtension(path: string): string {
  const match = /\.([A-Za-z0-9]+)$/.exec(path);
  if (match === null) return '';
  return (match[1] ?? '').toLowerCase();
}

/** Un chemin est SVG quand son extension est `.svg` (insensible à la casse) :
 *  l'aperçu l'affiche comme une image (`panels/ImagePreview.sdd`) et son menu
 *  contextuel porte « Ouvrir l'aperçu » (Explorer.sdd, Scenario « entrée
 *  d'aperçu des fichiers Markdown »). */
export function isSvgPath(path: string): boolean {
  return pathExtension(path) === 'svg';
}

/** Un chemin est une image quand son extension est l'une des huit
 *  matricielles (`ide.sdd`, Scenario « visualiser une image ») ou `.svg` :
 *  ces chemins ONT un aperçu (`openPreview` l'accepte, rendu par
 *  `panels/ImagePreview.vue`). Attention : seul un document `preview:<chemin>`
 *  affiche l'image — un `.svg` ouvert comme fichier (`openFile`) est un
 *  fichier de texte comme un autre (ligne And du Scenario) et son image
 *  s'obtenant par « Ouvrir l'aperçu ». */
export function isImageOrSvgPath(path: string): boolean {
  const extension = pathExtension(path);
  return extension === 'svg' || IMAGE_EXTENSIONS.includes(extension);
}

/** MIME de l'image d'un chemin (source de l'URL `data:` de
 *  `panels/ImagePreview.vue`), `null` si le chemin n'est pas une image. */
export function imageMimeForPath(path: string): string | null {
  const mime = IMAGE_MIME[pathExtension(path)];
  return mime === undefined ? null : mime;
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
  /** Document actif de chaque groupe du centre. */
  const activeByGroup = ref<Record<IdeCenterGroup, string | null>>({
    left: null,
    right: null,
  });
  /** Dernier groupe du centre utilisé : il reçoit les ouvertures. */
  const lastGroup = ref<IdeCenterGroup>('left');
  const dirtyStates = new Map<string, boolean>();

  const activeId = computed(() => activeByGroup.value[lastGroup.value]);

  const active = computed(() => documents.value.find((d) => d.id === activeId.value));

  function documentsIn(group: IdeDocumentGroup): ComputedRef<IdeDocument[]> {
    return computed(() => documents.value.filter((d) => d.group === group));
  }

  function activeIdIn(group: IdeCenterGroup): ComputedRef<string | null> {
    return computed(() => activeByGroup.value[group]);
  }

  const targetGroup = computed(() => lastGroup.value);

  /** Le groupe droit n'existe que s'il a un onglet : vidé, il n'a plus
   *  d'actif et n'est plus le dernier groupe utilisé. */
  function cleanupEmptyRightGroup(): void {
    if (documents.value.some((d) => d.group === 'right')) return;
    activeByGroup.value.right = null;
    if (lastGroup.value === 'right') lastGroup.value = 'left';
  }

  /** Position (index dans `documents`) d'une insertion qui place le document
   *  en position `index` dans le groupe d'arrivée (fin si absent), après son
   *  dernier document si le groupe est au bout. */
  function insertionIndex(group: IdeDocumentGroup, index?: number): number {
    const groupDocs = documents.value.filter((d) => d.group === group);
    if (groupDocs.length === 0) return documents.value.length;
    const clamped = Math.max(0, Math.min(index ?? groupDocs.length, groupDocs.length));
    if (clamped === groupDocs.length) {
      return documents.value.indexOf(groupDocs[groupDocs.length - 1]) + 1;
    }
    return documents.value.indexOf(groupDocs[clamped]);
  }

  /** Retire un document (et son état dirty) ; s'il était actif dans son
   *  emplacement, active le voisin du même emplacement (précédent, sinon
   *  suivant). */
  function removeDocument(id: string): void {
    const index = documents.value.findIndex((d) => d.id === id);
    if (index === -1) return;
    const doc = documents.value[index];
    const groupIndex = documents.value
      .slice(0, index)
      .filter((d) => d.group === doc.group).length;
    documents.value.splice(index, 1);
    dirtyStates.delete(id);
    if (doc.group === 'bottom') {
      cleanupEmptyRightGroup();
      return;
    }
    if (activeByGroup.value[doc.group] === id) {
      const groupDocs = documents.value.filter((d) => d.group === doc.group);
      const previous = groupDocs[groupIndex - 1];
      const next = groupDocs[groupIndex];
      activeByGroup.value[doc.group] = previous?.id ?? next?.id ?? null;
    }
    cleanupEmptyRightGroup();
  }

  function activate(id: string): void {
    const doc = documents.value.find((d) => d.id === id);
    if (!doc || doc.group === 'bottom') return;
    activeByGroup.value[doc.group] = id;
    lastGroup.value = doc.group;
  }

  function close(id: string): boolean {
    const document = documents.value.find((d) => d.id === id);
    if (!document) return false;
    if (isDirty(id) && !confirm(document.title)) return false;
    removeDocument(id);
    return true;
  }

  /** Pousse un document dans le dernier groupe du centre et l'y active. */
  function pushInCenter(document: Omit<IdeDocument, 'group'>): void {
    const group = lastGroup.value;
    documents.value.push({ ...document, group });
    activeByGroup.value[group] = document.id;
  }

  function openEditor(path: string): void {
    const id = editorId(path);
    const existing = documents.value.find((d) => d.id === id);
    if (existing) {
      activate(existing.id);
      return;
    }
    pushInCenter({ id, kind: 'editor', path, title: baseName(path) });
  }

  /** Ouvre un chemin depuis un ouvreur de fichier : une image MATRICIELLE
   *  ouvre son aperçu — `preview:<chemin>`, aucun éditeur de texte ; un
   *  `.svg` n'est PAS une image matricielle (`ide.sdd`, Scenario « visualiser
   *  une image », ligne And) : il s'ouvre dans l'éditeur de texte comme tout
   *  fichier, son image s'obtenant par « Ouvrir l'aperçu » (`openPreview`) ;
   *  tout autre fichier ouvre l'éditeur. */
  function openFile(path: string): void {
    if (isImageOrSvgPath(path) && !isSvgPath(path)) {
      openPreview(path);
      return;
    }
    openEditor(path);
  }

  function openDiff(path: string, staged?: boolean): void {
    const id = diffId(path);
    const existing = documents.value.find((d) => d.id === id);
    if (existing) {
      if (staged !== undefined) existing.staged = staged;
      activate(existing.id);
      return;
    }
    const document: Omit<IdeDocument, 'group'> = {
      id,
      kind: 'diff',
      path,
      title: `Diff · ${baseName(path)}`,
    };
    if (staged !== undefined) document.staged = staged;
    pushInCenter(document);
  }

  /** Ouvre (ou active) l'aperçu Markdown d'un chemin dans l'AUTRE groupe du
   *  centre (`ide.sdd`, Scenarios « ouvrir l'aperçu à côté » et « aperçu — le
   *  focus reste à l'éditeur »). */
  function openPreview(path: string): void {
    // Ni bouton ni entrée de menu pour un autre type de fichier : le modèle
    // refuse également (garde unique pour tous les points d'entrée). Ont un
    // aperçu : markdown (`isMarkdownPath`), SVG et images matricielles
    // (`isImageOrSvgPath` — ide.sdd, Scenarios « aperçu depuis l'arborescence »
    // et « visualiser une image ») ; tout autre chemin est refusé.
    if (!isMarkdownPath(path) && !isImageOrSvgPath(path)) return;
    const id = `preview:${path}`;
    const editor = documents.value.find((d) => d.id === editorId(path));
    const editorGroup: IdeCenterGroup | undefined =
      editor !== undefined && editor.group !== 'bottom' ? editor.group : undefined;
    const existing = documents.value.find((d) => d.id === id);
    if (existing) {
      // Un aperçu glissé dans le groupe de l'éditeur repart dans l'autre
      // (Scenario « aperçu — le focus reste à l'éditeur ») — via `moveTo`,
      // donc sans recréer le document (même id, même état dirty).
      if (editorGroup !== undefined && existing.group === editorGroup) {
        moveTo(id, editorGroup === 'left' ? 'right' : 'left');
      }
      // Le focus reste à l'éditeur : c'est LUI qui est activé (visible,
      // curseur, et les ouvertures suivantes vont dans SON groupe) — l'aperçu
      // n'est jamais le document actif. Sans éditeur ouvert sur le chemin,
      // l'onglet aperçu est activé.
      activate(editor !== undefined ? editor.id : existing.id);
      return;
    }
    // L'aperçu s'ouvre dans le groupe opposé à celui de l'éditeur du fichier
    // (Scenario « ouvrir l'aperçu à côté ») ; SANS éditeur ouvert sur ce
    // chemin (entrée « Ouvrir l'aperçu » de l'arborescence, Scenario «
    // aperçu depuis l'arborescence »), il s'ouvre dans le DERNIER groupe
    // utilisé et devient actif — aucun éditeur n'est créé. Le groupe
    // d'arrivée est créé au besoin (le droit n'existe que s'il a un onglet).
    const other: IdeCenterGroup =
      editorGroup !== undefined
        ? editorGroup === 'left'
          ? 'right'
          : 'left'
        : lastGroup.value;
    documents.value.push({
      id,
      kind: 'preview',
      path,
      title: `Aperçu · ${baseName(path)}`,
      group: other,
    });
    activeByGroup.value[other] = id;
    // L'éditeur concerné reste l'actif de SON groupe (même si la demande vient
    // de son menu d'onglet alors qu'un autre document de son groupe était
    // actif) et le dernier groupe utilisé redevient le sien : les ouvertures
    // suivantes vont dans SON groupe (Scenario « aperçu — le focus reste à
    // l'éditeur »).
    if (editorGroup !== undefined && editor !== undefined) activate(editor.id);
  }

  /** Ouvre (ou active) un document de ressource dans un groupe du centre —
   *  identifiant `<kind>:<clé>`, jamais de doublon. */
  function openResource(kind: IdeResourceKind, key: string, title?: string): void {
    const id = `${kind}:${key}`;
    const existing = documents.value.find((d) => d.id === id);
    if (existing) {
      activate(existing.id);
      return;
    }
    pushInCenter({ id, kind, title: title ?? key });
  }

  function openMemory(key: string, title?: string): void {
    openResource('memory', key, title);
  }

  function openArtifact(key: string, title?: string): void {
    openResource('artifact', key, title);
  }

  function openWorkflow(key: string, title?: string): void {
    openResource('workflow', key, title);
  }

  function openRun(key: string, title?: string): void {
    openResource('run', key, title);
  }

  function openHealth(key: string, title?: string): void {
    openResource('health', key, title);
  }

  function openSpecdd(key: string, title?: string): void {
    openResource('specdd', key, title);
  }

  function openTerminal(key: string, title?: string): void {
    const id = `terminal:${key}`;
    if (documents.value.some((d) => d.id === id)) return;
    documents.value.push({ id, kind: 'terminal', title: title ?? key, group: 'bottom' });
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

  function moveTo(id: string, group: IdeDocumentGroup, index?: number): void {
    const fromIndex = documents.value.findIndex((d) => d.id === id);
    if (fromIndex === -1) return;
    const doc = documents.value[fromIndex];
    // Le panneau inférieur est réservé aux terminaux (spec 0.1.1).
    if (group === 'bottom' && doc.kind !== 'terminal') return;
    const from = doc.group;
    const sourceGroupIndex = documents.value
      .slice(0, fromIndex)
      .filter((d) => d.group === from).length;
    documents.value.splice(fromIndex, 1);
    doc.group = group;
    documents.value.splice(insertionIndex(group, index), 0, doc);

    if (from !== group) {
      // Départ d'un groupe du centre : si le document en était l'actif, le
      // voisin du groupe le devient (précédent, sinon suivant).
      if (from !== 'bottom' && activeByGroup.value[from] === id) {
        const groupDocs = documents.value.filter((d) => d.group === from);
        const previous = groupDocs[sourceGroupIndex - 1];
        const next = groupDocs[sourceGroupIndex];
        activeByGroup.value[from] = previous?.id ?? next?.id ?? null;
      }
      // Arrivée dans un groupe du centre : le document y devient actif et le
      // groupe devient le dernier utilisé (les ouvertures l'y rejoignent).
      if (group !== 'bottom') {
        activeByGroup.value[group] = id;
        lastGroup.value = group;
      }
    }
    cleanupEmptyRightGroup();
  }

  function setDirty(id: string, dirty: boolean): void {
    dirtyStates.set(id, dirty);
  }

  function isDirty(id: string): boolean {
    return dirtyStates.get(id) ?? false;
  }

  function setTitle(id: string, title: string): void {
    const document = documents.value.find((d) => d.id === id);
    if (document) document.title = title;
  }

  return {
    documents,
    activeId,
    active,
    documentsIn,
    activeIdIn,
    targetGroup,
    openEditor,
    openFile,
    openDiff,
    openPreview,
    openTerminal,
    openMemory,
    openArtifact,
    openWorkflow,
    openRun,
    openHealth,
    openSpecdd,
    activate,
    close,
    closeOthers,
    closeAll,
    closeByPath,
    moveTo,
    setDirty,
    isDirty,
    setTitle,
  };
}