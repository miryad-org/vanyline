import { afterEach, describe, expect, it, vi } from 'vitest';
import { mount } from '@vue/test-utils';
import UserSecretsSection from './UserSecretsSection.vue';

// Scenario « section des paramètres » de `app/src/user_secrets.sdd` (partie frontend) :
// « Mes jetons » liste le fournisseur avec un champ en écriture seule, l'état « défini »
// ou « clé partagée », et « Retirer ». Le mock imite le serveur : `GET /api/me/secrets`
// rend les entrées `{ reference, provider, set }` (jamais de valeur), `PUT`/`DELETE`
// ciblent la référence. Toute route inconnue rend un 404 JSON.

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

function mockApi(routes: Record<string, () => Response>) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
    const method = (init?.method ?? 'GET').toUpperCase();
    const url = typeof input === 'string' ? input : String(input);
    const route = routes[`${method} ${url}`];
    return route ? route() : json({ error: 'route inconnue' }, 404);
  });
}

async function flush(): Promise<void> {
  for (let i = 0; i < 8; i++) await new Promise((r) => setTimeout(r, 0));
}

const REF = 'VNL_SECRET_PROXY';

afterEach(() => {
  vi.restoreAllMocks();
});

describe('UserSecretsSection — Scenario « section des paramètres »', () => {
  it('liste le fournisseur avec un champ en écriture seule, l\'état « clé partagée » et « Retirer »', async () => {
    const spy = mockApi({
      'GET /api/me/secrets': () =>
        json([{ reference: REF, provider: 'Proxy malin', set: false, shared: true }]),
    });
    const wrapper = mount(UserSecretsSection);
    await flush();

    expect(spy).toHaveBeenCalledWith('/api/me/secrets', expect.any(Object));
    expect(wrapper.text()).toContain('Mes jetons');
    expect(wrapper.text()).toContain('Proxy malin');
    // Champ en écriture seule : présent, vide, jamais prérempli d'une valeur.
    const input = wrapper.get('input[type="password"]');
    expect((input.element as HTMLInputElement).value).toBe('');
    // État et action nommés par le Scenario.
    expect(wrapper.get('[data-testid="us-state"]').text()).toBe('clé partagée');
    expect(wrapper.get('[data-testid="us-remove"]').text()).toBe('Retirer');
  });

  it('état « défini » quand la valeur est posée', async () => {
    mockApi({
      'GET /api/me/secrets': () =>
        json([{ reference: REF, provider: 'Proxy malin', set: true, shared: true }]),
    });
    const wrapper = mount(UserSecretsSection);
    await flush();

    // L'état est le contrat du Scenario : l'élément d'état, pas le texte de la section.
    expect(wrapper.get('[data-testid="us-state"]').text()).toBe('défini');
  });

  // Scenario « la liste dit s'il existe une clé partagée » (`app/src/user_secrets.sdd`,
  // 2026-12-25) : « Mes jetons » affiche « défini », « clé partagée » (`shared`) ou
  // « à fournir » (aucune clé partagée — fournisseur à jeton personnel).
  it('état « à fournir » quand aucune clé partagée n\'existe', async () => {
    mockApi({
      'GET /api/me/secrets': () =>
        json([{ reference: 'VNL_SECRET_BYOT_SMART_PROXY', provider: 'Smart proxy', set: false, shared: false }]),
    });
    const wrapper = mount(UserSecretsSection);
    await flush();

    expect(wrapper.get('[data-testid="us-state"]').text()).toBe('à fournir');
  });

  it('« Retirer » : DELETE de la référence, retour à « clé partagée »', async () => {
    const spy = mockApi({
      'GET /api/me/secrets': () =>
        json([{ reference: REF, provider: 'Proxy malin', set: true, shared: true }]),
      [`DELETE /api/me/secrets/${REF}`]: () => new Response(null, { status: 204 }),
    });
    const wrapper = mount(UserSecretsSection);
    await flush();

    await wrapper.get('[data-testid="us-remove"]').trigger('click');
    await flush();

    expect(
      spy.mock.calls.some(
        ([u, i]) => String(u) === `/api/me/secrets/${REF}` && i?.method === 'DELETE',
      ),
    ).toBe(true);
    // L'état rendu suit le serveur : la valeur retirée, le repli reprend la main.
    expect(wrapper.get('[data-testid="us-state"]').text()).toBe('clé partagée');
  });

  it('poser une valeur : PUT { value }, état « défini », champ vidé (la valeur ne reste pas)', async () => {
    const spy = mockApi({
      'GET /api/me/secrets': () =>
        json([{ reference: REF, provider: 'Proxy malin', set: false, shared: true }]),
      [`PUT /api/me/secrets/${REF}`]: () => new Response(null, { status: 204 }),
    });
    const wrapper = mount(UserSecretsSection);
    await flush();

    await wrapper.get('input[type="password"]').setValue('sk-personnel');
    await wrapper.get('[data-testid="us-save"]').trigger('click');
    await flush();

    const put = spy.mock.calls.find(
      ([u, i]) => String(u) === `/api/me/secrets/${REF}` && i?.method === 'PUT',
    );
    expect(put).toBeDefined();
    expect(JSON.parse(String(put?.[1]?.body))).toEqual({ value: 'sk-personnel' });
    expect((wrapper.get('input[type="password"]').element as HTMLInputElement).value).toBe('');
    expect(wrapper.get('[data-testid="us-state"]').text()).toBe('défini');
  });

  it('« Enregistrer » désactivé sur une saisie vide : rien n\'est envoyé', async () => {
    const spy = mockApi({
      'GET /api/me/secrets': () =>
        json([{ reference: REF, provider: 'Proxy malin', set: false, shared: true }]),
    });
    const wrapper = mount(UserSecretsSection);
    await flush();

    const save = wrapper.get('[data-testid="us-save"]');
    expect((save.element as HTMLButtonElement).disabled).toBe(true);
    await save.trigger('click');
    await flush();
    expect(spy.mock.calls.some(([, i]) => i?.method === 'PUT')).toBe(false);
  });

  it('erreur de chargement : role="alert" + « Réessayer » rejoue le GET', async () => {
    let firstPass = true;
    const spy = mockApi({
      'GET /api/me/secrets': () =>
        firstPass
          ? json({ error: 'VNL-SEC-001: indisponible' }, 500)
          : json([{ reference: REF, provider: 'Proxy malin', set: false, shared: true }]),
    });
    const wrapper = mount(UserSecretsSection);
    await flush();

    expect(wrapper.find('[role="alert"]').exists()).toBe(true);
    expect(wrapper.text()).toContain('VNL-SEC-001');

    firstPass = false;
    await wrapper.get('[data-testid="us-retry"]').trigger('click');
    await flush();

    expect(spy.mock.calls.filter(([u]) => String(u) === '/api/me/secrets')).toHaveLength(2);
    expect(wrapper.text()).toContain('Proxy malin');
    expect(wrapper.find('[role="alert"]').exists()).toBe(false);
  });

  it('refus du serveur à la pose : role="alert", état inchangé (le serveur fait foi)', async () => {
    mockApi({
      'GET /api/me/secrets': () =>
        json([{ reference: REF, provider: 'Proxy malin', set: false, shared: true }]),
      [`PUT /api/me/secrets/${REF}`]: () => json({ error: 'VNL-SEC-002: référence refusée' }, 422),
    });
    const wrapper = mount(UserSecretsSection);
    await flush();

    await wrapper.get('input[type="password"]').setValue('sk-x');
    await wrapper.get('[data-testid="us-save"]').trigger('click');
    await flush();

    expect(wrapper.find('[role="alert"]').exists()).toBe(true);
    expect(wrapper.text()).toContain('VNL-SEC-002');
    // État inchangé : le refus ne pose rien, le repli reste la clé partagée.
    expect(wrapper.get('[data-testid="us-state"]').text()).toBe('clé partagée');
  });
});

// Scenario « un jeton saisi et non enregistré se déclare »
// (`app/src/user_secrets.sdd`) : un champ de jeton non vide déclare le port
// `vanyline.unsavedInput` (clé reprise de `frontend/src/uiActions.sdd`), et il est
// retiré au démontage.
describe('UserSecretsSection — saisie non enregistrée', () => {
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

  it('Scenario: un jeton saisi et non enregistré se déclare — champ non vide : vrai, retiré à l\'enregistrement et au démontage', async () => {
    mockApi({
      'GET /api/me/secrets': () =>
        json([{ reference: REF, provider: 'Proxy malin', set: false, shared: true }]),
      [`PUT /api/me/secrets/${REF}`]: () => new Response(null, { status: 204 }),
    });
    const { port, actifs } = fauxPort();
    const wrapper = mount(UserSecretsSection, {
      global: { provide: { 'vanyline.unsavedInput': port } },
    });
    await flush();

    // Rien au montage : les champs sont vides.
    expect(port).not.toHaveBeenCalled();

    // Champ de jeton non vide : le déclarant répond vrai.
    await wrapper.get('[data-testid="us-input"]').setValue('sk-saisi');
    expect(port).toHaveBeenCalledWith(true);
    expect(declare(actifs)).toBe(true);

    // Enregistrement : le champ est vidé → retrait.
    await wrapper.get('[data-testid="us-save"]').trigger('click');
    await flush();
    expect(declare(actifs)).toBe(false);

    // Saisie en cours au démontage : retrait.
    await wrapper.get('[data-testid="us-input"]').setValue('sk-autre');
    expect(declare(actifs)).toBe(true);
    wrapper.unmount();
    expect(declare(actifs)).toBe(false);
  });

  it('Scenario: un jeton saisi et non enregistré se déclare — port absent : la section fonctionne sans déclaration', async () => {
    mockApi({
      'GET /api/me/secrets': () =>
        json([{ reference: REF, provider: 'Proxy malin', set: false, shared: true }]),
    });
    const wrapper = mount(UserSecretsSection);
    await flush();

    // La saisie se fait normalement, aucune erreur.
    await wrapper.get('[data-testid="us-input"]').setValue('sk-saisi');
    expect((wrapper.get('[data-testid="us-input"]').element as HTMLInputElement).value).toBe('sk-saisi');
  });
});