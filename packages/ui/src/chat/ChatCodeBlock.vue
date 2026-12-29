<script setup lang="ts">
import { computed, inject, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { Compartment, EditorState, type Extension } from '@codemirror/state';
import { EditorView } from 'codemirror';

/** Port de coloration fourni par l'hôte (`chatRender.sdd`, Exposes `ChatCodeBlock`) :
 *  traduit le nom de la fence en extension CodeMirror (langues de l'éditeur de l'IDE) et
 *  fournit le thème de l'éditeur. Port absent, langue inconnue ou fence vide : code
 *  monochrome, jamais d'erreur (`chatRender.sdd`, Handles « Coloration »). */
interface CodeHighlighterPort {
  language(fence: string): Extension | null;
  theme: Extension;
}

/** Port de rendu de diagrammes fourni par l'hôte (`chatRender.sdd`, Exposes
 *  « Diagrammes ») : rend le source d'un bloc « mermaid » fermé en SVG. Le frontend
 *  partage le rendu de `MermaidWidget` (import paresseux, mode `strict`) ; aucune
 *  dépendance n'est ajoutée à `packages/ui`. Port absent : le bloc reste un bloc de
 *  code (`chatRender.sdd`, Scenario `diagramme_mermaid_en_flux_ou_en_echec`). */
interface DiagramRendererPort {
  render(source: string): Promise<string>;
}

const props = defineProps<{
  code: string;
  language?: string;
  streaming?: boolean;
  /** Masque l'en-tête de langage en gardant le bouton « Copier »
   *  (`chatRender.sdd`, Scenario `détail d'une étape sans second dépliage`) :
   *  le détail d'une étape n'affiche pas de second cadre de langage. Faux par
   *  défaut — le rendu des blocs de code des messages est inchangé. */
  hideLanguage?: boolean;
}>();

const highlighter = inject<CodeHighlighterPort | null>('vanyline.codeHighlighter', null);
const diagramRenderer = inject<DiagramRendererPort | null>('vanyline.diagramRenderer', null);

/** État de la fence du bloc (`chatRender.sdd`, Exposes « Diagrammes » et
 *  Scenario `un_bloc_de_code_recu_en_flux_affiche_son_code`) : fourni par
 *  `ChatMarkdown` — vrai seulement si CE bloc est un « mermaid » dont la fence
 *  est encore ouverte ; les autres blocs suivent le streaming du message.
 *  Port absent (usage autonome : détail d'une étape, tests) : repli sur
 *  `streaming`. */
const blockFenceOpenOf = inject<((code: string, language?: string) => boolean) | null>(
  'chatMarkdownBlockFenceOpen',
  null,
);

/** Le bloc attend-il son diagramme : SA propre fence est-elle encore ouverte ?
 *  Le flux global du message ne fait pas attendre un bloc fermé — seul le bloc
 *  ENCORE OUVERT attend (`chatRender.sdd`, Exposes « Diagrammes »). */
const waitingForFence = computed(() =>
  blockFenceOpenOf === null
    ? (props.streaming ?? false)
    : blockFenceOpenOf(props.code, props.language),
);

const host = ref<HTMLElement | null>(null);
let view: EditorView | null = null;

/** Emplacement de la coloration dans les extensions du view : un changement de
 *  langue reconstruit cette compartment (`reconfigure`) sans recréer le view
 *  (`chatRender.sdd`, Handles « Flux et réactivité »). */
const languageCompartment = new Compartment();

/** Extensions du corps : lecture seule stricte, thème minimal (fond transparent, police
 *  monospace du thème, 12 px, aucune gouttière — le `EditorView` nu n'en a pas), puis la
 *  coloration fournie par le port si celui-ci existe. */
function buildExtensions(): Extension[] {
  const extensions: Extension[] = [
    EditorState.readOnly.of(true),
    EditorView.editable.of(false),
    EditorView.theme({
      '&': { backgroundColor: 'transparent', fontSize: '12px' },
      '.cm-scroller': { fontFamily: 'var(--font-mono)', fontSize: '12px' },
      '.cm-content': { fontFamily: 'var(--font-mono)' },
    }),
  ];
  if (highlighter !== null) {
    const language = highlighter.language(props.language ?? '');
    extensions.push(languageCompartment.of(language ?? []));
    extensions.push(highlighter.theme);
  }
  return extensions;
}

function mountEditor(): void {
  if (view !== null || host.value === null) return;
  view = new EditorView({
    state: EditorState.create({ doc: props.code, extensions: buildExtensions() }),
    parent: host.value,
  });
}

function destroyEditor(): void {
  view?.destroy();
  view = null;
}

// Coût (`chatRender.sdd`, Handles) : tant que le bloc est inachevé il reste un `<pre>`
// simple ; il est promu en `EditorView` à la fermeture, jamais pendant le flux.
// `flush: 'post'` : le conteneur hôte (rendu par le `v-else`) existe déjà quand le
// promoteur s'exécute — pas de race avec le patch du DOM.
watch(
  () => props.streaming,
  (streaming) => {
    if (streaming) {
      destroyEditor();
    } else {
      mountEditor();
    }
  },
  { flush: 'post' },
);

watch(
  () => props.code,
  (code) => {
    if (view === null) return;
    view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: code } });
  },
);

// Handles « Flux et réactivité » (`chatRender.sdd`) : un changement de langue met
// à jour la coloration — la compartment de la coloration est reconfigurée, le
// `EditorView` n'est pas recréé.
watch(
  () => props.language,
  () => {
    if (view === null || highlighter === null) return;
    const language = highlighter.language(props.language ?? '');
    view.dispatch({ effects: languageCompartment.reconfigure(language ?? []) });
  },
);

// Diagrammes (`chatRender.sdd`, Exposes « Diagrammes ») : un bloc « mermaid » fermé
// hors flux est rendu en DIAGRAMME par le port `vanyline.diagramRenderer`. Le cadre
// garde l'en-tête et « Copier » (le source) et bascule entre « Source » et
// « Diagramme ». Port absent ou fence ouverte (`streaming`) : le bloc de code, le
// port n'est jamais appelé (`Scenario diagramme_mermaid_en_flux_ou_en_echec`).
const showSource = ref(false);
const diagramSvg = ref<string | null>(null);
const diagramError = ref<string | null>(null);

const diagramActive = computed(
  () =>
    !waitingForFence.value &&
    (props.language ?? '').trim().toLowerCase() === 'mermaid' &&
    diagramRenderer !== null,
);

/** Génération du rendu en cours : un bloc remplacé (démontage, changement de
 *  langue ou de source) jette le résultat d'un rendu antérieur. */
let diagramGeneration = 0;

async function renderDiagram(): Promise<void> {
  if (diagramRenderer === null) return;
  const generation = (diagramGeneration += 1);
  diagramError.value = null;
  try {
    const svg = await diagramRenderer.render(props.code);
    if (generation !== diagramGeneration) return;
    diagramSvg.value = svg;
    showSource.value = false;
  } catch (err) {
    // Rendu en échec : le bloc de code, plus le message d'erreur (`chatRender.sdd`,
    // Exposes « Diagrammes »). Rien n'est journalisé.
    if (generation !== diagramGeneration) return;
    diagramSvg.value = null;
    diagramError.value = err instanceof Error ? err.message : String(err);
  }
}

function toggleDiagramView(): void {
  showSource.value = !showSource.value;
}

// Le diagramme suit la langue et le source du bloc : rendu à l'activation et à
// chaque changement de source hors flux (un seul appel par mise à jour).
watch(
  [diagramActive, () => props.code],
  ([active], [wasActive]) => {
    if (!active) {
      // Sortie du mode diagramme (langue changée) : le bloc de code reprend sa place.
      if (wasActive && !props.streaming) mountEditor();
      return;
    }
    if (!wasActive) destroyEditor();
    void renderDiagram();
  },
);

onMounted(() => {
  // Seul le bloc ENCORE OUVERT attend (`chatRender.sdd`, Exposes « Diagrammes ») :
  // un bloc fermé — même en flux global du message — est promu immédiatement.
  if (waitingForFence.value) return;
  if (diagramActive.value) void renderDiagram();
  else mountEditor();
});

const copied = ref(false);
let copyTimer: ReturnType<typeof setTimeout> | null = null;

/** Le texte copié est toujours la prop `code`, jamais le contenu du DOM
 *  (`chatRender.sdd`, Handles « Coût »). Rien n'est journalisé. */
async function copy(): Promise<void> {
  try {
    await navigator.clipboard.writeText(props.code);
    copied.value = true;
    if (copyTimer !== null) clearTimeout(copyTimer);
    copyTimer = setTimeout(() => {
      copied.value = false;
      copyTimer = null;
    }, 1500);
  } catch {
    // Presse-papiers refusé (permission, contexte non sécurisé) : pas de retour visible.
  }
}

onBeforeUnmount(() => {
  // Le rendu de diagramme en cours (s'il reste) est jeté : aucun état posé après
  // le démontage.
  diagramGeneration += 1;
  destroyEditor();
  if (copyTimer !== null) clearTimeout(copyTimer);
});
</script>

<template>
  <div class="chat-code-block">
    <div class="chat-code-block__header">
      <span v-if="language && !hideLanguage" class="chat-code-block__language">{{ language }}</span>
      <div class="chat-code-block__actions">
        <!-- Bascule « Source » / « Diagramme » du bloc mermaid rendu
             (`chatRender.sdd`, Exposes « Diagrammes ») : « Copier » reste et copie
             toujours le source. -->
        <button
          v-if="diagramActive"
          type="button"
          class="chat-code-block__copy"
          @click="toggleDiagramView"
        >
          {{ showSource ? 'Diagramme' : 'Source' }}
        </button>
        <button type="button" class="chat-code-block__copy" @click="copy">
          {{ copied ? 'Copié' : 'Copier' }}
        </button>
      </div>
    </div>
    <!-- Le diagramme prime sur le `<pre>` de flux : seul le bloc ENCORE OUVERT
         attend (`chatRender.sdd`, Exposes « Diagrammes ») — un diagramme fermé
         reste un diagramme pendant que la suite du message arrive. -->
    <div v-if="diagramActive" class="chat-code-block__body">
      <!-- Rendu en échec ou vue « Source » : le bloc de code (`chatRender.sdd`,
           Exposes « Diagrammes ») ; pendant le premier rendu, le source aussi. -->
      <pre v-if="showSource || diagramError !== null || diagramSvg === null" class="chat-code-block__pre">{{
        code
      }}</pre>
      <!-- v-html : SVG renvoyé par le port, sanitized côté fournisseur (rendu
           Mermaid partagé en mode `strict`, `MermaidWidget.sdd`). -->
      <div v-else class="chat-code-block__diagram" v-html="diagramSvg"></div>
      <p v-if="diagramError !== null" class="chat-code-block__error" role="alert">{{ diagramError }}</p>
    </div>
    <div v-else-if="streaming" class="chat-code-block__body">
      <pre class="chat-code-block__pre">{{ code }}</pre>
    </div>
    <div v-else ref="host" class="chat-code-block__body chat-code-block__editor"></div>
  </div>
</template>

<style scoped>
.chat-code-block {
  background: var(--surface-2);
  border: 1px solid var(--border);
  border-radius: 6px;
  overflow: hidden;
}

.chat-code-block__header {
  height: 26px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 0 8px;
}

.chat-code-block__language {
  color: var(--muted);
  font-size: 11px;
  font-family: var(--font-mono);
}

.chat-code-block__copy {
  background: none;
  border: none;
  padding: 0;
  color: var(--muted);
  font-size: 11px;
  font-family: inherit;
  cursor: pointer;
}

.chat-code-block__copy:hover {
  color: var(--text);
}

.chat-code-block__actions {
  display: flex;
  align-items: center;
  gap: 12px;
}

.chat-code-block__diagram {
  padding: 8px;
  overflow-x: auto;
}

.chat-code-block__diagram :deep(svg) {
  max-width: 100%;
  height: auto;
}

/* Message d'erreur d'un rendu de diagramme refusé (`chatRender.sdd`, Exposes
   « Diagrammes ») : couleur par jeton du thème, jamais en dur. */
.chat-code-block__error {
  margin: 0;
  padding: 4px 8px 8px;
  color: var(--err);
  font-size: 12px;
  overflow-wrap: anywhere;
}

.chat-code-block__body {
  overflow-x: auto;
}

.chat-code-block__pre {
  margin: 0;
  padding: 8px;
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--text);
  white-space: pre;
}

.chat-code-block__editor :deep(.cm-content) {
  padding: 4px 0;
}
</style>