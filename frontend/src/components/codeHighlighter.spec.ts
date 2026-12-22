import { describe, expect, it, vi } from 'vitest';
import { codeHighlighter } from './codeHighlighter';

// Injection du port à la racine (`ToolsetForm.sdd`, Must : « Le frontend fournit ce port
// à la racine de l'application, pas seulement dans le chat »). `main.ts` monte
// l'application à l'import : `createApp` et les plugins sont remplacés pour vérifier
// que la racine fournit bien `vanyline.codeHighlighter`.
const { provideSpy, useSpy, mountSpy } = vi.hoisted(() => {
  const provideSpy = vi.fn();
  const useSpy = vi.fn();
  const mountSpy = vi.fn();
  const app = { provide: provideSpy, use: useSpy, mount: mountSpy };
  useSpy.mockReturnValue(app);
  return { provideSpy, useSpy, mountSpy };
});

vi.mock('vue', () => ({ createApp: () => ({ provide: provideSpy, use: useSpy, mount: mountSpy }) }));
vi.mock('@vueuse/core', () => ({ useDark: () => ({ value: false }) }));
vi.mock('../App.vue', () => ({ default: {} }));
vi.mock('../router', () => ({ router: {} }));
vi.mock('@nuxt/ui/vue-plugin', () => ({ default: {} }));

describe('codeHighlighter.language', () => {
  it.each([
    'rust',
    'typescript',
    'ts',
    'tsx',
    'javascript',
    'js',
    'jsx',
    'python',
    'py',
    'json',
    'yaml',
    'yml',
    'toml',
    'markdown',
    'md',
    'vue',
    'rhai',
    'hbs',
    'handlebars',
    'dockerfile',
    'containerfile',
    'bash',
    'sh',
    'shell',
    'zsh',
  ])('fence connue %s → extension non nulle', (fence) => {
    expect(codeHighlighter.language(fence)).not.toBeNull();
  });

  it('le nom de fence est insensible à la casse', () => {
    expect(codeHighlighter.language('RUST')).not.toBeNull();
    expect(codeHighlighter.language('TypeScript')).not.toBeNull();
    expect(codeHighlighter.language('BASH')).not.toBeNull();
    expect(codeHighlighter.language('Dockerfile')).not.toBeNull();
  });

  it.each(['klingon', 'esolang', 'inconnu'])(
    'langue inconnue %s → null (monochrome, jamais d’erreur)',
    (fence) => {
      expect(codeHighlighter.language(fence)).toBeNull();
    },
  );

  it.each(['', '   '])('fence vide (%j) → null', (fence) => {
    expect(codeHighlighter.language(fence)).toBeNull();
  });
});

describe('codeHighlighter.theme', () => {
  it('fournit une extension de thème (coloration seule, pas de fond imposé)', () => {
    expect(codeHighlighter.theme).toBeDefined();
    expect(codeHighlighter.theme).not.toBeNull();
  });
});

describe("racine de l'application (main.ts)", () => {
  it('fournit le port vanyline.codeHighlighter à la racine', async () => {
    await import('../main');
    expect(provideSpy).toHaveBeenCalledWith('vanyline.codeHighlighter', codeHighlighter);
  });
});