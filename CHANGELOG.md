# Changelog

User-visible changes only. [Version policy](docs/versioning.md) · [Roadmap](ROADMAP.md)

## Unreleased

### 0.2.0 workbench milestone

- Run independent conversations with Claude Code, Ollama and LM Studio. Choose a model and reasoning effort where supported, or list local models on demand.
- Resume drafts and sessions, group by project, search archives, pin chats and track background activity. Local history is plaintext in `~/.molt/sessions.json`; approvals and running tasks do not resume.
- Choose Ask, Plan or session-only Auto inspect. Native inspection can share limited source text and listings; shell scripts still require a fresh decision.
- Browse files, attach text and inspect Git status, diffs and history. Confirm staging, commits and branch changes in the workbench.
- Use the compact dark interface, growing composer, light theme, reduced motion and Pip's redesigned opening animation.
- Review local token totals, cost estimates and provider-reported Claude limit snapshots separately.

### 0.1.0 prototype milestone

- Established the native Rust desktop, one-shell harness, Claude Code CLI integration, model-managed context, per-command review, cancellation and offline fixture tests.

Both milestones describe development history. Neither is a published release.
