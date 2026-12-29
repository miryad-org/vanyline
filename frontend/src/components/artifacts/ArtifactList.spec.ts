import { mount } from '@vue/test-utils';
import { createMemoryHistory, createRouter, type Router } from 'vue-router';
import { afterEach, describe, expect, it, vi } from 'vitest';
import ArtifactList from './ArtifactList.vue';
import { routes } from '../../router';

// Scenarios de ArtifactView.sdd (liste) : « parcourir et ouvrir » — la liste par groupes
// (groupes nommés en ordre alphabétique, artefacts du plus récent au plus ancien), le
// choix d'un artefact ouvre sa page (route `artifact`). Les données passent par la route
// projet `GET /api/projects/{projectName}/artifacts` (app/src/api/artifacts.sdd : forme
// `[{ id, group, title, format, updated_at }]`, jamais de `html`) ; le `fetch` global est mocké
// comme dans ArtifactView.spec.ts / WorkflowsWidget.spec.ts. Handles verrouillés ici aussi :
// aucun `html` affiché, état vide (« demandez à l'assistant une maquette »), erreur
// avec Réessayer.

type Responder = (method: string, url: string, init?: RequestInit) => Response | undefined;

function setupFetch(respond: Responder) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
    const method = (init?.method ?? 'GET').toUpperCase();
    const url = typeof input === 'string' ? input : String(input);
    const res = respond(method, url, init);
    if (res !== undefined) return res;
    // Fallback SPA de l'app : une URL erronée rend une page HTML en 200 et ne peut
    // donc pas passer inaperçue (comme dans ArtifactView.spec.ts).
    return new Response('<!doctype html><html></html>', {
      status: 200,
      headers: { 'Content-Type': 'text/html' },
    });
  });
}

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

const settle = async (rounds = 6): Promise<void> => {
  for (let i = 0; i < rounds; i += 1) await new Promise((resolve) => setTimeout(resolve, 0));
};

/** Artefact rendu par `GET /api/projects/{p}/artifacts` (app/src/api/artifacts.sdd —
 *  forme `[{ id, group, title, format, updated_at }]`, le `html` n'est jamais dans la
 *  réponse). */
function row(
  fields: Partial<{
    id: number;
    group: string;
    title: string;
    format: 'html' | 'svg';
    updated_at: string;
  }> = {},
) {
  const id = fields.id ?? 1;
  return {
    id,
    group: fields.group ?? 'maquettes',
    title: fields.title ?? `Artefact ${id}`,
    format: fields.format ?? ('html' as const),
    updated_at: fields.updated_at ?? '2026-12-11T00:00:00Z',
  };
}

function createTestRouter(): Router {
  return createRouter({ history: createMemoryHistory(), routes });
}

function mountList(projectName = 'foo') {
  const router = createTestRouter();
  const wrapper = mount(ArtifactList, {
    props: { projectName },
    global: { plugins: [router] },
  });
  return { wrapper, router };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('ArtifactList', () => {
  it('Scenario: parcourir et ouvrir', async () => {
    // Deux groupes, volontairement désordonnés : « plans » d'abord ; dans « maquettes »,
    // le plus récent (id 5) avant l'ancien (id 7).
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects/foo/artifacts') {
        return json([
          row({ id: 9, group: 'plans', title: 'Plan depot' }),
          row({ id: 7, group: 'maquettes', title: 'Maquette accueil', updated_at: '2026-12-11T00:00:00Z' }),
          row({ id: 5, group: 'maquettes', title: 'Maquette profil', updated_at: '2026-12-13T00:00:00Z' }),
        ]);
      }
      return undefined;
    });

    const { wrapper, router } = mountList('foo');
    await settle();

    // Les groupes sont nommés, en ordre alphabétique.
    const groupes = wrapper.findAll('[data-test="artifact-group"] h2');
    expect(groupes.map((h) => h.text())).toEqual(['maquettes', 'plans']);
    // Les artefacts, du plus récent au plus ancien.
    const items = wrapper.findAll('[data-test="artifact-item"]');
    expect(items.map((b) => b.text())).toEqual(['Maquette profil', 'Maquette accueil', 'Plan depot']);

    // Un artefact choisi : sa page s'ouvre (route `artifact`, params projectName
    // et artifactId — router.sdd).
    await items[0]!.trigger('click');
    await settle();
    expect(router.currentRoute.value.name).toBe('artifact');
    expect(router.currentRoute.value.path).toBe('/p/foo/a/5');
    // Les params d'une route sont des chaînes (la conversion entière est celle du
    // `props` de la route — router.spec.ts).
    expect(router.currentRoute.value.params).toMatchObject({ projectName: 'foo', artifactId: '5' });
  });

  // Lot IDE-C (ide.sdd 0.1.1, Scenario `ouvrir une ressource dans un onglet`) :
  // dans l'IDE, le choix d'un artefact l'ouvre dans un onglet via l'ouvreur
  // injecté `ide-open` — la navigation vers la route `artifact` n'a pas lieu.
  // Hors de l'IDE (pas d'ouvreur injecté), le comportement est inchangé : le
  // test « parcourir et ouvrir » ci-dessus le verrouille.
  it('dans l\'IDE : le choix d\'un artefact appelle l\'ouvreur injecté ide-open, sans naviguer', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects/foo/artifacts') {
        return json([row({ id: 5, title: 'Maquette profil' })]);
      }
      return undefined;
    });

    const ideOpen = vi.fn();
    const router = createTestRouter();
    const wrapper = mount(ArtifactList, {
      props: { projectName: 'foo' },
      global: { plugins: [router], provide: { 'ide-open': ideOpen } },
    });
    await settle();

    await wrapper.get('[data-test="artifact-item"]').trigger('click');
    await settle();

    expect(ideOpen).toHaveBeenCalledTimes(1);
    expect(ideOpen).toHaveBeenCalledWith('artifact', '5', 'Maquette profil');
    // Aucune navigation : la route courante n'est pas la page de l'artefact.
    expect(router.currentRoute.value.name).not.toBe('artifact');
  });

  it('signale un dessin par un badge « SVG » (format svg de la liste)', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects/foo/artifacts') {
        return json([
          row({ id: 7, title: 'Maquette accueil', updated_at: '2026-12-11T00:00:00Z' }),
          row({ id: 5, title: 'Dessin', format: 'svg', updated_at: '2026-12-13T00:00:00Z' }),
        ]);
      }
      return undefined;
    });

    const { wrapper } = mountList('foo');
    await settle();

    const items = wrapper.findAll('[data-test="artifact-item"]');
    // Du plus récent au plus ancien : « Dessin » (svg) d'abord.
    expect(items[0]!.text()).toContain('Dessin');
    expect(items[1]!.text()).toContain('Maquette accueil');
    // Le dessin est signalé par le badge « SVG »…
    const badge = items[0]!.find('[data-test="artifact-badge-svg"]');
    expect(badge.exists()).toBe(true);
    expect(badge.text()).toBe('SVG');
    // …et un artefact html ne l'est pas.
    expect(items[1]!.find('[data-test="artifact-badge-svg"]').exists()).toBe(false);
  });

  it('la liste est demandée sur la route du projet, jamais celle d\'un autre projet', async () => {
    // Seule la route du projet monté reçoit une réponse ; toute autre URL tombait
    // dans le fallback SPA HTML et échouerait la lecture.
    const spy = setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects/mon-projet/artifacts') {
        return json([row({ id: 7, title: 'Maquette accueil' })]);
      }
      return undefined;
    });

    const { wrapper } = mountList('mon-projet');
    await settle();

    expect(wrapper.findAll('[data-test="artifact-item"]')).toHaveLength(1);
    // L'URL appelée contient le nom du projet.
    const urls = spy.mock.calls.map(([url]) => String(url));
    expect(urls).toContain('/api/projects/mon-projet/artifacts');
    // Aucun appel vers la liste d'un autre projet (ni ressource générique, ni autre nom).
    expect(urls.filter((u) => u.includes('/api/projects/')).every((u) => u === '/api/projects/mon-projet/artifacts')).toBe(true);
    expect(urls.some((u) => u.includes('/api/v1/artifacts'))).toBe(false);
  });

  it("Handle: la liste n'affiche aucun html", async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects/foo/artifacts') {
        // Défensif : même un champ `html` qui fuiterait dans la réponse n'est jamais
        // rendu (Handles de ArtifactView.sdd — la route ne le sert d'ailleurs pas).
        return json([{ ...row({ id: 7, title: 'Maquette accueil' }), html: '<p>html-cache-7</p>' }]);
      }
      return undefined;
    });

    const { wrapper } = mountList();
    await settle();

    expect(wrapper.findAll('[data-test="artifact-item"]')).toHaveLength(1);
    // Le `html` n'apparaît nulle part (Handles de ArtifactView.sdd) : jamais en texte,
    // jamais dans un cadre.
    expect(wrapper.text()).not.toContain('html-cache-7');
    expect(wrapper.html()).not.toContain('html-cache-7');
    expect(wrapper.find('iframe').exists()).toBe(false);
  });

  it("Handle: état vide — « demandez à l'assistant une maquette »", async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects/foo/artifacts') return json([]);
      return undefined;
    });

    const { wrapper } = mountList();
    await settle();

    expect(wrapper.get('[data-test="artifact-list-empty"]').text()).toContain(
      "demandez à l'assistant une maquette",
    );
    expect(wrapper.findAll('[data-test="artifact-item"]')).toHaveLength(0);
  });

  it('Handle: état erreur avec Réessayer — la nouvelle lecture rend la liste', async () => {
    let enPanne = true;
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects/foo/artifacts') {
        if (enPanne) return json({ error: 'panne' }, 500);
        return json([row({ id: 7, title: 'Maquette' })]);
      }
      return undefined;
    });

    const { wrapper } = mountList();
    await settle();

    const erreur = wrapper.get('[data-test="artifact-list-error"]');
    expect(erreur.text()).toContain('panne');
    expect(wrapper.findAll('[data-test="artifact-item"]')).toHaveLength(0);

    enPanne = false;
    await wrapper.get('[data-test="btn-retry"]').trigger('click');
    await settle();

    expect(wrapper.findAll('[data-test="artifact-item"]')).toHaveLength(1);
    expect(wrapper.text()).toContain('Maquette');
  });

  it("l'état de chargement pendant la première lecture", () => {
    // Une requête qui ne se résout jamais : la liste reste à l'état de chargement.
    vi.spyOn(globalThis, 'fetch').mockImplementation(() => new Promise<Response>(() => {}));

    const { wrapper } = mountList();
    expect(wrapper.find('[data-test="artifact-list-loading"]').exists()).toBe(true);
    expect(wrapper.find('[data-test="artifact-item"]').exists()).toBe(false);
  });
});