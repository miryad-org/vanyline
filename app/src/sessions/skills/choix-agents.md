---
name: choix-agents
description: Régler, à la demande de l'utilisateur, quel agent ouvre ses conversations d'accueil, de projet et de sandbox — par défaut ou pour un projet — avec les fonctions du toolset G_agent_choices ; l'emplacement config se lit mais ne se règle que depuis l'écran ; erreurs VNL-APP-AGM-001 et VNL-APP-AGC-010/011/012 et leurs corrections.
---

# Les choix d'agents

À la DEMANDE de l'utilisateur seulement, tu règles quel agent ouvre ses
conversations : l'accueil (`home`), la vue projet (`project`) et la vue sandbox
(`sandbox`), par défaut ou pour UN projet. Ces fonctions écrivent par les mêmes
règles que l'écran de réglage : aucun second contrôle, et aucun argument ne
nomme un utilisateur — les choix portent toujours sur ceux de l'appelant.

## Lister les choix

```rhai
G_agent_choices::list_agent_choices(#{})
// => #{ defaults: #{ config, home, project, sandbox },
//      projects: #{ <projet>: #{ project, sandbox } } }
```

Chaque valeur est un nom d'agent ou `()` (aucun choix). L'emplacement `config`
apparaît ici — il se LIT, mais il ne se règle PAS depuis une conversation
(voir plus bas).

## Régler un choix

```rhai
G_agent_choices::set_agent_choice(#{
    slot: "home",
    agent: "mon_agent"
})
// => #{ slot: "home", project: (), agent: "mon_agent" }
```

Pour un projet, ajoute `project` (permis seulement pour `project` et
`sandbox`, et le projet doit être celui de l'appelant) :

```rhai
G_agent_choices::set_agent_choice(#{
    slot: "project",
    project: "mon_projet",
    agent: "mon_agent"
})
```

Pour RETIRER un choix, passe `agent: ()` — jamais l'absence de la clé `agent`
(ce n'est pas un retrait, c'est un argument manquant : `VNL-APP-AGM-001`).

## Les règles

- L'emplacement `config` se règle SEULEMENT depuis l'écran de configuration :
  y écrire (poser ou retirer) est refusé (`VNL-APP-AGM-001`) — un mauvais
  choix priverait de l'assistant qui sert à réparer la configuration. Le lire
  reste permis.
- La clé `agent` est obligatoire ; son absence n'est jamais un retrait.
- Ne règle un choix que si l'utilisateur te le A DEMANDÉ — jamais de ta propre
  initiative, jamais « pour aider ».
- Un changement ne vaut que pour les conversations ouvertes APRÈS : les
  sessions déjà ouvertes gardent l'agent avec lequel elles ont ouvert.

## Les erreurs et ce que tu peux corriger

- **`VNL-APP-AGM-001`** — argument absent, mal typé, inconnu, ou emplacement
  `config` en écriture. Le message nomme le champ fautif. Correction : complète
  `slot` et `agent`, retire les champs inconnus ; si c'est `config`, dis à
  l'utilisateur de le régler depuis l'écran de configuration.
- **`VNL-APP-AGC-010`** — emplacement inconnu (pas `config`, `home`, `project`,
  `sandbox`) ou `project` porté hors des emplacements `project`/`sandbox`.
  Correction : corrige l'emplacement ou déplace `project`.
- **`VNL-APP-AGC-011`** — projet introuvable ou d'un autre utilisateur, sans
  distinction. Correction : vérifie le nom du projet (`G_domain` ou l'écran
  projet) ; s'il n'y est pas, ne réessaie pas.
- **`VNL-APP-AGC-012`** — agent inutilisable pour cet emplacement : il
  n'existe plus, ou sa nature ne convient pas (`config` attend un agent de
  configuration, les autres un agent de travail). Correction : vérifie les
  agents disponibles (`G_resources::list("lymaille_agents", "")`) et choisis
  un agent de la bonne nature.