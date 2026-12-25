---
name: vanyline-workflows
description: Lire, créer, modifier, lancer, suivre et annuler les workflows d'un projet de l'utilisateur et leurs runs — avec les fonctions du toolset G_workflows, les portées project et sandbox, les kinds par portée, le format des steps, les variables des scripts rhai, la planification, les erreurs VNL-APP-WFM-001 à 005 et leurs corrections.
---

# Les workflows de l'utilisateur

Le toolset `G_workflows` expose huit fonctions — toutes prennent UNE map
d'arguments, agissent sous l'identité de l'utilisateur (les mêmes fonctions de
service que les routes REST). Un objet d'un autre utilisateur est introuvable,
sans distinction.

## Les portées et les kinds

Un workflow a UNE portée, fixée à la création :

- `project` — kinds `subagent` et `rhai` ;
- `sandbox` — kinds `subagent`, `rhai`, `shell` et `gate`.

`shell` et `gate` n'existent qu'en portée `sandbox` : un step de ces kinds dans
un workflow de portée `project` est refusé (`VNL-APP-WFM-003`). La portée d'un
workflow existant ne se change pas — crée un autre workflow.

## Le format des steps

`steps` est un tableau d'étapes ; chaque step est une map à quatre champs :
`id` (unique), `depends_on` (liste d'`id` préalables), `kind` et `config` :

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
- `gate` (sandbox seulement) : santé du code — `min_coverage`,
  `min_new_code_coverage` (exige `base`), `max_errors` (défaut 0, `null`
  désactive), `ignore_checks`, `fail_on_unchecked`, `enforce` (défaut vrai),
  `wait_timeout_secs` (défaut 900) ; vérifie la forme exacte avant de l'écrire.

## Les variables d'un script rhai

Le script d'un step `rhai` reçoit trois variables : `inputs` (les sorties des
steps amont déclarés dans `depends_on`), `config` (le `config` complet du step,
`script` compris) et `run` (l'identité du run). La clé `_run` de `config` est
posée par l'application dans chaque step — une `_run` fournie par la définition
est écrasée au lancement ; elle porte `run_id`, `user`, `owner`, `project`,
`sandbox`, `triggered_by`, `definition`, aucun secret.

Le kind `rhai` ajoute trois fonctions MCP bornées (200 appels par exécution,
60 s par appel), sous l'identité du déclencheur : `mcp_servers()` (les serveurs
joignables), `mcp_list_tools(server)` (les outils), `mcp_call_tool(server,
tool, arguments)` (un appel). Le script se réduit à une map Rhai — sa sortie,
lue par les steps aval dans `inputs` ; un échec de script est définitif.

## Lister et lire

```rhai
G_workflows::list_workflows(#{ project: "vynil" })
// => [{ id, name, scope, description, kinds, steps_count }]
G_workflows::get_workflow(#{ project: "vynil", id: 1 })
// => #{ id, name, scope, description, steps }
```

## Créer un workflow

```rhai
G_workflows::create_workflow(#{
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

Le même geste en portée `sandbox` — `shell` et `gate` n'existent qu'ici, et le
lancement exigera une sandbox `Running` :

```rhai
G_workflows::create_workflow(#{
    project: "vynil",
    name: "qualité",
    scope: "sandbox",
    description: "Santé du code puis build",
    steps: [
        #{ id: "sante", depends_on: [], kind: "gate",
           config: #{ min_coverage: 80, enforce: true } },
        #{ id: "build", depends_on: ["sante"], kind: "shell",
           config: #{ script: "cargo build" } }
    ]
})
// => #{ id, name, scope }
```

## Lancer un run — annonce d'abord, puis lancement

**Annonce à l'utilisateur ce que tu vas lancer (quel workflow, dans quel projet,
avec quelle sandbox) AVANT de le lancer**, puis lance :

```rhai
G_workflows::launch_workflow(#{ project: "vynil", id: 1 })
// => #{ run_id }
```

- une portée `sandbox` exige l'argument `sandbox` et la sandbox doit être
  `Running` — vérifie son état (`G_domain`) avant de lancer, sinon
  `VNL-APP-WFM-004` ;
- le run est tracé `triggered_by = "agent"`, visible dans l'historique des
  runs comme les lancements de l'utilisateur.

## Modifier un workflow

```rhai
G_workflows::update_workflow(#{
    project: "vynil", id: 1,
    steps: [ /* nouvelles steps */ ]
})
// => #{ id, name, scope }
```

Éditer un workflow N'AFFECTE PAS ses runs en cours : un run exécute la
définition matérialisée à son lancement ; la modification joue au lancement
suivant. La portée ne se change pas (la clé `scope` est refusée ici).

## Suivre et annuler les runs

```rhai
G_workflows::list_runs(#{ project: "vynil", limit: 20 })
// => [{ run_id, workflow, scope, sandbox, triggered_by, started_at, state }]
//    — au plus 50 lignes, du plus récent au plus ancien
G_workflows::get_run(#{ run_id: "…" })
// => #{ run_id, workflow, scope, sandbox, triggered_by, started_at, state, steps }
G_workflows::cancel_run(#{ run_id: "…" })   // => #{ run_id, cancelled }
```

## La planification

Un workflow de projet peut être planifié périodiquement — la planification vit
dans la ressource `workflow_triggers` (miryad-core), PAS dans `G_workflows` :
ses huit fonctions ne créent ni ne modifient aucun tirage.

- une ligne `workflow_triggers` est un intervalle (`interval_secs`, de 10 s à
  30 jours) ou un événement, plus le workflow visé et ses `vars` (le sandbox
  d'un workflow sandbox voyage dans `vars`) ;
- les tirages sont tracés `triggered_by = "schedule"` ;
- un run planifié tourne sous l'identité du PROPRIÉTAIRE du workflow.

La planification est GÉRÉE PAR L'UTILISATEUR, pas par l'agent : explique-lui le
mécanisme, ne promets jamais de création de tirage depuis `G_workflows`.

## Jamais de suppression

Aucune fonction ne supprime un workflow ni un run au-delà de l'annulation : la
suppression est un geste de l'utilisateur — explique-lui qu'il doit le faire
lui-même.

## Les erreurs et ce que tu peux corriger

Chaque échec rend un code `VNL-APP-WFM-00N` :

- **`VNL-APP-WFM-001`** — argument manquant, inconnu ou mal typé ; le message
  NOMME le champ fautif, jamais sa valeur. Corrige le type (`id` entier,
  `steps` tableau de steps).
- **`VNL-APP-WFM-002`** — ressource introuvable OU d'un autre utilisateur, sans
  distinction. Vérifie les listes ; si le nom n'y est pas, ne réessaie pas.
- **`VNL-APP-WFM-003`** — définition refusée : `steps` invalide, portée
  inconnue, kind non autorisé pour la portée, nom déjà pris. Respecte les
  kinds par portée, choisis un autre nom.
- **`VNL-APP-WFM-004`** — lancement refusé : sandbox absente, hors projet, non
  `Running`, ou fournie en portée projet. Démarrage d'abord, puis relance.
- **`VNL-APP-WFM-005`** — moteur de workflows indisponible : rien dans tes
  arguments ne le corrige ; préviens l'utilisateur.

## Règles

- Une map par appel, sans champ hors du contrat : tout champ inconnu est refusé.
- Annonce ce que tu lances avant de le lancer ; les runs sont tracés comme agents.
- Liste d'abord pour connaître l'état — les listes sont la source de vérité.