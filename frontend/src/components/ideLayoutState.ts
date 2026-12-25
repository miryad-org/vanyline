/**
 * Disposition de l'IDE : persistance et bornes (spec `ide.sdd`, sections
 * « Persistance (ideLayoutState.ts) », « le centre jamais sous 320 px » et
 * Scenarios `ancien_format_ignore`, `separateur_clavier_et_souris`).
 *
 * TypeScript pur, sans Vue ni DOM au-delà de `localStorage` : la logique de
 * bornes est testable seule, les composants (`IdeSplitter`, `IdeLayout`)
 * s'en content en appelant ces fonctions.
 */

/** État mémorisé de la disposition : une barre latérale (largeur, onglet
 *  actif, repli) et un panneau inférieur (hauteur, onglet actif, repli). */
export interface IdeLayoutState {
  version: 2;
  sidebar: { width: number; tab: IdeSidebarTab; collapsed: boolean };
  bottom: { height: number; tab: 'terminal'; collapsed: boolean };
}

/** Onglets de la barre latérale (ide.sdd 0.1.1) : « Fichiers », « Git » puis —
 *  pour le projet de la sandbox, absents sans projet connu — « Workflows »,
 *  « Artefacts », « Flux » et « Mémoire ». */
export type IdeSidebarTab = 'files' | 'git' | 'workflows' | 'artifacts' | 'feed' | 'memory';

/** Onglets du panneau inférieur : les terminaux seuls (ide.sdd 0.1.1 —
 *  l'onglet « Workflows » a été retiré ; les workflows vivent dans la barre
 *  d'activité). */
export type IdeBottomTab = 'terminal';

/** Barre latérale : 160–480 px, défaut 260. */
export const SIDEBAR_MIN = 160;
export const SIDEBAR_MAX = 480;
/** Panneau inférieur : 120 px minimum, 70 % de la hauteur du centre au
 *  maximum, défaut 240. */
export const BOTTOM_MIN = 120;
export const BOTTOM_MAX_FRACTION = 0.7;
/** La zone centrale ne descend jamais sous 320 px de large. */
export const CENTER_MIN_WIDTH = 320;
/** Pas de réglage des séparateurs aux flèches. */
export const ARROW_STEP = 16;
/** Largeur de la barre d'activité (icônes), réservée entre la barre latérale
 *  et le centre. */
export const ACTIVITY_BAR_WIDTH = 48;

/** Maximum dynamique de la barre latérale pour un viewport et une largeur
 *  réservée à droite (colonne d'assistant) : `min(SIDEBAR_MAX, viewport −
 *  barre d'activité − réservé − CENTER_MIN_WIDTH)`, jamais sous `SIDEBAR_MIN`
 *  (contrat ide.sdd « le centre jamais sous 320 px », tâche F4). */
export function sidebarMax(viewportWidth: number, reservedRight: number): number {
  const raw = viewportWidth - ACTIVITY_BAR_WIDTH - reservedRight - CENTER_MIN_WIDTH;
  return Math.max(SIDEBAR_MIN, Math.min(SIDEBAR_MAX, raw));
}

/** Disposition par défaut : sidebar 260 px / Fichiers / dépliée ; bottom
 *  240 px / Terminal / déplié. */
export const LAYOUT_DEFAULT: IdeLayoutState = {
  version: 2,
  sidebar: { width: 260, tab: 'files', collapsed: false },
  bottom: { height: 240, tab: 'terminal', collapsed: false },
};

/** Une clé par sandbox — deux sandboxes peuvent légitimement avoir des
 *  dispositions différentes. */
export function layoutStorageKey(sandbox: string): string {
  return `vanyline.ide.layout.${sandbox}`;
}

/** Borne une largeur de barre latérale : 160 px minimum et le maximum
 *  dynamique `sidebarMax`, qui laisse au centre ses `CENTER_MIN_WIDTH` px
 *  même quand l'assistant occupe une partie de la viewport. */
export function clampSidebar(width: number, viewportWidth: number, assistantWidth: number): number {
  return Math.min(Math.max(width, SIDEBAR_MIN), sidebarMax(viewportWidth, assistantWidth));
}

/** Borne une hauteur de panneau inférieur : 120 px à 70 % de la hauteur du
 *  centre (le minimum l'emporte si 70 % du centre vaut moins que 120). */
export function clampBottom(height: number, centerHeight: number): number {
  const max = Math.max(BOTTOM_MAX_FRACTION * centerHeight, BOTTOM_MIN);
  return Math.min(Math.max(height, BOTTOM_MIN), max);
}

function isFiniteNumber(value: unknown): value is number {
  return typeof value === 'number' && Number.isFinite(value);
}

/** Onglets de barre latérale valides à la lecture (persistance). */
const SIDEBAR_TABS: readonly IdeSidebarTab[] = [
  'files',
  'git',
  'workflows',
  'artifacts',
  'feed',
  'memory',
];

function isSidebarTab(value: unknown): value is IdeSidebarTab {
  return SIDEBAR_TABS.some((tab) => tab === value);
}

/** Copie profonde de la disposition par défaut — l'appelant peut la modifier
 *  sans abîmer la constante. */
function defaultLayout(): IdeLayoutState {
  return {
    version: LAYOUT_DEFAULT.version,
    sidebar: { ...LAYOUT_DEFAULT.sidebar },
    bottom: { ...LAYOUT_DEFAULT.bottom },
  };
}

/** Interprète le JSON stocké : `null` si absent, illisible, de version
 *  inconnue (dont l'ancien format, à clés `grid`/`panels`), à onglet
 *  inconnu ou à nombre non fini / hors bornes. Exception : une disposition
 *  0.1.0 à `bottom.tab: 'workflows'` est convertie (Scenario
 *  « disposition enregistrée par la 0.1.0 »). N'émet AUCUN message en
 *  console : un layout corrompu retombe en silence sur le défaut. */
function parseState(raw: string): IdeLayoutState | null {
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    return null;
  }
  if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) return null;
  const record = parsed as Record<string, unknown>;
  if (record.version !== 2) return null;

  const { sidebar, bottom } = record;
  if (typeof sidebar !== 'object' || sidebar === null) return null;
  if (typeof bottom !== 'object' || bottom === null) return null;
  const side = sidebar as Record<string, unknown>;
  const below = bottom as Record<string, unknown>;

  // Onglets de la barre : seuls les onglets connus (ide.sdd 0.1.1) sont
  // acceptés ; un état mémorisé avec un onglet inconnu est illisible.
  if (!isSidebarTab(side.tab)) return null;
  // Le panneau inférieur est terminé au terminal seul (ide.sdd 0.1.1) :
  // l'onglet « Workflows » a été retiré. Une disposition mémorisée par la
  // 0.1.0 avec `bottom.tab: 'workflows'` est CONVERTIE (Scenario
  // « disposition enregistrée par la 0.1.0 ») : largeurs et replis
  // conservés, seul l'onglet du bas retombe sur le terminal. Tout autre
  // onglet du bas inconnu invalide l'état — il retombe sur le défaut, comme
  // tout état illisible.
  if (below.tab !== 'terminal' && below.tab !== 'workflows') return null;
  if (!isFiniteNumber(side.width) || side.width < SIDEBAR_MIN || side.width > SIDEBAR_MAX) {
    return null;
  }
  if (!isFiniteNumber(below.height) || below.height < BOTTOM_MIN) return null;
  if (typeof side.collapsed !== 'boolean' || typeof below.collapsed !== 'boolean') return null;

  return {
    version: 2,
    sidebar: { width: side.width, tab: side.tab, collapsed: side.collapsed },
    // `below.tab` vaut `'terminal'` (conservé) ou `'workflows'` (disposition
    // 0.1.0, convertie) : le panneau inférieur ne porte que le terminal.
    bottom: { height: below.height, tab: 'terminal', collapsed: below.collapsed },
  };
}

/** Lit la disposition d'une sandbox. Toute anomalie (valeur absente, JSON
 *  illisible, version ≠ 2, onglet inconnu, nombre non fini ou hors bornes,
 *  stockage qui lève) vaut la disposition par défaut — jamais d'exception,
 *  jamais d'écriture en console. */
export function loadLayout(sandbox: string): IdeLayoutState {
  let raw: string | null;
  try {
    raw = localStorage.getItem(layoutStorageKey(sandbox));
  } catch {
    return defaultLayout();
  }
  if (raw === null) return defaultLayout();
  return parseState(raw) ?? defaultLayout();
}

/** Mémorise la disposition d'une sandbox. Silencieux si le stockage refuse
 *  (quota, mode privé) : la persistance est un confort, pas un contrat. */
export function saveLayout(sandbox: string, state: IdeLayoutState): void {
  try {
    localStorage.setItem(layoutStorageKey(sandbox), JSON.stringify(state));
  } catch {
    // Volontairement silencieux (contrat : jamais d'erreur visible).
  }
}

/** Anti-rebond : les redimensionnements se déclenchent à chaque frame pendant
 *  un drag — écrire à chaque frame serait un gaspillage sans intérêt pour de
 *  la persistance. */
export function debounce<Args extends unknown[]>(
  fn: (...args: Args) => void,
  delayMs: number,
): (...args: Args) => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  return (...args: Args) => {
    clearTimeout(timer);
    timer = setTimeout(() => fn(...args), delayMs);
  };
}