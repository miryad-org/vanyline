import { describe, expect, it } from 'vitest';
import {
  MAX_IMAGE_BYTES,
  MAX_IMAGES_TOTAL_BYTES,
  readImage,
  type ImageAttachment,
} from './images';

// Contrats testés (`images.sdd`, Exposes + Must) : types acceptés
// `image/png`, `image/jpeg`, `image/webp` ; refus avec un message en français
// (autre type, image vide, image au-dessus de `MAX_IMAGE_BYTES`) ;
// `data` en base64 SANS préfixe `data:` ; `MAX_IMAGE_BYTES` = 4 Mio,
// `MAX_IMAGES_TOTAL_BYTES` = 23 Mio. Rien n'est journalisé (Must not).

/** Octets d'un PNG factice (signature + quelques octets) : `readImage` ne
 *  valide ni le contenu ni la signature — que le type et la taille. */
const PNG_BYTES = new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10, 0, 1, 2, 3]);

/** Base64 attendu de `PNG_BYTES` (épinglé : `btoa`/`Buffer` ne sont pas
 *  disponibles tels quels sous `vue-tsc` ici). */
const PNG_BASE64 = 'iVBORw0KGgoAAQID';

function pngFile(
  name = 'capture.png',
  bytes: Uint8Array<ArrayBuffer> = PNG_BYTES,
): File {
  return new File([bytes], name, { type: 'image/png' });
}

describe('images.ts — constantes (images.sdd, Exposes)', () => {
  it('MAX_IMAGE_BYTES vaut 4 Mio et MAX_IMAGES_TOTAL_BYTES vaut 23 Mio', () => {
    expect(MAX_IMAGE_BYTES).toBe(4 * 1024 * 1024);
    expect(MAX_IMAGES_TOTAL_BYTES).toBe(23 * 1024 * 1024);
  });
});

describe('images.ts — readImage', () => {
  it('un PNG accepté résout avec mediaType, data en base64 sans préfixe et le nom', async () => {
    const attachment: ImageAttachment = await readImage(pngFile());
    expect(attachment.mediaType).toBe('image/png');
    expect(attachment.name).toBe('capture.png');
    expect(attachment.data).toBe(PNG_BASE64);
    expect(attachment.data.startsWith('data:')).toBe(false);
    expect(typeof attachment.id).toBe('string');
    expect(attachment.id).not.toBe('');
  });

  it('JPEG et WebP sont acceptés aussi', async () => {
    const jpeg = await readImage(new File([PNG_BYTES], 'photo.jpeg', { type: 'image/jpeg' }));
    expect(jpeg.mediaType).toBe('image/jpeg');
    const webp = await readImage(new File([PNG_BYTES], 'image.webp', { type: 'image/webp' }));
    expect(webp.mediaType).toBe('image/webp');
  });

  it('deux lectures donnent deux identifiants différents', async () => {
    const a = await readImage(pngFile());
    const b = await readImage(pngFile());
    const c = await readImage(pngFile());
    expect(new Set([a.id, b.id, c.id]).size).toBe(3);
  });

  it('un GIF est refusé avec un message qui nomme le fichier', async () => {
    const file = new File([PNG_BYTES], 'anim.gif', { type: 'image/gif' });
    await expect(readImage(file)).rejects.toThrow(/anim\.gif/);
  });

  it('une image vide (0 octet) est refusée avec un message', async () => {
    const file = new File([], 'vide.png', { type: 'image/png' });
    await expect(readImage(file)).rejects.toThrow(/vide\.png/);
  });

  it('une image au-dessus de MAX_IMAGE_BYTES est refusée avec un message', async () => {
    // La borne est « au-dessus » : MAX_IMAGE_BYTES + 1 octet.
    const file = new File([new Uint8Array(MAX_IMAGE_BYTES + 1)], 'geante.png', {
      type: 'image/png',
    });
    await expect(readImage(file)).rejects.toThrow(/geante\.png/);
  });

  it('une image d\'exactement MAX_IMAGE_BYTES est acceptée', async () => {
    const file = new File([new Uint8Array(MAX_IMAGE_BYTES)], 'limite.png', {
      type: 'image/png',
    });
    const attachment = await readImage(file);
    expect(attachment.name).toBe('limite.png');
  });
});