#!/bin/bash
# Disposable Claude Code stand-in. No real CLI, profile or provider calls.
set -eu
here=$(dirname "$0")
[[ $PWD != "$here" && ! -e workspace-marker ]]
[[ $1 == --safe-mode && $2 == --restricted && $3 == --strict-mcp-config ]]
[[ $CLAUDE_CODE_MAX_RETRIES == 0 && $MAX_STRUCTURED_OUTPUT_RETRIES == 1 ]]
[[ -z ${ANTHROPIC_API_KEY+x} && -z ${CLAUDE_CODE_OAUTH_TOKEN+x} && -z ${ANTHROPIC_BASE_URL+x} ]]
shift 3
if [[ $* == 'auth status --json' ]]; then
    echo status >> "$here/actions"
    if [[ ! -f $here/signed-in ]]; then
        echo '{"loggedIn":false,"authMethod":"none"}'
        exit 1
    fi
    echo '{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty","subscriptionType":"max","email":"private"}'
    exit
fi
if [[ $* == 'auth login --claudeai' ]]; then
    echo login >> "$here/actions"
    touch "$here/signed-in"
    echo private
    exit
fi
echo print >> "$here/actions"
[[ $1 == -p && $2 == --model && $4 == --output-format && $5 == stream-json && $6 == --verbose ]]
model=$3
shift 6
[[ $1 == --tools && $2 == '' && $3 == --permission-prompts && $4 == none ]]
[[ $5 == --disable-slash-commands && $6 == --no-session-persistence && $7 == --max-turns && $8 == 1 ]]
[[ $9 == --settings && ${10} == "{\"availableModels\":[\"$model\"]}" ]]
shift 10
[[ $* != *'offline task'* ]]
input=$(cat)
if [[ -f $here/capture ]]; then printf %s "$input" > "$here/capture"; fi
[[ $input == *'offline task'* ]]
if [[ $model == claude-haiku-5-5 ]]; then
    [[ $# == 2 && $1 == --system-prompt && $2 == *'independent shell reviewer'* ]]
    [[ $input == *'"script":"echo offline"'* && $input != *'"history"'* ]]
    echo '{"type":"system","subtype":"init","model":"claude-haiku-5-5","tools":[],"mcp_servers":[],"apiKeySource":"none"}'
    echo '{"type":"result","subtype":"success","stop_reason":"end_turn","is_error":false,"result":"{\"verdict\":\"block\",\"reason\":\"not requested\"}","modelUsage":{"claude-haiku-5-5":{"provider":"firstParty"}}}'
    exit
fi
[[ $model == claude-sonnet-5-5 && $1 == --effort && $2 == high && $3 == --system-prompt ]]
if [[ $input == *'"mode":"Chat only"'* ]]; then
    [[ $# == 4 && $input == *'"cwd":""'* ]]
    echo '{"type":"system","subtype":"init","model":"claude-sonnet-5-5","tools":[],"mcp_servers":[],"apiKeySource":"none"}'
    echo '{"type":"result","subtype":"success","stop_reason":"end_turn","is_error":false,"result":"{\"kind\":\"shell\",\"command\":\"pwd\",\"timeout_s\":1}","modelUsage":{"claude-sonnet-5-5":{"provider":"firstParty"}}}'
    exit
fi
[[ $# == 6 && $4 == *'StructuredOutput'* && $5 == --json-schema && $6 == *'"maximum":86400'* ]]
[[ $4 == *'even for a final answer after a command'* && $4 != *'Answer without calling a tool'* ]]
if [[ -f $here/follow-up ]]; then
    [[ $input == *'"role":"output"'* ]]
    if [[ -f $here/fail ]]; then
        echo '{"type":"result","subtype":"error_max_turns","stop_reason":"end_turn","is_error":true,"errors":["private diagnostic"]}'
        echo private >&2
        exit 1
    fi
fi
cat "$here/reply"
