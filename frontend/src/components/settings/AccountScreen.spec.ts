import { beforeEach, describe, expect, it, vi } from 'vitest';
import { mount } from '@vue/test-utils';
import AccountScreen from './AccountScreen.vue';

/**
 * Contrat : AccountScreen (écran « Compte » de SettingsView) — identité de l'utilisateur
 * et, depuis le lot 16, la section « Notifications » (`NotificationMutes`,
 * ./components/shell/notifications.sdd, `Exposes` « NotificationMutes »).
 */

function json(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

/** Faux serveur : chaque test déclare ses routes (`MÉTHODE url` → réponse). */
function mockApi(routes: Record<string, () => Response>): ReturnType<typeof vi.spyOn> {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
    const method = (init?.method ?? 'GET').toUpperCase();
    const url = typeof input === 'string' ? input : String(input);
    const route = routes[`${method} ${url.split('?')[0]}`];
    return route ? route() : json({ error: 'route inconnue' }, 404);
  });
}

async function flush(): Promise<void> {
  for (let i = 0; i < 8; i++) await new Promise((r) => setTimeout(r, 0));
}

beforeEach(() => {
  vi.restoreAllMocks();
});

describe('AccountScreen', () => {
  it('affiche email et k8s_owner_name quand présents', async () => {
    const fetchSpy = mockApi({
      'GET /api/me': () => json({ email: 'a@b.c', k8s_owner_name: 'owner-x' }),
      'GET /api/me/ssh-key': () => json({ publicKey: null }),
      'GET /api/v1/notifications/kinds': () => json([]),
      'GET /api/v1/notifications/mutes': () => json([]),
    });

    const wrapper = mount(AccountScreen);
    await flush();

    expect(wrapper.text()).toContain('a@b.c');
    expect(wrapper.text()).toContain('owner-x');
    expect(fetchSpy).toHaveBeenCalledWith('/api/me', expect.any(Object));
  });

  it("affiche un libellé d'absence quand k8s_owner_name est null", async () => {
    mockApi({
      'GET /api/me': () => json({ email: 'a@b.c', k8s_owner_name: null }),
      'GET /api/me/ssh-key': () => json({ publicKey: null }),
      'GET /api/v1/notifications/kinds': () => json([]),
      'GET /api/v1/notifications/mutes': () => json([]),
    });

    const wrapper = mount(AccountScreen);
    await flush();

    expect(wrapper.text()).toContain('a@b.c');
    expect(wrapper.text()).toContain('pas encore provisionné');
  });

  it("affiche le message d'erreur quand l'API répond 401", async () => {
    mockApi({
      'GET /api/me': () => json({ error: 'VNL-AUTH-001: Non autorisé' }, 401),
    });

    const wrapper = mount(AccountScreen);
    await flush();

    expect(wrapper.text()).toContain('VNL-AUTH-001');
    expect(wrapper.text()).not.toContain('a@b.c');
  });

  // Lot 16 : la section « Notifications » (NotificationMutes) est montée dans l'écran
  // Compte (notifications.sdd, `Exposes` « NotificationMutes »).
  it('monte la section Notifications (types notifiables et interrupteur « Recevoir »)', async () => {
    const fetchSpy = mockApi({
      'GET /api/me': () => json({ email: 'a@b.c', k8s_owner_name: 'owner-x' }),
      'GET /api/me/ssh-key': () => json({ publicKey: null }),
      'GET /api/v1/notifications/kinds': () =>
        json([{ name: 'workflow.run.finished', description: 'Fin d’un run de workflow' }]),
      'GET /api/v1/notifications/mutes': () => json([]),
    });

    const wrapper = mount(AccountScreen);
    await flush();

    expect(fetchSpy).toHaveBeenCalledWith('/api/v1/notifications/kinds', expect.any(Object));
    expect(wrapper.text()).toContain('workflow.run.finished');
    expect(wrapper.text()).toContain('Recevoir');
  });

  // frontend/src/frontend.sdd, Scenario « clé SSH au compte » (tâche 0.2.0) : la
  // section « Clé SSH » (SshKeySection) est montée dans l'écran, AVANT la section
  // « Notifications ».
  it('monte la section « Clé SSH » avant « Notifications »', async () => {
    mockApi({
      'GET /api/me': () => json({ email: 'a@b.c', k8s_owner_name: 'owner-x' }),
      'GET /api/me/ssh-key': () => json({ publicKey: null }),
      'GET /api/v1/notifications/kinds': () => json([]),
      'GET /api/v1/notifications/mutes': () => json([]),
    });

    const wrapper = mount(AccountScreen);
    await flush();

    expect(wrapper.text()).toContain('Clé SSH');
    expect(wrapper.get('[data-testid="ssh-create"]').text()).toBe('Créer ma clé');
    // Ordre : la section Clé SSH précède la section Notifications dans le DOM.
    const html = wrapper.element.innerHTML;
    expect(html.indexOf('Clé SSH')).toBeLessThan(html.indexOf('Notifications'));
  });

  it('Scenario: profil lisible — libellés et valeurs distincts, sous un titre', async () => {
    mockApi({
      'GET /api/me': () => json({ email: 'a@b.c', k8s_owner_name: 'owner-x' }),
      'GET /api/me/ssh-key': () => json({ publicKey: null }),
      'GET /api/v1/notifications/kinds': () => json([]),
      'GET /api/v1/notifications/mutes': () => json([]),
    });
    const wrapper = mount(AccountScreen);
    await new Promise((r) => setTimeout(r, 0));
    await wrapper.vm.$nextTick();

    const profile = wrapper.get('section[aria-label="Profil"]');
    expect(profile.get('h2').text()).toBe('Profil');
    expect(profile.findAll('dt').map((e) => e.text())).toEqual(['E-mail', 'Owner Kubernetes']);
    expect(profile.findAll('dd').map((e) => e.text())).toEqual(['a@b.c', 'owner-x']);
  });
});
