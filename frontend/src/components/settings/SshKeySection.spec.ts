import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { mount } from '@vue/test-utils';
import SshKeySection from './SshKeySection.vue';

// Scenario « clé SSH au compte » (frontend/src/frontend.sdd) : section « Clé SSH » de
// l'écran « Mon compte » — utilisateur SANS clé : bouton « Créer ma clé », puis
// « en préparation » (relu par GET toutes les 3 s jusqu'à l'obtenir) ; utilisateur AVEC
// clé : la clé publique avec « Copier » et une phrase disant de l'ajouter à sa forge.
// La clé privée n'apparaît nulle part. Contrat serveur : app/src/api/me.sdd
// (GET/POST /api/me/ssh-key → { publicKey: string | null }).

const KEY = 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA-test-vanyline user@vanyline';

/** Délai contractuel (SshKeySection.sdd) : au-delà, la préparation est déclarée en échec. */
const PREPARE_TIMEOUT_MS = 120_000;

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });

/** Faux serveur : chaque test déclare ses routes (`MÉTHODE url` → réponse). */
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

/** Vide les microtasks sous faux timers (advanceTimersByTimeAsync ne suffit pas
 *  toujours à laisser passer les `await response.json()` des mocks). */
async function flushAsync(): Promise<void> {
  for (let i = 0; i < 8; i++) await vi.advanceTimersByTimeAsync(0);
}

const getKeys = (spy: ReturnType<typeof mockApi>): number =>
  spy.mock.calls.filter(([u, i]) => String(u) === '/api/me/ssh-key' && (i?.method ?? 'GET') === 'GET').length;

beforeEach(() => {
  vi.restoreAllMocks();
});

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe('SshKeySection — Scenario « clé SSH au compte »', () => {
  it("sans clé : bouton « Créer ma clé », pas de clé affichée", async () => {
    const spy = mockApi({
      'GET /api/me/ssh-key': () => json({ publicKey: null }),
    });
    const wrapper = mount(SshKeySection);
    await flush();

    expect(spy).toHaveBeenCalledWith('/api/me/ssh-key', expect.any(Object));
    expect(wrapper.text()).toContain('Clé SSH');
    expect(wrapper.get('[data-testid="ssh-create"]').text()).toBe('Créer ma clé');
    expect(wrapper.text()).not.toContain('Copier');
  });

  it('avec clé : clé publique, « Copier » et la phrase d\'ajout à la forge', async () => {
    mockApi({
      'GET /api/me/ssh-key': () => json({ publicKey: KEY }),
    });
    const wrapper = mount(SshKeySection);
    await flush();

    expect(wrapper.text()).toContain('Clé SSH');
    expect(wrapper.get('[data-testid="ssh-key"]').text()).toContain(KEY);
    expect(wrapper.get('[data-testid="ssh-copy"]').text()).toBe('Copier');
    // La phrase dit d'ajouter la clé à sa forge.
    expect(wrapper.text()).toContain('forge');
    // La clé privée n'apparaît nulle part.
    expect(wrapper.text()).not.toContain('PRIVATE KEY');
    expect(wrapper.find('[data-testid="ssh-create"]').exists()).toBe(false);
  });

  it('« Créer ma clé » : POST, « en préparation », relecture toutes les 3 s jusqu\'à la clé', async () => {
    vi.useFakeTimers();
    let keyReady = false;
    const spy = mockApi({
      'GET /api/me/ssh-key': () => json({ publicKey: keyReady ? KEY : null }),
      'POST /api/me/ssh-key': () => json({ publicKey: null }),
    });
    const wrapper = mount(SshKeySection);
    await flushAsync();

    // Pas de clé → bouton de création.
    expect(wrapper.get('[data-testid="ssh-create"]').text()).toBe('Créer ma clé');

    // POST : la clé n'est pas encore là → « en préparation », pas de clé affichée.
    await wrapper.get('[data-testid="ssh-create"]').trigger('click');
    await flushAsync();
    expect(
      spy.mock.calls.some(([u, i]) => String(u) === '/api/me/ssh-key' && i?.method === 'POST'),
    ).toBe(true);
    expect(wrapper.get('[data-testid="ssh-preparing"]').text()).toContain('en préparation');

    // 1re relecture à 3 s : toujours rien → on attend.
    await vi.advanceTimersByTimeAsync(3000);
    await flushAsync();
    expect(getKeys(spy)).toBe(2);
    expect(wrapper.find('[data-testid="ssh-preparing"]').exists()).toBe(true);

    // Le serveur a la clé ; la relecture suivante l'obtient → clé affichée,
    // plus de « en préparation », plus de « Créer ma clé ».
    keyReady = true;
    await vi.advanceTimersByTimeAsync(3000);
    await flushAsync();
    expect(wrapper.get('[data-testid="ssh-key"]').text()).toContain(KEY);
    expect(wrapper.find('[data-testid="ssh-preparing"]').exists()).toBe(false);
    expect(wrapper.find('[data-testid="ssh-create"]').exists()).toBe(false);

    // La relecture s'arrête une fois la clé obtenue.
    const before = getKeys(spy);
    await vi.advanceTimersByTimeAsync(9000);
    await flushAsync();
    expect(getKeys(spy)).toBe(before);
  });

  it('le marquage s\'arrête au démontage', async () => {
    vi.useFakeTimers();
    const spy = mockApi({
      'GET /api/me/ssh-key': () => json({ publicKey: null }),
      'POST /api/me/ssh-key': () => json({ publicKey: null }),
    });
    const wrapper = mount(SshKeySection);
    await flushAsync();

    await wrapper.get('[data-testid="ssh-create"]').trigger('click');
    await flushAsync();
    await vi.advanceTimersByTimeAsync(3000);
    await flushAsync();

    wrapper.unmount();
    const before = getKeys(spy);
    await vi.advanceTimersByTimeAsync(9000);
    await flushAsync();
    expect(getKeys(spy)).toBe(before);
  });

  it('écran quitté pendant la création : aucune relecture', async () => {
    vi.useFakeTimers();
    let release: () => void = () => {};
    const spy = mockApi({
      'GET /api/me/ssh-key': () => json({ publicKey: null }),
      'POST /api/me/ssh-key': () =>
        new Promise<Response>((resolve) => {
          release = () => resolve(json({ publicKey: null }));
        }) as unknown as Response,
    });
    const wrapper = mount(SshKeySection);
    await flushAsync();

    await wrapper.get('[data-testid="ssh-create"]').trigger('click');
    wrapper.unmount();
    release();
    await flushAsync();

    const before = getKeys(spy);
    await vi.advanceTimersByTimeAsync(9000);
    expect(getKeys(spy)).toBe(before);
  });

  it("préparation qui n'aboutit pas : après 2 min, relecture arrêtée et alerte avec « Réessayer »", async () => {
    vi.useFakeTimers();
    let getCalls = 0;
    const spy = mockApi({
      'GET /api/me/ssh-key': () => {
        getCalls += 1;
        // 1re relecture en échec : erreur intermédiaire — la relecture ne doit pas s'arrêter.
        return getCalls === 2
          ? json({ error: 'VNL-SSH-003: indisponible' }, 500)
          : json({ publicKey: null });
      },
      'POST /api/me/ssh-key': () => json({ publicKey: null }),
    });
    const wrapper = mount(SshKeySection);
    await flushAsync();

    await wrapper.get('[data-testid="ssh-create"]').trigger('click');
    await flushAsync();
    expect(wrapper.get('[data-testid="ssh-preparing"]').text()).toContain('en préparation');

    // Relecture à 3 s : erreur transitoire → alerte affichée, mais « en préparation » reste.
    await vi.advanceTimersByTimeAsync(3000);
    await flushAsync();
    expect(wrapper.find('[role="alert"]').exists()).toBe(true);
    expect(wrapper.find('[data-testid="ssh-preparing"]').exists()).toBe(true);

    // L'erreur intermédiaire n'a pas arrêté la relecture : une 2e a lieu.
    await vi.advanceTimersByTimeAsync(3000);
    await flushAsync();
    expect(getKeys(spy)).toBe(3); // chargement initial + 2 relectures.

    // On atteint la marque des 2 minutes.
    await vi.advanceTimersByTimeAsync(PREPARE_TIMEOUT_MS - 6000);
    await flushAsync();

    // Après 2 min sans clé : plus de « en préparation », alerte disant que la préparation
    // n'aboutit pas (phrase de passe ou initialisation en échec), avec « Réessayer ».
    expect(wrapper.find('[data-testid="ssh-preparing"]').exists()).toBe(false);
    expect(wrapper.get('[role="alert"]').text()).toContain("n'aboutit pas");
    expect(wrapper.get('[data-testid="ssh-retry"]').text()).toBe('Réessayer');

    // Plus aucune relecture.
    const before = getKeys(spy);
    await vi.advanceTimersByTimeAsync(9000);
    await flushAsync();
    expect(getKeys(spy)).toBe(before);
  });

  it('clé obtenue avant 2 min : aucune alerte d\'échec de préparation', async () => {
    vi.useFakeTimers();
    let keyReady = false;
    mockApi({
      'GET /api/me/ssh-key': () => json({ publicKey: keyReady ? KEY : null }),
      'POST /api/me/ssh-key': () => json({ publicKey: null }),
    });
    const wrapper = mount(SshKeySection);
    await flushAsync();

    await wrapper.get('[data-testid="ssh-create"]').trigger('click');
    await flushAsync();
    keyReady = true;
    await vi.advanceTimersByTimeAsync(3000);
    await flushAsync();
    expect(wrapper.get('[data-testid="ssh-key"]').text()).toContain(KEY);

    // Bien au-delà des 2 minutes : aucune alerte d'échec ne doit apparaître.
    await vi.advanceTimersByTimeAsync(PREPARE_TIMEOUT_MS + 9000);
    await flushAsync();
    expect(wrapper.find('[role="alert"]').exists()).toBe(false);
    expect(wrapper.find('[data-testid="ssh-preparing"]').exists()).toBe(false);
    expect(wrapper.find('[data-testid="ssh-create"]').exists()).toBe(false);
  });

  it('« Copier » écrit la clé publique dans le presse-papiers', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(globalThis.navigator, 'clipboard', {
      value: { writeText },
      configurable: true,
    });
    mockApi({
      'GET /api/me/ssh-key': () => json({ publicKey: KEY }),
    });
    const wrapper = mount(SshKeySection);
    await flush();

    await wrapper.get('[data-testid="ssh-copy"]').trigger('click');

    expect(writeText).toHaveBeenCalledWith(KEY);
  });

  it('erreur de chargement : role="alert" avec le message et « Réessayer »', async () => {
    let firstPass = true;
    const spy = mockApi({
      'GET /api/me/ssh-key': () =>
        firstPass
          ? json({ error: 'VNL-SSH-001: indisponible' }, 500)
          : json({ publicKey: KEY }),
    });
    const wrapper = mount(SshKeySection);
    await flush();

    expect(wrapper.find('[role="alert"]').exists()).toBe(true);
    expect(wrapper.text()).toContain('VNL-SSH-001');

    firstPass = false;
    await wrapper.get('[data-testid="ssh-retry"]').trigger('click');
    await flush();

    expect(getKeys(spy)).toBe(2);
    expect(wrapper.get('[data-testid="ssh-key"]').text()).toContain(KEY);
    expect(wrapper.find('[role="alert"]').exists()).toBe(false);
  });

  it('refus du POST : role="alert", retour au bouton, aucune relecture', async () => {
    const spy = mockApi({
      'GET /api/me/ssh-key': () => json({ publicKey: null }),
      'POST /api/me/ssh-key': () => json({ error: 'VNL-SSH-002: refusé' }, 500),
    });
    const wrapper = mount(SshKeySection);
    await flush();

    await wrapper.get('[data-testid="ssh-create"]').trigger('click');
    await flush();

    expect(wrapper.find('[role="alert"]').exists()).toBe(true);
    expect(wrapper.text()).toContain('VNL-SSH-002');
    expect(wrapper.get('[data-testid="ssh-create"]').text()).toBe('Créer ma clé');
    // Aucune relecture en arrière-plan : la clé n'a jamais été demandée en POST.
    const before = getKeys(spy);
    await new Promise((r) => setTimeout(r, 50));
    expect(getKeys(spy)).toBe(before);
  });
});