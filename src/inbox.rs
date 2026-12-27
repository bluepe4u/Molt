//! Desktop organization only. A chat's position is derived from live session state.
use super::*;

pub const fn default_days() -> u16 {
    3
}

/// Say once that idle chats leave the sidebar: from the first time it happens,
/// in any profile, until the person closes the note.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum IdleNote {
    #[default]
    NotYet,
    Show,
    Seen,
}

#[derive(Default)]
pub struct Inbox {
    pub working_collapsed: bool,
    pub selected: Vec<ChatId>,
    pub undo: Option<Undo>,
    pub check_merges: bool,
    merges: Option<mpsc::Receiver<Vec<(workbench::Tree, String)>>>,
}

pub struct Undo {
    pub ids: Vec<ChatId>,
    reopen: Option<(ChatId, ChatId)>,
    expires: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Attention {
    Review,
    Failed,
    Unread,
}

impl Chat {
    pub fn in_inbox(&self) -> bool {
        !self.trashed && !self.settled && self.snoozed_until.is_none()
    }

    pub fn failed(&self) -> bool {
        self.session.history.last().is_some_and(|e| {
            e.role == agent::Role::Notice
                && !matches!(e.text.as_str(), "Stopped" | "Command denied.")
        })
    }

    pub fn attention(&self) -> Option<Attention> {
        if self.needs_review() {
            Some(Attention::Review)
        } else if self.failed() {
            Some(Attention::Failed)
        } else {
            self.unread.then_some(Attention::Unread)
        }
    }

    pub fn has_content(&self) -> bool {
        !self.session.history.is_empty()
            || !self.title.is_empty()
            || self.has_draft()
            || !self.session.boundaries.is_empty()
    }
}

impl Molt {
    pub fn can_defer(&self, ids: &[ChatId]) -> bool {
        !ids.is_empty()
            && ids.iter().all(|id| {
                self.chats
                    .get(id)
                    .is_some_and(|c| c.in_inbox() && !c.pinned && !self.running(*id))
            })
    }

    /// Apply a whole selection or none. In particular a new review cannot be hidden
    /// by a menu that was opened while the conversation was still idle.
    pub fn defer_chats(&mut self, ids: Vec<ChatId>, until: Option<u64>) {
        if !self.can_defer(&ids) {
            return;
        }
        for id in &ids {
            let chat = &mut self.chats[id];
            chat.settled = until.is_none();
            chat.snoozed_until = until;
        }
        self.inbox.selected.clear();
        let reopen = if ids.contains(&self.active) {
            let old = self.active;
            self.new_chat(self.session().cwd().to_owned());
            Some((old, self.active))
        } else {
            None
        };
        self.inbox.undo = until.is_none().then(|| Undo {
            ids,
            reopen,
            expires: Instant::now() + Duration::from_secs(8),
        });
        self.dirty();
    }

    pub fn undo_settle(&mut self) {
        let Some(undo) = self.inbox.undo.take() else {
            return;
        };
        for id in &undo.ids {
            if let Some(chat) = self.chats.get_mut(id)
                && chat.settled
                && !chat.trashed
            {
                chat.settled = false;
                chat.updated = now();
            }
        }
        if let Some((old, blank)) = undo.reopen
            && self.active == blank
            && !self.chats[&blank].has_content()
            && self.chats.get(&old).is_some_and(Chat::in_inbox)
        {
            self.select(old);
        }
        self.dirty();
    }

    fn auto_candidate(&self, chat: &Chat) -> bool {
        chat.id != self.active
            && chat.in_inbox()
            && !chat.pinned
            && chat.has_content()
            && !chat.has_draft()
            && chat.attention().is_none()
            && !self.running(chat.id)
            && !self.inbox.selected.contains(&chat.id)
            && self.overlay.session != Some(chat.id)
    }

    // One wall-clock deadline for both snoozes and idle settlement. Wake into
    // Needs you even if the original answer had already been read.
    fn deadlines(&mut self, time: u64) -> Option<u64> {
        let idle = u64::from(self.prefs.settle_days) * 86400;
        let mut next = None;
        let mut changed = false;
        for index in 0..self.chats.len() {
            let chat = &self.chats[index];
            let due = if let Some(until) = chat.snoozed_until {
                until
            } else if idle != 0 && self.auto_candidate(chat) {
                chat.updated.saturating_add(idle)
            } else {
                continue;
            };
            if due > time {
                next = Some(due.min(next.unwrap_or(due)));
                continue;
            }
            let chat = &mut self.chats[index];
            if chat.snoozed_until.take().is_some() {
                chat.unread = true;
                chat.updated = time;
            } else {
                chat.settled = true;
                if self.prefs.idle_note == IdleNote::NotYet {
                    self.prefs.idle_note = IdleNote::Show;
                }
            }
            changed = true;
        }
        if changed {
            self.dirty();
        }
        next
    }

    pub fn update_inbox(&mut self, ctx: &Context) {
        let time = now();
        let mut delay = self
            .deadlines(time)
            .map(|due| Duration::from_secs(due - time));
        if let Some(undo) = &self.inbox.undo {
            let remaining = undo.expires.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                self.inbox.undo = None;
            } else {
                delay = Some(remaining.min(delay.unwrap_or(remaining)));
            }
        }
        if let Some(delay) = delay {
            // A corrupt or future-dated snapshot must not overflow Instant.
            ctx.request_repaint_after(delay.min(Duration::from_secs(365 * 86400)));
        }
        self.inbox.check_merges |= ctx.input(|i| i.events.contains(&Event::WindowFocused(true)));
        self.poll_merges(ctx);
    }

    // Coalesce events while Git is busy. Never infer a merge from a missing
    // directory, a new branch still at its starting commit, or a Git error.
    fn poll_merges(&mut self, ctx: &Context) {
        if let Some(rx) = &self.inbox.merges {
            let results = match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => vec![],
                Ok(results) => results,
            };
            self.inbox.merges = None;
            if !self.inbox.check_merges {
                for (tree, tip) in results {
                    for index in 0..self.chats.len() {
                        let chat = &self.chats[index];
                        if chat.tree.as_ref() == Some(&tree)
                            && self.auto_candidate(chat)
                            && chat.merged_tip.as_ref() != Some(&tip)
                        {
                            self.chats[index].settled = true;
                            self.chats[index].merged_tip = Some(tip.clone());
                            self.dirty();
                        }
                    }
                }
            }
        }
        if !std::mem::take(&mut self.inbox.check_merges) {
            return;
        }
        let mut tasks = BTreeMap::new();
        for chat in self.chats.values() {
            if let Some(tree) = &chat.tree
                && tree.origin.is_some()
                && self.auto_candidate(chat)
                && tree.path().is_ok_and(|p| p == chat.session.cwd())
            {
                tasks.insert(chat.session.cwd().to_owned(), tree.clone());
            }
        }
        if tasks.is_empty() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.inbox.merges = Some(rx);
        let ctx = ctx.clone();
        thread::spawn(move || {
            let merged = tasks
                .into_iter()
                .filter_map(|(root, tree)| {
                    let tip = tree.merged_tip(&root).ok()?;
                    Some((tree, tip))
                })
                .collect();
            let _ = tx.send(merged);
            ctx.request_repaint();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(app: &mut Molt, title: &str) -> ChatId {
        let mut chat = Chat::new("fixture".into());
        chat.title = title.into();
        chat.updated = 100;
        app.insert_chat(chat)
    }

    #[test]
    fn idle_and_snooze_share_one_deadline_and_restore_without_authority() {
        let ctx = Context::default();
        let mut app = Molt::new(&ctx, Some("fixture".into()));
        let first = add(&mut app, "soon");
        let later = add(&mut app, "later");
        let quiet = add(&mut app, "quiet");
        let draft = add(&mut app, "draft");
        app.chats[&draft].draft = "work in progress".into();
        let pin = add(&mut app, "pin");
        app.chats[&pin].pinned = true;
        let error = add(&mut app, "error");
        app.chats[&error].session.end("provider error".into());
        let active = app.active;
        app.chats[&active].title = "active".into();
        app.chats[&active].updated = 100;
        app.defer_chats(vec![later], Some(400));
        app.defer_chats(vec![first], Some(200));
        assert_eq!(app.deadlines(150), Some(200));
        let saved = serde_json::to_value(app.snapshot()).unwrap();
        let restored: Snapshot = serde_json::from_value(saved.clone()).unwrap();
        assert_eq!(restored.chats[1].snoozed_until, Some(200));
        assert_eq!(app.deadlines(200), Some(400));
        assert_eq!(app.chats[&first].attention(), Some(Attention::Unread));
        app.select(later); // manual wake from search
        app.select(active);
        assert_eq!(app.chats[&later].snoozed_until, None);
        assert!(!app.chats[&later].unread);
        assert_eq!(app.deadlines(400), Some(100 + 3 * 86400));
        app.prefs.settle_days = 0;
        assert_eq!(app.deadlines(500000), None);
        assert!(!app.chats[&quiet].settled);
        app.prefs.settle_days = 1;
        app.deadlines(86500);
        assert!(app.chats[&quiet].settled);
        for id in [first, later, pin, error, active, draft] {
            assert!(app.chats[&id].in_inbox());
        }
        let mut legacy = saved;
        legacy["prefs"]
            .as_object_mut()
            .unwrap()
            .remove("settle_days");
        legacy["chats"][1]
            .as_object_mut()
            .unwrap()
            .remove("snoozed_until");
        legacy["chats"][1]["archived"] = true.into();
        let old: Snapshot = serde_json::from_value(legacy).unwrap();
        assert_eq!(old.prefs.settle_days, 3);
        assert!(old.chats[1].settled && old.chats[1].snoozed_until.is_none());
    }

    #[test]
    fn idle_note_starts_once_when_an_old_profile_first_loses_a_chat() {
        let ctx = Context::default();
        let mut app = Molt::new(&ctx, Some("fixture".into()));
        let snoozed = add(&mut app, "snoozed");
        app.defer_chats(vec![snoozed], Some(200));
        app.deadlines(200);
        // Waking a chat, or settling one by hand, is not news.
        app.defer_chats(vec![snoozed], None);
        assert_eq!(app.prefs.idle_note, IdleNote::NotYet);
        // 0.7 has neither setting. Its first launch here settles the old chat.
        let quiet = add(&mut app, "quiet");
        let mut old = serde_json::to_value(app.snapshot()).unwrap();
        let prefs = old["prefs"].as_object_mut().unwrap();
        assert!(prefs.remove("settle_days").is_some() && prefs.remove("idle_note").is_some());
        app.prefs = serde_json::from_value(old["prefs"].clone()).unwrap();
        assert_eq!(app.prefs.idle_note, IdleNote::NotYet);
        app.deadlines(100 + 3 * 86400);
        assert!(app.chats[&quiet].settled);
        assert_eq!(app.prefs.idle_note, IdleNote::Show);
        // Unread, it survives a restart. Once closed, it never returns.
        let saved = serde_json::to_value(app.snapshot()).unwrap();
        let restored: Snapshot = serde_json::from_value(saved).unwrap();
        assert_eq!(restored.prefs.idle_note, IdleNote::Show);
        app.prefs.idle_note = IdleNote::Seen;
        let next = add(&mut app, "next");
        app.deadlines(100 + 3 * 86400);
        assert!(app.chats[&next].settled);
        assert_eq!(app.prefs.idle_note, IdleNote::Seen);
    }

    #[test]
    fn pins_workers_and_reviews_block_entire_batch() {
        let ctx = Context::default();
        let mut app = Molt::new(&ctx, Some("fixture".into()));
        let idle = add(&mut app, "quiet");
        let other = add(&mut app, "protected");
        app.chats[&other].pinned = true;
        app.defer_chats(vec![idle, other], None);
        assert!(app.chats[&idle].in_inbox() && app.chats[&other].in_inbox());
        app.chats[&other].pinned = false;
        let session = &mut app.chats[&other].session;
        session.submit("test".into(), None);
        session.receive(Ok(Reply::Model(agent::Completion::shell(
            "echo pending".to_owned(),
            1,
        ))));
        app.defer_chats(vec![idle, other], Some(999999));
        assert!(app.chats[&idle].in_inbox() && app.chats[&other].in_inbox());
        app.deadlines(500000);
        assert_eq!(app.chats[&other].attention(), Some(Attention::Review));
        assert!(app.chats[&other].in_inbox());
        app.select(other);
        app.stop();
        assert_eq!(app.chats[&other].attention(), None);
        let job = app.chats[&other].session.submit("offline".into(), None);
        app.launch(&ctx, other, job);
        app.defer_chats(vec![other], None);
        assert!(app.chats[&other].in_inbox() && app.running(other));
    }
}
