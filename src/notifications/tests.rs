use super::*;
use crate::{Reply, Worker, agent::Completion};
use eframe::egui::{FullOutput, RawInput, ViewportId};
use std::{
    sync::{Arc, atomic::AtomicBool},
    thread,
    time::Instant,
};

struct Fake {
    inbox: queue::Receiver<Notice>,
    events: Events,
}
impl Fake {
    fn connect(app: &mut Molt, ctx: &Context) -> Self {
        let (inbox, events) = app.notifications.attach(ctx);
        Self { inbox, events }
    }
    fn next(&mut self) -> Notice {
        self.inbox.try_recv().expect("missing notification")
    }
}

fn fixture() -> (Molt, Context, Fake) {
    let ctx = Context::default();
    let mut app = Molt::new(&ctx, Some(std::env::temp_dir()));
    app.splash = None;
    let fake = Fake::connect(&mut app, &ctx);
    fake.events.send(Event::Ready);
    app.notification_events(&ctx);
    (app, ctx, fake)
}
fn frame(app: &mut Molt, ctx: &Context, focused: bool) -> FullOutput {
    ctx.run(
        RawInput {
            focused,
            ..Default::default()
        },
        |ctx| app.show(ctx),
    )
}
fn reply(text: &str) -> Result<Reply, String> {
    Completion::parse(
        &serde_json::json!({"type":"result", "subtype":"success", "is_error":false,
        "stop_reason":"end_turn", "result":text})
        .to_string(),
    )
    .map(Reply::Model)
}
fn complete(app: &mut Molt, idx: usize, result: Result<Reply, String>) {
    app.chats[idx]
        .session
        .submit("private first prompt".into(), None);
    let (tx, inbox) = mpsc::channel();
    tx.send(result).unwrap();
    app.workers.insert(
        app.chats[idx].id,
        Worker {
            inbox,
            mailbox: Default::default(),
            preview: Default::default(),
            handle: thread::spawn(|| {}),
            stop: Arc::new(AtomicBool::new(false)),
            shell: false,
            start: Instant::now(),
        },
    );
}

#[test]
fn off_until_permission_and_no_saved_permission_or_coalescing_state() {
    let ctx = Context::default();
    let mut app = Molt::new(&ctx, Some(std::env::temp_dir()));
    app.splash = None;
    assert!(!app.prefs.notifications.enabled && app.notifications.channel.is_none());
    let fake = Fake::connect(&mut app, &ctx);
    complete(&mut app, 0, Err("sensitive error".into()));
    frame(&mut app, &ctx, false);
    assert!(fake.inbox.is_empty());
    fake.events.send(Event::Unavailable);
    frame(&mut app, &ctx, false);
    assert!(!app.prefs.notifications.enabled);
    let mut fake = Fake::connect(&mut app, &ctx);
    fake.events.send(Event::Ready);
    frame(&mut app, &ctx, false);
    assert!(fake.inbox.is_empty()); // no replay
    complete(&mut app, 0, Err("another error".into()));
    frame(&mut app, &ctx, false);
    let note = fake.next();
    assert_eq!(note.message, "Turn failed");
    let mut saved = serde_json::to_value(app.snapshot()).unwrap();
    assert!(saved["chats"][0].get("attention").is_none());
    let restored: crate::Snapshot = serde_json::from_value(saved.clone()).unwrap();
    assert_ne!(restored.chats[0].attention.id, note.id);
    assert!(!restored.chats[0].attention.notified);
    saved["prefs"]
        .as_object_mut()
        .unwrap()
        .remove("notifications");
    let legacy: crate::Snapshot = serde_json::from_value(saved).unwrap();
    assert!(!legacy.prefs.notifications.enabled);
}

#[test]
fn terminal_events_are_generic_and_click_navigates_only_by_id() {
    let (mut app, ctx, mut fake) = fixture();
    app.new_chat(std::env::temp_dir().join("other"));
    app.chats[0].title = "Hidden name".into();
    app.chats[0].named = true;
    app.chats[1].draft = "unsent".into();
    complete(
        &mut app,
        0,
        Ok(Reply::Model(Completion::shell("echo private".into(), 2))),
    );
    complete(&mut app, 1, Err("private output".into()));
    frame(&mut app, &ctx, false);
    let mut review = fake.next();
    let mut failure = fake.next();
    if review.id != app.chats[0].attention.id {
        std::mem::swap(&mut review, &mut failure);
    }
    assert_eq!(
        (review.title.as_str(), review.message),
        ("Molt", "Command awaiting review")
    );
    assert_eq!(
        (failure.title.as_str(), failure.message),
        ("Molt", "Turn failed")
    );
    app.chats.swap_indices(0, 1);
    app.select(app.chats[0].id);
    fake.events.send(Event::Open(review.id));
    let out = frame(&mut app, &ctx, false);
    assert!(
        out.viewport_output[&ViewportId::ROOT]
            .commands
            .iter()
            .any(|c| matches!(c, ViewportCommand::Focus))
    );
    assert_eq!(app.active, app.chats[1].id);
    assert!(app.session().review().is_some() && app.workers.is_empty());
    assert_eq!(app.chats[0].draft, "unsent");
    app.chats[0].trashed = true;
    fake.events.send(Event::Open(failure.id));
    frame(&mut app, &ctx, true);
    assert_eq!(app.active, app.chats[1].id);
    assert!(app.chats[0].trashed && app.session().review().is_some());
}

#[test]
fn focus_coalescing_and_names_are_per_conversation() {
    let (mut app, ctx, mut fake) = fixture();
    app.new_chat(std::env::temp_dir().join("other"));
    app.prefs.notifications.hide_titles = false;
    complete(&mut app, 0, Err("focused background chat".into()));
    frame(&mut app, &ctx, true);
    complete(&mut app, 0, reply("answer off by default"));
    frame(&mut app, &ctx, false);
    assert!(fake.inbox.is_empty());
    app.prefs.notifications.finished = true;
    complete(&mut app, 0, reply("private answer"));
    frame(&mut app, &ctx, false);
    let answer = fake.next();
    assert_eq!(
        (answer.title.as_str(), answer.message),
        ("Molt", "Answer finished")
    );
    frame(&mut app, &ctx, true); // viewed only the other conversation
    complete(&mut app, 0, Err("failure".into()));
    frame(&mut app, &ctx, false);
    assert!(fake.inbox.is_empty());
    app.select(app.chats[0].id);
    frame(&mut app, &ctx, true);
    app.chats[0].title = "Named chat".into();
    app.chats[0].named = true;
    complete(&mut app, 0, reply("private answer"));
    frame(&mut app, &ctx, false);
    assert_eq!(fake.next().title, "Named chat");
    app.fork_chat(app.chats[0].id);
    complete(&mut app, 2, reply("private answer"));
    frame(&mut app, &ctx, false);
    assert_eq!(fake.next().title, "Molt");
}

#[test]
fn stops_and_disabled_events_are_quiet() {
    let (mut app, ctx, fake) = fixture();
    complete(
        &mut app,
        0,
        Ok(Reply::Model(Completion::shell("echo private".into(), 2))),
    );
    app.stop();
    frame(&mut app, &ctx, false);
    app.prefs.notifications.failed = false;
    complete(&mut app, 0, Err("provider error".into()));
    frame(&mut app, &ctx, false);
    app.prefs.notifications.review = false;
    complete(
        &mut app,
        0,
        Ok(Reply::Model(Completion::shell("echo private".into(), 2))),
    );
    frame(&mut app, &ctx, false);
    assert!(fake.inbox.is_empty() && app.session().review().is_some());
}
