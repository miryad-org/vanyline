import { afterEach, describe, expect, it, vi } from 'vitest';
import { mount, type DOMWrapper, type VueWrapper } from '@vue/test-utils';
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
// Scenario: choisir un modèle prévient du coût, Scenario: les modèles viennent du
// fournisseur choisi) — routes d'`app/src/embedding.sdd` : `GET`/`PUT
// /api/v1/admin/embedding`, et les fournisseurs/sonde de `lymaille_providers`
// (`api/resourceClient.sdd` : `list`, `probeProviderModels`).

const ROUTE_EMBEDDING = '/api/v1/admin/embedding';
const ROUTE_PROVIDERS = '/api/v1/lymaille_providers';

/** Corps d'une sonde de modèles (`POST /api/v1/probes/providers/{id}/models`). */
const sonde = (modeles: string[]): unknown => ({ models: modeles });

/** Intervalle de rafraîchissement du travail restant — celui de
 *  `GlobalSettingsScreen.vue` (le test avance d'un intervalle à la fois). */
const INTERVALLE = 5_000;

/** Réglage relu dans l'état : `{provider, model, dimensions}` — la dimension est
 *  mesurée par le serveur, jamais saisie. */
const REGLAGE = { provider: 'mono', model: 'modele-768', dimensions: 768 };

/** Deux fournisseurs déclarés (`lymaille_providers`) ; le second voit sa sonde échouer. */
const MONO = { id: 11, name: 'mono' };
const AUTRE = { id: 12, name: 'autre' };
const FOURNISSEURS = [MONO, AUTRE];

/** Contrôle rendu par `wrapper.get()` (`vue-test-utils` retire `exists`). */
type Controle = Omit<DOMWrapper<Element>, 'exists'>;

/** Valeurs des options d'un `<select>`, sans l'option vide de repli. */
function options(select: Controle): string[] {
  return select
    .findAll('option')
    .map((option) => (option.element as HTMLOptionElement).value)
    .filter((value) => value !== '');
}

/** Valeur courante d'un `<select>`. */
function valeur(select: Controle): string {
  return (select.element as HTMLSelectElement).value;
}

/** L'élément est un `<input type="text">` (le modèle se saisit au clavier). */
function estTexteLibre(wrapper: VueWrapper, libelle: string): boolean {
  return (wrapper.get(`input[aria-label="${libelle}"]`).element as HTMLInputElement).type === 'text';
}

/** État rendu par `GET /api/v1/admin/embedding`, champs par défaut sains. */
function etat(champs: {
  extension?: boolean;
  setting?: {
    provider: string;
    model: string;
    dimensions: number;
    query_prefix?: string;
    passage_prefix?: string;
  } | null;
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

/** Corps de refus brut d'un fournisseur injoignable. */
function refus(texte: string, statut = 422): Response {
  return new Response(texte, { status: statut, headers: { 'Content-Type': 'text/plain' } });
}

/** Monte l'écran avec les routes données (profils et fournisseurs présents : la
 *  section « Recherche sémantique » est testée hors du cas « aucun profil »). */
async function monterEcran(routes: Record<string, () => Response>, fournisseurs = FOURNISSEURS) {
  mockServer({
    'GET /api/v1/lymaille_profiles': () => json(paged([QWEN])),
    'GET /api/v1/app-settings': () => json(paged([])),
    [`GET ${ROUTE_PROVIDERS}`]: () => json(paged(fournisseurs)),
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
    expect(
      wrapper.get(`select[aria-label="Fournisseur d'embedding"]`).attributes('disabled'),
    ).toBeDefined();
    expect(
      wrapper.get(`input[aria-label="Modèle d'embedding"]`).attributes('disabled'),
    ).toBeDefined();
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
      wrapper.get(`select[aria-label="Fournisseur d'embedding"]`).attributes('disabled'),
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
        if (url === ROUTE_PROVIDERS) return json(paged(FOURNISSEURS));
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

// Scenario: les modèles viennent du fournisseur choisi (+ Must « le fournisseur et
// le modèle se CHOISISSENT dans des listes », « aucune saisie de dimension »,
// « le réglage enregistré est présélectionné », « style de contrôle partagé »).
describe('GlobalSettingsScreen — recherche sémantique (fournisseur et modèle choisis)', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('les modèles viennent du fournisseur choisi ; une sonde en échec rend le modèle saisissable', async () => {
    const raison = 'MRD-LYMAILLE-011: provider not reachable';
    const spy = mockServer({
      'GET /api/v1/lymaille_profiles': () => json(paged([QWEN])),
      [`GET ${ROUTE_PROVIDERS}`]: () => json(paged(FOURNISSEURS)),
      [`GET ${ROUTE_EMBEDDING}`]: () => json(etat()),
      'POST /api/v1/probes/providers/11/models': () => json(sonde(['modele-768', 'modele-1536'])),
      'POST /api/v1/probes/providers/12/models': () => refus(raison),
    });
    const wrapper = mount(GlobalSettingsScreen);
    await flush();

    // Fournisseurs : les lignes de `lymaille_providers`, dans une liste.
    const fournisseur = wrapper.get(`select[aria-label="Fournisseur d'embedding"]`);
    expect(options(fournisseur)).toEqual(['mono', 'autre']);
    // Chargés au choix du fournisseur, sans bouton.
    expect(wrapper.find('[data-testid="list-models"]').exists()).toBe(false);

    await fournisseur.setValue('mono');
    await flush();
    expect(
      spy.mock.calls.find(
        ([u, i]) => u === '/api/v1/probes/providers/11/models' && i?.method === 'POST',
      ),
    ).toBeDefined();
    // La liste des modèles est celle du fournisseur choisi.
    expect(options(wrapper.get(`select[aria-label="Modèle d'embedding"]`)))
      .toEqual(['modele-768', 'modele-1536']);

    await fournisseur.setValue('autre');
    await flush();
    expect(
      spy.mock.calls.find(([u]) => u === '/api/v1/probes/providers/12/models'),
    ).toBeDefined();
    // Le refus est affiché et le modèle se saisit au clavier.
    expect(wrapper.get('[data-testid="semantic-model-fallback"]').text()).toContain(raison);
    expect(estTexteLibre(wrapper, `Modèle d'embedding`)).toBe(true);
  });

  it('sonde vide : le modèle se saisit au clavier et le pourquoi est dit', async () => {
    const wrapper = await monterEcran({
      [`GET ${ROUTE_EMBEDDING}`]: () => json(etat()),
      'POST /api/v1/probes/providers/11/models': () => json(sonde([])),
    });
    await wrapper.get(`select[aria-label="Fournisseur d'embedding"]`).setValue('mono');
    await flush();

    expect(wrapper.find(`select[aria-label="Modèle d'embedding"]`).exists()).toBe(false);
    expect(estTexteLibre(wrapper, `Modèle d'embedding`)).toBe(true);
    expect(wrapper.get('[data-testid="semantic-model-fallback"]').text().trim().length).toBeGreaterThan(0);
  });

  it('le réglage enregistré est présélectionné et la dimension mesurée est affichée', async () => {
    const wrapper = await monterEcran({
      [`GET ${ROUTE_EMBEDDING}`]: () => json(etat({ setting: REGLAGE })),
      // La sonde ne rend pas le modèle enregistré : il reste proposé pour ne pas
      // perdre la préselection.
      'POST /api/v1/probes/providers/11/models': () => json(sonde(['modele-1536'])),
    });

    expect(valeur(wrapper.get(`select[aria-label="Fournisseur d'embedding"]`))).toBe('mono');
    expect(valeur(wrapper.get(`select[aria-label="Modèle d'embedding"]`))).toBe('modele-768');
    // L'état relu affiche la dimension mesurée.
    expect(wrapper.get('[data-testid="semantic-model"]').text()).toContain('768');
  });

  it('aucun champ de dimension : tous les champs portent le contrôle partagé `field-input`', async () => {
    const wrapper = await monterEcran({
      [`GET ${ROUTE_EMBEDDING}`]: () => json(etat()),
    });

    // Aucune saisie de dimension.
    expect(wrapper.find('input[aria-label="Dimension des vecteurs"]').exists()).toBe(false);
    for (const controle of [
      wrapper.get(`select[aria-label="Profil par défaut"]`),
      wrapper.get(`select[aria-label="Fournisseur d'embedding"]`),
      wrapper.get(`input[aria-label="Modèle d'embedding"]`),
    ]) {
      expect(controle.classes()).toContain('field-input');
    }
  });
});

// Scenario: une sonde tardive ne remplace rien — deux sondes dont on contrôle
// l'ordre de réponse : la sonde d'un premier fournisseur est encore sans réponse
// quand l'administrateur choisit un second, qui répond ; la réponse de la
// première arrive ensuite, en succès ou en échec.
describe('GlobalSettingsScreen — recherche sémantique (sonde tardive)', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  /** Promesse contrôlée par le test : l'ordre de réponse des sondes est imposé. */
  function differe(): { reponse: Promise<Response>; resoudre: (r: Response) => void } {
    let resoudre!: (r: Response) => void;
    const reponse = new Promise<Response>((resolve) => {
      resoudre = resolve;
    });
    return { reponse, resoudre };
  }

  /** Monte l'écran avec deux sondes de modèles contrôlées par le test (une par
   *  fournisseur) ; `GET /api/v1/admin/embedding` rend un état sain sans réglage. */
  async function monterAvecSondesControlees() {
    const sondeMono = differe();
    const sondeAutre = differe();
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
      const method = (init?.method ?? 'GET').toUpperCase();
      const url = typeof input === 'string' ? input : String(input);
      const chemin = url.split('?')[0];
      if (chemin === '/api/v1/lymaille_profiles') return json(paged([QWEN]));
      if (chemin === '/api/v1/app-settings') return json(paged([]));
      if (chemin === ROUTE_PROVIDERS) return json(paged(FOURNISSEURS));
      if (chemin === ROUTE_EMBEDDING && method === 'GET') return json(etat());
      if (chemin === '/api/v1/probes/providers/11/models') return sondeMono.reponse;
      if (chemin === '/api/v1/probes/providers/12/models') return sondeAutre.reponse;
      return new Response('<!doctype html><html></html>', {
        status: 200,
        headers: { 'Content-Type': 'text/html' },
      });
    });
    const wrapper = mount(GlobalSettingsScreen);
    await flush();
    return { wrapper, sondeMono, sondeAutre };
  }

  it('tant que la sonde n\'a pas répondu : les modèles se chargent, on n\'affirme pas qu\'il n\'y en a aucun', async () => {
    const { wrapper } = await monterAvecSondesControlees();

    // Premier fournisseur choisi : sa sonde est encore sans réponse.
    await wrapper.get(`select[aria-label="Fournisseur d'embedding"]`).setValue('mono');
    await flush();

    // L'écran dit que les modèles se chargent…
    const chargement = wrapper.get('[data-testid="semantic-model-loading"]');
    expect(chargement.text().toLowerCase()).toContain('se chargent');
    // …et n'affirme pas qu'il n'y en a aucun.
    expect(wrapper.find('[data-testid="semantic-model-fallback"]').exists()).toBe(false);
    expect(wrapper.text().toLowerCase()).not.toContain('aucun modèle rendu');
  });

  it('réponse tardive en échec : la liste reste celle du second et aucun refus n\'est affiché', async () => {
    const raison = 'MRD-LYMAILLE-011: provider not reachable';
    const { wrapper, sondeMono, sondeAutre } = await monterAvecSondesControlees();

    // La sonde du premier fournisseur est encore sans réponse ; on choisit un
    // second, qui répond.
    await wrapper.get(`select[aria-label="Fournisseur d'embedding"]`).setValue('mono');
    await flush();
    await wrapper.get(`select[aria-label="Fournisseur d'embedding"]`).setValue('autre');
    await flush();
    sondeAutre.resoudre(json(sonde(['modele-du-second'])));
    await flush();
    expect(options(wrapper.get(`select[aria-label="Modèle d'embedding"]`))).toEqual(['modele-du-second']);

    // La réponse de la première sonde arrive tardivement, en échec.
    sondeMono.resoudre(refus(raison));
    await flush();

    // La liste reste celle du second…
    expect(options(wrapper.get(`select[aria-label="Modèle d'embedding"]`))).toEqual(['modele-du-second']);
    // …et aucun refus n'est affiché.
    expect(wrapper.find('[data-testid="semantic-model-fallback"]').exists()).toBe(false);
    expect(wrapper.text()).not.toContain('MRD-LYMAILLE-011');
  });

  it('réponse tardive en succès : la liste reste celle du second', async () => {
    const { wrapper, sondeMono, sondeAutre } = await monterAvecSondesControlees();

    await wrapper.get(`select[aria-label="Fournisseur d'embedding"]`).setValue('mono');
    await flush();
    await wrapper.get(`select[aria-label="Fournisseur d'embedding"]`).setValue('autre');
    await flush();
    sondeAutre.resoudre(json(sonde(['modele-du-second'])));
    await flush();

    // La réponse de la première sonde arrive tardivement, en succès : elle ne
    // remplace rien.
    sondeMono.resoudre(json(sonde(['modele-du-premier'])));
    await flush();

    expect(options(wrapper.get(`select[aria-label="Modèle d'embedding"]`))).toEqual(['modele-du-second']);
    expect(wrapper.find('[data-testid="semantic-model-fallback"]').exists()).toBe(false);
  });
});

describe('GlobalSettingsScreen — recherche sémantique (enregistrement)', () => {
  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  /** Choix d'un fournisseur puis d'un modèle de sa liste sondée. */
  async function choisir(wrapper: VueWrapper, fournisseur: string, modele: string): Promise<void> {
    await wrapper.get(`select[aria-label="Fournisseur d'embedding"]`).setValue(fournisseur);
    await flush();
    await wrapper.get(`select[aria-label="Modèle d'embedding"]`).setValue(modele);
  }

  it('choisir un modèle prévient du coût : refuser n\'envoie rien', async () => {
    const confirmations: string[] = [];
    vi.stubGlobal('confirm', vi.fn((message: string) => {
      confirmations.push(message);
      return false;
    }));
    const spy = mockServer({
      'GET /api/v1/lymaille_profiles': () => json(paged([QWEN])),
      'GET /api/v1/app-settings': () => json(paged([])),
      [`GET ${ROUTE_PROVIDERS}`]: () => json(paged(FOURNISSEURS)),
      [`GET ${ROUTE_EMBEDDING}`]: () => json(etat()),
      'POST /api/v1/probes/providers/11/models': () => json(sonde(['modele-768'])),
      [`PUT ${ROUTE_EMBEDDING}`]: () => json({}, 204),
    });

    const wrapper = mount(GlobalSettingsScreen);
    await flush();
    await choisir(wrapper, 'mono', 'modele-768');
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

  it('accepter envoie PUT /api/v1/admin/embedding sans dimension ; un refus du serveur est affiché tel quel', async () => {
    vi.stubGlobal('confirm', vi.fn(() => true));
    const spy = mockServer({
      'GET /api/v1/lymaille_profiles': () => json(paged([QWEN])),
      'GET /api/v1/app-settings': () => json(paged([])),
      [`GET ${ROUTE_PROVIDERS}`]: () => json(paged(FOURNISSEURS)),
      [`GET ${ROUTE_EMBEDDING}`]: () => json(etat()),
      'POST /api/v1/probes/providers/11/models': () => json(sonde(['modele-768'])),
      [`PUT ${ROUTE_EMBEDDING}`]: () =>
        refus('VNL-EMB-003: the embedding model returned vectors of dimension 384'),
    });
    const wrapper = mount(GlobalSettingsScreen);
    await flush();
    await choisir(wrapper, 'mono', 'modele-768');
    // jsdom ne soumet pas un formulaire sur le clic d'un bouton `submit` : le
    // déclenchement se fait sur le formulaire (le bouton reste vérifié ailleurs).
    await wrapper.get('form').trigger('submit');
    await flush();

    const put = spy.mock.calls.find(
      ([u, i]) => u === ROUTE_EMBEDDING && i?.method === 'PUT',
    );
    expect(put).toBeDefined();
    // Aucune saisie de dimension : la `PUT` envoie `{provider, model}`.
    expect(JSON.parse(String(put![1]?.body))).toEqual({ provider: 'mono', model: 'modele-768' });
    // Le refus du serveur est affiché tel quel (corps brut, marqueur compris).
    expect(wrapper.get('[data-testid="semantic-save-error"]').text())
      .toBe('VNL-EMB-003: the embedding model returned vectors of dimension 384');
  });
});

// Scenario: préfixes du modèle d'embedding — deux champs facultatifs dits comme tels,
// présélectionnés depuis `setting` ; la `PUT` porte `query_prefix`/`passage_prefix` (omis
// quand vides ; espaces de fin conservés) ; la confirmation de revectorisation ne vise que
// le préfixe de document (et le modèle), jamais le seul préfixe de requête.
describe('GlobalSettingsScreen — préfixes du modèle d\'embedding', () => {
  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  /** Valeur d'un champ multiligne (`textarea`) porté par son `aria-label`. */
  function valeurTextarea(wrapper: VueWrapper, libelle: string): string {
    return (wrapper.get(`textarea[aria-label="${libelle}"]`).element as HTMLTextAreaElement).value;
  }

  // And : les deux champs sont multilignes (`textarea`) — un préfixe de consigne
  // comme « Instruct: …\nQuery: » se saisit et revient avec son retour à la ligne.
  it('les deux champs de préfixe sont des `textarea` : un préfixe à retour à la ligne se saisit et part tel quel', async () => {
    vi.stubGlobal('confirm', vi.fn(() => true));
    const prefixe = 'Instruct: ...\nQuery: ';
    const spy = mockServer({
      'GET /api/v1/lymaille_profiles': () => json(paged([QWEN])),
      'GET /api/v1/app-settings': () => json(paged([])),
      [`GET ${ROUTE_PROVIDERS}`]: () => json(paged(FOURNISSEURS)),
      [`GET ${ROUTE_EMBEDDING}`]: () => json(etat()),
      'POST /api/v1/probes/providers/11/models': () => json(sonde(['modele-768'])),
      [`PUT ${ROUTE_EMBEDDING}`]: () => json({}, 204),
    });
    const wrapper = mount(GlobalSettingsScreen);
    await flush();

    // Les deux champs sont multilignes.
    expect(wrapper.find('textarea[aria-label="Préfixe de requête"]').exists()).toBe(true);
    expect(wrapper.find('textarea[aria-label="Préfixe de document"]').exists()).toBe(true);
    // Style de contrôle partagé (`Must` : tous les champs de l'écran).
    expect(wrapper.get('textarea[aria-label="Préfixe de requête"]').classes()).toContain('field-input');
    expect(wrapper.get('textarea[aria-label="Préfixe de document"]').classes()).toContain('field-input');

    await wrapper.get(`select[aria-label="Fournisseur d'embedding"]`).setValue('mono');
    await flush();
    await wrapper.get(`select[aria-label="Modèle d'embedding"]`).setValue('modele-768');

    // Un préfixe de consigne se saisit avec son retour à la ligne, et la `PUT` le
    // porte tel quel (rien n'est retiré des retours à la ligne).
    await wrapper.get('textarea[aria-label="Préfixe de requête"]').setValue(prefixe);
    await wrapper.get('form').trigger('submit');
    await flush();
    const put = spy.mock.calls.find(([u, i]) => u === ROUTE_EMBEDDING && i?.method === 'PUT');
    expect(put).toBeDefined();
    expect(JSON.parse(String(put![1]?.body)).query_prefix).toBe(prefixe);
  });

  it('un préfixe enregistré avec retour à la ligne revient dans le champ avec son retour à la ligne', async () => {
    const prefixe = 'Instruct: ...\nQuery: ';
    const wrapper = await monterEcran({
      [`GET ${ROUTE_EMBEDDING}`]: () =>
        json(
          etat({
            setting: { ...REGLAGE, query_prefix: prefixe, passage_prefix: 'Instruct: ...\nPassage: ' },
          }),
        ),
      'POST /api/v1/probes/providers/11/models': () => json(sonde(['modele-768'])),
    });

    // Les champs se remplissent depuis `setting` : le retour à la ligne revient tel
    // quel (aucun trim, aucune normalisation).
    expect(valeurTextarea(wrapper, 'Préfixe de requête')).toBe(prefixe);
    expect(valeurTextarea(wrapper, 'Préfixe de document')).toBe('Instruct: ...\nPassage: ');
  });

  it('deux champs facultatifs dits comme tels, remplis depuis `setting`', async () => {
    const wrapper = await monterEcran({
      [`GET ${ROUTE_EMBEDDING}`]: () =>
        json(
          etat({
            setting: { ...REGLAGE, query_prefix: 'query: ', passage_prefix: 'passage: ' },
          }),
        ),
      'POST /api/v1/probes/providers/11/models': () => json(sonde(['modele-768'])),
    });

    const section = wrapper.get('[data-testid="semantic-search"]');
    // Les deux champs sont dits facultatifs.
    expect(section.text()).toContain('Préfixe de requête (facultatif)');
    expect(section.text()).toContain('Préfixe de document (facultatif)');
    // Les champs se remplissent depuis `setting`.
    expect(valeurTextarea(wrapper, 'Préfixe de requête')).toBe('query: ');
    expect(valeurTextarea(wrapper, 'Préfixe de document')).toBe('passage: ');
    // Style de contrôle partagé (`Must` : tous les champs de l'écran).
    expect(wrapper.get('textarea[aria-label="Préfixe de requête"]').classes()).toContain('field-input');
    expect(wrapper.get('textarea[aria-label="Préfixe de document"]').classes()).toContain('field-input');
  });

  it('un réglage sans préfixe laisse les champs vides', async () => {
    const wrapper = await monterEcran({
      [`GET ${ROUTE_EMBEDDING}`]: () => json(etat({ setting: REGLAGE })),
      'POST /api/v1/probes/providers/11/models': () => json(sonde(['modele-768'])),
    });

    expect(valeurTextarea(wrapper, 'Préfixe de requête')).toBe('');
    expect(valeurTextarea(wrapper, 'Préfixe de document')).toBe('');
  });

  it('la `PUT` porte les préfixes : omis quand vides, espaces de fin conservés', async () => {
    vi.stubGlobal('confirm', vi.fn(() => true));
    const spy = mockServer({
      'GET /api/v1/lymaille_profiles': () => json(paged([QWEN])),
      'GET /api/v1/app-settings': () => json(paged([])),
      [`GET ${ROUTE_PROVIDERS}`]: () => json(paged(FOURNISSEURS)),
      [`GET ${ROUTE_EMBEDDING}`]: () => json(etat()),
      'POST /api/v1/probes/providers/11/models': () => json(sonde(['modele-768'])),
      [`PUT ${ROUTE_EMBEDDING}`]: () => json({}, 204),
    });
    const wrapper = mount(GlobalSettingsScreen);
    await flush();
    await wrapper.get(`select[aria-label="Fournisseur d'embedding"]`).setValue('mono');
    await flush();
    await wrapper.get(`select[aria-label="Modèle d'embedding"]`).setValue('modele-768');

    // Préfixe de requête seul : l'espace de fin est conservé, le préfixe de document
    // vide est OMIS du corps.
    await wrapper.get('textarea[aria-label="Préfixe de requête"]').setValue('query: ');
    await wrapper.get('form').trigger('submit');
    await flush();
    let put = spy.mock.calls.find(([u, i]) => u === ROUTE_EMBEDDING && i?.method === 'PUT');
    expect(put).toBeDefined();
    expect(JSON.parse(String(put![1]?.body))).toEqual({
      provider: 'mono',
      model: 'modele-768',
      query_prefix: 'query: ',
    });

    // Puis les deux préfixes : tous deux portent, espaces de fin conservés.
    await wrapper.get('textarea[aria-label="Préfixe de document"]').setValue('doc: ');
    await wrapper.get('form').trigger('submit');
    await flush();
    const puts = spy.mock.calls.filter(([u, i]) => u === ROUTE_EMBEDDING && i?.method === 'PUT');
    expect(puts).toHaveLength(2);
    expect(JSON.parse(String(puts[1]![1]?.body))).toEqual({
      provider: 'mono',
      model: 'modele-768',
      query_prefix: 'query: ',
      passage_prefix: 'doc: ',
    });
  });

  it('changer le préfixe de document demande la confirmation de revectorisation', async () => {
    const confirmations: string[] = [];
    vi.stubGlobal('confirm', vi.fn((message: string) => {
      confirmations.push(message);
      return true;
    }));
    const spy = mockServer({
      'GET /api/v1/lymaille_profiles': () => json(paged([QWEN])),
      'GET /api/v1/app-settings': () => json(paged([])),
      [`GET ${ROUTE_PROVIDERS}`]: () => json(paged(FOURNISSEURS)),
      [`GET ${ROUTE_EMBEDDING}`]: () =>
        json(etat({ setting: { ...REGLAGE, passage_prefix: 'passage: ' } })),
      'POST /api/v1/probes/providers/11/models': () => json(sonde(['modele-768'])),
      [`PUT ${ROUTE_EMBEDDING}`]: () => json({}, 204),
    });
    const wrapper = mount(GlobalSettingsScreen);
    await flush();

    // Modèle inchangé (présélectionné depuis `setting`), seul le préfixe de document
    // change.
    expect(valeur(wrapper.get(`select[aria-label="Modèle d'embedding"]`))).toBe('modele-768');
    await wrapper.get('textarea[aria-label="Préfixe de document"]').setValue('doc: ');
    await wrapper.get('form').trigger('submit');
    await flush();

    // La MÊME confirmation de revectorisation que pour un changement de modèle.
    expect(confirmations).toHaveLength(1);
    expect(confirmations[0]).toContain('revectoris');
    expect(confirmations[0]).toContain('long');
    expect(confirmations[0]).toContain('incomplète');
    expect(
      spy.mock.calls.filter(([u, i]) => u === ROUTE_EMBEDDING && i?.method === 'PUT'),
    ).toHaveLength(1);
  });

  it('changer seulement le préfixe de requête ne demande pas la confirmation', async () => {
    const confirmations: string[] = [];
    vi.stubGlobal('confirm', vi.fn((message: string) => {
      confirmations.push(message);
      return true;
    }));
    const spy = mockServer({
      'GET /api/v1/lymaille_profiles': () => json(paged([QWEN])),
      'GET /api/v1/app-settings': () => json(paged([])),
      [`GET ${ROUTE_PROVIDERS}`]: () => json(paged(FOURNISSEURS)),
      [`GET ${ROUTE_EMBEDDING}`]: () =>
        json(
          etat({
            setting: { ...REGLAGE, query_prefix: 'query: ', passage_prefix: 'passage: ' },
          }),
        ),
      'POST /api/v1/probes/providers/11/models': () => json(sonde(['modele-768'])),
      [`PUT ${ROUTE_EMBEDDING}`]: () => json({}, 204),
    });
    const wrapper = mount(GlobalSettingsScreen);
    await flush();

    // Modèle, fournisseur et préfixe de document inchangés : seul le préfixe de
    // requête change.
    await wrapper.get('textarea[aria-label="Préfixe de requête"]').setValue('recherche: ');
    await wrapper.get('form').trigger('submit');
    await flush();

    // Aucune confirmation ; la `PUT` part avec les deux préfixes.
    expect(confirmations).toHaveLength(0);
    const put = spy.mock.calls.find(([u, i]) => u === ROUTE_EMBEDDING && i?.method === 'PUT');
    expect(put).toBeDefined();
    expect(JSON.parse(String(put![1]?.body))).toEqual({
      provider: 'mono',
      model: 'modele-768',
      query_prefix: 'recherche: ',
      passage_prefix: 'passage: ',
    });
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
