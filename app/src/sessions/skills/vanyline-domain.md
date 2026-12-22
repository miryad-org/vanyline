---
name: vanyline-domain
description: Créer et piloter les projets et les sandboxes de l'utilisateur — lister, créer un projet puis une sandbox, suspendre et reprendre — avec les fonctions du toolset G_vanyline_domain, les erreurs VNL-APP-DOM-001 à 004 et leurs corrections.
---

# Le domaine de l'utilisateur : projets et sandboxes

Les projets et les sandboxes sont des ressources Kubernetes de l'utilisateur.
Le toolset `G_vanyline_domain` les expose par six fonctions — toutes prennent
UNE map d'arguments, en rendent une map ou une liste de maps, et agissent sous
l'identité de l'utilisateur (son Owner est créé au premier besoin).

## Lister ses projets

```rhai
let projets = G_vanyline_domain::list_projects(#{})
// => [{ name, repo_url, phase }] — la phase vaut "Unknown" pour un projet
```

## Créer un projet, PUIS une sandbox

Une sandbox appartient à un projet : crée le projet d'abord, sa branche vient
du dépôt. `default_branch` est optionnel.

```rhai
let projet = G_vanyline_domain::create_project(#{
    name: "vynil",
    repo_url: "git@github.com:vynil-org/vynil.git",
    default_branch: "main"
})
// => #{ name, repo_url }

let sandbox = G_vanyline_domain::create_sandbox(#{
    name: "dev",
    project: "vynil",
    branch: "main"
})
// => #{ name, project, branch, vscode }
// `vscode: true` (optionnel, booléen) crée la sandbox avec l'option VS Code.
```

## Lister les sandboxes

```rhai
G_vanyline_domain::list_sandboxes(#{})                 // toutes
G_vanyline_domain::list_sandboxes(#{ project: "vynil" }) // d'un seul projet
// => [{ name, project, branch, phase, vscode }]
```

## Suspendre et reprendre

```rhai
G_vanyline_domain::set_suspended(#{ name: "dev", suspended: true })   // suspend
G_vanyline_domain::set_suspended(#{ name: "dev", suspended: false })  // reprend
// => #{ name, suspended }
```

## VS Code

L'option VS Code s'ajoute à une sandbox, au moment de la création ou ensuite :

```rhai
// À la création :
G_vanyline_domain::create_sandbox(#{
    name: "dev", project: "vynil", branch: "main", vscode: true
})

// Sur une sandbox existante :
G_vanyline_domain::set_vscode(#{ name: "dev", enabled: true })
// => #{ name, vscode, restart_required }
```

Le Pod est immuable : `set_vscode` écrit l'option mais ne la fait pas jouer
tout de suite. Le Pod n'est recréé QUE par `set_suspended` à `true` puis à
`false` — ce qui COUPE les sessions en cours de l'utilisateur : ne le fais
qu'avec son accord explicite. Tant que ce n'est pas fait, le bouton « VS Code »
de l'écran de la sandbox n'apparaît pas. `restart_required` vaut `true` quand
la valeur a changé et que la sandbox a un Pod (phase autre que `Suspended`) ;
il vaut `false` quand la sandbox est déjà suspendue : sa prochaine reprise
recréera le Pod avec la nouvelle valeur, rien d'autre à faire.

## Jamais de suppression

Aucune fonction ne supprime un projet ni une sandbox : la suppression est un
geste de l'utilisateur, pas un geste de l'agent. Si l'utilisateur demande une
suppression, explique-lui qu'il doit le faire lui-même (écran projet/sandbox).

## Les erreurs et ce que tu peux corriger

Chaque échec rend un code `VNL-APP-DOM-00N` dans le message :

- **`VNL-APP-DOM-001`** — argument manquant, inconnu ou mal typé. Le message
  NOMME le champ fautif. Correction : retire le champ inconnu, complète les
  champs obligatoires (`name`, `repo_url`, `project`, `branch`, `suspended`,
  `enabled`), corrige le type (`suspended`, `vscode` et `enabled` sont des
  booléens, pas `"oui"`).
- **`VNL-APP-DOM-002`** — projet ou sandbox introuvable OU interdit à
  l'utilisateur, sans distinction (ni l'un ni l'autre n'est révélé).
  Correction : vérifie les listes (`list_projects`, `list_sandboxes`) ; si le
  nom y est, ne réessaie pas — c'est peut-être la ressource d'un autre
  utilisateur, ne le demande pas davantage.
- **`VNL-APP-DOM-003`** — nom invalide ou déjà pris ; la cause d'origine suit le
  code. Correction : choisis un autre nom (un nom déjà pris laisse l'existant
  intact), ou une branche vide/non valide pour une sandbox.
- **`VNL-APP-DOM-004`** — cluster indisponible. Ce n'est pas ta faute et rien
  dans tes arguments ne le corrige : préviens l'utilisateur et propose de
  réessayer plus tard.

## Règles

- Une map par appel, sans champ hors du contrat : tout champ inconnu est refusé.
- Ne devine jamais un nom d'un autre utilisateur ni l'Owner : il est le tien.
- Pour connaître l'état avant d'agir, liste d'abord — les listes sont la source
  de vérité de ce qui existe déjà.