# Solution Design: Recherche sémantique (embeddings)

## Objective

Les agents retrouvent par le sens ce qu'ils ne retrouvent aujourd'hui que par mot exact : entrées de veille, mémoires et skills.
Un administrateur déclare le modèle d'embedding comme il déclare les modèles de conversation.

## Scope and Non-goals

- Lot de la 0.2.0 (user instruction, 2026-12-26), avant ACP qui reste le dernier.
- Couvre : la déclaration du modèle d'embedding, l'extension `pgvector`, la recherche des entrées de flux, des `Memory` et des skills, l'état visible.
- **Non-goal :** la recherche sémantique des ressources de configuration (`G_resources`).
- **Non-goal :** un fournisseur d'embedding hébergé par vanyline ; l'indexation du code des dépôts.

## Current State and Target State

- **État (2026-12-26) :** rien n'est activé. `app` ne prend ni la feature `embedding` de `miryad-core` ni `embedder` de `lymaille` (`app/src/sessions/mod.sdd`).
  `miryad-core` 0.9.0 offre déjà le port `EmbeddingProvider`, la réconciliation, la recherche des entrées de flux et le montage de l'index des `Memory` et des
  skills dans ses sessions. La base de `media-test` a `pgvector` 0.8.6 disponible mais non installée ; son rôle applicatif ne peut pas la créer
  (`miryad-core/embedding#DEC-2`).
- **Cible :** avec un modèle déclaré et `pgvector` installée, les trois recherches fonctionnent ; sinon tout le reste fonctionne et la recherche des flux se
  replie sur les mots-clés en le disant.

## Functional Requirements

- **FR-1 - MUST:** Un administrateur choisit dans les réglages globaux le modèle d'embedding : un fournisseur LLM déjà déclaré, un nom de modèle, sa dimension.
  L'application vérifie par un appel réel que le modèle répond avec cette dimension avant d'enregistrer.
    - **Source:** user instruction, 2026-12-26
    - **Verified by:** `AC-1`
- **FR-2 - MUST:** Un changement de modèle prend effet sans redémarrage et revectorise l'existant sans migration. Avant d'enregistrer, l'écran prévient que
  tout sera revectorisé, que cela peut être long et que la recherche sera incomplète entre-temps, avec le nombre d'éléments concernés ; puis il montre
  l'avancement (éléments restants).
    - **Source:** user instruction, 2026-12-26 ; `miryad-core/embedding#FR-5`
    - **Verified by:** `AC-2`
- **FR-3 - MUST:** Les agents cherchent par le sens dans les entrées de veille auxquelles l'utilisateur est abonné, dans les `Memory` de leur portée et dans les
  skills qui leur sont présentés ; les droits sont ceux de la lecture ordinaire.
    - **Source:** user instruction, 2026-12-26
    - **Verified by:** `AC-3`
- **FR-4 - MUST:** Une mise à jour depuis une version publiée démarre sans `pgvector` et sans modèle : aucune migration ne bloque le démarrage, rien n'est perdu.
  L'extension installée plus tard est prise en compte au redémarrage suivant.
    - **Source:** `vanyline.sdd` (« Il y a des utilisateurs »)
    - **Verified by:** `AC-4`
- **FR-5 - MUST:** L'administrateur installe `pgvector` (le rôle de l'application n'en a pas le droit) ; `deploy/` en donne l'exemple (ressource CNPG
  `Database`). Il voit l'état : extension absente (avec la façon de l'installer), aucun modèle, modèle en erreur, nombre d'éléments en attente.
  Une recherche dégradée l'annonce à l'agent.
    - **Source:** user instruction, 2026-12-26 (« Ca doit pas bien marcher » : l'absence ne se voyait nulle part)
    - **Verified by:** `AC-5`

## Non-Functional Requirements

- **NFR-1 - MUST:** Une écriture (mémoire, entrée de flux, skill) n'attend jamais le fournisseur d'embedding et n'échoue pas quand il est en panne.
    - **Source:** `miryad-core/embedding#FR-4`
    - **Verified by:** `AC-6`
- **NFR-2 - MUST:** Ni la clé du fournisseur ni le texte vectorisé n'apparaissent dans les journaux ou les erreurs.
    - **Source:** `miryad-core/embedding#FR-9`
    - **Verified by:** `AC-7`

## Design Decisions

- **DEC-1 - Réutiliser le service de `miryad-core`** (proposé, 2026-12-26)
    - **Context:** le port, la réconciliation et l'index des sessions existent en amont.
    - **Decision:** `app` fournit le fournisseur et le réglage ; aucun stockage de vecteurs propre à vanyline.
    - **Source:** `miryad-core/embedding`, `miryad-core/memoire-semantique`

## Besoins amont (`miryad-core`)

- Les migrations vectorielles (flux, `Memory`) doivent pouvoir être différées quand `pgvector` est absente, puis appliquées plus tard (`FR-4`). Bloquant :
  sans cela, activer la feature empêche l'application de démarrer sur une base sans l'extension.
- Le fournisseur est fixé au montage et son nom de modèle est emprunté : `FR-2` demande un fournisseur remplaçable en cours d'exécution.

## Acceptance Criteria

- **AC-1:** enregistrer un modèle qui répond avec la bonne dimension réussit ; une dimension fausse ou un modèle absent est refusé avec la raison.
- **AC-2:** après changement de modèle, les éléments sont revectorisés sans intervention.
- **AC-3:** une question formulée sans les mots d'une entrée de veille, d'une `Memory` ou d'un skill les retrouve ; l'utilisateur d'à côté ne les voit pas.
- **AC-4:** une base 0.1.1 sans `pgvector` démarre en 0.2.0 ; après installation de l'extension et redémarrage, la recherche s'active.
- **AC-5:** chacun des états de `FR-5` est affiché ; la recherche de flux dégradée le dit.
- **AC-6:** fournisseur arrêté, les écritures réussissent ; redémarré, le retard est rattrapé.
- **AC-7:** aucune clé ni texte dans les journaux des cas précédents.

## Open Issues

Aucune : modèle sans redémarrage (`FR-2`), extension installée par l'administrateur (`FR-5`) et ressources de configuration hors périmètre, arbitrés le
2026-12-26 (user instruction).
