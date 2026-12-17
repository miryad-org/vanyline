#!/usr/bin/env bash
# toolchains/node/test-toolchain-node.sh
# Vérification post-build de l'installation de `specdd` dans l'image toolchain
# node (Scenario `specdd_installe_dans_l_image_node` de toolchains/toolchains.sdd) :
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
# Mêmes conditions que test-toolchain-health.sh, celles du pod sandbox :
#   --read-only    rien ne peut être installé au runtime, la vérif porte donc
#                  sur le build.
#   -u 65534       nobody, comme le process sandbox.
#   --tmpfs /tmp   seul point d'écriture : HOME de npm.
#
# Succès = SPECDD_HELP_OK puis SPECDD_VERSION_OK imprimés, exit 0.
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