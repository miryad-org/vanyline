---
name: vanyline-contexte-projet
description: Donner à un projet (ou à ses sandboxes) des toolsets ou des serveurs MCP en plus, en lui attribuant un contexte.
---

# Attribuer un contexte à un projet

Un nom de toolset, de contexte ou d'agent ne contient PAS de tiret : écris `mon_nom`.

Le contexte attribué S'AJOUTE à celui de l'application : on n'y met que ce qu'on veut en plus.

1. Le contexte doit exister (skill `vanyline-brancher-mcp`, étape 3). Exemple minimal :

```rhai
G_resources::create("lymaille_contexts", #{
    context_type: "G_project",
    context: #{ name: "extras_projet", level: "user", parameters: #{}, roles: #{}, overrides: #{}, toolsets: [] }
})
```

2. L'attribuer. `slot` vaut `"project"` (conversation du projet) ou `"sandbox"` (conversation de ses sandboxes).
   Le nom du projet : demande-le à l'utilisateur.

```rhai
G_resources::create("project-contexts", #{ project: "mon-projet", slot: "project", context: "extras_projet" })
```

Une seule ligne par (projet, slot) : s'il en existe une (`G_resources::list("project-contexts", "")`), fais `update`.
