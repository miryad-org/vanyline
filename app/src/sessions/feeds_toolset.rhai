// Toolset `G_feeds` (`./toolsets.sdd`) : une fonction par fonction du
// module d'hôte `project_feeds` (`./feeds_module.sdd`), mêmes noms et mêmes
// arités, argument transmis sans transformation. Les sources sont celles des
// projets de l'utilisateur : les fonctions agissent sous son identité. Aucune
// lecture globale des abonnements n'est exposée et le contenu tiers n'est jamais
// rendu au modèle — ni résumé, ni corps, seulement titre, lien, date et libellé
// de source (skill `vanyline-feeds`).

import "project_feeds" as f;

/// Liste les sources du projet `#{ project: "nom" }` et rend
/// `[{ id, url, label, kind }]` — `kind` vaut `issues`, `releases` ou `autre`.
fn list_sources(args) {
    f::list_sources(args)
}

/// Ajoute la source `#{ project, url, label, kind }` et rend
/// `#{ id, url, label, kind }`. La validation (URL, libellé, kind) précède
/// toute écriture (`VNL-APP-FDS-010`) ; une source déjà déclarée pour ce
/// projet est refusée (`VNL-APP-FDS-013`).
fn add_source(args) {
    f::add_source(args)
}

/// Retire la source `#{ project, id }` (`id` entier de la déclaration) et rend
/// `#{ id }`. La source cesse d'être listée ; les entrées déjà lues restent.
fn remove_source(args) {
    f::remove_source(args)
}

/// Liste les entrées des sources du projet `#{ project, unread?, limit? }` —
/// `unread: true` restreint aux entrées non lues, `limit` vaut 30 par défaut
/// et 50 au plafond (au-delà, la lecture est plafonnée, ce n'est pas une
/// erreur) — et rend `[{ id, source_label, title, link, published_at, read }]`.
/// Aucun résumé ni corps : le contenu tiers n'est pas rendu au modèle.
fn list_entries(args) {
    f::list_entries(args)
}

/// Recherche dans les entrées des flux auxquels l'utilisateur est abonné avec
/// `#{ query, limit? }` — `limit` vaut 10 par défaut et 50 au plafond — et rend
/// `#{ degraded, entries }` : chaque entrée a la même forme que dans
/// `list_entries` (`#{ id, source_label, title, link, published_at, read }`),
/// jamais de résumé ni de corps. `degraded` est vrai quand la recherche a replié
/// sur les mots-clés faute de modèle d'embedding. Sans service d'embedding
/// (pas de `pgvector`), la recherche est signalée indisponible.
fn search(args) {
    f::search(args)
}