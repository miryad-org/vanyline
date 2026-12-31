---
name: creer-agent
description: Créer un agent personnel (consignes et modèle) que l'utilisateur pourra choisir pour ses conversations.
---

# Créer un agent

Un nom de toolset, de contexte ou d'agent ne contient PAS de tiret : écris `mon_nom`.

`kind` vaut `"work"` pour un agent de conversation (`"sub"` : voir `sous-agent`).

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
(choix des agents) — ou te le demande : `G_agent_choices::set_agent_choice(#{ slot: "home", agent: "relecteur_de_specs" })`
règle l'agent qui ouvre ses conversations d'accueil, de projet et de sandbox (par défaut ou pour un projet via
`project`) ; l'emplacement `config` se règle seulement à l'écran de configuration, jamais par toi.
