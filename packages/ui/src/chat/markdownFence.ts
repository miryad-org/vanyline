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