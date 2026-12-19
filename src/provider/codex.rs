//! ChatGPT via the native Codex CLI. Never open the selected project as a Codex workspace.
use super::*;

pub(super) const LOGIN_STORE: &str = "cli_auth_credentials_store=\"file\"";

pub(super) fn child(cli: &Path, root: &Path) -> Command {
    let mut cmd = Command::new(cli);
    cmd.current_dir(root);
    for key in [
        "CODEX_API_KEY",
        "OPENAI_API_KEY",
        "OPENAI_BASE_URL",
        "CODEX_ACCESS_TOKEN",
        "CODEX_REMOTE",
    ] {
        cmd.env_remove(key);
    }
    cmd
}

/// Only this classification crosses the CLI boundary. Status text may contain a partial key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodexStatus {
    Missing,
    SignedOut,
    Connected,
    OtherLogin,
    CheckFailed,
    LoginFailed,
}

pub(super) fn status(mut cmd: Command, stop: &AtomicBool) -> CodexStatus {
    use CodexStatus::*;
    // Match --ignore-user-config on exec: never check a keyring and then run a file-backed login.
    cmd.args(["login", "status", "-c", LOGIN_STORE]);
    let Ok(out) = capture(cmd, None, 8192, Duration::from_secs(10), stop) else {
        return CheckFailed;
    };
    match (out.status.code(), out.stdout.trim(), out.stderr.trim()) {
        (Some(0), stdout, stderr) if chatgpt(stdout, stderr) => Connected,
        (Some(1), "Not logged in", "") | (Some(1), "", "Not logged in") => SignedOut,
        (Some(0), _, _) => OtherLogin,
        _ => CheckFailed,
    }
}

fn connection(
    mut command: impl FnMut() -> Command,
    sign_in: bool,
    stop: &AtomicBool,
) -> CodexStatus {
    use CodexStatus::*;
    // `codex login` can revoke a previous login. Re-check *on click* and never
    // start it over an existing or unrecognized authentication method.
    let current = status(command(), stop);
    if !sign_in || current != SignedOut {
        return current;
    }
    let mut login = command();
    login.args(["login", "-c", LOGIN_STORE]);
    // The CLI owns the browser and callback. Drain and discard even the login URL.
    if !capture(login, None, 0, Duration::from_secs(300), stop)
        .is_ok_and(|out| out.status.success())
    {
        return LoginFailed;
    }
    match status(command(), stop) {
        SignedOut => LoginFailed,
        verified => verified,
    }
}

pub fn codex_connection(sign_in: bool, stop: &AtomicBool) -> CodexStatus {
    if cfg!(test) {
        return CodexStatus::SignedOut;
    }
    let Ok(cli) = executable("codex") else {
        return CodexStatus::Missing;
    };
    let Ok(dir) = tempfile::tempdir() else {
        return CodexStatus::CheckFailed;
    };
    connection(|| child(&cli, dir.path()), sign_in, stop)
}

pub(super) fn ask(
    model: &Model,
    input: CliInput,
    stop: &AtomicBool,
    sink: Option<Sink>,
    prompt: &str,
) -> Result<Completion, String> {
    let cli = executable("codex")?;
    let dir = tempfile::tempdir().map_err(|e| format!("Codex temporary workspace: {e}"))?;
    if status(child(&cli, dir.path()), stop) != CodexStatus::Connected {
        return Err(Provider::OpenAI.instructions().into());
    }
    run(child(&cli, dir.path()), model, input, stop, sink, prompt)
}
fn chatgpt(out: &str, err: &str) -> bool {
    matches!(
        (out.trim(), err.trim()),
        ("", "Logged in using ChatGPT") | ("Logged in using ChatGPT", "")
    )
}
fn run(
    mut cmd: Command,
    model: &Model,
    input: CliInput,
    stop: &AtomicBool,
    sink: Option<Sink>,
    prompt: &str,
) -> Result<Completion, String> {
    cmd.args([
        "exec",
        "--ignore-user-config",
        "--ignore-rules",
        "--strict-config",
        "--ephemeral",
        "--skip-git-repo-check",
        "--sandbox",
        "read-only",
        "--json",
        "--model",
        &model.id,
    ]);
    for option in [
        LOGIN_STORE,
        "approval_policy=\"never\"",
        "model_provider=\"openai\"",
        "web_search=\"disabled\"",
        "agents.max_depth=0",
        "project_doc_max_bytes=0",
    ] {
        cmd.args(["-c", option]);
    }
    cmd.arg("-c")
        .arg(format!("developer_instructions={}", json!(prompt)));
    if model.effort != "auto" {
        cmd.arg("-c")
            .arg(format!("model_reasoning_effort={}", json!(model.effort)));
    }
    // A read-only sandbox by itself still permits shell commands.
    for feature in [
        "shell_tool",
        "unified_exec",
        "shell_snapshot",
        "multi_agent",
        "multi_agent_v2",
        "apps",
        "plugins",
        "hooks",
        "computer_use",
        "browser_use",
        "image_generation",
        "view_image",
        "code_mode",
        "code_mode_host",
        "code_mode_only",
        "memories",
        "goals",
    ] {
        cmd.args(["--disable", feature]);
    }
    cmd.arg("-");
    let out = input
        .capture(cmd, stop, watch(Provider::OpenAI, sink))
        .map_err(|e| format!("Codex: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "Codex failed ({}). Check `codex login status`, model access and CLI version. No retry was made.",
            out.status
        ));
    }
    parse(&out.stdout, &model.id)
}

#[derive(Deserialize)]
#[serde(tag = "type")]
enum Event {
    #[serde(rename = "thread.started")]
    Thread { thread_id: String },
    #[serde(rename = "turn.started")]
    Start,
    #[serde(rename = "item.completed")]
    Item { item: Item },
    #[serde(rename = "turn.completed")]
    End { usage: Counts },
}
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Item {
    AgentMessage { text: String },
    Reasoning { text: String },
    Error { severity: String, message: String },
}
#[derive(Deserialize)]
struct Counts {
    input_tokens: u64,
    output_tokens: u64,
    #[serde(default)]
    cached_input_tokens: u64,
    reasoning_output_tokens: Option<u64>,
}

fn parse(text: &str, model: &str) -> Result<Completion, String> {
    let invalid = "Codex returned an incomplete turn, tool event or unsupported reply. No command was approved.";
    if text.contains('\u{fffd}') {
        return Err(invalid.into());
    }
    let mut events = text
        .lines()
        .map(|s| serde_json::from_str::<Event>(s).map_err(|_| invalid));
    if !matches!(events.next(), Some(Ok(Event::Thread{thread_id})) if !thread_id.is_empty()) {
        return Err(invalid.into());
    }
    let mut started = false;
    let mut answer = None;
    while let Some(event) = events.next() {
        match event? {
            // Accept only known pre-turn diagnostics. Missing metadata does not change the selected ID.
            Event::Item {
                item: Item::Error { severity, message },
            } if !started
                && severity == "warning"
                && (message.starts_with(
                    "Code Mode is unavailable because code-mode host is disabled.",
                ) || message
                    == format!(
                        "Model metadata for `{model}` not found. Defaulting to fallback metadata; this can degrade performance and cause issues."
                    )) => {}
            Event::Start if !started => started = true,
            Event::Item {
                item: Item::Reasoning { text },
            } if started && answer.is_none() && !text.is_empty() => (),
            Event::Item {
                item: Item::AgentMessage { text },
            } if started && answer.is_none() && !text.trim().is_empty() => answer = Some(text),
            Event::End { usage } if started && events.next().is_none() => {
                return Ok(Completion {
                    intent: Intent::Bridge,
                    review_call: None,
                    native_call: None,
                    kind: "result".into(),
                    subtype: "success".into(),
                    is_error: false,
                    stop_reason: Some("end_turn".into()),
                    result: answer.ok_or(invalid)?,
                    usage: Usage::inclusive(
                        usage.input_tokens,
                        usage.output_tokens,
                        usage.cached_input_tokens,
                        usage.reasoning_output_tokens,
                    )?,
                    total_cost_usd: None,
                    model_usage: None,
                    limits: Vec::new(),
                });
            }
            _ => return Err(invalid.into()),
        }
    }
    Err(invalid.into())
}
#[cfg(test)]
mod tests {
    use super::*;
    const FRAME: &str = include_str!("../../tests/codex.jsonl");
    #[cfg(unix)]
    #[test]
    fn browser_handoff_only_when_signed_out_and_always_verified() {
        use CodexStatus::*;
        for (mode, sign_in, expected, calls) in [
            ("existing", true, Connected, "status"),
            ("other", true, OtherLogin, "status"),
            ("ambiguous", true, CheckFailed, "status"),
            ("signedout", false, SignedOut, "status"),
            ("success", true, Connected, "status login status"),
            ("unverified", true, LoginFailed, "status login status"),
            ("fail", true, LoginFailed, "status login"),
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let command = || {
                let mut cmd = child(Path::new("/bin/bash"), tmp.path());
                cmd.env_remove("BASH_ENV").args([
                    "--noprofile",
                    "--norc",
                    "-c",
                    include_str!("../../tests/codex-login.sh"),
                    mode,
                ]);
                cmd
            };
            assert_eq!(
                connection(command, sign_in, &AtomicBool::new(false)),
                expected,
                "{mode}"
            );
            let log = std::fs::read_to_string(tmp.path().join("calls")).unwrap();
            assert_eq!(log.lines().collect::<Vec<_>>().join(" "), calls, "{mode}");
        }
    }
    #[test]
    fn only_accepts_metadata_warning_for_the_requested_model_before_start() {
        let warning= json!({"type":"item.completed","item":{"type":"error","message":"Model metadata for `gpt-5.4` not found. Defaulting to fallback metadata; this can degrade performance and cause issues.","severity":"warning"}}).to_string();
        let event = FRAME.lines().nth(2).unwrap();
        let before = FRAME.replace(event, &format!("{warning}\n{event}"));
        assert!(parse(&before, "gpt-5.4").is_ok());
        assert!(parse(&before, "gpt-5.3").is_err());
        assert!(
            parse(
                &FRAME.replace(event, &format!("{event}\n{warning}")),
                "gpt-5.4"
            )
            .is_err()
        );
    }
    #[test]
    fn accepts_only_complete_chatgpt_turns() {
        assert!(chatgpt("", "Logged in using ChatGPT\n"));
        assert!(!chatgpt("API key configured", "Logged in using ChatGPT"));
        assert!(!chatgpt("", "Not logged in"));
        let reply = parse(FRAME, "gpt-5.4").unwrap();
        assert_eq!(reply.usage.input_tokens, 5);
        assert_eq!(reply.usage.output_tokens, 2);
        assert_eq!(reply.result, "ok");
        for bad in [
            FRAME.replace("turn.completed", "turn.failed"),
            FRAME.replace("agent_message", "command_execution"),
            FRAME.replace("turn.started", "error"),
            FRAME.replace("warning", "fatal"),
            FRAME.replace("\"ok\"", "\"  \""),
            FRAME.replace("\"ok\"", "\"�\""),
            format!("{FRAME}{FRAME}"),
            FRAME.lines().take(4).collect::<Vec<_>>().join("\n"),
            FRAME.replace("output_tokens", "other"),
        ] {
            assert!(parse(&bad, "gpt-5.4").is_err(), "{bad}");
        }
    }
    #[cfg(unix)]
    #[test]
    fn offline_exec_protects_shell_and_passes_model_on_argv_only() {
        for (code, prompt) in [("0", PROMPT), ("1", PROMPT), ("0", REVIEW)] {
            let mut cmd = Command::new("/bin/bash");
            cmd.env_remove("BASH_ENV")
                .env("REVIEW", if prompt == REVIEW { "yes" } else { "no" })
                .env("FRAME", FRAME)
                .args([
                    "--noprofile",
                    "--norc",
                    "-c",
                    include_str!("../../tests/codex-fixture.sh"),
                    code,
                ]);
            let reply = run(
                cmd,
                &Model::new(Provider::OpenAI),
                CliInput {
                    bytes: b"offline task".to_vec(),
                    limits: Limits::default(),
                },
                &AtomicBool::new(false),
                None,
                prompt,
            );
            assert_eq!(reply.is_ok(), code == "0");
        }
    }
}
