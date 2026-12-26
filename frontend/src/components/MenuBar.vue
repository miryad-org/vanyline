<script setup lang="ts">
import {
  MenubarRoot,
  MenubarMenu,
  MenubarTrigger,
  MenubarPortal,
  MenubarContent,
  MenubarItem,
  MenubarSeparator,
} from 'reka-ui';
import { useRoute, useRouter } from 'vue-router';
import { computed, watch } from 'vue';
import { contextChatBackend } from '../api/contextChatBackend';
import { useIdeSession } from '../composables/useIdeSession';
import { useSandboxChatData } from '../composables/useSandboxChatData';

interface Item {
  label: string;
  shortcut?: string;
  sep?: false;
  action?:
    | 'toggle-settings'
    | 'save-file'
    | 'close-tab'
    | 'goto-project'
    | 'start-agent-session'
    | 'open-explorer'
    | 'new-terminal'
    | 'show-code-health'
    | 'show-overview'
    | 'find-in-active-file'
    | 'replace-in-active-file';
}
interface Sep {
  sep: true;
}

const router = useRouter();
const route = useRoute();
const { ideActions, activeConversationId, startingSession, sessionError } = useIdeSession();

/** Nom de la sandbox de la route, ou `''` si la route n'a pas de sandbox. */
function currentSandboxName(): string {
  const name = route.params.sandboxName;
  return typeof name === 'string' ? name : '';
}

// Données du chat de la sandbox de la route (`GET /api/me`) : l'action
// « nouvelle session d'agent » les lit au choix (panels/Chat.sdd).
const { data: chatData, error: chatDataError } = useSandboxChatData(currentSandboxName);

/** Résout dès que le composable a une réponse (`data` ou `error` posée),
 *  immédiatement si elle l'a déjà. Résout aussi si la route n'a plus de
 *  sandbox : le composable ne répond alors jamais, et l'action ne doit pas
 *  rester bloquée (`startingSession` doit retomber à faux). */
function whenChatDataReady(): Promise<void> {
  if (chatData.value !== null || chatDataError.value !== null) return Promise.resolve();
  if (currentSandboxName() === '') return Promise.resolve();
  return new Promise((resolve) => {
    const stop = watch([chatData, chatDataError, currentSandboxName], () => {
      if (chatData.value !== null || chatDataError.value !== null || currentSandboxName() === '') {
        stop();
        resolve();
      }
    });
  });
}

/** « Nouvelle session d'agent » (panels/Chat.sdd) : crée une session du
 *  contexte de la sandbox de la route et la pose comme session active de
 *  l'IDE. Un échec (pas d'Owner, aucun profil de modèle, refus du serveur)
 *  pose `sessionError` avec un message lisible et laisse `activeConversationId`
 *  inchangé ; `startingSession` retombe à faux dans tous les cas. */
async function startAgentSession(): Promise<void> {
  startingSession.value = true;
  sessionError.value = null;
  try {
    await whenChatDataReady();
    if (chatDataError.value !== null) {
      sessionError.value = chatDataError.value;
      return;
    }
    if (chatData.value === null) return;
    const id = await contextChatBackend('sandbox', chatData.value).createConversation();
    // La route a pu changer pendant la création : plus sur une sandbox, pas
    // de session à poser.
    if (currentSandboxName() === '') return;
    activeConversationId.value = id;
  } catch (err) {
    sessionError.value = err instanceof Error ? err.message : String(err);
  } finally {
    startingSession.value = false;
  }
}

// Uniquement les entrées réellement câblées (un `action` géré par onSelect) —
// pas d'items décoratifs qui ne font rien au clic. Menu "Aide" supprimé en
// entier : aucune de ses entrées n'a jamais eu de handler.
// « Vue d'ensemble » (ide.sdd 0.1.1-alpha.2, Scenario `vue d'ensemble au
// menu`) : n'existe que si l'IDE courant a enregistré l'action `showOverview`
// — `IdeShell` ne l'enregistre que pour une sandbox rattachée à un projet
// connu ; sans projet, l'entrée est absente.
const menus = computed<{ label: string; items: (Item | Sep)[] }[]>(() => [
  {
    label: 'Fichier',
    items: [
      { label: 'Enregistrer', shortcut: '⌘S', action: 'save-file' },
      { sep: true },
      { label: "Fermer l'onglet", shortcut: '⌘W', action: 'close-tab' },
      { sep: true },
      { label: 'Vers le projet', action: 'goto-project' },
    ],
  },
  {
    label: 'Édition',
    items: [
      { label: 'Rechercher', shortcut: '⌘F', action: 'find-in-active-file' },
      { label: 'Remplacer', action: 'replace-in-active-file' },
    ],
  },
  {
    label: 'Affichage',
    items: [
      { label: 'Explorer', action: 'open-explorer' },
      { label: 'Nouveau terminal', shortcut: '⌃`', action: 'new-terminal' },
      // Lot IDE-C (ide.sdd 0.1.1, Scenario `santé du code en onglet`) : ouvre
      // le widget de santé de la sandbox dans un onglet du centre.
      { label: 'Santé du code', action: 'show-code-health' },
      // Tâche 0.1.1-alpha.2 (ide.sdd, Scenario `vue d'ensemble au menu`) :
      // accès à la vue d'ensemble de la sandbox, retiré de la barre du panneau
      // inférieur — seulement avec un projet connu (action enregistrée).
      ...(ideActions.value.showOverview === undefined
        ? []
        : [{ label: "Vue d'ensemble", action: 'show-overview' as const }]),
      { sep: true },
      { label: 'Configuration', shortcut: '⌘,', action: 'toggle-settings' },
    ],
  },
  {
    label: 'Exécution',
    items: [{ label: 'Nouvelle session agent', action: 'start-agent-session' }],
  },
]);

function isSep(item: Item | Sep): item is Sep {
  return 'sep' in item && item.sep === true;
}

function onSelect(item: Item) {
  switch (item.action) {
    case 'toggle-settings':
      router.push('/settings');
      break;
    case 'save-file':
      ideActions.value.saveActiveFile?.();
      break;
    case 'close-tab':
      ideActions.value.closeActiveTab?.();
      break;
    case 'goto-project': {
      const projectName = route.params.projectName;
      if (typeof projectName === 'string') router.push(`/p/${projectName}`);
      break;
    }
    case 'start-agent-session': {
      if (currentSandboxName() !== '') {
        void startAgentSession();
      }
      break;
    }
    case 'open-explorer':
      ideActions.value.openExplorer?.();
      break;
    case 'new-terminal':
      ideActions.value.newTerminal?.();
      break;
    case 'show-code-health':
      ideActions.value.showCodeHealth?.();
      break;
    case 'show-overview':
      ideActions.value.showOverview?.();
      break;
    case 'find-in-active-file':
      ideActions.value.findInActiveFile?.();
      break;
    case 'replace-in-active-file':
      ideActions.value.replaceInActiveFile?.();
      break;
    default:
      break;
  }
}
</script>

<template>
  <MenubarRoot class="menubar">
    <MenubarMenu v-for="menu in menus" :key="menu.label" :value="menu.label">
      <MenubarTrigger class="trigger">{{ menu.label }}</MenubarTrigger>
      <MenubarPortal>
        <MenubarContent class="content" :side-offset="2" align="start">
          <template v-for="(item, i) in menu.items" :key="i">
            <MenubarSeparator v-if="isSep(item)" class="separator" />
            <MenubarItem v-else class="item" @select="onSelect(item)">
              <span>{{ item.label }}</span>
              <span v-if="item.shortcut" class="shortcut">{{ item.shortcut }}</span>
            </MenubarItem>
          </template>
        </MenubarContent>
      </MenubarPortal>
    </MenubarMenu>
  </MenubarRoot>
</template>

<style scoped>
.menubar {
  display: flex;
  align-items: center;
  height: 100%;
}
/* Libellés en `--muted`, en `--text` au survol, au focus et menu ouvert —
   sur `--surface-2` (ide.sdd, Scenario « barre de menu au thème »). */
.trigger {
  appearance: none;
  border: none;
  background: transparent;
  color: var(--muted);
  font: inherit;
  font-size: 12.5px;
  height: 24px;
  padding: 0 9px;
  border-radius: 4px;
  cursor: default;
}
.trigger:hover,
.trigger[data-highlighted] {
  background: var(--surface-2);
  color: var(--text);
}
.trigger[data-state='open'] {
  background: var(--surface-2);
  color: var(--text);
}

</style>

<!--
  Reka UI's Menu*/Menubar* internals drop consumer `class` on some deeply
  nested layers (MenubarContent -> ... -> PopperContent chain): several
  intermediate components only forward their own declared props, not
  arbitrary attrs, so `class="content"` never reliably reaches the real
  DOM node — it rendered with no background at all (see-through dropdown).
  Styling against the library's own stable `data-*`/`role` hooks instead
  is unaffected by that forwarding chain, so this block is deliberately
  global (unscoped), not a workaround left in by mistake.
-->
<style>
/* Menu déroulant : `--surface-2` bordé de `--border`, entrée surlignée sur
   `--accent-bg` (ide.sdd, Scenario « barre de menu au thème »). */
[data-reka-menubar-content] {
  min-width: 240px;
  background-color: var(--surface-2);
  border: 1px solid var(--border);
  border-radius: 5px;
  padding: 4px;
  box-shadow: 0 8px 24px -8px color-mix(in srgb, var(--bg) 70%, transparent);
  font-size: 12.5px;
  z-index: 9999;
}
[data-reka-menubar-content] [role='menuitem'] {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 24px;
  height: 26px;
  padding: 0 8px;
  border-radius: 3px;
  color: var(--text);
  cursor: default;
  outline: none;
}
[data-reka-menubar-content] [role='menuitem'][data-highlighted] {
  background: var(--accent-bg);
  color: var(--text);
}
[data-reka-menubar-content] .shortcut {
  font-family: ui-monospace, "SFMono-Regular", Menlo, Consolas, monospace;
  font-size: 11px;
  color: var(--muted);
}
[data-reka-menubar-content] [role='menuitem'][data-highlighted] .shortcut {
  color: var(--accent-text);
}
[data-reka-menubar-content] [role='separator'] {
  height: 1px;
  margin: 4px 6px;
  background: var(--border);
}
</style>
