import { flushPromises, mount } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { RESOURCE_REPO_KEY } from '../resourceRepo';
import type { ResourceRepo } from '../resourceRepo';
import ContextForm from './ContextForm.vue';

// Scenarios de ContextForm.sdd. Les mocks ont la forme EXACTE des lignes de miryad-core 0.5.0
// (UserContextModel `lymaille_contexts`, CatalogContextModel `lymaille_catalog_contexts`,
// `context` = lymaille::ToolsetContext).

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

/** Toolset privé (`PrivateToolsetModel` de miryad-core 0.5.0). */
function toolsetRow(toolsetId: string) {
  return { id: 11, toolset_id: toolsetId, version: '1.0.0', active: null, draft: null, created_at: 'x' };
}

/** Contexte personnel (`UserContextModel` de miryad-core 0.5.0). */
function userContextRow(overrides: Record<string, unknown> = {}) {
  return {
    id: 3,
    owner_id: 2,
    name: 'mon-ctx',
    context: { name: 'mon-ctx', level: 'user', parameters: {}, roles: {}, overrides: {} },
    context_type: 'G_home',
    created_at: '2026-12-01T00:00:00Z',
    ...overrides,
  };
}

/** Contexte du catalogue (`CatalogContextModel` de miryad-core 0.5.0). */
function catalogContextRow(name: string, toolsets?: string[]) {
  const context: Record<string, unknown> = { name, level: 'shared', parameters: {}, roles: {}, overrides: {} };
  if (toolsets !== undefined) context.toolsets = toolsets;
  return {
    id: 5,
    name,
    context,
    context_type: 'G_home',
    created_at: '2026-12-01T00:00:00Z',
    managed_by: 'host',
    managed_version: '1.0.0',
    managed_digest: 'abc123',
  };
}

const montes: ReturnType<typeof mount>[] = [];

function monter(repo: ResourceRepo, props: Record<string, unknown> = {}) {
  const wrapper = mount(ContextForm, {
    props,
    attachTo: document.body,
    global: { provide: { [RESOURCE_REPO_KEY]: repo } },
  });
  montes.push(wrapper);
  return wrapper;
}

afterEach(() => {
  montes.splice(0).forEach((w) => w.unmount());
});

let createMock: ReturnType<typeof vi.fn> | null = null;
let updateMock: ReturnType<typeof vi.fn> | null = null;

describe('ContextForm', () => {
  it('contexte privé : un utilisateur ordinaire crée via create de lymaille_contexts', async () => {
    const repo = fakeRepo({ me: vi.fn().mockResolvedValue({ isAdmin: false }) });
    vi.mocked(repo.create).mockResolvedValue(userContextRow({ name: 'ctx' }));
    createMock = vi.mocked(repo.create);

    const wrapper = monter(repo);
    await flushPromises();
    await wrapper.get('#context-name').setValue('ctx');
    await wrapper.get('form').trigger('submit');

    expect(createMock).toHaveBeenCalledTimes(1);
    const [resource, body] = createMock.mock.calls[0] as [string, Record<string, unknown>];
    expect(resource).toBe('lymaille_contexts');
    expect(body.name).toBe('ctx');
    expect(body.context).toMatchObject({ name: 'ctx', level: 'user' });
    // Liste de toolsets vide : la clé n'est pas écrite (lymaille : « an empty list is not written »).
    expect('toolsets' in (body.context as Record<string, unknown>)).toBe(false);
  });

  it('toolsets du contexte : cochés dans l\'ordre choisi, puis retirés tous', async () => {
    const repo = fakeRepo({
      list: vi.fn().mockImplementation(async (resource: string) =>
        resource === 'lymaille_toolsets'
          ? { items: [toolsetRow('t1'), toolsetRow('t2')], total: 2 }
          : { items: [], total: 0 },
      ),
    });
    vi.mocked(repo.update).mockResolvedValue({});
    updateMock = vi.mocked(repo.update);
    const row = catalogContextRow('G_home');

    const wrapper = monter(repo, { row });
    await flushPromises();

    // On coche t1 puis t2 (l'ordre du choix est l'ordre de la liste).
    await wrapper.get('input[type="checkbox"][value="t1"]').setValue(true);
    await wrapper.get('input[type="checkbox"][value="t2"]').setValue(true);
    await wrapper.get('form').trigger('submit');
    let patch = updateMock.mock.calls[0][2] as { context?: Record<string, unknown> };
    expect(patch.context).toHaveProperty('toolsets', ['t1', 't2']);

    // On les retire tous : la clé est absente (ou vide — les deux se lisent pareil côté serveur).
    await wrapper.get('input[type="checkbox"][value="t1"]').setValue(false);
    await wrapper.get('input[type="checkbox"][value="t2"]').setValue(false);
    await wrapper.get('form').trigger('submit');
    patch = updateMock.mock.calls[1][2] as { context?: Record<string, unknown> };
    const toolsets = patch.context?.toolsets;
    // La clé est absente du contexte reconstruit (ou vide : les deux se lisent pareil côté serveur).
    expect(toolsets ?? []).toEqual([]);
  });

  it('toolset du contexte invisible : le nom reste affiché et n\'est pas retiré à l\'enregistrement', async () => {
    const repo = fakeRepo({
      list: vi.fn().mockImplementation(async (resource: string) =>
        resource === 'lymaille_toolsets' ? { items: [toolsetRow('t1')], total: 1 } : { items: [], total: 0 },
      ),
    });
    vi.mocked(repo.update).mockResolvedValue({});
    updateMock = vi.mocked(repo.update);
    const row = catalogContextRow('G_home', ['G_ghost', 't1']);

    const wrapper = monter(repo, { row });
    await flushPromises();

    // Le toolset invisible est affiché (coché) même absent des listes.
    const fantome = wrapper.get('input[type="checkbox"][value="G_ghost"]');
    expect((fantome.element as HTMLInputElement).checked).toBe(true);

    // On change le type de contexte et on ajoute un toolset (autre chose) :
    // l'enregistrement préserve le nom invisible.
    await wrapper.get('#context-type').setValue('G_autre');
    await wrapper.get('.add-toolset input').setValue('t2');
    await wrapper.get('.add-toolset button').trigger('click');
    await wrapper.get('form').trigger('submit');
    const patch = updateMock.mock.calls[0][2] as { context?: Record<string, unknown> };
    expect(patch.context?.toolsets).toEqual(['G_ghost', 't1', 't2']);
  });

  it('catalogue refusé : un 403 s\'affiche « droits insuffisants »', async () => {
    const repo = fakeRepo({ me: vi.fn().mockResolvedValue({ isAdmin: false }) });
    const erreur = Object.assign(new Error('MRD-REST-002: access denied'), { status: 403 });
    vi.mocked(repo.update).mockRejectedValue(erreur);
    const row = catalogContextRow('G_home');

    const wrapper = monter(repo, { row });
    await flushPromises();
    await wrapper.get('#context-type').setValue('G_autre');
    await wrapper.get('form').trigger('submit');
    await flushPromises();

    const affiche = wrapper.get('[role="alert"]').text().toLowerCase();
    expect(affiche).toContain('droits insuffisants');
  });

  // Scenarios « Seconde passe (2026-12-11) » : prop `space`, nom figé en modification.
  it('création au catalogue : create de la ressource de catalogue avec G_…, un nom sans G_ est refusé avant envoi', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.create).mockResolvedValue(catalogContextRow('G_ops'));
    const createMock = vi.mocked(repo.create);

    const wrapper = monter(repo, { space: 'catalog' });
    await flushPromises();

    // Un nom `G_ops` : create de la ressource de catalogue.
    await wrapper.get('#context-name').setValue('G_ops');
    await wrapper.get('form').trigger('submit');
    await flushPromises();
    expect(createMock).toHaveBeenCalledTimes(1);
    expect(createMock.mock.calls[0][0]).toBe('lymaille_catalog_contexts');

    // Un nom `ops` sans le préfixe : refusé AVANT l'envoi, avec un message
    // (formulaire neuf — après la première création, le nom est figé).
    const refus = monter(repo, { space: 'catalog' });
    await flushPromises();
    await refus.get('#context-name').setValue('ops');
    await refus.get('form').trigger('submit');
    await flushPromises();
    expect(createMock).toHaveBeenCalledTimes(1); // toujours la première création
    expect(refus.get('[role="alert"]').text()).toContain('G_');
  });

  it('création au privé : un nom G_… est refusé avant envoi', async () => {
    const repo = fakeRepo();
    const createMock = vi.mocked(repo.create);

    const wrapper = monter(repo); // `space` par défaut : privé
    await flushPromises();
    await wrapper.get('#context-name').setValue('G_ops');
    await wrapper.get('form').trigger('submit');
    await flushPromises();

    expect(createMock).not.toHaveBeenCalled();
    expect(wrapper.get('[role="alert"]').text()).toContain('G_');
  });

  // Scenario « niveau selon l'espace » (ContextForm.sdd) : le niveau suit l'espace
  // et n'est pas choisi — `shared` au catalogue, `user` en privé (le serveur
  // refuse le reste : « catalog contexts have level shared »).
  it('niveau selon l\'espace : shared au catalogue, user en privé, sans choix dans le formulaire', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.create).mockResolvedValue(catalogContextRow('G_ops'));
    createMock = vi.mocked(repo.create);

    const wrapper = monter(repo, { space: 'catalog' });
    await flushPromises();
    await wrapper.get('#context-name').setValue('G_ops');
    await wrapper.get('form').trigger('submit');
    await flushPromises();
    const body = createMock.mock.calls[0][1] as Record<string, unknown>;
    expect((body.context as Record<string, unknown>).level).toBe('shared');
    // Le niveau n'est pas choisi : aucun sélecteur de niveau dans le formulaire.
    expect(wrapper.find('select').exists()).toBe(false);

    // En privé, avec les valeurs par défaut : level user.
    const repoPrive = fakeRepo();
    vi.mocked(repoPrive.create).mockResolvedValue(userContextRow());
    const wrapperPrive = monter(repoPrive);
    await flushPromises();
    await wrapperPrive.get('#context-name').setValue('ctx');
    await wrapperPrive.get('form').trigger('submit');
    await flushPromises();
    const bodyPrive = vi.mocked(repoPrive.create).mock.calls[0][1] as Record<string, unknown>;
    expect((bodyPrive.context as Record<string, unknown>).level).toBe('user');
  });

  it('nom figé en modification : le champ nom est verrouillé (le serveur le refuse)', async () => {
    const repo = fakeRepo();
    const wrapper = monter(repo, { row: userContextRow() });
    await flushPromises();

    const nom = wrapper.get('#context-name');
    const verrouille = nom.attributes('readonly') !== undefined || nom.attributes('disabled') !== undefined;
    expect(verrouille, 'le nom est verrouillé en modification').toBe(true);
  });

  // Scenario « l'aide du type de contexte » (ContextForm.sdd) : le champ du type dit qu'on
  // saisit `G_<nom>` (type du catalogue) ou le nom d'un type privé ; celui d'un contexte du
  // catalogue ne change pas.
  it("l'aide du type de contexte : G_<nom> ou un type privé en personnel, inchangé au catalogue", async () => {
    const repo = fakeRepo();

    // Formulaire d'un contexte personnel (espace privé par défaut, création).
    const prives = monter(repo);
    await flushPromises();
    const aidePrivee = prives.get('#context-type').attributes('placeholder') ?? '';
    expect(aidePrivee, 'le champ du type personnel mentionne le catalogue').toContain('G_');
    expect(aidePrivee.toLowerCase(), 'le champ du type personnel mentionne les types privés').toContain('privé');

    // Le champ d'un contexte du catalogue ne change pas.
    const catalogue = monter(repo, { row: catalogContextRow('G_home') });
    await flushPromises();
    expect(catalogue.get('#context-type').attributes('placeholder')).toBe(
      "nom d'un type de contexte du catalogue",
    );
  });
});