<script setup lang="ts">
// ProjectsWidget.sdd — widget `projects` : les projets de l'utilisateur en CARTES (nom,
// URL du dépôt en police mono, état de clonage, nombre de sandboxes par phase), création
// d'un projet. Reprend l'accueil en cartes. Toute donnée partagée passe par
// `useDashboardData` (`FR-10`) ; la suppression passe par un menu de la carte ; les états
// utilisent `--ok`/`--warn`/`--err` AVEC un libellé texte (jamais la couleur seule).
// Le défilement est interne au widget (`layout.sdd`) : aucune largeur fixe, tout
// s'enroule à 360 px.

import { computed, ref, watch } from 'vue';
import { useRouter } from 'vue-router';
import { DialogClose } from 'reka-ui';
import { ApiError, createApiClient } from '../../../api/client';
import { createResourceClient } from '../../../api/resourceClient';
import { reconnectNow } from '../../../composables/useSandboxState';
import { useDashboardData, type ProjectInfo } from '../useDashboardData';
import { fetchAge, type FetchAge } from '../fetchAge';
import DialogShell from '../../common/DialogShell.vue';
import ErrorCard from '../../common/ErrorCard.vue';
import Field from '../../common/Field.vue';
import LoadingSkeleton from '../../common/LoadingSkeleton.vue';

const emit = defineEmits<{
  /** Navigation vers l'écran du projet (l'écran décide de la route). */
  open: [project: string];
  /** Un projet vient d'être créé (l'écran peut rafraîchir). */
  created: [];
}>();

defineProps<{ config?: unknown }>();

const data = useDashboardData();
const router = useRouter();
const projects = data.projects();
/** Sandboxes de TOUS les projets : seulement pour les pastilles par phase des cartes. */
const allSandboxes = data.sandboxes();
const client = createApiClient();

/** État du clone initial : tiré du statut du Project, sans recalcul côté client. */
function cloneLabel(p: ProjectInfo): string {
  if (p.status?.cloned === true) return 'Cloné';
  if (p.status?.cloned === false) return 'En cours';
  return '—';
}

function isCloning(p: ProjectInfo): boolean {
  return p.status?.cloned === false;
}

/** Âge du dernier fetch affiché à côté de « Cloné » (tâche 0.2.0, ProjectsWidget.sdd) ;
 *  `null` sans `status.lastFetch` — alors rien de plus. */
function lastFetch(p: ProjectInfo): FetchAge | null {
  return fetchAge(p.status?.lastFetch);
}

function stateTone(p: ProjectInfo): 'ok' | 'warn' | 'muted' {
  if (p.status?.cloned === true) return 'ok';
  if (p.status?.cloned === false) return 'warn';
  return 'muted';
}

/** Pastilles d'une carte : décompte des sandboxes du projet par phase (« Running » = active). */
function sandboxPills(name: string): { label: string; active: boolean }[] {
  const s = allSandboxes.value;
  if (s.status !== 'ready') return [];
  const counts = new Map<string, number>();
  for (const sb of s.value) {
    if (sb.spec.project !== name) continue;
    const phase = sb.phase ?? 'inconnue';
    counts.set(phase, (counts.get(phase) ?? 0) + 1);
  }
  if (counts.size === 0) return [{ label: 'aucune sandbox', active: false }];
  return [...counts].map(([phase, n]) =>
    phase === 'Running'
      ? { label: `${n} active${n > 1 ? 's' : ''}`, active: true }
      : { label: `${n} ${phase}`, active: false },
  );
}

// --- Création -------------------------------------------------------------------

const modalOpen = ref(false);
const formName = ref('');
const formRepo = ref('');
/** Branche par défaut demandée à la création : vide = `main` (ProjectsWidget.sdd). */
const formBranch = ref('');
const creationError = ref<string | null>(null);
/** Échec de suppression : affiché dans le widget, jamais dans une boîte fermée
 *  (ProjectsWidget.sdd : « un échec de suppression ou de création est affiché dans le
 *  widget »). */
const deleteError = ref<string | null>(null);

function openCreate(): void {
  formName.value = '';
  formRepo.value = '';
  formBranch.value = '';
  creationError.value = null;
  modalOpen.value = true;
}

async function createProject(): Promise<void> {
  creationError.value = null;
  try {
    await client.post('/api/projects', {
      name: formName.value.trim(),
      repoUrl: formRepo.value.trim(),
      // Branche par défaut : vide = `main` (ProjectsWidget.sdd, « branche par défaut »).
      defaultBranch: formBranch.value.trim() || 'main',
    });
    // Un utilisateur sans Owner voit son socket fermé aussitôt par le backend :
    // on rouvre sans attendre le back-off pour s'abonner au premier Project.
    reconnectNow();
    emit('created');
    modalOpen.value = false;
    await data.refresh('projects');
  } catch (e) {
    creationError.value = e instanceof ApiError ? e.message : String(e);
  }
}

async function deleteProject(name: string): Promise<void> {
  deleteError.value = null;
  try {
    await client.delete(`/api/projects/${encodeURIComponent(name)}`);
    await data.refresh('projects');
  } catch (e) {
    // Le message du serveur est affiché dans le widget, pas dans une boîte fermée.
    deleteError.value = e instanceof ApiError ? e.message : String(e);
  }
}

// --- Changer l'URL du dépôt (tâche 0.2.0, ProjectsWidget.sdd) -------------------------

/** Projet dont l'URL du dépôt est en cours de changement ; `null` : aucun formulaire ouvert. */
const repoEditPour = ref<string | null>(null);
/** URL saisie — préremplie de l'URL actuelle à l'ouverture du formulaire. */
const repoEditUrl = ref('');
/** Refus du serveur : affiché dans la carte, la saisie est gardée. */
const repoEditError = ref<string | null>(null);

function ouvrirEditionRepo(p: ProjectInfo): void {
  repoEditPour.value = p.metadata.name;
  repoEditUrl.value = p.spec?.repoUrl ?? '';
  repoEditError.value = null;
}

/** Message d'un refus : le corps JSON `{"error": "…"}` de l'app, sinon le statut seul. */
async function messageRefus(response: Response): Promise<string> {
  try {
    const corps = (await response.json()) as { error?: unknown };
    if (typeof corps.error === 'string') return corps.error;
  } catch {
    // Corps non JSON : le statut porte l'information.
  }
  return `HTTP ${response.status}`;
}

async function validerEditionRepo(name: string): Promise<void> {
  repoEditError.value = null;
  try {
    // `PATCH /api/projects/{name}` `{repoUrl}` (nest `/api` de l'app, cf. `app/src/api/mod.rs`) ;
    // un refus laisse le formulaire ouvert avec la saisie (ProjectsWidget.sdd).
    const response = await client.open(`/api/projects/${encodeURIComponent(name)}`, {
      method: 'PATCH',
      body: { repoUrl: repoEditUrl.value.trim() },
    });
    if (!response.ok) {
      repoEditError.value = await messageRefus(response);
      return;
    }
    repoEditPour.value = null;
    // Les projets sont rechargés : la carte montre la nouvelle URL.
    await data.refresh('projects');
  } catch (e) {
    repoEditError.value = e instanceof Error ? e.message : String(e);
  }
}

const cards = computed<ProjectInfo[]>(() =>
  projects.value.status === 'ready' ? projects.value.value : [],
);

// --- Groupes (ProjectsWidget.sdd « Groupes » : ressource `project-groups` par
// `resourceClient`, une ligne par groupe avec ses noms de projets) ----------------

/** Ligne de la ressource `project-groups` (`app/src/db/entities/project_groups.sdd`). */
interface ProjectGroupRow {
  id: number;
  name: string;
  projects: unknown;
}

/** Une section d'affichage : les cartes d'un groupe, ou « Sans groupe », ou tout
 *  (ressource indisponible ou aucun groupe — alors l'affichage actuel, sans titre). */
interface ProjectSection {
  key: string;
  /** Titre de la section ; `null` = affichage plat, sans titre. */
  name: string | null;
  groupId: number | null;
  projects: ProjectInfo[];
}

const groupsClient = createResourceClient(client);
const groupRows = ref<ProjectGroupRow[]>([]);
/** Échec de la ressource : la liste des projets entière, non groupée, avec le message. */
const groupsError = ref<string | null>(null);
/** Échec d'une écriture de groupe : affiché dans le widget, la liste reste groupée. */
const groupOpError = ref<string | null>(null);

/** Les noms rangés d'une ligne (une forme impossible ne désigne aucun projet). */
function rowProjects(row: ProjectGroupRow): string[] {
  return Array.isArray(row.projects)
    ? row.projects.filter((x): x is string => typeof x === 'string')
    : [];
}

/** Groupes triés par nom (ordre alphabétique de l'affichage). */
const sortedGroups = computed<ProjectGroupRow[]>(() =>
  [...groupRows.value].sort((a, b) => a.name.localeCompare(b.name, 'fr')),
);

/** Le groupe qui range un projet (au plus un — refus serveur `VNL-APP-PGR-002`). */
function groupOf(name: string): ProjectGroupRow | undefined {
  return groupRows.value.find((row) => rowProjects(row).includes(name));
}

async function loadGroups(): Promise<void> {
  try {
    const res = await groupsClient.list<ProjectGroupRow>('project-groups');
    groupRows.value = res.items;
    groupsError.value = null;
  } catch (e) {
    groupRows.value = [];
    groupsError.value = e instanceof Error ? e.message : String(e);
  }
}

void loadGroups();

// Fin d'un tour de chat de l'écran (`turns` de `useDashboardData`) : les groupes
// sont relus — un rangement fait par l'agent apparaît sans recharger la page
// (ProjectsWidget.sdd « Groupes »). Le chargement initial reste celui du montage.
watch(
  () => data.turns.value,
  () => {
    void loadGroups();
  },
);

/** Affichage groupé : vrai ssi la ressource a répondu et porte au moins un groupe. */
const grouped = computed<boolean>(() => groupsError.value === null && groupRows.value.length > 0);

/** Sections affichées : un groupe par ligne (titre, ordre alphabétique, cartes rangées —
 *  un nom de projet disparu est ignoré, un groupe sans projet existant n'est pas affiché),
 *  puis « Sans groupe » ; sans regroupement possible, une seule section sans titre. */
const sections = computed<ProjectSection[]>(() => {
  const all = cards.value;
  if (!grouped.value) return [{ key: 'all', name: null, groupId: null, projects: all }];
  const out: ProjectSection[] = [];
  const rangés = new Set<string>();
  for (const row of sortedGroups.value) {
    const noms = new Set(rowProjects(row));
    const dans = all.filter((p) => noms.has(p.metadata.name) && !rangés.has(p.metadata.name));
    for (const p of dans) rangés.add(p.metadata.name);
    if (dans.length > 0) {
      out.push({ key: `g:${row.id}`, name: row.name, groupId: row.id, projects: dans });
    }
  }
  const restants = all.filter((p) => !rangés.has(p.metadata.name));
  if (restants.length > 0) {
    out.push({ key: 'none', name: 'Sans groupe', groupId: null, projects: restants });
  }
  return out;
});

// Pliage d'un groupe : l'état est mémorisé dans le navigateur (ProjectsWidget.sdd).
const COLLAPSE_KEY = 'vanyline:projects-widget:collapsed-groups';

function readCollapsed(): Set<string> {
  try {
    const brut: unknown = JSON.parse(localStorage.getItem(COLLAPSE_KEY) ?? '[]');
    return new Set(Array.isArray(brut) ? brut.filter((x): x is string => typeof x === 'string') : []);
  } catch {
    return new Set();
  }
}

const collapsed = ref<Set<string>>(readCollapsed());

function isCollapsed(name: string): boolean {
  return collapsed.value.has(name);
}

function toggleCollapsed(name: string): void {
  const suivant = new Set(collapsed.value);
  if (suivant.has(name)) suivant.delete(name);
  else suivant.add(name);
  collapsed.value = suivant;
  try {
    localStorage.setItem(COLLAPSE_KEY, JSON.stringify([...suivant]));
  } catch {
    // Stockage indisponible : le pliage reste fonctionnel, non mémorisé.
  }
}

/** « Ranger dans… » : le projet quitte son ancien groupe AVANT d'entrer dans le nouveau
 *  (le serveur refuse un nom déjà rangé ailleurs — `VNL-APP-PGR-002`). */
async function organize(
  name: string,
  cible: { kind: 'groupe'; row: ProjectGroupRow } | { kind: 'nouveau'; nom: string } | { kind: 'aucun' },
): Promise<void> {
  groupOpError.value = null;
  try {
    const actuel = groupOf(name);
    if (cible.kind === 'groupe' && actuel !== undefined && actuel.id === cible.row.id) return;
    if (actuel !== undefined) {
      await groupsClient.update('project-groups', actuel.id, {
        projects: rowProjects(actuel).filter((n) => n !== name),
      });
    }
    if (cible.kind === 'groupe') {
      await groupsClient.update('project-groups', cible.row.id, {
        projects: [...rowProjects(cible.row).filter((n) => n !== name), name],
      });
    } else if (cible.kind === 'nouveau') {
      await groupsClient.create('project-groups', { name: cible.nom, projects: [name] });
    }
  } catch (e) {
    groupOpError.value = e instanceof Error ? e.message : String(e);
  }
  await loadGroups();
}

// Formulaire « Nouveau groupe… » du menu d'une carte.
const nouveauGroupePour = ref<string | null>(null);
const nouveauGroupeNom = ref('');

function ouvrirNouveauGroupe(name: string): void {
  nouveauGroupePour.value = name;
  nouveauGroupeNom.value = '';
}

async function validerNouveauGroupe(name: string): Promise<void> {
  const nom = nouveauGroupeNom.value.trim();
  nouveauGroupePour.value = null;
  if (nom === '') return;
  await organize(name, { kind: 'nouveau', nom });
}

// Menu d'un titre de groupe : « Renommer » et « Supprimer le groupe » (les projets
// restent — ils retournent sous « Sans groupe »).
const renommerPour = ref<number | null>(null);
const renommerNom = ref('');

function ouvrirRenommage(groupId: number, nom: string): void {
  renommerPour.value = groupId;
  renommerNom.value = nom;
}

async function validerRenommage(): Promise<void> {
  const id = renommerPour.value;
  const nom = renommerNom.value.trim();
  renommerPour.value = null;
  if (id === null || nom === '') return;
  groupOpError.value = null;
  try {
    await groupsClient.update('project-groups', id, { name: nom });
  } catch (e) {
    groupOpError.value = e instanceof Error ? e.message : String(e);
  }
  await loadGroups();
}

async function supprimerGroupe(groupId: number): Promise<void> {
  groupOpError.value = null;
  try {
    await groupsClient.remove('project-groups', groupId);
  } catch (e) {
    groupOpError.value = e instanceof Error ? e.message : String(e);
  }
  await loadGroups();
}

/** Clic sur une carte : navigue vers l'écran du projet (nom encodé dans l'URL) ;
 *  l'événement `open` reste émis pour l'hôte du widget. */
function openProject(name: string): void {
  emit('open', name);
  void router.push(`/p/${encodeURIComponent(name)}`);
}
</script>

<template>
  <div class="projects-widget" data-widget="projects">
    <div class="projects-widget__head">
      <button type="button" data-test="project-create" class="pw-btn pw-btn--create" @click="openCreate">
        Nouveau projet
      </button>
    </div>

    <LoadingSkeleton v-if="projects.status === 'loading'" />
    <ErrorCard v-else-if="projects.status === 'error'" :message="projects.message" />
    <div v-else-if="projects.status === 'ready'">
      <p v-if="cards.length === 0" data-test="projects-empty" class="pw-empty">Aucun projet.</p>
      <div v-else>
        <!-- Sections : un groupe par ligne (titre repliable, état mémorisé), puis
             « Sans groupe » ; sans regroupement possible, une section sans titre. -->
        <section
          v-for="section in sections"
          :key="section.key"
          :data-test="section.name !== null ? 'project-group' : undefined"
          class="pw-group"
          :data-group="section.name ?? ''"
        >
          <div v-if="section.name !== null" class="pw-group__head">
            <button
              type="button"
              class="pw-group__toggle"
              :aria-expanded="!isCollapsed(section.name)"
              :aria-label="`Groupe ${section.name}`"
              @click="toggleCollapsed(section.name)"
            >
              <!-- Chevron de pliage (tâche 0.2.0, ProjectsWidget.sdd « Pliage visible ») :
                   bas déplié, droite plié, masqué aux lecteurs d'écran (l'état est porté
                   par `aria-expanded`). Convention du widget santé (`hw-check__chevron`). -->
              <span
                data-test="group-chevron"
                class="pw-group__chevron"
                aria-hidden="true"
              >{{ isCollapsed(section.name) ? '▸' : '▾' }}</span>
              {{ section.name }}
              <span class="pw-group__count">({{ section.projects.length }})</span>
            </button>
            <details v-if="section.groupId !== null" class="pw-menu">
              <summary class="pw-menu__toggle" :aria-label="`Actions du groupe ${section.name}`">…</summary>
              <div class="pw-menu__panel">
                <button
                  type="button"
                  data-test="group-rename"
                  class="pw-btn pw-menu__item"
                  @click="ouvrirRenommage(section.groupId!, section.name!)"
                >
                  Renommer
                </button>
                <div v-if="renommerPour === section.groupId" class="pw-menu__newgroup">
                  <input
                    data-test="group-rename-input"
                    v-model="renommerNom"
                    type="text"
                    aria-label="Nouveau nom du groupe"
                  />
                  <button type="button" data-test="group-rename-submit" class="pw-btn" @click="validerRenommage">
                    OK
                  </button>
                </div>
                <button
                  type="button"
                  data-test="group-delete"
                  class="pw-btn pw-menu__item pw-btn--delete"
                  @click="supprimerGroupe(section.groupId!)"
                >
                  Supprimer le groupe
                </button>
              </div>
            </details>
          </div>
          <ul v-show="section.name === null || !isCollapsed(section.name)" class="pw-grid">
            <li v-for="p in section.projects" :key="p.metadata.name" data-test="project-card" class="pw-card">
              <div class="pw-card__head">
                <button
                  type="button"
                  class="pw-card__open"
                  @click="openProject(p.metadata.name)"
                >
                  {{ p.metadata.name }}
                </button>
                <details class="pw-menu">
                  <summary class="pw-menu__toggle" :aria-label="`Actions du projet ${p.metadata.name}`">…</summary>
                  <div class="pw-menu__panel">
                    <!-- « Ranger dans… » : groupes existants, « Nouveau groupe… », « Aucun »
                         (masqué si la ressource des groupes est en erreur). -->
                    <template v-if="groupsError === null">
                      <p class="pw-menu__label">Ranger dans…</p>
                      <button
                        v-for="row in sortedGroups"
                        :key="row.id"
                        type="button"
                        data-test="organize-into"
                        :data-group="row.name"
                        class="pw-btn pw-menu__item"
                        @click="organize(p.metadata.name, { kind: 'groupe', row })"
                      >
                        {{ row.name }}
                      </button>
                      <button
                        type="button"
                        data-test="organize-new"
                        class="pw-btn pw-menu__item"
                        @click="ouvrirNouveauGroupe(p.metadata.name)"
                      >
                        Nouveau groupe…
                      </button>
                      <div v-if="nouveauGroupePour === p.metadata.name" class="pw-menu__newgroup">
                        <input
                          data-test="new-group-name"
                          v-model="nouveauGroupeNom"
                          type="text"
                          aria-label="Nom du nouveau groupe"
                          placeholder="nom du groupe"
                        />
                        <button
                          type="button"
                          data-test="new-group-submit"
                          class="pw-btn"
                          @click="validerNouveauGroupe(p.metadata.name)"
                        >
                          Créer
                        </button>
                      </div>
                      <button
                        type="button"
                        data-test="organize-none"
                        class="pw-btn pw-menu__item"
                        @click="organize(p.metadata.name, { kind: 'aucun' })"
                      >
                        Aucun
                      </button>
                    </template>
                    <!-- « Changer l'URL du dépôt… » (tâche 0.2.0) : champ prérempli de
                         l'URL actuelle, « Enregistrer » envoie le PATCH puis recharge les
                         projets ; un refus est affiché dans la carte, la saisie est gardée. -->
                    <button
                      type="button"
                      data-test="project-repo-edit"
                      class="pw-btn pw-menu__item"
                      @click="ouvrirEditionRepo(p)"
                    >
                      Changer l'URL du dépôt…
                    </button>
                    <div v-if="repoEditPour === p.metadata.name" class="pw-menu__newgroup">
                      <input
                        data-test="repo-edit-input"
                        v-model="repoEditUrl"
                        type="text"
                        aria-label="URL du dépôt"
                      />
                      <button
                        type="button"
                        data-test="repo-edit-submit"
                        class="pw-btn"
                        @click="validerEditionRepo(p.metadata.name)"
                      >
                        Enregistrer
                      </button>
                    </div>
                    <button
                      type="button"
                      data-test="project-delete"
                      class="pw-btn pw-btn--delete"
                      @click="deleteProject(p.metadata.name)"
                    >
                      Supprimer
                    </button>
                  </div>
                </details>
              </div>
              <p v-if="p.spec?.repoUrl" class="pw-card__repo">{{ p.spec.repoUrl }}</p>
              <!-- Refus du changement d'URL : dans la carte, jamais la couleur seule. -->
              <p
                v-if="repoEditError !== null && repoEditPour === p.metadata.name"
                data-test="repo-edit-error"
                class="pw-error"
                role="alert"
              >
                {{ repoEditError }}
              </p>
              <p class="pw-card__state">
                <span class="pw-dot" :class="`pw-dot--${stateTone(p)}`" aria-hidden="true"></span>
                {{ cloneLabel(p) }}
                <span
                  v-if="lastFetch(p)"
                  data-test="project-fetch-age"
                  class="pw-fetch-age"
                  :title="lastFetch(p)?.full"
                >
                  {{ lastFetch(p)?.label }}
                </span>
              </p>
              <div v-if="isCloning(p)" class="pw-clone" role="progressbar" aria-label="Clonage en cours">
                <span class="pw-clone__bar"></span>
              </div>
              <div class="pw-pills">
                <span
                  v-for="pill in sandboxPills(p.metadata.name)"
                  :key="pill.label"
                  class="pw-pill"
                  :class="{ 'pw-pill--active': pill.active }"
                >
                  {{ pill.label }}
                </span>
              </div>
            </li>
          </ul>
        </section>
      </div>
    </div>

    <!-- Échec de suppression : dans le widget, jamais dans une boîte fermée. -->
    <p v-if="deleteError !== null" data-test="project-delete-error" class="pw-error" role="alert">
      {{ deleteError }}
    </p>
    <!-- Échec de la ressource des groupes : liste entière non groupée, avec le message.
         Échec d'une écriture : message dans le widget, la liste reste groupée. -->
    <p v-if="groupsError !== null" data-test="project-groups-error" class="pw-error" role="alert">
      {{ groupsError }}
    </p>
    <p v-else-if="groupOpError !== null" data-test="project-group-op-error" class="pw-error" role="alert">
      {{ groupOpError }}
    </p>

    <DialogShell v-model:open="modalOpen" title="Créer un projet">
      <Field label="Nom">
        <input
          class="pw-field"
          v-model="formName"
          type="text"
          placeholder="mon-projet"
          aria-label="Nom du projet"
        />
      </Field>
      <Field label="Repo URL">
        <input
          class="pw-field"
          v-model="formRepo"
          type="text"
          placeholder="https://github.com/org/repo"
          aria-label="URL du dépôt"
        />
      </Field>
      <Field label="Branche par défaut">
        <input
          class="pw-field"
          v-model="formBranch"
          type="text"
          placeholder="main"
          aria-label="Branche par défaut"
        />
      </Field>
      <div v-if="creationError" class="pw-error">{{ creationError }}</div>
      <template #actions>
        <button type="button" data-test="project-create-submit" class="pw-btn pw-btn--create" @click="createProject">
          Créer
        </button>
        <DialogClose class="pw-btn pw-btn--cancel">Annuler</DialogClose>
      </template>
    </DialogShell>
  </div>
</template>

<style scoped>
.projects-widget {
  min-width: 0;
  overflow-x: hidden;
}

.projects-widget__head {
  display: flex;
  justify-content: flex-end;
  margin-bottom: 12px;
}

.pw-btn {
  display: inline-flex;
  align-items: center;
  min-height: var(--ctl-h, 32px);
  padding: 0 12px;
  border-radius: 6px;
  border: 1px solid var(--border, #d1d9e0);
  background: var(--surface-2, #f6f8fa);
  color: var(--text, inherit);
  font: inherit;
  font-size: 13px;
  font-weight: 500;
  cursor: pointer;
}

.pw-btn--create {
  background: var(--accent, #4c6ef5);
  border-color: var(--accent, #4c6ef5);
  color: var(--bg, #ffffff);
}

.pw-btn--cancel {
  background: transparent;
}

.pw-btn:focus-visible,
.pw-card__open:focus-visible,
.pw-menu__toggle:focus-visible {
  outline: 2px solid var(--accent, #4c6ef5);
  outline-offset: 2px;
}

.pw-empty {
  color: var(--muted, #59636e);
  font-size: 13px;
}

/* Groupes (ProjectsWidget.sdd « Groupes ») : titre repliable au-dessus des cartes ;
   rien de largeur fixe — tout s'enroule à 360 px. */
.pw-group {
  min-width: 0;
  margin-bottom: 16px;
}

.pw-group__head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-bottom: 8px;
}

.pw-group__toggle {
  appearance: none;
  display: inline-flex;
  align-items: baseline;
  gap: 6px;
  min-width: 0;
  padding: 0;
  border: none;
  background: none;
  color: inherit;
  font: inherit;
  font-size: 14px;
  font-weight: 600;
  text-align: left;
  overflow-wrap: anywhere;
  cursor: pointer;
}

/* Le titre d'un groupe réagit au survol : on voit qu'il se clique
   (Must « Pliage visible (0.2.0) », ProjectsWidget.sdd). */
.pw-group__toggle:hover {
  color: var(--accent, #4c6ef5);
  text-decoration: underline;
}

/* Chevron de pliage (tâche 0.2.0) : masqué aux lecteurs d'écran (`aria-hidden`),
   la couleur muted ne porte pas l'état — `aria-expanded` du titre le porte. */
.pw-group__chevron {
  color: var(--muted, #59636e);
  font-size: 11px;
}

.pw-group__count {
  color: var(--muted, #59636e);
  font-size: 12px;
  font-weight: 400;
}

/* Cartes : grille auto-fill, 260 px au minimum — jamais plus large que le widget. */
.pw-grid {
  list-style: none;
  margin: 0;
  padding: 0;
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(min(260px, 100%), 1fr));
  gap: 16px;
}

.pw-card {
  position: relative;
  display: flex;
  flex-direction: column;
  gap: 8px;
  min-width: 0;
  padding: 14px 16px;
  background: var(--surface, #ffffff);
  border: 1px solid var(--border, #d1d9e0);
  border-radius: 12px;
}

.pw-card__head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 8px;
}

.pw-card__open {
  appearance: none;
  padding: 0;
  border: none;
  background: none;
  color: inherit;
  font: inherit;
  font-weight: 600;
  text-align: left;
  overflow-wrap: anywhere;
  cursor: pointer;
}

.pw-card__repo {
  margin: 0;
  font-family: var(--font-mono, monospace);
  font-size: 12px;
  color: var(--muted, #59636e);
  overflow-wrap: anywhere;
}

.pw-card__state {
  display: flex;
  align-items: center;
  gap: 6px;
  margin: 0;
  font-size: 12px;
  color: var(--muted, #59636e);
}

/* Âge du dernier fetch (tâche 0.2.0) : texte muted comme l'état, jamais la couleur
   seule — le libellé « à jour il y a … » porte l'information. */
.pw-fetch-age {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.pw-dot {
  display: inline-block;
  flex: none;
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--muted, #59636e);
}
.pw-dot--ok {
  background: var(--ok, #1a7f37);
}
.pw-dot--warn {
  background: var(--warn, #9a6700);
}

/* Menu de la carte : la suppression est repliée, jamais un bouton rouge permanent. */
.pw-menu {
  position: relative;
  z-index: 1;
}

.pw-menu__toggle {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: var(--ctl-h, 32px);
  height: var(--ctl-h, 32px);
  border-radius: 6px;
  color: var(--muted, #59636e);
  cursor: pointer;
  list-style: none;
  user-select: none;
}

.pw-menu__toggle::-webkit-details-marker {
  display: none;
}

.pw-menu__panel {
  position: absolute;
  right: 0;
  top: calc(var(--ctl-h, 32px) + 4px);
  z-index: 2;
  padding: 4px;
  background: var(--surface-2, #f6f8fa);
  border: 1px solid var(--border, #d1d9e0);
  border-radius: 8px;
}

/* Menu d'une carte : ancré sur la CARTE (pas sur le bouton « … ») et borné à sa largeur —
   plus large que la carte, il sortait du widget par la gauche et se faisait couper. */
.pw-card .pw-menu {
  position: static;
}

/* Menu ouvert au-dessus des « … » des cartes suivantes (même z-index sinon : le dernier gagne). */
.pw-card .pw-menu[open] {
  z-index: 3;
}

.pw-card .pw-menu__panel {
  top: calc(14px + var(--ctl-h, 32px) + 4px);
  right: 16px;
  max-width: calc(100% - 32px);
}

/* Entrées du menu « Ranger dans… » : jamais plus larges que le widget (360 px). */
.pw-menu__label {
  margin: 4px 8px 2px;
  color: var(--muted, #59636e);
  font-size: 11px;
}

.pw-menu__item {
  display: block;
  max-width: min(220px, 100%);
  min-height: var(--ctl-h, 32px);
  padding: 0 12px;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: inherit;
  text-align: left;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.pw-menu__newgroup {
  display: flex;
  gap: 4px;
  padding: 4px 8px;
}

.pw-menu__newgroup input {
  min-width: 0;
  flex: 1;
  min-height: var(--ctl-h, 32px);
  padding: 0 8px;
  border-radius: 6px;
  border: 1px solid var(--border, #d1d9e0);
  background: var(--surface, #ffffff);
  color: inherit;
  font: inherit;
}

.pw-btn--delete {
  display: block;
  min-height: var(--ctl-h, 32px);
  padding: 0 12px;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: var(--err, #cf222e);
  white-space: nowrap;
}

/* Clonage en cours : barre fine, indéterminée (aucune mesure de progression disponible). */
.pw-clone {
  position: relative;
  height: 2px;
  overflow: hidden;
  border-radius: 2px;
  background: var(--surface-2, #f6f8fa);
}

.pw-clone__bar {
  position: absolute;
  inset: 0 auto 0 0;
  width: 35%;
  background: var(--accent, #4c6ef5);
  animation: pw-clone-slide 1.4s ease-in-out infinite;
}

@keyframes pw-clone-slide {
  from {
    transform: translateX(-100%);
  }
  to {
    transform: translateX(300%);
  }
}

@media (prefers-reduced-motion: reduce) {
  .pw-clone__bar {
    animation: none;
    width: 100%;
    opacity: 0.5;
  }
}

.pw-pills {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: auto;
}

.pw-pill {
  display: inline-flex;
  align-items: center;
  padding: 2px 8px;
  border: 1px solid var(--border, #d1d9e0);
  border-radius: 999px;
  background: var(--surface-2, #f6f8fa);
  color: var(--muted, #59636e);
  font-size: 11px;
  white-space: nowrap;
}

.pw-pill--active {
  border-color: transparent;
  background: var(--accent-bg, #ddf4ff);
  color: var(--accent-text, #0969da);
}

.pw-field {
  width: 100%;
  min-height: var(--ctl-h, 32px);
  padding: 0 10px;
  border-radius: 6px;
  border: 1px solid var(--border, #d1d9e0);
  background: var(--surface, #ffffff);
  color: inherit;
  font: inherit;
}

.pw-error {
  color: var(--err, #cf222e);
  font-size: 13px;
  overflow-wrap: anywhere;
}
</style>