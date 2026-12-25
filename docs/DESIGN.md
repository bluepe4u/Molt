# Design

How Molt should look and behave, and why. This page summarizes the [README](../README.md), [roadmap](../ROADMAP.md) and [implementation specification](implementation.md); where they differ, those win. What Molt is for is in [PRODUCT.md](PRODUCT.md).

## Principles

1. **One shell, one place to decide.** Every script the model proposes comes through one tool, so it can be shown in one kind of review: the exact script, shell, folder and timeout. The person's own terminal and Git actions have separate confirmations and never feed the model by themselves.
2. **Approval is deliberate.** Review text is literal, selectable and never rendered as Markdown. Enter in the composer never approves, Escape stops or denies, and in Manual a repeat needs a new decision. Full access skips review, so turning it on takes its own confirmation. Warning labels help reading; they are not a security boundary.
3. **Previews have no authority.** Streaming text can look like a command, but only a complete, validated reply can propose one.
4. **Show the real state.** "Found", "configured" and "verified" are different words for different facts. Show only controls that work. Unknown usage is unknown, not zero.
5. **Quiet by default.** Nothing repaints on a timer when idle. Motion is brief, can be skipped and respects reduced motion.
6. **Navigation has no side effects.** Opening a panel, picking a model or switching chats never sends a draft, grants permission or moves work to another chat.

## The window

| Area | Purpose |
| --- | --- |
| Sidebar | The inbox: **Needs you** first, then Working, Pinned and Projects. |
| Conversation | A centered reading lane, at most 760 pt wide. Commands and output stay literal. |
| Composer | Draft, model and effort, and the shield that sets the permission mode. |
| Drawer | Workbench for the person: files, changes, Git, terminal, preview and activity. |
| Settings | Models, usage, context, workspaces and appearance. |

The minimum window is 810 × 580. When space runs out the sidebar gives way first, so the conversation stays readable. Every surface must work at that size, in both themes and by keyboard.

## Look

- **Color:** near-black or warm off-white surfaces, quiet borders and one coral accent. Dark and light are a saved choice. Values live in [`src/art.rs`](../src/art.rs).
- **Type:** DM Sans, mostly 12 to 14 pt, for the interface; conversation text follows the person's size setting. Code and scripts are monospace.
- **Pip:** the crab that sheds its shell appears in the intro, the sidebar and the app icon. Pip never moves continuously while Molt is idle.
- **References:** Freehand's desktop guided the layout. Molt uses its own name, artwork and native widgets.

## Under the surface

The harness owns the loop and builds without the desktop. The desktop hosts it, keeps process and network work off the drawing thread, and sends each result to the chat that started it. Approvals and running jobs are never saved. The contracts are in [implementation.md](implementation.md) and the rules that must not break are in [SECURITY.md](SECURITY.md).

## Checking a design change

Look at it at 810 × 580 and a larger size, in both themes, with long text and reduced motion. The [verify skill](../.claude/skills/verify/SKILL.md) has the steps. Automated accessibility checks do not replace a screen reader or a real display.

## Open questions

- **Should the theme follow the system?** Today it does not. The specification records this as a fact, without a reason.
- **What accessibility standard is the target?** Contrast, focus and screen-reader checks are required, but no level such as WCAG AA is named.
- **Is Full access visible enough?** A highlighted shield is the only lasting sign described for a mode that runs flagged commands without asking.
- **Should image input be supported?** The roadmap calls the first harness text-only and claims no parity with Freehand's images. No later decision is recorded.
- **Will the interface be translated?** Japanese fallback fonts cover typed and displayed text. No source mentions a translated interface.
- **When should Molt stop following Freehand's layout?** The sources describe matching its references, not when to depart from them.
