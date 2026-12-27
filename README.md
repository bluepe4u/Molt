# Molt

**More from your model. Less from your harness.**

Molt is a minimal AI harness for frontier models, written in Rust. It gives the model **one shell tool**, a [short runtime description](src/prompt.txt), a context meter and **control over its own working context**. The model decides how to solve the task. You choose whether to review each script yourself, delegate review in **Auto**, let **Full access** run commands unattended, or plan without shell execution.

[Try the interactive demo](https://moltharness.dev/#demo) · [Watch the 40-second walkthrough](https://moltharness.dev/#walkthrough) · [Quick start](#quick-start) · [Run headless](#the-independent-harness) · [Website](https://moltharness.dev/)

[![Native builds](https://github.com/bluepe4u/Molt/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/bluepe4u/Molt/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-ff917a)](LICENSE)
[![Rust 2024](https://img.shields.io/badge/Rust-2024-282930?logo=rust)](Cargo.toml)

![New conversation in Manual mode, with a command awaiting review and an unread reply in the inbox](docs/desktop.png)

*Molt 0.8 on macOS. Screenshots use synthetic projects, conversations and account states.*

## Why a minimal harness?

Can frontier models solve more tasks in less time and at lower cost if the harness gives them fewer instructions?

[Microsoft Freehand](https://github.com/microsoft/FreeHand) tested that idea. Across 11 frontier-model settings, Freehand [scored 5.1 points higher and cost 45% less](https://github.com/microsoft/FreeHand/tree/f0e2395f46d07c3b55b51c285fd200db9df9979c#results) on average than the model providers’ own harnesses. It also had the shortest average time per task. Smaller models sometimes benefited from more guidance. These are [Freehand’s findings](https://arxiv.org/abs/2612.02442), not benchmark results for Molt.

Molt independently implements that approach. Instead of following a prescribed plan or relying on an automatic summarizer, the model can use the shell to [edit its working context](#working-context-is-not-history). After a test run, for example, it can keep the failing assertion and drop pages of logs from the next request. **Your full chat stays visible.** [Try the simulated context edit →](https://moltharness.dev/#context)

## What Molt changes

- **A native Rust runtime.** The [harness](src/lib.rs) runs with or without the desktop. To simplify packaging and updates, Molt bundles the harness and desktop in one executable. There’s no Electron runtime or Python service to ship.
- **A smaller desktop footprint.** In a [matched macOS arm64 idle test](docs/performance.md#idle-retest--selected-theme-pinned), Molt 0.7 development averaged **108 MiB** of summed RSS versus **494 MiB** for Freehand 0.1.5, including helper processes. This measures idle memory, not inference speed or cost.
- **Choose the level of review.** Manual asks you to check each exact script and working directory, even on a repeat. Opt-in Auto delegates individual decisions to a separate reviewer. Full access runs commands with your permissions and no individual review. [Review is not a sandbox.](#command-approvals)

> **0.8.0 · In development.** Build from source or [verify a native test package](docs/install.md). The macOS arm64 build has been tested locally. [CI](https://github.com/bluepe4u/Molt/actions) targets macOS, Windows and Linux. [Automated desktop interactions](docs/performance.md#desktop-qualification--07-development) passed on all three. Manual platform checks and live provider qualification remain open. CI packages are for testing, not signed releases.

## What you can do

[Agent modes](#command-approvals) · [Inbox and follow-ups](#around-the-desktop) · [Providers](#connect-a-model) · [Terminal](#run-a-local-command) · [Recovery and worktrees](#recover-a-file-or-isolate-a-task) · [Privacy](#what-leaves-your-machine) · [Roadmap](ROADMAP.md) · [Changelog](CHANGELOG.md)

| I want to… | Where to start | What happens |
| --- | --- | --- |
| Keep working while a task runs | `⌘ Enter` / `Ctrl Enter` in a new chat | Send in the background and open a fresh composer in the same project. **Needs you** collects reviews, failures and unread replies. |
| Change direction mid-task | **Steer** or **Queue** | Steer the current turn after command output, or queue a new turn for after the final answer. Neither button approves a command. |
| Run a trusted task unattended | **Full access** in the composer | Confirm once for this chat. No per-command approvals or reviewer calls. |
| Delegate routine command reviews | **Auto** in the composer | A separate reviewer decides each script, including risky ones. You are asked if a review fails or the folder isn’t a Git root. [See an example](#how-auto-reviews-a-command). |
| Compare two approaches | **Conversation menu → Fork conversation** | Start with the same accepted context and visible history. The fork shares the folder, not pending commands, billing consent or accumulated spend. |
| Make changes in parallel | **Git → Worktrees** | Create a separate chat, branch and sibling checkout from a reviewed commit. Track approvals and running tasks across projects in **Activity**. |
| Understand a proposed edit | **Changes → Working diff** | Compare a file with the index. Review one hunk and stage it without staging unrelated edits. **Staged** shows what would go into a commit. |
| See what a turn changed | The line under a finished turn | Open it for the net diff of the files its commands changed, new ones included. It appears only when the turn has a [checkpoint](#recover-a-file-or-isolate-a-task). |
| Undo a whole turn | **Undo this turn…** in that line | Review one list, then return every file to how it was before the turn. Files changed since then stay as they are. |
| Undo one file, not a whole task | **Changes → Recovery** | Opt in before approving a script. Compare text before and after, then restore a single file if it still matches the recorded result. |
| Run a command myself | **Terminal** · `⌘ 3` / `Ctrl 3` | Review the exact command and directory, run it once and answer prompts. Return to a running process from **Activity**. Terminal output stays out of the chat. |
| Preview a development server | **Preview → Open in browser** | Enter the port of an existing local server. Molt opens the loopback address in your default browser without starting a server itself. |
| Keep a review read-only | **Plan** in the composer | Allow supported native project reads without shell execution. Choose **Conversation menu → Chat only** to send no project data. |
| Check what the model will see | **Settings → Context → Inspect input** | Inspect the working conversation and draft locally. The visible history can be longer than the working context. |
| Check costs and limits | **Settings → Usage** | Compare reported usage, API estimates and the hypothetical API value of subscription calls. **Plan limits** shows provider observations separately. |
| Keep a local copy | **Settings → Workspaces** | Export one conversation or save a manual backup. Recover chats into Trash without replacing the current workspace. These copies do **not** back up repository files. |

## Your first conversation

Molt opens directly to your last chat. On first launch you can start in **Chat only** without choosing a folder. Use **Open folder** or **⌘O / Ctrl+O** to start a separate project chat. On first run, **Explore files** works offline without an account. Choose **Set up models** to open **Settings → Models**, or **Not now** to keep typing. **Use here and for new chats** applies a model to the first empty chat and sets the default. If you’ve started a draft, changing the default leaves it alone.

- **ChatGPT plan:** open **Settings → Models → ChatGPT plan → Check sign-in**, then **Continue with ChatGPT**. Keep Settings open while you sign in. The browser confirms **Signed in with ChatGPT** after Molt saves the connection. If sign-in fails, check the message in Molt. Choose **List plan models** to check available models, then **Choose model**. This is a new connection, not your Codex login.
- **Claude Code plan:** install the [official native Claude Code CLI](https://code.claude.com/docs/en/setup). Open **Settings → Models → Claude Code plan → Check subscription**. If signed out, choose **Sign in with Claude Code** and finish in your browser. Choose a model, start a new chat and confirm **Send via Claude Code**. If the CLI cannot open your browser, run `claude auth login --claudeai` in a terminal, then check again.
- **Ollama:** start the local server and choose **List models**. Molt uses `curl` to ask `127.0.0.1:11434` for model tags only on request. It never pulls weights.
- **Direct API:** open the OS credential setup for Anthropic, OpenAI or Gemini. This is separate from subscription access. Configuring a key does not send a test prompt.

If a required tool is missing, **Save preference only** keeps the default without finishing setup. Install it and choose **Rescan tools**, or choose another model. Send stays disabled until the local prerequisite is found. Existing drafts and conversations keep their model. No selection grants permission to run a command.

## Quick start

Install [stable Rust](https://rustup.rs/) and the platform dependencies below. Use Git 2.31+ for the full Git workbench. **No account or model is needed to launch the desktop, browse files or inspect a diff.**

```sh
git clone https://github.com/bluepe4u/Molt.git
cd Molt
cargo run --release --locked
```

To open a specific trusted folder, use `cargo run --release --locked -- "/path/to/project"`. Use `cargo run --release --locked -- .` to explicitly open the current directory. The built executable is `target/release/molt` (`molt.exe` on Windows).

<details>
<summary><strong>Platform dependencies</strong> — macOS, Windows and Linux</summary>

| Platform | Requirements |
| --- | --- |
| macOS | Xcode Command Line Tools and `/bin/bash`. |
| Windows | Rust MSVC toolchain, Visual Studio C++ Build Tools and Windows PowerShell and a ConPTY-capable Windows version for Terminal. |
| Linux | X11 or Wayland, OpenGL, `/bin/bash`, a desktop file portal and a portal backend for your desktop. |

On Ubuntu, install the build and desktop dependencies:

```sh
sudo apt install build-essential pkg-config libxkbcommon-dev libxkbcommon-x11-0 libwayland-dev libx11-dev libgl1-mesa-dev xdg-desktop-portal
```

</details>

### Try a first review

1. Use **⌘O / Ctrl+O** to open a trusted Git repository at its root. Click the branch icon to inspect changes locally.
2. Pick a [provider and model](#connect-a-model) in the composer. Keep **Manual** selected. To review even native read proposals, turn off **Share project reads automatically** in Settings → General.
3. Try: *“Propose `git diff --stat` and summarize the changed files. Don't edit anything.”*
4. With automatic sharing on, Molt can answer this exact request without a shell. If a review appears, check the **actual** script, folder, shell and timeout. Choose **Run once** to send the result to that provider, or **Deny** to end the request.
5. To ask for another approach without running the script, enter a reason and choose **Deny and continue**. To change the script yourself, choose **Edit** → **Save for review**. Check the replacement before choosing **Run once**. The provider receives the edited script with the result.

Prefer to start without commands? Choose **Plan**, attach a short text file with **+**, and ask the model to explain it.

## The independent harness

Molt owns the loop, not the window or the model provider. It sends the working conversation, [the project’s `AGENTS.md`](#project-instructions) if there is one, a [short runtime description](src/prompt.txt) and a short status line: mode, folder, context size, calls left and any dollar budget. Token totals, prices and elapsed time are shown to you, not sent to the model. The model either answers or proposes one shell script. Molt validates each proposal and applies the [selected mode](#command-approvals). Supported native reads can return results without a shell. Full access runs validated scripts directly. Manual and Auto require a decision for each script. There is no built-in planning strategy or automatic summarizer.

| Route | Who does what? |
| --- | --- |
| **Direct · Ollama** | Molt sends native chat messages and a single `shell` function to the local endpoint. Use a model supporting tools for Manual, Auto, Full access or Plan. Chat only sends no tool definition. Text that looks like JSON is still an answer. |
| **Native API · [Direct HTTPS](docs/direct-api.md)** | Molt sends Anthropic Messages, OpenAI Responses or Gemini generateContent over verified HTTPS. A separate OS-stored API key and explicit per-turn confirmation are required. |
| **Native API · [local gateway](docs/api-gateways.md)** | You supply a trusted gateway for upstream access. No subscription fallback; no OS-stored key is sent to a gateway. |
| **Native subscription · ChatGPT** | Molt sends OpenAI Responses directly using your authorized plan and credits. It offers one native shell function, never a CLI or a text-to-command parser. |
| **Subscription · Claude Code plan** | A temporary Claude-only adapter runs your unmodified CLI without executable tools or MCP. One validated structured result can propose a script for Molt’s normal review. Chat only and Auto reviewers use tool-free text. |

**Try it without the desktop.** The [terminal example](examples/headless.rs) uses the same [Rust library](src/lib.rs), not a separate agent. The first command runs offline. The second requires a running local Ollama server, `curl` and the named model already installed. Substitute your own model and trusted folder.

```sh
cargo test --locked --no-default-features
cargo run --locked --no-default-features --example headless -- qwen3-coder:30b . "List the top-level files and explain the layout."
```

The example hosts one task in memory. Read the script, directory and timeout before typing the displayed `run N` confirmation. Each repeat needs another decision. Piped input cannot approve. No display server or Molt account is needed. For an offline replacement backend see [the harness tests](tests/harness.rs).

For compatibility the example defaults to 32 calls, no dollar threshold, 600 seconds per script, five minutes per inference and 2 MB input. To change a limit, put its flag and value before the route or model, for example `--max-calls 80 --command-timeout-max-s 3600`. Other flags: `--max-usd`, `--inference-idle-s`, `--inference-total-s`, `--max-input-bytes`.

### Working context is not history

Each approved script gets a **temporary plaintext copy** of the working context at `$MOLT_TRANSCRIPT` (PowerShell: `$env:MOLT_TRANSCRIPT`). The model can use its one shell to remove, condense or reorder earlier entries in that file. The next request includes the edited prefix plus the actual command and result. A valid reply commits the edit. A bad edit, failed inference or cancellation leaves the prior accepted context in place. The original chat stays visible. Compare entry counts in **Settings → Context**.

The file is private to the job by design, not a sandbox: a script and programs it starts can read the working conversation. Molt removes the temporary directory on normal completion. See the [protocol and limitations](docs/implementation.md#independent-harness-before-streaming) and [0.2 backup and downgrade instructions](docs/versioning.md#storage-and-protocol-versions).

## Connect a model

Choose the provider **before the first message**. Each chat stays with that provider, so changing models doesn't silently forward the conversation to another service. Start a second chat to run a different provider at the same time. Use **Settings → Models → Change default** to pick a model and effort for future chats. Confirm with **Use for new conversations**.

Click the model name in the composer to search by name, version or provider. Click a result or use **↑ / ↓** and **Enter** to apply it immediately. Pick a reasoning effort the same way by clicking the bar at the bottom. **Esc** closes the list without selecting anything. None of these actions sends the draft.

Hover over a row to star it, or use **⌘D / Ctrl+D** on the highlighted result. The active provider comes first, then saved API profiles before other built-in choices. Group headings distinguish plan access, separate API billing and local models. Each group shows current models, with favorites and recent choices first within each generation. **More models** reveals older versions for that provider alone. If your current model is under **More models**, nothing is highlighted when the list opens, and **Enter** keeps it. Search includes older models even when collapsed; try `Opus 4.6`, `ChatGPT` or `Ollama`.

| Provider | What to run | What to select in Molt |
| --- | --- | --- |
| [ChatGPT plan](https://developers.openai.com/siwc/token-sharing-open-source) | No CLI or API key. Requires an eligible account and OS credential store. | **Settings → Models → ChatGPT plan**. Sign in and list the models offered to your account. |
| [Claude Code plan](https://code.claude.com/docs/en/authentication) | Current native `claude` binary with a first-party subscription, not an API key. | **Settings → Models → Claude Code plan**. Check the subscription, then select a pinned Sonnet, Opus or Haiku model. |
| [Direct HTTPS](docs/direct-api.md) | No CLI or gateway required. Use a provider API account. | **Settings → Models → Direct API**: save a key to the OS store, choose a model and add the profile. **Verify live…** is optional and may incur charges. |
| [API gateways](docs/api-gateways.md) | Run a trusted loopback gateway with native API support and upstream authentication. | **Settings → Models → API gateways**: add the protocol, port and model ID, then pick the API group in a new chat. |
| [Ollama](https://ollama.com/) | Start the local server at `127.0.0.1:11434` with an installed chat model. | Use **List models** to replace the example tags with your installed models. |

**Claude Sonnet 5.6** and **Opus 5.6** are listed on the Claude Code plan. For the Anthropic API, add either one from **Presets** in **Direct API**. Sonnet 5.5 remains the plan’s default and is under **More models**.

A fresh profile starts with GPT-6.2 Sol at High. Built-in suggestions are not proof of access. Listing plan models requests only the catalog for your connected account. Your plan and credits can be consumed by replies, follow-ups and Auto review calls. Molt never retries through an API key. **Sign out** removes the renewable credentials locally and requests revocation. A single saved registration is supported; reauthorization checks the same identity.

**Upgrading:** Codex chats keep their model and history. To continue one, first connect ChatGPT in Molt. Legacy Claude Code, Ultracode, Studio and the earlier experimental ChatGPT slots are history only. Choose a supported default and start a new chat for a different connection. For Claude, explicitly select **Claude Code plan**, an Anthropic API key or a trusted API gateway. [Anthropic allows signing in to unmodified Claude Code](https://code.claude.com/docs/en/legal-and-compliance#authentication-and-credential-use), but that subscription does not authorize Molt’s native API calls. See [migration notes](docs/versioning.md#storage-and-protocol-versions).

Ollama needs `curl` 7.76+ and unauthenticated loopback access. Molt doesn't download models or fall back to another service. Ollama does not use provider API keys. Model listing is on demand and sends no transcript.

### Connections through 1.0

Open **Settings → Models**, or choose **Manage models** in the picker or Go anywhere. Select a connection to see setup instructions or edit saved models. **Rescan tools** looks for executable files only. Opening the overview never signs you in, sends a prompt or changes the default.

- **Available to set up** means Molt supports the route but has no saved model for it. A built-in default or example isn’t an account.
- **Configured** counts saved model IDs, not credentials. **CLI found** means the executable was detected. **Listed** means the local server returned the model name on request.
- **Unverified** means the overview cannot confirm live model access. Check your account with the provider. Direct API **Check** only checks local storage; **Verify live…** is separate and potentially billable.

| Family | Subscription | API or local route |
| --- | --- | --- |
| Anthropic | Official Claude Code CLI (temporary) | Messages via direct HTTPS or gateway |
| OpenAI / ChatGPT | Native ChatGPT sign-in | Responses via direct HTTPS or gateway |
| Gemini / Antigravity | Planned, subject to supported access | generateContent via direct HTTPS or gateway |
| Ollama | Not required | Local Ollama server available |

**API billing is separate.** Profiles send nothing when saved. Before each message, confirm the model and destination for that turn and its follow-ups. Billing consent never changes command permissions. The 50 [model profiles](src/provider/api/models.json) specify reasoning controls, context limits and text rates. Unknown model IDs use provider defaults. [Setup and live verification](docs/direct-api.md#verify-live) are separate from offline tests. No live cloud account has been verified for this build.

Eligibility and promotional credits depend on the provider and account. Old LM Studio history and drafts remain on disk, but that transport is retired. Start a new conversation and explicitly choose a supported provider; Molt does not forward old history.

<details>
<summary>See the connections in Settings → Models</summary>

![Models settings with ChatGPT and Claude Code plans, Ollama and separately billed API connections](tests/visual/missing-dark.png)

</details>

<details>
<summary>How subscription status, plan limits and costs work</summary>

Open **Plan limits** or **Settings → Usage**. The API-equivalent comparison is not a charge or remaining balance. **ChatGPT plan → Manage usage** opens ChatGPT settings. Claude Code windows appear only when the CLI reports them and may include previous accounts. Check `/usage` in Claude Code for current limits. **If you want usage to stop at the included plan limits, disable [usage credits](https://code.claude.com/docs/en/costs#add-usage-credits-to-your-subscription) with Anthropic.** Molt can’t enforce that account setting. No status polling, automatic inference or subscription-to-API fallback.

</details>

## Command approvals

Choose a mode with the shield button in the composer. The choice applies to this chat.

| Mode | Project access and command review |
| --- | --- |
| **Manual** · default | Share supported native reads when **Settings → General → Share project reads automatically** is on. Otherwise review every proposal. Every actual shell invocation needs a fresh **Run once** decision, even for an identical repeat. |
| **Auto** · opt-in | Run a proposed script without asking you only after a separate reviewer approves that exact call. Enables checkpoints. Resets to Manual on restart and fork. |
| **Plan** | Explore files, search code and inspect Git without executing shell scripts or editing files. Native reads are shared regardless of the Manual setting. |
| **Full access** · opt-in | Run commands directly as your user, including risky ones. No reviewer, personal prompts or Auto boundaries. Git is optional. |

**For unattended work**, choose **Shield → Full access → Enable full access**. Check the folder and model first. The grant covers this conversation, including queued and background work. A solid **Full access** label stays at the top of the chat, in the composer and in the sidebar. Switch back to Manual to revoke it. Changing models, forking, starting a new chat or restarting does not carry the grant over. Billing confirmations and message budgets still apply.

**Full access is not confined to the project.** A command can delete files, change system settings, run other software or send private data over the network. Use only with trusted inputs. Stop interrupts work but cannot undo it. Checkpoints are off by default in Full access. To require a partial backup, select **Require Git checkpoints before commands** when enabling access. Capture failure prevents execution.

**Outside a Git root**, Auto requires personal review because checkpoints are unavailable. Full access works without a repository if checkpoints are off. Molt never initializes Git for you.

**Chat only** is a privacy option in the conversation menu, not a command permission. Use it for an isolated question with no tools, attachments, project path or previous project context. Use the shield to return to project work.

Automatic sharing is **on for new desktop profiles, off on upgrade**. It also applies to unflagged native reads in Auto when no **Auto boundaries** are set. Old Ask and Auto inspect chats open in Manual; old Plan chats and the old startup option become Chat only. Switch back to a project-enabled mode to access a previously attached draft. Forking or restarting keeps the current Chat only exchange. A project-enabled turn starts a new boundary. Older chats without saved Chat only markers show a fresh-start warning; the earlier transcript stays visible but is not sent. Check **Settings → Context → Inspect input** before sending.

[Native reads](docs/implementation.md#native-project-reads) include `pwd`, `ls`, `cat`, `head`, `tail`, a single `sed` line range, literal `grep` search, and selected Git status, diff, log and show requests. Molt answers exact forms without evaluating a shell script. Molt excludes common credential filenames and withholds detected private-key blocks. This is **not a secret scanner**: ordinary files, patches and commit messages can still reveal sensitive data. Use Chat only for sensitive projects.

### Keep files private

Open **Files** in the workbench and use the lock beside a file or folder. Molt adds the path to `.moltignore` in the project, which you can also edit yourself:

```text
/plans/
notes.txt
*.csv
```

`/plans/` is one folder in the project root. A name without a slash is private in every folder. `*` stands for any part of a name. If Molt can’t understand a line, it stops its own reads and checkpoints, and commands where it keeps them out, and tells you which line to fix.

Molt then leaves those paths out of its own reads, search, Git reads and new checkpoints, so **Undo this turn…** can’t bring them back. Copies from before you marked a file stay: undoing a turn from that time can still return it. For the strongest protection use **Plan**, where the model can only use Molt’s own reads, or **Chat only**, which sends no project data. Text already in a chat, earlier checkpoints and files you add to a draft yourself are not affected.

**Commands from the model can’t open, change or delete them either,** in every mode, on macOS and on Linux systems that allow it. The lock in **Files** says whether this computer does. It never works on Windows, where a command can still open a private file. On Ubuntu 26.04 it needs the `bubblewrap` package. Ubuntu 24.04 also needs that package’s [AppArmor profile](https://discourse.ubuntu.com/t/understanding-apparmor-user-namespace-restriction/58007), which an administrator has to add.

- **Some tools will fail.** Vite stops when it can’t read a private `.env`, and Git can’t stage or stash a private file that `.gitignore` doesn’t list. On Linux, Git also can’t commit everything, stash or switch branches if a private file is in the repository, and `git mv` can’t move files into or out of a folder that holds a private one. While a project has private files, `sudo` doesn’t work in its commands. On macOS neither do `swift build` without `--disable-sandbox` or Google Chrome. On Linux, SSH and Chromium may fail, depending on the distribution. To give a tool the file, stop keeping it private, or run the command yourself in **Terminal**, which is not limited.
- **It is not a sandbox for anything else.** A command can still read what Git has committed, a copy under another name, and every file you did not list. Another program that already runs, such as Docker, can still open the file for it. On Linux, a file you save while a command is running opens to that command. A name without a slash covers your project’s own folders, not a folder elsewhere that a link leads to; list `/link/name` for that.

### Project instructions

If the project folder has an `AGENTS.md`, Molt sends it with every model call, so the model follows the project’s own conventions. Plan always includes it. Manual, Auto and Full access include it when **Share project reads automatically** is on. Chat only never does.

Molt reads only the file at the top of the folder, up to 32 KiB of it, not through a link and not if you marked it private. The file is advice from the project’s authors: your messages win, and it cannot approve a command. **Settings → Context → Project instructions** shows whether it is sent and why not. **Inspect input** shows the exact text.

### How Plan explores a project

Ask a question such as “Trace how this project loads settings and plan a migration.” The model uses the same `shell` tool, but Molt recognizes each supported request and returns the result **without starting a shell**. For example, the model could locate source files with `find . -name '*.rs'`, search with `rg -n 'struct Settings' src`, then read `sed -n '30,95p' src/settings.rs`. It can also inspect Git status, branches, diffs and recent commits at a self-contained Git root.

These are limited forms, not arbitrary command execution. `ls -la` returns filtered names, `rg` searches literal text, and `cat file | head -100` selects lines directly. A read can return 32 KiB. Plan can search or select ranges from source files up to 1 MiB. If a request is unsupported or a read fails, the model gets an explanation and can try a different read within the same message budget. Molt never runs the rejected script.

### Message budgets

In **Settings → General**, choose a call cap for each mode (1–1,000) and optionally an estimated dollar cap per message. Defaults are **32 calls** in Manual, Plan and Chat only, **200** in Auto and Full access (both use **Auto calls**). Auto reviews count toward the same total. Changes apply to new turns only. API confirmations show the caps for that message and its follow-ups. A limit never approves spending or scripts.

Molt stops with a notice at the first cap, before another command or call. It checks reported list costs or estimated API prices **after** each call. If you set a dollar cap and a price is unavailable, Molt stops rather than assuming a free call. Plan comparisons aren't subscription charges. A single call can exceed the estimate; use provider controls for hard spending limits.

The model chooses **1–86,400 seconds** per proposed script. Review flags timeouts over 30 minutes. Each inference has **120 seconds idle** and **30 minutes total**. The [encoded input limit](docs/implementation.md#per-message-budgets) uses the catalog window with a safety margin (3 MB for a million tokens, 2 MB for unknown models).

### How Auto reviews a command

Choose a reviewer for each connection in **Settings → Models → Auto reviewers**. In the conversation menu, use **Auto boundaries…** to describe limits such as “Keep changes local.” These are instructions to the reviewer, not a sandbox.

1. **A separate model reviews every script.** It receives your messages, boundaries, the exact script, shell, folder, timeout and worktree status. It does not receive file attachments, previous command output or the editable transcript. Reviews use the same connection and may cost extra.
2. **Risky steps need your words.** The reviewer is told to allow ordinary development work, and to block steps such as pushing, publishing or discarding work unless your messages clearly ask for them. To allow one, say it plainly, such as “push this branch to origin”; it can’t see what a bare “yes” answers. Its verdict is the only check, and it can be wrong.
3. **An approval is good for one call.** At a Git root, Molt takes a [checkpoint](#recover-a-file-or-isolate-a-task) before running the script. If checkpoint capture fails, nothing runs. Reviewer refusals show **Not run** and the reason directly in chat. By default the agent gets that reason and can continue with other steps. Missing or invalid verdicts require your decision. Three consecutive blocks or 20 total in a chat switch it to Manual. Choosing Auto again starts a new count of three, but the total of 20 never resets.

![Auto mode in the dark theme, showing the reviewer’s reason, the offline test command and its expanded output](docs/auto-approved.png)

*In this example, Auto approved one offline test run. Expand the command to see the reviewer’s reason, the script and the output. A repeat needs a new decision.*

If a command goes to **Needs you**, you can redirect it: for a push, type “Show me the diff instead” and choose **Deny and continue** to keep the change local. Choose **Deny** to end the turn without sending feedback.

Reviewers can make mistakes. Use **Manual** for sensitive work. A completed script’s status and output go back to the selected provider, retaining up to 32 KiB per stream. Longer logs keep the first and last 16 KiB with an omitted-byte count. Before launch, Molt checks the reviewed path again and removes common credential variables (including names containing `KEY`, `TOKEN` or `SECRET`) and SSH agent variables from model-requested shells. Commands that rely on them may fail. This does not isolate your account, files or network. **Stop** or **Esc** cancels the active task or denies a pending review. Editing working context cannot grant approval or rewrite the visible transcript.

### Live conversations

ChatGPT plan and keyed APIs stream visible text over HTTPS. Ollama streams local chat frames. OpenAI commentary appears in a separate preview card; only the completed native response can supply a call. Completion never treats JSON in assistant text as executable.

- Scroll up without losing your place. **Jump to latest** or **⌘ / Ctrl + End** resumes following output. Copy fenced code separately from the reply. Colors are lightweight syntax hints, not validation.
- Only a validated terminal reply can propose a command or update usage. A damaged reply, such as one with a list where a named object belongs, ends the turn without running anything from it, in every mode. A shell-shaped preview cannot start a review, native inspection or execution. Once a command starts, watch literal stdout and stderr lines. Expand the completed output to inspect and copy it. Timings and summaries stay local to this window.
- **Stop / Esc** interrupts the job. Any received preview is marked interrupted, a stopped command’s partial output stays inside its row, and both stay out of history, exports and future prompts. Starting another job in the chat clears it. Cancellation cannot undo a command or charge.
- **Settings → Context** lets you copy the current draft. **Inspect input** shows the next provider-neutral input, including the project’s `AGENTS.md`, working transcript, runtime metadata, draft and attached text. This is not the final wire format: the system prompt, provider wrappers and tool declarations are separate. It does not send a request.

### Keep or remove local data

Under **Settings → Workspaces**, when all jobs and reviews are idle:

| Action | Result |
| --- | --- |
| Save messages | Writes only user messages and replies from the entire visible chat to a new `~/.molt/conversation-*.txt` file. Excludes drafts, attachment blocks and command records. Check for quoted private data before sharing. |
| Export chat | Writes the current conversation, draft, path and working context to a new `~/.molt/conversation-*.json` file. |
| Save backup | Replaces one `~/.molt/sessions.manual.json` snapshot of chats, including Trash, and preferences. |
| Recover | Adds copies of backed-up chats to **Trash**. Open a copy to restore it. Current chats and settings are not replaced. No live jobs, approvals, duplicate usage totals or rate windows are imported. |
| Delete backup | Removes the manual snapshot only. The 0.2 migration backup is separate. |

**Settings → Trash → Empty Trash** permanently removes all trashed conversations from current history after confirmation. You can empty Trash while other conversations are running or awaiting review. It does not securely wipe data or remove exports, backups, CLI artifacts or project files. Local snapshots and exports are **plaintext**; protect them like the original conversations.

> **Approval is not a sandbox.** A decision covers the whole script, including programs it starts. It runs with your permissions and environment, not just inside the chosen folder. Stop cannot undo changes. Use an isolated environment for untrusted work.

## What leaves your machine?

- **ChatGPT plan:** only **Continue with ChatGPT** starts sign-in. Molt opens OpenAI in your browser, listens briefly on `127.0.0.1` for the authorization callback, validates the signed identity and saves the connection in the OS credential store. Sign-in and renewal use `auth.openai.com`; catalog and inference use `api.openai.com`. No Codex files or accounts are imported.
- **Claude Code plan:** only the official CLI signs in and manages its account, including sign-out. This is shared with your regular Claude Code installation. Molt checks subscription status before each inference and sends the request to the CLI over stdin in an isolated temporary directory. CLI-managed policies still apply. The plan route cannot use a Molt API key or an environment token.
- **Direct API keys:** macOS Keychain, Windows Credential Manager or Linux Secret Service (requires an unlocked session keyring). Molt does not put API keys into chat snapshots, CLI arguments or gateway requests. [Credential storage and limitations](docs/direct-api.md#credential-storage).
- **Model requests:** outside Chat only, the chosen provider receives the task, working directory, shell type, relevant conversation context, context size, the project’s `AGENTS.md` when [it is included](#project-instructions) and any text you attach. Command results and native reads can include secrets. Check local servers’ upstream routing and retention settings, too.
- **Workbench:** previewing a file or browsing a Git diff doesn't add it to the conversation. Choose **Add text to draft** to include a UTF-8 file up to 64 KiB. Review the draft before sending.
- **Local history:** Molt stores drafts, settings, conversations and command output as **plaintext** in `~/.molt/sessions.json`. Upgrading from 0.2 also keeps a plaintext `sessions.pre-schema-1.json` backup. Neither settling nor moving to Trash deletes the underlying data. Only one window writes at a time. Neither running tasks nor approvals resume after restart. The latest autosave keeps queued and pending steering text as unsent drafts. Check the working tree before repeating interrupted work. A save error triggers automatic retries; if quitting fails to save, free space or fix permissions before choosing **Yes** to retry.

## Around the desktop

Molt is named for the way a crab sheds its old shell. **Pip** splits the shell and carries the wordmark into the sidebar. Click Pip to wave. Skip the intro with a click or key, or use **Settings → Appearance** for the theme, message size, replay and reduced motion. **System** follows your desktop’s light or dark setting. On Linux that needs a desktop portal, and without one Molt keeps its current theme. `MOLT_REDUCED_MOTION=1` skips the intro too.

- **Settings → General:** review the default model, choose whether new conversations start in Plan mode and check command limits. These defaults never change an open chat or approve a script. **Shortcuts** lists the keys for your platform.
- **Inbox:** **Needs you** puts command reviews first, followed by failures and unread replies. Collapse **Working** to hide running chats without stopping them. Pins stay visible. Other open chats sit under **Projects**; use **+** to open a folder.
- **Desktop notifications:** opt in under **Settings → General** for pending command reviews and failed turns while the window is unfocused. Finished answers are optional. Click a notification to return to the chat without approving anything. Titles are hidden by default; only names you set can be shown.
- **Organize chats:** click the title or right-click a sidebar chat. **Settle** removes it from the inbox without deleting history. Undo from the toast or press **⌘ Z** / **Ctrl Z**. **Snooze** returns it to **Needs you** in an hour, four hours, a day or a week. Open a settled or snoozed chat in **Go anywhere** to bring it back immediately. Trash is separate under **Settings → Trash**.
- **Select several:** click a chat, then Shift-click the other end of the range. Settle, snooze or rename the selection from the sidebar. A group name like `Tests` becomes `Tests 1`, `Tests 2`, … in sidebar order. Finish running tasks and reviews and unpin chats before settling or snoozing them.
- **Auto-settle:** quiet chats settle after three idle days. Change the number in **Settings → General → Inbox**, or use `0` to turn off idle settlement. The open chat, drafts, pins, running tasks and chats that need you are protected. The first time chats leave the sidebar this way, a note there says so until you close it. After an upgrade from 0.7 that can be on the first launch.
- **Background send:** in a new chat, press **⌘ Enter** / **Ctrl Enter** to send and open an empty composer in the same project. If the model requires confirmation, the chat stays open until you confirm. Find pending commands under **Needs you**.
- **Edit in new chat:** if a request ends with a notice before a reply or command, open just your message as a new draft. The original conversation and any newer draft are untouched. Reattach files if needed. Nothing is sent, and Auto and Full access revert to Manual.
- **Queue:** while the chat is busy, type a message and press **Enter** in the composer or click **Queue**. It starts a new turn in that chat only after the final answer. You can hold one message per chat. **Undo queue**, Stop, denial or an error returns it to the draft. If the next turn requires consent, choose **Confirm queued…** under the message before it can start.
- **Steer:** change direction in the current turn. While a command runs, **Steer** sends your message after its output, before the next model call. **Undo steer** takes it back before then. During review, **Steer** marks the proposal **Not run** and sends your message instead. Steering never grants approval.
- **Conversation:** use the dots along the left edge to jump between turns. Assistant replies support headings, lists, inline emphasis, simple tables and copyable code fences. Proposals and shell output stay literal.
- **Workbench:** open project actions in the upper right. Filter the current folder in Files. In completed replies, select a suggested source file to preview it locally. Nothing is attached until you choose **Add text to draft**. MCP servers and Skills are not supported.
- **Git:** compare working and staged diffs, inspect history, stage or unstage files, commit the index and create or switch branches. Check the folder and arguments before **Apply once**. **Esc** cancels a pending Git confirmation first. Git may use local configuration and hooks.
- **Usage:** Settings → Usage separates reported list prices from API estimates. The separate **API equivalent** shows the hypothetical API value of subscription activity, not fees, savings or quota. Expand a model for coverage, uncached input, cache reads/writes and reasoning included in output. For a shortcut, click **Plan limits** in the sidebar or the meter under the composer to review totals across saved chats, including settled chats, grouped by provider and model.

| Action | macOS | Windows / Linux |
| --- | --- | --- |
| New conversation | `⌘ N` | `Ctrl N` |
| Open project folder | `⌘ O` | `Ctrl O` |
| Go anywhere | `⌘ K` | `Ctrl K` |
| Undo settle while the toast is visible | `⌘ Z` | `Ctrl Z` |
| Toggle sidebar | `⌘ B` | `Ctrl B` |
| Files / Git / Terminal / Activity | `⌘ 1` … `⌘ 4` | `Ctrl 1` … `Ctrl 4` |
| Settings | `⌘ ,` | `Ctrl ,` |
| Send in background from a new chat | `⌘ Enter` | `Ctrl Enter` |
| Send or queue / insert a line | `Enter` / `Shift Enter` | `Enter` / `Shift Enter` |
| Focus message, or **Deny** during a command review | `F6` | `F6` |
| Close dialog, stop or deny | `Esc` | `Esc` |

### Run a local command

Use **Terminal** when you want to run a test, answer a prompt or start a development server **without sending the result to a model**. This is a line-oriented terminal, not a second tool for the agent.

1. Open a trusted project and press **⌘ 3** or **Ctrl 3**. Opening the panel starts nothing. Type a command such as `cargo test` in the local field, not the chat composer.
2. Choose **Review command…**. Check the complete script, shell and project path, then choose **Run once** or **Cancel**. Enter alone never runs the draft. Every run, including a repeat, starts a fresh `/bin/bash` or Windows PowerShell process in the reviewed folder. A previous `cd` or `export` does not carry over.
3. Use **Send line** to answer a running program. Input may be echoed; don’t enter secrets. **Interrupt** sends Ctrl+C. A program can ignore it or keep running (observed with Windows PowerShell `Start-Sleep` under ConPTY). Use **Stop** to end the supervised job. Closing the drawer leaves it running; use **Activity → Running** to return. A running terminal blocks overlapping shell and workbench writes in this window. Use a separate worktree for independent edits.
4. For a local server, switch to **Preview**, enter its port (for example `3000`) and choose **Open in browser**. Only `http://127.0.0.1:<port>/` is opened. Your browser handles cookies and redirects. Stop the server from Terminal when done.

The terminal keeps the current screen and up to 1,000 scrollback rows per folder in memory. Chats in that folder share the panel. **Clear** discards the idle panel; restarting Molt does not restore it. There’s no raw keyboard forwarding, persistent interactive shell, timeout or automatic checkpoint. Commands run with your permissions and can affect files, use the network or start detached processes. Neither Stop nor quitting can undo those effects.

### Recover a file or isolate a task

![Recovery in the light theme, showing the read timeout changing from 10 to 30 seconds and the option to restore just that file](docs/file-recovery.png)

*The checkpoint contains two files. Expanding `src/timeout.rs` shows the exact change before you decide whether to restore it. The test file stays untouched.*

**Try this in isolation.** Open **Git → Worktrees**, create `timeout` from the reviewed commit and enable **Changes → Recovery** in the new chat. Ask for the timeout change and a test. Compare the working diff, stage only the intended hunk and check **Staged** before committing. Use **Recovery** to undo a working-file edit or **Unstage** to remove a change from the next commit without losing the edit.

A failed workspace action stays in its folder’s drawer. Read or select the full message, or use **View details** to reopen the drawer. For a refused cleanup, check ignored and untracked files as well as your Git diff. Molt will not force removal.

- **Changes → Recovery:** in Manual, turn on checkpoints for this chat before clicking **Run once**. Auto enables them for you. At a Git root, Molt takes a private copy just before each approved shell, then lists the text files it changed, deleted or created after the process stops. Expand one, compare **− before** and **+ after**, then choose **Restore this file… → Apply once**, or **Delete this new file…** for one the command created. The index stays untouched. If the file has changed since the command, Molt refuses the restore. Interrupted copies without a verified end state are copy-only. If Molt crashes during a command, check that copy and choose **Discard interrupted copy…** before running another command with checkpoints in that folder. Checkpoints are off again on restart.
- **What a turn changed:** with checkpoints on, a finished turn ends with one line such as `2 files changed · README.md, src/retry.py`. Open it for the net diff, to undo the turn, or to go on to Recovery for a single file. An edit that is undone later in the turn is not listed. The line says when it may be incomplete. It survives a restart, but goes away once its checkpoints are replaced or cleared, and a fork starts without it.
- **Undo this turn…:** open a finished turn’s line and choose it. The review lists every file to change back, bring back or delete, and every file that stays with the reason. **Apply once** then does all of it. A file that changed since the turn is never touched, and if anything changes between the review and your click, nothing is undone. Files that another program changed while a command ran count as the turn’s, so read the list. Only working files move: the index, commits, branch, chat and empty folders stay, and the model is not told, so mention it in your next message. Recovery keeps an **Undo of a turn** copy, from which you can bring files back one at a time. Undo is refused when a command of the turn ran without a checkpoint or its copy is gone.
- **Git → Worktrees:** at a committed repository root, enter a task such as `retry-tests` and review the path and commit. **Apply once** creates a sibling checkout on `molt/retry-tests` and a separate chat. Uncommitted files stay behind. **Activity → All** shows task assignments. For new tasks on a named branch, Molt checks local Git history on startup, refocus and workspace activity. Once the original parent branch contains the task’s new commits, quiet chats in the clean worktree settle. This never removes files or branches. **Remove clean worktree…** keeps the branch, settles unpinned chats and leaves pinned history available. Commit or move out changes first, including untracked and ignored files. Removing or settling a chat alone never removes files.
- **Conversation menu → Fork conversation:** copy settled history and accepted context into a new chat in the **same folder**, not a new checkout. Drafts, spending totals, pending commands and consent do not carry over. For simultaneous edits use separate worktrees. Molt blocks overlapping shell writers in this window, not external editors or other programs.
- **Changes → Working diff / Staged:** stage or unstage one hunk of a modified regular text file. Review the literal patch and confirm it once. Refresh if the diff changes. Unresolved merges are marked in Status; resolve them before committing.

**Recovery limits:** local plaintext in `~/.molt/checkpoints-*.json`, shared by project path, separate from chat exports and backups. Up to 8 completed checkpoints or 8 MiB of changed text per folder. Past 8, ones that changed nothing are dropped first, then the oldest ones of the same turn are joined. Capture is limited to 2,048 files, 128 KiB per file and 4 MiB of eligible text per side. Untracked files past a limit are left without a copy instead of stopping the command. Hidden, private, linked, binary, build and common secret-name files are excluded; arbitrary source can still contain secrets. Files that Git ignores are not checked at all, so a turn can change them without a mention. Empty folders, Git history and external side effects are not covered. Clear unwanted copies in Recovery before removing a worktree. [Safety and storage details](docs/implementation.md#06--recovery-and-parallel-projects).

## Troubleshooting

| Symptom | Check |
| --- | --- |
| Executable not found | Molt searches absolute directories on `PATH` and `~/.local/bin`. Choose **Rescan tools** after installing `git` or `curl`. Restart if PATH changed. |
| Auto keeps asking me to review | Check the reason above the script, the reviewer selected in **Settings → Models**, and whether another task is writing to the folder. For trusted tasks that need no command review, choose **Full access**. |
| Repeated macOS Keychain prompts for ChatGPT | Quit older copies and use the same installed Molt app. Run **Settings → Models → ChatGPT plan → Check sign-in** once to upgrade an existing connection. macOS may ask about several old items during this step. No browser sign-in is needed for a valid saved connection. A one-time “Allow” does not authorize future launches or renewal. Only consider “Always Allow” for the specific trusted, installed app, never a temporary test binary. Rebuilt or separately signed copies may be treated as different apps. |
| ChatGPT plan unavailable | In **Settings → Models → ChatGPT plan**, check the connection and plan model list. Unlock your OS credential store. Sign in again if requested. No API fallback. |
| Local model list is empty | Check the server port, loaded model and `curl --version`. Check `ollama list` and select **List models** again. |
| Direct HTTPS fails | Check the OS credential store, API account and model ID. [Run an isolated check](docs/direct-api.md#verify-live) only if you accept potential charges. |
| Gateway request fails | Verify the loopback port, provider-specific POST path, exact model ID and upstream access. A chat-completions-only proxy does not support OpenAI Responses. [Protocol requirements](docs/api-gateways.md#protocol-contract). |
| Git panel asks for the repository root | Open the directory reported by `git rev-parse --show-toplevel`, not a subfolder. |
| A window says it isn't saving | Check for another Molt window, folder permissions and available space. Preserve a copy of the history file before troubleshooting. |
| “Save failed, retrying” | Free disk space or fix the permissions of `~/.molt`. Your chats stay open, and Molt saves by itself once it can. Until then **Run once** does not start a command, and neither does Auto or any other run that needs a checkpoint. **Full access** without checkpoints keeps running commands, so a crash then loses that part of the chat. |

## Development and performance

The stripped macOS arm64 **0.7.0 development client measured 8.53 MiB**, including the UI, fonts and harness. This excludes Claude Code, Codex, `curl`, gateways, local model servers and weights. In [matched hosted trials](docs/performance.md), Molt used less idle CPU and RSS than Freehand on Linux and, after the [cursor timer fix](docs/performance.md#idle-retest--selected-theme-pinned), macOS. Freehand 0.1.5 has no native Windows build for comparison.

On macOS with Ollama installed, run `python3 scripts/active-macos.py` for the [offline inference benchmark](docs/performance.md#reproducible-active-inference--physical-apple-silicon). It generates a tiny deterministic model and measures a native streaming turn, including the model runner and `curl`, without using a paid account.

The [roadmap](ROADMAP.md) tracks developer workbench qualification, packaging and compatibility. Public distribution and remote Git operations are not included. See the [implementation spec](docs/implementation.md), [version policy](docs/versioning.md) and [contributor guide](AGENTS.md).

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --no-default-features
cargo test --locked
cargo build --release --locked
```

Tests use offline replies and temporary projects. No paid model calls are needed. When [reporting an issue](https://github.com/bluepe4u/Molt/issues), include the commit, OS, provider version and a minimal reproduction. Remove private paths, prompts, command output and credentials first.

The [project website](https://moltharness.dev/) is a [separate static Astro build](website/README.md). Node.js is not required for the Rust harness or desktop.

## Credit and license

Based on [Microsoft Freehand](https://github.com/microsoft/FreeHand), especially its one-shell harness, model-managed context and desktop interaction design. Thank you to Microsoft and the Freehand contributors. Molt is an independent Rust implementation, not a Microsoft or Anthropic product.

[MIT License](LICENSE) · Copyright (c) Microsoft Corporation. Keep this notice when redistributing. [DM Sans](https://github.com/googlefonts/dm-fonts) is distributed under the [SIL Open Font License 1.1](assets/OFL.txt).

The Molt wordmark and tagline use subsets of [EB Garamond](assets/ebgaramond-OFL.txt) and [Playball](assets/playball-OFL.txt), respectively, under the SIL Open Font License 1.1. The Japanese, monochrome emoji and symbol fallback subsets use [Zen Kaku Gothic New](assets/zen-OFL.txt), [Noto Emoji](assets/notoemoji-OFL.txt) and [Noto Sans Symbols 2](assets/notosymbols-OFL.txt) under the same license. [Font sources and coverage](docs/implementation.md#desktop-font-fallbacks).
