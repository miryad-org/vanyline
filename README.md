# vanyline

Un environnement de développement dans Kubernetes, avec des assistants qui travaillent au même endroit que toi, sur les
mêmes fichiers et avec tes droits.

> En développement actif, en version 0.x : utilisable, mais les interfaces bougent encore. Depuis la 0.1.0, une mise à
> jour préserve les données et la configuration existantes.

## Ce qu'on y fait

- **Coder dans le navigateur** : explorateur, éditeur, terminal, Git, diagnostics des serveurs de langage, sur un espace
  de travail isolé dans un pod. Les toolchains (Rust, Node, Python, Docker) sont des images OCI montées dans le pod.
- **Travailler avec des assistants** : un chat par écran (accueil, projet, sandbox, réglages), des agents, outils et
  serveurs MCP configurables, des sous-agents, une mémoire par utilisateur et par projet.
- **Voir la santé du code** : format, lints, tests et couverture recalculés en arrière-plan dans la sandbox, les mêmes
  pour toi et pour les assistants.
- **Automatiser** : workflows (agent, script, commande, porte de qualité) exécutés par [Restate](https://restate.dev),
  déclenchés à la main ou planifiés.
- **Suivre ses projets** : tableaux de bord personnalisables, groupes de projets, notifications, flux de nouveautés.

Les assistants agissent avec l'identité de l'utilisateur. Une session de travail ne modifie pas la configuration : c'est
le rôle de l'assistant des réglages.

## Composants

| Composant | Rôle |
|-----------|------|
| `frontend` | Application web (Vue) : IDE, tableaux de bord, chat, réglages |
| `app` | Backend : authentification OIDC, configuration, sessions des assistants, workflows |
| `sandbox` | Serveur dans le pod de travail : fichiers, terminal, Git, LSP, santé du code, MCP |
| `controller` | Opérateur Kubernetes des ressources `Application`, `Owner`, `Project`, `Sandbox` |
| `cli` | Client en terminal (TUI, exécution non interactive, gestion des ressources) |

Détail : [docs/architecture.md](docs/architecture.md).

## Installer

Prérequis : Kubernetes 1.31 ou plus avec le montage d'images en volume (activé par défaut depuis la 1.36), un fournisseur OIDC, une base PostgreSQL, un Ingress
avec certificats (cert-manager), et un fournisseur de modèles compatible avec l'API OpenAI.

1. Le controller et les CRD :

   ```bash
   kubectl apply -f deploy/controller/crds.yaml
   kubectl apply -f deploy/controller/controller.yaml
   ```

2. Les Secrets OIDC et base de données, puis une ressource `Application`, à partir de
   [deploy/web/application-example.yaml](deploy/web/application-example.yaml). Le controller en déduit le déploiement de
   l'app, son Ingress et, si demandé, Restate.
3. La recherche sémantique est facultative et demande l'extension `pgvector` :
   [deploy/web/pgvector-example.yaml](deploy/web/pgvector-example.yaml).

Les images sont publiées sur `ghcr.io/miryad-org/vanyline-{app,sandbox,controller}`. Le controller utilise sa propre
version pour l'app et les sandboxes, sauf réglage contraire (`APP_IMAGE_TAG`, `SANDBOX_IMAGE_TAG`). Après une mise à
jour, une sandbox déjà démarrée garde son image jusqu'à sa suspension puis reprise.

## Développer

Un workspace Cargo et un workspace npm à la racine.

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check

npm ci && npm run test --workspace=frontend
```

Le projet suit SpecDD : chaque comportement est décrit dans une spec `.sdd` avant d'être testé puis codé, et les
décisions de conception vivent dans [dsd/](dsd/). Les règles de travail sont dans [AGENTS.md](AGENTS.md).

## Sécurité

- Une sandbox n'accepte que le jeton du compte de service de son propriétaire ; ce compte n'a aucun droit dans le cluster.
- Un assistant a dans la sandbox les accès de ton terminal, clé SSH comprise. Ses actions ne demandent pas de
  confirmation : la frontière est le pod et sa `NetworkPolicy`.
- Les opérations Git du controller acceptent la clé d'un hôte à la première connexion (`accept-new`).

## Licence

BSD-3-Clause, voir [LICENSE](LICENSE).
