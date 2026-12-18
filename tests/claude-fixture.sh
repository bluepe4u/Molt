# Invoked by the Unix unit test as bash -c <fixture> <mode> <CLI arguments...>.
set -eu
effort=xhigh
if [[ $0 == ultra ]]; then effort=ultracode; fi
[[ $1 == --model && $2 == claude-fable-5-2 && $3 == --effort && $4 == "$effort" ]] || exit 10
shift 4
[[ $# == 15 && ${15} == --verbose && $1 == -p && $2 == --output-format && $3 == stream-json ]] || exit 11
[[ $4 == --tools && -z $5 && $6 == --strict-mcp-config ]] || exit 12
[[ $7 == --safe-mode && $8 == --restricted && $9 == --permission-prompts && ${10} == none ]] || exit 13
[[ ${11} == --disable-slash-commands && ${12} == --no-session-persistence ]] || exit 14
[[ ${13} == --system-prompt && ${14} == *Molt* && ${14} != *'offline task'* ]] || exit 15
input=$(cat)
[[ $input == *'offline task'* ]] || exit 16
result='{\"molt\":\"shell\",\"command\":\"echo offline-output\",\"timeout_s\":10}'
case $0 in
    failure) status=1 ;;
    invalid) result=$(printf '\377')$result ;;
    oversize) printf '%1048577s' ' ' ;;
    malformed) printf '{'; exit 0 ;;
    finish)
        [[ $input == *'"role":"output"'*'offline-output'* ]] || exit 17
        result='all done' ;;
esac
printf '{"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","result":"%s"}\n' "$result"
exit "${status:-0}"
