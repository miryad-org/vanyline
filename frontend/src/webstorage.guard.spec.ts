/// <reference types="node" />
// Test de garde (contrat : tooling.sdd, Scenario « localStorage sous Node 26 »).
// Sous Node 25+ (toolchain de sandbox) le `localStorage` natif de Node est actif
// par défaut et remplace celui de jsdom : un test jsdom qui appelle
// `localStorage.clear()` échoue. Le drapeau `--no-experimental-webstorage` passé
// aux processus de test (test.execArgv de vite.config.ts) le désactive. Sous
// Node 22 (CI) on ne peut pas reproduire nativement Node 26 — le webstorage y
// est déjà désactivé — on verrouille donc le mécanisme de garde lui-même : le
// drapeau doit être présent dans l'execArgv du worker de test, et le
// `localStorage` jsdom doit servir (Given du Scenario).
import { describe, expect, it } from 'vitest';

describe('tooling — localStorage sous Node 26', () => {
  it('le worker de test tourne avec --no-experimental-webstorage et le localStorage jsdom sert', () => {
    expect(process.execArgv).toContain('--no-experimental-webstorage');
    localStorage.setItem('guard', 'x');
    localStorage.clear();
    expect(localStorage.getItem('guard')).toBeNull();
  });
});