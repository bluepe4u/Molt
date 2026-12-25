# Product

What Molt is for and how to decide what belongs in it. This page summarizes the [README](../README.md), [roadmap](../ROADMAP.md) and [implementation specification](implementation.md); where they differ, those win. How it looks and behaves is in [DESIGN.md](DESIGN.md).

## What it is

Molt is a minimal AI harness for frontier models: a native Rust desktop, and the same loop as a library that runs without a window. The model gets one shell tool, a short runtime description, a usage meter and control over its own working context. The person decides how closely to review what it runs.

The bet comes from [Microsoft Freehand](https://github.com/microsoft/FreeHand): frontier models may do better with fewer instructions. Freehand's published results support that for Freehand. They are not results for Molt.

## Principles

1. **One shell.** The model has a single tool, the shell. Built-in reads answer some of its shell requests without starting a process; they are not a second tool. The person's terminal, Git and recovery actions are not tools for the model.
2. **The model decides how, the person decides what runs.** There is no built-in plan or automatic summarizer. Manual review is the default. Auto and Full access are opt-in for each chat and reset on restart.
3. **Nothing is switched silently.** A started chat keeps its provider. Molt never swaps the model, connection or billing route, and never retries a paid request by itself.
4. **The person's record stays whole.** The model may edit its working context. The visible chat does not change.
5. **Cheap to leave open.** No bundled browser engine, resident service or background model polling.
6. **Honest claims.** Measurements stay separate from goals, offline tests from live evidence, and estimates from charges.

## Who it is for

A developer working in folders they trust, on their own computer, with their own provider account or a local model. The [security model](SECURITY.md#who-uses-it) relies on this. Molt is not a sandbox for untrusted work.

## The job

Open a repository, understand a proposed change, authorize it, inspect the result, and recover if it goes wrong. Around that: run several chats at once, isolate tasks in worktrees, and see cost and context.

## Outside the scope today

- MCP servers, Skills, and any second tool for the model.
- Remote Git operations, and an embedded browser.
- Signed public downloads, until the [packaging gate](qualification-08.md#public-packaging-gate-pass-5) passes.
- Subscription routes without provider permission. The Claude Code plan route is a temporary exception.

## Where it stands

0.8 is in development and nothing has been released. 0.9 is proposed as a compatibility beta. 1.0 depends on evidence for trust, daily workflow, efficiency and support, as set out in the [release decision](../ROADMAP.md#100--release-decision).

## Open questions

- **Is Full access a standing grant?** The roadmap plans no "standing shell grants", yet Full access runs a chat's commands without review until it is revoked or reset. `AGENTS.md` and `SECURITY.md` do not mention the mode. Which wording should change?
- **Are MCP and Skills out for good, or only for now?** The sources say they are unsupported, not why or for how long.
- **Is the headless harness a product or an example?** It is a tested library and a terminal example, but nothing promises a stable interface.
- **How far should Molt go for smaller local models?** The premise is about frontier models, and Freehand found that smaller ones sometimes need more guidance.
- **Does the minimal harness help in Molt itself?** No task-quality or cost benchmark for Molt is recorded. The 1.0 criteria cover size, resource use and elapsed time.
- **What replaces the Claude Code exception, and when?** It waits on a supported route from Anthropic. No fallback date is set.
- **How will we know people understand it?** The roadmap has comprehension targets for the website, not yet tested, and none for the desktop.
