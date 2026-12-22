# Solution Design: Sources de veille d'un projet (feeds)

**Statut : arbitrée avec le développeur le 2026-12-20 (`## Décisions`) ; specs rédigées le même jour. Le texte reste à relire ; rien n'est codé.**

## Résumé

Un projet déclare quelques sources de veille — le flux Atom des issues du dépôt, les releases de ses dépendances — et l'utilisateur les lit sur
l'écran du projet. `app` active la feature `feeds` de miryad-core 0.6, qui sait s'abonner à un flux, l'interroger de façon durable et
dédoublonnée et exposer ses entrées ; vanyline ajoute seulement la LISTE de sources portée par le projet et un widget.

## Ce qui existe déjà (constat)

- miryad-core 0.6, feature `feeds` (implique `triggers`, `events`, `db`) : flux global dédoublonné par URL, abonnements PAR UTILISATEUR,
  entrées avec état lu/aimé par utilisateur, garde réseau (refus des adresses non publiques), interrogation conditionnelle, rétention, REST
  (`/subscriptions`, `/entries`, état, lecture globale), MCP et module d'hôte `feeds` pour lymaille (`miryad-core/feeds#FR-1` à `FR-12`).
- Un abonnement est celui d'un utilisateur : aucune lecture sans abonnement (`feeds#FR-3`), 200 abonnements au plus par utilisateur.
- L'interrogation est une liaison interne de `triggers` : elle lance un DAG système, jamais un workflow de l'app (le blocage `miryad-core#145` ne la concerne pas).
- vanyline n'a rien de tel : le projet (CR Kubernetes) ne porte aucune source de veille.

## Périmètre (v1)

Couvert : la liste de sources d'un projet, l'abonnement automatique de l'Owner, l'écran de gestion dans le projet, le widget `feed`, les outils de l'agent.

Hors périmètre : la recherche sémantique des entrées (feature `embedding`) ; les notifications de nouvelle entrée (`DEC-4`) ; un abonnement partagé entre
utilisateurs (un projet n'a qu'un Owner) ; l'import OPML ; les flux nécessitant une authentification.

## Exigences

- **FR-1 - MUST:** Un projet porte une liste de sources : URL, libellé court et type libre (`issues`, `releases`, `autre`). Elle se lit, s'ajoute et se retire depuis
  l'écran du projet et par l'agent.
    - **Source:** décision du 2026-12-20
    - **Verified by:** `AC-1`
- **FR-2 - MUST:** Ajouter une source abonne l'Owner du projet au flux (flux créé ou rattaché s'il existe déjà) ; la retirer le désabonne. Une source dont
  l'abonnement échoue (URL refusée par la garde réseau, plafond atteint) n'est PAS enregistrée et l'utilisateur reçoit la cause lisible.
    - **Source:** décision du 2026-12-20 ; `miryad-core/feeds#FR-1`, `FR-5`, `FR-12`
    - **Verified by:** `AC-2`
- **FR-3 - MUST:** Le widget `feed` d'un tableau de projet liste les entrées récentes des sources du projet (titre, source, date, lien), les non lues d'abord, et
  permet de marquer une entrée lue. Il n'affiche que les entrées des sources DE CE PROJET.
    - **Source:** décision du 2026-12-20 ; `miryad-core/feeds#FR-3`
    - **Verified by:** `AC-3`
- **FR-4 - MUST:** Supprimer un projet retire ses sources et désabonne l'Owner des flux qu'aucun autre projet de l'Owner ne référence ; un flux partagé par deux projets
  de l'Owner reste abonné tant que l'un d'eux le déclare.
    - **Source:** `miryad-core/feeds#FR-4`
    - **Verified by:** `AC-4`
- **FR-5 - MUST:** Le contenu d'une entrée est un texte tiers : il s'affiche en texte (jamais interprété comme HTML) ; seuls les liens `http` et `https` sont cliquables.
    - **Source:** `app#BR-5`
    - **Verified by:** `AC-5`
- **FR-6 - SHOULD:** Un modèle d'amorçage propose, à la création d'un projet GitHub ou Gitea, le flux des issues et celui des releases du dépôt, sans les enregistrer
  sans accord de l'utilisateur.
    - **Source:** décision du 2026-12-20 (« feed atom des issues du projet »)
    - **Verified by:** `AC-6`

## Conception proposée

- **P-1 - Features.** `app/Cargo.toml` active `feeds` (donc `triggers`) et `lymaille-feeds` ; la configuration `triggers` et `feeds` est posée UNE fois au démarrage
  avant le montage (`FeedsService`, liaison interne d'interrogation) ; `events` est configuré avec `app/notifications` (`P-1`). Spec : `app/src/feeds/mod.sdd`.
- **P-2 - Entité `project_feeds`.** Table de l'app (migration, entité SeaORM, à la suite de la chaîne) : `owner_id`, `project_name`, `url`, `label`, `kind`, `feed_id`
  (identifiant du flux de la crate), `created_at` ; unicité (`owner_id`, `project_name`, `url`). Spec : `app/src/feeds/entity.sdd`.
- **P-3 - Rapprochement.** Le service `ajouter_source` / `retirer_source` appelle `subscribe` / `unsubscribe` de la crate pour l'Owner puis écrit la ligne ; un réconciliateur
  (tâche de fond de `identity`) corrige la dérive (ligne sans abonnement, abonnement sans ligne issu d'une panne entre les deux écritures). Spec : `app/src/feeds/sources.sdd`.
- **P-4 - API.** `GET/POST /api/projects/{project}/feeds`, `DELETE /api/projects/{project}/feeds/{id}`, `GET /api/projects/{project}/feeds/entries`, `PUT …/entries/{entry}/state` ;
  chaque route résout l'Owner comme les routes de projet. Spec : `app/src/api/feeds.sdd`.
- **P-5 - Agent.** Module d'hôte `project_feeds` (lister, ajouter, retirer ; jamais de lecture hors du projet) et toolset `G_vanyline_feeds` avec son skill. Spec : `app/src/sessions/feeds_module.sdd`.
- **P-6 - Interface.** Widget `feed` (type de widget du registre, tableau de projet par défaut), gestion des sources sur l'écran du projet. Spec : `frontend/src/components/dashboards/widgets/FeedWidget.sdd`.

## Acceptation

- **AC-1:** Ajouter puis lister une source la rend visible dans l'écran du projet et par l'agent.
- **AC-2:** Une URL de loopback ou privée est refusée avec une cause lisible, aucune ligne n'est écrite ; au plafond de 200 abonnements, refus lisible.
- **AC-3:** Le widget n'affiche que les entrées des sources du projet courant ; marquer lue retire l'entrée de la liste des non lues.
- **AC-4:** Deux projets déclarent la même URL : retirer l'une ne désabonne pas ; retirer la seconde désabonne.
- **AC-5:** Une entrée dont le contenu porte du HTML s'affiche en texte ; un lien `javascript:` n'est pas cliquable.
- **AC-6:** À la création d'un projet GitHub, deux sources sont PROPOSÉES et aucune n'est enregistrée sans clic.

## Décisions

- **DEC-1 - Les sources sont portées par le projet, l'abonnement est celui de l'Owner** (développeur, 2026-12-20) : respecte le modèle de la crate (aucune lecture sans abonnement) et garde les sources avec le projet.
- **DEC-2 - La table `project_feeds` est à l'app**, pas un champ de la CR `Project` : le contenu change souvent et ne doit pas faire dériver le controller ; elle est scopée par Owner comme les artefacts.
- **DEC-3 - Les liaisons de planification de workflows restent hors de ce chantier** : l'interrogation des flux est une liaison interne de la crate ; le remplacement de `vnl-wf` attend `miryad-core#145` (`app/workflows#DEC-4`).
- **DEC-4 - Pas de notification par entrée en v1** : le type `feeds.entry.created` existe mais ne notifie personne ; à rouvrir quand la boîte de réception sera éprouvée (une source d'issues active noierait la cloche).

## Questions ouvertes

- **OI-1:** Chemin REST exact de la crate pour lire les entrées d'un seul flux (la liste de la crate filtre-t-elle par `feed_id` ?) : vérifier à l'implémentation ; sinon filtrer côté app par les `feed_id` des sources du projet.
- **OI-2:** Les flux des issues Gitea/GitHub exigent-ils un en-tête d'authentification pour un dépôt privé ? Non pris en charge en v1 (hors périmètre).
