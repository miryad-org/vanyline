---
name: vanyline-inspecter
description: Voir sans rien exécuter les modules réels de l'application, les outils d'un serveur MCP, ou ce qu'un contexte donne à un agent.
---

# Inspecter

Deux outils. D'abord dans `rhai_pad`, on OUVRE une cible ; ensuite dans `rhai_prod_inspect`, on REGARDE.
Rien n'est jamais exécuté : appeler une fonction dans `rhai_prod_inspect` rend une erreur, c'est normal.

| Pour voir | dans `rhai_pad` |
|---|---|
| les outils d'un serveur MCP | `inspect::open_mcp("grafana")` |
| les modules réels de l'application et ceux d'un contexte | `inspect::open_context("G_config", "G_config")` |
| un contexte à toi | `inspect::open_context("G_project", "supervision_projet")` |

Puis dans `rhai_prod_inspect` : `modules()`, `functions()`, `toolsets()`, `skills()`, `find("mots")`.

`modules()` montre aussi les modules qu'un toolset peut prendre en `dependencies` (dont `http`, réservé aux
toolsets des administrateurs). Tu ne peux pas les
appeler toi-même.

`mcp server unavailable` : le serveur n'existe pas OU tu n'as pas le droit d'y accéder. Un serveur en mode `forward`
(jeton de l'utilisateur) ne s'inspecte pas (`forward auth needs an interactive session`) : n'insiste pas, demande à
l'utilisateur le nom des outils.
