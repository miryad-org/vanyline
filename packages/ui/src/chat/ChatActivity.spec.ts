import { describe, expect, it } from 'vitest';
import { mount } from '@vue/test-utils';
import ChatActivity from './ChatActivity.vue';
import type { ActivityStep } from './chatParts';

/** Deux pas : un réussi (120 ms), un en échec (35 ms) — Scenario
 *  `activite_repliee_puis_depliee` (`chatRender.sdd`) : un bloc d'activité de
 *  deux pas. */
const STEPS: ActivityStep[] = [
  {
    label: 'skill',
    detail: 'G_vanyline_home',
    durationMs: 120,
    failed: false,
    body: '{"ok":true}',
  },
  {
    label: 'rhai_pad',
    detail: '',
    durationMs: 35,
    failed: true,
    body: 'erreur : pad introuvable',
  },
];

function mountActivity(steps: ActivityStep[] = STEPS) {
  return mount(ChatActivity, { props: { steps } });
}

describe('ChatActivity', () => {
  // Scenario: activite_repliee_puis_depliee
  it('replié : seul le résumé (summarizeActivity + pastille « ⚠ échec ») ; déplié : une ligne par pas', async () => {
    const wrapper = mountActivity();
    const details = wrapper.get('details');

    // Replié : le bloc ne porte pas `open`, le résumé est visible, les lignes
    // de pas et tout corps de pas sont hors du DOM.
    expect(details.attributes('open')).toBeUndefined();
    const summary = details.get('summary');
    expect(summary.text()).toContain('2 étapes · 155 ms');
    expect(summary.text()).toContain('⚠ échec');
    expect(details.find('pre').exists()).toBe(false);
    expect(details.find('.chat-activity__label').exists()).toBe(false);
    expect(wrapper.text()).not.toContain('erreur : pad introuvable');
    expect(wrapper.text()).not.toContain('{"ok":true}');

    // Dépli : une ligne par pas (libellé, détail, durée, marque d'échec).
    await summary.trigger('click');
    expect(details.attributes('open')).toBeDefined();
    const rows = details.findAll('.chat-activity__step');
    expect(rows).toHaveLength(2);
    expect(rows[0].get('.chat-activity__label').text()).toBe('skill');
    expect(rows[0].get('.chat-activity__detail').text()).toBe('G_vanyline_home');
    expect(rows[0].get('.chat-activity__duration').text()).toBe('120 ms');
    expect(rows[1].get('.chat-activity__label').text()).toBe('rhai_pad');
    expect(rows[1].find('.chat-activity__detail').exists()).toBe(false);
    expect(rows[1].get('.chat-activity__duration').text()).toBe('35 ms');
    expect(rows[1].get('.chat-activity__step-fail').text()).toBe('⚠');
    expect(rows[0].find('.chat-activity__step-fail').exists()).toBe(false);

    // Le corps d'un pas n'est dans le DOM qu'une fois ce pas déplié.
    expect(details.find('pre').exists()).toBe(false);
    await rows[1].get('.chat-activity__toggle').trigger('click');
    const pre = details.get('pre');
    expect(pre.text()).toBe('erreur : pad introuvable');
    // Le corps de l'AUTRE pas reste hors du DOM.
    expect(wrapper.text()).not.toContain('{"ok":true}');

    // Replier le pas retire son corps du DOM.
    await rows[1].get('.chat-activity__toggle').trigger('click');
    expect(details.find('pre').exists()).toBe(false);
  });

  it('un pas sans échec : pas de pastille « ⚠ échec » au résumé', () => {
    const wrapper = mountActivity([
      { label: 'Script', detail: '', durationMs: 5, failed: false, body: 'fin' },
    ]);
    expect(wrapper.get('summary').text()).toBe('1 étape · 5 ms');
    expect(wrapper.get('summary').text()).not.toContain('⚠ échec');
  });

  it('corps tronqué : « … tronqué » ajouté après le texte coupé', async () => {
    const wrapper = mountActivity([
      {
        label: 'Script',
        detail: '',
        durationMs: 1,
        failed: false,
        body: 'x'.repeat(5000),
      },
    ]);
    await wrapper.get('summary').trigger('click');
    await wrapper.get('.chat-activity__toggle').trigger('click');
    const pre = wrapper.get('pre');
    expect(pre.text()).toBe(`${'x'.repeat(4000)}… tronqué`);
  });

  it('le résumé porte une icône chevron SVG', () => {
    const wrapper = mountActivity();
    expect(wrapper.findAll('summary svg')).toHaveLength(1);
  });
});