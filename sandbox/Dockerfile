# sandbox/Dockerfile
# Build depuis la racine du repo :
#   podman build -f sandbox/Dockerfile -t vanyline-sandbox:dev .

# ── Stage 1 : chef ──────────────────────────────────────────────────────────
# ca-certificates + curl : `cargo chef cook` (étape 3) construit les dépendances de tout le
# workspace (pas juste vanyline-sandbox, même Cargo.lock partagé) — utoipa-swagger-ui (feature
# swagger-ui de miryad-core, activée côté app) télécharge les assets Swagger UI via curl à la
# compilation (son build.rs), absent de l'image rust de base.
FROM rust:1-slim-trixie AS chef
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*
RUN cargo install cargo-chef --locked
WORKDIR /app

# ── Stage 2 : planner ───────────────────────────────────────────────────────
FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

# ── Stage 3 : builder ──────────────────────────────────────────────────────
FROM chef AS builder
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release --recipe-path recipe.json -p vanyline-sandbox
COPY . .
RUN cargo build --release --locked -p vanyline-sandbox

# ── Stage 4 : runtime ──────────────────────────────────────────────────────
FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
        gcc g++ libc6-dev binutils make pkg-config \
        git curl vim ca-certificates \
        ripgrep fd-find jq procps less file tree patch diffutils \
        unzip openssh-client python3 tini \
    && rm -rf /var/lib/apt/lists/*
RUN ln -s /usr/bin/fdfind /usr/local/bin/fd
# FR-20 / AC-19 (dsd/sandbox/runtime.md) : répose PATH depuis VNL_TOOLCHAIN_PATH
# dans les shells de connexion (/etc/profile de Debian écrase PATH sans ça).
COPY --chmod=0644 sandbox/profile.d/vanyline.sh /etc/profile.d/vanyline.sh
# Prompt du terminal (sandbox/profile.d/prompt.sdd) : /etc/bash.bashrc est lu par
# les shells non-login du terminal comme par les shells de connexion.
# Le dossier d'abord : créé par le COPY, il prendrait le mode 0644 et ne serait pas traversable.
RUN mkdir -p -m 0755 /etc/vanyline
COPY --chmod=0644 sandbox/profile.d/prompt.sh /etc/vanyline/prompt.sh
RUN printf '\n. /etc/vanyline/prompt.sh\n' >> /etc/bash.bashrc
# Sans locale UTF-8, bash compte chaque octet d'un séparateur comme une colonne.
ENV LANG=C.UTF-8
COPY --from=builder /app/target/release/vanyline-sandbox /usr/local/bin/vanyline-sandbox
COPY --from=builder /app/target/release/vanyline-maint /usr/local/bin/vanyline-maint

# Non-root : le terminal utilisateur et le tool shell MCP héritent de l'UID
# du process serveur (aucun switch explicite dans le code Rust — PTY/tool
# shell spawnent avec l'UID courant). UID 1000, aligné sur
# project::SANDBOX_UID (controller/src/project.rs) — le pod pose en plus
# runAsUser/runAsNonRoot/fsGroup explicitement, ce USER est une défense en
# profondeur pour un usage hors K8s (ex. podman run).
#
# Nom "vanyline" et --home-dir /home/vanyline (pas --create-home — le vrai
# contenu est le PVC Owner monté à ce chemin au runtime, cf. HOME_MOUNT_PATH
# dans controller/src/owner.rs) : requis pour que le home de l'utilisateur
# Linux corresponde réellement au home monté du Owner, pas un
# /home/<nom-quelconque> sans rapport.
RUN useradd --uid 1000 --home-dir /home/vanyline --shell /bin/bash vanyline
USER vanyline

EXPOSE 3000 9090
ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/vanyline-sandbox"]
