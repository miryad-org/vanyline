import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

describe('theme.css', () => {
  it('déclare un schéma sombre pour les éléments natifs (listes déroulantes)', () => {
    const css = readFileSync(resolve(__dirname, '../../theme.css'), 'utf8');
    expect(css).toMatch(/:root\s*\{[^}]*color-scheme:\s*dark;/);
  });
});
