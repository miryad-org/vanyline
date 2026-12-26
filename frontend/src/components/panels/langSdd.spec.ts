/**
 * Tests du mode `.sdd` — spec `components/panels/editorLanguage.sdd`,
 * Scenarios `sections_sdd` et `contenu_sdd` (+ Must « colorer les fichiers
 * `.sdd` comme l'extension VS Code SpecDD : mêmes règles de découpage et
 * mêmes couleurs, jetons `--sdd-*` de `theme.css`, aucun littéral de couleur
 * dans le mode).
 *
 * Le découpage reproduit `sdd.tmLanguage.json` de l'extension SpecDD : titres
 * de section par famille, commentaires `^\s*#`, continuations ≥ 4 espaces,
 * marqueurs de tâches à 2 espaces seulement dans `Tasks`, étapes
 * `Given/When/Then/And/But` hors `Tasks`, puis les règles en ligne (code,
 * `\@` échappé, chemins, références `@nom`, identifiants `#12`).
 */
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { StringStream } from '@codemirror/language';
import type { Tag } from '@lezer/highlight';
import { languageExtensionForPath } from './editorLanguage';
import { sddHighlightStyle, sddMode, sddTags } from './langSdd';
import type { SddState } from './langSdd';

const here = dirname(fileURLToPath(import.meta.url));

interface Tok {
  text: string;
  tag: string | null;
}

/** Tokenise une ligne avec `state` partagé entre les lignes (cas multi-lignes),
 *  comme le conducteur de `StreamLanguage` : `stream.start` remis à la
 *  position courante avant chaque appel. Les tokens adjacents de même tag
 *  sont fusionnés (le mode découpe fin, l'affichage non). */
function tokenizeLine(line: string, state: SddState): Tok[] {
  const stream = new StringStream(line, 4, 2);
  const out: Tok[] = [];
  while (!stream.eol()) {
    stream.start = stream.pos;
    const before = stream.pos;
    const tag = sddMode.token(stream, state);
    if (stream.pos === before) break; // le mode doit toujours avancer
    out.push({ text: stream.current(), tag });
  }
  return out;
}

function tokenizeDoc(text: string): Tok[][] {
  const state = sddMode.startState!(0);
  return text.split('\n').map((line) => {
    const merged: Tok[] = [];
    for (const t of tokenizeLine(line, state)) {
      const last = merged[merged.length - 1];
      if (last && last.tag === t.tag) last.text += t.text;
      else merged.push({ ...t });
    }
    return merged;
  });
}

function tokenize(line: string): Tok[] {
  return tokenizeDoc(line)[0] ?? [];
}

/** Spec de style portant `tag` (chaque spec du mode porte un tag unique). */
function styleOf(tag: Tag): Record<string, unknown> | undefined {
  return sddHighlightStyle.specs.find((s) => s.tag === tag) as
    | Record<string, unknown>
    | undefined;
}

describe('sddMode — startState', () => {
  it('hors section Tasks, aucune valeur de titre en cours', () => {
    expect(sddMode.startState!(0)).toEqual({ inTasks: false, inHeaderValue: false, code: 'none' });
  });
});

describe('sddMode — Scenario sections_sdd', () => {
  it.each([
    ['Spec: Editor language', 'titleMeta'],
    ['Platform: TypeScript/CodeMirror 6', 'titleMeta'],
    ['Purpose:', 'titleSection'],
    ['Structure:', 'titleSection'],
    ['Owns:', 'titleSection'],
    ['References:', 'titleSection'],
    ['Depends on:', 'titleSection'],
    ['Done when:', 'titleSection'],
    ['Example:', 'titleSection'],
    ['Scenario: chemin_ansible', 'titleSection'],
    ['Tasks:', 'titleSection'],
    ['Can modify: ../x', 'titlePositive'],
    ['Can read: ./x', 'titlePositive'],
    ['Exposes:', 'titlePositive'],
    ['Accepts:', 'titlePositive'],
    ['Returns:', 'titlePositive'],
    ['Handles:', 'titlePositive'],
    ['Must not: faire ci', 'titleNegative'],
    ['Forbids:', 'titleNegative'],
    ['Raises:', 'titleNegative'],
    ['Must:', 'required'],
  ])('titre « %s » → %s', (line, tag) => {
    expect(tokenize(line)[0]).toEqual({ text: line.split(':')[0], tag });
  });

  it('la valeur d\'un titre reste brute (pas de code/chemin coloré)', () => {
    // Règle tmLanguage : la valeur du `begin` est `string.unquoted`, jamais
    // passée par les règles en ligne.
    expect(tokenize('Owns: ./langSdd.ts `x`')).toEqual([
      { text: 'Owns', tag: 'titleSection' },
      { text: ': ./langSdd.ts `x`', tag: null },
    ]);
  });

  it('un titre n\'est reconnu qu\'en début de ligne, colonne 0', () => {
    expect(tokenize('  Owns: x').every((t) => t.tag === null)).toBe(true);
    // Nom inconnu terminant par `:` → pas un titre.
    expect(tokenize('Foo: bar').every((t) => t.tag === null)).toBe(true);
    // `Musts:` n'est pas `Must:` (le `:` doit suivre immédiatement le nom).
    expect(tokenize('Musts: x').every((t) => t.tag === null)).toBe(true);
  });

  it('Tasks: allume l\'état de section, un autre titre l\'éteint', () => {
    const lines = tokenizeDoc('Tasks:\nMust:');
    expect(lines[0]?.[0]?.tag).toBe('titleSection');
    expect(lines[1]?.[0]?.tag).toBe('required');
  });
});

describe('sddMode — Scenario contenu_sdd', () => {
  it.each(['# commentaire', '   # indenté'])('%s → comment', (line) => {
    expect(tokenize(line)).toEqual([{ text: line, tag: 'comment' }]);
  });

  it('continuation : 4 espaces ou plus, toute la ligne (chemins et symboles compris)', () => {
    expect(tokenize('    texte ./x @ref `code`')).toEqual([
      { text: '    texte ./x @ref `code`', tag: 'continuation' },
    ]);
  });

  it.each(['Given', 'When', 'Then', 'And', 'But'])('à 2 espaces, %s → required', (kw) => {
    expect(tokenize(`  ${kw} chose`)[0]).toEqual({ text: `  ${kw}`, tag: 'required' });
  });

  it('étape : le mot suivi d\'une autre lettre n\'est pas une étape', () => {
    // `(?=\s|$)` du tmLanguage : `Givens` n'est pas `Given`.
    expect(tokenize('  Givens pas une étape').every((t) => t.tag === null)).toBe(true);
  });

  it('dans Tasks : [x] [ ] [!] [?] [-] et marqueur inconnu', () => {
    const parsed = tokenizeDoc(
      [
        'Tasks:',
        '  [x] fait',
        '  [ ] à faire',
        '  [!] bloqué',
        '  [?] incertain',
        '  [-] ignoré',
        '  [zzz] inconnu',
      ].join('\n'),
    );
    expect(parsed[1]?.[0]).toEqual({ text: '  [x]', tag: 'positive' });
    expect(parsed[2]?.[0]).toEqual({ text: '  [ ]', tag: 'section' });
    expect(parsed[3]?.[0]).toEqual({ text: '  [!]', tag: 'negative' });
    expect(parsed[4]?.[0]).toEqual({ text: '  [?]', tag: 'meta' });
    expect(parsed[5]?.[0]).toEqual({ text: '  [-]', tag: 'skipped' });
    expect(parsed[6]?.[0]).toEqual({ text: '  [zzz]', tag: 'negative' });
  });

  it('dans Tasks : [x] non terminé en fin de ligne → marqueur invalide', () => {
    const parsed = tokenizeDoc('Tasks:\n  [x');
    expect(parsed[1]?.[0]).toEqual({ text: '  [x', tag: 'negative' });
  });

  it('hors Tasks : [x] n\'est pas un marqueur', () => {
    const parsed = tokenizeDoc('Must:\n  [x] pas un marqueur');
    expect(parsed[1]?.every((t) => t.tag === null)).toBe(true);
  });

  it('dans Tasks : l\'identifiant #7 après le marqueur est required', () => {
    const parsed = tokenizeDoc('Tasks:\n  [x] #7 fait');
    expect(parsed[1]).toEqual([
      { text: '  [x]', tag: 'positive' },
      { text: ' ', tag: null },
      { text: '#7', tag: 'required' },
      { text: ' fait', tag: null },
    ]);
  });

  it('code entre accents graves → code', () => {
    expect(tokenize('vois `le code` ici')).toEqual([
      { text: 'vois ', tag: null },
      { text: '`', tag: 'continuation' },
      { text: 'le code', tag: 'code' },
      { text: '`', tag: 'continuation' },
      { text: ' ici', tag: null },
    ]);
  });

  it('accent grave non refermé sur la ligne → brut', () => {
    expect(tokenize('un `ferme').every((t) => t.tag === null)).toBe(true);
  });

  it.each([
    ['voit ./src/x.rs ici', './src/x.rs'],
    ['voit ../monter ici', '../monter'],
    ['/srv/data', '/srv/data'],
    ['mode ./langSdd.ts', './langSdd.ts'],
  ])('chemin %s → path souligné', (line, path) => {
    expect(tokenize(line).some((t) => t.tag === 'path' && t.text === path)).toBe(true);
  });

  it('chemin sans frontière (millet de mot) → brut', () => {
    expect(tokenize('et./x').every((t) => t.tag === null)).toBe(true);
  });

  it('référence @nom → symbol', () => {
    expect(tokenize('@monAgent référence')).toEqual([
      { text: '@monAgent', tag: 'symbol' },
      { text: ' référence', tag: null },
    ]);
  });

  it('point final d\'une phrase : le `.` ne fait pas partie de la référence', () => {
    expect(tokenize('réf @foo.')[1]).toEqual({ text: '@foo', tag: 'symbol' });
  });

  it('\\@ échappé : pas une référence', () => {
    expect(tokenize('voir \\@echappé ici').every((t) => t.tag === null)).toBe(true);
  });

  it('adresse courriel : le @ preceded d\'une lettre n\'est pas une référence', () => {
    expect(tokenize('contact a@b.com').every((t) => t.tag === null)).toBe(true);
  });

  it('identifiant #12 en milieu de ligne → required', () => {
    expect(tokenize('voir #12 ici')).toEqual([
      { text: 'voir ', tag: null },
      { text: '#12', tag: 'required' },
      { text: ' ici', tag: null },
    ]);
  });

  it('#12 suivi d\'une lettre → brut ; #12 en début de ligne → commentaire', () => {
    expect(tokenize('voir #12x ici').every((t) => t.tag === null)).toBe(true);
    // Règle tmLanguage : `comments` (`^\s*#`) passe avant les règles en ligne.
    expect(tokenize('#12 dans le texte')[0]?.tag).toBe('comment');
  });
});

describe('sddHighlightStyle — couleurs et décorations', () => {
  it('aucun littéral de couleur : toutes les couleurs sont var(--sdd-*)', () => {
    expect(sddHighlightStyle.specs.length).toBeGreaterThan(0);
    for (const spec of sddHighlightStyle.specs) {
      expect(String((spec as { color?: string }).color)).toMatch(/^var\(--sdd-/);
    }
  });

  it('titres de section en gras, chacun dans la couleur de sa famille', () => {
    const expected: Array<[Tag, string]> = [
      [sddTags.titleMeta, 'var(--sdd-meta)'],
      [sddTags.titleSection, 'var(--sdd-section)'],
      [sddTags.titlePositive, 'var(--sdd-positive)'],
      [sddTags.titleNegative, 'var(--sdd-negative)'],
    ];
    for (const [tag, color] of expected) {
      expect(styleOf(tag)?.fontWeight).toBe('bold');
      expect(styleOf(tag)?.color).toBe(color);
    }
  });

  it('required (Must, Given/When…, #12) : gras sur --sdd-required', () => {
    expect(styleOf(sddTags.required)?.fontWeight).toBe('bold');
    expect(styleOf(sddTags.required)?.color).toBe('var(--sdd-required)');
  });

  it('marqueurs et reste du corpus', () => {
    expect(styleOf(sddTags.positive)?.color).toBe('var(--sdd-positive)');
    expect(styleOf(sddTags.section)?.color).toBe('var(--sdd-section)');
    expect(styleOf(sddTags.negative)?.color).toBe('var(--sdd-negative)');
    expect(styleOf(sddTags.meta)?.color).toBe('var(--sdd-meta)');
    expect(styleOf(sddTags.comment)?.color).toBe('var(--sdd-comment)');
    expect(styleOf(sddTags.continuation)?.color).toBe('var(--sdd-continuation)');
    expect(styleOf(sddTags.code)?.color).toBe('var(--sdd-code)');
    expect(styleOf(sddTags.symbol)?.color).toBe('var(--sdd-symbol)');
  });

  it('[-] en italique sur --sdd-comment ; commentaire # non italique', () => {
    expect(styleOf(sddTags.skipped)?.fontStyle).toBe('italic');
    expect(styleOf(sddTags.skipped)?.color).toBe('var(--sdd-comment)');
    expect(styleOf(sddTags.comment)?.fontStyle).toBeUndefined();
  });

  it('chemins : --sdd-positive souligné', () => {
    expect(styleOf(sddTags.path)?.color).toBe('var(--sdd-positive)');
    expect(styleOf(sddTags.path)?.textDecoration).toBe('underline');
  });
});

describe('branchement .sdd', () => {
  it('.sdd → langage ET coloration du style sdd (deux extensions)', () => {
    expect(languageExtensionForPath('spec.sdd')).toHaveLength(2);
    expect(languageExtensionForPath('a/b/c.SDD')).toHaveLength(2);
  });

  it("editorLanguage.ts branche syntaxHighlighting(sddHighlightStyle) pour .sdd", () => {
    const source = readFileSync(join(here, 'editorLanguage.ts'), 'utf8');
    expect(source).toMatch(/syntaxHighlighting\(sddHighlightStyle\)/);
  });

  it('theme.css déclare les jetons --sdd-* avec les couleurs de la spec', () => {
    const css = readFileSync(join(here, '..', '..', 'theme.css'), 'utf8');
    const expected: Record<string, string> = {
      '--sdd-meta': '#7A004B',
      '--sdd-section': '#58A6FF',
      '--sdd-positive': '#22863A',
      '--sdd-negative': '#D32F2F',
      '--sdd-required': '#B26A00',
      '--sdd-comment': '#6E7781',
      '--sdd-continuation': '#7A828E',
      '--sdd-code': '#3A6EA5',
      '--sdd-symbol': '#9B59D0',
    };
    for (const [token, value] of Object.entries(expected)) {
      expect(css).toMatch(new RegExp(`${token}:\\s*${value}`, 'i'));
    }
  });
});