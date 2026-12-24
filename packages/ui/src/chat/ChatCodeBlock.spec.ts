import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { mount } from '@vue/test-utils';
import { EditorView } from 'codemirror';
import ChatCodeBlock from './ChatCodeBlock.vue';

/** Bloc « rust » de cinq lignes (Scenario bloc_de_code). */
const CODE = [
  'fn main() {',
  '    println!("salut");',
  '    let x = 1;',
  '    let y = 2;',
  '}',
].join('\n');

const writeText = vi.fn(async (_text: string) => {});

function stubClipboard(): void {
  Object.defineProperty(globalThis.navigator, 'clipboard', {
    value: { writeText },
    configurable: true,
    writable: true,
  });
}

describe('ChatCodeBlock', () => {
  beforeEach(() => {
    stubClipboard();
    writeText.mockClear();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  // Scenario: bloc_de_code
  it('cadre avec la langue « rust » et bouton « Copier » : écrit le code exact puis affiche « Copié »', async () => {
    vi.useFakeTimers();
    const wrapper = mount(ChatCodeBlock, { props: { code: CODE, language: 'rust' } });

    expect(wrapper.text()).toContain('rust');
    const button = wrapper.get('button');
    expect(button.text()).toBe('Copier');

    await button.trigger('click');
    // Le presse-papiers reçoit toujours `code` (prop), jamais le contenu du DOM.
    await vi.advanceTimersByTimeAsync(0);
    expect(writeText).toHaveBeenCalledWith(CODE);
    expect(button.text()).toBe('Copié');

    await vi.advanceTimersByTimeAsync(1500);
    expect(button.text()).toBe('Copier');
  });

  // Scenario: code_en_flux_inacheve
  it('en streaming : <pre> sans EditorView ; à la fermeture : EditorView de même contenu', async () => {
    const wrapper = mount(ChatCodeBlock, {
      props: { code: CODE, language: 'rust', streaming: true },
    });

    expect(wrapper.get('pre').text()).toBe(CODE);
    expect(wrapper.find('.cm-content').exists()).toBe(false);

    await wrapper.setProps({ streaming: false });

    expect(wrapper.find('pre').exists()).toBe(false);
    // `text()` de VTU écarte les espaces : on lit le `textContent` brut des lignes.
    expect(
      wrapper.findAll('.cm-line').map((line) => line.element.textContent),
    ).toEqual(CODE.split('\n'));
  });

  // Scenario: code_colore_en_lecture_seule
  it('port fourni : EditorView en lecture seule avec le langage ; sans port ou langue inconnue : monochrome', () => {
    const rustExtension = EditorView.contentAttributes.of({ 'data-lang': 'rust' });
    const port = {
      language: vi.fn((fence: string) => (fence === 'rust' ? rustExtension : null)),
      theme: EditorView.theme({}),
    };

    const colored = mount(ChatCodeBlock, {
      props: { code: CODE, language: 'rust' },
      global: { provide: { 'vanyline.codeHighlighter': port } },
    });
    expect(port.language).toHaveBeenCalledWith('rust');
    const content = colored.get('.cm-content');
    expect(content.attributes('contenteditable')).toBe('false');
    expect(content.attributes('data-lang')).toBe('rust');
    expect(
      colored.findAll('.cm-line').map((line) => line.element.textContent),
    ).toEqual(CODE.split('\n'));

    const noPort = mount(ChatCodeBlock, { props: { code: CODE, language: 'rust' } });
    const plainContent = noPort.get('.cm-content');
    expect(plainContent.attributes('contenteditable')).toBe('false');
    expect(plainContent.attributes('data-lang')).toBeUndefined();

    const unknown = mount(ChatCodeBlock, {
      props: { code: CODE, language: 'klingon' },
      global: { provide: { 'vanyline.codeHighlighter': port } },
    });
    expect(unknown.get('.cm-content').attributes('data-lang')).toBeUndefined();
  });

  // Handles « Flux et réactivité » (`chatRender.sdd`) : un changement de la prop
  // `language` met à jour la coloration — les extensions du `EditorView` sont
  // reconstruites (`Compartment` + `reconfigure`), pas seulement recréées au montage.
  it('changement de langue : la coloration est mise à jour', async () => {
    const rustExtension = EditorView.contentAttributes.of({ 'data-lang': 'rust' });
    const jsExtension = EditorView.contentAttributes.of({ 'data-lang': 'js' });
    const port = {
      language: vi.fn((fence: string) =>
        fence === 'rust' ? rustExtension : fence === 'js' ? jsExtension : null,
      ),
      theme: EditorView.theme({}),
    };

    const wrapper = mount(ChatCodeBlock, {
      props: { code: CODE, language: 'rust' },
      global: { provide: { 'vanyline.codeHighlighter': port } },
    });
    expect(wrapper.get('.cm-content').attributes('data-lang')).toBe('rust');

    await wrapper.setProps({ language: 'js' });
    expect(wrapper.get('.cm-content').attributes('data-lang')).toBe('js');

    await wrapper.setProps({ language: 'klingon' });
    expect(wrapper.get('.cm-content').attributes('data-lang')).toBeUndefined();
  });

  // Scenario: code_nettoye_au_demontage
  it('au démontage : l\'EditorView est détruit', () => {
    const destroySpy = vi.spyOn(EditorView.prototype, 'destroy');
    const wrapper = mount(ChatCodeBlock, { props: { code: CODE, language: 'rust' } });
    expect(wrapper.find('.cm-content').exists()).toBe(true);

    wrapper.unmount();

    expect(destroySpy).toHaveBeenCalledTimes(1);
    destroySpy.mockRestore();
  });

  // Scenario: détail d'une étape sans second dépliage (`chatRender.sdd`) :
  // l'en-tête de langage peut être masqué en gardant « Copier » — le détail
  // d'une étape n'a pas besoin d'un second cadre de langage.
  it('hideLanguage : l\'en-tête de langage est masqué, « Copier » reste et copie le code', async () => {
    vi.useFakeTimers();
    const wrapper = mount(ChatCodeBlock, {
      props: { code: CODE, language: 'rust', hideLanguage: true },
    });

    // Ni le span de langage, ni le nom de la langue dans le rendu.
    expect(wrapper.find('.chat-code-block__language').exists()).toBe(false);
    expect(wrapper.text()).not.toContain('rust');

    // « Copier » est conservé et écrit toujours le code exact.
    const button = wrapper.get('button');
    expect(button.text()).toBe('Copier');
    await button.trigger('click');
    await vi.advanceTimersByTimeAsync(0);
    expect(writeText).toHaveBeenCalledWith(CODE);
  });

  it('sans hideLanguage : l\'en-tête de langage est visible (rendu des blocs de code des messages inchangé)', () => {
    const wrapper = mount(ChatCodeBlock, { props: { code: CODE, language: 'rust' } });
    expect(wrapper.get('.chat-code-block__language').text()).toBe('rust');
    expect(wrapper.get('button').text()).toBe('Copier');
  });
});