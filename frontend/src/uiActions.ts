import { ref, type Ref } from 'vue';
import type { RouteLocationNormalizedLoaded, RouteLocationRaw, RouteRecordName, Router } from 'vue-router';
import type { DashboardView, Widget } from '@vanyline/protocol';
import type { UiNavigate } from '@vanyline/protocol/generated/ui-actions';

/** Exécution côté navigateur des actions d'interface demandées par l'agent
 *  (`uiActions.sdd`, `dsd/app/ui-actions.md#P-3` à `P-5`) : le module reçoit les
 *  événements d'hôte du chat en cours (`handleHostEvent`, appelé par `ContextChat`),
 *  change d'écran (`navigate`) ou dépose un tableau jetable (`dashboard.show`).
 *  Aucune URL ni fenêtre n'est ouverte ; les routes sont construites par leur NOM et
 *  des paramètres, jamais depuis une chaîne reçue (`Must`). Rien n'est stocké : ni API,
 *  ni `localStorage` — le tableau jetable disparaît au changement de route, à « Fermer »
 *  et au rechargement. */

/** Les destinations de l'énumération fermée (`UiNavigate.to`, `ui_module.sdd`). */
const DESTINATIONS: ReadonlySet<string> = new Set([
  'home',
  'project',
  'sandbox',
  'overview',
  'run',
  'dashboard',
  'settings',
]);

// --- État du module ---------------------------------------------------------------

/** Le tableau jetable courant : un seul, le dernier reçu (`Exposes`). */
const ephemeralDashboard = ref<DashboardView | null>(null);
/** La notification « Ouvert par l'assistant » est-elle affichée ? */
const assistantOpened = ref(false);
/** La route précédente — « Revenir » y retourne : la conversation qui a demandé
 *  l'ouverture (chaque écran a la sienne). */
let previousRoute: { name: RouteRecordName; params: RouteLocationNormalizedLoaded['params'] } | null = null;
/** Le routeur installé par la racine de l'application (`App.vue`). */
let installedRouter: Router | null = null;

/** Avertissement au journal du frontend, SANS le contenu de la charge (`Handles` :
 *  « un avertissement au journal du frontend sans le contenu »). Le logger partagé du
 *  frontend n'existe pas encore (cf. `registerServiceWorker.ts`) ; `console.warn` n'est
 *  pas `console.log` (Must de `frontend.sdd`) et ne remplace aucune sortie applicative. */
function avertir(message: string): void {
  console.warn(message);
}

// --- Installation -----------------------------------------------------------------

/** Installe le routeur de l'application — appelé une fois par la racine (`App.vue`) :
 *  `navigate` y pousse les destinations et le tableau jetable disparaît à chaque
 *  changement de route (`Handles`). Un routeur sans nom résolvable n'est jamais créé :
 *  seules des routes NOMMÉES de `router.ts` sont ciblées (`Must`). */
export function installUiActions(router: Router): void {
  installedRouter = router;
  router.beforeEach((to) => {
    // Disparition au changement de route (`Handles`) : déjà sur cette route, rien ne
    // change — le tableau jetable survive à une navigation dupliquée.
    if (to.fullPath !== router.currentRoute.value.fullPath) {
      ephemeralDashboard.value = null;
    }
    return true;
  });
}

// --- Tableau jetable (Exposes) ------------------------------------------------------

/** Le tableau jetable courant (un seul, le dernier reçu) et son retrait (`dismiss`).
 *  Rendu par l'écran de tableau à la place du sien (`DashboardScreen`) ; les autres
 *  écrans l'affichent dans `EphemeralOverlay`. Jamais stocké (`Handles`). */
export function useEphemeralDashboard(): {
  dashboard: Ref<DashboardView | null>;
  dismiss: () => void;
} {
  return { dashboard: ephemeralDashboard, dismiss };
}

function dismiss(): void {
  ephemeralDashboard.value = null;
}

// --- Saisie non enregistrée (Must) ---------------------------------------------------

/** Clé d'injection du déclarant de saisie non enregistrée (`uiActions.sdd`,
 *  Scenario « plusieurs écrans déclarent leur saisie ») : la racine fournit
 *  `declareUnsavedInput`, les composants agnostiques l'injectent. */
export const UNSAVED_INPUT_KEY = 'vanyline.unsavedInput';

/** Le port fourni sous `UNSAVED_INPUT_KEY` : appelé avec l'état de l'écran déclarant
 *  (« vrai » tant qu'une saisie n'est pas enregistrée), il rend la fonction de retrait. */
export type DeclarerSaisie = (estModifie: boolean) => () => void;

/** Un déclarant inscrit au registre : l'écran qui a une saisie non enregistrée. */
interface Declarant {
  modifie: boolean;
}

/** Le registre des déclarants : plusieurs écrans peuvent déclarer ; un `navigate`
 *  demande confirmation si AU MOINS UN répond vrai (`Must`). */
const declarants = new Set<Declarant>();

/** Déclare une saisie non enregistrée et rend la fonction de retrait (`Must`,
 *  `uiActions.sdd`) : tant qu'au moins un déclarant répond vrai, un `navigate`
 *  demande confirmation avant de quitter l'écran ; un refus annule la navigation.
 *  Le retrait retire l'entrée du déclarant (idempotent) ; un déclarant met son état
 *  à jour en retirant puis en redéclarant. Remplace `setUnsavedInput`. */
export function declareUnsavedInput(estModifie: boolean): () => void {
  const declarant: Declarant = { modifie: estModifie };
  declarants.add(declarant);
  return () => {
    declarants.delete(declarant);
  };
}

/** Au moins un déclarant répond-il vrai ? */
function saisieNonEnregistree(): boolean {
  for (const declarant of declarants) {
    if (declarant.modifie) return true;
  }
  return false;
}

// --- Notification « Ouvert par l'assistant » (Handles) ------------------------------

/** La notification « Ouvert par l'assistant » montée à la racine par `App.vue` :
 *  `opened` vaut vrai après une navigation demandée par l'agent ; « Revenir » retourne
 *  à la route précédente — la conversation qui a demandé l'ouverture. */
export function useAssistantNavigation(): { opened: Ref<boolean>; goBack: () => void } {
  return { opened: assistantOpened, goBack };
}

function goBack(): void {
  assistantOpened.value = false;
  const back = previousRoute;
  previousRoute = null;
  if (back === null || installedRouter === null) return;
  void installedRouter.push({ name: back.name, params: back.params });
}

// --- Point d'entrée (Exposes) -------------------------------------------------------

/** Point d'entrée appelé par `ContextChat` pour chaque événement d'hôte du flux EN
 *  DIRECT (`Exposes`) : `navigate` change d'écran, `dashboard.show` dépose le tableau
 *  jetable. Un `kind` inconnu ou une charge mal formée est ignoré, avec un avertissement
 *  au journal du frontend sans le contenu (`Handles`). Rien n'est rejoué depuis
 *  l'historique : le module n'agit que sur ce qu'il reçoit (`Must`). */
export function handleHostEvent(event: { kind: string; payload: unknown }): void {
  if (event.kind === 'navigate') {
    naviguer(event.payload);
  } else if (event.kind === 'dashboard.show') {
    afficherTableau(event.payload);
  } else if (event.kind !== 'todo_changed') {
    // `todo_changed` est un événement normal, traité ailleurs.
    avertir(`événement d'hôte inconnu ignoré : ${event.kind}`);
  }
}

// --- navigate ------------------------------------------------------------------------

function naviguer(payload: unknown): void {
  const router = installedRouter;
  if (router === null) {
    avertir('navigation ignorée : aucun routeur installé');
    return;
  }
  const charge = chargeNavigate(payload);
  const cible = charge === null ? null : destination(charge);
  if (cible === null) {
    avertir('charge « navigate » mal formée ignorée');
    return;
  }
  // Déjà sur cette route : rien (`Handles`).
  if (router.resolve(cible).fullPath === router.currentRoute.value.fullPath) return;
  // Un écran qui déclare une saisie non enregistrée demande confirmation ; un refus
  // annule la navigation (`Must`). Aucun déclarant vrai, ou tous retirés : navigation
  // directe.
  if (saisieNonEnregistree() && !window.confirm('Quitter l\'écran ? Une saisie n\'est pas enregistrée.')) {
    return;
  }
  const actuelle = router.currentRoute.value;
  if (actuelle.name !== null) {
    previousRoute = { name: actuelle.name, params: actuelle.params };
  }
  assistantOpened.value = true;
  void router.push(cible);
}

/** La charge `navigate` validée structurellement : un objet portant une destination de
 *  l'énumération fermée ; toute autre forme est mal formée (`Handles`). Le `to` reçu
 *  n'est jamais utilisé comme URL ni comme chemin : seule l'énumération ferme
 *  (`Must not`) est reconnue. */
function chargeNavigate(payload: unknown): UiNavigate | null {
  if (typeof payload !== 'object' || payload === null) return null;
  const objet = payload as {
    to?: unknown;
    project?: unknown;
    sandbox?: unknown;
    run?: unknown;
    dashboard?: unknown;
  };
  if (typeof objet.to !== 'string' || !DESTINATIONS.has(objet.to)) return null;
  return {
    to: objet.to as UiNavigate['to'],
    project: typeof objet.project === 'string' ? objet.project : undefined,
    sandbox: typeof objet.sandbox === 'string' ? objet.sandbox : undefined,
    run: typeof objet.run === 'number' ? objet.run : undefined,
    dashboard: typeof objet.dashboard === 'number' ? objet.dashboard : undefined,
  };
}

/** La destination de l'énumération vers la route NOMMÉE de `router.ts`
 *  (`Handles` : `sandbox` = IDE, `overview` = `sandbox-overview`). `null` quand la
 *  charge ne porte pas les paramètres que la destination exige. */
function destination(charge: UiNavigate): RouteLocationRaw | null {
  const projet = texte(charge.project);
  switch (charge.to) {
    case 'home':
      return { name: 'home' };
    case 'settings':
      return { name: 'settings' };
    case 'project':
      return projet === null ? null : { name: 'project', params: { projectName: projet } };
    case 'sandbox':
    case 'overview': {
      const sandbox = texte(charge.sandbox);
      if (projet === null || sandbox === null) return null;
      return {
        name: charge.to === 'sandbox' ? 'ide' : 'sandbox-overview',
        params: { projectName: projet, sandboxName: sandbox },
      };
    }
    case 'run': {
      const run = entier(charge.run);
      if (projet === null || run === null) return null;
      return { name: 'run', params: { projectName: projet, runId: run } };
    }
    case 'dashboard': {
      const tableau = entier(charge.dashboard);
      if (projet === null || tableau === null) return null;
      return { name: 'dashboard', params: { projectName: projet, dashboardId: tableau } };
    }
    default:
      return null;
  }
}

// --- dashboard.show --------------------------------------------------------------------

function afficherTableau(payload: unknown): void {
  const vue = chargeTableau(payload);
  if (vue === null) {
    avertir('charge « dashboard.show » mal formée ignorée');
    return;
  }
  // Un seul tableau jetable : le dernier reçu (`Exposes`).
  ephemeralDashboard.value = vue;
}

/** La charge de `dashboard.show` est un `DashboardDef` (`ui_module.sdd` : titre, grille,
 *  widgets) ; le rendu attend un `DashboardView` : définition sans identifiant, de genre
 *  éphémère. Toute forme hors là est mal formée (`Handles`). Le contenu n'est jamais
 *  journalisé. */
function chargeTableau(payload: unknown): DashboardView | null {
  if (typeof payload !== 'object' || payload === null) return null;
  const objet = payload as { title?: unknown; layout?: unknown; widgets?: unknown };
  const titre = texte(objet.title);
  if (titre === null) return null;
  const grille = objet.layout;
  if (typeof grille !== 'object' || grille === null) return null;
  const colonnes = entier((grille as { columns?: unknown }).columns);
  if (colonnes === null) return null;
  if (!Array.isArray(objet.widgets)) return null;
  const widgets: Widget[] = [];
  for (const brut of objet.widgets) {
    const widget = chargeWidget(brut);
    if (widget === null) return null;
    widgets.push(widget);
  }
  return {
    id: null,
    screen: 'ephemeral',
    kind: 'ephemeral',
    title: titre,
    layout: { columns: colonnes },
    widgets,
  };
}

function chargeWidget(brut: unknown): Widget | null {
  if (typeof brut !== 'object' || brut === null) return null;
  const objet = brut as Record<string, unknown>;
  const id = texte(objet.id);
  const type = texte(objet.type);
  const x = entier(objet.x);
  const y = entier(objet.y);
  const w = entier(objet.w);
  const h = entier(objet.h);
  if (id === null || type === null || x === null || y === null || w === null || h === null) {
    return null;
  }
  return { id, type, config: objet.config, x, y, w, h };
}

// --- Helpers ---------------------------------------------------------------------------

/** Chaîne non vide, sinon `null`. */
function texte(valeur: unknown): string | null {
  return typeof valeur === 'string' && valeur.length > 0 ? valeur : null;
}

/** Entier, sinon `null`. */
function entier(valeur: unknown): number | null {
  return typeof valeur === 'number' && Number.isInteger(valeur) ? valeur : null;
}