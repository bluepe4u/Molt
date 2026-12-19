// Fixed, offline walkthrough. These strings are display text, never shell input.
const test = 'cargo test stops_at_limit';
const passed = 'test retry::stops_at_limit ... ok\ntest result: ok. 1 passed; 0 failed';

const explore = {
  title: 'Explore',
  task: 'Does Harbor stop after three attempts now?',
  steps: [
    { reason: 'I’ll check which files are staged.', script: 'git diff --cached --name-only', output: 'src/retry.rs' },
    {
      reason: 'I’ll compare the old and new retry checks.',
      script: `git diff --cached -- src/retry.rs | grep -F 'self.attempts'`,
      output: '-        self.attempts <= self.limit\n+        self.attempts < self.limit',
    },
  ],
  answer: 'Yes. With a limit of three, 3 < 3 is false. The old check allowed a fourth attempt.',
};
const repeat = {
  title: 'Repeat',
  task: 'Run Harbor’s stops_at_limit test twice.',
  steps: [
    { reason: 'I’ll run the new test in src/retry.rs.', script: test, output: passed },
    { reason: 'It passed once. Same command, fresh decision.', script: test, output: passed },
  ],
  answer: 'Both runs passed. That checks the boundary, but two passes can’t rule out an intermittent failure.',
};
const context = {
  title: 'Context',
  task: 'Keep the findings. Drop the Git and test logs.',
  steps: [{
    reason: 'I’ll edit my working copy, not your chat.',
    script: `t="$MOLT_TRANSCRIPT.new"
jq 'del(.items[] | select(.role == "command" or .role == "output"))' "$MOLT_TRANSCRIPT" > "$t" &&
mv "$t" "$MOLT_TRANSCRIPT"`,
    output: 'Exit 0 · No output',
  }],
  answer: 'I kept the questions and answers. Harbor stops at three attempts, and both test runs passed.',
};
export const scenarios = [explore, repeat, context];

// Count prior transcript entries, not UI explanations, tokens or the current turn.
export const earlier = [explore, repeat].flatMap(({ task, steps, answer }, i) => [
  { label: i ? 'Test request' : 'Retry question', entries: [task], logs: false },
  { label: i ? 'Test logs' : 'Git logs', entries: steps.flatMap(step => [step.script, step.output]), logs: true },
  { label: i ? 'Test result' : 'Fix explained', entries: [answer], logs: false },
]);
