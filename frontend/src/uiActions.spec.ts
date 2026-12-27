import { createMemoryHistory, createRouter, type Router } from 'vue-router';
import { mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { DashboardView, Resolved, Widget } from '@vanyline/protocol';
import App from './App.vue';
import { routes } from './router';
import EphemeralOverlay from './components/EphemeralOverlay.vue';
import {
  declareUnsavedInput,
  handleHostEvent,
  installUiActions,
  useAssistantNavigation,
  useEphemeralDashboard,
} from './uiActions';

// Scénarios de uiActions.sdd — un test par Scenario, taggé par son titre.
// Les tests au niveau application montent la VRAIE App.vue sur les VRAIES routes
// (router.ts) avec un routeur mémoire : le tableau jetable et la notification
// « Ouvert par l'assistant » viennent du module (`./uiActions`), animé par
// `handleHostEvent` — exactement ce que `ContextChat` fait pour les événements
// d'hôte du flux en direct (test du flux réel dans ContextChat.spec.ts).

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

/** Page HTML de l'app (fallback SPA) : une URL erronée ne passe jamais pour un succès. */
const html = (): Response =>
  new Response('<!doctype html><html></html>', { status: 200, headers: { 'Content-Type': 'text/html' } });

/** `fetch` mocké : listes du rail, écran de réglages et reste par défaut ; le
 *  responder (méthode, url) prime sur les défauts. */
function setupFetch(respond?: (method: string, url: string) => Response | undefined) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
    const method = (init?.method ?? 'GET').toUpperCase();
    const url = typeof input === 'string' ? input : String(input);
    const res = respond?.(method, url);
    if (res !== undefined) return res;
    if (method === 'GET' && url === '/api/projects') return json([]);
    if (method === 'GET' && url === '/api/sandboxes') return json([]);
    if (method === 'GET' && url === '/api/v1/me') return json({ groups: [] });
    if (method === 'GET' && url.startsWith('/api/v1/lymaille_profiles')) {
      return json([{ id: 1, name: 'petit' }]);
    }
    return html();
  });
}

function widget(id: string, type: string, text?: string): Widget {
  return { id, type, config: text === undefined ? {} : { text }, x: 0, y: 0, w: 6, h: 4 };
}

function view(fields: Partial<DashboardView> & { widgets: Widget[] }): DashboardView {
  return {
    id: null,
    screen: 'project/foo',
    kind: 'default',
    title: 'Tableau',
    layout: { columns: 12 },
    ...fields,
  };
}

/** La charge de `dashboard.show` : un `DashboardDef` (`app/src/sessions/ui_module.sdd`)
 *  — titre, grille, widgets ; le navigateur le convertit en `DashboardView`. */
function def(fields: { title: string; widgets: Widget[]; columns?: number }): {
  title: string;
  layout: { columns: number };
  widgets: Widget[];
} {
  return { title: fields.title, layout: { columns: fields.columns ?? 12 }, widgets: fields.widgets };
}

const settle = async (rounds = 8): Promise<void> => {
  for (let i = 0; i < rounds; i += 1) await new Promise((resolve) => setTimeout(resolve, 0));
};

function testRouter(): Router {
  return createRouter({ history: createMemoryHistory(), routes });
}

/** Les retraits des déclarations faites par les tests : le registre du module est
 *  partagé entre les tests, chacun retire les siens (avant et après). */
const retraits: Array<() => void> = [];

/** Déclare une saisie non enregistrée (`declareUnsavedInput`) en retenant le retrait
 *  pour le nettoyage. */
function declarer(estModifie: boolean): () => void {
  const retirer = declareUnsavedInput(estModifie);
  retraits.push(retirer);
  return retirer;
}

function toutRetirer(): void {
  retraits.splice(0).forEach((retirer) => retirer());
}

/** Monte la vraie App sur les vraies routes, routeur installé dans le module. */
async function mountApp(start: string): Promise<{ wrapper: VueWrapper; router: Router }> {
  const router = testRouter();
  installUiActions(router);
  await router.push(start);
  await router.isReady();
  const wrapper = mount(App, { global: { plugins: [router] } });
  await settle();
  return { wrapper, router };
}

describe('uiActions', () => {
  beforeEach(() => {
    localStorage.clear();
    toutRetirer();
    useEphemeralDashboard().dismiss();
    useAssistantNavigation().goBack();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    toutRetirer();
  });

  // Scenario: navigation immédiate
  it('Scenario: navigation immédiate — un événement `navigate` change d\'écran sans clic, « Revenir » ramène à l\'accueil', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url.startsWith('/api/v1/dashboards/resolve')) {
        return json({ origin: 'default', dashboard: view({ widgets: [] }) } satisfies Resolved);
      }
      return undefined;
    });
    const { wrapper, router } = await mountApp('/');

    handleHostEvent({ kind: 'navigate', payload: { to: 'project', project: 'web' } });
    await settle();

    expect(router.currentRoute.value.name).toBe('project');
    expect(router.currentRoute.value.params.projectName).toBe('web');

    // La notification « Ouvert par l'assistant » avec « Revenir ».
    const notification = wrapper.get('[data-test="assistant-notification"]');
    expect(notification.text()).toContain("Ouvert par l'assistant");
    await wrapper.get('[data-test="btn-revenir"]').trigger('click');
    await settle();

    expect(router.currentRoute.value.name).toBe('home');
    expect(router.currentRoute.value.path).toBe('/');
    expect(wrapper.find('[data-test="assistant-notification"]').exists()).toBe(false);
  });

  // Scenario: saisie non enregistrée
  it('Scenario: saisie non enregistrée — un refus annule la navigation, la route ne change pas', async () => {
    const router = testRouter();
    installUiActions(router);
    await router.push('/');
    await router.isReady();

    declarer(true);
    const confirmSpy = vi.spyOn(window, 'confirm').mockReturnValue(false);

    handleHostEvent({ kind: 'navigate', payload: { to: 'settings' } });
    await settle();

    expect(router.currentRoute.value.name).toBe('home');
    expect(confirmSpy).toHaveBeenCalledTimes(1);
  });

  it('Scenario: saisie non enregistrée — sans saisie déclarée, aucune confirmation et la navigation passe', async () => {
    const router = testRouter();
    installUiActions(router);
    await router.push('/');
    await router.isReady();

    const confirmSpy = vi.spyOn(window, 'confirm');

    handleHostEvent({ kind: 'navigate', payload: { to: 'settings' } });
    await settle();

    expect(confirmSpy).not.toHaveBeenCalled();
    expect(router.currentRoute.value.name).toBe('settings');

    // Nettoyage : « Revenir » retire la notification (état du module partagé).
    useAssistantNavigation().goBack();
    await settle();
  });

  // Scenario: plusieurs écrans déclarent leur saisie
  it('Scenario: plusieurs écrans déclarent leur saisie — au moins un déclarant vrai : la confirmation est demandée ; tous retirés : navigation directe', async () => {
    const router = testRouter();
    installUiActions(router);
    await router.push('/');
    await router.isReady();

    declarer(false); // un écran sans saisie ne compte jamais
    const vrai = declarer(true); // un écran avec une saisie non enregistrée
    const confirmSpy = vi.spyOn(window, 'confirm').mockReturnValue(false);

    handleHostEvent({ kind: 'navigate', payload: { to: 'settings' } });
    await settle();

    expect(confirmSpy).toHaveBeenCalledTimes(1);
    expect(router.currentRoute.value.name).toBe('home'); // refus : la route ne change pas

    // Le déclarant vrai est retiré : plus aucun déclarant vrai, navigation directe.
    vrai();
    handleHostEvent({ kind: 'navigate', payload: { to: 'settings' } });
    await settle();

    expect(confirmSpy).toHaveBeenCalledTimes(1); // aucune nouvelle confirmation
    expect(router.currentRoute.value.name).toBe('settings');

    // Nettoyage : « Revenir » retire la notification (état du module partagé).
    useAssistantNavigation().goBack();
    await settle();
  });

  it('Scenario: plusieurs écrans déclarent leur saisie — aucun déclarant vrai : navigation directe sans confirmation', async () => {
    const router = testRouter();
    installUiActions(router);
    await router.push('/');
    await router.isReady();

    declarer(false); // déclarer « non modifié » ne bloque jamais
    const confirmSpy = vi.spyOn(window, 'confirm');

    handleHostEvent({ kind: 'navigate', payload: { to: 'settings' } });
    await settle();

    expect(confirmSpy).not.toHaveBeenCalled();
    expect(router.currentRoute.value.name).toBe('settings');

    // Nettoyage : « Revenir » retire la notification (état du module partagé).
    useAssistantNavigation().goBack();
    await settle();
  });

  // Scenario: plusieurs écrans déclarent leur saisie — chaîne RÉELLE : la racine fournit
  // le port sous `vanyline.unsavedInput`, la VRAIE coque de configuration (liste,
  // formulaire d'agent, client REST) se déclare, et un `navigate` reçu par le VRAI
  // `handleHostEvent` demande confirmation. Seul `fetch` est mocké.
  it('Scenario: plusieurs écrans déclarent leur saisie — un formulaire entamé de /settings demande confirmation sur navigate', async () => {
    const paged = (items: unknown[]): unknown => ({
      items,
      page: 1,
      per_page: 100,
      total_items: items.length,
      total_pages: 1,
    });
    setupFetch((method, url) => {
      const base = url.split('?')[0];
      if (method === 'GET' && base === '/api/v1/lymaille_agents') {
        return json(
          paged([
            {
              id: 1,
              agent_id: 'mine',
              kind: 'work',
              profile: 'default',
              definition: { id: 'mine', kind: 'work', profile: 'default' },
              created_at: '2026-12-01T00:00:00Z',
            },
          ]),
        );
      }
      if (
        method === 'GET' &&
        (base === '/api/v1/lymaille_toolsets' ||
          base === '/api/v1/lymaille_catalog_toolsets' ||
          base === '/api/v1/lymaille_catalog_agents')
      ) {
        return json(paged([]));
      }
      return undefined;
    });
    const { wrapper, router } = await mountApp('/settings');

    // Ouvrir la liste « Agents » puis une ligne : le formulaire d'agent.
    await wrapper.get('[data-screen="res:lymaille_agents"]').trigger('click');
    await settle();
    await wrapper.get('[data-testid="edit"]').trigger('click');
    await settle();

    // Un champ modifié : la coque se déclare auprès du port fourni par la racine.
    await wrapper.get('#agent-prompt').setValue('saisie non enregistrée');
    await settle();

    const confirmSpy = vi.spyOn(window, 'confirm').mockReturnValue(false);
    handleHostEvent({ kind: 'navigate', payload: { to: 'home' } });
    await settle();

    expect(confirmSpy).toHaveBeenCalledTimes(1);
    expect(router.currentRoute.value.name).toBe('settings'); // refus : on reste sur l'écran

    // Annuler le formulaire : la déclaration est retirée, la navigation passe sans
    // confirmation.
    await wrapper.get('[data-testid="cancel"]').trigger('click');
    await settle();
    handleHostEvent({ kind: 'navigate', payload: { to: 'home' } });
    await settle();

    expect(confirmSpy).toHaveBeenCalledTimes(1); // pas de nouvelle confirmation
    expect(router.currentRoute.value.name).toBe('home');

    // Nettoyage : « Revenir » retire la notification (état du module partagé).
    useAssistantNavigation().goBack();
    await settle();
  });

  // Scenario: tableau sur un écran de tableau
  it('Scenario: tableau sur un écran de tableau — le tableau jetable le rend, aucune superposition n\'apparaît', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url.startsWith('/api/v1/dashboards/resolve')) {
        return json({
          origin: 'default',
          dashboard: view({ title: 'Projet demo', widgets: [widget('m', 'markdown', 'note écran')] }),
        } satisfies Resolved);
      }
      return undefined;
    });
    const { wrapper } = await mountApp('/p/demo');
    expect(wrapper.text()).toContain('note écran');

    handleHostEvent({
      kind: 'dashboard.show',
      payload: def({ title: 'Tableau jetable', widgets: [widget('e', 'markdown', 'note éphémère')] }),
    });
    await settle();

    expect(wrapper.text()).toContain('note éphémère');
    expect(wrapper.text()).not.toContain('note écran');
    // Rendu par l'écran à la place de ses widgets (« Revenir au tableau »).
    expect(wrapper.find('[data-test="ephemeral-bar"]').exists()).toBe(true);
    // Aucune superposition : cet écran EST un tableau.
    expect(wrapper.find('[data-test="ephemeral-overlay"]').exists()).toBe(false);

    // « Revenir au tableau » : le tableau de l'écran revient, le jetable a disparu.
    await wrapper.get('[data-test="btn-back-dashboard"]').trigger('click');
    await settle();
    expect(wrapper.text()).not.toContain('note éphémère');
    expect(wrapper.text()).toContain('note écran');
  });

  // Scenario: tableau sur les paramètres
  it('Scenario: tableau sur les paramètres — la superposition s\'affiche puis disparaît, sans requête d\'écriture', async () => {
    const spy = setupFetch();
    const { wrapper } = await mountApp('/settings');
    // Garde anti-vacuité : les paramètres ne sont pas un écran de tableau.
    expect(wrapper.find('[data-test="dashboard-screen"]').exists()).toBe(false);

    const callsBefore = spy.mock.calls.length;
    handleHostEvent({
      kind: 'dashboard.show',
      payload: def({ title: 'Tableau jetable', widgets: [widget('e', 'markdown', 'note éphémère')] }),
    });
    await settle();

    const overlay = wrapper.get('[data-test="ephemeral-overlay"]');
    expect(overlay.text()).toContain('Tableau jetable');
    expect(overlay.text()).toContain('note éphémère');

    // Aucune requête d'écriture après le dépôt : le tableau n'est jamais stocké.
    const after = spy.mock.calls.slice(callsBefore);
    expect(after.every(([, init]) => (init?.method ?? 'GET') === 'GET')).toBe(true);

    await overlay.get('[data-test="btn-close-ephemeral"]').trigger('click');
    await settle();
    expect(wrapper.find('[data-test="ephemeral-overlay"]').exists()).toBe(false);
  });

  // Scenario: charge mal formée
  it('Scenario: charge mal formée — un `navigate` sans `to` ne fait rien, avec un avertissement sans contenu', async () => {
    const warnSpy = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const router = testRouter();
    installUiActions(router);
    await router.push('/');
    await router.isReady();

    handleHostEvent({ kind: 'navigate', payload: {} });
    await settle();
    expect(router.currentRoute.value.name).toBe('home');

    // Une destination libre (URL) n'est jamais ouverte : énumération fermée.
    handleHostEvent({ kind: 'navigate', payload: { to: 'https://exemple.invalid' } });
    await settle();
    expect(router.currentRoute.value.name).toBe('home');

    expect(warnSpy).toHaveBeenCalled();
    for (const call of warnSpy.mock.calls) {
      expect(String(call[0])).not.toContain('exemple.invalid');
    }
  });

  it('Scenario: charge mal formée — un `dashboard.show` mal formé ne dépose rien', () => {
    const warnSpy = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const { dashboard } = useEphemeralDashboard();

    handleHostEvent({ kind: 'dashboard.show', payload: { title: 'Sans widgets' } });
    handleHostEvent({ kind: 'dashboard.show', payload: 'texte' });

    expect(dashboard.value).toBeNull();
    expect(warnSpy).toHaveBeenCalledTimes(2);
  });

  it('un kind inconnu est ignoré, avec un avertissement au journal sans le contenu', async () => {
    const warnSpy = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const router = testRouter();
    installUiActions(router);
    await router.push('/');
    await router.isReady();

    handleHostEvent({ kind: 'truc', payload: { secret: 'valeur' } });
    await settle();

    expect(router.currentRoute.value.name).toBe('home');
    expect(warnSpy).toHaveBeenCalledTimes(1);
    expect(String(warnSpy.mock.calls[0]?.[0])).not.toContain('valeur');
  });

  // --- Contrat du module (Handles de uiActions.sdd) -------------------------------

  it('useEphemeralDashboard : un seul tableau, le dernier reçu ; dismiss le retire', () => {
    const { dashboard, dismiss } = useEphemeralDashboard();

    handleHostEvent({ kind: 'dashboard.show', payload: def({ title: 'Premier', widgets: [] }) });
    handleHostEvent({ kind: 'dashboard.show', payload: def({ title: 'Dernier', widgets: [] }) });
    expect(dashboard.value?.title).toBe('Dernier');

    dismiss();
    expect(dashboard.value).toBeNull();
  });

  it('le tableau jetable disparaît au changement de route et n\'est jamais stocké', async () => {
    const spy = setupFetch();
    const router = testRouter();
    installUiActions(router);
    await router.push('/');
    await router.isReady();
    const { dashboard } = useEphemeralDashboard();

    const callsBefore = spy.mock.calls.length;
    handleHostEvent({ kind: 'dashboard.show', payload: def({ title: 'Jettable', widgets: [] }) });

    // Jamais stocké : aucune requête émise par le dépôt, rien dans localStorage.
    expect(spy.mock.calls.length).toBe(callsBefore);
    expect(localStorage.length).toBe(0);
    expect(dashboard.value).not.toBeNull();

    await router.push('/settings');
    await settle();
    expect(dashboard.value).toBeNull();
  });

  it('EphemeralOverlay : rend le tableau par-dessus l\'écran et « Fermer » émet close', async () => {
    const router = testRouter();
    await router.push('/settings');
    await router.isReady();

    const wrapper = mount(EphemeralOverlay, {
      props: {
        dashboard: view({
          kind: 'ephemeral',
          title: 'Tableau jetable',
          widgets: [widget('e', 'markdown', 'note éphémère')],
        }),
      },
      global: { plugins: [router] },
    });

    expect(wrapper.text()).toContain('Tableau jetable');
    expect(wrapper.text()).toContain('note éphémère');
    await wrapper.get('[data-test="btn-close-ephemeral"]').trigger('click');
    expect(wrapper.emitted('close')).toHaveLength(1);
  });
});
// Scenario: la liste de tâches ne fait pas de bruit
describe('todo_changed', () => {
  it('est ignoré sans avertissement', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    handleHostEvent({ kind: 'todo_changed', payload: undefined });
    expect(warn).not.toHaveBeenCalled();
    warn.mockRestore();
  });
});
