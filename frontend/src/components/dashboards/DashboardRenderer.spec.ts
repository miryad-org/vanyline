import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { existsSync } from 'node:fs';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { mount } from '@vue/test-utils';
import { h, inject, nextTick } from 'vue';
import { createAttachments, type AttachmentsRegistry } from '@vanyline/ui';
import DashboardRenderer from './DashboardRenderer.vue';
import WidgetFrame, { dashboardEventsKey } from './WidgetFrame.vue';
import type { DashboardView, Widget } from '@vanyline/protocol';

// Scenarios de DashboardRenderer.sdd. Le mock du registre permet de monter un widget qui
// lève une exception sans toucher aux composants réels.

/** Composant qui lève une exception à la montée (objet simple, pas de dépendance Vue). */
const BoomComponent = { setup() { throw new Error('panne du widget'); }, render: () => null };

/** Composant qui enregistre le canal d'événements fourni par le moteur (câblage). */
const caught = vi.hoisted(() => ({
  events: [] as Array<unknown>,
  /** Fournitures « envoyer à l'assistant » vues par les sondes (sendToAssistant.sdd,
   *  Handles) : registre `ide-attachments` et action `open-assistant` injectés. */
  assistants: [] as Array<{ registry: AttachmentsRegistry | null; open: (() => void) | null }>,
}));
const RelayProbe = {
  setup() {
    caught.events.push(inject(dashboardEventsKey, null));
    return () => null;
  },
};

/** Sonde des fournitures « envoyer à l'assistant » (sendToAssistant.sdd, Handles) :
 *  enregistre le registre `ide-attachments` et l'action `open-assistant` que le moteur
 *  fournit quand le tableau contient un widget `chat` et qu'aucun registre n'est déjà
 *  fourni. */
const AssistantProbe = {
  setup() {
    caught.assistants.push({
      registry: inject<AttachmentsRegistry | null>('ide-attachments', null),
      open: inject<(() => void) | null>('open-assistant', null),
    });
    return () => null;
  },
};

/** Composant qui enregistre les props que le moteur lui transmet (câblage). */
const Recorder = {
  props: ['config', 'id', 'dashboard', 'project', 'sandbox', 'kind'],
  render: () => null,
};

/** Sonde d'un type `fill` (`DashboardRenderer.sdd`, Scenario `type sans hauteur
 *  propre`) : une longue liste à la place des messages d'un chat — le test verrouille
 *  la hauteur fixe imposée par le moteur et le défilement à l'intérieur du cadre, pas
 *  le widget lui-même (`ChatWidget.sdd`). */
const FillProbe = {
  render: () =>
    h('div', { class: 'messages' }, Array.from({ length: 40 }, (_, i) => h('p', `message ${i}`))),
};

vi.mock('./widgetRegistry', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./widgetRegistry')>();
  return {
    ...actual,
    lookup: (type: string) => {
      if (type === 'boom') {
        return { component: BoomComponent, needs: { project: false, sandbox: false }, source: 'config' as const, fill: false };
      }
      if (type === 'relay') {
        return { component: RelayProbe, needs: { project: false, sandbox: false }, source: 'config' as const, fill: false };
      }
      // `bar` monté par un enregistreur : le test de câblage vérifie le `kind` transmis
      // sans monter ECharts.
      if (type === 'bar') {
        return { component: Recorder, needs: { project: false, sandbox: false }, source: 'config' as const, fill: false };
      }
      // `chat` est un type `fill` du registre (`widgetRegistry.sdd`, `Exposes`) :
      // sonde légère à la place du vrai ChatWidget, même `fill`.
      if (type === 'chat') {
        return { component: FillProbe, needs: { project: false, sandbox: false }, source: 'shared' as const, fill: true };
      }
      // Sonde des fournitures « envoyer à l'assistant » (sendToAssistant.sdd,
      // Handles) : enregistre ce que le moteur fournit au tableau.
      if (type === 'assistant-probe') {
        return { component: AssistantProbe, needs: { project: false, sandbox: false }, source: 'config' as const, fill: false };
      }
      return actual.lookup(type);
    },
    // `canMount` du registre réel consulte le VRAI `lookup` : les types de test doivent y
    // rester admis, sinon le moteur les rejetterait comme type inconnu.
    canMount: (type: string, ctx: { project?: string; sandbox?: string }) =>
      type === 'boom' || type === 'relay' || type === 'assistant-probe' ? true : actual.canMount(type, ctx),
  };
});

function widget(id: string, type: string, coords: { x: number; y: number; w: number; h: number }): Widget {
  return { id, type, config: type === 'markdown' ? { text: `note ${id}` } : {}, ...coords };
}

function dashboard(widgets: Widget[]): DashboardView {
  return {
    id: null,
    screen: 'home',
    kind: 'default',
    title: 'Tableau',
    layout: { columns: 12 },
    widgets,
  };
}

function setViewportWidth(px: number): void {
  Object.defineProperty(window, 'innerWidth', { value: px, configurable: true });
}

afterEach(() => {
  vi.restoreAllMocks();
  setViewportWidth(1024);
  caught.events.length = 0;
  caught.assistants.length = 0;
});

describe('DashboardRenderer', () => {
  it('Scenario: placement sur la grille — à 1200 px chaque widget occupe sa place sur 12 colonnes', () => {
    setViewportWidth(1200);
    const wrapper = mount(DashboardRenderer, {
      props: {
        dashboard: dashboard([
          widget('a', 'markdown', { x: 0, y: 0, w: 6, h: 4 }),
          widget('b', 'markdown', { x: 6, y: 0, w: 6, h: 4 }),
          widget('c', 'markdown', { x: 1, y: 4, w: 3, h: 2 }),
        ]),
        context: {},
      },
    });

    const grille = wrapper.get('[data-test="dashboard-grid"]');
    expect(grille.attributes('style')).toContain('grid-template-columns: repeat(12, minmax(0, 1fr))');
    const cellules = wrapper.findAll('[data-test="widget-cell"]');
    expect(cellules).toHaveLength(3);
    expect(cellules[0]!.attributes('style')).toContain('grid-column: 1 / span 6');
    // Hauteur au contenu (2026-12-23) : les lignes sont les rangs des `y` distincts
    // {0, 4} — a et b partagent le rang 0, c le rang 1 ; aucun rang vide.
    expect(cellules[0]!.attributes('style')).toContain('grid-row: 1 / span 1');
    expect(cellules[1]!.attributes('style')).toContain('grid-column: 7 / span 6');
    expect(cellules[2]!.attributes('style')).toContain('grid-column: 2 / span 3');
    expect(cellules[2]!.attributes('style')).toContain('grid-row: 2 / span 1');
    // Hauteur au contenu (Must « Grille » 2026-12-23) : les lignes ont la hauteur de
    // leur CONTENU — jamais de lignes automatiques de 96 px ; widgets alignés en haut.
    expect(grille.attributes('style')).toContain('grid-auto-rows: auto');
    expect(grille.attributes('style'), 'pas de lignes de 96 px').not.toContain('grid-auto-rows: 96px');
    expect(grille.attributes('style'), 'widgets alignés en haut').toContain('align-items: start');
    expect(cellules[0]!.attributes('style'), 'aucune hauteur minimale en grille large').not.toContain('min-height');
  });

  // Hauteur au contenu (DashboardRenderer.sdd, Must « Grille » 2026-12-23, Scenario
  // `hauteur au contenu`) : aucune hauteur de 96 px ni minimum n'est imposé aux
  // cellules ; le second widget suit le premier sans ligne vide.
  it('Scenario: hauteur au contenu — aucun 96 px ni minimum imposé, le second suit le premier sans ligne vide', () => {
    setViewportWidth(1200);
    const wrapper = mount(DashboardRenderer, {
      props: {
        dashboard: dashboard([
          widget('vide', 'markdown', { x: 0, y: 0, w: 12, h: 8 }),
          widget('suit', 'markdown', { x: 0, y: 8, w: 12, h: 2 }),
        ]),
        context: {},
      },
    });

    const grille = wrapper.get('[data-test="dashboard-grid"]');
    expect(grille.attributes('style'), 'aucune ligne automatique de 96 px').not.toContain('grid-auto-rows: 96px');
    const cellules = wrapper.findAll('[data-test="widget-cell"]');
    expect(cellules).toHaveLength(2);
    for (const cellule of cellules) {
      const style = cellule.attributes('style') ?? '';
      expect(style, 'aucun minimum de hauteur').not.toContain('min-height');
      expect(style, 'aucune hauteur imposée').not.toContain('height:');
    }
    // Rangs des `y` distincts {0, 8} : le second widget occupe le rang 1 (ligne 2),
    // sans ligne vide entre les deux.
    expect(cellules[1]!.attributes('style')).toContain('grid-row: 2 / span 1');
  });

  // Scenario `type sans hauteur propre` : un type `fill` du registre (`chat`) n'a pas
  // de hauteur propre — le moteur lui impose h × 96 + (h − 1) × 12 px (636 px pour
  // h 6) et la liste des messages défile à l'intérieur du cadre.
  it('Scenario: type sans hauteur propre — la cellule d\'un widget chat h=6 fait 636 px et défile à l\'intérieur', () => {
    setViewportWidth(1200);
    const wrapper = mount(DashboardRenderer, {
      props: {
        dashboard: dashboard([widget('c', 'chat', { x: 0, y: 0, w: 12, h: 6 })]),
        context: {},
      },
    });

    const cellule = wrapper.get('[data-test="widget-cell"]');
    expect(cellule.attributes('style'), 'hauteur fixe 6 × 96 + 5 × 12 = 636 px').toContain('height: 636px');
    // Le défilement est À L'INTÉRIEUR du cadre : la zone de contenu défile.
    expect(wrapper.get('[data-test="widget-content"]').attributes('style')).toContain('overflow: auto');
  });

  it('type fill en pile : même hauteur fixe qu\'en grille (Must « Pile »)', () => {
    setViewportWidth(360);
    const wrapper = mount(DashboardRenderer, {
      props: {
        dashboard: dashboard([widget('c', 'chat', { x: 0, y: 0, w: 12, h: 6 })]),
        context: {},
      },
    });

    expect(wrapper.get('[data-test="widget-cell"]').attributes('style')).toContain('height: 636px');
  });

  it('Scenario: pile sous 768 px — une colonne, dans l\'ordre y puis x, sans défilement horizontal', () => {
    setViewportWidth(360);
    const wrapper = mount(DashboardRenderer, {
      props: {
        dashboard: dashboard([
          widget('bas', 'markdown', { x: 0, y: 1, w: 12, h: 4 }),
          widget('haut-droite', 'markdown', { x: 6, y: 0, w: 6, h: 4 }),
          widget('haut-gauche', 'markdown', { x: 0, y: 0, w: 6, h: 4 }),
        ]),
        context: {},
      },
    });

    const grille = wrapper.get('[data-test="dashboard-grid"]');
    expect(grille.attributes('style')).toContain('grid-template-columns: minmax(0, 1fr)');
    const ordre = wrapper
      .findAll('[data-test="widget-cell"]')
      .map((cellule) => cellule.attributes('data-widget-id'));
    expect(ordre).toEqual(['haut-gauche', 'haut-droite', 'bas']);
  });

  // alpha.21 (Must « défilement ») : la page ne défile jamais, mais une grille plus
  // haute que la zone doit pouvoir défiler — le moteur est LUI-MÊME la région de
  // contenu qui défile en interne.
  it('Scenario: grille plus haute que la zone — le moteur défile verticalement et ne masque rien', () => {
    setViewportWidth(1200);
    const wrapper = mount(DashboardRenderer, {
      props: {
        dashboard: dashboard([
          // h 8 = 8×96 + 7×12 = 852 px par widget : les lignes dépassent largement
          // la hauteur disponible.
          widget('a', 'markdown', { x: 0, y: 0, w: 12, h: 8 }),
          widget('b', 'markdown', { x: 0, y: 8, w: 12, h: 8 }),
        ]),
        context: {},
      },
    });

    const style = wrapper.attributes('style') ?? '';
    expect(style, 'le moteur défile verticalement').toContain('overflow-y: auto');
    expect(style, 'jamais de défilement horizontal').toContain('overflow-x: hidden');
    expect(style, 'la région de contenu porte min-height: 0').toContain('min-height: 0');
    expect(style, 'le style du moteur n\'est jamais overflow: hidden').not.toContain('overflow: hidden');
  });

  // Hauteur au contenu (Must « Pile » 2026-12-23) : sous 768 px, chaque widget a la
  // hauteur de SON CONTENU, jamais tronquée ; `h` est sans effet pour un type non
  // `fill` (aucun minimum de hauteur), et les lignes automatiques de 96 px ne
  // s'appliquent pas en pile (défaut alpha.20).
  it('Scenario: pile à la hauteur du contenu — aucune ligne automatique de 96 px, aucun minimum de hauteur, la cellule grandit avec son contenu', () => {
    setViewportWidth(360);
    const wrapper = mount(DashboardRenderer, {
      props: {
        dashboard: dashboard([
          widget('un', 'markdown', { x: 0, y: 0, w: 12, h: 1 }),
          widget('deux', 'markdown', { x: 0, y: 1, w: 12, h: 2 }),
          widget('quatre', 'markdown', { x: 0, y: 3, w: 12, h: 4 }),
        ]),
        context: {},
      },
    });

    const grille = wrapper.get('[data-test="dashboard-grid"]');
    expect(grille.attributes('style'), 'aucune ligne automatique de 96 px en pile').toContain(
      'grid-auto-rows: auto',
    );
    expect(grille.attributes('style')).not.toContain('grid-auto-rows: 96px');

    const cellules = wrapper.findAll('[data-test="widget-cell"]');
    expect(cellules).toHaveLength(3);
    for (const cellule of cellules) {
      const style = cellule.attributes('style') ?? '';
      // `h` est sans effet pour un type non `fill` : aucun minimum, aucun hauteur
      // imposée — la cellule prend la hauteur de son contenu.
      expect(style, 'aucun minimum de hauteur').not.toContain('min-height');
      expect(style, 'aucune hauteur imposée').not.toContain('height:');
      expect(style, 'la cellule est une colonne').toContain('display: flex');
      expect(style).toContain('flex-direction: column');
      // Le cadre prend flex: 1 dans sa cellule : il prend la hauteur de son contenu
      // (`height: 100%` ne résout rien sur une ligne automatique).
      expect(cellule.get('.widget-frame').attributes('style'), 'le cadre prend flex: 1').toContain('flex: 1');
    }
  });

  // Scenario `colonnes indépendantes` (DashboardRenderer.sdd, 2026-12-24, lot H) :
  // des widgets dont les intervalles `[x, x+w)` forment au moins deux groupes
  // disjoints, chacun composé de widgets de même `x` et même `w`, sont rendus en
  // colonnes empilées à la hauteur de leur contenu — la hauteur d'un widget d'une
  // colonne ne crée aucun vide dans l'autre.
  const widgetsEnColonnes = (): Widget[] => [
    // colonne de travail : trois widgets x=0, w=8
    widget('a1', 'markdown', { x: 0, y: 0, w: 8, h: 8 }),
    widget('a2', 'markdown', { x: 0, y: 8, w: 8, h: 2 }),
    widget('a3', 'markdown', { x: 0, y: 10, w: 8, h: 8 }),
    // colonne de contexte : quatre widgets x=8, w=4
    widget('b1', 'markdown', { x: 8, y: 0, w: 4, h: 4 }),
    widget('b2', 'markdown', { x: 8, y: 4, w: 4, h: 4 }),
    widget('b3', 'markdown', { x: 8, y: 8, w: 4, h: 4 }),
    widget('b4', 'markdown', { x: 8, y: 12, w: 4, h: 4 }),
  ];

  it("Scenario: colonnes indépendantes — chaque groupe disjoint de (x, w) est une colonne empilée à la hauteur de son contenu", () => {
    setViewportWidth(1200);
    const wrapper = mount(DashboardRenderer, {
      props: { dashboard: dashboard(widgetsEnColonnes()), context: {} },
    });

    const colonnes = wrapper.get('[data-test="dashboard-columns"]');
    expect(colonnes.attributes('style'), 'les colonnes sont côte à côte').toContain('display: flex');
    expect(
      wrapper.find('[data-test="dashboard-grid"]').exists(),
      'en disposition en colonnes, plus de grille 12 colonnes',
    ).toBe(false);

    const cols = wrapper.findAll('[data-test="dashboard-column"]');
    expect(cols).toHaveLength(2);
    // Largeur proportionnelle au `w` du groupe.
    expect(cols[0]!.attributes('style')).toContain('flex: 8');
    expect(cols[1]!.attributes('style')).toContain('flex: 4');
    // Les widgets d'une colonne gardent l'espacement de la grille.
    for (const col of cols) {
      expect(col.attributes('style')).toContain('flex-direction: column');
      expect(col.attributes('style')).toContain('gap: 12px');
    }

    const ordre = (col: (typeof cols)[number]) =>
      col.findAll('[data-test="widget-cell"]').map((cellule) => cellule.attributes('data-widget-id'));
    expect(ordre(cols[0]!), "colonne de travail dans l'ordre y").toEqual(['a1', 'a2', 'a3']);
    expect(ordre(cols[1]!), 'colonne de contexte dans l\'ordre y').toEqual(['b1', 'b2', 'b3', 'b4']);

    // Chaque colonne est une pile à la hauteur de son contenu : aucune cellule ne
    // porte de rang de grille (la hauteur d'un widget d'une colonne ne crée aucun
    // vide dans l'autre), aucun minimum, aucune hauteur imposée.
    for (const cellule of wrapper.findAll('[data-test="widget-cell"]')) {
      const style = cellule.attributes('style') ?? '';
      expect(style).toContain('display: flex');
      expect(style).toContain('flex-direction: column');
      expect(style, 'aucun rang de grille').not.toContain('grid-row');
      expect(style, 'aucune hauteur imposée').not.toContain('height:');
      expect(style, 'aucun minimum de hauteur').not.toContain('min-height');
    }
  });

  it('Scenario: colonnes indépendantes — toute autre disposition garde la grille actuelle', () => {
    setViewportWidth(1200);
    const wrapper = mount(DashboardRenderer, {
      props: {
        dashboard: dashboard([
          // Intervalles [0, 12) et [0, 8) : pas disjoints — pas de colonnes.
          widget('pleine', 'markdown', { x: 0, y: 0, w: 12, h: 6 }),
          widget('moitie', 'markdown', { x: 0, y: 6, w: 8, h: 6 }),
        ]),
        context: {},
      },
    });

    expect(wrapper.find('[data-test="dashboard-columns"]').exists()).toBe(false);
    const grille = wrapper.get('[data-test="dashboard-grid"]');
    expect(grille.attributes('style')).toContain('grid-template-columns: repeat(12, minmax(0, 1fr))');
  });

  it("Scenario: colonnes indépendantes — sous 768 px, une disposition en colonnes s'empile colonne par colonne (x puis y)", () => {
    setViewportWidth(360);
    const wrapper = mount(DashboardRenderer, {
      props: { dashboard: dashboard(widgetsEnColonnes()), context: {} },
    });

    const grille = wrapper.get('[data-test="dashboard-grid"]');
    expect(grille.attributes('style')).toContain('grid-template-columns: minmax(0, 1fr)');
    const ordre = wrapper
      .findAll('[data-test="widget-cell"]')
      .map((cellule) => cellule.attributes('data-widget-id'));
    // Colonne par colonne : d'abord tout x=0 (dans l'ordre y), puis tout x=8.
    expect(ordre).toEqual(['a1', 'a2', 'a3', 'b1', 'b2', 'b3', 'b4']);
  });

  it('Scenario: type inconnu — un emplacement d\'erreur pour « hologramme », le markdown rendu normalement', () => {
    setViewportWidth(1200);
    const wrapper = mount(DashboardRenderer, {
      props: {
        dashboard: dashboard([
          widget('h', 'hologramme', { x: 0, y: 0, w: 6, h: 4 }),
          widget('m', 'markdown', { x: 6, y: 0, w: 6, h: 4 }),
        ]),
        context: {},
      },
    });

    expect(wrapper.text()).toContain('widget non pris en charge : hologramme');
    expect(wrapper.find('[data-widget="markdown"]').exists()).toBe(true);
  });

  it('FeedWidget.sdd Scenario: sans projet — le widget feed posé sur l\'accueil reçoit l\'emplacement d\'erreur du moteur', () => {
    setViewportWidth(1200);
    const wrapper = mount(DashboardRenderer, {
      props: {
        dashboard: dashboard([widget('f', 'feed', { x: 0, y: 0, w: 12, h: 6 })]),
        // Écran d'accueil : aucun projet — le besoin `feed` n'est pas rempli
        // (widgetRegistry.sdd : `feed` exige un projet).
        context: {},
      },
    });

    expect(wrapper.text()).toContain('widget non pris en charge : feed');
    expect(wrapper.find('[data-widget="feed"]').exists()).toBe(false);
  });

  it('Scenario: erreur d\'un widget — l\'exception est confinée à son cadre', async () => {
    setViewportWidth(1200);
    const wrapper = mount(DashboardRenderer, {
      props: {
        dashboard: dashboard([
          widget('boom', 'boom', { x: 0, y: 0, w: 6, h: 4 }),
          widget('m', 'markdown', { x: 6, y: 0, w: 6, h: 4 }),
        ]),
        context: {},
      },
    });
    // Vue 3.5 propage l'erreur d'un enfant de façon différée : un tour après le montage.
    await nextTick();

    expect(wrapper.text()).toContain('Erreur dans le widget');
    expect(wrapper.find('[data-widget="markdown"]').exists()).toBe(true);
  });

  it('Scenario: tableau vide — un message d\'état vide explicite', () => {
    setViewportWidth(1200);
    const wrapper = mount(DashboardRenderer, {
      props: { dashboard: dashboard([]), context: {} },
    });

    expect(wrapper.get('[data-test="dashboard-empty"]').text()).toContain('aucun widget');
  });

  it('câblage : le widget reçoit le contexte, l\'identifiant du tableau, le sien et le kind', () => {
    setViewportWidth(1200);
    const wrapper = mount(DashboardRenderer, {
      props: {
        dashboard: { ...dashboard([{ id: 'w-bar', type: 'bar', config: {}, x: 0, y: 0, w: 6, h: 4 }]), id: 7 },
        context: { project: 'demo', sandbox: 'sb1' },
      },
    });

    const bar = wrapper.findComponent(Recorder);
    expect(bar.exists()).toBe(true);
    // Ce que la spec du widget donne : contexte (project, sandbox), identifiant du
    // tableau, identifiant du widget, et kind dérivé du type (bar → 'bar').
    expect(bar.props('project')).toBe('demo');
    expect(bar.props('sandbox')).toBe('sb1');
    expect(bar.props('dashboard')).toBe(7);
    expect(bar.props('id')).toBe('w-bar');
    expect(bar.props('kind')).toBe('bar');
  });

  it('câblage : le moteur fournit un canal d\'événements du tableau (relais turn-finished)', () => {
    setViewportWidth(1200);
    mount(DashboardRenderer, {
      props: {
        dashboard: dashboard([{ id: 'r', type: 'relay', config: {}, x: 0, y: 0, w: 6, h: 4 }]),
        context: {},
      },
    });

    const events = caught.events[0] as {
      onTurnFinished(listener: () => void): () => void;
      emitTurnFinished(): void;
    } | null | undefined;
    expect(events, 'le moteur fournit le canal').toBeTruthy();
    let appelés = 0;
    const retirer = events!.onTurnFinished(() => {
      appelés += 1;
    });
    events!.emitTurnFinished();
    expect(appelés).toBe(1);
    retirer();
    events!.emitTurnFinished();
    expect(appelés).toBe(1);
  });

  it('le moteur n\'importe aucun widget : il ne connaît que le registre', () => {
    for (const fichier of ['DashboardRenderer.vue', 'WidgetFrame.vue']) {
      let repertoire = process.cwd();
      let chemin = '';
      for (;;) {
        const candidat = join(repertoire, 'frontend', 'src', 'components', 'dashboards', fichier);
        if (existsSync(candidat)) {
          chemin = candidat;
          break;
        }
        const parent = join(repertoire, '..');
        if (parent === repertoire) throw new Error(`${fichier} introuvable`);
        repertoire = parent;
      }
      const source = readFileSync(chemin, 'utf8');
      expect(source, `${fichier} n'importe aucun widget`).not.toMatch(/(?:from\s+|import\()\s*['"]\.\/widgets\//);
    }
  });
});

// Fournisseur du registre « envoyer à l'assistant » (sendToAssistant.sdd, Handles,
// tâche 0.2.0) : `DashboardRenderer` fournit `ide-attachments` + `open-assistant`
// quand le tableau contient un widget `chat` et qu'aucun registre n'est déjà fourni
// (dans l'IDE, c'est IdeShell qui le fournit — ce provide ne s'y substitue pas).
// `open-assistant` amène le premier widget chat à l'écran.
describe('sendToAssistant — fournisseur du registre (sendToAssistant.sdd, Handles)', () => {
  const json = (body: unknown): Response =>
    new Response(JSON.stringify(body), { status: 200, headers: { 'Content-Type': 'application/json' } });

  function setupFeedFetch(): void {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: unknown) => {
      const url = typeof input === 'string' ? input : String(input);
      // Le feed lit ses sources et ses entrées (`feedsClient.ts`) : une entrée à
      // joindre (le bouton flux de la tâche 0.2.2 la joint au registre fourni par
      // le moteur), sources vides.
      if (url.includes('/feeds/entries')) {
        return json([
          {
            id: 1,
            source_id: 1,
            source_label: 'Issues',
            title: 'Issue #42',
            link: 'https://example.org/issues/42',
            published_at: '2026-12-29T08:00:00Z',
            summary: 'Régression du widget feed',
            content: null,
            read: false,
          },
        ]);
      }
      if (url.includes('/feeds')) return json([]);
      return new Response('<!doctype html><html></html>', {
        status: 200,
        headers: { 'Content-Type': 'text/html' },
      });
    });
  }

  const settle = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

  it("Scenario: sans chat à l'écran — aucun bouton « Envoyer à l'assistant » : aucun registre fourni", () => {
    setViewportWidth(1200);
    mount(DashboardRenderer, {
      props: {
        dashboard: dashboard([
          widget('p', 'assistant-probe', { x: 0, y: 0, w: 6, h: 4 }),
          widget('m', 'markdown', { x: 6, y: 0, w: 6, h: 4 }),
        ]),
        context: {},
      },
    });

    const fourni = caught.assistants[0];
    expect(fourni, 'la sonde est montée').toBeTruthy();
    expect(fourni!.registry, 'aucun registre : le bouton n\'est pas rendu').toBeNull();
    expect(fourni!.open, 'aucune action d\'ouverture').toBeNull();
  });

  it("Scenario: tableau avec chat — envoyer une entrée de flux depuis le tableau joint la pièce `flux` au registre que la saisie du widget chat lit", async () => {
    setupFeedFetch();
    setViewportWidth(1200);
    const wrapper = mount(DashboardRenderer, {
      props: {
        dashboard: dashboard([
          widget('p', 'assistant-probe', { x: 0, y: 0, w: 6, h: 4 }),
          widget('f', 'feed', { x: 6, y: 0, w: 6, h: 4 }),
          widget('c', 'chat', { x: 0, y: 4, w: 12, h: 6 }),
        ]),
        context: { project: 'demo' },
      },
    });
    await settle();

    const fourni = caught.assistants[0];
    expect(fourni!.registry, 'le tableau avec chat fournit le registre').not.toBeNull();
    expect(fourni!.open, 'l\'action d\'ouverture est fournie').not.toBeNull();
    expect(wrapper.find('[data-widget="feed"]').exists(), 'le feed est monté').toBe(true);

    // Le bouton flux de la tâche 0.2.2 joint l'entrée au registre fourni par le
    // moteur ; la saisie du widget chat lit ce registre (`attachments.pending`,
    // chaîne ChatWidget → ContextChat → ChatWindow → ChatSession → ChatComposer
    // verrouillée par ses propres specs : le widget chat de ce test est une sonde).
    await wrapper.get('[data-widget="feed"] [data-test="feed-send"]').trigger('click');

    expect(fourni!.registry!.pending.value).toHaveLength(1);
    expect(fourni!.registry!.pending.value[0]).toMatchObject({
      kind: 'flux',
      label: 'Issue #42',
      source: 'https://example.org/issues/42',
    });
    wrapper.unmount();
  });

  it('qu\'aucun registre n\'est déjà fourni : le registre existant (IdeShell) est conservé', () => {
    setViewportWidth(1200);
    const existant = createAttachments();
    mount(DashboardRenderer, {
      props: {
        dashboard: dashboard([
          widget('p', 'assistant-probe', { x: 0, y: 0, w: 6, h: 4 }),
          widget('c', 'chat', { x: 0, y: 4, w: 12, h: 6 }),
        ]),
        context: {},
      },
      global: { provide: { 'ide-attachments': existant } },
    });

    expect(caught.assistants[0]!.registry, 'le registre déjà fourni n\'est pas substitué').toBe(existant);
  });

  it('open-assistant amène le premier widget chat à l\'écran', () => {
    setViewportWidth(1200);
    const scroll = vi.spyOn(Element.prototype, 'scrollIntoView');
    mount(DashboardRenderer, {
      props: {
        dashboard: dashboard([
          widget('p', 'assistant-probe', { x: 0, y: 0, w: 12, h: 2 }),
          widget('m', 'markdown', { x: 0, y: 2, w: 12, h: 2 }),
          widget('c1', 'chat', { x: 0, y: 4, w: 12, h: 6 }),
          widget('c2', 'chat', { x: 0, y: 10, w: 12, h: 6 }),
        ]),
        context: {},
      },
    });

    caught.assistants[0]!.open!();
    expect(scroll).toHaveBeenCalledTimes(1);
    const cible = scroll.mock.contexts[0] as HTMLElement;
    expect(cible.getAttribute('data-widget-id'), 'le PREMIER widget chat est amené à l\'écran').toBe('c1');
  });
});

describe('WidgetFrame', () => {
  it('en-tête : le titre du config est affiché ; zone de contenu défilante', () => {
    const wrapper = mount(WidgetFrame, {
      props: {
        widget: { id: 'w1', type: 'markdown', config: { title: 'Ma note' }, x: 0, y: 0, w: 6, h: 4 },
        component: { render: () => null },
      },
    });

    expect(wrapper.text()).toContain('Ma note');
    expect(wrapper.get('[data-test="widget-content"]').attributes('style')).toContain('overflow: auto');
  });

  it('frontière d\'erreur : une exception du composant tient dans le cadre', async () => {
    const wrapper = mount(WidgetFrame, {
      props: {
        widget: { id: 'w1', type: 'boom', config: {}, x: 0, y: 0, w: 6, h: 4 },
        component: BoomComponent,
      },
    });
    // Vue 3.5 propage l'erreur d'un enfant de façon différée : un tour après le montage.
    await nextTick();

    expect(wrapper.text()).toContain('Erreur dans le widget');
    expect(wrapper.find('[data-test="widget-content"]').exists()).toBe(false);
  });
});