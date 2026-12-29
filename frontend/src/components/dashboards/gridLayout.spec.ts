import { describe, expect, it } from 'vitest';
import type { Widget } from '@vanyline/protocol';
import { MAX_WIDGETS, add, addAt, move, remove, resize } from './gridLayout';

// Scenarios de DashboardGridEditor.sdd, tâche `gridLayout.ts` (placement pur) :
// les fonctions `move`, `resize`, `add`, `remove`. Les scenarios « annuler un
// geste » et « au clavier » lient gestes et touches dans le composant
// (DashboardGridEditor.vue, tâche suivante) ; on verrouille ici ce que les
// fonctions pures leur doivent : une entrée JAMAIS mutée (le composant peut
// garder la même référence comme instantané `Échap`) et les primitives
// ±1 case des flèches. Bornes et cascade : `Handles` de la spec
// (`x` ≥ 0, `w` de 1 à 12, `x + w` ≤ 12, `y` ≥ 0, `h` ≥ 1, 24 tuiles au
// plus ; les tuiles recouvertes descendent sous la tuile manipulée, en
// cascade, sans remontée des autres).

function tuile(id: string, champs: Partial<Widget> = {}): Widget {
  return { id, type: 'markdown', config: {}, x: 0, y: 0, w: 6, h: 2, ...champs };
}

function chevauchent(a: Widget, b: Widget): boolean {
  return a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
}

function congelProfond<T>(valeur: T): T {
  if (valeur !== null && typeof valeur === 'object') {
    for (const item of Object.values(valeur as Record<string, unknown>)) congelProfond(item);
    Object.freeze(valeur);
  }
  return valeur;
}

describe('gridLayout', () => {
  it('Scenario: déplacer — la tuile glissée prend la place, la recouverte descend sous elle, aucune ne chevauche', () => {
    const a = tuile('a', { x: 0, y: 0, w: 6, h: 2 });
    const b = tuile('b', { x: 6, y: 0, w: 6, h: 2 });
    const avant = [a, b];
    const apres = move(avant, 'a', 6, 0);
    expect(apres).not.toBe(avant);
    expect(apres.map((t) => ({ id: t.id, x: t.x, y: t.y }))).toEqual([
      { id: 'a', x: 6, y: 0 },
      { id: 'b', x: 6, y: 2 },
    ]);
    expect(chevauchent(apres[0], apres[1])).toBe(false);
    // La descendue reprend sa taille et ses autres champs tels quels.
    expect(apres[1]).toMatchObject({ id: 'b', x: 6, y: 2, w: 6, h: 2, type: 'markdown' });
  });

  it('Scenario: redimensionner dans les bornes — élargie au-delà du bord droit, `w` reste 4 ; réduite au-delà de zéro, `w` vaut 1', () => {
    const widgets = [tuile('a', { x: 8, y: 0, w: 4, h: 2 })];
    // x 8 + w demandé 8 > 12 : la place demandée est bornée par `x + w` ≤ 12.
    expect(resize(widgets, 'a', 8, 2)[0]).toMatchObject({ x: 8, y: 0, w: 4, h: 2 });
    expect(resize(widgets, 'a', 12, 2)[0]).toMatchObject({ w: 4 });
    // Réduite au-delà de zéro : `w` vaut 1, jamais 0.
    expect(resize(widgets, 'a', 0, 2)[0]).toMatchObject({ w: 1 });
    expect(resize(widgets, 'a', -5, 2)[0]).toMatchObject({ w: 1 });
    // `h` ≥ 1 de même.
    expect(resize(widgets, 'a', 3, 0)[0]).toMatchObject({ w: 3, h: 1 });
    expect(resize(widgets, 'a', 3, -2)[0]).toMatchObject({ h: 1 });
  });

  it("Scenario: au clavier — les flèches décalent d'une case, `Maj`+flèches d'une ligne (primitives pures ; les liaisons claviers appartiennent au composant)", () => {
    const widgets = [tuile('a', { x: 2, y: 3, w: 6, h: 2 })];
    // Flèche `→` : `move` décale `x` d'une case, sans toucher au reste.
    const deplacee = move(widgets, 'a', 3, 3);
    expect(deplacee[0]).toMatchObject({ x: 3, y: 3, w: 6, h: 2 });
    // `Maj`+`↓` : `resize` agrandit `h` d'une ligne.
    const agrandie = resize(widgets, 'a', 6, 3);
    expect(agrandie[0]).toMatchObject({ x: 2, y: 3, w: 6, h: 3 });
  });

  it("Scenario: ajouter et retirer — à 24 tuiles l'ajout ne fait rien ; après un retrait, il est de nouveau possible", () => {
    const pleins = Array.from({ length: MAX_WIDGETS }, (_, i) => tuile(`w${i}`, { y: i * 2 }));
    expect(pleins).toHaveLength(24);
    // Borné : pas de 25e tuile, le tableau est rendu tel quel.
    expect(add(pleins, 'markdown')).toBe(pleins);
    // Après un retrait, l'ajout est de nouveau possible.
    const libres = remove(pleins, 'w0');
    expect(libres).toHaveLength(MAX_WIDGETS - 1);
    const ajoutee = add(libres, 'code-health');
    expect(ajoutee).toHaveLength(MAX_WIDGETS);
    expect(ajoutee[ajoutee.length - 1]).toMatchObject({ type: 'code-health' });
  });

  it('add — la tuile arrive sous les autres : `x` 0, `w` 6, `h` 2, `config` {}, identifiant neuf et unique', () => {
    const a = tuile('a', { x: 0, y: 0, w: 6, h: 2 });
    const b = tuile('b', { x: 6, y: 4, w: 6, h: 4 });
    const widgets = [a, b];
    const apres = add(widgets, 'markdown');
    expect(apres).toHaveLength(3);
    const nouveau = apres[2];
    // Sous les autres : sous le bord bas de la plus basse (4 + 4 = 8).
    expect(nouveau).toMatchObject({ x: 0, y: 8, w: 6, h: 2, config: {}, type: 'markdown' });
    expect(nouveau.id).not.toBe('a');
    expect(nouveau.id).not.toBe('b');
    // Deux ajouts consécutifs : identifiants distincts.
    const deux = add(apres, 'markdown');
    expect(deux[3].id).not.toBe(deux[2].id);
    // Tableau vide : la tuile arrive en 0, 0.
    expect(add([], 'bar')[0]).toMatchObject({ x: 0, y: 0, w: 6, h: 2, config: {}, type: 'bar' });
    // Les tuiles existantes sont reprises telles quelles.
    expect(apres[0]).toEqual(a);
    expect(apres[1]).toEqual(b);
  });

  it('remove — retire la tuile et reprend les autres telles quelles ; un id inconnu laisse le tableau tel quel', () => {
    const a = tuile('a', { x: 0, y: 0 });
    const b = tuile('b', { x: 6, y: 0, type: 'bar', config: { series: [1] } });
    const avant = [a, b];
    const apres = remove(avant, 'a');
    expect(apres).toHaveLength(1);
    expect(apres[0]).toEqual(b);
    expect(remove(avant, 'inconnu')).toBe(avant);
  });

  it("Must — l'entrée n'est jamais mutée : le composant peut garder la même référence comme instantané « Échap » (Scenario: annuler un geste)", () => {
    const widgets = [
      tuile('a', { x: 0, y: 0, w: 6, h: 2 }),
      tuile('b', { x: 6, y: 0, w: 6, h: 2, config: { titre: 'B' } }),
    ];
    const avant = structuredClone(widgets);
    congelProfond(widgets);
    // Une mutation de l'entrée sur un objet gelé lèverait (mode strict).
    expect(() => move(widgets, 'a', 6, 0)).not.toThrow();
    expect(() => resize(widgets, 'b', 2, 1)).not.toThrow();
    expect(() => add(widgets, 'markdown')).not.toThrow();
    expect(() => remove(widgets, 'a')).not.toThrow();
    expect(widgets).toEqual(avant);
  });

  it('Must — seule la géométrie change : `id`, `type` et `config` sont repris tels quels', () => {
    const b = tuile('b', { x: 6, y: 0, w: 6, h: 2, type: 'bar', config: { series: [1, 2] } });
    const deplacee = move([b], 'b', 2, 1)[0];
    expect(deplacee).toMatchObject({ id: 'b', type: 'bar', config: { series: [1, 2] }, x: 2, y: 1, w: 6, h: 2 });
    const redimensionnee = resize([b], 'b', 3, 5)[0];
    expect(redimensionnee).toMatchObject({ id: 'b', type: 'bar', config: { series: [1, 2] }, x: 6, y: 0, w: 3, h: 5 });
  });

  it('chevauchement — les tuiles recouvertes descendent sous la tuile manipulée, en cascade ; les autres ne sont jamais relevées', () => {
    const a = tuile('a', { x: 0, y: 0, w: 6, h: 2 });
    const b = tuile('b', { x: 0, y: 4, w: 6, h: 2 });
    const c = tuile('c', { x: 0, y: 6, w: 6, h: 2 });
    const d = tuile('d', { x: 6, y: 10, w: 6, h: 2 });
    const avant = [a, b, c, d];
    // `a` glissée sur `b` : `b` descend sous `a`, `c` (recouverte par la
    // descente de `b`) descend sous `b` ; `d`, sans lien, reste en place.
    const apres = move(avant, 'a', 0, 4);
    expect(apres.map((t) => ({ id: t.id, x: t.x, y: t.y }))).toEqual([
      { id: 'a', x: 0, y: 4 },
      { id: 'b', x: 0, y: 6 },
      { id: 'c', x: 0, y: 8 },
      { id: 'd', x: 6, y: 10 },
    ]);
    for (let i = 0; i < apres.length; i++) {
      for (let j = i + 1; j < apres.length; j++) {
        expect(chevauchent(apres[i], apres[j]), `chevauchement ${i}/${j}`).toBe(false);
      }
    }
  });

  it('bornes — `x` ≥ 0, `x + w` ≤ 12, `y` ≥ 0 : la place demandée est bornée', () => {
    const a = tuile('a', { x: 0, y: 0, w: 6, h: 2 });
    expect(move([a], 'a', -3, -2)[0]).toMatchObject({ x: 0, y: 0 });
    const etroite = tuile('b', { x: 0, y: 0, w: 2, h: 1 });
    expect(move([etroite], 'b', 11, 0)[0]).toMatchObject({ x: 10 });
    expect(resize([a], 'a', 13, 2)[0]).toMatchObject({ w: 12 });
  });

  it('un id inconnu ne change rien : `move`, `resize` et `remove` rendent le tableau tel quel', () => {
    const widgets = [tuile('a', { x: 0, y: 0 })];
    expect(move(widgets, 'inconnu', 3, 1)).toBe(widgets);
    expect(resize(widgets, 'inconnu', 2, 2)).toBe(widgets);
    expect(remove(widgets, 'inconnu')).toBe(widgets);
  });

  // Tâche « ajout par glisser » — Scenario « glisser un type sur la grille »
  // (DashboardGridEditor.sdd, `Handles`) : la nouvelle fonction pure `addAt` pose
  // une tuile neuve à la case visée (`w` 6, `h` 2, `config` {}, identifiant neuf
  // et unique, place ramenée dans les bornes) ; les tuiles recouvertes descendent.
  it('Scenario: glisser un type sur la grille — addAt pose la tuile à la case visée, la recouverte descend', () => {
    const a = tuile('a', { x: 0, y: 0, w: 6, h: 2 });
    const avant = [a];
    const apres = addAt(avant, 'pie', 0, 0);
    expect(apres).toHaveLength(2);
    const nouvelle = apres[1];
    expect(nouvelle).toMatchObject({ type: 'pie', x: 0, y: 0, w: 6, h: 2, config: {} });
    expect(nouvelle.id).not.toBe('a');
    expect(nouvelle.id).toBeTruthy();
    // L'ancienne descend sous elle, aucune ne chevauche.
    expect(apres[0]).toMatchObject({ id: 'a', x: 0, y: 2 });
    expect(chevauchent(apres[0], nouvelle)).toBe(false);
    // Les tuiles existantes sont reprises telles quelles (hors descente de cascade).
    expect(apres[0]).toEqual({ ...a, y: 2 });
  });

  it('addAt — la place visée est ramenée dans les bornes : `x` + 6 ≤ 12, `y` ≥ 0', () => {
    const a = tuile('a', { x: 0, y: 0, w: 6, h: 2 });
    // Colonne visée au-delà du bord droit : `x` vaut 6 (12 − 6), jamais plus.
    const droite = addAt([a], 'bar', 11, 0);
    expect(droite[1]).toMatchObject({ x: 6, y: 0, w: 6, h: 2 });
    // Colonne et ligne négatives ramenées à 0.
    const negatif = addAt([a], 'bar', -3, -2);
    expect(negatif[1]).toMatchObject({ x: 0, y: 0 });
    // Ligne visée sous une tuile existante : la tuile posée garde sa place demandée,
    // la recouverte descend en cascade (comme `move`).
    const b = tuile('b', { x: 0, y: 2, w: 6, h: 2 });
    const sous = addAt([a, b], 'pie', 0, 2);
    expect(sous[2]).toMatchObject({ type: 'pie', x: 0, y: 2 });
    expect(sous[1]).toMatchObject({ id: 'b', y: 4 });
    for (let i = 0; i < sous.length; i += 1) {
      for (let j = i + 1; j < sous.length; j += 1) {
        expect(chevauchent(sous[i], sous[j]), `chevauchement ${i}/${j}`).toBe(false);
      }
    }
  });

  it('addAt — à 24 tuiles l\'ajout est borné : le tableau est rendu tel quel', () => {
    const pleins = Array.from({ length: MAX_WIDGETS }, (_, i) => tuile(`w${i}`, { y: i * 2 }));
    expect(addAt(pleins, 'markdown', 0, 0)).toBe(pleins);
  });

  it('addAt — Must : l\'entrée n\'est jamais mutée ; seule la géométrie des recouvertes change', () => {
    const a = tuile('a', { x: 0, y: 0, w: 6, h: 2, type: 'bar', config: { series: [1, 2] } });
    const avant = structuredClone([a]);
    congelProfond([a]);
    expect(() => addAt([a], 'pie', 0, 0)).not.toThrow();
    expect([a]).toEqual(avant);
    // La tuile posée reprend `type` et `config` tels quels ; les autres ne changent
    // que de `y` (descente de cascade).
    const apres = addAt([a], 'pie', 3, 0);
    expect(apres[1]).toMatchObject({ type: 'pie', config: {}, x: 3, y: 0, w: 6, h: 2 });
    expect(apres[0]).toEqual({ ...a, y: 2 });
  });
});