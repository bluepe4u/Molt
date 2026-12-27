#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use molt::{agent, files, now, process, provider};
mod appearance;
mod art;
mod inbox;
mod live;
mod notifications;
mod store;
mod terminal;
mod ui;
mod workbench;

use agent::{Job, Limits, Policy, Reply, Session};
use eframe::egui::*;
use indexmap::IndexMap;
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
use uuid::Uuid as ChatId;

#[derive(Clone, Serialize, Deserialize)]
struct Chat {
    #[serde(default = "ChatId::new_v4")]
    id: ChatId,
    #[serde(skip)]
    attention: notifications::Attention,
    #[serde(default)]
    named: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tree: Option<workbench::Tree>,
    #[serde(default)]
    retired: bool,
    #[serde(skip)]
    checkpoint: bool,
    #[serde(skip)]
    review: ui::ReviewDraft,
    session: Session,
    draft: String,
    #[serde(skip)]
    queued: Option<String>,
    #[serde(default)]
    chat_only_draft: String,
    #[serde(default)]
    attachments: String,
    // Positions of the messages that started a turn. A message that steers a
    // running turn looks the same in the history and is not one of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    turn_starts: Vec<usize>,
    elapsed: Duration,
    title: String,
    pinned: bool,
    // Keep the schema-1 name readable by older desktops.
    #[serde(rename = "archived", alias = "settled")]
    settled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    snoozed_until: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    merged_tip: Option<String>,
    #[serde(default)]
    trashed: bool,
    unread: bool,
    updated: u64,
}
impl Chat {
    fn new(cwd: PathBuf) -> Self {
        Self {
            id: ChatId::new_v4(),
            attention: Default::default(),
            named: false,
            tree: None,
            retired: false,
            checkpoint: false,
            review: Default::default(),
            session: Session::new(cwd),
            draft: String::new(),
            queued: None,
            chat_only_draft: String::new(),
            attachments: String::new(),
            turn_starts: Vec::new(),
            elapsed: Duration::ZERO,
            title: String::new(),
            pinned: false,
            settled: false,
            snoozed_until: None,
            merged_tip: None,
            trashed: false,
            unread: false,
            updated: now(),
        }
    }
    /// Call after submitting, with the history's length from before it.
    fn turn_started(&mut self, at: usize) {
        // A refused submission adds no message.
        if self.session.history.len() > at {
            self.turn_starts.push(at);
        }
    }
    fn queue_ready(&self) -> bool {
        self.queued.is_some()
            && self
                .session
                .history
                .last()
                .is_some_and(|e| e.role == agent::Role::Assistant)
    }
    fn needs_review(&self) -> bool {
        self.session.review().is_some() || self.queue_ready()
    }
    fn restore_draft(&mut self, mut text: String) {
        if !self.draft().is_empty() {
            text.push_str("\n\n");
            text.push_str(self.draft());
        }
        *self.draft_mut() = text;
    }
    fn cancel_queue(&mut self) {
        if let Some(text) = self.queued.take() {
            self.restore_draft(text);
        }
    }
    fn cancel_steer(&mut self) {
        if let Some(text) = self.session.cancel_steer() {
            self.restore_draft(text);
        }
    }
    fn draft(&self) -> &String {
        if self.session.policy == Policy::ChatOnly {
            &self.chat_only_draft
        } else {
            &self.draft
        }
    }
    fn draft_mut(&mut self) -> &mut String {
        if self.session.policy == Policy::ChatOnly {
            &mut self.chat_only_draft
        } else {
            &mut self.draft
        }
    }
    fn has_draft(&self) -> bool {
        !self.draft.is_empty() || !self.chat_only_draft.is_empty() || !self.attachments.is_empty()
    }
    fn has_attachments(&self) -> bool {
        self.session.policy != Policy::ChatOnly && !self.attachments.is_empty()
    }
    fn message(&self) -> String {
        if self.has_attachments() {
            format!("{}{}", self.draft, self.attachments)
        } else {
            self.draft().clone()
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
struct PreviewChoice {
    model: Model,
    name: String,
}
#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct TurnBudgets {
    manual: usize,
    auto: usize,
    plan: usize,
    chat_only: usize,
    max_usd: Option<f64>,
}
impl Default for TurnBudgets {
    fn default() -> Self {
        let calls = Limits::default().max_calls;
        Self {
            manual: calls,
            auto: Limits::AUTO_CALLS,
            plan: calls,
            chat_only: calls,
            max_usd: None,
        }
    }
}
impl TurnBudgets {
    fn limits(&self, session: &Session) -> Limits {
        Limits {
            max_calls: match session.policy {
                Policy::Manual => self.manual,
                Policy::Auto | Policy::FullAccess => self.auto,
                Policy::Plan => self.plan,
                Policy::ChatOnly => self.chat_only,
            },
            max_usd: self.max_usd,
            ..Limits::for_turn(&session.model, session.policy)
        }
    }
    fn valid(&self) -> bool {
        [self.manual, self.auto, self.plan, self.chat_only]
            .into_iter()
            .all(|n| (1..=Limits::CALL_CEILING).contains(&n))
            && self
                .max_usd
                .is_none_or(|usd| (0.01..=100_000.).contains(&usd))
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq)]
struct Preferences {
    #[serde(default)]
    turn_budgets: TurnBudgets,
    #[serde(default)]
    notifications: notifications::Settings,
    // A missing preference denotes an existing profile, which keeps its choice.
    #[serde(default)]
    follow_system: bool,
    // The theme in use. While following the system it is the last one reported,
    // so the next launch and older builds open in it.
    light: bool,
    reduced: bool,
    font: u8,
    model: Model,
    #[serde(default, alias = "plan")]
    start_chat_only: bool,
    #[serde(default)]
    start_plan: bool,
    // A missing preference denotes an existing profile, never a new install.
    #[serde(default)]
    share_reads: bool,
    budget: u64,
    #[serde(default)]
    gateways: Vec<Model>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    chatgpt: Vec<PreviewChoice>,
    #[serde(default)]
    reviewers: Vec<Model>,
    #[serde(default)]
    favorites: Vec<Model>,
    #[serde(default)]
    recent: Vec<Model>,
    #[serde(default)]
    compact: bool,
    #[serde(default = "inbox::default_days")]
    settle_days: u16,
    #[serde(default)]
    idle_note: inbox::IdleNote,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            turn_budgets: Default::default(),
            notifications: Default::default(),
            follow_system: true,
            light: false,
            reduced: false,
            font: 14,
            model: Model::default(),
            start_chat_only: false,
            start_plan: false,
            share_reads: true,
            budget: 0,
            gateways: vec![],
            chatgpt: vec![],
            reviewers: vec![],
            favorites: vec![],
            recent: vec![],
            compact: false,
            settle_days: inbox::default_days(),
            idle_note: Default::default(),
        }
    }
}
impl Preferences {
    fn policy(&self) -> Policy {
        if self.start_chat_only {
            Policy::ChatOnly
        } else if self.start_plan {
            Policy::Plan
        } else {
            Policy::Manual
        }
    }
    fn reviewer_id(&self, provider: provider::Provider) -> Option<&str> {
        self.reviewers
            .iter()
            .find(|m| m.provider == provider)
            .map(|m| m.id.as_str())
    }
    fn enabled(&self, model: &Model) -> bool {
        if model.provider.retired() {
            return false;
        }
        model.valid()
            && (provider::Provider::ACTIVE.contains(&model.provider)
                || self.gateways.iter().any(|m| m.same_route_model(model)))
    }
    fn forget_gateway(&mut self, model: &Model) {
        self.reviewers.retain(|m| !m.same_route_model(model));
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
#[derive(Clone, Copy, PartialEq, Eq)]
enum Delivery {
    Here,
    Background,
    Queued,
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
    ConfirmFullAccess,
    Search,
    Plan,
    Actions,
    Rename,
    Snooze,
    Boundaries,
    Session,
    Model,
    Project,
    Policy,
}
struct Molt {
    notifications: notifications::Notifications,
    appearance: appearance::Appearance,
    chats: IndexMap<ChatId, Chat>,
    active: ChatId,
    workers: BTreeMap<ChatId, Worker>,
    interrupted: BTreeMap<ChatId, live::Preview>,
    // UI-only delivery metadata. Never enters history, context or exports.
    shell_times: BTreeMap<(ChatId, usize), Duration>,
    acknowledged: Option<(ChatId, Instant)>,
    brand: art::Brand,
    mascot: TextureHandle,
    splash: Option<Instant>,
    wave: Option<Instant>,
    sidebar: Option<bool>,
    focus: bool,
    prefs: Preferences,
    store: Option<Store>,
    data_busy: bool,
    data_note: Option<Result<String, String>>,
    save_due: Option<Instant>,
    save_error: Option<String>,
    warning: Option<String>,
    dialog: Option<Dialog>,
    page: ui::Page,
    setup: ui::Setup,
    overlay: ui::Overlay,
    activity: Option<usize>,
    picker: ui::ModelPicker,
    search: String,
    collapsed: BTreeSet<PathBuf>,
    inbox: inbox::Inbox,
    bench: workbench::Workbench,
    turns: workbench::Turns,
    write: Option<workbench::Write>,
}
impl Molt {
    fn new(ctx: &Context, project: Option<PathBuf>) -> Self {
        art::fonts(ctx);
        let mut app = Self {
            notifications: Default::default(),
            appearance: Default::default(),
            chats: IndexMap::new(),
            active: ChatId::nil(),
            workers: BTreeMap::new(),
            interrupted: BTreeMap::new(),
            shell_times: BTreeMap::new(),
            acknowledged: None,
            brand: art::brand(ctx),
            mascot: art::pip_texture(ctx),
            splash: Some(Instant::now()),
            wave: None,
            sidebar: None,
            focus: true,
            prefs: Preferences::default(),
            store: None,
            data_busy: false,
            data_note: None,
            save_due: None,
            save_error: None,
            warning: None,
            dialog: None,
            page: Default::default(),
            setup: Default::default(),
            overlay: Default::default(),
            activity: None,
            picker: Default::default(),
            search: String::new(),
            collapsed: BTreeSet::new(),
            inbox: inbox::Inbox::default(),
            bench: Default::default(),
            turns: Default::default(),
            write: None,
        };
        let mut saved = Snapshot::default();
        if !cfg!(test) {
            match std::env::home_dir()
                .ok_or_else(|| "No user storage directory".to_owned())
                .and_then(|home| Store::open(&home.join(".molt"), ctx.clone()))
            {
                Ok((store, state)) => {
                    app.setup.first_run = state.chats.is_empty();
                    app.store = Some(store);
                    saved = state;
                }
                Err(e) => {
                    saved.prefs.share_reads = false;
                    app.warning = Some(format!("Not saving • {e}"));
                }
            }
        }
        app.prefs = saved.prefs;
        if app.prefs.notifications.enabled {
            app.notifications.connect(ctx, false);
        }
        // Only the schema-1 wire format refers to a position in the saved array.
        if let Some(chat) = saved.chats.get(saved.active) {
            app.active = chat.id;
        }
        app.chats = saved.chats.into_iter().map(|c| (c.id, c)).collect();
        app.start_project(project);
        app.inbox.check_merges = true;
        if app.reduced() {
            app.splash = None;
        }
        art::style(ctx, app.prefs.light);
        app
    }
    fn start_project(&mut self, project: Option<PathBuf>) {
        let Some(cwd) = project else {
            if self.chats.is_empty() {
                self.new_chat(PathBuf::new());
            }
            return;
        };
        if !self.chats.is_empty() && self.session().cwd() == cwd {
            return;
        }
        if let Some(chat) = self
            .chats
            .values()
            .rfind(|c| c.in_inbox() && !c.retired && c.session.cwd() == cwd)
        {
            // Persist a launcher selection just like a sidebar selection, even
            // when the person never edits the restored draft.
            self.select(chat.id);
        } else {
            self.new_chat(cwd);
        }
    }
    fn motion_disabled() -> bool {
        std::env::var("MOLT_REDUCED_MOTION").as_deref() == Ok("1")
    }
    fn reduced(&self) -> bool {
        self.prefs.reduced || Self::motion_disabled()
    }
    fn session(&self) -> &Session {
        &self.chats[&self.active].session
    }
    #[cfg(test)]
    fn busy(&self) -> bool {
        self.running(self.active)
    }
    fn running(&self, id: ChatId) -> bool {
        self.workers.contains_key(&id) || self.chats[&id].needs_review()
    }
    fn select(&mut self, id: ChatId) {
        if self
            .chats
            .get(&self.active)
            .is_some_and(|c| c.tree.is_some())
        {
            self.inbox.check_merges = true;
        }
        self.active = id;
        self.activity = None;
        self.inbox.selected.clear();
        let chat = &mut self.chats[&id];
        chat.trashed = false;
        chat.unread = false;
        chat.settled = false;
        chat.snoozed_until = None;
        chat.updated = now();
        self.dismiss_dialog();
        self.bench.close();
        self.dirty();
    }
    fn insert_chat(&mut self, mut chat: Chat) -> ChatId {
        // A new or recovered chat must never replace an existing session.
        while self.chats.contains_key(&chat.id) {
            chat.id = ChatId::new_v4();
        }
        let id = chat.id;
        self.chats.insert(id, chat);
        id
    }
    fn new_chat(&mut self, cwd: PathBuf) {
        let id = if let Some(chat) = self.chats.values().find(|c| {
            c.in_inbox()
                && !c.retired
                && c.session.cwd() == cwd
                && c.session.history.is_empty()
                && !c.has_draft()
                && c.session.boundaries.is_empty()
                && !c.session.policy.runs_unattended()
                && c.title.is_empty()
        }) {
            chat.id
        } else {
            let assigned = self
                .chats
                .values()
                .find(|c| !c.retired && c.session.cwd() == cwd && c.tree.is_some())
                .and_then(|c| c.tree.clone());
            let mut chat = Chat::new(cwd);
            chat.tree = assigned;
            chat.session.model = self.prefs.model.clone();
            if chat.session.has_project() {
                chat.session.policy = self.prefs.policy();
            }
            self.insert_chat(chat)
        };
        self.select(id);
    }
    fn fork_chat(&mut self, id: ChatId) {
        if self.running(id) || self.chats[&id].retired {
            return;
        }
        let Some(session) = self.chats[&id].session.fork() else {
            return;
        };
        let mut chat = Chat::new(session.cwd().to_owned());
        chat.tree = self.chats[&id].tree.clone();
        chat.session = session;
        chat.title = format!(
            "Fork · {}",
            self.chats[&id].title().chars().take(80).collect::<String>()
        );
        let id = self.insert_chat(chat);
        self.select(id);
    }
    fn projects(&self) -> Vec<PathBuf> {
        let mut projects = Vec::new();
        for c in self.chats.values() {
            if c.retired || !c.session.has_project() {
                continue;
            }
            let p = c.session.cwd();
            if !projects.iter().any(|o: &PathBuf| o == p) {
                projects.push(p.to_owned());
            }
        }
        projects
    }
    fn dirty(&mut self) {
        if self.store.is_some() {
            // Continuous typing must not postpone saving indefinitely.
            self.save_due
                .get_or_insert_with(|| Instant::now() + Duration::from_millis(350));
        }
    }
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            active: self.chats.get_index_of(&self.active).expect("active chat"),
            chats: self.chats.values().cloned().collect(),
            prefs: self.prefs.clone(),
        }
    }
    // Save held text as ordinary unsent drafts in the crash-recovery copy only.
    // Never serialize a queue, steering intent, preview, approval or worker.
    fn autosave(&self) -> Snapshot {
        self.recovery_snapshot(None)
    }
    fn recovery_snapshot(&self, starting: Option<ChatId>) -> Snapshot {
        let mut copy = self.snapshot();
        for chat in &mut copy.chats {
            chat.cancel_steer();
            chat.cancel_queue();
            if starting == Some(chat.id) || self.workers.contains_key(&chat.id) {
                chat.session.end(
                    "Interrupted before completion. Check the last result before repeating work."
                        .into(),
                );
            } else if chat.session.review().is_some() {
                // end records "Not run: <script>" before its closing message.
                // Keep just that notice so Edit in new chat can find the user message.
                chat.session.end(String::new());
                chat.session.history.pop_if(|entry| entry.text.is_empty());
            }
        }
        copy
    }
    fn persist(&mut self, ctx: &Context) {
        while let Some(update) = self.store.as_ref().and_then(Store::update) {
            match update {
                store::Update::SaveFailed(e) => {
                    self.save_error = Some(e);
                    self.save_due
                        .get_or_insert_with(|| Instant::now() + Duration::from_secs(5));
                }
                store::Update::Recovered => self.save_error = None,
                store::Update::Finished(result) => {
                    self.data_busy = false;
                    self.data_note = Some(result.map(|(note, chats)| {
                        if !chats.is_empty() {
                            for chat in chats {
                                self.insert_chat(chat);
                            }
                            self.save_due = Some(Instant::now());
                        }
                        note
                    }));
                }
            }
        }
        if let (Some(store), Some(due)) = (&self.store, self.save_due) {
            if due <= Instant::now() && store.save(self.autosave()) {
                self.save_due = None;
            } else {
                ctx.request_repaint_after(
                    due.saturating_duration_since(Instant::now())
                        .max(Duration::from_millis(100)),
                );
            }
        }
    }
    // All new turns, including a background chat's queued turn, use the same
    // readiness and consent checks. Never change selection for queued work.
    fn send_message(
        &mut self,
        ctx: &Context,
        id: ChatId,
        delivery: Delivery,
        confirmation: Option<(provider::Consent, Limits)>,
    ) -> bool {
        let chat = &self.chats[&id];
        let limits = self.prefs.turn_budgets.limits(&chat.session);
        if !limits.valid() || confirmation.is_some_and(|(_, shown)| shown != limits) {
            return false;
        }
        let consent = confirmation.map(|(grant, _)| grant);
        if self.workers.contains_key(&id)
            || chat.session.review().is_some()
            || match delivery {
                Delivery::Queued => !chat.queue_ready(),
                _ => chat.queued.is_some(),
            }
            || (delivery == Delivery::Background && !chat.session.history.is_empty())
            || (delivery != Delivery::Queued && id != self.active)
            || self.workspace_locked_for(id)
            || (id == self.active && self.bench.confirm.is_some())
            || self.setup.blocked(chat.session.model.provider).is_some()
            || !self.prefs.enabled(&chat.session.model)
            || !chat.session.model.authorized(consent)
        {
            return false;
        }
        let chat = &mut self.chats[&id];
        let text = chat.queued.as_ref().unwrap_or_else(|| chat.draft());
        let attach = delivery != Delivery::Queued && chat.has_attachments();
        if text.trim().is_empty() && !attach {
            return false;
        }
        self.prefs.remember(&chat.session.model);
        let text = chat
            .queued
            .take()
            .unwrap_or_else(|| std::mem::take(chat.draft_mut()));
        let attachments = if attach {
            std::mem::take(&mut chat.attachments)
        } else {
            String::new()
        };
        chat.session.reviewer_id = self
            .prefs
            .reviewer_id(chat.session.model.provider)
            .map(str::to_owned);
        chat.session.task_worktree = chat.tree.is_some();
        let start = chat.session.history.len();
        let job = chat.session.submit_with_limits(
            text,
            &attachments,
            consent,
            self.prefs.share_reads,
            limits,
        );
        chat.turn_started(start);
        self.launch(ctx, id, job);
        if delivery == Delivery::Background {
            self.new_chat(self.chats[&id].session.cwd().to_owned());
        } else if self.active == id {
            self.focus = true;
        }
        true
    }
    fn launch(&mut self, ctx: &Context, id: ChatId, job: Job) {
        // Run once is the only UI action that launches a shell. Replace the
        // waiting card's "Not run" notice before that shell can start.
        let saved = if job.running_shell() {
            self.store
                .as_ref()
                .map(|store| store.save_before_run(self.recovery_snapshot(Some(id))))
        } else {
            None
        };
        self.start_worker(ctx, id, job, saved);
    }
    fn start_worker(&mut self, ctx: &Context, id: ChatId, job: Job, saved: Option<store::SaveAck>) {
        assert!(!self.workers.contains_key(&id));
        self.chats[&id].updated = now();
        self.dirty();
        ctx.request_repaint();
        let shell = job.running_shell();
        self.interrupted.remove(&id);
        self.acknowledged = None;
        let mailbox = live::Mailbox::default();
        let stream = mailbox.clone();
        let (tx, inbox) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let ctx = ctx.clone();
        let chat = &self.chats[&id];
        let checkpoints = chat.checkpoint || chat.session.policy == Policy::Auto;
        let chat_worktree = chat.tree.is_some();
        let check_folder = checkpoints
            && !chat_worktree
            && matches!(chat.session.policy, Policy::Manual | Policy::Auto);
        let root = chat.session.cwd().to_owned();
        let vault = self.store.as_ref().map(|s| s.root.clone());
        // Never put the user's first prompt (the implicit chat title) in the file journal.
        let label = format!(
            "{} · call {}",
            chat.tree
                .as_ref()
                .map_or_else(|| "Shell".into(), |t| t.branch()),
            chat.session.meter.calls
        );
        let turn = chat.turn_starts.last().map(|&start| workbench::TurnId {
            chat: id,
            start,
            command: chat.session.history.len().saturating_sub(1),
        });
        let publish = self.turns.publisher(root.clone());
        let handle = thread::spawn(move || {
            let result = (|| {
                if let Some(saved) = saved {
                    saved
                        .recv()
                        .map_err(|_| "Command not run. The storage worker stopped.")?
                        .map_err(|e| format!("Command not run. Could not save chat: {e}"))?;
                    if flag.load(Ordering::Relaxed) {
                        return Err("Stopped".into());
                    }
                }
                let checkpoint = if job.reviewed_without_checkpoint() {
                    if chat_worktree || !files::plain_folder(&root) {
                        return Err("Command not run. Folder changed since review.".into());
                    }
                    None
                } else if shell && checkpoints {
                    Some(
                        workbench::Capture::begin(
                            &root,
                            vault
                                .as_deref()
                                .ok_or("Checkpoint storage unavailable. Command not run.")?,
                            label,
                            &flag,
                        )
                        .map_err(|e| format!("Command not run. Checkpoint failed: {e}"))?
                        .for_turn(turn),
                    )
                } else {
                    None
                };
                let result = if cfg!(test) {
                    job.run_with(&flag, |_, _| {
                        Err("Live providers disabled during desktop tests".into())
                    })
                } else {
                    let wake = ctx.clone();
                    job.run_streaming(&flag, move |delta| stream.publish(&wake, delta))
                };
                if let Some(checkpoint) = checkpoint {
                    publish(checkpoint.finish().map_err(|e| {
                        format!("Command may have changed files. Checkpoint unavailable: {e}")
                    })?);
                }
                if check_folder {
                    result.map(|reply| reply.check_checkpoint_root(&root))
                } else {
                    result
                }
            })();
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        self.workers.insert(
            id,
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
        for (&id, worker) in &mut self.workers {
            worker.mailbox.update(&mut worker.preview);
            let chat = &mut self.chats[&id];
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
            ready.push((id, result));
        }
        for (id, result) in ready {
            let mut worker = self.workers.remove(&id).unwrap();
            self.inbox.check_merges |= worker.shell;
            if worker.shell && self.session().cwd() == self.chats[&id].session.cwd() {
                self.bench.reload_points(ctx);
            }
            worker.mailbox.update(&mut worker.preview);
            let offset = self.chats[&id].session.history.len();
            if matches!(result, Ok(Reply::Shell { .. })) {
                self.shell_times
                    .insert((id, offset), worker.start.elapsed());
            }
            if worker.shell && result.is_err() {
                // The checkpoint may have been written before the failure.
                self.turns.reload();
            }
            if result.is_err() && !worker.preview.empty() {
                self.interrupted
                    .insert(id, std::mem::take(&mut worker.preview));
            }
            // Both a reviewer and a Full access agent reply can launch a writer.
            let session = &self.chats[&id].session;
            let writer_busy = (session.judging() || session.policy == Policy::FullAccess)
                && (self.workspace_locked_for(id) || self.writer_at(self.chats[&id].session.cwd()));
            let chat = &mut self.chats[&id];
            if result.is_err() {
                chat.cancel_steer();
            }
            if let Some(job) = chat.session.receive_with_writer(result, writer_busy) {
                // Auto and Full access go straight from one worker to the next.
                // Neither has a waiting card to replace on disk.
                self.start_worker(ctx, id, job, None)
            } else {
                if chat.session.review().is_none() && chat.queued.is_some() {
                    // Only a terminal assistant entry can release the queue.
                    // A new paid turn waits here for its own confirmation.
                    if !chat.queue_ready() {
                        chat.cancel_queue();
                    } else if chat.session.model.authorized(None) {
                        if self.send_message(ctx, id, Delivery::Queued, None) {
                            continue;
                        }
                        self.chats[&id].cancel_queue();
                    }
                }
                self.chats[&id].unread = id != self.active;
                if !worker.stop.load(Ordering::Relaxed) {
                    self.notifications.completed(
                        ctx,
                        &self.prefs.notifications,
                        &mut self.chats[&id],
                    );
                }
                if id == self.active {
                    let session = self.session();
                    if !self.reduced()
                        && (session.review().is_some()
                            || session
                                .history
                                .last()
                                .is_some_and(|entry| entry.role == agent::Role::Assistant))
                    {
                        self.acknowledged = Some((id, Instant::now()));
                    }
                    self.focus = true;
                }
            }
            self.dirty();
        }
        self.inbox.check_merges |= self.bench.terminals.poll();
        self.inbox.check_merges |= self.bench.poll(ctx);
        if let Some(result) = self.write.as_ref().and_then(workbench::Write::poll) {
            let source = self.write.take().unwrap().root;
            self.complete_write(ctx, source, result);
            self.inbox.check_merges = true;
            self.turns.reload();
        }
        self.turns.poll(
            ctx,
            self.chats[&self.active].session.cwd(),
            self.store.as_ref().map(|s| s.root.as_path()),
        );
    }
    fn workspace_locked(&self) -> bool {
        self.workspace_locked_for(self.active)
    }
    fn workspace_locked_for(&self, id: ChatId) -> bool {
        let chat = &self.chats[&id];
        chat.retired
            || self
                .write
                .as_ref()
                .is_some_and(|w| w.touches(chat.session.cwd()))
    }
    fn writer(&self) -> bool {
        self.writer_at(self.session().cwd())
    }
    fn writer_at(&self, root: &std::path::Path) -> bool {
        self.bench.terminals.active(root)
            || self
                .workers
                .iter()
                .any(|(i, w)| w.shell && workbench::overlaps(self.chats[i].session.cwd(), root))
    }
    fn occupied(&self, path: &std::path::Path) -> bool {
        self.bench.terminals.active(path)
            || self
                .chats
                .values()
                .any(|c| self.running(c.id) && workbench::overlaps(c.session.cwd(), path))
    }
    fn workspace_panel(&mut self, ui: &mut Ui) {
        use workbench::Action;
        let root = self.session().cwd().to_owned();
        let vault = self.store.as_ref().map(|s| s.root.clone());
        let blocked = self.write.is_some()
            || self.data_busy
            || self.chats[&self.active].retired
            || self.occupied(&root);
        if let Some(text) =
            self.bench
                .panel(ui, &mut self.chats[&self.active], vault.as_deref(), blocked)
            && self.session().policy != Policy::ChatOnly
        {
            self.chats[&self.active].attachments.push_str(&text);
            self.focus = true;
            self.dirty();
        }
        if let Some(action) = self.bench.submitted.take() {
            let unsafe_target = match &action {
                Action::Terminal(folder, script) => {
                    folder != &root
                        || !agent::reviewable_folder(folder)
                        || !agent::reviewable_script(script)
                }
                Action::Remove(tree, _) => {
                    self.occupied(&tree.parent)
                        || self.chats[&self.active].tree.as_ref() != Some(tree)
                }
                Action::Create(tree, _) => !tree.path().is_ok_and(|p| !self.occupied(&p)),
                _ => false,
            };
            if blocked || unsafe_target {
                self.bench.write_failed(
                    root,
                    "Finish related tasks and reviews before changing this workspace.".into(),
                );
                return;
            }
            if let Action::Terminal(_, script) = action {
                self.bench.terminals.start(ui.ctx(), root, script);
            } else {
                self.write = Some(workbench::Write::start(ui.ctx(), root, vault, action));
            }
        }
    }
    fn complete_write(
        &mut self,
        ctx: &Context,
        root: PathBuf,
        result: Result<workbench::Effect, String>,
    ) {
        use workbench::Effect;
        let here = self.session().cwd() == root;
        match result {
            Err(e) => self.bench.write_failed(root, e),
            Ok(Effect::Refresh(view)) => {
                if here && self.bench.open {
                    self.bench.show_view(ctx, &root, view);
                }
            }
            Ok(Effect::Created(path, tree)) => {
                let mut chat = Chat::new(path);
                chat.title = tree.branch();
                chat.tree = Some(tree);
                chat.session.model = self.prefs.model.clone();
                chat.session.policy = self.prefs.policy();
                let id = self.insert_chat(chat);
                if here && self.dialog.is_none() {
                    self.select(id);
                } else {
                    self.warning = Some("Worktree created. Open the new task in Activity.".into());
                }
                self.dirty();
            }
            Ok(Effect::Removed(tree)) => {
                self.bench.terminals.forget(&root);
                for chat in self.chats.values_mut() {
                    if chat.session.cwd().starts_with(&root) {
                        chat.tree = None;
                        chat.retired = true;
                        chat.settled = !chat.pinned;
                        chat.snoozed_until = None;
                        chat.checkpoint = false;
                    }
                }
                if self.session().cwd().starts_with(&root) {
                    self.new_chat(tree.parent.clone());
                }
                self.warning = Some(format!(
                    "Worktree removed. Kept branch {} and chat history.",
                    tree.branch()
                ));
                self.dirty();
            }
        }
    }
    fn stop(&mut self) {
        if let Some(worker) = self.workers.get(&self.active) {
            worker.stop.store(true, Ordering::Relaxed)
        } else if self.chats[&self.active].needs_review() {
            let chat = &mut self.chats[&self.active];
            chat.cancel_queue();
            if chat.session.review().is_some() {
                chat.review = Default::default();
                chat.session.end("Command denied.".into());
            }
            self.focus = true;
            self.dirty();
        }
    }
    // Before anything is painted, so no frame mixes two themes.
    fn follow_system(&mut self, ctx: &Context) {
        if !self.prefs.follow_system {
            self.appearance = Default::default();
            return;
        }
        let Some(theme) = self.appearance.theme(ctx) else {
            return;
        };
        let light = theme == Theme::Light;
        if light != self.prefs.light {
            self.prefs.light = light;
            art::style(ctx, light);
            self.dirty();
        }
    }
    fn show(&mut self, ctx: &Context) {
        self.follow_system(ctx);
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
                    .show(ctx, |ui| {
                        art::intro(ui, self.mascot.id(), t, self.prefs.light)
                    });
                return;
            }
            self.splash = None;
            self.focus = true;
        }
        let was_running = self.running(self.active);
        if self.dialog.is_none()
            && !Popup::is_any_open(ctx)
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            if self.bench.confirm.take().is_some() {
                self.focus = true;
            } else if self.running(self.active) {
                // Non-modal drawers must not intercept Stop or Deny.
                self.stop();
            } else if !self.inbox.selected.is_empty() {
                self.inbox.selected.clear();
            } else if self.warning.take().is_some() {
                self.focus = true;
            } else if self.bench.open || self.activity.is_some() {
                self.close_drawer();
            }
        }
        self.poll(ctx);
        self.update_inbox(ctx);
        // A key pressed on the busy composer must not submit a newly restored
        // draft if this frame also handled Stop, denial or a worker failure.
        let allow_send_key = !was_running || self.running(self.active);
        self.viewed_chat(ctx);
        self.desktop(ctx, allow_send_key);
        self.notification_events(ctx);
        self.persist(ctx);
    }
}
impl Drop for Molt {
    fn drop(&mut self) {
        for w in self.workers.values() {
            w.stop.store(true, Ordering::Relaxed);
        }
        self.bench.terminals.shutdown();
        self.overlay.shutdown();
        if let Some(write) = self.write.take() {
            let root = write.root.clone();
            if let Some(result) = write.finish() {
                self.complete_write(&Context::default(), root, result);
            }
        }
        for (id, w) in std::mem::take(&mut self.workers) {
            let _ = w.handle.join();
            self.chats[&id].cancel_steer();
            self.chats[&id].session.end("Stopped on exit.".into());
        }
        for c in self.chats.values_mut() {
            c.cancel_queue();
            if c.session.review().is_some() {
                c.session.end("Review dismissed on exit.".into());
            }
        }
        if let Some(store) = self.store.take() {
            store.finish(self.snapshot(), |error| {
                if cfg!(test) { panic!("{error}"); }
                rfd::MessageDialog::new()
                    .set_level(rfd::MessageLevel::Error)
                    .set_title("Molt couldn’t save before quitting")
                    .set_description(format!("{error}\n\nFix the storage problem and retry saving? Choosing No loses changes since the last successful save."))
                    .set_buttons(rfd::MessageButtons::YesNo)
                    .show() == rfd::MessageDialogResult::Yes
            });
        }
    }
}
impl eframe::App for Molt {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.show(ctx);
    }
}

fn launch_project(arg: Option<std::ffi::OsString>) -> std::io::Result<Option<PathBuf>> {
    // Older Windows and Linux shortcuts passed --choose-project. Treat those
    // like a normal launch, never as a request to open the launcher's cwd.
    let Some(arg) = arg.filter(|arg| arg != "--choose-project") else {
        return Ok(None);
    };
    let path = PathBuf::from(arg).canonicalize()?;
    if !path.is_dir() {
        return Err(std::io::Error::other(
            "Provide a project folder, not a file",
        ));
    }
    Ok(Some(path))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arg = std::env::args_os().nth(1);
    if arg.as_deref() == Some(std::ffi::OsStr::new("--version")) {
        println!("Molt {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    // A GUI shortcut's working directory is not a project selection.
    let bundled =
        cfg!(target_os = "macos") && std::env::current_exe()?.ends_with("Contents/MacOS/molt");
    let project = launch_project(arg)?;
    // Keep the bundle's multi-resolution, inset Dock icon when launched as a Mac app.
    let icon = if bundled {
        Default::default()
    } else {
        art::APP_ICON.clone()
    };
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_app_id("molt")
            .with_icon(icon)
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
        Box::new(move |cc| Ok(Box::new(Molt::new(&cc.egui_ctx, project)))),
    )?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use agent::Completion;
    #[test]
    fn folderless_launch_and_legacy_shortcuts_preserve_chat_only_drafts() {
        let ctx = Context::default();
        let root = tempfile::tempdir().unwrap();
        let profile = root.path().join("profile");
        let mut app = Molt::new(&ctx, launch_project(None).unwrap());
        assert!(!app.session().has_project());
        assert_eq!(app.session().policy, Policy::ChatOnly);
        assert!(app.projects().is_empty() && !app.bench.open && app.dialog.is_none());
        let first = app.active;
        *app.chats[&first].draft_mut() = "keep private".into();
        let launch = launch_project(Some("--choose-project".into())).unwrap();
        assert!(launch.is_none());
        app.start_project(launch);
        assert_eq!(app.active, first);
        let project = launch_project(Some(root.path().into())).unwrap();
        app.start_project(project);
        assert_eq!(app.session().policy, Policy::Manual);
        assert!(app.chats[&app.active].draft().is_empty());
        assert_eq!(app.projects(), [root.path().canonicalize().unwrap()]);
        assert!(!workbench::overlaps(
            app.session().cwd(),
            app.chats[&first].session.cwd()
        ));
        app.select(first);
        let (store, _) = Store::open(&profile, ctx.clone()).unwrap();
        store.finish(app.snapshot(), |e| panic!("{e}"));
        let (_store, saved) = Store::open(&profile, ctx).unwrap();
        let chat = &saved.chats[saved.active];
        assert_eq!(chat.id, first);
        assert!(!chat.session.has_project());
        assert_eq!(chat.draft(), "keep private");
    }
    #[test]
    fn explicit_project_restores_the_draft_and_schedules_a_save() {
        let ctx = Context::default();
        let root = tempfile::tempdir().unwrap();
        let first = root.path().join("first");
        let second = root.path().join("second");
        let mut app = Molt::new(&ctx, Some(first.clone()));
        app.chats[0].draft = "keep this draft".into();
        app.new_chat(second);
        app.store = Some(Store::open(&root.path().join("profile"), ctx).unwrap().0);
        app.start_project(None);
        assert_eq!(app.active, app.chats[1].id);
        assert!(app.save_due.is_none());
        app.start_project(Some(first));
        assert_eq!(app.chats.len(), 2);
        assert_eq!(app.chats[&app.active].draft, "keep this draft");
        assert!(app.save_due.is_some());
    }
    #[test]
    fn interleaved_streams_stop_beats_queued_proposal_and_usage_is_terminal() {
        use agent::Delta;
        let ctx = Context::default();
        let mut app = Molt::new(&ctx, Some(std::env::temp_dir()));
        let first = app.active;
        app.new_chat(std::env::temp_dir().join("another"));
        let second = app.active;
        let mut senders = vec![];
        for id in [first, second] {
            let session = &mut app.chats[&id].session;
            session.policy = Policy::Plan;
            session.submit("offline task".into(), None);
            let (tx, inbox) = mpsc::sync_channel(1);
            senders.push(tx);
            app.workers.insert(
                id,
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
        let a = app.workers[&first].mailbox.clone();
        let b = app.workers[&second].mailbox.clone();
        a.publish(&ctx, Delta::Progress("Checking the fixture"));
        a.publish(&ctx, Delta::Text(r#"{"molt":"shell","command":"#));
        b.publish(&ctx, Delta::Text("hello "));
        app.poll(&ctx);
        app.chats.swap_indices(0, 1);
        assert_eq!(app.active, second);
        app.select(first);
        a.publish(&ctx, Delta::Text("ls"));
        b.publish(&ctx, Delta::Text("world"));
        app.poll(&ctx);
        assert!(app.workers[&first].preview.text.ends_with("ls"));
        assert_eq!(app.workers[&second].preview.text, "hello world");
        assert!(app.workers[&second].preview.progress.is_empty());
        assert!(
            app.chats
                .values()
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
        app.select(second);
        senders[1].send(terminal("hello world")).unwrap();
        app.poll(&ctx);
        a.publish(&ctx, Delta::Text("late"));
        app.poll(&ctx);
        assert!(app.workers.is_empty());
        assert_eq!(app.chats[&first].session.meter.calls, 0);
        assert_eq!(
            app.chats[&first].session.history.last().unwrap().text,
            "Stopped"
        );
        assert!(app.chats[&first].session.approve(1).is_none());
        assert!(app.interrupted[&first].text.ends_with("ls"));
        assert_eq!(app.interrupted[&first].progress, "Checking the fixture");
        assert!(
            !serde_json::to_string(&app.snapshot())
                .unwrap()
                .contains("Checking the fixture")
        );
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
    fn empty_trash_preserves_unrelated_review_and_cleans_only_deleted_metadata() {
        let ctx = Context::default();
        let mut app = Molt::new(&ctx, Some(std::env::temp_dir()));
        app.chats[0].trashed = true;
        app.chats[0].settled = true;
        app.new_chat(std::env::temp_dir());
        let deleted = app.chats[0].id;
        let kept = app.active;
        for id in [deleted, kept] {
            app.interrupted.insert(id, Default::default());
            app.shell_times.insert((id, 1), Duration::from_secs(2));
        }
        app.acknowledged = Some((kept, Instant::now()));
        let s = &mut app.chats[&kept].session;
        s.submit("keep me".into(), None);
        s.receive(Ok(Reply::Model(Completion::shell(
            "echo pending".to_owned(),
            1,
        ))));
        // Even a malformed Trash selection cannot delete a live review.
        app.chats[&kept].trashed = true;
        app.new_chat(std::env::temp_dir().join("other"));
        app.empty_trash();
        assert_eq!(app.chats.len(), 3);
        app.select(kept);
        app.empty_trash();
        assert_eq!((app.active, app.chats.len()), (kept, 2));
        assert!(!app.chats.contains_key(&deleted));
        assert_eq!(app.interrupted.keys().copied().collect::<Vec<_>>(), [kept]);
        assert_eq!(
            app.shell_times.keys().copied().collect::<Vec<_>>(),
            [(kept, 1)]
        );
        assert_eq!(app.acknowledged.unwrap().0, kept);
        assert_eq!(app.session().review().unwrap().command, "echo pending");
        app.stop();
        assert_eq!(app.session().history[0].text, "keep me");
        assert!(app.session().review().is_none());
    }
    #[test]
    fn concurrent_replies_stay_with_their_project() {
        let ctx = Context::default();
        let mut app = Molt::new(&ctx, Some(std::env::temp_dir()));
        let deleted = app.active;
        app.chats[&deleted].trashed = true;
        app.chats[&deleted].settled = true;
        app.new_chat(std::env::temp_dir());
        let first = app.active;
        app.chats[&first].session.submit("old task".into(), None);
        app.new_chat(std::env::temp_dir().join("other"));
        let second = app.active;
        app.chats[&second].session.model = Model::new(provider::Provider::Ollama);
        app.chats[&second].session.submit("new task".into(), None);
        for (idx, id) in [(1, second), (0, first)] {
            let (tx, inbox) = mpsc::channel();
            let msg = serde_json::json!({"type":"result","subtype":"success","stop_reason":"end_turn","is_error":false,"result":format!("answer {idx}")});
            tx.send(Completion::parse(&msg.to_string()).map(Reply::Model))
                .unwrap();
            app.workers.insert(
                id,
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
        app.chats[&first].trashed = true;
        app.empty_trash();
        assert_eq!(app.chats.len(), 3);
        app.chats[&first].trashed = false;
        app.empty_trash();
        assert_eq!(app.chats.len(), 2);
        assert_eq!(app.active, second);
        app.poll(&ctx);
        assert!(app.chats[&first].unread);
        for (idx, chat) in app.chats.values().enumerate() {
            assert_eq!(chat.session.history[1].text, format!("answer {idx}"));
        }
    }
}
