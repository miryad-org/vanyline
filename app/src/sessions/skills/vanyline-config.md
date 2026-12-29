---
name: vanyline-config
description: Configurer vanyline avec le toolset G_resources — fournisseurs de modèles, profils, agents, toolsets, serveurs MCP, types de contexte, contextes, tableaux de bord, contextes et sous-agents par projet ; l'ordre de création, les noms exacts des ressources, le format d'un tableau de bord et les erreurs courantes.
---

# Configurer vanyline

Le toolset `G_resources` lit et écrit la configuration de l'application :
`describe`, `list`, `get`, `create`, `update`, `delete`. Tu agis avec les droits
de l'utilisateur : un refus est normal quand ses droits ne suffisent pas.

**Commence toujours par `describe()`** : il rend les ressources et leurs champs
exacts. Ne devine jamais un nom de champ.

```rhai
G_resources::describe()
G_resources::list("lymaille_providers", "")   // filtre vide : tout
G_resources::get("lymaille_providers", 1)
```

## Une action = un skill

Pour ces actions, lis le skill dédié AVANT d'écrire : `vanyline-brancher-mcp`,
`vanyline-sous-agent`, `vanyline-contexte-projet`, `vanyline-creer-agent`,
`vanyline-ajouter-modele`, `toolset-authoring`, `vanyline-inspecter`.

## Les ressources, et à quoi elles servent

| Ressource | Rôle |
|---|---|
| `lymaille_providers` | un fournisseur de modèles (adresse, type `openai`…, niveau `shared` ou personnel, référence de secret) |
| `lymaille_profiles` | un profil de modèle : quel modèle d'un fournisseur, avec quels réglages ; un seul est le profil par défaut |
| `lymaille_catalog_agents` / `lymaille_agents` | un agent (partagé / personnel) : son profil, ses instructions, ses toolsets |
| `lymaille_catalog_toolsets` / `lymaille_toolsets` | un toolset (partagé / personnel) : fonctions Rhai et skills mis à disposition des agents |
| `lymaille_mcp_servers` | un serveur MCP joignable par le réseau interne |
| `lymaille_catalog_context_types` | un type de contexte du catalogue (accueil, configuration, projet, sandbox — voir « Types de contexte ») |
| `lymaille_catalog_contexts` | un contexte publié : quel agent et quels toolsets pour un écran |
| `lymaille_contexts` | un contexte personnel de l'utilisateur ; son champ `context_type` désigne son type (voir « Types de contexte ») |
| `dashboards` | un tableau de bord personnalisé ou complémentaire (voir plus bas) |
| `project-contexts` | le contexte attribué à un projet (voir plus bas) |
| `project-subagents` | les sous-agents disponibles dans les conversations d'un projet (voir plus bas) |

Les ressources « catalogue » sont partagées et réservées aux administrateurs ; les
ressources sans « catalog » sont celles de l'utilisateur.

## Ordre de création d'une chaîne de modèle

Une chose dépend de la précédente : crée dans cet ordre, relis chaque création
(`get`) avant de passer à la suivante.

1. un fournisseur (`lymaille_providers`) — le secret s'écrit comme une RÉFÉRENCE
   (`VNL_SECRET_<NOM>`), jamais la valeur du secret ;
2. un profil (`lymaille_profiles`) qui nomme ce fournisseur ;
3. un agent (`lymaille_agents`) qui nomme ce profil ;
4. un contexte (`lymaille_contexts`) qui nomme cet agent, si l'utilisateur veut
   le choisir pour un écran.

Pour modifier, lis d'abord (`get`), change les seuls champs voulus, puis `update`
avec la ressource complète : un `update` partiel peut être refusé.
Ne supprime rien sans que l'utilisateur l'ait demandé nommément, et dis
exactement ce que tu supprimes.

## Types de contexte

Un contexte s'ouvre avec un **type de contexte** : un type du catalogue
(`lymaille_catalog_context_types` — accueil, configuration, projet, sandbox) ou
un type **privé** que l'utilisateur crée pour lui-même (ressource
`lymaille_context_types` ; un type privé ne donne aucun droit de script).

Le champ `context_type` d'un contexte personnel (`lymaille_contexts`) désigne
son type, et la désignation dépend de la nature du type :

- un type du catalogue se désigne par `G_<nom>` — par exemple `G_home` ;
- un type privé se désigne par son nom seul — par exemple `mon-type`.

Un identifiant `H_…` et une casse réservée (`g_…`, `h_…`) sont refusés.
Attention : un contexte qui désignait un type du catalogue par son nom seul ne
s'ouvre plus — écrire `G_<nom>`.

La ressource `lymaille_context_types` (types privés) n'est pas parmi celles que
`G_resources` lit et écrit : tu ne désignes des types privés que dans le champ
`context_type` d'un contexte.

## Les tableaux de bord (`dashboards`)

Champs : `screen`, `kind`, `title`, `body`. (`id`, `owner_id`, `created_at`,
`updated_at` sont posés par le serveur : ne les envoie pas.)

- `screen` : `"home"` (accueil), `"project/<id>"` (écran d'un projet) ou
  `"sandbox/<id>"` (vue d'ensemble de sandbox) ; `<id>` est l'identifiant
  NUMÉRIQUE du projet (pour une sandbox aussi : on personnalise par projet),
  sans zéro de tête. Ne change plus après création.
- `kind` : `"custom"` (personnalise un écran) ou `"complementary"` (tableau en
  plus). Aucune autre valeur n'est acceptée.
- `title` : non vide, 200 octets au plus.
- `body` : EXACTEMENT `#{ layout: #{ columns: 12 }, widgets: [ … ] }` — pas
  `definition`, ni `spec`, ni `config`, ni `panels`. La grille a 12 colonnes
  (seule valeur légale). Chaque widget :
  `#{ id: "w-1", type: "…", config: #{}, x: 0, y: 0, w: 6, h: 8 }` — `id`
  unique dans le tableau, `x`/`w` en colonnes (0 à 11, `x + w` ≤ 12), `y`/`h` en
  lignes, `config` est un objet (vide si le type n'en demande pas).

Types de widget (liste exhaustive, noms EXACTS — un tiret compte) : `artifacts`,
`bar`, `chat`, `code-health`, `dashboards`, `feed`, `markdown`, `memory`, `mermaid`,
`pie`, `projects`, `runs`, `sandboxes`, `scripted`, `timeseries`, `usage`, `workflows`.
Restrictions d'écran : `artifacts`, `feed` et `memory` seulement sur `project/<id>` ;
`code-health` seulement sur `sandbox/<id>` ; `dashboards`, `usage` et `workflows` seulement
sur `project/<id>` ou `sandbox/<id>` (pas sur `home`) ; les autres sur tout écran.
Un `markdown` porte son texte dans `config` ; vérifie la forme des autres avec
`describe()` avant de les écrire.

```rhai
G_resources::create("dashboards", #{
    screen: "home",
    kind: "custom",
    title: "Accueil",
    body: #{
        layout: #{ columns: 12 },
        widgets: [
            #{ id: "w-projects", type: "projects", config: #{}, x: 0, y: 0, w: 6, h: 8 },
            #{ id: "w-chat",     type: "chat",     config: #{}, x: 6, y: 0, w: 6, h: 8 }
        ]
    }
})
```

Pour VOIR un tableau sans l'enregistrer, utilise plutôt le toolset
`G_ui` (tableau éphémère).

## Contextes et sous-agents par projet

`project-contexts` attribue un contexte à un projet : au plus une ligne par
(projet, emplacement). Champs : `project` (nom du projet, non vide), `slot`
(`"project"` ou `"sandbox"` — la conversation de projet ou celle de sa
sandbox) et `context` (nom d'un contexte personnel de l'utilisateur ou d'un
contexte du catalogue `G_…` ; jamais un identifiant `H_…`, jamais un contexte
de nature `config`).

```rhai
G_resources::create("project-contexts", #{
    project: "mon-projet",
    slot: "project",
    context: "forge"
})
```

`project-subagents` liste les sous-agents disponibles dans les conversations
du projet : au plus une ligne par projet. Champs : `project` (nom du projet,
non vide) et `agents` (liste de noms de sous-agents — personnels ou du
catalogue, de nature `sub` ; les doublons sont retirés). Une liste vide
(`[]`) vaut « aucune délégation dans ce projet ».

```rhai
G_resources::create("project-subagents", #{
    project: "mon-projet",
    agents: ["sub-revue", "sub-tests"]
})

// Retirer toute délégation : liste vide.
G_resources::update("project-subagents", 1, #{
    project: "mon-projet",
    agents: []
})
```

Un sous-agent travaille dans le contexte de la conversation (sa sandbox, ou
rien en conversation de projet) ou sur une sandbox désignée du projet, que tu
ne sais pas lister : demande son nom à l'utilisateur. D'une sandbox à l'autre,
seul le commité est visible.

## Erreurs courantes

- `invalid body` — sans autre détail : le corps ne correspond pas à la forme de la
  ressource (champ inconnu, champ du mauvais type, `body` d'un tableau de bord
  qui n'est pas `{ layout, widgets }`). Relis `describe()` et compare champ par
  champ ; ne tente pas de variantes au hasard.
- `hook refused: missing field …` — un champ obligatoire manque : ajoute-le.
- un refus de droits — dis-le à l'utilisateur, ne contourne pas.

## Ce que tu ne peux pas faire ici

Tu ne configures pas les réglages globaux de l'application, ni les secrets
eux-mêmes (leur valeur n'est jamais lisible ni écrivable par toi), ni les
artefacts.
