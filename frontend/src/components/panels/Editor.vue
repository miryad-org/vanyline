<script setup lang="ts">
import { onMounted, onBeforeUnmount, useTemplateRef, inject, ref, computed, watch, nextTick } from 'vue';
import { EditorView, basicSetup } from 'codemirror';
import { keymap } from '@codemirror/view';
import { EditorState, StateEffect } from '@codemirror/state';
import type { LSPClient } from '@codemirror/lsp-client';
import { jumpToDefinition } from '@codemirror/lsp-client';
import { renameSymbolFromView } from '../../api/lspRename';
import { editorTheme } from './editorTheme';
import { search, openSearchPanel } from '@codemirror/search';
import { languageExtensionForPath, lspToolchainForPath } from './editorLanguage';
import { autosaveExtension, applyDiskReload, registerEditorSync } from './editorAutosave';
import { registerIdeActions } from '../../composables/useIdeSession';
import type { Ref } from 'vue';
import type { AttachmentsRegistry } from '@vanyline/ui';
import type { SandboxFsClient } from '../../api/sandboxWs';
import type { PreviewTextSource } from './MarkdownPreview.vue';
import ContextMenu, { type ContextMenuEntry } from '../ContextMenu.vue';

// Un panel Editor par fichier ouvert (ideDocuments.ts) : le chemin est
// fixe pour la durée de vie de cette instance — une lecture au setup suffit,
// le composant n'est jamais réutilisé pour un autre chemin. `active` indique
// que l'onglet est visible : seul l'éditeur actif réclame les actions de menu
// (saveActiveFile, recherche) — cf. ide.sdd « Contrat des panneaux de
// document ». `line` (optionnelle, « Ouvrir à une position » d'ide.sdd) est
// une commande à usage unique : IdeShell la retire après transmission. Plus
// aucune API de docking (refonte du 2026-12-19).
const props = defineProps<{
  path: string;
  active: boolean;
  line?: number;
  /** Jeton de demande de focus DOM (ide.sdd, Scenario « aperçu — le focus
   *  reste à l'éditeur ») : les points d'entrée de l'aperçu (bouton
   *  « Aperçu », menu d'onglet, arborescence) détournent le focus — IdeShell
   *  l'incrémente pour l'éditeur visé, qui rend alors le focus à CodeMirror.
   *  Commande à usage unique comme `line` : la valeur initiale (0) ne fait
   *  rien, seul un CHANGEMENT rend le focus (un éditeur rouvert avec un jeton
   *  déjà positif ne vole pas le focus). */
  focusToken?: number;
}>();
const filePath = props.path;

// `dirty` : une écriture autosave est en attente (marque de modification de
// l'onglet — ide.sdd, ideDocuments.setDirty).
const emit = defineEmits<{ dirty: [boolean] }>();

// Fourni par IdeShell (task-05) : 'sandbox-fs' : Ref<SandboxFsClient | null>
const fsClient = inject<Ref<SandboxFsClient | null>>('sandbox-fs', ref(null) as Ref<SandboxFsClient | null>);

// Fourni par IdeShell : get-or-create d'un client LSP par toolchain pour cette sandbox.
// `path` sert à dériver le rootUri (cf. dirRootUri) — n'a d'effet qu'à la création du
// client pour ce toolchain (session partagée, cf. api/lsp.ts). Défaut
// `async () => null` (tests / IDE sans provider) → mode dégradé.
const getLspClient = inject<(toolchain: string, path: string) => Promise<LSPClient | null>>(
  'get-lsp-client',
  async () => null,
);

const notifyFsChange = inject<() => void>('notify-fs-change', () => {});
// Enregistrement automatique : seul le statut git de l'explorateur est relu
// (git-version), jamais l'arbre (fs-version) — Explorer.sdd, Scenario « un
// enregistrement ne referme pas l'arbre ».
const notifyGitChange = inject<() => void>('notify-git-change', () => {});

// Texte vivant de l'aperçu Markdown (ide.sdd, Scenario « l'aperçu suit la
// frappe ») : registre fourni par IdeShell, tenu à jour par chaque éditeur
// ouvert. `null` hors IdeShell (tests) : l'éditeur fonctionne normalement,
// l'aperçu lit alors le fichier dans la sandbox.
const previewText = inject<PreviewTextSource | null>('preview-text', null);

// Registre des pièces jointes de l'IDE (ide.sdd, Scenario « envoyer la
// sélection à l'assistant ») : fourni par IdeShell, la sélection y devient une
// pièce « sélection » d'origine `<chemin>:<lignes>`. `open-assistant` ouvre la
// colonne masquée. Les deux sont absents hors IdeShell (tests) : l'entrée de
// menu est alors inactive (rien n'est attaché, aucune colonne à ouvrir).
const ideAttachments = inject<AttachmentsRegistry | null>('ide-attachments', null);
const openAssistant = inject<(() => void) | null>('open-assistant', null);

/** Publie le document courant dans le registre du texte vivant — appelé après
 *  chaque chargement (setState) et à chaque changement (extension
 *  `previewSync`). Sans registre fourni : aucun effet. */
function publishPreviewText(): void {
  if (previewText === null || view === undefined) return;
  previewText.publish(filePath, view.state.doc.toString());
}

// Publication à CHAQUE changement de document (ide.sdd, Scenario « l'aperçu
// suit la frappe ») — avant même l'enregistrement automatique. La reconfigure
// LSP spreadera cette liste dans une config complète : CM6 dédupplique par
// identité (cf. commentaire de `baseExtensions`).
const previewSync = EditorView.updateListener.of((update) => {
  if (update.docChanged) publishPreviewText();
});

const denseTheme = EditorView.theme({
  '&': { height: '100%', fontSize: '12.5px' },
  '.cm-content': {
    fontFamily: 'ui-monospace, "SFMono-Regular", Menlo, Consolas, monospace',
    padding: '8px 0',
  },
  '.cm-gutters': {
    fontFamily: 'ui-monospace, "SFMono-Regular", Menlo, Consolas, monospace',
    border: 'none',
  },
  '.cm-scroller': { overflow: 'auto' },
});

// La sélection non vide conditionne l'entrée « Envoyer à l'assistant » du menu
// contextuel (ide.sdd, Scenario « envoyer la sélection à l'assistant » : « sans
// sélection, l'entrée est absente du menu »). CodeMirror ne pousse rien à Vue :
// un updateListener maintient ce ref à chaque transaction qui touche la
// sélection ou le document.
const hasSelection = ref(false);
const selectionWatcher = EditorView.updateListener.of((update) => {
  if (update.selectionSet || update.docChanged) {
    const { from, to } = update.state.selection.main;
    hasSelection.value = from !== to;
  }
});

const hostRef = useTemplateRef<HTMLDivElement>('host');
let view: EditorView | undefined;

// --- Ouvrir à une position (ide.sdd, paragraphe « Ouvrir à une position ») ------
// La prop `line` (paramètre `line` de la route de l'IDE, validée par IdeShell :
// entier ≥ 1) place le curseur au début de la ligne et le fait défiler au
// centre — une fois le contenu chargé (il arrive après le montage : `fsClient`
// se résout sur le WebSocket). Commande à usage unique : latchée à réception,
// consommée au chargement ; une valeur invalide (garde défensive — la route
// valide déjà) ne déplace pas le curseur.
let pendingLine: number | undefined;

/** Latche la position demandée et l'applique dès que la vue porte le contenu. */
function latchRevealLine(line: number | undefined): void {
  if (line === undefined) return;
  if (!Number.isInteger(line) || line < 1) return;
  pendingLine = line;
  revealPendingLine();
}

/** Place le curseur au début de la ligne `n` — bornée à la dernière si elle
 *  dépasse la fin — et la fait défiler au centre. Consomme la position
 *  latchée. */
function revealPendingLine(): void {
  if (pendingLine === undefined || !view) return;
  const target = Math.min(pendingLine, view.state.doc.lines);
  const pos = view.state.doc.line(target).from;
  pendingLine = undefined;
  view.dispatch({
    selection: { anchor: pos },
    effects: EditorView.scrollIntoView(pos, { y: 'center', x: 'nearest' }),
  });
}

// Créé au setup (l'immédiat couvre la prop présente à la création) : arrêté
// automatiquement au démontage.
watch(() => props.line, latchRevealLine, { immediate: true });

// Demande de focus DOM (ide.sdd, Scenario « aperçu — le focus reste à
// l'éditeur ») : un jeton incrémenté par IdeShell après une demande d'aperçu
// (bouton « Aperçu », menu d'onglet, arborescence) rend le focus à
// CodeMirror — le curseur y est. SANS `immediate` : la valeur au montage
// n'est jamais une demande (un éditeur rouvert avec un jeton persistant ne
// vole pas le focus). `nextTick` : IdeShell vient de rendre l'onglet visible
// dans le même cycle — le focus d'un élément masqué échoue silencieusement.
watch(
  () => props.focusToken,
  () => {
    if ((props.focusToken ?? 0) <= 0) return;
    void nextTick(() => view?.focus());
  },
);

// Autosave par onglet (tâche 07a) : la valeur retournée est une extension
// valide, utilisable telle quelle dans la config, portant le `flush` de CETTE
// instance (save(), démontage, defineExpose) — cf. EditorAutosave.
const autosave = autosaveExtension({
  path: filePath,
  getClient: () => fsClient.value,
  onWriteSuccess: () => notifyGitChange(),
  onWriteError: (m) => showStatus(`Échec de l'enregistrement automatique : ${m}`),
  onPendingChange: (pending) => emit('dirty', pending),
});
let unregisterEditorSync: (() => void) | undefined;

/** Extensions communes à tout fichier — le langage (dépendant du chemin
 *  ouvert) est ajouté séparément par `loadFile`, cf. `editorLanguage.ts`.
 *  Le thème (`editorTheme.ts`, ide.sdd « éditeur fondu dans le thème ») se fond
 *  dans le centre de l'IDE : aucune couleur propre ici.
 *  La reconfigure LSP spreade cette liste dans une config COMPLÈTE
 *  (`StateEffect.reconfigure` remplace tout, il ne fusionne pas) : autosave
 *  n'y est donc jamais déclaré deux fois — et même Spread dupliqué, CM6
 *  dédupplique les extensions par identité (vérifié en test). */
const baseExtensions = [basicSetup, editorTheme, denseTheme, saveKeymap(), search({ top: true }), autosave, previewSync, selectionWatcher];

// Visible le temps d'informer l'utilisateur — un échec de save/read silencieux
// laisserait croire que l'édition est enregistrée alors qu'elle ne l'est pas.
const statusMessage = ref<string | null>(null);
let statusTimer: ReturnType<typeof setTimeout> | undefined;
function showStatus(message: string) {
  statusMessage.value = message;
  clearTimeout(statusTimer);
  statusTimer = setTimeout(() => {
    statusMessage.value = null;
  }, 4000);
}

/** Ctrl+S / Cmd+S : écrit le document courant sur la sandbox (op write, contenu brut). */
function save() {
  const path = filePath;
  if (!view || !path || !fsClient.value) return;
  // Flush d'abord : si l'autosave avait une écriture en attente, il part avec
  // le contenu courant — exactement ce que Ctrl+S doit faire. Émettre un
  // second write derrière la doublerait (assertion sur le NBRE d'appels en
  // test). Pas d'attente en cours → save manuel classique.
  if (autosave.flush()) return;
  const content = view.state.doc.toString();
  fsClient.value
    .request<{ ok: boolean }>('write', { path, content })
    .then(() => notifyFsChange())
    .catch((e: unknown) => {
      showStatus(`Échec de l'enregistrement : ${e instanceof Error ? e.message : String(e)}`);
    });
}

/** Le clic droit ne déplace pas nativement le curseur CodeMirror — sans ça, les
 *  actions du menu contextuel qui dépendent de la sélection (Aller à la définition,
 *  Renommer) opèrent sur la position du dernier clic *gauche*, pas sur l'endroit
 *  cliqué. Repositionne la sélection au point cliqué avant que le menu ne s'ouvre
 *  (le listener natif tourne avant celui de reka-ui, posé sur un ancêtre). Une
 *  sélection NON VIDE contenant le point cliqué est CONSERVÉE (ide.sdd,
 *  Scenario « envoyer la sélection à l'assistant ») : sinon le clic droit qui
 *  l'a faite la replierait et les actions qui la lisent (« Envoyer à
 *  l'assistant ») ne la verraient plus. */
function onEditorContextMenu(event: MouseEvent): void {
  if (!view) return;
  const pos = view.posAtCoords({ x: event.clientX, y: event.clientY });
  if (pos === null) return;
  const { from, to } = view.state.selection.main;
  if (from !== to && pos >= from && pos <= to) return;
  view.dispatch({ selection: { anchor: pos } });
}

/** Ctrl/Cmd+clic → aller à la définition. `@codemirror/lsp-client` ne fournit pas
 *  ce geste par défaut (juste F12/menu contextuel) — ajouté en plus, F12 reste
 *  valide. Repositionne la sélection au point cliqué (même besoin que le clic
 *  droit ci-dessus) avant d'appeler `jumpToDefinition`. */
function onEditorMousedown(event: MouseEvent): void {
  if (!view || !(event.ctrlKey || event.metaKey)) return;
  const pos = view.posAtCoords({ x: event.clientX, y: event.clientY });
  if (pos === null) return;
  event.preventDefault();
  view.dispatch({ selection: { anchor: pos } });
  jumpToDefinition(view);
}

// Le menu suit la sélection : « Envoyer à l'assistant » (et son séparateur)
// n'existent que si une sélection non vide est posée (ide.sdd, Scenario «
// envoyer la sélection à l'assistant » : « sans sélection, l'entrée est absente
// du menu »).
const editorEntries = computed<ContextMenuEntry[]>(() => {
  const entries: ContextMenuEntry[] = [
    { label: 'Couper', shortcut: '⌘X', action: cutSelection },
    { label: 'Copier', shortcut: '⌘C', action: copySelection },
    { label: 'Coller', shortcut: '⌘V', action: pasteClipboard },
    { sep: true },
    {
      label: 'Aller à la définition',
      shortcut: 'F12',
      action: () => {
        if (view) jumpToDefinition(view);
      },
    },
    {
      label: 'Renommer le symbole',
      shortcut: 'F2',
      action: () => {
        if (view && fsClient.value) {
          void renameSymbolFromView(view, fsClient.value).then((msg) => {
            if (msg) showStatus(msg);
            if (msg && msg.includes('sur disque')) notifyFsChange();
          });
        }
      },
    },
  ];
  if (hasSelection.value) {
    entries.push({ sep: true });
    entries.push({
      label: 'Envoyer à l\'assistant',
      action: sendSelectionToAssistant,
    });
  }
  entries.push({ sep: true });
  entries.push({ label: 'Copier le chemin du fichier', action: copyFilePath });
  return entries;
});

/** « Envoyer à l'assistant » (ide.sdd, Scenario « envoyer la sélection à
 *  l'assistant ») : la sélection devient une pièce jointe « sélection »
 *  d'origine `<chemin>:<lignes>` (1-based) dans le registre de la coquille, et
 *  la colonne d'assistant s'ouvre si elle est masquée. Rien n'est envoyé à la
 *  composition — la pièce attend le prochain message. Sans sélection (ou hors
 *  IdeShell, pas de registre) : entrée absente du menu, aucun effet. */
function sendSelectionToAssistant(): void {
  if (!view || ideAttachments === null) return;
  const { from, to } = view.state.selection.main;
  if (from === to) return;
  const startLine = view.state.doc.lineAt(from).number;
  // Une sélection finissant au DÉBUT d'une ligne ne compte PAS cette ligne
  // (ide.sdd, Scenario « sélection de lignes entières ») : la fin de
  // sélection tombe alors sur le saut de ligne précédent — la dernière ligne
  // entièrement sélectionnée est celle de `to - 1`.
  const endPos = view.state.doc.lineAt(to).from === to ? to - 1 : to;
  const endLine = view.state.doc.lineAt(endPos).number;
  ideAttachments.attach({
    kind: 'sélection',
    label: `Sélection de ${filePath} (lignes ${startLine}-${endLine})`,
    source: `${filePath}:${startLine}-${endLine}`,
    text: view.state.sliceDoc(from, to),
  });
  openAssistant?.();
}

function copySelection(): void {
  if (!view) return;
  const { from, to } = view.state.selection.main;
  if (from === to) return;
  if (!navigator.clipboard) { showStatus('Presse-papiers indisponible'); return; }
  void navigator.clipboard.writeText(view.state.sliceDoc(from, to))
    .catch((e: unknown) => showStatus(`Copie impossible : ${msg(e)}`));
}

function cutSelection(): void {
  if (!view) return;
  const { from, to } = view.state.selection.main;
  if (from === to) return;
  if (!navigator.clipboard) { showStatus('Presse-papiers indisponible'); return; }
  const text = view.state.sliceDoc(from, to);
  void navigator.clipboard.writeText(text)
    .then(() => { view?.dispatch({ changes: { from, to, insert: '' } }); })
    .catch((e: unknown) => showStatus(`Coupe impossible : ${msg(e)}`));
}

function pasteClipboard(): void {
  if (!view) return;
  if (!navigator.clipboard) { showStatus('Presse-papiers indisponible'); return; }
  const { from, to } = view.state.selection.main;
  void navigator.clipboard.readText()
    .then((text) => { view?.dispatch({ changes: { from, to, insert: text } }); })
    .catch((e: unknown) => showStatus(`Collage impossible : ${msg(e)}`));
}

function copyFilePath(): void {
  if (!navigator.clipboard) { showStatus('Presse-papiers indisponible'); return; }
  void navigator.clipboard.writeText(filePath)
    .catch((e: unknown) => showStatus(`Copie impossible : ${msg(e)}`));
}

function msg(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

/** Exposé pour les tests (fallback si keydown jsdom est fragile). */
defineExpose({
  save,
  copySelection,
  cutSelection,
  pasteClipboard,
  copyFilePath,
  flushAutosave: () => {
    autosave.flush();
  },
  getView: () => view,
});

function saveKeymap() {
  return keymap.of([
    {
      key: 'Mod-s',
      run: () => {
        save();
        return true;
      },
      preventDefault: true,
    },
  ]);
}

/** Lit le fichier (mode raw — contenu réel, cf. task-01) et remplace le document. */
async function loadFile(path: string): Promise<void> {
  const fs = fsClient.value;
  if (!view || !fs) return;
  try {
    const resp = await fs.request<{ ok: boolean; content: string }>('read', {
      path,
      raw: true,
    });
    const langExts = languageExtensionForPath(path);
    // 1. Afficher le document immédiatement (pas d'attente du LSP).
    view.setState(
      EditorState.create({
        doc: resp.content,
        extensions: [...baseExtensions, ...langExts],
      }),
    );
    // Publication du texte vivant (ide.sdd, Scenario « l'aperçu suit la
    // frappe ») : setState remplace l'état sans transaction — pas de
    // `previewSync`, publication à la main.
    publishPreviewText();
    // 2. Puis, si une toolchain LSP couvre ce chemin, attendre le client et
    //    RECONFIGURER l'état avec le plugin (diagnostics/hover/complétion/keymaps).
    const lsp = lspToolchainForPath(path);
    if (lsp) {
      const client = await getLspClient(lsp.toolchain, path);
      if (client && view) {
        view.dispatch({ effects: StateEffect.reconfigure.of([
          ...baseExtensions,
          ...langExts,
          client.plugin(`file:///${path}`, lsp.languageId),
        ]) });
      }
    }
    // 3. Position venue de la route (ide.sdd « Ouvrir à une position ») : le
    //    contenu est (re)configuré — appliquer le curseur s'il en un a été
    //    latché. Après la reconfigure : la position survit dans les deux cas.
    revealPendingLine();
  } catch (e) {
    showStatus(
      `Impossible d'ouvrir le fichier : ${e instanceof Error ? e.message : String(e)}`,
    );
  }
}

// `saveActiveFile` doit cibler l'onglet visible, pas "le dernier Editor
// monté" — avec un panel par fichier, plusieurs instances coexistent.
// Chaque instance ne (ré)enregistre son `save` que lorsqu'elle devient
// active (cf. useIdeSession.registerIdeActions : fusion, dernier appelant
// gagne pour la même clé — l'instance active gagne donc bien la course).
function claimSaveActionIfActive() {
  if (props.active) {
    registerIdeActions({
      saveActiveFile: save,
      findInActiveFile: () => { if (view) openSearchPanel(view); },
      replaceInActiveFile: () => { if (view) openSearchPanel(view); },
    });
  }
}
// L'onglet redevient visible (masqué ≠ démonté, ide.sdd) : l'instance
// réclame les actions de menu ET se re-mesure — CodeMirror ne suit pas les
// changements d'intersection `display:none` tout seul. Le watch est créé au
// setup : arrêté automatiquement au démontage.
watch(
  () => props.active,
  (active) => {
    if (active) view?.requestMeasure();
    claimSaveActionIfActive();
  },
);
let stopFsClientWatch: (() => void) | undefined;

onMounted(() => {
  view = new EditorView({
    state: EditorState.create({
      doc: '',
      extensions: baseExtensions,
    }),
    parent: hostRef.value!,
  });
  // `fsClient` (injecté depuis IdeShell) démarre à `null` et ne se résout
  // qu'après un aller-retour réseau (ticket + handshake WS) — un montage de
  // panneau Editor avant que cette connexion soit établie recréerait l'éditeur
  // sans fichier chargé. Sans ce
  // watch, `loadFile` s'exécutait une fois pour toutes au montage, voyait
  // `fs === null` et abandonnait en silence — le fichier ne se chargeait
  // jamais, sans erreur ni requête visible (bug trouvé en usage réel sur
  // cluster, latence réseau jamais reproduite en local/tests). `immediate`
  // couvre le cas déjà connecté (ouverture normale depuis l'Explorer, bien
  // après le montage de l'IDE) ; l'arrêt manuel dès le premier succès évite
  // un rechargement si `fsClient` change à nouveau plus tard.
  if (filePath) {
    stopFsClientWatch = watch(
      fsClient,
      (fs) => {
        if (!fs) return;
        stopFsClientWatch?.();
        void loadFile(filePath);
      },
      { immediate: true },
    );
  }
  claimSaveActionIfActive();
  // Hooks de synchronisation de CET onglet (registre 08b) : ciblés par le
  // flush global avant écriture LLM (08c, `flushAllEditors`) et par le
  // handler `file-changed` (reload du buffer via lecture raw). `view` est
  // lu à l'appel : la transaction de reload vise la vue en vie, pas une
  // référence figée à l'enregistrement.
  unregisterEditorSync = registerEditorSync(filePath, {
    flush: autosave.flush,
    reload: (content) => {
      if (view) applyDiskReload(view, content);
    },
    hasPending: autosave.hasPending,
  });
});

onBeforeUnmount(() => {
  stopFsClientWatch?.();
  // Fermeture de l'éditeur (ide.sdd, Scenario « l'aperçu suit la frappe ») :
  // son texte vivant quitte le registre — l'aperçu retombe sur le fichier lu
  // dans la sandbox.
  previewText?.unpublish(filePath);
  // Dernière frappe à moins de 300 ms du debounce ne doit pas être perdue :
  // flush tant que la vue et le client sont encore valides (avant destroy).
  autosave.flush();
  unregisterEditorSync?.();
  unregisterEditorSync = undefined;
  view?.destroy();
  view = undefined;
  clearTimeout(statusTimer);
});
</script>

<template>
  <div class="editor-wrap">
    <ContextMenu :entries="editorEntries" fill>
      <div
        ref="host"
        class="editor-host"
        @contextmenu="onEditorContextMenu"
        @mousedown="onEditorMousedown"
      ></div>
    </ContextMenu>
    <div v-if="statusMessage" class="editor-status" role="alert">{{ statusMessage }}</div>
  </div>
</template>

<!-- styles inchangés -->
<style scoped>
.editor-wrap {
  height: 100%;
  position: relative;
}
.editor-host {
  height: 100%;
  overflow: hidden;
}
:deep(.cm-editor) {
  height: 100%;
}
.editor-status {
  position: absolute;
  bottom: 8px;
  right: 8px;
  max-width: 70%;
  padding: 6px 12px;
  background: var(--surface-2);
  border: 1px solid var(--border);
  color: var(--text);
  font-size: 12px;
  border-radius: 6px;
  pointer-events: none;
}
</style>
