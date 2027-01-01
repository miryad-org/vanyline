# Architecture

Vue d'ensemble de vanyline : les composants, qui parle à qui, et où sont les frontières de sécurité. Le détail n'est pas
ici : les décisions sont dans [`dsd/`](../dsd/), le comportement exact dans les specs `.sdd` à côté du code. En cas de
divergence, la spec fait foi.

Ce document se met à jour quand un composant, un flux ou une frontière change. Il ne décrit ni fonctions, ni types, ni
routes : ce qui change à chaque lot n'a pas sa place ici.

Des specs et des DSD citent des sections de l'ancienne version, détaillée : elle se relit avec
`git show 355bd6d:docs/architecture.md`.

## Composants

```
[ navigateur : frontend ]                        [ kydah-code · cli · opérateur ]
    │ REST, SSE, WebSocket (cookie OIDC)              │ jeton du compte de l'Owner
    ▼                                                 │
[ app ] — namespace d'application                     │
    │ jeton du compte de l'Owner                      │
    ▼                                                 ▼
[ sandbox ] — un pod, dans le namespace de l'Owner

[ controller ]  ressources Application, Owner, Project, Sandbox
[ Restate ]     moteur de workflow, sous-ressource d'une Application
```

| Composant | Répertoire | Rôle |
|-----------|-----------|------|
| frontend | `frontend/`, `packages/ui`, `packages/protocol` | IDE, tableaux de bord, chat, réglages |
| app | `app/` | Authentification, configuration, sessions, workflows, relais vers les sandboxes |
| sandbox | `sandbox/`, `tools/`, `health/` | Serveur du pod de travail |
| controller | `controller/`, `crds/` | Opérateur Kubernetes |
| cli | `cli/` | Client en terminal |
| lib | `lib/` | Accès au cluster et aux sandboxes, partagé |

## Ressources Kubernetes

Une **Application** est une instance déployée. Un **Owner** est l'identité d'un utilisateur dans le cluster : le
controller lui crée un namespace `<namespace-application>-<owner>` avec son compte de service et son volume personnel.
Les **Projects** (dépôts Git, volumes, tâches de maintenance) et les **Sandboxes** (pod de travail sur une branche)
vivent dans ce namespace. Supprimer l'Owner supprime tout.

La maintenance des dépôts (clone, fetch, purge, worktrees, détection des langages) s'exécute avec l'image de la sandbox,
par l'utilitaire `vanyline-maint`, arguments en `argv` : aucun champ d'une ressource n'est interprété par un shell.

## app

- Authentification OIDC et PostgreSQL, sur le socle `miryad-core`.
- Les assistants sont exécutés par `lymaille` : un agent voit les fonctions des toolsets de son contexte, écrites en
  Rhai, et les appelle par un unique outil. Le contexte dépend de l'écran : accueil, projet, sandbox, réglages.
- Les serveurs MCP configurés sont des modules de ces scripts.
- Les workflows sont exécutés par Restate, qui rappelle `app` sur un port interne.
- `app` relaie vers la sandbox ce qui demande le jeton de l'Owner (Git, santé du code, agents externes). Il n'est pas
  sur le chemin de l'éditeur.

## sandbox

Deux ports : le principal, authentifié (MCP, Git, santé du code, jobs, et les WebSocket de fichiers, terminal et
serveurs de langage), et celui d'exploitation (`/health`, `/metrics`), jamais publié.

L'image de base porte le serveur, Git et le nécessaire à l'édition de liens natifs. Les toolchains sont d'autres images,
montées en volume et activées par des variables d'environnement. Base et toolchains sont de la même famille de
distribution (Debian trixie).

La **santé du code** est calculée dans le pod, après un délai de calme : les commandes viennent de `health/`, les règles
viennent du projet analysé.

## Agents externes (ACP)

Un agent qui parle l'Agent Client Protocol peut tenir une conversation de sandbox. Son processus tourne dans le pod,
`app` est le client du protocole, et l'agent reçoit les fonctions du contexte par un pont MCP local. Voir
[`dsd/app/acp.md`](../dsd/app/acp.md).

## Authentification et frontières

| De | Vers | Preuve |
|----|------|--------|
| navigateur | app | cookie de session OIDC |
| navigateur | sandbox (éditeur, terminal, LSP) | ticket à usage unique délivré par app |
| app, kydah-code, cli | sandbox | jeton du compte de service de l'Owner, audience `vanyline-sandbox` |
| Restate | app | réseau interne, port dédié |

- Le navigateur ne voit jamais le jeton de l'Owner.
- Ce compte de service n'a aucun droit dans le cluster : c'est une identité.
- L'accès à une sandbox est tout ou rien.
- Un assistant agit avec les droits de l'utilisateur côté `app`, et avec ceux du terminal dans la sandbox.

## Dépendances amont

| Dépôt | Apporte |
|-------|---------|
| `miryad-core` | socle web : ressources, authentification, MCP, tableaux de bord, workflows, sessions |
| `lymaille` | exécution des agents : scripts Rhai, toolsets, mémoire, délégation |
| `miryad-connectors` | connecteurs (Prometheus, Loki, flux, modèles) |

## Où chercher

| Question | Endroit |
|----------|---------|
| Pourquoi c'est ainsi | `dsd/app/`, `dsd/sandbox/`, `dsd/workspaces/`, `dsd/cli/` |
| Ce que fait exactement un fichier | la spec `.sdd` voisine |
| Règles de travail et validation | `AGENTS.md`, `.specdd/` |
| Publier et déployer | [`release-runbook.md`](release-runbook.md) |
