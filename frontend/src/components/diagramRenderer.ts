/** Rendu Mermaid partagé (`chatRender.sdd`, Exposes « Diagrammes » ; extrait de
 *  `dashboards/widgets/MermaidWidget.vue` sans changer son comportement) : import
 *  paresseux de Mermaid (morceau séparé au build — `mermaid` est une dépendance du
 *  frontend, jamais de `packages/ui`), initialisation `strict` + `secure` avant chaque
 *  rendu (la directive `%%{init}%%` d'une source ne surcharge pas `securityLevel`),
 *  post-traitement du SVG par la règle des liens du chat (`applyChatLinkRules`), puis
 *  retrait des éléments temporaires que Mermaid peut laisser — y compris sur une
 *  erreur, où il jette avant son nettoyage. Le SVG renvoyé est sanitized par Mermaid
 *  en mode `strict` : l'appelant l'injecte tel quel (`v-html`), aucun HTML brut de la
 *  source n'atteint le DOM. */

/** Identifiant unique de rendu : Mermaid crée un élément temporaire avec cet id. */
let renderCounter = 0;

/** Règle des liens du chat (`chatRender.sdd`, Exposes « Diagrammes » ; même expression
 *  que `ChatMarkdownLink`) : seuls `http://`, `https://` et `mailto:` restent
 *  cliquables — insensible à la casse, ancrée en tête de l'href, sans espace de tête. */
const LINK_ALLOWED = /^(?:https?:\/\/|mailto:)/i;

/** Espace de noms XLink : certains SVG portent leur adresse dans `xlink:href`. */
const XLINK_HREF_NS = 'http://www.w3.org/1999/xlink';

/** Applique la règle des liens du chat au SVG rendu : les liens `http`, `https`,
 *  `mailto` s'ouvrent dans un nouvel onglet avec `rel="noopener noreferrer"` ; tout
 *  autre lien (ftp, javascript, data…) est neutralisé — son adresse est retirée. Le
 *  SVG est repassé par le parseur HTML d'un `<template>` — le même que celui de
 *  l'injection `v-html` des deux consommateurs (chat et widget) : structure, styles
 *  et `foreignObject` préservés. */
function applyChatLinkRules(svg: string): string {
  const template = document.createElement('template');
  template.innerHTML = svg;
  const root = template.content.querySelector('svg');
  if (root === null) {
    return svg;
  }
  root.querySelectorAll('a').forEach((link) => {
    const href = link.getAttribute('href') ?? link.getAttributeNS(XLINK_HREF_NS, 'href');
    if (href !== null && LINK_ALLOWED.test(href)) {
      link.setAttribute('target', '_blank');
      link.setAttribute('rel', 'noopener noreferrer');
    } else {
      link.removeAttribute('href');
      link.removeAttributeNS(XLINK_HREF_NS, 'href');
    }
  });
  return root.outerHTML;
}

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
    return applyChatLinkRules(svg);
  } finally {
    // Mermaid crée un svg `#<id>` dans un div d'encadrement `#d<id>` ; sur une erreur
    // il jette avant de retirer ce div. Aucun élément ne doit rester dans le body
    // (`chatRender.sdd`, Exposes « Diagrammes »).
    document.getElementById(id)?.remove();
    document.getElementById(`d${id}`)?.remove();
  }
}

/** Port `vanyline.diagramRenderer` (`chatRender.sdd`, Exposes « Diagrammes ») :
 *  `render(source)` → SVG, fourni par la racine (`main.ts`) et `ContextChat.vue`,
 *  là où `vanyline.codeHighlighter` est fourni ; lu par `ChatCodeBlock`
 *  (`@vanyline/ui`) pour les blocs « mermaid » fermés. */
export const diagramRenderer: { render(source: string): Promise<string> } = {
  render: renderMermaidDiagram,
};