<script setup lang="ts">
// MarkdownWidget.sdd — widget `markdown` : rend le texte de `config.text` en markdown,
// SANS HTML brut (`html: false` : le balisage est échappé, jamais interprété). Les liens
// sont ouverts dans un nouvel onglet avec `rel="noopener noreferrer"` ; aucune image n'est
// chargée — une image est remplacée par son texte alternatif. markdown-it est une
// dépendance locale en import statique (légère ; la contrainte de morceau séparé ne vise
// que echarts et mermaid). La grammaire est fermée : `{ text }` seul (miroir du
// `markdown_schema` de miryad-core).

import { computed } from 'vue';
import MarkdownIt from 'markdown-it';

/** Configuration validée : `{ text }` ou son refus, sans jamais citer la valeur. */
type ParsedMarkdown = { ok: true; text: string } | { ok: false; message: string };

const props = defineProps<{
  /** Configuration déclarative `{ text }` — champ seul, requis. */
  config?: unknown;
}>();

/** Grammaire fermée de `markdown` (miroir de `markdown_schema`) : `text` requis, chaîne,
 *  aucune autre clé. */
function parseMarkdown(config: unknown): ParsedMarkdown {
  if (config === null || typeof config !== 'object' || Array.isArray(config)) {
    return { ok: false, message: 'Configuration hors contrat : objet attendu.' };
  }
  const obj = config as Record<string, unknown>;
  for (const key of Object.keys(obj)) {
    if (key !== 'text') {
      return { ok: false, message: 'Configuration hors contrat : clé inconnue.' };
    }
  }
  if (typeof obj.text !== 'string') {
    return { ok: false, message: 'Configuration hors contrat : « text » (chaîne) manquant.' };
  }
  return { ok: true, text: obj.text };
}

const parsed = computed<ParsedMarkdown>(() => parseMarkdown(props.config));

/** markdown-it avec HTML brut désactivé : le balisage du texte est échappé, jamais
 *  interprété. Les URL `javascript:`, `data:` et `vbscript:` sont refusées par markdown-it
 *  lui-même (rendues en texte brut). */
const markdown = new MarkdownIt({ html: false });

// Liens : nouvel onglet, sans accès à l'opérant (`noopener noreferrer`).
markdown.renderer.rules.link_open = (tokens, idx, options, _env, self) => {
  const token = tokens[idx];
  if (token !== undefined) {
    token.attrSet('target', '_blank');
    token.attrSet('rel', 'noopener noreferrer');
  }
  return self.renderToken(tokens, idx, options);
};

/** Aucune image n'est chargée : chaque `<img>` produit par markdown-it est remplacé par
 *  son texte alternatif — rien n'est jamais téléchargé. */
function replaceImages(html: string): string {
  const doc = new DOMParser().parseFromString(html, 'text/html');
  for (const img of doc.querySelectorAll('img')) {
    img.replaceWith(doc.createTextNode(img.getAttribute('alt') ?? ''));
  }
  return doc.body.innerHTML;
}

const rendered = computed<string>(() => {
  const p = parsed.value;
  if (!p.ok) return '';
  return replaceImages(markdown.render(p.text));
});
</script>

<template>
  <div class="markdown-widget" data-widget="markdown">
    <div v-if="!parsed.ok" data-test="markdown-error" class="markdown-widget__error" role="alert">
      {{ parsed.message }}
    </div>
    <!-- `rendered` vient de markdown-it (`html: false` : balisage brut échappé, URL
         dangereuses refusées), avec images remplacées par leur texte alternatif et liens
         `target`/`rel` — aucun HTML brut du texte ne peut atteindre ce nœud. -->
    <div v-else data-test="markdown" class="markdown-widget__body" v-html="rendered"></div>
  </div>
</template>

<style scoped>
.markdown-widget {
  min-width: 0;
  height: 100%;
  overflow: auto;
}

.markdown-widget__body {
  font-size: 14px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.markdown-widget__body :deep(a) {
  color: var(--accent, #4c6ef5);
  text-decoration: underline;
}

.markdown-widget__error {
  padding: 12px;
  color: var(--err, #cf222e);
  font-size: 13px;
  overflow-wrap: anywhere;
}
</style>