---
name: review
description: Relecture en lecture seule d'un projet — santé du code, éléments SpecDD ouverts, lecture de fichiers, liste de répertoires, recherche de fichiers et de contenu, diagnostics LSP. Avec les fonctions du toolset G_review — aucune écriture, aucune commande, la relecture ne modifie jamais le travail d'un autre.
---

# Relire un projet sans rien exécuter

Le toolset `G_review` expose les fonctions de LECTURE SEULE de la sandbox :
santé du code, éléments SpecDD ouverts, lecture de fichiers, liste de
répertoires, recherche, diagnostics LSP. Ce toolset ne peut RIEN exécuter ni
modifier : pas de commande shell, pas d'écriture ni de suppression de fichier.
Sers-t'en pour relire le travail — comparer à une demande, vérifier ce qui a
été fait, signaler des écarts.

## Santé du code

```rhai
G_review::code_health(#{detail: "summary"})
// => l'état de santé du code du pod — toujours disponible, calculé en
//    arrière-plan ; cet outil ne déclenche jamais de calcul
G_review::code_health(#{detail: "issues", limit: 50})
// => les problèmes par fichier
```

L'état est recalculé après un délai de calme : si la phase est « en cours » ou
« en attente », attends qu'elle se termine avant de lire les détails.

## Éléments SpecDD ouverts

```rhai
G_review::specdd(#{kinds: ["task_open"], limit: 20})
// => les tâches `[ ]`/`[!]`/`[?]` des fichiers `.sdd` et les Open Issues des
//    documents `dsd/**/*.md`
```

## Lire les fichiers

```rhai
G_review::list_directory(#{path: "src", depth: 2})
// => l'arborescence compacte du répertoire
G_review::find_files(#{pattern: "**/*.rs"})
// => les fichiers du motif glob
G_review::search(#{pattern: "fn main"})
// => les occurrences dans le contenu des fichiers
G_review::read_file(#{path: "src/main.rs", offset: 0, limit: 200})
// => le fichier, rendu en lignes numérotées
G_review::lsp_diagnostics(#{path: "src/main.rs"})
// => les erreurs et avertissements du serveur LSP
```

## Règles

- Lecture seule : ce toolset n'offre aucune écriture ni aucune commande. Pour
  modifier le travail, c'est l'agent du projet qui le fait — pas la relecture.
- `code_health` ne déclenche jamais de calcul : il lit l'état calculé en
  arrière-plan ; s'il est « en cours » ou « en attente », attends et relis.
- Chaque fonction documente ses champs dans sa ligne d'usage (`Usage: `) —
  lis-la avant d'appeler.