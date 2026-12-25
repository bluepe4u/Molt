//! Host-only review. Neither a transcript entry nor provider data can name a live call.
use super::*;
use std::sync::Arc;

#[derive(Debug)]
pub(crate) struct ReviewCall {
    number: usize,
    model: Model,
    boundaries: Vec<String>,
    task_worktree: bool,
}

#[derive(Serialize)]
pub struct Review {
    pub messages: Vec<String>,
    pub boundaries: Vec<String>,
    pub script: String,
    pub shell: &'static str,
    pub cwd: String,
    pub timeout_s: u64,
    pub task_worktree: bool,
    #[serde(skip)]
    pub(super) call: Arc<ReviewCall>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Verdict {
    verdict: String,
    reason: String,
}
impl Verdict {
    fn parse(c: &Completion) -> Option<Self> {
        // serde struct visitors also accept positional arrays. Only objects qualify.
        if !c.result.trim_start().starts_with('{') || !c.complete_text() {
            return None;
        }
        let v: Self = serde_json::from_str(&c.result).ok()?;
        (!v.reason.trim().is_empty() && v.reason.len() <= 240 && !v.reason.chars().any(hidden))
            .then_some(v)
    }
}

// Conservative escalation hints, not a parser, a sandbox or an allowlist. A miss
// still requires independent approval. Match arguments as well as command names.
fn risks(script: &str) -> Option<&'static str> {
    let lower = script.to_ascii_lowercase();
    let plain = lower.replace(['\'', '"', '\\', '`'], "");
    let commands = plain.replace("$env:molt_transcript", "molt_transcript");
    let words: Vec<_> = commands
        .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '_'))
        .collect();
    let has = |names: &str| {
        names
            .split_ascii_whitespace()
            .any(|name| words.contains(&name))
    };
    let contains = |patterns: &str| patterns.split_ascii_whitespace().any(|p| plain.contains(p));
    if has(
        "sudo su doas runas chmod chown chgrp icacls set-acl systemctl launchctl shutdown reboot kill pkill killall stop-process",
    ) {
        Some("Privilege, permissions or system change")
    } else if has(
        "rm rmdir unlink shred del erase rd remove-item ri clear-content truncate dd mkfs format diskpart -delete --delete drop",
    ) {
        Some("Deletion or destructive operation")
    } else if has("git")
        // These exact queries list branches, never create or delete one.
        // They still need a reviewer. Never exempt a prefix of a script.
        && !matches!(script, "git branch" | "git branch --show-current" | "git branch --list" | "git branch -a" | "git branch -vv")
        && has(
            "push clean reset restore checkout rebase branch worktree config commit merge revert stash tag remote switch pull fetch clone",
        )
    {
        Some("Repository, history or remote change")
    } else if contains(
        ".ssh .aws .gnupg .env .molt .netrc .npmrc .git/ credential password secret token api_key private_key id_rsa keychain",
    ) || contains(
        "passwd api-key apikey private-key privatekey service-account service_account serviceaccount .pem .key .p12 .pfx .keystore .jks .der id_ed25519 id_ecdsa id_dsa",
    ) || has("printenv env security cmdkey")
    {
        Some("Sensitive data or application settings")
    } else if contains(":// /dev/tcp /dev/udp")
        || has(
            "curl wget ssh scp sftp rsync ftp nc ncat netcat invoke-webrequest invoke-restmethod iwr irm publish install uninstall deploy kubectl terraform docker gh",
        )
    {
        Some("Network, package installation or external changes")
    } else if contains("../ ~/ $home $env:userprofile /etc/ /usr/ /var/ /users/ /home/ /tmp/ :/")
        || lower.contains("..\\")
        || lower.contains(":\\")
        || lower.contains("\\\\")
        || plain
            .split_ascii_whitespace()
            .any(|word| word.trim_start_matches(['>', '<', '=']).starts_with('/'))
    {
        Some("Possible access outside the working directory")
    } else if has(
        "eval exec invoke-expression iex encodedcommand -encodedcommand base64 powershell pwsh bash sh zsh cmd start-process",
    ) {
        Some("Indirect or encoded execution")
    } else {
        None
    }
}

// Older desktops embedded file previews directly in the user message. Never
// try to find a closing fence: the file itself can contain arbitrary fences.
fn person_text(text: &str) -> &str {
    let mut end = text.len();
    for marker in ["\nFile: ", "<attachment"] {
        if let Some(i) = text.find(marker) {
            end = end.min(i);
        }
    }
    &text[..end]
}

impl Session {
    fn typed_message<'a>(&self, i: usize, text: &'a str) -> &'a str {
        let typed = match self.attachment_starts.get(&i) {
            Some(&len) => text.get(..len).unwrap_or_default(),
            None => text,
        };
        person_text(typed)
    }
    /// Visible conversation only, independent of the editable working context.
    /// Omit separate attachments and legacy inline file previews. Replies may
    /// still quote files or other private data and should be reviewed by hand.
    pub fn messages(&self) -> impl Iterator<Item = (Role, &str)> {
        self.history
            .iter()
            .enumerate()
            .filter_map(|(i, e)| match e.role {
                Role::User => Some((e.role, self.typed_message(i, &e.text))),
                Role::Assistant => Some((e.role, e.text.as_str())),
                _ => None,
            })
    }
    /// Recover only a person's unanswered message. Never suggest retrying a
    /// command after a partial run, or carry project text into Chat only.
    pub fn unanswered_message(&self) -> Option<&str> {
        let [.., user, notice] = self.history.as_slice() else {
            return None;
        };
        if self.turn.is_some() || user.role != Role::User || notice.role != Role::Notice {
            return None;
        }
        let i = self.history.len() - 2;
        if self.chat_only_entries.last() == Some(&i) {
            return (self.policy == Policy::ChatOnly
                && self.valid_chat_exchange()
                && !user.text.trim().is_empty())
            .then_some(user.text.as_str());
        }
        if self.policy == Policy::ChatOnly {
            return None;
        }
        let text = self.typed_message(i, &user.text);
        (!text.trim().is_empty()).then_some(text)
    }
    pub fn judging(&self) -> bool {
        self.judging.is_some()
    }
    pub fn review_reason(&self) -> Option<&'static str> {
        self.pending.as_ref().and(self.review_reason)
    }
    // Invalid or interrupted reviews must never trigger another inference.
    fn fallback(&mut self, proposal: Proposal, reason: &'static str) -> Option<Job> {
        self.pending = Some(proposal);
        self.review_reason = Some(reason);
        None
    }
    pub(super) fn escalation(&self, proposal: &Proposal) -> Option<&'static str> {
        risks(&proposal.command).or_else(|| {
            super::risks(&proposal.command, self.cwd())
                .first()
                .map(|hint| hint.label)
        })
    }
    pub(super) fn judge(&mut self, proposal: Proposal) -> Option<Job> {
        if proposal.without_checkpoint {
            return self.fallback(proposal, "No checkpoint outside a Git root");
        }
        if let Some(reason) = self.escalation(&proposal) {
            return self.fallback(proposal, reason);
        }
        let Some(model) = self.model.provider.reviewer(self.reviewer_id.as_deref()) else {
            return self.fallback(proposal, "Reviewer model unavailable");
        };
        if self.bound != Some(model.provider) || !self.current_turn() {
            return self.fallback(proposal, "Review connection changed");
        }
        let call = Arc::new(ReviewCall {
            number: self.meter.calls,
            model: model.clone(),
            boundaries: self.boundaries.clone(),
            task_worktree: self.task_worktree,
        });
        let review = Review {
            messages: self
                .history
                .iter()
                .enumerate()
                .filter(|(_, e)| e.role == Role::User)
                .map(|(i, e)| self.typed_message(i, &e.text).to_owned())
                .collect(),
            boundaries: self.boundaries.clone(),
            script: proposal.command.clone(),
            shell: SHELL,
            cwd: self.cwd.to_str().expect("validated path").to_owned(),
            timeout_s: proposal.timeout_s,
            task_worktree: self.task_worktree,
            call: call.clone(),
        };
        // Reserve before dispatch, even if the review fails or is interrupted.
        self.budget.calls += 1;
        let mut limits = self.budget.limits;
        limits.max_input_bytes = limits
            .max_input_bytes
            .min(Limits::for_turn(&model, Policy::Auto).max_input_bytes);
        self.judging = Some((proposal, call));
        Some(Job {
            limits,
            cwd: self.cwd.clone(),
            action: Action::Judge(Box::new(review), model, self.consent),
        })
    }
    fn unpriced_review(&mut self, proposal: Proposal, reason: &'static str) -> Option<Job> {
        self.budget.charge(None);
        if let Some(message) = self.budget.reached() {
            self.end(message);
            return None;
        }
        self.fallback(proposal, reason)
    }
    pub(super) fn verdict(
        &mut self,
        result: Result<Reply, String>,
        writer_busy: bool,
    ) -> Option<Job> {
        let (p, call) = self.judging.take()?;
        let Ok(Reply::Verdict(mut c)) = result else {
            return self.unpriced_review(p, "Auto review interrupted or unavailable");
        };
        if !c
            .review_call
            .as_ref()
            .is_some_and(|id| Arc::ptr_eq(id, &call))
            || call.number != self.meter.calls
            || call.boundaries != self.boundaries
            || call.task_worktree != self.task_worktree
            || self.policy != Policy::Auto
            || !self.current_turn()
            || self.bound != Some(call.model.provider)
        {
            return self.unpriced_review(p, "Stale auto review");
        }
        self.record(&mut c, &call.model, true);
        if let Some(reason) = self.budget.reached() {
            self.end(reason);
            return None;
        }
        let Some(v) = Verdict::parse(&c) else {
            return self.fallback(p, "Invalid auto review response");
        };
        match v.verdict.as_str() {
            "allow" if writer_busy => self.fallback(p, "Folder busy during auto review"),
            "allow" => {
                self.transient(Role::Notice, format!("Auto-approved: {}", v.reason));
                Some(self.run_proposal(p))
            }
            "block" => {
                self.command_entry(&p);
                self.transient(
                    Role::Output,
                    format!("Not run. Auto review blocked: {}", v.reason),
                );
                self.consecutive_blocks = self.consecutive_blocks.saturating_add(1);
                self.blocks = self.blocks.saturating_add(1);
                if self.consecutive_blocks >= 3 || self.blocks >= 20 {
                    self.policy = Policy::Manual;
                    // Downgrade the live turn too, without enabling automatic reads.
                    self.turn = Some((self.model.clone(), Policy::Manual));
                    self.share_reads = false;
                    self.transient(
                        Role::Notice,
                        "Auto review block limit reached. Switched to Manual.".into(),
                    );
                }
                self.after_output()
            }
            _ => self.fallback(p, "Invalid auto review response"),
        }
    }
}
