// Toolset `G_vanyline_domain` (`./toolsets.sdd`) : une fonction par fonction du
// module d'hôte `domain` (`./domain_module.sdd`), mêmes noms et mêmes arités,
// argument transmis sans transformation. Les projets et les sandboxes sont les
// CR Kubernetes de l'utilisateur : les fonctions agissent sous son identité.
// Aucune suppression n'est exposée — c'est un geste de l'utilisateur.

import "domain" as d;

/// Liste les projets de l'utilisateur : rend `[{ name, repo_url, phase }]` — la
/// `phase` vaut `Unknown` (le status d'un Project ne porte pas de phase).
fn list_projects(args) {
    d::list_projects(args)
}

/// Crée un projet depuis `#{ name, repo_url, default_branch? }` et rend
/// `#{ name, repo_url }` ; l'Owner de l'utilisateur est créé au premier besoin.
/// `default_branch` est optionnel ; les noms suivent les règles Kubernetes.
fn create_project(args) {
    d::create_project(args)
}

/// Liste les sandboxes de l'utilisateur : `#{ project: "nom" }` restreint à un
/// projet, `#{}` les liste toutes ; rend `[{ name, project, branch, phase }]`.
fn list_sandboxes(args) {
    d::list_sandboxes(args)
}

/// Crée une sandbox depuis `#{ name, project, branch }` et rend
/// `#{ name, project, branch }` — le projet doit exister (sinon
/// `VNL-APP-DOM-002`).
fn create_sandbox(args) {
    d::create_sandbox(args)
}

/// Suspend (`suspended: true`) ou reprend (`suspended: false`) la sandbox
/// `#{ name }` et rend `#{ name, suspended }`.
fn set_suspended(args) {
    d::set_suspended(args)
}