---
name: verify
description: Prove that a change to Molt works by building it, running the offline checks, using the real window or the headless harness, and trying to break it. Use before calling any code change done, before committing or opening a pull request, and when asked to verify, test or double-check Molt.
---

# Verify a Molt change

Passing tests are the start, not the proof. Finish with a report of what you ran and what it showed.

Everything here is offline. Never use a real account, API key, `~/.molt` or a person's repository. Never set `GITHUB_ACTIONS` or `RUNNER_ENVIRONMENT` to get past the guard in `scripts/smoke-x11.py`: that script belongs to CI.

## 1. Scope

Run `git diff --stat main...HEAD` and `git status --short`. Write one sentence: what should now be different, and for whom. Pick the rows that apply in step 3.

On Linux, run `bash .claude/skills/verify/setup-linux.sh` once if a build fails on a missing system library or `xvfb-run` is absent.

## 2. Build and check

Run these in order and stop at the first failure. The first build of each kind takes several minutes, so run it in the background.

```sh
cargo fmt --check
cargo test --locked --no-default-features     # the harness without a desktop
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked                           # desktop, interactions, six visual baselines
cargo build --release --locked                # the optimized build that ships
```

If a visual baseline differs, look at the frame in `target/visual/` beside `tests/visual/` before deciding anything. Update a baseline only when the change was meant to alter it, and say so in the report.

## 3. Use it

| The change touches | Do this |
| --- | --- |
| `src/agent*`, `src/provider*`, `src/process.rs`, `src/prompt.txt`, `src/review.txt` | Run the matching file alone and read the cases: `cargo test --locked --no-default-features --test harness` (or `auto`, `gateway`, `reads`, `budgets`). Add the case your change makes possible. |
| `src/ui*`, `src/main.rs`, `src/art.rs`, `src/inbox.rs`, `src/workbench*`, `src/terminal*` | Drive the window, as below. |
| `src/store.rs` | Drive the window, then read the saved `sessions.json`. Also open a file written by `main` with your build. |
| `scripts/`, packaging, CI | `python3 scripts/test-verify-package.py`, `python3 scripts/test-signed-package.py`, `python3 scripts/test-sign-macos.py` and `python3 scripts/test-notices.py`. |
| `website/` | In `website/`: `npm ci && npm test`. |

### Drive the window (Linux)

```sh
cargo build --locked
.claude/skills/verify/window.sh target/debug/molt target/verify shot:start type:draftmarker shot:draft key:ctrl+3 shot:terminal
```

It opens a private display, a throwaway home and an empty project, runs the steps, closes the window and fails if the app exits early, exits with an error or writes into the project. Look at every screenshot. Take click coordinates from one. To check the build that ships, pass `target/release/molt` instead.

`resize:810x580` sets the window size and fails if the window does not take it. `restart` closes Molt, requires a clean exit and opens it again with the same home, so you can see what survives:

```sh
.claude/skills/verify/window.sh target/debug/molt target/verify type:draftmarker resize:810x580 shot:small restart shot:restarted
```

The saved state lands in `target/verify/sessions.json`.

On macOS, run `cargo run --locked -- <a temporary folder>` with `HOME` set to a temporary directory.

## 4. Try to break it

Choose at least three that fit, and run them, not just think about them:

- Deny, Stop or close the window halfway through the new behavior.
- Repeat the same action, or the same script, twice.
- Empty input, a very long line, multi-byte text, a path with spaces.
- A malformed, truncated or late provider reply (copy a fixture in `tests/gateway.rs`).
- Two chats at once: does the result land in the right one?
- The minimum window, 810 x 580 (`resize:810x580`), and the other theme.
- Restart (`restart`): is anything resumed or approved that should not be?

If the change comes near a rule in `docs/SECURITY.md`, test that the rule still refuses.

## 5. Report

```text
Verified: <the one sentence from step 1>
Ran: <each command, with its pass count or result>
Saw: <what the window or harness did, with screenshot names>
Tried to break it: <each attempt and what happened>
Not verified: <platforms, live providers, anything skipped and why>
```

A failure goes in the report as it is. Fix it and run the step again, or say that it is still failing. Never delete a test, loosen an assertion or raise a tolerance to get a pass.
