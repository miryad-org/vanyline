import { flushPromises, mount } from '@vue/test-utils';
import { createAttachments, type AttachmentsRegistry } from '@vanyline/ui';
import { ref } from 'vue';
import { afterEach, describe, expect, it, vi } from 'vitest';
import MemoryWidget from './MemoryWidget.vue';
// Source du SFC : tests de structure du style (le rendu réel n'est pas vérifié en
// jsdom), comme dans MemorySettingsScreen.spec.ts.
import widgetSource from './MemoryWidget.vue?raw';
import { ApiError } from '../../../api/client';
import type { MemorySummary } from '../../../api/memoryClient';

// Scenarios de MemoryWidget.sdd. Le module `memoryClient` est mocké (ses trois
// fonctions d'`Exposes`, partagées avec l'écran « Mémoire » des paramètres) : chaque
// Scenario vérifie l'appel client ET le DOM rendu. Le corps est du contenu produit par
// un modèle : rendu en TEXTE (interpolation, jamais `v-html`).

const mocks = vi.hoisted(() => ({
  listMemories: vi.fn(),
  getMemory: vi.fn(),
  removeMemory: vi.fn(),
  createMemory: vi.fn(),
  updateMemory: vi.fn(),
}));

// Le module est mocké sur ses fonctions d'`Exposes` (y compris l'écriture, via le
// formulaire partagé `MemoryFormDialog`) ; `generateMemoryId` reste réel (le
// formulaire l'appelle à la création).
vi.mock('../../../api/memoryClient', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../../api/memoryClient')>()),
  ...mocks,
}));

/** Portée du widget (`MemoryWidget.sdd`, `Exposes`) : « Projet » = niveau partagé
 *  indexé par la référence du projet. Sur l'écran d'un projet, seule la mémoire du
 *  projet est affichée (Scenario « en-tête et vide du bloc »). */
const PROJET_SCOPE = { level: 'shared', reference: 'demo' };

function mem(id: string, title: string): MemorySummary {
  return { id, title };
}

/** Corps contenant du markup : prouve le rendu en TEXTE (jamais v-html). */
const CORPS_MARKUP = 'ligne 1\n<b>gras</b> & <i>italique</i>';

function mountWidget(props: Record<string, unknown> = {}) {
  return mount(MemoryWidget, { props: { config: {}, project: 'demo', ...props } });
}

/** Mocke `listMemories` comme le vrai client : la portée choisit la réponse. */
function mockListes(reponses: Record<string, MemorySummary[] | Error>) {
  mocks.listMemories.mockImplementation(async (scope: { level: string }) => {
    const reponse = reponses[scope.level] ?? [];
    if (reponse instanceof Error) throw reponse;
    return reponse;
  });
}

afterEach(() => {
  // DialogShell se téléporte hors du wrapper : nettoyage du corps du document.
  document.body.querySelectorAll('[role="dialog"]').forEach((d) => d.remove());
  vi.restoreAllMocks();
  mocks.listMemories.mockReset();
  mocks.getMemory.mockReset();
  mocks.removeMemory.mockReset();
  mocks.createMemory.mockReset();
  mocks.updateMemory.mockReset();
});

/** Saisit un champ du formulaire partagé (téléporté hors du wrapper) et valide. */
async function fillForm(test: string, value: string): Promise<void> {
  const el = document.querySelector<HTMLInputElement | HTMLTextAreaElement>(
    `[data-test="${test}"]`,
  );
  if (el === null) throw new Error(`élément absent : ${test}`);
  el.value = value;
  el.dispatchEvent(new Event('input', { bubbles: true }));
  await flushPromises();
}

/** Clique un bouton du formulaire partagé (téléporté hors du wrapper). */
async function clickForm(test: string): Promise<void> {
  const el = document.querySelector<HTMLButtonElement>(`[data-test="${test}"]`);
  if (el === null) throw new Error(`bouton absent : ${test}`);
  el.click();
  await flushPromises();
}

describe('MemoryWidget', () => {
  // Mis à jour par le Scenario « en-tête et vide du bloc » : sur l'écran d'un projet,
  // seule la mémoire du projet est affichée — la section « Utilisateur » n'y est pas.
  it("Scenario: sections et corps à la demande — la mémoire du projet, le corps n'apparaît qu'après « Voir », en texte", async () => {
    mockListes({
      shared: [mem('p-1', 'Convention du dépôt')],
      user: [mem('u-1', "Préférence de l'utilisateur")],
    });
    mocks.getMemory.mockResolvedValue({ id: 'p-1', title: 'Convention du dépôt', body: CORPS_MARKUP });

    const wrapper = mountWidget();
    await flushPromises();

    // Une seule section, « Projet », servie par la portée projet ; la mémoire
    // utilisateur n'est ni lue ni affichée (elle reste dans les paramètres).
    const sections = wrapper.findAll('[data-test="memory-section"]');
    expect(sections).toHaveLength(1);
    expect(sections[0]!.attributes('data-section')).toBe('project');
    expect(sections[0]!.text()).toContain('Projet');
    expect(mocks.listMemories).toHaveBeenCalledTimes(1);
    expect(mocks.listMemories).toHaveBeenCalledWith(PROJET_SCOPE);
    // Titre servi sans corps (Must not : pas de corps avant « Voir »).
    expect(sections[0]!.text()).toContain('Convention du dépôt');
    expect(wrapper.text()).not.toContain("Préférence de l'utilisateur");
    expect(wrapper.find('[data-test="memory-body"]').exists()).toBe(false);
    expect(mocks.getMemory).not.toHaveBeenCalled();

    // « Voir » sur la ligne (section Projet) : le corps s'affiche, en TEXTE.
    await wrapper.get('[data-test="memory-view"]').trigger('click');
    await flushPromises();
    expect(mocks.getMemory).toHaveBeenCalledWith('p-1', PROJET_SCOPE);
    const corps = wrapper.get('[data-test="memory-body"]');
    expect(corps.element.textContent).toBe(CORPS_MARKUP); // littéral : le markup n'est pas analysé
    expect(wrapper.find('b').exists()).toBe(false); // jamais v-html
    expect(wrapper.find('i').exists()).toBe(false);
    expect(mocks.getMemory).toHaveBeenCalledTimes(1);
  });

  it("Scenario: suppression confirmée — remove est appelé et la ligne disparaît ; sans confirmation, rien n'est appelé", async () => {
    mockListes({ shared: [mem('p-1', 'Convention du dépôt')], user: [] });
    mocks.removeMemory.mockResolvedValue(undefined);

    const wrapper = mountWidget();
    await flushPromises();
    expect(wrapper.findAll('[data-test="memory-row"]')).toHaveLength(1);

    // « Supprimer » ouvre une confirmation qui nomme la mémoire ; rien n'est envoyé.
    await wrapper.get('[data-test="memory-delete"]').trigger('click');
    await flushPromises();
    const dialog = document.querySelector('[role="dialog"]');
    expect(dialog).not.toBeNull();
    expect(dialog!.textContent).toContain('Convention du dépôt');
    expect(mocks.removeMemory).not.toHaveBeenCalled();

    // Annuler : la confirmation se referme, rien n'est appelé, la ligne reste.
    (dialog!.querySelector('[data-test="memory-delete-cancel"]') as HTMLElement).click();
    await flushPromises();
    expect(document.querySelector('[role="dialog"]')).toBeNull();
    expect(mocks.removeMemory).not.toHaveBeenCalled();
    expect(wrapper.findAll('[data-test="memory-row"]')).toHaveLength(1);

    // Confirmation explicite : removeMemory(id, portée projet), puis la ligne disparaît.
    await wrapper.get('[data-test="memory-delete"]').trigger('click');
    await flushPromises();
    const dialog2 = document.querySelector('[role="dialog"]');
    expect(dialog2).not.toBeNull();
    (dialog2!.querySelector('[data-test="memory-delete-confirm"]') as HTMLElement).click();
    await flushPromises();
    expect(mocks.removeMemory).toHaveBeenCalledWith('p-1', PROJET_SCOPE);
    expect(wrapper.findAll('[data-test="memory-row"]')).toHaveLength(0);
    // Sections vidées : l'état vide « Rien de retenu pour l'instant ».
    expect(wrapper.text()).toContain("Rien de retenu pour l'instant");
  });

  it("Scenario: ajout et modification — createMemory puis updateMemory au niveau projet, la ligne suit", async () => {
    mockListes({ shared: [], user: [] });
    mocks.createMemory.mockImplementation(
      async (_scope: unknown, draft: { id: string; title: string; body: string }) => ({
        id: draft.id,
        title: draft.title,
        body: draft.body,
      }),
    );
    mocks.updateMemory.mockImplementation(
      async (id: string, _scope: unknown, draft: { title: string; body: string }) => ({
        id,
        ...draft,
      }),
    );

    const wrapper = mountWidget();
    await flushPromises();

    // « Ajouter » (le bouton « + » de l'en-tête, « en-tête et vide du bloc ») : le
    // formulaire partagé s'ouvre.
    await wrapper.get('header.widget-header button.widget-header__add').trigger('click');
    await flushPromises();
    expect(document.querySelector('[role="dialog"]')).not.toBeNull();

    await fillForm('memory-form-title', 'Ma convention');
    await fillForm('memory-form-body', 'du texte');
    await clickForm('memory-form-submit');

    // createMemory au niveau projet, id généré depuis le titre (generateMemoryId réel).
    expect(mocks.createMemory).toHaveBeenCalledWith(PROJET_SCOPE, {
      id: expect.stringMatching(/^ma-convention-[a-z0-9]{6}$/),
      title: 'Ma convention',
      body: 'du texte',
    });
    // La ligne apparaît dans la section projet ; le formulaire est fermé.
    expect(wrapper.get('[data-section="project"]').text()).toContain('Ma convention');
    expect(document.querySelector('[role="dialog"]')).toBeNull();

    // « Modifier » le titre : la mémoire est RELUE (`getMemory`, contenu frais —
    // tâche « Contenu frais à l'édition ») avant d'ouvrir le formulaire prérempli,
    // puis updateMemory.
    const id = (mocks.createMemory.mock.calls[0]?.[1] as { id: string }).id;
    mocks.getMemory.mockResolvedValue({ id, title: 'Ma convention', body: 'du texte' });
    await wrapper.get('[data-test="memory-edit"]').trigger('click');
    await flushPromises();
    expect(mocks.getMemory).toHaveBeenCalledWith(id, PROJET_SCOPE);
    const titre = document.querySelector<HTMLInputElement>('[data-test="memory-form-title"]');
    const corps = document.querySelector<HTMLTextAreaElement>('[data-test="memory-form-body"]');
    expect(titre?.value).toBe('Ma convention');
    expect(corps?.value).toBe('du texte');

    if (titre !== null) {
      titre.value = 'Ma convention v2';
      titre.dispatchEvent(new Event('input', { bubbles: true }));
    }
    await clickForm('memory-form-submit');

    expect(mocks.updateMemory).toHaveBeenCalledWith(id, PROJET_SCOPE, {
      title: 'Ma convention v2',
      body: 'du texte',
    });
    // La ligne suit : le titre de la row est mis à jour, la liste n'a pas rechargé.
    expect(wrapper.get('[data-section="project"]').text()).toContain('Ma convention v2');
    expect(mocks.listMemories).toHaveBeenCalledTimes(1); // uniquement la lecture au montage
  });

  it('« Modifier » sans corps en cache : getMemory charge le corps, le formulaire est prérempli', async () => {
    mockListes({
      shared: [mem('p-1', 'Convention du dépôt')],
      user: [],
    });
    mocks.getMemory.mockResolvedValue({
      id: 'p-1',
      title: 'Convention du dépôt',
      body: CORPS_MARKUP,
    });

    const wrapper = mountWidget();
    await flushPromises();
    expect(mocks.getMemory).not.toHaveBeenCalled();

    await wrapper.get('[data-test="memory-edit"]').trigger('click');
    await flushPromises();

    expect(mocks.getMemory).toHaveBeenCalledWith('p-1', PROJET_SCOPE);
    const titre = document.querySelector<HTMLInputElement>('[data-test="memory-form-title"]');
    const corps = document.querySelector<HTMLTextAreaElement>('[data-test="memory-form-body"]');
    expect(titre?.value).toBe('Convention du dépôt');
    expect(corps?.value).toBe(CORPS_MARKUP);
  });

  // Tâche « Contenu frais à l'édition » (MemoryWidget.sdd) : « Modifier » relit
  // toujours la mémoire (`getMemory`) avant d'ouvrir le formulaire, même si son
  // corps vient d'être chargé par « Voir » — un agent a pu l'écrire entre-temps.
  it("contenu frais à l'édition : « Modifier » relit (getMemory) même si le corps est déjà en cache après « Voir »", async () => {
    mockListes({
      shared: [mem('p-1', 'Convention du dépôt')],
      user: [],
    });
    // Chaque lecture rend un corps différent : l'agent a écrit entre « Voir » et
    // « Modifier » ; seule la 2e lecture porte le contenu frais.
    let lecture = 0;
    mocks.getMemory.mockImplementation(async () => {
      lecture += 1;
      return { id: 'p-1', title: 'Convention du dépôt', body: `corps v${lecture}` };
    });

    const wrapper = mountWidget();
    await flushPromises();

    // « Voir » charge le corps (1re lecture) et le met en cache.
    await wrapper.get('[data-test="memory-view"]').trigger('click');
    await flushPromises();
    expect(mocks.getMemory).toHaveBeenCalledTimes(1);
    expect(wrapper.get('[data-test="memory-body"]').text()).toBe('corps v1');

    // « Modifier » : relecture (2e lecture) malgré le cache — le formulaire
    // s'ouvre sur le contenu FRAIS, pas sur le corps en cache.
    await wrapper.get('[data-test="memory-edit"]').trigger('click');
    await flushPromises();
    expect(mocks.getMemory).toHaveBeenCalledTimes(2);
    expect(mocks.getMemory).toHaveBeenLastCalledWith('p-1', PROJET_SCOPE);
    const titre = document.querySelector<HTMLInputElement>('[data-test="memory-form-title"]');
    const corps = document.querySelector<HTMLTextAreaElement>('[data-test="memory-form-body"]');
    expect(titre?.value).toBe('Convention du dépôt');
    expect(corps?.value).toBe('corps v2');
  });

  // Lot IDE-C (ide.sdd 0.1.1, Scenario `ouvrir une ressource dans un onglet`) :
  // dans l'IDE, « Modifier » ouvre l'édition dans un onglet via l'ouvreur
  // injecté `ide-open` — le formulaire partagé ne s'ouvre pas par-dessus l'IDE
  // (la relecture fraîche et le formulaire vivent côté onglet). Hors de l'IDE
  // (pas d'ouvreur injecté), le comportement est inchangé : les tests ci-dessus
  // le verrouillent.
  it('dans l\'IDE : « Modifier » appelle l\'ouvreur injecté ide-open, sans relire ni ouvrir le formulaire', async () => {
    mockListes({
      shared: [mem('p-1', 'Convention du dépôt')],
      user: [],
    });

    const ideOpen = vi.fn();
    const wrapper = mount(MemoryWidget, {
      props: { config: {}, project: 'demo' },
      global: { provide: { 'ide-open': ideOpen } },
    });
    await flushPromises();

    await wrapper.get('[data-test="memory-edit"]').trigger('click');
    await flushPromises();

    expect(ideOpen).toHaveBeenCalledTimes(1);
    expect(ideOpen).toHaveBeenCalledWith('memory', 'p-1', 'Convention du dépôt');
    // Ni relecture ni formulaire côté widget : l'onglet (côté IDE) porte l'édition.
    expect(mocks.getMemory).not.toHaveBeenCalled();
    expect(document.querySelector('[data-test="memory-form-title"]')).toBeNull();
  });

  // Tâche « Dernière demande seule » (MemoryWidget.sdd) : une réponse de lecture
  // tardive ne change rien — seule la réponse à la DERNIÈRE demande « Modifier »
  // ouvre ou remplit le formulaire ; « Modifier » sur une autre mémoire périme les
  // lectures précédentes.
  it('dernière demande seule : « Modifier » A puis « Modifier » B — la réponse tardive de A ne change rien ; « Enregistrer » vise B avec le contenu de B', async () => {
    mockListes({
      shared: [mem('p-1', 'A'), mem('p-2', 'B')],
      user: [],
    });
    // La lecture de A est RETENUE (promise différée) : sa réponse n'arrive qu'après
    // celle de B.
    let resolveReadA: (entry: { id: string; title: string; body: string }) => void = () => {};
    const readA = new Promise<{ id: string; title: string; body: string }>((resolve) => {
      resolveReadA = resolve;
    });
    mocks.getMemory.mockImplementation(async (id: string) => {
      if (id === 'p-1') return readA;
      return { id: 'p-2', title: 'B', body: 'corps de B' };
    });
    mocks.updateMemory.mockImplementation(
      async (id: string, _scope: unknown, draft: { title: string; body: string }) => ({
        id,
        ...draft,
      }),
    );

    const wrapper = mountWidget();
    await flushPromises();
    const rows = wrapper.findAll('[data-test="memory-row"]');
    expect(rows).toHaveLength(2);

    // « Modifier » A (lecture retenue), puis « Modifier » B : la réponse de B ouvre
    // le formulaire prérempli avec B.
    await rows[0]!.get('[data-test="memory-edit"]').trigger('click');
    await rows[1]!.get('[data-test="memory-edit"]').trigger('click');
    await flushPromises();
    const titre = document.querySelector<HTMLInputElement>('[data-test="memory-form-title"]');
    const corps = document.querySelector<HTMLTextAreaElement>('[data-test="memory-form-body"]');
    expect(titre?.value).toBe('B');
    expect(corps?.value).toBe('corps de B');

    // La réponse TARDIVE de A arrive : elle ne change rien — le formulaire vise
    // toujours B avec le contenu de B.
    resolveReadA({ id: 'p-1', title: 'A', body: 'corps de A' });
    await flushPromises();
    expect(titre?.value).toBe('B');
    expect(corps?.value).toBe('corps de B');

    // « Enregistrer » : updateMemory vise B avec le contenu de B (jamais A).
    if (titre !== null) {
      titre.value = 'B v2';
      titre.dispatchEvent(new Event('input', { bubbles: true }));
    }
    await clickForm('memory-form-submit');

    expect(mocks.updateMemory).toHaveBeenCalledWith('p-2', PROJET_SCOPE, {
      title: 'B v2',
      body: 'corps de B',
    });
    expect(mocks.updateMemory).not.toHaveBeenCalledWith(
      'p-1',
      expect.anything(),
      expect.anything(),
    );
  });

  // Tâche « Dernière demande seule » (MemoryWidget.sdd) : « Ajouter » périme les
  // lectures « Modifier » précédentes — une réponse tardive ne détourne pas le
  // formulaire de la création.
  it('dernière demande seule : « Modifier » A puis « Ajouter » avant la réponse — création, A intacte', async () => {
    mockListes({ shared: [mem('p-1', 'A')], user: [] });
    // La lecture de A est retenue : sa réponse n'arrive qu'après l'ouverture du
    // formulaire de création.
    let resolveReadA: (entry: { id: string; title: string; body: string }) => void = () => {};
    const readA = new Promise<{ id: string; title: string; body: string }>((resolve) => {
      resolveReadA = resolve;
    });
    mocks.getMemory.mockImplementation(async () => readA);
    mocks.createMemory.mockImplementation(
      async (_scope: unknown, draft: { id: string; title: string; body: string }) => draft,
    );

    const wrapper = mountWidget();
    await flushPromises();

    // « Modifier » A (lecture retenue), puis « Ajouter » avant la réponse : le
    // formulaire de création s'ouvre.
    await wrapper.get('[data-test="memory-edit"]').trigger('click');
    await wrapper.get('header.widget-header button.widget-header__add').trigger('click');
    await flushPromises();
    expect(document.querySelector('[role="dialog"]')).not.toBeNull();

    // La réponse TARDIVE de A arrive : « Ajouter » a périé la lecture — le
    // formulaire reste une création vide.
    resolveReadA({ id: 'p-1', title: 'A', body: 'corps de A' });
    await flushPromises();
    const titre = document.querySelector<HTMLInputElement>('[data-test="memory-form-title"]');
    expect(titre?.value).toBe('');

    await fillForm('memory-form-title', 'Nouvelle');
    await fillForm('memory-form-body', 'contenu');
    await clickForm('memory-form-submit');

    // Création, et A intacte : aucune modification n'est envoyée.
    expect(mocks.createMemory).toHaveBeenCalledWith(PROJET_SCOPE, {
      id: expect.stringMatching(/^nouvelle-[a-z0-9]{6}$/),
      title: 'Nouvelle',
      body: 'contenu',
    });
    expect(mocks.updateMemory).not.toHaveBeenCalled();
  });

  // Mis à jour par le Scenario « en-tête et vide du bloc » : sur l'écran d'un projet,
  // la section « Utilisateur » n'existe plus dans le widget ; une erreur de lecture ne
  // prive que la mémoire du projet.
  it('Scenario: une section en erreur — la section projet porte role="alert" avec « Réessayer », sans section « Utilisateur »', async () => {
    mockListes({
      shared: new ApiError(500, undefined, 'HTTP 500'),
      user: [mem('u-1', 'Préférence')],
    });

    const wrapper = mountWidget();
    await flushPromises();

    const projet = wrapper.get('[data-section="project"]');
    expect(projet.find('[role="alert"]').exists()).toBe(true);
    expect(projet.text()).toContain('Réessayer');
    // La mémoire utilisateur n'est ni lue ni affichée (écran d'un projet).
    expect(wrapper.find('[data-section="user"]').exists()).toBe(false);
    expect(wrapper.text()).not.toContain('Préférence');

    // « Réessayer » ne recharge que la mémoire du projet.
    await projet.get('[data-test="memory-retry"]').trigger('click');
    await flushPromises();
    expect(mocks.listMemories).toHaveBeenCalledTimes(2); // 1 au montage + 1 reprise
  });

  // Le Scenario « en-tête et vide du bloc » (MemoryWidget.sdd) : sur l'écran d'un
  // PROJET, seule la mémoire du projet est affichée — la section « Utilisateur » n'y
  // est pas (elle reste dans les paramètres). Le widget exige un projet (le registre
  // refuse le montage sans lui) : il n'est donc monté QUE sur l'écran d'un projet.
  it('Scenario: en-tête et vide du bloc — en-tête « Mémoire » avec « + » nommé, vide en UNE ligne discrète, seule la mémoire du projet', async () => {
    mockListes({ shared: [], user: [] });

    const wrapper = mountWidget();
    await flushPromises();

    // En-tête « Mémoire » (WidgetHeader) avec son action d'ajout en bouton « + »
    // nommé par aria-label et title.
    const header = wrapper.get('header.widget-header');
    expect(header.text()).toContain('Mémoire');
    const add = header.get('button.widget-header__add');
    expect(add.text()).toBe('+');
    expect(add.attributes('aria-label')).toBeTruthy();
    expect(add.attributes('title')).toBeTruthy();

    // Le vide tient en UNE ligne discrète, sans grand cadre : un texte muet, pas de carte.
    const vides = wrapper.findAll('[data-test="memory-empty"]');
    expect(vides).toHaveLength(1);
    expect(vides[0]!.text()).toBe("Rien de retenu pour l'instant");
    expect(vides[0]!.element.tagName).toBe('P');

    // Sur l'écran d'un projet, seule la mémoire du projet : pas de section
    // « Utilisateur » et aucune lecture de son niveau.
    expect(wrapper.find('[data-section="user"]').exists()).toBe(false);
    expect(wrapper.text()).not.toContain('Utilisateur');
    expect(mocks.listMemories).toHaveBeenCalledTimes(1);
    expect(mocks.listMemories).toHaveBeenCalledWith(PROJET_SCOPE);
  });

  it('état vide : « Rien de retenu pour l\'instant » dans la section vide', async () => {
    mockListes({ shared: [], user: [] });

    const wrapper = mountWidget();
    await flushPromises();

    // Une seule section sur l'écran d'un projet (« en-tête et vide du bloc »).
    const vides = wrapper.findAll('[data-test="memory-empty"]');
    expect(vides).toHaveLength(1);
    for (const vide of vides) {
      expect(vide.text()).toBe("Rien de retenu pour l'instant");
    }
  });

  it('503 : « La mémoire n\'est pas disponible sur ce serveur », sans réessai automatique', async () => {
    mockListes({
      shared: new ApiError(503, undefined, 'VNL: memory store unavailable'),
      user: [mem('u-1', 'Préférence')],
    });

    const wrapper = mountWidget();
    await flushPromises();

    const projet = wrapper.get('[data-section="project"]');
    expect(projet.text()).toContain("La mémoire n'est pas disponible sur ce serveur");
    expect(projet.find('[role="alert"]').exists()).toBe(true);
    // Pas de « Réessayer » : le 503 ne se retente pas en boucle.
    const reessaient = wrapper.findAll('button').filter((b) => b.text().includes('Réessayer'));
    expect(reessaient).toHaveLength(0);
    // Une seule lecture (celle du projet) : aucun réessai automatique.
    expect(mocks.listMemories).toHaveBeenCalledTimes(1);
  });

  it('tri par identifiant (dsd/app/memory.md#FR-1) : les lignes suivent l\'ordre des identifiants', async () => {
    mockListes({
      shared: [mem('p-3', 'Troisième'), mem('p-1', 'Première'), mem('p-2', 'Deuxième')],
      user: [],
    });

    const wrapper = mountWidget();
    await flushPromises();

    const titres = wrapper.findAll('[data-test="memory-row-title"]').map((t) => t.text());
    expect(titres).toEqual(['Première', 'Deuxième', 'Troisième']);
  });

  it('sans projet : le widget l\'annonce et ne lit rien (le moteur refuse le montage, widgetRegistry.sdd)', async () => {
    const wrapper = mountWidget({ project: undefined });
    await flushPromises();

    expect(wrapper.text()).toContain('exige un projet');
    expect(mocks.listMemories).not.toHaveBeenCalled();
  });

  it('structure : pre-wrap sur le corps, jamais v-html, jetons de thème, pas de console.log', () => {
    const style = widgetSource.split('<style scoped>')[1] ?? '';
    expect(style).toMatch(/\.mw-body\s*\{[\s\S]*?white-space:\s*pre-wrap;/);
    expect(widgetSource).not.toMatch(/v-html/);
    expect(widgetSource).not.toMatch(/console\.log/);
    // Aucune couleur en dur dans le style du widget (jetons de theme.css seulement).
    expect(style).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
  });

  // Scenario « le titre suit un renommage » (ide.sdd) : dans l'IDE, IdeShell
  // fournit un compteur `memory-version` (modèle `git-version`) que le widget
  // injecte — un enregistrement réussi depuis un onglet mémoire l'incrémente
  // et le widget relit sa liste. Hors de l'IDE (non injecté), comportement
  // inchangé : une seule lecture au montage.
  it('memory-version fourni : la liste est relue à chaque incrément ; hors IDE, une seule lecture', async () => {
    mockListes({ shared: [mem('p-1', 'Convention du dépôt')], user: [] });

    const version = ref(0);
    const wrapper = mount(MemoryWidget, {
      props: { config: {}, project: 'demo' },
      global: { provide: { 'memory-version': version } },
    });
    await flushPromises();
    expect(mocks.listMemories).toHaveBeenCalledTimes(1);

    version.value += 1;
    await flushPromises();
    expect(mocks.listMemories).toHaveBeenCalledTimes(2);

    version.value += 1;
    await flushPromises();
    expect(mocks.listMemories).toHaveBeenCalledTimes(3);

    // Hors de l'IDE (compteur non injecté) : une seule lecture au montage,
    // aucune relecture — comportement inchangé.
    wrapper.unmount();
    mocks.listMemories.mockClear();
    const horsIde = mountWidget();
    await flushPromises();
    expect(mocks.listMemories).toHaveBeenCalledTimes(1);
    horsIde.unmount();
  });
});

// -----------------------------------------------------------------------------
// Bouton « Envoyer à l'assistant » de la ligne mémoire (sendToAssistant.sdd,
// tâche 0.2.0 « boutons santé et mémoire ») : la ligne joint une pièce
// `mémoire` (titre ; le corps est chargé au clic s'il ne l'est pas) au registre
// `ide-attachments` injecté puis ouvre l'assistant — et n'envoie rien
// (Must not « envoyer un message »). Un échec de chargement s'affiche comme
// les autres erreurs du widget et rien n'est joint. Sans registre (tableau
// sans widget chat), le bouton n'est pas rendu (Exposes « null sans registre »).
describe('sendToAssistant — bouton mémoire (sendToAssistant.sdd)', () => {
  function mountWithRegistry(registry: AttachmentsRegistry, open: () => void) {
    return mount(MemoryWidget, {
      props: { config: {}, project: 'demo' },
      global: { provide: { 'ide-attachments': registry, 'open-assistant': open } },
    });
  }

  it("Scenario: joindre une mémoire — le corps est chargé au clic, la pièce attend dans la saisie, l'assistant est ouvert, rien n'est envoyé", async () => {
    mockListes({ shared: [mem('p-1', 'Convention du dépôt')], user: [] });
    mocks.getMemory.mockResolvedValue({
      id: 'p-1',
      title: 'Convention du dépôt',
      body: 'toujours formater avec rustfmt',
    });

    const registry = createAttachments();
    const takeSpy = vi.spyOn(registry, 'takeMessage');
    const open = vi.fn();
    const wrapper = mountWithRegistry(registry, open);
    await flushPromises();

    // Bouton natif, nom accessible « Envoyer à l'assistant » (sendToAssistant.sdd, Must).
    const bouton = wrapper.get('[data-test="memory-send"]');
    expect(bouton.element.tagName).toBe('BUTTON');
    expect(bouton.text()).toBe("Envoyer à l'assistant");

    // Le corps n'est pas chargé avant le clic (Must not « afficher un corps avant « Voir » »).
    expect(mocks.getMemory).not.toHaveBeenCalled();

    await bouton.trigger('click');
    await flushPromises();

    // Le corps est chargé au clic (s'il ne l'est pas).
    expect(mocks.getMemory).toHaveBeenCalledWith('p-1', PROJET_SCOPE);
    // Une pièce `mémoire` attend dans la saisie : titre, corps.
    expect(registry.pending.value).toHaveLength(1);
    expect(registry.pending.value[0]).toMatchObject({
      kind: 'mémoire',
      label: 'Convention du dépôt',
      text: 'toujours formater avec rustfmt',
    });
    // L'assistant est ouvert…
    expect(open).toHaveBeenCalledTimes(1);
    // …rien n'est envoyé : la composition (chemin de l'envoi) n'est jamais appelée.
    expect(takeSpy).not.toHaveBeenCalled();
  });

  it('corps déjà chargé (« Voir ») : joindre ne relit pas la mémoire', async () => {
    mockListes({ shared: [mem('p-1', 'Convention du dépôt')], user: [] });
    mocks.getMemory.mockResolvedValue({
      id: 'p-1',
      title: 'Convention du dépôt',
      body: 'corps retenu',
    });

    const registry = createAttachments();
    const wrapper = mountWithRegistry(registry, vi.fn());
    await flushPromises();

    // « Voir » charge le corps (1re lecture).
    await wrapper.get('[data-test="memory-view"]').trigger('click');
    await flushPromises();
    expect(mocks.getMemory).toHaveBeenCalledTimes(1);

    // Joindre : le corps est déjà chargé — aucune relecture, la pièce est jointe.
    await wrapper.get('[data-test="memory-send"]').trigger('click');
    await flushPromises();
    expect(mocks.getMemory).toHaveBeenCalledTimes(1);
    expect(registry.pending.value).toHaveLength(1);
    expect(registry.pending.value[0]).toMatchObject({
      kind: 'mémoire',
      label: 'Convention du dépôt',
      text: 'corps retenu',
    });
  });

  it("échec de chargement du corps : affiché comme les autres erreurs du widget, rien n'est joint", async () => {
    mockListes({ shared: [mem('p-1', 'Convention du dépôt')], user: [] });
    mocks.getMemory.mockRejectedValue(new Error('store hors service'));

    const registry = createAttachments();
    const open = vi.fn();
    const wrapper = mountWithRegistry(registry, open);
    await flushPromises();

    await wrapper.get('[data-test="memory-send"]').trigger('click');
    await flushPromises();

    // L'échec s'affiche comme les autres erreurs du widget (même emplacement, role="alert").
    const erreur = wrapper.get('[data-test="memory-action-error"]');
    expect(erreur.text()).toContain('store hors service');
    expect(erreur.attributes('role')).toBe('alert');
    // Rien n'est joint, l'assistant n'est pas ouvert.
    expect(registry.pending.value).toHaveLength(0);
    expect(open).not.toHaveBeenCalled();
  });

  it("sans chat à l'écran (aucun registre fourni) : aucun bouton « Envoyer à l'assistant »", async () => {
    mockListes({ shared: [mem('p-1', 'Convention du dépôt')], user: [] });

    // Montage sans registre `ide-attachments` : le composable rend null, le
    // bouton n'est pas rendu (sendToAssistant.sdd, Exposes).
    const wrapper = mountWidget();
    await flushPromises();
    expect(wrapper.find('[data-test="memory-send"]').exists()).toBe(false);
  });
});