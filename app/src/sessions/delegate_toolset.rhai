// Toolset `G_delegate` (`./toolsets.sdd`, `G_delegate` 0.2.0,
// `dsd/app/sessions.md#DEC-21`) : une fonction par fonction du module `delegate`
// de miryad-core, mêmes noms et mêmes arités, arguments transmis sans
// transformation. DEC-32 : le module brut n'est jamais présenté au pad — ce
// toolset le déclare en dépendance, et le pad n'y accède que par lui. Seul le
// contenu commité sur la branche est visible d'une sandbox à l'autre (`FR-24`).

import "delegate" as d;

/// Liste les sous-agents delegables du projet et rend leurs noms.
fn agents() {
    d::agents()
}

/// Lance un run du sous-agent `nom` sur la tâche `texte` et rend l'identifiant
/// du run. Sans cible, le sous-agent partage le contexte de la conversation :
/// dans une conversation de sandbox il agit sur cette sandbox, dans une
/// conversation de projet il n'a pas de sandbox. La version à trois arguments
/// désigne une sandbox du projet par son nom (`FR-23`).
fn start(nom, texte) {
    d::start(nom, texte)
}

/// Lance un run du sous-agent `nom` sur la tâche `texte`, sur la sandbox
/// désignée `cible` du projet (`FR-23`) : `cible` est un nom de sandbox du
/// projet. Une cible que l'hôte n'autorise pas est refusée avant qu'aucun run
/// ne soit enregistré.
fn start(nom, texte, cible) {
    d::start(nom, texte, cible)
}

/// Rend l'état du run `id` : `running`, ou la table de son dénouement une fois
/// conclu (`state`, `result`, `errors`, `reason`).
fn status(id) {
    d::status(id)
}

/// Attend la fin du run `id` et rend la table de son dénouement (`state`,
/// `result`, `errors`, `reason`).
fn wait(id) {
    d::wait(id)
}

/// Annule le run `id` et, par ses enfants, les sous-agents qu'il mène.
fn cancel(id) {
    d::cancel(id)
}

/// Rend la capacité de délégation restante, relue à chaque appel.
fn capacity() {
    d::capacity()
}