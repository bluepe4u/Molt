//! One inference per request. Only the harness can turn a proposal into a reviewed job.
mod api;
pub use api::{Gateway, KeyAction, Profile, Protocol, verify};
pub use api::{PlanAction, PlanStatus, plan_connection};
mod claude;
pub use claude::{ClaudeAction, claude_connection};
mod ollama;
use crate::{
    agent::{Delta, Limits, Sink},
    process::{Watch, capture, capture_live},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{path::PathBuf, process::Command, sync::atomic::AtomicBool, time::Duration};

pub const RUNTIME: &str = include_str!("prompt.txt");
pub(crate) const REVIEW: &str = include_str!("review.txt");
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Provider {
    // The CLI connection is history-only. Keyed Anthropic models use Direct or Api.
    Claude,
    // Temporary subscription-only route. Never revive the original text bridge.
    ClaudeCode,
    // Preserves the existing ChatGPT conversation tag. Requires new plan authorization.
    #[default]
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
    /// Never change the billing route (including gateway port)
    /// or silently substitute another model after a failed review.
    pub fn reviewer(self, id: Option<&str>) -> Option<Model> {
        let default = match self {
            Self::Claude => return None,
            Self::ClaudeCode => "claude-haiku-5-5",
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
    pub const ACTIVE: [Self; 3] = [Self::OpenAI, Self::ClaudeCode, Self::Ollama];
    pub fn retired(self) -> bool {
        matches!(self, Self::Claude | Self::ChatGPT(_) | Self::Studio)
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::ClaudeCode => "Claude Code plan",
            Self::OpenAI => "ChatGPT plan",
            Self::ChatGPT(_) => "ChatGPT preview (retired)",
            Self::Ollama => "Ollama",
            Self::Studio => "LM Studio",
            Self::Api(g) => g.protocol.name(),
            Self::Direct(p) => p.name(),
        }
    }
    pub fn heading(self) -> &'static str {
        match self {
            Self::Claude | Self::ClaudeCode => "Anthropic",
            _ => self.name(),
        }
    }
    fn models(self) -> &'static [Pin] {
        match self {
            Self::Claude | Self::ClaudeCode => CLAUDE,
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
            .filter(move |m| self != Self::ClaudeCode || !m.0.contains("fable"))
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
                "This legacy chat is read-only. Start a new chat with Claude Code plan or Anthropic API."
            }
            Self::ClaudeCode => {
                "Open Settings → Models → Claude Code plan to check the official CLI and subscription."
            }
            Self::ChatGPT(_) => {
                "Preview history only. Start a new chat with a supported connection."
            }
            Self::OpenAI => "Open Settings → Models → ChatGPT plan and continue with ChatGPT.",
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
    // Model::new uses the first pin as the default, even behind More models.
    ("claude-sonnet-5-5", "Claude Sonnet 5.5", FULL, Earlier),
    ("claude-sonnet-5-6", "Claude Sonnet 5.6", FULL, Current),
    ("claude-opus-5-6", "Claude Opus 5.6", FULL, Current),
    ("claude-opus-5-5", "Claude Opus 5.5", FULL, Earlier),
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
// ChatGPT plan suggestions, not evidence of plan access.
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
        Self::new(Provider::OpenAI)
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
        if self.provider == Provider::ClaudeCode {
            return !self.ultracode
                && self.provider.catalog().any(|id| id == self.id)
                && (self.effort == "auto" || self.efforts().contains(&self.effort.as_str()));
        }
        if matches!(self.provider, Provider::ChatGPT(_) | Provider::OpenAI) {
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
        let unlisted: &[&str] = match (self.provider, self.id.as_str()) {
            (Provider::Claude, "opus" | "sonnet" | "haiku" | "fable") => FULL,
            _ => &[],
        };
        self.provider
            .models()
            .iter()
            .find(|m| m.0 == self.id)
            .map_or(unlisted, |m| m.2)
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

// Derived structs and tagged enums also accept positional arrays. Require
// named fields on the wire, passing the original map through so duplicate
// fields are still visible to the inner deserializer.
fn object<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    struct Named<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for Named<T> {
        type Value = T;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a JSON object")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
            T::deserialize(serde::de::value::MapAccessDeserializer::new(map))
        }
    }
    d.deserialize_map(Named(std::marker::PhantomData))
}

// Apply the same check to a top-level value or an element of Vec or Option.
struct Object<T>(T);
impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        object(d).map(Self)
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
    fn from_event(event: &Value) -> serde_json::Result<Option<Self>> {
        let raw = &event["rate_limit_info"];
        // Keep missing or unusable quota reports optional. A positional
        // array in place of the report invalidates the enclosing reply.
        let mut info = match serde_json::from_value::<Object<Self>>(raw.clone()) {
            Ok(Object(info)) => info,
            Err(e) if raw.is_array() => return Err(e),
            Err(_) => return Ok(None),
        };
        if info.status.trim().is_empty()
            || info.status.len() > 80
            || info.rate_limit_type.as_ref().is_some_and(|s| s.len() > 80)
        {
            return Ok(None);
        }
        info.observed_at = crate::now();
        info.utilization = info.utilization.filter(|v| (0.0..=1.0).contains(v));
        Ok(Some(info))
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
    Answer,
    Shell {
        command: String,
        timeout_s: u64,
    },
}

#[derive(Deserialize, Debug)]
pub struct Completion {
    #[serde(skip)]
    pub(crate) full_access_call: Option<uuid::Uuid>,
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
    #[serde(default, deserialize_with = "object")]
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
            full_access_call: None,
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
                    if let Some(info) = Limit::from_event(&event).map_err(|_| invalid)? {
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
    ClaudePlan,
    Api(Gateway),
    Direct(Protocol),
}
impl Model {
    pub fn authorized(&self, grant: Option<Consent>) -> bool {
        if self.provider.retired() {
            return false;
        }
        if self.provider == Provider::ClaudeCode {
            return self.valid() && grant == Some(Consent::ClaudePlan);
        }
        if let Provider::Api(gateway) = self.provider {
            return grant == Some(Consent::Api(gateway));
        }
        if let Provider::Direct(p) = self.provider {
            return grant == Some(Consent::Direct(p));
        }
        grant.is_none() && !self.ultracode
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
            let text = match provider {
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
            crate::process::CaptureLimit::Prefix(1_048_576),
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
    let model = request.model;
    if cfg!(test) {
        return Err("Live providers disabled during tests".into());
    }
    match model.provider {
        Provider::ClaudeCode => claude::ask(request, stop),
        Provider::Ollama => ollama::ask(request, stop, sink),
        Provider::OpenAI | Provider::Api(_) | Provider::Direct(_) => api::ask(request, stop, sink),
        Provider::Claude | Provider::ChatGPT(_) | Provider::Studio => {
            Err(model.provider.instructions().into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    pub(super) fn restart_chats(provider: Provider) -> [crate::agent::Session; 2] {
        use crate::agent::{Policy, Reply, Session};
        let mut parent = Session::new(std::env::temp_dir());
        parent.model = Model::new(provider);
        let grant = (provider == Provider::ClaudeCode).then_some(Consent::ClaudePlan);
        let answer = |s: &mut Session, text: &str| {
            s.receive(Ok(Reply::Model(Completion::answer(text.into()).unwrap())));
        };
        parent.submit_with_attachments("private project".into(), "private attachment", grant);
        answer(&mut parent, "private reply");
        parent.policy = Policy::ChatOnly;
        parent.submit("offline task".into(), grant);
        answer(&mut parent, "FIRST-42");
        parent.submit("stopped travelogue".into(), grant);
        parent.end("Stopped".into());
        parent.submit("resume".into(), grant);
        answer(&mut parent, "RESUMED-54");
        let fork = parent.fork().unwrap();
        [parent, fork].map(|s| {
            let mut restored: Session =
                serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
            restored.restored().unwrap();
            restored
        })
    }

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
        let mut ollama = watch(Provider::Ollama, Some(sink)).stdout.unwrap();
        ollama(
            r#"{"done":false,"message":{"role":"assistant","content":"part","thinking":"private"}}"#,
        );
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), ["part"]);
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
        assert!(
            Limit::from_event(&invalid)
                .unwrap()
                .unwrap()
                .utilization
                .is_none()
        );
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
