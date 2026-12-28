/**
 * Tests de l'aperçu d'images de l'IDE (spec `ImagePreview.sdd`, Scenarios
 * « image affichée », « SVG piégé » et « lecture en échec », plus les
 * Handles : relecture sur `path` et `file-changed`, réponse périmée ignorée,
 * dimensions/taille sous l'image, fond en damier).
 *
 * Le client /ws/fs est factice : `readBase64` est la méthode du vrai client,
 * dont le contrat (frame envoyée, garde `encoding: "base64"`, erreurs serveur
 * `VNL-SBX-019`) est vérifié dans `api/sandboxWs.spec.ts` — ici le composant
 * est testé contre un double qui résout ou rejette selon le test, et contre
 * les événements `file-changed` émis par la sandbox.
 *
 * jsdom ne charge pas les images : l'événement `load` est déclenché à la main
 * après avoir posé `naturalWidth`/`naturalHeight` (les dimensions viennent de
 * l'image chargée — Handles d'ImagePreview.sdd).
 */
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { mount } from '@vue/test-utils';
import type { VueWrapper } from '@vue/test-utils';
import { nextTick, ref } from 'vue';
import { describe, expect, it, vi } from 'vitest';
import ImagePreview from './ImagePreview.vue';

const SOURCE = readFileSync(
  join(dirname(fileURLToPath(import.meta.url)), 'ImagePreview.vue'),
  'utf8',
);

/** Base64 d'un vrai PNG 1×1 (URL `data:` valide). */
const PNG_BASE64 =
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==';

/** SVG piégé : script + gestionnaire d'erreur — le contenu ne doit JAMAIS
 *  être analysé comme HTML (Scenario « SVG piégé »). */
const SVG_TRAP =
  '<svg xmlns="http://www.w3.org/2000/svg"><script>window.__svgPwned = true;</script><image onerror="window.__svgPwned = true" href="x"/></svg>';

/** Résultat d'une lecture : `{ content, size }` (contrat `fs.sdd`) ou Error. */
type Outcome = { content: string; size: number } | Error;

interface FakeFsClient {
  readBase64: ReturnType<typeof vi.fn>;
  onEvent: ReturnType<typeof vi.fn>;
}

/** Client /ws/fs factice : `readBase64` renvoie les résultats configurés dans
 *  l'ordre (le dernier est réutilisé) ; `onEvent` retient les abonnés pour
 *  émettre des `file-changed`. `calls` journalise les chemins lus. */
function makeFs(outcomes: Outcome[] = []): {
  client: FakeFsClient;
  emit: (type: string, frame: Record<string, unknown>) => void;
  calls: string[];
} {
  let call = 0;
  const calls: string[] = [];
  const handlers: Record<string, Array<(frame: Record<string, unknown>) => void>> = {};
  const client: FakeFsClient = {
    readBase64: vi.fn((path: string) => {
      calls.push(path);
      const outcome =
        outcomes[call] ?? outcomes[outcomes.length - 1] ?? { content: PNG_BASE64, size: 68 };
      call += 1;
      return Promise.resolve().then(() => {
        if (outcome instanceof Error) throw outcome;
        return outcome;
      });
    }),
    onEvent: vi.fn((type: string, handler: (frame: Record<string, unknown>) => void) => {
      (handlers[type] ??= []).push(handler);
      return () => {
        const list = handlers[type];
        if (!list) return;
        const index = list.indexOf(handler);
        if (index !== -1) list.splice(index, 1);
      };
    }),
  };
  const emit = (type: string, frame: Record<string, unknown>): void => {
    for (const handler of [...(handlers[type] ?? [])]) handler(frame);
  };
  return { client, emit, calls };
}

/** Client à promesses contrôlées : chaque `readBase64` retourne une promesse
 *  que le test résout — pour simuler une lecture lente puis enchevêtrée
 *  (réponse périmée). */
function makeDeferredFs(): {
  client: FakeFsClient;
  pending: Array<{
    resolve: (value: { content: string; size: number }) => void;
    reject: (error: Error) => void;
  }>;
} {
  const pending: Array<{
    resolve: (value: { content: string; size: number }) => void;
    reject: (error: Error) => void;
  }> = [];
  const client: FakeFsClient = {
    readBase64: vi.fn(() => {
      return new Promise<{ content: string; size: number }>((resolve, reject) => {
        pending.push({ resolve, reject });
      });
    }),
    onEvent: vi.fn(() => () => {}),
  };
  return { client, pending };
}

async function mountPreview(path: string, client: FakeFsClient): Promise<VueWrapper> {
  const wrapper = mount(ImagePreview, {
    props: { path },
    global: { provide: { 'sandbox-fs': ref(client) } },
  });
  await settle();
  return wrapper;
}

/** Laisse partir la lecture (microtâche) et le rendu Vue. */
async function settle(): Promise<void> {
  await nextTick();
  await new Promise((resolve) => setTimeout(resolve, 0));
  await nextTick();
}

/** Pose les dimensions naturelles d'un `<img>` et déclenche son `load`
 *  (jsdom ne charge pas les images — les dimensions viennent de l'élément). */
async function triggerLoad(wrapper: VueWrapper, width: number, height: number): Promise<void> {
  const img = wrapper.get('[data-test="image-preview-img"]');
  Object.defineProperty(img.element, 'naturalWidth', { value: width, configurable: true });
  Object.defineProperty(img.element, 'naturalHeight', { value: height, configurable: true });
  await img.trigger('load');
}

describe('Scenario « image affichée » (ImagePreview.sdd)', () => {
  it('un PNG : <img> de source data:image/png;base64,… avec le nom du fichier en texte alternatif', async () => {
    const { client } = makeFs([{ content: PNG_BASE64, size: 68 }]);
    const wrapper = await mountPreview('docs/logo.png', client);

    const img = wrapper.get('[data-test="image-preview-img"]');
    expect(img.attributes('src')).toBe(`data:image/png;base64,${PNG_BASE64}`);
    expect(img.attributes('alt')).toBe('logo.png');
    // Ni erreur ni chargement : l'image est là.
    expect(wrapper.find('[data-test="image-preview-error"]').exists()).toBe(false);
    expect(wrapper.find('[data-test="image-preview-loading"]').exists()).toBe(false);
  });

  it('chaque extension de la liste porte son MIME (ide.sdd, Scenario « visualiser une image »)', async () => {
    const cases: Array<[string, string]> = [
      ['a.png', 'image/png'],
      ['a.jpg', 'image/jpeg'],
      ['a.jpeg', 'image/jpeg'],
      ['a.gif', 'image/gif'],
      ['a.webp', 'image/webp'],
      ['a.avif', 'image/avif'],
      ['a.bmp', 'image/bmp'],
      ['a.ico', 'image/x-icon'],
      ['a.svg', 'image/svg+xml'],
    ];
    for (const [path, mime] of cases) {
      const { client } = makeFs();
      const wrapper = await mountPreview(path, client);
      const img = wrapper.get('[data-test="image-preview-img"]');
      expect(img.attributes('src'), `${path} → ${mime}`).toBe(
        `data:${mime};base64,${PNG_BASE64}`,
      );
      wrapper.unmount();
    }
  });

  it('dimensions en pixels et taille en octets sous l\'image (Handles)', async () => {
    const { client } = makeFs([{ content: PNG_BASE64, size: 1234 }]);
    const wrapper = await mountPreview('docs/logo.png', client);

    await triggerLoad(wrapper, 64, 32);

    const meta = wrapper.get('[data-test="image-preview-meta"]');
    expect(meta.text()).toContain('64 × 32 px');
    expect(meta.text()).toContain('1234 octets');
  });

  it('fond en damier pour la transparence (Handles, garde source)', () => {
    // Le damier est un fond CSS (deux tons de jeton) : vérifié dans la source.
    expect(SOURCE).toMatch(/conic-gradient/);
  });
});

describe('Scenario « SVG piégé » (ImagePreview.sdd)', () => {
  it('un SVG piégé n\'existe que dans la source de l\'<img> : aucun élément issu du fichier dans la page', async () => {
    const content = btoa(SVG_TRAP);
    const { client } = makeFs([{ content, size: SVG_TRAP.length }]);
    const wrapper = await mountPreview('assets/logo.svg', client);

    // Le contenu n'est présent que comme source de l'image (URL data base64).
    const img = wrapper.get('[data-test="image-preview-img"]');
    expect(img.attributes('src')).toBe(`data:image/svg+xml;base64,${content}`);

    // Aucun élément du fichier dans la page : ni <script>, ni élément porteur
    // d'un gestionnaire d'erreur, ni second <img> — le contenu n'est jamais
    // analysé comme HTML (Must not d'ImagePreview.sdd).
    expect(wrapper.find('script').exists()).toBe(false);
    expect(wrapper.find('[onerror]').exists()).toBe(false);
    expect(wrapper.findAll('img')).toHaveLength(1);
    expect(wrapper.html()).not.toContain('<script');
    expect((window as unknown as { __svgPwned?: boolean }).__svgPwned).toBeUndefined();
  });
});

describe('Scenario « lecture en échec » (ImagePreview.sdd)', () => {
  it('une réponse d\'erreur : message role="alert", aucun <img>', async () => {
    const { client } = makeFs([new Error('VNL-SBX-019: file too large for binary read')]);
    const wrapper = await mountPreview('docs/huge.png', client);

    expect(wrapper.find('[data-test="image-preview-img"]').exists()).toBe(false);
    const alert = wrapper.get('[data-test="image-preview-error"]');
    expect(alert.attributes('role')).toBe('alert');
    expect(alert.text()).toContain('VNL-SBX-019');
  });

  it('une réponse sans encoding:"base64" (sandbox trop ancienne) : message role="alert", aucun <img>', async () => {
    // Le vrai client rejette une réponse sans `encoding: "base64"` (contrat
    // `fs.sdd`, testé dans `api/sandboxWs.spec.ts`) : le composant affiche
    // l'alerte à la place de l'image — jamais un binaire corrompu.
    const { client } = makeFs([
      new Error('read docs/logo.png : réponse sans encoding "base64" (sandbox trop ancienne ?)'),
    ]);
    const wrapper = await mountPreview('docs/logo.png', client);

    expect(wrapper.find('[data-test="image-preview-img"]').exists()).toBe(false);
    const alert = wrapper.get('[data-test="image-preview-error"]');
    expect(alert.attributes('role')).toBe('alert');
  });
});

describe('Handles — relecture et réponse périmée (ImagePreview.sdd)', () => {
  it('relecture quand path change (changement d\'onglet)', async () => {
    const { client, calls } = makeFs();
    const wrapper = await mountPreview('docs/a.png', client);
    expect(calls).toEqual(['docs/a.png']);

    await wrapper.setProps({ path: 'docs/b.png' });
    await settle();

    expect(calls).toEqual(['docs/a.png', 'docs/b.png']);
    expect(wrapper.get('[data-test="image-preview-img"]').attributes('alt')).toBe('b.png');
  });

  it('relecture quand la sandbox signale file-changed sur ce chemin — un autre chemin ne relit pas', async () => {
    const { client, emit, calls } = makeFs();
    await mountPreview('docs/logo.png', client);
    expect(calls).toEqual(['docs/logo.png']);

    emit('file-changed', { event: 'file-changed', path: 'docs/logo.png' });
    await settle();
    expect(calls).toEqual(['docs/logo.png', 'docs/logo.png']);

    emit('file-changed', { event: 'file-changed', path: 'docs/autre.png' });
    await settle();
    expect(calls).toEqual(['docs/logo.png', 'docs/logo.png']);
  });

  it('une réponse périmée est ignorée : la lecture lente n\'écrase pas le contenu courant', async () => {
    const { client, pending } = makeDeferredFs();
    const wrapper = await mountPreview('docs/a.png', client);

    // Changement de chemin → seconde lecture ; la première est encore en vol.
    await wrapper.setProps({ path: 'docs/b.png' });
    await nextTick();
    expect(pending).toHaveLength(2);

    // La réponse courante arrive d'abord, puis la périmée.
    pending[1]?.resolve({ content: 'BBB', size: 3 });
    await settle();
    const srcCourant = wrapper.get('[data-test="image-preview-img"]').attributes('src');
    expect(srcCourant).toContain('base64,BBB');

    pending[0]?.resolve({ content: 'AAA', size: 4 });
    await settle();
    expect(wrapper.get('[data-test="image-preview-img"]').attributes('src')).toBe(srcCourant);
  });

  it('une relecture en échec efface l\'image et affiche l\'alerte (aucune image obsolète)', async () => {
    const { client, emit } = makeFs([
      { content: PNG_BASE64, size: 68 },
      new Error('VNL-SBX-019: file too large for binary read'),
    ]);
    const wrapper = await mountPreview('docs/logo.png', client);
    expect(wrapper.find('[data-test="image-preview-img"]').exists()).toBe(true);

    emit('file-changed', { event: 'file-changed', path: 'docs/logo.png' });
    await settle();

    expect(wrapper.find('[data-test="image-preview-img"]').exists()).toBe(false);
    expect(wrapper.get('[data-test="image-preview-error"]').attributes('role')).toBe('alert');
  });

  it('état de chargement tant que la lecture est en vol', async () => {
    const { client, pending } = makeDeferredFs();
    const wrapper = await mountPreview('docs/a.png', client);

    // Lecture en vol : ni image, ni erreur.
    expect(wrapper.find('[data-test="image-preview-img"]').exists()).toBe(false);
    expect(wrapper.find('[data-test="image-preview-error"]').exists()).toBe(false);
    expect(wrapper.get('[data-test="image-preview-loading"]').attributes('role')).toBe('status');

    pending[0]?.resolve({ content: PNG_BASE64, size: 68 });
    await settle();
    expect(wrapper.find('[data-test="image-preview-img"]').exists()).toBe(true);
  });
});