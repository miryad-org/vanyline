import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { useFavorites, type Favorite } from './favorites';

// Tests dérivés du Scenario `favoris_memorises` de
// frontend/src/components/shell/shell.sdd (binaire Exposes « favorites.ts »),
// plus la mémoire localStorage figée par des tests de couverture.

const STORAGE_KEY = 'vanyline.nav.favorites';

function project(name: string): Favorite {
  return { kind: 'project', project: name, name };
}

function sandbox(proj: string, name: string): Favorite {
  return { kind: 'sandbox', project: proj, name };
}

/** Les favoris mémorisés dans le stockage (liste vide si clé absente). */
function stored(): Favorite[] {
  return JSON.parse(localStorage.getItem(STORAGE_KEY) ?? '[]') as Favorite[];
}

describe('useFavorites (Scenario: favoris_memorises)', () => {
  beforeEach(() => {
    localStorage.clear();
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('stockage vide : liste vide et isFavorite faux', () => {
    const { favorites, isFavorite } = useFavorites();
    expect(favorites.value).toEqual([]);
    expect(isFavorite(project('vynil'))).toBe(false);
  });

  it('projet puis sandbox présents, un second toggle du projet le retire', () => {
    const { favorites, isFavorite, toggle } = useFavorites();

    toggle(project('vynil'));
    expect(isFavorite(project('vynil'))).toBe(true);

    toggle(sandbox('vanyline', 'base'));
    expect(isFavorite(sandbox('vanyline', 'base'))).toBe(true);
    expect(favorites.value).toHaveLength(2);

    toggle(project('vynil'));
    expect(isFavorite(project('vynil'))).toBe(false);
    expect(favorites.value.map((f) => f.name)).toEqual(['base']);

    // La liste est mémorisée au fur et à mesure.
    expect(stored()).toEqual([{ kind: 'sandbox', project: 'vanyline', name: 'base' }]);
  });

  it('jamais plus de 8 entrées : la plus ancienne sort quand on ajoute la 9ᵉ', () => {
    const { favorites, toggle } = useFavorites();

    for (let i = 0; i < 9; i += 1) {
      toggle(project(`p${i}`));
    }

    expect(favorites.value).toHaveLength(8);
    // p0 (la plus ancienne) est sortie ; l'ordre des autres est conservé.
    expect(favorites.value.map((f) => f.name)).toEqual(['p1', 'p2', 'p3', 'p4', 'p5', 'p6', 'p7', 'p8']);
    expect(stored()).toHaveLength(8);
  });

  it('pas de doublon (identité = kind + project + name)', () => {
    const { favorites, toggle } = useFavorites();

    toggle(project('demo'));
    toggle(project('demo'));
    expect(favorites.value).toEqual([]);

    // Le même nom sous deux kinds distincts ne se déduplique pas.
    toggle({ kind: 'project', project: 'demo', name: 'demo' });
    toggle({ kind: 'sandbox', project: 'demo', name: 'demo' });
    expect(favorites.value).toHaveLength(2);
  });

  it('stockage illisible : liste vide sans erreur', () => {
    localStorage.setItem(STORAGE_KEY, 'not json{{{');
    expect(() => useFavorites()).not.toThrow();
    expect(useFavorites().favorites.value).toEqual([]);

    localStorage.setItem(STORAGE_KEY, JSON.stringify({ nope: true }));
    expect(useFavorites().favorites.value).toEqual([]);

    localStorage.setItem(STORAGE_KEY, JSON.stringify([{ bad: 1 }, null, 42]));
    expect(useFavorites().favorites.value).toEqual([]);
  });

  it('stockage refusé à la lecture : liste vide sans erreur', () => {
    vi.spyOn(localStorage, 'getItem').mockImplementation(() => {
      throw new Error('stockage refusé');
    });
    expect(() => useFavorites()).not.toThrow();
    expect(useFavorites().favorites.value).toEqual([]);
  });

  it('stockage refusé à l’écriture : aucune exception', () => {
    const { favorites, toggle } = useFavorites();
    vi.spyOn(localStorage, 'setItem').mockImplementation(() => {
      throw new Error('quota dépassé');
    });

    expect(() => toggle(project('vynil'))).not.toThrow();
    // La liste reste réactive en mémoire pour la session.
    expect(favorites.value).toHaveLength(1);
  });

  it('rechargement : une nouvelle instance relit la liste mémorisée', () => {
    const a = useFavorites();
    a.toggle(project('vynil'));
    a.toggle(sandbox('vanyline', 'base'));

    const b = useFavorites();
    expect(b.favorites.value).toEqual(a.favorites.value);
    expect(b.isFavorite(project('vynil'))).toBe(true);
  });
});