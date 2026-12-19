//! Desktop-only delivery. The native boundary gets a fixed label, an optional
//! person-assigned name and an opaque navigation target, never a Session.
use crate::{Chat, Molt, agent::Role};
use eframe::egui::{Context, ViewportCommand};
use serde::{Deserialize, Serialize};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc,
};
use tokio::sync::mpsc as queue;

#[cfg_attr(target_os = "macos", path = "notifications/macos.rs")]
#[cfg_attr(target_os = "linux", path = "notifications/linux.rs")]
#[cfg_attr(windows, path = "notifications/windows.rs")]
mod native;

// Native callbacks are scoped to this process. Reordering preserves the ID;
// restored chats (including backup copies) always get fresh IDs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ChatId(u64);

#[derive(Clone)]
pub struct Attention {
    id: ChatId,
    notified: bool,
}
impl Default for Attention {
    fn default() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            id: ChatId(NEXT.fetch_add(1, Ordering::Relaxed)),
            notified: false,
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    // A preference, not OS permission. Recheck without prompting on launch.
    pub enabled: bool,
    pub review: bool,
    pub finished: bool,
    pub failed: bool,
    pub hide_titles: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            review: true,
            finished: false,
            failed: true,
            hide_titles: true,
        }
    }
}

struct Notice {
    id: ChatId,
    title: String,
    message: &'static str,
}

enum Event {
    Ready,
    Unavailable,
    Open(ChatId),
}
#[derive(Clone)]
struct Events {
    ctx: Context,
    tx: mpsc::Sender<Event>,
}
impl Events {
    // Focus can change while a previous OS call is in flight. Discard any
    // backlog on disable or shutdown, rather than draining it to the OS.
    async fn next(&self, inbox: &mut queue::Receiver<Notice>) -> Option<Notice> {
        while let Some(note) = inbox.recv().await {
            if inbox.is_closed() {
                break;
            }
            if !self.ctx.input(|i| i.focused) {
                return Some(note);
            }
        }
        None
    }

    fn send(&self, event: Event) {
        if self.tx.send(event).is_ok() {
            self.ctx.request_repaint();
        }
    }
}

struct Channel {
    notices: queue::Sender<Notice>,
    events: mpsc::Receiver<Event>,
}

#[derive(Default, PartialEq)]
pub enum Status {
    #[default]
    Off,
    Checking,
    Ready,
    Unavailable,
}
#[derive(Default)]
pub struct Notifications {
    pub status: Status,
    channel: Option<Channel>,
}
impl Notifications {
    fn attach(&mut self, ctx: &Context) -> (queue::Receiver<Notice>, Events) {
        let (notices, inbox) = queue::channel(64);
        let (tx, events) = mpsc::channel();
        let sink = Events {
            ctx: ctx.clone(),
            tx,
        };
        self.status = Status::Checking;
        self.channel = Some(Channel { notices, events });
        (inbox, sink)
    }

    pub fn connect(&mut self, ctx: &Context, prompt: bool) {
        let (inbox, sink) = self.attach(ctx);
        if cfg!(test) {
            return;
        }
        if std::thread::Builder::new()
            .name("notifications".into())
            .spawn(move || {
                if let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    && runtime
                        .block_on(native::run(prompt, inbox, sink.clone()))
                        .is_ok()
                {
                    return;
                }
                sink.send(Event::Unavailable);
            })
            .is_err()
        {
            self.status = Status::Unavailable;
            self.channel = None;
        }
    }

    // Called only after Session::receive returns no follow-up job. Classify
    // the committed transition, not a streaming delta or a provider string.
    pub fn completed(&self, ctx: &Context, settings: &Settings, chat: &mut Chat) {
        if self.status != Status::Ready
            || !settings.enabled
            || chat.attention.notified
            || ctx.input(|i| i.focused)
        {
            return;
        }
        let (enabled, message) = if chat.session.review().is_some() {
            (settings.review, "Command awaiting review")
        } else if chat
            .session
            .history
            .last()
            .is_some_and(|e| e.role == Role::Assistant)
        {
            (settings.finished, "Answer finished")
        } else {
            (settings.failed, "Turn failed")
        };
        if !enabled {
            return;
        }
        // Never use Chat::title(): implicit, forked and recovered titles can
        // all include the first prompt. Legacy names have unknown provenance.
        let title = if !settings.hide_titles && chat.named && !chat.title.is_empty() {
            chat.title
                .chars()
                .filter(|c| !c.is_control())
                .take(90)
                .collect()
        } else {
            "Molt".into()
        };
        let note = Notice {
            id: chat.attention.id,
            title,
            message,
        };
        if let Some(channel) = &self.channel {
            chat.attention.notified = channel.notices.try_send(note).is_ok();
        }
    }
}

impl Molt {
    // Drain *after* rendering: input from the previous chat must never operate
    // the newly selected chat's composer or decision buttons in this frame.
    pub(crate) fn notification_events(&mut self, ctx: &Context) {
        while let Some(channel) = &self.notifications.channel {
            match channel.events.try_recv() {
                Err(mpsc::TryRecvError::Empty) => break,
                Ok(Event::Ready) => {
                    self.notifications.status = Status::Ready;
                    if !self.prefs.notifications.enabled {
                        self.prefs.notifications.enabled = true;
                        self.dirty();
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) | Ok(Event::Unavailable) => {
                    self.notifications.channel = None;
                    self.notifications.status = Status::Unavailable;
                    if self.prefs.notifications.enabled {
                        self.prefs.notifications.enabled = false;
                        self.dirty();
                    }
                }
                Ok(Event::Open(id)) => {
                    let Some(idx) = self
                        .chats
                        .values()
                        .find(|c| c.attention.id == id && !c.trashed && !c.settled && !c.retired)
                        .map(|c| c.id)
                    else {
                        continue;
                    };
                    self.select(idx);
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                    // winit uses xdg_activation for attention, not Focus, on Wayland.
                    #[cfg(target_os = "linux")]
                    ctx.send_viewport_cmd(ViewportCommand::RequestUserAttention(
                        eframe::egui::UserAttentionType::Informational,
                    ));
                }
            }
            ctx.request_repaint();
        }
    }
    pub(crate) fn viewed_chat(&mut self, ctx: &Context) {
        if self.dialog.is_none() && self.bench.confirm.is_none() && ctx.input(|i| i.focused) {
            self.chats[&self.active].attention.notified = false;
        }
    }
}

#[cfg(test)]
mod tests;
