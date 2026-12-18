# sandbox/profile.d/vanyline.sh — FR-20 / AC-19 de dsd/sandbox/runtime.md.
# Installé dans /etc/profile.d/vanyline.sh par sandbox/Dockerfile.
# Les shells de connexion voient le même PATH que le processus serveur : si le
# controller a posé VNL_TOOLCHAIN_PATH (valeur de PATH du pod), on la répose,
# sinon /etc/profile de Debian écrase PATH et les toolchains disparaissent du
# terminal. POSIX sh, sans bashismes.
if [ -n "${VNL_TOOLCHAIN_PATH:-}" ]; then
    PATH="$VNL_TOOLCHAIN_PATH"
    export PATH
fi