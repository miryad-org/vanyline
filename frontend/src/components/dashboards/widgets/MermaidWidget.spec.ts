import { describe, expect, it, vi } from 'vitest';
import { flushPromises, mount } from '@vue/test-utils';
import type { VueWrapper } from '@vue/test-utils';
import MermaidWidget from './MermaidWidget.vue';

// Scenarios de MermaidWidget.sdd + point de sécurité « secure » du lot B. Mermaid est la
// VRAIE bibliothèque, chargée à la demande par le composant, initialisée en securityLevel
// `strict` : les payloads hostiles sont réels et passent par le vrai rendu et le vrai
// sanitize (DOMPurify) — rien n'est simulé.
//
// jsdom n'implémente pas les mesures SVG (`getBBox`, `getComputedTextLength`) dont Mermaid
// a besoin pour composer ses diagrammes : polyfill LOCAL d'environnement, sans rapport avec
// la sécurité testée ci-dessous.

function polyfillSvgMeasure(): void {
  const proto = SVGElement.prototype as unknown as Record<string, unknown>;
  if (!('getBBox' in proto)) {
    proto.getBBox = () => ({ x: 0, y: 0, width: 120, height: 24, top: 0, left: 0, right: 120, bottom: 24 });
  }
  if (!('getComputedTextLength' in proto)) {
    proto.getComputedTextLength = () => 80;
  }
}

async function mountMermaid(config: unknown): Promise<VueWrapper> {
  polyfillSvgMeasure();
  return mount(MermaidWidget, { props: { config } });
}

/** Attend que Mermaid ait rendu (SVG) ou rendu son erreur — le chargement est dynamique. */
async function waitForRender(wrapper: VueWrapper): Promise<void> {
  await vi.waitFor(
    () => {
      const rendu = wrapper.find('[data-test="mermaid"] svg').exists();
      const erreur = wrapper.find('[data-test="mermaid-error"]').exists();
      if (!rendu && !erreur) throw new Error('Mermaid pas encore rendu');
    },
    { timeout: 30_000, interval: 50 },
  );
}

describe('MermaidWidget', () => {
  it('Scenario: diagramme valide — un SVG avec deux nœuds', async () => {
    const wrapper = await mountMermaid({ source: 'graph TD; A-->B' });
    await waitForRender(wrapper);

    const container = wrapper.get('[data-test="mermaid"]');
    expect(container.find('svg').exists()).toBe(true);
    // Deux nœuds (A et B), comme les rend Mermaid pour ce diagramme.
    expect(container.findAll('.node')).toHaveLength(2);
    expect(container.text()).toContain('A');
    expect(container.text()).toContain('B');
  }, 30_000);

  it("Scenario: source invalide — un message d'erreur de syntaxe dans le cadre, rien d'autre ne casse", async () => {
    const wrapper = await mountMermaid({ source: 'graph TD;\n  A-->' });
    await waitForRender(wrapper);

    const erreur = wrapper.get('[data-test="mermaid-error"]');
    // Le message de syntaxe de Mermaid est lisible dans le cadre du widget.
    expect(erreur.text()).toContain('Parse error');
    expect(wrapper.find('[data-test="mermaid"] svg').exists()).toBe(false);
    // Rien d'autre ne casse : le composant tient, aucune exception propagée.
    expect(wrapper.exists()).toBe(true);
  }, 30_000);

  it('Scenario: libellé hostile — le HTML est neutralisé (mode strict)', async () => {
    const wrapper = await mountMermaid({
      source: 'graph TD;\n  A["<script>window.__mermaidPwned=1</script>"] --> B',
    });
    await waitForRender(wrapper);

    const container = wrapper.get('[data-test="mermaid"]');
    // Le mode strict neutralise le HTML du libellé : aucun script, aucun flag.
    expect(container.find('script').exists()).toBe(false);
    expect(container.find('[onerror]').exists()).toBe(false);
    expect((window as unknown as Record<string, unknown>).__mermaidPwned).toBeUndefined();
    // Le diagramme se rend quand même : un libellé neutralisé n'est pas une erreur.
    expect(container.findAll('.node').length).toBeGreaterThanOrEqual(1);
  }, 30_000);

  it('sécurité : une directive %%{init}%% de la source ne surcharge pas le mode strict', async () => {
    // La source tente de passer securityLevel en `loose` par une directive ; le widget a
    // configuré « secure » — le niveau strict doit tenir. Payload : lien javascript:.
    const wrapper = await mountMermaid({
      source:
        'graph TD;\n  %%{init: {"securityLevel": "loose"}}%%\n  A["<a href=\'javascript:window.__mermaidPwned=2\'>l</a>"] --> B',
    });
    await waitForRender(wrapper);

    const container = wrapper.get('[data-test="mermaid"]');
    expect(container.find('a[href^="javascript:"]').exists()).toBe(false);
    expect(container.find('script').exists()).toBe(false);
    expect(container.find('[onerror]').exists()).toBe(false);
    expect((window as unknown as Record<string, unknown>).__mermaidPwned).toBeUndefined();
    // Le rendu reste un diagramme strict (deux nœuds), pas du HTML libre.
    expect(container.find('svg').exists()).toBe(true);
  }, 30_000);

  it("forme invalide — source absente ou non chaîne : emplacement d'erreur", () => {
    const invalides: unknown[] = [{}, { source: 1 }, { source: 'graph TD; A-->B', extra: 2 }, null, 'texte'];
    for (const config of invalides) {
      const wrapper = mount(MermaidWidget, { props: { config } });
      const label = JSON.stringify(config);
      expect(wrapper.find('[data-test="mermaid-error"]').exists(), label).toBe(true);
      expect(wrapper.find('[data-test="mermaid"]').exists(), label).toBe(false);
    }
    // Aucune importation de Mermaid pour une forme invalide (chargement à la demande).
    void flushPromises();
  });

  it('régression : deux diagrammes montés sur la même page coexistent (identifiants de rendu distincts)', async () => {
    polyfillSvgMeasure();
    // Les deux widget sont attachés au document : c'est la condition dans laquelle une
    // collision d'identifiant de rendu effacerait le premier diagramme (Mermaid retire,
    // au début de chaque rendu, tout élément du document portant le même id).
    const wrapperA = mount(MermaidWidget, {
      props: { config: { source: 'graph TD; A-->B' } },
      attachTo: document.body,
    });
    const wrapperB = mount(MermaidWidget, {
      props: { config: { source: 'graph LR; C-->D' } },
      attachTo: document.body,
    });
    await waitForRender(wrapperA);
    await waitForRender(wrapperB);

    const svgA = wrapperA.get('[data-test="mermaid"] svg');
    const svgB = wrapperB.get('[data-test="mermaid"] svg');
    // Les deux diagrammes coexistent dans le document : aucun n'a effacé l'autre.
    expect(document.body.contains(svgA.element)).toBe(true);
    expect(document.body.contains(svgB.element)).toBe(true);
    // Chaque SVG rendu porte un identifiant propre (`vanyline-mermaid-N`, compteur au
    // niveau du module — partagé entre toutes les instances, jamais par instance).
    const idA = svgA.attributes('id');
    const idB = svgB.attributes('id');
    expect(idA).toMatch(/^vanyline-mermaid-\d+$/);
    expect(idB).toMatch(/^vanyline-mermaid-\d+$/);
    expect(idA).not.toBe(idB);

    wrapperA.unmount();
    wrapperB.unmount();
  }, 30_000);
});