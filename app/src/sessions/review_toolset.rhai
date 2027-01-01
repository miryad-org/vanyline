// Toolset de relecture `G_review` (`./toolsets.sdd`, `G_review` 0.2.0) :
// LECTURE SEULE. Une fonction par fonction de lecture du module `sandbox`,
// mêmes noms et mêmes arités : chaque fonction prend une seule map, la transmet
// sans transformation à la fonction de même nom de la dépendance `sandbox`, et
// rend sa valeur telle quelle. Aucune écriture, aucune commande — ni
// `execute_command`, ni `write_file`, ni `edit_file`, ni `delete_file` : ce
// toolset ne peut rien exécuter, il sert à relire le travail. Les commentaires
// `///` portent ce que le LLM doit savoir : la ligne d'usage `Usage: ` en
// PREMIÈRE position (lymaille ne reconnaît le préfixe que sur la première ligne
// rendue), puis le champ requis et les champs optionnels — le schéma d'entrée
// du serveur MCP ne traverse plus l'enrobage.

import "sandbox" as sandbox;

/// Usage: code_health(#{detail: "summary"})
/// Lit l'état de santé du code du pod (toujours disponible, calculé en
/// arrière-plan — cet outil ne déclenche jamais de calcul). Optionnels :
/// `detail` (`"summary"` défaut, `"issues"`, `"coverage"`), `path` (filtre de
/// préfixe sur les chemins), `limit` (max de fichiers rendus en `issues`/
/// `coverage`, défaut et plafond 200).
fn code_health(args) {
    sandbox::code_health(args)
}

/// Usage: specdd(#{kinds: ["task_open"], limit: 20})
/// Lit les éléments ouverts SpecDD/DSD du worktree (tâches `[ ]`/`[!]`/`[?]`
/// des fichiers `.sdd`, Open Issues des documents `dsd/**/*.md`) — lecture
/// seule, cache par empreinte du worktree. Tous les champs sont optionnels :
/// `kinds` (`task_open`, `task_blocked`, `task_question`, `open_issue`),
/// `path` (filtre de préfixe), `query` (sous-chaîne insensible à la casse),
/// `limit` (max d'éléments rendus, défaut 50, plafond 200, coupe annoncée) ;
/// `governing: true` rend au lieu des éléments les specs gouvernant `path`
/// (de la racine au plus proche — `path` alors requis).
fn specdd(args) {
    sandbox::specdd(args)
}

/// Usage: read_file(#{path: "src/main.rs"})
/// Lit un fichier de la sandbox, rendu en lignes numérotées.
/// Champ requis : `path` (chemin du fichier). Optionnels : `offset`
/// (première ligne, 0_based, défaut 0), `limit` (nombre de lignes, défaut 200).
fn read_file(args) {
    sandbox::read_file(args)
}

/// Usage: list_directory(#{path: "src"})
/// Liste un répertoire de la sandbox sous forme d'arborescence compacte.
/// Champ requis : `path`. Optionnel : `depth` (niveaux descendus, défaut 1).
fn list_directory(args) {
    sandbox::list_directory(args)
}

/// Usage: find_files(#{pattern: "**/*.rs"})
/// Cherche des fichiers de la sandbox par motif glob. Champ requis : `pattern`
/// (ex. `**/*.rs`). Optionnel : `path` (répertoire racine, défaut le
/// répertoire courant).
fn find_files(args) {
    sandbox::find_files(args)
}

/// Usage: search(#{pattern: "fn \\w+"})
/// Cherche dans le contenu des fichiers de la sandbox par expression
/// régulière. Champ requis : `pattern`. Optionnels : `path` (répertoire
/// racine), `glob` (restreint aux fichiers y correspondant).
fn search(args) {
    sandbox::search(args)
}

/// Usage: lsp_diagnostics(#{path: "src/main.rs"})
/// Diagnostics (erreurs/avertissements) d'un fichier via le serveur LSP de la
/// sandbox. Champ requis : `path`. Cibles : `.rs`, `.ts`/`.tsx`/`.js`/`.vue`
/// (node), Dockerfile/Containerfile (docker) ; autre extension : erreur
/// VNL-SBX-LSP-006.
fn lsp_diagnostics(args) {
    sandbox::lsp_diagnostics(args)
}