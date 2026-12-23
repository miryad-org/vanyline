import { afterEach, describe, expect, it, vi } from 'vitest';
import { mount } from '@vue/test-utils';
import MemorySettingsScreen from './MemorySettingsScreen.vue';
// Source du SFC : tests de structure du style (le rendu réel n'est pas vérifié en
// jsdom), comme dans DialogShell.spec.ts.
import screenSource from './MemorySettingsScreen.vue?raw';

// Scenarios de MemorySettingsScreen.sdd. Le mock imite le VRAI serveur (la REST de la
// crate, `dsd/app/memory.md#P-1`) : `GET /api/v1/lymaille/memories?level=user` →
// {items: [{id, title}]}, `GET /api/v1/lymaille/memories/{id}?level=user` →
// {id, title, body}, `DELETE /api/v1/lymaille/memories/{id}?level=user` → 204 ;
// toute route inconnue rend une page HTML en 200 (fallback SPA de l'app).

const json = (body: unknown, status = 200): Response =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

function mockServer(routes: Record<string, () => Response | Promise<Response>>) {
  return vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
    const method = (init?.method ?? 'GET').toUpperCase();
    const url = typeof input === 'string' ? input : String(input);
    const route = routes[`${method} ${url.split('?')[0]}`];
    if (route) return route();
    // Route inconnue : page HTML en 200 (fallback SPA de l'app).
    return new Response('<!doctype html><html></html>', {
      status: 200,
      headers: { 'Content-Type': 'text/html' },
    });
  });
}

async function flush() {
  for (let i = 0; i < 8; i++) await new Promise((r) => setTimeout(r, 0));
}

const MEM1 = { id: 'm-1', title: "Préférences de l'agent" };
const MEM2 = { id: 'm-2', title: 'Projet vanyline' };
/** Corps contenant du markup : prouve le rendu en TEXTE (jamais v-html). */
const BODY1 = 'ligne 1\n<b>gras</b> & <i>italique</i>';

function callsTo(spy: { mock: { calls: unknown[][] } }, url: string, method?: string): number {
  return spy.mock.calls.filter(([u, init]) => {
    if (String(u).split('?')[0] !== url) return false;
    return method === undefined || (init as RequestInit | undefined)?.method === method;
  }).length;
}

describe('MemorySettingsScreen — MemorySettingsScreen.sdd', () => {
  afterEach(() => {
    // DialogShell se téléporte hors du wrapper : nettoyage du corps du document.
    document.body.querySelectorAll('[role="dialog"]').forEach((d) => d.remove());
    vi.restoreAllMocks();
  });

  // Scenario: `liste et corps à la demande` — deux lignes ; le corps de la première
  // seulement, en texte (`white-space: pre-wrap`, jamais v-html).
  it('liste et corps à la demande : deux lignes, le corps de la première seulement, en texte', async () => {
    const spy = mockServer({
      'GET /api/v1/lymaille/memories': () => json({ items: [MEM1, MEM2] }),
      'GET /api/v1/lymaille/memories/m-1': () => json({ ...MEM1, body: BODY1 }),
    });
    const wrapper = mount(MemorySettingsScreen);
    await flush();

    const rows = wrapper.findAll('[data-testid="mem-row"]');
    expect(rows).toHaveLength(2);
    expect(wrapper.text()).toContain(MEM1.title);
    expect(wrapper.text()).toContain(MEM2.title);

    // Aucun corps avant « Voir » (Must not).
    expect(wrapper.find('[data-testid="mem-body"]').exists()).toBe(false);
    expect(callsTo(spy, '/api/v1/lymaille/memories/m-1')).toBe(0);

    // « Voir » sur la première : son corps s'affiche, en TEXTE.
    await rows[0]!.get('[data-testid="mem-view"]').trigger('click');
    await flush();
    const body = wrapper.get('[data-testid="mem-body"]');
    expect(body.element.textContent).toBe(BODY1); // littéral : le markup n'est pas analysé
    expect(wrapper.find('b').exists()).toBe(false); // jamais v-html
    expect(wrapper.find('i').exists()).toBe(false);
    // Le corps de la seconde n'apparaît pas (ni sa requête).
    expect(wrapper.text()).not.toContain('corps de la seconde');
    expect(callsTo(spy, '/api/v1/lymaille/memories/m-2')).toBe(0);
    expect(callsTo(spy, '/api/v1/lymaille/memories/m-1')).toBe(1);
    wrapper.unmount();
  });

  // Scenario: `suppression confirmée` — `removeMemory` est appelé et la ligne disparaît ;
  // sans confirmation rien n'est appelé.
  it('suppression confirmée : DELETE après confirmation ; sans confirmation rien n\'est appelé', async () => {
    const spy = mockServer({
      'GET /api/v1/lymaille/memories': () => json({ items: [MEM1] }),
      'DELETE /api/v1/lymaille/memories/m-1': () => new Response(null, { status: 204 }),
    });
    const wrapper = mount(MemorySettingsScreen);
    await flush();
    expect(wrapper.findAll('[data-testid="mem-row"]')).toHaveLength(1);

    // « Supprimer » ouvre une confirmation qui nomme la mémoire ; rien n'est envoyé.
    await wrapper.get('[data-testid="mem-delete"]').trigger('click');
    await flush();
    const dialog = document.querySelector('[role="dialog"]');
    expect(dialog).not.toBeNull();
    expect(dialog!.textContent).toContain(MEM1.title);
    expect(callsTo(spy, '/api/v1/lymaille/memories/m-1', 'DELETE')).toBe(0);

    // Annuler : la confirmation se referme, rien n'est appelé, la ligne reste.
    (dialog!.querySelector('[data-testid="mem-delete-cancel"]') as HTMLElement).click();
    await flush();
    expect(document.querySelector('[role="dialog"]')).toBeNull();
    expect(callsTo(spy, '/api/v1/lymaille/memories/m-1', 'DELETE')).toBe(0);
    expect(wrapper.findAll('[data-testid="mem-row"]')).toHaveLength(1);

    // Confirmation explicite : DELETE de l'identifiant, puis la ligne disparaît.
    await wrapper.get('[data-testid="mem-delete"]').trigger('click');
    await flush();
    const dialog2 = document.querySelector('[role="dialog"]');
    expect(dialog2).not.toBeNull();
    (dialog2!.querySelector('[data-testid="mem-delete-confirm"]') as HTMLElement).click();
    await flush();
    expect(callsTo(spy, '/api/v1/lymaille/memories/m-1', 'DELETE')).toBe(1);
    expect(wrapper.findAll('[data-testid="mem-row"]')).toHaveLength(0);
    // Dernière mémoire supprimée : l'état vide apparaît.
    expect(wrapper.text()).toContain('Rien de retenu pour l\'instant');
    wrapper.unmount();
  });

  // Scenario: `indisponible` — un 503 affiche le message dédié, sans réessai
  // automatique (aucun bouton « Réessayer », une seule requête).
  it('indisponible : 503, message dédié, sans réessai automatique', async () => {
    const spy = mockServer({
      'GET /api/v1/lymaille/memories': () => json({ error: 'memory store unavailable' }, 503),
    });
    const wrapper = mount(MemorySettingsScreen);
    await flush();

    expect(wrapper.text()).toContain('La mémoire n\'est pas disponible sur ce serveur');
    expect(wrapper.find('[role="alert"]').exists()).toBe(true);
    expect(wrapper.find('[data-testid="mem-retry"]').exists()).toBe(false);
    expect(callsTo(spy, '/api/v1/lymaille/memories')).toBe(1); // pas de réessai automatique
    wrapper.unmount();
  });

  // Exposes : état vide « Rien de retenu pour l'instant ».
  it('état vide : « Rien de retenu pour l\'instant »', async () => {
    mockServer({ 'GET /api/v1/lymaille/memories': () => json({ items: [] }) });
    const wrapper = mount(MemorySettingsScreen);
    await flush();
    expect(wrapper.text()).toContain('Rien de retenu pour l\'instant');
    wrapper.unmount();
  });

  // Handles : erreur (autre que 503) en `role="alert"` + « Réessayer » qui recharge.
  it('erreur : role="alert" + « Réessayer » recharge la liste', async () => {
    let down = true;
    const spy = mockServer({
      'GET /api/v1/lymaille/memories': () => (down ? json({ error: 'panne du serveur' }, 500) : json({ items: [MEM1, MEM2] })),
    });
    const wrapper = mount(MemorySettingsScreen);
    await flush();

    const alert = wrapper.get('[role="alert"]');
    expect(alert.text()).toContain('panne du serveur');
    expect(wrapper.find('[data-testid="mem-retry"]').exists()).toBe(true);

    down = false;
    await wrapper.get('[data-testid="mem-retry"]').trigger('click');
    await flush();
    expect(wrapper.findAll('[data-testid="mem-row"]')).toHaveLength(2);
    expect(wrapper.find('[role="alert"]').exists()).toBe(false);
    expect(callsTo(spy, '/api/v1/lymaille/memories')).toBe(2);
    wrapper.unmount();
  });

  // Exposes : recherche LOCALE par titre (aucune requête supplémentaire).
  it('recherche locale par titre : filtre sans requête', async () => {
    const spy = mockServer({ 'GET /api/v1/lymaille/memories': () => json({ items: [MEM1, MEM2] }) });
    const wrapper = mount(MemorySettingsScreen);
    await flush();

    const input = wrapper.get('input[aria-label="Rechercher par titre"]');
    await input.setValue('préf');
    await flush();
    const rows = wrapper.findAll('[data-testid="mem-row"]');
    expect(rows).toHaveLength(1);
    expect(rows[0]!.text()).toContain(MEM1.title);

    await input.setValue('');
    await flush();
    expect(wrapper.findAll('[data-testid="mem-row"]')).toHaveLength(2);
    // Locale : la liste n'est rechargée qu'une fois (au montage).
    expect(callsTo(spy, '/api/v1/lymaille/memories')).toBe(1);
    wrapper.unmount();
  });

  // Scenario: `ajouter et modifier` — `createMemory` puis `updateMemory` au niveau
  // `user` (POST/PUT de la REST de la crate, `level=user` dans la query) ; un `422`
  // reste affiché dans le formulaire (`role="alert"`), saisie conservée.
  it('ajouter et modifier : POST puis PUT au niveau user ; un 422 reste dans le formulaire, saisie conservée', async () => {
    let putOk = false;
    const spy = mockServer({
      'GET /api/v1/lymaille/memories': () => json({ items: [MEM1] }),
      'GET /api/v1/lymaille/memories/m-1': () => json({ ...MEM1, body: BODY1 }),
      'POST /api/v1/lymaille/memories': () =>
        json({ id: 'nouvelle-note-zz9yyx', title: 'Nouvelle note', body: 'son corps' }, 201),
      'PUT /api/v1/lymaille/memories/m-1': () =>
        putOk
          ? json({ id: 'm-1', title: 'Titre modifié', body: BODY1 })
          : json({ error: 'titre invalide' }, 422),
    });
    const wrapper = mount(MemorySettingsScreen);
    await flush();
    expect(wrapper.findAll('[data-testid="mem-row"]')).toHaveLength(1);

    // Le contenu du formulaire est téléporté hors du wrapper (DialogShell, reka-ui) :
    // les contrôles se lisent et s'actionnent depuis le document.
    const field = (test: string): HTMLInputElement | HTMLTextAreaElement | HTMLButtonElement => {
      const el = document.querySelector<HTMLElement>(`[data-test="${test}"]`);
      if (el === null) throw new Error(`élément absent : ${test}`);
      return el as HTMLInputElement | HTMLTextAreaElement | HTMLButtonElement;
    };
    const setField = async (test: string, value: string): Promise<void> => {
      const el = field(test);
      el.value = value;
      el.dispatchEvent(new Event('input', { bubbles: true }));
      await flush();
    };

    // « Ajouter » : formulaire vide, titre et corps, envoi → POST au niveau `user`
    // avec l'`id` généré (titre réduit + 6 caractères aléatoires) ; la ligne apparaît.
    await wrapper.get('[data-testid="mem-add"]').trigger('click');
    await flush();
    expect(document.querySelector('[role="dialog"]')).not.toBeNull();
    await setField('memory-form-title', 'Nouvelle note');
    await setField('memory-form-body', 'son corps');
    field('memory-form-submit').click();
    await flush();

    const post = spy.mock.calls.find(
      ([url, init]) =>
        url === '/api/v1/lymaille/memories?level=user' && init?.method === 'POST',
    );
    expect(post).toBeDefined();
    const created = JSON.parse(String(post?.[1]?.body)) as { id: string; title: string; body: string };
    expect(created.id).toMatch(/^nouvelle-note-[a-z0-9]{6}$/);
    expect(created.title).toBe('Nouvelle note');
    expect(created.body).toBe('son corps');
    expect(wrapper.findAll('[data-testid="mem-row"]')).toHaveLength(2);
    expect(wrapper.text()).toContain('Nouvelle note');
    // Formulaire fermé au succès.
    expect(document.querySelector('[role="dialog"]')).toBeNull();

    // « Modifier » sur la première ligne : formulaire prérempli (titre, corps — chargé
    // via `getMemory`), titre modifié, envoi en 422 → l'erreur reste DANS le formulaire,
    // la saisie est conservée, aucune ligne ne change.
    const rows = wrapper.findAll('[data-testid="mem-row"]');
    await rows[0]!.get('[data-testid="mem-edit"]').trigger('click');
    await flush();
    expect((field('memory-form-title') as HTMLInputElement).value).toBe(MEM1.title);
    expect((field('memory-form-body') as HTMLTextAreaElement).value).toBe(BODY1);
    await setField('memory-form-title', 'Titre modifié');
    field('memory-form-submit').click();
    await flush();

    const dialog = document.querySelector('[role="dialog"]');
    expect(dialog).not.toBeNull(); // 422 : le formulaire reste ouvert
    const erreur = dialog!.querySelector('[data-test="memory-form-error"]');
    expect(erreur).not.toBeNull();
    expect(erreur!.getAttribute('role')).toBe('alert');
    // Refus lisible (MemorySettingsScreen.sdd) : traduction par statut, pas le
    // message brut du serveur.
    expect(erreur!.textContent).toContain(
      'Refusé : titre non vide de 200 caractères au plus, contenu de 65 536 au plus.',
    );
    expect((field('memory-form-title') as HTMLInputElement).value).toBe('Titre modifié');
    expect(wrapper.findAll('[data-testid="mem-row"]')).toHaveLength(2);
    expect(wrapper.text()).toContain(MEM1.title); // la ligne n'a pas bougé

    // Nouvelle tentative, le serveur accepte : PUT au niveau `user`, la ligne se met à jour.
    putOk = true;
    field('memory-form-submit').click();
    await flush();

    const put = spy.mock.calls.find(
      ([url, init]) =>
        url === '/api/v1/lymaille/memories/m-1?level=user' && init?.method === 'PUT',
    );
    expect(put).toBeDefined();
    expect(JSON.parse(String(put?.[1]?.body))).toEqual({ title: 'Titre modifié', body: BODY1 });
    expect(document.querySelector('[role="dialog"]')).toBeNull(); // fermé au succès
    expect(wrapper.text()).toContain('Titre modifié');
    expect(wrapper.text()).not.toContain(MEM1.title);
    wrapper.unmount();
  });

  // Tâche « Contenu frais à l'édition » (MemorySettingsScreen.sdd) : « Modifier »
  // relit toujours la mémoire (`getMemory`) avant d'ouvrir le formulaire, même si
  // son corps vient d'être chargé par « Voir » — un agent a pu l'écrire entre-temps.
  it("contenu frais à l'édition : « Modifier » relit (GET) même si le corps est déjà en cache après « Voir »", async () => {
    // Chaque lecture rend un corps différent : l'agent a écrit entre « Voir » et
    // « Modifier » ; seule la 2e lecture porte le contenu frais.
    let lecture = 0;
    const spy = mockServer({
      'GET /api/v1/lymaille/memories': () => json({ items: [MEM1] }),
      'GET /api/v1/lymaille/memories/m-1': () => {
        lecture += 1;
        return json({ ...MEM1, body: `corps v${lecture}` });
      },
    });
    const wrapper = mount(MemorySettingsScreen);
    await flush();

    // « Voir » charge le corps (1re lecture) et le met en cache.
    await wrapper.get('[data-testid="mem-view"]').trigger('click');
    await flush();
    expect(callsTo(spy, '/api/v1/lymaille/memories/m-1')).toBe(1);
    expect(wrapper.get('[data-testid="mem-body"]').text()).toBe('corps v1');

    // « Modifier » : relecture (2e GET) malgré le cache — le formulaire s'ouvre
    // sur le contenu FRAIS, pas sur le corps en cache.
    await wrapper.get('[data-testid="mem-edit"]').trigger('click');
    await flush();
    expect(callsTo(spy, '/api/v1/lymaille/memories/m-1')).toBe(2);
    const titre = document.querySelector<HTMLInputElement>('[data-test="memory-form-title"]');
    const corps = document.querySelector<HTMLTextAreaElement>('[data-test="memory-form-body"]');
    expect(titre?.value).toBe(MEM1.title);
    expect(corps?.value).toBe('corps v2');
    wrapper.unmount();
  });

  // Tâche « Dernière demande seule » (MemorySettingsScreen.sdd) : une réponse de
  // lecture tardive ne change rien — seule la réponse à la DERNIÈRE demande
  // « Modifier » ouvre ou remplit le formulaire ; « Modifier » sur une autre
  // mémoire périme les lectures précédentes.
  it('dernière demande seule : « Modifier » A puis « Modifier » B — la réponse tardive de A ne change rien ; « Enregistrer » vise B avec le contenu de B', async () => {
    // La lecture de A est RETENUE (promise différée) : sa réponse n'arrive qu'après
    // celle de B.
    let reponseA: (r: Response) => void = () => {};
    const attenteA = new Promise<Response>((resolve) => {
      reponseA = resolve;
    });
    const spy = mockServer({
      'GET /api/v1/lymaille/memories': () => json({ items: [MEM1, MEM2] }),
      'GET /api/v1/lymaille/memories/m-1': () => attenteA,
      'GET /api/v1/lymaille/memories/m-2': () => json({ ...MEM2, body: 'corps de B' }),
      'PUT /api/v1/lymaille/memories/m-2': () =>
        json({ id: 'm-2', title: 'Titre de B v2', body: 'corps de B' }),
      'PUT /api/v1/lymaille/memories/m-1': () =>
        json({ id: 'm-1', title: 'A v2', body: 'corps de A' }),
    });
    const wrapper = mount(MemorySettingsScreen);
    await flush();
    const rows = wrapper.findAll('[data-testid="mem-row"]');
    expect(rows).toHaveLength(2);

    const field = (test: string): HTMLInputElement | HTMLTextAreaElement | HTMLButtonElement => {
      const el = document.querySelector<HTMLElement>(`[data-test="${test}"]`);
      if (el === null) throw new Error(`élément absent : ${test}`);
      return el as HTMLInputElement | HTMLTextAreaElement | HTMLButtonElement;
    };

    // « Modifier » A (lecture retenue), puis « Modifier » B : la réponse de B ouvre
    // le formulaire prérempli avec B.
    await rows[0]!.get('[data-testid="mem-edit"]').trigger('click');
    await rows[1]!.get('[data-testid="mem-edit"]').trigger('click');
    await flush();
    expect((field('memory-form-title') as HTMLInputElement).value).toBe(MEM2.title);
    expect((field('memory-form-body') as HTMLTextAreaElement).value).toBe('corps de B');

    // La réponse TARDIVE de A arrive : elle ne change rien — le formulaire vise
    // toujours B avec le contenu de B.
    reponseA(json({ ...MEM1, body: 'corps de A' }));
    await flush();
    expect((field('memory-form-title') as HTMLInputElement).value).toBe(MEM2.title);
    expect((field('memory-form-body') as HTMLTextAreaElement).value).toBe('corps de B');

    // « Enregistrer » : updateMemory vise B avec le contenu de B (jamais A).
    (field('memory-form-title') as HTMLInputElement).value = 'Titre de B v2';
    field('memory-form-title').dispatchEvent(new Event('input', { bubbles: true }));
    await flush();
    field('memory-form-submit').click();
    await flush();

    const put = spy.mock.calls.find(
      ([url, init]) =>
        url === '/api/v1/lymaille/memories/m-2?level=user' && init?.method === 'PUT',
    );
    expect(put).toBeDefined();
    expect(JSON.parse(String(put?.[1]?.body))).toEqual({
      title: 'Titre de B v2',
      body: 'corps de B',
    });
    expect(
      spy.mock.calls.some(
        ([url, init]) =>
          url === '/api/v1/lymaille/memories/m-1?level=user' && init?.method === 'PUT',
      ),
    ).toBe(false); // A intacte
    wrapper.unmount();
  });

  // Tâche « Dernière demande seule » (MemorySettingsScreen.sdd) : « Ajouter »
  // périme les lectures « Modifier » précédentes — une réponse tardive ne détourne
  // pas le formulaire de la création.
  it('dernière demande seule : « Modifier » A puis « Ajouter » avant la réponse — création, A intacte', async () => {
    let reponseA: (r: Response) => void = () => {};
    const attenteA = new Promise<Response>((resolve) => {
      reponseA = resolve;
    });
    const spy = mockServer({
      'GET /api/v1/lymaille/memories': () => json({ items: [MEM1] }),
      'GET /api/v1/lymaille/memories/m-1': () => attenteA,
      'POST /api/v1/lymaille/memories': () =>
        json({ id: 'nouvelle-note-zz9yyx', title: 'Nouvelle note', body: 'son corps' }, 201),
      'PUT /api/v1/lymaille/memories/m-1': () =>
        json({ id: 'm-1', title: 'A v2', body: 'corps de A' }),
    });
    const wrapper = mount(MemorySettingsScreen);
    await flush();

    const field = (test: string): HTMLInputElement | HTMLTextAreaElement | HTMLButtonElement => {
      const el = document.querySelector<HTMLElement>(`[data-test="${test}"]`);
      if (el === null) throw new Error(`élément absent : ${test}`);
      return el as HTMLInputElement | HTMLTextAreaElement | HTMLButtonElement;
    };

    // « Modifier » A (lecture retenue), puis « Ajouter » avant la réponse : le
    // formulaire de création s'ouvre.
    await wrapper.get('[data-testid="mem-row"] [data-testid="mem-edit"]').trigger('click');
    await wrapper.get('[data-testid="mem-add"]').trigger('click');
    await flush();
    expect(document.querySelector('[role="dialog"]')).not.toBeNull();

    // La réponse TARDIVE de A arrive : « Ajouter » a périé la lecture — le
    // formulaire reste une création vide.
    reponseA(json({ ...MEM1, body: 'corps de A' }));
    await flush();
    expect((field('memory-form-title') as HTMLInputElement).value).toBe('');

    // Création : POST au niveau `user`, et A intacte (aucun PUT).
    (field('memory-form-title') as HTMLInputElement).value = 'Nouvelle note';
    field('memory-form-title').dispatchEvent(new Event('input', { bubbles: true }));
    (field('memory-form-body') as HTMLTextAreaElement).value = 'son corps';
    field('memory-form-body').dispatchEvent(new Event('input', { bubbles: true }));
    await flush();
    field('memory-form-submit').click();
    await flush();

    const post = spy.mock.calls.find(
      ([url, init]) =>
        url === '/api/v1/lymaille/memories?level=user' && init?.method === 'POST',
    );
    expect(post).toBeDefined();
    const created = JSON.parse(String(post?.[1]?.body)) as { id: string; title: string; body: string };
    expect(created.id).toMatch(/^nouvelle-note-[a-z0-9]{6}$/);
    expect(created.title).toBe('Nouvelle note');
    expect(created.body).toBe('son corps');
    expect(
      spy.mock.calls.some(
        ([url, init]) =>
          url === '/api/v1/lymaille/memories/m-1?level=user' && init?.method === 'PUT',
      ),
    ).toBe(false); // A intacte
    wrapper.unmount();
  });

  // Must / Handles : structure du SFC — corps en texte (pre-wrap, jamais v-html),
  // jetons de theme.css uniquement, aucun console.log.
  it('structure : pre-wrap sur le corps, jamais v-html, jetons de thème, pas de console.log', () => {
    const style = screenSource.split('<style scoped>')[1] ?? '';
    expect(style).toMatch(/\.mem-body\s*\{[\s\S]*?white-space:\s*pre-wrap;/);
    expect(screenSource).not.toMatch(/v-html/);
    expect(screenSource).not.toMatch(/console\.log/);
    // Aucune couleur en dur dans le style de l'écran (jetons de theme.css seulement).
    expect(style).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
  });
});