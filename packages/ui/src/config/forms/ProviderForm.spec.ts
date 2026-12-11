import { flushPromises, mount } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { RESOURCE_REPO_KEY } from '../resourceRepo';
import type { ResourceRepo } from '../resourceRepo';
import ProviderForm from './ProviderForm.vue';

// Scenarios de ProviderForm.sdd. Les mocks ont la forme EXACTE des lignes de miryad-core 0.5.0
// (ProviderModel, `provider` = lymaille::Provider — références seules, jamais de secret).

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
    activateToolset: vi.fn(),
    discardToolsetDraft: vi.fn(),
    ...overrides,
  };
}

/** Ligne `lymaille_providers` (`ProviderModel` de miryad-core 0.5.0). La référence de secret
 *  nomme une variable `VNL_SECRET_…` de l'application (`app/src/secrets.sdd`). */
function providerRow(overrides: Record<string, unknown> = {}) {
  return {
    id: 8,
    name: 'moteur',
    kind: 'openai',
    level: 'user',
    provider: {
      name: 'moteur',
      kind: 'openai',
      address: 'https://api.example.test/v1',
      auth: 'VNL_SECRET_INFERENCE_API_KEY',
      level: 'user',
    },
    created_at: '2026-12-01T00:00:00Z',
    ...overrides,
  };
}

const montes: ReturnType<typeof mount>[] = [];

function monter(repo: ResourceRepo, props: Record<string, unknown> = {}) {
  const wrapper = mount(ProviderForm, {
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

describe('ProviderForm', () => {
  it('aucun champ de clé : auth est une référence en clair, aucun champ de valeur de secret', async () => {
    const repo = fakeRepo();
    const row = providerRow();

    const wrapper = monter(repo, { row });
    await flushPromises();

    const auth = wrapper.get('#provider-auth');
    expect(auth.attributes('type')).toBe('text');
    expect((auth.element as HTMLInputElement).value).toBe('VNL_SECRET_INFERENCE_API_KEY');
    // Aucun champ de valeur de secret (pas de `password`) dans tout le formulaire.
    expect(wrapper.findAll('input[type="password"]')).toHaveLength(0);
    expect(wrapper.findAll('textarea')).toHaveLength(0);
  });

  it('lister les modèles : la liste affichée, en cas d\'échec le message de l\'erreur', async () => {
    const probe = vi.fn().mockResolvedValue(['gpt-x', 'gpt-y']);
    const repo = fakeRepo({ probeProviderModels: probe });
    const row = providerRow();

    const wrapper = monter(repo, { row });
    await flushPromises();
    await wrapper.get('[data-testid="list-models"]').trigger('click');
    await flushPromises();

    expect(probe).toHaveBeenCalledWith(8);
    const liste = wrapper.get('[data-testid="provider-models"]').text();
    expect(liste).toContain('gpt-x');
    expect(liste).toContain('gpt-y');

    // Échec : le message de l'erreur est présenté (502/504/422), la liste n'est jamais persistée.
    probe.mockRejectedValue(Object.assign(new Error('MRD-PROBE-502: fournisseur injoignable'), { status: 502 }));
    await wrapper.get('[data-testid="list-models"]').trigger('click');
    await flushPromises();
    const message = wrapper.get('[role="alert"]').text();
    expect(message).toContain('MRD-PROBE-502');
    expect(message).toContain('fournisseur injoignable');
  });

  it('création puis modification : create, puis update avec la ligne complète fusionnée', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.create).mockResolvedValue(providerRow());
    vi.mocked(repo.update).mockResolvedValue({});
    const createMock = vi.mocked(repo.create);
    const updateMock = vi.mocked(repo.update);

    // Création : formulaire vide rempli.
    const creation = monter(repo);
    await flushPromises();
    await creation.get('#provider-name').setValue('nouveau');
    await creation.get('#provider-kind').setValue('ollama');
    await creation.get('#provider-address').setValue('https://ollama.example.test');
    await creation.get('form').trigger('submit');

    expect(createMock).toHaveBeenCalledTimes(1);
    const [resource, body] = createMock.mock.calls[0] as [string, Record<string, unknown>];
    expect(resource).toBe('lymaille_providers');
    expect(body.provider).toMatchObject({
      name: 'nouveau',
      kind: 'ollama',
      address: 'https://ollama.example.test',
    });

    // Modification : ligne existante, adresse changée — patch avec la définition fusionnée.
    const row = providerRow();
    const modification = monter(repo, { row });
    await flushPromises();
    await modification.get('#provider-address').setValue('https://v2.example.test');
    await modification.get('form').trigger('submit');

    expect(updateMock).toHaveBeenCalledTimes(1);
    const [resourceUpdate, id, patch] = updateMock.mock.calls[0] as [string, number, Record<string, unknown>];
    expect(resourceUpdate).toBe('lymaille_providers');
    expect(id).toBe(8);
    expect(patch.provider).toMatchObject({
      name: 'moteur',
      kind: 'openai',
      address: 'https://v2.example.test',
      auth: 'VNL_SECRET_INFERENCE_API_KEY',
      level: 'user',
    });
  });

  // Task « Référence de secret au préfixe VNL_SECRET_ (2026-12-11, test d'abord) » :
  // la référence nomme une variable VNL_SECRET_… de l'application ; un autre nom
  // est refusé avant l'envoi (ProviderForm.sdd `Handles`).
  it('référence sans le préfixe : rien n\'est envoyé et un message demande un nom VNL_SECRET_…', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.create).mockResolvedValue(providerRow());
    vi.mocked(repo.update).mockResolvedValue({});
    const createMock = vi.mocked(repo.create);
    const updateMock = vi.mocked(repo.update);

    // Création avec une référence sans le préfixe : refus avant envoi.
    const creation = monter(repo);
    await flushPromises();
    await creation.get('#provider-name').setValue('nouveau');
    await creation.get('#provider-kind').setValue('ollama');
    await creation.get('#provider-address').setValue('https://ollama.example.test');
    await creation.get('#provider-auth').setValue('COOKIE_SECRET');
    await creation.get('form').trigger('submit');
    await flushPromises();

    expect(createMock).not.toHaveBeenCalled();
    const message = creation.get('[role="alert"]').text();
    expect(message).toContain('VNL_SECRET_');

    // Une référence au préfixe passe.
    await creation.get('#provider-auth').setValue('VNL_SECRET_COOKIE');
    await creation.get('form').trigger('submit');
    await flushPromises();
    expect(createMock).toHaveBeenCalledTimes(1);

    // Modification d'une ligne dont la référence n'a pas le préfixe : refus aussi.
    const row = providerRow({
      provider: { name: 'moteur', kind: 'openai', address: 'https://api.example.test/v1', auth: 'COOKIE_SECRET', level: 'user' },
    });
    const modification = monter(repo, { row });
    await flushPromises();
    await modification.get('#provider-address').setValue('https://v2.example.test');
    await modification.get('form').trigger('submit');
    await flushPromises();
    expect(updateMock).not.toHaveBeenCalled();
    expect(modification.get('[role="alert"]').text()).toContain('VNL_SECRET_');
  });
});
