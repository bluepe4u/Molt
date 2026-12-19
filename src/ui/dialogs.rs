use super::panels::item;
use super::*;
use crate::{
    Policy,
    provider::{self, Consent, Model, Tier, effort_name},
};
use std::sync::mpsc;

struct TurnCheck {
    chat: usize,
    model: Model,
    reply: mpsc::Receiver<Result<Tier, String>>,
    result: Option<Result<Tier, String>>,
}
#[derive(Default)]
pub(crate) struct Overlay {
    pub(crate) anchor: Option<Rect>,
    pub(crate) session: Option<usize>,
    viewport: Option<Rect>,
    pub(super) input_initialized: bool,
    turn: Option<TurnCheck>,
    pub(crate) cursor: usize,
    pub(super) direct: Option<super::direct::DirectForm>,
    pub(super) api: Option<super::settings::ApiForm>,
    pub(super) data: Option<super::settings::DataAction>,
    pub(super) plans: super::plans::Panel,
    pub(super) codex: super::settings::CodexPanel,
    pub(crate) connections: bool,
    pub(crate) connection: Option<usize>,
    pub(crate) network: bool,
}
impl Overlay {
    pub(crate) fn shutdown(&mut self) {
        self.plans.shutdown();
        self.codex.shutdown();
    }
}
fn action(ui: &mut Ui, kind: Icon, label: &str) -> Response {
    let c = colors(!ui.visuals().dark_mode);
    let (r, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 31.), Sense::click());
    named_button(ui, &hit, label);
    let p = ui.painter();
    if hit.hovered() {
        p.rect_filled(r, 7., c.hover);
    }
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
    pub(crate) fn dialog_ui(&mut self, ctx: &Context, dialog: Dialog) {
        let c = self.palette();
        // Escape belongs to the innermost popup first. Otherwise close before
        // any text-field shortcut or confirmation can process this input.
        if !Popup::is_any_open(ctx)
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.dismiss_dialog();
            ctx.request_repaint();
            return;
        }
        let screen = ctx.content_rect();
        let settings = dialog == Dialog::Settings;
        let (w, h): (f32, f32) = match dialog {
            Dialog::Settings => (1120., 800.),
            Dialog::Search => (650., 620.),
            Dialog::ConfirmTurn => (470., 490.),
            Dialog::Boundaries => (420., 330.),
            Dialog::Model => (340., 460.),
            Dialog::Project => (320., 260.),
            Dialog::Plan => (346., 458.),
            Dialog::Policy => (375., 440.),
            Dialog::Rename => (325., 130.),
            Dialog::Actions => (272., 278.),
            Dialog::Session => (215., 285.),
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
        } else if matches!(dialog, Dialog::Search | Dialog::ConfirmTurn) {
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
                if let Some(picked) = self.picker.controls(
                    ui,
                    &old_model,
                    locked,
                    &mut self.prefs,
                    limit - 14.,
                    reduced,
                ) && picked.valid()
                    && (!locked || picked.provider == old_model.provider)
                {
                    let session = &mut self.chats[self.active].session;
                    if picked.provider != old_model.provider
                        && matches!(session.policy, Policy::Inspect | Policy::Auto)
                    {
                        session.policy = Policy::Ask;
                    }
                    let toggled =
                        picked.ultracode != old_model.ultracode && picked.id == old_model.id;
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
    pub(super) fn start_turn_check(&mut self, ctx: &Context) {
        let (tx, rx) = mpsc::channel();
        let cwd = self.session().cwd().to_owned();
        self.overlay.turn = Some(TurnCheck {
            chat: self.active,
            model: self.session().model.clone(),
            reply: rx,
            result: None,
        });
        let ctx = ctx.clone();
        if cfg!(test) || !self.session().model.is_fable() {
            return;
        }
        std::thread::spawn(move || {
            let _ = tx.send(provider::check_tier(&cwd));
            ctx.request_repaint();
        });
    }
    #[cfg(test)]
    pub(super) fn simulate_tier(&mut self, tier: Result<Tier, String>) {
        self.overlay.turn.as_mut().unwrap().result = Some(tier);
    }
    fn turn_dialog(&mut self, ui: &mut Ui) {
        let Some(check) = &mut self.overlay.turn else {
            ui.close();
            return;
        };
        if check.chat != self.active
            || check.model != self.chats[self.active].session.model
            || check.model.authorized(None)
        {
            ui.close();
            return;
        }
        if check.model.is_fable() && check.result.is_none() {
            check.result = match check.reply.try_recv() {
                Ok(t) => Some(t),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("Plan check interrupted. No request sent.".into()))
                }
                Err(mpsc::TryRecvError::Empty) => None,
            };
        }
        ui.label(RichText::new(check.model.label()).size(17.).strong());
        ui.add_space(6.);
        if self.chats[self.active].session.policy == Policy::Auto {
            let route = check.model.provider;
            if let Some(reviewer) = route.reviewer(self.prefs.reviewer_id(route)) {
                ui.label(format!("Includes up to 32 extra auto-review calls to {} on this connection. Shares your messages, boundaries and proposed scripts. Approved scripts run without asking.", reviewer.id));
            }
        }
        let ultra = check.model.ultracode;
        if ultra {
            ui.strong(format!(
                "Ultracode · {} effort",
                effort_name(&check.model.effort)
            ));
            ui.label("Allow Claude to run autonomous workflows for this message and its follow-ups? Parallel agents can use many more tokens. Claude Code may save workflow scripts and transcripts locally.");
            ui.weak("Agents have no shell or project tools. Each proposed shell command still needs separate approval.");
            ui.add_space(6.);
        }
        let action = match (check.model.provider, &check.result) {
            (provider::Provider::Direct(p), _) => {
                ui.strong(format!("{} · Direct HTTPS", p.name()));
                ui.monospace(p.host());
                ui.label(format!(
                    "Reasoning: {} · Separate API billing",
                    effort_name(&check.model.effort)
                ));
                ui.label("Send the working context, attachments and subsequent tool results with your saved API key? This does not use your subscription. Up to 32 agent requests for this turn; no spending cap.");
                ui.weak("Each shell script still needs its own approval.");
                Some((Consent::Direct(p), "Send via direct API"))
            }
            (provider::Provider::Api(gateway), _) => {
                ui.strong(format!(
                    "{} · Separate API billing",
                    gateway.protocol.name()
                ));
                ui.monospace(format!("http://127.0.0.1:{}", gateway.port));
                ui.label("Send this chat’s working context, attachments and subsequent tool results to this gateway? The gateway controls upstream routing and charges. This is not a subscription request.");
                ui.weak("Allow this message and its follow-ups only (up to 32 agent requests). Each shell script still needs its own approval.");
                Some((Consent::Api(gateway), "Send via API this turn"))
            }
            _ if !check.model.is_fable() => Some((Consent::Workflows(None), "Allow for this turn")),
            (_, None) => {
                ui.weak("Checking your Claude subscription…");
                None
            }
            (_, Some(Err(reason))) => {
                ui.label(reason);
                None
            }
            (_, Some(Ok(tier))) => {
                let label = match tier {
                    Tier::Pro => {
                        ui.strong("Claude Pro · Usage credits required");
                        ui.label("Fable uses separately billed credits for this turn, including all follow-ups and any subagents. Molt cannot check your credit balance or cap the cost.");
                        if ultra {
                            "Allow workflows and use credits"
                        } else {
                            "Use credits for this turn"
                        }
                    }
                    Tier::Max => {
                        ui.strong("Claude Max · Subscription");
                        ui.label("This request and its follow-ups use Claude Code. Plan limits and any extra usage settings on your account still apply.");
                        if ultra {
                            "Allow workflows with Max"
                        } else {
                            "Send with Max"
                        }
                    }
                };
                let grant = if ultra {
                    Consent::Workflows(Some(*tier))
                } else {
                    Consent::Fable(*tier)
                };
                Some((grant, label))
            }
        };
        ui.add_space(12.);
        let mut confirmed = None;
        ui.horizontal(|ui| {
            // Keep Cancel first even as the asynchronously checked offer changes.
            let offer = action.map_or(0., |(_, label)| {
                let size = ui
                    .painter()
                    .layout_no_wrap(label.into(), bold(13.), COAL)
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
                    .add(
                        Button::new(RichText::new(label).font(bold(13.)).color(COAL))
                            .fill(CORAL)
                            .corner_radius(8.)
                            .min_size(vec2(126., 32.)),
                    )
                    .clicked()
            {
                confirmed = Some(consent);
            }
        });
        if let Some(consent) = confirmed {
            self.overlay.turn = None;
            self.send_draft(ui.ctx(), Some(consent));
            ui.close();
        }
    }
    fn menu_content(&mut self, ui: &mut Ui, dialog: Dialog) {
        match dialog {
            Dialog::ConfirmTurn => self.turn_dialog(ui),
            Dialog::Project => {
                ui.add_enabled_ui(false, |ui| {
                    item(ui, "Conversation", "Its own folder  ·  Preview", false);
                });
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
                ui.weak("Command approvals");
                for mode in [Policy::Manual, Policy::Auto, Policy::Plan, Policy::Inspect] {
                    if item(ui, mode.label(), "", self.session().policy == mode).clicked() {
                        self.chats[self.active].session.policy = mode;
                        if mode == Policy::Auto {
                            self.chats[self.active].checkpoint = true;
                        }
                        self.dirty();
                        ui.close();
                    }
                    ui.add(Label::new(RichText::new(mode.description()).weak()).wrap());
                    if mode == Policy::Auto {
                        let route = self.session().model.provider;
                        if let Some(reviewer) = route.reviewer(self.prefs.reviewer_id(route)) {
                            ui.weak(format!(
                                "{} · {} · Edit boundaries in the conversation menu.",
                                route.name(),
                                reviewer.id
                            ));
                        }
                        if route == provider::Provider::Ollama {
                            ui.colored_label(CORAL, "Small local models are weak reviewers.");
                        }
                    }
                }
                ui.separator();
                ui.weak("Approval covers the entire script, including child processes. Molt is not a sandbox.");
            }
            Dialog::Plan => {
                self.plan_limits(ui);
                ui.separator();
                if item(ui, "View usage", "", false).clicked() {
                    self.page = Page::Usage;
                    let plans = std::mem::take(&mut self.overlay.plans);
                    self.open(Dialog::Settings);
                    self.overlay.plans = plans;
                }
            }
            Dialog::Actions => {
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
                ui.separator();
                ui.add_enabled_ui(false, |ui| {
                    item(ui, "Open in editor    ·    Preview", "", false);
                    item(ui, "Project scripts…    ·    Preview", "", false);
                });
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
                        self.chats[idx].session.boundaries = self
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
                ui.weak("Rename conversation");
                let input = ui.add(
                    TextEdit::singleline(&mut self.search)
                        .desired_width(f32::INFINITY)
                        .char_limit(90),
                );
                let input = named_input(input, "Conversation name");
                let submit = input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if !std::mem::replace(&mut self.overlay.input_initialized, true) {
                    input.request_focus();
                }
                if ui.button("Save").clicked() || submit {
                    let idx = self.overlay.session.unwrap_or(self.active);
                    self.chats[idx].title = self.search.trim().into();
                    self.dirty();
                    ui.close();
                }
            }
            Dialog::Session => self.session_menu(ui),
            Dialog::Model | Dialog::Search | Dialog::Settings => unreachable!(),
        }
    }
    fn session_menu(&mut self, ui: &mut Ui) {
        let idx = self.overlay.session.unwrap_or(self.active);
        let busy = self.running(idx);
        if ui
            .add_enabled_ui(!busy, |ui| {
                action(ui, Icon::Shield, "Auto boundaries…").clicked()
            })
            .inner
        {
            self.open(Dialog::Boundaries);
            self.overlay.session = Some(idx);
            self.search = self.chats[idx].session.boundaries.join("\n");
            return;
        }
        if action(ui, Icon::Pencil, "Rename").clicked() {
            self.open(Dialog::Rename);
            self.overlay.session = Some(idx);
            self.search = shorten(self.chats[idx].title(), 90);
            return;
        }
        if ui
            .add_enabled_ui(
                !busy && !self.chats[idx].retired && !self.chats[idx].session.history.is_empty(),
                |ui| action(ui, Icon::Branch, "Fork conversation").clicked(),
            )
            .inner
        {
            self.fork_chat(idx);
            ui.close();
            return;
        }
        let chat = &mut self.chats[idx];
        if action(
            ui,
            Icon::Pin,
            if chat.pinned {
                "Unpin"
            } else {
                "Pin to the top"
            },
        )
        .clicked()
        {
            chat.pinned = !chat.pinned;
            self.dirty();
            ui.close();
            return;
        }
        let archive = ui
            .add_enabled_ui(!busy, |ui| action(ui, Icon::Archive, "Archive").clicked())
            .inner;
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
                action(ui, Icon::Trash, "Move to Trash").clicked()
            })
            .inner;
        if !busy && (archive || trash) {
            chat.trashed = trash;
            chat.archived = true;
            chat.pinned = false;
            let cwd = chat.session.cwd().to_owned();
            if idx == self.active {
                self.new_chat(cwd);
            } else {
                self.dirty();
                ui.close();
            }
        }
    }
}
