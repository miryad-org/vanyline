<script setup lang="ts">
import { computed, ref } from 'vue';
import { useResourceRepo } from '../resourceRepo';
import { buildCreateBody, buildPatch } from '../config-forms';
import type { FieldSchemaMap } from '../config-forms';
import ErrorCard from '../../common/ErrorCard.vue';
import Field from '../../common/Field.vue';

/** Contrat : `ProviderForm.sdd` — formulaire de la ressource `lymaille_providers` (réservé à
 *  l'administrateur). Création et modification passent par `useResourceRepo()` ; la mise à jour
 *  envoie la ligne COMPLÈTE fusionnée, un champ vidé étant transmis vidé. `auth` est une RÉFÉRENCE
 *  de secret (champ de texte lisible, jamais une clé d'API — `AC-4`) : aucun champ de valeur de
 *  secret. L'action « Lister les modèles » appelle `probeProviderModels(id)` ; la liste n'est
 *  jamais persistée. */

const props = defineProps<{ row?: Record<string, unknown> | null }>();
const emit = defineEmits<{ saved: [row: Record<string, unknown>]; cancel: [] }>();

const repo = useResourceRepo();

/** Schéma de la définition (`lymaille::Provider`) : les colonnes `name`/`kind`/`level` de la ligne
 *  en sont des copies dérivées par les hooks de miryad-core. */
const PROVIDER_SCHEMA: FieldSchemaMap = {
  name: { kind: 'text', required: true },
  kind: { kind: 'text', required: true },
  address: { kind: 'text', required: true },
  auth: { kind: 'nullableText' },
  level: { kind: 'text', required: true },
};

/** Types connus (proposition d'UI ; le texte libre reste possible pour un autre). */
const KNOWN_KINDS = ['openai', 'ollama', 'vllm'];

function refusalMessage(e: unknown): string {
  const err = e as { status?: number; code?: string; message?: string } | null;
  if (err?.status === 403) return `Droits insuffisants — ${err.message ?? 'refusé par le serveur'}`;
  const code = err?.code ? `${err.code} : ` : '';
  return `${code}${err?.message ?? String(e)}`;
}

const prov0 = (props.row?.provider ?? {}) as Record<string, unknown>;

const name = ref(String(props.row?.name ?? prov0.name ?? ''));
const kind = ref(String(prov0.kind ?? 'openai'));
const address = ref(String(prov0.address ?? ''));
const auth = ref(typeof prov0.auth === 'string' ? (prov0.auth as string) : '');
const level = ref<'user' | 'shared'>(prov0.level === 'shared' ? 'shared' : 'user');

const error = ref<string | null>(null);
const models = ref<string[] | null>(null);
const initialRow = ref<Record<string, unknown> | null>(props.row ?? null);

/** Ligne enregistrée : l'essai « Lister les modèles » a besoin de son identifiant. */
const registered = computed(() => initialRow.value !== null);

/** Essai « Lister les modèles » (administrateur) : la liste est affichée, jamais persistée ; un
 *  échec (502/504/422) est présenté avec son message. */
async function listModels(): Promise<void> {
  error.value = null;
  models.value = null;
  const row = initialRow.value;
  if (row === null) return;
  try {
    models.value = await repo.probeProviderModels(row.id as number);
  } catch (e) {
    error.value = refusalMessage(e);
  }
}

/** Définition (`lymaille::Provider`) reconstruite depuis le formulaire : références seules, `auth`
 *  vidé est transmis vidé (`null`). */
function buildEditedProvider(): Record<string, unknown> {
  return {
    name: name.value,
    kind: kind.value,
    address: address.value,
    auth: auth.value === '' ? null : auth.value,
    level: level.value,
  };
}

async function save(): Promise<void> {
  error.value = null;
  // La référence de secret nomme une variable `VNL_SECRET_…` de l'application :
  // un autre nom est refusé avant l'envoi (ProviderForm.sdd `Handles`).
  if (auth.value !== '' && !auth.value.startsWith('VNL_SECRET_')) {
    error.value = 'Référence du secret : un nom de variable `VNL_SECRET_…` de l\'application est attendu.';
    return;
  }
  const edited = buildEditedProvider();
  try {
    const row = initialRow.value;
    if (row !== null) {
      const initial = (row.provider ?? {}) as Record<string, unknown>;
      const changed = buildPatch(initial, edited, PROVIDER_SCHEMA);
      const patch = { provider: { ...initial, ...changed } };
      const saved = (await repo.update('lymaille_providers', row.id as number, patch)) as Record<string, unknown>;
      initialRow.value = saved;
      emit('saved', saved);
    } else {
      // La création omet les champs vides : le serveur applique ses défauts.
      const body = buildCreateBody(edited, PROVIDER_SCHEMA);
      const saved = (await repo.create('lymaille_providers', { provider: body })) as Record<string, unknown>;
      initialRow.value = saved;
      emit('saved', saved);
    }
  } catch (e) {
    error.value = refusalMessage(e);
  }
}
</script>

<template>
  <form class="provider-form" @submit.prevent="save">
    <ErrorCard v-if="error" :message="error" />

    <Field label="Nom">
      <input id="provider-name" v-model="name" class="field-input" type="text" :readonly="registered" />
    </Field>
    <p v-if="registered" class="hint">Le nom d'un fournisseur ne change pas (refusé par le serveur).</p>

    <Field label="Type">
      <input id="provider-kind" v-model="kind" class="field-input" type="text" list="provider-kind-options" placeholder="openai, ollama, vllm… (texte libre)" />
      <datalist id="provider-kind-options">
        <option v-for="candidate in KNOWN_KINDS" :key="candidate" :value="candidate" />
      </datalist>
    </Field>

    <Field label="Adresse du point d'accès">
      <input id="provider-address" v-model="address" class="field-input" type="text" placeholder="https://…" />
    </Field>

    <Field label="Référence du secret (variable VNL_SECRET_…, nom jamais la clé)">
      <input id="provider-auth" v-model="auth" class="field-input" type="text" placeholder="VNL_SECRET_…" />
    </Field>

    <Field label="Niveau">
      <select id="provider-level" v-model="level" class="field-input">
        <option value="user">user</option>
        <option value="shared">shared</option>
      </select>
    </Field>

    <div class="actions">
      <button type="submit" class="btn btn-create">Enregistrer</button>
      <button
        v-if="registered"
        type="button"
        data-testid="list-models"
        class="btn"
        @click="listModels"
      >
        Lister les modèles
      </button>
      <button type="button" data-testid="cancel" class="btn btn-cancel" @click="emit('cancel')">Annuler</button>
    </div>

    <div v-if="models" data-testid="provider-models" class="models-list">
      <p v-for="candidate in models" :key="candidate" class="model-line">{{ candidate }}</p>
      <p v-if="models.length === 0" class="hint">Aucun modèle listé.</p>
    </div>
  </form>
</template>

<style scoped>
.provider-form {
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
.models-list {
  margin-top: 16px;
  border: 1px solid #1c1c2a;
  border-radius: 8px;
  padding: 8px 12px;
}
.model-line {
  font-size: 13px;
  margin: 4px 0;
}
</style>