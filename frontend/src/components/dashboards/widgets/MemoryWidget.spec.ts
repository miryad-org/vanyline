import { flushPromises, mount } from '@vue/test-utils';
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
}));

vi.mock('../../../api/memoryClient', () => mocks);

/** Portées du widget (`MemoryWidget.sdd`, `Exposes`) : « Projet » = niveau partagé
 *  indexé par la référence du projet ; « Utilisateur » = niveau utilisateur. */
const PROJET_SCOPE = { level: 'shared', reference: 'demo' };
const USER_SCOPE = { level: 'user' };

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
});

describe('MemoryWidget', () => {
  it("Scenario: sections et corps à la demande — deux sections, le corps n'apparaît qu'après « Voir », en texte", async () => {
    mockListes({
      shared: [mem('p-1', 'Convention du dépôt')],
      user: [mem('u-1', "Préférence de l'utilisateur")],
    });
    mocks.getMemory.mockResolvedValue({ id: 'p-1', title: 'Convention du dépôt', body: CORPS_MARKUP });

    const wrapper = mountWidget();
    await flushPromises();

    // Deux sections, « Projet » puis « Utilisateur », servies par les deux portées.
    const sections = wrapper.findAll('[data-test="memory-section"]');
    expect(sections).toHaveLength(2);
    expect(sections[0]!.attributes('data-section')).toBe('project');
    expect(sections[0]!.text()).toContain('Projet');
    expect(sections[1]!.attributes('data-section')).toBe('user');
    expect(sections[1]!.text()).toContain('Utilisateur');
    expect(mocks.listMemories).toHaveBeenCalledWith(PROJET_SCOPE);
    expect(mocks.listMemories).toHaveBeenCalledWith(USER_SCOPE);
    // Titres servis sans corps (Must not : pas de corps avant « Voir »).
    expect(sections[0]!.text()).toContain('Convention du dépôt');
    expect(sections[1]!.text()).toContain("Préférence de l'utilisateur");
    expect(wrapper.find('[data-test="memory-body"]').exists()).toBe(false);
    expect(mocks.getMemory).not.toHaveBeenCalled();

    // « Voir » sur la première ligne (section Projet) : le corps s'affiche, en TEXTE.
    await wrapper.get('[data-test="memory-view"]').trigger('click');
    await flushPromises();
    expect(mocks.getMemory).toHaveBeenCalledWith('p-1', PROJET_SCOPE);
    const corps = wrapper.get('[data-test="memory-body"]');
    expect(corps.element.textContent).toBe(CORPS_MARKUP); // littéral : le markup n'est pas analysé
    expect(wrapper.find('b').exists()).toBe(false); // jamais v-html
    expect(wrapper.find('i').exists()).toBe(false);
    // Le corps de la ligne utilisateur n'apparaît pas (ni sa requête).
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

  it('Scenario: une section en erreur — la section projet porte role="alert" avec « Réessayer », la section utilisateur est servie', async () => {
    mockListes({
      shared: new ApiError(500, undefined, 'HTTP 500'),
      user: [mem('u-1', 'Préférence')],
    });

    const wrapper = mountWidget();
    await flushPromises();

    const projet = wrapper.get('[data-section="project"]');
    expect(projet.find('[role="alert"]').exists()).toBe(true);
    expect(projet.text()).toContain('Réessayer');
    // L'échec d'une section ne prive pas l'autre : la section utilisateur est servie.
    const utilisateur = wrapper.get('[data-section="user"]');
    expect(utilisateur.text()).toContain('Préférence');
    expect(utilisateur.find('[role="alert"]').exists()).toBe(false);

    // « Réessayer » ne recharge que la section en échec.
    await projet.get('[data-test="memory-retry"]').trigger('click');
    await flushPromises();
    expect(mocks.listMemories).toHaveBeenCalledTimes(3); // 2 au montage + 1 reprise
  });

  it('état vide : « Rien de retenu pour l\'instant » dans chaque section vide', async () => {
    mockListes({ shared: [], user: [] });

    const wrapper = mountWidget();
    await flushPromises();

    const vides = wrapper.findAll('[data-test="memory-empty"]');
    expect(vides).toHaveLength(2);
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
    // Une seule lecture par section : aucun réessai automatique.
    expect(mocks.listMemories).toHaveBeenCalledTimes(2);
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
});