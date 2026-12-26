import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

describe('marge de la santé du code', () => {
  it('enveloppe le widget dans un conteneur avec marge et défilement', () => {
    const src = readFileSync(resolve(__dirname, 'IdeShell.vue'), 'utf8');
    expect(src).toMatch(/class="ide-health-doc"/);
    expect(src).toMatch(/\.ide-health-doc\s*\{[^}]*padding:[^}]*overflow:\s*auto;/);
  });
});
