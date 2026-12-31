import type { Extension } from '@codemirror/state';
import { StreamLanguage, syntaxHighlighting } from '@codemirror/language';
import { html } from '@codemirror/lang-html';
import { javascript } from '@codemirror/lang-javascript';
import { json } from '@codemirror/lang-json';
import { markdown } from '@codemirror/lang-markdown';
import { python } from '@codemirror/lang-python';
import { rust } from '@codemirror/lang-rust';
import { vue } from '@codemirror/lang-vue';
import { yaml } from '@codemirror/lang-yaml';
import { dockerFile } from '@codemirror/legacy-modes/mode/dockerfile';
import { toml } from '@codemirror/legacy-modes/mode/toml';
import { dockerfileName } from './dockerfileName';
import { handlebarsMode } from './langHandlebars';
import { sddHighlightStyle, sddMode } from './langSdd';
import { rhaiMode } from './langRhai';

/** Extension de fichier → extensions CodeMirror. Couvre : ts/js/rust (langages
 *  produits) + json/markdown/toml/yaml (config/doc courants) + python
 *  (`.pyi` alias de `.py` : les stubs typés se colorient comme du python)
 *  + vue (`@codemirror/lang-vue` sur base html) + rhai/hbs/handlebars/sdd
 *  (modes `StreamLanguage` maison — cf. `langRhai.ts`/`langHandlebars.ts`/
 *  `langSdd.ts`). `.sdd` rend DEUX extensions : le mode et le
 *  `syntaxHighlighting` de `sddHighlightStyle` (couleurs `--sdd-*`, cf.
 *  `editorLanguage.sdd`) — d'où le tableau, aplati par
 *  `languageExtensionForPath`. Les noms Dockerfile/Containerfile sont traités
 *  hors de cette table, par nom de base (`dockerfileName`), dans
 *  `languageExtensionForPath`. Chemin sans extension connue → aucun langage
 *  (coloration désactivée, pas de plantage). */
const byExtension: Record<string, () => Extension[]> = {
  ts: () => [javascript({ typescript: true })],
  tsx: () => [javascript({ typescript: true, jsx: true })],
  js: () => [javascript()],
  jsx: () => [javascript({ jsx: true })],
  mjs: () => [javascript()],
  cjs: () => [javascript()],
  rs: () => [rust()],
  json: () => [json()],
  md: () => [markdown()],
  markdown: () => [markdown()],
  yaml: () => [yaml()],
  yml: () => [yaml()],
  toml: () => [StreamLanguage.define(toml)],
  py: () => [python()],
  pyi: () => [python()],
  vue: () => [vue({ base: html() })],
  rhai: () => [StreamLanguage.define(rhaiMode)],
  hbs: () => [StreamLanguage.define(handlebarsMode)],
  handlebars: () => [StreamLanguage.define(handlebarsMode)],
  sdd: () => [StreamLanguage.define(sddMode), syntaxHighlighting(sddHighlightStyle)],
};

/** Mapping chemin → (toolchain, languageId LSP) — miroir de
 *  `toolchain_for_path` de la sandbox : rs (rust), ts/tsx/mts/cts +
 *  js/jsx/mjs/cjs + vue (node) + py/pyi (python) + sdd (specdd), et
 *  Dockerfile/Containerfile (+ variantes) → docker/dockerfile évalués par nom de base (helper
 *  `dockerfileName`) AVANT le switch d'extension. Les chemins Ansible
 *  (.yml/.yaml sous `roles`/`playbooks`/`group_vars`/`host_vars`, ou nom de
 *  base playbook) → ansible/ansible, après Dockerfile et avant les
 *  extensions. `null` si non couvert (pas de LSP). */
export function lspToolchainForPath(
  path: string | null,
): { toolchain: string; languageId: string } | null {
  if (!path) return null;
  if (dockerfileName(path)) {
    return { toolchain: 'docker', languageId: 'dockerfile' };
  }
  // Chemin Ansible (miroir `toolchain_for_path` : comparaison `endsWith` sur
  // le chemin complet en minuscules, segments `/` exacts — pas de `includes`).
  const lower = path.toLowerCase();
  if (lower.endsWith('.yml') || lower.endsWith('.yaml')) {
    const segments = lower.split('/');
    const dirs = segments.slice(0, -1);
    const ansibleDir = dirs.some((d) =>
      d === 'roles' || d === 'playbooks' || d === 'group_vars' || d === 'host_vars',
    );
    const base = segments[segments.length - 1];
    const playbookName =
      base === 'site.yml' ||
      base === 'site.yaml' ||
      base === 'playbook.yml' ||
      base === 'playbook.yaml';
    if (ansibleDir || playbookName) {
      return { toolchain: 'ansible', languageId: 'ansible' };
    }
  }
  const ext = path.split('.').pop()?.toLowerCase();
  if (!ext) return null;
  switch (ext) {
    case 'rs':
      return { toolchain: 'rust', languageId: 'rust' };
    case 'ts':
    case 'tsx':
    case 'mts':
    case 'cts':
      return { toolchain: 'node', languageId: 'typescript' };
    case 'js':
    case 'jsx':
    case 'mjs':
    case 'cjs':
      return { toolchain: 'node', languageId: 'javascript' };
    case 'vue':
      return { toolchain: 'node', languageId: 'vue' };
    case 'py':
    case 'pyi':
      return { toolchain: 'python', languageId: 'python' };
    // `.sdd` → serveur LSP SpecDD (editorLanguage.sdd, Exposes règle 3 ; miroir
    // `toolchain_for_path` de la sandbox — `tools_impl.sdd`, FR-9 de
    // dsd/sandbox/specdd.md) : l'éditeur et les outils MCP joignent le même
    // serveur pour un même chemin.
    case 'sdd':
      return { toolchain: 'specdd', languageId: 'specdd' };
    default:
      return null;
  }
}

/** `rootUri` LSP dérivé du répertoire contenant `path` — `@codemirror/lsp-client` ne
 *  déduit jamais `rootUri` lui-même (vaut `null` si non fourni). Un LSP JS/TS remonte
 *  l'arborescence depuis la racine fournie pour trouver `package.json`/
 *  `node_modules` : un répertoire *sous* le projet suffit (pas besoin d'être pile
 *  dessus), donc le répertoire du fichier ouvert convient même profondément niché.
 *  Sans ce `rootUri`, le process retombe sur son cwd de spawn (racine du monorepo) —
 *  qui ne correspond au vrai projet que par coïncidence (rust ici, `Cargo.toml` y
 *  vit) ; pour un sous-projet comme `frontend/` (node/ts), ça ne trouve jamais le
 *  bon `node_modules` même après un `npm install` réel — trouvé en usage réel.
 *  Fichier à la racine (pas de `/`) → `file:///` (racine du workspace). */
export function dirRootUri(path: string): string {
  const idx = path.lastIndexOf('/');
  const dir = idx === -1 ? '' : path.slice(0, idx);
  return `file:///${dir}`;
}

/** Retourne l'extension CodeMirror pour `path`, déduite de son extension de
 *  fichier, ou de son nom de base pour les noms Dockerfile/Containerfile (pas
 *  d'extension à proprement parler). `null`/pas d'extension reconnue → tableau
 *  vide (texte brut). */
export function languageExtensionForPath(path: string | null): Extension[] {
  if (!path) return [];
  if (dockerfileName(path)) return [StreamLanguage.define(dockerFile)];
  const ext = path.split('.').pop()?.toLowerCase();
  const factory = ext ? byExtension[ext] : undefined;
  return factory ? factory() : [];
}
