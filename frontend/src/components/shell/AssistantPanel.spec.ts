// Contrat : ./shell.sdd (Scenario panneau_ferme_ne_rend_rien, panneau_ouvert_et_fermeture,
// panneau_redimensionnable, panneau_plein_largeur, commandes de fenêtre de l'assistant,
// emplacement d'en-tête de l'assistant).
/// <reference types="node" />
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { mount } from '@vue/test-utils';
import { defineComponent, h, inject, isRef, nextTick, Teleport } from 'vue';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { chatHeaderTarget } from '@vanyline/ui';
import AssistantPanel from './AssistantPanel.vue';

/** Source du composant (garde CSS : même boîte pour les deux boutons de l'en-tête). */
const PANEL_SOURCE = readFileSync(
  join(dirname(fileURLToPath(import.meta.url)), 'AssistantPanel.vue'),
  'utf8',
);

/** Largeur par défaut de jsdom ; les tests de redimensionnement s'y règlent. */
const JSDOM_WIDTH = 1024;

/** Simule un redimensionnement de la fenêtre (jsdom ne le fait pas de lui-même). */
function setViewport(width: number): void {
  Object.defineProperty(window, 'innerWidth', { configurable: true, writable: true, value: width });
  window.dispatchEvent(new Event('resize'));
}

/** Tire la poignée de `fromX` à `toX` : pointerdown sur la poignée, move/up sur
 *  window (la capture du pointeur, si le navigateur l'implémente, rétrooute les
 *  événements sur la poignée qui remonment quand même jusqu'à window). */
async function dragHandle(handle: Element, fromX: number, toX: number): Promise<void> {
  handle.dispatchEvent(
    new PointerEvent('pointerdown', { bubbles: true, cancelable: true, button: 0, pointerId: 1, clientX: fromX }),
  );
  await nextTick();
  window.dispatchEvent(new PointerEvent('pointermove', { bubbles: true, clientX: toX }));
  await nextTick();
  window.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, pointerId: 1 }));
  await nextTick();
}

function mountPanel(): ReturnType<typeof mount> {
  return mount(AssistantPanel, {
    props: { open: true, title: 'Assistant' },
    slots: { default: '<p>contenu du chat</p>' },
  });
}

afterEach(() => {
  localStorage.clear();
  setViewport(JSDOM_WIDTH);
});

describe('AssistantPanel — panneau_ferme_ne_rend_rien', () => {
  it('ne rend aucun complementary quand open=false', () => {
    const wrapper = mount(AssistantPanel, {
      props: { open: false, title: 'Assistant' },
      slots: { default: '<p>contenu</p>' },
    });
    expect(wrapper.find('[role="complementary"]').exists()).toBe(false);
    expect(wrapper.text()).not.toContain('contenu');
  });
});

describe('AssistantPanel — panneau_ouvert_et_fermeture', () => {
  it('rend un complementary nommé « Assistant » contenant le slot, puis émet close', async () => {
    const wrapper = mount(AssistantPanel, {
      props: { open: true, title: 'Assistant' },
      slots: { default: '<p>contenu du chat</p>' },
    });
    const aside = wrapper.get('[role="complementary"]');
    expect(aside.attributes('aria-label')).toBe('Assistant');
    expect(aside.text()).toContain('contenu du chat');

    await wrapper.get('button[aria-label="Fermer"]').trigger('click');
    expect(wrapper.emitted('close')).toHaveLength(1);
  });
});

describe('AssistantPanel — panneau_redimensionnable', () => {
  it("ouvert à md : largeur par défaut 340 px, poignée separator focusable et réglable", () => {
    const wrapper = mountPanel();
    const handle = wrapper.get('[role="separator"]');
    expect(handle.attributes('aria-orientation')).toBe('vertical');
    expect(handle.attributes('tabindex')).toBe('0');
    expect(handle.attributes('aria-valuenow')).toBe('340');
    // La largeur effective est pilotée par l'état (inline), la valeur CSS n'est qu'un repli.
    expect(wrapper.get('[role="complementary"]').attributes('style') ?? '').toContain('340px');
  });

  it('les flèches ajustent par pas de 16 px (gauche = plus large, panneau à droite)', async () => {
    const wrapper = mountPanel();
    const handle = wrapper.get('[role="separator"]');
    await handle.trigger('keydown', { key: 'ArrowLeft' });
    expect(handle.attributes('aria-valuenow')).toBe('356');
    await handle.trigger('keydown', { key: 'ArrowRight' });
    expect(handle.attributes('aria-valuenow')).toBe('340');
    await handle.trigger('keydown', { key: 'ArrowLeft' });
    await handle.trigger('keydown', { key: 'ArrowLeft' });
    expect(handle.attributes('aria-valuenow')).toBe('372');
  });

  it("le glissement borne la largeur : une demande hors bornes (100 px, 90 % de la fenêtre) reste entre 280 px et 60 %", async () => {
    const wrapper = mountPanel();
    const handle = wrapper.get('[role="separator"]');
    // Fenêtre de 1024 px : 60 % = 614 px.
    // Demande de 100 px : pointerdown à 800 (largeur 340), move à 1040 → 340 - 240 = 100 → borné à 280.
    await dragHandle(handle.element, 800, 1040);
    expect(handle.attributes('aria-valuenow')).toBe('280');
    // Demande de ~90 % : move de 1040 à 218 → élargit → borné à 614.
    await dragHandle(handle.element, 1040, 218);
    expect(handle.attributes('aria-valuenow')).toBe('614');
  });

  it('la largeur est mémorisée : rechargé, le panneau la reprend', async () => {
    const wrapper = mountPanel();
    await wrapper.get('[role="separator"]').trigger('keydown', { key: 'ArrowLeft' });
    expect(localStorage.getItem('vanyline.assistant.width')).toBe('356');
    wrapper.unmount();

    const reloaded = mountPanel();
    expect(reloaded.get('[role="separator"]').attributes('aria-valuenow')).toBe('356');
    expect(reloaded.get('[role="complementary"]').attributes('style') ?? '').toContain('356px');
  });

  it('valeurs mémorisées illisibles ou hors bornes ignorées : retour au défaut 340 px', () => {
    for (const stored of ['beurk', '100', '99999', '']) {
      localStorage.setItem('vanyline.assistant.width', stored);
      const wrapper = mountPanel();
      expect(wrapper.get('[role="separator"]').attributes('aria-valuenow'), `stocké : ${stored}`).toBe('340');
      wrapper.unmount();
    }
  });

  it('stockage refusé à la lecture et à l\'écriture : jamais d\'erreur', async () => {
    const get = vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new DOMException('refusé');
    });
    const set = vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new DOMException('refusé');
    });
    const wrapper = mountPanel();
    expect(wrapper.get('[role="separator"]').attributes('aria-valuenow')).toBe('340');
    await wrapper.get('[role="separator"]').trigger('keydown', { key: 'ArrowLeft' });
    expect(wrapper.get('[role="separator"]').attributes('aria-valuenow')).toBe('356');
    get.mockRestore();
    set.mockRestore();
  });

  it('sous md : ni poignée ni bouton, et de retour à md ils réapparaissent', async () => {
    setViewport(360);
    const wrapper = mountPanel();
    expect(wrapper.find('[role="separator"]').exists()).toBe(false);
    expect(wrapper.find('.assistant-panel-full').exists()).toBe(false);

    setViewport(1280);
    await wrapper.vm.$nextTick();
    expect(wrapper.find('[role="separator"]').exists()).toBe(true);
    expect(wrapper.get('.assistant-panel-full').attributes('aria-label')).toBe('Plein largeur');
  });
});

describe('AssistantPanel — panneau_plein_largeur', () => {
  it('« Plein largeur » fait occuper toute la région de contenu, puis « Largeur réduite » revient', async () => {
    const wrapper = mountPanel();
    const button = wrapper.get('.assistant-panel-full');
    expect(button.attributes('aria-label')).toBe('Plein largeur');
    expect(button.attributes('aria-pressed')).toBe('false');

    await button.trigger('click');
    expect(button.attributes('aria-label')).toBe('Largeur réduite');
    expect(button.attributes('aria-pressed')).toBe('true');
    const aside = wrapper.get('[role="complementary"]');
    expect(aside.classes()).toContain('assistant-panel--full');
    // En plein largeur, plus de largeur inline pilotée ni de poignée.
    expect(aside.attributes('style') ?? '').not.toContain('width');
    expect(wrapper.find('[role="separator"]').exists()).toBe(false);
    expect(localStorage.getItem('vanyline.assistant.full')).toBe('true');

    await button.trigger('click');
    expect(button.attributes('aria-label')).toBe('Plein largeur');
    expect(button.attributes('aria-pressed')).toBe('false');
    expect(localStorage.getItem('vanyline.assistant.full')).toBe('false');
    expect(wrapper.get('[role="complementary"]').attributes('style') ?? '').toContain('340px');
  });

  it('le contenu de l\'écran reste monté (masqué par CSS, cf. garde shell.guard.spec.ts)', async () => {
    const host = document.createElement('div');
    const sibling = document.createElement('div');
    sibling.textContent = 'contenu de l\'écran';
    host.appendChild(sibling);
    document.body.appendChild(host);
    const wrapper = mount(AssistantPanel, {
      props: { open: true, title: 'Assistant' },
      attachTo: host,
      slots: { default: '<p>contenu du chat</p>' },
    });

    await wrapper.get('.assistant-panel-full').trigger('click');
    expect(sibling.isConnected).toBe(true);
    expect(host.textContent).toContain('contenu de l\'écran');

    wrapper.unmount();
    host.remove();
  });

  it('l\'état plein est mémorisé : rechargé, le panneau reste plein', async () => {
    const wrapper = mountPanel();
    await wrapper.get('.assistant-panel-full').trigger('click');
    wrapper.unmount();

    const reloaded = mountPanel();
    expect(reloaded.get('[role="complementary"]').classes()).toContain('assistant-panel--full');
    expect(reloaded.get('.assistant-panel-full').attributes('aria-pressed')).toBe('true');
  });

  it('valeur d\'état plein illisible ignorée : largeur normale', () => {
    localStorage.setItem('vanyline.assistant.full', 'peut-etre');
    const wrapper = mountPanel();
    expect(wrapper.get('.assistant-panel-full').attributes('aria-pressed')).toBe('false');
  });

  it('revenir de plein largeur retrouve la largeur réglée avant le plein', async () => {
    const wrapper = mountPanel();
    await wrapper.get('[role="separator"]').trigger('keydown', { key: 'ArrowLeft' }); // 356 px
    await wrapper.get('.assistant-panel-full').trigger('click');
    await wrapper.get('.assistant-panel-full').trigger('click');
    expect(wrapper.get('[role="separator"]').attributes('aria-valuenow')).toBe('356');
    expect(wrapper.get('[role="complementary"]').attributes('style') ?? '').toContain('356px');
  });
});

describe("AssistantPanel — commandes de fenêtre de l'assistant", () => {
  it("le bouton d'agrandissement est une ICÔNE sans texte, nommée « Plein largeur » par aria-label et title", () => {
    const wrapper = mountPanel();
    const button = wrapper.get('.assistant-panel-full');
    expect(button.find('svg').exists(), 'icône SVG (style AppNav)').toBe(true);
    expect(button.text(), 'aucun texte visible').toBe('');
    expect(button.attributes('aria-label')).toBe('Plein largeur');
    expect(button.attributes('title')).toBe('Plein largeur');
    expect(button.attributes('aria-pressed')).toBe('false');
  });

  it("en pleine largeur : icône « restaurer » distincte et nom « Largeur réduite »", async () => {
    const wrapper = mountPanel();
    const button = wrapper.get('.assistant-panel-full');
    const iconReduite = button.get('svg').attributes('data-icon');
    await button.trigger('click');
    expect(button.get('svg').attributes('data-icon'), 'icône « restaurer » distincte').not.toBe(iconReduite);
    expect(button.attributes('aria-label')).toBe('Largeur réduite');
    expect(button.attributes('title')).toBe('Largeur réduite');
    expect(button.attributes('aria-pressed')).toBe('true');
  });

  it("collé à la croix de fermeture : les deux boutons forment le groupe à droite de l'en-tête", () => {
    const wrapper = mountPanel();
    const head = wrapper.get('.assistant-panel-head');
    const children = Array.from(head.element.children);
    expect(children, 'titre à gauche, groupe d\'actions à droite').toHaveLength(2);
    expect(children[0]?.querySelector('.assistant-panel-title'), 'le titre ouvre l\'en-tête').not.toBeNull();
    const actions = children[1];
    expect(actions?.querySelector('.assistant-panel-full'), 'agrandissement dans le groupe').not.toBeNull();
    expect(actions?.querySelector('[aria-label="Fermer"]'), 'croix de fermeture dans le groupe, collée').not.toBeNull();
  });

  // Garde source : le titre à gauche, le groupe d'actions calé à droite (en-tête en
  // `space-between`), pour que l'agrandissement reste collé à la croix.
  it("garde source — l'en-tête pose le titre à gauche et le groupe d'actions à droite", () => {
    expect(PANEL_SOURCE).toMatch(/\.assistant-panel-head\s*\{[^}]*justify-content\s*:\s*space-between/);
    expect(PANEL_SOURCE).toMatch(/\.assistant-panel-head-actions\s*\{/);
  });
});

describe("AssistantPanel — emplacement d'en-tête de l'assistant", () => {
  // Scenario: emplacement d'en-tête de l'assistant (shell.sdd, 0.1.1) — un
  // AssistantPanel ouvert dont le slot contient un chat fournit sous la clé
  // `chatHeaderTarget` de `@vanyline/ui` un élément situé juste après son
  // titre ; l'indicateur du chat y apparaît (le `ChatSession` le téléporte
  // dans cet emplacement — son propre test le vérifie côté `@vanyline/ui`).
  it('fournit sous chatHeaderTarget un élément juste après le titre, où le chat dépose son indicateur', async () => {
    // Un chat simulé : il injecte la clé et y téléporte son indicateur, en
    // résolvant une ref (fournie par le panneau) ou un élément.
    let injected: unknown = null;
    const ChatProbe = defineComponent({
      name: 'ChatProbe',
      setup() {
        injected = inject(chatHeaderTarget, null);
        return () => {
          const value = injected;
          const target = isRef(value) ? value.value : value;
          return h(
            Teleport,
            { to: target ?? undefined, disabled: target === null || target === undefined },
            [h('span', { class: 'chat-stats-probe' }, 'indicateur')],
          );
        };
      },
    });

    const wrapper = mount(AssistantPanel, {
      props: { open: true, title: 'Assistant' },
      slots: { default: h(ChatProbe) },
    });
    await nextTick();

    const title = wrapper.get('.assistant-panel-title');
    const slot = title.element.nextElementSibling;
    // Un élément situé juste après le titre…
    expect(slot, 'l\'emplacement suit le titre').not.toBeNull();
    // …fourni sous la clé `chatHeaderTarget` de `@vanyline/ui` (la ref
    // injectée le résout).
    const value = injected;
    const resolved = isRef(value) ? value.value : value;
    expect(resolved, 'la clé reçoit l\'emplacement').toBe(slot);
    // L'indicateur du chat y apparaît.
    expect((slot as HTMLElement).querySelector('.chat-stats-probe')).not.toBeNull();
  });
});

describe('AssistantPanel — fermer_en_plein_largeur', () => {
  beforeEach(() => localStorage.clear());

  it('masqué, le panneau n’est plus plein largeur et le contenu reste visible ; ré-affiché, il le redevient', async () => {
    localStorage.setItem('vanyline.assistant.full', 'true');
    const wrapper = mount(AssistantPanel, {
      props: { open: true, shown: true, title: 'Assistant' },
      slots: { default: '<p>chat</p>' },
    });
    const aside = () => wrapper.get('aside');
    expect(aside().classes()).toContain('assistant-panel--full');

    await wrapper.setProps({ shown: false });
    expect(aside().classes()).not.toContain('assistant-panel--full');
    expect(aside().attributes('style')).toContain('display: none');
    expect(wrapper.text()).toContain('chat');

    await wrapper.setProps({ shown: true });
    expect(aside().classes()).toContain('assistant-panel--full');
    expect(localStorage.getItem('vanyline.assistant.full')).toBe('true');
    wrapper.unmount();
  });
});
