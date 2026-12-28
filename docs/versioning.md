# Versioning and releases

Molt versions the **desktop and its harness together**. Windows, Linux and macOS builds of the same source share one version. [Cargo.toml](../Cargo.toml) `package.version` is authoritative; the About panel reads it at build time. The lockfile, changelog, tag and artifacts must agree at release time. Freehand versions, CLI versions and model IDs are independent.

## Planning hierarchy

| Level | What it decides | Example |
| --- | --- | --- |
| Product goal | Which user workflow must improve? | Review a coding task without surrendering control. |
| Milestone | Which version owns the outcome and exit test? | `0.3.0` — independent one-shell harness. |
| Feature | Which independently reviewable capability contributes? | Adopt model-edited context. |
| Issue | Which observable behavior is missing? | A rejected edit must preserve the last accepted context. |
| Commit | Which small change proves progress? | `test(harness): roll back edits on provider rejection` |

Use one GitHub milestone per targeted version when tracking work there. Assign an issue to one milestone and one area (`harness`, `providers`, `desktop`, `storage`, `workbench` or `release`). Include an acceptance test, dependencies and platforms. **P0** interrupts planned work, **P1** blocks the target release, **P2** can move out. Split large features by observable behavior, not by a quota of commits. Maintain the sequence in the [roadmap](../ROADMAP.md); record implemented changes in the [changelog](../CHANGELOG.md).

## Choosing a number

Use [Semantic Versioning](https://semver.org/) with an explicit pre-1.0 policy. Compare numeric components (`0.10.0` follows `0.9.0`). Choose the largest applicable change since the last release; do not bump for every PR, CI run or documentation edit.

| Change | Before 1.0 | From 1.0 onward |
| --- | --- | --- |
| Compatible bug fix, packaging correction or performance fix | Patch: `0.2.0 → 0.2.1` | Patch: `1.0.0 → 1.0.1` |
| New capability preserving documented behavior | Minor: `0.2.0 → 0.3.0` | Minor: `1.0.0 → 1.1.0` |
| Incompatible user contract | Minor with migration notes; never a patch | Major: `1.4.2 → 2.0.0` |
| First supported compatibility promise | `1.0.0` after the stability gates | Not applicable |

The compatibility promise covers documented launch arguments, provider selection and data-sharing behavior, approval semantics, supported platforms, and opening or migrating supported saved data and exports. Internal Rust types, pixel positions and third-party model availability are not public interfaces. An authorization bug fix can ship as a patch; removing a supported mode is a breaking change. No release may silently broaden a grant.

### Storage and protocol versions

Molt 0.3 through 0.8 write schema **1** as `{ "schema": 1, "data": ... }` in `~/.molt/sessions.json`. The independent schema number is not the app version. Existing 0.2 snapshots have no schema field. Molt validates them and makes an exact, private `~/.molt/sessions.pre-schema-1.json` backup before the first schema-1 save. Legacy summaries and drafts remain available. The next ordinary atomic save writes the envelope; the old application cannot read it as an empty legacy workspace. An identical backup is reusable after interruption. A conflicting backup, malformed data or unsupported schema opens a temporary, non-saving window with a warning; preserve both files and resolve the conflict before using the desktop.

**0.3 → 0.4:** the optional `prefs.gateways` list defaults to empty; old conversations retain their original connection. The list holds direct and gateway profiles. API profiles and chat models record connection type, protocol, optional gateway port, model and effort, never a credential or authorization grant. New meter breakdowns default to unavailable for older data. OS-stored keys are independent of the snapshot; remove them in Direct API before downgrading if no longer needed. Earlier 0.4 development builds cannot read direct profiles. Before upgrading, keep a copy of `sessions.json` if you might need 0.3 again. That build cannot read API chat models and may discard new preferences on save. To downgrade, quit Molt, archive the newer file and restore your 0.3 copy. Do not change the schema number by hand.

**0.4 → 0.5:** no schema change. Previews, per-job timings and summary displays are not saved. A confirmed manual backup writes a separate schema-1 `sessions.manual.json`; it never replaces the migration backup. Recovery imports copies of chats into Trash, preserving the original transcript, meter and draft but clearing per-model usage aggregates and rate windows. It does not change preferences or resume work. To recover when the app cannot open the primary snapshot, quit Molt, preserve the damaged file separately and copy a known-good manual backup to `sessions.json`. A single-chat export is not a workspace snapshot.

**0.5 → 0.6:** schema 1 remains readable. Optional chat fields `tree` (source checkout and task) and `retired` (history-only after cleanup) default to unassigned and false. Manual backup recovery strips task ownership. Checkpoint opt-in is never saved. Keep `sessions.json` and the separate plaintext `checkpoints-*.json` files safe; older builds do not understand task assignments or removed-worktree markers and may drop them on save. Before downgrading, quit Molt and archive these files. Git branches and worktrees are independent of Molt's snapshots. Reopening a chat does not create, reset or delete a checkout.

**0.6 → 0.7:** No migration. Schema 1 is unchanged. Terminal commands, scrollback, stdin, running jobs and review decisions are not saved. Stop local jobs before changing versions. Files written by commands are independent of session storage.

**0.7 → 0.8:** Schema 1 remains readable. Missing `prefs.share_reads` means off; only new profiles default on. Old Ask and Inspect become Manual; old Plan and `prefs.plan` retain the no-project-access boundary as Chat only. The new Plan is stored as `ReadOnlyPlan`. Chat only has a separate draft; switch to Manual or Plan for older drafts. Missing `prefs.follow_system` keeps the saved Dark or Light theme; only new profiles follow the system. Missing `prefs.settle_days` means three, so the first launch can move chats that were idle for three days out of the sidebar. They keep their history and stay in Search, and a note in the sidebar says so until it is closed. Pinned chats, drafts, the open chat and chats that need you stay. Change it in **Settings → General → Inbox**; `0` turns it off. Older applications may not understand the new mode names: back up the previous profile before upgrading, and restore that copy if downgrading. GUI shortcuts ask for a project; the existing per-user schema-1 profile, snapshots, recovery journals and worktrees remain in place. Follow the [installation guide](install.md) to verify, replace or remove a development package. Do not treat a CI artifact as a release.

**Chat only continuity (unreleased):** Schema 1 adds an optional `session.chat_only_entries` list indexing the current exchange in visible history. Older snapshots lack that origin information. They open with their visible history intact, but Chat only starts fresh with a warning. Older builds may drop the indices on save. Neither restart nor fork restores any authorization.

**Turn changes (unreleased):** Schema 1 adds an optional `turn_starts` list to each chat: the positions of the messages that started a turn. Checkpoint journals gain the chat ID and history positions, never message text. Older chats and journals still load, without turn lines for earlier work. Older builds ignore `turn_starts` and drop it on save. For undoing a whole turn, a journal point also lists the files its command created (`created`), files without a copy (`uncopied`), how many earlier commands it includes (`joined`) and the turn it undid (`undid`). Turns recorded before this have no list of new files, so they cannot be undone as a whole. Older builds read the edits and deletions, ignore the rest and drop it at the next checkpoint.

**Native subscriptions (unreleased):** Schema 1 stays readable. `OpenAI` keeps the existing ChatGPT model and transcript, but now requires independent ChatGPT plan authorization in Molt. No CLI sessions, credentials or approvals migrate. `Claude` (including Fable and Ultracode) is history only. The temporary subscription adapter has a separate `ClaudeCode` selector for new chats. Older builds cannot read that selector: back up `sessions.json` before upgrading and restore that copy to downgrade. No CLI identity, sign-in state or turn grant is stored. No automatic changes to keyed APIs, gateways or the default of an existing profile.

**macOS native ChatGPT plan storage (unreleased):** First access upgrades Molt’s existing chunked registration and grant in place. The `current` generic password becomes a versioned single-item record. Quit older copies first. Pre-upgrade development builds cannot use this record. To disconnect, sign out using the updated build, not an older build. No change to the chat snapshot, direct API credentials, or Windows and Linux chunk formats.

**Unreleased direct ChatGPT preview:** Schema-1 `ChatGPT` preview selectors and `prefs.chatgpt` entries stay readable but inactive. Replace preview defaults explicitly and start a new chat. No credentials are read, transferred or revoked. If you tried that preview, revoke its access through OpenAI and remove obsolete preview entries using your OS credential manager. Direct and gateway `OpenAI` API profiles are unchanged.

**Chat identity:** Schema 1 stores a local UUID in each chat’s `id`. Older chats without IDs receive them on load; duplicate or nil IDs are reassigned without merging histories. The next normal save persists the IDs. The `active` array position remains a schema-1 compatibility detail, converted to a chat ID on load. Forks and manual backup recovery create new identities.

**Downgrade to 0.2:** quit Molt. Save a separate copy of the new `sessions.json`, then copy `sessions.pre-schema-1.json` back to `sessions.json` before starting 0.2. The backup contains **only** pre-upgrade work. Before upgrading again after changes in 0.2, archive the original backup under another name. Protect both files as plaintext history. New installations that never loaded a 0.2 file have no downgrade backup.

Keep provider protocol fixtures tied to their adapter and record tested CLI/server versions in release notes. Never relax tool restrictions or silently change provider to preserve compatibility.

## Build, tag and release states

- **Development:** `main` may carry an untagged target version such as today's `0.8.0`. Identify test builds by version **and commit SHA**. A release-profile build is not a published release. Main-branch changes go under **Unreleased**.
- **Preview:** if sharing previews, use `0.8.0-alpha.1` for incomplete features, `0.8.0-beta.1` for feature-complete testing and `0.8.0-rc.1` for release candidates. Increment the suffix for each replacement. Skip unnecessary stages. A candidate accepts only release blockers; a fix requires another candidate.
- **Release:** `0.8.0` is the final package version; `v0.8.0` is its annotated Git tag. Prerelease tags also match their manifest, e.g. `v0.8.0-rc.1`. Use `molt-v0.8.0-<target-triple>.<extension>` for artifacts. Never move a published tag or replace a published binary in place.
- **Maintenance:** fix the latest supported line on `main`. If `main` already contains work for a later minor, branch from the released tag for the patch and carry the fix forward. Do not promise multiple supported minor lines before 1.0.

## Release checklist

1. Confirm the milestone's exit tests and [implementation gates](implementation.md). Resolve P0/P1 issues or explicitly defer optional scope. Note compatibility changes, user actions and known limitations.
2. Set the exact Cargo version, refresh only the package entry in `Cargo.lock` when possible, and review the diff. Move finished items from **Unreleased** to a dated version section at publication. Update README status and the roadmap.
3. Run `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked` and `cargo build --release --locked` on the three native CI targets. CI uses offline fixtures. Record manual UI, provider, upgrade and [performance](performance.md) evidence separately. A paid request requires account-holder consent.
4. **Before distribution**, complete the [public packaging gate](qualification-08.md#public-packaging-gate-pass-5) on the exact publisher-signed files of every system being published: signed-package smoke test, manual accessibility and upgrade evidence. Publish only the systems that passed, and name the others in the release notes. The native build and test runs must pass on all three systems either way. A development build or ad-hoc signature does not qualify.
5. Verify a clean tree and the exact commit, versions, licenses and artifact hashes. After release approval, create the annotated tag on that commit. Publish only verified artifacts and notes; mark previews as prereleases. Tagging and publishing are separate from committing work.
6. Smoke-test the distributed builds. If a release is defective, warn users, preserve the tag, document recovery and ship a new version. Never downgrade a changed snapshot without a compatible reader or backup.
