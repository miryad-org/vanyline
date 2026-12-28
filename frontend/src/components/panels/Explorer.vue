<script setup lang="ts">
import { inject, ref, watch, onMounted, onUnmounted } from 'vue';
import { ElTree } from 'element-plus';
import type { SandboxFsClient } from '../../api/sandboxWs';
import type { Ref } from 'vue';
import ContextMenu, { type ContextMenuEntry } from '../ContextMenu.vue';
import { iconForPath } from './fileIcon';
import { gitClient } from '../../api/gitClient';
import { isMarkdownPath, isSvgPath } from '../ideDocuments';

interface FsNode {
  id: string;        // chemin relatif (unique dans l'arbre)
  label: string;    // nom de l'entrée
  path: string;     // chemin relatif pour les requêtes /ws/fs
  leaf?: boolean;   // true = fichier, false/absent = dossier
  children?: FsNode[];
}

// Fournis par IdeShell (task-05) :
// - 'sandbox-fs' : Ref<SandboxFsClient | null>
// - 'sandbox-name' : string
// - 'open-file' : (path: string) => void
const fsClient = inject<Ref<SandboxFsClient | null>>('sandbox-fs', ref(null) as Ref<SandboxFsClient | null>);
const sandboxName = inject<string>('sandbox-name', '');
const openFile = inject<(path: string) => void>('open-file', () => {});

// Fourni par IdeShell : ferme l'onglet Editor d'un chemin s'il est ouvert.
const closeFile = inject<(path: string) => void>('close-file', () => {});

// Fourni par IdeShell (ide.sdd, Scenario « aperçu depuis l'arborescence ») :
// ouvre SEUL l'aperçu d'un fichier markdown dans un onglet du centre —
// aucun éditeur n'est créé. L'entrée « Ouvrir l'aperçu » du menu contextuel.
const openPreview = inject<(path: string) => void>('open-preview', () => {});

const fsVersion = inject<Ref<number> | null>('fs-version', null);
const notifyFsChange = inject<() => void>('notify-fs-change', () => {});
// Fourni par IdeShell : compteur des états git, incrémenté après un
// enregistrement depuis un éditeur. Son changement relit le statut git SANS
// recharger l'arbre (Scenario « un enregistrement ne referme pas l'arbre »)
// — jamais confondu avec fs-version.
const gitVersion = inject<Ref<number> | null>('git-version', null);

const refreshKey = ref(0);
const errorMessage = ref<string | null>(null);

/** Join un chemin relatif parent + nom d'entrée. La racine est '.', les chemins
 *  produits sont relatifs à sandbox_root (résolus par confine_path côté serveur). */
function joinPath(parent: string, name: string): string {
  const base = parent === '.' ? '' : parent;
  return base ? `${base}/${name}` : name;
}

/** Parent relatif d'un chemin (« a/b/c » → « a/b »), la racine « . » retourne « . ». */
function parentPath(path: string): string {
  const idx = path.lastIndexOf('/');
  return idx === -1 ? '.' : path.slice(0, idx);
}

/** Parse le texte `entries` de l'op `list` (list_directory, depth 1 → plat) :
 *  une ligne = une entrée ; dossiers finissent par '/', fichiers non. On ignore
 *  les lignes marqueurs ("X is empty" pour un dossier vide, "[truncated…") et
 *  l'entrée nommée exactement `.git` (fichier d'un worktree — Scenario
 *  « tri de l'explorateur » ; `.github`, `.gitignore` restent). Les entrées
 *  sont triées : dossiers d'abord puis fichiers, chacun par nom sans tenir
 *  compte de la casse — à tous les niveaux (parseEntries est le point de
 *  passage de chaque chargement). */
function parseEntries(parentPath: string, text: string): FsNode[] {
  const nodes: FsNode[] = [];
  for (const line of text.split('\n')) {
    const trimmed = line.trim();
    if (trimmed === '') continue;
    if (trimmed.endsWith(' is empty') || trimmed.startsWith('[truncated')) continue;
    const isDir = trimmed.endsWith('/');
    const name = isDir ? trimmed.slice(0, -1) : trimmed;
    if (name === '.git') continue;
    nodes.push({
      id: joinPath(parentPath, name),
      label: name,
      path: joinPath(parentPath, name),
      leaf: !isDir,
      children: isDir ? [] : undefined,
    });
  }
  nodes.sort((a, b) => {
    // Dossiers d'abord, puis fichiers ; à l'intérieur de chaque groupe,
    // tri par nom sans tenir compte de la casse.
    if (a.leaf !== b.leaf) return a.leaf ? 1 : -1;
    return a.label.toLowerCase().localeCompare(b.label.toLowerCase());
  });
  return nodes;
}

/** load el-tree : une requête `list` par dossier déplié. L'arbre est `lazy`
 *  et sans prop `data` : element-plus appelle `load` d'abord pour sa racine
 *  invisible (`node.level === 0`, `node.data` = le tableau vide par défaut de
 *  la prop `data`, element-plus TreeStore.initialize) — ce niveau 0 liste la
 *  racine du dépôt ('.'), dont les entrées deviennent le premier niveau
 *  visible : AUCUN nœud racine nommé d'après la sandbox. Les chemins restent
 *  relatifs (joinPath gère '.'), résolus par confine_path côté serveur. */
async function loadNode(
  node: { data: unknown; level: number },
  resolve: (data: FsNode[]) => void,
  reject: (e: Error) => void,
): Promise<void> {
  const path = node.level === 0 ? '.' : (node.data as FsNode).path;
  const fs = fsClient.value;
  if (!fs) {
    reject(new Error('fs client not ready'));
    return;
  }
  try {
    const resp = await fs.request<{ ok: boolean; entries: string }>('list', {
      path,
    });
    resolve(parseEntries(path, resp.entries));
  } catch (e) {
    reject(e instanceof Error ? e : new Error(String(e)));
  }
}

function onNodeClick(data: FsNode) {
  if (data.leaf) openFile(data.path);
}

/** Entrées du menu contextuel selon le type de nœud :
 *  - racine ('.') : Nouveau fichier, Nouveau dossier ;
 *  - dossier (non racine) : Nouveau fichier, Nouveau dossier, Copier les chemins,
 *    Renommer, Supprimer ;
 *  - fichier : Copier les chemins, Renommer, Supprimer — un fichier
 *    `.md`/`.markdown`/`.svg` porte en plus « Ouvrir l'aperçu » (Scenario
 *    « entrée d'aperçu des fichiers Markdown », Explorer.sdd). */
function entriesForNode(node: FsNode): ContextMenuEntry[] {
  const entries: ContextMenuEntry[] = [];
  if (!node.leaf) {
    entries.push({ label: 'Nouveau fichier', action: () => createFile(node.path) });
    entries.push({ label: 'Nouveau dossier', action: () => createDir(node.path) });
  }
  if (node.path !== '.') {
    entries.push({ sep: true });
    entries.push({ label: 'Copier le chemin relatif', action: () => copyRelativePath(node) });
    entries.push({ label: 'Copier le chemin absolu', action: () => copyAbsolutePath(node) });
    entries.push({ sep: true });
    // Scenario « entrée d'aperçu des fichiers Markdown » (Explorer.sdd) :
    // un fichier `.md`/`.markdown` ou `.svg` a cette entrée — l'action
    // injectée `open-preview` (IdeShell) ouvre SEUL l'aperçu du fichier dans
    // un onglet du centre, sans créer d'éditeur (ide.sdd, Scenario « aperçu
    // depuis l'arborescence »). Une image matricielle n'en a pas : le clic
    // la montre déjà (l'ouvreur `open-file` route vers l'aperçu, ide.sdd,
    // Scenario « visualiser une image »).
    if (node.leaf && (isMarkdownPath(node.path) || isSvgPath(node.path))) {
      entries.push({
        label: "Ouvrir l'aperçu",
        action: () => openPreview(node.path),
      });
    }
    entries.push({ label: 'Renommer', action: () => renameNode(node) });
    entries.push({ label: 'Supprimer', action: () => deleteNode(node) });
  }
  return entries;
}

/** État git par chemin relatif — indexé par chemin, alimenté par
 *  `GET /git/status` (relayé par l'app). Vide si la sandbox n'est pas un repo
 *  ou si le statut échoue (mode dégradé sans badge). */
const fileStates = ref<Map<string, string>>(new Map());

/** Refetch du statut git. Échec (pas de repo, erreur réseau) → Map vide,
 *  jamais bloquant. Compteur de génération : si une lecture plus récente a
 *  été engagée entre-temps, la réponse (ou l'échec) périmée est ignorée —
 *  Scenario « statut git périmé ignoré » (Explorer.sdd). */
let statusGeneration = 0;
async function refreshStatus(): Promise<void> {
  if (!sandboxName) return;
  const generation = ++statusGeneration;
  try {
    const s = await gitClient.status(sandboxName);
    if (generation !== statusGeneration) return;
    const map = new Map<string, string>();
    for (const f of s.files) map.set(f.path, f.state);
    fileStates.value = map;
  } catch {
    if (generation !== statusGeneration) return;
    fileStates.value = new Map();
  }
}

function refresh(): void {
  refreshKey.value += 1;
  void refreshStatus();
}

if (fsVersion) {
  watch(fsVersion, () => refresh());
}
// Enregistrement depuis un éditeur : les états git sont relus, l'arbre
// JAMAIS rechargé (Scenario « un enregistrement ne referme pas l'arbre »).
if (gitVersion) {
  watch(gitVersion, () => { void refreshStatus(); });
}

function setError(message: string): void { errorMessage.value = message; }

/** État git d'un chemin, ou undefined. */
function stateOf(path: string): string | undefined {
  return fileStates.value.get(path);
}

/** Couleur de jeton d'un état git : les changements suivis (modifié,
 *  supprimé, renommé) en `--warn`, les nouveautés (non suivi, ajouté) en
 *  `--ok`, le conflit en `--err` — Scenario « couleurs d'état git », Must
 *  « Couleurs EXCLUSIVEMENT par les jetons de theme.css ». */
type GitColor = 'warn' | 'ok' | 'err';

/** Lettre, titre français et couleur de chaque état du serveur
 *  (`gitClient.FileState`). */
const FILE_STATE_GIT: Record<string, { letter: string; title: string; color: GitColor }> = {
  modified: { letter: 'M', title: 'Modifié', color: 'warn' },
  untracked: { letter: 'U', title: 'Non suivi', color: 'ok' },
  conflicted: { letter: 'C', title: 'Conflit', color: 'err' },
  added: { letter: 'A', title: 'Ajouté', color: 'ok' },
  renamed: { letter: 'R', title: 'Renommé', color: 'ok' },
  deleted: { letter: 'D', title: 'Supprimé', color: 'warn' },
};

/** Visuel git d'une entrée : classe de couleur (jeton), lettre du fichier et
 *  titre français — tout absent pour une entrée propre ou inconnue. Un
 *  dossier agrège ses fichiers à toute profondeur, SANS lettre : conflit,
 *  sinon changement suivi (modifié, supprimé, renommé), sinon nouveauté
 *  (non suivi, ajouté) — Scenario « couleurs d'état git ». */
function visualOf(
  path: string,
  leaf: boolean,
): { colorClass: string; letter: string | null; title: string | null } {
  if (leaf) {
    const v = FILE_STATE_GIT[stateOf(path) ?? ''];
    if (v === undefined) return { colorClass: '', letter: null, title: null };
    return { colorClass: `git-${v.color}`, letter: v.letter, title: v.title };
  }
  const prefix = `${path}/`;
  // 0 = nouveauté, 1 = changement suivi, 2 = conflit : le plus grave l'emporte.
  let rank = -1;
  for (const [p, s] of fileStates.value) {
    if (!p.startsWith(prefix)) continue;
    if (s === 'conflicted') rank = 2;
    else if (s === 'modified' || s === 'deleted' || s === 'renamed') { if (rank < 1) rank = 1; }
    else if (s === 'untracked' || s === 'added') { if (rank < 0) rank = 0; }
  }
  if (rank < 0) return { colorClass: '', letter: null, title: null };
  const color: GitColor = rank === 2 ? 'err' : rank === 1 ? 'warn' : 'ok';
  return { colorClass: `git-${color}`, letter: null, title: null };
}

/** Classe de couleur git du nom d'une entrée (Scenario « couleurs d'état
 *  git »), ou '' pour une entrée propre. */
function stateColorClass(node: FsNode): string {
  return visualOf(node.path, !!node.leaf).colorClass;
}

/** Lettre de l'état git d'un fichier (M/U/C/A/R/D), ou null — les dossiers
 *  n'en portent pas. */
function stateLetter(node: FsNode): string | null {
  return visualOf(node.path, !!node.leaf).letter;
}

/** L'état git en français (title/aria-label de la lettre), ou null. */
function stateTitle(node: FsNode): string | null {
  return visualOf(node.path, !!node.leaf).title;
}

// Relevances du statut git : au montage, puis toutes les 5 s tant que le
// document est visible (une commande de terminal change l'état sans
// prévenir) — paragraphe « État git ». L'intervalle est retiré au démontage.
const STATUS_POLL_MS = 5000;
let statusPoll: ReturnType<typeof setInterval> | undefined;

onMounted(() => {
  void refreshStatus();
  statusPoll = setInterval(() => {
    if (document.visibilityState === 'visible') void refreshStatus();
  }, STATUS_POLL_MS);
});

onUnmounted(() => {
  if (statusPoll !== undefined) clearInterval(statusPoll);
  statusPoll = undefined;
});

function createFile(dirPath: string): void {
  const name = window.prompt('Nom du fichier');
  if (!name) return;
  const fs = fsClient.value;
  if (!fs) return;
  fs.request<{ ok: boolean }>('write', { path: joinPath(dirPath, name), content: '' })
    .then(() => { errorMessage.value = null; fsVersion ? notifyFsChange() : refresh(); })
    .catch((e: unknown) => setError(`Création impossible : ${msg(e)}`));
}

function createDir(dirPath: string): void {
  const name = window.prompt('Nom du dossier');
  if (!name) return;
  const fs = fsClient.value;
  if (!fs) return;
  fs.request<{ ok: boolean }>('mkdir', { path: joinPath(dirPath, name) })
    .then(() => { errorMessage.value = null; fsVersion ? notifyFsChange() : refresh(); })
    .catch((e: unknown) => setError(`Création impossible : ${msg(e)}`));
}

function renameNode(node: FsNode): void {
  const name = window.prompt('Nouveau nom', node.label);
  if (!name || name === node.label) return;
  const fs = fsClient.value;
  if (!fs) return;
  const to = joinPath(parentPath(node.path), name);
  fs.request<{ ok: boolean }>('rename', { path: node.path, to })
    .then(() => {
      errorMessage.value = null;
      if (node.leaf) closeFile(node.path);
      if (fsVersion) notifyFsChange(); else refresh();
    })
    .catch((e: unknown) => setError(`Renommage impossible : ${msg(e)}`));
}

function deleteNode(node: FsNode): void {
  if (!window.confirm(`Supprimer « ${node.label} » ? Cette action est irréversible.`)) return;
  const fs = fsClient.value;
  if (!fs) return;
  fs.request<{ ok: boolean; error?: string }>('delete', { path: node.path })
    .then((resp) => {
      if (resp.ok) {
        errorMessage.value = null;
        if (node.leaf) closeFile(node.path);
        if (fsVersion) notifyFsChange(); else refresh();
      } else {
        setError(`Suppression impossible : ${resp.error ?? 'inconnue'}`);
      }
    })
    .catch((e: unknown) => setError(`Suppression impossible : ${msg(e)}`));
}

function msg(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

// Racine absolue du sandbox (op `root`) — invariante pour la durée de la
// session, récupérée une seule fois et mise en cache.
let sandboxRootPromise: Promise<string | null> | undefined;
function fetchSandboxRoot(): Promise<string | null> {
  const fs = fsClient.value;
  if (!fs) return Promise.resolve(null);
  if (!sandboxRootPromise) {
    sandboxRootPromise = fs
      .request<{ ok: boolean; root: string }>('root', {})
      .then((resp) => resp.root)
      .catch((e: unknown) => {
        setError(`Chemin absolu indisponible : ${msg(e)}`);
        sandboxRootPromise = undefined;
        return null;
      });
  }
  return sandboxRootPromise;
}

function writeClipboard(text: string): void {
  if (!navigator.clipboard) { setError('Presse-papiers indisponible'); return; }
  navigator.clipboard.writeText(text)
    .then(() => { errorMessage.value = null; })
    .catch((e: unknown) => setError(`Copie impossible : ${msg(e)}`));
}

function copyRelativePath(node: FsNode): void {
  writeClipboard(node.path);
}

function copyAbsolutePath(node: FsNode): void {
  fetchSandboxRoot().then((root) => {
    if (root) writeClipboard(`${root}/${node.path}`);
  });
}

// Exposition des fonctions internes pour les tests unitaires
defineExpose({
  parseEntries, loadNode, onNodeClick, entriesForNode, createFile, createDir,
  renameNode, deleteNode, refresh, parentPath, copyRelativePath, copyAbsolutePath,
  refreshStatus, stateOf, fileStates, visualOf,
});
</script>

<template>
  <!-- Le menu contextuel de la zone vide (fond du panneau, sous les entrées)
       est le SEUL accès à la création à la racine du dépôt : la racine n'est
       plus un nœud de l'arbre. Le trigger enveloppe tout `.explorer`, zone
       vide comprise. Les menus des nœuds gardent la priorité : reka-ui ouvre
       le trigger le plus proche du pointeur et pose `preventDefault`, que le
       trigger de la zone voit en remontée (event.defaultPrevented). -->
  <ContextMenu :entries="entriesForNode({ id: '.', label: '', path: '.', leaf: false })">
    <div class="explorer">
      <div v-if="!fsClient" class="empty">Connexion à la sandbox…</div>
      <div v-if="errorMessage" class="explorer-error" role="alert">{{ errorMessage }}</div>
      <el-tree
        v-else
        :key="refreshKey + '-' + (fsClient ? 'ready' : 'pending')"
        node-key="id"
        lazy
        :load="loadNode"
        :props="{ label: 'label', isLeaf: 'leaf', children: 'children' }"
        :indent="9"
        highlight-current
        @node-click="onNodeClick"
      >
        <template #default="{ data: node }">
          <ContextMenu :entries="entriesForNode(node)">
            <span class="label">
              <!-- Un dossier porte SA FLÈCHE de dépliage à la place d'une
                   icône (rendue par element-plus) ; seul un fichier a une
                   icône de type. L'état git colore le nom (classe de jeton
                   --warn/--ok/--err) ; un fichier porte en plus la lettre de
                   son état, avec l'état en français en title/aria-label. Un
                   dossier contenant un changement, à toute profondeur, est
                   coloré, sans lettre. -->
              <component v-if="node.leaf" :is="iconForPath(node.path)" class="file-icon" />
              <span class="label-text" :class="stateColorClass(node)">{{ node.label }}</span>
              <span
                v-if="stateLetter(node)"
                class="git-letter"
                :class="stateColorClass(node)"
                :title="stateTitle(node) ?? ''"
                :aria-label="stateTitle(node) ?? ''"
              >{{ stateLetter(node) }}</span>
            </span>
          </ContextMenu>
        </template>
      </el-tree>
    </div>
  </ContextMenu>
</template>

<style scoped>
.explorer {
  height: 100%;
  /* La zone vide sous les entrées appartient au conteneur (et au trigger du
     ContextMenu de la racine qui l'enveloppe) : l'arbre, lui, garde sa
     hauteur de contenu et ne couvre pas toute la zone. */
  min-height: 100%;
  overflow-y: auto;
  background: var(--surface);
  padding: 6px 0 6px 8px;
}
.explorer-error {
  padding: 6px 12px;
  margin: 0 8px 4px;
  background: color-mix(in srgb, var(--err) 20%, transparent);
  color: var(--err);
  font-size: 12px;
  border-radius: 6px;
}
.label {
  /* Le preflight Tailwind (chargé globalement depuis chat-app-fonctionnel)
     force `svg { display: block }` — sans ce inline-flex explicite,
     .file-icon repasse en display:block hérité et se place au-dessus du
     texte au lieu d'être aligné à gauche.
     gap: 0 — l'icône du fichier occupe à elle seule la colonne de la
     flèche (16 px, cf. .file-icon) : tout écart ici décalerait le nom du
     fichier par rapport à celui du dossier (Scenario « flèches et icônes
     dans la même colonne »). */
  display: inline-flex;
  align-items: center;
  gap: 0;
  min-width: 0;
  max-width: 100%;
}
.label-text {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  min-width: 0;
}
.file-icon {
  display: inline-block;
  flex-shrink: 0;
  /* Même colonne que la flèche de dépliage (16 px) : la flèche du dossier
     et l'icône du fichier occupent la même colonne, les deux noms
     commencent à la même abscisse. Le padding-right garde l'ancienne
     respiration visuelle entre l'icône (13 px) et le nom. */
  box-sizing: border-box;
  width: 16px;
  height: 16px;
  padding-right: 3px;
  color: var(--muted);
}
/* Couleurs d'état git — UNIQUEMENT les jetons de theme.css (Must). La
   classe est posée sur le nom ET sur la lettre du fichier ; un dossier
   coloré n'a pas de lettre. */
.git-warn {
  color: var(--warn);
}
.git-ok {
  color: var(--ok);
}
.git-err {
  color: var(--err);
}
.git-letter {
  flex-shrink: 0;
  margin-left: 6px;
  font-size: 9px;
  font-weight: 600;
  letter-spacing: 0.3px;
}

.explorer :deep(.el-tree) {
  --el-tree-node-content-height: 22px;
  --el-tree-node-hover-bg-color: var(--surface-2);
  --el-tree-text-color: var(--muted);
  --el-tree-expand-icon-color: var(--muted);
  background: transparent;
  font-size: 12.5px;
}
.explorer :deep(.el-tree-node__content) {
  padding-right: 10px;
  border-radius: 3px;
}
/* La flèche de dépliage d'un dossier occupe 16 px (padding nul) — c'est
   cette colonne que l'icône du fichier vient occuper (cf. .file-icon),
   pour que les noms d'un même niveau restent alignés. Un fichier ne
   réserve PAS de place vide de flèche : la flèche `.is-leaf` rendue en
   invisible par element-plus devant les fichiers est masquée — c'est elle
   qui décalait l'icône (Scenario « flèches et icônes dans la même
   colonne »). */
.explorer :deep(.el-tree-node__expand-icon) {
  width: 16px;
  padding: 0;
  transition: transform 80ms;
}
.explorer :deep(.el-tree-node__expand-icon.is-leaf) {
  display: none;
}
.explorer :deep(.el-tree-node__expand-icon svg) {
  width: 9px;
  height: 9px;
}
/* Dépliage/repliage rapides : la transition de hauteur des enfants est posée
   en style inline par le JS d'element-plus (ElCollapseTransition) — d'où le
   !important ; rotation de la flèche au même tempo. */
.explorer :deep(.el-tree-node__children) {
  transition-duration: 80ms !important;
}
/* Mouvement réduit demandé par l'utilisateur : on supprime les transitions. */
@media (prefers-reduced-motion: reduce) {
  .explorer :deep(.el-tree-node__children),
  .explorer :deep(.el-tree-node__expand-icon) {
    transition: none !important;
  }
}
.explorer :deep(.el-tree--highlight-current .el-tree-node.is-current > .el-tree-node__content) {
  background: var(--border);
}
.explorer :deep(.el-tree--highlight-current .el-tree-node.is-current > .el-tree-node__content .label) {
  color: var(--text);
}
</style>
