<script setup lang="ts">
// SpecddWidget.sdd — widget `specdd` : ce qui reste ouvert dans les specs et le
// DSD (/dsd/sandbox/specdd.md#FR-4, #FR-5), sur le modèle de CodeHealthWidget.
// Données : le relais de l'app `GET /api/sandboxes/{name}/specdd` (même client
// HTTP que la santé du code — la sandbox n'est jamais appelée directement).
// Compteurs par genre (tâches, bloquées, questions, Open Issues), qui sont aussi
// les filtres ; filtre par composant ; recherche ; « fichier ouvert » (éléments du
// fichier édité ou des specs qui le gouvernent) ; tri par composant puis fichier
// (défaut). Au plus 200 entrées rendues puis « … N autres ». Les filtres vivent
// dans le widget : ils survivent à un rechargement de la liste. Le bouton
// « Actualiser » relit la liste (Must).
// Clic : ouvre le fichier à la ligne (route nommée `ide`, requête `file` et
// `line`, comme CodeHealthWidget). « Envoyer à l'assistant » joint l'élément
// (genre `spec`, sendToAssistant.sdd / attachments.sdd). Le texte des éléments
// est rendu en texte brut, jamais interprété. Erreur et liste vide dites
// distinctement.

import { computed, onMounted, ref, watch } from 'vue';
import { useRouter } from 'vue-router';
import { ApiError, createApiClient } from '../../../api/client';
import { useSendToAssistant } from '../../sendToAssistant';
import ErrorCard from '../../common/ErrorCard.vue';
import LoadingSkeleton from '../../common/LoadingSkeleton.vue';

/** Genre d'un élément (`vanyline-specdd`, `Kind` — JSON `snake_case`). */
type Kind = 'task_open' | 'task_blocked' | 'task_question' | 'open_issue';

/** Élément ouvert (`vanyline-specdd`, `Item` : JSON de `GET /specdd`). */
interface SpecddItem {
  kind: Kind;
  path: string;
  line: number;
  component: string;
  title: string;
  text: string;
  id: string | null;
}

/** Réponse du relais : les éléments et les fichiers illisible(s) (FR-2 : signalés
 *  sans interrompre les autres). */
interface SpecddState {
  items: SpecddItem[];
  unreadable: string[];
}

const props = defineProps<{
  config?: unknown;
  /** Nom K8s de la sandbox — EXIGÉ par ce widget. */
  sandbox?: string;
  /** Projet de l'écran (pour « clic : ouvre le fichier à la ligne », route `ide`). */
  project?: string;
  /** Chemin du fichier édité (dans l'IDE) : alimente le filtre « fichier ouvert ». */
  file?: string;
}>();

const client = createApiClient();
const router = useRouter();
const sendToAssistant = useSendToAssistant();

const KINDS: readonly Kind[] = ['task_open', 'task_blocked', 'task_question', 'open_issue'];

const KIND_LABELS: Record<Kind, string> = {
  task_open: 'Tâches',
  task_blocked: 'Bloquées',
  task_question: 'Questions',
  open_issue: 'Open Issues',
};

/** Au plus 200 entrées rendues, puis « … N autres » (Must). */
const MAX_ENTRIES = 200;

/** Message dédié quand la lecture répond 404 : la sandbox tourne sur une image
 *  antérieure à celle de l'installation et n'a pas la route `/specdd`
 *  (SpecddWidget.sdd, Must « Sandbox antérieure »). */
const OLD_SANDBOX_MESSAGE =
  'Spécifications indisponibles : cette sandbox tourne sur une image antérieure, suspendez puis reprenez-la.';

// --- Données -------------------------------------------------------------------

const loading = ref(false);
const error = ref<string | null>(null);
const state = ref<SpecddState | null>(null);

/** Lecture de la liste (`GET /api/sandboxes/{name}/specdd`) : l'état et l'erreur
 *  sont rendus distinctement (Must). */
async function load(): Promise<void> {
  if (props.sandbox === undefined) return;
  loading.value = true;
  error.value = null;
  try {
    const value = await client.get<SpecddState>(
      `/api/sandboxes/${encodeURIComponent(props.sandbox)}/specdd`,
    );
    state.value = { items: value?.items ?? [], unreadable: value?.unreadable ?? [] };
  } catch (err) {
    state.value = null;
    // 404 : la sandbox tourne sur une image antérieure (pas de route `/specdd`) —
    // message dédié (SpecddWidget.sdd, Must « Sandbox antérieure »), jamais un
    // cadre vide ni le message brut.
    error.value =
      err instanceof ApiError && err.status === 404
        ? OLD_SANDBOX_MESSAGE
        : err instanceof ApiError
          ? err.message
          : String(err);
  } finally {
    loading.value = false;
  }
}

onMounted(load);
// Un rechargement de la liste (changement de sandbox) : les filtres, qui vivent
// dans le widget, survivent (Must).
watch(() => props.sandbox, load);

// --- Tri et filtres (état du widget : ils survivent à un rechargement) ----------

/** Tri par composant puis fichier (défaut), la ligne dans un fichier. */
const sortedItems = computed<SpecddItem[]>(() =>
  [...(state.value?.items ?? [])].sort(
    (a, b) =>
      a.component.localeCompare(b.component) || a.path.localeCompare(b.path) || a.line - b.line,
  ),
);

/** Compteurs par genre : le TOTAL des éléments (pas la liste filtrée) ; les
 *  compteurs sont aussi les filtres (Must). */
const counts = computed<Record<Kind, number>>(() => {
  const acc = { task_open: 0, task_blocked: 0, task_question: 0, open_issue: 0 };
  for (const item of sortedItems.value) acc[item.kind] += 1;
  return acc;
});

const components = computed<string[]>(() => [
  ...new Set(sortedItems.value.map((item) => item.component)),
]);

const kindFilters = ref<Kind[]>([]);
const componentFilter = ref('all');
const search = ref('');
const openFileOnly = ref(false);

function toggleKind(kind: Kind): void {
  const next = kindFilters.value.includes(kind)
    ? kindFilters.value.filter((k) => k !== kind)
    : [...kindFilters.value, kind];
  kindFilters.value = next;
}

/** Une spec gouverne-t-elle un fichier (vanyline-specdd, `governing_specs`) : sa
 *  propre spec (même répertoire, même base), la spec de chaque répertoire ancêtre
 *  (`<dir>/<nom>.sdd`) ou une spec de la racine (spec du projet, `tooling.sdd`). */
function governs(specPath: string, filePath: string): boolean {
  if (!specPath.endsWith('.sdd')) return false;
  const slash = filePath.lastIndexOf('/');
  const dir = filePath.slice(0, slash + 1);
  const base = filePath.slice(slash + 1).replace(/\.[^.]+$/, '');
  if (specPath === `${dir}${base}.sdd`) return true;
  let current = dir.slice(0, -1); // sans le '/' final
  for (;;) {
    const cut = current.lastIndexOf('/');
    const name = cut >= 0 ? current.slice(cut + 1) : current;
    if (name !== '' && specPath === `${current}/${name}.sdd`) return true;
    if (cut < 0) break;
    current = current.slice(0, cut);
  }
  return !specPath.includes('/');
}

const filtered = computed<SpecddItem[]>(() => {
  const query = search.value.trim().toLowerCase();
  return sortedItems.value.filter((item) => {
    if (kindFilters.value.length > 0 && !kindFilters.value.includes(item.kind)) return false;
    if (componentFilter.value !== 'all' && item.component !== componentFilter.value) return false;
    if (openFileOnly.value && props.file !== undefined) {
      if (item.path !== props.file && !governs(item.path, props.file)) return false;
    }
    if (query === '') return true;
    const haystack = `${item.path}\n${item.title}\n${item.text}\n${item.id ?? ''}`;
    return haystack.toLowerCase().includes(query);
  });
});

const shown = computed(() => filtered.value.slice(0, MAX_ENTRIES));
const hiddenCount = computed(() => filtered.value.length - MAX_ENTRIES);

// --- Clic : ouvre le fichier à la ligne (FR-5) -----------------------------------

/** Ouvre le fichier de l'élément à sa ligne : route nommée `ide` avec `file` et
 *  `line` (même contrat que « Ouvrir dans l'IDE » de CodeHealthWidget ; l'IDE lit
 *  la requête et ouvre l'éditeur à la position). */
function openItem(item: SpecddItem): void {
  if (props.project === undefined || props.sandbox === undefined) return;
  void router.push({
    name: 'ide',
    params: { projectName: props.project, sandboxName: props.sandbox },
    query: { file: item.path, line: String(item.line) },
  });
}

/** « Envoyer à l'assistant » : joint l'élément — une pièce `spec` dont l'origine
 *  porte chemin et ligne, le texte est celui de l'élément (texte brut). */
function attach(item: SpecddItem): void {
  sendToAssistant?.({
    kind: 'spec',
    label: `${item.title} · ${item.path}:${item.line}`,
    source: `${item.path}:${item.line}`,
    text: item.text,
  });
}
</script>

<template>
  <div class="specdd-widget" data-widget="specdd">
    <p v-if="sandbox === undefined" class="sw-error" role="alert">
      Le widget specdd exige une sandbox.
    </p>
    <LoadingSkeleton v-else-if="loading" />
    <ErrorCard v-else-if="error !== null" :message="error" />
    <div v-else-if="state !== null" class="sw-body">
      <!-- Compteurs par genre : ils sont aussi les filtres (clic : filtrer,
           re-cliquer : défiltrer). -->
      <div class="sw-counters" role="group" aria-label="Compteurs par genre">
        <button
          v-for="kind in KINDS"
          :key="kind"
          type="button"
          :data-test="`count-${kind}`"
          class="sw-counter"
          :class="{ 'sw-counter--active': kindFilters.includes(kind) }"
          :aria-pressed="kindFilters.includes(kind) ? 'true' : 'false'"
          @click="toggleKind(kind)"
        >
          {{ KIND_LABELS[kind] }} ({{ counts[kind] }})
        </button>
      </div>

      <!-- Recherche, filtre par composant et « fichier ouvert ». -->
      <div class="sw-filters">
        <input
          v-model="search"
          type="search"
          data-test="specdd-search"
          class="sw-filter sw-filter--search"
          placeholder="Rechercher (texte, titre, chemin)"
          aria-label="Rechercher un élément"
        />
        <select
          v-model="componentFilter"
          data-test="filter-component"
          class="sw-filter"
          aria-label="Filtrer par composant"
        >
          <option value="all">Tous les composants</option>
          <option v-for="c in components" :key="c" :value="c">{{ c === '' ? '(racine)' : c }}</option>
        </select>
        <button
          v-if="file !== undefined"
          type="button"
          data-test="open-file-filter"
          class="sw-open-file"
          :class="{ 'sw-open-file--active': openFileOnly }"
          :aria-pressed="openFileOnly ? 'true' : 'false'"
          @click="openFileOnly = !openFileOnly"
        >
          Fichier ouvert
        </button>
        <!-- « Actualiser » relit la liste (Must) ; les filtres, qui vivent dans
             le widget, survivent à la relecture. -->
        <button type="button" data-test="specdd-refresh" class="sw-refresh" @click="load()">
          Actualiser
        </button>
      </div>

      <!-- Fichiers illisible(s) : signalés, sans interrompre les autres (FR-2). -->
      <p v-if="state.unreadable.length > 0" data-test="specdd-unreadable" class="sw-unreadable">
        {{ state.unreadable.length }} fichier{{ state.unreadable.length > 1 ? 's' : '' }}
        illisible{{ state.unreadable.length > 1 ? 's' : '' }} : {{ state.unreadable.join(', ') }}
      </p>

      <!-- Les éléments : tri par composant puis fichier (défaut), texte brut. -->
      <ul v-if="shown.length > 0" class="sw-entries">
        <li
          v-for="item in shown"
          :key="`${item.kind}|${item.path}|${item.line}`"
          data-test="specdd-entry"
          class="sw-entry"
          tabindex="0"
          @click="openItem(item)"
          @keydown.enter.prevent="openItem(item)"
          @keydown.space.prevent="openItem(item)"
        >
          <span class="sw-entry__kind">{{ KIND_LABELS[item.kind] }}</span>
          <span data-test="entry-path" class="mono" :title="item.path">{{ item.path }}:{{ item.line }}</span>
          <span v-if="item.id" class="mono sw-entry__id">{{ item.id }}</span>
          <span class="sw-entry__title">{{ item.title }}</span>
          <span class="sw-entry__text">{{ item.text }}</span>
          <!-- « Envoyer à l'assistant » : joint l'élément (genre `spec`) ; sans
               registre (pas de chat à l'écran), le bouton n'est pas rendu. -->
          <button
            v-if="sendToAssistant !== null"
            type="button"
            data-test="send-to-assistant"
            class="sw-send"
            @click.stop="attach(item)"
          >
            Envoyer à l'assistant
          </button>
        </li>
      </ul>
      <p v-if="hiddenCount > 0" data-test="specdd-more" class="sw-more">
        … {{ hiddenCount }} autres
      </p>
      <!-- Erreur, liste vide et filtrage sans résultat : trois états dits
           distinctement (Must). -->
      <p v-if="state.items.length === 0" data-test="specdd-none" class="sw-empty">
        Aucun élément ouvert.
      </p>
      <p v-else-if="filtered.length === 0" data-test="specdd-empty" class="sw-empty">
        Aucun élément ne correspond.
      </p>
    </div>
  </div>
</template>

<style scoped>
.specdd-widget {
  min-width: 0;
  overflow-x: hidden;
}

.sw-body {
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-width: 0;
}

/* Compteurs par genre (aussi filtres). */
.sw-counters {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.sw-counter {
  font: inherit;
  font-size: 12px;
  padding: 2px 8px;
  border-radius: 999px;
  border: 1px solid var(--border, #d1d9e0);
  background: transparent;
  color: var(--muted, #59636e);
  cursor: pointer;
}

.sw-counter--active {
  color: var(--accent, #4c6ef5);
  border-color: var(--accent, #4c6ef5);
  font-weight: 600;
}

.sw-counter:focus-visible,
.sw-open-file:focus-visible,
.sw-refresh:focus-visible {
  outline: 2px solid var(--accent, #4c6ef5);
  outline-offset: 2px;
}

/* Recherche, filtre composant, « fichier ouvert ». */
.sw-filters {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.sw-filter {
  min-height: var(--ctl-h, 32px);
  padding: 0 8px;
  border: 1px solid var(--border, #d1d9e0);
  border-radius: 6px;
  background: var(--surface-2, #f6f8fa);
  color: var(--text, inherit);
  font: inherit;
  font-size: 13px;
  min-width: 0;
}

.sw-filter--search {
  flex: 1 1 160px;
}

.sw-filter:focus-visible {
  outline: 2px solid var(--accent, #4c6ef5);
  outline-offset: 2px;
}

.sw-open-file {
  min-height: var(--ctl-h, 32px);
  padding: 0 10px;
  border: 1px solid var(--border, #d1d9e0);
  border-radius: 6px;
  background: transparent;
  color: var(--muted, #59636e);
  font: inherit;
  font-size: 13px;
  cursor: pointer;
}

.sw-open-file--active {
  color: var(--accent, #4c6ef5);
  border-color: var(--accent, #4c6ef5);
}

/* « Actualiser » : relit la liste (même relief que les autres filtres). */
.sw-refresh {
  min-height: var(--ctl-h, 32px);
  padding: 0 10px;
  border: 1px solid var(--border, #d1d9e0);
  border-radius: 6px;
  background: transparent;
  color: var(--muted, #59636e);
  font: inherit;
  font-size: 13px;
  cursor: pointer;
}

/* Fichiers illisible(s) : avertissement, jamais bloquant. */
.sw-unreadable {
  margin: 0;
  padding: 6px 10px;
  border: 1px solid var(--warn, #9a6700);
  border-radius: 8px;
  color: var(--warn, #9a6700);
  font-size: 13px;
  overflow-wrap: anywhere;
}

/* Les éléments : une ligne par élément ouvert, texte brut. */
.sw-entries {
  list-style: none;
  margin: 0;
  padding: 0;
  display: grid;
  gap: 6px;
}

.sw-entry {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 6px;
  min-width: 0;
  padding: 6px 10px;
  border: 1px solid var(--border, #d1d9e0);
  border-left-width: 4px;
  border-left-color: var(--accent, #4c6ef5);
  border-radius: 8px;
  font-size: 13px;
  overflow-wrap: anywhere;
  cursor: pointer;
}

.sw-entry:focus-visible {
  outline: 2px solid var(--accent, #4c6ef5);
  outline-offset: 2px;
}

.sw-entry__kind {
  font-weight: 600;
}

.sw-entry__title {
  color: var(--text, inherit);
}

.sw-entry__id,
.sw-entry__text {
  color: var(--muted, #59636e);
}

.mono {
  font-family: var(--font-mono);
}

.sw-send {
  margin-left: auto;
  min-height: var(--ctl-h, 32px);
  padding: 0 10px;
  border: 1px solid var(--border, #d1d9e0);
  border-radius: 6px;
  background: var(--surface-2, #f6f8fa);
  color: var(--text, inherit);
  font: inherit;
  font-size: 12px;
  cursor: pointer;
}

.sw-send:focus-visible {
  outline: 2px solid var(--accent, #4c6ef5);
  outline-offset: 2px;
}

.sw-more,
.sw-empty {
  margin: 0;
  color: var(--muted, #59636e);
  font-size: 12px;
}

.sw-error {
  color: var(--err, #cf222e);
  font-size: 13px;
  overflow-wrap: anywhere;
}
</style>