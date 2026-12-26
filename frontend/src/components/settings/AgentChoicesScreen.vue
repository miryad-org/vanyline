<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { ApiError } from '../../api/client';
import {
  getAgentChoices,
  listAgentOptions,
  listProjectNames,
  putAgentChoice,
  type AgentChoices,
  type AgentSlot,
} from '../../api/agentChoicesClient';

/** Contrat : ./AgentChoicesScreen.sdd — écran « Mes agents » de `/settings` : l'agent de
 *  chaque type de session (emplacements `config`, `home`, `project`, `sandbox`), redéfinissable
 *  par projet. Chaque changement est enregistré (`PUT /api/agent-choices`) ; un refus est
 *  affiché tel quel et la liste revient à la valeur enregistrée. */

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
const loadError = ref<string | null>(null);
const error = ref<string | null>(null);

function describe(err: unknown): string {
  return err instanceof ApiError ? err.message : String(err);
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
    const [choix, projets, configAgents, workAgents] = await Promise.all([
      getAgentChoices(),
      listProjectNames(),
      listAgentOptions('config'),
      listAgentOptions('work'),
    ]);
    agents.value = { config: configAgents, work: workAgents };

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

onMounted(charger);
</script>

<template>
  <section class="agent-choices">
    <h2>Mes agents</h2>
    <p class="agent-choices__hint">
      Agent de chaque type de conversation. Le changement vaut pour les nouvelles conversations.
    </p>
    <p v-if="loadError" class="agent-choices__error" role="alert">{{ loadError }}</p>

    <template v-else>
      <p v-if="error" class="agent-choices__error" role="alert">{{ error }}</p>

      <div v-for="def in lists" :key="def.key" class="agent-choices__field">
        <label>
          <span>{{ def.label }}</span>
          <select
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
        </label>
        <p v-if="ecarte(def)" class="agent-choices__ecarte" role="status">
          L'agent «&nbsp;{{ selections[def.key] }}&nbsp;» n'existe plus —
          {{ fallbackFor(def) }} s'applique à sa place.
        </p>
      </div>
    </template>
  </section>
</template>

<style scoped>
/* Contrats : layout.sdd (contrôles à var(--ctl-h), jetons de thème) et
   AgentChoicesScreen.sdd (`Must` : style des autres écrans de réglages, utilisable à 360 px). */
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

.agent-choices__field {
  display: flex;
  flex-direction: column;
  gap: 4px;
  font-size: 13px;
  min-width: 0;
}

.agent-choices__field select {
  min-height: var(--ctl-h);
  max-width: 100%;
  min-width: 0;
}

.agent-choices__error {
  color: var(--err);
  font-size: 13px;
  margin: 0;
}

.agent-choices__ecarte {
  color: var(--muted);
  font-size: 12px;
  margin: 0;
}
</style>