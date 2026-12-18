# Réconciliateur d'identité — alpha.15 (2026-12-18)

- Livré : `app/src/identity.rs` (tâche de fond, passage immédiat puis 60 s, lecture seule du cluster), lien Owner par
  annotation `vanyline.solidite.fr/user` (posée par `ensure_owner`), adoption des projets/sandboxes, absence avec délai de
  grâce 180 s, écriture immédiate de la ligne dans `POST/DELETE /api/projects|sandboxes`. Validator PASS à la 2ᵉ passe.
- Un Owner antérieur à alpha.15 reste adopté s'il a déjà une ligne `owner_links` (correction du validator, pas de la spec
  initiale) ; sans lien ni annotation il est signalé seulement. Annotation manuelle : runbook §5.
- Flaky connu : `sandbox vscode::process::tests::relance_apres_la_mort` (rouge CI isolé le 2026-12-18, vert au rejeu).
- Écart laissé : si la CR échoue puis que le retrait de la ligne échoue, l'erreur de base masque celle de la CR.
- Reste : module `domain` + registre config (alpha.16), `npm ci` au checkout, backlog UI.
