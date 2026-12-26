<script setup lang="ts">
// ScreenContextBar.sdd — contexte des écrans `project` et `sandbox` dans la barre unique
// du haut (2026-12-19, `../shell/shell.sdd` « Barre de contexte ») : plus de bandeau ni
// de `h1` — le nom est le dernier segment du fil d'Ariane. Les pastilles d'état, les
// méta (dépôt/branche, texte muted tronqué avec la valeur complète en `title`) et les
// boutons sont posés dans l'emplacement `#ctx-actions` par `ContextActions`, sur une
// seule ligne sur ordinateur ; les messages d'erreur restent sous la barre, dans
// l'écran. Les données passent par `useDashboardData()` (projet) et le client d'API
// (sandbox, forme complète) ; la phase vient du flux d'états, jamais d'un calcul
// client ; la sandbox n'est jamais appelée directement. Les noms sont encodés dans les
// URL (routes nommées : vue-router encode les paramètres). Utilisable à 360 px, sans
// défilement horizontal (la ligne s'enroule sous 768 px).

import { computed, ref } from 'vue';
import { RouterLink } from 'vue-router';
import { createApiClient } from '../../api/client';
import { openInVsCode } from '../../api/vscode';
import { useSandboxState } from '../../composables/useSandboxState';
import ContextActions from '../shell/ContextActions.vue';
import { useDashboardData } from './useDashboardData';
import { fetchAge, type FetchAge } from './fetchAge';
import { LG_MIN_WIDTH, useViewportWidth } from './viewport';
import ErrorCard from '../common/ErrorCard.vue';

const props = defineProps<{
  /** Écran porteur du bandeau : projet ou sandbox. */
  scope: 'project' | 'sandbox';
  /** Nom du projet de l'écran. */
  projectName: string;
  /** Nom K8s de la CR de la sandbox (écran sandbox). */
  sandboxName?: string;
}>();

/** Forme réelle d'une sandbox (branches, suspension et VS Code vivent dans la spec, lus
 *  tels quels depuis l'API — comme l'ancienne vue de sandbox). */
interface Sandbox {
  metadata: { name: string };
  spec: { project: string; branch: string; suspended?: boolean; vscode?: boolean };
  status?: { phase?: string | null };
}

const client = createApiClient();
const data = useDashboardData();
const { phases } = useSandboxState();

const segment = (s: string): string => encodeURIComponent(s);

// --- Écran projet : nom, dépôt, branche par défaut, état de clonage -----------------

const projectState = computed(() =>
  props.scope === 'project' ? data.project(props.projectName).value : null,
);
const project = computed(() =>
  projectState.value !== null && projectState.value.status === 'ready'
    ? projectState.value.value
    : null,
);
const projectError = computed(() =>
  projectState.value !== null && projectState.value.status === 'error'
    ? projectState.value.message
    : null,
);

/** État de clonage : libellé texte (jamais la couleur seule). */
const cloneLabel = computed<string>(() => {
  const cloned = project.value?.status?.cloned;
  if (cloned === true) return 'Cloné';
  if (cloned === false) return 'Clonage en cours';
  return '—';
});

/** Âge du dernier fetch affiché à côté de « Cloné » (tâche 0.2.0, ScreenContextBar.sdd) ;
 *  `null` sans `status.lastFetch` — alors rien de plus. */
const lastFetchAge = computed<FetchAge | null>(() => fetchAge(project.value?.status?.lastFetch));

/** Valeur complète du texte dépôt/branche : affichage tronqué, `title` complet. */
const projectMetaTitle = computed<string | undefined>(() => {
  const spec = project.value?.spec;
  if (spec?.repoUrl === undefined) return undefined;
  return spec.defaultBranch === undefined || spec.defaultBranch === ''
    ? spec.repoUrl
    : `${spec.repoUrl} · ${spec.defaultBranch}`;
});

// --- Écran sandbox : phase en direct, suspension, VS Code, IDE ----------------------

const sandbox = ref<Sandbox | null>(null);
const sandboxError = ref<string | null>(null);
const suspendError = ref<string | null>(null);
const vscodeError = ref<string | null>(null);
/** Le menu « … » de la barre (Scenario « barre de contexte en icônes ») : « Suspendre »
 *  et « Reprendre » s'y trouvent, plus de bouton direct dans la barre. */
const moreOpen = ref(false);

/** Phase K8s : le flux d'états prime sur la valeur lue au chargement (jamais un calcul
 *  client). */
const phase = computed<string | null>(() => {
  if (props.sandboxName === undefined) return null;
  return phases.value.get(props.sandboxName) ?? sandbox.value?.status?.phase ?? null;
});
const isRunning = computed(() => phase.value === 'Running');

/** Valeur complète du texte projet/branche de la sandbox (affichage tronqué, `title` complet). */
const sandboxMetaTitle = computed(
  () => `Projet ${props.projectName} · branche ${sandbox.value?.spec.branch ?? '—'}`,
);

const width = useViewportWidth();
const wideEnough = computed(() => width.value >= LG_MIN_WIDTH);

async function loadSandbox(): Promise<void> {
  if (props.sandboxName === undefined) return;
  try {
    sandbox.value = await client.get<Sandbox>(
      `/api/sandboxes/${segment(props.sandboxName)}`,
    );
    sandboxError.value = null;
  } catch (err) {
    sandboxError.value = err instanceof Error ? err.message : String(err);
  }
}

if (props.scope === 'sandbox') void loadSandbox();

async function toggleSuspend(): Promise<void> {
  if (props.sandboxName === undefined || sandbox.value === null) return;
  suspendError.value = null;
  try {
    await client.post<unknown>(`/api/sandboxes/${segment(props.sandboxName)}/suspend`, {
      suspended: !sandbox.value.spec.suspended,
    });
    await loadSandbox();
  } catch (err) {
    suspendError.value = err instanceof Error ? err.message : String(err);
  }
}

/** L'élément du menu « … » referme le menu puis bascule la suspension. */
async function onSuspend(): Promise<void> {
  moreOpen.value = false;
  await toggleSuspend();
}

/** Titre du bouton VS Code : pourquoi il est désactivé, sinon rien. */
const vscodeTitle = computed(() => {
  if (!isRunning.value) return "VS Code nécessite une sandbox en cours d'exécution";
  if (!wideEnough.value) return "VS Code nécessite une fenêtre d'au moins 1024 px de large";
  return undefined;
});

/** Ouvre VS Code dans un nouvel onglet (api/vscode.sdd) : ouvrir cet onglet est une
 *  navigation, pas un appel à la sandbox. Un échec s'affiche dans le bandeau. */
async function openVsCode(): Promise<void> {
  if (props.sandboxName === undefined) return;
  vscodeError.value = null;
  try {
    await openInVsCode(props.sandboxName);
  } catch (err) {
    // `message` seul : celui d'un onglet bloqué est écrit pour l'utilisateur.
    vscodeError.value = err instanceof Error ? err.message : String(err);
  }
}
</script>

<template>
  <!-- Une seule barre (shell.sdd « Barre de contexte ») : ni bandeau ni h1 — pastilles,
       méta et commandes sont posées dans l'emplacement `#ctx-actions` par
       `ContextActions`, sur une seule ligne sur ordinateur. « Barre de contexte en
       icônes » (2026-12-24) : aucun bouton ni lien « Retour » (la navigation le permet),
       les commandes sont des icônes nommées (`aria-label` + `title`), « Suspendre » /
       « Reprendre » vit dans le menu « … ». Les messages d'erreur restent sous la
       barre, dans la région de contenu de l'écran. -->
  <ContextActions>
    <div class="scb-row">
      <!-- Écran projet : état de clonage, dépôt et branche par défaut. -->
      <template v-if="scope === 'project'">
        <span data-test="project-state" class="scb-state">
          <span
            class="scb-dot"
            :class="project?.status?.cloned === true ? 'scb-dot--ok' : 'scb-dot--warn'"
            aria-hidden="true"
          ></span>
          {{ cloneLabel }}
          <span
            v-if="lastFetchAge"
            data-test="project-fetch-age"
            class="scb-fetch-age"
            :title="lastFetchAge.full"
          >
            {{ lastFetchAge.label }}
          </span>
        </span>
        <span
          v-if="project?.spec?.repoUrl"
          data-test="project-meta"
          class="scb-meta"
          :title="projectMetaTitle"
        >
          <span data-test="project-repo">{{ project.spec.repoUrl }}</span>
          <span v-if="project.spec.defaultBranch" data-test="project-default-branch">
            · {{ project.spec.defaultBranch }}
          </span>
        </span>
      </template>

      <!-- Écran sandbox : état, puis « Projet <nom> · branche <b> » — le nom du projet
           est un lien vers le projet (remplace le « Retour au projet »). -->
      <template v-else>
        <span
          data-test="phase"
          class="scb-phase"
          :class="`scb-phase--${phase === 'Running' ? 'ok' : 'muted'}`"
        >
          {{ phase ?? '—' }}
        </span>
        <span data-test="sandbox-meta" class="scb-meta" :title="sandboxMetaTitle">
          Projet
          <RouterLink data-test="project" :to="{ name: 'project', params: { projectName } }">
            {{ projectName }}
          </RouterLink>
          · branche <span data-test="branch">{{ sandbox?.spec.branch ?? '—' }}</span>
        </span>

        <!-- Menu « … » : « Suspendre » / « Reprendre ». -->
        <div class="scb-more">
          <button
            type="button"
            data-test="more-menu"
            class="scb-icon-btn"
            aria-haspopup="menu"
            :aria-expanded="moreOpen ? 'true' : 'false'"
            aria-label="Plus d'actions"
            title="Plus d'actions"
            @click="moreOpen = !moreOpen"
          >
            …
          </button>
          <div v-if="moreOpen" class="scb-menu" role="menu">
            <button
              type="button"
              role="menuitem"
              data-test="suspend"
              class="scb-menu__item"
              :disabled="sandbox === null"
              @click="onSuspend"
            >
              {{ sandbox?.spec.suspended ? 'Reprendre' : 'Suspendre' }}
            </button>
          </div>
        </div>

        <!-- « Ouvrir dans VS Code » : bouton à icône ; la raison d'une désactivation
             remplace le `title`. -->
        <button
          v-if="sandbox?.spec.vscode"
          type="button"
          class="scb-icon-btn"
          data-test="vscode-open"
          aria-label="Ouvrir dans VS Code"
          :title="vscodeTitle ?? 'Ouvrir dans VS Code'"
          :disabled="!isRunning || !wideEnough"
          @click="openVsCode"
        >
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.8"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
            focusable="false"
          >
            <path d="m16 18 6-6-6-6M8 6l-6 6 6 6" />
          </svg>
        </button>

        <!-- « Ouvrir l'IDE » : bouton à icône vers `/p/<projet>/s/<sandbox>` à partir
             de 1024 px ; en dessous, désactivé avec la raison en `title` et le message
             visible sous la barre. -->
        <RouterLink
          v-if="wideEnough"
          data-test="ide-link"
          class="scb-icon-btn"
          aria-label="Ouvrir l'IDE"
          title="Ouvrir l'IDE"
          :to="{ name: 'ide', params: { projectName, sandboxName } }"
        >
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.8"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
            focusable="false"
          >
            <rect x="2" y="3" width="20" height="14" rx="2" />
            <path d="M8 21h8M12 17v4" />
          </svg>
        </RouterLink>
        <div v-else data-test="ide-disabled" class="scb-ide-unavailable">
          <button
            type="button"
            class="scb-icon-btn"
            disabled
            aria-label="Ouvrir l'IDE"
            title="L'IDE nécessite une fenêtre d'au moins 1024 px de large."
          >
            <svg
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.8"
              stroke-linecap="round"
              stroke-linejoin="round"
              aria-hidden="true"
              focusable="false"
            >
              <rect x="2" y="3" width="20" height="14" rx="2" />
              <path d="M8 21h8M12 17v4" />
            </svg>
          </button>
          <p>L'IDE nécessite une fenêtre d'au moins 1024 px de large.</p>
        </div>
      </template>
    </div>
  </ContextActions>

  <ErrorCard v-if="projectError" :message="projectError" />
  <ErrorCard v-if="sandboxError" :message="sandboxError" />
  <ErrorCard v-if="suspendError" :message="suspendError" />
  <ErrorCard v-if="vscodeError" :message="vscodeError" />
</template>

<style scoped>
/* Une seule ligne dans la barre du haut : pas d'enroulement à partir de 768 px ;
   en dessous, la ligne s'enroule pour rester utilisable à 360 px sans défilement
   horizontal (Must de ScreenContextBar.sdd). */
.scb-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

@media (min-width: 768px) {
  .scb-row {
    flex-wrap: nowrap;
  }
}

/* Pastille d'état : la pastille SEULE ne dit rien — le texte l'accompagne toujours. */
.scb-state {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 6px;
  font-size: 12px;
  white-space: nowrap;
}

/* Âge du dernier fetch (tâche 0.2.0) : muted comme l'état ; le libellé « à jour
   il y a … » porte l'information, jamais la couleur seule. */
.scb-fetch-age {
  color: var(--muted);
}

/* Dépôt / branche : texte muted tronqué, la valeur complète vit dans `title`. */
.scb-meta {
  min-width: 0;
  font-size: 12px;
  color: var(--muted);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.scb-dot {
  display: inline-block;
  flex: none;
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--muted);
}

.scb-dot--ok {
  background: var(--ok);
}

.scb-dot--warn {
  background: var(--warn);
}

.scb-phase {
  flex: none;
  padding: 2px 10px;
  border-radius: 999px;
  border: 1px solid var(--border);
  font-size: 12px;
  white-space: nowrap;
}

.scb-phase--ok {
  border-color: var(--ok);
  color: var(--ok);
}

.scb-phase--muted {
  color: var(--muted);
}

.scb-ide-unavailable {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.scb-ide-unavailable p {
  margin: 0;
  font-size: 12px;
  color: var(--muted);
  overflow-wrap: anywhere;
}

/* Commande à icône (Scenario « barre de contexte en icônes ») : toutes les commandes
   de la barre partagent la MÊME boîte (carré `--ctl-h`), donc la même taille et le
   même alignement. */
.scb-icon-btn {
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: var(--ctl-h, 32px);
  height: var(--ctl-h, 32px);
  padding: 0;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--surface-2);
  color: var(--muted);
  font: inherit;
  font-size: 14px;
  text-decoration: none;
  cursor: pointer;
}

.scb-icon-btn svg {
  width: 16px;
  height: 16px;
}

.scb-icon-btn:hover {
  color: var(--text);
}

.scb-icon-btn:disabled {
  color: var(--muted);
  cursor: not-allowed;
}

.scb-icon-btn:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: 2px;
}

/* Menu « … » : « Suspendre » / « Reprendre » s'y trouvent. */
.scb-more {
  position: relative;
  flex: none;
  display: inline-flex;
}

.scb-menu {
  position: absolute;
  top: calc(100% + 4px);
  right: 0;
  z-index: 10;
  min-width: 140px;
  display: flex;
  flex-direction: column;
  padding: 4px;
  background: var(--surface-2);
  border: 1px solid var(--border);
  border-radius: 8px;
}

.scb-menu__item {
  appearance: none;
  min-height: var(--ctl-h, 32px);
  padding: 0 10px;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: var(--text, inherit);
  font: inherit;
  font-size: 13px;
  text-align: left;
  cursor: pointer;
}

.scb-menu__item:hover {
  background: var(--surface);
}

.scb-menu__item:disabled {
  color: var(--muted);
  cursor: not-allowed;
}
</style>