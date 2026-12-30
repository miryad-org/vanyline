<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { useResourceRepo } from '../resourceRepo';
import { buildCreateBody, buildPatch } from '../config-forms';
import type { FieldSchemaMap } from '../config-forms';
import ErrorCard from '../../common/ErrorCard.vue';
import Field from '../../common/Field.vue';

/** Contrat : `McpServerForm.sdd` — formulaire de la ressource `lymaille_mcp_servers` (réservé à
 *  l'administrateur). Création et modification passent par `useResourceRepo()` ; la mise à jour
 *  envoie la ligne COMPLÈTE fusionnée, un champ vidé étant transmis vidé. L'authentification est
 *  une RÉFÉRENCE de secret (nom), jamais le secret lui-même. L'action « Lister les outils » appelle
 *  `probeMcpTools(id)` : les outils sont affichés, jamais persistés. */

const props = defineProps<{ row?: Record<string, unknown> | null }>();
const emit = defineEmits<{ saved: [row: Record<string, unknown>]; cancel: [] }>();

const repo = useResourceRepo();

/** Schéma de la ressource (colonnes plates de `McpServerModel`). */
const MCP_SCHEMA: FieldSchemaMap = {
  name: { kind: 'text', required: true },
  url: { kind: 'text', required: true },
  request_timeout_secs: { kind: 'optionalNumber' },
  connect_timeout_secs: { kind: 'optionalNumber' },
  auth_mode: { kind: 'text', required: true },
  auth_ref: { kind: 'nullableText' },
  allowed_groups: { kind: 'list' },
};

function refusalMessage(e: unknown): string {
  const err = e as { status?: number; code?: string; message?: string } | null;
  if (err?.status === 403) return `Droits insuffisants — ${err.message ?? 'refusé par le serveur'}`;
  const code = err?.code ? `${err.code} : ` : '';
  return `${code}${err?.message ?? String(e)}`;
}

const name = ref(String(props.row?.name ?? ''));
const url = ref(String(props.row?.url ?? ''));
/** Délais : obligatoires (entiers positifs), TOUJOURS envoyés — une colonne
 *  entière ne reçoit jamais `null`. Préremplis à 60 et 10 en création. Un
 *  `<input type="number">` peut rendre un nombre ou une chaîne : les deux formes
 *  sont acceptées. */
const requestTimeout = ref<string | number>(
  props.row?.request_timeout_secs === undefined || props.row?.request_timeout_secs === null
    ? (props.row === undefined || props.row === null ? '60' : '')
    : String(props.row.request_timeout_secs),
);
const connectTimeout = ref<string | number>(
  props.row?.connect_timeout_secs === undefined || props.row?.connect_timeout_secs === null
    ? (props.row === undefined || props.row === null ? '10' : '')
    : String(props.row.connect_timeout_secs),
);
/** Modes d'authentification de miryad-core : `none`, `static` (référence résolue par le
 *  `@SecretResolver`) et `forward` (jeton de l'appelant). */
const authMode = ref<'none' | 'static' | 'forward'>(
  props.row?.auth_mode === 'static' || props.row?.auth_mode === 'forward'
    ? (props.row.auth_mode as 'none' | 'static' | 'forward')
    : 'none',
);
const authRef = ref(typeof props.row?.auth_ref === 'string' ? (props.row.auth_ref as string) : '');
const allowedGroupsText = ref(
  Array.isArray(props.row?.allowed_groups) ? (props.row.allowed_groups as string[]).join(', ') : '',
);

const error = ref<string | null>(null);
const tools = ref<{ name: string; description: string }[] | null>(null);
const toolsError = ref<string | null>(null);
const initialRow = ref<Record<string, unknown> | null>(props.row ?? null);

/** Ligne enregistrée : l'essai « Lister les outils » a besoin de son identifiant. */
const registered = computed(() => initialRow.value !== null);

function splitList(text: string): string[] {
  return text
    .split(/[,\s]+/)
    .map((part) => part.trim())
    .filter((part) => part !== '');
}

/** Groupes existants (`repo.listGroups()`, plus `all`) proposés sous le champ
 *  (McpServerForm.sdd `Handles`). `null` pendant le chargement et si la liste est
 *  indisponible (403, ancienne application) : le champ seul, sans erreur. */
const groupSuggestions = ref<string[] | null>(null);

onMounted(() => {
  repo
    .listGroups()
    .then((groups) => {
      groupSuggestions.value = groups.includes('all') ? [...groups] : [...groups, 'all'];
    })
    .catch(() => {
      groupSuggestions.value = null;
    });
});

/** Un clic sur une proposition ajoute le nom au champ, un second le retire ; le
 *  champ reste saisissable (McpServerForm.sdd `Handles`). Exception : `all` et
 *  `admin` ne se combinent avec aucun autre groupe — cliqués, ils REMPLACENT la
 *  liste, et un nom choisi après eux la remplace aussi. */
function toggleGroup(group: string): void {
  const current = splitList(allowedGroupsText.value);
  if (group === 'all' || group === 'admin') {
    allowedGroupsText.value = group;
    return;
  }
  if (current.includes('all') || current.includes('admin')) {
    allowedGroupsText.value = group;
    return;
  }
  const next = current.includes(group) ? current.filter((g) => g !== group) : [...current, group];
  allowedGroupsText.value = next.join(', ');
}

/** Groupes saisis absents de la liste : signalés à côté du champ (l'envoi reste
 *  permis, le serveur tranche). Sans liste disponible, rien n'est signalé. */
const unknownGroups = computed(() => {
  const known = groupSuggestions.value;
  if (known === null) return [];
  return splitList(allowedGroupsText.value).filter((group) => !known.includes(group));
});

/** Nombre optionnel : accepte la valeur que rend un `<input type="number">` — nombre ou
 *  chaîne (y compris vidée) ; vide ou non numérique ⇒ `null`. */
function optionalNumber(value: unknown): number | null {
  if (typeof value === 'number') return Number.isFinite(value) ? value : null;
  const trimmed = String(value ?? '').trim();
  if (trimmed === '') return null;
  const parsed = Number(trimmed);
  return Number.isFinite(parsed) ? parsed : null;
}

/** Délai obligatoire : entier positif, toujours envoyé (McpServerForm.sdd `Handles`). */
function requiredTimeout(value: unknown, label: string): number | null {
  const parsed = optionalNumber(value);
  if (parsed === null || !Number.isInteger(parsed) || parsed <= 0) {
    error.value = `${label} : un entier positif est requis (le délai est toujours envoyé).`;
    return null;
  }
  return parsed;
}

/** Essai « Lister les outils » : noms et descriptions affichés, jamais persistés. Un mode
 *  `forward` sans jeton disponible hors session se signale par le 422 de l'essai, présenté tel
 *  quel. */
async function listTools(): Promise<void> {
  toolsError.value = null;
  tools.value = null;
  const row = initialRow.value;
  if (row === null) return;
  try {
    tools.value = await repo.probeMcpTools(row.id as number);
  } catch (e) {
    toolsError.value = refusalMessage(e);
  }
}

async function save(): Promise<void> {
  error.value = null;
  const groups = splitList(allowedGroupsText.value);
  // `allowed_groups` est obligatoire : le serveur refuse une liste vide — refusé
  // ici, avant l'envoi, avec un message (McpServerForm.sdd `Handles`).
  if (groups.length === 0) {
    error.value = 'Groupes autorisés : au moins un groupe est requis (le serveur refuse une liste vide).';
    return;
  }
  // Les deux délais sont obligatoires (entiers positifs) et toujours envoyés :
  // vidé, rien ne part — une colonne entière ne reçoit jamais `null`.
  const requestTimeoutValue = requiredTimeout(requestTimeout.value, 'Délai par requête');
  if (requestTimeoutValue === null) return;
  const connectTimeoutValue = requiredTimeout(connectTimeout.value, 'Délai de connexion');
  if (connectTimeoutValue === null) return;
  // La référence de secret nomme une variable `VNL_SECRET_…` de l'application :
  // un autre nom est refusé avant l'envoi (McpServerForm.sdd `Handles`).
  if (authMode.value === 'static' && authRef.value !== '' && !authRef.value.startsWith('VNL_SECRET_')) {
    error.value = 'Référence du secret : un nom de variable `VNL_SECRET_…` de l\'application est attendu.';
    return;
  }
  const view: Record<string, unknown> = {
    name: name.value,
    url: url.value,
    request_timeout_secs: requestTimeoutValue,
    connect_timeout_secs: connectTimeoutValue,
    auth_mode: authMode.value,
    // Hors mode `static`, `auth_ref` est envoyé `null` quelle que soit la valeur
    // restée à l'écran.
    auth_ref: authMode.value === 'static' && authRef.value !== '' ? authRef.value : null,
    allowed_groups: groups,
  };
  try {
    const row = initialRow.value;
    if (row !== null) {
      const initial: Record<string, unknown> = {
        name: row.name,
        url: row.url,
        request_timeout_secs: row.request_timeout_secs ?? null,
        connect_timeout_secs: row.connect_timeout_secs ?? null,
        auth_mode: row.auth_mode,
        auth_ref: row.auth_ref ?? null,
        allowed_groups: row.allowed_groups ?? [],
      };
      const patch = buildPatch(initial, view, MCP_SCHEMA);
      const saved = (await repo.update('lymaille_mcp_servers', row.id as number, patch)) as Record<string, unknown>;
      initialRow.value = saved;
      emit('saved', saved);
    } else {
      // La création omet les champs vides : le serveur applique ses défauts.
      const body = buildCreateBody(view, MCP_SCHEMA);
      const saved = (await repo.create('lymaille_mcp_servers', body)) as Record<string, unknown>;
      initialRow.value = saved;
      emit('saved', saved);
    }
  } catch (e) {
    error.value = refusalMessage(e);
  }
}
</script>

<template>
  <form class="mcp-server-form" @submit.prevent="save">
    <ErrorCard v-if="error" :message="error" />

    <Field label="Nom">
      <input id="mcp-name" v-model="name" class="field-input" type="text" :readonly="registered" placeholder="identifiant [A-Za-z0-9_]+" />
    </Field>

    <Field label="URL">
      <input id="mcp-url" v-model="url" class="field-input" type="text" placeholder="http(s)://…" />
    </Field>

    <Field label="Délai par requête (secondes)">
      <input id="mcp-request-timeout" v-model="requestTimeout" class="field-input" type="number" min="1" max="600" />
    </Field>

    <Field label="Délai de connexion (secondes)">
      <input id="mcp-connect-timeout" v-model="connectTimeout" class="field-input" type="number" min="1" max="60" />
    </Field>

    <Field label="Mode d'authentification">
      <select id="mcp-auth-mode" v-model="authMode" class="field-input">
        <option value="none">none</option>
        <option value="static">static</option>
        <option value="forward">forward</option>
      </select>
    </Field>

    <Field label="Référence du secret (variable VNL_SECRET_…, nom jamais la valeur)">
      <input id="mcp-auth-ref" v-model="authRef" class="field-input" type="text" :disabled="authMode !== 'static'" placeholder="VNL_SECRET_…" />
    </Field>

    <Field label="Groupes autorisés">
      <textarea id="mcp-allowed-groups" v-model="allowedGroupsText" class="field-input" rows="2" placeholder="noms séparés par des virgules" />
    </Field>

    <div v-if="groupSuggestions" data-testid="group-suggestions" class="group-suggestions">
      <button
        v-for="group in groupSuggestions"
        :key="group"
        type="button"
        class="group-chip"
        :data-testid="`group-suggestion-${group}`"
        @click="toggleGroup(group)"
      >
        {{ group }}
      </button>
    </div>
    <p v-if="unknownGroups.length > 0" data-testid="unknown-groups" class="hint">
      Groupes inconnus : {{ unknownGroups.join(', ') }} — l'envoi reste permis, le serveur tranche.
    </p>

    <div class="actions">
      <button type="submit" class="btn btn-create">Enregistrer</button>
      <button
        v-if="registered"
        type="button"
        data-testid="list-tools"
        class="btn"
        @click="listTools"
      >
        Lister les outils
      </button>
      <button type="button" data-testid="cancel" class="btn btn-cancel" @click="emit('cancel')">Annuler</button>
    </div>

    <ErrorCard v-if="toolsError" :message="toolsError" />
    <div v-if="tools" data-testid="tools-list" class="tools-list">
      <p v-for="tool in tools" :key="tool.name" class="tool-line">
        <strong>{{ tool.name }}</strong> — {{ tool.description }}
      </p>
      <p v-if="tools.length === 0" class="hint">Aucun outil listé.</p>
    </div>
  </form>
</template>

<style scoped>
.mcp-server-form {
  max-width: 760px;
}
.hint {
  font-size: 12px;
  color: #6a7185;
  margin: 4px 0 12px;
}
.actions {
  display: flex;
  gap: 8px;
  margin-top: 16px;
}
.tools-list {
  margin-top: 16px;
  border: 1px solid #1c1c2a;
  border-radius: 8px;
  padding: 8px 12px;
}
.tool-line {
  font-size: 13px;
  margin: 4px 0;
}
.group-suggestions {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin: -4px 0 12px;
}
.group-chip {
  font-size: 12px;
  padding: 2px 10px;
  border: 1px solid #2a2a3c;
  border-radius: 999px;
  background: #14141f;
  color: #c8cddc;
  cursor: pointer;
}
.group-chip:hover {
  border-color: #4a4a66;
}
</style>