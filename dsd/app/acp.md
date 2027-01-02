# Solution Design: Agents externes dans la sandbox (ACP)

## Résumé

La Solution `app/acp` permet d'ouvrir, depuis l'écran d'une sandbox, une session avec un agent externe (claude, vibe,
opencode, codex ou une commande libre) qui parle l'**Agent Client Protocol**. Le processus tourne dans la sandbox ; `app`
est le client ACP : elle relaie le chat, enregistre la transcription et fournit à l'agent le `rhai_pad` du contexte de
sandbox par MCP.

## Problème et objectif

L'utilisateur a des agents de code qu'il préfère, avec ses propres abonnements. Les utiliser aujourd'hui veut dire un
terminal, hors du chat et de l'historique de vanyline, sans accès aux fonctions de l'application.

## Périmètre et non-objectifs

Couvert : déclaration des commandes d'agent, lancement dans la sandbox, relais, rendu dans le chat, historique, accès de
l'agent au `rhai_pad`.

Hors périmètre : livrer, installer, mettre à jour ou authentifier les clients d'agent ; ACP ailleurs que sur les écrans de
sandbox ; ACP dans la CLI ; la demande de permission à l'utilisateur ; les transports ACP distants, encore en cours de
spécification en amont.

Source: user instruction, 2026-12-25

**Étendu le 2026-12-27 (`DEC-4`)** : en second temps, un agent dont les outils natifs sont coupés sert aussi les écrans de configuration, d'accueil et de
projet, depuis un pod propre à l'utilisateur. « ACP ailleurs que sur les écrans de sandbox » ne vaut plus que pour le premier temps.

**Revu le 2027-01-02 (`DEC-8` à `DEC-10`)** : l'agent externe se choisit par un profil de modèle, sur tous les écrans ; la liste
« Agent » du chat est retirée.

## Contexte applicable du domaine

- `app#DEC-9` : les agents externes sont l'exception au harnais lymaille.
- `app#BR-2`, `sandbox#BR-9` : aucune approbation en cours de session, les effets sont bornés au pod.
- `app#BR-3` : une session productive ne modifie pas la configuration.
- `app#CON-2` : le navigateur ne voit pas le jeton de l'Owner.

## Hypothèses, contraintes et dépendances

- **CON-1:** ACP est du JSON-RPC sur l'entrée et la sortie standard du processus agent ; c'est le seul transport défini.
    - **Source:** <https://agentclientprotocol.com/protocol/v2/transports>, consulté le 2026-12-25
- **CON-2:** Le `rhai_pad` d'un contexte n'existe que dans `app`, qui assemble les sessions.
    - **Source:** user instruction, 2026-12-25 ; `app/sessions`
- **CON-3:** Les clients vivent dans le home de l'Owner ; les toolchains n'apportent que leur environnement d'exécution
  (node en général, python pour vibe).
    - **Source:** user instruction, 2026-12-25 ; ASSUMPTION : python pour vibe

## Exigences fonctionnelles

- **FR-1 - MUST:** Un agent externe déclaré est un fournisseur de modèles : ses modèles sont ceux que l'agent annonce, et un
  profil de modèle créé dessus s'assigne comme tout autre profil. Aucun écran de chat n'a de sélecteur d'agent.
    - **Source:** user instruction, 2027-01-02 ; remplace le choix à l'ouverture de session (user instruction, 2026-12-25)
    - **Verified by:** `AC-1`
- **FR-2 - MUST:** Une déclaration porte un nom, une commande, ses arguments et des variables d'environnement non
  secrètes ; elle appartient à l'utilisateur. Des modèles préremplis sont proposés pour claude, vibe, opencode et codex, en
  plus de la saisie libre.
    - **Source:** user instruction, 2026-12-25 ; ASSUMPTION : déclaration dans la configuration d'`app`
    - **Verified by:** `AC-1`
- **FR-3 - MUST:** La sandbox lance la commande en argv, sans shell, dans le worktree, avec le `HOME` de l'Owner et les
  répertoires d'exécutables du home ajoutés au `PATH`.
    - **Source:** `CON-3`
    - **Verified by:** `AC-2`
- **FR-4 - MUST:** Une commande introuvable, une authentification manquante ou un processus qui meurt donnent un message à
  identifiant unique qui nomme la cause et oriente vers le terminal de la sandbox.
    - **Source:** `CON-3`
    - **Verified by:** `AC-3`
- **FR-5 - MUST:** `app` est le client ACP ; le flux passe `frontend` ↔ `app` ↔ sandbox. La sandbox ne fait que porter le
  processus.
    - **Source:** user instruction, 2026-12-25
    - **Verified by:** `AC-4`
- **FR-6 - MUST:** L'agent externe reçoit, par MCP, le `rhai_pad` du contexte de la sandbox, avec les mêmes droits et les
  mêmes toolsets (personnels compris) qu'une session de l'agent de vanyline sur ce contexte.
    - **Source:** user instruction, 2026-12-25
    - **Verified by:** `AC-5`
- **FR-7 - MUST:** Toute demande de permission de l'agent est accordée sans intervention ; l'action reste visible dans la
  transcription.
    - **Source:** user instruction, 2026-12-25
    - **Verified by:** `AC-6`
- **FR-8 - MUST:** La transcription est enregistrée par `app` et suit la liste, la recherche, les filtres et la purge des
  autres sessions (`app/sessions#FR-19`, `FR-20`).
    - **Source:** user instruction, 2026-12-25
    - **Verified by:** `AC-7`
- **FR-9 - MUST:** Fermer l'onglet n'interrompt pas un tour ; l'annuler l'interrompt ; la suspension de la sandbox termine
  le processus et la transcription le dit.
    - **Source:** ASSUMPTION : parité avec les sessions de vanyline
    - **Verified by:** `AC-8`
- **FR-10 - SHOULD:** Une session reprend son échange quand l'agent annonce savoir recharger une session ; sinon elle reste
  lisible et une nouvelle session s'ouvre.
    - **Source:** ASSUMPTION : capacité facultative du protocole

- **FR-11 - MUST:** Une déclaration d'agent dit s'il garde ses outils natifs ou ne voit que les outils de vanyline. Les outils natifs sont le défaut sur
  un écran de sandbox.
    - **Source:** user instruction, 2026-12-27 ; ASSUMPTION : défaut proposé par Claude
    - **Verified by:** `AC-9`
- **FR-12 - MUST:** Un agent externe sert les écrans de configuration, d'accueil et de projet, outils natifs coupés quand il le permet ;
  il tourne dans un pod de l'utilisateur qui porte son home et aucun workspace, et reçoit le `rhai_pad` du contexte de l'écran. L'agent de vanyline
  reste le défaut partout. Le pod s'active par Owner (spec de l'Owner ou annotation).
    - **Source:** user instruction, 2026-12-27 et 2027-01-02
    - **Verified by:** `AC-10`

- **FR-13 - MUST:** Un agent externe voit les skills du contexte comme l'agent de vanyline : leur liste (nom et description) et
  la lecture de leur contenu, avec les mêmes droits et le même masquage.
    - **Source:** user instruction, 2027-01-02
    - **Verified by:** `AC-11`

## Sécurité

- L'agent a, dans le pod, les accès du terminal de l'utilisateur : workspace, home, clé SSH. `FR-7` n'ajoute aucune borne ;
  celles de `sandbox/threat-model` s'appliquent.
- Par `rhai_pad`, l'agent agit avec les droits de l'utilisateur sur les fonctions du contexte, comme l'agent de vanyline.
  La transcription et la sortie du processus externe sont des contenus non fiables.
- Aucun jeton de l'utilisateur ni de l'Owner n'est donné au processus (`DEC-2`). Tout processus du pod peut atteindre le
  pont MCP tant que la session est ouverte.
- Les identifiants de l'agent restent dans le home, gérés par le client ; vanyline ne les lit ni ne les stocke.

## Décisions

- **DEC-1 - `app` relaie, contrairement au LSP**
    - **Alternatives:** WebSocket direct navigateur ↔ sandbox par ticket (écarté : ni historique, ni `rhai_pad`).
    - **Consequences:** `app` porte un chemin chaud de plus ; la limite à une réplique (`app/sessions#DEC-1`) s'applique.
    - **Source:** user instruction, 2026-12-25
- **DEC-2 - Le MCP redescend par la connexion du relais**
    - **Context:** l'agent est dans le pod, `rhai_pad` dans `app` (`CON-2`).
    - **Decision:** la sandbox donne à l'agent un serveur MCP en stdio, pont local dont les messages remontent à `app` par la
      connexion qui porte l'ACP.
    - **Alternatives:** MCP HTTP d'`app` avec un jeton court par session (écarté en proposition : ouvre un flux sandbox →
      `app` et place un jeton dans le pod) ; MCP sur ACP (brouillon en amont).
    - **Consequences:** aucune règle réseau ni secret en plus ; tous les agents ACP savent lancer un MCP en stdio
      (ASSUMPTION : exigé par le protocole, à vérifier au spike).
    - **Source:** ASSUMPTION : proposition de Claude, 2026-12-25
- **DEC-3 - Les clients sont à la charge de l'utilisateur**
    - **Source:** user instruction, 2026-12-25

- **DEC-4 - L'agent externe sans outils natifs devient un second moteur de conversation** (2026-12-27)
    - **Context:** l'essai du 2026-12-27 montre que l'adaptateur de Claude accepte `_meta.claudeCode.options.tools: []` : le modèle ne voit alors que les
      outils du serveur MCP fourni.
    - **Decision:** deux temps. D'abord les sessions de sandbox avec le choix de `FR-11`, puis le pod d'agent par utilisateur (`FR-12`) sur le même
      relais. Les droits restent appliqués par `app` derrière le MCP, jamais par le harnais de l'agent.
    - **Consequences:** la coupure est propre à chaque agent et se vérifie agent par agent ; compaction et mémoire de conversation sont celles de l'agent ;
      la délégation de lymaille ne s'applique pas. La documentation présente la clé d'API comme voie normale et ne propose pas la connexion par
      abonnement : l'utilisateur authentifie lui-même son client (`DEC-3`).
    - **Source:** user instruction, 2026-12-27

- **DEC-6 - `rhai_pad` hors session et transcription viennent de miryad-core** (2026-12-31)
    - **Decision:** miryad-core (avec lymaille) rend le `rhai_pad` d'un contexte hors session, assemblé comme pour un tour (mêmes toolsets, droits et
      masquage) et exécuté sans modèle ; la transcription d'un agent externe est une session « externe » du même magasin, alimentée par l'hôte, donc
      listée, cherchée, supprimée et purgée comme les autres.
    - **Alternatives:** assemblage reconstruit dans `app` (écarté : droits et masquage dupliqués) ; table de transcriptions propre à `app` (écartée :
      liste, recherche, suppression et purge à refaire).
    - **Source:** user instruction, 2026-12-31

- **DEC-7 - Découpage de l'alpha.9** (2027-01-01)
    - **Decision:** la sandbox porte le processus sur une route WebSocket `/acp` (jeton de l'Owner) qui multiplexe ACP et MCP, le pont stdio étant
      une sous-commande de `vanyline-maint`. `app` intercepte, pour une session externe, les routes de conversation de lymaille (ouverture, message,
      événements, annulation) et émet les mêmes événements de session : le rendu du chat ne change pas. Alpha.9 : `FR-1` à `FR-9` et `FR-11` ;
      `FR-10` (reprise) et `FR-12` (écrans sans sandbox) plus tard.
    - **Source:** user instruction, 2027-01-01 (« testable dans la prochaine alpha ») ; ASSUMPTION : découpage proposé par Claude

- **DEC-8 - L'agent externe est un fournisseur** (2027-01-02)
    - **Decision:** une déclaration d'agent apparaît comme fournisseur ; la liste de ses modèles vient des options de configuration
      que l'agent annonce (catégorie `model`), et le modèle du profil est posé à l'ouverture de la session. Les instructions et les
      toolsets viennent de l'agent de vanyline qui utilise le profil.
    - **Alternatives:** profil désignant l'agent avec un nom de modèle saisi à la main (écarté).
    - **Consequences:** la liste « Agent » de `FR-1` d'origine est retirée.
    - **Source:** user instruction, 2027-01-02 ; ASSUMPTION : instructions et toolsets de l'agent de vanyline

- **DEC-9 - Les écrans sans sandbox sont servis dès ce lot** (2027-01-02)
    - **Decision:** sur un écran de sandbox, l'agent externe tourne dans cette sandbox (`FR-11`) ; ailleurs, dans le pod d'agent de
      l'Owner, qui ne présente que la partie ACP, porte le home et aucun workspace, outils natifs coupés (`FR-12`).
    - **Alternatives:** sandbox seule d'abord (écartée).
    - **Consequences:** la coupure se fait par agent (`DEC-12`) ; un agent sans moyen de coupure garde ses outils (`OI-6`).
    - **Source:** user instruction, 2027-01-02

- **DEC-10 - Les skills passent par le même pont que `rhai_pad`** (2027-01-02)
    - **Decision:** miryad-core rend à l'hôte, hors tour, les outils et les instructions d'un contexte (`rhai_pad` et skills),
      assemblés comme pour un tour ; `app` les relaie par le MCP de `DEC-2`.
    - **Alternatives:** outil de skills reconstruit dans `app` (écarté comme en `DEC-6` : droits et masquage dupliqués).
    - **Consequences:** release de `miryad-core`, et de `lymaille` si l'outil de skills doit y être exposé.
    - **Source:** user instruction, 2027-01-02 ; ASSUMPTION : forme proposée par Claude

- **DEC-11 - Un agent externe sert aussi de sous-agent** (2027-01-02)
    - **Decision:** quand le profil d'un sous-agent désigne un agent externe, miryad-core confie la délégation à l'hôte au lieu d'appeler un
      modèle : l'agent reçoit la tâche, les instructions, `rhai_pad` et les skills du sous-agent, outils natifs coupés, et sa réponse finale est le
      résultat de la délégation. Ses droits sont ceux des toolsets du sous-agent (lecture seule pour le validateur), tant que la
      coupure est effective (`OI-6`).
    - **Consequences:** release de `miryad-core` ; l'activité du sous-agent se suit comme celle d'un autre.
    - **Source:** user instruction, 2027-01-02 (validation par Claude en sous-agent) ; ASSUMPTION : outils natifs coupés

- **DEC-12 - opencode est pris en charge, et la coupure est propre à chaque agent** (2027-01-02)
    - **Decision:** Claude et opencode sont pris en charge. La coupure des outils natifs se règle par agent : options `_meta` pour Claude, règles
      `permissions` pour opencode (moyen d'injection à vérifier par un essai). Remplace la limite « Claude seul » de `DEC-5`.
    - **Alternatives:** refuser un agent dont la coupure n'est pas vérifiée (écarté : aucune limite posée à vibe).
    - **Source:** user instruction, 2027-01-02

## Essai réalisé

2026-12-27, sandbox de l'instance de test, `@agentclientprotocol/claude-agent-acp` 0.120.1, ACP version 1 :

- Un serveur MCP en stdio passé à `session/new` est appelé par l'agent (`DEC-2` vérifié pour Claude).
- La session démarre en mode `auto` ; aucune `session/request_permission` pour une écriture et deux commandes.
- L'agent annonce `loadSession`, les images dans les invites et remonte l'usage en jetons.
- Il envoie des notifications propres à l'adaptateur (`_auth/status_update`, `quota/status_update`) : le client les ignore sans répondre.
- Avec `tools: []`, le modèle ne déclare que l'outil MCP. Le prompt système reste celui de Claude Code et mentionne encore des outils absents ; son
  remplacement n'est pas essayé. `strictMcpConfig`, `settingSources: []` et `skills: []` écartent les réglages personnels et ceux du projet.
- Vibe, opencode et codex ne sont pas essayés.

2027-01-02, vibe 3.2.10 :

- Le serveur MCP de `session/new` est découvert (`rhai_pad`), mais ses outils ne sont appelables que depuis l'outil de code de vibe, pas
  directement par le modèle ; aucun réglage par ACP (`mistralai/mistral-vibe#2037`, ouvert).
- `_meta.claudeCode` est ignoré : les outils natifs restent.
- Aucune limite n'est posée à vibe : ces deux comportements sont des problèmes connus, documentés (`OI-6`).

2027-01-02, opencode 2.7.0 (essai de l'utilisateur) :

- ACP fonctionne et le modèle voit `rhai_pad` ; les outils internes restent actifs, faute de réglage envoyé par vanyline.
- D'après la documentation d'opencode 2.x, non essayé : des règles `permissions` « tout refuser » puis « autoriser `vanyline_*` » ne
  laissent que les outils du serveur MCP.

## Réalisation SpecDD

Specs à écrire après le spike : sandbox (lancement du processus, route du relais, pont MCP), `app` (client ACP, stockage de
la transcription, déclarations d'agents, exposition du `rhai_pad`), `packages/ui` et `frontend` (choix de l'agent, rendu).

- **DEC-5 - La 0.2.0 ne prend en charge que Claude** (2026-12-31)
    - **Decision:** seul le modèle Claude est proposé et vérifié ; vibe, opencode, codex et la commande libre sont reportés.
      L'essai du 2026-12-27 tient lieu de spike : les besoins amont (`lymaille`, `miryad-core`) se spécifient sur lui.
    - **Consequences:** `FR-2` (modèles préremplis) et `OI-1` se réduisent à Claude pour cette version.
    - **Source:** user instruction, 2026-12-31

## Ordre de réalisation

Dernier lot de la 0.2.0. Un spike est mené pendant les lots précédents : lancer un agent en stdio dans une sandbox, lui
brancher un MCP par le pont, relever les messages réels de claude, vibe, opencode et codex.

Source: user instruction, 2026-12-25 (dernier lot) ; ASSUMPTION : spike anticipé

## Acceptation et vérification

- **AC-1:** Un profil créé sur un agent déclaré répond dans le chat sans qu'aucun écran ne propose de choisir un agent.
- **AC-2:** Un client installé dans le home se lance ; aucun argument n'est interprété par un shell.
- **AC-3:** Une commande absente donne une erreur qui la nomme.
- **AC-4:** Un message du chat atteint l'agent et sa réponse s'affiche au fil de l'eau.
- **AC-5:** L'agent appelle une fonction d'un toolset du contexte par `rhai_pad` ; sans lien utilisateur↔Owner, l'appel est
  refusé.
- **AC-6:** Une écriture de fichier par l'agent ne demande rien et apparaît dans la transcription.
- **AC-7:** La session externe est retrouvée par le filtre de sa sandbox, puis supprimée.
- **AC-8:** Après rechargement de la page pendant un tour, la suite de la réponse arrive.
- **AC-9:** Un agent réglé sans outils natifs ne déclare que les outils de vanyline.
- **AC-10:** Sur l'écran d'un projet, un tel agent appelle une fonction du contexte du projet et n'a ni fichier ni commande.
- **AC-11:** L'agent externe liste les skills du contexte et lit le contenu de l'une d'elles.
- **AC-12:** Un agent de vanyline délègue à un sous-agent dont le profil désigne un agent externe et reçoit sa réponse.
- **AC-13:** Un tour d'agent externe qui se termine sans texte ni appel d'outil affiche un message qui le dit et renvoie aux journaux du client.

## Open Issues

- **OI-1:** Commandes exactes des modèles préremplis (adaptateur de claude et de codex, `vibe-acp`, `opencode acp`) :
  à vérifier au spike.
- **OI-2:** tranché par `DEC-6`.
- **OI-3:** tranché par `DEC-6`.
- **OI-5:** Exposer les skills par le pont et remplacer le prompt système par celui de l'agent de vanyline : à essayer avant `FR-12`. **TBD.**
- **OI-4:** Une sandbox sans toolchain node ou python ne peut pas exécuter la plupart des clients : avertir, ou tirer la
  toolchain ? **TBD.**
- **OI-6:** vibe, problème connu à documenter pour l'utilisateur : outils MCP appelables seulement depuis son outil de code
  (`mistralai/mistral-vibe#2037`) et outils natifs non coupés, y compris sous `DEC-9` et `DEC-11`.

## Références

- `dsd/app.md`, `dsd/app/sessions.md`, `dsd/sandbox.md`, `dsd/sandbox/threat-model.md`.
- <https://agentclientprotocol.com>
