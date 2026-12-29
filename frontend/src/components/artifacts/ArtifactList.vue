<script setup lang="ts">
// Contrat : ./ArtifactView.sdd — ArtifactList : la liste des artefacts d'un projet, par
// groupes (ordre alphabétique), leurs artefacts du plus récent au plus ancien
// (`updated_at`). Données par `GET /api/projects/{projectName}/artifacts`
// (app/src/api/artifacts.sdd : résolution du nom en projet côté serveur ; la forme
// `[{ id, group, title, format, updated_at }]` ne contient AUCUN `html` — Handles) ; chaque
// artefact est un bouton qui ouvre sa page (route `artifact`), un format `svg` étant
// signalé par un badge « SVG ».
// États : chargement, vide (« demandez à l'assistant une maquette »), erreur avec
// Réessayer. Usage à 360 px (Must) : aucune largeur fixe, tout s'enroule.

import { computed, inject, onMounted, ref } from 'vue';
import { useRouter } from 'vue-router';
import { createApiClient } from '../../api/client';
import type { IdeOpenFn } from '../ideDocuments';

/** Artefact rendu par la route projet (app/src/api/artifacts.sdd — jamais `html`). */
interface ArtifactSummary {
  id: number;
  group: string;
  title: string;
  /** Format de l'artefact (`app/src/api/artifacts.sdd` : `html` ou `svg`). */
  format: 'html' | 'svg';
  updated_at: string;
}

const props = defineProps<{
  /** Projet de l'écran : nom résolu en projet côté serveur ; sert aussi à la navigation. */
  projectName: string;
}>();

// Ouvreur injecté par `IdeShell` (ide.sdd 0.1.1) : dans l'IDE, le choix d'un
// artefact l'ouvre dans un onglet du centre au lieu de naviguer vers la route
// `artifact`. Hors de l'IDE (non injecté), la navigation est inchangée.
const ideOpen = inject<IdeOpenFn | undefined>('ide-open', undefined);

const router = useRouter();
const client = createApiClient();

/** État de la liste : chargement, lignes lues ou erreur. */
type ListState =
  | { status: 'loading' }
  | { status: 'ready'; rows: ArtifactSummary[] }
  | { status: 'error'; message: string };

const state = ref<ListState>({ status: 'loading' });

async function load(): Promise<void> {
  state.value = { status: 'loading' };
  try {
    const items = await client.get<ArtifactSummary[]>(
      `/api/projects/${encodeURIComponent(props.projectName)}/artifacts`,
    );
    state.value = { status: 'ready', rows: items };
  } catch (err) {
    state.value = { status: 'error', message: err instanceof Error ? err.message : String(err) };
  }
}

onMounted(load);

/** Un groupe : son nom et ses artefacts, du plus récent au plus ancien. */
interface ArtifactGroup {
  name: string;
  rows: ArtifactSummary[];
}

/** Groupes en ordre alphabétique ; artefacts du plus récent au plus ancien (Exposes). */
const groups = computed<ArtifactGroup[]>(() => {
  if (state.value.status !== 'ready') return [];
  const parGroupe = new Map<string, ArtifactSummary[]>();
  for (const row of state.value.rows) {
    const bucket = parGroupe.get(row.group);
    if (bucket === undefined) parGroupe.set(row.group, [row]);
    else bucket.push(row);
  }
  return [...parGroupe.entries()]
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([name, rows]) => ({
      name,
      rows: [...rows].sort((x, y) => y.updated_at.localeCompare(x.updated_at)),
    }));
});

/** Clic sur un artefact : dans l'IDE, l'ouvreur injecté `ide-open` l'ouvre
 *  dans un onglet du centre (ide.sdd 0.1.1) ; hors de l'IDE, sa page s'ouvre
 *  (route `artifact`, params entiers — router.sdd). */
function open(row: ArtifactSummary): void {
  if (ideOpen !== undefined) {
    ideOpen('artifact', String(row.id), row.title);
    return;
  }
  void router.push({
    name: 'artifact',
    params: { projectName: props.projectName, artifactId: row.id },
  });
}
</script>

<template>
  <div class="artifact-list" data-test="artifact-list">
    <p v-if="state.status === 'loading'" class="al-state" data-test="artifact-list-loading">
      Chargement…
    </p>
    <div v-else-if="state.status === 'error'" class="al-state" data-test="artifact-list-error">
      <p role="alert">{{ state.message }}</p>
      <button type="button" class="al-btn" data-test="btn-retry" @click="load">Réessayer</button>
    </div>
    <template v-else>
      <p v-if="groups.length === 0" class="al-state" data-test="artifact-list-empty">
        Aucun artefact — demandez à l'assistant une maquette.
      </p>
      <section v-for="g in groups" :key="g.name" class="al-group" data-test="artifact-group">
        <h2 class="al-group__name">{{ g.name }}</h2>
        <ul class="al-items">
          <li v-for="row in g.rows" :key="row.id">
            <button type="button" class="al-item" data-test="artifact-item" @click="open(row)">
              {{ row.title }}
              <span v-if="row.format === 'svg'" class="al-badge" data-test="artifact-badge-svg">SVG</span>
            </button>
          </li>
        </ul>
      </section>
    </template>
  </div>
</template>

<style scoped>
/* Tokens du thème (theme.css) ; aucune couleur en dur. Liste utilisable à 360 px :
   aucune largeur fixe, les artefacts s'enroulent. */
.artifact-list {
  min-width: 0;
  overflow-x: hidden;
  color: var(--text);
  font-family: var(--font-sans);
}

.al-state {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 12px;
  margin: 0;
  color: var(--muted);
  font-size: 13px;
}

.al-btn {
  padding: 6px 12px;
  background: var(--surface-2);
  border: 1px solid var(--border);
  border-radius: 6px;
  color: var(--text);
  font-size: 13px;
  cursor: pointer;
}

.al-btn:hover {
  border-color: var(--accent);
}

.al-group {
  margin-bottom: 16px;
}

.al-group__name {
  margin: 0 0 8px;
  font-size: 14px;
  font-weight: 600;
  overflow-wrap: anywhere;
}

.al-items {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.al-item {
  max-width: 100%;
  padding: 6px 12px;
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 8px;
  color: var(--text);
  font-size: 13px;
  text-align: left;
  overflow-wrap: anywhere;
  cursor: pointer;
}

.al-item:hover {
  border-color: var(--accent);
}

/* Badge « SVG » : signale un dessin (format svg de la liste). */
.al-badge {
  margin-left: 6px;
  padding: 1px 5px;
  background: var(--surface-2);
  border: 1px solid var(--border);
  border-radius: 4px;
  color: var(--muted);
  font-size: 10px;
  vertical-align: middle;
}
</style>