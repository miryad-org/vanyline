# Retours du test alpha.15 (2026-12-18) — à traiter dans alpha.16 avec ceux d'alpha.14

Demande : TOUT corriger pour la prochaine alpha, y compris les retours de [[retours-test-alpha14-2026-12-18]].

1. `cargo clippy` en sandbox : `c++` introuvable (image de base sans g++) → corrigé dans le Dockerfile (`9af05ae`), à déployer (tag).
   Le « fatal: not a git repository » est du bruit (build.rs d'un crate du registre).
2. Terminal VS Code : PATH différent de celui du terminal de l'IDE. Hypothèse : le serveur VS Code résout l'env par un
   shell de connexion (`bash -l`) et `/etc/profile` de Debian réinitialise PATH, perdant l'injection de toolchains
   (cf. `bash -lc` observé). À vérifier dans le pod avant de trancher.
3. Chat LLM : messages du modèle qui restent en haut (mise en page / défilement) — à reproduire.
4. Reprise d'une session LLM : affichage différent d'avant la reprise (chemin de relecture ≠ chemin streaming).
5. Le LLM n'a aucun skill décrivant ses actions possibles → module `domain` + skill `vanyline-domain` + registre de config.
Constat de l'utilisateur : « très très loin du compte ».
