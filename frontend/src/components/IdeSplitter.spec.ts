/**
 * Spec : `ide.sdd`, section « séparateurs (IdeSplitter) » et Scenario
 * `separateur_clavier_et_souris` (barre latérale à 260 px : deux flèches
 * droite → 292, demande de 900 → bornée à 480, double-clic → 260,
 * `aria-valuenow` la reflète).
 *
 * jsdom : la capture de pointeur n'est pas implémentée
 * (`setPointerCapture` absent, vérifié) — stubbée par les tests de glissement ;
 * les événements sont de vrais `PointerEvent`/`KeyboardEvent` dispatchés (jsdom
 * 30 implémente le constructeur `PointerEvent`).
 */
import { mount } from '@vue/test-utils';
import type { VueWrapper } from '@vue/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import IdeSplitter from './IdeSplitter.vue';

type SplitterWrapper = VueWrapper<InstanceType<typeof IdeSplitter>>;
type SplitterProps = InstanceType<typeof IdeSplitter>['$props'];

const mounted: SplitterWrapper[] = [];

function mountSplitter(overrides: Partial<SplitterProps> = {}): SplitterWrapper {
  const wrapper = mount(IdeSplitter, {
    props: {
      orientation: 'vertical',
      value: 260,
      min: 160,
      max: 480,
      defaultValue: 260,
      label: 'Barre latérale',
      ...overrides,
    },
  });
  mounted.push(wrapper);
  return wrapper;
}

afterEach(() => {
  while (mounted.length > 0) {
    const wrapper = mounted.pop();
    if (wrapper?.exists()) wrapper.unmount();
  }
  document.body.style.userSelect = '';
});

function separator(wrapper: SplitterWrapper): HTMLElement {
  const found = wrapper.find('[role="separator"]');
  expect(found.exists(), 'le séparateur doit être rendu avec role="separator"').toBe(true);
  return found.element as HTMLElement;
}

/** jsdom n'implémente pas la capture de pointeur : stub pour que
 *  `setPointerCapture` n'éclate pas (contrat : appelé au pointerdown). */
function stubPointerCapture(el: HTMLElement): void {
  el.setPointerCapture = vi.fn();
}

function firePointer(el: HTMLElement, type: string, init: PointerEventInit = {}): void {
  el.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, ...init }));
}

function fireKey(el: HTMLElement, key: string): void {
  el.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
}

function emittedValues(wrapper: SplitterWrapper): unknown[] {
  return (wrapper.emitted('update:value') ?? []).map((call) => call[0]);
}

/** Appuie sur une touche puis renvoie la valeur émise à la prop `value`,
 *  comme le ferait `IdeLayout` : le composant est sans état propre, une
 *  séquence de touches n'a de sens qu'avec cette boucle de contrôle (Scenario
 *  « la largeur passe à 292 »). */
async function pressKey(wrapper: SplitterWrapper, el: HTMLElement, key: string): Promise<void> {
  fireKey(el, key);
  const calls = wrapper.emitted('update:value');
  const last = calls?.at(-1)?.[0];
  if (typeof last === 'number') await wrapper.setProps({ value: last });
}

describe('IdeSplitter', () => {
  // Scenario separateur_clavier_et_souris : partie clavier.
  it('deux flèches droite depuis 260 px donnent 292 px (pas de 16 px)', async () => {
    const wrapper = mountSplitter();
    const el = separator(wrapper);
    await pressKey(wrapper, el, 'ArrowRight');
    await pressKey(wrapper, el, 'ArrowRight');
    expect(emittedValues(wrapper)).toEqual([276, 292]);
    expect(wrapper.find('[role="separator"]').attributes('aria-valuenow')).toBe('292');
  });

  it('glissement souris : pointerdown capture, move met à jour, up termine', () => {
    const wrapper = mountSplitter();
    const el = separator(wrapper);
    stubPointerCapture(el);
    firePointer(el, 'pointerdown', { button: 0, clientX: 260, pointerId: 1 });
    expect(el.setPointerCapture).toHaveBeenCalledTimes(1);
    firePointer(el, 'pointermove', { clientX: 276, pointerId: 1 });
    firePointer(el, 'pointermove', { clientX: 292, pointerId: 1 });
    firePointer(el, 'pointerup', { clientX: 292, pointerId: 1 });
    expect(emittedValues(wrapper)).toEqual([276, 292]);
    // Le glissement est terminé : plus aucun move ne met à jour.
    firePointer(el, 'pointermove', { clientX: 400, pointerId: 1 });
    expect(emittedValues(wrapper)).toEqual([276, 292]);
  });

  // Scenario separateur_clavier_et_souris : demande de 900 px, bornée à 480.
  it('demande de 900 px avec max 480 : bornée à 480', () => {
    const wrapper = mountSplitter();
    const el = separator(wrapper);
    stubPointerCapture(el);
    firePointer(el, 'pointerdown', { button: 0, clientX: 260, pointerId: 1 });
    firePointer(el, 'pointermove', { clientX: 900, pointerId: 1 });
    firePointer(el, 'pointerup', { clientX: 900, pointerId: 1 });
    expect(emittedValues(wrapper)).toEqual([480]);
  });

  it('Home vaut min, End vaut max', () => {
    const wrapper = mountSplitter();
    const el = separator(wrapper);
    fireKey(el, 'End');
    fireKey(el, 'Home');
    expect(emittedValues(wrapper)).toEqual([480, 160]);
  });

  it('sous le min : la valeur reste bornée (ne descend pas sous min)', () => {
    const wrapper = mountSplitter({ value: 160 });
    const el = separator(wrapper);
    fireKey(el, 'ArrowLeft');
    expect(emittedValues(wrapper)).toEqual([160]);
  });

  // Scenario separateur_clavier_et_souris : double-clic = taille par défaut.
  it('double-clic revient à la valeur par défaut', () => {
    const wrapper = mountSplitter({ value: 480 });
    const el = separator(wrapper);
    el.dispatchEvent(new MouseEvent('dblclick', { bubbles: true, cancelable: true }));
    expect(emittedValues(wrapper)).toEqual([260]);
  });

  it('aria-valuenow, valuemin, valuemax, label et orientation reflètent les props', async () => {
    const wrapper = mountSplitter();
    let sep = wrapper.find('[role="separator"]');
    expect(sep.attributes('aria-valuenow')).toBe('260');
    expect(sep.attributes('aria-valuemin')).toBe('160');
    expect(sep.attributes('aria-valuemax')).toBe('480');
    expect(sep.attributes('aria-label')).toBe('Barre latérale');
    // Un séparateur vertical VISUEL (ligne verticale entre deux colonnes)
    // annonce aria-orientation="vertical".
    expect(sep.attributes('aria-orientation')).toBe('vertical');
    expect(sep.attributes('tabindex')).toBe('0');
    await wrapper.setProps({ value: 300 });
    sep = wrapper.find('[role="separator"]');
    expect(sep.attributes('aria-valuenow')).toBe('300');
  });

  it('un séparateur horizontal annonce aria-orientation="horizontal"', () => {
    const wrapper = mountSplitter({
      orientation: 'horizontal',
      value: 240,
      min: 120,
      max: 500,
      defaultValue: 240,
      label: 'Panneau inférieur',
    });
    expect(wrapper.find('[role="separator"]').attributes('aria-orientation')).toBe('horizontal');
  });

  it('reverse : tirer vers la gauche agrandit la zone après le séparateur', () => {
    const wrapper = mountSplitter({ value: 340, reverse: true, label: 'Assistant' });
    const el = separator(wrapper);
    stubPointerCapture(el);
    firePointer(el, 'pointerdown', { button: 0, clientX: 340, pointerId: 1 });
    firePointer(el, 'pointermove', { clientX: 240, pointerId: 1 });
    firePointer(el, 'pointerup', { clientX: 240, pointerId: 1 });
    expect(emittedValues(wrapper)).toEqual([440]);
  });

  it('reverse : ArrowLeft agrandit, ArrowRight réduit', async () => {
    const wrapper = mountSplitter({ value: 340, reverse: true });
    const el = separator(wrapper);
    await pressKey(wrapper, el, 'ArrowLeft');
    await pressKey(wrapper, el, 'ArrowRight');
    expect(emittedValues(wrapper)).toEqual([356, 340]);
  });

  it('horizontal : ArrowDown agrandit, ArrowUp réduit', async () => {
    const wrapper = mountSplitter({
      orientation: 'horizontal',
      value: 240,
      min: 120,
      max: 500,
      defaultValue: 240,
      label: 'Panneau inférieur',
    });
    const el = separator(wrapper);
    await pressKey(wrapper, el, 'ArrowDown');
    await pressKey(wrapper, el, 'ArrowUp');
    expect(emittedValues(wrapper)).toEqual([256, 240]);
  });

  it('horizontal reverse : ArrowUp agrandit, ArrowDown réduit', async () => {
    const wrapper = mountSplitter({
      orientation: 'horizontal',
      value: 240,
      min: 120,
      max: 500,
      defaultValue: 240,
      reverse: true,
      label: 'Panneau inférieur',
    });
    const el = separator(wrapper);
    await pressKey(wrapper, el, 'ArrowUp');
    await pressKey(wrapper, el, 'ArrowDown');
    expect(emittedValues(wrapper)).toEqual([256, 240]);
  });

  it('pendant le glissement, le body porte user-select: none, retiré à la fin', () => {
    const wrapper = mountSplitter();
    const el = separator(wrapper);
    stubPointerCapture(el);
    firePointer(el, 'pointerdown', { button: 0, clientX: 260, pointerId: 1 });
    expect(document.body.style.userSelect).toBe('none');
    firePointer(el, 'pointerup', { clientX: 260, pointerId: 1 });
    expect(document.body.style.userSelect).toBe('');
  });

  it('pointercancel termine le glissement', () => {
    const wrapper = mountSplitter();
    const el = separator(wrapper);
    stubPointerCapture(el);
    firePointer(el, 'pointerdown', { button: 0, clientX: 260, pointerId: 1 });
    firePointer(el, 'pointermove', { clientX: 300, pointerId: 1 });
    firePointer(el, 'pointercancel', { pointerId: 1 });
    expect(emittedValues(wrapper)).toEqual([300]);
    firePointer(el, 'pointermove', { clientX: 400, pointerId: 1 });
    expect(emittedValues(wrapper)).toEqual([300]);
    expect(document.body.style.userSelect).toBe('');
  });

  it('démontage pendant un glissement : écouteurs retirés, aucun émission, user-select restauré', () => {
    const wrapper = mountSplitter();
    const el = separator(wrapper);
    stubPointerCapture(el);
    firePointer(el, 'pointerdown', { button: 0, clientX: 260, pointerId: 1 });
    wrapper.unmount();
    firePointer(el, 'pointermove', { clientX: 900, pointerId: 1 });
    expect(emittedValues(wrapper)).toEqual([]);
    expect(document.body.style.userSelect).toBe('');
  });

  it('clic droit : pas de démarrage de glissement', () => {
    const wrapper = mountSplitter();
    const el = separator(wrapper);
    stubPointerCapture(el);
    firePointer(el, 'pointerdown', { button: 2, clientX: 260, pointerId: 1 });
    firePointer(el, 'pointermove', { clientX: 400, pointerId: 1 });
    expect(emittedValues(wrapper)).toEqual([]);
  });
});