# Solution Design: Échange de configuration entre `app` et une sandbox

## Résumé

La Solution `app/exchange` permet à l'utilisateur d'**importer** dans sa configuration les définitions du `.vanyline/` d'une
sandbox, après revue, et d'**exporter** les siennes vers ce dossier. Elle solde `app#OI-7`.

## Problème et objectif

`.vanyline/` circule entre la CLI et une sandbox (`cli/sync`) et par git, mais rien ne le relie à la configuration d'`app` :
un agent ou un toolset mis au point d'un côté se recopie à la main.

## Périmètre et non-objectifs

Couvert : écran d'import et d'export dans les paramètres, revue, promotion.

Hors périmètre : toute synchronisation automatique ; la lecture directe de `.vanyline/` par une session ; le commit git du
dossier (outils habituels) ; les secrets.

Source: user instruction, 2026-12-25

## Contexte applicable du domaine

- `app#BR-3` : la promotion d'une définition du workspace est une action humaine hors session.
- `cli/hote` : format des fichiers de `.vanyline/`, contrat d'échange.
- `app/configuration` : écrans et ressources.

## Exigences fonctionnelles

- **FR-1 - MUST:** L'utilisateur importe depuis une sandbox de l'un de ses Owners : `app` lit `.vanyline/` et présente les
  définitions trouvées, chacune marquée nouvelle, identique ou différente de la sienne, avec la différence.
    - **Source:** user instruction, 2026-12-25
    - **Verified by:** `AC-1`
- **FR-2 - MUST:** Rien n'est écrit sans sélection explicite ; l'import n'écrit que dans l'espace privé de l'utilisateur,
  jamais au catalogue ; un nom préfixé `G_` est refusé.
    - **Source:** `app#OI-7` (bornes), `app/configuration#CON-2`
    - **Verified by:** `AC-2`
- **FR-3 - MUST:** Les droits (toolsets d'un contexte, `script_grants`) lus dans le workspace sont montrés à part et ne
  sont repris que sur confirmation distincte.
    - **Source:** `app#OI-7` (« les droits ne venant jamais du workspace seul »)
    - **Verified by:** `AC-3`
- **FR-4 - MUST:** L'utilisateur exporte une sélection de ses définitions vers le `.vanyline/` d'une sandbox, au format de
  `sync`, en voyant avant écriture ce qui sera créé ou remplacé ; rien n'est supprimé.
    - **Source:** user instruction, 2026-12-25 ; ASSUMPTION : pas de suppression
    - **Verified by:** `AC-4`
- **FR-5 - MUST NOT:** Aucune valeur de secret n'est exportée ni importée ; les références de secret le sont.
    - **Source:** `app#OI-7`
    - **Verified by:** `AC-4`
- **FR-6 - MUST:** Une définition illisible ou invalide est listée avec sa cause sans bloquer les autres ; les bornes de
  `cli/sync` (nombre d'entrées, chemins qui sortent de `.vanyline/`, liens) s'appliquent.
    - **Source:** `cli/sync#FR-7`
    - **Verified by:** `AC-5`
- **FR-7 - MUST:** Les types échangés sont ceux de `.vanyline/` (agents, toolsets et skills, profils, fournisseurs, types de
  contexte, contextes). Les fournisseurs et profils, ressources d'administrateur, ne sont importables que par un
  administrateur.
    - **Source:** `app#OI-7`, `app/configuration#FR-2`

## Décisions

- **DEC-1 - Import et export manuels, avec revue**
    - **Alternatives:** lecture directe par les sessions (écartée : contenu du dépôt actif sans revue) ; report.
    - **Source:** user instruction, 2026-12-25
- **DEC-2 - Lecture et écriture par le MCP ou les relais existants de la sandbox**
    - **Source:** ASSUMPTION : aucun nouvel accès à la sandbox

## Réalisation SpecDD

Specs neuves dans `app` (routes d'import et d'export) et dans `packages/ui` / `frontend` (écran). La lecture du format de
`.vanyline/` existe dans `cli/src/sync/` et `cli/src/host/` : ce qui est commun descend dans un crate partagé plutôt que
d'être recopié (ASSUMPTION : `vanyline-lib`).

## Acceptation et vérification

- **AC-1:** Un agent présent des deux côtés avec un prompt différent est marqué différent, avec la différence.
- **AC-2:** Annuler la revue n'écrit rien ; une entrée `G_…` est refusée.
- **AC-3:** Importer un contexte sans confirmer ses droits le crée sans toolset.
- **AC-4:** Un export suivi d'un `sync pull` donne les définitions choisies, sans secret.
- **AC-5:** Un fichier mal formé est signalé, les autres s'importent.

## Open Issues

- **OI-1:** Les ressources d'`app` se désignent par un identifiant entier, les fichiers par un nom : correspondance par nom,
  à confirmer en spec.

## Références

- `dsd/app.md`, `dsd/app/configuration.md`, `dsd/cli/sync.md`, `dsd/cli/hote.md`.
