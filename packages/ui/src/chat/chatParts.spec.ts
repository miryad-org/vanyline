import { describe, expect, it } from 'vitest';
import {
  describeStep,
  formatBody,
  groupParts,
  reasoningSummary,
  summarizeActivity,
  type ActivityEntry,
  type ActivityStep,
  type ChatBlock,
} from './chatParts';

// Un test par Scenario de chatRender.sdd — taggé par son titre.
// `chatParts.ts` est la logique pure du rendu : pas de DOM, pas de composant.

/** Partie `data-script` à la forme produite par `sessionEventsToUIStream.ts`. */
function scriptPart(data: Record<string, unknown>): Record<string, unknown> {
  return { type: 'data-script', id: 'p-script', data };
}

/** Partie `data-tool_call_summary` à la forme produite par
 *  `sessionEventsToUIStream.ts`. */
function toolSummaryPart(data: Record<string, unknown>): Record<string, unknown> {
  return { type: 'data-tool_call_summary', id: 'p-tool', data };
}

/** Partie `data-skill` à la forme produite par `sessionEventsToUIStream.ts`
 *  (chat.sdd, Scenario 0.1.1). */
function skillPart(data: Record<string, unknown>): Record<string, unknown> {
  return { type: 'data-skill', id: 'p-skill', data };
}

/** Partie `data-subagent` à la forme produite par `sessionEventsToUIStream.ts`
 *  (chatRender.sdd, Scenario `carte de sous-agent`, miryad-core 0.13.0) :
 *  `{ run, session, agent, state, durationMs }`, `state` valant `running` tant
 *  que le run n'a pas terminé puis le résultat (`valid`, `failed`,
 *  `cancelled`) ou `interrupted`, `durationMs` restant `null` en cours. */
function subagentPart(data: Record<string, unknown>): Record<string, unknown> {
  return { type: 'data-subagent', id: 'p-subagent', data };
}

/** Données `data-script` complètes (celles de `ScriptData`), avec remplacements. */
function scriptData(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    agent: '',
    script: '',
    script_truncated: false,
    duration_ms: 0,
    result: '',
    truncated: false,
    error: null,
    calls: [],
    ...overrides,
  };
}

function activityStepsOf(block: ChatBlock): ActivityEntry[] {
  expect(block.kind).toBe('activity');
  return (block as Extract<ChatBlock, { kind: 'activity' }>).steps;
}

describe('chatParts', () => {
  // Scenario: activite_groupee
  it('activite_groupee', () => {
    const blocks = groupParts([
      scriptPart(scriptData({ agent: 'G_vanyline_home', duration_ms: 10 })),
      toolSummaryPart({ tool: 'grep', call_id: 'c1', has_result: true }),
      toolSummaryPart({ tool: 'cat', call_id: 'c2', has_result: false }),
      scriptPart(scriptData({ agent: 'G_vanyline_home', duration_ms: 20 })),
      { type: 'text', text: 'voilà' },
    ]);

    // Quatre parties d'activité consécutives forment UN bloc ; le texte suit.
    expect(blocks).toHaveLength(2);
    expect(blocks[0]?.kind).toBe('activity');
    expect(activityStepsOf(blocks[0] as ChatBlock)).toHaveLength(4);
    expect(blocks[1]).toEqual({ kind: 'text', text: 'voilà' });
  });

  // Scenario: activite_interrompue
  it('activite_interrompue', () => {
    const blocks = groupParts([
      scriptPart(scriptData()),
      { type: 'text', text: 'entre' },
      scriptPart(scriptData()),
    ]);

    // Toute autre partie interrompt le groupe : deux blocs d'activité séparés.
    expect(blocks).toHaveLength(3);
    expect(blocks.map((b) => b.kind)).toEqual(['activity', 'text', 'activity']);
    expect(activityStepsOf(blocks[0] as ChatBlock)).toHaveLength(1);
    expect(activityStepsOf(blocks[2] as ChatBlock)).toHaveLength(1);
    expect(blocks[1]).toEqual({ kind: 'text', text: 'entre' });
  });

  // Scenario: libelle_d_un_pas
  it('libelle_d_un_pas', () => {
    const withCalls = describeStep(
      scriptPart(
        scriptData({
          agent: 'G_vanyline_home',
          duration_ms: 42,
          calls: [
            { role: 'mcp', function: 'skill', status: 'ok', duration_ms: 20 },
            { role: 'mcp', function: 'rhai_pad', status: 'ok', duration_ms: 22 },
          ],
        }),
      ),
    );
    // Les fonctions jointes par « , » ; l'agent est le détail, jamais le libellé.
    expect(withCalls.label).toBe('skill, rhai_pad');
    expect(withCalls.detail).toBe('G_vanyline_home');

    const withoutCalls = describeStep(
      scriptPart(scriptData({ agent: 'G_vanyline_home', duration_ms: 7, result: 'fait' })),
    );
    expect(withoutCalls.label).toBe('Script');
    expect(withoutCalls.detail).toBe('G_vanyline_home');

    // Aucun pas n'a l'agent comme libellé.
    expect(withCalls.label).not.toBe('G_vanyline_home');
    expect(withoutCalls.label).not.toBe('G_vanyline_home');

    // Sans agent (appels MCP restants vidés en fin de tour) : détail vide.
    const resultless = describeStep(scriptPart(scriptData({ calls: [{ function: 'skill' }] })));
    expect(resultless.label).toBe('skill');
    expect(resultless.detail).toBe('');
  });

  // Exposes : « à défaut le nom de l'outil (tool_call_summary) ».
  it("libelle_d_un_pas: le nom de l'outil pour data-tool_call_summary", () => {
    const step = describeStep(toolSummaryPart({ tool: 'grep', call_id: 'c1', has_result: true }));
    expect(step.label).toBe('grep');
    expect(step.detail).toBe('');
    expect(step.durationMs).toBe(0);
    expect(step.failed).toBe(false);
    expect(step.body).toBe('');
    // Un appel d'outil seul n'a pas de source : '' / false.
    expect(step.script).toBe('');
    expect(step.scriptTruncated).toBe(false);
  });

  // Exposes `describeStep` (chatRender.sdd) : `script` = le source du script
  // (`data.script`, chaîne vide s'il est absent) et `scriptTruncated` =
  // `data.script_truncated === true`.
  it('describeStep: le source du script et sa troncature', () => {
    const source = 'let x = G_vanyline_home::projects();\nx';
    const step = describeStep(scriptPart(scriptData({ script: source })));
    expect(step.script).toBe(source);
    expect(step.scriptTruncated).toBe(false);

    const truncated = describeStep(scriptPart(scriptData({ script: 'x'.repeat(100), script_truncated: true })));
    expect(truncated.script).toBe('x'.repeat(100));
    expect(truncated.scriptTruncated).toBe(true);

    // `scriptTruncated` n'est vrai que lorsque la valeur vaut exactement `true`.
    const bidon = describeStep(scriptPart(scriptData({ script_truncated: 'true' })));
    expect(bidon.scriptTruncated).toBe(false);

    // Défensif : un champ qui n'est pas une chaîne donne ''.
    const casse = describeStep(scriptPart(scriptData({ script: 42 })));
    expect(casse.script).toBe('');
  });

  // Journal ancien : une partie `data-script` SANS les champs `script` /
  // `script_truncated` donne '' / false, sans exception (chatRender.sdd — un
  // pas sans source n'affiche que son corps).
  it('describeStep: journal ancien sans champs de source', () => {
    const ancien = describeStep(
      scriptPart({ agent: 'G_vanyline_home', duration_ms: 3, result: 'ok', truncated: false, error: null, calls: [] }),
    );
    expect(ancien.script).toBe('');
    expect(ancien.scriptTruncated).toBe(false);
    expect(ancien.label).toBe('Script');
    expect(ancien.body).toBe('ok');
  });

  // Scenario: pas_repris_sans_detail (`chatRender.sdd`, alpha.21) : `hasDetail`
  // = `script` ou `body` non vide. Faux pour un pas issu d'un
  // `data-tool_call_summary` (reprise de session : ni source ni résultat),
  // vrai dès qu'un `data-script` porte un source ou un résultat.
  it('describeStep: hasDetail — faux pour un tool_call_summary, vrai avec script ou résultat', () => {
    // Pas repris d'une session (route d'historique : QUE des tool_call_summary).
    const repris = describeStep(
      toolSummaryPart({ tool: 'rhai_pad', call_id: 'c1', has_result: true }),
    );
    expect(repris.hasDetail).toBe(false);

    // Un data-script avec un source : détail conservé.
    const avecScript = describeStep(scriptPart(scriptData({ script: 'let x = 1;\nx' })));
    expect(avecScript.hasDetail).toBe(true);

    // Un data-script avec un résultat : détail conservé.
    const avecResultat = describeStep(scriptPart(scriptData({ result: '[]' })));
    expect(avecResultat.hasDetail).toBe(true);

    // Un data-script en échec : l'erreur est un détail.
    const avecErreur = describeStep(scriptPart(scriptData({ error: 'boom' })));
    expect(avecErreur.hasDetail).toBe(true);

    // Ni source ni résultat : pas de détail.
    const vide = describeStep(scriptPart(scriptData()));
    expect(vide.hasDetail).toBe(false);
  });

  // Scenario: corps_json_indente_et_borne
  it('corps_json_indente_et_borne', () => {
    const json = formatBody('{"a":1,"b":[1,2],"c":"d"}');
    // Un JSON valide est ré-indenté (2 espaces), non tronqué.
    expect(json.text).toBe('{\n  "a": 1,\n  "b": [\n    1,\n    2\n  ],\n  "c": "d"\n}');
    expect(json.truncated).toBe(false);

    const long = formatBody('x'.repeat(10_000));
    // Au-delà de 4000 caractères : coupé à 4000, `truncated` vrai.
    expect(long.truncated).toBe(true);
    expect(long.text).toHaveLength(4000);
    expect(long.text).toBe('x'.repeat(4000));

    // Texte non-JSON tel quel ; limite personnalisée honorée.
    expect(formatBody('texte brut')).toEqual({ text: 'texte brut', truncated: false });
    expect(formatBody('abcdef', 3)).toEqual({ text: 'abc', truncated: true });
  });

  // Scenario: resume_d_activite
  it('resume_d_activite', () => {
    const steps: ActivityStep[] = [
      { label: 'skill', detail: 'G_vanyline_home', durationMs: 120, failed: true, body: 'boom', script: '', scriptTruncated: false, hasDetail: true, inspection: false },
      { label: 'grep', detail: '', durationMs: 30, failed: false, body: '', script: '', scriptTruncated: false, hasDetail: false, inspection: false },
      { label: 'Script', detail: '', durationMs: 5, failed: false, body: '', script: '', scriptTruncated: false, hasDetail: false, inspection: false },
    ];
    expect(summarizeActivity(steps)).toBe('3 étapes · 155 ms ⚠ échec');
  });

  // Exposes : « N étape(s) » (pluriel) et durée totale au-dessus de 1000 ms en secondes.
  it('resume_d_activite: singulier, pluriel et durée en secondes', () => {
    const one: ActivityStep[] = [
      { label: 'a', detail: '', durationMs: 155, failed: false, body: '', script: '', scriptTruncated: false, hasDetail: false, inspection: false },
    ];
    expect(summarizeActivity(one)).toBe('1 étape · 155 ms');

    const two: ActivityStep[] = [
      { label: 'a', detail: '', durationMs: 600, failed: false, body: '', script: '', scriptTruncated: false, hasDetail: false, inspection: false },
      { label: 'b', detail: '', durationMs: 600, failed: false, body: '', script: '', scriptTruncated: false, hasDetail: false, inspection: false },
    ];
    expect(summarizeActivity(two)).toBe('2 étapes · 1,2 s');
  });

  // Scenario: parties_malformees
  it('parties_malformees', () => {
    const parts = [
      { type: 'data-script', id: 'p1' }, // sans `data`
      { type: 'data-notice', id: 'p2' }, // sans texte
      { type: 'data-tout-autre', id: 'p3', data: {} }, // type inconnu
      null, // partie non-objet
    ];

    // Aucune exception, quelle que soit la malformation.
    expect(() => groupParts(parts)).not.toThrow();
    expect(() => describeStep(null)).not.toThrow();

    const blocks = groupParts(parts);
    // La partie inconnue est ignorée ; les parties malformées donnent un bloc
    // vide (pas d'exception, pas de contenu inventé).
    expect(blocks).toHaveLength(2);
    expect(blocks[0]?.kind).toBe('activity');
    expect(activityStepsOf(blocks[0] as ChatBlock)).toEqual([
      { label: 'Script', detail: '', durationMs: 0, failed: false, body: '', script: '', scriptTruncated: false, hasDetail: false, inspection: false },
    ]);
    expect(blocks[1]).toEqual({ kind: 'notice', text: '' });

    expect(describeStep(null)).toEqual({
      label: 'Script',
      detail: '',
      durationMs: 0,
      failed: false,
      body: '',
      script: '',
      scriptTruncated: false,
      hasDetail: false,
      inspection: false,
    });
  });

  // Scenario: étapes regroupées pour de bon (chatRender.sdd) — les parties
  // invisibles (métadonnées du flux lymaille, types inconnus) ne coupent pas
  // le groupe ; un raisonnement situé entre deux étapes est rangé DANS le
  // groupe, à sa place chronologique ; un texte non vide, une notice ou un
  // serveur indisponible coupent le groupe ; un raisonnement qui précède la
  // première étape ou suit la dernière reste hors du groupe. Ces règles
  // remplacent « toute autre partie interrompt le groupe ».
  describe('étapes regroupées pour de bon', () => {
    /** Partie invisible du flux lymaille (métadonnées, jamais rendue). */
    function invisiblePart(type: string): Record<string, unknown> {
      return { type, id: `p-${type}`, data: {} };
    }

    /** Partie `reasoning` à la forme du flux (texte au premier niveau,
     *  `state` absent une fois le raisonnement clos). */
    function reasoningPart(text: string, state?: string): Record<string, unknown> {
      return state === undefined
        ? { type: 'reasoning', id: 'p-reason', text }
        : { type: 'reasoning', id: 'p-reason', text, state };
    }

    function kindsOf(blocks: readonly ChatBlock[]): string[] {
      return blocks.map((block) => block.kind);
    }

    it('des parties invisibles (token_usage, title_changed, inconnue) ne coupent pas le groupe', () => {
      const blocks = groupParts([
        scriptPart(scriptData({ duration_ms: 10 })),
        invisiblePart('data-token_usage'),
        invisiblePart('data-title_changed'),
        invisiblePart('data-tout-inconnu'),
        scriptPart(scriptData({ duration_ms: 20 })),
      ]);

      // UN SEUL bloc d'activité de deux pas.
      expect(blocks).toHaveLength(1);
      expect(blocks[0]?.kind).toBe('activity');
      expect(activityStepsOf(blocks[0] as ChatBlock)).toHaveLength(2);
    });

    it('un raisonnement entre deux étapes est rangé DANS le groupe, à sa place chronologique', () => {
      const blocks = groupParts([
        scriptPart(scriptData({ duration_ms: 10 })),
        reasoningPart('je réfléchis'),
        scriptPart(scriptData({ duration_ms: 20 })),
      ]);

      expect(blocks).toHaveLength(1);
      const entries = activityStepsOf(blocks[0] as ChatBlock);
      // Trois entrées : pas, raisonnement, pas — dans l'ordre chronologique.
      expect(entries).toHaveLength(3);
      expect(entries[1]).toEqual({ kind: 'reasoning', text: 'je réfléchis', streaming: false, durationMs: null });
      // Les entrées de part et d'autre sont de vrais pas (pas de type
      // raisonnement) : elles portent un libellé.
      expect((entries[0] as { kind?: string }).kind).toBeUndefined();
      expect((entries[2] as { kind?: string }).kind).toBeUndefined();
      expect(entries[0]).toHaveProperty('label');
      expect(entries[2]).toHaveProperty('label');
    });

    it('un raisonnement en flux rangé dans le groupe porte streaming', () => {
      const blocks = groupParts([
        scriptPart(scriptData()),
        reasoningPart('encore…', 'streaming'),
        scriptPart(scriptData()),
      ]);
      const entries = activityStepsOf(blocks[0] as ChatBlock);
      expect(entries[1]).toEqual({ kind: 'reasoning', text: 'encore…', streaming: true, durationMs: null });
    });

    it('un raisonnement rangé dans le groupe ne compte pas dans « N étapes »', () => {
      const blocks = groupParts([
        scriptPart(scriptData({ duration_ms: 120 })),
        reasoningPart('r'),
        scriptPart(scriptData({ duration_ms: 30 })),
      ]);
      // Deux pas réels (le raisonnement ne compte pas), 150 ms au total.
      expect(summarizeActivity(activityStepsOf(blocks[0] as ChatBlock))).toBe('2 étapes · 150 ms');
    });

    it('un raisonnement qui précède la première étape ou suit la dernière reste HORS du groupe', () => {
      const avant = groupParts([reasoningPart('avant'), scriptPart(scriptData())]);
      expect(kindsOf(avant)).toEqual(['reasoning', 'activity']);
      expect(avant[0]).toEqual({ kind: 'reasoning', text: 'avant', streaming: false, durationMs: null });
      expect(activityStepsOf(avant[1] as ChatBlock)).toHaveLength(1);

      const apres = groupParts([scriptPart(scriptData()), reasoningPart('après')]);
      expect(kindsOf(apres)).toEqual(['activity', 'reasoning']);
      expect(activityStepsOf(apres[0] as ChatBlock)).toHaveLength(1);
      expect(apres[1]).toEqual({ kind: 'reasoning', text: 'après', streaming: false, durationMs: null });
    });

    it('un texte non vide, une notice ou un serveur indisponible coupent le groupe', () => {
      const texte = groupParts([
        scriptPart(scriptData()),
        { type: 'text', text: 't' },
        scriptPart(scriptData()),
      ]);
      expect(kindsOf(texte)).toEqual(['activity', 'text', 'activity']);

      const notice = groupParts([
        scriptPart(scriptData()),
        { type: 'data-notice', data: { text: 'n' } },
        scriptPart(scriptData()),
      ]);
      expect(kindsOf(notice)).toEqual(['activity', 'notice', 'activity']);

      const indispo = groupParts([
        scriptPart(scriptData()),
        { type: 'data-tool_unavailable', data: { server: 's', reason: 'r' } },
        scriptPart(scriptData()),
      ]);
      expect(kindsOf(indispo)).toEqual(['activity', 'unavailable', 'activity']);
    });

    it('un raisonnement en attente devant une partie coupante sort du groupe, avant elle', () => {
      const blocks = groupParts([
        scriptPart(scriptData()),
        reasoningPart('r'),
        { type: 'text', text: 't' },
      ]);
      // Le raisonnement suivait le pas mais précède la coupure : il sort du
      // groupe, en bloc propre, à sa place chronologique.
      expect(kindsOf(blocks)).toEqual(['activity', 'reasoning', 'text']);
      expect(blocks[1]).toEqual({ kind: 'reasoning', text: 'r', streaming: false, durationMs: null });
    });
  });

  // Scenario: la durée du raisonnement s'affiche (lymailleTransport.sdd,
  // 0.2.0) : une partie `reasoning` terminée porte sa durée — au direct dans
  // le `providerMetadata` du morceau `reasoning-end` (fusionné dans la partie
  // par l'AI SDK), à la relecture dans la même forme (somme des `duration_ms`
  // des fragments regroupés). `groupParts` la rend au bloc (ou `null` si elle
  // est inconnue) ; `reasoningSummary` formate le libellé : « · 3,2 s » (une
  // décimale, séparateur français), « · 12 s » au-delà de 10 s, « · 2 min 05 »
  // au-delà d'une minute ; « Raisonnement » seul sans durée connue.
  describe("la durée du raisonnement s'affiche", () => {
    it('groupParts rend la durée au bloc reasoning, ou null si inconnue', () => {
      const avec = groupParts([
        {
          type: 'reasoning',
          id: 'p-reason',
          text: 'je réfléchis',
          providerMetadata: { vanyline: { duration_ms: 3200 } },
        },
      ]);
      expect(avec[0]).toEqual({
        kind: 'reasoning',
        text: 'je réfléchis',
        streaming: false,
        durationMs: 3200,
      });

      const sans = groupParts([{ type: 'reasoning', id: 'p-reason', text: 'je réfléchis' }]);
      expect(sans[0]).toEqual({
        kind: 'reasoning',
        text: 'je réfléchis',
        streaming: false,
        durationMs: null,
      });

      // Métadonnées malformées (chaîne, durée non numérique) : durée inconnue,
      // jamais d'exception (défensif comme le reste de `groupParts`).
      const malfarme = groupParts([
        { type: 'reasoning', id: 'p-a', text: 'r', providerMetadata: 'non' },
        { type: 'reasoning', id: 'p-b', text: 'r', providerMetadata: { vanyline: { duration_ms: 'x' } } },
      ]);
      expect(malfarme.map((b) => (b as { durationMs?: unknown }).durationMs)).toEqual([null, null]);
    });

    it('reasoningSummary formate la durée (« · 3,2 s », « · 12 s », « · 2 min 05 »)', () => {
      expect(reasoningSummary(2000)).toBe('Raisonnement · 2,0 s');
      expect(reasoningSummary(3200)).toBe('Raisonnement · 3,2 s');
      expect(reasoningSummary(12_000)).toBe('Raisonnement · 12 s');
      expect(reasoningSummary(125_000)).toBe('Raisonnement · 2 min 05');
      // Sans durée connue : « Raisonnement » seul.
      expect(reasoningSummary(null)).toBe('Raisonnement');
    });
  });

  // Scenario: recherche de skill (chat.sdd, 0.1.1 — miryad-core 0.9.0) : les
  // formes `search` et `list` d'une partie `data-skill` sont DES ÉTAPES du
  // groupe d'activité — libellé = la requête (`search`) ou « liste des skills »
  // (`list`) ; corps = le résultat ; un échec est marqué. Rien n'est masqué.
  describe('recherche de skill', () => {
    it('search et list forment des étapes du groupe d\'activité', () => {
      const blocks = groupParts([
        skillPart({ form: 'search', query: 'deploy', result: 'skills: deploy' }),
        skillPart({ form: 'list', result: 'skills: a, b' }),
      ]);

      expect(blocks).toHaveLength(1);
      expect(blocks[0]?.kind).toBe('activity');
      const steps = activityStepsOf(blocks[0] as ChatBlock);
      expect(steps).toHaveLength(2);
      expect(steps[0]).toMatchObject({ label: 'deploy', failed: false, body: 'skills: deploy' });
      expect(steps[1]).toMatchObject({ label: 'liste des skills', body: 'skills: a, b' });
    });

    it('describeStep : libellé, corps et échec d\'une étape skill', () => {
      const search = describeStep(skillPart({ form: 'search', query: 'deploy', result: 'skills: deploy' }));
      expect(search.label).toBe('deploy');
      expect(search.failed).toBe(false);
      expect(search.body).toBe('skills: deploy');
      expect(search.hasDetail).toBe(true);
      // Un appel de skill n'a ni source ni durée.
      expect(search.script).toBe('');
      expect(search.durationMs).toBe(0);

      const list = describeStep(skillPart({ form: 'list', result: 'skills: a' }));
      expect(list.label).toBe('liste des skills');

      // Un échec est marqué : le corps est l'erreur.
      const failed = describeStep(skillPart({ form: 'search', query: 'x', error: 'échec' }));
      expect(failed.failed).toBe(true);
      expect(failed.body).toBe('échec');
    });

    it('une partie data-skill malformée ne lève pas d\'exception', () => {
      expect(() => groupParts([{ type: 'data-skill', id: 'x' }])).not.toThrow();
      expect(() => describeStep({ type: 'data-skill', data: null })).not.toThrow();
    });
  });

  // Scenario: chargement de skill (chat.sdd, 0.1.1) : la forme `load` est une
  // LIGNE DE SÉPARATION — jamais repliée dans un groupe d'activité, entre ce
  // qui précède et ce qui suit ; un échec de chargement le dit sur la ligne.
  describe('chargement de skill', () => {
    it('la forme load est une ligne de séparation, jamais dans un groupe', () => {
      const blocks = groupParts([
        scriptPart(scriptData()),
        skillPart({ form: 'load', name: 'deploy', document: 'runbook.md' }),
        scriptPart(scriptData()),
      ]);

      expect(blocks.map((b) => b.kind)).toEqual(['activity', 'skill', 'activity']);
      expect(blocks[1]).toEqual({ kind: 'skill', name: 'deploy', document: 'runbook.md', error: '' });
      // Le groupe d'avant et le groupe d'après : chacun avec son seul pas.
      expect(activityStepsOf(blocks[0] as ChatBlock)).toHaveLength(1);
      expect(activityStepsOf(blocks[2] as ChatBlock)).toHaveLength(1);
    });

    it('la ligne est entre ce qui précède et ce qui suit', () => {
      const blocks = groupParts([
        { type: 'text', text: 'avant' },
        skillPart({ form: 'load', name: 'deploy' }),
        { type: 'text', text: 'après' },
      ]);
      expect(blocks.map((b) => b.kind)).toEqual(['text', 'skill', 'text']);
      expect(blocks[1]).toEqual({ kind: 'skill', name: 'deploy', document: '', error: '' });
    });

    it('un échec de chargement le dit sur la ligne', () => {
      const blocks = groupParts([skillPart({ form: 'load', name: 'backup', error: 'skill introuvable' })]);
      expect(blocks[0]).toEqual({ kind: 'skill', name: 'backup', document: '', error: 'skill introuvable' });
    });

    it('un raisonnement en attente devant une ligne de skill sort du groupe, avant elle', () => {
      const blocks = groupParts([
        scriptPart(scriptData()),
        { type: 'reasoning', id: 'r', text: 'je charge' },
        skillPart({ form: 'load', name: 'deploy' }),
      ]);
      expect(blocks.map((b) => b.kind)).toEqual(['activity', 'reasoning', 'skill']);
    });
  });

  // Scenario: inspection visible (chatRender.sdd, 0.2.0) — `describeStep` rend
  // `inspection: true` pour une partie `data-script` dont `data.inspection`
  // vaut exactement `true` ; un pas ordinaire (script sans la clé, résumé
  // d'outil, skill) ne la porte pas. La marque n'est jamais inventée.
  describe('inspection visible (describeStep)', () => {
    it("un data-script avec data.inspection === true rend inspection: true ; un pas ordinaire non", () => {
      const inspection = describeStep(scriptPart(scriptData({ inspection: true })));
      expect(inspection.inspection).toBe(true);

      const ordinaire = describeStep(scriptPart(scriptData()));
      expect(ordinaire.inspection).toBe(false);

      // La marque n'est vraie que si la clé vaut exactement `true`.
      const bidon = describeStep(scriptPart(scriptData({ inspection: 'true' })));
      expect(bidon.inspection).toBe(false);

      // Les autres pas ne portent pas la marque (outil seul, skill).
      expect(
        describeStep(toolSummaryPart({ tool: 'grep', call_id: 'c1', has_result: true })).inspection,
      ).toBe(false);
      expect(describeStep(skillPart({ form: 'search', query: 'x' })).inspection).toBe(false);

      // Défensif : une partie malformée ne lève jamais d'exception.
      expect(() => describeStep(null)).not.toThrow();
      expect(describeStep(null).inspection).toBe(false);
    });
  });

  // Scenario: carte de sous-agent (chatRender.sdd, 0.2.0) — une partie
  // `data-subagent` (miryad-core 0.13.0) produit une CARTE HORS du bloc
  // d'activité : un bloc `subagent` propre, jamais replié dans un groupe
  // d'étapes. Elle porte le nom de l'agent, son état et la durée quand le run
  // est terminé (`durationMs` non nul) ; en cours, `durationMs` vaut `null`.
  describe('carte de sous-agent (groupParts)', () => {
    it("une partie data-subagent produit une carte hors du bloc d'activité", () => {
      const blocks = groupParts([
        subagentPart({
          run: 'run-1',
          session: 's-run-1',
          agent: 'sub_validation',
          state: 'running',
          durationMs: null,
        }),
      ]);
      expect(blocks).toHaveLength(1);
      expect(blocks[0]).toEqual({
        kind: 'subagent',
        run: 'run-1',
        session: 's-run-1',
        agent: 'sub_validation',
        state: 'running',
        durationMs: null,
      });
    });

    it('la carte est terminée : elle porte la durée et se range entre deux activités', () => {
      const blocks = groupParts([
        scriptPart(scriptData({ duration_ms: 10 })),
        subagentPart({
          run: 'run-1',
          session: 's-run-1',
          agent: 'sub_validation',
          state: 'valid',
          durationMs: 12000,
        }),
        scriptPart(scriptData({ duration_ms: 20 })),
      ]);
      // La carte coupe le groupe : elle est hors du bloc d'activité.
      expect(blocks.map((b) => b.kind)).toEqual(['activity', 'subagent', 'activity']);
      expect(blocks[1]).toEqual({
        kind: 'subagent',
        run: 'run-1',
        session: 's-run-1',
        agent: 'sub_validation',
        state: 'valid',
        durationMs: 12000,
      });
    });

    it('les états finaux passent tels quels (valid, failed, cancelled, interrupted)', () => {
      for (const state of ['valid', 'failed', 'cancelled', 'interrupted']) {
        const blocks = groupParts([
          subagentPart({ run: 'r', session: 's', agent: 'a', state, durationMs: 5 }),
        ]);
        expect(blocks[0]).toMatchObject({ kind: 'subagent', state });
      }
    });

    it('partie data-subagent malformée : aucune exception, carte vide', () => {
      expect(() => groupParts([{ type: 'data-subagent', id: 'x' }])).not.toThrow();
      const blocks = groupParts([{ type: 'data-subagent', id: 'x' }]);
      expect(blocks[0]).toEqual({
        kind: 'subagent',
        run: '',
        session: '',
        agent: '',
        state: '',
        durationMs: null,
      });
    });
  });
});