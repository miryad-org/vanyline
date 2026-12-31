#!/usr/bin/env bash
# toolchains/node/test-toolchain-node.sh
# Vérification post-build de l'image toolchain node :
#
# Étape 1 — installation de `specdd` (Scenario `specdd_installe_dans_l_image_node`
# de toolchains/toolchains.sdd) :
#
#   - `specdd lint --help` réussit (exit 0) dans l'image : le binaire est posé
#     dans /usr/local/bin (préfixe npm global de cette image), sur le PATH de la
#     base — l'outil du preset `specdd-lint` est disponible sans installation au
#     runtime (volume K8s en lecture seule, process non-root) ;
#   - la version installée est celle épinglée par la ligne
#     `RUN npm install -g specdd@X.Y.Z` du Dockerfile (lue ici, jamais dupliquée).
#     La CLI `specdd` n'a PAS de flag `--version` : la version est lue dans le
#     package.json du paquet installé globalement — racine résolue par
#     `npm root -g` (préfixe npm dynamique, aucun chemin en dur comme
#     /usr/local/lib/node_modules), champ `version` lu par node lui-même.
#
# Étape 2 — `vnl-specdd-lsp` (Scenario `vnl-specdd-lsp dans l'image node` de
# toolchains/toolchains.sdd) : le binaire du crate sandbox (src/bin/specdd_lsp.rs),
# baké dans l'image par stage cargo multi-étapes — même procédé que
# `vnl-hadolint-lsp` dans toolchains/docker/Dockerfile. Handshake LSP stdio :
# `initialize` sur stdin → réponse portant ses capacités (+ son identité
# `serverInfo.name`), preuve retenue par le Scenario. C'est le binaire que le
# controller met dans `VNL_LSP_TOOLCHAINS` après `node`
# (controller/src/sandbox.sdd, tâche 0.2.0 LSP SpecDD).
#
# Mêmes conditions que test-toolchain-health.sh, celles du pod sandbox :
#   --read-only    rien ne peut être installé au runtime, la vérif porte donc
#                  sur le build.
#   -u 65534       nobody, comme le process sandbox.
#   --tmpfs /tmp   seul point d'écriture : HOME de npm, sorties des étapes.
#
# Succès = SPECDD_HELP_OK, SPECDD_VERSION_OK puis SPECDD_LSP_OK imprimés,
# exit 0.
#
# Usage : ./test-toolchain-node.sh [image]   (défaut : vanyline-toolchains-node:dev)
set -euo pipefail

image="${1:-vanyline-toolchains-node:dev}"
dockerfile="$(dirname "$0")/Dockerfile"

# Version épinglée : ligne `RUN npm install -g specdd@X.Y.Z`. `|| pin=""` :
# l'absence du Dockerfile doit tomber sur le contrôle PIN_MISSING ci-dessous,
# pas sur set -e.
pin="$(awk '/npm install -g specdd@/ {
    for (i = 1; i <= NF; i++) if ($i ~ /^specdd@/) {
        sub(/^specdd@/, "", $i)
        print $i
        exit
    }
}' "$dockerfile")" || pin=""
if [ -z "$pin" ]; then
    echo "PIN_MISSING: aucune version épinglée de specdd dans $dockerfile" >&2
    exit 1
fi

# Programme exécuté dans le conteneur par `sh -euc` (dash : pas de pipefail,
# étapes simples). Heredoc quoté ('SH') : aucun échappement à faire.
container_script="$(cat <<'SH'
export HOME=/tmp/home
mkdir -p "$HOME"
# specdd lint --help doit sortir 0 : le binaire est dans /usr/local/bin
# (préfixe npm global de l'image), sur le PATH de la base.
specdd lint --help > /dev/null
echo "SPECDD_HELP: exit 0"
# La CLI specdd n'a pas de flag --version : la version servie est celle du
# package installé globalement, lue via npm root -g (préfixe dynamique, rien
# d'en dur) puis le champ version de son package.json, par node lui-même.
root="$(npm root -g)"
v="$(node -p 'require(process.argv[1]).version' "$root/specdd/package.json")"
echo "SPECDD_VERSION: $v"
SH
)"

rc=0
out="$(podman run --rm --read-only --tmpfs /tmp:rw,mode=1777 -u 65534 "$image" \
    sh -euc "$container_script")" || rc=$?
printf '%s\n' "$out"
if [ "$rc" -ne 0 ]; then
    echo "PODMAN_RUN_FAIL: specdd lint --help ou lecture de version en échec, podman run exit $rc" >&2
    exit 1
fi

case "$out" in
    *"SPECDD_HELP: exit 0"*) echo SPECDD_HELP_OK ;;
    *)
        echo "SPECDD_HELP_FAIL: specdd lint --help n'a pas sort 0 dans l'image" >&2
        exit 1
        ;;
esac

case "$out" in
    *"SPECDD_VERSION: $pin"*) echo SPECDD_VERSION_OK ;;
    *)
        echo "SPECDD_VERSION_FAIL: version épinglée $pin absente de la sortie ($out)" >&2
        exit 1
        ;;
esac

# ── Étape 2 : vnl-specdd-lsp (Scenario `vnl-specdd-lsp dans l'image node`) ──
# Handshake LSP stdio — la preuve du Scenario : `initialize` sur stdin, le
# serveur répond ses capacités. Trames `Content-Length` et drapeaux (`timeout`,
# sleep qui maintient le pipe ouvert le temps de la réponse) : même motif que
# l'étape 3 de test-toolchain-docker.sh (vnl-hadolint-lsp). Le grep porte
# aussi sur `serverInfo.name` — identité du serveur, pas n'importe quel
# `"capabilities"` d'un tiers. La racine du serveur est le cwd ; `initialize`
# ne lit ni spec ni CLI `specdd` (diagnostics en tâche de fond, jamais au
# handshake).
lsp_script="$(cat <<'SH'
export HOME=/tmp/home
mkdir -p "$HOME"
init='{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}'
{ printf 'Content-Length: %d\r\n\r\n%s' "${#init}" "$init"
  sleep 2
} | timeout 20 /usr/local/bin/vnl-specdd-lsp > /tmp/lsp.out 2>/tmp/lsp.err
grep -q '"capabilities"' /tmp/lsp.out
grep -q '"name":"vnl-specdd-lsp"' /tmp/lsp.out
echo SPECDD_LSP_OK
SH
)"

rc=0
out="$(podman run --rm --read-only --tmpfs /tmp:rw,mode=1777 -u 65534 "$image" \
    sh -euc "$lsp_script")" || rc=$?
printf '%s\n' "$out"
if [ "$rc" -ne 0 ]; then
    echo "PODMAN_RUN_FAIL: vnl-specdd-lsp absent de l'image ou initialize sans réponse, podman run exit $rc" >&2
    exit 1
fi

case "$out" in
    *"SPECDD_LSP_OK"*) echo SPECDD_LSP_OK ;;
    *)
        echo "SPECDD_LSP_FAIL: vnl-specdd-lsp n'a pas répondu ses capacités à initialize" >&2
        exit 1
        ;;
esac