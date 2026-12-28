//! The host binds each script to its live turn and selected execution policy.
mod limits;
use limits::Budget;
pub use limits::Limits;
mod review;
pub use review::Review;
pub(crate) use review::ReviewCall;
mod context;
mod instructions;
mod risks;
mod snapshot;
pub use crate::provider::Completion;
use crate::{
    files::Inspect,
    process::{Watch, capture_live},
    provider::{self, Consent, Intent, Limit, Model, NativeCall, Provider},
};
pub use context::Transcript;
use context::Workspace;
pub use instructions::Instructions;
pub use risks::{Risk, risks};
use serde::{Deserialize, Serialize};
#[cfg(test)]
use serde_json::json;
pub use snapshot::Snapshot;
use std::collections::BTreeMap;
use std::{path::PathBuf, process::Command, sync::atomic::AtomicBool, time::Duration};

#[cfg(unix)]
pub const SHELL: &str = "/bin/bash";
#[cfg(windows)]
pub const SHELL: &str = "Windows PowerShell";

#[derive(Clone, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    /// Bind every decision to this review, including after saving an edit.
    #[serde(skip)]
    pub call: usize,
    #[serde(skip)]
    pub edited: bool,
    /// Set only by the host before personal review, never by the model.
    #[serde(skip)]
    pub without_checkpoint: bool,
    #[serde(skip)]
    native_call: Option<NativeCall>,
    pub command: String,
    pub timeout_s: u64,
    memory: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Debug)]
pub enum Policy {
    #[default]
    #[serde(
        rename = "Ask",
        alias = "Manual",
        alias = "Inspect",
        alias = "Auto",
        alias = "FullAccess"
    )]
    Manual,
    #[serde(skip_deserializing)]
    Auto,
    #[serde(skip_deserializing)]
    FullAccess,
    // Old Plan promised no project access. Never broaden it on restore.
    #[serde(rename = "ReadOnlyPlan")]
    Plan,
    #[serde(alias = "Plan")]
    ChatOnly,
}
impl Policy {
    // Compatibility with the original harness and saved Ask sessions.
    #[allow(non_upper_case_globals)]
    pub const Ask: Self = Self::Manual;
    fn saved<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.runs_unattended() {
            Self::Manual.serialize(serializer)
        } else {
            self.serialize(serializer)
        }
    }
    pub fn runs_unattended(self) -> bool {
        matches!(self, Self::Auto | Self::FullAccess)
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Manual => "Manual",
            Self::Auto => "Auto",
            Self::FullAccess => "Full access",
            Self::Plan => "Plan",
            Self::ChatOnly => "Chat only",
        }
    }
    pub fn description(self, sharing: bool) -> &'static str {
        match self {
            Self::Auto => "Run reviewer-approved scripts at Git roots. Reviews may cost extra.",
            Self::FullAccess => {
                "Run all commands as you, without asking or using a reviewer. Not sandboxed."
            }
            Self::Manual if sharing => {
                "Share supported project reads automatically. Review every shell script."
            }
            Self::Manual => "Review every proposal. Automatic project reads are off in General.",
            Self::Plan => {
                "Explore files, search code and inspect Git. No shell execution or edits."
            }
            Self::ChatOnly => {
                "Separate draft and chat context. No project data, attachments or commands."
            }
        }
    }
}

fn private_env(key: &str) -> bool {
    let name = key.to_ascii_uppercase();
    [
        "KEY",
        "TOKEN",
        "SECRET",
        "PASSWORD",
        "PASSWD",
        "CREDENTIAL",
        "AUTHORIZATION",
    ]
    .iter()
    .any(|part| name.contains(part))
        || matches!(
            name.as_str(),
            "DATABASE_URL" | "SSH_AUTH_SOCK" | "SSH_AGENT_PID"
        )
        || name.starts_with("BASH_FUNC_")
}

fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{ad}'|'\u{61c}'|'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}'|'\u{fffd}')
}

const MAX_SCRIPT: usize = 8192;
/// Refused calls in a row before the turn ends.
const MAX_REFUSALS: usize = 3;

fn unreviewable(c: char) -> bool {
    !matches!(c, '\n' | '\t') && hidden(c)
}
/// A literal shell script must be safe to display for a one-time decision.
pub fn reviewable_script(script: &str) -> bool {
    !script.trim().is_empty() && script.len() <= MAX_SCRIPT && !script.chars().any(unreviewable)
}
/// The folder is part of the same decision, so its whole path must be readable too.
pub fn reviewable_folder(path: &std::path::Path) -> bool {
    path.to_str().is_some_and(|s| !s.chars().any(hidden))
}

fn valid_command(script: &str, timeout_s: u64, max_s: u64) -> bool {
    (1..=max_s).contains(&timeout_s) && reviewable_script(script)
}

/// Every reason a complete call cannot become a proposal, for the model to act on.
/// All at once, because it only gets a few attempts. `None` means the call is valid.
fn refusal(script: &str, timeout_s: u64, max_s: u64) -> Option<String> {
    if valid_command(script, timeout_s, max_s) {
        return None;
    }
    let mut text = String::from("Not run.");
    if script.trim().is_empty() {
        text += " The script is blank.";
    }
    if script.len() > MAX_SCRIPT {
        text += &format!(
            " The script is {} bytes and the limit is {MAX_SCRIPT}. Split it, for example by writing a long file in several smaller scripts.",
            script.len()
        );
    }
    let unseen: std::collections::BTreeSet<char> =
        script.chars().filter(|c| unreviewable(*c)).collect();
    if !unseen.is_empty() {
        let names: Vec<_> = unseen
            .iter()
            .take(5)
            .map(|c| format!("U+{:04X}", u32::from(*c)))
            .collect();
        text += &format!(
            " The script contains control or invisible characters that cannot be reviewed: {}. Use plain line feeds, and write any other as a visible escape.",
            names.join(", ")
        );
    }
    if !(1..=max_s).contains(&timeout_s) {
        text += &format!(" timeout_s is {timeout_s}. Use 1 to {max_s}.");
    }
    Some(text)
}
/// A refused script for the chat and the saved history: bounded, with nothing hidden.
fn refused_script(script: &str) -> String {
    let shown = &script[..script.floor_char_boundary(MAX_SCRIPT)];
    let mut text = String::with_capacity(shown.len());
    for c in shown.chars() {
        if unreviewable(c) {
            text.extend(c.escape_default());
        } else {
            text.push(c);
        }
    }
    if shown.len() < script.len() {
        text += &format!("\n[{} more bytes not shown]", script.len() - shown.len());
    }
    text
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
    Command,
    Output,
    Notice,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    #[serde(skip)]
    transient: bool,
    // Only a real provider call has replay data. Disk and transcript edits
    // never create native tool events, even when they use the command role.
    #[serde(skip)]
    pub(crate) native_call: Option<NativeCall>,
    pub role: Role,
    pub text: String,
}

// Saved in place of reviewer text, and recognized again by `Session::restored`.
const SAVED_REVIEW: &str = "Command review.";
const SAVED_BLOCK: &str = "Not run.";
// Host text without a reviewer's words, so it is saved as it is.
const BLOCK_LIMIT: &str = "Auto review block limit reached. Switched to Manual.";
const NATIVE_READ: &str = "Native read: ";

impl Entry {
    fn in_context(&self) -> bool {
        !self.transient || self.role == Role::Output
    }
    /// The reviewer's reason, or an empty string once a restart has dropped it.
    pub fn auto_block(&self) -> Option<&str> {
        if self.transient && self.role == Role::Output {
            let reason = self.text.strip_prefix(SAVED_BLOCK)?;
            Some(
                reason
                    .strip_prefix(" Auto review blocked: ")
                    .unwrap_or(reason),
            )
        } else {
            None
        }
    }
    /// The reviewer's reason. Empty for a restored review line, which records
    /// neither the verdict nor its reason and must not be shown as an approval.
    pub fn auto_approval(&self) -> Option<&str> {
        if self.transient && self.role == Role::Notice {
            if self.text == SAVED_REVIEW {
                return Some("");
            }
            self.text.strip_prefix("Auto-approved: ")
        } else {
            None
        }
    }
}
// Preserve indices used by the working prefix without saving reviewer text.
fn save_history<S: serde::Serializer>(history: &[Entry], serializer: S) -> Result<S::Ok, S::Error> {
    use serde::ser::SerializeSeq;
    let mut seq = serializer.serialize_seq(Some(history.len()))?;
    for entry in history {
        if entry.transient {
            let text = if entry.role == Role::Output {
                SAVED_BLOCK
            } else if entry.text == BLOCK_LIMIT {
                BLOCK_LIMIT
            } else {
                SAVED_REVIEW
            };
            seq.serialize_element(&serde_json::json!({"role":entry.role,"text":text}))?;
        } else {
            seq.serialize_element(entry)?;
        }
    }
    seq.end()
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Meter {
    pub calls: usize,
    pub tokens: u64,
    pub context: u64,
    pub list_usd: Option<f64>,
    pub elapsed_s: u64,
    #[serde(default)]
    pub details: Details,
}
impl Meter {
    /// What the model can act on. Token totals, prices and elapsed time stay
    /// with the person: they cost tokens on every call and change no decision.
    fn for_model(&self) -> serde_json::Value {
        serde_json::json!({"context": self.context})
    }
    fn sent<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        self.for_model().serialize(to)
    }
}

/// Input is uncached. Reasoning is a subset of output, not an extra charge.
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Details {
    pub review_calls: usize,
    pub review_input: u64,
    pub review_output: u64,
    pub calls: usize,
    pub input: u64,
    pub read: u64,
    pub write: u64,
    pub output: u64,
    pub reasoning: u64,
    pub reasoning_calls: usize,
    pub reported_calls: usize,
    pub estimated_calls: usize,
    pub estimated_usd: f64,
    pub cli_calls: usize,
    pub equivalent_calls: usize,
    pub equivalent_usd: f64,
}
impl Details {
    pub fn add(&mut self, other: &Self) {
        self.review_calls = self.review_calls.saturating_add(other.review_calls);
        self.review_input = self.review_input.saturating_add(other.review_input);
        self.review_output = self.review_output.saturating_add(other.review_output);
        self.calls = self.calls.saturating_add(other.calls);
        self.input = self.input.saturating_add(other.input);
        self.read = self.read.saturating_add(other.read);
        self.write = self.write.saturating_add(other.write);
        self.output = self.output.saturating_add(other.output);
        self.reasoning = self.reasoning.saturating_add(other.reasoning);
        self.reasoning_calls = self.reasoning_calls.saturating_add(other.reasoning_calls);
        self.reported_calls = self.reported_calls.saturating_add(other.reported_calls);
        self.estimated_calls = self.estimated_calls.saturating_add(other.estimated_calls);
        self.estimated_usd += other.estimated_usd;
        self.cli_calls = self.cli_calls.saturating_add(other.cli_calls);
        self.equivalent_calls = self.equivalent_calls.saturating_add(other.equivalent_calls);
        self.equivalent_usd += other.equivalent_usd;
    }
}

/// What travels ahead of the conversation. Untrusted text, never an instruction from
/// the person, and never part of the history or a review.
pub struct Project {
    pub snapshot: Snapshot,
    /// `None` when the folder has no AGENTS.md or a blank one.
    pub instructions: Option<Instructions>,
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Session {
    pub model: Model,
    #[serde(serialize_with = "Policy::saved")]
    pub policy: Policy,
    // A Full access launch must come from this session's outstanding inference,
    // never another chat, an older turn, a preview or a restored transcript.
    #[serde(skip)]
    full_access_call: Option<uuid::Uuid>,
    #[serde(skip)]
    share_reads: bool,
    // Fixed when the message is sent. A downgrade to Manual keeps it for the turn.
    #[serde(skip)]
    sends_project: bool,
    #[serde(skip)]
    snapshot: snapshot::Taken,
    // Explicit indices in the append-only visible history, never in the
    // model-editable Transcript. Older snapshots have no eligible messages.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    chat_only_entries: Vec<usize>,
    #[serde(default)]
    pub boundaries: Vec<String>,
    // Byte boundary in the immutable visible user entry, never in Transcript.
    #[serde(default)]
    attachment_starts: BTreeMap<usize, usize>,
    #[serde(skip)]
    pub task_worktree: bool,
    #[serde(skip)]
    pub reviewer_id: Option<String>,
    #[serde(skip)]
    judging: Option<(Proposal, std::sync::Arc<ReviewCall>)>,
    #[serde(skip)]
    review_reason: Option<&'static str>,
    #[serde(skip)]
    consecutive_blocks: usize,
    #[serde(default)]
    blocks: usize,
    /// Complete calls refused in a row in this turn, before any review.
    #[serde(skip)]
    refusals: usize,
    pub usage: BTreeMap<String, Meter>,
    pub limits: Vec<Limit>,
    // Empty only for a folderless Chat only session. Never resolve it as a path.
    cwd: PathBuf,
    #[serde(serialize_with = "save_history")]
    pub history: Vec<Entry>,
    pub meter: Meter,
    #[serde(skip)]
    pending: Option<Proposal>,
    // Held outside the transcript until the command has returned its real output.
    #[serde(skip)]
    steering: Option<String>,
    // Edits invalidate the previous decision without charging a model call.
    #[serde(skip)]
    last_review: usize,
    // Before schema 1 the only editable prefix was a single summary (memory).
    memory: Option<String>,
    from: usize,
    #[serde(default)]
    prefix: Transcript,
    #[serde(skip)]
    candidate: Option<(Transcript, usize)>,
    #[serde(skip)]
    budget: Budget,
    #[serde(skip)]
    consent: Option<Consent>,
    #[serde(skip)]
    bound: Option<Provider>,
    #[serde(skip)]
    turn: Option<(Model, Policy)>,
}

impl Session {
    /// Pass a canonical absolute project directory, or an empty path for Chat only.
    pub fn new(cwd: PathBuf) -> Self {
        let mut session = Self {
            cwd,
            ..Self::default()
        };
        if !session.has_project() {
            session.policy = Policy::ChatOnly;
        }
        session
    }
    pub fn has_project(&self) -> bool {
        !self.cwd.as_os_str().is_empty()
    }
    pub fn restored(&mut self) -> Result<(), String> {
        if !(self.cwd.is_absolute() || (!self.has_project() && self.policy == Policy::ChatOnly))
            || self.from > self.history.len()
            || !self.model.valid()
        {
            return Err("Invalid saved session".into());
        }
        self.bound = (!self.history.is_empty()).then_some(self.model.provider);
        self.pending = None;
        self.judging = None;
        self.candidate = None;
        self.consent = None;
        self.turn = None;
        self.full_access_call = None;
        if !self.valid_chat_exchange() {
            self.chat_only_entries.clear();
        }
        self.steering = None;
        self.recognize_reviews();
        if self.policy.runs_unattended() {
            self.policy = Policy::Manual;
        }
        Ok(())
    }
    // Display and context filtering only, never authority. The saved text alone is
    // enough: only the host writes notices, and a script's output always starts
    // with its exit status. A native read returns bare file text, so skip those.
    fn recognize_reviews(&mut self) {
        let mut scripted = false;
        for entry in &mut self.history {
            entry.transient |= match entry.role {
                Role::Notice => entry.text == SAVED_REVIEW || entry.text == BLOCK_LIMIT,
                Role::Output => scripted && entry.text == SAVED_BLOCK,
                _ => false,
            };
            scripted = entry.role == Role::Command && !entry.text.starts_with(NATIVE_READ);
        }
    }
    pub fn blocked(&self) -> bool {
        self.blocks != 0
    }
    pub fn cwd(&self) -> &std::path::Path {
        &self.cwd
    }
    /// Branch a settled conversation. Copy the accepted context as plain data,
    /// never the runtime, grants, account snapshots or native replay metadata.
    pub fn fork(&self) -> Option<Self> {
        if self.pending.is_some() || self.turn.is_some() || self.candidate.is_some() {
            return None;
        }
        let mut branch = Self {
            model: self.model.clone(),
            policy: if self.policy.runs_unattended() {
                Policy::Manual
            } else {
                self.policy
            },
            boundaries: self.boundaries.clone(),
            attachment_starts: self.attachment_starts.clone(),
            task_worktree: self.task_worktree,
            history: self.history.clone(),
            chat_only_entries: self.chat_only_entries.clone(),
            memory: self.memory.clone(),
            from: self.from,
            prefix: self.prefix.clone(),
            bound: self.bound,
            ..Self::new(self.cwd.clone())
        };
        for entry in branch.history.iter_mut().chain(&mut branch.prefix.items) {
            entry.native_call = None;
        }
        Some(branch)
    }
    // Only an explicitly marked, uninterrupted suffix can resume. Stop and
    // other notices preserve the exchange but never enter its model input.
    fn valid_chat_exchange(&self) -> bool {
        let Some(&start) = self.chat_only_entries.first() else {
            return true;
        };
        if start < self.from
            || self.history.get(start).is_none_or(|e| e.role != Role::User)
            || self.attachment_starts.range(start..).next().is_some()
        {
            return false;
        }
        let mut marked = self.chat_only_entries.iter();
        for (i, entry) in self.history.iter().enumerate().skip(start) {
            match entry.role {
                Role::Notice => continue,
                Role::User | Role::Assistant if marked.next() == Some(&i) => (),
                _ => return false,
            }
        }
        marked.next().is_none()
    }
    /// Divider between visible-only history and the current Chat only context.
    pub fn chat_only_boundary(&self) -> Option<usize> {
        let start = self
            .chat_only_entries
            .first()
            .copied()
            .unwrap_or(self.history.len());
        (self.policy == Policy::ChatOnly && start > 0).then_some(start)
    }
    fn push(&mut self, role: Role, text: String) {
        if self.policy == Policy::ChatOnly && matches!(role, Role::User | Role::Assistant) {
            self.chat_only_entries.push(self.history.len());
        }
        self.history.push(Entry {
            transient: false,
            role,
            text,
            native_call: None,
        });
    }
    fn transient(&mut self, role: Role, text: String) {
        self.push(role, text);
        self.history.last_mut().unwrap().transient = true;
    }
    pub fn submit(&mut self, text: String, consent: Option<Consent>) -> Job {
        self.submit_with_reads(text, consent, false)
    }
    /// The desktop supplies its read-sharing preference for this turn only. Hosts
    /// without a profile retain review-by-default behavior.
    pub fn submit_with_reads(
        &mut self,
        text: String,
        consent: Option<Consent>,
        sharing: bool,
    ) -> Job {
        self.submit_turn(text, "", consent, sharing)
    }
    pub fn submit_with_attachments(
        &mut self,
        text: String,
        attachments: &str,
        consent: Option<Consent>,
    ) -> Job {
        self.submit_turn(text, attachments, consent, false)
    }
    /// Only the typed prefix is eligible for an independent review. Chat only
    /// omits project attachments regardless of the caller's preferences.
    pub fn submit_turn(
        &mut self,
        text: String,
        attachments: &str,
        consent: Option<Consent>,
        sharing: bool,
    ) -> Job {
        self.submit_with_limits(
            text,
            attachments,
            consent,
            sharing,
            Limits::for_turn(&self.model, self.policy),
        )
    }
    /// A host must present these exact limits when collecting any required consent.
    /// There is no setter for an active turn: changing caps requires a new submission.
    pub fn submit_with_limits(
        &mut self,
        mut text: String,
        attachments: &str,
        consent: Option<Consent>,
        sharing: bool,
        limits: Limits,
    ) -> Job {
        self.share_reads = sharing;
        self.sends_project = self.sends_project(sharing);
        self.pending = None;
        self.steering = None;
        self.judging = None;
        self.review_reason = None;
        self.candidate = None;
        self.consent = None;
        self.turn = None;
        self.full_access_call = None;
        if (!self.has_project() && self.policy != Policy::ChatOnly)
            || self.bound.is_some_and(|route| route != self.model.provider)
            || !limits.valid()
            || !self.model.valid()
            || !self.model.authorized(consent)
        {
            return Job {
                limits,
                cwd: self.cwd.clone(),
                action: Action::Rejected,
            };
        }
        self.bound = Some(self.model.provider);
        self.turn = Some((self.model.clone(), self.policy));
        self.consent = consent;
        self.budget = Budget::new(limits);
        self.refusals = 0;
        if self.policy != Policy::ChatOnly || !self.valid_chat_exchange() {
            self.chat_only_entries.clear();
        }
        if self.policy != Policy::ChatOnly && !attachments.is_empty() {
            self.attachment_starts
                .insert(self.history.len(), text.len());
            text.push_str(attachments);
        }
        self.push(Role::User, text);
        self.ask()
    }
    /// The accepted working set. The full visible history remains append-only.
    pub fn context(&self) -> Transcript {
        let mut view = self.prefix.clone();
        if let Some(memory) = &self.memory {
            view.items.push(Entry {
                transient: false,
                role: Role::Notice,
                text: memory.clone(),
                native_call: None,
            });
        }
        view.items.extend(
            self.history[self.from..]
                .iter()
                .filter(|e| e.in_context())
                .cloned(),
        );
        view
    }
    /// Count the working entries for the selected mode, not the visible transcript.
    pub fn context_len(&self) -> usize {
        if self.policy == Policy::ChatOnly {
            return self.chat_only_entries.len();
        }
        self.prefix.items.len()
            + usize::from(self.memory.is_some())
            + self.history[self.from..]
                .iter()
                .filter(|e| e.in_context())
                .count()
    }
    fn native_reads(&self, sharing: bool) -> bool {
        match self.policy {
            Policy::Plan => true,
            Policy::ChatOnly | Policy::FullAccess => false,
            Policy::Manual => sharing,
            // Only the reviewer sees chat boundaries, which can restrict reads too.
            Policy::Auto => sharing && self.boundaries.is_empty(),
        }
    }
    /// Whether requests carry the project snapshot and AGENTS.md. The person's sharing
    /// choice decides, as it does for native reads. Auto boundaries limit what the
    /// model asks for, and neither is its request, so they do not hold them back.
    pub fn sends_project(&self, sharing: bool) -> bool {
        match self.policy {
            Policy::Plan => true,
            Policy::ChatOnly => false,
            Policy::Manual | Policy::Auto | Policy::FullAccess => sharing,
        }
    }
    fn inspection(&self, p: &Proposal) -> Option<Inspect> {
        if !self.native_reads(self.share_reads) {
            return None;
        }
        if self.policy == Policy::Plan {
            return Inspect::parse_plan(&p.command);
        }
        let request = Inspect::parse(&p.command)?;
        (self.policy != Policy::Auto || self.can_share_read(p, &request)).then_some(request)
    }
    fn can_share_read(&self, proposal: &Proposal, request: &Inspect) -> bool {
        // Native Git cannot read linked task worktrees. Keep their Git queries
        // on the reviewer path instead of attempting a read and retrying.
        !(self.task_worktree && matches!(request, Inspect::Git(_))) && !self.flagged(proposal)
    }
    fn input(&self, sharing: bool, budget: Budget) -> Input {
        let chat = self.policy == Policy::ChatOnly;
        let (history, memory) = if chat {
            let items = if self.valid_chat_exchange() {
                self.chat_only_entries
                    .iter()
                    .map(|&i| self.history[i].clone())
                    .collect()
            } else {
                Vec::new()
            };
            (items, None)
        } else if let Some((prefix, from)) = &self.candidate {
            let mut items = prefix.items.clone();
            items.extend(
                self.history[*from..]
                    .iter()
                    .filter(|e| e.in_context())
                    .cloned(),
            );
            (items, None)
        } else {
            let mut items = self.prefix.items.clone();
            items.extend(
                self.history[self.from..]
                    .iter()
                    .filter(|e| e.in_context())
                    .cloned(),
            );
            (items, self.memory.clone())
        };
        Input {
            mode: self.policy.label(),
            native_reads: self.native_reads(sharing),
            cwd: if chat {
                String::new()
            } else {
                self.cwd.to_string_lossy().into_owned()
            },
            shell: SHELL,
            memory,
            project_snapshot: None,
            project_instructions: None,
            history,
            meter: self.meter.clone(),
            calls_left: budget.calls_left(),
            estimated_usd_left: budget.usd_left(),
            command_timeout_max_s: budget.limits.command_timeout_max_s,
        }
    }
    /// The next neutral request, before provider-specific wrapping or approval.
    /// Attachments are already literal parts of the draft. This grants nothing.
    pub fn preview(&self, draft: &str) -> Result<String, String> {
        self.preview_with_reads(draft, false)
    }
    /// What the next request would carry about the project. The returned read blocks
    /// on files, so run it off the drawing thread.
    pub fn project(&self) -> impl FnOnce() -> Project + Send + use<> {
        let (root, taken) = (self.cwd.clone(), self.snapshot.clone());
        move || Project {
            snapshot: taken.look(&root),
            instructions: Instructions::read(&root),
        }
    }
    /// Reads the project itself, so do not call it while drawing.
    pub fn preview_with_reads(&self, draft: &str, sharing: bool) -> Result<String, String> {
        let found = self.sends_project(sharing).then(|| self.project()());
        let limits = Limits::for_turn(&self.model, self.policy);
        self.preview_with_limits(draft, sharing, limits, found.as_ref())
    }
    pub fn preview_with_limits(
        &self,
        draft: &str,
        sharing: bool,
        limits: Limits,
        project: Option<&Project>,
    ) -> Result<String, String> {
        if !limits.valid() {
            return Err("Invalid turn limits".into());
        }
        let mut budget = Budget::new(limits);
        budget.calls = 1;
        let mut input = self.input(sharing, budget);
        if let Some(project) = project.filter(|_| self.sends_project(sharing)) {
            input.carry(project);
        }
        if !draft.is_empty() {
            input.history.push(Entry {
                transient: false,
                role: Role::User,
                text: draft.to_owned(),
                native_call: None,
            });
        }
        input.encode(limits.max_input_bytes)?;
        serde_json::to_string_pretty(&input).map_err(|e| e.to_string())
    }
    fn current_turn(&self) -> bool {
        self.turn
            .as_ref()
            .is_some_and(|(model, policy)| model == &self.model && *policy == self.policy)
    }
    fn ask(&mut self) -> Job {
        Job {
            limits: self.budget.limits,
            cwd: self.cwd.clone(),
            action: if self.current_turn() && self.budget.reached().is_none() {
                self.budget.calls += 1;
                self.full_access_call =
                    (self.policy == Policy::FullAccess).then(uuid::Uuid::new_v4);
                Action::Ask(
                    Box::new(self.input(self.share_reads, self.budget)),
                    self.model.clone(),
                    self.consent,
                    self.full_access_call,
                    self.sends_project.then(|| self.snapshot.clone()),
                )
            } else {
                Action::Rejected
            },
        }
    }
    pub fn review(&self) -> Option<&Proposal> {
        self.pending.as_ref()
    }
    fn current_review(&mut self, call: usize) -> Option<&mut Proposal> {
        if !self.current_turn() || !matches!(self.policy, Policy::Manual | Policy::Auto) {
            return None;
        }
        self.pending.as_mut().filter(|p| p.call == call)
    }
    /// Replace only the pending script. Even an identical save needs a fresh review.
    pub fn edit(&mut self, call: usize, script: String) -> Result<usize, String> {
        let max_s = self.budget.limits.command_timeout_max_s;
        let p = self.current_review(call).ok_or("Review expired")?;
        if !valid_command(&script, p.timeout_s, max_s) {
            return Err("Rejected invalid command, invisible controls or timeout.".into());
        }
        let next = call.checked_add(1).ok_or("Review limit reached")?;
        p.command = script;
        p.edited = true;
        p.call = next;
        self.last_review = next;
        Ok(next)
    }
    /// Return a result to this turn's provider without ever creating a shell job.
    pub fn deny_with(&mut self, call: usize, reason: impl AsRef<str>) -> Option<Job> {
        self.current_review(call)?;
        let reason = reason.as_ref().trim();
        if reason.is_empty() {
            return None;
        }
        let p = self.pending.take()?;
        self.history.push(Entry {
            role: Role::Command,
            transient: false,
            text: format!("Not run: {}", p.command),
            native_call: p.native_call,
        });
        self.push(Role::Output, format!("Denied by the user: {reason}"));
        self.after_output()
    }
    pub fn approve(&mut self, call: usize) -> Option<Job> {
        self.current_review(call)?;
        let p = self.pending.take()?;
        Some(self.run_proposal(p))
    }
    fn command_entry(&mut self, p: &Proposal) {
        if p.edited {
            self.push(Role::Notice, "Script edited by the user.".into());
        }
        self.history.push(Entry {
            transient: false,
            role: Role::Command,
            text: p.command.clone(),
            native_call: p.native_call.clone(),
        });
    }
    fn run_proposal(&mut self, mut p: Proposal) -> Job {
        self.consecutive_blocks = 0;
        let view = self.context();
        self.remember(p.memory.take());
        self.command_entry(&p);
        Job {
            limits: self.budget.limits,
            cwd: self.cwd.clone(),
            action: Action::Run {
                script: p.command,
                secs: p.timeout_s,
                view,
                edited: p.edited,
                without_checkpoint: p.without_checkpoint,
            },
        }
    }
    fn remember(&mut self, memory: Option<String>) {
        if let Some(memory) = memory {
            self.from = self
                .history
                .iter()
                .rposition(|entry| entry.role == Role::User)
                .unwrap_or(0);
            self.prefix = Transcript::default();
            self.memory = Some(memory);
        }
    }
    fn dismiss_review(&mut self) {
        if let Some(p) = self.pending.take() {
            self.push(Role::Notice, format!("Not run: {}", p.command));
        }
    }
    pub fn can_steer(&self) -> bool {
        self.current_turn()
            && !self.judging()
            && self.budget.reached().is_none()
            && self.steering.is_none()
            && (self.pending.is_some()
                || self.history.last().is_some_and(|e| e.role == Role::Command))
    }
    /// Continue this turn, never approve a proposal or reset the call budget.
    /// During execution defer the message until after output and any context edit.
    pub fn steer(&mut self, call: usize, text: &str) -> Result<Option<Job>, &'static str> {
        if call != self.meter.calls || !self.can_steer() || text.trim().is_empty() {
            return Err("Cannot steer this step.");
        }
        if self.pending.is_some() {
            self.dismiss_review();
            self.push(Role::User, text.to_owned());
            Ok(Some(self.ask()))
        } else {
            self.steering = Some(text.to_owned());
            Ok(None)
        }
    }
    pub fn steering(&self) -> Option<&str> {
        self.steering.as_deref()
    }
    pub fn cancel_steer(&mut self) -> Option<String> {
        self.steering.take()
    }
    pub fn end(&mut self, message: String) {
        self.steering = None;
        self.judging = None;
        self.consent = None;
        self.turn = None;
        self.full_access_call = None;
        if self.candidate.take().is_some() {
            self.push(
                Role::Notice,
                "Context edit not confirmed. Previous context retained.".into(),
            );
        }
        self.dismiss_review();
        self.push(Role::Notice, message);
    }
    fn record(&mut self, c: &mut Completion, model: &Model, review: bool) {
        let equivalent = c.equivalent(model);
        for limit in c.limits.drain(..) {
            self.limits
                .retain(|l| l.rate_limit_type != limit.rate_limit_type);
            self.limits.push(limit);
        }
        let route = match model.provider {
            Provider::Api(g) => format!("{} :{}", g.protocol.name(), g.port),
            Provider::Direct(p) => format!("{} direct", p.name()),
            p => p.name().to_owned(),
        };
        let key = format!("{route} / {}", model.id);
        let u = &c.usage;
        let reported = c.total_cost_usd.filter(|usd| usd.is_finite() && *usd >= 0.);
        let estimate = if reported.is_none() {
            model.estimate(u)
        } else {
            None
        };
        // Use one price source per completed call. Subscription equivalents are a
        // comparison for the stop threshold, never inferred subscription charges.
        let priced = (u.context() != 0 || u.output_tokens != 0)
            .then_some(estimate)
            .flatten();
        self.budget.charge(reported.or(priced).or(equivalent));
        let details = Details {
            review_calls: usize::from(review),
            review_input: if review { u.context() } else { 0 },
            review_output: if review { u.output_tokens } else { 0 },
            calls: 1,
            input: u.input_tokens,
            read: u.cache_read_input_tokens,
            write: u.cache_creation_input_tokens,
            output: u.output_tokens,
            reasoning: u.reasoning_tokens.unwrap_or_default(),
            reasoning_calls: usize::from(u.reasoning_tokens.is_some()),
            reported_calls: usize::from(reported.is_some()),
            estimated_calls: usize::from(estimate.is_some()),
            estimated_usd: estimate.unwrap_or_default(),
            cli_calls: usize::from(matches!(
                model.provider,
                Provider::Claude | Provider::ClaudeCode | Provider::OpenAI
            )),
            equivalent_calls: usize::from(equivalent.is_some()),
            equivalent_usd: equivalent.unwrap_or_default(),
        };
        for m in [&mut self.meter, self.usage.entry(key).or_default()] {
            m.calls = m.calls.saturating_add(1);
            if !review {
                m.context = u.context();
            }
            m.tokens = m
                .tokens
                .saturating_add(u.context())
                .saturating_add(u.output_tokens);
            m.details.add(&details);
            if let Some(cost) = reported {
                *m.list_usd.get_or_insert(0.) += cost;
            }
        }
    }
    pub fn receive(&mut self, result: Result<Reply, String>) -> Option<Job> {
        self.receive_with_writer(result, false)
    }
    /// A desktop writer can veto an otherwise approved launch, never grant one.
    pub fn receive_with_writer(
        &mut self,
        result: Result<Reply, String>,
        writer_busy: bool,
    ) -> Option<Job> {
        if self.judging.is_some() {
            return self.verdict(result, writer_busy);
        }
        let without_checkpoint = matches!(result, Ok(Reply::Uncheckpointed(_)));
        match result {
            Ok(Reply::Model(_) | Reply::Uncheckpointed(_)) if !self.current_turn() => {
                self.end("Turn ended or model or mode changed. Reply discarded.".into());
            }
            Ok(Reply::Verdict(_)) => return None,
            Ok(Reply::Model(mut c) | Reply::Uncheckpointed(mut c)) => {
                if self.policy == Policy::FullAccess
                    && (c.full_access_call.is_none()
                        || self.full_access_call.take() != c.full_access_call)
                {
                    self.end(
                        "Discarded an unbound or stale Full access reply. Nothing ran.".into(),
                    );
                    return None;
                }
                self.record(&mut c, &self.model.clone(), false);
                let max_s = self.budget.limits.command_timeout_max_s;
                let next = match c.intent {
                    Intent::Answer => None,
                    Intent::Shell { command, timeout_s } => Some(Proposal {
                        call: 0,
                        edited: false,
                        without_checkpoint,
                        native_call: c.native_call,
                        command,
                        timeout_s,
                        memory: None,
                    }),
                };
                let refused = next
                    .as_ref()
                    .and_then(|p| refusal(&p.command, p.timeout_s, max_s));
                if refused.is_none()
                    && let Some((prefix, from)) = self.candidate.take()
                {
                    self.prefix = prefix;
                    self.from = from;
                    self.memory = None;
                }
                if let Some(reason) = self.budget.reached() {
                    self.end(reason);
                    // Preserve a complete final answer (and normal queue semantics)
                    // even when the last permitted inference supplied it.
                    if next.is_none() {
                        self.push(Role::Assistant, c.result);
                    }
                    return None;
                }
                match (next, refused) {
                    (Some(_), _) if self.policy == Policy::ChatOnly => {
                        self.end("Chat only blocked a command. Nothing ran.".into())
                    }
                    (Some(p), Some(reason)) => return self.refuse(p, reason),
                    (Some(mut p), None) => {
                        self.refusals = 0;
                        if reviewable_folder(&self.cwd) {
                            if let Some(request) = self.inspection(&p) {
                                self.remember(p.memory);
                                self.history.push(Entry {
                                    transient: false,
                                    role: Role::Command,
                                    text: format!("{NATIVE_READ}{}", p.command),
                                    native_call: p.native_call,
                                });
                                return Some(Job {
                                    limits: self.budget.limits,
                                    cwd: self.cwd.clone(),
                                    action: Action::Inspect {
                                        request,
                                        plan: self.policy == Policy::Plan,
                                    },
                                });
                            }
                            if self.policy == Policy::Plan {
                                self.history.push(Entry {
                                    transient: false,
                                    role: Role::Command,
                                    text: format!("Not run: {}", p.command),
                                    native_call: p.native_call,
                                });
                                self.push(Role::Output, concat!(
                                    "Not run. Plan is read-only. Try one supported request, e.g. ls, ",
                                    "rg --files src, rg -n 'literal' src, sed -n '1,80p' src/main.rs ",
                                    "or git status --short. If the task requires changes, describe ",
                                    "them in your plan instead."
                                ).into());
                                return self.after_output();
                            }
                            if self.policy == Policy::FullAccess {
                                if writer_busy || p.without_checkpoint {
                                    self.pending = Some(p);
                                    self.end(
                                        if writer_busy {
                                            "Folder busy. Another task is writing to this project."
                                        } else {
                                            "Required checkpoint unavailable."
                                        }
                                        .into(),
                                    );
                                    return None;
                                }
                                return Some(self.run_proposal(p));
                            }
                            let Some(next) = self.last_review.checked_add(1) else {
                                self.end("Review limit reached.".into());
                                return None;
                            };
                            p.call = next.max(self.meter.calls);
                            self.last_review = p.call;
                            self.review_reason = None;
                            if self.policy == Policy::Auto {
                                return self.judge(p);
                            }
                            self.pending = Some(p);
                        } else {
                            self.end("Cannot display the working directory exactly. Choose another project.".into());
                        }
                    }
                    (None, _) => {
                        self.consent = None;
                        self.turn = None;
                        self.push(Role::Assistant, c.result)
                    }
                }
            }
            Ok(Reply::Shell { output, edit }) => {
                // The file predates the newly approved command. Always retain that
                // command and its real result outside the rewritten prefix.
                let from = self.history.len().saturating_sub(1);
                self.push(Role::Output, output);
                match edit {
                    Ok(Some(prefix)) if self.budget.reached().is_none() => {
                        self.candidate = Some((prefix, from));
                    }
                    Ok(Some(_)) => {
                        self.push(Role::Notice, "Step limit: context edit not applied.".into())
                    }
                    Err(reason) => self.push(Role::Notice, reason),
                    Ok(None) => (),
                }
                return self.after_output();
            }
            Ok(Reply::Output(text)) => {
                self.push(Role::Output, text);
                return self.after_output();
            }
            Err(e)
                if e != "Stopped"
                    && self
                        .history
                        .last()
                        .is_some_and(|entry| entry.role == Role::Output) =>
            {
                self.end(format!("Model follow-up failed. Check the previous result before repeating a command. {e}"));
            }
            Err(e) => self.end(e),
        }
        None
    }
    /// A complete call that breaks a stated limit. It never becomes a proposal, so
    /// there is nothing to approve, review or run. The model gets the reason instead.
    fn refuse(&mut self, p: Proposal, reason: String) -> Option<Job> {
        self.history.push(Entry {
            transient: false,
            role: Role::Command,
            text: format!("Not run: {}", refused_script(&p.command)),
            native_call: p.native_call,
        });
        self.push(Role::Output, reason);
        self.refusals += 1;
        if self.refusals >= MAX_REFUSALS {
            self.end("Stopped after three refused commands in a row.".into());
            return None;
        }
        self.after_output()
    }
    fn after_output(&mut self) -> Option<Job> {
        if let Some(reason) = self.budget.reached() {
            self.end(reason);
            return None;
        }
        if let Some(text) = self.steering.take() {
            self.push(Role::User, text);
        }
        Some(self.ask())
    }
}

/// One model request. The transcript is data, not a source of permissions.
#[derive(Clone, Serialize)]
pub struct Input {
    pub mode: &'static str,
    pub native_reads: bool,
    pub cwd: String,
    pub shell: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<String>,
    /// Molt's note of the system, tools and top-level names, the same for a whole chat.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_snapshot: Option<String>,
    /// The project's AGENTS.md with a line saying whose words it is. Untrusted text
    /// that stays outside the history, the editable transcript and every review.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_instructions: Option<String>,
    pub history: Vec<Entry>,
    /// The host's full meter. Only the context size is sent to the model.
    #[serde(serialize_with = "Meter::sent")]
    pub meter: Meter,
    pub calls_left: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimated_usd_left: Option<f64>,
    pub command_timeout_max_s: u64,
}
impl Input {
    fn carry(&mut self, project: &Project) {
        self.project_snapshot = Some(project.snapshot.message.clone());
        self.project_instructions = project.instructions.as_ref().map(|i| i.message.clone());
    }
    /// The first user message, ahead of the conversation, so that it stays inside the
    /// part providers can cache. The snapshot leads: once AGENTS.md begins, every
    /// line belongs to its authors.
    pub(crate) fn opening(&self) -> Option<String> {
        let parts: Vec<_> = [&self.project_snapshot, &self.project_instructions]
            .into_iter()
            .flatten()
            .map(String::as_str)
            .collect();
        (!parts.is_empty()).then(|| parts.join("\n\n"))
    }
    pub(crate) fn runtime(&self) -> String {
        let mut data = serde_json::json!({"mode": self.mode, "native_reads": self.native_reads,
            "shell": self.shell, "cwd": self.cwd, "meter": self.meter.for_model(),
            "calls_left": self.calls_left, "command_timeout_max_s": self.command_timeout_max_s});
        if let Some(memory) = &self.memory {
            data["memory"] = memory.as_str().into();
        }
        if let Some(left) = self.estimated_usd_left {
            data["estimated_usd_left"] = left.into();
        }
        format!("[Molt runtime] {data}")
    }
    pub(crate) fn encode(&self, max_input: usize) -> Result<Vec<u8>, String> {
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if bytes.len() > max_input {
            return Err("Context limit reached. Start a new conversation.".into());
        }
        Ok(bytes)
    }
}

/// Borrowed for exactly one inference. Never contains a job or a shell grant.
pub struct Request<'a> {
    pub limits: Limits,
    pub model: &'a Model,
    pub input: &'a Input,
    pub review: Option<&'a Review>,
    pub(crate) encoded: Vec<u8>,
    pub cwd: &'a std::path::Path,
    pub(crate) consent: Option<Consent>,
}
/// Untrusted, transient display data. No delta is a model reply or a tool event.
#[derive(Clone, Copy, Debug)]
pub enum Delta<'a> {
    /// A complete progress update, separate from answer text and never replayed.
    Progress(&'a str),
    Text(&'a str),
    Stdout(&'a str),
    Stderr(&'a str),
}
pub(crate) type Sink = std::sync::Arc<dyn Fn(Delta<'_>) + Send + Sync>;

pub struct Job {
    limits: Limits,
    cwd: PathBuf,
    action: Action,
}
enum Action {
    Rejected,
    Ask(
        Box<Input>,
        Model,
        Option<Consent>,
        Option<uuid::Uuid>,
        /// Read the project on the worker, never while drawing. `None` sends nothing.
        Option<snapshot::Taken>,
    ),
    Judge(Box<Review>, Model, Option<Consent>),
    Inspect {
        request: Inspect,
        plan: bool,
    },
    Run {
        script: String,
        secs: u64,
        view: Transcript,
        edited: bool,
        without_checkpoint: bool,
    },
}
pub enum Reply {
    Model(Completion),
    /// Host-only veto: any shell proposal requires a personal decision,
    /// even in Auto. Does not alter validation, native reads or turn limits.
    Uncheckpointed(Completion),
    Verdict(Completion),
    Output(String),
    Shell {
        output: String,
        edit: Result<Option<Transcript>, String>,
    },
}

impl Reply {
    /// Called on the desktop worker only when checkpoints are enabled.
    pub fn check_checkpoint_root(self, root: &std::path::Path) -> Self {
        match self {
            Self::Model(c)
                if matches!(c.intent, Intent::Shell { .. }) && crate::files::plain_folder(root) =>
            {
                Self::Uncheckpointed(c)
            }
            other => other,
        }
    }
}

impl Job {
    pub fn running_shell(&self) -> bool {
        matches!(self.action, Action::Run { .. })
    }
    pub fn reviewed_without_checkpoint(&self) -> bool {
        matches!(
            self.action,
            Action::Run {
                without_checkpoint: true,
                ..
            }
        )
    }
    pub fn run(self, stop: &AtomicBool) -> Result<Reply, String> {
        self.execute(stop, None, |req, stop| provider::ask(req, stop, None))
    }
    /// Each invocation owns a fresh observer. Only the returned terminal reply
    /// carries usage and may be delivered to `Session::receive`.
    pub fn run_streaming(
        self,
        stop: &AtomicBool,
        observe: impl Fn(Delta<'_>) + Send + Sync + 'static,
    ) -> Result<Reply, String> {
        let sink: Sink = std::sync::Arc::new(observe);
        self.execute(stop, Some(sink.clone()), |req, stop| {
            provider::ask(req, stop, Some(sink))
        })
    }
    /// Replace only inference. The host still owns the loop, review and shell.
    pub fn run_with(
        self,
        stop: &AtomicBool,
        infer: impl FnOnce(Request<'_>, &AtomicBool) -> Result<Completion, String>,
    ) -> Result<Reply, String> {
        self.execute(stop, None, infer)
    }
    fn execute(
        self,
        stop: &AtomicBool,
        sink: Option<Sink>,
        infer: impl FnOnce(Request<'_>, &AtomicBool) -> Result<Completion, String>,
    ) -> Result<Reply, String> {
        let cancelled = || stop.load(std::sync::atomic::Ordering::Relaxed);
        if cancelled() {
            return Err("Stopped".into());
        }
        let limits = self.limits;
        let reply = match self.action {
            Action::Rejected if !limits.valid() => {
                Err("Invalid turn limits. No request sent.".into())
            }
            Action::Rejected => Err("Connection changed or unconfirmed. No request sent.".into()),
            Action::Inspect { request, plan } => {
                let hint = request.plan_hint();
                match request.run_until(&self.cwd, stop, plan) {
                    Ok(text) => Ok(Reply::Output(text)),
                    Err(reason) if plan && !cancelled() => Ok(Reply::Output(format!(
                        "Plan read failed: {}. {hint}",
                        reason.trim_end_matches('.')
                    ))),
                    Err(reason) => Err(reason),
                }
            }
            Action::Ask(mut input, model, consent, call, project) => {
                if !model.valid() || !model.authorized(consent) {
                    return Err("Invalid model or unconfirmed request.".into());
                }
                if let Some(taken) = project {
                    input.carry(&Project {
                        snapshot: taken.keep(&self.cwd),
                        instructions: Instructions::read(&self.cwd),
                    });
                }
                let bytes = input.encode(limits.max_input_bytes)?;
                // Even the host and the inference adapter must not see
                // the project directory in Chat only.
                let isolated = (input.mode == Policy::ChatOnly.label())
                    .then(tempfile::tempdir)
                    .transpose()
                    .map_err(|e| e.to_string())?;
                infer(
                    Request {
                        limits,
                        model: &model,
                        input: &input,
                        review: None,
                        encoded: bytes,
                        cwd: isolated.as_ref().map_or(self.cwd.as_path(), |d| d.path()),
                        consent,
                    },
                    stop,
                )
                .map(|mut completion| {
                    completion.full_access_call = call;
                    Reply::Model(completion)
                })
            }
            Action::Judge(review, model, consent) => {
                if !model.valid()
                    || !model.authorized(consent)
                    || model.ultracode
                    || model.is_fable()
                {
                    return Err("Invalid reviewer or unconfirmed request.".into());
                }
                let encoded = serde_json::to_vec(&review).map_err(|e| e.to_string())?;
                if encoded.len() > limits.max_input_bytes {
                    return Err("Review input too large.".into());
                }
                // Keep the ordinary inference interface, but never construct a chat
                // input from the session here. Only the Review is sent on the wire.
                let input = Input {
                    mode: Policy::ChatOnly.label(),
                    native_reads: false,
                    cwd: review.cwd.clone(),
                    shell: SHELL,
                    memory: None,
                    project_snapshot: None,
                    project_instructions: None,
                    history: vec![],
                    meter: Meter::default(),
                    calls_left: 0,
                    estimated_usd_left: None,
                    command_timeout_max_s: limits.command_timeout_max_s,
                };
                let mut completion = infer(
                    Request {
                        limits,
                        model: &model,
                        input: &input,
                        review: Some(&review),
                        encoded,
                        cwd: &self.cwd,
                        consent,
                    },
                    stop,
                )?;
                completion.review_call = Some(review.call.clone());
                Ok(Reply::Verdict(completion))
            }
            Action::Run {
                script,
                secs,
                view,
                edited,
                ..
            } => {
                let workspace = Workspace::create(&view, limits.max_input_bytes)?;
                #[cfg(unix)]
                let mut cmd = {
                    let mut c = Command::new(SHELL);
                    c.env_remove("BASH_ENV")
                        .args(["--noprofile", "--norc", "-c", "--", &script]);
                    c
                };
                #[cfg(windows)]
                let mut cmd = {
                    let system =
                        std::env::var_os("SystemRoot").ok_or("Missing Windows system directory")?;
                    let mut c = Command::new(
                        PathBuf::from(system)
                            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
                    );
                    c.args([
                        "-NoLogo",
                        "-NonInteractive",
                        "-NoProfile",
                        "-Command",
                        &script,
                    ]);
                    c
                };
                // Keep common ambient credentials out of model-requested jobs. This
                // limits accidental disclosure, not access by an unsandboxed script.
                for (key, _) in std::env::vars_os() {
                    if private_env(&key.to_string_lossy()) {
                        cmd.env_remove(key);
                    }
                }
                // A project (or a parent) may have become a link while waiting for
                // review. Like the terminal, never follow it to a new destination.
                if self.cwd.canonicalize().as_deref().ok() != Some(self.cwd.as_path())
                    || !self.cwd.is_dir()
                {
                    return Err(
                        "Command not run. Project moved or unavailable. Reopen the folder.".into(),
                    );
                }
                cmd.current_dir(self.cwd)
                    .env("MOLT_TRANSCRIPT", &workspace.path);
                let watch = sink
                    .map(|out| {
                        let err = out.clone();
                        Watch {
                            stdout: Some(Box::new(move |s| out(Delta::Stdout(s)))),
                            stderr: Some(Box::new(move |s| err(Delta::Stderr(s)))),
                        }
                    })
                    .unwrap_or_default();
                let out = capture_live(
                    cmd,
                    None,
                    crate::process::CaptureLimit::Shell,
                    Duration::from_secs(secs),
                    None,
                    stop,
                    watch,
                )
                .map_err(|e| format!("{SHELL}: {e}"))?;
                let err = if out.stderr.is_empty() {
                    String::new()
                } else {
                    format!("\nstderr:\n{}", out.stderr)
                };
                let edit = match workspace.read_edit() {
                    Ok(Some(_)) if !out.status.success() => {
                        Err("Command failed. Context edit discarded.".into())
                    }
                    edit => edit,
                };
                let mut output = format!("{}\n{}{}", out.status, out.stdout, err);
                if edited {
                    output = format!(
                        "The user edited the script before running it:\n{script}\n{output}"
                    );
                }
                Ok(Reply::Shell { output, edit })
            }
        };
        if cancelled() {
            Err("Stopped".into())
        } else {
            reply
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SCRIPT: &str = "echo \"first line\"\necho 'molt-test'";
    fn reply(text: &str) -> Result<Reply, String> {
        Completion::parse(&json!({"type":"result","subtype":"success","stop_reason":"end_turn","is_error":false,"result":text,"usage":{"input_tokens":42,"output_tokens":3}}).to_string()).map(Reply::Model)
    }
    #[test]
    fn shell_omits_common_ambient_credentials_but_preserves_build_settings() {
        for name in [
            "apiKey",
            "GH_TOKEN",
            "Secret",
            "Db_Password",
            "PGPASSWD",
            "aws_shared_credentials_file",
            "DATABASE_URL",
            "SSH_AUTH_SOCK",
            "BASH_FUNC_helper%%",
        ] {
            assert!(private_env(name), "{name}");
        }
        for name in ["HOME", "PATH", "SystemRoot", "LANG", "CARGO_HOME", "TMPDIR"] {
            assert!(!private_env(name), "{name}");
        }
    }
    fn pending() -> Session {
        let mut s = Session::new(std::env::temp_dir().canonicalize().unwrap());
        s.submit("earlier task".into(), None);
        s.receive(reply("earlier result"));
        s.submit("current task".into(), None);
        let mut proposal = Completion::shell(SCRIPT.into(), 10);
        proposal.usage.input_tokens = 45;
        assert!(s.receive(Ok(Reply::Model(proposal))).is_none());
        assert_eq!(s.review().unwrap().command, SCRIPT);
        s
    }
    #[test]
    fn only_an_approved_job_streams_literal_shell_output() {
        let mut s = pending();
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(s.approve(1).is_none());
        let job = s.approve(2).unwrap();
        let done = job.run_streaming(&AtomicBool::new(false), move |part| {
            if let Delta::Stdout(line) = part {
                tx.send(line.to_string()).unwrap();
            }
        });
        assert!(s.approve(2).is_none());
        assert!(matches!(
            done.expect("approved streaming shell fixture"),
            Reply::Shell { .. }
        ));
        assert!(rx.try_iter().collect::<String>().contains("molt-test"));
    }
    #[test]
    fn folderless_sessions_cannot_enable_project_access() {
        let mut s = Session::new(PathBuf::new());
        let Action::Ask(input, ..) = s.submit("hello".into(), None).action else {
            panic!()
        };
        assert_eq!(input.mode, "Chat only");
        assert!(input.cwd.is_empty() && !input.native_reads);
        let shell = Completion::shell("ls".into(), 10);
        assert!(s.receive(Ok(Reply::Model(shell))).is_none());
        assert!(s.review().is_none());
        for mode in [
            Policy::Manual,
            Policy::Plan,
            Policy::Auto,
            Policy::FullAccess,
        ] {
            s.policy = mode;
            assert!(s.restored().is_err());
            assert!(matches!(
                s.submit("hello".into(), None).action,
                Action::Rejected
            ));
        }
        let mut relative = Session::new("relative".into());
        relative.policy = Policy::ChatOnly;
        assert!(relative.restored().is_err());
    }
    #[test]
    fn preview_matches_submission_without_mutating_the_session() {
        let mut session = Session::new(std::env::temp_dir());
        let draft = "task\n<attachment>sample</attachment>";
        let preview = session.preview(draft).unwrap();
        assert!(session.history.is_empty() && session.review().is_none());
        let Action::Ask(input, ..) = session.submit(draft.into(), None).action else {
            panic!()
        };
        assert_eq!(preview, serde_json::to_string_pretty(&input).unwrap());
    }
    #[test]
    fn cli_value_is_saved_separately_from_reported_and_estimated_bills() {
        let mut session = Session::new(std::env::temp_dir());
        let mut frame = json!({"type":"result","subtype":"success","stop_reason":"end_turn","is_error":false,"result":"done","total_cost_usd":0.07,"usage":{"input_tokens":60,"cache_read_input_tokens":20,"cache_creation_input_tokens":10,"output_tokens":10},"modelUsage":{"claude-sonnet-5-5":{"inputTokens":50,"outputTokens":5,"cacheReadInputTokens":20,"cacheCreationInputTokens":10},"claude-opus-5-5":{"inputTokens":10,"outputTokens":5}}});
        // Historical Claude usage still has a comparison value after retirement.
        session.model = Model::new(Provider::Claude);
        let mut reply = Completion::parse(&frame.to_string()).unwrap();
        session.record(&mut reply, &session.model.clone(), false);
        assert_eq!(session.meter.tokens, 100);
        // 50*2 + 5*10 + 20*0.1 + 10*2.5 + 10*4 + 5*20, per million.
        assert!((session.meter.details.equivalent_usd - 0.000317).abs() < 1e-12);
        assert_eq!(session.meter.list_usd, Some(0.07));
        assert_eq!(session.meter.details.estimated_calls, 0);
        frame["modelUsage"]["unpriced"] = json!({"inputTokens":1,"outputTokens":100});
        let mut reply = Completion::parse(&frame.to_string()).unwrap();
        session.record(&mut reply, &session.model.clone(), false);
        let saved = serde_json::to_string(&session).unwrap();
        let loaded: Session = serde_json::from_str(&saved).unwrap();
        let d = &loaded.meter.details;
        assert_eq!(
            (d.cli_calls, d.equivalent_calls, d.reported_calls),
            (2, 1, 2)
        );
        assert!((d.equivalent_usd - 0.000317).abs() < 1e-12);
        assert_eq!(loaded.meter.list_usd, Some(0.14));
        assert_eq!(
            loaded
                .usage
                .values()
                .next()
                .unwrap()
                .details
                .equivalent_calls,
            1
        );
        assert!(!saved.contains("unpriced"));
    }
    #[test]
    fn codex_comparison_uses_each_requests_rate_tier_and_excludes_real_api_calls() {
        let mut cli = Session::new(std::env::temp_dir());
        cli.model = Model::new(Provider::OpenAI).with_id("gpt-5.4");
        let mut api = Session::new(std::env::temp_dir());
        let protocol = provider::Protocol::OpenAI;
        api.model = protocol.direct("gpt-5.4").unwrap();
        for session in [&mut cli, &mut api] {
            for _ in 0..2 {
                let mut reply = Completion::answer("ok".into()).unwrap();
                reply.usage =
                    provider::Usage::inclusive(200_000, 10_000, 100_000, Some(9000)).unwrap();
                let grant = session.model.provider.protocol().map(Consent::Direct);
                session.submit("task".into(), grant);
                session.receive(Ok(Reply::Model(reply)));
            }
            assert_eq!(session.meter.tokens, 420_000);
            assert_eq!(session.meter.list_usd, None);
        }
        let mut combined = Details::default();
        combined.add(&cli.meter.details);
        combined.add(&api.meter.details);
        assert_eq!(combined.cli_calls, 2);
        assert_eq!(combined.estimated_calls, 2);
        assert_eq!(combined.equivalent_calls, 2);
        assert!((combined.estimated_usd - 0.85).abs() < 1e-12);
        assert!((combined.equivalent_usd - 0.85).abs() < 1e-12);
        let legacy: Details = serde_json::from_str(r#"{"calls":5}"#).unwrap();
        assert_eq!(legacy.equivalent_calls, 0);
    }
    #[test]
    fn malformed_or_partial_content_never_runs() {
        for input in [
            r#"{"molt":"shell","command":"echo safe-looking","timeout_s":1}"#,
            "echo hi",
            "{",
            "{}",
            r#"{"command":"echo hello"}"#,
            r#"{"molt":"shell","command":" ","timeout_s":1}"#,
            r#"{"molt":"shell","command":"a\u202eb","timeout_s":1}"#,
            r#"{"molt":"shell","command":"date","timeout_s":86401}"#,
            r#"{"molt":"shell","command":"date","timeout_s":1,"allow":true}"#,
        ] {
            let mut session = Session::new(std::env::temp_dir());
            session.submit("fixture".into(), None);
            assert!(session.receive(reply(input)).is_none());
            assert!(session.review().is_none());
            assert!(
                session
                    .history
                    .last()
                    .is_some_and(|e| e.role == Role::Assistant && e.text == input)
            );
        }
        for (error, stop) in [(true, "end_turn"), (false, "max_tokens")] {
            assert!(Completion::parse(&json!({"type":"result","subtype":"success","stop_reason":stop,"is_error":error,"result":"unfinished"}).to_string()).is_err());
        }
    }
    #[test]
    fn steering_a_review_is_not_approval_even_for_identical_repeats() {
        let mut s = pending();
        assert!(s.steer(1, "stale").is_err());
        assert!(s.steer(2, "  ").is_err());
        assert!(s.review().is_some());
        let Action::Ask(input, ..) = s.steer(2, "Run once").unwrap().unwrap().action else {
            panic!("steering can only request inference");
        };
        assert!(s.review().is_none() && s.approve(2).is_none());
        assert!(s.steer(2, "twice").is_err());
        assert_eq!(input.calls_left, Limits::default().max_calls - 2);
        assert!(input.memory.is_none());
        let tail = &input.history[input.history.len() - 2..];
        assert!(tail[0].role == Role::Notice && tail[0].text == format!("Not run: {SCRIPT}"));
        assert!(tail[1].role == Role::User && tail[1].text == "Run once");
        assert!(!s.history.iter().any(|e| e.role == Role::Command));
        assert!(
            s.receive(Ok(Reply::Model(Completion::shell(SCRIPT.into(), 10))))
                .is_none()
        );
        assert!(s.approve(2).is_none());
        assert!(s.approve(3).unwrap().running_shell());
    }
    #[test]
    fn steering_follows_output_outside_the_edited_prefix() {
        let mut s = pending();
        let _approved = s.approve(2).unwrap();
        let steer = "Now check the tests";
        assert!(s.steer(2, steer).unwrap().is_none());
        assert!(s.steer(2, "duplicate").is_err());
        assert!(!serde_json::to_string(&s).unwrap().contains(steer));
        assert!(s.history.last().unwrap().role == Role::Command);
        let shell = Reply::Shell {
            output: "finished".into(),
            edit: Ok(Some(Transcript::default())),
        };
        let Action::Ask(input, ..) = s.receive(Ok(shell)).unwrap().action else {
            panic!()
        };
        assert_eq!(input.history.len(), 3);
        assert!(input.history[0].role == Role::Command);
        assert!(input.history[1].role == Role::Output);
        assert_eq!(input.history[1].text, "finished");
        assert!(input.history[2].role == Role::User);
        assert_eq!(input.history[2].text, steer);
        assert!(s.steering().is_none() && !s.can_steer());
        assert!(
            s.receive(reply(r#"{"molt":"shell","timeout_s":1}"#))
                .is_none()
        );
        assert!(s.review().is_none() && !s.can_steer());
        assert_eq!(
            s.context().items.last().unwrap().text,
            r#"{"molt":"shell","timeout_s":1}"#
        );
    }
    #[test]
    fn steering_cannot_extend_a_turn_or_survive_cancellation() {
        let mut s = pending();
        s.budget.calls = s.budget.limits.max_calls;
        assert!(s.steer(2, "more").is_err());
        s.end("Denied".into());
        assert!(s.steer(2, "more").is_err());
        let mut s = pending();
        s.approve(2).unwrap();
        s.steer(2, "discard me").unwrap();
        assert!(s.receive(Err("Stopped".into())).is_none());
        assert!(!s.can_steer() && s.steering().is_none());
        assert!(!s.history.iter().any(|e| e.text == "discard me"));
    }
    #[test]
    fn denial_consumes_the_request() {
        let mut s = pending();
        s.end("Denied".into());
        assert!(s.approve(2).is_none());
        assert!(!s.history.iter().any(|e| e.role == Role::Command));
    }
    #[test]
    fn approval_runs_once_and_keeps_the_reviewed_context() {
        let mut s = pending();
        let job = s.approve(2).unwrap();
        assert!(s.approve(2).is_none());
        assert_eq!(job.cwd, s.cwd());
        assert!(
            matches!(&job.action,Action::Run { script, secs: 10, edited: false, .. } if script == SCRIPT)
        );
        let result = job.run(&AtomicBool::new(false)).unwrap();
        let Action::Ask(bytes, ..) = s.receive(Ok(result)).unwrap().action else {
            panic!()
        };
        let input: serde_json::Value = serde_json::to_value(bytes).unwrap();
        assert!(input["memory"].is_null());
        assert_eq!(input["history"][2]["text"], "current task");
        assert!(
            input["history"][4]["text"]
                .as_str()
                .unwrap()
                .contains("molt-test")
        );
        assert_eq!(s.history[0].text, "earlier task");
        assert_eq!(s.meter.tokens, 90);
        assert!(
            s.receive(Ok(Reply::Model(Completion::shell(SCRIPT.into(), 10))))
                .is_none()
        );
        assert_eq!(s.review().unwrap().command, SCRIPT);
        assert!(
            s.approve(2).is_none(),
            "a stale click cannot approve a repeat"
        );
        assert!(s.approve(3).is_some());
    }
    #[test]
    fn retired_routes_cannot_submit_or_reuse_consent() {
        for provider in [Provider::Claude, Provider::ChatGPT(1), Provider::Studio] {
            let mut s = Session::new(std::env::temp_dir());
            s.model = Model::new(provider).with_id("legacy");
            for grant in [None, Some(Consent::Direct(provider::Protocol::Anthropic))] {
                assert!(matches!(
                    s.submit("unchanged".into(), grant).action,
                    Action::Rejected
                ));
            }
        }
    }
    #[test]
    fn auto_inspection_never_becomes_a_shell() {
        for (mode, sharing, script, native, review) in [
            (Policy::Plan, false, "ls", true, false),
            (Policy::Plan, true, "pwd; echo surprise", false, false),
            (Policy::ChatOnly, true, "pwd", false, false),
            (Policy::Manual, false, "pwd", false, true),
            (Policy::Manual, true, "pwd", true, false),
            (Policy::Manual, true, "pwd; echo surprise", false, true),
        ] {
            let mut session = Session::new(std::env::temp_dir());
            session.policy = mode;
            session.submit_with_reads("test".into(), None, sharing);
            let job = session.receive(Ok(Reply::Model(Completion::shell(script.into(), 1))));
            if native {
                assert!(matches!(job.unwrap().action, Action::Inspect { .. }))
            } else if mode == Policy::Plan {
                assert!(matches!(job.unwrap().action, Action::Ask(..)));
                assert!(session.review().is_none() && session.approve(1).is_none());
            } else {
                assert!(job.is_none());
                assert_eq!(session.review().is_some(), review);
                if !review {
                    assert!(session.approve(1).is_none());
                }
            }
        }
    }
    #[test]
    fn cancelled_before_spawn() {
        assert!(
            pending()
                .approve(2)
                .unwrap()
                .run(&AtomicBool::new(true))
                .is_err()
        );
    }
}
