# Mémoire du projet

Index court : ce qui sert à travailler et qui n'est écrit nulle part ailleurs. Les décisions vivent dans `dsd/` et les
`.sdd`, le contexte d'architecture dans `AGENTS.md` et `docs/architecture.md`, l'histoire dans git. L'ancienne mémoire
détaillée se relit avec `git show d0f6e3d:.claude/MEMORY.md` (et `git ls-tree -r d0f6e3d .claude/memory`).

## Identité

- vanyline : environnement de développement cloud-native, multi-utilisateur, piloté par l'IA, pour Kubernetes. BSD-3.
- Dépôts amont du même ensemble : `miryad-core`, `lymaille`, `miryad-connectors`, `vynil-core`.

## Décisions de méthode en vigueur

- Une décision s'écrit dans le DSD ou la spec concernée, jamais dans un fichier d'arbitrage à côté.
- On spécifie notre usage d'une dépendance, jamais la dépendance. Un manque amont se corrige en amont, sans
  contournement ; les issues sur `miryad-core`, `lymaille` et `vynil-core` s'ouvrent au fil de l'eau.
- Une branche par version mineure en cours ; les alphas ne sont pas packagées, elles servent à l'instance de test.
- Un seul tag quand tout le code du lot est prêt ; les publications amont se regroupent.
- Les spikes (`spikes/`) sont jetables et ne se commitent pas.
- Aucun nom ni adresse de personne dans les fichiers commités.

## Fiches

- [Déléguer et valider](memory/delegation-et-validation.md) — ce qui a fait rater des tâches et des revues
- [Pièges techniques](memory/pieges-techniques.md) — build, toolchains, tests qui mentent, déploiement
