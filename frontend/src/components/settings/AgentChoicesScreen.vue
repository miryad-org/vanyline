<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import {
  createProjectContext,
  getAgentChoices,
  listAgentOptions,
  listContextOptions,
  listProjectContexts,
  listProjectNames,
  putAgentChoice,
  removeProjectContext,
  updateProjectContext,
  type AgentChoices,
  type AgentSlot,
  type ProjectContextRow,
  type ProjectContextSlot,
} from '../../api/agentChoicesClient';

/** Contrat : ./AgentChoicesScreen.sdd — écran « Projets » de `/settings` : l'agent de
 *  chaque type de session (emplacements `config`, `home`, `project`, `sandbox`), redéfinissable
 *  par projet ; chaque ligne de projet porte aussi, par emplacement, une liste « Contexte »
 *  (Page « Projets », `FR-27`) lue et écrite par la ressource `project-contexts`. Chaque
 *  changement est enregistré (`PUT /api/agent-choices`) ; un refus est affiché tel quel et
 *  la liste revient à la valeur enregistrée. */

/** Agent du catalogue par emplacement (`agent_choices.sdd` `Exposes`). */
const DEFAULT_AGENT: Record<AgentSlot, string> = {
  config: 'G_config',
  home: 'G_home',
  project: 'G_project',
  sandbox: 'G_sandbox',
};

interface ListDef {
  /** Cléstable du choix : `global:<slot>` ou `projet:<p>:<slot>`. */
  key: string;
  /** Libellé affiché. */
  label: string;
  slot: AgentSlot;
  project: string | null;
}

const lists = ref<ListDef[]>([]);
/** Sélection courante par clé (`''` : héritage — première option). */
const selections = ref<Record<string, string>>({});
/** Valeur enregistrée par clé (remue après un PUT accepté ; restaurée après un refus). */
const saved = ref<Record<string, string>>({});
/** Agents proposés par nature (privés + catalogue, sous-agents exclus). */
const agents = ref<{ config: string[]; work: string[] }>({ config: [], work: [] });
/** Contextes attribuables (personnels + catalogue, `AgentChoicesScreen.sdd` Page « Projets »). */
const optionsContextes = ref<string[]>([]);
/** Lignes `project-contexts` de l'appelant, par clé `<projet>:<emplacement>` (Page « Projets »). */
const contextes = ref<Record<string, ProjectContextRow>>({});
const loadError = ref<string | null>(null);
const error = ref<string | null>(null);

/** Groupe « Par défaut » : les quatre listes des emplacements (pas de projet)
 *  (`AgentChoicesScreen.sdd` `Exposes`). */
const defauts = computed(() => lists.value.filter((def) => def.project === null));

/** Groupe « Par projet » : une ligne par projet de l'utilisateur (ordre du serveur), portant
 *  ses deux listes (projet, puis sandbox). Vide sans projet — le groupe n'est alors pas
 *  affiché (`Scenario: aucun projet`). */
const lignesProjet = computed(() => {
  const parNom = new Map<string, ListDef[]>();
  for (const def of lists.value) {
    if (def.project === null) continue;
    const defs = parNom.get(def.project) ?? [];
    defs.push(def);
    parNom.set(def.project, defs);
  }
  return [...parNom].map(([nom, defs]) => ({ nom, defs }));
});

/** Message d'un refus : verbatim serveur (`ApiError` de l'app comme `ResourceError` des
 *  ressources miryad-core portent le message dans `message`). */
function describe(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

/** Nature attendue d'un emplacement (`agent_choices.sdd` `Exposes` : `Config` pour `config`,
 *  `Work` pour les autres). */
function nature(slot: AgentSlot): 'config' | 'work' {
  return slot === 'config' ? 'config' : 'work';
}

function optionsFor(slot: AgentSlot): string[] {
  return agents.value[nature(slot)];
}

/** Ce qui s'applique à la place d'un choix écarté : le défaut de l'utilisateur s'il existe et
 *  reste utilisable, sinon l'agent du catalogue de l'emplacement. */
function fallbackFor(def: ListDef): string {
  const defaut = selections.value[`global:${def.slot}`] ?? '';
  if (defaut !== '' && optionsFor(def.slot).includes(defaut)) return defaut;
  return DEFAULT_AGENT[def.slot];
}

/** Vrai si l'agent choisi pour cette liste n'existe plus (absent des agents proposés). */
function ecarte(def: ListDef): boolean {
  const valeur = selections.value[def.key] ?? '';
  return valeur !== '' && !optionsFor(def.slot).includes(valeur);
}

/** Option étiquetée d'un agent écarté (le nom porté, signalé comme inexistant). */
function ecarteeLabel(valeur: string): string {
  return `${valeur} (n'existe plus)`;
}

/** Étiquette de la première option — l'héritage, nommé (`AgentChoicesScreen.sdd` `Exposes`). */
function heritageLabel(def: ListDef): string {
  if (def.project === null) return `Par défaut (${DEFAULT_AGENT[def.slot]})`;
  const defaut = selections.value[`global:${def.slot}`] ?? '';
  if (defaut !== '' && optionsFor(def.slot).includes(defaut)) {
    return `Mon choix général (${defaut})`;
  }
  return `Par défaut (${DEFAULT_AGENT[def.slot]})`;
}

function savedFor(def: ListDef, choices: AgentChoices): string {
  if (def.project === null) return choices.defaults[def.slot] ?? '';
  return choices.projects[def.project]?.[def.slot as 'project' | 'sandbox'] ?? '';
}

async function charger() {
  try {
    const [choix, projets, configAgents, workAgents, contextesProposes, lignesContextes] =
      await Promise.all([
        getAgentChoices(),
        listProjectNames(),
        listAgentOptions('config'),
        listAgentOptions('work'),
        listContextOptions(),
        listProjectContexts(),
      ]);
    agents.value = { config: configAgents, work: workAgents };
    optionsContextes.value = contextesProposes;

    const defs: ListDef[] = (['config', 'home', 'project', 'sandbox'] as AgentSlot[]).map((slot) => ({
      key: `global:${slot}`,
      label: slot === 'config' ? 'Configuration' : slot === 'home' ? 'Accueil' : slot === 'project' ? 'Projet' : 'Sandbox',
      slot,
      project: null,
    }));
    for (const projet of projets) {
      defs.push(
        { key: `projet:${projet}:project`, label: `Projet de ${projet}`, slot: 'project', project: projet },
        { key: `projet:${projet}:sandbox`, label: `Sandbox de ${projet}`, slot: 'sandbox', project: projet },
      );
    }
    lists.value = defs;

    const sel: Record<string, string> = {};
    const sauve: Record<string, string> = {};
    for (const def of defs) {
      const valeur = savedFor(def, choix);
      sel[def.key] = valeur;
      sauve[def.key] = valeur;
    }
    selections.value = sel;
    saved.value = sauve;

    const ctx: Record<string, ProjectContextRow> = {};
    for (const ligne of lignesContextes) {
      ctx[`${ligne.project}:${ligne.slot}`] = ligne;
    }
    contextes.value = ctx;
  } catch (err) {
    loadError.value = describe(err);
  }
}

/** Enregistre un changement ; un refus est affiché tel quel et la liste revient à la valeur
 *  enregistrée (`Must`). */
async function enregistrer(def: ListDef) {
  error.value = null;
  const agent = selections.value[def.key] ?? '';
  try {
    await putAgentChoice({ slot: def.slot, project: def.project, agent: agent === '' ? null : agent });
    saved.value = { ...saved.value, [def.key]: agent };
  } catch (err) {
    error.value = describe(err);
    selections.value = { ...selections.value, [def.key]: saved.value[def.key] ?? '' };
  }
}

/** Sélection d'une liste : la valeur choisie devient la sélection courante, puis est
 *  enregistrée (`PUT`). */
async function choisir(def: ListDef, event: Event) {
  const valeur = (event.target as HTMLSelectElement).value;
  selections.value = { ...selections.value, [def.key]: valeur };
  await enregistrer(def);
}

/** Clé d'une ligne `project-contexts` : `<projet>:<emplacement>`. */
function contexteKey(project: string | null, slot: AgentSlot): string {
  return `${project ?? ''}:${slot}`;
}

/** Contexte affiché par la liste « Contexte » d'un emplacement : celui de la ligne
 *  `project-contexts` enregistrée, sinon `''` (« aucun »). */
function contextePour(project: string | null, slot: AgentSlot): string {
  return contextes.value[contexteKey(project, slot)]?.context ?? '';
}

/** Écrit le contexte d'un emplacement d'un projet (Page « Projets », ressource
 *  `project-contexts`) : une attribution crée la ligne, un changement la `PUT` (au plus une
 *  ligne par emplacement), « aucun » la supprime. Un refus est affiché tel quel et la liste
 *  revient à la valeur enregistrée — la liste y est liée. */
async function choisirContexte(def: ListDef, event: Event) {
  const projet = def.project;
  // Seuls les emplacements `project` et `sandbox` portent un contexte attribué
  // (`app/src/db/entities/project_contexts.sdd` `Must`).
  if (projet === null || (def.slot !== 'project' && def.slot !== 'sandbox')) return;
  const slot: ProjectContextSlot = def.slot;
  const valeur = (event.target as HTMLSelectElement).value;
  const cle = contexteKey(projet, slot);
  error.value = null;
  const existant = contextes.value[cle];
  try {
    if (valeur === '') {
      if (existant !== undefined) {
        await removeProjectContext(existant.id);
        const restant = { ...contextes.value };
        delete restant[cle];
        contextes.value = restant;
      }
    } else if (existant !== undefined) {
      contextes.value = { ...contextes.value, [cle]: await updateProjectContext(existant.id, valeur) };
    } else {
      contextes.value = { ...contextes.value, [cle]: await createProjectContext(projet, slot, valeur) };
    }
  } catch (err) {
    error.value = describe(err);
  }
}

onMounted(charger);
</script>

<template>
  <section class="agent-choices">
    <h2>Projets</h2>
    <p class="agent-choices__hint">
      Agent de chaque type de conversation. Le changement vaut pour les nouvelles conversations.
    </p>
    <p v-if="loadError" class="agent-choices__error" role="alert">{{ loadError }}</p>

    <template v-else>
      <p v-if="error" class="agent-choices__error" role="alert">{{ error }}</p>

      <section
        class="agent-choices__group"
        data-testid="groupe-defaut"
        aria-labelledby="agent-choices-defaut-titre"
      >
        <h3 id="agent-choices-defaut-titre">Par défaut</h3>
        <div class="agent-choices__defaults">
          <template v-for="def in defauts" :key="def.key">
            <label class="agent-choices__field-label" :for="`agent-choice-${def.key}`">{{ def.label }}</label>
            <select
              :id="`agent-choice-${def.key}`"
              class="agent-choices__select"
              :aria-label="`Agent — ${def.label}`"
              :value="selections[def.key] ?? ''"
              @change="choisir(def, $event)"
            >
              <option value="">{{ heritageLabel(def) }}</option>
              <option
                v-for="nom in optionsFor(def.slot)"
                :key="nom"
                :value="nom"
              >{{ nom }}</option>
              <option
                v-if="ecarte(def)"
                :value="selections[def.key]"
                data-testid="ecarte"
              >{{ ecarteeLabel(selections[def.key] ?? '') }}</option>
            </select>
            <p v-if="ecarte(def)" class="agent-choices__ecarte" role="status">
              L'agent «&nbsp;{{ selections[def.key] }}&nbsp;» n'existe plus —
              {{ fallbackFor(def) }} s'applique à sa place.
            </p>
          </template>
        </div>
      </section>

      <section
        v-if="lignesProjet.length > 0"
        class="agent-choices__group"
        data-testid="groupe-projet"
        aria-labelledby="agent-choices-projet-titre"
      >
        <h3 id="agent-choices-projet-titre">Par projet</h3>
        <table class="agent-choices__table">
          <thead>
            <tr>
              <th></th>
              <th>Conversation de projet</th>
              <th>Conversation de sandbox</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="ligne in lignesProjet" :key="ligne.nom" class="agent-choices__row">
              <th scope="row" class="agent-choices__row-nom">{{ ligne.nom }}</th>
              <td v-for="def in ligne.defs" :key="def.key">
                <label class="agent-choices__cell-label" :for="`agent-choice-${def.key}`">{{ def.label }}</label>
                <select
                  :id="`agent-choice-${def.key}`"
                  class="agent-choices__select"
                  :aria-label="`Agent — ${def.label}`"
                  :value="selections[def.key] ?? ''"
                  @change="choisir(def, $event)"
                >
                  <option value="">{{ heritageLabel(def) }}</option>
                  <option
                    v-for="nom in optionsFor(def.slot)"
                    :key="nom"
                    :value="nom"
                  >{{ nom }}</option>
                  <option
                    v-if="ecarte(def)"
                    :value="selections[def.key]"
                    data-testid="ecarte"
                  >{{ ecarteeLabel(selections[def.key] ?? '') }}</option>
                </select>
                <p v-if="ecarte(def)" class="agent-choices__ecarte" role="status">
                  L'agent «&nbsp;{{ selections[def.key] }}&nbsp;» n'existe plus —
                  {{ fallbackFor(def) }} s'applique à sa place.
                </p>
                <label class="agent-choices__ctx-label" :for="`context-choice-${def.project}-${def.slot}`">
                  Contexte
                </label>
                <select
                  :id="`context-choice-${def.project}-${def.slot}`"
                  class="agent-choices__select"
                  :aria-label="`Contexte — ${def.label}`"
                  :value="contextePour(def.project, def.slot)"
                  @change="choisirContexte(def, $event)"
                >
                  <option value="">Aucun</option>
                  <option
                    v-for="nom in optionsContextes"
                    :key="nom"
                    :value="nom"
                  >{{ nom }}</option>
                </select>
              </td>
            </tr>
          </tbody>
        </table>
      </section>
    </template>
  </section>
</template>

<style scoped>
/* Contrats : layout.sdd (contrôles à var(--ctl-h), jetons de thème) et
   AgentChoicesScreen.sdd (`Must` : style des autres écrans de réglages, utilisable à
   360 px ; `Présentation` : groupes « Par défaut » / « Par projet », libellés alignés,
   listes bordées sur --surface-2, projet en bloc sous 560 px). */
.agent-choices {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 16px;
  max-width: 640px;
  min-width: 0;
}

.agent-choices__hint {
  font-size: 13px;
  color: var(--muted);
  margin: 0;
}

.agent-choices__group {
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
}

.agent-choices__group h3 {
  margin: 0;
  font-size: 14px;
}

/* « Par défaut » : libellés alignés en colonne, listes toutes à la même largeur. */
.agent-choices__defaults {
  display: grid;
  grid-template-columns: max-content minmax(0, 1fr);
  gap: 10px 12px;
  align-items: center;
  min-width: 0;
}

.agent-choices__field-label {
  font-size: 13px;
  min-width: 0;
}

/* Les listes se distinguent du texte : bordure, fond --surface-2, retrait. */
.agent-choices__select {
  width: 100%;
  min-width: 0;
  max-width: 100%;
  min-height: var(--ctl-h);
  padding: 0 8px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--surface-2);
  color: var(--text);
  font: inherit;
  font-size: 13px;
}

.agent-choices__ecarte {
  grid-column: 1 / -1;
  color: var(--muted);
  font-size: 12px;
  margin: 0;
}

/* Liste « Contexte » d'un emplacement de projet (Page « Projets ») : sous la liste d'agent
   de la même cellule, avec son libellé. */
.agent-choices__ctx-label {
  display: block;
  color: var(--muted);
  font-size: 12px;
  margin: 6px 0 2px;
}

/* « Par projet » : tableau, une ligne par projet. */
.agent-choices__table {
  width: 100%;
  border-collapse: collapse;
  font-size: 13px;
}

.agent-choices__table th,
.agent-choices__table td {
  text-align: left;
  padding: 6px 8px;
  vertical-align: middle;
  min-width: 0;
}

.agent-choices__table thead th {
  color: var(--muted);
  font-size: 12px;
  font-weight: 600;
  border-bottom: 1px solid var(--border);
}

.agent-choices__row-nom {
  font-weight: 600;
}

/* Libellé de chaque liste : caché au-dessus de 560 px (les en-têtes de colonnes le
   portent), affiché quand le projet devient un bloc. */
.agent-choices__cell-label {
  display: none;
}

/* Sous 560 px, chaque projet devient un bloc : nom en titre, les deux listes empilées
   avec leur libellé (`Must` `Présentation`). */
@media (max-width: 559.98px) {
  .agent-choices__table thead {
    display: none;
  }

  .agent-choices__table,
  .agent-choices__table tbody,
  .agent-choices__table tr,
  .agent-choices__table th,
  .agent-choices__table td {
    display: block;
    width: 100%;
  }

  .agent-choices__table tr {
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 8px;
    margin-bottom: 10px;
  }

  .agent-choices__row-nom {
    margin-bottom: 6px;
  }

  .agent-choices__table td {
    padding: 0;
    margin-bottom: 8px;
  }

  .agent-choices__table td:last-child {
    margin-bottom: 0;
  }

  .agent-choices__cell-label {
    display: block;
    color: var(--muted);
    margin-bottom: 2px;
  }
}

.agent-choices__error {
  color: var(--err);
  font-size: 13px;
  margin: 0;
}
</style>