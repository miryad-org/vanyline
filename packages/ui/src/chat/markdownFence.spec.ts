import { describe, expect, it } from 'vitest';
import { hasOpenFence } from './markdownFence';

/** Logique pure du Handles « Coût » de `chatRender.sdd` : un nombre impair de
 *  lignes de fence (lignes qui, après au plus 3 espaces de tête, commencent par
 *  trois accents graves ou trois tildes) laisse une fence ouverte. */
describe('hasOpenFence', () => {
  it('texte vide : aucune fence ouverte', () => {
    expect(hasOpenFence('')).toBe(false);
  });

  it('texte sans fence : aucune fence ouverte', () => {
    expect(hasOpenFence('texte simple\navec du `code` en ligne')).toBe(false);
  });

  it('bloc fermé : nombre pair de fences', () => {
    expect(hasOpenFence('```rust\nfn a\n```')).toBe(false);
  });

  it('bloc ouvert : nombre impair de fences', () => {
    expect(hasOpenFence('```rust\nfn a')).toBe(true);
  });

  it('deux blocs dont le second ouvert : nombre impair de fences', () => {
    expect(hasOpenFence('```rust\na\n```\n```js\nb')).toBe(true);
  });

  it('deux blocs fermés (accentués puis tildes) : nombre pair de fences', () => {
    expect(hasOpenFence('```\na\n```\n~~~\nb\n~~~')).toBe(false);
  });

  it('tildes : bloc ouvert', () => {
    expect(hasOpenFence('~~~\nb')).toBe(true);
  });

  it('fence avec au plus 3 espaces de tête : comptée ; 4 espaces : pas une fence', () => {
    expect(hasOpenFence('   ```\na')).toBe(true);
    expect(hasOpenFence('    ```\na')).toBe(false);
  });
});