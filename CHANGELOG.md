# Changelog

User-visible changes only. [Version policy](docs/versioning.md) · [Roadmap](ROADMAP.md)

## Unreleased

- **Manual** replaces Ask. In Settings → General, **Share project reads automatically** lets Manual answer supported reads without a click. It’s on for new profiles and off on upgrade. Old Auto inspect chats open in Manual. Every real shell script still requires a fresh decision.
- **Plan** can read project files and Git information but cannot run shell scripts. **Chat only** uses a separate draft and conversation context without project data or tools. Existing Plan chats and the old Plan startup preference become Chat only.
- Native reads now support common configuration and text files, line ranges, literal project search, and bounded Git status, diffs, log and commit statistics. Sensitive names are excluded; review the sharing setting before working with private projects.

- Settings Close now works even when the page is scrolled. Tab reaches named controls in order, and dismissing a menu or dialog returns focus to the message, terminal input or Deny during command review.

### 0.8.0 install and access

- Press F6 to focus the message or, during a model command review, Deny. Navigate with visible focus rings and native accessibility labels on conversation, model and settings controls.
- Verify checksums and build metadata for native development packages. Install a Mac app, a per-user Windows build or a Debian package without building Rust. GUI shortcuts ask for a project before opening a chat. Cancel to exit without choosing a default project.

### Project website

- Explore [Molt’s website](https://moltharness.dev/) to compare the agent loop with Microsoft Freehand, inspect full-resolution views of the 0.7 development workbench and follow Harbor’s retry fix from the staged diff to two test runs. Compare the model’s working context before and after a simulated edit without losing the original chat.
- Watch a captioned 40-second Harbor walkthrough with offline sample replies, check the size of the pictured macOS build and follow platform-specific setup instructions to inspect a diff without a model.
- Read walkthrough captions below the player, compare four model connection options and follow Pip from review notes to the harbor. On phones, diagram icons and inline captions load with the page even if the browser disables subtitles.

### 0.7.0 developer workbench

- Keep the selected appearance and steady text cursor when the operating system reports a different theme. This removes periodic idle redraws in a focused composer.
- Read numbered, horizontally scrollable Git hunks with per-file additions and deletions. Expand patch metadata when needed. Files now shows file sizes, and Git status distinguishes staged, unstaged and partially staged files.
- Keep narrow-window model versions readable, expand a timed command row for literal output, and copy a reply or fork from the latest settled answer. Preview can open the Terminal panel without running a command.
- Review the full script above the decision buttons. Local commands that cannot be rendered in the review font cannot run.
- Run a personally reviewed command in a project terminal with bounded scrollback, line input, resize, interrupt and Stop. Return to running terminals from Activity. Commands and output are separate from chat, checkpoints and session storage.
- Open a chosen local server port in your system browser from Preview. Molt does not start a server or scan ports.
- Open supported relative source paths mentioned in completed replies in the read-only Files panel. Attaching text remains a separate action.

### 0.6.0 recovery and parallel projects

- Read full workspace errors in the drawer, even at minimum window size. Restore, checkpoint deletion and interrupted-copy reviews now describe the actual operation instead of a generic Git action.
- Opt into tracked-text checkpoints in Changes → Recovery. Compare command changes, restore one unchanged post-image at a time, or manually copy text from an interrupted capture. Checkpoints use separate bounded, plaintext storage and are never included in chat backups.
- Create a task branch and sibling checkout in Git → Worktrees. See assignments in Activity, prevent overlapping shell writers and remove only a clean, verified checkout while keeping the branch and chat history.
- Fork a settled conversation in its existing folder without carrying over approvals, consent or duplicate usage. Review, stage or unstage one text hunk at a time; see unresolved merge conflicts in Status.

### 0.5.0 live conversations and context inspection

- Stream Anthropic, OpenAI and Gemini API answers over direct HTTPS or a trusted loopback gateway. API gateways no longer require `curl`. Tool proposals wait for validated completion and clean EOF.
- Group a command and its result into one expandable row. Scroll wide code within a block, distinguish heading levels and render blockquotes.
- Preview normal Claude Code text, Ollama frames and completed Codex items while a turn runs. Approved scripts show literal, line-by-line output. Interrupted previews remain outside model context and saved history. Terminal results alone carry usage and tool intent.
- Follow the latest output or scroll back without being pulled down. Jump back with the button or ⌘ / Ctrl + End. Code fences gain syntax accents, output cards show elapsed time, and Pip acknowledges completion or review unless motion is reduced.
- Inspect and copy the next neutral request with inline attachments in Settings → Context.
- Export a chat, keep or delete a manual backup and recover copies into Trash via Settings → Workspaces. Empty Trash only after explicit confirmation with all jobs and reviews idle.

### 0.4.0 native API contracts

- Compare Claude Code and Codex token usage with standard API prices in Settings → Usage, separate from reported prices and API spend.
- Check Claude sign-in and tier or refresh ChatGPT usage windows, reset times and reported credits in Plan limits and Settings → Usage. Manual checks are cancellable and separate from saved Claude reports.
- Use [direct HTTPS](docs/direct-api.md) with API keys in macOS Keychain, Windows Credential Manager or Linux Secret Service. Save, check and remove keys separately from model profiles. An opt-in, potentially billable verification prompt contains no project or chat context.
- Choose provider-specific reasoning settings for known models in either API route. Track cache reads, cache writes, uncached input and reasoning within output. Separate reported prices from estimated API cost and unpriced calls.

- Configure a trusted [loopback gateway](docs/api-gateways.md) for Anthropic Messages, OpenAI Responses or Gemini generateContent in Settings → Models. No saved keys are sent to gateways. The terminal example supports the same routes with `--api`.
- Review API billing and the destination for each turn separately from shell approvals. Profiles never replace a subscription or change a default. Removing one preserves chat history without rerouting messages.
- Return native shell results with their matching call IDs. Keep signatures and replay state out of saved and editable context. Reject ambiguous calls, failed requests and incomplete replies without retrying.

### 0.3.0 independent harness

- Run the same Rust agent loop with or without the desktop. The terminal example supports direct Ollama inference with an interactive decision per shell script.
- Edit working context through `MOLT_TRANSCRIPT` during a reviewed script. Retain the real command/output tail, reject malformed edits and keep the original visible history. Compare counts in Settings → Context.
- Send one native `shell` function to Ollama in Ask and Auto inspect. Choose a tool-capable model or use Plan for answers without tools. CLI subscription bridges retain their text protocol.
- Store accepted context in schema 1 and [back up legacy sessions](docs/versioning.md#storage-and-protocol-versions) before upgrading. No live review, consent or tentative edit resumes on restart.

### 0.2.0 workbench milestone

- Keep approval buttons clear, fit Git tabs in narrow drawers and shorten long labels by measured width. Align settings controls, toolbars and menus across dark and light themes.
- Manage a background conversation without switching to it. Escape cancels a pending Git confirmation before affecting the conversation.
- Pick a versioned Claude model (including Fable and older releases) or reasoning effort directly in the composer. Search by keyboard, star favorites and return to recent choices. Preserve previously saved aliases and IDs. New installations default to Claude Sonnet 5.5 at High.
- Show the current branch for ordinary Git checkouts. Fade model highlights on pointer exit unless reduced motion is enabled.
- Group current models by provider. Keep older versions under **More models** or look them up directly in search.
- Check Fable subscription tiers before dispatch, confirm Pro usage credits for a single turn and block unknown tiers.
- Combine Ultracode with any displayed effort including Max. Confirm each turn before Claude runs isolated workflows; native shell and file tools stay disabled. Restore the former Ultracode preset as Extra high with the switch on.
- Check ChatGPT status in Settings → Models. Launch the official Codex browser sign-in, cancel or refresh, and choose an OpenAI default without changing existing chats.
- Run independent conversations with Claude Code, Codex (ChatGPT sign-in) and Ollama. Choose a model and reasoning effort where supported, or list local models on demand.
- Match the reference desktop with a centered composer, anchored pickers, favorites, turn navigation, Go anywhere, a filtered Activity drawer and eleven Settings pages. Format assistant prose separately from literal command review.
- Show the four-family connection catalog. Gemini / Antigravity and explicit cloud API routes are previews. Retire LM Studio without redirecting old chats.
- Restore conversations from Trash, filter files and switch between Changes, Files, Git and Preview. Terminal, web preview, Skills and MCP screens do not start services.
- Resume drafts and sessions, group by project, search archives, pin chats and track background activity. Local history is plaintext in `~/.molt/sessions.json`; approvals and running tasks do not resume.
- Choose Ask, Plan or session-only Auto inspect. Native inspection can share limited source text and listings; shell scripts still require a fresh decision.
- Browse files, attach text and inspect Git status, diffs and history. Confirm staging, commits and branch changes in the workbench.
- Use the compact dark interface, growing composer, light theme, reduced motion and Pip's redesigned opening animation.
- Review local token totals, cost estimates and provider-reported Claude limit snapshots separately.

### 0.1.0 prototype milestone

- Established the native Rust desktop, one-shell harness, Claude Code CLI integration, model-managed context, per-command review, cancellation and offline fixture tests.

Both milestones describe development history. Neither is a published release.
