import { afterEach, describe, expect, it } from 'vitest';
import { mount, type VueWrapper } from '@vue/test-utils';
import { nextTick } from 'vue';
import ChatComposer from './ChatComposer.vue';

/** Interligne de repli du composant : `getComputedStyle` ne renvoie pas de
 *  `line-height` numérique sous jsdom, le composant retombe sur 20 px. Six
 *  lignes bornent donc la hauteur à 120 px dans les tests. */
const LINE_HEIGHT_FALLBACK_PX = 20;
const MAX_HEIGHT_PX = LINE_HEIGHT_FALLBACK_PX * 6;

const mounted: VueWrapper[] = [];

function mountComposer(
  props: { status?: 'ready' | 'submitted' | 'streaming' | 'error'; disabled?: boolean } = {},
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
    expect(wrapper.emitted('submit')).toEqual([['ligne 1\nligne 2']]);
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

    expect(wrapper.emitted('submit')).toEqual([['salut']]);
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
    expect(wrapper.emitted('submit')).toEqual([['réessayons']]);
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