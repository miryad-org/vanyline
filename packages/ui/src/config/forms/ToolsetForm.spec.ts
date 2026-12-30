import { EditorView } from 'codemirror';
import { flushPromises, mount } from '@vue/test-utils';
import { afterEach, afterAll, beforeAll, describe, expect, it, vi } from 'vitest';
import { RESOURCE_REPO_KEY } from '../resourceRepo';
import type { ResourceRepo } from '../resourceRepo';
import ToolsetForm from './ToolsetForm.vue';

// Scenarios de ToolsetForm.sdd. Les mocks ont la forme EXACTE des lignes de miryad-core 0.5.0
// (PrivateToolsetModel / ToolsetModel, `active`/`draft` = lymaille::Toolset, DEC-18).

function fakeRepo(overrides: Partial<ResourceRepo> = {}): ResourceRepo {
  return {
    list: vi.fn().mockResolvedValue({ items: [], total: 0 }),
    get: vi.fn(),
    create: vi.fn(),
    update: vi.fn(),
    remove: vi.fn(),
    duplicateToPrivate: vi.fn(),
    me: vi.fn().mockResolvedValue({ isAdmin: true }),
    probeProviderModels: vi.fn().mockResolvedValue([]),
    probeMcpTools: vi.fn().mockResolvedValue([]),
    listGroups: vi.fn().mockResolvedValue([]),
    activateToolset: vi.fn(),
    discardToolsetDraft: vi.fn(),
    ...overrides,
  };
}

/** Un skill de lymaille (`Skill`). */
function skill(name: string, description: string, body: string) {
  return {
    name,
    description,
    body,
    license: null,
    compatibility: null,
    metadata: {},
    annexes: {},
  };
}

/** Un toolset de lymaille (`Toolset`). */
function toolset(overrides: Record<string, unknown> = {}) {
  return {
    name: 'ops',
    description: 'Outils d\'exploitation',
    version: '1.0.0',
    source: 'fn main() { let x = 42; }',
    skills: {},
    requirements: {},
    params: {},
    roles: {},
    dependencies: [],
    ...overrides,
  };
}

/** Ligne `lymaille_toolsets` (privé, `PrivateToolsetModel` de miryad-core 0.5.0). */
function toolsetRow(active: Record<string, unknown>, draft: Record<string, unknown> | null = null) {
  return {
    id: 2,
    owner_id: 3,
    toolset_id: 'ops',
    version: '1.0.0',
    active,
    draft,
    created_at: '2026-12-01T00:00:00Z',
  };
}

const montes: ReturnType<typeof mount>[] = [];

function monter(
  repo: ResourceRepo,
  props: Record<string, unknown> = {},
  extraProvides: Record<string, unknown> = {},
) {
  const wrapper = mount(ToolsetForm, {
    props,
    attachTo: document.body,
    global: { provide: { [RESOURCE_REPO_KEY]: repo, ...extraProvides } },
  });
  montes.push(wrapper);
  return wrapper;
}

// jsdom n'implémente pas getClientRects, requis par CodeMirror pour le layout (même polyfill que
// les tests du frontend montant CodeMirror).
const textProto = Text.prototype as unknown as Record<string, unknown>;
let gcSauve: unknown;
let gbSauve: unknown;
beforeAll(() => {
  gcSauve = textProto.getClientRects;
  gbSauve = textProto.getBoundingClientRect;
  textProto.getClientRects = () =>
    ({ item: () => null, length: 0, [Symbol.iterator]: function* () {} }) as unknown as DOMRectList;
  textProto.getBoundingClientRect = () =>
    ({ top: 0, left: 0, width: 0, height: 0, bottom: 0, right: 0, x: 0, y: 0 }) as DOMRect;
});
afterAll(() => {
  textProto.getClientRects = gcSauve;
  textProto.getBoundingClientRect = gbSauve;
});

afterEach(() => {
  montes.splice(0).forEach((w) => w.unmount());
});

describe('ToolsetForm', () => {
  it('éditeur de source : la source Rhai est dans un éditeur de code, jamais exécutée', async () => {
    const repo = fakeRepo();
    // Syntaxe invalide pour un évaluateur Rhai : si le formulaire l'exécutait, le montage échouerait.
    const source = 'let x = {{{ ; throw new Error("ne jamais exécuter");';
    const row = toolsetRow(toolset({ source }));

    const wrapper = monter(repo, { row });
    await flushPromises();

    const editor = wrapper.find('.cm-editor');
    expect(editor.exists(), 'la source est dans un éditeur CodeMirror').toBe(true);
    expect(wrapper.get('.cm-content').text()).toContain('let x = {{{');
  });

  // Scenario « source colorée et libellé » (ToolsetForm.sdd, alpha.21) : le libellé
  // est exactement « Source » — pas de mention du langage ni de « jamais exécutée ».
  it('source colorée et libellé : le libellé du champ est exactement « Source »', async () => {
    const repo = fakeRepo();
    const row = toolsetRow(toolset());

    const wrapper = monter(repo, { row });
    await flushPromises();

    const label = wrapper
      .get('[data-testid="source-editor"]')
      .element.closest('label')
      ?.querySelector('.field-label');
    expect(label?.textContent?.trim(), 'le libellé du champ source').toBe('Source');
    expect(label?.textContent ?? '').not.toContain('Rhai');
    expect(label?.textContent ?? '').not.toContain('jamais exécutée');
  });

  // Scenario « source colorée et libellé » : avec le port `vanyline.codeHighlighter`
  // fourni, il est interrogé avec la langue `rhai` et son thème est monté ; l'éditeur
  // s'affiche. Sans port (test « éditeur de source » ci-dessus), l'éditeur existe aussi.
  it('source colorée et libellé : le port vanyline.codeHighlighter est interrogé avec « rhai »', async () => {
    const repo = fakeRepo();
    const row = toolsetRow(toolset());
    const languageExt = EditorView.theme({});
    const themeExt = EditorView.theme({});
    const language = vi.fn(() => languageExt);

    const wrapper = monter(
      repo,
      { row },
      { 'vanyline.codeHighlighter': { language, theme: themeExt } },
    );
    await flushPromises();

    expect(language).toHaveBeenCalledWith('rhai');
    expect(wrapper.find('.cm-editor').exists(), 'l\'éditeur s\'affiche avec le port fourni').toBe(true);
  });

  it('brouillon puis activation : la modification écrit le brouillon, puis POST …/activate', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.update).mockResolvedValue({});
    vi.mocked(repo.activateToolset).mockResolvedValue({ name: 'ops', version: '1.1.0', previous_version: '1.0.0' });
    const row = toolsetRow(toolset());

    const wrapper = monter(repo, { row });
    await flushPromises();

    // Modification de la source (l'éditeur est piloté par le modèle du formulaire).
    const vm = wrapper.vm as unknown as { sourceText: string };
    vm.sourceText = 'let x = 43;';
    await flushPromises();
    await wrapper.get('form').trigger('submit');

    expect(repo.update).toHaveBeenCalledTimes(1);
    const [resource, id, patch] = vi.mocked(repo.update).mock.calls[0] as [string, number, Record<string, unknown>];
    expect(resource).toBe('lymaille_toolsets');
    expect(id).toBe(2);
    expect(patch.draft).toMatchObject({ name: 'ops', source: 'let x = 43;' });

    // Activation : POST …/toolsets/{name}/activate via le dépôt.
    await wrapper.get('[data-testid="activate"]').trigger('click');
    expect(repo.activateToolset).toHaveBeenCalledWith('ops');
  });

  it('skills sans écran propre : deux skills éditables dans le formulaire du toolset', async () => {
    const repo = fakeRepo();
    const row = toolsetRow(
      toolset({
        skills: {
          skill_a: skill('skill_a', 'Description A', 'Corps A'),
          skill_b: skill('skill_b', 'Description B', 'Corps B'),
        },
      }),
    );

    const wrapper = monter(repo, { row });
    await flushPromises();

    // Deux entrées de skill éditables : nom, description, corps markdown.
    expect((wrapper.get('#skill-name-0').element as HTMLInputElement).value).toBe('skill_a');
    expect((wrapper.get('#skill-desc-0').element as HTMLInputElement).value).toBe('Description A');
    expect((wrapper.get('#skill-body-0').element as HTMLTextAreaElement).value).toBe('Corps A');
    expect((wrapper.get('#skill-name-1').element as HTMLInputElement).value).toBe('skill_b');
    expect((wrapper.get('#skill-desc-1').element as HTMLInputElement).value).toBe('Description B');
    expect((wrapper.get('#skill-body-1').element as HTMLTextAreaElement).value).toBe('Corps B');
  });

  // Scenarios « Seconde passe (2026-12-11) » : prop `space`, nom figé en
  // modification, retour d'activation avec la version.
  it('création au catalogue : create de la ressource de catalogue avec G_…, un nom sans G_ est refusé avant envoi', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.create).mockResolvedValue(toolsetRow(toolset({ name: 'G_ops' })));
    const createMock = vi.mocked(repo.create);

    const wrapper = monter(repo, { space: 'catalog' });
    await flushPromises();

    // Un nom `G_ops` : create de la ressource de catalogue.
    await wrapper.get('#toolset-name').setValue('G_ops');
    await wrapper.get('form').trigger('submit');
    await flushPromises();
    expect(createMock).toHaveBeenCalledTimes(1);
    expect(createMock.mock.calls[0][0]).toBe('lymaille_catalog_toolsets');

    // Un nom `ops` sans le préfixe : refusé AVANT l'envoi, avec un message
    // (formulaire neuf — après la première création, le nom est figé).
    const refus = monter(repo, { space: 'catalog' });
    await flushPromises();
    await refus.get('#toolset-name').setValue('ops');
    await refus.get('form').trigger('submit');
    await flushPromises();
    expect(createMock).toHaveBeenCalledTimes(1); // toujours la première création
    expect(refus.get('[role="alert"]').text()).toContain('G_');
  });

  it('nom figé en modification : le champ nom est verrouillé (le serveur le refuse)', async () => {
    const repo = fakeRepo();
    const row = toolsetRow(toolset());

    const wrapper = monter(repo, { row });
    await flushPromises();

    const nom = wrapper.get('#toolset-name');
    const verrouille = nom.attributes('readonly') !== undefined || nom.attributes('disabled') !== undefined;
    expect(verrouille, 'le nom est verrouillé en modification').toBe(true);
  });

  // Scenario « pas d'activation d'une saisie non enregistrée »
  // (ToolsetForm.sdd) : « Activer » est inactif tant qu'une modification —
  // n'importe quel champ, source CodeMirror comprise — n'est pas enregistrée.
  it('pas d\'activation d\'une saisie non enregistrée : « Activer » inactif tant que la modification n\'est pas enregistrée', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.update).mockResolvedValue({});
    const row = toolsetRow(toolset());

    const wrapper = monter(repo, { row });
    await flushPromises();

    // Rien de modifié : « Activer » actif.
    expect(wrapper.get('[data-testid="activate"]').attributes('disabled')).toBeUndefined();

    // Modification de la description sans enregistrer : inactif.
    await wrapper.get('#toolset-description').setValue('description modifiée');
    await flushPromises();
    expect(wrapper.get('[data-testid="activate"]').attributes('disabled')).toBeDefined();

    // Modification via la source (CodeMirror, pilotée par le modèle du formulaire) : inactif aussi.
    const vm = wrapper.vm as unknown as { sourceText: string };
    vm.sourceText = 'let x = 44;';
    await flushPromises();
    expect(wrapper.get('[data-testid="activate"]').attributes('disabled')).toBeDefined();

    // Enregistrement : « Activer » redevient actif.
    await wrapper.get('form').trigger('submit');
    await flushPromises();
    expect(repo.update).toHaveBeenCalledTimes(1);
    expect(wrapper.get('[data-testid="activate"]').attributes('disabled')).toBeUndefined();
  });

  it('retour d\'activation : la réussite est affichée avec la version', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.update).mockResolvedValue({});
    vi.mocked(repo.activateToolset).mockResolvedValue({ name: 'ops', version: '1.1.0', previous_version: '1.0.0' });
    const row = toolsetRow(toolset());

    const wrapper = monter(repo, { row });
    await flushPromises();
    await wrapper.get('[data-testid="activate"]').trigger('click');
    await flushPromises();

    expect(repo.activateToolset).toHaveBeenCalledWith('ops');
    const retour = wrapper.get('[data-testid="activation-result"]');
    expect(retour.text()).toContain('1.1.0');
  });
});