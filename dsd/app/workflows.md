# Solution Design: Workflows de projet et de sandbox

**Statut : arbitrée avec le développeur le 2026-12-10 (`## Décisions`). La section « existant » est un constat sur les specs ; rien de neuf n'est codé.**

## Résumé

vanyline enrichit le moteur de workflow de miryad-core (hors périmètre ici) de ce qui est propre au code : des workflows de
**portée projet ou sandbox**, des étapes qui s'exécutent **dans la sandbox** (`shell`, `gate` de santé du code), un éditeur, un
index des runs et des widgets.

## Ce qui existe déjà (constat)

- `app/src/workflow/` : endpoint Restate embarqué, matérialisation du DAG d'un run avec son contexte (`_run`), validation de la
  portée avant tout lancement, statut lu dans Restate et jamais copié en base.
- Kinds `agent`, `rhai`, `shell`, `gate` ; `shell` et `gate` réservés à la portée sandbox. `subworkflow` est refusé dans les
  deux portées (décision du 2026-10-14).
- Web : liste, éditeur, dialogue de lancement, liste et détail des runs
  (`frontend/src/components/workflows/workflows.sdd`) ; widgets `workflows` et `runs` spécifiés (`app/dashboards`).
- La sandbox exécute les scripts durables (`/jobs`, `dsd/sandbox/jobs.md`).

Cette Solution manque surtout pour **fixer par écrit** ce qui est construit, et décider ce qu'on prend des nouveautés amont.

## Périmètre

Couvert : les exigences propres à vanyline ci-dessus et l'adoption éventuelle de fonctions de miryad-core 0.5.0.

Hors périmètre : le moteur (interpréteur, dispatcher, durabilité), domaine `workflow` de miryad-core.

## Exigences (reprises de l'existant)

- **FR-1 - MUST:** Un projet définit des workflows de portée projet ou sandbox ; une étape qui a besoin d'une sandbox n'est
  acceptée que dans la portée sandbox, et le refus a lieu avant tout lancement.
- **FR-2 - MUST:** Un run s'exécute avec l'identité de son déclencheur ; les étapes sandbox passent par le jeton de l'Owner,
  jamais exposé au navigateur ni écrit dans un journal.
- **FR-3 - MUST:** Les runs d'un projet sont listés (déclencheur, état, durée), consultables étape par étape et annulables.
- **FR-4 - MUST:** Une porte de santé fait échouer le run quand la sandbox ne passe pas ses vérifications, avec le rapport.
- **FR-5 - MUST:** Un workflow privilégié qui lit un workspace écrit par un contexte de moindre confiance ne lui donne pas
  plus de droits (`sandbox#OI-3`, règle **à écrire**).

- **FR-6 - MUST:** Un workflow de projet peut être planifié périodiquement (`DEC-1`).
- **FR-7 - MUST:** Un run planifié s'exécute sous l'identité du **propriétaire** du workflow, vérifiée à chaque
  déclenchement : s'il n'est plus lié à l'Owner du projet, le run est refusé et le refus est visible (`DEC-2`).

## Nouveautés amont non adoptées

miryad-core 0.5.0 apporte aussi les déclencheurs sur événements, les notifications et les étapes `matrix` et `subworkflow`.

## Décisions

- **DEC-1 - La planification périodique est le premier ajout** (développeur, 2026-12-10).
- **DEC-2 - Un run sans utilisateur présent tourne sous l'identité du propriétaire du workflow** (développeur, 2026-12-10).
- **DEC-3 - `subworkflow` reste refusé** (développeur, 2026-12-10).
- **DEC-4 - Les liaisons `triggers` de miryad-core ne remplacent PAS encore `vnl-wf`** (spike du 2026-12-20, développeur informé) : `TriggersConsumer` lance par `trigger_run_keyed` (`pub(crate)`), sans notre contexte de
  run (`_run`), sans l'index `workflow_runs` ni les contrôles de `launch_workflow`. Ticket amont `miryad-core#145` (couture « lanceur »). D'ici là, les plannings `vnl-wf` restent ; à la livraison de la couture, ils seront
  remplacés par des liaisons de données dont le lanceur appelle `launch_workflow`.
- **DEC-5 - Les liaisons de données de miryad-core remplacent `vnl-wf`** (développeur, 2026-12-22, miryad-core 0.7.0 / #145 livré). Périmètre : planifications ET déclencheurs d'événements. La table `workflow_schedules`, `ScheduleJob` (`vnl-wf`) et l'API `…/schedule` disparaissent ; la source de vérité est la ressource `workflow_triggers` de la crate (CRUD REST + MCP montés par `resources_router`/`mcp_config_router`, ligne = source `schedule` (`interval_secs`, 10 s à 30 j) ou `event` (`event_kind`, `scope_prefix`), `workflow_name`, `vars`). Un `RunLauncher` de vanyline lance chaque tir par `launch_workflow` (mêmes contrôles de droits, contexte `_run`, index `workflow_runs`), avec la `run_key` déterministe de la crate transmise telle quelle à l'ingress ; `LaunchError::Retryable` pour une indisponibilité, `Permanent` pour un refus de droit. **`daily_at` est supprimé** : la crate ne connaît que des intervalles (créneaux `now/interval`) ; les lignes `daily_at` existantes deviennent des intervalles de 24 h. Le `sandbox` d'un workflow de portée sandbox voyage dans `vars`. Migration de données destructive de `workflow_schedules` vers `miryad_workflow_triggers`, sans retour arrière (décision explicite).
