<script lang="ts">
/**
 * Id du `role="tabpanel"` associé au document terminal `id` (spec `ide.sdd`,
 * « Accessibilité des onglets » : chaque sous-onglet porte `aria-controls`
 * vers son panneau). L'identifiant d'un terminal est `terminal:<clé>` ; le
 * panneau porte `ide-term-` suivi de la clé (`terminal:1` → `ide-term-1`).
 */
export function termPanelId(id: string): string {
  return `ide-term-${id.slice('terminal:'.length)}`;
}
</script>

<script setup lang="ts">
// Contrat : ./ide.sdd — sections « Coquille (IdeLayout) », « CENTRE »,
// « Documents (ideDocuments.ts) », « Espace de travail à onglets (0.1.1) »,
// « Contrats des provide », « Accessibilité des onglets », « Raccourcis »,
// « Ouvrir à une position », Scenarios `ouvrir_un_fichier`,
// `fermeture_d_un_document_modifie`, `raccourcis_apres_repli`,
// `sandbox_non_demarree`, `ouvrir un fichier à une ligne`, `position invalide`
// et `un terminal monte dans l'éditeur sans redémarrer` (lot IDE-B2 :
// terminaux déplaçables par Teleport) (+ le garde-fou de la spec sur les
// références à l'ancienne bibliothèque de docking).
//
// Coquille à zones fixes (refonte du 2026-12-19) : la mise en page vit dans
// `IdeLayout` (chaque panneau est un slot, les inactifs masqués par v-show —
// jamais démontés) ; l'état des documents ouverts vit dans `useIdeDocuments()`.
// La colonne d'assistant (tâche D8) : l'`AssistantPanel` du shell (shell.sdd)
// enveloppe le `Chat` du contexte sandbox ; il est monté À DROITE d'`IdeLayout`
// dans une rangée flex, ouvert par défaut, mémorisé sous la clé commune
// `vanyline.assistant.open`, basculé par Ctrl+Alt+B (`toggle-assistant` d'`IdeLayout`).
import {
  computed,
  inject,
  nextTick,
  onBeforeUnmount,
  onMounted,
  provide,
  reactive,
  ref,
  shallowRef,
  useTemplateRef,
  watch,
} from 'vue';
import { useRoute, useRouter } from 'vue-router';
import type {
  Workflow as WorkflowDefinition,
  WorkflowCreate,
  WorkflowUpdate,
} from '@vanyline/protocol';
import { createAttachments } from '@vanyline/ui';
import IdeLayout from './IdeLayout.vue';
import IdeTabs, { docPanelId } from './IdeTabs.vue';
import Explorer from './panels/Explorer.vue';
import GitPanel from './panels/GitPanel.vue';
import Editor from './panels/Editor.vue';
import DiffView from './panels/DiffView.vue';
import Workflow from './panels/Workflow.vue';
import Terminal from './panels/Terminal.vue';
import Chat from './panels/Chat.vue';
import AssistantPanel from './shell/AssistantPanel.vue';
// Lot IDE-C (ide.sdd 0.1.1) : widgets de la barre d'activité et contenus
// d'onglets de ressource (mémoire, artefact, run, workflow, santé du code).
import ArtifactsWidget from './dashboards/widgets/ArtifactsWidget.vue';
import FeedWidget from './dashboards/widgets/FeedWidget.vue';
import MemoryWidget from './dashboards/widgets/MemoryWidget.vue';
import CodeHealthWidget from './dashboards/widgets/CodeHealthWidget.vue';
import SpecddWidget from './dashboards/widgets/SpecddWidget.vue';
import ArtifactView from './artifacts/ArtifactView.vue';
import RunDetail from './workflows/RunDetail.vue';
import WorkflowEditor from './workflows/WorkflowEditor.vue';
import MemoryEditor from './panels/MemoryEditor.vue';
import MarkdownPreview from './panels/MarkdownPreview.vue';
import type { PreviewTextSource } from './panels/MarkdownPreview.vue';
import ImagePreview from './panels/ImagePreview.vue';
import ErrorCard from './common/ErrorCard.vue';
import ContextMenu, { type ContextMenuEntry } from './ContextMenu.vue';
import { openSandboxWs, SandboxFsClient } from '../api/sandboxWs';
import { getLspClient, disposeLspClients } from '../api/lsp';
import { createApiClient } from '../api/client';
import { getMemory } from '../api/memoryClient';
import type { MemoryEntry } from '../api/memoryClient';
import { createWorkflowsClient } from '../api/workflowsClient';
import { makeFileChangedHandler, makeFlushRequestHandler } from './panels/editorAutosave';
import { dirRootUri } from './panels/editorLanguage';
import { isImageOrSvgPath, isMarkdownPath, useIdeDocuments } from './ideDocuments';
import type { IdeDocument, IdeDocumentGroup, IdeOpenFn, IdeOpenKind } from './ideDocuments';
import type { IdeBottomTab, IdeSidebarTab } from './ideLayoutState';
import { UNSAVED_INPUT_KEY, type DeclarerSaisie } from '../uiActions';
import { provideDashboardData } from './dashboards/useDashboardData';
import { useSandboxState } from '../composables/useSandboxState';
import { clearIdeActions, registerIdeActions, useIdeSession } from '../composables/useIdeSession';

const props = defineProps<{ sandboxName: string; projectName?: string }>();

// Client /ws/fs partagé Explorer/Editor — UNE instance par sandbox ouverte.
// shallowRef : le client contient un WebSocket brut qu'il ne faut pas rendre
// profondément réactif. null tant que le ticket/minage n'est pas résolu.
const fsClient = shallowRef<SandboxFsClient | null>(null);

provide('sandbox-fs', fsClient);
provide('sandbox-name', props.sandboxName);
// Projet de la sandbox : le panneau « Workflows » liste les workflows du projet (ide.sdd).
provide('project-name', computed(() => props.projectName ?? ''));

// Contexte de données des widgets de tableau (ide.sdd, Scenario « la santé du
// code en onglet lit les données de la sandbox ») : le vrai `CodeHealthWidget`
// lit sa santé via `useDashboardData()` — la coquille fournit elle-même le
// contexte (projet/sandbox de l'IDE), comme les écrans de tableau.
provideDashboardData({ project: props.projectName, sandbox: props.sandboxName });

const fsVersion = ref(0);
function notifyFsChange() { fsVersion.value++; }
provide('fs-version', fsVersion);
provide('notify-fs-change', notifyFsChange);

// Compteur des états git (Explorer.sdd, paragraphe « État git » et Scenario
// « un enregistrement ne referme pas l'arbre ») : incrémenté après un
// enregistrement depuis un éditeur — l'explorateur relit le statut git sans
// jamais recharger l'arbre.
const gitVersion = ref(0);
function notifyGitChange() { gitVersion.value++; }
provide('git-version', gitVersion);
provide('notify-git-change', notifyGitChange);

// Compteur des mémoires enregistrées depuis un onglet (ide.sdd, Scenario « le
// titre suit un renommage », modèle `git-version`) : incrémenté après un
// enregistrement réussi — le widget « Mémoire » relit sa liste.
const memoryVersion = ref(0);
provide('memory-version', memoryVersion);

// Texte vivant des aperçus Markdown (ide.sdd, Scenario « l'aperçu suit la
// frappe ») : chaque éditeur ouvert publie son document à chaque changement
// (`panels/Editor.vue`) et le retire à sa fermeture ; l'aperçu
// (`panels/MarkdownPreview.vue`) le lit avant même l'enregistrement
// automatique, sinon il retombe sur le fichier lu dans la sandbox. Record
// réactif — la réactivité vient de la mutation (même modèle que `dirty`).
const previewTexts = reactive<Record<string, string>>({});
const previewTextSource: PreviewTextSource = {
  texts: previewTexts,
  publish: (path: string, text: string) => {
    previewTexts[path] = text;
  },
  unpublish: (path: string) => {
    delete previewTexts[path];
  },
};
provide('preview-text', previewTextSource);

// --- Documents ouverts du centre (ideDocuments.ts) ------------------------------

const {
  documents,
  activeId,
  active,
  documentsIn,
  activeIdIn,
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
  targetGroup,
  setDirty,
  setTitle,
} = useIdeDocuments();

/** Chemin du fichier édité actif (éditeur du document actif du centre), `undefined`
 *  sinon — alimente le filtre « fichier ouvert » du widget de spécifications
 *  (SpecddWidget.sdd, Must). */
const activeEditorPath = computed(() =>
  active.value !== undefined && active.value.kind === 'editor' ? active.value.path : undefined,
);

/** Chemin du DERNIER éditeur actif (ide.sdd, tâche 0.2.0) : le filtre « fichier
 *  ouvert » du widget de spécifications le vise — il reste disponible quand
 *  l'onglet Spécifications a le focus (SpecddWidget.sdd, Must : le shell le
 *  fournit). Mis à jour à chaque fois qu'un éditeur devient le document actif ;
 *  conservé inchangé sinon (un autre onglet actif ne l'efface pas). */
const lastEditorPath = ref<string | undefined>(undefined);
watch(activeEditorPath, (path) => {
  if (path !== undefined) lastEditorPath.value = path;
});

// Jetons de demande de focus DOM par éditeur (ide.sdd, Scenario « aperçu —
// le focus reste à l'éditeur ») : le bouton « Aperçu », l'entrée « Ouvrir
// l'aperçu à côté » du menu d'onglet et l'entrée « Ouvrir l'aperçu » du
// menu contextuel de l'arborescence (action injectée `open-preview`)
// demandent l'aperçu — chaque demande incrémente le jeton de l'éditeur visé
// (s'il est ouvert), que `panels/Editor.vue` transmet à CodeMirror (le
// curseur y est). Même modèle que la prop `line` : commande à usage unique.
const previewFocusTokens = reactive<Record<string, number>>({});

/** Demande l'aperçu d'un fichier SANS déplacer le focus de son éditeur :
 *  ouvre (ou replace) l'aperçu dans l'autre groupe du centre, puis rend le
 *  focus DOM à l'éditeur concerné (les trois points d'entrée du Scenario
 *  « aperçu — le focus reste à l'éditeur » passent par ici). */
function requestPreviewFor(path: string): void {
  openPreview(path);
  const key = `editor:${path}`;
  previewFocusTokens[key] = (previewFocusTokens[key] ?? 0) + 1;
}

// Les trois contrats d'IdeShell vers les panneaux (ide.sdd) : les signatures
// d'avant sont conservées — Explorer/GitPanel/lspWorkspace ne changent pas.
provide('get-lsp-client', (toolchain: string, path: string) =>
  getLspClient(props.sandboxName, toolchain, dirRootUri(path), openEditor));
// Handler fourni à Explorer : ouvre (ou active) l'onglet du fichier — un
// document `editor:<chemin>` par fichier, jamais de doublon (ideDocuments.ts).
// Une image matricielle ouvre son APERÇU — document `preview:<chemin>`, aucun
// éditeur de texte ; un `.svg` n'est pas une image matricielle : il ouvre
// l'éditeur de texte, son image s'obtenant par « Ouvrir l'aperçu »
// (ide.sdd, Scenario « visualiser une image », ligne And) ; les liens markdown
// relatifs passent par le même ouvreur.
provide('open-file', openFile);
// Handler fourni à Explorer : ferme l'éditeur ET la diff d'un chemin s'il est
// ouvert (renommage/suppression côté Explorer — sans confirmation).
provide('close-file', closeByPath);
// Handler fourni à Explorer (ide.sdd, Scenario « aperçu depuis l'arborescence
// ») : l'entrée « Ouvrir l'aperçu » du menu contextuel d'un fichier markdown —
// ouvre SEUL l'aperçu, AUCUN éditeur n'est créé. Sans éditeur ouvert sur ce
// chemin, l'aperçu va dans le dernier groupe utilisé et devient actif ; avec
// un éditeur ouvert, il s'ouvre dans l'autre groupe comme par le bouton
// (le focus DOM revient à l'éditeur via `requestPreviewFor`).
provide('open-preview', requestPreviewFor);
// Handler fourni au reste de l'IDE : ouvre (ou active) un onglet Diff.
provide('open-diff', openDiff);

// --- Ouvreur `ide-open` (ide.sdd 0.1.1) -----------------------------------------
// Les widgets de ressource (mémoire, artefacts, runs du panneau Workflows)
// reçoivent cet ouvreur : choisir une ressource l'ouvre dans un onglet du
// centre (jamais de doublon — `useIdeDocuments`). Hors de l'IDE, les widgets
// conservent leur comportement propre (navigation ou affichage inline).
const ideOpen: IdeOpenFn = (kind: IdeOpenKind, key: string, title?: string): void => {
  switch (kind) {
    case 'memory':
      openMemory(key, title);
      break;
    case 'artifact':
      openArtifact(key, title);
      break;
    case 'workflow':
      openWorkflow(key, title);
      break;
    case 'run':
      openRun(key, title);
      break;
  }
};
provide('ide-open', ideOpen);

// État « modifié » par id sous forme de RECORD réactif : c'est la prop
// d'`IdeTabs` (la carte interne de `useIdeDocuments` n'est pas réactive).
// Les deux doivent rester cohérents : la confirmation de fermeture lit la
// carte du composable.
const dirty = reactive<Record<string, boolean>>({});
function markDirty(id: string, value: boolean): void {
  setDirty(id, value);
  if (value) {
    dirty[id] = true;
  } else {
    delete dirty[id];
  }
  syncSaisieNonEnregistree();
}

// --- Saisie non enregistrée (ide.sdd, Scenario « un onglet modifié de l'IDE se
// déclare ») -------------------------------------------------------------------------
// Le port est FACULTATIF : absent, l'IDE fonctionne sans déclaration. Tant qu'au
// moins un document ouvert est marqué modifié, le déclarant répond vrai ; quand le
// dernier redevient propre (ou que la coquille est démontée), la déclaration est
// retirée.

const declarerSaisie = inject<DeclarerSaisie | null>(UNSAVED_INPUT_KEY, null);
let retirerSaisie: (() => void) | null = null;

/** Synchronise la déclaration avec le record « modifié » (idempotent). */
function syncSaisieNonEnregistree(): void {
  const yADocumentModifie = Object.keys(dirty).length > 0;
  if (!yADocumentModifie) {
    retirerSaisie?.();
    retirerSaisie = null;
    return;
  }
  if (retirerSaisie === null && declarerSaisie !== null) retirerSaisie = declarerSaisie(true);
}

// Fermer un document retire son état « modifié » (ide.sdd « Handles ») :
// un onglet rouvert n'hérite jamais d'un point périmé. Le composable purge
// sa carte interne ; ce record réactif est purgé ici, sur la liste des ids.
watch(
  () => documents.value.map((doc) => doc.id),
  (ids) => {
    const open = new Set(ids);
    for (const id of Object.keys(dirty)) {
      if (!open.has(id)) delete dirty[id];
    }
    // Fermer un document modifié peut vider le record : la déclaration suit.
    syncSaisieNonEnregistree();
  },
);

// --- Quitter l'IDE avec une mémoire modifiée (ide.sdd, Scenario « quitter
//     l'IDE avec une mémoire modifiée ») -----------------------------------------
// Au moins un document `memory` est modifié : quitter l'IDE (départ de route,
// changement de sandbox sur la même route record) ou recharger la page
// demande une confirmation. Refusée : on reste, la saisie est intacte. Les
// FICHIERS, à enregistrement automatique, ne déclenchent jamais la question.
// Les écouteurs (garde de route + `beforeunload`) sont retirés au démontage.

/** Au moins un document mémoire ouvert est-il modifié ? */
function hasDirtyMemory(): boolean {
  return Object.keys(dirty).some((id) => id.startsWith('memory:'));
}

/** `beforeunload` : boîte de dialogue du navigateur au rechargement / à la
 *  fermeture de la page tant qu'une mémoire est modifiée. */
function onBeforeUnload(event: BeforeUnloadEvent): void {
  if (hasDirtyMemory()) event.preventDefault();
}

/** Désabonnement de la garde de route (posée au montage, retirée au
 *  démontage — cf. onMounted / onBeforeUnmount ci-dessous). */
let retirerGardeRoute: (() => void) | null = null;

/** Enregistrement réussi depuis un onglet mémoire (ide.sdd, Scenario « le
 *  titre suit un renommage ») : l'onglet prend le titre ENVOYÉ (figé par
 *  l'éditeur avant la requête) et le compteur `memory-version` — relu par le
 *  panneau « Mémoire » — est incrémenté. */
function onMemorySaved(docId: string, nouveauTitre: string): void {
  setTitle(docId, nouveauTitre);
  memoryVersion.value++;
}

// --- Onglets de ressource (ide.sdd 0.1.1, Scenario `ouvrir une ressource
//     dans un onglet`) ----------------------------------------------------------
// Une mémoire, un artefact, un workflow ou un run s'ouvre dans un onglet du
// centre. La mémoire est relue FRAÎCHEMENT à l'ouverture (`getMemory`, portée
// projet — la même que le widget Mémoire) ; le workflow est lu (`getWorkflow`)
// et enregistré (`updateWorkflow`) côté IDE. L'artefact, le run et la santé
// délèguent à leurs vues propres (`ArtifactView`, `RunDetail`,
// `CodeHealthWidget`) : aucune donnée factice.

const wfClient = createWorkflowsClient(createApiClient());

/** Clé d'un document de ressource : `memory:<clé>` → `<clé>` (l'identifiant
 *  est `<kind>:<clé>`, ideDocuments.ts). */
function resourceKey(doc: IdeDocument): string {
  return doc.id.slice(doc.kind.length + 1);
}

/** État d'un onglet mémoire : chargement, servie ou erreur (lecture lisible). */
interface MemoryTabState {
  status: 'loading' | 'ready' | 'error';
  entry: MemoryEntry | null;
  message: string;
}

/** État d'un onglet workflow : chargement, servie, enregistrement ou erreur
 *  (lecture ou enregistrement — l'erreur d'enregistrement reste sur l'onglet,
 *  prop `error` de l'éditeur). */
interface WorkflowTabState {
  status: 'loading' | 'ready' | 'saving' | 'error';
  workflow: WorkflowDefinition | null;
  message: string;
  saveError: unknown;
}

const memoryTabs = reactive<Record<string, MemoryTabState>>({});
const workflowTabs = reactive<Record<string, WorkflowTabState>>({});

/** Suit les onglets ressources ouverts : charge ceux pas encore suivis,
 *  jette l'état des onglets fermés. Une réponse tardive (onglet fermé
 *  entre-temps) ne réécrit rien — même garde que « Dernière demande seule ». */
watch(
  () => documents.value.map((doc) => doc.id),
  (ids) => {
    const open = new Set(ids);
    for (const id of Object.keys(memoryTabs)) {
      if (!open.has(id)) delete memoryTabs[id];
    }
    for (const id of ids) {
      if (!id.startsWith('memory:') || memoryTabs[id] !== undefined) continue;
      const key = id.slice('memory:'.length);
      memoryTabs[id] = { status: 'loading', entry: null, message: '' };
      void getMemory(key, { level: 'shared', reference: props.projectName ?? '' })
        .then((entry) => {
          if (!documents.value.some((d) => d.id === id)) return;
          memoryTabs[id] = { status: 'ready', entry, message: '' };
        })
        .catch((err: unknown) => {
          if (!documents.value.some((d) => d.id === id)) return;
          memoryTabs[id] = {
            status: 'error',
            entry: null,
            message: err instanceof Error ? err.message : String(err),
          };
        });
    }
    for (const id of Object.keys(workflowTabs)) {
      if (!open.has(id)) delete workflowTabs[id];
    }
    for (const id of ids) {
      if (!id.startsWith('workflow:') || workflowTabs[id] !== undefined) continue;
      const key = id.slice('workflow:'.length);
      workflowTabs[id] = { status: 'loading', workflow: null, message: '', saveError: null };
      void wfClient
        .getWorkflow(props.projectName ?? '', Number(key))
        .then((workflow) => {
          if (!documents.value.some((d) => d.id === id)) return;
          workflowTabs[id] = { status: 'ready', workflow, message: '', saveError: null };
        })
        .catch((err: unknown) => {
          if (!documents.value.some((d) => d.id === id)) return;
          workflowTabs[id] = {
            status: 'error',
            workflow: null,
            message: err instanceof Error ? err.message : String(err),
            saveError: null,
          };
        });
    }
  },
  { immediate: true },
);

/** Enregistre un onglet workflow : `updateWorkflow`, puis fermeture de
 *  l'onglet ; une erreur d'enregistrement reste sur l'onglet (prop `error` de
 *  l'éditeur — l'onglet n'est pas fermé). */
async function saveWorkflowTab(
  doc: IdeDocument,
  body: WorkflowCreate | WorkflowUpdate,
): Promise<void> {
  const id = doc.id;
  const tab = workflowTabs[id];
  if (tab === undefined || tab.status !== 'ready') return;
  workflowTabs[id] = { ...tab, status: 'saving', saveError: null };
  try {
    await wfClient.updateWorkflow(props.projectName ?? '', Number(resourceKey(doc)), body);
    close(id);
  } catch (err) {
    const current = workflowTabs[id];
    if (current === undefined) return; // Onglet fermé pendant l'enregistrement.
    workflowTabs[id] = { ...current, status: 'ready', saveError: err };
  }
}

/** Trop d'onglets de terminal (ide.sdd) : la molette verticale fait défiler la
 *  barre, qui n'a pas de barre de défilement. */
function onTerminalTabsWheel(event: WheelEvent): void {
  const bar = event.currentTarget as HTMLElement;
  if (Math.abs(event.deltaX) >= Math.abs(event.deltaY) || bar.scrollWidth <= bar.clientWidth) return;
  bar.scrollLeft += event.deltaMode === 1 ? event.deltaY * 16 : event.deltaY;
  event.preventDefault();
}

// --- Ouvrir à une position (ide.sdd, paragraphe « Ouvrir à une position ») ------
// La route `/p/:projectName/s/:sandboxName` accepte `file` (chemin relatif à la
// racine du workspace) et `line` (entier ≥ 1) en paramètres de requête :
// l'IDE ouvre ou active l'onglet du fichier, transmet la position à l'éditeur
// (prop `line` de `panels/Editor.vue` — le curseur s'applique une fois le
// contenu chargé), puis retire les paramètres de l'URL (un rechargement ne la
// rejoue pas).

const route = useRoute();
const router = useRouter();

/** Position à révéler dans l'éditeur d'un chemin — commande à usage unique :
 *  lue au rendu (prop `Editor`), puis retirée, pour qu'une réouverture du
 *  fichier depuis l'explorateur ne la rejoue pas. */
const revealLine = ref<{ path: string; line: number } | null>(null);

/** Valeur de la prop `line` à passer à l'éditeur de `path` (`undefined` si
 *  aucune position n'est en attente pour ce chemin). */
function revealLineFor(path: string): number | undefined {
  const pending = revealLine.value;
  return pending !== null && pending.path === path ? pending.line : undefined;
}

/** Parse le paramètre `line` : entier ≥ 1, ou `null` (absent/invalide — le
 *  fichier s'ouvre alors sans déplacer le curseur). */
function parseLineParam(raw: unknown): number | null {
  if (typeof raw !== 'string' || !/^\d+$/.test(raw)) return null;
  const value = Number(raw);
  return value >= 1 ? value : null;
}

/** Parse le paramètre `file` : chemin relatif à la racine du workspace — ni
 *  absolu, ni contenant un segment `..` (ignoré autrement), ou `null`. */
function parseFileParam(raw: unknown): string | null {
  if (typeof raw !== 'string' || raw === '') return null;
  if (raw.startsWith('/')) return null;
  if (raw.split('/').includes('..')) return null;
  return raw;
}

// Watch (et pas seulement le montage) : l'IDE n'est jamais remonté à un
// changement de requête (App.vue ne clé que les écrans de tableau — router.ts) ;
// une navigation vers la même route avec `file`/`line` est traitée par
// l'instance déjà montée.
watch(
  () => route.query,
  (query) => {
    if (query.file === undefined && query.line === undefined) return;

    // Retire les paramètres de l'URL en conservant les autres (un rechargement
    // ne rejoue pas la position).
    const { file: _file, line: _line, ...rest } = query;
    void router.replace({ path: route.path, query: rest });

    const path = parseFileParam(query.file);
    if (path === null) return; // Chemin absent ou invalide : rien ne s'ouvre.

    const line = parseLineParam(query.line);
    revealLine.value = line !== null ? { path, line } : null;
    // Tout ouvreur de fichier : une image matricielle ouvre son aperçu,
    // jamais un éditeur ; un `.svg` n'est pas une image matricielle — il
    // ouvre l'éditeur de texte comme tout fichier, son image s'obtenant par
    // « Ouvrir l'aperçu » (ide.sdd, Scenario « visualiser une image »,
    // ligne And) ; un autre fichier ouvre l'éditeur (la position `line` ne le
    // concerne pas).
    openFile(path);
    // L'éditeur lit la prop à sa création (ou à son changement) : on la retire
    // une fois rendue — la position est une commande à usage unique, pas un
    // état persistant.
    void nextTick().then(() => {
      revealLine.value = null;
    });
  },
  { immediate: true },
);

// --- Phase de la sandbox (ide.sdd « Handles — Une sandbox qui n'est pas
// Running ») : la même source que `panels/Workflow.vue` — le hub d'états.
// Phase définie et ≠ 'Running' : le centre affiche l'état au lieu de l'état
// vide ; la coquille (séparateurs, assistant, barre latérale) reste intacte
// et les documents ouverts ne sont pas démontés (v-show). Phase inconnue
// (undefined) : comportement actuel (état vide).
const { phases } = useSandboxState();
const sandboxPhase = computed(() => phases.value.get(props.sandboxName) ?? null);
const sandboxNotRunning = computed(
  () => sandboxPhase.value !== null && sandboxPhase.value !== 'Running',
);

/** Segments du fil d'Ariane : le chemin du document actif, découpé sur `/`.
 *  Seuls éditeurs et diffs portent un chemin (spec 0.1.1) : les autres
 *  documents n'ont pas de fil d'Ariane. */
const breadcrumbSegments = computed(() => active.value?.path?.split('/') ?? []);

// --- Terminaux : documents déplaçables (ide.sdd 0.1.1, lot IDE-B) ------------
// Chaque terminal est un DOCUMENT de `useIdeDocuments()` (`terminal:<clé>`,
// kind `terminal`) dont l'emplacement est le panneau inférieur (`bottom`) ou
// un groupe du centre. Son élément est monté UNE SEULE FOIS (registre sous le
// panneau inférieur) et téléporté (`Teleport`) dans la zone de son emplacement
// : un déplacement ne le remonte jamais — il garde sa connexion /ws/terminal
// et son shell (Scenario `un terminal monte dans l'éditeur sans redémarrer`).

/** Documents terminal, tous emplacements confondus. */
const terminalDocuments = computed(() =>
  documents.value.filter((d) => d.kind === 'terminal'),
);
/** Documents terminal du panneau inférieur : la barre de sous-onglets. */
const bottomTerminals = computed(() =>
  documents.value.filter((d) => d.group === 'bottom'),
);
/** Documents du centre : les onglets de la barre (le panneau inférieur —
 *  terminaux seuls — n'y a pas sa part). */
const centerDocuments = computed(() =>
  documents.value.filter((d) => d.group !== 'bottom'),
);

/** Les DEUX groupes du centre côte à côte : documents et actif de chaque
 *  groupe (`useIdeDocuments`). La barre de droite n'est rendue que si elle a
 *  des documents ; la zone des documents est une grille d'une ou deux
 *  colonnes — chaque conteneur (et l'élément téléporté d'un terminal) porte
 *  sa colonne selon `doc.group`, JAMAIS de remontage au changement de
 *  groupe (les conteneurs sont keyed par id, masqués par v-show). */
const leftDocuments = documentsIn('left');
const rightDocuments = documentsIn('right');
const leftActiveId = activeIdIn('left');
const rightActiveId = activeIdIn('right');

/** Le document est l'actif de SON groupe : seul lui est visible dans la
 *  colonne de son groupe (v-show — l'état des autres conteneurs est
 *  conservé). */
function isActiveInGroup(doc: IdeDocument): boolean {
  return doc.group === 'left'
    ? doc.id === leftActiveId.value
    : doc.id === rightActiveId.value;
}

/** Colonne de grille de la zone des documents : 1 pour le groupe gauche,
 *  2 pour le groupe droit (terminaux du panneau inférieur : sans objet). */
function gridColumnFor(group: IdeDocumentGroup): number | undefined {
  return group === 'left' ? 1 : group === 'right' ? 2 : undefined;
}

/** Place d'un document dans la zone centrale : sa colonne, et TOUJOURS la première ligne —
 *  sans elle, le placement automatique de la grille renvoie à la ligne un document de
 *  gauche qui suit, dans la page, un document de droite. */
function gridPlacement(group: IdeDocumentGroup): { gridColumn: number | undefined; gridRow: number } {
  return { gridColumn: gridColumnFor(group), gridRow: 1 };
}

/** Toujours au moins un terminal ; clés `1`, `2`, … Chaque instance monte sa
 *  propre connexion /ws/terminal (pas d'état partagé). */
let terminalCount = 1;
openTerminal(String(terminalCount), 'Terminal');

/** Sous-onglet actif du panneau inférieur (parmi ceux qui y sont). */
const activeTerminalId = ref<string | null>('terminal:1');

function addTerminal(): void {
  terminalCount += 1;
  openTerminal(String(terminalCount), `Terminal ${terminalCount}`);
  activeTerminalId.value = `terminal:${terminalCount}`;
}

/** Active le sous-onglet d'un terminal du panneau inférieur ET agrandit le
 *  panneau (ide.sdd 0.1.1-alpha.2, Scenario « panneau inférieur replié » :
 *  « activer un onglet de terminal ou « + » agrandit le panneau »). */
function activateBottomTerminal(id: string): void {
  activeTerminalId.value = id;
  layoutRef.value?.showBottom('terminal');
}

/** Le « + » de la barre du panneau inférieur (et l'action `newTerminal` du
 *  menu « Affichage ») : ouvre un nouveau terminal et agrandit le panneau
 *  (ide.sdd 0.1.1-alpha.2, Scenario « panneau inférieur replié »). */
function addTerminalAndExpand(): void {
  addTerminal();
  layoutRef.value?.showBottom('terminal');
}

/** Ferme un terminal — jamais le dernier (« il y en a toujours au moins un »). */
function closeTerminal(id: string): void {
  if (terminalDocuments.value.length <= 1) return;
  const wasActive = activeTerminalId.value === id;
  close(id);
  if (wasActive) syncActiveTerminal();
}

/** Fin du shell d'un terminal (ide.sdd, Scenario « exit ferme le terminal »,
 *  tâche 0.2.0) : le serveur annonce Close 1000 raison « exit » et `Terminal`
 *  n'émet `exit` que pour ce couple — une coupure sans cette raison n'arrive
 *  jamais jusqu'ici (garde dans `panels/Terminal.vue`). L'onglet se ferme
 *  où qu'il soit (panneau inférieur ou groupe du centre). Si c'était le
 *  dernier terminal, un terminal neuf le remplace et le panneau inférieur se
 *  replie : le shell est mort, il n'y a rien à afficher. */
function onTerminalExit(id: string): void {
  const doc = documents.value.find((d) => d.id === id);
  if (doc === undefined || doc.kind !== 'terminal') return;
  const dernier = terminalDocuments.value.length <= 1;
  const etaitSousOngletActif = activeTerminalId.value === id;
  close(id);
  if (dernier) {
    terminalCount += 1;
    openTerminal(String(terminalCount), `Terminal ${terminalCount}`);
    activeTerminalId.value = `terminal:${terminalCount}`;
    layoutRef.value?.hideBottom();
    return;
  }
  if (etaitSousOngletActif) syncActiveTerminal();
}

/** Le sous-onglet actif suit le panneau inférieur : si celui qui était actif
 *  n'y est plus (déplacé dans l'éditeur, fermé), le premier qui y reste (ou
 *  `null`). */
function syncActiveTerminal(): void {
  if (bottomTerminals.value.some((t) => t.id === activeTerminalId.value)) return;
  activeTerminalId.value = bottomTerminals.value[0]?.id ?? null;
}

/** Déplacement d'un document par glisser-déposer ou menu contextuel
 *  (ide.sdd 0.1.1 « Déplacer ne remonte jamais le contenu ») : le modèle
 *  change l'emplacement, le Teleport place l'élément dans la zone. `index` :
 *  position dans la liste du groupe d'arrivée après retrait du document
 *  source (contrat de `moveTo`) — absent = fin de liste. Un terminal qui
 *  revient dans le panneau inférieur y redevient le sous-onglet actif ;
 *  s'il en part, le suivi est repris par `syncActiveTerminal`. */
function onDocumentMove(id: string, group: IdeDocumentGroup, index?: number): void {
  moveTo(id, group, index);
  const doc = documents.value.find((d) => d.id === id);
  if (doc?.kind !== 'terminal') return;
  if (group === 'bottom') {
    activeTerminalId.value = id;
  } else if (activeTerminalId.value === id) {
    syncActiveTerminal();
  }
}

/** Début du drag d'un sous-onglet de terminal : id du document dans le
 *  `dataTransfer` — même contrat que les onglets d'`IdeTabs` (lecture au dépôt,
 *  y compris sur l'AUTRE barre). Le sous-onglet se glisse alors dans la barre
 *  d'onglets d'un groupe (ide.sdd, Scenario « un sous-onglet de terminal se
 *  glisse dans l'éditeur ») ; le Teleport déplace l'élément sans le remonter. */
function onTerminalDragStart(doc: IdeDocument, event: DragEvent): void {
  event.dataTransfer?.setData('text/plain', doc.id);
  if (event.dataTransfer) event.dataTransfer.effectAllowed = 'move';
}

/** Dépôt sur la barre de sous-onglets du panneau inférieur : le document glissé
 *  (id dans le `dataTransfer`, posé par le drag d'un onglet d'`IdeTabs`) y
 *  revient et redevient le sous-onglet actif — les terminaux seulement ; un
 *  autre document déposé au même endroit ne bouge pas (garde de `moveTo`,
 *  ide.sdd, Scenario « un terminal de l'éditeur revient dans le panneau par
 *  glisser-déposer »). */
function onBottomBarDrop(event: DragEvent): void {
  const id = event.dataTransfer?.getData('text/plain');
  if (!id) return;
  event.preventDefault();
  onDocumentMove(id, 'bottom');
}

/** Entrées du menu contextuel d'un sous-onglet de terminal : le terminal peut
 *  monter dans la zone d'édition — vers le dernier groupe du centre (le
 *  modèle résout le groupe). */
function terminalSubTabEntries(doc: IdeDocument): ContextMenuEntry[] {
  return [
    {
      label: "Déplacer dans l'éditeur",
      action: () => onDocumentMove(doc.id, targetGroup.value),
    },
  ];
}

// --- Cibles du Teleport des terminaux ------------------------------------------

/** Corps du panneau inférieur : cible (Teleport) des terminaux dont
 *  l'emplacement est le panneau inférieur. */
const bottomBodyEl = ref<HTMLElement | null>(null);

/** Zone des documents du centre : cible (Teleport) des terminaux dont
 *  l'emplacement est un groupe du centre. Cible STABLE (toujours rendue) :
 *  un déplacement bascule l'élément d'une cible à l'autre sans jamais le
 *  démonter. Dans le centre, l'élément téléporté EST le `role="tabpanel"`
 *  pointé par l'onglet (`docPanelId`). */
const documentsEl = ref<HTMLElement | null>(null);

/** Cible (Teleport) de l'élément d'un document terminal : le corps du panneau
 *  inférieur, ou la zone des documents du centre. `null` tant que la cible
 *  n'est pas rendue — le template ne monte alors pas le Teleport. */
function terminalTarget(doc: IdeDocument): HTMLElement | null {
  return doc.group === 'bottom' ? bottomBodyEl.value : documentsEl.value;
}

/** Racine de la tablist des sous-onglets : sert à focaliser un sous-onglet au
 *  clavier. */
const terminalTablistRef = ref<HTMLElement | null>(null);

/** Roving tabindex (ide.sdd « Accessibilité des onglets ») : seul le
 *  sous-onglet actif est dans l'ordre de tabulation. */
function terminalTabIndexFor(index: number): number {
  const entry = bottomTerminals.value[index];
  if (entry === undefined) return -1;
  return entry.id === activeTerminalId.value ? 0 : -1;
}

/** Éléments `[role="tab"]` de la tablist des terminaux, dans l'ordre. */
function terminalTabElements(): HTMLElement[] {
  return [
    ...(terminalTablistRef.value?.querySelectorAll<HTMLElement>('[role="tab"]') ?? []),
  ];
}

/** Focalise le sous-onglet d'index `index` (circulaire : modulo la longueur). */
function focusTerminalTabAt(index: number): void {
  const tabs = terminalTabElements();
  if (tabs.length === 0) return;
  const wrapped = ((index % tabs.length) + tabs.length) % tabs.length;
  tabs[wrapped]?.focus();
}

/** Clavier de la tablist des terminaux (ide.sdd « Accessibilité des onglets »,
 *  même contrat qu'`IdeTabs`) : flèches circulaires qui déplacent le focus ET
 *  activent, Début/Fin au premier/dernier, Entrée/Espace activent le sous-onglet
 *  focalisé, Suppr ferme le terminal — jamais le dernier (`closeTerminal`). */
function onTerminalTablistKeydown(event: KeyboardEvent): void {
  const target = event.target;
  if (!(target instanceof HTMLElement)) return;
  const holder = target.closest<HTMLElement>('[data-terminal-id]');
  const currentId = holder?.dataset.terminalId;
  if (currentId === undefined) return;
  const entries = bottomTerminals.value;
  const index = entries.findIndex((t) => t.id === currentId);
  if (index === -1) return;
  const count = entries.length;
  switch (event.key) {
    case 'ArrowRight':
      event.preventDefault();
      focusTerminalTabAt(index + 1);
      activateBottomTerminal(entries[(index + 1) % count].id);
      break;
    case 'ArrowLeft':
      event.preventDefault();
      focusTerminalTabAt(index - 1);
      activateBottomTerminal(entries[(index - 1 + count) % count].id);
      break;
    case 'Home':
      event.preventDefault();
      focusTerminalTabAt(0);
      break;
    case 'End':
      event.preventDefault();
      focusTerminalTabAt(count - 1);
      break;
    case 'Enter':
    case ' ':
      // Un vrai <button> déclenche déjà son clic natif sur Entrée/Espace :
      // pas de double action quand le focus est sur le bouton de fermeture.
      if (target.closest('button') !== null) return;
      event.preventDefault();
      activateBottomTerminal(currentId);
      break;
    case 'Delete':
      event.preventDefault();
      closeTerminal(currentId);
      break;
    default:
      break;
  }
}

// --- Colonne d'assistant (ide.sdd « COLONNE D'ASSISTANT », shell.sdd) -----------

const { ideActions, activeConversationId } = useIdeSession();

/** Clé commune de mémorisation de l'état ouvert/fermé de l'assistant — la
 *  MÊME que `DashboardScreen` : la colonne a la même largeur et le même état
 *  partout dans l'application (shell.sdd « Montage dans les écrans »). */
const STORAGE_ASSISTANT_OPEN = 'vanyline.assistant.open';

/** Relit l'état mémorisé. L'IDE est réservé aux ordinateurs (toujours au-
 *  dessus du `md` du shell) : ouvert par défaut ; seul un « false » mémorisé
 *  le ferme. Un stockage absent, refusé ou illisible vaut le défaut. */
function readStoredAssistantOpen(): boolean {
  let raw: string | null;
  try {
    raw = localStorage.getItem(STORAGE_ASSISTANT_OPEN);
  } catch {
    raw = null;
  }
  return raw !== 'false';
}

const assistantOpen = ref(readStoredAssistantOpen());

/** Ouvre ou ferme la colonne et mémorise l'état (stockage refusé : l'état ne
 *  sera pas relu au prochain chargement, jamais une erreur). Le panneau ne
 *  reçoit JAMAIS `open=false` (il serait démonté et détruirait la session) :
 *  il reste monté, masqué par `v-show`. */
function setAssistantOpen(open: boolean): void {
  assistantOpen.value = open;
  try {
    localStorage.setItem(STORAGE_ASSISTANT_OPEN, open ? 'true' : 'false');
  } catch {
    // Stockage refusé : l'état ne sera pas relu au prochain chargement.
  }
}

/** Inverse la colonne (Ctrl+Alt+B — événement `toggle-assistant` d'`IdeLayout`,
 *  et action `toggleAssistant` enregistrée dans les `ideActions`). */
function toggleAssistant(): void {
  setAssistantOpen(!assistantOpen.value);
}

// --- Pièces jointes de l'IDE (ide.sdd, Scenario « envoyer la sélection à
//     l'assistant », `/packages/ui/src/chat/attachments.sdd`) ------------------
// Le registre des pièces jointes APPARTIENT à la coquille : il est fourni au
// chat de l'IDE (`ide-attachments`, chainé par `Chat` → `ContextChat` →
// `ChatWindow` → `ChatSession`) et l'éditeur y attache la sélection de son
// menu contextuel. `open-assistant` ouvre la colonne masquée quand une
// sélection lui est envoyée. Une pièce en attente survit au masquage : le
// registre vit ici (jamais recréé) et l'`AssistantPanel` n'est que masqué
// (`v-show`), jamais démonté.
const ideAttachments = createAttachments();
provide('ide-attachments', ideAttachments);
provide('open-assistant', () => setAssistantOpen(true));

// --- Mesure de la colonne d'assistant (tâche F4, ide.sdd « le centre jamais
//     sous 320 px ») : la largeur qu'elle occupe à droite est réservée au
//     maximum dynamique de la barre latérale. 0 si masquée ou plein largeur
//     (elle couvre alors les autres régions, qui restent montées).

const shellEl = ref<HTMLElement | null>(null);
const reservedRight = ref(0);
let assistantObserver: ResizeObserver | undefined;

/** La racine de l'`AssistantPanel` (`.assistant-panel`), montée à droite. */
function assistantElement(): HTMLElement | null {
  return shellEl.value?.querySelector<HTMLElement>('.assistant-panel') ?? null;
}

/** Largeur réservée pour une mesure donnée : 0 si la colonne est masquée ou
 *  en plein largeur. */
function reservedWidthFor(el: HTMLElement, width: number): number {
  if (!assistantOpen.value) return 0;
  if (el.classList.contains('assistant-panel--full')) return 0;
  return Math.max(0, Math.round(width));
}

// Une session démarre (conversation créée côté backend) : le chat s'ouvre.
watch(activeConversationId, (id) => {
  if (id !== null) setAssistantOpen(true);
});

// --- Raccourcis (écouteur sur le `document` — ide.sdd « Raccourcis ») --------------

/** Vrai si le focus est dans une saisie HORS de l'éditeur CodeMirror : les
 *  raccourcis ne s'y appliquent pas (même garde que dans `IdeLayout`). */
function blockedByEditable(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  const field = target.closest('input, textarea, select');
  return field !== null && field.closest('.cm-editor') === null;
}

/** Vrai si une boîte de dialogue modale est ouverte : les raccourcis
 *  s'ignorent (ide.sdd « Raccourcis »). */
function modalOpen(): boolean {
  return document.querySelector('[role="dialog"][aria-modal="true"]') !== null;
}

function onShellKeydown(event: KeyboardEvent): void {
  if (!event.ctrlKey) return;
  // Événement déjà traité par un autre écouteur, ou modale ouverte : ignoré.
  if (event.defaultPrevented || modalOpen() || blockedByEditable(event.target)) return;
  const key = event.key.toLowerCase();
  if (key === 's') {
    // Ctrl+S : enregistre le document actif (handler enregistré par Editor).
    ideActions.value.saveActiveFile?.();
    event.preventDefault();
  } else if (key === 'w') {
    // Ctrl+W : ferme l'onglet actif (confirmation si le document est modifié).
    const id = activeId.value;
    if (id) close(id);
    event.preventDefault();
  }
}

// --- Coquille (IdeLayout) et actions de menu ---------------------------------------

/** Instance de la coquille : les actions de menu pilotent ses zones. */
const layoutRef = useTemplateRef<{
  showSidebar(tab: IdeSidebarTab): void;
  showBottom(tab: IdeBottomTab): void;
  hideBottom(): void;
} | null>('layoutRef');

/** Mène à la vue d'ensemble de la sandbox courante (action `showOverview` du
 *  menu « Affichage », ide.sdd 0.1.1-alpha.2, Scenario `vue d'ensemble au
 *  menu`). Sans projet connu, l'action n'est pas enregistrée — cette garde ne
 *  fait que la rappeler. */
function openSandboxOverview(): void {
  const projectName = props.projectName;
  if (projectName === undefined) return;
  router.push({
    name: 'sandbox-overview',
    params: { projectName, sandboxName: props.sandboxName },
  });
}

onMounted(() => {
  // Raccourcis écoutés sur le `document` tant que l'IDE est monté (ide.sdd
  // « Raccourcis ») : jamais sur la seule racine — un focus tombé sur `body`
  // (repli de la barre latérale dont l'élément focalisé disparaissait) ne
  // doit pas les désactiver (Scenario `raccourcis_apres_repli`). Retiré au
  // démontage (onBeforeUnmount ci-dessous).
  document.addEventListener('keydown', onShellKeydown);

  // Garde « quitter l'IDE avec une mémoire modifiée » (ide.sdd) : TOUTE
  // navigation passe par elle — départ de route comme changement de sandbox
  // sur la même route record. Retirée au démontage.
  retirerGardeRoute = router.beforeEach(() => {
    if (!hasDirtyMemory()) return true;
    return window.confirm('Des mémoires ont des modifications non enregistrées. Quitter quand même ?');
  });
  window.addEventListener('beforeunload', onBeforeUnload);

  registerIdeActions({
    closeActiveTab: () => {
      const id = activeId.value;
      if (id) close(id);
    },
    newTerminal: () => addTerminalAndExpand(),
    toggleAssistant,
    // Lot IDE-C (ide.sdd 0.1.1, Scenario `santé du code en onglet`) : le menu
    // « Affichage » → « Santé du code » ouvre le widget de santé de la sandbox
    // dans un onglet du centre (jamais de doublon).
    showCodeHealth: () => openHealth(props.sandboxName, 'Santé du code'),
    // SpecddWidget.sdd (FR-4) : « Affichage » → « Spécifications » ouvre les
    // éléments ouverts SpecDD/DSD de la sandbox dans un onglet du centre
    // (jamais de doublon) — sur le modèle de la santé du code.
    showSpecdd: () => openSpecdd(props.sandboxName, 'Spécifications'),
    // Tâche 0.1.1-alpha.2 (ide.sdd, Scenario `vue d'ensemble au menu`) :
    // l'entrée « Vue d'ensemble » du menu « Affichage » mène à la vue
    // d'ensemble de la sandbox. Enregistrée SEULEMENT quand la sandbox est
    // rattachée à un projet connu — sans projet, l'entrée est absente du menu.
    ...(props.projectName === undefined
      ? {}
      : { showOverview: () => openSandboxOverview() }),
  });

  openSandboxWs(props.sandboxName, '/ws/fs')
    .then((ws) => {
      const client = new SandboxFsClient(ws);
      // Canal push /ws/fs (tâche 08b) : un `file-changed` émis par le serveur
      // (edit_and_check en 08d) recharge le buffer ouvert, si l'onglet n'a
      // pas de frappe en attente de flush. Désabonnement implicite : la liste
      // d'abonnés vit dans le client, qui meurt avec le WS.
      client.onEvent('file-changed', makeFileChangedHandler(() => fsClient.value));
      // Aller-retour « flush avant écriture » (tâche 08c, cas B R1 sq3) : le
      // serveur (edit_and_check en 08d) réclame le flush d'un path et attend
      // l'ack avant d'écrire. L'ack part par la queue du client — jamais
      // devant le write du flush (FIFO), cf. makeFlushRequestHandler.
      client.onEvent('flush-request', makeFlushRequestHandler(() => fsClient.value));
      fsClient.value = client;
    })
    .catch(() => {
      // Ticket/ingress indisponible (dépendance d'infra) : les panneaux
      // restent vides (fsClient === null), sans planter l'IDE.
      fsClient.value = null;
    });

  // ResizeObserver sur la racine de l'assistant (gardé par `typeof` : absent
  // de jsdom). Le navigateur déclenche un premier callback à l'observation :
  // la mesure initiale est couverte ; chaque changement de largeur (glissement
  // de la colonne, plein largeur, masquage par v-show) suit.
  const assistantEl = assistantElement();
  if (assistantEl && typeof ResizeObserver !== 'undefined') {
    assistantObserver = new ResizeObserver((entries) => {
      for (const entry of entries) {
        reservedRight.value = reservedWidthFor(
          entry.target as HTMLElement,
          entry.contentRect.width,
        );
      }
    });
    assistantObserver.observe(assistantEl);
  }
});

// Démonté = route sandbox quittée : plus de handlers valides côté menu,
// plus de session active à afficher.
onBeforeUnmount(() => {
  document.removeEventListener('keydown', onShellKeydown);
  // Garde « mémoire modifiée » retirée : l'IDE démonté ne bloque plus aucune
  // navigation et le rechargement de page n'est plus intercepté.
  retirerGardeRoute?.();
  retirerGardeRoute = null;
  window.removeEventListener('beforeunload', onBeforeUnload);
  clearIdeActions();
  disposeLspClients(props.sandboxName);
  assistantObserver?.disconnect();
  assistantObserver = undefined;
  retirerSaisie?.();
  retirerSaisie = null;
});

// API exposée conservée d'avant : fermer le document d'un chemin (sans
// confirmation — le fichier n'existe plus) et ouvrir une diff. L'aperçu
// Markdown a ses propres points d'entrée (bouton de l'éditeur, menu de
// l'onglet, menu « Affichage » — ide.sdd, Scenario « ouvrir l'aperçu à
// côté ») : plus d'exposition.
defineExpose({ closeFile: closeByPath, openDiff });
</script>

<template>
  <div ref="shellEl" class="ide-shell">
    <!-- Rangée : la coquille à gauche, la colonne d'assistant à droite (les
         deux enfants directs de la rangée — le « Plein largeur » du panneau
         masque la coquille par CSS sans la démonter, shell.sdd). -->
    <div class="ide-shell__body">
      <IdeLayout
        ref="layoutRef"
        :sandbox-name="sandboxName"
        :reserved-right="reservedRight"
        :has-project="projectName !== undefined"
        @toggle-assistant="toggleAssistant"
      >
        <!-- Barre latérale : explorateur et contrôle de code source. -->
        <template #sidebar-files>
          <Explorer />
        </template>
        <template #sidebar-git>
          <GitPanel />
        </template>

        <!-- Lot IDE-C (ide.sdd 0.1.1) : les quatre vues du projet de la
             sandbox — Workflows, Artefacts, Flux, Mémoire. Elles reçoivent
             l'ouvreur injecté `ide-open` (provide ci-dessus) : choisir une
             ressource l'ouvre dans un onglet du centre. -->
        <template #sidebar-workflows>
          <Workflow />
        </template>
        <template #sidebar-artifacts>
          <ArtifactsWidget class="ide-shell__side-widget" :project="projectName" />
        </template>
        <template #sidebar-feed>
          <FeedWidget class="ide-shell__side-widget" :project="projectName" />
        </template>
        <template #sidebar-memory>
          <MemoryWidget class="ide-shell__side-widget" :project="projectName" />
        </template>

        <!-- Centre : rangée de DEUX barres d'onglets (groupes gauche et
             droit — la droite n'est rendue que si elle a des documents),
             fil d'Ariane du document actif, zone des documents (grille d'une
             ou deux colonnes — tous montés, masqués par v-show). -->
        <template #center>
          <div class="ide-shell__center">
            <div class="ide-shell__tab-row">
              <IdeTabs
                class="ide-shell__tab-row-left"
                :documents="leftDocuments"
                :active-id="leftActiveId"
                :dirty="dirty"
                group="left"
                @activate="activate($event)"
                @close="close($event)"
                @close-others="closeOthers($event)"
                @close-all="closeAll()"
                @move="onDocumentMove"
                @preview="requestPreviewFor($event)"
              />
              <IdeTabs
                v-if="rightDocuments.length > 0"
                class="ide-shell__tab-row-right"
                :documents="rightDocuments"
                :active-id="rightActiveId"
                :dirty="dirty"
                group="right"
                @activate="activate($event)"
                @close="close($event)"
                @close-others="closeOthers($event)"
                @close-all="closeAll()"
                @move="onDocumentMove"
                @preview="requestPreviewFor($event)"
              />
            </div>

            <nav
              v-if="active && breadcrumbSegments.length > 0"
              class="ide-shell__breadcrumb"
              aria-label="Emplacement du fichier"
            >
              <template v-for="(segment, index) in breadcrumbSegments" :key="`${index}-${segment}`">
                <span v-if="index > 0" class="ide-shell__breadcrumb-sep" aria-hidden="true">/</span>
                <span class="ide-shell__breadcrumb-part">{{ segment }}</span>
              </template>
            </nav>

            <div
              ref="documentsEl"
              class="ide-shell__documents"
              :class="{ 'ide-shell__documents--split': rightDocuments.length > 0 }"
            >
              <!-- Un conteneur par document du CENTRE — tous montés, l'inactif
                   de son groupe masqué par v-show (jamais v-if : l'état est
                   conservé). Chacun porte sa colonne de grille selon son
                   groupe : un changement de groupe ne remonte JAMAIS le
                   composant. Les terminaux n'en ont pas : leur élément, monté
                   une seule fois (registre du panneau inférieur), est
                   téléporté ici quand son emplacement est un groupe du centre
                   (lot IDE-B2) — il porte alors le `role="tabpanel"` pointé
                   par son onglet. -->
              <div
                v-for="doc in centerDocuments"
                :key="doc.id"
                v-show="isActiveInGroup(doc)"
                class="ide-shell__document"
                :style="gridPlacement(doc.group)"
                role="tabpanel"
                :id="docPanelId(doc.id)"
                :aria-label="doc.title"
              >
                <!-- Bouton « Aperçu » (ide.sdd, Scenario « ouvrir l'aperçu à
                     côté ») : en haut à droite de l'éditeur d'un fichier
                     markdown — ouvre l'aperçu dans l'AUTRE groupe du centre.
                     Pour un autre type de fichier, ni bouton ni entrée de
                     menu d'onglet (garde : `isMarkdownPath`, la même que le
                     modèle). -->
                <button
                  v-if="doc.kind === 'editor' && doc.path !== undefined && isMarkdownPath(doc.path)"
                  type="button"
                  class="ide-shell__preview-button"
                  title="Aperçu Markdown"
                  data-test="ide-preview-button"
                  @click="requestPreviewFor(doc.path)"
                >
                  Aperçu
                </button>
                <Editor
                  v-if="doc.kind === 'editor' && doc.path !== undefined"
                  :path="doc.path"
                  :active="isActiveInGroup(doc)"
                  :line="revealLineFor(doc.path)"
                  :focus-token="previewFocusTokens[doc.id] ?? 0"
                  @dirty="markDirty(doc.id, $event)"
                />
                <DiffView
                  v-else-if="doc.kind === 'diff' && doc.path !== undefined"
                  :path="doc.path"
                  :staged="doc.staged"
                />

                <!-- Mémoire éditée dans l'onglet (ide.sdd, Scenarios
                     « mémoire éditée dans un onglet, sans fenêtre modale » et
                     « enregistrement d'une mémoire ») : `panels/MemoryEditor.vue`
                     — champ Titre + CodeMirror markdown au thème de l'éditeur,
                     enregistrement par `updateMemory` (portée partagée du
                     projet), erreur en `role="alert"`. L'émission `dirty`
                     alimente le point ● et la confirmation de fermeture par le
                     MÊME mécanisme que les éditeurs de fichiers ; l'onglet
                     RESTE ouvert après enregistrement (aucune fermeture
                     automatique). Une lecture en échec affiche une erreur
                     lisible. La prop `active` (onglet visible) fait réclamer
                     `saveActiveFile` à la mémoire active — Ctrl+S et «
                     Enregistrer » visent la mémoire active, jamais un fichier
                     masqué (Scenario « Ctrl+S vise l'onglet actif », même
                     contrat que `Editor.vue`). -->
                <template v-else-if="doc.kind === 'memory'">
                  <ErrorCard
                    v-if="memoryTabs[doc.id]?.status === 'error'"
                    :message="memoryTabs[doc.id]?.message ?? ''"
                  />
                  <MemoryEditor
                    v-else-if="
                      memoryTabs[doc.id]?.status === 'ready' &&
                      memoryTabs[doc.id]?.entry !== null
                    "
                    :id="resourceKey(doc)"
                    :project="projectName ?? ''"
                    :title="memoryTabs[doc.id]?.entry?.title ?? ''"
                    :body="memoryTabs[doc.id]?.entry?.body ?? ''"
                    :active="isActiveInGroup(doc)"
                    @dirty="markDirty(doc.id, $event)"
                    @saved="onMemorySaved(doc.id, $event)"
                  />
                </template>

                <!-- Un artefact choisi : sa page de consultation (la vue porte
                     ses propres états — chargement, introuvable, erreur). -->
                <ArtifactView
                  v-else-if="doc.kind === 'artifact' && projectName !== undefined"
                  :project-name="projectName"
                  :artifact-id="Number(resourceKey(doc))"
                />
                <ErrorCard
                  v-else-if="doc.kind === 'artifact'"
                  message="Aucun projet connu : artefact indisponible"
                />

                <!-- Un run choisi : son détail (la vue porte ses propres
                     états — chargement, purgé, erreur). -->
                <RunDetail v-else-if="doc.kind === 'run'" :run-id="resourceKey(doc)" />

                <!-- Un workflow choisi : consultation/édition dans l'éditeur
                     de workflows. L'enregistrement passe par `updateWorkflow`
                     puis ferme l'onglet ; annuler ferme sans écrire ; une
                     erreur d'enregistrement reste sur l'onglet (prop
                     `error`), une erreur de lecture l'affiche. -->
                <template v-else-if="doc.kind === 'workflow'">
                  <ErrorCard
                    v-if="workflowTabs[doc.id]?.status === 'error'"
                    :message="workflowTabs[doc.id]?.message ?? ''"
                  />
                  <WorkflowEditor
                    v-else-if="workflowTabs[doc.id] !== undefined && workflowTabs[doc.id].status !== 'loading'"
                    :workflow="workflowTabs[doc.id]?.workflow ?? null"
                    :saving="workflowTabs[doc.id]?.status === 'saving'"
                    :error="workflowTabs[doc.id]?.saveError"
                    @save="saveWorkflowTab(doc, $event)"
                    @cancel="close(doc.id)"
                  />
                </template>

                <!-- La santé du code de la sandbox (menu « Affichage » →
                     « Santé du code », Scenario `santé du code en onglet`). -->
                <div v-else-if="doc.kind === 'health'" class="ide-health-doc">
                  <CodeHealthWidget :sandbox="resourceKey(doc)" />
                </div>

                <!-- Les spécifications de la sandbox (menu « Affichage » →
                     « Spécifications », SpecddWidget.sdd, FR-4) : les éléments
                     ouverts dans les specs et le DSD. Le « fichier ouvert » du
                     filtre porte le chemin du DERNIER éditeur actif (il reste
                     disponible quand cet onglet a le focus — ide.sdd 0.2.0). -->
                <div v-else-if="doc.kind === 'specdd'" class="ide-specdd-doc">
                  <SpecddWidget :sandbox="resourceKey(doc)" :project="projectName" :file="lastEditorPath" />
                </div>

                <!-- L'aperçu d'une image du workspace (ide.sdd, Scenario «
                     visualiser une image ») : PNG/JPEG/… (ouvreur de fichier)
                     et SVG (par « Ouvrir l'aperçu », un `.svg` n'étant pas une
                     image matricielle) lus en base64 dans la sandbox et rendus
                     par un `<img>` en URL `data:` (panels/ImagePreview.sdd). -->
                <ImagePreview
                  v-else-if="
                    doc.kind === 'preview' &&
                    doc.path !== undefined &&
                    isImageOrSvgPath(doc.path)
                  "
                  :path="doc.path"
                />

                <!-- L'aperçu Markdown d'un fichier (Scenario « ouvrir l'aperçu
                     à côté ») : rendu à côté de l'éditeur, alimenté par son
                     texte vivant quand l'éditeur est ouvert, sinon par le
                     fichier lu dans la sandbox. -->
                <MarkdownPreview
                  v-else-if="doc.kind === 'preview' && doc.path !== undefined"
                  :path="doc.path"
                />
              </div>
              <!-- Sandbox non démarrée (phase définie ≠ 'Running') : le centre
                   affiche l'état au lieu de l'état vide (ide.sdd « Handles ») ;
                   les documents ouverts, s'il y en a, restent montés. L'état
                   vide compte les documents du CENTRE : un terminal du panneau
                   inférieur n'est pas un onglet du centre. -->
              <p
                v-if="centerDocuments.length === 0 && sandboxNotRunning"
                class="ide-shell__empty"
                role="status"
              >
                Sandbox non démarrée (phase : {{ sandboxPhase }})
              </p>
              <p v-else-if="centerDocuments.length === 0" class="ide-shell__empty">
                Ouvrez un fichier depuis l'explorateur
              </p>
            </div>
          </div>
        </template>

        <!-- Panneau inférieur — UNE SEULE rangée d'en-tête (ide.sdd
             0.1.1-alpha.2, Scenario « le panneau inférieur tient sur une
             rangée ») : les sous-onglets des terminaux vivent dans le slot
             `bottom-tabs` (dans la barre d'`IdeLayout`, à gauche des
             actions), pas au-dessus du panneau. Même structure
             d'accessibilité qu'IdeTabs, ide.sdd « Accessibilité des onglets » :
             le `role="tab"` (titre) et le bouton de fermeture sont FRÈRES — le
             bouton n'est jamais imbriqué dans le rôle tab), au moins un en
             permanence, et « Déplacer dans l'éditeur » au menu contextuel
             (lot IDE-B2). La tablist porte aussi le dépôt des onglets de
             terminaux qui reviennent du centre. -->
        <template #bottom-tabs>
          <div
            ref="terminalTablistRef"
            class="ide-shell__terminal-tabs"
            role="tablist"
            aria-label="Terminaux"
            @keydown="onTerminalTablistKeydown"
            @wheel="onTerminalTabsWheel"
            @dragover.prevent
            @drop="onBottomBarDrop"
          >
            <!-- Un conteneur par terminal du panneau inférieur : le
                 `role="tab"` (titre) et le bouton de fermeture sont FRÈRES
                 (spec « Accessibilité des onglets »). -->
            <ContextMenu
              v-for="(entry, index) in bottomTerminals"
              :key="entry.id"
              :entries="terminalSubTabEntries(entry)"
            >
              <div
                class="ide-shell__terminal-item"
                :data-terminal-id="entry.id"
                draggable="true"
                @dragstart="onTerminalDragStart(entry, $event)"
              >
                <div
                  role="tab"
                  class="ide-shell__terminal-tab"
                  :aria-selected="entry.id === activeTerminalId"
                  :aria-controls="termPanelId(entry.id)"
                  :tabindex="terminalTabIndexFor(index)"
                  @click="activateBottomTerminal(entry.id)"
                >
                  {{ entry.title }}
                </div>
                <button
                  type="button"
                  class="ide-shell__terminal-close"
                  :aria-label="`Fermer ${entry.title}`"
                  :tabindex="entry.id === activeTerminalId ? 0 : -1"
                  @click.stop="closeTerminal(entry.id)"
                >
                  ✕
                </button>
              </div>
            </ContextMenu>
          </div>
        </template>

        <!-- Corps du panneau inférieur : le registre des terminaux (lot
             IDE-B2) monte chaque terminal UNE SEULE FOIS et téléporte son
             élément dans la zone de son emplacement — le corps du panneau
             inférieur, ou la zone des documents du centre. Un déplacement ne
             le remonte jamais : il garde sa connexion /ws/terminal et son
             shell (ide.sdd « Déplacer ne remonte JAMAIS le contenu »). Le
             Teleport n'est monté que lorsque sa cible est rendue ; l'élément
             porte le `role="tabpanel"` pointé par l'onglet de sa zone
             (docPanelId dans le centre, ide-term-<clé> dans le panneau
             inférieur). -->
        <template #bottom-terminal>
          <div id="ide-bottom-terminal-body" ref="bottomBodyEl" class="ide-shell__terminal-body">
            <template v-for="term in terminalDocuments" :key="term.id">
              <Teleport v-if="terminalTarget(term) !== null" :to="terminalTarget(term)!">
                <div
                  v-show="
                    term.group === 'bottom'
                      ? term.id === activeTerminalId
                      : isActiveInGroup(term)
                  "
                  class="ide-shell__terminal"
                  :style="gridPlacement(term.group)"
                  role="tabpanel"
                  :id="term.group === 'bottom' ? termPanelId(term.id) : docPanelId(term.id)"
                  :aria-label="term.title"
                >
                  <!-- `exit` (Close 1000 raison « exit », ide.sdd Scenario « exit
                       ferme le terminal ») : le shell est terminé — IdeShell ferme
                       l'onglet de ce terminal, où qu'il soit. -->
                  <Terminal @exit="onTerminalExit(term.id)" />
                </div>
              </Teleport>
            </template>
          </div>
        </template>

        <!-- Actions du panneau inférieur : nouveau terminal (« + », en fin
             de barre avant le bouton replier/agrandir — ide.sdd 0.1.1-alpha.2
             « le panneau inférieur tient sur une rangée »). L'accès à la vue
             d'ensemble de la sandbox est au menu « Affichage » (action
             `showOverview`, Scenario `vue d'ensemble au menu`). -->
        <template #bottom-actions>
          <button
            type="button"
            class="ide-shell__new-terminal"
            aria-label="Nouveau terminal"
            @click="addTerminalAndExpand"
          >
            +
          </button>
        </template>
      </IdeLayout>

      <!-- Colonne d'assistant (shell.sdd « Montage dans les écrans ») : le
           panneau ne reçoit JAMAIS `open=false` — il rendrait rien et
           détruirait la session ; on le masque par `shown`, le chat reste
           monté une seule fois. -->
      <AssistantPanel
        :open="true"
        :shown="assistantOpen"
        title="Assistant"
        @close="setAssistantOpen(false)"
      >
        <Chat />
      </AssistantPanel>
    </div>
  </div>
</template>

<style scoped>
/* Racine : occupe exactement la fenêtre (contrat ide.sdd « Handles —
   Hauteur »). Couleurs exclusivement par les jetons de theme.css. */
.ide-shell {
  position: relative;
  height: 100%;
  min-height: 0;
  overflow: hidden;
}


/* --- Rangée : coquille + colonne d'assistant (tâche D8) --------------------- */
.ide-shell__body {
  display: flex;
  height: 100%;
  min-height: 0;
  overflow: hidden;
}
/* Racine d'IdeLayout : le nœud racine d'un composant enfant porte l'attribut
   de scope du parent — la coquille prend la largeur restante de la rangée. */
.ide-shell__body > .ide-layout {
  flex: 1 1 auto;
  min-width: 0;
}

/* --- Centre --- */
.ide-shell__center {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  min-width: 0;
}
/* Rangée des DEUX barres d'onglets : la gauche prend la place restante, la
   droite (rendue seulement si elle a des documents) est à sa contenu. */
.ide-shell__tab-row {
  display: flex;
  align-items: stretch;
  min-width: 0;
}
.ide-shell__tab-row-left {
  flex: 1 1 0;
  min-width: 0;
}
.ide-shell__tab-row-right {
  flex: 0 0 auto;
  max-width: 50%;
}
.ide-shell__breadcrumb {
  flex: none;
  display: flex;
  align-items: center;
  gap: 4px;
  height: 22px;
  padding: 0 12px;
  font-size: 11px;
  color: var(--muted);
  border-bottom: 1px solid var(--border);
  overflow: hidden;
  white-space: nowrap;
}
.ide-shell__breadcrumb-sep {
  color: var(--muted);
}
.ide-shell__documents {
  flex: 1;
  position: relative;
  min-height: 0;
  min-width: 0;
  /* Grille d'une colonne par défaut ; deux colonnes quand le groupe droit a
     des documents. Chaque conteneur de document (et l'élément téléporté d'un
     terminal) porte sa `grid-column` selon son groupe. */
  display: grid;
  grid-template-columns: 1fr;
  grid-template-rows: minmax(0, 1fr);
  overflow: hidden;
}
.ide-shell__documents--split {
  grid-template-columns: 1fr 1fr;
}
.ide-shell__document {
  /* Ancre du bouton « Aperçu » (ide.sdd, Scenario « ouvrir l'aperçu à
     côté ») — positionné en haut à droite de l'éditeur markdown. */
  position: relative;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
}
/* Bouton « Aperçu » (ide.sdd, Scenario « ouvrir l'aperçu à côté ») : en haut
   à droite de l'éditeur d'un fichier markdown. Couleurs : jetons de
   `theme.css` seulement (garde `ide.guard.spec.ts`). */
.ide-shell__preview-button {
  position: absolute;
  top: 6px;
  right: 10px;
  z-index: 5;
  padding: 2px 10px;
  border: 1px solid var(--border);
  border-radius: 4px;
  background: var(--surface-2);
  color: var(--muted);
  font-size: 11.5px;
  cursor: pointer;
}
.ide-shell__preview-button:hover {
  border-color: var(--accent);
  color: var(--text);
}
.ide-shell__preview-button:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: -2px;
}
/* Le bouton « Aperçu » ne recouvre pas le panneau de recherche de l'éditeur
   (CodeMirror `search({ top: true })` — panneau en haut, pleine largeur) :
   il se cache tant que le panneau est ouvert ; le replier le fait
   réapparaître. Le sélecteur `:has()` porte sur le panneau rendu par
   CodeMirror dans le conteneur de document. */
.ide-shell__document:has(.cm-panel.cm-search) .ide-shell__preview-button {
  display: none;
}
.ide-shell__empty {
  margin: 0;
  padding: 16px;
  font-size: 13px;
  color: var(--muted);
}

/* --- Panneau inférieur : terminaux --- */
/* Les sous-onglets vivent dans la barre du panneau inférieur (slot
   `bottom-tabs` d'`IdeLayout` — ide.sdd 0.1.1-alpha.2 « le panneau inférieur
   tient sur une rangée ») : pas de bordure propre, la barre porte la sienne.
   La zone des onglets occupe toute la place restante avant « + » et ▼ : elle
   grandit et rétrécit (même vide, toute la zone accepte le dépôt) et défile
   en débordement — « + » et ▼ restent visibles (ide.sdd, Scenario « la barre
   des terminaux reste une cible et ne déborde pas »). */
.ide-shell__terminal-tabs {
  flex: 1;
  /* La barre centre ses enfants : vide, la zone resterait haute de 0 px. */
  align-self: stretch;
  min-height: 28px;
  min-width: 0;
  display: flex;
  align-items: stretch;
  overflow-x: auto;
  scrollbar-width: none;
}
.ide-shell__terminal-tabs::-webkit-scrollbar {
  display: none;
}
.ide-shell__terminal-item {
  display: inline-flex;
  align-items: stretch;
  flex: none;
  border-right: 1px solid var(--border);
}
.ide-shell__terminal-tab {
  display: inline-flex;
  align-items: center;
  flex: none;
  padding: 0 8px;
  border-bottom: 2px solid transparent;
  color: var(--muted);
  font-size: 12px;
  cursor: default;
  user-select: none;
}
.ide-shell__terminal-tab[aria-selected='true'] {
  color: var(--text);
}
/* Liseré de l'onglet actif sur le conteneur, croix comprise (ide.sdd). */
.ide-shell__terminal-item:has(> [aria-selected='true']) {
  background: var(--surface-2);
  box-shadow: inset 0 -2px 0 var(--accent);
}
.ide-shell__terminal-close {
  align-self: center;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  padding: 0 4px;
  background: none;
  border: none;
  color: var(--muted);
  font-size: 10px;
  cursor: pointer;
}
.ide-shell__terminal-close:hover {
  color: var(--err);
}
/* Focus visible (ide.sdd « Accessibilité des onglets »). */
.ide-shell__terminal-tab:focus-visible,
.ide-shell__terminal-close:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: -2px;
}
.ide-shell__side-widget {
  margin: 0 8px;
}
.ide-shell__terminal-body {
  flex: 1;
  /* Le parent (`.ide-layout__bottom-panel`) est un bloc : sans hauteur
     explicite, le corps reste haut de 0 px et le terminal d'une ligne. */
  height: 100%;
  position: relative;
  min-height: 0;
  min-width: 0;
}
.ide-shell__terminal {
  position: absolute;
  inset: 0;
}

/* --- Actions du panneau inférieur --- */
.ide-shell__new-terminal {
  padding: 2px 8px;
  background: none;
  border: 1px solid var(--border);
  border-radius: 4px;
  color: var(--muted);
  font-size: 13px;
  line-height: 1;
  cursor: pointer;
}
.ide-shell__new-terminal:hover {
  color: var(--text);
  border-color: var(--accent);
}

/* Santé du code en onglet (ide.sdd, « marge de la santé du code »). */
.ide-health-doc {
  height: 100%;
  box-sizing: border-box;
  padding: 10px 14px;
  overflow: auto;
}

/* Spécifications en onglet (ide.sdd, « marge des spécifications ») : la même
   marge que celle de la santé du code, défilement dans l'onglet. */
.ide-specdd-doc {
  height: 100%;
  box-sizing: border-box;
  padding: 10px 14px;
  overflow: auto;
}
</style>