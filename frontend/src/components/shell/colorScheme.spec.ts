import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

describe('theme.css', () => {
  it('déclare un schéma sombre pour les éléments natifs (listes déroulantes)', () => {
    const css = readFileSync(resolve(__dirname, '../../theme.css'), 'utf8');
    expect(css).toMatch(/:root\s*\{[^}]*color-scheme:\s*dark;/);
  });

  // Element Plus déclare `:root { color-scheme: light }`, chargé après le thème.
  it('le schéma sombre l\'emporte sur une règle `:root` chargée ensuite, et les options sont colorées', () => {
    const css = readFileSync(resolve(__dirname, '../../theme.css'), 'utf8');
    expect(css).toMatch(/html:root\s*\{[^}]*color-scheme:\s*dark;/);
    expect(css).toMatch(/select option,\s*select optgroup\s*\{[^}]*background-color:\s*var\(--surface-2\);[^}]*color:\s*var\(--text\);/);
  });
});
