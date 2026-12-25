#!/usr/bin/env bash
# toolchains/python/test-toolchain-python.sh
# Vérification post-build de l'image toolchain python (feature python-support).
#
# Le pod sandbox monte cette image en volumes `volumes[].image` séparés
# (/toolchains/python et /toolchains/python-lsp) et le composite du controller
# lance pyright-langserver + vnl-ruff-lsp — ce dernier spawn `ruff` — depuis
# /usr/local/bin de l'image. Ce script vérifie l'IMAGE construite (exécuté sur
# l'hôte via podman, jamais la machine hôte) :
#
#   1. LAYOUT_OK              : les quatre binaires présents et exécutables
#                               (node y compris — pyright-langserver est un
#                               script node au shebang `#!/usr/bin/env node`).
#   2. VERSIONS_RO_NOROOT_OK  : le montage read-only non-root du pod rejoué
#                               (gabarit toolchains/rust/test-toolchain.sh) —
#                               python 3.14.x, ruff 0.16.6 (épinglé au build),
#                               node DÉMARRE avec libatomic1 (risque 1 du
#                               design : la base python ne l'embarque pas).
#   3. PYRIGHT_SMOKE_OK       : handshake LSP complet sur pyright-langserver
#                               --stdio (initialize → capabilities → shutdown
#                               → exit) — exactement la façon dont le
#                               composite du controller lance ce serveur.
#   4. RUFF_WRAPPER_SMOKE_OK  : vnl-ruff-lsp en bout-en-bouche avec le VRAI
#                               ruff de l'image (handshake, didOpen,
#                               publishDiagnostics, code F401 réel, source
#                               "ruff", severity 1 (ruff pose "error" sur
#                               F401, relayée), codeDescription —
#                               conversion de la tâche 02). Le stdin du
#                               wrapper est maintenu ouvert ~4 s (printf +
#                               sleep dans le pipe) : le wrapper ne publie
#                               qu'après le lint et rend la main à EOF — un
#                               printf seul fermerait le pipe trop tôt.
#   5. RUFF_CONFIG_OK         : le pyproject.toml du cwd est respecté SANS
#                               interpolation : même scène depuis /work avec
#                               extend-ignore = ["F401", "I001"] (les DEUX
#                               règles que ruff émet réellement sur ce
#                               document de smoke, trace 0.16.6 vérifiée)
#                               ⟹ publishDiagnostics présente, diagnostics
#                               vidés.
#   6. ANSIBLE_VOLUME_OK      : Scenario ansible_depuis_le_volume
#                               (toolchains/toolchains.sdd) — l'image montée en
#                               LECTURE SEULE sur /toolchains/python d'une base
#                               debian:trixie-slim, non-root, HOME tmpfs, avec
#                               le PATH et le LD_LIBRARY_PATH du preset python
#                               du controller ; ansible et ansible-lint
#                               impriment les versions épinglées (lues dans le
#                               Dockerfile, jamais dupliquées ici) et
#                               ansible-language-server répond à initialize.
#
# Chaque étape dans `podman run --rm [-w /] [-i] image sh -euc '…'` (le `-i`
# branche l'entrée stdin pour les étapes LSP). Heredocs QUOTÉS ('SH') : les
# programmes embarquent eux-mêmes des single quotes (printf des trames LSP) —
# transmis littéralement, zéro échappement imbriqué (même motif que
# toolchains/docker/test-toolchain-docker.sh ; dash côté Debian, pas de
# pipefail — étapes simples et ordonnées).
#
# Usage : ./test-toolchain-python.sh [image]   (défaut : vanyline-toolchains-python:dev)
set -euo pipefail

image="${1:-vanyline-toolchains-python:dev}"

# ── 1. LAYOUT_OK ─────────────────────────────────────────────────────────────
layout_script="$(cat <<'SH'
test -x /usr/local/bin/node
test -x /usr/local/bin/pyright-langserver
test -x /usr/local/bin/ruff
test -x /usr/local/bin/vnl-ruff-lsp
echo LAYOUT_OK
SH
)"
podman run --rm -w / -i "$image" sh -euc "$layout_script"

# ── 2. VERSIONS_RO_NOROOT_OK ─────────────────────────────────────────────────
# Rejoue les conditions réelles du pod : --read-only (EROFS sur les volumes
# comme en K8s), -u 65534 (nobody, comme le process sandbox), --tmpfs /tmp
# seul point d'écriture (gabarit toolchains/rust/test-toolchain.sh:46).
# node --version sans grep volontaire : c'est la preuve que le binaire DÉMARRE
# (libatomic1 résolu) — un ldd ne prouve pas l'exécution, et la version de
# node est flottante (base node:trixie-slim).
# Pas d'assert `pyright-langserver --version` : le drapeau --version
# n'EXISTE PAS sur ce paquet — vérifié empiriquement 2026-09-07 sur l'image
# construite : exit 1, « Connection input stream is not set. Use arguments of
# createConnection or set command line parameters: '--node-ipc', '--stdio' or
# '--socket={number}' » levé par vscode-languageserver, le CLI ne connaît que
# les flags de transport (classe exacte du bug docker-langserver documenté
# dans toolchains/docker/test-toolchain-docker.sh). Repli documenté : la
# preuve du vrai contrat client est PYRIGHT_SMOKE_OK (étape 3, handshake LSP
# complet), exactement la façon dont le composite du controller lance ce
# serveur — plus fort qu'un flag de version.
versions_script="$(cat <<'SH'
python3 --version | grep -q '3\.14\.'
ruff --version | grep -q '0\.16\.6'
node --version
echo VERSIONS_RO_NOROOT_OK
SH
)"
podman run --rm --read-only --tmpfs /tmp:rw,mode=1777 -u 65534 "$image" \
    sh -euc "$versions_script"

# ── 3. PYRIGHT_SMOKE_OK ──────────────────────────────────────────────────────
# Le vrai contrat client, handshake LSP complet sur stdio (initialize →
# réponse capabilities → initialized → shutdown → exit) — exactement la façon
# dont le composite du controller lance ce serveur.
# Params initialize COMPLETS (même constat que docker-langserver : avec
# params:{} le serveur peut ne pas répondre — capabilities:{} suffit mais on
# envoie le minimum complet). Root/rw ici, contrairement à l'étape 2 : pyright
# peut toucher son cache ; en pod c'est l'espace writable du container.
# sleep 3 AUSSI entre shutdown et exit (gabarit docker : les deux d'un bloc) :
# vérifié empiriquement 2026-09-07 sur l'image construite, pyright rend la
# main sur exit sans flusher la réponse à shutdown quand les deux trames
# partent d'un bloc — la réponse "id":2,"result":null manque alors. Le bon
# rythme client LSP est précisément celui-ci : attendre la réponse de shutdown
# avant d'envoyer exit (même cadence que le composite du controller).
pyright_script="$(cat <<'SH'
init='{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"processId":null,"rootUri":null,"capabilities":{}}}'
opened='{"jsonrpc":"2.0","method":"initialized","params":{}}'
shutdown='{"jsonrpc":"2.0","id":2,"method":"shutdown"}'
exitn='{"jsonrpc":"2.0","method":"exit"}'
{ printf 'Content-Length: %d\r\n\r\n%s' "${#init}" "$init"
  printf 'Content-Length: %d\r\n\r\n%s' "${#opened}" "$opened"
  sleep 3
  printf 'Content-Length: %d\r\n\r\n%s' "${#shutdown}" "$shutdown"
  sleep 3
  printf 'Content-Length: %d\r\n\r\n%s' "${#exitn}" "$exitn"
  sleep 3
} | timeout 30 pyright-langserver --stdio > /tmp/pyright.out 2>/tmp/pyright.err
grep -q '"capabilities"' /tmp/pyright.out
grep -q '"id":2,"result":null' /tmp/pyright.out
echo PYRIGHT_SMOKE_OK
SH
)"
podman run --rm -w / -i "$image" sh -euc "$pyright_script"

# ── 4. RUFF_WRAPPER_SMOKE_OK ─────────────────────────────────────────────────
# Scène LSP : initialize (requête → capacités minimales du wrapper),
# initialized, didOpen d'un document python à problème
# (`import os\nprint(1)\n` ⟹ F401, trace ruff 0.16.6 vérifiée — la présence
# attendue de I001 en plus n'est pas assertée ici, l'étape 5 l'ignore par
# config). Le groupe { printf…; sleep 4; } EST l'entrée stdin du wrapper : le
# pipe ne se ferme qu'après le sleep, le lint (didOpen → ruff →
# publishDiagnostics) a le temps de publier.
# `codeDescription":{"href":"…unused-import"}` : l'URL réelle du F401 rendue
# par ruff 0.16.6, relayée verbatim par la conversion (tâche 02) ; severity 1
# (Error) = ruff 0.16.6 pose `"severity":"error"` sur F401, relayée par
# `ruff_severity` (décision 2026-09-08 — Warning n'est que le repli).
ruff_smoke_script="$(cat <<'SH'
init='{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}'
opened='{"jsonrpc":"2.0","method":"initialized","params":{}}'
doc='{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///p/main.py","languageId":"python","version":1,"text":"import os\nprint(1)\n"}}}'
{ printf 'Content-Length: %d\r\n\r\n%s' "${#init}" "$init"
  printf 'Content-Length: %d\r\n\r\n%s' "${#opened}" "$opened"
  printf 'Content-Length: %d\r\n\r\n%s' "${#doc}" "$doc"
  sleep 4
} | timeout 20 /usr/local/bin/vnl-ruff-lsp > /tmp/lsp.out 2>/tmp/lsp.err
grep -q publishDiagnostics /tmp/lsp.out
grep -q F401 /tmp/lsp.out
grep -q '"source":"ruff"' /tmp/lsp.out
grep -q '"severity":1' /tmp/lsp.out
grep -q '"codeDescription":{"href":"https://docs.astral.sh/ruff/rules/unused-import"}' /tmp/lsp.out
echo RUFF_WRAPPER_SMOKE_OK
SH
)"
podman run --rm -w / -i "$image" sh -euc "$ruff_smoke_script"

# ── 5. RUFF_CONFIG_OK ────────────────────────────────────────────────────────
# Même scène avec le cwd posé à /work, où un pyproject.toml étend l'ignore
# aux DEUX règles que la trace réelle de ruff 0.16.6 émet sur ce document
# (F401 + I001 — vérifiée, aucune autre ne fire) : ruff lit le config du cwd
# HÉRITÉ du wrapper (aucune interpolation — l'URI file:///p/main.py est
# fictif, c'est bien le cwd qui décide). Le wrapper publie alors
# diagnostics:[] : preuve croisée que la notification vient du lint réel et
# non d'un code en dur.
# Négation en `if grep … exit 1` et non `! grep` : sous dash, errexit est
# ignoré pour un pipeline commençant par `!` (POSIX, vérifié : `sh -euc
# '! true; echo REACHED'` rend REACHED/0) — la forme if est la seule qui rende
# l'absence de l'item réellement obligatoire. Un item résiduel ici = à
# diagnostiquer (quelle règle, pourquoi), PAS à absorber en élargissant
# extend-ignore.
# Pas de `-w /work` ici, contrairement aux autres étapes : podman valide le
# workdir AU DÉMARRAGE du conteneur (« workdir "/work" does not exist »,
# vérifié podman 5.4.2) alors que /work est créé par le programme lui-même ;
# le `cd /work` ci-dessous pose le cwd du wrapper — c'est CE cwd que ruff
# herite et scanne, sémantique identique.
ruff_config_script="$(cat <<'SH'
mkdir -p /work
printf '[tool.ruff.lint]\nextend-ignore = ["F401", "I001"]\n' > /work/pyproject.toml
cd /work
init='{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}'
opened='{"jsonrpc":"2.0","method":"initialized","params":{}}'
doc='{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///p/main.py","languageId":"python","version":1,"text":"import os\nprint(1)\n"}}}'
{ printf 'Content-Length: %d\r\n\r\n%s' "${#init}" "$init"
  printf 'Content-Length: %d\r\n\r\n%s' "${#opened}" "$opened"
  printf 'Content-Length: %d\r\n\r\n%s' "${#doc}" "$doc"
  sleep 4
} | timeout 20 /usr/local/bin/vnl-ruff-lsp > /tmp/lsp.out 2>/tmp/lsp.err
grep -q '"capabilities"' /tmp/lsp.out
grep -q publishDiagnostics /tmp/lsp.out
grep -q '"diagnostics":\[\]' /tmp/lsp.out
if grep -qE 'F401|I001' /tmp/lsp.out; then
  echo "RUFF_CONFIG_FAIL : item résiduel publié malgré /work/pyproject.toml" >&2
  cat /tmp/lsp.out >&2
  exit 1
fi
echo RUFF_CONFIG_OK
SH
)"
podman run --rm -w / -i "$image" sh -euc "$ruff_config_script"

# ── 6. ANSIBLE_VOLUME_OK ─────────────────────────────────────────────────────
# Scenario ansible_depuis_le_volume (toolchains/toolchains.sdd, FR-3 de
# dsd/sandbox/ansible.md) : l'image montée en LECTURE SEULE sur
# /toolchains/python d'une base debian:trixie-slim SANS paquet ajouté,
# utilisateur non root, HOME sur le tmpfs, avec le PATH et le
# LD_LIBRARY_PATH du preset python du controller (`toolchain_preset`,
# controller/src/sandbox.rs, {root} = /toolchains/python) — même gabarit de
# montage `--mount type=image` que test-toolchain-vscode.sh.
#
# Ce que l'étape prouve, dans l'ordre :
#   - `ansible --version` et `ansible-lint --version` sortent 0 et impriment
#     les versions épinglées du Dockerfile (lues ici, jamais dupliquées —
#     motif du pin CODE_SERVER de test-toolchain-vscode.sh) ; les shebangs
#     des scripts d'entrée pip sont relocalisables (`#!/usr/bin/env
#     python3`, exigence toolchains.sdd) : sous ce montage /usr/local/bin
#     n'existe PAS, seul le PATH du preset y résout.
#   - `ansible-language-server --stdio` répond à initialize (handshake LSP,
#     même rythme que PYRIGHT_SMOKE_OK : attendre la réponse avant
#     shutdown/exit) — le node de l'image (copié dans /usr/local/bin, donc
#     sous /toolchains/python/usr/local/bin) l'exécute via son shebang
#     `#!/usr/bin/env node`.
#
# Le PATH du conteneur COMMENCE par les segments du preset python
# (`{root}/usr/local/bin:/home/vanyline/.local/bin`) — c'est EUX qu'on
# vérifie : ansible, ansible-lint, ansible-language-server et node doivent
# tous résoudre depuis le volume — suivi des chemins système
# (/usr/local/sbin:…:/bin) pour l'harnais du test lui-même (sh, grep,
# timeout, sleep) : dans le pod le preset est le seul PATH posé
# (aggregate_toolchain_env), mais debian:trixie-slim n'embarque ni grep ni
# timeout et le scenario les utilise via le shell.
dockerfile="$(dirname "$0")/Dockerfile"
pin_core="$(sed -nE 's/.*ansible-core==([0-9.]+).*/\1/p' "$dockerfile" | head -n1)" || pin_core=""
pin_lint="$(sed -nE 's/.*ansible-lint==([0-9.]+).*/\1/p' "$dockerfile" | head -n1)" || pin_lint=""
if [ -z "$pin_core" ] || [ -z "$pin_lint" ]; then
    echo "PIN_MISSING: versions ansible-core/ansible-lint absentes de $dockerfile" >&2
    exit 1
fi

root="/toolchains/python"
ansible_script="$(cat <<'SH'
export HOME=/tmp/home
mkdir -p "$HOME"
ansible --version
ansible-lint --version
init='{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"processId":null,"rootUri":null,"capabilities":{}}}'
shutdown='{"jsonrpc":"2.0","id":2,"method":"shutdown"}'
exitn='{"jsonrpc":"2.0","method":"exit"}'
{ printf 'Content-Length: %d\r\n\r\n%s' "${#init}" "$init"
  sleep 5
  printf 'Content-Length: %d\r\n\r\n%s' "${#shutdown}" "$shutdown"
  sleep 5
  printf 'Content-Length: %d\r\n\r\n%s' "${#exitn}" "$exitn"
  sleep 5
} | timeout 90 ansible-language-server --stdio > /tmp/als.out 2>/tmp/als.err
grep -q '"capabilities"' /tmp/als.out
echo ANSIBLE_VOLUME_OK
SH
)"

rc=0
out="$(podman run --rm --read-only --tmpfs /tmp:rw,mode=1777 -u 65534 \
    --mount "type=image,src=$image,destination=$root" \
    -e "PATH=$root/usr/local/bin:/home/vanyline/.local/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin" \
    -e "LD_LIBRARY_PATH=$root/usr/lib/x86_64-linux-gnu:$root/usr/lib/aarch64-linux-gnu:$root/usr/local/lib" \
    docker.io/library/debian:trixie-slim sh -euc "$ansible_script")" || rc=$?
printf '%s\n' "$out"
if [ "$rc" -ne 0 ]; then
    echo "PODMAN_RUN_FAIL: scenario ansible_depuis_le_volume, podman run exit $rc" >&2
    exit 1
fi

# Versions épinglées attendues dans la sortie (format vérifié sur l'image
# construite : « ansible [core X.Y.Z] » pour ansible --version,
# « ansible-lint X.Y.Z … » pour ansible-lint --version).
case "$out" in
    *"core $pin_core"*) : ;;
    *)
        echo "ANSIBLE_CORE_VERSION_FAIL: « core $pin_core » absent de ansible --version" >&2
        exit 1
        ;;
esac
case "$out" in
    *"$pin_lint"*) : ;;
    *)
        echo "ANSIBLE_LINT_VERSION_FAIL: $pin_lint absent de ansible-lint --version" >&2
        exit 1
        ;;
esac
echo ANSIBLE_VOLUME_ALL_OK
