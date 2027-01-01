<script setup lang="ts">
import { onMounted, ref } from 'vue';
import {
  createAcpAgent,
  deleteAcpAgent,
  listAcpAgents,
  type AcpAgent,
} from '../../api/acpAgentsClient';

/** Contrat : ./AcpAgentsScreen.sdd — écran « Agents externes » de `/settings` :
 *  l'utilisateur déclare les commandes d'agents ACP lancées dans ses sandboxes
 *  (`app/src/api/acp_agents.sdd`). La liste (nom, commande), un formulaire
 *  (nom, commande, arguments un par ligne, variables `NOM=valeur` une par ligne,
 *  case « Outils natifs » cochée par défaut — `FR-11`), la suppression avec
 *  confirmation, et un bouton « Modèle Claude » qui préremplit `claude` /
 *  `claude-agent-acp` (`dsd/app/acp.md`, DEC-5). Un refus du serveur est montré
 *  tel quel, sans perdre la saisie. */

/** Les déclarations de l'appelant (ordre du serveur). */
const agents = ref<AcpAgent[]>([]);
const loadError = ref<string | null>(null);
const error = ref<string | null>(null);

/** Formulaire de déclaration : nom, commande, arguments un par ligne, variables
 *  `NOM=valeur` une par ligne, outils natifs (cochés par défaut — `FR-11`). */
const form = ref({ name: '', command: '', args: '', env: '', nativeTools: true });

/** Ligne en attente de confirmation de suppression (`null` : aucune). */
const confirming = ref<number | null>(null);

/** Message d'un refus : verbatim serveur (`ApiError` porte le message de
 *  l'app — `VNL-APP-ACP-…`, le champ est nommé). */
function describe(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

/** Lignes d'un texte : trims, vides retirées (un argument, ou une variable
 *  `NOM=valeur`, par ligne). */
function lignes(texte: string): string[] {
  return texte
    .split('\n')
    .map((ligne) => ligne.trim())
    .filter((ligne) => ligne !== '');
}

/** Variables `NOM=valeur` : coupure sur le premier `=` ; la valeur est telle
 *  quelle. Une ligne sans `=` ne forme pas une variable. Le serveur valide les
 *  noms (`[A-Za-z_][A-Za-z0-9_]*`, secrets refusés — `acp_agents.sdd` `Must`) :
 *  un refus 422 est montré tel quel, sans perdre la saisie. */
function variables(texte: string): Record<string, string> {
  const env: Record<string, string> = {};
  for (const ligne of lignes(texte)) {
    const sep = ligne.indexOf('=');
    if (sep < 0) continue;
    env[ligne.slice(0, sep).trim()] = ligne.slice(sep + 1);
  }
  return env;
}

async function charger(): Promise<void> {
  try {
    agents.value = await listAcpAgents();
    loadError.value = null;
  } catch (err) {
    loadError.value = describe(err);
  }
}

/** « Modèle Claude » : préremplit nom et commande (`claude` /
 *  `claude-agent-acp`). Arguments, variables et outils natifs restent tels
 *  quels — la case « Outils natifs » est cochée par défaut. */
function modeleClaude(): void {
  form.value = { ...form.value, name: 'claude', command: 'claude-agent-acp' };
}

/** Enregistre la déclaration (`POST /api/acp-agents`) puis recharge la liste.
 *  Un refus est montré tel quel, sans perdre la saisie (`Must`). */
async function enregistrer(): Promise<void> {
  error.value = null;
  try {
    await createAcpAgent({
      name: form.value.name,
      command: form.value.command,
      args: lignes(form.value.args),
      env: variables(form.value.env),
      nativeTools: form.value.nativeTools,
    });
    form.value = { name: '', command: '', args: '', env: '', nativeTools: true };
    await charger();
  } catch (err) {
    error.value = describe(err);
  }
}

/** Suppression avec confirmation : un premier clic demande confirmation, la
 *  confirmation supprime (`DELETE /api/acp-agents/{id}`, 204) puis recharge la
 *  liste. Un refus est montré tel quel. */
function demanderSuppression(agent: AcpAgent): void {
  confirming.value = agent.id;
}

function annulerSuppression(): void {
  confirming.value = null;
}

async function confirmerSuppression(agent: AcpAgent): Promise<void> {
  error.value = null;
  try {
    await deleteAcpAgent(agent.id);
    confirming.value = null;
    await charger();
  } catch (err) {
    error.value = describe(err);
  }
}

onMounted(charger);
</script>

<template>
  <section class="acp-agents">
    <h2>Agents externes</h2>
    <p class="acp-agents__hint">
      Les clients s'installent et s'authentifient dans le home depuis le terminal
      d'une sandbox avec une toolchain node :
      <code class="acp-agents__code">npm install -g --prefix ~/.npm-global @agentclientprotocol/claude-agent-acp</code>.
      Les secrets ne se déclarent pas ici.
    </p>
    <p v-if="loadError" class="acp-agents__error" role="alert">{{ loadError }}</p>

    <template v-else>
      <p v-if="error" class="acp-agents__error" role="alert">{{ error }}</p>

      <ul v-if="agents.length > 0" class="acp-agents__liste">
        <li
          v-for="agent in agents"
          :key="agent.id"
          class="acp-agents__ligne"
          data-testid="acp-agent-row"
        >
          <span class="acp-agents__nom">{{ agent.name }}</span>
          <code class="acp-agents__commande">{{ agent.command }}</code>
          <template v-if="confirming === agent.id">
            <span class="acp-agents__confirmation" role="alert">Supprimer « {{ agent.name }} » ?</span>
            <button
              type="button"
              class="acp-agents__btn acp-agents__btn--danger"
              data-testid="acp-delete-confirm"
              @click="confirmerSuppression(agent)"
            >
              Confirmer la suppression
            </button>
            <button type="button" class="acp-agents__btn" data-testid="acp-delete-cancel" @click="annulerSuppression">
              Annuler
            </button>
          </template>
          <button
            v-else
            type="button"
            class="acp-agents__btn acp-agents__btn--danger"
            data-testid="acp-delete"
            @click="demanderSuppression(agent)"
          >
            Supprimer
          </button>
        </li>
      </ul>
      <p v-else class="acp-agents__vide">Aucun agent déclaré.</p>

      <form class="acp-agents__form" @submit.prevent="enregistrer">
        <h3>Déclarer un agent</h3>
        <div class="acp-agents__champ">
          <label for="acp-agent-name">Nom</label>
          <input id="acp-agent-name" v-model="form.name" data-testid="acp-agent-name" />
        </div>
        <div class="acp-agents__champ">
          <label for="acp-agent-command">Commande</label>
          <div class="acp-agents__commande-ligne">
            <input id="acp-agent-command" v-model="form.command" data-testid="acp-agent-command" />
            <button
              type="button"
              class="acp-agents__btn"
              data-testid="acp-model-claude"
              @click="modeleClaude"
            >
              Modèle Claude
            </button>
          </div>
        </div>
        <div class="acp-agents__champ">
          <label for="acp-agent-args">Arguments (un par ligne)</label>
          <textarea id="acp-agent-args" v-model="form.args" rows="3" data-testid="acp-agent-args" />
        </div>
        <div class="acp-agents__champ">
          <label for="acp-agent-env">Variables (NOM=valeur, une par ligne)</label>
          <textarea id="acp-agent-env" v-model="form.env" rows="3" data-testid="acp-agent-env" />
        </div>
        <label class="acp-agents__natifs" for="acp-agent-native-tools">
          <input
            id="acp-agent-native-tools"
            v-model="form.nativeTools"
            type="checkbox"
            data-testid="acp-agent-native-tools"
          />
          Outils natifs
        </label>
        <button type="submit" class="acp-agents__btn acp-agents__btn--primary" data-testid="acp-save">
          Enregistrer
        </button>
      </form>
    </template>
  </section>
</template>

<style scoped>
/* Contrats : AcpAgentsScreen.sdd (`Must` : jetons de thème et `--ctl-h`,
   utilisable à 360 px) et layout.sdd (contrôles à var(--ctl-h), jamais de
   hauteur en dur). Style des autres écrans de réglages (AgentChoicesScreen). */
.acp-agents {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 16px;
  max-width: 640px;
  min-width: 0;
}

.acp-agents h2,
.acp-agents h3 {
  margin: 0;
}

.acp-agents__hint {
  font-size: 13px;
  color: var(--muted);
  margin: 0;
  overflow-wrap: anywhere;
}

.acp-agents__code {
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--text);
  background: var(--surface-2);
  border: 1px solid var(--border);
  border-radius: 6px;
  padding: 2px 6px;
  overflow-wrap: anywhere;
}

.acp-agents__liste {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}

.acp-agents__ligne {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  min-width: 0;
  padding: 8px 10px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--surface);
}

.acp-agents__nom {
  font-weight: 600;
}

.acp-agents__commande {
  flex: 1;
  min-width: 0;
  font-family: var(--font-mono);
  font-size: 12px;
  color: var(--muted);
  overflow-wrap: anywhere;
}

.acp-agents__confirmation {
  font-size: 12.5px;
  color: var(--warn);
}

.acp-agents__vide {
  font-size: 13px;
  color: var(--muted);
  margin: 0;
}

.acp-agents__btn {
  appearance: none;
  min-height: var(--ctl-h);
  padding: 0 10px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--surface-2);
  color: var(--text);
  font: inherit;
  font-size: 13px;
  cursor: pointer;
}

.acp-agents__btn--danger {
  color: var(--err);
}

.acp-agents__btn--primary {
  align-self: flex-start;
  border-color: var(--accent);
  background: var(--accent-bg);
  color: var(--accent-text);
  font-weight: 600;
}

.acp-agents__form {
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
  padding: 12px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--surface);
}

.acp-agents__champ {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}

.acp-agents__champ label {
  font-size: 13px;
}

.acp-agents__champ input,
.acp-agents__champ textarea {
  min-width: 0;
  max-width: 100%;
  padding: 6px 8px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--surface-2);
  color: var(--text);
  font: inherit;
  font-size: 13px;
}

.acp-agents__champ input {
  min-height: var(--ctl-h);
}

.acp-agents__champ textarea {
  font-family: var(--font-mono);
  font-size: 12px;
  resize: vertical;
}

.acp-agents__commande-ligne {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  min-width: 0;
}

.acp-agents__commande-ligne input {
  flex: 1;
  min-width: 0;
}

.acp-agents__natifs {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 13px;
  min-height: var(--ctl-h);
}

.acp-agents__error {
  color: var(--err);
  font-size: 13px;
  margin: 0;
  overflow-wrap: anywhere;
}
</style>