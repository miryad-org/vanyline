import { describe, expect, it } from 'vitest';

const sources = import.meta.glob('./ChatSession.vue', { query: '?raw', import: 'default', eager: true }) as Record<
  string,
  string
>;

// jsdom ne fait pas de mise en page : on garde ce que la bulle doit annuler des règles globales
// `[role='dialog']` (DialogShell) pour rester placée et dimensionnée par reka (`chat.sdd`,
// « détail d'une étiquette de statistiques » : la bulle s'ouvre SOUS l'étiquette).
describe('bulle des statistiques', () => {
  const source = sources['./ChatSession.vue'] ?? '';
  const rule = /\.chat-stats-popover\[role='dialog'\]\s*\{([^}]*)\}/.exec(source)?.[1] ?? '';

  it('reste dans le flux du positionneur et garde sa taille propre', () => {
    expect(rule).toMatch(/position:\s*relative;/);
    expect(rule).toMatch(/width:\s*auto;/);
    expect(rule).toMatch(/height:\s*auto;/);
  });

  it('ne se rouvre pas seule quand sa valeur disparaît', () => {
    expect(source).toMatch(/watch\(\[usageLabel, speedLabel\]/);
  });
});
