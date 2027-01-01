import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

describe('marge des spécifications', () => {
  it('enveloppe le widget dans un conteneur avec marge et défilement', () => {
    const src = readFileSync(resolve(__dirname, 'IdeShell.vue'), 'utf8');
    expect(src).toMatch(/class="ide-specdd-doc"/);
    expect(src).toMatch(/\.ide-specdd-doc\s*\{[^}]*padding:[^}]*overflow:\s*auto;/);
  });
});