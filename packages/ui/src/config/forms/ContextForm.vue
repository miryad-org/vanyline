<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { useResourceRepo } from '../resourceRepo';
import type { ResourceName } from '../resourceRepo';
import { buildCreateBody, buildPatch } from '../config-forms';
import type { FieldSchemaMap } from '../config-forms';
import ErrorCard from '../../common/ErrorCard.vue';
import Field from '../../common/Field.vue';
import CheckboxList from '../../common/CheckboxList.vue';

/** Contrat : `ContextForm.sdd` — formulaire de la ressource `lymaille_contexts /
 *  lymaille_catalog_contexts`. Création et modification passent par `useResourceRepo()` ; la mise à
 *  jour envoie la ligne COMPLÈTE fusionnée, un champ vidé étant transmis vidé. C'est le SEUL
 *  endroit qui donne des outils aux agents (`lymaille#agent-sessions/toolsets#FR-3`) : la liste
 *  ordonnée sans doublon des toolsets de la session. Écriture du catalogue réservée à
 *  l'administrateur côté serveur — l'interface ne devine pas les droits : un 403 est présenté tel
 *  quel (« droits insuffisants »). */

const props = withDefaults(
  defineProps<{
    row?: Record<string, unknown> | null;
    /** Espace d'une création (`ContextForm.sdd` `Handles`) : `catalog` vise la ressource de
     *  catalogue et impose un identifiant `G_…`, `private` (défaut) le refuse. En
     *  modification, l'espace est celui de la ligne. */
    space?: 'private' | 'catalog';
  }>(),
  { space: 'private' },
);
const emit = defineEmits<{ saved: [row: Record<string, unknown>]; cancel: [] }>();

const repo = useResourceRepo();

/** Schéma de la vue éditable (`config-forms.sdd`) : `context` porte la définition complète
 *  (`lymaille::ToolsetContext`), `name` et `context_type` sont les colonnes dérivées/référentes. */
const CONTEXT_SCHEMA: FieldSchemaMap = {
  name: { kind: 'text', required: true },
  context: { kind: 'object', required: true },
  context_type: { kind: 'nullableText' },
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

const ctx0 = (props.row?.context ?? {}) as Record<string, unknown>;

/** Ligne de référence du patch : la ligne du départ, remplacée par la ligne renvoyée par le
 *  serveur après chaque enregistrement réussi (le patch compare toujours à l'état courant). */
const initialRow = ref<Record<string, unknown> | null>(props.row ?? null);

/** Ligne enregistrée : le nom est figé en modification (`ContextForm.sdd` `Handles`). */
const registered = computed(() => initialRow.value !== null);

const name = ref(String(props.row?.name ?? ctx0.name ?? ''));
/** Toolsets de la session, dans l'ordre des ajouts, sans doublon. Une valeur absente des listes
 *  visibles reste affichée et n'est pas retirée à l'enregistrement. */
const toolsets = ref<string[]>(Array.isArray(ctx0.toolsets) ? [...(ctx0.toolsets as string[])] : []);
const parametersText = ref(formatJson(ctx0.parameters));
const rolesText = ref(formatJson(ctx0.roles));
const overridesText = ref(formatJson(ctx0.overrides));
const contextType = ref(typeof props.row?.context_type === 'string' ? (props.row.context_type as string) : '');
const newToolsetName = ref('');

const error = ref<string | null>(null);
const visibleToolsets = ref<string[]>([]);

/** Entrée du catalogue : nom préfixé `G_` en modification ; pour une création,
 *  c'est l'espace choisi dans la liste (prop `space`) qui vise le catalogue. */
const catalog = computed(() =>
  initialRow.value !== null
    ? typeof initialRow.value.name === 'string' && initialRow.value.name.startsWith('G_')
    : props.space === 'catalog',
);

const resource = computed<ResourceName>(() =>
  catalog.value ? 'lymaille_catalog_contexts' : 'lymaille_contexts',
);

/** Le niveau suit l'espace et n'est pas choisi (`ContextForm.sdd` `Handles`) :
 *  `shared` au catalogue, `user` en privé — le serveur refuse le reste
 *  (« catalog contexts have level shared »). */
const level = computed<'user' | 'shared'>(() => (catalog.value ? 'shared' : 'user'));

/** Aide du champ type (`ContextForm.sdd`, scenario « l'aide du type de contexte ») : en
 *  personnel, la référence (`context_type`, miryad-core `UserContextModel`) est par `name` un
 *  type du catalogue (`G_…`) ou un type privé ; au catalogue, l'aide ne change pas. */
const contextTypeHelp = computed(() =>
  catalog.value
    ? "nom d'un type de contexte du catalogue"
    : "G_<nom> (type du catalogue) ou le nom d'un type privé",
);

/** Options : les toolsets visibles (les deux espaces) plus ceux déjà nommés par le contexte —
 *  un toolset invisible reste affiché et coché. */
const toolsetOptions = computed(() => {
  const names = new Set([...visibleToolsets.value, ...toolsets.value]);
  return [...names].map((toolsetName) => ({ value: toolsetName, label: toolsetName }));
});

onMounted(async () => {
  try {
    const [prives, catalogues] = await Promise.all([
      repo.list('lymaille_toolsets', { all: true }),
      repo.list('lymaille_catalog_toolsets', { all: true }),
    ]);
    visibleToolsets.value = [...prives.items, ...catalogues.items]
      .map((row) => (typeof row.toolset_id === 'string' ? row.toolset_id : ''))
      .filter((toolsetName) => toolsetName !== '');
  } catch (e) {
    error.value = refusalMessage(e);
  }
});

/** Ajoute un nom saisi à la liste (sans doublon, en fin d'ordre). */
function addNamedToolset(): void {
  const candidate = newToolsetName.value.trim();
  if (candidate === '' || toolsets.value.includes(candidate)) return;
  toolsets.value = [...toolsets.value, candidate];
  newToolsetName.value = '';
}

/** Contexte complet (`lymaille::ToolsetContext`) reconstruit depuis le formulaire. Une liste de
 *  toolsets vide n'est pas écrite (lymaille : les deux formes se lisent pareil côté serveur). */
function buildEditedContext(): Record<string, unknown> | null {
  const parameters = parseJsonObject(parametersText.value, 'parameters');
  const roles = parseJsonObject(rolesText.value, 'roles');
  const overrides = parseJsonObject(overridesText.value, 'overrides');
  if (!parameters.ok || !roles.ok || !overrides.ok) return null;
  const context: Record<string, unknown> = {
    name: name.value,
    level: level.value,
    parameters: parameters.value ?? {},
    roles: roles.value ?? {},
    overrides: overrides.value ?? {},
  };
  if (toolsets.value.length > 0) context.toolsets = [...toolsets.value];
  return context;
}

async function save(): Promise<void> {
  error.value = null;
  const context = buildEditedContext();
  if (context === null) return;
  // Création : `catalog` impose un nom `G_…`, `private` le refuse avec un message
  // avant l'envoi (ContextForm.sdd `Handles`).
  if (initialRow.value === null) {
    const prefixed = name.value.startsWith('G_');
    if (catalog.value && !prefixed) {
      error.value = 'Nom : un contexte du catalogue porte le préfixe `G_` (ex. G_ops).';
      return;
    }
    if (!catalog.value && prefixed) {
      error.value = 'Nom : un contexte privé ne porte pas le préfixe `G_` (réservé au catalogue).';
      return;
    }
  }
  const view: Record<string, unknown> = {
    name: name.value,
    context,
    context_type: contextType.value === '' ? null : contextType.value,
  };
  try {
    const row = initialRow.value;
    if (row !== null) {
      const initial: Record<string, unknown> = {
        name: row.name,
        context: row.context ?? {},
        context_type: row.context_type ?? null,
      };
      const patch = buildPatch(initial, view, CONTEXT_SCHEMA);
      const saved = (await repo.update(resource.value, row.id as number, patch)) as Record<string, unknown>;
      initialRow.value = saved;
      emit('saved', saved);
    } else {
      // La création omet les champs vides : le serveur applique ses défauts.
      const body = buildCreateBody(view, CONTEXT_SCHEMA);
      const saved = await repo.create(resource.value, body);
      emit('saved', saved as Record<string, unknown>);
    }
  } catch (e) {
    error.value = refusalMessage(e);
  }
}
</script>

<template>
  <form class="context-form" @submit.prevent="save">
    <ErrorCard v-if="error" :message="error" />

    <Field label="Nom">
      <input id="context-name" v-model="name" class="field-input" type="text" :readonly="registered" placeholder="mon-contexte (ou G_… pour le catalogue)" />
    </Field>
    <p v-if="registered" class="hint">Le nom d'un contexte ne change pas après la création (refusé par le serveur).</p>

    <Field label="Niveau">
      <p data-testid="context-level" class="hint">
        {{ level }} — suit l'espace (catalogue : shared, privé : user), il n'est pas choisi.
      </p>
    </Field>

    <Field label="Toolsets de la session" top-align>
      <CheckboxList :options="toolsetOptions" v-model="toolsets" />
    </Field>

    <Field label="Ajouter un toolset par son nom">
      <div class="add-toolset">
        <input v-model="newToolsetName" class="field-input" type="text" placeholder="nom du toolset" @keyup.enter.prevent="addNamedToolset" />
        <button type="button" class="btn" @click="addNamedToolset">Ajouter</button>
      </div>
    </Field>
    <p class="hint">
      C'est le seul endroit qui donne des outils aux agents : la liste est ordonnée, sans doublon.
    </p>

    <Field label="Type de contexte (référence)" top-align>
      <input id="context-type" v-model="contextType" class="field-input" type="text" :placeholder="contextTypeHelp" />
    </Field>

    <Field label="Parameters (JSON, jamais de secret)" top-align>
      <textarea id="context-parameters" v-model="parametersText" class="field-input" rows="3" />
    </Field>

    <Field label="Roles — rôle → serveur MCP (JSON)" top-align>
      <textarea id="context-roles" v-model="rolesText" class="field-input" rows="3" />
    </Field>

    <Field label="Overrides (JSON)" top-align>
      <textarea id="context-overrides" v-model="overridesText" class="field-input" rows="3" />
    </Field>

    <div class="actions">
      <button type="submit" class="btn btn-create">Enregistrer</button>
      <button type="button" data-testid="cancel" class="btn btn-cancel" @click="emit('cancel')">Annuler</button>
    </div>
  </form>
</template>

<style scoped>
.context-form {
  max-width: 760px;
}
.hint {
  font-size: 12px;
  color: #6a7185;
  margin: 4px 0 12px;
}
.add-toolset {
  display: flex;
  gap: 8px;
  width: 100%;
}
.actions {
  display: flex;
  gap: 8px;
  margin-top: 16px;
}
</style>