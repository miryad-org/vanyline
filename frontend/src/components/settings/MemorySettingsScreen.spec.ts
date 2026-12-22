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

function mockServer(routes: Record<string, () => Response>) {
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