---
name: domain
description: Créer et piloter les projets et les sandboxes de l'utilisateur — lister, créer un projet puis une sandbox, changer l'URL de son dépôt, suspendre et reprendre, supprimer une sandbox sans rien perdre — avec les fonctions du toolset G_domain, les erreurs VNL-APP-DOM-001 à 005 et leurs corrections.
---

# Le domaine de l'utilisateur : projets et sandboxes

Les projets et les sandboxes sont des ressources Kubernetes de l'utilisateur.
Le toolset `G_domain` les expose par huit fonctions — toutes prennent
UNE map d'arguments, en rendent une map ou une liste de maps, et agissent sous
l'identité de l'utilisateur (son Owner est créé au premier besoin).

## Lister ses projets

```rhai
let projets = G_domain::list_projects(#{})
// => [{ name, repo_url, phase, last_fetch }] — `phase` vaut "Cloned" (le
// projet est cloné), "Cloning" (clone en cours) ou "Unknown" (sans status) ;
// `last_fetch` est la date RFC 3339 du dernier fetch, ou () si aucun.
```

## Ranger les projets en groupes

Les groupes sont personnels ; l'écran d'accueil range les projets sous leur titre. Ils se
manient avec `G_resources`, ressource `project-groups` :

```rhai
let groupes = G_resources::list("project-groups", "")
G_resources::create("project-groups", #{ name: "maison", projects: ["home", "box"] })
// modifier : relire avec get, puis update avec la liste COMPLÈTE des projets du groupe
```

Un projet est dans un groupe au plus : pour le DÉPLACER, le retirer d'abord de son groupe
(`update`), puis l'ajouter à l'autre. Les noms de projets viennent de `list_projects`.
Supprimer un groupe ne supprime aucun projet.

## Créer un projet, PUIS une sandbox

Une sandbox appartient à un projet : crée le projet d'abord, sa branche vient
du dépôt. `default_branch` est optionnel.

```rhai
let projet = G_domain::create_project(#{
    name: "vynil",
    repo_url: "git@github.com:vynil-org/vynil.git",
    default_branch: "main"
})
// => #{ name, repo_url }

let sandbox = G_domain::create_sandbox(#{
    name: "dev",
    project: "vynil",
    branch: "main"
})
// => #{ name, project, branch, vscode }
// `vscode: true` (optionnel, booléen) crée la sandbox avec l'option VS Code.
```

## Changer l'URL du dépôt

`update_project` change l'URL du dépôt git d'un projet existant :

```rhai
G_domain::update_project(#{
    name: "vynil",
    repo_url: "git@github.com:vynil-org/vynil.git"
})
// => #{ name, repo_url }
```

Le projet doit être tien (`VNL-APP-DOM-002` sinon) ; une URL vide, faite de
blancs ou commençant par `-` est refusée (`VNL-APP-DOM-003`). Demande à
l'utilisateur la nouvelle URL avant de changer — c'est son dépôt.

## Lister les sandboxes

```rhai
G_domain::list_sandboxes(#{})                 // toutes
G_domain::list_sandboxes(#{ project: "vynil" }) // d'un seul projet
// => [{ name, project, branch, phase, vscode }]
```

## Suspendre et reprendre

```rhai
G_domain::set_suspended(#{ name: "dev", suspended: true })   // suspend
G_domain::set_suspended(#{ name: "dev", suspended: false })  // reprend
// => #{ name, suspended }
```

## VS Code

L'option VS Code s'ajoute à une sandbox, au moment de la création ou ensuite :

```rhai
// À la création :
G_domain::create_sandbox(#{
    name: "dev", project: "vynil", branch: "main", vscode: true
})

// Sur une sandbox existante :
G_domain::set_vscode(#{ name: "dev", enabled: true })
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

## Supprimer une sandbox

`delete_sandbox` supprime une sandbox — mais SEULEMENT s'il n'y a rien à
perdre : avant toute suppression, l'état git de la sandbox est vérifié
(fichiers modifiés, indexés, non suivis ou en conflit ; commits non poussés).

```rhai
G_domain::delete_sandbox(#{ name: "dev" })
// => #{ name, deleted: true }
```

Règles :

- DEMANDE L'ACCORD de l'utilisateur avant de supprimer — la suppression est
  irréversible.
- Si la réponse est `VNL-APP-DOM-005`, du travail serait perdu (ou l'état git
  est invérifiable) : montre-lui ce qui serait perdu et laisse-le décider. Ne
  commite et ne pousse JAMAIS de toi-même pour débloquer un refus — c'est son
  travail, à lui.
- La suppression d'un PROJET n'est exposée par aucune fonction : c'est un geste
  de l'utilisateur (écran projet).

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
- **`VNL-APP-DOM-003`** — nom invalide ou déjà pris, ou URL du dépôt vide,
  blanche ou commençant par `-` ; la cause d'origine suit le code. Correction :
  choisis un autre nom (un nom déjà pris laisse l'existant intact), une branche
  vide/non valide pour une sandbox, ou une URL de dépôt non vide et ne
  commençant pas par `-` (`update_project`).
- **`VNL-APP-DOM-004`** — cluster indisponible. Ce n'est pas ta faute et rien
  dans tes arguments ne le corrige : préviens l'utilisateur et propose de
  réessayer plus tard.
- **`VNL-APP-DOM-005`** — suppression refusée : du travail serait perdu (le
  message dit combien de fichiers et de commits, avec les premiers chemins) ou
  l'état git est invérifiable (sandbox suspendue ou pas prête, HEAD détaché,
  relais en erreur, réponse illisible). RIEN n'est supprimé. Correction :
  montre le détail à l'utilisateur ; sandbox suspendue → reprends-la
  (`set_suspended` à `false`) puis réessaie ; travail à perdre → c'est à lui de
  le committer et le pousser, jamais à toi de le faire pour débloquer.

## Règles

- Une map par appel, sans champ hors du contrat : tout champ inconnu est refusé.
- Ne devine jamais un nom d'un autre utilisateur ni l'Owner : il est le tien.
- Pour connaître l'état avant d'agir, liste d'abord — les listes sont la source
  de vérité de ce qui existe déjà.