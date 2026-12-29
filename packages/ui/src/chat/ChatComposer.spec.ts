import { afterEach, describe, expect, it, vi } from 'vitest';
import { mount, type VueWrapper } from '@vue/test-utils';
import { nextTick } from 'vue';
import ChatComposer from './ChatComposer.vue';
import { MAX_IMAGE_BYTES, type ImageAttachment } from './images';
import { createAttachments, type AttachmentsRegistry } from './attachments';

/** Interligne de repli du composant : `getComputedStyle` ne renvoie pas de
 *  `line-height` numérique sous jsdom, le composant retombe sur 20 px. Six
 *  lignes bornent donc la hauteur à 120 px dans les tests. */
const LINE_HEIGHT_FALLBACK_PX = 20;
const MAX_HEIGHT_PX = LINE_HEIGHT_FALLBACK_PX * 6;

const mounted: VueWrapper[] = [];

function mountComposer(
  props: {
    status?: 'ready' | 'submitted' | 'streaming' | 'error';
    disabled?: boolean;
    /** Registre de pièces jointes de la session (`attachments.sdd`). */
    attachments?: AttachmentsRegistry;
  } = {},
): VueWrapper {
  const wrapper = mount(ChatComposer, {
    props: { status: 'ready', ...props },
    attachTo: document.body,
  });
  mounted.push(wrapper);
  return wrapper;
}

afterEach(() => {
  while (mounted.length > 0) mounted.pop()!.unmount();
  document.body.innerHTML = '';
});

function input(wrapper: VueWrapper) {
  return wrapper.get('textarea');
}

function mockScrollHeight(wrapper: VueWrapper, value: number): void {
  Object.defineProperty(input(wrapper).element, 'scrollHeight', {
    configurable: true,
    value,
  });
}

/** Presse Entrée (ou une combinaison) sur la saisie et rend l'événement
 *  `keydown` reçu, pour vérifier `defaultPrevented`. */
function pressEnter(
  wrapper: VueWrapper,
  init: KeyboardEventInit = {},
): KeyboardEvent {
  const event = new KeyboardEvent('keydown', {
    key: 'Enter',
    bubbles: true,
    cancelable: true,
    ...init,
  });
  input(wrapper).element.dispatchEvent(event);
  return event;
}

// --- Contrat de rendu (Exposes `ChatComposer` + Handles « Saisie » de chat.sdd) ---

describe('ChatComposer — rendu', () => {
  it('un <form> avec une <textarea> : rows 1, aria-label « Message », placeholder « Écrire un message… »', () => {
    const wrapper = mountComposer();
    expect(wrapper.find('form').exists()).toBe(true);
    const textarea = input(wrapper);
    expect(textarea.attributes('rows')).toBe('1');
    expect(textarea.attributes('aria-label')).toBe('Message');
    expect(textarea.attributes('placeholder')).toBe('Écrire un message…');
  });

  it('status « ready » : bouton « Envoyer » (aria-label, icône SVG), désactivé tant que le texte est blanc', async () => {
    const wrapper = mountComposer();
    const send = wrapper.get('button[aria-label="Envoyer"]');
    expect(send.find('svg').exists()).toBe(true);
    expect(send.attributes('disabled')).toBeDefined();

    await input(wrapper).setValue('bonjour');
    expect(wrapper.get('button[aria-label="Envoyer"]').attributes('disabled')).toBeUndefined();

    await input(wrapper).setValue('   ');
    expect(wrapper.get('button[aria-label="Envoyer"]').attributes('disabled')).toBeDefined();
  });

  it('disabled : la saisie et les boutons sont désactivés', () => {
    const wrapper = mountComposer({ disabled: true });
    expect(input(wrapper).attributes('disabled')).toBeDefined();
    expect(wrapper.get('button[aria-label="Envoyer"]').attributes('disabled')).toBeDefined();
  });
});

// --- Scenario: entree_envoie_maj_entree_saute_la_ligne ---

describe('ChatComposer — Entrée / Maj+Entrée', () => {
  it('Maj+Entrée insère un retour à la ligne (n’intercepte pas), puis Entrée émet submit avec le texte et vide la saisie', async () => {
    const wrapper = mountComposer();
    await input(wrapper).setValue('ligne 1');

    const shiftEnter = pressEnter(wrapper, { shiftKey: true });
    expect(shiftEnter.defaultPrevented).toBe(false);
    expect(wrapper.emitted('submit')).toBeUndefined();

    await input(wrapper).setValue('ligne 1\nligne 2');
    const enter = pressEnter(wrapper);
    await nextTick();
    expect(enter.defaultPrevented).toBe(true);
    expect(wrapper.emitted('submit')).toEqual([['ligne 1\nligne 2', []]]);
    expect(input(wrapper).element.value).toBe('');
  });

  it('un texte blanc n’émet rien', async () => {
    const wrapper = mountComposer();
    await input(wrapper).setValue('   ');
    pressEnter(wrapper);
    expect(wrapper.emitted('submit')).toBeUndefined();
  });

  it('après l’envoi : la hauteur est remise à une ligne et le focus est gardé sur la saisie', async () => {
    const wrapper = mountComposer();
    const textarea = input(wrapper);
    mockScrollHeight(wrapper, 60);
    await textarea.trigger('input');
    expect(textarea.element.style.height).toBe('60px');

    await textarea.setValue('salut');
    textarea.element.focus();
    pressEnter(wrapper);
    await nextTick();

    expect(wrapper.emitted('submit')).toEqual([['salut', []]]);
    expect(textarea.element.value).toBe('');
    expect(textarea.element.style.height).toBe('');
    expect(document.activeElement).toBe(textarea.element);
  });
});

// --- Scenario: composition_ime ---

describe('ChatComposer — composition IME', () => {
  it('Entrée pendant une composition IME (isComposing) n’envoie rien', async () => {
    const wrapper = mountComposer();
    await input(wrapper).setValue('texte en composition');
    const enter = pressEnter(wrapper, { isComposing: true });
    expect(wrapper.emitted('submit')).toBeUndefined();
    expect(enter.defaultPrevented).toBe(false);
  });
});

// --- Scenario: arret_du_tour ---

describe('ChatComposer — tour en cours', () => {
  it('status « streaming » : le bouton est « Arrêter » (aria-label, icône SVG carré), le cliquer émet stop, Entrée n’envoie pas', async () => {
    const wrapper = mountComposer({ status: 'streaming' });
    const stop = wrapper.get('button[aria-label="Arrêter"]');
    expect(stop.find('svg').exists()).toBe(true);
    expect(wrapper.find('button[aria-label="Envoyer"]').exists()).toBe(false);

    await stop.trigger('click');
    expect(wrapper.emitted('stop')).toHaveLength(1);

    await input(wrapper).setValue('pendant le tour');
    pressEnter(wrapper);
    expect(wrapper.emitted('submit')).toBeUndefined();
    expect(input(wrapper).element.value).toBe('pendant le tour');
  });

  it('status « submitted » : même comportement — saisie utilisable, Entrée n’envoie pas, bouton « Arrêter »', async () => {
    const wrapper = mountComposer({ status: 'submitted' });
    expect(wrapper.find('button[aria-label="Arrêter"]').exists()).toBe(true);
    expect(wrapper.find('button[aria-label="Envoyer"]').exists()).toBe(false);

    await input(wrapper).setValue('encore une question');
    pressEnter(wrapper);
    expect(wrapper.emitted('submit')).toBeUndefined();
    expect(input(wrapper).element.value).toBe('encore une question');
  });

  it('status « error » : la saisie peut à nouveau envoyer (seuls submitted/streaming bloquent)', async () => {
    const wrapper = mountComposer({ status: 'error' });
    expect(wrapper.find('button[aria-label="Envoyer"]').exists()).toBe(true);
    await input(wrapper).setValue('réessayons');
    pressEnter(wrapper);
    expect(wrapper.emitted('submit')).toEqual([['réessayons', []]]);
  });
});

// --- Handles « Saisie » : la zone grandit de 1 à 6 lignes puis défile ---

describe('ChatComposer — croissance de la zone de saisie', () => {
  it('l’ajustement de hauteur suit le contenu, borné à 6 interlignes', async () => {
    const wrapper = mountComposer();
    const textarea = input(wrapper);

    mockScrollHeight(wrapper, 40);
    await textarea.trigger('input');
    expect(textarea.element.style.height).toBe('40px');

    mockScrollHeight(wrapper, 600);
    await textarea.trigger('input');
    expect(textarea.element.style.height).toBe(`${MAX_HEIGHT_PX}px`);
  });
});

// --- images.sdd : Scenarios `coller une image`, `image refusée`,
//     `image sans texte` (+ Must : vignette et « Retirer », collage de texte
//     inchangé, total borné, envoi suivi du vidage) ---

/** Octets d'un PNG factice : `readImage` ne valide que le type et la taille. */
const PNG_BYTES = new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10, 0, 1, 2, 3]);

/** Base64 attendu de `PNG_BYTES` (épinglé : pas de `Buffer` sous `vue-tsc`). */
const PNG_BASE64 = 'iVBORw0KGgoAAQID';

function imageFile(
  name: string,
  type: string,
  bytes: Uint8Array<ArrayBuffer> = PNG_BYTES,
): File {
  return new File([bytes], name, { type });
}

/** Laisse passer les macrotâches : `FileReader` (lecture base64 de
 *  `readImage`) rend son résultat en tâche distincte d'un microtask. */
async function settle(): Promise<void> {
  for (let round = 0; round < 3; round += 1) {
    await new Promise((resolve) => setTimeout(resolve, 0));
    await nextTick();
  }
}

/** Colle des fichiers sur la saisie : événement `paste` avec un
 *  `clipboardData` factice (jsdom ne construit pas ce champ). */
function pasteFiles(wrapper: VueWrapper, files: File[]): Event {
  const event = new Event('paste', { bubbles: true, cancelable: true });
  Object.defineProperty(event, 'clipboardData', { value: { files } });
  input(wrapper).element.dispatchEvent(event);
  return event;
}

/** Dépose des fichiers sur la zone de saisie (le formulaire). */
function dropFiles(wrapper: VueWrapper, files: File[]): void {
  const event = new Event('drop', { bubbles: true, cancelable: true });
  Object.defineProperty(event, 'dataTransfer', { value: { files } });
  wrapper.get('form').element.dispatchEvent(event);
}

function thumbnails(wrapper: VueWrapper) {
  return wrapper.findAll('.chat-composer__thumb');
}

describe('ChatComposer — Scenario `coller une image` (images.sdd)', () => {
  it('un PNG collé puis le message « regarde » envoyé : submit porte le texte et une image, la saisie est vide', async () => {
    const wrapper = mountComposer();
    pasteFiles(wrapper, [imageFile('capture.png', 'image/png')]);
    await settle();

    // Une vignette avec un bouton « Retirer » au nom accessible.
    expect(thumbnails(wrapper)).toHaveLength(1);
    const thumb = thumbnails(wrapper)[0]!;
    const img = thumb.get('img');
    expect(img.attributes('src')).toBe(`data:image/png;base64,${PNG_BASE64}`);
    expect(thumb.get('button').attributes('aria-label')).toBe('Retirer capture.png');

    await input(wrapper).setValue('regarde');
    pressEnter(wrapper);
    await nextTick();

    const emitted = wrapper.emitted('submit');
    expect(emitted).toHaveLength(1);
    const [text, images] = emitted![0] as [string, ImageAttachment[]];
    expect(text).toBe('regarde');
    expect(images).toHaveLength(1);
    expect(images[0]!.mediaType).toBe('image/png');
    expect(images[0]!.name).toBe('capture.png');
    expect(images[0]!.data).toBe(PNG_BASE64);
    expect(images[0]!.id).not.toBe('');

    // Après l'envoi, images et texte sont vidés.
    expect(input(wrapper).element.value).toBe('');
    expect(thumbnails(wrapper)).toHaveLength(0);
  });

  it('déposer un fichier sur la zone de saisie le joint aussi (vignette présente)', async () => {
    const wrapper = mountComposer();
    dropFiles(wrapper, [imageFile('photo.jpeg', 'image/jpeg')]);
    await settle();
    expect(thumbnails(wrapper)).toHaveLength(1);
  });

  it('coller du texte (pas de fichier) reste inchangé : ni vignette ni refus, l’événement n’est pas consommé', () => {
    const wrapper = mountComposer();
    const event = new Event('paste', { bubbles: true, cancelable: true });
    Object.defineProperty(event, 'clipboardData', { value: { files: [] } });
    input(wrapper).element.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(false);
    expect(thumbnails(wrapper)).toHaveLength(0);
    expect(wrapper.findAll('.chat-composer__rejection')).toHaveLength(0);
  });

  it('le bouton « Retirer » d’une vignette retire cette image sans toucher aux autres', async () => {
    const wrapper = mountComposer();
    pasteFiles(wrapper, [imageFile('a.png', 'image/png'), imageFile('b.png', 'image/png')]);
    // Les deux lectures `FileReader` rendent leurs pièces en macrotâches :
    // on attend la condition (deux vignettes), pas un nombre fixe de tours —
    // `settle()` était instable dès que la machine ralentissait.
    await vi.waitFor(() => {
      expect(thumbnails(wrapper)).toHaveLength(2);
    });

    await wrapper.get('button[aria-label="Retirer a.png"]').trigger('click');
    expect(thumbnails(wrapper)).toHaveLength(1);

    await input(wrapper).setValue('voie');
    pressEnter(wrapper);
    await nextTick();
    const [, images] = wrapper.emitted('submit')![0] as [string, ImageAttachment[]];
    expect(images.map((image) => image.name)).toEqual(['b.png']);
  });
});

// --- Scenario: coller texte et image ensemble (images.sdd) ---

/** Presse-papiers factice portant du texte ET des fichiers : le type
 *  `text/plain` est déclaré, comme dans un navigateur. */
function pasteTextAndFiles(wrapper: VueWrapper, files: File[]): Event {
  const event = new Event('paste', { bubbles: true, cancelable: true });
  Object.defineProperty(event, 'clipboardData', {
    value: {
      files,
      types: ['text/plain', 'files'],
      getData: (type: string) => (type === 'text/plain' ? 'texte copié' : ''),
    },
  });
  input(wrapper).element.dispatchEvent(event);
  return event;
}

describe('ChatComposer — Scenario `coller texte et image ensemble` (images.sdd)', () => {
  it('un presse-papiers portant du texte et une image : le collage du texte n’est pas empêché et l’image est jointe', async () => {
    const wrapper = mountComposer();
    const event = pasteTextAndFiles(wrapper, [imageFile('capture.png', 'image/png')]);

    // Le texte colle comme d'habitude : l'événement n'est pas consommé.
    expect(event.defaultPrevented).toBe(false);
    // L'image est jointe en plus.
    await vi.waitFor(() => {
      expect(thumbnails(wrapper)).toHaveLength(1);
    });
  });

  it('un fichier d’un autre type collé avec du texte est ignoré sans message', async () => {
    const wrapper = mountComposer();
    const event = pasteTextAndFiles(wrapper, [imageFile('rapport.pdf', 'application/pdf')]);

    expect(event.defaultPrevented).toBe(false);
    await settle();
    expect(thumbnails(wrapper)).toHaveLength(0);
    expect(wrapper.findAll('.chat-composer__rejection')).toHaveLength(0);
  });
});

// --- Must : dragover/drop ne consomment le glisser que s'il porte des fichiers ---

describe('ChatComposer — glisser-déposer sur la zone de saisie (images.sdd)', () => {
  it('dragover : prevented seulement quand le glisser porte des fichiers', () => {
    const wrapper = mountComposer();

    const withFiles = new Event('dragover', { bubbles: true, cancelable: true });
    Object.defineProperty(withFiles, 'dataTransfer', {
      value: { types: ['Files'], files: [] },
    });
    wrapper.get('form').element.dispatchEvent(withFiles);
    expect(withFiles.defaultPrevented).toBe(true);

    // Déposer du texte sélectionné reste le comportement du navigateur.
    const textOnly = new Event('dragover', { bubbles: true, cancelable: true });
    Object.defineProperty(textOnly, 'dataTransfer', {
      value: { types: ['text/plain'], files: [] },
    });
    wrapper.get('form').element.dispatchEvent(textOnly);
    expect(textOnly.defaultPrevented).toBe(false);
  });

  it('déposer du texte sélectionné reste le comportement du navigateur : ni preventDefault ni pièce jointe', () => {
    const wrapper = mountComposer();
    const event = new Event('drop', { bubbles: true, cancelable: true });
    Object.defineProperty(event, 'dataTransfer', {
      value: { types: ['text/plain'], files: [] },
    });
    wrapper.get('form').element.dispatchEvent(event);

    expect(event.defaultPrevented).toBe(false);
    expect(thumbnails(wrapper)).toHaveLength(0);
  });
});

describe('ChatComposer — Scenario `image refusée` (images.sdd)', () => {
  it('un GIF, puis un PNG de 5 Mio déposés : deux messages de refus, aucun ajout, texte intact', async () => {
    const wrapper = mountComposer();
    await input(wrapper).setValue('texte en cours');

    // Un seul dépôt portant les deux fichiers, dans l'ordre : la jonction
    // suivante efface les refus précédents (`le même fichier refusé deux
    // fois`), les deux refus viennent donc de la MÊME jonction.
    dropFiles(wrapper, [
      imageFile('anim.gif', 'image/gif'),
      imageFile('photo.png', 'image/png', new Uint8Array(5 * 1024 * 1024)),
    ]);
    await settle();

    const refusals = wrapper.findAll('.chat-composer__rejection');
    expect(refusals).toHaveLength(2);
    expect(refusals[0]!.text()).toContain('anim.gif');
    expect(refusals[1]!.text()).toContain('photo.png');
    expect(thumbnails(wrapper)).toHaveLength(0);
    expect(input(wrapper).element.value).toBe('texte en cours');
  });

  it('une image qui ferait dépasser le total de 23 Mio est refusée, les précédentes restent', async () => {
    const wrapper = mountComposer();
    // Six images à la borne haute : 5 × 4 Mio = 20 Mio jointes, la 6e ferait
    // 24 Mio > 23 Mio — refusée, les cinq autres restent.
    const full = new Uint8Array(MAX_IMAGE_BYTES);
    for (let index = 0; index < 6; index += 1) {
      pasteFiles(wrapper, [imageFile(`grosse-${index}.png`, 'image/png', full)]);
      await settle();
    }

    expect(thumbnails(wrapper)).toHaveLength(5);
    const refusals = wrapper.findAll('.chat-composer__rejection');
    expect(refusals).toHaveLength(1);
    expect(refusals[0]!.text()).toContain('grosse-5.png');
  });
});

// --- Scenario: le même fichier refusé deux fois (images.sdd) ---

describe('ChatComposer — Scenario `le même fichier refusé deux fois` (images.sdd)', () => {
  it('un premier dépôt de `anim.gif` refusé, puis `anim.gif` et `ok.png` déposés : une vignette et un message de refus pour `anim.gif` ; un troisième dépôt d’un autre fichier refusé ne laisse que son message', async () => {
    const wrapper = mountComposer();

    // Premier dépôt : `anim.gif` est refusé.
    dropFiles(wrapper, [imageFile('anim.gif', 'image/gif')]);
    await vi.waitFor(() => {
      expect(wrapper.findAll('.chat-composer__rejection')).toHaveLength(1);
    });

    // Deuxième dépôt : `anim.gif` (refusé à nouveau, même texte) et `ok.png`
    // (joint) — le refus NOUVEAU de `anim.gif` ne doit pas être effacé avec
    // l'ancien.
    dropFiles(wrapper, [
      imageFile('anim.gif', 'image/gif'),
      imageFile('ok.png', 'image/png'),
    ]);
    await vi.waitFor(() => {
      expect(thumbnails(wrapper)).toHaveLength(1);
    });
    const refusals = wrapper.findAll('.chat-composer__rejection');
    expect(refusals).toHaveLength(1);
    expect(refusals[0]!.text()).toContain('anim.gif');
    expect(thumbnails(wrapper)[0]!.get('button').attributes('aria-label')).toBe(
      'Retirer ok.png',
    );

    // Troisième dépôt : un autre fichier refusé ne laisse que son message.
    // L'attente porte sur le CONTENU (`grain.gif`) : un test sur le seul
    // nombre passerait sur le DOM périmé du message `anim.gif` précédent,
    // avant que Vue ne le retire.
    dropFiles(wrapper, [imageFile('grain.gif', 'image/gif')]);
    await vi.waitFor(() => {
      const messages = wrapper.findAll('.chat-composer__rejection');
      expect(messages).toHaveLength(1);
      expect(messages[0]!.text()).toContain('grain.gif');
    });
    const last = wrapper.get('.chat-composer__rejection');
    expect(last.text()).toContain('grain.gif');
  });
});

describe('ChatComposer — Scenario `image sans texte` (images.sdd)', () => {
  it('une image jointe et aucun texte : l’envoi est désactivé avec l’explication', async () => {
    const wrapper = mountComposer();
    pasteFiles(wrapper, [imageFile('capture.png', 'image/png')]);
    await settle();

    expect(wrapper.get('button[aria-label="Envoyer"]').attributes('disabled')).toBeDefined();
    const hint = wrapper.get('.chat-composer__hint');
    expect(hint.text()).toContain('texte');

    // Avec du texte, l'envoi redevient possible et l'explication disparaît.
    await input(wrapper).setValue('regarde');
    expect(wrapper.get('button[aria-label="Envoyer"]').attributes('disabled')).toBeUndefined();
    expect(wrapper.find('.chat-composer__hint').exists()).toBe(false);
  });
});

// --- Must : refus effacés à l'envoi et à la jonction suivante, envoi désactivé
//     pendant la lecture, total vérifié après la lecture (images.sdd) ---

describe('ChatComposer — refus, lecture et total (images.sdd)', () => {
  it('les messages de refus disparaissent à l’envoi', async () => {
    const wrapper = mountComposer();
    dropFiles(wrapper, [imageFile('anim.gif', 'image/gif')]);
    await settle();
    expect(wrapper.findAll('.chat-composer__rejection')).toHaveLength(1);

    await input(wrapper).setValue('salut');
    pressEnter(wrapper);
    await nextTick();

    expect(wrapper.emitted('submit')).toHaveLength(1);
    expect(wrapper.findAll('.chat-composer__rejection')).toHaveLength(0);
  });

  it('les messages de refus disparaissent à la jonction suivante', async () => {
    const wrapper = mountComposer();
    dropFiles(wrapper, [imageFile('anim.gif', 'image/gif')]);
    await settle();
    expect(wrapper.findAll('.chat-composer__rejection')).toHaveLength(1);

    dropFiles(wrapper, [imageFile('capture.png', 'image/png')]);
    await vi.waitFor(() => {
      expect(thumbnails(wrapper)).toHaveLength(1);
    });
    expect(wrapper.findAll('.chat-composer__rejection')).toHaveLength(0);
  });

  it('tant qu’une image est en cours de lecture, l’envoi est désactivé', async () => {
    const wrapper = mountComposer();
    await input(wrapper).setValue('regarde');
    expect(wrapper.get('button[aria-label="Envoyer"]').attributes('disabled')).toBeUndefined();

    pasteFiles(wrapper, [imageFile('capture.png', 'image/png')]);
    // Lecture en cours : `FileReader` rend son résultat en macrotâche, après
    // le `nextTick` — le bouton est désactivé et Entrée n'envoie rien.
    await nextTick();
    expect(wrapper.get('button[aria-label="Envoyer"]').attributes('disabled')).toBeDefined();
    pressEnter(wrapper);
    expect(wrapper.emitted('submit')).toBeUndefined();

    // Lecture terminée : l'envoi redevient possible.
    await settle();
    expect(wrapper.get('button[aria-label="Envoyer"]').attributes('disabled')).toBeUndefined();
  });

  it('le total est vérifié après la lecture : deux jonctions rapprochées ne le dépassent pas', async () => {
    const wrapper = mountComposer();
    const full = new Uint8Array(MAX_IMAGE_BYTES);
    // Six jonctions rapprochées, sans attendre la lecture des unes : six ×
    // 4 Mio = 24 Mio > 23 Mio — la sixième doit être refusée.
    for (let index = 0; index < 6; index += 1) {
      pasteFiles(wrapper, [imageFile(`grosse-${index}.png`, 'image/png', full)]);
    }

    await vi.waitFor(() => {
      expect(thumbnails(wrapper)).toHaveLength(5);
    });
    const refusals = wrapper.findAll('.chat-composer__rejection');
    expect(refusals).toHaveLength(1);
    expect(refusals[0]!.text()).toContain('grosse-5.png');
  });
});

// --- Pièces jointes (`attachments.sdd`, tâche `pièces jointes` de
//     `chat.sdd`) : la liste des pièces en attente, le retrait, et l'envoi
//     permis sans texte mais avec pièce.

describe('ChatComposer — pièces jointes en attente (attachments.sdd)', () => {
  /** Pièce d'exemple du test : sélection éditeur avec origine. */
  function samplePiece(): { kind: string; label: string; source: string; text: string } {
    return {
      kind: 'sélection',
      label: 'Sélection éditeur',
      source: 'src/foo.ts:10-20',
      text: 'const a = 1;',
    };
  }

  it('les pièces en attente sont listées avec un bouton « Retirer » au nom accessible ; le cliquer les retire du registre', async () => {
    const registry = createAttachments();
    registry.attach(samplePiece());
    const wrapper = mountComposer({ attachments: registry });

    const pieces = wrapper.findAll('.chat-composer__piece');
    expect(pieces).toHaveLength(1);
    expect(pieces[0]!.text()).toContain('Sélection éditeur');

    const remove = pieces[0]!.get('button');
    expect(remove.text()).toBe('Retirer');
    expect(remove.attributes('aria-label')).toBe('Retirer Sélection éditeur');

    await remove.trigger('click');
    expect(registry.pending.value).toHaveLength(0);
    expect(wrapper.findAll('.chat-composer__piece')).toHaveLength(0);
  });

  it('un envoi sans texte mais avec pièce est permis : le bouton est actif, Entrée émet submit avec le texte vide', async () => {
    const registry = createAttachments();
    registry.attach({ kind: 'spec', label: 'Bloc de spec', text: 'x' });
    const wrapper = mountComposer({ attachments: registry });

    expect(wrapper.get('button[aria-label="Envoyer"]').attributes('disabled')).toBeUndefined();
    pressEnter(wrapper);
    await nextTick();
    expect(wrapper.emitted('submit')).toEqual([['', []]]);
  });

  it('avec des images et une pièce mais sans texte, l\'envoi reste désactivé (images.sdd : le texte reste obligatoire)', async () => {
    const registry = createAttachments();
    registry.attach({ kind: 'k', label: 'l', text: 't' });
    const wrapper = mountComposer({ attachments: registry });

    pasteFiles(wrapper, [imageFile('capture.png', 'image/png')]);
    await settle();

    expect(wrapper.get('button[aria-label="Envoyer"]').attributes('disabled')).toBeDefined();
    pressEnter(wrapper);
    expect(wrapper.emitted('submit')).toBeUndefined();
  });
});