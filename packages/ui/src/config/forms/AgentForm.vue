<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { useResourceRepo } from '../resourceRepo';
import type { ResourceName } from '../resourceRepo';
import { buildCreateBody, buildPatch } from '../config-forms';
import type { FieldSchemaMap } from '../config-forms';
import ErrorCard from '../../common/ErrorCard.vue';
import Field from '../../common/Field.vue';
import CheckboxList from '../../common/CheckboxList.vue';

/** Contrat : `AgentForm.sdd` — formulaire de la ressource `lymaille_agents /
 *  lymaille_catalog_agents`. Création et modification passent par `useResourceRepo()` ; la mise à
 *  jour envoie la ligne COMPLÈTE fusionnée (le client relaie `{ ...ligneCourante, ...patch }`), un
 *  champ vidé étant transmis vidé (`config-forms.sdd`). Les règles de la définition restent celles
 *  des hooks de miryad-core, présentées telles quelles. */

const props = withDefaults(
  defineProps<{
    row?: Record<string, unknown> | null;
    /** Espace d'une création (`AgentForm.sdd` `Handles`) : `catalog` vise la ressource de
     *  catalogue et impose un identifiant `G_…`, `private` (défaut) le refuse. En
     *  modification, l'espace est celui de la ligne. */
    space?: 'private' | 'catalog';
  }>(),
  { space: 'private' },
);
const emit = defineEmits<{ saved: [row: Record<string, unknown>]; cancel: [] }>();

const repo = useResourceRepo();

/** Schéma des champs de la définition (`config-forms.sdd`). `toolsets` est HORS schéma : son
 *  absence a un sens propre (agent `work`/`config` sans outil, sous-agent sans restriction) — le
 *  formulaire retire ou pose la clé lui-même (Must de `config-forms.sdd`). */
const AGENT_SCHEMA: FieldSchemaMap = {
  id: { kind: 'text', required: true },
  kind: { kind: 'text', required: true },
  prompt: { kind: 'text', required: true },
  profile: { kind: 'nullableText' },
  sampling: { kind: 'optionalObject' },
  sandbox: { kind: 'optionalObject' },
  context_strategy: { kind: 'nullableText' },
  delegable: { kind: 'list' },
  output_schema: { kind: 'optionalObject' },
};

/** Message de refus du serveur, tel quel (code `MRD-*`/`VNL-*` avec le 422 de hook ; un 403 est
 *  présenté « droits insuffisants »). */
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

/** Parse un champ JSON optionnel : vide ⇒ absent ; invalide ⇒ null (appelant refuse). */
function parseOptionalJson(text: string): { ok: true; value?: unknown } | { ok: false } {
  const trimmed = text.trim();
  if (trimmed === '') return { ok: true, value: undefined };
  try {
    return { ok: true, value: JSON.parse(trimmed) as unknown };
  } catch {
    return { ok: false };
  }
}

const def0 = (props.row?.definition ?? {}) as Record<string, unknown>;

/** Ligne de référence du patch : remplacée par la ligne renvoyée par le serveur après chaque
 *  enregistrement réussi (le patch compare toujours à l'état courant). */
const initialRow = ref<Record<string, unknown> | null>(props.row ?? null);

const id = ref(String(def0.id ?? props.row?.agent_id ?? ''));
const kind = ref<'work' | 'config' | 'sub'>(
  def0.kind === 'config' || def0.kind === 'sub' ? (def0.kind as 'work' | 'config' | 'sub') : 'work',
);
const prompt = ref(String(def0.prompt ?? ''));
const profile = ref(typeof def0.profile === 'string' ? def0.profile : '');
const samplingText = ref(formatJson(def0.sampling));
const sandboxText = ref(formatJson(def0.sandbox));
const outputSchemaText = ref(formatJson(def0.output_schema));
const contextStrategy = ref(typeof def0.context_strategy === 'string' ? def0.context_strategy : '');
const delegableText = ref(Array.isArray(def0.delegable) ? (def0.delegable as string[]).join(', ') : '');
/** « Restreindre les toolsets » : décochée ⇒ clé `toolsets` absente (le sous-agent voit tous les
 *  toolsets du contexte) ; cochée ⇒ clé présente, `[]` = aucun. */
const restrictToolsets = ref(Array.isArray(def0.toolsets));
const selectedToolsets = ref<string[]>(Array.isArray(def0.toolsets) ? [...(def0.toolsets as string[])] : []);

const error = ref<string | null>(null);
const isAdmin = ref<boolean | null>(null);
const toolsetNames = ref<string[]>([]);
/** Profils de modèle choisis dans la liste (la ressource `lymaille_profiles`). */
const profileNames = ref<string[]>([]);

/** Ligne enregistrée : le nom est figé en modification (`AgentForm.sdd` `Handles`). */
const registered = computed(() => initialRow.value !== null);

/** Entrée du catalogue : identifiant préfixé `G_` en modification ; pour une création,
 *  c'est l'espace choisi dans la liste (prop `space`) qui vise le catalogue. */
const catalog = computed(() =>
  initialRow.value !== null
    ? typeof initialRow.value.agent_id === 'string' && initialRow.value.agent_id.startsWith('G_')
    : props.space === 'catalog',
);

/** Ressource ciblée : le catalogue pour une entrée `G_…`, l'espace privé sinon (création incluse). */
const resource = computed<ResourceName>(() =>
  catalog.value ? 'lymaille_catalog_agents' : 'lymaille_agents',
);

/** Lecture seule : une entrée du catalogue, ouverte par un utilisateur ordinaire (l'administrateur
 *  la modifie ; « Dupliquer » est alors proposé à l'ordinaire). */
const readOnly = computed(() => catalog.value && isAdmin.value === false);

const toolsetOptions = computed(() => toolsetNames.value.map((name) => ({ value: name, label: name })));

onMounted(async () => {
  try {
    const [prives, catalogues, profils] = await Promise.all([
      repo.list('lymaille_toolsets', { all: true }),
      repo.list('lymaille_catalog_toolsets', { all: true }),
      repo.list('lymaille_profiles', { all: true }),
    ]);
    toolsetNames.value = [...prives.items, ...catalogues.items]
      .map((row) => (typeof row.toolset_id === 'string' ? row.toolset_id : ''))
      .filter((name) => name !== '');
    profileNames.value = profils.items
      .map((row) => (typeof row.name === 'string' ? row.name : ''))
      .filter((name) => name !== '');
  } catch (e) {
    error.value = refusalMessage(e);
  }
  try {
    isAdmin.value = (await repo.me()).isAdmin;
  } catch {
    // Toute erreur d'identité ⇒ utilisateur ordinaire ; l'autorité d'écriture reste le serveur.
    isAdmin.value = false;
  }
});

/** Options du profil : les profils de la liste, plus le profil porté par la ligne
 *  s'il est absent des listes (une valeur invisible reste affichée, jamais retirée). */
const profileOptions = computed(() => {
  const names = new Set([...profileNames.value]);
  if (profile.value !== '') names.add(profile.value);
  return [...names];
});

/** Définition complète reconstruite depuis le formulaire (les champs JSON optionnels absents sont
 *  omis ; `profile` vidé est porté par `null`). */
function buildEditedDefinition(): Record<string, unknown> | null {
  const sampling = parseOptionalJson(samplingText.value);
  const sandbox = parseOptionalJson(sandboxText.value);
  const outputSchema = parseOptionalJson(outputSchemaText.value);
  if (!sampling.ok || !sandbox.ok || !outputSchema.ok) {
    error.value = 'JSON invalide : vérifiez les champs sampling, sandbox et schéma de sortie.';
    return null;
  }
  const definition: Record<string, unknown> = {
    id: id.value,
    kind: kind.value,
    prompt: prompt.value,
    profile: profile.value === '' ? null : profile.value,
    context_strategy: contextStrategy.value === '' ? null : contextStrategy.value,
    delegable: delegableText.value
      .split(/[,\s]+/)
      .map((part) => part.trim())
      .filter((part) => part !== ''),
  };
  if (sampling.value !== undefined) definition.sampling = sampling.value;
  if (sandbox.value !== undefined) definition.sandbox = sandbox.value;
  if (outputSchema.value !== undefined) definition.output_schema = outputSchema.value;
  return definition;
}

/** Clés à absence propre (Must de `config-forms.sdd`) : `toolsets` n'existe que pour un sous-agent
 *  restreint ; les agents `work`/`config` n'ont aucun champ de toolsets (la phrase renvoie au
 *  contexte de la session). `modules` a disparu de lymaille 0.4+ : le formulaire ne l'édite jamais
 *  et le retire de toute définition envoyée. */
function withToolsetKey(definition: Record<string, unknown>): Record<string, unknown> {
  const out = { ...definition };
  delete out.modules;
  if (kind.value === 'sub' && restrictToolsets.value) {
    out.toolsets = [...selectedToolsets.value];
  } else {
    delete out.toolsets;
  }
  return out;
}

async function save(): Promise<void> {
  error.value = null;
  const edited = buildEditedDefinition();
  if (edited === null) return;
  // Création : `catalog` impose un identifiant `G_…`, `private` le refuse avec un
  // message avant l'envoi (AgentForm.sdd `Handles`).
  if (initialRow.value === null) {
    const prefixed = id.value.startsWith('G_');
    if (catalog.value && !prefixed) {
      error.value = 'Identifiant : un agent du catalogue porte le préfixe `G_` (ex. G_ops).';
      return;
    }
    if (!catalog.value && prefixed) {
      error.value = 'Identifiant : un agent privé ne porte pas le préfixe `G_` (réservé au catalogue).';
      return;
    }
  }
  try {
    const row = initialRow.value;
    if (row !== null) {
      const initial = (row.definition ?? {}) as Record<string, unknown>;
      const changed = buildPatch(initial, edited, AGENT_SCHEMA);
      const definition = withToolsetKey({ ...initial, ...changed });
      const saved = (await repo.update(resource.value, row.id as number, { definition })) as Record<string, unknown>;
      initialRow.value = saved;
      emit('saved', saved);
    } else {
      // La création omet les champs vides : le serveur applique ses défauts.
      const body = buildCreateBody(edited, AGENT_SCHEMA);
      if (kind.value === 'sub' && restrictToolsets.value) body.toolsets = [...selectedToolsets.value];
      const saved = await repo.create(resource.value, { definition: body });
      emit('saved', saved as Record<string, unknown>);
    }
  } catch (e) {
    error.value = refusalMessage(e);
  }
}

/** Dupliquer une entrée du catalogue vers l'espace privé (corps de `duplicateToPrivate`). */
async function duplicate(): Promise<void> {
  error.value = null;
  try {
    const body = repo.duplicateToPrivate('lymaille_catalog_agents', props.row as Record<string, unknown>);
    const saved = await repo.create('lymaille_agents', body);
    emit('saved', saved as Record<string, unknown>);
  } catch (e) {
    error.value = refusalMessage(e);
  }
}
</script>

<template>
  <form class="agent-form" @submit.prevent="save">
    <ErrorCard v-if="readOnly" message="Entrée du catalogue : lecture seule pour un utilisateur ordinaire — dupliquez-la dans votre espace pour la modifier." />
    <ErrorCard v-if="error" :message="error" />

    <Field label="Identifiant">
      <input id="agent-id" v-model="id" class="field-input" type="text" :disabled="readOnly" :readonly="registered && !readOnly" placeholder="mon-agent (ou G_… pour le catalogue)" />
    </Field>
    <p v-if="registered && !readOnly" class="hint">Le nom d'un agent ne change pas après la création (refusé par le serveur).</p>

    <Field label="Nature">
      <select id="agent-kind" v-model="kind" class="field-input" :disabled="readOnly">
        <option value="work">work</option>
        <option value="config">config</option>
        <option value="sub">sub</option>
      </select>
    </Field>

    <Field label="Prompt" top-align>
      <textarea id="agent-prompt" v-model="prompt" class="field-input" rows="4" :disabled="readOnly" />
    </Field>

    <Field label="Profil">
      <select id="agent-profile" v-model="profile" class="field-input" :disabled="readOnly">
        <option value="">profil par défaut du réglage default_profile</option>
        <option v-for="candidate in profileOptions" :key="candidate" :value="candidate">{{ candidate }}</option>
      </select>
    </Field>

    <Field label="Sampling (JSON)" top-align>
      <textarea id="agent-sampling" v-model="samplingText" class="field-input" rows="3" :disabled="readOnly" placeholder="température, top_p, top_k…" />
    </Field>

    <Field label="Sandbox — limites (JSON)" top-align>
      <textarea id="agent-sandbox" v-model="sandboxText" class="field-input" rows="3" :disabled="readOnly" />
    </Field>

    <Field label="Stratégie de contexte">
      <input id="agent-context-strategy" v-model="contextStrategy" class="field-input" type="text" :disabled="readOnly" />
    </Field>

    <Field label="Agents délégables">
      <input id="agent-delegable" v-model="delegableText" class="field-input" type="text" :disabled="readOnly" placeholder="noms séparés par des virgules" />
    </Field>

    <template v-if="kind === 'sub'">
      <Field label="Schéma de sortie (JSON)" top-align>
        <textarea id="agent-output-schema" v-model="outputSchemaText" class="field-input" rows="3" :disabled="readOnly" />
      </Field>

      <Field label="Restreindre les toolsets">
        <input id="agent-restrict" v-model="restrictToolsets" type="checkbox" :disabled="readOnly" />
      </Field>

      <Field v-if="restrictToolsets" label="Toolsets" top-align>
        <CheckboxList :options="toolsetOptions" v-model="selectedToolsets" />
      </Field>
      <p v-if="!restrictToolsets" class="hint">
        Décochée : le sous-agent voit tous les toolsets du contexte de la session.
      </p>
    </template>
    <p v-else class="hint">
      Un agent de travail ou de configuration ne porte aucun toolset : ses outils sont ceux des
      toolsets que liste le contexte de la session.
    </p>

    <div class="actions">
      <button type="submit" class="btn btn-create" :disabled="readOnly">Enregistrer</button>
      <button v-if="catalog" type="button" data-testid="duplicate" class="btn" @click="duplicate">Dupliquer</button>
      <button type="button" data-testid="cancel" class="btn btn-cancel" @click="emit('cancel')">Annuler</button>
    </div>
  </form>
</template>

<style scoped>
.agent-form {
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
</style>