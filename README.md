# Molt

**A native Rust workbench for Claude Code, Ollama and LM Studio. One shell, with a fresh decision for every script.**

Molt rebuilds the core loop of [Microsoft Freehand](https://github.com/microsoft/FreeHand) for macOS, Windows and Linux. Rust owns the conversation, context and execution. Run chats side by side using the official Claude Code CLI or a local model server. There’s no Electron window, Python service or separate Molt login.

**0.2.0 · In development** — [Roadmap to 1.0](ROADMAP.md) · [Changelog](CHANGELOG.md) · [Versioning and releases](docs/versioning.md)

![Molt’s native welcome screen, with Pip the crab, a project picker and a conversation composer](docs/desktop.png)

Pip the crab splits its old shell, jumps out and carries the wordmark into the sidebar. Click Pip on the welcome screen for a wave. Click or press a key to skip the intro. **Settings → Appearance** has light and dark themes, message size, replay and reduced motion. `MOLT_REDUCED_MOTION=1` also skips the intro.

## Run from source

Install [stable Rust](https://rustup.rs/) and the platform dependencies below. Git 2.23+ enables the Git workbench. No provider is required to open Molt or run the tests.

```sh
git clone https://github.com/bluepe4u/Molt.git
cd Molt
cargo run --release --locked -- "/path/to/project"
```

The executable is `target/release/molt` (`molt.exe` on Windows). Omit the folder to resume the last session, or start in the current directory on first launch. Use trusted projects only.

| Platform | Requirements |
| --- | --- |
| macOS | Xcode Command Line Tools, `/bin/bash` |
| Windows | Rust MSVC toolchain and Visual Studio C++ build tools, Windows PowerShell, Claude Code’s [Windows prerequisites](https://code.claude.com/docs/en/setup) |
| Linux | X11 or Wayland, OpenGL, a desktop file portal and `/bin/bash`. On Ubuntu install `build-essential pkg-config libxkbcommon-dev libwayland-dev libx11-dev libgl1-mesa-dev xdg-desktop-portal` and a portal backend for your desktop. |

## Connect a model

Click the model in the composer to choose a provider **before the first message**. A chat stays with that provider so its history is not silently forwarded elsewhere. You can change models within a provider. Set defaults for new chats under **Settings → Models**. Start a second chat to run another provider concurrently.

| Provider | Setup |
| --- | --- |
| Claude Code | Install the [official native CLI](https://code.claude.com/docs/en/setup) with `--safe-mode`, `--restricted` and `--permission-prompts none`. Run `claude auth login` and `claude auth status` in a terminal. For subscriptions, select an eligible Claude account rather than API billing. Choose Sonnet, Opus, Haiku or a model ID and supported reasoning effort. |
| Ollama | Start your server on `127.0.0.1:11434`. Choose **List models** or enter a tag from `ollama list`. |
| LM Studio | Start the OpenAI-compatible server on `127.0.0.1:1234`. Choose **List models** or enter a model ID. |

Molt looks for native executables on `PATH` and in `~/.local/bin`. Local providers need `curl` 7.76+ and a server that accepts unauthenticated loopback requests. Molt does not install models, collect keys or fall back to another service. Check your server's own routing and retention settings before sharing a project.

## Using Molt

- **Projects and chats.** Choose **Work in** or the sidebar **+**. **Ctrl/Cmd + N** starts another chat. Click a conversation title to rename, pin, copy or archive. **Ctrl/Cmd + K** searches projects and history; open an archived chat to restore it. **Activity** shows background work and pending approvals. Use separate folders or worktrees to avoid conflicting edits.
- **Composer.** **Enter** sends, **Shift + Enter** adds a line. The editor grows as you type and docks below the transcript. **+** opens the file browser; preview a UTF-8 text file up to 64 KiB and choose **Add text to draft** to include it. Review before sending.
- **Git.** Open the branch icon at a repository root for status, working and staged diffs, history and branches. Stage or unstage files, commit staged changes and create or switch branches. Check the folder and arguments before **Apply once**. Git can use local configuration and hooks. Browsing the workbench does not add its content to model context.
- **Usage.** Click the meter below the composer or open **Settings → Usage**. Totals cover saved chats, including archives, grouped by provider/model. Costs are reported list estimates, not invoices. A local token goal does not limit spending. Claude plan windows appear only if the CLI reports them; use `/usage` inside Claude Code for current account information.

### Command approvals

| Mode | What happens |
| --- | --- |
| **Ask** (default) | Review the exact selectable script, shell, folder and timeout. **Run once** consumes one proposal, including for repeated scripts. **Deny** ends the request. |
| **Plan** | The model can respond using the messages and attachments you send. Tool requests are blocked. |
| **Auto inspect** | Opt in per chat to share limited native directory listings and source reads with the selected provider without a prompt. Only literal `pwd`, `ls`, `ls relative/path` and `cat relative/file` for [supported source types](src/files.rs) qualify. No shell is started for these reads. Other scripts still require **Run once**. Resets on restart. |

**Stop** or **Esc** cancels the active chat's task or denies its review. A completed script's status and bounded output go back to the provider. A model-written summary can replace older context without erasing the visible transcript.

**Approval is not a sandbox.** A script runs with your permissions and environment, including any subprocesses it starts. Stop cannot undo side effects. Source files, listings and output can contain secrets. Use isolated environments for untrusted work.

**Local storage:** Molt saves drafts, preferences, sessions and command output as plaintext in `~/.molt/sessions.json`. Archiving is not deletion. Only one window writes at a time. No running tasks or approvals resume after restart.

For Claude Code, Molt starts a fresh `claude -p` process for each inference. It disables built-in tools and project customizations and requests no CLI session persistence. Managed organizational policies can still apply. Claude Code controls authentication, retention, plan eligibility, limits and charges. A request can take multiple calls; token counts are **not** a remaining plan balance. Review [Anthropic’s terms](https://code.claude.com/docs/en/legal-and-compliance) for your use. Molt does not extract tokens, implement OAuth or promise subscription coverage.

## Status and development

Desktop milestone 0.2 is not full Freehand parity. Embedded terminals, web previews, checkpoints, remote Git operations and installers are not included. See the [implementation spec](docs/implementation.md) for the protocol and limits, [measurements](docs/performance.md) for executable size, CPU and RAM, and [AGENTS.md](AGENTS.md) for contributor rules.

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
```

[Native CI](.github/workflows/ci.yml) targets macOS, Ubuntu and Windows. Tests use offline replies and harmless commands in temporary directories, never a paid model request.

## Credit and license

Based on [Microsoft Freehand](https://github.com/microsoft/FreeHand), especially its one-shell harness, model-managed context and desktop interaction design. Thank you to Microsoft and the Freehand contributors. Molt is an independent Rust implementation, not a Microsoft or Anthropic product.

[MIT License](LICENSE) · Copyright (c) Microsoft Corporation. Keep this notice when redistributing. [DM Sans](https://github.com/googlefonts/dm-fonts) is distributed under the [SIL Open Font License 1.1](assets/OFL.txt).
