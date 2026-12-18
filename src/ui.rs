mod dialogs;
use crate::{
    Dialog, Molt,
    agent::{Role, SHELL},
    art::*,
    workbench::View,
};
pub(crate) use dialogs::ModelPicker;
use eframe::egui::*;
use std::{path::Path, sync::atomic::Ordering, time::Instant};
const BAR: f32 = 218.;
fn folder(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}
fn shorten(s: &str, n: usize) -> String {
    let s = s.lines().next().unwrap_or_default();
    if s.chars().count() > n {
        format!("{}…", s.chars().take(n).collect::<String>())
    } else {
        s.into()
    }
}
fn row(ui: &mut Ui, id: impl std::hash::Hash, r: Rect, enabled: bool) -> Response {
    ui.interact(
        r,
        ui.id().with(id),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    )
    .on_hover_cursor(if enabled {
        CursorIcon::PointingHand
    } else {
        CursorIcon::Default
    })
}
fn space(ui: &mut Ui, r: Rect) -> Ui {
    let mut inner = ui.new_child(
        UiBuilder::new()
            .max_rect(r)
            .layout(Layout::top_down(Align::Min)),
    );
    inner.set_clip_rect(r);
    inner
}
fn text(p: &Painter, at: Pos2, label: &str, size: f32, col: Color32) {
    p.text(
        at,
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(size),
        col,
    );
}
fn glyph(ui: &mut Ui, center: Pos2, id: &str, kind: Icon, c: Palette) -> bool {
    let r = Rect::from_center_size(center, Vec2::splat(28.));
    let res = row(ui, id, r, true);
    if res.hovered() {
        ui.painter().rect_filled(r, 7., c.hover);
    }
    icon(ui.painter(), center, kind, c.muted);
    res.on_hover_text(id).clicked()
}
impl Molt {
    fn palette(&self) -> Palette {
        colors(self.prefs.light)
    }
    fn open(&mut self, dialog: Dialog) {
        self.picker = ModelPicker::default();
        self.dialog = Some(dialog);
        self.search.clear();
        self.focus = false;
    }
    fn work(&mut self, ctx: &Context, view: View) {
        let path = self.session().cwd().to_owned();
        self.bench.show_view(ctx, &path, view);
    }
    pub(super) fn desktop(&mut self, ctx: &Context) {
        if self.dialog.is_none() && self.bench.confirm.is_none() {
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::N)) {
                self.new_chat(self.session().cwd().to_owned())
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::K)) {
                self.open(Dialog::Search)
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Comma)) {
                self.open(Dialog::Settings)
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::B)) {
                self.sidebar = !self.sidebar;
            }
        }
        let c = self.palette();
        CentralPanel::default()
            .frame(Frame::NONE.fill(c.bg))
            .show(ctx, |ui| {
                let mut main = ui.max_rect();
                let nav = self.sidebar && (!self.bench.open || main.width() > 1030.);
                if nav {
                    self.navigation(ui);
                    main.min.x += BAR;
                }
                if self.bench.open {
                    let width = (main.width() * 0.39).clamp(290., 480.);
                    let r = Rect::from_min_max(pos2(main.right() - width, 0.), main.max);
                    main.max.x -= width;
                    ui.painter().rect_filled(r, 0., c.side);
                    ui.painter()
                        .vline(r.left(), r.y_range(), Stroke::new(1_f32, c.edge));
                    if let Some(attach) = self.bench.panel(&mut space(ui, r.shrink(12.))) {
                        self.chats[self.active].draft.push_str(&attach);
                        self.focus = true;
                        self.dirty();
                    }
                }
                self.header(ui, main, nav);
                let empty = self.session().history.is_empty();
                let review = self.session().review().is_some();
                let w = (main.width() - 48.).min(704.);
                let x = main.center().x;
                let editor_height = if review {
                    230.
                } else {
                    let font = FontId::proportional(self.prefs.font as f32);
                    let measured = ui
                        .painter()
                        .layout(self.chats[self.active].draft.clone(), font, c.ink, w - 42.)
                        .size()
                        .y;
                    65. + measured.clamp(23., 118.)
                };
                let top = if empty {
                    (main.center().y + 36.).min(main.bottom() - editor_height - 54.)
                } else {
                    main.bottom() - editor_height - 40.
                };
                let dock = Rect::from_min_size(pos2(x - w * 0.5, top), vec2(w, editor_height));
                if empty {
                    let progress = self
                        .wave
                        .map(|t| (t.elapsed().as_secs_f32() / 0.84).min(1.))
                        .unwrap_or(1.);
                    if progress < 1. {
                        ctx.request_repaint()
                    } else {
                        self.wave = None;
                    }
                    let mark = welcome(ui, pos2(x, top - 138.), progress, c);
                    if mark.clicked() && !self.reduced() {
                        self.wave = Some(Instant::now());
                        ctx.request_repaint();
                    }
                    ui.painter().text(
                        pos2(x, top - 88.),
                        Align2::CENTER_CENTER,
                        "What are we building?",
                        FontId::proportional(15.),
                        c.muted,
                    );
                    let cwd = self.session().cwd();
                    let name = shorten(&folder(cwd), 28);
                    let name = ui.painter().layout_no_wrap(name, bold(13.), c.ink);
                    let r =
                        Rect::from_center_size(pos2(x, top - 34.), vec2(113. + name.size().x, 30.));
                    let picker =
                        row(ui, "project", r, true).on_hover_text(cwd.display().to_string());
                    let p = ui.painter();
                    if picker.hovered() {
                        p.rect_filled(r, 8., c.hover);
                    }
                    icon(p, r.left_center() + vec2(16., 0.), Icon::Folder, c.muted);
                    text(p, r.left_center() + vec2(32., 0.), "Work in", 13., c.muted);
                    p.galley(
                        r.left_center() + vec2(82., -name.size().y * 0.5),
                        name,
                        c.ink,
                    );
                    icon(p, r.right_center() - vec2(14., 0.), Icon::Down, c.faint);
                    if picker.clicked() {
                        self.open(Dialog::Project)
                    }
                } else {
                    self.transcript(
                        ui,
                        Rect::from_min_max(
                            pos2(dock.left(), 59.),
                            dock.right_top() - vec2(0., 16.),
                        ),
                    );
                }
                if review {
                    self.approval(ui, dock)
                } else {
                    self.composer(ui, dock)
                }
                if let Some(warning) = &self.warning {
                    let r = Rect::from_center_size(pos2(x, main.bottom() - 14.), vec2(w, 22.));
                    ui.painter().rect_filled(r, 5., c.raised);
                    text(
                        ui.painter(),
                        r.left_center() + vec2(8., 0.),
                        &shorten(warning, (w / 8.) as usize),
                        12.,
                        c.accent,
                    );
                    if row(ui, "warning", r, true).on_hover_text(warning).clicked() {
                        self.warning = None;
                    }
                }
            });
        if let Some(dialog) = self.dialog {
            self.dialog_ui(ctx, dialog);
        }
    }
    fn navigation(&mut self, ui: &mut Ui) {
        let p = ui.painter().clone();
        let c = self.palette();
        let h = ui.max_rect().height();
        p.rect_filled(Rect::from_min_size(Pos2::ZERO, vec2(BAR, h)), 0., c.side);
        p.vline(BAR, 0.0..=h, Stroke::new(1_f32, c.edge));
        let active_count = (0..self.chats.len())
            .filter(|&i| self.running(i) || self.chats[i].unread)
            .count();
        pip(
            &p,
            LANDING,
            0.35,
            if self.session().review().is_some() {
                0.9
            } else {
                0.
            },
            0.,
            Vec2::ZERO,
        );
        p.text(
            pos2(49., 29.),
            Align2::LEFT_CENTER,
            "Molt",
            bold(18.),
            c.ink,
        );
        if glyph(ui, pos2(BAR - 24., 29.), "Hide sidebar", Icon::Panel, c) {
            self.sidebar = false;
        }
        for (n, (label, kind, key)) in [
            ("New conversation", Icon::Plus, "N"),
            ("Search", Icon::Search, "K"),
            ("Activity", Icon::Activity, ""),
        ]
        .into_iter()
        .enumerate()
        {
            let r = Rect::from_min_size(pos2(10., 59. + n as f32 * 32.), vec2(BAR - 20., 30.));
            let res = row(ui, label, r, true);
            if res.hovered() || (n == 0 && self.session().history.is_empty()) {
                p.rect_filled(r, 7., c.hover);
            }
            icon(&p, r.left_center() + vec2(17., 0.), kind, c.muted);
            text(&p, r.left_center() + vec2(35., 0.), label, 13., c.ink);
            if n != 2 {
                let modifier = if cfg!(target_os = "macos") {
                    "⌘"
                } else {
                    "Ctrl+"
                };
                p.text(
                    r.right_center() - vec2(10., 0.),
                    Align2::RIGHT_CENTER,
                    format!("{modifier}{key}"),
                    FontId::proportional(11.),
                    c.faint,
                );
            } else if active_count > 0 {
                p.text(
                    r.right_center() - vec2(10., 0.),
                    Align2::RIGHT_CENTER,
                    active_count,
                    bold(12.),
                    c.accent,
                );
            }
            if res.clicked() {
                match n {
                    0 => self.new_chat(self.session().cwd().to_owned()),
                    1 => self.open(Dialog::Search),
                    _ => self.open(Dialog::Activity),
                }
            }
        }
        let mut list = space(
            ui,
            Rect::from_min_max(pos2(10., 173.), pos2(BAR - 7., h - 55.)),
        );
        ScrollArea::vertical()
            .id_salt("projects")
            .show(&mut list, |ui| {
                ui.spacing_mut().item_spacing.y = 1.;
                let pinned: Vec<_> = self
                    .chats
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| c.pinned && !c.archived)
                    .map(|(i, _)| i)
                    .collect();
                if !pinned.is_empty() {
                    ui.add_space(5.);
                    ui.label(RichText::new("  Pinned").size(12.).color(c.faint));
                    for idx in pinned {
                        self.chat_row(ui, idx)
                    }
                    ui.add_space(12.);
                }
                let (r, _) = ui.allocate_exact_size(vec2(BAR - 20., 27.), Sense::hover());
                text(
                    ui.painter(),
                    r.left_center() + vec2(10., 0.),
                    "Projects",
                    12.,
                    c.faint,
                );
                if glyph(
                    ui,
                    r.right_center() - vec2(14., 0.),
                    "Add project",
                    Icon::Plus,
                    c,
                ) {
                    self.pick_folder()
                }
                for path in self.projects() {
                    let (r, _) = ui.allocate_exact_size(vec2(BAR - 20., 30.), Sense::hover());
                    let mut hit = r;
                    hit.max.x -= 30.;
                    let res = row(ui, &path, hit, true).on_hover_text(path.display().to_string());
                    if res.hovered() {
                        ui.painter().rect_filled(hit, 7., c.hover);
                    }
                    let folded = self.collapsed.contains(&path);
                    let color = if self.session().cwd() == path {
                        c.ink
                    } else {
                        c.muted
                    };
                    icon(
                        ui.painter(),
                        r.left_center() + vec2(16., 0.),
                        Icon::Folder,
                        color,
                    );
                    text(
                        &ui.painter().with_clip_rect(hit.intersect(ui.clip_rect())),
                        r.left_center() + vec2(32., 0.),
                        &shorten(&folder(&path), 20),
                        13.,
                        color,
                    );
                    if res.clicked() {
                        if folded {
                            self.collapsed.remove(&path);
                        } else {
                            self.collapsed.insert(path.clone());
                        }
                    }
                    if glyph(
                        ui,
                        r.right_center() - vec2(14., 0.),
                        &format!("New in {}", path.display()),
                        Icon::Plus,
                        c,
                    ) {
                        self.collapsed.remove(&path);
                        self.new_chat(path.clone());
                    }
                    if !folded {
                        let mut sessions: Vec<_> = self
                            .chats
                            .iter()
                            .enumerate()
                            .filter(|(_, chat)| {
                                chat.session.cwd() == path
                                    && !chat.archived
                                    && !chat.pinned
                                    && (!chat.session.history.is_empty()
                                        || !chat.draft.is_empty()
                                        || !chat.title.is_empty())
                            })
                            .map(|(id, chat)| (chat.updated, id))
                            .collect();
                        sessions.sort_unstable();
                        if sessions.is_empty() {
                            let (r, _) =
                                ui.allocate_exact_size(vec2(BAR - 20., 23.), Sense::hover());
                            text(
                                ui.painter(),
                                r.left_center() + vec2(32., 0.),
                                "No sessions yet",
                                12.,
                                c.faint,
                            );
                        }
                        for (_, idx) in sessions.into_iter().rev() {
                            self.chat_row(ui, idx);
                        }
                    }
                }
            });
        let r = Rect::from_min_size(pos2(10., h - 44.), vec2(BAR - 20., 33.));
        let res = row(ui, "settings", r, true);
        if res.hovered() {
            p.rect_filled(r, 7., c.hover);
        }
        icon(&p, r.left_center() + vec2(17., 0.), Icon::Settings, c.muted);
        text(&p, r.left_center() + vec2(35., 0.), "Settings", 13., c.ink);
        if res.clicked() {
            self.open(Dialog::Settings)
        }
    }
    fn chat_row(&mut self, ui: &mut Ui, idx: usize) {
        let c = self.palette();
        let chat = &self.chats[idx];
        let (r, _) = ui.allocate_exact_size(vec2(BAR - 20., 28.), Sense::hover());
        let response = row(ui, ("chat", idx), r, true).on_hover_text(format!(
            "{}\n{} · {}",
            chat.title(),
            chat.session.model.provider.name(),
            chat.session.cwd().display()
        ));
        let p = ui.painter();
        if response.hovered() || idx == self.active {
            p.rect_filled(r, 7., c.hover);
        }
        let dot = r.left_center() + vec2(16., 0.);
        if self.running(idx) || chat.unread {
            p.circle_filled(
                dot,
                3.5,
                if chat.session.review().is_some() {
                    CORAL
                } else {
                    c.accent
                },
            );
        } else {
            icon(p, dot, Icon::Chat, c.faint);
        }
        let clipped = p.with_clip_rect(r.shrink2(vec2(5., 0.)).intersect(ui.clip_rect()));
        text(
            &clipped,
            r.left_center() + vec2(31., 0.),
            &shorten(chat.title(), 24),
            12.5,
            if idx == self.active { c.ink } else { c.muted },
        );
        if response.clicked() || response.secondary_clicked() {
            self.select(idx);
            if response.secondary_clicked() {
                self.open(Dialog::Session)
            }
        }
    }
    fn header(&mut self, ui: &mut Ui, main: Rect, nav: bool) {
        let c = self.palette();
        let mut x = main.left() + 20.;
        if !nav {
            if glyph(ui, pos2(x + 5., 26.), "Show sidebar", Icon::Panel, c) {
                self.sidebar = true;
                self.bench.open = false;
            }
            x += 28.;
        }
        let r = Rect::from_min_max(pos2(x, 7.), pos2(main.right() - 120., 46.));
        let res = row(ui, "session", r, true);
        let p = ui.painter().with_clip_rect(r);
        let chat = &self.chats[self.active];
        let empty = chat.session.history.is_empty();
        if !empty {
            text(&p, pos2(x, 15.), &folder(chat.session.cwd()), 11., c.faint);
        }
        p.text(
            pos2(x, if empty { 26. } else { 33. }),
            Align2::LEFT_CENTER,
            shorten(chat.title(), 72),
            bold(13.),
            c.ink,
        );
        if res.on_hover_text("Conversation details").clicked()
            || glyph(
                ui,
                pos2(main.right() - 96., 26.),
                "Session menu",
                Icon::More,
                c,
            )
        {
            self.open(Dialog::Session)
        }
        if glyph(
            ui,
            pos2(main.right() - 62., 26.),
            "Changes & Git",
            Icon::Branch,
            c,
        ) {
            self.work(ui.ctx(), View::Changes)
        }
        if glyph(
            ui,
            pos2(main.right() - 28., 26.),
            "Workspace files",
            Icon::Panel,
            c,
        ) {
            if self.bench.open {
                self.bench.open = false;
                self.bench.confirm = None;
            } else {
                self.work(ui.ctx(), View::Files(Default::default()))
            }
        }
    }
    fn transcript(&self, ui: &mut Ui, r: Rect) {
        let c = self.palette();
        let size = self.prefs.font as f32;
        ScrollArea::vertical()
            .id_salt(("history", self.active))
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(&mut space(ui, r), |ui| {
                ui.set_max_width(r.width() - 12.);
                for (idx, entry) in self.session().history.iter().enumerate() {
                    ui.push_id((self.active, idx), |ui| {
                        match entry.role {
                            Role::User => {
                                Frame::new()
                                    .fill(c.raised)
                                    .corner_radius(10.)
                                    .inner_margin(11.)
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.add(
                                            Label::new(RichText::new(&entry.text).size(size))
                                                .wrap()
                                                .selectable(true),
                                        );
                                    });
                            }
                            Role::Command | Role::Output => {
                                let is_cmd = entry.role == Role::Command;
                                let label = if is_cmd {
                                    shorten(&entry.text, 52)
                                } else {
                                    format!("Output  ·  {}", shorten(&entry.text, 32))
                                };
                                CollapsingHeader::new(
                                    RichText::new(label).color(c.muted).size(12.),
                                )
                                .id_salt(idx)
                                .show(ui, |ui| {
                                    ui.add(
                                        Label::new(
                                            RichText::new(&entry.text).monospace().size(12.),
                                        )
                                        .wrap()
                                        .selectable(true),
                                    );
                                    if ui.small_button("Copy").clicked() {
                                        ui.ctx().copy_text(entry.text.clone())
                                    }
                                });
                            }
                            Role::Notice => {
                                ui.add(
                                    Label::new(
                                        RichText::new(&entry.text).color(c.accent).size(13.),
                                    )
                                    .wrap()
                                    .selectable(true),
                                );
                            }
                            Role::Assistant => {
                                ui.add(
                                    Label::new(RichText::new(&entry.text).size(size))
                                        .wrap()
                                        .selectable(true),
                                );
                                if ui.small_button("Copy").clicked() {
                                    ui.ctx().copy_text(entry.text.clone());
                                }
                            }
                        }
                        ui.add_space(9.);
                    });
                }
            });
    }
    fn composer(&mut self, ui: &mut Ui, r: Rect) {
        let c = self.palette();
        let running = self.workers.contains_key(&self.active);
        let id = Id::new(("draft", self.active));
        let p = ui.painter().clone();
        if self.focus && self.dialog.is_none() {
            ui.memory_mut(|m| m.request_focus(id));
            self.focus = false;
        }
        let focused = ui.memory(|m| m.has_focus(id));
        let send_key=self.dialog.is_none() && focused && ui.input(|i|i.events.iter().any(|e|matches!(e,Event::Key{key:Key::Enter,pressed:true,repeat:false,modifiers,..} if modifiers.is_none())));
        p.rect_filled(
            r.translate(vec2(0., 3.)),
            15.,
            Color32::from_black_alpha(20),
        );
        p.rect(
            r,
            15.,
            c.raised,
            Stroke::new(1_f32, if focused { c.faint } else { c.edge }),
            StrokeKind::Inside,
        );
        let inner = Rect::from_min_max(r.min + vec2(14., 11.), r.max - vec2(14., 43.));
        let chat = &mut self.chats[self.active];
        let changed = ScrollArea::vertical()
            .id_salt(("editor", self.active))
            .show(&mut space(ui, inner), |ui| {
                ui.add(
                    TextEdit::multiline(&mut chat.draft)
                        .id(id)
                        .desired_width(f32::INFINITY)
                        .desired_rows(1)
                        .frame(false)
                        .font(FontId::proportional(self.prefs.font as f32))
                        .hint_text(RichText::new("Ask anything, or describe a task").color(c.faint))
                        .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter)),
                )
                .changed()
            })
            .inner;
        if changed {
            self.dirty();
        }
        let center = r.right_bottom() - vec2(24., 23.);
        let y = center.y;
        let left = r.left();
        let valid = self.session().model.valid();
        let ready = valid && !self.chats[self.active].draft.trim().is_empty();
        let send = row(
            ui,
            ("send", self.active, running),
            Rect::from_center_size(center, Vec2::splat(30.)),
            ready || running,
        );
        p.rect_filled(
            send.rect,
            9.,
            if ready || running { CORAL } else { c.hover },
        );
        icon(
            &p,
            center,
            if running { Icon::Stop } else { Icon::Arrow },
            if ready || running { COAL } else { c.muted },
        );
        let clicked = send
            .on_hover_text(if running {
                "Stop (Esc)"
            } else {
                "Send (Enter)"
            })
            .clicked();
        if glyph(
            ui,
            pos2(left + 22., y),
            "Attach project text",
            Icon::Plus,
            c,
        ) {
            self.work(ui.ctx(), View::Files(Default::default()));
        }
        let branch = if self.bench.branch.is_empty() {
            "Git".into()
        } else {
            shorten(&self.bench.branch, 10)
        };
        let branch_w = if r.width() < 530. { 55. } else { 100. };
        let git = Rect::from_min_size(pos2(left + 41., y - 13.), vec2(branch_w, 26.));
        let branch_select = row(ui, "branch", git, true);
        if branch_select.hovered() {
            p.rect_filled(git, 6., c.hover);
        }
        icon(&p, git.left_center() + vec2(11., 0.), Icon::Branch, c.muted);
        text(
            &p.with_clip_rect(git),
            git.left_center() + vec2(25., 0.),
            &branch,
            12.,
            c.muted,
        );
        if branch_select
            .on_hover_text("Git status and branches")
            .clicked()
        {
            self.work(ui.ctx(), View::Changes);
        }
        let policy = self.session().policy;
        let rect = Rect::from_min_size(
            git.right_top() + vec2(3., 0.),
            vec2(
                if policy == crate::Policy::Inspect {
                    111.
                } else {
                    66.
                },
                26.,
            ),
        );
        let access = row(ui, "access", rect, !running);
        if access.hovered() {
            p.rect_filled(rect, 6., c.hover);
        }
        let tint = if policy == crate::Policy::Ask {
            c.muted
        } else {
            c.accent
        };
        icon(&p, rect.left_center() + vec2(11., 0.), Icon::Shield, tint);
        text(
            &p,
            rect.left_center() + vec2(24., 0.),
            policy.label(),
            12.,
            tint,
        );
        if access.on_hover_text(policy.description()).clicked() {
            self.open(Dialog::Policy);
        }
        let model = &self.session().model;
        let effort = if model.effort == "auto" {
            String::new()
        } else {
            format!(" · {}", model.effort)
        };
        let caption = if running {
            let w = &self.workers[&self.active];
            if w.stop.load(Ordering::Relaxed) {
                "Stopping…".into()
            } else if w.shell {
                "Running command…".into()
            } else {
                format!("{} working…", model.provider.name())
            }
        } else {
            format!("{}{effort}", model.label())
        };
        let name = p.layout_no_wrap(caption, FontId::proportional(12.5), c.ink);
        let right = center.x - 22.;
        let width = (name.size().x + 47.).min(right - rect.right() - 4.);
        let picker = Rect::from_min_size(pos2(right - width, y - 13.), vec2(width, 26.));
        let pick = row(ui, "model", picker, !running);
        if pick.hovered() {
            p.rect_filled(picker, 6., c.hover);
        }
        let dot = picker.left_center() + vec2(12., 0.);
        for n in 0..6 {
            let v = Vec2::angled(n as f32 * std::f32::consts::PI / 6.) * 5.5;
            p.line_segment([dot - v, dot + v], Stroke::new(1.4_f32, c.accent));
        }
        p.with_clip_rect(picker.shrink2(vec2(20., 0.))).galley(
            picker.left_center() + vec2(23., -name.size().y * 0.5),
            name,
            c.ink,
        );
        if !running {
            icon(
                &p,
                picker.right_center() - vec2(11., 0.),
                Icon::Down,
                c.faint,
            );
        }
        if pick
            .on_hover_text(format!("{} · {}", model.provider.name(), model.id))
            .clicked()
        {
            self.open(Dialog::Model);
        }
        let m = &self.session().meter;
        let hint = if !valid {
            "Choose a valid model ID"
        } else if running {
            "Esc stops"
        } else {
            "Enter sends   ·   Shift + Enter new line"
        };
        text(&p, r.left_bottom() + vec2(5., 16.), hint, 11., c.faint);
        let usage = if m.calls > 0 {
            format!("{} tokens   ·   {}s", m.tokens, m.elapsed_s)
        } else {
            self.session().model.provider.name().into()
        };
        p.text(
            r.right_bottom() + vec2(-5., 16.),
            Align2::RIGHT_CENTER,
            usage,
            FontId::proportional(11.),
            c.faint,
        );
        let stats = Rect::from_min_size(r.right_bottom() + vec2(-153., 4.), vec2(153., 24.));
        if row(ui, "usage", stats, true)
            .on_hover_text(format!(
                "{} calls · {} last input tokens · View usage",
                m.calls, m.context
            ))
            .clicked()
        {
            self.page = 3;
            self.open(Dialog::Settings);
        }
        if running {
            if clicked {
                self.stop()
            }
        } else if ready
            && self.dialog.is_none()
            && self.bench.confirm.is_none()
            && (clicked || send_key)
        {
            let chat = &mut self.chats[self.active];
            let job = chat.session.submit(std::mem::take(&mut chat.draft));
            self.launch(ui.ctx(), self.active, job);
            self.focus = true;
        }
    }
    fn approval(&mut self, ui: &mut Ui, r: Rect) {
        let c = self.palette();
        let session = self.session();
        let request = session.review().unwrap();
        let call = session.meter.calls;
        let review_id = ("review", self.active, call);
        let cwd = session.cwd().to_str().expect("validated review path");
        let p = ui.painter();
        p.rect(
            r,
            16.,
            c.raised,
            Stroke::new(1_f32, CORAL),
            StrokeKind::Inside,
        );
        icon(p, r.left_top() + vec2(24., 23.), Icon::Shield, c.accent);
        p.text(
            r.left_top() + vec2(42., 23.),
            Align2::LEFT_CENTER,
            "Run this command?",
            bold(14.),
            c.ink,
        );
        p.text(
            r.right_top() + vec2(-16., 23.),
            Align2::RIGHT_CENTER,
            format!("{SHELL}   ·   {} s limit", request.timeout_s),
            FontId::proportional(13.),
            c.muted,
        );
        let body = Rect::from_min_max(r.min + vec2(12., 44.), r.max - vec2(12., 57.));
        p.rect_filled(body, 9., c.side);
        let font = FontId::monospace(13.);
        let readable = ui.fonts_mut(|f| {
            cwd.chars()
                .chain(request.command.chars())
                .all(|c| matches!(c, '\t' | '\n') || f.has_glyph(&font, c))
        });
        let mut area = space(ui, body.shrink(8.));
        ScrollArea::vertical()
            .id_salt(review_id)
            .show(&mut area, |ui| {
                for (label, text) in [("Working directory", cwd), ("Script", &request.command)] {
                    ui.label(RichText::new(label).font(bold(12.)).color(c.muted));
                    ui.add(
                        Label::new(RichText::new(text).font(font.clone()).color(c.ink))
                            .wrap()
                            .selectable(true),
                    );
                    ui.add_space(4.);
                }
            });
        let mut controls = space(
            ui,
            Rect::from_min_max(r.left_bottom() + vec2(16., -46.), r.max - vec2(12., 12.)),
        );
        let mut run = false;
        let mut deny = false;
        controls.push_id(("buttons", review_id), |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                run = ui
                    .add_enabled(
                        readable && self.dialog.is_none() && self.bench.confirm.is_none(),
                        Button::new(RichText::new("Run once").font(bold(14.)).color(COAL))
                            .fill(c.accent)
                            .corner_radius(9.)
                            .min_size(vec2(104., 34.)),
                    )
                    .clicked();
                deny = ui
                    .add_sized(
                        [78., 34.],
                        Button::new(RichText::new("Deny").font(bold(14.)).color(c.ink))
                            .fill(c.side)
                            .corner_radius(9.),
                    )
                    .clicked();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let note = if readable {
                        "Output goes to the selected provider."
                    } else {
                        "Cannot display every character. Deny to continue."
                    };
                    ui.label(RichText::new(note).size(13.).color(c.muted));
                });
            })
        });
        if deny {
            self.stop();
        } else if run
            && readable
            && self.dialog.is_none()
            && self.bench.confirm.is_none()
            && let Some(job) = self.chats[self.active].session.approve(call)
        {
            self.launch(ui.ctx(), self.active, job);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{Completion, Reply};
    use serde_json::json;

    fn frame(app: &mut Molt, ctx: &Context, events: Vec<Event>) -> FullOutput {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(810., 580.))),
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| app.show(ctx))
    }
    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }
    fn fixture() -> (Context, Molt) {
        let ctx = Context::default();
        let mut app = Molt::new(&ctx, std::env::temp_dir());
        app.splash = None;
        frame(&mut app, &ctx, vec![]);
        (ctx, app)
    }
    #[test]
    fn idle_window_has_no_repaint_timer() {
        let (ctx, mut app) = fixture();
        for _ in 0..20 {
            frame(&mut app, &ctx, vec![]);
        }
        let output = frame(&mut app, &ctx, vec![]);
        assert_eq!(
            output.viewport_output[&ViewportId::ROOT].repaint_delay,
            std::time::Duration::MAX
        );
    }
    #[test]
    fn intro_skips_and_drafts_stay_with_their_chat() {
        let (ctx, mut app) = fixture();
        app.splash = Some(std::time::Instant::now());
        frame(&mut app, &ctx, vec![]);
        frame(&mut app, &ctx, vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(app.splash.is_none());
        frame(
            &mut app,
            &ctx,
            vec![
                Event::Text("line".into()),
                key(Key::Enter, Modifiers::SHIFT),
            ],
        );
        assert_eq!(app.chats[0].draft, "line\n");
        frame(&mut app, &ctx, vec![key(Key::N, Modifiers::COMMAND)]);
        assert_eq!(app.active, 1);
        assert!(app.chats[1].draft.is_empty());
        assert_eq!(app.chats[0].draft, "line\n");
        assert!(!app.busy());
    }
    #[test]
    fn navigation_does_not_move_a_review() {
        let (ctx, mut app) = fixture();
        let session = &mut app.chats[0].session;
        session.submit("fixture".into());
        let text = json!({"molt":"shell","command":"echo fixture","timeout_s":4});
        let result = json!({"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","result":text.to_string()});
        session.receive(Completion::parse(&result.to_string()).map(Reply::Model));
        frame(&mut app, &ctx, vec![key(Key::N, Modifiers::COMMAND)]);
        assert_eq!(app.active, 1);
        assert!(!app.busy());
        assert!(app.chats[0].session.review().is_some());
        assert!(app.chats[1].session.approve(1).is_none());
        app.select(0);
        app.stop();
        assert!(!app.busy());
    }
    #[test]
    fn review_needs_a_separate_decision() {
        for allow in [false, true] {
            let (ctx, mut app) = fixture();
            let session = &mut app.chats[0].session;
            session.submit("fixture".into());
            let text = json!({"molt":"shell","command":"echo molt-test","timeout_s":4});
            let result = json!({"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","result":text.to_string()});
            session.receive(Completion::parse(&result.to_string()).map(Reply::Model));
            frame(&mut app, &ctx, vec![]);
            let output = frame(&mut app, &ctx, vec![key(Key::Enter, Modifiers::NONE)]);
            assert_eq!(app.active, 0);
            assert!(app.session().review().is_some());
            assert!(app.workers.is_empty());
            let button = if allow { "Run once" } else { "Deny" };
            let pos = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == button => {
                        let center = t.pos + t.galley.size() * 0.5;
                        assert!(s.clip_rect.contains(center));
                        Some(center)
                    }
                    _ => None,
                })
                .expect("review button visible at minimum size");
            for pressed in [true, false] {
                frame(
                    &mut app,
                    &ctx,
                    vec![
                        Event::PointerMoved(pos),
                        Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                );
            }
            assert!(app.session().review().is_none());
            assert_eq!(app.workers.get(&0).is_some_and(|w| w.shell), allow);
            if allow {
                // Even if the shell result has arrived, Escape must win over the follow-up.
                while !app.workers.get(&0).unwrap().handle.is_finished() {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                frame(&mut app, &ctx, vec![key(Key::Escape, Modifiers::NONE)]);
                assert!(!app.busy());
                assert_eq!(app.session().history.last().unwrap().text, "Stopped");
            }
        }
    }
}
