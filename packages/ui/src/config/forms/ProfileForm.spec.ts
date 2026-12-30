import { flushPromises, mount } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { RESOURCE_REPO_KEY } from '../resourceRepo';
import type { ResourceRepo } from '../resourceRepo';
import ProfileForm from './ProfileForm.vue';

// Scenarios de ProfileForm.sdd. Les mocks ont la forme EXACTE des lignes de miryad-core 0.5.0
// (ProfileModel, `profile` = lymaille::ModelProfile).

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

/** Ligne `lymaille_profiles` (`ProfileModel` de miryad-core 0.5.0). */
function profileRow(profileOverrides: Record<string, unknown> = {}) {
  return {
    id: 6,
    name: String(profileOverrides.name ?? 'p'),
    profile: {
      name: 'p',
      provider: 'p1',
      model: 'm1',
      ...profileOverrides,
    },
    created_at: '2026-12-01T00:00:00Z',
  };
}

/** Provider de miryad-core 0.5.0 (`ProviderModel`). */
function providerRow(name: string, id: number) {
  return {
    id,
    name,
    kind: 'openai',
    level: 'user',
    provider: { name, kind: 'openai', address: 'https://api.example.test', auth: null, level: 'user' },
    created_at: '2026-12-01T00:00:00Z',
  };
}

const montes: ReturnType<typeof mount>[] = [];

function monter(repo: ResourceRepo, props: Record<string, unknown> = {}) {
  const wrapper = mount(ProfileForm, {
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

describe('ProfileForm', () => {
  it('modèle choisi parmi ceux du fournisseur : model reçoit le nom', async () => {
    const repo = fakeRepo({
      list: vi.fn().mockResolvedValue({ items: [providerRow('p1', 5)], total: 1 }),
      probeProviderModels: vi.fn().mockResolvedValue(['m1', 'm2']),
    });
    vi.mocked(repo.update).mockResolvedValue({});
    updateMock = vi.mocked(repo.update);

    const wrapper = monter(repo, { row: profileRow() });
    await flushPromises();
    await wrapper.get('[data-testid="list-models"]').trigger('click');
    await flushPromises();

    const selecteur = wrapper.get('#profile-model');
    expect(selecteur.element.tagName).toBe('SELECT');
    await selecteur.setValue('m2');
    await wrapper.get('form').trigger('submit');

    const patch = updateMock.mock.calls[0][2] as { profile?: Record<string, unknown> };
    expect(patch.profile).toMatchObject({ model: 'm2' });
  });

  it('vider la température : le patch porte temperature: null (clé présente)', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.update).mockResolvedValue({});
    updateMock = vi.mocked(repo.update);
    const row = profileRow({ sampling: { temperature: 0.7 } });

    const wrapper = monter(repo, { row });
    await flushPromises();
    await wrapper.get('#profile-temperature').setValue('');
    await wrapper.get('form').trigger('submit');

    const patch = updateMock.mock.calls[0][2] as { profile?: { sampling?: Record<string, unknown> } };
    const sampling = patch.profile?.sampling;
    expect(sampling, 'le patch porte le sampling').toBeDefined();
    expect(sampling as Record<string, unknown>).toHaveProperty('temperature', null);
    expect('temperature' in (sampling as object)).toBe(true);
  });

  it('taille de contexte absente : un avertissement indique que les sessions refuseront de s\'ouvrir', async () => {
    const repo = fakeRepo();
    const row = profileRow(); // sans context_size

    const wrapper = monter(repo, { row });
    await flushPromises();

    const avertissement = wrapper.get('[data-testid="context-size-warning"]').text();
    expect(avertissement.toLowerCase()).toContain('session');
    expect(avertissement.toLowerCase()).toContain('refus');
  });

  // Scenarios « Seconde passe (2026-12-11) » : champs numériques (la valeur que
  // rend un <input type="number"> — nombre ou chaîne — est acceptée),
  // `sampling.extra` conservé, nom figé en modification.
  it('saisir un nombre : la requête part avec le nombre 32000 (champ numérique réel)', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.update).mockResolvedValue({});
    updateMock = vi.mocked(repo.update);
    const row = profileRow();

    const wrapper = monter(repo, { row });
    await flushPromises();

    // VRAIE valeur saisie dans l'input numérique réel (pas une affectation de modèle).
    await wrapper.get('#profile-context-size').setValue('32000');
    await wrapper.get('form').trigger('submit');

    const patch = updateMock.mock.calls[0][2] as { profile?: Record<string, unknown> };
    expect(patch.profile?.context_size).toBe(32000);
  });

  it('les options non éditées survivent : sampling.extra est inchangé quand la température est vidée', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.update).mockResolvedValue({});
    updateMock = vi.mocked(repo.update);
    const row = profileRow({ sampling: { temperature: 0.7, extra: { min_p: 0.1 } } });

    const wrapper = monter(repo, { row });
    await flushPromises();
    await wrapper.get('#profile-temperature').setValue('');
    await wrapper.get('form').trigger('submit');

    const patch = updateMock.mock.calls[0][2] as { profile?: { sampling?: Record<string, unknown> } };
    const sampling = patch.profile?.sampling;
    expect(sampling).toHaveProperty('temperature', null);
    // La clé que le formulaire n'édite pas est conservée telle quelle.
    expect(sampling).toHaveProperty('extra', { min_p: 0.1 });
  });

  // Scenario « modèle qui voit les images » (tâche 0.2.0) : case « Voit les images »
  // (vision), décochée par défaut — cochée ⇒ vision: true ; décochée et enregistrée ⇒
  // vision: null (clé présente).
  it('modèle qui voit les images : cocher porte vision true, décocher et enregistrer porte vision null', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.update).mockResolvedValue({});
    updateMock = vi.mocked(repo.update);
    const row = profileRow(); // sans vision

    const wrapper = monter(repo, { row });
    await flushPromises();

    const caseVisible = wrapper.get('#profile-vision');
    expect((caseVisible.element as HTMLInputElement).type).toBe('checkbox');
    expect((caseVisible.element as HTMLInputElement).checked, 'la case est décochée par défaut').toBe(false);

    await caseVisible.setValue(true);
    await wrapper.get('form').trigger('submit');

    const patch = updateMock.mock.calls[0][2] as { profile?: Record<string, unknown> };
    expect(patch.profile).toHaveProperty('vision', true);

    // Décochée ensuite et enregistrée : la requête porte vision null (clé présente).
    await caseVisible.setValue(false);
    await wrapper.get('form').trigger('submit');

    const patch2 = updateMock.mock.calls[1][2] as { profile?: Record<string, unknown> };
    expect(patch2.profile).toHaveProperty('vision', null);
    expect('vision' in (patch2.profile as object)).toBe(true);
  });

  it('modèle qui voit les images : un profil déjà déclarant vision affiche la case cochée', async () => {
    const repo = fakeRepo();
    const row = profileRow({ vision: true });

    const wrapper = monter(repo, { row });
    await flushPromises();

    const caseVisible = wrapper.get('#profile-vision');
    expect((caseVisible.element as HTMLInputElement).checked).toBe(true);
  });

  it('nom figé en modification : le champ nom est verrouillé (le serveur le refuse)', async () => {
    const repo = fakeRepo();
    const wrapper = monter(repo, { row: profileRow() });
    await flushPromises();

    const nom = wrapper.get('#profile-name');
    const verrouille = nom.attributes('readonly') !== undefined || nom.attributes('disabled') !== undefined;
    expect(verrouille, 'le nom est verrouillé en modification').toBe(true);
  });

  it('nom libre en création : le champ nom est éditable', async () => {
    const repo = fakeRepo();
    const wrapper = monter(repo);
    await flushPromises();

    const nom = wrapper.get('#profile-name');
    expect(nom.attributes('readonly')).toBeUndefined();
    expect(nom.attributes('disabled')).toBeUndefined();
  });

  // Scenarios « Champ reasoning_events » (miryad-core 0.7.0) : plafond en caractères du texte
  // de raisonnement — champ vide ⇒ null (réglage par défaut de l'amont), 0 accepté.
  it('plafond de raisonnement saisi : la requête porte reasoning_events { cap_chars: 4000 }', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.update).mockResolvedValue({});
    updateMock = vi.mocked(repo.update);
    const row = profileRow(); // sans reasoning_events

    const wrapper = monter(repo, { row });
    await flushPromises();

    // VRAIE valeur saisie dans le champ numérique réel (pas une affectation de modèle).
    await wrapper.get('#profile-reasoning-cap').setValue('4000');
    await wrapper.get('form').trigger('submit');

    const patch = updateMock.mock.calls[0][2] as { profile?: Record<string, unknown> };
    expect(patch.profile?.reasoning_events).toEqual({ cap_chars: 4000 });
  });

  it('plafond de raisonnement à zéro : 0 est accepté et n\'est pas « vide »', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.update).mockResolvedValue({});
    updateMock = vi.mocked(repo.update);
    const row = profileRow();

    const wrapper = monter(repo, { row });
    await flushPromises();

    await wrapper.get('#profile-reasoning-cap').setValue('0');
    await wrapper.get('form').trigger('submit');

    const patch = updateMock.mock.calls[0][2] as { profile?: Record<string, unknown> };
    expect(patch.profile?.reasoning_events).toEqual({ cap_chars: 0 });
  });

  it('plafond de raisonnement vidé : la requête porte reasoning_events null (clé présente)', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.update).mockResolvedValue({});
    updateMock = vi.mocked(repo.update);
    const row = profileRow({ reasoning_events: { cap_chars: 4000 } });

    const wrapper = monter(repo, { row });
    await flushPromises();

    await wrapper.get('#profile-reasoning-cap').setValue('');
    await wrapper.get('form').trigger('submit');

    const patch = updateMock.mock.calls[0][2] as { profile?: Record<string, unknown> };
    expect(patch.profile).toHaveProperty('reasoning_events', null);
    expect('reasoning_events' in (patch.profile as object)).toBe(true);
  });

  // Scenario « effort de raisonnement » (tâche 0.1.1) : champ « Effort de raisonnement » porté
  // par sampling.extra.reasoning_effort — vide par défaut, suggestions minimal/low/medium/high
  // ou valeur libre ; revenu à vide, la clé est retirée (jamais null dans extra).
  it('effort de raisonnement : choisir « élevé » porte sampling.extra.reasoning_effort "high", autres clés de extra intactes', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.update).mockResolvedValue({});
    updateMock = vi.mocked(repo.update);
    const row = profileRow({ sampling: { extra: { min_p: 0.1 } } }); // sans reasoning_effort

    const wrapper = monter(repo, { row });
    await flushPromises();

    const champ = wrapper.get('#profile-reasoning-effort');
    expect((champ.element as HTMLInputElement).value, 'le champ est vide par défaut').toBe('');
    await champ.setValue('high');
    await wrapper.get('form').trigger('submit');

    const patch = updateMock.mock.calls[0][2] as { profile?: { sampling?: Record<string, unknown> } };
    expect(patch.profile?.sampling).toHaveProperty('extra', { min_p: 0.1, reasoning_effort: 'high' });
  });

  it('effort de raisonnement : revenu à vide, la clé est retirée (jamais null dans extra)', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.update).mockResolvedValue({});
    updateMock = vi.mocked(repo.update);
    const row = profileRow({ sampling: { extra: { reasoning_effort: 'low', min_p: 0.1 } } });

    const wrapper = monter(repo, { row });
    await flushPromises();

    const champ = wrapper.get('#profile-reasoning-effort');
    expect((champ.element as HTMLInputElement).value, 'le champ affiche la valeur courante').toBe('low');
    await champ.setValue('');
    await wrapper.get('form').trigger('submit');

    const patch = updateMock.mock.calls[0][2] as { profile?: { sampling?: Record<string, unknown> } };
    const extra = (patch.profile?.sampling as { extra?: Record<string, unknown> }).extra;
    expect(extra, 'les autres clés de extra survivent').toEqual({ min_p: 0.1 });
    expect('reasoning_effort' in (extra as object)).toBe(false);
  });
});

describe('ProfileForm — décimales libres', () => {
  it('température et top p acceptent toute décimale', async () => {
    const wrapper = monter(fakeRepo());
    await flushPromises();
    for (const id of ['#profile-temperature', '#profile-top-p']) {
      for (const value of ['0.95', '0.125']) {
        const input = wrapper.get(id);
        await input.setValue(value);
        expect((input.element as HTMLInputElement).validity.valid, `${id} ${value}`).toBe(true);
      }
    }
  });
});
