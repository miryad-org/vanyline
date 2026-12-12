import { mount } from '@vue/test-utils';
import { defineComponent, h } from 'vue';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { LG_MIN_WIDTH, MD_MIN_WIDTH, useViewportWidth } from './viewport';

// Scenario de viewport.sdd : largeur réactive — un composant qui lit
// `useViewportWidth()` suit la largeur de la fenêtre, puis l'écouteur `resize`
// est retiré au démontage. Extrait de l'ancienne spec des tableaux d'accueil et
// de projet (retirée en G7) ; `viewport.ts` est inchangé — test de non-régression.

/** Composant qui affiche la largeur lue via `useViewportWidth()`. */
const WidthReader = defineComponent({
  setup() {
    const width = useViewportWidth();
    return () => h('div', { 'data-test': 'width' }, String(width.value));
  },
});

function setViewportWidth(px: number): void {
  Object.defineProperty(window, 'innerWidth', { value: px, configurable: true, writable: true });
}

afterEach(() => {
  vi.restoreAllMocks();
  setViewportWidth(1024);
});

describe('viewport', () => {
  it('les seuils exposés sont 768 et 1024', () => {
    expect(MD_MIN_WIDTH).toBe(768);
    expect(LG_MIN_WIDTH).toBe(1024);
  });

  it('Scenario: largeur réactive — la valeur suit la fenêtre, puis l\'écouteur resize est retiré au démontage', async () => {
    setViewportWidth(1200);
    const wrapper = mount(WidthReader);
    expect(wrapper.get('[data-test="width"]').text()).toBe('1200');

    // Redimensionnement : la valeur suit.
    setViewportWidth(800);
    window.dispatchEvent(new Event('resize'));
    await wrapper.vm.$nextTick();
    expect(wrapper.get('[data-test="width"]').text()).toBe('800');

    // Démontage : l'écouteur est retiré, la valeur ne bouge plus.
    const elt = wrapper.get('[data-test="width"]').element;
    wrapper.unmount();
    setViewportWidth(400);
    window.dispatchEvent(new Event('resize'));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(elt.textContent).toBe('800');
  });

  it('Scenario: largeur réactive — removeEventListener est appelé au démontage', () => {
    const removeSpy = vi.spyOn(window, 'removeEventListener');
    setViewportWidth(1024);
    const wrapper = mount(WidthReader);
    wrapper.unmount();
    expect(
      removeSpy.mock.calls.some(([type]) => type === 'resize'),
      'l\'écouteur resize est retiré au démontage',
    ).toBe(true);
  });
});