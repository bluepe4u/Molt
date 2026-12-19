//! One inference per request. Only the harness can turn a proposal into a reviewed job.
mod api;
mod codex;
pub use api::{Gateway, KeyAction, Profile, Protocol, verify};
pub use codex::{CodexStatus, codex_connection};
mod fable;
mod ollama;
pub mod plans;
mod workflow;
use crate::{
    agent::{Delta, Limits, Sink},
    process::{Watch, capture, capture_live},
};
pub use fable::{Tier, check_tier};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::AtomicBool,
    time::Duration,
};

pub const RUNTIME: &str = include_str!("prompt.txt");
pub(crate) const REVIEW: &str = include_str!("review.txt");
pub(crate) const PROMPT: &str = concat!(
    include_str!("prompt.txt"),
    r#"
To request the shell, reply with ONLY this JSON object (no fences):
{"molt":"shell","command":"your script","timeout_s":60}
Any other text is a final answer."#
);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Provider {
    #[default]
    Claude,
    OpenAI,
    // History-only selector from the abandoned direct sign-in preview.
    ChatGPT(u64),
    Ollama,
    Api(Gateway),
    Direct(Protocol),
    // Retained only to deserialize old sessions. No transport or automatic fallback.
    Studio,
}
impl Provider {
    /// Never change the billing route (including gateway port), enable Workflow,
    /// or silently substitute another model after a failed review.
    pub fn reviewer(self, id: Option<&str>) -> Option<Model> {
        let default = match self {
            Self::Claude => "claude-haiku-5-5",
            Self::OpenAI => "gpt-6-luna",
            Self::Ollama => "qwen2.5-coder:7b",
            Self::Api(g) => g.protocol.default_reviewer(),
            Self::Direct(p) => p.default_reviewer(),
            Self::ChatGPT(_) | Self::Studio => return None,
        };
        let model = Model {
            provider: self,
            id: id.unwrap_or(default).into(),
            effort: "auto".into(),
            ultracode: false,
        };
        (model.valid() && !model.id.to_ascii_lowercase().contains("fable")).then_some(model)
    }
    pub fn protocol(self) -> Option<Protocol> {
        match self {
            Self::Direct(p) => Some(p),
            Self::Api(g) => Some(g.protocol),
            _ => None,
        }
    }
    pub const ACTIVE: [Self; 3] = [Self::Claude, Self::OpenAI, Self::Ollama];
    pub fn retired(self) -> bool {
        matches!(self, Self::ChatGPT(_) | Self::Studio)
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::OpenAI => "OpenAI",
            Self::ChatGPT(_) => "ChatGPT preview (retired)",
            Self::Ollama => "Ollama",
            Self::Studio => "LM Studio",
            Self::Api(g) => g.protocol.name(),
            Self::Direct(p) => p.name(),
        }
    }
    pub fn heading(self) -> &'static str {
        match self {
            Self::Claude => "Anthropic",
            _ => self.name(),
        }
    }
    fn models(self) -> &'static [Pin] {
        match self {
            Self::Claude => CLAUDE,
            Self::OpenAI | Self::ChatGPT(_) => OPENAI,
            Self::Ollama | Self::Studio | Self::Api(_) | Self::Direct(_) => &[],
        }
    }
    pub fn catalog(self) -> impl Iterator<Item = &'static str> {
        let local: &[&str] = match self {
            Self::Ollama => &["qwen3-coder:30b", "qwen2.5-coder:7b", "gemma3:4b"],
            Self::Studio => &["local-model"],
            _ => &[],
        };
        self.models()
            .iter()
            .map(|m| m.0)
            .chain(local.iter().copied())
    }
    pub fn older(self, id: &str) -> bool {
        self.models()
            .iter()
            .any(|m| m.0 == id && m.3 == Generation::Earlier)
    }
    pub fn instructions(self) -> &'static str {
        match self {
            Self::Claude => {
                "Use the official Claude Code CLI. Run claude auth login and claude auth status in your terminal. Usage is billed by your CLI account."
            }
            Self::ChatGPT(_) => {
                "Preview history only. Start a new chat with a supported connection."
            }
            Self::OpenAI => {
                "Open Settings → Models → Codex / ChatGPT to sign in with the official Codex CLI."
            }
            Self::Ollama => {
                "Start Ollama on 127.0.0.1:11434. Use List models to find installed tags. No models are downloaded by Molt."
            }
            Self::Direct(_) => {
                "Configure an OS-stored provider key in Settings → Models → Direct API."
            }
            Self::Api(_) => "Connect a trusted loopback API gateway in Settings → Models.",
            Self::Studio => "Legacy conversation. Start a new chat with a supported connection.",
        }
    }
}
// Version pins, not a claim about the signed-in account. Source: Freehand’s
// model-metadata.json, efforts.anthropic, intersected with Claude Code --effort.
const FULL: &[&str] = &["low", "medium", "high", "xhigh", "max"];
const STANDARD: &[&str] = &["low", "medium", "high", "max"];
#[derive(PartialEq)]
enum Generation {
    Current,
    Earlier,
}
use Generation::{Current, Earlier};
type Pin = (
    &'static str,
    &'static str,
    &'static [&'static str],
    Generation,
);
const CLAUDE: &[Pin] = &[
    ("claude-sonnet-5-5", "Claude Sonnet 5.5", FULL, Current),
    ("claude-opus-5-5", "Claude Opus 5.5", FULL, Current),
    ("claude-fable-5-2", "Claude Fable 5.2", FULL, Current),
    ("claude-haiku-5-5", "Claude Haiku 5.5", FULL, Current),
    ("claude-fable-5-1", "Claude Fable 5.1", FULL, Earlier),
    ("claude-fable-5", "Claude Fable 5", FULL, Earlier),
    ("claude-opus-5", "Claude Opus 5", FULL, Earlier),
    ("claude-sonnet-5", "Claude Sonnet 5", FULL, Earlier),
    ("claude-opus-4-8", "Claude Opus 4.8", FULL, Earlier),
    ("claude-opus-4-7", "Claude Opus 4.7", FULL, Earlier),
    ("claude-opus-4-6", "Claude Opus 4.6", STANDARD, Earlier),
    ("claude-sonnet-4-6", "Claude Sonnet 4.6", STANDARD, Earlier),
    (
        "claude-opus-4-5",
        "Claude Opus 4.5",
        &["low", "medium", "high"],
        Earlier,
    ),
    ("claude-haiku-4-5", "Claude Haiku 4.5", &[], Earlier),
];
// Codex CLI catalog, not evidence of plan access.
const OPENAI: &[Pin] = &[
    ("gpt-6.2-sol", "GPT-6.2 Sol", FULL, Current),
    ("gpt-6.3-astra", "GPT-6.3 Astra", FULL, Current),
    ("gpt-6.1-terra", "GPT-6.1 Terra", FULL, Current),
    ("gpt-6-luna", "GPT-6 Luna", FULL, Current),
    ("gpt-6.2-astra", "GPT-6.2 Astra", FULL, Earlier),
    ("gpt-6.1-sol", "GPT-6.1 Sol", FULL, Earlier),
    ("gpt-6-astra", "GPT-6 Astra", FULL, Earlier),
];

pub fn effort_name(effort: &str) -> &'static str {
    match effort {
        "none" => "Off",
        "minimal" => "Minimal",
        "low" => "Low",
        "medium" => "Medium",
        "high" => "High",
        "xhigh" => "Extra high",
        "max" => "Max",
        _ => "Auto",
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Model {
    pub provider: Provider,
    pub id: String,
    pub effort: String,
    #[serde(default)]
    pub ultracode: bool,
}
impl Default for Model {
    fn default() -> Self {
        Self::new(Provider::Claude)
    }
}
impl Model {
    pub fn new(provider: Provider) -> Self {
        Self {
            provider,
            ultracode: false,
            id: provider.catalog().next().unwrap_or_default().into(),
            effort: if !provider.models().is_empty() && !matches!(provider, Provider::ChatGPT(_)) {
                "high"
            } else {
                "auto"
            }
            .into(),
        }
    }
    fn valid_id(id: &str) -> bool {
        !id.is_empty()
            && id.len() <= 150
            && !id.starts_with('-')
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_.-:/@".contains(c))
    }
    pub fn valid(&self) -> bool {
        if matches!(self.provider, Provider::ChatGPT(_)) {
            return api::valid_id(&self.id)
                && !self.ultracode
                && (self.effort == "auto" || self.efforts().contains(&self.effort.as_str()));
        }
        if self.provider.protocol().is_some() {
            return api::valid_id(&self.id)
                && !matches!(self.provider,Provider::Api(g) if g.port==0)
                && !self.ultracode
                && (self.effort == "auto" || self.efforts().contains(&self.effort.as_str()));
        }
        Self::valid_id(&self.id)
            && matches!(
                self.effort.as_str(),
                "auto" | "low" | "medium" | "high" | "xhigh" | "max"
            )
            && (!self.ultracode || self.supports_ultracode())
    }
    pub fn is_fable(&self) -> bool {
        self.provider == Provider::Claude && self.id.to_ascii_lowercase().contains("fable")
    }
    pub fn supports_ultracode(&self) -> bool {
        self.provider == Provider::Claude && self.efforts().contains(&"xhigh")
    }
    pub fn label(&self) -> &str {
        match (self.provider, self.id.as_str()) {
            (Provider::Claude, "sonnet") => "Claude Sonnet (latest)",
            (Provider::Claude, "opus") => "Claude Opus (latest)",
            (Provider::Claude, "haiku") => "Claude Haiku (latest)",
            (Provider::Claude, "fable") => "Claude Fable (latest)",
            (provider, id) => provider
                .models()
                .iter()
                .find(|m| m.0 == id)
                .map_or(id, |m| m.1),
        }
    }
    pub fn efforts(&self) -> &'static [&'static str] {
        if let Some(profile) = self.profile() {
            return &profile.efforts;
        }
        self.provider
            .models()
            .iter()
            .find(|m| m.0 == self.id)
            .map_or_else(
                || match (self.provider, self.id.as_str()) {
                    (Provider::Claude, "opus" | "sonnet" | "haiku" | "fable") => FULL,
                    _ => &[] as &[&str],
                },
                |m| m.2,
            )
    }
    pub fn same_route_model(&self, other: &Self) -> bool {
        self.provider == other.provider && self.id == other.id
    }
    pub fn with_id(&self, id: &str) -> Self {
        let mut result = Self {
            id: id.into(),
            ..self.clone()
        };
        let levels = result.efforts();
        result.ultracode &= result.supports_ultracode();
        if !levels.contains(&self.effort.as_str()) {
            result.effort = if levels.is_empty()
                || self.provider.protocol().is_some()
                || matches!(self.provider, Provider::ChatGPT(_))
            {
                "auto"
            } else {
                "high"
            }
            .into();
        }
        result
    }
}

#[derive(Deserialize, Default, Debug)]
#[serde(default)]
pub struct Usage {
    pub reasoning_tokens: Option<u64>,
    pub input_tokens: u64,
    pub cache_creation_input_tokens: u64,
    pub cache_read_input_tokens: u64,
    pub output_tokens: u64,
}
impl Usage {
    pub(crate) fn inclusive(
        input: u64,
        output: u64,
        cache: u64,
        reasoning: Option<u64>,
    ) -> Result<Self, String> {
        if cache > input || reasoning.is_some_and(|n| n > output) {
            return Err("Inconsistent API token usage.".into());
        }
        Ok(Self {
            input_tokens: input - cache,
            cache_read_input_tokens: cache,
            output_tokens: output,
            reasoning_tokens: reasoning,
            ..Default::default()
        })
    }
    pub fn context(&self) -> u64 {
        self.input_tokens
            .saturating_add(self.cache_read_input_tokens)
            .saturating_add(self.cache_creation_input_tokens)
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limit {
    pub status: String,
    pub rate_limit_type: Option<String>,
    pub utilization: Option<f64>,
    pub resets_at: Option<u64>,
    #[serde(default)]
    pub observed_at: u64,
}
impl Limit {
    fn from_event(event: &Value) -> Option<Self> {
        let mut info: Self = serde_json::from_value(event["rate_limit_info"].clone()).ok()?;
        if info.status.trim().is_empty()
            || info.status.len() > 80
            || info.rate_limit_type.as_ref().is_some_and(|s| s.len() > 80)
        {
            return None;
        }
        info.observed_at = crate::now();
        info.utilization = info.utilization.filter(|v| (0.0..=1.0).contains(v));
        Some(info)
    }
    pub fn age_label(&self, now: u64) -> String {
        if self.resets_at.is_some_and(|at| at <= now) {
            return "Window expired".into();
        }
        let Some(age) = now
            .checked_sub(self.observed_at)
            .filter(|_| self.observed_at > 0)
        else {
            return "Time unknown".into();
        };
        match age {
            0..=59 => "Just reported".into(),
            60..=899 => format!("{}m ago", age / 60),
            900..=3599 => format!("Stale · {}m ago", age / 60),
            _ => format!("Stale · {}h ago", age / 3600),
        }
    }
    pub fn recent_utilization(&self, now: u64) -> Option<f64> {
        self.utilization.filter(|v| {
            self.observed_at > 0
                && now
                    .checked_sub(self.observed_at)
                    .is_some_and(|age| age < 900)
                && self.resets_at.is_none_or(|t| t > now)
                && (0.0..=1.0).contains(v)
        })
    }
}
/// Replay the provider's original request, never a displayed or edited command.
#[derive(Clone, Debug)]
pub(crate) enum NativeCall {
    Api(std::sync::Arc<api::Replay>),
    Ollama(std::sync::Arc<ollama::Replay>),
}

#[derive(Debug, Default)]
pub(crate) enum Intent {
    #[default]
    Bridge,
    Answer,
    Shell {
        command: String,
        timeout_s: u64,
    },
}

#[derive(Deserialize, Debug)]
pub struct Completion {
    #[serde(skip)]
    pub(crate) review_call: Option<std::sync::Arc<crate::agent::ReviewCall>>,
    #[serde(skip)]
    pub(crate) intent: Intent,
    #[serde(skip)]
    pub(crate) native_call: Option<NativeCall>,
    #[serde(rename = "type")]
    kind: String,
    subtype: String,
    is_error: bool,
    stop_reason: Option<String>,
    pub result: String,
    #[serde(default)]
    pub usage: Usage,
    pub total_cost_usd: Option<f64>,
    #[serde(rename = "modelUsage")]
    pub(crate) model_usage: Option<Box<Value>>,
    #[serde(skip)]
    pub limits: Vec<Limit>,
}
impl Completion {
    pub(crate) fn complete_text(&self) -> bool {
        self.kind == "result"
            && self.subtype == "success"
            && !self.is_error
            && self.stop_reason.as_deref() == Some("end_turn")
            && !matches!(self.intent, Intent::Shell { .. })
    }
    /// Text from a native model is never parsed as a command.
    pub fn answer(text: String) -> Result<Self, String> {
        if text.trim().is_empty() || text.contains('\u{fffd}') || text.len() > 1_048_576 {
            return Err("Invalid model answer".into());
        }
        Ok(Self::native(Intent::Answer, text))
    }
    /// A tool call is a proposal only. Session validates all fields before review.
    pub fn shell(command: String, timeout_s: u64) -> Self {
        Self::native(Intent::Shell { command, timeout_s }, String::new())
    }
    fn native(intent: Intent, result: String) -> Self {
        Self {
            intent,
            review_call: None,
            native_call: None,
            kind: "result".into(),
            subtype: "success".into(),
            is_error: false,
            stop_reason: Some("end_turn".into()),
            result,
            usage: Usage::default(),
            total_cost_usd: None,
            model_usage: None,
            limits: vec![],
        }
    }
    pub fn parse(text: &str) -> Result<Self, String> {
        let invalid = "Invalid or oversized Claude Code response. Update the CLI and check `claude auth status`.";
        if text.contains('\u{fffd}') {
            return Err(invalid.into());
        }
        let mut answer = None;
        let mut limits = Vec::new();
        for line in text.lines() {
            let event: Value = serde_json::from_str(line).map_err(|_| invalid)?;
            match event["type"].as_str().ok_or(invalid)? {
                "rate_limit_event" => {
                    if let Some(info) = Limit::from_event(&event) {
                        limits.push(info);
                    }
                }
                "result" if answer.is_none() => {
                    answer = Some(serde_json::from_str::<Self>(line).map_err(|_| invalid)?)
                }
                "system" | "assistant" | "user" | "stream_event" if answer.is_none() => (),
                _ => return Err(invalid.into()),
            }
        }
        let mut reply = answer.ok_or(invalid)?;
        if reply.kind != "result" || reply.is_error || reply.subtype != "success" {
            return Err(reply.result);
        }
        if reply.stop_reason.as_deref() != Some("end_turn") || reply.result.trim().is_empty() {
            return Err("Claude Code returned an incomplete response. No command was run.".into());
        }
        reply.limits = limits;
        Ok(reply)
    }
}

pub fn executable(tool: &str) -> Result<PathBuf, String> {
    let paths = std::env::var_os("PATH").unwrap_or_default();
    let name = format!("{tool}{}", std::env::consts::EXE_SUFFIX);
    let mut paths = std::env::split_paths(&paths).collect::<Vec<_>>();
    #[cfg(target_os = "macos")]
    paths.extend([
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ]);
    if let Some(home) = std::env::home_dir() {
        paths.push(home.join(".local/bin"));
        #[cfg(unix)]
        if matches!(tool, "claude" | "codex") {
            paths.push(home.join(".npm-global/bin"));
        }
        #[cfg(windows)]
        if tool == "ollama" {
            paths.push(home.join("AppData/Local/Programs/Ollama"));
        }
    }
    #[cfg(target_os = "macos")]
    if tool == "ollama" {
        paths.push(PathBuf::from("/Applications/Ollama.app/Contents/Resources"));
    }
    find_program(paths, &name)
        .ok_or_else(|| format!("{tool} not found. Install it, add it to PATH and restart Molt."))
}

// Discovery and dispatch must agree. In particular, an empty PATH component
// must never turn the project folder into a source of provider executables.
fn find_program(paths: Vec<PathBuf>, name: &str) -> Option<PathBuf> {
    paths
        .into_iter()
        .filter(|p| p.is_absolute())
        .map(|dir| dir.join(name))
        .find(|path| {
            let Ok(info) = path.metadata() else {
                return false;
            };
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if info.permissions().mode() & 0o111 == 0 {
                    return false;
                }
            }
            info.is_file()
        })
}

fn local_client() -> Result<Command, String> {
    let mut cmd = Command::new(executable("curl")?);
    cmd.args([
        "-q",
        "--noproxy",
        "*",
        "--silent",
        "--show-error",
        "--fail-with-body",
        "--connect-timeout",
        "5",
    ]);
    Ok(cmd)
}

fn model_ids(text: &str) -> Result<Vec<String>, String> {
    let invalid = "Unexpected model list. Check your local server.";
    let data: Value = serde_json::from_str(text).map_err(|_| invalid)?;
    let mut ids: Vec<_> = data["models"]
        .as_array()
        .ok_or(invalid)?
        .iter()
        .filter_map(|entry| entry["name"].as_str())
        .filter(|id| Model::valid_id(id))
        .map(str::to_owned)
        .collect();
    ids.sort();
    ids.dedup();
    if ids.is_empty() {
        return Err("No compatible models found. Load a model first.".into());
    }
    Ok(ids)
}

pub fn discover_ollama() -> Result<Vec<String>, String> {
    if cfg!(test) {
        return Err("Live providers disabled during tests".into());
    }
    let mut cmd = local_client()?;
    cmd.arg("http://127.0.0.1:11434/api/tags");
    let out = capture(
        cmd,
        None,
        1_048_576,
        Duration::from_secs(5),
        &AtomicBool::new(false),
    )
    .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("Cannot list models: {}", out.stderr.trim()));
    }
    model_ids(&out.stdout)
}

/// A per-turn grant, never serialized with the model preference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Consent {
    Api(Gateway),
    Direct(Protocol),
    Fable(Tier),
    Workflows(Option<Tier>),
}
impl Model {
    pub fn authorized(&self, grant: Option<Consent>) -> bool {
        if self.provider.retired() {
            return false;
        }
        if let Provider::Api(gateway) = self.provider {
            return grant == Some(Consent::Api(gateway));
        }
        if let Provider::Direct(p) = self.provider {
            return grant == Some(Consent::Direct(p));
        }
        match grant {
            Some(Consent::Api(_) | Consent::Direct(_)) => false,
            None => !self.ultracode && !self.is_fable(),
            Some(Consent::Fable(_)) => !self.ultracode && self.is_fable(),
            Some(Consent::Workflows(tier)) => self.ultracode && self.is_fable() == tier.is_some(),
        }
    }
}

// Interpret only public text fields for display. A second, independent parse of
// the complete capture enforces the full protocol before returning a reply.
fn watch(provider: Provider, sink: Option<Sink>) -> Watch {
    let Some(emit) = sink else {
        return Watch::default();
    };
    Watch {
        stdout: Some(Box::new(move |line| {
            let Ok(frame) = serde_json::from_str::<Value>(line) else {
                return;
            };
            let kind = frame["type"].as_str();
            let event = &frame["event"];
            let text = match provider {
                Provider::Claude
                    if kind == Some("stream_event")
                        && frame["parent_tool_use_id"].is_null()
                        && event["type"] == "content_block_delta"
                        && event["delta"]["type"] == "text_delta" =>
                {
                    event["delta"]["text"].as_str()
                }
                Provider::OpenAI
                    if kind == Some("item.completed")
                        && frame["item"]["type"] == "agent_message" =>
                {
                    frame["item"]["text"].as_str()
                }
                Provider::Ollama
                    if frame["message"]["role"] == "assistant" && frame["error"].is_null() =>
                {
                    frame["message"]["content"].as_str()
                }
                _ => None,
            };
            if let Some(s) = text.filter(|s| !s.is_empty()) {
                emit(Delta::Text(s));
            }
        })),
        stderr: None,
    }
}

pub(crate) struct CliInput {
    pub bytes: Vec<u8>,
    pub limits: Limits,
}
impl CliInput {
    fn capture(
        self,
        cmd: Command,
        stop: &AtomicBool,
        watch: Watch,
    ) -> std::io::Result<crate::process::Output> {
        capture_live(
            cmd,
            Some(self.bytes),
            1_048_576,
            Duration::from_secs(self.limits.inference_total_s),
            Some(Duration::from_secs(self.limits.inference_idle_s)),
            stop,
            watch,
        )
    }
}

pub(crate) fn ask(
    request: crate::agent::Request<'_>,
    stop: &AtomicBool,
    sink: Option<Sink>,
) -> Result<Completion, String> {
    let reviewing = request.review.is_some();
    let sink = if reviewing { None } else { sink };
    let prompt = if reviewing { REVIEW } else { PROMPT };
    let model = request.model;
    let cwd = request.cwd;
    let consent = request.consent;
    if cfg!(test) {
        return Err("Live providers disabled during tests".into());
    }
    match model.provider {
        Provider::Claude => {
            let cli = executable("claude")?;
            if model.ultracode {
                workflow::check_version(&cli, stop)?;
            }
            if let Some(Consent::Fable(tier) | Consent::Workflows(Some(tier))) = consent {
                fable::verify(Some(tier), fable::status(&cli, cwd, stop)?)?;
            }
            ask_claude(
                Command::new(cli),
                model,
                cwd,
                CliInput {
                    bytes: request.encoded,
                    limits: request.limits,
                },
                stop,
                sink,
                prompt,
            )
        }
        Provider::Ollama => ollama::ask(request, stop, sink),
        Provider::OpenAI => codex::ask(
            model,
            CliInput {
                bytes: request.encoded,
                limits: request.limits,
            },
            stop,
            sink,
            prompt,
        ),
        Provider::Api(_) | Provider::Direct(_) => api::ask(request, stop, sink),
        Provider::ChatGPT(_) | Provider::Studio => Err(model.provider.instructions().into()),
    }
}

pub(crate) fn ask_claude(
    mut cmd: Command,
    model: &Model,
    cwd: &Path,
    input: CliInput,
    stop: &AtomicBool,
    sink: Option<Sink>,
    prompt: &str,
) -> Result<Completion, String> {
    // Legacy aliases must not be redirected to a billable Fable model by an environment override.
    for var in [
        "ANTHROPIC_DEFAULT_SONNET_MODEL",
        "ANTHROPIC_DEFAULT_OPUS_MODEL",
        "ANTHROPIC_DEFAULT_HAIKU_MODEL",
    ] {
        cmd.env_remove(var);
    }
    cmd.args(["--model", &model.id]);
    if model.effort != "auto" {
        cmd.args(["--effort", &model.effort]);
    }
    let workspace;
    if model.ultracode {
        workspace = tempfile::tempdir().map_err(|e| format!("Workflow workspace: {e}"))?;
        cmd.current_dir(workspace.path())
            .env("CLAUDE_CODE_SUBAGENT_MODEL", &model.id)
            .env_remove("CLAUDE_CODE_EFFORT_LEVEL")
            .arg("--settings")
            .arg(json!({"ultracode":true,"availableModels":[model.id]}).to_string())
            .args(["--allowedTools", "Workflow"]);
    } else if prompt == REVIEW {
        workspace = tempfile::tempdir().map_err(|e| format!("Reviewer workspace: {e}"))?;
        cmd.current_dir(workspace.path());
    } else {
        cmd.current_dir(cwd);
    }
    cmd.args([
        "-p",
        "--output-format",
        "stream-json",
        "--tools",
        if model.ultracode { "Workflow" } else { "" },
        "--strict-mcp-config",
        "--safe-mode",
        "--restricted",
        "--permission-prompts",
        "none",
        "--disable-slash-commands",
        "--no-session-persistence",
        "--system-prompt",
        prompt,
        "--verbose",
    ]);
    let watch = if !model.ultracode && sink.is_some() {
        cmd.arg("--include-partial-messages");
        watch(Provider::Claude, sink)
    } else {
        Watch::default()
    };
    let out = input
        .capture(cmd, stop, watch)
        .map_err(|e| format!("Claude Code: {e}"))?;
    if !out.status.success() {
        let detail = out
            .stdout
            .lines()
            .filter_map(|line| serde_json::from_str::<Completion>(line).ok())
            .next_back()
            .map(|c| c.result)
            .unwrap_or(out.stderr);
        return Err(format!(
            "Claude Code ({}). Check `claude auth status`.\n{}",
            out.status,
            detail.trim()
        ));
    }
    if model.ultracode {
        workflow::parse(&out.stdout)
    } else {
        Completion::parse(&out.stdout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discovery_skips_relative_paths_directories_and_non_executables() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let bin = dir.join("tool");
        std::fs::create_dir(&bin).unwrap();
        let dirs = vec![
            PathBuf::new(),
            PathBuf::from("."),
            dir.to_owned(),
            bin.clone(),
        ];
        assert!(find_program(dirs.clone(), "tool").is_none());
        let file = bin.join("tool");
        std::fs::write(&file, "fixture, not a command").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
            assert!(find_program(dirs.clone(), "tool").is_none());
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        assert_eq!(find_program(dirs, "tool"), Some(file));
    }
    #[test]
    fn display_filters_exclude_tool_input_and_private_thinking() {
        let (tx, rx) = std::sync::mpsc::channel();
        let sink: Sink = std::sync::Arc::new(move |event| match event {
            Delta::Text(text) => tx.send(text.to_string()).unwrap(),
            _ => panic!(),
        });
        let mut claude = watch(Provider::Claude, Some(sink.clone())).stdout.unwrap();
        for kind in ["thinking_delta", "input_json_delta", "text_delta"] {
            claude(&json!({"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":kind,"text":kind}}}).to_string());
        }
        let mut codex = watch(Provider::OpenAI, Some(sink.clone())).stdout.unwrap();
        for line in include_str!("../tests/codex.jsonl").lines() {
            codex(line);
        }
        let mut ollama = watch(Provider::Ollama, Some(sink)).stdout.unwrap();
        ollama(
            r#"{"done":false,"message":{"role":"assistant","content":"part","thinking":"private"}}"#,
        );
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            ["text_delta", "ok", "part"]
        );
    }
    #[test]
    fn lists_only_valid_local_model_ids() {
        let tags = r#"{"models":[{"name":"qwen:7b"},{"name":"-bad"},{"name":"qwen:7b"}]}"#;
        let models = r#"{"data":[{"id":"publisher/model"},{"id":""}]}"#;
        assert_eq!(model_ids(tags).unwrap(), ["qwen:7b"]);
        assert!(model_ids(models).is_err());
        assert!(model_ids("{}").is_err());
    }
    #[test]
    fn strict_local_replies() {
        let msg = json!({"role":"assistant","content":"ok"});
        let ollama = json!({"done":true,"done_reason":"stop","message":msg,"eval_count":8});
        let text = ollama.to_string();
        assert_eq!(ollama::parse(&text).unwrap().usage.output_tokens, 8);
        for bad in [
            text.replace("stop", "length"),
            text.replace("assistant", "tool"),
            format!("{text} extra"),
            json!({"choices":[{"finish_reason":"stop","message":msg}]}).to_string(),
        ] {
            assert!(ollama::parse(&bad).is_err());
        }
    }
    #[test]
    fn only_recent_unexpired_and_valid_quota_snapshots_show_a_percentage() {
        let mut info = Limit {
            status: "allowed".into(),
            rate_limit_type: Some("five_hour".into()),
            utilization: Some(0.6),
            resets_at: Some(20_000),
            observed_at: 10_000,
        };
        assert_eq!(info.recent_utilization(10_899), Some(0.6));
        assert!(info.recent_utilization(10_900).is_none());
        assert!(info.age_label(10_900).contains("Stale"));
        assert!(info.recent_utilization(9999).is_none());
        info.resets_at = Some(10_001);
        assert!(info.recent_utilization(10_001).is_none());
        assert_eq!(info.age_label(10_001), "Window expired");
        info.observed_at = 0;
        assert!(info.recent_utilization(50).is_none());
        let invalid = json!({"rate_limit_info":{"status":"allowed","utilization":50.0}});
        assert!(Limit::from_event(&invalid).unwrap().utilization.is_none());
    }
    #[test]
    fn limits_are_optional_and_not_a_final_answer() {
        let info = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"allowed","rateLimitType":"five_hour","utilization":0.2}}"#;
        let answer = r#"{"type":"result","subtype":"success","stop_reason":"end_turn","is_error":false,"result":"ok"}"#;
        assert!(Completion::parse(info).is_err());
        let before = crate::now();
        let response = Completion::parse(&format!("{info}\n{answer}")).unwrap();
        assert!(response.limits[0].observed_at >= before);
        assert!(Completion::parse(&format!("{answer}\n{answer}")).is_err());
        assert_eq!(
            Completion::parse(&format!("{info}\n{answer}"))
                .unwrap()
                .limits[0]
                .utilization,
            Some(0.2)
        );
    }
}
