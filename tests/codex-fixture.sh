set -eu
[[ $1 == exec && $2 == --ignore-user-config && $3 == --ignore-rules && $4 == --strict-config ]]
[[ $5 == --ephemeral && $6 == --skip-git-repo-check && $7 == --sandbox && $8 == read-only ]]
[[ $9 == --json && ${10} == --model && ${11} == gpt-6.2-sol && ${!#} == - ]]
for feature in shell_tool unified_exec shell_snapshot multi_agent multi_agent_v2 apps plugins hooks code_mode_host computer_use browser_use goals; do
    [[ " $* " == *" --disable $feature "* ]]
done
[[ $* == *'model_reasoning_effort="high"'* && $* == *'developer_instructions='*Molt* && $* != *'offline task'* ]]
if [[ $REVIEW == yes ]]; then
    [[ $* == *'independent shell reviewer'* && $* != *MOLT_TRANSCRIPT* ]]
fi
[[ $(cat) == 'offline task' ]]
printf '%s' "$FRAME"
exit "$0"
