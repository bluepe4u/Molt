@AGENTS.md

# Claude Code

`AGENTS.md` above holds the rules for every agent. This file adds only what is specific to Claude Code. `docs/implementation.md` is long and layered: find the heading you need, and when two sections disagree, the one marked as superseding wins.

## How work runs

- Work from the goal, not from a list of steps. If the request does not say how it will be checked, say what you will check before you start.
- One thread, one branch from `main`, one draft pull request. Never merge, force-push, tag, publish a release or start the signed workflow yourself.
- Before you call a code change done, run the `verify` skill and paste its report in the pull request. Documentation-only changes need `git diff --check` and working links.
- When something is missing (a key, a model, a platform), say what and stop. Do not mock it, guess, or weaken a check to get past it.
- Read `docs/SECURITY.md` before touching approvals, Auto review, credentials, provider requests, native reads or saved data.
- If you were corrected on something that will come up again, propose the line to add to `AGENTS.md`.

## Cloud threads

- They run Linux only. macOS and Windows behaviour is checked by CI on the pull request; list both as untested until those jobs are green.
- There is no OS credential store, no paid account and no Ollama. Offline fixtures cover everything the test suite needs. Never ask for a provider key.
- `.claude/skills/verify/setup-linux.sh` installs the system libraries when they are missing.
