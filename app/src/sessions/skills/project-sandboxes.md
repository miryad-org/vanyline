---
name: vanyline-project-sandboxes
description: Piloter les sandboxes du projet de la conversation — lister, créer, suspendre, reprendre et supprimer les sandboxes de CE projet avec les fonctions du toolset G_project_sandboxes ; le projet vient de la session, jamais un argument ; seul le COMMITÉ sur une branche est visible d'une autre sandbox ; erreurs VNL-APP-PSB-001 et VNL-APP-DOM-001/002/005 et leurs corrections.
---

# Les sandboxes du projet

Tu travailles dans une conversation de PROJET : chaque fonction de
`G_project_sandboxes` agit sur les sandboxes DE CE projet, et seulement
celles-là. Le projet n'est JAMAIS un argument : il est lu, à chaque appel,
dans la session de l'appel. Toutes les fonctions prennent UNE map
d'arguments, en rendent une map ou une liste de maps, et agissent par les
mêmes règles que `G_domain` sur les sandboxes du projet — aucune seconde
logique d'autorisation, de nommage ni de suppression.

## Lister les sandboxes du projet

```rhai
G_project_sandboxes::list_sandboxes(#{})
// => [{ name, project, branch, phase, vscode }]
```

Seules les sandboxes du projet de la conversation. Une sandbox d'un autre
projet ou d'un autre Owner est introuvable (`VNL-APP-DOM-002`), comme une
sandbox absente — pas de distinction, pas de révélation.

## Créer une sandbox

```rhai
G_project_sandboxes::create_sandbox(#{
    name: "tache-42",
    branch: "main"
})
// => #{ name, project, branch, vscode }
```

Le projet vient de la session : NE PAS passer de champ `project` — c'est un
argument inconnu (`VNL-APP-DOM-001`). `vscode` est optionnel (booléen,
défaut `false`) : l'option VS Code de la sandbox.

## Suspendre et reprendre

```rhai
G_project_sandboxes::set_suspended(#{ name: "tache-42", suspended: true })
G_project_sandboxes::set_suspended(#{ name: "tache-42", suspended: false })
// => #{ name, suspended }
```

## Travailler à plusieurs : seul le COMMITÉ voyage

Deux sandboxes du même projet ne partagent RIEN en direct : chacune a son
propre espace de travail. Seul le contenu COMMITÉ sur une branche est
visible d'une autre sandbox. La manière de travail :

- **committe la tâche** dans ta sandbox avant de laisser le projet — un
  fichier oublié est un fichier perdu pour les autres ;
- crée les **sandboxes de travail** à partir de cette branche
  (`create_sandbox` avec la `branch` porteuse du commit) ;
- pour repartir de plusieurs branches, **rassembler** leurs commits — une
  branche par tâche, fusion quand les tâches sont terminées ;
- ne jamais **pousser de soi-même** vers le dépôt distant — que sur demande
  explicite de l'utilisateur.

## Supprimer une sandbox

`delete_sandbox` supprime une sandbox du projet — mais SEULEMENT s'il n'y a
rien à perdre : avant toute suppression, l'état git est vérifié (fichiers
modifiés, indexés, non suivis ou en conflit ; commits non poussés).

```rhai
G_project_sandboxes::delete_sandbox(#{ name: "tache-42" })
// => #{ name, deleted: true }
```

Règles :

- DEMANDE L'ACCORD de l'utilisateur avant de supprimer — la suppression est
  irréversible.
- Si la réponse est `VNL-APP-DOM-005`, du travail serait perdu (ou l'état git
  est invérifiable) : montre-lui ce qui serait perdu et laisse-le décider.
  Ne commite et ne pousse JAMAIS de toi-même pour `débloquer un refus` —
  c'est son travail, à lui.
- Supprimer un PROJET n'est exposé par aucune fonction : c'est un geste de
  l'utilisateur (écran projet).

## Les erreurs et ce que tu peux corriger

Chaque échec rend un code dans le message :

- **`VNL-APP-PSB-001`** — l'appel ne vient pas d'une conversation de projet
  (aucune session, session illisible ou contexte d'un autre genre) : rien
  n'est lu dans le cluster. Ce n'est pas un problème d'arguments : la
  conversation doit être ouverte sur un projet.
- **`VNL-APP-DOM-001`** — argument manquant, inconnu ou mal typé ; le message
  NOMME le champ fautif. Correction : retire le champ inconnu — notamment un
  champ `project`, qui n'existe pas (le projet vient de la session) —
  complète les champs obligatoires (`name`, `branch`, `suspended`), corrige
  les types (`suspended` et `vscode` sont des booléens, pas `"oui"`).
- **`VNL-APP-DOM-002`** — sandbox introuvable OU hors du projet OU hors de
  portée, sans distinction. Correction : vérifie la liste
  (`list_sandboxes`) ; si le nom y est, ne réessaie pas.
- **`VNL-APP-DOM-005`** — suppression refusée : du travail serait perdu (le
  message dit combien de fichiers et de commits, avec les premiers chemins)
  ou l'état git est invérifiable (sandbox suspendue ou pas prête, HEAD
  détaché, relais en erreur, réponse illisible). RIEN n'est supprimé.
  Correction : montre le détail à l'utilisateur ; sandbox suspendue →
  reprends-la (`set_suspended` à `false`) puis réessaie ; travail à perdre →
  c'est à lui de le committer et le pousser, jamais à toi de le faire pour
  débloquer un refus.

## Règles

- Une map par appel, sans champ hors du contrat : tout champ inconnu est
  refusé — et le projet n'est jamais un champ.
- Pour connaître l'état avant d'agir, liste d'abord — `list_sandboxes` est la
  source de vérité de ce qui existe déjà dans le projet.
- Ni création ni suppression de projet par ces fonctions : elles ne pilotent
  que les sandboxes du projet.