import { flushPromises, mount } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { RESOURCE_REPO_KEY } from '../resourceRepo';
import type { ResourceRepo } from '../resourceRepo';
import AgentForm from './AgentForm.vue';

// Scenarios de AgentForm.sdd. Les mocks ont la forme EXACTE des lignes de miryad-core 0.5.0
// (AgentModel catalogue / PrivateAgentModel privé, `definition` = lymaille::AgentDefinition).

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

/** Ligne `lymaille_agents` (privé, `PrivateAgentModel` de miryad-core 0.5.0). */
function privateAgentRow(definition: Record<string, unknown>) {
  return {
    id: 1,
    owner_id: 2,
    agent_id: String(definition.id),
    kind: String(definition.kind),
    profile: typeof definition.profile === 'string' ? definition.profile : '',
    definition,
    created_at: '2026-12-01T00:00:00Z',
  };
}

/** Ligne `lymaille_catalog_agents` (`AgentModel` de miryad-core 0.5.0). */
function catalogAgentRow(definition: Record<string, unknown>) {
  return {
    id: 7,
    agent_id: String(definition.id),
    kind: String(definition.kind),
    profile: typeof definition.profile === 'string' ? definition.profile : '',
    definition,
    created_at: '2026-12-01T00:00:00Z',
    managed_by: 'host',
    managed_version: '1.0.0',
    managed_digest: 'abc123',
  };
}

const montes: ReturnType<typeof mount>[] = [];

function monter(repo: ResourceRepo, props: Record<string, unknown> = {}) {
  const wrapper = mount(AgentForm, {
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

/** Mock `update` du dépôt courant ; les tests l'installent avant de soumettre. */
let updateMock: ReturnType<typeof vi.fn> | null = null;

/** Définition du dernier patch envoyé à `update`. */
function lastDefinition(): Record<string, unknown> {
  expect(updateMock, 'update non appelé').not.toBeNull();
  const calls = updateMock!.mock.calls;
  const patch = calls[calls.length - 1][2] as { definition?: Record<string, unknown> };
  expect(patch.definition, 'le patch porte une définition').toBeDefined();
  return patch.definition as Record<string, unknown>;
}

describe('AgentForm', () => {
  it('profil vide : le patch porte profile: null (clé présente)', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.update).mockResolvedValue({});
    updateMock = vi.mocked(repo.update);
    const row = privateAgentRow({ id: 'a1', kind: 'work', prompt: 'Tu travailles.', profile: 'p', delegable: [] });

    const wrapper = monter(repo, { row });
    await flushPromises();
    await wrapper.get('#agent-profile').setValue('');
    await wrapper.get('form').trigger('submit');

    const definition = lastDefinition();
    expect(definition).toHaveProperty('profile', null);
    expect('profile' in definition).toBe(true);
  });

  it('agent de travail sans toolsets : la définition envoyée n\'a pas de clé toolsets ni modules', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.update).mockResolvedValue({});
    updateMock = vi.mocked(repo.update);
    // Définition initiale portant des clés héritées : la nature `work` les retire.
    const row = privateAgentRow({
      id: 'a1',
      kind: 'work',
      prompt: 'Tu travailles.',
      delegable: [],
      toolsets: ['legacy'],
      modules: ['legacy-mod'],
    });

    const wrapper = monter(repo, { row });
    await flushPromises();
    await wrapper.get('form').trigger('submit');

    const definition = lastDefinition();
    expect('toolsets' in definition).toBe(false);
    expect('modules' in definition).toBe(false);
  });

  it('restriction d\'un sous-agent : toolsets avec le nom, puis [], puis clé absente', async () => {
    const repo = fakeRepo({
      list: vi.fn().mockImplementation(async (resource: string) =>
        resource === 'lymaille_toolsets'
          ? { items: [{ id: 11, toolset_id: 't1', version: '1.0.0', active: null, draft: null, created_at: 'x' }], total: 1 }
          : resource === 'lymaille_catalog_toolsets'
            ? { items: [{ id: 12, toolset_id: 'G_core', version: '1.0.0', active: null, draft: null, created_at: 'x', managed_by: null, managed_version: null, managed_digest: null }], total: 1 }
            : { items: [], total: 0 },
      ),
    });
    vi.mocked(repo.update).mockResolvedValue({});
    updateMock = vi.mocked(repo.update);
    const row = privateAgentRow({ id: 's1', kind: 'sub', prompt: 'Tu délègues.', delegable: [] });

    const wrapper = monter(repo, { row });
    await flushPromises();

    // Case « Restreindre les toolsets » décochée par défaut ; on la coche puis on choisit t1.
    await wrapper.get('#agent-restrict').setValue(true);
    await wrapper.get('input[type="checkbox"][value="t1"]').setValue(true);
    await wrapper.get('form').trigger('submit');
    expect(lastDefinition()).toHaveProperty('toolsets', ['t1']);

    // On retire t1 (case toujours cochée) : toolsets vaut [].
    await wrapper.get('input[type="checkbox"][value="t1"]').setValue(false);
    await wrapper.get('form').trigger('submit');
    const sans = lastDefinition();
    expect('toolsets' in sans).toBe(true);
    expect(sans.toolsets).toEqual([]);

    // Case décochée : la clé est absente (le sous-agent voit tous les toolsets du contexte).
    await wrapper.get('#agent-restrict').setValue(false);
    await wrapper.get('form').trigger('submit');
    expect('toolsets' in lastDefinition()).toBe(false);
  });

  it('changement de nature : un sub restreint passé en work perd la clé toolsets', async () => {
    const repo = fakeRepo({
      list: vi.fn().mockImplementation(async (resource: string) =>
        resource === 'lymaille_toolsets'
          ? { items: [{ id: 11, toolset_id: 't1', version: '1.0.0', active: null, draft: null, created_at: 'x' }], total: 1 }
          : { items: [], total: 0 },
      ),
    });
    vi.mocked(repo.update).mockResolvedValue({});
    updateMock = vi.mocked(repo.update);
    const row = privateAgentRow({ id: 's1', kind: 'sub', prompt: 'Tu délègues.', delegable: [], toolsets: ['t1'] });

    const wrapper = monter(repo, { row });
    await flushPromises();
    await wrapper.get('#agent-kind').setValue('work');
    await wrapper.get('form').trigger('submit');

    expect('toolsets' in lastDefinition()).toBe(false);
  });

  it('catalogue en lecture seule : champs désactivés et « Dupliquer » proposé', async () => {
    const repo = fakeRepo({ me: vi.fn().mockResolvedValue({ isAdmin: false }) });
    const row = catalogAgentRow({ id: 'G_home', kind: 'config', prompt: 'Tu configures.', delegable: [] });

    const wrapper = monter(repo, { row });
    await flushPromises();

    for (const testid of ['#agent-id', '#agent-kind', '#agent-prompt', '#agent-profile']) {
      expect(wrapper.get(testid).attributes('disabled')).toBeDefined();
    }
    const dupliquer = wrapper.get('[data-testid="duplicate"]');
    expect(dupliquer.text()).toBe('Dupliquer');
    expect(dupliquer.attributes('disabled')).toBeUndefined();
  });

  // Scenarios « Seconde passe (2026-12-11) » : prop `space`, nom figé en
  // modification, `profile` choisi dans la liste des profils.
  it('création au catalogue : create de la ressource de catalogue avec G_…, un nom sans G_ est refusé avant envoi', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.create).mockResolvedValue(catalogAgentRow({ id: 'G_ops', kind: 'work', prompt: 'Tu opères.', delegable: [] }));
    const createMock = vi.mocked(repo.create);

    const wrapper = monter(repo, { space: 'catalog' });
    await flushPromises();

    // Un nom `G_ops` : create de la ressource de catalogue.
    await wrapper.get('#agent-id').setValue('G_ops');
    await wrapper.get('#agent-prompt').setValue('Tu opères.');
    await wrapper.get('form').trigger('submit');
    await flushPromises();
    expect(createMock).toHaveBeenCalledTimes(1);
    expect(createMock.mock.calls[0][0]).toBe('lymaille_catalog_agents');

    // Un nom `ops` sans le préfixe : refusé AVANT l'envoi, avec un message
    // (formulaire neuf — après la première création, le nom est figé).
    const refus = monter(repo, { space: 'catalog' });
    await flushPromises();
    await refus.get('#agent-id').setValue('ops');
    await refus.get('#agent-prompt').setValue('Tu opères.');
    await refus.get('form').trigger('submit');
    await flushPromises();
    expect(createMock).toHaveBeenCalledTimes(1); // toujours la première création
    expect(refus.get('[role="alert"]').text()).toContain('G_');
  });

  it('création au privé : un nom G_… est refusé avant envoi, un nom libre passe par la ressource privée', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.create).mockResolvedValue(privateAgentRow({ id: 'a1', kind: 'work', prompt: 'p.', delegable: [] }));
    const createMock = vi.mocked(repo.create);

    const wrapper = monter(repo); // `space` par défaut : privé
    await flushPromises();

    await wrapper.get('#agent-id').setValue('G_ops');
    await wrapper.get('#agent-prompt').setValue('Tu opères.');
    await wrapper.get('form').trigger('submit');
    await flushPromises();
    expect(createMock).not.toHaveBeenCalled();
    expect(wrapper.get('[role="alert"]').text()).toContain('G_');

    const prive = monter(repo);
    await flushPromises();
    await prive.get('#agent-id').setValue('a1');
    await prive.get('#agent-prompt').setValue('Tu travailles.');
    await prive.get('form').trigger('submit');
    await flushPromises();
    expect(createMock).toHaveBeenCalledTimes(1);
    expect(createMock.mock.calls[0][0]).toBe('lymaille_agents');
  });

  it('nom figé en modification : le champ identifiant est verrouillé (le serveur le refuse)', async () => {
    const repo = fakeRepo();
    const row = privateAgentRow({ id: 'a1', kind: 'work', prompt: 'Tu travailles.', delegable: [] });

    const wrapper = monter(repo, { row });
    await flushPromises();

    const identifiant = wrapper.get('#agent-id');
    const verrouille = identifiant.attributes('readonly') !== undefined || identifiant.attributes('disabled') !== undefined;
    expect(verrouille, 'le nom est verrouillé en modification').toBe(true);
  });

  it('profil choisi dans la liste des profils : le patch porte le nom choisi', async () => {
    const repo = fakeRepo({
      list: vi.fn().mockImplementation(async (resource: string) =>
        resource === 'lymaille_profiles'
          ? { items: [{ id: 21, name: 'rapide', profile: {}, created_at: 'x' }, { id: 22, name: 'lent', profile: {}, created_at: 'x' }], total: 2 }
          : { items: [], total: 0 },
      ),
    });
    vi.mocked(repo.update).mockResolvedValue({});
    updateMock = vi.mocked(repo.update);
    const row = privateAgentRow({ id: 'a1', kind: 'work', prompt: 'Tu travailles.', delegable: [] });

    const wrapper = monter(repo, { row });
    await flushPromises();

    const selecteur = wrapper.get('#agent-profile');
    expect(selecteur.element.tagName, 'le profil est choisi dans une liste').toBe('SELECT');
    await selecteur.setValue('lent');
    await wrapper.get('form').trigger('submit');

    const definition = lastDefinition();
    expect(definition).toHaveProperty('profile', 'lent');
  });
});