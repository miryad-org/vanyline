// Toolset `G_vanyline_artifacts` (`./toolsets.sdd`) : une fonction par fonction du
// module d'hôte `artifacts` (`./artifacts_module.sdd`), mêmes noms et mêmes arités,
// argument transmis sans transformation. Un artefact est une page HTML AUTONOME :
// styles et scripts en ligne, images en `data:`, aucun accès réseau — l'application
// stocke le HTML et ne l'interprète jamais.

import "artifacts" as a;

/// Liste les artefacts du projet `#{ project }` : `#{ id, group, title, updated_at }`.
fn list(artefacts) {
    a::list(artefacts)
}

/// Relit l'artefact `#{ id }` : `#{ id, project, group, title, html }` — la page HTML
/// AUTONOME (styles et scripts en ligne, images en `data:`, aucun accès réseau).
fn read(artefact) {
    a::read(artefact)
}

/// Crée un artefact depuis `#{ project, group, title, html }` ; rend `#{ id }`. Le HTML
/// est une page AUTONOME : styles et scripts en ligne, images en `data:`, aucun accès
/// réseau — jamais interprété par l'application.
fn create(artefact) {
    a::create(artefact)
}

/// Met à jour l'artefact `#{ id }` depuis `#{ id, title?, group?, html? }` ; rend `#{ id }`.
fn update(artefact) {
    a::update(artefact)
}