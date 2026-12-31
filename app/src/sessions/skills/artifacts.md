---
name: vanyline-artifacts
description: Créer, lister, lire et mettre à jour les artefacts d'un projet avec le toolset G_artifacts — pages HTML autonomes ou dessins SVG (`format`), forme des arguments, limites (200 octets pour les noms, 1 Mio pour le contenu, 200 artefacts par projet) et exemples complets.
---

# Les artefacts du projet

Le toolset `G_artifacts` expose quatre fonctions — toutes prennent UNE map
d'arguments, en rendent une map ou une liste de maps, et agissent sous
l'identité de l'utilisateur (les mêmes fonctions de service que les routes
REST). Un objet d'un autre utilisateur est introuvable, sans distinction.

## La forme des arguments

- `list(#{ project })` → `[{ id, group, title, format, updated_at }]` ;
- `read(#{ id })` → `#{ id, project, group, title, format, html }` ;
- `create(#{ project, group, title, html, format? })` → `#{ id }` ;
- `update(#{ id, title?, group?, html?, format? })` → `#{ id }`.

`project` est le nom du projet ; `group` et `title` nomment et qualifient
l'artefact ; `html` est le contenu lui-même, quel que soit le format ;
`format` est optionnel et vaut `html` (défaut) ou `svg`. Aucun autre champ
n'est accepté.

## Les deux formats

- `format: "html"` (défaut) — une page HTML autonome ;
- `format: "svg"` — un dessin : le contenu doit commencer par `<svg` (blancs,
  déclaration XML et commentaires passés) ;
- un autre format, ou un `svg` qui n'est pas un dessin : `VNL-ART-006`, rendu
  au script `VNL-APP-ART-003` — ne réessaie pas avec le même format.

## Les limites

- `group` et `title` : non vides, 200 octets au plus — sinon `VNL-ART-001` ;
- `html` : 1 Mio d'octets au plus — sinon `VNL-ART-002` ;
- au plus 200 artefacts par projet — sinon `VNL-ART-004` ;
- un projet introuvable, ou d'un autre utilisateur : `VNL-ART-003`, sans
  distinction — ne réessaie pas.

## La page HTML est AUTONOME

Un artefact `html` est une page HTML AUTONOME : styles et scripts EN LIGNE,
images en `data:` — aucun accès réseau (pas de `<link>`, ni `<script src>`, ni
`<img src>` pointant dehors). L'application stocke le HTML et ne l'interprète
jamais : c'est le navigateur de l'utilisateur qui l'affiche, tel quel.

## Exemples complets

Une page HTML (`format: "html"`, le défaut) :

```rhai
G_artifacts::create(#{
    project: "vynil",
    group: "compte-rendu",
    title: "Relevé du 25 décembre",
    html: "<!doctype html><html><head><style>body{font-family:sans-serif}</style></head><body><h1>Relevé</h1><p>Page autonome : styles en ligne, images en data:.</p></body></html>"
})
// => #{ id }
```

Un dessin SVG (`format: "svg"` — le contenu commence par `<svg`) :

```rhai
G_artifacts::create(#{
    project: "vynil",
    group: "plans",
    title: "Schema v1",
    html: "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"200\" height=\"100\"><rect width=\"200\" height=\"100\" fill=\"steelblue\"/></svg>",
    format: "svg"
})
// => #{ id }
```

Pour corriger, lis d'abord (`read`), change les seuls champs voulus, puis
`update`. Pour retirer, c'est un geste de l'utilisateur : explique-lui qu'il
le fait lui-même.