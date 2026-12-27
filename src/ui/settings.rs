use super::controls::*;
use super::panels::{item, segments};
use super::setup::ModelPage;
use super::*;
use crate::agent::{Details, Limits, Meter, Project, Session};
use crate::provider::{Gateway, Protocol, Provider};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::mpsc,
};

fn usage_details(ui: &mut Ui, d: &Details, calls: usize) {
    ui.horizontal_wrapped(|ui| {
        for (label, n) in [
            ("Uncached input", d.input),
            ("Cache read", d.read),
            ("Cache write", d.write),
            ("Output", d.output),
        ] {
            ui.weak(label);
            ui.strong(n.to_string());
            ui.add_space(gap::SM);
        }
    });
    if d.review_calls > 0 {
        ui.weak(format!(
            "Includes {} auto-review calls · {} input (with cache) · {} output",
            d.review_calls, d.review_input, d.review_output
        ));
    }
    ui.weak(if d.reasoning_calls == 0 {
        "Reasoning tokens not reported".into()
    } else {
        format!(
            "Reasoning: {} included in output · reported for {} of {calls} calls",
            d.reasoning, d.reasoning_calls
        )
    });
    if d.calls < calls {
        ui.weak(format!(
            "Token breakdown available for {} of {calls} calls. Earlier history has totals only.",
            d.calls
        ));
    }
    let missing = d
        .calls
        .saturating_sub(d.reported_calls.saturating_add(d.estimated_calls));
    if missing > 0 {
        ui.weak(format!(
            "{} without a reported price or API bill estimate.",
            count(missing, "call", "calls")
        ));
    }
}
fn equivalent_label(d: &Details) -> String {
    if d.equivalent_calls == 0 {
        "Not priced".into()
    } else {
        format!("~${:.6}", d.equivalent_usd)
    }
}
fn comparison(ui: &mut Ui, d: &Details) {
    ui.horizontal_wrapped(|ui| {
        ui.strong("API equivalent");
        ui.label(RichText::new(equivalent_label(d)).strong());
        ui.weak(format!(
            "{} of {} plan / legacy calls",
            d.equivalent_calls, d.cli_calls
        ));
    });
    ui.weak("Subscription activity at API rates · Not a charge or plan limit");
}
fn estimate_label(d: &Details) -> String {
    if d.estimated_calls > 0 {
        format!("~${:.6}", d.estimated_usd)
    } else {
        "Not priced".into()
    }
}

/// The project snapshot and AGENTS.md as the next request would carry them. Read off the
/// drawing thread each time the Context page opens, and forgotten when it closes.
#[derive(Default)]
pub(super) struct ProjectView {
    root: PathBuf,
    rx: Option<mpsc::Receiver<Project>>,
    found: Option<Project>,
}
impl ProjectView {
    /// `None` while the read is still running.
    fn get(&mut self, ctx: &eframe::egui::Context, session: &Session) -> Option<&Project> {
        let root = session.cwd();
        if self.root != root {
            let (tx, rx) = mpsc::channel();
            *self = Self {
                root: root.to_owned(),
                rx: Some(rx),
                found: None,
            };
            let (read, ctx) = (session.project(), ctx.clone());
            std::thread::spawn(move || {
                let _ = tx.send(read());
                ctx.request_repaint();
            });
        }
        if let Some(rx) = &self.rx
            && let Ok(found) = rx.try_recv()
        {
            self.rx = None;
            self.found = Some(found);
        }
        self.found.as_ref()
    }
}

#[derive(Default)]
pub(super) struct ApiForm {
    pub(super) protocol: usize,
    pub(super) port: String,
    pub(super) id: String,
}
#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Page {
    #[default]
    General,
    Appearance,
    Shortcuts,
    Models,
    Context,
    Usage,
    Workspaces,
    Trash,
    About,
}
use Page::*;
pub(super) const PAGES: [(Page, &str, &str, &str); 9] = [
    (
        General,
        "Settings",
        "General",
        "Choose how new chats start. Open conversations keep their settings.",
    ),
    (
        Appearance,
        "",
        "Appearance",
        "Adjust the interface and conversation text. Changes apply immediately.",
    ),
    (
        Shortcuts,
        "",
        "Shortcuts",
        "Keyboard controls for this platform.",
    ),
    (Models, "", "Models", ""),
    (
        Context,
        "",
        "Context",
        "Compare the model’s working context with the history you see.",
    ),
    (
        Usage,
        "Data",
        "Usage",
        "Local totals and price estimates are separate from your plan limits.",
    ),
    (
        Workspaces,
        "",
        "Workspaces",
        "Project folders, conversation exports and local backups.",
    ),
    (
        Trash,
        "",
        "Trash",
        "Restore conversations or permanently empty Trash.",
    ),
    (About, "Molt", "About", ""),
];
fn count(n: usize, singular: &str, plural: &str) -> String {
    format!("{n} {}", if n == 1 { singular } else { plural })
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum DataAction {
    Messages,
    Export,
    Backup,
    Recover,
    Forget,
    Empty,
}

impl DataAction {
    fn confirmation(self, count: usize) -> String {
        match self {
            Self::Messages => "Save all sent messages and replies in this chat as plaintext (.txt)? Excludes drafts, attachments and command records. Replies can quote private data. Review the file before sharing.".into(),
            Self::Export => "Export the open chat as plaintext JSON, including its draft, working context, project path and command output?".into(),
            Self::Backup => "Replace sessions.manual.json with all current chats (including Trash), drafts and preferences?".into(),
            Self::Recover => "Add all manual backup chats to Trash as new copies? Current chats and preferences stay intact. Duplicate usage totals are excluded.".into(),
            Self::Forget => "Permanently remove sessions.manual.json? Current sessions and migration backups are unaffected.".into(),
            Self::Empty => format!("Permanently remove {count} trashed conversations? Backups and exports are not erased."),
        }
    }
}
impl Molt {
    fn local_data(&mut self, ui: &mut Ui, trash: bool) {
        use crate::store::Task;
        use DataAction::*;
        section(ui, "Local data");
        ui.weak("Plaintext in ~/.molt · One manual backup, kept until you replace or delete it. Migration backups are separate.");
        let idle = if trash {
            self.trash_idle()
        } else {
            self.write.is_none() && self.chats.values().all(|chat| !self.running(chat.id))
        };
        let count = self.chats.values().filter(|chat| chat.trashed).count();
        let enabled = idle && self.store.is_some() && !self.data_busy;
        if self.store.is_none() {
            Feedback::Unavailable.show(
                ui,
                "Local data actions require a saved profile, not a temporary window.",
            );
        } else if self.data_busy {
            Feedback::Loading.show(ui, "Updating local data…");
        } else if !idle {
            Feedback::Unavailable.show(
                ui,
                "Finish active turns, reviews and workspace writes first.",
            );
        }
        if let Some(note) = &self.data_note {
            Feedback::result(ui, note);
        }
        ui.add_enabled_ui(enabled, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (action, label) in [
                    (Messages, "Save messages…"),
                    (Export, "Export chat…"),
                    (Backup, "Save backup…"),
                    (Recover, "Recover…"),
                    (Forget, "Delete backup…"),
                    (Empty, "Empty Trash…"),
                ] {
                    if (trash && action != Empty) || (!trash && action == Empty) {
                        continue;
                    }
                    if ui
                        .add_enabled(
                            match action {
                                Empty => count > 0,
                                Messages => self.session().messages().next().is_some(),
                                _ => true,
                            },
                            Button::new(label),
                        )
                        .clicked()
                    {
                        self.overlay.data = Some(action);
                    }
                }
            });
            if let Some(action) = self.overlay.data {
                ui.label(action.confirmation(count));
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        self.overlay.data = None;
                    }
                    let yes = if matches!(action, Empty | Forget) {
                        "Delete permanently"
                    } else {
                        "Confirm"
                    };
                    if ui.button(yes).clicked() && enabled {
                        self.overlay.data = None;
                        let task = match action {
                            Messages => Task::Messages(Box::new(self.chats[&self.active].clone())),
                            Export => Task::Export(Box::new(self.chats[&self.active].clone())),
                            Backup => Task::Backup(self.snapshot()),
                            Recover => Task::Recover,
                            Forget => Task::Forget,
                            Empty => {
                                self.empty_trash();
                                return;
                            }
                        };
                        self.data_busy = self.store.as_ref().is_some_and(|store| store.queue(task));
                        self.data_note = (!self.data_busy)
                            .then(|| Err("Storage busy. Please try again.".into()));
                    }
                });
            }
        });
    }
    fn trash_idle(&self) -> bool {
        self.write.is_none()
            && self
                .chats
                .values()
                .all(|chat| !chat.trashed || (chat.id != self.active && !self.running(chat.id)))
    }
    pub(crate) fn empty_trash(&mut self) {
        if self.data_busy || !self.trash_idle() {
            return;
        }
        self.chats.retain(|_, c| !c.trashed);
        self.acknowledged = self
            .acknowledged
            .filter(|(id, _)| self.chats.contains_key(id));
        self.interrupted.retain(|id, _| self.chats.contains_key(id));
        self.shell_times
            .retain(|(id, _), _| self.chats.contains_key(id));
        self.data_note = None;
        self.dirty();
    }
}

impl Molt {
    pub(super) fn settings(&mut self, ui: &mut Ui, height: f32) {
        let c = self.palette();
        let size = vec2(ui.available_width(), height);
        let (r, _) = ui.allocate_exact_size(size, Sense::hover());
        let mut rail = r;
        rail.set_width((size.x * 0.222).max(170.));
        ui.painter().rect_filled(
            rail,
            CornerRadius {
                nw: 19,
                sw: 19,
                ..Default::default()
            },
            c.side,
        );
        ui.painter()
            .vline(rail.right(), rail.y_range(), Stroke::new(1_f32, c.edge));
        // Register Close first for Tab. Keep its whole column out of the scroll
        // viewport (including its drag surface and floating scrollbar).
        let close = Rect::from_center_size(r.right_top() + vec2(-34., 34.), Vec2::splat(34.));
        if glyph_in(ui, close, "Close settings", Icon::Close, c) {
            ui.close();
            return;
        }
        let mut menu = space(ui, rail.shrink2(vec2(14., 20.)));
        ScrollArea::vertical().id_salt("settings-rail").show_named(
            &mut menu,
            "settings pages",
            |ui| {
                ui.spacing_mut().item_spacing.y = 2.;
                for (page, group, title, _) in PAGES {
                    if !group.is_empty() {
                        if page != General {
                            ui.add_space(17.);
                        }
                        let (r, _) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 30.), Sense::hover());
                        text(
                            ui.painter(),
                            r.left_center() + vec2(11., 0.),
                            group,
                            type_scale::CAPTION,
                            c.faint,
                        );
                    }
                    let (r, hit) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 35.), Sense::click());
                    hit.widget_info(|| {
                        WidgetInfo::selected(
                            WidgetType::SelectableLabel,
                            hit.enabled(),
                            self.page == page,
                            title,
                        )
                    });
                    focus_ring(ui, &hit);
                    if self.page == page || hit.hovered() {
                        ui.painter().rect_filled(
                            r,
                            8.,
                            if self.page == page {
                                c.hover
                            } else {
                                c.hover.gamma_multiply(0.55)
                            },
                        );
                    }
                    text(
                        ui.painter(),
                        r.left_center() + vec2(12., 0.),
                        title,
                        type_scale::LABEL,
                        if self.page == page || hit.hovered() {
                            c.ink
                        } else {
                            c.label
                        },
                    );
                    if hit.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        self.settings_to(page);
                    }
                }
            },
        );
        let inset = ((r.width() - rail.width() - 720.) * 0.5).max(30.);
        let gutter = r.right() - close.left() + 8.;
        let mut area = space(
            ui,
            Rect::from_min_max(rail.right_top() + vec2(inset, 6.), r.max - vec2(gutter, 6.)),
        );
        ScrollArea::vertical()
            .id_salt((
                "preferences",
                self.page as u8,
                std::mem::discriminant(&self.overlay.models),
            ))
            .auto_shrink([false, false])
            .show_named(&mut area, "settings content", |ui| {
                ui.set_width(ui.available_width() - (inset - gutter).max(8.));
                form_style(ui);
                ui.add_space(if height > 600. { 44. } else { gap::XL });
                let (_, _, title, note) = PAGES[self.page as usize];
                if self.page != Models || !matches!(self.overlay.models, ModelPage::Overview) {
                    ui.label(RichText::new(title).size(type_scale::TITLE));
                }
                if !note.is_empty() {
                    ui.add(
                        Label::new(RichText::new(note).color(c.muted).size(type_scale::BODY))
                            .wrap(),
                    );
                }
                self.settings_page(ui);
                ui.add_space(52.);
            });
    }
    pub(super) fn reviewers(&mut self, ui: &mut Ui) {
        ui.add_space(16.);
        ui.strong("Auto reviewers");
        ui.weak("One model per connection. Review calls use the same billing route as the chat. Small local models are weak reviewers. Unavailable models require your decision.");
        let mut routes = Provider::ACTIVE.to_vec();
        for m in &self.prefs.gateways {
            if !routes.contains(&m.provider) {
                routes.push(m.provider);
            }
        }
        for route in routes {
            let Some(default) = route.reviewer(None) else {
                continue;
            };
            let current = self.prefs.reviewer_id(route).map(str::to_owned);
            let mut selected = current.clone();
            let name = match route {
                Provider::Api(g) => format!("{} :{}", route.name(), g.port),
                Provider::Direct(_) => format!("{} direct", route.name()),
                _ => route.name().to_owned(),
            };
            let default_label = format!("Default · {}", default.id);
            ui.horizontal_wrapped(|ui| {
                ui.label(name);
                ComboBox::from_id_salt(("reviewer", route))
                    .selected_text(current.as_ref().unwrap_or(&default_label))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut selected, None, &default_label);
                        let ids: std::collections::BTreeSet<_> = route
                            .catalog()
                            .map(str::to_owned)
                            .chain(
                                self.prefs
                                    .gateways
                                    .iter()
                                    .chain(&self.prefs.recent)
                                    .chain(&self.prefs.favorites)
                                    .filter(|m| m.provider == route)
                                    .map(|m| m.id.clone()),
                            )
                            .collect();
                        for id in ids {
                            if id != default.id && route.reviewer(Some(&id)).is_some() {
                                ui.selectable_value(&mut selected, Some(id.to_owned()), id);
                            }
                        }
                    });
            });
            if selected != current {
                self.prefs.reviewers.retain(|m| m.provider != route);
                if let Some(model) = selected.as_deref().and_then(|id| route.reviewer(Some(id))) {
                    self.prefs.reviewers.push(model);
                }
            }
        }
    }
    fn general(&mut self, ui: &mut Ui) {
        section(ui, "New conversations");
        group(ui, |ui| {
            let model = &self.prefs.model;
            setting(
                ui,
                "Default model",
                &format!("{} · {}", picker::route_name(model.provider), model.label()),
                |ui| {
                    if ui.button("Manage models").clicked() {
                        self.settings_to(Models);
                    }
                },
            );
            setting(
                ui,
                "Start in Plan mode",
                "New chats share supported project reads, but never run shell scripts.",
                |ui| {
                    switch(ui, "Start in Plan mode", &mut self.prefs.start_plan);
                    if self.prefs.start_plan {
                        self.prefs.start_chat_only = false;
                    }
                },
            );
            setting(
                ui,
                "Start in Chat only",
                "New chats send no project data and use no tools.",
                |ui| {
                    switch(ui, "Start in Chat only", &mut self.prefs.start_chat_only);
                    if self.prefs.start_chat_only {
                        self.prefs.start_plan = false;
                    }
                },
            );
            setting(
                ui,
                "Share project reads automatically",
                "Send AGENTS.md and a short project snapshot. Share supported reads in Manual, and in Auto when no boundaries are set. Applies to new turns.",
                |ui| {
                    switch(
                        ui,
                        "Share project reads automatically",
                        &mut self.prefs.share_reads,
                    )
                },
            );
        });
        if !self.prefs.enabled(&self.prefs.model) {
            Feedback::Unavailable.show(ui, "Choose a supported default in Models before sending.");
        }
        section(ui, "Inbox");
        group(ui, |ui| {
            setting(
                ui,
                "Auto-settle after idle days",
                "0 turns this off. Keeps pins, drafts and chats that need you.",
                |ui| {
                    named_input(
                        ui.add(
                            DragValue::new(&mut self.prefs.settle_days)
                                .range(0..=365)
                                .speed(0.1),
                        ),
                        "Auto-settle after idle days",
                    );
                },
            );
        });
        section(ui, "Command review");
        group(ui, |ui| {
            setting(
                ui,
                "Shell scripts",
                "Plan reads only. Manual asks you. Auto delegates review. Full access runs commands without review for one chat.",
                |ui| {
                    ui.strong("Per chat");
                },
            );
        });
        section(ui, "Notifications");
        group(ui, |ui| {
            use crate::notifications::Status;
            let label = "Desktop notifications";
            let status = match self.notifications.status {
                Status::Off => "Only when Molt is unfocused. Turn on to check system permission.",
                Status::Checking => "Waiting for system permission…",
                Status::Ready => "Only when Molt is unfocused. Click to open the conversation.",
                Status::Unavailable => {
                    "Unavailable. Check system notifications and use the installed app, then try again."
                }
            };
            setting(ui, label, status, |ui| {
                let mut on = self.notifications.status == Status::Ready;
                ui.add_enabled_ui(self.notifications.status != Status::Checking, |ui| {
                    switch(ui, label, &mut on);
                });
                if on && self.notifications.status != Status::Ready {
                    self.notifications.connect(ui.ctx(), true);
                } else if !on && self.notifications.status == Status::Ready {
                    self.notifications = Default::default();
                    self.prefs.notifications.enabled = false;
                }
            });
            let prefs = &mut self.prefs.notifications;
            for (label, note, value) in [
                ("Command awaiting review", "", &mut prefs.review),
                ("Answer finished", "", &mut prefs.finished),
                ("Turn failed", "", &mut prefs.failed),
                (
                    "Hide conversation titles in notifications",
                    "When off, only names you set are shown. Automatic titles stay private.",
                    &mut prefs.hide_titles,
                ),
            ] {
                setting(ui, label, note, |ui| switch(ui, label, value));
            }
        });
        section(ui, "Per-message budgets");
        ui.weak("Applies to new turns only. These limits do not approve spending or scripts.");
        group(ui, |ui| {
            let budgets = &mut self.prefs.turn_budgets;
            for (label, desc, cap) in [
                ("Manual calls", "", &mut budgets.manual),
                (
                    "Auto calls",
                    "Includes reviews. Full access uses this cap without reviewer calls.",
                    &mut budgets.auto,
                ),
                ("Plan calls", "", &mut budgets.plan),
                ("Chat only calls", "", &mut budgets.chat_only),
            ] {
                setting(ui, label, desc, |ui| {
                    named_input(
                        ui.add(
                            DragValue::new(cap)
                                .range(1..=Limits::CALL_CEILING)
                                .speed(0.2),
                        ),
                        label,
                    );
                });
            }
            setting(
                ui,
                "Estimated dollar cap",
                "Checked after each call. Actual charges may exceed the estimate.",
                |ui| {
                    let mut enabled = budgets.max_usd.is_some();
                    switch(ui, "Estimated dollar cap", &mut enabled);
                    if enabled {
                        named_input(
                            ui.add(
                                DragValue::new(budgets.max_usd.get_or_insert(1.0))
                                    .range(0.01..=100_000.)
                                    .speed(0.01)
                                    .fixed_decimals(2)
                                    .prefix("$"),
                            ),
                            "USD per message",
                        );
                    } else {
                        budgets.max_usd = None;
                    }
                },
            );
        });
        ui.weak("Uses reported costs or estimated API prices, not plan balances. With a dollar cap, missing prices stop the turn after the call.");
        section(ui, "Execution and limits");
        group(ui, |ui| {
            setting(
                ui,
                "Shell",
                "Scripts inherit the local environment.",
                |ui| {
                    ui.label(SHELL);
                },
            );
            setting(
                ui,
                "Command timeout",
                "Shown with each proposed script before you decide.",
                |ui| {
                    ui.label("1–86,400 s");
                },
            );
            setting(
                ui,
                "Model request",
                "No automatic retries or provider fallback.",
                |ui| {
                    ui.label("120 s idle · 30 min total");
                },
            );
        });
    }

    fn appearance(&mut self, ui: &mut Ui) {
        section(ui, "Window and messages");
        group(ui, |ui| {
            let now = if self.prefs.light { "Light" } else { "Dark" };
            let note = if self.prefs.follow_system && self.appearance.unavailable(ui.ctx()) {
                format!("No system setting found. Staying {now}.")
            } else {
                String::new()
            };
            setting(ui, "Theme", &note, |ui| {
                let active = if self.prefs.follow_system {
                    0
                } else {
                    1 + usize::from(self.prefs.light)
                };
                if let Some(i) = segments(ui, &["System", "Dark", "Light"], active) {
                    self.prefs.follow_system = i == 0;
                    if i > 0 {
                        self.prefs.light = i == 2;
                    }
                    ui.ctx().request_repaint();
                }
            });
            setting(ui, "Message spacing", "", |ui| {
                if let Some(i) = segments(
                    ui,
                    &["Comfortable", "Compact"],
                    usize::from(self.prefs.compact),
                ) {
                    self.prefs.compact = i == 1;
                }
            });
            setting(
                ui,
                "Font size",
                "DM Sans in conversations and the message box.",
                |ui| {
                    named_input(
                        ui.add(
                            DragValue::new(&mut self.prefs.font)
                                .range(12..=18)
                                .suffix(" pt"),
                        ),
                        "Font size",
                    );
                },
            );
        });
        section(ui, "Motion");
        let forced = Self::motion_disabled();
        group(ui, |ui| {
            setting(
                ui,
                "Reduce motion",
                "Skip Pip’s intro and reduce movement in the interface.",
                |ui| {
                    if forced {
                        ui.weak("On");
                    } else {
                        switch(ui, "Reduce motion", &mut self.prefs.reduced);
                    }
                },
            );
            setting(ui, "Opening animation", "", |ui| {
                if ui
                    .add_enabled(
                        !self.reduced() && self.workers.is_empty(),
                        Button::new("Replay intro"),
                    )
                    .clicked()
                {
                    self.splash = Some(Instant::now());
                    ui.close();
                    self.sidebar = Some(true);
                    ui.ctx().request_repaint();
                }
            });
        });
        if forced {
            Feedback::Unavailable.show(
                ui,
                "MOLT_REDUCED_MOTION=1 overrides the motion setting and disables replay.",
            );
        } else if self.prefs.reduced {
            Feedback::Unavailable.show(ui, "Turn off Reduce motion to replay the intro.");
        } else if !self.workers.is_empty() {
            Feedback::Unavailable.show(
                ui,
                "Wait for active tasks to finish before replaying the intro.",
            );
        }
    }

    fn shortcuts(ui: &mut Ui) {
        let modifier = if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl + "
        };
        for (heading, rows) in [
            (
                "Navigation",
                &[
                    ("New conversation", "N"),
                    ("Open project folder", "O"),
                    ("Go anywhere", "K"),
                    ("Settings", ","),
                    ("Toggle sidebar", "B"),
                ][..],
            ),
            (
                "Conversation",
                &[
                    ("Send or queue message", "Enter"),
                    (
                        "Background send in new chat",
                        if cfg!(target_os = "macos") {
                            "⌘Enter"
                        } else {
                            "Ctrl + Enter"
                        },
                    ),
                    ("Insert a line", "Shift + Enter"),
                    ("Jump to latest", "End"),
                    ("Focus message or Deny", "F6"),
                    ("Close, stop or deny", "Esc"),
                ][..],
            ),
            (
                "Panels",
                &[
                    ("Files", "1"),
                    ("Git", "2"),
                    ("Terminal", "3"),
                    ("Activity", "4"),
                ][..],
            ),
            (
                "Model picker",
                &[
                    ("Move selection", "↑ / ↓"),
                    ("Toggle favorite", "D"),
                    ("Choose model", "Enter"),
                ][..],
            ),
        ] {
            section(ui, heading);
            group(ui, |ui| {
                for &(label, key) in rows {
                    let keys = if key.len() == 1 || key == "End" {
                        format!("{modifier}{key}")
                    } else {
                        key.to_owned()
                    };
                    setting(ui, label, "", |ui| {
                        let c = palette(ui);
                        Frame::new()
                            .fill(c.raised)
                            .stroke(Stroke::new(1_f32, c.edge))
                            .corner_radius(6.)
                            .inner_margin(Margin::symmetric(8, 3))
                            .show(ui, |ui| {
                                ui.label(RichText::new(keys).size(type_scale::CAPTION));
                            });
                    });
                }
            });
        }
    }

    fn context_settings(&mut self, ui: &mut Ui) {
        let running = self.running(self.active);
        let session = &self.chats[&self.active].session;
        // Commands can change the project, so read it again after a turn.
        if running {
            self.overlay.project = Default::default();
        }
        let sends = session.sends_project(self.prefs.share_reads);
        let project = (sends && !running)
            .then(|| self.overlay.project.get(ui.ctx(), session))
            .flatten();
        let draft = self.chats[&self.active].message();
        let chat_only = session.policy == crate::Policy::ChatOnly;
        section(ui, "Current conversation");
        group(ui, |ui| {
            setting(
                ui,
                "Working context",
                if chat_only {
                    "Only messages from the current Chat only exchange are included."
                } else {
                    "An approved script can edit what the model sees next."
                },
                |ui| {
                    ui.label(count(session.context_len(), "entry", "entries"));
                },
            );
            setting(
                ui,
                "Visible history",
                "Context edits never change the original messages or command history.",
                |ui| {
                    ui.label(count(session.history.len(), "entry", "entries"));
                },
            );
            let held = if chat_only {
                Some(("Not sent", "Chat only sends nothing about the project."))
            } else if !sends {
                Some((
                    "Off",
                    "Share project reads automatically is off in General.",
                ))
            } else {
                None
            };
            let (state, note) = held.unwrap_or(match project {
                _ if running => ("On", "Taken once per chat and sent with every model call."),
                None => ("Reading…", ""),
                Some(found) => (&found.snapshot.label, &found.snapshot.detail),
            });
            setting(ui, "Project snapshot", note, |ui| {
                ui.label(state);
            });
            let (state, note) = held.unwrap_or(match project.map(|p| &p.instructions) {
                _ if running => ("On", "Molt reads AGENTS.md again for every model call."),
                None => ("Reading…", ""),
                Some(None) => (
                    "None",
                    "Molt sends AGENTS.md from the project folder when there is one.",
                ),
                Some(Some(found)) => (&found.label, &found.detail),
            });
            setting(ui, "Project instructions", note, |ui| {
                ui.label(state);
            });
            setting(ui, "Last model input", "", |ui| {
                if session.meter.calls == 0 {
                    ui.weak("No requests yet");
                } else {
                    ui.label(format!("{} tokens", session.meter.context));
                }
            });
        });
        ui.weak("Molt never summarizes automatically. Failed edits leave the last accepted context intact.");
        section(ui, "Next model input");
        ui.weak(if chat_only {
            "Includes the current Chat only exchange, runtime details and draft. No project path or attachments. Nothing is sent."
        } else if sends {
            "Includes the project snapshot, any AGENTS.md, the working transcript, runtime details, draft and attached text. Provider formatting and system instructions are separate. Nothing is sent."
        } else {
            "Includes the working transcript, runtime details, draft and attached text. Provider formatting and system instructions are separate. Nothing is sent."
        });
        if !draft.is_empty() && ui.button("Copy draft").clicked() {
            ui.ctx().copy_text(draft.clone());
        }
        if running {
            Feedback::Unavailable.show(
                ui,
                "Finish the current turn or review to inspect the next input.",
            );
            return;
        }
        CollapsingHeader::new("Inspect input")
            .id_salt(("inspect-input", self.active))
            .show(ui, |ui| {
                if sends && project.is_none() {
                    Feedback::Loading.show(ui, "Reading the project…");
                    return;
                }
                match session.preview_with_limits(
                    &draft,
                    self.prefs.share_reads,
                    self.prefs.turn_budgets.limits(session),
                    project,
                ) {
                    Ok(body) => {
                        if ui.button("Copy input").clicked() {
                            ui.ctx().copy_text(body.clone());
                        }
                        ui.add(
                            Label::new(RichText::new(body).monospace().size(type_scale::CAPTION))
                                .selectable(true)
                                .wrap(),
                        );
                    }
                    Err(e) => Feedback::Error.show(ui, &e),
                }
            });
    }

    fn settings_to(&mut self, page: Page) {
        self.page = page;
        self.picker = Default::default();
        self.overlay = Default::default();
    }

    fn settings_page(&mut self, ui: &mut Ui) {
        match self.page {
            General => self.general(ui),
            Appearance => self.appearance(ui),
            Shortcuts => Self::shortcuts(ui),
            Models => self.models(ui),
            Context => self.context_settings(ui),
            Usage => self.usage(ui),
            Workspaces => {
                self.local_data(ui, false);
                section(ui, "Folders");
                group(ui, |ui| {
                    for path in self.projects() {
                        let sessions = self
                            .chats
                            .values()
                            .filter(|c| c.session.cwd() == path && !c.settled)
                            .count();
                        if item(
                            ui,
                            &format!(
                                "{}  ·  {}",
                                folder(&path),
                                count(sessions, "session", "sessions")
                            ),
                            &path.display().to_string(),
                            false,
                        )
                        .clicked()
                        {
                            self.new_chat(path);
                        }
                    }
                    if item(ui, "+    Add a project…", "", false).clicked() {
                        self.pick_folder();
                    }
                });
                ui.weak("A project is a folder you choose. Molt does not create a separate worktree or delete your project files.");
            }
            Trash => {
                self.local_data(ui, true);
                let mut any = false;
                let mut restore = None;
                for chat in self.chats.values().filter(|c| c.trashed) {
                    any = true;
                    if ui
                        .push_id(chat.id, |ui| {
                            item(ui, &shorten(chat.title(), 60), "Open to restore", false)
                        })
                        .inner
                        .clicked()
                    {
                        restore = Some(chat.id);
                    }
                }
                if let Some(id) = restore {
                    self.select(id);
                }
                if !any {
                    empty(
                        ui,
                        Icon::Trash,
                        "Trash is empty",
                        "Conversations you move to Trash will appear here.",
                    );
                }
                ui.weak("Settled conversations are separate. Find them in Go anywhere.");
            }
            About => self.about(ui),
        }
    }
    pub(super) fn api_settings(&mut self, ui: &mut Ui) {
        if back_header(ui, "API gateways") {
            self.overlay.models = ModelPage::Overview;
        }
        let ModelPage::Gateway(form) = &mut self.overlay.models else {
            return;
        };
        ui.weak(
            "Your trusted local gateway handles sign-in and API charges. Never enter keys here.",
        );
        ui.strong("API protocol");
        ui.add_space(gap::SM);
        if let Some(i) = segments(ui, &["Anthropic", "OpenAI", "Gemini"], form.protocol)
            && i != form.protocol
        {
            form.protocol = i;
            form.id.clear();
        }
        let protocol = Protocol::ALL[form.protocol];
        ui.add_space(gap::SM);
        group(ui, |ui| {
            ui.spacing_mut().item_spacing.y = gap::XS;
            ui.horizontal(|ui| {
                ui.strong("Gateway port");
                ui.monospace("127.0.0.1:");
                named_input(
                    ui.add(
                        TextEdit::singleline(&mut form.port)
                            .hint_text("Port")
                            .desired_width(68.)
                            .char_limit(5),
                    ),
                    "Gateway port",
                );
                ui.weak("Loopback only · 1–65535");
            });
            ui.horizontal(|ui| {
                ui.strong("Model ID");
                named_input(
                    ui.add(
                        TextEdit::singleline(&mut form.id)
                            .hint_text("Model ID")
                            .desired_width(f32::INFINITY)
                            .char_limit(128),
                    ),
                    "Gateway model ID",
                );
            });
        });
        let gateway = Gateway {
            protocol,
            port: form.port.parse().unwrap_or_default(),
        };
        let model = gateway.model(form.id.trim()).ok();
        let duplicate = model
            .as_ref()
            .is_some_and(|m| self.prefs.gateways.contains(m));
        if duplicate {
            Feedback::Unavailable.show(ui, "This gateway and model are already listed.");
        } else if !form.port.is_empty() && gateway.port == 0 {
            Feedback::Error.show(ui, "Enter a port between 1 and 65535.");
        } else if !form.id.is_empty() && gateway.port != 0 && model.is_none() {
            Feedback::Error.show(
                ui,
                "Use a model ID (letters, numbers, dots, dashes or underscores), not a URL or key.",
            );
        } else {
            ui.weak(format!("POST {}", protocol.stream_path("{model}")));
        }
        ui.horizontal(|ui| {
            let can_add = model.is_some() && !duplicate;
            if ui
                .add_enabled(can_add, Button::new("Add API model"))
                .clicked()
                && let Some(model) = model
            {
                self.prefs.gateways.push(model);
                form.id.clear();
            }
            ui.weak("Saves locally · No verification request");
        });
        self.api_profiles(ui, |p| matches!(p, Provider::Api(_)));
    }

    pub(super) fn api_profiles(&mut self, ui: &mut Ui, include: impl Fn(Provider) -> bool) {
        let mut models = self
            .prefs
            .gateways
            .iter()
            .filter(|m| include(m.provider))
            .peekable();
        if models.peek().is_none() {
            return;
        }
        section(ui, "Configured models · Access unverified");
        let mut remove = None;
        let mut choice = None;
        group(ui, |ui| {
            for model in models {
                let (route, hint) = match model.provider {
                    Provider::Api(g) => (
                        format!("{} · 127.0.0.1:{}", g.protocol.name(), g.port),
                        "Keep chat history. Re-add the same endpoint and ID to resume.",
                    ),
                    Provider::Direct(protocol) => (
                        format!("{} · {}", protocol.name(), protocol.host()),
                        "Remove the profile only. Keys and history are unchanged.",
                    ),
                    _ => continue,
                };
                let busy = self
                    .chats
                    .values()
                    .any(|c| c.session.model.same_route_model(model) && self.running(c.id));
                setting(ui, &model.id, &route, |ui| {
                    ui.push_id((model.provider, &model.id), |ui| {
                        if ui
                            .add_enabled(!busy, Button::new("Remove"))
                            .on_disabled_hover_text("Finish the active turn or review first.")
                            .on_hover_text(hint)
                            .clicked()
                        {
                            remove = Some(model.clone());
                        }
                        if !self.blank_welcome_chat() && self.prefs.model.same_route_model(model) {
                            ui.strong("Default");
                        } else if ui
                            .button(self.default_action())
                            .on_hover_text(&model.id)
                            .clicked()
                        {
                            choice = Some(model.clone());
                        }
                    });
                });
            }
        });
        if let Some(model) = remove {
            self.prefs.forget_gateway(&model);
        } else if let Some(model) = choice {
            self.setup_default(model);
        }
    }
    fn usage(&mut self, ui: &mut Ui) {
        section(ui, "Plan limits");
        group(ui, |ui| {
            ui.spacing_mut().item_spacing.y = gap::XS;
            ui.add_space(gap::SM);
            self.plan_limits(ui);
            ui.add_space(gap::SM);
        });
        let mut totals: BTreeMap<&str, Meter> = BTreeMap::new();
        let mut details = Details::default();
        let mut tokens = 0_u64;
        let mut calls = 0_usize;
        let mut cost = None;
        let mut conversations = 0;
        for chat in self.chats.values() {
            if !chat.session.usage.is_empty() {
                conversations += 1;
            }
            for (key, m) in &chat.session.usage {
                let row = totals.entry(key).or_default();
                row.tokens = row.tokens.saturating_add(m.tokens);
                row.calls = row.calls.saturating_add(m.calls);
                row.details.add(&m.details);
                details.add(&m.details);
                if let Some(price) = m.list_usd {
                    *row.list_usd.get_or_insert(0.) += price;
                    *cost.get_or_insert(0.) += price;
                }
                tokens = tokens.saturating_add(m.tokens);
                calls = calls.saturating_add(m.calls);
            }
        }
        section(ui, "All conversations");
        if totals.is_empty() {
            empty(
                ui,
                Icon::Activity,
                "No usage yet",
                "Model calls and token counts will appear here after your first reply.",
            );
        } else {
            group(ui, |ui| {
                ui.add_space(gap::MD);
                ui.columns(3, |cols| {
                    metric(&mut cols[0], "Conversations", &conversations.to_string());
                    metric(&mut cols[1], "Model calls", &calls.to_string());
                    metric(&mut cols[2], "Tokens", &tokens.to_string());
                });
                ui.add_space(gap::MD);
                ui.separator();
                ui.add_space(gap::MD);
                prices(ui, cost, &details);
                ui.add_space(gap::MD);
            });
            ui.collapsing("Token breakdown", |ui| usage_details(ui, &details, calls));
            ui.weak("Includes settled and trashed conversations. Prices are not invoices. Estimates use models.dev text rates (2026-12-18) and exclude credits, discounts, gateway fees and verification requests.");
        }
        group(ui, |ui| {
            setting(
                ui,
                "Local token goal",
                "Set to zero to hide progress. This does not limit spending.",
                |ui| {
                    named_input(
                        ui.add(
                            DragValue::new(&mut self.prefs.budget)
                                .range(0..=1_000_000_000)
                                .speed(1000),
                        ),
                        "Local token goal",
                    );
                },
            );
            let goal = self.prefs.budget;
            if goal > 0 {
                ui.add(
                    ProgressBar::new(tokens as f32 / goal as f32)
                        .text(format!("{tokens} of {goal} tokens")),
                );
                ui.add_space(gap::MD);
            }
        });
        if !totals.is_empty() {
            section(ui, "By model");
            for (label, m) in totals {
                group(ui, |ui| {
                    ui.add_space(gap::SM);
                    ui.spacing_mut().item_spacing.y = gap::XS;
                    ui.label(RichText::new(label).size(type_scale::LABEL));
                    ui.weak(format!(
                        "{} · {} tokens",
                        count(m.calls, "call", "calls"),
                        m.tokens
                    ));
                    if tokens > 0 {
                        ui.add(
                            ProgressBar::new(m.tokens as f32 / tokens as f32)
                                .desired_height(gap::XS)
                                .fill(palette(ui).accent),
                        );
                    }
                    CollapsingHeader::new("Tokens and pricing")
                        .id_salt(("usage", label))
                        .show(ui, |ui| {
                            prices(ui, m.list_usd, &m.details);
                            usage_details(ui, &m.details, m.calls);
                        });
                    ui.add_space(gap::SM);
                });
            }
        }
    }
    fn about(&self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let (slot, _) = ui.allocate_exact_size(vec2(64., 60.), Sense::hover());
            let size = Vec2::splat(56.);
            Image::new((self.brand_id(), size))
                .paint_at(ui, Rect::from_center_size(slot.center(), size));
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(format!("Molt {}", env!("CARGO_PKG_VERSION")))
                        .size(type_scale::METRIC),
                );
                ui.weak("One loop, one shell. Inspired by Microsoft Freehand.");
            });
        });
        section(ui, "Local files");
        group(ui, |ui| {
            if let Some(store) = &self.store {
                path_row(
                    ui,
                    "Settings and conversations · Plaintext",
                    &store.root.join("sessions.json"),
                );
            } else {
                setting(
                    ui,
                    "Settings and conversations",
                    "Changes in this window aren’t saved to disk.",
                    |ui| {
                        ui.weak("Temporary");
                    },
                );
            }
            if self.session().has_project() {
                path_row(ui, "Current project", self.session().cwd());
            }
        });
        section(ui, "System");
        group(ui, |ui| {
            let platform = format!("{} · {}", std::env::consts::OS, std::env::consts::ARCH);
            let workers = self.workers.len();
            setting(ui, "Platform", "", |ui| {
                ui.label(&platform);
            });
            setting(ui, "Process", "", |ui| {
                ui.label(format!(
                    "PID {} · {}",
                    std::process::id(),
                    count(workers, "worker", "workers")
                ));
            });
            setting(
                ui,
                "Diagnostics",
                "Version, platform and worker count only.",
                |ui| {
                    if ui.button("Copy diagnostics").clicked() {
                        ui.ctx().copy_text(format!(
                            "Molt {} / {platform} / {}",
                            env!("CARGO_PKG_VERSION"),
                            count(workers, "worker", "workers")
                        ));
                    }
                },
            );
        });
        ui.add_space(gap::SM);
        ui.hyperlink_to(
            "Project, licenses and documentation",
            "https://github.com/bluepe4u/Molt",
        );
    }
}

fn path_row(ui: &mut Ui, title: &str, path: &Path) {
    let text = path.display().to_string();
    setting(ui, title, &text, |ui| {
        if ui.button("Copy path").on_hover_text(&text).clicked() {
            ui.ctx().copy_text(text.clone());
        }
    });
}

fn metric(ui: &mut Ui, name: &str, value: &str) {
    ui.weak(name);
    ui.add(Label::new(RichText::new(value).size(type_scale::METRIC)).truncate());
}

fn prices(ui: &mut Ui, cost: Option<f64>, details: &Details) {
    ui.columns(2, |cols| {
        metric(
            &mut cols[0],
            "Reported list price",
            &cost.map_or_else(|| "Not reported".into(), |v| format!("${v:.6}")),
        );
        metric(&mut cols[1], "Estimated API cost", &estimate_label(details));
    });
    if details.estimated_calls > 0 {
        ui.weak(format!(
            "{} at catalog rates",
            count(details.estimated_calls, "call", "calls")
        ));
    }
    if details.cli_calls > 0 {
        ui.add_space(gap::SM);
        comparison(ui, details);
    }
}
