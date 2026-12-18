# A disposable directory stands in for a Codex installation. No accounts or network.
set -eu
[[ $1 == login ]]
if [[ $2 == status ]]; then
    [[ $# == 4 && $3 == -c && $4 == 'cli_auth_credentials_store="file"' ]]
    echo status >> calls
    if [[ -f connected ]]; then echo 'Logged in using ChatGPT' >&2; exit 0; fi
    case $0 in
        existing) echo 'Logged in using ChatGPT'; exit 0 ;;
        other) echo 'API key configured - REDACTED' >&2; exit 0 ;;
        ambiguous) echo 'Unexpected warning'; echo 'Not logged in' >&2; exit 1 ;;
    esac
    echo 'Not logged in' >&2; exit 1
fi
[[ $# == 3 && $2 == -c && $3 == 'cli_auth_credentials_store="file"' ]]
echo login >> calls
echo 'Do not display sign-in output' >&2
case $0 in
    fail) exit 1 ;;
    unverified) exit 0 ;;
    success) touch connected ;;
    *) exit 4 ;;
esac
