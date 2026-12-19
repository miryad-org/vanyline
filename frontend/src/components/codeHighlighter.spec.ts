import { describe, expect, it } from 'vitest';
import { codeHighlighter } from './codeHighlighter';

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