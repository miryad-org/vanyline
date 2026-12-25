import { existsSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { registerServiceWorker } from './registerServiceWorker';

// Contrat : `frontend.sdd`, scenario « service worker sans cache ».
// Deux surfaces : le fichier statique `/sw.js` (rien en cache, gestionnaire fetch
// passif) et l'enregistrement au démarrage (build de production seulement, là où
// `serviceWorker` existe ; un échec est journalisé et n'empêche rien).

const PUBLIC_DIR = join(dirname(fileURLToPath(import.meta.url)), '..', 'public');
const SW_PATH = join(PUBLIC_DIR, 'sw.js');

/** jsdom n'implémente pas `serviceWorker` : on le pose pour les tests d'enregistrement. */
function stubServiceWorker(register: ReturnType<typeof vi.fn>): void {
  Object.defineProperty(navigator, 'serviceWorker', {
    value: { register },
    configurable: true,
    writable: true,
  });
}

function readSw(): string {
  return existsSync(SW_PATH) ? readFileSync(SW_PATH, 'utf8') : '';
}

afterEach(() => {
  vi.unstubAllEnvs();
  vi.restoreAllMocks();
  Reflect.deleteProperty(navigator, 'serviceWorker');
});

describe('service worker sans cache — /sw.js (frontend.sdd, scenario « service worker sans cache »)', () => {
  it('/sw.js existe dans public/', () => {
    expect(existsSync(SW_PATH), 'frontend/public/sw.js existe').toBe(true);
  });

  it('/sw.js ne met rien en cache', () => {
    // Aucune utilisation de l'API CacheStorage (`caches`) : toute réponse réseau
    // resterait figée et une montée de version ne serait jamais vue.
    expect(readSw(), 'aucune utilisation de CacheStorage').not.toContain('caches');
  });

  it('/sw.js ne répond à la place du réseau pour aucune requête', () => {
    // Un gestionnaire `fetch` passif : jamais de réponse substituée (`respondWith`).
    expect(readSw(), 'aucune réponse interceptée').not.toContain('respondWith');
  });

  it('/sw.js a un gestionnaire fetch présent mais passif', () => {
    expect(readSw()).toMatch(/addEventListener\(\s*['"]fetch['"]/);
  });
});

describe('service worker sans cache — enregistrement (frontend.sdd, scenario « service worker sans cache »)', () => {
  it('build de production + serviceWorker présent : enregistre /sw.js', () => {
    vi.stubEnv('PROD', true);
    const register = vi.fn().mockResolvedValue({});
    stubServiceWorker(register);
    registerServiceWorker();
    expect(register).toHaveBeenCalledWith('/sw.js');
  });

  it('build de production sans serviceWorker : n’empêche rien', () => {
    vi.stubEnv('PROD', true);
    // jsdom : pas de `serviceWorker` par défaut.
    expect('serviceWorker' in navigator).toBe(false);
    expect(() => registerServiceWorker()).not.toThrow();
  });

  it('hors build de production : n’enregistre pas', () => {
    // `import.meta.env.PROD` vaut false sous vitest (build de test/dev).
    const register = vi.fn().mockResolvedValue({});
    stubServiceWorker(register);
    registerServiceWorker();
    expect(register).not.toHaveBeenCalled();
  });

  it('échec d’enregistrement : journalisé et n’empêche rien', async () => {
    vi.stubEnv('PROD', true);
    const register = vi.fn().mockRejectedValue(new Error('enregistrement impossible'));
    stubServiceWorker(register);
    const spy = vi.spyOn(console, 'error').mockImplementation(() => {});
    expect(() => registerServiceWorker()).not.toThrow();
    await vi.waitFor(() => {
      expect(spy, 'l’échec est journalisé').toHaveBeenCalled();
    });
  });
});