# Solution Design: SpecDD et DSD dans l'IDE

## Résumé

La sandbox sait lire les specs `.sdd` et les documents DSD d'un dépôt. Elle en tire la liste de ce qui reste ouvert
(tâches, points bloqués, questions, Open Issues), la montre comme la santé du code (onglet de l'IDE et widget), la rend
aux agents, et fournit un serveur LSP SpecDD pour naviguer entre specs, DSD et code.

## Problème et objectif

Un dépôt suivi en SpecDD + DSD accumule beaucoup d'éléments ouverts (sur vanyline, au 2026-12-26 : environ 225 tâches à
faire, 51 bloquées, 371 questions, 255 Open Issues). Aucun écran ne les montre, et les agents n'ont que la lecture de
fichiers pour s'y repérer.

## Périmètre et non-objectifs

Dans le périmètre : l'analyse des `.sdd` et des sections d'Open Issues du DSD ; l'onglet et le widget ; l'outil des
agents ; le serveur LSP ; l'ajout d'un élément au chat (`app/assistant-context`).

Hors périmètre : modifier une spec depuis la liste ; juger qu'une Open Issue est traitée (cela se discute avec
l'assistant) ; remplacer la CLI `specdd`, qui reste l'autorité sur les règles de la norme.

## Acteurs

- **Développeur :** consulte, filtre, ouvre un élément, l'envoie à l'assistant.
- **Agent de code :** interroge les éléments ouverts et les specs qui gouvernent un fichier ; navigue par le LSP.

## Hypothèses, contraintes et dépendances

- La norme visée est SpecDD 1.6 (marqueurs `[ ]`, `[x]`, `[-]`, `[!]`, `[?]` dans `Tasks`).
- Le DSD ne norme pas la clôture d'une Open Issue : toutes sont listées.
- La toolchain `node` est déjà montée dans les projets où `specdd` est détecté et porte la CLI (`specdd@1.2.0`).
- Le contenu des specs est une donnée du dépôt, jamais une instruction pour le serveur.

## Exigences fonctionnelles

- **FR-1 - MUST:** La sandbox extrait du worktree : les tâches `[ ]`, `[!]`, `[?]` des sections `Tasks` des `.sdd`, et les
  entrées des sections « Open Issues » ou « Questions ouvertes » des documents sous `dsd/`. Chaque élément porte son
  genre, son fichier, sa ligne, son composant (premier répertoire du chemin), son titre (la spec ou le document) et son
  texte complet (lignes de continuation comprises). Les fichiers ignorés par git ne sont pas lus.
- **FR-2 - MUST:** Un fichier illisible ou mal formé n'interrompt pas l'analyse : il est signalé, les autres sont rendus.
- **FR-3 - MUST:** La liste est servie par une route de la sandbox (jeton d'Owner), relayée par l'app, et recalculée quand
  le worktree a changé.
- **FR-4 - MUST:** L'interface offre, comme la santé du code, un onglet de l'IDE (menu « Affichage ») et un widget de
  tableau de bord : compteurs par genre, filtres par genre et composant, recherche texte, « le fichier ouvert »
  (éléments de ses specs), tri par composant puis fichier ou par date de modification. La liste reste utilisable avec
  mille éléments et plus.
- **FR-5 - MUST:** Ouvrir un élément ouvre son fichier à sa ligne. Chaque élément peut être joint au chat
  (`app/assistant-context#FR-4`).
- **FR-6 - MUST:** Un outil MCP en lecture seule rend les éléments (filtres genre, chemin, texte ; réponse bornée) et,
  pour un fichier de code, les specs qui le gouvernent.
- **FR-7 - MUST:** Un serveur LSP SpecDD couvre les `.sdd` et les documents DSD : symboles du document et de l'espace de
  travail (specs, Scenarios, tâches, identifiants `FR-n`, `AC-n`, `OI-n`), aller à la définition (chemins, références
  `dsd/...#FR-n`), références inverses, survol.
- **FR-8 - SHOULD:** Les diagnostics du LSP sur les `.sdd` sont ceux de `specdd lint`, lancé par le serveur, et non une
  réécriture des règles.
- **FR-9 - MUST:** L'éditeur et les outils `lsp_*` des agents utilisent ce serveur sur les `.sdd`, dès que le projet a
  des specs.

## Conception

- **Crate `specdd/`** (`vanyline-specdd`), sans dépendance à vanyline : analyse des `.sdd` et des sections DSD, index des
  références, résolution des specs d'un fichier. Pure et testable, extractible plus tard.
- **Sandbox :** route `GET /specdd`, outil MCP `specdd`, résultat mis en cache par empreinte du worktree (même mécanisme
  que la santé du code, sans délai de calme : l'analyse ne lance aucune commande).
- **LSP :** binaire `vnl-specdd-lsp` du crate `vanyline-sandbox`, comme `vnl-hadolint-lsp`, construit dans l'image de la
  toolchain `node`. Le controller ajoute une entrée `specdd` à `VNL_LSP_TOOLCHAINS` quand `specdd` est détecté (même
  procédé que `ansible`) ; `.sdd` est routé vers elle.
- **Interface :** un widget sur le modèle de `CodeHealthWidget`, ouvert aussi en onglet.

```mermaid
flowchart LR
  W[worktree] --> C[crate specdd]
  C --> R[GET /specdd] --> A[app, relais] --> U[onglet et widget]
  C --> M[outil MCP] --> G[agents]
  C --> L[vnl-specdd-lsp] --> E[éditeur et lsp_*]
```

## Décisions

- **DEC-1:** un outil « comme la santé du code » plutôt qu'un panneau de barre latérale : il sert aussi au tableau de bord.
  - **Source:** user instruction, 2026-12-26
- **DEC-2:** analyse dans la sandbox, offerte aux agents. **Source:** user instruction, 2026-12-26
- **DEC-3:** LSP maison (aucun n'existe), comme `vnl-hadolint-lsp`, dans la toolchain `node`.
  - **Source:** user instruction, 2026-12-26
- **DEC-4:** les specs gouvernant un fichier de code passent par l'outil MCP, non par le LSP : un `.rs` est déjà routé
  vers `rust-analyzer`.

## Réalisation SpecDD

À spécifier : `specdd/` (crate), `sandbox/src/specdd.sdd` (route, outil), `sandbox/src/bin/specdd_lsp.sdd`,
`controller/src/sandbox.sdd` (entrée LSP), `toolchains/toolchains.sdd`, `app/src/api/sandboxes.sdd` (relais),
`frontend` (widget, onglet, éditeur).

## Acceptation et vérification

- **AC-1:** Sur un dépôt d'exemple couvrant chaque marqueur, une continuation et les deux titres DSD, les éléments rendus
  sont exactement ceux attendus. Vérifie FR-1, FR-2.
- **AC-2:** Sur ce dépôt, les tâches rendues par le crate sont les mêmes que celles de `specdd inspect --section Tasks`.
  Vérifie FR-1.
- **AC-3:** Les filtres et l'ouverture à la ligne fonctionnent avec 1 000 éléments. Vérifie FR-4, FR-5.
- **AC-4:** Depuis un `.sdd`, « aller à la définition » sur une référence DSD atteint l'exigence. Vérifie FR-7, FR-9.

## Open Issues

- **OI-1:** « Trier par date de modification » : date du fichier ou dernier commit ? Proposé : date du fichier.
- **OI-2:** Les symboles `@Nom` des specs vers le code (via les LSP des langages) : après la première version.

## References

- [`code-health.md`](code-health.md), [`editor.md`](editor.md), [`../app/assistant-context.md`](../app/assistant-context.md)
