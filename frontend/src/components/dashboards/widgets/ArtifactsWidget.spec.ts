import { flushPromises, mount } from '@vue/test-utils';
import { createMemoryHistory, createRouter } from 'vue-router';
import { afterEach, describe, expect, it, vi } from 'vitest';
import ArtifactsWidget from './ArtifactsWidget.vue';
import ArtifactList from '../../artifacts/ArtifactList.vue';

// Contrat : ArtifactView.sdd `Exposes` — « ArtifactsWidget — `config` `{}` :
// `ArtifactList` du projet de l'écran ». Pas de Scenario propre au widget dans la spec :
// le flux est celui du Scenario « parcourir et ouvrir » (ArtifactList.spec.ts) ; le
// montage est verrouillé ici (le composant de la liste et le projet qu'il reçoit). Le
// `fetch` global est mocké comme dans DashboardsWidget.spec.ts.

function setupFetch() {
  // Route projet de la liste (app/src/api/artifacts.sdd) : corps `[]` (forme
  // `[{ id, group, title, updated_at }]`).
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async () =>
    new Response(JSON.stringify([]), {
      status: 200,
      headers: { 'Content-Type': 'application/json' },
    }),
  );
}

afterEach(() => {
  vi.restoreAllMocks();
});

/** Routeur de test : une fourre-tout évite l'avertissement de navigation initiale. */
function createTestRouter() {
  return createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:pathMatch(.*)*', component: { template: '<div/>' } }],
  });
}

describe('ArtifactsWidget', () => {
  it("le widget monte ArtifactList du projet de l'écran", () => {
    setupFetch();
    const router = createTestRouter();
    const wrapper = mount(ArtifactsWidget, {
      props: { config: {}, project: 'demo' },
      global: { plugins: [router] },
    });

    const list = wrapper.findComponent(ArtifactList);
    expect(list.exists()).toBe(true);
    expect(list.props('projectName')).toBe('demo');
  });

  it('sans projet, le widget le dit et ne monte pas la liste', () => {
    setupFetch();
    const router = createTestRouter();
    const wrapper = mount(ArtifactsWidget, {
      props: { config: {} },
      global: { plugins: [router] },
    });

    // Le registre exige un projet (`needs.project`, widgetRegistry.sdd) ; monté hors
    // contexte projet, le widget l'annonce et ne rend aucune liste.
    expect(wrapper.findComponent(ArtifactList).exists()).toBe(false);
    expect(wrapper.get('[role="alert"]').text()).toContain('exige un projet');
  });

  // Retours UI 2026-12-24, lot G : même en-tête « Artefacts » avec WidgetHeader.vue ;
  // le widget n'a pas d'action d'ajout ; le vide tient en UNE ligne discrète.
  it('en-tête « Artefacts » (WidgetHeader, sans « + »), vide en UNE ligne discrète', async () => {
    setupFetch(); // corps `[]` : la liste est vide.
    const router = createTestRouter();
    const wrapper = mount(ArtifactsWidget, {
      props: { config: {}, project: 'demo' },
      global: { plugins: [router] },
    });
    await flushPromises();

    // En-tête du bloc (WidgetHeader) : titre en h2 ; pas d'action d'ajout.
    const header = wrapper.get('header.widget-header');
    expect(header.get('h2').text()).toBe('Artefacts');
    expect(header.find('button.widget-header__add').exists()).toBe(false);

    // Le vide tient en UNE ligne discrète, sans grand cadre : un texte muet.
    const vide = wrapper.get('[data-test="artifact-list-empty"]');
    expect(vide.text()).toContain('Aucun artefact');
    expect(vide.element.tagName).toBe('P');
  });
});