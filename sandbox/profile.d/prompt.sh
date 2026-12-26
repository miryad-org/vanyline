# shellcheck shell=bash
# Prompt des shells interactifs de la sandbox (contrat : prompt.sdd). Chargé par
# /etc/bash.bashrc ; appliqué par PROMPT_COMMAND, donc après ~/.bashrc.

__vnl_prompt() {
    local status=$?
    [ "${VANYLINE_PROMPT:-1}" = 0 ] && return "$status"
    # Seuls un prompt d'origine (`\u@\h`) et le nôtre sont remplacés.
    case ${PS1-} in
        *'\u@\h'*) ;;
        "${__vnl_ps1-}") ;;
        *) return "$status" ;;
    esac

    case ${TERM-} in
        xterm-color | *-256color) ;;
        *)
            PS1='\h:\w\$ '
            __vnl_ps1=$PS1
            return "$status"
            ;;
    esac

    # Jamais interpolée dans PS1 : référencée, donc développée une seule fois.
    __vnl_branch=$(git symbolic-ref --short -q HEAD 2>/dev/null ||
        git rev-parse --abbrev-ref HEAD 2>/dev/null)

    # U+E0B0 en octets : `$'\ue0b0'` reste littéral sous la locale C.
    local sep=$'\xee\x82\xb0'
    PS1='\[\e[00m\]\[\e[01;34;40m\]\h'
    if [ -n "$__vnl_branch" ]; then
        PS1+='\[\e[0;30;43m\]'"$sep"'${__vnl_branch}\[\e[0;33;44m\]'"$sep"
    else
        PS1+='\[\e[0;30;44m\]'"$sep"
    fi
    PS1+='\[\e[01;37;44m\]\w\[\e[00m\]\[\e[0;34m\]'"$sep"'\[\e[00m\] '
    __vnl_ps1=$PS1
    return "$status"
}

PROMPT_COMMAND="__vnl_prompt${PROMPT_COMMAND:+;$PROMPT_COMMAND}"
