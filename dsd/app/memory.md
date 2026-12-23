# Solution Design: Widget `memory` — ce que l'agent a retenu

**Statut : arbitrée avec le développeur le 2026-12-20 (`## Décisions`) ; specs rédigées le même jour. Le texte reste à relire ; rien n'est codé. L'écran de paramètres (mémoire utilisateur) n'est pas bloqué ; le niveau projet du widget l'est par `miryad-core#146`.**

## Résumé

Un widget de tableau de projet montre la mémoire lymaille : ce que l'agent a retenu **de l'utilisateur** et **du projet**. L'utilisateur peut la lire et supprimer une entrée. La mémoire de **session** n'a de sens que dans la session : elle n'est pas affichée ici et doit suivre la sauvegarde et la restauration de la session.

## Ce qui existe déjà (constat, miryad-core 0.6.0 / lymaille 0.7.2)

- `lymaille` a trois niveaux (`MemoryLevel::{User, Shared, Session}`, `MemoryScope`) et un trait `MemoryStore` (`list` rend id+titre sans corps, `get`, `put`, `delete`).
- miryad-core fournit `SeaMemoryStore` (table `miryad_lymaille_memories`, clé sujet + niveau + référence + identifiant) et monte `memory_session` + `memory_user` selon la nature de l'agent.
- **Manques** : le niveau partagé (« projet ») n'est pas monté (`memoire-semantique#DEC-2`) ; aucune surface de lecture/suppression pour un humain (`OI-8`) ; rien ne garantit que la mémoire de session suit la session. Demandé en amont : `miryad-core#146`.

## Périmètre (v1)

Couvert : lecture des mémoires `user` et du projet, suppression par l'utilisateur, widget `memory` (type de tableau de projet), relais REST de l'app.
Depuis le 2026-12-23 (`DEC-3`), l'humain crée et modifie aussi.
Hors périmètre : recherche sémantique ; affichage de la mémoire de session ; mémoire d'un autre utilisateur.

## Exigences

- **FR-1 - MUST:** Le widget `memory` d'un tableau de projet liste, en deux sections « Projet » et « Utilisateur », les mémoires (titre ; corps à la demande) du projet courant et de l'utilisateur connecté, triées par identifiant.
    - **Verified by:** `AC-1`
- **FR-2 - MUST:** L'utilisateur peut supprimer une mémoire (confirmation explicite) ; la suppression est immédiate et sans corbeille.
    - **Verified by:** `AC-2`
- **FR-3 - MUST:** Le niveau projet est lu avec la référence du projet (son identifiant) ; jamais celle d'un autre projet ni d'un autre Owner. Une mémoire d'un autre utilisateur n'est jamais lisible.
    - **Verified by:** `AC-3`
- **FR-4 - MUST:** Tant que l'amont ne monte pas le niveau projet, le widget affiche « La mémoire de projet n'est pas encore disponible » pour cette section ; la section utilisateur fonctionne seule.
    - **Verified by:** `AC-4`
- **FR-5 - MUST:** Le corps d'une mémoire est du contenu produit par un modèle : rendu en TEXTE (jamais en HTML ni en markdown actif).
    - **Verified by:** `AC-1`

- **FR-6 - MUST:** L'écran « Mémoire » des paramètres (`/settings`) liste TOUTES les mémoires utilisateur de l'utilisateur connecté (titre ; corps à la demande) et permet d'en supprimer une avec confirmation. Il ne dépend pas de `miryad-core#146` : le store utilisateur existe déjà.
    - **Source:** demande du 2026-12-20 (« tu as déjà accès aux mémoires utilisateurs, fais-en l'UI dans le paramétrage »)
    - **Verified by:** `AC-5`

## Conception

- **P-1 — REST de la crate, pas de relais** (2026-12-22, miryad-core 0.7.0 / #146) : l'app ne sert plus de routes `/memory` ; le navigateur appelle `GET|DELETE /api/v1/lymaille/memories[/{id}]?level=user|shared[&reference=<projet>]` (liste `{ items: [{ id, title }] }`, détail `{ id, title, body }`), et depuis miryad-core 0.8.0 `POST /memories` et `PUT /memories/{id}` (`DEC-3`). La portée est TOUJOURS par utilisateur (jamais lue d'un autre sujet) : `reference` n'est qu'une clé, donc lire un projet d'autrui ne rend que SES propres mémoires. L'app fournit la référence du niveau partagé aux sessions par `shared_memory_reference` (contexte projet → nom du projet ; contexte sandbox → projet de la sandbox).
- **P-4 — Écran de paramètres** (`frontend/src/components/settings/MemorySettingsScreen.sdd`) : groupe « Mémoire » de `SettingsView`, niveau `user` de la REST de la crate (P-1). Livrable en premier (aucun blocage amont) ; le widget projet vient ensuite.
- **P-2 — Widget** (`MemoryWidget.sdd`) : type `memory`, besoin d'un projet, défaut du tableau de projet sous `feed`.
- **P-3 — Agent** : le skill du contexte projet dit d'écrire les mémoires de projet au niveau projet (pas de préfixe par convention : l'amont gère la portée).

## Décisions

- **DEC-1 - Mémoire lymaille, pas `.claude/memory`** (2026-12-19) : le widget montre la mémoire des agents de vanyline.
- **DEC-2 - Trois niveaux natifs, pas de convention de préfixe** (2026-12-20, développeur) : user et projet sont câblés et stockés par miryad-core ; la session est sauvegardée et restaurée avec la session. Si ce n'est pas le cas : issue amont (`miryad-core#146`) ; vanyline n'invente pas de contournement.

- **DEC-3 - CRUD humain** (2026-12-23, développeur) : création et modification des mémoires `user` et du projet depuis le widget et les paramètres ; REST `POST`/`PUT` dans miryad-core. Les agents reçoivent la consigne de mémoriser dans leur prompt ; la mémoire utilisateur reste en lecture seule pour les agents de travail (règle de lymaille).

## Acceptation

- **AC-1:** deux sections, titres lisibles, corps à la demande en texte.
- **AC-2:** suppression avec confirmation ; l'entrée disparaît.
- **AC-3:** un autre projet ou utilisateur donne 404.
- **AC-5:** l'écran des paramètres liste les mémoires utilisateur, affiche un corps à la demande en texte, supprime après confirmation ; une autre personne ne voit jamais ces mémoires.
- **AC-4:** section projet désactivée proprement tant que `#146` est ouverte.

## Open Issues

- **OI-1 (à vérifier au déploiement 0.7.0) :** la mémoire de session est-elle restaurée avec la session (`#146` point 3) ? À vérifier à la livraison.
- **OI-2 (résolu 2026-12-22) :** REST de la crate (P-1), niveau projet monté par `shared_memory_reference`.
