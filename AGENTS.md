# Working on Molt

Read `docs/implementation.md` before changing behavior. Keep the desktop a native Rust client with one shell tool. Keep the harness independent of GUI rendering; never block the UI on process I/O. Prefer events to repaint loops.

- No provider keys or login flow. Use the official local Claude Code CLI for Claude. Keep Ollama and LM Studio on fixed loopback endpoints. Use offline fixtures in tests, not a paid account or a real workspace.
- Every command, even a repeat, needs a new explicit decision tied to its exact script and working directory. Fail closed. Keep approval text selectable and never render it as Markdown. Test denial, cancellation and malformed replies when changing the loop.
- Follow `docs/versioning.md` for milestone and release changes. Keep plans in `ROADMAP.md` and user-visible changes under Unreleased in `CHANGELOG.md`.
- Keep `Cargo.lock` tracked. Run `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked` and `cargo build --release --locked`. Verify changes on the three CI targets; state any untested platforms.
- Preserve the Microsoft MIT notice, README credit and font licenses. Keep measured results separate from goals; include child processes in resource comparisons.

`src/agent.rs` owns each transcript and approval state; `src/provider.rs` handles provider protocols and `src/process.rs` supervises children. Keep Auto inspect limited to native reads in `src/files.rs`, never a shell bypass. Keep workers routed by originating session. Never persist executable approvals. `src/store.rs` writes snapshots and `src/workbench.rs` handles person-initiated file and Git operations. Keep desktop event handling in `src/main.rs`, layout in `src/ui.rs` and vector artwork in `src/art.rs`. Never weaken CLI restrictions as a fallback. Update `tests/claude-fixture.sh` and the protocol spec together when the adapter changes. Follow `docs/performance.md` for the optional macOS measurement; do not run it in a live Freehand task.
