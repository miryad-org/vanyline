import { defineComponent, h } from 'vue';
import { mount } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import WorkflowsWidget from './WorkflowsWidget.vue';
import { provideDashboardData, type DashboardContext } from '../useDashboardData';

// Scenarios de WorkflowsWidget.sdd. Le widget réutilise WorkflowList / LaunchDialog /
// WorkflowEditor, mais la LISTE passe par `useDashboardData` (client adapté) ; monté sous
// un hôte qui fournit le store, branché sur un `fetch` mocké imitant l'app.

type Responder = (method: string, url: string, init?: RequestInit) => Response | undefined;

function setupFetch(respond: Responder) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
    const method = (init?.method ?? 'GET').toUpperCase();
    const url = typeof input === 'string' ? input : String(input);
    const res = respond(method, url, init);
    if (res !== undefined) return res;
    return new Response('<!doctype html><html></html>', {
      status: 200,
      headers: { 'Content-Type': 'text/html' },
    });
  });
}

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

const settle = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

/** Monte le widget sous un hôte qui fournit les données du tableau (racine d'écran).
 *  Le contexte est transmis en props, comme le fait `WidgetFrame` (câblage). */
function mountWidget(context: DashboardContext = {}) {
  const Host = defineComponent({
    setup() {
      provideDashboardData(context);
      return () => h(WorkflowsWidget, { config: {}, project: context.project, sandbox: context.sandbox });
    },
  });
  return mount(Host);
}

function workflow(id: number, name: string, scope: 'project' | 'sandbox') {
  return { id, name, scope, kinds: ['agent'], steps_count: 1 };
}

function sandbox(name: string, project: string, phase: string) {
  return { metadata: { name }, spec: { project, branch: 'main' }, status: { phase } };
}

afterEach(() => {
  vi.restoreAllMocks();
  for (const dialog of document.body.querySelectorAll('[role="dialog"]')) dialog.remove();
});

describe('WorkflowsWidget', () => {
  it('Scenario: liste avec portée — deux workflows (projet et sandbox), deux entrées avec leur portée', async () => {
    const spy = setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects/demo/workflows') {
        return json([workflow(1, 'wf-projet', 'project'), workflow(2, 'wf-sandbox', 'sandbox')]);
      }
      return undefined;
    });

    const wrapper = mountWidget({ project: 'demo' });
    await settle();

    const cartes = wrapper.findAll('.wf-card');
    expect(cartes).toHaveLength(2);
    const texte = cartes.map((c) => c.text()).join('\n');
    expect(texte).toContain('wf-projet');
    expect(texte).toContain('wf-sandbox');
    expect(texte).toContain('Portée : projet');
    expect(texte).toContain('Portée : sandbox');
    // La liste vient du store partagé : une seule lecture de la clé.
    expect(spy.mock.calls.filter(([url]) => url === '/api/projects/demo/workflows')).toHaveLength(1);
    // Jamais le contenu d'un script dans la liste (les kinds sont des libellés).
    expect(wrapper.text()).not.toContain('script');
  });

  it('Scenario: lancement d\'un workflow de sandbox — seule la sandbox Running est proposée, puis la requête de lancement', async () => {
    const spy = setupFetch((method, url, _init) => {
      if (method === 'GET' && url === '/api/projects/demo/workflows') {
        return json([workflow(2, 'wf-sandbox', 'sandbox')]);
      }
      if (method === 'GET' && url === '/api/sandboxes') {
        return json([sandbox('sb1', 'demo', 'Running'), sandbox('sb2', 'demo', 'Suspended')]);
      }
      if (method === 'POST' && url === '/api/projects/demo/workflows/2/runs') {
        return json({ run_id: 'r1', invocation_id: 'inv-1' }, 202);
      }
      return undefined;
    });

    const wrapper = mountWidget({ project: 'demo' });
    await settle();

    // Le bouton « Lancer » de la carte du workflow de sandbox.
    const lancer = wrapper.findAll('.wf-card button').find((b) => b.text() === 'Lancer');
    expect(lancer).toBeDefined();
    await lancer!.trigger('click');
    await settle();

    const dialog = document.querySelector('[role="dialog"]');
    expect(dialog).toBeTruthy();
    // Seule la sandbox Running est proposée.
    const options = dialog!.querySelectorAll('select option');
    expect(options).toHaveLength(1);
    expect(options[0]!.textContent).toBe('sb1');

    await (dialog!.querySelector('.btn-primary') as HTMLElement).click();
    await settle();

    expect(spy.mock.calls.some(([url]) => url === '/api/projects/demo/workflows/2/runs')).toBe(true);
    const lancement = spy.mock.calls.find(([url]) => url === '/api/projects/demo/workflows/2/runs');
    expect(JSON.parse(String(lancement?.[1]?.body ?? '{}'))).toEqual({ sandbox: 'sb1' });
  });

  it('Scenario: aucune sandbox démarrée — l\'action est désactivée avec une explication', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects/demo/workflows') {
        return json([workflow(2, 'wf-sandbox', 'sandbox')]);
      }
      if (method === 'GET' && url === '/api/sandboxes') {
        return json([sandbox('sb2', 'demo', 'Suspended')]);
      }
      return undefined;
    });

    const wrapper = mountWidget({ project: 'demo' });
    await settle();

    const lancer = wrapper.findAll('.wf-card button').find((b) => b.text() === 'Lancer');
    expect(lancer).toBeDefined();
    await lancer!.trigger('click');
    await settle();

    const dialog = document.querySelector('[role="dialog"]');
    expect(dialog).toBeTruthy();
    // Aucune sandbox proposée ; l'action est désactivée AVEC explication.
    expect(dialog!.querySelectorAll('select option')).toHaveLength(0);
    expect(dialog!.querySelector('.btn-primary')!.hasAttribute('disabled')).toBe(true);
    expect(dialog!.textContent).toContain("Aucune sandbox en cours d'exécution");
  });

  it('Scenario: lancement sur cette sandbox — écran de sb1 (Running) : aucun choix de sandbox, la requête vise sb1', async () => {
    const spy = setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects/demo/workflows') {
        return json([workflow(2, 'wf-sandbox', 'sandbox')]);
      }
      if (method === 'GET' && url === '/api/sandboxes') {
        // Une AUTRE sandbox Running du projet : sans `fixed-sandbox`, elle serait proposée.
        return json([sandbox('sb1', 'demo', 'Running'), sandbox('sb2', 'demo', 'Running')]);
      }
      if (method === 'POST' && url === '/api/projects/demo/workflows/2/runs') {
        return json({ run_id: 'r1', invocation_id: 'inv-1' }, 202);
      }
      return undefined;
    });

    // Écran de la sandbox sb1 : le widget reçoit le contexte sandbox.
    const wrapper = mountWidget({ project: 'demo', sandbox: 'sb1' });
    await settle();

    const lancer = wrapper.findAll('.wf-card button').find((b) => b.text() === 'Lancer');
    expect(lancer).toBeDefined();
    await lancer!.trigger('click');
    await settle();

    const dialog = document.querySelector('[role="dialog"]');
    expect(dialog).toBeTruthy();
    // Aucun choix de sandbox n'est proposé : la sandbox de l'écran est imposée.
    expect(dialog!.querySelectorAll('select')).toHaveLength(0);
    expect(dialog!.textContent).toContain('Sandbox : sb1');

    await (dialog!.querySelector('.btn-primary') as HTMLElement).click();
    await settle();

    // La requête de lancement vise sb1 (jamais l'autre sandbox).
    expect(spy.mock.calls.some(([url]) => url === '/api/projects/demo/workflows/2/runs')).toBe(true);
    const lancement = spy.mock.calls.find(([url]) => url === '/api/projects/demo/workflows/2/runs');
    expect(JSON.parse(String(lancement?.[1]?.body ?? '{}'))).toEqual({ sandbox: 'sb1' });
  });

  it('Écran sandbox, sandbox pas Running — le lancement est bloqué avec une explication', async () => {
    const spy = setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/projects/demo/workflows') {
        return json([workflow(2, 'wf-sandbox', 'sandbox')]);
      }
      if (method === 'GET' && url === '/api/sandboxes') {
        return json([sandbox('sb1', 'demo', 'Suspended')]);
      }
      return undefined;
    });

    const wrapper = mountWidget({ project: 'demo', sandbox: 'sb1' });
    await settle();

    const lancer = wrapper.findAll('.wf-card button').find((b) => b.text() === 'Lancer');
    expect(lancer).toBeDefined();
    await lancer!.trigger('click');
    await settle();

    // La sandbox de l'écran n'est pas Running : pas de dialog, une explication visible.
    expect(document.querySelector('[role="dialog"]')).toBeNull();
    expect(wrapper.get('[data-test="launch-blocked"]').text()).toContain('Running');
    expect(spy.mock.calls.some(([, url]) => String(url).includes('/runs'))).toBe(false);
  });

  it('Scenario: moteur indisponible — le 503 rend « Moteur de workflow indisponible », sans erreur brute', async () => {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/projects/demo/workflows'
        ? json({ error: 'VNL-WKF-002: moteur de workflow non configuré' }, 503)
        : undefined,
    );

    const wrapper = mountWidget({ project: 'demo' });
    await settle();

    expect(wrapper.text()).toContain('Moteur de workflow indisponible');
    expect(wrapper.text()).not.toContain('VNL-WKF-002');
    expect(wrapper.text()).not.toContain('503');
  });

  it('Scenario: en-tête et vide du bloc — en-tête « Workflows » avec « + », vide en UNE ligne discrète, filtre de portée caché sans workflow', async () => {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/projects/demo/workflows' ? json([]) : undefined,
    );

    const wrapper = mountWidget({ project: 'demo' });
    await settle();

    // En-tête « Workflows » (WidgetHeader) avec son action d'ajout en bouton « + »
    // nommé par aria-label et title.
    const header = wrapper.get('header.widget-header');
    expect(header.text()).toContain('Workflows');
    const add = header.get('button.widget-header__add');
    expect(add.text()).toBe('+');
    expect(add.attributes('aria-label')).toBeTruthy();
    expect(add.attributes('title')).toBeTruthy();

    // Le vide tient en UNE ligne discrète, sans grand cadre : un simple texte muet.
    const vide = wrapper.get('[data-test="wf-empty"]');
    expect(vide.text()).toBe('Aucun workflow.');

    // Les filtres de portée ne sont affichés que s'il existe au moins un workflow.
    expect(wrapper.find('[role="group"][aria-label="Filtrer par portée"]').exists()).toBe(false);
  });

  it('Scenario: en-tête et vide du bloc — le « + » ouvre l\'éditeur ; le filtre de portée apparaît dès qu\'il existe un workflow', async () => {
    setupFetch((method, url) =>
      method === 'GET' && url === '/api/projects/demo/workflows'
        ? json([workflow(1, 'wf-projet', 'project')])
        : undefined,
    );

    const wrapper = mountWidget({ project: 'demo' });
    await settle();

    // Au moins un workflow : le filtre de portée est affiché.
    expect(wrapper.find('[role="group"][aria-label="Filtrer par portée"]').exists()).toBe(true);

    // L'action d'ajout de l'en-tête ouvre l'éditeur (comme l'ancien « Nouveau workflow »).
    await wrapper.get('header.widget-header button.widget-header__add').trigger('click');
    await settle();
    expect(document.querySelector('[role="dialog"]')).toBeTruthy();
  });
});