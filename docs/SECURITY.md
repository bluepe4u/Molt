# Security model

What Molt protects, from whom, and which risks it accepts. Read this before changing approvals, Auto review, credentials, provider requests, native reads or storage. The detailed contracts are in [implementation.md](implementation.md); this page says what must stay true.

## Reporting a problem

Use **Report a vulnerability** in the repository's Security tab if it is offered. Otherwise open an issue that asks for a private contact and leaves out the details. Never include keys, prompts, private paths or command output.

## Who uses it

One developer, on their own computer, with their own provider account, in folders they trust. Molt is a desktop app, not a server: there are no Molt accounts, no shared tenants and no inbound network service. Do not add rate limits, user roles or web hardening for a threat that does not exist here.

## What would hurt most

1. A shell script runs that neither an approval, an Auto verdict nor Full access allowed. It has the person's full permissions.
2. A provider key or a ChatGPT renewal token leaks, or goes to the wrong host.
3. Money is spent on a route the person did not choose.
4. Conversations, command output or project text go somewhere the person did not choose.
5. Saved history is lost or silently rewritten.

## Who or what might cause it

| Source | Treat it as |
| --- | --- |
| Model output | Untrusted. It can propose; it can never authorize. |
| Repository files, attachments, command output | Untrusted text that may contain instructions aimed at the model. |
| The editable transcript | Untrusted. A script can rewrite it, so authority is never read from it. |
| A provider or gateway reply | Untrusted until the complete reply has been validated. |
| A local process on a loopback port | Unauthenticated. Molt cannot prove which program is listening. |
| A pull request, dependency or package | Reviewed before it is trusted. `Cargo.lock` stays tracked and CI actions stay pinned to a commit. |

## Rules that must not break

- **Approval.** In Manual, each run needs a new decision tied to the exact script and directory. In Auto, only a fresh, valid verdict bound to that call can replace it. The reviewer judges every script, including risky ones. Missing, malformed, failed or stale verdicts go to the person. In Full access, the person confirms once for one chat, and valid calls from its live turns then run without review. That grant ends on revocation, a model change or a restart, and never reaches a fork or new chat. Plan and Chat only never run a script. Nothing about an approval or grant is saved.
- **Readable review.** A personal review shows the exact script and folder. An invisible character, or one that no bundled font can draw, means the command can’t be approved. A blank character that isn’t an ordinary space, tab or line feed is marked where it stands and named above the text, never replaced. This covers the chat’s review and the person’s own terminal, not Auto or Full access, which have no personal review.
- **One shell.** One validated native `shell` call is the only way to a proposal. Text that looks like a command stays text.
- **Credentials.** Keys and renewable tokens live only in Molt's own OS credential entries. They never appear in logs, snapshots, prompts, arguments, URLs or the environment of a shell job. Only the matching official HTTPS origin receives them.
- **Routes.** No redirects, proxies, automatic retries or billing fallback. A started chat stays on its connection.
- **Native reads.** Bounded, inside the project, no links, sensitive names and the person’s private paths excluded. A private list that cannot be read stops them. They never become a way around the shell review.
- **Private paths and commands.** Where the system can enforce it, a command from the model starts with the person’s private paths closed to it and to everything it starts, and with the list itself read-only. Molt searches for those paths again before each command, so a command must not be able to change what the next search finds: it cannot move the folders that lead to them or cut a task worktree’s tie to its main checkout, and what was private stays so until the person changes the list. This holds in every mode. If the list cannot be used or the block cannot be set up for one command, that command does not run. Where the system cannot enforce it at all, commands run as before and the window says that they can open the file. The block only takes away access. It never approves a command or replaces a review.
- **Project instructions.** The root `AGENTS.md` is read under the same rules and sent with each request, unless the chat is Chat only or the person turned sharing off. It is untrusted text: it cannot approve a command, change a mode or reach the Auto reviewer.
- **Failure.** Every unclear state fails closed: nothing runs and nothing is sent. One case is clear rather than unclear: a complete, valid reply whose script or timeout breaks a stated limit. That script never becomes a proposal, so it cannot be approved, reviewed or run, but the model is told which limit it broke and may try again within the same turn budget. Three such refusals in a row end the turn.

## Risks accepted today

These are documented limits, not bugs. Do not "fix" them in passing; propose a change instead.

- Approval is not a sandbox. An approved script can reach anything the person can, and Stop cannot undo it.
- Full access is intended to run unattended. It skips the reviewer, so risky commands run too, with the person's full permissions and network access.
- `~/.molt` holds history, drafts, checkpoints and exports in plaintext. Checkpoints include untracked text files that Git does not ignore, under the same exclusions as tracked files.
- Command output and native reads can contain secrets, and they go to the chosen provider. Names are filtered, contents are not.
- On Windows, and on Linux where the system refuses unprivileged mounts, marking a file private only stops Molt from reading or copying it by itself. A script can still open it, whether the person, Auto or Full access let it run. Auto’s reviewer is not told which files are private.
- Where commands are kept out, the block covers the listed paths and nothing else. A script can still get the same text from Git’s history, an earlier copy or hard link, or a program outside the block that opens the file for it, such as Docker. On Linux a private file that is replaced while a command runs, as many editors do on saving, opens to that command. A script can also leave something that later runs outside the block, such as a Git hook or a build file the person runs in **Terminal**.
- Molt remembers only until it closes that a script deleted a private link or, on Linux, moved the whole project folder. After a restart it goes by the list and the disk as they are. A rule for a name in every folder does not reach folders outside the project that a link leads to.
- A program already running as the same user can read what Molt can read.
- In Auto the reviewer is the only check at a Git root. One wrong verdict can force-push, delete files or expose a key; no keyword screen or sandbox stands behind it. This is a deliberate choice, to ask the person less often.
- The warning labels in a personal review can miss a hazard.
- Development packages are not publisher-signed. Public distribution is blocked until [the packaging gate](qualification-08.md#public-packaging-gate-pass-5) passes.

## When a change touches this page

Test the refusals, not only the success: denial, cancellation, a malformed reply, a repeated script, a stale verdict and a second chat. State in the pull request which rule above the change comes near and which test covers it. `tests/harness.rs`, `tests/auto.rs`, `tests/full_access.rs`, `tests/gateway.rs`, `tests/reads.rs` and `tests/budgets.rs` hold the existing ones.
