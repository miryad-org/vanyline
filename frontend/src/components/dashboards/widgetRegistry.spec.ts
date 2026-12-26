import { readFileSync, readdirSync, existsSync } from 'node:fs';
import { join } from 'node:path';
import { homedir } from 'node:os';
import { describe, expect, it } from 'vitest';
import { WIDGET_TYPES, canMount, lookup } from './widgetRegistry';
import type { WidgetType } from './widgetRegistry';

// Scenarios de widgetRegistry.sdd. Le test d'alignement lit les noms dans
// app/src/dashboards/registry.rs (les onze types de domaine, `feed` et `memory` ajoutés
// en alpha.21, `usage` pour l'observabilité) et dans le registre de la crate miryad-core
// (les six types génériques de `GENERIC_TYPES`) et les compare à la table frontend.

const DIX_SEPT: WidgetType[] = [
  'artifacts',
  'bar',
  'chat',
  'code-health',
  'dashboards',
  'feed',
  'markdown',
  'memory',
  'mermaid',
  'pie',
  'projects',
  'runs',
  'sandboxes',
  'scripted',
  'timeseries',
  'usage',
  'workflows',
];

/** Noms des types de domaine déclarés dans app/src/dashboards/registry.rs. */
function nomsDuRegistreApp(): string[] {
  // Chemin résolu depuis le cwd (le workspace npm lance vitest dans `frontend/`) ; à
  // défaut, on remonte les parents jusqu'au dépôt.
  let repertoire = process.cwd();
  let chemin = '';
  for (;;) {
    const candidat = join(repertoire, 'app', 'src', 'dashboards', 'registry.rs');
    if (existsSync(candidat)) {
      chemin = candidat;
      break;
    }
    const parent = join(repertoire, '..');
    if (parent === repertoire) throw new Error('app/src/dashboards/registry.rs introuvable');
    repertoire = parent;
  }
  const source = readFileSync(chemin, 'utf8');
  const noms = [...source.matchAll(/WidgetTypeDef::new\(\s*"([^"]+)"/g)].map((m) => m[1] as string);
  expect(noms.length, "le registre de l'app déclare onze types").toBe(11);
  return noms;
}

/** Noms des types génériques de la crate (`GENERIC_TYPES` de miryad-core). */
function nomsDeLaCrate(): string[] {
  // Le source de miryad-core vit sous le registre cargo ; sans lui (machine sans build
  // Rust), le repli fige les six noms de miryad-core 0.5.0.
  const racine = join(homedir(), '.cargo', 'registry', 'src');
  if (existsSync(racine)) {
    for (const index of readdirSync(racine)) {
      const base = join(racine, index);
      if (!existsSync(base)) continue;
      for (const crate of readdirSync(base).sort().reverse()) {
        const fichier = join(base, crate, 'src', 'dashboards', 'registry.rs');
        if (!crate.startsWith('miryad-core-') || !existsSync(fichier)) continue;
        const source = readFileSync(fichier, 'utf8');
        const match = source.match(/GENERIC_TYPES:\s*\[&str;\s*\d+\]\s*=\s*\[([^\]]+)\]/);
        if (match === null) continue;
        return [...match[1]!.matchAll(/"([^"]+)"/g)].map((m) => m[1] as string);
      }
    }
  }
  // Repli documenté : miryad-core 0.5.0, `dashboards/registry.rs`, `GENERIC_TYPES`.
  return ['bar', 'markdown', 'mermaid', 'pie', 'scripted', 'timeseries'];
}

describe('widgetRegistry', () => {
  // Comptage adapté (même décision que le registre de l'app, app/src/dashboards/registry.rs) :
  // dix-sept types après l'ajout de `usage` (`dsd/workspaces/observability.md#FR-15`,
  // UsageWidget.sdd) — onze types de domaine et les six génériques.
  it('Scenario: les types connus — les dix-sept noms, avec leurs needs', () => {
    expect(Object.keys(WIDGET_TYPES).sort()).toEqual([...DIX_SEPT].sort());
    expect(WIDGET_TYPES.artifacts.needs).toStrictEqual({ project: true, sandbox: false });
    expect(WIDGET_TYPES['code-health'].needs).toStrictEqual({ project: false, sandbox: true });
    expect(WIDGET_TYPES.dashboards.needs).toStrictEqual({ project: true, sandbox: false });
    expect(WIDGET_TYPES.feed.needs).toStrictEqual({ project: true, sandbox: false });
    expect(WIDGET_TYPES.memory.needs).toStrictEqual({ project: true, sandbox: false });
    expect(WIDGET_TYPES.usage.needs).toStrictEqual({ project: true, sandbox: false });
    expect(WIDGET_TYPES.workflows.needs).toStrictEqual({ project: true, sandbox: false });
    for (const type of ['bar', 'chat', 'markdown', 'mermaid', 'pie', 'projects', 'runs', 'sandboxes', 'scripted', 'timeseries'] as WidgetType[]) {
      expect(WIDGET_TYPES[type].needs, `besoins de ${type}`).toStrictEqual({ project: false, sandbox: false });
    }
  });

  // Champ `fill` (widgetRegistry.sdd, Exposes, 2026-12-23) : les types sans hauteur
  // propre reçoivent du moteur (DashboardRenderer.sdd) une hauteur fixe ; les autres
  // widgets ont la hauteur de leur contenu.
  it('champ fill : vrai pour chat, timeseries, bar, pie ; faux pour les autres', () => {
    const fill = ['chat', 'timeseries', 'bar', 'pie'] as WidgetType[];
    for (const type of DIX_SEPT) {
      expect(WIDGET_TYPES[type].fill, `fill de ${type}`).toBe(fill.includes(type));
    }
  });

  it("alignement sur le registre de l'app : les onze noms de registry.rs et les six de la crate", () => {
    const attente = [...nomsDuRegistreApp(), ...nomsDeLaCrate()].sort();
    expect(Object.keys(WIDGET_TYPES).sort()).toStrictEqual(attente);
    expect(attente).toHaveLength(17);
  });

  it('Scenario: type inconnu — lookup("hologramme") rend undefined', () => {
    expect(lookup('hologramme')).toBeUndefined();
  });

  it('Scenario: contexte manquant — code-health sans sandbox ne se monte pas', () => {
    expect(canMount('code-health', {})).toBe(false);
    expect(canMount('code-health', { project: 'demo' })).toBe(false);
    expect(canMount('code-health', { sandbox: 'sb1' })).toBe(true);
    expect(canMount('workflows', { project: 'demo' })).toBe(true);
    expect(canMount('runs', {})).toBe(true);
    expect(canMount('hologramme', {})).toBe(false);
  });

  it('feed exige un projet : sans projet le widget ne se monte pas (FeedWidget.sdd, Scenario: sans projet)', () => {
    expect(canMount('feed', {})).toBe(false);
    expect(canMount('feed', { sandbox: 'sb1' })).toBe(false);
    expect(canMount('feed', { project: 'demo' })).toBe(true);
  });

  it('memory exige un projet : sans projet le widget ne se monte pas (MemoryWidget.sdd, Exposes)', () => {
    expect(canMount('memory', {})).toBe(false);
    expect(canMount('memory', { sandbox: 'sb1' })).toBe(false);
    expect(canMount('memory', { project: 'demo' })).toBe(true);
  });

  // `usage` (registry.sdd, Scenario: type_usage) : admis sur `project/…` et `sandbox/…`,
  // refusé sur `home`. La route sandbox porte les deux params (`/p/:projectName/s/:sandboxName`),
  // donc `needs: { project: true, sandbox: false }` couvre les deux écrans — comme `workflows`.
  it('usage exige un projet : ni sur l\'accueil, ni sans contexte (UsageWidget.sdd, registry.sdd type_usage)', () => {
    expect(canMount('usage', {})).toBe(false);
    expect(canMount('usage', { sandbox: 'sb1' })).toBe(false);
    expect(canMount('usage', { project: 'demo' })).toBe(true);
    expect(canMount('usage', { project: 'demo', sandbox: 'sb1' })).toBe(true);
  });

  it('les composants lourds (bar, pie, mermaid) se chargent à la demande', () => {
    for (const type of ['bar', 'pie', 'mermaid'] as WidgetType[]) {
      const { component } = WIDGET_TYPES[type]!;
      expect(typeof component, `chargement paresseux de ${type}`).toBe('function');
      // Une importation statique rendrait un composant (objet) ; un chargeur dynamique
      // est une fonction sans rendu.
      expect((component as { render?: unknown }).render, `pas de composant statique pour ${type}`).toBeUndefined();
    }
  });
});