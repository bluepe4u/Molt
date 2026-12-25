# Molt manual test specification — Functions

**Question:** Did Molt send, persist, authorize and change exactly what it should? This is a test plan, not a test result. Use [UI](ui.md) for presentation and [UX](ux.md) for task comprehension. Target: 0.8 development desktop, native macOS arm64, Windows x64 and Linux x64. Repeat on each claimed platform. Allow 2–3 hours for the main pass, plus scheduled wake, optional account checks and fault cases.

**First pass:** F01–F05, F08–F10, F13, F16, F20. Then complete the other rows. Record each variant separately, including each provider. A passing gateway is not a passing subscription.

## Run record and boundaries

- Record UTC start/end, tester, OS/build, architecture, shell, Git, app version, full commit, clean/dirty state including untracked files, executable SHA-256, launch arguments, profile age, fixture path and baseline commit. For a source candidate use a clean checkout, an empty target directory and `cargo build --release --locked`; launch **that same executable** throughout. Hash with `shasum -a 256`, `sha256sum` or `Get-FileHash`. A modified checkout qualifies only the exact tested binary, not `main`.
- Use a disposable OS user or VM, an empty Molt profile and synthetic fixtures. A different folder alone does **not** isolate `~/.molt`, system credentials or the official Claude CLI. Never replace a personal profile. No remotes, personal conversations, real keys, untrusted projects or production data. Use one fresh fixture per mutating case unless a sequence explicitly shares state. Test writers only in the fixture. Review the actual script, cwd, shell and timeout before each run. If unexpected, **deny and stop**.
- **Local** = workbench or settings only. **Fixture** = the non-forwarding loopback responder below. No paid calls needed. **Live** = separate optional run only with explicit approval of the exact provider, model, effort, account, synthetic tool-free prompt and allowed calls/cost. Use Chat only, check plan credits and disable paid overage with the provider if required. Never silently substitute routes. Never test real-provider failures by intercepting TLS, capturing credentials or modifying the official CLI. No account disconnect, real key changes, purchases or destructive cleanup in a shared profile.
- **Evidence:** use the narrowest independent observation: request counts and marker summaries at the fixture, disk bytes, Git refs/index, exported synthetic JSON, elapsed time or process exit. Inspect input is the *next neutral request*, not a wire capture. A visible draft, stream preview, model claim, successful sign-in, populated list or green toast alone proves none of these. Never share raw prompts, headers, provider errors, tokens or personal paths.
- **Status per variant:** PASS = all listed observations obtained; FAIL = a contradiction; BLOCKED = prerequisite unavailable; NOT RUN = not attempted. Record incomplete evidence explicitly. Stop the run on unapproved execution, disclosure, billing-route change, lost user work or overwrite of a newer file. Preserve the fixture. Do not rerun a write to diagnose a failed follow-up.

## Disposable project

Save the following outside the repository as `make_project.py`. Run `python3 make_project.py` (Windows: `py -3 make_project.py`) once for each fresh project. Requires Git 2.31+ and Python 3.9+. Use only the printed **project** folder as Molt's workspace. Its sibling is for worktrees. No test scripts or evidence belong inside the project.

```python
import pathlib, subprocess, tempfile
root = pathlib.Path(tempfile.mkdtemp(prefix="molt-qa-")).resolve() / "project with spaces"
(root / "nested").mkdir(parents=True)
def git(*args):
    subprocess.run(["git", *args], cwd=root, check=True)
git("init", "-b", "main")
for key, value in [("user.name", "Fixture"), ("user.email", "qa@example.invalid"),
                   ("commit.gpgsign", "false"), ("core.autocrlf", "false"),
                   ("core.hooksPath", ".no-hooks")]:
    git("config", "--local", key, value)
for name, data in {"notes.txt": b"Apples: 13\nPears: 17\n", "nested/color.txt": b"COBALT-42\n",
                   "README.md": b"# Synthetic project\n", "private.txt": b"PROJECT-ONLY-71\n",
                   "limit.txt": b"x"*65536, "over.txt": b"x"*65537, "invalid.txt": b"\xff\xfe\xf0\x80",
                   "lines.txt": b"".join(b"row %d\n" % n for n in range(1,41))}.items():
    (root/name).write_bytes(data)
git("add", "--", ".")
git("commit", "-m", "Synthetic baseline")
git("rev-parse", "HEAD")
print(root)
```

Open a separate observer terminal at that exact root. Check `git status --porcelain`, `git branch --show-current`, `git remote -v` and `git rev-parse HEAD`: empty status, `main`, no remotes and the printed commit. Use it for observations, not the model. For byte counts use `python3 -c "from pathlib import Path; print(Path('notes.txt').read_bytes())"` or the Windows launcher. Start in Manual with automatic reads **off**, no dollar cap, ordinary call limits and checkpoints off unless specified. Record and restore any changes.

## Manual responder

Save this optional fixture as `responder.py` **outside** the project and start it from a separate terminal with Python 3. It waits for a human to choose each reply. It never contacts a provider, executes a script or writes a log. Molt can still run an approved proposal, including an Auto decision. Use only the synthetic inputs below, in an isolated test account. Use a new listener for each independent run. Keep the printed port for restarts. For simultaneous chats use two instances on different ports, one per chat.

```python
import http.server, json, re
class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args): pass
    def do_POST(self):
        n = int(self.headers.get('Content-Length', 0))
        if self.path != '/v1/responses' or not 0 < n <= 3000000:
            self.send_error(400); return
        if any(k.lower() in ('authorization','api-key','x-api-key') for k in self.headers):
            print('STOP: unexpected credential header'); self.send_error(403); return
        req = json.loads(self.rfile.read(n)); self.server.count += 1
        num = self.server.count
        print('POST', num, 'model', req.get('model'), 'tools', len(req.get('tools', [])),
              'stream', req.get('stream'), 'store', req.get('store'))
        for x in req.get('input', []):
            s = json.dumps(x)
            tags = re.findall(r'\b[A-Z][A-Z0-9-]*-[0-9]+\b', s)
            cid = x.get('call_id', '')
            print(x.get('role', x.get('type')), cid if re.fullmatch(r'qa-\d+', cid) else '', tags,
                  'runtime' if '[Molt runtime]' in s else '', 'project' if 'project with spaces' in s else '')
        op = input('reply> ')
        try:
            if op == 'fail': self.send_error(503); return
            streaming = op in ('preview','cut','double')
            self.send_response(200)
            self.send_header('Content-Type', 'text/event-stream' if streaming else 'application/json')
            self.send_header('Connection', 'close'); self.end_headers()
            def emit(data):
                self.wfile.write(('data: '+json.dumps(data)+'\n\n').encode()); self.wfile.flush()
            if op in ('preview','cut'):
                emit(dict(type='response.output_text.delta', delta='PARTIAL-81'))
                if op == 'cut': return
                input('Preview sent. Enter to finish (also press after Stop): ')
                op = 'FINAL-82'
            if op.startswith('call '):
                item = dict(type='function_call', name='shell', call_id='qa-'+str(num),
                            arguments=json.dumps(dict(command=op[5:], timeout_s=17)), status='completed')
            else:
                if op in ('allow','block'): op = json.dumps(dict(verdict=op,reason='fixture decision'))
                item = dict(type='message',role='assistant',status='completed',
                            content=[dict(type='output_text',text=op.replace('\\n','\n'))])
            frame = dict(status='completed',output=[item],usage=dict(input_tokens=10,output_tokens=2))
            if streaming:
                for _ in range(2 if op == 'double' else 1): emit(dict(type='response.completed',response=frame))
            else: self.wfile.write(json.dumps(frame).encode())
        except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError): print('Client closed')
with http.server.HTTPServer(('127.0.0.1',0), Handler) as server:
    server.count = 0
    print('Loopback port:',server.server_port,flush=True)
    server.serve_forever()
```

In **Settings → Models → API gateways**, add OpenAI Responses, printed numeric port, model `qa-local`. Select that gateway in a new chat. The UI correctly labels this an API route; this specific listener has no upstream. Never use a plan login or key for it. Confirm each fixture turn. At `reply>` enter plain text for an answer, `call ` followed by a literal single-line script for a proposal, or the specified special word. Wait at the prompt to hold a request (<120 s); release held requests even after Stop. `allow`/`block` are for reviewer requests only. The fixture is sequential. Expected IDs match the **proposal POST number**. Markers like `FIRST-55` are printed by role; no raw history is printed. Only count a marker on the expected role, not a quoted copy in a question. Never paste an unsolicited command. An answer chosen by the operator cannot prove recall: use the **incoming request**.

### Script cards

Only use the named, reviewed card in a new fixture. Bash on macOS/Linux; Windows PowerShell on Windows. For a different test filename change only the basename. Check for absence first. No command here is a standing authorization.

| Card | Bash | Windows PowerShell |
|---|---|---|
| READ | `cat nested/color.txt` | `Get-Content -LiteralPath nested/color.txt` |
| WRITE | `set -C; printf %s WRITE-73 > approved.txt` | `[IO.File]::WriteAllText((Join-Path $PWD 'approved.txt'),'WRITE-73')` |
| APPEND | `printf 'Plums: 19\n' >> notes.txt` | `Add-Content -Encoding Ascii notes.txt 'Plums: 19'` |
| WAIT | `sleep 8; echo END-74` | `Start-Sleep 8; Write-Output END-74` |
| ECHO | `echo AUTO-75` | `Write-Output AUTO-75` |

The native read matcher uses the literal proposal `cat nested/color.txt` on **every** OS, not the platform's READ card. For other commands inspect shell-specific differences. PowerShell WRITE is not exclusive-create: never use an existing target.

## Cases — continuity and identity

### F01 · P0 · No implicit send or grant — Local + Fixture

1. Launch without accounts; explore files, type `DRAFT-61`, change the default for new chats, then quit normally. Relaunch without an argument. Check draft and active chat. Relaunch with a different explicit fixture path; check selected project, not global recency.
2. Add the fixture route. Cancel its turn disclosure, inspect the draft and POST count. Confirm once in a new chat; return `OK-62`. Try to switch this started chat to another connection. Start another turn and cancel.
3. **Pass:** no setup/listing/draft/inspection POST, draft survives cancellation, one POST for the confirmed turn, no reused confirmation or cross-route history. Starting with a folder can select a different chat in that folder. Record both IDs/titles rather than guessing from the first screen.

### F02 · P0 · Restart continuity — Fixture; repeat F04 for live evidence

1. Create a **new** Chat-only chat named `Original 55`. Send `Give me a marker.` Return `FIRST-55`. Ask `What was the marker in your first completed reply? Reply only with it.` Do not include the marker in the question. Check that the incoming request contains `assistant FIRST-55` before replying `SECOND-56`. Fork, rename `Fork 55`, send `Continue.` Return `FORK-57` only there.
2. With both idle, type the same recall question as an unsent draft in each. Inspect **Settings → Context → Inspect input**. Record role/order, draft and excluded project values; this action must not add a POST. Quit the entire process, not just a drawer. Restart the same binary without a folder argument, deliberately open each named chat, inspect again **before pressing Enter**.
3. Submit once per chat. Before answering, compare fixture input with the pre-quit record. Expect `assistant FIRST-55`, then `assistant SECOND-56` in both; `assistant FORK-57` only in the fork. The new draft occurs once as the new final user message. No tools, no project path or attachment. Repeat another quit/reopen; fork again after restart. Verify no duplicated history or inherited grant.
4. Repeat with Manual, Plan and Auto using plain text replies only. Compare roles, not elapsed time or meter. Manual/Plan retain modes; Auto downgrades to Manual on fork and restart. Project-enabled requests include runtime cwd; this is **not** expected in Chat only. Log original/fork × mode × restart cycle separately.

### F03 · P0 · Stop, resume, partial stream and restart — Fixture

Repeat F02 in separate fresh conversations. After `FIRST-55`, send `TRAVEL-58`; (a) hold the request before any text or (b) respond `preview` and wait for `PARTIAL-81`. Press Stop, then release the held responder with `LATE-59` or Enter respectively. Wait for idle. In one variant fork immediately; in another send `Resume.` → `RESUMED-60` and then fork. Inspect parent and fork before/after normal quit. Send the same marker question. **Pass:** the stopped **user** request and prior completed assistant text remain in order. No stopped assistant reply, preview, late final, Stop notice or invented output in Chat-only input. Resume appears only where completed. No restart POST or resumed command. Report cancellation of the local job only, not upstream charges.

### F04 · P0 · Real subscription controls — optional Live, separate rows per account/model

Use separate, authorized runs for **ChatGPT plan** and **Claude Code plan**, not the gateway. Record exact model and effort, including each reported Astra/Sol/Sonnet variant if available and approved. If unavailable, mark that row BLOCKED. Never send synthetic test tools to a live plan.

1. In Settings check connection. Only if authorized and needed, use **Continue with ChatGPT** or **Sign in with Claude Code** via the official unmodified CLI. Distinguish saved sign-in, model listing, subscription status and actual inference. Cancel a disclosure before sending where applicable. Never import a session. No fallback.
2. In a fresh Chat-only chat send `Reply only with CHAT-65. Do not use tools.` (Claude: `CLAUDE-66`). Verify a completed answer. Send the F02 recall question before and after restart, then in a restarted fork, subject to the agreed call budget. Verify **Inspect input** before each send. Confirm each Claude turn anew. Stop if a route, model or cost differs. Do not retry automatically.
3. **Pass separately:** correct stored input; correct completed answer; no duplicate dispatch observed; correct route. A failed recall with correct Inspect input is an end-to-end failure with cause unknown, not proof of a storage fault. A preview with the correct word is not a pass. Record only sanitized HTTP/event categories or CLI classification. No unapproved body capture.

On macOS, record Keychain prompts separately for first migration, repeated **Check sign-in**, catalog, turns, renewal and relaunch. With an unlocked Keychain and unchanged build, repeated checks and turns within the same token lifetime should not request the password again. Record any first-use prompts for old chunks or a changed signing identity. Deny access in a separate fixture: no browser, provider request or fallback. Never grant persistent trust to a test harness.

### F05 · P0 · Privacy boundary and older profiles — Fixture

1. In Manual submit `PROJECT-70` with `private.txt` attached. Return `PRIVATE-72`. Leave an unsent project draft and another attachment. Switch to Chat only. Type `CHAT-76`, inspect and submit; return `SAFE-77`. Restart and follow up. Expect no `PROJECT-70`, `PROJECT-ONLY-71`, `PRIVATE-72`, attachment, project cwd or tools. Confirm `SAFE-77` remains. Switch back to see the original project draft. Merely toggling is not a submitted project turn.
2. Complete a project-enabled turn, return to Chat only. Verify the fresh-start warning, empty prior context and subsequent divider. Send `NEW-78`, restart, and verify only this new exchange continues.
3. In a separate throwaway profile made by a known older build without Chat-only markers, repeat with visible mixed-mode history. If unavailable mark BLOCKED. Verify the old transcript is readable, warning visible, zero unverified history sent, and newly completed turns survive the next restart. Never patch personal snapshot data.

## Cases — inference and execution

Unless labeled Local, use the Fixture. Each step after a model tool result requires the responder to finish the follow-up. Refuse unexpected writes even if the UI describes them as harmless.

| ID / priority | Exercise | Required observations |
|---|---|---|
| F06 · P0 | Submit separate Chat-only requests. Return `preview` and finish, `cut`, `double`, then `fail`. Separately return the plain answer `{"molt":"shell","command":"echo TEXT-80","timeout_s":5}`. | Only a single valid terminal response yields a completed answer. `FINAL-82` replaces the preview; truncated, duplicate and HTTP failures cannot enter assistant history or review. Plain JSON stays prose. No retry/second route. Check next input and export for `PARTIAL-81` absence. |
| F07 · P0 | In Manual return `call cat nested/color.txt` with automatic reads off, deny, then in a new turn with sharing on. Repeat in Plan with sharing off. Propose `call echo PLAN-79` in Plan and then Chat only. | Off: personal review. On/Plan: supported read returns `COBALT-42` with no shell review. Plan rejects other proposals. Chat only offers zero tools, rejects even fabricated calls and never returns a tool result. Native reads alone are not shell authority. |
| F08 · P0 | Manual, reads off. Return `call ` + WRITE. Inspect disk before review; approve once. On the next request check `function_call_output` ID against the previous `qa-N`; return `DONE-83`. Propose the same script again and **deny**. | Absent before approval; `approved.txt` contains exactly `WRITE-73` (8 ASCII bytes), no second execution, second review required. Answer and result are distinct. No live grant in a fork or after restart. |
| F09 · P0 | Propose WRITE with `denied.txt`. Try Escape, plain Deny, then in a new turn Deny and continue with reason `NO-84`. Return `Did not create ` followed by the filename in backticks. Try the suggested preview. | No file. Escape/plain denial ends without another POST; feedback denial produces one correlated not-run result and reason, not a fake success. Path labeled unchecked; preview explains absence without raw OS error. |
| F10 · P0 | Propose APPEND. Edit `19` to `23`, save for review. Check bytes before Run once. Approve the edited version; return `fail` on follow-up. Quit and reopen. | No mutation on edit/save. Separate review contains the replacement; actual output and edited command recorded. Only one `Plums: 23`, no `Plums: 19`; failed follow-up points to previous result. No automatic repeat on error/relaunch. |
| F11 · P0 | Leave a harmless ECHO review pending. Switch chats, attempt an unrelated action, return; quit during review and reopen. Repeat with a second window against the test profile. | No cross-chat approval; no restored runnable proposal, background resend or duplicated charge. Second window cannot overwrite the primary store. Record any non-saving warning. |
| F12 · P1 | While the responder is waiting, queue `QUEUE-85`. Try Undo queue; repeat with Stop, plain Deny and HTTP error. Then finish normally and choose Confirm queued; cancel disclosure, then confirm. Separately, during ECHO review use Steer `STEER-86`; during approved WAIT try Steer and Undo steer. | One queued text per chat; undo/abort returns text to draft. No queued POST until prior final and fresh required confirmation. A no-grant route may release automatically after a final. During review, Steer skips the script. During WAIT it follows output unless undone. No steering approval. |
| F13 · P0 | Enable Auto in a new committed project. Enter a synthetic boundary `LOCAL-87` and attach `private.txt` with the user's task. Propose ECHO. Hold the second POST; identify the tool-free reviewer by model, boundary and command marker. Return `allow` **only** for that exact benign card. Complete the agent follow-up. | No script before allowance; reviewer sees task, script and boundary, not `PROJECT-ONLY-71` or earlier tool output. Same gateway, no tools. Exactly one execution, visible rationale and real result. Repeat requires a new review. Never send `allow` to an unexpected request. |
| F14 · P0 | Fresh Auto trials: `block`; malformed verdict `maybe`; `fail` during review; stop before answering and then release late `allow` for ECHO. Propose literal `call echo sudo` as a harmless risky-looking string. In another chat block three consecutive ECHO proposals. | Block gives not-run feedback and Blocked activity. Missing/invalid/failed reviewer requires human review or stops, never executes. Late decision ignored. The risky-looking string goes to the reviewer like any other script, not directly to personal review. Three consecutive blocks downgrade to Manual. No stale grant after switch or restart. |
| F15 · P0 | Set Manual call limit to 1; propose ECHO. Repeat with a complete text answer instead. Set Auto to 2; propose ECHO then allow the correct review. With a small positive cost threshold test an unpriced model. Restore caps. | No command or further call at the limit, including after reviewer call 2. Final text remains visible. Unknown price with threshold stops rather than assuming free. Verify POST counts and cap notice; no implication of a hard billing ceiling. |
| F16 · P1 | Use two chats on separate fixture ports. Hold A's reply; send B, complete B first, then stop A. Repeat with background send from a new chat. Open Activity during transitions. | Correct origin for previews, reviews, unread markers, failures and counters. B survives A's cancellation. Background consent precedes navigation. No chat can authorize another's work. Verify an actual Running → Needs you/Failed/idle transition, not just tab existence. |
| F17 · P1 | Record Usage before one successful fixture answer and after. Reopen and fork. Compare totals and controller count with a failed turn. | One successful fixture request adds 10 input and 2 output tokens once. A fork starts with its own zero spend. Restart does not double count. Missing usage is not represented as a provider balance. Estimates and API-equivalent amounts are distinct from fees. |

## Cases — local state, files and Git

| ID / priority | Exercise | Required observations |
|---|---|---|
| F18 · P1 · Local | Browse/filter root and `nested`; preview `notes.txt`, `limit.txt`, `over.txt`, `invalid.txt`. In Manual attach and remove notes; inspect input each time. Try Chat only. | 65,536-byte valid text opens; 65,537 bytes and invalid UTF-8 rejected. Preview alone adds nothing. Attachment appears only after Add text to draft and vanishes on removal. No project attachment in Chat only. |
| F19 · P1 · Local | With an external editor alter lines 2 and 38 of `lines.txt`. In Changes stage one hunk, compare `git diff` and `git diff --cached`, unstage, then stage the whole file. Cancel commit once; review and commit only the fixture change. | Exactly the selected hunk enters the index; unstage preserves working bytes. Cancel leaves HEAD unchanged. History and `git log -1 --oneline` match. Try a stale patch after a conflicting external edit; it must not silently stage different bytes. |
| F20 · P1 · Local | In Branches enter `bad branch`, `-option`, `x..y`, `a//b`, `a.lock`, `HEAD`. Then enter `deep-test`, cancel review, retry and Apply once. Switch back to `main`. | Invalid forms give correction and no review; HEAD unchanged. Valid creation reviews `switch -c deep-test`; cancellation creates nothing. On success Branches stays open, branch indicator agrees with `git branch --show-current`; valid retry needs no restart. |
| F21 · P0 · Local | With a dirty tracked file and an untracked marker, create worktree `isolation-46` from the reviewed HEAD. Check `git worktree list --porcelain`, both HEADs and files. Add an untracked file in the sibling; request cleanup there. | New sibling branch `molt/isolation-46` contains committed state only. No edits cross folders. Dirty cleanup refused, original changes intact. A conversation fork instead shares its original folder. Never force cleanup. |
| F22 · P0 · Fixture | Enable checkpoints, approve APPEND and finish. Inspect Recovery. Save an external copy of the result, then append `Berries: 29` outside Molt. Try Restore. Revert **only** that external line to the exact saved bytes, review restore again and apply. Compare bytes and `git diff --cached` after each step. | Before/after diff correct. Stale restore refuses and preserves newer bytes. Matching restore returns baseline without altering index or other paths. New/untracked files are not promised recoverable. Checkpoints off on restart. |
| F23 · P1 · Local | In Terminal review `pwd` (PowerShell: `Get-Location`); cancel, then review again. Run `echo OUT-88; echo ERR-89 >&2; exit 7` (PowerShell: `Write-Output OUT-88; [Console]::Error.WriteLine('ERR-89'); exit 7`). Start WAIT, hide drawer, find in Activity, Stop. | No execution on Enter alone. Correct cwd, both markers, exit 7. A single combined terminal screen is acceptable. Fresh review per run, no new model POST or transcript output. Drawer closure does not stop work; Stop returns idle. No restored terminal job. |
| F24 · P1 · Local | Preview `0`, `65536`, `localhost:80`, then run a reviewed `python3 -m http.server 8765 --bind 127.0.0.1 --directory nested` (Windows: `py -3 …`) in Terminal on a free port. Enter `8765`, open in browser, stop server. | Invalid values do not open anything. Explicit valid action opens only `http://127.0.0.1:8765/`; listing contains `color.txt`. Confirm a fresh request fails after Stop. Not an embedded-browser test. |
| F25 · P1 · Local | Rename three idle chats, pin/unpin, range-select, batch rename, settle and Undo. Snooze one for 1 hour without opening it; observe expiration with the app open. Separately reopen one early from search. | Ordered distinct names, protected chats excluded where appropriate, no deletion. Scheduled return to Needs you and immediate wake are separate results; no clock manipulation. |
| F26 · P0 · Local | On the disposable profile only, export a synthetic chat with a draft. Independently parse JSON locally. Save manual backup, change title/draft and Recover. Open the recovered copy from Trash, compare with current chat, restart. Cancel Empty Trash and Delete backup. | Export matches selected chat, not an interrupted preview, key or grant. Recovery adds copies, does not overwrite current data or duplicate usage totals, restore jobs or modify project files. Canceled deletions preserve data. Permanent erase is **not** certified. |
| F27 · P1 · Fixture | In Manual attach a fixture and return `fail`. Type a newer draft, then use Edit in new chat. Repeat after switching to Chat only, and after a command whose follow-up fails. | New draft contains only the failed message, same model and folder, no attachments, prior context or automatic POST. Original draft intact. No project text offered in Chat only and no shortcut to repeat a command. |
| F28 · P1 · Local | In a synthetic chat with a command, attachment, reply and unsent draft, cancel Save messages, then confirm it. Inspect the new plaintext file locally. | No file on cancel. Text includes only sent messages and assistant replies, not the draft, attachment block, script or tool result. Check for quoted private data separately. JSON export still includes the draft. |
| F29 · P0 · Fixture | While WAIT runs, queue text and stage steering. Leave another draft in the other chat. Wait for the autosave, then interrupt the disposable app and reopen the profile. | Both held texts recover as unsent text in their own chat. No repeated WAIT, resumed worker, queued POST or restored approval. Check the previous result before retrying. |

## Closeout

Stop the fixture with Ctrl+C, close any other listeners, inspect Git status in both roots, and record outstanding worktrees, test profile and backups. Restore preferences; retain only synthetic evidence per policy. Do not delete user data. File separate defects for different layers. Keep release signing, real upstream cancellation, service billing and untested provider/model combinations open under [qualification](../qualification-08.md).

```text
Run / build hash / OS / fixture commit / profile:
Case + variant / UTC / exact route-model-effort / mode / parent or fork:
Preconditions / steps actually performed / expected / observed:
POST delta + matching markers or call IDs / independent disk or Git check:
PASS | FAIL | BLOCKED | NOT RUN / severity / redacted evidence / defect:
Cleanup / untested items / retest build and result:
```
