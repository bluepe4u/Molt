#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use molt::{agent, files, now, process, provider};
mod art;
mod live;
mod store;
mod ui;
mod workbench;

use agent::{Job, Policy, Reply, Session};
use eframe::egui::*;
use provider::Model;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use store::{Snapshot, Store};

#[derive(Clone, Serialize, Deserialize)]
struct Chat {
    session: Session,
    draft: String,
    elapsed: Duration,
    title: String,
    pinned: bool,
    archived: bool,
    #[serde(default)]
    trashed: bool,
    unread: bool,
    updated: u64,
}
impl Chat {
    fn new(cwd: PathBuf) -> Self {
        Self {
            session: Session::new(cwd),
            draft: String::new(),
            elapsed: Duration::ZERO,
            title: String::new(),
            pinned: false,
            archived: false,
            trashed: false,
            unread: false,
            updated: now(),
        }
    }
    fn title(&self) -> &str {
        if !self.title.is_empty() {
            return &self.title;
        }
        self.session
            .history
            .first()
            .and_then(|e| e.text.lines().next())
            .unwrap_or("New conversation")
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq)]
struct Preferences {
    light: bool,
    reduced: bool,
    font: u8,
    model: Model,
    plan: bool,
    budget: u64,
    #[serde(default)]
    gateways: Vec<Model>,
    #[serde(default)]
    favorites: Vec<Model>,
    #[serde(default)]
    recent: Vec<Model>,
    #[serde(default)]
    compact: bool,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            light: false,
            reduced: false,
            font: 14,
            model: Model::default(),
            plan: false,
            budget: 0,
            gateways: vec![],
            favorites: vec![],
            recent: vec![],
            compact: false,
        }
    }
}
impl Preferences {
    fn enabled(&self, model: &Model) -> bool {
        model.valid()
            && (provider::Provider::ACTIVE.contains(&model.provider)
                || self.gateways.iter().any(|m| m.same_route_model(model)))
    }
    fn forget_gateway(&mut self, model: &Model) {
        self.gateways.retain(|m| !m.same_route_model(model));
        self.recent.retain(|m| !m.same_route_model(model));
        self.favorites.retain(|m| !m.same_route_model(model));
    }
    fn remember(&mut self, model: &Model) {
        let mut count = 0;
        self.recent.retain(|m| {
            if m.provider != model.provider {
                return true;
            }
            if m.id == model.id {
                return false;
            }
            count += 1;
            count < 8
        });
        self.recent.insert(0, model.clone());
    }
}
struct Worker {
    mailbox: live::Mailbox,
    preview: live::Preview,
    handle: thread::JoinHandle<()>,
    stop: Arc<AtomicBool>,
    inbox: mpsc::Receiver<Result<Reply, String>>,
    shell: bool,
    start: Instant,
}

#[derive(PartialEq, Clone, Copy)]
enum Dialog {
    Settings,
    ConfirmTurn,
    Search,
    Plan,
    Actions,
    Rename,
    Session,
    Model,
    Project,
    Policy,
}
struct Molt {
    chats: Vec<Chat>,
    active: usize,
    workers: BTreeMap<usize, Worker>,
    interrupted: BTreeMap<usize, live::Preview>,
    // UI-only delivery metadata. Never enters history, context or exports.
    shell_times: BTreeMap<(usize, usize), Duration>,
    summaries: BTreeMap<usize, (usize, String)>,
    acknowledged: Option<(usize, Instant)>,
    splash: Option<Instant>,
    wave: Option<Instant>,
    sidebar: bool,
    focus: bool,
    prefs: Preferences,
    store: Option<Store>,
    data_busy: bool,
    data_note: Option<String>,
    save_due: Option<Instant>,
    warning: Option<String>,
    dialog: Option<Dialog>,
    page: ui::Page,
    overlay: ui::Overlay,
    activity: Option<usize>,
    picker: ui::ModelPicker,
    search: String,
    collapsed: BTreeSet<PathBuf>,
    bench: workbench::Workbench,
}
impl Molt {
    fn new(ctx: &Context, cwd: PathBuf) -> Self {
        art::fonts(ctx);
        let mut app = Self {
            chats: vec![],
            active: 0,
            workers: BTreeMap::new(),
            interrupted: BTreeMap::new(),
            shell_times: BTreeMap::new(),
            summaries: BTreeMap::new(),
            acknowledged: None,
            splash: Some(Instant::now()),
            wave: None,
            sidebar: true,
            focus: true,
            prefs: Preferences::default(),
            store: None,
            data_busy: false,
            data_note: None,
            save_due: None,
            warning: None,
            dialog: None,
            page: Default::default(),
            overlay: Default::default(),
            activity: None,
            picker: Default::default(),
            search: String::new(),
            collapsed: BTreeSet::new(),
            bench: Default::default(),
        };
        let mut saved = Snapshot::default();
        if !cfg!(test) {
            match std::env::home_dir()
                .ok_or_else(|| "No user storage directory".to_owned())
                .and_then(|home| Store::open(&home.join(".molt"), ctx.clone()))
            {
                Ok((store, state)) => {
                    app.store = Some(store);
                    saved = state;
                }
                Err(e) => app.warning = Some(format!("Not saving • {e}")),
            }
        }
        app.prefs = saved.prefs;
        app.chats = saved.chats;
        app.active = saved.active;
        if app.chats.is_empty()
            || (std::env::args_os().nth(1).is_some() && app.session().cwd() != cwd)
        {
            if let Some(idx) = app
                .chats
                .iter()
                .rposition(|c| !c.archived && !c.trashed && c.session.cwd() == cwd)
            {
                app.active = idx
            } else {
                app.new_chat(cwd)
            }
        }
        if app.reduced() {
            app.splash = None;
        }
        art::style(ctx, app.prefs.light);
        app
    }
    fn reduced(&self) -> bool {
        self.prefs.reduced || std::env::var("MOLT_REDUCED_MOTION").as_deref() == Ok("1")
    }
    fn session(&self) -> &Session {
        &self.chats[self.active].session
    }
    #[cfg(test)]
    fn busy(&self) -> bool {
        self.running(self.active)
    }
    fn running(&self, idx: usize) -> bool {
        self.workers.contains_key(&idx) || self.chats[idx].session.review().is_some()
    }
    fn select(&mut self, idx: usize) {
        self.active = idx;
        self.activity = None;
        self.chats[idx].trashed = false;
        self.chats[idx].unread = false;
        self.chats[idx].archived = false;
        self.focus = true;
        self.dialog = None;
        self.overlay = Default::default();
        self.bench.close();
        self.dirty();
    }
    fn new_chat(&mut self, cwd: PathBuf) {
        let idx = if let Some(idx) = self.chats.iter().position(|c| {
            !c.archived
                && c.session.cwd() == cwd
                && c.session.history.is_empty()
                && c.draft.is_empty()
                && c.title.is_empty()
        }) {
            idx
        } else {
            let mut chat = Chat::new(cwd);
            chat.session.model = self.prefs.model.clone();
            if self.prefs.plan {
                chat.session.policy = Policy::Plan;
            }
            self.chats.push(chat);
            self.chats.len() - 1
        };
        self.select(idx);
    }
    fn projects(&self) -> Vec<PathBuf> {
        let mut projects = Vec::new();
        for c in &self.chats {
            let p = c.session.cwd();
            if !projects.iter().any(|o: &PathBuf| o == p) {
                projects.push(p.to_owned());
            }
        }
        projects
    }
    fn dirty(&mut self) {
        if self.store.is_some() {
            self.save_due = Some(Instant::now() + Duration::from_millis(350));
        }
    }
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            active: self.active,
            chats: self.chats.clone(),
            prefs: self.prefs.clone(),
        }
    }
    fn persist(&mut self, ctx: &Context) {
        let Some(store) = self.store.as_ref() else {
            return;
        };
        while let Some(update) = store.update() {
            match update {
                store::Update::SaveFailed(e) => self.warning = Some(e),
                store::Update::Finished(result) => {
                    self.data_busy = false;
                    self.data_note = Some(match result {
                        Ok((note, chats)) => {
                            if !chats.is_empty() {
                                self.chats.extend(chats);
                                self.save_due = Some(Instant::now());
                            }
                            note
                        }
                        Err(e) => format!("Data action failed: {e}"),
                    });
                }
            }
        }
        if let Some(due) = self.save_due {
            if due <= Instant::now() && store.save(self.snapshot()) {
                self.save_due = None;
            } else {
                ctx.request_repaint_after(
                    due.saturating_duration_since(Instant::now())
                        .max(Duration::from_millis(100)),
                );
            }
        }
    }
    fn launch(&mut self, ctx: &Context, idx: usize, job: Job) {
        assert!(!self.workers.contains_key(&idx));
        self.chats[idx].updated = now();
        self.dirty();
        ctx.request_repaint();
        let shell = job.running_shell();
        self.interrupted.remove(&idx);
        self.acknowledged = None;
        let mailbox = live::Mailbox::default();
        let stream = mailbox.clone();
        let (tx, inbox) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let ctx = ctx.clone();
        let handle = thread::spawn(move || {
            let result = if cfg!(test) {
                job.run_with(&flag, |_, _| {
                    Err("Live providers disabled during desktop tests".into())
                })
            } else {
                let wake = ctx.clone();
                job.run_streaming(&flag, move |delta| stream.publish(&wake, delta))
            };
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        self.workers.insert(
            idx,
            Worker {
                mailbox,
                preview: Default::default(),
                handle,
                stop,
                inbox,
                shell,
                start: Instant::now(),
            },
        );
    }
    fn poll(&mut self, ctx: &Context) {
        let mut ready = Vec::new();
        for (&idx, worker) in &mut self.workers {
            worker.mailbox.update(&mut worker.preview);
            let chat = &mut self.chats[idx];
            chat.session.meter.elapsed_s = (chat.elapsed + worker.start.elapsed()).as_secs();
            let result = match worker.inbox.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_secs(1));
                    continue;
                }
                Err(mpsc::TryRecvError::Disconnected) => Err("Worker stopped unexpectedly".into()),
                Ok(_) if worker.stop.load(Ordering::Relaxed) => Err("Stopped".into()),
                Ok(result) => result,
            };
            chat.elapsed += worker.start.elapsed();
            chat.updated = now();
            ready.push((idx, result));
        }
        for (idx, result) in ready {
            let mut worker = self.workers.remove(&idx).unwrap();
            worker.mailbox.update(&mut worker.preview);
            let offset = self.chats[idx].session.history.len();
            if matches!(result, Ok(Reply::Shell { .. })) {
                self.shell_times
                    .insert((idx, offset), worker.start.elapsed());
            }
            if result.is_err() && !worker.preview.empty() {
                self.interrupted
                    .insert(idx, std::mem::take(&mut worker.preview));
            }
            if let Some(job) = self.chats[idx].session.receive(result) {
                self.launch(ctx, idx, job)
            } else {
                self.chats[idx].unread = idx != self.active;
                if !worker.preview.summary.is_empty()
                    && self.chats[idx]
                        .session
                        .history
                        .get(offset)
                        .is_some_and(|e| e.role == agent::Role::Assistant)
                {
                    self.summaries.insert(idx, (offset, worker.preview.summary));
                }
                if idx == self.active {
                    let session = self.session();
                    if !self.reduced()
                        && (session.review().is_some()
                            || session
                                .history
                                .last()
                                .is_some_and(|entry| entry.role == agent::Role::Assistant))
                    {
                        self.acknowledged = Some((idx, Instant::now()));
                    }
                    self.focus = true;
                }
            }
            self.dirty();
        }
        self.bench.poll(ctx);
    }
    fn stop(&mut self) {
        if let Some(worker) = self.workers.get(&self.active) {
            worker.stop.store(true, Ordering::Relaxed)
        } else if self.session().review().is_some() {
            self.chats[self.active]
                .session
                .end("Command denied.".into());
            self.focus = true;
            self.dirty();
        }
    }
    fn show(&mut self, ctx: &Context) {
        if let Some(start) = self.splash {
            let t = start.elapsed().as_secs_f32();
            if t < 1.9
                && !ctx.input(|i| {
                    i.pointer.any_pressed()
                        || i.events
                            .iter()
                            .any(|e| matches!(e, Event::Key { pressed: true, .. }))
                })
            {
                CentralPanel::default()
                    .frame(Frame::NONE.fill(art::colors(self.prefs.light).bg))
                    .show(ctx, |ui| art::intro(ui, t, self.prefs.light));
                return;
            }
            self.splash = None;
            self.focus = true;
            if !self.reduced() {
                self.wave = Some(Instant::now())
            }
        }
        if ctx.input(|i| i.key_pressed(Key::Escape))
            && self.dialog.is_none()
            && !Popup::is_any_open(ctx)
        {
            if self.bench.confirm.take().is_some() {
                self.focus = true;
            } else {
                self.stop();
            }
        }
        self.poll(ctx);
        self.desktop(ctx);
        self.persist(ctx);
    }
}
impl Drop for Molt {
    fn drop(&mut self) {
        for w in self.workers.values() {
            w.stop.store(true, Ordering::Relaxed);
        }
        self.overlay.shutdown();
        for (idx, w) in std::mem::take(&mut self.workers) {
            let _ = w.handle.join();
            self.chats[idx].session.end("Stopped on exit.".into());
        }
        for c in &mut self.chats {
            if c.session.review().is_some() {
                c.session.end("Review dismissed on exit.".into());
            }
        }
        if let Some(store) = self.store.take() {
            store.finish(self.snapshot());
        }
    }
}
impl eframe::App for Molt {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.show(ctx);
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cwd = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .map_or_else(std::env::current_dir, Ok)?
        .canonicalize()?;
    if !cwd.is_dir() {
        return Err("Provide a project folder, not a file".into());
    }
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title_shown(false)
            .with_titlebar_shown(false)
            .with_fullsize_content_view(true)
            .with_inner_size([1280., 840.])
            .with_min_inner_size([810., 580.]),
        ..Default::default()
    };
    eframe::run_native(
        "Molt",
        options,
        Box::new(move |cc| Ok(Box::new(Molt::new(&cc.egui_ctx, cwd)))),
    )?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use agent::Completion;
    #[test]
    fn interleaved_streams_stop_beats_queued_proposal_and_usage_is_terminal() {
        use agent::Delta;
        let ctx = Context::default();
        let mut app = Molt::new(&ctx, std::env::temp_dir());
        app.new_chat(std::env::temp_dir().join("another"));
        let mut senders = vec![];
        for idx in 0..2 {
            let session = &mut app.chats[idx].session;
            session.policy = Policy::Inspect;
            session.submit("offline task".into(), None);
            let (tx, inbox) = mpsc::sync_channel(1);
            senders.push(tx);
            app.workers.insert(
                idx,
                Worker {
                    mailbox: Default::default(),
                    preview: Default::default(),
                    handle: thread::spawn(|| {}),
                    stop: Arc::new(AtomicBool::new(false)),
                    inbox,
                    shell: false,
                    start: Instant::now(),
                },
            );
        }
        let a = app.workers[&0].mailbox.clone();
        let b = app.workers[&1].mailbox.clone();
        a.publish(&ctx, Delta::Text(r#"{"molt":"shell","command":"#));
        b.publish(&ctx, Delta::Text("hello "));
        app.poll(&ctx);
        app.select(0);
        a.publish(&ctx, Delta::Text("ls"));
        b.publish(&ctx, Delta::Text("world"));
        app.poll(&ctx);
        assert!(app.workers[&0].preview.text.ends_with("ls"));
        assert_eq!(app.workers[&1].preview.text, "hello world");
        assert!(
            app.chats
                .iter()
                .all(|c| c.session.review().is_none() && c.session.meter.calls == 0)
        );
        assert!(
            !serde_json::to_string(&app.snapshot())
                .unwrap()
                .contains("hello world")
        );
        let terminal = |text: &str| {
            Completion::parse(&serde_json::json!({"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","result":text,"usage":{"input_tokens":7,"output_tokens":3}}).to_string()).map(Reply::Model)
        };
        senders[0]
            .send(terminal(r#"{"molt":"shell","command":"ls","timeout_s":1}"#))
            .unwrap();
        app.stop();
        app.select(1);
        senders[1].send(terminal("hello world")).unwrap();
        app.poll(&ctx);
        a.publish(&ctx, Delta::Text("late"));
        app.poll(&ctx);
        assert!(app.workers.is_empty());
        assert_eq!(app.chats[0].session.meter.calls, 0);
        assert_eq!(app.chats[0].session.history.last().unwrap().text, "Stopped");
        assert!(app.chats[0].session.approve(1).is_none());
        assert!(app.interrupted[&0].text.ends_with("ls"));
        assert!(
            !serde_json::to_string(&app.snapshot())
                .unwrap()
                .contains("command")
        );
        assert_eq!(app.session().history[1].text, "hello world");
        assert_eq!(
            (app.session().meter.tokens, app.session().meter.calls),
            (10, 1)
        );
    }
    #[test]
    fn trash_cannot_reindex_a_pending_review_and_preserves_active_chat() {
        let ctx = Context::default();
        let mut app = Molt::new(&ctx, std::env::temp_dir());
        app.chats[0].trashed = true;
        app.chats[0].archived = true;
        app.new_chat(std::env::temp_dir());
        let s = &mut app.chats[1].session;
        s.submit("keep me".into(), None);
        let cmd = serde_json::json!({"molt":"shell","command":"echo pending","timeout_s":1});
        let frame = serde_json::json!({"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","result":cmd.to_string()});
        s.receive(Completion::parse(&frame.to_string()).map(Reply::Model));
        app.empty_trash();
        assert_eq!(app.chats.len(), 2);
        app.stop();
        app.empty_trash();
        assert_eq!((app.active, app.chats.len()), (0, 1));
        assert_eq!(app.session().history[0].text, "keep me");
        assert!(app.session().review().is_none());
    }
    #[test]
    fn concurrent_replies_stay_with_their_project() {
        let ctx = Context::default();
        let mut app = Molt::new(&ctx, std::env::temp_dir());
        app.chats[0].session.submit("old task".into(), None);
        app.new_chat(std::env::temp_dir().join("other"));
        app.chats[1].session.model = Model::new(provider::Provider::Ollama);
        app.chats[1].session.submit("new task".into(), None);
        for idx in [1, 0] {
            let (tx, inbox) = mpsc::channel();
            let msg = serde_json::json!({"type":"result","subtype":"success","stop_reason":"end_turn","is_error":false,"result":format!("answer {idx}")});
            tx.send(Completion::parse(&msg.to_string()).map(Reply::Model))
                .unwrap();
            app.workers.insert(
                idx,
                Worker {
                    mailbox: Default::default(),
                    preview: Default::default(),
                    inbox,
                    stop: Arc::new(AtomicBool::new(false)),
                    handle: thread::spawn(|| {}),
                    start: Instant::now(),
                    shell: false,
                },
            );
        }
        app.poll(&ctx);
        assert_eq!(app.active, 1);
        assert!(app.chats[0].unread);
        for (idx, chat) in app.chats.iter().enumerate() {
            assert_eq!(chat.session.history[1].text, format!("answer {idx}"));
        }
    }
}
