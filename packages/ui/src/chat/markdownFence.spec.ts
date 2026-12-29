import { describe, expect, it } from 'vitest';
import { containsClosedFenceContent, hasOpenFence } from './markdownFence';

/** Logique pure du Handles « Coût » de `chatRender.sdd` : un nombre impair de
 *  lignes de fence (lignes qui, après au plus 3 espaces de tête, commencent par
 *  trois accents graves ou trois tildes) laisse une fence ouverte. */
describe('hasOpenFence', () => {
  it('texte vide : aucune fence ouverte', () => {
    expect(hasOpenFence('')).toBe(false);
  });

  it('texte sans fence : aucune fence ouverte', () => {
    expect(hasOpenFence('texte simple\navec du `code` en ligne')).toBe(false);
  });

  it('bloc fermé : nombre pair de fences', () => {
    expect(hasOpenFence('```rust\nfn a\n```')).toBe(false);
  });

  it('bloc ouvert : nombre impair de fences', () => {
    expect(hasOpenFence('```rust\nfn a')).toBe(true);
  });

  it('deux blocs dont le second ouvert : nombre impair de fences', () => {
    expect(hasOpenFence('```rust\na\n```\n```js\nb')).toBe(true);
  });

  it('deux blocs fermés (accentués puis tildes) : nombre pair de fences', () => {
    expect(hasOpenFence('```\na\n```\n~~~\nb\n~~~')).toBe(false);
  });

  it('tildes : bloc ouvert', () => {
    expect(hasOpenFence('~~~\nb')).toBe(true);
  });

  it('fence avec au plus 3 espaces de tête : comptée ; 4 espaces : pas une fence', () => {
    expect(hasOpenFence('   ```\na')).toBe(true);
    expect(hasOpenFence('    ```\na')).toBe(false);
  });
});

/** Analyse ligne à ligne du Scenario `diagramme_recu_par_fragments`
 *  (`chatRender.sdd`, Exposes « Diagrammes ») : en `streaming`, le code d'un
 *  bloc peut être en retard sur le texte (l'analyse markdown est asynchrone) ;
 *  on ne déduit pas le retard — le code n'est digne de confiance que s'il est
 *  exactement le contenu d'une fence FERMÉE trouvée dans le texte. Une fence
 *  ouverte ne correspond jamais, même si le code en est le contenu courant. */
describe('containsClosedFenceContent', () => {
  it('contenu d\'une fence fermée : vrai', () => {
    expect(
      containsClosedFenceContent('```mermaid\ngraph TD;\n  A-->B\n```', 'graph TD;\n  A-->B'),
    ).toBe(true);
  });

  it('fence ouverte : le contenu n\'est pas celui d\'une fence fermée — faux', () => {
    expect(containsClosedFenceContent('```mermaid\ngraph TD;', 'graph TD;')).toBe(false);
  });

  it('code en retard (parse asynchrone) : préfixe du contenu d\'une fence fermée — faux', () => {
    // Le texte contient une fence FERMÉE, mais le code du bloc (en retard sur
    // le texte) n'est pas son contenu : rien ne valide ce code.
    expect(
      containsClosedFenceContent('```mermaid\ngraph TD;\n  A-->B\n```', 'graph TD;\n  A--'),
    ).toBe(false);
  });

  it('fence ~~~ : même règle', () => {
    expect(containsClosedFenceContent('~~~mermaid\ngraph TD;\n~~~', 'graph TD;')).toBe(true);
    expect(containsClosedFenceContent('~~~mermaid\ngraph TD;', 'graph TD;')).toBe(false);
  });

  it('fence indentée dans une liste : contenu déindenté de l\'indent d\'ouverture', () => {
    const text = ['- point', '  ```mermaid', '  graph TD;', '  ```'].join('\n');
    expect(containsClosedFenceContent(text, 'graph TD;')).toBe(true);
  });

  it('deux diagrammes : chaque contenu fermé se valide, un tiers non', () => {
    const text = [
      '```mermaid',
      'graph TD;',
      '  A-->B',
      '```',
      '',
      '```mermaid',
      'graph LR;',
      '  C-->D',
      '```',
    ].join('\n');
    expect(containsClosedFenceContent(text, 'graph TD;\n  A-->B')).toBe(true);
    expect(containsClosedFenceContent(text, 'graph LR;\n  C-->D')).toBe(true);
    expect(containsClosedFenceContent(text, 'graph TD;')).toBe(false);
  });

  it('fence jamais fermée : faux même si le contenu correspond', () => {
    expect(containsClosedFenceContent('```mermaid\ngraph TD;\n  A', 'graph TD;')).toBe(false);
  });

  it('fence fermée : même caractère, au moins aussi longue, sans info', () => {
    // Des tildes ne ferment pas une fence d'accentués graves.
    expect(containsClosedFenceContent('```mermaid\ngraph TD;\n~~~', 'graph TD;')).toBe(false);
    // Une fence de fermeture plus longue ferme.
    expect(containsClosedFenceContent('```\nA\n````', 'A')).toBe(true);
    // Une ligne de fence avec info n'est pas une fermeture : c'est du contenu.
    expect(containsClosedFenceContent('```\nA\n``` rust\nB\n```', 'A\n``` rust\nB')).toBe(true);
  });

  it('contenu vide : une fence fermée sans contenu vaut la chaîne vide', () => {
    expect(containsClosedFenceContent('```\n```', '')).toBe(true);
  });

  it('newline de fin du contenu : comark le retire — un seul est retiré', () => {
    expect(containsClosedFenceContent('```\nA\n\n```', 'A')).toBe(true);
    expect(containsClosedFenceContent('```\nA\n\n```', 'A\n')).toBe(false);
  });

  it('texte sans fence : faux', () => {
    expect(containsClosedFenceContent('texte simple', 'texte simple')).toBe(false);
  });
});