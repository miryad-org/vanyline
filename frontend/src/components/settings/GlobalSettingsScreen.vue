<script setup lang="ts">
import { computed, inject, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue';
import { ApiError, createApiClient, type ApiClient } from '../../api/client';
import { createResourceClient, type ResourceClient } from '../../api/resourceClient';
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
 *  (`GET`/`PUT /api/v1/admin/embedding`, `app/src/embedding.sdd`), le fournisseur et
 *  le modèle se choisissant dans des listes (`lymaille_providers` et sa sonde). */

/** Route d'administration de l'embedding (`app/src/embedding.sdd`, `Exposes`). */
const ROUTE_EMBEDDING = '/api/v1/admin/embedding';

/** Intervalle de rafraîchissement du travail de vectorisation restant (`pending`). */
const INTERVALLE_VECTORISATION_MS = 5_000;

/** Corps de la `PUT` : `{provider, model, query_prefix?, passage_prefix?}`. La dimension
 *  n'est jamais saisie — le serveur la mesure (`app/src/embedding.sdd`). Les préfixes sont
 *  facultatifs : OMIS du corps quand vides ; les espaces de fin sont conservés
 *  (`Scenario: préfixes du modèle d'embedding`). */
interface CorpsEmbedding {
  provider: string;
  model: string;
  /** Préfixe placé devant les questions ; absent du corps quand vide. */
  query_prefix?: string;
  /** Préfixe placé devant les documents ; absent du corps quand vide. */
  passage_prefix?: string;
}

/** Le réglage relu dans l'état : la dimension y est portée, mesurée. Les préfixes sont
 *  absents d'un réglage enregistré avant l'ajout des préfixes (`app/src/embedding.sdd`,
 *  `Scenario: préfixes de requête et de document`). */
interface ReglageEmbedding {
  provider: string;
  model: string;
  dimensions: number;
  /** Préfixe placé devant les questions ; absent du réglage. */
  query_prefix?: string;
  /** Préfixe placé devant les documents ; absent du réglage. */
  passage_prefix?: string;
}

/** L'état rendu par `GET /api/v1/admin/embedding`. */
interface EtatEmbedding {
  extension: boolean;
  setting: ReglageEmbedding | null;
  error: string | null;
  pending: number;
}

/** Ligne de `lymaille_providers` : identifiant (sonde) et nom (choix, corps de la
 *  `PUT`). */
interface Fournisseur {
  id: number;
  name: string;
}

const client: ApiClient = createApiClient();
const resources: ResourceClient = createResourceClient();

const profiles = ref<ProfileOption[]>([]);
/** Ligne `default_profile` existante (`null` : réglage absent). */
const current = ref<DefaultProfileSetting | null>(null);
const selected = ref('');
const noProfiles = ref(false);
const loadError = ref<string | null>(null);
const error = ref<string | null>(null);
const saved = ref(false);
const saving = ref(false);

/** Message du premier refus rendu (sans préfixe : le serveur parle déjà). */
function describe(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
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
const formEmbedding = reactive({
  provider: '',
  model: '',
  /** Préfixe de requête — facultatif ; JAMAIS trimé (les espaces de fin sont conservés,
   *  `Scenario: préfixes du modèle d'embedding`). */
  queryPrefix: '',
  /** Préfixe de document — facultatif ; jamais trimé. */
  passagePrefix: '',
});
const savingEmbedding = ref(false);
const embeddingError = ref<string | null>(null);
const embeddingSaved = ref(false);

/** Fournisseurs déclarés (`lymaille_providers`) : les noms se choisissent, les
 *  identifiants servent à la sonde. */
const fournisseurs = ref<Fournisseur[]>([]);
/** Raison de l'échec de lecture de la liste des fournisseurs. */
const fournisseursError = ref<string | null>(null);
/** Modèles rendus par la sonde du fournisseur choisi — jamais persistés. */
const modelOptions = ref<string[]>([]);
/** Raison de l'échec de la sonde (affichée telle quelle). */
const modelProbeError = ref<string | null>(null);
/** Compteur de génération des sondes : seule la dernière sonde lancée peut écrire
 *  (`Scenario: une sonde tardive ne remplace rien`). */
let generationSonde = 0;
/** La sonde du fournisseur choisi est-elle en cours (pas encore répondue) ? */
const modelProbeEnCours = ref(false);

/** Le modèle se choisit dans la liste tant qu'elle est remplie ; sinon il se saisit
 *  au clavier (sonde en échec ou liste vide). */
const modelIsChoice = computed(() => modelOptions.value.length > 0);

/** Options du modèle : la liste sondée, à laquelle le modèle déjà porté (réglage
 *  enregistré, saisi) est ajouté s'il n'y figure pas — il reste alors choisi. */
const modelChoices = computed(() => {
  const choices = [...modelOptions.value];
  const porte = formEmbedding.model.trim();
  if (porte !== '' && !choices.includes(porte)) choices.unshift(porte);
  return choices;
});

/** Le réglage a-t-il déjà été porté dans le formulaire ? Le rafraîchissement
 *  périodique de l'état ne doit pas écraser un choix en cours. */
let formulePreselectionnee = false;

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

/** Écrit le modèle : `PUT` du corps `{provider, model}` ; un refus du serveur est
 *  rendu TEL QUEL (corps brut, marqueur `VNL-EMB-*` compris). */
async function ecrireEtat(reglage: CorpsEmbedding): Promise<void> {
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

/** Lit les fournisseurs (`lymaille_providers`, pagination suivie). Une liste vide ou
 *  une lecture en échec laissent le fournisseur au choix vide. */
async function chargerFournisseurs(): Promise<void> {
  try {
    const page = await resources.list<{ id?: unknown; name?: unknown }>('lymaille_providers', { all: true });
    fournisseurs.value = page.items
      .map((ligne) => ({ id: Number(ligne.id), name: String(ligne.name ?? '') }))
      .filter((ligne) => ligne.name !== '');
    fournisseursError.value = null;
  } catch (err) {
    fournisseurs.value = [];
    fournisseursError.value = describe(err);
  }
  // Le réglage lu avant la liste des fournisseurs attend sa sonde.
  if (formEmbedding.provider !== '' && modelOptions.value.length === 0) await chargerModeles();
}

/** Sonde du fournisseur choisi : la liste des modèles se charge à son choix, sans
 *  bouton. Une sonde en échec ou une liste vide rendent le modèle saisissable. */
async function chargerModeles(): Promise<void> {
  modelProbeError.value = null;
  modelOptions.value = [];
  const fournisseur = fournisseurs.value.find((item) => item.name === formEmbedding.provider);
  // Compteur de génération : si le fournisseur est CHOISI à nouveau pendant que la
  // sonde court, seules les réponses de la dernière sonde lancée sont appliquées —
  // résultat ET erreur d'une sonde périmée sont ignorés (`Scenario: une sonde
  // tardive ne remplace rien`).
  const generation = ++generationSonde;
  if (fournisseur === undefined) {
    modelProbeEnCours.value = false;
    return;
  }
  modelProbeEnCours.value = true;
  try {
    const modeles = await resources.probeProviderModels(fournisseur.id);
    if (generation !== generationSonde) return;
    modelOptions.value = modeles;
  } catch (err) {
    if (generation !== generationSonde) return;
    modelOptions.value = [];
    modelProbeError.value = describe(err);
  } finally {
    if (generation === generationSonde) modelProbeEnCours.value = false;
  }
}

/** Choix du fournisseur par l'administrateur : le modèle choisi appartient au
 *  fournisseur précédent, il est oublié puis sa liste est sondée. */
async function choisirFournisseur(): Promise<void> {
  formEmbedding.model = '';
  await chargerModeles();
}

async function chargerEtat(): Promise<void> {
  try {
    etat.value = await lireEtat();
    embeddingDisponible.value = etat.value.extension;
    etatLoadError.value = null;
    if (!formulePreselectionnee) {
      // Le réglage enregistré est présélectionné (une seule fois : le
      // rafraîchissement périodique ne touche pas au formulaire). Les préfixes sont
      // conservés tels quels — espaces de fin compris (`Scenario: préfixes du modèle
      // d'embedding`) ; un réglage sans préfixe laisse les champs vides.
      formulePreselectionnee = true;
      const reglage = etat.value.setting;
      formEmbedding.provider = reglage?.provider ?? '';
      formEmbedding.model = reglage?.model ?? '';
      formEmbedding.queryPrefix = reglage?.query_prefix ?? '';
      formEmbedding.passagePrefix = reglage?.passage_prefix ?? '';
      await chargerModeles();
    }
  } catch (err) {
    // Extension inconnue : le formulaire reste désactivé plutôt que d'envoyer une
    // `PUT` dont on ignore qu'elle sera refusée.
    etatLoadError.value = describe(err);
  } finally {
    planifieVectorisation();
  }
}

/** Enregistrer un modèle change le fournisseur en cours : tout est revectorisé. La
 *  confirmation le dit avant tout appel (`dsd/app/semantic.md#FR-2`) — et,
 *  `Scenario: préfixes du modèle d'embedding`, changer le préfixe de document demande la
 *  MÊME confirmation ; changer seulement le préfixe de requête ne la demande pas (les
 *  questions ne sont pas indexées). */
async function enregistrerEmbedding(): Promise<void> {
  embeddingError.value = null;
  embeddingSaved.value = false;
  const fournisseur = formEmbedding.provider.trim();
  const modele = formEmbedding.model.trim();
  if (fournisseur === '' || modele === '') {
    embeddingError.value = 'Choisis un fournisseur et un modèle.';
    return;
  }
  // Les préfixes ne sont PAS trimés : les espaces de fin font partie du préfixe
  // (`Scenario: préfixes du modèle d'embedding`).
  const prefixeRequete = formEmbedding.queryPrefix;
  const prefixeDocument = formEmbedding.passagePrefix;
  const enregistre = etat.value?.setting ?? null;
  const revectorisation =
    enregistre === null
    || enregistre.provider !== fournisseur
    || enregistre.model !== modele
    || prefixeDocument !== (enregistre.passage_prefix ?? '');
  if (revectorisation) {
    const continueConfirmee = window.confirm(
      'Enregistrer ce modèle revectorise tout le contenu déjà indexé : cela peut être '
        + 'long et la recherche sémantique sera incomplète entre-temps. Continuer ?',
    );
    if (!continueConfirmee) return;
  }
  savingEmbedding.value = true;
  try {
    // Aucune dimension : la `PUT` porte `{provider, model}`, le serveur mesure. Les
    // préfixes vides sont OMIS du corps ; les autres partent tels quels.
    const corps: CorpsEmbedding = { provider: fournisseur, model: modele };
    if (prefixeRequete !== '') corps.query_prefix = prefixeRequete;
    if (prefixeDocument !== '') corps.passage_prefix = prefixeDocument;
    await ecrireEtat(corps);
    embeddingSaved.value = true;
    await chargerEtat();
  } catch (err) {
    // Un refus du serveur (`VNL-EMB-001/002/003/004`) est affiché tel quel.
    embeddingError.value = describe(err);
  } finally {
    savingEmbedding.value = false;
  }
}

onMounted(() => {
  void chargerFournisseurs();
  void chargerEtat();
});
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
        <select aria-label="Profil par défaut" class="field-input" v-model="selected">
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
          <p v-if="fournisseursError" class="global-settings__error" role="alert" data-testid="semantic-providers-error">
            {{ fournisseursError }}
          </p>

          <label class="global-settings__field">
            <span>Fournisseur</span>
            <select
              v-model="formEmbedding.provider"
              class="field-input"
              aria-label="Fournisseur d'embedding"
              :disabled="!embeddingDisponible"
              @update:model-value="choisirFournisseur"
            >
              <option value="">— choisir —</option>
              <option v-for="f in fournisseurs" :key="f.id" :value="f.name">{{ f.name }}</option>
            </select>
          </label>

          <label class="global-settings__field">
            <span>Modèle</span>
            <select
              v-if="modelIsChoice"
              v-model="formEmbedding.model"
              class="field-input"
              aria-label="Modèle d'embedding"
              :disabled="!embeddingDisponible"
            >
              <option value="">— choisir —</option>
              <option v-for="m in modelChoices" :key="m" :value="m">{{ m }}</option>
            </select>
            <input
              v-else
              v-model="formEmbedding.model"
              class="field-input"
              type="text"
              placeholder="nom du modèle"
              aria-label="Modèle d'embedding"
              :disabled="!embeddingDisponible"
            />
          </label>

          <!-- Les deux préfixes sont facultatifs, dits comme tels ; les espaces de fin
               sont conservés (`Scenario: préfixes du modèle d'embedding`). Multilignes
               (`textarea`) : un préfixe de consigne avec retour à la ligne se saisit
               et revient tel quel — aucun trim, aucune normalisation. -->
          <label class="global-settings__field">
            <span>Préfixe de requête (facultatif)</span>
            <textarea
              v-model="formEmbedding.queryPrefix"
              class="field-input"
              placeholder="placé devant les questions"
              aria-label="Préfixe de requête"
              :disabled="!embeddingDisponible"
            ></textarea>
          </label>

          <label class="global-settings__field">
            <span>Préfixe de document (facultatif)</span>
            <textarea
              v-model="formEmbedding.passagePrefix"
              class="field-input"
              placeholder="placé devant les documents"
              aria-label="Préfixe de document"
              :disabled="!embeddingDisponible"
            ></textarea>
          </label>

          <!-- Tant que la sonde n'a pas répondu : les modèles se chargent, on
               n'affirme pas qu'il n'y en a aucun (`Scenario: une sonde tardive ne
               remplace rien`). -->
          <p
            v-if="formEmbedding.provider !== '' && modelProbeEnCours"
            class="global-settings__hint"
            data-testid="semantic-model-loading"
            role="status"
          >
            Les modèles se chargent…
          </p>
          <!-- Sonde en échec ou liste vide : le modèle se saisit au clavier, et le
               pourquoi est dit. -->
          <p
            v-else-if="formEmbedding.provider !== '' && !modelIsChoice"
            class="global-settings__hint"
            data-testid="semantic-model-fallback"
          >
            {{ modelProbeError ?? 'Aucun modèle rendu par ce fournisseur : saisis le nom du modèle.' }}
          </p>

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

.global-settings__field textarea {
  max-width: 100%;
  resize: vertical;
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