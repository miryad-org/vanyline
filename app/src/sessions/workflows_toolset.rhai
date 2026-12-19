// Toolset `G_vanyline_workflows` (`./toolsets.sdd`) : une fonction par fonction du
// module d'hôte `workflows` (`./workflows_module.sdd`), mêmes noms et mêmes arités,
// argument transmis sans transformation. Les workflows sont ceux des projets de
// l'utilisateur : les fonctions agissent sous son identité. Aucune suppression
// n'est exposée — c'est un geste de l'utilisateur — et la portée d'un workflow
// existant ne se change pas.

import "workflows" as w;

/// Liste les workflows du projet `#{ project: "nom" }` et rend
/// `[{ id, name, scope, description, kinds, steps_count }]`.
fn list_workflows(args) {
    w::list_workflows(args)
}

/// Lit le workflow `#{ project, id }` (`id` entier) et rend
/// `#{ id, name, scope, description, steps }`.
fn get_workflow(args) {
    w::get_workflow(args)
}

/// Crée un workflow depuis `#{ project, name, scope, steps, description? }` et rend
/// `#{ id, name, scope }`. La portée (`project` ou `sandbox`) est fixée ici et ne
/// se change plus ; un kind non autorisé pour la portée (ex. `shell` en portée
/// `project`) est refusé (`VNL-APP-WFM-003`).
fn create_workflow(args) {
    w::create_workflow(args)
}

/// Modifie le workflow `#{ project, id, steps?, description? }` — les `steps` et la
/// description seulement — et rend `#{ id, name, scope }`. La portée ne se change
/// pas ; éditer un workflow n'affecte pas ses runs en cours.
fn update_workflow(args) {
    w::update_workflow(args)
}

/// Lance un run du workflow `#{ project, id, sandbox? }` et rend `#{ run_id }` ; le
/// run est tracé `triggered_by = "agent"`. Une portée `sandbox` exige `sandbox` et
/// la sandbox doit être `Running` (`VNL-APP-WFM-004`). Annonce à l'utilisateur ce
/// que tu lances AVANT de le lancer.
fn launch_workflow(args) {
    w::launch_workflow(args)
}

/// Liste les runs — `#{ project?, sandbox?, limit? }`, au plus 50 lignes, du plus
/// récent au plus ancien — et rend `[{ run_id, workflow, scope, sandbox,
/// triggered_by, started_at, state }]`.
fn list_runs(args) {
    w::list_runs(args)
}

/// Lit le run `#{ run_id }` et rend `#{ run_id, workflow, scope, sandbox,
/// triggered_by, started_at, state, steps }`.
fn get_run(args) {
    w::get_run(args)
}

/// Annule le run `#{ run_id }` et rend `#{ run_id, cancelled }`.
fn cancel_run(args) {
    w::cancel_run(args)
}