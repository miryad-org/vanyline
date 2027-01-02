import { describe, expect, it } from 'vitest';
import { mount } from '@vue/test-utils';
import ChatActivity from './ChatActivity.vue';
import ChatCodeBlock from './ChatCodeBlock.vue';
import activitySource from './ChatActivity.vue?raw';
import type { ActivityEntry, ActivityStep } from './chatParts';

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
    inspection: false,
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
    inspection: false,
  },
];

function mountActivity(steps: ActivityEntry[] = STEPS) {
  return mount(ChatActivity, { props: { steps } });
}

describe('ChatActivity', () => {
  // Scenario: activite_repliee_puis_depliee + détail d'une étape sans second
  // dépliage + erreur visible (`chatRender.sdd`) : replié, seul le résumé ;
  // déplié, une ligne par pas — le code (s'il y en a un) est visible d'emblée,
  // seul le résultat se déplie (bouton « Résultat », `aria-expanded`) et le
  // message d'erreur d'un pas en échec est visible sans autre clic.
  it('replié : seul le résumé (summarizeActivity + pastille « ⚠ échec ») ; déplié : une ligne par pas, résultat derrière « Résultat »', async () => {
    const wrapper = mountActivity([
      {
        label: 'skill',
        detail: 'G_vanyline_home',
        durationMs: 120,
        failed: false,
        body: '{"ok":true}',
        script: 'let x = 1;\nx',
        scriptTruncated: false,
        hasDetail: true,
        inspection: false,
      },
      STEPS[1] as ActivityStep,
    ]);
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
    expect(wrapper.text()).not.toContain('"ok": true');
    expect(wrapper.text()).not.toContain('let x = 1;');

    // Dépli : une ligne par pas (libellé si fonctions/outils nommés, durée,
    // marque d'échec). Le nom de l'agent n'est PLUS affiché (Scenario
    // `détail d'une étape sans second dépliage`).
    await summary.trigger('click');
    expect(details.attributes('open')).toBeDefined();
    const rows = details.findAll('.chat-activity__step');
    expect(rows).toHaveLength(2);
    expect(rows[0]!.get('.chat-activity__label').text()).toBe('skill');
    expect(rows[0]!.find('.chat-activity__detail').exists()).toBe(false);
    expect(rows[0]!.text()).not.toContain('G_vanyline_home');
    expect(rows[0]!.get('.chat-activity__duration').text()).toBe('120 ms');
    expect(rows[1]!.get('.chat-activity__label').text()).toBe('rhai_pad');
    expect(rows[1]!.find('.chat-activity__detail').exists()).toBe(false);
    expect(rows[1]!.get('.chat-activity__duration').text()).toBe('35 ms');
    expect(rows[1]!.get('.chat-activity__step-fail').text()).toBe('⚠');
    expect(rows[0]!.find('.chat-activity__step-fail').exists()).toBe(false);

    // Le code du pas 1 est visible d'emblée (aucun second dépliage).
    const block = rows[0]!.findComponent(ChatCodeBlock);
    expect(block.exists()).toBe(true);
    expect(block.props('code')).toBe('let x = 1;\nx');

    // Le pas 2 est en ÉCHEC : son message d'erreur est visible sans autre clic.
    expect(rows[1]!.get('.chat-activity__body-label').text()).toBe('Erreur');
    expect(rows[1]!.get('pre').text()).toBe('erreur : pad introuvable');

    // Le résultat du pas 1 se déplie seul (bouton « Résultat »,
    // `aria-expanded`) ; il reste hors du DOM tant qu'il est replié.
    expect(rows[0]!.find('.chat-activity__result-toggle').exists()).toBe(true);
    expect(wrapper.text()).not.toContain('"ok": true');
    const toggle = rows[0]!.get('.chat-activity__result-toggle');
    expect(toggle.text()).toBe('Résultat');
    expect(toggle.attributes('aria-expanded')).toBe('false');
    await toggle.trigger('click');
    expect(toggle.attributes('aria-expanded')).toBe('true');
    expect(rows[0]!.get('pre').text()).toContain('"ok": true');

    // Replier le résultat retire son corps du DOM.
    await toggle.trigger('click');
    expect(rows[0]!.find('pre').exists()).toBe(false);
  });

  it('un pas sans échec : pas de pastille « ⚠ échec » au résumé', () => {
    const wrapper = mountActivity([
      { label: 'Script', detail: '', durationMs: 5, failed: false, body: 'fin', script: '', scriptTruncated: false, hasDetail: true, inspection: false },
    ]);
    expect(wrapper.get('summary').text()).toBe('1 étape · 5 ms');
    expect(wrapper.get('summary').text()).not.toContain('⚠ échec');
  });

  // Scenario: recherche de skill (chat.sdd, 0.1.1) : une étape skill (pas de
  // source, pas de durée) montre la recherche (la requête, ou « liste des
  // skills »), son résultat se déplie, un échec est marqué — rien n'est masqué.
  it('recherche de skill : l\'étape montre la recherche, le résultat se déplie, l\'échec est marqué', async () => {
    const wrapper = mountActivity([
      {
        label: 'deploy',
        detail: '',
        durationMs: 0,
        failed: false,
        body: 'skills: deploy, backup',
        script: '',
        scriptTruncated: false,
        hasDetail: true,
        inspection: false,
      },
      {
        label: 'liste des skills',
        detail: '',
        durationMs: 0,
        failed: true,
        body: 'skill introuvable',
        script: '',
        scriptTruncated: false,
        hasDetail: true,
        inspection: false,
      },
    ]);
    // Deux étapes : le bloc est replié, un clic le déplie.
    await wrapper.get('summary').trigger('click');
    const rows = wrapper.findAll('.chat-activity__step');
    expect(rows).toHaveLength(2);

    // L'étape montre la recherche (la requête) ; ni source, ni durée.
    expect(rows[0]!.get('.chat-activity__label').text()).toBe('deploy');
    expect(rows[0]!.findComponent(ChatCodeBlock).exists()).toBe(false);
    expect(rows[0]!.find('.chat-activity__duration').exists()).toBe(false);

    // Son résultat se déplie (bouton « Résultat », `aria-expanded`).
    const toggle = rows[0]!.get('.chat-activity__result-toggle');
    expect(toggle.text()).toBe('Résultat');
    expect(toggle.attributes('aria-expanded')).toBe('false');
    await toggle.trigger('click');
    expect(rows[0]!.get('pre').text()).toContain('skills: deploy, backup');

    // L'échec est marqué : ⚠ et le message visible sans autre clic.
    expect(rows[1]!.get('.chat-activity__label').text()).toBe('liste des skills');
    expect(rows[1]!.get('.chat-activity__step-fail').text()).toBe('⚠');
    expect(rows[1]!.get('.chat-activity__body-label').text()).toBe('Erreur');
    expect(rows[1]!.get('pre').text()).toBe('skill introuvable');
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
        inspection: false,
      },
    ]);
    // Pas seul : le groupe est déplié dès l'affichage (Scenario
    // `étape seule dépliée`) ; seul le résultat se déplie.
    await wrapper.get('.chat-activity__result-toggle').trigger('click');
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
        inspection: false,
        ...over,
      };
    }

    it('source présent : un ChatCodeBlock rhai AVANT le <pre> du résultat dans l’ordre du DOM, code visible d’emblée', async () => {
      const wrapper = mountActivity([step({ script: SCRIPT, body: '[]' })]);
      // Pas seul : déplié dès l'affichage (Scenario `étape seule dépliée`),
      // le code est visible sans aucun clic.
      expect(wrapper.get('details').attributes('open')).toBeDefined();

      const block = wrapper.findComponent(ChatCodeBlock);
      expect(block.exists()).toBe(true);
      expect(block.props('code')).toBe(SCRIPT);
      expect(block.props('language')).toBe('rhai');
      // L'en-tête de langage « rhai » du bloc de code est masqué (Scenario
      // `détail d'une étape sans second dépliage`) ; « Copier » reste.
      expect(block.props('hideLanguage')).toBe(true);
      expect(block.text()).toContain('Copier');

      // Ordre du DOM : le bloc de code précède le `<pre>` du résultat.
      await wrapper.get('.chat-activity__result-toggle').trigger('click');
      const blockEl = wrapper.get('.chat-code-block').element;
      const preEl = wrapper.get('pre').element;
      expect(
        blockEl.compareDocumentPosition(preEl) & Node.DOCUMENT_POSITION_FOLLOWING,
        'ChatCodeBlock avant le <pre>',
      ).toBeTruthy();

      // Le résultat vient après, derrière le bouton « Résultat ».
      expect(wrapper.get('pre').text()).toContain('[]');
      expect(wrapper.get('.chat-activity__result-toggle').text()).toBe('Résultat');
    });

    it('source tronqué : la mention « … source tronqué » apparaît juste sous le bloc de code', () => {
      const wrapper = mountActivity([step({ script: SCRIPT, scriptTruncated: true })]);
      // Le code est visible d'emblée, la mention suit sans clic.
      expect(wrapper.text()).toContain('… source tronqué');
      const mention = wrapper.get('.chat-activity__script-truncated');
      const blockEl = wrapper.get('.chat-code-block').element;
      expect(
        blockEl.compareDocumentPosition(mention.element) & Node.DOCUMENT_POSITION_FOLLOWING,
      ).toBeTruthy();
    });

    it('pas sans source (script "") : aucun ChatCodeBlock, le résultat derrière « Résultat »', async () => {
      const wrapper = mountActivity([step({ script: '', body: '{"ok":true}' })]);
      // Pas seul : déplié dès l'affichage.
      expect(wrapper.findComponent(ChatCodeBlock).exists()).toBe(false);
      expect(wrapper.text()).not.toContain('… source tronqué');
      // Le résultat se déplie seul.
      expect(wrapper.find('pre').exists()).toBe(false);
      await wrapper.get('.chat-activity__result-toggle').trigger('click');
      // `formatBody` ré-indentе le JSON valide (contrat existant, chatParts.ts).
      expect(wrapper.get('pre').text()).toContain('"ok": true');
      expect(wrapper.get('.chat-activity__result-toggle').text()).toBe('Résultat');
    });

    it('échec : le corps est précédé de l’étiquette « Erreur »', () => {
      const wrapper = mountActivity([
        step({ failed: true, body: 'erreur : pad introuvable', script: SCRIPT }),
      ]);
      // Pas seul : déplié dès l'affichage ; l'erreur est visible sans clic.
      expect(wrapper.get('.chat-activity__body-label').text()).toBe('Erreur');
      expect(wrapper.get('pre').text()).toContain('erreur : pad introuvable');
    });

    it('corps vide mais source présent : le code est visible d’emblée, aucun bouton « Résultat » ni « Voir le détail »', () => {
      const wrapper = mountActivity([step({ body: '', script: SCRIPT })]);
      // Le source est le seul détail : visible d'emblée, sans bouton.
      expect(wrapper.findComponent(ChatCodeBlock).exists()).toBe(true);
      expect(wrapper.find('.chat-activity__result-toggle').exists()).toBe(false);
      expect(wrapper.find('pre').exists()).toBe(false);
      expect(wrapper.text()).not.toContain('Voir le détail');
      expect(wrapper.text()).not.toContain('détail non conservé');
    });
  });

  // Scenario: détail d'une étape sans second dépliage (`chatRender.sdd`) :
  // le code est visible d'emblée ; seul le résultat se déplie ; aucun bouton
  // « Voir le détail ». Ne s'affichent PAS : le libellé « Script », le nom de
  // l'agent, l'en-tête de langage « rhai ». Restent : « Copier », la durée non
  // nulle, la marque d'échec, et un libellé seulement s'il nomme des fonctions
  // ou un outil.
  describe("détail d'une étape sans second dépliage", () => {
    it('ni libellé « Script », ni nom d\'agent, ni en-tête « rhai » ; restent « Copier », la durée, la marque d\'échec', async () => {
      const wrapper = mountActivity([
        {
          label: 'Script',
          detail: 'G_vanyline_home',
          durationMs: 12,
          failed: false,
          body: '[]',
          script: 'let x = 1;\nx',
          scriptTruncated: false,
          hasDetail: true,
          inspection: false,
        },
        {
          label: 'grep',
          detail: '',
          durationMs: 8,
          failed: true,
          body: 'boom',
          script: '',
          scriptTruncated: false,
          hasDetail: true,
          inspection: false,
        },
      ]);
      await wrapper.get('summary').trigger('click');

      const rows = wrapper.findAll('.chat-activity__step');
      // Pas 1 : le libellé « Script » ne nomme ni fonction ni outil → masqué ;
      // le nom de l'agent ne s'affiche pas.
      expect(rows[0]!.find('.chat-activity__label').exists()).toBe(false);
      expect(rows[0]!.text()).not.toContain('G_vanyline_home');
      expect(rows[0]!.find('.chat-activity__detail').exists()).toBe(false);
      // La durée non nulle reste.
      expect(rows[0]!.get('.chat-activity__duration').text()).toBe('12 ms');
      // Le code est visible d'emblée, sans en-tête de langage, avec « Copier ».
      const block = rows[0]!.findComponent(ChatCodeBlock);
      expect(block.exists()).toBe(true);
      expect(block.props('hideLanguage')).toBe(true);
      expect(block.text()).toContain('Copier');
      expect(block.text()).not.toContain('rhai');
      // Aucun bouton « Voir le détail ».
      expect(wrapper.text()).not.toContain('Voir le détail');

      // Pas 2 : libellé présent seulement parce qu'il nomme un outil, durée et
      // marque d'échec conservés.
      expect(rows[1]!.get('.chat-activity__label').text()).toBe('grep');
      expect(rows[1]!.get('.chat-activity__duration').text()).toBe('8 ms');
      expect(rows[1]!.get('.chat-activity__step-fail').text()).toBe('⚠');
    });
  });

  // Scenario: erreur visible (`chatRender.sdd`) : le message d'erreur d'un pas
  // en échec est visible sans autre clic.
  describe('erreur visible', () => {
    it('un pas en échec : le message d\'erreur est visible sans aucun clic supplémentaire', async () => {
      const wrapper = mountActivity([
        {
          label: 'skill',
          detail: '',
          durationMs: 20,
          failed: true,
          body: 'erreur : pad introuvable',
          script: '',
          scriptTruncated: false,
          hasDetail: true,
          inspection: false,
        },
        {
          label: 'grep',
          detail: '',
          durationMs: 5,
          failed: false,
          body: 'ok',
          script: '',
          scriptTruncated: false,
          hasDetail: true,
          inspection: false,
        },
      ]);
      await wrapper.get('summary').trigger('click');

      const failedRow = wrapper.get('.chat-activity__step');
      // Visible sans clic : étiquette « Erreur » + corps.
      expect(failedRow.get('.chat-activity__body-label').text()).toBe('Erreur');
      expect(failedRow.get('pre').text()).toBe('erreur : pad introuvable');
      // Aucun bouton ne gate le message d'erreur.
      expect(failedRow.find('button').exists()).toBe(false);
    });
  });

  // Scenario: étape seule dépliée (`chatRender.sdd`) : un groupe d'une seule
  // étape est déplié dès l'affichage ; un groupe de deux étapes ou plus reste
  // replié ; le choix de l'utilisateur (replier) est conservé quand le message
  // se met à jour.
  describe('étape seule dépliée', () => {
    const SINGLE: ActivityStep = {
      label: 'skill',
      detail: '',
      durationMs: 10,
      failed: false,
      body: '[]',
      script: 'let x = 1;\nx',
      scriptTruncated: false,
      hasDetail: true,
      inspection: false,
    };

    it('un groupe d\'une seule étape : déplié dès l\'affichage, code visible', () => {
      const wrapper = mountActivity([SINGLE]);
      expect(wrapper.get('details').attributes('open')).toBeDefined();
      expect(wrapper.findComponent(ChatCodeBlock).exists()).toBe(true);
    });

    it('un groupe de deux étapes ou plus : reste replié', () => {
      const wrapper = mountActivity(); // STEPS : deux pas.
      expect(wrapper.get('details').attributes('open')).toBeUndefined();
    });

    it('le choix de l\'utilisateur (replier) est conservé quand le message se met à jour', async () => {
      const wrapper = mountActivity([SINGLE]);
      // Déplié d'emblée ; l'utilisateur replie.
      await wrapper.get('summary').trigger('click');
      expect(wrapper.get('details').attributes('open')).toBeUndefined();

      // Le message se met à jour (nouveau tableau de pas) : le repli tient.
      await wrapper.setProps({
        steps: [
          { ...SINGLE, script: 'let y = 2;\ny' },
          { label: 'grep', detail: '', durationMs: 5, failed: false, body: '', script: '', scriptTruncated: false, hasDetail: false, inspection: false },
        ],
      });
      expect(wrapper.get('details').attributes('open')).toBeUndefined();
    });
  });

  // Scenario: étapes regroupées pour de bon (`chatRender.sdd`) : un
  // raisonnement rangé dans un groupe est un pas de type raisonnement —
  // replié sous « Raisonnement », il ne compte pas dans « N étapes ».
  describe('ChatActivity — raisonnement rangé dans le groupe', () => {
    it('replié sous « Raisonnement », absent du compte « N étapes »', async () => {
      const wrapper = mountActivity([
        { label: 'skill', detail: '', durationMs: 120, failed: false, body: 'ok', script: '', scriptTruncated: false, hasDetail: true, inspection: false },
        { kind: 'reasoning', text: 'je réfléchis', streaming: false, durationMs: null },
        { label: 'grep', detail: '', durationMs: 30, failed: false, body: '', script: '', scriptTruncated: false, hasDetail: false, inspection: false },
      ]);
      // Le raisonnement ne compte pas : deux étapes au résumé.
      expect(wrapper.get('summary').text()).toContain('2 étapes');
      await wrapper.get('summary').trigger('click');

      const reasoning = wrapper.get('.chat-activity__reasoning');
      expect(reasoning.get('summary').text()).toBe('Raisonnement');
      expect(reasoning.text()).toContain('je réfléchis');
      // Les pas réels sont bien rendus aussi (libellés nommant des outils).
      expect(wrapper.findAll('.chat-activity__label')).toHaveLength(2);
    });

    // Scenario: la durée du raisonnement s'affiche (lymailleTransport.sdd,
    // 0.2.0) : le raisonnement rangé dans le groupe porte le MÊME libellé que
    // celui hors groupe — sa durée y compris.
    it('un raisonnement rangé dans le groupe porte sa durée', () => {
      const wrapper = mountActivity([
        { label: 'skill', detail: '', durationMs: 120, failed: false, body: 'ok', script: '', scriptTruncated: false, hasDetail: true, inspection: false },
        { kind: 'reasoning', text: 'je réfléchis', streaming: false, durationMs: 3200 },
      ]);
      // Un seul pas réel : le groupe est déplié d'emblée.
      expect(wrapper.get('.chat-activity__reasoning summary').text()).toBe('Raisonnement · 3,2 s');
    });
  });

  // Scenario: pas_repris_sans_detail (`chatRender.sdd`, alpha.21) : à la
  // reprise d'une session, la route d'historique ne rend QUE des
  // `tool_call_summary` (DEC-30 : ni arguments d'outil ni contenu de
  // ToolResult). Un tel pas n'a ni bouton, ni étiquette « Résultat » /
  // « Erreur », ni `<pre>` vide : il dit « détail non conservé ».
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
      inspection: false,
    };

    it('pas sans détail : « rhai_pad » et « détail non conservé », aucun bouton, aucune étiquette, aucun <pre>', async () => {
      const wrapper = mountActivity([REPRIS]);
      // Pas seul : déplié dès l'affichage (Scenario `étape seule dépliée`).
      const row = wrapper.get('.chat-activity__step');
      expect(row.get('.chat-activity__label').text()).toBe('rhai_pad');
      expect(row.text()).toContain('détail non conservé');
      // Ni bouton, ni étiquette « Résultat » / « Erreur », ni <pre>, ni bloc de code.
      expect(row.find('button').exists()).toBe(false);
      expect(row.find('.chat-activity__result-toggle').exists()).toBe(false);
      expect(row.find('.chat-activity__body-label').exists()).toBe(false);
      expect(row.find('pre').exists()).toBe(false);
      expect(row.findComponent(ChatCodeBlock).exists()).toBe(false);
      expect(wrapper.text()).not.toContain('Voir le détail');
      expect(wrapper.text()).not.toContain('Résultat');
    });

    it('pas avec script ou résultat : plus de bouton « Voir le détail » — code d\'emblée, résultat derrière « Résultat »', () => {
      // Script présent : visible d'emblée (Scenario `détail d'une étape sans
      // second dépliage` remplace le bouton « Voir le détail »).
      const avecScript = mountActivity([{ ...REPRIS, hasDetail: true, script: 'let x = 1;\nx' }]);
      expect(avecScript.findComponent(ChatCodeBlock).exists()).toBe(true);
      expect(avecScript.text()).not.toContain('détail non conservé');
      expect(avecScript.text()).not.toContain('Voir le détail');

      // Résultat seul (script vide) : derrière le bouton « Résultat ».
      const avecResultat = mountActivity([{ ...REPRIS, hasDetail: true, body: '[]' }]);
      expect(avecResultat.findComponent(ChatCodeBlock).exists()).toBe(false);
      expect(avecResultat.get('.chat-activity__result-toggle').text()).toBe('Résultat');
      expect(avecResultat.text()).not.toContain('détail non conservé');
    });
  });
});
// Scenario « durée inconnue » (chatRender.sdd).
describe('ChatActivity — durée inconnue', () => {
  it('n\'affiche aucune durée nulle', async () => {
    const step: ActivityStep = {
      label: 'Script', detail: '', durationMs: 0, failed: false, body: 'ok', script: '', scriptTruncated: false, hasDetail: true, inspection: false,
    };
    const wrapper = mountActivity([step, step]);
    await wrapper.get('summary').trigger('click');

    expect(wrapper.findAll('.chat-activity__step')).toHaveLength(2);
    expect(wrapper.get('summary').text()).toBe('2 étapes');
    expect(wrapper.text()).not.toContain('0 ms');
  });
});
// Scenario « étape seule dépliée » : en direct, un groupe naît avec une étape puis grandit.
describe('ChatActivity — pli pendant le flux', () => {
  const step = (label: string): ActivityStep => ({
    label, detail: '', durationMs: 0, failed: false, body: '', script: 'x', scriptTruncated: false, hasDetail: true, inspection: false,
  });

  it('se replie quand une deuxième étape arrive, sans choix de l\'utilisateur', async () => {
    const wrapper = mount(ChatActivity, { props: { steps: [step('a')] } });
    expect(wrapper.get('details').attributes('open')).toBeDefined();

    await wrapper.setProps({ steps: [step('a'), step('b')] });

    expect(wrapper.get('details').attributes('open')).toBeUndefined();
  });
});

// Scenario « inspection visible » (chatRender.sdd, 0.2.0) : un pas dont
// `data.inspection` vaut `true` porte une pastille « inspection » d'une
// couleur distincte (jeton du thème), dont l'infobulle dit « Script
// d'inspection : décrit les outils, n'exécute rien » ; un pas ordinaire n'a
// rien.
describe('ChatActivity — inspection visible', () => {
  const TIP = "Script d'inspection : décrit les outils, n'exécute rien";

  it('un pas inspection porte la pastille « inspection » et son infobulle exacte ; un pas ordinaire n’a rien', async () => {
    const wrapper = mountActivity([
      {
        label: 'Script',
        detail: '',
        durationMs: 10,
        failed: false,
        body: '[]',
        script: '',
        scriptTruncated: false,
        hasDetail: true,
        inspection: true,
      },
      {
        label: 'grep',
        detail: '',
        durationMs: 8,
        failed: false,
        body: 'ok',
        script: '',
        scriptTruncated: false,
        hasDetail: true,
        inspection: false,
      },
    ]);
    // Deux étapes : le bloc est replié, un clic le déplie (les en-têtes de pas
    // n'existent dans le DOM qu'à l'affichage).
    expect(wrapper.find('.chat-activity__inspection').exists()).toBe(false);
    await wrapper.get('summary').trigger('click');

    const rows = wrapper.findAll('.chat-activity__step');
    const badge = rows[0]!.get('.chat-activity__inspection');
    expect(badge.text()).toBe('inspection');
    expect(badge.attributes('title')).toBe(TIP);

    // Le pas ordinaire : aucune pastille.
    expect(rows[1]!.find('.chat-activity__inspection').exists()).toBe(false);
  });

  it('garde sur la feuille de style : la pastille est colorée par un jeton du thème (jsdom n’applique pas le CSS scopé)', () => {
    expect(activitySource).toContain('.chat-activity__inspection');
    expect(activitySource).toMatch(
      /\.chat-activity__inspection\s*\{[^}]*color:\s*var\(--[a-z-]+\)/,
    );
  });
});
