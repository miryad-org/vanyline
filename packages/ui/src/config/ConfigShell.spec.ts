import { flushPromises, mount } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { RESOURCE_REPO_KEY } from './resourceRepo';
import type { ResourceName, ResourceRepo } from './resourceRepo';
import ConfigShell from './ConfigShell.vue';
// Source du composant, lue par le test « navigation sur téléphone » (règles CSS
// sous md — jsdom n'applique pas le CSS scopé, comme les tests de style du dépôt).
import configShellSource from './ConfigShell.vue?raw';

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
    listGroups: vi.fn().mockResolvedValue([]),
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
      'agent-choices': '<div data-testid="agent-choices-slot">Projets</div>',
      'external-agents': '<div data-testid="external-agents-slot">Agents externes</div>',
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

/** Bloc `@media (max-width: 767px)` de la source du composant : les règles
 *  sous md. jsdom n'applique pas le CSS scopé — la mise en page responsive
 *  est vérifiée sur la source, comme les tests de style du dépôt
 *  (ResourceListScreen.spec.ts « mobile », AppBreadcrumb.spec.ts). */
function blocSousMd(source: string): string {
  const debut = source.search(/@media\s*\(\s*max-width:\s*767px\s*\)/);
  expect(debut, 'ConfigShell porte une règle @media (max-width: 767px)').toBeGreaterThanOrEqual(0);
  const fin = source.indexOf('</style>', debut);
  return source.slice(debut, fin === -1 ? source.length : fin);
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

  // Écran « Projets » (AgentChoicesScreen.sdd, Page « Projets » : écran de `/settings`
  // pour TOUT utilisateur) : le groupe `account` liste le compte, « Mémoire », puis
  // « Projets » (slot `agent-choices`), visible pour tous — même montage que le compte
  // et « Mémoire ».
  it('écran « Projets » : suit « Mémoire » dans le groupe account, slot agent-choices rendu, visible pour tous', async () => {
    for (const isAdmin of [false, true]) {
      const wrapper = monter(fakeRepo(), { isAdmin });
      await flushPromises();

      // Le groupe account liste le compte, « Mémoire », puis « Projets », juste après.
      const accountGroup = wrapper.get('[data-group="account"]');
      const items = accountGroup.findAll('.nav-item');
      expect(items[0].attributes('data-screen')).toBe('account');
      expect(items[1].attributes('data-screen')).toBe('memory');
      expect(items[2].attributes('data-screen')).toBe('agent-choices');
      expect(items[2].text()).toBe('Projets');

      // Clic : le slot `agent-choices` est rendu, un écran à la fois.
      await wrapper.get('[data-screen="agent-choices"]').trigger('click');
      await flushPromises();
      expect(wrapper.find('[data-testid="agent-choices-slot"]').exists()).toBe(true);
      expect(wrapper.find('[data-testid="memory-slot"]').exists()).toBe(false);
    }
  });

  it('fil d\'Ariane : le choix de « Projets » annonce Compte › Projets', async () => {
    const wrapper = monter(fakeRepo(), { isAdmin: false });
    await flushPromises();
    // Au montage : l'écran du compte (groupe « Compte », libellé « Compte »).
    expect(wrapper.emitted('nav-change')).toEqual([[{ groupLabel: 'Compte', screenLabel: 'Compte' }]]);

    await wrapper.get('[data-screen="agent-choices"]').trigger('click');
    expect(wrapper.emitted('nav-change')).toHaveLength(2);
    expect(wrapper.emitted('nav-change')?.[1]).toEqual([
      { groupLabel: 'Compte', screenLabel: 'Projets' },
    ]);
  });

  // Scenario « l'écran des agents externes » (ConfigShell.sdd, 0.2.0) : un écran
  // « Agents externes » suit « Projets » dans le groupe `account`, visible de tous ;
  // slot `external-agents`, fourni par le frontend (`AcpAgentsScreen`).
  it('l\'écran des agents externes : suit « Projets » dans le groupe account, slot external-agents rendu, visible pour tous', async () => {
    for (const isAdmin of [false, true]) {
      const wrapper = monter(fakeRepo(), { isAdmin });
      await flushPromises();

      // Le groupe account liste le compte, « Mémoire », « Projets », puis « Agents
      // externes » — juste après « Projets ».
      const accountGroup = wrapper.get('[data-group="account"]');
      const items = accountGroup.findAll('.nav-item');
      expect(items[0].attributes('data-screen')).toBe('account');
      expect(items[1].attributes('data-screen')).toBe('memory');
      expect(items[2].attributes('data-screen')).toBe('agent-choices');
      expect(items[3].attributes('data-screen')).toBe('external-agents');
      expect(items[3].text()).toBe('Agents externes');

      // Clic : le slot `external-agents` est rendu, un écran à la fois.
      await wrapper.get('[data-screen="external-agents"]').trigger('click');
      await flushPromises();
      expect(wrapper.find('[data-testid="external-agents-slot"]').exists()).toBe(true);
      expect(wrapper.find('[data-testid="agent-choices-slot"]').exists()).toBe(false);
    }
  });

  // `Exposes` (ConfigShell.sdd) : `nav-change` est émis à chaque changement d'écran,
  // avec les libellés — l'embarqueur en fait son fil d'Ariane.
  it('fil d\'Ariane : le choix de « Agents externes » annonce Compte › Agents externes', async () => {
    const wrapper = monter(fakeRepo(), { isAdmin: false });
    await flushPromises();
    // Au montage : l'écran du compte (groupe « Compte », libellé « Compte »).
    expect(wrapper.emitted('nav-change')).toEqual([[{ groupLabel: 'Compte', screenLabel: 'Compte' }]]);

    await wrapper.get('[data-screen="external-agents"]').trigger('click');
    expect(wrapper.emitted('nav-change')).toHaveLength(2);
    expect(wrapper.emitted('nav-change')?.[1]).toEqual([
      { groupLabel: 'Compte', screenLabel: 'Agents externes' },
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

  // Scenario « navigation sur téléphone » (ConfigShell.sdd) : sous md, la coque
  // s'empile en colonne — le menu est AU-DESSUS de l'écran, sur toute la largeur
  // (il ne réserve aucune colonne à côté de l'écran) ; ouvert, il défile dans une
  // hauteur bornée. jsdom n'applique pas le CSS scopé : la mise en page est
  // vérifiée sur la source du composant (bloc @media), l'ordre du DOM fixes
  // l'empilement « au-dessus » (colonne flex : ordre visuel = ordre du DOM).
  it('navigation sur téléphone : sous 768 px, menu au-dessus de l\'écran, pleine largeur, hauteur bornée', async () => {
    Object.defineProperty(window, 'innerWidth', { configurable: true, writable: true, value: 360 });
    try {
      const wrapper = monter(fakeRepo());
      await flushPromises();

      // Ordre du DOM : la navigation précède la zone d'écran (empilée au-dessus).
      const root = wrapper.get('.config-shell').element;
      expect(root.children[0]?.classList.contains('config-nav')).toBe(true);
      expect(root.children[1]?.classList.contains('config-screen')).toBe(true);

      const sousMd = blocSousMd(configShellSource);
      // La coque s'empile en colonne sous md.
      expect(sousMd, 'la coque s\'empile en colonne sous md').toMatch(
        /\.config-shell\s*\{[^}]*flex-direction:\s*column/,
      );
      // Le menu prend toute la largeur : aucune colonne réservée à côté de l'écran.
      expect(sousMd, 'le menu est sur toute la largeur sous md').toMatch(
        /\.config-nav\s*\{[^}]*(?<![-\w])width:\s*100%/,
      );
      expect(sousMd, 'aucune largeur fixe ne réserve de colonne sous md').not.toMatch(
        /\.config-nav\s*\{[^}]*width:\s*\d+px/,
      );
      // Ouvert, il défile dans une hauteur bornée.
      expect(sousMd, 'le menu défile dans une hauteur bornée sous md').toMatch(
        /\.config-nav\s*\{[^}]*max-height:\s*(?!none)[^;}]+/,
      );
      expect(sousMd, 'le menu défile (overflow-y: auto) sous md').toMatch(
        /\.config-nav\s*\{[^}]*overflow-y:\s*auto/,
      );
    } finally {
      Object.defineProperty(window, 'innerWidth', { configurable: true, writable: true, value: 1024 });
    }
  });

  // Scenario « navigation sur téléphone », dernier « And » : choisir un écran
  // referme le menu (sous md, le menu ouvert défile ; une fois l'écran choisi,
  // il se replie pour rendre l'écran au plein écran).
  it('navigation sur téléphone : choisir un écran referme le menu', async () => {
    Object.defineProperty(window, 'innerWidth', { configurable: true, writable: true, value: 360 });
    try {
      const wrapper = monter(fakeRepo());
      await flushPromises();

      const toggle = wrapper.get('[data-testid="nav-toggle"]');
      expect(toggle.attributes('aria-expanded')).toBe('false');
      await toggle.trigger('click');
      expect(toggle.attributes('aria-expanded')).toBe('true');
      expect(wrapper.findAll('.nav-item').length).toBeGreaterThan(0);

      // Choisir un écran : le menu se referme (replié) et l'écran est affiché.
      await wrapper.get('[data-screen="memory"]').trigger('click');
      await flushPromises();
      expect(toggle.attributes('aria-expanded'), 'le menu est replié après le choix').toBe('false');
      expect(wrapper.findAll('.nav-item')).toHaveLength(0);
      expect(wrapper.find('[data-testid="memory-slot"]').exists()).toBe(true);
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

// Scenario « un formulaire entamé se déclare » (ConfigShell.sdd) : le port
// `vanyline.unsavedInput` est FACULTATIF — absent, rien ne change. La coque déclare
// auprès du port fourni par l'hôte (la racine du frontend, clé reprise de
// `frontend/src/uiActions.sdd` — `packages/ui` n'en dépend pas) ; les retraits suivent
// l'enregistrement, l'annulation, le changement d'écran et le démontage.
describe('ConfigShell — saisie non enregistrée', () => {
  /** Port simulé : chaque déclaration ajoute une entrée, chaque retrait la retire. */
  function fauxPort() {
    const actifs = new Set<{ modifie: boolean }>();
    const port = vi.fn((estModifie: boolean) => {
      const entree = { modifie: estModifie };
      actifs.add(entree);
      return () => {
        actifs.delete(entree);
      };
    });
    return { port, actifs };
  }

  /** Au moins une entrée déclarée vraie ? */
  function declare(actifs: Set<{ modifie: boolean }>): boolean {
    for (const entree of actifs) if (entree.modifie) return true;
    return false;
  }

  /** Coque montée avec des slots contenant des champs et, optionnellement, le port. */
  function monterCoque(repo: ResourceRepo = fakeRepo(), port?: unknown) {
    const wrapper = mount(ConfigShell, {
      props: { isAdmin: true },
      slots: {
        account: '<div data-testid="account-slot"><input data-testid="account-input" /></div>',
        memory: '<div data-testid="memory-slot">Mémoire</div>',
        global: '<div data-testid="global-slot"><input data-testid="global-input" /></div>',
      },
      attachTo: document.body,
      global: {
        provide: {
          [RESOURCE_REPO_KEY]: repo,
          ...(port !== undefined ? { 'vanyline.unsavedInput': port } : {}),
        },
      },
    });
    montes.push(wrapper);
    return wrapper;
  }

  it('Scenario: un formulaire entamé se déclare — saisie d\'un formulaire : vrai, puis retrait à l\'annulation', async () => {
    const { port, actifs } = fauxPort();
    const wrapper = monterCoque(fakeRepo(), port);
    await flushPromises();

    // Ouvrir la liste « Agents » puis une ligne : le formulaire d'agent.
    await wrapper.get('[data-screen="res:lymaille_agents"]').trigger('click');
    await flushPromises();
    await wrapper.get('[data-testid="edit"]').trigger('click');
    await flushPromises();

    // Un champ modifié (événement `input`) : le déclarant répond vrai.
    await wrapper.get('#agent-prompt').setValue('saisie');
    expect(port).toHaveBeenCalledWith(true);
    expect(declare(actifs)).toBe(true);

    // Annulation : le déclarant est retiré.
    await wrapper.get('[data-testid="cancel"]').trigger('click');
    await flushPromises();
    expect(declare(actifs)).toBe(false);
  });

  it('Scenario: un formulaire entamé se déclare — enregistrement et changement d\'écran retirent', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.update).mockResolvedValue({
      id: 1,
      agent_id: 'mine',
      kind: 'work',
      profile: 'default',
      definition: { id: 'mine', kind: 'work', profile: 'default', prompt: 'nouveau' },
      created_at: '2026-12-01T00:00:00Z',
    });
    const { port, actifs } = fauxPort();
    const wrapper = monterCoque(repo, port);
    await flushPromises();

    await wrapper.get('[data-screen="res:lymaille_agents"]').trigger('click');
    await flushPromises();
    await wrapper.get('[data-testid="edit"]').trigger('click');
    await flushPromises();

    // Saisir puis enregistrer : retrait.
    await wrapper.get('#agent-prompt').setValue('saisie');
    expect(declare(actifs)).toBe(true);
    await wrapper.get('form').trigger('submit');
    await flushPromises();
    expect(repo.update).toHaveBeenCalledTimes(1);
    expect(declare(actifs)).toBe(false);

    // Rouvrir, saisir, changer d'écran : retrait.
    await wrapper.get('[data-testid="edit"]').trigger('click');
    await flushPromises();
    await wrapper.get('#agent-prompt').setValue('saisie 2');
    expect(declare(actifs)).toBe(true);
    await wrapper.get('[data-screen="memory"]').trigger('click');
    await flushPromises();
    expect(declare(actifs)).toBe(false);
  });

  it('Scenario: un formulaire entamé se déclare — les écrans de slot, le compte et les listes ne comptent pas', async () => {
    const { port, actifs } = fauxPort();
    const wrapper = monterCoque(fakeRepo(), port);
    await flushPromises();

    // Écran « Compte » (rendu par défaut) : la saisie du slot ne compte pas.
    await wrapper.get('[data-testid="account-input"]').trigger('input');
    expect(port).not.toHaveBeenCalled();

    // Liste « Agents » : la recherche de la liste ne compte pas.
    await wrapper.get('[data-screen="res:lymaille_agents"]').trigger('click');
    await flushPromises();
    await wrapper.get('[data-testid="search"]').trigger('input');
    expect(port).not.toHaveBeenCalled();

    // Écran « Global » (administrateur) : l'écran se déclare lui-même.
    await wrapper.get('[data-screen="res:app-settings"]').trigger('click');
    await flushPromises();
    await wrapper.get('[data-testid="global-input"]').trigger('input');
    expect(port).not.toHaveBeenCalled();
    expect(declare(actifs)).toBe(false);
  });

  it('Scenario: un formulaire entamé se déclare — le retrait a lieu au démontage', async () => {
    const { port, actifs } = fauxPort();
    const wrapper = monterCoque(fakeRepo(), port);
    await flushPromises();

    await wrapper.get('[data-screen="res:lymaille_agents"]').trigger('click');
    await flushPromises();
    await wrapper.get('[data-testid="edit"]').trigger('click');
    await flushPromises();
    await wrapper.get('#agent-prompt').setValue('saisie');
    expect(declare(actifs)).toBe(true);

    wrapper.unmount();
    montes.splice(montes.indexOf(wrapper), 1);
    expect(declare(actifs)).toBe(false);
  });

  it('Scenario: un formulaire entamé se déclare — port absent : rien ne change', async () => {
    const wrapper = monterCoque(); // aucun port fourni
    await flushPromises();

    await wrapper.get('[data-screen="res:lymaille_agents"]').trigger('click');
    await flushPromises();
    await wrapper.get('[data-testid="edit"]').trigger('click');
    await flushPromises();

    // La saisie se fait normalement, aucune erreur.
    await wrapper.get('#agent-prompt').setValue('saisie');
    expect((wrapper.get('#agent-prompt').element as HTMLTextAreaElement).value).toBe('saisie');
  });
});