import { beforeEach, describe, expect, it, vi } from 'vitest';
import { Comment, h, nextTick } from 'vue';
import { flushPromises, mount } from '@vue/test-utils';
import ChatMarkdown from './ChatMarkdown.vue';
import ChatCodeBlock from './ChatCodeBlock.vue';
import { vnodeText } from './ChatMarkdownPre.vue';
import tableSource from './ChatMarkdownTable.vue?raw';

// Drapeau hoisted : le `vi.mock` est hissé au sommet du fichier, le drapeau vit
// donc dans `vi.hoisted` pour exister avant le mock (cf. IdeShell.spec.ts).
const markdownMock = vi.hoisted(() => ({ failParse: false }));

// `Markdown` (@comark/vue) est enveloppé : drapeau `failParse` levé, son setup
// async rejette — simulateur d'échec du parse (Scenario texte_brut_avant_le_parse,
// Handles « Premier rendu et échec du parse »). Sinon il délègue au composant
// réel : les autres tests de ce fichier utilisent le vrai comark.
vi.mock('@comark/vue', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@comark/vue')>();
  const { defineComponent, h } = await import('vue');
  const RealMarkdown = actual.Markdown;
  const Wrapper = defineComponent({
    name: 'Markdown',
    inheritAttrs: false,
    setup(_props, { attrs }) {
      if (markdownMock.failParse) return Promise.reject(new Error('parse failure'));
      return () => h(RealMarkdown, attrs);
    },
  });
  return { ...actual, Markdown: Wrapper as typeof RealMarkdown };
});

const writeText = vi.fn(async (_text: string) => {});

beforeEach(() => {
  writeText.mockClear();
  Object.defineProperty(globalThis.navigator, 'clipboard', {
    value: { writeText },
    configurable: true,
    writable: true,
  });
});

/** Le composant `Markdown` (@comark/vue) a un setup async : sous `<Suspense>` il ne
 *  rend qu'après des macrotâches — même attente que ChatSession.spec.ts. */
async function settle(): Promise<void> {
  for (let i = 0; i < 5; i += 1) {
    await new Promise((r) => setTimeout(r, 20));
    await nextTick();
  }
}

/** Scenario `un_bloc_de_code_recu_en_flux_affiche_son_code` : le message reçu en
 *  `streaming` se termine — chaque bloc de code montre son code : plus de `<pre>`
 *  d'attente, l'`EditorView` est monté et porte `lines`. L'attente d'une fence
 *  fermée ne concerne QUE les blocs « mermaid » ; les autres gardent le
 *  comportement de `code_en_flux_inacheve`. */
async function mountEnFluxPuisTermine(text: string, lines: string[]): Promise<void> {
  const wrapper = mount(ChatMarkdown, { props: { text, streaming: true } });
  await settle();
  await wrapper.setProps({ streaming: false });
  await settle();
  expect(wrapper.find('.chat-code-block__pre').exists()).toBe(false);
  // `text()` de VTU écarte les espaces : on lit le `textContent` brut des lignes.
  expect(wrapper.findAll('.cm-line').map((line) => line.element.textContent)).toEqual(lines);
  wrapper.unmount();
}

describe('ChatMarkdown', () => {
  // Scenario: tableau_lisible
  it('tableau_lisible', async () => {
    const text = [
      '| Colonne A | Colonne B | Colonne C |',
      '| --- | --- | --- |',
      '| a1 | b1 | c1 |',
      '| a2 | b2 | c2 |',
    ].join('\n');
    const wrapper = mount(ChatMarkdown, { props: { text } });
    await settle();

    // Le `table` est dans un conteneur défilant.
    const scroll = wrapper.get('.chat-table-scroll');
    const table = scroll.get('table');
    expect(table.findAll('th')).toHaveLength(3);
    expect(table.findAll('td')).toHaveLength(6);

    // Garde sur la feuille de style (Handles « Densité ») : jsdom n'applique pas
    // le CSS scopé — on verrouille les règles écrites à la source.
    expect(tableSource).toContain('border-collapse: collapse');
    expect(tableSource).toContain('padding: 4px 8px');
    expect(tableSource).toContain('border: 1px solid var(--border)');
    expect(tableSource).toContain('background: var(--surface-2)');
    wrapper.unmount();
  });

  // Scenario: html_brut_inerte
  // Test de garde : le plugin `html` de comark n'est pas activé, le HTML brut
  // doit rester échappé — aucun élément `script` ni `img` dans le DOM, et le
  // texte de ces balises est visible, échappé.
  it('html_brut_inerte', async () => {
    const text = '<script>alert(1)</script> et <img src=x onerror=y>';
    const wrapper = mount(ChatMarkdown, { props: { text } });
    await settle();
    expect(wrapper.find('script').exists()).toBe(false);
    expect(wrapper.find('img').exists()).toBe(false);
    expect(wrapper.text()).toContain('<script>alert(1)</script>');
    expect(wrapper.text()).toContain('<img src=x onerror=y>');
    wrapper.unmount();
  });

  // Scenario: lien_a_schema_refuse
  it('lien_a_schema_refuse', async () => {
    const text = '[a](https://exemple.fr) et [b](javascript:alert(1))';
    const wrapper = mount(ChatMarkdown, { props: { text } });
    await settle();

    // `a` : lien avec target et rel.
    const links = wrapper.findAll('a');
    expect(links).toHaveLength(1);
    const link = links[0];
    expect(link.attributes('href')).toBe('https://exemple.fr');
    expect(link.attributes('target')).toBe('_blank');
    expect(link.attributes('rel')).toBe('noopener noreferrer');
    expect(link.text()).toBe('a');

    // `b` : schéma refusé — texte seul, jamais un lien.
    expect(wrapper.text()).toContain('b');
    expect(wrapper.find('a[href^="javascript"]').exists()).toBe(false);
    wrapper.unmount();
  });

  // Exposes `ChatMarkdown` : les blocs de code passent par `ChatCodeBlock`.
  it('bloc fencé : rendu par ChatCodeBlock avec la langue et le code extraits', async () => {
    const text = '```rust\nfn main() {}\n```';
    const wrapper = mount(ChatMarkdown, { props: { text } });
    await settle();
    const block = wrapper.findComponent(ChatCodeBlock);
    expect(block.exists()).toBe(true);
    expect(block.props('language')).toBe('rust');
    expect(String(block.props('code'))).toContain('fn main() {}');
    wrapper.unmount();
  });

  // Scenario: code_en_flux_texte_courant
  // Défaut reproduit par le validateur le 2026-12-19 : `ChatMarkdownPre` lisait
  // les slots de comark via un `computed` — non réactifs — si bien que le bloc
  // restait figé au premier texte du flux. Le `<pre>` montre le texte courant à
  // chaque étape ; l'`EditorView` final contient le texte complet et « Copier »
  // le copie.
  it('code_en_flux_texte_courant', async () => {
    const wrapper = mount(ChatMarkdown, {
      props: { text: '```rust\nfn a', streaming: true },
    });
    await settle();

    // Fence ouverte, flux en cours : `<pre>` simple portant le texte courant.
    expect(wrapper.get('.chat-code-block__pre').text()).toBe('fn a');

    await wrapper.setProps({ text: '```rust\nfn a(){', streaming: true });
    await settle();
    expect(wrapper.get('.chat-code-block__pre').text()).toBe('fn a(){');

    await wrapper.setProps({ text: '```rust\nfn a(){}\nfn b(){}\n```', streaming: false });
    await settle();

    // Fence fermée et flux terminé : promotion en `EditorView`, texte complet.
    expect(wrapper.find('.chat-code-block__pre').exists()).toBe(false);
    expect(wrapper.findAll('.cm-line').map((line) => line.element.textContent)).toEqual([
      'fn a(){}',
      'fn b(){}',
    ]);

    // « Copier » copie le texte complet (prop `code`), jamais le DOM tronqué.
    await wrapper.get('button').trigger('click');
    await flushPromises();
    expect(writeText).toHaveBeenCalledWith('fn a(){}\nfn b(){}');

    wrapper.unmount();
  });

  // Handles « Coût » (`chatRender.sdd`) : un bloc fermé est promu en `EditorView`
  // dès que la fence se ferme, sans attendre la fin du tour — `streaming` reste
  // vrai mais `hasOpenFence(props.text)` est faux.
  it('bloc fermé promu en EditorView même en flux continu', async () => {
    const wrapper = mount(ChatMarkdown, {
      props: { text: '```rust\nfn a\n```\nsuite', streaming: true },
    });
    await settle();
    expect(wrapper.find('.chat-code-block__pre').exists()).toBe(false);
    expect(wrapper.findAll('.cm-line').map((line) => line.element.textContent)).toEqual(['fn a']);
    wrapper.unmount();
  });

  // Scenario: diagramme_stable_pendant_le_flux (`chatRender.sdd`, Exposes
  // « Diagrammes ») : seul le bloc ENCORE OUVERT attend — un diagramme fermé
  // reste un diagramme (rendu une fois, choix « Source » gardé) pendant que la
  // suite du message arrive. L'ouverture d'un bloc « js » ultérieur ne doit ni
  // rappeler le port, ni faire disparaître le diagramme, ni perdre le choix de
  // vue : l'attente dépend de la fence du bloc lui-même, pas du flux global.
  it('diagramme_stable_pendant_le_flux', async () => {
    const render = vi.fn(async (_source: string) => '<svg data-test="diagram"><g></g></svg>');
    const wrapper = mount(ChatMarkdown, {
      props: { text: '```mermaid\ngraph TD;\n  A-->B\n```', streaming: true },
      global: { provide: { 'vanyline.diagramRenderer': { render } } },
    });
    await settle();

    // Bloc « mermaid » fermé : le diagramme est rendu une seule fois, alors que
    // le message est encore en flux.
    expect(render).toHaveBeenCalledTimes(1);
    expect(render).toHaveBeenCalledWith('graph TD;\n  A-->B');
    expect(wrapper.find('svg').exists()).toBe(true);

    /** Bouton de bascule du bloc mermaid (« Source » ↔ « Diagramme »). */
    const toggleButton = () =>
      wrapper
        .findAll('button')
        .find((b) => b.text() === 'Source' || b.text() === 'Diagramme');

    // Choix « Source ».
    const sourceButton = wrapper.findAll('button').find((b) => b.text() === 'Source');
    expect(sourceButton).toBeTruthy();
    await sourceButton?.trigger('click');
    expect(wrapper.find('svg').exists()).toBe(false);
    expect(wrapper.get('.chat-code-block__pre').text()).toContain('graph TD');

    // Le bloc « js » s'ouvre : le diagramme reste un diagramme, le port n'est
    // pas rappelé et le choix « Source » est conservé.
    await wrapper.setProps({
      text: '```mermaid\ngraph TD;\n  A-->B\n```\n\n```js\nfn a',
      streaming: true,
    });
    await settle();
    expect(render).toHaveBeenCalledTimes(1);
    expect(toggleButton()?.text()).toBe('Diagramme');
    expect(wrapper.find('svg').exists()).toBe(false);

    // Le bloc « js » s'allonge : toujours un seul rendu, diagramme stable.
    await wrapper.setProps({
      text: '```mermaid\ngraph TD;\n  A-->B\n```\n\n```js\nfn a(){',
      streaming: true,
    });
    await settle();
    expect(render).toHaveBeenCalledTimes(1);

    // Retour au diagramme : il est toujours là, sans second rendu.
    await toggleButton()?.trigger('click');
    expect(wrapper.find('svg').exists()).toBe(true);
    expect(render).toHaveBeenCalledTimes(1);

    // Fin de tour : la fence « js » se ferme. Le diagramme est inchangé.
    await wrapper.setProps({
      text: '```mermaid\ngraph TD;\n  A-->B\n```\n\n```js\nfn a(){\n}```',
      streaming: false,
    });
    await settle();
    expect(render).toHaveBeenCalledTimes(1);
    expect(wrapper.find('svg').exists()).toBe(true);
    wrapper.unmount();
  });

  // Scenario: diagramme_recu_par_fragments (`chatRender.sdd`, Exposes
  // « Diagrammes ») : un message en `streaming` dont le bloc « mermaid »
  // s'allonge par fragments de quelques caractères, puis se ferme. L'analyse
  // markdown est asynchrone et EN RETARD sur le texte : au fragment qui ferme
  // la fence, le code du bloc (rendu par comark) n'est pas encore le source
  // complet. Le port de rendu n'est appelé qu'UNE fois, avec le source
  // complet — il ne reçoit jamais que le contenu d'une fence FERMÉE trouvée
  // dans le texte.
  it('diagramme_recu_par_fragments', async () => {
    const render = vi.fn(async (source: string) => `<svg><title>${source}</title></svg>`);
    const source = 'graph TD;\n  A-->B\n  B-->C';
    const full = `~~~mermaid\n${source}\n~~~`;
    const wrapper = mount(ChatMarkdown, {
      props: { text: full.slice(0, 16), streaming: true },
      global: { provide: { 'vanyline.diagramRenderer': { render } } },
    });
    await settle();
    expect(render).not.toHaveBeenCalled();

    // Le bloc s'allonge par fragments de quelques caractères : aucun rendu
    // tant que la fence du bloc reste ouverte dans le texte.
    for (let end = 20; end < full.length; end += 5) {
      await wrapper.setProps({ text: full.slice(0, end), streaming: true });
      await settle();
      expect(render, `rendu prématuré au fragment ${end}`).not.toHaveBeenCalled();
    }

    // La fence se ferme : le port n'est appelé qu'UNE fois, avec le source
    // complet — jamais un contenu partiel dû au retard du parse.
    await wrapper.setProps({ text: full, streaming: true });
    await settle();
    expect(render).toHaveBeenCalledTimes(1);
    expect(render).toHaveBeenCalledWith(source);
    wrapper.unmount();
  });

  // Scenario: un_bloc_de_code_recu_en_flux_affiche_son_code — un message reçu en
  // `streaming` puis terminé montre le code de CHAQUE forme de bloc : code
  // indenté sans fence, bloc dans une citation, bloc dans une liste numérotée,
  // bloc indenté de 2 hors liste, fins de ligne CRLF. L'attente d'une fence
  // fermée ne concerne QUE les blocs « mermaid » ; les autres gardent le
  // comportement de `code_en_flux_inacheve`. Régression du 2026-12-29 :
  // `containsClosedFenceContent` ne reconnaît que la forme fence — ces blocs
  // restaient vides après la fin du flux.
  it('un_bloc_de_code_recu_en_flux_affiche_son_code : code indenté sans fence', async () => {
    await mountEnFluxPuisTermine('intro\n\n    fn main() {}\n    let x = 1;\n\noutro', [
      'fn main() {}',
      'let x = 1;',
    ]);
  });

  it('un_bloc_de_code_recu_en_flux_affiche_son_code : bloc dans une citation', async () => {
    await mountEnFluxPuisTermine('voici :\n\n> ```rust\n> fn a() {}\n> ```\n', ['fn a() {}']);
  });

  it('un_bloc_de_code_recu_en_flux_affiche_son_code : bloc dans une liste numérotée', async () => {
    await mountEnFluxPuisTermine('1. étape\n\n   ```rust\n   fn a() {}\n   ```\n', ['fn a() {}']);
  });

  it('un_bloc_de_code_recu_en_flux_affiche_son_code : bloc indenté de 2 hors liste', async () => {
    // comark conserve l'indent de la fence dans le code du bloc pour cette
    // forme : le bloc montre le code tel que le parseur le rend.
    await mountEnFluxPuisTermine('  ```rust\n  fn a() {}\n  ```\n', ['  fn a() {}']);
  });

  it('un_bloc_de_code_recu_en_flux_affiche_son_code : fins de ligne CRLF', async () => {
    await mountEnFluxPuisTermine('```rust\r\nfn a() {}\r\n```\r\nsuite', ['fn a() {}']);
  });

  // Scenario: texte_brut_avant_le_parse
  it('texte_brut_avant_le_parse : le texte brut est visible pendant que le parse est en attente', async () => {
    const wrapper = mount(ChatMarkdown, { props: { text: 'salut **monde**' } });

    // Le premier parse est asynchrone (setup async sous `<Suspense>`) : avant
    // qu'il n'aboutisse, le texte brut s'affiche — jamais un conteneur vide.
    expect(wrapper.find('.chat-markdown__plain').exists()).toBe(true);
    expect(wrapper.get('.chat-markdown__plain').text()).toBe('salut **monde**');

    await settle();

    // Parse abouti : le markdown est rendu, le texte brut a disparu.
    expect(wrapper.find('.chat-markdown__plain').exists()).toBe(false);
    expect(wrapper.get('strong').text()).toBe('monde');
    wrapper.unmount();
  });

  // Scenario: texte_brut_avant_le_parse — le parse échoue : repli sur le texte
  // brut (mock `Markdown` qui rejette, drapeau `failParse` ci-dessus).
  it('texte_brut_avant_le_parse : un parse qui échoue montre le texte brut', async () => {
    markdownMock.failParse = true;
    try {
      const wrapper = mount(ChatMarkdown, { props: { text: 'salut **monde**' } });
      await settle();
      expect(wrapper.find('.chat-markdown__plain').exists()).toBe(true);
      expect(wrapper.get('.chat-markdown__plain').text()).toBe('salut **monde**');
      wrapper.unmount();
    } finally {
      markdownMock.failParse = false;
    }
  });
});

describe('vnodeText', () => {
  it('concatène récursivement les enfants texte des vnodes', () => {
    const vnodes = [h('div', null, ['a', h('span', null, 'b')])];
    expect(vnodeText(vnodes)).toBe('ab');
  });

  it('ignore les nœuds de commentaire', () => {
    const vnodes = [h(Comment, undefined, 'caching'), h('div', null, 'y')];
    expect(vnodeText(vnodes)).toBe('y');
  });

  it('une liste vide donne une chaîne vide', () => {
    expect(vnodeText([])).toBe('');
  });
});