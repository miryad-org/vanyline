// Contrat : ./notifications.sdd (Scenarios « ouvrir un run », « run indisponible »,
// « tout marquer lu », « mobile » ; `Exposes` « NotificationsScreen » : en-tête
// « Notifications », bascule « Non lues / Toutes », bouton « Tout marquer lu », liste
// groupée (libellé, nombre, date relative), état vide « Aucune notification » ;
// `Handles` : libellé composé depuis `workflow`, `outcome` et le projet, sinon le résumé
// de la crate tel quel ; `Must` : jetons de `theme.css` seulement (échec `--err`, succès
// `--ok`), la liste défile en interne, chaque ligne est un bouton natif).
/// <reference types="node" />
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createMemoryHistory, createRouter, type Router } from 'vue-router';
import { enableAutoUnmount, mount, type VueWrapper } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import NotificationsScreen from './NotificationsScreen.vue';
import { useNotifications } from '../../composables/notifications';

const SHELL_DIR = dirname(fileURLToPath(import.meta.url));

enableAutoUnmount(afterEach);

function json(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

/** 204 sans corps (`markRead`, `removeMute` — contrat `client.sdd`). */
function noContent(): Response {
  return new Response(null, { status: 204 });
}

/** Page de résultats — forme de la crate (`PagedResult`). */
function paged(items: unknown[]): unknown {
  return { items, page: 1, per_page: 100, total_items: items.length, total_pages: 1 };
}

/** Corps de la première règle `selector { … }` (patron de ./layout.guard.spec.ts). */
function ruleBody(source: string, selector: string): string {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const re = new RegExp(`(?:^|\\})\\s*${escaped}\\s*\\{([^}]*)\\}`, 'm');
  const match = re.exec(source);
  if (!match) throw new Error(`règle introuvable : ${selector}`);
  return match[1] ?? '';
}

/** Date ISO située `ms` dans le passé — les dates relatives sont calculées depuis
 *  `Date.now()` ; l'écart est exactement `ms` (marge microseconde au plus). */
function ago(ms: number): string {
  return new Date(Date.now() - ms).toISOString();
}

/** Groupe de fin de run — forme de la crate ; la charge utile est celle de
 *  `miryad-core/events` (`run_finished.rs` : `run_key`, `workflow`, `outcome`, `trigger`). */
function groupFixture(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    kind: 'workflow.run.finished',
    scope: 'workflow/deploy/failed',
    count: 1,
    unread: 1,
    latest_id: 5,
    latest_at: ago(2 * 3_600_000),
    latest_payload: { run_key: 'k1', workflow: 'deploy', outcome: 'failed', trigger: 'u1' },
    ...overrides,
  };
}

/** Élément de notification — forme de la crate. */
function itemFixture(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    id: 5,
    kind: 'workflow.run.finished',
    scope: 'workflow/deploy/failed',
    payload: { run_key: 'k1', workflow: 'deploy', outcome: 'failed', trigger: 'u1' },
    created_at: ago(5 * 60_000),
    read_at: null,
    ...overrides,
  };
}

describe('NotificationsScreen', () => {
  let fetchSpy: ReturnType<typeof vi.spyOn>;
  /** Routes servies par le faux serveur (modifiées par chaque test avant le montage). */
  let routes: Record<string, () => Response>;
  /** Corps de chaque requête POST, indexée par « url » (garde du Scenario « up_to »). */
  let postBodies: Record<string, string | undefined>;
  let router: Router;

  beforeEach(() => {
    routes = {};
    postBodies = {};
    fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown, init?: RequestInit) => {
      const method = (init?.method ?? 'GET').toUpperCase();
      const url = typeof input === 'string' ? input : String(input);
      if (method === 'POST') {
        postBodies[url.split('?')[0] ?? ''] = typeof init?.body === 'string' ? init.body : undefined;
      }
      const route = routes[`${method} ${url.split('?')[0]}`];
      return route ? route() : json({ error: 'route inconnue' }, 404);
    });
    router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/', name: 'home', component: { template: '<div />' } },
        { path: '/notifications', name: 'notifications', component: NotificationsScreen },
        { path: '/p/:projectName/runs/:runId', name: 'run', component: { template: '<div />' } },
      ],
    });
  });

  afterEach(() => {
    fetchSpy.mockRestore();
  });

  /** Laisse passer les microtasks chaînées du chargement (groupe puis éléments). */
  async function flush(): Promise<void> {
    for (let i = 0; i < 8; i++) await new Promise((r) => setTimeout(r, 0));
  }

  async function mountScreen(): Promise<VueWrapper> {
    // L'écran est atteint par la route `/notifications` (cloche → boîte de réception) :
    // le routeur mémoire y arrive avant le montage, pour que « aucune navigation » se
    // compare à cette position initiale.
    await router.push('/notifications');
    const wrapper = mount(NotificationsScreen, { global: { plugins: [router] } });
    await router.isReady();
    await flush();
    return wrapper;
  }

  /** « MÉTHODE url » de chaque appel fetch, dans l'ordre (indexage typé — patrons de
   *  ./api/workflowsClient.spec.ts et du compteur de SettingsView.spec.ts). */
  function calls(): string[] {
    return fetchSpy.mock.calls.map((call: unknown[]) => {
      const init = call[1] as RequestInit | undefined;
      const method = init?.method ?? 'GET';
      return `${String(method).toUpperCase()} ${String(call[0]).split('?')[0]}`;
    });
  }

  it('structure : en-tête « Notifications », bascule « Non lues / Toutes », « Tout marquer lu »', async () => {
    routes['GET /api/v1/notifications'] = () => json(paged([]));
    const wrapper = await mountScreen();

    expect(wrapper.get('h1').text()).toBe('Notifications');
    expect(wrapper.text()).toContain('Non lues');
    expect(wrapper.text()).toContain('Toutes');
    expect(wrapper.get('button.notif-mark-all').text()).toBe('Tout marquer lu');
  });

  it('état vide : « Aucune notification » quand aucun groupe', async () => {
    routes['GET /api/v1/notifications'] = () => json(paged([]));
    const wrapper = await mountScreen();

    expect(wrapper.text()).toContain('Aucune notification');
  });

  it('la bascule « Toutes » recharge la liste avec include_read=true', async () => {
    routes['GET /api/v1/notifications'] = () => json(paged([]));
    const wrapper = await mountScreen();

    await wrapper.get('button.notif-toggle-all').trigger('click');
    await flush();

    const urls: string[] = fetchSpy.mock.calls.map((call: unknown[]) => String(call[0]));
    expect(urls.some((u: string) => u.startsWith('/api/v1/notifications?include_read=true'))).toBe(true);
  });

  // Scenario: ouvrir un run
  it('Scenario: ouvrir un run — resolveRun(run_key), navigation vers /p/<projet>/runs/<run_id>, notification marquée lue', async () => {
    routes['GET /api/v1/notifications'] = () => json(paged([groupFixture()]));
    routes['GET /api/v1/notifications/items'] = () => json(paged([itemFixture()]));
    routes['GET /api/runs/by-key/k1'] = () => json({ project: 'proj-a', run_id: 'r-42' });
    routes['POST /api/v1/notifications/5/read'] = noContent;

    const wrapper = await mountScreen();

    // La liste est groupée : libellé, nombre, date relative ; la ligne est un bouton
    // natif (`Must` clavier).
    const group = wrapper.get('.notif-group');
    expect(group.get('.notif-group__count').text()).toBe('1');
    expect(group.get('.notif-group__date').text()).toContain('il y a 2 h');
    const row = wrapper.get('button.notif-item');
    expect(row.text()).toContain('il y a 5 min');

    await row.trigger('click');
    await flush();

    expect(calls()).toContain('GET /api/runs/by-key/k1');
    expect(calls()).toContain('POST /api/v1/notifications/5/read');
    expect(router.currentRoute.value.path).toBe('/p/proj-a/runs/r-42');
  });

  // Scenario: run indisponible
  it('Scenario: run indisponible — 404 de resolveRun : « Run indisponible », marquée lue, aucune navigation', async () => {
    routes['GET /api/v1/notifications'] = () => json(paged([groupFixture()]));
    routes['GET /api/v1/notifications/items'] = () => json(paged([itemFixture()]));
    routes['GET /api/runs/by-key/k1'] = () => json({ error: 'VNL-WKF-004: run introuvable' }, 404);
    routes['POST /api/v1/notifications/5/read'] = noContent;

    const wrapper = await mountScreen();

    await wrapper.get('button.notif-item').trigger('click');
    await flush();

    expect(wrapper.text()).toContain('Run indisponible');
    expect(calls()).toContain('POST /api/v1/notifications/5/read'); // marquée lue quand même
    expect(router.currentRoute.value.path).toBe('/notifications'); // aucune navigation
  });

  // Scenario: notes de version (Must 0.2.0, dsd/app/notifications.md#FR-8) — une
  // notification `feeds.entry.created` (charge `{feed_id, entry_id}`, miryad-core
  // `feeds/poll.rs`) a pour libellé le titre de l'entrée, lu par `getFeedEntry` sur
  // `GET /api/v1/feeds/entries/{id}` ; au clic la ligne se déplie sur le résumé ou le
  // contenu en TEXTE (balises retirées) avec un lien « Voir la page » (http/https,
  // nouvel onglet, rel=noopener) et passe en lue.
  describe('Scenario: notes de version', () => {
    /** Entrée telle que `GET /api/v1/feeds/entries/{id}` la rend (miryad-core 0.14.0,
     *  `feeds/rest.rs` `get_entry_handler` → `EntryDetail` : `EntryItem` aplati plus
     *  `content`, champs optionnels à `null`). */
    function entryFixture(overrides: Record<string, unknown> = {}): Record<string, unknown> {
      return {
        id: 12,
        feed_id: 42,
        title: 'v1.2.0',
        link: 'https://example.org/releases/v1.2.0',
        author: null,
        summary: '<p>Correctifs de sécurité.</p>',
        published_at: '2027-01-01T00:00:00Z',
        updated_at: null,
        fetched_at: '2027-01-01T00:00:05Z',
        read_at: null,
        liked_at: null,
        content: '<h2>Notes</h2><p>Correctifs de sécurité.</p>',
        ...overrides,
      };
    }

    /** Groupe `feeds.entry.created` — portée `feed/{id}` (forme de la crate). */
    function feedGroup(): Record<string, unknown> {
      return groupFixture({
        kind: 'feeds.entry.created',
        scope: 'feed/42',
        latest_id: 7,
        latest_payload: { feed_id: 42, entry_id: 12 },
      });
    }

    /** Élément `feeds.entry.created` — notification id 7, entrée 12. */
    function feedItem(): Record<string, unknown> {
      return itemFixture({
        id: 7,
        kind: 'feeds.entry.created',
        scope: 'feed/42',
        payload: { feed_id: 42, entry_id: 12 },
      });
    }

    function serveFeedRoutes(entryResponse: () => Response): void {
      routes['GET /api/v1/notifications'] = () => json(paged([feedGroup()]));
      routes['GET /api/v1/notifications/items'] = () => json(paged([feedItem()]));
      routes['GET /api/v1/feeds/entries/12'] = entryResponse;
      routes['POST /api/v1/notifications/7/read'] = noContent;
    }

    it("le libellé est le titre de l'entrée ; au clic, notes et lien en texte brut, marquée lue ; un second clic replie", async () => {
      serveFeedRoutes(() => json(entryFixture()));
      const wrapper = await mountScreen();

      // Le titre est lu au chargement de la liste (`getFeedEntry(entry_id)`).
      expect(calls()).toContain('GET /api/v1/feeds/entries/12');
      expect(wrapper.get('button.notif-item .notif-item__label').text()).toBe('v1.2.0');

      await wrapper.get('button.notif-item').trigger('click');
      await flush();

      // Dépliée sur le résumé, en TEXTE : balises retirées, jamais de HTML.
      const notes = wrapper.get('.notif-entry-detail__text');
      expect(notes.text()).toBe('Correctifs de sécurité.');
      expect(notes.element.children.length).toBe(0);
      expect(notes.html()).not.toContain('<p>');

      // Lien « Voir la page » : http/https, nouvel onglet, rel=noopener.
      const link = wrapper.get<HTMLAnchorElement>('a.notif-entry-detail__link');
      expect(link.text()).toBe('Voir la page');
      expect(link.attributes('href')).toBe('https://example.org/releases/v1.2.0');
      expect(link.attributes('target')).toBe('_blank');
      expect(link.attributes('rel')).toBe('noopener');

      // La notification est passée en lue.
      expect(calls()).toContain('POST /api/v1/notifications/7/read');

      // Un second clic replie la ligne.
      await wrapper.get('button.notif-item').trigger('click');
      await flush();
      expect(wrapper.find('.notif-entry-detail').exists()).toBe(false);
    });

    it('sans résumé, le dépliage rend le contenu en texte (balises retirées)', async () => {
      serveFeedRoutes(() => json(entryFixture({ summary: null })));
      const wrapper = await mountScreen();

      await wrapper.get('button.notif-item').trigger('click');
      await flush();

      expect(wrapper.get('.notif-entry-detail__text').text()).toBe('Notes Correctifs de sécurité.');
    });

    it('un lien hors http/https ne rend aucun « Voir la page »', async () => {
      serveFeedRoutes(() => json(entryFixture({ link: 'javascript:alert(1)' })));
      const wrapper = await mountScreen();

      await wrapper.get('button.notif-item').trigger('click');
      await flush();

      expect(wrapper.find('a.notif-entry-detail__link').exists()).toBe(false);
      expect(wrapper.get('.notif-entry-detail__text').text()).toBe('Correctifs de sécurité.');
    });
  });

  // Scenario: entrée disparue — l'entrée répond 404 : « Entrée indisponible », la
  // notification est lue, aucune navigation.
  it('Scenario: entrée disparue — 404 de getFeedEntry : « Entrée indisponible », marquée lue', async () => {
    routes['GET /api/v1/notifications'] = () =>
      json(
        paged([
          groupFixture({
            kind: 'feeds.entry.created',
            scope: 'feed/42',
            latest_id: 7,
            latest_payload: { feed_id: 42, entry_id: 12 },
          }),
        ]),
      );
    routes['GET /api/v1/notifications/items'] = () =>
      json(
        paged([
          itemFixture({
            id: 7,
            kind: 'feeds.entry.created',
            scope: 'feed/42',
            payload: { feed_id: 42, entry_id: 12 },
          }),
        ]),
      );
    routes['GET /api/v1/feeds/entries/12'] = () => json({ error: 'entrée introuvable' }, 404);
    routes['POST /api/v1/notifications/7/read'] = noContent;

    const wrapper = await mountScreen();

    await wrapper.get('button.notif-item').trigger('click');
    await flush();

    expect(wrapper.text()).toContain('Entrée indisponible');
    expect(calls()).toContain('POST /api/v1/notifications/7/read'); // marquée lue quand même
    expect(router.currentRoute.value.path).toBe('/notifications'); // aucune navigation
  });

  // Scenario: tout marquer lu
  it('Scenario: tout marquer lu — markAllRead appelé puis le compteur partagé passe à zéro', async () => {
    routes['GET /api/v1/notifications'] = () => json(paged([groupFixture({ count: 3, unread: 3 })]));
    routes['GET /api/v1/notifications/items'] = () =>
      json(
        paged([
          itemFixture({ id: 5 }),
          itemFixture({ id: 6, payload: { run_key: 'k2', workflow: 'build', outcome: 'succeeded' } }),
          itemFixture({ id: 7, payload: { run_key: 'k3', workflow: 'test', outcome: 'failed' } }),
        ]),
      );
    routes['POST /api/v1/notifications/read-all'] = () => json({ marked: 3 });
    routes['GET /api/v1/notifications/count'] = () => json({ unread: 3, unread_groups: 1 });

    // Le compteur partagé porte d'abord les 3 non lues.
    const store = useNotifications();
    await store.refresh();
    expect(store.unread.value).toBe(3);

    // Après « Tout marquer lu », le compteur rendu est zéro.
    routes['GET /api/v1/notifications/count'] = () => json({ unread: 0, unread_groups: 0 });

    const wrapper = await mountScreen();
    await wrapper.get('button.notif-mark-all').trigger('click');
    await flush();

    expect(calls()).toContain('POST /api/v1/notifications/read-all');
    expect(store.unread.value).toBe(0);
  });

  // Scenario: tout marquer lu ne touche que le vu
  it('Scenario: tout marquer lu ne touche que le vu — le corps envoyé porte up_to = 42 (le plus grand id affiché)', async () => {
    routes['GET /api/v1/notifications'] = () => json(paged([groupFixture({ latest_id: 42 })]));
    // Le plus grand id affiché est 42 : une notification d'id supérieur (arrivée après
    // l'affichage) ne doit pas être touchée.
    routes['GET /api/v1/notifications/items'] = () =>
      json(paged([itemFixture({ id: 40 }), itemFixture({ id: 42 }), itemFixture({ id: 41 })]));
    routes['POST /api/v1/notifications/read-all'] = () => json({ marked: 3 });
    routes['GET /api/v1/notifications/count'] = () => json({ unread: 0, unread_groups: 0 });

    const wrapper = await mountScreen();
    await wrapper.get('button.notif-mark-all').trigger('click');
    await flush();

    expect(calls()).toContain('POST /api/v1/notifications/read-all');
    expect(postBodies['/api/v1/notifications/read-all']).toBe(JSON.stringify({ up_to: 42 }));
  });

  // Scenario: libellé avec projet (Handles : le projet vient de `payload.context.project`,
  // miryad-core 0.7.0 #148 — `run_finished.rs` insère la clé `context` dans la charge utile).
  describe('Scenario: libellé avec projet', () => {
    /** Charge utile de `workflow.run.finished` avec son `context` (forme de la crate :
     *  `run_key`, `workflow`, `outcome`, `trigger`, `context`). */
    function payloadAvecContexte(contexte: unknown): Record<string, unknown> {
      return {
        run_key: 'k1',
        workflow: 'ci',
        outcome: 'failed',
        trigger: 'u1',
        context: contexte,
      };
    }

    it('le libellé dit « Le workflow ci du projet p1 a échoué » depuis context.project', async () => {
      routes['GET /api/v1/notifications'] = () =>
        json(paged([groupFixture({ latest_payload: payloadAvecContexte({ project: 'p1' }) })]));
      routes['GET /api/v1/notifications/items'] = () =>
        json(paged([itemFixture({ payload: payloadAvecContexte({ project: 'p1' }) })]));

      const wrapper = await mountScreen();

      expect(wrapper.get('.notif-group__label').text()).toBe('Le workflow ci du projet p1 a échoué');
      expect(wrapper.get('button.notif-item').text()).toContain('Le workflow ci du projet p1 a échoué');
    });

    it('sans context.project (run antérieur), le libellé omet « du projet p1 »', async () => {
      // Run antérieur à #148 : aucune clé `context` dans la charge utile.
      routes['GET /api/v1/notifications'] = () =>
        json(
          paged([
            groupFixture({
              latest_payload: { run_key: 'k1', workflow: 'ci', outcome: 'failed', trigger: 'u1' },
            }),
          ]),
        );
      routes['GET /api/v1/notifications/items'] = () =>
        json(
          paged([
            itemFixture({
              payload: { run_key: 'k1', workflow: 'ci', outcome: 'failed', trigger: 'u1' },
            }),
          ]),
        );

      const wrapper = await mountScreen();

      expect(wrapper.get('.notif-group__label').text()).toBe('Le workflow ci a échoué');
      expect(wrapper.get('button.notif-item').text()).toContain('Le workflow ci a échoué');
    });

    // `Handles` : « sans `context.project` … omet « du projet Y » ». La crate émet aussi
    // `"context": null` (miryad-core 0.7.0, `run_finished.rs`) : même omission, jamais de
    // libellé cassé ni de « projet null ».
    it('un context nul omet « du projet » sans rien inventer', async () => {
      routes['GET /api/v1/notifications'] = () =>
        json(paged([groupFixture({ latest_payload: payloadAvecContexte(null) })]));
      routes['GET /api/v1/notifications/items'] = () =>
        json(paged([itemFixture({ payload: payloadAvecContexte(null) })]));

      const wrapper = await mountScreen();

      expect(wrapper.get('.notif-group__label').text()).toBe('Le workflow ci a échoué');
      expect(wrapper.get('button.notif-item').text()).not.toContain('projet');
    });
  });

  // Handles: libellé d'une notification — charge utile depuis miryad-core 0.7.0 : le projet
  // vit dans `context.project` (Scenario « libellé avec projet » ci-dessus).
  it('libellé composé depuis workflow, outcome et le projet quand ils sont présents', async () => {
    routes['GET /api/v1/notifications'] = () =>
      json(
        paged([
          groupFixture({
            latest_payload: {
              run_key: 'k1',
              workflow: 'deploy',
              outcome: 'failed',
              context: { project: 'atelier' },
            },
          }),
        ]),
      );
    routes['GET /api/v1/notifications/items'] = () =>
      json(
        paged([
          itemFixture({
            payload: {
              run_key: 'k1',
              workflow: 'deploy',
              outcome: 'failed',
              context: { project: 'atelier' },
            },
          }),
        ]),
      );
    const wrapper = await mountScreen();

    expect(wrapper.get('.notif-group__label').text()).toBe('Le workflow deploy du projet atelier a échoué');
    expect(wrapper.get('button.notif-item').text()).toContain('Le workflow deploy du projet atelier a échoué');
  });

  it('sans champ lisible, le résumé de la crate tel quel ; à défaut, le type', async () => {
    routes['GET /api/v1/notifications'] = () =>
      json(
        paged([
          groupFixture({
            latest_payload: { summary: 'Le run k9 s’est terminé sans fait lisible.' },
            latest_id: 9,
          }),
        ]),
      );
    routes['GET /api/v1/notifications/items'] = () =>
      json(paged([itemFixture({ id: 9, payload: { summary: 'Le run k9 s’est terminé sans fait lisible.' } })]));
    const wrapper = await mountScreen();
    expect(wrapper.get('.notif-group__label').text()).toBe('Le run k9 s’est terminé sans fait lisible.');

    // Sans résumé ni fait lisible : dernier repli, le type (texte brut).
    routes['GET /api/v1/notifications'] = () => json(paged([groupFixture({ latest_payload: {} })]));
    routes['GET /api/v1/notifications/items'] = () => json(paged([itemFixture({ payload: {} })]));
    const wrapper2 = mount(NotificationsScreen, { global: { plugins: [router] } });
    await router.isReady();
    await flush();
    expect(wrapper2.get('.notif-group__label').text()).toBe('workflow.run.finished');
    wrapper2.unmount();
  });

  // Scenario: mobile — jsdom ne fait pas de mise en page : garde sur les sources
  // (patron de ./layout.guard.spec.ts, comme le Scenario de tokens de NotificationsBell).
  describe('Scenario: mobile (garde source)', () => {
    const source = readFileSync(join(SHELL_DIR, 'NotificationsScreen.vue'), 'utf8');

    it('la liste défile en interne, la page ne défile pas', () => {
      const root = ruleBody(source, '.notifications-screen');
      expect(root).toMatch(/overflow:\s*hidden/); // la page (coquille de l’écran) ne défile pas
      expect(root).toMatch(/min-height:\s*0/);
      const list = ruleBody(source, '.notifications-list');
      expect(list).toMatch(/overflow(-y)?:\s*auto/); // la boîte de réception défile en interne
      expect(list).toMatch(/min-height:\s*0/);
    });

    it('aucun défilement horizontal à 360 px : les libellés cassent', () => {
      expect(source).toMatch(/overflow-wrap:\s*anywhere/);
      expect(source).toMatch(/min-width:\s*0/);
    });
  });

  describe('Must (jetons et état)', () => {
    const source = readFileSync(join(SHELL_DIR, 'NotificationsScreen.vue'), 'utf8');

    it('aucune couleur en dur ; l’échec en --err, le succès en --ok', () => {
      const HEX = /#[0-9a-fA-F]{3,8}\b/;
      expect(HEX.test(source)).toBe(false);
      expect(source).toMatch(/var\(--err\)/);
      expect(source).toMatch(/var\(--ok\)/);
    });
  });
});