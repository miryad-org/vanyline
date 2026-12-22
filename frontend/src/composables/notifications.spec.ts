// Contrat : ./notifications.sdd (Scenarios « interrogation tant que visible » et
// « échec silencieux » ; `Exposes` : état réactif PARTAGÉ, un seul compteur pour toute
// l'application). L'interrogation vise `GET /api/v1/notifications/count` via le client.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useNotifications } from './notifications';

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

describe('notifications (store)', () => {
  let fetchSpy: ReturnType<typeof vi.spyOn>;
  const seenUrls: string[] = [];

  beforeEach(() => {
    vi.useFakeTimers();
    fetchSpy = vi.spyOn(globalThis, 'fetch');
    fetchSpy.mockReset();
    seenUrls.length = 0;
    fetchSpy.mockImplementation(async (url: string) => {
      seenUrls.push(url);
      return jsonResponse({ unread: 0, unread_groups: 0 });
    });
  });

  afterEach(() => {
    useNotifications().stop();
    fetchSpy.mockRestore();
    vi.useRealTimers();
    // Rétablit la visibilité par défaut de jsdom (les tests la masquent).
    Object.defineProperty(document, 'visibilityState', { value: 'visible', configurable: true });
  });

  function setVisibility(state: 'visible' | 'hidden'): void {
    Object.defineProperty(document, 'visibilityState', { value: state, configurable: true });
    document.dispatchEvent(new Event('visibilitychange'));
  }

  it('interrogation tant que visible : aucune interrogation pendant le masquage, immédiate au retour, puis toutes les 30 s ; stop() les arrête', async () => {
    const { unread, start, stop } = useNotifications();

    start();
    await vi.advanceTimersByTimeAsync(0);
    const apresDemarrage = seenUrls.length;
    expect(apresDemarrage).toBeGreaterThanOrEqual(1); // l'onglet est visible : on interroge
    expect(unread.value).toBe(0);

    // Masqué : aucune interrogation, même après 30 s.
    setVisibility('hidden');
    await vi.advanceTimersByTimeAsync(30_000);
    expect(seenUrls.length).toBe(apresDemarrage);

    // Retour au premier plan : une interrogation immédiate…
    setVisibility('visible');
    await vi.advanceTimersByTimeAsync(0);
    expect(seenUrls.length).toBe(apresDemarrage + 1);
    expect(seenUrls[seenUrls.length - 1]).toBe('/api/v1/notifications/count');

    // …puis toutes les 30 s.
    await vi.advanceTimersByTimeAsync(30_000);
    expect(seenUrls.length).toBe(apresDemarrage + 2);

    // stop() les arrête.
    stop();
    await vi.advanceTimersByTimeAsync(90_000);
    expect(seenUrls.length).toBe(apresDemarrage + 2);
  });

  it('échec silencieux : getCounts qui rejette garde la dernière valeur, aucune erreur', async () => {
    fetchSpy.mockImplementation(async () => jsonResponse({ unread: 3, unread_groups: 1 }));
    const { unread, refresh, start, stop } = useNotifications();

    start();
    await vi.advanceTimersByTimeAsync(0);
    expect(unread.value).toBe(3);

    // L'interrogation échoue (500) : la dernière valeur tient.
    fetchSpy.mockImplementation(async () => jsonResponse({ error: 'HTTP 500' }, 500));
    await vi.advanceTimersByTimeAsync(30_000);
    expect(unread.value).toBe(3);

    // Aucune erreur ne remonte : `refresh()` résout sans rejeter.
    await expect(refresh()).resolves.toBeUndefined();
    expect(unread.value).toBe(3);
    stop();
  });

  it('état partagé : useNotifications() rend le même compteur à chaque appel', () => {
    const a = useNotifications();
    const b = useNotifications();
    expect(a.unread).toBe(b.unread);
  });
});