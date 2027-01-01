<script setup lang="ts">
import type { Component } from 'vue';
import { computed, inject, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { GROUPS, RESOURCES, visibleGroups } from './resources';
import type { ConfigGroupId, ResourceEntry } from './resources';
import ResourceListScreen from './ResourceListScreen.vue';
import AgentForm from './forms/AgentForm.vue';
import ToolsetForm from './forms/ToolsetForm.vue';
import ContextForm from './forms/ContextForm.vue';
import ProviderForm from './forms/ProviderForm.vue';
import ProfileForm from './forms/ProfileForm.vue';
import McpServerForm from './forms/McpServerForm.vue';
import ContextTypeForm from './forms/ContextTypeForm.vue';

/** Contrat : `ConfigShell.sdd` — coque de `/settings` : navigation par groupes
 *  (Compte, Configuration, Administration) et zone d'écran. Elle choisit l'écran
 *  d'après `resources.ts` : liste (`ResourceListScreen`) puis formulaire de la
 *  ressource (le champ `form` de la table), l'écran du compte, l'écran « Mémoire »
 *  (slot `memory`, il suit le compte dans le groupe `account`), l'écran « Projets »
 *  (slot `agent-choices`, il suit « Mémoire », visible de tous —
 *  `AgentChoicesScreen.sdd`), l'écran « Agents externes » (slot `external-agents`,
 *  il suit « Projets », visible de tous — `AcpAgentsScreen.sdd`) et l'écran
 *  « Global » (slots fournis par le frontend).
 *  Elle ne contient aucune logique de ressource. */

const props = defineProps<{ isAdmin: boolean }>();

/** Annonce de navigation (ConfigShell.sdd `Exposes`) : l'embarqueur en fait son fil
 *  d'Ariane (libellés de `resources.ts`, jamais les identifiants). */
const emit = defineEmits<{
  'nav-change': [nav: { groupLabel: string; screenLabel: string }];
}>();

/** Formulaire d'une ressource, par identifiant (`resources.ts#form` — chaîne, jamais
 *  un composant dans la table). */
const FORMS: Record<string, Component> = {
  agent: AgentForm,
  toolset: ToolsetForm,
  context: ContextForm,
  provider: ProviderForm,
  profile: ProfileForm,
  'mcp-server': McpServerForm,
  'context-type': ContextTypeForm,
};

/** Écran de la navigation. */
interface ScreenRef {
  id: string;
  label: string;
  group: ConfigGroupId;
  kind: 'account' | 'memory' | 'agent-choices' | 'external-agents' | 'global' | 'list';
  entry?: ResourceEntry;
}

/** Écrans construits depuis la table : le compte, « Mémoire », « Projets » et
 *  « Agents externes » (slots — hors ressource, les quatre suivent le compte dans le
 *  MÊME groupe `account`, visibles de tous), les ressources de chaque groupe visible
 *  (listes) et « Global » (slot — ressource sans formulaire). Le groupe
 *  Administration et ses ressources n'existent que pour l'administrateur. */
const screens = computed<ScreenRef[]>(() => {
  const result: ScreenRef[] = [];
  for (const group of visibleGroups(props.isAdmin)) {
    if (group.id === 'account') {
      result.push({ id: 'account', label: group.label, group: group.id, kind: 'account' });
      result.push({ id: 'memory', label: 'Mémoire', group: group.id, kind: 'memory' });
      result.push({ id: 'agent-choices', label: 'Projets', group: group.id, kind: 'agent-choices' });
      result.push({ id: 'external-agents', label: 'Agents externes', group: group.id, kind: 'external-agents' });
      continue;
    }
    for (const entry of RESOURCES) {
      if (entry.group !== group.id) continue;
      if (entry.adminOnly && !props.isAdmin) continue;
      result.push({
        id: `res:${entry.name}`,
        label: entry.label,
        group: group.id,
        kind: entry.form === null ? 'global' : 'list',
        entry,
      });
    }
  }
  return result;
});

const groups = computed(() => visibleGroups(props.isAdmin));

function screensOf(groupId: ConfigGroupId): ScreenRef[] {
  return screens.value.filter((screen) => screen.group === groupId);
}

/** Écran ouvert (conservé au rechargement) et, le cas échéant, le formulaire ouvert
 *  depuis une liste. */
const openId = ref('account');
const openScreen = computed<ScreenRef | undefined>(() =>
  screens.value.find((screen) => screen.id === openId.value),
);

/** Formulaire ouvert : la ressource, son identifiant de formulaire, la ligne édité
 *  (`null` = création) et l'espace choisi dans la liste (`user` par défaut,
 *  `catalog` pour « Créer dans le catalogue »). */
const form = ref<{ entry: ResourceEntry; formId: string; row: Record<string, unknown> | null; space: 'user' | 'catalog' } | null>(null);

/** Clé de remontage des LISTES : incrémentée par `reload()` et par
 *  `saved`/`cancel` d'un formulaire — un formulaire ouvert n'est JAMAIS remonté
 *  (sa saisie survit au rechargement, ConfigShell.sdd `Handles`). */
const reloadKey = ref(0);

/** Session du formulaire ouvert : chaque ouverture (ligne ou création) monte un
 *  formulaire neuf ; `reload()` n'y touche pas. */
const formSession = ref(0);

/** Avis affiché sur un formulaire ouvert pendant un rechargement : « la
 *  configuration a changé, rouvrez avant d'enregistrer » (ConfigShell.sdd
 *  `Handles`). */
const formStale = ref(false);

// --- Saisie non enregistrée (ConfigShell.sdd, Scenario « un formulaire entamé se
// déclare ») ---------------------------------------------------------------------
// Le port est FACULTATIF : absent, rien ne change. L'hôte (la racine du frontend,
// `frontend/src/uiActions.sdd`) fournit `declareUnsavedInput` sous
// `vanyline.unsavedInput` ; `packages/ui` n'en dépend pas — la clé est reprise en
// clair. Seul un formulaire de ressource ouvert compte :
// l'écran « Compte » et les listes ne déclarent jamais.

/** Clé d'injection du port facultatif (reprise de `frontend/src/uiActions.sdd`). */
const UNSAVED_INPUT_KEY = 'vanyline.unsavedInput';

/** Le port fourni sous `UNSAVED_INPUT_KEY` : appelé avec l'état de l'écran déclarant
 *  (« vrai » tant qu'une saisie n'est pas enregistrée), il rend la fonction de
 *  retrait. */
type DeclarerSaisie = (estModifie: boolean) => () => void;

const declarerSaisie = inject<DeclarerSaisie | null>(UNSAVED_INPUT_KEY, null);

/** Le retrait courant (`null` : rien de déclaré). La coque déclare une fois par
 *  session d'édition : l'enregistrement, l'annulation, le changement d'écran ou le
 *  démontage retirent la déclaration. */
let retirerSaisie: (() => void) | null = null;

/** Déclare la saisie non enregistrée (idempotent dans une session). */
function marqueSaisie(): void {
  if (declarerSaisie === null || retirerSaisie !== null) return;
  retirerSaisie = declarerSaisie(true);
}

/** Retire la déclaration (fin d'édition, changement d'écran, démontage). */
function effaceSaisie(): void {
  retirerSaisie?.();
  retirerSaisie = null;
}

/** Événements `input`/`change` de la zone d'écran (délégation) : seul un
 *  formulaire ouvert compte ; les écrans portés par un slot se déclarent
 *  eux-mêmes. */
function onSaisieEcran(): void {
  if (form.value !== null) marqueSaisie();
}

function select(screen: ScreenRef): void {
  openId.value = screen.id;
  form.value = null;
  formStale.value = false;
  effaceSaisie();
  // Choisir un écran referme le menu replié (ConfigShell.sdd, Scenario
  // « navigation sur téléphone »). Sans effet au-delà de md : le menu y est
  // toujours visible, `navOpen` n'y conditionne rien.
  navOpen.value = false;
}

/** Ligne ouverte depuis la liste : le formulaire de la ressource. */
function onOpen(row: Record<string, unknown>): void {
  const screen = openScreen.value;
  if (screen === undefined || screen.kind !== 'list' || screen.entry === undefined) return;
  if (screen.entry.form === null) return;
  form.value = { entry: screen.entry, formId: screen.entry.form, row, space: 'user' };
  formStale.value = false;
  formSession.value += 1;
}

/** Création demandée depuis la liste : le formulaire de la ressource, sans ligne —
 *  l'espace choisi dans la liste lui est transmis (prop `space`). */
function onCreated(space: 'user' | 'catalog'): void {
  const screen = openScreen.value;
  if (screen === undefined || screen.kind !== 'list' || screen.entry === undefined) return;
  if (screen.entry.form === null) return;
  form.value = { entry: screen.entry, formId: screen.entry.form, row: null, space };
  formStale.value = false;
  formSession.value += 1;
}

/** Fin d'édition : retour à la liste rechargée (état de navigation conservé) et
 *  retrait de la déclaration de saisie (l'enregistrement ou l'annulation clôt la
 *  session d'édition). */
function onFormDone(): void {
  form.value = null;
  formStale.value = false;
  effaceSaisie();
  reloadKey.value += 1;
}

/** Recharge les LISTES de l'écran ouvert (fin de tour de l'agent de
 *  configuration, FR-7). Un formulaire ouvert n'est jamais remonté ni vidé :
 *  il affiche un avis « la configuration a changé, rouvrez avant d'enregistrer »
 *  (ConfigShell.sdd `Handles`). */
function reload(): void {
  reloadKey.value += 1;
  if (form.value !== null) formStale.value = true;
}

/** Prop `space` du formulaire : seulement quand la création vise le catalogue
 *  (les formulaires à un seul espace ne la portent pas ; `private` est leur
 *  défaut). */
const formSpaceAttrs = computed<{ space?: string }>(() =>
  form.value?.space === 'catalog' ? { space: 'catalog' } : {},
);

/** Affiche l'écran d'une ressource visible (`Exposes` : sans effet sinon — nom inconnu
 *  ou ressource du groupe Administration pour un utilisateur ordinaire). */
function open(name: string): void {
  const screen = screens.value.find((candidate) => candidate.entry?.name === name);
  if (screen !== undefined) select(screen);
}

/** Annonce l'écran ouvert (libellés du groupe et de la ressource, `resources.ts`). */
function announce(): void {
  const screen = openScreen.value;
  if (screen === undefined) return;
  const group = GROUPS.find((candidate) => candidate.id === screen.group);
  emit('nav-change', {
    groupLabel: group?.label ?? screen.group,
    screenLabel: screen.label,
  });
}

// `nav-change` au montage puis à chaque changement d'écran (choix ou `open`).
watch(openId, announce);

defineExpose({ reload, open });

// --- Mise en page : sous md, la navigation est un menu repliable (layout.sdd).
const MD_MIN_WIDTH = 768;
const width = ref(window.innerWidth);
const onResize = (): void => {
  width.value = window.innerWidth;
};
onMounted(() => {
  window.addEventListener('resize', onResize);
  announce();
});
onBeforeUnmount(() => {
  window.removeEventListener('resize', onResize);
  effaceSaisie();
});
const narrow = computed(() => width.value < MD_MIN_WIDTH);
const navOpen = ref(false);
</script>

<template>
  <div class="config-shell">
    <nav class="config-nav" aria-label="Configuration">
      <button
        v-if="narrow"
        type="button"
        data-testid="nav-toggle"
        class="nav-toggle"
        :aria-expanded="navOpen"
        @click="navOpen = !navOpen"
      >
        {{ navOpen ? 'Fermer la navigation' : 'Navigation' }}
      </button>
      <template v-if="!narrow || navOpen">
        <section v-for="group in groups" :key="group.id" class="nav-group" :data-group="group.id">
          <h3 class="nav-group-label">{{ group.label }}</h3>
          <button
            v-for="screen in screensOf(group.id)"
            :key="screen.id"
            type="button"
            class="nav-item"
            :class="{ active: openId === screen.id && form === null }"
            :data-screen="screen.id"
            @click="select(screen)"
          >
            {{ screen.label }}
          </button>
        </section>
      </template>
    </nav>

    <main class="config-screen" data-testid="screen-area" @input="onSaisieEcran" @change="onSaisieEcran">
      <p v-if="form !== null && formStale" class="form-stale" role="status">
        La configuration a changé : rouvrez avant d'enregistrer.
      </p>
      <component
        v-if="form !== null"
        :is="FORMS[form.formId]"
        :key="`form-${formSession}`"
        v-bind="formSpaceAttrs"
        :row="form.row"
        @saved="onFormDone"
        @cancel="onFormDone"
      />
      <ResourceListScreen
        v-else-if="openScreen !== undefined && openScreen.kind === 'list' && openScreen.entry !== undefined"
        :key="`list-${openScreen.entry.name}-${reloadKey}`"
        :resource="openScreen.entry"
        @open="onOpen"
        @created="onCreated"
      />
      <slot v-else-if="openScreen !== undefined && openScreen.kind === 'account'" name="account" />
      <slot v-else-if="openScreen !== undefined && openScreen.kind === 'memory'" name="memory" />
      <slot v-else-if="openScreen !== undefined && openScreen.kind === 'agent-choices'" name="agent-choices" />
      <slot v-else-if="openScreen !== undefined && openScreen.kind === 'external-agents'" name="external-agents" />
      <slot v-else-if="openScreen !== undefined && openScreen.kind === 'global'" name="global" />
    </main>
  </div>
</template>

<style scoped>
/* Contrats : layout.sdd (la page ne défile jamais — seule la zone d'écran défile en
   interne) et ConfigShell.sdd (navigation par groupes, un écran à la fois ; sous md,
   menu repliable). Contrôles à var(--ctl-h) ; jamais de hauteur en dur. */
.config-shell {
  display: flex;
  height: 100%;
  min-height: 0;
  width: 100%;
  overflow: hidden;
  background: var(--bg, #0c1420);
  color: var(--text, #e6e9f0);
  font-size: 13px;
}
.config-nav {
  flex: none;
  width: 220px;
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 12px 8px;
  min-height: 0;
  overflow-y: auto;
  border-right: 1px solid #1c1c2a;
}
.nav-toggle {
  appearance: none;
  min-height: var(--ctl-h, 32px);
  margin-bottom: 8px;
  padding: 0 10px;
  border: 1px solid #2a2a3a;
  border-radius: 6px;
  background: transparent;
  color: inherit;
  font: inherit;
  cursor: pointer;
}
.nav-group {
  display: flex;
  flex-direction: column;
  gap: 2px;
  margin-bottom: 10px;
}
.nav-group-label {
  font-size: 11px;
  font-weight: 600;
  text-transform: uppercase;
  letter-spacing: 0.04em;
  color: #6a7185;
  margin: 4px 6px;
}
.nav-item {
  appearance: none;
  border: none;
  border-left: 3px solid transparent;
  background: transparent;
  color: #9497a9;
  display: flex;
  align-items: center;
  min-height: var(--ctl-h, 32px);
  text-align: left;
  font: inherit;
  font-size: 13px;
  padding: 0 10px;
  border-radius: 0 6px 6px 0;
  cursor: pointer;
  width: 100%;
}
.nav-item:hover {
  background: #161d2c;
  color: #ffffff;
}
.nav-item.active {
  background: #161d2c;
  border-left-color: var(--accent, #4c90f0);
  color: #ffffff;
  font-weight: 600;
}
.form-stale {
  margin: 0 0 12px;
  padding: 8px 12px;
  border: 1px solid var(--accent, #4c90f0);
  border-radius: 8px;
  font-size: 12.5px;
}
.config-screen {
  flex: 1;
  min-width: 0;
  min-height: 0;
  overflow-y: auto;
  padding: 24px 32px;
}
@media (max-width: 767px) {
  /* Navigation sur téléphone (ConfigShell.sdd, Scenario « navigation sur
     téléphone ») : la coque s'empile en colonne — le menu est au-dessus de
     l'écran, sur toute la largeur, sans colonne réservée à côté ; ouvert, il
     défile dans une hauteur bornée. */
  .config-shell {
    flex-direction: column;
  }
  .config-nav {
    width: 100%;
    max-height: 45vh;
    overflow-y: auto;
    border-right: none;
    border-bottom: 1px solid #1c1c2a;
    padding: 8px 6px;
  }
  .config-screen {
    padding: 16px 12px;
  }
}
</style>