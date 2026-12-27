use super::*;
const FRAMES: &str = include_str!("../../../tests/claude-plan.jsonl");
const MODEL: &str = "claude-sonnet-5-5";

const GATEWAY: Gateway = Gateway {
    protocol: Protocol::Anthropic,
    port: 8181,
};

#[test]
fn claude_5_6_pins_and_profiles_support_five_efforts_and_cannot_turn_thinking_off() {
    let levels = ["low", "medium", "high", "xhigh", "max"];
    for (id, label) in [
        ("claude-sonnet-5-6", "Claude Sonnet 5.6"),
        ("claude-opus-5-6", "Claude Opus 5.6"),
    ] {
        let plan = Model::new(Provider::ClaudeCode).with_id(id);
        let direct = Protocol::Anthropic.direct(id).unwrap();
        assert_eq!(plan.label(), label);
        assert_eq!(plan.efforts(), levels);
        assert!(!plan.authorized(Some(Consent::Direct(Protocol::Anthropic))));
        assert!(!direct.authorized(Some(Consent::ClaudePlan)));
        for (mut model, consent) in [
            (plan, Consent::ClaudePlan),
            (direct, Consent::Direct(Protocol::Anthropic)),
            (GATEWAY.model(id).unwrap(), Consent::Api(GATEWAY)),
        ] {
            assert_eq!(model.id, id);
            assert!(!model.provider.older(id));
            assert!(model.valid() && model.authorized(Some(consent)));
            assert!(!model.authorized(None));
            assert_eq!(model.context_window(), Some(1_000_000));
            if model.provider.protocol().is_some() {
                assert_eq!(model.label(), id);
                assert_eq!(model.profile().unwrap().output, 128_000);
                assert_eq!(
                    model.efforts(),
                    ["auto", "low", "medium", "high", "xhigh", "max"]
                );
            }
            for level in levels {
                model.effort = level.into();
                assert!(model.valid(), "{id} at {level}");
            }
            model.effort = "none".into();
            assert!(!model.valid());
        }
    }
}

#[test]
fn claude_5_6_long_context_estimates_include_cache_reads_and_writes() {
    let mut reply = Completion::answer("offline".into()).unwrap();
    reply.usage = Usage {
        input_tokens: 300_000,
        cache_read_input_tokens: 20_000,
        cache_creation_input_tokens: 10_000,
        output_tokens: 4_000,
        ..Default::default()
    };
    for (id, usd) in [("claude-sonnet-5-6", 0.667), ("claude-opus-5-6", 1.334)] {
        let plan = Model::new(Provider::ClaudeCode).with_id(id);
        assert_eq!(plan.estimate(&reply.usage), None);
        assert_eq!(reply.equivalent(&plan), Some(usd));
        for model in [
            Protocol::Anthropic.direct(id).unwrap(),
            GATEWAY.model(id).unwrap(),
        ] {
            assert_eq!(model.estimate(&reply.usage), Some(usd));
        }
    }
}

#[test]
fn earlier_claude_5_5_choices_survive_restore_and_defaults_stay_pinned() {
    use crate::agent::Session;

    assert_eq!(Model::new(Provider::ClaudeCode).id, "claude-sonnet-5-5");
    for provider in [
        Provider::ClaudeCode,
        Provider::Direct(Protocol::Anthropic),
        Provider::Api(GATEWAY),
    ] {
        let reviewer = provider.reviewer(None).unwrap();
        assert_eq!(reviewer.provider, provider);
        assert_eq!(reviewer.id, "claude-haiku-5-5");
        for id in ["claude-sonnet-5-5", "claude-opus-5-5"] {
            assert_eq!(provider.older(id), provider == Provider::ClaudeCode);
            let mut chat = Session::new(PathBuf::new());
            chat.model = Model::new(provider).with_id(id);
            chat.model.effort = "xhigh".into();
            assert!(chat.model.valid());
            let saved = serde_json::to_vec(&chat).unwrap();
            let mut restored: Session = serde_json::from_slice(&saved).unwrap();
            restored.restored().unwrap();
            assert_eq!(restored.model, chat.model);
            assert_eq!(restored.model.id, id);
        }
    }
}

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
        r#"[true,"claude.ai","firstParty","max",null]"#.into(),
        r#"[false,"none",null,null,null]"#.into(),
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
fn repeated_keys_in_any_claude_frame_end_the_turn() {
    use crate::agent::{Reply, Session};
    let mut s = Session::new(std::env::temp_dir());
    s.model = Model::new(Provider::ClaudeCode).with_id(MODEL);
    s.submit("task".into(), Some(Consent::ClaudePlan));
    assert!(
        s.receive(parse(FRAMES, MODEL, true).map(Reply::Model))
            .is_none()
    );
    assert_eq!(s.review().unwrap().command, "echo offline");

    let (before, result) = FRAMES.trim_end().rsplit_once('\n').unwrap();
    let command = r#""command":"echo offline""#;
    assert_eq!(before.matches(command).count(), 1);
    assert_eq!(result.matches(command).count(), 1);
    // Keep the last values equal so comparing input and structured_output
    // after parsing into a Value would miss the ambiguity.
    for first in [command, r#""command":"other""#] {
        let duplicate = format!("{first},{command}");
        let duplicate = duplicate.as_str();
        for (input, output) in [
            (duplicate, command),
            (command, duplicate),
            (duplicate, duplicate),
        ] {
            let bad = format!(
                "{}\n{}",
                before.replace(command, input),
                result.replace(command, output)
            );
            assert_eq!(parse(&bad, MODEL, true).unwrap_err(), INVALID, "{bad}");
        }
    }
    for key in ["subtype", "utilization", "tool_use_id", "provider"] {
        let field = format!(r#""{key}":"#);
        let bad = FRAMES.replacen(&field, &format!("{field}null,{field}"), 1);
        assert_ne!(bad, FRAMES);
        assert_eq!(parse(&bad, MODEL, true).unwrap_err(), INVALID, "{key}");
    }
}

#[test]
fn positional_arrays_cannot_supply_a_decision_or_usage() {
    // Change both copies so equality with the helper input still holds.
    let decision = r#"{"kind":"shell","command":"echo offline","timeout_s":10}"#;
    let usage = r#"{"input_tokens":4,"output_tokens":5}"#;
    assert_eq!(FRAMES.matches(decision).count(), 2);
    assert_eq!(FRAMES.matches(usage).count(), 1);
    for bad in [
        FRAMES.replace(decision, r#"["shell","echo offline",10]"#),
        FRAMES.replace(usage, "[null,4,0,0,5]"),
    ] {
        assert_eq!(parse(&bad, MODEL, true).unwrap_err(), INVALID);
    }
}

#[test]
fn positional_rate_limit_info_is_ignored_without_losing_the_reply() {
    let info = r#"{"status":"allowed","rateLimitType":"five_hour","utilization":0.4}"#;
    let bad = FRAMES.replace(info, r#"["allowed","five_hour",0.4,null,0]"#);
    assert_ne!(bad, FRAMES);
    let reply = parse(&bad, MODEL, true).unwrap();
    assert!(reply.limits.is_empty());
    assert!(matches!(
        reply.intent,
        Intent::Shell { command, timeout_s: 10 } if command == "echo offline"
    ));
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
