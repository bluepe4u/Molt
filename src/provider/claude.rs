//! Temporary subscription adapter. The official CLI owns the browser, account,
//! credentials and renewal. Never import a login or parse answer text as a call.
use super::*;
use crate::agent::{Policy, Request};
use std::{path::Path, sync::atomic::Ordering};
use zeroize::Zeroize;

const CHECK: &str = "Could not verify a first-party Claude Code subscription. Check Settings → Models → Claude Code plan. No API fallback.";
const LOGIN: &str = "Claude Code sign-in failed. Update the official CLI or run `claude auth login --claudeai` in a terminal, then check again.";
const INVALID: &str = "Unexpected Claude Code reply. Check the CLI version and selected model. No command was approved.";
const FAILED: &str = "Claude Code could not complete the request. No retry or API fallback.";

// The CLI can exit unsuccessfully after emitting a classified result. Only
// return known labels, never stderr, messages, user data or raw error fields.
fn failure(raw: &str) -> &'static str {
    for line in raw.lines().rev() {
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        match event["type"].as_str() {
            Some("result") => match event["subtype"].as_str() {
                Some("error_max_turns") => {
                    return "Claude Code reached the one-turn limit without completing the requested reply. No retry made.";
                }
                Some("error_max_structured_output_retries") => {
                    return "Claude Code did not return a valid structured reply. No retry made.";
                }
                Some("error_max_budget_usd") => {
                    return "Claude Code reached its budget limit. No retry made.";
                }
                _ => (),
            },
            Some("assistant") => match event["error"].as_str() {
                Some("rate_limit") => {
                    return "Claude Code reported a usage limit. Check /usage in Claude Code.";
                }
                Some("authentication_failed") => return CHECK,
                Some("billing_error") => {
                    return "Claude Code reported a billing error. Check your plan in Claude Code. No API fallback.";
                }
                Some("invalid_request") => {
                    return "Claude Code rejected the request. Check model access and context size.";
                }
                Some("server_error" | "overloaded") => {
                    return "Claude Code reported a service error. No retry made.";
                }
                _ => (),
            },
            _ => (),
        }
    }
    FAILED
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ClaudeAction {
    Check,
    SignIn,
}

// Use the same isolated environment and directory for status and print. In
// particular do not forward API keys, tokens, model overrides or gateway URLs.
fn command(cli: &Path, dir: &Path) -> Command {
    let mut cmd = Command::new(cli);
    cmd.current_dir(dir).env_clear();
    for name in [
        "HOME",
        "PATH",
        "USER",
        "LANG",
        "TMPDIR",
        "TMP",
        "TEMP",
        "USERPROFILE",
        "SystemRoot",
        "APPDATA",
        "LOCALAPPDATA",
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "DBUS_SESSION_BUS_ADDRESS",
        "XDG_RUNTIME_DIR",
        "XAUTHORITY",
    ] {
        if let Some(value) = std::env::var_os(name) {
            cmd.env(name, value);
        }
    }
    cmd.env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
        .env("CLAUDE_CODE_MAX_RETRIES", "0")
        .env("CLAUDE_CODE_NONSTREAMING_TIMEOUT_RETRIES", "0")
        .env("CLAUDE_CODE_DISABLE_NONSTREAMING_FALLBACK", "1")
        .env("CLAUDE_CODE_DISABLE_MODEL_ACCESS_FALLBACK", "1")
        .env("MAX_STRUCTURED_OUTPUT_RETRIES", "1")
        .args(["--safe-mode", "--restricted", "--strict-mcp-config"]);
    cmd
}

fn subscription(raw: &str, success: bool) -> Result<Option<&'static str>, String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Status {
        logged_in: bool,
        auth_method: String,
        api_provider: Option<String>,
        subscription_type: Option<String>,
        api_key_source: Option<String>,
    }
    let Object(s): Object<Status> = serde_json::from_str(raw).map_err(|_| CHECK)?;
    if !s.logged_in && s.auth_method == "none" {
        return Ok(None);
    }
    if !success
        || !s.logged_in
        || s.auth_method != "claude.ai"
        || s.api_provider.as_deref() != Some("firstParty")
        || s.api_key_source
            .as_deref()
            .is_some_and(|source| source != "none")
    {
        return Err(CHECK.into());
    }
    match s
        .subscription_type
        .ok_or(CHECK)?
        .to_ascii_lowercase()
        .as_str()
    {
        "pro" => Ok(Some("Pro")),
        "max" => Ok(Some("Max")),
        "ultra" => Ok(Some("Ultra")),
        "team" => Ok(Some("Team")),
        "enterprise" => Ok(Some("Enterprise")),
        _ => Err(CHECK.into()),
    }
}

fn status(cli: &Path, dir: &Path, stop: &AtomicBool) -> Result<Option<&'static str>, String> {
    let mut cmd = command(cli, dir);
    cmd.args(["auth", "status", "--json"]);
    let mut out = capture(cmd, None, 65_536, Duration::from_secs(12), stop).map_err(|_| CHECK)?;
    let result = subscription(&out.stdout, out.status.success());
    out.stdout.zeroize();
    out.stderr.zeroize();
    result
}

/// Settings worker only. Return a known plan label, never CLI output or identity.
pub fn claude_connection(
    action: ClaudeAction,
    stop: &AtomicBool,
) -> Result<Option<&'static str>, String> {
    if cfg!(test) {
        return Err(CHECK.into());
    }
    connect_with(&executable("claude")?, action, stop)
}

fn connect_with(
    cli: &Path,
    action: ClaudeAction,
    stop: &AtomicBool,
) -> Result<Option<&'static str>, String> {
    let dir = tempfile::tempdir().map_err(|_| CHECK)?;
    let current = status(cli, dir.path(), stop)?;
    if action == ClaudeAction::Check || current.is_some() {
        return Ok(current);
    }
    let mut cmd = command(cli, dir.path());
    cmd.args(["auth", "login", "--claudeai"]);
    // Drain both pipes without retaining any browser URLs or diagnostics.
    let out = capture(cmd, None, 0, Duration::from_secs(300), stop).map_err(|_| LOGIN)?;
    if !out.status.success() {
        return Err(LOGIN.into());
    }
    Ok(Some(status(cli, dir.path(), stop)?.ok_or(LOGIN)?))
}

pub(super) fn ask(req: Request<'_>, stop: &AtomicBool) -> Result<Completion, String> {
    ask_with(&executable("claude")?, req, stop)
}

fn ask_with(cli: &Path, req: Request<'_>, stop: &AtomicBool) -> Result<Completion, String> {
    let model = req.model;
    if model.provider != Provider::ClaudeCode || !model.authorized(req.consent) {
        return Err(CHECK.into());
    }
    let dir = tempfile::tempdir().map_err(|_| CHECK)?;
    status(cli, dir.path(), stop)?.ok_or(CHECK)?;
    let mut cmd = command(cli, dir.path());
    cmd.args([
        "-p",
        "--model",
        &model.id,
        "--output-format",
        "stream-json",
        "--verbose",
        "--tools",
        "",
        "--permission-prompts",
        "none",
        "--disable-slash-commands",
        "--no-session-persistence",
        "--max-turns",
        "1",
        "--settings",
    ])
    .arg(json!({"availableModels":[model.id]}).to_string());
    if model.effort != "auto" {
        cmd.args(["--effort", &model.effort]);
    }
    let structured = req.review.is_none() && req.input.mode != Policy::ChatOnly.label();
    cmd.arg("--system-prompt");
    if structured {
        const OUTPUT: &str = r#"Always call StructuredOutput exactly once, even for a final answer after a command. This is the reply format, not a shell tool. Never end with plain text.
When the task is complete, report the result with {"kind":"answer","text":"your answer"}. Do not repeat a completed command.
Only when another script is needed, use {"kind":"shell","command":"exact script","timeout_s":30}. Choose the timeout within the runtime limit. Never combine answer and shell fields."#;
        cmd.arg(format!("{RUNTIME}\n{OUTPUT}"))
            .arg("--json-schema").arg(json!({
                "type":"object", "description":"Required reply for every turn, including the final answer after command output.",
                "additionalProperties":false, "required":["kind"],
                "properties":{"kind":{"type":"string","enum":["answer","shell"]},
                    "text":{"type":"string"}, "command":{"type":"string"},
                    "timeout_s":{"type":"integer","minimum":1,"maximum":req.input.command_timeout_max_s}}
            }).to_string());
    } else {
        cmd.arg(if req.review.is_some() {
            REVIEW
        } else {
            RUNTIME
        });
    }
    let input = CliInput {
        bytes: req.encoded,
        limits: req.limits,
    };
    let out = input
        .capture(cmd, stop, Watch::default())
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::TimedOut => "Claude Code timed out.",
            _ => "Claude Code process or input/output failed. Check the CLI installation.",
        })?;
    if stop.load(Ordering::Relaxed) {
        return Err("Stopped".into());
    }
    if !out.status.success() {
        return Err(failure(&out.stdout).into());
    }
    parse(&out.stdout, &model.id, structured)
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Decision {
    Answer { text: String },
    Shell { command: String, timeout_s: u64 },
}

// The CLI may emit commentary, thinking and helper messages. A proposal must
// match exactly one StructuredOutput call and the completed, successful result.
fn parse(raw: &str, model: &str, structured: bool) -> Result<Completion, String> {
    if raw.contains('\u{fffd}') {
        return Err(INVALID.into());
    }
    let mut init = false;
    let mut limits = vec![];
    let mut call = None;
    let mut pending_id = None;
    let mut reply = None;
    for line in raw.lines() {
        let event: Value = serde_json::from_str(line).map_err(|_| INVALID)?;
        if !event["parent_tool_use_id"].is_null() {
            return Err(INVALID.into());
        }
        match event["type"].as_str().ok_or(INVALID)? {
            "rate_limit_event" => {
                if let Some(limit) = Limit::from_event(&event).map_err(|_| INVALID)? {
                    limits.push(limit);
                }
            }
            _ if reply.is_some() => return Err(INVALID.into()),
            "system" if event["subtype"] == "init" => {
                let tools = if structured {
                    json!(["StructuredOutput"])
                } else {
                    json!([])
                };
                if event["model"] != model {
                    return Err(
                        "Claude Code started with a different or missing model. Reply discarded."
                            .into(),
                    );
                }
                if init
                    || event["tools"] != tools
                    || event["mcp_servers"] != json!([])
                    || event["apiKeySource"] != "none"
                {
                    return Err("Claude Code did not confirm isolated tools, MCP and key settings. Reply discarded.".into());
                }
                init = true;
            }
            "system" => (),
            "assistant" if init => {
                if !event["error"].is_null() {
                    return Err(failure(raw).into());
                }
                let message = &event["message"];
                if message["role"] != "assistant" || message["model"] != model {
                    return Err("Claude Code returned an unexpected assistant role or model. Reply discarded.".into());
                }
                for block in message["content"].as_array().ok_or(INVALID)? {
                    match block["type"].as_str() {
                        Some("text" | "thinking" | "redacted_thinking") => (),
                        Some("tool_use")
                            if structured
                                && call.is_none()
                                && block["name"] == "StructuredOutput" =>
                        {
                            let id = block["id"]
                                .as_str()
                                .filter(|id| !id.is_empty())
                                .ok_or(INVALID)?;
                            pending_id = Some(id.to_owned());
                            call = Some(block["input"].clone());
                        }
                        _ => return Err(INVALID.into()),
                    }
                }
            }
            "user" => {
                let id = pending_id.take().ok_or(INVALID)?;
                let [result] = event["message"]["content"]
                    .as_array()
                    .ok_or(INVALID)?
                    .as_slice()
                else {
                    return Err(INVALID.into());
                };
                if result["type"] != "tool_result"
                    || result["tool_use_id"] != id
                    || result["is_error"] == true
                {
                    return Err(INVALID.into());
                }
            }
            "result" if init => {
                if event["is_error"] == true || event["subtype"] != "success" {
                    return Err(failure(raw).into());
                }
                let mut c: Completion = serde_json::from_str(line).map_err(|_| INVALID)?;
                let usage = event["modelUsage"].as_object().ok_or(INVALID)?;
                if usage.len() != 1
                    || !usage
                        .get(model)
                        .is_some_and(|u| u["provider"] == "firstParty")
                {
                    return Err("Claude Code did not confirm the selected model and first-party route. Reply discarded.".into());
                }
                if structured {
                    #[derive(Deserialize)]
                    struct ResultFrame {
                        #[serde(deserialize_with = "object")]
                        structured_output: Decision,
                    }
                    if c.stop_reason.as_deref() != Some("tool_use")
                        || pending_id.is_some()
                        || call.is_none()
                        || call.as_ref() != event.get("structured_output")
                    {
                        return Err(INVALID.into());
                    }
                    let frame: ResultFrame = serde_json::from_str(line).map_err(|_| INVALID)?;
                    match frame.structured_output {
                        Decision::Answer { text } if !text.trim().is_empty() => c.result = text,
                        Decision::Shell { command, timeout_s } => {
                            c.intent = Intent::Shell { command, timeout_s };
                            c.result.clear();
                        }
                        _ => return Err(INVALID.into()),
                    }
                } else if !c.complete_text()
                    || c.result.trim().is_empty()
                    || event.get("structured_output").is_some()
                {
                    return Err(
                        "Claude Code did not complete a plain text answer. No retry made.".into(),
                    );
                }
                reply = Some(c);
            }
            _ => return Err(INVALID.into()),
        }
    }
    let mut c = reply.ok_or("Claude Code ended without a final result. No retry made.")?;
    c.limits = limits;
    Ok(c)
}

#[cfg(test)]
mod tests;
