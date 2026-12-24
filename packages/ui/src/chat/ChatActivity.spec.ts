import { describe, expect, it } from 'vitest';
import { mount } from '@vue/test-utils';
import ChatActivity from './ChatActivity.vue';
import ChatCodeBlock from './ChatCodeBlock.vue';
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
    script: '',
    scriptTruncated: false,
    hasDetail: true,
  },
  {
    label: 'rhai_pad',
    detail: '',
    durationMs: 35,
    failed: true,
    body: 'erreur : pad introuvable',
    script: '',
    scriptTruncated: false,
    hasDetail: true,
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
      { label: 'Script', detail: '', durationMs: 5, failed: false, body: 'fin', script: '', scriptTruncated: false, hasDetail: true },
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
        script: '',
        scriptTruncated: false,
        hasDetail: true,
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

  // Scenario: detail_montre_le_script_rhai (`chatRender.sdd`)
  describe('detail_montre_le_script_rhai', () => {
    const SCRIPT = 'let x = G_vanyline_home::projects();\nx';

    function step(over: Partial<ActivityStep> = {}): ActivityStep {
      return {
        label: 'Script',
        detail: '',
        durationMs: 10,
        failed: false,
        body: '[]',
        script: '',
        scriptTruncated: false,
        hasDetail: true,
        ...over,
      };
    }

    /** Ouvre le détail du premier pas. */
    async function openFirst(wrapper: ReturnType<typeof mountActivity>) {
      await wrapper.get('summary').trigger('click');
      await wrapper.get('.chat-activity__toggle').trigger('click');
    }

    it('source présent : un ChatCodeBlock de langage rhai AVANT le <pre> du résultat dans l’ordre du DOM', async () => {
      const wrapper = mountActivity([step({ script: SCRIPT, body: '[]' })]);
      await openFirst(wrapper);

      const block = wrapper.findComponent(ChatCodeBlock);
      expect(block.exists()).toBe(true);
      expect(block.props('code')).toBe(SCRIPT);
      expect(block.props('language')).toBe('rhai');

      // Ordre du DOM : le bloc de code précède le `<pre>` du résultat.
      const blockEl = wrapper.get('.chat-code-block').element;
      const preEl = wrapper.get('pre').element;
      expect(
        blockEl.compareDocumentPosition(preEl) & Node.DOCUMENT_POSITION_FOLLOWING,
        'ChatCodeBlock avant le <pre>',
      ).toBeTruthy();

      // Le résultat vient après, avec l'étiquette « Résultat ».
      expect(wrapper.get('pre').text()).toContain('[]');
      expect(wrapper.get('.chat-activity__body-label').text()).toBe('Résultat');
    });

    it('source tronqué : la mention « … source tronqué » apparaît juste sous le bloc de code', async () => {
      const wrapper = mountActivity([step({ script: SCRIPT, scriptTruncated: true })]);
      await openFirst(wrapper);

      expect(wrapper.text()).toContain('… source tronqué');
      const mention = wrapper.get('.chat-activity__script-truncated');
      // La mention suit le bloc de code dans le DOM.
      const blockEl = wrapper.get('.chat-code-block').element;
      expect(
        blockEl.compareDocumentPosition(mention.element) & Node.DOCUMENT_POSITION_FOLLOWING,
      ).toBeTruthy();
    });

    it('pas sans source (script "") : aucun ChatCodeBlock, le corps seul', async () => {
      const wrapper = mountActivity([step({ script: '', body: '{"ok":true}' })]);
      await openFirst(wrapper);

      expect(wrapper.findComponent(ChatCodeBlock).exists()).toBe(false);
      expect(wrapper.text()).not.toContain('… source tronqué');
      // `formatBody` ré-indentе le JSON valide (contrat existant, chatParts.ts).
      expect(wrapper.get('pre').text()).toContain('"ok": true');
      expect(wrapper.get('.chat-activity__body-label').text()).toBe('Résultat');
    });

    it('échec : le corps est précédé de l’étiquette « Erreur »', async () => {
      const wrapper = mountActivity([
        step({ failed: true, body: 'erreur : pad introuvable', script: SCRIPT }),
      ]);
      await openFirst(wrapper);

      expect(wrapper.get('.chat-activity__body-label').text()).toBe('Erreur');
    });

    it('corps vide mais source présent : le bouton « Voir le détail » existe et le détail s’ouvre', async () => {
      const wrapper = mountActivity([step({ body: '', script: SCRIPT })]);

      // Le bouton existe dès que le pas est listé (activité dépliée), même
      // quand le corps est vide — il reste le seul point d'entrée du source.
      await wrapper.get('summary').trigger('click');
      const toggle = wrapper.get('.chat-activity__toggle');
      expect(toggle.text()).toBe('Voir le détail');
      await toggle.trigger('click');
      expect(wrapper.findComponent(ChatCodeBlock).exists()).toBe(true);
    });
  });

  // Scenario: pas_repris_sans_detail (`chatRender.sdd`, alpha.21) : à la
  // reprise d'une session, la route d'historique ne rend QUE des
  // `tool_call_summary` (DEC-30 : ni arguments d'outil ni contenu de
  // ToolResult). Un tel pas n'a ni bouton « Voir le détail », ni étiquette
  // « Résultat », ni `<pre>` vide : il dit « détail non conservé ».
  describe('pas_repris_sans_detail', () => {
    /** Pas tel que rendu à la reprise : `data-tool_call_summary`, sans
     *  source ni résultat (`hasDetail` faux). */
    const REPRIS: ActivityStep = {
      label: 'rhai_pad',
      detail: '',
      durationMs: 0,
      failed: false,
      body: '',
      script: '',
      scriptTruncated: false,
      hasDetail: false,
    };

    it('pas sans détail : « rhai_pad » et « détail non conservé », aucun bouton, aucune étiquette, aucun <pre>', async () => {
      const wrapper = mountActivity([REPRIS]);
      await wrapper.get('summary').trigger('click');

      const row = wrapper.get('.chat-activity__step');
      expect(row.get('.chat-activity__label').text()).toBe('rhai_pad');
      expect(row.text()).toContain('détail non conservé');
      // Ni bouton, ni étiquette « Résultat » / « Erreur », ni <pre>, ni bloc de code.
      expect(row.find('.chat-activity__toggle').exists()).toBe(false);
      expect(row.find('.chat-activity__body-label').exists()).toBe(false);
      expect(row.find('pre').exists()).toBe(false);
      expect(row.findComponent(ChatCodeBlock).exists()).toBe(false);
      expect(wrapper.text()).not.toContain('Voir le détail');
      expect(wrapper.text()).not.toContain('Résultat');
    });

    it('pas avec script ou résultat : le bouton « Voir le détail » est conservé', async () => {
      // Script présent.
      const avecScript = mountActivity([{ ...REPRIS, hasDetail: true, script: 'let x = 1;\nx' }]);
      await avecScript.get('summary').trigger('click');
      expect(avecScript.get('.chat-activity__step').get('.chat-activity__toggle').text()).toBe(
        'Voir le détail',
      );
      expect(avecScript.text()).not.toContain('détail non conservé');

      // Résultat seul (script vide).
      const avecResultat = mountActivity([{ ...REPRIS, hasDetail: true, body: '[]' }]);
      await avecResultat.get('summary').trigger('click');
      expect(
        avecResultat.get('.chat-activity__step').get('.chat-activity__toggle').text(),
      ).toBe('Voir le détail');
      expect(avecResultat.text()).not.toContain('détail non conservé');
    });
  });
});
// Scenario « durée inconnue » (chatRender.sdd).
describe('ChatActivity — durée inconnue', () => {
  it('n\'affiche aucune durée nulle', async () => {
    const step: ActivityStep = {
      label: 'Script', detail: '', durationMs: 0, failed: false, body: 'ok', script: '', scriptTruncated: false, hasDetail: true,
    };
    const wrapper = mountActivity([step, step]);
    await wrapper.get('summary').trigger('click');

    expect(wrapper.findAll('.chat-activity__step')).toHaveLength(2);
    expect(wrapper.get('summary').text()).toBe('2 étapes');
    expect(wrapper.text()).not.toContain('0 ms');
  });
});
