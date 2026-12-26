import { ref, type Ref } from 'vue';

export interface IdeActions {
  saveActiveFile?: () => void;
  closeActiveTab?: () => void;
  openExplorer?: () => void;
  newTerminal?: () => void;
  findInActiveFile?: () => void;
  replaceInActiveFile?: () => void;
  /** Inverse la colonne d'assistant de l'IDE (`ide.sdd` « Raccourcis » :
   *  Ctrl+Alt+B ; enregistrée par `IdeShell.vue`). */
  toggleAssistant?: () => void;
  /** Ouvre la santé du code de la sandbox dans un onglet du centre
   *  (`ide.sdd` 0.1.1, Scenario `santé du code en onglet` ; menu « Affichage »
   *  → « Santé du code » ; enregistrée par `IdeShell.vue`). */
  showCodeHealth?: () => void;
  /** Ouvre l'aperçu Markdown du fichier édité activement (`ide.sdd`,
   *  Scenario « ouvrir l'aperçu à côté » ; menu « Affichage » → « Aperçu
   *  Markdown » ; enregistrée par `IdeShell.vue`). L'entrée du menu est
   *  toujours présente : sans éditeur markdown actif, l'action ne fait rien. */
  openPreview?: () => void;
  /** Mène à la vue d'ensemble de la sandbox courante (`ide.sdd`
   *  0.1.1-alpha.2, Scenario `vue d'ensemble au menu` ; menu « Affichage » →
   *  « Vue d'ensemble » ; enregistrée par `IdeShell.vue` SEULEMENT quand la
   *  sandbox est rattachée à un projet connu — sans projet, l'entrée est
   *  absente du menu). */
  showOverview?: () => void;
}

/** Singleton partagé — pont entre le menu global (`MenuBar.vue`, monté une
 *  fois dans `App.vue`) et l'`IdeShell` actuellement ouvert pour une
 *  sandbox : `IdeShell`/`Editor` y enregistrent leurs handlers au montage
 *  (fusion, pas remplacement — plusieurs composants contribuent), le menu
 *  les invoque sans connaître ces composants. `activeConversationId` fait
 *  aussi office de signal pour la colonne assistant : elle ne doit exister
 *  que si une vraie session (conversation créée côté backend) est active. */
const ideActions = ref<IdeActions>({});
const activeConversationId: Ref<string | null> = ref(null);

export function useIdeSession() {
  return { ideActions, activeConversationId };
}

/** Fusionne — n'écrase pas les handlers déjà enregistrés par un autre
 *  composant (ex. `Editor.vue` pour `saveActiveFile`, `IdeShell.vue` pour
 *  `closeActiveTab`). */
export function registerIdeActions(actions: IdeActions): void {
  ideActions.value = { ...ideActions.value, ...actions };
}

/** À appeler au démontage d'`IdeShell` (quitter la route sandbox) : plus de
 *  handlers valides, plus de session active à afficher. */
export function clearIdeActions(): void {
  ideActions.value = {};
  activeConversationId.value = null;
}
