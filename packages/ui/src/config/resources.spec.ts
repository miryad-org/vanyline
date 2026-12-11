import { describe, expect, it } from 'vitest';
import { GROUPS, RESOURCES, pairOf, visibleGroups } from './resources';

// Scenarios de resources.sdd : groupes selon le rôle, une liste à deux espaces.

describe('resources', () => {
  it('groupes selon le rôle : pas de groupe Administration pour un utilisateur ordinaire', () => {
    expect(visibleGroups(false).map((g) => g.id)).toEqual(['account', 'configuration']);
    expect(visibleGroups(true).map((g) => g.id)).toEqual(['account', 'configuration', 'administration']);
  });

  it('GROUPS porte libellé et ordre, account en premier', () => {
    expect(GROUPS.map((g) => g.id)).toEqual(['account', 'configuration', 'administration']);
    for (const group of GROUPS) {
      expect(group.label.length).toBeGreaterThan(0);
    }
    expect(GROUPS.every((g, i) => g.order === i + 1)).toBe(true);
  });

  it('une liste, deux espaces : pairOf relie privé et catalogue, une seule entrée « Agents »', () => {
    expect(pairOf('lymaille_agents')).toBe('lymaille_catalog_agents');
    expect(pairOf('lymaille_catalog_agents')).toBe('lymaille_agents');
    expect(pairOf('lymaille_toolsets')).toBe('lymaille_catalog_toolsets');
    expect(pairOf('lymaille_catalog_toolsets')).toBe('lymaille_toolsets');
    expect(pairOf('lymaille_contexts')).toBe('lymaille_catalog_contexts');
    expect(pairOf('lymaille_catalog_contexts')).toBe('lymaille_contexts');

    const agents = RESOURCES.filter((r) => r.label === 'Agents');
    expect(agents).toHaveLength(1);
    // Ni le catalogue agents, ni le catalogue toolsets, ni le catalogue contextes n'ont
    // d'entrée propre : une seule liste par type à deux espaces (FR-1, DEC-3).
    for (const name of ['lymaille_catalog_agents', 'lymaille_catalog_toolsets', 'lymaille_catalog_contexts']) {
      expect(RESOURCES.some((r) => r.name === name)).toBe(false);
    }
  });

  it('la table couvre les onze ressources en huit entrées (trois listes à deux espaces)', () => {
    const byName = Object.fromEntries(RESOURCES.map((r) => [r.name, r]));
    expect(Object.keys(byName).sort()).toEqual(
      [
        'app-settings',
        'lymaille_agents',
        'lymaille_catalog_context_types',
        'lymaille_contexts',
        'lymaille_mcp_servers',
        'lymaille_profiles',
        'lymaille_providers',
        'lymaille_toolsets',
      ].sort(),
    );

    // Configuration (utilisateur) : lecture pour tous ; le catalogue contextes en écriture
    // catalogue reste réservée à l'administrateur (côté serveur).
    for (const name of ['lymaille_agents', 'lymaille_toolsets', 'lymaille_contexts']) {
      expect(byName[name]?.group).toBe('configuration');
      expect(byName[name]?.adminOnly).toBe(false);
      expect(byName[name]?.space).toBe('user');
    }
    // Administration : adminOnly partout.
    for (const name of ['lymaille_providers', 'lymaille_profiles', 'lymaille_mcp_servers', 'lymaille_catalog_context_types', 'app-settings']) {
      expect(byName[name]?.group).toBe('administration');
      expect(byName[name]?.adminOnly).toBe(true);
    }
    expect(byName['lymaille_providers']?.label).toBe('Fournisseurs');
    expect(byName['lymaille_profiles']?.label).toBe('Profils de modèle');
    expect(byName['lymaille_mcp_servers']?.label).toBe('Serveurs MCP');
    expect(byName['lymaille_catalog_context_types']?.label).toBe('Types de contexte');
    expect(byName['app-settings']?.label).toBe('Global');

    // `form` est un identifiant de formulaire (chaîne), pas un composant (lot B) ;
    // `app-settings` est un écran spécial, sans formulaire.
    expect(byName['lymaille_agents']?.form).toBe('agent');
    expect(byName['lymaille_toolsets']?.form).toBe('toolset');
    expect(byName['lymaille_contexts']?.form).toBe('context');
    expect(byName['lymaille_providers']?.form).toBe('provider');
    expect(byName['lymaille_profiles']?.form).toBe('profile');
    expect(byName['lymaille_mcp_servers']?.form).toBe('mcp-server');
    expect(byName['lymaille_catalog_context_types']?.form).toBe('context-type');
    expect(byName['app-settings']?.form).toBeNull();

    // Colonnes de liste non vides partout.
    for (const entry of RESOURCES) {
      expect(entry.columns.length).toBeGreaterThan(0);
    }
  });

  it('pairOf : pas de paire pour une ressource à un seul espace', () => {
    expect(pairOf('lymaille_providers')).toBeUndefined();
    expect(pairOf('app-settings')).toBeUndefined();
  });
});