//! The only path from a model reply to a shell job is Session::approve.
mod context;
pub use crate::provider::Completion;
use crate::{
    files::Inspect,
    process::capture,
    provider::{self, Consent, Intent, Limit, Model, NativeCall, Provider},
};
pub use context::Transcript;
use context::{MAX_INPUT, Workspace};
use serde::{Deserialize, Serialize};
#[cfg(test)]
use serde_json::json;
use std::collections::BTreeMap;
use std::{path::PathBuf, process::Command, sync::atomic::AtomicBool, time::Duration};

#[cfg(unix)]
pub const SHELL: &str = "/bin/bash";
#[cfg(windows)]
pub const SHELL: &str = "Windows PowerShell";
const MAX_CALLS: usize = 32;

#[derive(Clone, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    molt: String,
    #[serde(skip)]
    native_call: Option<NativeCall>,
    pub command: String,
    pub timeout_s: u64,
    memory: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Debug)]
pub enum Policy {
    #[default]
    Ask,
    Plan,
    Inspect,
}
impl Policy {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ask => "Ask",
            Self::Plan => "Plan",
            Self::Inspect => "Auto inspect",
        }
    }
    pub fn description(self) -> &'static str {
        match self {
            Self::Ask => "Review every shell command.",
            Self::Plan => "Answer only. No project reads or commands.",
            Self::Inspect => {
                "Automatically share folder listings and requested source files with this provider. Ask before any shell execution. Resets on restart."
            }
        }
    }
}

fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{ad}'|'\u{61c}'|'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}'|'\u{fffd}')
}

fn proposal(text: &str) -> Result<Option<Proposal>, String> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return Ok(None);
    };
    if value.get("molt").is_none() {
        return Ok(None);
    }
    validate(serde_json::from_str(text).map_err(|_| "Invalid Molt proposal")?)
}
fn validate(p: Proposal) -> Result<Option<Proposal>, String> {
    if p.molt != "shell"
        || !(1..=600).contains(&p.timeout_s)
        || p.command.trim().is_empty()
        || p.command.len() > 8192
        || p.command
            .chars()
            .any(|c| !matches!(c, '\n' | '\t') && hidden(c))
    {
        return Err("Rejected invalid command, invisible controls or timeout.".into());
    }
    Ok(Some(p))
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
    // Only a real approval creates this marker. Disk and model edits are data,
    // never synthetic provider tool events, even when they use the command role.
    #[serde(skip)]
    pub(crate) shell_timeout: Option<u64>,
    #[serde(skip)]
    pub(crate) native_call: Option<NativeCall>,
    pub role: Role,
    pub text: String,
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Meter {
    pub calls: usize,
    pub tokens: u64,
    pub context: u64,
    pub list_usd: Option<f64>,
    pub elapsed_s: u64,
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Session {
    pub model: Model,
    pub policy: Policy,
    pub usage: BTreeMap<String, Meter>,
    pub limits: Vec<Limit>,
    cwd: PathBuf,
    pub history: Vec<Entry>,
    pub meter: Meter,
    #[serde(skip)]
    pending: Option<Proposal>,
    // Before schema 1 the only editable prefix was a single summary (memory).
    memory: Option<String>,
    from: usize,
    #[serde(default)]
    prefix: Transcript,
    #[serde(skip)]
    candidate: Option<(Transcript, usize)>,
    #[serde(skip)]
    steps: usize,
    #[serde(skip)]
    consent: Option<Consent>,
    #[serde(skip)]
    bound: Option<Provider>,
    #[serde(skip)]
    turn_model: Option<Model>,
}

impl Session {
    pub fn new(cwd: PathBuf) -> Self {
        Self {
            cwd,
            ..Self::default()
        }
    }
    pub fn restored(&mut self) -> Result<(), String> {
        if !self.cwd.is_absolute() || self.from > self.history.len() || !self.model.valid() {
            return Err("Invalid saved session".into());
        }
        self.bound = (!self.history.is_empty()).then_some(self.model.provider);
        if self.policy == Policy::Inspect {
            self.policy = Policy::Ask;
        }
        Ok(())
    }
    pub fn cwd(&self) -> &std::path::Path {
        &self.cwd
    }
    fn push(&mut self, role: Role, text: String) {
        self.history.push(Entry {
            role,
            text,
            shell_timeout: None,
            native_call: None,
        });
    }
    pub fn submit(&mut self, text: String, consent: Option<Consent>) -> Job {
        self.pending = None;
        self.candidate = None;
        self.consent = None;
        self.turn_model = None;
        if self.bound.is_some_and(|route| route != self.model.provider)
            || !self.model.valid()
            || !self.model.authorized(consent)
        {
            return Job {
                cwd: self.cwd.clone(),
                action: Action::Rejected,
            };
        }
        self.bound = Some(self.model.provider);
        self.turn_model = Some(self.model.clone());
        self.consent = consent;
        self.steps = 0;
        self.push(Role::User, text);
        self.ask()
    }
    /// The accepted working set. The full visible history remains append-only.
    pub fn context(&self) -> Transcript {
        let mut view = self.prefix.clone();
        if let Some(memory) = &self.memory {
            view.items.push(Entry {
                role: Role::Notice,
                text: memory.clone(),
                shell_timeout: None,
                native_call: None,
            });
        }
        view.items.extend_from_slice(&self.history[self.from..]);
        view
    }
    pub fn context_len(&self) -> usize {
        self.prefix.items.len()
            + usize::from(self.memory.is_some())
            + self.history.len().saturating_sub(self.from)
    }
    fn input(&self) -> Input {
        let (history, memory) = if let Some((prefix, from)) = &self.candidate {
            let mut items = prefix.items.clone();
            items.extend_from_slice(&self.history[*from..]);
            (items, None)
        } else {
            let mut items = self.prefix.items.clone();
            items.extend_from_slice(&self.history[self.from..]);
            (items, self.memory.clone())
        };
        Input {
            mode: self.policy.label(),
            cwd: self.cwd.to_string_lossy().into_owned(),
            shell: SHELL,
            memory,
            history,
            meter: self.meter.clone(),
            calls_left: MAX_CALLS - self.steps,
        }
    }
    fn ask(&mut self) -> Job {
        self.steps += 1;
        Job {
            cwd: self.cwd.clone(),
            action: if self.turn_model.as_ref() == Some(&self.model) {
                Action::Ask(self.input(), self.model.clone(), self.consent)
            } else {
                Action::Rejected
            },
        }
    }
    pub fn review(&self) -> Option<&Proposal> {
        self.pending.as_ref()
    }
    // The UI binds its decision to a single model response, not just a command string.
    pub fn approve(&mut self, call: usize) -> Option<Job> {
        if self.policy == Policy::Plan
            || call != self.meter.calls
            || self.turn_model.as_ref().is_some_and(|m| m != &self.model)
        {
            return None;
        }
        let p = self.pending.take()?;
        let view = self.context();
        self.remember(p.memory);
        self.history.push(Entry {
            role: Role::Command,
            text: p.command.clone(),
            shell_timeout: Some(p.timeout_s),
            native_call: p.native_call,
        });
        Some(Job {
            cwd: self.cwd.clone(),
            action: Action::Run(p.command, p.timeout_s, view),
        })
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
    pub fn end(&mut self, message: String) {
        self.consent = None;
        self.turn_model = None;
        if self.candidate.take().is_some() {
            self.push(
                Role::Notice,
                "Context edit not confirmed. Previous context retained.".into(),
            );
        }
        if let Some(p) = self.pending.take() {
            self.push(Role::Notice, format!("Not run: {}", p.command));
        }
        self.push(Role::Notice, message);
    }
    pub fn receive(&mut self, result: Result<Reply, String>) -> Option<Job> {
        match result {
            Ok(Reply::Model(c)) => {
                for limit in c.limits {
                    self.limits
                        .retain(|l| l.rate_limit_type != limit.rate_limit_type);
                    self.limits.push(limit);
                }
                let key = format!("{} / {}", self.model.provider.name(), self.model.id);
                for m in [&mut self.meter, self.usage.entry(key).or_default()] {
                    m.calls = m.calls.saturating_add(1);
                    m.context = c
                        .usage
                        .input_tokens
                        .saturating_add(c.usage.cache_creation_input_tokens)
                        .saturating_add(c.usage.cache_read_input_tokens);
                    m.tokens = m
                        .tokens
                        .saturating_add(m.context)
                        .saturating_add(c.usage.output_tokens);
                    if let Some(cost) = c.total_cost_usd {
                        *m.list_usd.get_or_insert(0.) += cost;
                    }
                }
                let next = match c.intent {
                    Intent::Bridge => proposal(&c.result),
                    Intent::Answer => Ok(None),
                    Intent::Shell { command, timeout_s } => validate(Proposal {
                        molt: "shell".into(),
                        native_call: c.native_call,
                        command,
                        timeout_s,
                        memory: None,
                    }),
                };
                if next.is_ok()
                    && let Some((prefix, from)) = self.candidate.take()
                {
                    self.prefix = prefix;
                    self.from = from;
                    self.memory = None;
                }
                match next {
                    Ok(Some(_)) if self.policy == Policy::Plan => {
                        self.end("Plan mode blocked a command. Nothing ran.".into())
                    }
                    Ok(Some(p)) => {
                        if self.cwd.to_str().is_some_and(|s| !s.chars().any(hidden)) {
                            if self.policy == Policy::Inspect
                                && let Some(request) = Inspect::parse(&p.command)
                            {
                                self.remember(p.memory);
                                self.history.push(Entry {
                                    role: Role::Command,
                                    text: format!("Native read: {}", p.command),
                                    shell_timeout: None,
                                    native_call: p.native_call,
                                });
                                return Some(Job {
                                    cwd: self.cwd.clone(),
                                    action: Action::Inspect(request),
                                });
                            }
                            self.pending = Some(p);
                        } else {
                            self.end("Cannot display the working directory exactly. Choose another project.".into());
                        }
                    }
                    Ok(None) => {
                        self.consent = None;
                        self.turn_model = None;
                        self.push(Role::Assistant, c.result)
                    }
                    Err(e) => self.end(e),
                }
            }
            Ok(Reply::Shell { output, edit }) => {
                // The file predates the newly approved command. Always retain that
                // command and its real result outside the rewritten prefix.
                let from = self.history.len().saturating_sub(1);
                self.push(Role::Output, output);
                match edit {
                    Ok(Some(prefix)) if self.steps < MAX_CALLS => {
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
            Err(e) => self.end(e),
        }
        None
    }
    fn after_output(&mut self) -> Option<Job> {
        if self.steps < MAX_CALLS {
            return Some(self.ask());
        }
        self.end("Step limit reached. Send a message to continue.".into());
        None
    }
}

/// One model request. The transcript is data, not a source of permissions.
#[derive(Clone, Serialize)]
pub struct Input {
    pub mode: &'static str,
    pub cwd: String,
    pub shell: &'static str,
    pub memory: Option<String>,
    pub history: Vec<Entry>,
    pub meter: Meter,
    pub calls_left: usize,
}
impl Input {
    pub(crate) fn encode(&self) -> Result<Vec<u8>, String> {
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if bytes.len() > MAX_INPUT {
            return Err("Context limit reached. Start a new conversation.".into());
        }
        Ok(bytes)
    }
}

/// Borrowed for exactly one inference. Never contains a job or a shell grant.
pub struct Request<'a> {
    pub model: &'a Model,
    pub input: &'a Input,
    pub(crate) encoded: Vec<u8>,
    pub cwd: &'a std::path::Path,
    pub(crate) consent: Option<Consent>,
}
pub struct Job {
    cwd: PathBuf,
    action: Action,
}
enum Action {
    Rejected,
    Ask(Input, Model, Option<Consent>),
    Inspect(Inspect),
    Run(String, u64, Transcript),
}
pub enum Reply {
    Model(Completion),
    Output(String),
    Shell {
        output: String,
        edit: Result<Option<Transcript>, String>,
    },
}

impl Job {
    pub fn running_shell(&self) -> bool {
        matches!(self.action, Action::Run(..))
    }
    pub fn run(self, stop: &AtomicBool) -> Result<Reply, String> {
        self.run_with(stop, provider::ask)
    }
    /// Replace only inference. The host still owns the loop, review and shell.
    pub fn run_with(
        self,
        stop: &AtomicBool,
        infer: impl FnOnce(Request<'_>, &AtomicBool) -> Result<Completion, String>,
    ) -> Result<Reply, String> {
        let cancelled = || stop.load(std::sync::atomic::Ordering::Relaxed);
        if cancelled() {
            return Err("Stopped".into());
        }
        let reply = match self.action {
            Action::Rejected => Err("Connection changed or unconfirmed. No request sent.".into()),
            Action::Inspect(request) => {
                let mut output = request.run(&self.cwd)?;
                if output.len() > 32768 {
                    output.truncate(output.floor_char_boundary(32768));
                    output.push_str("\n[output truncated]");
                }
                Ok(Reply::Output(output))
            }
            Action::Ask(input, model, consent) => {
                if !model.valid() || !model.authorized(consent) {
                    return Err("Invalid model or unconfirmed request.".into());
                }
                let bytes = input.encode()?;
                infer(
                    Request {
                        model: &model,
                        input: &input,
                        encoded: bytes,
                        cwd: &self.cwd,
                        consent,
                    },
                    stop,
                )
                .map(Reply::Model)
            }
            Action::Run(script, secs, view) => {
                let workspace = Workspace::create(&view)?;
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
                cmd.current_dir(self.cwd)
                    .env("MOLT_TRANSCRIPT", &workspace.path);
                let out = capture(cmd, None, 32768, Duration::from_secs(secs), stop)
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
                Ok(Reply::Shell {
                    output: format!("{}\n{}{}", out.status, out.stdout, err),
                    edit,
                })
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
    fn pending() -> Session {
        let mut s = Session::new(std::env::temp_dir());
        s.submit("earlier task".into(), None);
        s.receive(reply("earlier result"));
        s.submit("current task".into(), None);
        let model = json!({"molt":"shell","command":SCRIPT,"timeout_s":10,"memory":"summary"});
        assert!(s.receive(reply(&model.to_string())).is_none());
        assert_eq!(s.review().unwrap().command, SCRIPT);
        s
    }
    #[test]
    fn malformed_or_partial_content_never_runs() {
        for input in [
            "echo hi",
            "{",
            "{}",
            r#"{"command":"echo hello"}"#,
            r#"{"molt":"shell","command":" ","timeout_s":1}"#,
            r#"{"molt":"shell","command":"a\u202eb","timeout_s":1}"#,
            r#"{"molt":"shell","command":"date","timeout_s":601}"#,
            r#"{"molt":"shell","command":"date","timeout_s":1,"allow":true}"#,
        ] {
            assert!(!matches!(proposal(input), Ok(Some(_))));
        }
        for (error, stop) in [(true, "end_turn"), (false, "max_tokens")] {
            assert!(Completion::parse(&json!({"type":"result","subtype":"success","stop_reason":stop,"is_error":error,"result":"unfinished"}).to_string()).is_err());
        }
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
        assert!(matches!(&job.action,Action::Run(command,10,_) if command==SCRIPT));
        let result = job.run(&AtomicBool::new(false)).unwrap();
        let Action::Ask(bytes, _, _) = s.receive(Ok(result)).unwrap().action else {
            panic!()
        };
        let input: serde_json::Value = serde_json::to_value(bytes).unwrap();
        assert_eq!(input["memory"], "summary");
        assert_eq!(input["history"][0]["text"], "current task");
        assert!(
            input["history"][2]["text"]
                .as_str()
                .unwrap()
                .contains("molt-test")
        );
        assert_eq!(s.history[0].text, "earlier task");
        assert_eq!(s.meter.tokens, 90);
        assert!(
            s.receive(reply(
                &json!({"molt":"shell","command":SCRIPT,"timeout_s":10}).to_string()
            ))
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
    fn fable_consent_follows_only_one_turn_and_does_not_restore() {
        let mut session = Session::new(std::env::temp_dir());
        session.model = Model::default().with_id("fable");
        assert!(session.model.is_fable());
        let first = session.submit("review".into(), Some(Consent::Fable(provider::Tier::Pro)));
        assert!(matches!(
            first.action,
            Action::Ask(_, _, Some(Consent::Fable(provider::Tier::Pro)))
        ));
        let after = session.receive(Ok(Reply::Output("result".into()))).unwrap();
        assert!(matches!(
            after.action,
            Action::Ask(_, _, Some(Consent::Fable(provider::Tier::Pro)))
        ));
        let saved = serde_json::to_string(&session).unwrap();
        let restored: Session = serde_json::from_str(&saved).unwrap();
        assert_eq!(restored.consent, None);
        let next = session.submit("another".into(), None);
        assert!(matches!(next.action, Action::Rejected));
    }
    #[cfg(unix)]
    #[test]
    fn offline_cli_round_trip() {
        // The fixture is the child, not a mock of capture: test the real argv, stdin and exit status.
        let fixture = |mode: &str, input: Input| {
            let mut child = Command::new("/bin/bash");
            child.args([
                "--noprofile",
                "--norc",
                "-c",
                include_str!("../tests/claude-fixture.sh"),
                mode,
            ]);
            child.env_remove("BASH_ENV");
            let mut model = Model::default().with_id("claude-fable-5-2");
            model.ultracode = mode == "ultra";
            model.effort = if model.ultracode { "max" } else { "xhigh" }.into();
            provider::ask_claude(
                child,
                &model,
                &std::env::temp_dir(),
                input.encode().unwrap(),
                &AtomicBool::new(false),
            )
            .map(Reply::Model)
        };
        let mut session = Session::new(std::env::temp_dir());
        let Action::Ask(input, _, _) = session.submit("offline task".into(), None).action else {
            panic!()
        };
        for mode in ["failure", "invalid", "oversize", "malformed"] {
            assert!(fixture(mode, input.clone()).is_err(), "{mode}");
        }
        assert!(fixture("ultra", input.clone()).is_ok());
        let model = fixture("start", input).unwrap();
        assert!(session.receive(Ok(model)).is_none());
        assert_eq!(session.review().unwrap().command, "echo offline-output");
        let output = session.approve(1).unwrap().run(&AtomicBool::new(false));
        let Action::Ask(next, _, _) = session.receive(output).unwrap().action else {
            panic!()
        };
        assert!(session.receive(fixture("finish", next)).is_none());
        let last = session.history.last().unwrap();
        assert!(last.role == Role::Assistant);
        assert_eq!(last.text, "all done");
        assert_eq!(session.meter.calls, 2);
    }

    #[test]
    fn auto_inspection_never_becomes_a_shell() {
        for (mode, script) in [
            (Policy::Plan, "ls"),
            (Policy::Inspect, "pwd"),
            (Policy::Inspect, "pwd; echo surprise"),
        ] {
            let mut session = Session::new(std::env::temp_dir());
            session.policy = mode;
            session.submit("test".into(), None);
            let job = session.receive(reply(
                &json!({"molt":"shell","command":script,"timeout_s":1}).to_string(),
            ));
            if script == "pwd" {
                assert!(matches!(job.unwrap().action, Action::Inspect(_)))
            } else {
                assert!(job.is_none());
                assert_eq!(session.review().is_some(), mode == Policy::Inspect);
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
