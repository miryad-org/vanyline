# Changelog

Format inspiré de [Keep a Changelog](https://keepachangelog.com/fr/1.1.0/). La section de la version taguée devient la
description de la release GitHub.

## [Unreleased]

## [0.2.0] - non publiée

### À faire à la mise à jour

- **Sous-agents** : un sous-agent délégué depuis une conversation peut désormais faire 200 appels au modèle et durer 1 h
  (8 et 480 s auparavant). La consommation de modèle peut augmenter.
- **URL des dépôts** : l'URL d'un projet se change désormais depuis vanyline, et elle fait foi. À la mise à jour, chaque
  projet déjà cloné reçoit un Job `seturl`, puis chaque rafraîchissement remet `origin` sur cette URL : un
  `git remote set-url` fait à la main dans un projet est annulé. Reporter d'abord l'URL voulue dans le projet.
- **Renouveler la session sans rechargement** (recommandé). La session n'est renouvelée en place que si le fournisseur OIDC
  rend un jeton de rafraîchissement :
  1. ajouter `offline_access` aux scopes du secret OIDC de l'Application (`scopes: openid,email,profile,offline_access`) ;
  2. autoriser ce scope sur le fournisseur (Authentik : ajouter au provider le property mapping `offline_access` fourni
     par défaut) ;
  3. redémarrer l'application, qui lit les scopes au démarrage.

  Exemple avec kuberest : `deploy/web/RestEndPoint_sso.yaml`. Sans ce réglage, rien ne casse : à l'expiration, on repasse
  par la connexion, puis on revient à la page quittée.
