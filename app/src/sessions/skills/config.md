---
name: config
description: Configurer vanyline avec le toolset G_resources — fournisseurs de modèles, profils, agents, toolsets, serveurs MCP, types de contexte, contextes, tableaux de bord, widgets scriptés, contextes et sous-agents par projet ; l'ordre de création, les noms exacts des ressources, le format d'un tableau de bord et les erreurs courantes.
---

# Configurer vanyline

Le toolset `G_resources` lit et écrit la configuration :
`describe`, `list`, `get`, `create`, `update`, `delete`. Tu agis avec les droits
de l'utilisateur : un refus est normal quand ses droits ne suffisent pas.

Commence par `find("mots de la demande")` dans `rhai_pad`, lis les skills,
puis `describe()` : ressources et champs exacts — ne devine jamais un nom.

```rhai
G_resources::describe()
G_resources::list("lymaille_providers", "")   // filtre vide : tout
G_resources::get("lymaille_providers", 1)
```

## Une action = un skill

Pour ces actions, lis le skill dédié AVANT d'écrire : `brancher-mcp`,
`sous-agent`, `contexte-projet`, `creer-agent`,
`ajouter-modele`, `toolset-authoring`, `inspecter`.

## Les ressources, et à quoi elles servent

| Ressource | Rôle |
|---|---|
| `lymaille_providers` | un fournisseur de modèles (adresse, type, niveau `shared`/personnel, référence de secret) |
| `lymaille_profiles` | un profil : quel modèle d'un fournisseur, quels réglages ; un seul est le défaut |
| `lymaille_catalog_agents` / `lymaille_agents` | un agent (partagé / personnel) : profil, instructions, toolsets |
| `lymaille_catalog_toolsets` / `lymaille_toolsets` | un toolset (partagé / personnel) : fonctions Rhai et skills des agents |
| `lymaille_mcp_servers` | un serveur MCP joignable |
| `lymaille_catalog_context_types` | un type de contexte du catalogue (voir « Types de contexte ») |
| `lymaille_context_types` | un type de contexte privé (plus bas) |
| `lymaille_catalog_contexts` | un contexte publié : agent et toolsets d'un écran |
| `lymaille_contexts` | un contexte personnel de l'utilisateur ; `context_type` désigne son type |
| `dashboards` | un tableau de bord personnalisé ou complémentaire (plus bas) |
| `project-contexts` | le contexte d'un projet (plus bas) |
| `project-subagents` | les sous-agents d'un projet (plus bas) |
| `project-groups` | les groupes de projets (voir `domain`) |

Les ressources « catalogue » sont partagées, réservées aux administrateurs ; les
autres sont celles de l'utilisateur.

## Ordre de création d'une chaîne de modèle

Chaque étape dépend de la précédente : crée dans cet ordre, relis chaque création
(`get`) avant la suivante.

1. un fournisseur (`lymaille_providers`) — le secret s'écrit comme une RÉFÉRENCE
   (`VNL_SECRET_<NOM>`), jamais la valeur du secret ;
2. un profil (`lymaille_profiles`) qui nomme ce fournisseur ;
3. un agent (`lymaille_agents`) qui nomme ce profil ;
4. un contexte (`lymaille_contexts`) qui nomme cet agent, si l'utilisateur le
   choisit pour un écran.

Pour modifier : `get`, change les seuls champs voulus, puis `update` la
ressource complète — un `update` partiel peut être refusé. Ne supprime rien sans
demande nominative de l'utilisateur, et dis ce que tu supprimes.

## Types de contexte

Un contexte s'ouvre avec un **type de contexte** : du catalogue ou
**privé** (`lymaille_context_types` — aucun droit de script).

Le champ `context_type` d'un contexte personnel désigne son type ; la désignation
dépend de sa nature :

- un type du catalogue se désigne par `G_<nom>` — par exemple `G_home` ;
- un type privé se désigne par son nom seul — par exemple `mon_type`.

Un identifiant `H_…` et une casse réservée (`g_…`, `h_…`) sont refusés ; un
contexte qui désignait un type du catalogue par son nom seul ne s'ouvre plus.

Exemple — type privé :

```rhai
G_resources::create("lymaille_context_types", #{ allowed_agents: [], active: #{ name: "mon_type", version: "1.0.0", schema: #{ "type": "object" }, roles: [], includes: [] }, draft: () })
```

## Les tableaux de bord (`dashboards`)

Champs : `screen`, `kind`, `title`, `body` ; `id`, `owner_id`, `created_at`,
`updated_at` sont posés par le serveur.

- `screen` : `"home"`, `"project/<id>"` ou `"sandbox/<id>"` ; `<id>` est
  l'identifiant NUMÉRIQUE du projet
  (aussi pour une sandbox), sans zéro de tête. Ne change plus après création.
  Pour un tableau de projet ou de sandbox, appelle `G_ui::dashboard_screens` avant
  d'écrire, au lieu de demander l'identifiant.
- `kind` : `"custom"` (personnalise un écran) ou `"complementary"` (tableau en
  plus) ; aucune autre valeur.
- `title` : non vide, 200 octets au plus.
- `body` : EXACTEMENT `#{ layout: #{ columns: 12 }, widgets: [ … ] }` — jamais
  `definition`, `spec`, `config` ni `panels` ; grille de 12 colonnes. Chaque widget :
  `#{ id: "w-1", type: "…", config: #{}, x: 0, y: 0, w: 6, h: 8 }` — `id`
  unique, `x`/`w` en colonnes (0 à 11, `x + w` ≤ 12), `y`/`h` en lignes,
  `config` un objet (vide si le type n'en demande pas).

Types de widget (liste exhaustive, noms EXACTS — un tiret compte) : `artifacts`,
`bar`, `chat`, `code-health`, `dashboards`, `feed`, `markdown`, `memory`, `mermaid`,
`pie`, `projects`, `runs`, `sandboxes`, `scripted`, `specdd`, `timeseries`, `usage`,
`workflows`.
Restrictions d'écran : `artifacts`, `feed` et `memory` seulement sur `project/<id>` ;
`code-health` et `specdd` seulement sur `sandbox/<id>` ; `dashboards`, `usage` et `workflows`
seulement sur `project/<id>` ou `sandbox/<id>` (pas sur `home`) ; les autres sur tout écran.
Un `markdown` porte son texte dans `config` ; vérifie la forme des autres via `describe()`.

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

Pour VOIR un tableau sans l'enregistrer : le toolset `G_ui` (éphémère).

## Widgets scriptés

Un widget `scripted` porte sa `config` en `#{ script, ttl_secs? }` : script non
vide, `ttl_secs` entier ≥ 0 optionnel (au-delà, recalcul). Le script rend EXACTEMENT
`#{ type, config }` : un type scriptable (`bar`, `pie`) —
`bar`/`pie` : `#{ title?, data: [#{ label, value }] }`. Toute autre sortie est
refusée.

Un script n'appelle que les rôles MCP des toolsets accordés à son contexte
(montés sous le nom du rôle) : préalable, le type de contexte de l'écran (`G_home`,
`G_project`, `G_sandbox`) accorde le toolset dans `script_grants`
(`#{ toolsets: [...], modules: [] }`) — écriture d'administrateur.

Exemple — toolset `supervision`, rôle `obs`, serveur `grafana` (skill `brancher-mcp`) :

```rhai
let reponse = obs::search_dashboards(#{ query: "erreur" });
#{ type: "pie", config: #{ title: "Trouvés", data: [#{ label: "trouvés", value: reponse.nombre }] } }
```

## Contextes et sous-agents par projet

`project-contexts` attribue un contexte à un projet : au plus une ligne par
(projet, emplacement). Champs : `project` (nom, non vide), `slot` (`"project"` ou `"sandbox"`) et
`context` (nom d'un
contexte personnel ou du catalogue `G_…` ; jamais `H_…`, jamais de nature
`config`).

`project-subagents` liste les sous-agents des conversations du projet : au plus
une ligne par projet. Champs : `project` (nom, non vide) et `agents` (noms — personnels
ou du catalogue, de nature `sub` ; doublons retirés).
Une liste vide (`[]`) vaut « aucune délégation ».

Un sous-agent travaille dans le contexte de la conversation (sa sandbox, ou
rien en conversation de projet) ou sur une sandbox désignée du projet, que tu
ne sais pas lister : demande son nom à l'utilisateur. D'une sandbox à l'autre,
seul le commité est visible.

Exemples : skills `contexte-projet`, `sous-agent`.

## Erreurs courantes

- `invalid body` — le corps ne correspond pas à la forme de la ressource (champ inconnu ou de mauvais type, `body` d'un tableau pas
  `{ layout, widgets }`). Relis `describe()` et compare champ par champ.
- `hook refused: missing field …` — un champ obligatoire manque : ajoute-le.
- un refus de droits — dis-le à l'utilisateur, ne contourne pas.

## Ce que tu ne peux pas faire ici

Tu ne configures pas les réglages globaux, ni les secrets eux-mêmes (jamais
lisibles ni écrivables par toi), ni les artefacts.
