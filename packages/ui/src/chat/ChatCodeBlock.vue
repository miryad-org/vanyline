<script setup lang="ts">
import { inject, onBeforeUnmount, onMounted, ref, watch } from 'vue';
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

onMounted(() => {
  if (!props.streaming) mountEditor();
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
  destroyEditor();
  if (copyTimer !== null) clearTimeout(copyTimer);
});
</script>

<template>
  <div class="chat-code-block">
    <div class="chat-code-block__header">
      <span v-if="language && !hideLanguage" class="chat-code-block__language">{{ language }}</span>
      <button type="button" class="chat-code-block__copy" @click="copy">
        {{ copied ? 'Copié' : 'Copier' }}
      </button>
    </div>
    <div v-if="streaming" class="chat-code-block__body">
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