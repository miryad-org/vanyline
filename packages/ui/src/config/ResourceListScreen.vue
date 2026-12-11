<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { useResourceRepo } from './resourceRepo';
import type { ResourceName } from './resourceRepo';
import { pairOf } from './resources';
import type { ResourceEntry } from './resources';
import LoadingSkeleton from '../common/LoadingSkeleton.vue';

/** Contrat : `ResourceListScreen.sdd` — liste générique d'une ressource (lignes, badge
 *  d'espace, recherche, création, ouverture du formulaire, suppression, duplication d'une
 *  entrée du catalogue). Elle lit `resources.ts` et le dépôt injecté ; elle ne connaît
 *  aucun formulaire : elle émet `open(row)` / `created` et recharge sa liste à la demande
 *  (`reload()`, fin de tour de l'agent de configuration). */

const props = defineProps<{ resource: ResourceEntry }>();
/** `created` porte l'espace choisi dans la liste (« Créer » : privé, « Créer dans le
 *  catalogue » : catalogue — `ResourceListScreen.sdd` `Handles`) ; la coque le
 *  transmet au formulaire (prop `space`). */
const emit = defineEmits<{ open: [row: Record<string, unknown>]; created: [space: 'user' | 'catalog'] }>();

/** Ligne de la liste, taguée de son espace (paire privé/catalogue). */
interface TaggedRow {
  row: Record<string, unknown>;
  space: 'user' | 'catalog' | null;
}

const repo = useResourceRepo();

const rows = ref<TaggedRow[]>([]);
const loading = ref(true);
const loadError = ref<string | null>(null);
const actionError = ref<string | null>(null);
const isAdmin = ref(false);
/** Recherche : filtre les lignes AFFICHÉES par leur libellé, sans requête. */
const search = ref('');

/** Colonne du libellé d'une ligne : la première colonne de l'entrée. */
const labelColumn = computed(() => props.resource.columns[0] ?? 'name');

/** Ressource catalogue de la paire (liste à deux espaces) ; `undefined` hors paire. */
const pair = computed<ResourceName | undefined>(() => pairOf(props.resource.name));

function labelOf(row: Record<string, unknown>): string {
  const value = row[labelColumn.value];
  return value === undefined || value === null ? '' : String(value);
}

/** Refus du serveur présenté sans le deviner : 403 « droits insuffisants » (jamais une
 *  panne), 409 « existe déjà », erreur de hook avec son code. */
function describeError(e: unknown): string {
  const err = e as { status?: number; code?: string; message?: string } | null;
  if (err?.status === 403) return `Droits insuffisants — ${err.message ?? 'refusé par le serveur'}`;
  if (err?.status === 409) return `Existe déjà — ${err.message ?? 'contrainte d\'unicité'}`;
  const code = err?.code ? `${err.code} : ` : '';
  return `${code}${err?.message ?? String(e)}`;
}

/** Écriture d'une ressource d'administrateur : seulement pour l'administrateur. */
const canWrite = computed(() => !props.resource.adminOnly || isAdmin.value);

async function loadRows(): Promise<TaggedRow[]> {
  const { space } = props.resource;
  if (space === 'user') {
    // Une seule liste à deux espaces : privé + catalogue fusionnés (FR-1, DEC-3).
    const catalogResource = pair.value;
    const [prives, catalogues] = await Promise.all([
      repo.list(props.resource.name, { all: true }),
      catalogResource === undefined
        ? Promise.resolve({ items: [] as Record<string, unknown>[], total: 0 })
        : repo.list(catalogResource, { all: true }),
    ]);
    return [
      ...prives.items.map((row) => ({ row, space: 'user' as const })),
      ...catalogues.items.map((row) => ({ row, space: 'catalog' as const })),
    ];
  }
  const res = await repo.list(props.resource.name, { all: true });
  return res.items.map((row) => ({ row, space }));
}

async function load(): Promise<void> {
  loading.value = true;
  loadError.value = null;
  try {
    isAdmin.value = (await repo.me()).isAdmin;
    const loaded = await loadRows();
    rows.value = loaded.sort((a, b) => labelOf(a.row).localeCompare(labelOf(b.row)));
  } catch (e) {
    rows.value = [];
    loadError.value = describeError(e);
  } finally {
    loading.value = false;
  }
}

/** Pastille d'état : version activée, brouillon, sinon neutre. */
function stateOf(row: Record<string, unknown>): 'active' | 'draft' | 'none' {
  if (row.active !== undefined && row.active !== null) return 'active';
  if (row.draft !== undefined && row.draft !== null) return 'draft';
  return 'none';
}

/** Ligne modifiable : actions d'écriture ouvertes (ressource non d'administrateur ou
 *  administrateur) ; une ligne du catalogue est en lecture seule pour un non-administrateur. */
function canEdit(item: TaggedRow): boolean {
  if (!canWrite.value) return false;
  if (item.space === 'catalog') return isAdmin.value;
  return true;
}

/** « Dupliquer vers mon espace » : entrée du catalogue d'une paire, avec équivalent privé. */
function canDuplicate(item: TaggedRow): boolean {
  return item.space === 'catalog' && props.resource.space === 'user' && pair.value !== undefined;
}

async function duplicate(item: TaggedRow): Promise<void> {
  actionError.value = null;
  try {
    const body = repo.duplicateToPrivate(pair.value as ResourceName, item.row);
    await repo.create(props.resource.name, body);
    await load();
  } catch (e) {
    actionError.value = describeError(e);
  }
}

/** Suppression : elle vise la ressource de l'ESPACE de la ligne — une ligne du
 *  catalogue vise la ressource de catalogue de la paire, JAMAIS la ressource
 *  privée de même identifiant — après une confirmation qui nomme l'entrée et
 *  son espace (`ResourceListScreen.sdd` `Handles`). */
async function remove(item: TaggedRow): Promise<void> {
  const catalogLine = item.space === 'catalog' && pair.value !== undefined;
  const target = catalogLine ? (pair.value as ResourceName) : props.resource.name;
  const spaceLabel = catalogLine ? 'Catalogue' : 'Privé';
  if (!window.confirm(`Supprimer « ${labelOf(item.row)} » (${spaceLabel}) ?`)) return;
  actionError.value = null;
  try {
    await repo.remove(target, item.row.id as number);
    await load();
  } catch (e) {
    // La liste est inchangée : seul le refus est affiché.
    actionError.value = describeError(e);
  }
}

/** Lignes affichées : filtrées par le champ de recherche (libellé, sans requête). */
const visibleRows = computed(() => {
  const needle = search.value.trim().toLowerCase();
  if (needle === '') return rows.value;
  return rows.value.filter((item) => labelOf(item.row).toLowerCase().includes(needle));
});

defineExpose({ reload: load });
onMounted(load);
</script>

<template>
  <section class="resource-list">
    <header class="list-head">
      <h2 class="list-title">{{ resource.label }}</h2>
      <input
        v-if="!loading && loadError === null"
        type="search"
        data-testid="search"
        class="list-search"
        aria-label="Rechercher"
        placeholder="Rechercher…"
        v-model="search"
      />
      <span class="list-actions">
        <button
          v-if="canWrite && !loading && loadError === null && rows.length > 0"
          type="button"
          data-testid="create"
          class="btn btn-create"
          @click="emit('created', 'user')"
        >
          Créer
        </button>
        <button
          v-if="canWrite && isAdmin && pair !== undefined && !loading && loadError === null && rows.length > 0"
          type="button"
          data-testid="create-catalog"
          class="btn btn-create"
          @click="emit('created', 'catalog')"
        >
          Créer dans le catalogue
        </button>
      </span>
    </header>

    <div v-if="actionError" role="alert" class="list-action-error">
      <p class="error-text">{{ actionError }}</p>
    </div>

    <div v-if="loading" data-testid="list-loading" class="list-loading">
      <LoadingSkeleton />
    </div>

    <div v-else-if="loadError !== null" data-testid="list-error" class="list-error" role="alert">
      <p class="error-text">{{ loadError }}</p>
      <button type="button" data-testid="retry" class="btn" @click="load">Réessayer</button>
    </div>

    <!-- Liste réellement vide : message et création — « Créer dans le catalogue »
         aussi, réservé à l'administrateur (ResourceListScreen.sdd `Handles`). -->
    <div v-else-if="rows.length === 0" data-testid="list-empty" class="list-empty">
      <p class="empty-text">Aucune entrée pour l'instant.</p>
      <span class="list-actions">
        <button type="button" data-testid="create" class="btn btn-create" @click="emit('created', 'user')">
          Créer
        </button>
        <button
          v-if="isAdmin && pair !== undefined"
          type="button"
          data-testid="create-catalog"
          class="btn btn-create"
          @click="emit('created', 'catalog')"
        >
          Créer dans le catalogue
        </button>
      </span>
    </div>

    <!-- Recherche sans résultat : le message le dit, sans reprendre l'état « liste vide ». -->
    <div v-else-if="visibleRows.length === 0" data-testid="list-no-results" class="list-empty">
      <p class="empty-text">Aucun résultat pour « {{ search }} ».</p>
    </div>

    <ul v-else data-testid="resource-rows" class="resource-rows">
      <li
        v-for="(item, index) in visibleRows"
        :key="`${item.space ?? 'seul'}-${String(item.row.id)}-${index}`"
        class="resource-row"
        data-testid="resource-row"
      >
        <span class="dot" :data-state="stateOf(item.row)" aria-hidden="true" />
        <span class="row-label">{{ labelOf(item.row) }}</span>
        <span v-if="item.space !== null" class="space-badge" :data-space="item.space">
          {{ item.space === 'user' ? 'Privé' : 'Catalogue' }}
        </span>
        <span class="row-actions">
          <button
            v-if="canEdit(item)"
            type="button"
            data-testid="edit"
            class="btn"
            @click="emit('open', item.row)"
          >
            Modifier
          </button>
          <button
            v-if="canEdit(item)"
            type="button"
            data-testid="remove"
            class="btn btn-danger"
            @click="remove(item)"
          >
            Supprimer
          </button>
          <button
            v-if="canDuplicate(item)"
            type="button"
            data-testid="duplicate"
            class="btn"
            @click="duplicate(item)"
          >
            Dupliquer vers mon espace
          </button>
        </span>
      </li>
    </ul>
  </section>
</template>

<style scoped>
/* Contrats : layout.sdd (la page ne défile jamais, région de contenu qui défile en
   interne) et ResourceListScreen.sdd (lignes empilées sous md, aucun défilement
   horizontal). Contrôles à var(--ctl-h) ; jamais de hauteur en dur. */
.resource-list {
  min-width: 0;
  max-width: 860px;
}
.list-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-bottom: 10px;
}
.list-title {
  font-size: 16px;
  font-weight: 600;
  margin: 0;
}
.list-search {
  min-height: var(--ctl-h, 32px);
  flex: 1;
  min-width: 0;
  max-width: 240px;
  padding: 0 10px;
  border: 1px solid #2a2a3a;
  border-radius: 6px;
  background: transparent;
  color: inherit;
  font: inherit;
  font-size: 12.5px;
}
.list-actions {
  display: flex;
  gap: 6px;
  flex-wrap: wrap;
}
.list-action-error {
  margin-bottom: 10px;
}
.error-text {
  font-size: 13px;
  color: var(--err, #e85d5d);
  margin: 4px 0;
}
.empty-text {
  font-size: 13px;
  color: #6a7185;
  margin: 4px 0 10px;
}
.resource-rows {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}
.resource-row {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  flex-wrap: wrap;
  padding: 6px 10px;
  border: 1px solid #1c1c2a;
  border-radius: 8px;
}
.dot {
  flex: none;
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: #4a5165;
}
.dot[data-state='active'] {
  background: #3fb27f;
}
.dot[data-state='draft'] {
  background: #d9a13b;
}
.row-label {
  font-weight: 600;
  font-size: 13px;
  overflow-wrap: anywhere;
}
.space-badge {
  flex: none;
  font-size: 11px;
  color: #9aa1b5;
  border: 1px solid #2a2a3a;
  border-radius: 999px;
  padding: 1px 8px;
}
.row-actions {
  margin-left: auto;
  display: flex;
  gap: 6px;
  flex-wrap: wrap;
}
.btn {
  appearance: none;
  min-height: var(--ctl-h, 32px);
  padding: 0 10px;
  border: 1px solid #2a2a3a;
  border-radius: 6px;
  background: transparent;
  color: inherit;
  font: inherit;
  font-size: 12.5px;
  cursor: pointer;
}
.btn-create {
  border-color: #3fb27f;
}
.btn-danger {
  border-color: #e85d5d;
}
/* Sous md (layout.sdd) : les lignes passent en pile, la page ne défile jamais. */
@media (max-width: 767px) {
  .resource-row {
    flex-direction: column;
    align-items: flex-start;
  }
  .row-actions {
    margin-left: 0;
  }
}
</style>