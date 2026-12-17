---
name: dsd
description: Méthode DSD (Domain & Solution Design) — les deux niveaux d'abstraction au-dessus des specs SpecDD, Domain Definition puis Solution Design dans `dsd/`, descente en specs.
---

# Méthode DSD (Domain & Solution Design)

DSD tient les Domain Definitions et les Solution Designs à côté des specs
SpecDD et de l'implémentation qu'elles informent. Deux niveaux
d'abstraction au-dessus des specs source-adjacentes :

```text
Domain Definition -> Solution Design -> specs SpecDD -> implémentation
```

## Primauté des règles du dépôt

Ce skill ne résume que la méthode ; les fichiers du dépôt priment. Lis-les
avant tout travail : `.specdd/bootstrap.md`, `.specdd/bootstrap.project.md`,
`AGENTS.md`, et la documentation DSD du greffon si le dépôt en porte un
(greffons SpecDD sous `.specdd/plugins/`). En cas de divergence, le bootstrap
du cadre l'emporte ; signale l'incompatibilité.

## Bibliothèque DSD

- Emplacement : `./dsd` à la racine de contenu du projet ; chaque racine a sa
  propre bibliothèque.
- `dsd/<domaine>.md` — Domain Definition (`# Domain Definition: <nom>`).
- `dsd/<domaine>/<solution>.md` — Solution Design
  (`# Solution Design: <nom>`) ; le répertoire `<domaine>/` exige la Domain
  Definition correspondante.
- Une Solution appartient à exactement un Domaine ; un Domaine peut contenir
  zéro ou plusieurs Solutions.

## Identifiants de contenu

Identifiants stables par document : `BO-` (objectifs métier), `BR-`
(exigences métier), `FR-` (exigences fonctionnelles), `NFR-` (qualité),
`CON-` (contraintes), `DEC-` (décisions), `AC-` (critères d'acceptation).
Référence croisée : `<document>#<identifiant>`, par exemple `app#FR-10`.

## Descente en specs

- Lis d'abord la Domain Definition du domaine propriétaire avant tout travail
  de Solution : ses contraintes restent actives.
- Le travail d'implémentation passe par les specs SpecDD : une Solution se
  réalise par des specs `.sdd` exactes (`SpecDD /chemin/vers/ma-spec.sdd`).
- Chaque exigence normative identifie sa source ; marque les inconnues
  requises `TBD` et les inférences `ASSUMPTION`.
- Synchronise : un changement de Domaine ou de Solution qui modifie
  l'intent documenté met à jour les specs et les mappings de réalisation
  concernés dans la même tâche.

## Licence

DSD est un greffon du cadre SpecDD (Spec-Driven Development), distribué sous
licence Apache-2.0.