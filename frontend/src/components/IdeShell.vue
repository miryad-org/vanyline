<script lang="ts">
/**
 * Id du `role="tabpanel"` associé à un terminal (spec `ide.sdd`,
 * « Accessibilité des onglets » : chaque sous-onglet porte `aria-controls`
 * vers son panneau). Préfixe `ide-term-` suivi du numéro de l'id du terminal
 * (`terminal-<n>` → `ide-term-<n>`).
 */
export function termPanelId(id: string): string {
  return id.replace(/^terminal-/, 'ide-term-');
}
</script>

<script setup lang="ts">
// Contrat : ./ide.sdd — sections « Coquille (IdeLayout) », « CENTRE »,
// « Documents (ideDocuments.ts) », « Contrats des provide », « Accessibilité
// des onglets », « Raccourcis », Scenarios `ouvrir_un_fichier`,
// `fermeture_d_un_document_modifie`, `raccourcis_apres_repli` et
// `sandbox_non_demarree` (+ le garde-fou de la spec sur les références à
// l'ancienne bibliothèque de docking).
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
  onBeforeUnmount,
  onMounted,
  provide,
  reactive,
  ref,
  shallowRef,
  useTemplateRef,
  watch,
} from 'vue';
import { RouterLink } from 'vue-router';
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
import { openSandboxWs, SandboxFsClient } from '../api/sandboxWs';
import { getLspClient, disposeLspClients } from '../api/lsp';
import { makeFileChangedHandler, makeFlushRequestHandler } from './panels/editorAutosave';
import { dirRootUri } from './panels/editorLanguage';
import { useIdeDocuments } from './ideDocuments';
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

const fsVersion = ref(0);
function notifyFsChange() { fsVersion.value++; }
provide('fs-version', fsVersion);
provide('notify-fs-change', notifyFsChange);

// --- Documents ouverts du centre (ideDocuments.ts) ------------------------------

const {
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
} = useIdeDocuments();

// Les trois contrats d'IdeShell vers les panneaux (ide.sdd) : les signatures
// d'avant sont conservées — Explorer/GitPanel/lspWorkspace ne changent pas.
provide('get-lsp-client', (toolchain: string, path: string) =>
  getLspClient(props.sandboxName, toolchain, dirRootUri(path), openEditor));
// Handler fourni à Explorer : ouvre (ou active) l'onglet du fichier — un
// document `editor:<chemin>` par fichier, jamais de doublon (ideDocuments.ts).
provide('open-file', openEditor);
// Handler fourni à Explorer : ferme l'éditeur ET la diff d'un chemin s'il est
// ouvert (renommage/suppression côté Explorer — sans confirmation).
provide('close-file', closeByPath);
// Handler fourni au reste de l'IDE : ouvre (ou active) un onglet Diff.
provide('open-diff', openDiff);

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
  },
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

/** Segments du fil d'Ariane : le chemin du document actif, découpé sur `/`. */
const breadcrumbSegments = computed(() => (active.value ? active.value.path.split('/') : []));

// --- Terminaux du panneau inférieur ------------------------------------------------

interface TerminalEntry {
  id: string;
  title: string;
}

/** Toujours au moins un terminal ; ids `terminal-1`, `terminal-2`, … Chaque
 *  instance monte sa propre connexion /ws/terminal (pas d'état partagé). */
const terminals = ref<TerminalEntry[]>([{ id: 'terminal-1', title: 'Terminal' }]);
const activeTerminalId = ref<string>('terminal-1');
let terminalCount = 1;

function addTerminal(): void {
  terminalCount += 1;
  const entry: TerminalEntry = {
    id: `terminal-${terminalCount}`,
    title: `Terminal ${terminalCount}`,
  };
  terminals.value.push(entry);
  activeTerminalId.value = entry.id;
}

/** Ferme un terminal — jamais le dernier (« il y en a toujours au moins un »). */
function closeTerminal(id: string): void {
  if (terminals.value.length <= 1) return;
  const index = terminals.value.findIndex((t) => t.id === id);
  if (index === -1) return;
  terminals.value.splice(index, 1);
  if (activeTerminalId.value === id) {
    const fallback = terminals.value[index] ?? terminals.value[index - 1];
    if (fallback) activeTerminalId.value = fallback.id;
  }
}

/** Racine de la tablist des sous-onglets : sert à focaliser un sous-onglet au
 *  clavier. */
const terminalTablistRef = ref<HTMLElement | null>(null);

/** Roving tabindex (ide.sdd « Accessibilité des onglets ») : seul le
 *  sous-onglet actif est dans l'ordre de tabulation. */
function terminalTabIndexFor(index: number): number {
  const entry = terminals.value[index];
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
  const index = terminals.value.findIndex((t) => t.id === currentId);
  if (index === -1) return;
  const count = terminals.value.length;
  switch (event.key) {
    case 'ArrowRight':
      event.preventDefault();
      focusTerminalTabAt(index + 1);
      activeTerminalId.value = terminals.value[(index + 1) % count].id;
      break;
    case 'ArrowLeft':
      event.preventDefault();
      focusTerminalTabAt(index - 1);
      activeTerminalId.value = terminals.value[(index - 1 + count) % count].id;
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
      activeTerminalId.value = currentId;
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

const { sessionError, ideActions, activeConversationId } = useIdeSession();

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
  showSidebar(tab: 'files' | 'git'): void;
  showBottom(tab: 'terminal' | 'workflows'): void;
} | null>('layoutRef');

onMounted(() => {
  // Raccourcis écoutés sur le `document` tant que l'IDE est monté (ide.sdd
  // « Raccourcis ») : jamais sur la seule racine — un focus tombé sur `body`
  // (repli de la barre latérale dont l'élément focalisé disparaissait) ne
  // doit pas les désactiver (Scenario `raccourcis_apres_repli`). Retiré au
  // démontage (onBeforeUnmount ci-dessous).
  document.addEventListener('keydown', onShellKeydown);

  registerIdeActions({
    closeActiveTab: () => {
      const id = activeId.value;
      if (id) close(id);
    },
    openExplorer: () => layoutRef.value?.showSidebar('files'),
    newTerminal: () => {
      addTerminal();
      layoutRef.value?.showBottom('terminal');
    },
    toggleAssistant,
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
  clearIdeActions();
  disposeLspClients(props.sandboxName);
  assistantObserver?.disconnect();
  assistantObserver = undefined;
});

// API exposée conservée d'avant : fermer le document d'un chemin (sans
// confirmation — le fichier n'existe plus) et ouvrir une diff.
defineExpose({ closeFile: closeByPath, openDiff });
</script>

<template>
  <div ref="shellEl" class="ide-shell">
    <div v-if="sessionError" class="ide-shell__session-error" role="alert">
      {{ sessionError }}
    </div>

    <!-- Rangée : la coquille à gauche, la colonne d'assistant à droite (les
         deux enfants directs de la rangée — le « Plein largeur » du panneau
         masque la coquille par CSS sans la démonter, shell.sdd). -->
    <div class="ide-shell__body">
      <IdeLayout
        ref="layoutRef"
        :sandbox-name="sandboxName"
        :reserved-right="reservedRight"
        @toggle-assistant="toggleAssistant"
      >
        <!-- Barre latérale : explorateur et contrôle de code source. -->
        <template #sidebar-files>
          <Explorer />
        </template>
        <template #sidebar-git>
          <GitPanel />
        </template>

        <!-- Centre : onglets des documents, fil d'Ariane du document actif,
             zone des documents (tous montés, masqués par v-show). -->
        <template #center>
          <div class="ide-shell__center">
            <IdeTabs
              :documents="documents"
              :active-id="activeId"
              :dirty="dirty"
              @activate="activate($event)"
              @close="close($event)"
              @close-others="closeOthers($event)"
              @close-all="closeAll()"
            />

            <nav v-if="active" class="ide-shell__breadcrumb" aria-label="Emplacement du fichier">
              <template v-for="(segment, index) in breadcrumbSegments" :key="`${index}-${segment}`">
                <span v-if="index > 0" class="ide-shell__breadcrumb-sep" aria-hidden="true">/</span>
                <span class="ide-shell__breadcrumb-part">{{ segment }}</span>
              </template>
            </nav>

            <div class="ide-shell__documents">
              <div
                v-for="doc in documents"
                :key="doc.id"
                v-show="doc.id === activeId"
                class="ide-shell__document"
                role="tabpanel"
                :id="docPanelId(doc.id)"
                :aria-label="doc.title"
              >
                <Editor
                  v-if="doc.kind === 'editor'"
                  :path="doc.path"
                  :active="doc.id === activeId"
                  @dirty="markDirty(doc.id, $event)"
                />
                <DiffView v-else :path="doc.path" :staged="doc.staged" />
              </div>
              <!-- Sandbox non démarrée (phase définie ≠ 'Running') : le centre
                   affiche l'état au lieu de l'état vide (ide.sdd « Handles ») ;
                   les documents ouverts, s'il y en a, restent montés. -->
              <p
                v-if="documents.length === 0 && sandboxNotRunning"
                class="ide-shell__empty"
                role="status"
              >
                Sandbox non démarrée (phase : {{ sandboxPhase }})
              </p>
              <p v-else-if="documents.length === 0" class="ide-shell__empty">
                Ouvrez un fichier depuis l'explorateur
              </p>
            </div>
          </div>
        </template>

        <!-- Panneau inférieur — onglet Terminal : sous-onglets (même structure
             d'accessibilité qu'IdeTabs, ide.sdd « Accessibilité des onglets » :
             le `role="tab"` (titre) et le bouton de fermeture sont FRÈRES — le
             bouton n'est jamais imbriqué dans le rôle tab), tous les terminaux
             montés (v-show), au moins un en permanence. -->
        <template #bottom-terminal>
          <div class="ide-shell__terminals">
            <div
              ref="terminalTablistRef"
              class="ide-shell__terminal-tabs"
              role="tablist"
              aria-label="Terminaux"
              @keydown="onTerminalTablistKeydown"
            >
              <!-- Un conteneur par terminal : le `role="tab"` (titre) et le
                   bouton de fermeture sont FRÈRES (spec « Accessibilité des
                   onglets »). -->
              <div
                v-for="(entry, index) in terminals"
                :key="entry.id"
                class="ide-shell__terminal-item"
                :data-terminal-id="entry.id"
              >
                <div
                  role="tab"
                  class="ide-shell__terminal-tab"
                  :aria-selected="entry.id === activeTerminalId"
                  :aria-controls="termPanelId(entry.id)"
                  :tabindex="terminalTabIndexFor(index)"
                  @click="activeTerminalId = entry.id"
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
            </div>
            <div class="ide-shell__terminal-body">
              <div
                v-for="entry in terminals"
                :key="entry.id"
                v-show="entry.id === activeTerminalId"
                class="ide-shell__terminal"
                role="tabpanel"
                :id="termPanelId(entry.id)"
                :aria-label="entry.title"
              >
                <Terminal />
              </div>
            </div>
          </div>
        </template>

        <!-- Panneau inférieur — onglet Workflows. -->
        <template #bottom-workflows>
          <Workflow />
        </template>

        <!-- Actions du panneau inférieur : lien vers la vue d'ensemble de la
             sandbox (ide.sdd « Garde » — les deux écrans restent accessibles
             l'un depuis l'autre) et nouveau terminal. -->
        <template #bottom-actions>
          <RouterLink
            v-if="projectName"
            class="ide-shell__overview-link"
            :to="{ name: 'sandbox-overview', params: { projectName, sandboxName } }"
          >
            Vue d'ensemble
          </RouterLink>
          <button
            type="button"
            class="ide-shell__new-terminal"
            aria-label="Nouveau terminal"
            @click="addTerminal"
          >
            +
          </button>
        </template>
      </IdeLayout>

      <!-- Colonne d'assistant (shell.sdd « Montage dans les écrans ») : le
           panneau ne reçoit JAMAIS `open=false` — il rendrait rien et
           détruirait la session ; on le masque par `v-show`, le chat reste
           monté une seule fois. -->
      <AssistantPanel
        :open="true"
        v-show="assistantOpen"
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

.ide-shell__session-error {
  position: absolute;
  top: 8px;
  right: 8px;
  z-index: 20;
  max-width: 60%;
  padding: 6px 12px;
  background: var(--surface-2);
  color: var(--err);
  border: 1px solid var(--err);
  font-size: 12px;
  border-radius: 6px;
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

/* Lien vers la vue d'ensemble de la sandbox (zone d'actions du panneau
   inférieur). Couleurs exclusivement par les jetons de theme.css. */
.ide-shell__overview-link {
  padding: 2px 8px;
  border: 1px solid var(--border);
  border-radius: 4px;
  color: var(--muted);
  font-size: 12px;
  text-decoration: none;
  white-space: nowrap;
}
.ide-shell__overview-link:hover {
  color: var(--text);
  border-color: var(--accent);
}

/* --- Centre --- */
.ide-shell__center {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  min-width: 0;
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
}
.ide-shell__document {
  position: absolute;
  inset: 0;
}
.ide-shell__empty {
  margin: 0;
  padding: 16px;
  font-size: 13px;
  color: var(--muted);
}

/* --- Panneau inférieur : terminaux --- */
.ide-shell__terminals {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  min-width: 0;
}
.ide-shell__terminal-tabs {
  flex: none;
  display: flex;
  align-items: stretch;
  border-bottom: 1px solid var(--border);
  overflow-x: auto;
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
  border-bottom-color: var(--accent);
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
.ide-shell__terminal-body {
  flex: 1;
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
</style>