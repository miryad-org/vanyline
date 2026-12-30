import { mount, type VueWrapper } from '@vue/test-utils';
import { createAttachments, type Attachment } from '@vanyline/ui';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMemoryHistory, createRouter } from 'vue-router';
import { defineComponent, h } from 'vue';
import type { DashboardView, Resolved, Widget } from '@vanyline/protocol';
import { useSendToAssistant } from './sendToAssistant';
import DashboardScreen from './dashboards/DashboardScreen.vue';

// Scenarios de sendToAssistant.sdd — tâche 0.2.0 (le composable). Le bouton et
// les sources (mémoire, santé, flux, artefact) sont les tâches 0.2.1/0.2.2 ;
// ce fichier verrouille ici le contrat du composable que ces sources utiliseront :
// `useSendToAssistant()` joint au registre `ide-attachments` injecté puis appelle
// `open-assistant` injecté — et n'envoie rien (`sendToAssistant.sdd`, Exposes,
// Must not « envoyer un message »).

/** Composant sonde : enregistre ce que `useSendToAssistant()` rend, appelé en
 *  setup (le composable injecte — il doit être appelé pendant la montée). */
const captured = vi.hoisted(() => ({ send: [] as Array<unknown> }));
const Probe = defineComponent({
  setup() {
    captured.send.push(useSendToAssistant());
    return () => h('div', { 'data-test': 'probe' });
  },
});

function mountProbe() {
  mount(Probe);
  return captured.send.at(-1);
}

describe('sendToAssistant — Scenario « joindre une mémoire » (le composable)', () => {
  // Le Scenario complet (corps chargé au clic, pièce dans la saisie) arrive avec
  // le bouton mémoire (tâche 0.2.1) ; ici, le contrat du composable qu'il exercise :
  // la pièce est jointe au registre, l'assistant est ouvert, RIEN n'est envoyé.
  it('send joint la pièce au registre injecté puis ouvre l\'assistant ; rien n\'est envoyé', () => {
    const registry = createAttachments();
    const ordre: string[] = [];
    const attacher = registry.attach.bind(registry);
    const attachSpy = vi.spyOn(registry, 'attach').mockImplementation((piece) => {
      ordre.push('attach');
      return attacher(piece);
    });
    const takeSpy = vi.spyOn(registry, 'takeMessage');
    const open = vi.fn(() => {
      ordre.push('open');
    });

    mount(Probe, {
      global: { provide: { 'ide-attachments': registry, 'open-assistant': open } },
    });

    const send = captured.send.at(-1) as ((piece: Attachment) => void) | null | undefined;
    expect(send, 'avec registre, le composable rend send').not.toBeNull();
    send!({
      kind: 'mémoire',
      label: 'Titre de la mémoire',
      source: 'memoire-42',
      text: 'corps chargé au clic',
    });

    // Joint au registre, dans l'ordre : attach puis open (`sendToAssistant.sdd`, Exposes).
    expect(ordre).toEqual(['attach', 'open']);
    expect(open).toHaveBeenCalledTimes(1);
    // La pièce attend dans la saisie (le registre la garde en attente).
    expect(attachSpy).toHaveBeenCalledTimes(1);
    expect(registry.pending.value).toHaveLength(1);
    expect(registry.pending.value[0]).toMatchObject({
      kind: 'mémoire',
      label: 'Titre de la mémoire',
      source: 'memoire-42',
      text: 'corps chargé au clic',
    });
    // Rien n'est envoyé : la composition (chemin de l'envoi) n'est jamais appelée
    // (`sendToAssistant.sdd`, Must not « envoyer un message »).
    expect(takeSpy).not.toHaveBeenCalled();
  });
});

describe('sendToAssistant — Exposes « null sans registre »', () => {
  it('sans registre « ide-attachments », useSendToAssistant() rend null (le bouton n\'est pas rendu)', () => {
    // Le composable est appelé en setup, sans fournisseur : null.
    expect(mountProbe()).toBeNull();
  });
});

// -----------------------------------------------------------------------------
// Scenario « un vrai écran de tableau » (sendToAssistant.sdd, tâche 0.2.0
// « fournisseur dans DashboardScreen »).
//
// Le test monte `DashboardScreen` — PAS `DashboardRenderer` seul : l'écran retire
// le widget `chat` du tableau qu'il passe au rendu et le monte dans
// `AssistantPanel`, c'est donc l'ÉCRAN qui doit fournir le registre
// `ide-attachments` et l'action `open-assistant` (ouvre le panneau) à la grille ET
// au chat du panneau — sinon les widgets de la grille ne trouvent pas de registre
// et aucun bouton « Envoyer à l'assistant » n'apparaît.
//
// Le chat est monté RÉELLEMENT (pas la souche de DashboardScreen.spec.ts) : c'est
// SA saisie qui doit montrer la pièce. Les API de l'écran (résolution du tableau,
// flux, mémoire) et celles du chat (profils de modèle, agent effectif, session,
// historique) sont mockées au niveau de `fetch` — mêmes défauts que
// ContextChat.spec.ts.
// -----------------------------------------------------------------------------

type Responder = (method: string, url: string) => Response | undefined;

function setupFetch(respond: Responder) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
    const method = (init?.method ?? 'GET').toUpperCase();
    const url = typeof input === 'string' ? input : String(input);
    const res = respond(method, url);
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

function widget(id: string, type: string): Widget {
  return { id, type, config: {}, x: 0, y: 0, w: 6, h: 4 };
}

function dashboardWith(widgets: Widget[]): DashboardView {
  return {
    id: null,
    screen: 'project/foo',
    kind: 'default',
    title: 'Tableau',
    layout: { columns: 12 },
    widgets,
  };
}

/** L'entrée de flux que le test envoie. */
const FEED_ENTRY = {
  id: 1,
  source_id: 1,
  source_label: 'Releases',
  title: 'Release v1.2.0',
  link: 'https://example.org/releases/v1.2.0',
  published_at: '2026-12-29T08:00:00Z',
  summary: 'Corrections et améliorations',
  content: null,
  read: false,
};

/** Répond à l'écran projet : résolution du tableau (avec les widgets passés), flux
 *  et mémoire du projet (entrées de flux, mémoire vide), puis les API du chat
 *  (profil de modèle, agent effectif, session, liste vide, historique vide) —
 *  mêmes défauts que ContextChat.spec.ts. */
function respondProjectScreen(widgets: Widget[]): Responder {
  return (method, url) => {
    if (method === 'GET' && url === '/api/v1/dashboards/resolve?scope=project&project=foo') {
      return json({ origin: 'default', dashboard: dashboardWith(widgets) } satisfies Resolved);
    }
    if (method === 'GET' && url.startsWith('/api/v1/lymaille/memories')) return json({ items: [] });
    if (method === 'GET' && url === '/api/projects/foo/feeds') return json([]);
    if (method === 'GET' && url.startsWith('/api/projects/foo/feeds/entries')) return json([FEED_ENTRY]);
    if (method === 'GET' && url === '/api/v1/lymaille_profiles') return json([{ id: 1, name: 'petit' }]);
    if (method === 'GET' && url === '/api/agent-choices/effective?context=H_project_foo') {
      return json({ agent: 'G_project', fallback: [] });
    }
    if (method === 'POST' && url === '/api/v1/lymaille/conversations') {
      return json({ id: 'sess-1', kind: 'work', agent_id: 'G_project', context: 'H_project_foo' });
    }
    if (method === 'GET' && url.startsWith('/api/v1/lymaille/conversations') && !url.includes('/sess-1/')) {
      return json({ items: [] });
    }
    if (method === 'GET' && url.startsWith('/api/v1/lymaille/conversations/sess-1/history')) {
      return json({ events: [] });
    }
    return undefined;
  };
}

const settle = async (rounds = 6): Promise<void> => {
  for (let i = 0; i < rounds; i += 1) await new Promise((resolve) => setTimeout(resolve, 0));
};

/** Style inline du panneau d'assistant (même garde que DashboardScreen.spec.ts :
 *  jsdom met `getComputedStyle` en cache — on lit l'attribut `style`). */
function panelStyle(wrapper: VueWrapper): string {
  return wrapper.get('[role="complementary"]').attributes('style') ?? '';
}

async function mountProjectScreen(): Promise<VueWrapper> {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/', name: 'home', component: { render: () => null } },
      { path: '/p/:projectName', name: 'project', component: { render: () => null }, props: true },
    ],
  });
  await router.push('/');
  await router.isReady();
  const wrapper = mount(DashboardScreen, {
    props: { scope: 'project', projectName: 'foo' } as unknown as InstanceType<
      typeof DashboardScreen
    >['$props'],
    global: { plugins: [router] },
  });
  await settle();
  return wrapper;
}

describe('sendToAssistant — Scenario « un vrai écran de tableau » (fournisseur DashboardScreen)', () => {
  beforeEach(() => {
    localStorage.clear();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    localStorage.clear();
  });

  it('Scenario: un vrai écran de tableau — envoyer une entrée de flux ouvre le panneau et sa saisie montre la pièce', async () => {
    // Panneau d'assistant fermé au départ : l'état mémorisé prime (viewport 1024).
    localStorage.setItem('vanyline.assistant.open', 'false');
    const widgets = [widget('mem', 'memory'), widget('feed', 'feed'), widget('chat', 'chat')];
    const spy = setupFetch(respondProjectScreen(widgets));
    const wrapper = await mountProjectScreen();

    // Le chat de l'écran est monté dans le panneau d'assistant ; il a été RETIRÉ de
    // la grille : l'écran passe au rendu le tableau sans son widget `chat`.
    const panel = wrapper.get('[role="complementary"]');
    expect(panel.find('.context-chat').exists(), 'le chat est dans le panneau').toBe(true);
    expect(wrapper.find('[data-widget-id="chat"]').exists(), 'le chat n\'est plus dans la grille').toBe(false);

    // Le bouton de l'entrée de flux est là : l'écran a fourni le registre à la grille.
    const bouton = wrapper.get('[data-test="feed-send"]');
    expect(bouton.element.tagName, 'bouton natif').toBe('BUTTON');
    expect(bouton.text()).toBe("Envoyer à l'assistant");
    expect(panelStyle(wrapper), 'panneau fermé').toContain('display: none');

    await bouton.trigger('click');
    await settle();

    // Le panneau s'ouvre (l'action `open-assistant` ouvre le panneau) ; l'état est mémorisé.
    expect(panelStyle(wrapper), 'panneau ouvert').not.toContain('display: none');
    expect(localStorage.getItem('vanyline.assistant.open')).toBe('true');
    // Sa saisie montre la pièce `flux` (libellé : nature et titre de la pièce).
    const piece = panel.get('.chat-composer__piece');
    expect(piece.text()).toContain('flux');
    expect(piece.text()).toContain('Release v1.2.0');
    // Rien n'est envoyé : aucune requête de message n'est émise
    // (sendToAssistant.sdd, Must not « envoyer un message »).
    expect(
      spy.mock.calls.some(([url]) => String(url).includes('/conversations/sess-1/messages')),
      'rien n\'est envoyé',
    ).toBe(false);
  });

  it('Scenario: un vrai écran de tableau — sur un tableau sans chat, aucun bouton', async () => {
    setupFetch(respondProjectScreen([widget('mem', 'memory'), widget('feed', 'feed')]));
    const wrapper = await mountProjectScreen();

    // Pas de colonne d'assistant : l'écran n'a pas de chat à part.
    expect(wrapper.find('[role="complementary"]').exists()).toBe(false);
    // Aucun bouton « Envoyer à l'assistant » nulle part : l'écran ne fournit pas de
    // registre, et le moteur ne trouve pas de widget `chat` dans le tableau.
    expect(wrapper.findAll('[data-test="feed-send"]')).toHaveLength(0);
    expect(
      wrapper.findAll('button').filter((b) => b.text() === "Envoyer à l'assistant"),
      'aucun bouton nommé « Envoyer à l\'assistant »',
    ).toHaveLength(0);
  });
});