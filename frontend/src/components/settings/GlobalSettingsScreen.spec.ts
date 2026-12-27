import { afterEach, describe, expect, it, vi } from 'vitest';
import { mount } from '@vue/test-utils';
import GlobalSettingsScreen from './GlobalSettingsScreen.vue';

// Scenarios de GlobalSettingsScreen.sdd (réglage `default_profile`). Le mock imite
// le VRAI serveur (miryad-core 0.5.0) : listes paginées
// {items, page, per_page, total_items, total_pages}, et toute route inconnue rend
// une page HTML en 200 (fallback SPA de l'app).

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

/** Page miryad-core (`query::PagedResult`). */
function paged(items: unknown[]): unknown {
  return { items, page: 1, per_page: 100, total_items: items.length, total_pages: 1 };
}

function mockServer(routes: Record<string, () => Response>) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
    const method = (init?.method ?? 'GET').toUpperCase();
    const url = typeof input === 'string' ? input : String(input);
    const route = routes[`${method} ${url.split('?')[0]}`];
    if (route) return route();
    // Route inconnue : page HTML en 200 (fallback SPA de l'app).
    return new Response('<!doctype html><html></html>', {
      status: 200,
      headers: { 'Content-Type': 'text/html' },
    });
  });
}

async function flush() {
  for (let i = 0; i < 8; i++) await new Promise((r) => setTimeout(r, 0));
}

const QWEN = { id: 1, name: 'qwen', profile: { name: 'qwen' }, created_at: '2026-12-01T00:00:00Z' };
const LENT = { id: 2, name: 'lent', profile: { name: 'lent' }, created_at: '2026-12-01T00:00:00Z' };

describe('GlobalSettingsScreen — default_profile', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('enregistrer le profil par défaut : POST /api/v1/app-settings avec la clé default_profile et la valeur { profile }', async () => {
    const spy = mockServer({
      'GET /api/v1/lymaille_profiles': () => json(paged([QWEN, LENT])),
      'GET /api/v1/app-settings': () => json(paged([])),
      'POST /api/v1/app-settings': () =>
        json({ id: 8, key: 'default_profile', value: { profile: 'qwen' } }, 201),
    });
    const wrapper = mount(GlobalSettingsScreen);
    await flush();

    // Réglage absent : le profil effectif est `default` (nom attendu par l'app),
    // l'écran l'indique.
    expect(wrapper.text()).toContain('default');

    await wrapper.get('select[aria-label="Profil par défaut"]').setValue('qwen');
    await wrapper.get('button').trigger('click');
    await flush();

    const post = spy.mock.calls.find(
      ([u, i]) => u === '/api/v1/app-settings' && i?.method === 'POST',
    );
    expect(post).toBeDefined();
    expect(JSON.parse(String(post![1]?.body))).toEqual({
      key: 'default_profile',
      value: { profile: 'qwen' },
    });
  });

  it('mise à jour : PUT /api/v1/app-settings/{id} quand le réglage existe', async () => {
    const spy = mockServer({
      'GET /api/v1/lymaille_profiles': () => json(paged([QWEN, LENT])),
      'GET /api/v1/app-settings': () =>
        json(paged([{ id: 7, key: 'default_profile', value: { profile: 'qwen' } }])),
      'PUT /api/v1/app-settings/7': () =>
        json({ id: 7, key: 'default_profile', value: { profile: 'lent' } }),
    });
    const wrapper = mount(GlobalSettingsScreen);
    await flush();

    // Le réglage existant est préchargé.
    const select = wrapper.get('select[aria-label="Profil par défaut"]');
    expect((select.element as HTMLSelectElement).value).toBe('qwen');

    await select.setValue('lent');
    await wrapper.get('button').trigger('click');
    await flush();

    const put = spy.mock.calls.find(
      ([u, i]) => u === '/api/v1/app-settings/7' && i?.method === 'PUT',
    );
    expect(put).toBeDefined();
    expect(JSON.parse(String(put![1]?.body))).toEqual({
      key: 'default_profile',
      value: { profile: 'lent' },
    });
  });

  it('aucun profil : message d\'orientation vers Fournisseurs puis Profils', async () => {
    mockServer({
      'GET /api/v1/lymaille_profiles': () => json(paged([])),
    });
    const wrapper = mount(GlobalSettingsScreen);
    await flush();

    const message = wrapper.get('[data-testid="no-profiles"]').text();
    expect(message.toLowerCase()).toContain('fournisseur');
    expect(message.toLowerCase()).toContain('profil');
    // Aucun sélecteur proposé sans profil.
    expect(wrapper.find('select').exists()).toBe(false);
  });
});

// --- Section « Recherche sémantique » (Scenario: état de la recherche sémantique,
// Scenario: choisir un modèle prévient du coût) — routes d'`app/src/embedding.sdd` :
// `GET`/`PUT /api/v1/admin/embedding`.

const ROUTE_EMBEDDING = '/api/v1/admin/embedding';

/** Intervalle de rafraîchissement du travail restant — celui de
 *  `GlobalSettingsScreen.vue` (le test avance d'un intervalle à la fois). */
const INTERVALLE = 5_000;

/** Corps `{provider, model, dimensions}` d'un réglage (forme de `embedding.sdd`). */
const REGLAGE = { provider: 'mono', model: 'modele-768', dimensions: 768 };

/** État rendu par `GET /api/v1/admin/embedding`, champs par défaut sains. */
function etat(champs: {
  extension?: boolean;
  setting?: { provider: string; model: string; dimensions: number } | null;
  error?: string | null;
  pending?: number;
} = {}): unknown {
  return {
    extension: champs.extension ?? true,
    setting: champs.setting ?? null,
    error: champs.error ?? null,
    pending: champs.pending ?? 0,
  };
}

/** Monte l'écran avec les routes données (profils présents : la section
 *  « Recherche sémantique » est testée hors du cas « aucun profil »). */
async function monterEcran(routes: Record<string, () => Response>) {
  mockServer({
    'GET /api/v1/lymaille_profiles': () => json(paged([QWEN])),
    ...routes,
  });
  const wrapper = mount(GlobalSettingsScreen);
  await flush();
  return wrapper;
}

describe('GlobalSettingsScreen — recherche sémantique (état)', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('extension absente : marche à suivre pour installer pgvector, formulaire désactivé', async () => {
    const wrapper = await monterEcran({
      [`GET ${ROUTE_EMBEDDING}`]: () =>
        json(etat({ extension: false, error: 'vector extension unavailable' })),
    });

    const section = wrapper.get('[data-testid="semantic-search"]');
    expect(section.text()).toContain('Recherche sémantique');
    // La marche à suivre pour installer `pgvector` (le rôle de l'app n'en a pas le droit).
    expect(section.text()).toContain('pgvector');
    expect(section.text()).toContain('CREATE EXTENSION vector');

    // Le formulaire est désactivé : rien à saisir sans l'extension.
    const fournisseur = wrapper.get('input[aria-label="Fournisseur d\'embedding"]');
    expect(fournisseur.attributes('disabled')).toBeDefined();
    expect(wrapper.get('button[type="submit"]').attributes('disabled')).toBeDefined();
  });

  it('extension posée sans modèle : « aucun modèle »', async () => {
    const wrapper = await monterEcran({
      [`GET ${ROUTE_EMBEDDING}`]: () => json(etat()),
    });

    const section = wrapper.get('[data-testid="semantic-search"]');
    expect(section.text().toLowerCase()).toContain('aucun modèle');
    // Avec l'extension, le formulaire est utilisable.
    expect(
      wrapper.get('input[aria-label="Fournisseur d\'embedding"]').attributes('disabled'),
    ).toBeUndefined();
  });

  it('modèle en erreur : la raison rendue par le serveur', async () => {
    const raison = 'unknown embedding provider: mono';
    const wrapper = await monterEcran({
      [`GET ${ROUTE_EMBEDDING}`]: () =>
        json(etat({ setting: REGLAGE, error: raison })),
    });

    const section = wrapper.get('[data-testid="semantic-search"]');
    expect(section.get('[data-testid="semantic-error"]').text()).toBe(raison);
    // Le modèle déclaré reste visible (il est en erreur, pas absent).
    expect(section.text()).toContain('mono');
  });

  it('vectorisation en cours : éléments restants rafraîchis jusqu\'à zéro', async () => {
    vi.useFakeTimers();
    try {
      // Chaque lecture rend le compteur courant PUIS le fait descendre : 3, 2, 1, 0.
      let restants = 3;
      const spy = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown) => {
        const url = typeof input === 'string' ? input : String(input);
        if (url === '/api/v1/lymaille_profiles') return json(paged([QWEN]));
        if (url === ROUTE_EMBEDDING) {
          const rendu = etat({ setting: REGLAGE, pending: restants });
          restants = Math.max(0, restants - 1);
          return json(rendu);
        }
        return new Response('<!doctype html><html></html>', {
          status: 200,
          headers: { 'Content-Type': 'text/html' },
        });
      });

      const wrapper = mount(GlobalSettingsScreen);
      for (let i = 0; i < 10; i++) await vi.advanceTimersByTimeAsync(0);
      expect(wrapper.get('[data-testid="semantic-pending"]').text()).toContain('3');

      // Rafraîchi à chaque intervalle, jusqu'à zéro.
      for (const attendu of [2, 1]) {
        await vi.advanceTimersByTimeAsync(INTERVALLE);
        for (let i = 0; i < 10; i++) await vi.advanceTimersByTimeAsync(0);
        expect(wrapper.get('[data-testid="semantic-pending"]').text()).toContain(String(attendu));
      }
      await vi.advanceTimersByTimeAsync(INTERVALLE);
      for (let i = 0; i < 10; i++) await vi.advanceTimersByTimeAsync(0);
      expect(wrapper.find('[data-testid="semantic-pending"]').exists()).toBe(false);

      // Plus rien à vectoriser : plus de lecture périodique.
      const apres = spy.mock.calls.length;
      await vi.advanceTimersByTimeAsync(INTERVALLE * 4);
      expect(spy.mock.calls.length).toBe(apres);
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('GlobalSettingsScreen — recherche sémantique (enregistrement)', () => {
  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it('choisir un modèle prévient du coût : refuser n\'envoie rien', async () => {
    const confirmations: string[] = [];
    vi.stubGlobal('confirm', vi.fn((message: string) => {
      confirmations.push(message);
      return false;
    }));
    const spy = mockServer({
      'GET /api/v1/lymaille_profiles': () => json(paged([QWEN])),
      [`GET ${ROUTE_EMBEDDING}`]: () => json(etat()),
      [`PUT ${ROUTE_EMBEDDING}`]: () => json({}, 204),
    });

    const wrapper = mount(GlobalSettingsScreen);
    await flush();
    await wrapper.get('input[aria-label="Fournisseur d\'embedding"]').setValue('mono');
    await wrapper.get('input[aria-label="Modèle d\'embedding"]').setValue('modele-768');
    await wrapper.get('input[aria-label="Dimension des vecteurs"]').setValue('768');
    // jsdom ne soumet pas un formulaire sur le clic d'un bouton `submit` : le
    // déclenchement se fait sur le formulaire (le bouton reste vérifié ailleurs).
    await wrapper.get('form').trigger('submit');
    await flush();

    // La confirmation dit que tout sera revectorisé, que cela peut être long et que
    // la recherche sera incomplète entre-temps.
    expect(confirmations).toHaveLength(1);
    expect(confirmations[0]).toContain('revectoris');
    expect(confirmations[0]).toContain('long');
    expect(confirmations[0]).toContain('incomplète');
    // Refuser n'envoie rien.
    expect(
      spy.mock.calls.filter(([u, i]) => u === ROUTE_EMBEDDING && i?.method === 'PUT'),
    ).toHaveLength(0);
  });

  it('accepter envoie PUT /api/v1/admin/embedding ; un refus du serveur est affiché tel quel', async () => {
    vi.stubGlobal('confirm', vi.fn(() => true));
    const spy = mockServer({
      'GET /api/v1/lymaille_profiles': () => json(paged([QWEN])),
      [`GET ${ROUTE_EMBEDDING}`]: () => json(etat()),
      [`PUT ${ROUTE_EMBEDDING}`]: () =>
        new Response('VNL-EMB-003: the embedding model returned vectors of dimension 384', {
          status: 422,
          headers: { 'Content-Type': 'text/plain' },
        }),
    });
    const wrapper = mount(GlobalSettingsScreen);
    await flush();
    await wrapper.get('input[aria-label="Fournisseur d\'embedding"]').setValue('mono');
    await wrapper.get('input[aria-label="Modèle d\'embedding"]').setValue('modele-768');
    await wrapper.get('input[aria-label="Dimension des vecteurs"]').setValue('768');
    // jsdom ne soumet pas un formulaire sur le clic d'un bouton `submit` : le
    // déclenchement se fait sur le formulaire (le bouton reste vérifié ailleurs).
    await wrapper.get('form').trigger('submit');
    await flush();

    const put = spy.mock.calls.find(
      ([u, i]) => u === ROUTE_EMBEDDING && i?.method === 'PUT',
    );
    expect(put).toBeDefined();
    expect(JSON.parse(String(put![1]?.body))).toEqual(REGLAGE);
    // Le refus du serveur est affiché tel quel (corps brut, marqueur compris).
    expect(wrapper.get('[data-testid="semantic-save-error"]').text())
      .toBe('VNL-EMB-003: the embedding model returned vectors of dimension 384');
  });
});

// Scenario: un profil choisi et non enregistré se déclare
describe('GlobalSettingsScreen — saisie non enregistrée', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('déclare le choix non enregistré et le retire à l’enregistrement', async () => {
    let enregistre: string | null = null;
    mockServer({
      'GET /api/v1/lymaille_profiles': () => json(paged([QWEN, LENT])),
      'GET /api/v1/app-settings': () =>
        json(paged(enregistre === null ? [] : [{ id: 8, key: 'default_profile', value: { profile: enregistre } }])),
      'POST /api/v1/app-settings': () => {
        enregistre = 'qwen';
        return json({ id: 8, key: 'default_profile', value: { profile: 'qwen' } }, 201);
      },
    });
    let declarants = 0;
    const declarer = () => {
      declarants += 1;
      return () => {
        declarants -= 1;
      };
    };
    const wrapper = mount(GlobalSettingsScreen, {
      global: { provide: { 'vanyline.unsavedInput': declarer } },
    });
    await flush();
    expect(declarants).toBe(0);

    await wrapper.get('select[aria-label="Profil par défaut"]').setValue('qwen');
    expect(declarants).toBe(1);

    await wrapper.get('button').trigger('click');
    await flush();
    expect(wrapper.text()).toContain('Enregistré.');
    expect(declarants).toBe(0);

    await wrapper.get('select[aria-label="Profil par défaut"]').setValue('lent');
    expect(declarants).toBe(1);
    // Retour au profil enregistré : plus rien à protéger.
    await wrapper.get('select[aria-label="Profil par défaut"]').setValue('qwen');
    expect(declarants).toBe(0);
    await wrapper.get('select[aria-label="Profil par défaut"]').setValue('lent');
    wrapper.unmount();
    expect(declarants).toBe(0);
  });
});
