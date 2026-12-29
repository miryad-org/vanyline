/** Ligne de fence : au plus 3 espaces de tête (CommonMark — 4 espaces ou plus,
 *  c'est du code indenté), puis trois accents graves ou trois tildes. */
const FENCE_LINE = /^ {0,3}(?:`{3,}|~{3,})/;

/** Vrai si le texte contient une fence ouverte (`chatRender.sdd`, Handles
 *  « Coût ») : nombre impair de lignes de fence. Tant que c'est vrai et que le
 *  tour est en flux, les blocs de code restent des `<pre>` simples ; dès que la
 *  dernière fence se ferme, ils sont promus en `EditorView` sans attendre la
 *  fin du tour. */
export function hasOpenFence(text: string): boolean {
  let fences = 0;
  for (const line of text.split('\n')) {
    if (FENCE_LINE.test(line)) fences += 1;
  }
  return fences % 2 === 1;
}

/** Ligne de fence avec captures : au plus 3 espaces de tête (CommonMark), les
 *  accents de la fence (trois ou plus), puis le reste de la ligne (info
 *  string d'une ouverture, vide sur une fermeture valide). */
const FENCE_CAPTURE = /^( {0,3})(`{3,}|~{3,})(.*)$/;

/** Retire au plus `count` espaces de tête d'une ligne : le contenu d'une fence
 *  indentée dans une liste est déindenté de l'indent d'ouverture par le
 *  parseur markdown. */
function stripIndent(line: string, count: number): string {
  let i = 0;
  while (i < count && i < line.length && line[i] === ' ') i += 1;
  return line.slice(i);
}

/** Vrai si `code` est exactement le contenu d'une fence FERMÉE trouvée dans
 *  `text` (`chatRender.sdd`, Scenario `diagramme_recu_par_fragments`).
 *  Analyse ligne à ligne : une ligne de fence (au plus 3 espaces de tête,
 *  trois accents graves ou trois tildes) ouvre un bloc ; le bloc se ferme sur
 *  une ligne de fence du MÊME caractère, AU MOINS AUSSI LONGUE et SANS info
 *  string. Le contenu est déindenté de l'indent d'ouverture puis privé d'UN
 *  newline de fin (comark le retire — `token-processor`). Une fence ouverte ne
 *  correspond jamais : en `streaming`, le code d'un bloc est en retard sur le
 *  texte (l'analyse markdown est asynchrone) et n'est digne de confiance que
 *  lorsqu'il est le contenu confirmé d'une fence fermée. */
export function containsClosedFenceContent(text: string, code: string): boolean {
  let openChar = '';
  let openLen = 0;
  let openIndent = 0;
  let content: string[] = [];
  for (const line of text.split('\n')) {
    const m = FENCE_CAPTURE.exec(line);
    if (openChar === '') {
      // Hors bloc : toute ligne de fence ouvre.
      if (m !== null) {
        openChar = m[2][0];
        openLen = m[2].length;
        openIndent = m[1].length;
        content = [];
      }
      continue;
    }
    const closes = m !== null && m[2][0] === openChar && m[2].length >= openLen && m[3].trim() === '';
    if (!closes) {
      content.push(line);
      continue;
    }
    // Fence fermée : le contenu est-il exactement `code` ?
    const joined = content.map((l) => stripIndent(l, openIndent)).join('\n');
    const normalized = joined.endsWith('\n') ? joined.slice(0, -1) : joined;
    if (normalized === code) return true;
    openChar = '';
  }
  return false;
}