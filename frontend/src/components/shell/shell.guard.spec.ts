// Test de garde (contrat : ./shell.sdd). Pas de rendu pour les déclarations CSS :
// on lit les sources. Les regex tolèrent les espaces.
/// <reference types="node" />
import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const SHELL_DIR = dirname(fileURLToPath(import.meta.url));
const FRONTEND_SRC = resolve(SHELL_DIR, '../..');
const THEME_CSS = join(FRONTEND_SRC, 'theme.css');
const APP_NAV = join(SHELL_DIR, 'AppNav.vue');
const ASSISTANT_PANEL = join(SHELL_DIR, 'AssistantPanel.vue');

const TOKENS: Record<string, string> = {
  '--bg': '#0f1012',
  '--surface': '#16181b',
  '--surface-2': '#1d2024',
  '--border': '#2a2e33',
  '--text': '#e8eaed',
  '--muted': '#9aa1ab',
  '--accent': '#8b9bff',
  '--accent-bg': '#1f2547',
  '--accent-text': '#c4ccff',
  '--ok': '#4ade80',
  '--warn': '#fbbf24',
  '--err': '#f87171',
};

/** Corps de la première règle `selector { … }` (sélecteur exact). */
function ruleBody(source: string, selector: string): string {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const re = new RegExp(`(?:^|\\})\\s*${escaped}\\s*\\{([^}]*)\\}`, 'm');
  const match = re.exec(source);
  if (!match) throw new Error(`règle introuvable : ${selector}`);
  return match[1] ?? '';
}

function luminance(hex: string): number {
  const channels = [1, 3, 5].map((i) => {
    const c = parseInt(hex.slice(i, i + 2), 16) / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  const [r = 0, g = 0, b = 0] = channels;
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a: string, b: string): number {
  const la = luminance(a);
  const lb = luminance(b);
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
}

const HEX = /#[0-9a-fA-F]{3,8}\b/;

describe('shell — jetons_du_theme', () => {
  const css = readFileSync(THEME_CSS, 'utf8');
  const root = ruleBody(css, ':root');

  it('définit les douze jetons de couleur sur :root avec les valeurs de shell.sdd', () => {
    for (const [name, value] of Object.entries(TOKENS)) {
      const re = new RegExp(`${name}\\s*:\\s*${value}\\s*;`, 'i');
      expect(root, `jeton ${name}`).toMatch(re);
    }
  });

  it('définit les polices et la hauteur du rail/barre', () => {
    expect(root).toMatch(/--font-sans\s*:[^;]*Inter[^;]*system-ui/);
    expect(root).toMatch(/--font-mono\s*:[^;]*JetBrains Mono[^;]*monospace/);
    expect(root).toMatch(/--nav-h\s*:/);
  });

  it("ni AppNav.vue ni AssistantPanel.vue ne contiennent de couleur hexadécimale", () => {
    expect(HEX.test(readFileSync(APP_NAV, 'utf8'))).toBe(false);
    expect(HEX.test(readFileSync(ASSISTANT_PANEL, 'utf8'))).toBe(false);
  });
});

describe('shell — contraste (Must)', () => {
  it('--text et --muted atteignent 4,5:1 sur --bg, --surface et --surface-2', () => {
    for (const fg of ['--text', '--muted']) {
      for (const bg of ['--bg', '--surface', '--surface-2']) {
        expect(contrast(TOKENS[fg] ?? '', TOKENS[bg] ?? ''), `${fg} sur ${bg}`).toBeGreaterThanOrEqual(4.5);
      }
    }
  });
});

describe('shell — nav_barre_sous_md', () => {
  const source = readFileSync(APP_NAV, 'utf8');

  it('une règle @media (max-width: 767px) bascule la nav en barre inférieure, entrée à var(--ctl-h)', () => {
    const block = /@media\s*\(\s*max-width\s*:\s*767px\s*\)\s*\{([\s\S]*)/.exec(source);
    expect(block).not.toBeNull();
    expect(block?.[1] ?? '').toMatch(/min-height\s*:\s*var\(--ctl-h\)/);
    expect(block?.[1] ?? '').toMatch(/bottom|flex-direction\s*:\s*row/);
  });
});

describe('shell — rail_aligne', () => {
  const source = readFileSync(APP_NAV, 'utf8');

  it('les entrées partagent une largeur imposée (rail moins ses marges), jamais la largeur du contenu', () => {
    const link = ruleBody(source, '.app-nav-link');
    // Largeur explicite « 100% moins les marges » (rail 60 px, marges 6 px de chaque côté)
    // ou équivalent stretch ; jamais l'absence de largeur (contenu).
    const largeurExplicite =
      /width\s*:\s*calc\(\s*100%\s*-\s*\d+(\.\d+)?px\s*\)/.test(link) ||
      /align-self\s*:\s*stretch/.test(link);
    expect(largeurExplicite, 'largeur explicite imposée par .app-nav-link').toBe(true);
    expect(link, 'box-sizing compatible avec la largeur imposée').toMatch(
      /box-sizing\s*:\s*border-box/,
    );
  });

  it('le bouton de menu ne se rétrécit pas à son contenu', () => {
    const button = ruleBody(source, '.app-nav-button');
    expect(button).not.toMatch(/width\s*:\s*(auto|fit-content|max-content|min-content|-moz-fit-content|-webkit-fit-content)/);
  });

  it('les icônes sont centrées dans cette boîte commune', () => {
    const link = ruleBody(source, '.app-nav-link');
    expect(link).toMatch(/align-items\s*:\s*center/);
  });

  it("sous md la largeur imposée cède le pas à la barre d'onglets (flex: 1, margin: 0, width: auto)", () => {
    const block = /@media\s*\(\s*max-width\s*:\s*767px\s*\)\s*\{([\s\S]*)/.exec(source);
    const small = block?.[1] ?? '';
    expect(small).toMatch(/\.app-nav-link\s*\{[^}]*flex\s*:\s*1[^}]*margin\s*:\s*0[^}]*width\s*:\s*auto/);
  });
});

describe('shell — notifications avec les paramètres', () => {
  const source = readFileSync(APP_NAV, 'utf8');

  it('à partir de md : le groupe secondaire (Notifications, Paramètres) est la liste du bas du rail', () => {
    // La nav partage l'espace entre la liste du haut et celle du bas : le groupe
    // secondaire est plaqué en bas du rail (justify-content: space-between).
    const nav = ruleBody(source, '.app-nav');
    expect(nav).toMatch(/justify-content\s*:\s*space-between/);
    expect(source).toMatch(/app-nav-list--bottom/);
  });

  it("sous 768 px : le groupe secondaire est calé contre le bord DROIT de la barre, sans s'étirer ni d'espace après « Paramètres »", () => {
    const block = /@media\s*\(\s*max-width\s*:\s*767px\s*\)\s*\{([\s\S]*)/.exec(source);
    const small = block?.[1] ?? '';
    const groupe = /\.app-nav-list--bottom\s*\{([^}]*)\}/.exec(small);
    expect(groupe, 'règle .app-nav-list--bottom sous md').not.toBeNull();
    const body = groupe?.[1] ?? '';
    // Calé à droite…
    expect(body).toMatch(/margin-left\s*:\s*auto/);
    // …sans s'étirer sur la barre (les entrées principales prennent la largeur restante).
    expect(body).toMatch(/flex\s*:\s*none|flex-grow\s*:\s*0/);
    // …et sans espace après « Paramètres » : aucun padding droit au groupe.
    expect(body).not.toMatch(/padding-right\s*:\s*[1-9]/);
  });
});

describe('shell — menu à la hauteur de son bouton', () => {
  const source = readFileSync(APP_NAV, 'utf8');

  it("à partir de md : le menu s'ouvre à droite du bouton, son haut aligné sur le haut du bouton", () => {
    const dropdown = ruleBody(source, '.app-nav-dropdown');
    // À droite du rail (entrée), jamais ancré en bas (le menu monterait hors de l'écran).
    expect(dropdown).toMatch(/left\s*:\s*calc\(\s*100%\s*\+\s*\d+(\.\d+)?px\s*\)/);
    expect(dropdown).toMatch(/top\s*:\s*0/);
    expect(dropdown, 'pas d\'ancrage bottom: 0').not.toMatch(/bottom\s*:\s*0\s*;/);
  });

  it("sous 768 px : le menu s'ouvre au-dessus de son bouton et tient entièrement dans l'écran", () => {
    const block = /@media\s*\(\s*max-width\s*:\s*767px\s*\)\s*\{([\s\S]*)/.exec(source);
    const small = block?.[1] ?? '';
    const dropdown = /\.app-nav-dropdown\s*\{([^}]*)\}/.exec(small);
    expect(dropdown, 'règle .app-nav-dropdown sous md').not.toBeNull();
    const body = dropdown?.[1] ?? '';
    // Au-dessus du bouton…
    expect(body).toMatch(/bottom\s*:\s*calc\(\s*100%/);
    // …et contraint pour rester dans l'écran quelle que soit sa longueur.
    expect(body).toMatch(/max-height\s*:/);
    expect(body).toMatch(/overflow[^:]*:\s*(auto|scroll)/);
  });
});

describe('shell — panneau_feuille_sous_md', () => {
  const source = readFileSync(ASSISTANT_PANEL, 'utf8');

  it('sous 768px : position fixed plein écran ; à partir de md : colonne de 340px', () => {
    const small = /@media\s*\(\s*max-width\s*:\s*767px\s*\)\s*\{([\s\S]*?)\n\}/.exec(source);
    expect(small?.[1] ?? '').toMatch(/position\s*:\s*fixed/);
    expect(small?.[1] ?? '').toMatch(/inset\s*:\s*0/);
    const wide = /@media\s*\(\s*min-width\s*:\s*768px\s*\)\s*\{([\s\S]*?)\n\}/.exec(source);
    expect(wide?.[1] ?? '').toMatch(/width\s*:\s*340px/);
  });

  it('plein largeur : le panneau prend flex: 1 et masque ses frères montés (:has), sans que l\'appelant gère quoi que ce soit', () => {
    expect(source).toMatch(/\.assistant-panel--full[^{]*\{[^}]*flex\s*:\s*1/);
    expect(source).toMatch(/:has\(\s*>\s*\.assistant-panel--full\s*\)\s*>\s*:not\(\.assistant-panel\)\s*\{[^}]*display\s*:\s*none/);
  });

  it('sous md : ni poignée ni bouton (masqués par CSS, en plus du v-if)', () => {
    const small = /@media\s*\(\s*max-width\s*:\s*767px\s*\)\s*\{([\s\S]*?)\n\}/.exec(source);
    const body = small?.[1] ?? '';
    expect(body).toMatch(/\.assistant-panel-handle/);
    expect(body).toMatch(/\.assistant-panel-full/);
    expect(body).toMatch(/display\s*:\s*none/);
  });
});

// Sous 768 px, `top` doit être relâché : avec `top` ET `bottom`, le menu est écrasé.
describe('menu sous 768 px — hauteur', () => {
  it('la règle étroite repose top: auto avec son bottom', () => {
    const source = readFileSync(join(dirname(fileURLToPath(import.meta.url)), 'AppNav.vue'), 'utf8');
    const narrow = source.slice(source.indexOf('@media (max-width: 767px)'));
    expect(narrow).toMatch(/\.app-nav-dropdown \{[^}]*top: auto;[^}]*bottom:/);
  });
});

// Scenario « barre du bas et en-tête sur téléphone » (shell.sdd).
describe('téléphone — libellés séparés et icônes sur une ligne', () => {
  const narrow = (relative: string) => {
    const source = readFileSync(join(SHELL_DIR, relative), 'utf8');
    return source.slice(source.indexOf('@media (max-width: 767px)'));
  };

  it('le groupe secondaire de la barre du bas a une marge latérale', () => {
    expect(narrow('AppNav.vue')).toMatch(/\.app-nav-list--bottom \.app-nav-link \{[^}]*padding: 4px 6px;/);
  });

  it('les commandes de la barre de contexte ne s\'enroulent pas', () => {
    expect(narrow('../dashboards/DashboardScreen.vue')).toMatch(
      /\.dashboard-screen__actions \{[^}]*flex-wrap: nowrap;/,
    );
  });
});
