import { describe, expect, it, vi } from 'vitest';
import { diagramRenderer, renderMermaidDiagram } from './diagramRenderer';

// Scenarios `diagramme_mermaid` et `diagramme_mermaid_en_flux_ou_en_echec`
// (`packages/ui/src/chat/chatRender.sdd`, Exposes « Diagrammes ») côté fournisseur :
// le port `vanyline.diagramRenderer` partage le rendu de `MermaidWidget.vue`
// (import paresseux de Mermaid, mode `strict`). Mermaid est la VRAIE bibliothèque,
// chargée à la demande : rien n'est simulé.
//
// jsdom n'implémente pas les mesures SVG (`getBBox`, `getComputedTextLength`) dont
// Mermaid a besoin : polyfill LOCAL d'environnement (cf. `MermaidWidget.spec.ts`).

function polyfillSvgMeasure(): void {
  const proto = SVGElement.prototype as unknown as Record<string, unknown>;
  if (!('getBBox' in proto)) {
    proto.getBBox = () => ({ x: 0, y: 0, width: 120, height: 24, top: 0, left: 0, right: 120, bottom: 24 });
  }
  if (!('getComputedTextLength' in proto)) {
    proto.getComputedTextLength = () => 80;
  }
}

describe('renderMermaidDiagram', () => {
  it('rend un diagramme valide en SVG (le SVG est la chaîne du diagramme)', async () => {
    polyfillSvgMeasure();
    const svg = await renderMermaidDiagram('graph TD; A-->B');
    expect(svg).toContain('<svg');
    expect(svg).toContain('A');
  });

  it('refuse une source invalide (la promesse est rejetée, l\'appelant affiche le message)', async () => {
    polyfillSvgMeasure();
    await expect(renderMermaidDiagram('graph TD;\n  A-->')).rejects.toThrow();
  });

  // Scenario `liens_d_un_diagramme` (`chatRender.sdd`, Exposes « Diagrammes ») : les
  // liens du SVG suivent la règle des liens du chat — `http`, `https`, `mailto` dans
  // un nouvel onglet avec `rel="noopener noreferrer"` ; tout autre lien est neutralisé.
  it('Scenario: liens_d_un_diagramme — le lien https est conservé avec target/rel ; le ftp est neutralisé', async () => {
    polyfillSvgMeasure();
    const svg = await renderMermaidDiagram(
      'graph TD;\n  A-->B\n  click A href "https://exemple.fr"\n  click B href "ftp://exemple.fr"',
    );
    const container = document.createElement('div');
    container.innerHTML = svg;
    const anchors = Array.from(container.querySelectorAll('a'));
    expect(anchors).toHaveLength(2);

    // Le lien https garde son adresse, dans un nouvel onglet, sans opener.
    const kept = anchors.find((a) => (a.getAttribute('href') ?? '').startsWith('https://'));
    expect(kept).toBeDefined();
    expect(kept?.getAttribute('target')).toBe('_blank');
    expect(kept?.getAttribute('rel')).toBe('noopener noreferrer');

    // Le lien ftp n'a plus d'adresse : plus aucune occurrence de son href dans le SVG.
    const neutralised = anchors.filter((a) => !a.hasAttribute('href'));
    expect(neutralised).toHaveLength(1);
    expect(svg).not.toContain('ftp://');
  }, 30_000);

  // Exposes « Diagrammes » (`chatRender.sdd`) : « Un rendu en échec ne laisse aucun
  // élément dans `body` » — Mermaid pose un div temporaire (`d<id>`) qu'il ne retire
  // pas quand le rendu échoue (il jette avant son nettoyage).
  it('un rendu en échec ne laisse aucun élément dans le body', async () => {
    polyfillSvgMeasure();
    const avant = document.body.innerHTML;
    await expect(renderMermaidDiagram('graph TD;\n  A-->')).rejects.toThrow();
    expect(document.body.innerHTML).toBe(avant);
  }, 30_000);
});

describe('diagramRenderer (port vanyline.diagramRenderer)', () => {
  it('expose render(source) : la même fonction que le rendu partagé', () => {
    expect(typeof diagramRenderer.render).toBe('function');
    expect(diagramRenderer.render).toBe(renderMermaidDiagram);
  });
});

// Injection du port à la racine (`chatRender.sdd`, Exposes « Diagrammes » : le port
// est « fourni par le frontend »). Même mécanique que `codeHighlighter.spec.ts` :
// `main.ts` monte l'application à l'import, `createApp` et les plugins sont remplacés
// pour vérifier que la racine fournit bien `vanyline.diagramRenderer`.
const { provideSpy, useSpy, mountSpy } = vi.hoisted(() => {
  const provideSpy = vi.fn();
  const useSpy = vi.fn();
  const mountSpy = vi.fn();
  const app = { provide: provideSpy, use: useSpy, mount: mountSpy };
  useSpy.mockReturnValue(app);
  return { provideSpy, useSpy, mountSpy };
});

vi.mock('vue', () => ({ createApp: () => ({ provide: provideSpy, use: useSpy, mount: mountSpy }) }));
vi.mock('@vueuse/core', () => ({ useDark: () => ({ value: false }) }));
vi.mock('../App.vue', () => ({ default: {} }));
vi.mock('../router', () => ({ router: {} }));
vi.mock('@nuxt/ui/vue-plugin', () => ({ default: {} }));

describe("racine de l'application (main.ts)", () => {
  it('fournit le port vanyline.diagramRenderer à la racine', async () => {
    await import('../main');
    expect(provideSpy).toHaveBeenCalledWith('vanyline.diagramRenderer', diagramRenderer);
  });
});