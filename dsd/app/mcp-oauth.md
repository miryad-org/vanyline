# Solution Design: Serveurs MCP authentifiés (OAuth / OIDC)

## Résumé

La Solution `app/mcp-oauth` permet à chaque utilisateur de connecter son propre compte à un serveur MCP protégé par OAuth ou OIDC,
et à vanyline de s'en servir pour tout ce qui agit pour lui, jeton renouvelé sans lui. Un widget de l'écran d'accueil montre l'état
de chaque connexion et la relance en un clic.

## Problème et objectif

Les serveurs MCP les plus utiles de l'utilisateur exigent une authentification. vanyline ne sait aujourd'hui que ne rien envoyer,
envoyer un secret fixe, ou transmettre le jeton de connexion à l'application : aucun ne convient à un serveur qui a son propre
serveur d'autorisation.

## Périmètre et non-objectifs

Couvert : découverte du serveur d'autorisation, enregistrement du client, connexion par le navigateur, conservation et
renouvellement des jetons, usage par toutes les exécutions de l'utilisateur, widget d'état.

Hors périmètre : le flux « device code » ; un compte partagé entre utilisateurs (le mode `static` le fait déjà) ; les serveurs MCP
locaux en stdio.

## Contraintes

- **CON-1:** Les trois serveurs visés (Outline, deux Gitea) publient les métadonnées de ressource protégée et de serveur
  d'autorisation, acceptent l'enregistrement dynamique de client, PKCE `S256` et le type d'octroi `refresh_token`.
    - **Source:** essai du 2027-01-02 (requêtes anonymes)
- **CON-2:** Le navigateur ne reçoit jamais un jeton d'un serveur MCP.
    - **Source:** parité avec `app#CON-2`

## Exigences fonctionnelles

- **FR-1 - MUST:** Un serveur MCP se déclare en mode `oauth`. Le reste se découvre depuis son URL.
    - **Source:** user instruction, 2027-01-02
- **FR-2 - MUST:** Le client s'enregistre automatiquement. La déclaration accepte en plus, facultatifs, un identifiant de client,
  une référence de secret et des portées, qui remplacent l'enregistrement.
    - **Source:** user instruction, 2027-01-02
- **FR-3 - MUST:** Chaque utilisateur connecte son compte : code d'autorisation avec PKCE, état à usage unique et borné dans le
  temps, retour sur une route d'`app`.
- **FR-4 - MUST:** Les jetons sont chiffrés au repos, liés à un utilisateur et à un serveur, jamais journalisés ni rendus par une
  route.
- **FR-5 - MUST:** Un jeton qui expire est renouvelé sans intervention, y compris hors de tout écran. Un seul renouvellement à la
  fois par utilisateur et serveur ; le jeton de rafraîchissement remplacé est conservé. La portée `offline_access` est demandée
  quand le serveur l'annonce.
    - **Source:** user instruction, 2027-01-02 (« offline token »)
- **FR-6 - MUST:** Tout ce qui agit pour l'utilisateur emploie sa connexion : chat, sous-agents, agents externes, widgets,
  workflows, tâches planifiées.
    - **Source:** user instruction, 2027-01-02
- **FR-7 - MUST:** Sans connexion utilisable, l'appel échoue avec un message qui nomme le serveur et renvoie au widget ; les autres
  outils de la session restent disponibles.
- **FR-8 - MUST:** L'écran d'accueil porte un widget listant les serveurs `oauth` que l'utilisateur peut employer, avec leur état
  (connecté, à reconnecter, jamais connecté), un bouton de connexion et un de déconnexion.
    - **Source:** user instruction, 2027-01-02
- **FR-9 - MUST:** La déconnexion efface les jetons et les révoque quand le serveur le permet.

## Décisions

- **DEC-1 - Le flux OAuth vit dans miryad-core** (2027-01-02)
    - **Decision:** miryad-core porte le mode `oauth`, le stockage chiffré, les routes d'état, de connexion, de retour et de
      déconnexion, et l'authentification des connecteurs ; `app` fournit la clé de chiffrement, son URL publique et le widget.
    - **Alternatives:** dans `app` (écarté : les sessions, workflows et sous-agents sont assemblés par miryad-core).
    - **Source:** ASSUMPTION : proposition de Claude
- **DEC-2 - Un refus d'autorisation en cours de session reconnecte** (2027-01-02)
    - **Decision:** un serveur qui refuse un jeton fait redemander des en-têtes frais et réessayer une fois, avant de déclarer la
      connexion à refaire.
    - **Source:** ASSUMPTION : proposition de Claude

## Acceptation

- **AC-1:** Depuis le widget, la connexion à Gitea puis un appel d'outil réussissent.
- **AC-2:** Après expiration du jeton d'accès, un appel réussit sans action de l'utilisateur.
- **AC-3:** Un workflow planifié appelle le serveur avec la connexion de son propriétaire.
- **AC-4:** Deux utilisateurs ne voient et n'emploient que leur propre connexion.
- **AC-5:** Jeton de rafraîchissement refusé : le widget dit « à reconnecter » et l'appel échoue avec le message de `FR-7`.
