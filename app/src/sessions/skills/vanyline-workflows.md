---
name: vanyline-workflows
description: Lire, créer, modifier, lancer, suivre et annuler les workflows d'un projet de l'utilisateur et leurs runs — avec les fonctions du toolset G_vanyline_workflows, les portées project et sandbox, les kinds par portée, le format des steps, les erreurs VNL-APP-WFM-001 à 005 et leurs corrections.
---

# Les workflows de l'utilisateur

Le toolset `G_vanyline_workflows` expose huit fonctions — toutes prennent UNE map
d'arguments, en rendent une map ou une liste de maps, et agissent sous l'identité
de l'utilisateur (les mêmes fonctions de service que les routes REST). Un objet
d'un autre utilisateur est introuvable, sans distinction.

## Les portées et les kinds

Un workflow a UNE portée, fixée à la création :

- `project` — kinds `subagent` et `rhai` ;
- `sandbox` — kinds `subagent`, `rhai`, `shell` et `gate`.

`shell` et `gate` n'existent qu'en portée `sandbox` : un step de ces kinds dans un
workflow de portée `project` est refusé (`VNL-APP-WFM-003`). La portée d'un
workflow existant ne se change pas — crée un autre workflow.

## Le format des steps

`steps` est un tableau d'étapes ; chaque step est une map à quatre champs :
`id` (unique dans le workflow), `depends_on` (liste d'`id` d'étapes préalables),
`kind` et `config` :

```rhai
[
    #{ id: "a", depends_on: [], kind: "subagent",
       config: #{ agent: "mon-agent", task: "vérifie que les tests passent" } },
    #{ id: "b", depends_on: ["a"], kind: "rhai",
       config: #{ script: "mcp_call_tool(...)" } },
]
```

La `config` par kind :

- `subagent` : `#{ agent: <nom d'un sous-agent publié>, task: <gabarit>,
  max_secs?: <entier>, max_turns?: <entier> }` ;
- `rhai` : `#{ script: <texte> }` ;
- `shell` (sandbox seulement) : `#{ script: <texte>, cwd?: <chemin relatif>,
  env?: #{ nom: valeur }, allow_failure?: <booléen> }` ;
- `gate` (sandbox seulement) : passe de santé du code (vérifications et seuils) —
  vérifie la forme exacte avant de l'écrire.

La clé `_run` d'une `config` est ÉCRASÉE au lancement : le contexte du run est
injecté par l'application, tu ne peux ni le fournir ni le usurper.

## Lister et lire

```rhai
G_vanyline_workflows::list_workflows(#{ project: "vynil" })
// => [{ id, name, scope, description, kinds, steps_count }]
G_vanyline_workflows::get_workflow(#{ project: "vynil", id: 1 })
// => #{ id, name, scope, description, steps }
```

## Créer un workflow

```rhai
G_vanyline_workflows::create_workflow(#{
    project: "vynil",
    name: "ci",
    scope: "project",
    description: "Intégration continue",
    steps: [
        #{ id: "a", depends_on: [], kind: "subagent",
           config: #{ agent: "config", task: "vérifie les tests" } }
    ]
})
// => #{ id, name, scope }
```

## Lancer un run — annonce d'abord, puis lancement

**Annonce à l'utilisateur ce que tu vas lancer (quel workflow, dans quel projet,
avec quelle sandbox) AVANT de le lancer**, puis lance :

```rhai
G_vanyline_workflows::launch_workflow(#{ project: "vynil", id: 1 })
// => #{ run_id }
```

- une portée `sandbox` exige l'argument `sandbox` et la sandbox doit être
  `Running` — vérifie son état (écran sandbox, `G_vanyline_domain`) avant de
  lancer, sinon `VNL-APP-WFM-004` ;
- le run est tracé `triggered_by = "agent"` et visible dans l'historique des
  runs, comme les lancements de l'utilisateur.

## Modifier un workflow

```rhai
G_vanyline_workflows::update_workflow(#{
    project: "vynil", id: 1,
    steps: [ /* nouvelles steps */ ]
})
// => #{ id, name, scope }
```

Éditer un workflow N'AFFECTE PAS ses runs en cours : un run exécute la définition
matérialisée à son lancement. La modification joue au lancement suivant — pas
besoin d'attendre la fin des runs pour éditer, mais pas besoin de les annuler
non plus. La portée ne se change pas (la clé `scope` est refusée ici).

## Suivre et annuler les runs

```rhai
G_vanyline_workflows::list_runs(#{ project: "vynil", limit: 20 })
// => [{ run_id, workflow, scope, sandbox, triggered_by, started_at, state }]
//    — au plus 50 lignes, du plus récent au plus ancien
G_vanyline_workflows::get_run(#{ run_id: "…" })
// => #{ run_id, workflow, scope, sandbox, triggered_by, started_at, state, steps }
G_vanyline_workflows::cancel_run(#{ run_id: "…" })   // => #{ run_id, cancelled }
```

## Jamais de suppression

Aucune fonction ne supprime un workflow ni un run au-delà de l'annulation : la
suppression d'un workflow est un geste de l'utilisateur, pas un geste de l'agent.
Si l'utilisateur demande une suppression, explique-lui qu'il doit le faire lui-même.

## Les erreurs et ce que tu peux corriger

Chaque échec rend un code `VNL-APP-WFM-00N` dans le message :

- **`VNL-APP-WFM-001`** — argument manquant, inconnu ou mal typé. Le message
  NOMME le champ fautif, jamais sa valeur. Correction : retire le champ inconnu,
  complète les champs obligatoires, corrige le type (`id` est un entier,
  `steps` un tableau de steps).
- **`VNL-APP-WFM-002`** — projet, workflow, sandbox ou run introuvable OU d'un
  autre utilisateur, sans distinction. Correction : vérifie les listes
  (`list_workflows`, `list_runs`) ; si le nom n'y est pas, ne réessaie pas —
  c'est peut-être la ressource d'un autre utilisateur, ne le demande pas
  davantage.
- **`VNL-APP-WFM-003`** — définition refusée : `steps` invalide, portée inconnue,
  kind non autorisé pour la portée, nom déjà pris ; la cause d'origine suit le
  code. Correction : respecte les kinds par portée, choisis un autre nom.
- **`VNL-APP-WFM-004`** — lancement refusé : sandbox absente pour une portée
  sandbox, hors du projet, non démarrée, ou fournie pour une portée projet.
  Correction : passe `sandbox` pour une portée sandbox, démarrage de la sandbox
  (`Running`) d'abord, retire `sandbox` pour une portée projet.
- **`VNL-APP-WFM-005`** — moteur de workflows non configuré ou indisponible. Ce
  n'est pas ta faute et rien dans tes arguments ne le corrige : préviens
  l'utilisateur et propose de réessayer plus tard.

## Règles

- Une map par appel, sans champ hors du contrat : tout champ inconnu est refusé.
- Annonce ce que tu lances avant de le lancer ; les runs sont tracés comme agents.
- Pour connaître l'état avant d'agir, liste d'abord — les listes sont la source
  de vérité de ce qui existe déjà.