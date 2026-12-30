import { flushPromises, mount } from '@vue/test-utils';
import { createAttachments, type AttachmentsRegistry } from '@vanyline/ui';
import { afterEach, describe, expect, it, vi } from 'vitest';
import FeedWidget from './FeedWidget.vue';
import { ApiError } from '../../../api/client';
import type { FeedEntry, FeedSource } from '../../../api/feedsClient';

// Scenarios de FeedWidget.sdd. Le module `feedsClient` est mocké (ses cinq fonctions
// d'`Exposes`) : chaque Scenario vérifie l'appel client ET le DOM rendu. Le contenu
// tiers est du TEXTE (FR-5) : aucune interpolation en HTML (`v-html` interdit).

const mocks = vi.hoisted(() => ({
  listSources: vi.fn(),
  addSource: vi.fn(),
  removeSource: vi.fn(),
  listEntries: vi.fn(),
  setEntryState: vi.fn(),
}));

vi.mock('../../../api/feedsClient', () => mocks);

function entry(overrides: Partial<FeedEntry> & { id: number }): FeedEntry {
  return {
    source_id: 1,
    source_label: 'Issues',
    title: `entrée ${overrides.id}`,
    link: 'https://example.org/e/1',
    published_at: '2026-12-20T09:00:00Z',
    summary: null,
    content: null,
    read: false,
    ...overrides,
  };
}

function source(overrides: Partial<FeedSource> & { id: number }): FeedSource {
  return {
    url: 'https://example.org/feed.atom',
    label: 'Issues',
    kind: 'issues',
    created_at: '2026-12-19T08:00:00Z',
    ...overrides,
  };
}

function mountWidget(props: Record<string, unknown> = {}) {
  return mount(FeedWidget, { props: { config: {}, project: 'demo', ...props } });
}

afterEach(() => {
  vi.restoreAllMocks();
  mocks.listSources.mockReset();
  mocks.addSource.mockReset();
  mocks.removeSource.mockReset();
  mocks.listEntries.mockReset();
  mocks.setEntryState.mockReset();
});

describe('FeedWidget', () => {
  it('Scenario: entrées non lues d\'abord — les non lues en tête et en gras, chaque titre est un lien externe', async () => {
    // Deux lues, deux non lues : l'API rend de la plus récente à la plus ancienne, sans
    // garantie d'ordre lu/non lu — le widget met les non lues en tête.
    mocks.listEntries.mockResolvedValue([
      entry({ id: 1, read: true, title: 'lue A', link: 'https://example.org/a' }),
      entry({ id: 2, read: false, title: 'non lue A', link: 'https://example.org/b' }),
      entry({ id: 3, read: true, title: 'lue B', link: 'http://example.org/c' }),
      entry({ id: 4, read: false, title: 'non lue B', link: 'https://example.org/d' }),
    ]);
    mocks.listSources.mockResolvedValue([]);

    const wrapper = mountWidget();
    await flushPromises();

    const lignes = wrapper.findAll('[data-test="feed-entry"]');
    expect(lignes).toHaveLength(4);
    const titres = lignes.map((l) => l.get('[data-test="feed-title"]').text());
    expect(titres).toEqual(['non lue A', 'non lue B', 'lue A', 'lue B']);
    // Les non lues portent la classe du gras (les lues non) ; chaque titre est un lien
    // externe avec rel="noopener noreferrer".
    expect(lignes[0]!.classes()).toContain('fw-entry--unread');
    expect(lignes[1]!.classes()).toContain('fw-entry--unread');
    expect(lignes[2]!.classes()).not.toContain('fw-entry--unread');
    expect(lignes[3]!.classes()).not.toContain('fw-entry--unread');
    const liens = wrapper.findAll('[data-test="feed-link"]');
    expect(liens).toHaveLength(4);
    for (const lien of liens) {
      expect(lien.attributes('target')).toBe('_blank');
      expect(lien.attributes('rel')).toBe('noopener noreferrer');
    }
    // Libellé de la source et date relative sur chaque ligne.
    expect(lignes[0]!.get('[data-test="feed-meta"]').text()).toContain('Issues');
  });

  it('Scenario: contenu hostile — le titre est du texte visible, aucun élément img, le lien javascript: n\'est pas cliquable', async () => {
    mocks.listEntries.mockResolvedValue([
      entry({
        id: 1,
        title: '<img src=x onerror=alert(1)>',
        link: 'javascript:alert(1)',
        summary: '<b>résumé</b>',
      }),
    ]);
    mocks.listSources.mockResolvedValue([source({ id: 1 })]);

    const wrapper = mountWidget();
    await flushPromises();

    // Titre et résumé rendus TELS QUELS, en texte : aucun élément img, aucun lien.
    expect(wrapper.get('[data-test="feed-entry"]').text()).toContain('<img src=x onerror=alert(1)>');
    expect(wrapper.get('[data-test="feed-entry"]').text()).toContain('<b>résumé</b>');
    expect(wrapper.find('img').exists()).toBe(false);
    expect(wrapper.find('a').exists()).toBe(false);
  });

  it('Scenario: déplier le contenu d\'une entrée — « Ajouts » puis « images » en TEXTE sur des lignes distinctes, aucun élément du flux, aucune requête', async () => {
    mocks.listEntries.mockResolvedValue([
      entry({
        id: 1,
        summary: null,
        content: '<h2>Ajouts</h2><ul><li>images</li></ul><img src=x onerror=alert(1)>',
      }),
    ]);
    mocks.listSources.mockResolvedValue([]);

    const wrapper = mountWidget();
    await flushPromises();

    // Avant dépliage, le contenu n'est pas affiché ; l'entrée avec contenu offre un
    // dépliage.
    expect(wrapper.find('[data-test="feed-content"]').exists()).toBe(false);
    await wrapper.get('[data-test="feed-expand"]').trigger('click');

    const contenu = wrapper.get('[data-test="feed-content"]');
    // Extraction par DOMParser en TEXTE : « Ajouts » puis « images » sur des lignes
    // distinctes, et AUCUN élément issu du flux dans la page (pas d'img, pas de h2,
    // aucun élément enfant : que du texte — donc aucune requête déclenchée par le
    // contenu, contrairement à innerHTML/v-html).
    const lignes = (contenu.element.textContent ?? '')
      .split('\n')
      .map((l) => l.trim())
      .filter((l) => l !== '');
    expect(lignes).toEqual(['Ajouts', 'images']);
    expect(contenu.element.children).toHaveLength(0);
    expect(wrapper.find('img').exists()).toBe(false);
    expect(wrapper.find('script').exists()).toBe(false);
    expect(wrapper.text()).not.toContain('<h2>');
    expect(wrapper.text()).not.toContain('<img');
  });

  it('Scenario: déplier le contenu d\'une entrée — une entrée sans résumé ni contenu n\'offre pas de dépliage', async () => {
    mocks.listEntries.mockResolvedValue([entry({ id: 1, summary: null, content: null })]);
    mocks.listSources.mockResolvedValue([]);

    const wrapper = mountWidget();
    await flushPromises();

    expect(wrapper.find('[data-test="feed-expand"]').exists()).toBe(false);
    expect(wrapper.find('[data-test="feed-content"]').exists()).toBe(false);
  });

  it('Scenario: déplier le contenu d\'une entrée — un bloc est séparé aussi du texte qui le PRÉCÈDE (« Intro », « images »)', async () => {
    mocks.listEntries.mockResolvedValue([
      entry({ id: 1, summary: null, content: '<div>Intro<ul><li>images</li></ul></div>' }),
    ]);
    mocks.listSources.mockResolvedValue([]);

    const wrapper = mountWidget();
    await flushPromises();
    await wrapper.get('[data-test="feed-expand"]').trigger('click');

    const contenu = wrapper.get('[data-test="feed-content"]');
    const lignes = (contenu.element.textContent ?? '')
      .split('\n')
      .map((l) => l.trim())
      .filter((l) => l !== '');
    expect(lignes).toEqual(['Intro', 'images']);
  });

  it('Scenario: déplier le contenu d\'une entrée — les cellules d\'un tableau ne se collent pas', async () => {
    mocks.listEntries.mockResolvedValue([
      entry({ id: 1, summary: null, content: '<table><tr><td>a</td><td>b</td></tr></table>' }),
    ]);
    mocks.listSources.mockResolvedValue([]);

    const wrapper = mountWidget();
    await flushPromises();
    await wrapper.get('[data-test="feed-expand"]').trigger('click');

    const contenu = wrapper.get('[data-test="feed-content"]');
    const lignes = (contenu.element.textContent ?? '')
      .split('\n')
      .map((l) => l.trim())
      .filter((l) => l !== '');
    expect(lignes).toEqual(['a', 'b']);
  });

  it('Scenario: marquer lu — setEntryState(project, id, true) est appelé et l\'entrée perd son gras', async () => {
    mocks.listEntries.mockResolvedValue([entry({ id: 42, read: false })]);
    mocks.listSources.mockResolvedValue([]);
    mocks.setEntryState.mockResolvedValue(undefined);

    const wrapper = mountWidget();
    await flushPromises();
    expect(wrapper.get('[data-test="feed-entry"]').classes()).toContain('fw-entry--unread');

    await wrapper.get('[data-test="mark-read"]').trigger('click');
    await flushPromises();

    expect(mocks.setEntryState).toHaveBeenCalledWith('demo', 42, true);
    expect(wrapper.get('[data-test="feed-entry"]').classes()).not.toContain('fw-entry--unread');
  });

  it('Scenario: ajouter une source — addSource est appelé, la liste des sources et des entrées est relue', async () => {
    mocks.listSources.mockResolvedValue([source({ id: 1 })]);
    mocks.listEntries.mockResolvedValue([entry({ id: 1 })]);
    mocks.addSource.mockResolvedValue(
      source({ id: 2, url: 'https://example.org/new.atom', label: 'Depends', kind: 'releases' }),
    );

    const wrapper = mountWidget();
    await flushPromises();
    const avantSources = mocks.listSources.mock.calls.length;
    const avantEntries = mocks.listEntries.mock.calls.length;
    expect(avantSources).toBe(1);
    expect(avantEntries).toBe(1);

    await wrapper.get('input[data-test="source-url-input"]').setValue('https://example.org/new.atom');
    await wrapper.get('input[data-test="source-label"]').setValue('Depends');
    await wrapper.get('select[data-test="source-kind"]').setValue('releases');
    await wrapper.get('button[data-test="source-add"]').trigger('click');
    await flushPromises();

    expect(mocks.addSource).toHaveBeenCalledWith('demo', {
      url: 'https://example.org/new.atom',
      label: 'Depends',
      kind: 'releases',
    });
    // Les deux listes sont relues après l'ajout.
    expect(mocks.listSources.mock.calls.length).toBe(avantSources + 1);
    expect(mocks.listEntries.mock.calls.length).toBe(avantEntries + 1);
  });

  it('Scenario: ajout refusé — le message de l\'API est affiché sous le formulaire, rien n\'est ajouté', async () => {
    mocks.listSources.mockResolvedValue([source({ id: 1 })]);
    mocks.listEntries.mockResolvedValue([]);
    mocks.addSource.mockRejectedValue(
      new ApiError(422, 'VNL-APP-FDS-012', 'VNL-APP-FDS-012: adresse non publique'),
    );

    const wrapper = mountWidget();
    await flushPromises();

    await wrapper.get('input[data-test="source-url-input"]').setValue('http://10.0.0.1/a');
    await wrapper.get('input[data-test="source-label"]').setValue('x');
    await wrapper.get('button[data-test="source-add"]').trigger('click');
    await flushPromises();

    // Le message du refus est affiché sous le formulaire ; la liste est inchangée (aucune
    // relecture, aucune source ajoutée).
    expect(wrapper.get('[data-test="feed-form-error"]').text()).toContain('adresse non publique');
    expect(mocks.listSources.mock.calls.length).toBe(1);
    expect(mocks.listEntries.mock.calls.length).toBe(1);
    const lignes = wrapper.findAll('[data-test="source-row"]');
    expect(lignes).toHaveLength(1);
  });

  it('Scenario: flux éteints — « La veille n\'est pas disponible sur ce serveur », pas de bouton « Réessayer » en boucle', async () => {
    mocks.listEntries.mockRejectedValue(
      new ApiError(503, 'VNL-APP-FDS-014', 'VNL-APP-FDS-014: feeds engine disabled'),
    );
    // La liste des sources ne dépend pas du moteur : elle se lit normalement.
    mocks.listSources.mockResolvedValue([]);

    const wrapper = mountWidget();
    await flushPromises();

    expect(wrapper.get('[data-test="feed-unavailable"]').text()).toContain(
      "La veille n'est pas disponible sur ce serveur",
    );
    // Pas de « Réessayer » : le 503 ne se retente pas en boucle.
    const reessaient = wrapper.findAll('button').filter((b) => b.text().includes('Réessayer'));
    expect(reessaient).toHaveLength(0);
    // Une seule lecture : aucun réessai automatique.
    expect(mocks.listEntries).toHaveBeenCalledTimes(1);
  });

  it('Scenario: sans projet — le widget l\'annonce et ne lit rien (le moteur refuse le montage, widgetRegistry.sdd)', async () => {
    const wrapper = mountWidget({ project: undefined });
    await flushPromises();

    expect(wrapper.text()).toContain('exige un projet');
    expect(mocks.listEntries).not.toHaveBeenCalled();
    expect(mocks.listSources).not.toHaveBeenCalled();
  });

  it('chargement : squelette pendant la lecture, puis la liste', async () => {
    let resoudre: (entrees: FeedEntry[]) => void = () => {};
    mocks.listEntries.mockImplementation(
      () =>
        new Promise<FeedEntry[]>((resolve) => {
          resoudre = resolve;
        }),
    );
    mocks.listSources.mockResolvedValue([]);

    const wrapper = mountWidget();
    expect(wrapper.find('[data-test="feed-loading"]').exists()).toBe(true);

    resoudre([entry({ id: 1 })]);
    await flushPromises();
    expect(wrapper.find('[data-test="feed-loading"]').exists()).toBe(false);
    expect(wrapper.findAll('[data-test="feed-entry"]')).toHaveLength(1);
  });

  it('erreur (sans 503) : message role="alert" avec « Réessayer », qui relit la liste', async () => {
    mocks.listEntries
      .mockRejectedValueOnce(new ApiError(500, undefined, 'HTTP 500'))
      .mockResolvedValue([entry({ id: 1 })]);
    mocks.listSources.mockResolvedValue([]);

    const wrapper = mountWidget();
    await flushPromises();

    const erreur = wrapper.get('[data-test="feed-error"]');
    expect(erreur.find('[role="alert"]').exists()).toBe(true);
    expect(erreur.text()).toContain('HTTP 500');
    await wrapper.get('[data-test="feed-retry"]').trigger('click');
    await flushPromises();

    expect(mocks.listEntries).toHaveBeenCalledTimes(2);
    expect(wrapper.findAll('[data-test="feed-entry"]')).toHaveLength(1);
  });

  it('sources : « Sources (N) » dépliable, liste avec « Retirer », URL tronquée', async () => {
    mocks.listSources.mockResolvedValue([
      source({ id: 1, url: 'https://example.org/atom/issues/du/depot', label: 'Issues', kind: 'issues' }),
    ]);
    mocks.listEntries.mockResolvedValue([]);
    mocks.removeSource.mockResolvedValue(undefined);

    const wrapper = mountWidget();
    await flushPromises();

    const pied = wrapper.get('[data-test="feed-sources"]');
    expect(pied.text()).toContain('Gérer les sources (1)');
    const ligne = wrapper.get('[data-test="source-row"]');
    expect(ligne.text()).toContain('Issues');
    expect(ligne.text()).toContain('issues');
    // URL tronquée à l'affichage, complète dans l'attribut title.
    const url = ligne.get('[data-test="source-url"]');
    expect(url.text().length).toBeLessThan('https://example.org/atom/issues/du/depot'.length);
    expect(url.text()).toContain('…');
    expect(url.attributes('title')).toBe('https://example.org/atom/issues/du/depot');

    await wrapper.get('[data-test="source-remove"]').trigger('click');
    await flushPromises();
    expect(mocks.removeSource).toHaveBeenCalledWith('demo', 1);
    // Les listes sont relues après le retrait.
    expect(mocks.listSources.mock.calls.length).toBe(2);
    expect(mocks.listEntries.mock.calls.length).toBe(2);
  });

  it('état vide : « Aucune source. Ajoutez le flux Atom des issues ou des releases du dépôt. »', async () => {
    mocks.listSources.mockResolvedValue([]);
    mocks.listEntries.mockResolvedValue([]);

    const wrapper = mountWidget();
    await flushPromises();

    expect(wrapper.get('[data-test="feed-empty"]').text()).toBe(
      'Aucune source. Ajoutez le flux Atom des issues ou des releases du dépôt.',
    );
  });

  it('Scenario: en-tête et vide du bloc — en-tête « Sources » avec « + » nommé, vide en UNE ligne discrète', async () => {
    mocks.listSources.mockResolvedValue([]);
    mocks.listEntries.mockResolvedValue([]);

    const wrapper = mountWidget();
    await flushPromises();

    // En-tête « Sources » (WidgetHeader) avec son action d'ajout en bouton « + »
    // nommé par aria-label et title.
    const header = wrapper.get('header.widget-header');
    expect(header.text()).toContain('Sources');
    const add = header.get('button.widget-header__add');
    expect(add.text()).toBe('+');
    expect(add.attributes('aria-label')).toBeTruthy();
    expect(add.attributes('title')).toBeTruthy();

    // Le vide tient en UNE ligne discrète, sans grand cadre : un simple texte muet.
    expect(wrapper.get('[data-test="feed-empty"]').text()).toBe(
      'Aucune source. Ajoutez le flux Atom des issues ou des releases du dépôt.',
    );
  });

  it('Scenario: en-tête et vide du bloc — le « + » ouvre la section qui contient le formulaire « Ajouter une source »', async () => {
    mocks.listSources.mockResolvedValue([]);
    mocks.listEntries.mockResolvedValue([]);

    const wrapper = mountWidget();
    await flushPromises();

    // Le pied « Sources » est replié tant que l'action d'ajout n'a pas été invoquée.
    const pied = () => wrapper.get('[data-test="feed-sources"]').element as HTMLDetailsElement;
    expect(pied().open).toBe(false);

    await wrapper.get('header.widget-header button.widget-header__add').trigger('click');

    // Le « + » ouvre la section « Sources » qui contient le formulaire d'ajout.
    expect(pied().open).toBe(true);
  });
});

// -----------------------------------------------------------------------------
// Bouton « Envoyer à l'assistant » de l'entrée de flux (sendToAssistant.sdd,
// tâche 0.2.0 « boutons flux et artefact », Handles « flux ») : l'entrée joint
// une pièce `flux` (titre ; lien de l'entrée ; titre, source, date et résumé en
// texte) au registre `ide-attachments` injecté puis ouvre l'assistant — et
// n'envoie rien (Must not « envoyer un message »), ne marque pas l'entrée
// lue (Must not « marquer une entrée de flux comme lue ») et n'émet aucune
// requête supplémentaire (Must not « ajouter une requête autre que le corps
// d'une mémoire »). Sans registre (tableau sans widget chat), le bouton n'est
// pas rendu (Exposes « null sans registre »).
describe('sendToAssistant — bouton flux (sendToAssistant.sdd)', () => {
  function mountWithRegistry(registry: AttachmentsRegistry, open: () => void) {
    return mount(FeedWidget, {
      props: { config: {}, project: 'demo' },
      global: { provide: { 'ide-attachments': registry, 'open-assistant': open } },
    });
  }

  it("Scenario: tableau avec chat — envoyer une entrée de flux joint la pièce `flux` dans la saisie ; rien n'est envoyé", async () => {
    mocks.listEntries.mockResolvedValue([
      entry({
        id: 1,
        title: 'Release v1.2.0',
        link: 'https://example.org/releases/v1.2.0',
        source_label: 'Releases',
        published_at: '2026-12-29T08:00:00Z',
        summary: 'Corrections et améliorations',
      }),
    ]);
    mocks.listSources.mockResolvedValue([]);

    const registry = createAttachments();
    const takeSpy = vi.spyOn(registry, 'takeMessage');
    const open = vi.fn();
    const wrapper = mountWithRegistry(registry, open);
    await flushPromises();

    // Bouton natif, nom accessible « Envoyer à l'assistant » (sendToAssistant.sdd, Must).
    const bouton = wrapper.get('[data-test="feed-send"]');
    expect(bouton.element.tagName).toBe('BUTTON');
    expect(bouton.text()).toBe("Envoyer à l'assistant");

    await bouton.trigger('click');

    // Une pièce `flux` attend dans la saisie : titre, lien de l'entrée, puis
    // titre, source, date et résumé EN TEXTE (jamais de markup : le texte part
    // tel quel, sendToAssistant.sdd Must).
    expect(registry.pending.value).toHaveLength(1);
    expect(registry.pending.value[0]).toMatchObject({
      kind: 'flux',
      label: 'Release v1.2.0',
      source: 'https://example.org/releases/v1.2.0',
    });
    const texte = registry.pending.value[0]!.text;
    expect(texte).toContain('Release v1.2.0');
    expect(texte).toContain('Releases');
    expect(texte).toContain('2026-12-29T08:00:00Z');
    expect(texte).toContain('Corrections et améliorations');
    // L'assistant est ouvert…
    expect(open).toHaveBeenCalledTimes(1);
    // …rien n'est envoyé : la composition (chemin de l'envoi) n'est jamais
    // appelée (sendToAssistant.sdd, Must not « envoyer un message »).
    expect(takeSpy).not.toHaveBeenCalled();
    // L'entrée n'est pas marquée lue (sendToAssistant.sdd, Must not « marquer
    // une entrée de flux comme lue ») : aucune écriture d'état.
    expect(mocks.setEntryState).not.toHaveBeenCalled();
  });

  it("joindre n'émet aucune requête supplémentaire (les cinq fonctions du client inchangées)", async () => {
    // Must not « ajouter une requête autre que le corps d'une mémoire » : le
    // clic ne rappelle aucune des fonctions d'`Exposes` de `feedsClient.ts`
    // au-delà des lectures initiales du montage.
    mocks.listEntries.mockResolvedValue([entry({ id: 1, summary: null, link: null })]);
    mocks.listSources.mockResolvedValue([]);

    const registry = createAttachments();
    const wrapper = mountWithRegistry(registry, vi.fn());
    await flushPromises();
    const apresMontage = {
      listSources: mocks.listSources.mock.calls.length,
      listEntries: mocks.listEntries.mock.calls.length,
      addSource: mocks.addSource.mock.calls.length,
      removeSource: mocks.removeSource.mock.calls.length,
      setEntryState: mocks.setEntryState.mock.calls.length,
    };

    await wrapper.get('[data-test="feed-send"]').trigger('click');

    expect(mocks.listSources.mock.calls.length).toBe(apresMontage.listSources);
    expect(mocks.listEntries.mock.calls.length).toBe(apresMontage.listEntries);
    expect(mocks.addSource.mock.calls.length).toBe(apresMontage.addSource);
    expect(mocks.removeSource.mock.calls.length).toBe(apresMontage.removeSource);
    expect(mocks.setEntryState.mock.calls.length).toBe(apresMontage.setEntryState);
  });

  it("entrée sans lien ni résumé : la pièce porte le titre et la source présente, en texte", async () => {
    mocks.listEntries.mockResolvedValue([
      entry({ id: 2, title: 'Sans lien', link: null, source_label: 'Issues', summary: null, content: null }),
    ]);
    mocks.listSources.mockResolvedValue([]);

    const registry = createAttachments();
    const wrapper = mountWithRegistry(registry, vi.fn());
    await flushPromises();

    await wrapper.get('[data-test="feed-send"]').trigger('click');

    expect(registry.pending.value).toHaveLength(1);
    expect(registry.pending.value[0]).toMatchObject({ kind: 'flux', label: 'Sans lien' });
    // Pas de lien : aucune origine (le champ `source` reste absent — Attachment).
    expect(registry.pending.value[0]!.source).toBeUndefined();
    expect(registry.pending.value[0]!.text).toContain('Sans lien');
  });

  it("sans chat à l'écran (aucun registre fourni) : aucun bouton « Envoyer à l'assistant »", async () => {
    mocks.listEntries.mockResolvedValue([entry({ id: 1 })]);
    mocks.listSources.mockResolvedValue([]);

    // Montage sans registre `ide-attachments` : le composable rend null, le
    // bouton n'est pas rendu (sendToAssistant.sdd, Exposes).
    const wrapper = mountWidget();
    await flushPromises();
    expect(wrapper.find('[data-test="feed-send"]').exists()).toBe(false);
  });
});