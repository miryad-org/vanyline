import { describe, expect, it } from 'vitest';
import { mount } from '@vue/test-utils';
import ArtifactFrame from './ArtifactFrame.vue';

// Scenarios de ArtifactFrame.sdd : « attributs d'isolation », « tentative de
// sortie » et « un SVG ». Le Scenario « l'isolation tient dans un vrai navigateur »
// (script lisant document.cookie / parent.document / fetch) ne se prouve pas en
// jsdom : il doit être vérifié dans un navigateur avant de cocher la tâche.

const CSP =
  `<meta http-equiv="Content-Security-Policy" ` +
  `content="default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; ` +
  `img-src data:; font-src data:">`;

function mountFrame(html = '<p>artefact</p>', zoom?: number) {
  return mount(ArtifactFrame, {
    props: { html, title: 'Mon artefact', ...(zoom === undefined ? {} : { zoom }) },
    attachTo: document.body,
  });
}

describe('ArtifactFrame — Scenario « attributs d\'isolation »', () => {
  it('monte un iframe sandbox="allow-scripts" avec srcdoc commençant par la politique', () => {
    const wrapper = mountFrame();
    const iframe = wrapper.find('iframe');
    expect(iframe.exists()).toBe(true);
    expect(iframe.attributes('sandbox')).toBe('allow-scripts');
    expect(iframe.attributes('srcdoc')?.startsWith(CSP)).toBe(true);
    expect(iframe.attributes('referrerpolicy')).toBe('no-referrer');
    expect(iframe.attributes('title')).toBe('Mon artefact');
  });

  it('ne contient aucun des jetons d\'isolation interdits dans sandbox', () => {
    const wrapper = mountFrame();
    const sandbox = wrapper.find('iframe').attributes('sandbox') ?? '';
    for (const token of [
      'allow-same-origin',
      'allow-top-navigation',
      'allow-popups',
      'allow-forms',
      'allow-modals',
      'allow-downloads',
    ]) {
      expect(sandbox).not.toContain(token);
    }
  });

  it('place la politique AVANT le contenu de l\'artefact dans srcdoc (Must)', () => {
    const html = '<p>artefact</p>';
    const srcdoc = mountFrame(html).find('iframe').attributes('srcdoc') ?? '';
    expect(srcdoc.startsWith(CSP)).toBe(true);
    expect(srcdoc.indexOf('<p>artefact</p>')).toBeGreaterThan(srcdoc.indexOf(CSP));
  });

  it('n\'insère le html que dans srcdoc, jamais comme contenu rendu (Must not v-html)', () => {
    const html = '<p>artefact</p>';
    const wrapper = mountFrame(html);
    // Le html ne doit apparaître nulle part dans le texte rendu du composant.
    expect(wrapper.text()).not.toContain('artefact');
    // Il doit exister exactement dans l'attribut srcdoc, après la politique.
    const srcdoc = wrapper.find('iframe').attributes('srcdoc') ?? '';
    expect(srcdoc).toBe(`${CSP}${html}`);
  });
});

describe('ArtifactFrame — Scenario « tentative de sortie »', () => {
  it('remplace l\'iframe par un message quand un second chargement survient', async () => {
    const wrapper = mountFrame();
    expect(wrapper.find('iframe').exists()).toBe(true);

    // Un artefact qui navigue déclenche un second événement `load` sur l'iframe.
    // On l'émet deux fois : la première est ignorée (chargement initial), la
    // seconde compte comme tentative de sortie — déterministe que jsdom ait
    // déjà émis ou non le chargement initial du srcdoc.
    const iframe = wrapper.find('iframe').element;
    iframe.dispatchEvent(new Event('load'));
    iframe.dispatchEvent(new Event('load'));
    await wrapper.vm.$nextTick();

    expect(wrapper.find('iframe').exists()).toBe(false);
    expect(wrapper.text()).toMatch(/cet artefact a tenté de quitter sa page/i);
  });
});

describe('ArtifactFrame — Scenario « un SVG »', () => {
  // Un artefact `svg` portant un <script> : même cadre isolé (mêmes attributs,
  // même politique), `srcdoc` = la politique, une feuille de style fixe qui fait
  // tenir le dessin dans la largeur sans marge, puis le contenu.
  const svg =
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">' +
    '<script>alert(1)</script><circle cx="5" cy="5" r="4"/></svg>';

  function mountSvg(html = svg, zoom?: number) {
    return mount(ArtifactFrame, {
      props: { html, title: 'Dessin', format: 'svg', ...(zoom === undefined ? {} : { zoom }) },
      attachTo: document.body,
    });
  }

  it('monte le même cadre isolé : sandbox exactement allow-scripts, srcdoc commence par la politique', () => {
    const wrapper = mountSvg();
    const iframe = wrapper.find('iframe');
    expect(iframe.exists()).toBe(true);
    expect(iframe.attributes('sandbox')).toBe('allow-scripts');
    expect(iframe.attributes('referrerpolicy')).toBe('no-referrer');
    expect(iframe.attributes('title')).toBe('Dessin');
    expect(iframe.attributes('srcdoc')?.startsWith(CSP)).toBe(true);
  });

  it("place la feuille de style fixe entre la politique et le contenu : le dessin tient dans la largeur sans marge", () => {
    const srcdoc = mountSvg().find('iframe').attributes('srcdoc') ?? '';
    // Ordre (Handles de la spec) : politique, feuille de style fixe, contenu.
    const iCsp = srcdoc.indexOf(CSP);
    const iStyle = srcdoc.indexOf('<style>');
    const iSvg = srcdoc.indexOf(svg);
    expect(iCsp).toBe(0);
    expect(iStyle).toBeGreaterThan(iCsp);
    expect(iSvg).toBeGreaterThan(iStyle);
    // La feuille de style : sans marge, et le dessin borné à la largeur du cadre.
    expect(srcdoc).toMatch(/margin:\s*0/);
    expect(srcdoc).toMatch(/max-width:\s*100%/);
    // Le contenu est ensuite collé, sans modification.
    expect(srcdoc.endsWith(svg)).toBe(true);
  });

  it("n'insère jamais le dessin ailleurs que dans srcdoc (jamais v-html)", () => {
    const wrapper = mountSvg();
    // Le contenu svg ne doit apparaître nulle part hors de l'attribut srcdoc.
    const domWithoutSrcdoc = wrapper.html().replace(/ srcdoc="[^"]*"/g, '');
    expect(domWithoutSrcdoc).not.toContain('<circle');
    expect(domWithoutSrcdoc).not.toContain('alert(1)');
    expect(wrapper.text()).not.toContain('alert(1)');
  });

  it('par défaut (format omis), le rendu html est inchangé : srcdoc = politique + contenu', () => {
    // Non-régression : sans `format`, aucune feuille de style svg n'est ajoutée.
    const srcdoc = mountFrame('<p>artefact</p>').find('iframe').attributes('srcdoc') ?? '';
    expect(srcdoc).toBe(`${CSP}<p>artefact</p>`);
  });
});

describe('ArtifactFrame — zoom', () => {
  it('applique le zoom comme transformation CSS de l\'iframe sans toucher au document', () => {
    const wrapper = mountFrame('<p>artefact</p>', 1.5);
    const iframe = wrapper.find('iframe');
    expect((iframe.element as HTMLElement).style.transform).toBe('scale(1.5)');
    expect(iframe.attributes('srcdoc')?.endsWith('<p>artefact</p>')).toBe(true);
  });

  it('borne le zoom dans [0.25, 2]', async () => {
    const tooBig = mountFrame('<p>a</p>', 10);
    expect((tooBig.find('iframe').element as HTMLElement).style.transform).toBe('scale(2)');
    tooBig.unmount();
    const tooSmall = mountFrame('<p>a</p>', 0);
    expect((tooSmall.find('iframe').element as HTMLElement).style.transform).toBe('scale(0.25)');
    tooSmall.unmount();
  });
});