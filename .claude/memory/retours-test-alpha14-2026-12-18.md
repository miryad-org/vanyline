# Retours du premier test réel (alpha.13/14, 2026-12-18)

Source : test du développeur sur `vanyline-test.media.rennes.home` (DevStation, ns `media-test`).

## Décisions
- **L'IDE web (explorateur/éditeur/terminal) est cassé et exigerait un redesign complet : mis de côté.** VS Code
  (image `toolchains/vscode`, code-server par sandbox) le remplace pour l'usage. Ne pas investir dans l'IDE web.
- Les nouveaux écrans (accueil, projet, vue de sandbox `/overview` avec santé du code) plaisent : « beaucoup changé,
  pas forcément en mal ».

## Backlog UI (à spécifier avant tout code : `frontend/src/frontend.sdd`, `shell.sdd`)
1. **Barre de navigation latérale** : n'a que Accueil (haut) et Paramètres (bas). Ajouter, sous Accueil, une entrée
   Projets/Sandboxes, ou à défaut une liste de favoris.
2. **Colonne de l'assistant (chat)** : largeur fixe ; la rendre redimensionnable et pouvoir la mettre en pleine largeur.
3. **Navigation du haut** (fil d'Ariane / en-tête) : prend beaucoup de place et redondante avec le reste ; à compacter.

## Santé du code d'une sandbox : « complètement KO » (cause trouvée, alpha.14)
- `rust-fmt`, `rust-clippy` en Échec : **l'image `toolchains/rust` n'avait ni `rustfmt` ni `clippy`** (composants rustup non
  installés, seuls les proxies existent). Corrigé dans `toolchains/rust/Dockerfile` + `test-toolchain-health.sh` +
  `toolchains/toolchains.sdd` ; **à rebuilder au prochain tag**.
- `ts-check:*` / `ts-coverage*` en Échec/Erreur : **le workspace n'a pas de `node_modules`** (rien n'installe les
  dépendances) ; la couverture TS demande aussi l'egress npm. **Décidé le 2026-12-18 (développeur)** : `vanyline-maint` lance `npm ci` au checkout
  (quand un `package-lock.json` existe, dans le cache du Project, egress npm pour ce Job) ET la santé affiche « dépendances
  absentes » (non mesurée, ni rouge ni vert) tant que `node_modules` manque. À spécifier (`dsd/sandbox/maintenance.md`,
  `sandbox/src/maint.sdd`, `health/src/checks.sdd`).
- `rust-coverage` en Échec : `cargo llvm-cov` est bien présent ; cause à vérifier après le rebuild de l'image.
- `docker-hadolint` : 15 avertissements réels (`Dockerfile` du dépôt). `specdd-lint` : propre.
- Les trois **lignes d'identité** (lien Owner, projets, sandbox `base`) ont été posées à la main en base : voir
  `release-alpha-13-2026-12-18.md` et `app/src/identity.sdd` (réconciliateur en cours d'implémentation).

## Ordre de livraison prévu
alpha.15 : réconciliateur d'identité (`app/src/identity.sdd`) · alpha.16 : agent d'accueil (module `domain`) + registre de
configuration · ensuite : `npm ci` au checkout + état « dépendances absentes » ; backlog UI ; rebuild de l'image rust (inclus
dès alpha.15).
