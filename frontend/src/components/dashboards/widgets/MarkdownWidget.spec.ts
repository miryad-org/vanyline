import { describe, expect, it } from 'vitest';
import { mount } from '@vue/test-utils';
import MarkdownWidget from './MarkdownWidget.vue';

// Scenarios de MarkdownWidget.sdd + points de sécurité du lot B. markdown-it est la VRAIE
// bibliothèque, configurée `html: false` : les payloads hostiles sont réels et passent par
// le vrai rendu — rien n'est simulé.

function renderMarkdown(text: unknown) {
  return mount(MarkdownWidget, { props: { config: { text } } });
}

describe('MarkdownWidget', () => {
  it('Scenario: markdown simple — un titre et une liste', () => {
    const wrapper = renderMarkdown('# Titre\n- a\n- b');
    const body = wrapper.get('[data-test="markdown"]');
    expect(body.find('h1').text()).toBe('Titre');
    const items = body.findAll('li');
    expect(items).toHaveLength(2);
    expect(items[0]!.text()).toBe('a');
    expect(items[1]!.text()).toBe('b');
  });

  it('Scenario: HTML brut neutralisé — le texte est échappé, aucun script n\'existe dans le DOM', () => {
    const wrapper = renderMarkdown(
      '<script>window.__mdPwned=1</script>\n\n<b>gras</b> et <img src=x onerror=window.__mdPwned=2>',
    );
    const body = wrapper.get('[data-test="markdown"]');
    // Aucun script, aucune image, aucun élément HTML issu du texte : tout est échappé.
    expect(body.find('script').exists()).toBe(false);
    expect(body.find('img').exists()).toBe(false);
    expect(body.find('b').exists()).toBe(false);
    expect((window as unknown as Record<string, unknown>).__mdPwned).toBeUndefined();
    // Le balisage hostile apparaît comme texte brut, jamais interprété.
    expect(body.text()).toContain('<script>window.__mdPwned=1</script>');
    expect(body.text()).toContain('<b>gras</b>');
  });

  it("Scenario: aucune image chargée — pas d'élément img, le texte « logo » est visible", () => {
    const wrapper = renderMarkdown('![logo](https://exemple.test/x.png)');
    const body = wrapper.get('[data-test="markdown"]');
    // Aucune image n'est chargée : elle est remplacée par son texte alternatif.
    expect(body.find('img').exists()).toBe(false);
    expect(body.text()).toContain('logo');
  });

  it('sécurité : les liens sont ouverts dans un nouvel onglet avec rel noopener noreferrer', () => {
    const wrapper = renderMarkdown('[exemple](https://exemple.test/page)');
    const lien = wrapper.get('[data-test="markdown"] a');
    expect(lien.attributes('href')).toBe('https://exemple.test/page');
    expect(lien.attributes('target')).toBe('_blank');
    expect(lien.attributes('rel')).toBe('noopener noreferrer');
  });

  it('sécurité : les URL javascript:, data: et vbscript: sont refusées', () => {
    const url = ['javascript:window.__linkPwned=1', 'data:text/html;base64,PHNjcmlwdD4=', 'vbscript:msgbox(1)'];
    for (const dangerous of url) {
      const wrapper = renderMarkdown(`[x](${dangerous})`);
      const body = wrapper.get('[data-test="markdown"]');
      // markdown-it refuse ces URL : le lien est rendu en texte brut, aucun ancrage.
      expect(body.find('a').exists(), dangerous).toBe(false);
      expect(body.find('a[href^="javascript:"]').exists(), dangerous).toBe(false);
      expect(body.text()).toContain(dangerous);
    }
    expect((window as unknown as Record<string, unknown>).__linkPwned).toBeUndefined();
  });

  it("forme invalide — text absent ou non chaîne : emplacement d'erreur", () => {
    const invalides: unknown[] = [{}, { text: 1 }, { text: 'x', extra: 2 }, null, 'texte'];
    for (const config of invalides) {
      const wrapper = mount(MarkdownWidget, { props: { config } });
      const label = JSON.stringify(config);
      expect(wrapper.find('[data-test="markdown-error"]').exists(), label).toBe(true);
      expect(wrapper.find('[data-test="markdown"]').exists(), label).toBe(false);
    }
  });
});