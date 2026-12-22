// Contrat : ./notifications.sdd (Scenario « compteur de la cloche » ; `Exposes`
// « NotificationsBell » : badge, aria-label, ouverture de `/notifications` ; `Must` :
// `stop()` à la déconnexion, tokens de `theme.css` seulement).
/// <reference types="node" />
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createMemoryHistory, createRouter, type Router } from 'vue-router';
import { enableAutoUnmount, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import NotificationsBell from './NotificationsBell.vue';

const SHELL_DIR = dirname(fileURLToPath(import.meta.url));

enableAutoUnmount(afterEach);

function jsonResponse(body: unknown): Response {
  return new Response(JSON.stringify(body), {
    status: 200,
    headers: { 'Content-Type': 'application/json' },
  });
}

describe('NotificationsBell', () => {
  let fetchSpy: ReturnType<typeof vi.spyOn>;
  /** Compteurs servis par le faux serveur (modifiés par chaque test avant le montage). */
  let counts = { unread: 0, unread_groups: 0 };

  beforeEach(() => {
    vi.useFakeTimers();
    counts = { unread: 0, unread_groups: 0 };
    fetchSpy = vi.spyOn(globalThis, 'fetch');
    fetchSpy.mockReset();
    fetchSpy.mockImplementation(async () => jsonResponse(counts));
  });

  afterEach(() => {
    fetchSpy.mockRestore();
    vi.useRealTimers();
  });

  /** Monte la cloche ; la route `/notifications` est déclarée ici pour le test (la vraie
   *  route vient au lot 16 — `router.sdd`) ; l'interrogation du montage est flushée. */
  async function mountBell(unread: number): Promise<{ wrapper: VueWrapper; router: Router }> {
    counts = { unread, unread_groups: unread };
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/', name: 'home', component: { template: '<div>Accueil</div>' } },
        { path: '/notifications', name: 'notifications', component: { template: '<div>Notifications</div>' } },
      ],
    });
    const wrapper = mount(NotificationsBell, { global: { plugins: [router] } });
    await router.isReady();
    await vi.advanceTimersByTimeAsync(0);
    return { wrapper, router };
  }

  describe('compteur de la cloche', () => {
    it('3 non lues : le badge dit 3 et l\'aria-label contient « 3 »', async () => {
      const { wrapper } = await mountBell(3);

      const bell = wrapper.get('button[aria-label^="Notifications"]');
      expect(bell.get('.notif-bell-badge').text()).toBe('3');
      expect(bell.attributes('aria-label')).toContain('3');
    });

    it('à 0, aucun badge', async () => {
      const { wrapper } = await mountBell(0);

      const bell = wrapper.get('button[aria-label^="Notifications"]');
      expect(bell.find('.notif-bell-badge').exists()).toBe(false);
      expect(bell.attributes('aria-label')).toBe('Notifications');
    });

    it('à 120, le badge dit « 99+ »', async () => {
      const { wrapper } = await mountBell(120);

      const bell = wrapper.get('button[aria-label^="Notifications"]');
      expect(bell.get('.notif-bell-badge').text()).toBe('99+');
    });
  });

  describe('ouverture', () => {
    it('un clic ouvre /notifications', async () => {
      const { wrapper, router } = await mountBell(1);

      await wrapper.get('button').trigger('click');
      await vi.waitFor(() => expect(router.currentRoute.value.path).toBe('/notifications'));
    });
  });

  describe('cycle de vie', () => {
    it('le démontage de la cloche arrête l\'interrogation (stop() à la déconnexion)', async () => {
      const { wrapper } = await mountBell(2);
      expect(fetchSpy).toHaveBeenCalledTimes(1); // interrogation du montage

      wrapper.unmount();
      await vi.advanceTimersByTimeAsync(90_000);
      expect(fetchSpy).toHaveBeenCalledTimes(1); // plus aucune interrogation
    });
  });

  describe('jetons (Must)', () => {
    it('aucune couleur en dur : le source n\'a pas de couleur hexadécimale', () => {
      const source = readFileSync(join(SHELL_DIR, 'NotificationsBell.vue'), 'utf8');
      const HEX = /#[0-9a-fA-F]{3,8}\b/;
      expect(HEX.test(source)).toBe(false);
      expect(source).toMatch(/var\(--err\)/); // le badge (état) vient des jetons
    });
  });
});