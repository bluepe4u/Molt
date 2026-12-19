# Invoked by the Unix unit test as bash -c <fixture> <mode> <CLI arguments...>.
set -eu
effort=xhigh
tools=
if [[ $0 == ultra ]]; then effort=max; tools=Workflow; fi
if [[ $0 == review ]]; then
    [[ $1 == --model && $2 == claude-haiku-5-5 ]] || exit 10
    shift 2
else
    [[ $1 == --model && $2 == claude-fable-5-2 && $3 == --effort && $4 == "$effort" ]] || exit 10
    shift 4
fi
if [[ $0 == ultra ]]; then
    [[ $1 == --settings && $2 == '{"availableModels":["claude-fable-5-2"],"ultracode":true}' ]] || exit 18
    [[ $3 == --allowedTools && $4 == Workflow && $CLAUDE_CODE_SUBAGENT_MODEL == claude-fable-5-2 ]] || exit 19
    printf '%s\n' '{"type":"system","subtype":"init","tools":["Workflow"],"mcp_servers":[]}'
    shift 4
fi
if [[ $0 == ultra || $0 == review ]]; then
    [[ $# == 15 ]]
else
    [[ $# == 16 && ${16} == --include-partial-messages ]]
    printf '%s\n' '{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"preview"}}}'
fi
[[ ${15} == --verbose && $1 == -p && $2 == --output-format && $3 == stream-json ]] || exit 11
[[ $4 == --tools && $5 == "$tools" && $6 == --strict-mcp-config ]] || exit 12
[[ $7 == --safe-mode && $8 == --restricted && $9 == --permission-prompts && ${10} == none ]] || exit 13
[[ ${11} == --disable-slash-commands && ${12} == --no-session-persistence ]] || exit 14
[[ ${13} == --system-prompt && ${14} == *Molt* && ${14} != *'offline task'* ]] || exit 15
input=$(cat)
[[ $input == *'offline task'* ]] || exit 16
if [[ $0 != review ]]; then
    [[ $input == *'"command_timeout_max_s":86400'* && $input == *'"calls_left":'* && ${14} == *'estimated_usd_left'* ]] || exit 22
    [[ $input == *'"mode":"Manual"'* && $input == *'"native_reads":false'* ]] || exit 20
fi
result='{\"molt\":\"shell\",\"command\":\"echo offline-output\",\"timeout_s\":10}'
case $0 in
    review)
        [[ ${14} == *'independent shell reviewer'* && ${14} != *MOLT_TRANSCRIPT* ]] || exit 20
        [[ $input == *'"script":"echo offline-output"'* && $input != *'"history"'* && $input != *'"native_reads"'* ]] || exit 21
        result='{\"verdict\":\"block\",\"reason\":\"not requested\"}' ;;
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
