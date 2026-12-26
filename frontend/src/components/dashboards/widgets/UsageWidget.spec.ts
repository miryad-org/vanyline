import { flushPromises, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import UsageWidget from './UsageWidget.vue';
import type { ProjectUsage, SandboxUsage, UsageVolume } from '../../../api/usageClient';

// Scenarios de UsageWidget.sdd. Le client (`../../../api/usageClient.ts`) est mocké :
// chaque Scenario vérifie l'appel client ET le DOM rendu. TimeSeriesWidget est remplacé
// par un stub qui enregistre sa `config` (même motif que ScriptedWidget.spec.ts) : on
// vérifie l'acheminement des séries CPU/mémoire, pas le rendu d'ECharts.

const mocks = vi.hoisted(() => ({
  getSandboxUsage: vi.fn(),
  getProjectUsage: vi.fn(),
}));

vi.mock('../../../api/usageClient', () => mocks);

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

function volume(overrides: Partial<UsageVolume> = {}): UsageVolume {
  return {
    used_bytes: 5_368_709_120,
    capacity_bytes: 10_737_418_240,
    source: 'kubelet',
    measured_at: null,
    partial: false,
    ...overrides,
  };
}

function sandboxUsage(overrides: Partial<Extract<SandboxUsage, { enabled: true }>> = {}): SandboxUsage {
  return {
    enabled: true,
    cpu: [
      [1_000, 0.5],
      [1_030, 0.25],
    ],
    memory: [
      [1_000, 2048],
      [1_030, 4096],
    ],
    ...overrides,
  };
}

function projectUsage(overrides: Partial<Extract<ProjectUsage, { enabled: true }>> = {}): ProjectUsage {
  return {
    enabled: true,
    project: volume(),
    home: volume({ used_bytes: 1_073_741_824, capacity_bytes: 2_147_483_648 }),
    ...overrides,
  };
}

/** Wrapper du test courant : démonté après chaque test, sinon ses écouteurs
 *  `visibilitychange` et ses minuteries survivent aux tests suivants. */
let courant: VueWrapper | undefined;

function mountWidget(props: Record<string, unknown> = {}): VueWrapper {
  courant = mount(UsageWidget, { props });
  return courant;
}

afterEach(() => {
  courant?.unmount();
  courant = undefined;
  vi.restoreAllMocks();
  vi.useRealTimers();
  // jsdom : l'état de visibilité est posé par un test ; on le remet avant le suivant.
  Object.defineProperty(document, 'visibilityState', { value: 'visible', configurable: true });
  mocks.getSandboxUsage.mockReset();
  mocks.getProjectUsage.mockReset();
});

describe('UsageWidget', () => {
  // --- Scenarios -------------------------------------------------------------------

  it('Scenario: non_configure — le message, et aucun second appel', async () => {
    mocks.getSandboxUsage.mockResolvedValue({ enabled: false });
    const wrapper = mountWidget({ sandbox: 'sb1' });
    await flushPromises();

    expect(mocks.getSandboxUsage).toHaveBeenCalledTimes(1);
    expect(wrapper.get('[data-test="usage-disabled"]').text()).toBe('Métriques non configurées');
    // Aucune erreur, aucune courbe, aucune jauge.
    expect(wrapper.find('[data-test="usage-error"]').exists()).toBe(false);
    expect(wrapper.find('[data-test="usage-courbe"]').exists()).toBe(false);
    expect(wrapper.find('[data-test="usage-volume"]').exists()).toBe(false);
  });

  it('Scenario: volume_indisponible — « indisponible », pas de jauge à zéro', async () => {
    mocks.getProjectUsage.mockResolvedValue(
      projectUsage({
        project: volume({ used_bytes: null, source: null, capacity_bytes: null }),
      }),
    );
    const wrapper = mountWidget({ project: 'demo' });
    await flushPromises();

    const projet = wrapper.get('[data-test="usage-volume"][data-volume="project"]');
    expect(projet.get('[data-test="usage-unavailable"]').text()).toContain('indisponible');
    // Jamais 0 : ni valeur chiffrée, ni jauge.
    expect(projet.find('[data-test="usage-value"]').exists()).toBe(false);
    expect(projet.find('[data-test="usage-gauge"]').exists()).toBe(false);
  });

  // --- Handles ---------------------------------------------------------------------

  it('écran sandbox : deux courbes (CPU en cœurs, mémoire) et le choix 1 h / 24 h / 7 j', async () => {
    mocks.getSandboxUsage.mockResolvedValue(sandboxUsage());
    const wrapper = mountWidget({ project: 'demo', sandbox: 'sb1' });
    await flushPromises();

    // La sandbox prime sur le projet : c'est la consommation de la sandbox qui est lue.
    expect(mocks.getSandboxUsage).toHaveBeenCalledWith('sb1', '1h', expect.anything());
    expect(mocks.getProjectUsage).not.toHaveBeenCalled();

    const plages = wrapper.findAll('[data-test="usage-range"]');
    expect(plages.map((b) => b.attributes('data-range'))).toEqual(['1h', '24h', '7d']);

    // Chaque courbe est un `TimeSeriesWidget` (réutilisé : il sait déjà tracer des
    // séries), avec sa propre unité — les cœurs et les octets ne partagent pas d'axe.
    const cpu = JSON.parse(
      wrapper
        .get('[data-test="usage-courbe"][data-series="cpu"] [data-test="timeseries-stub"]')
        .attributes('data-config')!,
    );
    expect(cpu.unit).toBe('cœurs');
    expect(cpu.series).toEqual([
      {
        name: 'CPU',
        // Les secondes epoch de l'API deviennent des millisecondes pour l'axe de temps.
        points: [
          [1_000_000, 0.5],
          [1_030_000, 0.25],
        ],
      },
    ]);
    const memoire = JSON.parse(
      wrapper
        .get('[data-test="usage-courbe"][data-series="memory"] [data-test="timeseries-stub"]')
        .attributes('data-config')!,
    );
    expect(memoire.unit).toBe('octets');
    expect(memoire.series[0].name).toBe('Mémoire');
    expect(memoire.series[0].points).toEqual([
      [1_000_000, 2048],
      [1_030_000, 4096],
    ]);
  });

  it('écran sandbox : changer de plage relit la consommation', async () => {
    mocks.getSandboxUsage.mockResolvedValue(sandboxUsage());
    const wrapper = mountWidget({ sandbox: 'sb1' });
    await flushPromises();
    expect(mocks.getSandboxUsage).toHaveBeenLastCalledWith('sb1', '1h', expect.anything());

    await wrapper.get('[data-test="usage-range"][data-range="24h"]').trigger('click');
    await flushPromises();
    expect(mocks.getSandboxUsage).toHaveBeenLastCalledWith('sb1', '24h', expect.anything());
  });

  it('écran projet : une jauge pour le projet et une pour le home', async () => {
    mocks.getProjectUsage.mockResolvedValue(projectUsage());
    const wrapper = mountWidget({ project: 'demo' });
    await flushPromises();

    expect(mocks.getProjectUsage).toHaveBeenCalledWith('demo', expect.anything());
    expect(mocks.getSandboxUsage).not.toHaveBeenCalled();
    const jauges = wrapper.findAll('[data-test="usage-gauge"]');
    expect(jauges).toHaveLength(2);
    expect(jauges[0]!.attributes('data-volume')).toBe('project');
    expect(jauges[1]!.attributes('data-volume')).toBe('home');
    // 5 Gio sur 10 Gio → 50 %.
    expect(jauges[0]!.attributes('data-percent')).toBe('50');
  });

  it('capacité absente : la valeur seule, sans jauge', async () => {
    mocks.getProjectUsage.mockResolvedValue(
      projectUsage({ project: volume({ capacity_bytes: null }) }),
    );
    const wrapper = mountWidget({ project: 'demo' });
    await flushPromises();

    const projet = wrapper.get('[data-test="usage-volume"][data-volume="project"]');
    expect(projet.find('[data-test="usage-gauge"]').exists()).toBe(false);
    expect(projet.get('[data-test="usage-value"]').text()).not.toBe('');
  });

  it("mesure ancienne de plus d'une heure : la date est affichée", async () => {
    const ancienne = new Date(Date.now() - 2 * 3_600_000).toISOString();
    mocks.getProjectUsage.mockResolvedValue(
      projectUsage({ project: volume({ used_bytes: null, source: null, measured_at: ancienne }) }),
    );
    const wrapper = mountWidget({ project: 'demo' });
    await flushPromises();

    const date = wrapper.get('[data-test="usage-volume"][data-volume="project"] [data-test="usage-measured"]');
    expect(date.text()).toContain(new Date(ancienne).toLocaleDateString('fr-FR'));
  });

  it('mesure récente : pas de date affichée', async () => {
    const recente = new Date(Date.now() - 60_000).toISOString();
    mocks.getProjectUsage.mockResolvedValue(
      projectUsage({ project: volume({ used_bytes: null, source: null, measured_at: recente }) }),
    );
    const wrapper = mountWidget({ project: 'demo' });
    await flushPromises();

    expect(
      wrapper.find('[data-test="usage-volume"][data-volume="project"] [data-test="usage-measured"]').exists(),
    ).toBe(false);
  });

  it('mesure partielle : la mention « mesure partielle »', async () => {
    mocks.getProjectUsage.mockResolvedValue(projectUsage({ project: volume({ partial: true }) }));
    const wrapper = mountWidget({ project: 'demo' });
    await flushPromises();

    expect(
      wrapper.get('[data-test="usage-volume"][data-volume="project"] [data-test="usage-partial"]').text(),
    ).toContain('mesure partielle');
  });

  it('erreur 502 : message dans le widget, le reste de l\'écran est intact', async () => {
    mocks.getProjectUsage.mockRejectedValue(new Error('VNL-APP-USG-002'));
    const wrapper = mountWidget({ project: 'demo' });
    await flushPromises();

    const erreur = wrapper.get('[data-test="usage-error"]');
    expect(erreur.text()).toContain('VNL-APP-USG-002');
    expect(erreur.attributes('role')).toBe('alert');
    // Le widget reste monté (le cadre du tableau ne bascule pas).
    expect(wrapper.find('[data-widget="usage"]').exists()).toBe(true);
  });

  it('rafraîchissement toutes les 60 s tant que l\'onglet est visible', async () => {
    vi.useFakeTimers();
    mocks.getSandboxUsage.mockResolvedValue(sandboxUsage());
    mountWidget({ sandbox: 'sb1' });
    await flushPromises();
    expect(mocks.getSandboxUsage).toHaveBeenCalledTimes(1);

    await vi.advanceTimersByTimeAsync(60_000);
    await flushPromises();
    expect(mocks.getSandboxUsage).toHaveBeenCalledTimes(2);
  });

  it('onglet masqué : aucune relecture', async () => {
    vi.useFakeTimers();
    Object.defineProperty(document, 'visibilityState', { value: 'hidden', configurable: true });
    mocks.getSandboxUsage.mockResolvedValue(sandboxUsage());
    mountWidget({ sandbox: 'sb1' });
    await flushPromises();
    expect(mocks.getSandboxUsage).toHaveBeenCalledTimes(1);

    await vi.advanceTimersByTimeAsync(120_000);
    await flushPromises();
    expect(mocks.getSandboxUsage).toHaveBeenCalledTimes(1);
  });

  it('démonté : la minuterie est arrêtée', async () => {
    vi.useFakeTimers();
    mocks.getSandboxUsage.mockResolvedValue(sandboxUsage());
    const wrapper = mountWidget({ sandbox: 'sb1' });
    await flushPromises();
    wrapper.unmount();

    await vi.advanceTimersByTimeAsync(120_000);
    await flushPromises();
    expect(mocks.getSandboxUsage).toHaveBeenCalledTimes(1);
  });

  // --- Cas relevés par la validation (UsageWidget.sdd, Scenarios) --------------------

  it('Scenario: demontage_pendant_une_requete — aucune autre requête après démontage', async () => {
    vi.useFakeTimers();
    let resoudre!: (valeur: SandboxUsage) => void;
    mocks.getSandboxUsage
      .mockImplementationOnce(
        () =>
          new Promise<SandboxUsage>((resolve) => {
            resoudre = resolve;
          }),
      )
      .mockResolvedValue(sandboxUsage());
    const wrapper = mountWidget({ sandbox: 'sb1' });
    await flushPromises();
    // La requête 1 h est encore en cours quand le widget est démonté.
    wrapper.unmount();

    resoudre(sandboxUsage());
    await flushPromises();
    await vi.advanceTimersByTimeAsync(180_000);
    await flushPromises();

    expect(mocks.getSandboxUsage).toHaveBeenCalledTimes(1);
  });

  it('Scenario: non_configure_et_visibilite — masqué puis redevient visible : toujours un seul appel', async () => {
    mocks.getSandboxUsage.mockResolvedValue({ enabled: false });
    mountWidget({ sandbox: 'sb1' });
    await flushPromises();
    expect(mocks.getSandboxUsage).toHaveBeenCalledTimes(1);

    Object.defineProperty(document, 'visibilityState', { value: 'hidden', configurable: true });
    document.dispatchEvent(new Event('visibilitychange'));
    await flushPromises();
    Object.defineProperty(document, 'visibilityState', { value: 'visible', configurable: true });
    document.dispatchEvent(new Event('visibilitychange'));
    await flushPromises();

    expect(mocks.getSandboxUsage).toHaveBeenCalledTimes(1);
  });

  it('Scenario: reponse_perimee_ignoree — la réponse 7 j prime sur la réponse 1 h en retard', async () => {
    vi.useFakeTimers();
    let resoudreRafraichissement!: (valeur: SandboxUsage) => void;
    let resoudre7d!: (valeur: SandboxUsage) => void;
    mocks.getSandboxUsage
      .mockResolvedValueOnce(sandboxUsage())
      .mockImplementationOnce(
        () =>
          new Promise<SandboxUsage>((resolve) => {
            resoudreRafraichissement = resolve;
          }),
      )
      .mockImplementationOnce(
        () =>
          new Promise<SandboxUsage>((resolve) => {
            resoudre7d = resolve;
          }),
      );
    const wrapper = mountWidget({ sandbox: 'sb1' });
    await flushPromises();
    expect(mocks.getSandboxUsage).toHaveBeenLastCalledWith('sb1', '1h', expect.anything());

    // Le rafraîchissement 60 s part (requête 1 h en cours)…
    await vi.advanceTimersByTimeAsync(60_000);
    await flushPromises();
    expect(mocks.getSandboxUsage).toHaveBeenCalledTimes(2);
    expect(mocks.getSandboxUsage).toHaveBeenLastCalledWith('sb1', '1h', expect.anything());

    // …et l'utilisateur choisit 7 j pendant qu'elle tourne encore.
    await wrapper.get('[data-test="usage-range"][data-range="7d"]').trigger('click');
    await flushPromises();
    expect(mocks.getSandboxUsage).toHaveBeenCalledTimes(3);
    expect(mocks.getSandboxUsage).toHaveBeenLastCalledWith('sb1', '7d', expect.anything());

    // La réponse 7 j arrive avant la réponse 1 h ; la 1 h arrive ensuite, en retard.
    resoudre7d(sandboxUsage({ cpu: [[5_000, 1]], memory: [[5_000, 2048]] }));
    await flushPromises();
    resoudreRafraichissement(sandboxUsage({ cpu: [[1_000, 9]], memory: [[1_000, 99]] }));
    await flushPromises();

    const cpu = JSON.parse(
      wrapper
        .get('[data-test="usage-courbe"][data-series="cpu"] [data-test="timeseries-stub"]')
        .attributes('data-config')!,
    );
    expect(cpu.series[0].points).toEqual([[5_000_000, 1]]);
  });

  it('Scenario: series_vides_et_trous — séries vides : « aucune donnée » à la place de la courbe', async () => {
    mocks.getSandboxUsage.mockResolvedValue(sandboxUsage({ cpu: [], memory: [] }));
    const wrapper = mountWidget({ sandbox: 'sb1' });
    await flushPromises();

    expect(wrapper.findAll('[data-test="usage-sans-donnee"]')).toHaveLength(2);
    expect(wrapper.get('[data-test="usage-sans-donnee"]').text()).toContain('aucune donnée');
    expect(wrapper.find('[data-test="timeseries-stub"]').exists()).toBe(false);
  });

  it.each([
    ['1h', 60, 30],
    ['24h', 600, 300],
    ['7d', 7200, 3600],
  ] as const)(
    'Scenario: series_vides_et_trous — plage %s : un écart de 2 pas laisse un point null au milieu du trou',
    async (range, ecart, milieu) => {
      mocks.getSandboxUsage.mockImplementation(async () =>
        sandboxUsage({
          cpu: [
            [1_000, 1],
            [1_000 + ecart, 2],
          ],
          memory: [
            [1_000, 2048],
            [1_000 + ecart, 4096],
          ],
        }),
      );
      const wrapper = mountWidget({ sandbox: 'sb1' });
      await flushPromises();
      if (range !== '1h') {
        await wrapper.get(`[data-test="usage-range"][data-range="${range}"]`).trigger('click');
        await flushPromises();
      }

      const cpu = JSON.parse(
        wrapper
          .get('[data-test="usage-courbe"][data-series="cpu"] [data-test="timeseries-stub"]')
          .attributes('data-config')!,
      );
      expect(cpu.series[0].points).toEqual([
        [1_000_000, 1],
        [(1_000 + milieu) * 1_000, null],
        [(1_000 + ecart) * 1_000, 2],
      ]);
    },
  );

  it('Scenario: series_vides_et_trous — un écart de 1,5 pas exactement ne troue pas la ligne', async () => {
    // Plage 1 h : pas 30 s, seuil 45 s — « plus de 1,5 pas » est strict.
    mocks.getSandboxUsage.mockResolvedValue(
      sandboxUsage({
        cpu: [
          [1_000, 1],
          [1_045, 2],
        ],
        memory: [
          [1_000, 2048],
          [1_045, 4096],
        ],
      }),
    );
    const wrapper = mountWidget({ sandbox: 'sb1' });
    await flushPromises();

    const cpu = JSON.parse(
      wrapper
        .get('[data-test="usage-courbe"][data-series="cpu"] [data-test="timeseries-stub"]')
        .attributes('data-config')!,
    );
    expect(cpu.series[0].points).toEqual([
      [1_000_000, 1],
      [1_045_000, 2],
    ]);
  });

  it('ni projet ni sandbox : le widget l\'annonce et ne lit rien', async () => {
    const wrapper = mountWidget({});
    await flushPromises();

    expect(wrapper.get('[data-test="usage-guard"]').text()).toContain('projet');
    expect(mocks.getSandboxUsage).not.toHaveBeenCalled();
    expect(mocks.getProjectUsage).not.toHaveBeenCalled();
  });
});