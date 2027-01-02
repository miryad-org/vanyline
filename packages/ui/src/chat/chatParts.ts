/** Logique pure du rendu des parties d'un message (`chatRender.sdd`) :
 *  regroupement des parties en blocs, description des pas d'activité,
 *  formatage des corps, résumé d'activité. Aucun composant, aucun DOM, aucune
 *  couleur : la présentation appartient aux composants de `chatRender.sdd`.
 *  Total : toute partie, même malformée, ne lève jamais d'exception. */

/** Un pas d'activité : une partie `data-script` (script et appels MCP), une
 *  partie `data-tool_call_summary` (ligne de résumé d'un outil) ou une partie
 *  `data-skill` de forme `search`/`list` (`chat.sdd`, Scenario
 *  `recherche de skill`). */
export interface ActivityStep {
  /** Fonctions appelées jointes par « , », à défaut le nom de l'outil, à
   *  défaut « Script » (`chatRender.sdd` — l'agent n'est jamais le libellé). */
  label: string;
  /** L'agent quand il existe et diffère du libellé (rendu en `--muted`),
   *  sinon une chaîne vide. */
  detail: string;
  /** Durée du pas en millisecondes (0 quand elle est inconnue). */
  durationMs: number;
  /** Vrai si le pas s'est terminé en erreur (`error` de `data-script`). */
  failed: boolean;
  /** L'erreur si le pas a échoué, sinon le résultat — affiché en texte brut,
   *  jamais interprété comme HTML ni markdown (`chatRender.sdd`). */
  body: string;
  /** Le source du script exécuté (`data.script`), chaîne vide s'il est absent
   *  (journal ancien, appel d'outil seul) — affiché en texte brut, jamais
   *  interprété comme HTML ni markdown (`chatRender.sdd`). */
  script: string;
  /** Vrai si le source a perdu des caractères à la borne de l'amont
   *  (`data.script_truncated === true`) : le détail ajoute « … source tronqué ». */
  scriptTruncated: boolean;
  /** Vrai si `script` ou `body` est non vide (`chatRender.sdd`,
   *  `pas_repris_sans_detail`) : un pas sans détail (reprise d'une session :
   *  la route d'historique ne rend que des `tool_call_summary`, DEC-30) affiche
   *  « détail non conservé » au lieu du bouton « Voir le détail ». */
  hasDetail: boolean;
  /** Vrai si le pas est un script d'INSPECTION (`data.inspection === true`,
   *  `chatRender.sdd`, Scenario `inspection visible`) : il décrit les outils,
   *  n'exécute rien. La marque n'est jamais inventée : une autre valeur que le
   *  booléen `true` (chaîne, nombre, absence) donne `false`. */
  inspection: boolean;
}

/** Un raisonnement RANGÉ dans un groupe d'activité (`chatRender.sdd`,
 *  Scenario `étapes regroupées pour de bon`) : un pas de type raisonnement,
 *  à sa place chronologique, replié sous « Raisonnement ». Ce n'est PAS un
 *  pas — il ne compte pas dans « N étapes » (`summarizeActivity`). */
export interface ActivityReasoning {
  /** Discriminant : un pas de type raisonnement. */
  kind: 'reasoning';
  /** Le texte du raisonnement, en texte brut. */
  text: string;
  /** Vrai tant que le raisonnement est en cours de flux. */
  streaming: boolean;
  /** Durée du raisonnement en ms, ou `null` quand elle est inconnue
   *  (`lymailleTransport.sdd`, Must « Durée du raisonnement », 0.2.0) : au
   *  direct, mesurée entre le premier `reasoning_delta` et le premier autre
   *  morceau du tour ; à la relecture, somme des `duration_ms` des fragments
   *  regroupés. Portée par la partie dans son `providerMetadata`. */
  durationMs: number | null;
}

/** Une entrée d'un groupe d'activité : un pas réel (`ActivityStep`) ou un
 *  raisonnement rangé dans le groupe (`ActivityReasoning`). */
export type ActivityEntry = ActivityStep | ActivityReasoning;

/** Vrai si l'entrée est un raisonnement rangé dans un groupe (et non un
 *  pas) : les raisonnements ne comptent pas dans « N étapes »
 *  (`chatRender.sdd`, Scenario `étapes regroupées pour de bon`). */
export function isActivityReasoning(entry: ActivityEntry): entry is ActivityReasoning {
  return 'kind' in entry && entry.kind === 'reasoning';
}

/** Bloc produit par `groupParts` à partir des parties d'un message assistant,
 *  dans l'ordre des parties. */
export type ChatBlock =
  | { kind: 'text'; text: string }
  | {
      kind: 'reasoning';
      text: string;
      streaming: boolean;
      /** Durée du raisonnement en ms, ou `null` quand elle est inconnue
       *  (`lymailleTransport.sdd`, Must « Durée du raisonnement », 0.2.0) —
       *  lue du `providerMetadata` de la partie. */
      durationMs: number | null;
    }
  | { kind: 'activity'; steps: ActivityEntry[] }
  | { kind: 'notice'; text: string }
  | { kind: 'unavailable'; server: string; reason: string }
  /** Ligne de séparation d'un chargement de skill (`chat.sdd`, Scenario
   *  `chargement de skill`) : le nom du skill centré, le document demandé
   *  s'il y en a un, l'échec de chargement dit sur la ligne (`error`, chaîne
   *  vide s'il n'y en a pas). Jamais repliée dans un groupe d'activité. */
  | { kind: 'skill'; name: string; document: string; error: string }
  /** Carte d'un sous-agent (`chatRender.sdd`, Scenario `carte de sous-agent`,
   *  tâche 0.2.0) : une partie `data-subagent` du flux lymaille. HORS du bloc
   *  d'activité — elle coupe le groupe, comme une ligne de chargement de
   *  skill. `state` : `running`, puis un état final (`valid`, `failed`,
   *  `cancelled`) ou `interrupted` ; `durationMs` vaut `null` tant que le run
   *  est en cours ou que la durée est inconnue. */
  | {
      kind: 'subagent';
      run: string;
      session: string;
      agent: string;
      state: string;
      durationMs: number | null;
    };

/** Corps d'un pas après formatage : le texte (ré-indenté s'il est un JSON
 *  valide) et le drapeau de troncature — le composant ajoute « … tronqué ». */
export interface FormattedBody {
  text: string;
  truncated: boolean;
}

/** Lit `value` comme un objet simple : tout le reste donne `{}` (défensif,
 *  `chatRender.sdd` — parties_malformees). */
function asRecord(value: unknown): Record<string, unknown> {
  return value !== null && typeof value === 'object' ? (value as Record<string, unknown>) : {};
}

/** Champ texte défensif : tout ce qui n'est pas une chaîne donne ''. */
function str(value: unknown): string {
  return typeof value === 'string' ? value : '';
}

/** Champ numérique défensif : tout ce qui n'est pas un nombre fini donne 0. */
function finiteNumber(value: unknown): number {
  return typeof value === 'number' && Number.isFinite(value) ? value : 0;
}

/** Champ `type` d'une partie, défensif : tout le reste donne '' (partie
 *  inconnue — `chatRender.sdd`, ignorée par `groupParts`). */
function partType(part: unknown): string {
  return str(asRecord(part).type);
}

/** Champ `data` d'une partie `data-*`, défensif : `{}` si absent ou malformé. */
function partData(part: unknown): Record<string, unknown> {
  return asRecord(asRecord(part).data);
}

/** Durée du raisonnement d'une partie `reasoning`, en ms, ou `null` si elle
 *  est inconnue (`lymailleTransport.sdd`, Must « Durée du raisonnement »,
 *  0.2.0) : la durée voyage dans le `providerMetadata` de la partie — au
 *  direct, fusionné depuis le morceau `reasoning-end` par l'AI SDK ; à la
 *  relecture, posé par `historyToAssistantParts` (somme des `duration_ms`
 *  des fragments regroupés). Défensif : toute forme malformée (métadonnées
 *  absentes, durée non numérique ou négative) donne `null`, jamais une
 *  exception ni une durée inventée. */
function reasoningDurationOf(part: Record<string, unknown>): number | null {
  const vanyline = asRecord(asRecord(part.providerMetadata).vanyline);
  const duration = vanyline.duration_ms;
  return typeof duration === 'number' && Number.isFinite(duration) && duration >= 0
    ? duration
    : null;
}

/** Regroupe les parties d'un message en blocs (`chatRender.sdd`) : les
 *  parties `data-script` et `data-tool_call_summary` forment un bloc
 *  `activity` (un tour qui appelle huit fois un outil montre une activité,
 *  pas huit lignes). Les règles du Scenario `étapes regroupées pour de bon`
 *  remplacent « toute autre partie interrompt le groupe » : les parties
 *  invisibles (types inconnus — `data-token_usage`, `data-title_changed`, …)
 *  et un texte vide ne coupent PAS le groupe ; un raisonnement situé entre
 *  deux étapes est RANGÉ dans le groupe, à sa place chronologique (un pas de
 *  type raisonnement) ; un texte non vide, une notice ou un serveur
 *  indisponible coupent le groupe ; un raisonnement qui précède la première
 *  étape ou suit la dernière reste hors du groupe. Une partie inconnue est
 *  ignorée ; une partie malformée donne un bloc vide, jamais une exception.
 *  Les parties `data-skill` (`chat.sdd`, Scenario 0.1.1) : les formes
 *  `search` et `list` sont des ÉTAPES du groupe d'activité ; la forme `load`
 *  est une LIGNE DE SÉPARATION (bloc `skill`) qui coupe le groupe — jamais
 *  repliée dans un groupe, entre ce qui précède et ce qui suit. Les parties
 *  `data-subagent` (`chatRender.sdd`, Scenario `carte de sous-agent`) sont
 *  des CARTES (bloc `subagent`) qui coupent elles aussi le groupe : un
 *  sous-agent est hors du bloc d'activité. */
export function groupParts(parts: readonly unknown[]): ChatBlock[] {
  const blocks: ChatBlock[] = [];
  /** Le groupe d'activité en cours, ou `null` hors groupe : les parties
   *  `data-script` et `data-tool_call_summary` y sont joints. */
  let group: ActivityEntry[] | null = null;
  /** Raisonnements vus alors que le groupe était ouvert : ils rejoignent le
   *  groupe à leur place chronologique si un pas suit ; sinon (partie
   *  coupante ou fin des parties) ils restent hors du groupe, en blocs
   *  propres (Scenario `étapes regroupées pour de bon`). */
  let pending: ActivityReasoning[] = [];

  /** Les raisonnements en attente sortent du groupe, avant la partie qui le
   *  a interrompu (ou après la dernière étape). */
  function releasePending(): void {
    for (const entry of pending) {
      blocks.push({
        kind: 'reasoning',
        text: entry.text,
        streaming: entry.streaming,
        durationMs: entry.durationMs,
      });
    }
    pending = [];
  }

  for (const part of parts) {
    const type = partType(part);
    if (type === 'data-script' || type === 'data-tool_call_summary') {
      if (group === null) {
        group = [];
        blocks.push({ kind: 'activity', steps: group });
      }
      // Les raisonnements en attente rejoignent le groupe avant ce pas.
      for (const entry of pending) group.push(entry);
      pending = [];
      group.push(describeStep(part));
      continue;
    }
    if (type === 'data-skill') {
      const d = partData(part);
      if (str(d.form) === 'load') {
        // Chargement de skill (`chat.sdd`, Scenario `chargement de skill`) :
        // une LIGNE DE SÉPARATION, jamais repliée dans un groupe — elle coupe
        // le groupe en cours et est entre ce qui précède et ce qui suit ; les
        // raisonnements en attente sortent du groupe, avant elle.
        releasePending();
        group = null;
        blocks.push({ kind: 'skill', name: str(d.name), document: str(d.document), error: str(d.error) });
        continue;
      }
      // Recherche ou liste (`chat.sdd`, Scenario `recherche de skill`) : une
      // ÉTAPE du groupe d'activité, comme un script.
      if (group === null) {
        group = [];
        blocks.push({ kind: 'activity', steps: group });
      }
      for (const entry of pending) group.push(entry);
      pending = [];
      group.push(describeStep(part));
      continue;
    }
    if (type === 'data-subagent') {
      // Carte d'un sous-agent (`chatRender.sdd`, Scenario `carte de sous-agent`) :
      // un bloc PROPRE, jamais replié dans un groupe d'activité — comme une
      // ligne de chargement de skill, elle coupe le groupe en cours ; les
      // raisonnements en attente sortent du groupe, avant elle. Défensif :
      // toute partie malformée donne une carte vide, jamais une exception.
      releasePending();
      group = null;
      const d = partData(part);
      const duration = d.durationMs;
      blocks.push({
        kind: 'subagent',
        run: str(d.run),
        session: str(d.session),
        agent: str(d.agent),
        state: str(d.state),
        durationMs:
          typeof duration === 'number' && Number.isFinite(duration) ? duration : null,
      });
      continue;
    }
    if (type === 'reasoning') {
      const p = asRecord(part);
      const durationMs = reasoningDurationOf(p);
      if (group !== null) {
        // Un raisonnement entre deux étapes : rangé DANS le groupe, à sa
        // place chronologique — pas de type raisonnement, pas un pas.
        pending.push({
          kind: 'reasoning',
          text: str(p.text),
          streaming: p.state === 'streaming',
          durationMs,
        });
        continue;
      }
      // Hors groupe (avant la première étape, après la dernière) : bloc propre.
      blocks.push({
        kind: 'reasoning',
        text: str(p.text),
        streaming: p.state === 'streaming',
        durationMs,
      });
      continue;
    }
    if (type === 'text') {
      const text = str(asRecord(part).text);
      // Un texte VIDE est invisible : il ne coupe pas le groupe et ne produit
      // pas de bloc (Scenario `étapes regroupées pour de bon`).
      if (text.trim() === '') continue;
      // Un texte non vide coupe le groupe.
      releasePending();
      group = null;
      blocks.push({ kind: 'text', text });
      continue;
    }
    if (type === 'data-notice') {
      releasePending();
      group = null;
      blocks.push({ kind: 'notice', text: str(partData(part).text) });
      continue;
    }
    if (type === 'data-tool_unavailable') {
      releasePending();
      group = null;
      const d = partData(part);
      blocks.push({ kind: 'unavailable', server: str(d.server), reason: str(d.reason) });
      continue;
    }
    // Partie inconnue (`data-token_usage`, `data-title_changed`, toute autre) :
    // invisible — ignorée, elle ne coupe PAS le groupe.
  }
  // Un raisonnement qui suit la dernière étape reste hors du groupe.
  releasePending();
  return blocks;
}

/** Libellé d'une étape skill (`chat.sdd`, Scenario `recherche de skill`) : la
 *  requête (`search`), « liste des skills » (`list`). Repli défensif pour une
 *  forme inattendue (requête, puis nom, puis « Skill ») : l'étape montre la
 *  recherche, jamais l'agent — et jamais d'exception. */
function skillLabel(form: string, query: string, name: string): string {
  if (form === 'list') return 'liste des skills';
  if (form === 'search') return query !== '' ? query : 'Recherche';
  return query !== '' ? query : name !== '' ? name : 'Skill';
}

/** Décrit un pas d'activité à partir d'une partie `data-skill`
 *  (`chat.sdd`, Scenario `recherche de skill`) : libellé = la requête
 *  (`search`) ou « liste des skills » (`list`) ; corps = l'erreur, sinon le
 *  résultat ; un appel de skill n'a ni source ni durée. Un échec est marqué
 *  (`failed`), son texte visible comme celui d'un script. */
function describeSkillStep(d: Record<string, unknown>, form: string): ActivityStep {
  const agent = str(d.agent);
  const label = skillLabel(form, str(d.query), str(d.name));
  const error = str(d.error);
  const body = error !== '' ? error : str(d.result);
  return {
    label,
    // L'agent n'est un détail que s'il existe et qu'il n'est pas le libellé.
    detail: agent !== '' && agent !== label ? agent : '',
    // Un appel de skill ne porte pas de durée (l'événement n'en a pas).
    durationMs: 0,
    failed: error !== '',
    body,
    script: '',
    scriptTruncated: false,
    // Le résultat (ou l'erreur) est le détail de l'étape.
    hasDetail: body !== '',
    // Un appel de skill n'est jamais un script d'inspection.
    inspection: false,
  };
}

/** Décrit un pas d'activité à partir d'une partie `data-script`,
 *  `data-tool_call_summary` ou `data-skill` (`chatRender.sdd`,
 *  `chat.sdd` Scenario `recherche de skill`) : `label` = fonctions appelées
 *  jointes par « , », à défaut le nom de l'outil, à défaut « Script » ;
 *  `detail` = l'agent quand il existe et diffère du libellé ; `failed` si
 *  `error` ; `body` = l'erreur, sinon le résultat ; `script` = le source du
 *  script (`data.script`, chaîne vide s'il est absent), `scriptTruncated` =
 *  `data.script_truncated === true`, `hasDetail` = `script` ou `body` non
 *  vide et `inspection` = `data.inspection === true` (script d'inspection :
 *  il décrit les outils, n'exécute rien — Scenario `inspection visible`).
 *  L'agent n'est JAMAIS le libellé quand des
 *  fonctions ou un outil sont connus (`chatRender.sdd`). */
export function describeStep(part: unknown): ActivityStep {
  const d = partData(part);
  // Partie `data-skill` (`chat.sdd`, Scenario `recherche de skill`) : ses pas
  // portent la forme réellement exécutée ; les parties `data-script` et
  // `data-tool_call_summary` n'ont pas de champ `form`.
  const form = str(d.form);
  if (form !== '') return describeSkillStep(d, form);
  const agent = str(d.agent);
  const tool = str(d.tool);
  const error = str(d.error);
  const calls = Array.isArray(d.calls)
    ? d.calls.map((call) => str(asRecord(call).function)).filter((name) => name !== '')
    : [];

  const label = calls.length > 0 ? calls.join(', ') : tool !== '' ? tool : 'Script';
  const script = str(d.script);
  const body = error !== '' ? error : str(d.result);
  return {
    label,
    // L'agent n'est un détail que s'il existe et qu'il n'est pas le libellé.
    detail: agent !== '' && agent !== label ? agent : '',
    durationMs: finiteNumber(d.duration_ms),
    failed: error !== '',
    body,
    // Journal ancien (partie sans ces champs) : '' / false, sans exception.
    script,
    scriptTruncated: d.script_truncated === true,
    // `script` ou `body` non vide : le détail est conservé (chatRender.sdd,
    // `pas_repris_sans_detail`).
    hasDetail: script !== '' || body !== '',
    // Script d'INSPECTION (`chatRender.sdd`, Scenario `inspection visible`) :
    // la marque n'est vraie que si la clé vaut exactement `true` — elle décrit
    // les outils, n'exécute rien. Jamais inventée (chaîne, nombre, absence).
    inspection: d.inspection === true,
  };
}

/** Formate le corps d'un pas (`chatRender.sdd`) : un JSON valide est
 *  ré-indenté (2 espaces), sinon le texte est tel quel ; au-delà de `limit`
 *  caractères il est coupé et `truncated` est vrai (le composant ajoute
 *  « … tronqué »). Jamais d'exception : un JSON invalide reste tel quel. */
export function formatBody(text: string, limit: number = 4000): FormattedBody {
  let formatted = text;
  try {
    formatted = JSON.stringify(JSON.parse(text), null, 2);
  } catch {
    // JSON invalide (ou vide) : le texte est laissé tel quel.
  }
  if (formatted.length > limit) {
    return { text: formatted.slice(0, limit), truncated: true };
  }
  return { text: formatted, truncated: false };
}

/** Durée totale d'une activité : « 155 ms » jusqu'à 1000 ms compris,
 *  « 1,2 s » au-delà (une décimale, séparateur décimal français). */
function formatDuration(ms: number): string {
  if (ms >= 1000) return `${(ms / 1000).toFixed(1).replace('.', ',')} s`;
  return `${ms} ms`;
}

/** Résume une activité (`chatRender.sdd`) : « N étape(s) · <durée totale> »,
 *  suivi de « ⚠ échec » si un pas a échoué. Les raisonnements rangés dans le
 *  groupe (Scenario `étapes regroupées pour de bon`) ne comptent PAS dans
 *  « N étape(s) ». */
export function summarizeActivity(steps: readonly ActivityEntry[]): string {
  const realSteps = steps.filter((entry): entry is ActivityStep => !isActivityReasoning(entry));
  const count = realSteps.length;
  const totalMs = realSteps.reduce((total, step) => total + finiteNumber(step.durationMs), 0);
  const failed = realSteps.some((step) => step.failed);
  const label = `${count} ${count === 1 ? 'étape' : 'étapes'}`;
  // Total nul : durée inconnue (relecture d'historique), rien à afficher.
  const summary = totalMs === 0 ? label : `${label} · ${formatDuration(totalMs)}`;
  return failed ? `${summary} ⚠ échec` : summary;
}

/** Libellé du bloc « Raisonnement » (`lymailleTransport.sdd`, Must « Durée du
 *  raisonnement », 0.2.0) : « Raisonnement · 3,2 s » — une décimale,
 *  séparateur décimal français — en deçà de 10 s ; « Raisonnement · 12 s »
 *  au-delà de 10 s ; « Raisonnement · 2 min 05 » au-delà d'une minute ;
 *  « Raisonnement » seul sans durée connue (`null` — durée inconnue, jamais
 *  inventée). */
export function reasoningSummary(durationMs: number | null): string {
  if (durationMs === null) return 'Raisonnement';
  if (durationMs > 60_000) {
    const minutes = Math.floor(durationMs / 60_000);
    const seconds = Math.floor((durationMs % 60_000) / 1_000);
    return `Raisonnement · ${minutes} min ${String(seconds).padStart(2, '0')}`;
  }
  if (durationMs > 10_000) {
    return `Raisonnement · ${Math.floor(durationMs / 1_000)} s`;
  }
  return `Raisonnement · ${(durationMs / 1_000).toFixed(1).replace('.', ',')} s`;
}