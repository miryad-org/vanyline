# toolchains/node/Dockerfile
# Image toolchain "node" (js/ts) — même base que l'ancien défaut de
# TOOLCHAIN_IMAGE_NODE (docker.io/library/node:trixie-slim), avec
# typescript-language-server ajouté au build (théia-ide, actif — vérifié
# 2026-08-20), la CLI `specdd` et le wrapper vnl-specdd-lsp (stage cargo
# multi-étapes, même procédé que vnl-hadolint-lsp dans l'image docker).
# `npm install -g` pose ses binaires dans /usr/local/bin sur cette image
# (préfixe npm par défaut) — pas de symlink nécessaire, contrairement à
# rust-analyzer/rustup.
#
# Ordre des stages (tâche 0.2.0 « image node », toolchains/toolchains.sdd) :
# le stage qui compile le wrapper (cargo) vient AVANT le stage node, qui
# reste le DERNIER FROM (l'image produite) — modèle toolchains/docker/
# Dockerfile ; chaque COPY --from désigne un stage antérieur. Ordre vérifié
# par la garde textuelle (étape 0) de ./test-toolchain-node.sh.
#
# Note : mcr.microsoft.com/devcontainers/typescript-node a été envisagée puis
# écartée — vérifié en lisant son Dockerfile réel, elle ne contient PAS le
# LSP (seulement typescript/eslint/tslint-to-eslint-config).
#
# Build depuis la racine du repo :
#   podman build -f toolchains/node/Dockerfile -t vanyline-toolchains-node:dev .
#
# Publiée avec le même tag que app/sandbox/controller (cf.
# .github/workflows/release.yml).

# ── Stage 1 : wrapper (build cargo) ─────────────────────────────────────────────
# vnl-specdd-lsp : binaire du crate sandbox (src/bin/specdd_lsp.rs), baké dans
# l'image toolchain node par copie multi-stage — même procédé que
# vnl-hadolint-lsp dans toolchains/docker/Dockerfile. Le controller le pointe
# dans VNL_LSP_TOOLCHAINS après `node` (controller/src/sandbox.sdd, tâche
# 0.2.0 LSP SpecDD) : /toolchains/node-lsp/usr/local/bin/vnl-specdd-lsp.
# Pas de cargo-chef, contrairement à sandbox/Dockerfile : build unique par
# release, la simplicité prime (même motif que le docker).
# Contrainte de cohérence glibc : compilé sur rust:1-slim-trixie, exécuté dans
# le pod sandbox (debian:trixie-slim) via le volume — même famille trixie,
# même loader (règle AGENTS.md).
# Build depuis la racine du repo (contexte `.` — cf. release.yml, composant
# toolchains-node) : `COPY . .` emporte le workspace complet.
FROM docker.io/library/rust:1-slim-trixie AS wrapper
WORKDIR /app
COPY . .
RUN cargo build --release --locked -p vanyline-sandbox --bin vnl-specdd-lsp

# ── Stage 2 : final (image produite — dernier FROM) ───────────────────────────
FROM docker.io/library/node:trixie-slim

# Version épinglée au patch (DL3016 hadolint, tooling.sdd « Dockerfiles :
# hadolint » — bump = modifier cette ligne).
RUN npm install -g typescript-language-server@6.1.0 typescript@7.1.2

# Volar v3 (mode hybride, feature vue-lsp) : @vue/typescript-plugin = plugin
# chargé par typescript-language-server (aux tsserver-forward du composite
# node+vue) ; @vue/language-server = serveur .vue (primaire du composite).
# Épinglés au patch (décision 2026-09-06 — churn Volar) ; les faire avancer =
# modifier ces lignes. typescript/typescript-language-server sont épinglés au
# patch aussi (DL3016 hadolint, cf. le RUN npm ci-dessus — hors périmètre
# vue-lsp).
#
# --install-links est OBLIGATOIRE sur @vue/language-server : sans lui npm
# hoiste @vue/typescript-plugin au top-level global (version de dépendance
# exactement égale) et le sous-répertoire
# /usr/local/lib/node_modules/@vue/language-server/node_modules/@vue/typescript-plugin
# n'existe pas — or le preset composite du controller référence le plugin par
# `location: /toolchains/node-lsp/usr/local/lib/node_modules/@vue/language-server`
# (montage de la MÊME image en volume `/toolchains/node-lsp`) et la résolution
# tsserver d'un plugin passe par `<location>/node_modules/<name>` — layout
# vérifié sur l'image construite (risque n° 3 du design, itérage 2).
RUN npm install -g @vue/typescript-plugin@3.3.11
RUN npm install -g --install-links @vue/language-server@3.3.11

# SpecDD (méthode SpecDD + DSD, dsd/app/planning.md#P-1/DEC-3) : la CLI `specdd`
# valide les specs `.sdd` des dépôts (preset `specdd-lint` de vanyline-health,
# health/src/checks.sdd). Version épinglée — la faire avancer = modifier cette
# ligne. `npm install -g` la pose dans /usr/local/bin (préfixe npm de l'image).
RUN npm install -g specdd@1.2.0

# ── Finalisation : copie du wrapper ───────────────────────────────────────────
# Posé dans /usr/local/bin comme vnl-hadolint-lsp dans l'image docker — le
# smoke de cette copie est l'étape 2 de ./test-toolchain-node.sh (Scenario
# `vnl-specdd-lsp dans l'image node`, toolchains/toolchains.sdd).
COPY --from=wrapper /app/target/release/vnl-specdd-lsp /usr/local/bin/vnl-specdd-lsp
