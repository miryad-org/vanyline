/** Rendu Mermaid partagé (`chatRender.sdd`, Exposes « Diagrammes » ; extrait de
 *  `dashboards/widgets/MermaidWidget.vue` sans changer son comportement) : import
 *  paresseux de Mermaid (morceau séparé au build — `mermaid` est une dépendance du
 *  frontend, jamais de `packages/ui`), initialisation `strict` + `secure` avant chaque
 *  rendu (la directive `%%{init}%%` d'une source ne surcharge pas `securityLevel`),
 *  puis retrait de l'élément temporaire que Mermaid peut laisser sur une erreur. Le
 *  SVG renvoyé est sanitized par Mermaid en mode `strict` : l'appelant l'injecte tel
 *  quel (`v-html`), aucun HTML brut de la source n'atteint le DOM. */

/** Identifiant unique de rendu : Mermaid crée un élément temporaire avec cet id. */
let renderCounter = 0;

/** Rend le source Mermaid en SVG. Une source invalide rejette la promesse avec
 *  l'erreur de Mermaid — l'appelant affiche le message. */
export async function renderMermaidDiagram(source: string): Promise<string> {
  const id = `vanyline-mermaid-${(renderCounter += 1)}`;
  try {
    const mermaid = await import('mermaid');
    const dark = document.documentElement.classList.contains('dark');
    mermaid.default.initialize({
      startOnLoad: false,
      securityLevel: 'strict',
      // `secure` : les clés listées ne sont pas surchargeables par une directive `%%{init}%%`.
      secure: ['securityLevel'],
      theme: dark ? 'dark' : 'default',
    });
    const { svg } = await mermaid.default.render(id, source);
    return svg;
  } finally {
    // Mermaid peut laisser un élément temporaire sur une erreur : on le retire.
    document.getElementById(id)?.remove();
  }
}

/** Port `vanyline.diagramRenderer` (`chatRender.sdd`, Exposes « Diagrammes ») :
 *  `render(source)` → SVG, fourni par la racine (`main.ts`) et `ContextChat.vue`,
 *  là où `vanyline.codeHighlighter` est fourni ; lu par `ChatCodeBlock`
 *  (`@vanyline/ui`) pour les blocs « mermaid » fermés. */
export const diagramRenderer: { render(source: string): Promise<string> } = {
  render: renderMermaidDiagram,
};