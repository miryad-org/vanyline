import { flushPromises, mount } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { RESOURCE_REPO_KEY } from '../resourceRepo';
import type { ResourceRepo } from '../resourceRepo';
import ContextTypeForm from './ContextTypeForm.vue';

// Scenarios de ContextTypeForm.sdd. Les mocks ont la forme EXACTE des lignes de miryad-core
// 0.5.0 (ContextTypeModel, `active`/`draft` = lymaille::ContextType).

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

/** Ligne `lymaille_catalog_context_types` (`ContextTypeModel` de miryad-core 0.5.0). */
function contextTypeRow(overrides: Record<string, unknown> = {}) {
  return {
    id: 4,
    name: 'G_sandbox',
    version: '1.0.0',
    allowed_agents: ['G_home'],
    script_grants: { toolsets: [], modules: [] },
    active: {
      name: 'G_sandbox',
      version: '1.0.0',
      schema: {},
      roles: [],
      includes: [],
      default_agent: null,
      session_kind: null,
    },
    draft: null,
    created_at: '2026-12-01T00:00:00Z',
    managed_by: null,
    managed_version: null,
    managed_digest: null,
    ...overrides,
  };
}

const montes: ReturnType<typeof mount>[] = [];

function monter(repo: ResourceRepo, props: Record<string, unknown> = {}) {
  const wrapper = mount(ContextTypeForm, {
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

let updateMock: ReturnType<typeof vi.fn> | null = null;

describe('ContextTypeForm', () => {
  it('un brouillon n\'est pas publié par mégarde : les champs montrent la version active, `active` est écrit depuis eux, `draft` inchangé et signalé', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.update).mockResolvedValue({});
    updateMock = vi.mocked(repo.update);
    // Type avec une version active ET un brouillon différent.
    const row = contextTypeRow({
      version: '1.0.0',
      active: {
        name: 'G_sandbox',
        version: '1.0.0',
        schema: {},
        roles: [],
        includes: [],
        default_agent: null,
        session_kind: null,
      },
      draft: {
        name: 'G_sandbox',
        version: '2.0.0',
        schema: { brouillon: true },
        roles: [],
        includes: [],
        default_agent: null,
        session_kind: null,
      },
    });

    const wrapper = monter(repo, { row });
    await flushPromises();

    // Les champs montrent la version active, pas le brouillon.
    expect((wrapper.get('#ctype-version').element as HTMLInputElement).value).toBe('1.0.0');
    expect((wrapper.get('#ctype-schema').element as HTMLTextAreaElement).value).not.toContain('brouillon');
    // Une ligne signale qu'un brouillon existe.
    expect(wrapper.text()).toContain('brouillon');

    await wrapper.get('form').trigger('submit');
    await flushPromises();

    expect(updateMock).toHaveBeenCalledTimes(1);
    const patch = updateMock.mock.calls[0][2] as Record<string, unknown>;
    // `active` est écrit depuis les champs (version active) ; `draft` jamais envoyé.
    expect(patch).toHaveProperty('active');
    expect((patch.active as Record<string, unknown>).version).toBe('1.0.0');
    expect(patch).not.toHaveProperty('draft');
  });

  it('droits de script d\'un type d\'écran : script_grants porte { toolsets: […], modules: [] }', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.update).mockResolvedValue({});
    updateMock = vi.mocked(repo.update);
    const row = contextTypeRow();

    const wrapper = monter(repo, { row });
    await flushPromises();
    await wrapper.get('#ctype-grant-toolsets').setValue('G_ops');
    await wrapper.get('form').trigger('submit');

    expect(updateMock).toHaveBeenCalledTimes(1);
    const patch = updateMock.mock.calls[0][2] as Record<string, unknown>;
    expect(patch.script_grants).toEqual({ toolsets: ['G_ops'], modules: [] });
  });

  it('forme invalide : un script_grants sans modules est refusé avant l\'envoi, message explicite', async () => {
    const repo = fakeRepo();
    updateMock = vi.mocked(repo.update);
    // Ligne dont la colonne script_grants est mal formée (pas de clé `modules`).
    const row = contextTypeRow({ script_grants: { toolsets: ['G_ops'] } });

    const wrapper = monter(repo, { row });
    await flushPromises();
    await wrapper.get('form').trigger('submit');
    await flushPromises();

    expect(updateMock).not.toHaveBeenCalled();
    expect(repo.create).not.toHaveBeenCalled();
    const message = wrapper.get('[role="alert"]').text();
    expect(message).toContain('script_grants');
    expect(message).toContain('toolsets');
    expect(message).toContain('modules');
  });

  // Task « Seconde passe (2026-12-11) » : nom figé en modification
  // (ContextTypeForm.sdd `Handles` : le serveur le refuse).
  it('nom figé en modification : le champ nom est verrouillé', async () => {
    const repo = fakeRepo();
    const wrapper = monter(repo, { row: contextTypeRow() });
    await flushPromises();

    const nom = wrapper.get('#ctype-name');
    const verrouille = nom.attributes('readonly') !== undefined || nom.attributes('disabled') !== undefined;
    expect(verrouille, 'le nom est verrouillé en modification').toBe(true);
  });

  // Scenario « aucun agent autorisé » (ContextTypeForm.sdd) : la création envoie
  // `allowed_agents` TOUJOURS, `[]` compris (le serveur répond 422 sinon).
  it('aucun agent autorisé : la création envoie allowed_agents: [] même vide', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.create).mockResolvedValue(contextTypeRow());

    const wrapper = monter(repo);
    await flushPromises();
    await wrapper.get('#ctype-name').setValue('G_nouveau');
    await wrapper.get('form').trigger('submit');
    await flushPromises();

    expect(repo.create).toHaveBeenCalledTimes(1);
    const body = vi.mocked(repo.create).mock.calls[0][1] as Record<string, unknown>;
    expect(body).toHaveProperty('allowed_agents');
    expect(body.allowed_agents).toEqual([]);
  });

  it('nom libre en création : le champ nom est éditable', async () => {
    const repo = fakeRepo();
    const wrapper = monter(repo);
    await flushPromises();

    const nom = wrapper.get('#ctype-name');
    expect(nom.attributes('readonly')).toBeUndefined();
    expect(nom.attributes('disabled')).toBeUndefined();
  });
});