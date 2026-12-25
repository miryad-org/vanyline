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

Les besoins 1 à 4 conditionnent le lot 2 et sont à ouvrir en premier. Les besoins 5 et 6 se précisent après le spike ACP.
