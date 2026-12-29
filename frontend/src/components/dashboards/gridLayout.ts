import type { Widget } from '@vanyline/protocol';

// Placement pur de l'éditeur de tableau (`DashboardGridEditor.sdd`, `Exposes` et
// `Handles`) : `move`, `resize`, `add`, `addAt`, `remove`. Aucune donnée, aucun API, aucun
// composant ; les fonctions ne mutent jamais leur entrée (le composant peut
// garder la même référence comme instantané « Échap ») et ne modifient d'un
// widget que `x`, `y`, `w`, `h` (`Must`) : les autres propriétés sont reprises
// telles quelles.

/** Nombre de colonnes de la grille d'édition (`Handles` : grille de 12 colonnes). */
export const GRID_COLUMNS = 12;

/** Nombre maximal de tuiles d'un tableau (`Handles` : 24 tuiles au plus). */
export const MAX_WIDGETS = 24;

/** Largeur par défaut d'une tuile ajoutée (`Handles` : `x` 0, `w` 6, `h` 2). */
const LARGEUR_PAR_DEFAUT = 6;

/** Hauteur par défaut d'une tuile ajoutée (`Handles`). */
const HAUTEUR_PAR_DEFAUT = 2;

/** Intersection rectangulaire de deux tuiles : les colonnes et les lignes sont des intervalles semi-ouverts. */
function chevauchent(a: Widget, b: Widget): boolean {
  return a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
}

/**
 * Cascade du chevauchement (`Handles`) : la tuile manipulée — déjà placée dans
 * `copies` — garde la place demandée ; les tuiles qu'elle recouvre descendent
 * directement sous elle, et celles sur lesquelles elles tombent descendent à
 * leur tour (en cascade). Aucune tuile sans lien avec la cascade n'est déplacée
 * et aucune n'est jamais remontée.
 *
 * `copies` est une copie de `widgets` (l'entrée n'est jamais mutée). Les tuiles
 * sont posées en file : d'abord les recouvertes, triées par `y` puis `x`, puis
 * celles recouvertes par chaque tuile descendue. Une tuile est posée au plus
 * une fois, à la maison qu'on lui demande, descendue sous toute tuile déjà
 * posée qu'elle chevaucherait : chaque descente strictement augmente son `y`,
 * donc la pose se termine toujours.
 */
function cascade(copies: Widget[], manipulee: Widget): void {
  const placees = new Set<string>([manipulee.id]);
  /** Tuile à poser et `y` auquel on la lui demande (directement sous la tuile qui la recouvre). */
  const attente: Array<{ tuile: Widget; maison: number }> = copies
    .filter((t) => t.id !== manipulee.id && chevauchent(t, manipulee))
    .sort((a, b) => a.y - b.y || a.x - b.x)
    .map((tuile) => ({ tuile, maison: manipulee.y + manipulee.h }));
  while (attente.length > 0) {
    const suivant = attente.shift();
    if (suivant === undefined) break;
    const { tuile, maison } = suivant;
    if (placees.has(tuile.id)) continue;
    // La maison demandée, descendue sous toute tuile déjà posée chevauchée.
    let y = maison;
    for (;;) {
      const conflit = copies.find(
        (p) => p.id !== tuile.id && placees.has(p.id) && chevauchent({ ...tuile, y }, p),
      );
      if (conflit === undefined) break;
      y = conflit.y + conflit.h;
    }
    tuile.y = y;
    placees.add(tuile.id);
    // Cascade : les tuiles recouvertes par la descendue tombent sous elle.
    const recouvertes = copies
      .filter((u) => u.id !== tuile.id && !placees.has(u.id) && chevauchent(tuile, u))
      .sort((a, b) => a.y - b.y || a.x - b.x);
    for (const u of recouvertes) attente.push({ tuile: u, maison: tuile.y + tuile.h });
  }
}

/** Copie chaque tuile : le tableau rendu ne partage aucun objet avec l'entrée. */
function copier(widgets: Widget[]): Widget[] {
  return widgets.map((t) => ({ ...t }));
}

/**
 * Déplace la tuile `id` à la place `(x, y)`, bornée sur la grille (`Handles` :
 * `x` ≥ 0, `x + w` ≤ 12, `y` ≥ 0) ; les tuiles recouvées descendent en cascade.
 * Un `id` inconnu rend le tableau tel quel.
 */
export function move(widgets: Widget[], id: string, x: number, y: number): Widget[] {
  const index = widgets.findIndex((t) => t.id === id);
  if (index === -1) return widgets;
  const copies = copier(widgets);
  const cible = copies[index];
  cible.x = Math.min(Math.max(x, 0), GRID_COLUMNS - cible.w);
  cible.y = Math.max(y, 0);
  cascade(copies, cible);
  return copies;
}

/**
 * Redimensionne la tuile `id` à `(w, h)`, borné sur la grille (`Handles` : `w`
 * de 1 à 12 avec `x + w` ≤ 12, `h` ≥ 1) ; les tuiles recouvertes par l'agrandissement
 * descendent en cascade. Un `id` inconnu rend le tableau tel quel.
 */
export function resize(widgets: Widget[], id: string, w: number, h: number): Widget[] {
  const index = widgets.findIndex((t) => t.id === id);
  if (index === -1) return widgets;
  const copies = copier(widgets);
  const cible = copies[index];
  cible.w = Math.min(Math.max(w, 1), GRID_COLUMNS - cible.x);
  cible.h = Math.max(h, 1);
  cascade(copies, cible);
  return copies;
}

/**
 * Ajoute une tuile `type` sous les autres (`Handles` : `x` 0, `w` 6, `h` 2,
 * `config` {}, `y` sous le bord bas de la plus basse, identifiant neuf et
 * unique). À 24 tuiles, l'ajout est borné (`Handles`) : le tableau est rendu
 * tel quel, sans nouvelle tuile.
 */
export function add(widgets: Widget[], type: string): Widget[] {
  if (widgets.length >= MAX_WIDGETS) return widgets;
  const bordBas = widgets.reduce((bas, t) => Math.max(bas, t.y + t.h), 0);
  const existants = new Set(widgets.map((t) => t.id));
  let id = crypto.randomUUID();
  while (existants.has(id)) id = crypto.randomUUID();
  return [...widgets, { id, type, config: {}, x: 0, y: bordBas, w: LARGEUR_PAR_DEFAUT, h: HAUTEUR_PAR_DEFAUT }];
}

/**
 * Ajoute une tuile `type` à la case visée `(x, y)` (`Handles` « Ajouter par
 * glisser ») : `w` 6, `h` 2, `config` {}, identifiant neuf et unique, place
 * ramenée dans les bornes (`x` ≥ 0, `x + w` ≤ 12, `y` ≥ 0) ; les tuiles
 * recouvertes descendent en cascade. À 24 tuiles, l'ajout est borné (`Handles`) :
 * le tableau est rendu tel quel, sans nouvelle tuile.
 */
export function addAt(widgets: Widget[], type: string, x: number, y: number): Widget[] {
  if (widgets.length >= MAX_WIDGETS) return widgets;
  const existants = new Set(widgets.map((t) => t.id));
  let id = crypto.randomUUID();
  while (existants.has(id)) id = crypto.randomUUID();
  const copies = copier(widgets);
  const nouvelle: Widget = {
    id,
    type,
    config: {},
    x: Math.min(Math.max(x, 0), GRID_COLUMNS - LARGEUR_PAR_DEFAUT),
    y: Math.max(y, 0),
    w: LARGEUR_PAR_DEFAUT,
    h: HAUTEUR_PAR_DEFAUT,
  };
  copies.push(nouvelle);
  cascade(copies, nouvelle);
  return copies;
}

/**
 * Retire la tuile `id` ; les autres tuiles sont reprises telles quelles. Un
 * `id` inconnu rend le tableau tel quel.
 */
export function remove(widgets: Widget[], id: string): Widget[] {
  const index = widgets.findIndex((t) => t.id === id);
  if (index === -1) return widgets;
  return widgets.filter((t) => t.id !== id);
}