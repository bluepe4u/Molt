# Molt

**More from your model. Less from your harness.**

Molt is a minimal AI harness for frontier models, written in Rust. It gives the model **one shell tool**, a [short runtime description](src/prompt.txt), a usage meter and **control over its own working context**. The model decides how to solve the task. You choose whether to review each script yourself, delegate review in **Auto**, or work without shell execution.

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
- **Review before execution.** Manual asks you to check each exact script and working directory, even on a repeat. Opt-in Auto delegates individual decisions to a separate reviewer. Approved scripts run with your permissions. [Review is not a sandbox.](#command-approvals)

> **0.8.0 · In development.** Build from source or [verify a native test package](docs/install.md). The macOS arm64 build has been tested locally. [CI](https://github.com/bluepe4u/Molt/actions) targets macOS, Windows and Linux. [Automated desktop interactions](docs/performance.md#desktop-qualification--07-development) passed on all three. Manual platform checks and live provider qualification remain open. CI packages are for testing, not signed releases.

## What you can do

[Agent modes](#command-approvals) · [Inbox and follow-ups](#around-the-desktop) · [Providers](#connect-a-model) · [Terminal](#run-a-local-command) · [Recovery and worktrees](#recover-a-file-or-isolate-a-task) · [Privacy](#what-leaves-your-machine) · [Roadmap](ROADMAP.md) · [Changelog](CHANGELOG.md)

| I want to… | Where to start | What happens |
| --- | --- | --- |
| Keep working while a task runs | `⌘ Enter` / `Ctrl Enter` in a new chat | Send in the background and open a fresh composer in the same project. **Needs you** collects reviews, failures and unread replies. |
| Change direction mid-task | **Steer** or **Queue** | Steer the current turn after command output, or queue a new turn for after the final answer. Neither button approves a command. |
| Delegate routine command reviews | **Auto** in the composer | A separate reviewer can approve individual scripts. Flagged commands still come to you. [See an example](#how-auto-reviews-a-command). |
| Compare two approaches | **Conversation menu → Fork conversation** | Start with the same accepted context and visible history. The fork shares the folder, not pending commands, billing consent or accumulated spend. |
| Make changes in parallel | **Git → Worktrees** | Create a separate chat, branch and sibling checkout from a reviewed commit. Track approvals and running tasks across projects in **Activity**. |
| Understand a proposed edit | **Changes → Working diff** | Compare a file with the index. Review one hunk and stage it without staging unrelated edits. **Staged** shows what would go into a commit. |
| Undo one file, not a whole task | **Changes → Recovery** | Opt in before approving a script. Compare tracked text before and after, then restore a single file if it still matches the recorded result. |
| Run a command myself | **Terminal** · `⌘ 3` / `Ctrl 3` | Review the exact command and directory, run it once and answer prompts. Return to a running process from **Activity**. Terminal output stays out of the chat. |
| Preview a development server | **Preview → Open in browser** | Enter the port of an existing local server. Molt opens the loopback address in your default browser without starting a server itself. |
| Keep a review read-only | **Plan** in the composer | Allow supported native project reads without shell execution. Choose **Chat only** to send no project data. |
| Check what the model will see | **Settings → Context → Inspect input** | Inspect the working conversation and draft locally. The visible history can be longer than the working context. |
| Check costs and limits | **Settings → Usage** | Compare reported usage, API estimates and the hypothetical API value of CLI calls. **Plan limits** shows provider observations separately. |
| Keep a local copy | **Settings → Workspaces** | Export one conversation or save a manual backup. Recover chats into Trash without replacing the current workspace. These copies do **not** back up repository files. |

## Your first conversation

Open a trusted folder with **⌘O / Ctrl+O**. On first run, **Explore files** works offline without an account. Choose **Set up models** to open **Settings → Models**, or **Not now** to keep typing. **Use here and for new chats** applies a model to the first empty chat and sets the default. If you’ve started a draft, changing the default leaves it alone.

- **Codex / ChatGPT:** install the official Codex CLI. Use **Check sign-in** in the connection panel. Only **Sign in with Codex** opens a browser through the CLI.
- **Claude Code:** a detected executable is not proof of sign-in. Use `claude auth login` in a terminal. After installing a tool, choose **Rescan tools**. Restart Molt if the system PATH changed.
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

To open a specific trusted folder, use `cargo run --release --locked -- "/path/to/project"`. Without a folder, Molt resumes the last chat or starts in the current directory on first launch. The built executable is `target/release/molt` (`molt.exe` on Windows).

<details>
<summary><strong>Platform dependencies</strong> — macOS, Windows and Linux</summary>

| Platform | Requirements |
| --- | --- |
| macOS | Xcode Command Line Tools and `/bin/bash`. |
| Windows | Rust MSVC toolchain, Visual Studio C++ Build Tools and Windows PowerShell and a ConPTY-capable Windows version for Terminal. For Claude Code, check its [Windows prerequisites](https://code.claude.com/docs/en/setup). |
| Linux | X11 or Wayland, OpenGL, `/bin/bash`, a desktop file portal and a portal backend for your desktop. |

On Ubuntu, install the build and desktop dependencies:

```sh
sudo apt install build-essential pkg-config libxkbcommon-dev libxkbcommon-x11-0 libwayland-dev libx11-dev libgl1-mesa-dev xdg-desktop-portal
```

</details>

### Try a first review

1. Choose **Work in** and open a trusted Git repository at its root. Click the branch icon to inspect changes locally.
2. Pick a [provider and model](#connect-a-model) in the composer. Keep **Manual** selected. To review even native read proposals, turn off **Share project reads automatically** in Settings → General.
3. Try: *“Propose `git diff --stat` and summarize the changed files. Don't edit anything.”*
4. With automatic sharing on, Molt can answer this exact request without a shell. If a review appears, check the **actual** script, folder, shell and timeout. Choose **Run once** to send the result to that provider, or **Deny** to end the request.
5. To ask for another approach without running the script, enter a reason and choose **Deny and continue**. To change the script yourself, choose **Edit** → **Save for review**. Check the replacement before choosing **Run once**. The provider receives the edited script with the result.

Prefer to start without commands? Choose **Plan**, attach a short text file with **+**, and ask the model to explain it.

## The independent harness

Molt owns the loop, not the window or the model provider. It sends the working conversation, a [short runtime description](src/prompt.txt) and a meter. The model either answers or proposes one shell script. Molt validates each proposal and applies the [selected mode](#command-approvals). Supported native reads can return results without a shell. A script only runs after a decision for that exact call. There is no built-in planning strategy or automatic summarizer.

| Route | Who does what? |
| --- | --- |
| **Direct · Ollama** | Molt sends native chat messages and a single `shell` function to the local endpoint. Use a model supporting tools for Manual, Auto or Plan. Chat only sends no tool definition. Text that looks like JSON is still an answer. |
| **Native API · [Direct HTTPS](docs/direct-api.md)** | Molt sends Anthropic Messages, OpenAI Responses or Gemini generateContent over verified HTTPS. A separate OS-stored API key and explicit per-turn confirmation are required. |
| **Native API · [local gateway](docs/api-gateways.md)** | You supply a trusted gateway for upstream access. No subscription fallback; no OS-stored key is sent to a gateway. |
| **Subscription bridge · Codex** | The official Codex CLI handles ChatGPT sign-in and inference. Molt checks login type before each request and rejects native tool events. |
| **Subscription bridge · Claude Code** | Molt runs the outer loop and reviews scripts. The official Claude CLI handles inference and authentication, using a strict text proposal rather than the direct tool protocol. |
| **Provider-assisted · Ultracode** | After confirmation, Claude Code can also orchestrate its own workflow agents. That inner loop is not the minimal Molt harness. |

**Try it without the desktop.** The [terminal example](examples/headless.rs) uses the same [Rust library](src/lib.rs), not a separate agent. The first command runs offline. The second requires a running local Ollama server, `curl` and the named model already installed. Substitute your own model and trusted folder.

```sh
cargo test --locked --no-default-features
cargo run --locked --no-default-features --example headless -- qwen3-coder:30b . "List the top-level files and explain the layout."
```

The example hosts one task in memory. Read the script, directory and timeout before typing the displayed `run N` confirmation. Each repeat needs another decision. Piped input cannot approve. No Claude Code, display server or Molt account is needed. For an offline replacement backend see [the harness tests](tests/harness.rs).

For compatibility the example defaults to 32 calls, no dollar threshold, 600 seconds per script, five minutes per inference and 2 MB input. To change a limit, put its flag and value before the route or model, for example `--max-calls 80 --command-timeout-max-s 3600`. Other flags: `--max-usd`, `--inference-idle-s`, `--inference-total-s`, `--max-input-bytes`.

### Working context is not history

Each approved script gets a **temporary plaintext copy** of the working context at `$MOLT_TRANSCRIPT` (PowerShell: `$env:MOLT_TRANSCRIPT`). The model can use its one shell to remove, condense or reorder earlier entries in that file. The next request includes the edited prefix plus the actual command and result. A valid reply commits the edit. A bad edit, failed inference or cancellation leaves the prior accepted context in place. The original chat stays visible. Compare entry counts in **Settings → Context**.

The file is private to the job by design, not a sandbox: a script and programs it starts can read the working conversation. Molt removes the temporary directory on normal completion. See the [protocol and limitations](docs/implementation.md#independent-harness-before-streaming) and [0.2 backup and downgrade instructions](docs/versioning.md#storage-and-protocol-versions).

## Connect a model

Choose the provider **before the first message**. Each chat stays with that provider, so changing models doesn't silently forward the conversation to another service. Start a second chat to run a different provider at the same time. Use **Settings → Models → Change default** to pick a model and effort for future chats. Confirm with **Use for new conversations**.

Click the model name in the composer to search by name, version or provider. Click a result or use **↑ / ↓** and **Enter** to apply it immediately. Pick a reasoning effort the same way by clicking the bar at the bottom. **Esc** closes the list without selecting anything. None of these actions sends the draft.

Hover over a row to star it, or use **⌘D / Ctrl+D** on the highlighted result. The active provider comes first, then saved API profiles before other built-in choices. Group headings distinguish CLI billing, ChatGPT plan access, separate API billing and local models. Each group shows current models, with favorites and recent choices first within each generation. **More models** reveals older versions for that provider alone. Search includes older models even when collapsed; try `Opus 4.6`, `ChatGPT` or `Ollama`.

| Provider | What to run | What to select in Molt |
| --- | --- | --- |
| [Claude Code](https://code.claude.com/docs/en/setup) | Install the current native CLI. Run `claude auth login`, then `claude auth status`. For a subscription, select an eligible Claude account rather than API billing. | Versioned Sonnet, Opus, Haiku and Fable choices, including older releases. Available effort levels vary by model. |
| [Codex / ChatGPT](https://developers.openai.com/codex/cli/) | Install the official native Codex CLI. | **Settings → Models → Codex / ChatGPT → Check sign-in**. Choose a supported model. |
| [Direct HTTPS](docs/direct-api.md) | No CLI or gateway required. Use a provider API account. | **Settings → Models → Direct API**: save a key to the OS store, choose a model and add the profile. **Verify live…** is optional and may incur charges. |
| [API gateways](docs/api-gateways.md) | Run a trusted loopback gateway with native API support and upstream authentication. | **Settings → Models → API gateways**: add the protocol, port and model ID, then pick the API group in a new chat. |
| [Ollama](https://ollama.com/) | Start the local server at `127.0.0.1:11434` with an installed chat model. | Use **List models** to replace the example tags with your installed models. |

Saved and built-in catalogs are not proof of access. A fresh install starts with Sonnet 5.5 at High. Older chats keep their saved aliases or exact model IDs. If the CLI rejects a version, choose one your account supports; Molt won’t retry with another model.

**Fable billing on the Claude Code route.** [Claude Code print mode can spend usage credits without prompting](https://code.claude.com/docs/en/model-config#fable-and-usage-credits). Molt checks `claude auth status --json` before sending. **Max** users review their subscription route. **Pro** users must explicitly choose **Use credits for this turn**. Consent covers that message and its follow-ups (within the displayed [message budget](#message-budgets), including non-Fable Auto reviews but excluding internal workflow calls), not the next message or any shell command. Cancel keeps the draft. Molt rechecks the tier before each call and blocks unverified plans, changed tiers and ambiguous API overrides. Claude controls actual limits, extra usage and charges; Molt cannot check a credit balance.

<details>
<summary>See the Pro confirmation with a simulated account</summary>

<img src="docs/fable-review.png" width="450" alt="Claude Fable 5.2 asking a Pro user to confirm credit use for one turn">

</details>

**Ultracode.** On Claude Code 2.1.284+ and models supporting Extra high, toggle [Ultracode](https://code.claude.com/docs/en/model-config#adjust-effort-level) independently of effort. All displayed levels, including **Max**, remain selectable. Molt remembers the setting, not permission. Confirm each message to let Claude run [autonomous workflows](https://code.claude.com/docs/en/workflows) during that turn and its follow-ups. On Fable Pro, the same prompt also asks for credit consent. Cancel keeps your draft.

Workflow agents reason over supplied context without native shell or file tools. Workflow consent does not approve shell commands. The chat’s [approval mode](#command-approvals) still applies. A workflow can make many internal calls, consume substantial tokens and leave scripts and transcripts under Claude Code’s data directory. Neither the Molt request limit nor its token goal caps that cost. Claude decides when to start a workflow; availability depends on your account and managed policies.

**ChatGPT via Codex.** Use **Check sign-in** in **Settings → Models → Codex / ChatGPT**. If signed out, choose **Sign in with Codex** and keep the page open. The CLI owns the browser flow. Molt does not replace a different login or fall back to API billing. Each request uses an ephemeral, restricted Codex process in a temporary folder with native shell and file tools disabled. Model availability and actual plan use depend on your CLI account.

**Tried the abandoned direct sign-in preview?** Its chats and drafts remain readable, never forwarded to Codex. Replace the default and start a new chat. See [preview cleanup](docs/versioning.md#storage-and-protocol-versions).

Ollama needs `curl` 7.76+ and unauthenticated loopback access. Molt doesn't download models or fall back to another service. Ollama does not use provider API keys. Model listing is on demand and sends no transcript.

<details>
<summary>See the model and effort picker</summary>

<img src="docs/model-picker.png" width="384" alt="Claude Code and Codex models with Claude Opus 5.5 selected, Ultracode on, and effort set to Max">

</details>

### Connections through 1.0

Open **Settings → Models**, or choose **Manage models** in the picker or Go anywhere. Select a connection to see setup instructions or edit saved models. **Rescan tools** looks for executable files only. Opening the overview never signs you in, sends a prompt or changes the default.

- **Available to set up** means Molt supports the route but has no saved model for it. A built-in default or example isn’t an account.
- **Configured** counts saved model IDs, not credentials. **CLI found** means the executable was detected. **Listed** means the local server returned the model name on request.
- **Unverified** means the overview cannot confirm live model access. Check your account with the provider. Direct API **Check** only checks local storage; **Verify live…** is separate and potentially billable.

| Family | Subscription | API or local route |
| --- | --- | --- |
| Claude Code | Official CLI, using its configured account | Messages via direct HTTPS or gateway |
| OpenAI / ChatGPT | Official Codex CLI with ChatGPT sign-in | Responses via direct HTTPS or gateway |
| Gemini / Antigravity | Planned, subject to supported access | generateContent via direct HTTPS or gateway |
| Ollama | Not required | Local Ollama server available |

**API billing is separate.** Profiles send nothing when saved. Before each message, confirm the model and destination for that turn and its follow-ups. Shell scripts still need individual approval. The 48 [model profiles](src/provider/api/models.json) specify reasoning controls, context limits and text rates. Unknown model IDs use provider defaults. [Setup and live verification](docs/direct-api.md#verify-live) are separate from offline tests. No live cloud account has been verified for this build.

Eligibility and promotional credits depend on the provider and account. Old LM Studio history and drafts remain on disk, but that transport is retired. Start a new conversation and explicitly choose a supported provider; Molt does not forward old history.

<details>
<summary>See the connections in Settings → Models</summary>

![Models settings with a default model, subscription and local connections, separate API billing, and Auto reviewer selectors](docs/connections.png)

</details>

<details>
<summary>How subscription status, plan limits and costs work</summary>

On the Claude Code route, Molt starts a fresh `claude -p` process for each inference. It disables project customizations and built-in tools (except `Workflow` after explicit Ultracode confirmation), and requests no CLI session persistence. Use a CLI supporting `--safe-mode`, `--restricted` and `--permission-prompts none`. Managed organizational policies can still apply.

Open **Plan limits** in the sidebar or **Settings → Usage**. Token counts and API-equivalent prices are separate from subscription allowances. Neither a token goal nor a displayed balance is a spending cap.

- **Claude Code → Check account** checks sign-in and subscription tier. It does not refresh quota. The saved rate windows are anonymous observations from past requests and can span accounts. Use `/usage` in Claude Code for current limits. Claude controls eligibility, retention and billing; review [Anthropic’s terms](https://code.claude.com/docs/en/legal-and-compliance).
- **ChatGPT plan → Manage usage** opens ChatGPT settings. Review the account’s limits and credits there.

Neither action sends a prompt or starts a model. No polling. Refresh after switching accounts. Manual checks stay in memory only while this panel is open. Percentages disappear after 15 minutes or at reset. Missing reports mean unknown, not zero.

</details>

## Command approvals

Choose a mode with the shield button in the composer. The choice applies to this chat.

| Mode | Project access and command review |
| --- | --- |
| **Manual** · default | Share supported native reads when **Settings → General → Share project reads automatically** is on. Otherwise review every proposal. Every actual shell invocation needs a fresh **Run once** decision, even for an identical repeat. |
| **Auto** · opt-in | Run a proposed script without asking you only after a separate reviewer approves that exact call. Enables checkpoints. Resets to Manual on restart and fork. |
| **Plan** | Share supported native project reads, regardless of the Manual setting. No shell execution. |
| **Chat only** | Use a separate draft and the current Chat only exchange, not prior project context, attachments or the project path. No tools. |

Automatic sharing in Manual is **on for new desktop profiles, off on upgrade**. Old Ask and Auto inspect chats open in Manual; old Plan chats and the old startup option become Chat only. Switch back to a project-enabled mode to access a previously attached draft. Chat only starts fresh after restart or a project-enabled turn. The visible transcript stays intact.

[Native reads](docs/implementation.md#native-project-reads) include `pwd`, `ls`, `cat`, `head`, `tail`, a single `sed` line range, literal `grep` search, and selected Git status, diff, log and show requests. Molt answers exact forms without evaluating a shell script. File names are filtered, **not** file contents or commit messages. Use Chat only for sensitive projects.

### Message budgets

In **Settings → General**, choose a call cap for each mode (1–1,000) and optionally an estimated dollar cap per message. Defaults are **32 calls** in Manual, Plan and Chat only, **200** in Auto. Auto reviews count toward the same total. Changes apply to new turns only. API, Fable and Workflow confirmations show the caps for that message and its follow-ups. A limit never approves spending or scripts.

Molt stops with a notice at the first cap, before another command or call. It checks reported list costs or estimated API prices **after** each call. If you set a dollar cap and a price is unavailable, Molt stops rather than assuming a free call. CLI comparisons aren't subscription charges. A single call can exceed the estimate; use provider controls for hard spending limits.

The model chooses **1–86,400 seconds** per proposed script. Review flags timeouts over 30 minutes. Each inference has **120 seconds idle** and **30 minutes total**. The [encoded input limit](docs/implementation.md#per-message-budgets) uses the catalog window with a safety margin (3 MB for a million tokens, 2 MB for unknown models).

### How Auto reviews a command

Choose a reviewer for each connection in **Settings → Models → Auto reviewers**. In the conversation menu, use **Auto boundaries…** to describe limits such as “Keep changes local.” These are instructions to the reviewer, not a sandbox.

1. **Molt checks the proposal first.** A flagged operation, such as a force push, goes straight to **Needs you**. Read the literal script and folder. Warning labels are hints and can miss hazards.
2. **A separate model reviews other proposals.** It receives your messages, boundaries, the exact script, shell, folder, timeout and worktree status. It does not receive file attachments, previous command output or the editable transcript. Reviews use the same connection and may cost extra.
3. **An approval is good for one call.** Molt takes a [checkpoint](#recover-a-file-or-isolate-a-task) before running the script. If checkpoint capture fails, nothing runs. A reviewer refusal goes back to the agent with a reason and appears in **Activity → Blocked**. Missing or invalid verdicts require your decision. Three consecutive blocks or 20 total in a chat switch it to Manual.

![Auto mode in the dark theme, showing the reviewer’s reason, the offline test command and its expanded output](docs/auto-approved.png)

*In this example, Auto approved one offline test run. Expand the command to inspect the script and output. A repeat needs a new decision.*

If a proposed push goes to **Needs you**, type “Show me the diff instead” and choose **Deny and continue** to keep the change local. Choose **Deny** to end the turn without sending feedback.

Reviewers can make mistakes. Use **Manual** for sensitive work. A completed script’s status and output go back to the selected provider, capped at 32 KiB per stream. **Stop** or **Esc** cancels the active task or denies a pending review. Editing working context cannot grant approval or rewrite the visible transcript.

### Live conversations

The desktop shows **Receiving · Preview only** while an answer is in flight. For normal Claude Code requests this uses public text deltas. Ollama sends streamed chat frames. Codex previews completed assistant messages while waiting for turn completion. **Direct HTTPS and local gateways** stream public text via Anthropic Messages, OpenAI Responses and Gemini SSE. Ultracode still waits for a validated complete response. Molt never retries a paid call to change its transport.

- Scroll up without losing your place. **Jump to latest** or **⌘ / Ctrl + End** resumes following output. Copy fenced code separately from the reply. Colors are lightweight syntax hints, not validation.
- Only a validated terminal reply can propose a command or update usage. A shell-shaped preview cannot start a review, native inspection or execution. Once a command starts, watch literal stdout and stderr lines. Expand the completed output to inspect and copy it. Timings and summaries stay local to this window.
- **Stop / Esc** interrupts the job. Any received preview is marked interrupted and stays out of history, exports and future prompts. Starting another job in the chat clears it. Cancellation cannot undo a command or charge.
- **Settings → Context** lets you copy the current draft. **Inspect input** shows the next provider-neutral input, including the working transcript, runtime metadata, draft and attached text. This is not the final wire format: the system prompt, provider wrappers and tool declarations are separate. It does not send a request.

### Keep or remove local data

Under **Settings → Workspaces**, when all jobs and reviews are idle:

| Action | Result |
| --- | --- |
| Export chat | Writes the current conversation, draft, path and working context to a new `~/.molt/conversation-*.json` file. |
| Save backup | Replaces one `~/.molt/sessions.manual.json` snapshot of chats, including Trash, and preferences. |
| Recover | Adds copies of backed-up chats to **Trash**. Open a copy to restore it. Current chats and settings are not replaced. No live jobs, approvals, duplicate usage totals or rate windows are imported. |
| Delete backup | Removes the manual snapshot only. The 0.2 migration backup is separate. |

**Settings → Trash → Empty Trash** permanently removes all trashed conversations from current history after confirmation. You can empty Trash while other conversations are running or awaiting review. It does not securely wipe data or remove exports, backups, CLI artifacts or project files. Local snapshots and exports are **plaintext**; protect them like the original conversations.

> **Approval is not a sandbox.** A decision covers the whole script, including programs it starts. It runs with your permissions and environment, not just inside the chosen folder. Stop cannot undo changes. Use an isolated environment for untrusted work.

## What leaves your machine?

- **Subscription CLIs:** Claude Code and Codex manage their own logins. Molt does not import credentials or operate a login service.
- **Direct API keys:** macOS Keychain, Windows Credential Manager or Linux Secret Service (requires an unlocked session keyring). Molt does not put API keys into chat snapshots, CLI arguments or gateway requests. [Credential storage and limitations](docs/direct-api.md#credential-storage).
- **Model requests:** outside Chat only, the chosen provider receives the task, working directory, shell type, relevant conversation context, usage meter and any text you attach. Approved command results and native reads can include secrets. Check local servers’ upstream routing and retention settings, too.
- **Workbench:** previewing a file or browsing a Git diff doesn't add it to the conversation. Choose **Add text to draft** to include a UTF-8 file up to 64 KiB. Review the draft before sending.
- **Local history:** Molt stores drafts, settings, conversations and command output as **plaintext** in `~/.molt/sessions.json`. Upgrading from 0.2 also keeps a plaintext `sessions.pre-schema-1.json` backup. Neither settling nor moving to Trash deletes the underlying data. Only one window writes at a time. Neither running tasks nor approvals resume after restart.

## Around the desktop

Molt is named for the way a crab sheds its old shell. **Pip** splits the shell and carries the wordmark into the sidebar. Click Pip to wave. Skip the intro with a click or key, or use **Settings → Appearance** for dark/light themes, message size, replay and reduced motion. `MOLT_REDUCED_MOTION=1` skips the intro too.

- **Settings → General:** review the default model, choose whether new conversations start in Plan mode and check command limits. These defaults never change an open chat or approve a script. **Shortcuts** lists the keys for your platform.
- **Inbox:** **Needs you** puts command reviews first, followed by failures and unread replies. Collapse **Working** to hide running chats without stopping them. Pins stay visible. Other open chats sit under **Projects**; use **+** to open a folder.
- **Desktop notifications:** opt in under **Settings → General** for pending command reviews and failed turns while the window is unfocused. Finished answers are optional. Click a notification to return to the chat without approving anything. Titles are hidden by default; only names you set can be shown.
- **Organize chats:** click the title or right-click a sidebar chat. **Settle** removes it from the inbox without deleting history. Undo from the toast or press **⌘ Z** / **Ctrl Z**. **Snooze** returns it to **Needs you** in an hour, four hours, a day or a week. Open a settled or snoozed chat in **Go anywhere** to bring it back immediately. Trash is separate under **Settings → Trash**.
- **Select several:** click a chat, then Shift-click the other end of the range. Settle, snooze or rename the selection from the sidebar. A group name like `Tests` becomes `Tests 1`, `Tests 2`, … in sidebar order. Finish running tasks and reviews and unpin chats before settling or snoozing them.
- **Auto-settle:** quiet chats settle after three idle days. Change the number in **Settings → General → Inbox**, or use `0` to turn off idle settlement. The open chat, drafts, pins, running tasks and chats that need you are protected.
- **Background send:** in a new chat, press **⌘ Enter** / **Ctrl Enter** to send and open an empty composer in the same project. If the model requires confirmation, the chat stays open until you confirm. Find pending commands under **Needs you**.
- **Queue:** while the chat is busy, type a message and press **Enter** in the composer or click **Queue**. It starts a new turn in that chat only after the final answer. You can hold one message per chat. **Undo queue**, Stop, denial or an error returns it to the draft. If the next turn requires consent, choose **Confirm queued…** under the message before it can start.
- **Steer:** change direction in the current turn. While a command runs, **Steer** sends your message after its output, before the next model call. **Undo steer** takes it back before then. During review, **Steer** marks the proposal **Not run** and sends your message instead. Steering never grants approval.
- **Conversation:** use the dots along the left edge to jump between turns. Assistant replies support headings, lists, inline emphasis, simple tables and copyable code fences. Proposals and shell output stay literal.
- **Workbench:** open project actions in the upper right. Filter the current folder in Files. In completed replies, select a suggested source file to preview it locally. Nothing is attached until you choose **Add text to draft**. MCP servers and Skills are not supported.
- **Git:** compare working and staged diffs, inspect history, stage or unstage files, commit the index and create or switch branches. Check the folder and arguments before **Apply once**. **Esc** cancels a pending Git confirmation first. Git may use local configuration and hooks.
- **Usage:** Settings → Usage separates reported list prices from API estimates. The separate **API equivalent** shows the hypothetical API value of CLI activity, not fees, savings or quota. Expand a model for coverage, uncached input, cache reads/writes and reasoning included in output. For a shortcut, click **Plan limits** in the sidebar or the meter under the composer to review totals across saved chats, including settled chats, grouped by provider and model.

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

- **Changes → Recovery:** in Manual, turn on checkpoints for this chat before clicking **Run once**. Auto enables them for you. Molt takes a private copy just before each approved shell, then lists changed or deleted tracked text files after the process stops. Expand one, compare **− before** and **+ after**, then choose **Restore this file… → Apply once**. The index stays untouched. If the file has changed since the command, Molt refuses the restore. Interrupted copies without a verified end state are copy-only. Checkpoints are off again on restart.
- **Git → Worktrees:** at a committed repository root, enter a task such as `retry-tests` and review the path and commit. **Apply once** creates a sibling checkout on `molt/retry-tests` and a separate chat. Uncommitted files stay behind. **Activity → All** shows task assignments. For new tasks on a named branch, Molt checks local Git history on startup, refocus and workspace activity. Once the original parent branch contains the task’s new commits, quiet chats in the clean worktree settle. This never removes files or branches. **Remove clean worktree…** keeps the branch, settles unpinned chats and leaves pinned history available. Commit or move out changes first, including untracked and ignored files. Removing or settling a chat alone never removes files.
- **Conversation menu → Fork conversation:** copy settled history and accepted context into a new chat in the **same folder**, not a new checkout. Drafts, spending totals, pending commands and consent do not carry over. For simultaneous edits use separate worktrees. Molt blocks overlapping shell writers in this window, not external editors or other programs.
- **Changes → Working diff / Staged:** stage or unstage one hunk of a modified regular text file. Review the literal patch and confirm it once. Refresh if the diff changes. Unresolved merges are marked in Status; resolve them before committing.

**Recovery limits:** local plaintext in `~/.molt/checkpoints-*.json`, shared by project path, separate from chat exports and backups. Up to 8 completed checkpoints or 8 MiB of changed text per folder. Capture is limited to 2,048 tracked entries, 128 KiB per file and 4 MiB of eligible text per side. Hidden, linked, binary, build and common secret-name files are excluded; arbitrary source can still contain secrets. New or untracked files, directory removal, Git history and external side effects are not covered. Clear unwanted copies in Recovery before removing a worktree. [Safety and storage details](docs/implementation.md#06--recovery-and-parallel-projects).

## Troubleshooting

| Symptom | Check |
| --- | --- |
| Executable not found | Molt searches absolute directories on `PATH` and `~/.local/bin`. Choose **Rescan tools** after installing `claude`, `codex`, `git` or `curl`. Restart if PATH changed. |
| Auto keeps asking me to review | Check the reason above the script, the reviewer selected in **Settings → Models**, and whether another task is writing to the folder. Flagged scripts always require personal review. |
| Claude Code rejects a flag or sign-in | Update the native CLI and check `claude auth status` in a terminal. Molt won't retry with weaker restrictions. |
| Local model list is empty | Check the server port, loaded model and `curl --version`. Check `ollama list` and select **List models** again. |
| Direct HTTPS fails | Check the OS credential store, API account and model ID. [Run an isolated check](docs/direct-api.md#verify-live) only if you accept potential charges. |
| Gateway request fails | Verify the loopback port, provider-specific POST path, exact model ID and upstream access. A chat-completions-only proxy does not support OpenAI Responses. [Protocol requirements](docs/api-gateways.md#protocol-contract). |
| Git panel asks for the repository root | Open the directory reported by `git rev-parse --show-toplevel`, not a subfolder. |
| A window says it isn't saving | Check for another Molt window, folder permissions and available space. Preserve a copy of the history file before troubleshooting. |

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

The Molt wordmark and tagline use subsets of [EB Garamond](assets/ebgaramond-OFL.txt) and [Playball](assets/playball-OFL.txt), respectively, under the SIL Open Font License 1.1.
