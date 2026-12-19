import { describe, expect, it } from 'vitest';

/** Les cinq fichiers gardés par le Scenario `aucune_couleur_en_dur`
 *  (`chatRender.sdd`). */
const SOURCES = [
  'chatParts.ts',
  'ChatMarkdown.vue',
  'ChatCodeBlock.vue',
  'ChatActivity.vue',
  'ChatNotice.vue',
] as const;

/** Les deux composants de cette tâche existent obligatoirement. */
const OWNED: readonly string[] = ['ChatActivity.vue', 'ChatNotice.vue'];

/** Sources brutes des fichiers gardés. `import.meta.glob` n'accepte qu'un
 *  tableau littéral de motifs et ne résout que les fichiers existants :
 *  `ChatMarkdown.vue` (créé par une autre tâche) sera couvert dès sa
 *  création, sans modifier ce fichier. */
const sources = import.meta.glob(
  [
    './chatParts.ts',
    './ChatMarkdown.vue',
    './ChatCodeBlock.vue',
    './ChatActivity.vue',
    './ChatNotice.vue',
  ],
  { query: '?raw', import: 'default', eager: true },
) as Record<string, string>;

const HEX_COLOR = /#[0-9a-fA-F]{3,8}\b/;
const NUXT_UI_COMPONENT = /<U[A-Za-z]/;
const CONSOLE_LOG = /console\.log/;

describe('chatRender — aucune_couleur_en_dur', () => {
  it.each(SOURCES)('%s : aucune couleur en dur, aucun --dv-, aucun composant Nuxt UI, aucun console.log', (file) => {
    const source = sources[`./${file}`];
    if (source === undefined) {
      // Fichier pas encore créé par une autre tâche : couvert dès sa création
      // (la liste est statique, ce test le décrochera automatiquement).
      if (OWNED.includes(file)) throw new Error(`${file} doit exister (tâche C4)`);
      return;
    }
    expect(HEX_COLOR.test(source), `couleur hexadécimale dans ${file}`).toBe(false);
    expect(source.includes('--dv-'), `--dv- dans ${file}`).toBe(false);
    expect(NUXT_UI_COMPONENT.test(source), `composant <U… de Nuxt UI dans ${file}`).toBe(false);
    expect(CONSOLE_LOG.test(source), `console.log dans ${file}`).toBe(false);
  });
});