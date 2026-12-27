import { afterEach, describe, expect, it, vi } from 'vitest';
import { flushPromises, mount } from '@vue/test-utils';
import type { RunResponse } from '@vanyline/protocol';
import ScriptedWidget from './ScriptedWidget.vue';

// Scenarios de ScriptedWidget.sdd (partie composant ; le client HTTP est couvert par
// widgetsClient.spec.ts). Le VRAI widgetsClient et le VRAI client HTTP tournent ; seul
// globalThis.fetch est mocké, à la place du serveur (miryad-core
// `src/dashboards/routes.rs`). Les composants de rendu (ChartWidget, TimeSeriesWidget) sont
// remplacés par des stubs qui enregistrent leurs props : on vérifie l'acheminement de la
// sortie, pas leur rendu.

vi.mock('./ChartWidget.vue', async () => {
  const { defineComponent, h } = await import('vue');
  return {
    default: defineComponent({
      name: 'ChartStub',
      props: { kind: { type: String, required: true }, config: { required: true } },
      setup: (props) => () =>
        h('div', {
          'data-test': 'chart-stub',
          'data-kind': props.kind,
          'data-config': JSON.stringify(props.config),
        }),
    }),
  };
});

vi.mock('./TimeSeriesWidget.vue', async () => {
  const { defineComponent, h } = await import('vue');
  return {
    default: defineComponent({
      name: 'TimeSeriesStub',
      props: { config: { required: true } },
      setup: (props) => () =>
        h('div', { 'data-test': 'timeseries-stub', 'data-config': JSON.stringify(props.config) }),
    }),
  };
});

type Responder = (method: string, url: string, body?: string) => Response | undefined;

/** Mock de `fetch` imitant le VRAI serveur : POST /api/v1/dashboards/widgets/run, le reste en HTML 200. */
function setupFetch(respond: Responder) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
    const method = (init?.method ?? 'GET').toUpperCase();
    const url = typeof input === 'string' ? input : String(input);
    const res = respond(method, url, init?.body !== undefined ? String(init.body) : undefined);
    if (res !== undefined) return res;
    return new Response('<!doctype html><html></html>', {
      status: 200,
      headers: { 'Content-Type': 'text/html' },
    });
  });
}

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

// Le serveur rend `duration_ms` (u64) en NOMBRE JSON — le type généré (ts-rs) le mappe en
// `bigint` : écart type/fil signalé au rapport. Les corps de mock imitent le FIL : nombre.
const readyBar = {
  status: 'ready',
  output: { type: 'bar', config: { data: [{ label: 'ok', value: 0.93 }] } },
  computed_at: '2026-12-11T10:00:00Z',
  duration_ms: 120,
  cached: true,
};

/** fetch qui ne se résout qu'à l'annulation, comme le vrai fetch avec AbortSignal. */
function setupPendingFetch(onSignal: (signal: AbortSignal | null | undefined) => void) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(
    (_url: unknown, init?: RequestInit) =>
      new Promise<Response>((_resolve, reject) => {
        onSignal(init?.signal);
        init?.signal?.addEventListener(
          'abort',
          () => reject(new DOMException('The user aborted a request.', 'AbortError')),
          { once: true },
        );
      }),
  );
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('ScriptedWidget', () => {
  it("Scenario: prêt puis actualiser — le graphique et l'ancienneté, puis une requête avec refresh: true", async () => {
    const corps: Array<Record<string, unknown>> = [];
    setupFetch((method, url, body) => {
      if (method === 'POST' && url === '/api/v1/dashboards/widgets/run') {
        corps.push(JSON.parse(String(body)) as Record<string, unknown>);
        return json(corps.length === 1 ? readyBar : { ...readyBar, cached: false });
      }
      return undefined;
    });

    const wrapper = mount(ScriptedWidget, {
      props: { dashboard: 7, id: 'w1', config: { script: '40 + 2', ttl_secs: 60 } },
    });
    await vi.waitFor(() => expect(wrapper.find('[data-test="chart-stub"]').exists()).toBe(true), {
      timeout: 10_000,
    });

    // La sortie `bar` est rendue par ChartWidget.
    const stub = wrapper.get('[data-test="chart-stub"]');
    expect(stub.attributes('data-kind')).toBe('bar');
    expect(stub.attributes('data-config')).toContain('"ok"');

    // L'ancienneté (computed_at) et la durée du dernier calcul.
    const meta = wrapper.get('[data-test="scripted-meta"]');
    expect(meta.text()).toContain('2026-12-11T10:00:00Z');
    expect(meta.text()).toContain('120');

    // « Actualiser » : une requête avec refresh: true.
    await wrapper.get('[data-test="scripted-refresh"]').trigger('click');
    await vi.waitFor(() => expect(corps).toHaveLength(2), { timeout: 10_000 });
    expect(corps[1]).toMatchObject({ dashboard: 7, widget: 'w1', refresh: true });
  });

  it("Scenario: en cours puis interrompre — la requête est annulée, aucun résultat partiel, retour à l'état précédent", async () => {
    let phase = 0;
    let signal: AbortSignal | null | undefined;
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (_url: unknown, init?: RequestInit) => {
      phase += 1;
      if (phase === 1) return json(readyBar); // premier appel : prêt immédiatement.
      signal = init?.signal; // appel suivant : lent, annulable.
      return new Promise<Response>((_resolve, reject) => {
        init?.signal?.addEventListener(
          'abort',
          () => reject(new DOMException('The user aborted a request.', 'AbortError')),
          { once: true },
        );
      });
    });

    const wrapper = mount(ScriptedWidget, { props: { dashboard: 7, id: 'w1' } });
    await vi.waitFor(() => expect(wrapper.find('[data-test="chart-stub"]').exists()).toBe(true), {
      timeout: 10_000,
    });

    // Relancement lent : état « en cours » avec indicateur et « Interrompre ».
    await wrapper.get('[data-test="scripted-refresh"]').trigger('click');
    await vi.waitFor(() => expect(wrapper.find('[data-test="scripted-loading"]').exists()).toBe(true), {
      timeout: 10_000,
    });
    expect(wrapper.text()).toContain('Interrompre');

    // Interruption : la requête est annulée.
    await wrapper.get('[data-test="scripted-interrupt"]').trigger('click');
    await vi.waitFor(() => expect(signal?.aborted).toBe(true), { timeout: 10_000 });

    // Retour à l'état précédent : l'ancien résultat (prêt), aucun résultat partiel.
    await vi.waitFor(() => expect(wrapper.find('[data-test="scripted-ready"]').exists()).toBe(true), {
      timeout: 10_000,
    });
    expect(wrapper.find('[data-test="chart-stub"]').exists()).toBe(true);
  });

  it('interruption d\'une première exécution : aucun résultat partiel, échec relançable (AC-8)', async () => {
    let signal: AbortSignal | null | undefined;
    setupPendingFetch((s) => {
      signal = s;
    });

    const wrapper = mount(ScriptedWidget, { props: { dashboard: 7, id: 'w1' } });
    await vi.waitFor(() => expect(wrapper.find('[data-test="scripted-loading"]').exists()).toBe(true), {
      timeout: 10_000,
    });
    await wrapper.get('[data-test="scripted-interrupt"]').trigger('click');
    await vi.waitFor(() => expect(signal?.aborted).toBe(true), { timeout: 10_000 });

    // Aucun résultat partiel : pas de graphique, pas d'état prêt — et relançable.
    expect(wrapper.find('[data-test="chart-stub"]').exists()).toBe(false);
    expect(wrapper.find('[data-test="scripted-ready"]').exists()).toBe(false);
    expect(wrapper.get('[data-test="scripted-failed"]').text()).toContain('Réessayer');
  });

  it("Scenario: échec relançable — le message de l'erreur et « Réessayer »", async () => {
    const failed: RunResponse = {
      status: 'failed',
      error: { code: 'MRD-DASHBOARDS-018', message: 'le script a dépassé sa limite de durée' },
    };
    let appels = 0;
    setupFetch((method, url) => {
      if (method === 'POST' && url === '/api/v1/dashboards/widgets/run') {
        appels += 1;
        return json(failed);
      }
      return undefined;
    });

    const wrapper = mount(ScriptedWidget, { props: { dashboard: 7, id: 'w1' } });
    await vi.waitFor(() => expect(wrapper.find('[data-test="scripted-failed"]').exists()).toBe(true), {
      timeout: 10_000,
    });
    // Le code et le message de l'erreur structurée de la réponse.
    expect(wrapper.text()).toContain('MRD-DASHBOARDS-018');
    expect(wrapper.text()).toContain('limite de durée');

    // « Réessayer » relance l'exécution.
    await wrapper.get('[data-test="scripted-retry"]').trigger('click');
    await vi.waitFor(() => expect(appels).toBe(2), { timeout: 10_000 });
  });

  it("Scenario: le script n'est jamais envoyé — le corps ne contient que dashboard, widget, refresh?, sandbox?", async () => {
    let corps: Record<string, unknown> | undefined;
    setupFetch((method, url, body) => {
      if (method === 'POST' && url === '/api/v1/dashboards/widgets/run') {
        corps = JSON.parse(String(body)) as Record<string, unknown>;
        return json(readyBar);
      }
      return undefined;
    });

    const wrapper = mount(ScriptedWidget, {
      props: { dashboard: 7, id: 'w1', sandbox: 'sb1', config: { script: 'NE-JAMAIS-ENVOYER', ttl_secs: 60 } },
    });
    await vi.waitFor(() => expect(wrapper.find('[data-test="chart-stub"]').exists()).toBe(true), {
      timeout: 10_000,
    });

    expect(corps).toBeDefined();
    expect(Object.keys(corps as object).sort()).toEqual(['dashboard', 'sandbox', 'widget']);
    expect(corps).not.toHaveProperty('script');
    expect(JSON.stringify(corps)).not.toContain('NE-JAMAIS-ENVOYER');
    // Le texte du script n'apparaît nulle part dans le widget.
    expect(wrapper.text()).not.toContain('NE-JAMAIS-ENVOYER');
  });

  it('Scenario: série temporelle — la sortie est rendue par TimeSeriesWidget', async () => {
    const readyTs = {
      status: 'ready',
      output: { type: 'timeseries', config: { series: [{ name: 'cpu', points: [[1000, 1]] }] } },
      computed_at: '2026-12-11T10:00:00Z',
      duration_ms: 40,
      cached: false,
    };
    setupFetch((method, url) =>
      method === 'POST' && url === '/api/v1/dashboards/widgets/run' ? json(readyTs) : undefined,
    );

    const wrapper = mount(ScriptedWidget, { props: { dashboard: 7, id: 'w1' } });
    await vi.waitFor(() => expect(wrapper.find('[data-test="timeseries-stub"]').exists()).toBe(true), {
      timeout: 10_000,
    });
    expect(wrapper.find('[data-test="chart-stub"]').exists()).toBe(false);
    expect(wrapper.get('[data-test="timeseries-stub"]').attributes('data-config')).toContain('cpu');
  });

  it("Scenario: sortie hors contrat — un état d'échec d'affichage, pas un rendu libre", async () => {
    const readyMd = {
      status: 'ready',
      output: { type: 'markdown', config: { text: '# rendu libre interdit' } },
      computed_at: '2026-12-11T10:00:00Z',
      duration_ms: 10,
      cached: false,
    };
    setupFetch((method, url) =>
      method === 'POST' && url === '/api/v1/dashboards/widgets/run' ? json(readyMd) : undefined,
    );

    const wrapper = mount(ScriptedWidget, { props: { dashboard: 7, id: 'w1' } });
    await vi.waitFor(() => expect(wrapper.find('[data-test="scripted-display-error"]').exists()).toBe(true), {
      timeout: 10_000,
    });
    // Aucun rendu libre : ni graphique, ni markdown rendu.
    expect(wrapper.find('[data-test="chart-stub"]').exists()).toBe(false);
    expect(wrapper.find('[data-test="timeseries-stub"]').exists()).toBe(false);
    expect(wrapper.text()).not.toContain('rendu libre interdit');
  });

  it("contexte manquant — sans identifiant de tableau, aucune requête et un état d'échec", async () => {
    const spy = setupFetch(() => undefined);
    const wrapper = mount(ScriptedWidget, { props: { id: 'w1' } });
    await flushPromises();

    // Aucune requête n'est émise sans contexte complet.
    expect(spy).not.toHaveBeenCalled();
    expect(wrapper.get('[data-test="scripted-failed"]').text()).toContain('incomplet');
  });
});