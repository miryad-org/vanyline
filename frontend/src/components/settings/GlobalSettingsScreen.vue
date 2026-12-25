<script setup lang="ts">
import { inject, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { ApiError } from '../../api/client';
import {
  getDefaultProfile,
  listProfileOptions,
  saveDefaultProfile,
  type DefaultProfileSetting,
  type ProfileOption,
} from '../../api/appSettingsClient';

/** Contrat : ./GlobalSettingsScreen.sdd — écran « Global » de `/settings`
 *  (administrateurs) : édite le réglage `default_profile` de `app-settings`, le profil
 *  de modèle des agents sans profil explicite. Remplace l'ancien réglage
 *  `default_model` (fournisseur, modèle, options), retiré. */

const profiles = ref<ProfileOption[]>([]);
/** Ligne `default_profile` existante (`null` : réglage absent). */
const current = ref<DefaultProfileSetting | null>(null);
const selected = ref('');
const noProfiles = ref(false);
const loadError = ref<string | null>(null);
const error = ref<string | null>(null);
const saved = ref(false);
const saving = ref(false);

function describe(err: unknown): string {
  return err instanceof ApiError ? err.message : String(err);
}

async function load() {
  try {
    profiles.value = await listProfileOptions();
    if (profiles.value.length === 0) {
      noProfiles.value = true;
      return;
    }
    const setting = await getDefaultProfile();
    current.value = setting;
    selected.value = setting?.value.profile ?? '';
  } catch (err) {
    loadError.value = describe(err);
  }
}

async function save() {
  error.value = null;
  saved.value = false;
  if (!selected.value) {
    error.value = 'Choisis un profil de modèle.';
    return;
  }
  saving.value = true;
  try {
    // POST à la création de la ligne, PUT /{id} ensuite (appSettingsClient.sdd).
    await saveDefaultProfile(current.value, selected.value);
    current.value = await getDefaultProfile();
    saved.value = true;
  } catch (err) {
    // Un 422 VNL-SET-001/002 du serveur (clé inconnue, valeur mal formée) est
    // présenté tel quel.
    error.value = describe(err);
  } finally {
    saving.value = false;
  }
}

// Saisie non enregistrée : le choix diffère du réglage enregistré (port
// facultatif fourni par la racine, `uiActions.sdd`).
const declarerSaisie = inject<((estModifie: boolean) => () => void) | null>('vanyline.unsavedInput', null);
let retirerSaisie: (() => void) | null = null;

function effaceSaisie(): void {
  retirerSaisie?.();
  retirerSaisie = null;
}

watch([selected, current], () => {
  if (selected.value === (current.value?.value.profile ?? '')) effaceSaisie();
  else if (retirerSaisie === null && declarerSaisie !== null) retirerSaisie = declarerSaisie(true);
});

onBeforeUnmount(effaceSaisie);
onMounted(load);
</script>

<template>
  <section class="global-settings">
    <h2>Profil par défaut</h2>
    <p class="global-settings__hint">
      Profil de modèle utilisé par les agents sans profil explicite.
    </p>
    <p v-if="loadError" class="global-settings__error" role="alert">{{ loadError }}</p>

    <div v-else-if="noProfiles" class="global-settings__none" data-testid="no-profiles" role="alert">
      <p>
        Aucun profil de modèle : créez d'abord un fournisseur, puis un profil de modèle
        (groupe Administration), puis revenez régler le profil par défaut ici.
      </p>
    </div>

    <template v-else>
      <label class="global-settings__field">
        <span>Profil par défaut</span>
        <select aria-label="Profil par défaut" v-model="selected">
          <option value="">— choisir —</option>
          <option v-for="p in profiles" :key="p.id" :value="p.name">{{ p.name }}</option>
        </select>
      </label>

      <p v-if="current === null" class="global-settings__hint">
        Réglage absent : le profil effectif est «&nbsp;default&nbsp;» (nom que l'application
        attend).
      </p>

      <p v-if="error" class="global-settings__error" role="alert">{{ error }}</p>
      <p v-if="saved" class="global-settings__ok" role="status">Enregistré.</p>

      <button type="button" class="global-settings__save" :disabled="saving" @click="save">
        Enregistrer
      </button>
    </template>
  </section>
</template>

<style scoped>
/* Contrats : layout.sdd (contrôles à var(--ctl-h), jetons de thème) et
   GlobalSettingsScreen.sdd. */
.global-settings {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 16px;
  max-width: 640px;
}

.global-settings__hint {
  font-size: 13px;
  color: var(--muted);
  margin: 0;
}

.global-settings__field {
  display: flex;
  flex-direction: column;
  gap: 4px;
  font-size: 13px;
  min-width: 0;
}

.global-settings__field select {
  min-height: var(--ctl-h);
  max-width: 100%;
}

.global-settings__save {
  min-height: var(--ctl-h);
  align-self: flex-start;
  padding: 0 16px;
}

.global-settings__error {
  color: var(--err);
  font-size: 13px;
  margin: 0;
}

.global-settings__ok {
  color: var(--ok);
  font-size: 13px;
  margin: 0;
}
</style>