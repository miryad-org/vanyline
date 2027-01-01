---
name: todo
description: Tenir la liste de tâches de la session — ajouter une tâche, passer son état (`pending`, `in_progress`, `done`), relire la liste et une tâche. Avec les fonctions du toolset G_todo et la règle de la liste — pour un travail de plus de deux étapes, écrire la liste d'abord, passer une tâche `in_progress` avant de la faire et `done` après.
---

# Tenir la liste de tâches de la session

Le toolset `G_todo` expose le module natif des tâches : une liste tenue pour le
travail en cours. **Pour un travail de plus de deux étapes, écrire la liste
d'abord** — chaque étape devient une tâche — puis passer une tâche `in_progress`
avant de la faire et `done` après. Les états sont `pending`, `in_progress` et
`done` ; chaque tâche est désignée par son **identifiant** numérique, rendu par
`add` et relisible par `list`.

## Ajouter une tâche

```rhai
G_todo::add("lire la spec du module")
// => l'identifiant numérique de la tâche (texte vide refusé)
```

Écris la liste complète d'un seul coup quand tu planifies : une tâche par
étape, dans l'ordre où tu les feras.

## Passer une tâche en cours, puis terminée

```rhai
G_todo::set_status(1, "in_progress")   // avant de faire la tâche
G_todo::set_status(1, "done")          // après l'avoir faite
```

Une seule tâche `in_progress` à la fois. Un état inconnu est refusé ; passe un
identifiant qui n'existe pas et l'appel est refusé.

## Relire la liste et une tâche

```rhai
G_todo::list()
// => [{ id: 1, text: "lire la spec du module", status: "in_progress" }, ...]

G_todo::get(1)
// => #{ id: 1, text: "...", status: "..." } — un identifiant inconnu est refusé
```

## Règles

- Plus de deux étapes : la liste d'abord (`add` pour chaque étape), jamais de
  travail en cours sans tâche对应 correspondante.
- `in_progress` avant de faire, `done` après — c'est l'état de la liste qui dit
  où tu en es, pas ta mémoire.
- Les identifiants sont ceux rendus par `add` ; `list` et `get` les relisent.