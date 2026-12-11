/** Contrat : `config-forms.sdd` — règle d'édition et valeurs « vides » des formulaires de
 *  configuration. Un champ optionnel vidé à l'édition est ENVOYÉ explicitement vidé, jamais omis
 *  (la mise à jour fusionne la ligne courante, `frontend/src/api/resourceClient.sdd`). La
 *  création omet les champs vides : le serveur applique ses défauts. */

import type { ConfigPatch } from './resourceRepo';

/** Type de colonne d'un formulaire de configuration : détermine la valeur de « vide » envoyée
 *  quand le champ est vidé à l'édition. */
export type EmptyKind = 'nullableText' | 'list' | 'object' | 'optionalObject' | 'optionalNumber' | 'text';

/** Description d'un champ de formulaire. */
export interface FieldSchema {
  kind: EmptyKind;
  /** Champ obligatoire : vidé, il est omis (le serveur le refusera avec son message). */
  required?: boolean;
}

/** Schéma d'un formulaire : une entrée par champ édité. */
export type FieldSchemaMap = Record<string, FieldSchema>;

/** Valeur de « vide » par type de colonne (`config-forms.sdd` `Exposes`). */
export function emptyValueOf(kind: EmptyKind): null | unknown[] | Record<string, unknown> | string {
  switch (kind) {
    case 'nullableText':
    case 'optionalObject':
    case 'optionalNumber':
      return null;
    case 'list':
      return [];
    case 'object':
      return {};
    case 'text':
      return '';
  }
}

/** Valeur « vide » quel que soit le type : `null`, `undefined`, chaîne vidée, liste vide, objet
 *  sans clé. */
function isEmpty(value: unknown): boolean {
  if (value === null || value === undefined || value === '') return true;
  if (Array.isArray(value)) return value.length === 0;
  if (typeof value === 'object') return Object.keys(value as object).length === 0;
  return false;
}

/** Comparaison stable de deux valeurs de formulaire (objets JSON imbriqués inclus). */
function same(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  try {
    return JSON.stringify(a ?? null) === JSON.stringify(b ?? null);
  } catch {
    return false;
  }
}

/** Patch d'une modification : seuls les champs du schéma modifiés, un champ vidé porté par sa
 *  valeur vide, jamais `undefined`. Exception assumée (Must de la spec) : les clés d'une
 *  définition dont l'absence a un sens propre (`toolsets` d'un agent) sont retirées par le
 *  formulaire lui-même, la définition étant envoyée en entier. */
export function buildPatch(
  initial: Record<string, unknown>,
  edited: Record<string, unknown>,
  schema: FieldSchemaMap,
): ConfigPatch<Record<string, unknown>> {
  const patch: Record<string, unknown> = {};
  for (const [field, spec] of Object.entries(schema)) {
    const value = edited[field];
    if (same(initial[field], value)) continue;
    if (isEmpty(value)) {
      // Champ vidé : obligatoire → omis (le serveur le refusera) ; sinon la valeur vide du type.
      if (spec.required === true) continue;
      patch[field] = emptyValueOf(spec.kind);
      continue;
    }
    patch[field] = value;
  }
  return patch;
}

/** Corps de création : les champs vides sont omis, le serveur applique ses défauts. */
export function buildCreateBody(
  edited: Record<string, unknown>,
  schema: FieldSchemaMap,
): Record<string, unknown> {
  const body: Record<string, unknown> = {};
  for (const field of Object.keys(schema)) {
    const value = edited[field];
    if (!isEmpty(value)) body[field] = value;
  }
  return body;
}