// Toolset SpecDD — aucune fonction : ce toolset ne porte que des skills.
//
// Les deux skills (méthode SpecDD, méthode DSD) sont embarqués à la
// compilation depuis ./skills/specdd.md et ./skills/dsd.md — jamais lus dans
// le dépôt du projet (dsd/app/planning.md#DEC-2). La méthode guide, les
// toolsets du contexte bornent (dsd/app/planning.md#FR-3) : aucune
// dépendance, aucun droit accordé par ce toolset.
//
// L'outillage de vérification (`specdd lint`) vient de la sandbox : preset
// `specdd-lint` de vanyline-health (health/src/checks.sdd), toolchain node
// montée pour les projets dont la détection rend `specdd`.
//
// Contrat : ./toolsets.sdd `Must` — `G_vanyline_specdd`.