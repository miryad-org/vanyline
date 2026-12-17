---
name: specdd
description: Méthode SpecDD — travailler par specs `.sdd` source-adjacentes, lire le bootstrap du dépôt, écrire et suivre des specs, tests d'abord depuis les Scenario, vérifier avec `specdd lint`.
---

# Méthode SpecDD

SpecDD est un cadre de Spec-Driven Development. Le projet est guidé par de
petites specs `.sdd` posées près des fichiers et des contrats qu'elles
décrivent. Les specs sont des contrats de développement source-adjacents :
à traiter comme des instructions contraignantes, pas de la documentation
optionnelle.

## Primauté des règles du dépôt

Ce skill ne résume que la méthode ; les fichiers du dépôt priment. Lis-les
dans l'ordre avant tout travail :

1. `.specdd/bootstrap.md` — règles générales du cadre ;
2. `.specdd/bootstrap.project.md` — règles et remplacements du projet ;
3. `.specdd/bootstrap.local.md` — préférences locales (s'il existe) ;
4. `AGENTS.md` — conventions de travail du dépôt.

Le fichier le plus spécifique l'emporte, sans affaiblir un contrat hérité.

## Avant de changer quoi que ce soit

Boucle : résoudre → lire → autoriser → changer → vérifier → reporter. Ne
jamais sauter directement à « changer ».

- Résous la chaîne de specs du chemin ciblé : specs ancestors, spec de même
  nom de base dans le même répertoire, `References` explicites.
- Hérite des contraintes : `Must`, `Must not`, `Forbids`, `Depends on` des
  specs applicables restent actives ; l'interprétation la plus stricte
  l'emporte.
- Autorise : pour chaque fichier non-`.sdd`, la somme `Owns` + `Can modify`
  de la spec active doit couvrir le chemin. Sinon, arrête-toi et demande.
- Change : le plus petit changement correct, dans cette autorité.

## Écrire et suivre des specs

- Une spec `.sdd` par fichier source (deux ou trois fichiers groupés
  seulement s'ils partagent un seul contrat) ; elle décrit tout le
  comportement observable du sujet.
- Sections usuelles : `Spec`, `Purpose`, `Owns`, `Can modify`, `Must`,
  `Must not`, `Depends on`, `Exposes`, `Tasks`, `Scenario`.
- Chaque `Scenario` (Given / When / Then) devient un test.
- TDD strict : tests d'abord depuis les `Scenario`, compilés, exécutés, vus
  échouer pour la bonne raison, puis implémentation minimale.
- `specdd lint` valide la syntaxe et les références des specs — lance-le sur
  toute spec créée ou modifiée avant de servir de base à une implémentation.

## Licence

SpecDD est un cadre Spec-Driven Development distribué sous licence Apache-2.0.