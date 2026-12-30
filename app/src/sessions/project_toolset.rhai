// Toolset `G_project_sandboxes` (`./toolsets.sdd`) : une fonction par fonction
// du module d'hôte `project_sandboxes` (`./project_module.sdd`), mêmes noms et
// mêmes arités, argument transmis sans transformation. Le projet n'est JAMAIS
// un argument : il est lu, à chaque appel, dans la session de l'appel — un
// champ `project` est un argument inconnu (`VNL-APP-DOM-001`). Ces fonctions
// agissent par les mêmes règles que celles de `G_domain` sur les sandboxes du
// projet : aucune seconde logique d'autorisation, de nommage ni de suppression.

import "project_sandboxes" as p;

/// Liste les sandboxes DU PROJET de la conversation : rend
/// `[{ name, project, branch, phase, vscode }]` — les sandboxes du projet,
/// seulement (celles d'un autre projet ou d'un autre Owner sont introuvables).
fn list_sandboxes(args) {
    p::list_sandboxes(args)
}

/// Crée une sandbox DU PROJET de la conversation depuis
/// `#{ name, branch, vscode? }` et rend `#{ name, project, branch, vscode }`.
/// Le projet vient de la session — aucun champ `project` dans les arguments
/// (sinon `VNL-APP-DOM-001`). `vscode` est optionnel (booléen, défaut `false`) :
/// l'option VS Code de la sandbox.
fn create_sandbox(args) {
    p::create_sandbox(args)
}

/// Suspend (`suspended: true`) ou reprend (`suspended: false`) la sandbox
/// `#{ name }` du projet et rend `#{ name, suspended }`. Une sandbox d'un autre
/// projet ou d'un autre Owner est introuvable (`VNL-APP-DOM-002`), comme une
/// sandbox absente.
fn set_suspended(args) {
    p::set_suspended(args)
}

/// Supprime la sandbox `#{ name }` du projet et rend `#{ name, deleted: true }`
/// — SEULEMENT s'il n'y a rien à perdre : avant toute suppression, l'état git
/// est vérifié (fichiers modifiés/indexés/non suivis/en conflit, commits non
/// poussés). Sinon `VNL-APP-DOM-005` dit ce qui serait perdu (ou pourquoi
/// l'état est invérifiable : sandbox suspendue ou pas prête, HEAD détaché,
/// relais en erreur) et RIEN n'est supprimé — ne commite et ne pousse jamais
/// de toi-même pour débloquer un refus.
fn delete_sandbox(args) {
    p::delete_sandbox(args)
}