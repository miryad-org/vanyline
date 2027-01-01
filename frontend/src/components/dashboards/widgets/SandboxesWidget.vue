<script setup lang="ts">
// SandboxesWidget.sdd — widget `sandboxes` : les sandboxes du projet de l'écran (ou, sur
// l'accueil, celles de TOUS les projets, chacune avec le nom de son projet et sans
// création), phase EN DIRECT par le flux d'états (`useDashboardData`), création avec la
// case « VS Code » (décochée à chaque ouverture), suspension/reprise, ouverture de l'IDE
// et de la vue d'ensemble. Le nom de CR (`cr_name`, `metadata.name`) est celui des liens
// et de la résolution. Reprend la section sandboxes de l'ancien écran de projet.
// Les phases viennent du flux d'états, jamais d'un calcul client ; aucune valeur de
// `config` n'est interprétée. Le défilement est interne au widget (`layout.sdd`).
// En-tête du bloc par `WidgetHeader` (« Sandboxes », bouton « + » « Nouvelle sandbox »
// sur l'écran d'un projet) ; carte compacte (branche et phase sur une même ligne,
// pastilles de toolchain sans « auto » — détectée colorée par les jetons de theme.css,
// manuelle titrée —, « Suspendre » replié dans le menu « … ») ; sur une carte suspendue,
// « Reprendre » est le bouton visible à la place de « IDE » et « VS Code ».

import { computed, ref } from 'vue';
import { RouterLink, useRouter } from 'vue-router';
import { DialogClose } from 'reka-ui';
import { ApiError, createApiClient } from '../../../api/client';
import { openInVsCode } from '../../../api/vscode';
import { useDashboardData, type SandboxView } from '../useDashboardData';
import { LG_MIN_WIDTH, useViewportWidth } from '../viewport';
import DialogShell from '../../common/DialogShell.vue';
import ErrorCard from '../../common/ErrorCard.vue';
import Field from '../../common/Field.vue';
import LoadingSkeleton from '../../common/LoadingSkeleton.vue';
import WidgetHeader from '../../common/WidgetHeader.vue';

/** Forme réelle d'une sandbox (au-delà de `SandboxView` : branch, toolchains,
 *  suspension et VS Code vivent dans la spec, lus tels quels depuis l'API). La phase
 *  en direct (`SandboxView.phase`) vient du flux d'états. */
interface SandboxCard extends SandboxView {
  spec: {
    project: string;
    branch?: string;
    toolchains?: { name: string; image?: string }[];
    suspended?: boolean;
    /** Active VS Code dans la sandbox (dashboards.sdd, /dsd/sandbox/vscode.md FR-11). */
    vscode?: boolean;
  };
  status?: {
    phase?: string | null;
    /** Toolchains effectives de la sandbox ; `derived` = déduite des langages du projet. */
    toolchains?: { name: string; image?: string; derived: boolean }[];
    /** Conditions K8s de la sandbox ; `RestartPending` porte le redémarrage requis
     *  (SandboxesWidget.sdd, Must « À redémarrer »). */
    conditions?: { type?: string | null; status?: string | null; message?: string | null }[] | null;
  } | null;
}

const props = defineProps<{
  config?: unknown;
  /** Projet de l'écran (facultatif : sur l'accueil, toutes les sandboxes). */
  project?: string;
  /** Nom K8s de la sandbox sur un écran de sandbox (le widget liste le projet). */
  sandbox?: string;
}>();

const data = useDashboardData();
const router = useRouter();
const client = createApiClient();

/** Sandboxes (du projet, ou toutes), phases en direct via le flux d'états. */
const sandboxes = computed<SandboxCard[]>(() => {
  const s = data.sandboxes(props.project).value;
  return s.status === 'ready' ? (s.value as SandboxCard[]) : [];
});
const sandboxesState = computed(() => data.sandboxes(props.project).value.status);
/** Message d'erreur de la liste (état porté par le store, jamais une erreur brute). */
const sandboxesError = computed(() => {
  const s = data.sandboxes(props.project).value;
  return s.status === 'error' ? s.message : null;
});

/** État de clonage du projet (relu sur chaque événement `project` du flux). */
const projectState = computed(() =>
  props.project === undefined ? null : data.project(props.project).value,
);
const projectReady = computed(() => projectState.value?.status === 'ready' && projectState.value.value.status?.cloned === true);

const width = useViewportWidth();
/** L'IDE et VS Code exigent `lg` (1024 px) ; la vue d'ensemble reste disponible. */
const wideEnough = computed(() => width.value >= LG_MIN_WIDTH);

const actionError = ref<string | null>(null);

function isRunning(s: SandboxCard): boolean {
  return s.phase === 'Running';
}

/** Ton de la pastille de phase : le libellé texte est toujours présent. */
function phaseTone(s: SandboxCard): 'ok' | 'warn' | 'err' | 'muted' {
  const phase = s.phase;
  if (!phase) return 'muted';
  if (phase === 'Running') return 'ok';
  if (phase === 'Suspended') return 'muted';
  if (/fail|error/i.test(phase)) return 'err';
  return 'warn';
}

function projectOf(s: SandboxCard): string {
  return s.spec.project;
}

/** Toolchains effectives : `status.toolchains` quand présent (chaque entrée portant son
 *  drapeau `derived`), sinon repli sur `spec.toolchains`. (SandboxesWidget.sdd,
 *  alpha.21.) */
function toolchainsOf(s: SandboxCard): { name: string; derived?: boolean }[] {
  return s.status?.toolchains ?? s.spec.toolchains ?? [];
}

/** Condition `RestartPending` à `True` de la sandbox (`status.conditions`) : le
 *  redémarrage requis est signalé par le controller sans changer la phase
 *  (SandboxesWidget.sdd, Must « À redémarrer »). */
function restartCondition(
  s: SandboxCard,
): { type?: string | null; status?: string | null; message?: string | null } | undefined {
  return s.status?.conditions?.find((c) => c.type === 'RestartPending' && c.status === 'True');
}

/** Infobulle du repère « à redémarrer » : elle reprend le message de la condition
 *  et dit « suspendre puis reprendre » (SandboxesWidget.sdd, Must « À redémarrer »). */
function restartTitle(s: SandboxCard): string {
  const message = restartCondition(s)?.message;
  return message ? `${message} — suspendre puis reprendre` : 'suspendre puis reprendre';
}

/** IDE : seulement si la sandbox tourne ET que la fenêtre est assez large. */
function openIde(s: SandboxCard): void {
  if (!isRunning(s) || !wideEnough.value) return;
  void router.push(
    `/p/${encodeURIComponent(projectOf(s))}/s/${encodeURIComponent(s.metadata.name)}`,
  );
}

/** Clic sur la carte : l'IDE si elle est accessible (Running et ≥ 1024 px), sinon la
 *  vue d'ensemble responsive (SandboxesWidget.sdd, « clic sur une carte sous 1024 px ») ;
 *  une sandbox qui ne tourne pas ne navigue pas. */
function openCard(s: SandboxCard): void {
  if (!isRunning(s)) return;
  if (wideEnough.value) {
    openIde(s);
    return;
  }
  openOverview(s);
}

/** Vue d'ensemble responsive : toujours disponible. */
function openOverview(s: SandboxCard): void {
  void router.push(
    `/p/${encodeURIComponent(projectOf(s))}/s/${encodeURIComponent(s.metadata.name)}/overview`,
  );
}

/** Titre du bouton IDE : pourquoi il est désactivé, sinon rien. */
function ideTitle(s: SandboxCard): string | undefined {
  if (!isRunning(s)) return "La sandbox n'est pas encore prête";
  if (!wideEnough.value) return "L'IDE demande une fenêtre d'au moins 1024 px";
  return undefined;
}

/** Titre du bouton VS Code : même règle que le bouton IDE (dashboards.sdd). */
function vscodeTitle(s: SandboxCard): string | undefined {
  if (!isRunning(s)) return "La sandbox n'est pas encore prête";
  if (!wideEnough.value) return "VS Code demande une fenêtre d'au moins 1024 px";
  return undefined;
}

/** VS Code : ouvre un nouvel onglet sur la sandbox (api/vscode.sdd) ; un échec
 *  s'affiche dans le message d'erreur d'action du widget. */
async function openVsCode(s: SandboxCard): Promise<void> {
  actionError.value = null;
  try {
    await openInVsCode(s.metadata.name);
  } catch (err) {
    // `message` seul : celui d'un onglet bloqué est écrit pour l'utilisateur.
    actionError.value = err instanceof Error ? err.message : String(err);
  }
}

async function toggleSuspend(s: SandboxCard): Promise<void> {
  actionError.value = null;
  try {
    await client.post(`/api/sandboxes/${encodeURIComponent(s.metadata.name)}/suspend`, {
      suspended: !s.spec.suspended,
    });
    await data.refresh('sandboxes');
  } catch (err) {
    actionError.value = err instanceof ApiError ? err.message : String(err);
  }
}

// --- Suppression (menu de la carte, avec confirmation qui nomme la sandbox) ---------

const deleteOpen = ref(false);
const deleteTarget = ref<SandboxCard | null>(null);

/** Le menu de la carte ouvre une confirmation qui nomme la sandbox ; annuler n'envoie
 *  aucune requête. */
function askDelete(s: SandboxCard): void {
  actionError.value = null;
  deleteTarget.value = s;
  deleteOpen.value = true;
}

function closeDelete(): void {
  deleteOpen.value = false;
  deleteTarget.value = null;
}

/** Suppression confirmée : `DELETE` de la sandbox nommée, puis la liste est relue. */
async function confirmDelete(): Promise<void> {
  const target = deleteTarget.value;
  if (target === null) return;
  actionError.value = null;
  try {
    await client.delete(`/api/sandboxes/${encodeURIComponent(target.metadata.name)}`);
    closeDelete();
    await data.refresh('sandboxes');
  } catch (err) {
    actionError.value = err instanceof ApiError ? err.message : String(err);
  }
}

// --- Création (écran de projet seulement) ---------------------------------------

const modalOpen = ref(false);
const formName = ref('');
const formBranch = ref('');
/** Case « VS Code » du formulaire — décochée à chaque ouverture (dashboards.sdd). */
const formVscode = ref(false);
const creationError = ref<string | null>(null);

function openCreate(): void {
  if (!projectReady.value) return;
  formName.value = '';
  formBranch.value = '';
  formVscode.value = false;
  creationError.value = null;
  modalOpen.value = true;
}

async function createSandbox(): Promise<void> {
  if (!projectReady.value || props.project === undefined) return;
  creationError.value = null;
  const body: Record<string, unknown> = {
    name: formName.value.trim(),
    project: props.project,
    branch: formBranch.value.trim() || 'main',
  };
  // Cochée : le corps porte `vscode: true` ; sinon le champ est absent.
  if (formVscode.value) body.vscode = true;
  try {
    await client.post('/api/sandboxes', body);
    modalOpen.value = false;
    await data.refresh('sandboxes');
  } catch (e) {
    creationError.value = e instanceof ApiError ? e.message : String(e);
  }
}
</script>

<template>
  <div class="sandboxes-widget" data-widget="sandboxes">
    <!-- En-tête du bloc (SandboxesWidget.sdd) : « Sandboxes » ; sur l'écran d'un projet,
         le bouton « + » nommé « Nouvelle sandbox », désactivé tant que le clone n'est
         pas terminé. Sur l'accueil, pas de création. -->
    <WidgetHeader
      title="Sandboxes"
      :add-label="project !== undefined ? 'Nouvelle sandbox' : undefined"
      :disabled="!projectReady"
      disabled-reason="Le clone initial du projet n'est pas encore terminé"
      @add="openCreate"
    />
    <p v-if="project !== undefined && !projectReady" data-test="clone-hint" class="sw-clone-hint">
      Clone du projet en cours — la création de sandbox sera disponible une fois terminé.
    </p>

    <LoadingSkeleton v-if="sandboxesState === 'loading'" />
    <ErrorCard v-else-if="sandboxesError !== null" :message="sandboxesError" />
    <div v-else-if="sandboxesState === 'ready'">
      <p v-if="actionError" data-test="action-error" class="sw-error">{{ actionError }}</p>
      <!-- Le vide tient en UNE ligne discrète, sans grand cadre. -->
      <p v-if="sandboxes.length === 0" data-test="sandboxes-empty" class="sw-empty">
        Aucune sandbox.
      </p>
      <ul v-else class="sw-grid">
        <li v-for="s in sandboxes" :key="s.metadata.name">
          <article
            data-test="sandbox-card"
            class="sw-card"
            :class="{ 'sw-card--clickable': isRunning(s) }"
            @click="openCard(s)"
          >
            <div class="sw-card__head">
              <span class="sw-card__name">
                {{ s.metadata.name }}
                <!-- Repère « à redémarrer » (condition `RestartPending` `True`) :
                     l'infobulle reprend le message de la condition et dit
                     « suspendre puis reprendre » (SandboxesWidget.sdd). -->
                <span
                  v-if="restartCondition(s)"
                  data-test="restart-marker"
                  class="sw-restart"
                  :title="restartTitle(s)"
                >
                  à redémarrer
                </span>
              </span>
              <span class="sw-card__head-actions">
                <RouterLink
                  v-if="project === undefined"
                  data-test="project-link"
                  class="sw-card__project"
                  :to="`/p/${encodeURIComponent(s.spec.project)}`"
                  @click.stop
                >
                  {{ s.spec.project }}
                </RouterLink>
                <details class="sw-menu" @click.stop>
                  <summary class="sw-menu__toggle" :aria-label="`Actions de la sandbox ${s.metadata.name}`">…</summary>
                  <div class="sw-menu__panel">
                    <!-- « Suspendre » est replié dans le menu « … » (carte compacte) ;
                         sur une carte suspendue, « Reprendre » est un bouton visible. -->
                    <button
                      v-if="!s.spec.suspended"
                      type="button"
                      data-test="suspend-toggle"
                      class="sw-btn sw-btn--menu-item"
                      @click.stop="toggleSuspend(s)"
                    >
                      Suspendre
                    </button>
                    <button
                      type="button"
                      data-test="sandbox-delete"
                      class="sw-btn sw-btn--delete"
                      @click.stop="askDelete(s)"
                    >
                      Supprimer
                    </button>
                  </div>
                </details>
              </span>
            </div>
            <!-- Carte compacte : branche et phase sur une MÊME ligne. -->
            <p class="sw-card__meta">
              <span class="sw-card__branch">{{ s.spec.branch ?? '—' }}</span>
              <span class="sw-card__phase">
                <span class="sw-dot" :class="`sw-dot--${phaseTone(s)}`" aria-hidden="true"></span>
                {{ s.phase ?? '—' }}
              </span>
            </p>
            <div class="sw-pills">
              <!-- Plus de suffixe « auto » : une toolchain détectée porte une couleur de
                   pastille distincte (jetons de theme.css) et le titre « détectée
                   automatiquement », une toolchain manuelle « ajoutée à la main ». -->
              <span
                v-for="t in toolchainsOf(s)"
                :key="t.name"
                class="sw-pill"
                :class="{ 'sw-pill--detected': t.derived === true }"
                :title="t.derived === true ? 'détectée automatiquement' : 'ajoutée à la main'"
              >
                {{ t.name }}
              </span>
              <span v-if="toolchainsOf(s).length === 0" class="sw-pill sw-pill--muted">
                aucune toolchain
              </span>
            </div>
            <div class="sw-card__actions">
              <!-- Sandbox suspendue : « Reprendre » est le bouton visible à la place de
                   « IDE » et « VS Code ». Sinon, ouvertures puis vue d'ensemble. -->
              <button
                v-if="s.spec.suspended"
                type="button"
                data-test="suspend-toggle"
                class="sw-btn sw-btn--suspended"
                @click.stop="toggleSuspend(s)"
              >
                Reprendre
              </button>
              <template v-else>
                <button
                  type="button"
                  data-test="open-ide"
                  class="sw-btn sw-btn--open"
                  :disabled="!isRunning(s) || !wideEnough"
                  :title="ideTitle(s)"
                  @click.stop="openIde(s)"
                >
                  IDE
                </button>
                <button
                  v-if="s.spec.vscode"
                  type="button"
                  data-test="open-vscode"
                  class="sw-btn"
                  aria-label="Ouvrir dans VS Code"
                  :disabled="!isRunning(s) || !wideEnough"
                  :title="vscodeTitle(s)"
                  @click.stop="openVsCode(s)"
                >
                  VS Code
                </button>
              </template>
              <button
                type="button"
                data-test="open-overview"
                class="sw-btn"
                @click.stop="openOverview(s)"
              >
                Vue d'ensemble
              </button>
            </div>
          </article>
        </li>
      </ul>
    </div>

    <DialogShell v-model:open="modalOpen" title="Créer une sandbox">
      <Field label="Nom">
        <input
          class="sw-field"
          v-model="formName"
          type="text"
          placeholder="ma-sandbox"
          aria-label="Nom de la sandbox"
        />
      </Field>
      <Field label="Branche">
        <input
          class="sw-field"
          v-model="formBranch"
          type="text"
          placeholder="main"
          aria-label="Branche"
        />
      </Field>
      <Field label="VS Code">
        <input v-model="formVscode" data-test="create-vscode" class="sw-check" type="checkbox" />
      </Field>
      <div v-if="creationError" class="sw-error">{{ creationError }}</div>
      <template #actions>
        <button type="button" data-test="sandbox-create-submit" class="sw-btn sw-btn--create" @click="createSandbox">
          Créer
        </button>
        <DialogClose class="sw-btn sw-btn--cancel">Annuler</DialogClose>
      </template>
    </DialogShell>

    <DialogShell v-model:open="deleteOpen" :title="`Supprimer la sandbox « ${deleteTarget?.metadata.name ?? ''} » ?`">
      <p class="sw-delete-text">
        La sandbox et son espace de travail seront supprimés. Cette action est irréversible.
      </p>
      <div v-if="actionError" class="sw-error">{{ actionError }}</div>
      <template #actions>
        <button type="button" data-test="delete-confirm" class="sw-btn sw-btn--delete" @click="confirmDelete">
          Supprimer
        </button>
        <button type="button" data-test="delete-cancel" class="sw-btn sw-btn--cancel" @click="closeDelete">
          Annuler
        </button>
      </template>
    </DialogShell>
  </div>
</template>

<style scoped>
.sandboxes-widget {
  min-width: 0;
  overflow-x: hidden;
}

.sw-clone-hint {
  color: var(--muted, #59636e);
  font-size: 13px;
  margin: 0 0 12px;
}

/* État vide : UNE ligne discrète, sans grand cadre. */
.sw-empty {
  margin: 0;
  color: var(--muted, #59636e);
  font-size: 13px;
}

.sw-btn {
  display: inline-flex;
  align-items: center;
  min-height: var(--ctl-h, 32px);
  padding: 0 10px;
  border-radius: 6px;
  border: 1px solid var(--border, #d1d9e0);
  background: var(--surface-2, #f6f8fa);
  color: var(--text, inherit);
  font: inherit;
  font-size: 13px;
  cursor: pointer;
}

.sw-btn--create {
  background: var(--accent, #4c6ef5);
  border-color: var(--accent, #4c6ef5);
  color: var(--bg, #ffffff);
}

.sw-btn--create:disabled {
  background: var(--surface-2, #f6f8fa);
  border-color: var(--border, #d1d9e0);
  color: var(--muted, #59636e);
  cursor: not-allowed;
}

.sw-btn--open {
  background: var(--accent, #4c6ef5);
  border-color: var(--accent, #4c6ef5);
  color: var(--bg, #ffffff);
}

.sw-btn--open:disabled {
  background: var(--surface-2, #f6f8fa);
  border-color: var(--border, #d1d9e0);
  color: var(--muted, #59636e);
  cursor: not-allowed;
}

.sw-btn--suspended {
  color: var(--ok, #1a7f37);
}

.sw-btn:focus-visible {
  outline: 2px solid var(--accent, #4c6ef5);
  outline-offset: 2px;
}

/* Carte cliquable seulement quand la sandbox tourne (sinon le clic est sans effet). */
.sw-card--clickable {
  cursor: pointer;
}

/* Menu de la carte : « Suspendre » et la suppression y sont repliés, jamais un bouton
   rouge permanent. */
.sw-menu {
  position: relative;
  z-index: 1;
}

.sw-menu__toggle {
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

.sw-menu__toggle::-webkit-details-marker {
  display: none;
}

.sw-menu__panel {
  position: absolute;
  right: 0;
  top: calc(var(--ctl-h, 32px) + 4px);
  z-index: 2;
  padding: 4px;
  background: var(--surface-2, #f6f8fa);
  border: 1px solid var(--border, #d1d9e0);
  border-radius: 8px;
}

.sw-btn--delete {
  display: block;
  min-height: var(--ctl-h, 32px);
  padding: 0 12px;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: var(--err, #cf222e);
  white-space: nowrap;
}

/* Entrée du menu « … » de la carte (« Suspendre »). */
.sw-btn--menu-item {
  display: block;
  width: 100%;
  min-height: var(--ctl-h, 32px);
  padding: 0 12px;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: var(--text, inherit);
  white-space: nowrap;
  text-align: left;
}

.sw-btn--cancel {
  background: transparent;
}

.sw-card__head-actions {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.sw-delete-text {
  margin: 0;
  font-size: 13px;
  overflow-wrap: anywhere;
}

/* Cartes : grille auto-fill, jamais plus large que le widget (360 px compris). */
.sw-grid {
  list-style: none;
  margin: 0;
  padding: 0;
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(min(260px, 100%), 1fr));
  gap: 16px;
}

.sw-card {
  display: flex;
  flex-direction: column;
  gap: 8px;
  height: 100%;
  min-width: 0;
  padding: 14px 16px;
  background: var(--surface, #ffffff);
  border: 1px solid var(--border, #d1d9e0);
  border-radius: 12px;
}

.sw-card__head {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  justify-content: space-between;
  gap: 8px;
}

.sw-card__name {
  font-weight: 600;
  overflow-wrap: anywhere;
}

/* Repère « à redémarrer » : pastille discrète ; l'infobulle (title) reprend le
   message de la condition `RestartPending` et dit « suspendre puis reprendre ». */
.sw-restart {
  display: inline-flex;
  align-items: center;
  margin-left: 6px;
  padding: 1px 8px;
  border: 1px solid var(--warn, #9a6700);
  border-radius: 999px;
  color: var(--warn, #9a6700);
  font-size: 11px;
  font-weight: 400;
  white-space: nowrap;
  cursor: help;
}

.sw-card__project {
  font-size: 12px;
  color: var(--accent-text, #0969da);
  overflow-wrap: anywhere;
}

/* Carte compacte : branche et phase sur une même ligne. */
.sw-card__meta {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 4px 10px;
  margin: 0;
  font-size: 12px;
  color: var(--muted, #59636e);
}

.sw-card__branch {
  font-family: var(--font-mono, monospace);
  overflow-wrap: anywhere;
}

.sw-card__phase {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.sw-dot {
  display: inline-block;
  flex: none;
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--muted, #59636e);
}
.sw-dot--ok {
  background: var(--ok, #1a7f37);
}
.sw-dot--warn {
  background: var(--warn, #9a6700);
}
.sw-dot--err {
  background: var(--err, #cf222e);
}

.sw-pills {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.sw-pill {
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

.sw-pill--muted {
  font-style: italic;
}

/* Toolchain détectée : couleur de pastille distincte, exclusivement par les jetons
   de theme.css (aucune couleur en dur). */
.sw-pill--detected {
  background: var(--accent-bg, #1f2547);
  border-color: var(--accent-bg, #1f2547);
  color: var(--accent-text, #c4ccff);
}

.sw-card__actions {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: auto;
}

.sw-field {
  width: 100%;
  min-height: var(--ctl-h, 32px);
  padding: 0 10px;
  border-radius: 6px;
  border: 1px solid var(--border, #d1d9e0);
  background: var(--surface, #ffffff);
  color: inherit;
  font: inherit;
}

.sw-check {
  justify-self: start;
}

.sw-error {
  color: var(--err, #cf222e);
  font-size: 13px;
  overflow-wrap: anywhere;
}
</style>