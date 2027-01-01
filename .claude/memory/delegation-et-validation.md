# Déléguer et valider

- Le compte rendu d'un agent n'est pas une preuve : l'arbre de travail et les commandes relancées le sont. Un
  validateur aussi peut n'avoir rien vérifié.
- Une consigne fausse est suivie fidèlement, commentaire justificatif compris, puis verrouillée par un test : les API et
  les chemins écrits dans une tâche se vérifient avant de la donner.
- Une petite tâche par session. Un cas trouvé en validation s'écrit d'abord en `Scenario`.
- Les contraintes de sécurité implicites ne sont pas devinées (traversée de chemin, injection d'argument, contrôle qui
  s'ouvre en cas d'erreur) : les écrire dans la spec, et les relire en revue.
- `cargo fmt --all -- --check` et clippy `--all-targets` font partie des commandes données, sinon ils ne sont pas lancés.
- Après un PASS, vérifier que les tâches des specs amendées en route sont cochées.
