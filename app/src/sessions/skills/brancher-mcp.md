---
name: vanyline-brancher-mcp
description: Donner à des agents l'accès à un serveur MCP (déclarer un toolset avec un rôle, le lier au serveur dans un contexte). À lire dès qu'on parle d'un serveur MCP.
---

# Brancher un serveur MCP

Commence par chercher : `find("mots de la demande")` dans `rhai_pad`, lis les
skills rendus avant d'écrire quoi que ce soit.

Un nom de toolset, de contexte ou d'agent ne contient PAS de tiret : écris `mon_nom`.

Un serveur MCP se branche par un RÔLE. Le nom du rôle s'écrit dans `roles` ET dans `dependencies` :
sans `dependencies`, la création réussit mais le toolset est ignoré en session.
Il faut TROIS choses, avec le MÊME nom de rôle partout (ici `obs`) :

1. le toolset déclare le rôle (`roles` et `dependencies`) et l'importe dans son source (`import "obs" as mcp;`) ;
2. le contexte lie le rôle au nom du serveur (`roles: #{ obs: "grafana" }`) ;
3. le contexte nomme le toolset (`toolsets`).

## Étape 1 — le nom du serveur

```rhai
G_resources::list("lymaille_mcp_servers", "")
```

Prends le champ `name`. Ici `grafana`. La liste des serveurs est réservée aux administrateurs : si elle est refusée,
demande le nom à l'utilisateur. Pour voir ses outils : `inspect::open_mcp("grafana")` dans `rhai_pad`, puis
`modules()` et `functions()` dans `rhai_prod_inspect` (skill `vanyline-inspecter`).

## Étape 2 — le toolset

Toutes les clés sont obligatoires, même vides. Le nom n'a PAS de tiret.

```rhai
G_resources::create("lymaille_toolsets", #{
    active: #{
        name: "supervision",
        description: "Lire la supervision",
        version: "1.0.0",
        source: `import "obs" as mcp;

/// Cherche des tableaux de bord. Argument : le texte à chercher.
fn chercher(texte) {
    mcp::search_dashboards(#{ query: texte })
}`,
        skills: #{},
        requirements: #{},
        params: #{},
        roles: #{ obs: #{ name: "obs", required: true } },
        dependencies: ["obs"]
    }
})
```

Remplace `search_dashboards` par un outil réellement vu à l'étape 1.

## Étape 3 — le contexte

```rhai
G_resources::create("lymaille_contexts", #{
    context_type: "G_project",
    context: #{
        name: "supervision_projet",
        level: "user",
        parameters: #{},
        roles: #{ obs: "grafana" },
        overrides: #{},
        toolsets: ["supervision"]
    }
})
```

Pour que des agents s'en servent, attribue ce contexte à un projet (skill `vanyline-contexte-projet`).
