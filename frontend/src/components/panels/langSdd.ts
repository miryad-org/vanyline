/**
 * Mode `.sdd` pour l'éditeur CodeMirror — spec
 * `components/panels/editorLanguage.sdd` (Must sur `.sdd`, Scenarios
 * `sections_sdd` et `contenu_sdd`).
 *
 * Reproduit le découpage de `sdd.tmLanguage.json` de l'extension VS Code
 * SpecDD (même référence « mêmes règles de découpage » du Must) : titres de
 * section par famille, commentaires `^\s*#`, continuations ≥ 4 espaces,
 * marqueurs de tâches à 2 espaces seulement dans `Tasks`, étapes
 * `Given/When/Then/And/But` hors `Tasks`, puis les règles en ligne (code
 * entre accents graves, `\@` échappé, chemins, références `@nom`,
 * identifiants `#12`). Les couleurs vivent dans le `HighlightStyle`
 * (`sddHighlightStyle`), toutes en jetons `var(--sdd-*)` de `theme.css` —
 * aucun littéral de couleur dans ce fichier.
 */
import { HighlightStyle, type StreamParser, type StringStream } from '@codemirror/language';
import { Tag } from '@lezer/highlight';

/** Jetons propres au mode `.sdd` : `Tag.define()` sans parent — le thème
 *  global (`oneDark`) ne les connaît pas, seule `sddHighlightStyle` les
 *  colore. Le nom retourné par `token()` est la clé ici (voir `tokenTable`). */
export const sddTags = {
  /** Titres `Spec`/`Platform` — gras, `--sdd-meta`. */
  titleMeta: Tag.define('sddTitleMeta'),
  /** Titres `Purpose`…`Tasks` — gras, `--sdd-section`. */
  titleSection: Tag.define('sddTitleSection'),
  /** Titres `Can modify`…`Handles` — gras, `--sdd-positive`. */
  titlePositive: Tag.define('sddTitlePositive'),
  /** Titres `Must not`/`Forbids`/`Raises` — gras, `--sdd-negative`. */
  titleNegative: Tag.define('sddTitleNegative'),
  /** `Must`, étapes `Given/When/Then/And/But`, identifiants `#12` — gras,
   *  `--sdd-required`. */
  required: Tag.define('sddRequired'),
  /** Marqueur `[x]` de tâche — `--sdd-positive`. */
  positive: Tag.define('sddPositive'),
  /** Marqueur `[ ]` de tâche — `--sdd-section`. */
  section: Tag.define('sddSection'),
  /** Marqueur `[!]` et tout marqueur inconnu — `--sdd-negative`. */
  negative: Tag.define('sddNegative'),
  /** Marqueur `[?]` — `--sdd-meta`. */
  meta: Tag.define('sddMeta'),
  /** Lignes `#…` — `--sdd-comment`. */
  comment: Tag.define('sddComment'),
  /** Marqueur `[-]` — `--sdd-comment` italique. */
  skipped: Tag.define('sddSkipped'),
  /** Lignes indentées de 4 espaces ou plus — `--sdd-continuation`. */
  continuation: Tag.define('sddContinuation'),
  /** Code entre accents graves — `--sdd-code`. */
  code: Tag.define('sddCode'),
  /** Références `@nom` — `--sdd-symbol`. */
  symbol: Tag.define('sddSymbol'),
  /** Chemins `./` `../` `/…` — `--sdd-positive` souligné. */
  path: Tag.define('sddPath'),
};

/** État du tokenizer `.sdd` : dans quelle section on lit, et si la valeur
 *  d'un titre de section est en cours (elle reste brute, règle tmLanguage). */
export interface SddState {
  /** La section courante est-elle `Tasks` ? (marqueurs `[x]`… seulement là) */
  inTasks: boolean;
  /** La valeur d'un titre de section est-elle en cours ? (brute, règle
   *  tmLanguage `string.unquoted` — jamais de règles en ligne dedans) */
  inHeaderValue: boolean;
  /** Où l'on en est d'un code entre accents graves (toujours clos sur sa ligne). */
  code: 'none' | 'content' | 'close';
}

/** Nom de section → jeton du titre (familles du Scenario `sections_sdd`). */
const SECTION_TOKEN: Record<string, string> = {
  Spec: 'titleMeta',
  Platform: 'titleMeta',
  Purpose: 'titleSection',
  Structure: 'titleSection',
  Owns: 'titleSection',
  References: 'titleSection',
  'Depends on': 'titleSection',
  'Done when': 'titleSection',
  Example: 'titleSection',
  Scenario: 'titleSection',
  Tasks: 'titleSection',
  'Can modify': 'titlePositive',
  'Can read': 'titlePositive',
  Exposes: 'titlePositive',
  Accepts: 'titlePositive',
  Returns: 'titlePositive',
  Handles: 'titlePositive',
  'Must not': 'titleNegative',
  Forbids: 'titleNegative',
  Raises: 'titleNegative',
  Must: 'required',
};

/** Titres de section en début de ligne (colonne 0, tmLanguage `^(Nom):`).
 *  `Must not` précède `Must` : l'alternance regex est première-match-gagnant. */
const SECTION_RE =
  /^(Spec|Platform|Purpose|Structure|Owns|Can modify|Can read|References|Depends on|Done when|Example|Scenario|Tasks|Must not|Forbids|Raises|Must|Exposes|Accepts|Returns|Handles):/;

/** Marqueur de tâche à 2 espaces (`tmLanguage` task-*-line) : le contenu des
 *  crochets détermine la famille ; `[ ]` (une espace seule) = ouverte. */
function markerToken(marker: string): string {
  if (marker === 'x' || marker === 'X') return 'positive';
  if (marker === ' ') return 'section';
  if (marker === '!') return 'negative';
  if (marker === '?') return 'meta';
  if (marker === '-') return 'skipped';
  return 'negative'; // tout autre marqueur : invalide
}

/** Frontière d'un chemin (tmLanguage `path`, capture 1) : début de ligne ou
 *  blanc/délimiteur. Le backtick y est, absent de la frontière des symboles. */
const PATH_BOUNDARY_RE = /[\s(\[{<"'`]/;

/** Frontière d'une référence `@nom` (tmLanguage `symbol-reference`) : début
 *  de ligne ou blanc/délimiteur — sans le backtick. */
const SYMBOL_BOUNDARY_RE = /[\s(\[{<"']/;

/** Chemin : `./`, `../` ou `/…` puis segments de caractères de chemin, chaque
 *  segment finissant par un caractère « fort » (tmLanguage `path`). */
const PATH_RE =
  /(?:\.\.\/|\.\/|\/)[A-Za-z0-9_*?.,{}\[\]-]*[A-Za-z0-9_*?}\]](?:\/[A-Za-z0-9_*?.,{}\[\]-]*[A-Za-z0-9_*?}\]])*/;

/** Référence `@nom` : `@` + lettre, puis la classe du tmLanguage (points,
 *  deux-points, etc. inclus — le trailing est rogné après). */
const SYMBOL_RE = /@[_A-Za-z][_A-Za-z0-9.:#\\/?!]*/;

/** Un `.`/`:` final de référence ne tient que suivi d'un caractère
 *  non-frontière (tmLanguage `symbol-reference`, groupe optionnel final) :
 *  « réf @foo. » ne référence que `@foo`. */
function trimSymbolTail(stream: StringStream, start: number): void {
  while (stream.pos > start + 2) {
    const ch = stream.string.charAt(stream.pos - 1);
    if (ch !== '.' && ch !== ':') break;
    const next = stream.string.charAt(stream.pos);
    if (next === '' || /[\s)\]}>\"']/.test(next)) stream.pos -= 1;
    else break;
  }
}

/** Chemin en position courante, frontière vérifiée (début de ligne ou
 *  caractère de frontière avant). */
function matchPath(stream: StringStream): boolean {
  if (stream.pos !== 0) {
    const prev = stream.string.charAt(stream.pos - 1);
    if (!PATH_BOUNDARY_RE.test(prev)) return false;
  }
  return stream.match(PATH_RE) !== null;
}

/** Référence `@nom` en position courante, frontière vérifiée : `\@` est déjà
 *  consommé en brut avant ici, et le `@` d'une adresse courriel suit une
 *  lettre — hors classe de frontière, jamais une référence. */
function matchSymbol(stream: StringStream): boolean {
  if (stream.pos !== 0) {
    const prev = stream.string.charAt(stream.pos - 1);
    if (!SYMBOL_BOUNDARY_RE.test(prev)) return false;
  }
  const start = stream.pos;
  if (stream.match(SYMBOL_RE) === null) return false;
  trimSymbolTail(stream, start);
  return true;
}

/** Règles en ligne (tmLanguage `inline`, dans son ordre) : code, `\@`
 *  échappé, chemins, références `@nom`, identifiants `#12` — puis le texte
 *  brut, en portions (un run de caractères qui ne peuvent pas démarrer un
 *  jeton spécial). */
function tokenInline(stream: StringStream, state: SddState): string | null {
  // Code entre accents graves, en trois jetons : accent ouvrant et fermant en
  // `continuation`, contenu en `code` (tmLanguage `inline-code`).
  if (state.code === 'content') {
    state.code = 'close';
    if (stream.eatWhile(/[^`]/)) return 'code';
  }
  if (state.code === 'close') {
    state.code = 'none';
    stream.next();
    return 'continuation';
  }
  if (stream.eatSpace()) return null;
  if (stream.peek() === '`' && stream.string.indexOf('`', stream.pos + 1) !== -1) {
    stream.next();
    state.code = 'content';
    return 'continuation';
  }
  if (stream.match(/\\@/)) return null; // échappé : brut, jamais référence
  if (matchPath(stream)) return 'path';
  if (matchSymbol(stream)) return 'symbol';
  if (stream.match(/#\d+\b/)) return 'required';
  if (stream.eatWhile(/[^\s`@#.\\/]/)) return null;
  stream.next(); // caractère isolé hors classes précédentes
  return null;
}

/** Mode StreamLanguage pour les specs `.sdd` — coloration seule (pas de
 *  serveur de langage : `lspToolchainForPath` ne connaît pas `.sdd`). */
export const sddMode: StreamParser<SddState> = {
  name: 'sdd',

  startState(): SddState {
    return { inTasks: false, inHeaderValue: false, code: 'none' };
  },

  token(stream, state) {
    if (stream.sol()) {
      state.inHeaderValue = false;
      const line = stream.string.slice(stream.pos);

      // 1. Commentaire : blancs puis `#`, toute la ligne (tmLanguage
      //    `comments`, passé avant tout le reste — y compris les
      //    continuations et les identifiants `#12` de début de ligne).
      if (/^\s*#/.test(line)) {
        stream.skipToEnd();
        return 'comment';
      }

      // 2. Titre de section en colonne 0 : le nom porte la famille, la
      //    valeur reste brute (inHeaderValue) ; `Tasks` allume l'état des
      //    marqueurs, n'importe quel autre titre l'éteint.
      const header = SECTION_RE.exec(line);
      if (header) {
        const name = header[1] ?? '';
        state.inTasks = name === 'Tasks';
        state.inHeaderValue = true;
        stream.pos += name.length;
        // Inatteignable : l'alternance de SECTION_RE est construite sur les
        // clés de SECTION_TOKEN.
        return SECTION_TOKEN[name] ?? 'titleSection';
      }

      // 3. Continuation : 4 espaces ou plus → toute la ligne dans cette
      //    couleur, chemins et symboles compris (tmLanguage `continuation`,
      //    passé avant les règles à 2 espaces).
      if (/^\s{4,}/.test(line)) {
        stream.skipToEnd();
        return 'continuation';
      }

      // 4. Lignes à 2 espaces : marqueurs de tâche dans `Tasks`, étapes de
      //    scénario ailleurs (tmLanguage `task-body` vs `body`).
      if (state.inTasks) {
        const done = /^\s{2}\[([^\]]*)\]/.exec(line);
        if (done) {
          stream.pos += done[0].length;
          return markerToken(done[1] ?? '');
        }
        // Marqueur ouvert en fin de ligne (tmLanguage task-invalid, forme
        // `\[…$`) : invalide, jamais un marqueur valide amputé.
        const open = /^\s{2}\[([^\]]*)$/.exec(line);
        if (open) {
          stream.pos += open[0].length;
          return 'negative';
        }
      } else {
        const step = /^\s{2}(Given|When|Then|And|But)(?=\s|$)/.exec(line);
        if (step) {
          stream.pos += step[0].length;
          return 'required';
        }
      }
    } else if (state.inHeaderValue) {
      // Valeur d'un titre de section : brute jusqu'en fin de ligne
      // (tmLanguage : capture `string.unquoted`, sans règles en ligne).
      stream.skipToEnd();
      return null;
    }

    return tokenInline(stream, state);
  },

  tokenTable: Object.fromEntries(Object.entries(sddTags)),
};

/** Coloration `.sdd` : chaque couleur est un jeton `var(--sdd-*)` de
 *  `theme.css` (aucun littéral de couleur ici — Must de la spec). Les
 *  décorations suivent le Scenario : titres et `required` en gras, `[-]` en
 *  italique, chemins soulignés. */
export const sddHighlightStyle = HighlightStyle.define([
  { tag: sddTags.titleMeta, color: 'var(--sdd-meta)', fontWeight: 'bold' },
  { tag: sddTags.titleSection, color: 'var(--sdd-section)', fontWeight: 'bold' },
  { tag: sddTags.titlePositive, color: 'var(--sdd-positive)', fontWeight: 'bold' },
  { tag: sddTags.titleNegative, color: 'var(--sdd-negative)', fontWeight: 'bold' },
  { tag: sddTags.required, color: 'var(--sdd-required)', fontWeight: 'bold' },
  { tag: sddTags.positive, color: 'var(--sdd-positive)', fontWeight: 'bold' },
  { tag: sddTags.section, color: 'var(--sdd-section)', fontWeight: 'bold' },
  { tag: sddTags.negative, color: 'var(--sdd-negative)', fontWeight: 'bold' },
  { tag: sddTags.meta, color: 'var(--sdd-meta)', fontWeight: 'bold' },
  { tag: sddTags.comment, color: 'var(--sdd-comment)' },
  { tag: sddTags.skipped, color: 'var(--sdd-comment)', fontStyle: 'italic' },
  { tag: sddTags.continuation, color: 'var(--sdd-continuation)' },
  { tag: sddTags.code, color: 'var(--sdd-code)' },
  { tag: sddTags.symbol, color: 'var(--sdd-symbol)' },
  { tag: sddTags.path, color: 'var(--sdd-positive)', textDecoration: 'underline' },
]);