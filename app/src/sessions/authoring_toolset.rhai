// Toolset d'écriture pour la configuration — aucune fonction : ce toolset ne
// porte que des skills.
//
// Les deux skills sont embarqués à la compilation depuis ./skills/config-sessions.md
// (relire l'historique des sessions : ce que les modules de configuration
// permettent et ne permettent pas) et ./skills/toolset-authoring.md (inspecter
// modules et serveurs MCP avec `rhai_prod_inspect` sans rien exécuter, écrire
// un toolset et ses skills, articulation entre toolsets, contextes et types de
// contexte, publication et essai) — jamais lus dans le dépôt du projet.
//
// Aucune dépendance, aucun droit accordé par ce toolset : il guide l'agent de
// configuration dans l'écriture d'AUTRES toolsets. L'outil d'inspection
// (`rhai_prod_inspect`) est monté automatiquement sur toute session de nature
// `Config` par miryad-core — rien à câbler ici.
//
// Contrat : ./toolsets.sdd, Scenario « toolset d'écriture pour la configuration ».