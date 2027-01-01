<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { ConfigShell, provideResourceRepo } from '@vanyline/ui';
import AccountScreen from './settings/AccountScreen.vue';
import AcpAgentsScreen from './settings/AcpAgentsScreen.vue';
import AgentChoicesScreen from './settings/AgentChoicesScreen.vue';
import GlobalSettingsScreen from './settings/GlobalSettingsScreen.vue';
import MemorySettingsScreen from './settings/MemorySettingsScreen.vue';
import { activeNav } from './settings/navState';
import ContextChat from './ContextChat.vue';
import AssistantPanel from './shell/AssistantPanel.vue';
import { createResourceClient } from '../api/resourceClient';
import { getDefaultProfile, isAdmin, listProfileOptions } from '../api/appSettingsClient';
import { MD_MIN_WIDTH, useViewportWidth } from './dashboards/viewport';

// Contrat : ./SettingsView.sdd. La coque de configuration est `ConfigShell`
// (`@vanyline/ui`) monté sur la table `resources.ts` : le frontend ne fournit que le
// dépôt (`resourceClient`), le compte, l'écran « Mémoire » (slot `memory`, visible de
// tous, SettingsView.sdd `Exposes`), l'écran « Projets » (slot `agent-choices`,
// visible de tous, `./settings/AgentChoicesScreen.sdd`), l'écran « Agents externes »
// (slot `external-agents`, visible de tous, `./settings/AcpAgentsScreen.sdd`) et
// l'écran « Global ».
// L'assistant est un `ContextChat` de contexte `settings` — aucun choix d'agent ni
// de modèle n'est proposé.

provideResourceRepo(createResourceClient());

/** L'utilisateur est-il administrateur (groupe `admin`, `GET /api/v1/me`) ? */
const adminUser = ref(false);

/** Coque de configuration : son `reload()` recharge l'écran ouvert (fin de tour). */
const shellRef = ref<InstanceType<typeof ConfigShell> | null>(null);

/** Raison de refus d'ouverture de l'assistant (`null` : rien à signaler). */
type BlockReason = { kind: 'no-profiles' } | { kind: 'missing-default'; profile: string } | null;
const block = ref<BlockReason>(null);

/** Amorçage : tant qu'aucun profil de modèle n'existe ou que `default_profile` désigne
 *  un profil absent, l'assistant est désactivé avec une explication adaptée au rôle.
 *  Une vérification impossible (liste illisible) ne bloque pas — l'ouverture est tentée
 *  quand même (`contextChatBackend.sdd`). */
async function checkBootstrap(): Promise<void> {
  try {
    const profiles = await listProfileOptions();
    if (profiles.length === 0) {
      block.value = { kind: 'no-profiles' };
      return;
    }
    const setting = await getDefaultProfile();
    if (setting !== null && !profiles.some((p) => p.name === setting.value.profile)) {
      block.value = { kind: 'missing-default', profile: setting.value.profile };
      return;
    }
    block.value = null;
  } catch {
    // Vérification impossible : aucune décision de blocage n'est prise ici.
  }
}

/** L'assistant est utilisable tant qu'aucun refus n'est établi. */
const assistantReady = computed(() => block.value === null);

/** Explication du refus, adaptée au rôle (utilisateur ordinaire / administrateur). */
function explanation(): string {
  const reason = block.value;
  if (reason === null) return '';
  if (reason.kind === 'no-profiles') {
    return adminUser.value
      ? "Aucun profil de modèle n'existe : l'assistant n'est pas utilisable. Créez d'abord un " +
          'fournisseur LLM puis un profil de modèle (groupe Administration), puis réglez le ' +
          'profil par défaut dans l\'écran « Global ».'
      : 'Aucun profil de modèle n\'est disponible : demandez à votre administrateur de créer ' +
          'un fournisseur LLM puis un profil de modèle.';
  }
  return adminUser.value
    ? `Le profil par défaut « ${reason.profile} » n'existe pas : créez-le, ou choisissez un ` +
        'autre profil par défaut dans l\'écran « Global ».'
    : `Le profil par défaut « ${reason.profile} » n'existe pas : demandez à votre administrateur ` +
        'de le créer ou de régler un autre profil par défaut.';
}

onMounted(async () => {
  adminUser.value = await isAdmin();
  await checkBootstrap();
  // Premier démarrage sans profil (SettingsView.sdd, Scenario
  // `premier_demarrage_sans_profil`) : pour un administrateur, l'écran « Fournisseurs »
  // est ouvert UNE fois au montage — il reste libre d'en changer ensuite.
  if (block.value?.kind === 'no-profiles' && adminUser.value) {
    shellRef.value?.open('lymaille_providers');
  }
});

/** Chaque `nav-change` de ConfigShell est écrit dans le fil d'Ariane (`navState.ts`). */
function onNavChange(nav: { groupLabel: string; screenLabel: string }): void {
  activeNav.value = nav;
}

/** Fin de tour de l'agent : l'écran ouvert est rechargé et l'amorçage revérifié
 *  (l'agent peut avoir créé le profil manquant). */
function onTurnFinished(): void {
  shellRef.value?.reload();
  void checkBootstrap();
}

const settingsChatData = {};

// --- Mise en page : panneau latéral (≥ md) ou onglets (< md) -----------------

const width = useViewportWidth();
const narrow = computed(() => width.value < MD_MIN_WIDTH);
const panelOpen = ref(true);
const mobileTab = ref<'config' | 'assistant'>('config');
</script>

<template>
  <div class="settings-view" :class="{ 'settings-view--narrow': narrow }">
    <header class="settings-head">
      <div v-if="narrow" class="settings-seg" role="tablist" aria-label="Configuration et assistant">
        <button
          type="button"
          role="tab"
          class="settings-seg__tab"
          :aria-selected="mobileTab === 'config'"
          @click="mobileTab = 'config'"
        >
          Configuration
        </button>
        <button
          type="button"
          role="tab"
          class="settings-seg__tab"
          :aria-selected="mobileTab === 'assistant'"
          @click="mobileTab = 'assistant'"
        >
          Assistant
        </button>
      </div>
      <button
        v-else
        type="button"
        class="settings-head__toggle"
        :aria-expanded="panelOpen"
        @click="panelOpen = !panelOpen"
      >
        Assistant
      </button>
    </header>

    <div class="settings-body">
      <div class="settings-main" v-show="!narrow || mobileTab === 'config'">
        <ConfigShell ref="shellRef" :is-admin="adminUser" @nav-change="onNavChange">
          <template #account>
            <AccountScreen />
          </template>
          <template #memory>
            <MemorySettingsScreen />
          </template>
          <template #agent-choices>
            <AgentChoicesScreen />
          </template>
          <template #external-agents>
            <AcpAgentsScreen />
          </template>
          <template #global>
            <GlobalSettingsScreen />
          </template>
        </ConfigShell>
      </div>

      <AssistantPanel
        v-if="!narrow"
        :open="panelOpen"
        title="Assistant de configuration"
        @close="panelOpen = false"
      >
        <p v-if="!assistantReady" class="settings-assistant__disabled" role="alert">
          {{ explanation() }}
        </p>
        <ContextChat
          v-else
          kind="settings"
          :data="settingsChatData"
          @turn-finished="onTurnFinished"
        />
      </AssistantPanel>

      <section
        v-else-if="mobileTab === 'assistant'"
        class="settings-assistant"
        data-layout="tab"
        aria-label="Assistant de configuration"
      >
        <p v-if="!assistantReady" class="settings-assistant__disabled" role="alert">
          {{ explanation() }}
        </p>
        <ContextChat
          v-else
          kind="settings"
          :data="settingsChatData"
          @turn-finished="onTurnFinished"
        />
      </section>
    </div>
  </div>
</template>

<style scoped>
/* Contrat : ./SettingsView.sdd (refonte 2026-10-21) et ./shell/shell.sdd. La page ne défile
   jamais : seule la zone d'écran de ConfigShell défile en interne (layout.sdd). Couleurs
   uniquement via les jetons de theme.css ; hauteurs de contrôle via --ctl-h. */
.settings-view {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  width: 100%;
  overflow: hidden;
  background: var(--bg);
  color: var(--text);
  font-family: var(--font-sans);
}

.settings-head {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 8px;
  padding: 4px 12px;
  border-bottom: 1px solid var(--border);
}

.settings-head__toggle,
.settings-seg__tab {
  min-height: var(--ctl-h);
  padding: 0 12px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--surface);
  color: var(--text);
  font: inherit;
  cursor: pointer;
}

.settings-head__toggle[aria-expanded='true'] {
  background: var(--surface-2);
}

.settings-seg {
  flex: 1;
  display: flex;
  border: 1px solid var(--border);
  border-radius: 8px;
  overflow: hidden;
  background: var(--surface);
}

.settings-seg__tab {
  flex: 1;
  border: 0;
  border-radius: 0;
}

.settings-seg__tab[aria-selected='true'] {
  background: var(--surface-2);
  font-weight: 600;
}

.settings-body {
  flex: 1;
  display: flex;
  min-height: 0;
  min-width: 0;
}

.settings-main {
  flex: 1;
  min-width: 0;
  min-height: 0;
  overflow: auto;
}

.settings-assistant {
  display: flex;
  flex-direction: column;
  flex: 1;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
}

.settings-assistant__disabled {
  margin: 0;
  padding: 16px;
  font-size: 13px;
  color: var(--muted);
}

/* Sous md : le choix Configuration / Assistant est sous l'en-tête ; une seule région à la fois. */
.settings-view--narrow .settings-body {
  flex-direction: column;
}

.settings-view--narrow .settings-assistant {
  background: var(--bg);
}
</style>