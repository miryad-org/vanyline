/**
 * Garde `plus_de_dockview` — spec `ide.sdd`, Scenario `plus_de_dockview`.
 *
 * Contrat : « aucun import de dockview, aucune variable `--dv-` et aucune
 * dépendance `dockview-vue` ne figurent dans les sources de `frontend/` ».
 * Ce test lit récursivement `frontend/src` (hors `node_modules`, hors ce
 * fichier) et `frontend/package.json` via `node:fs`, et vérifie qu'aucun
 * fichier `.ts` / `.vue` / `.css` ne contient :
 *   - le mot « dockview » (insensible à la casse),
 *   - la variable `--dv-`,
 *   - la chaîne `dv-default`,
 * et que `package.json` ne déclare aucune dépendance `dockview*`.
 *
 * Assertion supplémentaire « aucun hex » (spec `ide.sdd`, section `Must` :
 * « Couleurs EXCLUSIVEMENT par les jetons de `theme.css` ») :
 * `IdeLayout.vue`, `IdeSplitter.vue`, `IdeTabs.vue`, `IdeShell.vue`,
 * `StatusBar.vue`, `panels/Workflow.vue`, `panels/Explorer.vue`,
 * `panels/GitPanel.vue`, `panels/Editor.vue`, `panels/DiffView.vue`
 * n'emportent AUCUN littéral de couleur `#rgb` / `#rrggbb` (les couleurs
 * viennent exclusivement des jetons de `theme.css`) — regex
 * `/#[0-9a-fA-F]{3,8}\b/` hors lignes de commentaire.
 *
 * Ce fichier est exclu de sa propre analyse (il porte les motifs cherchés).
 */
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const thisFile = fileURLToPath(import.meta.url);
/** `frontend/src/components` */
const here = dirname(thisFile);
/** `frontend/src` */
const srcRoot = join(here, '..');
/** `frontend/package.json` */
const pkgJsonPath = join(here, '..', '..', 'package.json');

/** Motifs interdits dans toute source `.ts` / `.vue` / `.css`. */
const FORBIDDEN: ReadonlyArray<{ label: string; test: (content: string) => boolean }> = [
  { label: '« dockview »', test: (c) => /dockview/i.test(c) },
  { label: '« --dv- »', test: (c) => c.includes('--dv-') },
  { label: '« dv-default »', test: (c) => c.includes('dv-default') },
];

/** Parcourt récursivement `dir` et retourne les fichiers `.ts` / `.vue` / `.css`,
 *  en sautant `node_modules` et ce fichier garde lui-même. */
function collectSources(dir: string, out: string[] = []): string[] {
  for (const entry of readdirSync(dir)) {
    if (entry === 'node_modules') continue;
    const full = join(dir, entry);
    if (full === thisFile) continue;
    const stat = statSync(full);
    if (stat.isDirectory()) {
      collectSources(full, out);
    } else if (/\.(ts|vue|css)$/.test(entry)) {
      out.push(full);
    }
  }
  return out;
}

/** Filtre les lignes de commentaire (simplification demandée par la spec) :
 *  on ignore les lignes dont la première chose non-blanc est un ouvreur de
 *  commentaire (`//`, `/*`, `*`). */
function codeLines(content: string): string[] {
  return content.split('\n').filter((line) => {
    const t = line.trim();
    return !t.startsWith('//') && !t.startsWith('/*') && !t.startsWith('*');
  });
}

describe('garde plus_de_dockview (ide.sdd)', () => {
  it('aucun fichier .ts/.vue/.css de frontend/src ne contient dockview, --dv- ni dv-default', () => {
    const offenders: string[] = [];
    for (const file of collectSources(srcRoot)) {
      const content = readFileSync(file, 'utf8');
      for (const { label, test } of FORBIDDEN) {
        if (test(content)) offenders.push(`${file} contient ${label}`);
      }
    }
    expect(offenders, offenders.join('\n')).toEqual([]);
  });

  it('frontend/package.json ne déclare aucune dépendance dockview*', () => {
    const pkg = JSON.parse(readFileSync(pkgJsonPath, 'utf8')) as Record<string, unknown>;
    const declared = [
      ...Object.keys((pkg.dependencies ?? {}) as Record<string, string>),
      ...Object.keys((pkg.devDependencies ?? {}) as Record<string, string>),
      ...Object.keys((pkg.peerDependencies ?? {}) as Record<string, string>),
      ...Object.keys((pkg.optionalDependencies ?? {}) as Record<string, string>),
    ];
    const dockviewDeps = declared.filter((name) => /dockview/i.test(name));
    expect(dockviewDeps).toEqual([]);
  });

  it("aucun littéral hexadécimal de couleur dans tous les fichiers de l'IDE (ide.sdd, Must)", () => {
    const files = [
      'IdeLayout.vue',
      'IdeSplitter.vue',
      'IdeTabs.vue',
      'IdeShell.vue',
      'StatusBar.vue',
      'panels/Workflow.vue',
      'panels/Explorer.vue',
      'panels/GitPanel.vue',
      'panels/Editor.vue',
      'panels/DiffView.vue',
    ];
    const offenders: string[] = [];
    for (const name of files) {
      const content = readFileSync(join(here, name), 'utf8');
      for (const line of codeLines(content)) {
        if (/#[0-9a-fA-F]{3,8}\b/.test(line)) offenders.push(`${name}: ${line.trim()}`);
      }
    }
    expect(offenders, offenders.join('\n')).toEqual([]);
  });
});