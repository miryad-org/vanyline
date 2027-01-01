// Toolset `G_domain` (`./toolsets.sdd`) : une fonction par fonction du
// module d'hôte `domain` (`./domain_module.sdd`), mêmes noms et mêmes arités,
// argument transmis sans transformation. Les deux listes (`list_projects`,
// `list_sandboxes` — seules fonctions dont aucune clé n'est obligatoire) sont
// publiées aux DEUX arités (0 et 1, 0.2.0 `Must` « Sans argument »). Les
// projets et les sandboxes sont les CR Kubernetes de l'utilisateur : les
// fonctions agissent sous son identité. La suppression d'une sandbox est
// exposée (`delete_sandbox`, refusée si du travail serait perdu) ; aucune
// suppression de projet n'est exposée — c'est un geste de l'utilisateur.

import "domain" as d;

/// Liste les projets de l'utilisateur SANS argument (0.2.0 `Must` « Sans
/// argument ») : vaut `list_projects(#{})` — les deux arités rendent le même
/// résultat.
fn list_projects() {
    d::list_projects()
}

/// Liste les projets de l'utilisateur : rend
/// `[{ name, repo_url, phase, last_fetch }]` — `phase` vaut `Cloned`
/// (`status.cloned`), `Cloning` (status présent, pas cloné) ou `Unknown`
/// (sans status) ; `last_fetch` est la date RFC 3339 du dernier fetch, ou
/// `()` ; un projet dont la condition `RepoUrlApplied` est `False` porte en
/// plus `repo_url_error`.
fn list_projects(args) {
    d::list_projects(args)
}

/// Crée un projet depuis `#{ name, repo_url, default_branch? }` et rend
/// `#{ name, repo_url }` ; l'Owner de l'utilisateur est créé au premier besoin.
/// `default_branch` est optionnel ; les noms suivent les règles Kubernetes.
fn create_project(args) {
    d::create_project(args)
}

/// Change l'URL du dépôt d'un projet depuis `#{ name, repo_url }` et rend
/// `#{ name, repo_url }` ; mêmes refus que la route REST : projet d'un autre
/// (`VNL-APP-DOM-002`), URL vide, blanche ou commençant par `-`
/// (`VNL-APP-DOM-003`).
fn update_project(args) {
    d::update_project(args)
}

/// Liste les sandboxes de l'utilisateur SANS argument (0.2.0 `Must` « Sans
/// argument ») : vaut `list_sandboxes(#{})`.
fn list_sandboxes() {
    d::list_sandboxes()
}

/// Liste les sandboxes de l'utilisateur : `#{ project: "nom" }` restreint à un
/// projet, `#{}` les liste toutes ; rend
/// `[{ name, project, branch, phase, vscode }]`.
fn list_sandboxes(args) {
    d::list_sandboxes(args)
}

/// Crée une sandbox depuis `#{ name, project, branch, vscode? }` et rend
/// `#{ name, project, branch, vscode }` — le projet doit exister (sinon
/// `VNL-APP-DOM-002`). `vscode` est optionnel (booléen, défaut `false`) :
/// l'option VS Code de la sandbox.
fn create_sandbox(args) {
    d::create_sandbox(args)
}

/// Suspend (`suspended: true`) ou reprend (`suspended: false`) la sandbox
/// `#{ name }` et rend `#{ name, suspended }`.
fn set_suspended(args) {
    d::set_suspended(args)
}

/// Supprime la sandbox `#{ name }` et rend `#{ name, deleted: true }` —
/// SEULEMENT s'il n'y a rien à perdre : avant toute suppression, l'état git
/// est vérifié (fichiers modifiés/indexés/non suivis/en conflit, commits non
/// poussés). Sinon `VNL-APP-DOM-005` dit ce qui serait perdu (ou pourquoi
/// l'état est invérifiable : sandbox suspendue ou pas prête, HEAD détaché,
/// relais en erreur) et RIEN n'est supprimé — ne commite et ne pousse jamais
/// de toi-même pour débloquer un refus.
fn delete_sandbox(args) {
    d::delete_sandbox(args)
}

/// Active (`enabled: true`) ou désactive (`enabled: false`) l'option VS Code
/// d'une sandbox existante — `#{ name, enabled }` (les deux champs obligatoires,
/// `enabled` est un booléen) — et rend `#{ name, vscode, restart_required }`.
/// Le Pod n'est PAS redémarré : `restart_required` vaut `true` quand la valeur
/// change et que la sandbox a un Pod (phase autre que `Suspended`) — l'option
/// ne s'applique qu'à la prochaine suspension suivie de reprise.
fn set_vscode(args) {
    d::set_vscode(args)
}