import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMemoryHistory, createRouter } from 'vue-router';
import { mount } from '@vue/test-utils';
import type { lymaille } from '@vanyline/protocol';
import { ChatWindow, createAttachments } from '@vanyline/ui';
import ContextChat from './ContextChat.vue';
import { routes as appRoutes } from '../router';
import { installUiActions } from '../uiActions';

// Un test par Scenario de ContextChat.sdd — taggé par son titre.
// Le composant passe exclusivement par `./api/` : le stub porte le `fetch`
// global et le vrai client lymaille + backend de contexte tournent dans le test.

const { fetchSpy } = vi.hoisted(() => ({ fetchSpy: vi.fn() }));
vi.stubGlobal('fetch', fetchSpy);

interface Call {
  method: string;
  url: string;
  body?: Record<string, unknown>;
}
type Responder = (call: Call) => Response;

const calls: Call[] = [];
let routes: Responder[] = [];
/** Sessions « créées » côté serveur pendant le test (réponses dynamiques). */
let created: Array<{ id: string; context: string; agent: string | undefined }> = [];
let sessionCounter = 0;

function json(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'content-type': 'application/json' },
  });
}

function sse(text: string): Response {
  return new Response(text, { status: 200, headers: { 'content-type': 'text/event-stream' } });
}

/** Route ajoutée en tête : la dernière déclarée l'emporte sur les défauts. */
function on(method: string, url: string | RegExp, respond: Responder): void {
  const match = (call: Call): boolean =>
    call.method === method && (typeof url === 'string' ? call.url === url : url.test(call.url));
  routes.unshift((call) => (match(call) ? respond(call) : undefined as unknown as Response));
}

function calledWith(method: string, url: string): Call[] {
  return calls.filter((c) => c.method === method && c.url === url);
}

/** Laisse passer les promesses et les macrotâches (fetch mocké). */
async function settle(): Promise<void> {
  for (let i = 0; i < 10; i += 1) {
    await new Promise((resolve) => setTimeout(resolve, 0));
  }
}

function sessionItem(id: string, title = 'Session'): lymaille.SessionItem {
  return { id, title, agent: '', kind: 'work', turns: 0, review: null, armed: false, context: '', updated_at: '2026-12-01T00:00:00Z' };
}

/** Trames SSE d'un tour de texte complet. */
function turnSse(sessionId: string, text: string): string {
  return [
    'event: turn_started',
    `data: {"session":"${sessionId}","at":"2026-12-01T00:00:00Z","kind":{"type":"turn_started","turn":1}}`,
    '',
    'event: text_delta',
    `data: {"session":"${sessionId}","at":"2026-12-01T00:00:01Z","kind":{"type":"text_delta","turn":1,"text":"${text}"}}`,
    '',
    'event: turn_ended',
    `data: {"session":"${sessionId}","at":"2026-12-01T00:00:02Z","kind":{"type":"turn_ended","turn":1,"outcome":"valid","response":"${text}"}}`,
    '',
    '',
  ].join('\n');
}

/** Trames SSE d'un événement d'hôte (module `ui` de l'app, `ui_module.sdd`) suivi
 *  de la fin du tour. */
function hostSse(sessionId: string, kind: string, payload: unknown): string {
  return [
    'event: host',
    `data: {"session":"${sessionId}","at":"2026-12-01T00:00:01Z","kind":{"type":"host","kind":"${kind}","payload":${JSON.stringify(payload)}}}`,
    '',
    'event: turn_ended',
    `data: {"session":"${sessionId}","at":"2026-12-01T00:00:02Z","kind":{"type":"turn_ended","turn":1,"outcome":"valid","response":""}}`,
    '',
    '',
  ].join('\n');
}

/** Trames SSE d'un `todo_changed` (la liste COMPLÈTE, 0.2.0) suivi de la fin
 *  du tour. */
function todoSse(sessionId: string, items: lymaille.TodoEntry[]): string {
  return [
    'event: todo_changed',
    `data: {"session":"${sessionId}","at":"2026-12-01T00:00:01Z","kind":{"type":"todo_changed","items":${JSON.stringify(items)}}}`,
    '',
    'event: turn_ended',
    `data: {"session":"${sessionId}","at":"2026-12-01T00:00:02Z","kind":{"type":"turn_ended","turn":1,"outcome":"valid","response":""}}`,
    '',
    '',
  ].join('\n');
}

beforeEach(() => {
  calls.length = 0;
  routes = [];
  created = [];
  sessionCounter = 0;
  localStorage.clear();
  fetchSpy.mockReset();
  fetchSpy.mockImplementation(async (input: unknown, init?: RequestInit) => {
    const url = String(input);
    const method = init?.method ?? 'GET';
    const body = init?.body ? (JSON.parse(init.body as string) as Record<string, unknown>) : undefined;
    const call: Call = { method, url, body };
    calls.push(call);
    // Routes identifiées par leur chemin : la liste des sessions porte un query
    // posé par le client (`?limit=…`).
    const path = url.split('?')[0];
    for (const route of routes) {
      const res = route({ ...call, url: path });
      if (res) return res;
    }
    // Défauts lymaille : profils de modèle (vérification avant ouverture —
    // `GET /api/v1/lymaille_profiles`), création, liste, envoi 202, historique
    // vide, flux vide.
    if (method === 'GET' && path === '/api/v1/lymaille_profiles') {
      return json([{ id: 1, name: 'petit' }]);
    }
    if (method === 'POST' && path === '/api/v1/lymaille/conversations') {
      sessionCounter += 1;
      const id = `sess-${sessionCounter}`;
      created.push({ id, context: String(body?.context ?? ''), agent: body?.agent as string | undefined });
      return json({ id, kind: 'work', agent_id: body?.agent ?? '', context: body?.context ?? '' });
    }
    if (method === 'GET' && path === '/api/v1/lymaille/conversations') {
      return json({ items: created.map((c) => sessionItem(c.id)) });
    }
    if (method === 'POST' && /^\/api\/v1\/lymaille\/conversations\/[^/]+\/messages$/.test(path)) {
      return new Response(null, { status: 202 });
    }
    if (method === 'GET' && /^\/api\/v1\/lymaille\/conversations\/[^/]+\/history$/.test(path)) {
      return json({ events: [] });
    }
    if (method === 'GET' && /^\/api\/v1\/lymaille\/conversations\/[^/]+\/events$/.test(path)) {
      return sse('');
    }
    // Toute autre route : la page HTML de l'application en 200, comme le vrai
    // serveur (SPA same-origin) — jamais une erreur inventée.
    return new Response('<!doctype html><html><body>vanyline</body></html>', {
      status: 200,
      headers: { 'content-type': 'text/html' },
    });
  });
});

afterEach(() => {
  vi.clearAllMocks();
});

describe('ContextChat', () => {
  // Scenario: creation_de_la_conversation_du_contexte
  it('creation_de_la_conversation_du_contexte', async () => {
    mount(ContextChat, { props: { kind: 'project', data: { project_name: 'demo' } } });
    await settle();

    const posts = calledWith('POST', '/api/v1/lymaille/conversations');
    expect(posts).toHaveLength(1);
    expect(posts[0].body).toEqual({ context: 'H_project_demo', agent: 'G_project' });
  });

  // Scenario: session_imposee_par_l_appelant
  it('session_imposee_par_l_appelant', async () => {
    const wrapper = mount(ContextChat, {
      props: { kind: 'project', data: { project_name: 'demo' }, session: 'sess-a' },
    });
    await settle();

    // La session imposée est montrée telle quelle : aucune création.
    expect(calledWith('POST', '/api/v1/lymaille/conversations')).toHaveLength(0);
    // L'historique est chargé par chemin : le client y joint sa query
    // (`?scripts=true`, `contextChatBackend.sdd`).
    expect(
      calls.filter((c) => c.url.split('?')[0] === '/api/v1/lymaille/conversations/sess-a/history'),
    ).toHaveLength(1);

    // La prop change : le composant suit vers la seconde session, sans créer.
    await wrapper.setProps({ session: 'sess-b' });
    await settle();
    expect(
      calls.filter((c) => c.url.split('?')[0] === '/api/v1/lymaille/conversations/sess-b/history'),
    ).toHaveLength(1);
    expect(calledWith('POST', '/api/v1/lymaille/conversations')).toHaveLength(0);
  });

  // Scenario: fermer_la_session
  it('fermer_la_session', async () => {
    const wrapper = mount(ContextChat, { props: { kind: 'project', data: { project_name: 'demo' } } });
    await settle();

    // Garde anti-vacuité : une session est ouverte et annoncée à l'appelant.
    expect(wrapper.emitted('update:session')?.at(-1)).toEqual(['sess-1']);

    // L'utilisateur la ferme (« × » de ChatWindow).
    await wrapper.find('button[title="Fermer la session"]').trigger('click');
    await settle();

    // `update:session` est émis avec `null` (le panneau de l'IDE se ferme sur
    // ce signal) — et le composant ne rouvre pas de session tout seul.
    expect(wrapper.emitted('update:session')?.at(-1)).toEqual([null]);
    expect(wrapper.emitted('update:session')).toHaveLength(2);
  });

  // Scenario: reutilisation_de_la_conversation
  it('reutilisation_de_la_conversation', async () => {
    localStorage.setItem(
      'vanyline.chat.H_project_demo',
      JSON.stringify([{ id: 'sess-7', createdAt: '2026-12-01T00:00:00Z' }]),
    );
    on('GET', '/api/v1/lymaille/conversations', () => json({ items: [sessionItem('sess-7')] }));

    mount(ContextChat, { props: { kind: 'project', data: { project_name: 'demo' } } });
    await settle();

    // Aucune création : la session mémorisée existe côté serveur.
    expect(calledWith('POST', '/api/v1/lymaille/conversations')).toHaveLength(0);
    // L'historique de la session existante est chargé (par chemin : le client
    // y joint sa query, cf. `contextChatBackend.sdd`).
    expect(calls.filter((c) => c.url.split('?')[0] === '/api/v1/lymaille/conversations/sess-7/history')).toHaveLength(1);
  });

  // Scenario: aucun_selecteur
  it('aucun_selecteur', async () => {
    const wrapper = mount(ContextChat, { props: { kind: 'project', data: { project_name: 'demo' } } });
    await settle();

    // Garde anti-vacuité : le chat est bien rendu.
    expect(wrapper.findComponent(ChatWindow).exists()).toBe(true);
    // Ni sélecteur d'agent, ni sélecteur de profil de modèle.
    expect(wrapper.find('select[aria-label="Agent"]').exists()).toBe(false);
    expect(wrapper.find('select[aria-label^="Modèle"]').exists()).toBe(false);
  });

  // Scenario: choisir un agent externe
  it('choisir un agent externe', async () => {
    on('GET', '/api/acp-agents', () =>
      json([
        { id: 7, name: 'claude', command: 'claude', args: [], env: {}, nativeTools: false },
      ]),
    );

    const wrapper = mount(ContextChat, {
      props: { kind: 'sandbox', data: { owner: 'ana', sandbox: 'dev' } },
    });
    await settle();

    // Garde anti-vacuité : le chat est bien rendu sur l'écran de sandbox.
    expect(wrapper.findComponent(ChatWindow).exists()).toBe(true);

    // La liste « Agent » propose « Vanyline » (défaut) puis chaque déclaration.
    const select = wrapper.get('select[aria-label="Agent"]');
    const options = select.findAll('option');
    expect(options).toHaveLength(2);
    expect(options[0]!.text()).toBe('Vanyline');
    expect(options[0]!.attributes('value')).toBe('');
    expect(options[1]!.text()).toBe('claude');
    expect(options[1]!.attributes('value')).toBe('acp:7');

    // L'utilisateur la choisit : une conversation est créée avec
    // `agent: "acp:7"` et montrée ; la valeur suit la session montrée.
    await select.setValue('acp:7');
    await settle();

    const posts = calledWith('POST', '/api/v1/lymaille/conversations');
    expect(posts).toHaveLength(2);
    expect(posts[1]!.body).toEqual({ context: 'H_sandbox_ana_dev', agent: 'acp:7' });
    expect(wrapper.emitted('update:session')?.at(-1)).toEqual(['sess-2']);
    expect((wrapper.get('select[aria-label="Agent"]').element as HTMLSelectElement).value).toBe(
      'acp:7',
    );

    // « + » en crée une autre avec le même agent (la préférence vaut pour les
    // sessions suivantes de ce contexte).
    await wrapper.get('button[title="Nouvelle session"]').trigger('click');
    await settle();

    const allPosts = calledWith('POST', '/api/v1/lymaille/conversations');
    expect(allPosts).toHaveLength(3);
    expect(allPosts[2]!.body).toEqual({ context: 'H_sandbox_ana_dev', agent: 'acp:7' });
    expect(wrapper.emitted('update:session')?.at(-1)).toEqual(['sess-3']);
  });

  // Scenario: pas de choix ailleurs
  it('pas de choix ailleurs', async () => {
    // Même avec des déclarations lisibles, l'écran de projet n'a rien : la
    // route des déclarations n'est même pas consultée.
    on('GET', '/api/acp-agents', () =>
      json([
        { id: 7, name: 'claude', command: 'claude', args: [], env: {}, nativeTools: false },
      ]),
    );

    const project = mount(ContextChat, {
      props: { kind: 'project', data: { project_name: 'demo' } },
    });
    await settle();

    expect(project.findComponent(ChatWindow).exists()).toBe(true);
    expect(project.find('select[aria-label="Agent"]').exists()).toBe(false);
    expect(calls.filter((c) => c.url.split('?')[0] === '/api/acp-agents')).toHaveLength(0);
    project.unmount();

    // Écran de sandbox sans déclaration : aucune liste « Agent », le chat
    // fonctionne comme avant.
    on('GET', '/api/acp-agents', () => json([]));

    const sandbox = mount(ContextChat, {
      props: { kind: 'sandbox', data: { owner: 'ana', sandbox: 'dev' } },
    });
    await settle();

    expect(sandbox.findComponent(ChatWindow).exists()).toBe(true);
    expect(sandbox.find('select[aria-label="Agent"]').exists()).toBe(false);
  });

  // Must (contextChatBackend.sdd, 0.2.0) : « Une préférence visant une
  // déclaration disparue est retirée et l'agent de vanyline s'ouvre. » Seule la
  // liste des déclarations, lue par le composant, permet de juger.
  it('une préférence visant une déclaration disparue est retirée', async () => {
    localStorage.setItem('vanyline.chat.agent.H_sandbox_ana_dev', 'acp:99');
    on('GET', '/api/acp-agents', () =>
      json([
        { id: 7, name: 'claude', command: 'claude', args: [], env: {}, nativeTools: false },
      ]),
    );

    const wrapper = mount(ContextChat, {
      props: { kind: 'sandbox', data: { owner: 'ana', sandbox: 'dev' } },
    });
    await settle();

    // La préférence visant la déclaration 99 (disparue) est retirée…
    expect(localStorage.getItem('vanyline.chat.agent.H_sandbox_ana_dev')).toBeNull();
    // …et l'agent de vanyline s'ouvre (table figée `G_sandbox` : la route de
    // l'agent effectif rend la page HTML, hors test).
    const posts = calledWith('POST', '/api/v1/lymaille/conversations');
    expect(posts).toHaveLength(1);
    expect(posts[0]!.body).toEqual({ context: 'H_sandbox_ana_dev', agent: 'G_sandbox' });
    // Le sélecteur propose la déclaration restante, sur « Vanyline ».
    const select = wrapper.get('select[aria-label="Agent"]');
    expect((select.element as HTMLSelectElement).value).toBe('');
  });

  // Scenario: aucun_profil_de_modele
  it('aucun_profil_de_modele', async () => {
    // La ressource des profils rend une page vide : le refus porte avant toute
    // création.
    on('GET', '/api/v1/lymaille_profiles', () => json([]));

    const wrapper = mount(ContextChat, { props: { kind: 'settings', data: {} } });
    await settle();

    const state = wrapper.find('.context-chat__no-profile');
    expect(state.exists()).toBe(true);
    expect(state.text()).toContain('Aucun profil de modèle');
    expect(state.text()).toContain('configuration');
    // Aucune conversation n'est créée : le refus porte avant l'ouverture.
    expect(calledWith('POST', '/api/v1/lymaille/conversations')).toHaveLength(0);
    // Le chat n'est pas monté : la saisie est désactivée (aucune saisie du tout).
    expect(wrapper.findComponent(ChatWindow).exists()).toBe(false);
    expect(wrapper.find('textarea').exists()).toBe(false);
  });

  // Scenario: fin_de_tour_notifie_l_appelant
  it('fin_de_tour_notifie_l_appelant', async () => {
    on('GET', /\/events$/, () => sse(turnSse('sess-1', 'salut')));

    const wrapper = mount(ContextChat, { props: { kind: 'project', data: { project_name: 'demo' } } });
    await settle();

    await wrapper.find('textarea').setValue('bonjour');
    await wrapper.find('form').trigger('submit');
    await settle();

    expect(wrapper.emitted('turn-finished')).toHaveLength(1);
  });

  // Couverture (validation du 2026-12-11) : envoi sur une session fermée
  // (`404` alors qu'elle figure dans la liste) — le port reprise la session et
  // réessaie une seule fois (`sendMessageWithResume`, `contextChatBackend.sdd`).
  it('envoi sur une session fermée : resume puis un seul réessai', async () => {
    let resumeCalls = 0;
    let messagePosts = 0;
    on('POST', /^\/api\/v1\/lymaille\/conversations\/[^/]+\/messages$/, () => {
      messagePosts += 1;
      if (messagePosts === 1) {
        return new Response('MRD-LYMAILLE-004: session not found', { status: 404 });
      }
      return new Response(null, { status: 202 });
    });
    on('POST', /^\/api\/v1\/lymaille\/conversations\/[^/]+\/resume$/, () => {
      resumeCalls += 1;
      return json({ id: 'sess-1', kind: 'work', agent_id: '', context: '', notices: [] });
    });

    const wrapper = mount(ContextChat, { props: { kind: 'project', data: { project_name: 'demo' } } });
    await settle();

    await wrapper.find('textarea').setValue('bonjour');
    await wrapper.find('form').trigger('submit');
    await settle();

    // Le premier envoi reçoit un `404` ; la session est reprise et le réessai
    // unique passe — pas de troisième envoi.
    expect(messagePosts).toBe(2);
    expect(resumeCalls).toBe(1);
  });

  // Scenario `les images passent par l'application` (images.sdd) : le corps
  // envoyé porte l'image au premier envoi ET à la reprise après une session
  // introuvable (`404` → `resume` → réessai) — le port de ContextChat ne les
  // perd pas en route.
  it("les images passent par l'application : premier envoi et reprise", async () => {
    // PNG factice : `readImage` ne valide que le type et la taille.
    const pngBytes = new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10]);
    const pngData = 'iVBORw0KGgo=';

    let messagePosts = 0;
    let resumeCalls = 0;
    on('POST', /^\/api\/v1\/lymaille\/conversations\/[^/]+\/messages$/, () => {
      messagePosts += 1;
      if (messagePosts === 1) return new Response(null, { status: 202 });
      if (messagePosts === 2) {
        return new Response('MRD-LYMAILLE-004: session not found', { status: 404 });
      }
      return new Response(null, { status: 202 });
    });
    on('POST', /^\/api\/v1\/lymaille\/conversations\/[^/]+\/resume$/, () => {
      resumeCalls += 1;
      return json({ id: 'sess-1', kind: 'work', agent_id: '', context: '', notices: [] });
    });

    const wrapper = mount(ContextChat, { props: { kind: 'project', data: { project_name: 'demo' } } });
    await settle();

    const pasteImage = async (): Promise<void> => {
      const paste = new Event('paste', { bubbles: true, cancelable: true });
      Object.defineProperty(paste, 'clipboardData', {
        value: { files: [new File([pngBytes], 'capture.png', { type: 'image/png' })] },
      });
      wrapper.find('textarea').element.dispatchEvent(paste);
      // FileReader (readImage) rend son résultat en macrotâche : on attend la
      // vignette, pas un nombre fixe de tours.
      await vi.waitFor(() => {
        expect(wrapper.find('.chat-composer__thumb').exists()).toBe(true);
      });
    };
    const send = async (text: string): Promise<void> => {
      await wrapper.find('textarea').setValue(text);
      await wrapper.find('form').trigger('submit');
      await settle();
      // Le tour est terminé (flux vide) : la saisie peut à nouveau envoyer.
      await vi.waitFor(() => {
        expect(wrapper.find('button[aria-label="Envoyer"]').exists()).toBe(true);
      });
    };

    // Premier message avec une image : le corps porte l'image.
    await pasteImage();
    await send('regarde');
    const sends = calledWith('POST', '/api/v1/lymaille/conversations/sess-1/messages');
    expect(sends).toHaveLength(1);
    expect(sends[0]?.body).toEqual({
      text: 'regarde',
      images: [{ mediaType: 'image/png', data: pngData }],
    });

    // Second message sur une session que le serveur ne connaît plus : `404`,
    // reprise, réessai — le corps porte l'image les deux fois.
    await pasteImage();
    await send('suite');
    const allSends = calledWith('POST', '/api/v1/lymaille/conversations/sess-1/messages');
    expect(allSends).toHaveLength(3);
    expect(resumeCalls).toBe(1);
    expect(allSends[1]?.body).toEqual({
      text: 'suite',
      images: [{ mediaType: 'image/png', data: pngData }],
    });
    expect(allSends[2]?.body).toEqual({
      text: 'suite',
      images: [{ mediaType: 'image/png', data: pngData }],
    });
  });

  // Scenario: erreur_d_un_tour
  it('erreur_d_un_tour', async () => {
    // Le flux du tour tombe en route : le tour échoue.
    on('GET', /\/events$/, () => {
      throw new Error('connexion perdue');
    });

    const wrapper = mount(ContextChat, { props: { kind: 'project', data: { project_name: 'demo' } } });
    await settle();

    await wrapper.find('textarea').setValue('bonjour');
    await wrapper.find('form').trigger('submit');
    await settle();

    // Un message lisible dans le chat…
    const errorEl = wrapper.find('.chat-error');
    expect(errorEl.exists()).toBe(true);
    expect(errorEl.text()).toContain('connexion perdue');
    // Le composant reste utilisable.
    expect(wrapper.find('.context-chat__no-profile').exists()).toBe(false);
    const textarea = wrapper.find('textarea');
    expect(textarea.exists()).toBe(true);
    expect((textarea.element as HTMLTextAreaElement).disabled).toBe(false);
    // Le tour a échoué mais il s'est terminé : `turn-finished` est émis une
    // fois (Scenario `fin_de_tour_notifie_l_appelant`).
    expect(wrapper.emitted('turn-finished')).toHaveLength(1);
  });

  // Scenario: aucun_secret_affiche
  it('aucun_secret_affiche', async () => {
    // Une configuration contenant une clé d'API : la ressource des profils de
    // modèle est lue (vérification avant ouverture) et la route des agents ne
    // l'est pas.
    const secret = 'sk-test-SECRET-123';
    on('GET', '/api/v1/lymaille_profiles', () => json([{ id: 1, name: 'petit', api_key: secret }]));
    on('GET', '/api/v1/agents', () => json([{ id: 1, name: 'system-config', api_key: secret }]));

    const wrapper = mount(ContextChat, { props: { kind: 'settings', data: {} } });
    await settle();

    // Garde anti-vacuité : le chat est bien rendu.
    expect(wrapper.findComponent(ChatWindow).exists()).toBe(true);
    // Aucune requête vers les agents : la clé ne peut pas les atteindre.
    expect(calls.filter((c) => c.url.includes('/api/v1/agents'))).toHaveLength(0);
    // La clé n'atteint pas le DOM, même présente dans la réponse du serveur.
    expect(wrapper.html()).not.toContain(secret);
    expect(wrapper.text()).not.toContain(secret);
  });

  // Scenario: feuille_plein_ecran_sous_md
  it('feuille_plein_ecran_sous_md', async () => {
    Object.defineProperty(window, 'innerWidth', { configurable: true, value: 360 });

    const wrapper = mount(ContextChat, { props: { kind: 'project', data: { project_name: 'demo' } } });
    await settle();

    // jsdom ne calcule pas la mise en page : on vérifie que la racine occupe
    // son conteneur sans largeur fixe imposée en ligne. Le rendu réel à 360 px
    // reste à vérifier visuellement.
    const root = wrapper.find('.context-chat');
    expect(root.exists()).toBe(true);
    expect(root.attributes('style')).toBeUndefined();
    // Garde anti-vacuité : le chat est bien rendu dans la racine.
    expect(wrapper.findComponent(ChatWindow).exists()).toBe(true);
  });

  // Scenario: la conversation d'un sous-agent s'ouvre
  it('la_conversation_d_un_sous_agent_s_ouvre', async () => {
    // La conversation courante porte une carte de sous-agent : sa reprise rend
    // la partie `data-subagent` (`subagent_started`, clôturé par `run_ended` —
    // `historyToAssistantParts`).
    const mainEvents: lymaille.SessionEvent[] = [
      { session: 'sess-main', at: '2026-12-01T00:00:00Z', kind: { type: 'user_message', turn: 1, text: 'inspecte le dépôt' } },
      { session: 'sess-main', at: '2026-12-01T00:00:01Z', kind: { type: 'subagent_started', run: 'r1', session: 'sub-1', agent: 'analyste' } },
      { session: 'sess-main', at: '2026-12-01T00:00:02Z', kind: { type: 'run_ended', run: 'r1', outcome: 'valid' } },
      { session: 'sess-main', at: '2026-12-01T00:00:03Z', kind: { type: 'turn_ended', turn: 1, outcome: 'valid', response: 'le sous-agent a rendu son rapport' } },
    ];
    // La session du sous-agent : sa TÂCHE (premier message), un script, sa
    // réponse.
    const subEvents: lymaille.SessionEvent[] = [
      { session: 'sub-1', at: '2026-12-01T00:00:00Z', kind: { type: 'user_message', turn: 1, text: 'la tâche confiée au sous-agent' } },
      { session: 'sub-1', at: '2026-12-01T00:00:01Z', kind: { type: 'script', agent: 'analyste', script: 'lire()', script_truncated: false, duration_ms: 120, result: 'sortie', truncated: false, error: null } },
      { session: 'sub-1', at: '2026-12-01T00:00:02Z', kind: { type: 'turn_ended', turn: 1, outcome: 'valid', response: 'rapport du sous-agent' } },
    ];
    on('GET', /\/conversations\/sess-main\/history/, () => json({ events: mainEvents }));
    on('GET', /\/conversations\/sub-1\/history/, () => json({ events: subEvents }));

    const wrapper = mount(ContextChat, {
      props: { kind: 'project', data: { project_name: 'demo' }, session: 'sess-main' },
    });
    await settle();

    // Garde anti-vacuité : la carte de sous-agent est bien rendue depuis
    // l'historique (partie `data-subagent`) — sans chargeur fourni par l'hôte,
    // elle n'offre PAS de bouton (« Voir la conversation » n'existe QUE si le
    // chargeur `subSessionLoaderKey` est fourni).
    expect(wrapper.find('.chat-subagent-card').exists()).toBe(true);
    const toggle = wrapper.find('.chat-subagent-card__toggle');
    expect(toggle.exists()).toBe(true);

    await toggle.trigger('click');

    // L'historique de la session du sous-agent est lu AVEC ses scripts
    // (`?scripts=true`).
    await vi.waitFor(() => {
      const reads = calls.filter((c) => c.url.startsWith('/api/v1/lymaille/conversations/sub-1/history'));
      expect(reads).toHaveLength(1);
      expect(reads[0]?.url).toContain('scripts=true');
    }, { timeout: 5000 });

    // Ses messages sont rendus dans la carte — la TÂCHE en premier.
    await vi.waitFor(() => {
      const card = wrapper.get('.chat-subagent-card__conversation');
      const text = card.text();
      expect(text).toContain('la tâche confiée au sous-agent');
      expect(text).toContain('rapport du sous-agent');
      expect(text.indexOf('la tâche confiée au sous-agent')).toBeLessThan(
        text.indexOf('rapport du sous-agent'),
      );
    }, { timeout: 5000 });

    // Sans changer la conversation courante : aucune session créée, l'historique
    // principal pas relu, ses messages et la saisie toujours là.
    expect(calledWith('POST', '/api/v1/lymaille/conversations')).toHaveLength(0);
    expect(
      calls.filter((c) => c.url.startsWith('/api/v1/lymaille/conversations/sess-main/history')),
    ).toHaveLength(1);
    expect(wrapper.text()).toContain('inspecte le dépôt');
    expect(wrapper.find('textarea').exists()).toBe(true);
  });

  // Handles de ContextChat.sdd : les événements d'hôte du flux (`onHostEvent` du
  // transport) sont passés à `handleHostEvent` (`../uiActions.sdd`). Bout en bout :
  // le VRAI ContextChat, le VRAI transport lymaille, un événement d'hôte `navigate`
  // dans le flux EN DIRECT — l'écran change sans clic (Scenario « navigation
  // immédiate » de uiActions.sdd). Un handler non branché fait échouer ce test :
  // la route ne change jamais.
  it('les_evenements_hote_du_flux_sont_passes_a_uiActions', async () => {
    const router = createRouter({ history: createMemoryHistory(), routes: appRoutes });
    installUiActions(router);
    await router.push('/');
    await router.isReady();

    on('GET', /\/events$/, () => sse(hostSse('sess-1', 'navigate', { to: 'project', project: 'web' })));

    const wrapper = mount(ContextChat, { props: { kind: 'project', data: { project_name: 'demo' } } });
    await settle();

    // Garde anti-vacuité : une session est ouverte et le tour peut être envoyé.
    expect(wrapper.findComponent(ChatWindow).exists()).toBe(true);

    await wrapper.find('textarea').setValue('ouvre le projet web');
    await wrapper.find('form').trigger('submit');
    await settle();

    expect(router.currentRoute.value.name).toBe('project');
    expect(router.currentRoute.value.params.projectName).toBe('web');
  });

  // Scenario: la todo avance sous les yeux
  it('la todo avance sous les yeux', async () => {
    // Deux tours : le premier apporte la liste à deux tâches (aucune faite),
    // le second la première passée à `done`.
    const premiere: lymaille.TodoEntry[] = [
      { id: 1, text: 'lire le dépôt', status: 'pending' },
      { id: 2, text: 'écrire le rapport', status: 'pending' },
    ];
    const seconde: lymaille.TodoEntry[] = [
      { id: 1, text: 'lire le dépôt', status: 'done' },
      { id: 2, text: 'écrire le rapport', status: 'pending' },
    ];
    let tours = 0;
    on('GET', /\/events$/, () => {
      tours += 1;
      return sse(todoSse('sess-1', tours === 1 ? premiere : seconde));
    });

    const wrapper = mount(ContextChat, {
      props: { kind: 'project', data: { project_name: 'demo' } },
    });
    await settle();

    // Garde anti-vacuité : sans événement, pas de bandeau.
    expect(wrapper.find('.chat-todo').exists()).toBe(false);

    // Premier tour : le flux apporte la liste — le bandeau apparaît.
    await wrapper.find('textarea').setValue('avance');
    await wrapper.find('form').trigger('submit');
    await settle();
    expect(wrapper.find('.chat-todo__count').text()).toContain('Tâches 0/2');

    // Second tour : la première tâche est faite — le compteur suit.
    await wrapper.find('textarea').setValue('encore');
    await wrapper.find('form').trigger('submit');
    await settle();
    expect(wrapper.find('.chat-todo__count').text()).toContain('Tâches 1/2');
  });

  // Scenario: déplier la todo
  it('déplier la todo', async () => {
    const trois: lymaille.TodoEntry[] = [
      { id: 1, text: 'lire le dépôt', status: 'done' },
      { id: 2, text: 'écrire le rapport', status: 'in_progress' },
      { id: 3, text: 'relire les tests', status: 'pending' },
    ];
    // La deuxième tâche est faite, la troisième passe en cours.
    const apres: lymaille.TodoEntry[] = [
      { id: 1, text: 'lire le dépôt', status: 'done' },
      { id: 2, text: 'écrire le rapport', status: 'done' },
      { id: 3, text: 'relire les tests', status: 'in_progress' },
    ];
    let tours = 0;
    on('GET', /\/events$/, () => {
      tours += 1;
      return sse(todoSse('sess-1', tours === 1 ? trois : apres));
    });

    const wrapper = mount(ContextChat, {
      props: { kind: 'project', data: { project_name: 'demo' } },
    });
    await settle();

    await wrapper.find('textarea').setValue('avance');
    await wrapper.find('form').trigger('submit');
    await settle();

    // Replié (défaut) : « Tâches 1/3 », la tâche en cours, la liste absente.
    const enTete = wrapper.get('.chat-todo__header');
    expect(enTete.attributes('aria-expanded')).toBe('false');
    expect(enTete.text()).toContain('Tâches 1/3');
    expect(enTete.text()).toContain('écrire le rapport');
    expect(wrapper.find('.chat-todo__list').exists()).toBe(false);

    // Déplié au clic sur l'en-tête : les trois lignes dans l'ordre, chaque
    // état avec un signe et un nom accessible. La faite est barrée par sa
    // classe d'état (jsdom ne calcule pas le barré — cf.
    // `feuille_plein_ecran_sous_md`).
    await enTete.trigger('click');
    const lignes = wrapper.findAll('.chat-todo__item');
    expect(lignes).toHaveLength(3);
    expect(lignes[0]!.classes()).toContain('chat-todo__item--done');
    expect(lignes[0]!.text()).toContain('lire le dépôt');
    expect(lignes[1]!.classes()).toContain('chat-todo__item--in_progress');
    expect(lignes[1]!.text()).toContain('écrire le rapport');
    expect(lignes[2]!.classes()).toContain('chat-todo__item--pending');
    expect(lignes[2]!.text()).toContain('relire les tests');
    expect(lignes[0]!.text()).toContain('faite');
    expect(lignes[1]!.text()).toContain('en cours');
    expect(lignes[2]!.text()).toContain('à venir');

    // Une tâche change (second tour) : la liste suit ET le bandeau reste
    // déplié (l'état est gardé pendant que la liste avance).
    await wrapper.find('textarea').setValue('suite');
    await wrapper.find('form').trigger('submit');
    await settle();

    expect(wrapper.get('.chat-todo__header').attributes('aria-expanded')).toBe('true');
    const misesAJour = wrapper.findAll('.chat-todo__item');
    expect(misesAJour).toHaveLength(3);
    expect(misesAJour[1]!.classes()).toContain('chat-todo__item--done');
    expect(misesAJour[2]!.classes()).toContain('chat-todo__item--in_progress');
    expect(wrapper.get('.chat-todo__count').text()).toContain('Tâches 2/3');
  });

  // Scenario: pas de todo
  it('pas de todo', async () => {
    // Historique sans tâche (défaut du harnais) et flux sans `todo_changed`.
    on('GET', /\/events$/, () => sse(turnSse('sess-1', 'salut')));

    const wrapper = mount(ContextChat, {
      props: { kind: 'project', data: { project_name: 'demo' } },
    });
    await settle();

    // Garde anti-vacuité : le chat est bien rendu.
    expect(wrapper.findComponent(ChatWindow).exists()).toBe(true);
    // Aucun bandeau.
    expect(wrapper.find('.chat-todo').exists()).toBe(false);

    // Un tour complet sans `todo_changed` ne fait rien apparaître.
    await wrapper.find('textarea').setValue('bonjour');
    await wrapper.find('form').trigger('submit');
    await settle();
    expect(wrapper.find('.chat-todo').exists()).toBe(false);
  });

  // Scenario « envoyer la sélection à l'assistant » (ide.sdd) : la prop
  // `attachments` (registre des pièces fourni par IdeShell via le panneau
  // Chat) est transmise à `ChatWindow` — qui la passe à `ChatSession`, où la
  // saisie montre les pièces en attente.
  it('transmet la prop attachments à ChatWindow', async () => {
    const registry = createAttachments();

    const wrapper = mount(ContextChat, {
      props: { kind: 'project', data: { project_name: 'demo' }, attachments: registry },
    });
    await settle();

    // Garde anti-vacuité : le chat est bien rendu.
    expect(wrapper.findComponent(ChatWindow).exists()).toBe(true);
    expect(wrapper.findComponent(ChatWindow).props('attachments')).toBe(registry);
  });

  it('sans la prop attachments, ChatWindow monte sans registre (chaîne facultative)', async () => {
    const wrapper = mount(ContextChat, {
      props: { kind: 'project', data: { project_name: 'demo' } },
    });
    await settle();

    expect(wrapper.findComponent(ChatWindow).exists()).toBe(true);
    expect(wrapper.findComponent(ChatWindow).props('attachments')).toBeUndefined();
  });
});