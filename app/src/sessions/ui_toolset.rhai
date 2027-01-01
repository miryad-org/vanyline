// Toolset `G_ui` (`./toolsets.sdd`) : les deux actions d'interface du module
// d'hôte `ui` (`./ui_module.sdd`), mêmes noms et mêmes arités, arguments transmis sans
// transformation. `open` change IMMÉDIATEMENT l'écran de l'utilisateur : ne l'appeler
// que s'il l'a demandé.

import "ui" as u;

/// Ouvre un écran de l'application — change IMMÉDIATEMENT l'écran de l'utilisateur :
/// ne l'appeler que s'il l'a demandé. Argument `#{ to, project?, sandbox?, run?,
/// dashboard? }` où `to` est l'une des destinations : `home` et `settings` (rien
/// d'autre à porter), `project` (exige `project`, le nom du projet), `sandbox` et
/// `overview` (exigent `sandbox`, le nom K8s de la sandbox), `run` (exige `run`,
/// l'identifiant du run), `dashboard` (exige `dashboard`, l'identifiant du tableau
/// complémentaire). Aucune URL ni chemin n'est accepté — rendu `#{ opened }`.
fn open(choix) {
    u::open(choix)
}

/// Présente un tableau de bord éphémère (jamais stocké) qui remplace le tableau de
/// l'écran — le chat reste. Argument `#{ title, layout?, widgets }` : chaque widget est
/// une map `#{ id, type, config, x, y, w, h }` positionnée dans la grille de 12 colonnes
/// (`layout` absent vaut la grille par défaut de la crate). Les cinq types acceptés :
/// `bar`, `markdown`, `mermaid`, `pie`, `timeseries` — aucun widget scripté ni de
/// domaine. Rendu `#{ shown, widgets }`.
///
/// Un graphique qui doit se recalculer n'est pas éphémère : c'est un widget `scripted`
/// d'un tableau enregistré, écrit par l'agent de configuration (Réglages). Dis-le à
/// l'utilisateur et propose le script — ne réponds pas que tu ne sais pas faire.
///
/// `config` est une map Rhai, jamais une chaîne ; clés principales :
/// `bar` et `pie` : `#{ title?, data: [#{ label, value }] }` ;
/// `markdown` : `#{ text }` ;
/// `mermaid` : `#{ title?, source }` ;
/// `timeseries` : `#{ title?, unit?, series: [#{ name, points: [[t, v]] }] }`.
/// Exemple complet : skill `ui`.
fn show_dashboard(tableau) {
    u::show_dashboard(tableau)
}

/// Rend les deux écrans d'un tableau pour un projet de l'appelant, désigné par son NOM :
/// `#{ project: "project/<id>", sandbox: "sandbox/<id>" }`, les valeurs du champ `screen`
/// d'un tableau. À appeler AVANT d'écrire un tableau de projet ou de sandbox, au lieu de
/// demander l'identifiant au projet. Lecture seule : aucun effet à l'écran. Projet
/// inconnu ou d'autrui : une erreur, sans distinction. Argument `#{ project }`.
fn dashboard_screens(choix) {
    u::dashboard_screens(choix)
}