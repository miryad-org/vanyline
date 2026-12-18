# Release v0.0.11-alpha.13 — 2026-12-18

Première release depuis alpha.12 (2026-10-23, 136 commits plus tôt) ; premier déploiement de l'état
lymaille/miryad-core 0.6 sur `media-test` (DevStation).

## Ce qui a été fait
- CI `Tests` **entièrement verte** sur `main` pour la première fois depuis longtemps. Les vrais rouges
  étaient (1) un lint `map_unwrap_or`/`double_must_use` du clippy **1.100** de la CI (le pod local
  est en 1.99 : vérifier avec `cargo +1.100.1 clippy`, target dir séparé), (2) deux fixtures TS
  désynchronisées des types générés. L'ancienne note « `timeout_tue_le_groupe` rouge en CI » est
  **fausse** : le test ne casse que dans ce pod (pas de binaire `kill`, `procps` absent) ; la CI
  (ubuntu) et l'image sandbox (`procps` installé) l'ont.
- Arbitrages (Sébastien) : artefacts inter-projets gardé en v1, FR-6 (dix versions) reporté,
  champ « secrets » de la CR `Application` **abandonné** (MCP déployés en pods qui portent leurs
  secrets, netpol serrées ; providers auto-hébergés).
- Tag poussé, workflow `Release` vert (7 images + CLI).

## Pièges rencontrés (à ne pas redécouvrir)
- **Images `ghcr.io/miryad-org/vanyline-*` privées par défaut** (le dépôt a quitté `sebt3`, dont les
  images étaient publiques) : `ErrImagePull` 401, aucun `imagePullSecret` dans le cluster. Il faut
  passer chaque paquet en **Public** (org → Packages → réglage « Package creation: Public », puis
  par paquet « Change package visibility »). Fait le 2026-12-18 ; à refaire pour tout NOUVEAU paquet.
- **Migrations d'`app` : la base d'avant la réorientation est incompatible** (« Migration file of
  version … is missing », VNL-DB-005). Réinitialisation voulue : `DROP SCHEMA public CASCADE;
  CREATE SCHEMA public AUTHORIZATION vanyline;` sur le cluster CNPG dédié `vanyline-test-pg`
  (ns `media-test`, base `vanyline`). Dump de sécurité avant : `~/.cache/vanyline-backups/`.
  Contenu perdu : 1 utilisateur, 5 agents, 19 conversations, 1 provider, 1 MCP, 1 workflow de test.
  **À reconfigurer par le web : provider LLM, serveur MCP, modèle par défaut.**
- Le manifeste du controller du dépôt pointe `media-station` : `sed 's/media-station/media-test/g'`.
- En cluster, `bash -lc` dans la sandbox réinitialise le PATH (toolchains invisibles) ; `sh -c` voit
  l'env injecté (cargo 1.100.1, node 26, hadolint 2.15.1, `specdd`).

## État après déploiement
Controller et app en alpha.13, Application `Running`, migrations passées, aucune erreur dans les logs
d'app, Restate enregistré (quelques réessais au démarrage), sandbox de test `Running` puis supprimée.
**Reste à faire par Sébastien (OIDC, navigateur)** : runbook §8 étapes 2 à 7 (connexion, création de
projet/sandbox via le web, IDE, mise en page 5bis, workflow, chat avec modèle par défaut) ; vague UI
(événement `navigate`, `ReviewView`, iframe artefacts, widgets) pas encore faite.

## Suite du 2026-12-18 (après le déploiement)
- **alpha.14** : `spec.secretsFrom` (Secret dont chaque clé devient `VNL_SECRET_<CLÉ>`) ; déployé, `smart-proxy-key`
  (clé `SMART_PROXY`) référencé par l'Application `vanyline-test`. Référence de secret du provider :
  `VNL_SECRET_SMART_PROXY`.
- **Le schéma réinitialisé a perdu le lien utilisateur↔Owner (`vanyline_owner_links`) ET l'identité des projets
  (`vanyline_projects`)** : l'app répondait `VNL-APP-DSH-010` sur `/p/<projet>`. Réparé à la main (INSERT). Cause de
  fond : **aucun code de production n'écrit les lignes d'identité** (seuls des tests) ; le réconciliateur décidé le
  2026-11-07 n'a jamais été écrit. Spec rédigée : `app/src/identity.sdd` + `dsd/workspaces/identity.md#DEC-7`
  (annotation `vanyline.solidite.fr/user` = sujet OIDC sur la CR Owner, lien recréé depuis le cluster). À implémenter
  avant tout, puis le module `domain` (`app/src/sessions/domain_module.sdd`, `dsd/app/sessions.md#DEC-15`).
- Le registre de ressources des sessions est vide en production (`DEC-12`) : un agent d'accueil ne peut rien créer ;
  `DEC-15` ouvre la configuration et passe le domaine par un module d'hôte.
- Prochaine réinitialisation de base : restaurer `vanyline_owner_links` depuis le dump plutôt que tout supprimer.
