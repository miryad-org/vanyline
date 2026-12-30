import { flushPromises, mount } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { RESOURCE_REPO_KEY } from './resourceRepo';
import type { ResourceName, ResourceRepo } from './resourceRepo';
import { RESOURCES } from './resources';
import type { ResourceEntry } from './resources';
import ResourceListScreen from './ResourceListScreen.vue';
// Source du composant, lue par le test « mobile » (règle CSS d'empilement —
// jsdom ne calcule pas la mise en page).
import resourceListSource from './ResourceListScreen.vue?raw';

// Scenarios de ResourceListScreen.sdd. Le dépôt simulé a le contrat du port
// `ResourceRepo` (listes `{items, total}` — la pagination est interne au client
// réel, `frontend/src/api/resourceClient.sdd`).

const agentsEntry = RESOURCES.find((entry) => entry.name === 'lymaille_agents') as ResourceEntry;

function fakeRepo(overrides: Partial<ResourceRepo> = {}): ResourceRepo {
  return {
    list: vi.fn().mockResolvedValue({ items: [], total: 0 }),
    get: vi.fn(),
    create: vi.fn(),
    update: vi.fn(),
    remove: vi.fn(),
    duplicateToPrivate: vi.fn(),
    me: vi.fn().mockResolvedValue({ isAdmin: false }),
    probeProviderModels: vi.fn().mockResolvedValue([]),
    probeMcpTools: vi.fn().mockResolvedValue([]),
    listGroups: vi.fn().mockResolvedValue([]),
    activateToolset: vi.fn(),
    discardToolsetDraft: vi.fn(),
    ...overrides,
  };
}

/** Lignes `lymaille_agents` / `lymaille_catalog_agents` (`AgentModel` de miryad-core 0.5.0). */
function agentRow(id: number, agentId: string, overrides: Record<string, unknown> = {}) {
  return {
    id,
    agent_id: agentId,
    kind: 'work',
    profile: 'default',
    definition: { id: agentId, kind: 'work', profile: 'default' },
    created_at: '2026-12-01T00:00:00Z',
    ...overrides,
  };
}

/** Dépôt listant un privé et un catalogue (paire agents). */
function pairedRepo(privateRows: unknown[], catalogRows: unknown[], overrides: Partial<ResourceRepo> = {}): ResourceRepo {
  return fakeRepo({
    // Mock générique casté vers le port : `vi.fn` perd la signature générique de `list`.
    list: vi.fn(async (resource: ResourceName) => {
      if (resource === 'lymaille_agents') return { items: privateRows, total: privateRows.length };
      if (resource === 'lymaille_catalog_agents') return { items: catalogRows, total: catalogRows.length };
      return { items: [], total: 0 };
    }) as unknown as ResourceRepo['list'],
    ...overrides,
  });
}

const montes: ReturnType<typeof mount>[] = [];

function monter(repo: ResourceRepo, props: Record<string, unknown> = {}) {
  const wrapper = mount(ResourceListScreen, {
    props: { resource: agentsEntry, ...props },
    attachTo: document.body,
    global: { provide: { [RESOURCE_REPO_KEY]: repo } },
  });
  montes.push(wrapper);
  return wrapper;
}

function rowTexts(wrapper: ReturnType<typeof mount>): string[] {
  return wrapper.findAll('[data-testid="resource-row"]').map((row) => row.text());
}

afterEach(() => {
  montes.splice(0).forEach((wrapper) => wrapper.unmount());
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe('ResourceListScreen', () => {
  it('badge d\'espace : les lignes privées et du catalogue portent Privé ou Catalogue, triées par nom', async () => {
    const repo = pairedRepo(
      [agentRow(2, 'zeta')],
      [agentRow(1, 'alpha')],
    );
    const wrapper = monter(repo);
    await flushPromises();

    const rows = wrapper.findAll('[data-testid="resource-row"]');
    expect(rows).toHaveLength(2);
    // Triées par nom (première colonne, `agent_id`) : alpha avant zeta.
    expect(rows[0]!.text()).toContain('alpha');
    expect(rows[0]!.text()).toContain('Catalogue');
    expect(rows[1]!.text()).toContain('zeta');
    expect(rows[1]!.text()).toContain('Privé');
  });

  it('catalogue en lecture seule : ni Modifier ni Supprimer pour un ordinaire, « Dupliquer vers mon espace » proposé ; Modifier pour un administrateur', async () => {
    const ordinaire = pairedRepo([agentRow(2, 'mine')], [agentRow(1, 'G_shared')], {
      me: vi.fn().mockResolvedValue({ isAdmin: false }),
    });
    const wrapper = monter(ordinaire);
    await flushPromises();

    const catalogue = wrapper
      .findAll('[data-testid="resource-row"]')
      .find((row) => row.text().includes('Catalogue'))!;
    expect(catalogue.text()).toContain('G_shared');
    expect(catalogue.find('[data-testid="edit"]').exists()).toBe(false);
    expect(catalogue.find('[data-testid="remove"]').exists()).toBe(false);
    expect(catalogue.find('[data-testid="duplicate"]').exists()).toBe(true);
    expect(catalogue.find('[data-testid="duplicate"]').text()).toContain('Dupliquer vers mon espace');

    // Pour un administrateur, la ligne du catalogue est modifiable.
    const admin = pairedRepo([agentRow(2, 'mine')], [agentRow(1, 'G_shared')], {
      me: vi.fn().mockResolvedValue({ isAdmin: true }),
    });
    const wrapperAdmin = monter(admin);
    await flushPromises();
    const catalogueAdmin = wrapperAdmin
      .findAll('[data-testid="resource-row"]')
      .find((row) => row.text().includes('Catalogue'))!;
    expect(catalogueAdmin.find('[data-testid="edit"]').exists()).toBe(true);
  });

  it('dupliquer : create de la ressource privée avec le corps de duplicateToPrivate (nom sans G_), la liste rechargée', async () => {
    const catalogRow = agentRow(1, 'G_shared');
    const privateBody = { agent_id: 'shared', kind: 'work', profile: 'default', definition: { id: 'G_shared', kind: 'work', profile: 'default' } };
    const repo = pairedRepo([agentRow(2, 'mine')], [catalogRow], {
      me: vi.fn().mockResolvedValue({ isAdmin: false }),
      duplicateToPrivate: vi.fn().mockReturnValue(privateBody),
      create: vi.fn().mockResolvedValue(agentRow(3, 'shared')),
    });
    const wrapper = monter(repo);
    await flushPromises();

    const listCallsBefore = vi.mocked(repo.list).mock.calls.filter(([resource]) => resource === 'lymaille_agents').length;
    const catalogue = wrapper
      .findAll('[data-testid="resource-row"]')
      .find((row) => row.text().includes('Catalogue'))!;
    await catalogue.get('[data-testid="duplicate"]').trigger('click');
    await flushPromises();

    expect(repo.duplicateToPrivate).toHaveBeenCalledWith('lymaille_catalog_agents', catalogRow);
    expect(repo.create).toHaveBeenCalledWith('lymaille_agents', privateBody);
    // La liste est rechargée.
    const listCallsAfter = vi.mocked(repo.list).mock.calls.filter(([resource]) => resource === 'lymaille_agents').length;
    expect(listCallsAfter).toBeGreaterThan(listCallsBefore);
  });

  it('droits insuffisants : un 403 à la suppression affiche « droits insuffisants », la liste inchangée', async () => {
    vi.stubGlobal('confirm', vi.fn().mockReturnValue(true));
    const refus = Object.assign(new Error('access denied'), { status: 403 });
    const repo = pairedRepo([agentRow(2, 'mine')], [], {
      me: vi.fn().mockResolvedValue({ isAdmin: false }),
      remove: vi.fn().mockRejectedValue(refus),
    });
    const wrapper = monter(repo);
    await flushPromises();

    const privee = wrapper
      .findAll('[data-testid="resource-row"]')
      .find((row) => row.text().includes('Privé'))!;
    await privee.get('[data-testid="remove"]').trigger('click');
    await flushPromises();

    const alert = wrapper.get('[role="alert"]').text();
    expect(alert.toLowerCase()).toContain('droits insuffisants');
    // La liste est inchangée.
    expect(rowTexts(wrapper)).toHaveLength(1);
    expect(rowTexts(wrapper)[0]).toContain('mine');
  });

  it('état vide et erreur : le message vide avec Créer, puis le message d\'erreur avec Réessayer', async () => {
    const repo = pairedRepo([], []);
    const wrapper = monter(repo);
    await flushPromises();

    // Aucune ligne : message vide avec un bouton Créer.
    expect(wrapper.get('[data-testid="list-empty"]').text()).toMatch(/vide|aucune/i);
    expect(wrapper.find('[data-testid="create"]').exists()).toBe(true);

    // Puis une erreur réseau au rechargement : message d'erreur avec Réessayer.
    vi.mocked(repo.list).mockRejectedValue(new Error('réseau injoignable'));
    wrapper.vm.reload();
    await flushPromises();

    const erreur = wrapper.get('[data-testid="list-error"]');
    expect(erreur.text()).toContain('réseau injoignable');
    expect(wrapper.get('[data-testid="retry"]').text()).toContain('Réessayer');
    expect(wrapper.find('[data-testid="create"]').exists()).toBe(false);
  });

  it('mobile : à 360 px les lignes passent en pile, aucune défilement horizontal ni de la page', async () => {
    // jsdom ne calcule pas la mise en page : on vérifie la structure empilable
    // (toutes les lignes rendues, conteneur en colonne) et la règle CSS du
    // composant (empilement sous 767 px, aucune largeur figée).
    Object.defineProperty(window, 'innerWidth', { configurable: true, writable: true, value: 360 });
    try {
      const repo = pairedRepo([agentRow(2, 'zeta'), agentRow(1, 'alpha')], [agentRow(3, 'G_mid')]);
      const wrapper = monter(repo);
      await flushPromises();

      const rows = wrapper.findAll('[data-testid="resource-row"]');
      expect(rows).toHaveLength(3);
      expect(wrapper.find('[data-testid="resource-rows"]').exists()).toBe(true);

      const source = resourceListSource;
      // Empilement sous md (767 px) : les lignes passent en colonne.
      expect(source).toMatch(/@media\s*\(\s*max-width:\s*767px\s*\)/);
      expect(source).toMatch(/\.resource-row\s*\{[^}]*flex-direction:\s*column/);
      // Aucune largeur fixe (hors `max-width`, qui ne force pas de débordement)
      // ne force de défilement horizontal.
      expect(source).not.toMatch(/(?<![-\w])width:\s*\d{3,}px/);
    } finally {
      Object.defineProperty(window, 'innerWidth', { configurable: true, writable: true, value: 1024 });
    }
  });

  // Scenarios « Seconde passe (validation du 2026-12-11) » : espace de la ligne
  // à la suppression, confirmation, création au catalogue, recherche.
  it('supprimer une entrée du catalogue : remove porte la ressource du catalogue de la paire, rien d\'autre', async () => {
    vi.stubGlobal('confirm', vi.fn().mockReturnValue(true));
    // Un agent privé ET un agent du catalogue de même identifiant 1 : la
    // suppression de la ligne du catalogue vise la ressource de catalogue —
    // jamais la ressource privée de même identifiant (défaut constaté contre
    // le vrai serveur).
    const repo = pairedRepo([agentRow(1, 'shared')], [agentRow(1, 'G_shared')], {
      me: vi.fn().mockResolvedValue({ isAdmin: true }),
    });
    const wrapper = monter(repo);
    await flushPromises();

    const catalogue = wrapper
      .findAll('[data-testid="resource-row"]')
      .find((row) => row.text().includes('Catalogue'))!;
    await catalogue.get('[data-testid="remove"]').trigger('click');
    await flushPromises();

    expect(repo.remove).toHaveBeenCalledTimes(1);
    expect(repo.remove).toHaveBeenCalledWith('lymaille_catalog_agents', 1);
    // La ressource privée de même identifiant n'est pas touchée.
    const removedResources = vi.mocked(repo.remove).mock.calls.map(([resource]) => resource);
    expect(removedResources).not.toContain('lymaille_agents');
    // La confirmation nomme l'entrée et son espace.
    expect(vi.mocked(window.confirm).mock.calls[0]?.[0]).toContain('G_shared');
    expect(vi.mocked(window.confirm).mock.calls[0]?.[0]).toContain('Catalogue');
  });

  it('suppression annulée : l\'utilisateur annule la confirmation, aucun remove', async () => {
    vi.stubGlobal('confirm', vi.fn().mockReturnValue(false));
    const repo = pairedRepo([agentRow(2, 'mine')], [agentRow(1, 'G_shared')], {
      me: vi.fn().mockResolvedValue({ isAdmin: true }),
    });
    const wrapper = monter(repo);
    await flushPromises();

    const privee = wrapper
      .findAll('[data-testid="resource-row"]')
      .find((row) => row.text().includes('Privé'))!;
    await privee.get('[data-testid="remove"]').trigger('click');
    await flushPromises();

    expect(repo.remove).not.toHaveBeenCalled();
    // La liste est inchangée.
    expect(rowTexts(wrapper)).toHaveLength(2);
  });

  it('création au catalogue : pour un administrateur, « Créer » (privé) et « Créer dans le catalogue », create porte l\'espace choisi', async () => {
    const repo = pairedRepo([agentRow(2, 'zeta')], [], { me: vi.fn().mockResolvedValue({ isAdmin: true }) });
    const wrapper = monter(repo);
    await flushPromises();

    // Les deux actions existent sur une liste à deux espaces.
    const creer = wrapper.get('[data-testid="create"]');
    const creerCatalogue = wrapper.get('[data-testid="create-catalog"]');
    expect(creer.text()).toBe('Créer');
    expect(creerCatalogue.text()).toContain('catalogue');

    await creer.trigger('click');
    expect(wrapper.emitted('created')?.at(-1)).toEqual(['user']);
    await creerCatalogue.trigger('click');
    expect(wrapper.emitted('created')?.at(-1)).toEqual(['catalog']);
  });

  // Scenario « catalogue réservé à l'administrateur » (ResourceListScreen.sdd) :
  // « Créer dans le catalogue » n'existe que pour l'administrateur, y compris
  // dans l'état vide ; une recherche sans résultat le dit sans reprendre
  // l'état « liste vide ».
  it('catalogue réservé à l\'administrateur : seul l\'administrateur voit « Créer dans le catalogue », y compris dans l\'état vide', async () => {
    // Liste à deux espaces vide, utilisateur ordinaire : pas de « Créer dans le catalogue ».
    const ordinaire = pairedRepo([], []);
    const wrapper = monter(ordinaire);
    await flushPromises();
    expect(wrapper.find('[data-testid="list-empty"]').exists()).toBe(true);
    expect(wrapper.find('[data-testid="create-catalog"]').exists()).toBe(false);

    // Liste non vide, utilisateur ordinaire : toujours pas de « Créer dans le catalogue ».
    const ordinaireNonVide = pairedRepo([agentRow(2, 'mine')], []);
    const wrapperNonVide = monter(ordinaireNonVide);
    await flushPromises();
    expect(wrapperNonVide.find('[data-testid="create-catalog"]').exists()).toBe(false);

    // Administrateur, liste vide : « Créer dans le catalogue » est proposé et crée au catalogue.
    const admin = pairedRepo([], [], { me: vi.fn().mockResolvedValue({ isAdmin: true }) });
    const wrapperAdmin = monter(admin);
    await flushPromises();
    const creerCatalogue = wrapperAdmin.get('[data-testid="create-catalog"]');
    expect(creerCatalogue.text()).toContain('catalogue');
    await creerCatalogue.trigger('click');
    expect(wrapperAdmin.emitted('created')?.at(-1)).toEqual(['catalog']);
  });

  it('recherche sans résultat : le message le dit, sans reprendre l\'état « liste vide »', async () => {
    const repo = pairedRepo([agentRow(2, 'zeta')], []);
    const wrapper = monter(repo);
    await flushPromises();

    await wrapper.get('[data-testid="search"]').setValue('zzz');
    await flushPromises();

    expect(wrapper.find('[data-testid="resource-rows"]').exists()).toBe(false);
    expect(wrapper.find('[data-testid="list-empty"]').exists()).toBe(false);
    expect(wrapper.get('[data-testid="list-no-results"]').text()).toMatch(/aucun|résultat/i);
  });

  it('recherche : le champ filtre les lignes affichées par leur libellé, sans requête', async () => {
    const repo = pairedRepo([agentRow(2, 'zeta'), agentRow(3, 'alpha')], [agentRow(4, 'G_mid')]);
    const wrapper = monter(repo);
    await flushPromises();
    expect(rowTexts(wrapper)).toHaveLength(3);

    const callsBefore = vi.mocked(repo.list).mock.calls.length;
    await wrapper.get('[data-testid="search"]').setValue('alp');
    await flushPromises();

    // Filtrage par libellé, sans requête (le dépôt n'est pas rappelé).
    const lignes = rowTexts(wrapper);
    expect(lignes).toHaveLength(1);
    expect(lignes[0]).toContain('alpha');
    expect(vi.mocked(repo.list).mock.calls.length).toBe(callsBefore);

    // Un libellé sans correspondance : plus aucune ligne.
    await wrapper.get('[data-testid="search"]').setValue('zzz');
    await flushPromises();
    expect(wrapper.find('[data-testid="resource-rows"]').exists()).toBe(false);
  });
});