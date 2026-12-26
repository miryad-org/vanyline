<script setup lang="ts">
// Contrat : ./ide.sdd — Scenarios « mémoire éditée dans un onglet, sans
// fenêtre modale », « enregistrement d'une mémoire », « saisie pendant
// l'enregistrement d'une mémoire » et « Ctrl+S vise l'onglet actif ». Une
// mémoire choisie dans le panneau « Mémoire » s'édite DANS l'onglet (aucune
// boîte de dialogue) : champ « Titre », corps dans un CodeMirror markdown au
// thème de l'éditeur (`editorTheme.ts`). Enregistrement par `updateMemory`
// (portée partagée du projet — la même que le widget Mémoire) via Ctrl+S ou
// le bouton « Enregistrer » ; au succès l'état RÉEL est émis (`isDirty()`) :
// seuls les valeurs envoyées sont tenues pour enregistrées — une saisie
// postérieure à l'envoi garde son point ● — et l'onglet RESTE ouvert (côté
// IdeShell). Une erreur s'affiche en `role="alert"`, la saisie et le point
// sont conservés. Titre vide : rien n'est envoyé. Pas d'enregistrement
// automatique (un agent peut écrire la même mémoire). Seul l'onglet ACTIF
// (`active`) réclame `saveActiveFile` à la coquille — Ctrl+S et « Enregistrer »
// visent la mémoire active, jamais un fichier masqué (même contrat que
// `Editor.vue`). Traductions d'erreurs comme le formulaire partagé
// (`common/MemoryFormDialog.vue`) : la REST de la crate rend ses erreurs en
// `text/plain` — `422` bornes, `404` mémoire supprimée.
import { onBeforeUnmount, onMounted, reactive, ref, useTemplateRef, watch } from 'vue';
import { EditorView, basicSetup } from 'codemirror';
import { markdown } from '@codemirror/lang-markdown';
import { ApiError } from '../../api/client';
import { updateMemory } from '../../api/memoryClient';
import { registerIdeActions } from '../../composables/useIdeSession';
import { editorTheme } from './editorTheme';

const props = defineProps<{
  /** Identifiant de la mémoire (clé du document `memory:<clé>`). */
  id: string;
  /** Référence du projet — portée `{ level: 'shared', reference }`. */
  project: string;
  /** Titre relu fraîche à l'ouverture de l'onglet. */
  title: string;
  /** Corps relu frais à l'ouverture de l'onglet. */
  body: string;
  /** L'onglet est visible : seul l'ONGLET ACTIF réclame `saveActiveFile`
   *  (Ctrl+S et « Enregistrer » du menu visent la mémoire active, jamais un
   *  fichier masqué — Scenario « Ctrl+S vise l'onglet actif », même contrat
   *  que `Editor.vue`). */
  active: boolean;
}>();

const emit = defineEmits<{ dirty: [boolean]; saved: [string] }>();

const title = ref(props.title);
const bodyText = ref(props.body);
/** Valeurs déjà enregistrées — le point ● compare l'état courant à elles. */
const saved = reactive({ title: props.title, body: props.body });
/** Erreur d'envoi (ou titre vide) — affichée en `role="alert"`. */
const error = ref<string | null>(null);
const busy = ref(false);

/** Le document diffère-t-il de ce qui est enregistré ? */
function isDirty(): boolean {
  return title.value !== saved.title || bodyText.value !== saved.body;
}

/** Signale l'état « modifié » à l'onglet (marque de modification). */
function notifyDirty(): void {
  emit('dirty', isDirty());
}

/** Erreur d'envoi lisible — traduction par statut comme `MemoryFormDialog`. */
function describeError(err: unknown): string {
  if (err instanceof ApiError) {
    switch (err.status) {
      case 422:
        return 'Refusé : titre non vide de 200 caractères au plus, contenu de 65 536 au plus.';
      case 404:
        return "Cette mémoire n'existe plus.";
      default:
        return err.message;
    }
  }
  return String(err);
}

/** Enregistre : titre requis (sinon AUCUNE requête) ; au succès l'état réel
 *  est émis — seul ce qui a été ENVOYÉ est tenu pour enregistré (Scenario
 *  « saisie pendant l'enregistrement d'une mémoire » : une saisie postérieure
 *  à l'envoi garde son point ●) ; en erreur le message reste affiché, saisie
 *  et point conservés. */
async function save(): Promise<void> {
  if (busy.value) return;
  if (title.value.trim() === '') {
    error.value = 'Le titre est requis.';
    return;
  }
  busy.value = true;
  error.value = null;
  // Valeurs FIGÉES avant l'envoi : la réponse peut arriver après une nouvelle
  // frappe — `saved` ne doit recevoir que ce qui est réellement parti.
  const sentTitle = title.value;
  const sentBody = bodyText.value;
  try {
    await updateMemory(props.id, { level: 'shared', reference: props.project }, { title: sentTitle, body: sentBody });
    saved.title = sentTitle;
    saved.body = sentBody;
    // État RÉEL après la réponse : si l'utilisateur a saisi entre-temps, le
    // point ● reste (`isDirty()` vaut true) — jamais un `false` aveugle.
    notifyDirty();
    // Scenario « le titre suit un renommage » (ide.sdd) : l'onglet prend le
    // titre ENVOYÉ (figé avant l'envoi — une saisie postérieure ne le
    // renomme pas) ; IdeShell relit aussi la liste du panneau « Mémoire ».
    emit('saved', sentTitle);
  } catch (err) {
    error.value = describeError(err);
  } finally {
    busy.value = false;
  }
}

/** Ctrl+S / Cmd+S : enregistre — y compris depuis le champ « Titre » (le
 *  garde-fou global d'`IdeShell` ignore les saisies hors éditeur, cet
 *  écouteur porte donc le raccourci pour tout l'onglet). `preventDefault`
 *  retire l'événement au raccourci global de la coquille. */
function onKeydown(event: KeyboardEvent): void {
  if (!(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== 's') return;
  event.preventDefault();
  void save();
}

// --- Raccourci d'enregistrement de la coquille (Scenario « Ctrl+S vise
//     l'onglet actif », même contrat que `Editor.vue`) -----------------------
// `saveActiveFile` doit viser l'onglet visible, pas « le dernier composant
// monté » : quand la mémoire est l'onglet actif et que le focus est hors de
// son formulaire (sur l'onglet par exemple), c'est ELLE qui doit être
// enregistrée — jamais un fichier masqué. Chaque instance ne (ré)enregistre
// son `save` que lorsqu'elle devient active (`registerIdeActions` fusionne,
// dernier appelant gagne pour la même clé). Revenir sur un fichier rend le
// raccourci à l'éditeur de ce fichier (son propre watch réclame).
function claimSaveActionIfActive(): void {
  if (props.active) {
    registerIdeActions({ saveActiveFile: () => void save() });
  }
}

// L'onglet redevient visible (masqué ≠ démonté, ide.sdd) : l'instance
// réclame les actions de menu. Le watch est créé au setup : arrêté
// automatiquement au démontage.
watch(
  () => props.active,
  () => claimSaveActionIfActive(),
);

// --- Corps : CodeMirror markdown au thème de l'éditeur ------------------------

const hostRef = useTemplateRef<HTMLDivElement>('host');
let view: EditorView | undefined;

onMounted(() => {
  view = new EditorView({
    doc: props.body,
    parent: hostRef.value!,
    extensions: [
      basicSetup,
      editorTheme,
      markdown(),
      EditorView.lineWrapping,
      EditorView.updateListener.of((update) => {
        if (!update.docChanged) return;
        bodyText.value = update.state.doc.toString();
        notifyDirty();
      }),
    ],
  });
  // Onglet déjà visible à la création (cas normal : la mémoire choisie est
  // l'onglet actif) : réclamer immédiatement les actions de menu.
  claimSaveActionIfActive();
});

onBeforeUnmount(() => {
  view?.destroy();
  view = undefined;
});

/** Exposé pour les tests (cf. Editor.vue). */
defineExpose({ save, getView: () => view });
</script>

<template>
  <section class="memory-editor" data-testid="memory-editor" @keydown="onKeydown">
    <div class="memory-editor__bar">
      <label class="memory-editor__field">
        <span class="memory-editor__label">Titre</span>
        <input
          v-model="title"
          class="memory-editor__title"
          data-testid="memory-title"
          type="text"
          autocomplete="off"
          @input="notifyDirty"
        />
      </label>
      <button
        type="button"
        class="memory-editor__save"
        data-testid="memory-save"
        :disabled="busy"
        @click="save"
      >
        {{ busy ? 'Enregistrement…' : 'Enregistrer' }}
      </button>
    </div>
    <p v-if="error" class="memory-editor__error" data-testid="memory-error" role="alert">
      {{ error }}
    </p>
    <div ref="host" class="memory-editor__body" data-testid="memory-body" />
  </section>
</template>

<style scoped>
/* Couleurs exclusivement par les jetons de theme.css (ide.sdd « Couleurs ») ;
   le corps occupe le reste de l'onglet. */
.memory-editor {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  min-width: 0;
  background: var(--bg);
}

.memory-editor__bar {
  display: flex;
  align-items: flex-end;
  gap: 8px;
  padding: 8px 12px;
  border-bottom: 1px solid var(--border);
}

.memory-editor__field {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.memory-editor__label {
  font-size: 11px;
  font-weight: 600;
  color: var(--muted);
  text-transform: uppercase;
}

.memory-editor__title {
  min-height: var(--ctl-h);
  padding: 4px 8px;
  background: var(--surface-2);
  border: 1px solid var(--border);
  border-radius: 6px;
  color: var(--text);
  font: inherit;
  font-size: 13px;
}

.memory-editor__title:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: 1px;
}

.memory-editor__save {
  min-height: var(--ctl-h);
  padding: 0 14px;
  background: var(--surface-2);
  border: 1px solid var(--border);
  border-radius: 6px;
  color: var(--text);
  font: inherit;
  font-size: 13px;
  cursor: pointer;
}

.memory-editor__save:hover {
  border-color: var(--accent);
}

.memory-editor__save:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: 2px;
}

.memory-editor__save:disabled {
  color: var(--muted);
  cursor: not-allowed;
}

.memory-editor__error {
  margin: 0;
  padding: 6px 12px;
  color: var(--err);
  font-size: 13px;
  overflow-wrap: anywhere;
}

.memory-editor__body {
  flex: 1;
  min-height: 0;
  min-width: 0;
  overflow: hidden;
}

.memory-editor__body :deep(.cm-editor) {
  height: 100%;
  font-size: 12.5px;
}

.memory-editor__body :deep(.cm-scroller) {
  overflow: auto;
}
</style>