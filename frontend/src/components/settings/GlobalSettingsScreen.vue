<script setup lang="ts">
import { inject, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue';
import { ApiError, createApiClient, type ApiClient } from '../../api/client';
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
 *  `default_model` (fournisseur, modèle, options), retiré. Et la section
 *  « Recherche sémantique » : état et modèle d'embedding
 *  (`GET`/`PUT /api/v1/admin/embedding`, `app/src/embedding.sdd`). */

/** Route d'administration de l'embedding (`app/src/embedding.sdd`, `Exposes`). */
const ROUTE_EMBEDDING = '/api/v1/admin/embedding';

/** Intervalle de rafraîchissement du travail de vectorisation restant (`pending`). */
const INTERVALLE_VECTORISATION_MS = 5_000;

/** Le réglage d'embedding : `{provider, model, dimensions}` (corps de la `PUT` et
 *  forme de `setting` dans l'état, `app/src/embedding.sdd`). */
interface ReglageEmbedding {
  provider: string;
  model: string;
  dimensions: number;
}

/** L'état rendu par `GET /api/v1/admin/embedding`. */
interface EtatEmbedding {
  extension: boolean;
  setting: ReglageEmbedding | null;
  error: string | null;
  pending: number;
}

const client: ApiClient = createApiClient();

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

// --- Recherche sémantique (section « Recherche sémantique ») -----------------------
// État et modèle d'embedding : `GET`/`PUT /api/v1/admin/embedding`
// (`app/src/embedding.sdd`). La ressource générique `app-settings` refuse la clé
// `embedding_model` (`VNL-SET-001`) : ces deux routes sont les seules écrivaines.

/** L'état lu (`null` : pas encore lu, ou lecture impossible). */
const etat = ref<EtatEmbedding | null>(null);
/** Raison de l'échec de LECTURE de l'état (le réglage, lui, se signale par `etat.error`). */
const etatLoadError = ref<string | null>(null);
const formEmbedding = reactive({ provider: '', model: '', dimensions: '' });
const savingEmbedding = ref(false);
const embeddingError = ref<string | null>(null);
const embeddingSaved = ref(false);

/** Le formulaire n'est utilisable que lorsque l'extension `vector` est posée : sans
 *  elle, la `PUT` répond `VNL-EMB-004` et la marche à suivre est affichée. */
const embeddingDisponible = ref(false);

let minuteurVectorisation: number | null = null;

/** Lit l'état ; une réponse non-ok porte son corps brut (jamais de JSON sur ces
 *  routes en cas d'erreur). */
async function lireEtat(): Promise<EtatEmbedding> {
  const reponse = await client.open(ROUTE_EMBEDDING);
  if (!reponse.ok) {
    throw new ApiError(reponse.status, undefined, `HTTP ${reponse.status}`);
  }
  return (await reponse.json()) as EtatEmbedding;
}

/** Écrit le modèle : `PUT` du corps `{provider, model, dimensions}` ; un refus du
 *  serveur est rendu TEL QUEL (corps brut, marqueur `VNL-EMB-*` compris). */
async function ecrireEtat(reglage: ReglageEmbedding): Promise<void> {
  const reponse = await client.open(ROUTE_EMBEDDING, { method: 'PUT', body: reglage });
  if (!reponse.ok) {
    throw new ApiError(reponse.status, undefined, await reponse.text());
  }
}

function arreteVectorisation(): void {
  if (minuteurVectorisation !== null) {
    window.clearInterval(minuteurVectorisation);
    minuteurVectorisation = null;
  }
}

/** Replanifie la lecture périodique tant que du travail reste (`pending > 0`) ;
 *  à zéro, plus aucune requête. */
function planifieVectorisation(): void {
  arreteVectorisation();
  if (etat.value !== null && etat.value.pending > 0) {
    minuteurVectorisation = window.setInterval(() => {
      void chargerEtat();
    }, INTERVALLE_VECTORISATION_MS);
  }
}

async function chargerEtat(): Promise<void> {
  try {
    etat.value = await lireEtat();
    embeddingDisponible.value = etat.value.extension;
    etatLoadError.value = null;
  } catch (err) {
    // Extension inconnue : le formulaire reste désactivé plutôt que d'envoyer une
    // `PUT` dont on ignore qu'elle sera refusée.
    etatLoadError.value = describe(err);
  } finally {
    planifieVectorisation();
  }
}

/** Enregistrer un modèle change le fournisseur en cours : tout est revectorisé. La
 *  confirmation le dit avant tout appel (`dsd/app/semantic.md#FR-2`). */
async function enregistrerEmbedding(): Promise<void> {
  embeddingError.value = null;
  embeddingSaved.value = false;
  const fournisseur = formEmbedding.provider.trim();
  const modele = formEmbedding.model.trim();
  const dimensions = Number(formEmbedding.dimensions);
  if (fournisseur === '' || modele === '' || !Number.isInteger(dimensions) || dimensions <= 0) {
    embeddingError.value = 'Renseigne le fournisseur, le nom du modèle et sa dimension.';
    return;
  }
  const continueConfirmee = window.confirm(
    'Enregistrer ce modèle revectorise tout le contenu déjà indexé : cela peut être '
      + 'long et la recherche sémantique sera incomplète entre-temps. Continuer ?',
  );
  if (!continueConfirmee) return;
  savingEmbedding.value = true;
  try {
    await ecrireEtat({ provider: fournisseur, model: modele, dimensions });
    embeddingSaved.value = true;
    await chargerEtat();
  } catch (err) {
    // Un refus du serveur (`VNL-EMB-001/002/003/004`) est affiché tel quel.
    embeddingError.value = describe(err);
  } finally {
    savingEmbedding.value = false;
  }
}

onMounted(chargerEtat);
onBeforeUnmount(arreteVectorisation);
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

    <section class="global-settings__semantic" data-testid="semantic-search">
      <h3>Recherche sémantique</h3>
      <p class="global-settings__hint">
        Modèle d'embedding utilisé pour retrouver les entrées de veille, les mémoires et les
        skills par le sens.
      </p>

      <p v-if="etatLoadError" class="global-settings__error" role="alert">{{ etatLoadError }}</p>

      <template v-else-if="etat !== null">
        <p v-if="!etat.extension" class="global-settings__hint" data-testid="semantic-no-pgvector">
          L'extension <code>pgvector</code> n'est pas installée : la recherche sémantique est
          désactivée. Installez-la dans la base (par exemple
          <code>CREATE EXTENSION vector;</code>) — le rôle de l'application n'a pas le droit de
          le faire — puis redémarrez l'application.
        </p>
        <p v-else-if="etat.setting === null" data-testid="semantic-no-model">
          Aucun modèle d'embedding : déclarez-en un ci-dessous pour activer la recherche.
        </p>
        <p v-else data-testid="semantic-model">
          Modèle déclaré : <strong>{{ etat.setting.provider }}</strong> /
          {{ etat.setting.model }} ({{ etat.setting.dimensions }} dimensions).
        </p>

        <p v-if="etat.error !== null" class="global-settings__error" role="alert" data-testid="semantic-error">
          {{ etat.error }}
        </p>
        <p v-if="etat.pending > 0" class="global-settings__hint" role="status" data-testid="semantic-pending">
          Vectorisation en cours : {{ etat.pending }} élément<span v-if="etat.pending > 1">s</span>
          restant<span v-if="etat.pending > 1">s</span>. La recherche est incomplète jusqu'à la
          fin.
        </p>

        <form class="global-settings__semantic-form" @submit.prevent="enregistrerEmbedding">
          <label class="global-settings__field">
            <span>Fournisseur</span>
            <input
              v-model="formEmbedding.provider"
              type="text"
              aria-label="Fournisseur d'embedding"
              :disabled="!embeddingDisponible"
            />
          </label>
          <label class="global-settings__field">
            <span>Modèle</span>
            <input
              v-model="formEmbedding.model"
              type="text"
              aria-label="Modèle d'embedding"
              :disabled="!embeddingDisponible"
            />
          </label>
          <label class="global-settings__field">
            <span>Dimension</span>
            <input
              v-model="formEmbedding.dimensions"
              type="number"
              min="1"
              aria-label="Dimension des vecteurs"
              :disabled="!embeddingDisponible"
            />
          </label>

          <p v-if="embeddingError" class="global-settings__error" role="alert" data-testid="semantic-save-error">
            {{ embeddingError }}
          </p>
          <p v-if="embeddingSaved" class="global-settings__ok" role="status">
            Modèle enregistré : il est vérifié par un appel réel avant d'être appliqué.
          </p>

          <button
            type="submit"
            class="global-settings__save"
            :disabled="!embeddingDisponible || savingEmbedding"
          >
            Enregistrer le modèle
          </button>
        </form>
      </template>
    </section>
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

.global-settings__field input {
  min-height: var(--ctl-h);
  max-width: 100%;
}

.global-settings__save {
  min-height: var(--ctl-h);
  align-self: flex-start;
  padding: 0 16px;
}

.global-settings__semantic {
  display: flex;
  flex-direction: column;
  gap: 12px;
  margin-top: 8px;
  padding-top: 16px;
  border-top: 1px solid var(--border);
}

.global-settings__semantic h3 {
  margin: 0;
  font-size: 15px;
}

.global-settings__semantic-form {
  display: flex;
  flex-direction: column;
  gap: 12px;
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