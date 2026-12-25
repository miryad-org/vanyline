import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  ACTIVITY_BAR_WIDTH,
  ARROW_STEP,
  BOTTOM_MAX_FRACTION,
  BOTTOM_MIN,
  CENTER_MIN_WIDTH,
  LAYOUT_DEFAULT,
  SIDEBAR_MAX,
  SIDEBAR_MIN,
  clampBottom,
  clampSidebar,
  debounce,
  layoutStorageKey,
  loadLayout,
  saveLayout,
  sidebarMax,
} from './ideLayoutState';
import type { IdeLayoutState } from './ideLayoutState';

describe('bornes et disposition par défaut', () => {
  it('constantes de bornes : 160–480, 120, 70 %, centre 320, pas de 16', () => {
    expect(SIDEBAR_MIN).toBe(160);
    expect(SIDEBAR_MAX).toBe(480);
    expect(BOTTOM_MIN).toBe(120);
    expect(BOTTOM_MAX_FRACTION).toBe(0.7);
    expect(CENTER_MIN_WIDTH).toBe(320);
    expect(ARROW_STEP).toBe(16);
  });

  it('LAYOUT_DEFAULT : sidebar 260 px / Fichiers / dépliée ; bottom 240 px / Terminal / déplié ; version 2', () => {
    expect(LAYOUT_DEFAULT).toEqual({
      version: 2,
      sidebar: { width: 260, tab: 'files', collapsed: false },
      bottom: { height: 240, tab: 'terminal', collapsed: false },
    });
  });
});

describe('layoutStorageKey', () => {
  it('une clé par sandbox : vanyline.ide.layout.<sandbox>', () => {
    expect(layoutStorageKey('foo')).toBe('vanyline.ide.layout.foo');
    expect(layoutStorageKey('bar')).toBe('vanyline.ide.layout.bar');
  });
});

describe('clampSidebar', () => {
  it('borne à 480 px au-delà (une demande de 900 px)', () => {
    expect(clampSidebar(900, 1440, 0)).toBe(480);
  });

  it('borne à 160 px en dessous', () => {
    expect(clampSidebar(10, 1440, 0)).toBe(160);
  });

  it('laissé dans les bornes, inchangé', () => {
    expect(clampSidebar(292, 1440, 0)).toBe(292);
  });

  it('protège le centre : au moins 320 px entre la barre latérale et l’assistant', () => {
    // 1024 − 48 (barre d'activité) − 200 (assistant) − 456 = 320 : la barre
    // latérale est réduite à 456 même sous le maximum de 480.
    expect(clampSidebar(500, 1024, 200)).toBe(1024 - 48 - 200 - CENTER_MIN_WIDTH);
    // Borne du centre sous le minimum : la barre latérale reste à 160, jamais moins.
    expect(clampSidebar(400, 700, 300)).toBe(SIDEBAR_MIN);
  });

  it('deux flèches droite depuis 260 px donnent 292 px (pas de 16)', () => {
    expect(clampSidebar(LAYOUT_DEFAULT.sidebar.width + 2 * ARROW_STEP, 1440, 0)).toBe(292);
  });
});

describe('ACTIVITY_BAR_WIDTH (tâche F4)', () => {
  it('la barre d\'activité vaut 48 px (contrat ide.sdd « Fidélité à VS Code »)', () => {
    expect(ACTIVITY_BAR_WIDTH).toBe(48);
  });
});

describe('sidebarMax (tâche F4 — ide.sdd « le centre jamais sous 320 px »)', () => {
  it('viewport 1024 px + assistant 480 px → maximum 176 px', () => {
    // 1024 − 48 (barre d'activité) − 480 (assistant) − 320 (centre minimum).
    expect(sidebarMax(1024, 480)).toBe(176);
  });

  it('sans assistant, le maximum reste SIDEBAR_MAX (480)', () => {
    expect(sidebarMax(1440, 0)).toBe(SIDEBAR_MAX);
    expect(sidebarMax(1024, 0)).toBe(SIDEBAR_MAX);
  });

  it('jamais sous SIDEBAR_MIN quand la place manque', () => {
    expect(sidebarMax(700, 300)).toBe(SIDEBAR_MIN);
    expect(sidebarMax(400, 400)).toBe(SIDEBAR_MIN);
  });

  it('clampSidebar s\'appuie sur le maximum dynamique : 900 demandée, assistant 480 → 176', () => {
    expect(clampSidebar(900, 1024, 480)).toBe(176);
  });
});

describe('clampBottom', () => {
  it('borne au minimum 120 px', () => {
    expect(clampBottom(50, 1000)).toBe(120);
  });

  it('borne à 70 % de la hauteur du centre', () => {
    expect(clampBottom(900, 1000)).toBe(0.7 * 1000);
  });

  it('centre trop court : le minimum 120 px l’emporte sur les 70 %', () => {
    expect(clampBottom(500, 100)).toBe(120);
  });
});

describe('loadLayout / saveLayout', () => {
  beforeEach(() => {
    localStorage.clear();
  });

  it('défaut : valeur absente → LAYOUT_DEFAULT, en copie profonde', () => {
    const loaded = loadLayout('foo');
    expect(loaded).toEqual(LAYOUT_DEFAULT);
    expect(loaded).not.toBe(LAYOUT_DEFAULT);
    loaded.sidebar.width = 999;
    loaded.bottom.height = 999;
    expect(LAYOUT_DEFAULT.sidebar.width).toBe(260);
    expect(LAYOUT_DEFAULT.bottom.height).toBe(240);
  });

  it('aller-retour : save puis load restitue l’état', () => {
    const state: IdeLayoutState = {
      version: 2,
      sidebar: { width: 300, tab: 'git', collapsed: true },
      bottom: { height: 260, tab: 'terminal', collapsed: false },
    };
    saveLayout('foo', state);
    expect(loadLayout('foo')).toEqual(state);
  });

  // Scenario « disposition enregistrée par la 0.1.0 » (ide.sdd) : la
  // disposition mémorisée par la 0.1.0 porte `bottom.tab: 'workflows'`
  // (l'onglet « Workflows » du bas a été retiré en 0.1.1) — elle est RELUE :
  // largeurs et replis conservés, seul l'onglet du bas retombe sur le
  // terminal.
  it('disposition enregistrée par la 0.1.0 : relue — largeurs et replis conservés, seul l\'onglet du bas retombe sur le terminal', () => {
    localStorage.setItem(
      layoutStorageKey('foo'),
      JSON.stringify({
        version: 2,
        sidebar: { width: 300, tab: 'git', collapsed: true },
        bottom: { height: 260, tab: 'workflows', collapsed: true },
      }),
    );
    expect(loadLayout('foo')).toEqual({
      version: 2,
      sidebar: { width: 300, tab: 'git', collapsed: true },
      bottom: { height: 260, tab: 'terminal', collapsed: true },
    });
  });

  // Un onglet du bas inconnu — autre que celui de la 0.1.0 — reste illisible :
  // la règle « onglet inconnu → défaut » de la persistance s'applique.
  it('bottom.tab inconnu (autre que « workflows ») → défaut', () => {
    localStorage.setItem(
      layoutStorageKey('foo'),
      JSON.stringify({
        version: 2,
        sidebar: { width: 300, tab: 'files', collapsed: false },
        bottom: { height: 240, tab: 'fantaisie', collapsed: false },
      }),
    );
    expect(loadLayout('foo')).toEqual(LAYOUT_DEFAULT);
  });

  // Lot IDE-C (ide.sdd 0.1.1) : les quatre nouveaux onglets de la barre
  // d'activité (Workflows, Artefacts, Flux, Mémoire) sont des onglets de
  // barre latérale valides — mémorisés et restaurés comme les autres.
  it('les nouveaux onglets de la barre d\'activité se mémorisent et se restaurent', () => {
    for (const tab of ['workflows', 'artifacts', 'feed', 'memory'] as const) {
      saveLayout('foo', {
        version: 2,
        sidebar: { width: 300, tab, collapsed: false },
        bottom: { ...LAYOUT_DEFAULT.bottom },
      });
      expect(loadLayout('foo').sidebar.tab).toBe(tab);
    }
  });

  it('deux sandboxes ne se marchent pas dessus', () => {
    saveLayout('foo', {
      version: 2,
      sidebar: { width: 180, tab: 'git', collapsed: false },
      bottom: { height: 200, tab: 'terminal', collapsed: false },
    });
    saveLayout('bar', LAYOUT_DEFAULT);
    expect(loadLayout('foo').sidebar.width).toBe(180);
    expect(loadLayout('bar')).toEqual(LAYOUT_DEFAULT);
  });

  it('JSON illisible → défaut, sans rien écrire dans la console', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const error = vi.spyOn(console, 'error').mockImplementation(() => {});
    localStorage.setItem(layoutStorageKey('foo'), 'not json{{{');
    expect(loadLayout('foo')).toEqual(LAYOUT_DEFAULT);
    expect(warn).not.toHaveBeenCalled();
    expect(error).not.toHaveBeenCalled();
    warn.mockRestore();
    error.mockRestore();
  });

  it('ancien format (clés grid/panels) → défaut, sans avertissement en console', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const error = vi.spyOn(console, 'error').mockImplementation(() => {});
    localStorage.setItem(
      layoutStorageKey('foo'),
      JSON.stringify({
        grid: { root: { type: 'stacked', data: [] } },
        panels: [{ id: 'p1', title: 'Explorer' }],
      }),
    );
    expect(loadLayout('foo')).toEqual(LAYOUT_DEFAULT);
    expect(warn).not.toHaveBeenCalled();
    expect(error).not.toHaveBeenCalled();
    warn.mockRestore();
    error.mockRestore();
  });

  it('version 1 → défaut', () => {
    localStorage.setItem(
      layoutStorageKey('foo'),
      JSON.stringify({
        version: 1,
        sidebar: { width: 300, tab: 'files', collapsed: false },
        bottom: { height: 240, tab: 'terminal', collapsed: false },
      }),
    );
    expect(loadLayout('foo')).toEqual(LAYOUT_DEFAULT);
  });

  it('onglet inconnu → défaut', () => {
    localStorage.setItem(
      layoutStorageKey('foo'),
      JSON.stringify({
        version: 2,
        sidebar: { width: 300, tab: 'search', collapsed: false },
        bottom: { height: 240, tab: 'terminal', collapsed: false },
      }),
    );
    expect(loadLayout('foo')).toEqual(LAYOUT_DEFAULT);
  });

  it('nombre non fini → défaut', () => {
    localStorage.setItem(
      layoutStorageKey('foo'),
      JSON.stringify({
        version: 2,
        sidebar: { width: 'large', tab: 'files', collapsed: false },
        bottom: { height: 240, tab: 'terminal', collapsed: false },
      }),
    );
    expect(loadLayout('foo')).toEqual(LAYOUT_DEFAULT);
  });

  it('valeurs hors bornes → défaut', () => {
    localStorage.setItem(
      layoutStorageKey('foo'),
      JSON.stringify({
        version: 2,
        sidebar: { width: 900, tab: 'files', collapsed: false },
        bottom: { height: 50, tab: 'terminal', collapsed: false },
      }),
    );
    expect(loadLayout('foo')).toEqual(LAYOUT_DEFAULT);
  });

  it('stockage qui lève → défaut, jamais d’exception', () => {
    const getItem = vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('storage refusé');
    });
    expect(() => loadLayout('foo')).not.toThrow();
    expect(loadLayout('foo')).toEqual(LAYOUT_DEFAULT);
    getItem.mockRestore();
  });

  it('saveLayout silencieux si le stockage refuse', () => {
    const setItem = vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('quota dépassé');
    });
    expect(() => saveLayout('foo', LAYOUT_DEFAULT)).not.toThrow();
    setItem.mockRestore();
  });
});

describe('debounce', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('regroupe les appels rapprochés en un seul', () => {
    const fn = vi.fn();
    const debounced = debounce(fn, 400);

    debounced();
    debounced();
    debounced();
    expect(fn).not.toHaveBeenCalled();

    vi.advanceTimersByTime(400);
    expect(fn).toHaveBeenCalledTimes(1);
  });

  it('transmet les arguments du dernier appel', () => {
    const fn = vi.fn();
    const debounced = debounce((x: number) => fn(x), 400);

    debounced(1);
    debounced(2);
    vi.advanceTimersByTime(400);

    expect(fn).toHaveBeenCalledWith(2);
  });
});

describe('Scenario separateur_clavier_et_souris (partie logique pure)', () => {
  it('260 → deux flèches droite → 292 ; demande de 900 → bornée à 480 ; mémorisée ; double-clic → 260', () => {
    // Deux flèches droite depuis la largeur par défaut (pas de 16 px).
    let width = clampSidebar(LAYOUT_DEFAULT.sidebar.width + 2 * ARROW_STEP, 1440, 0);
    expect(width).toBe(292);

    // Une demande de 900 px est bornée à 480 px.
    width = clampSidebar(900, 1440, 0);
    expect(width).toBe(480);

    // La largeur est mémorisée.
    saveLayout('foo', {
      version: 2,
      sidebar: { width, tab: 'files', collapsed: false },
      bottom: { ...LAYOUT_DEFAULT.bottom },
    });
    expect(loadLayout('foo').sidebar.width).toBe(480);

    // Double-clic : retour à la largeur par défaut.
    width = LAYOUT_DEFAULT.sidebar.width;
    expect(width).toBe(260);
  });
});