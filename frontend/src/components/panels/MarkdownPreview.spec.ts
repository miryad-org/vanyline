/**
 * Tests de l'aperçu Markdown de l'IDE (spec `ide.sdd`, Scenarios « ouvrir
 * l'aperçu à côté », « l'aperçu suit la frappe », « l'aperçu n'exécute ni
 * ne télécharge rien » et « aperçu — jamais de contenu périmé »).
 * markdown-it est la VRAIE bibliothèque, configurée
 * `html: false` : les payloads hostiles sont réels et passent par le vrai
 * rendu — rien n'est simulé (même approche que `MarkdownWidget.spec.ts`).
 *
 * Le texte vivant est un registre fourni par `IdeShell` (câblage testé dans
 * `IdeShell.spec.ts`, publication testée dans `panels/Editor.spec.ts`) ; ici
 * il est fixé par test avant le montage.
 */
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { mount } from '@vue/test-utils';
import type { VueWrapper } from '@vue/test-utils';
import { nextTick, reactive, ref } from 'vue';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import MarkdownPreview from './MarkdownPreview.vue';
import type { PreviewTextSource } from './MarkdownPreview.vue';

const SOURCE = readFileSync(
  join(dirname(fileURLToPath(import.meta.url)), 'MarkdownPreview.vue'),
  'utf8',
);

/** Chemin prévisualisé par défaut : `docs/guide.md` (lien relatif testé
 *  depuis ce dossier). */
const PATH = 'docs/guide.md';

/** Client /ws/fs factice : `read` renvoie `content` (ou rejette si
 *  `fail` est fourni). */
function makeFsClient(
  content = '# lu dans la sandbox\n',
  fail?: Error,
) {
  return {
    request: vi.fn(async (op: string, _params: Record<string, unknown>) => {
      if (op === 'read') {
        if (fail !== undefined) throw fail;
        return { ok: true, content };
      }
      return { ok: false, error: 'unknown' };
    }),
  };
}

/** Client /ws/fs à promesses contrôlées : chaque appel `read` retourne une
 *  promesse que le test résout (`settleReads`) ou rejette (`failReads`) —
 *  pour simuler une relecture lente puis en échec (Scenario « aperçu —
 *  jamais de contenu périmé »). */
function makeDeferredFsClient() {
  const pending: Array<{
    resolve: (content: string) => void;
    reject: (error: Error) => void;
  }> = [];
  const client = {
    request: vi.fn((_op: string, _params: Record<string, unknown>) => {
      return new Promise<{ ok: boolean; content: string }>((resolve, reject) => {
        pending.push({
          resolve: (content: string) => resolve({ ok: true, content }),
          reject,
        });
      });
    }),
  };
  return { client, pending };
}

/** Registre de texte vivant factice (même forme que celui d'IdeShell). */
function makeRegistry(initial: Record<string, string> = {}): PreviewTextSource {
  const texts = reactive(initial);
  return {
    texts,
    publish: (path: string, text: string) => {
      texts[path] = text;
    },
    unpublish: (path: string) => {
      delete texts[path];
    },
  };
}

async function mountPreview(
  options: {
    registry?: PreviewTextSource;
    client?: ReturnType<typeof makeFsClient>;
    openFile?: (path: string) => void;
    path?: string;
  } = {},
): Promise<VueWrapper> {
  const provide: Record<string, unknown> = {
    'sandbox-fs': ref(options.client ?? makeFsClient()),
  };
  if (options.registry !== undefined) provide['preview-text'] = options.registry;
  if (options.openFile !== undefined) provide['open-file'] = options.openFile;
  return mount(MarkdownPreview, {
    props: { path: options.path ?? PATH },
    global: { provide },
  });
}

/** Laisse partir les microtâches (lectures, watchers) et l'anti-rebond
 *  (≤ 200 ms). Une source arrivée en cours de passe replanifie son propre
 *  anti-rebond : trois passes couvrent la chaîne lecture → rendu. */
async function settle(): Promise<void> {
  for (let pass = 0; pass < 3; pass++) {
    await nextTick();
    await vi.advanceTimersByTimeAsync(200);
  }
  await nextTick();
}

/** Texte rendu de l'aperçu. */
function body(wrapper: VueWrapper): string {
  return wrapper.get('[data-test="markdown-preview"]').text();
}

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe('MarkdownPreview — rendu (ide.sdd)', () => {
  it('rend le markdown : titre et liste', async () => {
    const wrapper = await mountPreview({
      registry: makeRegistry({ [PATH]: '# Titre\n\n- a\n- b' }),
    });
    await settle();
    const root = wrapper.get('[data-test="markdown-preview"]');
    expect(root.find('h1').text()).toBe('Titre');
    expect(root.findAll('li')).toHaveLength(2);
  });
});

describe('Scenario : l\'aperçu n\'exécute ni ne télécharge rien (ide.sdd)', () => {
  async function renderMarkdown(
    markdown: string,
    options: { openFile?: (path: string) => void } = {},
  ): Promise<VueWrapper> {
    const wrapper = await mountPreview({
      registry: makeRegistry({ [PATH]: markdown }),
      openFile: options.openFile,
    });
    await settle();
    return wrapper;
  }

  it('le HTML brut reste du texte — aucun script n\'existe dans le DOM', async () => {
    const wrapper = await renderMarkdown(
      '<script>window.__mdPreviewPwned=1</script>\n\n<b>gras</b> et <img src=x onerror=window.__mdPreviewPwned=2>',
    );
    const root = wrapper.get('[data-test="markdown-preview"]');
    // Aucun script, aucune image, aucun élément HTML issu du texte : tout est
    // échappé.
    expect(root.find('script').exists()).toBe(false);
    expect(root.find('img').exists()).toBe(false);
    expect(root.find('b').exists()).toBe(false);
    expect((window as unknown as Record<string, unknown>).__mdPreviewPwned).toBeUndefined();
    // Le balisage hostile apparaît comme texte brut, jamais interprété.
    expect(root.text()).toContain('<script>window.__mdPreviewPwned=1</script>');
    expect(root.text()).toContain('<b>gras</b>');
  });

  it('l\'image est remplacée par son texte alternatif — rien n\'est téléchargé', async () => {
    const wrapper = await renderMarkdown('![logo](https://exemple.test/x.png)');
    const root = wrapper.get('[data-test="markdown-preview"]');
    expect(root.find('img').exists()).toBe(false);
    expect(root.text()).toContain('logo');
  });

  it('le lien javascript: n\'est pas un lien', async () => {
    const wrapper = await renderMarkdown('[x](javascript:window.__linkPwned=1)');
    const root = wrapper.get('[data-test="markdown-preview"]');
    // markdown-it refuse ces URL : le lien est rendu en texte brut, aucun
    // ancrage.
    expect(root.find('a').exists()).toBe(false);
    expect(root.find('a[href^="javascript:"]').exists()).toBe(false);
    expect(root.text()).toContain('javascript:window.__linkPwned=1');
    expect((window as unknown as Record<string, unknown>).__linkPwned).toBeUndefined();
  });

  it('le lien externe s\'ouvre dans un nouvel onglet (rel="noopener noreferrer")', async () => {
    const wrapper = await renderMarkdown('[exemple](https://exemple.test/page)');
    const lien = wrapper.get('[data-test="markdown-preview"] a');
    expect(lien.attributes('href')).toBe('https://exemple.test/page');
    expect(lien.attributes('target')).toBe('_blank');
    expect(lien.attributes('rel')).toBe('noopener noreferrer');
  });

  it('le lien relatif ouvre le fichier visé DANS l\'IDE — jamais de navigation de la page', async () => {
    const openFile = vi.fn();
    const wrapper = await renderMarkdown('[doc](../docs/a.md)', { openFile });
    expect(openFile).not.toHaveBeenCalled();

    // Depuis `docs/guide.md`, `../docs/a.md` résout `docs/a.md` — dans le
    // dépôt : le clic ouvre le fichier dans l'IDE, sans navigation.
    const anchor = wrapper.get('a[data-preview-link]');
    const event = new MouseEvent('click', { bubbles: true, cancelable: true });
    anchor.element.dispatchEvent(event);
    expect(openFile).toHaveBeenCalledWith('docs/a.md');
    expect(event.defaultPrevented).toBe(true);
  });

  it('un chemin sortant du dépôt ne fait rien', async () => {
    const openFile = vi.fn();
    const wrapper = await renderMarkdown('[hors](../../../out.md)\n[absolu](/etc/passwd.md)', {
      openFile,
    });
    const anchors = wrapper.findAll('a[data-preview-link]');
    expect(anchors).toHaveLength(2);
    for (const anchor of anchors) {
      const event = new MouseEvent('click', { bubbles: true, cancelable: true });
      anchor.element.dispatchEvent(event);
      // Intercepté (jamais de navigation) mais aucune ouverture : le chemin
      // sort du dépôt ou est absolu.
      expect(event.defaultPrevented).toBe(true);
    }
    expect(openFile).not.toHaveBeenCalled();
  });

  it('une ancre seule ne fait rien', async () => {
    const openFile = vi.fn();
    const wrapper = await renderMarkdown('[section](#section)', { openFile });
    const anchor = wrapper.get('a[data-preview-link]');
    const event = new MouseEvent('click', { bubbles: true, cancelable: true });
    anchor.element.dispatchEvent(event);
    expect(openFile).not.toHaveBeenCalled();
    expect(event.defaultPrevented).toBe(true);
  });
});

describe('Scenario : aperçu — liens encodés et liens piégés (ide.sdd)', () => {
  async function renderMarkdown(
    markdown: string,
    openFile = vi.fn(),
  ): Promise<{ wrapper: VueWrapper; openFile: ReturnType<typeof vi.fn> }> {
    const wrapper = await mountPreview({
      registry: makeRegistry({ [PATH]: markdown }),
      openFile,
    });
    await settle();
    return { wrapper, openFile };
  }

  /** Déclenche un clic (ou clic du milieu via `auxclick`) sur l'ancrage. */
  function activate(
    anchor: { element: Element },
    type: 'click' | 'auxclick' = 'click',
  ): MouseEvent {
    const event = new MouseEvent(type, { bubbles: true, cancelable: true, button: 1 });
    anchor.element.dispatchEvent(event);
    return event;
  }

  it('les liens encodés s\'ouvrent sous leur vrai nom', async () => {
    const { wrapper, openFile } = await renderMarkdown(
      '[a](été.md)\n\n[b](<mon fichier.md>)',
    );
    const anchors = wrapper.findAll('a[data-preview-link]');
    expect(anchors).toHaveLength(2);
    activate(anchors[0]!);
    activate(anchors[1]!);
    // Décodés, les liens résolvent depuis `docs/guide.md` — sous leur vrai
    // nom, jamais sous leur forme encodée.
    expect(openFile).toHaveBeenNthCalledWith(1, 'docs/été.md');
    expect(openFile).toHaveBeenNthCalledWith(2, 'docs/mon fichier.md');
  });

  it('la requête ?… est ignorée', async () => {
    const { wrapper, openFile } = await renderMarkdown('[q](c.md?x=1)');
    const event = activate(wrapper.get('a[data-preview-link]'));
    expect(openFile).toHaveBeenCalledWith('docs/c.md');
    expect(event.defaultPrevented).toBe(true);
  });

  it('la sortie du dépôt reste sans effet même encodée', async () => {
    const { wrapper, openFile } = await renderMarkdown('[e](%2e%2e/%2e%2e/x.md)');
    const event = activate(wrapper.get('a[data-preview-link]'));
    expect(event.defaultPrevented).toBe(true);
    expect(openFile).not.toHaveBeenCalled();
  });

  it('un % mal formé ne fait rien lever', async () => {
    const { wrapper } = await renderMarkdown('[m](bad%.md)');
    const anchor = wrapper.get('a[data-preview-link]');
    let event: MouseEvent | undefined;
    expect(() => {
      event = activate(anchor);
    }).not.toThrow();
    // Intercepté sans lever : le décodage impossible ne bloque pas le clic.
    expect(event!.defaultPrevented).toBe(true);
  });

  it('//hote/x est un lien externe (nouvel onglet)', async () => {
    const { wrapper } = await renderMarkdown('[p](//hote/x)');
    const lien = wrapper.get('a');
    expect(lien.attributes('href')).toBe('//hote/x');
    expect(lien.attributes('target')).toBe('_blank');
    expect(lien.attributes('rel')).toBe('noopener noreferrer');
    expect(lien.attributes('data-preview-link')).toBeUndefined();
  });

  it('le clic du milieu n\'ouvre jamais d\'onglet pour un lien non externe', async () => {
    const { wrapper, openFile } = await renderMarkdown('[a](été.md)\n\n[b](a%23b.md)');
    const [a, b] = wrapper.findAll('a[data-preview-link]');
    const event = activate(a!, 'auxclick');
    expect(event.defaultPrevented).toBe(true);
    activate(b!, 'auxclick');
    expect(openFile).toHaveBeenNthCalledWith(1, 'docs/été.md');
    expect(openFile).toHaveBeenNthCalledWith(2, 'docs/a#b.md');
  });
});

describe('Scenario : l\'aperçu suit la frappe (ide.sdd)', () => {
  it('le texte vivant publié est montré — anti-rebond de 200 ms au plus', async () => {
    const registry = makeRegistry({ [PATH]: '# v1' });
    const wrapper = await mountPreview({ registry });
    await settle();
    expect(body(wrapper)).toContain('v1');

    // Frappe : l'éditeur publie le nouveau texte, avant l'enregistrement
    // automatique.
    registry.publish(PATH, '# v2');
    await nextTick();
    await vi.advanceTimersByTimeAsync(150);
    // Avant la fin de l'anti-rebond : pas encore de nouveau rendu.
    expect(body(wrapper)).not.toContain('v2');

    await vi.advanceTimersByTimeAsync(50);
    await nextTick();
    expect(body(wrapper)).toContain('v2');
  });

  it('éditeur ouvert : aucune lecture disque — le texte vivant fait foi', async () => {
    const client = makeFsClient();
    const wrapper = await mountPreview({
      registry: makeRegistry({ [PATH]: '# vif' }),
      client,
    });
    await settle();
    expect(client.request).not.toHaveBeenCalled();
    expect(body(wrapper)).toContain('vif');
  });

  it('éditeur fermé : l\'aperçu montre le contenu lu dans la sandbox', async () => {
    const client = makeFsClient('# contenu du fichier\n');
    const wrapper = await mountPreview({ registry: makeRegistry(), client });
    await settle();
    expect(client.request).toHaveBeenCalledWith('read', { path: PATH, raw: true });
    expect(body(wrapper)).toContain('contenu du fichier');
  });

  it('fermeture de l\'éditeur pendant l\'aperçu : relecture du fichier dans la sandbox', async () => {
    const client = makeFsClient('# contenu du fichier\n');
    const registry = makeRegistry({ [PATH]: '# vif' });
    const wrapper = await mountPreview({ registry, client });
    await settle();
    expect(client.request).not.toHaveBeenCalled();

    // L'éditeur se ferme : son texte vivant quitte le registre.
    registry.unpublish(PATH);
    await settle();

    expect(client.request).toHaveBeenCalledWith('read', { path: PATH, raw: true });
    expect(body(wrapper)).toContain('contenu du fichier');
  });

  it('lecture en échec : message role="alert"', async () => {
    const client = makeFsClient('', new Error('connexion perdue'));
    const wrapper = await mountPreview({ registry: makeRegistry(), client });
    await settle();
    const alert = wrapper.get('[data-test="markdown-preview-error"]');
    expect(alert.attributes('role')).toBe('alert');
    expect(alert.text()).toContain('connexion perdue');
  });

  it('client fs résolu après le montage : la lecture a lieu dès sa résolution', async () => {
    const client = makeFsClient('# contenu tardif\n');
    const fsRef = ref<typeof client | null>(null);
    const wrapper = mount(MarkdownPreview, {
      props: { path: PATH },
      global: { provide: { 'preview-text': makeRegistry(), 'sandbox-fs': fsRef } },
    });
    await settle();
    expect(client.request).not.toHaveBeenCalled();

    // La connexion /ws/fs se résout après coup (ticket + handshake).
    fsRef.value = client;
    await settle();
    expect(client.request).toHaveBeenCalledWith('read', { path: PATH, raw: true });
    expect(body(wrapper)).toContain('contenu tardif');
  });

  it('le défilement est conservé quand le texte change', async () => {
    const registry = makeRegistry({ [PATH]: '# v1' });
    const wrapper = await mountPreview({ registry });
    await settle();

    // jsdom ne gère pas le défilement : on observe la position lue avant la
    // mise à jour du contenu et réappliquée après (contrat du Scenario).
    const scroller = wrapper.get('[data-test="markdown-preview-body"]');
    let position = 0;
    let restorations = 0;
    Object.defineProperty(scroller.element, 'scrollTop', {
      get: () => position,
      set: (value: number) => {
        position = value;
        restorations += 1;
      },
      configurable: true,
    });
    position = 123;

    registry.publish(PATH, '# v2 plus long');
    await settle();

    expect(body(wrapper)).toContain('v2');
    expect(position).toBe(123);
    expect(restorations).toBeGreaterThan(0);
  });
});

describe('Scenario : aperçu — jamais de contenu périmé (ide.sdd)', () => {
  it('éditeur fermé : l\'ancienne lecture est effacée pendant la relecture lente, puis le nouveau contenu s\'affiche', async () => {
    const { client, pending } = makeDeferredFsClient();
    const registry = makeRegistry();
    const wrapper = await mountPreview({ registry, client });

    // Première lecture (éditeur fermé) : son contenu s'affiche.
    pending[0]!.resolve('# disque v1\n');
    await settle();
    expect(body(wrapper)).toContain('v1');

    // L'éditeur s'ouvre (texte vivant), puis se ferme : relecture lente.
    registry.publish(PATH, '# vivant');
    await settle();
    registry.unpublish(PATH);
    await nextTick();
    await vi.advanceTimersByTimeAsync(250);
    await nextTick();

    // L'ancienne lecture est effacée : pendant la relecture, rien de
    // périmé ne s'affiche (chargement, pas de « v1 »).
    expect(body(wrapper)).not.toContain('v1');
    expect(wrapper.find('[data-test="markdown-preview-error"]').exists()).toBe(false);
    expect(wrapper.find('[data-test="markdown-preview-loading"]').exists()).toBe(true);

    // La relecture aboutit : le nouveau contenu s'affiche.
    pending[1]!.resolve('# disque v2\n');
    await settle();
    expect(body(wrapper)).toContain('v2');
    expect(body(wrapper)).not.toContain('v1');
  });

  it('texte vivant revenu : l\'ancienne erreur est effacée — relecture lente sans alerte périmée, puis alerte fraîche', async () => {
    const { client, pending } = makeDeferredFsClient();
    const registry = makeRegistry();
    const wrapper = await mountPreview({ registry, client });

    // Lecture en échec : l'alerte s'affiche.
    pending[0]!.reject(new Error('connexion perdue'));
    await settle();
    expect(wrapper.get('[data-test="markdown-preview-error"]').text()).toContain(
      'connexion perdue',
    );

    // Le texte vivant revient (l'éditeur rouvre) : l'erreur est effacée.
    registry.publish(PATH, '# vivant');
    await settle();
    expect(wrapper.find('[data-test="markdown-preview-error"]').exists()).toBe(false);
    expect(body(wrapper)).toContain('vivant');

    // L'éditeur se referme : relecture lente — l'ancienne erreur ne doit
    // pas réapparaître pendant le chargement.
    registry.unpublish(PATH);
    await nextTick();
    await vi.advanceTimersByTimeAsync(250);
    await nextTick();
    expect(wrapper.find('[data-test="markdown-preview-error"]').exists()).toBe(false);

    // La relecture échoue : l'alerte fraîche s'affiche.
    pending[1]!.reject(new Error('sandbox injoignable'));
    await settle();
    expect(wrapper.get('[data-test="markdown-preview-error"]').text()).toContain(
      'sandbox injoignable',
    );
  });

  it('relecture en échec après une lecture réussie : l\'alerte s\'affiche, pas l\'ancien contenu', async () => {
    const { client, pending } = makeDeferredFsClient();
    const registry = makeRegistry();
    const wrapper = await mountPreview({ registry, client });

    pending[0]!.resolve('# disque v1\n');
    await settle();
    expect(body(wrapper)).toContain('v1');

    // L'éditeur s'ouvre puis se referme : la relecture échoue.
    registry.publish(PATH, '# vivant');
    await settle();
    registry.unpublish(PATH);
    await nextTick();
    pending[1]!.reject(new Error('connexion perdue'));
    await settle();

    // L'ancien contenu est effacé : c'est l'alerte qui s'affiche.
    const alert = wrapper.find('[data-test="markdown-preview-error"]');
    expect(alert.exists()).toBe(true);
    expect(alert.text()).toContain('connexion perdue');
    expect(body(wrapper)).not.toContain('v1');
  });

  it('relecture lente puis en échec : une réponse tardive d\'une lecture précédente ne fait pas revivre du contenu périmé', async () => {
    const { client, pending } = makeDeferredFsClient();
    const registry = makeRegistry();
    const wrapper = await mountPreview({ registry, client });

    // Première lecture lente, toujours en cours. L'éditeur s'ouvre puis se
    // referme : une seconde lecture démarre.
    registry.publish(PATH, '# vivant');
    await settle();
    registry.unpublish(PATH);
    await nextTick();

    // La seconde lecture échoue : l'alerte s'affiche.
    pending[1]!.reject(new Error('connexion perdue'));
    await settle();
    expect(wrapper.get('[data-test="markdown-preview-error"]').text()).toContain(
      'connexion perdue',
    );

    // La première lecture se résout TARDIVEMENT : elle ne doit ni effacer
    // l'alerte ni faire revivre son contenu périmé.
    pending[0]!.resolve('# disque v1\n');
    await settle();
    expect(wrapper.find('[data-test="markdown-preview-error"]').exists()).toBe(true);
    expect(body(wrapper)).not.toContain('v1');
  });
});

describe('MarkdownPreview — garde source (ide.sdd)', () => {
  it('garde : aucune couleur hexadécimale ni console.log dans MarkdownPreview.vue', () => {
    expect(SOURCE).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
    expect(SOURCE).not.toContain('console.log');
  });
});
describe('MarkdownPreview — listes', () => {
  // ide.sdd : le reset CSS de l'application retire les marqueurs de liste ; l'aperçu les rétablit.
  it('les listes à puces et numérotées gardent leur marqueur', () => {
    expect(SOURCE).toMatch(/:deep\(ul\)\s*\{[^}]*list-style: disc/);
    expect(SOURCE).toMatch(/:deep\(ol\)\s*\{[^}]*list-style: decimal/);
  });
});
