---
name: toolset-authoring
description: Écrire un toolset et ses skills — inspecter les modules et les serveurs MCP avec rhai_prod_inspect sans rien exécuter, articuler toolsets, contextes et types de contexte, publier et faire un essai.
---

# Écrire un toolset

Avant d'écrire un toolset, lis ce skill : il dit comment découvrir ce qui
existe sans rien exécuter, comment écrire un toolset et ses skills, comment
articuler toolsets, contextes et types de contexte, puis publier et faire un
essai.

## Inspecter sans rien exécuter

Tu disposes de `rhai_prod_inspect()` : un pad de lecture seule. Les fonctions
d'introspection y sont exécutées ; pour les modules et les serveurs MCP de la
cible, les fonctions gardent leurs noms, signatures et documentation, mais
tout appel rend une erreur d'inspection — rien n'est exécuté, aucun serveur
n'est contacté.

L'ouverture se fait dans `rhai_pad` (là où vit le module `inspect`) ; l'exploration
se fait ensuite dans `rhai_prod_inspect`, qui refuse tout script tant qu'aucune
cible n'est ouverte. Exemple : dans `rhai_pad`,
`inspect::open_context("G_home", "G_home")` ; puis dans `rhai_prod_inspect`,
liste les modules.

La cible se pilote par quatre fonctions du module `inspect` :

- ouvre le CONTEXTE (`inspect::open_context(agent, context)`) pour lister ses
  toolsets, ses skills et ses modules projetés — les modules bruts de l'hôte
  (`host`, `k8s`, `http`) y compris, découverts sans être appelés ;
- ouvre une SESSION passée (`inspect::open_session(id)`) pour relire ce
  qu'elle a fait (skill `config-sessions`) ;
- décrit la cible ouverte (`inspect::target`) ;
- referme la cible (`inspect::close`).

Les modules MCP que le contexte accorde sont projetés comme les autres :
leurs outils gardent noms, paramètres et documentation, mais les appeler rend
une erreur d'inspection — aucun serveur n'est contacté. Il n'existe PAS de
fonction d'inspection qui « ouvre un serveur MCP » : on découvre ses outils à
travers le contexte qui le projette.

## Écrire un toolset et ses skills

Un toolset porte : un nom, une description, une version, un SOURCE rhai, zéro
ou plusieurs dépendances, zéro ou plusieurs skills.

- le source déclare une fonction par besoin, chacune documentée par un
  commentaire `///`, et n'importe que des modules réellement déclarés en
  dépendance (module d'hôte ou serveur MCP — requis ou optionnel) ;
- un skill est un fichier `SKILL.md` : frontmatter `name` (minuscules et
  tirets) et `description`, puis un corps qui explique au modèle les formes
  exactes des arguments, les erreurs et leurs corrections, et un exemple
  complet ;
- un toolset livré porte AU MOINS UN skill : sans lui, le modèle tâtonne —
  c'est le cas du skill `vanyline-config`, né d'une quinzaine d'essais refusés.

## Articuler toolsets, contextes et types de contexte

- un TOOLSET donne des fonctions et des skills ;
- un TYPE DE CONTEXTE porte la nature d'une session (travail ou configuration)
  et son agent par défaut ;
- un CONTEXTE nomme un type de contexte et les toolsets dont la session se
  sert.

Donc : créer des fonctions = écrire un toolset ; donner accès à un écran =
nommer le toolset au contexte de cet écran. Ne jamais accorder un droit par
contournement (dépendance vers le module brut `host`, toolset d'un autre
périmètre).

## Publier et faire un essai

La publication passe par le catalogue de l'application (les toolsets publiés
sont gérés : une ligne d'administrateur reste intacte). Après publication,
FAIS UN ESSAI : ouvre une session sur un contexte qui nomme le toolset,
demande une tâche qui l'emploie, relis le résultat. Ce qui rate se corrige
dans le source ou le skill — jamais dans la session.