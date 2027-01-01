// Toolset `G_todo` (`./toolsets.sdd`, `G_todo` 0.2.0) : une fonction par fonction
// du module natif `todo` de miryad-core, mêmes noms et mêmes arités, arguments
// transmis sans transformation. miryad-core ne monte ce module que sous pilote de
// délégation (les écrans productifs — jamais une session de configuration ni un
// sous-agent) : ce toolset le déclare en dépendance, et le pad n'y accède que par
// lui. Les commentaires `///` portent ce que le LLM doit savoir : la ligne d'usage
// `Usage: ` en PREMIÈRE position (lymaille ne reconnaît le préfixe que sur la
// première ligne rendue), puis la règle de la liste et les états.

import "todo" as t;

/// Usage: add("texte de la tâche")
/// Ajoute une tâche à la liste de la session et rend son identifiant numérique.
/// Le texte ne doit pas être vide. Pour un travail de plus de deux étapes,
/// écrire la liste d'abord — skill `todo`.
fn add(texte) {
    t::add(texte)
}

/// Usage: set_status(1, "in_progress")
/// Passe la tâche `id` à l'état `etat` : `pending`, `in_progress` ou `done`.
/// Passer une tâche `in_progress` avant de la faire, `done` après. Un état
/// inconnu ou un identifiant inconnu est refusé.
fn set_status(id, etat) {
    t::set_status(id, etat)
}

/// Usage: list()
/// Rend la table des tâches de la session : chaque entrée porte `id`, `text`
/// et `status` (`pending`, `in_progress` ou `done`).
fn list() {
    t::list()
}

/// Usage: get(1)
/// Rend la map `#{id, text, status}` de la tâche `id`. Un identifiant
/// inconnu est refusé.
fn get(id) {
    t::get(id)
}