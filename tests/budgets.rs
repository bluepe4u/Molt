//! Offline public harness tests: a limit is never permission to execute.
use molt::{
    agent::{Completion, Delta, Limits, Policy, Role, Session},
    provider::{Consent, Gateway, Model, Protocol, Provider},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

#[test]
fn defaults_follow_exact_catalog_ids_and_routes() {
    let defaults: Limits = serde_json::from_str("{}").unwrap();
    assert_eq!(defaults, Limits::default());
    assert_eq!(defaults.max_calls, 32);
    assert_eq!(defaults.max_usd, None);
    assert_eq!(defaults.command_timeout_max_s, 86_400);
    assert_eq!(defaults.inference_idle_s, 120);
    assert_eq!(defaults.inference_total_s, 1800);
    for protocol in Protocol::ALL {
        let gateway = Gateway {
            protocol,
            port: 1234,
        };
        for profile in protocol.profiles() {
            let bytes = profile.context as usize * 3;
            let model = protocol.direct(profile.id).unwrap();
            let limits = Limits::for_turn(&model, Policy::Manual);
            assert!(limits.valid());
            assert_eq!(limits.max_input_bytes, bytes);
            assert_eq!(
                Limits::for_turn(&gateway.model(profile.id).unwrap(), Policy::Plan),
                limits
            );
            let cli = match protocol {
                Protocol::OpenAI => Provider::OpenAI,
                Protocol::Anthropic => Provider::Claude,
                Protocol::Gemini => continue,
            };
            assert_eq!(
                Limits::for_turn(&Model::new(cli).with_id(profile.id), Policy::Manual),
                limits
            );
        }
        let custom = gateway.model("private-model").unwrap();
        assert_eq!(
            Limits::for_turn(&custom, Policy::Manual).max_input_bytes,
            2_000_000
        );
        assert_eq!(Limits::for_turn(&custom, Policy::Auto).max_calls, 200);
    }
}

#[test]
fn invalid_or_oversized_inputs_never_reach_inference() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::new(dir.path().canonicalize().unwrap());
    for limits in [
        Limits {
            max_calls: 0,
            ..Default::default()
        },
        Limits {
            max_calls: usize::MAX,
            ..Default::default()
        },
        Limits {
            max_usd: Some(f64::NAN),
            ..Default::default()
        },
        Limits {
            max_usd: Some(0.),
            ..Default::default()
        },
        Limits {
            command_timeout_max_s: 86401,
            ..Default::default()
        },
        Limits {
            inference_idle_s: 0,
            ..Default::default()
        },
        Limits {
            inference_total_s: u64::MAX,
            ..Default::default()
        },
        Limits {
            max_input_bytes: 1,
            ..Default::default()
        },
    ] {
        let job = session.submit_with_limits("task".into(), "", None, false, limits);
        let result = job.run_with(&AtomicBool::new(false), |_, _| panic!("unexpected request"));
        assert!(result.is_err());
        assert!(session.receive(result).is_none());
        assert!(session.review().is_none());
    }
    let legacy = Limits::legacy();
    let job = session.submit_with_limits("task".into(), "", None, false, legacy);
    session.receive(job.run_with(&AtomicBool::new(false), |req, _| {
        assert_eq!(req.input.command_timeout_max_s, 600);
        Ok(Completion::shell("echo forbidden".into(), 601))
    }));
    assert!(session.review().is_none());
}

#[test]
fn estimate_and_remaining_meter_are_per_message_and_frozen() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(dir.path().canonicalize().unwrap());
    s.model = Protocol::Anthropic.direct("claude-sonnet-5-5").unwrap();
    let consent = Some(Consent::Direct(Protocol::Anthropic));
    let mut caps = Limits {
        max_calls: 9,
        max_usd: Some(0.04),
        ..Default::default()
    };
    assert!(
        caps.confirmation()
            .contains("up to 9 calls, about $0.04 estimated")
    );
    let stop = AtomicBool::new(false);
    for _ in 0..2 {
        let first = s.submit_with_limits("test".into(), "", consent, false, caps);
        caps.max_calls = 99;
        caps.max_usd = None;
        let priced = || {
            let mut reply = Completion::shell("echo ignored".into(), 10);
            reply.usage.input_tokens = 10_000; // $2 per million
            Ok(reply)
        };
        let result = first.run_with(&stop, |req, _| {
            assert_eq!(req.input.calls_left, 8);
            assert_eq!(req.input.estimated_usd_left, Some(0.04));
            priced()
        });
        assert!(s.receive(result).is_none());
        let next = s.deny_with(s.review().unwrap().call, "skip").unwrap();
        let result = next.run_with(&stop, |req, _| {
            assert_eq!(req.input.calls_left, 7);
            assert_eq!(req.input.estimated_usd_left, Some(0.02));
            assert_ne!(req.limits, caps);
            caps = req.limits;
            priced()
        });
        assert!(s.receive(result).is_none());
        assert!(s.review().is_none() && !s.can_steer());
        let last = s.history.last().unwrap();
        assert!(last.role == Role::Notice && last.text.contains("$0.04 budget reached"));
        assert!(!serde_json::to_string(&s).unwrap().contains("max_usd"));
    }
    assert_eq!(s.meter.calls, 4);
}

#[test]
fn a_review_cannot_spend_past_the_limit_or_run_with_unknown_cost() {
    for cost in [Some(0.4), None] {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::new(dir.path().canonicalize().unwrap());
        s.policy = Policy::Auto;
        let stop = AtomicBool::new(false);
        let caps = Limits {
            max_usd: Some(0.5),
            ..Limits::for_turn(&s.model, s.policy)
        };
        let job = s.submit_with_limits("task".into(), "", None, false, caps);
        let judge = s
            .receive(job.run_with(&stop, |_, _| {
                let mut c = Completion::shell("echo proposed".into(), 10);
                c.total_cost_usd = Some(0.1);
                Ok(c)
            }))
            .unwrap();
        let reply = judge.run_with(&stop, |req, _| {
            assert!(req.review.is_some());
            let mut c = Completion::answer(r#"{"verdict":"allow","reason":"ok"}"#.into())?;
            c.total_cost_usd = cost;
            Ok(c)
        });
        assert!(s.receive(reply).is_none());
        assert!(s.review().is_none() && !s.judging());
        assert_eq!(s.meter.details.review_calls, 1);
        assert!(s.history.last().unwrap().text.contains("budget"));
    }
}

#[test]
fn stop_interrupts_an_approved_day_long_timeout() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(dir.path().canonicalize().unwrap());
    let job = s.submit("task".into(), None);
    #[cfg(unix)]
    let script = "echo ready; sleep 10 & wait";
    #[cfg(windows)]
    let script = "Write-Output ready; Start-Sleep 10";
    let stop = Arc::new(AtomicBool::new(false));
    let response = job.run_with(&stop, |_, _| Ok(Completion::shell(script.into(), 86_400)));
    assert!(s.receive(response).is_none());
    let proposal = s.review().unwrap();
    assert_eq!(proposal.timeout_s, 86_400);
    let run = s.approve(proposal.call).unwrap();
    let flag = stop.clone();
    let start = Instant::now();
    let result = run.run_streaming(&stop, move |part| {
        if let Delta::Stdout(text) = part
            && text.contains("ready")
        {
            flag.store(true, Ordering::Relaxed);
        }
    });
    assert!(start.elapsed() < Duration::from_secs(6));
    assert!(result.as_ref().is_err_and(|e| e.contains("Stopped")));
    assert!(s.receive(result).is_none() && s.review().is_none());
}

#[test]
fn the_last_call_can_answer_but_cannot_launch_a_review_or_read() {
    let dir = tempfile::tempdir().unwrap();
    let stop = AtomicBool::new(false);
    for policy in [Policy::Auto, Policy::Plan, Policy::Manual] {
        let mut s = Session::new(dir.path().canonicalize().unwrap());
        s.policy = policy;
        let limits = Limits {
            max_calls: 1,
            ..Default::default()
        };
        let first = s.submit_with_limits("task".into(), "", None, true, limits);
        let reply = first.run_with(&stop, |req, _| {
            assert_eq!(req.input.calls_left, 0);
            Ok(Completion::shell("pwd".into(), 10))
        });
        assert!(s.receive(reply).is_none());
        assert!(s.review().is_none() && !s.judging());
        assert_eq!(s.meter.calls, 1);
        assert!(s.history.last().unwrap().text.contains("1 call"));
        let next = s.submit_with_limits("new task".into(), "", None, false, limits);
        assert!(
            s.receive(next.run_with(&stop, |_, _| Completion::answer("done".into())))
                .is_none()
        );
        assert!(s.history.last().unwrap().role == Role::Assistant);
    }
}
