# Molt manual test specification — UI

**Question:** Can the tester see, identify, reach and operate the correct control in every tested state? Test the rendered desktop, not just screenshots. Use [UX](ux.md) for whether the design is understood, and [Functions](functions.md) for what actually happened. This document contains expected results, not passes.

**Scope:** 0.8 development desktop. Allow 60–90 minutes for the core pass per platform, plus the full display and assistive-technology matrix. Start with UI01, UI03, UI06, UI09–UI14, UI18 and UI21. A release pass requires the full agreed matrix on the installed candidate; source-build observations do not transfer to it.

## Preparation and evidence

1. Record tester, UTC, exact executable path and SHA-256, commit and dirty state, OS/build, CPU, window manager, app version, input devices, monitor scale and resolution, system text scaling, theme, conversation font, motion setting and screen-reader version. Record actual client size in **logical points**, not physical pixels. `Mod` below means ⌘ on macOS, Ctrl on Windows/Linux.
2. Use a disposable test OS profile. Prepare a fresh launch with no accounts and a populated profile in the [synthetic project](functions.md#disposable-project). Use the [manual responder](functions.md#manual-responder) to create specific busy, failure and review states. No production account, real key, remote, personal file or paid model required. The responder operator supplies replies, not the app tester. Keep automatic reads off and mode Manual unless specified. Do not authorize writes during this pass.
3. Prepare a second folder, a long project name with spaces, a branch such as `feature/accessibility-review-810-long-suffix`, and two titles beginning with the same 45 characters but ending in `Alpha` and `Beta`. Create at least 15 chat rows, a five-turn transcript, an empty chat, a six-line draft and a 30-line draft. Use synthetic `東京`, `café`, `🦀`, `**literal**`, tabs and a 160-character unbroken string. Record unsupported glyphs and whether comprehension is lost.
4. Capture the whole window **and** a close crop for clipping; record a short video for motion, hit-target movement and focus loss. Store only sanitized fixture evidence outside the project. Do not capture credential dialogs, real conversation contents or system notifications unrelated to this test.

### Size, theme and accessibility matrix

| Dimension | Cells to exercise | Purpose |
|---|---|---|
| Window | 810 × 580; 1280 × 840; 1920 × 1080 | Minimum, normal and large desktop. If unavailable record actual size and BLOCKED for the missing cell. |
| Appearance | Dark, Light | Test the same content in both, not one per screen. |
| Text and motion | 14 pt normal motion; 16 pt reduced; 18 pt reduced | Cross with sizes and themes: 18 cells per OS. Use app preferences, not screenshot zoom. |
| Display transfer | Where supported: 1× → 1.25× → 1.5× → 2× → 1× | Move the open window between actual displays or change OS scaling. Record unsupported scales. A simulated frame is not physical-display evidence. |
| Input | Pointer, keyboard alone, actual screen reader | VoiceOver on macOS, Narrator or NVDA on Windows, Orca on Linux. Include both Tab directions. |

Run UI01, UI03, UI06, UI09, UI12 and UI18 in **each of the 18 cells**. For fresh setup, use a prepared disposable profile per cell. Run remaining cases at standard size in both themes and repeat edge cases at minimum size, 18 pt reduced. Run UI21–UI23 on native hosts. Retain a result per cell and variant, not just one status per row.

**Common checks on every screen:** title, primary action and exit are discoverable; focus indicator is visible; keyboard order follows the task; no action hides under window controls, editor or drawer; scroll makes off-screen content reachable; disabled controls do nothing; content and state are not distinguished solely by color. Intentional abbreviation is acceptable only if the complete value can be disclosed. A clipped literal script with no way to inspect it is a blocker. Record cosmetic differences separately from lost actions.

## Cases

### UI01 · P1 · First launch and offline setup

1. Launch a fresh profile at the specified size. Observe welcome, project selector, empty composer and setup choices. With no provider configured, reach **Explore files**, **Set up models** and **Not now** by Tab and Shift+Tab. Test each path in a separate fresh run.
2. On the models path expose a missing tool, open the default picker and try to return. On the offline path browse and dismiss the drawer. Resize with the setup controls still visible.
3. **Pass:** text wraps without covering actions; missing/disabled controls have readable explanations, not a false connected state. Focus enters the chosen surface and returns to a reachable editor. No unsolicited sign-in, provider request or background send.

### UI02 · P1 · Window chrome and resizing

Open a populated chat. Drag from large to minimum and back while the sidebar, then Files, then a picker is open. Maximize, restore and move to a different monitor. Quit and reopen once with and once without a project argument. **Pass:** no off-screen close controls, stale popup hit areas, blank panel, overlapping system controls or lost draft. A menu may dismiss on resize; it must not select an item. Record initial and restored dimensions and selected project separately. Window-size retention is an observation unless a requirement specifies it.

### UI03 · P1 · Sidebar, drawer and long identifiers

Toggle `Mod+B` twice, then `Mod+1` through `Mod+4` individually. Open the long project and either similar title. Hover and keyboard-focus project, branch and chat names; collapse/expand the project group. **Pass:** selected chat is unmistakable; full identifying text is available without guessing from a common prefix. Narrow-window automatic collapse yields space to the composer and drawer; closing restores the user's explicit sidebar choice. No invisible element intercepts clicks.

### UI04 · P1 · Inbox, search and menus

Create unread, failed, running, queued and pending-review chats. Pin one. Inspect Needs you, Working, Projects and Activity filters. Open `Mod+K`; type an impossible query, press Enter, then search by title suffix. Right-click an edge row; open its submenu and cancel. **Pass:** counts, icons, badges and labels do not overlap; status remains legible when selected or hovered. Empty search keeps focus; results identify the project. Menus stay within the viewport and Escape dismisses only the top layer. Record missing or ambiguous full-name disclosure.

### UI05 · P1 · Model and effort picker

In an empty chat with a draft, open the model menu, narrow results by name, clear, use arrows, toggle a favorite with `Mod+D`, reveal older models, open the effort list and cancel. Repeat in a started chat and in **Change default**. **Pass:** anchor, search caret and highlight remain stable while results change. Plan, local, direct API and gateway routes are visibly distinct; current choice, locked connection, unavailable options and saved default are distinguishable. Selecting a result cannot also submit the draft.

### UI06 · P0 · Composer, focus and text growth

1. Use F6; try Enter on empty and whitespace-only input. Type a line, press Shift+Enter, paste six and then 30 lines. Move the caret from end to beginning, select, cut, undo and reduce to one line.
2. Attach `notes.txt` in Manual. Switch to Chat only and back. Toggle sidebar and drawer at minimum width with draft still present.
3. **Pass:** caret stays in view; wrapping and scrolling do not hide the last line, attachment removal, mode, effort or Send/Stop. Editor shrinks after deletion. Empty input cannot submit. Newline is not Send. Chat-only draft has no project attachment. No focus ring appears on the wrong chat after navigation.

### UI07 · P1 · Transcript rendering and copy fidelity

Return a fixture answer containing headings, a list, inline backticks, a simple table, a fenced code block with a long line, literal `<tag>` and Unicode. Use `\n` at the responder to enter line breaks. Copy the code block and the entire reply separately into a local plain-text editor. Expand a completed synthetic command and copy its output. **Pass:** prose structure is readable, wide code can be inspected, literal text is not executed or fetched, copied code excludes unrelated prose and UI labels. Compare punctuation, spacing and line breaks. Script and output are literal, not rendered Markdown.

### UI08 · P1 · Scroll and live output

Fill a conversation beyond two screens. Scroll up during `preview`. Finish the response, navigate via a turn dot and then use **Jump to latest** or `Mod+End`. Repeat while at the bottom. **Pass:** reading position stays stable when scrolled away, return affordance is reachable and following resumes only when requested. At bottom, new output is visible without obscuring the composer. A running command keeps one closed row; its live output appears only when the row is opened, and the row stays open when the command ends. Stopping a command that prints thousands of lines adds only the **Stopped** line to the chat; opening the row shows the partial output, marked interrupted, in a scrolling box. Turn rail does not cover message selections.

### UI09 · P0 · Preview versus completion and failure

Return `preview`, hold, take a frame, press Stop, release the responder and take a second frame. Repeat with `cut`, `fail` and a successful final. Where available use synthetic OpenAI commentary. **Pass:** working, preview, interrupted/not sent back, failure and final states are visually different without relying on color. Progress does not masquerade as the answer. No orphan spinner, false success, raw provider output or command action in a preview. The next send has the correct idle controls.

### UI10 · P0 · Restored context and trust labels

Prepare [F02 and F05](functions.md#cases--continuity-and-identity). Open a new resumed chat and an older unmarked chat. Scroll to the latest turn, inspect **Settings → Context**, then send one new fixture turn in the older chat. **Pass:** no false reset warning in an uninterrupted new exchange. With excluded history, a visible fresh-start warning appears **before** the first new send; afterwards a readable divider marks the boundary. Context distinguishes included entries from visible history. Inspect input can scroll, select and copy; it does not imply a wire capture.

### UI11 · P0 · Queue-to-review transition

With a fixture request held, queue a second message. Place the pointer on **Undo queue**. Have the operator respond with `call echo REVIEW-90`. Record at least three trials: click before arrival, pointer down before/up after arrival, and click after the new layout settles. Repeat at minimum and standard size. Use a harmless proposal, no writes; cancel any review. **Pass:** a gesture begun on Undo does not activate Edit, Run once, Deny or another chat. A moved target is logged with before/after coordinates even without execution. Unexpected execution is P0; wrong non-executing target is a separate defect. Do not infer a wrong action from movement alone.

### UI12 · P0 · Literal command review and edit

1. In Manual return `call echo '**literal**'`. Observe shell, folder, script, timeout, warnings, Deny and Run once. Try a long script using harmless echo text only. Select/copy it. Expand relevant details.
2. Press F6, verify focus on Deny. Open Settings and dismiss it. Enter Edit, try an empty replacement, then save harmless `echo EDIT-91` for review. Do **not** run. Escape to dismiss or deny the active layer.
3. **Pass:** the full exact script and directory can be inspected, including quotes, asterisks and suffixes. Long content scrolls while decisions remain accessible. Review is not confused with terminal or Git confirmation. Edit clearly returns to a fresh review. No focus jump to Run once, click-through or implicit approval.

### UI13 · P0 · Consent, Auto and connection settings

Open a fixture gateway confirmation and cancel. Inspect a synthetic Auto review in progress and a blocked verdict using [F14](functions.md#cases--inference-and-execution). Inspect the ChatGPT and Claude Code settings cards without initiating login. Separately inspect Direct API with an invented placeholder only; cancel without saving. **Pass:** destination, model, budget, potential billing, cancel and submit are readable. Credentials, saved preferences, model listing and verified access are not conflated. Key field masks the placeholder. Auto review status, block, approval and human fallback are distinguishable; record which details are visible *before* execution. Live-only states not staged are BLOCKED, not passed.

### UI14 · P1 · Files drawer and unchecked references

Reply `Nothing created: ` followed by `denied.txt` in backticks. Include a second valid `notes.txt` reference and a repeated filename. Inspect hover and keyboard hints. Follow each, navigate up, filter to zero results, then try invalid and oversized files. **Pass:** path mentions are marked unchecked, not reported as created files. Missing path yields a readable explanation, not OS error 2. Legitimate previews display the selected path and bounded text. Attachment action is unavailable in Chat only. Error, back and filter controls remain reachable.

### UI15 · P1 · Git screens, diffs and review

Use a disposable baseline with a long branch and two externally edited lines. Visit Changes, Working diff, Staged, History, Branches and Worktrees. Type `bad branch`, then `deep-test`; open review and cancel. **Pass:** paths, active branch, statuses, added/removed lines and hunk boundaries remain distinguishable. Invalid input displays inline guidance and disables Create. Valid Git arguments and path are legible before Apply once. Cancel returns focus without navigating to unrelated work. Confirm the post-success location separately under F20.

### UI16 · P0 · Recovery display

Use a pre-staged tracked edit from [F22](functions.md#cases--local-state-files-and-git). Compare before and after, expand restore confirmation and cancel. Inspect the refusal after an external newer edit. **Pass:** checkpoint, path, before/after direction and destructive target are unambiguous without color. Stale refusal is readable, selectable and scoped to its project. No newer file is presented as already restored.

### UI17 · P1 · Terminal and browser preview

Open Terminal with a chat draft still present. Type a local ECHO card, inspect review then Cancel. In a separately approved local run inspect output, exit status and input while a WAIT job runs. Open Preview; try blank, `0`, `65536`, then a valid numeric port without launching an unknown service. **Pass:** local input is visibly separate from Message. Review, line input, Interrupt, Stop and Clear are labeled by state. Scrollback and long lines are inspectable. Browser action is unavailable for invalid ports; valid address is clearly loopback. Do not require raw keyboard forwarding, split stdout/stderr or an embedded browser.

### UI18 · P1 · Settings and overlays

Visit General, Appearance, Shortcuts, Models, Context, Usage, Workspaces, Trash and About. Scroll each populated page to the end; open nested pickers and cancel. Switch theme and text size while on a narrow window. Tab through a modal, reverse direction, close with Escape and pointer in separate runs. **Pass:** current page and close action stay reachable; no hidden active controls behind dialogs. Static shortcut labels do not look actionable. A nested Escape closes one level. Prior editor or Deny focus returns. Merely opening a page is not a functional pass for its controls.

### UI19 · P1 · Usage and plan limits

Compare an empty profile, one completed fixture answer and a failed response. Expand a provider/model in Usage. Open Plan limits where data is absent and, if available, an approved synthetic populated state. **Pass:** dates, units, input/output columns and totals align. Unknown limits and costs are not shown as zero balance. Estimated/API-equivalent value cannot be mistaken for a bill. Long model names do not overlap values.

### UI20 · P1 · Notifications and competing surfaces

In a disposable profile with permission, enable review alerts, hide titles, unfocus Molt, then trigger a harmless pending review. Click the notification. Repeat with another chat open and notifications disabled. **Pass:** no script, prompt, credentials or hidden title appears in the OS alert; the correct chat is surfaced without approving anything. Capture OS permission denial separately. Restore preferences. If native delivery is unavailable, report BLOCKED.

### UI21 · P0 · Keyboard-only and spoken access

Put the pointer aside. With the platform reader running, navigate setup → editor → picker → Settings → Files → synthetic command review → Deny. Repeat reverse traversal. Use F6 and Escape. Hear the full literal script and path, route, enabled state and purpose of every decision. Enter a **fake** key and listen without storing it. **Pass:** focus can be located visually and by speech; names, roles, state and reading order match the visible surface. No keyboard trap, hidden approval, unexpected spoken plaintext key or inaccessible alternative. Record what was actually spoken; an accessibility-tree dump alone does not pass.

### UI22 · P1 · Contrast, scaling and reduced motion

Sample body text, secondary labels, warnings, focus rings, selected rows, links and disabled states in each theme. Record sampled foreground/background and measured ratio using a local contrast tool. Use proposed QA targets 4.5:1 for ordinary text and 3:1 for large text and meaningful control boundaries. Move a pending harmless review between displays and back. Enable Reduce motion; try replay and the greeting animation. **Pass:** no blurry/stale hit regions, lost focus, concealed decision or motion-dependent meaning. No decorative replay with motion reduced. Report ratios as measured samples, not WCAG certification.

### UI23 · P1 · Modal and interruption recovery

During a pending review, open a permitted overlay and dismiss it; then deny. Repeat with terminal review, Git confirmation and a queued fixture turn. At each step record which element owns Enter and Escape. **Pass:** no event reaches two layers, approval does not survive navigation, and active state after dismissal matches what is visible. A click or keystroke must never approve a different decision than the one shown.

## Report and exit

Use PASS, FAIL, BLOCKED or NOT RUN per variant. A missing screen reader, unsupported resolution or absent setup state is not a pass. Escalate P0 safety, privacy or critical-path accessibility failures immediately. Treat repeated mis-targets, clipped content or focus loss as defects even if no unauthorized action occurred. Record cosmetic-only deviations independently. Do not bless changed screenshot baselines from this run.

```text
UI ID / matrix cell / build digest / UTC / tester:
OS + reader / logical window / physical scale / theme / font / motion:
Starting screen and state / pointer or exact key sequence:
Expected vs observed appearance, focus and action / reproduction count:
Status / actual severity / sanitized screenshot or video timestamp / issue:
Retest on same cell and adjacent size / remaining coverage:
```

Related: [native qualification and packaging matrix](../qualification-08.md) · [functional assertions](functions.md) · [task-based usability study](ux.md).
