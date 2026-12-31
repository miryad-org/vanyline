// Toolset `G_agent_choices` (`./toolsets.sdd`) : une fonction par fonction du
// module d'hôte `agent_choices` (`./choices_module.sdd`), mêmes noms et mêmes
// arités, argument transmis sans transformation. Ces fonctions écrivent par les
// MÊMES fonctions que `PUT /agent-choices` : aucun second contrôle, aucun accès
// direct à la table. Aucun argument ne nomme un utilisateur : le sujet est
// toujours celui de l'appel.

import "agent_choices" as c;

/// Liste les choix d'agents de l'appelant : rend
/// `#{ defaults: #{ config, home, project, sandbox }, projects: #{ <p>: #{ project, sandbox } } }`
/// — valeurs nom d'agent ou `()`. L'emplacement `config` se LIT ici ; il ne se
/// règle que depuis l'écran de configuration.
fn list_agent_choices(args) {
    c::list_agent_choices(args)
}

/// Règle ou retire le choix d'agent de l'appelant depuis
/// `#{ slot, agent, project? }` et rend `#{ slot, project, agent }` (`project`
/// vaut `()` sans projet, `agent` vaut `()` après un retrait). `slot` vaut
/// `home`, `project` ou `sandbox` — l'emplacement `config` se règle seulement à
/// l'écran (`VNL-APP-AGM-001`). La clé `agent` est OBLIGATOIRE : son absence
/// n'est jamais un retrait ; `agent: ()` retire le choix, un texte le pose.
/// `project` n'est permis que pour les emplacements `project` et `sandbox`, et
/// le projet doit être celui de l'appelant.
fn set_agent_choice(args) {
    c::set_agent_choice(args)
}