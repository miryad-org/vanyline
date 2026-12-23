<script setup lang="ts">
// Contrat : MemorySettingsScreen.sdd `Exposes` (formulaire partagé — titre requis,
// corps), consommé par MemoryWidget.sdd (« Ajouter » / « Modifier » par section) et
// par l'écran « Mémoire » des paramètres. Création : `createMemory(scope,
// { id, title, body })` — l'`id` vient de `generateMemoryId` (titre réduit, plus 6
// caractères aléatoires) ; modification : `updateMemory(id, scope, { title, body })`.
// Au succès : `saved` émis (l'appelant fait apparaître ou mettre à jour la ligne) et
// formulaire fermé. Erreur affichée DANS le formulaire (`role="alert"`), saisie
// conservée, traduite par statut — la REST de la crate rend ses erreurs en
// `text/plain` (pas en JSON) : `422` → bornes titre/contenu, `409` → identifiant
// déjà pris, `404` → mémoire supprimée ; autre statut : message du client. Pendant
// la requête (envoi en cours) le formulaire ne se ferme pas : Annuler désactivé,
// Échap et clic extérieur sans effet — une réponse tardive ne peut pas viser un
// autre formulaire. Aucune requête hors de `memoryClient.ts` (Must).

import { computed, ref, watch } from 'vue';
import { ApiError } from '../../api/client';
import { createMemory, generateMemoryId, updateMemory } from '../../api/memoryClient';
import type { MemoryEntry, MemoryScope } from '../../api/memoryClient';
import DialogShell from './DialogShell.vue';
import Field from './Field.vue';

const open = defineModel<boolean>('open', { required: true });

const props = defineProps<{
  /** `create` : création ; `edit` : modification de la mémoire `id`. */
  mode: 'create' | 'edit';
  /** Portée de la mémoire (niveau utilisateur, ou projet avec sa référence). */
  scope: MemoryScope;
  /** Identifiant de la mémoire à modifier (mode `edit` uniquement). */
  id?: string;
  /** Préremplissage du titre (mode `edit`). */
  title?: string;
  /** Préremplissage du corps (mode `edit`). */
  body?: string;
}>();

const emit = defineEmits<{ saved: [entry: MemoryEntry] }>();

const title = ref('');
const body = ref('');
/** Erreur d'envoi (409, 422, …) — affichée dans le formulaire, saisie conservée. */
const error = ref<string | null>(null);
const busy = ref(false);

/** Verrou d'envoi : tant que la requête tourne, le formulaire ne se ferme pas —
 *  toute fermeture émise par `DialogShell` (Échap, clic extérieur, reka-ui) est
 *  ignorée ; une réponse tardive ne peut pas viser un autre formulaire. */
const dialogOpen = computed({
  get: () => open.value,
  set: (value: boolean) => {
    if (!value && busy.value) return;
    open.value = value;
  },
});

/** (Ré)initialise le formulaire à l'ouverture : préremplissage (`edit`) ou vide
 *  (`create`), sans erreur résiduelle. */
watch(
  open,
  (isOpen) => {
    if (!isOpen) return;
    title.value = props.title ?? '';
    body.value = props.body ?? '';
    error.value = null;
  },
  { immediate: true },
);

/** Erreur d'envoi lisible : la REST de la crate rend ses erreurs en `text/plain`
 *  (le client ne rend donc que le statut) — traduction par statut ; autre statut :
 *  message du client. */
function describeError(err: unknown): string {
  if (err instanceof ApiError) {
    switch (err.status) {
      case 422:
        return 'Refusé : titre non vide de 200 caractères au plus, contenu de 65 536 au plus.';
      case 409:
        return 'Cet identifiant existe déjà, réessayez.';
      case 404:
        return "Cette mémoire n'existe plus.";
      default:
        return err.message;
    }
  }
  return String(err);
}

/** Envoi : titre requis (sinon aucune requête) ; au succès `saved` puis fermeture,
 *  en erreur le message reste dans le formulaire avec la saisie conservée. */
async function submit(): Promise<void> {
  if (busy.value) return;
  if (title.value.trim() === '') {
    error.value = 'Le titre est requis.';
    return;
  }
  busy.value = true;
  error.value = null;
  try {
    const entry =
      props.mode === 'create'
        ? await createMemory(props.scope, {
            id: generateMemoryId(title.value),
            title: title.value,
            body: body.value,
          })
        : await updateMemory(props.id ?? '', props.scope, {
            title: title.value,
            body: body.value,
          });
    // Envoi terminé : le verrou d'envoi se relâche avant la fermeture, sinon le
    // garde-fou `dialogOpen` bloquerait la fermeture au succès.
    busy.value = false;
    emit('saved', entry);
    open.value = false;
  } catch (err) {
    error.value = describeError(err);
  } finally {
    busy.value = false;
  }
}
</script>

<template>
  <DialogShell
    v-model:open="dialogOpen"
    :title="mode === 'create' ? 'Ajouter une mémoire' : 'Modifier la mémoire'"
  >
    <Field label="Titre" top-align>
      <input
        v-model="title"
        class="field-input"
        data-test="memory-form-title"
        type="text"
        autocomplete="off"
      />
    </Field>
    <Field label="Corps" top-align>
      <textarea
        v-model="body"
        class="field-input mfd-body-input"
        data-test="memory-form-body"
        rows="6"
      />
    </Field>
    <p v-if="error" data-test="memory-form-error" class="mfd-error" role="alert">
      {{ error }}
    </p>
    <template #actions>
      <button
        type="button"
        class="mfd-btn"
        data-test="memory-form-submit"
        :disabled="busy"
        @click="submit"
      >
        {{ mode === 'create' ? 'Ajouter' : 'Enregistrer' }}
      </button>
      <button
        type="button"
        class="mfd-btn"
        data-test="memory-form-cancel"
        :disabled="busy"
        @click="open = false"
      >
        Annuler
      </button>
    </template>
  </DialogShell>
</template>

<style scoped>
/* Jetons de theme.css seulement ; utilisable à 360 px (le dialogue plein écran sous
   768 px vient de DialogShell). `.field-input` est le contrôle global des Field
   (style.css) — seule la zone de texte a besoin d'un réglage propre. */
.mfd-body-input {
  min-height: 96px;
  resize: vertical;
  line-height: 1.5;
}

.mfd-error {
  margin: 4px 0 0;
  color: var(--err);
  font-size: 13px;
  overflow-wrap: anywhere;
}

.mfd-btn {
  min-height: var(--ctl-h);
  padding: 0 14px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--surface-2);
  color: var(--text);
  font: inherit;
  font-size: 13px;
  cursor: pointer;
}

.mfd-btn:hover {
  border-color: var(--accent);
}

.mfd-btn:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: 2px;
}

.mfd-btn:disabled {
  color: var(--muted);
  cursor: not-allowed;
}
</style>