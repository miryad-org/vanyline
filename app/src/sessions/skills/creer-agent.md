---
name: vanyline-creer-agent
description: Créer un agent personnel (consignes et modèle) que l'utilisateur pourra choisir pour ses conversations.
---

# Créer un agent

Un nom de toolset, de contexte ou d'agent ne contient PAS de tiret : écris `mon_nom`.

`kind` vaut `"work"` pour un agent de conversation (`"sub"` : voir `vanyline-sous-agent`).

```rhai
G_resources::create("lymaille_agents", #{
    definition: #{
        id: "relecteur_de_specs",
        kind: "work",
        prompt: "Tu relis les spécifications et tu signales les ambiguïtés. Réponds en français."
    }
})
```

`profile: "nom-du-profil"` fixe son modèle (liste : `G_resources::list("lymaille_profiles", "")`). Les toolsets ne se
mettent PAS sur l'agent : ils viennent du contexte. L'utilisateur choisit ensuite cet agent dans les réglages
(choix des agents) : tu ne peux pas le faire à sa place.
