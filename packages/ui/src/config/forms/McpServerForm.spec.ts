import { flushPromises, mount } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { RESOURCE_REPO_KEY } from '../resourceRepo';
import type { ResourceRepo } from '../resourceRepo';
import McpServerForm from './McpServerForm.vue';

// Scenarios de McpServerForm.sdd. Les mocks ont la forme EXACTE de la ligne de miryad-core
// 0.5.0 (McpServerModel, table `miryad_lymaille_mcp_servers`).

function fakeRepo(overrides: Partial<ResourceRepo> = {}): ResourceRepo {
  return {
    list: vi.fn().mockResolvedValue({ items: [], total: 0 }),
    get: vi.fn(),
    create: vi.fn(),
    update: vi.fn(),
    remove: vi.fn(),
    duplicateToPrivate: vi.fn(),
    me: vi.fn().mockResolvedValue({ isAdmin: true }),
    probeProviderModels: vi.fn().mockResolvedValue([]),
    probeMcpTools: vi.fn().mockResolvedValue([]),
    listGroups: vi.fn().mockResolvedValue([]),
    activateToolset: vi.fn(),
    discardToolsetDraft: vi.fn(),
    ...overrides,
  };
}

/** Ligne `lymaille_mcp_servers` (`McpServerModel` de miryad-core 0.5.0). */
function mcpServerRow(overrides: Record<string, unknown> = {}) {
  return {
    id: 9,
    name: 'srv',
    url: 'https://mcp.example.test/sse',
    request_timeout_secs: 30,
    connect_timeout_secs: 10,
    auth_mode: 'none',
    auth_ref: null,
    allowed_groups: [],
    created_at: '2026-12-01T00:00:00Z',
    ...overrides,
  };
}

const montes: ReturnType<typeof mount>[] = [];

function monter(repo: ResourceRepo, props: Record<string, unknown> = {}) {
  const wrapper = mount(McpServerForm, {
    props,
    attachTo: document.body,
    global: { provide: { [RESOURCE_REPO_KEY]: repo } },
  });
  montes.push(wrapper);
  return wrapper;
}

afterEach(() => {
  montes.splice(0).forEach((w) => w.unmount());
});

let updateMock: ReturnType<typeof vi.fn> | null = null;

describe('McpServerForm', () => {
  it('lister les outils : probeMcpTools est appelé et les outils listés avec leur description', async () => {
    const repo = fakeRepo({
      probeMcpTools: vi.fn().mockResolvedValue([
        { name: 'tool_a', description: 'Description A' },
        { name: 'tool_b', description: 'Description B' },
      ]),
    });
    const row = mcpServerRow();

    const wrapper = monter(repo, { row });
    await flushPromises();
    await wrapper.get('[data-testid="list-tools"]').trigger('click');
    await flushPromises();

    expect(repo.probeMcpTools).toHaveBeenCalledWith(9);
    const zone = wrapper.get('[data-testid="tools-list"]').text();
    expect(zone).toContain('tool_a');
    expect(zone).toContain('Description A');
    expect(zone).toContain('tool_b');
    expect(zone).toContain('Description B');
  });

  it('mode forward : l\'essai 422 explique qu\'aucun jeton n\'est disponible hors session', async () => {
    const erreur = Object.assign(new Error('aucun jeton disponible hors session'), {
      status: 422,
      code: 'MRD-LYMAILLE-042',
    });
    const repo = fakeRepo({ probeMcpTools: vi.fn().mockRejectedValue(erreur) });
    const row = mcpServerRow({ auth_mode: 'forward' });

    const wrapper = monter(repo, { row });
    await flushPromises();
    await wrapper.get('[data-testid="list-tools"]').trigger('click');
    await flushPromises();

    const message = wrapper.get('[role="alert"]').text();
    expect(message).toContain('aucun jeton');
    expect(message).toContain('hors session');
    expect(message).toContain('MRD-LYMAILLE-042');
  });

  it('groupes autorisés : deux saisis portent les deux ; vidé, rien n\'est envoyé et un message demande au moins un groupe', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.update).mockResolvedValue({});
    updateMock = vi.mocked(repo.update);
    // Ligne avec UN groupe : le formulaire doit porter les deux saisis.
    const row = mcpServerRow({ allowed_groups: ['g1'] });

    const wrapper = monter(repo, { row });
    await flushPromises();

    // Deux groupes saisis : les deux portent.
    await wrapper.get('#mcp-allowed-groups').setValue('g1, g2');
    await wrapper.get('form').trigger('submit');
    await flushPromises();
    expect(updateMock).toHaveBeenCalledTimes(1);
    const patch = updateMock.mock.calls[0][2] as Record<string, unknown>;
    expect(patch.allowed_groups).toEqual(['g1', 'g2']);

    // Vidé : rien n'est envoyé (le serveur refuse une liste vide) et un message
    // demande au moins un groupe.
    updateMock.mockClear();
    await wrapper.get('#mcp-allowed-groups').setValue('');
    await wrapper.get('form').trigger('submit');
    await flushPromises();
    expect(updateMock).not.toHaveBeenCalled();
    expect(repo.create).not.toHaveBeenCalled();
    const message = wrapper.get('[role="alert"]').text();
    expect(message.toLowerCase()).toContain('groupe');
  });

  // Scenarios « Seconde passe (2026-12-11) » : auth_ref hors static, délais
  // obligatoires toujours envoyés, champs numériques.
  it('quitter le mode static : auth_ref vaut null quelle que soit la valeur restée à l\'écran', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.update).mockResolvedValue({});
    updateMock = vi.mocked(repo.update);
    const row = mcpServerRow({ auth_mode: 'static', auth_ref: 'VNL_SECRET_TOKEN', allowed_groups: ['g1'] });

    const wrapper = monter(repo, { row });
    await flushPromises();

    // On passe en `none` : la référence reste affichée mais ne doit pas partir.
    await wrapper.get('#mcp-auth-mode').setValue('none');
    await wrapper.get('form').trigger('submit');

    const patch = updateMock.mock.calls[0][2] as Record<string, unknown>;
    expect(patch).toHaveProperty('auth_ref', null);
    expect(patch.auth_mode).toBe('none');
  });

  it('saisir un délai : la requête part avec 30 ; vidé, rien n\'est envoyé et un message le demande', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.update).mockResolvedValue({});
    updateMock = vi.mocked(repo.update);
    const row = mcpServerRow({ allowed_groups: ['g1'], request_timeout_secs: 60 }); // saisie de 30 : changement réel

    const wrapper = monter(repo, { row });
    await flushPromises();

    // VRAIE valeur saisie dans l'input numérique réel : la requête part avec 30.
    await wrapper.get('#mcp-request-timeout').setValue('30');
    await wrapper.get('form').trigger('submit');
    await flushPromises();
    expect(updateMock).toHaveBeenCalledTimes(1);
    let patch = updateMock.mock.calls[0][2] as Record<string, unknown>;
    expect(patch.request_timeout_secs).toBe(30);

    // Vide : les délais sont obligatoires — rien n'est envoyé (une colonne
    // entière ne reçoit jamais null) et un message le demande.
    updateMock.mockClear();
    await wrapper.get('#mcp-request-timeout').setValue('');
    await wrapper.get('form').trigger('submit');
    await flushPromises();
    expect(updateMock).not.toHaveBeenCalled();
    expect(repo.create).not.toHaveBeenCalled();
    const message = wrapper.get('[role="alert"]').text();
    expect(message.toLowerCase()).toContain('délai');
  });

  it('création : délais préremplis à 60 et 10, toujours envoyés', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.create).mockResolvedValue(mcpServerRow());
    const createMock = vi.mocked(repo.create);

    const wrapper = monter(repo);
    await flushPromises();

    // Préremplissage à la création (McpServerForm.sdd `Handles`).
    expect((wrapper.get('#mcp-request-timeout').element as HTMLInputElement).value).toBe('60');
    expect((wrapper.get('#mcp-connect-timeout').element as HTMLInputElement).value).toBe('10');

    await wrapper.get('#mcp-name').setValue('srv2');
    await wrapper.get('#mcp-url').setValue('https://mcp2.example.test/sse');
    await wrapper.get('#mcp-allowed-groups').setValue('g1');
    await wrapper.get('form').trigger('submit');
    await flushPromises();

    expect(createMock).toHaveBeenCalledTimes(1);
    const [, body] = createMock.mock.calls[0] as [string, Record<string, unknown>];
    expect(body.request_timeout_secs).toBe(60);
    expect(body.connect_timeout_secs).toBe(10);
  });

  it('nom figé en modification : le champ nom est verrouillé (McpServerForm.sdd : le nom n\'est pas modifiable après la création)', async () => {
    const repo = fakeRepo();
    const wrapper = monter(repo, { row: mcpServerRow({ allowed_groups: ['g1'] }) });
    await flushPromises();

    const nom = wrapper.get('#mcp-name');
    const verrouille = nom.attributes('readonly') !== undefined || nom.attributes('disabled') !== undefined;
    expect(verrouille, 'le nom est verrouillé en modification').toBe(true);
  });

  it('nom libre en création : le champ nom est éditable', async () => {
    const repo = fakeRepo();
    const wrapper = monter(repo);
    await flushPromises();

    const nom = wrapper.get('#mcp-name');
    expect(nom.attributes('readonly')).toBeUndefined();
    expect(nom.attributes('disabled')).toBeUndefined();
  });

  // Scenario « choisir un groupe » (McpServerForm.sdd) : les groupes existants
  // (`repo.listGroups()`, plus `all`) sont proposés sous le champ ; un clic ajoute le
  // nom au champ, un second le retire — MAIS `all` et `admin` REMPLACENT la liste, et
  // un autre nom choisi après `all`/`admin` les remplace aussi (ils ne se combinent
  // avec aucun autre groupe) ; le champ reste saisissable. Un groupe saisi absent de
  // la liste est signalé à côté du champ (l'envoi reste permis, le serveur tranche).
  it('choisir un groupe : clic ajoute/retire ; `all` et `admin` remplacent la liste ; groupe saisi inconnu signalé', async () => {
    const repo = fakeRepo({ listGroups: vi.fn().mockResolvedValue(['admin', 'me']) });
    const wrapper = monter(repo);
    await flushPromises();

    expect(repo.listGroups).toHaveBeenCalledTimes(1);

    const valeurChamp = () => (wrapper.get('#mcp-allowed-groups').element as HTMLTextAreaElement).value;

    // Propositions : les groupes existants plus `all`.
    const propositions = wrapper.get('[data-testid="group-suggestions"]').text();
    expect(propositions).toContain('admin');
    expect(propositions).toContain('me');
    expect(propositions).toContain('all');

    // Séquence du Scenario : champ vide → « me » → « all » → « me » → le champ vaut
    // `me` (chaque choix de `all` ou d'un autre nom après `all` remplace la liste).
    await wrapper.get('[data-testid="group-suggestion-me"]').trigger('click');
    expect(valeurChamp()).toBe('me');
    await wrapper.get('[data-testid="group-suggestion-all"]').trigger('click');
    expect(valeurChamp()).toBe('all');
    await wrapper.get('[data-testid="group-suggestion-me"]').trigger('click');
    expect(valeurChamp()).toBe('me');

    // `admin` remplace la liste aussi, et un nom choisi après `admin` la remplace.
    await wrapper.get('[data-testid="group-suggestion-admin"]').trigger('click');
    expect(valeurChamp()).toBe('admin');
    await wrapper.get('[data-testid="group-suggestion-me"]').trigger('click');
    expect(valeurChamp()).toBe('me');

    // Toggle conservé pour un groupe ordinaire (liste sans `all`/`admin`) : un clic
    // ajoute, un second retire.
    await wrapper.get('[data-testid="group-suggestion-me"]').trigger('click');
    expect(valeurChamp()).toBe('');

    // Saisir `default` (absent de la liste) le signale comme inconnu à côté du
    // champ ; `all`, connu, ne l'est pas.
    await wrapper.get('#mcp-allowed-groups').setValue('all, default');
    const inconnus = wrapper.get('[data-testid="unknown-groups"]').text();
    expect(inconnus).toContain('default');
    expect(inconnus).not.toContain('all');
  });

  // Scenario « choisir un groupe » (McpServerForm.sdd `Handles`) : liste indisponible
  // (403, ancienne application) — le champ seul, sans erreur ni proposition.
  it('choisir un groupe : liste indisponible (403) — aucune proposition, aucune erreur', async () => {
    const refus = Object.assign(new Error('droits insuffisants'), { status: 403 });
    const repo = fakeRepo({ listGroups: vi.fn().mockRejectedValue(refus) });
    const wrapper = monter(repo);
    await flushPromises();

    expect(wrapper.find('[data-testid="group-suggestions"]').exists()).toBe(false);
    expect(wrapper.find('[data-testid="unknown-groups"]').exists()).toBe(false);
    expect(wrapper.find('[role="alert"]').exists()).toBe(false);

    // Le champ reste saisissable.
    await wrapper.get('#mcp-allowed-groups').setValue('g1');
    expect((wrapper.get('#mcp-allowed-groups').element as HTMLTextAreaElement).value).toBe('g1');
  });

  it('référence sans le préfixe : rien n\'est envoyé et un message demande un nom VNL_SECRET_…', async () => {
    const repo = fakeRepo();
    vi.mocked(repo.update).mockResolvedValue({});
    updateMock = vi.mocked(repo.update);
    const row = mcpServerRow({ auth_mode: 'static', allowed_groups: ['g1'] });

    const wrapper = monter(repo, { row });
    await flushPromises();
    await wrapper.get('#mcp-auth-ref').setValue('COOKIE_SECRET');
    await wrapper.get('form').trigger('submit');
    await flushPromises();

    expect(updateMock).not.toHaveBeenCalled();
    expect(repo.create).not.toHaveBeenCalled();
    const message = wrapper.get('[role="alert"]').text();
    expect(message).toContain('VNL_SECRET_');

    // Une référence au préfixe passe.
    updateMock.mockClear();
    await wrapper.get('#mcp-auth-ref').setValue('VNL_SECRET_COOKIE');
    await wrapper.get('form').trigger('submit');
    await flushPromises();
    expect(updateMock).toHaveBeenCalledTimes(1);
    const patch = updateMock.mock.calls[0][2] as Record<string, unknown>;
    expect(patch.auth_ref).toBe('VNL_SECRET_COOKIE');
  });
});