<script setup lang="ts">
import { inject, onBeforeUnmount, onMounted, ref, useTemplateRef } from 'vue';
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

/** Éditeur textuel d'un tableau (`DashboardEditor.sdd`, `DEC-6`) : titre et JSON des
 *  widgets dans un éditeur de code (CodeMirror, JSON), envoyés à l'API qui valide.
 *  Le contenu d'un champ `config` — y compris le script d'un widget `scripted` — est
 *  une donnée de l'utilisateur : il n'est JAMAIS exécuté ni évalué ici, et rien n'est
 *  stocké hors de l'API. Une définition invalide est refusée par le serveur avec un
 *  code `MRD-DASHBOARDS-NNN` : le code et le message sont affichés tels quels, jamais
 *  corrigés en silence. */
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

const title = ref(props.view.title);
const initialWidgets = JSON.stringify(props.view.widgets, null, 2);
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

/** Annulation : la saisie est jetée — la déclaration est retirée avant l'annonce. */
function onCancel(): void {
  effaceSaisie();
  emit('cancel');
}

// --- Éditeur CodeMirror (JSON) ----------------------------------------------------

const hostRef = useTemplateRef<HTMLElement>('host');
let view: EditorView | undefined;

onMounted(() => {
  if (hostRef.value === null) return;
  view = new EditorView({
    state: EditorState.create({
      doc: initialWidgets,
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
});

onBeforeUnmount(() => {
  view?.destroy();
  view = undefined;
  effaceSaisie();
});

function widgetsJson(): string {
  return view?.state.doc.toString() ?? initialWidgets;
}

// --- Enregistrement ----------------------------------------------------------------

/** Le texte d'erreur du serveur, tel quel : code puis message, jamais reformulé. */
function serverText(err: DashboardError | ResourceError): string {
  return err.code !== undefined ? `${err.code} : ${err.message}` : err.message;
}

async function save(): Promise<void> {
  error.value = null;
  let widgets: Widget[];
  try {
    widgets = JSON.parse(widgetsJson()) as Widget[];
  } catch {
    error.value = 'JSON illisible : corrigez le texte des widgets avant d\'enregistrer.';
    return;
  }
  if (!Array.isArray(widgets)) {
    error.value = 'JSON illisible : les widgets forment un tableau [{ id, type, config, x, y, w, h }].';
    return;
  }
  const def: DashboardDef = { title: title.value, layout: props.view.layout, widgets };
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
      <div ref="host" data-test="widgets-editor" class="dashboard-editor__cm" />
      <aside data-test="editor-help" class="dashboard-editor__help">
        <h2>Types de widgets</h2>
        <ul>
          <li v-for="(entry, type) in WIDGET_TYPES" :key="type">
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

.dashboard-editor__error {
  margin: 0;
  padding: 8px 12px;
  font-size: 13px;
  color: var(--err);
  border: 1px solid var(--err);
  border-radius: 8px;
  overflow-wrap: anywhere;
}

.dashboard-editor__body {
  display: flex;
  gap: 12px;
  flex: 1;
  min-height: 0;
}

.dashboard-editor__cm {
  flex: 1;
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
</style>