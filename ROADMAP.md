# Molt roadmap

**Current: 0.8.0 in development · Install and access.**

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
| 0.8.0 · Install and access | Current source, not released | Development packages, installation checks, accessible controls, opt-in notifications, per-message budgets, a summary of what each turn changed with undo, the project’s `AGENTS.md`, private files, and Manual, Auto, Full access, Plan and Chat only modes. |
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

Hosted routes use provider APIs or provider-authorized subscriptions. Ollama stays local. No subscription CLI fallback. The **Claude Code plan** route is the sole temporary CLI exception. Replace it when Anthropic provides a supported native user-plan bridge for Molt; require explicit migration and repeat the one-shell qualification. Keep legacy Claude, Studio and abandoned preview slots readable without dispatch. Do not add another subscription path without provider permission and an enforceable one-shell contract.

### 0.8 · Subscription access and first run

Verify Chat only continuity in original and forked chats across Stop, normal quit and relaunch on both subscription routes. Compare actual next-input messages, not just the visible transcript. Check the fresh-start warning for older snapshots and exclusion of earlier project messages.

Qualify OpenAI’s local open-source plan sign-in independently on all three targets: cancellation, key-store failures, reauthorization, renewal, plan model selection, native Responses and sign-out. Verify plan and keyed billing never cross. One identity per installation for now; switching workspaces needs explicit per-chat binding before enabling multiple accounts. Retain the [signed native packages and manual accessibility matrix](docs/qualification-08.md) as release gates.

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

Add native message, usage and tool-result mapping for hosted APIs only where supported access and credential handling have been agreed. Use native tool calls for both billing routes. No credential extraction, billing fallback or new provider families. **Exit test:** swap the adapter without changing the runner, review logic or editable context; verify native call IDs, malformed frames, request counts and cancellation against offline fixtures.

[Direct HTTPS](docs/direct-api.md) uses the OS credential store; [local gateway profiles](docs/api-gateways.md) never receive these credentials. Model-specific effort and text rates are pinned in a 50-profile catalog. Both hosts use the same jobs. The [HTTP fixtures](tests/gateway.rs) exercise Anthropic Messages, OpenAI Responses and Gemini generateContent, including per-turn destination review, denial and tool result correlation. The desktop can remove a profile without moving or deleting its chats.

**Deferred release qualification:** [GitHub issue #1](https://github.com/bluepe4u/Molt/issues/1) tracks live API inference, usage and OS credential testing with explicit account-holder consent. This does not block starting 0.5 development. Verify all three platforms. Test the OS-specific key storage lifecycle, live text and tool calls, usage and stop behavior independently. No automatic subscription-to-API switch.

Plan usage and historical CLI usage have a separate [API-equivalent comparison](docs/direct-api.md#api-equivalent-for-cli-usage). Link to ChatGPT settings for actual plan limits.

## 0.5.0 · Live conversations and context inspection

**User outcome:** see an answer as it arrives, stop it immediately, and copy code without confusing a preview with a command.

1. **Event contract.** Define start, text delta, usage, completion, cancellation and error events keyed to session and request. Bound both the event queue and accumulated output. Retain a complete-response path for providers without streaming; never retry a paid request just to change transport.
2. **Adapters.** Replay recorded synthetic Claude, ChatGPT and Ollama frames offline. Test split UTF-8, missing terminators, duplicate results, stalled streams and errors after partial text. Count usage once. Show a partial answer as interrupted, never as a successful turn.
3. **Transcript.** Render assistant Markdown, fenced code, copy controls and a jump-to-latest action. Keep scroll position when reading earlier messages. Do not load remote images. Keep approvals in a distinct, selectable **plain-text** surface.
4. **Interaction.** Add a short Pip acknowledgement for completion or review, with reduced-motion and keyboard equivalents. Coalesce redraws during output and return to zero scheduled idle redraws.

**Exit test:** interleave two fixture streams, switch chats during delivery and cancel one halfway through a shell-shaped JSON object. The other finishes exactly once. No partial text can trigger a review, native inspection or shell job. A complete validated proposal still needs its own decision. Replay a long transcript at minimum size and record first-visible-text latency and peak memory against 0.2.

Include a read-only preview of the next model input and attachments. Add recovery, export, permanent deletion and backup retention controls before introducing checkpoints. Test an interrupted 0.2 migration and ensure old readers cannot rewrite new data.

**Implementation status:** native Responses, Messages, Gemini and Ollama text previews, with separate progress for Responses commentary. No preview grants execution authority.

## 0.6.0 · Recovery and parallel projects

**User outcome:** isolate a task in a clean checkout, review exactly what changed, and recover an eligible file without discarding newer work.

- Opt into bounded, project-local recovery records stored outside the checkout. Compare before and after each approved shell. Refuse stale restores. Preserve interrupted copies for manual inspection only.
- Show assigned task branches in Activity, block overlapping writers and open separate chats for new worktrees. Keep chat forks separate from filesystem branching. Never remove a checkout as a side effect of deleting a chat.
- Review individual text hunks, identify merge conflicts and require a fresh decision on each Git change.

**Exit test:** in disposable repositories, run two chats against separate worktrees, stop one, restart and inspect both diffs. Neither can approve the other's proposals. Refuse to overwrite newer edits and reject dirty cleanup, including ignored files. Verify that a committed rescue remains on its branch after cleanup. See [offline fixtures](src/workbench/acceptance.rs). Interactive native desktop checks remain separate from CI.

## Completed — 0.7.0 · Developer workbench

**User outcome:** run a local test or server without sharing terminal data with the model. Return through Activity, inspect referenced files on demand and open a chosen local port in the system browser. No embedded browser or resident preview service.

**Exit test:** exercise Unix PTY and Windows ConPTY with real local processes, fresh review, resize, line input, interrupt, Stop and shutdown. Verify bounded scrollback, blocked overlapping writes, project switching, no model-to-terminal input or transcript sharing and no persistent execution state. [Process fixtures](src/terminal/tests.rs) and minimum-size desktop tests cover the automated checks. [Hosted qualification](docs/performance.md#desktop-qualification--07-development) passed automated window input, Ctrl+C delivery, Stop, browser handoff and quit on all three targets. The [idle retest](docs/performance.md#idle-retest--selected-theme-pinned) passed on hosted macOS after the cursor fix. Physical desktop sign-off and matched active comparisons remain open.

## Now — 0.8.0 · Install and access

[Package instructions](docs/install.md) · [Implementation contract](docs/implementation.md#08--install-and-access)

[Public packaging qualification and open gates](docs/qualification-08.md) · [Release checklist](docs/releases/0.8.0-checklist.md) · [Windows #2](https://github.com/bluepe4u/Molt/issues/2) · [Linux #3](https://github.com/bluepe4u/Molt/issues/3)

- **Pass 5 · Required before distribution:** review [visual fixtures and interaction results](docs/qualification-08.md#public-packaging-gate-pass-5), run the signed-candidate matrix and record native accessibility, launch and upgrade evidence. 0.8.0 is published for Apple silicon Macs first; the release stays blocked until that build qualifies. Windows and Linux builds stay development packages until each passes the same gate.
- Check Pip’s raised claw, face and laptop prompt at tab, launcher and Dock sizes on light and dark backgrounds. Verify that opening the app preserves its installed identity and that subdirectory previews use the same favicon.

- Qualify [native project reads](docs/implementation.md#native-project-reads) on each platform: preserve upgrade defaults, verify bounded file/search/Git answers with disposable fixtures, block shell execution in Plan and keep project data out of Chat only. Maintain one shell and fresh review for every script.
- Native development packages: macOS app archive, Debian amd64 and Windows x64 per-user setup. Test the installed payload and file hashes independently of the build checkout. Same-version reinstall is **not** a cross-version upgrade test.
- Extend command review with feedback and person-edited scripts. Verify on each target that **Deny and continue** sends only a denial result for the proposed call, **Save for review** invalidates old decisions, and only a fresh **Run once** launches the edited script.

- Highlight common Bash and PowerShell hazards in model and local terminal reviews. Verify wrapped labels, hover explanations and screen-reader descriptions at 810 × 580 without changing the literal script or the one-shot decision.

- Qualify local notification permission, suppression while focused, title privacy and click-to-conversation on all three installed desktops. Test denial and revocation, minimized windows and the desktop’s foreground activation policy.

- Qualify [per-message budgets](docs/implementation.md#per-message-budgets) on all three targets: compare confirmations with actual dispatch counts, test capped Auto reviews and unpriced calls, verify schema-1 defaults and interrupt stalled streams and long builds.
- Qualify [Auto review](docs/implementation.md#auto-mode--host-side-command-review) on each platform with offline fixtures: same-route tool-free review, stale verdicts, attachment isolation, mandatory checkpoints and escalation to the person. Compare reviewer reliability separately before recommending models, particularly small local ones. The [labeled commands](tests/review_cases.json) and [scorer](examples/review_eval.rs) are ready; no live reviewer has been measured. Auto gives no standing grants or extra agent tools.
- Qualify keyboard setup, command review and cancellation, focus visibility, assistive technology, contrast, scaling and reduced motion. Keep publisher signing, notarization, trusted provenance and a real upgrade rehearsal open until verified.
- Run the [benchmark pilot](bench/README.md): Molt, Codex and Freehand on the same ten tasks with the same model. The runner and the spending-capped relay exist, and no live run has happened. They are research tools outside the app, and a result will not describe interactive use, because commands run without review.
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

After 1.0, prioritize compatible fixes, then evaluate remote Git workflows, additional keyless provider adapters and richer previews based on use. No shell grants that outlast a chat or a restart, background model polling, bundled Electron runtime or plaintext credential storage are planned.
