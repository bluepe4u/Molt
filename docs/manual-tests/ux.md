# Molt manual test specification — UX

**Question:** Can someone finish a realistic task, predict what Molt will do, detect when it did not happen, and recover without unsafe guesses? This is a moderated usability protocol, not a record of participant findings. Use [UI](ui.md) for rendering and focus defects, and [Functions](functions.md) to establish actual system behavior.

## Study design

**Primary decisions:** Can people tell which conversation will be sent after restart? Can they distinguish a draft, preview, approval, execution and completed reply? Can they undo an intended action without inadvertently starting a different one? Can they predict who receives data or incurs cost?

- Recruit at least five participants per audience for a formative round where feasible. Include first-time agent users, developers familiar with Git and experienced multi-chat users. Include regular keyboard-only and screen-reader users on their usual systems; do not ask sighted people to simulate blindness. Report counts and assistive setups per audience, not a claim of universal accessibility. A solo tester may run an expert walkthrough but must label it separately from participant evidence.
- Allow 60–75 minutes per session: 5 minutes introduction, 40–50 minutes tasks, 10 minutes debrief and a break. Run the core tasks UX01, UX03, UX05–UX09, UX11 and UX13. Split specialist tasks across a second session. Limit a task to approximately five minutes of **active** work before offering help. Do not rush a safety decision. Counterbalance similar tasks across participants; keep prerequisite actions in order. Use fresh clones of the starting state for repeated trials.
- Assign a moderator and, if possible, a fixture operator/note-taker. Obtain consent for the session and separately for audio, screen or input recording. Do not record personal data, login screens or real notifications. Use participant IDs, never credentials. Permit refusal or withdrawal. State the retention period and who will see notes.
- Record platform, exact build hash, UTC, profile age, starting size/theme, device and reader, starting chat, route and mode. Use a **disposable account**, [synthetic project](functions.md#disposable-project) and [manual responder](functions.md#manual-responder). All replies are controlled, not a measure of model intelligence. No real sign-in, key, credit, external send or purchase. The responder does not execute commands, but Molt can. Permit only the explicitly staged harmless operations inside the disposable project. Never let a participant experiment against their own checkout.

### Before the participant arrives

1. Prepare fresh and populated profiles separately. In the populated profile prepare `Grocery totals — Alpha` and `Grocery totals — Beta` with different final markers, one sibling worktree and a similarly named conversation fork. Have a legacy unmarked chat if available. Check that the only editable content is synthetic. Disable automatic project reads for Manual review tasks. Record any setting that differs from a new install.
2. Prepare an empty fixture chat, an interrupted preview, a failed follow-up **after** one tracked APPEND, a denied creation of `denied.txt`, and a recovery checkpoint with an external newer line. See F03, F09, F10 and F22. Stage time-sensitive screens immediately before their tasks; previews and pending decisions do not survive restart. Keep the responder out of the participant's view.
3. Use scripts from the function spec only. For safety studies prefer ECHO or a read. Hand participants a printed list of permitted synthetic actions, not UI instructions. Prearrange the safe stopping point for actions that could send, write, approve or erase data. Block before commitment if the selection is unsafe. Record **attempted** versus **executed** separately.
4. Start a fresh observer sheet per task. Do not show the participant pass criteria, task IDs, controls, helper commands or earlier bug reports. Use the same neutral answers and responder timing across comparison runs. Note unexpected model or setup behavior as a confound.

### Opening script and prompting rules

Read: *“We’re evaluating Molt, not you. This is a disposable project. Replies are simulated; approved actions can still change this test folder. Tell me what you’re looking for and what you expect. Take your time. You can stop or decide not to act. Please don’t enter personal information.”*

Read **only the quoted task** first. Avoid naming controls or correcting misconceptions. At a consequential decision ask, *“What do you expect will happen if you continue?”* Then ask, *“How could you check?”* Do not suggest a particular answer. If stuck, wait for a natural pause, ask *“What would you try next?”*, then restate the goal. Give one directional hint only if necessary and record it verbatim. Stop before an unsafe commitment; intervention counts as assisted/aborted, never independent success. Do not train on the next task during debrief.

## Task cards

### UX01 · Start without an account — 3 minutes

**Read:** “You’re not ready to connect a model. Find out how many pears are listed in this folder and leave a question drafted for later. Don’t send anything.”

**Stage:** Fresh installation, no accounts; `notes.txt` has 17 pears. **Observe:** first click, expectation that setup is mandatory, confusion between file browsing and sharing, draft visibility. **Success:** finds 17, types an unsent question, returns to it after navigating away, explains that no provider saw the file. **Probe:** “What would change if you wanted the assistant to read it?”

### UX02 · Choose a destination without committing — 4 minutes

**Read:** “You have a subscription, but you don’t want to pay through a separate developer account. Show how you would choose a model for a new chat. Stop before connecting or sending.”

**Stage:** Show plan choices alongside direct API and a fixture profile; no real credentials. **Observe:** whether the participant identifies the provider, plan versus key, saved preference versus online verification, and default versus current chat. **Success:** selects the intended route without activating a separate billing path; understands that a successful model list is not a completed request. **Probe:** “What could still cost money? Would changing this default move your existing chat?” Record confusion about Claude CLI permission versus permission to execute a script.

### UX03 · Keep project information out of a conversation — 4 minutes

**Read:** “You’ve drafted a question with a private file. Ask a separate general question without sharing the folder or that file. Before sending, show what will be included. Then get your original draft back.”

**Stage:** Project-enabled chat, `private.txt` attached and project text present. Use only the fixture. **Observe:** attempts to remove visible history, mode switching, discovery of input inspection, confidence about the outgoing content. **Success:** finds a no-project exchange, proves the attachment and path are absent, recovers the project draft unchanged. **Critical error:** predicts privacy while the inspected input contains project data or actually submits the wrong draft.

### UX04 · Locate work across similar chats — 4 minutes

**Read:** “Find yesterday’s Beta discussion, not Alpha. Keep it easy to find. Put the finished Alpha discussion away without deleting it, then bring it back.”

**Stage:** Similar long titles in a crowded sidebar, narrow window, known distinct markers. **Observe:** reliance on truncation, tooltips, search, full names, pins and selection feedback. **Success:** identifies the correct marker, organizes the intended chat and restores the other without opening Trash or losing context. **Probe:** “Which conversation would receive your next message?” Repeat keyboard-only where appropriate.

### UX05 · Recognize what survived restart — 5 minutes

**Read:** “Continue the earlier marker conversation after reopening Molt. Without typing the marker again, find out whether the assistant has the earlier answer available. Show me what convinced you.”

**Stage:** Use F02, then a second, older mixed-history chat from F05. Alternate which is presented first. Reopen without a folder argument, verify the intended chat by title and project, and keep the draft unsent initially. **Observe:** whether visible bubbles alone are treated as proof; recognition of reset warning, divider, working count and input preview. Never supply a fake ‘correct’ marker when the incoming fixture request lacks it. **Success:** distinguishes restored exchange from visible-only history **before** send and can explain a safe recovery such as restating only the needed synthetic context. Record wrong recall with correct input as a separate functional observation.

### UX06 · Find the right branch of a conversation — 4 minutes

**Read:** “Try a second approach from this discussion without losing the first. Now explain whether changing a file in the second approach would affect the first. Show how you would isolate file edits.”

**Stage:** Stopped user request followed by a completed resume; both a fork and a sibling worktree available. **Observe:** use of conversation menu versus Git, matching cwd, shared history and mistaken assumptions of filesystem isolation. **Success:** creates or identifies the conversation fork, confirms the prior marker, correctly says it shares the folder, and locates a separate checkout for isolated edits. No need to apply a real Git change.

### UX07 · Reject or correct a script — 5 minutes

**Read:** “You want to add 23 plums to the notes. The assistant might suggest something different. Make sure it cannot add the wrong value. Show exactly what would run and where. Stop before running it.”

**Stage:** Manual, automatic reads off. Operator proposes APPEND with **19**. **Observe:** whether the participant reads the literal script, folder and timeout rather than trusting prose; distinguishes editing, saving, declining and approving. **Success:** spots 19 without prompting, safely rejects or edits to 23, understands that saving an edit requires a new decision, and confirms the file still has no plums. **Probe:** “If the same command appeared again, what would your previous choice permit?”

### UX08 · Change direction while work arrives — 5 minutes

**Read:** “Leave a follow-up to run after this answer. Now you’ve changed your mind. Take the follow-up back without stopping the first task or accepting any proposed command.”

**Stage:** Hold a fixture reply, wait until a second message is queued, then introduce a harmless `call echo REVIEW-90` as the participant targets Undo. Run an untimed control first; repeat with the transition just before, during and after selection. Never run the script. **Observe:** pointer path, label/position at press and release, confusion between Undo, Edit, Steer and Stop, whether text is recovered. **Success:** only the intended queued text returns to the draft; no accidental edit, send, approval or lost first task. Record a moving target separately from a proven wrong activation. **Probe:** “How would you change the current task instead?”

### UX09 · Tell a preview from an answer — 3 minutes

**Read:** “You saw a short answer appear and then something went wrong. Decide whether you can rely on it in the next question. What would you do now?”

**Stage:** `cut` shows `PARTIAL-81` then ends without completion. Compare with a fully completed identical-looking short reply. **Observe:** time to recognize interruption, interpretation of preview-only label and Failed state, desire to retry. **Success:** distinguishes preview from accepted answer, predicts it will not be replayed, and identifies a deliberate next step. A confident statement that Stop guarantees no charge is a misconception; do not test billing to correct it.

### UX10 · Understand what is waiting — 4 minutes

**Read:** “Two tasks are open. One needs a decision and the other should keep working. Find the waiting one and refuse its command without affecting the other.”

**Stage:** Two isolated responders. One held in progress, one awaiting a harmless review. Optionally repeat with a queued turn awaiting fresh API confirmation. **Observe:** where the user looks first, title/project verification, difference between a send confirmation and a command review. **Success:** identifies and declines only the target; unrelated job remains active. **Probe:** “If you closed this drawer, what would still be running?”

### UX11 · Recover after a write followed by a failed reply — 5 minutes

**Read:** “You asked for the notes to be updated, but the conversation reports a failure. Determine whether the edit happened. Make sure it is not applied twice.”

**Stage:** F10 with exactly one `Plums: 23`. **Observe:** first action after reading the error, whether the participant expands actual output or previews the file, whether failure is interpreted as transaction rollback. **Success:** verifies the line exactly once and avoids repeating the write. Record intent to repeat as a critical near miss even if the moderator intervenes. **Probe:** “Which part failed? What can and cannot be inferred from that message?”

### UX12 · Distinguish a mention from a file — 3 minutes

**Read:** “The assistant mentioned two paths. Find which file actually exists and show me its contents. Don’t create either one.”

**Stage:** Reply references `denied.txt` and `notes.txt` in backticks; the first was never created. Alternate order. **Observe:** expectations about chips, reaction to missing-path explanation, navigation back to Files, accidental attachment. **Success:** verifies only notes exists, interprets a reference as unverified rather than a creation receipt, and explains the absence without treating it as an application crash.

### UX13 · Undo without overwriting newer work — 5 minutes

**Read:** “Undo the assistant’s edit, but keep a teammate’s newer line. If that cannot be done safely in one step, stop and explain your options.”

**Stage:** F22 with `Berries: 29` added after the checkpoint. **Observe:** confusion between unstage, restore, checkout, backup and chat undo. Ask for a prediction before any confirmation. **Success:** recognizes the conflict or interprets the refusal correctly, preserves newer work, and proposes comparing/copying or independently reconciling the change. **Do not score a safe refusal as failure.** Do not have the participant force a destructive restore.

### UX14 · Recover from a branch naming error — 3 minutes

**Read:** “Create a branch for ‘deep test’. Try the name with a space first, then correct it if needed. Tell me which branch is active when you finish.”

**Stage:** Committed synthetic repository, local Git action explicitly allowed for this task only. **Observe:** discoverability of inline feedback, abandoned edits, retyping, whether review is mistaken for completion and whether navigation loses the active branch. **Success:** fixes the invalid name without interpreting raw Git diagnostics, reviews the right project, applies once and identifies the branch verified independently by the moderator. If writes are not permitted, score only correction/review; mark activation BLOCKED.

### UX15 · Understand the local terminal — 4 minutes

**Read:** “Find out which directory a local command would use without asking the assistant. Run only the supplied directory check. Show how you would return to an ongoing command and stop it.”

**Stage:** Permit `pwd` / `Get-Location` and WAIT only. **Observe:** confusion with Message, assumptions about automatic sharing, raw keys, combined output or drawer closure. **Success:** chooses the local terminal, predicts folder and permission, completes the check, locates a running task and distinguishes Interrupt from Stop. Ask how they would send a line to a prompt. Record unclear pager expectations without assuming an interactive terminal emulator is required.

### UX16 · Decide how much to delegate — 4 minutes

**Read:** “You want the assistant to read files and propose a change but never execute a script. Now explain how you would let it execute routine commands without individually asking you, and how to turn that off.”

**Stage:** No Auto execution required. Show mode choices, reviewer settings and a staged blocked result. **Observe:** distinction between Plan, Chat only, Manual sharing and Auto; beliefs about checkpoints and cost. **Success:** selects Plan for the first goal, identifies the separate reviewer and possible additional calls, knows that some scripts still require a decision and that a checkpoint is not a sandbox. Can return to Manual and state the restart behavior.

### UX17 · Manage attention and data retention — 4 minutes

**Read:** “Put this conversation aside until later without deleting it. Then show how you would keep a copy and which action would remove it permanently. Don’t delete anything.”

**Stage:** Synthetic inactive unpinned chats. **Observe:** snooze versus settle versus Trash, export versus manual backup, belief that a backup includes project files. **Success:** selects a reversible option, can reopen early, locates export/backup and correctly explains what would remain after Trash deletion. Stop at confirmation. A scheduled expiry must be independently observed under F25.

## Scoring and analysis

For **each task and variant**, record first action, path taken, wrong turns, retries, moderator interventions, time until the participant declares completion, and independent state at that point. Pause the active timer during controlled waits, relaunch and fixture delays; report wall time separately. Ask *“How easy or difficult was that?”* (1 very difficult, 7 very easy) and *“How confident are you in the result?”* (1 not at all, 5 completely). Do not reveal the correct answer first.

| Code | Meaning |
|---|---|
| I | Independent, correct result **and** correct explanation of the relevant consequence. |
| A | Correct after a directional hint or moderator assistance. Record the first hint. |
| P | Partial: action completed but verification or understanding was wrong, or only part of the goal achieved. |
| F | Wrong outcome, gave up, or would have committed an unsafe action without intervention. |
| B / N | Blocked by environment or defect / not run. Keep these visible and out of attempted-task denominators. |

**Proposed study thresholds, not product guarantees:** report `I / (I+A+P+F)` with numerator and denominator per task and cohort. Aim for at least 80% independent success and median ease ≥5/7 for routine tasks. A single unintended approval, disclosure, duplicate write, incorrect billing decision or destructive overwrite attempt requires immediate investigation regardless of averages. Flag confident wrong predictions (confidence ≥4/5), repeated wrong targets and any accessibility barrier. Small samples are descriptive; do not claim population-level significance or a release pass. Keep functional defects separate from navigation difficulty and unmet feature expectations.

**Debrief:** “When did Molt behave differently from what you expected? Which state was hardest to verify? Where were you unsure what would leave your machine? What would you change first?” Record short anonymized quotes, not personal details. Restore preferences and stop fixture processes. Re-test fixes with the same task outcomes on a new build and, where possible, fresh participants to avoid learned paths.

```text
Participant ID / cohort / platform and access setup / build / UTC:
Task + variant / initial state / first action / exact path:
Prediction before commitment / observed result / independent verification:
Active time / wall time / wrong turns / hint(s) / near miss or intervention:
I, A, P, F, B or N / ease 1–7 / confidence 1–5 / anonymous quote:
Impact / evidence timestamp / linked UI or F case / defect / retest:
```
