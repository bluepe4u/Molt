mod dialogs;
mod direct;
pub(crate) mod panels;
mod picker;
mod plans;
mod reply;
mod settings;
mod setup;
use crate::{
    Dialog, Molt,
    agent::{Role, SHELL},
    art::*,
    workbench::View,
};
pub(crate) use dialogs::Overlay;
use eframe::egui::*;
pub(crate) use picker::ModelPicker;
pub(crate) use settings::Page;
pub(crate) use setup::Setup;
use std::{path::Path, sync::atomic::Ordering, time::Instant};
const BAR: f32 = 264.;
const DRAWER_FRACTION: f32 = 0.42;
fn sidebar_fits(width: f32) -> bool {
    width * (1. - DRAWER_FRACTION) - BAR >= 510.
}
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
// Painter-only controls still need a semantic name and a focus indicator.
fn focus_ring(ui: &Ui, hit: &Response) {
    if hit.has_focus() {
        if hit.gained_focus() && !ui.clip_rect().contains_rect(hit.rect) {
            hit.scroll_to_me_animation(None, style::ScrollAnimation::none());
        }
        ui.painter().rect_stroke(
            hit.rect.expand(1.),
            8.,
            Stroke::new(1.5_f32, colors(!ui.visuals().dark_mode).accent),
            StrokeKind::Outside,
        );
    }
}
fn named_button(ui: &Ui, hit: &Response, label: &str) {
    hit.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::Button,
            hit.enabled() && hit.sense.senses_click(),
            label,
        )
    });
    focus_ring(ui, hit);
}
fn row(ui: &Ui, id: impl std::hash::Hash, r: Rect, enabled: bool) -> Response {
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
    inner.set_clip_rect(r.intersect(ui.clip_rect()));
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
// Use the actual font metrics, including proportional and fallback glyphs.
pub(crate) fn line(p: &Painter, at: Pos2, width: f32, label: &str, font: FontId, color: Color32) {
    let mut job = text::LayoutJob::simple_singleline(
        label.lines().next().unwrap_or_default().into(),
        font,
        color,
    );
    job.wrap = text::TextWrapping::truncate_at_width(width.max(0.));
    let g = p.layout_job(job);
    p.galley(at - vec2(0., g.size().y * 0.5), g, color);
}
fn composer_colors(light: bool) -> Palette {
    let mut c = colors(light);
    if !light {
        c.ink = Color32::from_rgb(237, 237, 239);
        c.muted = Color32::from_rgb(155, 155, 164);
        c.edge = Color32::from_rgb(39, 39, 45);
        c.hover = Color32::from_rgb(41, 41, 46);
    }
    c
}
fn chip_hover(ui: &Ui, hit: &Response, reduced: bool) -> f32 {
    if reduced {
        return f32::from(hit.hovered());
    }
    ui.ctx().animate_bool_with_time_and_easing(
        hit.id.with("hover"),
        hit.hovered(),
        0.12,
        emath::easing::quadratic_out,
    )
}
fn chip_tint(ui: &Ui, hit: &Response, reduced: bool, c: Palette) -> Color32 {
    c.muted.lerp_to_gamma(c.ink, chip_hover(ui, hit, reduced))
}
fn chip(ui: &Ui, hit: &Response, reduced: bool, c: Palette) -> Color32 {
    let hover = chip_hover(ui, hit, reduced);
    if hover > 0. {
        ui.painter()
            .rect_filled(hit.rect, 7., c.hover.gamma_multiply(hover));
    }
    c.muted.lerp_to_gamma(c.ink, hover)
}
fn provider_icon(p: &Painter, dot: Pos2, provider: crate::provider::Provider, c: Palette) {
    use crate::provider::{Protocol, Provider};
    match provider {
        Provider::Api(crate::provider::Gateway { protocol, .. }) | Provider::Direct(protocol) => {
            match protocol {
                Protocol::Anthropic => provider_icon(p, dot, Provider::Claude, c),
                Protocol::OpenAI => provider_icon(p, dot, Provider::OpenAI, c),
                Protocol::Gemini => {
                    let mut pts = vec![];
                    for n in 0..8 {
                        pts.push(
                            dot + Vec2::angled(n as f32 * std::f32::consts::FRAC_PI_4)
                                * if n % 2 == 0 { 7. } else { 3. },
                        );
                    }
                    p.add(Shape::convex_polygon(
                        pts,
                        Color32::from_rgb(104, 151, 255),
                        Stroke::NONE,
                    ));
                }
            }
        }
        Provider::Claude => {
            for n in 0..7 {
                let v = Vec2::angled(n as f32 * std::f32::consts::PI / 7.) * 6.;
                p.line_segment([dot - v, dot + v], Stroke::new(1.3_f32, c.accent));
            }
        }
        crate::provider::Provider::OpenAI => {
            for n in 0..6 {
                let v = Vec2::angled(n as f32 * std::f32::consts::TAU / 6.) * 3.5;
                p.circle_stroke(dot + v, 3.1, Stroke::new(1_f32, c.ink));
            }
        }
        _ => icon(p, dot, Icon::Chat, c.muted),
    }
}
fn glyph(ui: &mut Ui, center: Pos2, id: &str, kind: Icon, c: Palette) -> bool {
    let r = Rect::from_center_size(center, Vec2::splat(28.));
    let res = row(ui, id, r, true);
    named_button(ui, &res, id);
    if res.hovered() {
        ui.painter().rect_filled(r, 7., c.hover);
    }
    icon(ui.painter(), center, kind, c.muted);
    res.on_hover_text(id).clicked()
}
impl Molt {
    fn brand_id(&self) -> TextureId {
        if self.prefs.light {
            self.brand.light.id()
        } else {
            self.brand.dark.id()
        }
    }
    fn palette(&self) -> Palette {
        colors(self.prefs.light)
    }
    fn open(&mut self, dialog: Dialog) {
        self.overlay = Default::default();
        self.picker = ModelPicker::default();
        self.dialog = Some(dialog);
        self.search.clear();
        self.focus = false;
    }
    fn popup(&mut self, dialog: Dialog, r: Rect) {
        self.open(dialog);
        self.overlay.anchor = Some(r);
    }
    fn activity(&mut self) {
        self.bench.hide();
        self.activity = if self.activity.is_some() {
            None
        } else {
            Some(0)
        };
    }
    fn work(&mut self, ctx: &Context, view: View) {
        self.activity = None;
        let path = self.session().cwd().to_owned();
        self.bench.show_view(ctx, &path, view);
    }
    pub(super) fn desktop(&mut self, ctx: &Context) {
        if self.dialog.is_none() && self.bench.confirm.is_none() {
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::O)) {
                self.pick_folder();
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::N)) {
                self.new_chat(self.session().cwd().to_owned())
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::K)) {
                self.open(Dialog::Search)
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Comma)) {
                self.open(Dialog::Settings)
            }
            for (key, view) in [
                (Key::Num1, View::Files(Default::default())),
                (Key::Num2, View::History),
                (Key::Num3, View::Terminal),
            ] {
                if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, key)) {
                    self.work(ctx, view)
                }
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Num4)) {
                self.activity()
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::B)) {
                if (self.bench.open || self.activity.is_some())
                    && !sidebar_fits(ctx.content_rect().width())
                {
                    self.activity = None;
                    self.bench.hide();
                    self.sidebar = true;
                } else {
                    self.sidebar = !self.sidebar;
                }
            }
        }
        let c = self.palette();
        CentralPanel::default()
            .frame(Frame::NONE.fill(c.bg))
            .show(ctx, |ui| {
                let mut main = ui.max_rect();
                let drawer = self.bench.open || self.activity.is_some();
                let width = main.width() * DRAWER_FRACTION;
                let nav = self.sidebar && (!drawer || sidebar_fits(main.width()));
                if nav {
                    self.navigation(ui);
                    main.min.x += BAR;
                }
                if drawer {
                    let r = Rect::from_min_max(pos2(main.right() - width, 0.), main.max);
                    main.max.x -= width;
                    ui.painter().rect_filled(r, 0., c.bg);
                    ui.painter()
                        .vline(r.left(), r.y_range(), Stroke::new(1_f32, c.edge));
                    if let Some(filter) = self.activity {
                        self.activity_panel(ui, r, filter)
                    } else {
                        self.workspace_panel(&mut space(ui, r.shrink(14.)));
                    }
                }
                self.header(ui, main, nav);
                let empty = self.session().history.is_empty();
                let review = self.session().review().is_some();
                let gutter = if main.width() < 515. { 24. } else { 32. };
                let w = (main.width() - gutter * 2.).min(760.);
                let x = main.center().x;
                let editor_height = if review {
                    230.
                } else {
                    let font = FontId::proportional(self.prefs.font as f32 + 0.5);
                    let measured = ui
                        .painter()
                        .layout(self.chats[self.active].draft.clone(), font, c.ink, w - 31.)
                        .size()
                        .y;
                    70. + measured.clamp(24., 118.)
                };
                let top = if empty {
                    (main.center().y + (main.height() * 0.082).min(116.))
                        .min(main.bottom() - editor_height - 44.)
                } else {
                    main.bottom() - editor_height - 46.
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
                    let offset = (top - 112.).clamp(160., 215.);
                    let mark = welcome(ui, self.mascot.id(), pos2(x, top - offset), progress, c);
                    named_button(ui, &mark, "Wave at Pip");
                    if mark.clicked() && !self.reduced() {
                        self.wave = Some(Instant::now());
                        ctx.request_repaint();
                    }
                    tagline(
                        ui.painter(),
                        pos2(x, top - offset * 0.59),
                        if offset < 185. || w < 460. { 29. } else { 36. },
                    );
                    let cwd = self.session().cwd();
                    let mut name =
                        text::LayoutJob::simple_singleline(folder(cwd), bold(14.), c.ink);
                    name.wrap = text::TextWrapping::truncate_at_width(w - 122.);
                    let name = ui.painter().layout_job(name);
                    let r =
                        Rect::from_center_size(pos2(x, top - 39.), vec2(119. + name.size().x, 30.));
                    let picker =
                        row(ui, "project", r, true).on_hover_text(cwd.display().to_string());
                    named_button(ui, &picker, &format!("Choose project: {}", cwd.display()));
                    let p = ui.painter();
                    if picker.hovered() {
                        p.rect_filled(r, 8., c.hover);
                    }
                    icon(p, r.left_center() + vec2(16., 0.), Icon::Folder, c.muted);
                    text(p, r.left_center() + vec2(32., 0.), "Work in", 14., c.muted);
                    p.galley(
                        r.left_center() + vec2(87., -name.size().y * 0.5),
                        name,
                        c.ink,
                    );
                    icon(p, r.right_center() - vec2(14., 0.), Icon::Down, c.faint);
                    if picker.clicked() {
                        self.popup(Dialog::Project, r)
                    }
                } else {
                    self.transcript(
                        ui,
                        main.left(),
                        Rect::from_min_max(
                            pos2(dock.left(), 69.),
                            dock.right_top() - vec2(0., 16.),
                        ),
                    );
                }
                if review {
                    self.approval(ui, dock)
                } else {
                    self.composer(ui, dock);
                    if self.setup.first_run
                        && !drawer
                        && self.active == 0
                        && empty
                        && self.chats.len() == 1
                        && self.chats[0].draft.is_empty()
                        && self.warning.is_none()
                        && !self.running(0)
                    {
                        self.welcome_strip(ui, dock);
                    }
                }
                let show_error =
                    !self.bench.open && self.bench.has_write_error(self.session().cwd());
                let notice = if show_error {
                    Some("Workspace action failed · View details")
                } else {
                    self.warning.as_deref()
                };
                if let Some(warning) = notice {
                    let r = Rect::from_center_size(pos2(x, main.bottom() - 14.), vec2(w, 22.));
                    ui.painter().rect_filled(r, 5., c.raised);
                    text(
                        ui.painter(),
                        r.left_center() + vec2(8., 0.),
                        &shorten(warning, (w / 8.) as usize),
                        12.,
                        c.accent,
                    );
                    let alert = row(ui, "warning", r, true);
                    named_button(ui, &alert, warning);
                    if alert.on_hover_text(warning).clicked() {
                        if show_error {
                            self.work(ctx, View::Changes);
                        } else {
                            self.warning = None;
                        }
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
            .filter(|&i| !self.chats[i].archived && (self.running(i) || self.chats[i].unread))
            .count();
        if self.session().review().is_some() {
            // Keep Pip's raised-claw cue while a command awaits a decision.
            review_pip(&p, self.mascot.id(), LANDING);
        } else {
            let size = Vec2::splat(28.);
            Image::new((self.brand_id(), size)).paint_at(ui, Rect::from_center_size(LANDING, size));
        }
        p.text(
            pos2(53., 50.),
            Align2::LEFT_CENTER,
            "Molt",
            wordmark(23.),
            c.ink,
        );
        if glyph(ui, pos2(BAR - 26., 51.), "Hide sidebar", Icon::Panel, c) {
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
            let r = Rect::from_min_size(pos2(10., 84. + n as f32 * 41.), vec2(BAR - 20., 37.));
            let res = row(ui, label, r, true);
            named_button(ui, &res, label);
            if res.hovered() || (n == 2 && self.activity.is_some()) {
                p.rect_filled(r, 7., c.hover);
            }
            icon(
                &p,
                r.left_center() + vec2(17., 0.),
                kind,
                if n == 2 && active_count > 0 {
                    Color32::from_rgb(174, 119, 235)
                } else {
                    c.muted
                },
            );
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
                    Color32::from_rgb(195, 115, 235),
                );
            }
            if res.clicked() {
                match n {
                    0 => self.new_chat(self.session().cwd().to_owned()),
                    1 => self.open(Dialog::Search),
                    _ => self.activity(),
                }
            }
        }
        let mut list = space(
            ui,
            Rect::from_min_max(pos2(10., 226.), pos2(BAR - 7., h - 55.)),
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
                for (i, path) in self.projects().into_iter().enumerate() {
                    if i > 0 {
                        ui.add_space(6.);
                    }
                    let (r, _) = ui.allocate_exact_size(vec2(BAR - 20., 30.), Sense::hover());
                    let mut hit = r;
                    hit.max.x -= 30.;
                    let res = row(ui, &path, hit, true).on_hover_text(path.display().to_string());
                    if res.hovered() {
                        ui.painter().rect_filled(hit, 7., c.hover);
                    }
                    let folded = self.collapsed.contains(&path);
                    named_button(
                        ui,
                        &res,
                        &format!(
                            "{} {}",
                            if folded { "Expand" } else { "Collapse" },
                            path.display()
                        ),
                    );
                    let color = if self.session().cwd() == path {
                        c.ink
                    } else {
                        c.muted
                    };
                    icon(
                        ui.painter(),
                        r.left_center() + vec2(16., 0.),
                        if res.hovered() || folded {
                            if folded { Icon::Right } else { Icon::Down }
                        } else {
                            Icon::Folder
                        },
                        color,
                    );
                    line(
                        ui.painter(),
                        r.left_center() + vec2(32., 0.),
                        hit.width() - 36.,
                        &folder(&path),
                        FontId::proportional(13.),
                        color,
                    );
                    if res.clicked() {
                        if folded {
                            self.collapsed.remove(&path);
                        } else {
                            self.collapsed.insert(path.clone());
                        }
                    }
                    if ui.rect_contains_pointer(r)
                        && glyph(
                            ui,
                            r.right_center() - vec2(14., 0.),
                            &format!("New in {}", path.display()),
                            Icon::Plus,
                            c,
                        )
                    {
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
        let r = Rect::from_min_size(pos2(10., h - 47.), vec2(107., 33.));
        let plan = r.translate(vec2(113., 0.));
        let hit = row(ui, "plan", plan, true);
        named_button(ui, &hit, "Plan limits");
        if hit.hovered() {
            p.rect_filled(plan, 8., c.hover);
        }
        p.circle_stroke(
            plan.left_center() + vec2(15., 0.),
            5.,
            Stroke::new(2_f32, c.muted),
        );
        text(
            &p,
            plan.left_center() + vec2(28., 0.),
            "Plan limits",
            12.,
            c.muted,
        );
        if hit.clicked() {
            self.popup(Dialog::Plan, plan)
        }
        let res = row(ui, "settings", r, true);
        named_button(ui, &res, "Settings");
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
        let show_more = ui.rect_contains_pointer(r)
            || ui.memory(|m| {
                m.has_focus(ui.id().with(("chat", idx))) || m.has_focus(ui.id().with(("menu", idx)))
            })
            || (self.dialog == Some(Dialog::Session) && self.overlay.session == Some(idx));
        let mut target = r;
        if show_more {
            target.max.x -= 29.;
        }
        let response = row(ui, ("chat", idx), target, true).on_hover_text(format!(
            "{}\n{} · {}",
            chat.title(),
            chat.session.model.provider.name(),
            chat.session.cwd().display()
        ));
        named_button(ui, &response, chat.title());
        let p = ui.painter();
        if show_more || idx == self.active {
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
        } else if chat.pinned {
            icon(p, dot, Icon::Pin, c.faint);
        }
        let mins = crate::now().saturating_sub(chat.updated) / 60;
        let age = match mins {
            0 => "now".into(),
            1..60 => format!("{mins}m"),
            60..1440 => format!("{}h", mins / 60),
            _ => format!("{}d", mins / 1440),
        };
        let right = r.right_center() - vec2(15., 0.);
        let menu = if show_more {
            let hit = row(
                ui,
                ("menu", idx),
                Rect::from_center_size(right, Vec2::splat(27.)),
                true,
            );
            named_button(ui, &hit, "Conversation actions");
            icon(
                p,
                right,
                Icon::More,
                if hit.hovered() { c.ink } else { c.muted },
            );
            hit.on_hover_text("Conversation actions").clicked()
        } else {
            p.text(
                r.right_center() - vec2(7., 0.),
                Align2::RIGHT_CENTER,
                age,
                FontId::proportional(11.),
                c.faint,
            );
            false
        };
        line(
            p,
            r.left_center() + vec2(31., 0.),
            r.width() - 74.,
            chat.title(),
            FontId::proportional(12.5),
            if idx == self.active { c.ink } else { c.muted },
        );
        if menu || response.secondary_clicked() {
            self.popup(Dialog::Session, r);
            self.overlay.session = Some(idx);
        } else if response.clicked() && idx != self.active {
            self.select(idx);
        }
    }
    fn header(&mut self, ui: &mut Ui, main: Rect, nav: bool) {
        let c = self.palette();
        let mut x = main.left() + 20.;
        if !nav {
            if cfg!(target_os = "macos") {
                x += 70.;
            }
            if glyph(ui, pos2(x + 5., 31.), "Show sidebar", Icon::Panel, c) {
                self.sidebar = true;
                self.activity = None;
                self.bench.hide();
            }
            x += 28.;
        }
        let chat = &self.chats[self.active];
        let empty = chat.session.history.is_empty();
        let width = (main.right() - 120. - x).max(0.);
        let r = Rect::from_min_size(pos2(x, 6.), vec2(width, 50.));
        let p = ui.painter();
        if !empty {
            line(
                p,
                pos2(x, 20.),
                width,
                &folder(chat.session.cwd()),
                FontId::proportional(11.5),
                c.faint,
            );
        }
        line(
            p,
            pos2(x, if empty { 31. } else { 40. }),
            width,
            chat.title(),
            bold(13.),
            c.ink,
        );
        let res = ui.interact(r, ui.id().with("session"), Sense::click_and_drag());
        if res.drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        let tooltip = format!("{}\n{}", chat.title(), chat.session.cwd().display());
        let menu = pos2(main.right() - 102., 31.);
        if glyph(ui, menu, "Session menu", Icon::More, c) || res.on_hover_text(tooltip).clicked() {
            self.popup(
                Dialog::Session,
                Rect::from_center_size(menu, Vec2::splat(28.)),
            )
        }
        let actions = menu + vec2(39., 0.);
        if glyph(ui, actions, "Project actions", Icon::Work, c) {
            self.popup(
                Dialog::Actions,
                Rect::from_center_size(actions, Vec2::splat(28.)),
            )
        }
        if glyph(
            ui,
            pos2(main.right() - 28., 31.),
            "Side panel",
            Icon::SidebarRight,
            c,
        ) {
            if self.bench.open || self.activity.is_some() {
                self.activity = None;
                self.bench.hide();
            } else {
                self.work(ui.ctx(), View::Files(Default::default()))
            }
        }
    }
    fn transcript(&mut self, ui: &mut Ui, left: f32, r: Rect) {
        let mut file_preview = None;
        let mut fork = false;
        let jump = self.turn_rail(ui, left, r);
        let c = self.palette();
        let size = self.prefs.font as f32;
        let to_end = Id::new(("latest", self.active));
        let follow = ui
            .data_mut(|data| data.remove_temp::<bool>(to_end))
            .unwrap_or(false);
        let follow = follow
            || (self.dialog.is_none()
                && ui.input(|i| i.modifiers.command && i.key_pressed(Key::End)));
        let result = ScrollArea::vertical()
            .id_salt(("history", self.active))
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(&mut space(ui, r), |ui| {
                ui.set_max_width(r.width());
                for (idx, entry) in self.session().history.iter().enumerate() {
                    ui.push_id((self.active, idx), |ui| {
                        if jump == Some(idx) {
                            ui.scroll_to_cursor(Some(Align::TOP));
                        }
                        match entry.role {
                            Role::User => {
                                ui.add_space(if self.prefs.compact { 2. } else { 10. });
                                Frame::new()
                                    .fill(c.side)
                                    .stroke(Stroke::new(1_f32, c.edge))
                                    .corner_radius(12.)
                                    .inner_margin(Margin::symmetric(14, 10))
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.add(
                                            Label::new(RichText::new(&entry.text).size(size + 0.5))
                                                .wrap()
                                                .selectable(true),
                                        );
                                    });
                                if !self.prefs.compact {
                                    ui.add_space(8.);
                                }
                            }
                            Role::Command | Role::Output => {
                                let history = &self.session().history;
                                if entry.role == Role::Output
                                    && idx > 0
                                    && history[idx - 1].role == Role::Command
                                {
                                    return;
                                }
                                let output = history.get(idx + 1).filter(|e| {
                                    entry.role == Role::Command && e.role == Role::Output
                                });
                                let elapsed = self.shell_times.get(&(self.active, idx + 1));
                                let title = if entry.role == Role::Command {
                                    entry.text.as_str()
                                } else {
                                    "Command output"
                                };
                                if reply::command_row(ui, title, elapsed, c) {
                                    ScrollArea::vertical()
                                        .id_salt("command-detail")
                                        .max_height((r.height() * 0.5).min(320.))
                                        .show(ui, |ui| {
                                            reply::literal(
                                                ui,
                                                if entry.role == Role::Command {
                                                    "Command"
                                                } else {
                                                    "Output"
                                                },
                                                &entry.text,
                                                c,
                                            );
                                            if let Some(output) = output {
                                                ui.separator();
                                                reply::literal(ui, "Output", &output.text, c);
                                            }
                                        });
                                }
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
                                if let Some((at, summary)) = self.summaries.get(&self.active)
                                    && *at == idx
                                {
                                    ui.collapsing("Provider summary", |ui| {
                                        ui.add(Label::new(summary).wrap().selectable(true));
                                    });
                                }
                                reply::show(ui, &entry.text, size, c);
                                let references = reply::references(&entry.text);
                                if !references.is_empty() {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.weak("Files");
                                        for path in references {
                                            if ui
                                                .small_button(shorten(path, 32))
                                                .on_hover_text(format!("Preview locally: {path}"))
                                                .clicked()
                                            {
                                                file_preview = Some(View::Preview(path.into()));
                                            }
                                        }
                                    });
                                }
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 2.;
                                    if panels::tool(ui, Icon::Copy, "Copy reply") {
                                        ui.ctx().copy_text(entry.text.clone());
                                    }
                                    // Fork copies the entire settled context, not a historical prefix.
                                    if idx + 1 == self.session().history.len()
                                        && !self.running(self.active)
                                        && !self.chats[self.active].retired
                                        && self.bench.confirm.is_none()
                                    {
                                        fork = panels::tool(
                                            ui,
                                            Icon::Branch,
                                            "Fork conversation in this folder",
                                        );
                                    }
                                });
                            }
                        }
                        ui.add_space(if self.prefs.compact { 3. } else { 10. });
                    });
                }
                if let Some(worker) = self.workers.get(&self.active) {
                    reply::preview(ui, &worker.preview, worker.shell, false, size, c);
                } else if let Some(preview) = self.interrupted.get(&self.active) {
                    reply::preview(
                        ui,
                        preview,
                        !preview.stdout.is_empty() || !preview.stderr.is_empty(),
                        true,
                        size,
                        c,
                    );
                }
                if follow {
                    ui.scroll_to_cursor(Some(Align::BOTTOM));
                }
            });
        if fork {
            self.fork_chat(self.active);
            return;
        }
        if let Some(view) = file_preview {
            self.work(ui.ctx(), view);
        }
        if result.content_size.y - result.state.offset.y - result.inner_rect.height() > 32. {
            let rect = Rect::from_center_size(r.center_bottom() - vec2(0., 18.), vec2(130., 27.));
            if ui
                .put(
                    rect,
                    Button::new("↓  Jump to latest")
                        .fill(c.raised)
                        .corner_radius(14.),
                )
                .clicked()
            {
                ui.data_mut(|data| data.insert_temp(to_end, true));
                ui.ctx().request_repaint();
            }
        }
        if let Some((idx, at)) = self.acknowledged
            && idx == self.active
            && !self.reduced()
        {
            let t = at.elapsed().as_secs_f32() / 0.64;
            if t < 1. {
                let bounce = (t * std::f32::consts::PI).sin();
                pip(
                    ui.painter(),
                    self.mascot.id(),
                    r.right_bottom() - vec2(16., 12. + bounce * 8.),
                    32.,
                    t,
                );
                ui.ctx().request_repaint();
            }
        }
    }
    fn composer(&mut self, ui: &mut Ui, r: Rect) {
        let c = composer_colors(self.prefs.light);
        let reduced = self.reduced();
        let running = self.workers.contains_key(&self.active);
        let id = Id::new(("draft", self.active));
        if self.dialog.is_some() {
            ui.memory_mut(|m| m.surrender_focus(id));
        }
        let p = ui.painter().clone();
        let restore_focus = self.dialog.is_none()
            && self.bench.confirm.is_none()
            && (ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F6))
                || (self.focus && !self.bench.terminal_open()));
        if restore_focus {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let focused = ui.memory(|m| m.has_focus(id));
        let send_key = self.dialog.is_none() && focused && ui.input(|i| {
            i.events.iter().any(|e|matches!(e,Event::Key{key:Key::Enter,pressed:true,repeat:false,modifiers,..} if modifiers.is_none()))
        });
        let active = focused && !self.chats[self.active].draft.is_empty();
        let focus = if reduced {
            f32::from(active)
        } else {
            ui.ctx().animate_bool_with_time_and_easing(
                id.with("ring"),
                active,
                0.18,
                emath::easing::quadratic_out,
            )
        };
        p.rect_filled(
            r.translate(vec2(0., 3.)),
            15.,
            Color32::from_black_alpha(10),
        );
        p.rect(
            r,
            16.,
            c.raised,
            Stroke::new(1_f32, c.edge.lerp_to_gamma(c.faint, focus)),
            StrokeKind::Inside,
        );
        let inner = Rect::from_min_max(r.min + vec2(13., 17.), r.max - vec2(10., 43.));
        if ui
            .interact(
                inner,
                ui.id().with(("editor-background", self.active)),
                Sense::click() - Sense::focusable_noninteractive(),
            )
            .on_hover_cursor(CursorIcon::Text)
            .clicked()
        {
            self.focus = true;
        }
        let chat = &mut self.chats[self.active];
        let editor = ScrollArea::vertical()
            .id_salt(("editor", self.active))
            .show(&mut space(ui, inner), |ui| {
                ui.add(
                    TextEdit::multiline(&mut chat.draft)
                        .id(id)
                        .desired_width(f32::INFINITY)
                        .desired_rows(1)
                        .frame(false)
                        .font(FontId::proportional(self.prefs.font as f32 + 0.5))
                        .hint_text(RichText::new("Ask anything, or describe a task").color(c.faint))
                        .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter)),
                )
            })
            .inner;
        ui.ctx()
            .accesskit_node_builder(editor.id, |node| node.set_label("Message"));
        // On the first frame after a modal closes egui still guards its layer.
        // Request after registration as well, so the next keystroke goes to the draft.
        if restore_focus {
            editor.request_focus();
            self.focus = false;
        }
        if editor.changed() {
            self.dirty();
        }
        let center = r.right_bottom() - vec2(26., 24.);
        let y = center.y;
        let left = r.left();
        let valid = self.prefs.enabled(&self.session().model);
        let ready = valid
            && !self.workspace_locked()
            && self.bench.confirm.is_none()
            && !self.chats[self.active].draft.trim().is_empty();
        let send = row(
            ui,
            ("send", self.active, running),
            Rect::from_center_size(center, Vec2::splat(30.)),
            ready || running,
        );
        named_button(ui, &send, if running { "Stop" } else { "Send" });
        p.rect_filled(
            send.rect,
            9.,
            if ready || running {
                c.ink
            } else {
                c.ink.gamma_multiply(0.28)
            },
        );
        icon(
            &p,
            center,
            if running { Icon::Stop } else { Icon::Arrow },
            c.bg,
        );
        let clicked = send
            .on_hover_text(if running {
                "Stop (Esc)"
            } else {
                "Send (Enter)"
            })
            .clicked();
        let attach = row(
            ui,
            "attach",
            Rect::from_center_size(pos2(left + 23., y), Vec2::splat(28.)),
            true,
        );
        let tint = chip(ui, &attach, reduced, c);
        named_button(ui, &attach, "Attach project text");
        icon(&p, attach.rect.center(), Icon::Plus, tint);
        if attach.on_hover_text("Attach project text").clicked() {
            self.work(ui.ctx(), View::Files(Default::default()));
        }
        if !cfg!(test) {
            self.bench
                .branch_hint(ui.ctx(), self.chats[self.active].session.cwd());
        }
        let branch = if self.bench.branch.is_empty() {
            self.chats[self.active]
                .tree
                .as_ref()
                .map(|t| t.branch())
                .unwrap_or_else(|| "Git".into())
        } else {
            self.bench.branch.clone()
        };
        let branch_w = if branch == "Git" {
            68.
        } else {
            (p.layout_no_wrap(branch.clone(), FontId::proportional(12.5), c.muted)
                .size()
                .x
                + 52.)
                .min(if r.width() < 530. { 82. } else { 145. })
        };
        let git = Rect::from_min_size(pos2(left + 43., y - 13.), vec2(branch_w, 26.));
        let branch_select = row(ui, "branch", git, true);
        named_button(
            ui,
            &branch_select,
            &format!("Git status and branches: {branch}"),
        );
        let tint = chip(ui, &branch_select, reduced, c);
        icon(&p, git.left_center() + vec2(15., 0.), Icon::Branch, tint);
        line(
            &p,
            git.left_center() + vec2(28., 0.),
            branch_w - 47.,
            &branch,
            FontId::proportional(12.5),
            tint,
        );
        icon(&p, git.right_center() - vec2(12., 0.), Icon::Down, c.faint);
        if branch_select
            .on_hover_text(format!("{branch} · Git status and branches"))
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
        named_button(ui, &access, &format!("Approval mode: {}", policy.label()));
        let control = chip(ui, &access, reduced, c);
        let tint = if policy == crate::Policy::Ask {
            control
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
            self.popup(Dialog::Policy, rect);
        }
        let model = &self.session().model;
        let caption = if running {
            let w = &self.workers[&self.active];
            if w.stop.load(Ordering::Relaxed) {
                "Stopping…".into()
            } else if w.shell {
                "Running command…".into()
            } else {
                format!("{} working…", model.provider.name())
            }
        } else if matches!(model.provider, crate::provider::Provider::Direct(_)) {
            format!("Direct · {}", model.label())
        } else if matches!(model.provider, crate::provider::Provider::Api(_)) {
            format!("API · {}", model.label())
        } else {
            model.label().into()
        };
        let right = center.x - 21.;
        let available = right - rect.right() - 6.;
        let font = FontId::proportional(12.5);
        // Keep the version and billing route before optional effort text.
        let name_width = p
            .layout_no_wrap(caption.clone(), font.clone(), c.ink)
            .size()
            .x;
        let effort = (!running && model.effort != "auto" && !model.efforts().is_empty())
            .then(|| {
                p.layout_no_wrap(
                    crate::provider::effort_name(&model.effort).into(),
                    font.clone(),
                    c.muted,
                )
            })
            .filter(|g| available >= name_width + g.size().x + 58.);
        let effort_w = effort.as_ref().map_or(0., |g| g.size().x + 5.);
        let caption = if name_width + 53. > available
            && model.provider == crate::provider::Provider::Claude
        {
            caption
                .strip_prefix("Claude ")
                .unwrap_or(&caption)
                .to_owned()
        } else {
            caption
        };
        let mut job = text::LayoutJob::simple_singleline(caption, font, c.ink);
        job.wrap = text::TextWrapping::truncate_at_width((available - 53. - effort_w).max(1.));
        let name = p.layout_job(job);
        let width = (name.size().x + 53. + effort_w).min(available);
        let picker = Rect::from_min_size(pos2(right - width, y - 13.), vec2(width, 26.));
        let pick = row(ui, "model", picker, !running);
        named_button(
            ui,
            &pick,
            &format!("Model: {} · {}", model.provider.name(), model.label()),
        );
        chip(ui, &pick, reduced, c);
        provider_icon(&p, picker.left_center() + vec2(17., 0.), model.provider, c);
        let at = picker.left_center() + vec2(30., 0.);
        if let Some(effort) = effort {
            p.galley(
                at + vec2(name.size().x + 5., -effort.size().y / 2.),
                effort,
                c.muted,
            );
        }
        p.galley(at - vec2(0., name.size().y / 2.), name, c.ink);
        if !running {
            icon(
                &p,
                picker.right_center() - vec2(12., 0.),
                Icon::Down,
                c.faint,
            );
        }
        if pick
            .on_hover_text(format!("{} · {}", model.provider.name(), model.id))
            .clicked()
        {
            self.popup(Dialog::Model, picker);
        }
        let m = &self.session().meter;
        let hint = if self.chats[self.active].retired {
            "Removed worktree · history only"
        } else if self.workspace_locked() {
            "Workspace update in progress"
        } else if self.bench.terminals.active(self.session().cwd()) {
            "Terminal active · project actions → Terminal"
        } else if self.writer() && !running {
            "Folder busy · use a worktree"
        } else if !valid && self.session().model.provider.protocol().is_some() {
            "Reconnect this API in Settings → Models"
        } else if !valid {
            "Select a supported provider in a new chat"
        } else if let Some(action) = &self.bench.confirm {
            action.review_hint()
        } else if running {
            "Esc stops"
        } else if self.session().model.provider.protocol().is_some() {
            "API billing · Confirm before sending"
        } else if self.session().model.ultracode {
            if self.session().model.is_fable() {
                "Ultracode · Fable billing review"
            } else {
                "Ultracode · Confirm before sending"
            }
        } else if self.session().model.is_fable() {
            "Fable · Max or Pro usage credits"
        } else {
            "Enter sends · Shift+Enter new line"
        };
        text(&p, r.left_bottom() + vec2(6., 15.), hint, 11.5, c.faint);
        let usage = if m.calls > 0 {
            format!("{} tokens   ·   {}s", m.tokens, m.elapsed_s)
        } else {
            String::new()
        };
        p.text(
            r.right_bottom() + vec2(-5., 16.),
            Align2::RIGHT_CENTER,
            usage,
            FontId::proportional(11.),
            c.faint,
        );
        let stats = Rect::from_min_size(r.right_bottom() + vec2(-153., 4.), vec2(153., 24.));
        if m.calls > 0 && {
            let info = row(ui, "usage", stats, true);
            named_button(ui, &info, "View usage");
            info.on_hover_text(format!(
                "{} calls · {} last input tokens · View usage",
                m.calls, m.context
            ))
            .clicked()
        } {
            self.page = Page::Usage;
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
            if !self.session().model.authorized(None) {
                self.open(Dialog::ConfirmTurn);
                self.start_turn_check(ui.ctx());
            } else {
                self.send_draft(ui.ctx(), None);
            }
        }
    }
    fn send_draft(&mut self, ctx: &Context, consent: Option<crate::provider::Consent>) {
        if self.running(self.active)
            || self.workspace_locked()
            || self.bench.confirm.is_some()
            || !self.prefs.enabled(&self.session().model)
            || !self.session().model.authorized(consent)
        {
            return;
        }
        let chat = &mut self.chats[self.active];
        if chat.draft.trim().is_empty() {
            return;
        }
        self.prefs.remember(&chat.session.model);
        let job = chat
            .session
            .submit(std::mem::take(&mut chat.draft), consent);
        self.launch(ctx, self.active, job);
        self.focus = true;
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
        let blocked = self.workspace_locked() || self.writer();
        let mut run = false;
        let mut deny = false;
        controls.push_id(("buttons", review_id), |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let allow = ui.add_enabled(
                    !blocked && readable && self.dialog.is_none() && self.bench.confirm.is_none(),
                    Button::new(RichText::new("Run once").font(bold(14.)).color(COAL))
                        .fill(if self.prefs.light { CORAL } else { c.accent })
                        .corner_radius(9.)
                        .min_size(vec2(104., 34.)),
                );
                focus_ring(ui, &allow);
                run = allow.clicked();
                let reject = ui.add_sized(
                    [78., 34.],
                    Button::new(RichText::new("Deny").font(bold(14.)).color(c.ink))
                        .fill(c.side)
                        .corner_radius(9.),
                );
                if self.dialog.is_none()
                    && self.bench.confirm.is_none()
                    && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F6))
                {
                    reject.request_focus();
                }
                focus_ring(ui, &reject);
                deny = reject.clicked();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let note = if blocked {
                        "Folder busy · wait for writer."
                    } else if self.chats[self.active].checkpoint {
                        "Checkpoint on · output shared."
                    } else if readable {
                        "Output is sent to the provider."
                    } else {
                        "Unsupported characters. Deny to continue."
                    };
                    ui.add(Label::new(RichText::new(note).size(12.).color(c.muted)).wrap());
                });
            })
        });
        if deny {
            self.stop();
        } else if run
            && !blocked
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
    fn press_enter(app: &mut Molt, ctx: &Context) -> FullOutput {
        let event = key(Key::Enter, Modifiers::NONE);
        let mut release = event.clone();
        if let Event::Key { pressed, .. } = &mut release {
            *pressed = false;
        }
        frame(app, ctx, vec![event, release])
    }
    fn fixture() -> (Context, Molt) {
        let ctx = Context::default();
        let mut app = Molt::new(&ctx, std::env::temp_dir(), true);
        app.splash = None;
        frame(&mut app, &ctx, vec![]);
        (ctx, app)
    }
    #[test]
    fn shell_cracks_and_splits_before_pip_emerges() {
        let (ctx, app) = fixture();
        let texture = app.mascot.id();
        for (t, expected) in [
            (0., &[16][..]),
            (0.17, &[17]),
            (0.24, &[18, 19]),
            (0.42, &[18, 19, 4]),
            (0.70, &[4]),
            (1.80, &[0]),
        ] {
            let output = ctx.run(RawInput::default(), |ctx| {
                CentralPanel::default().show(ctx, |ui| intro(ui, texture, t, false));
            });
            let frames: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|paint| {
                    let Shape::Mesh(mesh) = &paint.shape else {
                        return None;
                    };
                    (mesh.texture_id == texture).then(|| {
                        let uv = mesh.vertices[0].uv;
                        (uv.y * 5.).round() as usize * 4 + (uv.x * 4.).round() as usize
                    })
                })
                .collect();
            assert_eq!(frames, expected, "at {t} seconds");
        }
    }
    #[test]
    fn pip_wave_and_blink_use_the_loaded_sheet_and_settle_at_rest() {
        let (ctx, app) = fixture();
        let sprite = app.mascot.id();
        assert_eq!(app.mascot.size(), [4 * 192, 5 * 144]);
        for (progress, column, row) in [
            (0., 0., 0.),
            (0.05, 0., 3.),
            (0.10, 1., 3.),
            (0.14, 2., 3.),
            (0.25, 1., 0.),
            (0.375, 2., 0.),
            (0.54, 3., 0.),
            (0.94, 0., 3.),
            (1., 0., 0.),
        ] {
            let output = ctx.run(RawInput::default(), |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    welcome(ui, sprite, pos2(250., 160.), progress, colors(false));
                });
            });
            let frame = output
                .shapes
                .iter()
                .find_map(|paint| match &paint.shape {
                    Shape::Mesh(mesh) if mesh.texture_id == sprite => Some(mesh),
                    _ => None,
                })
                .expect("missing welcome mascot");
            assert_eq!(frame.calc_bounds().size(), vec2(96., 72.));
            let uv = Rect::from_points(&frame.vertices.iter().map(|v| v.uv).collect::<Vec<_>>());
            assert_eq!(
                uv,
                Rect::from_min_size(pos2(column * 0.25, row * 0.2), vec2(0.25, 0.2))
            );
            assert!(
                !output
                    .textures_delta
                    .set
                    .iter()
                    .any(|(id, _)| *id == sprite)
            );
        }
    }
    #[test]
    fn sidebar_setup_and_about_reuse_the_matching_theme_artwork() {
        let (ctx, mut app) = fixture();
        let light_id = app.brand.light.id();
        let dark_id = app.brand.dark.id();
        assert_ne!(light_id, dark_id);
        for (light, brand) in [(false, dark_id), (true, light_id), (false, dark_id)] {
            app.prefs.light = light;
            crate::art::style(&ctx, light);
            for (dialog, size) in [
                (None, 28.),
                (Some(Dialog::Setup), 36.),
                (Some(Dialog::Settings), 56.),
            ] {
                app.dialog = dialog;
                app.page = Page::About;
                frame(&mut app, &ctx, vec![]);
                let output = frame(&mut app, &ctx, vec![]);
                assert!(
                    output.shapes.iter().any(|s| {
                        let bounds = s.shape.visual_bounding_rect();
                        s.shape.texture_id() == brand
                            && bounds.size() == Vec2::splat(size)
                            && s.clip_rect.contains_rect(bounds)
                    }),
                    "missing or clipped {size} pt brand image (light={light})"
                );
                assert!(!output.textures_delta.set.iter().any(|(id, _)| *id == brand));
            }
        }
    }
    #[test]
    fn reading_scrollback_does_not_follow_new_text_until_jump() {
        let (ctx, mut app) = fixture();
        for i in 0..80 {
            app.chats[0].session.history.push(
                serde_json::from_value(
                    json!({"role":"assistant","text":format!("Old message {i}")}),
                )
                .unwrap(),
            );
        }
        for _ in 0..6 {
            frame(&mut app, &ctx, vec![]);
        }
        frame(
            &mut app,
            &ctx,
            vec![
                Event::PointerMoved(pos2(490., 190.)),
                Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta: vec2(0., 320.),
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        for _ in 0..16 {
            frame(&mut app, &ctx, vec![]);
        }
        app.chats[0].session.history.push(
            serde_json::from_value(json!({"role":"assistant","text":"The latest message"}))
                .unwrap(),
        );
        let out = frame(&mut app, &ctx, vec![]);
        center(&out, "↓  Jump to latest");
        click(&mut app, &ctx, "↓  Jump to latest");
        for _ in 0..40 {
            frame(&mut app, &ctx, vec![]);
        }
        let out = frame(&mut app, &ctx, vec![]);
        center(&out, "The latest message");
        assert_eq!(
            out.viewport_output[&ViewportId::ROOT].repaint_delay,
            std::time::Duration::MAX
        );
    }
    #[test]
    fn idle_window_has_no_repaint_timer() {
        let (ctx, mut app) = fixture();
        // Native integrations may report the OS appearance after Molt::new,
        // then change it while the composer still has focus.
        for light in [false, true, false] {
            app.prefs.light = light;
            crate::art::style(&ctx, light);
            for system_theme in [Some(Theme::Light), Some(Theme::Dark), None] {
                let mut draw = || {
                    let input = RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(810., 580.))),
                        system_theme,
                        ..Default::default()
                    };
                    ctx.run(input, |ctx| app.show(ctx))
                };
                for _ in 0..20 {
                    draw();
                }
                let output = draw();
                assert!(ctx.memory(|m| m.has_focus(Id::new(("draft", app.active)))));
                assert_eq!(ctx.style().visuals.dark_mode, !light);
                assert!(!ctx.style().visuals.text_cursor.blink);
                assert_eq!(
                    output.viewport_output[&ViewportId::ROOT].repaint_delay,
                    std::time::Duration::MAX
                );
            }
        }
    }
    #[test]
    fn intro_skips_and_drafts_stay_with_their_chat() {
        let (ctx, mut app) = fixture();
        app.splash = Some(std::time::Instant::now());
        frame(&mut app, &ctx, vec![]);
        frame(&mut app, &ctx, vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(app.splash.is_none());
        assert!(app.wave.is_none());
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
        session.submit("fixture".into(), None);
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
    fn text_and_focus_colors_contrast_in_both_themes() {
        // WCAG relative luminance, opaque text on solid panel backgrounds.
        fn luminance(color: Color32) -> f32 {
            let [r, g, b, _] = Rgba::from(color).to_array();
            0.2126 * r + 0.7152 * g + 0.0722 * b
        }
        for palette in [
            colors(true),
            colors(false),
            composer_colors(true),
            composer_colors(false),
        ] {
            for fg in [palette.ink, palette.muted, palette.faint, palette.accent] {
                for bg in [palette.bg, palette.side, palette.raised, palette.hover] {
                    let (a, b) = (luminance(fg), luminance(bg));
                    let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                    assert!(ratio >= 4.5, "{fg:?} on {bg:?}: {ratio}");
                }
            }
        }
    }
    #[test]
    fn accessible_composer_and_keyboard_review_default_to_no_execution() {
        let (ctx, mut app) = fixture();
        ctx.enable_accesskit();
        let tree = frame(&mut app, &ctx, vec![])
            .platform_output
            .accesskit_update
            .unwrap();
        for name in [
            "Settings",
            "Plan limits",
            "Attach project text",
            "Send",
            "Message",
        ] {
            assert!(
                tree.nodes.iter().any(|(_, n)| n.label() == Some(name)),
                "missing {name}"
            );
        }
        assert!(
            tree.nodes
                .iter()
                .any(|(_, n)| n.label() == Some("Send") && n.is_disabled())
        );
        let session = &mut app.chats[0].session;
        session.submit("offline".into(), None);
        let text = json!({"molt":"shell","command":"echo literal **review**","timeout_s":4});
        let result = json!({"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","result":text.to_string()});
        session.receive(Completion::parse(&result.to_string()).map(Reply::Model));
        frame(&mut app, &ctx, vec![]);
        frame(&mut app, &ctx, vec![key(Key::F6, Modifiers::NONE)]);
        let tree = frame(&mut app, &ctx, vec![])
            .platform_output
            .accesskit_update
            .unwrap();
        assert!(
            tree.nodes
                .iter()
                .any(|(id, n)| *id == tree.focus && n.label() == Some("Deny"))
        );
        assert!(
            tree.nodes
                .iter()
                .any(|(_, n)| n.value() == Some("echo literal **review**"))
        );
        assert!(app.session().review().is_some());
        press_enter(&mut app, &ctx);
        assert!(app.session().review().is_none() && app.workers.is_empty());
        frame(&mut app, &ctx, vec![key(Key::Tab, Modifiers::NONE)]);
        frame(&mut app, &ctx, vec![key(Key::F6, Modifiers::NONE)]);
        assert!(ctx.memory(|m| m.has_focus(Id::new(("draft", 0usize)))));
    }
    #[test]
    fn review_needs_a_separate_decision() {
        for allow in [false, true] {
            let (ctx, mut app) = fixture();
            let session = &mut app.chats[0].session;
            session.submit("fixture".into(), None);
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
    fn center(output: &FullOutput, label: &str) -> Pos2 {
        output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == label => {
                    let p = t.pos + t.galley.size() * 0.5;
                    s.clip_rect.contains(p).then_some(p)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Not visible at minimum size: {label}"))
    }
    fn click(app: &mut Molt, ctx: &Context, label: &str) {
        for _ in 0..4 {
            frame(app, ctx, vec![]);
        }
        let pos = center(&frame(app, ctx, vec![]), label);
        for pressed in [true, false] {
            frame(
                app,
                ctx,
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
    }
    #[test]
    fn anchored_picker_changes_provider_only_before_first_message() {
        let (ctx, mut app) = fixture();
        app.chats[0].session.policy = crate::Policy::Inspect;
        click(&mut app, &ctx, "Claude Sonnet 5.5");
        assert!(app.dialog == Some(Dialog::Model));
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        frame(&mut app, &ctx, vec![Event::Text("Ollama".into())]);
        assert_eq!(
            app.session().model.provider,
            crate::provider::Provider::Claude
        );
        click(&mut app, &ctx, "qwen3-coder:30b");
        assert_eq!(
            app.session().model.provider,
            crate::provider::Provider::Ollama
        );
        assert_eq!(app.session().policy, crate::Policy::Ask);
        assert!(app.dialog.is_none());
        app.chats[0].session.submit("test".into(), None);
        app.chats[0].session.end("Stopped".into());
        click(&mut app, &ctx, "qwen3-coder:30b");
        for _ in 0..5 {
            frame(&mut app, &ctx, vec![]);
        }
        let output = frame(&mut app, &ctx, vec![]);
        center(&output, "List models");
        frame(&mut app, &ctx, vec![Event::Text("Claude".into())]);
        let output = frame(&mut app, &ctx, vec![]);
        center(&output, "No matching models");
        frame(&mut app, &ctx, vec![key(Key::Enter, Modifiers::NONE)]);
        assert!(app.dialog == Some(Dialog::Model));
        assert_eq!(
            app.session().model.provider,
            crate::provider::Provider::Ollama
        );
        frame(&mut app, &ctx, vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(app.dialog.is_none());
        assert!(app.workers.is_empty());
    }
    #[test]
    fn pro_credit_consent_is_cancelable_and_required_for_every_draft() {
        use crate::provider::Tier;
        let (ctx, mut app) = fixture();
        app.chats[0].session.model = crate::Model::default().with_id("claude-fable-5-2");
        app.chats[0].draft = "keep until confirmed".into();
        for outcome in [
            Ok(Tier::Pro),
            Ok(Tier::Max),
            Err("No subscription".into()),
            Ok(Tier::Pro),
        ] {
            frame(&mut app, &ctx, vec![]);
            press_enter(&mut app, &ctx);
            assert!(app.dialog == Some(Dialog::ConfirmTurn));
            app.simulate_tier(outcome.clone());
            for _ in 0..4 {
                frame(&mut app, &ctx, vec![]);
            }
            let output = press_enter(&mut app, &ctx);
            center(
                &output,
                match outcome {
                    Ok(Tier::Pro) => "Use credits for this turn",
                    Ok(Tier::Max) => "Send with Max",
                    Err(_) => "No subscription",
                },
            );
            assert!(app.session().history.is_empty() && app.workers.is_empty());
            click(&mut app, &ctx, "Cancel");
            assert!(app.dialog.is_none());
            assert_eq!(app.chats[0].draft, "keep until confirmed");
        }
        frame(&mut app, &ctx, vec![]);
        press_enter(&mut app, &ctx);
        app.simulate_tier(Ok(Tier::Pro));
        click(&mut app, &ctx, "Use credits for this turn");
        assert!(app.dialog.is_none());
        assert_eq!(app.session().history[0].text, "keep until confirmed");
        assert!(app.chats[0].draft.is_empty());
    }
    #[test]
    fn workflow_confirmation_preserves_drafts_and_combines_credit_review() {
        for fable in [true, false] {
            let (ctx, mut app) = fixture();
            let mut m = crate::Model::default();
            if fable {
                m = m.with_id("claude-fable-5-2");
            }
            m.ultracode = true;
            m.effort = "max".into();
            app.chats[0].session.model = m;
            app.chats[0].draft = "check this".into();
            for cancel in [true, false] {
                frame(&mut app, &ctx, vec![]);
                press_enter(&mut app, &ctx);
                assert!(app.dialog == Some(Dialog::ConfirmTurn));
                if fable {
                    app.simulate_tier(Ok(crate::provider::Tier::Pro));
                }
                for _ in 0..4 {
                    frame(&mut app, &ctx, vec![]);
                }
                let view = press_enter(&mut app, &ctx);
                center(&view, "Ultracode · Max effort");
                let action = if fable {
                    "Allow workflows and use credits"
                } else {
                    "Allow for this turn"
                };
                center(&view, action);
                assert!(app.session().history.is_empty());
                if cancel {
                    click(&mut app, &ctx, "Cancel");
                    assert_eq!(app.chats[0].draft, "check this");
                    assert!(app.workers.is_empty());
                } else {
                    click(&mut app, &ctx, action);
                    assert_eq!(app.session().history[0].text, "check this");
                }
            }
        }
    }
    #[test]
    fn more_models_and_ultracode_do_not_send_or_leak_to_openai() {
        use crate::provider::Provider;
        let (ctx, mut app) = fixture();
        app.chats[0].draft = "unsent".into();
        click(&mut app, &ctx, "Claude Sonnet 5.5");
        click(&mut app, &ctx, "More models");
        click(&mut app, &ctx, "Claude Fable 5.1");
        assert_eq!(app.session().model.id, "claude-fable-5-1");
        click(&mut app, &ctx, "Claude Fable 5.1");
        click(&mut app, &ctx, "Ultracode");
        assert!(app.session().model.ultracode);
        assert_eq!(app.session().model.effort, "high");
        assert!(app.dialog == Some(Dialog::Model));
        let frame_out = frame(&mut app, &ctx, vec![]);
        center(&frame_out, "All levels available");
        click(&mut app, &ctx, "Max");
        assert!(app.session().model.ultracode);
        assert_eq!(app.session().model.effort, "max");
        assert!(!app.session().model.with_id("claude-opus-4-6").ultracode);
        assert_eq!(app.session().model.with_id("claude-opus-4-6").effort, "max");
        click(&mut app, &ctx, "Claude Fable 5.1");
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        frame(&mut app, &ctx, vec![Event::Text("Codex".into())]);
        click(&mut app, &ctx, "GPT-6.3 Astra");
        assert_eq!(app.session().model.provider, Provider::OpenAI);
        assert_eq!(app.session().model.effort, "high");
        assert!(!app.session().model.supports_ultracode());
        assert!(!app.session().model.ultracode);
        assert_eq!(app.chats[0].draft, "unsent");
        assert!(app.workers.is_empty());
    }
    #[test]
    fn plan_checks_do_not_send_or_persist_and_close_with_usage() {
        let (ctx, mut app) = fixture();
        app.chats[0].draft = "unsent".into();
        click(&mut app, &ctx, "Plan limits");
        click(&mut app, &ctx, "Check account");
        click(&mut app, &ctx, "Refresh limits");
        app.overlay.plans.simulate();
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        let view = frame(&mut app, &ctx, vec![]);
        center(&view, "Credits · 98.76");
        assert!(
            !serde_json::to_string(&app.snapshot())
                .unwrap()
                .contains("98.76")
        );
        click(&mut app, &ctx, "View usage");
        assert_eq!(app.page, Page::Usage);
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        frame(&mut app, &ctx, vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(app.dialog.is_none());
        click(&mut app, &ctx, "Plan limits");
        assert!(app.dialog == Some(Dialog::Plan));
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        let view = frame(&mut app, &ctx, vec![]);
        center(&view, "Check sign-in and plan tier");
        assert!(app.session().history.is_empty() && app.workers.is_empty());
        assert_eq!(app.chats[0].draft, "unsent");
    }
    #[test]
    fn welcome_is_optional_and_does_not_steal_the_draft() {
        let (ctx, mut app) = fixture();
        app.setup.fixture();
        let output = frame(&mut app, &ctx, vec![]);
        let welcome = center(&output, "Welcome to Molt");
        let action = center(&output, "Explore files");
        assert!(
            output
                .shapes
                .iter()
                .any(|s| matches!(&s.shape,Shape::Rect(card)
            if card.rect.width() > 400. && card.rect.height() < 120.
            && card.rect.contains(welcome) && card.rect.contains(action)
            && s.clip_rect.contains_rect(card.rect)))
        );
        for label in ["Set up models", "Explore files", "Not now"] {
            center(&output, label);
        }
        frame(&mut app, &ctx, vec![Event::Text("my private draft".into())]);
        click(&mut app, &ctx, "Settings");
        click(&mut app, &ctx, "Models");
        click(&mut app, &ctx, "Setup guide");
        click(&mut app, &ctx, "Use GPT-6.2 Sol");
        assert_eq!(app.prefs.model.provider, crate::provider::Provider::OpenAI);
        assert_eq!(
            app.session().model.provider,
            crate::provider::Provider::Claude
        );
        assert_eq!(app.chats[0].draft, "my private draft");
        assert!(app.workers.is_empty());
    }
    #[test]
    fn welcome_scan_is_advisory_and_only_an_explicit_choice_updates_a_blank_chat() {
        let (ctx, mut app) = fixture();
        app.setup.fixture();
        app.chats[0].session.policy = crate::Policy::Inspect;
        let old = app.prefs.clone();
        click(&mut app, &ctx, "Set up models");
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        let out = frame(&mut app, &ctx, vec![]);
        for name in [
            "CLI not found",
            "CLI found",
            "List models",
            "Direct API",
            "Close",
            "Rescan",
        ] {
            center(&out, name);
        }
        assert!(app.prefs == old && app.workers.is_empty());
        assert!(matches!(app.picker.poll_local(), (false, None)));
        click(&mut app, &ctx, "Use GPT-6.2 Sol");
        assert_eq!(
            app.session().model.provider,
            crate::provider::Provider::OpenAI
        );
        assert_eq!(app.prefs.model, app.session().model);
        assert_eq!(app.session().policy, crate::Policy::Ask);
        assert!(!app.setup.first_run && app.dialog.is_none() && app.workers.is_empty());
    }
    #[test]
    fn welcome_local_server_choice_needs_no_ollama_cli_or_model_download() {
        let (ctx, mut app) = fixture();
        app.setup.fixture();
        click(&mut app, &ctx, "Set up models");
        click(&mut app, &ctx, "List models");
        app.picker.simulate_local_tags(vec!["local:fixture".into()]);
        click(&mut app, &ctx, "Use local:fixture");
        assert_eq!(
            app.session().model.provider,
            crate::provider::Provider::Ollama
        );
        assert_eq!(app.session().model.id, "local:fixture");
        assert_eq!(app.session().model, app.prefs.model);
        assert!(app.session().history.is_empty() && app.workers.is_empty());
    }
    #[test]
    fn welcome_direct_api_never_submits_or_confirms_a_turn() {
        let (ctx, mut app) = fixture();
        app.setup.fixture();
        let old = app.prefs.clone();
        click(&mut app, &ctx, "Set up models");
        click(&mut app, &ctx, "Direct API");
        assert!(app.dialog == Some(Dialog::Settings) && app.page == Page::Models);
        assert!(app.overlay.direct.is_some());
        for _ in 0..3 {
            frame(&mut app, &ctx, vec![]);
        }
        frame(&mut app, &ctx, vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(app.dialog.is_none());
        assert!(app.prefs == old && app.workers.is_empty());
        click(&mut app, &ctx, "Not now");
        assert!(!app.setup.first_run);
    }
    #[test]
    fn chatgpt_connection_and_default_are_separate_from_current_chat() {
        use crate::provider::{CodexStatus, Provider};
        let (ctx, mut app) = fixture();
        let original = app.prefs.model.clone();
        app.chats[0].draft = "keep draft".into();
        click(&mut app, &ctx, "Settings");
        click(&mut app, &ctx, "Models");
        for (state, action) in [
            (CodexStatus::Missing, "Install Codex"),
            (CodexStatus::OtherLogin, "Refresh"),
            (CodexStatus::SignedOut, "Sign in"),
        ] {
            app.overlay.codex.simulate(state);
            for _ in 0..4 {
                frame(&mut app, &ctx, vec![]);
            }
            let view = frame(&mut app, &ctx, vec![]);
            center(&view, action);
        }
        click(&mut app, &ctx, "Sign in");
        app.overlay.codex.simulate(CodexStatus::Connected);
        click(&mut app, &ctx, "Choose model");
        click(&mut app, &ctx, "GPT-6.3 Astra");
        assert_eq!(app.prefs.model, original);
        click(&mut app, &ctx, "Use for new conversations");
        assert_eq!(app.prefs.model.provider, Provider::OpenAI);
        assert_eq!(app.prefs.model.id, "gpt-6.3-astra");
        assert_eq!(app.session().model, original);
        assert_eq!(app.chats[0].draft, "keep draft");
        assert!(app.workers.is_empty());
    }
    #[test]
    fn direct_key_and_probe_are_not_chat_content_or_consent() {
        use crate::provider::{Protocol, Provider};
        let (ctx, mut app) = fixture();
        app.chats[0].draft = "never share".into();
        click(&mut app, &ctx, "Settings");
        click(&mut app, &ctx, "Models");
        click(&mut app, &ctx, "Direct API");
        click(&mut app, &ctx, "OpenAI");
        click(&mut app, &ctx, "New API key");
        let secret = "sk-proj-ui-test-only";
        ctx.enable_accesskit();
        let pasted = frame(&mut app, &ctx, vec![Event::Paste(secret.into())]);
        let out = frame(&mut app, &ctx, vec![]);
        for frame in [&pasted, &out] {
            let tree = frame.platform_output.accesskit_update.as_ref().unwrap();
            assert!(
                tree.nodes
                    .iter()
                    .any(|(_, node)| node.role() == accesskit::Role::PasswordInput)
            );
            assert!(!format!("{tree:?}").contains(secret));
        }
        assert!(
            !out.shapes
                .iter()
                .any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.text().contains(secret)))
        );
        assert!(!serde_json::to_string(&app.prefs).unwrap().contains(secret));
        assert!(!serde_json::to_string(&app.chats).unwrap().contains(secret));
        click(&mut app, &ctx, "Save");
        click(&mut app, &ctx, "Cancel");
        app.overlay.direct.as_mut().unwrap().id = "gpt-5.4".into();
        click(&mut app, &ctx, "Verify live…");
        click(&mut app, &ctx, "Cancel");
        click(&mut app, &ctx, "Add direct model");
        let expected = Protocol::OpenAI.direct("gpt-5.4").unwrap();
        assert!(app.prefs.enabled(&expected));
        assert_eq!(app.prefs.model.provider, Provider::Claude);
        click(&mut app, &ctx, "Back");
        frame(&mut app, &ctx, vec![key(Key::Escape, Modifiers::NONE)]);
        click(&mut app, &ctx, "Claude Sonnet 5.5");
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        frame(&mut app, &ctx, vec![Event::Text("gpt-5.".into())]);
        click(&mut app, &ctx, "gpt-5.4");
        assert_eq!(app.session().model, expected);
        click(&mut app, &ctx, "Direct · gpt-5.4");
        click(&mut app, &ctx, "High");
        assert_eq!(app.session().model.effort, "high");
        assert!(app.prefs.enabled(&app.session().model));
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        press_enter(&mut app, &ctx);
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        let view = press_enter(&mut app, &ctx);
        center(&view, "api.openai.com");
        center(&view, "Send via direct API");
        click(&mut app, &ctx, "Cancel");
        assert_eq!(app.chats[0].draft, "never share");
        assert!(app.session().history.is_empty() && app.workers.is_empty());
    }
    #[test]
    fn gateway_form_and_turn_confirmation_are_independent_of_subscription_and_draft() {
        use crate::provider::{Gateway, Protocol};
        let (ctx, mut app) = fixture();
        let original = app.prefs.model.clone();
        app.chats[0].draft = "leave this unsent".into();
        click(&mut app, &ctx, "Settings");
        click(&mut app, &ctx, "Models");
        click(&mut app, &ctx, "API gateways");
        click(&mut app, &ctx, "Gemini");
        let form = app.overlay.api.as_mut().unwrap();
        form.port = "18181".into();
        form.id = "test-gemini".into();
        click(&mut app, &ctx, "Add API model");
        let gateway = Gateway {
            protocol: Protocol::Gemini,
            port: 18181,
        };
        let model = gateway.model("test-gemini").unwrap();
        assert_eq!(app.prefs.gateways, vec![model.clone()]);
        assert_eq!(app.prefs.model, original);
        assert_eq!(app.session().model, original);
        click(&mut app, &ctx, "Back");
        frame(&mut app, &ctx, vec![key(Key::Escape, Modifiers::NONE)]);
        click(&mut app, &ctx, "Claude Sonnet 5.5");
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        frame(&mut app, &ctx, vec![Event::Text("test-gem".into())]);
        click(&mut app, &ctx, "test-gemini");
        assert_eq!(app.session().model, model);
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        press_enter(&mut app, &ctx);
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        let view = press_enter(&mut app, &ctx);
        center(&view, "Send via API this turn");
        center(&view, "http://127.0.0.1:18181");
        click(&mut app, &ctx, "Cancel");
        assert_eq!(app.chats[0].draft, "leave this unsent");
        assert!(app.session().history.is_empty());
        assert!(app.workers.is_empty());
        app.chats[0].session.submit(
            "saved message".into(),
            Some(crate::provider::Consent::Api(gateway)),
        );
        click(&mut app, &ctx, "Settings");
        click(&mut app, &ctx, "Models");
        click(&mut app, &ctx, "API gateways");
        click(&mut app, &ctx, "Remove");
        assert!(!app.prefs.enabled(&model));
        assert_eq!(app.session().model, model);
        assert_eq!(app.session().history[0].text, "saved message");
        app.send_draft(&ctx, Some(crate::provider::Consent::Api(gateway)));
        assert_eq!(app.chats[0].draft, "leave this unsent");
        assert!(app.workers.is_empty());
    }
    #[test]
    fn connection_cards_cannot_change_model_or_start_jobs() {
        let (ctx, mut app) = fixture();
        let original = app.prefs.model.clone();
        click(&mut app, &ctx, "Settings");
        click(&mut app, &ctx, "Models");
        click(&mut app, &ctx, "+   Add connection");
        for name in ["Codex / ChatGPT", "Gemini / Antigravity"] {
            click(&mut app, &ctx, name);
            assert_eq!(app.prefs.model, original);
            assert_eq!(app.session().model, original);
            assert!(app.workers.is_empty());
        }
        for page in [
            Page::General,
            Page::Appearance,
            Page::Shortcuts,
            Page::Context,
            Page::Mcp,
            Page::Skills,
            Page::Usage,
            Page::Workspaces,
            Page::Trash,
            Page::About,
        ] {
            app.page = page;
            frame(&mut app, &ctx, vec![]);
        }
        assert!(app.workers.is_empty());
    }
    #[test]
    fn go_anywhere_keyboard_action_and_drawer_do_not_send_draft() {
        let (ctx, mut app) = fixture();
        app.chats[0].draft = "do not send".into();
        frame(&mut app, &ctx, vec![key(Key::K, Modifiers::COMMAND)]);
        for _ in 0..5 {
            frame(&mut app, &ctx, vec![]);
        }
        frame(&mut app, &ctx, vec![Event::Text("activity".into())]);
        frame(&mut app, &ctx, vec![key(Key::Enter, Modifiers::NONE)]);
        assert!(app.dialog.is_none());
        assert_eq!(app.activity, Some(0));
        click(&mut app, &ctx, "Needs review");
        assert_eq!(app.activity, Some(2));
        assert!(app.workers.is_empty());
        assert_eq!(app.chats[0].draft, "do not send");
    }
    #[test]
    fn model_search_keyboard_commits_once_without_sending() {
        let (ctx, mut app) = fixture();
        app.chats[0].draft = "keep this".into();
        click(&mut app, &ctx, "Claude Sonnet 5.5");
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        frame(&mut app, &ctx, vec![Event::Text("Fable".into())]);
        frame(&mut app, &ctx, vec![key(Key::ArrowDown, Modifiers::NONE)]);
        assert_eq!(app.session().model.id, "claude-sonnet-5-5");
        frame(&mut app, &ctx, vec![key(Key::Enter, Modifiers::NONE)]);
        assert!(app.dialog.is_none());
        assert_eq!(app.session().model.id, "claude-fable-5-1");
        assert_eq!(app.prefs.recent[0], app.session().model);
        frame(&mut app, &ctx, vec![]);
        assert!(ctx.memory(|m| m.has_focus(Id::new(("draft", 0usize)))));
        assert_eq!(app.chats[0].draft, "keep this");
        assert!(app.workers.is_empty());
    }
    #[test]
    fn picker_stars_effort_and_click_selection_are_independent() {
        let (ctx, mut app) = fixture();
        app.chats[0].draft = "unsent".into();
        click(&mut app, &ctx, "Claude Sonnet 5.5");
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        let output = frame(&mut app, &ctx, vec![]);
        for label in [
            "Model ID",
            "Cancel",
            "Done",
            "Current",
            "Start a new chat to change providers.",
        ] {
            assert!(
                !output
                    .shapes
                    .iter()
                    .any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.text()==label))
            );
        }
        let first = center(&output, "Claude Opus 5.5");
        let second = center(&output, "Claude Fable 5.2");
        assert_eq!(second.y - first.y, 32.);
        frame(&mut app, &ctx, vec![Event::PointerMoved(second)]);
        frame(&mut app, &ctx, vec![key(Key::D, Modifiers::COMMAND)]);
        assert_eq!(app.prefs.favorites[0].id, "claude-fable-5-2");
        assert_eq!(app.session().model, crate::Model::default());
        assert!(app.dialog == Some(Dialog::Model));
        click(&mut app, &ctx, "Claude Fable 5.2");
        assert!(app.dialog.is_none());
        assert_eq!(app.session().model.id, "claude-fable-5-2");
        click(&mut app, &ctx, "Claude Fable 5.2");
        click(&mut app, &ctx, "Extra high");
        assert!(app.dialog.is_none());
        assert_eq!(app.session().model.effort, "xhigh");
        assert_eq!(app.prefs.recent.len(), 1);
        assert_eq!(app.prefs.model, crate::Model::default());
        assert_eq!(app.chats[0].draft, "unsent");
        assert!(app.workers.is_empty());
    }
    #[test]
    fn picker_search_matches_older_version_by_exact_id() {
        let (ctx, mut app) = fixture();
        click(&mut app, &ctx, "Claude Sonnet 5.5");
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        frame(&mut app, &ctx, vec![Event::Text("claude-opus-4-6".into())]);
        frame(&mut app, &ctx, vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(app.session().model.label(), "Claude Opus 4.6");
        assert!(!app.session().model.efforts().contains(&"xhigh"));
        assert!(app.workers.is_empty());
    }
    #[test]
    fn dismissing_picker_keeps_provider_policy_and_draft() {
        for resize in [false, true] {
            let (ctx, mut app) = fixture();
            app.chats[0].draft = "unsent".into();
            app.chats[0].session.policy = crate::Policy::Inspect;
            let original = app.session().model.clone();
            click(&mut app, &ctx, "Claude Sonnet 5.5");
            frame(&mut app, &ctx, vec![Event::Text("Ollama".into())]);
            if resize {
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1360., 900.))),
                    ..Default::default()
                };
                let _ = ctx.run(input, |ctx| app.show(ctx));
            } else {
                frame(&mut app, &ctx, vec![key(Key::Escape, Modifiers::NONE)]);
            }
            assert!(app.dialog.is_none());
            assert_eq!(app.session().model, original);
            assert_eq!(app.session().policy, crate::Policy::Inspect);
            assert_eq!(app.chats[0].draft, "unsent");
            assert!(!app.busy());
        }
    }
    #[test]
    fn background_menu_does_not_switch_chats() {
        let (ctx, mut app) = fixture();
        app.chats[0].title = "Background".into();
        app.new_chat(app.session().cwd().to_owned());
        app.chats[1].draft = "keep typing".into();
        for _ in 0..3 {
            frame(&mut app, &ctx, vec![]);
        }
        let pos = center(&frame(&mut app, &ctx, vec![]), "Background");
        for pressed in [true, false] {
            frame(
                &mut app,
                &ctx,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Secondary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(app.active, 1);
        assert!(app.dialog == Some(Dialog::Session));
        click(&mut app, &ctx, "Rename");
        app.search = "Other project notes".into();
        click(&mut app, &ctx, "Save");
        assert_eq!(app.chats[0].title, "Other project notes");
        assert_eq!(app.active, 1);
        assert_eq!(app.chats[1].draft, "keep typing");
        assert!(app.chats[1].title.is_empty());
    }
    fn bounds(output: &FullOutput, label: &str) -> Rect {
        output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == label => {
                    let r = Rect::from_min_size(t.pos, t.galley.size());
                    assert!(
                        s.clip_rect.expand(1.).contains_rect(r),
                        "{label}: {r:?} clipped by {:?}",
                        s.clip_rect
                    );
                    Some(r)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing: {label}"))
    }
    #[test]
    fn review_footer_and_git_tabs_fit_with_the_drawer() {
        let (ctx, mut app) = fixture();
        let session = &mut app.chats[0].session;
        session.submit("review".into(), None);
        let text = json!({"molt":"shell","command":"echo fixture","timeout_s":4});
        let result = json!({"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","result":text.to_string()});
        session.receive(Completion::parse(&result.to_string()).map(Reply::Model));
        app.bench.open = true;
        let output = frame(&mut app, &ctx, vec![]);
        let note = bounds(&output, "Output is sent to the provider.");
        let deny = bounds(&output, "Deny");
        let run = bounds(&output, "Run once");
        assert!(note.right() + 22. < deny.left() && deny.right() + 22. < run.left());
        for tab in ["Changes", "Files", "Git", "Preview"] {
            bounds(&output, tab);
        }
        app.bench.confirm = Some(crate::workbench::Action::Git(vec![
            "add".into(),
            "example".into(),
        ]));
        frame(&mut app, &ctx, vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(app.bench.confirm.is_none());
        assert!(app.session().review().is_some());
        assert!(app.workers.is_empty());
    }
    #[test]
    fn completed_reply_file_preview_is_local_until_attached() {
        let (ctx, mut app) = fixture();
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        std::fs::write(root.join("sample.rs"), "// local-only fixture").unwrap();
        app.new_chat(root);
        let idx = app.active;
        app.chats[idx].session.history.push(
            serde_json::from_value(json!({"role":"assistant","text":"See `sample.rs`."})).unwrap(),
        );
        click(&mut app, &ctx, "sample.rs");
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let output = frame(&mut app, &ctx, vec![]);
            if output.shapes.iter().any(
                |s| matches!(&s.shape,Shape::Text(t) if t.galley.text()=="// local-only fixture"),
            ) {
                break;
            }
            assert!(std::time::Instant::now() < until);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            !serde_json::to_string(&app.snapshot())
                .unwrap()
                .contains("local-only fixture")
        );
        click(&mut app, &ctx, "Add text to draft");
        assert!(app.chats[idx].draft.contains("local-only fixture"));
        assert!(app.workers.is_empty());
    }
    #[test]
    fn compact_diff_keeps_the_selected_patch_literal_and_cancelable() {
        let (ctx, mut app) = fixture();
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .current_dir(&root)
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success());
            out.stdout
        };
        git(&["init", "-q"]);
        git(&["config", "core.autocrlf", "false"]);
        std::fs::write(root.join("example.txt"), "before\n").unwrap();
        git(&["add", "--", "example.txt"]);
        let addition = format!("**literal** {}", "wide text ".repeat(12));
        std::fs::write(root.join("example.txt"), format!("{addition}\n")).unwrap();
        app.new_chat(root.clone());
        app.work(&ctx, View::Diff(false));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let out = frame(&mut app, &ctx, vec![]);
            if out
                .shapes
                .iter()
                .any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.text()=="Stage hunk…"))
            {
                bounds(&out, "Stage hunk…");
                bounds(&out, "example.txt");
                bounds(&out, "+1");
                bounds(&out, "−1");
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        click(&mut app, &ctx, "Stage hunk…");
        let Some(crate::workbench::Action::Hunk(h)) = &app.bench.confirm else {
            panic!("no review")
        };
        assert!(h.patch.ends_with(&format!("-before\n+{addition}\n")));
        click(&mut app, &ctx, "Cancel");
        assert!(app.write.is_none() && app.bench.confirm.is_none());
        assert_eq!(git(&["show", ":example.txt"]), b"before\n");
    }
    #[test]
    fn narrow_drawer_preserves_the_model_version_and_preview_does_not_open_a_server() {
        let (ctx, mut app) = fixture();
        app.work(&ctx, View::Web);
        for light in [false, true] {
            app.prefs.light = light;
            crate::art::style(&ctx, light);
            let output = frame(&mut app, &ctx, vec![]);
            bounds(&output, "Claude Sonnet 5.5");
            let a = bounds(&output, "Open terminal");
            let b = bounds(&output, "Open in browser");
            assert!(a.right() < b.left());
            assert!(
                !output
                    .platform_output
                    .commands
                    .iter()
                    .any(|cmd| matches!(cmd, OutputCommand::OpenUrl(_)))
            );
        }
        click(&mut app, &ctx, "Open terminal");
        assert!(app.bench.terminal_open() && !app.writer());
        let output = frame(&mut app, &ctx, vec![]);
        assert!(
            bounds(&output, "Enter a local command").bottom()
                < bounds(&output, "Review command…").top()
        );
        assert!(app.bench.confirm.is_none());
    }
    #[test]
    fn long_terminal_review_keeps_actions_visible_and_unreadable_scripts_are_blocked() {
        let (ctx, mut app) = fixture();
        let root = app.session().cwd().to_owned();
        app.work(&ctx, View::Terminal);
        app.bench.confirm = Some(crate::workbench::Action::Terminal(
            root.clone(),
            "echo example\n".repeat(200),
        ));
        let out = frame(&mut app, &ctx, vec![]);
        let cancel = bounds(&out, "Cancel");
        let run = bounds(&out, "Run once");
        assert!(cancel.right() < run.left() && run.bottom() < 580.);
        click(&mut app, &ctx, "Cancel");
        assert!(app.bench.confirm.is_none() && !app.writer());
        app.bench.confirm = Some(crate::workbench::Action::Terminal(
            root,
            "echo \u{10ffff}".into(),
        ));
        let out = frame(&mut app, &ctx, vec![]);
        bounds(
            &out,
            "Cannot display the full command or path. Run disabled.",
        );
        click(&mut app, &ctx, "Run once");
        assert!(app.bench.confirm.is_some() && !app.writer());
    }
    #[test]
    fn compact_command_opens_literal_output_and_table_columns_align() {
        let (ctx, mut app) = fixture();
        app.chats[0].title = "Inspect test results".into();
        for (role, text) in [
            ("command", "echo fixture"),
            ("output", "**not markdown**"),
            (
                "assistant",
                "| Commit | Description |\n| --- | --- |\n| `abc1234` | A test |\n| `b` | Another test |",
            ),
        ] {
            app.chats[0]
                .session
                .history
                .push(serde_json::from_value(json!({"role":role,"text":text})).unwrap());
        }
        app.shell_times
            .insert((0, 1), std::time::Duration::from_millis(2300));
        app.work(&ctx, View::Web);
        let out = frame(&mut app, &ctx, vec![]);
        let column = bounds(&out, "Description");
        for cell in ["A test", "Another test"] {
            assert!((column.left() - bounds(&out, cell).left()).abs() < 1.);
        }
        assert!(bounds(&out, "echo fixture").right() < bounds(&out, "2.3s").left());
        click(&mut app, &ctx, "echo fixture");
        let out = frame(&mut app, &ctx, vec![]);
        bounds(&out, "**not markdown**");
        assert!(app.workers.is_empty());
    }
    #[test]
    fn terminal_shortcut_moves_typing_out_of_the_chat_draft() {
        let (ctx, mut app) = fixture();
        frame(&mut app, &ctx, vec![Event::Text("chat draft".into())]);
        assert_eq!(app.chats[app.active].draft, "chat draft");
        frame(&mut app, &ctx, vec![key(Key::Num3, Modifiers::COMMAND)]);
        let out = frame(&mut app, &ctx, vec![Event::Text("echo local".into())]);
        bounds(&out, "echo local");
        press_enter(&mut app, &ctx);
        assert!(app.bench.terminal_open() && app.bench.confirm.is_none());
        assert!(!app.writer() && app.workers.is_empty());
        assert_eq!(app.chats[app.active].draft, "chat draft");
    }
    #[test]
    fn local_terminal_review_is_one_shot_and_never_enters_chat() {
        use std::{
            thread,
            time::{Duration, Instant},
        };
        let (ctx, mut app) = fixture();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        app.new_chat(root.clone());
        let project = app.active;
        app.work(&ctx, View::Terminal);
        let output = frame(&mut app, &ctx, vec![]);
        for name in [
            "Changes",
            "Files",
            "Git",
            "Preview",
            "Terminal",
            "Enter a local command",
            "Review command…",
        ] {
            bounds(&output, name);
        }
        assert!(!app.writer());
        click(&mut app, &ctx, "Enter a local command");
        #[cfg(unix)]
        let script = "echo private-marker >> result; read -r input; echo got:$input";
        #[cfg(windows)]
        let script = "Add-Content result private-marker; $x=Read-Host; Write-Output got:$x";
        frame(&mut app, &ctx, vec![Event::Text(script.into())]);
        click(&mut app, &ctx, "Review command…");
        let output = frame(&mut app, &ctx, vec![]);
        bounds(&output, "Run local command?");
        assert!(output.shapes.iter().any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.text().starts_with(&root.display().to_string()) && t.galley.text().ends_with(script))));
        press_enter(&mut app, &ctx);
        click(&mut app, &ctx, "Cancel");
        assert!(!root.join("result").exists() && !app.writer());
        click(&mut app, &ctx, "Review command…");
        click(&mut app, &ctx, "Run once");
        let deadline = Instant::now() + Duration::from_secs(25);
        while !root.join("result").exists() {
            frame(&mut app, &ctx, vec![]);
            assert!(app.writer() && Instant::now() < deadline);
            thread::sleep(Duration::from_millis(20));
        }
        assert!(app.occupied(&root));
        app.new_chat(root.with_file_name("sibling"));
        assert!(!app.writer() && app.occupied(&root));
        app.activity();
        click(&mut app, &ctx, &format!("Terminal · {}", folder(&root)));
        assert_eq!(app.active, project);
        assert!(app.bench.terminal_open());
        let output = frame(&mut app, &ctx, vec![]);
        for label in [
            "Interrupt",
            "Stop",
            "Input for running process",
            "Send line",
        ] {
            bounds(&output, label);
        }
        click(&mut app, &ctx, "Input for running process");
        frame(&mut app, &ctx, vec![Event::Text("private-reply".into())]);
        click(&mut app, &ctx, "Send line");
        while app.writer() {
            assert!(Instant::now() < deadline);
            frame(&mut app, &ctx, vec![]);
            thread::sleep(Duration::from_millis(20));
        }
        let output = frame(&mut app, &ctx, vec![]);
        bounds(&output, "Exit 0");
        click(&mut app, &ctx, "Review command…");
        frame(&mut app, &ctx, vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(app.bench.confirm.is_none() && !app.writer());
        assert_eq!(
            std::fs::read_to_string(root.join("result"))
                .unwrap()
                .lines()
                .count(),
            1
        );
        assert!(app.workers.is_empty() && app.session().history.is_empty());
        let snapshot = serde_json::to_string(&app.snapshot()).unwrap();
        assert!(!snapshot.contains("private-marker") && !snapshot.contains("private-reply"));
        for _ in 0..24 {
            frame(&mut app, &ctx, vec![]);
        }
        let output = frame(&mut app, &ctx, vec![]);
        assert_eq!(
            output.viewport_output[&ViewportId::ROOT].repaint_delay,
            Duration::MAX
        );
    }
    #[test]
    fn workspace_errors_wrap_and_stay_with_the_failed_folder() {
        let (ctx, mut app) = fixture();
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        app.new_chat(root.clone());
        let project = app.active;
        app.select(0);
        let message = "Not clean. Commit or copy your work, move untracked and ignored files out, resolve conflicts and clear hidden index flags before cleanup. Nothing removed.";
        app.complete_write(&ctx, root.clone(), Err(message.into()));
        assert!(app.warning.is_none());
        assert!(!app.bench.has_write_error(app.session().cwd()));
        app.select(project);
        click(&mut app, &ctx, "Workspace action failed · View details");
        click(&mut app, &ctx, "Git");
        click(&mut app, &ctx, "Worktrees");
        for light in [false, true] {
            app.prefs.light = light;
            crate::art::style(&ctx, light);
            for _ in 0..4 {
                frame(&mut app, &ctx, vec![]);
            }
            let out = frame(&mut app, &ctx, vec![]);
            let error = bounds(&out, message);
            assert!(error.height() > 30. && error.bottom() < bounds(&out, "Worktrees").top());
            assert!(
                bounds(&out, "Workspace action failed").right() < bounds(&out, "Dismiss").left()
            );
        }
        click(&mut app, &ctx, "Dismiss");
        assert!(!app.bench.has_write_error(&root));
    }
    #[test]
    fn recovery_confirmations_describe_the_operation_not_git() {
        use crate::workbench::Action;
        let (ctx, mut app) = fixture();
        app.bench.open = true;
        let restore = Action::Restore(
            serde_json::from_value(json!({
                "path":"notes.txt", "before":{"text":"before", "mode":420}, "after":null
            }))
            .unwrap(),
        );
        for (action, title, hint) in [
            (restore, "Restore file?", "Review the file restore first"),
            (
                Action::Forget { interrupted: true },
                "Discard interrupted copy?",
                "Review the interrupted copy first",
            ),
            (
                Action::Forget { interrupted: false },
                "Delete saved checkpoints?",
                "Review checkpoint deletion first",
            ),
        ] {
            app.bench.confirm = Some(action);
            let out = frame(&mut app, &ctx, vec![]);
            for label in [title, hint, "Apply once", "Cancel"] {
                bounds(&out, label);
            }
            assert!(!out.shapes.iter().any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text().contains("Git configuration"))));
            click(&mut app, &ctx, "Cancel");
            assert!(app.bench.confirm.is_none() && app.write.is_none());
        }
        app.bench.confirm = Some(Action::Git(vec!["commit".into()]));
        let out = frame(&mut app, &ctx, vec![]);
        bounds(&out, "Review the Git action first");
        assert!(out.shapes.iter().any(
            |s| matches!(&s.shape, Shape::Text(t) if t.galley.text().contains("Git configuration"))
        ));
    }
    #[test]
    fn recovery_and_worktrees_fit_the_minimum_drawer() {
        let (ctx, mut app) = fixture();
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let store = root.join("store");
        app.store = Some(crate::Store::open(&store, ctx.clone()).unwrap().0);
        let project = root.join("project");
        std::fs::create_dir(&project).unwrap();
        app.new_chat(project);
        app.work(&ctx, View::Changes);
        let output = frame(&mut app, &ctx, vec![]);
        for name in ["Status", "Working diff", "Staged", "Recovery"] {
            bounds(&output, name);
        }
        click(&mut app, &ctx, "Recovery");
        let output = frame(&mut app, &ctx, vec![]);
        bounds(&output, "Checkpoint before each approved shell");
        assert!(!app.chats[app.active].checkpoint);
        click(&mut app, &ctx, "Checkpoint before each approved shell");
        assert!(app.chats[app.active].checkpoint);
        click(&mut app, &ctx, "Git");
        let output = frame(&mut app, &ctx, vec![]);
        let left = bounds(&output, "Branches");
        let right = bounds(&output, "Worktrees");
        assert!(left.right() < right.left());
        click(&mut app, &ctx, "Worktrees");
        assert!(app.write.is_none());
    }
    #[test]
    fn appearance_segments_work_in_both_directions() {
        let (ctx, mut app) = fixture();
        click(&mut app, &ctx, "Settings");
        click(&mut app, &ctx, "Appearance");
        click(&mut app, &ctx, "Light");
        assert!(app.prefs.light);
        click(&mut app, &ctx, "Compact");
        assert!(app.prefs.compact);
        click(&mut app, &ctx, "Dark");
        assert!(!app.prefs.light);
    }
    #[test]
    fn legacy_session_keeps_draft_and_does_not_fall_back() {
        let (ctx, mut app) = fixture();
        app.chats[0].session.model = crate::provider::Model::new(crate::provider::Provider::Studio);
        app.chats[0].draft = "private draft".into();
        frame(&mut app, &ctx, vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(app.chats[0].draft, "private draft");
        assert!(app.workers.is_empty());
    }
}
