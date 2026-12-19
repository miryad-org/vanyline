import { describe, expect, it } from 'vitest';

/** Les quatre composants gardés par le Scenario `aucun_composant_tiers`
 *  (`chat.sdd`) : aucune dépendance de présentation tierce — ni composant
 *  `U*` de Nuxt UI, ni variable `--dv-*` (dockview), ni couleur en dur :
 *  uniquement les jetons de `frontend/src/theme.css` (Must `chat.sdd`). */
const SOURCES = [
  'ChatWindow.vue',
  'ChatSession.vue',
  'ChatMessageList.vue',
  'ChatComposer.vue',
] as const;

/** Les quatre composants existent obligatoirement (tâche C5–C7). */
const OWNED: readonly string[] = [
  'ChatWindow.vue',
  'ChatSession.vue',
  'ChatMessageList.vue',
  'ChatComposer.vue',
];

/** Sources brutes des fichiers gardés. */
const sources = import.meta.glob(
  [
    './ChatWindow.vue',
    './ChatSession.vue',
    './ChatMessageList.vue',
    './ChatComposer.vue',
  ],
  { query: '?raw', import: 'default', eager: true },
) as Record<string, string>;

const HEX_COLOR = /#[0-9a-fA-F]{3,8}\b/;
const NUXT_UI_COMPONENT = /<U[A-Z]/;

/** Bloc `<template>` d'une source SFC — c'est là que vivent les composants
 *  (un generic TypeScript comme `ChatTransport<UIMessage>` du `<script>`
 *  n'est pas un composant Nuxt UI : le garde porte sur le gabarit). */
function templateOf(source: string): string {
  const match = /<template>([\s\S]*)<\/template>/.exec(source);
  return match === null ? source : match[1];
}

describe('chat — aucun_composant_tiers', () => {
  it.each(SOURCES)('%s : aucun composant <U… de Nuxt UI, aucun --dv-, aucune couleur hexadécimale', (file) => {
    const source = sources[`./${file}`];
    if (source === undefined) {
      // Garde anti-vacuité : les quatre composants sont la propriété de cette
      // spec (ChatWindow/ChatSession réécrits en C7, liste/saisie en C5–C6).
      if (OWNED.includes(file)) throw new Error(`${file} doit exister`);
      return;
    }
    expect(
      NUXT_UI_COMPONENT.test(templateOf(source)),
      `composant <U… de Nuxt UI dans ${file}`,
    ).toBe(false);
    expect(source.includes('--dv-'), `variable --dv- dans ${file}`).toBe(false);
    expect(HEX_COLOR.test(source), `couleur hexadécimale dans ${file}`).toBe(false);
  });
});