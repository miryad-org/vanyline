import { flushPromises, mount } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { RESOURCE_REPO_KEY } from './resourceRepo';
import type { ResourceName, ResourceRepo } from './resourceRepo';
import ConfigShell from './ConfigShell.vue';

// Scenarios de ConfigShell.sdd. La coque monte le VRAI ResourceListScreen et les
// formulaires du lot B (selon le champ `form` de resources.ts) ; le dépôt simulé a
// le contrat du port `ResourceRepo`.

function fakeRepo(overrides: Partial<ResourceRepo> = {}): ResourceRepo {
  return {
    // Mock générique casté vers le port : `vi.fn` perd la signature générique de `list`.
    list: vi.fn(async (resource: ResourceName) => {
      if (resource === 'lymaille_agents') {
        const items = [{
          id: 1,
          agent_id: 'mine',
          kind: 'work',
          profile: 'default',
          definition: { id: 'mine', kind: 'work', profile: 'default' },
          created_at: '2026-12-01T00:00:00Z',
        }];
        return { items, total: items.length };
      }
      return { items: [], total: 0 };
    }) as unknown as ResourceRepo['list'],
    get: vi.fn(),
    create: vi.fn(),
    update: vi.fn(),
    remove: vi.fn(),
    duplicateToPrivate: vi.fn(),
    me: vi.fn().mockResolvedValue({ isAdmin: false }),
    probeProviderModels: vi.fn().mockResolvedValue([]),
    probeMcpTools: vi.fn().mockResolvedValue([]),
    activateToolset: vi.fn(),
    discardToolsetDraft: vi.fn(),
    ...overrides,
  };
}

const montes: ReturnType<typeof mount>[] = [];

function monter(repo: ResourceRepo, props: Record<string, unknown> = {}) {
  const wrapper = mount(ConfigShell, {
    props: { isAdmin: false, ...props },
    slots: {
      account: '<div data-testid="account-slot">Mon compte</div>',
      memory: '<div data-testid="memory-slot">Mémoire</div>',
      global: '<div data-testid="global-slot">Réglages globaux</div>',
    },
    attachTo: document.body,
    global: {
      provide: { [RESOURCE_REPO_KEY]: repo },
    },
  });
  montes.push(wrapper);
  return wrapper;
}

function countListCalls(repo: ResourceRepo, resource: ResourceName): number {
  return vi.mocked(repo.list).mock.calls.filter(([name]) => name === resource).length;
}

afterEach(() => {
  montes.splice(0).forEach((wrapper) => wrapper.unmount());
  vi.restoreAllMocks();
});

describe('ConfigShell', () => {
  it('groupes visibles : deux groupes pour un utilisateur ordinaire, trois pour un administrateur', async () => {
    const ordinaire = monter(fakeRepo(), { isAdmin: false });
    await flushPromises();
    expect(ordinaire.findAll('[data-group]')).toHaveLength(2);
    expect(ordinaire.text()).toContain('Compte');
    expect(ordinaire.text()).toContain('Configuration');
    expect(ordinaire.text()).not.toContain('Administration');

    const admin = monter(fakeRepo(), { isAdmin: true });
    await flushPromises();
    expect(admin.findAll('[data-group]')).toHaveLength(3);
    expect(admin.text()).toContain('Administration');
  });

  // Lot 12b — écran « Mémoire » dans le groupe `account` (ConfigShell.sdd `Exposes` :
  // l'écran « Mémoire » suit « Compte » dans le groupe `account`, slot `memory`,
  // visible pour tous ; aucun groupe ajouté).
  it('écran « Mémoire » : suit « Compte » dans le groupe account, slot memory rendu, visible pour tous', async () => {
    for (const isAdmin of [false, true]) {
      const wrapper = monter(fakeRepo(), { isAdmin });
      await flushPromises();

      // Le groupe account liste d'abord le compte, puis « Mémoire » (libellé de la
      // spec : « Mémoire »), juste après l'écran du compte.
      const accountGroup = wrapper.get('[data-group="account"]');
      const items = accountGroup.findAll('.nav-item');
      expect(items[0].attributes('data-screen')).toBe('account');
      expect(items[1].attributes('data-screen')).toBe('memory');
      expect(items[1].text()).toBe('Mémoire');

      // Clic : le slot `memory` est rendu, un écran à la fois.
      await wrapper.get('[data-screen="memory"]').trigger('click');
      await flushPromises();
      expect(wrapper.find('[data-testid="memory-slot"]').exists()).toBe(true);
      expect(wrapper.find('[data-testid="account-slot"]').exists()).toBe(false);
    }
  });

  it('fil d\'Ariane : le choix de « Mémoire » annonce Compte › Mémoire', async () => {
    const wrapper = monter(fakeRepo(), { isAdmin: false });
    await flushPromises();
    // Au montage : l'écran du compte (groupe « Compte », libellé « Compte »).
    expect(wrapper.emitted('nav-change')).toEqual([[{ groupLabel: 'Compte', screenLabel: 'Compte' }]]);

    await wrapper.get('[data-screen="memory"]').trigger('click');
    expect(wrapper.emitted('nav-change')).toHaveLength(2);
    expect(wrapper.emitted('nav-change')?.[1]).toEqual([
      { groupLabel: 'Compte', screenLabel: 'Mémoire' },
    ]);
  });

  it('ouvrir puis enregistrer : retour à la liste rechargée', async () => {
    const repo = fakeRepo();
    const wrapper = monter(repo, { isAdmin: false });
    await flushPromises();

    // Ouvrir la liste « Agents » (ressource de configuration).
    await wrapper.get('[data-screen="res:lymaille_agents"]').trigger('click');
    await flushPromises();
    expect(wrapper.find('[data-testid="resource-row"]').exists()).toBe(true);
    const before = countListCalls(repo, 'lymaille_agents');

    // Ouvrir une ligne : le formulaire de la ressource (AgentForm, champ `form`).
    await wrapper.get('[data-testid="edit"]').trigger('click');
    await flushPromises();
    expect(wrapper.find('#agent-id').exists()).toBe(true);

    // Enregistrer : la mise à jour passe par le dépôt, puis retour à la liste
    // rechargée.
    vi.mocked(repo.update).mockResolvedValue({
      id: 1,
      agent_id: 'mine',
      kind: 'work',
      profile: 'default',
      definition: { id: 'mine', kind: 'work', profile: 'default', prompt: 'nouveau' },
      created_at: '2026-12-01T00:00:00Z',
    });
    await wrapper.get('form').trigger('submit');
    await flushPromises();

    expect(repo.update).toHaveBeenCalledTimes(1);
    expect(wrapper.find('#agent-id').exists()).toBe(false);
    expect(wrapper.find('[data-testid="resource-row"]').exists()).toBe(true);
    expect(countListCalls(repo, 'lymaille_agents')).toBeGreaterThan(before);
  });

  // Scenario: `la navigation est annoncée` (ConfigShell.sdd) — `nav-change` porte les
  // libellés de chaque écran affiché : au montage, au choix « Agents », puis sur
  // `open("lymaille_providers")` de l'embarqueur.
  it('la navigation est annoncée : nav-change au montage, au choix, et sur open()', async () => {
    const wrapper = monter(fakeRepo(), { isAdmin: true });
    await flushPromises();

    // Au montage : l'écran ouvert par défaut (Compte).
    expect(wrapper.emitted('nav-change')).toEqual([[{ groupLabel: 'Compte', screenLabel: 'Compte' }]]);

    // Choix « Agents » : libellés de la ressource (resources.ts).
    await wrapper.get('[data-screen="res:lymaille_agents"]').trigger('click');
    expect(wrapper.emitted('nav-change')).toHaveLength(2);
    expect(wrapper.emitted('nav-change')?.[1]).toEqual([
      { groupLabel: 'Configuration', screenLabel: 'Agents' },
    ]);

    // L'embarqueur appelle open("lymaille_providers") : l'écran Administration s'affiche.
    wrapper.vm.open('lymaille_providers');
    await flushPromises();
    expect(wrapper.emitted('nav-change')).toHaveLength(3);
    expect(wrapper.emitted('nav-change')?.[2]).toEqual([
      { groupLabel: 'Administration', screenLabel: 'Fournisseurs' },
    ]);
    // L'écran affiché est bien celui de la ressource ouverte.
    expect(wrapper.get('[data-screen="res:lymaille_providers"]').classes()).toContain('active');

    // `open` sans effet sinon : nom inconnu, puis ressource non visible (ordinaire).
    wrapper.vm.open('inconnu');
    expect(wrapper.emitted('nav-change')).toHaveLength(3);

    const ordinaire = monter(fakeRepo(), { isAdmin: false });
    await flushPromises();
    ordinaire.vm.open('lymaille_providers');
    await flushPromises();
    // Une seule annonce (le montage) : l'écran Administration n'existe pas pour lui.
    expect(ordinaire.emitted('nav-change')).toHaveLength(1);
    expect(ordinaire.find('[data-screen="res:lymaille_agents"]').exists()).toBe(true);
    expect(ordinaire.find('[data-screen="res:lymaille_providers"]').exists()).toBe(false);
  });

  it('mobile : la navigation est un menu repliable, un écran à la fois', async () => {
    Object.defineProperty(window, 'innerWidth', { configurable: true, writable: true, value: 360 });
    try {
      const wrapper = monter(fakeRepo());
      await flushPromises();

      // Menu repliable : replié au départ, les écrans de navigation masqués.
      const toggle = wrapper.get('[data-testid="nav-toggle"]');
      expect(toggle.attributes('aria-expanded')).toBe('false');
      expect(wrapper.findAll('.nav-item')).toHaveLength(0);

      // Un écran à la fois : le premier écran (Compte) est rendu.
      expect(wrapper.find('[data-testid="account-slot"]').exists()).toBe(true);

      await toggle.trigger('click');
      expect(toggle.attributes('aria-expanded')).toBe('true');
      expect(wrapper.findAll('.nav-item').length).toBeGreaterThan(0);

      // Ouvrir la liste « Agents » remplace l'écran : un seul à la fois.
      await wrapper.get('[data-screen="res:lymaille_agents"]').trigger('click');
      await flushPromises();
      expect(wrapper.find('[data-testid="account-slot"]').exists()).toBe(false);
      expect(wrapper.find('[data-testid="resource-row"]').exists()).toBe(true);
    } finally {
      Object.defineProperty(window, 'innerWidth', { configurable: true, writable: true, value: 1024 });
    }
  });

  // Scenarios « Seconde passe (2026-12-11) » : `reload()` sans remonter le
  // formulaire, prop `space`.
  it('la saisie survit à un rechargement : le formulaire ouvert n\'est pas remonté, un avis est affiché', async () => {
    const wrapper = monter(fakeRepo(), { isAdmin: false });
    await flushPromises();

    await wrapper.get('[data-screen="res:lymaille_agents"]').trigger('click');
    await flushPromises();
    await wrapper.get('[data-testid="edit"]').trigger('click');
    await flushPromises();

    // Saisie non enregistrée dans le formulaire ouvert.
    await wrapper.get('#agent-prompt').setValue('saisie non enregistrée');
    expect((wrapper.get('#agent-prompt').element as HTMLTextAreaElement).value).toBe('saisie non enregistrée');

    // `reload()` : la liste est rechargée, le formulaire n'est JAMAIS remonté
    // ni vidé — il affiche un avis.
    wrapper.vm.reload();
    await flushPromises();

    expect(
      (wrapper.get('#agent-prompt').element as HTMLTextAreaElement).value,
      'la saisie est intacte',
    ).toBe('saisie non enregistrée');
    expect(wrapper.text()).toContain('rouvrez avant d\'enregistrer');
  });

  it('prop space : la création au catalogue choisie dans la liste est transmise au formulaire', async () => {
    const repo = fakeRepo({ me: vi.fn().mockResolvedValue({ isAdmin: true }) });
    // Liste à deux espaces : le privé et le catalogue.
    vi.mocked(repo.list).mockImplementation((async (resource: ResourceName) => {
      if (resource === 'lymaille_agents') {
        const items = [{ id: 1, agent_id: 'mine', kind: 'work', profile: 'default', definition: { id: 'mine', kind: 'work', profile: 'default' }, created_at: 'x' }];
        return { items, total: items.length };
      }
      if (resource === 'lymaille_catalog_agents') return { items: [], total: 0 };
      return { items: [], total: 0 };
    }) as unknown as ResourceRepo['list']);
    vi.mocked(repo.create).mockResolvedValue({});

    const wrapper = monter(repo, { isAdmin: true });
    await flushPromises();
    await wrapper.get('[data-screen="res:lymaille_agents"]').trigger('click');
    await flushPromises();

    // « Créer dans le catalogue » : le formulaire d'agent s'ouvre avec l'espace
    // catalogue — la création vise la ressource de catalogue.
    await wrapper.get('[data-testid="create-catalog"]').trigger('click');
    await flushPromises();
    await wrapper.get('#agent-id').setValue('G_ops');
    await wrapper.get('#agent-prompt').setValue('Tu opères.');
    await wrapper.get('form').trigger('submit');
    await flushPromises();

    expect(repo.create).toHaveBeenCalledTimes(1);
    expect(vi.mocked(repo.create).mock.calls[0][0]).toBe('lymaille_catalog_agents');
  });
});