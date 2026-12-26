<script setup lang="ts">
import { inject, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue';
import { ApiError } from '../../api/client';
import { listUserSecrets, removeUserSecret, setUserSecret } from '../../api/userSecretsClient';
import type { UserSecretEntry } from '../../api/userSecretsClient';
import { UNSAVED_INPUT_KEY, type DeclarerSaisie } from '../../uiActions';

// Contrat : `app/src/user_secrets.sdd` (Scenario « section des paramètres » et
// « la liste dit s'il existe une clé partagée », `Exposes`). Section « Mes jetons »
// des paramètres : l'utilisateur pose SON jeton pour les fournisseurs qui nomment une
// référence `VNL_SECRET_…`. L'état rendu est « défini » (valeur posée), « clé partagée »
// (`shared` : repli disponible) ou « à fournir » (fournisseur à jeton personnel, aucune
// clé partagée — la valeur posée est la seule possible). La valeur ne revient jamais :
// le champ est en écriture seule et vidé après envoi. Toutes les requêtes passent par
// `userSecretsClient.ts` ; le serveur fait foi de l'état.

/** Entrées rendues : les références des fournisseurs visibles (jamais de valeur). */
const entries = ref<UserSecretEntry[]>([]);
const loading = ref(true);
/** Erreur de chargement (message ; `null` : rien à signaler). */
const loadError = ref<string | null>(null);
/** Erreur de la dernière écriture (pose ou retrait) ; `null` : rien à signaler. */
const actionError = ref<string | null>(null);

/** Saisies en cours, par référence : champ en écriture seule, JAMAIS prérempli d'une
 *  valeur (le serveur n'en rend aucune). */
const drafts = reactive<Record<string, string>>({});

// --- Saisie non enregistrée (app/src/user_secrets.sdd, Scenario « un jeton saisi et
// non enregistré se déclare ») ------------------------------------------------------
// Le port est FACULTATIF : absent, la section fonctionne sans déclaration. Tant qu'un
// brouillon de jeton est non vide, le déclarant répond vrai ; quand tous les
// brouillons sont vides de nouveau (enregistrement, « Retirer », effacement manuel),
// la déclaration est retirée — comme au démontage.

const declarerSaisie = inject<DeclarerSaisie | null>(UNSAVED_INPUT_KEY, null);
let retirerSaisie: (() => void) | null = null;

/** Synchronise la déclaration avec les brouillons (idempotent). */
function syncSaisie(): void {
  const yASaisie = Object.values(drafts).some((value) => value !== '');
  if (!yASaisie) {
    retirerSaisie?.();
    retirerSaisie = null;
    return;
  }
  if (retirerSaisie === null && declarerSaisie !== null) retirerSaisie = declarerSaisie(true);
}

// Les mutations des brouillons (saisie, vidage après envoi ou retrait) passent par
// ici ; le chargement initial (champ vide) ne déclare jamais.
watch(drafts, syncSaisie);

onBeforeUnmount(() => {
  retirerSaisie?.();
  retirerSaisie = null;
});

function describe(err: unknown): string {
  return err instanceof ApiError ? err.message : String(err);
}

/** Libellé d'état (Scenario « la liste dit s'il existe une clé partagée ») : « défini »
 *  quand la valeur est posée, « clé partagée » quand une clé partagée existe (`shared`),
 *  « à fournir » sinon (fournisseur à jeton personnel). */
function stateLabel(entry: UserSecretEntry): string {
  if (entry.set) return 'défini';
  return entry.shared ? 'clé partagée' : 'à fournir';
}

/** (Re)charge la liste ; seule source de vérité : le serveur. */
async function load(): Promise<void> {
  loading.value = true;
  loadError.value = null;
  try {
    entries.value = await listUserSecrets();
    for (const entry of entries.value) {
      if (drafts[entry.reference] === undefined) drafts[entry.reference] = '';
    }
  } catch (err) {
    loadError.value = describe(err);
  } finally {
    loading.value = false;
  }
}

/** « Enregistrer » : pose la valeur saisie (`PUT`), puis l'état suit le serveur —
 *  « défini » ; le champ est vidé (la valeur ne reste pas dans le DOM). Une saisie vide
 *  n'envoie rien (bouton désactivé). Un refus du serveur s'affiche tel quel. */
async function save(entry: UserSecretEntry): Promise<void> {
  const value = drafts[entry.reference] ?? '';
  if (value === '') return;
  actionError.value = null;
  try {
    await setUserSecret(entry.reference, value);
    drafts[entry.reference] = '';
    entries.value = entries.value.map((item) =>
      item.reference === entry.reference ? { ...item, set: true } : item,
    );
  } catch (err) {
    actionError.value = describe(err);
  }
}

/** « Retirer » : retire la valeur de l'utilisateur (`DELETE`) ; l'état suit — « clé
 *  partagée » si la variable d'environnement est définie (`shared`), « à fournir » sinon. */
async function remove(entry: UserSecretEntry): Promise<void> {
  actionError.value = null;
  try {
    await removeUserSecret(entry.reference);
    drafts[entry.reference] = '';
    entries.value = entries.value.map((item) =>
      item.reference === entry.reference ? { ...item, set: false } : item,
    );
  } catch (err) {
    actionError.value = describe(err);
  }
}

onMounted(load);
</script>

<template>
  <section class="us" aria-label="Mes jetons">
    <h2 class="us__title">Mes jetons</h2>

    <p v-if="loadError !== null" class="us__error" role="alert">
      {{ loadError }}
      <button type="button" class="us__btn" data-testid="us-retry" @click="load">
        Réessayer
      </button>
    </p>
    <p v-else-if="actionError !== null" class="us__error" role="alert">
      {{ actionError }}
    </p>

    <p v-if="loading" class="us__empty">Chargement…</p>
    <p v-else-if="entries.length === 0" class="us__empty">
      Aucun fournisseur visible ne nomme de référence de secret.
    </p>
    <ul v-else class="us__list">
      <li v-for="entry in entries" :key="entry.reference" class="us__row" data-testid="us-row">
        <div class="us__row-head">
          <span class="us__name">{{ entry.provider }}</span>
          <span
            class="us__state"
            :class="{ 'us__state--set': entry.set }"
            data-testid="us-state"
          >
            {{ stateLabel(entry) }}
          </span>
        </div>
        <div class="us__row-actions">
          <input
            v-model="drafts[entry.reference]"
            class="us__input"
            type="password"
            autocomplete="off"
            spellcheck="false"
            placeholder="Jeton personnel"
            :aria-label="`Votre jeton pour ${entry.provider}`"
            data-testid="us-input"
          />
          <button
            type="button"
            class="us__btn"
            data-testid="us-save"
            :disabled="(drafts[entry.reference] ?? '') === ''"
            @click="save(entry)"
          >
            Enregistrer
          </button>
          <button
            type="button"
            class="us__btn us__btn--remove"
            data-testid="us-remove"
            @click="remove(entry)"
          >
            Retirer
          </button>
        </div>
      </li>
    </ul>
  </section>
</template>

<style scoped>
/* Contrat : `app/src/user_secrets.sdd` (partie frontend) — jetons de `theme.css`
   uniquement ; utilisable à 360 px (lignes repliables, champs qui cassent). */
.us {
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
  max-width: 760px;
  padding: 20px 24px;
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 10px;
  color: var(--text);
}

.us__title {
  margin: 0;
  font-size: 14px;
  font-weight: 600;
  color: var(--text);
}

.us__list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.us__row {
  min-width: 0;
  padding: 8px 12px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--surface-2);
}

.us__row-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  flex-wrap: wrap;
}

.us__name {
  min-width: 0;
  font-size: 13px;
  font-weight: 600;
  color: var(--text);
  overflow-wrap: anywhere;
}

.us__state {
  font-size: 12px;
  color: var(--muted);
}

.us__state--set {
  color: var(--ok, var(--text));
}

.us__row-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  margin-top: 8px;
}

.us__input {
  flex: 1;
  min-width: 0;
  min-height: var(--ctl-h);
  padding: 0 10px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--surface-2);
  color: var(--text);
  font: inherit;
  font-size: 13px;
}

.us__btn {
  min-height: var(--ctl-h);
  padding: 0 12px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--surface-2);
  color: var(--text);
  font: inherit;
  font-size: 12.5px;
  cursor: pointer;
}

.us__btn:disabled {
  opacity: 0.5;
  cursor: default;
}

.us__btn--remove {
  color: var(--err);
}

.us__empty {
  margin: 0;
  font-size: 13px;
  color: var(--muted);
}

.us__error {
  margin: 0;
  font-size: 13px;
  color: var(--err);
}
</style>