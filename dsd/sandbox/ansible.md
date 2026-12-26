# Solution Design: Support d'Ansible

## Résumé

La Solution `sandbox/ansible` fait d'Ansible un langage détecté : il tire la toolchain python, qui apporte Ansible, son
serveur de langage et `ansible-lint`, et la santé du code le vérifie.

## Problème et objectif

Un dépôt Ansible est fait de YAML : vanyline ne le reconnaît pas, n'offre ni outil, ni diagnostics, ni vérification.

## Périmètre et non-objectifs

Couvert : détection, contenu de la toolchain python, pont LSP, preset de santé du code.

Hors périmètre : exécuter des playbooks contre un inventaire (la sandbox n'ouvre aucun accès pour cela) ; Molecule ;
l'installation de collections Galaxy par vanyline.

Source: user instruction, 2026-12-25

## Contexte applicable du domaine

- `sandbox#BR-5`, `CON-1`, `CON-3` : toolchain en volume en lecture seule, outils à versions épinglées.
- `sandbox#BR-7` : santé du code toujours disponible.
- `sandbox/maintenance#FR-11` : détection par présence de chemin, ordre fixe.

## Exigences fonctionnelles

- **FR-1 - MUST:** `detect` rapporte le langage `ansible` quand HEAD contient `ansible.cfg`, `galaxy.yml`, ou un fichier
  sous `roles/<rôle>/tasks/`. `ansible` s'ajoute en fin de l'ordre existant.
    - **Source:** user instruction, 2026-12-25 (détection) ; ASSUMPTION : marqueurs
    - **Verified by:** `AC-1`
- **FR-2 - MUST:** Le langage `ansible` tire la toolchain `python`, sans la doubler si `python` est aussi détecté.
    - **Source:** user instruction, 2026-12-25
    - **Verified by:** `AC-2`
- **FR-3 - MUST:** La toolchain python contient `ansible-core`, `ansible-lint` et le serveur de langage Ansible, à versions
  épinglées.
    - **Source:** user instruction, 2026-12-25 ; `sandbox#CON-3`
    - **Verified by:** `AC-3`
- **FR-4 - MUST:** Ce qu'Ansible écrit (cache, collections) va hors du volume de la toolchain.
    - **Source:** `sandbox#BR-5`
    - **Verified by:** `AC-3`
- **FR-5 - MUST:** Sur un projet `ansible`, l'éditeur et les outils `lsp_*` ont les diagnostics du serveur de langage
  Ansible pour les fichiers Ansible ; un YAML sans rapport n'est pas traité comme tel.
    - **Source:** user instruction, 2026-12-25 ; ASSUMPTION : critère de sélection des fichiers, voir `OI-1`
    - **Verified by:** `AC-4`
- **FR-6 - MUST:** La santé du code d'un projet `ansible` lance `ansible-lint` avec la configuration du projet et rend ses
  défauts typés, restreints au code modifié comme les autres langages. Aucune couverture n'est rapportée.
    - **Source:** user instruction, 2026-12-25 ; `sandbox#FR-5`
    - **Verified by:** `AC-5`

## Réalisation SpecDD

- `sandbox/src/maint.sdd` et son jumeau côté controller (table des marqueurs, `sandbox/maintenance#DEC-4`).
- `controller/src/sandbox.sdd` (toolchain tirée, LSP), `toolchains/toolchains.sdd` (image python).
- `sandbox/src/lsp.sdd`, `health/src/checks.sdd`, `runner.sdd`, `report.sdd`, et une spec neuve pour le parseur.
- `frontend` : association des fichiers au LSP.

## Acceptation et vérification

- **AC-1:** Un dépôt avec `roles/web/tasks/main.yml` est détecté `ansible` ; un dépôt avec des YAML quelconques ne l'est
  pas.
- **AC-2:** La sandbox d'un projet Ansible et Python monte la toolchain python une fois.
- **AC-3:** `ansible-lint --version` s'exécute dans la sandbox sans écriture sur le volume.
- **AC-4:** Un module mal orthographié dans une tâche produit un diagnostic dans l'éditeur.
- **AC-5:** Un défaut `ansible-lint` sur un fichier modifié apparaît dans la santé du code.

## Open Issues

- **OI-1:** Un projet Python porte déjà un LSP composite (pyright et ruff) : comment y router les fichiers Ansible, qui
  partagent l'extension `.yml` ? **TBD** en spec.
- **OI-2:** Les collections tierces manquantes font échouer `ansible-lint` : les installer (réseau, cache du Project) ou les
  signaler ? **TBD.**
- **OI-3 (mesuré le 2026-12-26):** environ 114 Mo ajoutés à l'image python (paquets pip 74 Mo, serveur LSP npm 41 Mo).

## Références

- `dsd/sandbox.md`, `dsd/sandbox/maintenance.md`, `dsd/sandbox/code-health.md`, `dsd/sandbox/runtime.md`.
