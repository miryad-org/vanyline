<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { useResourceRepo } from '../resourceRepo';
import { buildCreateBody, buildPatch } from '../config-forms';
import type { FieldSchemaMap } from '../config-forms';
import ErrorCard from '../../common/ErrorCard.vue';
import Field from '../../common/Field.vue';

/** Contrat : `ProfileForm.sdd` — formulaire de la ressource `lymaille_profiles` (réservé à
 *  l'administrateur). Création et modification passent par `useResourceRepo()` ; la mise à jour
 *  envoie la ligne COMPLÈTE fusionnée, un champ optionnel vidé étant transmis vidé (`null`). Le
 *  modèle est choisi parmi ceux du fournisseur (« Lister les modèles », `probeProviderModels`)
 *  quand la liste est disponible, texte libre sinon. La liste de modèles n'est jamais persistée. */

const props = defineProps<{ row?: Record<string, unknown> | null }>();
const emit = defineEmits<{ saved: [row: Record<string, unknown>]; cancel: [] }>();

const repo = useResourceRepo();

/** Schéma de la vue éditable : la définition (`profile`, `lymaille::ModelProfile`) est envoyée en
 *  entière à chaque modification. */
const PROFILE_VIEW_SCHEMA: FieldSchemaMap = {
  profile: { kind: 'object', required: true },
};

function refusalMessage(e: unknown): string {
  const err = e as { status?: number; code?: string; message?: string } | null;
  if (err?.status === 403) return `Droits insuffisants — ${err.message ?? 'refusé par le serveur'}`;
  const code = err?.code ? `${err.code} : ` : '';
  return `${code}${err?.message ?? String(e)}`;
}

const prof0 = (props.row?.profile ?? {}) as Record<string, unknown>;
const sampling0 = (prof0.sampling ?? {}) as Record<string, unknown>;

const name = ref(String(props.row?.name ?? prof0.name ?? ''));
const provider = ref(String(prof0.provider ?? ''));
const model = ref(String(prof0.model ?? ''));
/** Champs numériques : un `<input type="number">` peut rendre un NOMBRE (v-model)
 *  ou une chaîne (saisie, champ vidé) — les deux formes sont acceptées. */
const contextSize = ref<string | number>(prof0.context_size === undefined || prof0.context_size === null ? '' : String(prof0.context_size));
const maxResponse = ref<string | number>(prof0.max_response === undefined || prof0.max_response === null ? '' : String(prof0.max_response));
/** Outils : oui / non / défaut (non défini ⇒ `null`, transmis vidé). */
const toolsChoice = ref<'yes' | 'no' | ''>(
  prof0.tools === true ? 'yes' : prof0.tools === false ? 'no' : '',
);
/** Case « Voit les images » (`vision`), décochée par défaut : cochée ⇒ `vision: true`,
 *  décochée ⇒ `vision: null` ; sans elle un envoi d'image est refusé par lymaille. */
const vision = ref(prof0.vision === true);
const temperature = ref<string | number>(sampling0.temperature === undefined || sampling0.temperature === null ? '' : String(sampling0.temperature));
const topP = ref<string | number>(sampling0.top_p === undefined || sampling0.top_p === null ? '' : String(sampling0.top_p));
const topK = ref<string | number>(sampling0.top_k === undefined || sampling0.top_k === null ? '' : String(sampling0.top_k));
const tokenizationHint = ref<string | number>(prof0.tokenization_hint === undefined || prof0.tokenization_hint === null ? '' : String(prof0.tokenization_hint));
const concurrency = ref<string | number>(prof0.concurrency === undefined || prof0.concurrency === null ? '' : String(prof0.concurrency));
/** Rejeu du raisonnement : `none` | `intra_turn` | `all_turns` (vide ⇒ non défini, `null`). */
const replay = ref<'none' | 'intra_turn' | 'all_turns' | ''>(
  prof0.replay === 'none' || prof0.replay === 'intra_turn' || prof0.replay === 'all_turns'
    ? (prof0.replay as 'none' | 'intra_turn' | 'all_turns')
    : '',
);
/** Plafond en caractères du texte de raisonnement (`reasoning_events.cap_chars`) : champ vide
 *  ⇒ `null` (réglage par défaut de l'amont, actif) ; `0` est accepté et supprime tout le texte
 *  de raisonnement. */
const reasoningEvents0 = (prof0.reasoning_events ?? null) as Record<string, unknown> | null;
const reasoningCap = ref<string | number>(
  reasoningEvents0 !== null && reasoningEvents0.cap_chars !== undefined && reasoningEvents0.cap_chars !== null
    ? String(reasoningEvents0.cap_chars)
    : '',
);
/** Effort de raisonnement (`sampling.extra.reasoning_effort`, que lymaille transmet déjà) :
 *  vide par défaut, suggestions `minimal`/`low`/`medium`/`high` ou valeur libre. Vide ⇒ la clé
 *  est retirée de `extra` (jamais `null` dans `extra`) ; les autres clés de `extra` survivent. */
const extra0 = (sampling0.extra ?? null) as Record<string, unknown> | null;
const reasoningEffort = ref(
  extra0 !== null && extra0.reasoning_effort !== undefined && extra0.reasoning_effort !== null
    ? String(extra0.reasoning_effort)
    : '',
);

const error = ref<string | null>(null);
const providers = ref<{ id: number; name: string }[]>([]);
/** Modèles du fournisseur sélectionné, lus par « Lister les modèles » — jamais persistés. */
const modelOptions = ref<string[]>([]);
const initialRow = ref<Record<string, unknown> | null>(props.row ?? null);

/** Ligne enregistrée : le nom est figé en modification (le serveur le refuse). */
const registered = computed(() => initialRow.value !== null);

/** Fournisseurs connus (liste des noms pour le sélecteur, identifiants pour l'essai). */
onMounted(async () => {
  try {
    const res = await repo.list('lymaille_providers', { all: true });
    providers.value = res.items
      .map((item) => ({ id: item.id as number, name: String(item.name ?? '') }))
      .filter((item) => item.name !== '');
  } catch (e) {
    error.value = refusalMessage(e);
  }
});

/** Le modèle est choisi parmi ceux du fournisseur quand la liste est lue ; texte libre sinon. */
const modelIsChoice = computed(() => modelOptions.value.length > 0);

/** Avertissement : une taille de contexte inconnue — lymaille refuse d'ouvrir une session sans
 *  elle. Le champ numérique peut rendre un nombre : la forme est normalisée avant la lecture. */
const contextSizeMissing = computed(() => String(contextSize.value ?? '').trim() === '');

/** Nombre optionnel : accepte la valeur que rend un `<input type="number">` — nombre ou
 *  chaîne (y compris vidée) — ; vide ou non numérique ⇒ `null` (transmis vidé). */
function optionalNumber(value: unknown): number | null {
  if (typeof value === 'number') return Number.isFinite(value) ? value : null;
  const trimmed = String(value ?? '').trim();
  if (trimmed === '') return null;
  const parsed = Number(trimmed);
  return Number.isFinite(parsed) ? parsed : null;
}

/** Essai « Lister les modèles » du fournisseur sélectionné (administrateur). */
async function listModels(): Promise<void> {
  error.value = null;
  const selected = providers.value.find((item) => item.name === provider.value);
  if (selected === undefined) {
    error.value = 'Choisissez d\'abord un fournisseur.';
    return;
  }
  try {
    modelOptions.value = await repo.probeProviderModels(selected.id);
  } catch (e) {
    modelOptions.value = [];
    error.value = refusalMessage(e);
  }
}

/** Profil complet (`lymaille::ModelProfile`) reconstruit depuis le formulaire : les champs
 *  optionnels vidés sont envoyés vidés (`null`), et les clés de `sampling` que le
 *  formulaire n'édite pas (`extra`…) sont conservées telles quelles. */
function buildEditedProfile(): Record<string, unknown> {
  // Les clés non éditées de `sampling` survivent à la reconstruction.
  const { temperature: _temperature, top_p: _topP, top_k: _topK, ...restSampling } = sampling0;
  // « Effort de raisonnement » : la clé éditée `reasoning_effort` de `extra` ; les autres clés
  // de `extra` survivent, et revenu à vide la clé est retirée (jamais `null` dans `extra`).
  const { reasoning_effort: _reasoningEffort, ...restExtra } = extra0 ?? {};
  const reasoningEffortValue = String(reasoningEffort.value ?? '').trim();
  const sampling: Record<string, unknown> = {
    ...restSampling,
    temperature: optionalNumber(temperature.value),
    top_p: optionalNumber(topP.value),
    top_k: optionalNumber(topK.value),
  };
  if (reasoningEffortValue !== '') {
    sampling.extra = { ...restExtra, reasoning_effort: reasoningEffortValue };
  } else if (extra0 !== null) {
    sampling.extra = restExtra;
  }
  const reasoningCapValue = optionalNumber(reasoningCap.value);
  const profile: Record<string, unknown> = {
    name: name.value,
    provider: provider.value,
    model: model.value,
    context_size: optionalNumber(contextSize.value),
    max_response: optionalNumber(maxResponse.value),
    tools: toolsChoice.value === '' ? null : toolsChoice.value === 'yes',
    // Vision : cochée ⇒ true ; décochée ⇒ null (clé présente, le modèle ne voit pas les images).
    vision: vision.value ? true : null,
    sampling,
    tokenization_hint: optionalNumber(tokenizationHint.value),
    concurrency: optionalNumber(concurrency.value),
    replay: replay.value === '' ? null : replay.value,
    // Plafond du raisonnement : vide ⇒ null (clé présente, réglage par défaut de l'amont) ;
    // 0 est un plafond légal, pas une valeur vide.
    reasoning_events: reasoningCapValue === null ? null : { cap_chars: reasoningCapValue },
  };
  return profile;
}

async function save(): Promise<void> {
  error.value = null;
  const view: Record<string, unknown> = { profile: buildEditedProfile() };
  try {
    const row = initialRow.value;
    if (row !== null) {
      const initial: Record<string, unknown> = { profile: row.profile ?? {} };
      const patch = buildPatch(initial, view, PROFILE_VIEW_SCHEMA);
      const saved = (await repo.update('lymaille_profiles', row.id as number, patch)) as Record<string, unknown>;
      initialRow.value = saved;
      emit('saved', saved);
    } else {
      // La création omet les champs vides : le serveur applique ses défauts.
      const body = buildCreateBody(view, PROFILE_VIEW_SCHEMA);
      const saved = (await repo.create('lymaille_profiles', body)) as Record<string, unknown>;
      initialRow.value = saved;
      emit('saved', saved);
    }
  } catch (e) {
    error.value = refusalMessage(e);
  }
}
</script>

<template>
  <form class="profile-form" @submit.prevent="save">
    <ErrorCard v-if="error" :message="error" />

    <Field label="Nom">
      <input id="profile-name" v-model="name" class="field-input" type="text" :readonly="registered" />
    </Field>
    <p v-if="registered" class="hint">Le nom d'un profil ne change pas après la création (refusé par le serveur).</p>

    <Field label="Fournisseur">
      <select id="profile-provider" v-model="provider" class="field-input">
        <option value="">—</option>
        <option v-for="item in providers" :key="item.id" :value="item.name">{{ item.name }}</option>
      </select>
    </Field>

    <div class="model-row">
      <Field label="Modèle">
        <select v-if="modelIsChoice" id="profile-model" v-model="model" class="field-input">
          <option v-for="candidate in modelOptions" :key="candidate" :value="candidate">{{ candidate }}</option>
        </select>
        <input v-else id="profile-model" v-model="model" class="field-input" type="text" placeholder="nom du modèle" />
      </Field>
      <button type="button" data-testid="list-models" class="btn" @click="listModels">Lister les modèles</button>
    </div>
    <p v-if="modelIsChoice" class="hint">Liste lue du fournisseur — jamais persistée par le formulaire.</p>

    <Field label="Taille de contexte">
      <input id="profile-context-size" v-model="contextSize" class="field-input" type="number" min="1" />
    </Field>
    <p v-if="contextSizeMissing" data-testid="context-size-warning" class="warning">
      Taille de contexte inconnue : lymaille refuse d'ouvrir une session sans elle. Renseignez-la.
    </p>

    <Field label="Réponse maximale">
      <input id="profile-max-response" v-model="maxResponse" class="field-input" type="number" min="1" />
    </Field>

    <Field label="Outils">
      <select id="profile-tools" v-model="toolsChoice" class="field-input">
        <option value="">défaut (non défini)</option>
        <option value="yes">oui</option>
        <option value="no">non</option>
      </select>
    </Field>

    <Field label="Vision">
      <span class="checkbox-row">
        <input id="profile-vision" v-model="vision" type="checkbox" />
        Voit les images
      </span>
      <p class="hint">Sans elle, un envoi d'image est refusé (lymaille).</p>
    </Field>

    <Field label="Température">
      <input id="profile-temperature" v-model="temperature" class="field-input" type="number" step="any" />
    </Field>

    <Field label="Top p">
      <input id="profile-top-p" v-model="topP" class="field-input" type="number" step="any" />
    </Field>

    <Field label="Top k">
      <input id="profile-top-k" v-model="topK" class="field-input" type="number" step="1" />
    </Field>

    <Field label="Indice de tokenisation">
      <input id="profile-tokenization-hint" v-model="tokenizationHint" class="field-input" type="number" step="1" />
    </Field>

    <Field label="Concurrence">
      <input id="profile-concurrency" v-model="concurrency" class="field-input" type="number" step="1" />
    </Field>

    <Field label="Rejeu du raisonnement (replay)">
      <select id="profile-replay" v-model="replay" class="field-input">
        <option value="">— non défini</option>
        <option value="none">none</option>
        <option value="intra_turn">intra_turn</option>
        <option value="all_turns">all_turns</option>
      </select>
    </Field>

    <Field label="Plafond du raisonnement (caractères)">
      <input id="profile-reasoning-cap" v-model="reasoningCap" class="field-input" type="number" min="0" step="1" />
    </Field>
    <p class="hint">Vide : réglage par défaut de l'amont (actif). 0 supprime tout le texte de raisonnement.</p>

    <Field label="Effort de raisonnement">
      <input
        id="profile-reasoning-effort"
        v-model="reasoningEffort"
        class="field-input"
        type="text"
        list="profile-reasoning-effort-options"
        placeholder="minimal, low, medium, high — ou valeur libre"
      />
      <datalist id="profile-reasoning-effort-options">
        <option value="minimal" />
        <option value="low" />
        <option value="medium" />
        <option value="high" />
      </datalist>
    </Field>
    <p class="hint">Vide : réglage par défaut de l'amont. Porté par sampling.extra.reasoning_effort.</p>

    <div class="actions">
      <button type="submit" class="btn btn-create">Enregistrer</button>
      <button type="button" data-testid="cancel" class="btn btn-cancel" @click="emit('cancel')">Annuler</button>
    </div>
  </form>
</template>

<style scoped>
.profile-form {
  max-width: 760px;
}
.hint {
  font-size: 12px;
  color: #6a7185;
  margin: 4px 0 12px;
}
.warning {
  font-size: 12px;
  color: #b4830e;
  margin: 4px 0 12px;
}
.model-row {
  display: flex;
  gap: 8px;
  align-items: start;
}
.checkbox-row {
  display: flex;
  gap: 8px;
  align-items: center;
}
.model-row > :first-child {
  flex: 1;
}
.actions {
  display: flex;
  gap: 8px;
  margin-top: 16px;
}
</style>