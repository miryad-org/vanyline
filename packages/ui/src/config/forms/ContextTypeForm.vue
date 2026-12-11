<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { useResourceRepo } from '../resourceRepo';
import { buildCreateBody, buildPatch } from '../config-forms';
import type { FieldSchemaMap } from '../config-forms';
import ErrorCard from '../../common/ErrorCard.vue';
import Field from '../../common/Field.vue';

/** Contrat : `ContextTypeForm.sdd` — formulaire de la ressource `lymaille_catalog_context_types`
 *  (réservé à l'administrateur). Création et modification passent par `useResourceRepo()` ; la
 *  mise à jour envoie la ligne COMPLÈTE fusionnée, un champ vidé étant transmis vidé. La version
 *  éditée (`lymaille::ContextType`, colonne `active`) est envoyée en entier : les hooks de
 *  miryad-core en dérivent `name` et `version`. */

const props = defineProps<{ row?: Record<string, unknown> | null }>();
const emit = defineEmits<{ saved: [row: Record<string, unknown>]; cancel: [] }>();

const repo = useResourceRepo();

/** Schéma des colonnes de ligne éditées (`config-forms.sdd`) ; la définition (`active`) est
 *  envoyée en entier, hors diff. */
const ROW_SCHEMA: FieldSchemaMap = {
  allowed_agents: { kind: 'list' },
  script_grants: { kind: 'object', required: true },
};

function refusalMessage(e: unknown): string {
  const err = e as { status?: number; code?: string; message?: string } | null;
  if (err?.status === 403) return `Droits insuffisants — ${err.message ?? 'refusé par le serveur'}`;
  const code = err?.code ? `${err.code} : ` : '';
  return `${code}${err?.message ?? String(e)}`;
}

function formatJson(value: unknown): string {
  if (value === undefined || value === null) return '';
  try {
    return JSON.stringify(value, null, 2);
  } catch {
    return '';
  }
}

/** La version éditée : la version active (`active`) si elle existe, sinon le brouillon
 *  (`draft`) — le formulaire écrit toujours `active` (ContextTypeForm.sdd `Handles`). */
const version0 = (props.row?.active ?? props.row?.draft ?? {}) as Record<string, unknown>;

/** Quand les deux existent, le brouillon n'est ni affiché ni modifié ni publié : une ligne
 *  signale qu'il existe. */
const draftExists = props.row?.active != null && props.row?.draft != null;

const name = ref(String(props.row?.name ?? version0.name ?? ''));
const version = ref(String(props.row?.version ?? version0.version ?? ''));
const schemaText = ref(formatJson(version0.schema));
const rolesText = ref(formatJson(version0.roles));
const includesText = ref(formatJson(version0.includes));
const defaultAgent = ref(typeof version0.default_agent === 'string' ? (version0.default_agent as string) : '');
/** Nature des sessions par défaut : `work` ou `config` — lymaille refuse `sub` sur un type de
 *  contexte (`ToolsetsError::InvalidContextType`), le serveur fait foi. Vide : non défini. */
const sessionKind = ref<'' | 'work' | 'config'>(
  version0.session_kind === 'config' || version0.session_kind === 'work'
    ? (version0.session_kind as 'work' | 'config')
    : '',
);
const allowedAgentsText = ref(
  Array.isArray(props.row?.allowed_agents) ? (props.row.allowed_agents as string[]).join(', ') : '',
);

/** `script_grants` brut lu depuis la ligne : objet à exactement `toolsets` et `modules` (listes de
 *  chaînes). La forme est validée avant l'envoi (Must de la spec) ; un objet mal formé bloque
 *  l'enregistrement avec un message explicite. Les champs éditables sont les deux textes ci-dessous
 *  (initialisés depuis cet objet). */
const scriptGrants = ref<Record<string, unknown>>(
  props.row?.script_grants !== null && typeof props.row?.script_grants === 'object'
    ? ({ ...(props.row.script_grants as Record<string, unknown>) })
    : { toolsets: [], modules: [] },
);
const grantToolsetsText = ref(
  Array.isArray(scriptGrants.value.toolsets) ? (scriptGrants.value.toolsets as string[]).join(', ') : '',
);
const grantModulesText = ref(
  Array.isArray(scriptGrants.value.modules) ? (scriptGrants.value.modules as string[]).join(', ') : '',
);

const error = ref<string | null>(null);
const initialRow = ref<Record<string, unknown> | null>(props.row ?? null);

/** Ligne enregistrée : le nom est figé en modification (`ContextTypeForm.sdd`
 *  `Handles` — le serveur le refuse). */
const registered = computed(() => initialRow.value !== null);

/** Liste séparée par virgules ou espaces. */
function splitList(text: string): string[] {
  return text
    .split(/[,\s]+/)
    .map((part) => part.trim())
    .filter((part) => part !== '');
}

/** Forme valide de `script_grants` : objet à exactement `toolsets` et `modules`, listes de
 *  chaînes (validated par les hooks de miryad-core — l'interface valide la forme avant l'envoi). */
function validScriptGrants(value: unknown): boolean {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) return false;
  const keys = Object.keys(value);
  if (keys.length !== 2 || !keys.includes('toolsets') || !keys.includes('modules')) return false;
  const obj = value as Record<string, unknown>;
  return (
    Array.isArray(obj.toolsets) &&
    Array.isArray(obj.modules) &&
    (obj.toolsets as unknown[]).every((item) => typeof item === 'string') &&
    (obj.modules as unknown[]).every((item) => typeof item === 'string')
  );
}

function parseJsonArray(text: string, field: string): { ok: true; value: unknown[] } | { ok: false } {
  const trimmed = text.trim();
  if (trimmed === '') return { ok: true, value: [] };
  try {
    const parsed: unknown = JSON.parse(trimmed);
    if (!Array.isArray(parsed)) {
      error.value = `${field} : un tableau JSON est attendu.`;
      return { ok: false };
    }
    return { ok: true, value: parsed };
  } catch {
    error.value = `${field} : JSON invalide.`;
    return { ok: false };
  }
}

function parseJsonObject(text: string, field: string): { ok: true; value?: Record<string, unknown> } | { ok: false } {
  const trimmed = text.trim();
  if (trimmed === '') return { ok: true, value: undefined };
  try {
    const parsed: unknown = JSON.parse(trimmed);
    if (parsed === null || typeof parsed !== 'object' || Array.isArray(parsed)) {
      error.value = `${field} : un objet JSON est attendu.`;
      return { ok: false };
    }
    return { ok: true, value: parsed as Record<string, unknown> };
  } catch {
    error.value = `${field} : JSON invalide.`;
    return { ok: false };
  }
}

/** Signale dès l'affichage un `script_grants` mal formé lu depuis le serveur : l'enregistrement
 *  est bloqué jusqu'à ce que la forme soit exacte (l'interface valide la forme avant l'envoi). */
onMounted(() => {
  if (initialRow.value !== null && !validScriptGrants(initialRow.value.script_grants)) {
    error.value = SCRIPT_GRANTS_SHAPE_MESSAGE;
  }
});

const SCRIPT_GRANTS_SHAPE_MESSAGE =
  'script_grants : forme invalide — objet à exactement les clés toolsets et modules (listes de noms) attendu.';

/** La version éditée (`lymaille::ContextType`), envoyée en entier. Le préfixe `G_` du nom est
 *  imposé (les hooks l'exigent pour le catalogue). */
function buildActiveVersion(): Record<string, unknown> | null {
  const schema = parseJsonObject(schemaText.value, 'schema');
  const roles = parseJsonArray(rolesText.value, 'roles');
  const includes = parseJsonArray(includesText.value, 'includes');
  if (!schema.ok || !roles.ok || !includes.ok) return null;
  let prefixed = name.value.trim();
  if (prefixed !== '' && !prefixed.startsWith('G_')) prefixed = `G_${prefixed}`;
  const active: Record<string, unknown> = {
    name: prefixed,
    version: version.value.trim(),
    schema: schema.value ?? {},
    roles: roles.value,
    includes: includes.value,
    default_agent: defaultAgent.value === '' ? null : defaultAgent.value,
  };
  if (sessionKind.value !== '') active.session_kind = sessionKind.value;
  return active;
}

async function save(): Promise<void> {
  error.value = null;
  if (!validScriptGrants(scriptGrants.value)) {
    error.value = SCRIPT_GRANTS_SHAPE_MESSAGE;
    return;
  }
  const active = buildActiveVersion();
  if (active === null) return;

  const grants: Record<string, unknown> = {
    toolsets: splitList(grantToolsetsText.value),
    modules: splitList(grantModulesText.value),
  };
  const view: Record<string, unknown> = {
    allowed_agents: splitList(allowedAgentsText.value),
    script_grants: grants,
  };
  try {
    const row = initialRow.value;
    if (row !== null) {
      const initial: Record<string, unknown> = {
        allowed_agents: row.allowed_agents ?? [],
        script_grants: row.script_grants ?? { toolsets: [], modules: [] },
      };
      const patch = buildPatch(initial, view, ROW_SCHEMA);
      patch.active = active;
      const saved = (await repo.update('lymaille_catalog_context_types', row.id as number, patch)) as Record<string, unknown>;
      initialRow.value = saved;
      emit('saved', saved);
    } else {
      // La création omet les champs vides : le serveur applique ses défauts.
      // Exception (ContextTypeForm.sdd `Handles`) : `allowed_agents` est TOUJOURS
      // envoyé, `[]` compris — le serveur répond 422 sinon.
      const body = buildCreateBody(view, ROW_SCHEMA);
      body.allowed_agents = view.allowed_agents;
      body.active = active;
      const saved = (await repo.create('lymaille_catalog_context_types', body)) as Record<string, unknown>;
      initialRow.value = saved;
      emit('saved', saved);
    }
  } catch (e) {
    error.value = refusalMessage(e);
  }
}
</script>

<template>
  <form class="context-type-form" @submit.prevent="save">
    <ErrorCard v-if="error" :message="error" />

    <p v-if="draftExists" class="draft-signal" role="status">
      Un brouillon existe pour ce type : il n'est ni affiché, ni modifié, ni publié par ce
      formulaire — seul `active` est écrit.
    </p>

    <Field label="Nom (préfixe G_ imposé)">
      <input id="ctype-name" v-model="name" class="field-input" type="text" :readonly="registered" placeholder="G_sandbox" />
    </Field>
    <p v-if="registered" class="hint">Le nom d'un type de contexte ne change pas après la création (refusé par le serveur).</p>

    <Field label="Version">
      <input id="ctype-version" v-model="version" class="field-input" type="text" placeholder="1.0.0" />
    </Field>

    <Field label="Nature des sessions (session_kind)">
      <select id="ctype-session-kind" v-model="sessionKind" class="field-input">
        <option value="">— non défini</option>
        <option value="work">work</option>
        <option value="config">config</option>
      </select>
    </Field>

    <Field label="Agent par défaut">
      <input id="ctype-default-agent" v-model="defaultAgent" class="field-input" type="text" placeholder="nom d'un agent autorisé" />
    </Field>

    <Field label="Agents autorisés">
      <input id="ctype-allowed-agents" v-model="allowedAgentsText" class="field-input" type="text" placeholder="noms séparés par des virgules" />
    </Field>

    <Field label="Schema (JSON)" top-align>
      <textarea id="ctype-schema" v-model="schemaText" class="field-input" rows="3" />
    </Field>

    <Field label="Roles (JSON : [{ name, required }])" top-align>
      <textarea id="ctype-roles" v-model="rolesText" class="field-input" rows="3" />
    </Field>

    <Field label="Includes (JSON : [{ name, minimum }])" top-align>
      <textarea id="ctype-includes" v-model="includesText" class="field-input" rows="3" />
    </Field>

    <Field label="Droits de script — toolsets (G_…)" top-align>
      <input id="ctype-grant-toolsets" v-model="grantToolsetsText" class="field-input" type="text" placeholder="G_ops, G_core" />
    </Field>

    <Field label="Droits de script — modules d'hôte" top-align>
      <input id="ctype-grant-modules" v-model="grantModulesText" class="field-input" type="text" placeholder="noms de modules" />
    </Field>
    <p class="hint">
      `script_grants` est un objet à exactement `toolsets` et `modules` : ce que les scripts des
      widgets peuvent appeler. La forme est validée avant l'envoi.
    </p>

    <div class="actions">
      <button type="submit" class="btn btn-create">Enregistrer</button>
      <button type="button" data-testid="cancel" class="btn btn-cancel" @click="emit('cancel')">Annuler</button>
    </div>
  </form>
</template>

<style scoped>
.context-type-form {
  max-width: 760px;
}
.hint {
  font-size: 12px;
  color: #6a7185;
  margin: 4px 0 12px;
}
.draft-signal {
  font-size: 12px;
  color: #b8860b;
  margin: 4px 0 12px;
}
.actions {
  display: flex;
  gap: 8px;
  margin-top: 16px;
}
</style>