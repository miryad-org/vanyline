<script setup lang="ts">
import { inject, nextTick, onBeforeUnmount, ref, useTemplateRef } from 'vue';
import { EditorView, basicSetup } from 'codemirror';
import { EditorState } from '@codemirror/state';
import { json } from '@codemirror/lang-json';
import type { DashboardDef, DashboardView, Widget } from '@vanyline/protocol';
import { createApiClient } from '../../api/client';
import { createResourceClient } from '../../api/resourceClient';
import {
  DashboardError,
  createDashboardClient,
  isDuplicateCustom,
  type DashboardClient,
} from '../../api/dashboardClient';
import { ResourceError } from '../../api/resourceClient';
import { UNSAVED_INPUT_KEY, type DeclarerSaisie } from '../../uiActions';
import { WIDGET_TYPES } from './widgetRegistry';
import { GRID_COLUMNS } from './gridLayout';
import DashboardGridEditor from './DashboardGridEditor.vue';

/** Édition d'un tableau (`DashboardEditor.sdd`, `DEC-6`) : deux modes — la grille
 *  (`DashboardGridEditor.sdd`, mode par défaut) et le mode « Expert », le JSON des
 *  widgets dans un éditeur de code (CodeMirror, JSON) — envoyés à l'API qui valide.
 *  La bascule garde la même définition (`Handles`) : la grille écrit le JSON, le JSON
 *  relu alimente la grille. Le contenu d'un champ `config` — y compris le script d'un
 *  widget `scripted` — est une donnée de l'utilisateur : il n'est JAMAIS exécuté ni
 *  évalué ici, et rien n'est stocké hors de l'API. Une définition invalide est refusée
 *  par le serveur avec un code `MRD-DASHBOARDS-NNN` : le code et le message sont
 *  affichés tels quels, jamais corrigés en silence. */
const props = defineProps<{
  /** Le tableau courant (celui que l'écran rend) ; sa grille (`layout`) est reprise
   *  telle quelle à l'enregistrement. */
  view: DashboardView;
}>();

const emit = defineEmits<{
  /** Enregistrement réussi : le tableau tel que l'API l'a rendu. */
  saved: [dashboard: DashboardView];
  /** L'utilisateur annule l'édition. */
  cancel: [];
}>();

const client: DashboardClient = createDashboardClient(createApiClient(), createResourceClient(createApiClient()));

/** Les deux modes d'édition (`Purpose`) : la grille (par défaut) et le mode « Expert »
 *  (le JSON des widgets dans CodeMirror). */
type ModeEdition = 'grille' | 'expert';

const mode = ref<ModeEdition>('grille');
const title = ref(props.view.title);
/** La définition en cours d'édition : la grille la rend et l'édite (`update:widgets`),
 *  le mode « Expert » écrit et relit le même JSON. */
const widgets = ref<Widget[]>([...props.view.widgets]);
const error = ref<string | null>(null);
const saving = ref(false);

// --- Saisie non enregistrée (DashboardEditor.sdd, Scenario « un tableau en cours
// d'édition se déclare ») ----------------------------------------------------------
// Le port est FACULTATIF : absent, l'éditeur fonctionne sans déclaration. Une
// saisie (titre ou JSON des widgets) déclare une fois ; l'enregistrement réussi ou
// l'annulation retirent la déclaration, comme le démontage.

const declarerSaisie = inject<DeclarerSaisie | null>(UNSAVED_INPUT_KEY, null);
let retirerSaisie: (() => void) | null = null;

/** Déclare la saisie non enregistrée (idempotent : une seule déclaration par
 *  session d'édition). */
function marqueSaisie(): void {
  if (declarerSaisie === null || retirerSaisie !== null) return;
  retirerSaisie = declarerSaisie(true);
}

/** Retire la déclaration (enregistrement réussi, annulation, démontage). */
function effaceSaisie(): void {
  retirerSaisie?.();
  retirerSaisie = null;
}

// --- Brouillon de configuration illisible (DashboardGridEditor.sdd, Handles) ----------

/** La grille signale un brouillon de configuration illisible (prop d'émission
 *  `invalid(boolean)`) : saisie non enregistrée, il reste attaché à sa tuile et
 *  empêche d'enregistrer ou de passer en mode expert — les deux actions sont
 *  refusées avec la raison tant qu'il existe. */
const configInvalid = ref(false);

function surBrouillonInvalide(invalide: boolean): void {
  configInvalid.value = invalide;
  // Un brouillon illisible est une saisie non enregistrée (`Handles`) : le déclarant
  // répond vrai jusqu'à l'enregistrement ou l'annulation.
  if (invalide) marqueSaisie();
}

/** Annulation : la saisie est jetée — la déclaration est retirée avant l'annonce. */
function onCancel(): void {
  effaceSaisie();
  emit('cancel');
}

// --- Grille (mode par défaut) ---------------------------------------------------------

/** La grille émet la définition après chaque geste (`update:widgets`) ; comme les autres
 *  champs de l'éditeur, un geste est une saisie non enregistrée. */
function surWidgetsGrille(nouveaux: Widget[]): void {
  widgets.value = nouveaux;
  marqueSaisie();
}

// --- Ajout par glisser depuis la liste d'aide ---------------------------------------------

/** Le type glissé depuis la liste d'aide (`DashboardGridEditor.sdd`, `Handles` « Ajouter
 *  par glisser ») : déclaré à la grille au `pointerdown` sur une entrée, vidé à la fin
 *  du geste (`glisse-fin`) — un nouveau glisser est alors possible. */
const glisse = ref<string | null>(null);

function surGlisseFin(): void {
  glisse.value = null;
}

// --- Mode « Expert » : éditeur CodeMirror (JSON) --------------------------------------

const hostRef = useTemplateRef<HTMLElement>('host');
let view: EditorView | undefined;

/** Le texte expert courant : le document CodeMirror s'il est monté, sinon la définition
 *  en cours d'édition. */
function texteExpert(): string {
  return view?.state.doc.toString() ?? JSON.stringify(widgets.value, null, 2);
}

/** Un entier JSON ? */
function estEntier(valeur: unknown): valeur is number {
  return typeof valeur === 'number' && Number.isInteger(valeur);
}

/** Un widget (`Handles` : un objet avec `id` chaîne non vide, `type` chaîne et `x`,
 *  `y`, `w`, `h` entiers dans les bornes de la grille — `x` ≥ 0, `y` ≥ 0, `w` ≥ 1 avec
 *  `x + w` ≤ 12, `h` ≥ 1). L'unicité des `id` et la grammaire de `config` ne sont pas
 *  vérifiées ici : l'unicité parcourt le tableau, la grammaire de `config` appartient au
 *  type déclaré et le serveur valide. */
function estWidget(valeur: unknown): valeur is Widget {
  if (typeof valeur !== 'object' || valeur === null || Array.isArray(valeur)) return false;
  const w = valeur as Record<string, unknown>;
  if (typeof w.id !== 'string' || w.id === '') return false;
  if (typeof w.type !== 'string') return false;
  const { x, y, w: largeur, h } = w;
  return (
    estEntier(x) &&
    estEntier(y) &&
    estEntier(largeur) &&
    estEntier(h) &&
    x >= 0 &&
    y >= 0 &&
    largeur >= 1 &&
    x + largeur <= GRID_COLUMNS &&
    h >= 1
  );
}

/** La raison pour laquelle `elements` n'est pas un tableau de widgets (`Handles`), ou
 *  `null` s'il l'est : chaque élément est un widget et les `id` sont uniques. */
function raisonWidget(elements: readonly unknown[]): string | null {
  const vus = new Set<string>();
  for (const [indice, element] of elements.entries()) {
    if (!estWidget(element)) {
      return `Les widgets forment un tableau [{ id, type, config, x, y, w, h }] : l'élément ${indice} n'est pas un widget valide.`;
    }
    if (vus.has(element.id)) {
      return `Les identifiants de widgets sont uniques : « ${element.id} » apparaît plus d'une fois.`;
    }
    vus.add(element.id);
  }
  return null;
}

/** Relit le texte expert en tableau de widgets ; `null` si le JSON est illisible ou
 *  n'est pas un tableau de widgets — la raison est affichée, le texte n'est jamais
 *  perdu (`Handles` : sans rien perdre du texte). */
function lireExpert(illisible: string, pasUnTableau: string): Widget[] | null {
  let parsed: unknown;
  try {
    parsed = JSON.parse(texteExpert());
  } catch {
    error.value = illisible;
    return null;
  }
  if (!Array.isArray(parsed)) {
    error.value = pasUnTableau;
    return null;
  }
  const raison = raisonWidget(parsed);
  if (raison !== null) {
    error.value = raison;
    return null;
  }
  return parsed as Widget[];
}

function creerEditeur(): void {
  if (view !== undefined || hostRef.value === null) return;
  view = new EditorView({
    state: EditorState.create({
      // La grille écrit le JSON : l'éditeur expert naît de la définition en cours.
      doc: JSON.stringify(widgets.value, null, 2),
      extensions: [
        basicSetup,
        json(),
        // Toute modification du document (frappe ou transaction) déclare la saisie.
        EditorView.updateListener.of((update) => {
          if (update.docChanged) marqueSaisie();
        }),
      ],
    }),
    parent: hostRef.value,
  });
}

function detruireEditeur(): void {
  view?.destroy();
  view = undefined;
}

/** Passage en mode « Expert » : le JSON de la définition en cours d'édition apparaît.
 *  Un brouillon de configuration illisible empêche le passage (`Handles` de
 *  `DashboardGridEditor.sdd`) : refusé avec la raison, on reste en grille. */
async function versExpert(): Promise<void> {
  if (mode.value === 'expert') return;
  if (configInvalid.value) {
    error.value =
      'JSON illisible : une configuration de tuile est en cours d\'édition — corrigez-la ou retirez la tuile avant de passer en mode expert.';
    return;
  }
  error.value = null;
  mode.value = 'expert';
  await nextTick();
  creerEditeur();
}

/** Passage en mode grille : le JSON relu alimente la grille. Un JSON illisible ou qui
 *  n'est pas un tableau de widgets empêche de quitter le mode expert : la raison est
 *  affichée, le texte est conservé intact (`Handles`). */
function versGrille(): void {
  if (mode.value === 'grille') return;
  const relus = lireExpert(
    'JSON illisible : corrigez le texte des widgets pour revenir à la grille.',
    'JSON illisible : les widgets forment un tableau [{ id, type, config, x, y, w, h }].',
  );
  if (relus === null) return;
  widgets.value = relus;
  error.value = null;
  detruireEditeur();
  mode.value = 'grille';
}

onBeforeUnmount(() => {
  detruireEditeur();
  effaceSaisie();
});

// --- Enregistrement ----------------------------------------------------------------

/** Le texte d'erreur du serveur, tel quel : code puis message, jamais reformulé. */
function serverText(err: DashboardError | ResourceError): string {
  return err.code !== undefined ? `${err.code} : ${err.message}` : err.message;
}

async function save(): Promise<void> {
  // Un brouillon de configuration illisible empêche l'enregistrement (`Handles` de
  // `DashboardGridEditor.sdd`) : refusé avec la raison, aucune requête n'est faite.
  if (configInvalid.value) {
    error.value =
      'JSON illisible : une configuration de tuile est en cours d\'édition — corrigez-la ou retirez la tuile avant d\'enregistrer.';
    return;
  }
  error.value = null;
  let widgetsDef: Widget[];
  if (mode.value === 'expert') {
    // Un JSON illisible est signalé avant l'envoi, aucune requête n'est faite (`Handles`).
    const relus = lireExpert(
      'JSON illisible : corrigez le texte des widgets avant d\'enregistrer.',
      'JSON illisible : les widgets forment un tableau [{ id, type, config, x, y, w, h }].',
    );
    if (relus === null) return;
    widgetsDef = relus;
  } else {
    widgetsDef = widgets.value;
  }
  const def: DashboardDef = { title: title.value, layout: props.view.layout, widgets: widgetsDef };
  saving.value = true;
  try {
    // Un complémentaire se met à jour par sa ligne ; une personnalisation d'écran passe
    // par saveCustom (update si déjà custom, create sinon).
    const saved =
      props.view.kind === 'complementary' && props.view.id !== null
        ? await client.update(props.view.id, def)
        : await client.saveCustom(props.view, def);
    emit('saved', saved);
    // Enregistré : la saisie n'est plus non enregistrée.
    effaceSaisie();
  } catch (err) {
    if (isDuplicateCustom(err)) {
      const detail = err instanceof DashboardError || err instanceof ResourceError ? serverText(err) : String(err);
      error.value = `Une personnalisation existe déjà pour cet écran — un seul dashboard personnalisé par écran. ${detail}`;
    } else if (err instanceof DashboardError || err instanceof ResourceError) {
      error.value = serverText(err);
    } else {
      error.value = err instanceof Error ? err.message : String(err);
    }
  } finally {
    saving.value = false;
  }
}
</script>

<template>
  <div data-test="dashboard-editor" class="dashboard-editor">
    <header class="dashboard-editor__head">
      <label class="dashboard-editor__title-field">
        Titre
        <input v-model="title" data-test="editor-title" class="dashboard-editor__title" @input="marqueSaisie" />
      </label>
      <div class="dashboard-editor__modes" role="group" aria-label="Mode d'édition">
        <button
          type="button"
          data-test="editor-mode-grille"
          class="de-btn"
          :class="{ 'de-btn--active': mode === 'grille' }"
          :aria-pressed="mode === 'grille'"
          @click="versGrille"
        >
          Grille
        </button>
        <button
          type="button"
          data-test="editor-mode-expert"
          class="de-btn"
          :class="{ 'de-btn--active': mode === 'expert' }"
          :aria-pressed="mode === 'expert'"
          @click="versExpert"
        >
          Expert
        </button>
      </div>
      <div class="dashboard-editor__actions">
        <button
          type="button"
          data-test="editor-save"
          class="de-btn de-btn--primary"
          :disabled="saving"
          @click="save"
        >
          Enregistrer
        </button>
        <button type="button" data-test="editor-cancel" class="de-btn" @click="onCancel">
          Annuler
        </button>
      </div>
    </header>

    <p v-if="error !== null" data-test="editor-error" class="dashboard-editor__error" role="alert">
      {{ error }}
    </p>

    <div class="dashboard-editor__body">
      <DashboardGridEditor
        v-if="mode === 'grille'"
        class="dashboard-editor__grid"
        :widgets="widgets"
        :glisse="glisse"
        @update:widgets="surWidgetsGrille"
        @invalid="surBrouillonInvalide"
        @glisse-fin="surGlisseFin"
      />
      <div v-else ref="host" data-test="widgets-editor" class="dashboard-editor__cm" />
      <aside data-test="editor-help" class="dashboard-editor__help">
        <h2>Types de widgets</h2>
        <ul>
          <li v-for="(entry, type) in WIDGET_TYPES" :key="type" @pointerdown="glisse = type">
            <code>{{ type }}</code>
            <span v-if="entry.needs.project"> — projet</span>
            <span v-if="entry.needs.sandbox"> — sandbox</span>
            <span v-if="!entry.needs.project && !entry.needs.sandbox"> — sans contexte</span>
          </li>
        </ul>
        <p>
          Bornes : 24 widgets au plus, 64 Kio de définition, grille de 12 colonnes
          (`{ id, type, config, x, y, w, h }`). Le serveur valide ; une définition refusée
          affiche son code tel quel.
        </p>
      </aside>
    </div>
  </div>
</template>

<style scoped>
.dashboard-editor {
  display: flex;
  flex-direction: column;
  flex: 1;
  min-height: 0;
  gap: 12px;
  padding: 12px 16px;
  overflow: hidden;
}

.dashboard-editor__head {
  display: flex;
  align-items: end;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
}

.dashboard-editor__title-field {
  display: flex;
  flex-direction: column;
  gap: 4px;
  font-size: 12px;
  color: var(--muted);
  flex: 1;
  min-width: 200px;
}

.dashboard-editor__title {
  height: var(--ctl-h, 32px);
  padding: 0 8px;
  font-size: 14px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--surface);
  color: var(--fg);
}

.dashboard-editor__actions {
  display: flex;
  gap: 8px;
}

/* Bascule des modes d'édition (`Purpose` : grille par défaut, « Expert » pour le JSON). */
.dashboard-editor__modes {
  display: flex;
  gap: 4px;
}

/* La grille (composant enfant) remplit le corps comme l'éditeur JSON le faisait.
   Écran étroit (`DashboardGridEditor.sdd`, `Handles`) : le corps s'enroule et la
   grille porte un seuil de largeur (`flex-basis` 480 px, comme la grille interne
   `.dge__grid`) — sous seuil + interligne + aide (260 px), l'aide passe dessous,
   la grille garde toute la largeur de sa rangée (à 390 px rien n'est à côté).
   Scenario « éditeur sur téléphone » : la grille porte en plus une hauteur minimale
   de 320 px (le `min-height: 0` de `.dge`, injecté avant celui-ci, est court-circuité)
   — ni l'aide ni le panneau de configuration ne l'écrasent à 390 × 740 ; le corps
   défilant porte le reste. */
.dashboard-editor__grid {
  flex: 1 1 480px;
  min-width: 0;
  min-height: 320px;
}

.dashboard-editor__error {
  margin: 0;
  padding: 8px 12px;
  font-size: 13px;
  color: var(--err);
  border: 1px solid var(--err);
  border-radius: 8px;
  overflow-wrap: anywhere;
}

/* Corps de l'éditeur : grille (ou éditeur JSON) + aide. Écran étroit
   (`DashboardGridEditor.sdd`, `Handles` : « l'aide de DashboardEditor passe elle
   aussi dessous »), le corps s'enroule — l'aide passe sous la grille, qui garde
   toute la largeur de sa rangée (seuil de largeur porté par `.dashboard-editor__grid`).
   Scenario « éditeur sur téléphone » : le corps DÉFILE — à 390 × 740 la grille
   (min-height 320 px) et l'aide (ou l'éditeur expert et l'aide) dépassent la hauteur
   disponible : on défile au lieu d'écraser la grille. */
.dashboard-editor__body {
  display: flex;
  flex-wrap: wrap;
  gap: 12px;
  flex: 1;
  min-height: 0;
  overflow-y: auto;
}

/* Éditeur JSON du mode « Expert » : même seuil de largeur que la grille
   (`flex-basis` 480 px) — Scenario « éditeur sur téléphone » : sous seuil +
   interligne + aide (260 px), l'aide passe dessous et l'éditeur de code garde toute
   la largeur de sa rangée. */
.dashboard-editor__cm {
  flex: 1 1 480px;
  min-width: 0;
  min-height: 0;
  overflow: auto;
  border: 1px solid var(--border);
  border-radius: 8px;
}

.dashboard-editor__help {
  flex: 0 0 260px;
  min-height: 0;
  overflow: auto;
  font-size: 12px;
  color: var(--muted);
  border: 1px solid var(--border);
  border-radius: 8px;
  padding: 8px 12px;
}

/* Les types de l'aide se glissent sur la grille (`DashboardGridEditor.sdd`, `Handles`
   « Ajouter par glisser », souris et doigt) : pas de défilement ni de sélection de
   texte pendant le glisser — même motif que la poignée de tuile `.dge__head`. */
.dashboard-editor__help li {
  cursor: grab;
  touch-action: none;
  /* Le geste pointeur (souris et tactile) ajoute une tuile : le glisser ne
     sélectionne aucun texte de la page (`Handles` : « Le geste ne sélectionne
     aucun texte de la page »). */
  user-select: none;
}

.de-btn {
  height: var(--ctl-h, 32px);
  padding: 0 12px;
  font-size: 13px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--surface);
  color: var(--fg);
  cursor: pointer;
}

.de-btn--primary {
  border-color: var(--accent, var(--border));
}

/* Mode en cours (`aria-pressed` relayé visuellement). */
.de-btn--active {
  border-color: var(--accent, var(--border));
  background: var(--surface-2, var(--surface));
}
</style>