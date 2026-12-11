import { describe, expect, it } from 'vitest';
import { buildCreateBody, buildPatch, emptyValueOf } from './config-forms';

// Scenarios de config-forms.sdd : règle d'édition (champ vidé envoyé explicitement vidé,
// jamais omis) et création (champs vides omis, le serveur applique ses défauts).

describe('config-forms', () => {
  it('emptyValueOf : la valeur de « vide » par type de colonne', () => {
    expect(emptyValueOf('nullableText')).toBeNull();
    expect(emptyValueOf('list')).toEqual([]);
    expect(emptyValueOf('object')).toEqual({});
    expect(emptyValueOf('optionalObject')).toBeNull();
    expect(emptyValueOf('optionalNumber')).toBeNull();
    expect(emptyValueOf('text')).toBe('');
  });

  it('vider un champ texte nullable : description: null (clé présente)', () => {
    const schema = { description: { kind: 'nullableText' as const } };

    // Le formulaire vide le champ (chaîne vidée ou null) — le patch porte la valeur vide du type.
    expect(buildPatch({ description: 'abc' }, { description: '' }, schema)).toEqual({ description: null });
    expect(buildPatch({ description: 'abc' }, { description: null }, schema)).toEqual({ description: null });

    const patch = buildPatch({ description: 'abc' }, { description: '' }, schema);
    expect('description' in patch).toBe(true);
    // Jamais `undefined` (il disparaîtrait à la sérialisation JSON).
    expect(Object.values(patch).some((v) => v === undefined)).toBe(false);
  });

  it('vider une liste et un objet : delegable: [], sampling: null (objet optionnel) ou {} (objet)', () => {
    const schema = {
      delegable: { kind: 'list' as const },
      sampling: { kind: 'optionalObject' as const },
      options: { kind: 'object' as const },
    };
    const patch = buildPatch(
      { delegable: ['a'], sampling: { temperature: 0.5 }, options: { x: 1 } },
      { delegable: [], sampling: null, options: {} },
      schema,
    );
    expect(patch).toEqual({ delegable: [], sampling: null, options: {} });
    expect('delegable' in patch && 'sampling' in patch && 'options' in patch).toBe(true);
  });

  it('la création omet les champs vides', () => {
    const schema = {
      description: { kind: 'nullableText' as const },
      name: { kind: 'text' as const },
      delegable: { kind: 'list' as const },
    };
    const body = buildCreateBody({ description: '', name: 'x', delegable: [] }, schema);
    expect(body).toEqual({ name: 'x' });
    expect('description' in body).toBe(false);
    expect('delegable' in body).toBe(false);
  });

  it('seuls les champs modifiés entrent dans le patch, avec leur nouvelle valeur', () => {
    const schema = { name: { kind: 'text' as const }, kind: { kind: 'text' as const } };
    expect(buildPatch({ name: 'a', kind: 'work' }, { name: 'b', kind: 'work' }, schema)).toEqual({ name: 'b' });
    // Immuables : ni initial ni edited n'est muté.
    expect(buildPatch({}, { a: 1 }, {})).toEqual({});
  });

  it('un champ obligatoire vidé est omis (le serveur le refusera avec son message)', () => {
    const schema = { name: { kind: 'text' as const, required: true } };
    expect(buildPatch({ name: 'a' }, { name: '' }, schema)).toEqual({});
    // Obligatoire ET renseigné : la modification passe.
    expect(buildPatch({ name: 'a' }, { name: 'b' }, schema)).toEqual({ name: 'b' });
  });

  it('les champs hors schéma sont ignorés', () => {
    expect(buildPatch({ a: 1 }, { a: 2, b: 3 }, { a: { kind: 'text' } })).toEqual({ a: 2 });
  });
});