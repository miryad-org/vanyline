/**
 * Garde des couleurs de l'IDE — spec `ide.sdd`.
 *
 * Deux contrats :
 *
 * 1. Scenario `plus_de_dockview` : « aucun import de dockview, aucune variable
 *    `--dv-` et aucune dépendance `dockview-vue` ne figurent dans les sources
 *    de `frontend/` ». Ce test lit récursivement `frontend/src` (hors
 *    `node_modules`, hors ce fichier) et `frontend/package.json` via
 *    `node:fs`, et vérifie qu'aucun fichier `.ts` / `.vue` / `.css` ne
 *    contient le mot « dockview » (insensible à la casse), la variable
 *    `--dv-`, la chaîne `dv-default`, et que `package.json` ne déclare aucune
 *    dépendance `dockview*`.
 *
 * 2. Scenario `aucune couleur en dur autour de l'IDE` : pour `App.vue`,
 *    `MenuBar.vue`, `StatusBar.vue`, `panels/Terminal.vue`,
 *    `panels/Editor.vue`, `panels/DiffView.vue`, `panels/editorTheme.ts` et
 *    `style.css`, aucune ligne de code ne porte de littéral `#rgb` /
 *    `#rrggbb[aa]`, de `rgb()` / `rgba()`, ni les couleurs nommées
 *    `white` / `black` — les nuances viennent des jetons de `theme.css`, au
 *    besoin par `color-mix`.
 *
 * Les deux Scenarios visuels de la barre de menu et de la barre d'état
 * (`barre de menu au thème`, `barre d'état lisible`) sont vérifiés par garde
 * source ici : ce sont des règles CSS, sans comportement observable en jsdom.
 *
 * Ce fichier est exclu de sa propre analyse (il porte les motifs cherchés).
 */
import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs';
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

/** Fichiers couverts par le Scenario `aucune couleur en dur autour de l'IDE`
 *  (chemins relatifs à `frontend/src`). */
const IDE_COLOR_FILES: readonly string[] = [
  'App.vue',
  'components/MenuBar.vue',
  'components/StatusBar.vue',
  'components/panels/Terminal.vue',
  'components/panels/Editor.vue',
  'components/panels/DiffView.vue',
  'components/panels/editorTheme.ts',
  'components/panels/MemoryEditor.vue',
  'components/panels/MarkdownPreview.vue',
  'components/panels/ImagePreview.vue',
  'style.css',
];

/** Motifs de couleur interdits dans une ligne de code de ces fichiers.
 *  `white-space` (propriété CSS) n'est pas une couleur nommée : le
 *  négatif anticipé l'écarte. */
const COLOR_LITERALS: ReadonlyArray<{ label: string; re: RegExp }> = [
  { label: 'littéral hexadécimal', re: /#[0-9a-fA-F]{3,8}\b/ },
  { label: 'rgb()/rgba()', re: /\brgba?\(/ },
  { label: 'couleur nommée « white »', re: /\bwhite\b(?!-)/ },
  { label: 'couleur nommée « black »', re: /\bblack\b(?!-)/ },
];

/** Corps de la première règle dont la liste de sélecteurs contient
 *  exactement `selector` (règles de premier niveau). Le sélecteur est relu
 *  depuis la accolade fermante précédente : balises `<style>` et commentaires
 *  sont écartés, et chaque élément d'une liste (sur plusieurs lignes) ne retient
 *  que sa dernière ligne. */
function bodyOf(source: string, selector: string): string | null {
  const re = /\{([^}]*)\}/g;
  let match: RegExpExecArray | null;
  while ((match = re.exec(source)) !== null) {
    const before = source.slice(0, match.index);
    const head = before
      .slice(before.lastIndexOf('}') + 1)
      .replace(/<[^>]*>/g, '\n')
      .replace(/\/\*[\s\S]*?\*\//g, '\n');
    const selectors = head
      .split(',')
      .map((part) => part.trim().split('\n').pop()?.trim() ?? '')
      .filter((s) => s !== '');
    if (selectors.includes(selector)) return match[1] ?? '';
  }
  return null;
}

function read(name: string): string {
  return readFileSync(join(srcRoot, name), 'utf8');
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
      'panels/MemoryEditor.vue',
      'panels/MarkdownPreview.vue',
      'panels/ImagePreview.vue',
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

  it("aucune couleur en dur autour de l'IDE (ide.sdd, Scenario « aucune couleur en dur autour de l'IDE »)", () => {
    const offenders: string[] = [];
    for (const name of IDE_COLOR_FILES) {
      const path = join(srcRoot, name);
      if (!existsSync(path)) {
        offenders.push(`${name} : fichier absent`);
        continue;
      }
      for (const line of codeLines(readFileSync(path, 'utf8'))) {
        for (const { label, re } of COLOR_LITERALS) {
          if (re.test(line)) offenders.push(`${name}: ${label} — ${line.trim()}`);
        }
      }
    }
    expect(offenders, offenders.join('\n')).toEqual([]);
  });

  // Scenario « barre d'état lisible » (ide.sdd) : fond `--surface`, bordure
  // `--border` (jamais un aplat `--accent`), textes en `--muted`, survol en
  // `--text`. L'état de santé se distingue par le texte et un symbole
  // (déjà couvert par StatusBar.spec.ts).
  describe("Scenario: barre d'état lisible", () => {
    it('la barre est sur --surface, séparée du contenu par une bordure --border', () => {
      const bar = bodyOf(read('components/StatusBar.vue'), '.statusbar');
      expect(bar, 'règle .statusbar introuvable').not.toBeNull();
      expect(bar).toMatch(/background:\s*var\(--surface\)/);
      expect(bar).toMatch(/border-top:\s*1px solid var\(--border\)/);
      // Jamais un aplat `--accent` : la barre ne porte aucune couleur d'accent.
      expect(bar).not.toMatch(/var\(--accent/);
    });

    it('ses textes sont en --muted et le survol en --text', () => {
      const source = read('components/StatusBar.vue');
      expect(bodyOf(source, '.statusbar')).toMatch(/color:\s*var\(--muted\)/);
      // Les liens du fil d'Ariane héritent de la couleur de la barre
      // (`AppBreadcrumb`, `.breadcrumb--in-bar { color: inherit }`).
      expect(source).toMatch(/\.health:hover[^{]*\{[^}]*color:\s*var\(--text\)/);
      expect(source).toMatch(/\.item:hover[^{]*\{[^}]*color:\s*var\(--text\)/);
    });
  });

  // Scenario « barre de menu au thème » (ide.sdd) : bandeau sur `--surface`
  // bordé de `--border`, libellés en `--muted` survolés/ouverts en `--text`
  // sur `--surface-2`, menu déroulant sur `--surface-2` bordé de `--border`,
  // entrée surlignée sur `--accent-bg`.
  describe('Scenario: barre de menu au thème', () => {
    it('le bandeau du haut est sur --surface avec une bordure --border', () => {
      const source = read('App.vue');
      const bar = bodyOf(source, '.topbar');
      expect(bar, 'règle .topbar introuvable').not.toBeNull();
      expect(bar).toMatch(/background:\s*var\(--surface\)/);
      expect(bar).toMatch(/border-bottom:\s*1px solid var\(--border\)/);
      expect(bar).toMatch(/color:\s*var\(--muted\)/);
      expect(bar).not.toMatch(/var\(--accent/);
      // Le fond de la coquille IDE est celui du thème.
      expect(bodyOf(source, '.shell-ide')).toMatch(/background:\s*var\(--bg\)/);
    });

    it('les libellés sont en --muted, survolés ou ouverts en --text sur --surface-2', () => {
      const source = read('components/MenuBar.vue');
      expect(bodyOf(source, '.trigger')).toMatch(/color:\s*var\(--muted\)/);
      for (const selector of ['.trigger:hover', '.trigger[data-highlighted]', ".trigger[data-state='open']"]) {
        const body = bodyOf(source, selector);
        expect(body, `règle ${selector} introuvable`).not.toBeNull();
        expect(body).toMatch(/background:\s*var\(--surface-2\)/);
        expect(body).toMatch(/color:\s*var\(--text\)/);
      }
    });

    it("le menu déroulant est sur --surface-2 bordé de --border, l'entrée surlignée sur --accent-bg", () => {
      const source = read('components/MenuBar.vue');
      const content = bodyOf(source, '[data-reka-menubar-content]');
      expect(content, 'règle du menu déroulant introuvable').not.toBeNull();
      expect(content).toMatch(/background-color:\s*var\(--surface-2\)/);
      expect(content).toMatch(/border:\s*1px solid var\(--border\)/);
      const highlighted = bodyOf(source, "[data-reka-menubar-content] [role='menuitem'][data-highlighted]");
      expect(highlighted, "règle de l'entrée surlignée introuvable").not.toBeNull();
      expect(highlighted).toMatch(/background:\s*var\(--accent-bg\)/);
      expect(bodyOf(source, "[data-reka-menubar-content] [role='separator']")).toMatch(/var\(--border\)/);
    });
  });
});