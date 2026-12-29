<script setup lang="ts">
import { computed, onErrorCaptured, provide, ref } from 'vue';
import { Markdown } from '@comark/vue';
import ChatMarkdownPre from './ChatMarkdownPre.vue';
import ChatMarkdownTable from './ChatMarkdownTable.vue';
import ChatMarkdownLink from './ChatMarkdownLink.vue';
import { containsClosedFenceContent, hasOpenFence } from './markdownFence';

/** Rendu markdown d'une partie `text` d'un message de chat
 *  (`chatRender.sdd`, Exposes `ChatMarkdown`). Aucun plugin n'est activé :
 *  `registerDefaultPlugins: false` écarte notamment le plugin `html` de comark
 *  (activé par défaut depuis 0.6.x) — le HTML brut dans le texte reste du texte
 *  échappé (Handles « Sécurité »). Le setup du composant `Markdown` étant async,
 *  il vit sous `<Suspense>` : tant que le premier parse n'a pas abouti, ou si
 *  son parse échoue, le texte brut s'affiche (Handles « Premier rendu et échec
 *  du parse »). */
const props = defineProps<{
  text: string;
  streaming?: boolean;
}>();

// `streaming` du bloc de code (`chatRender.sdd`, Handles « Coût » et « Flux ») :
// injecté par ChatMarkdownPre. Un bloc ne reste en `<pre>` simple que tant qu'une
// fence est ouverte dans le texte ET que le tour est en flux ; dès que la
// dernière fence se ferme — ou à la fin du tour — il est promu en `EditorView`
// sans attendre la fin du tour (Handles « Coût »).
provide(
  'chatMarkdownStreaming',
  computed(() => (props.streaming ?? false) && hasOpenFence(props.text)),
);

// Diagrammes (`chatRender.sdd`, Exposes « Diagrammes » et Scenario
// `un_bloc_de_code_recu_en_flux_affiche_son_code`) : SEUL le bloc « mermaid »
// ENCORE OUVERT attend — un diagramme fermé reste un diagramme (rendu une
// fois, choix « Source » gardé) pendant que la suite du message arrive.
// L'analyse markdown est asynchrone : le code d'un bloc est en retard sur
// `props.text`. On ne déduit PAS le retard (l'ancien test « le contenu du
// bloc est la fin du texte » jugeait le bloc fermé à tort et rendait des
// sources partiels — défaut vu le 2026-12-29) : en `streaming`, le rendu
// n'est autorisé que si le code est exactement le contenu d'une fence
// FERMÉE trouvée dans le texte (`containsClosedFenceContent`, Scenario
// `diagramme_recu_par_fragments`).
// L'attente ne concerne QUE les blocs « mermaid » : `containsClosedFenceContent`
// ne reconnaît que la forme fence standard — pas le code indenté sans fence,
// les citations, les listes ni les fins de ligne CRLF (Scenario
// `un_bloc_de_code_recu_en_flux_affiche_son_code` : ces blocs restaient vides
// après la fin du flux). Tout autre bloc suit le streaming du message et se
// monte quand il se termine (`code_en_flux_inacheve`).
function blockFenceOpen(code: string, language?: string): boolean {
  if (!(props.streaming ?? false)) return false;
  if ((language ?? '').trim().toLowerCase() !== 'mermaid') return false;
  // Bloc vide (ligne de fence seule) : repli sur l'attente — comportement global.
  if (code === '') return true;
  return !containsClosedFenceContent(props.text, code);
}

provide('chatMarkdownBlockFenceOpen', blockFenceOpen);

// Échec du parse (`chatRender.sdd`, Handles « Premier rendu et échec du parse ») :
// un texte que le markdown ne sait pas rendre s'affiche en texte brut, jamais un
// message vide. `onErrorCaptured` interrompt la propagation (retourne `false`).
const parseFailed = ref(false);
onErrorCaptured(() => {
  parseFailed.value = true;
  return false;
});

// Balises remplacées : blocs de code → cadre ChatCodeBlock, tableaux →
// conteneur défilant, liens → schémas refusés rendus en texte seul.
const components = {
  pre: ChatMarkdownPre,
  table: ChatMarkdownTable,
  a: ChatMarkdownLink,
};

// Markdown brut seulement : aucun plugin par défaut (dont `html`), `autoClose`
// (réglé par défaut à vrai) gère les blocs inachevés pendant le flux.
const options = { registerDefaultPlugins: false };
</script>

<template>
  <div class="chat-markdown">
    <div v-if="parseFailed" class="chat-markdown__plain">{{ text }}</div>
    <Suspense v-else>
      <Markdown :value="text" :streaming="streaming" :components="components" :options="options" />
      <template #fallback>
        <div class="chat-markdown__plain">{{ text }}</div>
      </template>
    </Suspense>
  </div>
</template>

<style scoped>
/* Feuille « prose » du chat (`chatRender.sdd`, Handles « Densité ») : corps
   13 px, interligne 1,5. Couleurs exclusivement par jetons de theme.css. */
.chat-markdown {
  font-size: 13px;
  line-height: 1.5;
  color: var(--text);
}

/* Texte brut avant le parse ou en cas d'échec du parse (`chatRender.sdd`,
   Handles « Premier rendu et échec du parse ») : même densité que la prose.
   La marge des blocs de prose (0 0 8 px) est déjà annulée par les règles
   premier/dernier enfant ci-dessous : le texte brut est le contenu unique. */
.chat-markdown__plain {
  white-space: pre-wrap;
  margin: 0;
}

.chat-markdown :deep(h1) {
  font-size: 15px;
  font-weight: 700;
  margin: 0 0 8px;
}

.chat-markdown :deep(h2) {
  font-size: 14px;
  font-weight: 700;
  margin: 0 0 8px;
}

.chat-markdown :deep(h3) {
  font-size: 13px;
  font-weight: 700;
  margin: 0 0 8px;
}

.chat-markdown :deep(h4) {
  font-size: 13px;
  font-weight: 700;
  margin: 0 0 8px;
}

.chat-markdown :deep(p) {
  margin: 0 0 8px;
}

/* Le reset de Tailwind retire puces et marge : on les remet. */
.chat-markdown :deep(ul) {
  list-style: disc;
  padding-left: 20px;
  margin: 0 0 8px;
}

.chat-markdown :deep(ol) {
  list-style: decimal;
  padding-left: 20px;
  margin: 0 0 8px;
}

.chat-markdown :deep(blockquote) {
  margin: 0 0 8px;
  padding-left: 8px;
  border-left: 3px solid var(--border);
  color: var(--muted);
}

/* Code en ligne : les blocs fencés sont remplacés par ChatCodeBlock (composant
   `pre`) et ne produisent aucun élément `<code>` dans le DOM — ce sélecteur ne
   vise donc que le code en ligne. */
.chat-markdown :deep(code) {
  background: var(--surface-2);
  padding: 1px 4px;
  border-radius: 4px;
  font-family: var(--font-mono);
  font-size: 12px;
}

.chat-markdown :deep(hr) {
  border: none;
  border-top: 1px solid var(--border);
  margin: 8px 0;
}

.chat-markdown :deep(a) {
  color: var(--accent);
}

/* Pas de marge au-dessus du premier bloc ni au-dessous du dernier. */
.chat-markdown :deep(*:first-child) {
  margin-top: 0;
}

.chat-markdown :deep(*:last-child) {
  margin-bottom: 0;
}
</style>