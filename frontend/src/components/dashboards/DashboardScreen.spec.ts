/// <reference types="node" />
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createMemoryHistory, createRouter } from 'vue-router';
import { mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { DashboardView, Resolved, Widget } from '@vanyline/protocol';
import DashboardScreen from './DashboardScreen.vue';
import dashboardSource from './DashboardScreen.vue?raw';
import ScreenContextBar from './ScreenContextBar.vue';
import ContextChat from '../ContextChat.vue';
import { useScreenTitle } from '../../composables/screenTitle';

// Scenarios de DashboardScreen.sdd. `ContextChat` est remplacé par une souche qui
// compte ses montages : le Scenario « le chat survit au tableau éphémère » vérifie
// l'IDENTITÉ du composant monté (même instance avant, pendant et après).

const chatStub = vi.hoisted(() => ({ mounts: 0 }));
vi.mock('../ContextChat.vue', async () => {
  const { defineComponent, h } = await import('vue');
  return {
    default: defineComponent({
      name: 'ContextChatStub',
      props: {
        kind: { type: String, default: '' },
        data: { type: Object, default: () => ({}) },
      },
      emits: ['turn-finished', 'update:session'],
      setup() {
        chatStub.mounts += 1;
        return () => h('div', { 'data-test': 'context-chat-stub' });
      },
    }),
  };
});

type Responder = (method: string, url: string, init?: RequestInit) => Response | Promise<Response> | undefined;

function setupFetch(respond: Responder) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
    const method = (init?.method ?? 'GET').toUpperCase();
    const url = typeof input === 'string' ? input : String(input);
    const res = respond(method, url, init);
    if (res !== undefined) return res;
    // Fallback SPA de l'app (comme dashboardClient.spec.ts) : une URL erronée rend
    // une page HTML en 200 et ne peut donc pas passer inaperçue.
    return new Response('<!doctype html><html></html>', {
      status: 200,
      headers: { 'Content-Type': 'text/html' },
    });
  });
}

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

const text = (body: string, status: number): Response =>
  new Response(body, { status, headers: { 'Content-Type': 'text/plain' } });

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

const settle = async (rounds = 6): Promise<void> => {
  for (let i = 0; i < rounds; i += 1) await new Promise((resolve) => setTimeout(resolve, 0));
};

function setViewportWidth(px: number): void {
  Object.defineProperty(window, 'innerWidth', { value: px, configurable: true, writable: true });
}

/** Source de l'écran (gardes : plus d'`aside` à largeur figée ni de `clamp(280px`). */
const SCREEN_SOURCE = readFileSync(join(dirname(fileURLToPath(import.meta.url)), 'DashboardScreen.vue'), 'utf8');

/** Écran d'accueil résolu avec un widget `chat` (Scenario panneau_monte_dans_les_ecrans). */
function respondHomeWithChat(): Responder {
  return (method, url) => {
    if (method === 'GET' && url === '/api/v1/dashboards/resolve?scope=home') {
      return json({
        origin: 'default',
        dashboard: view({
          screen: 'home',
          title: 'Accueil',
          widgets: [widget('chat', 'chat')],
        }),
      } satisfies Resolved);
    }
    return undefined;
  };
}

/** Style inline du panneau d'assistant. `v-show` pose `display: none` en inline ;
 *  `isVisible()` de VTU lit `getComputedStyle`, dont jsdom met le résultat en cache
 *  par élément et ne le recalcule pas après un changement de style inline — on lit
 *  donc l'attribut `style`, déterministe. */
function panelStyle(wrapper: VueWrapper): string {
  return wrapper.get('[role="complementary"]').attributes('style') ?? '';
}

function makeRouter() {
  return createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/', name: 'home', component: { render: () => null } },
      { path: '/p/:projectName', name: 'project', component: { render: () => null }, props: true },
      // Route utilisée par le lien « Ouvrir l'IDE » du bandeau de contexte
      // (ScreenContextBar.sdd : routes nommées, noms encodés par vue-router).
      { path: '/p/:projectName/s/:sandboxName', name: 'ide', component: { render: () => null }, props: true },
    ],
  });
}

async function mountScreen(props: Record<string, unknown>) {
  const router = makeRouter();
  await router.push('/');
  await router.isReady();
  const wrapper = mount(DashboardScreen, {
    props: props as unknown as InstanceType<typeof DashboardScreen>['$props'],
    global: { plugins: [router] },
  });
  await settle();
  return { wrapper, router };
}

beforeEach(() => {
  chatStub.mounts = 0;
  localStorage.clear();
  setViewportWidth(1024);
});

afterEach(() => {
  vi.restoreAllMocks();
  setViewportWidth(1024);
});

describe('DashboardScreen', () => {
  it('Scenario: accueil par défaut — tableau par défaut, aucun h1 ni pastille d\'origine, « Personnaliser » dans la barre', async () => {
    const resolved: Resolved = {
      origin: 'default',
      dashboard: view({
        screen: 'home',
        title: 'Accueil',
        widgets: [widget('p', 'projects'), widget('chat', 'chat')],
      }),
    };
    const spy = setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/dashboards/resolve?scope=home') return json(resolved);
      if (method === 'GET' && url === '/api/projects') return json([]);
      if (method === 'GET' && url === '/api/sandboxes') return json([]);
      return undefined;
    });
    const { wrapper } = await mountScreen({ scope: 'home' });

    expect(
      spy.mock.calls.some(([url]) => String(url) === '/api/v1/dashboards/resolve?scope=home'),
      'la résolution de l\'écran est demandée',
    ).toBe(true);
    // En-tête refondu (shell.sdd « Barre de contexte ») : l'écran ne rend plus de titre
    // ni de pastille d'origine pour un tableau par défaut ; « Personnaliser » est posé
    // dans la barre via ContextActions.
    expect(wrapper.find('[data-test="screen-title"]').exists(), 'plus de h1 d\'écran').toBe(false);
    expect(wrapper.find('[data-test="origin-badge"]').exists(), 'aucune pastille d\'origine').toBe(false);
    expect(wrapper.find('[data-test="btn-customize"]').exists()).toBe(true);
    // Le widget chat du tableau par défaut est monté (emplacement du chat de l'écran).
    expect(wrapper.findComponent(ContextChat).exists()).toBe(true);
  });

  it('Scenario: pastille_personnalise — la pastille « personnalisé » et « Rendre les défauts » sont dans la barre', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/dashboards/resolve?scope=project&project=foo') {
        return json({
          origin: 'custom',
          dashboard: view({
            id: 7,
            kind: 'custom',
            title: 'Mon tableau',
            widgets: [widget('m', 'markdown', 'note')],
          }),
        } satisfies Resolved);
      }
      return undefined;
    });
    const { wrapper } = await mountScreen({ scope: 'project', projectName: 'foo' });

    expect(wrapper.get('[data-test="origin-badge"]').text()).toContain('personnalisé');
    expect(wrapper.find('[data-test="btn-reset"]').exists()).toBe(true);
    // Le titre n'est pas répété dans l'écran (il va au fil d'Ariane de la barre du haut).
    expect(wrapper.find('[data-test="screen-title"]').exists()).toBe(false);
  });

  it('Scenario: personnalisation puis retour aux défauts — la personnalisation est supprimée et le défaut rendu', async () => {
    let custom = true;
    const spy = setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/dashboards/resolve?scope=project&project=foo') {
        return json(
          custom
            ? ({
                origin: 'custom',
                dashboard: view({
                  id: 7,
                  kind: 'custom',
                  title: 'Mon tableau',
                  widgets: [widget('m', 'markdown', 'note')],
                }),
              } satisfies Resolved)
            : ({
                origin: 'default',
                dashboard: view({ title: 'Défaut', widgets: [widget('m', 'markdown', 'note défaut')] }),
              } satisfies Resolved),
        );
      }
      if (method === 'DELETE' && url === '/api/v1/dashboards/7') return new Response(null, { status: 204 });
      return undefined;
    });
    const { wrapper } = await mountScreen({ scope: 'project', projectName: 'foo' });

    // Origine `custom` : la pastille « personnalisé » est dans la barre (plus de titre
    // répété dans l'écran — fil d'Ariane de la barre du haut).
    expect(wrapper.get('[data-test="origin-badge"]').text()).toContain('personnalisé');

    // « Rendre les défauts » : confirmation puis suppression de la personnalisation.
    await wrapper.get('[data-test="btn-reset"]').trigger('click');
    await settle();
    custom = false;
    await wrapper.get('[data-test="btn-reset-confirm"]').trigger('click');
    await settle();

    expect(
      spy.mock.calls.some(
        ([url, init]) => String(url) === '/api/v1/dashboards/7' && (init?.method ?? 'GET') === 'DELETE',
      ),
      'resetToDefault supprime la ligne de personnalisation',
    ).toBe(true);
    expect(wrapper.text()).toContain('note défaut');
    expect(
      wrapper.find('[data-test="origin-badge"]').exists(),
      'tableau par défaut : aucune pastille d\'origine',
    ).toBe(false);
  });

  it('Scenario: tableau complémentaire — lu par identifiant, avec Renommer et Supprimer', async () => {
    const row = {
      id: 42,
      screen: 'project/foo',
      kind: 'complementary',
      title: 'Ops',
      body: { layout: { columns: 12 }, widgets: [widget('m', 'markdown', 'contenu complémentaire')] },
    };
    const spy = setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/dashboards/42') return json(row);
      if (method === 'PUT' && url === '/api/v1/dashboards/42') return json({ ...row, title: 'Renommé' });
      if (method === 'DELETE' && url === '/api/v1/dashboards/42') return new Response(null, { status: 204 });
      return undefined;
    });
    const { wrapper, router } = await mountScreen({
      scope: 'complementary',
      projectName: 'foo',
      dashboardId: 42,
    });

    expect(
      spy.mock.calls.some(([url]) => String(url) === '/api/v1/dashboards/42'),
      'le tableau complémentaire est lu par son identifiant',
    ).toBe(true);
    expect(wrapper.text()).toContain('contenu complémentaire');
    // Renommer et Supprimer sont toujours présents pour un tableau complémentaire.
    expect(wrapper.find('[data-test="btn-reset"]').exists(), 'pas de « Rendre les défauts »').toBe(false);
    expect(wrapper.find('[data-test="btn-rename"]').exists()).toBe(true);
    expect(wrapper.find('[data-test="btn-delete"]').exists()).toBe(true);

    // Renommer : PUT du nouveau titre (le titre n'est plus rendu dans l'écran : il va
    // au fil d'Ariane de la barre du haut — l'envoi au serveur est la preuve observable).
    await wrapper.get('[data-test="btn-rename"]').trigger('click');
    await wrapper.get('[data-test="rename-input"]').setValue('Renommé');
    await wrapper.get('[data-test="btn-rename-confirm"]').trigger('click');
    await settle();
    const put = spy.mock.calls.find(
      ([url, init]) => String(url) === '/api/v1/dashboards/42' && (init?.method ?? 'GET') === 'PUT',
    );
    expect(put, 'le PUT du renommage est émis').toBeTruthy();
    expect(JSON.parse(String(put?.[1]?.body)).title).toBe('Renommé');

    // Supprimer : DELETE puis retour à l'écran du projet.
    await wrapper.get('[data-test="btn-delete"]').trigger('click');
    await wrapper.get('[data-test="btn-delete-confirm"]').trigger('click');
    await settle();
    expect(router.currentRoute.value.path).toBe('/p/foo');
  });

  // Scenario « titre_du_tableau_complementaire » de shell.sdd : l'écran complémentaire
  // pose son titre (screenTitle.ts, état partagé lu par AppBreadcrumb pour le dernier
  // segment du fil d'Ariane) au chargement et après un renommage validé, et le retire
  // à son démontage.
  it('Scenario: titre_du_tableau_complementaire — titre posé au chargement, mis à jour au renommage, retiré au démontage', async () => {
    const { title, clear } = useScreenTitle();
    clear();
    const row = {
      id: 42,
      screen: 'project/foo',
      kind: 'complementary',
      title: 'Qualité',
      body: { layout: { columns: 12 }, widgets: [widget('m', 'markdown', 'contenu')] },
    };
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/dashboards/42') return json(row);
      if (method === 'PUT' && url === '/api/v1/dashboards/42') {
        return json({ ...row, title: 'Qualité 2' });
      }
      return undefined;
    });
    const { wrapper } = await mountScreen({
      scope: 'complementary',
      projectName: 'foo',
      dashboardId: 42,
    });

    expect(title.value, 'titre posé au chargement du tableau').toBe('Qualité');

    await wrapper.get('[data-test="btn-rename"]').trigger('click');
    await wrapper.get('[data-test="rename-input"]').setValue('Qualité 2');
    await wrapper.get('[data-test="btn-rename-confirm"]').trigger('click');
    await settle();
    expect(title.value, 'titre mis à jour après un renommage validé').toBe('Qualité 2');

    wrapper.unmount();
    expect(title.value, 'titre retiré au démontage de l\'écran').toBe('');
    clear();
  });

  it('Scenario: écran impossible — un message explicite et un retour à l\'accueil', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url.startsWith('/api/v1/dashboards/resolve')) {
        // Le serveur rend le refus EN TEXTE : MRD-REST-008 enveloppe le code du domaine.
        return text('MRD-REST-008: invalid query: MRD-DASHBOARDS-030: screen refused', 400);
      }
      return undefined;
    });
    const { wrapper, router } = await mountScreen({ scope: 'project', projectName: 'foo' });

    const impossible = wrapper.get('[data-test="screen-impossible"]');
    expect(impossible.text()).toContain('MRD-DASHBOARDS-030');
    expect(impossible.text()).toContain('screen refused');

    await wrapper.get('[data-test="btn-home"]').trigger('click');
    await settle();
    expect(router.currentRoute.value.path).toBe('/');
  });

  it('Scenario: tableau éphémère — rendu à la place des widgets, aucune requête d\'écriture', async () => {
    const spy = setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/dashboards/resolve?scope=project&project=foo') {
        return json({
          origin: 'default',
          dashboard: view({ title: 'Écran', widgets: [widget('m', 'markdown', 'note écran')] }),
        } satisfies Resolved);
      }
      return undefined;
    });
    const { wrapper } = await mountScreen({ scope: 'project', projectName: 'foo' });
    expect(wrapper.text()).toContain('note écran');

    const ephemeral = view({
      kind: 'ephemeral',
      title: 'Éphémère',
      widgets: [widget('e', 'markdown', 'note éphémère')],
    });
    await wrapper.setProps({ ephemeral });
    await settle();

    expect(wrapper.text()).toContain('note éphémère');
    expect(wrapper.text()).not.toContain('note écran');
    expect(wrapper.find('[data-test="ephemeral-bar"]').exists()).toBe(true);
    expect(
      spy.mock.calls.every(([, init]) => (init?.method ?? 'GET') === 'GET'),
      'aucune requête d\'écriture n\'est émise',
    ).toBe(true);

    await wrapper.get('[data-test="btn-back-dashboard"]').trigger('click');
    expect(wrapper.emitted('exit-ephemeral')).toHaveLength(1);
  });

  it('Scenario: le chat survit au tableau éphémère — le même ContextChat du début à la fin', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/dashboards/resolve?scope=project&project=foo') {
        return json({
          origin: 'default',
          dashboard: view({
            title: 'Écran',
            widgets: [widget('chat', 'chat'), widget('m', 'markdown', 'note')],
          }),
        } satisfies Resolved);
      }
      return undefined;
    });
    const { wrapper } = await mountScreen({ scope: 'project', projectName: 'foo' });

    const before = wrapper.findComponent(ContextChat);
    expect(before.exists()).toBe(true);
    const instance = before.vm;
    const montages = chatStub.mounts;
    expect(montages).toBe(1);

    const ephemeral = view({
      kind: 'ephemeral',
      title: 'Éphémère',
      widgets: [widget('e', 'markdown', 'éphémère')],
    });
    await wrapper.setProps({ ephemeral });
    await settle();

    // Le chat reste monté À CÔTÉ du tableau éphémère, sans être recréé — dans le
    // panneau d'assistant (l'`aside` à largeur figée a disparu).
    const during = wrapper.findComponent(ContextChat);
    expect(during.exists()).toBe(true);
    expect(during.vm).toBe(instance);
    expect(chatStub.mounts).toBe(montages);
    expect(
      wrapper.get('[role="complementary"]').find('[data-test="context-chat-stub"]').exists(),
      'le chat est dans le panneau d\'assistant',
    ).toBe(true);
    expect(wrapper.text()).toContain('éphémère');

    await wrapper.get('[data-test="btn-back-dashboard"]').trigger('click');
    await wrapper.setProps({ ephemeral: undefined });
    await settle();

    const after = wrapper.findComponent(ContextChat);
    expect(after.exists()).toBe(true);
    expect(after.vm).toBe(instance);
    expect(chatStub.mounts).toBe(montages);
  });

  it('Scenario: mobile — widgets empilés, aucun défilement de la page', async () => {
    setViewportWidth(360);
    setupFetch((method, url) => {
      if (method === 'GET' && url.startsWith('/api/v1/dashboards/resolve')) {
        return json({
          origin: 'default',
          dashboard: view({
            screen: 'home',
            title: 'Accueil',
            widgets: [widget('a', 'markdown', 'a'), widget('b', 'markdown', 'b')],
          }),
        } satisfies Resolved);
      }
      return undefined;
    });
    const { wrapper } = await mountScreen({ scope: 'home' });

    const root = wrapper.get('[data-test="dashboard-screen"]');
    // La page ne défile jamais.
    expect(root.attributes('style')).toContain('overflow: hidden');
    const body = wrapper.get('[data-test="screen-body"]');
    // Empilement sous 768 px.
    expect(body.attributes('style')).toContain('flex-direction: column');
    const grid = wrapper.get('[data-test="dashboard-grid"]');
    expect(grid.attributes('style')).toContain('grid-template-columns: minmax(0, 1fr)');
  });

  // alpha.21 (Must « Défilement des widgets ») : quand la grille dépasse l'écran,
  // seule la zone des widgets défile — le rail, la barre du haut et la colonne
  // d'assistant restent fixes. jsdom ne calcule pas le défilement : le contrat
  // vérifié est celui des styles et de la structure qui imposent « seuls les
  // widgets bougent » (le rail, `AppNav`, vit dans la coquille — hors de cet écran).
  it('Scenario: widgets plus hauts que l\'écran — seule la zone des widgets défile, le rail, la barre du haut et l\'assistant restent fixes', async () => {
    setViewportWidth(1280);
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/dashboards/resolve?scope=home') {
        return json({
          origin: 'default',
          dashboard: view({
            screen: 'home',
            title: 'Accueil',
            widgets: [widget('m', 'markdown', 'note haute'), widget('chat', 'chat')],
          }),
        } satisfies Resolved);
      }
      return undefined;
    });
    const { wrapper } = await mountScreen({ scope: 'home' });

    // La section de la grille laisse le moteur défiler : min-height: 0, jamais
    // overflow: hidden — elle ne découpe pas la zone qui défile.
    const section = wrapper.get('section.dashboard-screen__grid');
    const sectionStyle = section.attributes('style') ?? '';
    expect(sectionStyle).toContain('min-height: 0');
    expect(sectionStyle, 'la section ne masque pas le moteur').not.toContain('overflow');
    // La règle scoped ne lui donne pas davantage de débordement masqué.
    const rule = dashboardSource.match(/\.dashboard-screen__grid\s*\{([^}]*)\}/);
    expect(rule, 'la règle .dashboard-screen__grid existe dans le <style scoped>').not.toBeNull();
    expect(rule?.[1] ?? '', 'la règle .dashboard-screen__grid ne porte pas overflow').not.toMatch(/overflow/);

    // Le moteur est LUI-MÊME la région de contenu qui défile (DashboardRenderer.sdd).
    const moteur = wrapper.get('.dashboard-renderer');
    expect(moteur.attributes('style'), 'le moteur défile verticalement').toContain('overflow-y: auto');

    // La barre du haut (ScreenContextBar) et la colonne d'assistant sont hors de la
    // zone qui défile : la section ne contient que le moteur.
    expect(section.findComponent(ScreenContextBar).exists()).toBe(false);
    expect(section.find('[role="complementary"]').exists()).toBe(false);
    // La colonne d'assistant est une sœur de la section dans `main` : elle ne défile
    // pas avec les widgets.
    const body = wrapper.get('[data-test="screen-body"]');
    expect(body.find('section.dashboard-screen__grid').exists()).toBe(true);
    expect(body.find('[role="complementary"]').exists(), 'colonne d\'assistant montée').toBe(true);

    // La page ne défile jamais : la racine de l'écran non plus.
    const racine = wrapper.get('[data-test="dashboard-screen"]');
    expect(racine.attributes('style')).toContain('overflow: hidden');
  });

  // jsdom ne calcule pas les feuilles de style scoped : la marge intérieure est lue
  // dans la source du composant (règle `.dashboard-screen__grid` du <style scoped>).
  it('Scenario: marge_du_corps — la grille a une marge intérieure de 12 px, la colonne d\'assistant reste collée au bord droit', () => {
    const rule = dashboardSource.match(/\.dashboard-screen__grid\s*\{([^}]*)\}/);
    expect(rule, 'la règle .dashboard-screen__grid existe dans le <style scoped>').not.toBeNull();
    const body = (rule?.[1] ?? '').replace(/\s+/g, ' ');
    expect(body, 'marge intérieure de 12 px').toContain('padding: 12px');
    expect(body, 'padding compris dans la taille de la section').toContain('box-sizing: border-box');

    // La colonne d'assistant ne reçoit AUCUNE règle de marge/padding de la part de
    // l'écran : elle reste collée au bord droit, pleine hauteur (AssistantPanel.vue
    // n'est pas concerné par ce contrat).
    expect(
      dashboardSource,
      'aucune marge ni padding n\'est ajouté à la colonne d\'assistant',
    ).not.toMatch(/\.assistant-panel[^{}]*\{[^}]*(?:padding|margin)/);
  });

  // Garde structurelle : la section de la grille porte sa classe (rendue par le
  // composant — la marge elle-même est vérifiée sur la source au test précédent).
  it('Scenario: marge_du_corps — la section de la grille est rendue avec sa classe', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url.startsWith('/api/v1/dashboards/resolve')) {
        return json({
          origin: 'default',
          dashboard: view({ title: 'Écran', widgets: [widget('m', 'markdown', 'note')] }),
        } satisfies Resolved);
      }
      return undefined;
    });
    const { wrapper } = await mountScreen({ scope: 'home' });

    expect(wrapper.find('section.dashboard-screen__grid').exists(), 'section de la grille').toBe(true);
  });

  it('Bandeau de contexte — éléments de ScreenContextBar montés sur project et sandbox, absents de l\'accueil ; aucun h1 d\'écran', async () => {
    setupFetch((method, url) => {
      if (method === 'GET' && url.startsWith('/api/v1/dashboards/resolve')) {
        return json({
          origin: 'default',
          dashboard: view({ title: 'Écran', widgets: [widget('m', 'markdown', 'note')] }),
        } satisfies Resolved);
      }
      return undefined;
    });

    const { wrapper: projet } = await mountScreen({ scope: 'project', projectName: 'foo' });
    expect(projet.findComponent(ScreenContextBar).exists(), 'écran projet').toBe(true);
    // Barre unique (shell.sdd « Barre de contexte », ScreenContextBar.sdd « Une seule
    // barre ») : le composant ne rend plus de bandeau ni de `h1` ; ses pastilles et ses
    // boutons sont posés dans la barre du haut par `ContextActions` — rendus ici en
    // place (écran monté seul, sans emplacement `#ctx-actions`).
    expect(projet.find('[data-test="project-state"]').exists(), 'pastille d\'état du projet').toBe(true);
    // « barre de contexte en icônes » (2026-12-24) : plus de bouton « Retour » — la
    // navigation le permet.
    expect(projet.find('[data-test="context-back"]').exists(), 'plus de bouton « Retour »').toBe(false);
    // Aucun en-tête ni titre d'écran : le nom du projet va au dernier segment du fil
    // d'Ariane de la barre du haut.
    expect(projet.findAll('header'), 'aucun en-tête dans l\'écran').toHaveLength(0);
    expect(projet.find('[data-test="project-name"]').exists(), 'pas de titre projet dans l\'écran').toBe(false);
    expect(projet.find('[data-test="screen-title"]').exists(), 'pas de h1 d\'écran').toBe(false);

    const { wrapper: sandbox } = await mountScreen({ scope: 'sandbox', projectName: 'foo', sandboxName: 'sb1' });
    expect(sandbox.findComponent(ScreenContextBar).exists(), 'écran sandbox').toBe(true);
    // « barre de contexte en icônes » (2026-12-24) : plus de « Retour au projet » ; le
    // nom du projet est un lien vers le projet.
    expect(sandbox.find('[data-test="back-to-project"]').exists(), 'plus de « Retour au projet »').toBe(false);
    expect(sandbox.find('[data-test="project"]').exists(), 'le nom du projet est un lien').toBe(true);
    expect(sandbox.findAll('header'), 'aucun en-tête dans l\'écran').toHaveLength(0);
    expect(sandbox.find('[data-test="screen-title"]').exists(), 'pas de h1 d\'écran').toBe(false);

    const { wrapper: accueil } = await mountScreen({ scope: 'home' });
    expect(accueil.findComponent(ScreenContextBar).exists(), 'accueil sans bandeau').toBe(false);
    expect(accueil.find('[data-test="project-state"]').exists(), 'accueil sans élément de contexte').toBe(false);
    expect(accueil.find('[data-test="screen-title"]').exists(), 'pas de h1 d\'écran').toBe(false);
  });

  it('Scenario: personnaliser en icône — « Personnaliser » et « Assistant » sont des boutons à icône nommés', async () => {
    setupFetch(respondHomeWithChat());
    const { wrapper } = await mountScreen({ scope: 'home' });

    const customize = wrapper.get('[data-test="btn-customize"]');
    expect(customize.find('svg').exists(), '« Personnaliser » à icône').toBe(true);
    expect(customize.text(), '« Personnaliser » : aucun texte visible').toBe('');
    expect(customize.attributes('aria-label')).toBe('Personnaliser');
    expect(customize.attributes('title')).toBe('Personnaliser');

    const assistant = wrapper.get('[data-test="btn-assistant"]');
    expect(assistant.find('svg').exists(), '« Assistant » à icône').toBe(true);
    expect(assistant.text(), '« Assistant » : aucun texte visible').toBe('');
    expect(assistant.attributes('aria-label')).toBe('Assistant');
    expect(assistant.attributes('title')).toBe('Assistant');
  });

  it('Scenario: personnaliser en icône — le mot « tableau » désignant un dashboard disparaît (« dashboard »)', async () => {
    // État de chargement : la résolution ne revient jamais — l'écran reste en chargement.
    setupFetch(() => new Promise<Response>(() => {}));
    const { wrapper: chargement } = await mountScreen({ scope: 'home' });
    expect(chargement.get('[data-test="screen-loading"]').text()).toBe('Chargement du dashboard…');
    chargement.unmount();

    // Barre du tableau éphémère.
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/dashboards/resolve?scope=project&project=foo') {
        return json({
          origin: 'default',
          dashboard: view({ title: 'Écran', widgets: [widget('m', 'markdown', 'note')] }),
        } satisfies Resolved);
      }
      return undefined;
    });
    const ephemeral = view({
      kind: 'ephemeral',
      title: 'Éphémère',
      widgets: [widget('e', 'markdown', 'note éphémère')],
    });
    const { wrapper: ephemeride } = await mountScreen({
      scope: 'project',
      projectName: 'foo',
      ephemeral,
    });
    const bar = ephemeride.get('[data-test="ephemeral-bar"]');
    expect(bar.text()).toContain('Dashboard éphémère');
    expect(ephemeride.get('[data-test="btn-back-dashboard"]').text()).toBe('Revenir au dashboard');
    expect(bar.text().toLowerCase(), 'plus le mot « tableau » dans la barre').not.toContain('tableau');

    // Tableau complémentaire sans identifiant : le message interne renommé aussi.
    const { wrapper: sansId } = await mountScreen({ scope: 'complementary' });
    expect(sansId.get('[data-test="screen-error"]').text()).toContain('dashboard complémentaire sans identifiant');
  });

  it('Scenario: geste d\'en-tête en échec — le message du serveur est affiché dans l\'écran, aucune exception non gérée', async () => {
    const row = {
      id: 42,
      screen: 'project/foo',
      kind: 'complementary',
      title: 'Ops',
      body: { layout: { columns: 12 }, widgets: [widget('m', 'markdown', 'ops')] },
    };
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/dashboards/42') return json(row);
      if (method === 'PUT' && url === '/api/v1/dashboards/42') {
        return json({ error: 'VNL-APP-DSH-012: titre refusé' }, 500);
      }
      if (method === 'DELETE' && url === '/api/v1/dashboards/42') {
        return json({ error: 'VNL-APP-DSH-013: suppression refusée' }, 500);
      }
      return undefined;
    });

    // Renommage refusé : le message du serveur s'affiche dans l'écran.
    const { wrapper: renommage } = await mountScreen({
      scope: 'complementary',
      projectName: 'foo',
      dashboardId: 42,
    });
    await renommage.get('[data-test="btn-rename"]').trigger('click');
    await renommage.get('[data-test="rename-input"]').setValue('Renommé');
    await renommage.get('[data-test="btn-rename-confirm"]').trigger('click');
    await settle();
    expect(renommage.get('[data-test="screen-action-error"]').text()).toContain('titre refusé');

    // Suppression refusée : idem, dans un écran neuf (le formulaire de renommage
    // refusé reste ouvert — pas de bouton de suppression pendant ce temps).
    const { wrapper: suppression } = await mountScreen({
      scope: 'complementary',
      projectName: 'foo',
      dashboardId: 42,
    });
    await suppression.get('[data-test="btn-delete"]').trigger('click');
    await suppression.get('[data-test="btn-delete-confirm"]').trigger('click');
    await settle();
    expect(suppression.get('[data-test="screen-action-error"]').text()).toContain('suppression refusée');
  });

  it('Scenario: fin de tour de chat — les workflows et les runs sont relus, sans squelette entre-temps', async () => {
    let lectureRuns = 0;
    // Remplacé par le responder dès que la relecture des runs est retenue (exécuteur
    // synchrone) : le test la relâche à la fin.
    let relancer: (res: Response) => void = () => {};
    const spy = setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/dashboards/resolve?scope=sandbox&sandbox=sb1') {
        return json({
          origin: 'default',
          dashboard: view({
            screen: 'sandbox/sb1',
            title: 'Vue de sb1',
            widgets: [widget('chat', 'chat'), widget('wf', 'workflows'), widget('runs', 'runs')],
          }),
        } satisfies Resolved);
      }
      if (method === 'GET' && url === '/api/projects/demo/workflows') return json([]);
      if (method === 'GET' && url === '/api/sandboxes/sb1/runs?limit=50&since=14') {
        lectureRuns += 1;
        if (lectureRuns === 1) return json([]);
        // Relecture retenue : on observe l'affichage PENDANT qu'elle est en cours.
        return new Promise<Response>((resolve) => {
          relancer = (res) => resolve(res);
        });
      }
      return undefined;
    });
    const { wrapper } = await mountScreen({ scope: 'sandbox', projectName: 'demo', sandboxName: 'sb1' });

    // Les clés workflows et runs sont lues une fois.
    const nb = (url: string): number => spy.mock.calls.filter(([u]) => u === url).length;
    expect(nb('/api/projects/demo/workflows')).toBe(1);
    expect(nb('/api/sandboxes/sb1/runs?limit=50&since=14')).toBe(1);
    expect(wrapper.findComponent(ContextChat).exists()).toBe(true);

    // Fin de tour : le chat relaie, l'écran relit workflows et runs — SANS squelette.
    wrapper.findComponent(ContextChat).vm.$emit('turn-finished');
    await settle();
    expect(nb('/api/projects/demo/workflows'), 'workflows relu').toBe(2);
    expect(nb('/api/sandboxes/sb1/runs?limit=50&since=14'), 'runs relus').toBe(2);
    expect(wrapper.text(), 'les runs gardent leur contenu pendant la relecture').toContain('Aucun run.');
    expect(wrapper.find('[data-test="screen-loading"]').exists()).toBe(false);

    relancer?.(json([]));
    await settle();
    expect(nb('/api/sandboxes/sb1/runs?limit=50&since=14')).toBe(2);
  });
});

describe('DashboardScreen — colonne d\'assistant (shell.sdd « Montage dans les écrans », DashboardScreen.sdd « Colonne d\'assistant »)', () => {
  it('Scenario: panneau_monte_dans_les_ecrans — à 1280 px le chat est dans un complementary avec poignée separator, plus d\'aside à largeur figée', async () => {
    setViewportWidth(1280);
    setupFetch(respondHomeWithChat());
    const { wrapper } = await mountScreen({ scope: 'home' });

    const panel = wrapper.get('[role="complementary"]');
    expect(panel.attributes('aria-label'), 'le panneau est nommé « Assistant »').toBe('Assistant');
    expect(panel.find('[data-test="context-chat-stub"]').exists(), 'le chat est dans le panneau').toBe(true);
    expect(panel.find('[role="separator"]').exists(), 'poignée de redimensionnement à md et plus').toBe(true);
    // Le panneau est un frère de la grille dans `main`.
    expect(wrapper.get('[data-test="screen-body"]').find('[role="complementary"]').exists()).toBe(true);

    // Plus d'`aside` à largeur figée : ni dans le DOM, ni dans le source.
    expect(wrapper.find('[data-test="chat-slot"]').exists()).toBe(false);
    expect(SCREEN_SOURCE).not.toContain('clamp(280px');
    expect(SCREEN_SOURCE).not.toContain('dashboard-screen__chat');
  });

  // Dernière phrase du Scenario panneau_monte_dans_les_ecrans : « la largeur choisie
  // est la même sur l'écran projet » — la largeur mémorisée (clé
  // `vanyline.assistant.width`) est relue par chaque écran qui monte le panneau.
  it('Scenario: panneau_monte_dans_les_ecrans — la largeur choisie est la même sur l\'écran projet', async () => {
    setViewportWidth(1280);
    // Largeur réglée avant le montage des deux écrans (comme un réglage au navigateur).
    localStorage.setItem('vanyline.assistant.width', '480');
    setupFetch((method, url) => {
      if (method === 'GET' && url === '/api/v1/dashboards/resolve?scope=home') {
        return json({
          origin: 'default',
          dashboard: view({ screen: 'home', title: 'Accueil', widgets: [widget('chat', 'chat')] }),
        } satisfies Resolved);
      }
      if (method === 'GET' && url === '/api/v1/dashboards/resolve?scope=project&project=foo') {
        return json({
          origin: 'default',
          dashboard: view({ title: 'Projet foo', widgets: [widget('chat', 'chat')] }),
        } satisfies Resolved);
      }
      return undefined;
    });

    const { wrapper: accueil } = await mountScreen({ scope: 'home' });
    const { wrapper: projet } = await mountScreen({ scope: 'project', projectName: 'foo' });

    const largeurAccueil = panelStyle(accueil);
    const largeurProjet = panelStyle(projet);
    expect(largeurAccueil, 'panneau de l\'accueil à la largeur mémorisée').toContain('width: 480px');
    expect(largeurProjet, 'panneau de l\'écran projet à la même largeur').toContain('width: 480px');
  });

  it('bouton « Assistant » — icône dans la barre, aria-pressed, ouvre et ferme le panneau, état mémorisé dans vanyline.assistant.open', async () => {
    setupFetch(respondHomeWithChat());
    const { wrapper } = await mountScreen({ scope: 'home' });

    const button = wrapper.get('[data-test="btn-assistant"]');
    // « personnaliser en icône » (2026-12-24) : bouton à icône nommé par `aria-label`
    // et `title` du même texte, plus de texte visible.
    expect(button.find('svg').exists(), 'bouton à icône').toBe(true);
    expect(button.text(), 'aucun texte visible').toBe('');
    expect(button.attributes('aria-label')).toBe('Assistant');
    expect(button.attributes('title')).toBe('Assistant');
    // Ouvert par défaut à partir de md.
    expect(button.attributes('aria-pressed')).toBe('true');
    expect(panelStyle(wrapper), 'panneau ouvert').not.toContain('display: none');

    // Fermer puis rouvrir par le bouton : l'état est mémorisé.
    await button.trigger('click');
    expect(button.attributes('aria-pressed')).toBe('false');
    expect(panelStyle(wrapper), 'le panneau fermé masque le contenu').toContain('display: none');
    expect(localStorage.getItem('vanyline.assistant.open')).toBe('false');

    await button.trigger('click');
    expect(button.attributes('aria-pressed')).toBe('true');
    expect(panelStyle(wrapper), 'rouvert').not.toContain('display: none');
    expect(localStorage.getItem('vanyline.assistant.open')).toBe('true');

    // Le bouton de fermeture du panneau ferme aussi le panneau.
    await wrapper.get('[aria-label="Fermer"]').trigger('click');
    expect(button.attributes('aria-pressed')).toBe('false');
    expect(localStorage.getItem('vanyline.assistant.open')).toBe('false');
  });

  it('fermé par défaut sous 768 px ; l\'état mémorisé prime ; un stockage illisible vaut le défaut sans erreur', async () => {
    // Sous md : fermé par défaut (la feuille plein écran couvrirait l'écran).
    setViewportWidth(360);
    setupFetch(respondHomeWithChat());
    const { wrapper: mobile } = await mountScreen({ scope: 'home' });
    expect(mobile.get('[data-test="btn-assistant"]').attributes('aria-pressed')).toBe('false');
    expect(panelStyle(mobile), 'fermé sous md').toContain('display: none');
    mobile.unmount();

    // L'état mémorisé prime sur le défaut.
    setViewportWidth(1280);
    localStorage.setItem('vanyline.assistant.open', 'false');
    const { wrapper: ferme } = await mountScreen({ scope: 'home' });
    expect(ferme.get('[data-test="btn-assistant"]').attributes('aria-pressed')).toBe('false');
    expect(panelStyle(ferme), 'fermé par l\'état mémorisé').toContain('display: none');
    ferme.unmount();

    setViewportWidth(360);
    localStorage.setItem('vanyline.assistant.open', 'true');
    const { wrapper: ouvert } = await mountScreen({ scope: 'home' });
    expect(ouvert.get('[data-test="btn-assistant"]').attributes('aria-pressed')).toBe('true');
    expect(panelStyle(ouvert), 'ouvert par l\'état mémorisé').not.toContain('display: none');
    ouvert.unmount();

    // Stockage illisible (refusé) : le défaut s'applique, jamais d'erreur.
    localStorage.clear();
    setViewportWidth(1280);
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation((key: string) => {
      if (key === 'vanyline.assistant.open') throw new Error('stockage illisible');
      return null;
    });
    const { wrapper: defense } = await mountScreen({ scope: 'home' });
    expect(defense.get('[data-test="btn-assistant"]').attributes('aria-pressed')).toBe('true');
  });

  it("le chat n'est pas remonté quand on ferme puis rouvre le panneau — monté une seule fois", async () => {
    setViewportWidth(1280);
    setupFetch(respondHomeWithChat());
    const { wrapper } = await mountScreen({ scope: 'home' });

    expect(chatStub.mounts, 'le chat est monté une seule fois').toBe(1);
    const instance = wrapper.findComponent(ContextChat).vm;

    // Fermé par le panneau du chat, rouvert par le bouton de la barre : le panneau
    // fermé masque le contenu, il ne le détruit pas.
    await wrapper.get('[aria-label="Fermer"]').trigger('click');
    await settle();
    expect(panelStyle(wrapper), 'fermé').toContain('display: none');
    expect(chatStub.mounts, 'fermer ne démonte pas le chat').toBe(1);

    await wrapper.get('[data-test="btn-assistant"]').trigger('click');
    await settle();
    expect(panelStyle(wrapper), 'rouvert').not.toContain('display: none');
    expect(wrapper.findComponent(ContextChat).vm, 'c est la même instance').toBe(instance);
    expect(chatStub.mounts, 'rouvrir ne remonte pas le chat').toBe(1);
  });
});