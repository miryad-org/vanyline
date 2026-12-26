import { EditorView, highlightTrailingWhitespace } from '@codemirror/view';
import { syntaxHighlighting } from '@codemirror/language';
import { oneDarkHighlightStyle } from '@codemirror/theme-one-dark';
import type { Extension } from '@codemirror/state';

/**
 * Thème unique de l'éditeur et de la diff de l'IDE
 * (`components/ide.sdd`, Scenario « éditeur fondu dans le thème ») : l'éditeur
 * se fond dans le centre de l'IDE au lieu de porter son propre aplat.
 *
 * Toutes les couleurs viennent des jetons de `theme.css` (`--bg`, `--text`,
 * `--muted`, `--accent`, `--accent-bg`, `--surface-2`, `--border`) — aucun
 * littéral de couleur ici. La nuance de la ligne active passe par `color-mix`
 * AVEC TRANSPARENCE : une couleur opaque peindrait par-dessus la sélection.
 *
 * La seule part de `oneDark` qui reste est sa coloration syntaxique
 * (`oneDarkHighlightStyle`) — jamais son fond, que `EditorView.theme`
 * imposerait à la vue.
 */
export const editorTheme: readonly Extension[] = [
  EditorView.theme(
    {
      // Fond et texte du document : ceux du centre de l'IDE.
      '&': { backgroundColor: 'var(--bg)', color: 'var(--text)' },

      // Gouttière et numéros de ligne.
      '.cm-gutters': {
        backgroundColor: 'var(--bg)',
        color: 'var(--muted)',
        border: 'none',
      },
      '.cm-lineNumbers .cm-gutterElement': { color: 'var(--muted)' },
      '.cm-activeLineGutter': { backgroundColor: 'transparent', color: 'var(--text)' },

      // Ligne active : à peine marquée, en transparence (la sélection reste
      // visible dessus).
      '.cm-activeLine': {
        backgroundColor: 'color-mix(in srgb, var(--text) 6%, transparent)',
      },

      // Sélection et curseur.
      '&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground, .cm-content ::selection': {
        backgroundColor: 'var(--accent-bg)',
      },
      '.cm-cursor, .cm-dropCursor': { borderLeftColor: 'var(--accent)' },

      // Infobulles (diagnostics LSP, auto-complétion) et panneau de recherche.
      '.cm-tooltip': {
        backgroundColor: 'var(--surface-2)',
        color: 'var(--text)',
        border: '1px solid var(--border)',
      },
      '.cm-tooltip-arrow::before': { backgroundColor: 'var(--surface-2)' },
      '.cm-tooltip-autocomplete ul li[aria-selected]': {
        backgroundColor: 'var(--accent-bg)',
        color: 'var(--text)',
      },
      '.cm-panel.cm-search': {
        backgroundColor: 'var(--surface-2)',
        color: 'var(--text)',
        borderColor: 'var(--border)',
      },
      '.cm-panel.cm-search input, .cm-panel.cm-search textarea': {
        backgroundColor: 'var(--bg)',
        color: 'var(--text)',
        border: '1px solid var(--border)',
      },
      '.cm-panel.cm-search button': {
        backgroundColor: 'var(--surface)',
        color: 'var(--text)',
        border: '1px solid var(--border)',
      },
      '.cm-searchMatch': {
        backgroundColor: 'color-mix(in srgb, var(--accent) 25%, transparent)',
      },
      '.cm-searchMatch.cm-searchMatch-selected': {
        backgroundColor: 'color-mix(in srgb, var(--accent) 45%, transparent)',
      },

      // Espaces de fin de ligne (ide.sdd) : fond rouge.
      '.cm-trailingSpace': {
        backgroundColor: 'color-mix(in srgb, var(--err) 45%, transparent)',
      },

      // Pli de bloc : même famille de surfaces.
      '.cm-foldPlaceholder': {
        backgroundColor: 'var(--surface-2)',
        color: 'var(--muted)',
        border: '1px solid var(--border)',
      },
    },
    { dark: true },
  ),
  syntaxHighlighting(oneDarkHighlightStyle),
  highlightTrailingWhitespace(),
];