//! Full access is a host choice, never a property of text or a saved chat.
use molt::agent::{Completion, Job, Limits, Policy, Reply, Role, Session};
use std::sync::atomic::AtomicBool;

fn fixture() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(dir.path().canonicalize().unwrap());
    s.policy = Policy::FullAccess;
    (dir, s)
}
fn propose(job: Job, command: &str) -> Result<Reply, String> {
    job.run_with(&AtomicBool::new(false), |req, _| {
        assert!(req.review.is_none() && !req.input.native_reads);
        assert_eq!(req.input.mode, "Full access");
        Ok(Completion::shell(command.into(), 10))
    })
}

#[test]
fn unattended_turn_runs_even_flagged_commands_in_a_plain_folder() {
    let (dir, mut s) = fixture();
    let marker = dir.path().join("marker.txt");
    let stop = AtomicBool::new(false);
    let mut ask = s.submit_with_reads("create and remove a disposable file".into(), None, true);
    #[cfg(unix)]
    let delete = "rm marker.txt";
    #[cfg(windows)]
    let delete = "Remove-Item marker.txt";
    for (command, written) in [("echo fixture > marker.txt", true), (delete, false)] {
        let run = s.receive(propose(ask, command)).unwrap();
        assert!(run.running_shell() && !s.judging() && s.review().is_none());
        assert_eq!(s.history.last().unwrap().text, command);
        ask = s.receive(run.run(&stop)).unwrap();
        assert_eq!(marker.exists(), written);
        assert!(s.history.last().unwrap().role == Role::Output);
    }
    let answer = ask.run_with(&stop, |req, _| {
        assert_eq!(req.input.calls_left, 197);
        assert_eq!(req.input.history[3].text, delete);
        Completion::answer("done".into())
    });
    assert!(s.receive(answer).is_none());
    assert_eq!(s.meter.details.review_calls, 0);
    assert_eq!(s.policy, Policy::FullAccess);
    assert_eq!(s.fork().unwrap().policy, Policy::Manual);
    assert!(!dir.path().join(".git").exists());
}

#[test]
fn only_the_outstanding_live_inference_can_launch() {
    let (_dir, mut s) = fixture();
    let (_other_dir, mut other) = fixture();
    let command = "echo hello";
    let old = s.submit("first".into(), None);
    let saved = serde_json::to_value(&s).unwrap();
    assert_eq!(saved["policy"], "Ask");
    assert!(saved.get("full_access_call").is_none());
    assert_eq!(
        serde_json::from_str::<Policy>(r#""FullAccess""#).unwrap(),
        Policy::Manual
    );
    let mut restored: Session = serde_json::from_value(saved).unwrap();
    restored.restored().unwrap();
    assert_eq!(restored.policy, Policy::Manual);
    s.end("Stopped".into());
    s.submit("second".into(), None);
    assert!(s.receive(propose(old, command)).is_none());
    s.submit("third".into(), None);
    assert!(
        s.receive(propose(other.submit("other".into(), None), command))
            .is_none()
    );
    s.submit("fourth".into(), None);
    assert!(
        s.receive(Ok(Reply::Model(Completion::shell(command.into(), 10))))
            .is_none()
    );
    let job = s.submit("fifth".into(), None);
    s.policy = Policy::Manual;
    assert!(s.receive(propose(job, command)).is_none());
    assert!(!s.history.iter().any(|e| e.role == Role::Command));
}

#[test]
fn cancellation_invalid_proposals_writer_exclusion_and_budgets_still_apply() {
    let (dir, mut s) = fixture();
    let command = "echo no > marker.txt";
    let job = s.submit("task".into(), None);
    assert!(s.receive_with_writer(propose(job, command), true).is_none());
    assert!(s.history.last().unwrap().text.contains("Folder busy"));
    let job = s.submit("task".into(), None);
    let next = s.receive(propose(job, "echo \u{202e}bad")).unwrap();
    assert!(!next.running_shell());
    assert!(s.history.last().unwrap().text.contains("U+202E"));
    let job = s.submit_with_limits(
        "task".into(),
        "",
        None,
        false,
        Limits {
            max_calls: 1,
            ..Limits::default()
        },
    );
    assert!(s.receive(propose(job, command)).is_none());
    assert!(s.history.last().unwrap().text.contains("Step limit"));
    let job = s.submit("task".into(), None);
    let run = s.receive(propose(job, command)).unwrap();
    assert!(s.receive(run.run(&AtomicBool::new(true))).is_none());
    assert!(s.review().is_none() && !dir.path().join("marker.txt").exists());
}
