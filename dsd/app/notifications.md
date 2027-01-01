# Solution Design: Événements et notifications de fin de run

**Statut : arbitrée avec le développeur le 2026-12-19 (`## Décisions`) ; specs rédigées le 2026-12-20. Le texte reste à relire ; rien n'est codé.**

## Résumé

L'utilisateur est prévenu quand un run de workflow qu'il a lancé se termine, sans avoir à ouvrir l'écran du projet : une cloche dans
le shell (compteur de non lues), une boîte de réception (liste, marquer lu, lien vers le run) et des coupures par type d'événement.
`app` n'écrit presque rien : elle active les features `events` et `notifications` de miryad-core 0.6 et branche l'interface sur les
routes que la crate fournit.

## Ce qui existe déjà (constat)

- miryad-core 0.6 offre un journal d'événements (`miryad-core/events`) et des notifications par utilisateur (`miryad-core/notifications`) ;
  `app/Cargo.toml` n'active ni l'un ni l'autre (features actuelles : `swagger-ui`, `workflow`, `mcp`, `lymaille`, `matrix`, `dashboards`).
- La fin d'un run de premier niveau émet `workflow.run.finished`, d'audience « l'utilisateur qui a déclenché le run » (`events#FR-8`) :
  l'audience se lit dans le champ `trigger` de l'entrée du run.
- `app` lance ses runs par `runtime.trigger`, qui appelle `trigger_run` avec `trigger = None` : sans correction, l'événement de fin de
  run n'a AUCUNE audience et personne n'est notifié (constat du 2026-12-20, `app/src/workflow/runtime.rs`).
- Rien de tout cela n'est visible dans l'interface.

## Périmètre (v1)

Couvert : l'activation des deux features, l'identité du déclencheur sur les runs de l'app, la cloche, la boîte de réception, les
coupures, le lien vers le run.

Hors périmètre, par décision : les notifications d'étapes de run ; les notifications d'autres événements (nouvelle entrée de flux : voir `app/feeds#DEC-4`) ;
les courriels, Matrix ou le push navigateur ; un écran d'administration des notifications.

## Exigences

- **FR-1 - MUST:** Un run de workflow lancé par un utilisateur (interface, agent, MCP de domaine) porte son identité de déclencheur : à sa fin,
  l'utilisateur reçoit UNE notification, non lue, de succès ou d'échec, nommant le workflow, le projet et l'issue.
    - **Source:** décision du 2026-12-19 ; `miryad-core/events#FR-8`
    - **Verified by:** `AC-1`
- **FR-2 - MUST:** Un run sans utilisateur (planification) ne notifie personne tant que son propriétaire n'est pas porté comme déclencheur ; un run
  de planification porte le `subject` du propriétaire du workflow (`app/workflows#DEC-2`) et notifie donc celui-ci.
    - **Source:** `app/workflows#DEC-2`
    - **Verified by:** `AC-2`
- **FR-3 - MUST:** La cloche du shell montre le nombre de notifications non lues ; elle se met à jour sans rechargement de la page
  (interrogation périodique tant que l'onglet est visible, et à chaque retour au premier plan).
    - **Source:** décision du 2026-12-19
    - **Verified by:** `AC-3`
- **FR-4 - MUST:** La boîte de réception liste les notifications de l'utilisateur (non lues par défaut, lues sur demande), permet de marquer
  une notification, un groupe ou tout comme lu, et ouvre le run concerné d'un clic.
    - **Source:** décision du 2026-12-19 ; `miryad-core/notifications#FR-1`, `FR-6`
    - **Verified by:** `AC-4`
- **FR-5 - MUST:** L'utilisateur peut couper un type d'événement, ou ce type sur un projet, et lever la coupure ; les coupures sont
  listées dans les réglages du compte.
    - **Source:** décision du 2026-12-19 ; `miryad-core/notifications#FR-3`
    - **Verified by:** `AC-5`
- **FR-6 - MUST:** Un utilisateur ne voit que ses notifications et ses coupures ; le lien vers un run n'ouvre que les runs de ses propres projets.
    - **Source:** `miryad-core/notifications#FR-4` ; `app#CON-2`
    - **Verified by:** `AC-6`
- **FR-7 - SHOULD:** L'agent peut lire et marquer lues les notifications de l'utilisateur par le MCP de configuration (outils de la crate), sans en créer.
    - **Source:** `miryad-core/notifications#FR-7`
    - **Verified by:** `AC-7`
- **FR-8 - MUST:** Une notification de nouvelle entrée de flux (`feeds.entry.created`) porte le titre de l'entrée et sa version à la place du
  type brut ; au clic elle se déplie sur les notes de version, avec un lien vers la page d'origine, et passe en lue. Entrée disparue :
  « Entrée indisponible ». Lu côté frontend sur `/api/v1/feeds/entries/{id}`, sans changer miryad-core. Lot suivant l'alpha.8.
    - **Source:** user instruction, 2027-01-01
    - **Verified by:** test du frontend à écrire avec la spec

## Conception proposée

- **P-1 - Features.** `app/Cargo.toml` active `events` et `notifications` de miryad-core ; la configuration des événements est posée UNE fois au
  démarrage, avant le montage des routes (`EventsConfig` avec `with_run_events`, consommateur `NotificationsConsumer`), puis le job de
  purge des notifications (`start_notifications`) est démarré avec les durées par défaut de la crate (30 jours lues, 90 non lues).
  Spec : `app/src/notifications.sdd`.
- **P-2 - Identité du déclencheur.** `runtime.trigger` reçoit le `subject` du déclencheur et le nom de la définition, et appelle
  `trigger_run_named(…, Some(subject), nom)`. Le lancement manuel, par agent ou par MCP porte le sujet de l'utilisateur ; la planification porte celui du
  propriétaire du workflow. Spec : `app/src/workflow/runtime.sdd`, `app/src/api/workflows.sdd`.
- **P-3 - Surfaces de la crate.** Le routeur `notifications_router` est monté sous `/api/v1/notifications` (liste, `items`, `count`, `read-group`,
  `read-all`, `kinds`, `mutes`, `{id}/read`) et ses outils MCP sont enregistrés dans le MCP de configuration ; `app` n'ajoute ni table ni route de
  notification propre.
- **P-4 - Lien vers le run.** La notification ne porte que des références (`run_key`, `workflow`, `outcome`, `trigger`) ; une route de
  l'app `GET /api/runs/by-key/{run_key}` rend `{ project, run_id }` du run de l'utilisateur (index `workflow_runs`), le frontend ouvre
  `/p/:project/runs/:run_id`. Spec : `app/src/api/workflows.sdd`.
- **P-5 - Interface.** `NotificationsBell` dans le shell (rail et barre d'onglets), écran `/notifications` (boîte de réception), section « Notifications » de
  l'écran Compte pour les coupures. Spec : `frontend/src/components/shell/notifications.sdd`.

## Acceptation

- **AC-1:** Un run lancé depuis l'interface puis terminé en échec produit une notification non lue de l'utilisateur, avec le nom du workflow.
- **AC-2:** Un run planifié terminé notifie le propriétaire du workflow.
- **AC-3:** La cloche affiche le nombre de non lues et passe à zéro après « tout marquer lu ».
- **AC-4:** Le clic sur une notification ouvre l'écran du run et la marque lue.
- **AC-5:** Un type coupé ne crée plus de notification ; la lever rétablit la création pour les événements suivants.
- **AC-6:** Un autre utilisateur ne voit ni la notification ni le run lié.
- **AC-7:** L'agent liste les notifications non lues par le MCP de configuration.

## Décisions

- **DEC-1 - Seule la fin de run notifie** (développeur, 2026-12-19) : ni étapes, ni autres événements en v1.
- **DEC-2 - Cloche, boîte de réception et coupures** font partie de la v1 (développeur, 2026-12-19).
- **DEC-3 - `app` ne porte aucune table de notification** : tout vient de la crate (`miryad-core/notifications#DEC-3`) ; seule l'identité du déclencheur est à corriger côté app.

## Questions ouvertes

- **OI-1 (résolu 2026-12-22, miryad-core 0.7.0 / #148) :** la charge utile porte `context.project` (posé par l'app au lancement). Libellé d'origine : Libellé lisible d'une notification (« Le workflow X du projet Y a échoué ») : la crate recopie le fait (`notifications#DEC-5`) ; vérifier à
  l'implémentation ce que `summary` porte et, au besoin, composer le libellé côté interface depuis `workflow` et `outcome`.
- **OI-2:** Intervalle d'interrogation de la cloche (proposé : 30 s, onglet visible).
