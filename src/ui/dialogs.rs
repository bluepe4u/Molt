use super::*;
use crate::{
    Policy, now,
    provider::{Model, Provider},
};
use std::collections::BTreeMap;
const PAGES: [&str; 7] = [
    "General",
    "Appearance",
    "Models",
    "Usage",
    "Workspaces",
    "Shortcuts",
    "About",
];
fn heading(ui: &mut Ui, title: &str) {
    ui.label(RichText::new(title).font(bold(17.)));
}
fn entry(ui: &mut Ui, title: &str, note: &str, active: bool) -> bool {
    let w = ui.available_width();
    let response = ui.add_sized([w, 30.], Button::selectable(active, title).truncate());
    if !note.is_empty() {
        ui.add(Label::new(RichText::new(note).weak().size(12.)).wrap());
    }
    ui.add_space(4.);
    response.clicked()
}
type ModelList = Result<Vec<String>, String>;
#[derive(Default)]
pub(crate) struct ModelPicker {
    draft: Option<Model>,
    loading: Option<std::sync::mpsc::Receiver<ModelList>>,
    found: Option<ModelList>,
}
impl ModelPicker {
    fn controls(&mut self, ui: &mut Ui, selected: &mut Model, locked: bool) -> bool {
        // Never save a temporarily empty or invalid ID while the user edits it.
        let model = self.draft.get_or_insert_with(|| selected.clone());
        ui.horizontal_wrapped(|ui| {
            for provider in Provider::ALL {
                if ui
                    .add_enabled(
                        !locked,
                        Button::selectable(model.provider == provider, provider.name()),
                    )
                    .clicked()
                    && model.provider != provider
                {
                    *model = Model::new(provider);
                    self.loading = None;
                    self.found = None;
                }
            }
        });
        if locked {
            ui.small("Start a new conversation to change providers. History stays with its original provider.");
        }
        ui.add_space(6.);
        ui.label(model.provider.instructions());
        ui.add_space(8.);
        ui.label(RichText::new("Model ID").strong());
        ui.add(
            TextEdit::singleline(&mut model.id)
                .char_limit(150)
                .desired_width(f32::INFINITY),
        );
        ui.horizontal_wrapped(|ui| {
            if model.provider != Provider::Claude {
                if let Some(rx) = &self.loading {
                    match rx.try_recv() {
                        Ok(result) => {
                            self.found = Some(result);
                            self.loading = None;
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => (),
                        Err(_) => {
                            self.found = Some(Err("Listing interrupted".into()));
                            self.loading = None;
                        }
                    }
                }
                if ui
                    .add_enabled(
                        self.loading.is_none(),
                        Button::new(if self.loading.is_some() {
                            "Loading…"
                        } else {
                            "List models"
                        }),
                    )
                    .clicked()
                {
                    let (tx, rx) = std::sync::mpsc::channel();
                    self.loading = Some(rx);
                    let provider = model.provider;
                    let ctx = ui.ctx().clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(crate::provider::discover(provider));
                        ctx.request_repaint();
                    });
                }
                if let Some(result) = &self.found {
                    match result {
                        Ok(ids) => {
                            ComboBox::from_id_salt("local models")
                                .selected_text(format!("{} available", ids.len()))
                                .show_ui(ui, |ui| {
                                    for id in ids {
                                        if ui
                                            .add(
                                                Button::selectable(
                                                    model.id == *id,
                                                    shorten(id, 45),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(id)
                                            .clicked()
                                        {
                                            model.id.clone_from(id);
                                        }
                                    }
                                });
                        }
                        Err(e) => {
                            ui.colored_label(CORAL, e);
                        }
                    }
                    return;
                }
            }
            for &id in model.provider.models() {
                if ui.selectable_label(model.id == id, id).clicked() {
                    model.id = id.into();
                }
            }
        });
        if model.provider == Provider::Claude {
            ui.add_space(6.);
            ui.strong("Reasoning effort");
            ui.horizontal_wrapped(|ui| {
                for level in ["auto", "low", "medium", "high", "max"] {
                    if ui.selectable_label(model.effort == level, level).clicked() {
                        model.effort = level.into();
                    }
                }
            });
            ui.small("Available models and effort levels depend on your Claude plan.");
        }
        if !model.valid() {
            ui.colored_label(CORAL, "Incomplete ID. Keeping your previous selection.");
            return false;
        }
        selected.clone_from(model);
        true
    }
}
impl Molt {
    pub(super) fn pick_folder(&mut self) {
        if let Some(dir) = rfd::FileDialog::new()
            .set_directory(self.session().cwd())
            .pick_folder()
        {
            match dir.canonicalize() {
                Ok(path) if path.is_dir() && path.to_str().is_some() => self.new_chat(path),
                _ => self.warning = Some("Could not open this project folder.".into()),
            }
        }
    }
    pub(super) fn dialog_ui(&mut self, ctx: &Context, dialog: Dialog) {
        let c = self.palette();
        let settings = dialog == Dialog::Settings;
        let title = match dialog {
            Dialog::Settings => "Settings",
            Dialog::Project => "Work in",
            Dialog::Activity => "Activity",
            Dialog::Search => "Search sessions",
            Dialog::Session => "Conversation",
            Dialog::Model => "Model & effort",
            Dialog::Policy => "Command approvals",
        };
        let old_prefs = self.prefs.clone();
        let old_model = self.session().model.clone();
        let response = Modal::new(Id::new(title))
            .frame(Frame::new().corner_radius(16.).fill(c.side).inner_margin(19.).stroke(Stroke::new(1_f32, c.edge)))
            .show(ctx, |ui| {
                ui.set_width(if settings { 665. } else { 440. });
                ui.spacing_mut().item_spacing.y = 7.;
                ui.horizontal(|ui| {
                    heading(ui, title);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("×").clicked() {
                            ui.close();
                        }
                    });
                });
                ui.separator();
                if settings {
                    self.settings(ui);
                    return;
                }
                ScrollArea::vertical().max_height(400.).auto_shrink([false, true]).show(ui, |ui| {
                    ui.set_max_width(434.);
                    match dialog {
                        Dialog::Model => {
                            let locked = !self.session().history.is_empty();
                            let session = &mut self.chats[self.active].session;
                            let valid = self.picker.controls(ui, &mut session.model, locked);
                            if old_model.provider != session.model.provider && session.policy == Policy::Inspect {
                                session.policy = Policy::Ask;
                            }
                            if ui.add_enabled(valid, Button::new("Done")).clicked() {
                                ui.close()
                            }
                        }
                        Dialog::Project => {
                            if ui.button("+   Open a folder…").clicked() {
                                self.pick_folder();
                            }
                            for path in self.projects() {
                                if entry(ui, &folder(&path), &path.display().to_string(), self.session().cwd() == path) {
                                    self.new_chat(path);
                                }
                            }
                        }
                        Dialog::Policy => {
                            for mode in [Policy::Ask, Policy::Plan, Policy::Inspect] {
                                if entry(ui, mode.label(), mode.description(), self.session().policy == mode) {
                                    self.chats[self.active].session.policy = mode;
                                    self.dirty();
                                    ui.close();
                                }
                            }
                            ui.small("Trust the folder first. Approval covers the entire script, including processes it starts. Molt is not a sandbox.");
                        }
                        Dialog::Session => {
                            let idx = self.active;
                            let busy = self.busy();
                            let chat = &mut self.chats[idx];
                            ui.label(chat.session.cwd().display().to_string());
                            let hint = shorten(chat.title(), 44);
                            let mut changed = ui
                                .add(TextEdit::singleline(&mut chat.title).desired_width(f32::INFINITY).hint_text(hint).char_limit(90))
                                .changed();
                            changed |= ui.checkbox(&mut chat.pinned, "Pin in sidebar").changed();
                            let m = &chat.session.meter;
                            ui.label(format!("{}  ·  {} calls  ·  {} tokens", chat.session.model.label(), m.calls, m.tokens));
                            ui.small(format!("{} tokens in last input  ·  {}s working", m.context, m.elapsed_s));
                            ui.separator();
                            if ui.button("Copy transcript").clicked() {
                                let transcript = chat
                                    .session
                                    .history
                                    .iter()
                                    .map(|e| format!("{}: {}", serde_json::to_value(e.role).unwrap(), e.text))
                                    .collect::<Vec<_>>()
                                    .join("\n\n");
                                ctx.copy_text(transcript);
                            }
                            if ui.add_enabled(!busy, Button::new("Archive conversation")).clicked() {
                                chat.archived = true;
                                chat.pinned = false;
                                let cwd = chat.session.cwd().to_owned();
                                self.new_chat(cwd);
                            }
                            if changed {
                                self.dirty();
                            }
                        }
                        Dialog::Search | Dialog::Activity => {
                            let activity = dialog == Dialog::Activity;
                            if !activity {
                                let input = ui.add(
                                    TextEdit::singleline(&mut self.search)
                                        .desired_width(f32::INFINITY)
                                        .hint_text("Search projects, messages and archives…"),
                                );
                                input.request_focus();
                            } else {
                                ui.small("Open a session to review a command or stop its current task.");
                            }
                            let query = self.search.to_lowercase();
                            let mut ids: Vec<_> = (0..self.chats.len()).collect();
                            ids.sort_by_key(|&i| std::cmp::Reverse((self.running(i), self.chats[i].updated)));
                            let mut count = 0;
                            for idx in ids {
                                let chat = &self.chats[idx];
                                if activity && (chat.archived || chat.session.history.is_empty()) {
                                    continue;
                                }
                                let folder = folder(chat.session.cwd());
                                if !query.is_empty()
                                    && !chat.title().to_lowercase().contains(&query)
                                    && !folder.to_lowercase().contains(&query)
                                    && !chat.session.history.iter().any(|e| e.text.to_lowercase().contains(&query))
                                {
                                    continue;
                                }
                                let state = if chat.archived {
                                    "Archived · open to restore"
                                } else if chat.session.review().is_some() {
                                    "Needs approval"
                                } else if self.running(idx) {
                                    "Working"
                                } else if chat.unread {
                                    "Unread"
                                } else if chat.session.history.last().is_some_and(|e| e.role == Role::Notice) {
                                    "Stopped"
                                } else {
                                    "Idle"
                                };
                                let age = now().saturating_sub(chat.updated) / 60;
                                let detail = format!("{folder}  ·  {}  ·  {state}  ·  {age}m ago", chat.session.model.provider.name());
                                if entry(ui, &shorten(chat.title(), 60), &detail, self.active == idx) {
                                    self.select(idx);
                                    break;
                                }
                                count += 1;
                            }
                            if count == 0 {
                                ui.weak(if activity { "Nothing running yet." } else { "No matches." });
                            }
                        }
                        Dialog::Settings => unreachable!(),
                    }
                });
            });
        if response.should_close() {
            self.dialog = None;
            self.focus = true;
        }
        if self.prefs.light != old_prefs.light {
            style(ctx, self.prefs.light);
        }
        if old_prefs != self.prefs || old_model != self.session().model {
            self.dirty();
        }
    }
    fn settings(&mut self, ui: &mut Ui) {
        let c = self.palette();
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(143.);
                for (i, title) in PAGES.iter().enumerate() {
                    if ui
                        .add_sized([142., 31.], Button::selectable(self.page == i, *title))
                        .clicked()
                    {
                        self.page = i;
                    }
                }
            });
            ui.separator();
            ui.vertical(|ui| {
                ui.set_width(493.);
                ui.set_min_height(370.);
                ScrollArea::vertical()
                    .id_salt(("prefs", self.page))
                    .max_height(394.)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_max_width(480.);
                        ui.add_space(6.);
                        heading(ui, PAGES[self.page]);
                        ui.add_space(6.);
                        Frame::new()
                            .fill(c.raised)
                            .inner_margin(13.)
                            .corner_radius(11.)
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.spacing_mut().item_spacing.y = 10.;
                                self.settings_page(ui);
                            });
                    });
            });
        });
    }
    fn settings_page(&mut self, ui: &mut Ui) {
        let c = self.palette();
        match self.page {
            0 => {
                ui.strong("New conversations");
                ui.checkbox(&mut self.prefs.plan, "Start in Plan mode");
                ui.label("Ask reviews each script. Plan disables commands. Auto inspect is opt-in for the current session only.");
                ui.separator();
                ui.strong("Local history");
                ui.label("Molt stores sessions, drafts and command output as plaintext in ~/.molt/sessions.json. Archived chats are searchable. No authorization survives a restart.");
                if let Some(error) = &self.warning {
                    ui.colored_label(c.accent, error);
                }
                ui.small("Different sessions can work at the same time. Use separate project folders to avoid conflicting changes.");
            }
            1 => {
                ui.horizontal(|ui| {
                    ui.label("Theme");
                    ui.selectable_value(&mut self.prefs.light, false, "Dark");
                    ui.selectable_value(&mut self.prefs.light, true, "Light");
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Message size");
                    ui.add(Slider::new(&mut self.prefs.font, 12..=18).suffix(" px"));
                });
                ui.label(RichText::new("What are we building?").size(self.prefs.font as f32));
                ui.separator();
                ui.checkbox(&mut self.prefs.reduced, "Reduce mascot motion");
                if ui
                    .add_enabled(
                        !self.reduced() && self.workers.is_empty(),
                        Button::new("Replay intro"),
                    )
                    .clicked()
                {
                    self.splash = Some(Instant::now());
                    self.dialog = None;
                    self.sidebar = true;
                    ui.ctx().request_repaint();
                }
            }
            2 => {
                ui.label("Default for new sessions. Use the composer for this session.");
                self.picker.controls(ui, &mut self.prefs.model, false);
            }
            3 => self.usage(ui),
            4 => {
                for path in self.projects() {
                    let count = self
                        .chats
                        .iter()
                        .filter(|c| c.session.cwd() == path && !c.archived)
                        .count();
                    if entry(
                        ui,
                        &format!("{}  ·  {count} sessions", folder(&path)),
                        &path.display().to_string(),
                        false,
                    ) {
                        self.new_chat(path);
                    }
                }
            }
            5 => {
                for (label, key) in [
                    ("New conversation", "Ctrl / Cmd + N"),
                    ("Search sessions", "Ctrl / Cmd + K"),
                    ("Show sidebar", "Ctrl / Cmd + B"),
                    ("Settings", "Ctrl / Cmd + ,"),
                    ("Send", "Enter"),
                    ("New line", "Shift + Enter"),
                    ("Close, stop or deny", "Esc"),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(label);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.code(key);
                        });
                    });
                }
            }
            _ => {
                ui.strong(format!("Molt {}", env!("CARGO_PKG_VERSION")));
                ui.label("A native one-shell coding harness inspired by Microsoft Freehand. MIT license. Independent of Microsoft and Anthropic.");
                ui.hyperlink_to(
                    "Project and documentation",
                    "https://github.com/bluepe4u/Molt",
                );
            }
        }
    }
    fn usage(&mut self, ui: &mut Ui) {
        let mut totals: BTreeMap<&str, (u64, usize, Option<f64>)> = BTreeMap::new();
        let mut tokens = 0u64;
        for chat in &self.chats {
            for (key, m) in &chat.session.usage {
                let row = totals.entry(key).or_default();
                row.0 = row.0.saturating_add(m.tokens);
                row.1 = row.1.saturating_add(m.calls);
                if let Some(price) = m.list_usd {
                    *row.2.get_or_insert(0.) += price;
                }
                tokens = tokens.saturating_add(m.tokens);
            }
        }
        ui.strong(format!("{tokens} tokens · all saved sessions"));
        for (label, (tokens, calls, price)) in totals {
            ui.label(label);
            let cost = price
                .map(|p| format!("${p:.4} list estimate"))
                .unwrap_or_else(|| "No cost reported".into());
            ui.small(format!("{calls} calls   ·   {tokens} tokens   ·   {cost}"));
        }
        ui.horizontal(|ui| {
            ui.label("Local token goal");
            ui.add(
                DragValue::new(&mut self.prefs.budget)
                    .range(0..=1_000_000_000)
                    .speed(1000),
            );
        });
        if self.prefs.budget > 0 {
            ui.add(ProgressBar::new(tokens as f32 / self.prefs.budget as f32).show_percentage());
        }
        ui.small(
            "Local goal only, not a billing limit. Token totals include reported cache tokens.",
        );
        ui.separator();
        ui.strong("Claude plan · last reported");
        let mut limits = BTreeMap::new();
        for chat in &self.chats {
            for info in &chat.session.limits {
                let key = info.rate_limit_type.as_deref().unwrap_or("Plan");
                if limits
                    .get(key)
                    .is_none_or(|(at, _)| *at <= info.observed_at)
                {
                    limits.insert(key, (info.observed_at, info));
                }
            }
        }
        if limits.is_empty() {
            ui.label("No plan data reported. Check /usage in Claude Code for current limits.");
        }
        for (name, (at, info)) in limits {
            let age = if at == 0 {
                "time unknown".to_owned()
            } else {
                format!("{}m ago", now().saturating_sub(at) / 60)
            };
            ui.label(format!(
                "{} · {} · {age}",
                name.replace('_', " "),
                info.status
            ));
            if let Some(ratio) = info.utilization {
                ui.add(ProgressBar::new(ratio as f32).show_percentage());
            }
            if let Some(reset) = info.resets_at {
                let left = reset.saturating_sub(now());
                ui.small(if left == 0 {
                    "Reset window elapsed".into()
                } else {
                    format!("Resets in {}h {}m", left / 3600, left / 60 % 60)
                });
            }
        }
        ui.small("Provider events are snapshots, not a live account balance.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editing_id_does_not_invalidate_saved_model() {
        let ctx = Context::default();
        let mut selected = Model::default();
        let mut picker = ModelPicker {
            draft: Some(Model {
                id: String::new(),
                ..Model::default()
            }),
            ..Default::default()
        };
        let _ = ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                assert!(!picker.controls(ui, &mut selected, false));
            });
        });
        assert_eq!(selected, Model::default());
    }
}
