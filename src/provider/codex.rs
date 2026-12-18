//! ChatGPT via the native Codex CLI. Never open the selected project as a Codex workspace.
use super::*;

const LOGIN_STORE: &str = "cli_auth_credentials_store=\"file\"";

fn child(cli: &Path, root: &Path) -> Command {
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

pub(super) fn ask(model: &Model, bytes: Vec<u8>, stop: &AtomicBool) -> Result<Completion, String> {
    let cli = executable("codex")?;
    let dir = tempfile::tempdir().map_err(|e| format!("Codex temporary workspace: {e}"))?;
    let mut login = child(&cli, dir.path());
    // Match --ignore-user-config on exec: never check a keyring profile and then run a different file-backed login.
    login.args(["login", "status", "-c", LOGIN_STORE]);
    let status = capture(login, None, 8192, Duration::from_secs(10), stop)
        .map_err(|e| format!("Codex login check: {e}"))?;
    // Don't echo login output: other auth modes can include partial credentials.
    if !status.status.success() || !chatgpt(&status.stdout, &status.stderr) {
        return Err(Provider::OpenAI.instructions().into());
    }
    run(child(&cli, dir.path()), model, bytes, stop)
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
    bytes: Vec<u8>,
    stop: &AtomicBool,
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
        .arg(format!("developer_instructions={}", json!(PROMPT)));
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
    ] {
        cmd.args(["--disable", feature]);
    }
    cmd.arg("-");
    let out = capture(cmd, Some(bytes), 1_048_576, Duration::from_secs(300), stop)
        .map_err(|e| format!("Codex: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "Codex failed ({}). Check `codex login status`, model access and CLI version. No retry was made.",
            out.status
        ));
    }
    parse(&out.stdout)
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
}

fn parse(text: &str) -> Result<Completion, String> {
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
            // Current Codex reports our disabled execution host as a startup warning.
            Event::Item {
                item: Item::Error { severity, message },
            } if !started
                && severity == "warning"
                && message.starts_with(
                    "Code Mode is unavailable because code-mode host is disabled.",
                ) => {}
            Event::Start if !started => started = true,
            Event::Item {
                item: Item::Reasoning { text },
            } if started && answer.is_none() && !text.is_empty() => (),
            Event::Item {
                item: Item::AgentMessage { text },
            } if started && answer.is_none() && !text.trim().is_empty() => answer = Some(text),
            Event::End { usage } if started && events.next().is_none() => {
                return Ok(Completion {
                    kind: "result".into(),
                    subtype: "success".into(),
                    is_error: false,
                    stop_reason: Some("end_turn".into()),
                    result: answer.ok_or(invalid)?,
                    usage: Usage {
                        input_tokens: usage.input_tokens,
                        output_tokens: usage.output_tokens,
                        ..Default::default()
                    },
                    total_cost_usd: None,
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
    #[test]
    fn accepts_only_complete_chatgpt_turns() {
        assert!(chatgpt("", "Logged in using ChatGPT\n"));
        assert!(!chatgpt("API key configured", "Logged in using ChatGPT"));
        assert!(!chatgpt("", "Not logged in"));
        let reply = parse(FRAME).unwrap();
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
            assert!(parse(&bad).is_err(), "{bad}");
        }
    }
    #[cfg(unix)]
    #[test]
    fn offline_exec_protects_shell_and_passes_model_on_argv_only() {
        for code in ["0", "1"] {
            let mut cmd = Command::new("/bin/bash");
            cmd.env_remove("BASH_ENV").env("FRAME", FRAME).args([
                "--noprofile",
                "--norc",
                "-c",
                include_str!("../../tests/codex-fixture.sh"),
                code,
            ]);
            let reply = run(
                cmd,
                &Model::new(Provider::OpenAI),
                b"offline task".to_vec(),
                &AtomicBool::new(false),
            );
            assert_eq!(reply.is_ok(), code == "0");
        }
    }
}
