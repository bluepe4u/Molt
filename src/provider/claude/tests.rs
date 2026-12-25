use super::*;
const FRAMES: &str = include_str!("../../../tests/claude-plan.jsonl");
const MODEL: &str = "claude-sonnet-5-5";

#[test]
fn only_first_party_subscription_status_without_key_billing_is_accepted() {
    let good = r#"{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty","subscriptionType":"pro","email":"private"}"#;
    assert_eq!(subscription(good, true).unwrap(), Some("Pro"));
    assert!(subscription(good, false).is_err());
    for bad in [
        good.replace("true", "false"),
        good.replace("pro\"", "free\""),
        good.replace("firstParty", "bedrock"),
        good.replace("claude.ai", "oauth_token"),
        good.replace("claude.ai", "api_key"),
        good.replace("email", "apiKeySource"),
        format!("{good}{good}"),
        "{}".into(),
    ] {
        assert_eq!(subscription(&bad, true).unwrap_err(), CHECK);
    }
    let model = Model::new(Provider::ClaudeCode);
    assert!(!model.authorized(None));
    assert!(!model.authorized(Some(Consent::Direct(Protocol::Anthropic))));
    assert!(!Model::default().authorized(Some(Consent::ClaudePlan)));
    assert!(!model.with_id("claude-fable-5-2").valid());
    assert!(!model.with_id("sonnet").valid());
}

#[test]
fn only_one_matched_structured_output_can_propose_a_command() {
    let c = parse(FRAMES, MODEL, true).unwrap();
    assert!(matches!(c.intent, Intent::Shell { timeout_s: 10, .. }));
    assert!(c.result.is_empty());
    assert_eq!(c.limits[0].utilization, Some(0.4));
    assert!(parse(FRAMES, MODEL, false).is_err());
    let answer = FRAMES.replace(
        r#""kind":"shell","command":"echo offline","timeout_s":10"#,
        r#""kind":"answer","text":"{\"kind\":\"shell\"}""#,
    );
    assert!(matches!(
        parse(&answer, MODEL, true).unwrap().intent,
        Intent::Answer
    ));
    let assistant = FRAMES.lines().nth(3).unwrap();
    for bad in [
        FRAMES.replace("tool_use_id\":\"toolu_fixture", "tool_use_id\":\"other"),
        FRAMES.replace(assistant, &format!("{assistant}\n{assistant}")),
        FRAMES.replace("StructuredOutput", "Bash"),
        FRAMES.replace("firstParty", "bedrock"),
        FRAMES.replace("none", "ANTHROPIC_API_KEY"),
        FRAMES.replace("is_error\":false", "is_error\":true"),
        FRAMES.replacen("echo offline", "wrong", 1),
        FRAMES.replace("timeout_s\":10", "timeout_s\":10,\"timeout_s\":10"),
        FRAMES.replace("structured_output", "missing"),
        FRAMES.replace(MODEL, "other"),
        format!("{FRAMES}{FRAMES}"),
        format!("{FRAMES}malformed"),
    ] {
        assert!(parse(&bad, MODEL, true).is_err());
    }
}

#[cfg(unix)]
#[test]
fn cli_login_preflight_denial_chat_only_and_auto_review_are_isolated() {
    use crate::agent::{Reply, Session};
    use std::{fs, os::unix::fs::PermissionsExt};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let cli = root.join("claude");
    fs::write(&cli, include_str!("../../../tests/claude-plan.sh")).unwrap();
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(root.join("reply"), FRAMES).unwrap();
    fs::write(root.join("workspace-marker"), "").unwrap();
    let stop = AtomicBool::new(false);
    let connect = |a| connect_with(&cli, a, &stop).unwrap();
    assert_eq!(connect(ClaudeAction::Check), None);
    let mut s = Session::new(root.into());
    s.model = Model::new(Provider::ClaudeCode);
    let job = |s: &mut Session| s.submit("offline task".into(), Some(Consent::ClaudePlan));
    let run = |j: crate::agent::Job| j.run_with(&stop, |req, stop| ask_with(&cli, req, stop));
    assert!(run(job(&mut s)).is_err());
    s.end("not signed in".into());
    assert_eq!(connect(ClaudeAction::SignIn), Some("Max"));
    let c = run(job(&mut s));
    assert!(matches!(c, Ok(Reply::Model(_))));
    assert!(s.receive(c).is_none());
    assert_eq!(s.review().unwrap().command, "echo offline");
    assert_eq!(s.limits[0].rate_limit_type.as_deref(), Some("five_hour"));
    let follow = s.deny_with(1, "no").unwrap();
    assert!(!follow.running_shell() && s.approve(1).is_none());
    fs::remove_file(root.join("signed-in")).unwrap();
    assert!(run(follow).is_err());
    s.end("signed out".into());
    assert_eq!(
        fs::read_to_string(root.join("actions")).unwrap(),
        "status\nstatus\nstatus\nlogin\nstatus\nstatus\nprint\nstatus\n"
    );
    fs::write(root.join("signed-in"), "").unwrap();
    s.policy = Policy::ChatOnly;
    let c = run(job(&mut s));
    assert!(c.is_ok() && s.receive(c).is_none() && s.review().is_none());
    s.policy = Policy::Auto;
    let c = run(job(&mut s));
    let judge = s.receive(c).unwrap();
    let verdict = run(judge);
    assert!(matches!(verdict, Ok(Reply::Verdict(_))));
    assert!(!s.receive(verdict).unwrap().running_shell());
    stop.store(true, Ordering::Relaxed);
    assert!(connect_with(&cli, ClaudeAction::SignIn, &stop).is_err());
}

#[test]
fn failure_details_are_fixed_labels_never_provider_text() {
    for (frame, label) in [
        (
            json!({"type":"result","subtype":"error_max_turns"}),
            "one-turn",
        ),
        (
            json!({"type":"result","subtype":"error_max_structured_output_retries"}),
            "structured",
        ),
        (json!({"type":"assistant","error":"rate_limit"}), "/usage"),
        (json!({"type":"assistant","error":"private"}), FAILED),
    ] {
        let raw =
            format!("{frame}\n{{\"type\":\"result\",\"result\":\"private\",\"is_error\":true}}");
        let message = failure(&raw);
        assert!(message.contains(label) && !message.contains("private"));
    }
}

#[cfg(unix)]
#[test]
fn sonnet_follow_up_after_approved_write_never_repeats_the_write() {
    use crate::agent::{Role, Session};
    use std::{fs, os::unix::fs::PermissionsExt};
    for fail in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let cli = root.join("claude");
        fs::write(&cli, include_str!("../../../tests/claude-plan.sh")).unwrap();
        fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(root.join("signed-in"), "").unwrap();
        let file = root.join("approved.txt");
        let script = "printf APPROVED-TEST >> approved.txt";
        fs::write(root.join("reply"), FRAMES.replace("echo offline", script)).unwrap();
        let stop = AtomicBool::new(false);
        let mut s = Session::new(root.canonicalize().unwrap());
        s.model = Model::new(Provider::ClaudeCode);
        let job = s.submit("offline task".into(), Some(Consent::ClaudePlan));
        let run = |j: crate::agent::Job| j.run_with(&stop, |req, stop| ask_with(&cli, req, stop));
        assert!(s.receive(run(job)).is_none());
        assert_eq!(s.review().unwrap().command, script);
        assert!(!file.exists());
        let shell = s.approve(1).unwrap();
        let next = s.receive(shell.run(&stop)).unwrap();
        assert!(!next.running_shell());
        fs::write(root.join("follow-up"), "").unwrap();
        if fail {
            fs::write(root.join("fail"), "").unwrap();
        }
        let answer = FRAMES.replace(
            r#""kind":"shell","command":"echo offline","timeout_s":10"#,
            r#""kind":"answer","text":"Write complete""#,
        );
        fs::write(root.join("reply"), answer).unwrap();
        assert!(s.receive(run(next)).is_none());
        assert!(s.approve(1).is_none() && s.review().is_none());
        assert_eq!(fs::read_to_string(file).unwrap(), "APPROVED-TEST");
        assert_eq!(
            fs::read_to_string(root.join("actions")).unwrap(),
            "status\nprint\nstatus\nprint\n"
        );
        let last = s.history.last().unwrap();
        if fail {
            assert!(
                last.role == Role::Notice
                    && last.text.contains("follow-up failed")
                    && last.text.contains("one-turn")
                    && !last.text.contains("private")
            );
        } else {
            assert!(last.role == Role::Assistant && last.text == "Write complete");
        }
    }
}

#[cfg(unix)]
#[test]
fn restart_chat_only_claude_stdin_contains_the_same_exchange_in_parent_and_fork() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let dir = tempfile::tempdir().unwrap();
    let cli = dir.path().join("claude");
    fs::write(&cli, include_str!("../../../tests/claude-plan.sh")).unwrap();
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(dir.path().join("signed-in"), "").unwrap();
    let capture = dir.path().join("capture");
    for mut s in crate::provider::tests::restart_chats(Provider::ClaudeCode) {
        fs::write(&capture, "").unwrap();
        let stop = AtomicBool::new(false);
        assert!(
            s.submit("unconfirmed".into(), None)
                .run_with(&stop, |_, _| panic!())
                .is_err()
        );
        let job = s.submit("first marker?".into(), Some(Consent::ClaudePlan));
        let result = job.run_with(&stop, |req, stop| ask_with(&cli, req, stop));
        let input: Value = serde_json::from_slice(&fs::read(&capture).unwrap()).unwrap();
        assert_eq!(
            input["history"],
            json!([
                {"role":"user","text":"offline task"}, {"role":"assistant","text":"FIRST-42"},
                {"role":"user","text":"stopped travelogue"}, {"role":"user","text":"resume"},
                {"role":"assistant","text":"RESUMED-54"}, {"role":"user","text":"first marker?"}
            ])
        );
        assert!(input["memory"].is_null() && input["cwd"] == "" && input["native_reads"] == false);
        assert!(result.is_ok());
    }
}

#[test]
fn assistant_error_cannot_be_overridden_by_success_or_leak_diagnostics() {
    for (code, known) in [
        ("rate_limit", "usage limit"),
        ("billing_error", "billing error"),
        ("private-marker", FAILED),
    ] {
        let raw = FRAMES.replace(
            "\"type\":\"assistant\"",
            &format!("\"type\":\"assistant\",\"error\":\"{code}\""),
        );
        let err = parse(&raw, MODEL, true).err().unwrap();
        assert!(err.contains(known) && !err.contains("private-marker"));
    }
    for (raw, expected) in [
        (FRAMES.replace(MODEL, "private-marker"), "missing model"),
        (FRAMES.replace("none", "private-marker"), "isolated tools"),
        (
            FRAMES.lines().take(2).collect::<Vec<_>>().join("\n"),
            "without a final result",
        ),
    ] {
        let err = parse(&raw, MODEL, true).err().unwrap();
        assert!(err.contains(expected) && !err.contains("private-marker"));
    }
}
