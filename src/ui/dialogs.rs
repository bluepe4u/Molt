use super::panels::item;
use super::*;
use crate::{
    Policy,
    provider::{self, Consent, Model, effort_name},
};

struct TurnCheck {
    delivery: Delivery,
    chat: ChatId,
    model: Model,
    policy: Policy,
    limits: crate::Limits,
    reviewer: Option<Model>,
}
#[derive(Default)]
pub(crate) struct Overlay {
    pub(crate) anchor: Option<Rect>,
    pub(crate) session: Option<ChatId>,
    pub(super) targets: Vec<ChatId>,
    viewport: Option<Rect>,
    pub(super) input_initialized: bool,
    turn: Option<TurnCheck>,
    full_access: Option<(ChatId, Model, Policy)>,
    checkpoint: bool,
    pub(crate) cursor: usize,
    pub(super) models: setup::ModelPage,
    pub(super) focus_model_choice: bool,
    pub(super) data: Option<super::settings::DataAction>,
    pub(super) project: super::settings::ProjectView,
}
impl Overlay {
    pub(crate) fn shutdown(&mut self) {
        self.models = Default::default();
    }
}
fn action(ui: &mut Ui, kind: Icon, label: &str) -> Response {
    let c = colors(!ui.visuals().dark_mode);
    let (r, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 31.), Sense::click());
    named_button(ui, &hit, label);
    let p = ui.painter();
    row_fill(ui, &hit, false);
    let danger = matches!(kind, Icon::Trash);
    icon(
        p,
        r.left_center() + vec2(16., 0.),
        kind,
        if danger { c.accent } else { c.muted },
    );
    text(
        p,
        r.left_center() + vec2(34., 0.),
        label,
        13.,
        if danger { c.accent } else { c.ink },
    );
    hit.on_hover_cursor(CursorIcon::PointingHand)
}
impl Molt {
    pub(crate) fn pick_folder(&mut self) {
        let mut picker = rfd::FileDialog::new().set_title("Choose a project for Molt");
        if self.session().has_project() {
            picker = picker.set_directory(self.session().cwd());
        }
        // Synthetic UI tests exercise cancellation without opening a system dialog.
        let selection = if cfg!(test) {
            None
        } else {
            picker.pick_folder()
        };
        let Some(dir) = selection else {
            if self.dialog.is_none() {
                self.focus = true;
            }
            return;
        };
        match dir.canonicalize() {
            Ok(path) if path.is_dir() && path.to_str().is_some() => self.new_chat(path),
            _ => self.warning = Some("Could not open this project folder.".into()),
        }
    }
    pub(crate) fn dialog_ui(&mut self, ctx: &Context, dialog: Dialog) {
        let c = self.palette();
        // Escape belongs to the innermost popup first. Otherwise close before
        // any text-field shortcut or confirmation can process this input.
        if !Popup::is_any_open(ctx)
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            if !(dialog == Dialog::Settings && self.page == Page::Models && self.back_from_models())
            {
                self.dismiss_dialog();
            }
            ctx.request_repaint();
            return;
        }
        let screen = ctx.content_rect();
        let settings = dialog == Dialog::Settings;
        let (w, h): (f32, f32) = match dialog {
            Dialog::Settings => (1120., 800.),
            Dialog::Search => (650., 620.),
            Dialog::ConfirmTurn => (470., 490.),
            Dialog::ConfirmFullAccess => (470., 470.),
            Dialog::Boundaries => (420., 330.),
            Dialog::Model => ((screen.width() * 0.32).clamp(340., 420.), 520.),
            Dialog::Project => (320., 260.),
            Dialog::Plan => (346., 458.),
            Dialog::Policy => (390., 500.),
            Dialog::Rename => (325., 160.),
            Dialog::Snooze => (260., 220.),
            Dialog::Actions => (272., 278.),
            Dialog::Session => (242., 360.),
        };
        let width = w.min(screen.width() - 36.);
        let height = h.min(screen.height() - 36.);
        let mut limit = height;
        let id = Id::new(("dialog", dialog as u8));
        let mut modal = Modal::new(id).backdrop_color(Color32::from_black_alpha(140));
        if let Some(a) = self.overlay.anchor {
            if self
                .overlay
                .viewport
                .replace(screen)
                .is_some_and(|was| was != screen)
            {
                self.dismiss_dialog();
                ctx.request_repaint();
                return;
            }
            let below = screen.bottom() - a.bottom() - 14.;
            let above = a.top() - screen.top() - 14.;
            let up = below < height && above > below;
            limit = (if up { above } else { below }).min(height);
            let x = match dialog {
                Dialog::Project => a.center().x - width * 0.5,
                Dialog::Plan | Dialog::Policy => a.left(),
                Dialog::Session if self.overlay.session.is_some() => a.left() + 24.,
                _ => a.right() - width,
            };
            let anchor = pos2(
                x.clamp(8., screen.right() - width - 8.),
                if up { a.top() - 5. } else { a.bottom() + 5. },
            );
            modal = modal
                .area(
                    Area::new(id)
                        .order(Order::Foreground)
                        .sense(Sense::hover())
                        .movable(false)
                        .pivot(if up {
                            Align2::LEFT_BOTTOM
                        } else {
                            Align2::LEFT_TOP
                        })
                        .fixed_pos(anchor),
                )
                .backdrop_color(Color32::TRANSPARENT);
        }
        let pad = if settings {
            0.
        } else if dialog == Dialog::Model {
            6.
        } else if matches!(
            dialog,
            Dialog::Search | Dialog::ConfirmTurn | Dialog::ConfirmFullAccess
        ) {
            16.
        } else {
            9.
        };
        let old_prefs = self.prefs.clone();
        let old_model = self.session().model.clone();
        let popup_frame = Frame::new()
            .fill(if settings { c.bg } else { c.raised })
            .corner_radius(if settings {
                20.
            } else if dialog == Dialog::Model {
                10.
            } else {
                12.
            })
            .inner_margin(pad)
            .stroke(Stroke::new(1_f32, c.edge))
            .shadow(ctx.style().visuals.popup_shadow);
        let response = modal.frame(popup_frame).show(ctx, |ui| {
            ui.set_width(width - 2. * pad - 2.);
            if settings {
                self.settings(ui, height - 2.);
                return;
            }
            if dialog == Dialog::Search {
                self.palette_dialog(ui);
                return;
            }
            if dialog == Dialog::Model {
                let locked = !self.session().history.is_empty();
                let reduced = self.reduced();
                let choice = self.picker.controls(
                    ui,
                    &old_model,
                    locked,
                    &mut self.prefs,
                    limit - 2. * pad - 2. - picker::MANAGE_HEIGHT,
                    reduced,
                );
                if picker::manage(ui, locked, c) {
                    self.open_models();
                } else if let Some(picked) = choice
                    && self.prefs.enabled(&picked)
                    && (!locked || picked.provider == old_model.provider)
                {
                    let session = &mut self.chats[&self.active].session;
                    if (picked.provider != old_model.provider && session.policy == Policy::Auto)
                        || (picked != old_model && session.policy == Policy::FullAccess)
                    {
                        session.policy = Policy::Manual;
                    }
                    let toggled =
                        picked.ultracode != old_model.ultracode && picked.id == old_model.id;
                    if self.setup.blocked(picked.provider).is_none() {
                        self.setup.first_run = false;
                    }
                    self.prefs.remember(&picked);
                    session.model = picked;
                    if !toggled {
                        ui.close();
                    }
                }
                return;
            }
            ui.set_max_height(limit - 24.);
            ScrollArea::vertical()
                .max_height(limit - 24.)
                .auto_shrink([false, true])
                .show_named(ui, "dialog", |ui| {
                    ui.set_max_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 3.;
                    self.menu_content(ui, dialog);
                });
        });
        if self.dialog == Some(dialog)
            && (response.response.should_close()
                || (!response.any_popup_open && response.backdrop_response.clicked()))
        {
            self.dismiss_dialog();
        }
        if self.dialog != Some(dialog) {
            Popup::close_all(ctx);
            ctx.request_repaint();
        }
        if self.prefs.light != old_prefs.light {
            style(ctx, self.prefs.light);
        }
        if old_prefs != self.prefs || old_model != self.session().model {
            self.dirty();
        }
    }
    pub(super) fn start_turn_check(&mut self, _ctx: &Context, delivery: Delivery) {
        self.overlay.turn = Some(TurnCheck {
            delivery,
            chat: self.active,
            model: self.session().model.clone(),
            policy: self.session().policy,
            limits: self.prefs.turn_budgets.limits(self.session()),
            reviewer: self
                .session()
                .model
                .provider
                .reviewer(self.prefs.reviewer_id(self.session().model.provider)),
        });
    }
    fn turn_dialog(&mut self, ui: &mut Ui) {
        let Some(check) = &mut self.overlay.turn else {
            ui.close();
            return;
        };
        let session = &self.chats[&self.active].session;
        let route = check.model.provider;
        if check.chat != self.active
            || check.model != session.model
            || check.policy != session.policy
            || check.limits != self.prefs.turn_budgets.limits(session)
            || check.reviewer != route.reviewer(self.prefs.reviewer_id(route))
            || check.model.authorized(None)
        {
            ui.close();
            return;
        }
        ui.label(RichText::new(check.model.label()).size(17.).strong());
        match check.delivery {
            Delivery::Queued => {
                let Some(text) = self.chats[&self.active].queued.as_deref() else {
                    ui.close();
                    return;
                };
                ui.label(format!("Queued: {}", shorten(text, 64)))
                    .on_hover_text(text);
            }
            Delivery::Background => {
                ui.label("Send in the background and open a new chat.");
            }
            Delivery::Here => (),
        }
        ui.add_space(6.);
        ui.strong(check.limits.confirmation());
        if check.policy == Policy::Auto
            && let Some(reviewer) = &check.reviewer
        {
            ui.label(format!("Auto reviews by {} count toward these limits. Shares your messages, boundaries and proposed scripts on this connection. Approved scripts run without asking.", reviewer.id));
        }
        let action = match check.model.provider {
            provider::Provider::ClaudeCode => {
                ui.strong("Claude Code plan · Official CLI");
                ui.label("Send the working context, attachments and follow-up results via your Claude Code subscription? Anthropic may use paid usage credits if enabled. No API-key fallback.");
                Some((Consent::ClaudePlan, "Send via Claude Code"))
            }
            provider::Provider::Direct(p) => {
                ui.strong(format!("{} · Direct HTTPS", p.name()));
                ui.monospace(p.host());
                ui.label(format!(
                    "Reasoning: {} · Separate API billing",
                    effort_name(&check.model.effort)
                ));
                ui.label("Send the working context, attachments and subsequent tool results with your saved API key? This does not use your subscription.");
                Some((Consent::Direct(p), "Send via direct API"))
            }
            provider::Provider::Api(gateway) => {
                ui.strong(format!(
                    "{} · Separate API billing",
                    gateway.protocol.name()
                ));
                ui.monospace(format!("http://127.0.0.1:{}", gateway.port));
                ui.label("Send this chat’s working context, attachments and subsequent tool results to this gateway? The gateway controls upstream routing and charges. This is not a subscription request.");
                Some((Consent::Api(gateway), "Send via API this turn"))
            }
            _ => None,
        };
        if session.sends_project(self.prefs.share_reads) {
            ui.weak("Includes a short project snapshot, and AGENTS.md if there is one.");
        }
        match check.policy {
            Policy::FullAccess => {
                ui.colored_label(CORAL, "Full access: commands run without review.");
            }
            Policy::Manual => {
                ui.weak("Each shell script still needs its own approval.");
            }
            _ => (),
        }
        ui.add_space(12.);
        let mut confirmed = None;
        ui.horizontal(|ui| {
            // Keep Cancel first even as the asynchronously checked offer changes.
            let offer = action.map_or(0., |(_, label)| {
                let size = ui
                    .painter()
                    .layout_no_wrap(
                        label.into(),
                        TextStyle::Button.resolve(ui.style()),
                        controls::palette(ui).accent,
                    )
                    .size();
                (size.x + 2. * ui.spacing().button_padding.x).max(126.)
                    + ui.spacing().item_spacing.x
            });
            ui.add_space((ui.available_width() - 75. - offer).max(0.));
            if ui
                .add_sized([75., 32.], Button::new("Cancel").corner_radius(8.))
                .clicked()
            {
                ui.close();
            }
            if let Some((consent, label)) = action
                && ui
                    .add(panels::primary(label, self.prefs.light).min_size(vec2(126., 32.)))
                    .clicked()
            {
                confirmed = Some(consent);
            }
        });
        if let Some(consent) = confirmed {
            let delivery = check.delivery;
            let limits = check.limits;
            self.overlay.turn = None;
            self.send_message(ui.ctx(), self.active, delivery, Some((consent, limits)));
            ui.close();
        }
    }
    fn confirm_full_access(&mut self, ui: &mut Ui) {
        let Some((id, model, previous)) = &self.overlay.full_access else {
            ui.close();
            return;
        };
        let chat = &self.chats[&self.active];
        if *id != self.active
            || !chat.session.has_project()
            || chat.retired
            || self.running(*id)
            || *model != chat.session.model
            || *previous != chat.session.policy
        {
            ui.close();
            return;
        }
        ui.label(
            RichText::new("Allow full access for this chat?")
                .size(18.)
                .strong(),
        );
        ui.label(format!("{} · {}", model.provider.name(), model.label()));
        ui.add(
            Label::new(RichText::new(chat.session.cwd().display().to_string()).monospace())
                .wrap()
                .selectable(true),
        );
        ui.separator();
        ui.strong("Commands run as you, without prompts or a reviewer.");
        ui.label("The agent can read, change or delete files outside this folder, run software and send data over the network. Auto boundaries do not apply. Only use this with trusted projects and inputs.");
        ui.label("Includes queued and background work in this chat. Stop cancels work but cannot undo it. Change the shield setting to revoke access. Resets on model change, fork or restart.");
        ui.add_space(6.);
        ui.checkbox(
            &mut self.overlay.checkpoint,
            "Require Git checkpoints before commands",
        );
        if self.overlay.checkpoint {
            ui.weak("Requires a Git root. Copies text files that Git doesn’t ignore. A failed capture prevents launch.");
        } else {
            ui.weak("No automatic backup. Works with or without Git.");
        }
        ui.add_space(12.);
        ui.horizontal(|ui| {
            if ui.add_sized([80., 32.], Button::new("Cancel")).clicked() {
                ui.close();
            }
            if ui
                .add(
                    panels::primary("Enable full access", self.prefs.light)
                        .min_size(vec2(150., 32.)),
                )
                .clicked()
            {
                let chat = &mut self.chats[&self.active];
                chat.checkpoint = self.overlay.checkpoint;
                chat.session.policy = Policy::FullAccess;
                self.dirty();
                ui.close();
            }
        });
    }
    fn menu_content(&mut self, ui: &mut Ui, dialog: Dialog) {
        match dialog {
            Dialog::ConfirmTurn => self.turn_dialog(ui),
            Dialog::ConfirmFullAccess => self.confirm_full_access(ui),
            Dialog::Project => {
                ui.label("Start a conversation in");
                if item(ui, "No folder", "Chat only", !self.session().has_project()).clicked() {
                    self.new_chat(Default::default());
                    return;
                }
                for path in self.projects() {
                    if item(
                        ui,
                        &folder(&path),
                        &path.display().to_string(),
                        self.session().cwd() == path,
                    )
                    .on_hover_text(path.display().to_string())
                    .clicked()
                    {
                        self.new_chat(path);
                    }
                }
                ui.separator();
                if item(ui, "+    Add a project…", "", false).clicked() {
                    self.pick_folder();
                }
            }
            Dialog::Policy => {
                ui.weak("Command permissions");
                for mode in [
                    Policy::Plan,
                    Policy::Manual,
                    Policy::Auto,
                    Policy::FullAccess,
                ] {
                    if mode == Policy::FullAccess {
                        ui.separator();
                    }
                    if self.session().has_project()
                        && item(ui, mode.label(), "", self.session().policy == mode).clicked()
                        && !self.running(self.active)
                    {
                        if mode == Policy::FullAccess && self.session().policy != mode {
                            let session = self.session();
                            let scope = (self.active, session.model.clone(), session.policy);
                            self.open(Dialog::ConfirmFullAccess);
                            self.overlay.full_access = Some(scope);
                            return;
                        }
                        self.chats[&self.active].session.policy = mode;
                        if mode == Policy::Auto {
                            self.chats[&self.active].checkpoint = true;
                        }
                        self.dirty();
                        ui.close();
                    }
                    ui.add(
                        Label::new(RichText::new(mode.description(self.prefs.share_reads)).weak())
                            .wrap(),
                    );
                    if mode == Policy::Auto {
                        if self.prefs.share_reads && self.session().boundaries.is_empty() {
                            ui.weak("Supported project reads are shared automatically.");
                        }
                        let route = self.session().model.provider;
                        if let Some(reviewer) = route.reviewer(self.prefs.reviewer_id(route)) {
                            ui.weak(format!(
                                "{} · {} · Edit boundaries in the conversation menu.",
                                route.name(),
                                reviewer.id
                            ));
                        }
                        if route == provider::Provider::Ollama {
                            ui.colored_label(
                                self.palette().accent,
                                "Small local models are weak reviewers.",
                            );
                        }
                    }
                }
            }
            Dialog::Plan => {
                self.plan_limits(ui);
                ui.separator();
                if item(ui, "View usage", "", false).clicked() {
                    self.page = Page::Usage;
                    self.open(Dialog::Settings);
                }
            }
            Dialog::Actions => {
                let cwd = self.session().cwd();
                ui.add(Label::new(name_galley(
                    ui.painter(),
                    &folder(cwd),
                    ui.available_width(),
                    FontId::proportional(13.),
                    self.palette().ink,
                )))
                .on_hover_text(cwd.display().to_string());
                ui.separator();
                for (kind, label, view) in [
                    (Icon::Folder, "Files", View::Files(Default::default())),
                    (Icon::File, "Changes", View::Changes),
                    (Icon::Terminal, "Terminal", View::Terminal),
                    (Icon::Globe, "Web preview", View::Web),
                    (Icon::Branch, "Git actions…", View::History),
                ] {
                    if action(ui, kind, label).clicked() {
                        self.work(ui.ctx(), view);
                        ui.close();
                    }
                }
            }
            Dialog::Snooze => {
                let ids = &self.overlay.targets;
                if ids.len() == 1 {
                    ui.add(Label::new(self.chats[&ids[0]].title()).truncate());
                } else {
                    ui.strong(format!("Snooze {} chats", ids.len()));
                }
                ui.weak("Returns to Needs you after…");
                for (label, hours) in [
                    ("1 hour", 1),
                    ("4 hours", 4),
                    ("1 day", 24),
                    ("1 week", 168),
                ] {
                    if ui
                        .add_enabled(
                            self.can_defer(ids),
                            Button::new(label).min_size(vec2(ui.available_width(), 30.)),
                        )
                        .clicked()
                    {
                        self.defer_chats(ids.clone(), Some(crate::now() + hours * 3600));
                        ui.close();
                        break;
                    }
                }
            }
            Dialog::Boundaries => {
                let idx = self.overlay.session.unwrap_or(self.active);
                ui.strong("Auto review boundaries");
                ui.weak("One restriction per line. Sent only to the reviewer for this conversation. These are instructions, not a sandbox.");
                let editor = ui.add(
                    TextEdit::multiline(&mut self.search)
                        .desired_rows(7)
                        .desired_width(f32::INFINITY)
                        .hint_text("Do not change dependencies"),
                );
                let editor = named_input(editor, "Auto review boundaries");
                if !std::mem::replace(&mut self.overlay.input_initialized, true) {
                    editor.request_focus();
                }
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        ui.close();
                    }
                    if ui
                        .add_enabled(!self.running(idx), Button::new("Save boundaries"))
                        .clicked()
                    {
                        self.chats[&idx].session.boundaries = self
                            .search
                            .lines()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                            .collect();
                        self.dirty();
                        ui.close();
                    }
                });
            }
            Dialog::Rename => {
                let count = self.overlay.targets.len();
                if count > 1 {
                    ui.strong(format!("Rename {count} chats"));
                    ui.weak("Names will be numbered in sidebar order.");
                } else {
                    ui.weak("Rename conversation");
                }
                let input = ui.add(
                    TextEdit::singleline(&mut self.search)
                        .hint_text(if count == 1 {
                            shorten(self.chats[&self.overlay.targets[0]].title(), 90)
                        } else {
                            String::new()
                        })
                        .desired_width(f32::INFINITY)
                        .char_limit(90),
                );
                let input = named_input(input, "Conversation name");
                let submit = input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if !std::mem::replace(&mut self.overlay.input_initialized, true) {
                    input.request_focus();
                }
                let name = self.search.trim();
                let valid = count <= 1 || !name.is_empty();
                if ui.add_enabled(valid, Button::new("Save")).clicked() || (valid && submit) {
                    for (i, id) in self.overlay.targets.iter().enumerate() {
                        let chat = &mut self.chats[id];
                        chat.title = if count > 1 {
                            format!("{name} {}", i + 1)
                        } else {
                            name.into()
                        };
                        chat.named = !chat.title.is_empty();
                        chat.updated = crate::now();
                    }
                    self.inbox.selected.clear();
                    self.dirty();
                    ui.close();
                }
            }
            Dialog::Session => self.session_menu(ui),
            Dialog::Model | Dialog::Search | Dialog::Settings => unreachable!(),
        }
    }
    fn session_menu(&mut self, ui: &mut Ui) {
        let id = self.overlay.session.unwrap_or(self.active);
        let busy = self.running(id);
        let chat = &self.chats[&id];
        ui.add(Label::new(chat.title()).truncate())
            .on_hover_text(format!(
                "{}\n{}",
                chat.title(),
                chat.session.cwd().display()
            ));
        ui.separator();
        if chat.session.policy != Policy::ChatOnly && ui.add_enabled_ui(!busy && !chat.retired, |ui| {
            action(ui, Icon::Shield, "Chat only")
                .on_hover_text("Separate draft with no project data or tools. Use the shield to return to project work.")
                .clicked()
        }).inner {
            self.chats[&id].session.policy = Policy::ChatOnly;
            self.dirty();
            ui.close();
            return;
        }
        if ui
            .add_enabled_ui(!busy && chat.session.has_project(), |ui| {
                action(ui, Icon::Shield, "Auto boundaries…").clicked()
            })
            .inner
        {
            self.open(Dialog::Boundaries);
            self.overlay.session = Some(id);
            self.search = self.chats[&id].session.boundaries.join("\n");
            return;
        }
        if action(ui, Icon::Pencil, "Rename").clicked() {
            self.open(Dialog::Rename);
            self.overlay.session = Some(id);
            self.overlay.targets = vec![id];
            if self.chats[&id].named {
                self.search = shorten(&self.chats[&id].title, 90);
            }
            return;
        }
        if ui
            .add_enabled_ui(
                !busy && !chat.retired && !chat.session.history.is_empty(),
                |ui| {
                    action(ui, Icon::Branch, "Fork conversation")
                        .on_disabled_hover_text(
                            "Requires a finished conversation in an available folder.",
                        )
                        .clicked()
                },
            )
            .inner
        {
            self.fork_chat(id);
            ui.close();
            return;
        }
        let chat = &mut self.chats[&id];
        if action(ui, Icon::Pin, if chat.pinned { "Unpin" } else { "Pin" }).clicked() {
            chat.pinned = !chat.pinned;
            self.dirty();
            ui.close();
            return;
        }
        let enabled = !busy && !chat.pinned;
        let hint = if busy {
            "Finish the active task or review first."
        } else {
            "Unpin this chat first."
        };
        if ui
            .add_enabled_ui(enabled, |ui| {
                action(ui, Icon::Check, "Settle")
                    .on_disabled_hover_text(hint)
                    .clicked()
            })
            .inner
        {
            self.defer_chats(vec![id], None);
            ui.close();
            return;
        }
        if ui
            .add_enabled_ui(enabled, |ui| {
                action(ui, Icon::Clock, "Snooze")
                    .on_disabled_hover_text(hint)
                    .clicked()
            })
            .inner
        {
            self.open(Dialog::Snooze);
            self.overlay.session = Some(id);
            self.overlay.targets = vec![id];
            return;
        }
        if action(ui, Icon::Copy, "Copy transcript").clicked() {
            let transcript = chat
                .session
                .history
                .iter()
                .map(|e| format!("{}: {}", serde_json::to_value(e.role).unwrap(), e.text))
                .collect::<Vec<_>>()
                .join("\n\n");
            ui.ctx().copy_text(transcript);
            ui.close();
        }
        ui.separator();
        let trash = ui
            .add_enabled_ui(!busy, |ui| {
                action(ui, Icon::Trash, "Move to Trash")
                    .on_disabled_hover_text("Finish the active task or review first.")
                    .clicked()
            })
            .inner;
        if !busy && trash {
            chat.trashed = true;
            chat.snoozed_until = None;
            chat.settled = true;
            chat.pinned = false;
            let cwd = chat.session.cwd().to_owned();
            if id == self.active {
                self.new_chat(cwd);
            } else {
                self.dirty();
                ui.close();
            }
        }
    }
}
