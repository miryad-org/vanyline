# Pièges techniques

## Tests verts qui ne prouvent rien

- Un faux serveur qui renvoie ce qu'on lui envoie laisse passer un message non conforme au protocole : vérifier contre
  un vrai serveur au moins une fois.
- Des migrations testées sur une base factice ne disent rien de PostgreSQL.
- Après une montée amont, régénérer les types TypeScript (`ts-rs`) : l'oubli ne casse qu'en CI.

## Build et environnement de développement

- `cargo check` et `cargo test` ne lancent pas clippy ; la CI peut avoir une toolchain plus récente que le pod.
- Le test `timeout_tue_le_groupe` échoue dans le pod de développement (pas de binaire `kill`).
- Mémoire et disque sont comptés : voir les réglages cargo dans les consignes globales, et `cargo clean` en fin de
  session.

## Toolchains de sandbox

- Un volume image est en lecture seule : rien ne s'y installe à l'exécution (`rustup component add` compris). Tout outil
  se cuit dans l'image, et les états mutables vont ailleurs.

## Déploiement

- Un nouveau paquet d'images sur ghcr est privé par défaut.
- Une mise à jour ne redémarre pas les sandboxes : elles gardent l'ancienne image jusqu'à suspension puis reprise.
- Un changement de schéma de ressource demande de régénérer et d'appliquer les CRD (`generate-crds.sh`).
- La procédure complète est dans `docs/release-runbook.md`.
