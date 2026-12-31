---
name: sandbox
description: Agir sur la sandbox de l'utilisateur — lire, créer, modifier et retrouver les fichiers, exécuter des commandes, naviguer les symboles via le LSP, lire la santé du code et les éléments ouverts SpecDD — avec les fonctions du toolset sandbox, les erreurs VNL-TLS/VNL-SBX et leurs remèdes.
---

# La sandbox : fichiers, commandes, symboles, santé

La sandbox est l'environnement de travail de l'utilisateur : son workspace de
projet, ses toolchains, ses serveurs LSP. Le toolset expose dix-neuf
fonctions — **chacune prend UNE map d'arguments** — et **la sandbox valide** :
un champ inconnu ou mal typé est refusé, ne devine jamais un champ, emploie
exactement ceux nommés ci-dessous.

Les chemins sont **relatifs à la racine du workspace** : `src/main.rs`, jamais
un chemin absolu ni `..`. Dans les exemples, `sandbox::` est le préfixe du
toolset de la sandbox.

## Se repérer : `list_directory`, `find_files`, `search`

Avant d'agir, localise. `list_directory` rend une arborescence compacte,
`find_files` cherche des fichiers par motif glob, `search` cherche dans le
contenu par expression régulière.

```rhai
sandbox::list_directory(#{ path: "src" })                  // profondeur 1 par défaut
sandbox::list_directory(#{ path: ".", depth: 2 })
sandbox::find_files(#{ pattern: "**/*.rs" })               // glob
sandbox::search(#{ pattern: "fn parse_", glob: "*.rs" })   // regexp, contenu
```

## Lire et créer : `read_file`, `write_file`

`read_file` rend les lignes numérotées — sers-t'en AVANT toute édition, et
pour vérifier une édition. `write_file` crée ou remplace complètement un
fichier ; les répertoires parents sont créés.

```rhai
sandbox::read_file(#{ path: "src/main.rs" })                        // 200 lignes par défaut
sandbox::read_file(#{ path: "src/main.rs", offset: 200, limit: 100 })
sandbox::write_file(#{ path: "src/lib.rs", content: "fn main() {}\n" })
```

## Modifier : `edit_file`, `edit_and_check` — jamais réécrire un fichier entier

Pour modifier un fichier existant, remplace un texte EXACT — ne réécris jamais
le fichier entier avec `write_file` (tu perdrais tout ce que tu n'as pas relu).
**Relis d'abord** (`read_file`), puis copie le texte exact à remplacer.

- `edit_file` applique le remplacement ; si `old_string` est absent ou présent
  plusieurs fois, l'échec est net — `replace_all: true` remplace toutes les
  occurrences.
- `edit_and_check` applique la même édition (mode `edit` ou `write`) et rend la
  DIFF des diagnostics LSP qu'elle cause : préfère-le après chaque édition pour
  savoir tout de suite si tu as cassé quelque chose.

```rhai
sandbox::edit_file(#{ path: "src/main.rs", old_string: "println!(\"hello\");", new_string: "println!(\"hello world\");" })
sandbox::edit_file(#{ path: "src/main.rs", old_string: "foo", new_string: "bar", replace_all: true })
sandbox::edit_and_check(#{ path: "src/main.rs", mode: "edit", old_string: "foo", new_string: "bar" })
sandbox::edit_and_check(#{ path: "src/lib.rs", mode: "write", content: "fn main() {}\n" })
```

## Supprimer : `delete_file`

```rhai
sandbox::delete_file(#{ path: "src/old.rs" })   // fichier ou répertoire vide
```

Ne supprime rien que l'utilisateur n'ait demandé.

## Voir une image : `view_image`

Montre une image du workspace au modèle — capture d'écran, rendu, icône.
PNG, JPEG et WebP seuls (reconnus à leur contenu, pas à l'extension),
4 Mio au plus.

```rhai
sandbox::view_image(#{ path: "shots/app.png" })
```

## Exécuter : `execute_command`

Des commandes COURTES et JAMAIS interactives ; la sortie est bornée (timeout
30 s par défaut, `timeout_secs: 0` pour le retirer). Les toolchains sont sur
le `PATH` : `cargo`, `node`, `python` sont utilisables directement.

```rhai
sandbox::execute_command(#{ command: "cargo test" })
sandbox::execute_command(#{ command: "cargo fmt --check", cwd: "backend" })
```

Jamais de commande interactive (éditeur, prompt, watch sans sortie) : elle
tiendrait jusqu'au timeout.

## Symboles et LSP : `lsp_diagnostics`, `lsp_definition`, `lsp_references`, `lsp_rename`, `lsp_document_symbols`, `lsp_workspace_symbols`, `inspect_symbol`

Le LSP répond sur `.rs` (rust) et `.ts`/`.tsx`/`.js`/`.vue` (node), ainsi que
Dockerfile/Containerfile ; une autre extension rend `VNL-SBX-LSP-006` —
replie-toi sur `search` et `read_file`. Les positions sont 1_based, comme
`read_file`.

```rhai
sandbox::lsp_diagnostics(#{ path: "src/main.rs" })         // erreurs/avertissements
sandbox::lsp_document_symbols(#{ path: "src/main.rs" })    // plan du fichier
sandbox::lsp_workspace_symbols(#{ query: "parse" })        // tout l'espace de travail
sandbox::inspect_symbol(#{ path: "src/main.rs", line: 3, symbol: "main" })
```

`inspect_symbol` rend en un appel ce que `lsp_definition` et
`lsp_references` rendraient enchaînés — préfère-le pour une première lecture
d'un symbole. `lsp_definition` va à la définition, `lsp_references` liste les
références groupées par fichier, `lsp_rename` renomme (avec `preview: true`,
il calcule les sites sans rien modifier). Le champ optionnel `symbol` (nom du
symbole sur la ligne) est recommandé ; `character` ne sert que sans `symbol`.

## Santé du code : `code_health`

Lit l'état calculé en arrière-plan — il ne déclenche JAMAIS de calcul.

```rhai
sandbox::code_health(#{})                                      // résumé
sandbox::code_health(#{ detail: "issues", path: "src/", limit: 50 })
sandbox::code_health(#{ detail: "coverage" })
```

## Éléments ouverts SpecDD/DSD : `specdd`

Lit les éléments ouverts du worktree — tâches `[ ]`/`[!]`/`[?]` des `.sdd`,
Open Issues de `dsd/**/*.md` — lecture seule, cache par empreinte du worktree.
Champs optionnels : `kinds`, `path` (préfixe), `query`, `limit` (défaut 50,
plafond 200, coupe annoncée) ; `governing: true` rend les specs gouvernant
`path` (alors requis) au lieu des éléments.

```rhai
sandbox::specdd(#{})
sandbox::specdd(#{ kinds: ["task_open"], path: "app/", limit: 20 })
sandbox::specdd(#{ governing: true, path: "app/src/main.rs" })
```

## Erreurs courantes et remèdes

- **`VNL-TLS-001` fichier introuvable** — vérifie le chemin avec `find_files`
  ou `list_directory` ; le message documente le contenu du répertoire.
- **`VNL-TLS-002`/`VNL-TLS-003` répertoire au lieu d'un fichier et inversement**
  — le message nomme l'outil qu'il faut (`list_directory` ou `read_file`).
- **`VNL-TLS-006` `old_string` absent** — le texte a changé : relis le fichier
  et copie le texte exact (espaces et indentations comprises).
- **`VNL-TLS-007` `old_string` ambigu** — `replace_all: true`, ou un
  `old_string` plus long et plus spécifique.
- **`VNL-TLS-008` timeout de commande** — raccourcis la commande ou pose
  `timeout_secs`.
- **`VNL-SBX-001` chemin hors de la sandbox** — chemin relatif à la racine du
  workspace, sans `..` ni chemin absolu.
- **`VNL-SBX-LSP-006` extension sans LSP configuré** — utilise `search` et
  `read_file` à la place.
- **`VNL-SBX-LSP-007` ligne hors du fichier** — le fichier a changé : relis-le.
- **`VNL-SBX-LSP-010` symbole introuvable sur la ligne** — `symbol` est le nom
  EXACT du symbole sur cette ligne ; sinon omets-le et pose `character`.
- **`VNL-SBX-LSP-011`** — édition appliquée, analyse LSP en attente : ce n'est
  PAS une erreur, revérifie les diagnostics un instant plus tard.

## Règles

- Une map par appel, exactement les champs ci-dessus : la sandbox valide et
  refuse tout champ hors contrat.
- Chemins RELATIFS à la racine du workspace.
- Lire avant d'éditer ; modifier par `edit_file` ou `edit_and_check` plutôt que
  de réécrire un fichier entier.
- Après chaque édition, vérifier : `edit_and_check`, `lsp_diagnostics` ou
  `execute_command`.