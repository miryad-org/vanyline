import { describe, expect, it } from 'vitest';
import { mount } from '@vue/test-utils';
import ChatNotice from './ChatNotice.vue';

describe('ChatNotice', () => {
  // Scenario: activite_repliee_puis_depliee (rendu des notices) et Exposes
  // `ChatNotice` de `chatRender.sdd` : ligne d'avertissement `--warn`
  // (icône SVG), `role="status"` ; `--err` pour une notice d'échec.
  it('par défaut : ligne d\'avertissement avec icône SVG, role="status", couleur --warn', () => {
    const wrapper = mount(ChatNotice, { props: { text: 'Outil indisponible pour le moment' } });
    expect(wrapper.get('[role="status"]').text()).toContain('Outil indisponible pour le moment');
    expect(wrapper.find('svg').exists()).toBe(true);
    expect(wrapper.get('[role="status"]').classes()).toContain('chat-notice--warn');
  });

  it('kind "err" : couleur --err', () => {
    const wrapper = mount(ChatNotice, { props: { text: 'Échec du script', kind: 'err' } });
    const status = wrapper.get('[role="status"]');
    expect(status.text()).toContain('Échec du script');
    expect(status.classes()).toContain('chat-notice--err');
    expect(status.classes()).not.toContain('chat-notice--warn');
  });
});