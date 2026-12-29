import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { mount } from '@vue/test-utils';
import { nextTick } from 'vue';
import { describe, expect, it } from 'vitest';
import type { Widget } from '@vanyline/protocol';
import DashboardGridEditor from './DashboardGridEditor.vue';
import { MAX_WIDGETS } from './gridLayout';

// Scenarios de DashboardGridEditor.sdd, tâche « DashboardGridEditor.vue : gestes à la
// souris, au doigt et au clavier, ajout, retrait, config ; tests d'abord ». Le glisser
// est piloté par des événements pointeur (souris ET tactile : même canal) ; la
// vérification dans un vrai navigateur reste la tâche suivante de la spec (jsdom ne
// prouve pas le glisser rendu). La géométrie du geste : une colonne = largeur de la
// grille / 12 (stubée à 1200 px → 100 px), une rangée = 96 px (`Handles`).

function tuile(id: string, champs: Partial<Widget> = {}): Widget {
  return { id, type: 'markdown', config: {}, x: 0, y: 0, w: 6, h: 2, ...champs };
}

/** Événement pointeur : `MouseEvent` porte `clientX`/`clientY` et déclenche les
 *  écouteurs `pointerdown`/`pointermove`/`pointerup` (jsdom n'a pas de constructeur
 *  `PointerEvent` fiable). */
function pointer(type: string, x: number, y: number): Event {
  return new MouseEvent(type, { bubbles: true, cancelable: true, clientX: x, clientY: y });
}

function key(type: string, init: KeyboardEventInit = {}): KeyboardEvent {
  return new KeyboardEvent(type, { bubbles: true, cancelable: true, ...init });
}

function chevauchent(a: Widget, b: Widget): boolean {
  return a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
}

function editor(widgets: Widget[]) {
  const wrapper = mount(DashboardGridEditor, { props: { widgets } });
  // jsdom ne fait pas de mise en page : la largeur de la grille est stubée pour que
  // le geste traduise les pixels en colonnes (1200 px / 12 = 100 px par colonne).
  const surface = wrapper.get('[data-test="grid-surface"]').element;
  Object.defineProperty(surface, 'clientWidth', { value: 1200, configurable: true });
  return wrapper;
}

function tile(wrapper: ReturnType<typeof editor>, id: string) {
  return wrapper.get(`[data-test="grid-tile"][data-widget-id="${id}"]`);
}

/** Élément HTML d'une tuile (typage : `.element` est un `VueNode`). */
function tileEl(wrapper: ReturnType<typeof editor>, id: string): HTMLElement {
  return tile(wrapper, id).element as HTMLElement;
}

function head(wrapper: ReturnType<typeof editor>, id: string): Element {
  return tile(wrapper, id).get('[data-test="grid-tile-head"]').element;
}

function handle(wrapper: ReturnType<typeof editor>, id: string): Element {
  return tile(wrapper, id).get('[data-test="grid-tile-resize"]').element;
}

/** Sélection : appui sur le corps de la tuile (l'en-tête, lui, lance un geste). */
async function selectTile(wrapper: ReturnType<typeof editor>, id: string): Promise<void> {
  tile(wrapper, id).element.dispatchEvent(pointer('pointerdown', 100, 100));
  await nextTick();
}

function pressed(wrapper: ReturnType<typeof editor>): Widget[][] {
  const emitted = wrapper.emitted('update:widgets');
  expect(emitted, 'au moins un update:widgets').toBeTruthy();
  return emitted!.map((call) => call[0] as Widget[]);
}

describe('DashboardGridEditor', () => {
  it('Scenario: déplacer — la tuile glissée prend la place, la recouverte descend sous elle, aucune ne chevauche', () => {
    const a = tuile('a', { x: 0, y: 0, w: 6, h: 2 });
    const b = tuile('b', { x: 6, y: 0, w: 6, h: 2, config: { titre: 'B' } });
    const wrapper = editor([a, b]);
    // Glisser l'en-tête de `a` de 6 colonnes à droite (600 px), même rangée.
    head(wrapper, 'a').dispatchEvent(pointer('pointerdown', 100, 50));
    window.dispatchEvent(pointer('pointermove', 700, 50));
    window.dispatchEvent(pointer('pointerup', 700, 50));
    const emits = pressed(wrapper);
    expect(emits).toHaveLength(1);
    const apres = emits[0];
    expect(apres.map((t) => ({ id: t.id, x: t.x, y: t.y }))).toEqual([
      { id: 'a', x: 6, y: 0 },
      { id: 'b', x: 6, y: 2 },
    ]);
    expect(chevauchent(apres[0], apres[1])).toBe(false);
    // Must : seule la géométrie change — `id`, `type` et `config` sont repris tels quels.
    expect(apres[0]).toMatchObject({ id: 'a', type: 'markdown', config: {} });
    expect(apres[1]).toMatchObject({ id: 'b', type: 'markdown', config: { titre: 'B' } });
  });

  it('Scenario: redimensionner dans les bornes — élargie au-delà du bord droit, `w` reste 4 (rien ne change, rien n\'émet) ; réduite au-delà de zéro, `w` vaut 1', () => {
    const a = tuile('a', { x: 8, y: 0, w: 4, h: 2 });
    const wrapper = editor([a]);
    // Poignée du coin bas droit : +10 colonnes demandées (x 8 + 14 > 12) → `w` reste 4.
    // Le rendu final du geste est identique aux tuiles d'origine : le geste ne change
    // rien, il n'émet rien (`Handles` : « un geste qui ne change rien n'émet rien »).
    handle(wrapper, 'a').dispatchEvent(pointer('pointerdown', 900, 100));
    window.dispatchEvent(pointer('pointermove', 1900, 100));
    window.dispatchEvent(pointer('pointerup', 1900, 100));
    expect(wrapper.emitted('update:widgets')).toBeUndefined();
    // Réduite au-delà de zéro (−10 colonnes) : `w` vaut 1, jamais 0 — le changement
    // est réel, le geste est reporté.
    handle(wrapper, 'a').dispatchEvent(pointer('pointerdown', 900, 100));
    window.dispatchEvent(pointer('pointermove', -100, 100));
    window.dispatchEvent(pointer('pointerup', -100, 100));
    const emits = pressed(wrapper);
    expect(emits).toHaveLength(1);
    expect(emits[0][0]).toMatchObject({ x: 8, y: 0, w: 1, h: 2 });
  });

  it('Scenario: annuler un geste — Échap pendant le glissement, la tuile reprend sa place, aucun update:widgets', async () => {
    const a = tuile('a', { x: 0, y: 0, w: 6, h: 2 });
    const wrapper = editor([a]);
    head(wrapper, 'a').dispatchEvent(pointer('pointerdown', 100, 50));
    window.dispatchEvent(pointer('pointermove', 500, 200));
    window.dispatchEvent(key('keydown', { key: 'Escape' }));
    await nextTick();
    expect(wrapper.emitted('update:widgets')).toBeUndefined();
    // La tuile reprend sa place : le rendu ne porte plus le prévisualisé du geste.
    const element = tileEl(wrapper, 'a');
    expect(element.style.gridColumn).toBe('1 / span 6');
    expect(element.style.gridRow).toBe('1 / span 2');
    // Le geste est bien terminé : un nouveau glissement fonctionne.
    head(wrapper, 'a').dispatchEvent(pointer('pointerdown', 100, 50));
    window.dispatchEvent(pointer('pointermove', 200, 50));
    window.dispatchEvent(pointer('pointerup', 200, 50));
    expect(pressed(wrapper)[0][0]).toMatchObject({ x: 1, y: 0 });
  });

  // Scenario « la grille ne bouge pas à l'appui » + `Handles` « la place du panneau de
  // configuration est réservée en permanence » : la place est réservée dès le montage,
  // donc un appui ne change pas la largeur de la grille.
  it('Scenario: la grille ne bouge pas à l\'appui — le panneau était déjà présent (vide), la largeur de la grille est inchangée', async () => {
    const a = tuile('a', { x: 0, y: 0, w: 6, h: 2 });
    const wrapper = editor([a]);
    // Aucune tuile sélectionnée : le panneau existe déjà et est vide.
    const panneauAvant = wrapper.get('[data-test="grid-config-panel"]').element;
    expect(panneauAvant.querySelector('textarea')).toBeNull();
    expect(panneauAvant.querySelector('[data-test="grid-config-error"]')).toBeNull();
    const surfaceAvant = wrapper.get('[data-test="grid-surface"]').element;
    const largeurAvant = surfaceAvant.clientWidth;
    // Appui sur l'en-tête d'une tuile.
    head(wrapper, 'a').dispatchEvent(pointer('pointerdown', 100, 50));
    await nextTick();
    // Le panneau est le même nœud (jamais créé ni retiré à la sélection) et la grille
    // est le même nœud : sa largeur n'a pas bougé.
    expect(wrapper.get('[data-test="grid-config-panel"]').element).toBe(panneauAvant);
    expect(wrapper.get('[data-test="grid-surface"]').element).toBe(surfaceAvant);
    expect(surfaceAvant.clientWidth).toBe(largeurAvant);
    // La sélection se lit dans le contenu du panneau, pas dans sa présence.
    expect(wrapper.find('[data-test="grid-config"]').exists()).toBe(true);
  });

  // Scenario « geste interrompu » : `pointercancel` annule le geste comme `Échap`.
  it('Scenario: geste interrompu — pointercancel annule le geste, la tuile reste à sa place et ne suit plus le pointeur', async () => {
    const a = tuile('a', { x: 0, y: 0, w: 6, h: 2 });
    const wrapper = editor([a]);
    // Glissement tactile en cours (les événements de niveau geste sont lancés sur
    // `window` : le montage de test est détaché de la fenêtre — convention du fichier).
    head(wrapper, 'a').dispatchEvent(pointer('pointerdown', 100, 50));
    window.dispatchEvent(pointer('pointermove', 500, 200));
    // Interruption du geste (le canal tactile est repris par le système) : en navigateur
    // réel, `pointercancel` part de la tuile et remonte à `window`, qui écoute.
    window.dispatchEvent(pointer('pointercancel', 500, 200));
    await nextTick();
    expect(wrapper.emitted('update:widgets')).toBeUndefined();
    // La tuile est à sa place d'origine.
    const element = tileEl(wrapper, 'a');
    expect(element.style.gridColumn).toBe('1 / span 6');
    expect(element.style.gridRow).toBe('1 / span 2');
    // La souris survole ensuite la grille : la tuile ne suit pas le pointeur.
    window.dispatchEvent(pointer('pointermove', 900, 300));
    await nextTick();
    expect(tileEl(wrapper, 'a').style.gridColumn).toBe('1 / span 6');
    expect(tileEl(wrapper, 'a').style.gridRow).toBe('1 / span 2');
    expect(wrapper.emitted('update:widgets')).toBeUndefined();
  });

  // `Handles` « un geste qui ne change rien n'émet rien » : le rendu final du geste est
  // comparé aux tuiles telles quelles — seul un changement réel est reporté.
  it('Handles: un geste qui ne change rien n\'émet rien — retour à la même case, aucun update:widgets', () => {
    const a = tuile('a', { x: 2, y: 1, w: 6, h: 2 });
    const wrapper = editor([a]);
    // Déplacement dans la même case (30 px, moins d'une demi-colonne de 100 px) : la
    // place demandée est la place d'origine, rien ne change.
    head(wrapper, 'a').dispatchEvent(pointer('pointerdown', 200, 100));
    window.dispatchEvent(pointer('pointermove', 230, 120));
    window.dispatchEvent(pointer('pointerup', 230, 120));
    expect(wrapper.emitted('update:widgets')).toBeUndefined();
    // Aller-retour : la tuile revient à sa place d'origine, rien ne change au total.
    head(wrapper, 'a').dispatchEvent(pointer('pointerdown', 200, 100));
    window.dispatchEvent(pointer('pointermove', 700, 100));
    window.dispatchEvent(pointer('pointermove', 200, 100));
    window.dispatchEvent(pointer('pointerup', 200, 100));
    expect(wrapper.emitted('update:widgets')).toBeUndefined();
    // Redimensionnement sans changement de case (poignée déplacée de moins d'une case) :
    // la géométrie reste celle d'origine, rien ne change.
    handle(wrapper, 'a').dispatchEvent(pointer('pointerdown', 900, 100));
    window.dispatchEvent(pointer('pointermove', 930, 120));
    window.dispatchEvent(pointer('pointerup', 930, 120));
    expect(wrapper.emitted('update:widgets')).toBeUndefined();
  });

  // `Handles` « écran étroit (grille et panneau ne tiennent pas côte à côte) » : jsdom
  // ne fait pas de mise en page ; le mécanisme CSS (corps enroulable, seuil de largeur
  // de la grille, largeur fixe du panneau) est vérifié à la source — comme
  // `shell.guard.spec.ts` — la vérification dans un vrai navigateur restant la tâche
  // suivante de la spec.
  it('Handles: écran étroit — le corps s\'enroule, la grille a un seuil de largeur, le panneau garde sa largeur fixe', () => {
    const source = readFileSync(join(dirname(fileURLToPath(import.meta.url)), 'DashboardGridEditor.vue'), 'utf8');
    const corps = /\.dge__body \{([^}]*)\}/.exec(source)?.[1] ?? '';
    expect(corps).toMatch(/flex-wrap: wrap;/);
    const grille = /\.dge__grid \{([^}]*)\}/.exec(source)?.[1] ?? '';
    // La grille porte un seuil de largeur (`flex-basis`) : sous seuil + interligne +
    // panneau, le panneau s'enroule sous la grille, qui garde toute la largeur.
    expect(grille).toMatch(/flex: 1 1 [1-9]\d*px;/);
    const panneau = /\.dge__config \{([^}]*)\}/.exec(source)?.[1] ?? '';
    expect(panneau).toMatch(/flex: 0 0 300px;/);
  });

  // `Handles` « « Un geste qui ne change rien n'émet rien » vaut aussi au clavier
  // (flèche en butée) » : une flèche dont la place demandée est bornée par la grille
  // (la tuile est en butée) ne change aucune géométrie — elle n'est pas reportée.
  it('Handles: flèche en butée — une flèche qui ne change rien n\'émet rien (clavier)', async () => {
    // Tuile dans les quatre butées : x 0 (← butée), y 0 (↑ butée), w 1 (Maj+← butée),
    // h 1 (Maj+↑ butée).
    const a = tuile('a', { x: 0, y: 0, w: 1, h: 1 });
    const wrapper = editor([a]);
    await selectTile(wrapper, 'a');
    const element = tile(wrapper, 'a').element;
    element.dispatchEvent(key('keydown', { key: 'ArrowLeft' }));
    element.dispatchEvent(key('keydown', { key: 'ArrowUp' }));
    element.dispatchEvent(key('keydown', { key: 'ArrowLeft', shiftKey: true }));
    element.dispatchEvent(key('keydown', { key: 'ArrowUp', shiftKey: true }));
    expect(wrapper.emitted('update:widgets')).toBeUndefined();
    // Tuile collée au bord droit : x 8 + w 4 = 12, → est en butée.
    const b = tuile('b', { x: 8, y: 0, w: 4, h: 2 });
    const bord = editor([b]);
    await selectTile(bord, 'b');
    tile(bord, 'b').element.dispatchEvent(key('keydown', { key: 'ArrowRight' }));
    expect(bord.emitted('update:widgets')).toBeUndefined();
    // Non-régression : une flèche qui change vraiment la place est reportée.
    const c = tuile('c', { x: 2, y: 3, w: 6, h: 2 });
    const libre = editor([c]);
    await selectTile(libre, 'c');
    tile(libre, 'c').element.dispatchEvent(key('keydown', { key: 'ArrowRight' }));
    const emits = pressed(libre);
    expect(emits).toHaveLength(1);
    expect(emits[0][0]).toMatchObject({ x: 3, y: 3, w: 6, h: 2 });
  });

  it('Scenario: au clavier — tuile sélectionnée, `→` puis `Maj`+`↓` : `x` augmente de 1, puis `h` de 1', async () => {
    const a = tuile('a', { x: 2, y: 3, w: 6, h: 2 });
    const wrapper = editor([a]);
    await selectTile(wrapper, 'a');
    const element = tile(wrapper, 'a').element;
    element.dispatchEvent(key('keydown', { key: 'ArrowRight' }));
    // Le composant est piloté par ses props : le parent reporte la place avant le
    // second appui (comme le fera l'écran hôte).
    await wrapper.setProps({ widgets: pressed(wrapper)[0] });
    element.dispatchEvent(key('keydown', { key: 'ArrowDown', shiftKey: true }));
    const emits = pressed(wrapper);
    expect(emits).toHaveLength(2);
    expect(emits[0][0]).toMatchObject({ x: 3, y: 3, w: 6, h: 2 });
    expect(emits[1][0]).toMatchObject({ x: 3, y: 3, w: 6, h: 3 });
  });

  it('Scenario: au clavier — `Suppr` retire la tuile sélectionnée', async () => {
    const a = tuile('a', { x: 0, y: 0 });
    const b = tuile('b', { x: 6, y: 0 });
    const wrapper = editor([a, b]);
    await selectTile(wrapper, 'a');
    tile(wrapper, 'a').element.dispatchEvent(key('keydown', { key: 'Suppr' }));
    const emits = pressed(wrapper);
    expect(emits[0]).toHaveLength(1);
    expect(emits[0][0]).toEqual(b);
  });

  it('Scenario: ajouter et retirer — à 24 tuiles l\'ajout est désactivé avec la raison ; après un retrait, il est de nouveau possible', async () => {
    const pleins = Array.from({ length: MAX_WIDGETS }, (_, i) => tuile(`w${i}`, { y: i * 2 }));
    const wrapper = editor(pleins);
    const bouton = wrapper.get('[data-test="grid-add"]');
    expect((bouton.element as HTMLButtonElement).disabled).toBe(true);
    expect(wrapper.find('[data-test="grid-add-reason"]').exists()).toBe(true);
    // Retrait d'une tuile : l'ajout redevient possible.
    tile(wrapper, 'w0').get('[data-test="grid-tile-remove"]').trigger('click');
    const retire = pressed(wrapper);
    expect(retire[0]).toHaveLength(MAX_WIDGETS - 1);
    await wrapper.setProps({ widgets: retire[0] });
    expect((wrapper.get('[data-test="grid-add"]').element as HTMLButtonElement).disabled).toBe(false);
    // Ajout d'un type du registre : la tuile arrive sous les autres (`x` 0, `w` 6,
    // `h` 2, `config` {}, identifiant neuf et unique).
    const choix = wrapper.get('[data-test="grid-add-type"]');
    (choix.element as HTMLSelectElement).value = 'code-health';
    choix.element.dispatchEvent(new Event('change'));
    await wrapper.get('[data-test="grid-add"]').trigger('click');
    const ajoutees = pressed(wrapper);
    expect(ajoutees).toHaveLength(2);
    const ajouteesListe = ajoutees[1];
    expect(ajouteesListe).toHaveLength(MAX_WIDGETS);
    const nouveau = ajouteesListe[ajouteesListe.length - 1];
    expect(nouveau).toMatchObject({ type: 'code-health', x: 0, w: 6, h: 2, config: {} });
    expect(nouveau.id).toBeTruthy();
    expect(ajouteesListe.slice(0, -1).some((t) => t.id === nouveau.id)).toBe(false);
  });

  it('config — un JSON illisible est signalé et n\'est pas reporté ; un JSON valide ne change que le `config`', async () => {
    const a = tuile('a', { x: 1, y: 2, w: 6, h: 2, config: { titre: 'A' } });
    const wrapper = editor([a]);
    await selectTile(wrapper, 'a');
    const zone = wrapper.get('[data-test="grid-config"]').element as HTMLTextAreaElement;
    expect(zone.value).toBe(JSON.stringify({ titre: 'A' }, null, 2));
    // JSON illisible : signalé, aucun report.
    zone.value = '{ pas du JSON';
    zone.dispatchEvent(new Event('input'));
    await nextTick();
    expect(wrapper.emitted('update:widgets')).toBeUndefined();
    expect(wrapper.find('[data-test="grid-config-error"]').exists()).toBe(true);
    // JSON valide : reporté, seule la géométrie d'origine bouge — pas elle.
    zone.value = '{"titre":"B"}';
    zone.dispatchEvent(new Event('input'));
    await nextTick();
    expect(wrapper.find('[data-test="grid-config-error"]').exists()).toBe(false);
    const emits = pressed(wrapper);
    expect(emits).toHaveLength(1);
    expect(emits[0]).toEqual([{ ...a, config: { titre: 'B' } }]);
  });

  it('une tuile affiche son type et le titre de son config', () => {
    const a = tuile('a', { type: 'bar', config: { title: 'Ventes' } });
    const wrapper = editor([a]);
    const texte = tile(wrapper, 'a').text();
    expect(texte).toContain('bar');
    expect(texte).toContain('Ventes');
  });

  // Scenario « poignée visible » (DashboardGridEditor.sdd) + la ligne `Handles` :
  // « La poignée de redimensionnement est VISIBLE sur chaque tuile (coin bas droit,
  // motif de stries au jeton --muted, --accent au survol et au focus, au moins 16 px,
  // 32 px au pointeur grossier) ». jsdom ne calcule pas le CSS scopé : le nom
  // accessible est vérifié dans le DOM, le dessin et les tailles à la source — comme
  // le test « écran étroit » de ce fichier ; la vérification dans un vrai navigateur
  // reste la tâche « vérification dans un vrai navigateur » de la spec.
  it('Scenario: poignée visible — chaque tuile a une poignée au motif dessiné et au nom accessible « Redimensionner »', () => {
    const a = tuile('a', { x: 0, y: 0 });
    const b = tuile('b', { x: 6, y: 0 });
    const wrapper = editor([a, b]);
    // La poignée est sur CHAQUE tuile et porte le nom accessible « Redimensionner ».
    for (const id of ['a', 'b']) {
      expect(handle(wrapper, id).getAttribute('aria-label')).toBe('Redimensionner');
    }
    const source = readFileSync(join(dirname(fileURLToPath(import.meta.url)), 'DashboardGridEditor.vue'), 'utf8');
    const poignee = /\.dge__resize \{([^}]*)\}/.exec(source)?.[1] ?? '';
    // Motif de stries au jeton --muted (un div vide ne se voit pas).
    expect(poignee).toMatch(/repeating-linear-gradient/);
    expect(poignee).toMatch(/var\(--muted/);
    // Au moins 16 px.
    expect(poignee).toMatch(/width: 16px/);
    expect(poignee).toMatch(/height: 16px/);
    // --accent au survol et au focus.
    expect(source).toMatch(/\.dge__resize:hover[^{]*\{[^}]*var\(--accent/);
    expect(source).toMatch(/\.dge__resize:focus[^{]*\{[^}]*var\(--accent/);
    // 32 px au pointeur grossier.
    expect(source).toMatch(/@media[^{]*pointer:\s*coarse[\s\S]*?\.dge__resize[\s\S]*?32px/);
  });
});

// Scenario « configuration illisible » (DashboardGridEditor.sdd) et la ligne du
// brouillon dans `Handles` : « un brouillon de configuration illisible est une saisie
// non enregistrée (prop d'émission `invalid(boolean)` vers `DashboardEditor`), reste
// attaché à sa tuile quand on en change, et empêche d'enregistrer ou de passer en
// expert ». Le refus lui-même (enregistrement, mode expert) appartient à
// `DashboardEditor` — voir son fichier de tests.
describe('DashboardGridEditor — brouillon de configuration illisible', () => {
  /** La zone de configuration, relue à chaque fois (le nœud peut changer). */
  function zone(wrapper: ReturnType<typeof editor>): HTMLTextAreaElement {
    return wrapper.get('[data-test="grid-config"]').element as HTMLTextAreaElement;
  }

  function saisieConfig(wrapper: ReturnType<typeof editor>, texte: string): void {
    zone(wrapper).value = texte;
    zone(wrapper).dispatchEvent(new Event('input'));
  }

  it('Scenario: configuration illisible — le brouillon reste attaché à sa tuile quand on en change de sélection', async () => {
    const a = tuile('a', { x: 0, y: 0, w: 6, h: 2, config: { titre: 'A' } });
    const b = tuile('b', { x: 6, y: 0, w: 6, h: 2 });
    const wrapper = editor([a, b]);
    await selectTile(wrapper, 'a');
    // JSON illisible : signalé, non reporté, et la saisie est déclarée invalide.
    saisieConfig(wrapper, '{ pas du JSON');
    await nextTick();
    expect(wrapper.emitted('update:widgets')).toBeUndefined();
    expect(wrapper.emitted('invalid')).toEqual([[true]]);
    expect(wrapper.find('[data-test="grid-config-error"]').exists()).toBe(true);
    // On sélectionne une autre tuile : pas de brouillon là, champ relu depuis le config.
    await selectTile(wrapper, 'b');
    expect(zone(wrapper).value).toBe('{}');
    expect(wrapper.find('[data-test="grid-config-error"]').exists()).toBe(false);
    // On revient : le brouillon est toujours là, avec sa raison.
    await selectTile(wrapper, 'a');
    expect(zone(wrapper).value).toBe('{ pas du JSON');
    expect(wrapper.find('[data-test="grid-config-error"]').exists()).toBe(true);
    // Le brouillon n'a pas bougé : la saisie reste déclarée invalide (pas de faux faux).
    expect(wrapper.emitted('invalid')).toEqual([[true]]);
  });

  it('Scenario: configuration illisible — un JSON relu résout le brouillon et retire la déclaration', async () => {
    const a = tuile('a', { x: 0, y: 0, w: 6, h: 2, config: { titre: 'A' } });
    const b = tuile('b', { x: 6, y: 0, w: 6, h: 2 });
    const wrapper = editor([a, b]);
    await selectTile(wrapper, 'a');
    saisieConfig(wrapper, '{ pas du JSON');
    await nextTick();
    expect(wrapper.emitted('invalid')).toEqual([[true]]);
    // JSON relu : reporté (seul le config change), le brouillon est oublié.
    saisieConfig(wrapper, '{"titre":"C"}');
    await nextTick();
    expect(wrapper.emitted('invalid')).toEqual([[true], [false]]);
    const emits = pressed(wrapper);
    expect(emits).toHaveLength(1);
    expect(emits[0]).toEqual([{ ...a, config: { titre: 'C' } }, b]);
    // Le parent applique le report : en revenant sur la tuile, plus de brouillon.
    await wrapper.setProps({ widgets: emits[0] });
    await selectTile(wrapper, 'b');
    await selectTile(wrapper, 'a');
    expect(zone(wrapper).value).toBe(JSON.stringify({ titre: 'C' }, null, 2));
    expect(wrapper.find('[data-test="grid-config-error"]').exists()).toBe(false);
    expect(wrapper.emitted('invalid')).toEqual([[true], [false]]);
  });

  it('Scenario: configuration illisible — retirer la tuile au brouillon retire la déclaration', async () => {
    const a = tuile('a', { x: 0, y: 0, w: 6, h: 2 });
    const b = tuile('b', { x: 6, y: 0, w: 6, h: 2 });
    const wrapper = editor([a, b]);
    await selectTile(wrapper, 'a');
    saisieConfig(wrapper, '{ pas du JSON');
    await nextTick();
    expect(wrapper.emitted('invalid')).toEqual([[true]]);
    // Retrait de la tuile : le brouillon part avec elle quand le parent applique.
    tile(wrapper, 'a').get('[data-test="grid-tile-remove"]').trigger('click');
    await wrapper.setProps({ widgets: [b] });
    expect(wrapper.emitted('invalid')).toEqual([[true], [false]]);
    // La tuile restante n'a pas de brouillon.
    await selectTile(wrapper, 'b');
    expect(wrapper.find('[data-test="grid-config-error"]').exists()).toBe(false);
  });
});

// Tâche « ajout par glisser depuis l'aide » (DashboardGridEditor.sdd, `Handles` et
// Scenario « glisser un type sur la grille ») : un type de la liste d'aide (rendue
// par `DashboardEditor`) se glisse sur la grille — événements pointeur (souris et
// doigt), comme les gestes existants. Le parent déclare le type glissé (prop
// `glisse`) ; la grille montre l'aperçu de la place pendant le geste, ajoute à la
// case visée au lâcher (la tuile neuve prend la place, les recouvertes descendent)
// et annonce la fin du geste (`glisse-fin`) pour que le parent vide le type.
// Lâcher hors de la grille ou `Échap` n'ajoute rien. Le menu « Type » et le bouton
// « Ajouter » restent : les tests existants les couvrent (non-régression).
describe('DashboardGridEditor — ajout par glisser', () => {
  /** jsdom ne fait pas de mise en page : la place de la grille est stubée
   *  (1200 px de large → 100 px par colonne, comme le geste existant). */
  function avecPlaceGrille(wrapper: ReturnType<typeof editor>): void {
    const surface = wrapper.get('[data-test="grid-surface"]').element;
    Object.defineProperty(surface, 'getBoundingClientRect', {
      value: () => ({
        left: 0,
        top: 0,
        right: 1200,
        bottom: 9999,
        width: 1200,
        height: 9999,
        x: 0,
        y: 0,
        toJSON: () => ({}),
      }),
      configurable: true,
    });
  }

  /** Déclare un type glissé depuis la liste d'aide (le parent le fait au
   *  `pointerdown` sur l'entrée). */
  async function glisserDepuisAide(wrapper: ReturnType<typeof editor>, type: string): Promise<void> {
    await wrapper.setProps({ glisse: type });
    await nextTick();
  }

  it('Scenario: glisser un type sur la grille — « pie » lâché sur la tuile en haut à gauche : le widget neuf prend la place, l\'ancien descend', async () => {
    const a = tuile('a', { x: 0, y: 0, w: 6, h: 2 });
    const wrapper = editor([a]);
    avecPlaceGrille(wrapper);
    await glisserDepuisAide(wrapper, 'pie');
    // Glisser jusqu'à la tuile (case 0,0) : l'aperçu montre la place, rien n'est
    // encore émis.
    window.dispatchEvent(pointer('pointermove', 50, 50));
    await nextTick();
    const pendant = wrapper.findAll('[data-test="grid-tile"]');
    expect(pendant).toHaveLength(2);
    expect(pendant[1].text()).toContain('pie');
    expect((pendant[1].element as HTMLElement).style.gridColumn).toBe('1 / span 6');
    expect((pendant[1].element as HTMLElement).style.gridRow).toBe('1 / span 2');
    expect(wrapper.emitted('update:widgets')).toBeUndefined();
    // Lâcher sur la tuile : le widget neuf prend la place, l'ancien descend sous
    // lui, et le geste est annoncé terminé.
    window.dispatchEvent(pointer('pointerup', 50, 50));
    await nextTick();
    const emits = pressed(wrapper);
    expect(emits).toHaveLength(1);
    expect(emits[0]).toHaveLength(2);
    expect(emits[0][0]).toMatchObject({ id: 'a', x: 0, y: 2 });
    expect(emits[0][1]).toMatchObject({ type: 'pie', x: 0, y: 0, w: 6, h: 2, config: {} });
    expect(emits[0][1].id).not.toBe('a');
    expect(wrapper.emitted('glisse-fin')).toHaveLength(1);
    // L'aperçu est retiré : le composant est piloté par ses props (non appliquées
    // ici), la grille montre de nouveau la seule tuile d'origine.
    expect(wrapper.findAll('[data-test="grid-tile"]')).toHaveLength(1);
  });

  it('Scenario: glisser un type sur la grille — lâché hors de la grille, rien n\'est ajouté', async () => {
    const a = tuile('a', { x: 0, y: 0, w: 6, h: 2 });
    const wrapper = editor([a]);
    avecPlaceGrille(wrapper);
    await glisserDepuisAide(wrapper, 'pie');
    // Le pointeur passe sur la grille (aperçu), puis en sort avant de lâcher.
    window.dispatchEvent(pointer('pointermove', 50, 50));
    await nextTick();
    expect(wrapper.findAll('[data-test="grid-tile"]')).toHaveLength(2);
    window.dispatchEvent(pointer('pointermove', 5000, 5000));
    await nextTick();
    expect(wrapper.findAll('[data-test="grid-tile"]')).toHaveLength(1);
    window.dispatchEvent(pointer('pointerup', 5000, 5000));
    await nextTick();
    expect(wrapper.emitted('update:widgets')).toBeUndefined();
    expect(wrapper.emitted('glisse-fin')).toHaveLength(1);
  });

  it('Handles: Échap annule le glisser — aucun ajout, le geste est terminé', async () => {
    const a = tuile('a', { x: 0, y: 0, w: 6, h: 2 });
    const wrapper = editor([a]);
    avecPlaceGrille(wrapper);
    await glisserDepuisAide(wrapper, 'pie');
    window.dispatchEvent(pointer('pointermove', 50, 50));
    await nextTick();
    expect(wrapper.findAll('[data-test="grid-tile"]')).toHaveLength(2);
    window.dispatchEvent(key('keydown', { key: 'Escape' }));
    await nextTick();
    expect(wrapper.emitted('update:widgets')).toBeUndefined();
    expect(wrapper.emitted('glisse-fin')).toHaveLength(1);
    // L'aperçu a disparu ; un nouveau glissement fonctionne ensuite.
    expect(wrapper.findAll('[data-test="grid-tile"]')).toHaveLength(1);
    await wrapper.setProps({ glisse: null });
    await glisserDepuisAide(wrapper, 'pie');
    window.dispatchEvent(pointer('pointermove', 50, 50));
    await nextTick();
    expect(wrapper.findAll('[data-test="grid-tile"]')).toHaveLength(2);
  });

  it('Handles: pointercancel annule le glisser comme Échap — aucun ajout', async () => {
    const a = tuile('a', { x: 0, y: 0, w: 6, h: 2 });
    const wrapper = editor([a]);
    avecPlaceGrille(wrapper);
    await glisserDepuisAide(wrapper, 'pie');
    window.dispatchEvent(pointer('pointermove', 50, 50));
    await nextTick();
    window.dispatchEvent(pointer('pointercancel', 5000, 5000));
    await nextTick();
    expect(wrapper.emitted('update:widgets')).toBeUndefined();
    expect(wrapper.emitted('glisse-fin')).toHaveLength(1);
    expect(wrapper.findAll('[data-test="grid-tile"]')).toHaveLength(1);
  });

  it('Handles: à 24 tuiles le glisser n\'ajoute rien — l\'aperçu ne montre aucun changement', async () => {
    const pleins = Array.from({ length: MAX_WIDGETS }, (_, i) => tuile(`w${i}`, { y: i * 2 }));
    const wrapper = editor(pleins);
    avecPlaceGrille(wrapper);
    await glisserDepuisAide(wrapper, 'pie');
    window.dispatchEvent(pointer('pointermove', 50, 50));
    await nextTick();
    expect(wrapper.findAll('[data-test="grid-tile"]')).toHaveLength(MAX_WIDGETS);
    window.dispatchEvent(pointer('pointerup', 50, 50));
    await nextTick();
    expect(wrapper.emitted('update:widgets')).toBeUndefined();
    expect(wrapper.emitted('glisse-fin')).toHaveLength(1);
  });
});