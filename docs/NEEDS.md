# What developers need

Ten needs developers state in public about coding harnesses, and where Molt stands on each. Votes were read on 26 December 2026; Molt's status is from `main` at `09db913`, updated for the three features under [Build next](#build-next). What Molt is for is in [PRODUCT.md](PRODUCT.md); this page is evidence for choosing work, not a commitment. Plans stay in the [roadmap](../ROADMAP.md).

## The ten

**👍** adds the thumbs-up counts of the issues linked in the row, at most four per need.

| # | Need | Evidence | 👍 | Molt |
| ---: | --- | --- | ---: | --- |
| 1 | **Follow the project's own instructions**, from a shared file such as `AGENTS.md`, and reusable skills | [Claude Code 6235](https://github.com/anthropics/claude-code/issues/6235) (5,196; a later comment says it shipped), [31005](https://github.com/anthropics/claude-code/issues/31005) (552), [OpenCode 3235](https://github.com/anomalyco/opencode/issues/3235) (132) | 5,880 | **Partly met** |
| 2 | **Do hard tasks well, and keep doing so** | [Claude Code 42796](https://github.com/anthropics/claude-code/issues/42796) (2,072). Survey: better output is the top reason to switch tools (25.1%); 24.0% call AI bad or very poor at complex tasks | 2,072 | **Partly met** |
| 3 | **Make the result easy to check** | [Codex 2998](https://github.com/openai/codex/issues/2998) (247), [Claude Code 33932](https://github.com/anthropics/claude-code/issues/33932) (239). Survey: 48.0% trust output when they can easily verify it; 76.5% run it locally first | 486 | **Partly met** |
| 4 | **Run where I work**: Linux, Windows, a plain installer, a remote machine | [Codex 11023](https://github.com/openai/codex/issues/11023) (955), [10450](https://github.com/openai/codex/issues/10450) (696), [13993](https://github.com/openai/codex/issues/13993) (217), [OpenCode 631](https://github.com/anomalyco/opencode/issues/631) (125) | 1,993 | **Partly met** |
| 5 | **Stay fast, steady and light** | [Claude Code 826](https://github.com/anthropics/claude-code/issues/826) (690), [769](https://github.com/anthropics/claude-code/issues/769) (298), [Codex 28224](https://github.com/openai/codex/issues/28224) (457), [25719](https://github.com/openai/codex/issues/25719) (399) | 1,844 | **Partly met** |
| 6 | **Predictable cost and limits** | [Claude Code 16157](https://github.com/anthropics/claude-code/issues/16157) (698), [38335](https://github.com/anthropics/claude-code/issues/38335) (477), [Codex 28879](https://github.com/openai/codex/issues/28879) (363), [14593](https://github.com/openai/codex/issues/14593) (284). Survey: 6.4% switched for lower cost, 3.3% because a tool became too expensive, limited or unavailable | 1,822 | **Partly met** |
| 7 | **Extend it**: hooks, language servers, subagents, MCP | [Codex 2109](https://github.com/openai/codex/issues/2109) (525), [8745](https://github.com/openai/codex/issues/8745) (519), [2604](https://github.com/openai/codex/issues/2604) (317), [5](https://github.com/openai/codex/issues/5) (271) | 1,632 | **Missing**, by choice |
| 8 | **Stay in control**: plan first, do only what was asked, never treat silence as yes | [Codex 59060](https://github.com/openai/codex/issues/59060) (547), [2101](https://github.com/openai/codex/issues/2101) (407), [28969](https://github.com/openai/codex/issues/28969) (231), [Claude Code 73125](https://github.com/anthropics/claude-code/issues/73125) (387) | 1,572 | **Met** |
| 9 | **Keep private things private** | [Claude Code 107757](https://github.com/anthropics/claude-code/issues/107757) (821), [Codex 2847](https://github.com/openai/codex/issues/2847) (474). Survey: 13.0% avoid AI at work or school over privacy or security | 1,295 | **Partly met** |
| 10 | **Undo what the agent did**, files and conversation together | [Codex 9203](https://github.com/openai/codex/issues/9203) (517), [11626](https://github.com/openai/codex/issues/11626) (236) | 753 | **Partly met** |

Survey figures come from Stack Overflow's 2026 Developer Survey, [published AI data](https://github.com/StackExchange/Survey/blob/main/packages/archive/2026/json/ai.json). Each question had its own base: trust 14,304 answers, complex tasks 14,341, avoiding AI 13,857, checking 13,162, switching 13,144.

## Why Molt gets that status

1. **Project instructions: partly.** Molt sends [the `AGENTS.md` at the top of the project folder](../README.md#project-instructions) with every model call, unless the chat is Chat only or sharing is off. It does not look for one in a subfolder, for `CLAUDE.md` or for a skills folder, and it refuses an `AGENTS.md` that is a link. The model sees those only if it decides to read them or the person attaches them.
2. **Hard tasks: partly.** Molt never swaps the model silently, and the model can [edit its working context](../README.md#working-context-is-not-history). [A benchmark](../bench/README.md) is ready but has not had a live run, so there is no evidence yet that Molt does hard tasks well.
3. **Checking: partly.** **Changes** shows working and staged diffs by file and hunk, and each command keeps its script and output. A finished turn with a checkpoint also lists the files it changed or created, with a diff. Checkpoints are off by default in Manual, and there is no editor integration.
4. **Where I work: partly.** CI builds macOS, Windows and Linux packages, but [Windows and Linux qualification has not run](qualification-08.md) and nothing is released. There is no remote mode.
5. **Fast and steady: partly.** Reading older messages does not jump to new text, and an [idle Mac retest](performance.md#idle-retest--selected-theme-pinned) measured 108 MiB and 0.017% of a core. Matched active use, and idle use on Windows, are unmeasured.
6. **Cost: partly.** [Per-message budgets](../README.md#message-budgets) cap calls and estimated dollars, and usage is shown by model. The dollar cap is checked after each call, so one call can pass it. Whether Molt uses fewer tokens than other harnesses is not measured.
7. **Extending: missing.** One shell and no MCP or Skills is a [product choice](PRODUCT.md#outside-the-scope-today). The shell can still run any installed command-line tool. High demand is a reason to revisit the open question there, not to add a second tool in passing.
8. **Control: met.** Manual is the default and needs a decision for each exact script. Plan never runs one. A waiting review has no timer that approves it. Two limits remain: [approval is not a sandbox](SECURITY.md#risks-accepted-today), and in opt-in Auto one wrong verdict can do damage.
9. **Privacy: partly.** Native reads skip a [fixed list of sensitive names](../src/files.rs), and commands do not inherit common credential variables. A person can [mark more paths private](../README.md#keep-files-private), and scripts then cannot open those on macOS or on Linux systems that allow it. On Windows an approved script can still read anything they can, and every other file is open to scripts everywhere.
10. **Undo: partly.** [Recovery](../README.md#recover-a-file-or-isolate-a-task) restores one text file, or undoes a whole turn including the files it created, and refuses files changed since. It is off by default in Manual and does not check files that Git ignores. Nothing rewinds the conversation with the files.

## Build next

1. **Read the project's `AGENTS.md`.** Built: **Settings → Context** shows whether it is sent. It has the most votes by far, and it fits one shell because it is text, not a tool. *Done means:* a project chat includes the root file within a size limit, **Inspect input** shows it, and Chat only never sends it. It stays untrusted text: it cannot approve a command, and the Auto reviewer does not receive it.
2. **Undo a whole turn.** Built: open a finished turn's line. *Done means:* one reviewed action returns those files to their state before the turn, and it refuses any file edited since. Covering new files also closes a gap in need 3.
3. **Let people mark files as private.** Built: use the lock in **Files**, or list paths in `.moltignore`. *Done means:* a project file lists paths that native reads, search, Git reads and checkpoints all skip, with tests for each. Where the system can also keep scripts out, it does, and the interface says whether this computer does.

Need 2 outranks two of these but calls for a measurement before a feature: run the task benchmark first. Needs 4 to 6 mostly wait on qualification and measurement already in the [roadmap](../ROADMAP.md).

All three are built. Items 1 and 3 change what is sent to a provider, so read [SECURITY.md](SECURITY.md) before changing either.

## How this was made

- **Sources.** The most-upvoted issues of Claude Code, Codex and OpenCode, plus the survey. Gemini CLI, Cline and Freehand lists were read too, but no issue from them is counted. Every linked issue was opened, and its count is the 👍 on its first post that day. Counts will drift.
- **Order.** By 👍, with one judgement: need 3 has the fewest votes but moves up from last, because it matches the survey's most common answer about trust.
- **Left out.** Requests about one vendor's accounts, billing regions, model writing style or other products.
- **Limits.** Votes come from people who use GitHub and other tools, not from Molt users, and one person can vote on several linked issues. Older issues have had longer to collect votes. Closed issues count because the need was real even where that tool has since met it. Grouping issues into needs is a judgement.
- **Status.** Read from Molt's code and documentation. The app was not run for this page.
