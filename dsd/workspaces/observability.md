# Solution Design: Observabilité et consommation (Prometheus)

## Résumé

La Solution `workspaces/observability` fait entrer vanyline dans une pile Prometheus ou Mimir : le controller, `app` et les
sandboxes exportent leurs métriques, et `app` interroge en retour la pile pour montrer à l'utilisateur la consommation de
ses sandboxes et l'espace de son home et de ses projets. La consultation est facultative : sans adresse configurée, rien
ne change.

## Problème et objectif

L'utilisateur ne voit ni ce que consomment ses sandboxes ni ce qu'occupent ses volumes, et l'exploitant n'a aucune
métrique du controller ou d'`app`. Seule la sandbox expose `/metrics` (compteurs HTTP), et rien ne le collecte.

## Périmètre et non-objectifs

Couvert : les exporteurs (controller, `app`, sandbox), la déclaration de leur collecte, le routage des namespaces d'Owner
vers le bon tenant, la configuration et les requêtes d'`app` vers Prometheus, l'affichage.

Hors périmètre : l'installation de Prometheus, Mimir ou kube-state-metrics ; les alertes et les règles d'enregistrement ;
les tableaux Grafana ; les métriques des jobs de workflow, des outils MCP et de l'usage de l'éditeur.

Source: user instruction, 2026-12-25

## Contexte applicable du domaine

- `workspaces#BR-1` : un Owner correspond à un namespace `<app-ns>-<owner>`.
- `sandbox#BR-4` : le port d'exploitation est sans authentification et n'est jamais publié (amendé, voir `DEC-3`).
- `app#CON-2` et `app#BR-4` : le navigateur ne reçoit que des données filtrées par `app`.

## Contraintes

- **CON-1:** Le tenant Mimir d'une installation peut ne recevoir que les namespaces qu'une règle de collecte retient. Sur
  l'installation de référence, les namespaces d'Owner, sans label `vynil.solidite.fr/tenant`, n'entrent pas dans le tenant
  de leur application.
    - **Source:** configuration Alloy du cluster de Rennes, relevée le 2026-12-25 ; user instruction, 2026-12-25
- **CON-2:** `kubelet_volume_stats_*` n'existe que pour les pilotes de stockage qui le fournissent ; `local-path` n'en
  donne aucune série.
    - **Source:** relevé du 2026-12-25 sur les clusters DevStation et Rennes
- **CON-3:** CPU et mémoire viennent de cAdvisor, collecté par la pile du cluster : vanyline n'exporte rien pour eux.
    - **Source:** ASSUMPTION : pile de supervision Kubernetes usuelle

## Exigences fonctionnelles

### Exporteurs

- **FR-1 - MUST:** Le controller exporte, sur un port d'exploitation, le nombre de réconciliations par type de ressource et
  par issue, et leur durée.
    - **Source:** user instruction, 2026-12-25
    - **Verified by:** `AC-1`
- **FR-2 - MUST:** `app` exporte, sur un port d'exploitation distinct du port servi aux utilisateurs : les utilisateurs
  connus et actifs, les sessions LLM en cours, les runs de workflow (en cours, terminés par issue). La durée des runs n'est pas exportée : l'événement de
  fin de run de miryad-core 0.9 ne la porte pas.
    - **Source:** user instruction, 2026-12-25
    - **Verified by:** `AC-2`
- **FR-3 - MUST:** Un utilisateur est actif s'il a fait au moins une requête authentifiée dans les dernières 24 heures. La
  date de dernière activité est conservée en base (migration additive) : un redémarrage ne remet pas le compte à zéro.
    - **Source:** ASSUMPTION : définition proposée le 2026-12-25, non contestée
    - **Verified by:** `AC-2`
- **FR-4 - MUST:** Une session en cours est une session dont un tour est actif, agent externe compris (`app/acp`).
    - **Source:** ASSUMPTION
- **FR-5 - MUST:** La sandbox exporte, en plus de ses compteurs HTTP : l'occupation du home, de son worktree, du dépôt
  et des caches du projet (pas de capacité : `app` la lit dans la demande du PVC),
  et la santé du code (nombre et durée des calculs, dernier résultat : diagnostics et couverture par langage).
    - **Source:** user instruction, 2026-12-25
    - **Verified by:** `AC-3`
- **FR-6 - MUST:** La mesure d'occupation est périodique, hors du traitement des requêtes. Le workspace monté sous le home
  est exclu par son chemin (sur `local-path`, même périphérique). Période par défaut : 15 minutes, configurable.
    - **Source:** `FR-5` ; ASSUMPTION : période
- **FR-7 - MUST NOT:** Une métrique ne porte aucune identité d'utilisateur, aucun contenu de session, aucun chemin de
  fichier ni message de diagnostic.
    - **Source:** ASSUMPTION : cardinalité et confidentialité
    - **Verified by:** `AC-2`, `AC-3`

### Collecte et routage

- **FR-8 - MUST:** Quand le controller reçoit son drapeau (ou variable d'environnement) de collecte, il crée dans chaque
  namespace d'Owner, à la création du namespace puis par réconciliation, un `ServiceMonitor` dont le sélecteur retient
  tous les Services de métriques de sandbox et eux seuls.
    - **Source:** user instruction, 2026-12-25
    - **Verified by:** `AC-4`
- **FR-9 - MUST:** Sous le même drapeau, il crée un `PodMonitor` pour le pod d'`app` de chaque Application.
    - **Source:** user instruction, 2026-12-25
    - **Verified by:** `AC-4`
- **FR-10 - MUST:** Chaque sandbox a un Service de métriques dédié, qui publie le seul port d'exploitation et qu'aucun
  Ingress ne référence.
    - **Source:** `FR-8` (`DEC-3`)
    - **Verified by:** `AC-4`
- **FR-11 - MUST:** Le controller recopie le label `vynil.solidite.fr/tenant` du namespace de l'Owner CR vers le namespace
  d'Owner qu'il gère, et l'y maintient, y compris sur les namespaces créés par une version antérieure. Sans ce label à la
  source, il n'ajoute rien.
    - **Source:** user instruction, 2026-12-25
    - **Verified by:** `AC-5`
- **FR-12 - MUST:** Sans le drapeau, ou sans les CRDs `monitoring.coreos.com`, le controller fonctionne comme avant ; le
  drapeau posé sans les CRDs est signalé par un message à identifiant unique, sans bloquer les autres réconciliations.
    - **Source:** `vanyline.sdd` (compatibilité des mises à jour)
    - **Verified by:** `AC-6`

La collecte du controller lui-même relève de son paquet de déploiement.

### Consultation par `app`

- **FR-13 - MUST:** `app` accepte en option une URL de requête Prometheus, un tenant (`X-Scope-OrgID`) et une
  authentification (basic ou bearer) lue d'un secret. Sans URL, aucune requête n'est faite et l'interface ne montre pas les
  métriques.
    - **Source:** user instruction, 2026-12-25
    - **Verified by:** `AC-7`
- **FR-14 - MUST:** `app` construit elle-même chaque requête PromQL à partir de l'identité de l'utilisateur et des noms
  d'entités qu'elle connaît ; aucune expression venue du navigateur, d'un agent ou d'un script de widget n'est transmise.
  Seules les ressources d'un Owner lié à l'utilisateur sont interrogées.
    - **Source:** `app#BR-4`
    - **Verified by:** `AC-8`
- **FR-15 - MUST:** L'utilisateur voit, pour chaque sandbox, la consommation CPU et mémoire dans le temps, et pour son home
  et ses projets l'espace occupé et la capacité.
    - **Source:** user instruction, 2026-12-25
    - **Verified by:** `AC-9`
- **FR-16 - MUST:** L'espace d'un volume vient de `kubelet_volume_stats` quand la série existe, sinon de la métrique de la
  sandbox : pour un projet, la somme des worktrees des sandboxes plus la mesure la plus récente du dépôt et des caches ;
  les worktrees sans sandbox active manquent, et l'interface le dit.
    - **Source:** user instruction, 2026-12-25
    - **Verified by:** `AC-10`
- **FR-17 - MUST:** Quand aucune sandbox ne tourne et que le kubelet ne fournit rien, l'interface montre la dernière mesure
  connue avec sa date, ou « indisponible » ; jamais zéro.
    - **Source:** `CON-2`
    - **Verified by:** `AC-10`
- **FR-18 - MUST:** Une pile injoignable ou lente n'empêche ni l'affichage des écrans ni leurs autres données.
    - **Source:** ASSUMPTION
    - **Verified by:** `AC-7`

## Décisions

- **DEC-1 - Mesure du disque : kubelet, sinon la sandbox**
    - **Alternatives:** kubelet seul (vide sur `local-path`) ; sandbox seule.
    - **Consequences:** deux chemins à tester ; la sandbox mesure même quand le kubelet suffit, faute de savoir ce que la
      pile collecte.
    - **Source:** user instruction, 2026-12-25
- **DEC-2 - `ServiceMonitor` pour les sandboxes, `PodMonitor` pour `app`, sous drapeau**
    - **Alternatives:** annotations `prometheus.io/*`.
    - **Consequences:** RBAC du controller étendu aux deux ressources ; rien sans les CRDs prometheus-operator.
    - **Source:** user instruction, 2026-12-25
- **DEC-3 - Un Service de métriques dédié, jamais publié**
    - **Context:** un `ServiceMonitor` sélectionne des Services ; le port d'exploitation n'en avait aucun.
    - **Decision:** amende la règle « ni Service ni Ingress » en « jamais d'Ingress, Service interne dédié aux métriques ».
      La NetworkPolicy existante du port d'exploitation reste la borne d'accès.
    - **Consequences:** `/metrics` devient découvrable dans le cluster ; il ne porte rien de sensible (`FR-7`).
    - **Source:** `FR-8`, user instruction, 2026-12-25
- **DEC-4 - Recopier le label de tenant plutôt qu'écrire une règle de collecte**
    - **Source:** user instruction, 2026-12-25

## Compatibilité

Mise à jour : les namespaces d'Owner existants reçoivent le label et les objets de collecte à la réconciliation ; les pods
de sandbox existants n'exportent les nouvelles métriques qu'après redémarrage, signalé par `workspaces#DEC-4`.

## Réalisation SpecDD

- `controller/src/main.sdd` (drapeau, port de métriques, RBAC), `namespace.sdd` (label, `ServiceMonitor`), `sandbox.sdd`
  (Service de métriques), `application.sdd` (`PodMonitor`, configuration Prometheus d'`app`), `crds/src/lib.sdd` (champ de
  l'Application pour la configuration Prometheus).
- `sandbox/src/telemetry.sdd`, `lib.sdd`, `health.sdd`, plus une spec neuve pour la mesure d'occupation.
- `app` : specs neuves pour l'exporteur, le client de requêtes et la route de consommation ; migration de la date
  d'activité.
- `frontend` : widgets de consommation.

## Acceptation et vérification

- **AC-1:** Après une réconciliation réussie et une en échec, `/metrics` du controller les compte séparément.
- **AC-2:** `/metrics` d'`app` répond sur le port d'exploitation, pas sur le port utilisateur ; aucun label ne porte une
  identité.
- **AC-3:** Une sandbox exporte l'occupation du home et du workspace, et la santé du code après un calcul.
- **AC-4:** Avec le drapeau, les cibles des sandboxes et d'`app` sont collectées ; aucun Ingress ne mène au port
  d'exploitation.
- **AC-5:** Un namespace d'Owner existant sans label le reçoit à la mise à jour.
- **AC-6:** Sans CRDs prometheus-operator, Owner, Project et Sandbox se créent comme avant.
- **AC-7:** Sans URL, aucun widget de consommation ; avec une URL injoignable, l'écran s'affiche et signale
  l'indisponibilité.
- **AC-8:** Un utilisateur ne peut obtenir aucune série d'un Owner auquel il n'est pas lié.
- **AC-9:** La page d'une sandbox montre CPU et mémoire sur la période.
- **AC-10:** Sur `local-path`, l'espace vient de la sandbox ; sandbox arrêtée, la dernière valeur est datée.

## Open Issues

- **OI-1:** Forme exacte de la configuration Prometheus sur la CR `Application`, et lecture du secret. **TBD** en spec.
- **OI-2:** Coût du parcours d'un gros workspace (`target/`, `node_modules/`) : à mesurer avant de figer la période.

## Références

- `dsd/workspaces.md`, `dsd/sandbox/access.md`, `dsd/app.md`, `vanyline.sdd`.
