/**
 * Spec : `ide.sdd` — Scenarios « mémoire éditée dans un onglet, sans fenêtre
 * modale », « enregistrement d'une mémoire », « saisie pendant l'enregistrement
 * d'une mémoire » et « Ctrl+S vise l'onglet actif ».
 *
 * `panels/MemoryEditor.vue` est l'éditeur d'une mémoire choisi dans le
 * panneau « Mémoire » : champ « Titre », corps dans un CodeMirror markdown
 * (`@codemirror/lang-markdown`) au thème de l'éditeur (`panels/editorTheme.ts`),
 * enregistrement par `updateMemory` (portée `{ level: 'shared', reference }`)
 * via Ctrl+S ou le bouton « Enregistrer ». Aucune boîte de dialogue ; pas
 * d'enregistrement automatique.
 *
 * Les deux modules de thème/markdown sont mockés avec des marqueurs
 * (`StateField`) pour verrouiller qu'ils sont bien dans les extensions de la
 * vue — jsdom ne rend pas la coloration.
 */
import { mount } from '@vue/test-utils';
import type { VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '../../api/client';
import MemoryEditor from './MemoryEditor.vue';
import { clearIdeActions, useIdeSession } from '../../composables/useIdeSession';

// Marqueurs : un StateField par module mocké, ajouté aux extensions réelles —
// sa présence dans `view.state.field(...)` prouve l'inclusion.
const markers = await vi.hoisted(async () => {
  const { StateField } = await import('@codemirror/state');
  // `update` requis : sans lui, le slot CM6 explose à la première transaction.
  return {
    themeMarker: StateField.define({ create: () => 'editor-theme', update: (v: string) => v }),
    markdownMarker: StateField.define({ create: () => 'markdown', update: (v: string) => v }),
  };
});

vi.mock('./editorTheme', async (importOriginal) => {
  const mod = await importOriginal<typeof import('./editorTheme')>();
  return { ...mod, editorTheme: [...mod.editorTheme, markers.themeMarker] };
});

vi.mock('@codemirror/lang-markdown', async (importOriginal) => {
  const mod = await importOriginal<typeof import('@codemirror/lang-markdown')>();
  const original = mod.markdown;
  // Le marqueur est ajouté aux extensions du LanguageSupport (dont on aplatit
  // `.extension` — CM6 n'accepte pas un LanguageSupport imbriqué dans un
  // tableau d'extensions).
  return {
    ...mod,
    markdown: (...args: Parameters<typeof original>) => [
      markers.markdownMarker,
      (original(...args) as { extension: unknown }).extension,
    ],
  };
});

const { updateMemory } = vi.hoisted(() => ({ updateMemory: vi.fn() }));

vi.mock('../../api/memoryClient', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../api/memoryClient')>()),
  updateMemory,
}));

function memoryProps(
  overrides: Partial<{ id: string; project: string; title: string; body: string; active: boolean }> = {},
) {
  return {
    id: 'm-1',
    project: 'demo',
    title: 'Convention du dépôt',
    body: '# Corps\n\ntexte de la mémoire',
    active: false,
    ...overrides,
  };
}

async function flush(): Promise<void> {
  await new Promise((r) => setTimeout(r, 0));
  await new Promise((r) => setTimeout(r, 0));
}

let current: VueWrapper | undefined;

function mountEditor(
  overrides: Partial<{ id: string; project: string; title: string; body: string; active: boolean }> = {},
) {
  current = mount(MemoryEditor, { props: memoryProps(overrides) });
  return current;
}

/** La vue CodeMirror du composant (exposée pour les tests, cf. Editor.vue). */
function viewOf(wrapper: VueWrapper) {
  type View = { state: { field: (f: unknown) => unknown; doc: { toString: () => string } }; dispatch: (spec: unknown) => void };
  return (wrapper.vm as unknown as { getView: () => View }).getView();
}

beforeEach(() => {
  updateMemory.mockReset();
  updateMemory.mockResolvedValue({ id: 'm-1', title: 't', body: 'b' });
});

afterEach(() => {
  current?.unmount();
  current = undefined;
  document.body.innerHTML = '';
});

describe('MemoryEditor.vue — mémoire éditée dans un onglet (ide.sdd)', () => {
  it('affiche un champ « Titre » et le corps dans un CodeMirror markdown au thème de l\'éditeur, sans boîte de dialogue', () => {
    const wrapper = mountEditor();

    // Champ « Titre » prérempli.
    const title = wrapper.get<HTMLInputElement>('[data-testid="memory-title"]');
    expect(title.element.value).toBe('Convention du dépôt');
    expect(wrapper.get('label').text()).toContain('Titre');

    // Corps : un VRAI CodeMirror monté dans l'onglet (pas un textarea).
    const host = wrapper.get('[data-testid="memory-body"]');
    expect(host.element.querySelector('.cm-editor')).toBeTruthy();
    expect(viewOf(wrapper).state.doc.toString()).toContain('texte de la mémoire');

    // Le corps occupe le reste de l'onglet (hauteur filled) — aucune mesure
    // en jsdom : on vérifie la structure (hôte dédié plein hauteur).
    expect(host.classes()).toContain('memory-editor__body');

    // Les deux Scenario « au thème de l'éditeur » et « markdown » : les
    // extensions réelles portent les marqueurs des modules mockés.
    const view = viewOf(wrapper);
    expect(view.state.field(markers.themeMarker)).toBe('editor-theme');
    expect(view.state.field(markers.markdownMarker)).toBe('markdown');

    // AUCUNE boîte de dialogue : pas de rôle dialog, pas de portal.
    expect(wrapper.find('[role="dialog"]').exists()).toBe(false);
    expect(document.querySelector('[role="dialog"]')).toBeNull();
  });

  it('titre ou corps modifié : émet dirty(true) ; aucun envoi automatique', async () => {
    const wrapper = mountEditor();

    // Titre modifié.
    const title = wrapper.get<HTMLInputElement>('[data-testid="memory-title"]');
    await title.setValue('Nouveau titre');
    expect(wrapper.emitted('dirty')).toEqual([[true]]);

    // Corps modifié (dispatch CodeMirror).
    viewOf(wrapper).dispatch({ changes: { from: 0, insert: '# Modifié\n' } });
    await flush();
    expect(wrapper.emitted('dirty')).toEqual([[true], [true]]);

    // Pas d'enregistrement automatique : aucune requête sans Ctrl+S ni bouton.
    expect(updateMemory).not.toHaveBeenCalled();
  });

  it('bouton « Enregistrer » : updateMemory part avec le titre et le corps (portée partagée du projet), puis dirty(false)', async () => {
    const wrapper = mountEditor();

    await wrapper.get<HTMLInputElement>('[data-testid="memory-title"]').setValue('Nouveau titre');
    viewOf(wrapper).dispatch({ changes: { from: 0, insert: 'corps revu\n' } });
    await flush();

    await wrapper.get('[data-testid="memory-save"]').trigger('click');
    await flush();

    expect(updateMemory).toHaveBeenCalledTimes(1);
    expect(updateMemory).toHaveBeenCalledWith(
      'm-1',
      { level: 'shared', reference: 'demo' },
      { title: 'Nouveau titre', body: expect.stringContaining('corps revu') },
    );

    // Le point disparaît (dirty false) — l'onglet reste ouvert (côté IdeShell).
    expect(wrapper.emitted('dirty')?.at(-1)).toEqual([false]);
    expect(wrapper.find('[data-testid="memory-error"]').exists()).toBe(false);
  });

  it('Ctrl+S enregistre comme le bouton', async () => {
    const wrapper = mountEditor();

    await wrapper.get('[data-testid="memory-title"]').setValue('Titre Ctrl+S');
    wrapper.get('[data-testid="memory-editor"]').element.dispatchEvent(
      new KeyboardEvent('keydown', { key: 's', ctrlKey: true, bubbles: true, cancelable: true }),
    );
    await flush();

    expect(updateMemory).toHaveBeenCalledTimes(1);
    expect(updateMemory).toHaveBeenCalledWith(
      'm-1',
      { level: 'shared', reference: 'demo' },
      expect.objectContaining({ title: 'Titre Ctrl+S' }),
    );
  });

  it('erreur d\'envoi : affichée en role="alert", saisie et point de modification conservés', async () => {
    updateMemory.mockRejectedValue(new ApiError(500, undefined, 'panne du store'));
    const wrapper = mountEditor();

    await wrapper.get<HTMLInputElement>('[data-testid="memory-title"]').setValue('Nouveau titre');
    await wrapper.get('[data-testid="memory-save"]').trigger('click');
    await flush();

    // Erreur lisible en role="alert".
    const alert = wrapper.get('[data-testid="memory-error"]');
    expect(alert.attributes('role')).toBe('alert');
    expect(alert.text()).toContain('panne du store');

    // Saisie conservée, point conservé (jamais de dirty(false) après l'échec).
    expect(wrapper.get<HTMLInputElement>('[data-testid="memory-title"]').element.value).toBe('Nouveau titre');
    expect(wrapper.emitted('dirty')?.at(-1)).toEqual([true]);
  });

  it('erreur 404 : message « cette mémoire n\'existe plus » (traduction comme le formulaire partagé)', async () => {
    updateMemory.mockRejectedValue(new ApiError(404, undefined, 'not found'));
    const wrapper = mountEditor();

    await wrapper.get('[data-testid="memory-save"]').trigger('click');
    await flush();

    expect(wrapper.get('[data-testid="memory-error"]').text()).toContain("Cette mémoire n'existe plus");
  });

  it('titre vide : rien n\'est envoyé', async () => {
    const wrapper = mountEditor();

    await wrapper.get<HTMLInputElement>('[data-testid="memory-title"]').setValue('   ');
    await wrapper.get('[data-testid="memory-save"]').trigger('click');
    wrapper.get('[data-testid="memory-editor"]').element.dispatchEvent(
      new KeyboardEvent('keydown', { key: 's', ctrlKey: true, bubbles: true, cancelable: true }),
    );
    await flush();

    expect(updateMemory).not.toHaveBeenCalled();
    expect(wrapper.get('[data-testid="memory-error"]').text()).toContain('titre est requis');
  });

  it('pendant l\'envoi : bouton désactivé (pas de second updateMemory)', async () => {
    let release: (() => void) | undefined;
    updateMemory.mockReturnValue(new Promise((resolve) => { release = () => resolve({ id: 'm-1', title: 't', body: 'b' }); }));
    const wrapper = mountEditor();

    await wrapper.get('[data-testid="memory-title"]').setValue('X');
    await wrapper.get('[data-testid="memory-save"]').trigger('click');
    expect((wrapper.get('[data-testid="memory-save"]').element as HTMLButtonElement).disabled).toBe(true);

    await wrapper.get('[data-testid="memory-save"]').trigger('click');
    await flush();
    expect(updateMemory).toHaveBeenCalledTimes(1);

    release?.();
    await flush();
  });

  // Scenario « saisie pendant l'enregistrement d'une mémoire » : seul ce qui a
  // ÉTÉ ENVOYÉ est tenu pour enregistré — la saisie postérieure à l'envoi garde
  // son point ●, la fermeture demandera confirmation.
  it('saisie pendant l\'enregistrement : seuls les valeurs ENVOYÉES sont tenues pour enregistrées ; le point ● reste, la saisie est conservée', async () => {
    let release: (() => void) | undefined;
    updateMemory.mockReturnValue(
      new Promise((resolve) => {
        release = () => resolve({ id: 'm-1', title: 't', body: 'b' });
      }),
    );
    const wrapper = mountEditor();

    await wrapper.get<HTMLInputElement>('[data-testid="memory-title"]').setValue('Première saisie');
    await wrapper.get('[data-testid="memory-save"]').trigger('click');

    // L'utilisateur continue à saisir pendant que l'envoi est en cours.
    await wrapper.get<HTMLInputElement>('[data-testid="memory-title"]').setValue('Première saisie + suite');
    await flush();

    release?.();
    await flush();

    // L'envoi est parti avec les valeurs FIGÉES au moment du clic.
    expect(updateMemory).toHaveBeenCalledWith(
      'm-1',
      { level: 'shared', reference: 'demo' },
      expect.objectContaining({ title: 'Première saisie' }),
    );
    // La suite de la saisie n'est PAS tenue pour enregistrée : le point ●
    // reste (dirty true émis après la réponse, jamais false).
    expect(wrapper.emitted('dirty')?.at(-1)).toEqual([true]);
    expect(wrapper.emitted('dirty')).not.toContainEqual([false]);
    // La saisie est conservée dans le champ.
    expect(wrapper.get<HTMLInputElement>('[data-testid="memory-title"]').element.value).toBe(
      'Première saisie + suite',
    );
  });

  // Scenario « le titre suit un renommage » (ide.sdd) : l'enregistrement
  // réussi émet `saved` avec le titre ENVOYÉ — IdeShell en renomme l'onglet
  // et fait relire la liste du panneau « Mémoire ».
  it('enregistrement réussi : émet saved avec le titre envoyé', async () => {
    const wrapper = mountEditor();

    await wrapper.get<HTMLInputElement>('[data-testid="memory-title"]').setValue('Nouveau titre');
    await wrapper.get('[data-testid="memory-save"]').trigger('click');
    await flush();

    expect(wrapper.emitted('saved')).toEqual([['Nouveau titre']]);
  });

  it('enregistrement en erreur : aucun saved émis', async () => {
    updateMemory.mockRejectedValue(new Error('panne du store'));
    const wrapper = mountEditor();

    await wrapper.get('[data-testid="memory-save"]').trigger('click');
    await flush();

    expect(wrapper.emitted('saved')).toBeUndefined();
  });

  it('saisie pendant l\'enregistrement : saved porte le titre FIGÉ au moment de l\'envoi', async () => {
    let release: (() => void) | undefined;
    updateMemory.mockReturnValue(
      new Promise((resolve) => {
        release = () => resolve({ id: 'm-1', title: 't', body: 'b' });
      }),
    );
    const wrapper = mountEditor();

    await wrapper.get<HTMLInputElement>('[data-testid="memory-title"]').setValue('Premier titre');
    await wrapper.get('[data-testid="memory-save"]').trigger('click');
    await wrapper.get<HTMLInputElement>('[data-testid="memory-title"]').setValue('Titre saisi après');
    release?.();
    await flush();

    expect(wrapper.emitted('saved')).toEqual([['Premier titre']]);
  });

  // Scenario « Ctrl+S vise l'onglet actif » : seule la mémoire ACTIVE (onglet
  // visible) réclame `saveActiveFile` — comme `Editor.vue` — pour que le
  // raccourci de la coquille (focus hors du formulaire) vise la mémoire et
  // jamais un fichier masqué.
  it('l\'onglet actif réclame saveActiveFile ; l\'onglet masqué non ; redevenir actif le réclame', async () => {
    const { ideActions } = useIdeSession();
    clearIdeActions();

    const hidden = mount(MemoryEditor, { props: memoryProps({ active: false }) });
    await flush();
    expect(ideActions.value.saveActiveFile).toBeUndefined();

    const wrapper = mountEditor({ active: true });
    await flush();
    expect(typeof ideActions.value.saveActiveFile).toBe('function');

    // L'action réclamée enregistre CETTE mémoire.
    await wrapper.get<HTMLInputElement>('[data-testid="memory-title"]').setValue('Titre réclamé');
    ideActions.value.saveActiveFile?.();
    await flush();
    expect(updateMemory).toHaveBeenCalledTimes(1);
    expect(updateMemory).toHaveBeenCalledWith(
      'm-1',
      { level: 'shared', reference: 'demo' },
      expect.objectContaining({ title: 'Titre réclamé' }),
    );

    // L'onglet se masque puis redevient visible : l'instance réclame à nouveau
    // (revenir sur un fichier rend le raccourci à l'éditeur de ce fichier).
    await wrapper.setProps({ active: false });
    await wrapper.setProps({ active: true });
    ideActions.value.saveActiveFile?.();
    await flush();
    expect(updateMemory).toHaveBeenCalledTimes(2);

    hidden.unmount();
  });
});