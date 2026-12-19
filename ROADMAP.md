# Molt roadmap

**0.8.0 · Apple Silicon Mac release.** Cross-platform qualification remains open.

Molt should let someone open a repository, understand a proposed change, authorize it once, inspect the result and recover if it goes wrong. It should cost little to leave the window open. The desktop and terminal host share a Rust runtime. The goal is to reproduce Freehand’s core control loop independently of any provider harness.

[Versioning and releases](docs/versioning.md) · [Change history](CHANGELOG.md) · [Implementation contract](docs/implementation.md) · [Performance evidence](docs/performance.md)

## Where we are

| Milestone | Status | What exists |
| --- | --- | --- |
| 0.1.0 · One shell | Historical prototype, not tagged | Native desktop, Claude Code, model-managed context, command review and cancellation. |
| 0.2.0 · Workbench | Internal milestone, not released | Concurrent chats across Claude Code, Codex and Ollama; local history, model and usage controls, Ask/Plan/Auto inspect, files and Git, dark UI and animated Pip. |
| 0.3.0 · Independent harness | Internal milestone, not released | GUI-free library, one-shell review, editable context and native Ollama tool requests. |
| 0.4.0 · Provider contracts | Internal milestone, not released | Native Anthropic, OpenAI and Gemini protocols via direct HTTPS with OS credential storage or explicitly configured local gateways. |
| 0.5.0 · Live conversations | Internal milestone, not released | Bounded desktop streaming, reviewed command output, input inspection, local exports and backup recovery. |
| 0.6.0 · Recovery and parallel projects | Internal milestone, not released | Opt-in checkpoints, per-file recovery, isolated task worktrees, conversation forks and Git hunk review. |
| 0.7.0 · Developer workbench | Internal milestone, not released | Reviewed local PTY commands, Activity navigation, source previews and loopback browser handoff. |
| 0.8.0 · Install and access | Apple Silicon Mac only | Development packages, installation checks, accessible controls, opt-in notifications, per-message budgets and Manual, Auto, Plan and Chat only modes. |
| 0.9.0 · Compatibility beta | Proposed | Compatibility and upgrade qualification. |
| 1.0.0 · Stable desktop | Conditional on evidence | A supported workflow across Windows, Linux and macOS, with documented upgrade guarantees. |

These are outcomes, not dates. A milestone is a scope boundary, not a promise to ship. A version in Cargo identifies the build; only a published release is available as a release. If 0.2 remains an internal milestone, do not manufacture a historical release when 0.3 starts.

## Project website

Keep the [Astro site](website/README.md) independent of the desktop build. Keep the Freehand comparison tied to the reviewed upstream revision and the binary size tied to its measured build. Before publishing, check all three simulated tasks, desktop and mobile navigation, the deployed base path and sharing metadata. Offer downloads only when an official release exists.

### Website editorial goals (not yet validated)

1. **Validate the Harbor walkthrough.** The gallery and three simulated tasks now use the same retry fix. Check whether visitors can follow the transition from the architectural diagram to the staged diff, repeat review and context edit without help.
2. **Keep the preview current.** Refresh the offline captures, opt-in video, captions and size evidence together when the workbench changes. Verify playback with captions on mobile Safari and Android, and test the transcript and stills without JavaScript.
3. **Test adoption.** Run the platform-specific quick start on clean macOS, Windows and Linux environments. Confirm visitors can inspect a diff without signing in and can distinguish the default build from the development preview.
4. **Check comprehension.** Recruit five developers familiar with Freehand and five new to it. Aim for eight of ten to identify the product and its Freehand connection after five seconds, then nine of ten to explain the context edit, repeat approval and how to start without a model. Record failures by audience, revise and retest with fresh readers.

## Connection scope through 1.0

Keep the catalog to four families: **Claude Code**, **OpenAI / ChatGPT**, **Gemini / Antigravity** and **Ollama**. The first three target separate subscription and API routes; Ollama stays local. A visible card is not support for a live connection.

- **0.2 · Layout and controls:** separate the connection catalog from working model choices. Keep Claude Code, Codex and Ollama usable. Preserve LM Studio and retired preview history without a transport or silent migration.
- **0.3–0.4 · Protocol and storage:** bind the chosen family and billing route to a new conversation. Require an explicit decision to change route, never retry on a paid API after a subscription limit, and keep credentials out of Molt’s snapshots. Test streams, failure states and cost reporting offline.
- **0.5–0.7 · Integrations:** qualify the Anthropic, OpenAI and Google API paths and official subscription integrations independently. Verify supported provider access, billing source, tool restrictions, cancellation, and no implicit project sharing before enabling a route. No scraping subscription tokens or assuming API credits.
- **0.8–1.0 · Qualification:** publish the tested account, CLI and platform matrix. Keep unsupported routes disabled, including when an official subscription path cannot enforce the one-shell contract. No fifth family before 1.0.

### 0.8 · Subscription access and first run

Qualify official Claude Code and Codex CLI versions independently on each platform. Verify explicit Settings-only Codex sign-in, cancellation and login-type checks without importing credentials or enabling native tools. Keep direct APIs separately billed. Test unavailable and detected executables through both default-selection paths without sending a prompt. Preserve abandoned preview chats without dispatch or migration. Release remains blocked on the [signed native packages and manual accessibility matrix](docs/qualification-08.md).

## 0.3.0 · Independent harness

**Exit test:** remove the desktop and subscription CLIs. Run a synthetic task in a temporary directory, review a real shell script, let it edit earlier context, return the actual command and output, and finish on a plain answer. A denied repeat, malformed script, cancellation, failed inference, restart or edited role cannot confer authority. Run this as `cargo test --locked --no-default-features` on all three platforms. Also qualify a direct tool-capable local model before claiming live parity.

The initial implementation is text-only. It does not claim parity with Freehand’s image parts, multiple calls in one reply, hosted API formats or benchmark results. The approved shell gets a disposable context file, not direct write access through the transcript protocol to the persistent history. Ultracode is optional provider orchestration, not evidence of native parity.

### Release gates carried forward from 0.2

The 0.3 macOS arm64 client measured **5.59 MiB** and passed 59 offline tests. The figure excludes provider installs. Lower CPU and RAM, live provider compatibility and cross-platform behavior are **not** yet established.

| Priority | Remaining work | Evidence needed to close it |
| --- | --- | --- |
| P0 | Protect the approval boundary | On each OS, exercise repeated scripts, malformed replies, Stop during output, a pending review in a background chat, and quit/reopen. No stale decision, cross-chat output or resumed execution. |
| P0 | Protect saved work | Test interrupted writes, a second window, missing projects, invalid data and a full or unwritable disk in temporary homes. Preserve the last readable snapshot or show a recovery path; never overwrite an unreadable original. |
| P0 | Validate the three desktop targets | Green native CI plus manual smoke checks: fresh launch, 810 × 580 and scaled displays, keyboard-only review, folder selection, Git in a disposable repository, reduced motion and clean exit. Record OS and architecture. |
| P1 | Confirm provider compatibility | Record CLI/server and model versions for a short answer, command proposal, denial, cancellation and usage display. Use disposable projects, local models and an explicitly authorized Claude account outside CI. When no plan event arrives, show usage as unknown, not zero. |
| P1 | Compare resource use | Follow the [measurement protocol](docs/performance.md). Record matched idle and active trials with child processes on each target. Investigate regressions and publish the limitations alongside the numbers. |

All five rows remain release checks. P0 failures interrupt feature development. No historical tag is implied by moving to the next development milestone.

## 0.4.0 · Direct inference and provider contracts

Add native message, usage and tool-result mapping for hosted APIs only where supported access and credential handling have been agreed. Keep the Claude Code bridge and provider-assisted workflows separate. No credential extraction, billing fallback or new provider families. **Exit test:** swap the adapter without changing the runner, review logic or editable context; verify native call IDs, malformed frames, request counts and cancellation against offline fixtures.

[Direct HTTPS](docs/direct-api.md) uses the OS credential store; [local gateway profiles](docs/api-gateways.md) never receive these credentials. Model-specific effort and text rates are pinned in a 48-profile catalog. Both hosts use the same jobs. The [HTTP fixtures](tests/gateway.rs) exercise Anthropic Messages, OpenAI Responses and Gemini generateContent, including per-turn destination review, denial and tool result correlation. The desktop can remove a profile without moving or deleting its chats.

**Deferred release qualification:** [GitHub issue #1](https://github.com/bluepe4u/Molt/issues/1) tracks live API inference, usage and OS credential testing with explicit account-holder consent. This does not block starting 0.5 development. Verify all three platforms. Test the OS-specific key storage lifecycle, live text and tool calls, usage and stop behavior independently. No automatic subscription-to-API switch.

CLI usage has a separate [API-equivalent comparison](docs/direct-api.md#api-equivalent-for-cli-usage). Manual checks cover Claude sign-in and tier. Claude quota events remain anonymous observations. Link to ChatGPT settings for plan usage. Verify both CLIs with authorized accounts, including account changes and missing data; this is separate from the native inference exit test.

## 0.5.0 · Live conversations and context inspection

**User outcome:** see an answer as it arrives, stop it immediately, and copy code without confusing a preview with a command.

1. **Event contract.** Define start, text delta, usage, completion, cancellation and error events keyed to session and request. Bound both the event queue and accumulated output. Retain a complete-response path for providers without streaming; never retry a paid request just to change transport.
2. **Adapters.** Replay recorded synthetic Claude, ChatGPT and Ollama frames offline. Test split UTF-8, missing terminators, duplicate results, stalled streams and errors after partial text. Count usage once. Show a partial answer as interrupted, never as a successful turn.
3. **Transcript.** Render assistant Markdown, fenced code, copy controls and a jump-to-latest action. Keep scroll position when reading earlier messages. Do not load remote images. Keep approvals in a distinct, selectable **plain-text** surface.
4. **Interaction.** Add a short Pip acknowledgement for completion or review, with reduced-motion and keyboard equivalents. Coalesce redraws during output and return to zero scheduled idle redraws.

**Exit test:** interleave two fixture streams, switch chats during delivery and cancel one halfway through a shell-shaped JSON object. The other finishes exactly once. No partial text can trigger a review, native inspection or shell job. A complete validated proposal still needs its own decision. Replay a long transcript at minimum size and record first-visible-text latency and peak memory against 0.2.

Include a read-only preview of the next model input and attachments. Add recovery, export, permanent deletion and backup retention controls before introducing checkpoints. Test an interrupted 0.2 migration and ensure old readers cannot rewrite new data.

**Implementation status:** the desktop has text deltas for ordinary Claude Code and Ollama, completed Codex message items, SSE for native HTTPS and loopback API routes, and complete replies for Ultracode. No partial output is actionable. Offline checks include the cancellation race, scrollback and restoration, backup replacement and an [810 × 580 replay against 0.2](docs/performance.md#offline-live-conversation-replay). Live-provider and three-platform qualification remain distinct. The replay is not an OS-level CPU/RAM acceptance result.

## 0.6.0 · Recovery and parallel projects

**User outcome:** isolate a task in a clean checkout, review exactly what changed, and recover an eligible file without discarding newer work.

- Opt into bounded, project-local recovery records stored outside the checkout. Compare before and after each approved shell. Refuse stale restores. Preserve interrupted copies for manual inspection only.
- Show assigned task branches in Activity, block overlapping writers and open separate chats for new worktrees. Keep chat forks separate from filesystem branching. Never remove a checkout as a side effect of deleting a chat.
- Review individual text hunks, identify merge conflicts and require a fresh decision on each Git change.

**Exit test:** in disposable repositories, run two chats against separate worktrees, stop one, restart and inspect both diffs. Neither can approve the other's proposals. Refuse to overwrite newer edits and reject dirty cleanup, including ignored files. Verify that a committed rescue remains on its branch after cleanup. See [offline fixtures](src/workbench/acceptance.rs). Interactive native desktop checks remain separate from CI.

## Completed — 0.7.0 · Developer workbench

**User outcome:** run a local test or server without sharing terminal data with the model. Return through Activity, inspect referenced files on demand and open a chosen local port in the system browser. No embedded browser or resident preview service.

**Exit test:** exercise Unix PTY and Windows ConPTY with real local processes, fresh review, resize, line input, interrupt, Stop and shutdown. Verify bounded scrollback, blocked overlapping writes, project switching, no model-to-terminal input or transcript sharing and no persistent execution state. [Process fixtures](src/terminal/tests.rs) and minimum-size desktop tests cover the automated checks. [Hosted qualification](docs/performance.md#desktop-qualification--07-development) passed automated window input, Ctrl+C delivery, Stop, browser handoff and quit on all three targets. The [idle retest](docs/performance.md#idle-retest--selected-theme-pinned) passed on hosted macOS after the cursor fix. Physical desktop sign-off and matched active comparisons remain open.

## 0.8.0 · Install and access

The [Mac release](https://github.com/bluepe4u/Molt/releases/tag/v0.8.0) is a platform-specific exception, not completion of the three-platform qualification below.

[Package instructions](docs/install.md) · [Implementation contract](docs/implementation.md#08--install-and-access)

[Public packaging qualification and open gates](docs/qualification-08.md) · [Windows #2](https://github.com/bluepe4u/Molt/issues/2) · [Linux #3](https://github.com/bluepe4u/Molt/issues/3)

- **Pass 5 · Required before distribution:** review [visual fixtures and interaction results](docs/qualification-08.md#public-packaging-gate-pass-5), run the signed-candidate matrix and record native accessibility, launch and upgrade evidence on macOS, Windows and Linux. Keep the release blocked until all three qualify.
- Check Pip’s raised claw, face and laptop prompt at tab, launcher and Dock sizes on light and dark backgrounds. Verify that opening the app preserves its installed identity and that subdirectory previews use the same favicon.

- Qualify [native project reads](docs/implementation.md#native-project-reads) on each platform: preserve upgrade defaults, verify bounded file/search/Git answers with disposable fixtures, block shell execution in Plan and keep project data out of Chat only. Maintain one shell and fresh review for every script.
- Native development packages: macOS app archive, Debian amd64 and Windows x64 per-user setup. Test the installed payload and file hashes independently of the build checkout. Same-version reinstall is **not** a cross-version upgrade test.
- Extend command review with feedback and person-edited scripts. Verify on each target that **Deny and continue** sends only a denial result for the proposed call, **Save for review** invalidates old decisions, and only a fresh **Run once** launches the edited script.

- Highlight common Bash and PowerShell hazards in model and local terminal reviews. Verify wrapped labels, hover explanations and screen-reader descriptions at 810 × 580 without changing the literal script or the one-shot decision.

- Qualify local notification permission, suppression while focused, title privacy and click-to-conversation on all three installed desktops. Test denial and revocation, minimized windows and the desktop’s foreground activation policy.

- Qualify [per-message budgets](docs/implementation.md#per-message-budgets) on all three targets: compare confirmations with actual dispatch counts, test capped Auto reviews and unpriced calls, verify schema-1 defaults and interrupt stalled streams and long builds.
- Qualify [Auto review](docs/implementation.md#auto-mode--host-side-command-review) on each platform with offline fixtures: same-route tool-free review, stale verdicts, attachment isolation, mandatory checkpoints and escalation to the person. Compare reviewer reliability separately before recommending models, particularly small local ones. No standing grants or extra agent tools.
- Qualify keyboard setup, command review and cancellation, focus visibility, assistive technology, contrast, scaling and reduced motion. Keep publisher signing, notarization, trusted provenance and a real upgrade rehearsal open until verified.
- [0.8 hosted Mac measurements](docs/performance.md#08-macos-qualification--separate-from-07-results) include matched idle trials and Molt-only synthetic inference. Manual physical-desktop, live provider and matched active inference checks remain open.

## Exit criteria and next milestone

| Version | User outcome and scope | Exit test |
| --- | --- | --- |
| **0.8.0 · Install and access** | Deliver native installable builds, provenance and checksums, signing/notarization where applicable, upgrade and uninstall instructions. Audit focus, contrast, screen-reader labels, scaling and motion. | Install on clean hosts without Rust. Complete setup, review, cancellation and upgrade by keyboard. Verify artifacts and preservation of user data; document provider prerequisites separately. |
| **0.9.0 · Compatibility beta** | Freeze the proposed 1.0 user contracts. Test upgrades from every published storage format, long histories, provider failures and sustained concurrent use. Publish a supported OS/provider matrix and known limitations. | Run a full release rehearsal, including rollback from backup. Record repeated performance trials. Resolve data-loss, authorization and isolation defects before entering 1.0 release candidates. |

**Dependencies:** streaming must not persist partial work as completed history. Storage recovery precedes checkpoints; checkpoints and dirty-tree handling precede managed worktree cleanup. Packaging experiments can start early. Optional panels can move beyond 1.0 if they delay the core workflow or compromise the native footprint.

## 1.0.0 — release decision

Ship only when a release candidate meets all of these conditions:

- **Trust:** no open defect allowing unintended execution, lost user edits, silent provider switching or cross-session disclosure. Denial, Stop, timeout, restart and malformed input pass the regression suite.
- **Daily workflow:** on every supported OS, install, connect, open a project, run concurrent conversations, review a command, inspect changes, recover a file, resume a draft and upgrade without losing state.
- **Efficiency:** compare like-for-like builds. Retain the reference macOS arm64 client size target below 14,261,520 bytes. Demonstrate lower mean idle CPU and summed RSS than Freehand on each supported target; publish matched active CPU, elapsed time and peak RSS separately. Missing or inconclusive data is not a pass.
- **Support:** document compatibility, migration, recovery, licensing, provider limits and known issues. Publish checksums and repeat the release checks on the exact final build.

After 1.0, prioritize compatible fixes, then evaluate remote Git workflows, additional keyless provider adapters and richer previews based on use. No standing shell grants, background model polling, bundled Electron runtime or plaintext credential storage are planned.
