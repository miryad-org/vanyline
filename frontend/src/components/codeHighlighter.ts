import type { Extension } from '@codemirror/state';
import { StreamLanguage, syntaxHighlighting } from '@codemirror/language';
import { shell } from '@codemirror/legacy-modes/mode/shell';
import { oneDarkHighlightStyle } from '@codemirror/theme-one-dark';
import { languageExtensionForPath } from './panels/editorLanguage';

/** Alias fence markdown → extension de fichier de l'éditeur (table de
 *  `languageExtensionForPath`). Insensible à la casse : la fence est mise en
 *  minuscules avant lookup (`chatRender.sdd`, Exposes `ChatCodeBlock`). */
const fenceToExtension: Record<string, string> = {
  rust: 'rs',
  typescript: 'ts',
  ts: 'ts',
  tsx: 'tsx',
  javascript: 'js',
  js: 'js',
  jsx: 'jsx',
  python: 'py',
  py: 'py',
  json: 'json',
  yaml: 'yaml',
  yml: 'yml',
  toml: 'toml',
  markdown: 'md',
  md: 'md',
  vue: 'vue',
  rhai: 'rhai',
  hbs: 'hbs',
  handlebars: 'handlebars',
};

/** Fences de shell → mode `shell` de `@codemirror/legacy-modes` (pas de
 *  package `@codemirror/lang-shell` dans l'éditeur, cf. `editorLanguage.ts`). */
const shellFences: ReadonlySet<string> = new Set(['bash', 'sh', 'shell', 'zsh']);

/** Port `vanyline.codeHighlighter` (`chatRender.sdd`, Exposes `ChatCodeBlock`) :
 *  traduit le nom de fence d'un bloc de code en extension CodeMirror — les mêmes
 *  langages que l'éditeur de l'IDE (`languageExtensionForPath`), plus le mode
 *  shell — et fournit le thème de l'éditeur. Fence inconnue ou vide → `null` :
 *  le bloc reste monochrome, jamais d'erreur. */
export const codeHighlighter: { language(fence: string): Extension | null; theme: Extension } = {
  language(fence: string): Extension | null {
    const name = fence.trim().toLowerCase();
    if (name === '') return null;
    if (name === 'dockerfile' || name === 'containerfile') {
      const [ext] = languageExtensionForPath('Dockerfile');
      return ext ?? null;
    }
    if (shellFences.has(name)) return StreamLanguage.define(shell);
    const ext = fenceToExtension[name];
    if (ext === undefined) return null;
    const [language] = languageExtensionForPath(`x.${ext}`);
    return language ?? null;
  },
  // Coloration seule (style de surlignage de `oneDark`) : le thème complet
  // imposerait son fond au bloc de code, qui a déjà le sien (`--surface-2`).
  theme: syntaxHighlighting(oneDarkHighlightStyle),
};