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
    AgentMessage {
        text: String,
        #[serde(default)]
        phase: Phase,
    },
    Reasoning {
        text: String,
    },
    Error {
        severity: String,
        message: String,
    },
}
#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    #[default]
    #[serde(skip)]
    Unspecified,
    Commentary,
    FinalAnswer,
}
#[derive(Deserialize)]
struct Counts {
    input_tokens: u64,
    output_tokens: u64,
    #[serde(default)]
    cached_input_tokens: u64,
    reasoning_output_tokens: Option<u64>,
}

// Preview is disposable. Stop at the first answer, and never display reasoning,
// unknown phases, diagnostics or tool input as assistant text.
pub(super) fn preview(emit: Sink) -> Watch {
    let mut commentary = false;
    let mut done = false;
    Watch {
        stdout: Some(Box::new(move |line| {
            if done {
                return;
            }
            let Ok(Event::Item {
                item: Item::AgentMessage { text, phase },
            }) = serde_json::from_str(line)
            else {
                return;
            };
            if text.trim().is_empty() {
                return;
            }
            match phase {
                Phase::Commentary => {
                    commentary = true;
                    emit(Delta::Progress(&text));
                }
                Phase::Unspecified if commentary => done = true,
                Phase::Unspecified | Phase::FinalAnswer => {
                    done = true;
                    emit(Delta::Text(&text));
                }
            }
        })),
        stderr: None,
    }
}

// A second, loose decode may explain a rejected frame, never accept one. Do not
// include provider-controlled strings or serde errors in persisted notices.
fn invalid_frame(line: &str) -> &'static str {
    let frame = match serde_json::from_str::<Value>(line) {
        Ok(frame) => frame,
        Err(e) if e.is_eof() && !line.trim().is_empty() => return "Incomplete JSON frame",
        Err(_) => return "Malformed JSON frame",
    };
    let item = &frame["item"];
    match frame["type"].as_str() {
        Some("thread.started") => "Invalid thread identifier",
        Some("turn.failed" | "error") => "The CLI reported a failed turn",
        Some("turn.completed") if frame["usage"].is_null() => "Missing token usage",
        Some("turn.completed") => "Invalid token usage or completion frame",
        Some("item.started" | "item.updated" | "item.completed") => match item["type"].as_str() {
            Some("agent_message")
                if item.get("phase").is_some_and(|phase| {
                    !matches!(phase.as_str(), Some("commentary" | "final_answer"))
                }) =>
            {
                "Unsupported message phase. Check the Codex CLI version"
            }
            Some("agent_message") => "Invalid assistant message",
            Some("reasoning") => "Invalid reasoning event",
            Some("error") => "Invalid CLI diagnostic",
            Some(
                "command_execution" | "file_change" | "mcp_tool_call" | "web_search"
                | "collab_tool_call" | "tool_call" | "dynamic_tool_call",
            ) => "Unexpected native tool event. Codex tools must remain disabled",
            _ => "Unsupported item type. Check the Codex CLI version",
        },
        Some(_) => "Unsupported event type. Check the Codex CLI version",
        None => "Missing or invalid event type",
    }
}

fn parse(text: &str, model: &str) -> Result<Completion, String> {
    let fail = |reason: &str| format!("Codex: {reason}. No command was approved.");
    if text.ends_with("\n[output truncated]") {
        return Err(fail("The reply exceeded the 1 MiB capture limit"));
    }
    if text.contains('\u{fffd}') {
        return Err(fail("Invalid or replaced UTF-8 in the reply"));
    }
    let mut events = text.lines().enumerate().peekable();
    let mut started = false;
    let mut commentary = false;
    let mut answer = None;
    while let Some((index, line)) = events.next() {
        let invalid = |reason: &str| fail(&format!("{reason} (event {})", index + 1));
        let event =
            serde_json::from_str::<Event>(line).map_err(|_| invalid(invalid_frame(line)))?;
        match event {
            Event::Thread { thread_id } if index == 0 && !thread_id.trim().is_empty() => (),
            Event::Thread { .. } => return Err(invalid("Empty or repeated thread identifier")),
            _ if index == 0 => return Err(invalid("Expected thread.started first")),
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
            Event::Item {
                item: Item::Error { .. },
            } => return Err(invalid("Unexpected CLI warning or error")),
            Event::Start if !started => started = true,
            Event::Start => return Err(invalid("Repeated turn.started")),
            _ if !started => return Err(invalid("Expected turn.started before turn content")),
            Event::Item {
                item: Item::Reasoning { text },
            } => {
                if answer.is_some() || text.trim().is_empty() {
                    return Err(invalid("Empty or out-of-order reasoning event"));
                }
            }
            Event::Item {
                item: Item::AgentMessage { text, phase },
            } => {
                if answer.is_some() {
                    return Err(invalid("Another message followed the final answer"));
                }
                if text.trim().is_empty() {
                    return Err(invalid("Empty assistant message"));
                }
                match phase {
                    Phase::Commentary => commentary = true,
                    Phase::FinalAnswer => answer = Some(text),
                    // Older streams have a single untagged message, never a mix.
                    Phase::Unspecified if !commentary => answer = Some(text),
                    Phase::Unspecified => {
                        return Err(invalid("Missing final_answer phase after commentary"));
                    }
                }
            }
            Event::End { usage } => {
                if events.peek().is_some() {
                    return Err(invalid("Additional data followed turn.completed"));
                }
                return Ok(Completion {
                    intent: Intent::Bridge,
                    review_call: None,
                    native_call: None,
                    kind: "result".into(),
                    subtype: "success".into(),
                    is_error: false,
                    stop_reason: Some("end_turn".into()),
                    result: answer
                        .ok_or_else(|| invalid("Turn completed without a final answer"))?,
                    usage: Usage::inclusive(
                        usage.input_tokens,
                        usage.output_tokens,
                        usage.cached_input_tokens,
                        usage.reasoning_output_tokens,
                    )
                    .map_err(|_| invalid("Inconsistent token usage"))?,
                    total_cost_usd: None,
                    model_usage: None,
                    limits: Vec::new(),
                });
            }
        }
    }
    Err(fail(if text.is_empty() {
        "The CLI returned no events"
    } else if !started {
        "The stream ended before turn.started"
    } else {
        "The stream ended before turn.completed"
    }))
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
    fn messages(items: &[(&str, &str)]) -> String {
        let events = items
            .iter()
            .enumerate()
            .map(|(i, (phase, text))| {
                let mut item =
                    json!({"id":format!("item_{}", i+1), "type":"agent_message", "text":text});
                if !phase.is_empty() {
                    item["phase"] = json!(phase);
                }
                json!({"type":"item.completed", "item":item}).to_string()
            })
            .collect::<Vec<_>>()
            .join("\n");
        FRAME.replace(FRAME.lines().nth(3).unwrap(), &events)
    }

    #[test]
    fn codex_commentary_is_preview_only_and_final_proposal_still_needs_review() {
        use crate::agent::{Reply, Session};
        let proposal = r#"{"molt":"shell","command":"cat AGENTS.md && cat docs/implementation.md","timeout_s":60}"#;
        let frame = messages(&[
            ("commentary", "Checking first."),
            ("final_answer", proposal),
        ]);
        let (tx, rx) = std::sync::mpsc::channel();
        let sink: Sink = std::sync::Arc::new(move |event| {
            let part = match event {
                Delta::Progress(text) => ("progress", text.to_owned()),
                Delta::Text(text) => ("answer", text.to_owned()),
                _ => panic!("unexpected shell output"),
            };
            tx.send(part).unwrap();
        });
        let mut preview = watch(Provider::OpenAI, Some(sink)).stdout.unwrap();
        for line in frame.lines() {
            preview(line);
        }
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            [
                ("progress", "Checking first.".to_owned()),
                ("answer", proposal.to_owned())
            ]
        );

        let tmp = tempfile::tempdir().unwrap();
        let mut session = Session::new(tmp.path().to_owned());
        session.model = Model::new(Provider::OpenAI).with_id("gpt-6.3-astra");
        session.submit("fixture".into(), None);
        let reply = parse(&frame, &session.model.id).unwrap();
        assert_eq!(reply.result, proposal);
        assert_eq!(reply.usage.output_tokens, 2);
        assert!(session.receive(Ok(Reply::Model(reply))).is_none());
        let pending = session.review().unwrap();
        assert_eq!(
            pending.command,
            "cat AGENTS.md && cat docs/implementation.md"
        );
        let call = pending.call;
        session.end("Command denied.".into());
        assert!(session.approve(call).is_none());
        assert!(
            session
                .history
                .iter()
                .all(|e| !e.text.contains("Checking first."))
        );

        let text = messages(&[
            ("commentary", proposal),
            ("commentary", "Still checking."),
            ("final_answer", "Done."),
        ]);
        let answer = parse(&text, &session.model.id).unwrap();
        assert_eq!(answer.result, "Done.");
    }

    #[test]
    fn codex_rejects_missing_ambiguous_or_out_of_order_finals() {
        let progress = ("commentary", "Checking.");
        let answer = ("final_answer", "Done.");
        let legacy = ("", "Untagged.");
        let valid = messages(&[progress, answer]);
        for bad in [
            messages(&[progress]),
            messages(&[progress, ("final_answer", " ")]),
            messages(&[answer, progress]),
            messages(&[answer, answer]),
            messages(&[legacy, legacy]),
            messages(&[legacy, answer]),
            messages(&[progress, legacy]),
            messages(&[("unknown", "No.")]),
            valid.replace("turn.completed", "turn.failed"),
            valid.replacen("agent_message", "command_execution", 1),
            valid.lines().take(5).collect::<Vec<_>>().join("\n"),
        ] {
            assert!(parse(&bad, "gpt-6.3-astra").is_err(), "{bad}");
        }
    }
    #[test]
    fn protocol_errors_identify_the_failure_without_echoing_data() {
        let message = FRAME.lines().nth(3).unwrap();
        let terminal = FRAME.lines().last().unwrap();
        for (frame, expected) in [
            (
                FRAME.replace(message, "private"),
                "Malformed JSON frame (event 4)",
            ),
            (
                FRAME.replace(message, r#"{"private":"#),
                "Incomplete JSON frame",
            ),
            (
                messages(&[("private", "private")]),
                "Unsupported message phase",
            ),
            (
                FRAME.replace("agent_message", "command_execution"),
                "Unexpected native tool",
            ),
            (
                FRAME.replace(
                    message,
                    r#"{"type":"item.started","item":{"type":"mcp_tool_call","input":"private"}}"#,
                ),
                "Unexpected native tool",
            ),
            (FRAME.replace("usage", "private"), "Missing token usage"),
            (
                FRAME.replace("input_tokens", "private"),
                "Invalid token usage",
            ),
            (
                FRAME.replace("cached_input_tokens\":0", "cached_input_tokens\":99"),
                "Inconsistent token usage",
            ),
            (FRAME.replace(terminal, ""), "Malformed JSON frame"),
            (
                FRAME.split_once(terminal).unwrap().0.to_owned(),
                "ended before turn.completed",
            ),
            (
                FRAME.replace(terminal, r#"{"type":"turn.failed","message":"private"}"#),
                "failed turn",
            ),
            (
                format!("{FRAME}\n[output truncated]"),
                "1 MiB capture limit",
            ),
            (format!("{FRAME}private"), "Additional data"),
            (
                messages(&[("commentary", "private")]),
                "without a final answer",
            ),
            (
                messages(&[("final_answer", "private"), ("final_answer", "private")]),
                "followed the final answer",
            ),
        ] {
            let error = parse(&frame, "test").expect_err("invalid turn");
            assert!(error.contains(expected), "expected {expected}: {error}");
            assert!(error.ends_with("No command was approved."));
            assert!(!error.contains("private"));
        }
    }

    #[test]
    fn preview_does_not_relabel_unknown_or_private_items_as_progress() {
        let sink: Sink = std::sync::Arc::new(|_| panic!("unexpected preview"));
        for frame in [
            messages(&[("unknown", "private")]),
            FRAME.replace("agent_message", "reasoning"),
            FRAME.replace("agent_message", "command_execution"),
        ] {
            let mut observe = preview(sink.clone()).stdout.unwrap();
            for line in frame.lines() {
                observe(line);
            }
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
