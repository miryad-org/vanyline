// Toolset `G_artifacts` (`./toolsets.sdd`) : une fonction par fonction du
// module d'hôte `artifacts` (`./artifacts_module.sdd`), mêmes noms et mêmes arités,
// argument transmis sans transformation. Un artefact est une page HTML AUTONOME ou
// un dessin SVG : styles et scripts en ligne, images en `data:`, aucun accès
// réseau — l'application stocke le contenu et ne l'interprète jamais.

import "artifacts" as a;

/// Liste les artefacts du projet `#{ project }` :
/// `#{ id, group, title, format, updated_at }` — `format` vaut `html` (page
/// autonome) ou `svg` (dessin).
fn list(artefacts) {
    a::list(artefacts)
}

/// Relit l'artefact `#{ id }` : `#{ id, project, group, title, format, html }` —
/// la page AUTONOME ou le dessin (styles et scripts en ligne, images en `data:`,
/// aucun accès réseau).
fn read(artefact) {
    a::read(artefact)
}

/// Crée un artefact depuis `#{ project, group, title, html, format? }` ; rend
/// `#{ id }`. `format` vaut `html` (défaut — page AUTONOME : styles et scripts en
/// ligne, images en `data:`, aucun accès réseau) ou `svg` (dessin — le contenu
/// doit commencer par `<svg`). Le contenu n'est jamais interprété par l'application.
fn create(artefact) {
    a::create(artefact)
}

/// Met à jour l'artefact `#{ id }` depuis `#{ id, title?, group?, html?, format? }` ;
/// rend `#{ id }`. La paire format/contenu est revalidée comme à la création
/// (`format` vaut `html` ou `svg`).
fn update(artefact) {
    a::update(artefact)
}