import { existsSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

// Contrat : `frontend.sdd`, scenario « application installable (PWA, 0.1.1) ».
// Les fichiers vérifiés sont les artefacts statiques servis tels quels :
// `index.html` (racine du frontend) et `public/` (manifeste, icônes, favicon).

const FRONTEND_DIR = join(dirname(fileURLToPath(import.meta.url)), '..');
const PUBLIC_DIR = join(FRONTEND_DIR, 'public');

function readText(file: string): string {
  return readFileSync(file, 'utf8');
}

/** Dimensions d'un PNG lues dans son chunk IHDR — sans dépendance externe. */
function pngDimensions(file: string): { width: number; height: number } {
  const buf = readFileSync(file);
  const signature = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
  expect([...buf.subarray(0, 8)], `${file} : signature PNG`).toEqual(signature);
  expect(buf.toString('ascii', 12, 16), `${file} : chunk IHDR`).toBe('IHDR');
  return { width: buf.readUInt32BE(16), height: buf.readUInt32BE(20) };
}

interface ManifestIcon {
  src: string;
  sizes: string;
  type: string;
  purpose?: string;
}

interface Manifest {
  name: string;
  short_name: string;
  start_url: string;
  scope: string;
  display: string;
  theme_color: string;
  background_color: string;
  icons: ManifestIcon[];
}

function parseIndex(): Document {
  const html = readText(join(FRONTEND_DIR, 'index.html'));
  return new DOMParser().parseFromString(html, 'text/html');
}

function readManifest(): Manifest {
  return JSON.parse(readText(join(PUBLIC_DIR, 'manifest.webmanifest'))) as Manifest;
}

describe('PWA — application installable (frontend.sdd, scenario « application installable (PWA, 0.1.1) »)', () => {
  it('index.html : lang="fr", titre « vanyline », sans nom de station', () => {
    const doc = parseIndex();
    expect(doc.documentElement.getAttribute('lang')).toBe('fr');
    const title = doc.querySelector('title')?.textContent?.trim();
    expect(title).toBe('vanyline');
  });

  it('index.html : lie /manifest.webmanifest', () => {
    const doc = parseIndex();
    const href = doc.querySelector('link[rel="manifest"]')?.getAttribute('href');
    expect(href).toBe('/manifest.webmanifest');
    expect(existsSync(join(PUBLIC_DIR, 'manifest.webmanifest')), 'le manifeste référencé existe dans public/').toBe(
      true,
    );
  });

  it('index.html : lie /favicon.svg (la marque « A1 »)', () => {
    const doc = parseIndex();
    const href = doc.querySelector('link[rel="icon"]')?.getAttribute('href');
    expect(href).toBe('/favicon.svg');
    expect(existsSync(join(PUBLIC_DIR, 'favicon.svg')), 'favicon.svg existe dans public/').toBe(true);
  });

  it('index.html : apple-touch-icon 180, fichier existant aux dimensions annoncées', () => {
    const doc = parseIndex();
    const link = doc.querySelector('link[rel="apple-touch-icon"]');
    expect(link, 'lien apple-touch-icon présent').not.toBeNull();
    expect(link?.getAttribute('href')).toBe('/apple-touch-icon.png');
    expect(link?.getAttribute('sizes')).toBe('180x180');
    const file = join(PUBLIC_DIR, 'apple-touch-icon.png');
    expect(existsSync(file), 'apple-touch-icon.png existe dans public/').toBe(true);
    expect(pngDimensions(file)).toEqual({ width: 180, height: 180 });
  });

  it('manifest.webmanifest : nom, nom court, ports, affichage et couleurs', () => {
    const manifest = readManifest();
    expect(manifest.name).toBe('vanyline');
    expect(manifest.short_name).toBe('vanyline');
    expect(manifest.start_url).toBe('/');
    expect(manifest.scope).toBe('/');
    expect(manifest.display).toBe('standalone');
    expect(manifest.theme_color).toBe('#2b1d16');
    expect(manifest.background_color).toBe('#2b1d16');
  });

  it('manifest.webmanifest : icônes PNG 192, 512 et 512 maskable, fichiers aux dimensions annoncées', () => {
    const manifest = readManifest();
    const icons = manifest.icons ?? [];
    const findIcon = (sizes: string, maskable: boolean): ManifestIcon | undefined =>
      icons.find(
        (icon) => icon.sizes === sizes && Boolean(icon.purpose?.includes('maskable')) === maskable,
      );
    const expected = [
      { sizes: '192x192', maskable: false, width: 192, height: 192 },
      { sizes: '512x512', maskable: false, width: 512, height: 512 },
      { sizes: '512x512', maskable: true, width: 512, height: 512 },
    ];
    for (const entry of expected) {
      const label = `icône ${entry.sizes}${entry.maskable ? ' maskable' : ''}`;
      const icon = findIcon(entry.sizes, entry.maskable);
      expect(icon, `${label} déclarée dans le manifeste`).toBeDefined();
      expect(icon?.type, `${label} : type image/png`).toBe('image/png');
      const file = join(PUBLIC_DIR, (icon?.src ?? '').replace(/^\//, ''));
      expect(existsSync(file), `fichier ${icon?.src ?? '(aucun)'} présent dans public/`).toBe(true);
      expect(pngDimensions(file), `dimensions de ${icon?.src ?? '(aucun)'}`).toEqual({
        width: entry.width,
        height: entry.height,
      });
    }
  });
});