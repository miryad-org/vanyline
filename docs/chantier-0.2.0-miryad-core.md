# Chantier 0.2.0 : ce que vanyline attend de miryad-core (et lymaille)

Constats faits sur miryad-core 0.9.0 et lymaille 0.7.6, le 2026-12-25. Ce document dit le besoin ; la forme se décide dans
les dépôts concernés.

| # | Besoin | Constat | Demandé par |
| --- | --- | --- | --- |
| 1 | L'hôte ajoute des instructions au prompt d'une session (contenu d'`AGENTS.md`) | `LymailleHost` n'a aucune méthode pour cela | `app/sessions#FR-16` |
| 2 | Un agent personnel s'ouvre sur les contextes stockés `G_home` et `G_config` | leur type limite `allowed_agents` à l'agent du catalogue ; un autre agent est refusé (`Forbidden`) | `app/sessions#FR-17` |
| 3 | Supprimer une session et ses données, à l'unité, en sélection ou par âge | `DELETE /conversations/{id}` ferme la session sans la supprimer | `app/sessions#FR-20` |
| 4 | Chercher dans ses sessions et les filtrer par contexte | `SessionFilter` filtre par agent, nature et revue ; ni contexte, ni texte | `app/sessions#FR-19` |
| 5 | Exposer en MCP le `rhai_pad` d'un contexte à un agent que lymaille ne conduit pas | aucun montage de ce genre trouvé | `app/acp#FR-6` |
| 6 | Ranger dans le même index la transcription d'un agent externe | à étudier | `app/acp#FR-8` |
| 7 | Désigner le contexte d'un sous-agent à la délégation, sous autorisation de l'hôte (lymaille : `delegate::start` et `LaunchRequest` ; miryad-core : autorisation dans `LymailleHost`, assemblage du sous-agent avec ce contexte) | `start(nom, tâche)` seulement ; le sous-agent partage le contexte de la session (`delegation#FR-3`) | `app/sessions#FR-23` |
| 8 | L'hôte sait quelle SESSION demande un rôle MCP, et le rôle pourvu en cours de session devient utilisable sans la rouvrir | `McpRequest` ne porte que `context` et `role` ; `HostCall` porte la session | `app/sessions#FR-22` |
| 9 | (lymaille) Un script qui finit par un `let` le dit : la description de `rhai_pad` l'annonce, et un résultat vide porte un rappel (« aucune valeur rendue : termine par une expression ») ; les erreurs de syntaxe courantes portent leur remède (`;` manquant : citer la ligne à terminer ; `{ clé:` : écrire `#{ }`) ; la description de `rhai_prod_inspect` et son refus « No inspection target » disent que la cible s'ouvre depuis `rhai_pad` | un petit modèle lit `()` comme une liste vide (constaté le 2026-12-26) | usage |
| 10 | (lymaille, puis miryad-core) Tout appel d'outil natif émet un événement générique (outil, arguments et résultat ou erreur, masqués et bornés, durée), sauf ceux qui ont déjà le leur ; l'interface l'affiche comme une étape par défaut, sans connaître l'outil | un appel à `rhai_prod_inspect` ne laisse aucune trace dans le chat en direct : seuls `Script`, `McpCall` et `SkillCall` existent (constaté le 2026-12-26) | usage |
| 11 | (lymaille, puis miryad-core) Le message de l'utilisateur porte des images en plus du texte : transmises au modèle, conservées avec la session (bornées), traitées par le compactage ; le profil de modèle dit s'il voit les images | `Message::User { content: String }` : texte seul (constaté le 2026-12-26) | usage (vision) |

Les besoins 1 à 4 conditionnent le lot 2 et sont à ouvrir en premier ; les besoins 7 et 8 (ajoutés le 2026-12-26) conditionnent la
délégation entre sandboxes. Les besoins 5 et 6 se précisent après le spike ACP.
