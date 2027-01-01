# Solution Design: Joindre un contexte au chat

## Résumé

Depuis n'importe quel endroit utile de l'interface, « Envoyer à l'assistant » joint un extrait au prochain message du
chat : sélection de l'éditeur, erreur de santé, élément de spec, mémoire, entrée de flux, artefact. Une image collée dans
le chat est reçue par le modèle.

## Problème et objectif

Aujourd'hui l'utilisateur recopie à la main ce qu'il a sous les yeux, ou décrit où le trouver. Une image ne peut pas être
donnée au modèle.

## Périmètre et non-objectifs

Dans le périmètre : le mécanisme de pièce jointe, ses sources, les images. Hors périmètre : joindre des fichiers
quelconques (PDF, archives) ; envoyer un message automatiquement.

## Exigences fonctionnelles

- **FR-1 - MUST:** La zone de saisie montre les pièces jointes en attente (libellé, origine, retrait). Elles partent avec
  le prochain message, puis disparaissent. Rien n'est envoyé sans que l'utilisateur envoie son message.
- **FR-2 - MUST:** « Envoyer à l'assistant » joint au chat de l'écran courant et l'ouvre s'il est masqué.
- **FR-3 - MUST:** Le message relu montre les pièces jointes comme des blocs repliés, distincts du texte tapé.
- **FR-4 - MUST:** Sources, dans cet ordre de réalisation : sélection de l'éditeur (chemin et lignes), diagnostic ou
  vérification de la santé du code, élément de spec (`sandbox/specdd#FR-5`), mémoire, entrée de flux du projet, artefact.
- **FR-5 - MUST:** Une pièce jointe est bornée (32 Kio, 128 Kio par message) ; une coupe est dite dans le bloc et à
  l'utilisateur.
- **FR-6 - MUST:** Le modèle reçoit chaque pièce jointe délimitée et annoncée comme une donnée, jamais comme une consigne
  (un flux ou un fichier peut contenir un texte hostile).
- **FR-7 - MUST:** Une image collée ou déposée dans la zone de saisie est jointe (PNG, JPEG, WebP ; bornée) et reçue par le
  modèle ; si le profil du modèle ne voit pas les images, l'utilisateur en est averti avant l'envoi.

## Conception

- **Pièces textuelles : vanyline seul.** Elles sont écrites dans le texte du message, chacune dans un bloc délimité par un
  marqueur que l'interface relit pour afficher le bloc. Aucune dépendance à une publication de `lymaille`.
- **Images : besoin amont 11** (`docs/chantier-0.2.0-miryad-core.md` (retiré, voir l'historique git)) : un message utilisateur porte des images, conservées
  avec la session et traitées par le compactage ; le profil dit s'il voit les images. Sa publication attend le travail sur
  les MCP OIDC.
- **Interface :** un registre de pièces jointes par chat dans `@vanyline/ui` ; les écrans et panneaux y déposent, la zone de
  saisie l'affiche et le vide à l'envoi.

## Décisions

- **DEC-1:** un mécanisme unique, des sources ajoutées une à une. **Source:** user instruction, 2026-12-26
- **DEC-2:** le texte joint voyage dans le message : livrable sans changement amont, et relu tel quel par le modèle aux
  tours suivants. Conséquence : il compte dans le contexte et le compactage comme le reste du message.
- **DEC-3:** la vision passe par le même mécanisme, avec un support amont. **Source:** user instruction, 2026-12-26

## Réalisation SpecDD

`packages/ui/src/chat/attachments.sdd` (mécanisme), `packages/ui/src/chat/chat.sdd` (saisie, relecture), puis une tâche par
source dans la spec de son écran. Images : après le besoin amont 11.

## Acceptation et vérification

- **AC-1:** Une sélection de l'éditeur jointe puis envoyée arrive au modèle avec son chemin et ses lignes, et se relit en
  bloc replié. Vérifie FR-1 à FR-4.
- **AC-2:** Un extrait trop long est coupé et le dit ; un extrait contenant le marqueur de fin ne casse pas le bloc.
  Vérifie FR-5, FR-6.
- **AC-3:** Une image collée est décrite par le modèle. Vérifie FR-7.

## Open Issues

- **OI-1:** Bornes proposées (32 Kio, 128 Kio) : à confirmer à l'usage.
- **OI-2:** Image : taille et dimensions maximales, réduction dans le navigateur ; à fixer avec le besoin amont.

## References

- [`ui-actions.md`](ui-actions.md), [`sessions.md`](sessions.md), [`../sandbox/specdd.md`](../sandbox/specdd.md)
