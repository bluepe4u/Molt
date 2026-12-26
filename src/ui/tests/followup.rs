use super::*;
use crate::{
    Worker,
    provider::{Consent, Protocol},
};
use std::sync::{Arc, atomic::AtomicBool, mpsc};
use std::time::Duration;

pub(super) fn worker(app: &mut Molt, shell: bool) -> mpsc::Sender<Result<Reply, String>> {
    let (tx, inbox) = mpsc::channel();
    app.workers.insert(
        app.active,
        Worker {
            mailbox: Default::default(),
            preview: Default::default(),
            handle: std::thread::spawn(|| {}),
            stop: Arc::new(AtomicBool::new(false)),
            inbox,
            shell,
            start: Instant::now(),
        },
    );
    tx
}
fn reply(text: &str) -> Result<Reply, String> {
    let body = json!({"type":"result", "subtype":"success", "is_error":false, "stop_reason":"end_turn", "result":text});
    Completion::parse(&body.to_string()).map(Reply::Model)
}

#[test]
fn background_send_hint_follows_the_egui_platform() {
    use os::OperatingSystem::{Mac, Nix, Windows};

    let (ctx, mut app) = fixture();
    for (platform, shortcut) in [
        (Mac, "⌘Enter"),
        (Windows, "Ctrl+Enter"),
        (Nix, "Ctrl+Enter"),
    ] {
        ctx.set_os(platform);
        center(
            &frame(&mut app, &ctx, vec![]),
            &format!("Enter sends · {shortcut} sends in background · Shift+Enter new line"),
        );
    }
}

#[test]
fn three_background_sends_keep_independent_reviews_and_focus() {
    let (ctx, mut app) = fixture();
    let mut sends = Vec::new();
    for task in ["first", "second", "third"] {
        let id = app.active;
        frame(&mut app, &ctx, vec![Event::Text(task.into())]);
        enter_with(&mut app, &ctx, Modifiers::COMMAND);
        assert_ne!(app.active, id);
        assert!(app.chats[&app.active].draft.is_empty() && app.session().history.is_empty());
        assert!(app.workers.get(&id).is_some_and(|w| !w.shell));
        assert_eq!(app.chats[&id].session.history[0].text, task);
        // Substitute controllable offline replies for the disabled desktop provider.
        let (tx, rx) = mpsc::channel();
        app.workers.get_mut(&id).unwrap().inbox = rx;
        sends.push((id, tx));
        frame(&mut app, &ctx, vec![]);
        assert!(ctx.memory(|m| m.has_focus(Id::new(("draft", app.active)))));
    }
    let fresh = app.active;
    for (id, tx) in sends.into_iter().rev() {
        tx.send(Ok(Reply::Model(Completion::shell(
            "echo fixture".into(),
            2,
        ))))
        .unwrap();
        app.poll(&ctx);
        assert!(matches!(
            app.chats[&id].attention(),
            Some(crate::inbox::Attention::Review)
        ));
        assert!(app.chats[&id].session.review().is_some());
        assert_eq!(app.active, fresh);
    }
    assert!(app.workers.is_empty());
}

#[test]
fn background_send_waits_for_confirmation_and_ignores_started_chats() {
    let (ctx, mut app) = fixture();
    let id = app.active;
    app.chats[0].session.model = Protocol::Anthropic.direct("fixture").unwrap();
    app.prefs.gateways.push(app.chats[0].session.model.clone());
    app.chats[0].draft = "paid task".into();
    enter_with(&mut app, &ctx, Modifiers::COMMAND);
    assert!(app.dialog == Some(Dialog::ConfirmTurn));
    frame(&mut app, &ctx, vec![key(Key::Escape, Modifiers::NONE)]);
    assert_eq!(app.chats[0].draft, "paid task");
    assert_eq!(app.active, id);
    assert!(app.workers.is_empty());
    frame(&mut app, &ctx, vec![]);
    enter_with(&mut app, &ctx, Modifiers::COMMAND);
    click(&mut app, &ctx, "Send via direct API");
    assert_ne!(app.active, id);
    assert_eq!(app.chats[&id].session.history[0].text, "paid task");
    let current = app.active;
    let chat = &mut app.chats[&current];
    chat.session.submit("previous".into(), None);
    chat.session.receive(reply("done"));
    chat.draft = "not a new chat".into();
    frame(&mut app, &ctx, vec![]);
    enter_with(&mut app, &ctx, Modifiers::COMMAND);
    assert_eq!(app.active, current);
    assert_eq!(app.chats[&current].draft, "not a new chat");
    assert!(!app.running(current));
}

#[test]
fn queued_turn_waits_for_final_answer_in_its_own_chat() {
    let (ctx, mut app) = fixture();
    let id = app.active;
    app.chats[0].session.submit("request".into(), None);
    let tx = worker(&mut app, false);
    app.chats[0].draft = "next turn".into();
    press_enter(&mut app, &ctx);
    assert_eq!(app.chats[0].queued.as_deref(), Some("next turn"));
    assert!(
        !serde_json::to_string(&app.snapshot())
            .unwrap()
            .contains("next turn")
    );
    tx.send(Ok(Reply::Model(Completion::shell(
        "echo fixture".into(),
        2,
    ))))
    .unwrap();
    app.poll(&ctx);
    assert!(app.session().review().is_some());
    assert_eq!(app.session().history.len(), 1);
    assert!(app.workers.is_empty());
    app.chats[0].draft = "Run once".into();
    click(&mut app, &ctx, "Steer");
    assert!(app.session().review().is_none() && !app.workers[&id].shell);
    assert_eq!(app.session().history[1].text, "Not run: echo fixture");
    assert_eq!(app.session().history[2].text, "Run once");
    assert!(app.chats[0].session.approve(1).is_none());
    let tx = worker(&mut app, false);
    app.chats[0].draft = "keep typing".into();
    app.new_chat(std::env::temp_dir());
    let other = app.active;
    tx.send(reply("final answer")).unwrap();
    app.poll(&ctx);
    assert_eq!(app.active, other);
    let chat = &app.chats[&id];
    assert_eq!(chat.session.history[3].text, "final answer");
    assert_eq!(chat.session.history[4].text, "next turn");
    assert!(chat.queued.is_none() && !app.workers[&id].shell);
    assert_eq!(chat.draft, "keep typing");
    assert!(app.session().history.is_empty() && !app.running(other));
}

#[test]
fn queue_does_not_reuse_turn_consent() {
    let (ctx, mut app) = fixture();
    let chat = &mut app.chats[0];
    chat.session.model = Protocol::Anthropic.direct("fixture").unwrap();
    app.prefs.gateways.push(chat.session.model.clone());
    chat.session.submit(
        "original".into(),
        Some(Consent::Direct(Protocol::Anthropic)),
    );
    chat.draft = "needs confirmation".into();
    let tx = worker(&mut app, false);
    click(&mut app, &ctx, "Queue");
    tx.send(reply("finished")).unwrap();
    app.poll(&ctx);
    assert!(app.chats[0].needs_review() && app.workers.is_empty());
    app.chats[0].draft = "different draft".into();
    click(&mut app, &ctx, "Confirm queued…");
    click(&mut app, &ctx, "Cancel");
    assert!(app.workers.is_empty());
    assert_eq!(app.session().history.len(), 2);
    click(&mut app, &ctx, "Confirm queued…");
    click(&mut app, &ctx, "Send via direct API");
    assert_eq!(app.session().history[2].text, "needs confirmation");
    assert_eq!(app.chats[0].draft, "different draft");
    assert!(app.chats[0].queued.is_none());
}

#[test]
fn queue_is_cancelable_and_never_released_by_denial_stop_or_bad_replies() {
    for mode in ["undo", "deny", "stop", "malformed", "error"] {
        let (ctx, mut app) = fixture();
        app.chats[0].session.submit("first".into(), None);
        app.chats[0].draft = "queued".into();
        let tx = worker(&mut app, false);
        click(&mut app, &ctx, "Queue");
        match mode {
            "undo" => {
                click(&mut app, &ctx, "Undo queue");
                tx.send(reply("done")).unwrap();
            }
            "deny" => tx
                .send(Ok(Reply::Model(Completion::shell(
                    "echo fixture".into(),
                    2,
                ))))
                .unwrap(),
            "stop" => {
                tx.send(reply("done")).unwrap();
                app.stop();
            }
            "malformed" => tx.send(Err("Invalid native function call".into())).unwrap(),
            _ => tx.send(Err("failed".into())).unwrap(),
        }
        app.poll(&ctx);
        if mode == "deny" {
            assert!(app.session().review().is_some());
            app.stop();
        }
        assert!(!app.busy(), "{mode}");
        assert_eq!(app.chats[0].draft, "queued");
        assert!(app.chats[0].queued.is_none());
        assert!(!app.session().history.iter().any(|e| e.text == "queued"));
    }
}

#[test]
fn steering_during_execution_does_not_race_the_worker() {
    let (ctx, mut app) = fixture();
    let chat = &mut app.chats[0];
    chat.session.submit("first".into(), None);
    chat.session.receive(Ok(Reply::Model(Completion::shell(
        "echo fixture".into(),
        2,
    ))));
    chat.session.approve(1).unwrap();
    chat.draft = "after output".into();
    let tx = worker(&mut app, true);
    click(&mut app, &ctx, "Steer");
    assert_eq!(app.session().steering(), Some("after output"));
    assert_eq!(app.session().history.len(), 2);
    assert!(app.workers[&app.active].shell);
    tx.send(Ok(Reply::Shell {
        output: "completed".into(),
        edit: Ok(None),
    }))
    .unwrap();
    app.poll(&ctx);
    assert!(!app.workers[&app.active].shell);
    assert_eq!(app.session().history[2].text, "completed");
    assert_eq!(app.session().history[3].text, "after output");
}

#[test]
fn enter_during_failure_cannot_send_a_returned_message() {
    let (ctx, mut app) = fixture();
    app.chats[0].session.submit("first".into(), None);
    let tx = worker(&mut app, false);
    app.chats[0].draft = "not authorized after failure".into();
    press_enter(&mut app, &ctx);
    assert!(app.chats[0].queued.is_some());
    tx.send(Err("failure".into())).unwrap();
    press_enter(&mut app, &ctx);
    assert!(!app.busy());
    assert_eq!(app.chats[0].draft, "not authorized after failure");
}

#[test]
fn plain_folder_requires_run_once_even_in_auto_and_rechecks_before_launch() {
    use crate::Policy;
    use std::fs;

    for (mode, decision) in [
        (Policy::Auto, "deny"),
        (Policy::Auto, "run"),
        (Policy::Manual, "run"),
        (Policy::Auto, "changed"),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let marker = root.join("marker.txt");
        let (ctx, mut app) = fixture();
        app.new_chat(root.clone());
        let chat = &mut app.chats[&app.active];
        chat.session.policy = mode;
        chat.checkpoint = true;
        chat.session.submit("offline task".into(), None);
        let tx = worker(&mut app, false);
        let reply = Reply::Model(Completion::shell("echo test >> marker.txt".into(), 10));
        tx.send(Ok(reply.check_checkpoint_root(&root))).unwrap();
        app.poll(&ctx);
        assert!(app.workers.is_empty() && !app.session().judging());
        let review = app.session().review().unwrap();
        assert!(review.without_checkpoint);
        let call = review.call;
        let out = frame(&mut app, &ctx, vec![]);
        center(&out, "No checkpoint · output shared.");
        assert!(!marker.exists());
        if decision == "changed" {
            fs::create_dir(root.join(".git")).unwrap();
        }
        click(
            &mut app,
            &ctx,
            if decision == "deny" {
                "Deny"
            } else {
                "Run once"
            },
        );
        assert!(app.chats[&app.active].session.approve(call).is_none());
        finish_workers(&mut app, &ctx);
        assert_eq!(marker.exists(), decision == "run");
        assert_eq!(root.join(".git").exists(), decision == "changed");
        if decision == "changed" {
            assert!(
                app.session()
                    .history
                    .last()
                    .unwrap()
                    .text
                    .contains("Folder changed")
            );
        }
    }
}

#[test]
fn crash_recovery_records_a_waiting_review_without_restoring_it() {
    let (ctx, mut app) = fixture();
    let chat = &mut app.chats[0];
    chat.session.submit("first".into(), None);
    chat.session.receive(Ok(Reply::Model(Completion::shell(
        "echo fixture".into(),
        2,
    ))));
    let call = chat.session.review().unwrap().call;
    chat.draft = "still typing".into();

    let tmp = tempfile::tempdir().unwrap();
    let (store, _) = crate::store::Store::open(tmp.path(), ctx.clone()).unwrap();
    assert!(store.save(app.autosave()));
    store.finish(app.autosave(), |e| panic!("{e}"));
    let (store, mut recovered) = crate::store::Store::open(tmp.path(), ctx).unwrap();
    let saved = &mut recovered.chats[0];
    assert_eq!(saved.draft, "still typing");
    assert!(saved.session.review().is_none());
    assert!(saved.session.approve(call).is_none());
    let last = saved.session.history.last().unwrap();
    assert_eq!(last.text, "Not run: echo fixture");
    assert!(last.role == Role::Notice);
    assert_eq!(saved.session.unanswered_message(), Some("first"));
    assert_eq!(saved.session.history.len(), 2);
    store.finish(recovered, |e| panic!("{e}"));

    let live = &mut app.chats[0];
    assert_eq!(live.draft, "still typing");
    assert_eq!(live.session.history.len(), 1);
    assert_eq!(live.session.review().unwrap().command, "echo fixture");
    assert!(live.session.approve(call).unwrap().running_shell());
    assert!(live.session.approve(call).is_none());
}

#[test]
fn crash_recovery_distinguishes_a_background_auto_review_from_a_running_command() {
    use crate::Policy;

    let (ctx, mut app) = fixture();
    let waiting = app.active;
    let session = &mut app.chats[&waiting].session;
    session.policy = Policy::Auto;
    session.submit("first".into(), None);
    let judge = session
        .receive(Ok(Reply::Model(Completion::shell(
            "echo waiting".into(),
            2,
        ))))
        .unwrap();
    let malformed = judge.run_with(&AtomicBool::new(false), |_, _| {
        Completion::answer("invalid verdict".into())
    });
    assert!(session.receive(malformed).is_none());
    let call = session.review().unwrap().call;

    let other = tempfile::tempdir().unwrap();
    app.new_chat(other.path().into());
    let running = app.active;
    let session = &mut app.chats[&running].session;
    session.submit("second".into(), None);
    session.receive(Ok(Reply::Model(Completion::shell(
        "echo running".into(),
        2,
    ))));
    session.approve(1).unwrap();
    let _tx = worker(&mut app, true);

    let snapshot = app.autosave();
    assert!(snapshot.chats[0].session.review().is_none());
    let mut saved: crate::Snapshot =
        serde_json::from_value(serde_json::to_value(snapshot).unwrap()).unwrap();
    let active = &saved.chats[saved.active];
    assert_eq!(active.id, running);
    assert_eq!(
        active.session.history.last().unwrap().text,
        "Interrupted before completion. Check the last result before repeating work."
    );
    let background = &mut saved.chats[0];
    assert_eq!(background.id, waiting);
    assert_eq!(background.session.policy, Policy::Manual);
    assert_eq!(
        background.session.history.last().unwrap().text,
        "Not run: echo waiting"
    );
    assert!(background.session.approve(call).is_none());

    assert_eq!(app.active, running);
    assert_eq!(app.session().history.len(), 2);
    app.select(waiting);
    assert_eq!(app.session().policy, Policy::Auto);
    assert_eq!(app.session().review().unwrap().call, call);
    click(&mut app, &ctx, "Deny");
    assert_eq!(
        app.session().history.last().unwrap().text,
        "Command denied."
    );
    assert!(app.chats[&waiting].session.approve(call).is_none());
    assert!(app.workers[&running].shell);
}

fn saved_review(root: &Path, policy: crate::Policy, script: &str) -> (Context, Molt) {
    let (ctx, mut app) = fixture();
    let project = root.join("project");
    std::fs::create_dir(&project).unwrap();
    app.new_chat(project.canonicalize().unwrap());
    let session = &mut app.chats[&app.active].session;
    session.policy = policy;
    session.submit("first".into(), None);
    let reply = Reply::Model(Completion::shell(script.into(), 10));
    session.receive(Ok(if policy == crate::Policy::Auto {
        reply.check_checkpoint_root(session.cwd())
    } else {
        reply
    }));
    let (store, _) = crate::store::Store::open(&root.join("profile"), ctx.clone()).unwrap();
    store
        .save_before_run(app.autosave())
        .recv_timeout(Duration::from_secs(10))
        .unwrap()
        .unwrap();
    let saved = std::fs::read_to_string(root.join("profile/sessions.json")).unwrap();
    assert!(saved.contains(&format!("Not run: {script}")));
    app.store = Some(store);
    (ctx, app)
}

fn finish_workers(app: &mut Molt, ctx: &Context) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !app.workers.is_empty() {
        app.poll(ctx);
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn crash_recovery_replaces_not_run_before_the_approved_script_starts() {
    use crate::Policy;
    // Have the script itself capture the file before any later autosave can help.
    let script = if cfg!(windows) {
        "Copy-Item ../profile/sessions.json at-start.json"
    } else {
        "cp ../profile/sessions.json at-start.json"
    };
    for policy in [Policy::Manual, Policy::Auto] {
        let tmp = tempfile::tempdir().unwrap();
        let (ctx, mut app) = saved_review(tmp.path(), policy, script);
        if policy == Policy::Auto {
            // Outside Git, Auto hands the review to the person. Edit and approve it.
            let session = &mut app.chats[&app.active].session;
            let call = session.review().unwrap().call;
            session
                .edit(call, format!("{script}; echo edited"))
                .unwrap();
            assert!(session.approve(call).is_none());
        }
        click(&mut app, &ctx, "Run once");
        finish_workers(&mut app, &ctx);
        let bytes = std::fs::read(tmp.path().join("project/at-start.json")).unwrap();
        let file: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let saved: crate::Snapshot = serde_json::from_value(file["data"].clone()).unwrap();
        let session = &saved.chats[saved.active].session;
        assert_eq!(
            session.history.last().unwrap().text,
            "Interrupted before completion. Check the last result before repeating work."
        );
        assert!(
            !session
                .history
                .iter()
                .any(|e| e.text.starts_with("Not run: "))
        );
        let command = &session.history[session.history.len() - 2];
        assert!(command.role == Role::Command);
        assert_eq!(
            command.text.ends_with("; echo edited"),
            policy == Policy::Auto
        );
        assert!(session.unanswered_message().is_none());
        assert_eq!(session.policy, Policy::Manual);
    }
}

// Wait until the writer has taken a task, then hold it off the queue.
fn pause_writer(app: &Molt) -> mpsc::Sender<()> {
    let (started, busy) = mpsc::channel();
    let (resume, paused) = mpsc::channel();
    assert!(
        app.store
            .as_ref()
            .unwrap()
            .queue(crate::store::Task::Pause(started, paused))
    );
    busy.recv_timeout(Duration::from_secs(10)).unwrap();
    resume
}

#[test]
fn crash_recovery_run_once_waits_behind_a_queued_autosave() {
    let tmp = tempfile::tempdir().unwrap();
    let (ctx, mut app) = saved_review(tmp.path(), crate::Policy::Manual, "echo ran > marker.txt");
    let resume = pause_writer(&app);
    let store = app.store.as_ref().unwrap();
    assert!(store.save(app.autosave()));
    assert!(!store.save(app.autosave()));
    assert!(!store.queue(crate::store::Task::Backup(app.autosave())));

    click(&mut app, &ctx, "Run once");
    let marker = tmp.path().join("project/marker.txt");
    assert!(!marker.exists());
    resume.send(()).unwrap();
    finish_workers(&mut app, &ctx);
    assert!(
        marker.exists(),
        "{}",
        app.session().history.last().unwrap().text
    );
    let saved = std::fs::read_to_string(tmp.path().join("profile/sessions.json")).unwrap();
    assert!(!saved.contains("Not run: "));
}

#[test]
fn crash_recovery_two_approvals_reach_disk_in_order() {
    let tmp = tempfile::tempdir().unwrap();
    let script = "echo ran > marker.txt";
    let (ctx, mut app) = saved_review(tmp.path(), crate::Policy::Manual, script);
    let first = app.active;
    let other = tmp.path().join("other");
    std::fs::create_dir(&other).unwrap();
    app.new_chat(other.canonicalize().unwrap());
    let second = app.active;
    let session = &mut app.chats[&second].session;
    session.submit("second".into(), None);
    session.receive(Ok(Reply::Model(Completion::shell(script.into(), 10))));

    let resume = pause_writer(&app);
    for id in [first, second] {
        let job = app.chats[&id].session.approve(1).unwrap();
        app.launch(&ctx, id, job);
    }
    assert!(!app.store.as_ref().unwrap().save(app.autosave()));
    resume.send(()).unwrap();
    finish_workers(&mut app, &ctx);

    // No later autosave can repair a stale snapshot from the first approval.
    let saved = std::fs::read_to_string(tmp.path().join("profile/sessions.json")).unwrap();
    assert!(!saved.contains("Not run: "));
    assert_eq!(saved.matches("Interrupted before completion.").count(), 2);
    for id in [first, second] {
        assert!(app.chats[&id].session.cwd().join("marker.txt").exists());
    }
}

#[test]
fn crash_recovery_failed_save_prevents_run_once() {
    let tmp = tempfile::tempdir().unwrap();
    let (ctx, mut app) = saved_review(tmp.path(), crate::Policy::Manual, "echo ran > marker.txt");
    let path = tmp.path().join("profile/sessions.json");
    std::fs::rename(&path, path.with_extension("old")).unwrap();
    std::fs::create_dir(&path).unwrap();
    click(&mut app, &ctx, "Run once");
    finish_workers(&mut app, &ctx);
    std::fs::remove_dir(path).unwrap();
    assert!(!tmp.path().join("project/marker.txt").exists());
    assert!(
        app.session()
            .history
            .last()
            .unwrap()
            .text
            .starts_with("Command not run. Could not save chat")
    );
    assert!(app.session().review().is_none());
    assert!(app.chats[&app.active].session.approve(1).is_none());
}

#[test]
fn crash_recovery_stop_before_save_acknowledgement_prevents_execution() {
    let tmp = tempfile::tempdir().unwrap();
    let (ctx, mut app) = saved_review(tmp.path(), crate::Policy::Manual, "echo ran > marker.txt");
    let id = app.active;
    let job = app.chats[&id].session.approve(1).unwrap();
    // Hold the acknowledgement until Stop has been delivered, independent of disk speed.
    let (ack, saved) = mpsc::channel();
    app.start_worker(&ctx, id, job, Some(saved));
    app.stop();
    ack.send(Ok(())).unwrap();
    finish_workers(&mut app, &ctx);
    assert!(!tmp.path().join("project/marker.txt").exists());
    assert_eq!(app.session().history.last().unwrap().text, "Stopped");
}

#[test]
fn crash_recovery_keeps_unsent_text_in_the_right_draft_without_authority() {
    let (ctx, mut app) = fixture();
    let id = app.active;
    let s = &mut app.chats[&id].session;
    s.submit("first".into(), None);
    s.receive(Ok(Reply::Model(Completion::shell(
        "echo fixture".into(),
        2,
    ))));
    s.approve(1).unwrap();
    let _tx = worker(&mut app, true);
    app.chats[&id].draft = "next turn".into();
    click(&mut app, &ctx, "Queue");
    app.chats[&id].draft = "change direction".into();
    click(&mut app, &ctx, "Steer");
    app.chats[&id].draft = "still typing".into();
    app.new_chat(std::path::PathBuf::new());
    let other = app.active;
    app.chats[&other].session.submit("chat only".into(), None);
    let _other_tx = worker(&mut app, false);
    app.chats[&other].queued = Some("private question".into());
    let tmp = tempfile::tempdir().unwrap();
    let (store, _) = crate::store::Store::open(tmp.path(), ctx.clone()).unwrap();
    app.store = Some(store);
    app.dirty();
    let due = app.save_due;
    app.dirty();
    assert_eq!(app.save_due, due);
    app.store
        .take()
        .unwrap()
        .finish(app.autosave(), |e| panic!("{e}"));
    let (store, mut recovered) = crate::store::Store::open(tmp.path(), ctx).unwrap();
    assert_eq!(recovered.chats[recovered.active].id, other);
    let project = &mut recovered.chats[0];
    assert_eq!(
        project.draft,
        "next turn\n\nchange direction\n\nstill typing"
    );
    assert!(project.chat_only_draft.is_empty());
    assert!(project.queued.is_none() && project.session.steering().is_none());
    assert!(project.session.approve(1).is_none());
    assert!(
        project
            .session
            .history
            .last()
            .unwrap()
            .text
            .contains("Interrupted")
    );
    assert!(
        !project
            .session
            .preview("")
            .unwrap()
            .contains("change direction")
    );
    assert_eq!(recovered.chats[1].chat_only_draft, "private question");
    assert!(recovered.chats[1].draft.is_empty() && recovered.chats[1].queued.is_none());
    assert_eq!(app.chats[&id].queued.as_deref(), Some("next turn"));
    assert_eq!(app.chats[&id].session.steering(), Some("change direction"));
    store.finish(recovered, |e| panic!("{e}"));
}

#[test]
fn failed_message_opens_as_an_unsent_draft_without_crossing_modes_or_reusing_access() {
    use crate::Policy;
    for mode in [
        Policy::Manual,
        Policy::Plan,
        Policy::Auto,
        Policy::FullAccess,
        Policy::ChatOnly,
    ] {
        let (ctx, mut app) = fixture();
        let id = app.active;
        let source = &mut app.chats[&id];
        source.session.policy = mode;
        source.session.boundaries.push("fixture".into());
        source
            .session
            .submit_with_attachments("try 🦀".into(), "attached bytes", None);
        source.session.receive(Err(
            "Context limit reached. Start a new conversation.".into()
        ));
        *source.draft_mut() = "unsent work".into();
        click(&mut app, &ctx, "Edit in new chat");
        assert_ne!(id, app.active);
        let source = &app.chats[&id];
        let new = &app.chats[&app.active];
        assert_eq!(source.draft(), "unsent work");
        assert_eq!(source.session.history.len(), 2);
        assert_eq!(new.draft(), "try 🦀");
        assert!(new.session.history.is_empty() && new.attachments.is_empty());
        assert!(new.session.model == source.session.model);
        assert!(
            new.session.policy
                == if mode.runs_unattended() {
                    Policy::Manual
                } else {
                    mode
                }
        );
        assert_eq!(new.draft.is_empty(), mode == Policy::ChatOnly);
        assert_eq!(new.session.boundaries, source.session.boundaries);
        assert!(app.workers.is_empty() && app.dialog.is_none());
    }
}

#[test]
fn transient_storage_error_retries_the_latest_draft_and_clears_only_its_warning() {
    let tmp = tempfile::tempdir().unwrap();
    let (ctx, mut app) = fixture();
    let (store, _) = crate::store::Store::open(tmp.path(), ctx.clone()).unwrap();
    app.store = Some(store);
    app.warning = Some("Other warning".into());
    let path = tmp.path().join("sessions.json");
    std::fs::create_dir(&path).unwrap();
    let id = app.active;
    for fail in [true, false] {
        app.chats[&id].draft = if fail { "old" } else { "latest" }.into();
        app.save_due = Some(Instant::now());
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.save_error.is_some() != fail {
            app.persist(&ctx);
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        if fail {
            assert!(app.save_due.is_some());
            std::fs::remove_dir(&path).unwrap();
        }
    }
    assert_eq!(app.warning.as_deref(), Some("Other warning"));
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(saved["data"]["chats"][0]["draft"], "latest");
}
