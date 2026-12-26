---
name: config-sessions
description: Relire l'historique des sessions de configuration — ce que les modules de configuration permettent et ne permettent pas — avec l'outil d'inspection rhai_prod_inspect, sans rien exécuter.
---

# Relire l'historique des sessions

Avant d'exploiter l'historique des sessions de configuration, lis ce skill :
il dit ce que les modules de configuration permettent et ne permettent pas,
et comment le VÉRIFIER sur la cible ouverte plutôt que le deviner.

## Ce que permet l'inspection

Tu disposes de `rhai_prod_inspect()` : un pad de lecture seule. Les fonctions
d'introspection y sont exécutées pour de vrai ; les fonctions des modules de
la cible (toolsets, modules MCP) gardent leurs noms, signatures et
documentation, mais tout appel rend une erreur d'inspection — rien n'est
exécuté, aucun serveur n'est contacté, rien n'est sauvegardé.

L'ouverture se fait dans `rhai_pad` (là où vit le module `inspect`) ; l'exploration
se fait ensuite dans `rhai_prod_inspect`, qui refuse tout script tant qu'aucune
cible n'est ouverte. Exemple : dans `rhai_pad`,
`inspect::open_context("G_home", "G_home")` ; puis dans `rhai_prod_inspect`,
liste les modules.

- ouvre le CONTEXTE courant (`inspect::open_context`) pour découvrir ce que le
  contexte accorde : toolsets nommés, modules projetés, skills, variables ;
- ouvre une SESSION passée (`inspect::open_session`) pour relire son
  historique : ses variables se lisent (en lecture seule), ses fonctions sont
  listées mais non appelables.

## Ce que les modules de configuration permettent…

…et ne permettent pas — à vérifier sur la cible ouverte, pas à supposer :

- les toolsets de configuration (ressources, sandbox, domaine, workflows,
  artefacts, interfaces, veille) lisent et écrivent leur périmètre, sous les
  droits de l'utilisateur — un refus de droits est normal et se dit, il ne se
  contourne pas ;
- les réglages globaux de l'application, la VALEUR des secrets (jamais lisible
  ni écrivable — seulement des RÉFÉRENCES), et tout ce qui est hors du
  périmètre d'un toolset : ces appels n'existent pas ou sont refusés.

## Avant d'écrire

Relis d'abord ce que les sessions passées ont découvert — variables et
fonctions listées par l'inspection — puis vérifie la forme exacte sur la
cible : `G_resources::describe()` d'abord (skill `vanyline-config`), et
jamais un nom de champ deviné.