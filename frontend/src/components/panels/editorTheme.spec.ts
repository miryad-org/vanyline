/**
 * Tests du thème unique de l'éditeur et de la diff — spec
 * `components/ide.sdd`, Scenario « éditeur fondu dans le thème ».
 *
 * Contrat : le fond et celui de la gouttière sont `--bg` (le même que le centre
 * de l'IDE), les numéros de ligne `--muted`, la ligne active à peine marquée
 * (la sélection reste visible dessus — d'où `color-mix` avec transparence), la
 * sélection `--accent-bg`, le curseur `--accent`, les infobulles et la
 * recherche sur `--surface-2` ; seule la coloration syntaxique vient de
 * `oneDark` (`oneDarkHighlightStyle`), jamais son fond ; ce thème est unique
 * (`panels/editorTheme.ts`), partagé par `Editor` et `DiffView`.
 *
 * Les règles lues sont CELLES QUE CODEMIRROR MONTE RÉELLEMENT : son module de
 * style écrit un `<style>` dans `document.head` (jsdom n'a pas
 * `adoptedStyleSheets`), donc ce sont les règles rendues qui sont vérifiées,
 * pas une copie du source.
 */
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, it } from 'vitest';
import { EditorState } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import { editorTheme } from './editorTheme';

const here = dirname(fileURLToPath(import.meta.url));

interface Mounted {
  /** Règles du module de style du thème partagé, une par ligne. */
  rules: string;
  /** Classe du module de style du thème partagé, posée sur la racine de la vue
   *  (le `&` de `EditorView.theme`) — chaîne vide si elle est introuvable. */
  rootClass: string;
}

/** Corps de la règle dont l'un des sélecteurs vaut exactement `selector`. */
function ruleExact(css: string, selector: string): string {
  const re = /([^{}]+)\{([^}]*)\}/g;
  let match: RegExpExecArray | null;
  while ((match = re.exec(css)) !== null) {
    const selectors = (match[1] ?? '').split(',').map((s) => s.trim());
    if (selectors.includes(selector)) return match[2] ?? '';
  }
  return '';
}

/** Corps de la première règle dont un sélecteur SE TERMINE par `suffix`
 *  (les sélecteurs du thème portent la classe du module devant eux). */
function ruleEnding(css: string, suffix: string): string {
  const re = /([^{}]+)\{([^}]*)\}/g;
  let match: RegExpExecArray | null;
  while ((match = re.exec(css)) !== null) {
    const selectors = (match[1] ?? '').split(',').map((s) => s.trim());
    if (selectors.some((s) => s.endsWith(suffix))) return match[2] ?? '';
  }
  return '';
}

/** Corps de la première règle dont un sélecteur CONTIENT `needle`. */
function ruleFor(css: string, needle: string): string {
  const re = /([^{}]+)\{([^}]*)\}/g;
  let match: RegExpExecArray | null;
  while ((match = re.exec(css)) !== null) {
    if ((match[1] ?? '').includes(needle)) return match[2] ?? '';
  }
  return '';
}

/** Monte une vraie vue CodeMirror avec `editorTheme` et rend les règles que le
 *  module de style du thème partagé a écrites (celles du thème de base de
 *  CodeMirror, qui portent leurs propres couleurs, sont écartées). */
function mountTheme(): Mounted {
  const host = document.createElement('div');
  document.body.append(host);
  const view = new EditorView({
    state: EditorState.create({ doc: 'ligne un\nligne deux\n', extensions: editorTheme }),
    parent: host,
  });
  const css = [...document.head.querySelectorAll('style')]
    .map((style) => style.textContent ?? '')
    .join('\n');
  // La racine porte plusieurs classes de modules (thème de base, thème clair ou
  // sombre, puis le nôtre) : la nôtre est celle qui pose le fond `--bg`.
  const rootClass =
    [...view.dom.classList]
      .filter((name) => !name.startsWith('cm-'))
      .find((name) => ruleExact(css, `.${name}`).includes('var(--bg)')) ?? '';
  const rules = css
    .split('\n')
    .filter((line) => rootClass !== '' && line.includes(`.${rootClass}`))
    .join('\n');
  view.destroy();
  host.remove();
  return { rules, rootClass };
}

/** Lignes de code d'un source (les lignes de commentaire sont écartées). */
function codeLines(source: string): string {
  return source
    .split('\n')
    .filter((line) => {
      const trimmed = line.trim();
      return !trimmed.startsWith('//') && !trimmed.startsWith('/*') && !trimmed.startsWith('*');
    })
    .join('\n');
}

describe('editorTheme.ts — Scenario « éditeur fondu dans le thème »', () => {
  afterEach(() => {
    document.body.innerHTML = '';
  });

  it('le fond de la vue et celui de la gouttière sont --bg', () => {
    const { rules, rootClass } = mountTheme();
    expect(rootClass, 'classe du thème introuvable sur la racine').not.toBe('');

    expect(ruleExact(rules, `.${rootClass}`)).toMatch(/background-color:\s*var\(--bg\)/);
    expect(ruleEnding(rules, '.cm-gutters')).toMatch(/background-color:\s*var\(--bg\)/);
  });

  it('les numéros de ligne sont en --muted', () => {
    const { rules } = mountTheme();

    expect(ruleEnding(rules, '.cm-gutters')).toMatch(/color:\s*var\(--muted\)/);
    expect(ruleFor(rules, '.cm-lineNumbers')).toMatch(/color:\s*var\(--muted\)/);
  });

  it('la ligne active est à peine marquée, en color-mix transparent (la sélection reste visible)', () => {
    const { rules } = mountTheme();

    const active = ruleEnding(rules, '.cm-activeLine');
    expect(active, 'règle .cm-activeLine introuvable').not.toBe('');
    expect(active).toMatch(/background-color:\s*color-mix\(/);
    // Transparence : une couleur opaque peindrait par-dessus la sélection.
    expect(active).toMatch(/transparent/);
    expect(active).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
  });

  it('la sélection est en --accent-bg et le curseur en --accent', () => {
    const { rules } = mountTheme();

    expect(ruleEnding(rules, '.cm-selectionBackground')).toMatch(/background-color:\s*var\(--accent-bg\)/);
    expect(ruleEnding(rules, '.cm-cursor')).toMatch(/border-left-color:\s*var\(--accent\)/);
  });

  it('les infobulles et la recherche sont sur --surface-2', () => {
    const { rules } = mountTheme();

    expect(ruleEnding(rules, '.cm-tooltip')).toMatch(/background-color:\s*var\(--surface-2\)/);
    expect(ruleEnding(rules, '.cm-panel.cm-search')).toMatch(/background-color:\s*var\(--surface-2\)/);
  });

  it('le thème partagé ne porte aucune couleur en dur (jamais le fond de oneDark)', () => {
    const { rules } = mountTheme();

    expect(rules, 'aucune règle du thème partagée montée').not.toBe('');
    for (const line of rules.split('\n')) {
      expect(line).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
      expect(line).not.toMatch(/\brgba?\(/);
    }
  });

  it('seule la coloration syntaxique vient de oneDark (oneDarkHighlightStyle, jamais son fond)', () => {
    const source = codeLines(readFileSync(join(here, 'editorTheme.ts'), 'utf8'));

    expect(source).toMatch(/import\s*\{[^}]*oneDarkHighlightStyle[^}]*\}\s*from\s*'@codemirror\/theme-one-dark'/);
    expect(source).toMatch(/import\s*\{[^}]*syntaxHighlighting[^}]*\}\s*from\s*'@codemirror\/language'/);
    expect(source).toMatch(/syntaxHighlighting\(oneDarkHighlightStyle\)/);
    // Le thème complet (`oneDark`) imposerait son fond : il est absent du code.
    expect(source).not.toMatch(/\boneDark\b(?!Highlight)/);
  });

  it('le thème est unique et partagé par Editor et DiffView', () => {
    for (const name of ['Editor.vue', 'DiffView.vue']) {
      const source = readFileSync(join(here, name), 'utf8');
      expect(source, `${name} n'importe pas le thème partagé`).toMatch(
        /import\s*\{[^}]*editorTheme[^}]*\}\s*from\s*'\.\/editorTheme'/,
      );
      expect(source, `${name} importe encore oneDark`).not.toMatch(/theme-one-dark/);
    }
  });
});

describe('editorTheme — espaces de fin de ligne visibles', () => {
  it('les espaces et tabulations de fin de ligne sont marqués, les autres non', () => {
    const view = new EditorView({
      state: EditorState.create({ doc: 'a b  \nc\t\nd e', extensions: [...editorTheme] }),
      parent: document.body,
    });
    const marked = [...view.dom.querySelectorAll('.cm-trailingSpace')].map((el) => el.textContent);
    expect(marked).toEqual(['  ', '\t']);
    view.destroy();
  });
});

describe('editorTheme — sélection au focus', () => {
  it('la règle au focus est au moins aussi précise que celle de CodeMirror', () => {
    const source = readFileSync(join(here, 'editorTheme.ts'), 'utf8');
    expect(source).toContain('&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground');
  });
});
