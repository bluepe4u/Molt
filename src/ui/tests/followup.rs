use super::*;
use crate::{
    Worker,
    provider::{Consent, Protocol},
};
use std::sync::{Arc, atomic::AtomicBool, mpsc};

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
    use std::{fs, time::Duration};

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
        let deadline = Instant::now() + Duration::from_secs(20);
        while !app.workers.is_empty() {
            app.poll(&ctx);
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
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
