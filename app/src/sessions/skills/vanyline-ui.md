---
name: vanyline-ui
description: Ouvrir les écrans de l'application et présenter des tableaux de bord éphémères avec le toolset G_ui — destinations d'open, format de définition (grille de 12 colonnes), les cinq types de widget et leur config, exemple complet.
---

# Les écrans et les tableaux de bord

Le toolset `G_ui` expose deux actions d'interface — elles agissent sous
l'identité de l'utilisateur et touchent son écran. Hors d'une session
interactive (workflow, script de widget, sous-agent), elles rendent
`VNL-APP-UI-001`.

## `open` — changer d'écran

**`open` change IMMÉDIATEMENT l'écran de l'utilisateur : ne l'appeler que
s'il l'a demandé.** Argument `#{ to, project?, sandbox?, run?, dashboard? }` ;
`to` est l'une des destinations :

- `home` et `settings` — rien d'autre à porter ;
- `project` — exige `project` (le nom du projet) ;
- `sandbox` et `overview` — exigent `sandbox` (le nom K8s de la sandbox) ;
- `run` — exige `run` (l'identifiant du run) ;
- `dashboard` — exige `dashboard` (l'identifiant du tableau complémentaire).

Aucune URL ni chemin n'est accepté — rendu `#{ opened }`, et
`VNL-APP-UI-002` si le choix est invalide.

## `show_dashboard` — un tableau éphémère

Présente un tableau de bord éphémère (jamais stocké — il disparaît au
rechargement) qui remplace le tableau de l'écran ; le chat reste. Argument
`#{ title, layout?, widgets }` : chaque widget est une map
`#{ id, type, config, x, y, w, h }` positionnée dans la grille de 12 colonnes
(`layout` absent vaut la grille par défaut — 12 colonnes, seule valeur
légale ; `id` unique, `x + w` ≤ 12).

Les cinq types acceptés, et leur `config` :

- `bar` et `pie` : `#{ title?, data: [#{ label, value }] }` — `data` requis,
  chaque entrée réduite à `label` et `value` ;
- `markdown` : `#{ text }` — `text` requis ;
- `mermaid` : `#{ title?, source }` — `source` requis (le diagramme) ;
- `timeseries` : `#{ title?, unit?, series: [#{ name, points: [[t, v], …] }] }`
  — `name` et `points` requis, temps entiers strictement croissants, `v`
  nombre ou trou (`null`).

Le sixième type générique, `scripted`, est REFUSÉ dans un tableau éphémère :
un script agit sous tous les droits de son spectateur. Les types de domaine
(`projects`, `chat`, `runs`, …) n'existent que dans les tableaux ENREGISTRÉS
(toolset `G_resources`, skill `vanyline-config`).

## Exemple complet

```rhai
G_ui::show_dashboard(#{
    title: "Aperçu",
    widgets: [
        #{ id: "w-bar", type: "bar",
           config: #{ title: "Ventes", data: [#{ label: "janv.", value: 3 }] },
           x: 0, y: 0, w: 6, h: 8 },
        #{ id: "w-md", type: "markdown", config: #{ text: "# Salut" },
           x: 6, y: 0, w: 6, h: 8 }
    ]
})
// => #{ shown, widgets }
```

Pour VOIR un tableau éphémère sans rien enregistrer, c'est ici. Pour le
garder, il faut un tableau enregistré (`G_resources`, ressource `dashboards`)
— un geste explicite de l'utilisateur.