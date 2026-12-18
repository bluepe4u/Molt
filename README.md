# Molt

[![Native builds](https://github.com/bluepe4u/Molt/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/bluepe4u/Molt/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-ff917a)](LICENSE)
[![Rust 2024](https://img.shields.io/badge/Rust-2024-282930?logo=rust)](Cargo.toml)

**A native Rust desktop for coding with Claude Code, Ollama and LM Studio.** Run conversations in parallel, inspect Git changes beside the chat and decide exactly which scripts can run.

[Quick start](#quick-start) · [Providers](#connect-a-model) · [Command approvals](#command-approvals) · [Privacy](#what-leaves-your-machine) · [Roadmap](ROADMAP.md) · [Changelog](CHANGELOG.md)

![Molt showing project sessions, a proposed git diff command with Deny and Run once buttons, and a staged Rust diff](docs/workbench.png)

*Example project, offline fixture. The diff on the right is yours to inspect. The model doesn't receive it just because you opened it.*

Molt takes the one-shell idea from [Microsoft Freehand](https://github.com/microsoft/FreeHand) and builds it into a native desktop. Rust manages the transcript, model context and command execution. There’s no Electron runtime, Python service, Molt account or background agent to keep running.

> **0.2.0 · In development.** Build from source. The macOS arm64 build has been tested locally. [CI](https://github.com/bluepe4u/Molt/actions) targets macOS, Windows and Linux. Live provider compatibility, cross-platform desktop testing and matched CPU/RAM comparisons are still being verified. There are no official installers yet.

## Quick start

Install [stable Rust](https://rustup.rs/) and the platform dependencies below. Git 2.23+ enables the Git workbench. **No account or model is needed to launch the desktop, browse files or inspect a diff.**

```sh
git clone https://github.com/bluepe4u/Molt.git
cd Molt
cargo run --release --locked
```

To open a specific trusted folder, use `cargo run --release --locked -- "/path/to/project"`. Without a folder, Molt resumes the last chat or starts in the current directory on first launch. The built executable is `target/release/molt` (`molt.exe` on Windows).

<details>
<summary><strong>Platform dependencies</strong> — macOS, Windows and Linux</summary>

| Platform | Requirements |
| --- | --- |
| macOS | Xcode Command Line Tools and `/bin/bash`. |
| Windows | Rust MSVC toolchain, Visual Studio C++ Build Tools and Windows PowerShell. For Claude Code, check its [Windows prerequisites](https://code.claude.com/docs/en/setup). |
| Linux | X11 or Wayland, OpenGL, `/bin/bash`, a desktop file portal and a portal backend for your desktop. |

On Ubuntu, install the build and desktop dependencies:

```sh
sudo apt install build-essential pkg-config libxkbcommon-dev libwayland-dev libx11-dev libgl1-mesa-dev xdg-desktop-portal
```

</details>

### Try a first review

1. Choose **Work in** and open a trusted Git repository at its root. Click the branch icon to inspect changes locally.
2. Pick a [provider and model](#connect-a-model) in the composer. Keep **Ask** selected.
3. Try: *“Propose `git diff --stat` and summarize the changed files. Don't edit anything.”*
4. If the model proposes a script, check the **actual** script, folder, shell and timeout. Choose **Run once** to send the result to that provider, or **Deny** to end the request.

Prefer to start without commands? Choose **Plan**, attach a short text file with **+**, and ask the model to explain it.

## Connect a model

Choose the provider **before the first message**. Each chat stays with that provider, so changing models doesn't silently forward the conversation to another service. Start a second chat to run a different provider at the same time. Set new-chat defaults under **Settings → Models**.

| Provider | What to run | What to select in Molt |
| --- | --- | --- |
| [Claude Code](https://code.claude.com/docs/en/setup) | Install the current native CLI. Run `claude auth login`, then `claude auth status`. For a subscription, select an eligible Claude account rather than API billing. | Sonnet, Opus, Haiku or a model ID. Choose a supported reasoning effort or leave it on **auto**. |
| [Ollama](https://ollama.com/) | Start the local server at `127.0.0.1:11434` with an installed chat model. | **List models**, or enter a tag from `ollama list`. |
| [LM Studio](https://lmstudio.ai/) | Start its OpenAI-compatible local server at `127.0.0.1:1234` and load a chat model. | **List models**, or enter the loaded model ID. |

Local servers need `curl` 7.76+ and unauthenticated loopback access. Molt doesn't download models, collect provider API keys or fall back to another service. Model listing is on demand and sends no transcript.

<details>
<summary>See the model and effort picker</summary>

![Claude Code, Ollama and LM Studio selection with model ID and reasoning effort controls](docs/model-picker.png)

</details>

<details>
<summary>How Claude Code authentication, costs and plan limits work</summary>

Molt starts a fresh `claude -p` process for each inference. It disables built-in tools and project customizations, and requests no CLI session persistence. Use a CLI supporting `--safe-mode`, `--restricted` and `--permission-prompts none`. Managed organizational policies can still apply.

Claude Code controls sign-in, entitlement, retention and billing. One request can take multiple model calls. **Settings → Usage** separates local token totals and reported cost estimates from Claude limit snapshots. A token goal is not a spending cap, and a missing provider event doesn't mean zero usage. Check `/usage` inside Claude Code for current limits. Review [Anthropic’s terms](https://code.claude.com/docs/en/legal-and-compliance) for your use.

</details>

## Command approvals

| Mode | What the model can do without a prompt |
| --- | --- |
| **Ask** · default | Answer using existing context. Every shell proposal needs a fresh **Run once** decision, even for an identical repeat. |
| **Plan** | Answer using the conversation and attachments you provide. Tool requests are blocked. |
| **Auto inspect** · opt-in | Read limited directory listings and [supported source files](src/files.rs) through native Rust operations. Only literal `pwd`, `ls`, `ls relative/path` and `cat relative/file` requests qualify. Other scripts still need approval. Resets on restart. |

A completed script's status and output go back to the selected provider. Output is capped at 32 KiB per stream. **Stop** or **Esc** cancels the active task or denies a pending review. A model-written summary can replace older context without erasing the visible transcript.

> **Approval is not a sandbox.** A decision covers the whole script, including programs it starts. It runs with your permissions and environment, not just inside the chosen folder. Stop cannot undo changes. Use an isolated environment for untrusted work.

## What leaves your machine?

- **Model requests:** the chosen provider receives the task, working directory, shell type, relevant conversation context, usage meter and any text you attach. Approved command results and Auto inspect reads can include secrets. Check local servers’ upstream routing and retention settings, too.
- **Workbench:** previewing a file or browsing a Git diff doesn't add it to the conversation. Choose **Add text to draft** to include a UTF-8 file up to 64 KiB. Review the draft before sending.
- **Local history:** Molt stores drafts, settings, conversations and command output as **plaintext** in `~/.molt/sessions.json`. Archiving is not deletion. Only one window writes at a time. Neither running tasks nor approvals resume after restart.

## Around the desktop

![Molt's dark welcome screen with Pip the crab, a project picker and compact composer](docs/desktop.png)

Molt is named for the way a crab sheds its old shell. **Pip** splits the shell and carries the wordmark into the sidebar. Click Pip to wave. Skip the intro with a click or key, or use **Settings → Appearance** for dark/light themes, message size, replay and reduced motion. `MOLT_REDUCED_MOTION=1` skips the intro too.

- **Projects and sessions:** use the sidebar **+** to open a folder. Click the conversation title to rename, pin, copy or archive it. Search includes archives; open one to restore it. **Activity** shows running tasks and pending approvals across chats. Use separate folders or worktrees to avoid conflicting edits.
- **Git:** compare working and staged diffs, inspect history, stage or unstage files, commit the index and create or switch branches. Check the folder and arguments before **Apply once**. Git may use local configuration and hooks.
- **Usage:** click the meter under the composer to review totals across saved chats, including archives, grouped by provider and model.

| Action | macOS | Windows / Linux |
| --- | --- | --- |
| New conversation | `⌘ N` | `Ctrl N` |
| Search sessions | `⌘ K` | `Ctrl K` |
| Toggle sidebar | `⌘ B` | `Ctrl B` |
| Settings | `⌘ ,` | `Ctrl ,` |
| Send / insert a line | `Enter` / `Shift Enter` | `Enter` / `Shift Enter` |
| Close dialog, stop or deny | `Esc` | `Esc` |

## Troubleshooting

| Symptom | Check |
| --- | --- |
| Executable not found | Molt searches absolute directories on `PATH` and `~/.local/bin`. Restart Molt after installing `claude`, `git` or `curl`. |
| Claude Code rejects a flag or sign-in | Update the native CLI and check `claude auth status` in a terminal. Molt won't retry with weaker restrictions. |
| Local model list is empty | Check the server port, loaded model and `curl --version`. Try the exact model ID. |
| Git panel asks for the repository root | Open the directory reported by `git rev-parse --show-toplevel`, not a subfolder. |
| A window says it isn't saving | Check for another Molt window, folder permissions and available space. Preserve a copy of the history file before troubleshooting. |

## Development and performance

The stripped macOS arm64 **0.2.0 client measured 5.14 MiB**, including the UI, fonts and harness. This excludes Claude Code, local model servers and weights. See [measurements and methodology](docs/performance.md) for the comparison with Freehand and the open CPU/RAM checks.

The [roadmap](ROADMAP.md) targets streaming and rich replies next. This build does not include an embedded terminal, checkpoints, remote Git operations or installers. See the [implementation spec](docs/implementation.md), [version policy](docs/versioning.md) and [contributor guide](AGENTS.md).

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
```

Tests use offline replies and temporary projects. No paid model calls are needed. When [reporting an issue](https://github.com/bluepe4u/Molt/issues), include the commit, OS, provider version and a minimal reproduction. Remove private paths, prompts, command output and credentials first.

## Credit and license

Based on [Microsoft Freehand](https://github.com/microsoft/FreeHand), especially its one-shell harness, model-managed context and desktop interaction design. Thank you to Microsoft and the Freehand contributors. Molt is an independent Rust implementation, not a Microsoft or Anthropic product.

[MIT License](LICENSE) · Copyright (c) Microsoft Corporation. Keep this notice when redistributing. [DM Sans](https://github.com/googlefonts/dm-fonts) is distributed under the [SIL Open Font License 1.1](assets/OFL.txt).
