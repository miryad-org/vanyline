import { defineComponent, h } from 'vue';
import { mount, type VueWrapper } from '@vue/test-utils';
import { createMemoryHistory, createRouter } from 'vue-router';
import { createAttachments } from '@vanyline/ui';
import { afterEach, describe, expect, it, vi } from 'vitest';
import SpecddWidget from './SpecddWidget.vue';

// Scenarios de SpecddWidget.sdd. Le widget lit les éléments ouverts par le relais
// de l'app (`GET /api/sandboxes/{name}/specdd`, même client que la santé du code) :
// compteurs par genre qui sont aussi les filtres, filtre par composant, recherche,
// « fichier ouvert », tri par composant puis fichier (défaut), au plus 200 entrées
// rendues puis « … N autres ». Clic : ouvre le fichier à la ligne (route nommée
// `ide`, requête `file` et `line`, comme CodeHealthWidget). « Envoyer à l'assistant »
// joint l'élément (genre `spec`). Le texte des éléments est rendu en texte brut.
// Erreur et liste vide dites distinctement.

/** Forme d'un élément (`vanyline-specdd`, `Item` — JSON de `GET /specdd`). */
interface Item {
  kind: 'task_open' | 'task_blocked' | 'task_question' | 'open_issue';
  path: string;
  line: number;
  component: string;
  title: string;
  text: string;
  id: string | null;
}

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

/** Sert `GET /api/sandboxes/<nom>/specdd` (toute sandbox — le test du
 *  rechargement change la prop sandbox). */
function servirSpecdd(body: unknown, status = 200): void {
  setupFetch((method, url) =>
    method === 'GET' && /^\/api\/sandboxes\/[^/]+\/specdd$/.test(url)
      ? new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } })
      : undefined,
  );
}

const settle = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

function item(overrides: Partial<Item>): Item {
  return {
    kind: 'task_open',
    path: 'app/src/a.rs',
    line: 1,
    component: 'app',
    title: 'A',
    text: 'tâche ouverte',
    id: null,
    ...overrides,
  };
}

/** Routeur mémoire de test : la route `ide` (l'IDE de la sandbox) pour vérifier la
 *  navigation de « clic : ouvre le fichier à la ligne ». */
function createTestRouter() {
  return createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/', component: { template: '<div/>' } },
      { path: '/p/:projectName/s/:sandboxName', name: 'ide', component: { template: '<div/>' } },
      { path: '/:pathMatch(.*)*', component: { template: '<div/>' } },
    ],
  });
}

/** Monte le widget (props en câble, comme le fait `WidgetFrame`) ; un routeur
 *  mémoire est installé (« clic : ouvre le fichier à la ligne »). */
function mountWidget(props: { project?: string; sandbox?: string; file?: string } = {}): VueWrapper {
  const router = createTestRouter();
  return mount(SpecddWidget, {
    props: { config: {}, ...props },
    global: { plugins: [router] },
  });
}

/** Monte le widget sous un hôte qui fournit le registre des pièces jointes et
 *  l'action d'ouverture de l'assistant (comme IdeShell / DashboardRenderer). */
function mountWithRegistry(props: { project?: string; sandbox?: string; file?: string } = {}) {
  const registry = createAttachments();
  const open = vi.fn();
  const router = createTestRouter();
  const Host = defineComponent({
    setup: () => () => h(SpecddWidget, { config: {}, ...props }),
  });
  const wrapper = mount(Host, {
    global: { plugins: [router], provide: { 'ide-attachments': registry, 'open-assistant': open } },
  });
  return { wrapper, registry, open, router };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('SpecddWidget', () => {
  it('Scenario: filtrer et ouvrir — genre puis composant puis mot, puis clic : le fichier s\'ouvre à la ligne', async () => {
    servirSpecdd({
      items: [
        item({ kind: 'task_open', path: 'app/src/a.rs', line: 2, component: 'app', title: 'A', text: 'alpha tâche' }),
        item({ kind: 'task_blocked', path: 'lib/src/b.rs', line: 4, component: 'lib', title: 'B', text: 'beta bloquée' }),
        item({ kind: 'task_question', path: 'app/src/a.rs', line: 9, component: 'app', title: 'A', text: 'gamma question' }),
        item({ kind: 'open_issue', path: 'lib/src/b.rs', line: 3, component: 'lib', title: 'B', text: 'delta issue', id: 'OI-1' }),
      ],
      unreadable: [],
    });

    const router = createTestRouter();
    const wrapper = mount(SpecddWidget, {
      props: { config: {}, project: 'demo', sandbox: 'sb1' },
      global: { plugins: [router] },
    });
    await settle();

    // Compteurs par genre : les quatre genres, un élément chacun.
    expect(wrapper.get('[data-test="count-task_open"]').text()).toContain('Tâches (1)');
    expect(wrapper.get('[data-test="count-task_blocked"]').text()).toContain('Bloquées (1)');
    expect(wrapper.get('[data-test="count-task_question"]').text()).toContain('Questions (1)');
    expect(wrapper.get('[data-test="count-open_issue"]').text()).toContain('Open Issues (1)');
    expect(wrapper.findAll('[data-test="specdd-entry"]')).toHaveLength(4);

    // « Questions » activé : la seule question reste.
    await wrapper.get('[data-test="count-task_question"]').trigger('click');
    expect(wrapper.findAll('[data-test="specdd-entry"]')).toHaveLength(1);
    expect(wrapper.get('[data-test="specdd-entry"]').text()).toContain('gamma question');

    // Puis un composant : le composant de la question est `app` — la liste ne change pas ;
    // en choisir un autre la vide.
    await wrapper.get('[data-test="filter-component"]').setValue('lib');
    expect(wrapper.findAll('[data-test="specdd-entry"]')).toHaveLength(0);
    await wrapper.get('[data-test="filter-component"]').setValue('app');
    expect(wrapper.findAll('[data-test="specdd-entry"]')).toHaveLength(1);

    // Puis un mot : la correspondante reste.
    await wrapper.get('[data-test="specdd-search"]').setValue('GAMMA');
    expect(wrapper.findAll('[data-test="specdd-entry"]')).toHaveLength(1);

    // Clic sur l'entrée : le fichier s'ouvre à sa ligne (route `ide`, `file` et `line`).
    await wrapper.get('[data-test="specdd-entry"]').trigger('click');
    await settle();
    expect(router.currentRoute.value.name).toBe('ide');
    expect(router.currentRoute.value.params).toMatchObject({ projectName: 'demo', sandboxName: 'sb1' });
    expect(router.currentRoute.value.query).toMatchObject({ file: 'app/src/a.rs', line: '9' });
    wrapper.unmount();
  });

  it('Scenario: beaucoup d\'éléments — 1 000 éléments : 200 entrées et « … 800 autres »', async () => {
    servirSpecdd({
      items: Array.from({ length: 1000 }, (_, i) =>
        item({ path: `app/src/f${String(i).padStart(4, '0')}.rs`, line: i + 1, text: `tâche ${i}` }),
      ),
      unreadable: [],
    });

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();

    expect(wrapper.findAll('[data-test="specdd-entry"]')).toHaveLength(200);
    expect(wrapper.get('[data-test="specdd-more"]').text()).toBe('… 800 autres');
    wrapper.unmount();
  });

  it('compteurs par genre : le total, et le clic filtre puis défiltre', async () => {
    servirSpecdd({
      items: [
        item({ kind: 'task_open', text: 'une' }),
        item({ kind: 'task_open', text: 'deux' }),
        item({ kind: 'task_question', text: 'trois' }),
      ],
      unreadable: [],
    });

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();

    expect(wrapper.get('[data-test="count-task_open"]').text()).toContain('Tâches (2)');
    await wrapper.get('[data-test="count-task_open"]').trigger('click');
    expect(wrapper.findAll('[data-test="specdd-entry"]')).toHaveLength(2);
    // Recliquer : le filtre se retire, tout revient.
    await wrapper.get('[data-test="count-task_open"]').trigger('click');
    expect(wrapper.findAll('[data-test="specdd-entry"]')).toHaveLength(3);
    wrapper.unmount();
  });

  it('tri par composant puis fichier (défaut), la ligne dans un fichier', async () => {
    servirSpecdd({
      items: [
        item({ component: 'lib', path: 'lib/src/b.rs', line: 5 }),
        item({ component: 'app', path: 'app/src/z.rs', line: 1 }),
        item({ component: 'app', path: 'app/src/a.rs', line: 9 }),
        item({ component: 'app', path: 'app/src/a.rs', line: 2 }),
      ],
      unreadable: [],
    });

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();

    const chemins = wrapper.findAll('[data-test="specdd-entry"] [data-test="entry-path"]');
    expect(chemins.map((c) => c.text())).toEqual([
      'app/src/a.rs:2',
      'app/src/a.rs:9',
      'app/src/z.rs:1',
      'lib/src/b.rs:5',
    ]);
    wrapper.unmount();
  });

  it('texte des éléments rendu en texte brut : jamais interprété', async () => {
    servirSpecdd({
      items: [item({ text: '<script>alert(1)</script> piège' })],
      unreadable: [],
    });

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();

    expect(wrapper.find('script').exists()).toBe(false);
    expect(wrapper.get('[data-test="specdd-entry"]').text()).toContain('<script>alert(1)</script> piège');
    wrapper.unmount();
  });

  it('erreur et liste vide dites distinctement', async () => {
    // Erreurs : la carte d'erreur, jamais une liste vide.
    servirSpecdd({ error: 'VNL-INT-001:Internal error' }, 500);
    const erreur = mountWidget({ sandbox: 'sb1' });
    await settle();
    expect(erreur.find('[role="alert"]').exists()).toBe(true);
    expect(erreur.text()).toContain('VNL-INT-001');
    expect(erreur.find('[data-test="specdd-none"]').exists()).toBe(false);
    erreur.unmount();

    // Liste vide : un message propre, distinct de l'erreur.
    servirSpecdd({ items: [], unreadable: [] });
    const vide = mountWidget({ sandbox: 'sb1' });
    await settle();
    expect(vide.find('[role="alert"]').exists()).toBe(false);
    expect(vide.get('[data-test="specdd-none"]').text()).toBe('Aucun élément ouvert.');
    vide.unmount();

    // Filtrage sans résultat : distinct des deux.
    servirSpecdd({ items: [item({ text: 'une tâche' })], unreadable: [] });
    const filtre = mountWidget({ sandbox: 'sb1' });
    await settle();
    await filtre.get('[data-test="specdd-search"]').setValue('zzz');
    expect(filtre.findAll('[data-test="specdd-entry"]')).toHaveLength(0);
    expect(filtre.get('[data-test="specdd-empty"]').text()).toBe('Aucun élément ne correspond.');
    expect(filtre.find('[data-test="specdd-none"]').exists()).toBe(false);
    filtre.unmount();
  });

  it('« fichier ouvert » : les éléments du fichier édité ou des specs qui le gouvernent', async () => {
    servirSpecdd({
      items: [
        item({ path: 'app/src/b.rs', text: 'du fichier édité' }),
        item({ kind: 'task_open', path: 'app/src/b.sdd', component: 'app', text: 'sa spec' }),
        item({ kind: 'task_open', path: 'app/app.sdd', component: 'app', text: 'spec du répertoire' }),
        item({ kind: 'task_open', path: 'tooling.sdd', component: '', text: 'spec de la racine' }),
        item({ path: 'lib/src/b.rs', text: 'd\'un autre composant' }),
      ],
      unreadable: [],
    });

    const wrapper = mountWidget({ sandbox: 'sb1', file: 'app/src/b.rs' });
    await settle();
    expect(wrapper.findAll('[data-test="specdd-entry"]')).toHaveLength(5);

    // Le filtre « fichier ouvert » : le fichier édité, sa spec (même répertoire, même
    // base), la spec de son répertoire et les specs de la racine — pas les autres fichiers.
    await wrapper.get('[data-test="open-file-filter"]').trigger('click');
    const textes = wrapper.findAll('[data-test="specdd-entry"]').map((e) => e.text());
    expect(textes.some((t) => t.includes('du fichier édité'))).toBe(true);
    expect(textes.some((t) => t.includes('sa spec'))).toBe(true);
    expect(textes.some((t) => t.includes('spec du répertoire'))).toBe(true);
    expect(textes.some((t) => t.includes('spec de la racine'))).toBe(true);
    expect(textes.some((t) => t.includes("d'un autre composant"))).toBe(false);
    expect(textes).toHaveLength(4);
    wrapper.unmount();
  });

  it('sans le fichier ouvert : aucun bouton « fichier ouvert »', async () => {
    servirSpecdd({ items: [], unreadable: [] });
    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();
    expect(wrapper.find('[data-test="open-file-filter"]').exists()).toBe(false);
    wrapper.unmount();
  });

  it('fichiers illisible(s) signalé(s) sans interrompre la liste', async () => {
    servirSpecdd({ items: [item({ text: 'lue' })], unreadable: ['src/cassé.sdd'] });
    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();
    expect(wrapper.get('[data-test="specdd-entry"]').text()).toContain('lue');
    expect(wrapper.get('[data-test="specdd-unreadable"]').text()).toContain('src/cassé.sdd');
    wrapper.unmount();
  });

  it('les filtres survivent à un rechargement de la liste', async () => {
    servirSpecdd({
      items: [item({ component: 'app', text: 'gardée' }), item({ component: 'lib', text: 'filtrée' })],
      unreadable: [],
    });

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();
    await wrapper.get('[data-test="filter-component"]').setValue('app');
    expect(wrapper.findAll('[data-test="specdd-entry"]')).toHaveLength(1);

    // Rechargement de la liste : la prop sandbox change (autre sandbox), la liste est
    // relue — le filtre vit dans le widget, il survit.
    await wrapper.setProps({ sandbox: 'sb2' });
    await settle();
    expect((wrapper.get('[data-test="filter-component"]').element as HTMLSelectElement).value).toBe('app');
    wrapper.unmount();
  });

  // Must de SpecddWidget.sdd (tâche 0.2.0 « actualisation ») : « Un bouton
  // « Actualiser » relit la liste. » — et les filtres, qui vivent dans le widget,
  // survivent à cette relecture.
  it('« Actualiser » relit la liste : un second appel HTTP, les filtres survivent', async () => {
    let appels = 0;
    setupFetch((method, url) => {
      if (method === 'GET' && /^\/api\/sandboxes\/[^/]+\/specdd$/.test(url)) {
        appels += 1;
        const body =
          appels === 1
            ? { items: [item({ component: 'app', text: 'première lecture' })], unreadable: [] }
            : {
                items: [
                  item({ component: 'app', text: 'première lecture' }),
                  item({ component: 'lib', text: 'seconde lecture' }),
                ],
                unreadable: [],
              };
        return new Response(JSON.stringify(body), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        });
      }
      return undefined;
    });

    const wrapper = mountWidget({ sandbox: 'sb1' });
    await settle();
    expect(wrapper.findAll('[data-test="specdd-entry"]')).toHaveLength(1);

    // Un filtre est posé avant l'actualisation.
    await wrapper.get('[data-test="filter-component"]').setValue('app');

    // « Actualiser » : la liste est relue (un second appel HTTP)…
    const bouton = wrapper.get('[data-test="specdd-refresh"]');
    expect(bouton.text()).toBe('Actualiser');
    await bouton.trigger('click');
    await settle();

    // …la seconde lecture est chargée (deux éléments), le filtre survit : seul
    // le composant `app` reste affiché.
    expect(appels).toBe(2);
    expect(wrapper.findAll('[data-test="specdd-entry"]')).toHaveLength(1);
    expect(wrapper.get('[data-test="specdd-entry"]').text()).toContain('première lecture');
    expect((wrapper.get('[data-test="filter-component"]').element as HTMLSelectElement).value).toBe('app');
    wrapper.unmount();
  });

  it('sans sandbox : le widget le dit (jamais une liste vide muette)', async () => {
    const wrapper = mountWidget({});
    expect(wrapper.find('[role="alert"]').exists()).toBe(true);
    expect(wrapper.text()).toContain('sandbox');
    wrapper.unmount();
  });

  it('Scenario: sandbox sans la route — un 404 de la lecture affiche le message « image antérieure », jamais un cadre vide', async () => {
    setupFetch((method, url) =>
      method === 'GET' && /^\/api\/sandboxes\/[^/]+\/specdd$/.test(url)
        ? new Response(JSON.stringify({ error: 'VNL-K8S-004: not found' }), {
            status: 404,
            headers: { 'Content-Type': 'application/json' },
          })
        : undefined,
    );

    const wrapper = mountWidget({ project: 'demo', sandbox: 'sb-antique' });
    await settle();

    // Le message dédié à la sandbox antérieure (SpecddWidget.sdd, Must
    // « Sandbox antérieure »), jamais le message brut du 404.
    expect(wrapper.text()).toContain(
      'Spécifications indisponibles : cette sandbox tourne sur une image antérieure, suspendez puis reprenez-la.',
    );
    expect(wrapper.text()).not.toContain('VNL-K8S-004');

    // Jamais un cadre vide : ni compteurs, ni filtres, ni « Aucun élément ouvert ».
    expect(wrapper.find('[data-test="count-task_open"]').exists()).toBe(false);
    expect(wrapper.find('[data-test="specdd-search"]').exists()).toBe(false);
    expect(wrapper.find('[data-test="specdd-none"]').exists()).toBe(false);
    wrapper.unmount();
  });
});

// -----------------------------------------------------------------------------
// Bouton « Envoyer à l'assistant » (SpecddWidget.sdd, Must : « joint l'élément
// (genre `spec`) » ; sendToAssistant.sdd, attachments.sdd) : la pièce joint le
// texte de l'élément, origine `chemin:ligne` — au registre `ide-attachments`
// injecté puis ouvre l'assistant, sans rien envoyer. Sans registre (tableau sans
// widget chat), le bouton n'est pas rendu.
describe('sendToAssistant — bouton spec (SpecddWidget.sdd, Must)', () => {
  it('joindre un élément : la pièce `spec` attend dans la saisie, son origine porte chemin et ligne ; rien n\'est envoyé', async () => {
    servirSpecdd({
      items: [
        item({
          kind: 'task_question',
          path: 'app/src/a.rs',
          line: 42,
          title: 'A',
          text: 'question ouverte : que faire ?',
          id: '#3',
        }),
      ],
      unreadable: [],
    });

    const { wrapper, registry, open } = mountWithRegistry({ project: 'demo', sandbox: 'sb1' });
    await settle();

    const bouton = wrapper.get('[data-test="send-to-assistant"]');
    expect(bouton.element.tagName).toBe('BUTTON');
    expect(bouton.text()).toBe("Envoyer à l'assistant");

    const takeSpy = vi.spyOn(registry, 'takeMessage');
    await bouton.trigger('click');

    expect(registry.pending.value).toHaveLength(1);
    const piece = registry.pending.value[0]!;
    expect(piece.kind).toBe('spec');
    expect(piece.source).toBe('app/src/a.rs:42');
    expect(piece.label).toContain('A');
    expect(piece.label).toContain('app/src/a.rs:42');
    expect(piece.text).toContain('question ouverte : que faire ?');
    // L'assistant est ouvert…
    expect(open).toHaveBeenCalledTimes(1);
    // …rien n'est envoyé : la composition n'est jamais appelée.
    expect(takeSpy).not.toHaveBeenCalled();
    wrapper.unmount();
  });

  it('le clic sur « Envoyer à l\'assistant » n\'ouvre pas le fichier', async () => {
    servirSpecdd({ items: [item({ path: 'app/src/a.rs', line: 7 })], unreadable: [] });

    const { wrapper, router } = mountWithRegistry({ project: 'demo', sandbox: 'sb1' });
    await settle();

    await wrapper.get('[data-test="send-to-assistant"]').trigger('click');
    await settle();

    // Aucune navigation : le clic sur le bouton de pièces jointes ne déclenche pas
    // l'ouverture (le clic sur l'entrée, si).
    expect(router.currentRoute.value.name).not.toBe('ide');
    wrapper.unmount();
  });

  it("sans chat à l'écran (aucun registre fourni) : aucun bouton « Envoyer à l'assistant »", async () => {
    servirSpecdd({ items: [item({})], unreadable: [] });

    const wrapper = mountWidget({ project: 'demo', sandbox: 'sb1' });
    await settle();
    expect(wrapper.findAll('[data-test="specdd-entry"]')).toHaveLength(1);
    expect(wrapper.find('[data-test="send-to-assistant"]').exists()).toBe(false);
    wrapper.unmount();
  });
});