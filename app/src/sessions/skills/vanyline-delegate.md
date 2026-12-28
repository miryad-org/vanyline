---
name: vanyline-delegate
description: Déléguer du travail à un sous-agent du projet — lister les sous-agents delegables, lancer un run dans le contexte de la conversation ou sur une sandbox désignée du projet, suivre et attendre son résultat, annuler un run et lire la capacité. Avec les fonctions du toolset G_delegate, la cible sandbox désignée ou aucune (FR-23) et la règle du contenu commité sur la branche visible d'une sandbox à l'autre (FR-24).
---

# Déléguer à un sous-agent du projet

Le toolset `G_delegate` expose les fonctions du module de délégation : lancer un
sous-agent du projet, suivre son résultat, l'annuler. Un sous-agent travaille
dans le **contexte de la conversation** (dans une conversation de sandbox, sur
cette sandbox ; dans une conversation de projet, il n'a pas de sandbox) ou sur
une **sandbox désignée** du projet (`FR-23`) ; d'une sandbox à l'autre, seul le
contenu **commité sur la branche** est visible (`FR-24`). Ces fonctions prennent
des arguments positionnels (non une map) et rendent des valeurs simples — un
texte, un tableau ou une table.

## Lister les sous-agents delegables

```rhai
G_delegate::agents()
// => ["relecteur", ...]  les noms delegables du projet
```

Seuls les noms rendus ici peuvent être passés à `start` — un autre nom est refusé
avant qu'aucun run ne soit lancé.

## Lancer un run — dans le contexte de la conversation ou sur une sandbox désignée

Sans cible, le sous-agent partage le **contexte de la conversation** (`FR-23`) :
dans une conversation de sandbox il agit sur cette sandbox, dans une
conversation de projet il n'a pas de sandbox.

```rhai
let id = G_delegate::start("relecteur", "inspecter la branche")
// => l'identifiant du run (texte)
```

Avec une **cible** — le nom d'une sandbox du projet — le sous-agent y travaille :

```rhai
let id = G_delegate::start("relecteur", "inspecter la branche", "web")
```

Tu ne sais pas lister les sandboxes du projet : si tu ne connais pas la cible,
demande son nom à l'utilisateur. Une cible que l'hôte n'autorise pas (une
sandbox qui n'est pas du projet) est refusée avant qu'aucun run ne soit
enregistré. Annonce à l'utilisateur ce que tu délègues AVANT de le lancer.

## Suivre le résultat

```rhai
G_delegate::status(id)
// => #{ state: "running" } tant que le run va, puis #{ state, result, errors, reason }
G_delegate::wait(id)
// => attend la fin du run et rend #{ state, result, errors, reason }
```

- `state` : `running`, `valid`, `failed`, `cancelled` ou `interrupted` ;
- `result` : la valeur soumise par le sous-agent (une table), `()` si le run n'a
  pas abouti ;
- `errors` et `reason` : vides ou `()` sauf en cas d'échec — `reason` est masquée
  des secrets de la session.

## Annuler un run et lire la capacité

```rhai
G_delegate::cancel(id)   // annule le run et, par ses enfants, les sous-agents qu'il mène
G_delegate::capacity()   // capacité de délégation restante, relue à chaque appel
```

## Ce qui est visible d'une sandbox à l'autre

Un sous-agent lancé sur une sandbox lit et modifie le workspace de cette sandbox.
D'une sandbox à l'autre, seul le contenu **commité sur la branche** est visible
(`FR-24`) : un fichier modifié mais non commité ne passe pas d'une sandbox à
l'autre. Si le travail doit être partagé, committe-le sur la branche.

## Règles

- N'appelle `start` qu'avec un nom rendu par `agents()`.
- Sans cible, le sous-agent travaille dans le contexte de la conversation ; pour le
  faire travailler sur une autre sandbox du projet, désigne-la par son nom.
- `wait` bloque jusqu'à la fin du run : préfère `status` pour un état rapide,
  `wait` pour attendre le résultat.
- La délégation n'est nommée QUE par les contextes dont la liste de sous-agents
  du projet n'est pas vide — sans sous-agent, ce toolset n'est pas proposé.