// Contrat : ../shell/notifications.sdd (Scenario « couper un type » ; `Exposes`
// « NotificationMutes » : section de l'écran Compte — types notifiables (`listKinds`)
// avec un interrupteur « Recevoir », coupures par projet listées avec « Rétablir » ;
// `Must` : jetons de `theme.css` seulement, texte brut partout).
/// <reference types="node" />
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { enableAutoUnmount, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import NotificationMutes from './NotificationMutes.vue';

const SETTINGS_DIR = dirname(fileURLToPath(import.meta.url));

enableAutoUnmount(afterEach);

function json(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function noContent(): Response {
  return new Response(null, { status: 204 });
}

/** Type notifiable du catalogue (forme de la crate). */
const KIND = { name: 'workflow.run.finished', description: 'Fin d’un run de workflow' };

/** Coupure globale du type (forme de la crate ; `scope: null` = toutes les portées). */
const GLOBAL_MUTE = { id: 7, kind: 'workflow.run.finished', scope: null };

describe('NotificationMutes', () => {
  let fetchSpy: ReturnType<typeof vi.spyOn>;
  let routes: Record<string, () => Response>;

  beforeEach(() => {
    routes = {
      'GET /api/v1/notifications/kinds': () => json([KIND]),
    };
    fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
      const method = (init?.method ?? 'GET').toUpperCase();
      const url = typeof input === 'string' ? input : String(input);
      const route = routes[`${method} ${url.split('?')[0]}`];
      return route ? route() : json({ error: 'route inconnue' }, 404);
    });
  });

  afterEach(() => {
    fetchSpy.mockRestore();
  });

  async function flush(): Promise<void> {
    for (let i = 0; i < 8; i++) await new Promise((r) => setTimeout(r, 0));
  }

  async function mountMutes(): Promise<VueWrapper> {
    const wrapper = mount(NotificationMutes);
    await flush();
    return wrapper;
  }

  /** « MÉTHODE url » de chaque appel fetch, dans l'ordre (indexage typé — patrons de
   *  ./api/workflowsClient.spec.ts et du compteur de SettingsView.spec.ts). */
  function calls(): string[] {
    return fetchSpy.mock.calls.map((call: unknown[]) => {
      const init = call[1] as RequestInit | undefined;
      const method = init?.method ?? 'GET';
      return `${String(method).toUpperCase()} ${String(call[0]).split('?')[0]}`;
    });
  }

  // Scenario: couper un type
  it('Scenario: couper un type — addMute puis removeMute avec les bons arguments', async () => {
    // Les coupures suivent l'état du faux serveur : après la coupure, la liste rend la
    // coupure créée ; après le rétablissement, plus rien.
    let mutes: unknown[] = [];
    routes['GET /api/v1/notifications/mutes'] = () => json(mutes);
    routes['POST /api/v1/notifications/mutes'] = () => {
      mutes = [GLOBAL_MUTE];
      return json(GLOBAL_MUTE);
    };
    routes['DELETE /api/v1/notifications/mutes/7'] = () => {
      mutes = [];
      return noContent();
    };

    const wrapper = await mountMutes();

    // Le type reçu : l'interrupteur « Recevoir » est actif.
    expect(wrapper.text()).toContain('Recevoir');
    const box = wrapper.get('input[type="checkbox"]');
    expect((box.element as HTMLInputElement).checked).toBe(true);

    // Coupe : addMute({ kind }) — sans portée (toutes les portées), la clé est absente.
    await box.setValue(false);
    await flush();
    const post = fetchSpy.mock.calls.find((call: unknown[]) => {
      const url = String(call[0]).split('?')[0];
      const init = call[1] as RequestInit | undefined;
      return url === '/api/v1/notifications/mutes' && init?.method === 'POST';
    });
    expect(post, 'addMute appelé').toBeDefined();
    const body = JSON.parse(String((post?.[1] as RequestInit | undefined)?.body));
    expect(body).toEqual({ kind: 'workflow.run.finished' });
    expect('scope' in body).toBe(false);
    // L'état rendu suit le serveur : le type n'est plus reçu.
    expect((wrapper.get('input[type="checkbox"]').element as HTMLInputElement).checked).toBe(false);

    // Rétablit : removeMute(id de la coupure).
    await wrapper.get('input[type="checkbox"]').setValue(true);
    await flush();
    expect(calls()).toContain('DELETE /api/v1/notifications/mutes/7');
    expect((wrapper.get('input[type="checkbox"]').element as HTMLInputElement).checked).toBe(true);
  });

  it('les coupures par projet sont listées avec « Rétablir »', async () => {
    let mutes: unknown[] = [{ id: 9, kind: 'workflow.run.finished', scope: 'atelier' }];
    routes['GET /api/v1/notifications/mutes'] = () => json(mutes);
    routes['DELETE /api/v1/notifications/mutes/9'] = () => {
      mutes = [];
      return noContent();
    };

    const wrapper = await mountMutes();

    expect(wrapper.text()).toContain('Rétablir');
    expect(wrapper.text()).toContain('atelier');

    await wrapper.get('button.notif-mute-restore').trigger('click');
    await flush();
    expect(calls()).toContain('DELETE /api/v1/notifications/mutes/9');
  });

  it('Must : aucune couleur en dur (garde source)', () => {
    const source = readFileSync(join(SETTINGS_DIR, 'NotificationMutes.vue'), 'utf8');
    const HEX = /#[0-9a-fA-F]{3,8}\b/;
    expect(HEX.test(source)).toBe(false);
  });
});