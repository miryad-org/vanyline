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
