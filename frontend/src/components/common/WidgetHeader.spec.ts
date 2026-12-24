import { mount } from '@vue/test-utils';
import { describe, expect, it } from 'vitest';
import WidgetHeader from './WidgetHeader.vue';

// Scenario de WidgetHeader.sdd : « titre et ajout ». Le composant est monté seul (aucune
// dépendance) ; le bouton « + » est nommé par aria-label et title, et émet `add`.

describe('WidgetHeader', () => {
  it('Scenario: titre et ajout — h2, bouton « + » nommé, add émis ; sans addLabel aucun bouton', async () => {
    const wrapper = mount(WidgetHeader, {
      props: { title: 'Sandboxes', addLabel: 'Nouvelle sandbox' },
    });

    // Le titre est un h2.
    expect(wrapper.get('h2').text()).toBe('Sandboxes');

    // Le bouton « + » est nommé par aria-label et title.
    const btn = wrapper.get('button');
    expect(btn.text()).toBe('+');
    expect(btn.attributes('aria-label')).toBe('Nouvelle sandbox');
    expect(btn.attributes('title')).toBe('Nouvelle sandbox');

    // Le clic émet add.
    await btn.trigger('click');
    expect(wrapper.emitted('add')).toHaveLength(1);

    // Sans addLabel, aucun bouton.
    const sans = mount(WidgetHeader, { props: { title: 'Sandboxes' } });
    expect(sans.find('button').exists()).toBe(false);
  });

  it('désactivé : le title du bouton « + » devient disabledReason, le bouton est désactivé', () => {
    const wrapper = mount(WidgetHeader, {
      props: {
        title: 'Sandboxes',
        addLabel: 'Nouvelle sandbox',
        disabled: true,
        disabledReason: 'Bientôt disponible',
      },
    });

    const btn = wrapper.get('button');
    expect(btn.attributes('title')).toBe('Bientôt disponible');
    expect(btn.attributes('aria-label')).toBe('Nouvelle sandbox');
    expect(btn.attributes('disabled')).toBeDefined();
  });
});