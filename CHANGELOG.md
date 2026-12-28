# Changelog

User-visible changes only. [Version policy](docs/versioning.md) · [Roadmap](ROADMAP.md)

## Unreleased

- You can now choose **Claude Sonnet 5.6** and **Claude Opus 5.6** on the Claude Code plan and Anthropic API routes. On the plan route, the 5.5 versions are under **More models**. Existing chats and defaults stay the same.
- Pressing **Enter** in the model picker keeps your current model when it sits under **More models**, instead of switching to the first one listed.
- Command output no longer flashes across the chat while a command runs and then collapses. It streams inside the command’s row, which stays closed until you open it. If you stop the command, the partial output stays in that row too, instead of filling the chat.
- **Auto** asks you far less often. The separate reviewer now decides every script, including commits, installs, deletions and pushes that used to go straight to you. It is told to block risky steps unless your messages clearly ask for them. No second check stands behind it, so a wrong verdict can do damage. Failed reviews and folders that aren’t a Git root still ask you.
- Commands approved in **Auto** no longer add a line to the chat. Expand a command to see the reviewer’s reason. Blocked commands still show **Not run** and why.
- After a restart, **Auto** chats no longer show a “Command review.” line above approved commands or send it to the model, and a blocked command still says **Not run**. The reviewer’s reasons are not saved. Chats saved by earlier builds are corrected too.
- After three blocked commands in a row switch a chat to Manual, choosing **Auto** again now allows three more before it switches back, instead of one. The limit of 20 blocks per chat is unchanged. The “Switched to Manual” line now stays after a restart.
- **macOS · ChatGPT plan:** Molt no longer rereads the saved password for every model list, turn or follow-up. Existing connections move to one Keychain item on first access. macOS may ask for the old items during that upgrade or for a new build.
- ChatGPT plan inference now stops waiting on a stalled OS credential dialog after at most 60 seconds, or sooner on Stop or a shorter turn deadline. Claude Code reports model, isolation and incomplete-answer problems without showing raw CLI output. An assistant error cannot be overridden by a later success record.
- Reject contradictory Responses frames: a refusal cannot be replaced by a later shell proposal, even with Full access.
- Molt now refuses a damaged model reply that sends a list where a named object belongs, or repeats a key in the same object, for every provider. Before, such a reply could still reach review, or run in **Full access**. The Claude Code sign-in check also refuses lists. A damaged Anthropic stream now ends the turn with the usual message instead of “Worker stopped unexpectedly”.
- **Settings → Workspaces → Save messages…** writes a readable text copy without drafts, attachment blocks, working context or command records. Review the messages themselves for sensitive data before sharing.
- Recover queued messages and pending steering as unsent drafts after an interrupted session. Autosaves retry on failure and quitting offers a last save retry. Use **Edit in new chat** after an unanswered request to revise just your text without repeating work or copying attachments.
- If Molt closes unexpectedly while a command waits for your approval, the reopened chat says **Not run** and shows the command. After **Run once**, Molt saves the chat before the command starts, so a crash leaves an interruption note instead. If that save fails, the command doesn’t run.
- A chat at its end now stays there when the window changes size. Before, an interruption note and **Edit in new chat** could stay hidden behind the message box until you moved the pointer. When an interrupted copy blocks a command, the message now says to discard it, like the button in **Changes → Recovery**.
- Open a running command to follow the latest output, including progress bars and partial lines. “Preview truncated” appears when older output drops out of view.
- Normal and error output now appear together in the order they arrive while a command runs, so new lines no longer land out of sight above earlier errors. When a command finishes, its progress bars show their last state instead of every step run together. **Copy** and the model still get the full output.
- Each model call uses fewer tokens. The status line sent with it is about two thirds smaller: it keeps calls left, context size and any dollar budget, and leaves out token totals, prices and elapsed time. Molt still shows those to you.
- Recheck the reviewed project path before launching a script, omit common credential variables from model-requested shells and retain the beginning and end of long command logs. Native reads, Git and checkpoints exclude more sensitive names and withhold detected private-key blocks.
- ✓, ✗, ● and box-drawing lines in answers no longer show as empty boxes, and you can now approve a command that contains ✓ or ✗.
- Command review now marks characters that look like a space but aren’t one, in the chat and in the terminal, and names them above the command. The shell may read them as part of a word. You can still run the command, so Japanese text with full-width spaces keeps working.
- The terminal no longer runs a command in a folder whose name has invisible characters, because its review can’t show the path exactly. The chat already refused these folders.
- Answers no longer show an empty box after emoji such as ⚠️ and ❤️. Command review still shows the box and keeps **Run once** off, because it can’t display that character.
- **Plan** can now discover files with `find` or `rg --files`, search literal text with `rg`, inspect branches and recent Git history, and read selected lines from larger files. Unsupported requests and failed reads return guidance so the model can continue planning without running shell scripts.
- **Full access** runs commands without individual approvals or reviewer calls after one explicit confirmation per chat. It includes flagged commands and works without Git. Checkpoints are optional. Model changes, forks and restarts reset access. API billing confirmations still apply.
- **Windows:** when Setup can’t replace Molt, for example because Molt is open, it now says so before it changes anything and lets you try again. If the old program stays in place, Setup no longer reports a successful upgrade.
- **Windows:** if the uninstaller can’t remove Molt, it now lets you try again or cancel without changing the installation. Silent uninstall reports an error and leaves everything in place.
- The shield offers Plan, Manual, Auto and Full access. **Chat only** moved to the conversation menu for questions without project context or tools.
- Git status, diffs and history no longer fail at random when Git tidies up its own files at the same moment, for example just after a commit.
- Auto uses supported native reads when sharing is on and no Auto boundaries are set. Read-only branch queries such as `git branch --show-current` can go to the reviewer instead of asking you. Reviewer refusals are visible directly in chat.
- When the model asks for a command Molt can’t accept, such as a script over 8,192 bytes or one with invisible characters, the task no longer stops there. The command still never runs. The model is told why and can try again within the same message budget, and three refusals in a row stop the turn.
- Molt now follows the project’s own instructions. If the folder has an `AGENTS.md`, Molt sends up to 32 KiB of it with every model call. Plan always includes it, Chat only never does, and the other modes include it when **Share project reads automatically** is on. It cannot approve a command, and Auto’s reviewer does not see it. **Settings → Context** shows whether it is sent, and **Inspect input** shows the exact text.
- Each project chat now starts with a short snapshot, so the model has less to look up: your operating system, which common tools are on `PATH` and the names at the top of the project folder. It is sent under the same rules as `AGENTS.md`, never includes private or hidden names, and stays the same for the whole chat. **Settings → Context** shows its size, and **Inspect input** shows the exact text.
- Commands work in folders without Git even when checkpoints are enabled in Manual and Auto. Molt asks you to **Run once** without a checkpoint for each script.

- Mark a file or folder as private from **Files**, or list it in `.moltignore`. Molt leaves it out of its own reads, search, Git reads and new checkpoints. Commands can still open it, including ones **Auto** approves and any command in **Full access**.
- Each finished turn now ends with one line that lists the files its commands changed, new files included. Open it to see the diff. It appears only when the turn has a checkpoint.
- **Undo this turn…** returns every file a turn changed to how it was before, after one review: edits go back, deleted files return and files the turn created are deleted. A file that changed since the turn stays as it is, and the review names it. If anything changes after the review, nothing is undone. **Changes → Recovery** keeps a copy of what the undo removed.
- Checkpoints now also copy new text files that Git doesn’t ignore, and Recovery can restore or delete them. At a folder’s limit of eight, checkpoints that changed nothing are dropped first and older ones of the same turn are joined, so a long turn can still be undone.
- Molt opens straight to your last chat, or to **Chat only** on first launch. **Open folder** is optional, and canceling it leaves your chat and draft in place.
- Lighter desktop styling in both themes: regular-weight text, finer icons, quieter buttons and softer contrasts between navigation, messages and hints.
- Drafts, messages and literal text now use bundled fallback fonts for Japanese and additional monochrome emoji, including 東京 and 🦀.
- In Settings → Models, Escape and Back leave the nested model chooser without applying a selection. Return to the original panel and focus the button that opened it.
- **Full access** is now hard to miss. While it is on, the top of the chat and the message box carry a solid **Full access** label, the message box has a coral outline, and the line below it says that commands run without asking. The sidebar marks every chat that has it, even inside a folded group. What Full access allows and how you turn it on are unchanged.
- **Settings → Appearance → Theme** now offers **System** next to Dark and Light. New installs follow the system. Existing ones keep the theme they had.
- The first time chats leave the sidebar because they were idle for three days, a note there says so and that **Search** still finds them. After an upgrade from 0.7 that can be on the first launch. It stays until you close it and doesn’t come back. **Change days** opens the setting.
- Opening a chat from the sidebar with the keyboard no longer sends the draft saved in it.
- Undo queue stays in place when a command review arrives, including during a click. The gesture cannot switch to Edit.

- ChatGPT plan handles streams that finish individual output items without repeating them at completion. A preview alone still cannot finish a reply. Failed streams identify the event number and stage without exposing their contents.
- Chat only keeps its current exchange across forks and restarts, including completed replies after Stop. Older chats without saved message markers show a fresh-start warning instead of sending unverified history. Settings → Context counts only included messages in Chat only.
- Paths mentioned in replies are labeled as unchecked. Missing previews explain that the file may not have been created.
- Branches flags invalid names before review and stays open after creating or switching branches.

- ChatGPT plan requests now ask only for event streams. Molt accepts a complete Responses event stream even when the server omits or mislabels its content type. Failures show a safe response category rather than the provider body.
- Claude Code now gets consistent instructions for final answers after a command. Errors distinguish a one-turn or structured-output failure from account and usage issues. If a follow-up fails, check the previous command result before repeating it.

- Fixed ChatGPT sign-in getting stuck after account selection. The browser confirms success only after Molt verifies and saves the connection. Molt requests window focus to show the result.

- Projects stay visible when all their chats are in **Needs you**, **Working** or **Pinned**. Those chats now show their project name, and the folder’s **+** still starts a conversation there.
- **Native subscriptions:** connect ChatGPT from **Settings → Models → ChatGPT plan**. Authorize Molt separately, list plan models and sign out without Codex. Progress is preview-only. Native calls go through the same command review as API models. Text resembling a shell request cannot start a command.
- **Claude Code plan:** connect a subscription from **Settings → Models** using the official Claude Code CLI. Choose a model in a new chat and confirm each turn. See reported windows under **Plan limits**. Paid usage credits may apply if enabled in Claude Code. No API-key fallback.
- **Retired text bridges:** existing Codex chats require the new ChatGPT sign-in. Legacy Claude Code, Fable subscription and Ultracode chats stay readable but cannot send. No credentials or billing routes migrate. New profiles start on GPT-6.2 Sol.
- Set per-mode call limits and an optional estimated dollar cap per message in **Settings → General**. Manual defaults to 32 calls and Auto to 200 including reviews. Billing confirmations show the limits. Changes never extend a running turn.
- Long builds can request up to 24 hours, with a warning over 30 minutes. Active inferences can run for 30 minutes but stop after 120 seconds idle. The input limit now reflects the selected model’s context window.
- API replies that include text before a command now reach command review instead of ending the turn. The text can show in the live preview and never counts as a command.
- Claude API chats use prompt caching, which lowers the cost of long turns. A single short turn can cost slightly more.
- Claude API chats keep earlier status messages in the request, so newer Claude models can keep using their earlier reasoning instead of refusing the next step. Reasoning from before a context rewrite is left out.
- OpenAI replies no longer fail when the service sends keepalive events during long reasoning.
- Claude API replies can be longer: up to 64,000 output tokens for known models, up from 8,192. A reply cut off at the limit now says so, and nothing in it can run.

- Send a new chat in the background with ⌘Enter / Ctrl+Enter and keep typing in a fresh composer. Pending commands appear in **Needs you**.
- **Queue** holds the next turn until the final answer. **Steer** redirects the current turn after command output or marks a pending command **Not run**. Neither action approves a script. Queued turns still require any applicable billing confirmation.

- The sidebar is now an inbox. **Needs you** surfaces approvals, errors and unread replies above collapsible **Working**. Pins stay visible. Shift-click to settle, snooze or rename a range of chats.
- **Settle** replaces Archive. Undo from the toast with ⌘Z / Ctrl+Z. Snoozed chats return to **Needs you**. Search still opens settled and snoozed chats.
- Quiet chats settle after three idle days (adjust or disable in **Settings → General**), or after a clean task branch merges into its original parent. Removing a worktree keeps pinned history visible.

- Empty Trash after confirmation while other chats are working or awaiting approval. Their replies, interrupted previews and command timings stay with the original conversations.

- The sidebar collapses automatically below 884 pt and steps aside for drawers without losing your preference. Long project, branch and file names keep their distinguishing endings; hover for the full value or focus a project or branch by keyboard.
- Multiline drafts grow with wrapped text, scroll at a bounded height and keep the caret in view when the window changes size. Conversation spacing, keyboard focus and pressed states are clearer in both themes.
- Search stays in place as results narrow. Activity keeps timings and call counts separate from long names, workbench tabs stay put between views, and contextual menus identify the project or conversation they affect.

- First-run setup, **Manage models** and Settings now open one Models page. See saved models, setup options and unverified access separately, compare plan and API billing, and choose a default without switching an open draft.
- The model picker groups choices by billing route, prioritizes configured models over examples and keeps search and management controls in place as results narrow.

- Settings now puts new-chat defaults and command review rules in General. Removed placeholder controls for suggestions, editors, MCP servers, Skills and Git remotes.
- Updated Appearance, grouped keyboard shortcuts by task and moved **Copy draft** to Context. Usage separates reported prices from estimates and shows each model’s share of tokens. About now distinguishes temporary windows from saved profiles.
- Settings uses consistent controls, spacing and feedback in both themes. Direct API key actions fit the minimum window width.

- In command review, enter a reason and choose **Deny and continue** to ask the same provider for another approach without running the script. **Deny** and **Esc** still end the request without sending a reason.
- Choose **Edit** to change a proposed script. **Save for review** shows the exact replacement and requires a fresh **Run once**. History marks your edit, and the provider receives the edited script with its output.

- Command reviews now highlight patterns such as force pushes, recursive deletes and running a download. Hover over a label or use a screen reader for details. These hints can miss hazards; always read the full script before choosing **Run once**.

- Turn on desktop notifications in Settings → General to hear about command reviews and failed turns while Molt is unfocused. Finished answers are optional. Click to return to the conversation without acting on it. Titles are hidden by default; automatic titles always stay private.

- **Manual** replaces Ask. In Settings → General, **Share project reads automatically** lets Manual answer supported reads without a click. It’s on for new profiles and off on upgrade. Old Auto inspect chats open in Manual. Every real shell script still requires a fresh decision.
- **Plan** can read project files and Git information but cannot run shell scripts. **Chat only** uses a separate draft and conversation context without project data or tools. Existing Plan chats and the old Plan startup preference become Chat only.
- Native reads now support common configuration and text files, line ranges, literal project search, and bounded Git status, diffs, log and commit statistics. Sensitive names are excluded; review the sharing setting before working with private projects. On Windows, search results use the same path separators whether you search a file or its folder.

- **Auto** can run scripts without a click after a separate review on the chat’s connection. It enables checkpoints and can incur extra charges. Set restrictions in the conversation menu and choose reviewers in Settings → Models. Activity shows **Blocked** and **Needs you**. **Manual** (formerly Ask) stays the default; Auto resets on restart and fork.

- Settings Close now works even when the page is scrolled. Tab reaches named controls in order, and dismissing a menu or dialog returns focus to the message, terminal input or Deny during command review.

### 0.8.0 install and access

- Screen readers can now reach the question, shell and time limit as text in command reviews, alongside the literal directory and script.
- Added a [build provenance verifier](docs/install.md#verify-github-build-provenance) for eligible main-branch packages. Development branch packages are not attested releases.

- ChatGPT uses the official Codex CLI. **Settings → Models → Codex / ChatGPT** offers an explicit sign-in check and, when signed out, CLI browser sign-in. Unreleased direct-preview chats are history-only. Check plan usage through the link to ChatGPT settings.
- Missing tools no longer finish setup or enable Send. Save a default offline, install and rescan, or choose another route without losing the draft.
- Direct API and gateway fields keep their labels. Paid checks and key deletion are separate from local setup.

- Browse files offline or open a non-blocking first-run setup guide. Rescan local tools, choose a model or configure a direct API without sending a message. Open the native folder chooser with ⌘O / Ctrl+O.
- Pip springs from a cracking pixel-art shell, opens the laptop, waves once and rests both claws at the keyboard. Click Pip in an empty chat for another wave. The resting pose also appears in the launcher and website icons. The sidebar, setup guide and About panel show Pip at dusk in dark mode and at sunrise in light mode.
- Press F6 to focus the message or, during a model command review, Deny. Navigate with visible focus rings and native accessibility labels on conversation, model and settings controls.
- Verify checksums and build metadata for native development packages. Install a Mac app, a per-user Windows build or a Debian package without building Rust. GUI shortcuts ask for a project before opening a chat. Cancel to exit without choosing a default project.

### Project website

- Browser tabs and new home-screen shortcuts now request the current Pip icon even when an older version is cached.
- Updated coastal artwork and Captain Pip now load on a normal revisit, even if earlier scenes are cached. Pip and the laptop sit on a wider, sunlit rock beside an uneven ridge of coastal boulders.
- Pip waves once from the seaside when you open the homepage. With reduced motion enabled, Pip stays at the keyboard. The seaside illustrations have new pine-covered headlands, and Pip wears a skipper’s cap at the helm in the footer.
- The production Pages address redirects to [moltharness.dev](https://moltharness.dev/), keeping paths and query parameters. Branch previews remain separate.
- Look for pixel-art Pip at the laptop in the website header and footer, browser tabs and saved home-screen shortcuts.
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
