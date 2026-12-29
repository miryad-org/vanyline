---
name: vanyline-sous-agent
description: Créer un sous-agent (relecteur, validateur, chercheur…) et le rendre disponible dans les conversations d'un projet.
---

# Créer un sous-agent pour un projet

Un nom de toolset, de contexte ou d'agent ne contient PAS de tiret : écris `mon_nom`.

Deux écritures. Le nom du projet : demande-le à l'utilisateur, tu ne peux pas lister les projets.

## Étape 1 — l'agent

`kind` vaut `"sub"`. Le `prompt` dit ce que l'agent vérifie et ce qu'il doit répondre.

```rhai
G_resources::create("lymaille_agents", #{
    definition: #{
        id: "validateur",
        kind: "sub",
        prompt: "Tu vérifies le travail demandé. Lis les fichiers, lance les tests, puis réponds PASS ou FAIL avec la liste des écarts. Tu ne modifies rien."
    }
})
```

Pour changer son modèle, ajoute `profile: "nom-du-profil"` dans `definition`.

Un sous-agent lancé depuis la conversation d'un projet, sans sandbox désignée, ne peut ni lire les fichiers ni lancer de
commandes : écris un `prompt` adapté, ou délègue depuis une sandbox.

## Étape 2 — le déclarer sur le projet

Regarde d'abord si le projet a déjà une ligne :

```rhai
G_resources::list("project-subagents", "")
```

S'il n'y en a pas :

```rhai
G_resources::create("project-subagents", #{ project: "mon-projet", agents: ["validateur"] })
```

S'il y en a une, `update` avec son `id` et la liste COMPLÈTE (les anciens plus le nouveau).

Rien d'autre à faire : les conversations de ce projet proposent alors la délégation.
